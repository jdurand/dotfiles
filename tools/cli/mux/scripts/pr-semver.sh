#!/usr/bin/env bash
# Check or rewrite a PR title so the squash commit on main is Conventional.
# Usage:
#   pr-semver.sh check  --title TITLE --labels CSV [--files CSV]
#   pr-semver.sh rewrite --title TITLE --labels CSV
# Labels are comma-separated. Files are optional; when given, PRs that touch
# neither tools/cli/mux nor tools/lib/update are skipped.
set -euo pipefail

MODE="${1:-}"
shift || true

TITLE=""
LABELS=""
FILES=""

while [ $# -gt 0 ]; do
  case "$1" in
    --title) TITLE="${2:-}"; shift 2 ;;
    --labels) LABELS="${2:-}"; shift 2 ;;
    --files) FILES="${2:-}"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

die() { printf '%s\n' "$*" >&2; exit 1; }

has_label() {
  local want="$1"
  local IFS=','
  local label
  for label in $LABELS; do
    label="$(printf '%s' "$label" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')"
    if [ "$label" = "$want" ]; then
      return 0
    fi
  done
  return 1
}

touches_mux() {
  if [ -z "$FILES" ]; then
    return 0
  fi
  local IFS=','
  local file
  for file in $FILES; do
    file="$(printf '%s' "$file" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')"
    case "$file" in
      tools/cli/mux|tools/cli/mux/*|tools/lib/update|tools/lib/update/*) return 0 ;;
    esac
  done
  return 1
}

conventional_re='^(feat|fix|perf|refactor|docs|chore|ci|build|test)(\([A-Za-z0-9._/-]+\))?!?: .+'

is_conventional() {
  printf '%s\n' "$TITLE" | grep -Eq "$conventional_re"
}

strip_mux_prefix() {
  local t="$1"
  case "$t" in
    mux:\ *|mux:*) printf '%s\n' "${t#mux:}" | sed 's/^[[:space:]]*//' ;;
    *) printf '%s\n' "$t" ;;
  esac
}

rewrite_title() {
  local kind="$1"
  local desc
  if is_conventional; then
    # Keep an already Conventional title, but force the type to match the label.
    desc="$(printf '%s\n' "$TITLE" | sed -E 's/^[a-z]+(\([^)]+\))?!?: //')"
  else
    desc="$(strip_mux_prefix "$TITLE")"
  fi
  [ -n "$desc" ] || die "PR title is empty after rewrite"
  printf '%s(mux): %s\n' "$kind" "$desc"
}

if [ "$MODE" != "check" ] && [ "$MODE" != "rewrite" ]; then
  die "usage: pr-semver.sh check|rewrite --title TITLE --labels CSV [--files CSV]"
fi

[ -n "$TITLE" ] || die "missing --title"

if ! touches_mux; then
  echo "skip: PR does not touch tools/cli/mux or tools/lib/update"
  exit 0
fi

if printf '%s\n' "$TITLE" | grep -Eq '^[a-z]+(\([^)]+\))?!: '; then
  die "breaking titles (type!:) are not allowed. Major bumps are Jim's manual decision (release-as or make release ALLOW_MAJOR=1)."
fi

if has_label "semver:major"; then
  die "semver:major is not allowed. Major bumps are Jim's manual decision (release-as or make release ALLOW_MAJOR=1)."
fi

minor=0
patch=0
has_label "semver:minor" && minor=1
has_label "semver:patch" && patch=1

if [ "$minor" -eq 1 ] && [ "$patch" -eq 1 ]; then
  die "use only one of semver:minor or semver:patch"
fi

if [ "$MODE" = "rewrite" ]; then
  if [ "$minor" -eq 1 ]; then
    rewrite_title feat
    exit 0
  fi
  if [ "$patch" -eq 1 ]; then
    rewrite_title fix
    exit 0
  fi
  printf '%s\n' "$TITLE"
  exit 0
fi

if [ "$minor" -eq 1 ] || [ "$patch" -eq 1 ]; then
  if [ "$minor" -eq 1 ]; then
    expected="$(rewrite_title feat)"
  else
    expected="$(rewrite_title fix)"
  fi
  if [ "$TITLE" != "$expected" ]; then
    die "PR title should be '$expected' to match the semver label (squash commit must be Conventional)"
  fi
  echo "ok: title matches semver label"
  exit 0
fi

if is_conventional; then
  echo "ok: Conventional Commit title"
  exit 0
fi

die "PR title must be Conventional Commits (feat/fix/perf/refactor/docs/chore/ci/build/test, optional scope), or add label semver:minor / semver:patch. Example: feat(mux): add picker filter"
