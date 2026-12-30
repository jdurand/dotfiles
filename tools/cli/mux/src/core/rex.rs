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
use crate::core::rex_snapshot::{load_snapshot, snapshot_is_remote, SnapshotLoad};
use crate::core::session::{is_floating_session, SessionContext, TmuxSession};
use crate::core::tmuxinator_config::TmuxinatorProject;

const REX_FALLBACK: &str =
    "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex";
const ORIGIN_TIMEOUT_MS: u64 = 750;
/// Local Rex RPCs should finish quickly; a hung CLI must not pin the picker.
const LOCAL_COMMAND_TIMEOUT_MS: u64 = 2_000;
/// Remote picker RPCs get a hard kill deadline even when `rex --timeout` is ignored.
const REMOTE_HARD_TIMEOUT_MS: u64 = 500;
const INSPECT_CACHE_TTL: StdDuration = StdDuration::from_millis(1500);

#[derive(Clone, Debug)]
enum ServerTarget {
    /// Honour the process environment, including `REX_SERVER`.
    Default,
    /// This machine's own Rex server, ignoring `REX_SERVER`.
    MachineLocal,
    Named(String),
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct RemoteSessionCache {
    sessions: Vec<TmuxSession>,
    /// Display host name to the server address that listed it.
    #[serde(default)]
    servers: HashMap<String, String>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct SessionSwitch {
    #[serde(default)]
    host_id: String,
    #[serde(default)]
    client: Option<String>,
    from: String,
    to: String,
    #[serde(default)]
    from_server: Option<String>,
    #[serde(default)]
    to_server: Option<String>,
    #[serde(default)]
    from_label: Option<String>,
    #[serde(default)]
    to_label: Option<String>,
    #[serde(default)]
    origin_server: Option<String>,
}

impl SessionSwitch {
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

    fn previous_session(
        &self,
        host_id: Option<&str>,
        client: Option<&str>,
        current_id: Option<&str>,
        current_server: Option<&str>,
        sessions: &[TmuxSession],
    ) -> Option<String> {
        if self.from == self.to {
            return None;
        }
        let crossed_servers = match (self.from_server.as_deref(), self.to_server.as_deref()) {
            (Some(from), Some(to)) => !servers_match(from, to),
            _ => false,
        };
        if crossed_servers {
            if current_id != Some(self.to.as_str()) {
                return None;
            }
            if let (Some(to_server), Some(current_server)) =
                (self.to_server.as_deref(), current_server)
            {
                if !servers_match(to_server, current_server) {
                    return None;
                }
            }
        } else if host_id != Some(self.host_id.as_str())
            || client != self.client.as_deref()
            || current_id != Some(self.to.as_str())
        {
            return None;
        }
        if let Some(session) = sessions
            .iter()
            .find(|session| session.id == self.from && !is_floating_session(&session.name))
        {
            return Some(session.name.clone());
        }
        let label = self.from_label.as_deref()?;
        if is_floating_session(label) {
            return None;
        }
        if sessions.iter().any(|session| session.name == label) || label.contains(" (remote:") {
            return Some(label.to_string());
        }
        None
    }
}

struct SwitchEnd {
    server: Option<String>,
    id: String,
    label: Option<String>,
}

pub struct RexClient {
    binary: String,
    remotes: Vec<RexRemote>,
    origin_server: Option<String>,
    snapshot: SnapshotLoad,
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
            origin_server: None,
            snapshot: load_snapshot(None),
            list_cache: tokio::sync::Mutex::new(None),
            inspect_cache: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    #[allow(dead_code)]
    pub fn with_binary(mut self, binary: impl Into<String>) -> Self {
        self.binary = binary.into();
        self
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

    pub fn with_snapshot(mut self, cli_value: Option<&str>) -> Self {
        self.snapshot = load_snapshot(cli_value);
        self
    }

    pub fn with_origin_server(mut self, origin: Option<String>) -> Self {
        self.origin_server = origin.and_then(|value| {
            let trimmed = value.trim().to_string();
            (!trimmed.is_empty()).then_some(trimmed)
        });
        self
    }

    async fn output(&self, args: &[&str]) -> Result<String> {
        self.output_on(&ServerTarget::Default, Some(LOCAL_COMMAND_TIMEOUT_MS), args)
            .await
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
        serde_json::from_str(
            &self
                .output_on(
                    &ServerTarget::Named(server.to_string()),
                    Some(timeout_ms),
                    args,
                )
                .await?,
        )
        .context("Rex remote returned invalid JSON")
    }

    async fn output_for_server(
        &self,
        server: &str,
        timeout_ms: u64,
        args: &[&str],
    ) -> Result<String> {
        self.output_on(
            &ServerTarget::Named(server.to_string()),
            Some(timeout_ms),
            args,
        )
        .await
    }

    async fn output_on(
        &self,
        target: &ServerTarget,
        timeout_ms: Option<u64>,
        args: &[&str],
    ) -> Result<String> {
        let mut command = Command::new(&self.binary);
        match target {
            ServerTarget::Default => {}
            ServerTarget::MachineLocal => {
                command.env_remove("REX_SERVER");
            }
            ServerTarget::Named(server) => {
                command.arg("--server").arg(server);
            }
        }
        let budget = match target {
            ServerTarget::Named(_) => remote_budget(timeout_ms.unwrap_or(ORIGIN_TIMEOUT_MS)),
            ServerTarget::Default | ServerTarget::MachineLocal => {
                timeout_ms.unwrap_or(LOCAL_COMMAND_TIMEOUT_MS)
            }
        };
        if matches!(target, ServerTarget::Named(_)) {
            command.arg("--timeout").arg(format!("{budget}ms"));
        }
        command.args(args);
        let output = run_rex_command(command, budget)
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

    async fn json_on(
        &self,
        target: &ServerTarget,
        timeout_ms: Option<u64>,
        args: &[&str],
    ) -> Result<Value> {
        serde_json::from_str(&self.output_on(target, timeout_ms, args).await?)
            .context("Rex returned invalid JSON")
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

    fn remote_name_for_server(&self, server: &str, whoami: Option<&Value>) -> String {
        if let Some(remote) = self
            .remotes
            .iter()
            .find(|remote| servers_match(&remote.server, server))
        {
            return remote.name.clone();
        }
        whoami
            .and_then(|value| {
                value["host"]
                    .as_str()
                    .or_else(|| value["hostname"].as_str())
                    .or_else(|| value["server_name"].as_str())
                    .or_else(|| value["tailscale"]["dns_name"].as_str())
            })
            .filter(|name| !name.is_empty())
            .unwrap_or(server)
            .to_string()
    }

    fn labelled_remote_name(&self, label: &str, server: &str, whoami: Option<&Value>) -> String {
        format!(
            "{} (remote:{})",
            label,
            self.remote_name_for_server(server, whoami)
        )
    }

    async fn remote_sessions(binary: String, remote: RexRemote) -> Result<Vec<TmuxSession>> {
        let budget = remote_budget(remote.timeout_ms);
        let mut cmd = Command::new(binary);
        cmd.arg("--server")
            .arg(&remote.server)
            .arg("--timeout")
            .arg(format!("{budget}ms"))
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
        // `$XDG_CACHE_HOME` wins. Otherwise macOS uses `~/Library/Caches` and
        // Linux uses `~/.cache`.
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(dirs::cache_dir)
            .or_else(|| dirs::home_dir().map(|home| home.join(".cache")))
            .map(|dir| dir.join("mux-session-manager"))
    }

    fn remote_cache_path() -> Option<PathBuf> {
        Some(Self::cache_dir()?.join("rex-remotes.json"))
    }

    fn read_remote_cache() -> Option<RemoteSessionCache> {
        let path = Self::remote_cache_path()?;
        let contents = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&contents).ok()
    }

    fn cached_sessions(&self) -> Vec<TmuxSession> {
        let Some(cache) = Self::read_remote_cache() else {
            return Vec::new();
        };
        cache
            .sessions
            .into_iter()
            .filter(|session| {
                self.remote_target(&session.name).0.is_some()
                    || remote_host(&session.name).is_some()
            })
            .collect()
    }

    fn cached_server_for_host(&self, host: &str) -> Option<String> {
        Self::read_remote_cache()?.servers.get(host).cloned()
    }

    fn timeout_for_server(&self, server: &str) -> u64 {
        self.remotes
            .iter()
            .find(|remote| servers_match(&remote.server, server))
            .map(|remote| remote.timeout_ms)
            .unwrap_or(ORIGIN_TIMEOUT_MS)
    }

    async fn write_cached_sessions(sessions: &[TmuxSession], servers: HashMap<String, String>) {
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
            servers,
        }) else {
            return;
        };
        let temporary = path.with_extension("json.new");
        if tokio::fs::write(&temporary, contents).await.is_ok() {
            let _ = tokio::fs::rename(temporary, path).await;
        }
    }

    async fn current_whoami(&self) -> Result<Value> {
        self.json(&["whoami", "--json"]).await
    }

    fn env_server() -> Option<String> {
        std::env::var("REX_SERVER")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn whoami_server(whoami: &Value) -> Option<String> {
        whoami["endpoint"]
            .as_str()
            .or_else(|| whoami["server"].as_str())
            .or_else(|| whoami["listener"].as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    }

    fn current_server_id(whoami: &Value) -> Option<String> {
        Self::env_server().or_else(|| Self::whoami_server(whoami))
    }

    fn snapshot_remote(&self, whoami: &Value) -> bool {
        self.snapshot
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot_is_remote(snapshot, whoami["host_id"].as_str()))
    }

    fn snapshot_sessions(&self) -> Vec<TmuxSession> {
        let Some(snapshot) = self.snapshot.snapshot.as_ref() else {
            return Vec::new();
        };
        snapshot
            .sessions
            .iter()
            .enumerate()
            .map(|(index, session)| TmuxSession {
                id: session.id.clone(),
                name: session.label.clone(),
                last_attached: Utc::now() - Duration::seconds(index as i64),
                windows: 0,
                attached: false,
                current_path: None,
            })
            .collect()
    }

    fn snapshot_session_id(&self, session: &str) -> Option<String> {
        self.snapshot_session_match(session).ok().flatten()
    }

    fn snapshot_session_match(&self, session: &str) -> Result<Option<String>> {
        if session.contains(" (remote:") {
            return Ok(None);
        }
        let Some(snapshot) = self.snapshot.snapshot.as_ref() else {
            return Ok(None);
        };
        let matches: Vec<&str> = snapshot
            .sessions
            .iter()
            .filter(|item| item.label == session || item.id == session)
            .map(|item| item.id.as_str())
            .collect();
        match matches.as_slice() {
            [] => Ok(None),
            [id] => Ok(Some((*id).to_string())),
            _ => Err(anyhow!(
                "Rex snapshot has multiple sessions named '{session}'"
            )),
        }
    }

    async fn snapshot_remote_now(&self) -> bool {
        let Some(snapshot) = self.snapshot.snapshot.as_ref() else {
            return false;
        };
        let Ok(whoami) = self.current_whoami().await else {
            return false;
        };
        snapshot_is_remote(snapshot, whoami["host_id"].as_str())
    }

    async fn snapshot_only_local_row(&self, session: &str) -> Result<bool> {
        if !self.snapshot_remote_now().await {
            return Ok(false);
        }
        Ok(self.snapshot_session_match(session)?.is_some())
    }

    async fn hand_off_local_selection(&self, session: &str) -> Result<bool> {
        let Some(snapshot) = self.snapshot.snapshot.as_ref() else {
            return Ok(false);
        };
        let whoami = self.current_whoami().await.unwrap_or(Value::Null);
        if !snapshot_is_remote(snapshot, whoami["host_id"].as_str()) {
            return Ok(false);
        }
        let Some(id) = self.snapshot_session_match(session)? else {
            return Ok(false);
        };
        let path = std::env::var(crate::core::rex_snapshot::PICK_RESULT_ENV)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                anyhow!(
                    "local Rex session '{session}' needs MUX_REX_PICK_RESULT so the Mac client can switch"
                )
            })?;
        let result = serde_json::json!({
            "action": "local",
            "session_id": id,
            "label": session,
        });
        std::fs::write(&path, result.to_string())?;
        Ok(true)
    }

    pub async fn context_diagnostics(&self) -> String {
        let whoami = self.current_whoami().await.unwrap_or(Value::Null);
        let live_host = whoami["host_id"].as_str().unwrap_or("unknown");
        let endpoint = Self::whoami_server(&whoami).unwrap_or_else(|| "unknown".to_string());
        let snapshot_host = self
            .snapshot
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.host_id.as_str())
            .unwrap_or("none");
        let remote = self.snapshot_remote(&whoami) || Self::is_remote_context(&whoami);
        let mut lines = vec![
            "Rex context:".to_string(),
            format!(
                "  REX_SERVER: {}",
                Self::env_server().unwrap_or_else(|| "unset".to_string())
            ),
            format!("  live host_id: {live_host}"),
            format!("  live endpoint: {endpoint}"),
            format!("  snapshot host_id: {snapshot_host}"),
            format!(
                "  snapshot error: {}",
                self.snapshot.error.as_deref().unwrap_or("none")
            ),
            format!("  remote context: {remote}"),
            format!(
                "  snapshot sessions: {}",
                self.snapshot
                    .snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.sessions.len())
                    .unwrap_or(0)
            ),
        ];
        if let Ok(context) = self.get_session_context().await {
            lines.push(format!(
                "  previous session: {}",
                context.previous_session.as_deref().unwrap_or("none")
            ));
            for session in &context.all_tmux_sessions {
                let source = if session.name.contains(" (remote:") {
                    "remote"
                } else if self.snapshot_session_id(&session.name).is_some() {
                    "snapshot"
                } else {
                    "live"
                };
                lines.push(format!("  row: {} [{source}]", session.name));
            }
        }
        lines.join("\n")
    }

    fn is_remote_context(whoami: &Value) -> bool {
        if let Some(server) = Self::env_server() {
            if !is_local_server_address(&server) {
                return true;
            }
        }
        if let Some(server) = Self::whoami_server(whoami) {
            if !is_local_server_address(&server) {
                return true;
            }
        }
        matches!(
            whoami["principal"]["transport"].as_str(),
            Some("tailscale" | "tcp" | "http" | "https" | "ssh")
        )
    }

    async fn probe_server(&self, target: &ServerTarget) -> Option<Value> {
        self.json_on(target, Some(ORIGIN_TIMEOUT_MS), &["whoami", "--json"])
            .await
            .ok()
    }

    async fn resolve_origin_target(&self, current: &Value) -> Option<ServerTarget> {
        if !Self::is_remote_context(current) {
            return None;
        }
        let current_id = Self::current_server_id(current);
        let current_host = current["host_id"].as_str();
        let mut candidates = Vec::new();
        if let Ok(origin) = std::env::var("MUX_REX_ORIGIN_SERVER") {
            let origin = origin.trim().to_string();
            if !origin.is_empty() {
                candidates.push(ServerTarget::Named(origin));
            }
        }
        if let Some(origin) = &self.origin_server {
            candidates.push(ServerTarget::Named(origin.clone()));
        }
        if let Some(last) = SessionSwitch::load() {
            if let Some(server) = last.origin_server.filter(|server| !server.is_empty()) {
                candidates.push(ServerTarget::Named(server));
            }
        }
        if let Some(home) = self.home_server().await {
            candidates.push(ServerTarget::Named(home));
        }
        candidates.push(ServerTarget::MachineLocal);

        for candidate in candidates {
            if let ServerTarget::Named(server) = &candidate {
                if current_id
                    .as_deref()
                    .is_some_and(|current| servers_match(current, server))
                {
                    continue;
                }
            }
            let Some(whoami) = self.probe_server(&candidate).await else {
                continue;
            };
            let same_host = current_host.is_some() && whoami["host_id"].as_str() == current_host;
            let same_server = match (
                Self::whoami_server(&whoami)
                    .as_deref()
                    .or(match &candidate {
                        ServerTarget::Named(server) => Some(server.as_str()),
                        ServerTarget::MachineLocal => None,
                        ServerTarget::Default => None,
                    }),
                current_id.as_deref(),
            ) {
                (Some(origin), Some(current)) => servers_match(origin, current),
                _ => false,
            };
            if same_host || same_server {
                continue;
            }
            return Some(candidate);
        }
        None
    }

    async fn home_server(&self) -> Option<String> {
        if let Ok(value) = self
            .json_on(
                &ServerTarget::MachineLocal,
                Some(ORIGIN_TIMEOUT_MS),
                &["home", "--json"],
            )
            .await
        {
            if let Some(server) = home_endpoint(&value) {
                return Some(server);
            }
        }
        let output = self
            .output_on(
                &ServerTarget::MachineLocal,
                Some(ORIGIN_TIMEOUT_MS),
                &["home"],
            )
            .await
            .ok()?;
        output
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.eq_ignore_ascii_case("none"))
            .map(str::to_string)
    }

    fn origin_server_id(target: &ServerTarget, whoami: Option<&Value>) -> Option<String> {
        match target {
            ServerTarget::Named(server) => Some(server.clone()),
            ServerTarget::MachineLocal => whoami.and_then(Self::whoami_server),
            ServerTarget::Default => {
                Self::env_server().or_else(|| whoami.and_then(Self::whoami_server))
            }
        }
    }

    fn sessions_from_list(listed: &Value, rename: impl Fn(&str) -> String) -> Vec<TmuxSession> {
        listed["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, item)| {
                let id = item["session_id"].as_str().unwrap_or_default().to_string();
                let label = item["label"].as_str().unwrap_or(&id).to_string();
                TmuxSession {
                    id,
                    name: rename(&label),
                    last_attached: Utc::now() - Duration::seconds(index as i64),
                    windows: 0,
                    attached: false,
                    current_path: path_from_json(item),
                }
            })
            .collect()
    }

    async fn list_sessions_on(&self, target: &ServerTarget) -> Result<Vec<TmuxSession>> {
        let listed = match target {
            ServerTarget::Default => self.local_session_list().await?,
            _ => {
                self.json_on(target, Some(ORIGIN_TIMEOUT_MS), &["ls", "--json"])
                    .await?
            }
        };
        Ok(Self::sessions_from_list(&listed, str::to_string))
    }

    async fn fetch_remote_sessions(&self) -> Vec<TmuxSession> {
        let cached = self.cached_sessions();
        let current = self.current_whoami().await.ok();
        let origin = if let Some(whoami) = current.as_ref() {
            self.resolve_origin_target(whoami).await
        } else {
            None
        };
        let origin_id = origin
            .as_ref()
            .and_then(|target| Self::origin_server_id(target, None));
        let current_id = current.as_ref().and_then(Self::current_server_id);
        let remote_context = current
            .as_ref()
            .is_some_and(|whoami| Self::is_remote_context(whoami) || self.snapshot_remote(whoami));

        let mut remotes = self.remotes.clone();
        if remote_context {
            if let Some(server) = current_id.clone() {
                let already = remotes
                    .iter()
                    .any(|remote| servers_match(&remote.server, &server));
                let is_origin = origin_id
                    .as_deref()
                    .is_some_and(|origin| servers_match(origin, &server));
                if !already && !is_origin {
                    remotes.push(RexRemote {
                        name: self.remote_name_for_server(&server, current.as_ref()),
                        server,
                        timeout_ms: ORIGIN_TIMEOUT_MS,
                    });
                }
            }
        }
        remotes.retain(|remote| {
            origin_id
                .as_deref()
                .is_none_or(|origin| !servers_match(origin, &remote.server))
        });

        let mut requests = JoinSet::new();
        for remote in remotes.clone() {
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
        for remote in &remotes {
            if !seen.contains(&remote.name) {
                refreshed.push((remote.name.clone(), None));
            }
        }

        let any_success = refreshed.iter().any(|(_, result)| result.is_some());
        let sessions = merge_remote_listings(cached, refreshed);
        if any_success {
            let mut servers = Self::read_remote_cache()
                .map(|cache| cache.servers)
                .unwrap_or_default();
            for remote in &remotes {
                servers.insert(remote.name.clone(), remote.server.clone());
            }
            Self::write_cached_sessions(&sessions, servers).await;
        }
        sessions
    }

    async fn resolve_id(&self, session: &str) -> Result<String> {
        if session.starts_with("session:") {
            return Ok(session.to_string());
        }
        let (remote, configured_label) = self.remote_target(session);
        let label = remote_session_label(session).unwrap_or(configured_label);
        let sessions = if let Some(remote) = remote {
            self.json_for_server(&remote.server, remote.timeout_ms, &["ls", "--json"])
                .await?
        } else if let Some(host) = remote_host(session) {
            if let Some(server) = self.server_for_remote_host(host).await {
                let timeout_ms = self.timeout_for_server(&server);
                self.json_for_server(&server, timeout_ms, &["ls", "--json"])
                    .await?
            } else {
                // The picker is already on this host. `REX_SERVER` is often unset,
                // and the label may be a tailnet name rather than a server address.
                self.local_session_list().await?
            }
        } else if self.snapshot_remote_now().await {
            if let Some(id) = self.snapshot_session_match(session)? {
                return Ok(id);
            }
            match self.session_list_for_unlabelled().await {
                Ok(listed) => listed,
                Err(error) => return Err(error),
            }
        } else {
            match self.session_list_for_unlabelled().await {
                Ok(listed) => listed,
                Err(error) => return Err(error),
            }
        };
        let matches: Vec<&Value> = sessions["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| {
                item["label"].as_str() == Some(label) || item["label"].as_str() == Some(session)
            })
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

    async fn session_list_for_unlabelled(&self) -> Result<Value> {
        if let Some(origin) = self.unlabelled_origin().await {
            return self
                .json_on(&origin, Some(ORIGIN_TIMEOUT_MS), &["ls", "--json"])
                .await;
        }
        self.local_session_list().await
    }

    async fn unlabelled_origin(&self) -> Option<ServerTarget> {
        let whoami = self.current_whoami().await.ok()?;
        self.resolve_origin_target(&whoami).await
    }

    async fn server_for_remote_host(&self, host: &str) -> Option<String> {
        if let Some(remote) = self.remotes.iter().find(|remote| remote.name == host) {
            return Some(remote.server.clone());
        }
        if let Some(server) = self.cached_server_for_host(host) {
            return Some(server);
        }
        let whoami = self.current_whoami().await.ok()?;
        let current = Self::current_server_id(&whoami)?;
        let current_name = self.remote_name_for_server(&current, Some(&whoami));
        (current_name == host || servers_match(&current, host)).then_some(current)
    }

    async fn inspect(&self, session: &str) -> Result<Value> {
        if self.snapshot_only_local_row(session).await? {
            return Err(anyhow!("Mac session '{session}' is not on this Rex server"));
        }
        let id = self.resolve_id(session).await?;
        let server = self.server_for_session(session).await;
        let cache_key = match server.as_deref() {
            Some(server) => format!("{server}:{id}"),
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
        let inspect = if let Some(server) = server.as_deref() {
            let timeout_ms = self.timeout_for_server(server);
            self.json_for_server(
                server,
                timeout_ms,
                &["session", "inspect", &id, "--json"],
            )
            .await?
        } else {
            self.json(&["session", "inspect", &id, "--json"]).await?
        };
        self.inspect_cache
            .lock()
            .await
            .insert(cache_key, (std::time::Instant::now(), inspect.clone()));
        Ok(inspect)
    }

    async fn server_for_session(&self, session: &str) -> Option<String> {
        if let Some(remote) = self.remote_target(session).0 {
            return Some(remote.server.clone());
        }
        if let Some((_, host)) = session.rsplit_once(" (remote:") {
            let host = host.trim_end_matches(')');
            return self.server_for_remote_host(host).await;
        }
        let whoami = self.current_whoami().await.ok()?;
        let origin = self.resolve_origin_target(&whoami).await?;
        match origin {
            ServerTarget::Named(server) => Some(server),
            ServerTarget::MachineLocal => self
                .probe_server(&ServerTarget::MachineLocal)
                .await
                .as_ref()
                .and_then(Self::whoami_server),
            ServerTarget::Default => None,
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

    async fn record_switch(&self, whoami: &Value, from: SwitchEnd, to: SwitchEnd) {
        if from.id == to.id
            && from
                .server
                .as_deref()
                .zip(to.server.as_deref())
                .is_none_or(|(from, to)| servers_match(from, to))
        {
            return;
        }
        let _ = SessionSwitch {
            host_id: whoami["host_id"].as_str().unwrap_or_default().to_string(),
            client: std::env::var("REX_CLIENT").ok(),
            from: from.id,
            to: to.id,
            from_server: from.server,
            to_server: to.server,
            from_label: from.label,
            to_label: to.label,
            origin_server: self.preserved_origin(whoami),
        }
        .save();
    }

    async fn current_session_label(&self, whoami: &Value, session_id: &str) -> Option<String> {
        let listed = if Self::is_remote_context(whoami) {
            self.local_session_list().await.ok()?
        } else {
            self.session_list_for_unlabelled().await.ok()?
        };
        let label = session_label_for_id(&listed, session_id)?;
        if Self::is_remote_context(whoami) {
            let server = Self::current_server_id(whoami)?;
            Some(self.labelled_remote_name(&label, &server, Some(whoami)))
        } else {
            Some(label)
        }
    }

    fn preserved_origin(&self, whoami: &Value) -> Option<String> {
        if let Ok(origin) = std::env::var("MUX_REX_ORIGIN_SERVER") {
            let origin = origin.trim().to_string();
            if !origin.is_empty() {
                return Some(origin);
            }
        }
        if let Some(origin) = &self.origin_server {
            return Some(origin.clone());
        }
        if let Some(origin) = SessionSwitch::load().and_then(|last| last.origin_server) {
            if !origin.is_empty() {
                return Some(origin);
            }
        }
        if !Self::is_remote_context(whoami) {
            return Self::current_server_id(whoami);
        }
        None
    }

    async fn select_client(&self, session_id: &str, session_label: Option<&str>) -> Result<()> {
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
        if let Some(from) = current_session {
            let server = Self::current_server_id(&whoami);
            let from_label = self
                .local_session_list()
                .await
                .ok()
                .and_then(|listed| session_label_for_id(&listed, from));
            self.record_switch(
                &whoami,
                SwitchEnd {
                    server: server.clone(),
                    id: from.to_string(),
                    label: from_label,
                },
                SwitchEnd {
                    server,
                    id: session_id.to_string(),
                    label: session_label.map(str::to_string),
                },
            )
            .await;
        }
        Ok(())
    }

    async fn select_on_server(
        &self,
        server: &str,
        session_id: &str,
        session_label: Option<&str>,
        from_whoami: &Value,
        require_unix: bool,
    ) -> Result<()> {
        let timeout_ms = self.timeout_for_server(server);
        let clients = self
            .json_for_server(server, timeout_ms, &["client", "ls", "--all", "--json"])
            .await?;
        let requested = std::env::var("REX_CLIENT").ok();
        let apps: Vec<&Value> = clients["clients"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|client| client["info"]["kind"].as_str() == Some("app"))
            .collect();
        let app = if require_unix {
            requested
                .as_deref()
                .and_then(|id| {
                    apps.iter()
                        .copied()
                        .find(|client| client["client_id"].as_str() == Some(id))
                })
                .or_else(|| {
                    apps.iter()
                        .copied()
                        .find(|client| client["principal"]["transport"].as_str() == Some("unix"))
                })
                .or_else(|| apps.first().copied())
        } else {
            apps.first().copied()
        }
        .ok_or_else(|| {
            anyhow!(
                "No Rex app client is connected to server '{server}'; open Rex on that host first"
            )
        })?;
        let client_id = app["client_id"]
            .as_str()
            .ok_or_else(|| anyhow!("Rex app client has no ID"))?;
        let budget = remote_budget(self.timeout_for_server(server));
        let mut cmd = Command::new(&self.binary);
        cmd.arg("--server")
            .arg(server)
            .arg("--timeout")
            .arg(format!("{budget}ms"))
            .arg("--client")
            .arg(client_id)
            .args([
                "do",
                "session.select",
                "--args",
                &format!(r#"{{"session_id":"{}"}}"#, session_id),
            ]);
        let output = run_rex_command(cmd, budget).await?;
        if !output.status.success() {
            return Err(anyhow!(
                "Rex session selection failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        if let Some(from) = from_whoami["session_id"].as_str() {
            let from_label = self.current_session_label(from_whoami, from).await;
            self.record_switch(
                from_whoami,
                SwitchEnd {
                    server: Self::current_server_id(from_whoami),
                    id: from.to_string(),
                    label: from_label,
                },
                SwitchEnd {
                    server: Some(server.to_string()),
                    id: session_id.to_string(),
                    label: session_label.map(str::to_string),
                },
            )
            .await;
        }
        Ok(())
    }

    async fn select_remote_client(
        &self,
        remote: &RexRemote,
        session_id: &str,
        session_label: Option<&str>,
    ) -> Result<()> {
        let from_whoami = self.current_whoami().await.unwrap_or(Value::Null);
        self.select_on_server(
            &remote.server,
            session_id,
            session_label,
            &from_whoami,
            false,
        )
        .await
        .map_err(|error| {
            anyhow!(
                "Rex remote session selection failed for '{}': {error}",
                remote.name
            )
        })
    }

    async fn create_from_request(&self, project: &TmuxinatorProject) -> Result<Value> {
        let request = project.rex_request().to_string();
        let mut child = Command::new(&self.binary);
        if let Some(ServerTarget::Named(server)) = self.unlabelled_origin().await {
            child.arg("--server").arg(server);
        }
        let mut child = child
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
        let mut created: Value = serde_json::from_slice(&output.stdout)?;
        if let Some(ServerTarget::Named(server)) = self.unlabelled_origin().await {
            created["_mux_server"] = Value::String(server);
        }
        Ok(created)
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
        let current_whoami = self.current_whoami().await;
        let snapshot_remote = current_whoami
            .as_ref()
            .ok()
            .is_some_and(|whoami| self.snapshot_remote(whoami));
        let origin = if snapshot_remote {
            None
        } else if let Ok(whoami) = current_whoami.as_ref() {
            self.resolve_origin_target(whoami).await
        } else {
            None
        };
        let remote_context = snapshot_remote
            || current_whoami
                .as_ref()
                .ok()
                .is_some_and(Self::is_remote_context);

        let origin_sessions = if let Some(target) = origin.as_ref() {
            self.list_sessions_on(target).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let default_listed = self.local_session_list().await;
        let default_sessions = match default_listed.as_ref() {
            Ok(listed) => Self::sessions_from_list(listed, str::to_string),
            Err(_) => Vec::new(),
        };

        if origin_sessions.is_empty() && default_sessions.is_empty() {
            if let Err(error) = default_listed {
                if current_whoami.is_err() {
                    return Err(error);
                }
            }
        }

        let current_id = current_whoami
            .as_ref()
            .ok()
            .and_then(|whoami| whoami["session_id"].as_str().map(str::to_string));
        let current_server = current_whoami
            .as_ref()
            .ok()
            .and_then(Self::current_server_id);

        let mut sessions = if snapshot_remote {
            self.snapshot_sessions()
        } else if remote_context {
            origin_sessions
        } else {
            default_sessions.clone()
        };

        if remote_context {
            if let (Some(server), Ok(whoami)) = (current_server.as_deref(), current_whoami.as_ref())
            {
                for session in &default_sessions {
                    let labelled = TmuxSession {
                        id: session.id.clone(),
                        name: self.labelled_remote_name(&session.name, server, Some(whoami)),
                        last_attached: session.last_attached,
                        windows: session.windows,
                        attached: session.attached,
                        current_path: session.current_path.clone(),
                    };
                    if !sessions
                        .iter()
                        .any(|existing| existing.name == labelled.name)
                    {
                        sessions.push(labelled);
                    }
                }
            }
        }

        let current = current_id.as_ref().and_then(|id| {
            sessions
                .iter()
                .find(|session| {
                    session.id == *id && (!remote_context || session.name.contains(" (remote:"))
                })
                .or_else(|| sessions.iter().find(|session| &session.id == id))
                .map(|session| session.name.clone())
        });
        let (active_sessions, scratch_sessions) = Self::categorize(&sessions, &current);
        let mut previous_lookup = sessions.clone();
        previous_lookup.extend(self.cached_sessions());
        let previous_session = self
            .snapshot
            .snapshot
            .as_ref()
            .filter(|_| snapshot_remote)
            .and_then(|snapshot| snapshot.previous_session.clone())
            .filter(|previous| {
                sessions
                    .iter()
                    .any(|session| session.name == *previous || session.id == *previous)
            })
            .or_else(|| {
                SessionSwitch::load().and_then(|last_switch| {
                    last_switch.previous_session(
                        current_whoami
                            .as_ref()
                            .ok()
                            .and_then(|whoami| whoami["host_id"].as_str()),
                        std::env::var("REX_CLIENT").ok().as_deref(),
                        current_id.as_deref(),
                        current_server.as_deref(),
                        &previous_lookup,
                    )
                })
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
        if self.snapshot_only_local_row(session).await? {
            return Ok(None);
        }
        let inspect = self.inspect(session).await?;
        Ok(path_from_inspect(&inspect))
    }

    fn switch_needs_feedback(&self, session: &str) -> bool {
        if session.contains(" (remote:") {
            return true;
        }
        // A remote picker hands Mac rows back through the pick-result file.
        // The local Mac picker keeps REX_SERVER set, so those switches stay instant.
        self.snapshot.snapshot.is_some()
            && std::env::var_os("REX_SERVER").is_none()
            && self.snapshot_session_match(session).ok().flatten().is_some()
    }

    async fn switch_session(&self, session: &str) -> Result<()> {
        if self.hand_off_local_selection(session).await? {
            return Ok(());
        }
        let id = self.resolve_id(session).await?;
        if let Some(remote) = self.remote_target(session).0.cloned() {
            return self.select_remote_client(&remote, &id, Some(session)).await;
        }
        if session.contains(" (remote:") {
            let whoami = self.current_whoami().await.unwrap_or(Value::Null);
            if let Some(server) = self.server_for_session(session).await {
                let current = Self::current_server_id(&whoami);
                if current
                    .as_deref()
                    .is_some_and(|current| servers_match(current, &server))
                {
                    return self.select_client(&id, Some(session)).await;
                }
                return self
                    .select_on_server(&server, &id, Some(session), &whoami, false)
                    .await;
            }
            // Already on this host: select through the default server.
            return self.select_client(&id, Some(session)).await;
        }
        let whoami = self.current_whoami().await.ok();
        if let Some(whoami) = whoami.as_ref() {
            if let Some(origin) = self.resolve_origin_target(whoami).await {
                let server = match origin {
                    ServerTarget::Named(server) => server,
                    ServerTarget::MachineLocal => self
                        .probe_server(&ServerTarget::MachineLocal)
                        .await
                        .as_ref()
                        .and_then(Self::whoami_server)
                        .ok_or_else(|| anyhow!("Could not identify the local Rex server"))?,
                    ServerTarget::Default => {
                        return self.select_client(&id, Some(session)).await;
                    }
                };
                return self
                    .select_on_server(&server, &id, Some(session), whoami, true)
                    .await;
            }
        }
        self.select_client(&id, Some(session)).await
    }

    async fn new_session(&self, label: &str, path: Option<&str>) -> Result<()> {
        let mut args = vec!["new", label];
        if let Some(path) = path {
            args.extend(["--cwd", path]);
        }
        args.push("--json");
        let result = if let Some(ServerTarget::Named(server)) = self.unlabelled_origin().await {
            self.output_for_server(&server, ORIGIN_TIMEOUT_MS, &args)
                .await
                .map(|_| ())
        } else {
            self.output(&args).await.map(|_| ())
        };
        self.invalidate_list_cache().await;
        result
    }
    async fn kill_session(&self, session: &str) -> Result<()> {
        if self.snapshot_only_local_row(session).await? {
            return Err(anyhow!(
                "Mac session '{session}' cannot be killed from this Rex server"
            ));
        }
        let id = self.resolve_id(session).await?;
        let result = if let Some(server) = self.server_for_session(session).await {
            self.output_for_server(&server, self.timeout_for_server(&server), &["kill", &id])
                .await
                .map(|_| ())
        } else {
            self.output(&["kill", &id]).await.map(|_| ())
        };
        self.invalidate_list_cache().await;
        result
    }
    async fn rename_session(&self, session: &str, label: &str) -> Result<()> {
        if self.snapshot_only_local_row(session).await? {
            return Err(anyhow!(
                "Mac session '{session}' cannot be renamed from this Rex server"
            ));
        }
        let id = self.resolve_id(session).await?;
        // Rex documents `rex session rename [SESSION] LABEL`.
        let new_label = crate::core::session::remote_display_label(label);
        let result = if let Some(server) = self.server_for_session(session).await {
            self.output_for_server(
                &server,
                self.timeout_for_server(&server),
                &["session", "rename", &id, new_label],
            )
            .await
            .map(|_| ())
        } else {
            self.output(&["session", "rename", &id, new_label])
                .await
                .map(|_| ())
        };
        self.invalidate_list_cache().await;
        result
    }
    async fn capture_session(&self, session: &str) -> Result<String> {
        if self.snapshot_only_local_row(session).await? {
            return Ok(String::new());
        }
        let id = self.resolve_id(session).await?;
        if let Some(server) = self.server_for_session(session).await {
            self.output_for_server(
                &server,
                self.timeout_for_server(&server),
                &["capture", "-s", &id, "--format=vt", "--trim"],
            )
            .await
        } else {
            self.output(&["capture", "-s", &id, "--format=vt", "--trim"])
                .await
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
                let focus_args = [
                    "api",
                    "call",
                    "-s",
                    session_id,
                    "session.focus_block",
                    &format!(
                        r#"{{"session_id":"{}","block_id":"{}"}}"#,
                        session_id, block
                    ),
                ];
                if let Some(server) = created["_mux_server"].as_str() {
                    self.output_for_server(server, ORIGIN_TIMEOUT_MS, &focus_args)
                        .await?;
                } else {
                    self.output(&focus_args).await?;
                }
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

fn is_local_server_address(value: &str) -> bool {
    let value = percent_decode(value.trim()).to_ascii_lowercase();
    value.starts_with("unix:") || value.starts_with("npipe:") || value.starts_with("pipe:")
}

fn servers_match(left: &str, right: &str) -> bool {
    normalize_server(left) == normalize_server(right)
}

fn normalize_server(value: &str) -> String {
    let value = percent_decode(value.trim())
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if let Some(path) = value.strip_prefix("unix://") {
        format!("unix://{}", path.trim_start_matches('/'))
    } else if let Some(path) = value.strip_prefix("unix:") {
        format!("unix://{}", path.trim_start_matches('/'))
    } else {
        value
    }
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (from_hex(bytes[index + 1]), from_hex(bytes[index + 2]))
            {
                out.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn from_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn home_endpoint(value: &Value) -> Option<String> {
    // `rex home --json` nests the address under `home`. When `this_machine` is
    // true, that address is this host, not the Mac the picker came from.
    if value["home"]["this_machine"].as_bool() == Some(true) {
        return None;
    }
    value
        .as_str()
        .or_else(|| value["endpoint"].as_str())
        .or_else(|| value["server"].as_str())
        .or_else(|| value["home"].as_str())
        .or_else(|| value["home"]["endpoint"].as_str())
        .or_else(|| value["address"].as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn remote_host(name: &str) -> Option<&str> {
    name.rsplit_once(" (remote:")
        .and_then(|(_, host)| host.strip_suffix(')'))
}

fn remote_session_label(name: &str) -> Option<&str> {
    name.rsplit_once(" (remote:")
        .and_then(|(label, host)| host.strip_suffix(')').map(|_| label))
}

fn session_label_for_id(listed: &Value, session_id: &str) -> Option<String> {
    listed["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["session_id"].as_str() == Some(session_id))
        .and_then(|item| item["label"].as_str().map(str::to_string))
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
        let last_switch = SessionSwitch {
            host_id: "local".into(),
            client: Some("app".into()),
            from: "session:a".into(),
            to: "session:b".into(),
            from_server: None,
            to_server: None,
            from_label: None,
            to_label: None,
            origin_server: None,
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
            last_switch.previous_session(Some("local"), Some("app"), Some(current), None, sessions)
        };

        assert_eq!(previous("session:b", &sessions).as_deref(), Some("renamed"));
        assert_eq!(previous("session:c", &sessions).as_deref(), None);
        assert_eq!(previous("session:b", &[]).as_deref(), None);
        assert_eq!(
            last_switch
                .previous_session(Some("local"), None, Some("session:b"), None, &sessions)
                .as_deref(),
            None
        );
        assert_eq!(previous("session:b", &scratch).as_deref(), None);
    }

    #[test]
    fn previous_session_matches_across_servers_by_destination() {
        let last_switch = SessionSwitch {
            host_id: "local-host".into(),
            client: Some("app".into()),
            from: "session:local".into(),
            to: "session:remote".into(),
            from_server: Some("unix:///tmp/rex.sock".into()),
            to_server: Some("studio".into()),
            from_label: Some("dotfiles".into()),
            to_label: Some("api (remote:studio)".into()),
            origin_server: Some("unix:///tmp/rex.sock".into()),
        };
        let sessions = [TmuxSession {
            id: "session:local".into(),
            name: "dotfiles".into(),
            last_attached: Utc::now(),
            windows: 1,
            attached: false,
            current_path: None,
        }];
        assert_eq!(
            last_switch
                .previous_session(
                    Some("remote-host"),
                    None,
                    Some("session:remote"),
                    Some("studio"),
                    &sessions
                )
                .as_deref(),
            Some("dotfiles")
        );
        assert_eq!(
            last_switch
                .previous_session(
                    Some("remote-host"),
                    None,
                    Some("session:other"),
                    Some("studio"),
                    &sessions
                )
                .as_deref(),
            None
        );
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
    fn local_unix_servers_are_not_remote_contexts() {
        assert!(is_local_server_address("unix:///tmp/rex.sock"));
        assert!(is_local_server_address("unix:/tmp/rex.sock"));
        assert!(is_local_server_address(
            "unix:///Users/example/Library/Application%20Support/rex/server.sock"
        ));
        assert!(servers_match(
            "unix:///Users/example/Library/Application%20Support/rex/server.sock",
            "unix:///Users/example/Library/Application Support/rex/server.sock"
        ));
        assert!(!is_local_server_address("studio"));
        assert!(!is_local_server_address("https://studio.tailnet.ts.net"));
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
        let client = RexClient::new().with_binary(rex.to_string_lossy().to_string());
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
        let client = RexClient::new()
            .with_binary(rex.to_string_lossy().to_string())
            .with_remotes(vec![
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
