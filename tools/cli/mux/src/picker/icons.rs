use crate::core::session::SessionItem;

#[derive(Debug, Clone, Copy)]
pub struct Icons {
    pub enabled: bool,
}

impl Icons {
    pub fn resolve(config_icons: bool, flag_no_icons: bool) -> Self {
        if flag_no_icons || !config_icons {
            return Self { enabled: false };
        }
        if let Ok(value) = std::env::var("NERD_FONT") {
            let value = value.trim().to_ascii_lowercase();
            if matches!(value.as_str(), "0" | "false" | "off" | "no") {
                return Self { enabled: false };
            }
        }
        if std::env::var_os("MUX_NO_ICONS").is_some() {
            return Self { enabled: false };
        }
        Self { enabled: true }
    }

    pub fn search(self) -> &'static str {
        self.pick("", "/")
    }

    pub fn spinner(self, frame: usize) -> &'static str {
        if self.enabled {
            const FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
            FRAMES[frame % FRAMES.len()]
        } else {
            const FRAMES: [&str; 4] = ["|", "/", "-", "\\"];
            FRAMES[frame % FRAMES.len()]
        }
    }

    pub fn session(self, item: &SessionItem, backend: &str) -> &'static str {
        if item.name.contains(" (remote:") {
            return self.pick("", "@");
        }
        if item.plugin_name == "recent" {
            return self.pick("", "*");
        }
        if item.is_current {
            return self.pick("", "*");
        }
        match item.plugin_name.as_str() {
            "worktree" if item.is_active => self.pick("", "w"),
            "worktree" => self.pick("", "w"),
            "scratch" if item.name == "assistant-terminal" => self.pick("󰚩", "a"),
            "scratch" if item.name == "quick-terminal" => self.pick("󰆍", "q"),
            "scratch" => self.pick("󱗽", "s"),
            "tmuxinator" => self.pick("", "p"),
            _ if backend == "rex" => self.pick("", "r"),
            _ => self.pick("", "t"),
        }
    }

    pub fn folder(self) -> &'static str {
        self.pick("", "dir")
    }

    pub fn branch(self) -> &'static str {
        self.pick("", "git")
    }

    pub fn window(self) -> &'static str {
        self.pick("", "#")
    }

    pub fn terminal(self) -> &'static str {
        self.pick("", "$")
    }

    pub fn enter(self) -> &'static str {
        self.pick("󰌑", "ret")
    }

    pub fn kill(self) -> &'static str {
        self.pick("󰅖", "x")
    }

    pub fn rename(self) -> &'static str {
        self.pick("󰑕", "r")
    }

    pub fn new_session(self) -> &'static str {
        self.pick("󰐕", "n")
    }

    pub fn start(self) -> &'static str {
        self.pick("󰐊", "s")
    }

    pub fn preview(self) -> &'static str {
        self.pick("󰈈", "p")
    }

    pub fn help(self) -> &'static str {
        self.pick("󰋖", "?")
    }

    pub fn update(self) -> &'static str {
        self.pick("󰚰", "u")
    }

    pub fn close(self) -> &'static str {
        self.pick("󰅙", "esc")
    }

    fn pick(self, icon: &'static str, fallback: &'static str) -> &'static str {
        if self.enabled {
            icon
        } else {
            fallback
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::session::SessionMetadata;

    #[test]
    fn ascii_fallback_avoids_nerd_glyphs() {
        let icons = Icons { enabled: false };
        assert_eq!(icons.search(), "/");
        let item = SessionItem::new(
            "api (remote:studio)".into(),
            "active".into(),
            10,
            SessionMetadata::new("active".into()),
        );
        assert_eq!(icons.session(&item, "rex"), "@");
    }

    #[test]
    fn nerd_icons_are_used_when_enabled() {
        let icons = Icons { enabled: true };
        assert_ne!(icons.search(), "/");
        let item = SessionItem::new(
            "dotfiles".into(),
            "recent".into(),
            0,
            SessionMetadata::new("recent".into()),
        );
        assert_eq!(icons.session(&item, "rex"), "");
    }
}
