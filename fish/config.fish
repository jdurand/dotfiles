# fish configuration

# Set environment variables
# ------------------------------------------------------------------------------
set -x PATH $HOME/.local/bin $PATH
set -x PATH $PATH $HOME/go/bin
set -x PATH $PATH $ANDROID_HOME/emulator
set -x PATH $PATH $ANDROID_HOME/platform-tools

set -x ANDROID_HOME $HOME/Library/Android/sdk
set -x LG_CONFIG_FILE "$HOME/.config/lazygit/config.yml"
set -x QMK_HOME "$HOME/Code/keyboards/qmk_firmware"
set -x QMK_FIRMWARE "$HOME/Code/keyboards/qmk_firmware"

set -x CONDA_AUTO_ACTIVATE_BASE false
set -x HISTFILE $HOME/.zhistory
set -x HISTSIZE 1000000
set -x SAVEHIST 1000000
set -x TZ "America/Montreal"
set -x LANG "en_US.UTF-8"

# Load all environment configuration files
if test -d ~/.dotfiles/environment
  for env_file in ~/.dotfiles/environment/*.env
    if test -f $env_file
      for line in (cat $env_file | grep -v '^#' | grep -v '^$')
        # Remove 'export ' prefix if present
        set clean_line (echo $line | sed 's/^export //')
        set var_name (echo $clean_line | cut -d= -f1)
        set var_value (echo $clean_line | cut -d= -f2- | sed 's/^"//;s/"$//')
        # Only set if var_name is valid (contains only letters, numbers, underscores)
        if echo $var_name | grep -q '^[A-Za-z_][A-Za-z0-9_]*$'
          set -x $var_name $var_value
        end
      end
    end
  end
end

# Dynamic theme detection — reassess on each prompt so that
# attaching to a tmux session from a different context (local vs SSH)
# switches the theme without restarting the shell.
function __dotfiles_update_theme
  set -l is_ssh false

  if set -q TMUX
    # Inside tmux: query session environment (updated by update-environment
    # when a new client attaches) instead of the shell's own env vars.
    set -l ssh_env (tmux show-environment SSH_CONNECTION 2>/dev/null)
    if test $status -eq 0; and not string match -q -- '-SSH_CONNECTION' $ssh_env
      set is_ssh true
    end
  else if set -q SSH_CLIENT; or set -q SSH_TTY; or set -q SSH_CONNECTION
    set is_ssh true
  end

  if test $is_ssh = true
    set -gx DOTFILES_THEME "the-matrix"
    set -gx STARSHIP_CONFIG "$HOME/.dotfiles/starship/starship.the-matrix.toml"
  else
    set -ge DOTFILES_THEME
    set -ge STARSHIP_CONFIG
  end
end

# Set initial theme
__dotfiles_update_theme

# Re-check on each prompt to pick up tmux client changes
function __dotfiles_theme_prompt --on-event fish_prompt
  __dotfiles_update_theme
end

set -x LC_ALL $LANG
set -x MANPAGER "sh -c 'col -bx | bat -l man -p'"
set -x EDITOR 'nvim'

# Set environment variables for Rails with Puma in clustered mode.
# OBJC_DISABLE_INITIALIZE_FORK_SAFETY: Disables the Objective-C runtime's safety checks when forking processes,
# allowing better compatibility with multi-threaded servers like Puma.
set -x OBJC_DISABLE_INITIALIZE_FORK_SAFETY "YES"
# PGGSSENCMODE: Disables GSSAPI encryption for PostgreSQL connections,
# which can help prevent authentication issues in clustered environments.
set -x PGGSSENCMODE "disable"

# qlty
set -x QLTY_INSTALL "$HOME/.qlty"
set -x PATH $QLTY_INSTALL/bin $PATH

# Add homebrew bins to $PATH
function get_brew_prefix
  if test -e /opt/homebrew/bin/brew
    echo /opt/homebrew
  else if test -e /home/linuxbrew/.linuxbrew/bin/brew
    echo /home/linuxbrew/.linuxbrew
  else if test -e /usr/local/bin/brew
    echo /usr/local
  else if command -q brew
    brew --prefix
  else
    return 1
  end
end

set brew_prefix (get_brew_prefix)

if test -n "$brew_prefix"
  $brew_prefix/bin/brew shellenv | source
  # On Linux, keep Homebrew paths after system paths (/usr/bin) so brew formulas
  # (like dbus or systemd) never shadow native system binaries/daemons.
  if test (uname) = "Linux"
    for p in "$brew_prefix/bin" "$brew_prefix/sbin"
      while set -l idx (contains -i -- $p $fish_user_paths)
        set -e fish_user_paths[$idx]
      end
      while set -l idx (contains -i -- $p $PATH)
        set -e PATH[$idx]
      end
      if test -d "$p"
        set -gx PATH $PATH "$p"
      end
    end
  end
end

# Plugins
# ------------------------------------------------------------------------------

# Initialize Starship prompt
function starship_transient_prompt_func
  starship module character
end
# function starship_transient_rprompt_func
#   starship module cmd_duration
# end
if type -q starship; starship init fish | source; end
enable_transience

# Initialize mise (ruby, node, python, etc.)
if type -q mise; mise activate fish | source; end

# Initialize fuzzy finder
source "$HOME/.dotfiles/themes/current/fzf.fish"
if type -q fzf; fzf --fish | source; end

# Initialize zoxide for fast directory jumping
if type -q zoxide; zoxide init fish | source; end

# # Initialize conda
# eval $HOME/opt/anaconda3/bin/conda "shell.fish" "hook" $argv | source

# Ensure fisher is available and plugins are loaded in interactive mode
if status is-interactive
  # Load fisher if not already available
  if not functions -q fisher; and test -f $brew_prefix/share/fish/vendor_functions.d/fisher.fish
    source $brew_prefix/share/fish/vendor_functions.d/fisher.fish
  end
end

# Initialize direnv
set -x DIRENV_LOG_FORMAT ""
if type -q direnv; direnv hook fish | source; end

# Load git fzf functions
source (dirname (realpath (status --file)))'/../fzf/extensions/fzf-git.fish'

# Aliases
# ------------------------------------------------------------------------------
alias vim='nvim'
alias vi='nvim'
alias v='nvim'
alias cd='z'
alias ggit='lazygit'
alias gg='lazygit'
alias gd='gh dash'
alias ack='ag'
alias ls='eza --icons=always'
alias cat='bat --paging=never'
alias mux='tmuxinator'
alias top='btop'
# alias claude="$HOME/.claude/local/claude"

# Pick a git worktree with fzf and cd into it ('>' marks the current one)
function gwt --description 'cd into a git worktree picked with fzf'
  set -l current (git rev-parse --show-toplevel 2>/dev/null)
  set -l dir (git worktree list | awk -v cur="$current" \
    '{ printf "%s %s\n", ($1 == cur ? ">" : " "), $0 }' | fzf | cut -c3- | awk '{print $1}')
  test -n "$dir"; and builtin cd "$dir"
end

# Keybindings
# ------------------------------------------------------------------------------

# Ctrl-A then S to show session manager or attach to tmux main session (outside tmux only)
if not set -q TMUX
  if type -q tmux-session-manager
    bind -M insert \cas 'tmux-session-manager'
  else
    bind -M insert \cas 'tmux attach-session -t main'
  end
end

# git.fzf.fish
if type -q setup_git_fzf_key_bindings
  setup_git_fzf_key_bindings
end

# Vim mode
# -----------------------
# enable vim key bindings
fish_vi_key_bindings

# Normal mode key bindings
#
# copy the current line to the clipboard
bind yy fish_clipboard_copy

# copy the visual selection to the clipboard
bind -s --preset -M visual -m default y 'fish_clipboard_copy; commandline -f end-selection repaint-mode'

# paste content from the clipboard
bind p fish_clipboard_paste

# Preferences
# ------------------------------------------------------------------------------

# disable fish greeting
set fish_greeting

# set the fish history pager mode to 'prefix' for better history navigation
set -U fish_history_pager_mode prefix

# Load local config if exists
if test -e "$HOME/.config/fish/config.local.fish"
  source "$HOME/.config/fish/config.local.fish"
end

# Ghostty Quick Terminal is the global view into the existing tmux assistant
# session. Keep normal Fish shells unchanged; only the Quick Terminal
# attaches here, so it shares the same agent process as prefix + a.
if set -q GHOSTTY_QUICK_TERMINAL
  if test "$GHOSTTY_QUICK_TERMINAL" = "1"; and not set -q TMUX; and type -q tmux
    exec tmux new-session -A \
      -c "$PWD" \
      -s assistant-terminal \
      "$HOME/.dotfiles/scripts/tmux-assistant-shell"
  end
end

# OpenClaw Completion
if test -e "$HOME/.openclaw/completions/openclaw.fish"
  source "$HOME/.openclaw/completions/openclaw.fish"
end

# Cleanup
# ------------------------------------------------------------------------------
# unset GEM_HOME set by tmuxinator
# see: https://github.com/Homebrew/homebrew-core/issues/59484
#      https://discourse.brew.sh/t/why-does-tmuxinator-sets-gem-home/7296
if set -q GEM_HOME; set -Ue GEM_HOME; end

# Run startup script
if test -e "$HOME/.dotfiles/fish/startup.fish"
  if test -z "$TMUX" -a -z "$NVIM"
    if status is-interactive
      source "$HOME/.dotfiles/fish/startup.fish"
    end
  end
end
