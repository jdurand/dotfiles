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
| `Ctrl-x` | Kill the selected session |
| `Ctrl-r` | Rename the selected session |
| `Ctrl-n` | Create a new session |
| `Ctrl-s` | Start an inactive project in the background |
| `Ctrl-p` | Toggle preview |
| `?` | Help. In search, `?` opens help and is not added to the query |
| `Esc` | Close |

The footer shows one row of shortcut chips. On a narrow terminal or popup it drops lower-priority chips instead of clipping them, and `? help` stays visible.

`--no-popup` draws the picker in the current terminal. Without that flag, tmux opens the same picker in a popup.

`--backend mock` runs an in-process Rex-like backend for demos when Rex is not installed.

## Rex previous session

After you switch between local Rex sessions with Mux, the picker stars the
session you just left and puts it first. Mux stores the switch by session ID,
so renaming the previous session does not lose its place. Rex does not expose
read-only focus history, so Mux cannot track switches made outside the picker.

## Rex remotes

When using the Rex backend, configure remote Rex hosts in
`~/.config/tmux-session-manager/config.json`. They are queried in parallel
with the local server. Remote sessions are appended after local candidates and
shown as cyan `↗ <session> (remote:<name>)` entries.
The last successful remote listing is cached, so later picker launches show
remote rows immediately while refreshing them in the background.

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

After the picker closes, mux may print one line on stderr when a cached check found a newer release. The check itself never runs before the first frame. Set `MUX_NO_UPDATE_CHECK=1` to hide that notice.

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

Jim cuts the first release after review. From a commit whose `tools/cli/mux/Cargo.toml` version matches the tag:

```bash
git tag mux-v0.1.0
git push origin mux-v0.1.0
```

The `Release CLI tools` workflow builds the four archives, writes `SHA256SUMS`, and publishes a GitHub Release whose notes come from `CHANGELOG.md`.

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
- Drop `.so`/`.dylib` files in `~/.config/tmux-session-manager/plugins/`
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
