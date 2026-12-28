use tmux_session_manager::core::session::{SessionItem, SessionMetadata};
use tmux_session_manager::picker::matcher::rank_sessions;
use tmux_session_manager::picker::state::PickerState;

fn item(name: &str, plugin: &str, priority: u32) -> SessionItem {
    SessionItem::new(
        name.to_string(),
        plugin.to_string(),
        priority,
        SessionMetadata::new(plugin.to_string()),
    )
}

#[test]
fn recent_session_ranks_first_with_empty_query() {
    let items = vec![
        item("dotfiles", "recent", 0),
        item("notes", "active", 10),
        item("scratch-terminal", "scratch", 999),
    ];
    let ranked = rank_sessions(&items, "");
    assert_eq!(items[ranked[0].index].name, "dotfiles");
}

#[test]
fn streaming_promotes_worktree_over_active_duplicate() {
    let mut state = PickerState::new(false);
    state.merge_sessions(vec![item("feature-x", "active", 10)]);
    state.merge_sessions(vec![item("feature-x", "worktree", 5)]);
    assert_eq!(state.items.len(), 1);
    assert_eq!(state.items[0].plugin_name, "worktree");
}

#[test]
fn remote_rows_are_searchable() {
    let items = vec![
        item("api", "active", 10),
        item("api (remote:studio)", "active", 10),
    ];
    let ranked = rank_sessions(&items, "studio");
    assert_eq!(ranked.len(), 1);
    assert_eq!(items[ranked[0].index].name, "api (remote:studio)");
}
