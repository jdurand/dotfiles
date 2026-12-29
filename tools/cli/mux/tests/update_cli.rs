use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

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

fn start_fake(version: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let triple = host_triple();
    let archive_name = format!("mux-v{version}-{triple}.tar.gz");
    let archive = pack("mux-session-manager", b"fake-release-bin");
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

fn bin(name: &str) -> Command {
    let path = match name {
        "mux" => env!("CARGO_BIN_EXE_mux"),
        "tmux-session-manager" => env!("CARGO_BIN_EXE_tmux-session-manager"),
        _ => env!("CARGO_BIN_EXE_mux-session-manager"),
    };
    Command::new(path)
}

#[test]
fn leading_options_do_not_dispatch_update() {
    let help = bin("mux").args(["--help", "update"]).output().unwrap();
    let help_out = String::from_utf8_lossy(&help.stdout);
    assert!(
        help.status.success(),
        "{}",
        String::from_utf8_lossy(&help.stderr)
    );
    assert!(help_out.contains("Usage:"), "{help_out}");
    assert!(
        !help_out.contains("Download and install a mux release"),
        "{help_out}"
    );

    let version = bin("mux").args(["--version", "update"]).output().unwrap();
    let version_out = String::from_utf8_lossy(&version.stdout);
    assert!(
        version.status.success(),
        "{}",
        String::from_utf8_lossy(&version.stderr)
    );
    assert!(
        version_out.contains(env!("CARGO_PKG_VERSION")),
        "{version_out}"
    );

    let backend = bin("mux").args(["--backend", "update"]).output().unwrap();
    let backend_err = String::from_utf8_lossy(&backend.stderr);
    assert!(!backend.status.success());
    assert!(
        backend_err.contains("update") || backend_err.contains("backend"),
        "{backend_err}"
    );
    assert!(
        !backend_err.contains("Nothing was installed"),
        "{backend_err}"
    );
}

#[test]
fn update_help_prints_to_stdout_and_succeeds() {
    let out = bin("mux").args(["update", "--help"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stdout.contains("usage:"), "{stdout}");
    assert!(stderr.is_empty(), "{stderr}");
}

#[test]
fn version_flag_uses_cargo_version() {
    let out = bin("mux-session-manager")
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
}

#[test]
fn update_check_against_fake_release_server() {
    let api = start_fake("9.9.9");
    let cache = tempfile::tempdir().unwrap();
    for name in ["mux", "mux-session-manager", "tmux-session-manager"] {
        let out = bin(name)
            .args(["update", "--check"])
            .env("MUX_GITHUB_API", &api)
            .env("MUX_CACHE_DIR", cache.path())
            .env("MUX_NO_UPDATE_CHECK", "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: {stderr}");
        assert!(stdout.contains("update available"), "{name}: {stdout}");
        assert!(stdout.contains("9.9.9"), "{name}: {stdout}");
    }
}
