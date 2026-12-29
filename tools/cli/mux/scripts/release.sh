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

# Print major minor patch for a plain x.y.z version. Prerelease is rejected
# for make release; release-please owns prereleases if they are ever used.
split_ver() {
  local v="$1"
  is_semver "$v" || die "invalid semver: $v"
  case "$v" in
    *-*) die "make release expects a plain X.Y.Z version, got $v" ;;
  esac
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
  local tag
  tag="$(git -C "$REPO" tag -l "${TAG_PREFIX}*" | sed "s/^${TAG_PREFIX}//" | grep -E '^[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n 1 || true)"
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
    text = re.sub(r"(?m)^## \[Unreleased\]\n*", "## [Unreleased]\n\n" + block, text, count=1)
else:
    if not text.startswith("# "):
        text = "# Changelog\n\n" + text
    parts = text.split("\n", 1)
    rest = parts[1] if len(parts) > 1 else ""
    text = parts[0] + "\n\n## [Unreleased]\n\n" + block + rest.lstrip("\n")
path.write_text(text)
PY
}

run_checks() {
  if [ "$SKIP_CHECKS" = "1" ]; then
    info "SKIP_CHECKS=1: skipping cargo test and clippy"
    return
  fi
  info "running cargo test and clippy for mux and tools/lib/update"
  (cd "$ROOT" && cargo test)
  (cd "$ROOT" && cargo clippy --all-targets -- -D warnings)
  (cd "$UPDATE_CRATE" && cargo test)
  (cd "$UPDATE_CRATE" && cargo clippy --all-targets -- -D warnings)
}

restore_if_dry() {
  if [ "$DRY_RUN" = "1" ]; then
    git -C "$REPO" checkout -- "$MANIFEST" "$LOCKFILE" "$CHANGELOG" >/dev/null 2>&1 || true
  fi
}

cd "$REPO"
ensure_clean
ensure_branch

current="$(cargo_version)"
[ -n "$current" ] || die "could not read version from $MANIFEST"
is_semver "$current" || die "Cargo.toml version is not valid semver: $current"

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

is_semver "$target" || die "invalid semver: $target"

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

read -r curM _ _ <<<"$(split_ver "$current")"
read -r newM _ _ <<<"$(split_ver "$target")"
if [ "$newM" -gt "$curM" ] && [ "$ALLOW_MAJOR" != "1" ]; then
  die "major bump $current -> $target needs Jim's explicit decision; re-run with ALLOW_MAJOR=1"
fi

info "current Cargo.toml version: $current"
info "target version: $target"
info "tag: $tag"

if [ "$already_bumped" -eq 1 ]; then
  info "Cargo.toml is already $target; tagging only"
  changelog_has_version "$target" || info "warning: CHANGELOG.md has no heading for $target"
else
  info "bumping Cargo.toml, Cargo.lock, and CHANGELOG.md"
  write_version "$target"
  refresh_lockfile
  write_changelog "$target"
fi

run_checks

if [ "$DRY_RUN" = "1" ]; then
  restore_if_dry
  info "DRY_RUN=1: would commit 'mux: release v${target}', create annotated tag $tag, and push to $REMOTE"
  if [ "$already_bumped" -eq 0 ]; then
    info "DRY_RUN=1: restored Cargo.toml, Cargo.lock, and CHANGELOG.md"
  fi
  exit 0
fi

if [ "$already_bumped" -eq 0 ]; then
  git -C "$REPO" add "$MANIFEST" "$LOCKFILE" "$CHANGELOG"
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
