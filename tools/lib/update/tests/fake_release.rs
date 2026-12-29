use cli_update::{
    check_message, choose, host_triple, install_release, latest_release, sha256_hex, Choice,
    ReleaseClient, Tool, Version,
};
use flate2::write::GzEncoder;
use flate2::Compression;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use tempfile::tempdir;

const TOOL: Tool = Tool {
    name: "mux",
    tag_prefix: "mux-v",
    binary: "mux-session-manager",
    owner: "jdurand",
    repo: "dotfiles",
    user_agent: "mux-session-manager/test",
    example_version: "0.1.0",
};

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
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&tar_buf).unwrap();
    encoder.finish().unwrap()
}

struct FakeGithub {
    base: String,
}

fn runnable_binary() -> &'static [u8] {
    b"#!/bin/sh\necho mux-session-manager 0.2.0\n"
}

fn fixture(version: &str, binary: &[u8], tamper: bool) -> FakeGithub {
    start_with_payload(version, binary, tamper)
}

fn start_with_payload(version: &str, binary: &[u8], tamper: bool) -> FakeGithub {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let triple = host_triple().unwrap();
    let archive_name = format!("mux-v{version}-{triple}.tar.gz");
    let archive = pack("mux-session-manager", binary);
    let digest = if tamper {
        "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc".to_string()
    } else {
        sha256_hex(&archive)
    };
    let sums = format!("{digest}  {archive_name}\n");
    let mut files = HashMap::new();
    files.insert(format!("/download/{archive_name}"), archive);
    files.insert("/download/SHA256SUMS".into(), sums.into_bytes());
    let json = format!(
        r#"[
          {{
            "tag_name": "other-v9.9.9",
            "draft": false,
            "prerelease": false,
            "body": "ignore",
            "assets": []
          }},
          {{
            "tag_name": "mux-v{version}",
            "draft": false,
            "prerelease": false,
            "body": "notes for {version}",
            "assets": [
              {{"name": "{archive_name}", "browser_download_url": "{base}/download/{archive_name}"}},
              {{"name": "SHA256SUMS", "browser_download_url": "{base}/download/SHA256SUMS"}}
            ]
          }}
        ]"#
    );
    serve(listener, files, json);
    FakeGithub { base }
}

fn serve(listener: TcpListener, files: HashMap<String, Vec<u8>>, releases_json: String) {
    let files = Arc::new(Mutex::new(files));
    let releases_json = Arc::new(releases_json);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("/");
            let (status, body, ctype) = if path.starts_with("/repos/jdurand/dotfiles/releases") {
                (200, releases_json.as_bytes().to_vec(), "application/json")
            } else if let Some(bytes) = files.lock().unwrap().get(path).cloned() {
                (200, bytes, "application/octet-stream")
            } else {
                (404, b"missing".to_vec(), "text/plain")
            };
            let header = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
}

#[test]
fn lists_only_this_tools_releases() {
    let server = fixture("0.2.0", runnable_binary(), false);
    let client = ReleaseClient::new(TOOL, &server.base).unwrap();
    let releases = client.list().unwrap();
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].tag, "mux-v0.2.0");
    let latest = latest_release(&TOOL, &releases).unwrap();
    assert_eq!(latest.version.to_string(), "0.2.0");
}

#[test]
fn check_and_choose_against_fake_server() {
    let server = fixture("0.2.0", runnable_binary(), false);
    let client = ReleaseClient::new(TOOL, &server.base).unwrap();
    let releases = client.list().unwrap();
    let current = Version::parse("0.1.0").unwrap();
    let msg = check_message(&TOOL, &current, &releases, None).unwrap();
    assert!(msg.contains("update available"), "{msg}");
    match choose(&TOOL, &current, &releases, None, false).unwrap() {
        Choice::Install(rel) => assert_eq!(rel.version.to_string(), "0.2.0"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn install_verifies_checksum_then_swaps() {
    let server = fixture("0.2.0", runnable_binary(), false);
    let client = ReleaseClient::new(TOOL, &server.base).unwrap();
    let releases = client.list().unwrap();
    let dir = tempdir().unwrap();
    let dest = dir.path().join("mux-session-manager");
    std::fs::write(&dest, b"old-binary").unwrap();
    install_release(&client, &releases[0], &dest, &["mux"], &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), runnable_binary());
    assert_eq!(
        std::fs::read(dir.path().join("mux-session-manager.prev")).unwrap(),
        b"old-binary"
    );
}

#[test]
fn checksum_mismatch_leaves_destination_untouched() {
    let server = fixture("0.2.0", runnable_binary(), true);
    let client = ReleaseClient::new(TOOL, &server.base).unwrap();
    let releases = client.list().unwrap();
    let dir = tempdir().unwrap();
    let dest = dir.path().join("mux-session-manager");
    std::fs::write(&dest, b"old-binary").unwrap();
    let err = install_release(&client, &releases[0], &dest, &[], &mut |_| {}).unwrap_err();
    assert!(err.to_string().contains("SHA-256 mismatch"), "{err}");
    assert_eq!(std::fs::read(&dest).unwrap(), b"old-binary");
}

#[test]
fn refuses_a_binary_that_does_not_run() {
    let server = fixture("0.2.0", b"not-an-executable", false);
    let client = ReleaseClient::new(TOOL, &server.base).unwrap();
    let releases = client.list().unwrap();
    let dir = tempdir().unwrap();
    let dest = dir.path().join("mux-session-manager");
    std::fs::write(&dest, b"old-binary").unwrap();
    let err = install_release(&client, &releases[0], &dest, &[], &mut |_| {}).unwrap_err();
    assert!(err.to_string().contains("doesn't run"), "{err}");
    assert_eq!(std::fs::read(&dest).unwrap(), b"old-binary");
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".mux-update-check-")
        })
        .collect();
    assert!(leftovers.is_empty(), "staged check binary was left behind");
}

#[test]
fn validates_the_staged_binary_beside_the_destination() {
    let server = fixture("0.2.0", runnable_binary(), false);
    let client = ReleaseClient::new(TOOL, &server.base).unwrap();
    let releases = client.list().unwrap();
    let dir = tempdir().unwrap();
    let dest = dir.path().join("bin").join("mux-session-manager");
    install_release(&client, &releases[0], &dest, &[], &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), runnable_binary());
    let leftovers: Vec<_> = std::fs::read_dir(dest.parent().unwrap())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".mux-update-check-")
        })
        .collect();
    assert!(leftovers.is_empty(), "staged check binary was left behind");
}

#[test]
fn refuses_plain_http_off_loopback() {
    let err = ReleaseClient::new(TOOL, "http://example.com").unwrap_err();
    assert!(err.to_string().contains("plain http"));
}
