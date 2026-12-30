-- Drive toggle_floating_tool with a fake Rex 1.0.1 table
-- (rex.exec.session does not exist in Rex 1.0.1 and must not be mocked).

local actions = {}
local block_calls = 0
local view_calls = 0
local new_layers = {}
local exec_calls = {}
local start_calls = {}

rex = {
  action = function(spec)
    actions[spec.name] = spec
  end,
  bind = function() end,
  call = function(method)
    if method == "session.list" then
      return {
        sessions = {
          { session_id = "session:local-a", label = "dotfiles" },
        },
      }
    end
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
    new_layer = function(spec)
      new_layers[#new_layers + 1] = spec
      return {
        layer_id = "layer:picker-1",
        block_ids = { "block:picker-1" },
      }, nil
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
  exec = setmetatable({
    start = function(argv, options)
      assert(options and options.detach == true, "switch-back watcher must detach")
      assert(options.env and options.env.REX_SERVER == false, "watcher must clear REX_SERVER")
      start_calls[#start_calls + 1] = { argv = argv, options = options }
      return {}, nil
    end,
  }, {
    __call = function(_, argv, opts)
      exec_calls[#exec_calls + 1] = { argv = argv, opts = opts }
      return {
        ok = true,
        stdout = '{"host_id":"mac-host","previous_session":"dotfiles","remote_host":"jdurand@192.168.1.177","sessions":[{"session_id":"session:local-a","label":"dotfiles"}]}\n',
      }
    end,
  }),
}

dofile("rex/init.lua")

local toggle = actions.toggle_floating_tool
assert(toggle, "toggle_floating_tool was not registered")

-- 1. Local open: records local session via rex.call, zero subprocesses, no watcher.
view_calls = 0
block_calls = 0
new_layers = {}
exec_calls = {}
start_calls = {}
toggle.run({ block_id = "block:tiled", session_id = "session:local-a", client_id = "client:mac" }, { tool = "session_manager" })
assert(view_calls == 1, "local open should read the session view once")
assert(block_calls == 1, "local open may ask the local terminal for cwd")
assert(#new_layers == 1, "local open should create the floating layer")
assert(#exec_calls == 0, "local open must not spawn subprocesses")
assert(#start_calls == 0, "local open must not start a detached watcher")
assert(new_layers[1].layout.options.env == nil, "local open must not inject remote snapshot env")

-- 2. Remote open: skips block.process, delegates snapshot & watcher to `mux-session-manager rex-handoff`.
view_calls = 0
block_calls = 0
new_layers = {}
exec_calls = {}
start_calls = {}
toggle.run({
  server = "jdurand@192.168.1.177",
  block_id = "block:tiled",
  session_id = "session:remote-a",
  client_id = "client:mac",
}, { tool = "session_manager" })
assert(view_calls == 1, "remote open should read the session view once")
assert(block_calls == 0, "remote open must not call block.process")
assert(#new_layers == 1, "remote open should create the floating layer")
assert(#exec_calls == 1, "remote open should invoke mux rex-handoff snapshot once")
local snap_argv = table.concat(exec_calls[1].argv, " ")
assert(snap_argv:find("rex-handoff snapshot --remote-host jdurand@192.168.1.177 --previous-session dotfiles", 1, true), "unexpected snapshot argv: " .. snap_argv)
local env = new_layers[1].layout.options.env
assert(env and env.MUX_REX_HANDOFF == "osc-title", "remote open should request osc-title handoff")
assert(env.MUX_REX_SNAPSHOT and env.MUX_REX_SNAPSHOT:sub(-1) ~= "\n", "snapshot should be trimmed")
assert(#start_calls == 1, "remote open should start one detached watcher")
local watch_argv = table.concat(start_calls[1].argv, " ")
assert(watch_argv:find("rex-handoff watch --server jdurand@192.168.1.177 --session session:remote-a --block block:picker-1 --layer layer:picker-1 --client client:mac", 1, true), "unexpected watch argv: " .. watch_argv)

print("floating_tool_action_test ok")
