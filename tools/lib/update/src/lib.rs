//! GitHub Releases install and self-update for public CLI tools.
//!
//! Discovery ignores other tools' tags in the same repository. The archive is
//! checked against `SHA256SUMS` before it is unpacked, then swapped by writing a
//! temp file in the same directory and renaming it into place. The previous
//! binary is kept as `<name>.prev`. Overwriting a running binary in place is
//! what macOS kills, so the swap never copies onto the existing inode.

mod archive;
mod cache;
mod error;
mod github;
mod platform;
mod sums;
mod swap;
mod version;

pub use archive::{extract_named, open_verified};
pub use cache::{
    cache_dir, check_path, env_disables_update_check, load_check, now_secs, read_cache, save_check,
    CachedView, CheckCache, UpdateInfo, CHECK_TTL_SECS,
};
pub use error::{Error, Result};
pub use github::{
    bad_current_version, check_endpoint, check_message, choose, current_exe, install_release,
    latest_release, Asset, Choice, Release, ReleaseClient, Tool, GITHUB_API,
};
pub use platform::{archive_name, host_triple, triple_for, TRIPLES};
pub use sums::{sha256_hex, sums_digest, verify_sha256, SUMS_NAME};
pub use swap::{atomic_install, prev_path, refresh_aliases, write_atomic};
pub use version::Version;
