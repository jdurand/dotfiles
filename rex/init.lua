-- Reserved for AeroSpace workspace switching.
rex.action{
  name = "aerospace_reserved",
  title = "Reserved for AeroSpace",
  run = function() end,
}
rex.bind("cmd+1", "aerospace_reserved")
rex.bind("cmd+2", "aerospace_reserved")
rex.bind("cmd+3", "aerospace_reserved")
rex.bind("alt+shift+pageup", "session.previous")
rex.bind("alt+shift+pagedown", "session.next")
rex.bind("alt+shift+up", "session.previous")
rex.bind("alt+shift+down", "session.next")

rex.action{
  name = "toggle_previous_session",
  title = "Toggle Previous Session",
  description = "Switch between the current and most recently active session.",
  run = function(ctx)
    local target, err = rex.call("focus_history.reverse", {
      not_session_id = ctx.session_id,
    })
    if err ~= nil then error(err, 0) end
    if not target.reversed then return true end

    rex.client.queue("session.select", {
      session_id = target.session_id,
      window_id = target.window_id,
    })
    return true
  end,
}

rex.bind("ctrl+alt+p", "toggle_previous_session")

-- Last local session label seen while the focused session was on this Mac.
-- Rex for Mac runs this file's actions on the Mac even when the focused
-- session is remote, so rex.exec below talks to the Mac server.
local last_local_session = nil
local last_snapshot = nil
local pick_result = nil
local floating_tool_in_active_window

local function json_escape(value)
  return (value:gsub("\\", "\\\\"):gsub('"', '\\"'):gsub("\n", "\\n"))
end

local function rex_binary()
  local candidates = {
    "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex",
  }
  local home = os.getenv("HOME")
  if home and home ~= "" then
    candidates[#candidates + 1] = home
      .. "/Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex"
  end
  for _, path in ipairs(candidates) do
    local file = io.open(path, "r")
    if file then
      file:close()
      return path
    end
  end
  return "rex"
end

local function local_rex(args)
  local argv = { rex_binary() }
  for i = 2, #args do argv[#argv + 1] = args[i] end
  local result, err = rex.exec(argv, { timeout = 1, env = { REX_SERVER = false } })
  if not result then
    rex.log("warn", "mux rex command failed to start: " .. tostring(err))
  end
  return result
end

local function local_snapshot(current_session_id)
  local whoami = local_rex({ "rex", "whoami", "--json" })
  local listed = local_rex({ "rex", "ls", "--json" })
  if not (whoami and whoami.ok and listed and listed.ok) then
    rex.log("warn", "mux snapshot failed: local whoami or ls did not succeed")
    return nil
  end
  local identity = rex.json.decode(whoami.stdout)
  local listing = rex.json.decode(listed.stdout)
  if type(identity) ~= "table" or type(listing) ~= "table" or type(identity.host_id) ~= "string" then
    rex.log("warn", "mux snapshot failed: whoami or ls JSON was not usable")
    return nil
  end
  if type(listing.sessions) ~= "table" then
    rex.log("warn", "mux snapshot failed: ls JSON had no sessions")
    return nil
  end
  if current_session_id then
    for _, session in ipairs(listing.sessions) do
      if session.session_id == current_session_id and type(session.label) == "string" then
        last_local_session = session.label
      end
    end
  end

  return rex.json.encode({
    host_id = identity.host_id,
    previous_session = last_local_session,
    sessions = listing.sessions,
  })
end

local function session_manager_command(ctx)
  local snapshot = local_snapshot(ctx.session_id)
  last_snapshot = snapshot
  if not snapshot then
    return { "mux-session-manager", "--no-popup" }
  end
  -- The picker runs on the session host, so the result file is written there.
  -- rex.exec.session later reads it from that same host.
  local made = rex.exec.session({ "mktemp", "/tmp/mux-rex-pick.XXXXXX" }, { timeout = 2 })
  if not (made and made.ok and made.output) then return { "mux-session-manager", "--no-popup" } end
  pick_result = made.output:match("(%S+)")
  if not pick_result then return { "mux-session-manager", "--no-popup" } end
  return {
    "/usr/bin/env",
    "MUX_REX_SNAPSHOT=" .. snapshot,
    "MUX_REX_PICK_RESULT=" .. pick_result,
    "mux-session-manager",
    "--no-popup",
    "--rex-snapshot",
    snapshot,
  }
end

local function mac_app_client()
  local listed = local_rex({ "rex", "client", "ls", "--all", "--json" })
  if not (listed and listed.ok and listed.stdout) then return nil end
  -- Prefer the local app client. REX_CLIENT is unset in real Rex sessions.
  local decoded = rex.json.decode(listed.stdout)
  if type(decoded) ~= "table" or type(decoded.clients) ~= "table" then return nil end
  for _, client in ipairs(decoded.clients) do
    if type(client) == "table" and type(client.info) == "table" and client.info.kind == "app" then
      return client.client_id
    end
  end
  return nil
end

local function apply_local_pick()
  if not pick_result then return end
  -- API calls from this action go to the focused session's server. When that
  -- session is remote, the Mac switch has to be a local rex.exec instead.
  local path = pick_result
  local read = rex.exec.session({ "cat", path }, { timeout = 2 })
  rex.exec.session({ "rm", "-f", path }, { timeout = 2 })
  pick_result = nil
  if not (read and read.ok and read.output) then return end
  local decoded = rex.json.decode(read.output)
  if type(decoded) ~= "table" then return end
  local session_id = decoded.session_id
  local action = decoded.action
  if action ~= "local" or type(session_id) ~= "string" then return end
  local payload = string.format('{"session_id":"%s"}', json_escape(session_id))
  local client = mac_app_client()
  if client then
    local_rex({ "rex", "-C", client, "do", "session.select", "--args", payload })
  else
    local_rex({ "rex", "do", "session.select", "--args", payload })
  end
end

local function focused_session_is_local(ctx, snapshot)
  if not snapshot or not ctx.session_id then return true end
  local decoded = rex.json.decode(snapshot)
  if type(decoded) ~= "table" or type(decoded.sessions) ~= "table" then return true end
  for _, session in ipairs(decoded.sessions) do
    if session.session_id == ctx.session_id then return true end
  end
  return false
end

local function remote_server_address()
  local listed = local_rex({ "rex", "hosts", "--json" })
  if not (listed and listed.ok and listed.stdout) then return nil end
  local decoded = rex.json.decode(listed.stdout)
  if type(decoded) ~= "table" or type(decoded.hosts) ~= "table" then return nil end
  local host = decoded.hosts[1]
  if type(host) ~= "table" or type(host.host) ~= "table" then return nil end
  local endpoints = host.host.endpoints
  if type(endpoints) == "table" and type(endpoints[1]) == "string" then
    return endpoints[1]
  end
  return nil
end

local function ssh_target(endpoint)
  if type(endpoint) ~= "string" then return nil end
  return endpoint:match("^ssh://([^/]+)")
end

local function start_pick_watcher(remote_server)
  -- Return from the action so the floating picker keeps receiving keys.
  -- A detached Mac process waits for the result and performs a local switch.
  if not pick_result then return end
  local script = os.tmpname()
  local file = io.open(script, "w")
  if not file then
    rex.log("warn", "mux could not write the switch-back watcher")
    return
  end
  local ssh = ssh_target(remote_server)
  file:write("#!/bin/sh\n")
  file:write("rex=" .. string.format("%q", rex_binary()) .. "\n")
  file:write("pick=" .. string.format("%q", pick_result) .. "\n")
  file:write("ssh_target=" .. string.format("%q", ssh or "") .. "\n")
  file:write([[
text=""
i=0
while [ "$i" -lt 1800 ]; do
  if [ -n "$ssh_target" ]; then
    text=$(ssh -o BatchMode=yes -o ConnectTimeout=2 "$ssh_target" cat "$pick" 2>/dev/null || true)
  else
    text=$(cat "$pick" 2>/dev/null || true)
  fi
  case "$text" in
    *'"action":"local"'*) break ;;
  esac
  i=$((i + 1))
  sleep 0.2
done
session=$(printf '%s' "$text" | sed -n 's/.*"session_id":"\([^"]*\)".*/\1/p')
if [ -n "$session" ]; then
  "$rex" do session.select --args "{\"session_id\":\"$session\"}" >/dev/null 2>&1 || true
fi
if [ -n "$ssh_target" ]; then
  ssh -o BatchMode=yes -o ConnectTimeout=2 "$ssh_target" rm -f "$pick" >/dev/null 2>&1 || true
else
  rm -f "$pick"
fi
]])
  file:write("rm -f " .. string.format("%q", script) .. "\n")
  file:close()
  local handle, err = rex.exec.start({ "/bin/sh", script }, { detach = true })
  if not handle then
    rex.log("warn", "mux switch-back watcher failed to start: " .. tostring(err))
  end
end

local floating_tools = {
  session_manager = {
    label = "rex-float-session-manager",
    command = { "mux-session-manager", "--no-popup" },
    bounds = { 0.20, 0.30, 0.60, 0.40 },
    persistent = false,
  },
  lazygit = {
    label = "rex-float-lazygit",
    command = { "lazygit" },
    bounds = { 0.05, 0.05, 0.90, 0.90 },
    persistent = false,
  },
  lazydocker = {
    label = "rex-float-lazydocker",
    command = { "lazydocker" },
    bounds = { 0.05, 0.05, 0.90, 0.90 },
    persistent = false,
  },
  yazi = {
    label = "rex-float-yazi",
    command = { "yazi" },
    bounds = { 0.05, 0.05, 0.90, 0.90 },
    persistent = false,
  },
  assistant = {
    label = "rex-float-assistant",
    bounds = { 0.05, 0.05, 0.90, 0.90 },
    persistent = true,
  },
  scratch = {
    label = "rex-float-scratch",
    bounds = { 0.05, 0.05, 0.90, 0.90 },
    persistent = true,
  },
}

local function session_view()
  local view, err = rex.session.view{}
  if err ~= nil then error(err, 0) end
  return view
end

local function floating_tool_in_view(view, label)
  for _, window in ipairs(view.windows) do
    if window.window_id == view.active_window_id then
      for _, layer in ipairs(window.layers) do
        if layer.kind ~= "tiled" then
          for _, block in ipairs(layer.blocks) do
            if block.label == label then return layer end
          end
        end
      end
    end
  end
end

local function active_tiled_block(ctx, view)
  for _, window in ipairs(view.windows) do
    if window.window_id == view.active_window_id then
      for _, layer in ipairs(window.layers) do
        if layer.kind == "tiled" then
          for _, block in ipairs(layer.blocks) do
            if block.block_id == window.focused_block_id then
              return block
            end
          end
        end
      end
    end
  end
  return { block_id = ctx.block_id }
end

local function directory_from_block(block)
  if not block then return nil end
  return block.cwd or block.pwd or block.working_directory
end

local function active_directory(ctx, view)
  local block = active_tiled_block(ctx, view)
  local known = directory_from_block(block)
  if known then return known end

  -- `rex.block.call` has no timeout. On a remote session the call is proxied
  -- to the other server and can sit until the 30s action deadline, which
  -- freezes the whole Rex app. Open the tool without a cwd instead.
  if ctx.server ~= nil then return nil end

  local terminal = rex.block.call("com.superlogical.terminal", "process", {
    block_id = block.block_id,
  })
  if not terminal then return nil end

  -- `pwd` is optional OSC-7 state and is not emitted by every shell. Rex's
  -- process inspection gives the actual working directory instead.
  return (terminal.foreground and terminal.foreground.cwd)
    or (terminal.child and terminal.child.cwd)
end

local function new_floating_tool(ctx, tool, view)
  local options = { cwd = active_directory(ctx, view) }
  if tool.label == floating_tools.session_manager.label then
    options.command = session_manager_command(ctx)
  elseif tool.command then
    options.command = tool.command
  elseif tool.label == floating_tools.assistant.label then
    options.command = { "/bin/sh", "-lc", os.getenv("ASSISTANT") or "opencode" }
  end

  local _, err = rex.session.new_layer{
    bounds = tool.bounds,
    focus = true,
    layout = rex.layout.block{
      flavor = "com.superlogical.terminal.shell",
      label = tool.label,
      options = options,
    },
  }
  if err ~= nil then error(err, 0) end
end

rex.action{
  name = "toggle_floating_tool",
  title = "Toggle Floating Tool",
  args = { tool = "string" },
  run = function(ctx, args)
    local tool = floating_tools[args.tool]
    if not tool then error("unknown floating tool", 0) end

    local view = session_view()
    local layer = floating_tool_in_view(view, tool.label)
    if not layer then
      new_floating_tool(ctx, tool, view)
      if tool.label == floating_tools.session_manager.label then
        local remote = nil
        if pick_result and not focused_session_is_local(ctx, last_snapshot) then
          remote = remote_server_address()
          if not remote then
            rex.log("warn", "mux remote switch-back has no host endpoint")
          end
        end
        start_pick_watcher(remote)
      end
      return true
    end

    if tool.persistent then
      local state = layer.state == "minimized" and "normal" or "minimized"
      local _, err = rex.session.set_layer_state{
        layer_id = layer.layer_id,
        state = state,
        focus = state == "normal",
      }
      if err ~= nil then error(err, 0) end
    else
      local _, err = rex.session.close_layer{ layer_id = layer.layer_id }
      if err ~= nil then error(err, 0) end
    end
    return true
  end,
}

local pane_directions = { left = true, right = true, up = true, down = true }
local passthrough_programs = { nvim = true, vim = true, view = true, lazygit = true }
local nvim_resize_sequences = {
  left = "\27h",
  down = "\27j",
  up = "\27k",
  right = "\27l",
}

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

rex.action{
  name = "copy_mode_select",
  title = "Enter Copy Mode and Select",
  run = function()
    rex.client.queue("pane.copy_mode.enter")
    rex.client.queue("pane.copy_mode.select", { mode = "char" })
  end,
}

rex.action{
  name = "clear_active_terminal",
  title = "Clear Terminal",
  run = function(ctx)
    local _, err = rex.block.call("com.superlogical.terminal", "write", {
      block_id = ctx.block_id,
      data = "\12",
    })
    if err ~= nil then error(err, 0) end
    return true
  end,
}

local function contains_block(node, block_id)
  if node.block_id == block_id then return true end
  local split = node.split
  return split and (contains_block(split.before, block_id) or contains_block(split.after, block_id))
end

local function first_block(node)
  if node.block_id then return node.block_id end
  return first_block(node.split.before)
end

local function nearest_split(node, block_id, direction)
  if node.block_id == block_id then return nil end
  local split = node.split
  if not split then return nil end

  local child = contains_block(split.before, block_id) and split.before or split.after
  local nested = nearest_split(child, block_id, direction)
  if nested then return nested end

  if split.direction == direction then return split end
end

rex.action{
  name = "resize_rex_pane",
  title = "Resize Rex Pane",
  args = { direction = "string" },
  run = function(ctx, args)
    if not pane_directions[args.direction] then error("invalid pane direction", 0) end

    local view, err = rex.session.view{}
    if err ~= nil then error(err, 0) end

    local layout
    for _, window in ipairs(view.windows) do
      for _, layer in ipairs(window.layers) do
        if contains_block(layer.layout, ctx.block_id) then
          layout = layer.layout
          break
        end
      end
      if layout then break end
    end
    if not layout then return end

    local horizontal = args.direction == "left" or args.direction == "right"
    local split = nearest_split(layout, ctx.block_id, horizontal and "horizontal" or "vertical")
    if not split then return end

    local delta = (args.direction == "right" or args.direction == "down") and 0.05 or -0.05
    local ratio = math.max(0.05, math.min(0.95, split.ratio + delta))
    local _, resize_err = rex.session.resize_pane{
      direction = split.direction,
      before_block_id = first_block(split.before),
      after_block_id = first_block(split.after),
      ratio = ratio,
    }
    if resize_err ~= nil then error(resize_err, 0) end
  end,
}

local function should_pass_through(ctx)
  local process = rex.block.call("com.superlogical.terminal", "process", {
    block_id = ctx.block_id,
  })
  local foreground = process and process.foreground
  return foreground and passthrough_programs[foreground.name]
end

local function focus_pane_or_pass_through(direction)
  return function(ctx)
    if should_pass_through(ctx) then return false end

    local _, err = rex.session.focus_direction{ direction = direction, wrap = false }
    if err ~= nil then error(err, 0) end
    return true
  end
end

local function resize_pane_or_pass_through(direction)
  return function(ctx)
    if should_pass_through(ctx) then
      local _, err = rex.block.call("com.superlogical.terminal", "write", {
        block_id = ctx.block_id,
        data = nvim_resize_sequences[direction],
      })
      if err ~= nil then error(err, 0) end
      return true
    end
    local _, err = rex.invoke("resize_rex_pane", { direction = direction })
    if err ~= nil then error(err, 0) end
    return true
  end
end

-- tmux prefix (ctrl+a) pane splits from tmux.keymaps.conf.
rex.bind("ctrl+a>ctrl+a", "pane.send_key", { key = "ctrl+a" })
rex.bind("ctrl+a>s", "toggle_floating_tool", { tool = "session_manager" })
rex.bind("ctrl+a>g", "toggle_floating_tool", { tool = "lazygit" })
rex.bind("ctrl+a>d", "toggle_floating_tool", { tool = "lazydocker" })
rex.bind("ctrl+a>f", "toggle_floating_tool", { tool = "yazi" })
rex.bind("ctrl+a>a", "toggle_floating_tool", { tool = "assistant" })
rex.bind("ctrl+a>t", "toggle_floating_tool", { tool = "scratch" })
rex.bind("ctrl+a>z", "pane.zoom")
rex.bind("ctrl+a>c", "client.tab.new")
rex.bind("ctrl+a>,", "client.tab.rename")
rex.bind("ctrl+a>n", "client.tab.next")
rex.bind("ctrl+a>p", "client.tab.previous")
rex.bind("ctrl+a>[", "pane.copy_mode.enter")
rex.bind("ctrl+a>shift+1", "pane.move_to_new_tab")
rex.bind("ctrl+a>ctrl+f", "pane.zoom")
rex.bind("ctrl+a>u", "pane.copy_mode.enter")
rex.bind("ctrl+a>v", "copy_mode_select")
rex.bind("ctrl+a>shift+,", "client.tab.previous")
rex.bind("ctrl+a>shift+.", "client.tab.next")
rex.bind("ctrl+a>ctrl+n", "session.next")
rex.bind("ctrl+a>ctrl+u", "client.tab.previous")
rex.bind("ctrl+a>ctrl+i", "client.tab.next")
rex.bind("ctrl+a>r", "client.config.reload")
rex.bind("ctrl+a>h", "pane.split", { direction = "left" })
rex.bind("ctrl+a>j", "pane.split", { direction = "down" })
rex.bind("ctrl+a>k", "pane.split", { direction = "up" })
rex.bind("ctrl+a>l", "pane.split", { direction = "right" })
rex.bind("ctrl+a>ctrl+h", "pane.split", { direction = "left" })
rex.bind("ctrl+a>ctrl+j", "pane.split", { direction = "down" })
rex.bind("ctrl+a>ctrl+k", "pane.split", { direction = "up" })
rex.bind("ctrl+a>ctrl+l", "clear_active_terminal")

rex.bind("shift+cmd+r", "client.config.reload")
rex.bind("f11", "client.window.fullscreen.toggle")
rex.bind("alt+h", resize_pane_or_pass_through("left"))
rex.bind("alt+j", resize_pane_or_pass_through("down"))
rex.bind("alt+k", resize_pane_or_pass_through("up"))
rex.bind("alt+l", resize_pane_or_pass_through("right"))
rex.bind("alt+v", "pane.send_key", { key = "alt+v" })
rex.bind("ctrl+i", "pane.send_key", { key = "alt+i" })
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
