return {
  'folke/which-key.nvim', -- Displays available keybindings in a popup
  opts = {
    preset = 'modern',
    spec = {
      { '<leader>a', group = 'AI', mode = { 'n', 'v' } },
      { '<leader>A', group = 'OpenCode', mode = { 'n', 'v' } },
      { '<leader>b', group = 'Block comment', mode = { 'n', 'v' } },
      { '<leader>c', group = 'Code', mode = { 'n', 'v' } },
      { '<leader>d', group = 'Document' },
      { '<leader>f', group = 'Find' },
      { '<leader>g', group = 'Git' },
      { '<leader>h', group = 'Harpoon / Git hunks', mode = { 'n', 'v' } },
      { '<leader>n', group = 'Next swap' },
      { '<leader>p', group = 'Preview / previous swap' },
      { '<leader>r', group = 'Rename' },
      { '<leader>t', group = 'Terminal' },
      { '<leader>w', group = 'Workspace' },
      { '<leader>x', group = 'Diagnostics / lists' },
      { '<leader>y', group = 'Yank' },
      { '<leader>ev', desc = 'Extract variable', mode = { 'n', 'v' } },
    },
  },
  keys = {
    {
      '<leader>?',
      function()
        require('which-key').show({ global = false })
      end,
      desc = 'Buffer-local keymaps',
    },
  },
}
