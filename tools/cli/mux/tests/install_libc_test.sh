#!/bin/sh
# libc detection in install-release.sh. A glibc ldd must win over a musl loader.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SCRIPT="$ROOT/install-release.sh"
WORKDIR="$(mktemp -d "${TMPDIR:-/tmp}/mux-libc-test.XXXXXX")"
trap 'rm -rf "$WORKDIR"' EXIT

# Pull linux_libc out of the installer without running main.
awk '/^linux_libc\(\) \{/,/^}/' "$SCRIPT" > "$WORKDIR/linux_libc.sh"
# Stop the installer before it talks to the network if someone runs it directly.
grep -q 'linux_libc()' "$WORKDIR/linux_libc.sh"

fake_ldd() {
  mkdir -p "$WORKDIR/bin"
  cat > "$WORKDIR/bin/ldd" <<EOF
#!/bin/sh
printf '%s\n' "$1"
EOF
  chmod 0755 "$WORKDIR/bin/ldd"
}

run_libc() {
  PATH="$WORKDIR/bin:$PATH" MUX_LIBC_LOADER_DIR="$WORKDIR/loaders" sh -c '. "$1"; linux_libc' sh "$WORKDIR/linux_libc.sh"
}

mkdir -p "$WORKDIR/loaders"

fake_ldd 'ldd (Ubuntu GLIBC 2.39) 2.39'
: > "$WORKDIR/loaders/ld-musl-x86_64.so.1"
got=$(run_libc)
[ "$got" = gnu ] || { echo "glibc ldd with a musl loader returned $got" >&2; exit 1; }

fake_ldd 'musl libc (x86_64)'
got=$(run_libc)
[ "$got" = musl ] || { echo "musl ldd returned $got" >&2; exit 1; }

rm -f "$WORKDIR/bin/ldd" "$WORKDIR/loaders/ld-musl-x86_64.so.1"
: > "$WORKDIR/loaders/ld-musl-aarch64.so.1"
mkdir -p "$WORKDIR/empty"
# /bin/sh is invoked by absolute path so PATH can exclude the host ldd.
got=$(PATH="$WORKDIR/empty" MUX_LIBC_LOADER_DIR="$WORKDIR/loaders" /bin/sh -c 'command -v ldd >/dev/null && exit 2; . "$1"; linux_libc' sh "$WORKDIR/linux_libc.sh")
[ "$got" = musl ] || { echo "musl loader without ldd returned $got" >&2; exit 1; }

echo "install-release.sh libc tests passed"
