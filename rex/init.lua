-- Reserved for AeroSpace workspace switching.
rex.action{
  name = "aerospace_reserved",
  title = "Reserved for AeroSpace",
  run = function() end,
}
rex.bind("cmd+1", "aerospace_reserved")
rex.bind("cmd+2", "aerospace_reserved")
rex.bind("cmd+3", "aerospace_reserved")

local pane_directions = { left = true, right = true, up = true, down = true }
local passthrough_programs = { nvim = true, vim = true, view = true, lazygit = true }

rex.action{
  name = "focus_rex_pane",
  title = "Focus Rex Pane",
  args = { direction = "string" },
  run = function(_, args)
    if not pane_directions[args.direction] then error("invalid pane direction", 0) end
    local _, err = rex.session.focus_direction{ direction = args.direction, wrap = false }
    if err ~= nil then error(err, 0) end
  end,
}

local function focus_pane_or_pass_through(direction)
  return function(ctx)
    local process = rex.block.call("com.superlogical.terminal", "process", {
      block_id = ctx.block_id,
    })
    local foreground = process and process.foreground
    if foreground and passthrough_programs[foreground.name] then return false end

    local _, err = rex.session.focus_direction{ direction = direction, wrap = false }
    if err ~= nil then error(err, 0) end
    return true
  end
end

-- tmux prefix (ctrl+a) pane splits from tmux.keymaps.conf.
rex.bind("ctrl+a>ctrl+a", "pane.send_key", { key = "ctrl+a" })
rex.bind("ctrl+a>s", "session.switch")
rex.bind("ctrl+a>h", "pane.split", { direction = "left" })
rex.bind("ctrl+a>j", "pane.split", { direction = "down" })
rex.bind("ctrl+a>k", "pane.split", { direction = "up" })
rex.bind("ctrl+a>l", "pane.split", { direction = "right" })

rex.bind("shift+cmd+r", "client.config.reload")
rex.bind("f11", "client.window.fullscreen.toggle")
rex.bind("ctrl+h", focus_pane_or_pass_through("left"))
rex.bind("ctrl+j", focus_pane_or_pass_through("down"))
rex.bind("ctrl+k", focus_pane_or_pass_through("up"))
rex.bind("ctrl+l", focus_pane_or_pass_through("right"))
rex.bind("ctrl+shift+h", "pane.split", { direction = "left" })
rex.bind("ctrl+shift+j", "pane.split", { direction = "down" })
rex.bind("ctrl+shift+k", "pane.split", { direction = "up" })
rex.bind("ctrl+shift+l", "pane.split", { direction = "right" })
rex.bind("ctrl+shift+n", "client.tab.new")
rex.bind("ctrl+shift+u", "client.tab.previous")
rex.bind("ctrl+shift+i", "client.tab.next")
rex.bind("cmd+w", "client.tab.close")
rex.bind("shift+cmd+w", "pane.close")
