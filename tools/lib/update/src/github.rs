use crate::archive::open_verified;
use crate::error::{Error, Result};
use crate::platform::{archive_name, host_triple};
use crate::sums::SUMS_NAME;
use crate::swap::{atomic_install, refresh_aliases};
use crate::version::Version;
use serde::Deserialize;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

pub const GITHUB_API: &str = "https://api.github.com";
const MAX_PAGES: u32 = 10;
const MAX_BODY: u64 = 80 * 1024 * 1024;
const NOTES_CAP: usize = 4000;

/// Which binary this engine is updating. Other tags in the same repo are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tool {
    pub name: &'static str,
    pub tag_prefix: &'static str,
    pub binary: &'static str,
    pub owner: &'static str,
    pub repo: &'static str,
    pub user_agent: &'static str,
    pub example_version: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub download_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    pub notes: String,
    pub assets: Vec<Asset>,
    pub prerelease: bool,
}

impl Release {
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }

    pub fn require(&self, name: &str) -> Result<&Asset> {
        self.asset(name).ok_or_else(|| {
            Error::NotFound(format!(
                "release {} has no {name} for this machine. Nothing was installed",
                self.tag
            ))
        })
    }

    pub fn archive_name(&self, tool: &Tool, triple: &str) -> String {
        archive_name(tool.tag_prefix, &self.version.to_string(), triple)
    }
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

impl Release {
    fn from_gh(tool: &Tool, raw: GhRelease) -> Option<Self> {
        if raw.draft {
            return None;
        }
        let version = Version::from_tag(&raw.tag_name, tool.tag_prefix)?;
        let assets = raw
            .assets
            .into_iter()
            .filter(|a| !a.name.is_empty() && !a.browser_download_url.is_empty())
            .map(|a| Asset {
                name: a.name,
                download_url: a.browser_download_url,
            })
            .collect();
        Some(Release {
            version,
            tag: raw.tag_name,
            notes: summarize_notes(raw.body.as_deref().unwrap_or("")),
            assets,
            prerelease: raw.prerelease,
        })
    }
}

pub fn summarize_notes(body: &str) -> String {
    let mut out = String::new();
    for line in body.trim().lines() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line.trim_end());
        if out.chars().count() > NOTES_CAP {
            break;
        }
    }
    let mut out = out.trim().to_string();
    if out.chars().count() > NOTES_CAP {
        out = out.chars().take(NOTES_CAP - 1).collect();
        out.push('…');
    }
    out
}

pub fn latest_release<'a>(tool: &Tool, releases: &'a [Release]) -> Result<&'a Release> {
    releases
        .iter()
        .filter(|r| !r.prerelease)
        .max_by(|a, b| a.version.cmp(&b.version))
        .ok_or_else(|| {
            Error::NotFound(format!(
                "no {} release found on {}/{} (tags look like {}{})",
                tool.name, tool.owner, tool.repo, tool.tag_prefix, tool.example_version
            ))
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    UpToDate { current: Version, latest: Version },
    AlreadyRunning { version: Version },
    Install(Release),
}

pub fn choose(
    tool: &Tool,
    current: &Version,
    releases: &[Release],
    want: Option<&Version>,
    force: bool,
) -> Result<Choice> {
    let release = match want {
        Some(v) => releases
            .iter()
            .find(|r| &r.version == v)
            .cloned()
            .ok_or_else(|| {
                Error::NotFound(format!(
                    "no {} release {v}. Nothing was installed",
                    tool.name
                ))
            })?,
        None => latest_release(tool, releases)?.clone(),
    };
    if want.is_none() {
        let reinstall = &release.version == current && force;
        if &release.version > current || reinstall {
            return Ok(Choice::Install(release));
        }
        return Ok(Choice::UpToDate {
            current: current.clone(),
            latest: release.version,
        });
    }
    if &release.version == current && !force {
        return Ok(Choice::AlreadyRunning {
            version: current.clone(),
        });
    }
    Ok(Choice::Install(release))
}

pub fn check_message(
    tool: &Tool,
    current: &Version,
    releases: &[Release],
    want: Option<&Version>,
) -> Result<String> {
    if let Some(v) = want {
        let rel = releases
            .iter()
            .find(|r| &r.version == v)
            .ok_or_else(|| Error::NotFound(format!("no {} release {v}", tool.name)))?;
        if &rel.version == current {
            return Ok(format!(
                "current: {current}\nlatest:  {v} (this is the version you are running)"
            ));
        }
        return Ok(format!("current: {current}\nrelease: {v} (available)"));
    }
    let latest = latest_release(tool, releases)?;
    if &latest.version > current {
        Ok(format!(
            "current: {current}\nlatest:  {} (update available)",
            latest.version
        ))
    } else {
        Ok(format!(
            "current: {current}\nlatest:  {} (up to date)",
            latest.version
        ))
    }
}

pub fn bad_current_version(tool: &Tool, current: &str) -> Error {
    Error::Invalid(format!(
        "{} version {current} is not a semver version",
        tool.name
    ))
}

/// HTTPS anywhere; plain HTTP only on loopback so tests can use a local server.
pub fn check_endpoint(url: &str) -> Result<()> {
    let u = url.trim();
    if u.starts_with("https://") {
        return Ok(());
    }
    if let Some(rest) = u.strip_prefix("http://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.contains('@') {
            return Err(Error::Config(format!(
                "{u} is plain http with userinfo; refusing"
            )));
        }
        let host = match authority.strip_prefix('[') {
            Some(h) => h.split(']').next().unwrap_or(""),
            None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
        };
        if matches!(host, "localhost" | "127.0.0.1" | "::1") {
            return Ok(());
        }
        return Err(Error::Config(format!(
            "{u} is plain http; only loopback is allowed for tests"
        )));
    }
    Err(Error::Config(format!("{u} isn't an http(s) URL")))
}

fn build_agent(user_agent: &str) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(user_agent)
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(60))
        .redirects(4)
        .build()
}

fn classify(err: &ureq::Error) -> String {
    match err {
        ureq::Error::Transport(t) => t.to_string(),
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
    }
}

#[derive(Debug)]
pub struct ReleaseClient {
    tool: Tool,
    api: String,
    agent: ureq::Agent,
}

impl ReleaseClient {
    pub fn new(tool: Tool, api: &str) -> Result<Self> {
        let api = api.trim().trim_end_matches('/').to_string();
        check_endpoint(&api)?;
        Ok(Self {
            tool,
            api,
            agent: build_agent(tool.user_agent),
        })
    }

    fn get_bytes(&self, url: &str, accept: &str) -> Result<(u16, Option<String>, Vec<u8>)> {
        check_endpoint(url)?;
        let resp = self
            .agent
            .get(url)
            .set("Accept", accept)
            .set("X-GitHub-Api-Version", "2022-11-28")
            .call();
        match resp {
            Ok(resp) => {
                let status = resp.status();
                let link = resp.header("link").map(str::to_string);
                let mut reader = resp.into_reader();
                let mut bytes = Vec::new();
                std::io::Read::take(&mut reader, MAX_BODY + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| {
                        Error::Unreachable(format!("can't reach GitHub (reading response: {e})"))
                    })?;
                if bytes.len() as u64 > MAX_BODY {
                    return Err(Error::Invalid(
                        "download is larger than 80MB. Nothing was installed".into(),
                    ));
                }
                Ok((status, link, bytes))
            }
            Err(ureq::Error::Status(status, resp)) => {
                let link = resp.header("link").map(str::to_string);
                let bytes = resp.into_string().unwrap_or_default().into_bytes();
                Ok((status, link, bytes))
            }
            Err(e) => Err(Error::Unreachable(format!(
                "can't reach GitHub ({})",
                classify(&e)
            ))),
        }
    }

    pub fn list(&self) -> Result<Vec<Release>> {
        let mut out = Vec::new();
        let mut page = 1u32;
        loop {
            let url = format!(
                "{}/repos/{}/{}/releases?per_page=100&page={page}",
                self.api, self.tool.owner, self.tool.repo
            );
            let (status, link, bytes) = self.get_bytes(&url, "application/vnd.github+json")?;
            if status == 404 {
                return Err(Error::NotFound(format!(
                    "{}/{} releases",
                    self.tool.owner, self.tool.repo
                )));
            }
            if !(200..300).contains(&status) {
                let msg = format!(
                    "GitHub returned HTTP {status} while looking up {} releases",
                    self.tool.name
                );
                return Err(if (500..600).contains(&status) {
                    Error::Server(msg)
                } else {
                    Error::Invalid(msg)
                });
            }
            let parsed: Vec<GhRelease> = serde_json::from_slice(&bytes).map_err(|e| {
                Error::Invalid(format!(
                    "GitHub releases response wasn't a list of releases ({e})"
                ))
            })?;
            if parsed.is_empty() {
                break;
            }
            let more = link_has_next(link.as_deref());
            let tool = self.tool;
            out.extend(
                parsed
                    .into_iter()
                    .filter_map(|r| Release::from_gh(&tool, r)),
            );
            if !more || page >= MAX_PAGES {
                break;
            }
            page += 1;
        }
        Ok(out)
    }

    pub fn download(&self, url: &str) -> Result<Vec<u8>> {
        let (status, _, bytes) = self.get_bytes(url, "application/octet-stream")?;
        match status {
            200..=299 => Ok(bytes),
            404 => Err(Error::NotFound(
                "release asset. Nothing was installed".into(),
            )),
            status => {
                let msg = format!(
                    "GitHub returned HTTP {status} while downloading a release asset. Nothing was installed"
                );
                Err(if (500..600).contains(&status) {
                    Error::Server(msg)
                } else {
                    Error::Invalid(msg)
                })
            }
        }
    }
}

fn link_has_next(link: Option<&str>) -> bool {
    link.is_some_and(|h| {
        h.split(',').any(|part| {
            part.split(';').skip(1).any(|p| {
                let p = p.trim();
                p == "rel=\"next\"" || p == "rel=next" || p == "rel='next'"
            })
        })
    })
}

pub fn current_exe() -> Result<std::path::PathBuf> {
    let path = std::env::current_exe()
        .map_err(|e| Error::Io(format!("couldn't find this binary: {e}")))?;
    path.canonicalize()
        .map_err(|e| Error::Io(format!("{}: {e}", path.display())))
}

pub fn install_release(
    client: &ReleaseClient,
    release: &Release,
    dest: &Path,
    aliases: &[&str],
    progress: &mut dyn FnMut(&str),
) -> Result<()> {
    let tool = &client.tool;
    let triple = host_triple()?;
    let archive = release.archive_name(tool, triple);
    let asset = release.require(&archive)?;
    let sums_asset = release.require(SUMS_NAME).map_err(|_| {
        Error::NotFound(format!(
            "release {} has no {SUMS_NAME}; refusing to install without a checksum. Nothing was installed",
            release.tag
        ))
    })?;
    progress("Downloading…");
    let bytes = client.download(&asset.download_url)?;
    let sums_bytes = client.download(&sums_asset.download_url)?;
    let sums = String::from_utf8(sums_bytes)
        .map_err(|_| Error::Invalid(format!("{SUMS_NAME} is not text. Nothing was installed")))?;
    progress("Verifying SHA-256…");
    let bin = open_verified(&bytes, &sums, &archive, tool.binary)?;
    validate_binary(dest, &bin)?;
    progress("Installing…");
    atomic_install(dest, &bin)?;
    refresh_aliases(dest, aliases, &bin)?;
    Ok(())
}

/// Run the staged binary before it replaces a working install. A release built
/// against a newer glibc can unpack cleanly and still fail to start.
/// Stage next to the destination so a noexec `/tmp` does not reject a binary
/// the install directory can run.
fn validate_binary(dest: &Path, bytes: &[u8]) -> Result<()> {
    let dir = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| {
        Error::Io(format!(
            "can't write {} — {} isn't a writable install directory ({e})",
            dest.display(),
            dir.display()
        ))
    })?;
    let path = dir.join(format!(
        ".mux-update-check-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let write = (|| -> Result<()> {
        std::fs::write(&path, bytes).map_err(|e| Error::Io(e.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| Error::Io(e.to_string()))?;
        }
        let status = std::process::Command::new(&path)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| {
                Error::Invalid(format!(
                    "the release binary doesn't run on this machine ({e}). Nothing was installed"
                ))
            })?;
        if !status.success() {
            return Err(Error::Invalid(
                "the release binary doesn't run on this machine. Linux releases are glibc. Nothing was installed"
                    .into(),
            ));
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&path);
    write
}
