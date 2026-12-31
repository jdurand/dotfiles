--!strict
-- OmniWM OmniFlex script (custom keymaps, service mode, and name-based rules).
-- Approve this script in OmniWM Settings if prompted on first launch.

local TERMINAL_WORKSPACE = 4 -- displayName "T"
local GEMINI_WORKSPACE = "6" -- displayName "G"

-- Cmd+Backtick: switch to workspace T and open preferred terminal (Rex -> Ghostty -> Terminal)
omniwm.keymap.set("Command+Grave", function()
    omniwm.dispatch(omniwm.cmd.switchWorkspace(TERMINAL_WORKSPACE))
    omniwm.launch({ "/bin/sh", "-c", '"$HOME/.dotfiles/bin/launch-terminal"' })
end, { label = "Terminal workspace" })

-- Column consume/expel (AeroSpace alt-cmd-h/l)
omniwm.keymap.set("Option+Command+H", omniwm.cmd.consumeOrExpelWindowLeft(), {
    label = "Consume or expel window left",
})
omniwm.keymap.set("Option+Command+L", omniwm.cmd.consumeOrExpelWindowRight(), {
    label = "Consume or expel window right",
})

-- Cmd+Ctrl+H / Cmd+Ctrl+L: cycle non-empty workspaces on the focused monitor (wrap-around)
local function cycleNonEmptyWorkspace(delta: number)
    return function(ctx: ConfigContext)
        local workspaces = ctx.workspaces
        if not workspaces or #workspaces == 0 then
            omniwm.dispatch(
                if delta > 0
                    then omniwm.cmd.switchWorkspace("next")
                    else omniwm.cmd.switchWorkspace("prev")
            )
            return
        end

        local focusedMonitor: string? = nil
        for _, ws in workspaces do
            if ws.focused then
                focusedMonitor = ws.monitor
                break
            end
        end

        local candidates: { ConfigWorkspaceRow } = {}
        for _, ws in workspaces do
            local sameMonitor = (focusedMonitor == nil) or (ws.monitor == focusedMonitor)
            local hasWindows = ws.windowCounts ~= nil and ws.windowCounts.total > 0
            if sameMonitor and (hasWindows or ws.focused) then
                table.insert(candidates, ws)
            end
        end

        if #candidates < 2 then
            return
        end

        local currentIdx = 1
        for i, ws in candidates do
            if ws.focused then
                currentIdx = i
                break
            end
        end

        local nextIdx = ((currentIdx - 1 + delta) % #candidates) + 1
        omniwm.dispatch("workspace", "focus-name", candidates[nextIdx].name)
    end
end

omniwm.keymap.set("Command+Control+H", cycleNonEmptyWorkspace(-1), {
    reads = { "workspaces", "details" },
    label = "Previous non-empty workspace",
})
omniwm.keymap.set("Command+Control+L", cycleNonEmptyWorkspace(1), {
    reads = { "workspaces", "details" },
    label = "Next non-empty workspace",
})

-- Move active workspace to next/previous monitor (AeroSpace cmd-shift-tab / f19 / cmd-ctrl-shift-j/k)
local function moveWorkspaceToAdjacentMonitor(delta: number)
    return function(ctx: ConfigContext)
        local monitors = ctx.monitors
        local workspace = ctx.workspace
        if not monitors or #monitors < 2 or not workspace then
            return
        end

        local currentIdx = 1
        for i, mon in monitors do
            if mon.current then
                currentIdx = i
                break
            end
        end

        local current = monitors[currentIdx]
        local targetIdx = ((currentIdx - 1 + delta) % #monitors) + 1
        local target = monitors[targetIdx]

        local direction: "left" | "right" | "up" | "down" = if delta > 0 then "right" else "left"
        if current.frame and target.frame then
            local curCx = current.frame.x + current.frame.width / 2
            local curCy = current.frame.y + current.frame.height / 2
            local tgtCx = target.frame.x + target.frame.width / 2
            local tgtCy = target.frame.y + target.frame.height / 2
            local dx = tgtCx - curCx
            local dy = tgtCy - curCy
            if math.abs(dx) >= math.abs(dy) then
                direction = if dx >= 0 then "right" else "left"
            else
                -- AppKit NSScreen coordinates grow upward (+y = up)
                direction = if dy >= 0 then "up" else "down"
            end
        end

        omniwm.dispatch("workspace", "move-to-monitor", workspace, direction, { force = true })
    end
end

omniwm.keymap.set("Command+Shift+Tab", moveWorkspaceToAdjacentMonitor(1), {
    reads = { "monitors", "frames", "details" },
    label = "Move workspace to next monitor",
})
omniwm.keymap.set("F19", moveWorkspaceToAdjacentMonitor(1), {
    reads = { "monitors", "frames", "details" },
    label = "Move workspace to next monitor",
})
omniwm.keymap.set("Command+Control+Shift+J", moveWorkspaceToAdjacentMonitor(1), {
    reads = { "monitors", "frames", "details" },
    label = "Move workspace to next monitor",
})
omniwm.keymap.set("Command+Control+Shift+K", moveWorkspaceToAdjacentMonitor(-1), {
    reads = { "monitors", "frames", "details" },
    label = "Move workspace to previous monitor",
})

-- Layout-aware directional resizing (works in both Niri and Dwindle)
local function resizeDirectionally(direction: "left" | "down" | "up" | "right")
    return function(ctx: ConfigContext)
        if ctx.layout == "dwindle" then
            omniwm.dispatch(omniwm.cmd.resizeDirection(direction))
        elseif direction == "left" then
            omniwm.dispatch(omniwm.cmd.setContainerPrimarySpan("-10%"))
        elseif direction == "right" then
            omniwm.dispatch(omniwm.cmd.setContainerPrimarySpan("+10%"))
        elseif direction == "down" then
            omniwm.dispatch(omniwm.cmd.setWindowSecondarySpan("+10%"))
        else
            omniwm.dispatch(omniwm.cmd.setWindowSecondarySpan("-10%"))
        end
    end
end

omniwm.keymap.set("Command+Control+Option+H", resizeDirectionally("left"), {
    repeatWhileHeld = true,
    label = "Resize window left",
})
omniwm.keymap.set("Command+Control+Option+J", resizeDirectionally("down"), {
    repeatWhileHeld = true,
    label = "Resize window down",
})
omniwm.keymap.set("Command+Control+Option+K", resizeDirectionally("up"), {
    repeatWhileHeld = true,
    label = "Resize window up",
})
omniwm.keymap.set("Command+Control+Option+L", resizeDirectionally("right"), {
    repeatWhileHeld = true,
    label = "Resize window right",
})

local function resizeSmart(operation: "shrink" | "grow")
    return function(ctx: ConfigContext)
        if ctx.layout == "dwindle" then
            omniwm.dispatch(omniwm.cmd.resizeFocused(operation))
        elseif operation == "shrink" then
            omniwm.dispatch(omniwm.cmd.setContainerPrimarySpan("-10%"))
        else
            omniwm.dispatch(omniwm.cmd.setContainerPrimarySpan("+10%"))
        end
    end
end

omniwm.keymap.set("Command+Shift+Minus", resizeSmart("shrink"), {
    repeatWhileHeld = true,
    label = "Shrink focused window",
})
omniwm.keymap.set("Command+Shift+Equal", resizeSmart("grow"), {
    repeatWhileHeld = true,
    label = "Grow focused window",
})

-- Vim-style window marks (one-shot modes, left-hand keys qwer/asdf/zxcv)
--   Cmd+Ctrl+M       + <key> : set mark on focused window
--   Cmd+Ctrl+'       + <key> : focus marked window
--   Cmd+Ctrl+Shift+' + <key> : summon marked window to the right of focused column
local markSetMode = omniwm.keymap.mode("markset", { oneShot = true })
local markFocusMode = omniwm.keymap.mode("markfocus", { oneShot = true })
local markSummonMode = omniwm.keymap.mode("marksummon", { oneShot = true })

omniwm.keymap.set("Command+Control+M", markSetMode, { label = "Set window mark" })
omniwm.keymap.set("Command+Control+Quote", markFocusMode, { label = "Focus window mark" })
omniwm.keymap.set("Command+Control+Shift+Quote", markSummonMode, { label = "Summon window mark" })

local function findMark(marks: { read [number]: ConfigMarkRow }?, name: string): ConfigMarkRow?
    if not marks then
        return nil
    end
    for _, mark in marks do
        if mark.name == name then
            return mark
        end
    end
    return nil
end

local MARK_KEYS = { "Q", "W", "E", "R", "A", "S", "D", "F", "Z", "X", "C", "V" }

for _, key in MARK_KEYS do
    local markName = string.lower(key)
    omniwm.keymap.set(key, function()
        local ok, err = pcall(function()
            omniwm.dispatch("mark", "set", markName)
        end)
        if ok then
            omniwm.notify("Mark '" .. markName .. "' set")
        else
            omniwm.notify("Could not set mark '" .. markName .. "': " .. tostring(err))
        end
    end, { mode = "markset", label = markName })
    omniwm.keymap.set(key, function(ctx: ConfigContext)
        local mark = findMark(ctx.marks, markName)
        if not mark then
            omniwm.notify("No mark '" .. markName .. "'")
            return
        end
        if mark.id == ctx.windowId then
            return
        end
        pcall(function()
            omniwm.dispatch("mark", "focus", markName)
        end)
    end, { mode = "markfocus", reads = { "marks" }, label = markName })
    omniwm.keymap.set(key, function(ctx: ConfigContext)
        local mark = findMark(ctx.marks, markName)
        if not mark then
            omniwm.notify("No mark '" .. markName .. "'")
            return
        end
        if mark.id == ctx.windowId then
            return
        end
        local ok = pcall(function()
            omniwm.dispatch("mark", "summon", markName)
        end)
        if not ok then
            pcall(function()
                omniwm.dispatch("mark", "focus", markName)
            end)
        end
    end, { mode = "marksummon", reads = { "marks" }, label = markName })
end

-- Name-based floating rules (bundleId is optional in omniwm.rule)
for _, name in {
    "VLC",
    "IINA",
    "mpv",
    "Infuse",
    "Elmedia",
    "Movist",
    "Password",
    "password",
    "Keychain",
    "keychain",
} do
    omniwm.rule({
        appNameSubstring = name,
        layout = "float",
    })
end

-- Gemini apps -> Workspace 6 (G)
omniwm.rule({
    appNameSubstring = "Gemini",
    layout = "tile",
    assignToWorkspace = GEMINI_WORKSPACE,
    assignToWorkspaceForAllWindows = true,
})
