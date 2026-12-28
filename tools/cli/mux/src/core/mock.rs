use anyhow::{anyhow, Result};
use async_trait::async_trait;
use chrono::{Duration, Utc};
use std::sync::Mutex;

use crate::core::backend::{BackendKind, SessionBackend};
use crate::core::session::{is_floating_session, SessionContext, TmuxSession};

/// In-process backend used when Rex is unavailable, and for picker demos.
pub struct MockBackend {
    sessions: Mutex<Vec<TmuxSession>>,
    current: String,
    previous: Option<String>,
}

impl MockBackend {
    pub fn demo() -> Self {
        let now = Utc::now();
        let sessions = vec![
            session("mux", now),
            session("dotfiles", now - Duration::seconds(5)),
            session("notes", now - Duration::seconds(20)),
            session("api", now - Duration::seconds(40)),
            session("scratch-terminal", now - Duration::seconds(8)),
            session("api (remote:studio)", now - Duration::seconds(2)),
        ];
        Self {
            sessions: Mutex::new(sessions),
            current: "mux".to_string(),
            previous: Some("dotfiles".to_string()),
        }
    }
}

fn session(name: &str, last_attached: chrono::DateTime<Utc>) -> TmuxSession {
    TmuxSession {
        id: name.to_string(),
        name: name.to_string(),
        last_attached,
        windows: 2,
        attached: name == "mux",
        current_path: Some(format!("/tmp/{name}")),
    }
}

#[async_trait]
impl SessionBackend for MockBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Rex
    }

    fn is_inside(&self) -> bool {
        true
    }

    fn dependencies(&self) -> Vec<&'static str> {
        Vec::new()
    }

    async fn get_session_context(&self) -> Result<SessionContext> {
        let sessions = self.sessions.lock().unwrap().clone();
        let mut active = Vec::new();
        let mut scratch = Vec::new();
        for session in &sessions {
            if session.name == self.current || session.name.contains(" (remote:") {
                continue;
            }
            if is_floating_session(&session.name) {
                scratch.push(session.name.clone());
            } else {
                active.push(session.name.clone());
            }
        }
        Ok(SessionContext::new()
            .with_backend("rex")
            .with_current_session(Some(self.current.clone()))
            .with_previous_session(self.previous.clone())
            .with_active_sessions(active)
            .with_scratch_sessions(scratch)
            .with_all_tmux_sessions(
                sessions
                    .into_iter()
                    .filter(|session| !session.name.contains(" (remote:"))
                    .collect(),
            ))
    }

    async fn get_remote_sessions(&self) -> Result<Vec<TmuxSession>> {
        Ok(self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .filter(|session| session.name.contains(" (remote:"))
            .cloned()
            .collect())
    }

    fn cached_remote_sessions(&self) -> Vec<TmuxSession> {
        self.sessions
            .lock()
            .unwrap()
            .iter()
            .filter(|session| session.name.contains(" (remote:"))
            .cloned()
            .collect()
    }

    async fn has_session(&self, session: &str) -> bool {
        self.sessions
            .lock()
            .unwrap()
            .iter()
            .any(|item| item.name == session)
    }

    async fn get_session_path(&self, session: &str) -> Result<Option<String>> {
        Ok(self
            .sessions
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.name == session)
            .and_then(|item| item.current_path.clone()))
    }

    async fn switch_session(&self, _session: &str) -> Result<()> {
        Ok(())
    }

    async fn new_session(&self, label: &str, path: Option<&str>) -> Result<()> {
        let mut sessions = self.sessions.lock().unwrap();
        if sessions.iter().any(|session| session.name == label) {
            return Err(anyhow!("session already exists: {label}"));
        }
        sessions.push(TmuxSession {
            id: label.to_string(),
            name: label.to_string(),
            last_attached: Utc::now(),
            windows: 1,
            attached: false,
            current_path: path.map(str::to_string),
        });
        Ok(())
    }

    async fn kill_session(&self, session: &str) -> Result<()> {
        let mut sessions = self.sessions.lock().unwrap();
        sessions.retain(|item| item.name != session);
        Ok(())
    }

    async fn rename_session(&self, session: &str, label: &str) -> Result<()> {
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(item) = sessions.iter_mut().find(|item| item.name == session) {
            item.name = label.to_string();
            item.id = label.to_string();
            Ok(())
        } else {
            Err(anyhow!("session not found: {session}"))
        }
    }

    async fn capture_session(&self, session: &str) -> Result<String> {
        Ok(format!(
            "{session}\n~/src/{session}\n$ cargo test\n   Compiling mux-session-manager\n    Finished test [unoptimized]\n"
        ))
    }

    async fn get_session_info(&self, session: &str) -> Result<(u32, bool)> {
        let sessions = self.sessions.lock().unwrap();
        let item = sessions
            .iter()
            .find(|item| item.name == session)
            .ok_or_else(|| anyhow!("session not found: {session}"))?;
        Ok((item.windows, item.attached))
    }

    async fn list_windows(&self, session: &str) -> Result<Vec<String>> {
        Ok(vec![format!("1:{session} *"), "2:shell".into()])
    }
}
