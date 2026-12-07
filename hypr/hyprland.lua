-- Learn how to configure Hyprland: https://wiki.hypr.land/Configuring/Start/

-- Omarchy's bootstrap keeps path setup out of this user config.
dofile((os.getenv("OMARCHY_PATH") or "/usr/share/omarchy") .. "/default/hypr/bootstrap.lua")

-- Disable all Omarchy default bindings. Add your own in hypr/bindings.lua.
-- omarchy_default_bindings = false
--
-- Or disable only bindings for Omarchy's preinstalled apps/web apps while
-- keeping core window-manager bindings:
-- omarchy_preinstalled_bindings = false

-- Load Omarchy defaults.
require("default.hypr.omarchy")

-- Put your personal overrides in these files. They're loaded after Omarchy's
-- defaults so package updates can improve the defaults without rewriting your
-- ~/.config/hypr files.
require("hypr.monitors")
require("hypr.input")
require("hypr.bindings")
require("hypr.looknfeel")
require("hypr.autostart")

-- Toggle config flags dynamically.
require("default.hypr.toggles")

-- Personal window rules migrated from the legacy Hyprland configuration.
o.window({ tag = "floating-window" }, { size = { 1280, 768 } })
o.window({ class = "^zen$", title = "^$" }, { float = true, center = true })
o.window({ class = "^chrome-gemini\\.google\\.com__app-.*$" }, { float = true, center = true, size = { 1280, 768 } })
o.window("^com\\.mitchellh\\.ghostty\\.quick$", { tag = "+terminal", float = true, center = true, size = { 1280, 768 }, ["hyprbars:no_bar"] = true })
o.transparent_window("^com\\.mitchellh\\.ghostty\\.quick$")
o.window({ title = "^Export\\sImage.*$" }, { center = true })
