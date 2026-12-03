local is_ssh_session = require('user.themes.is_ssh_session')
local palette = require('user.themes.palette')

return {
  {
    'folke/tokyonight.nvim',
    priority = 1000,
    config = function()
      local transparent = true -- less transparent than before for a bit more opacity

      require('tokyonight').setup({
        transparent = transparent,
        styles = {
          sidebars = transparent and 'transparent' or 'dark',
          floats = transparent and 'transparent' or 'dark',
        },
        on_colors = function(colors)
          local selected = palette.current().colors
          colors.bg = selected.background
          colors.bg_dark = selected.background_dark
          colors.bg_float = selected.surface
          colors.bg_popup = selected.surface
          colors.bg_sidebar = selected.background_dark
          colors.bg_statusline = selected.surface
          colors.bg_highlight = selected.surface_highlight
          colors.bg_visual = selected.surface_highlight
          colors.fg = selected.foreground
          colors.fg_dark = selected.muted
          colors.fg_gutter = selected.surface_highlight
          colors.fg_sidebar = selected.muted
          colors.fg_float = selected.foreground
          colors.blue = selected.primary
          colors.cyan = selected.primary
          colors.green = selected.success
          colors.magenta = selected.secondary
          colors.purple = selected.accent
          colors.orange = selected.warning
          colors.red = selected.error
          colors.yellow = selected.warning
          colors.teal = selected.primary
          colors.comment = selected.muted
          colors.dark3 = selected.muted
          colors.dark5 = selected.surface_highlight
          colors.border = selected.primary
          colors.border_highlight = selected.primary
          colors.git = {
            add = selected.success,
            change = selected.warning,
            delete = selected.error,
          }
        end,
        on_highlights = function(highlights, colors)
          if transparent then
            highlights.BufferLineSeparator = { bg = colors.none, fg = colors.fg_gutter, blend = 50 }
            highlights.BufferLineSeparatorSelected = { bg = colors.none, fg = colors.fg_gutter, blend = 50 }
            highlights.BufferLineSeparatorVisible = { bg = colors.none, fg = colors.fg_gutter, blend = 50 }
          end
        end,
      })

      -- vim.cmd.colorscheme 'tokyonight-night'
      -- vim.cmd.colorscheme 'tokyonight-storm'
      -- vim.cmd.colorscheme 'tokyonight-day'
      vim.cmd.colorscheme 'tokyonight-moon'

      -- Re-check SSH status on focus gain so the theme switches
      -- when attaching to the tmux session from a different context.
      local last_theme = palette.current().name
      local function refresh_theme()
        local current_theme = palette.current().name
        if current_theme ~= last_theme then
          last_theme = current_theme
          vim.env.DOTFILES_THEME = current_theme
          vim.cmd.colorscheme 'tokyonight-moon'
        end
      end

      vim.api.nvim_create_autocmd({ 'FocusGained', 'BufEnter', 'TermLeave', 'WinEnter' }, {
        callback = refresh_theme,
      })
      vim.api.nvim_create_autocmd('User', {
        pattern = 'DotfilesThemeChanged',
        callback = refresh_theme,
      })
    end
  },
  {
    'f-person/auto-dark-mode.nvim',
    -- disable auto-dark-mode when using matrix theme (always dark), and
    -- under vscode where VSCode owns the colorscheme. NOTE: a plugin-level
    -- cond overrides defaults.cond in dependencies.lua, so the vscode guard
    -- must be repeated here.
    cond = function() return not vim.g.vscode and not is_ssh_session() end,
    opts = {
      update_interval = (60 * 1000),
      set_dark_mode = function()
        vim.api.nvim_set_option_value('background', 'dark', {})
        vim.cmd.colorscheme 'tokyonight-night'
        -- buffer separator
        vim.api.nvim_set_hl(0, 'WinSeparator', { fg = '#32344D' })
        -- terminal background color for floaterm
        vim.api.nvim_set_hl(0, 'FloaTerm', { bg = vim.g.terminal_color_0 })
      end,
      set_light_mode = function()
        vim.api.nvim_set_option_value('background', 'dark', {}) -- or light
        vim.cmd.colorscheme 'tokyonight-moon'
        -- buffer separator
        vim.api.nvim_set_hl(0, 'WinSeparator', { fg = '#32344D' })
        -- terminal background color for floaterm
        vim.api.nvim_set_hl(0, 'FloaTerm', { bg = vim.g.terminal_color_0 })
      end
    }
  }
}
