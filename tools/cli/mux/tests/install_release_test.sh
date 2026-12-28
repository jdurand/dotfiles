#!/bin/sh
# Drive install-release.sh against a local fake GitHub. No network.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORKDIR="$(mktemp -d "${TMPDIR:-/tmp}/mux-install-test.XXXXXX")"
trap 'kill "$server_pid" 2>/dev/null || true; rm -rf "$WORKDIR"' EXIT

BIN="$ROOT/target/release/mux-session-manager"
if [ ! -x "$BIN" ]; then
  BIN="$ROOT/target/debug/mux-session-manager"
fi
if [ ! -x "$BIN" ]; then
  echo "build mux-session-manager before running this test" >&2
  exit 1
fi

os=$(uname -s)
arch=$(uname -m)
case "$os:$arch" in
  Linux:x86_64) triple=x86_64-unknown-linux-gnu ;;
  Linux:aarch64|Linux:arm64) triple=aarch64-unknown-linux-gnu ;;
  Darwin:arm64) triple=aarch64-apple-darwin ;;
  Darwin:x86_64) triple=x86_64-apple-darwin ;;
  *) echo "unsupported host $os/$arch" >&2; exit 1 ;;
esac

stage="$WORKDIR/stage"
mkdir -p "$stage"
cp "$BIN" "$stage/mux-session-manager"
archive="mux-v0.1.0-${triple}.tar.gz"
tar -C "$stage" -czf "$WORKDIR/$archive" mux-session-manager
if command -v sha256sum >/dev/null 2>&1; then
  digest=$(sha256sum "$WORKDIR/$archive" | awk '{print $1}')
else
  digest=$(shasum -a 256 "$WORKDIR/$archive" | awk '{print $1}')
fi
printf '%s  %s\n' "$digest" "$archive" > "$WORKDIR/SHA256SUMS"

python3 - "$WORKDIR" "$archive" <<'PY' &
import json, os, sys
from http.server import BaseHTTPRequestHandler, HTTPServer

root, archive = sys.argv[1], sys.argv[2]
port_file = os.path.join(root, "port")

class H(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass
    def do_GET(self):
        if self.path.startswith("/repos/"):
            body = json.dumps([{
                "tag_name": "mux-v0.1.0",
                "draft": False,
                "prerelease": False,
                "assets": [],
            }]).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        name = self.path.rsplit("/", 1)[-1]
        path = os.path.join(root, name)
        if self.path.startswith("/download/") and name in (archive, "SHA256SUMS") and os.path.isfile(path):
            data = open(path, "rb").read()
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        self.send_response(404)
        self.end_headers()

httpd = HTTPServer(("127.0.0.1", 0), H)
open(port_file, "w").write(str(httpd.server_address[1]))
httpd.serve_forever()
PY
server_pid=$!

for i in 1 2 3 4 5 6 7 8 9 10; do
  [ -f "$WORKDIR/port" ] && break
  sleep 0.1
done
port=$(cat "$WORKDIR/port")
PREFIX="$WORKDIR/prefix"
mkdir -p "$PREFIX"
printf 'old-binary' > "$PREFIX/mux-session-manager"
chmod 0755 "$PREFIX/mux-session-manager"

MUX_GITHUB_API="http://127.0.0.1:$port" \
MUX_GITHUB_DOWNLOAD="http://127.0.0.1:$port/download" \
PREFIX="$PREFIX" \
  sh "$ROOT/install-release.sh"

kill "$server_pid" 2>/dev/null || true

test -x "$PREFIX/mux-session-manager"
test -L "$PREFIX/mux"
test -L "$PREFIX/tmux-session-manager"
test -f "$PREFIX/mux-session-manager.prev"
grep -q old-binary "$PREFIX/mux-session-manager.prev"
"$PREFIX/mux" --version | grep -q .
echo "install-release.sh fake server test passed"
