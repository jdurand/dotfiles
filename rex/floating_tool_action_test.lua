-- Drive toggle_floating_tool with a fake Rex table. Remote sessions must not
-- call block.process (which has no timeout and freezes the Rex app).

local actions = {}
local block_calls = 0
local view_calls = 0
local new_layers = 0

rex = {
  action = function(spec)
    actions[spec.name] = spec
  end,
  bind = function() end,
  call = function()
    return { reversed = false }
  end,
  client = { queue = function() end },
  layout = {
    block = function(spec)
      return spec
    end,
  },
  session = {
    view = function()
      view_calls = view_calls + 1
      return {
        active_window_id = "window:1",
        windows = {
          {
            window_id = "window:1",
            focused_block_id = "block:tiled",
            layers = {
              {
                kind = "tiled",
                blocks = {
                  { block_id = "block:tiled", label = "shell" },
                },
              },
            },
          },
        },
      }
    end,
    new_layer = function()
      new_layers = new_layers + 1
      return {}, nil
    end,
    close_layer = function()
      return {}, nil
    end,
    set_layer_state = function()
      return {}, nil
    end,
    focus_direction = function()
      return {}, nil
    end,
    resize_pane = function()
      return {}, nil
    end,
  },
  block = {
    call = function(_, method)
      block_calls = block_calls + 1
      if method == "process" then
        return { foreground = { cwd = "/tmp/local-cwd", name = "fish" } }
      end
      return {}
    end,
  },
  invoke = function()
    return {}, nil
  end,
  log = function() end,
}

dofile("rex/init.lua")

local toggle = actions.toggle_floating_tool
assert(toggle, "toggle_floating_tool was not registered")

view_calls = 0
block_calls = 0
new_layers = 0
toggle.run({ server = "remote", block_id = "block:tiled", session_id = "session:remote-a" }, { tool = "lazygit" })
assert(view_calls == 1, "remote open should read the session view once")
assert(block_calls == 0, "remote open must not call block.process")
assert(new_layers == 1, "remote open should create the floating layer")

view_calls = 0
block_calls = 0
new_layers = 0
toggle.run({ block_id = "block:tiled" }, { tool = "lazygit" })
assert(view_calls == 1, "local open should read the session view once")
assert(block_calls == 1, "local open may ask the local terminal for cwd")
assert(new_layers == 1, "local open should create the floating layer")

print("floating_tool_action_test ok")
