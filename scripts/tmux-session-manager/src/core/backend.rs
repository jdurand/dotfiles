use anyhow::Result;
use async_trait::async_trait;

use crate::core::session::SessionContext;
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
    async fn has_session(&self, session: &str) -> bool;
    async fn get_session_path(&self, session: &str) -> Result<Option<String>>;
    async fn switch_session(&self, session: &str) -> Result<()>;
    async fn new_session(&self, label: &str, path: Option<&str>) -> Result<()>;
    async fn kill_session(&self, session: &str) -> Result<()>;
    async fn rename_session(&self, session: &str, label: &str) -> Result<()>;
    async fn capture_session(&self, session: &str) -> Result<String>;
    async fn get_session_info(&self, session: &str) -> Result<(u32, bool)>;
    async fn create_project(&self, _project: &TmuxinatorProject) -> Result<()> {
        Err(anyhow::anyhow!("{} does not support native project creation", self.kind().as_str()))
    }

    fn sanitize_session_name(&self, name: &str) -> String {
        name.trim_start_matches('.').to_string()
    }
}
