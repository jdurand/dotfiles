use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::core::session::SessionItem;

const CACHE_TTL: Duration = Duration::from_secs(8);
const MAX_CAPTURE_LINES: usize = 10;

#[derive(Debug, Clone)]
pub struct PreviewCache {
    entries: HashMap<String, CachedPreview>,
}

#[derive(Debug, Clone)]
struct CachedPreview {
    text: String,
    stored_at: Instant,
}

impl PreviewCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }
}

impl Default for PreviewCache {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewCache {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries.get(name).and_then(|entry| {
            (entry.stored_at.elapsed() < CACHE_TTL).then_some(entry.text.as_str())
        })
    }

    pub fn insert(&mut self, name: String, text: String) {
        self.entries.insert(
            name,
            CachedPreview {
                text,
                stored_at: Instant::now(),
            },
        );
    }

    pub fn invalidate(&mut self, name: &str) {
        self.entries.remove(name);
    }
}

pub fn summarize_preview(item: &SessionItem, raw: &str) -> String {
    let mut lines = Vec::new();
    lines.push(item.name.clone());
    lines.push(format!("type  {}", item.plugin_name));
    if item.is_current {
        lines.push("state current".to_string());
    } else if item.plugin_name == "recent" {
        lines.push("state previous".to_string());
    } else if item.metadata.exists || item.is_active {
        lines.push("state active".to_string());
    } else {
        lines.push("state inactive".to_string());
    }
    if let Some(path) = &item.metadata.path {
        lines.push(format!("path  {path}"));
    }
    if item.name.contains(" (remote:") {
        lines.push("host  remote".to_string());
    }

    let useful = extract_useful_lines(raw);
    if !useful.is_empty() {
        lines.push(String::new());
        lines.extend(useful);
    }
    lines.join("\n")
}

fn extract_useful_lines(raw: &str) -> Vec<String> {
    let stripped = strip_ansi(raw);
    let mut kept = Vec::new();
    for line in stripped.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            continue;
        }
        if is_noise(trimmed) || looks_like_picker_chrome(trimmed) {
            continue;
        }
        kept.push(trimmed.to_string());
        if kept.len() >= MAX_CAPTURE_LINES {
            break;
        }
    }
    kept
}

fn looks_like_picker_chrome(line: &str) -> bool {
    line.contains("mux  tmux")
        || line.contains("mux  rex")
        || line.starts_with("┌ ")
        || line.starts_with("└")
        || line.contains("enter switch")
}

fn is_noise(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.starts_with("session:")
        || lower.starts_with("type:")
        || line.contains('─')
        || lower.contains("windows)")
        || lower.starts_with("git worktree:")
        || lower.starts_with("tmuxinator:")
}

pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::session::SessionMetadata;

    #[test]
    fn preview_keeps_identity_and_recent_output() {
        let item = SessionItem::new(
            "notes".into(),
            "active".into(),
            10,
            SessionMetadata::new("active".into()).with_exists(true),
        );
        let raw =
            "\x1b[1;32m● notes\x1b[0m (2 windows)\n────────\nvim notes.md\n:w\n\ncargo test\n";
        let summary = summarize_preview(&item, raw);
        assert!(summary.contains("notes"));
        assert!(summary.contains("vim notes.md"));
        assert!(summary.contains("cargo test"));
        assert!(!summary.contains("windows)"));
    }

    #[test]
    fn cache_returns_fresh_entries() {
        let mut cache = PreviewCache::new();
        cache.insert("notes".into(), "hello".into());
        assert_eq!(cache.get("notes"), Some("hello"));
        cache.invalidate("notes");
        assert_eq!(cache.get("notes"), None);
    }
}
