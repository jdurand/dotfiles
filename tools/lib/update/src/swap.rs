use crate::error::{Error, Result};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn prev_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".prev");
    dest.with_file_name(name)
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn install_io(dest: &Path, e: std::io::Error) -> Error {
    let dir = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    match e.kind() {
        std::io::ErrorKind::PermissionDenied
        | std::io::ErrorKind::ReadOnlyFilesystem
        | std::io::ErrorKind::NotADirectory
        | std::io::ErrorKind::NotFound => Error::Io(format!(
            "can't write {} — {} isn't a writable install directory ({e})",
            dest.display(),
            dir.display()
        )),
        _ => Error::Io(format!("couldn't install {}: {e}", dest.display())),
    }
}

fn open_temp(path: &Path) -> std::io::Result<fs::File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

/// Replace `dest` with `bytes`.
///
/// The previous regular file is copied to `<dest>.prev` when the bytes differ.
/// New bytes land in a temp file in the same directory, are marked executable,
/// then renamed over `dest`. Copying onto a running binary in place is what
/// macOS kills, so this never writes through the existing inode.
pub fn atomic_install(dest: &Path, bytes: &[u8]) -> Result<()> {
    if dest.is_dir() {
        return Err(Error::Io(format!(
            "{} is a directory. Nothing was installed",
            dest.display()
        )));
    }
    if dest.is_file() {
        if fs::read(dest).ok().as_deref() == Some(bytes) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(dest, fs::Permissions::from_mode(0o755))
                    .map_err(|e| install_io(dest, e))?;
            }
            return Ok(());
        }
        let prev = prev_path(dest);
        if prev.is_dir() {
            return Err(Error::Io(format!(
                "{} is a directory. Nothing was installed",
                prev.display()
            )));
        }
        fs::copy(dest, &prev).map_err(|e| {
            Error::Io(format!(
                "couldn't keep the previous binary as {} ({e}). Nothing was installed",
                prev.display()
            ))
        })?;
    }

    let dir = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(|e| install_io(dest, e))?;
    let stem = dest.file_name().and_then(|n| n.to_str()).unwrap_or("bin");
    let tmp = dir.join(format!(
        ".{stem}.{}.{}.tmp",
        std::process::id(),
        now_nanos()
    ));
    let write = (|| -> Result<()> {
        {
            let mut file = open_temp(&tmp).map_err(|e| install_io(dest, e))?;
            file.write_all(bytes).map_err(|e| install_io(dest, e))?;
            file.sync_all().map_err(|e| install_io(dest, e))?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))
                .map_err(|e| install_io(dest, e))?;
        }
        fs::rename(&tmp, dest).map_err(|e| install_io(dest, e))?;
        Ok(())
    })();
    if write.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write
}

/// Write `bytes` to a temp file in the same directory, then rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let io = |e: std::io::Error| Error::Io(format!("{}: {e}", path.display()));
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(io)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("cache");
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        now_nanos()
    ));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let res = (|| {
        let mut file = opts.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res.map_err(io)
}

/// After replacing the primary binary, keep sibling command names pointing at it.
/// Regular-file siblings are swapped the same way; missing names become symlinks.
pub fn refresh_aliases(primary: &Path, aliases: &[&str], bytes: &[u8]) -> Result<()> {
    let dir = primary.parent().unwrap_or(Path::new("."));
    for alias in aliases {
        let dest = dir.join(alias);
        if dest == primary {
            continue;
        }
        if dest.is_symlink() || !dest.exists() {
            #[cfg(unix)]
            {
                let target = primary.file_name().unwrap_or_default();
                if dest.is_symlink()
                    && fs::read_link(&dest).ok().as_deref() == Some(Path::new(target))
                {
                    continue;
                }
                let tmp = dir.join(format!(
                    ".{alias}.{}.{}.tmp",
                    std::process::id(),
                    now_nanos()
                ));
                let _ = fs::remove_file(&tmp);
                std::os::unix::fs::symlink(target, &tmp).map_err(|e| install_io(&dest, e))?;
                if let Err(e) = fs::rename(&tmp, &dest) {
                    let _ = fs::remove_file(&tmp);
                    return Err(install_io(&dest, e));
                }
            }
            #[cfg(not(unix))]
            {
                atomic_install(&dest, bytes)?;
            }
        } else if dest.is_file() {
            atomic_install(&dest, bytes)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn swap_keeps_prev_and_replaces_via_rename() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("mux-session-manager");
        fs::write(&dest, b"old-bytes").unwrap();
        atomic_install(&dest, b"new-bytes").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new-bytes");
        assert_eq!(fs::read(prev_path(&dest)).unwrap(), b"old-bytes");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }
    }

    #[test]
    fn identical_bytes_leave_prev_alone() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("tool");
        fs::write(&dest, b"same").unwrap();
        fs::write(prev_path(&dest), b"older").unwrap();
        atomic_install(&dest, b"same").unwrap();
        assert_eq!(fs::read(prev_path(&dest)).unwrap(), b"older");
    }

    #[test]
    fn aliases_become_symlinks_to_primary() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("mux-session-manager");
        atomic_install(&dest, b"bin").unwrap();
        refresh_aliases(&dest, &["mux", "tmux-session-manager"], b"bin").unwrap();
        #[cfg(unix)]
        {
            assert!(dir.path().join("mux").is_symlink());
            assert_eq!(
                fs::read_link(dir.path().join("tmux-session-manager")).unwrap(),
                PathBuf::from("mux-session-manager")
            );
            let alias = dir.path().join("mux");
            fs::remove_file(&alias).unwrap();
            std::os::unix::fs::symlink("other", &alias).unwrap();
            refresh_aliases(&dest, &["mux"], b"bin").unwrap();
            assert_eq!(
                fs::read_link(&alias).unwrap(),
                PathBuf::from("mux-session-manager")
            );
            assert!(alias.is_symlink());
        }
    }
}
