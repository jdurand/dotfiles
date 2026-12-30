use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn write_exec(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn fake_rex_script() -> &'static str {
    r#"#!/usr/bin/env python3
import json, os, sys, time

log = os.environ["FAKE_REX_LOG"]
with open(log, "a", encoding="utf-8") as fh:
    fh.write(" ".join(sys.argv[1:]) + "\n")

args = sys.argv[1:]
# Drop global flags so subcommands are easy to match.
cleaned = []
skip = False
for i, arg in enumerate(args):
    if skip:
        skip = False
        continue
    if arg in ("--server", "-S", "--timeout", "--client", "-C", "-s", "--session", "-b", "--block"):
        skip = True
        continue
    cleaned.append(arg)

if cleaned[:2] == ["block", "call"] or "pwd" in cleaned:
    pid_file = os.environ.get("FAKE_REX_HANG_PID")
    if pid_file:
        with open(pid_file, "w", encoding="utf-8") as fh:
            fh.write(str(os.getpid()))
    time.sleep(3600)
    sys.exit(0)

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
        dump({"sessions": [
            {"session_id": "session:local", "label": "dotfiles"},
            {"session_id": "session:notes", "label": "notes"},
        ]})
elif cleaned[:2] == ["session", "inspect"]:
    sid = "session:remote" if remote else "session:notes"
    dump({
        "session_id": sid,
        "active_window_id": "window:1",
        "windows": [{
            "window_id": "window:1",
            "focused_block_id": "block:remote" if remote else "block:local",
            "layers": [{
                "kind": "tiled",
                "blocks": [{"block_id": "block:remote" if remote else "block:local"}],
            }],
        }],
    })
elif cleaned[:1] == ["capture"]:
    sys.stdout.write("remote preview\n" if remote else "local preview\n")
elif cleaned[:2] == ["client", "ls"]:
    dump({"clients": []})
else:
    dump({})
"#
}

fn picker_driver() -> &'static str {
    r#"#!/usr/bin/env python3
import fcntl, os, pty, select, struct, sys, termios, time

bin_path = sys.argv[1]
timeout = float(sys.argv[2])
pid, fd = pty.fork()
if pid == 0:
    os.environ["TERM"] = "xterm"
    os.execv(bin_path, [bin_path, "--backend", "rex", "--no-popup", "--no-icons"])

fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))

buf = b""
deadline = time.time() + timeout
typed = False
saw_remote = False
saw_typed = False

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
    if (not saw_remote) and ("studio" in text):
        saw_remote = True
        # Stay idle briefly so a late cwd/block-call would still show up.
        idle_until = time.time() + 0.8
        while time.time() < idle_until:
            if not read_some():
                break
        os.write(fd, b"qz")
        typed = True
        typed_deadline = time.time() + 2.0
        while time.time() < typed_deadline:
            if not read_some():
                break
            if b"q" in buf and b"z" in buf and b"no matches" in buf:
                saw_typed = True
                break
        os.write(fd, b"\x1b")
        break

# Drain until the picker exits or a short grace period ends.
end = time.time() + 2.0
while time.time() < end:
    if not read_some():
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
sys.stderr.write(f"saw_remote={saw_remote} typed={typed} saw_typed={saw_typed}\n")
sys.exit(0 if saw_remote and saw_typed else 1)
"#
}

#[test]
fn picker_keeps_keys_with_preview_off_and_never_block_calls() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let bin_dir = home.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let fake_rex = bin_dir.join("rex");
    write_exec(&fake_rex, fake_rex_script());
    let driver = home.join("drive.py");
    write_exec(&driver, picker_driver());

    let config_dir = home.join(".config/tmux-session-manager");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.json"),
        r#"{
          "preview_enabled": false,
          "rex_remotes": [{"name": "studio", "server": "studio", "timeout_ms": 750}],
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

    let log = home.join("rex.log");
    let hang_pid = home.join("hang.pid");
    fs::write(&log, "").unwrap();

    let mux = PathBuf::from(env!("CARGO_BIN_EXE_mux-session-manager"));
    let path = format!("{}:/usr/bin:/bin", bin_dir.display());
    let started = Instant::now();
    let output = Command::new("python3")
        .arg(&driver)
        .arg(&mux)
        .arg("12")
        .env_clear()
        .env("PATH", &path)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("TERM", "xterm")
        .env("REX_BLOCK", "block:picker")
        .env("REX_SERVER", "unix:///tmp/rex.sock")
        .env("MUX_NO_UPDATE_CHECK", "1")
        .env("FAKE_REX_LOG", &log)
        .env("FAKE_REX_HANG_PID", &hang_pid)
        .output()
        .expect("driver");

    let stderr = String::from_utf8_lossy(&output.stderr);
    let screen = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "picker froze or missed remotes/keys\nstderr={stderr}\nscreen={screen}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(12),
        "picker did not finish in time"
    );

    let calls = fs::read_to_string(&log).unwrap();
    assert!(
        !calls.lines().any(|line| line.contains("block call") || line.contains(" pwd")),
        "picker issued a block call with preview off:\n{calls}"
    );
    assert!(
        !hang_pid.exists(),
        "a hanging block-call child was started: {}",
        fs::read_to_string(&hang_pid).unwrap_or_default()
    );

    let remote_ls = calls
        .lines()
        .filter(|line| line.contains("--server") && line.contains("ls"))
        .count();
    assert!(remote_ls >= 1, "expected a remote listing:\n{calls}");

    // After the remote rows land, the idle picker must not keep polling Rex.
    let total = calls.lines().count();
    assert!(
        total < 40,
        "too many rex calls while opening the picker ({total}):\n{calls}"
    );
}
