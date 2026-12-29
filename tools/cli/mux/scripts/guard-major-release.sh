#!/usr/bin/env bash
# Fail if release-please opened a major bump that Jim did not pin with release-as.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
CONFIG="$ROOT/release-please-config.json"
MANIFEST="$ROOT/.release-please-manifest.json"

current="$(python3 - "$MANIFEST" <<'PY'
import json, sys
print(json.load(open(sys.argv[1])).get("tools/cli/mux", "0.0.0"))
PY
)"
release_as="$(python3 - "$CONFIG" <<'PY'
import json, sys
pkg = json.load(open(sys.argv[1]))["packages"]["tools/cli/mux"]
print(pkg.get("release-as") or "")
PY
)"

title="$(gh pr list --state open --json title --jq '.[] | select(.title | startswith("chore(main): release mux ")) | .title' | head -n 1 || true)"
if [ -z "$title" ]; then
  echo "no open mux release PR"
  exit 0
fi

proposed="${title##* }"
cur_major="${current%%.*}"
new_major="${proposed%%.*}"
if [ "$new_major" -gt "$cur_major" ] && [ "$release_as" != "$proposed" ]; then
  printf 'release-please proposed major %s from %s without release-as. Majors need Jim'"'"'s explicit decision.\n' "$proposed" "$current" >&2
  exit 1
fi
printf 'release PR %s is within the manual-major policy\n' "$proposed"
