#!/usr/bin/env bash
# Fail if a mux release would bump the major version without release-as.
# Compare candidates with the last mux-v* tag, not the release-please manifest:
# merging the release PR updates that manifest before this workflow runs.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
CONFIG="$ROOT/release-please-config.json"
CARGO="$ROOT/tools/cli/mux/Cargo.toml"
TAG_PREFIX="mux-v"

release_as="$(python3 - "$CONFIG" <<'PY'
import json, sys
pkg = json.load(open(sys.argv[1]))["packages"]["tools/cli/mux"]
print(pkg.get("release-as") or "")
PY
)"

cargo_version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$CARGO" | head -n 1)"

plain_version() {
  printf '%s\n' "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'
}

cmp_plain() {
  # stdout: -1, 0, 1 for a<b, a==b, a>b
  python3 - "$1" "$2" <<'PY'
import sys
def parts(v):
    return tuple(int(p) for p in v.split("."))
a, b = parts(sys.argv[1]), parts(sys.argv[2])
print((a > b) - (a < b))
PY
}

last_released="$(git -C "$ROOT" tag -l "${TAG_PREFIX}*" | sed "s/^${TAG_PREFIX}//" | grep -E '^[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n 1 || true)"
if [ -z "$last_released" ]; then
  last_released="0.0.0"
fi

if [ -n "${RELEASE_PR_TITLE+x}" ]; then
  title="$RELEASE_PR_TITLE"
else
  title="$(gh pr list --state open --json title --jq '.[] | select(.title | startswith("chore(main): release mux ")) | .title' | head -n 1 || true)"
fi

candidates=()
add_candidate() {
  local ver="$1"
  [ -n "$ver" ] || return 0
  ver="${ver#"$TAG_PREFIX"}"
  if ! plain_version "$ver"; then
    printf 'mux release candidate %s is not a plain X.Y.Z version\n' "$ver" >&2
    exit 1
  fi
  candidates+=("$ver")
}

if [ -n "$cargo_version" ] && plain_version "$cargo_version" && [ "$(cmp_plain "$cargo_version" "$last_released")" -gt 0 ]; then
  add_candidate "$cargo_version"
fi
if [ -n "${RELEASE_TAG:-}" ]; then
  add_candidate "$RELEASE_TAG"
fi
if [ -n "$title" ]; then
  add_candidate "${title##* }"
fi

if [ "${#candidates[@]}" -eq 0 ]; then
  echo "no mux release candidate"
  exit 0
fi

released_major="${last_released%%.*}"
status=0
for proposed in "${candidates[@]}"; do
  new_major="${proposed%%.*}"
  if [ "$new_major" -gt "$released_major" ] && [ "$release_as" != "$proposed" ]; then
    printf 'release-please proposed major %s from %s without release-as. Majors need Jim'"'"'s explicit decision.\n' "$proposed" "$last_released" >&2
    status=1
  else
    printf 'release candidate %s is within the manual-major policy\n' "$proposed"
  fi
done
exit "$status"
