use anyhow::{anyhow, Result};
use serde_json::Value;

pub const SNAPSHOT_ENV: &str = "MUX_REX_SNAPSHOT";
pub const PICK_RESULT_ENV: &str = "MUX_REX_PICK_RESULT";
pub const SNAPSHOT_LIMIT: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct LocalSnapshot {
    pub host_id: String,
    pub previous_session: Option<String>,
    pub sessions: Vec<SnapshotSession>,
}

#[derive(Clone, Debug)]
pub struct SnapshotSession {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct SnapshotLoad {
    pub snapshot: Option<LocalSnapshot>,
    pub error: Option<String>,
}

pub fn load_snapshot(cli_value: Option<&str>) -> SnapshotLoad {
    let raw = cli_value
        .map(str::to_string)
        .or_else(|| std::env::var(SNAPSHOT_ENV).ok())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let Some(raw) = raw else {
        return SnapshotLoad::default();
    };
    match parse_snapshot(&raw) {
        Ok(snapshot) => SnapshotLoad {
            snapshot: Some(snapshot),
            error: None,
        },
        Err(error) => SnapshotLoad {
            snapshot: None,
            error: Some(error.to_string()),
        },
    }
}

pub fn parse_snapshot(raw: &str) -> Result<LocalSnapshot> {
    if raw.len() > SNAPSHOT_LIMIT {
        return Err(anyhow!(
            "Rex snapshot is larger than {SNAPSHOT_LIMIT} bytes"
        ));
    }
    let value: Value =
        serde_json::from_str(raw).map_err(|error| anyhow!("invalid Rex snapshot: {error}"))?;
    let host_id = value["host_id"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| anyhow!("Rex snapshot is missing host_id"))?
        .to_string();
    let previous_session = value["previous_session"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let sessions = value["sessions"]
        .as_array()
        .ok_or_else(|| anyhow!("Rex snapshot is missing sessions"))?
        .iter()
        .filter_map(|session| {
            let id = session["session_id"].as_str()?.trim();
            let label = session["label"].as_str().unwrap_or(id).trim();
            if id.is_empty() || label.is_empty() {
                return None;
            }
            Some(SnapshotSession {
                id: id.to_string(),
                label: label.to_string(),
            })
        })
        .collect();
    Ok(LocalSnapshot {
        host_id,
        previous_session,
        sessions,
    })
}

pub fn snapshot_is_remote(snapshot: &LocalSnapshot, live_host_id: Option<&str>) -> bool {
    live_host_id.is_some_and(|host| host != snapshot.host_id)
}
