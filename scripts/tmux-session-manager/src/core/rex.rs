use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use chrono::{Duration, Utc};
use serde_json::Value;
use std::path::Path;
use tokio::process::Command;

use crate::core::backend::{BackendKind, SessionBackend};
use crate::core::session::{is_floating_session, SessionContext, TmuxSession};

const REX_FALLBACK: &str = "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex";

pub struct RexClient {
    binary: String,
}

impl RexClient {
    pub fn new() -> Self {
        let binary = if Path::new(REX_FALLBACK).exists() && std::env::var("REX_BLOCK").is_err() {
            REX_FALLBACK.to_string()
        } else {
            "rex".to_string()
        };
        Self { binary }
    }

    async fn output(&self, args: &[&str]) -> Result<String> {
        let output = Command::new(&self.binary).args(args).output().await
            .with_context(|| format!("Failed to execute {}", self.binary))?;
        if !output.status.success() {
            return Err(anyhow!("rex command failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn json(&self, args: &[&str]) -> Result<Value> {
        serde_json::from_str(&self.output(args).await?).context("Rex returned invalid JSON")
    }

    async fn resolve_id(&self, session: &str) -> Result<String> {
        if session.starts_with("session:") { return Ok(session.to_string()); }
        let sessions = self.json(&["ls", "--json"]).await?;
        let matches: Vec<&Value> = sessions["sessions"].as_array().into_iter().flatten()
            .filter(|item| item["label"].as_str() == Some(session)).collect();
        match matches.as_slice() {
            [item] => item["session_id"].as_str().map(str::to_string).ok_or_else(|| anyhow!("Rex session has no ID")),
            [] => Err(anyhow!("Rex session not found: {}", session)),
            _ => Err(anyhow!("Rex has multiple sessions named '{}'; choose a unique label", session)),
        }
    }

    async fn inspect(&self, session: &str) -> Result<Value> {
        let id = self.resolve_id(session).await?;
        self.json(&["session", "inspect", &id, "--json"]).await
    }

    fn categorize(sessions: &[TmuxSession], current: &Option<String>) -> (Vec<String>, Vec<String>) {
        let mut active = Vec::new();
        let mut scratch = Vec::new();
        for session in sessions {
            if current.as_ref() == Some(&session.name) { continue; }
            if is_floating_session(&session.name) { scratch.push(session.name.clone()) } else { active.push(session.name.clone()) }
        }
        (active, scratch)
    }

    async fn focused_tiled_block(&self, inspect: &Value) -> Option<String> {
        let active_window = inspect["active_window_id"].as_str()?;
        let window = inspect["windows"].as_array()?.iter().find(|w| w["window_id"].as_str() == Some(active_window))?;
        let focused = window["focused_block_id"].as_str()?;
        let tiled = window["layers"].as_array()?.iter().find(|layer| layer["kind"].as_str() == Some("tiled"))?;
        tiled["blocks"].as_array()?.iter().any(|block| block["block_id"].as_str() == Some(focused)).then(|| focused.to_string())
    }

    async fn select_client(&self, session_id: &str) -> Result<()> {
        let block = std::env::var("REX_BLOCK").ok();
        let clients = if let Some(block) = block.as_deref() {
            self.json(&["client", "ls", "-s", block, "--json"]).await?
        } else { self.json(&["client", "ls", "--json"]).await? };
        let requested = std::env::var("REX_CLIENT").ok();
        let app = clients["clients"].as_array().into_iter().flatten().find(|client| {
            client["info"]["kind"].as_str() == Some("app") && requested.as_deref().map_or(true, |id| client["client_id"].as_str() == Some(id))
                && (requested.is_some() || client["principal"]["transport"].as_str() == Some("unix"))
        }).ok_or_else(|| anyhow!("No local Rex app client is attached to this session; set REX_CLIENT to select one"))?;
        let client_id = app["client_id"].as_str().ok_or_else(|| anyhow!("Rex app client has no ID"))?;
        self.output(&["-C", client_id, "do", "session.select", &format!("session_id={}", session_id)]).await?;
        Ok(())
    }
}

#[async_trait]
impl SessionBackend for RexClient {
    fn kind(&self) -> BackendKind { BackendKind::Rex }
    fn is_inside(&self) -> bool { std::env::var("REX_BLOCK").is_ok() && std::env::var("TMUX").is_err() }
    fn dependencies(&self) -> Vec<&'static str> { vec!["rex"] }

    async fn get_session_context(&self) -> Result<SessionContext> {
        let whoami = self.json(&["whoami", "--json"]).await?;
        let current_id = whoami["session_id"].as_str().map(str::to_string);
        let listed = self.json(&["ls", "--json"]).await?;
        let mut sessions = Vec::new();
        for (index, item) in listed["sessions"].as_array().into_iter().flatten().enumerate() {
            let id = item["session_id"].as_str().unwrap_or_default().to_string();
            let label = item["label"].as_str().unwrap_or(&id).to_string();
            let inspect = self.inspect(&id).await.ok();
            let windows = inspect.as_ref().and_then(|v| v["windows"].as_array()).map_or(0, |w| w.len() as u32);
            sessions.push(TmuxSession { id, name: label, last_attached: Utc::now() - Duration::seconds(index as i64), windows, attached: false, current_path: None });
        }
        let current = current_id.as_ref().and_then(|id| sessions.iter().find(|session| &session.id == id).map(|session| session.name.clone()));
        let (active_sessions, scratch_sessions) = Self::categorize(&sessions, &current);
        Ok(SessionContext::new().with_backend("rex").with_current_session(current).with_current_session_id(current_id)
            .with_active_sessions(active_sessions).with_scratch_sessions(scratch_sessions).with_all_tmux_sessions(sessions))
    }

    async fn has_session(&self, session: &str) -> bool { self.resolve_id(session).await.is_ok() }

    async fn get_session_path(&self, session: &str) -> Result<Option<String>> {
        let inspect = self.inspect(session).await?;
        let Some(block) = self.focused_tiled_block(&inspect).await else { return Ok(None); };
        let output = self.json(&["block", "call", "-b", &block, "com.superlogical.terminal.pwd", "{}"]).await?;
        let pwd = output["pwd"].as_str().map(|value| value.strip_prefix("file://").unwrap_or(value).replace("%20", " "));
        Ok(pwd)
    }

    async fn switch_session(&self, session: &str) -> Result<()> { self.select_client(&self.resolve_id(session).await?).await }

    async fn new_session(&self, label: &str, path: Option<&str>) -> Result<()> {
        let mut args = vec!["new", label];
        if let Some(path) = path { args.extend(["--cwd", path]); }
        args.push("--json");
        self.output(&args).await.map(|_| ())
    }
    async fn kill_session(&self, session: &str) -> Result<()> { self.output(&["kill", &self.resolve_id(session).await?]).await.map(|_| ()) }
    async fn rename_session(&self, session: &str, label: &str) -> Result<()> { self.output(&["session", "rename", "-s", &self.resolve_id(session).await?, label]).await.map(|_| ()) }
    async fn capture_session(&self, session: &str) -> Result<String> { self.output(&["capture", "-s", &self.resolve_id(session).await?, "--format=vt", "--trim"]).await }
    async fn get_session_info(&self, session: &str) -> Result<(u32, bool)> {
        let inspect = self.inspect(session).await?;
        Ok((inspect["windows"].as_array().map_or(0, |windows| windows.len() as u32), false))
    }
    fn sanitize_session_name(&self, name: &str) -> String { name.to_string() }
}
