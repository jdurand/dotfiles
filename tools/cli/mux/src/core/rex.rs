use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use chrono::{Duration, Utc};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration as StdDuration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::task::JoinSet;

use crate::config::RexRemote;
use crate::core::backend::{BackendKind, SessionBackend};
use crate::core::session::{is_floating_session, SessionContext, TmuxSession};
use crate::core::tmuxinator_config::TmuxinatorProject;

const REX_FALLBACK: &str =
    "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex";
/// Local Rex RPCs should finish quickly; a hung CLI must not pin the picker.
const LOCAL_COMMAND_TIMEOUT_MS: u64 = 2_000;
/// Remote picker RPCs get a hard kill deadline even when `rex --timeout` is ignored.
const REMOTE_HARD_TIMEOUT_MS: u64 = 500;
const INSPECT_CACHE_TTL: StdDuration = StdDuration::from_millis(1500);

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
    inspect_cache: tokio::sync::Mutex<HashMap<String, (std::time::Instant, Value)>>,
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
            inspect_cache: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_binary(binary: impl Into<String>) -> Self {
        let mut client = Self::new();
        client.binary = binary.into();
        client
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
        self.output_with_timeout(args, LOCAL_COMMAND_TIMEOUT_MS)
            .await
    }

    async fn output_with_timeout(&self, args: &[&str], timeout_ms: u64) -> Result<String> {
        let mut cmd = Command::new(&self.binary);
        cmd.args(args);
        let output = run_rex_command(cmd, timeout_ms)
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
        let budget = remote_budget(timeout_ms);
        let mut cmd = Command::new(&self.binary);
        cmd.arg("--server")
            .arg(server)
            .arg("--timeout")
            .arg(format!("{}ms", budget))
            .args(args);
        let output = run_rex_command(cmd, budget)
            .await
            .context("Rex remote request timed out")?;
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
        let budget = remote_budget(remote.timeout_ms);
        let mut cmd = Command::new(binary);
        cmd.arg("--server")
            .arg(&remote.server)
            .arg("--timeout")
            .arg(format!("{}ms", budget))
            .args(["ls", "--json"]);
        let output = run_rex_command(cmd, budget)
            .await
            .context("Rex remote request timed out")?;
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
                    current_path: path_from_json(item),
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
        let cache_key = match remote {
            Some(remote) => format!("{}:{id}", remote.server),
            None => id.clone(),
        };
        {
            let cache = self.inspect_cache.lock().await;
            if let Some((stored_at, value)) = cache.get(&cache_key) {
                if stored_at.elapsed() < INSPECT_CACHE_TTL {
                    return Ok(value.clone());
                }
            }
        }
        let inspect = match remote {
            Some(remote) => {
                self.json_for_server(
                    &remote.server,
                    remote.timeout_ms,
                    &["session", "inspect", &id, "--json"],
                )
                .await?
            }
            None => self.json(&["session", "inspect", &id, "--json"]).await?,
        };
        self.inspect_cache
            .lock()
            .await
            .insert(cache_key, (std::time::Instant::now(), inspect.clone()));
        Ok(inspect)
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
        let budget = remote_budget(remote.timeout_ms);
        let mut cmd = Command::new(&self.binary);
        cmd.arg("--server")
            .arg(&remote.server)
            .arg("--timeout")
            .arg(format!("{}ms", budget))
            .arg("--client")
            .arg(client_id)
            .args([
                "do",
                "session.select",
                "--args",
                &format!(r#"{{"session_id":"{}"}}"#, session_id),
            ]);
        let output = run_rex_command(cmd, budget).await?;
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
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("could not open Rex request stdin"))?
            .write_all(request.as_bytes())
            .await?;
        let output = match tokio::time::timeout(
            StdDuration::from_millis(LOCAL_COMMAND_TIMEOUT_MS),
            child.wait_with_output(),
        )
        .await
        {
            Ok(result) => result?,
            Err(_) => {
                return Err(anyhow!(
                    "rex command timed out after {}ms",
                    LOCAL_COMMAND_TIMEOUT_MS
                ));
            }
        };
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
                current_path: path_from_json(item),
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
        // Never `block call pwd` from the picker. That RPC talks to a live
        // terminal, is proxied over SSH for remote rows, and can stall the
        // whole Rex app when the target block never answers. Worktree discovery
        // calls this for every session at startup, including with preview off.
        let inspect = self.inspect(session).await?;
        Ok(path_from_inspect(&inspect))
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
        let remote = self.remote_target(session).0.cloned();
        let id = self.resolve_id(session).await?;
        // Rex documents `rex session rename [SESSION] LABEL`.
        let new_label = crate::core::session::remote_display_label(label);
        let result = match remote {
            Some(remote) => self
                .output_for_server(
                    &remote.server,
                    remote.timeout_ms,
                    &["session", "rename", &id, new_label],
                )
                .await
                .map(|_| ()),
            None => self
                .output(&["session", "rename", &id, new_label])
                .await
                .map(|_| ()),
        };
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

fn remote_budget(timeout_ms: u64) -> u64 {
    timeout_ms.clamp(1, REMOTE_HARD_TIMEOUT_MS)
}

fn configure_rex_command(cmd: &mut Command) {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
}

async fn run_rex_command(mut cmd: Command, timeout_ms: u64) -> Result<std::process::Output> {
    configure_rex_command(&mut cmd);
    let mut child = cmd.spawn().context("Failed to execute rex")?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("rex stdout was not piped"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow!("rex stderr was not piped"))?;
    let collect = async {
        let mut stdout_buf = Vec::new();
        let mut stderr_buf = Vec::new();
        let (_, _, status) = tokio::try_join!(
            stdout.read_to_end(&mut stdout_buf),
            stderr.read_to_end(&mut stderr_buf),
            child.wait(),
        )?;
        Ok::<_, std::io::Error>(std::process::Output {
            status,
            stdout: stdout_buf,
            stderr: stderr_buf,
        })
    };
    match tokio::time::timeout(StdDuration::from_millis(timeout_ms), collect).await {
        Ok(result) => result.context("Failed to execute rex"),
        Err(_) => {
            let _ = child.kill().await;
            Err(anyhow!("rex command timed out after {timeout_ms}ms"))
        }
    }
}

fn decode_pwd(value: &str) -> String {
    value
        .strip_prefix("file://")
        .unwrap_or(value)
        .replace("%20", " ")
}

fn path_from_json(value: &Value) -> Option<String> {
    for key in [
        "cwd",
        "pwd",
        "working_directory",
        "current_path",
        "directory",
    ] {
        if let Some(path) = value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            return Some(decode_pwd(path));
        }
    }
    None
}

fn path_from_inspect(inspect: &Value) -> Option<String> {
    if let Some(path) = path_from_json(inspect) {
        return Some(path);
    }
    let active_window = inspect["active_window_id"].as_str();
    let windows = inspect["windows"].as_array()?;
    let window = windows
        .iter()
        .find(|window| window["window_id"].as_str() == active_window)
        .or_else(|| windows.first())?;
    if let Some(path) = path_from_json(window) {
        return Some(path);
    }
    let focused = window["focused_block_id"].as_str();
    for layer in window["layers"].as_array().into_iter().flatten() {
        for block in layer["blocks"].as_array().into_iter().flatten() {
            if focused.is_some() && block["block_id"].as_str() != focused {
                continue;
            }
            if let Some(path) = path_from_json(block) {
                return Some(path);
            }
        }
    }
    None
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

    #[test]
    fn inspect_cwd_does_not_need_a_block_call() {
        let inspect = serde_json::json!({
            "session_id": "session:1",
            "cwd": "file:///Users/jim/src/dotfiles"
        });
        assert_eq!(
            path_from_inspect(&inspect).as_deref(),
            Some("/Users/jim/src/dotfiles")
        );
    }

    #[test]
    fn remote_timeout_is_capped() {
        assert_eq!(remote_budget(750), 500);
        assert_eq!(remote_budget(200), 200);
    }

    fn process_is_running(pid: i32) -> bool {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let state = stat.rsplit(')').next().unwrap_or("").trim().chars().next();
        matches!(state, Some('R' | 'S' | 'D'))
    }

    #[tokio::test]
    async fn hung_rex_child_is_killed_when_the_hard_timeout_fires() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("hang-rex");
        let pid_file = dir.path().join("pid");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho $$ > '{}'\nexec sleep 30\n",
                pid_file.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let cmd = Command::new(&script);
        let started = std::time::Instant::now();
        let err = run_rex_command(cmd, 200).await.unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(started.elapsed() < StdDuration::from_secs(2));
        let pid: i32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        std::thread::sleep(StdDuration::from_millis(50));
        assert!(
            !process_is_running(pid),
            "hung rex child {pid} was still running"
        );
    }

    fn write_fake_rex(
        dir: &std::path::Path,
        log: &std::path::Path,
        state: &std::path::Path,
    ) -> std::path::PathBuf {
        let script = dir.join("rex");
        std::fs::write(
            &script,
            format!(
                r#"#!/usr/bin/env python3
import json, os, sys
log = {log:?}
state_path = {state:?}
with open(log, "a", encoding="utf-8") as fh:
    fh.write(" ".join(sys.argv[1:]) + "\n")
args = sys.argv[1:]
cleaned = []
remote = False
i = 0
while i < len(args):
    arg = args[i]
    if arg in ("--server", "-S"):
        remote = True
        i += 2
        continue
    if arg in ("--timeout", "--client", "-C"):
        i += 2
        continue
    cleaned.append(arg)
    i += 1

def load():
    with open(state_path, encoding="utf-8") as fh:
        return json.load(fh)

def save(data):
    with open(state_path, "w", encoding="utf-8") as fh:
        json.dump(data, fh)

def dump(obj):
    json.dump(obj, sys.stdout)
    sys.stdout.write("\n")

data = load()
bucket = "remote" if remote else "local"
if cleaned[:1] == ["whoami"]:
    dump({{"session_id": "session:local", "host_id": "local"}})
elif cleaned[:1] == ["ls"]:
    dump({{"sessions": data[bucket]}})
elif cleaned[:2] == ["session", "inspect"]:
    dump({{"session_id": cleaned[2] if len(cleaned) > 2 else "", "windows": []}})
elif cleaned[:2] == ["session", "rename"]:
    rest = cleaned[2:]
    if len(rest) != 2 or rest[0].startswith("-"):
        sys.stderr.write("usage: rex session rename [SESSION] LABEL\n")
        sys.exit(2)
    session, label = rest
    found = False
    for item in data[bucket]:
        if item["session_id"] == session or item["label"] == session:
            item["label"] = label
            found = True
    if not found:
        sys.stderr.write("session not found\n")
        sys.exit(1)
    save(data)
elif cleaned[:1] == ["capture"]:
    sys.stdout.write("preview\n")
elif cleaned[:2] == ["client", "ls"]:
    dump({{"clients": []}})
else:
    dump({{}})
"#,
                log = log.display().to_string(),
                state = state.display().to_string(),
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        script
    }

    #[tokio::test]
    async fn rename_session_uses_positional_rex_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("rex.log");
        let state = dir.path().join("sessions.json");
        std::fs::write(&log, "").unwrap();
        std::fs::write(
            &state,
            r#"{"local":[{"session_id":"session:notes","label":"notes"}],"remote":[{"session_id":"session:api","label":"api"}]}"#,
        )
        .unwrap();
        let rex = write_fake_rex(dir.path(), &log, &state);
        let client = RexClient::with_binary(rex.to_string_lossy().to_string());
        client.rename_session("notes", "journal").await.unwrap();
        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(
            calls
                .lines()
                .any(|line| line == "session rename session:notes journal"),
            "unexpected rex rename invocation:\n{calls}"
        );
        assert!(
            !calls.contains("rename -s"),
            "rename still passed -s:\n{calls}"
        );
        let listed = client.get_session_context().await.unwrap();
        assert!(listed
            .all_tmux_sessions
            .iter()
            .any(|session| session.name == "journal"));
    }

    #[tokio::test]
    async fn rename_remote_session_uses_server_and_strips_display_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("rex.log");
        let state = dir.path().join("sessions.json");
        std::fs::write(&log, "").unwrap();
        std::fs::write(
            &state,
            r#"{"local":[{"session_id":"session:notes","label":"notes"}],"remote":[{"session_id":"session:api","label":"api"}]}"#,
        )
        .unwrap();
        let rex = write_fake_rex(dir.path(), &log, &state);
        let client = RexClient::with_binary(rex.to_string_lossy().to_string()).with_remotes(vec![
            crate::config::RexRemote {
                name: "studio".into(),
                server: "studio".into(),
                timeout_ms: 750,
            },
        ]);
        client
            .rename_session("api (remote:studio)", "web (remote:studio)")
            .await
            .unwrap();
        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(
            calls.lines().any(|line| {
                line.contains("--server studio") && line.contains("session rename session:api web")
            }),
            "remote rename missed --server or positional args:\n{calls}"
        );
        let remote: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
        assert_eq!(remote["remote"][0]["label"], "web");
    }
}
