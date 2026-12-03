return {
  {
    'nvim-treesitter/nvim-treesitter',
    branch = 'main',
    lazy = false,
    build = ':TSUpdate',
    config = function()
      require('nvim-treesitter').setup {}

      require('nvim-treesitter').install {
        -- Web Languages
        "javascript", "typescript",
        "html", "css", "regex",
        -- Web Framework Languages
        "glimmer", "svelte",
        -- Web Transport Languages
        "graphql",
        -- Documentation Languages
        "markdown", "markdown_inline",
        "jsdoc",
        -- Configuration Languages
        "toml", "json",
        "dockerfile",
        "lua", "vim",
        -- Scripting Languages
        "commonlisp",
        "bash",
        "jq",
        -- Systems Languages
        "c", "cmake",
        "ruby", "rust", "go",
        -- JVM / .NET Languages
        "c_sharp", "java", "kotlin",
        -- Specifically for the treesitter AST
        "query",
        -- Utility Syntaxes
        "diff",
        "git_rebase", "gitcommit", "gitignore",
      }

      -- Enable treesitter highlighting for all supported filetypes
      vim.api.nvim_create_autocmd('FileType', {
        callback = function()
          pcall(vim.treesitter.start)
        end,
      })

      -- Enable treesitter-based indentation
      vim.api.nvim_create_autocmd('FileType', {
        callback = function()
          vim.bo.indentexpr = "v:lua.require'nvim-treesitter'.indentexpr()"
        end,
      })

      require('ts_context_commentstring').setup({})
      vim.g.skip_ts_context_commentstring_module = true
    end,
  },
  {
    "nvim-treesitter/nvim-treesitter-textobjects",
    branch = "main",
    keys = {
      {
        '<leader>na',
        function()
          require('nvim-treesitter-textobjects.swap').swap_next('@parameter.inner')
        end,
        desc = 'Swap parameter with next',
      },
      {
        '<leader>nm',
        function()
          require('nvim-treesitter-textobjects.swap').swap_next('@function.outer')
        end,
        desc = 'Swap function with next',
      },
      {
        '<leader>pa',
        function()
          require('nvim-treesitter-textobjects.swap').swap_previous('@parameter.inner')
        end,
        desc = 'Swap parameter with previous',
      },
      {
        '<leader>pm',
        function()
          require('nvim-treesitter-textobjects.swap').swap_previous('@function.outer')
        end,
        desc = 'Swap function with previous',
      },
    },
    config = function()
      require("nvim-treesitter-textobjects").setup {
        select = {
          lookahead = true,
        },
        swap = {},
      }
    end,
  },
  {
    -- Useful for large functions or in unfamiliar code
    'nvim-treesitter/nvim-treesitter-context',
  },
}
