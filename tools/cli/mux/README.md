# Mux Session Manager

High-performance tmux and Rex session manager with a hybrid plugin system combining built-in plugins (for speed) with dynamic plugin loading (for extensibility).

The project lives at `tools/cli/mux`. `mux-session-manager` is the current command. `tmux-session-manager` remains a compatibility command for existing tmux bindings.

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
| `?` | Help |
| `Esc` | Close |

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
make install        # Install to /usr/local/bin (requires sudo)
make watch          # Watch for changes and rebuild
```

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
