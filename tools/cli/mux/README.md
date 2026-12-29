# Mux Session Manager

High-performance tmux and Rex session manager with a hybrid plugin system combining built-in plugins (for speed) with dynamic plugin loading (for extensibility).

The project lives at `tools/cli/mux`. `mux-session-manager` is the current command. `mux` is the short name, and `tmux-session-manager` remains a compatibility command for existing tmux bindings. Release install and self-update use the shared `cli-update` library at `tools/lib/update`.

## Picker

The session picker is a native terminal UI. It draws immediately, accepts typing right away, and streams sessions in as plugins and backends finish. Fuzzy search is built in; `fzf` is not required.

The picker uses Nerd Font icons by default and follows the current `themes/*/palette.lua` colors when available. Pass `--no-icons`, set `NERD_FONT=0`, or set `"icons": false` in `ui_settings` for an ASCII fallback.

Remote Rex rows appear from cache first, then refresh in the background. Preview is rendered in-process, cached, and debounced. Toggle it with `Ctrl-p`.

### Keys

| Key | Action |
| --- | --- |
| `Enter` | Switch to the selected session |
| `Ctrl-x` | Kill the selected session. Confirm with `Enter` or `Ctrl-x`; `Esc` cancels |
| `Ctrl-r` | Rename the selected session |
| `Ctrl-n` | Create a new session |
| `Ctrl-s` | Start an inactive project in the background |
| `Ctrl-p` | Toggle preview |
| `Ctrl-u` | Check for a release, or install it when an update is already known |
| `?` | Help. In search, `?` opens help and is not added to the query |
| `Esc` | Close |

The footer shows one row of shortcut chips. On a narrow terminal or popup it drops lower-priority chips instead of clipping them, and `? help` stays visible.

`--no-popup` draws the picker in the current terminal. Without that flag, tmux opens the same picker in a popup.

`--backend mock` runs an in-process Rex-like backend for demos when Rex is not installed.

## Rex previous session

After you switch Rex sessions with Mux, the picker stars the session you just
left and puts it first. That includes local-to-local, local-to-remote, and
remote-to-local switches. Mux stores both servers and session IDs, so renaming
the previous session does not lose its place. Rex does not expose read-only
focus history, so Mux cannot track switches made outside the picker.

## Rex remotes

When using the Rex backend, configure remote Rex hosts in the Mux config
file. `$XDG_CONFIG_HOME/tmux-session-manager/config.json` wins when that
variable is set. Otherwise the file is
`~/Library/Application Support/tmux-session-manager/config.json` on macOS and
`~/.config/tmux-session-manager/config.json` on Linux. A `~/.config` file is
still read on macOS when the platform file is absent. Remote hosts are queried
in parallel with the local server. Remote sessions stay labelled as cyan
`↗ <session> (remote:<name>)` entries. Local sessions stay unlabelled.
The last successful remote listing is cached under the Mux cache directory:
`$XDG_CACHE_HOME/mux-session-manager` when set, otherwise
`~/Library/Caches/mux-session-manager` on macOS and
`~/.cache/mux-session-manager` on Linux.

If the picker opens from a remote Rex session, it runs on that remote host.
On a real Linux remote, `REX_SERVER` and `REX_CLIENT` are unset, `rex whoami`
reports that host's own Unix socket with `principal.transport` of `unix`, and
`rex home` says `this_machine: true`. That Unix socket looks local, and the
Mac server is not reachable from the remote. Rex for Mac runs `init.lua`
actions on the Mac, so the session-manager action snapshots the Mac's
`rex whoami` and `rex ls` and passes that snapshot to the picker. Mux merges
those local rows with the remote `rex ls` and preselects the previous local
session. A snapshot whose `host_id` differs from the live `whoami` host id is
remote context. Unix socket URLs are compared after decoding `%20`. Without a
snapshot, Mux falls back to the older origin lookup, which cannot see the Mac
from the remote. `mux-session-manager --info --backend rex` prints the
detected context, snapshot host, and whether each row came from the snapshot
or the live server.

Selecting a local session from the remote picker writes `MUX_REX_PICK_RESULT`
on the remote host. The Mac action reads that file with `rex.exec.session`
and selects the local session with a Mac-side `rex` command. Remote-to-remote
selection still happens in the picker. A reverse forward or a same-account
tailnet URL is not required for that switch.

```json
{
  "rex_remotes": [
    { "name": "studio", "server": "studio", "timeout_ms": 750 }
  ]
}
```

`server` accepts any Rex host label or endpoint accepted by `rex --server`.
Selecting a remote session selects it in an app client connected to that remote
host; if no app is connected there, the picker reports that explicitly.

## Features

- **Lightning Fast**: Native picker, first paint before discovery, concurrent plugin streaming
- **Plugin System**: Built-in plugins for core functionality + dynamic loading for extensibility
- **Session Types**: Active sessions, Git worktrees, Tmuxinator configs, scratch sessions
- **Native TUI**: Fuzzy search, in-process preview, and discoverable actions
- **Cross-Platform**: Works inside tmux (popup or `--no-popup`) and in Rex floating panes

## Install

Pre-built binaries are published for macOS arm64, macOS x86_64, Linux x86_64, and Linux arm64. The public repo needs no GitHub token.

```bash
curl -fsSL https://raw.githubusercontent.com/jdurand/dotfiles/main/tools/cli/mux/install-release.sh | sh
# pin a version
curl -fsSL https://raw.githubusercontent.com/jdurand/dotfiles/main/tools/cli/mux/install-release.sh | sh -s -- --version 0.1.0
```

The installer writes `mux-session-manager` to `~/.local/bin` (`PREFIX` overrides that directory), checks `SHA256SUMS` before unpacking, keeps the previous binary as `mux-session-manager.prev`, and replaces the file with a temp copy plus `mv`. It also links `mux` and `tmux-session-manager` to that binary.

From a checkout:

```bash
# latest GitHub Release
./install-release.sh

# build this tree
make install
# or
./install.sh
```

`make install` and `./install.sh` use the same swap as the release installer.

## Upgrade

```bash
mux update --check    # print the running and latest versions
mux update            # install the latest release over this binary
tmux-session-manager update --check
```

`mux update --version 0.1.0` installs a specific release. `--force` reinstalls the version already running.

The picker reads a fresh update cache as it opens and, when that cache is missing or older than six hours, checks GitHub in the background after the first frame. A newer release shows `Update vX.Y.Z available — press ^u to update`. `Ctrl-u` checks immediately when no update is known, then installs on a second press. After the picker closes, mux may still print one line on stderr when a cached check found a newer release and the picker did not already show or install it. Set `MUX_NO_UPDATE_CHECK=1` to skip automatic checks and that notice. `Ctrl-u` and `mux update` still work.

## Version

```bash
mux --version
mux --info
```

`--version` comes from `Cargo.toml`. `--info` also prints the git hash, build time, and target recorded at compile time.

## Quick Start

### 1. Install Rust

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source ~/.cargo/env
```

### 2. Build

```bash
make
# OR
cargo build --release && cp target/release/mux-session-manager bin/
```

### 3. Run

```bash
# Interactive session selector
./bin/mux-session-manager

# Check system health
./bin/mux-session-manager --doctor

# Show debug info
./bin/mux-session-manager --info
```

## Build System

The project includes a comprehensive Makefile for easy building:

```bash
make                # Build optimized release version
make build-debug    # Build debug version (faster compilation)
make run            # Build and run interactively
make doctor         # Run health check
make info           # Show session manager info
make test           # Run test suite
make clean          # Clean build artifacts
make install        # Install to ~/.local/bin (PREFIX override)
make watch          # Watch for changes and rebuild
```

## Cutting a release

release-please is the normal path. After a squash merge to `main`, it opens or updates one rolling PR titled `chore(main): release mux X.Y.Z`. That PR bumps `tools/cli/mux/Cargo.toml`, refreshes `Cargo.lock`, and writes `CHANGELOG.md`. Merging it makes release-please create the `mux-vX.Y.Z` tag and a draft GitHub Release. `.github/workflows/release-please.yml` then calls the reusable `Release CLI tools` workflow, which builds the four archives, uploads them plus `SHA256SUMS`, and publishes the draft. Install and `mux update` ignore drafts, so they never see a release before the assets exist.

PRs that touch `tools/cli/mux` or `tools/lib/update` need a `semver:minor` or `semver:patch` label, or a Conventional title (`feat(mux): …`, `fix(mux): …`). The `PR semver` workflow rewrites the title from the label. `semver:major` is rejected. Squash-merge with the default commit message set to the PR title, because release-please reads commits on `main`.

release-please has no extra-paths option. The package path is `tools/cli/mux`, so a commit that only touches `tools/lib/update` does not open a release PR. The squash commit must also change a file under `tools/cli/mux`. A `Release-As:` footer alone is not enough, because release-please drops commits that touch no files in the package path before it reads footers.

### Manual fallback: `make release`

Use this when release-please is unavailable. From a clean `main` checkout:

```bash
make release VERSION=0.2.0
make release BUMP=minor          # or BUMP=patch
make release                     # Cargo.toml already bumped: tag and push only
DRY_RUN=1 make release BUMP=patch
NO_PUSH=1 make release VERSION=0.2.0
ALLOW_MAJOR=1 make release VERSION=1.0.0
```

The helper refuses a dirty tree, a branch other than `main`, an invalid or non-increasing version, and a tag that already exists locally or on the remote. A major bump needs `ALLOW_MAJOR=1` and is the maintainer's decision, including when `Cargo.toml` was already bumped to the next major. The helper also updates `.release-please-manifest.json` so a later release-please run does not propose the same version again, and it drops a plain `release-as` pin that is at or below the version just released. A later pin, such as `1.0.0` while releasing `0.2.0`, stays in place. `DRY_RUN=1` does everything except commit, tag, and push, and restores the files even if a check fails. `NO_PUSH=1` commits and tags locally only.

## Architecture

### Core Components

- **`core/backend.rs`**: Backend-neutral session API
- **`core/tmux.rs`** / **`core/rex.rs`**: Async tmux and Rex API wrappers
- **`core/session.rs`**: Session data structures
- **`picker/`**: Native TUI, fuzzy matching, streaming list, and preview
- **`plugins/`**: Plugin system and implementations
- **`config.rs`**: Configuration management

### Plugin System

**Built-in Plugins** (compile-time, maximum performance):
- `active`: Currently active tmux sessions
- `worktree`: Git worktree sessions
- `scratch`: Temporary/scratch sessions
- `tmuxinator`: Tmuxinator configuration sessions; Rex natively compiles supported YAML into sessions, windows, and panes

**Dynamic Plugins** (runtime loading):
- Drop `.so`/`.dylib` files in the Mux plugin directory beside the config file
  (`~/Library/Application Support/tmux-session-manager/plugins` on macOS,
  `~/.config/tmux-session-manager/plugins` on Linux, or under
  `$XDG_CONFIG_HOME` when that variable is set)
- No recompilation needed for new plugins
- Example template: `make plugin-template`

### Session Priority System

Sessions are ordered by plugin priority (lower number = higher priority):

- **Priority 0**: Previous/recent session
- **Priority 5**: Worktree sessions
- **Priority 10**: Active tmux sessions
- **Priority 50**: Tmuxinator configuration sessions
- **Priority 999**: Scratch/temporary sessions (lowest priority)

Within each priority level, sessions are sorted by last-attached timestamp (most recent first).
