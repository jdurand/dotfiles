use crate::error::{Error, Result};

/// Published triples. Linux builds are glibc.
pub const TRIPLES: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
];

/// Map `uname`-style OS/arch (and optional libc) onto a release triple.
pub fn triple_for(os: &str, arch: &str, libc: &str) -> Result<&'static str> {
    let os = os.to_ascii_lowercase();
    let arch = arch.to_ascii_lowercase();
    match (os.as_str(), arch.as_str(), libc) {
        ("macos" | "darwin", "aarch64" | "arm64", _) => Ok("aarch64-apple-darwin"),
        ("macos" | "darwin", "x86_64" | "amd64", _) => Ok("x86_64-apple-darwin"),
        ("linux", "x86_64" | "amd64", "gnu" | "") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64" | "arm64", "gnu" | "") => Ok("aarch64-unknown-linux-gnu"),
        ("linux", _, "musl") => Err(Error::Invalid(format!(
            "no build for linux/{arch} (musl). Releases are glibc: {}",
            TRIPLES.join(", ")
        ))),
        _ => Err(Error::Invalid(format!(
            "no build for {os}/{arch}. Releases are published for {}",
            TRIPLES.join(", ")
        ))),
    }
}

pub fn host_triple() -> Result<&'static str> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Ok("aarch64-apple-darwin")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Ok("x86_64-apple-darwin")
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    {
        Ok("x86_64-unknown-linux-gnu")
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64", target_env = "gnu"))]
    {
        Ok("aarch64-unknown-linux-gnu")
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
        all(target_os = "linux", target_arch = "aarch64", target_env = "gnu"),
    )))]
    {
        let libc = if cfg!(target_env = "musl") {
            "musl"
        } else {
            "unknown"
        };
        triple_for(std::env::consts::OS, std::env::consts::ARCH, libc)
    }
}

pub fn archive_name(tag_prefix: &str, version: &str, triple: &str) -> String {
    format!("{tag_prefix}{version}-{triple}.tar.gz")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_supported_hosts() {
        assert_eq!(
            triple_for("Darwin", "arm64", "").unwrap(),
            "aarch64-apple-darwin"
        );
        assert_eq!(
            triple_for("darwin", "x86_64", "").unwrap(),
            "x86_64-apple-darwin"
        );
        assert_eq!(
            triple_for("linux", "x86_64", "gnu").unwrap(),
            "x86_64-unknown-linux-gnu"
        );
        assert_eq!(
            triple_for("Linux", "aarch64", "").unwrap(),
            "aarch64-unknown-linux-gnu"
        );
    }

    #[test]
    fn rejects_musl_and_unknown_hosts() {
        assert!(triple_for("linux", "x86_64", "musl").is_err());
        assert!(triple_for("windows", "x86_64", "").is_err());
        assert!(triple_for("linux", "i686", "gnu").is_err());
    }

    #[test]
    fn archive_name_includes_prefix_version_and_triple() {
        assert_eq!(
            archive_name("mux-v", "0.1.0", "x86_64-unknown-linux-gnu"),
            "mux-v0.1.0-x86_64-unknown-linux-gnu.tar.gz"
        );
    }
}
