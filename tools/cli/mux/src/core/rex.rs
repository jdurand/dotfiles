use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use chrono::{Duration, Utc};
use serde_json::Value;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration as StdDuration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::task::JoinSet;

use crate::config::RexRemote;
use crate::core::backend::{BackendKind, SessionBackend};
use crate::core::session::{is_floating_session, SessionContext, TmuxSession};
use crate::core::tmuxinator_config::TmuxinatorProject;

const REX_FALLBACK: &str =
    "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex";

#[derive(serde::Serialize, serde::Deserialize)]
struct RemoteSessionCache {
    sessions: Vec<TmuxSession>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct LocalSessionSwitch {
    host_id: String,
    client: Option<String>,
    from: String,
    to: String,
}

impl LocalSessionSwitch {
    fn path() -> Option<PathBuf> {
        Some(RexClient::cache_dir()?.join("rex-last-switch.json"))
    }

    fn load() -> Option<Self> {
        serde_json::from_slice(&std::fs::read(Self::path()?).ok()?).ok()
    }

    fn save(&self) -> Result<()> {
        let path = Self::path().ok_or_else(|| anyhow!("No Rex cache directory"))?;
        let dir = path
            .parent()
            .ok_or_else(|| anyhow!("No Rex cache parent directory"))?;
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, self)?;
        file.flush()?;
        file.persist(path)?;
        Ok(())
    }

    fn previous_session<'a>(
        &self,
        host_id: Option<&str>,
        client: Option<&str>,
        current_id: Option<&str>,
        sessions: &'a [TmuxSession],
    ) -> Option<&'a str> {
        if host_id != Some(self.host_id.as_str())
            || client != self.client.as_deref()
            || current_id != Some(self.to.as_str())
            || self.from == self.to
        {
            return None;
        }
        sessions
            .iter()
            .find(|session| session.id == self.from && !is_floating_session(&session.name))
            .map(|session| session.name.as_str())
    }
}

pub struct RexClient {
    binary: String,
    remotes: Vec<RexRemote>,
    list_cache: tokio::sync::Mutex<Option<(std::time::Instant, Value)>>,
}

impl RexClient {
    pub fn new() -> Self {
        let binary = if Path::new(REX_FALLBACK).exists() && std::env::var("REX_BLOCK").is_err() {
            REX_FALLBACK.to_string()
        } else {
            "rex".to_string()
        };
        Self {
            binary,
            remotes: Vec::new(),
            list_cache: tokio::sync::Mutex::new(None),
        }
    }
}

impl Default for RexClient {
    fn default() -> Self {
        Self::new()
    }
}

impl RexClient {
    pub fn with_remotes(mut self, remotes: Vec<RexRemote>) -> Self {
        self.remotes = remotes
            .into_iter()
            .filter(|remote| !remote.name.trim().is_empty() && !remote.server.trim().is_empty())
            .collect();
        self
    }

    async fn output(&self, args: &[&str]) -> Result<String> {
        let output = Command::new(&self.binary)
            .args(args)
            .output()
            .await
            .with_context(|| format!("Failed to execute {}", self.binary))?;
        if !output.status.success() {
            return Err(anyhow!(
                "rex command failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    async fn json(&self, args: &[&str]) -> Result<Value> {
        serde_json::from_str(&self.output(args).await?).context("Rex returned invalid JSON")
    }

    async fn local_session_list(&self) -> Result<Value> {
        let mut cache = self.list_cache.lock().await;
        if let Some((stored_at, value)) = cache.as_ref() {
            if stored_at.elapsed() < StdDuration::from_millis(1500) {
                return Ok(value.clone());
            }
        }
        let listed = self.json(&["ls", "--json"]).await?;
        *cache = Some((std::time::Instant::now(), listed.clone()));
        Ok(listed)
    }

    async fn invalidate_list_cache(&self) {
        *self.list_cache.lock().await = None;
    }

    async fn json_for_server(&self, server: &str, timeout_ms: u64, args: &[&str]) -> Result<Value> {
        serde_json::from_str(&self.output_for_server(server, timeout_ms, args).await?)
            .context("Rex remote returned invalid JSON")
    }

    async fn output_for_server(
        &self,
        server: &str,
        timeout_ms: u64,
        args: &[&str],
    ) -> Result<String> {
        let output = tokio::time::timeout(StdDuration::from_millis(timeout_ms), async {
            Command::new(&self.binary)
                .arg("--server")
                .arg(server)
                .arg("--timeout")
                .arg(format!("{}ms", timeout_ms))
                .args(args)
                .output()
                .await
        })
        .await
        .context("Rex remote request timed out")??;
        if !output.status.success() {
            return Err(anyhow!(
                "Rex remote command failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    fn remote_target<'a>(&'a self, session: &'a str) -> (Option<&'a RexRemote>, &'a str) {
        self.remotes
            .iter()
            .find_map(|remote| {
                let suffix = format!(" (remote:{})", remote.name);
                session
                    .strip_suffix(&suffix)
                    .map(|label| (Some(remote), label))
            })
            .unwrap_or((None, session))
    }

    async fn remote_sessions(binary: String, remote: RexRemote) -> Result<Vec<TmuxSession>> {
        let output = tokio::time::timeout(StdDuration::from_millis(remote.timeout_ms), async {
            Command::new(binary)
                .arg("--server")
                .arg(&remote.server)
                .arg("--timeout")
                .arg(format!("{}ms", remote.timeout_ms))
                .args(["ls", "--json"])
                .output()
                .await
        })
        .await
        .context("Rex remote request timed out")??;
        if !output.status.success() {
            return Err(anyhow!("Rex remote command failed"));
        }
        let listed: Value =
            serde_json::from_slice(&output.stdout).context("Rex remote returned invalid JSON")?;
        Ok(listed["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, item)| {
                let id = item["session_id"].as_str().unwrap_or_default().to_string();
                let label = item["label"].as_str().unwrap_or(&id).to_string();
                TmuxSession {
                    id,
                    name: format!("{} (remote:{})", label, remote.name),
                    last_attached: Utc::now() - Duration::seconds(index as i64),
                    windows: 0,
                    attached: false,
                    current_path: None,
                }
            })
            .collect())
    }

    fn cache_dir() -> Option<PathBuf> {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(dirs::cache_dir)
            .or_else(|| dirs::home_dir().map(|home| home.join(".cache")))
            .map(|dir| dir.join("mux-session-manager"))
    }

    fn remote_cache_path() -> Option<PathBuf> {
        Some(Self::cache_dir()?.join("rex-remotes.json"))
    }

    fn cached_sessions(&self) -> Vec<TmuxSession> {
        let Some(path) = Self::remote_cache_path() else {
            return Vec::new();
        };
        let Ok(contents) = std::fs::read_to_string(path) else {
            return Vec::new();
        };
        let Ok(cache) = serde_json::from_str::<RemoteSessionCache>(&contents) else {
            return Vec::new();
        };
        cache
            .sessions
            .into_iter()
            .filter(|session| self.remote_target(&session.name).0.is_some())
            .collect()
    }

    async fn write_cached_sessions(sessions: &[TmuxSession]) {
        let Some(path) = Self::remote_cache_path() else {
            return;
        };
        let Some(parent) = path.parent() else {
            return;
        };
        if tokio::fs::create_dir_all(parent).await.is_err() {
            return;
        }
        let Ok(contents) = serde_json::to_string(&RemoteSessionCache {
            sessions: sessions.to_vec(),
        }) else {
            return;
        };
        let temporary = path.with_extension("json.new");
        if tokio::fs::write(&temporary, contents).await.is_ok() {
            let _ = tokio::fs::rename(temporary, path).await;
        }
    }

    async fn fetch_remote_sessions(&self) -> Vec<TmuxSession> {
        let cached = self.cached_sessions();
        let mut requests = JoinSet::new();
        for remote in self.remotes.clone() {
            let binary = self.binary.clone();
            requests.spawn(async move {
                let host = remote.name.clone();
                let result = Self::remote_sessions(binary, remote).await.ok();
                (host, result)
            });
        }

        let mut refreshed = Vec::new();
        let mut seen = HashSet::new();
        while let Some(joined) = requests.join_next().await {
            if let Ok((host, result)) = joined {
                seen.insert(host.clone());
                refreshed.push((host, result));
            }
        }
        for remote in &self.remotes {
            if !seen.contains(&remote.name) {
                refreshed.push((remote.name.clone(), None));
            }
        }

        let any_success = refreshed.iter().any(|(_, result)| result.is_some());
        let sessions = merge_remote_listings(cached, refreshed);
        if any_success {
            Self::write_cached_sessions(&sessions).await;
        }
        sessions
    }

    async fn resolve_id(&self, session: &str) -> Result<String> {
        if session.starts_with("session:") {
            return Ok(session.to_string());
        }
        let (remote, label) = self.remote_target(session);
        let sessions = match remote {
            Some(remote) => {
                self.json_for_server(&remote.server, remote.timeout_ms, &["ls", "--json"])
                    .await?
            }
            None => self.local_session_list().await?,
        };
        let matches: Vec<&Value> = sessions["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["label"].as_str() == Some(label))
            .collect();
        match matches.as_slice() {
            [item] => item["session_id"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| anyhow!("Rex session has no ID")),
            [] => Err(anyhow!("Rex session not found: {}", session)),
            _ => Err(anyhow!(
                "Rex has multiple sessions named '{}'; choose a unique label",
                session
            )),
        }
    }

    async fn inspect(&self, session: &str) -> Result<Value> {
        let id = self.resolve_id(session).await?;
        let (remote, _) = self.remote_target(session);
        match remote {
            Some(remote) => {
                self.json_for_server(
                    &remote.server,
                    remote.timeout_ms,
                    &["session", "inspect", &id, "--json"],
                )
                .await
            }
            None => self.json(&["session", "inspect", &id, "--json"]).await,
        }
    }

    fn categorize(
        sessions: &[TmuxSession],
        current: &Option<String>,
    ) -> (Vec<String>, Vec<String>) {
        let mut active = Vec::new();
        let mut scratch = Vec::new();
        for session in sessions {
            if current.as_ref() == Some(&session.name) {
                continue;
            }
            if is_floating_session(&session.name) {
                scratch.push(session.name.clone())
            } else {
                active.push(session.name.clone())
            }
        }
        (active, scratch)
    }

    async fn focused_tiled_block(&self, inspect: &Value) -> Option<String> {
        let active_window = inspect["active_window_id"].as_str()?;
        let window = inspect["windows"]
            .as_array()?
            .iter()
            .find(|w| w["window_id"].as_str() == Some(active_window))?;
        let focused = window["focused_block_id"].as_str()?;
        let tiled = window["layers"]
            .as_array()?
            .iter()
            .find(|layer| layer["kind"].as_str() == Some("tiled"))?;
        tiled["blocks"]
            .as_array()?
            .iter()
            .any(|block| block["block_id"].as_str() == Some(focused))
            .then(|| focused.to_string())
    }

    async fn select_client(&self, session_id: &str) -> Result<()> {
        let whoami = self.json(&["whoami", "--json"]).await?;
        let current_session = whoami["session_id"].as_str();
        let clients = if let Some(current_session) = current_session {
            self.json(&["client", "ls", "-s", current_session, "--all", "--json"])
                .await?
        } else {
            self.json(&["client", "ls", "--all", "--json"]).await?
        };
        let requested = std::env::var("REX_CLIENT").ok();
        let app = clients["clients"].as_array().into_iter().flatten().find(|client| {
            client["info"]["kind"].as_str() == Some("app") && requested.as_deref().is_none_or(|id| client["client_id"].as_str() == Some(id))
                && (requested.is_some() || client["principal"]["transport"].as_str() == Some("unix"))
        }).ok_or_else(|| anyhow!("No local Rex app client is attached to this session; set REX_CLIENT to select one"))?;
        let client_id = app["client_id"]
            .as_str()
            .ok_or_else(|| anyhow!("Rex app client has no ID"))?;
        self.output(&[
            "-C",
            client_id,
            "do",
            "session.select",
            "--args",
            &format!(r#"{{"session_id":"{}"}}"#, session_id),
        ])
        .await?;
        if let (Some(from), Some(host_id)) = (current_session, whoami["host_id"].as_str()) {
            if from != session_id {
                // Cache failure must not turn a successful switch into an error.
                let _ = LocalSessionSwitch {
                    host_id: host_id.to_string(),
                    client: requested,
                    from: from.to_string(),
                    to: session_id.to_string(),
                }
                .save();
            }
        }
        Ok(())
    }

    async fn select_remote_client(&self, remote: &RexRemote, session_id: &str) -> Result<()> {
        let clients = self
            .json_for_server(
                &remote.server,
                remote.timeout_ms,
                &["client", "ls", "--all", "--json"],
            )
            .await?;
        let app = clients["clients"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|client| client["info"]["kind"].as_str() == Some("app"))
            .ok_or_else(|| {
                anyhow!(
                    "No Rex app client is connected to remote '{}'; open Rex on that host first",
                    remote.name
                )
            })?;
        let client_id = app["client_id"]
            .as_str()
            .ok_or_else(|| anyhow!("Rex remote app client has no ID"))?;
        let output = Command::new(&self.binary)
            .arg("--server")
            .arg(&remote.server)
            .arg("--timeout")
            .arg(format!("{}ms", remote.timeout_ms))
            .arg("--client")
            .arg(client_id)
            .args([
                "do",
                "session.select",
                "--args",
                &format!(r#"{{"session_id":"{}"}}"#, session_id),
            ])
            .output()
            .await?;
        if output.status.success() {
            Ok(())
        } else {
            Err(anyhow!(
                "Rex remote session selection failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    async fn create_from_request(&self, project: &TmuxinatorProject) -> Result<Value> {
        let request = project.rex_request().to_string();
        let mut child = Command::new(&self.binary)
            .args(["api", "call", "session.create", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("could not open Rex request stdin"))?
            .write_all(request.as_bytes())
            .await?;
        let output = child.wait_with_output().await?;
        if !output.status.success() {
            return Err(anyhow!(
                "Rex session.create failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(serde_json::from_slice(&output.stdout)?)
    }
}

#[async_trait]
impl SessionBackend for RexClient {
    fn kind(&self) -> BackendKind {
        BackendKind::Rex
    }
    fn is_inside(&self) -> bool {
        std::env::var("REX_BLOCK").is_ok() && std::env::var("TMUX").is_err()
    }
    fn dependencies(&self) -> Vec<&'static str> {
        vec!["rex"]
    }

    async fn get_session_context(&self) -> Result<SessionContext> {
        let whoami = self.json(&["whoami", "--json"]).await?;
        let current_id = whoami["session_id"].as_str().map(str::to_string);
        let listed = self.local_session_list().await?;
        let mut sessions = Vec::new();
        for (index, item) in listed["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let id = item["session_id"].as_str().unwrap_or_default().to_string();
            let label = item["label"].as_str().unwrap_or(&id).to_string();
            // The picker does not need window counts while listing. Avoid an
            // inspect request for every Rex session on each picker launch;
            // previews fetch detailed session information on demand.
            sessions.push(TmuxSession {
                id,
                name: label,
                last_attached: Utc::now() - Duration::seconds(index as i64),
                windows: 0,
                attached: false,
                current_path: None,
            });
        }
        let current = current_id.as_ref().and_then(|id| {
            sessions
                .iter()
                .find(|session| &session.id == id)
                .map(|session| session.name.clone())
        });
        let (active_sessions, scratch_sessions) = Self::categorize(&sessions, &current);
        let previous_session = LocalSessionSwitch::load().and_then(|last_switch| {
            last_switch
                .previous_session(
                    whoami["host_id"].as_str(),
                    std::env::var("REX_CLIENT").ok().as_deref(),
                    current_id.as_deref(),
                    &sessions,
                )
                .map(str::to_string)
        });
        Ok(SessionContext::new()
            .with_backend("rex")
            .with_current_session(current)
            .with_current_session_id(current_id)
            .with_previous_session(previous_session)
            .with_active_sessions(active_sessions)
            .with_scratch_sessions(scratch_sessions)
            .with_all_tmux_sessions(sessions))
    }

    async fn has_session(&self, session: &str) -> bool {
        self.resolve_id(session).await.is_ok()
    }

    async fn get_remote_sessions(&self) -> Result<Vec<TmuxSession>> {
        Ok(self.fetch_remote_sessions().await)
    }

    fn cached_remote_sessions(&self) -> Vec<TmuxSession> {
        self.cached_sessions()
    }

    async fn get_session_path(&self, session: &str) -> Result<Option<String>> {
        let inspect = self.inspect(session).await?;
        let Some(block) = self.focused_tiled_block(&inspect).await else {
            return Ok(None);
        };
        let session_id = inspect["session_id"]
            .as_str()
            .ok_or_else(|| anyhow!("Rex session has no ID"))?;
        let (remote, _) = self.remote_target(session);
        let output = match remote {
            Some(remote) => {
                self.json_for_server(
                    &remote.server,
                    remote.timeout_ms,
                    &["-s", session_id, "block", "call", "-b", &block, "pwd", "{}"],
                )
                .await?
            }
            None => {
                self.json(&["-s", session_id, "block", "call", "-b", &block, "pwd", "{}"])
                    .await?
            }
        };
        let pwd = output["pwd"].as_str().map(|value| {
            value
                .strip_prefix("file://")
                .unwrap_or(value)
                .replace("%20", " ")
        });
        Ok(pwd)
    }

    async fn switch_session(&self, session: &str) -> Result<()> {
        let remote = self.remote_target(session).0.cloned();
        let id = self.resolve_id(session).await?;
        match remote {
            Some(remote) => self.select_remote_client(&remote, &id).await,
            None => self.select_client(&id).await,
        }
    }

    async fn new_session(&self, label: &str, path: Option<&str>) -> Result<()> {
        let mut args = vec!["new", label];
        if let Some(path) = path {
            args.extend(["--cwd", path]);
        }
        args.push("--json");
        let result = self.output(&args).await.map(|_| ());
        self.invalidate_list_cache().await;
        result
    }
    async fn kill_session(&self, session: &str) -> Result<()> {
        let result = self
            .output(&["kill", &self.resolve_id(session).await?])
            .await
            .map(|_| ());
        self.invalidate_list_cache().await;
        result
    }
    async fn rename_session(&self, session: &str, label: &str) -> Result<()> {
        let result = self
            .output(&[
                "session",
                "rename",
                "-s",
                &self.resolve_id(session).await?,
                label,
            ])
            .await
            .map(|_| ());
        self.invalidate_list_cache().await;
        result
    }
    async fn capture_session(&self, session: &str) -> Result<String> {
        let remote = self.remote_target(session).0.cloned();
        let id = self.resolve_id(session).await?;
        match remote {
            Some(remote) => {
                self.output_for_server(
                    &remote.server,
                    remote.timeout_ms,
                    &["capture", "-s", &id, "--format=vt", "--trim"],
                )
                .await
            }
            None => {
                self.output(&["capture", "-s", &id, "--format=vt", "--trim"])
                    .await
            }
        }
    }
    async fn get_session_info(&self, session: &str) -> Result<(u32, bool)> {
        let inspect = self.inspect(session).await?;
        Ok((
            inspect["windows"]
                .as_array()
                .map_or(0, |windows| windows.len() as u32),
            false,
        ))
    }
    async fn list_windows(&self, session: &str) -> Result<Vec<String>> {
        let inspect = self.inspect(session).await?;
        let active = inspect["active_window_id"].as_str();
        Ok(inspect["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, window)| {
                let label = window["label"]
                    .as_str()
                    .or_else(|| window["window_id"].as_str())
                    .unwrap_or("window");
                let marker = if window["window_id"].as_str() == active {
                    " *"
                } else {
                    ""
                };
                format!("{}:{}{}", index + 1, label, marker)
            })
            .collect())
    }
    async fn create_project(&self, project: &TmuxinatorProject) -> Result<()> {
        let created = self.create_from_request(project).await?;
        self.invalidate_list_cache().await;
        let session_id = created["session_id"]
            .as_str()
            .ok_or_else(|| anyhow!("Rex did not return a session ID"))?;
        let (window_index, pane_index) = project.startup_indices();
        if let Some(window) = created["initial_windows"]
            .as_array()
            .and_then(|windows| windows.get(window_index))
        {
            if let Some(block) = window["block_ids"]
                .as_array()
                .and_then(|blocks| blocks.get(pane_index))
                .and_then(Value::as_str)
            {
                self.output(&[
                    "api",
                    "call",
                    "-s",
                    session_id,
                    "session.focus_block",
                    &format!(
                        r#"{{"session_id":"{}","block_id":"{}"}}"#,
                        session_id, block
                    ),
                ])
                .await?;
            }
        }
        Ok(())
    }
    fn sanitize_session_name(&self, name: &str) -> String {
        name.to_string()
    }
}

fn remote_host(name: &str) -> Option<&str> {
    name.rsplit_once(" (remote:")
        .and_then(|(_, host)| host.strip_suffix(')'))
}

fn merge_remote_listings(
    cached: Vec<TmuxSession>,
    refreshed: Vec<(String, Option<Vec<TmuxSession>>)>,
) -> Vec<TmuxSession> {
    let mut sessions = Vec::new();
    let mut failed_hosts = HashSet::new();
    for (host, result) in refreshed {
        match result {
            Some(host_sessions) => sessions.extend(host_sessions),
            None => {
                failed_hosts.insert(host);
            }
        }
    }
    for session in cached {
        if remote_host(&session.name).is_some_and(|host| failed_hosts.contains(host)) {
            sessions.push(session);
        }
    }
    sessions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_session_must_match_the_current_switch_and_still_exist() {
        let last_switch = LocalSessionSwitch {
            host_id: "local".into(),
            client: Some("app".into()),
            from: "session:a".into(),
            to: "session:b".into(),
        };
        let sessions = [TmuxSession {
            id: "session:a".into(),
            name: "renamed".into(),
            last_attached: Utc::now(),
            windows: 1,
            attached: false,
            current_path: None,
        }];
        let mut scratch = sessions.clone();
        scratch[0].name = "quick-terminal".into();
        let previous = |current, sessions| {
            last_switch.previous_session(Some("local"), Some("app"), Some(current), sessions)
        };

        assert_eq!(previous("session:b", &sessions), Some("renamed"));
        assert_eq!(previous("session:c", &sessions), None);
        assert_eq!(previous("session:b", &[]), None);
        assert_eq!(
            last_switch.previous_session(Some("local"), None, Some("session:b"), &sessions),
            None
        );
        assert_eq!(previous("session:b", &scratch), None);
    }

    fn remote_session(name: &str) -> TmuxSession {
        TmuxSession {
            id: name.into(),
            name: name.into(),
            last_attached: Utc::now(),
            windows: 1,
            attached: false,
            current_path: None,
        }
    }

    #[test]
    fn failed_remote_hosts_keep_their_cached_sessions() {
        let cached = vec![
            remote_session("api (remote:studio)"),
            remote_session("web (remote:office)"),
        ];
        let merged = merge_remote_listings(
            cached,
            vec![
                (
                    "studio".into(),
                    Some(vec![remote_session("notes (remote:studio)")]),
                ),
                ("office".into(), None),
            ],
        );
        let names: Vec<_> = merged.iter().map(|session| session.name.as_str()).collect();
        assert!(names.contains(&"notes (remote:studio)"));
        assert!(names.contains(&"web (remote:office)"));
        assert!(!names.contains(&"api (remote:studio)"));
    }

    #[test]
    fn successful_empty_remote_listing_drops_that_host() {
        let merged = merge_remote_listings(
            vec![remote_session("api (remote:studio)")],
            vec![("studio".into(), Some(Vec::new()))],
        );
        assert!(merged.is_empty());
    }
}
