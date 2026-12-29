#!/usr/bin/env bash
# Drive scripts/release.sh against a temp clone and a bare remote.
# Never talks to the real origin.
set -euo pipefail

SRC_ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
WORKDIR="$(mktemp -d "${TMPDIR:-/tmp}/mux-release-test.XXXXXX")"
trap 'rm -rf "$WORKDIR"' EXIT

fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }
pass() { printf 'ok: %s\n' "$*"; }

git_init_identity() {
  git -C "$1" config user.name "Mux Release Test"
  git -C "$1" config user.email "mux-release-test@example.com"
}

# Bare remote plus a working clone of the current tree, including uncommitted
# release files so the test can run before the commit lands.
REMOTE="$WORKDIR/remote.git"
WORK="$WORKDIR/work"
git clone --bare "$SRC_ROOT" "$REMOTE" >/dev/null
git clone "$REMOTE" "$WORK" >/dev/null
git_init_identity "$WORK"

# Overlay the files under test from the source tree.
mkdir -p "$WORK/tools/cli/mux/scripts" "$WORK/tools/cli/mux/tests"
cp "$SRC_ROOT/tools/cli/mux/scripts/release.sh" "$WORK/tools/cli/mux/scripts/release.sh"
cp "$SRC_ROOT/tools/cli/mux/Makefile" "$WORK/tools/cli/mux/Makefile"
cp "$SRC_ROOT/tools/cli/mux/CHANGELOG.md" "$WORK/tools/cli/mux/CHANGELOG.md"
cp "$SRC_ROOT/tools/cli/mux/Cargo.toml" "$WORK/tools/cli/mux/Cargo.toml"
cp "$SRC_ROOT/tools/cli/mux/Cargo.lock" "$WORK/tools/cli/mux/Cargo.lock"
cp "$SRC_ROOT/.release-please-manifest.json" "$WORK/.release-please-manifest.json"
cp "$SRC_ROOT/release-please-config.json" "$WORK/release-please-config.json"
chmod +x "$WORK/tools/cli/mux/scripts/release.sh"

# Pin the fixture so later real releases do not break the fixed 0.2.0 cases.
python3 - "$WORK/tools/cli/mux/Cargo.toml" "$WORK/tools/cli/mux/Cargo.lock" <<'PY'
import pathlib, re, sys
toml, lock = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
toml.write_text(re.sub(r'(?m)^version = "[^"]+"', 'version = "0.1.0"', toml.read_text(), count=1))
text = lock.read_text()
parts = text.split("[[package]]")
out = [parts[0]]
for block in parts[1:]:
    if 'name = "mux-session-manager"' in block:
        block = re.sub(r'(?m)^version = "[^"]+"', 'version = "0.1.0"', block, count=1)
    out.append(block)
lock.write_text("[[package]]".join(out))
PY
git -C "$WORK" tag -l 'mux-v*' | while read -r tag; do
  [ -n "$tag" ] && git -C "$WORK" tag -d "$tag" >/dev/null
done
git -C "$REMOTE" tag -l 'mux-v*' | while read -r tag; do
  [ -n "$tag" ] && git -C "$REMOTE" tag -d "$tag" >/dev/null
done

git -C "$WORK" checkout -B main >/dev/null
git -C "$WORK" add tools/cli/mux/scripts/release.sh tools/cli/mux/Makefile tools/cli/mux/CHANGELOG.md tools/cli/mux/Cargo.toml tools/cli/mux/Cargo.lock .release-please-manifest.json release-please-config.json
if ! git -C "$WORK" diff --cached --quiet; then
  git -C "$WORK" commit -m "test: overlay release helper" >/dev/null
fi
git -C "$WORK" push origin main >/dev/null

export ALLOW_NON_MAIN=0
export SKIP_CHECKS=1
export RELEASE_REMOTE=origin

run_release() {
  (cd "$WORK/tools/cli/mux" && ./scripts/release.sh "$@")
}

# Dirty tree
printf 'dirty\n' >> "$WORK/tools/cli/mux/CHANGELOG.md"
if run_release >/tmp/mux-release-dirty.out 2>&1; then
  fail "dirty tree should refuse"
fi
grep -q "working tree is dirty" /tmp/mux-release-dirty.out || fail "dirty tree message missing"
git -C "$WORK" checkout -- tools/cli/mux/CHANGELOG.md
pass "dirty tree refused"

# Not on main
git -C "$WORK" checkout -b feature >/dev/null
if run_release >/tmp/mux-release-branch.out 2>&1; then
  fail "non-main branch should refuse"
fi
grep -q "must be cut from main" /tmp/mux-release-branch.out || fail "non-main message missing"
git -C "$WORK" checkout main >/dev/null
pass "non-main refused"

# Major refusal
if VERSION=1.0.0 run_release >/tmp/mux-release-major.out 2>&1; then
  fail "major bump should refuse without ALLOW_MAJOR=1"
fi
grep -q "Jim's explicit decision" /tmp/mux-release-major.out || fail "major refusal message missing"
pass "major bump refused"

# Invalid / not greater
if VERSION=0.0.1 run_release >/tmp/mux-release-old.out 2>&1; then
  fail "older version should refuse"
fi
pass "non-increasing version refused"

# Unreleased notes with backslashes must be copied literally into the new heading.
python3 - "$WORK/tools/cli/mux/CHANGELOG.md" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
text = path.read_text()
note = "## [Unreleased]\n\n- Handle regex `\\d+` and a literal `\\n`.\n\n"
path.write_text(text.replace("## [0.1.0]", note + "## [0.1.0]", 1))
PY
git -C "$WORK" add tools/cli/mux/CHANGELOG.md
git -C "$WORK" commit -m "test: unreleased changelog notes" >/dev/null

# Minor bump, local only
VERSION=0.2.0 NO_PUSH=1 run_release >/tmp/mux-release-minor.out 2>&1 || {
  cat /tmp/mux-release-minor.out >&2
  fail "minor release failed"
}
grep -q 'version = "0.2.0"' "$WORK/tools/cli/mux/Cargo.toml" || fail "Cargo.toml not bumped to 0.2.0"
grep -q 'name = "mux-session-manager"' "$WORK/tools/cli/mux/Cargo.lock" || fail "Cargo.lock missing package"
python3 - "$WORK/tools/cli/mux/Cargo.lock" <<'PY' || fail "Cargo.lock version not 0.2.0"
import pathlib, sys
text = pathlib.Path(sys.argv[1]).read_text().split("[[package]]")
ok = False
for block in text:
    if 'name = "mux-session-manager"' in block and 'version = "0.2.0"' in block:
        ok = True
raise SystemExit(0 if ok else 1)
PY
grep -Eq '^## \[0\.2\.0\]' "$WORK/tools/cli/mux/CHANGELOG.md" || fail "changelog missing 0.2.0 heading"
grep -Fq 'Handle regex `\d+` and a literal `\n`.' "$WORK/tools/cli/mux/CHANGELOG.md" || fail "changelog notes were not inserted literally"
python3 - "$WORK/release-please-config.json" <<'PY' || fail "stale release-as pin was not cleared"
import json, sys
pkg = json.load(open(sys.argv[1]))["packages"]["tools/cli/mux"]
raise SystemExit(0 if "release-as" not in pkg else 1)
PY
git -C "$WORK" log -1 --pretty=%s | grep -qx 'mux: release v0.2.0' || fail "commit message mismatch"
python3 - "$WORK/.release-please-manifest.json" <<'PY' || fail "manifest not updated to 0.2.0"
import json, sys
raise SystemExit(0 if json.load(open(sys.argv[1])).get("tools/cli/mux") == "0.2.0" else 1)
PY
git -C "$WORK" rev-parse -q --verify refs/tags/mux-v0.2.0 >/dev/null || fail "local tag mux-v0.2.0 missing"
if git -C "$REMOTE" rev-parse -q --verify refs/tags/mux-v0.2.0 >/dev/null; then
  fail "NO_PUSH=1 should not push the tag"
fi
pass "minor bump committed and tagged locally"

# Tag already exists
if VERSION=0.2.0 run_release >/tmp/mux-release-tag.out 2>&1; then
  fail "existing tag should refuse"
fi
grep -q "already exists" /tmp/mux-release-tag.out || fail "tag-exists message missing"
pass "existing tag refused"

# A future release-as pin must survive a lower manual release.
python3 - "$WORK/release-please-config.json" <<'PY'
import json, pathlib, sys
path = pathlib.Path(sys.argv[1])
config = json.loads(path.read_text())
config["packages"]["tools/cli/mux"]["release-as"] = "1.0.0"
path.write_text(json.dumps(config, indent=2) + "\n")
PY
git -C "$WORK" add release-please-config.json
git -C "$WORK" commit -m "test: pin a future major" >/dev/null

# Patch bump
BUMP=patch NO_PUSH=1 run_release >/tmp/mux-release-patch.out 2>&1 || {
  cat /tmp/mux-release-patch.out >&2
  fail "patch release failed"
}
grep -q 'version = "0.2.1"' "$WORK/tools/cli/mux/Cargo.toml" || fail "Cargo.toml not bumped to 0.2.1"
git -C "$WORK" rev-parse -q --verify refs/tags/mux-v0.2.1 >/dev/null || fail "local tag mux-v0.2.1 missing"
python3 - "$WORK/release-please-config.json" <<'PY' || fail "future release-as pin was cleared"
import json, sys
pkg = json.load(open(sys.argv[1]))["packages"]["tools/cli/mux"]
raise SystemExit(0 if pkg.get("release-as") == "1.0.0" else 1)
PY
pass "patch bump committed and tagged locally"

# Already bumped: tag only
python3 - "$WORK/tools/cli/mux/Cargo.toml" <<'PY'
import pathlib, re, sys
p = pathlib.Path(sys.argv[1])
p.write_text(re.sub(r'(?m)^version = "[^"]+"', 'version = "0.3.0"', p.read_text(), count=1))
PY
(cd "$WORK/tools/cli/mux" && cargo update -p mux-session-manager --offline >/dev/null)
printf '\n## [0.3.0] - 2026-12-29\n\n- already bumped\n' >> "$WORK/tools/cli/mux/CHANGELOG.md"
git -C "$WORK" add tools/cli/mux/Cargo.toml tools/cli/mux/Cargo.lock tools/cli/mux/CHANGELOG.md
git -C "$WORK" commit -m "chore(main): release mux 0.3.0" >/dev/null
NO_PUSH=1 run_release >/tmp/mux-release-tagonly.out 2>&1 || {
  cat /tmp/mux-release-tagonly.out >&2
  fail "already-bumped tag-only path failed"
}
grep -q "tagging only" /tmp/mux-release-tagonly.out || fail "tag-only message missing"
git -C "$WORK" rev-parse -q --verify refs/tags/mux-v0.3.0 >/dev/null || fail "tag-only did not create mux-v0.3.0"
grep -q 'version = "0.3.0"' "$WORK/tools/cli/mux/Cargo.toml" || fail "tag-only changed Cargo.toml"
python3 - "$WORK/.release-please-manifest.json" <<'PY' || fail "tag-only did not sync the release-please manifest"
import json, sys
raise SystemExit(0 if json.load(open(sys.argv[1])).get("tools/cli/mux") == "0.3.0" else 1)
PY
pass "already-bumped Cargo.toml tagged and manifest synced"

# DRY_RUN restores files
VERSION=0.3.1 DRY_RUN=1 run_release >/tmp/mux-release-dry.out 2>&1 || {
  cat /tmp/mux-release-dry.out >&2
  fail "dry run failed"
}
grep -q 'version = "0.3.0"' "$WORK/tools/cli/mux/Cargo.toml" || fail "DRY_RUN left Cargo.toml bumped"
if git -C "$WORK" rev-parse -q --verify refs/tags/mux-v0.3.1 >/dev/null; then
  fail "DRY_RUN created a tag"
fi
pass "DRY_RUN restored files and skipped the tag"

echo "release.sh tests passed"
