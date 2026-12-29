use crate::error::{Error, Result};
use crate::sums::{verify_sha256, SUMS_NAME};
use std::io::Read;
use std::path::{Component, Path};

const MAX_BODY: u64 = 80 * 1024 * 1024;

fn is_unsafe_path(path: &Path) -> bool {
    path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
}

fn is_named_file(path: &Path, binary: &str) -> bool {
    let comps: Vec<Component> = path.components().collect();
    match comps.as_slice() {
        [Component::Normal(n)] => n.to_str() == Some(binary),
        [Component::CurDir, Component::Normal(n)] => n.to_str() == Some(binary),
        _ => false,
    }
}

/// Pull one named regular file out of a `.tar.gz`. Paths with `..` or an
/// absolute path are rejected before any member is kept.
pub fn extract_named(tar_gz: &[u8], binary: &str) -> Result<Vec<u8>> {
    let decoder = flate2::read::GzDecoder::new(std::io::Cursor::new(tar_gz));
    let mut archive = tar::Archive::new(decoder);
    let entries = archive.entries().map_err(|e| {
        Error::Invalid(format!(
            "the release archive isn't a valid tar.gz ({e}). Nothing was installed"
        ))
    })?;
    for entry in entries {
        let mut entry = entry.map_err(|e| {
            Error::Invalid(format!(
                "the release archive isn't a valid tar.gz ({e}). Nothing was installed"
            ))
        })?;
        let path = match entry.path() {
            Ok(p) => p.into_owned(),
            Err(_) => {
                return Err(Error::Invalid(
                    "release archive has an unreadable path. Nothing was installed".into(),
                ))
            }
        };
        if is_unsafe_path(&path) {
            return Err(Error::Invalid(format!(
                "release archive has an unsafe path ({}). Nothing was installed",
                path.display()
            )));
        }
        if !is_named_file(&path, binary) {
            continue;
        }
        if !entry.header().entry_type().is_file() {
            return Err(Error::Invalid(format!(
                "release archive's {binary} entry is not a regular file. Nothing was installed"
            )));
        }
        let mut buf = Vec::new();
        entry
            .by_ref()
            .take(MAX_BODY + 1)
            .read_to_end(&mut buf)
            .map_err(|e| {
                Error::Invalid(format!(
                    "reading the release binary: {e}. Nothing was installed"
                ))
            })?;
        if buf.is_empty() {
            return Err(Error::Invalid(
                "the release binary is empty. Nothing was installed".into(),
            ));
        }
        if buf.len() as u64 > MAX_BODY {
            return Err(Error::Invalid(
                "the release binary is larger than 80MB. Nothing was installed".into(),
            ));
        }
        return Ok(buf);
    }
    Err(Error::Invalid(format!(
        "the release archive has no {binary} binary. Nothing was installed"
    )))
}

/// Check the archive against `SHA256SUMS`, then unpack. A mismatch returns
/// before extraction.
pub fn open_verified(bytes: &[u8], sums: &str, filename: &str, binary: &str) -> Result<Vec<u8>> {
    verify_sha256(bytes, sums, filename)?;
    extract_named(bytes, binary).map_err(|e| match e {
        Error::Invalid(m) if !m.contains(SUMS_NAME) => Error::Invalid(m),
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sums::sha256_hex;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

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

    #[test]
    fn extracts_named_binary() {
        let archive = pack("mux-session-manager", b"#!/bin/true\n");
        let got = extract_named(&archive, "mux-session-manager").unwrap();
        assert_eq!(got, b"#!/bin/true\n");
    }

    #[test]
    fn checksum_runs_before_unpack() {
        let archive = pack("mux-session-manager", b"payload");
        let sums = format!("{}  app.tar.gz\n", sha256_hex(&archive));
        open_verified(&archive, &sums, "app.tar.gz", "mux-session-manager").unwrap();
        let bad = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb  app.tar.gz\n";
        let err = open_verified(&archive, bad, "app.tar.gz", "mux-session-manager").unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
    }

    fn pack_raw_name(name: &str, body: &[u8]) -> Vec<u8> {
        let mut tar_buf = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_buf);
            let mut header = tar::Header::new_gnu();
            {
                let bytes = name.as_bytes();
                let gnu = header.as_gnu_mut().unwrap();
                gnu.name[..bytes.len()].copy_from_slice(bytes);
            }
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

    #[test]
    fn rejects_parent_dir_member() {
        let archive = pack_raw_name("../evil", b"nope");
        let err = extract_named(&archive, "mux-session-manager").unwrap_err();
        assert!(err.to_string().contains("unsafe path"), "{err}");
    }
}
