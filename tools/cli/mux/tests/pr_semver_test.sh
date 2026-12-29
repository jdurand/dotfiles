#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SH="$ROOT/scripts/pr-semver.sh"
fail() { printf 'FAIL: %s\n' "$*" >&2; exit 1; }

out="$("$SH" rewrite --title "mux: foo" --labels "semver:minor")"
[ "$out" = "feat(mux): foo" ] || fail "minor rewrite: $out"

out="$("$SH" rewrite --title "mux: foo" --labels "semver:patch")"
[ "$out" = "fix(mux): foo" ] || fail "patch rewrite: $out"

out="$("$SH" rewrite --title "feat(mux): foo" --labels "semver:minor")"
[ "$out" = "feat(mux): foo" ] || fail "idempotent rewrite: $out"

"$SH" check --title "feat(mux): add filter" --labels "" --files "tools/cli/mux/src/main.rs" >/dev/null
"$SH" check --title "fix: crash" --labels "" --files "tools/lib/update/src/lib.rs" >/dev/null
"$SH" check --title "whatever" --labels "" --files "README.md" >/dev/null
"$SH" rewrite --title "whatever" --labels "semver:major" --files "README.md" >/dev/null
"$SH" check --title "chore(main): release mux 0.1.0" --labels "" --files "tools/cli/mux/Cargo.toml" >/dev/null

if "$SH" check --title "feat(mux)!: break api" --labels "" --files "tools/cli/mux/src/main.rs" >/dev/null 2>&1; then
  fail "breaking title should fail"
fi

if "$SH" check --title "mux: foo" --labels "" --files "tools/cli/mux/Makefile" >/dev/null 2>&1; then
  fail "non-conventional title should fail"
fi

if "$SH" check --title "feat(mux): foo" --labels "semver:major" --files "tools/cli/mux/Makefile" >/tmp/pr-semver-major.out 2>&1; then
  fail "semver:major should fail"
fi
grep -q "Jim's manual decision" /tmp/pr-semver-major.out || fail "major message missing"

echo "pr-semver.sh tests passed"
