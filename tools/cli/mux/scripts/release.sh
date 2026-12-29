#!/usr/bin/env bash
# Manual mux release fallback. Prefer merging the release-please PR.
#
#   make release VERSION=0.2.0
#   make release BUMP=minor
#   make release                  # Cargo.toml already bumped: tag only
#   DRY_RUN=1 make release BUMP=patch
#   NO_PUSH=1 make release VERSION=0.2.0
#   ALLOW_MAJOR=1 make release VERSION=1.0.0
#
# Test-only overrides: ALLOW_NON_MAIN=1, SKIP_CHECKS=1, RELEASE_REMOTE=...
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REPO="$(cd "$ROOT/../../.." && pwd)"
MANIFEST="$ROOT/Cargo.toml"
LOCKFILE="$ROOT/Cargo.lock"
CHANGELOG="$ROOT/CHANGELOG.md"
RP_MANIFEST="$REPO/.release-please-manifest.json"
RP_CONFIG="$REPO/release-please-config.json"
UPDATE_CRATE="$REPO/tools/lib/update"
TAG_PREFIX="mux-v"
REMOTE="${RELEASE_REMOTE:-origin}"

VERSION="${VERSION:-}"
BUMP="${BUMP:-}"
ALLOW_MAJOR="${ALLOW_MAJOR:-0}"
DRY_RUN="${DRY_RUN:-0}"
NO_PUSH="${NO_PUSH:-0}"
ALLOW_NON_MAIN="${ALLOW_NON_MAIN:-0}"
SKIP_CHECKS="${SKIP_CHECKS:-0}"

die() { printf 'release: %s\n' "$*" >&2; exit 1; }
info() { printf 'release: %s\n' "$*"; }

is_semver() {
  printf '%s\n' "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'
}

is_plain_version() {
  printf '%s\n' "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'
}

require_plain_version() {
  local v="$1" label="$2"
  is_plain_version "$v" || die "$label must be a plain X.Y.Z version, got $v"
}

# Print major minor patch for a plain x.y.z version. Call require_plain_version
# in the main shell first: die inside this command substitution would not stop
# the caller.
split_ver() {
  local v="$1"
  printf '%s %s %s\n' "${v%%.*}" "$(printf '%s' "$v" | cut -d. -f2)" "${v##*.}"
}

cmp_ver() {
  # stdout: -1, 0, 1 for a<b, a==b, a>b
  local a="$1" b="$2"
  local aM am ap bM bm bp
  read -r aM am ap <<<"$(split_ver "$a")"
  read -r bM bm bp <<<"$(split_ver "$b")"
  if [ "$aM" -ne "$bM" ]; then
    [ "$aM" -lt "$bM" ] && echo -1 || echo 1
    return
  fi
  if [ "$am" -ne "$bm" ]; then
    [ "$am" -lt "$bm" ] && echo -1 || echo 1
    return
  fi
  if [ "$ap" -ne "$bp" ]; then
    [ "$ap" -lt "$bp" ] && echo -1 || echo 1
    return
  fi
  echo 0
}

bump_ver() {
  local cur="$1" kind="$2"
  local M m p
  read -r M m p <<<"$(split_ver "$cur")"
  case "$kind" in
    patch) printf '%s.%s.%s\n' "$M" "$m" "$((p + 1))" ;;
    minor) printf '%s.%s.0\n' "$M" "$((m + 1))" ;;
    major) printf '%s.0.0\n' "$((M + 1))" ;;
    *) die "BUMP must be patch, minor, or major" ;;
  esac
}

cargo_version() {
  sed -n 's/^version = "\(.*\)"/\1/p' "$MANIFEST" | head -n 1
}

latest_released() {
  local local_tags remote_tags tag
  local_tags="$(git -C "$REPO" tag -l "${TAG_PREFIX}*" | sed "s/^${TAG_PREFIX}//" || true)"
  remote_tags="$(git -C "$REPO" ls-remote --tags "$REMOTE" "refs/tags/${TAG_PREFIX}*" | awk '{print $2}' | sed 's#refs/tags/##' | sed "s/\\^{}//" | sed "s/^${TAG_PREFIX}//" || true)"
  tag="$(printf '%s\n%s\n' "$local_tags" "$remote_tags" | grep -E '^[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n 1 || true)"
  printf '%s\n' "$tag"
}

changelog_has_version() {
  local ver="$1"
  grep -Eq "^## \\[?${ver}(\\]| |$)" "$CHANGELOG"
}

ensure_clean() {
  if [ -n "$(git -C "$REPO" status --porcelain)" ]; then
    die "working tree is dirty; commit or stash first"
  fi
}

ensure_branch() {
  local branch
  branch="$(git -C "$REPO" rev-parse --abbrev-ref HEAD)"
  if [ "$branch" != "main" ] && [ "$ALLOW_NON_MAIN" != "1" ]; then
    die "releases must be cut from main (now on $branch); set ALLOW_NON_MAIN=1 only for tests"
  fi
}

tag_exists() {
  local tag="$1"
  if git -C "$REPO" rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    return 0
  fi
  if git -C "$REPO" ls-remote --tags "$REMOTE" "refs/tags/$tag" | grep -q .; then
    return 0
  fi
  return 1
}

refresh_lockfile() {
  if command -v cargo >/dev/null 2>&1; then
    (cd "$ROOT" && cargo update -p mux-session-manager --offline) || (cd "$ROOT" && cargo check --offline)
  else
    die "cargo is required to refresh Cargo.lock"
  fi
}

write_version() {
  local ver="$1"
  python3 - "$MANIFEST" "$ver" <<'PY'
import pathlib, re, sys
path, ver = pathlib.Path(sys.argv[1]), sys.argv[2]
text = path.read_text()
new, n = re.subn(r'(?m)^version = "[^"]+"', f'version = "{ver}"', text, count=1)
if n != 1:
    raise SystemExit("could not bump version in Cargo.toml")
path.write_text(new)
PY
}

write_changelog() {
  local ver="$1"
  local today
  today="$(date +%Y-%m-%d)"
  python3 - "$CHANGELOG" "$ver" "$today" <<'PY'
import pathlib, re, sys
path, ver, today = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3]
text = path.read_text() if path.exists() else "# Changelog\n"
heading = f"## [{ver}] - {today}"
if re.search(rf"(?m)^## \[?{re.escape(ver)}(\]| |$)", text):
    path.write_text(text)
    raise SystemExit(0)

unreleased = re.search(r"(?ms)^## \[Unreleased\][^\n]*\n(.*?)(?=^## |\Z)", text)
moved = ""
if unreleased:
    moved = unreleased.group(1).strip()
    text = text[: unreleased.start()] + "## [Unreleased]\n\n" + text[unreleased.end() :]

block = heading + "\n"
if moved:
    block += "\n" + moved + "\n"
block += "\n"

if re.search(r"(?m)^## \[Unreleased\]", text):
    replacement = "## [Unreleased]\n\n" + block
    text = re.sub(r"(?m)^## \[Unreleased\]\n*", lambda _match: replacement, text, count=1)
else:
    match = re.search(r"(?m)^## ", text)
    if match:
        text = text[: match.start()] + block + text[match.start() :]
    else:
        text = text.rstrip() + "\n\n" + block
path.write_text(text)
PY
}

run_checks() {
  if [ "$SKIP_CHECKS" = "1" ]; then
    info "SKIP_CHECKS=1: skipping cargo test and clippy"
    return
  fi
  info "running cargo test and clippy for mux and tools/lib/update"
  (cd "$ROOT" && cargo test --locked)
  (cd "$ROOT" && cargo clippy --locked --all-targets -- -D warnings)
  (cd "$UPDATE_CRATE" && cargo test --locked)
  (cd "$UPDATE_CRATE" && cargo clippy --locked --all-targets -- -D warnings)
}

restore_if_dry() {
  if [ "$DRY_RUN" = "1" ]; then
    git -C "$REPO" checkout -- "$MANIFEST" "$LOCKFILE" "$CHANGELOG" "$RP_MANIFEST" "$RP_CONFIG" >/dev/null 2>&1 || true
  fi
}

sync_release_please() {
  local ver="$1"
  python3 - "$RP_MANIFEST" "$RP_CONFIG" "$ver" <<'PY'
import json, pathlib, re, sys
manifest_path, config_path, ver = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3]
manifest = json.loads(manifest_path.read_text()) if manifest_path.exists() else {}
manifest["tools/cli/mux"] = ver
manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
if config_path.exists():
    config = json.loads(config_path.read_text())
    pkg = config.get("packages", {}).get("tools/cli/mux", {})
    pin = pkg.get("release-as")
    if isinstance(pin, str) and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", pin):
        pin_parts = tuple(int(part) for part in pin.split("."))
        ver_parts = tuple(int(part) for part in ver.split("."))
        if pin_parts <= ver_parts:
            pkg.pop("release-as", None)
            config_path.write_text(json.dumps(config, indent=2) + "\n")
PY
}

cd "$REPO"
ensure_clean
ensure_branch
if [ "$DRY_RUN" = "1" ]; then
  trap restore_if_dry EXIT
fi

current="$(cargo_version)"
[ -n "$current" ] || die "could not read version from $MANIFEST"
require_plain_version "$current" "Cargo.toml version"
if [ -n "$VERSION" ]; then
  require_plain_version "$VERSION" "VERSION"
fi

released="$(latest_released)"
already_bumped=0
target=""

if [ -n "$VERSION" ] && [ -n "$BUMP" ]; then
  computed="$(bump_ver "$current" "$BUMP")"
  # If Cargo.toml is already at VERSION, BUMP is ignored for the tag-only path.
  if [ "$current" != "$VERSION" ] && [ "$computed" != "$VERSION" ]; then
    die "VERSION=$VERSION does not match BUMP=$BUMP from $current (would be $computed)"
  fi
fi

if [ -n "$VERSION" ]; then
  target="$VERSION"
elif [ -n "$BUMP" ]; then
  if [ -n "$released" ] && [ "$(cmp_ver "$current" "$released")" -gt 0 ]; then
    # Cargo.toml is already ahead of the last tag: tag that version.
    target="$current"
    already_bumped=1
  elif [ -z "$released" ] && changelog_has_version "$current"; then
    target="$current"
    already_bumped=1
  else
    target="$(bump_ver "$current" "$BUMP")"
  fi
else
  if [ -n "$released" ]; then
    if [ "$(cmp_ver "$current" "$released")" -gt 0 ]; then
      target="$current"
      already_bumped=1
    else
      die "Cargo.toml $current is not ahead of last release $released; pass VERSION= or BUMP="
    fi
  else
    # First release: Cargo.toml already holds the version to tag.
    target="$current"
    already_bumped=1
  fi
fi

require_plain_version "$target" "target version"

if [ "$already_bumped" -eq 0 ]; then
  if [ "$(cmp_ver "$target" "$current")" -le 0 ]; then
    if [ "$target" = "$current" ]; then
      already_bumped=1
    else
      die "new version $target is not greater than current $current"
    fi
  fi
fi

tag="${TAG_PREFIX}${target}"
if tag_exists "$tag"; then
  die "tag $tag already exists locally or on $REMOTE"
fi

if [ -n "$released" ] && [ "$(cmp_ver "$target" "$released")" -le 0 ]; then
  die "new version $target is not greater than last release $released"
fi

released_major=0
if [ -n "$released" ]; then
  read -r released_major _ _ <<<"$(split_ver "$released")"
fi
read -r newM _ _ <<<"$(split_ver "$target")"
if [ "$newM" -gt "$released_major" ] && [ "$ALLOW_MAJOR" != "1" ]; then
  die "major bump ${released:-0.0.0} -> $target needs Jim's explicit decision; re-run with ALLOW_MAJOR=1"
fi

info "current Cargo.toml version: $current"
info "target version: $target"
info "tag: $tag"

if [ "$already_bumped" -eq 1 ]; then
  info "Cargo.toml is already $target; tagging only"
  changelog_has_version "$target" || die "CHANGELOG.md has no heading for $target"
else
  info "bumping Cargo.toml, Cargo.lock, and CHANGELOG.md"
  write_version "$target"
  refresh_lockfile
  write_changelog "$target"
fi
sync_release_please "$target"

run_checks

if [ "$DRY_RUN" = "1" ]; then
  info "DRY_RUN=1: would commit the release files, create annotated tag $tag, and push to $REMOTE"
  exit 0
fi

git -C "$REPO" add "$MANIFEST" "$LOCKFILE" "$CHANGELOG" "$RP_MANIFEST" "$RP_CONFIG"
if ! git -C "$REPO" diff --cached --quiet; then
  git -C "$REPO" commit -m "mux: release v${target}"
fi

git -C "$REPO" tag -a "$tag" -m "mux ${target}"
info "created annotated tag $tag"

if [ "$NO_PUSH" = "1" ]; then
  info "NO_PUSH=1: left commit and tag local"
  exit 0
fi

git -C "$REPO" push "$REMOTE" HEAD
git -C "$REPO" push "$REMOTE" "$tag"
info "pushed commit and $tag to $REMOTE"
info "a tag pushed with your own credentials starts release-cli.yml"
