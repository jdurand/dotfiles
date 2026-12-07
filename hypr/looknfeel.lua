hl.config({
  misc = {
    allow_session_lock_restore = true,
  },
  general = {
    col = {
      active_border = "rgba(ffffffaa)",
      inactive_border = "rgba(ffffff33)",
    },
  },
  decoration = {
    rounding = 16,
    dim_special = 0,
    blur = {
      enabled = true,
      brightness = 0.8,
    },
  },
  scrolling = {
    column_width = 0.8,
    focus_fit_method = 0,
    direction = "right",
  },
})

-- Keep special workspaces (quick terminal, Gemini) from using Omarchy's Quake-console slide.
hl.animation({ leaf = "specialWorkspaceIn", enabled = false })
hl.animation({ leaf = "specialWorkspaceOut", enabled = false })

-- Opt another application in to Omarchy's standard transparency.
-- Find its class with: hyprctl clients
-- o.transparent_window("my-app")
-- o.transparent_window("my-app", "0.9 0.85") -- Custom active/inactive opacity.
