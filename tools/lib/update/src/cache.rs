use crate::error::Result;
use crate::swap::write_atomic;
use crate::version::Version;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CHECK_FILE: &str = "update-check.json";
/// How long a successful check is reused before asking GitHub again.
pub const CHECK_TTL_SECS: i64 = 6 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckCache {
    pub checked_at: i64,
    pub current: String,
    pub latest: String,
    pub tag: String,
    pub notes: String,
    pub update_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CachedView {
    Update(UpdateInfo),
    Current,
    Stale,
}

pub fn check_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join(CHECK_FILE)
}

/// `$XDG_CACHE_HOME/{app}` or `~/.cache/{app}` on Linux;
/// `~/Library/Caches/{app}` on macOS. `{override_var}` replaces the directory.
pub fn cache_dir(
    app: &str,
    override_var: &str,
    env: &dyn Fn(&str) -> Option<String>,
    macos: bool,
) -> Option<PathBuf> {
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(dir) = set(override_var) {
        return Some(PathBuf::from(dir));
    }
    let home = set("HOME").map(PathBuf::from);
    if macos {
        return home.map(|h| h.join("Library/Caches").join(app));
    }
    if let Some(xdg) = set("XDG_CACHE_HOME") {
        return Some(PathBuf::from(xdg).join(app));
    }
    home.map(|h| h.join(".cache").join(app))
}

pub fn load_check(path: &Path) -> Option<CheckCache> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_check(path: &Path, cache: &CheckCache) -> Result<()> {
    let bytes =
        serde_json::to_vec_pretty(cache).map_err(|e| crate::error::Error::Io(e.to_string()))?;
    write_atomic(path, &bytes)
}

pub fn fresh(cache: &CheckCache, now: i64, current: &str) -> bool {
    cache.current == current && now >= cache.checked_at && now - cache.checked_at < CHECK_TTL_SECS
}

fn version_is_newer(latest: &str, current: &str) -> bool {
    match (Version::parse(latest), Version::parse(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

pub fn read_cache(path: &Path, now: i64, current: &str) -> CachedView {
    let Some(cache) = load_check(path) else {
        return CachedView::Stale;
    };
    if !fresh(&cache, now, current) {
        return CachedView::Stale;
    }
    if cache.update_available && version_is_newer(&cache.latest, current) {
        CachedView::Update(UpdateInfo {
            version: cache.latest,
            tag: cache.tag,
            notes: cache.notes,
        })
    } else {
        CachedView::Current
    }
}

pub fn env_disables_update_check(value: Option<&str>) -> bool {
    matches!(
        value
            .map(str::trim)
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("1" | "true" | "yes" | "y" | "on")
    )
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn cache_round_trip_and_ttl() {
        let dir = tempdir().unwrap();
        let path = check_path(dir.path());
        let cache = CheckCache {
            checked_at: 1_000,
            current: "0.1.0".into(),
            latest: "0.2.0".into(),
            tag: "mux-v0.2.0".into(),
            notes: "notes".into(),
            update_available: true,
        };
        save_check(&path, &cache).unwrap();
        match read_cache(&path, 1_000, "0.1.0") {
            CachedView::Update(info) => assert_eq!(info.version, "0.2.0"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            read_cache(&path, 1_000 + CHECK_TTL_SECS, "0.1.0"),
            CachedView::Stale
        );
        assert_eq!(read_cache(&path, 1_100, "0.0.9"), CachedView::Stale);
    }

    #[test]
    fn opt_out_values() {
        assert!(env_disables_update_check(Some("1")));
        assert!(env_disables_update_check(Some(" YES ")));
        assert!(!env_disables_update_check(Some("0")));
        assert!(!env_disables_update_check(None));
    }
}
