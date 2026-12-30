use std::collections::HashMap;

use crate::core::session::SessionItem;
use crate::picker::matcher::rank_sessions;
use crate::picker::update::UpdateUi;

#[derive(Debug, Clone)]
pub struct RankedMatch {
    pub index: usize,
    pub score: u32,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Search,
    NewSession,
    Rename,
    ConfirmKill,
}

#[derive(Debug, Clone)]
pub struct PickerState {
    pub items: Vec<SessionItem>,
    pub query: String,
    pub matches: Vec<RankedMatch>,
    pub selected: usize,
    pub preview_enabled: bool,
    pub help_visible: bool,
    pub loading: bool,
    pub status: Option<String>,
    pub mode: InputMode,
    pub prompt: String,
    pub pending_name: Option<String>,
    pub spinner_frame: usize,
    pub update: UpdateUi,
    pub switching: Option<Switching>,
    user_moved: bool,
}

#[derive(Debug, Clone)]
pub struct Switching {
    pub name: String,
    pub host: Option<String>,
}

impl PickerState {
    pub fn new(preview_enabled: bool) -> Self {
        Self {
            items: Vec::new(),
            query: String::new(),
            matches: Vec::new(),
            selected: 0,
            preview_enabled,
            help_visible: false,
            loading: true,
            status: None,
            mode: InputMode::Search,
            prompt: String::new(),
            pending_name: None,
            spinner_frame: 0,
            update: UpdateUi::new(),
            switching: None,
            user_moved: false,
        }
    }

    pub fn tick_spinner(&mut self) {
        self.spinner_frame = self.spinner_frame.wrapping_add(1);
    }

    pub fn switching_label(&self) -> Option<String> {
        let switching = self.switching.as_ref()?;
        Some(match switching.host.as_deref() {
            Some(host) => format!("Switching to {} on {} …", switching.name, host),
            None => format!("Switching to {} …", switching.name),
        })
    }

    pub fn selected_item(&self) -> Option<&SessionItem> {
        self.matches
            .get(self.selected)
            .and_then(|ranked| self.items.get(ranked.index))
    }

    pub fn rename_named(&mut self, old_name: &str, new_name: String) {
        if let Some(item) = self.items.iter_mut().find(|item| item.name == old_name) {
            item.name = new_name.clone();
        }
        self.refilter();
        self.select_name(&new_name);
    }

    pub fn merge_sessions(&mut self, incoming: Vec<SessionItem>) {
        let selected_name = self.selected_item().map(|item| item.name.clone());
        let mut by_name: HashMap<String, usize> = self
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (item.name.clone(), index))
            .collect();

        for session in incoming {
            if let Some(&existing) = by_name.get(&session.name) {
                if session.priority < self.items[existing].priority {
                    self.items[existing] = session;
                }
            } else {
                by_name.insert(session.name.clone(), self.items.len());
                self.items.push(session);
            }
        }

        self.items.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| b.timestamp.cmp(&a.timestamp))
                .then_with(|| a.name.cmp(&b.name))
        });
        self.refilter();
        self.restore_selection(selected_name);
    }

    pub fn replace_sessions(&mut self, items: Vec<SessionItem>) {
        let selected_name = self.selected_item().map(|item| item.name.clone());
        self.items = items;
        self.items.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| b.timestamp.cmp(&a.timestamp))
                .then_with(|| a.name.cmp(&b.name))
        });
        self.refilter();
        self.restore_selection(selected_name);
    }

    pub fn replace_local_sessions(&mut self, locals: Vec<SessionItem>) {
        let mut next = locals;
        for remote in self
            .items
            .iter()
            .filter(|item| item.name.contains(" (remote:"))
        {
            if !next.iter().any(|item| item.name == remote.name) {
                next.push(remote.clone());
            }
        }
        self.replace_sessions(next);
    }

    pub fn replace_remote_sessions(&mut self, remotes: Vec<SessionItem>) {
        let selected_name = self.selected_item().map(|item| item.name.clone());
        self.items.retain(|item| !item.name.contains(" (remote:"));
        self.refilter();
        self.merge_sessions(remotes);
        self.restore_selection(selected_name);
    }

    pub fn push_query_char(&mut self, ch: char) {
        self.query.push(ch);
        self.refilter();
        self.selected = 0;
    }

    pub fn pop_query_char(&mut self) {
        self.query.pop();
        self.refilter();
        self.selected = 0;
    }

    pub fn move_selection(&mut self, delta: isize) {
        if self.matches.is_empty() {
            self.selected = 0;
            return;
        }
        let len = self.matches.len() as isize;
        let next = (self.selected as isize + delta).rem_euclid(len);
        self.selected = next as usize;
        self.user_moved = true;
    }

    pub fn toggle_preview(&mut self) {
        self.preview_enabled = !self.preview_enabled;
    }

    pub fn toggle_help(&mut self) {
        self.help_visible = !self.help_visible;
    }

    fn refilter(&mut self) {
        self.matches = rank_sessions(&self.items, &self.query);
        if self.selected >= self.matches.len() {
            self.selected = self.matches.len().saturating_sub(1);
        }
    }

    fn restore_selection(&mut self, selected_name: Option<String>) {
        if !self.user_moved {
            self.selected = 0;
            return;
        }
        if let Some(name) = selected_name {
            self.select_name(&name);
        }
    }

    fn select_name(&mut self, name: &str) {
        if let Some(position) = self
            .matches
            .iter()
            .position(|ranked| self.items[ranked.index].name == name)
        {
            self.selected = position;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::session::SessionMetadata;
    use chrono::{TimeZone, Utc};

    fn item(name: &str, plugin: &str, priority: u32, ts: i64) -> SessionItem {
        SessionItem::new(
            name.to_string(),
            plugin.to_string(),
            priority,
            SessionMetadata::new(plugin.to_string()),
        )
        .with_timestamp(Utc.timestamp_opt(ts, 0).single().unwrap())
    }

    #[test]
    fn streaming_keeps_recent_session_first() {
        let mut state = PickerState::new(true);
        state.merge_sessions(vec![
            item("notes", "active", 10, 20),
            item("api", "active", 10, 10),
        ]);
        state.merge_sessions(vec![item("notes", "recent", 0, 20)]);
        assert_eq!(state.items[0].name, "notes");
        assert_eq!(state.items[0].plugin_name, "recent");
        assert_eq!(state.selected_item().unwrap().name, "notes");
    }

    #[test]
    fn streaming_does_not_duplicate_names() {
        let mut state = PickerState::new(true);
        state.merge_sessions(vec![item("api", "active", 10, 1)]);
        state.merge_sessions(vec![item("api", "worktree", 5, 1)]);
        assert_eq!(state.items.len(), 1);
        assert_eq!(state.items[0].plugin_name, "worktree");
    }

    #[test]
    fn query_filters_and_resets_selection() {
        let mut state = PickerState::new(true);
        state.merge_sessions(vec![
            item("dotfiles", "recent", 0, 3),
            item("notes", "active", 10, 2),
            item("api", "active", 10, 1),
        ]);
        state.move_selection(1);
        for ch in "api".chars() {
            state.push_query_char(ch);
        }
        assert_eq!(state.matches.len(), 1);
        assert_eq!(state.selected_item().unwrap().name, "api");
    }

    #[test]
    fn selection_survives_later_stream_batches() {
        let mut state = PickerState::new(true);
        state.merge_sessions(vec![
            item("dotfiles", "recent", 0, 3),
            item("notes", "active", 10, 2),
        ]);
        state.move_selection(1);
        assert_eq!(state.selected_item().unwrap().name, "notes");
        state.merge_sessions(vec![item("scratch-terminal", "scratch", 999, 1)]);
        assert_eq!(state.selected_item().unwrap().name, "notes");
    }

    #[test]
    fn streamed_recent_session_stays_selected_until_user_moves() {
        let mut state = PickerState::new(true);
        state.merge_sessions(vec![item("api (remote:studio)", "active", 10, 4)]);
        state.merge_sessions(vec![
            item("dotfiles", "recent", 0, 3),
            item("notes", "active", 10, 2),
        ]);
        assert_eq!(state.selected_item().unwrap().name, "dotfiles");
    }

    #[test]
    fn remote_refresh_keeps_the_selected_session() {
        let mut state = PickerState::new(true);
        state.merge_sessions(vec![
            item("dotfiles", "recent", 0, 3),
            item("notes", "active", 10, 2),
            item("api (remote:studio)", "active", 10, 1),
        ]);
        state.move_selection(1);
        let selected = state.selected_item().unwrap().name.clone();
        state.replace_remote_sessions(vec![item("api (remote:studio)", "active", 10, 1)]);
        assert_eq!(state.selected_item().unwrap().name, selected);
    }

    #[test]
    fn local_refresh_keeps_a_selected_remote_session() {
        let mut state = PickerState::new(true);
        state.merge_sessions(vec![
            item("dotfiles", "recent", 0, 3),
            item("notes", "active", 10, 2),
            item("api (remote:studio)", "active", 10, 1),
        ]);
        while state.selected_item().unwrap().name != "api (remote:studio)" {
            state.move_selection(1);
        }
        state.replace_local_sessions(vec![
            item("dotfiles", "recent", 0, 3),
            item("notes", "active", 10, 2),
        ]);
        assert_eq!(state.selected_item().unwrap().name, "api (remote:studio)");
    }
}
