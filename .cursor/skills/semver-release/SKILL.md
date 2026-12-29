---
name: semver-release
description: Classify mux and cli-update changes as minor or patch, apply the matching semver label or Conventional PR title, and leave version bumps and tags to release-please. Use when editing tools/cli/mux or tools/lib/update.
---

# Semver for mux

release-please owns the version bump. Agents classify the change, label or title the PR, and do not tag or publish a release unless Jim asks.

## Classify as you work

While editing `tools/cli/mux` or `tools/lib/update` (the shared library mux uses):

| Change | Level | Label | Title |
| --- | --- | --- | --- |
| New user-visible feature, flag, command, or behavior | minor (`0.1.0` → `0.2.0`) | `semver:minor` | `feat(mux): …` |
| Bug fix, perf tweak, refactor, docs, or small polish | patch (`0.1.0` → `0.1.1`) | `semver:patch` | `fix(mux): …` |
| Breaking change | still minor before 1.0; never major | `semver:minor` and flag it in the PR | `feat(mux): …` |

The bump for a PR is the highest of its changes. One new flag plus a bug fix is minor.

Never pick a major bump. Major happens only when Jim sets `release-as` in `release-please-config.json` or runs `make release VERSION=1.0.0 ALLOW_MAJOR=1`. If a change looks breaking, say so in the PR description and ask.

## What to put on the PR

1. Apply `semver:minor` or `semver:patch`, or write a Conventional title (`feat`, `fix`, `perf`, `refactor`, `docs`, `chore`, `ci`, `build`, `test`, optional scope).
2. The `PR semver` workflow rewrites `mux: foo` to `feat(mux): foo` or `fix(mux): foo` when a semver label is present.
3. Squash-merge to `main` with the default commit message set to the PR title. release-please reads that commit.
4. Do not bump `Cargo.toml` yourself. After merge, release-please opens or updates one rolling `chore(main): release mux X.Y.Z` PR.

`tools/lib/update` is outside the release-please package path. A PR that only touches that library still needs a Conventional title or semver label, and the squash commit must also change a file under `tools/cli/mux` if release-please should pick it up. A `Release-As:` footer alone does not help: release-please ignores commits that touch no files in the package path. Prefer a mux changelog note when the library change affects mux.

## Releases

- First release is pinned to `mux-v0.1.0` via `release-as`. After that tag exists, remove `release-as` from `release-please-config.json`.
- Merging the release-please PR creates the `mux-v*` tag and GitHub Release. `release-please.yml` then builds and attaches the binaries.
- Do not push a `mux-v*` tag or run `make release` unless Jim asks.
- `make release` is the manual fallback. Tags pushed with Jim's credentials start `release-cli.yml`.

## Examples

- Fitting the picker footer chips to the terminal width: patch. Label `semver:patch` or title `fix(mux): fit footer chips`.
- Adding `mux update` and `mux update --check`: minor. Label `semver:minor` or title `feat(mux): add mux update`.
- A `tools/lib/update` checksum fix that mux ships: patch, and make sure the squash commit is visible to release-please.
