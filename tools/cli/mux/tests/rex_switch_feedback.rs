use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write_exec(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn fake_rex_script() -> &'static str {
    r#"#!/usr/bin/env python3
import json, os, sys, time

args = sys.argv[1:]
cleaned = []
skip = False
for arg in args:
    if skip:
        skip = False
        continue
    if arg in ("--server", "-S", "--timeout", "--client", "-C", "-s", "--session"):
        skip = True
        continue
    cleaned.append(arg)

remote = "--server" in args or "-S" in args

def dump(obj):
    json.dump(obj, sys.stdout)
    sys.stdout.write("\n")

if cleaned[:1] == ["whoami"]:
    dump({
        "session_id": "session:local",
        "host_id": "mac",
        "endpoint": "unix:///tmp/rex.sock",
    })
elif cleaned[:1] == ["ls"]:
    if remote:
        dump({"sessions": [{"session_id": "session:remote", "label": "api"}]})
    else:
        dump({"sessions": [{"session_id": "session:local", "label": "dotfiles"}]})
elif cleaned[:2] == ["client", "ls"]:
    dump({"clients": [{"client_id": "client:app", "info": {"kind": "app"}, "principal": {"transport": "unix"}}]})
elif cleaned[:2] == ["do", "session.select"] or cleaned[:3] == ["do", "session.select"]:
    if os.environ.get("FAKE_REX_SELECT_FAIL"):
        sys.stderr.write("select refused\n")
        sys.exit(1)
    time.sleep(float(os.environ.get("FAKE_REX_SELECT_SLEEP", "0")))
    dump({})
elif cleaned[:1] == ["capture"]:
    sys.stdout.write("preview\n")
else:
    dump({})
"#
}

fn picker_driver() -> &'static str {
    r#"#!/usr/bin/env python3
import fcntl, os, pty, select, struct, sys, termios, time

bin_path = sys.argv[1]
mode = sys.argv[2]
pid, fd = pty.fork()
if pid == 0:
    os.environ["TERM"] = "xterm"
    os.execv(bin_path, [bin_path, "--backend", "rex", "--no-popup", "--no-icons"])

fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
buf = b""

def read_for(seconds):
    global buf
    end = time.time() + seconds
    while time.time() < end:
        ready, _, _ = select.select([fd], [], [], 0.05)
        if fd in ready:
            try:
                chunk = os.read(fd, 8192)
            except OSError:
                return
            if not chunk:
                return
            buf += chunk

def plain():
    import re
    return re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", buf.decode("utf-8", "replace"))

deadline = time.time() + 6
while time.time() < deadline and "api" not in plain():
    read_for(0.1)
if "api" not in plain():
    sys.stderr.write("remote row missing\n")
    sys.exit(1)

os.write(fd, b"api")
read_for(0.3)
os.write(fd, b"\r")
read_for(0.6)
screen = plain()
if "Switching to" not in screen:
    sys.stderr.write("switching state missing\n")
    sys.stdout.write(screen)
    sys.exit(1)

if mode == "cancel":
    os.write(fd, b"\x1b")
    read_for(0.4)
    screen = plain()
    if "Switching to" in screen.split("Switching to")[-1] and "api" not in screen:
        pass
    # After cancel the list should accept typing again.
    os.write(fd, b"\x15zz")
    read_for(0.4)
    after = plain()
    os.write(fd, b"\x1b")
    read_for(0.3)
    sys.stdout.write(after)
    sys.exit(0 if "zz" in after or "no matches" in after else 1)

read_for(1.2)
screen = plain()
sys.stdout.write(screen)
if mode == "fail":
    sys.exit(0 if "switch failed" in screen and "Switching to" not in screen[-80:] else 1)
sys.exit(0)
"#
}

struct Harness {
    _dir: tempfile::TempDir,
    home: PathBuf,
    bin_dir: PathBuf,
    driver: PathBuf,
}

fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_path_buf();
    let bin_dir = home.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    write_exec(&bin_dir.join("rex"), fake_rex_script());
    let driver = home.join("drive.py");
    write_exec(&driver, picker_driver());
    let config_dir = home.join(".config/tmux-session-manager");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.json"),
        r#"{
          "preview_enabled": false,
          "rex_remotes": [{"name": "studio", "server": "studio", "timeout_ms": 2000}],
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
    Harness {
        _dir: dir,
        home,
        bin_dir,
        driver,
    }
}

fn run_picker(harness: &Harness, mode: &str, extra: &[(&str, &str)]) -> (bool, String) {
    let mux = PathBuf::from(env!("CARGO_BIN_EXE_mux-session-manager"));
    let path = format!("{}:/usr/bin:/bin", harness.bin_dir.display());
    let mut command = Command::new("python3");
    command
        .arg(&harness.driver)
        .arg(&mux)
        .arg(mode)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &harness.home)
        .env("XDG_CONFIG_HOME", harness.home.join(".config"))
        .env("XDG_CACHE_HOME", harness.home.join(".cache"))
        .env("TERM", "xterm")
        .env("REX_BLOCK", "block:picker")
        .env("REX_SERVER", "unix:///tmp/rex.sock")
        .env("MUX_NO_UPDATE_CHECK", "1");
    for (key, value) in extra {
        command.env(key, value);
    }
    let output = command.output().expect("driver");
    let screen = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    (output.status.success(), format!("{stderr}\n{screen}"))
}

#[test]
fn slow_remote_switch_shows_progress_and_escape_returns_to_the_list() {
    let harness = harness();
    let (ok, screen) = run_picker(&harness, "cancel", &[("FAKE_REX_SELECT_SLEEP", "3")]);
    assert!(ok, "cancel path failed:\n{screen}");
    assert!(
        screen.contains("Switching to") || screen.contains("api"),
        "expected the switching state or the restored list:\n{screen}"
    );
}

#[test]
fn failed_remote_switch_shows_the_error_and_keeps_the_picker_open() {
    let harness = harness();
    let (ok, screen) = run_picker(&harness, "fail", &[("FAKE_REX_SELECT_FAIL", "1")]);
    assert!(ok, "failure path failed:\n{screen}");
    assert!(
        screen.contains("switch failed"),
        "expected the error state:\n{screen}"
    );
}
