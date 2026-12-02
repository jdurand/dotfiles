return {
  "folke/trouble.nvim",
  event = { "BufReadPost", "BufNewFile" },
  dependencies = { "nvim-tree/nvim-web-devicons" },
  opts = {
    -- your configuration comes here
    -- or leave it empty to use the default settings
  },
  config = function(_, opts)
    require("trouble").setup(opts)

    vim.diagnostic.config({
      float = {
        border = "rounded",
        source = "if_many",
      },
    })

    local group = vim.api.nvim_create_augroup("DiagnosticFloat", { clear = true })
    vim.api.nvim_create_autocmd("CursorHold", {
      group = group,
      callback = function()
        local line = vim.api.nvim_win_get_cursor(0)[1] - 1
        if #vim.diagnostic.get(0, { lnum = line }) > 0 then
          vim.diagnostic.open_float(nil, { focus = false })
        end
      end,
    })
  end,
  keys = {
    {
      "<leader>e",
      vim.diagnostic.open_float,
      desc = "Show diagnostic",
    },
    {
      "<leader>xx",
      "<cmd>Trouble diagnostics toggle<cr>",
      desc = "Diagnostics (Trouble)",
    },
    {
      "<leader>xX",
      "<cmd>Trouble diagnostics toggle filter.buf=0<cr>",
      desc = "Buffer Diagnostics (Trouble)",
    },
    {
      "<leader>cs",
      "<cmd>Trouble symbols toggle focus=false<cr>",
      desc = "Symbols (Trouble)",
    },
    {
      "<leader>cl",
      "<cmd>Trouble lsp toggle focus=false win.position=right<cr>",
      desc = "LSP Definitions / references / ... (Trouble)",
    },
    {
      "<leader>xL",
      "<cmd>Trouble loclist toggle<cr>",
      desc = "Location List (Trouble)",
    },
    {
      "<leader>xQ",
      "<cmd>Trouble qflist toggle<cr>",
      desc = "Quickfix List (Trouble)",
    },
  },
}
