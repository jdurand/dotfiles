local M = {}

local direction_keys = {
  left = 'h',
  down = 'j',
  up = 'k',
  right = 'l',
}

function M.in_rex()
  return vim.env.REX_BLOCK ~= nil and vim.env.REX_BLOCK ~= ''
end

function M.focus_outer(direction)
  vim.fn.jobstart({ 'rex', 'do', 'focus_rex_pane', 'direction=' .. direction }, { detach = true })
end

function M.navigate(direction)
  local key = direction_keys[direction]
  if vim.fn.winnr(key) ~= vim.fn.winnr() then
    vim.cmd('wincmd ' .. key)
    return
  end

  M.focus_outer(direction)
end

function M.setup()
  for direction, key in pairs(direction_keys) do
    vim.keymap.set('n', '<C-' .. key .. '>', function() M.navigate(direction) end,
      { silent = true, desc = 'Focus Neovim or Rex pane ' .. direction })
  end
end

function M.map_terminal_navigation(buffer)
  for direction, key in pairs(direction_keys) do
    vim.keymap.set('t', '<C-' .. key .. '>', function()
      vim.cmd('stopinsert')
      M.navigate(direction)
    end, { buffer = buffer, silent = true, desc = 'Focus Neovim or Rex pane ' .. direction })
  end
end

return M
