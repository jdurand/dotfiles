use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub preview_enabled: bool,
    pub plugin_dir: Option<PathBuf>,
    pub tmux_socket: Option<String>,
    pub default_backend: Option<String>,
    #[serde(default)]
    pub rex_remotes: Vec<RexRemote>,
    /// Rex server that owns the user's local sessions. Used when the picker
    /// opens from a remote session and `REX_SERVER` points at that remote.
    #[serde(default)]
    pub rex_origin_server: Option<String>,
    pub ui_settings: UiSettings,
}

/// A Rex host configured for inclusion in the Rex session picker. `server`
/// accepts the same host label or endpoint accepted by `rex --server`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RexRemote {
    pub name: String,
    pub server: String,
    #[serde(default = "default_rex_remote_timeout_ms")]
    pub timeout_ms: u64,
}

fn default_rex_remote_timeout_ms() -> u64 {
    750
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiSettings {
    pub popup_width: String,
    pub popup_height: String,
    pub preview_position: String,
    pub show_plugin_names: bool,
    #[serde(default = "default_true")]
    pub icons: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            preview_enabled: true,
            plugin_dir: None, // Will use default ~/.config/tmux-session-manager/plugins
            tmux_socket: None,
            default_backend: None,
            rex_remotes: Vec::new(),
            rex_origin_server: None,
            ui_settings: UiSettings::default(),
        }
    }
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            popup_width: "60%".to_string(),
            popup_height: "40%".to_string(),
            preview_position: "right:50%:wrap".to_string(),
            show_plugin_names: false,
            icons: true,
        }
    }
}

impl Config {
    pub async fn load() -> Result<Self> {
        let config_path = Self::get_config_path()?;

        if config_path.exists() {
            let content = tokio::fs::read_to_string(&config_path).await?;
            let config: Config = serde_json::from_str(&content)?;
            Ok(config)
        } else if let Some(legacy_path) = Self::legacy_config_path()? {
            let content = tokio::fs::read_to_string(&legacy_path).await?;
            let config: Config = serde_json::from_str(&content)?;
            Ok(config)
        } else {
            Ok(Self::default())
        }
    }

    pub async fn save(&self) -> Result<()> {
        let config_path = Self::get_config_path()?;

        if let Some(parent) = config_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        let content = serde_json::to_string_pretty(self)?;
        tokio::fs::write(&config_path, content).await?;

        Ok(())
    }

    pub fn get_config_path() -> Result<PathBuf> {
        // `$XDG_CONFIG_HOME` wins, then `~/.config`. The platform config
        // directory is only a legacy fallback when that file is absent.
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
            .ok_or_else(|| anyhow::anyhow!("Could not find configuration directory"))?;
        Ok(config_home.join("tmux-session-manager").join("config.json"))
    }

    fn legacy_config_path() -> Result<Option<PathBuf>> {
        let primary = Self::get_config_path()?;
        let legacy =
            dirs::config_dir().map(|dir| dir.join("tmux-session-manager").join("config.json"));
        Ok(legacy.filter(|path| path != &primary && path.exists()))
    }

    pub fn get_plugin_dir(&self) -> PathBuf {
        if let Some(ref custom_dir) = self.plugin_dir {
            custom_dir.clone()
        } else {
            Self::get_config_path()
                .ok()
                .and_then(|path| path.parent().map(PathBuf::from))
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
                .join("plugins")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvRestore {
        home: Option<String>,
        xdg: Option<String>,
    }

    impl Drop for EnvRestore {
        fn drop(&mut self) {
            match &self.home {
                Some(value) => std::env::set_var("HOME", value),
                None => std::env::remove_var("HOME"),
            }
            match &self.xdg {
                Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
                None => std::env::remove_var("XDG_CONFIG_HOME"),
            }
        }
    }

    fn config_json(remote: &str) -> String {
        format!(
            r#"{{
              "preview_enabled": true,
              "plugin_dir": null,
              "tmux_socket": null,
              "rex_remotes": [{{"name": "{remote}", "server": "{remote}"}}],
              "ui_settings": {{
                "popup_width": "60%",
                "popup_height": "40%",
                "preview_position": "right:50%:wrap",
                "show_plugin_names": false
              }}
            }}"#
        )
    }

    fn write_config(path: &std::path::Path, remote: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, config_json(remote)).unwrap();
    }

    fn load_remote_name() -> String {
        let config = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(Config::load())
            .unwrap();
        config.rex_remotes[0].name.clone()
    }

    #[test]
    fn dot_config_wins_when_both_config_files_exist() {
        let _lock = ENV_LOCK.lock().unwrap();
        let _restore = EnvRestore {
            home: std::env::var("HOME").ok(),
            xdg: std::env::var("XDG_CONFIG_HOME").ok(),
        };
        let home = tempfile::tempdir().unwrap();
        std::env::set_var("HOME", home.path());
        std::env::remove_var("XDG_CONFIG_HOME");

        let primary = home.path().join(".config/tmux-session-manager/config.json");
        write_config(&primary, "dot-config");

        let platform = dirs::config_dir()
            .unwrap()
            .join("tmux-session-manager/config.json");
        if platform != primary {
            write_config(&platform, "platform");
        } else {
            // Linux uses the same directory for both lookups. Still write the
            // macOS fallback location so a mistaken preference for it is visible
            // only when the platform directory differs.
            write_config(
                &home
                    .path()
                    .join("Library/Application Support/tmux-session-manager/config.json"),
                "platform",
            );
        }

        assert_eq!(Config::get_config_path().unwrap(), primary);
        assert_eq!(load_remote_name(), "dot-config");
    }

    #[test]
    fn platform_config_is_used_when_dot_config_is_absent() {
        let _lock = ENV_LOCK.lock().unwrap();
        let _restore = EnvRestore {
            home: std::env::var("HOME").ok(),
            xdg: std::env::var("XDG_CONFIG_HOME").ok(),
        };
        let home = tempfile::tempdir().unwrap();
        std::env::set_var("HOME", home.path());
        std::env::remove_var("XDG_CONFIG_HOME");

        let primary = home.path().join(".config/tmux-session-manager/config.json");
        let platform = dirs::config_dir()
            .unwrap()
            .join("tmux-session-manager/config.json");
        if platform == primary {
            // On Linux the platform directory is ~/.config, so the fallback
            // path is the same file. Loading it still has to succeed.
            write_config(&primary, "platform");
        } else {
            write_config(&platform, "platform");
        }

        assert_eq!(load_remote_name(), "platform");
    }
}
