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
command -v cargo >/dev/null 2>&1 || { echo "error: cargo is required" >&2; exit 1; }
command -v python3 >/dev/null 2>&1 || { echo "error: python3 is required to locate Cargo's target directory" >&2; exit 1; }
target_dir=$(
  cargo metadata --format-version 1 --no-deps --manifest-path "$ROOT/Cargo.toml" \
    | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])'
) || { echo "error: couldn't read Cargo's target directory" >&2; exit 1; }
[ -n "$target_dir" ] || { echo "error: Cargo reported an empty target directory" >&2; exit 1; }
cargo build --release --locked --manifest-path "$ROOT/Cargo.toml" --bins
src="$target_dir/release/$BIN_NAME"
if [ ! -f "$src" ]; then
  echo "error: $src is missing after the build" >&2
  exit 1
fi

mkdir -p "$PREFIX"
dest="$PREFIX/$BIN_NAME"
if [ -d "$dest" ]; then
  echo "error: $dest is a directory. Nothing was installed" >&2
  exit 1
fi
if [ -e "$dest" ] && [ ! -L "$dest" ]; then
  if [ ! -f "$dest" ]; then
    echo "error: $dest exists and isn't a regular file. Nothing was installed" >&2
    exit 1
  fi
  if ! cmp -s "$src" "$dest"; then
    if [ -d "$dest.prev" ]; then
      echo "error: $dest.prev is a directory. Nothing was installed" >&2
      exit 1
    fi
    cp -p "$dest" "$dest.prev"
    echo "    kept the previous $dest as $dest.prev"
  fi
fi
tmp=""
if ! { tmp="$(mktemp "$PREFIX/.$BIN_NAME.XXXXXX")" && cp "$src" "$tmp" && chmod 0755 "$tmp" && mv -f "$tmp" "$dest"; }; then
  [ -z "$tmp" ] || rm -f "$tmp"
  echo "error: couldn't install $dest (nothing replaced)" >&2
  exit 1
fi

for alias in mux tmux-session-manager; do
  link="$PREFIX/$alias"
  if [ -d "$link" ] && [ ! -L "$link" ]; then
    echo "error: $link is a directory. Nothing was installed" >&2
    exit 1
  fi
  if [ -L "$link" ] && [ "$(readlink "$link")" = "$BIN_NAME" ]; then
    :
  elif [ -L "$link" ] || [ ! -e "$link" ]; then
    tmp="$(mktemp "$PREFIX/.$alias.XXXXXX")"
    rm -f "$tmp"
    ln -s "$BIN_NAME" "$tmp"
    mv -f "$tmp" "$link"
  elif [ -f "$link" ] && ! cmp -s "$src" "$link"; then
    if [ -d "$link.prev" ]; then
      echo "error: $link.prev is a directory. Nothing was installed" >&2
      exit 1
    fi
    cp -p "$link" "$link.prev"
    tmp="$(mktemp "$PREFIX/.$alias.XXXXXX")"
    cp "$src" "$tmp"
    chmod 0755 "$tmp"
    mv -f "$tmp" "$link"
  elif [ -e "$link" ] && [ ! -f "$link" ]; then
    echo "error: $link exists and isn't a regular file. Nothing was installed" >&2
    exit 1
  fi
done

echo "    installed $dest ($("$dest" --version 2>/dev/null || echo "?"))"
echo "    aliases: $PREFIX/mux, $PREFIX/tmux-session-manager"
case ":$PATH:" in
  *":$PREFIX:"*) ;;
  *) echo "note: $PREFIX is not on PATH" ;;
esac
