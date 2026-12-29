# Changelog

All notable changes to mux are recorded here. release-please writes each
released version from Conventional Commits on `main`. Headings look like
`## [0.1.0](compare-url) (YYYY-MM-DD)` or `## 0.1.0 (YYYY-MM-DD)` for the
first release.

## 0.1.0 (2026-12-29)


### Features

* **mux:** add release-please, semver checks, and make release ([#13](https://github.com/jdurand/dotfiles/issues/13)) ([05fda75](https://github.com/jdurand/dotfiles/commit/05fda7547e5dbbf54457aa2be4fa1196f8111fe9))
* **mux:** github releases, install script, and self-update ([#11](https://github.com/jdurand/dotfiles/issues/11)) ([db25777](https://github.com/jdurand/dotfiles/commit/db25777bf8f41c20a571e39a2d6ac429e307b6f0))
* **mux:** native streaming picker for mux session manager ([#10](https://github.com/jdurand/dotfiles/issues/10)) ([55a0cd8](https://github.com/jdurand/dotfiles/commit/55a0cd82346c3cc8d2e4004e7e265a45a33a0eb3))

## [0.1.0] - 2026-12-28

- Native streaming picker with fuzzy search, preview, and theme colors.
- `mux`, `mux-session-manager`, and `tmux-session-manager` commands.
- GitHub Releases for macOS arm64/x86_64 and Linux x86_64/arm64.
- `mux update` and `mux update --check` install from those releases.
- Shared release helpers live in `tools/lib/update` (`cli-update`), a library rather than a CLI tool.
