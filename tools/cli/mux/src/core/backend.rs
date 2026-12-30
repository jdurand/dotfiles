use anyhow::Result;
use async_trait::async_trait;

use crate::core::session::{SessionContext, TmuxSession};
use crate::core::tmuxinator_config::TmuxinatorProject;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    Tmux,
    Rex,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tmux => "tmux",
            Self::Rex => "rex",
        }
    }
}

#[async_trait]
pub trait SessionBackend: Send + Sync {
    fn kind(&self) -> BackendKind;
    fn is_inside(&self) -> bool;
    fn dependencies(&self) -> Vec<&'static str>;

    async fn get_session_context(&self) -> Result<SessionContext>;
    /// Fetch non-local sessions after the initial picker candidates are shown.
    async fn get_remote_sessions(&self) -> Result<Vec<TmuxSession>> {
        Ok(Vec::new())
    }
    /// Return the last successful remote listing without making a network request.
    fn cached_remote_sessions(&self) -> Vec<TmuxSession> {
        Vec::new()
    }
    async fn has_session(&self, session: &str) -> bool;
    async fn get_session_path(&self, session: &str) -> Result<Option<String>>;
    async fn switch_session(&self, session: &str) -> Result<()>;
    /// Remote switches and Mac handoff can take long enough that the picker
    /// should stay up and show progress. Local switches stay immediate.
    fn switch_needs_feedback(&self, _session: &str) -> bool {
        false
    }
    async fn new_session(&self, label: &str, path: Option<&str>) -> Result<()>;
    async fn kill_session(&self, session: &str) -> Result<()>;
    async fn rename_session(&self, session: &str, label: &str) -> Result<()>;
    async fn capture_session(&self, session: &str) -> Result<String>;
    async fn get_session_info(&self, session: &str) -> Result<(u32, bool)>;
    async fn list_windows(&self, _session: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn create_project(&self, _project: &TmuxinatorProject) -> Result<()> {
        Err(anyhow::anyhow!(
            "{} does not support native project creation",
            self.kind().as_str()
        ))
    }

    fn sanitize_session_name(&self, name: &str) -> String {
        name.trim_start_matches('.').to_string()
    }
}
