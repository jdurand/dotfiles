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
        // `$XDG_CONFIG_HOME` wins. Otherwise macOS uses
        // `~/Library/Application Support` and Linux uses `~/.config`.
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(dirs::config_dir)
            .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
            .ok_or_else(|| anyhow::anyhow!("Could not find configuration directory"))?;
        Ok(config_home.join("tmux-session-manager").join("config.json"))
    }

    fn legacy_config_path() -> Result<Option<PathBuf>> {
        let primary = Self::get_config_path()?;
        let legacy = dirs::home_dir().map(|home| {
            home.join(".config")
                .join("tmux-session-manager")
                .join("config.json")
        });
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
