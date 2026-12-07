use anyhow::Result;
use async_trait::async_trait;

use std::sync::Arc;
use crate::core::{backend::SessionBackend, session::{SessionContext, SessionItem, SessionMetadata}};
use crate::plugins::SessionPlugin;

pub struct RecentPlugin {
    backend: Arc<dyn SessionBackend>,
}

impl RecentPlugin {
    pub fn new(backend: Arc<dyn SessionBackend>) -> Self {
        Self { backend }
    }

    fn recent_session(context: &SessionContext) -> Option<&str> {
        let recent = if context.backend == "rex" {
            context.previous_session.as_deref()
        } else {
            context.active_sessions.first().map(String::as_str)
        }?;
        (context.current_session.as_deref() != Some(recent)).then_some(recent)
    }
}

#[async_trait]
impl SessionPlugin for RecentPlugin {
    fn name(&self) -> &str {
        "recent"
    }

    fn description(&self) -> &str {
        "Most recent active session"
    }

    fn priority(&self) -> u32 {
        0  // Highest priority - shows first
    }

    fn dependencies(&self) -> Vec<&str> {
        self.backend.dependencies()
    }

    async fn discover(&self, context: &SessionContext) -> Result<Vec<SessionItem>> {
        let mut sessions = Vec::new();

        if let Some(most_recent) = Self::recent_session(context) {
            let metadata = SessionMetadata::new("recent".to_string())
                .with_exists(true);

            let session_item = SessionItem::new(
                most_recent.to_string(),
                "recent".to_string(),
                self.priority(),
                metadata,
            );

            sessions.push(session_item);
        }

        Ok(sessions)
    }

    async fn resolve(&self, session_name: &str, _context: &SessionContext) -> Result<SessionMetadata> {
        if self.backend.has_session(session_name).await {
            let session_path = self.backend.get_session_path(session_name).await?;

            let mut metadata = SessionMetadata::new("recent".to_string())
                .with_exists(true);

            if let Some(path) = session_path {
                metadata = metadata.with_path(path);
            }

            Ok(metadata)
        } else {
            Ok(SessionMetadata::new("recent".to_string()).with_exists(false))
        }
    }

    async fn can_handle(&self, session_name: &str, context: &SessionContext) -> bool {
        Self::recent_session(context) == Some(session_name)
    }

    async fn switch(&self, session_name: &str, _metadata: &SessionMetadata) -> Result<()> {
        self.backend.switch_session(session_name).await
    }

    async fn preview(&self, session_name: &str, metadata: &SessionMetadata) -> Result<String> {
        if !metadata.exists {
            return Ok(format!(
                "\x1b[0;31mSession '{}' is not active\x1b[0m\n\nThis session will be created when selected.",
                session_name
            ));
        }

        // Get session info
        let (windows, _attached) = self.backend.get_session_info(session_name).await?;

        let mut preview = format!(
            "\x1b[1;33m★ {}\x1b[0m (\x1b[1;33m{} windows\x1b[0m) \x1b[0;90m[most recent]\x1b[0m\n",
            session_name, windows
        );
        preview.push_str("\x1b[0;90m────────────────────────────────────────\x1b[0m\n");

        // Try to capture pane content
        match self.backend.capture_session(session_name).await {
            Ok(content) => preview.push_str(&content),
            Err(_) => {
                preview.push_str("\x1b[0;31mCould not capture session content\x1b[0m\n");
                preview.push_str("Session may be busy or inaccessible");
            }
        }

        Ok(preview)
    }

    fn get_help_text(&self) -> Vec<String> {
        vec![
            "\x1b[1;33m★\x1b[0m - Most recent session".to_string(),
        ]
    }

    async fn kill(&self, session_name: &str, _context: &SessionContext) -> Result<()> {
        self.backend.kill_session(session_name).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::rex::RexClient;

    #[tokio::test]
    async fn rex_stars_the_recorded_previous_session_instead_of_the_first_listed() {
        let plugin = RecentPlugin::new(Arc::new(RexClient::new()));
        let context = SessionContext::new()
            .with_backend("rex")
            .with_current_session(Some("current".into()))
            .with_active_sessions(vec!["oldest".into(), "previous".into()]);
        assert!(plugin.discover(&context).await.unwrap().is_empty());

        let context = context.with_previous_session(Some("previous".into()));
        let rows = plugin.discover(&context).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "previous");
        assert_eq!(rows[0].priority, 0);
    }
}
