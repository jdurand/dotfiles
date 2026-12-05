local M = {}

local direction_keys = {
  left = 'h',
  down = 'j',
  up = 'k',
  right = 'l',
}

local resize_steps = {
  left = { axis = 'separator', amount = 5 },
  down = { axis = 'statusline', amount = 2 },
  up = { axis = 'statusline', amount = 2 },
  right = { axis = 'separator', amount = 5 },
}

local rex_resize_sequences = {
  left = '\27h',
  down = '\27j',
  up = '\27k',
  right = '\27l',
}

function M.in_rex()
  return vim.env.REX_BLOCK ~= nil and vim.env.REX_BLOCK ~= ''
end

local function rex_action(name, direction)
  vim.fn.jobstart({ 'rex', 'do', name, 'direction=' .. direction }, { detach = true })
end

function M.focus_outer(direction)
  rex_action('focus_rex_pane', direction)
end

function M.resize_outer(direction)
  rex_action('resize_rex_pane', direction)
end

function M.navigate(direction)
  local key = direction_keys[direction]
  if vim.fn.winnr(key) ~= vim.fn.winnr() then
    vim.cmd('wincmd ' .. key)
    return
  end

  M.focus_outer(direction)
end

function M.resize(direction)
  local resize = resize_steps[direction]
  local current = vim.fn.winnr()
  local before_key, after_key
  if resize.axis == 'separator' then
    before_key, after_key = 'h', 'l'
  else
    before_key, after_key = 'k', 'j'
  end
  local has_before = vim.fn.winnr(before_key) ~= current
  local has_after = vim.fn.winnr(after_key) ~= current

  if not has_before and not has_after then
    M.resize_outer(direction)
    return
  end

  local toward_before = direction == 'left' or direction == 'up'
  local grows_current = (toward_before and has_before) or (not toward_before and has_after)
  local sign = grows_current and '+' or '-'
  local command = resize.axis == 'separator' and 'vertical resize ' or 'resize '
  vim.cmd(command .. sign .. resize.amount)
end

function M.setup()
  for direction, key in pairs(direction_keys) do
    vim.keymap.set('n', '<C-' .. key .. '>', function() M.navigate(direction) end,
      { silent = true, desc = 'Focus Neovim or Rex pane ' .. direction })
    vim.keymap.set('n', rex_resize_sequences[direction], function() M.resize(direction) end,
      { silent = true, desc = 'Resize Neovim or Rex pane ' .. direction })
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
