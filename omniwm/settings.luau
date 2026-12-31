--!strict
-- OmniWM settings (synced with OmniWM Settings UI, live-reloaded on save).
-- Workspace slots map to AeroSpace workspace names via displayName:
--   1 -> 1 (Editors, Gmail & Calendar)
--   2 -> 2 (Communication)
--   3 -> 3 (General browsing & work)
--   4 -> T (Terminal)
--   5 -> E (Browsers & email)
--   6 -> G (AI assistants)
--   7 -> Y (Meetings — secondary/built-in display)
--   8 -> M (Music)
--   9 -> R (Reading & notes)

local settings: OmniWMSettings = {
    general = {
        defaultLayoutType = "niri",
        hotkeysEnabled = true,
        ipcEnabled = true,
        animationsEnabled = true,
        workspaceAutoBackAndForth = false,
        workspaceSwitchWrapAround = true,
        restoreReopenedAppWindows = true,
        tileSettingsWindow = false,
    },

    gaps = {
        size = 5,
        outer = {
            top = 5,
            right = 5,
            bottom = 5,
            left = 5,
        },
        fullscreenUsesOuterGaps = false,
    },

    niri = {
        defaultContainerPrimarySpan = 0.8,
        containerPrimarySpanPresets = { 0.3333333333333333, 0.5, 0.6666666666666666, 0.8, 1.0 },
        centerFocusedColumn = "onOverflow",
        alwaysCenterSingleColumn = true,
        infiniteLoop = false,
        resizeStepPercent = 10,
    },

    dwindle = {
        defaultSplitRatio = 1,
        smartSplit = true,
        resizeStepPercent = 10,
        useGlobalGaps = true,
    },

    focus = {
        followsMouse = true,
        followsWindowToMonitor = true,
        crossesMonitorAtEdge = true,
        moveCrossesMonitorAtEdge = true,
        moveMouseToFocusedWindow = true,
    },

    borders = {
        enabled = true,
        width = 3,
        color = {
            red = 1.0,
            green = 1.0,
            blue = 1.0,
            alpha = 0.67,
        },
        inactiveWindowDimming = {
            enabled = false,
        },
    },

    workspaceBar = {
        enabled = true,
        position = "overlappingMenuBar",
        showLabels = true,
        hideEmptyWorkspaces = true,
        showFloatingWindows = true,
        deduplicateAppIcons = true,
        hideInNativeFullscreen = true,
        iconOverrides = {
            ["com.superlogical.rex"] = "bundle-resource:ShellAppIcon",
        },
    },

    windowSwitcher = {
        enabled = false,
        commandTab = "disabled",
        optionTab = "disabled",
    },

    -- Display ranking (AeroSpace workspace-to-monitor-force-assignment):
    -- External display ranks as "main" (workspace T, 1-3, E, G, M, R);
    -- Built-in display ranks as "secondary" (workspace Y / Meetings).
    monitors = {
        ranking = {
            { name = "BenQ PD3225U" },
            { name = "Built-in Retina Display" },
        },
    },

    workspaces = {
        {
            id = "AD36F001-C57E-41A5-AC1D-DF5249D007F0",
            name = "1",
            displayName = "1",
            layoutType = "default",
            monitorAssignment = { type = "main" },
        },
        {
            id = "454CECD4-5E9D-4ED1-95D7-979D48817F5F",
            name = "2",
            displayName = "2",
            layoutType = "niri",
            monitorAssignment = { type = "main" },
        },
        {
            id = "BEB842B5-E894-4791-9FD1-397C3CDD3538",
            name = "3",
            displayName = "3",
            layoutType = "default",
            monitorAssignment = { type = "main" },
        },
        {
            id = "248AA883-2261-4D45-943C-79C0E46A232B",
            name = "4",
            displayName = "T",
            layoutType = "dwindle",
            monitorAssignment = { type = "main" },
        },
        {
            id = "8B8C45D6-CE9E-41D9-BD50-BE4989D5E3DE",
            name = "5",
            displayName = "E",
            layoutType = "default",
            monitorAssignment = { type = "main" },
        },
        {
            id = "5953F2BF-A378-4266-91B2-287174C4FA4D",
            name = "6",
            displayName = "G",
            layoutType = "default",
            monitorAssignment = { type = "main" },
        },
        {
            id = "A7D5E104-6985-4516-8ED5-07F144F2A33D",
            name = "7",
            displayName = "Y",
            layoutType = "default",
            monitorAssignment = { type = "secondary" },
        },
        {
            id = "0E18F6B0-345A-4078-8B21-33641F07A861",
            name = "8",
            displayName = "M",
            layoutType = "default",
            monitorAssignment = { type = "main" },
        },
        {
            id = "8D4D711C-2B2F-4FEC-86BF-FA952037738A",
            name = "9",
            displayName = "R",
            layoutType = "default",
            monitorAssignment = { type = "main" },
        },
    },

    -- Ported from aerospace/config.toml (Cmd-based).
    -- Conflicting Option-based defaults are explicitly Unassigned so they do not
    -- collide with macOS Option keys, Karabiner right-Option arrows, or Rex Alt+hjkl.
    -- Note: switchWorkspace.<N> and moveToWorkspace.<N> are 0-indexed (0 = workspace 1).
    hotkeys = {
        -- Window focus
        { id = "focus.left", binding = "Command+H" },
        { id = "focus.down", binding = "Command+J" },
        { id = "focus.up", binding = "Command+K" },
        { id = "focus.right", binding = "Command+L" },

        -- Window movement
        { id = "move.left", binding = "Command+Shift+H" },
        { id = "move.down", binding = "Command+Shift+J" },
        { id = "move.up", binding = "Command+Shift+K" },
        { id = "move.right", binding = "Command+Shift+L" },

        -- Column stacking / movement within column (Option+Command+H/L consume/expel is in init.luau)
        { id = "moveWindowDown", binding = "Option+Command+J" },
        { id = "moveWindowUp", binding = "Option+Command+K" },

        -- Resizing (directional Ctrl+Cmd+Opt+HJKL and Cmd+Shift+-/= handled layout-aware in init.luau)
        { id = "resizeContainerPrimarySpan.shrink", binding = "Unassigned" },
        { id = "cycleSizeBackward", binding = "Option+Command+Shift+J" },
        { id = "cycleSizeForward", binding = "Option+Command+Shift+K" },
        { id = "resizeContainerPrimarySpan.grow", binding = "Unassigned" },
        { id = "resizeFocusedWindow.shrink", binding = "Unassigned" },
        { id = "resizeFocusedWindow.grow", binding = "Unassigned" },

        -- Layout management
        { id = "toggleFocusedWindowFloating", binding = "Command+Comma" },
        { id = "toggleWorkspaceLayout", binding = "Command+Period" },
        { id = "toggleColumnTabbed", binding = "Command+Slash" },
        { id = "toggleFullscreen", binding = "Command+Shift+F" },

        -- Workspace navigation
        { id = "switchWorkspace.0", binding = "Command+1" },   -- 1
        { id = "switchWorkspace.1", binding = "Command+2" },   -- 2
        { id = "switchWorkspace.2", binding = "Command+3" },   -- 3
        { id = "switchWorkspace.3", binding = "Unassigned" },  -- T (bound to Command+Grave in init.luau)
        { id = "switchWorkspace.4", binding = "Command+E" },   -- E
        { id = "switchWorkspace.5", binding = "Command+G" },   -- G
        { id = "switchWorkspace.6", binding = "Command+Y" },   -- Y
        { id = "switchWorkspace.7", binding = "Command+M" },   -- M
        { id = "switchWorkspace.8", binding = "Unassigned" },  -- R (intentionally unbound)

        -- Move window to workspace
        { id = "moveToWorkspace.0", binding = "Command+Shift+1" }, -- 1
        { id = "moveToWorkspace.1", binding = "Command+Shift+2" }, -- 2
        { id = "moveToWorkspace.2", binding = "Command+Shift+3" }, -- 3
        { id = "moveToWorkspace.3", binding = "Unassigned" },      -- T
        { id = "moveToWorkspace.4", binding = "Command+Shift+E" }, -- E
        { id = "moveToWorkspace.5", binding = "Command+Shift+G" }, -- G
        { id = "moveToWorkspace.6", binding = "Command+Shift+Y" }, -- Y
        { id = "moveToWorkspace.7", binding = "Command+Shift+M" }, -- M
        { id = "moveToWorkspace.8", binding = "Unassigned" },      -- R

        -- Workspace back-and-forth & monitor focus
        { id = "workspaceBackAndForth", binding = "Command+Tab" },
        { id = "focusMonitorNext", binding = "Command+Control+J" },
        { id = "focusMonitorPrevious", binding = "Command+Control+K" },

        -- OmniWM overview, command palette & workspace bar
        { id = "toggleOverview", binding = "Command+Control+O" },
        { id = "openCommandPalette", binding = "Command+Control+P" },
        { id = "openCommandPalette.windows", binding = "Command+Control+W" },
        { id = "toggleWorkspaceBarVisibility", binding = "Command+Control+B" },
        { id = "setWindowMark", binding = "Command+Control+Shift+M" },
        { id = "removeWindowMark", binding = "Command+Control+Option+M" },

        -- Unassign all remaining default Option/Control bindings to avoid conflicts
        { id = "switchWorkspace.previous", binding = "Unassigned" }, -- non-empty cycle in init.luau
        { id = "switchWorkspace.next", binding = "Unassigned" },     -- non-empty cycle in init.luau
        { id = "focusPrevious", binding = "Unassigned" },
        { id = "focusMonitorLast", binding = "Unassigned" },
        { id = "moveWindowToWorkspaceUp", binding = "Unassigned" },
        { id = "moveWindowToWorkspaceDown", binding = "Unassigned" },
        { id = "moveColumnToWorkspaceUp", binding = "Unassigned" },
        { id = "moveColumnToWorkspaceDown", binding = "Unassigned" },
        { id = "moveColumn.left", binding = "Unassigned" },
        { id = "moveColumn.right", binding = "Unassigned" },
        { id = "moveColumnToFirst", binding = "Unassigned" },
        { id = "moveColumnToLast", binding = "Unassigned" },
        { id = "focusColumnFirst", binding = "Unassigned" },
        { id = "focusColumnLast", binding = "Unassigned" },
        { id = "focusColumn.0", binding = "Unassigned" },
        { id = "focusColumn.1", binding = "Unassigned" },
        { id = "focusColumn.2", binding = "Unassigned" },
        { id = "focusColumn.3", binding = "Unassigned" },
        { id = "focusColumn.4", binding = "Unassigned" },
        { id = "focusColumn.5", binding = "Unassigned" },
        { id = "focusColumn.6", binding = "Unassigned" },
        { id = "focusColumn.7", binding = "Unassigned" },
        { id = "focusColumn.8", binding = "Unassigned" },
        { id = "toggleContainerFullPrimarySpan", binding = "Unassigned" },
        { id = "expandContainerToAvailablePrimarySpan", binding = "Unassigned" },
        { id = "resetWindowSecondarySpan", binding = "Unassigned" },
        { id = "resizeWindowSecondarySpan.shrink", binding = "Unassigned" },
        { id = "resizeWindowSecondarySpan.grow", binding = "Unassigned" },
        { id = "balanceSizes", binding = "Unassigned" },
        { id = "toggleNativeFullscreen", binding = "Unassigned" },
        { id = "undo", binding = "Unassigned" },
        { id = "redo", binding = "Unassigned" },
        { id = "raiseAllFloatingWindows", binding = "Unassigned" },
        { id = "openMenuAnywhere", binding = "Unassigned" },
        { id = "toggleQuakeTerminal", binding = "Unassigned" },
    },

    appRules = {
        -- Floating windows
        { bundleId = "com.apple.QuickTimePlayerX", layout = "float" },
        { bundleId = "com.googlecode.iterm2", layout = "float" },
        { bundleId = "com.apple.finder", layout = "float" },
        { bundleId = "com.apple.ActivityMonitor", layout = "float" },
        { bundleId = "com.apple.reminders", layout = "float" },
        { bundleId = "com.apple.weather", layout = "float" },
        { bundleId = "com.apple.Preview", layout = "float" },
        { bundleId = "company.thebrowser.Browser", layout = "float" },
        { bundleId = "com.electron.wispr-flow", layout = "float" },
        { bundleId = "com.glean.desktop", layout = "float" },
        { bundleId = "com.anthropic.claudefordesktop", layout = "float" },
        { bundleId = "com.superlogical.rex", titleRegex = "settings", layout = "float" },
        { bundleId = "net.kovidgoyal.kitty", titleRegex = "floating-tui", layout = "float" },
        { bundleId = "com.google.Chrome", titleSubstring = "Claude for Chrome", layout = "float" },
        { bundleId = "us.zoom.xos", titleSubstring = "Zoom Meeting", layout = "float" },

        -- Workspace 1 (1) - Editors, Gmail & Calendar
        { bundleId = "com.microsoft.VSCode", layout = "tile", assignToWorkspace = "1", assignToWorkspaceForAllWindows = true, passThrough = { "Command+G" } },
        { bundleId = "com.exafunction.windsurf", layout = "tile", assignToWorkspace = "1", assignToWorkspaceForAllWindows = true, passThrough = { "Command+G" } },
        { bundleId = "com.google.Chrome.app.mdpkiolbdkhdjpekfbkbmhigcaggjagi", layout = "tile", assignToWorkspace = "1", assignToWorkspaceForAllWindows = true },
        { bundleId = "com.google.Chrome.app.fmgjjmmmlfnkbppncabfkddbjimcfncm", layout = "tile", assignToWorkspace = "1", assignToWorkspaceForAllWindows = true }, -- Gmail
        { bundleId = "com.google.Chrome.app.kjbdgfilnfhdoflbpgamdcdgpehopbep", layout = "tile", assignToWorkspace = "1", assignToWorkspaceForAllWindows = true }, -- Google Calendar

        -- Workspace 2 (2) - Communication
        { bundleId = "com.tinyspeck.slackmacgap", layout = "tile", assignToWorkspace = "2", assignToWorkspaceForAllWindows = true },
        { bundleId = "com.google.Chrome.app.pommaclcbfghclhalboakcipcmmndhcj", layout = "tile", assignToWorkspace = "2", assignToWorkspaceForAllWindows = true }, -- Google Chat
        { bundleId = "com.apple.MobileSMS", layout = "tile", assignToWorkspace = "2", assignToWorkspaceForAllWindows = true, minWidth = 660, minHeight = 320 },
        { bundleId = "net.whatsapp.WhatsApp", layout = "tile", assignToWorkspace = "2", assignToWorkspaceForAllWindows = true },

        -- Workspace 3 (3) - General browsing & work
        { bundleId = "com.google.Chrome", layout = "tile", assignToWorkspace = "3", assignToWorkspaceForAllWindows = true, minWidth = 500, minHeight = 375, passThrough = { "Command+G" } },
        { bundleId = "io.island.Island", layout = "tile", assignToWorkspace = "3", assignToWorkspaceForAllWindows = true },

        -- Workspace 4 (T) - Terminal
        { bundleId = "com.mitchellh.ghostty", layout = "tile", assignToWorkspace = "4", assignToWorkspaceForAllWindows = true, minWidth = 90, minHeight = 48 },
        { bundleId = "com.superlogical.rex", layout = "tile", assignToWorkspace = "4", assignToWorkspaceForAllWindows = true },

        -- Workspace 5 (E) - Browsers & email
        { bundleId = "app.zen-browser.zen", layout = "tile", assignToWorkspace = "5", assignToWorkspaceForAllWindows = true, minWidth = 500, minHeight = 495, passThrough = { "Command+G" } },
        { bundleId = "com.apple.mail", layout = "tile", assignToWorkspace = "5", assignToWorkspaceForAllWindows = true },

        -- Workspace 6 (G) - AI assistants
        { bundleId = "com.openai.chat", layout = "tile", assignToWorkspace = "6", assignToWorkspaceForAllWindows = true },
        { bundleId = "com.google.Chrome.app.caidcmannjgahlnbpmidmiecjcoiiigg", layout = "tile", assignToWorkspace = "6", assignToWorkspaceForAllWindows = true }, -- Gemini PWA

        -- Workspace 7 (Y) - Meetings
        { bundleId = "com.google.Chrome.app.kjgfgldnnfoeklkmfkjfagphfepbbdan", layout = "tile", assignToWorkspace = "7", assignToWorkspaceForAllWindows = true }, -- Google Meet

        -- Workspace 8 (M) - Music
        { bundleId = "com.google.Chrome.app.cinhimbnkkaeohfgghhklpknlkffjgod", layout = "tile", assignToWorkspace = "8", assignToWorkspaceForAllWindows = true }, -- YouTube Music

        -- Workspace 9 (R) - Reading & notes
        { bundleId = "io.readwise.read", layout = "tile", assignToWorkspace = "9", assignToWorkspaceForAllWindows = true },
        { bundleId = "md.obsidian", layout = "tile", assignToWorkspace = "9", assignToWorkspaceForAllWindows = true, passThrough = { "Command+E" } },

        -- OmniWM built-in minimum-size defaults for common apps
        { bundleId = "com.openai.codex", minWidth = 800, minHeight = 600 },
        { bundleId = "dev.zed.Zed", minWidth = 360, minHeight = 240 },
        { bundleId = "com.apple.Safari", minWidth = 574, minHeight = 220 },
        { bundleId = "org.mozilla.firefox", minWidth = 500, minHeight = 120 },
        { bundleId = "company.thebrowser.dia", minWidth = 500, minHeight = 420 },
        { bundleId = "com.spotify.client", minWidth = 800, minHeight = 600 },
        { bundleId = "com.hnc.Discord", minWidth = 800, minHeight = 500 },
        { bundleId = "com.microsoft.Outlook", minWidth = 930, minHeight = 650 },
    },
    appTheming = {
        terminalColors = "palette",
    },
    island = {
        enabled = false,
    },
    gestures = {
        overviewGestureEnabled = true,
        windowMoveFingerCount = 3,
        overviewGestureFingerCount = 4,
        windowMoveEnabled = false,
        fingerCount = 4,
        workspaceSwipeFingerCount = 3,
        workspaceSwipeEnabled = true,
        mouseMoveModifier = "controlCommand",
        mouseResizeModifier = "controlOptionCommand",
    },
    commandPalette = {
        unifiedSearch = true,
    },
}

return settings
