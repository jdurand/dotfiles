# Changelog

All notable changes to mux are recorded here. release-please writes each
released version from Conventional Commits on `main`. Headings look like
`## [0.1.0](compare-url) (YYYY-MM-DD)` or `## 0.1.0 (YYYY-MM-DD)` for the
first release.

The first release is pinned to 0.1.0 and includes:

- Native streaming picker with fuzzy search, preview, and theme colors.
- `mux`, `mux-session-manager`, and `tmux-session-manager` commands.
- GitHub Releases for macOS arm64/x86_64 and Linux x86_64/arm64.
- `mux update` and `mux update --check` install from those releases.
- Shared release helpers live in `tools/lib/update` (`cli-update`), a library rather than a CLI tool.
