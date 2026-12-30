use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn write_exec(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn tmux_available() -> bool {
    Command::new("tmux")
        .arg("-V")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn picker_driver() -> &'static str {
    r#"#!/usr/bin/env python3
import fcntl, os, pty, select, struct, sys, termios, time

bin_path = sys.argv[1]
timeout = float(sys.argv[2])
pid, fd = pty.fork()
if pid == 0:
    os.environ["TERM"] = "xterm"
    os.execv(bin_path, [bin_path, "--backend", "tmux", "--no-popup", "--no-icons"])

fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))

buf = b""
deadline = time.time() + timeout
stage = "wait"

def read_some():
    global buf
    ready, _, _ = select.select([fd], [], [], 0.1)
    if fd in ready:
        try:
            chunk = os.read(fd, 4096)
        except OSError:
            return False
        if not chunk:
            return False
        buf += chunk
    return True

while time.time() < deadline:
    if not read_some():
        break
    text = buf.decode("utf-8", "replace")
    if stage == "wait" and "notes" in text and "api" in text:
        os.write(fd, b"notes")
        stage = "typed"
        time.sleep(0.2)
    elif stage == "typed":
        os.write(fd, b"\x12")  # Ctrl-R
        stage = "rename"
        time.sleep(0.2)
    elif stage == "rename" and "rename" in text:
        os.write(fd, b"\x7f" * 12)
        os.write(fd, b"journal\r")
        stage = "submitted"
        time.sleep(0.6)
    elif stage == "submitted":
        # The search query is still "notes", so the renamed row is filtered out.
        os.write(fd, b"\x7f" * 12)
        time.sleep(0.3)
        os.write(fd, b"\x1b")
        stage = "done"
        break

try:
    os.close(fd)
except OSError:
    pass
try:
    os.waitpid(pid, 0)
except OSError:
    pass

sys.stdout.buffer.write(buf)
sys.exit(0 if stage == "done" else 1)
"#
}

#[test]
fn tmux_picker_renames_the_selected_session() {
    if !tmux_available() {
        eprintln!("skipping tmux rename test: tmux is not installed");
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let tmux_tmpdir = home.join("tmux");
    fs::create_dir_all(&tmux_tmpdir).unwrap();
    let config_dir = home.join(".config/tmux-session-manager");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.json"),
        r#"{
          "preview_enabled": false,
          "ui_settings": {
            "popup_width": "60%",
            "popup_height": "40%",
            "preview_position": "right:50%:wrap",
            "show_plugin_names": false,
            "icons": false
          }
        }"#,
    )
    .unwrap();

    let tmux = |args: &[&str]| {
        let output = Command::new("tmux")
            .env("TMUX_TMPDIR", &tmux_tmpdir)
            .env_remove("TMUX")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "tmux {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).to_string()
    };

    tmux(&["new-session", "-d", "-s", "api"]);
    tmux(&["new-session", "-d", "-s", "notes"]);

    let driver = home.join("drive.py");
    write_exec(&driver, picker_driver());
    let mux = PathBuf::from(env!("CARGO_BIN_EXE_mux-session-manager"));
    let started = Instant::now();
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    let output = Command::new("python3")
        .arg(&driver)
        .arg(&mux)
        .arg("12")
        .env_clear()
        .env("PATH", path)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("TERM", "xterm")
        .env("TMUX_TMPDIR", &tmux_tmpdir)
        .env("MUX_NO_UPDATE_CHECK", "1")
        .output()
        .expect("driver");

    let listed = Command::new("tmux")
        .env("TMUX_TMPDIR", &tmux_tmpdir)
        .env_remove("TMUX")
        .args(["list-sessions", "-F", "#{session_name}"])
        .output()
        .unwrap();
    let _ = Command::new("tmux")
        .env("TMUX_TMPDIR", &tmux_tmpdir)
        .env_remove("TMUX")
        .args(["kill-server"])
        .output();

    let screen = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "tmux picker rename did not complete\nscreen={screen}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(12),
        "tmux picker rename timed out"
    );

    let sessions = String::from_utf8_lossy(&listed.stdout);
    assert!(
        sessions.lines().any(|name| name == "journal"),
        "tmux did not rename notes to journal:\n{sessions}\nscreen={screen}"
    );
    assert!(
        !sessions.lines().any(|name| name == "notes"),
        "old tmux session name is still present:\n{sessions}"
    );
}
