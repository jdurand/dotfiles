#!/usr/bin/env bash
# Drive guard-major-release.sh against a temp repo. Never talks to GitHub.
set -euo pipefail

SRC_ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
WORKDIR="$(mktemp -d "${TMPDIR:-/tmp}/mux-guard-test.XXXXXX")"
trap 'rm -rf "$WORKDIR"' EXIT

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
pass() { printf 'ok: %s\n' "$*"; }

REPO="$WORKDIR/repo"
mkdir -p "$REPO/tools/cli/mux"
cp "$SRC_ROOT/tools/cli/mux/scripts/guard-major-release.sh" "$WORKDIR/guard-major-release.sh"
chmod +x "$WORKDIR/guard-major-release.sh"

git -C "$REPO" init -q
git -C "$REPO" config user.name "Mux Guard Test"
git -C "$REPO" config user.email "mux-guard-test@example.com"

write_tree() {
  local cargo_ver="$1" release_as="$2"
  printf 'version = "%s"\n' "$cargo_ver" > "$REPO/tools/cli/mux/Cargo.toml"
  python3 - "$REPO/release-please-config.json" "$release_as" <<'PY'
import json, pathlib, sys
path, release_as = pathlib.Path(sys.argv[1]), sys.argv[2]
pkg = {"release-type": "rust"}
if release_as:
    pkg["release-as"] = release_as
path.write_text(json.dumps({"packages": {"tools/cli/mux": pkg}}, indent=2) + "\n")
PY
}

# The guard resolves the repo root from its own path, so run a copy placed
# at tools/cli/mux/scripts inside the temp repo.
install_guard() {
  mkdir -p "$REPO/tools/cli/mux/scripts"
  cp "$SRC_ROOT/tools/cli/mux/scripts/guard-major-release.sh" "$REPO/tools/cli/mux/scripts/guard-major-release.sh"
  chmod +x "$REPO/tools/cli/mux/scripts/guard-major-release.sh"
}

run_guard() {
  (cd "$REPO" && RELEASE_PR_TITLE="${RELEASE_PR_TITLE-}" RELEASE_TAG="${RELEASE_TAG-}" ./tools/cli/mux/scripts/guard-major-release.sh)
}

install_guard
write_tree "0.1.0" "0.1.0"
git -C "$REPO" add .
git -C "$REPO" commit -qm "baseline"
git -C "$REPO" tag mux-v0.1.0

# Merged major release PR: Cargo.toml is already 1.0.0 and no release PR is open.
write_tree "1.0.0" ""
if RELEASE_PR_TITLE="" run_guard >/tmp/mux-guard-merged.out 2>&1; then
  fail "merged unpinned major should refuse before tagging"
fi
grep -q "without release-as" /tmp/mux-guard-merged.out || fail "merged major message missing"
pass "merged unpinned major refused"

# The same bump is allowed when Jim pinned release-as.
write_tree "1.0.0" "1.0.0"
RELEASE_PR_TITLE="" run_guard >/tmp/mux-guard-pinned.out 2>&1 || {
  cat /tmp/mux-guard-pinned.out >&2
  fail "pinned major should pass"
}
pass "pinned major allowed"

# An open release PR can propose a major while Cargo.toml is still on 0.1.0.
write_tree "0.1.0" ""
if RELEASE_PR_TITLE="chore(main): release mux 1.0.0" run_guard >/tmp/mux-guard-open.out 2>&1; then
  fail "open unpinned major PR should refuse"
fi
pass "open unpinned major PR refused"

# A tag created by release-please is checked even if the local tree was not bumped.
write_tree "0.1.0" ""
if RELEASE_PR_TITLE="" RELEASE_TAG="mux-v1.0.0" run_guard >/tmp/mux-guard-tag.out 2>&1; then
  fail "unpinned major tag should refuse"
fi
pass "unpinned major tag refused"

# Ordinary minor releases stay allowed.
write_tree "0.2.0" ""
RELEASE_PR_TITLE="" run_guard >/tmp/mux-guard-minor.out 2>&1 || {
  cat /tmp/mux-guard-minor.out >&2
  fail "minor bump should pass"
}
pass "minor bump allowed"

echo "guard-major-release.sh tests passed"
