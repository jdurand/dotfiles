use crate::error::{Error, Result};
use sha2::{Digest, Sha256};

pub const SUMS_NAME: &str = "SHA256SUMS";

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hex digest recorded for `filename` in a GNU `sha256sum` listing
/// (`<hex>  <name>` or `<hex> *<name>`).
pub fn sums_digest<'a>(sums: &'a str, filename: &str) -> Option<&'a str> {
    for line in sums.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hex = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if name == filename || base == filename {
            return Some(hex);
        }
    }
    None
}

pub fn verify_sha256(bytes: &[u8], sums: &str, filename: &str) -> Result<()> {
    let expected = sums_digest(sums, filename).ok_or_else(|| {
        Error::Invalid(format!(
            "{SUMS_NAME} has no entry for {filename}. Nothing was installed"
        ))
    })?;
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::Invalid(format!(
            "{SUMS_NAME} entry for {filename} is not a SHA-256 digest. Nothing was installed"
        )));
    }
    let got = sha256_hex(bytes);
    if !expected.eq_ignore_ascii_case(&got) {
        return Err(Error::Invalid(format!(
            "SHA-256 mismatch for {filename}: expected {expected}, got {got}. Nothing was installed"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_matching_digest() {
        let bytes = b"hello release";
        let hex = sha256_hex(bytes);
        let sums = format!("{hex}  mux-v0.1.0-x86_64-unknown-linux-gnu.tar.gz\n");
        verify_sha256(bytes, &sums, "mux-v0.1.0-x86_64-unknown-linux-gnu.tar.gz").unwrap();
    }

    #[test]
    fn accepts_star_prefix_and_path_basename() {
        let bytes = b"abc";
        let hex = sha256_hex(bytes);
        let sums = format!("{hex} *dist/app.tar.gz\n");
        verify_sha256(bytes, &sums, "app.tar.gz").unwrap();
    }

    #[test]
    fn rejects_mismatch_and_missing_entry() {
        let bytes = b"abc";
        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  app.tar.gz\n";
        let err = verify_sha256(bytes, sums, "app.tar.gz").unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
        let err = verify_sha256(bytes, sums, "other.tar.gz").unwrap_err();
        assert!(err.to_string().contains("no entry"));
    }
}
