<!-- # dotfiles -->

# .dotfiles

## Usage

Review these files and selectively copy relevant parts to get a good understanding of
how your own CLI behaves. You can use these files as they are, but be aware system
differences to my own may cause issues. Adapt and fork them to suit your needs.

## Mux session manager

The `mux` session manager lives in [jdurand/tools](https://github.com/jdurand/tools).

```sh
curl -fsSL https://raw.githubusercontent.com/jdurand/tools/main/cli/mux/install-release.sh | sh
mux update --check
mux update
```

`PREFIX` overrides `~/.local/bin`. The installer also provides `mux-session-manager` and the `tmux-session-manager` compatibility command. See the [mux README](https://github.com/jdurand/tools/blob/main/cli/mux/README.md).

## Redpill keep-awake screensaver

`redpill` (replacing the `matrix-nap` and `powernap` bash scripts) lives in [jdurand/tools](https://github.com/jdurand/tools).

```sh
curl -fsSL https://raw.githubusercontent.com/jdurand/tools/main/cli/redpill/install-release.sh | sh
redpill update --check
redpill update
```

`PREFIX` overrides `~/.local/bin`. The installer also provides `matrix-nap` and `powernap` compatibility commands. See the [redpill README](https://github.com/jdurand/tools/blob/main/cli/redpill/README.md).

## Setup

To streamline the installation process, run the `./setup` script. This script will:
- Set up packages, terminal fonts and development tools
- Optionally install SketchyBar along with its dependencies
- Create or correct configuration symlinks, backing up conflicting local configs

On Arch Linux, the script installs `rust`, `fish`, and `fisher` with Pacman,
and `kanata` and `tmuxinator` from the AUR.
`mux` and `redpill` are installed into `~/.local/bin` from the latest GitHub
Releases on [jdurand/tools](https://github.com/jdurand/tools). Upgrade later with `mux update` and `redpill update`.
On Omarchy, it links the tracked Hyprland files plus Omarchy hooks, extensions,
and branding files while leaving theme-managed directories local.
It also configures the Apple MTP keyboard with `kanata` to send Escape
when Caps Lock is tapped and Control when it is held.

## Terminal shortcut

Cmd+Backtick in AeroSpace switches to workspace `T` and opens Rex if its macOS
app is available, then tries Ghostty, then Terminal.app. On Omarchy/Hyprland,
Super+Backtick prefers Ghostty, then uses `xdg-terminal-exec`, `$TERMINAL` (an
executable name or path), or `x-terminal-emulator`. The Linux Rex server does
not affect this choice.

To override the order per machine, set `DOTFILES_TERMINAL` to a shell command in
the desktop session's environment. On macOS, for example, run
`launchctl setenv DOTFILES_TERMINAL 'open -a iTerm'` and restart AeroSpace. On
Linux, set it in the environment that starts Hyprland (for example, to `kitty`).

## Themes

The selected local palette lives in `themes/current`. Use the theme command to
switch tmux, Neovim, fzf, Kitty, Ghostty, and OpenCode together. When run from a
Rex pane, it also switches the Rex app's theme:

```sh
theme
theme --list
theme --current
theme --next
theme place-in-space
theme electric-neon
theme the-matrix
theme spong-bob
```

Running `theme` without arguments opens an `fzf` picker with a live palette
preview when available, or prints the current theme otherwise. Arrow keys
update the preview panel's colors without changing the active theme. Press
Enter to apply the selection, Escape to cancel, or `Ctrl-/` to toggle the
preview. Tmux and Kitty reload immediately. Ghostty
reloads through its native `SIGUSR2` handler; use its configured `cmd+shift+r`
binding as a fallback. Running Neovim instances reload over their local RPC
sockets, with focus-based refresh as a fallback. OpenCode maps Electric Neon to
`synthwave84`, Place in Space to `github`, The Matrix to `matrix`, and Spong Bob to
`system`. OpenCode 2.x reloads the selected theme from its CLI configuration; 1.x
updates foreground tmux panes through its command palette. Rex maps Electric
Neon to Neon Arcade, Place in Space to Abyssal Trench, The Matrix to Phosphor
Archive, and Spong Bob to Saffron Nightfall. Rex needs Remote Control enabled;
set `REX_CLIENT` to a client ID or label if several apps are connected to the
session. When `omniwmctl` is available, OmniWM's bar theme switches as well
(Electric Neon → `dracula`, Place in Space → `tokyo-night`, The Matrix →
`everforest`, Spong Bob → `gruvbox`). New shells pick up the fzf colors. `redpill` defaults to each
palette's closest named color. Tmux and Neovim continue to use the
high-contrast Matrix palette over SSH regardless of the selected local palette.

### Optional Features

You can pass additional options to the setup script to install optional features:

- `+sketchybar`: Installs SketchyBar and its dependencies.

### Example Usage

```sh
curl -L https://raw.githubusercontent.com/jdurand/dotfiles/refs/heads/main/_setup/install-dotfiles -o /tmp/setup-jdurand-dotfiles.bash && \
  bash /tmp/setup-jdurand-dotfiles.bash [+sketchybar]
```
