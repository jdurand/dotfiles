-- Drive toggle_floating_tool with a fake rex table. Remote sessions must not
-- call block.process, and the action must return without polling.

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
  json = {
    decode = function(text)
      if type(text) ~= "string" then return nil end
      if text:find('"host_id"', 1, true) and not text:find('"sessions"', 1, true) then
        return { host_id = "mac-host" }
      end
      if text:find('"sessions"', 1, true) then
        return {
          sessions = {
            { session_id = "session:local-a", label = "dotfiles" },
          },
        }
      end
      if text:find('"hosts"', 1, true) then
        return {
          hosts = {
            { host = { endpoints = { "ssh://remote-host" } } },
          },
        }
      end
      return nil
    end,
    encode = function(value)
      return string.format('{"host_id":"%s"}', value.host_id or "")
    end,
  },
  exec = setmetatable({
    session = function()
      return { ok = true, output = "/tmp/mux-rex-pick.test" }
    end,
    start = function(_, options)
      assert(options and options.detach == true, "switch-back watcher must detach")
      return {}, nil
    end,
  }, {
    __call = function(_, argv)
      local command = argv[2] or argv[1]
      if command == "whoami" then
        return { ok = true, stdout = '{"host_id":"mac-host"}' }
      end
      if command == "ls" then
        return { ok = true, stdout = '{"sessions":[{"session_id":"session:local-a","label":"dotfiles"}]}' }
      end
      if command == "hosts" then
        return { ok = true, stdout = '{"hosts":[{"host":{"endpoints":["ssh://remote-host"]}}]}' }
      end
      return { ok = true, stdout = "", output = "" }
    end,
  }),
}

dofile("rex/init.lua")

local toggle = actions.toggle_floating_tool
assert(toggle, "toggle_floating_tool was not registered")

view_calls = 0
block_calls = 0
new_layers = 0
toggle.run({ server = "remote", block_id = "block:tiled", session_id = "session:remote-a" }, { tool = "session_manager" })
assert(view_calls == 1, "remote open should read the session view once")
assert(block_calls == 0, "remote open must not call block.process")
assert(new_layers == 1, "remote open should create the floating layer")

view_calls = 0
block_calls = 0
new_layers = 0
toggle.run({ block_id = "block:tiled" }, { tool = "session_manager" })
assert(view_calls == 1, "local open should read the session view once")
assert(block_calls == 1, "local open may ask the local terminal for cwd")
assert(new_layers == 1, "local open should create the floating layer")

print("floating_tool_action_test ok")
