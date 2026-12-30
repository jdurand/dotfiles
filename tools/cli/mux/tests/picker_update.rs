use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use tmux_session_manager::picker::footer::fit_footer;
use tmux_session_manager::picker::icons::Icons;
use tmux_session_manager::picker::preview::PreviewView;
use tmux_session_manager::picker::render::{draw, DrawCtx};
use tmux_session_manager::picker::theme::Theme;
use tmux_session_manager::{update, PickerState};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn env_lock() -> MutexGuard<'static, ()> {
    ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn pack(name: &str, body: &[u8]) -> Vec<u8> {
    let mut tar_buf = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_buf);
        let mut header = tar::Header::new_gnu();
        header.set_path(name).unwrap();
        header.set_size(body.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append(&header, body).unwrap();
        builder.finish().unwrap();
    }
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&tar_buf).unwrap();
    encoder.finish().unwrap()
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn host_triple() -> &'static str {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else {
        "x86_64-apple-darwin"
    }
}

fn start_fake(version: &str, binary: &[u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let triple = host_triple();
    let archive_name = format!("mux-v{version}-{triple}.tar.gz");
    let archive = pack("mux-session-manager", binary);
    let sums = format!("{}  {archive_name}\n", sha256_hex(&archive));
    let mut files = HashMap::new();
    files.insert(format!("/download/{archive_name}"), archive);
    files.insert("/download/SHA256SUMS".into(), sums.into_bytes());
    let json = format!(
        r#"[{{"tag_name":"mux-v{version}","draft":false,"prerelease":false,"body":"notes","assets":[{{"name":"{archive_name}","browser_download_url":"{base}/download/{archive_name}"}},{{"name":"SHA256SUMS","browser_download_url":"{base}/download/SHA256SUMS"}}]}}]"#
    );
    let files = Arc::new(Mutex::new(files));
    let json = Arc::new(json);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            let (status, body) = if path.starts_with("/repos/") {
                (200, json.as_bytes().to_vec())
            } else if let Some(bytes) = files.lock().unwrap().get(path).cloned() {
                (200, bytes)
            } else {
                (404, b"missing".to_vec())
            };
            let header = format!(
                "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    base
}

fn start_failing() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let body = b"nope";
            let header = format!(
                "HTTP/1.1 500 ERR\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body);
        }
    });
    format!("http://{addr}")
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn write_cache(dir: &Path, latest: &str, available: bool, checked_at: i64) {
    let body = serde_json::json!({
        "checked_at": checked_at,
        "current": env!("CARGO_PKG_VERSION"),
        "latest": latest,
        "tag": format!("mux-v{latest}"),
        "notes": "",
        "update_available": available,
    });
    std::fs::write(dir.join("update-check.json"), body.to_string()).unwrap();
}

struct EnvGuard {
    _lock: MutexGuard<'static, ()>,
}

impl EnvGuard {
    fn new(cache: &Path, api: Option<&str>, disable: bool) -> Self {
        let lock = env_lock();
        std::env::set_var("MUX_CACHE_DIR", cache);
        match api {
            Some(api) => std::env::set_var("MUX_GITHUB_API", api),
            None => std::env::remove_var("MUX_GITHUB_API"),
        }
        if disable {
            std::env::set_var("MUX_NO_UPDATE_CHECK", "1");
        } else {
            std::env::remove_var("MUX_NO_UPDATE_CHECK");
        }
        Self { _lock: lock }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        std::env::remove_var("MUX_CACHE_DIR");
        std::env::remove_var("MUX_GITHUB_API");
        std::env::remove_var("MUX_NO_UPDATE_CHECK");
    }
}

fn empty_preview() -> PreviewView {
    PreviewView {
        name: String::new(),
        plugin: String::new(),
        badge: String::new(),
        path: None,
        git: None,
        windows: Vec::new(),
        snapshot: Vec::new(),
    }
}

fn render(state: &PickerState, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    let theme = Theme::load();
    let preview = empty_preview();
    let ctx = DrawCtx {
        theme: &theme,
        icons: Icons { enabled: false },
        backend: "mock",
    };
    terminal
        .draw(|frame| draw(frame, state, &preview, &ctx))
        .unwrap();
    terminal.backend().to_string()
}

fn apply_ctrl_u(state: &mut PickerState) {
    if state.update.busy() || state.update.installed {
        return;
    }
    if state.update.wants_install() {
        let _ = state.update.begin_install();
        let result = {
            let dir = tempfile::tempdir().unwrap();
            let dest = dir.path().join("mux-session-manager");
            std::fs::write(&dest, b"old").unwrap();
            update::install_latest_to(&dest).map_err(|e| e.to_string())
        };
        state.update.finish_install(result);
        return;
    }
    assert!(state.update.begin_check(true));
    let result = update::check_latest().map_err(|e| e.to_string());
    state.update.finish_check(result, true);
}

#[test]
fn cached_update_surfaces_prompt_in_state_and_render() {
    let cache = tempfile::tempdir().unwrap();
    write_cache(cache.path(), "9.9.9", true, now_secs());
    let _env = EnvGuard::new(cache.path(), None, false);

    let mut state = PickerState::new(false);
    state.update.load_cached();
    assert_eq!(state.update.available.as_deref(), Some("9.9.9"));
    assert_eq!(
        state.update.banner_for_width(usize::MAX).as_deref(),
        Some("Update v9.9.9 available — press ^u to update")
    );
    assert!(!state.update.needs_background_check());

    let screen = render(&state, 100, 24);
    assert!(
        screen.contains("Update v9.9.9 available"),
        "missing update banner:\n{screen}"
    );
    assert!(
        screen.contains("^u"),
        "banner should name the shortcut:\n{screen}"
    );
    assert!(screen.contains('?'), "help chip missing:\n{screen}");

    let narrow = render(&state, 48, 16);
    assert!(
        narrow.contains("^u"),
        "narrow popup should still show ^u:\n{narrow}"
    );
}

#[test]
fn stale_cache_requests_a_background_check() {
    let cache = tempfile::tempdir().unwrap();
    write_cache(cache.path(), "9.9.9", true, 1);
    let _env = EnvGuard::new(cache.path(), None, false);

    let mut state = PickerState::new(false);
    state.update.load_cached();
    assert!(state.update.available.is_none());
    assert!(state.update.needs_background_check());
}

#[test]
fn disabled_auto_check_skips_cache_and_background() {
    let cache = tempfile::tempdir().unwrap();
    write_cache(cache.path(), "9.9.9", true, now_secs());
    let _env = EnvGuard::new(cache.path(), None, true);

    let mut state = PickerState::new(false);
    state.update.load_cached();
    assert!(state.update.available.is_none());
    assert!(!state.update.needs_background_check());
}

#[test]
fn ctrl_u_manual_check_up_to_date() {
    let api = start_fake(env!("CARGO_PKG_VERSION"), b"#!/bin/sh\nexit 0\n");
    let cache = tempfile::tempdir().unwrap();
    let _env = EnvGuard::new(cache.path(), Some(&api), false);

    let mut state = PickerState::new(false);
    apply_ctrl_u(&mut state);
    assert!(state.update.available.is_none());
    let status = state.update.status_text("-").unwrap();
    assert!(status.contains("Up to date"), "{status}");
    assert!(status.contains(env!("CARGO_PKG_VERSION")), "{status}");

    let screen = render(&state, 100, 24);
    assert!(screen.contains("Up to date"), "{screen}");
    assert!(screen.contains('?'), "{screen}");

    state.update.on_input();
    assert!(state.update.status_text("-").is_none());
}

#[test]
fn ctrl_u_manual_check_finds_update_then_installs() {
    let api = start_fake("9.9.9", b"#!/bin/sh\nexit 0\n");
    let cache = tempfile::tempdir().unwrap();
    let _env = EnvGuard::new(cache.path(), Some(&api), false);

    let mut state = PickerState::new(false);
    apply_ctrl_u(&mut state);
    assert_eq!(state.update.available.as_deref(), Some("9.9.9"));
    assert!(state
        .update
        .banner_for_width(usize::MAX)
        .unwrap()
        .contains("press ^u to update"));

    apply_ctrl_u(&mut state);
    assert!(state.update.installed);
    assert!(state.update.available.is_none());
    let status = state.update.status_text("-").unwrap();
    assert!(status.contains("Updated to v9.9.9"), "{status}");
    assert!(status.contains("reopen mux"), "{status}");

    let screen = render(&state, 110, 24);
    assert!(screen.contains("Updated to v9.9.9"), "{screen}");
    assert!(!screen.contains("press ^u to update"), "{screen}");

    apply_ctrl_u(&mut state);
    assert!(state.update.installed);
    assert!(state.update.available.is_none());
}

#[test]
fn background_check_against_fake_server_sets_prompt() {
    let api = start_fake("9.9.9", b"#!/bin/sh\nexit 0\n");
    let cache = tempfile::tempdir().unwrap();
    let _env = EnvGuard::new(cache.path(), Some(&api), false);

    let mut state = PickerState::new(false);
    assert!(state.update.needs_background_check());
    assert!(state.update.begin_check(false));
    let result = update::check_latest().map_err(|e| e.to_string());
    state.update.finish_check(result, false);
    assert_eq!(state.update.available.as_deref(), Some("9.9.9"));
    assert!(state.update.status_text("-").is_none());
    match update::cached_update() {
        update::CachedUpdate::Available { version } => assert_eq!(version, "9.9.9"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn check_and_install_failures_keep_picker_usable() {
    let api = start_failing();
    let cache = tempfile::tempdir().unwrap();
    let _env = EnvGuard::new(cache.path(), Some(&api), false);

    let mut state = PickerState::new(false);
    apply_ctrl_u(&mut state);
    let status = state.update.status_text("-").unwrap();
    assert!(status.contains("update check failed"), "{status}");
    assert!(!state.update.busy());
    state.query.push('a');
    state.update.on_input();
    assert!(state.update.status_text("-").is_none());

    state.update.available = Some("9.9.9".into());
    apply_ctrl_u(&mut state);
    let status = state.update.status_text("-").unwrap();
    assert!(status.contains("update failed"), "{status}");
    assert!(!state.update.busy());
    assert_eq!(state.update.available.as_deref(), Some("9.9.9"));
    assert!(!state.update.installed);

    let screen = render(&state, 80, 24);
    assert!(screen.contains('?'), "{screen}");
}

#[test]
fn footer_stays_single_row_and_keeps_help() {
    for icons in [Icons { enabled: true }, Icons { enabled: false }] {
        for width in [12, 20, 36, 50, 60, 80, 140] {
            let chips = fit_footer(width, icons);
            assert!(
                chips.iter().any(|chip| chip.key == "?"),
                "help chip missing at width {width}"
            );
            assert_eq!(chips.last().map(|chip| chip.key), Some("?"));
            assert!(
                chips.iter().any(|chip| chip.required),
                "required help chip missing at width {width}"
            );
        }
    }

    let cache = tempfile::tempdir().unwrap();
    write_cache(cache.path(), "9.9.9", true, now_secs());
    let _env = EnvGuard::new(cache.path(), None, false);
    let mut state = PickerState::new(false);
    state.update.load_cached();
    for width in [40, 60, 80, 120] {
        let screen = render(&state, width, 16);
        assert!(
            screen.contains("? help") || screen.contains("? "),
            "width {width}: {screen}"
        );
        let footer_rows = screen
            .lines()
            .filter(|line| line.contains("? help") || line.contains(" ? "))
            .count();
        assert_eq!(footer_rows, 1, "footer should stay a single row:\n{screen}");
    }
}

#[test]
fn ctrl_u_promotes_an_in_flight_background_check() {
    let mut state = PickerState::new(false);
    assert!(state.update.begin_check(false));
    assert!(state.update.status_text("-").is_none());
    assert!(state.update.promote_check_to_manual());
    let status = state.update.status_text("-").unwrap();
    assert!(status.contains("Checking for updates"), "{status}");
    state.update.finish_check(Err("offline".into()), false);
    let status = state.update.status_text("-").unwrap();
    assert!(status.contains("update check failed"), "{status}");
}

#[test]
fn failed_check_does_not_retry_on_the_next_tick() {
    let cache = tempfile::tempdir().unwrap();
    let missing = cache.path().join("missing-cache");
    let _env = EnvGuard::new(&missing, None, false);

    let mut state = PickerState::new(false);
    state.update.load_cached();
    assert!(state.update.needs_background_check());
    assert!(state.update.begin_check(false));
    state
        .update
        .finish_check(Err("cache unwritable".into()), false);
    assert!(!state.update.needs_background_check());
}
