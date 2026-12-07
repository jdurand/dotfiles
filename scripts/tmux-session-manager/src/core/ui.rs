use anyhow::Result;
use std::io::Write;
use std::process::Stdio;
use tempfile::NamedTempFile;
use tokio::process::Command;
use tokio::io::AsyncWriteExt;
use std::sync::Arc;

use crate::core::backend::{BackendKind, SessionBackend};
use crate::plugins::PluginManager;
use crate::core::session::{SessionContext, SessionItem, SessionMetadata};

pub struct FzfInterface<'a> {
    pub plugin_manager: &'a PluginManager,
    preview_enabled: bool,
    force_no_popup: bool,
    backend: Arc<dyn SessionBackend>,
}

#[derive(Debug, Clone)]
pub struct FzfResult {
    pub key: Option<String>,
    pub selection: Option<String>,
}

impl<'a> FzfInterface<'a> {
    pub fn new(plugin_manager: &'a PluginManager, backend: Arc<dyn SessionBackend>) -> Self {
        Self {
            plugin_manager,
            preview_enabled: true, // Default enabled
            force_no_popup: false, // Default to use popup when inside tmux
            backend,
        }
    }

    pub fn with_preview_enabled(mut self, enabled: bool) -> Self {
        self.preview_enabled = enabled;
        self
    }

    pub fn with_force_no_popup(mut self, force: bool) -> Self {
        self.force_no_popup = force;
        self
    }

    pub async fn show_session_selector(&mut self, context: &mut SessionContext) -> Result<FzfResult> {
        if self.backend.kind() == BackendKind::Tmux && self.backend.is_inside() && !self.force_no_popup {
            let sessions = self.plugin_manager.discover_all_sessions(context).await?;
            if sessions.is_empty() {
                return Ok(FzfResult { key: None, selection: None });
            }
            let formatted_sessions: Vec<String> = sessions.iter().map(|s| s.format_for_display()).collect();
            self.show_tmux_popup(formatted_sessions, context).await
        } else {
            // Rex layers start a terminal before this process runs. Start fzf
            // immediately so that terminal displays its picker chrome while
            // potentially slow backend and worktree discovery happens.
            self.show_regular_fzf(context).await
        }
    }

    async fn show_tmux_popup(&mut self, sessions: Vec<String>, context: &SessionContext) -> Result<FzfResult> {
        // Create temporary files for input and output
        let mut input_file = NamedTempFile::new()?;
        let output_file = NamedTempFile::new()?;
        let preview_script = NamedTempFile::new()?;

        // Write sessions to input file
        for session in &sessions {
            writeln!(input_file, "{}", session)?;
        }
        input_file.flush()?;

        // Create preview script
        self.create_preview_script(&preview_script, context).await?;

        // Prepare fzf command for tmux popup
        let preview_window = if self.preview_enabled {
            "right:50%:wrap"
        } else {
            "hidden"
        };

        let title = self.build_title().await?;

        let tmux_cmd = format!(
            r#"command cat '{}' | fzf \
                --prompt='{}: ' \
                --ansi \
                --reverse \
                --border \
                --expect=ctrl-x,ctrl-r,ctrl-s,ctrl-n,ctrl-p \
                --preview='{} {{}}' \
                --preview-window={} \
                --bind='ctrl-p:toggle-preview+change-preview({} {{}})+change-preview-window(right:50%:wrap)' \
                --bind='?:change-preview({} {{}} HELP)+change-preview-window(right:50%:wrap)' \
                --bind='ctrl-d:preview-page-down' \
                --bind='ctrl-u:preview-page-up' > '{}'"#,
            input_file.path().display(),
            title,
            preview_script.path().display(),
            preview_window,
            preview_script.path().display(),
            preview_script.path().display(),
            output_file.path().display()
        );

        // Execute tmux popup
        let output = Command::new("tmux")
            .args(&[
                "display-popup",
                "-E",
                "-w", "60%",
                "-h", "40%",
                &tmux_cmd
            ])
            .output()
            .await?;

        if !output.status.success() {
            return Ok(FzfResult {
                key: None,
                selection: None,
            });
        }

        // Read result
        let result = tokio::fs::read_to_string(output_file.path()).await?;
        self.parse_fzf_result(&result)
    }

    async fn show_regular_fzf(&mut self, context: &mut SessionContext) -> Result<FzfResult> {
        let title = self.build_title().await?;
        let preview_script = NamedTempFile::new()?;
        self.create_preview_script(&preview_script, context).await?;

        let preview_window = if self.preview_enabled {
            "right:50%:wrap"
        } else {
            "hidden"
        };
        let preview = format!("--preview={} {{}}", preview_script.path().display());
        let preview_window = format!("--preview-window={}", preview_window);
        let toggle_preview = format!(
            "--bind=ctrl-p:toggle-preview+change-preview({} {{}})+change-preview-window(right:50%:wrap)",
            preview_script.path().display()
        );
        let help_preview = format!(
            "--bind=?:change-preview({} {{}} HELP)+change-preview-window(right:50%:wrap)",
            preview_script.path().display()
        );

        let mut cmd = Command::new("fzf");
        if !self.backend.is_inside() || !self.force_no_popup {
            cmd.arg("--height=40%");
        }
        let mut child = cmd.args(&[
                "--border",
                &format!("--prompt={}: ", title),
                "--ansi",
                "--reverse",
                "--expect=ctrl-x,ctrl-r,ctrl-s,ctrl-n,ctrl-p",
                &preview,
                &preview_window,
                &toggle_preview,
                &help_preview,
                "--bind=ctrl-d:preview-page-down",
                "--bind=ctrl-u:preview-page-up",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;

        // Discover only after fzf owns the terminal. fzf keeps reading this
        // pipe while it renders, so candidates appear as soon as discovery
        // completes instead of leaving the Rex floating terminal blank.
        let sessions = self.plugin_manager.discover_all_sessions(context).await?;

        // Keep the input pipe open: active local sessions become usable before
        // configured Rex remotes finish their network requests. Remote runtime
        // sessions belong with other active sessions, ahead of inactive project
        // templates and scratch entries.
        if let Some(stdin) = child.stdin.take() {
            let mut stdin = tokio::io::BufWriter::new(stdin);
            let (active_sessions, inactive_sessions): (Vec<_>, Vec<_>) = sessions.iter()
                .partition(|session| session.priority <= 10);
            for session in active_sessions {
                let formatted = session.format_for_display();
                stdin.write_all(formatted.as_bytes()).await?;
                stdin.write_all(b"\n").await?;
            }
            stdin.flush().await?;

            let cached_remote_sessions = self.backend.cached_remote_sessions();
            let remote_sessions = if cached_remote_sessions.is_empty() {
                self.backend.get_remote_sessions().await?
            } else {
                self.backend.refresh_remote_sessions_in_background();
                cached_remote_sessions
            };
            context.add_remote_sessions(remote_sessions.clone());
            for remote in remote_sessions {
                let item = SessionItem::new(
                    remote.name,
                    "active".to_string(),
                    10,
                    SessionMetadata::new("active".to_string()).with_exists(true),
                );
                let formatted = item.format_for_display();
                stdin.write_all(formatted.as_bytes()).await?;
                stdin.write_all(b"\n").await?;
            }
            for session in inactive_sessions {
                let formatted = session.format_for_display();
                stdin.write_all(formatted.as_bytes()).await?;
                stdin.write_all(b"\n").await?;
            }
            stdin.flush().await?;
        }

        let output = child.wait_with_output().await?;

        if !output.status.success() {
            return Ok(FzfResult {
                key: None,
                selection: None,
            });
        }

        let result = String::from_utf8_lossy(&output.stdout);
        self.parse_fzf_result(&result)
    }

    async fn create_preview_script(&self, script_file: &NamedTempFile, _context: &SessionContext) -> Result<()> {
        // Get the path to the current Rust binary
        let current_exe = std::env::current_exe()?.display().to_string();

        let script_content = format!(r#"#!/bin/bash
selection="$1"
mode="$2"

# Extract session name from formatted display
session_name=$(echo "$selection" | sed -E 's/^[^●→○󱗽★]*[●→○󱗽★][^[:space:]]* ([^[:space:]]+).*/\1/')

case "$mode" in
    "HELP")
        # Call the Rust binary for colored help
        "{}" --help-preview 2>/dev/null || echo "Help unavailable"
        ;;
    *)
        # Call back to the Rust binary for preview generation
        "{}" --generate-preview "$session_name" "$selection" 2>/dev/null || echo "Preview unavailable for: $session_name"
        ;;
esac
"#, current_exe, current_exe);

        use std::os::unix::fs::PermissionsExt;
        tokio::fs::write(script_file.path(), script_content).await?;
        tokio::fs::set_permissions(script_file.path(), std::fs::Permissions::from_mode(0o755)).await?;
        Ok(())
    }

    async fn build_title(&self) -> Result<String> {
        let mut title = "Select session (?: help)".to_string();

        // Check for missing dependencies and add to title
        let missing_deps = self.check_missing_dependencies().await;
        if !missing_deps.is_empty() {
            title.push_str(&format!(" [missing {} dependencies]", missing_deps.len()));
        }

        Ok(title)
    }

    async fn check_missing_dependencies(&self) -> Vec<String> {
        let mut missing = Vec::new();
        let common_deps = if self.backend.kind() == BackendKind::Tmux { vec!["tmuxinator", "git"] } else { vec!["git"] };

        for dep in &common_deps {
            if !self.command_exists(dep).await {
                missing.push(dep.to_string());
            }
        }

        missing
    }

    async fn command_exists(&self, command: &str) -> bool {
        Command::new("which")
            .arg(command)
            .output()
            .await
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    fn parse_fzf_result(&self, result: &str) -> Result<FzfResult> {
        let lines: Vec<&str> = result.trim().lines().collect();

        if lines.is_empty() {
            return Ok(FzfResult {
                key: None,
                selection: None,
            });
        }

        if lines.len() == 1 {
            // Only selection, no key pressed
            Ok(FzfResult {
                key: None,
                selection: Some(lines[0].to_string()),
            })
        } else if lines.len() >= 2 {
            // Key and selection
            Ok(FzfResult {
                key: Some(lines[0].to_string()),
                selection: Some(lines[1].to_string()),
            })
        } else {
            Ok(FzfResult {
                key: None,
                selection: None,
            })
        }
    }

    pub fn extract_session_name(&self, formatted_selection: &str) -> String {
        // Rows have an ANSI-coloured icon followed by the complete name. Keep
        // trailing remote identity intact so that a same-named local session
        // cannot be selected by mistake.
        let plain = regex::Regex::new(r"\x1b\[[0-9;]*m")
            .expect("valid ANSI colour regex")
            .replace_all(formatted_selection, "");
        let name = plain.split_once(char::is_whitespace)
            .map(|(_, name)| name.trim())
            .unwrap_or(plain.trim());
        if name.contains(" (remote:") {
            return name.to_string();
        }
        for suffix in [" (tmuxinator)", " (worktree)"] {
            if let Some(name) = name.strip_suffix(suffix) {
                return name.to_string();
            }
        }
        name.to_string()
    }

    pub async fn switch_to_session(&self, session_name: &str, context: &SessionContext) -> Result<()> {
        self.plugin_manager.switch_to_session(session_name, context).await
    }

    pub async fn kill_session(&self, session_name: &str, context: &SessionContext) -> Result<()> {
        self.plugin_manager.kill_session(session_name, context).await
    }

    pub async fn start_session(&self, session_name: &str, context: &SessionContext) -> Result<()> {
        self.plugin_manager.start_session(session_name, context).await
    }

    pub async fn create_new_session(&self, _context: &SessionContext) -> Result<()> {
        // Prompt for new session name using fzf
        let prompt_result = self.prompt_for_session_name().await?;
        if let Some(session_name) = prompt_result {
            // Create the new session
            self.backend.new_session(&session_name, None).await?;
        }
        Ok(())
    }

    async fn prompt_for_session_name(&self) -> Result<Option<String>> {
        if self.backend.kind() == BackendKind::Tmux && self.backend.is_inside() {
            // Use tmux command-prompt for input
            self.tmux_prompt("New session name:", "new-session -d -s '%%'").await
        } else {
            // Use read command for non-tmux environments
            self.shell_prompt("Enter new session name").await
        }
    }

    pub async fn rename_session(&self, old_session_name: &str, _context: &SessionContext) -> Result<()> {
        // Prompt for new session name using fzf
        let prompt_result = self.prompt_for_rename(old_session_name).await?;
        if let Some(new_session_name) = prompt_result {
            // Rename the session
            self.backend.rename_session(old_session_name, &new_session_name).await?;
        }
        Ok(())
    }

    async fn prompt_for_rename(&self, current_name: &str) -> Result<Option<String>> {
        if self.backend.kind() == BackendKind::Tmux && self.backend.is_inside() {
            // Use tmux command-prompt for input with current name as default
            self.tmux_prompt_with_default(&format!("Rename '{}' to:", current_name), &format!("rename-session -t '{}' '{{}}'", current_name), current_name).await
        } else {
            // Use read command for non-tmux environments
            self.shell_prompt(&format!("Rename '{}' to", current_name)).await
        }
    }

    async fn tmux_prompt(&self, prompt: &str, _command_template: &str) -> Result<Option<String>> {
        // Use tmux display-popup with a simple input method
        self.tmux_popup_prompt(prompt, None).await
    }

    async fn tmux_prompt_with_default(&self, prompt: &str, _command_template: &str, default: &str) -> Result<Option<String>> {
        // Use tmux display-popup with default value
        self.tmux_popup_prompt(prompt, Some(default)).await
    }

    async fn tmux_popup_prompt(&self, prompt: &str, _default: Option<&str>) -> Result<Option<String>> {
        use std::process::Stdio;
        use tokio::process::Command;
        use tempfile::NamedTempFile;

        // Create a temporary file to store the result
        let result_file = NamedTempFile::new()?;
        let result_path = result_file.path().to_string_lossy();

        // Use tmux command-prompt instead of popup for better input handling
        let tmux_command = format!(
            "run-shell 'echo \"%%\" > \"{}\"'",
            result_path
        );

        let mut tmux_cmd = Command::new("tmux");
        tmux_cmd
            .arg("command-prompt")
            .arg("-p")
            .arg(&format!("{}: ", prompt))
            .arg(&tmux_command)
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let output = tmux_cmd.output().await?;

        // Small delay to allow file write to complete
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        // Read the result from the temporary file
        if output.status.success() {
            if let Ok(result) = std::fs::read_to_string(result_path.as_ref()) {
                let input = result.trim();
                if !input.is_empty() {
                    return Ok(Some(input.to_string()));
                }
            }
        }

        Ok(None)
    }

    async fn shell_prompt(&self, prompt: &str) -> Result<Option<String>> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        use std::fs::OpenOptions;

        // Try to open the controlling terminal directly
        if let Ok(mut tty) = OpenOptions::new().read(true).write(true).open("/dev/tty") {
            // Write prompt to tty
            writeln!(tty, "{}: ", prompt).ok();
            tty.flush().ok();

            // Use /dev/tty for both input and output to bypass stdio redirection
            let mut cmd = Command::new("bash");
            cmd.arg("-c")
               .arg("read input < /dev/tty && echo $input")
               .stdout(Stdio::piped());

            if let Ok(output) = cmd.output() {
                if output.status.success() {
                    let result = String::from_utf8_lossy(&output.stdout);
                    let input = result.trim();
                    if !input.is_empty() {
                        return Ok(Some(input.to_string()));
                    }
                }
            }
        }

        Ok(None)
    }
}
