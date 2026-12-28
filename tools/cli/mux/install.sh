#!/usr/bin/env bash
# Build mux from this checkout and install it with the same swap the release
# installer uses: keep <name>.prev, write a temp file, chmod, mv.
#   tools/cli/mux/install.sh
#   PREFIX=$HOME/.local/bin tools/cli/mux/install.sh
set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local/bin}"
PREFIX="${PREFIX%/}"
BIN_NAME="mux-session-manager"

echo "==> building mux (release)"
cargo build --release --locked --manifest-path "$ROOT/Cargo.toml" --bins
src="$ROOT/target/release/$BIN_NAME"
if [ ! -f "$src" ]; then
  echo "error: $src is missing after the build" >&2
  exit 1
fi

mkdir -p "$PREFIX"
dest="$PREFIX/$BIN_NAME"
if [ -e "$dest" ] && [ ! -L "$dest" ] && [ -f "$dest" ] && ! cmp -s "$src" "$dest"; then
  cp -p "$dest" "$dest.prev"
  echo "    kept the previous $dest as $dest.prev"
fi
tmp=""
if ! { tmp="$(mktemp "$PREFIX/.$BIN_NAME.XXXXXX")" && cp "$src" "$tmp" && chmod 0755 "$tmp" && mv -f "$tmp" "$dest"; }; then
  [ -z "$tmp" ] || rm -f "$tmp"
  echo "error: couldn't install $dest (nothing replaced)" >&2
  exit 1
fi

for alias in mux tmux-session-manager; do
  link="$PREFIX/$alias"
  if [ -L "$link" ] || [ ! -e "$link" ]; then
    rm -f "$link"
    ln -s "$BIN_NAME" "$link"
  elif [ -f "$link" ] && ! cmp -s "$src" "$link"; then
    cp -p "$link" "$link.prev"
    tmp="$(mktemp "$PREFIX/.$alias.XXXXXX")"
    cp "$src" "$tmp"
    chmod 0755 "$tmp"
    mv -f "$tmp" "$link"
  fi
done

echo "    installed $dest ($("$dest" --version 2>/dev/null || echo "?"))"
echo "    aliases: $PREFIX/mux, $PREFIX/tmux-session-manager"
case ":$PATH:" in
  *":$PREFIX:"*) ;;
  *) echo "note: $PREFIX is not on PATH" ;;
esac
