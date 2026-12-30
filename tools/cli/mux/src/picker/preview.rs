use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::core::session::SessionItem;

const CACHE_TTL: Duration = Duration::from_secs(8);
const MAX_CAPTURE_LINES: usize = 10;

#[derive(Debug, Clone)]
pub struct PreviewView {
    pub name: String,
    pub plugin: String,
    pub badge: String,
    pub path: Option<String>,
    pub git: Option<String>,
    pub windows: Vec<String>,
    pub snapshot: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PreviewCache {
    entries: HashMap<String, CachedPreview>,
}

#[derive(Debug, Clone)]
struct CachedPreview {
    view: PreviewView,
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
    pub fn get(&self, name: &str) -> Option<&PreviewView> {
        self.entries
            .get(name)
            .and_then(|entry| (entry.stored_at.elapsed() < CACHE_TTL).then_some(&entry.view))
    }

    pub fn insert(&mut self, name: String, view: PreviewView) {
        self.entries.insert(
            name,
            CachedPreview {
                view,
                stored_at: Instant::now(),
            },
        );
    }

    pub fn invalidate(&mut self, name: &str) {
        self.entries.remove(name);
    }
}

pub fn build_preview(
    item: &SessionItem,
    raw: &str,
    path: Option<String>,
    git: Option<String>,
    windows: Vec<String>,
) -> PreviewView {
    PreviewView {
        name: item.name.clone(),
        plugin: item.plugin_name.clone(),
        badge: preview_badge(item),
        path: path.or_else(|| item.metadata.path.clone()),
        git,
        windows,
        snapshot: extract_useful_lines(raw),
    }
}

pub fn loading_preview(item: &SessionItem) -> PreviewView {
    PreviewView {
        name: item.name.clone(),
        plugin: item.plugin_name.clone(),
        badge: preview_badge(item),
        path: item.metadata.path.clone(),
        git: None,
        windows: Vec::new(),
        snapshot: vec!["loading preview…".into()],
    }
}

fn preview_badge(item: &SessionItem) -> String {
    if item.name.contains(" (remote:") {
        "remote".into()
    } else if item.is_current {
        "current".into()
    } else if item.plugin_name == "recent" {
        "previous".into()
    } else if item.metadata.exists || item.is_active {
        item.plugin_name.clone()
    } else {
        format!("{} · inactive", item.plugin_name)
    }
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
    }
    if kept.len() > MAX_CAPTURE_LINES {
        kept.split_off(kept.len() - MAX_CAPTURE_LINES)
    } else {
        kept
    }
}

fn looks_like_picker_chrome(line: &str) -> bool {
    line.contains("mux")
        && (line.contains("tmux") || line.contains("rex") || line.contains("sessions"))
        || line.starts_with('╭')
        || line.starts_with('╰')
        || line.starts_with('┌')
        || line.starts_with('└')
        || line.contains("switch")
            && (line.contains("kill") || line.contains("preview") || line.contains("help"))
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

pub async fn git_summary(path: &str) -> Option<String> {
    let branch = tokio::process::Command::new("git")
        .args(["-C", path, "branch", "--show-current"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    if !branch.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&branch.stdout).trim().to_string();
    if branch.is_empty() {
        return None;
    }
    let dirty = tokio::process::Command::new("git")
        .args(["-C", path, "status", "--porcelain"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()
        .filter(|output| output.status.success())
        .map(|output| !output.stdout.is_empty())
        .unwrap_or(false);
    Some(if dirty {
        format!("{branch} · dirty")
    } else {
        format!("{branch} · clean")
    })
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
        let view = build_preview(
            &item,
            raw,
            Some("/tmp/notes".into()),
            None,
            vec!["1: editor".into()],
        );
        assert_eq!(view.name, "notes");
        assert!(view
            .snapshot
            .iter()
            .any(|line| line.contains("vim notes.md")));
        assert!(view.snapshot.iter().any(|line| line.contains("cargo test")));
        assert!(!view.snapshot.iter().any(|line| line.contains("windows)")));
        assert_eq!(view.windows, vec!["1: editor"]);
    }

    #[test]
    fn preview_keeps_the_newest_useful_lines() {
        let item = SessionItem::new(
            "notes".into(),
            "active".into(),
            10,
            SessionMetadata::new("active".into()).with_exists(true),
        );
        let raw = (1..=12)
            .map(|index| format!("line {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let view = build_preview(&item, &raw, None, None, Vec::new());
        assert_eq!(view.snapshot.first().map(String::as_str), Some("line 3"));
        assert_eq!(view.snapshot.last().map(String::as_str), Some("line 12"));
        assert_eq!(view.snapshot.len(), 10);
    }

    #[test]
    fn cache_returns_fresh_entries() {
        let mut cache = PreviewCache::new();
        let item = SessionItem::new(
            "notes".into(),
            "active".into(),
            10,
            SessionMetadata::new("active".into()),
        );
        cache.insert("notes".into(), loading_preview(&item));
        assert_eq!(cache.get("notes").unwrap().name, "notes");
        cache.invalidate("notes");
        assert!(cache.get("notes").is_none());
    }
}
