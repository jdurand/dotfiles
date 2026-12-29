use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use tmux_session_manager::core::backend::SessionBackend;
use tmux_session_manager::core::rex::RexClient;
use tmux_session_manager::plugins::recent::RecentPlugin;
use tmux_session_manager::plugins::SessionPlugin;
use tmux_session_manager::Config;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct FakeRex {
    dir: tempfile::TempDir,
    binary: PathBuf,
}

impl FakeRex {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("rex");
        fs::write(&binary, FAKE_REX).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.path().join("state.json"), default_state()).unwrap();
        Self { dir, binary }
    }

    fn state_path(&self) -> PathBuf {
        self.dir.path().join("state.json")
    }

    fn cache_dir(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn log_path(&self) -> PathBuf {
        self.dir.path().join("rex.log")
    }
}

fn default_state() -> &'static str {
    r#"{
      "local": {
        "host_id": "local-host",
        "endpoint": "unix:///tmp/local-rex.sock",
        "session_id": "session:local-a",
        "sessions": [
          {"session_id": "session:local-a", "label": "dotfiles"},
          {"session_id": "session:local-b", "label": "notes"}
        ],
        "clients": [
          {"client_id": "client:local-app", "info": {"kind": "app"}, "principal": {"transport": "unix"}}
        ]
      },
      "studio": {
        "host_id": "studio-host",
        "endpoint": "studio",
        "session_id": "session:remote-a",
        "sessions": [
          {"session_id": "session:remote-a", "label": "api"},
          {"session_id": "session:remote-b", "label": "web"}
        ],
        "clients": [
          {"client_id": "client:studio-app", "info": {"kind": "app"}, "principal": {"transport": "tailscale"}}
        ]
      },
      "unreachable": ["office"]
    }"#
}

const FAKE_REX: &str = r#"#!/usr/bin/env python3
import json, os, sys

state_path = os.environ["FAKE_REX_STATE"]
log_path = os.environ.get("FAKE_REX_LOG")
args = sys.argv[1:]
if log_path:
    with open(log_path, "a", encoding="utf-8") as log:
        server_flag = None
        for i, arg in enumerate(args):
            if arg in ("--server", "-S") and i + 1 < len(args):
                server_flag = args[i + 1]
                break
        log.write(json.dumps({"server_flag": server_flag, "env": os.environ.get("REX_SERVER"), "args": args}) + "\n")

server = None
client = None
filtered = []
i = 0
while i < len(args):
    arg = args[i]
    if arg in ("--server", "-S") and i + 1 < len(args):
        server = args[i + 1]
        i += 2
        continue
    if arg == "--timeout" and i + 1 < len(args):
        i += 2
        continue
    if arg in ("--client", "-C") and i + 1 < len(args):
        client = args[i + 1]
        i += 2
        continue
    filtered.append(arg)
    i += 1

if server is None:
    server = os.environ.get("REX_SERVER") or "local"
if server in ("unix:///tmp/local-rex.sock", "unix:/tmp/local-rex.sock"):
    server = "local"

with open(state_path, encoding="utf-8") as fh:
    state = json.load(fh)

if server in state.get("unreachable", []):
    sys.stderr.write(f"server {server} unreachable\n")
    sys.exit(4)

host = state.get(server) or state.get("hosts", {}).get(server)
if host is None:
    sys.stderr.write(f"unknown server {server}\n")
    sys.exit(4)

def dump(value):
    json.dump(value, sys.stdout)
    sys.stdout.write("\n")

cmd = filtered[0] if filtered else ""
if cmd == "whoami":
    dump({
        "host_id": host["host_id"],
        "endpoint": host["endpoint"],
        "session_id": host["session_id"],
        "principal": {"transport": "unix" if server == "local" else "tailscale"},
    })
elif cmd == "ls":
    dump({"sessions": host["sessions"]})
elif cmd == "home":
    dump({"endpoint": os.environ.get("FAKE_REX_HOME", "local")})
elif cmd == "client":
    dump({"clients": host["clients"]})
elif cmd == "do" or (len(filtered) >= 2 and filtered[1] == "do"):
    # session.select records the destination as the current session.
    payload = None
    if "--args" in filtered:
        payload = json.loads(filtered[filtered.index("--args") + 1])
    if payload and payload.get("session_id"):
        host["session_id"] = payload["session_id"]
        state[server] = host
        with open(state_path, "w", encoding="utf-8") as fh:
            json.dump(state, fh)
    dump({"ok": True, "client_id": client})
else:
    sys.stderr.write("unsupported fake rex command: " + " ".join(filtered) + "\n")
    sys.exit(2)
"#;

struct EnvGuard {
    keys: Vec<(&'static str, Option<String>)>,
}

impl EnvGuard {
    fn set(pairs: &[(&'static str, String)]) -> Self {
        let mut keys = Vec::new();
        for (key, value) in pairs {
            keys.push((*key, std::env::var(key).ok()));
            std::env::set_var(key, value);
        }
        Self { keys }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, previous) in self.keys.drain(..) {
            match previous {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn client(fake: &FakeRex) -> RexClient {
    RexClient::new()
        .with_binary(fake.binary.to_string_lossy().to_string())
        .with_remotes(vec![tmux_session_manager::config::RexRemote {
            name: "studio".into(),
            server: "studio".into(),
            timeout_ms: 750,
        }])
}

fn names(sessions: &[tmux_session_manager::TmuxSession]) -> Vec<String> {
    sessions
        .iter()
        .map(|session| session.name.clone())
        .collect()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn local_to_local_switch_still_preselects_the_previous_session() {
    let _lock = ENV_LOCK.lock().unwrap();
    let fake = FakeRex::new();
    let _env = EnvGuard::set(&[
        ("FAKE_REX_STATE", fake.state_path().display().to_string()),
        ("FAKE_REX_LOG", fake.log_path().display().to_string()),
        ("XDG_CACHE_HOME", fake.cache_dir().display().to_string()),
        ("REX_BLOCK", "block:local".into()),
        ("REX_SERVER", "unix:///tmp/local-rex.sock".into()),
        ("REX_CLIENT", "client:local-app".into()),
    ]);
    std::env::remove_var("MUX_REX_ORIGIN_SERVER");

    let rex = client(&fake);
    let before = rex.get_session_context().await.unwrap();
    assert!(names(&before.all_tmux_sessions).contains(&"dotfiles".into()));
    assert!(names(&before.all_tmux_sessions).contains(&"notes".into()));
    assert_eq!(before.current_session.as_deref(), Some("dotfiles"));

    rex.switch_session("notes").await.unwrap();
    let after = rex.get_session_context().await.unwrap();
    assert_eq!(after.current_session.as_deref(), Some("notes"));
    assert_eq!(after.previous_session.as_deref(), Some("dotfiles"));

    let plugin = RecentPlugin::new(std::sync::Arc::new(client(&fake)));
    let rows = plugin.discover(&after).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "dotfiles");
    assert_eq!(rows[0].priority, 0);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn remote_reopen_lists_local_sessions_and_preselects_the_previous_one() {
    let _lock = ENV_LOCK.lock().unwrap();
    let fake = FakeRex::new();
    let _env = EnvGuard::set(&[
        ("FAKE_REX_STATE", fake.state_path().display().to_string()),
        ("FAKE_REX_LOG", fake.log_path().display().to_string()),
        ("XDG_CACHE_HOME", fake.cache_dir().display().to_string()),
        ("REX_BLOCK", "block:local".into()),
        ("REX_SERVER", "unix:///tmp/local-rex.sock".into()),
        ("REX_CLIENT", "client:local-app".into()),
    ]);
    std::env::remove_var("MUX_REX_ORIGIN_SERVER");

    let rex = client(&fake);
    rex.switch_session("api (remote:studio)").await.unwrap();

    std::env::set_var("REX_SERVER", "studio");
    std::env::set_var("REX_BLOCK", "block:remote");
    let remote = client(&fake);
    let context = remote.get_session_context().await.unwrap();
    let listed = names(&context.all_tmux_sessions);
    assert!(
        listed.iter().any(|name| name == "dotfiles"),
        "local session missing after remote reopen: {listed:?}"
    );
    assert!(
        listed.iter().any(|name| name == "notes"),
        "local sessions missing after remote reopen: {listed:?}"
    );
    assert_eq!(context.previous_session.as_deref(), Some("dotfiles"));
    assert_eq!(
        context.current_session.as_deref(),
        Some("api (remote:studio)")
    );

    let remotes = remote.get_remote_sessions().await.unwrap();
    let remote_names = names(&remotes);
    assert!(remote_names
        .iter()
        .any(|name| name == "api (remote:studio)"));
    assert!(remote_names
        .iter()
        .any(|name| name == "web (remote:studio)"));

    fs::write(fake.log_path(), "").unwrap();
    remote.switch_session("dotfiles").await.unwrap();
    let log = fs::read_to_string(fake.log_path()).unwrap();
    let selected_origin = log.lines().any(|line| {
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else {
            return false;
        };
        let args = entry["args"].as_array().cloned().unwrap_or_default();
        let is_select = args
            .iter()
            .any(|arg| arg.as_str() == Some("session.select"));
        let server = entry["server_flag"].as_str().unwrap_or("");
        is_select && (server == "local" || server == "unix:///tmp/local-rex.sock")
    });
    assert!(
        selected_origin,
        "switching back to a local session must target the origin server: {log}"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn unreachable_server_still_lists_the_other_servers_sessions() {
    let _lock = ENV_LOCK.lock().unwrap();
    let fake = FakeRex::new();
    let _env = EnvGuard::set(&[
        ("FAKE_REX_STATE", fake.state_path().display().to_string()),
        ("XDG_CACHE_HOME", fake.cache_dir().display().to_string()),
        ("REX_BLOCK", "block:local".into()),
        ("REX_SERVER", "studio".into()),
        ("MUX_REX_ORIGIN_SERVER", "office".into()),
        ("FAKE_REX_HOME", "office".into()),
    ]);
    // Origin is unreachable; the current remote must still list.
    let mut state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fake.state_path()).unwrap()).unwrap();
    state["unreachable"] = serde_json::json!(["office", "local"]);
    fs::write(fake.state_path(), serde_json::to_string(&state).unwrap()).unwrap();

    let rex = RexClient::new()
        .with_binary(fake.binary.to_string_lossy().to_string())
        .with_origin_server(Some("office".into()))
        .with_remotes(vec![
            tmux_session_manager::config::RexRemote {
                name: "studio".into(),
                server: "studio".into(),
                timeout_ms: 750,
            },
            tmux_session_manager::config::RexRemote {
                name: "office".into(),
                server: "office".into(),
                timeout_ms: 200,
            },
        ]);

    let context = rex.get_session_context().await.unwrap();
    let listed = names(&context.all_tmux_sessions);
    assert!(
        listed.iter().any(|name| name == "api (remote:studio)"),
        "reachable remote sessions should still appear labelled: {listed:?}"
    );
    assert!(
        !listed.iter().any(|name| name == "api"),
        "unreachable origin must not turn remote sessions into local rows: {listed:?}"
    );

    let remotes = rex.get_remote_sessions().await.unwrap();
    assert!(
        remotes
            .iter()
            .any(|session| session.name.contains("(remote:studio)")),
        "studio rows should survive an unreachable origin/office: {:?}",
        names(&remotes)
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn remote_to_local_reopen_preselects_the_previous_remote_session() {
    let _lock = ENV_LOCK.lock().unwrap();
    let fake = FakeRex::new();
    let _env = EnvGuard::set(&[
        ("FAKE_REX_STATE", fake.state_path().display().to_string()),
        ("XDG_CACHE_HOME", fake.cache_dir().display().to_string()),
        ("REX_BLOCK", "block:local".into()),
        ("REX_SERVER", "unix:///tmp/local-rex.sock".into()),
        ("REX_CLIENT", "client:local-app".into()),
    ]);
    std::env::remove_var("MUX_REX_ORIGIN_SERVER");

    let rex = client(&fake);
    rex.switch_session("api (remote:studio)").await.unwrap();
    std::env::set_var("REX_SERVER", "studio");
    let remote = client(&fake);
    remote.switch_session("dotfiles").await.unwrap();

    std::env::set_var("REX_SERVER", "unix:///tmp/local-rex.sock");
    let local = client(&fake);
    let context = local.get_session_context().await.unwrap();
    assert_eq!(context.current_session.as_deref(), Some("dotfiles"));
    assert_eq!(
        context.previous_session.as_deref(),
        Some("api (remote:studio)")
    );
}

#[test]
fn config_accepts_an_optional_origin_server() {
    let config: Config = serde_json::from_str(
        r#"{
          "preview_enabled": true,
          "plugin_dir": null,
          "tmux_socket": null,
          "default_backend": "rex",
          "rex_origin_server": "local",
          "ui_settings": {
            "popup_width": "60%",
            "popup_height": "40%",
            "preview_position": "right:50%:wrap",
            "show_plugin_names": false
          }
        }"#,
    )
    .unwrap();
    assert_eq!(config.rex_origin_server.as_deref(), Some("local"));
}
