use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use crate::core::session::SessionItem;
use crate::picker::state::RankedMatch;

/// Rank sessions for the current query. An empty query keeps discovery order
/// (recent/previous first). A non-empty query uses fuzzy scores, then priority.
pub fn rank_sessions(items: &[SessionItem], query: &str) -> Vec<RankedMatch> {
    let query = query.trim();
    if query.is_empty() {
        return items
            .iter()
            .enumerate()
            .map(|(index, _)| RankedMatch {
                index,
                score: 0,
                indices: Vec::new(),
            })
            .collect();
    }

    let mut matcher = Matcher::new(Config::DEFAULT);
    let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    let mut buf = Vec::new();
    let mut ranked = Vec::new();

    for (index, item) in items.iter().enumerate() {
        let haystack = Utf32Str::new(&item.name, &mut buf);
        let mut indices = Vec::new();
        if let Some(score) = pattern.indices(haystack, &mut matcher, &mut indices) {
            ranked.push(RankedMatch {
                index,
                score,
                indices,
            });
        }
    }

    ranked.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| items[a.index].priority.cmp(&items[b.index].priority))
            .then_with(|| items[a.index].name.cmp(&items[b.index].name))
    });
    ranked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::session::SessionMetadata;

    fn item(name: &str, priority: u32) -> SessionItem {
        SessionItem::new(
            name.to_string(),
            "active".to_string(),
            priority,
            SessionMetadata::new("active".to_string()),
        )
    }

    #[test]
    fn empty_query_keeps_discovery_order() {
        let items = vec![item("previous", 0), item("notes", 10), item("api", 10)];
        let ranked = rank_sessions(&items, "");
        let names: Vec<_> = ranked
            .iter()
            .map(|m| items[m.index].name.as_str())
            .collect();
        assert_eq!(names, vec!["previous", "notes", "api"]);
    }

    #[test]
    fn fuzzy_query_prefers_tighter_matches() {
        let items = vec![
            item("dotfiles", 10),
            item("notes", 10),
            item("mux-session-manager", 10),
        ];
        let ranked = rank_sessions(&items, "dot");
        assert!(!ranked.is_empty());
        assert_eq!(items[ranked[0].index].name, "dotfiles");
        assert!(ranked.iter().any(|m| items[m.index].name == "dotfiles"));
        assert!(!ranked.iter().any(|m| items[m.index].name == "notes"));
    }

    #[test]
    fn fuzzy_query_is_case_insensitive() {
        let items = vec![item("Dotfiles", 10), item("api", 10)];
        let ranked = rank_sessions(&items, "DOT");
        assert_eq!(ranked.len(), 1);
        assert_eq!(items[ranked[0].index].name, "Dotfiles");
    }
}
