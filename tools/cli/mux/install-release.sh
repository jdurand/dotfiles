#!/bin/sh
# Install a pre-built mux release from GitHub. No Rust toolchain and no clone.
#   curl -fsSL https://raw.githubusercontent.com/jdurand/dotfiles/main/tools/cli/mux/install-release.sh | sh
#   tools/cli/mux/install-release.sh
#   tools/cli/mux/install-release.sh --version 0.1.0
#   PREFIX=$HOME/bin tools/cli/mux/install-release.sh
#
# The public jdurand/dotfiles repo needs no token. The archive is checked
# against SHA256SUMS before anything is unpacked. An existing binary is kept as
# <name>.prev when the bytes differ, then the new file is written to a temp
# name in PREFIX and moved into place. Copying over a running binary in place
# gets it killed on macOS.
#
# Tests set MUX_GITHUB_API (http is allowed only for localhost) and
# INSTALL_RELEASE_SOURCE_ONLY=1 (define functions and return).
set -eu

REPO="jdurand/dotfiles"
API="${MUX_GITHUB_API:-https://api.github.com}"
DOWNLOAD_BASE="${MUX_GITHUB_DOWNLOAD:-https://github.com/${REPO}/releases/download}"
TOOL="mux"
PREFIX_TAG="mux-v"
BINARY="mux-session-manager"
SUMS_NAME="SHA256SUMS"
INSTALLED=""

die() {
  printf 'error: %s\n' "$1" >&2
  if [ -n "$INSTALLED" ]; then
    printf 'note: already installed: %s\n' "$INSTALLED" >&2
  fi
  exit 1
}

usage() {
  cat <<'EOF'
usage: install-release.sh [--version VER]

Install mux-session-manager from a GitHub Release on jdurand/dotfiles.
Also installs mux and tmux-session-manager as aliases. Later upgrades are
`mux update`.

  --version VER   0.1.0 or mux-v0.1.0 (default: latest stable mux-v* release)
  -h, --help      show this help

  PREFIX          directory to install into (default: $HOME/.local/bin)
  MUX_GITHUB_API  override the GitHub API base (tests)
EOF
}

linux_libc() {
  if command -v ldd >/dev/null 2>&1; then
    ldd_version=$(ldd --version 2>&1 || true)
    case "$ldd_version" in
      *[Mm]usl*) printf '%s\n' musl; return 0 ;;
    esac
    # A glibc host can also have musl installed. Trust a positive glibc
    # identification before looking for musl loader files.
    case "$ldd_version" in
      *"GNU libc"*|*"GNU C Library"*|*GLIBC*|*glibc*)
        printf '%s\n' gnu
        return 0
        ;;
    esac
  fi
  musl_x86=${MUX_LIBC_LOADER_DIR:+$MUX_LIBC_LOADER_DIR/ld-musl-x86_64.so.1}
  musl_arm=${MUX_LIBC_LOADER_DIR:+$MUX_LIBC_LOADER_DIR/ld-musl-aarch64.so.1}
  [ -n "$musl_x86" ] || musl_x86=/lib/ld-musl-x86_64.so.1
  [ -n "$musl_arm" ] || musl_arm=/lib/ld-musl-aarch64.so.1
  if [ -e "$musl_x86" ] || [ -e "$musl_arm" ]; then
    printf '%s\n' musl
    return 0
  fi
  printf '%s\n' gnu
}

target_for() {
  os=$1
  arch=$2
  case "$os:$arch" in
    Darwin:arm64|Darwin:aarch64) printf '%s\n' aarch64-apple-darwin ;;
    Darwin:x86_64) printf '%s\n' x86_64-apple-darwin ;;
    Linux:x86_64) printf '%s\n' x86_64-unknown-linux-gnu ;;
    Linux:aarch64|Linux:arm64) printf '%s\n' aarch64-unknown-linux-gnu ;;
    *)
      printf 'error: no build for %s/%s. Releases cover macOS arm64/x86_64 and Linux x86_64/arm64. Nothing was installed\n' "$os" "$arch" >&2
      return 1
      ;;
  esac
}

normalize_version() {
  raw=$1
  case "$raw" in
    mux-v*) ver=${raw#mux-v} ;;
    *) ver=$raw ;;
  esac
  if ! printf '%s\n' "$ver" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'; then
    die "version $raw isn't a release (use 0.1.0 or mux-v0.1.0). Nothing was installed"
  fi
  printf '%s\n' "$ver"
}

parse_args() {
  INSTALL_VERSION=""
  while [ $# -gt 0 ]; do
    case "$1" in
      -h|--help) usage; exit 0 ;;
      --version)
        [ $# -ge 2 ] && [ -n "$2" ] || die '--version needs a value (0.1.0 or mux-v0.1.0)'
        INSTALL_VERSION=$(normalize_version "$2") || exit 1
        shift 2
        ;;
      --version=*)
        INSTALL_VERSION=$(normalize_version "${1#--version=}") || exit 1
        shift
        ;;
      *) die "unknown option: $1 (try --help)" ;;
    esac
  done
}

hash_file() {
  _hash_file=$1
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$_hash_file" | awk '{print $1; exit}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$_hash_file" | awk '{print $1; exit}'
  else
    die 'need sha256sum (Linux) or shasum (macOS) to verify the release. Nothing was installed'
  fi
}

verify_archive() {
  _verify_archive=$1
  sums=$2
  base=${_verify_archive##*/}
  expected=$(awk -v file="$base" '
    {
      line = $0
      sub(/\r$/, "", line)
      if (line == "" || substr(line, 1, 1) == "#") next
      n = split(line, f, /[[:space:]]+/)
      if (n < 2) next
      name = f[2]
      sub(/^\*/, "", name)
      sub(/^.*\//, "", name)
      if (name == file) { print f[1]; exit }
    }
  ' "$sums")
  [ -n "$expected" ] || die "SHA256SUMS has no entry for $base. Nothing was installed"
  printf '%s\n' "$expected" | grep -Eq '^[0-9A-Fa-f]{64}$' || die "SHA256SUMS entry for $base is not a SHA-256 digest. Nothing was installed"
  got=$(hash_file "$_verify_archive")
  got=$(printf '%s' "$got" | tr '[:upper:]' '[:lower:]')
  expected=$(printf '%s' "$expected" | tr '[:upper:]' '[:lower:]')
  [ "$got" = "$expected" ] || die "SHA-256 mismatch for $base: expected $expected, got $got. Nothing was installed"
}

extract_binary() {
  _extract_archive=$1
  dir=$2
  list=$dir/tar-list
  tar -tzf "$_extract_archive" > "$list" 2>"$dir/tar.err" || die "the release archive isn't a valid tar.gz. Nothing was installed"
  member=""
  while IFS= read -r entry || [ -n "$entry" ]; do
    entry=$(printf '%s' "$entry" | tr -d '\r')
    [ -n "$entry" ] || continue
    case "$entry" in
      /*|..|../*|*/..|*/../*) die "release archive has an unsafe path ($entry). Nothing was installed" ;;
    esac
    case "$entry" in
      "$BINARY"|"./$BINARY")
        [ -z "$member" ] || die "the release archive has more than one $BINARY binary. Nothing was installed"
        member=$entry
        ;;
    esac
  done < "$list"
  [ -n "$member" ] || die "the release archive has no $BINARY binary. Nothing was installed"
  info=$(tar -tvzf "$_extract_archive" "$member" 2>"$dir/tar.err") || die "the release archive isn't a valid tar.gz. Nothing was installed"
  case "$info" in
    -*) ;;
    *) die "release archive's $BINARY entry is not a regular file. Nothing was installed" ;;
  esac
  tar -xzf "$_extract_archive" -C "$dir" "$member" || die "couldn't unpack $BINARY. Nothing was installed"
  if [ -f "$dir/$BINARY" ]; then
    bin=$dir/$BINARY
  elif [ -f "$dir/./$BINARY" ]; then
    bin=$dir/$BINARY
  else
    die "release archive's $BINARY entry is not a regular file. Nothing was installed"
  fi
  [ -s "$bin" ] || die "the release binary is empty. Nothing was installed"
}

install_one() {
  src=$1
  name=$2
  dest=$PREFIX/$name
  mkdir -p "$PREFIX" || die "can't create $PREFIX. Nothing was installed"
  if [ -d "$dest" ]; then
    die "$dest is a directory. Nothing was installed"
  fi
  if [ -e "$dest" ] && [ ! -L "$dest" ]; then
    [ -f "$dest" ] || die "$dest exists and isn't a regular file. Nothing was installed"
    if ! cmp -s "$src" "$dest"; then
      [ ! -d "$dest.prev" ] || die "$dest.prev is a directory. Nothing was installed"
      cp -p "$dest" "$dest.prev" || die "couldn't keep the previous binary as $dest.prev. Nothing was installed"
      printf '    kept the previous %s as %s.prev\n' "$dest" "$dest"
    fi
  fi
  tmp=""
  if ! {
    tmp=$(mktemp "$PREFIX/.$name.XXXXXX") &&
      cp "$src" "$tmp" &&
      chmod 0755 "$tmp" &&
      mv -f "$tmp" "$dest"
  }; then
    [ -z "$tmp" ] || rm -f "$tmp"
    die "couldn't install $dest (nothing replaced)"
  fi
}

install_alias() {
  name=$1
  dest=$PREFIX/$name
  if [ -L "$dest" ] && [ "$(readlink "$dest")" = "$BINARY" ]; then
    return 0
  fi
  if [ -L "$dest" ] || [ ! -e "$dest" ]; then
    tmp=$(mktemp "$PREFIX/.$name.XXXXXX") || die "couldn't create a temp alias for $dest. Nothing was installed"
    rm -f "$tmp"
    ln -s "$BINARY" "$tmp" || die "couldn't create $dest. Nothing was installed"
    mv -f "$tmp" "$dest" || die "couldn't replace $dest. Nothing was installed"
    return 0
  fi
  if [ -f "$dest" ]; then
    install_one "$PREFIX/$BINARY" "$name"
    return 0
  fi
  die "$dest exists and isn't a regular file. Nothing was installed"
}

# Print the chosen version. WANT empty means latest stable mux-v* tag.
select_version() {
  json=$1
  want=$2
  python3 - "$json" "$want" <<'PY'
import json, sys
path, want = sys.argv[1], sys.argv[2]
prefix = "mux-v"

def parse(s):
    if "-" in s:
        num, pre = s.split("-", 1)
        if not pre:
            return None
    else:
        num, pre = s, ""
    parts = num.split(".")
    if len(parts) != 3:
        return None
    nums = []
    for p in parts:
        if not p or (len(p) > 1 and p[0] == "0") or any(c not in "0123456789" for c in p):
            return None
        nums.append(int(p))
    return (nums[0], nums[1], nums[2], pre)

def key(parsed):
    major, minor, patch, pre = parsed
    return (major, minor, patch, 1 if pre == "" else 0, pre)

with open(path, encoding="utf-8") as fh:
    data = json.load(fh)
if isinstance(data, dict):
    data = [data]
if not isinstance(data, list):
    sys.stderr.write("error: GitHub releases response wasn't a list of releases. Nothing was installed\n")
    sys.exit(1)

cands = []
for rel in data:
    if not isinstance(rel, dict) or rel.get("draft"):
        continue
    tag = rel.get("tag_name") or ""
    if not isinstance(tag, str) or not tag.startswith(prefix):
        continue
    parsed = parse(tag[len(prefix):])
    if parsed is None:
        continue
    cands.append((rel, tag[len(prefix):], parsed))

if want:
    for rel, ver, parsed in cands:
        if ver == want:
            print(ver)
            sys.exit(0)
    sys.stderr.write("error: no mux release %s. Nothing was installed\n" % want)
    sys.exit(1)

stable = [c for c in cands if not c[0].get("prerelease")]
if not stable:
    sys.stderr.write("error: no mux release found on jdurand/dotfiles (tags look like mux-v0.1.0). Nothing was installed\n")
    sys.exit(1)
print(max(stable, key=lambda c: key(c[2]))[1])
PY
}

# HTTPS anywhere. Plain HTTP only on loopback, matching the Rust updater.
require_safe_url() {
  url=$1
  case "$url" in
    https://*) return 0 ;;
    http://*)
      rest=${url#http://}
      authority=${rest%%/*}
      authority=${authority%%\?*}
      authority=${authority%%\#*}
      case "$authority" in
        *@*) die "$url is plain http with userinfo. Nothing was installed" ;;
      esac
      host=$authority
      case "$host" in
        \[*\]) host=${host#\[}; host=${host%%\]*} ;;
        *:*) host=${host%:*} ;;
      esac
      case "$host" in
        localhost|127.0.0.1|::1) return 0 ;;
      esac
      die "$url is plain http; only loopback is allowed for tests. Nothing was installed"
      ;;
    *) die "$url isn't an http(s) URL. Nothing was installed" ;;
  esac
}

fetch() {
  url=$1
  dest=$2
  require_safe_url "$url"
  proto='=https'
  case "$url" in
    http://*) proto='=http,https' ;;
  esac
  curl -fsSL --proto "$proto" --proto-redir "$proto" --connect-timeout 10 --max-time 180 -A "mux-install-release" -o "$dest" "$url" \
    || die "can't download $url. Nothing was installed"
}

# Collect up to 10 pages of repository releases into one JSON array.
fetch_release_pages() {
  dir=$1
  page=1
  printf '[' > "$dir/releases.json"
  first=1
  while [ "$page" -le 10 ]; do
    fetch "$API/repos/$REPO/releases?per_page=100&page=$page" "$dir/page.json"
    count=$(python3 - "$dir/page.json" <<'PY'
import json, sys
data = json.load(open(sys.argv[1], encoding="utf-8"))
print(len(data) if isinstance(data, list) else 0)
PY
)
    body=$(python3 - "$dir/page.json" <<'PY'
import json, sys
data = json.load(open(sys.argv[1], encoding="utf-8"))
if not isinstance(data, list):
    data = []
print(json.dumps(data)[1:-1])
PY
)
    if [ "$first" -eq 0 ] && [ -n "$body" ]; then
      printf ',' >> "$dir/releases.json"
    fi
    printf '%s' "$body" >> "$dir/releases.json"
    first=0
    if [ "$count" -lt 100 ]; then
      break
    fi
    page=$((page + 1))
  done
  printf ']\n' >> "$dir/releases.json"
}

main() {
  parse_args "$@"
  if [ -z "${PREFIX:-}" ]; then
    [ -n "${HOME:-}" ] || die 'HOME is not set; set PREFIX to the directory to install into. Nothing was installed'
    PREFIX=$HOME/.local/bin
  fi
  [ "$PREFIX" = "/" ] || PREFIX=${PREFIX%/}
  TARGET=$(target_for "$(uname -s)" "$(uname -m)") || exit 1
  if [ "$(uname -s)" = Linux ] && [ "$(linux_libc)" = musl ]; then
    die "no build for Linux/$(uname -m) (musl). Releases are glibc. Nothing was installed"
  fi
  require_safe_url "$API"
  require_safe_url "$DOWNLOAD_BASE"
  command -v curl >/dev/null 2>&1 || die 'curl is required. Nothing was installed'
  command -v tar >/dev/null 2>&1 || die 'tar is required. Nothing was installed'
  command -v python3 >/dev/null 2>&1 || die 'python3 is required to read the GitHub release list. Nothing was installed'

  workdir=$(mktemp -d "${TMPDIR:-/tmp}/mux-install.XXXXXX") || die "couldn't create a temp directory. Nothing was installed"
  trap 'rm -rf "$workdir"' EXIT
  trap 'rm -rf "$workdir"; exit 130' INT
  trap 'rm -rf "$workdir"; exit 143' TERM

  if [ -n "$INSTALL_VERSION" ]; then
    fetch "$API/repos/$REPO/releases/tags/${PREFIX_TAG}${INSTALL_VERSION}" "$workdir/releases.json"
  else
    fetch_release_pages "$workdir"
  fi
  version=$(select_version "$workdir/releases.json" "$INSTALL_VERSION") || exit 1
  archive="${PREFIX_TAG}${version}-${TARGET}.tar.gz"
  printf '==> mux %s (%s)\n' "$version" "$TARGET"
  fetch "$DOWNLOAD_BASE/${PREFIX_TAG}${version}/$archive" "$workdir/$archive"
  fetch "$DOWNLOAD_BASE/${PREFIX_TAG}${version}/$SUMS_NAME" "$workdir/$SUMS_NAME"
  verify_archive "$workdir/$archive" "$workdir/$SUMS_NAME"
  mkdir -p "$workdir/unpack"
  extract_binary "$workdir/$archive" "$workdir/unpack"
  chmod 0755 "$workdir/unpack/$BINARY"
  mkdir -p "$PREFIX" || die "can't create $PREFIX. Nothing was installed"
  probe=$(mktemp "$PREFIX/.$BINARY.check.XXXXXX") || die "can't stage a check binary in $PREFIX. Nothing was installed"
  if ! { cp "$workdir/unpack/$BINARY" "$probe" && chmod 0755 "$probe" && "$probe" --version >/dev/null 2>&1; }; then
    rm -f "$probe"
    die "the mux release binary doesn't run on this machine. Linux releases are glibc. Nothing was installed"
  fi
  rm -f "$probe"
  install_one "$workdir/unpack/$BINARY" "$BINARY"
  INSTALLED=$BINARY
  install_alias mux
  install_alias tmux-session-manager
  shown=$("$PREFIX/$BINARY" --version 2>/dev/null || true)
  [ -n "$shown" ] || shown="mux $version"
  printf '    installed %s (%s)\n' "$PREFIX/$BINARY" "$shown"
  printf '    aliases: %s/mux, %s/tmux-session-manager\n' "$PREFIX" "$PREFIX"
  printf 'upgrades: mux update\n'
  case ":${PATH:-}:" in
    *":$PREFIX:"*) ;;
    *) printf 'note: %s is not on PATH\n' "$PREFIX" ;;
  esac
}

if [ "${INSTALL_RELEASE_SOURCE_ONLY:-}" = 1 ]; then
  return 0 2>/dev/null || exit 0
fi
main "$@"
