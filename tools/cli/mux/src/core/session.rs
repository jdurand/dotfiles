use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

pub fn is_floating_session(name: &str) -> bool {
    name.contains("scratch") || matches!(name, "assistant-terminal" | "quick-terminal")
}

/// Split a picker display name into the backend label and optional remote host.
pub fn split_remote_display_name(name: &str) -> (&str, Option<&str>) {
    if let Some((label, rest)) = name.rsplit_once(" (remote:") {
        if let Some(host) = rest.strip_suffix(')') {
            if !label.is_empty() && !host.is_empty() {
                return (label, Some(host));
            }
        }
    }
    (name, None)
}

pub fn remote_display_label(name: &str) -> &str {
    split_remote_display_name(name).0
}

/// Keep a remote row's display suffix after the user edits the session label.
pub fn rename_display_name(original: &str, new_label: &str) -> String {
    let label = remote_display_label(new_label.trim());
    match split_remote_display_name(original).1 {
        Some(host) => format!("{label} (remote:{host})"),
        None => label.to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionItem {
    pub id: Uuid,
    pub name: String,
    pub plugin_name: String,
    pub priority: u32,
    pub timestamp: DateTime<Utc>,
    pub is_current: bool,
    pub is_active: bool,
    pub metadata: SessionMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMetadata {
    pub session_type: String,
    pub path: Option<String>,
    pub exists: bool,
    pub properties: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct SessionContext {
    pub backend: String,
    pub current_session: Option<String>,
    pub current_session_id: Option<String>,
    pub active_sessions: Vec<String>,
    pub scratch_sessions: Vec<String>,
    pub all_tmux_sessions: Vec<TmuxSession>,
    pub previous_session: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmuxSession {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub last_attached: DateTime<Utc>,
    pub windows: u32,
    pub attached: bool,
    pub current_path: Option<String>,
}

impl SessionItem {
    pub fn new(
        name: String,
        plugin_name: String,
        priority: u32,
        metadata: SessionMetadata,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            name,
            plugin_name,
            priority,
            timestamp: Utc::now(),
            is_current: false,
            is_active: false,
            metadata,
        }
    }

    pub fn with_current(mut self, is_current: bool) -> Self {
        self.is_current = is_current;
        self
    }

    pub fn with_active(mut self, is_active: bool) -> Self {
        self.is_active = is_active;
        self
    }

    pub fn with_timestamp(mut self, timestamp: DateTime<Utc>) -> Self {
        self.timestamp = timestamp;
        self
    }

    pub fn format_for_display(&self) -> String {
        let icon = self.get_display_icon();
        let color = self.get_display_color();
        let suffix = self.get_display_suffix();

        format!("{}{}\x1b[0m {}{}", color, icon, self.name, suffix)
    }

    fn get_display_icon(&self) -> &str {
        if self.name.contains(" (remote:") {
            return "↗";
        }
        if self.is_current {
            "→"
        } else {
            match self.plugin_name.as_str() {
                "recent" => "★",
                "active" => "●",
                "worktree" => {
                    if self.is_active {
                        "●"
                    } else {
                        "○"
                    }
                }
                "scratch" if self.name == "assistant-terminal" => "󰚩",
                "scratch" if self.name == "quick-terminal" => "󰆍",
                "scratch" => "󱗽",
                "tmuxinator" => "●",
                _ => "●",
            }
        }
    }

    fn get_display_color(&self) -> &str {
        if self.name.contains(" (remote:") {
            return "\x1b[1;36m"; // CYAN
        }
        match self.plugin_name.as_str() {
            "recent" => "\x1b[1;33m",   // YELLOW (like the bash version)
            "active" => "\x1b[1;32m",   // GREEN
            "worktree" => "\x1b[0;34m", // BLUE
            "scratch" => {
                if self.is_active {
                    "\x1b[1;32m"
                } else {
                    "\x1b[0;34m"
                }
            } // GREEN if active, BLUE if not
            "tmuxinator" => "\x1b[0;90m", // DARK_GREY
            _ => "\x1b[1;32m",          // Default GREEN
        }
    }

    fn get_display_suffix(&self) -> String {
        // Show plugin name for all plugins except recent, active, and scratch
        if !["recent", "active", "scratch"].contains(&self.plugin_name.as_str()) {
            format!(" ({})", self.plugin_name)
        } else {
            String::new()
        }
    }
}

impl SessionMetadata {
    pub fn new(session_type: String) -> Self {
        Self {
            session_type,
            path: None,
            exists: false,
            properties: HashMap::new(),
        }
    }

    pub fn with_path(mut self, path: String) -> Self {
        self.path = Some(path);
        self
    }

    pub fn with_exists(mut self, exists: bool) -> Self {
        self.exists = exists;
        self
    }

    pub fn with_property(mut self, key: String, value: String) -> Self {
        self.properties.insert(key, value);
        self
    }

    pub fn get_property(&self, key: &str) -> Option<&String> {
        self.properties.get(key)
    }
}

impl SessionContext {
    pub fn new() -> Self {
        Self {
            backend: "tmux".to_string(),
            current_session: None,
            current_session_id: None,
            active_sessions: Vec::new(),
            scratch_sessions: Vec::new(),
            all_tmux_sessions: Vec::new(),
            previous_session: None,
        }
    }
}

impl Default for SessionContext {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionContext {
    pub fn with_backend(mut self, backend: impl Into<String>) -> Self {
        self.backend = backend.into();
        self
    }

    pub fn with_current_session(mut self, session: Option<String>) -> Self {
        self.current_session = session;
        self
    }

    pub fn with_current_session_id(mut self, id: Option<String>) -> Self {
        self.current_session_id = id;
        self
    }

    pub fn with_previous_session(mut self, session: Option<String>) -> Self {
        self.previous_session = session;
        self
    }

    pub fn with_active_sessions(mut self, sessions: Vec<String>) -> Self {
        self.active_sessions = sessions;
        self
    }

    pub fn with_scratch_sessions(mut self, sessions: Vec<String>) -> Self {
        self.scratch_sessions = sessions;
        self
    }

    pub fn with_all_tmux_sessions(mut self, sessions: Vec<TmuxSession>) -> Self {
        self.all_tmux_sessions = sessions;
        self
    }

    pub fn add_remote_sessions(&mut self, sessions: Vec<TmuxSession>) {
        for session in sessions {
            if is_floating_session(&session.name) {
                self.scratch_sessions.push(session.name.clone());
            } else {
                self.active_sessions.push(session.name.clone());
            }
            self.all_tmux_sessions.push(session);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_sessions_are_visibly_identified() {
        let item = SessionItem::new(
            "api (remote:studio)".to_string(),
            "active".to_string(),
            10,
            SessionMetadata::new("active".to_string()),
        );
        let display = item.format_for_display();
        assert!(display.contains("↗"));
        assert!(display.contains("api (remote:studio)"));
    }

    #[test]
    fn quick_terminal_is_a_floating_session() {
        assert!(is_floating_session("quick-terminal"));
        let item = SessionItem::new(
            "quick-terminal".to_string(),
            "scratch".to_string(),
            999,
            SessionMetadata::new("scratch".to_string()),
        );
        assert!(item.format_for_display().contains("󰆍"));
    }

    #[test]
    fn remote_display_names_split_label_from_host() {
        assert_eq!(
            split_remote_display_name("api (remote:studio)"),
            ("api", Some("studio"))
        );
        assert_eq!(split_remote_display_name("notes"), ("notes", None));
        assert_eq!(
            rename_display_name("api (remote:studio)", "web"),
            "web (remote:studio)"
        );
        assert_eq!(rename_display_name("notes", "journal"), "journal");
    }
}
