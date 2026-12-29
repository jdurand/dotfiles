use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::path::Path;
use std::sync::Arc;
use tokio::process::Command;

use crate::core::tmuxinator_config::TmuxinatorProject;
use crate::core::{
    backend::{BackendKind, SessionBackend},
    session::{SessionContext, SessionItem, SessionMetadata},
};
use crate::plugins::SessionPlugin;

pub struct TmuxinatorPlugin {
    backend: Arc<dyn SessionBackend>,
    config_dirs: Vec<String>,
}

impl TmuxinatorPlugin {
    pub fn new(backend: Arc<dyn SessionBackend>) -> Self {
        let mut config_dirs = Vec::new();

        // Default tmuxinator config locations (~/.tmuxinator and ~/.config/tmuxinator)
        if let Some(home) = dirs::home_dir() {
            config_dirs.push(format!("{}/.tmuxinator", home.display()));
            config_dirs.push(format!("{}/.config/tmuxinator", home.display()));
        }

        // Check XDG_CONFIG_HOME
        if let Ok(xdg_config) = std::env::var("XDG_CONFIG_HOME") {
            let xdg_dir = format!("{}/tmuxinator", xdg_config.trim_end_matches('/'));
            if !config_dirs.contains(&xdg_dir) {
                config_dirs.push(xdg_dir);
            }
        }

        Self {
            backend,
            config_dirs,
        }
    }

    async fn find_tmuxinator_configs(&self) -> Result<Vec<(String, String)>> {
        let mut configs = Vec::new();

        for config_dir in &self.config_dirs {
            let config_path = Path::new(config_dir);
            if !config_path.exists() {
                continue;
            }

            let mut entries = tokio::fs::read_dir(config_path).await?;
            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                if let Some(extension) = path.extension() {
                    if extension == "yml" || extension == "yaml" {
                        if let Ok(project) = TmuxinatorProject::load(&path) {
                            if !configs
                                .iter()
                                .any(|(existing, _)| existing == &project.name)
                            {
                                configs.push((project.name, path.to_string_lossy().to_string()));
                            }
                        }
                    }
                }
            }
        }

        Ok(configs)
    }

    async fn is_tmuxinator_available(&self) -> bool {
        Command::new("tmuxinator")
            .arg("version")
            .output()
            .await
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    async fn read_config_summary(&self, config_path: &str) -> Result<String> {
        Ok(TmuxinatorProject::load(Path::new(config_path))?.summary())
    }

    async fn run_hook(&self, hook: Option<&String>, root: &str) -> Result<()> {
        let Some(hook) = hook.filter(|value| !value.trim().is_empty()) else {
            return Ok(());
        };
        let output = Command::new("/bin/sh")
            .args(["-lc", hook])
            .current_dir(root)
            .output()
            .await?;
        if output.status.success() {
            Ok(())
        } else {
            Err(anyhow!(
                "tmuxinator hook failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    async fn create_rex_project(&self, metadata: &SessionMetadata) -> Result<()> {
        let path = metadata
            .get_property("config_path")
            .ok_or_else(|| anyhow!("Tmuxinator config path is missing"))?;
        let project = TmuxinatorProject::load(Path::new(path))?;
        self.run_hook(project.on_project_start.as_ref(), &project.root)
            .await?;
        self.run_hook(project.on_project_first_start.as_ref(), &project.root)
            .await?;
        self.backend.create_project(&project).await
    }
}

#[async_trait]
impl SessionPlugin for TmuxinatorPlugin {
    fn name(&self) -> &str {
        "tmuxinator"
    }

    fn description(&self) -> &str {
        "Tmuxinator configuration sessions"
    }

    fn priority(&self) -> u32 {
        50
    }

    fn dependencies(&self) -> Vec<&str> {
        if self.backend.kind() == BackendKind::Tmux {
            vec!["tmuxinator"]
        } else {
            self.backend.dependencies()
        }
    }

    async fn discover(&self, context: &SessionContext) -> Result<Vec<SessionItem>> {
        if self.backend.kind() == BackendKind::Tmux && !self.is_tmuxinator_available().await {
            return Ok(Vec::new());
        }

        let configs = self.find_tmuxinator_configs().await?;
        let mut sessions = Vec::new();

        for (config_name, config_path) in configs {
            // Check if a session with this name already exists
            let is_active = context
                .all_tmux_sessions
                .iter()
                .any(|s| s.name == config_name);

            let is_current = context.current_session.as_ref() == Some(&config_name);

            let attach = TmuxinatorProject::load(Path::new(&config_path))
                .map(|project| project.attach)
                .unwrap_or(true);
            let metadata = SessionMetadata::new("tmuxinator".to_string())
                .with_exists(is_active)
                .with_path(config_path.clone())
                .with_property("config_path".to_string(), config_path)
                .with_property("attach".to_string(), attach.to_string());

            let mut session_item = SessionItem::new(
                config_name,
                "tmuxinator".to_string(),
                self.priority(),
                metadata,
            )
            .with_current(is_current)
            .with_active(is_active);

            // If session is active, get its timestamp
            if is_active {
                if let Some(tmux_session) = context
                    .all_tmux_sessions
                    .iter()
                    .find(|s| s.name == session_item.name)
                {
                    session_item = session_item.with_timestamp(tmux_session.last_attached);
                }
            }

            sessions.push(session_item);
        }

        Ok(sessions)
    }

    async fn resolve(
        &self,
        session_name: &str,
        _context: &SessionContext,
    ) -> Result<SessionMetadata> {
        let configs = self.find_tmuxinator_configs().await?;

        for (config_name, config_path) in configs {
            if config_name == session_name {
                let is_active = self.backend.has_session(session_name).await;

                let attach = TmuxinatorProject::load(Path::new(&config_path))
                    .map(|project| project.attach)
                    .unwrap_or(true);
                return Ok(SessionMetadata::new("tmuxinator".to_string())
                    .with_exists(is_active)
                    .with_path(config_path.clone())
                    .with_property("config_path".to_string(), config_path)
                    .with_property("attach".to_string(), attach.to_string()));
            }
        }

        Err(anyhow!(
            "Tmuxinator config not found for session: {}",
            session_name
        ))
    }

    async fn switch(&self, session_name: &str, metadata: &SessionMetadata) -> Result<()> {
        if self.backend.has_session(session_name).await {
            // Session already exists, just switch to it
            self.backend.switch_session(session_name).await
        } else {
            if self.backend.kind() == BackendKind::Rex {
                self.create_rex_project(metadata).await?;
                if metadata
                    .get_property("attach")
                    .is_none_or(|attach| attach != "false")
                {
                    self.backend.switch_session(session_name).await?;
                }
                return Ok(());
            }
            // Start tmuxinator session (pass -p so configs from both ~/.tmuxinator
            // and ~/.config/tmuxinator work additively)
            let mut cmd = Command::new("tmuxinator");
            cmd.arg("start").arg(session_name);
            if let Some(config_path) = metadata.get_property("config_path") {
                cmd.arg("-p").arg(config_path);
            }
            let output = cmd.output().await?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(anyhow!("Failed to start tmuxinator session: {}", stderr));
            }

            // Attach to the newly created session
            self.backend.switch_session(session_name).await
        }
    }

    async fn start(&self, session_name: &str, metadata: &SessionMetadata) -> Result<()> {
        if self.backend.kind() == BackendKind::Rex {
            if !self.backend.has_session(session_name).await {
                self.create_rex_project(metadata).await?;
            }
            return Ok(());
        }
        // Start in background without attaching
        let mut cmd = Command::new("tmuxinator");
        cmd.arg("start").arg(session_name).arg("--detach");
        if let Some(config_path) = metadata.get_property("config_path") {
            cmd.arg("-p").arg(config_path);
        }
        let output = cmd.output().await?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow!(
                "Failed to start tmuxinator session in background: {}",
                stderr
            ));
        }

        Ok(())
    }

    async fn preview(&self, session_name: &str, metadata: &SessionMetadata) -> Result<String> {
        let mut preview = format!("\x1b[0;37m● Tmuxinator: {}\x1b[0m\n\n", session_name);

        if let Some(config_path) = metadata.get_property("config_path") {
            preview.push_str(&format!(
                "\x1b[1;33mConfig file:\x1b[0m\n{}\n\n",
                config_path
            ));

            // Try to read and parse config summary
            match self.read_config_summary(config_path).await {
                Ok(summary) => {
                    if !summary.is_empty() {
                        preview.push_str("\x1b[1;33mConfiguration:\x1b[0m\n");
                        for line in summary.lines() {
                            preview.push_str(&format!("  {}\n", line));
                        }
                        preview.push('\n');
                    }
                }
                Err(_) => {
                    preview.push_str("Could not read configuration details\n\n");
                }
            }

            if metadata.exists {
                preview.push_str("\x1b[1;32mSession is currently active\x1b[0m\n");

                // Try to show session info
                if let Ok((windows, _)) = self.backend.get_session_info(session_name).await {
                    preview.push_str(&format!("Windows: {}\n", windows));
                }
            } else {
                preview.push_str("\x1b[1;33mSession will be started from configuration\x1b[0m\n");
            }
        } else {
            preview.push_str("Configuration file not found\n");
        }

        Ok(preview)
    }

    fn get_help_text(&self) -> Vec<String> {
        vec!["\x1b[0;90m●\x1b[0m - Tmuxinator config".to_string()]
    }

    async fn kill(&self, session_name: &str, _context: &SessionContext) -> Result<()> {
        self.backend.kill_session(session_name).await
    }
}
