#!/bin/sh
# After remote rows arrive, the picker must still accept typed input while a
# slow remote preview is in flight.
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
bin="$root/target/debug/mux-session-manager"
if [ ! -x "$bin" ]; then
  (cd "$root" && cargo build --locked --bin mux-session-manager >/dev/null)
fi
python3 - "$bin" << 'PY'
import fcntl, json, os, pathlib, pty, re, select, struct, sys, tempfile, termios, time

binary = sys.argv[1]
root = pathlib.Path(tempfile.mkdtemp(prefix="mux-input-"))
bindir = root / "bin"
bindir.mkdir()
home = root / "home"
cfg = home / ".config/tmux-session-manager"
cfg.mkdir(parents=True)
cache = root / "cache"
cache.mkdir()
(cfg / "config.json").write_text(json.dumps({
    "preview_enabled": True,
    "plugin_dir": None,
    "tmux_socket": None,
    "default_backend": "rex",
    "rex_remotes": [{"name": "studio", "server": "studio", "timeout_ms": 8000}],
    "ui_settings": {
        "popup_width": "60%",
        "popup_height": "40%",
        "preview_position": "right:50%:wrap",
        "show_plugin_names": False,
    },
}))
rex = bindir / "rex"
rex.write_text("""#!/usr/bin/env python3
import json, sys, time
args = sys.argv[1:]
server = None
filtered = []
i = 0
while i < len(args):
    if args[i] in ("--server", "-S") and i + 1 < len(args):
        server = args[i + 1]
        i += 2
        continue
    if args[i] == "--timeout" and i + 1 < len(args):
        i += 2
        continue
    filtered.append(args[i])
    i += 1
cmd = filtered[0] if filtered else ""
if server == "studio" and cmd != "ls":
    time.sleep(6)
if server == "studio" and cmd == "ls":
    print(json.dumps({"sessions": [{"session_id": "session:r", "label": "api"}]}))
    raise SystemExit
if cmd == "whoami":
    print(json.dumps({"host_id": "local", "endpoint": "unix:///tmp/l.sock", "session_id": "session:l", "principal": {"transport": "unix"}}))
elif cmd == "ls":
    print(json.dumps({"sessions": [{"session_id": "session:l", "label": "dotfiles"}]}))
elif cmd == "session":
    print(json.dumps({"session_id": "session:x", "windows": [], "active_window_id": None}))
elif cmd == "capture":
    print("cap")
else:
    print("{}")
""")
rex.chmod(0o755)
env = os.environ.copy()
env.update({
    "PATH": str(bindir) + ":" + env.get("PATH", ""),
    "HOME": str(home),
    "XDG_CACHE_HOME": str(cache),
    "XDG_CONFIG_HOME": str(home / ".config"),
    "REX_BLOCK": "block:local",
    "REX_SERVER": "unix:///tmp/l.sock",
    "TERM": "xterm-256color",
})
env.pop("TMUX", None)
pid, fd = pty.fork()
if pid == 0:
    os.execvpe(binary, [binary, "--backend", "rex", "--no-popup", "--no-icons"], env)
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
buf = b""

def read_for(seconds):
    global buf
    end = time.time() + seconds
    while time.time() < end:
        ready, _, _ = select.select([fd], [], [], 0.1)
        if fd in ready:
            try:
                chunk = os.read(fd, 16384)
            except OSError:
                break
            if not chunk:
                break
            buf += chunk

def plain(data):
    return re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", data.decode("utf-8", "replace"))

read_for(1.5)
screen = plain(buf)
if "api" not in screen:
    os.kill(pid, 9)
    raise SystemExit("remote row did not appear")
os.write(fd, b"hello")
read_for(0.6)
after = plain(buf)
os.kill(pid, 9)
if "hello" not in after and "no matches" not in after:
    raise SystemExit("picker ignored input after remote rows arrived")
print("picker input test passed")
PY
