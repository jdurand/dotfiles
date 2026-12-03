local M = {}

local themes_root = vim.fn.expand('~/.dotfiles/themes')

local function selected_name()
  if require('user.themes.is_ssh_session')() then
    return 'the-matrix'
  end

  local current = io.open(themes_root .. '/current/name', 'r')
  if not current then
    return 'electric-neon'
  end

  local name = current:read('*l')
  current:close()
  return name ~= '' and name or 'electric-neon'
end

function M.current()
  local name = selected_name()
  local chunk, error_message = loadfile(themes_root .. '/' .. name .. '/palette.lua')
  if not chunk then
    vim.notify(error_message, vim.log.levels.ERROR)
    chunk = assert(loadfile(themes_root .. '/electric-neon/palette.lua'))
  end
  return chunk()
end

function M.lualine()
  local palette = M.current()
  local colors = palette.colors

  return palette.name, {
    normal = {
      a = { fg = colors.background, bg = colors.mode or colors.secondary },
      b = { fg = colors.foreground, bg = colors.surface },
      c = { fg = colors.foreground, bg = colors.surface_highlight },
    },
    insert = { a = { fg = colors.background, bg = colors.primary } },
    visual = { a = { fg = colors.background, bg = colors.accent } },
    replace = { a = { fg = colors.background, bg = colors.error } },
    terminal = { a = { fg = colors.background, bg = colors.foreground } },
    inactive = {
      a = { fg = colors.foreground, bg = colors.background },
      b = { fg = colors.foreground, bg = colors.background },
      c = { fg = colors.foreground, bg = colors.surface_highlight },
    },
  }
end

function M.reload()
  local selected = M.current()
  vim.env.DOTFILES_THEME = selected.name

  if package.loaded.tokyonight then
    vim.cmd.colorscheme(vim.g.colors_name or 'tokyonight-moon')
  end

  if package.loaded.lualine then
    local _, theme = M.lualine()
    require('lualine').setup({ options = { theme = theme } })
  end

  vim.cmd.redrawstatus()
  return selected.name
end

return M
