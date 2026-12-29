#!/usr/bin/env bash
# install.sh must install the binary Cargo just built, even when the target
# directory is not tools/cli/mux/target.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORKDIR="$(mktemp -d "${TMPDIR:-/tmp}/mux-target-dir-test.XXXXXX")"

export CARGO_TARGET_DIR="$WORKDIR/custom-target"
PREFIX="$WORKDIR/prefix"
mkdir -p "$PREFIX" "$ROOT/target/release"
stale="$ROOT/target/release/mux-session-manager"
backup=""
if [ -e "$stale" ]; then
  backup="$WORKDIR/stale-backup"
  cp -p "$stale" "$backup"
fi
restore_stale() {
  if [ -n "$backup" ]; then
    cp -p "$backup" "$stale"
  else
    rm -f "$stale"
  fi
  rm -rf "$WORKDIR"
}
trap restore_stale EXIT
printf 'stale-binary' > "$stale"
chmod 0755 "$stale"

PREFIX="$PREFIX" "$ROOT/install.sh"

built="$CARGO_TARGET_DIR/release/mux-session-manager"
test -x "$built"
test -x "$PREFIX/mux-session-manager"
cmp -s "$built" "$PREFIX/mux-session-manager"
if cmp -s "$stale" "$PREFIX/mux-session-manager"; then
  echo "install.sh copied the stale binary from \$ROOT/target/release" >&2
  exit 1
fi
"$PREFIX/mux-session-manager" --version | grep -q .

echo "install.sh target-dir test passed"
