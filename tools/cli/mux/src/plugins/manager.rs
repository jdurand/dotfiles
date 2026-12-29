use anyhow::{anyhow, Result};
use libloading::{Library, Symbol};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tokio::task::JoinSet;

use crate::core::backend::SessionBackend;
use crate::core::command::command_exists;
use crate::core::session::{SessionContext, SessionItem};
use crate::core::tmux::TmuxClient;
use crate::plugins::{
    active::ActivePlugin, recent::RecentPlugin, scratch::ScratchPlugin,
    tmuxinator::TmuxinatorPlugin, worktree::WorktreePlugin, DynamicPlugin, PluginFactory,
    SessionPlugin,
};

struct LoadedPlugin {
    // Drop the plugin before the library so plugin destructors still run in loaded code.
    plugin: Box<dyn DynamicPlugin>,
    _library: Library,
}

impl LoadedPlugin {
    fn plugin(&self) -> &dyn DynamicPlugin {
        self.plugin.as_ref()
    }
}

pub struct PluginManager {
    builtin_plugins: Vec<Arc<dyn SessionPlugin>>,
    dynamic_plugins: Vec<Arc<LoadedPlugin>>,
}

impl PluginManager {
    pub fn new() -> Self {
        Self::with_backend(Arc::new(TmuxClient::new()))
    }
}

impl Default for PluginManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginManager {
    pub fn with_backend(backend: Arc<dyn SessionBackend>) -> Self {
        let builtin_plugins: Vec<Arc<dyn SessionPlugin>> = vec![
            Arc::new(RecentPlugin::new(backend.clone())),
            Arc::new(WorktreePlugin::new(backend.clone())),
            Arc::new(ActivePlugin::new(backend.clone())),
            Arc::new(TmuxinatorPlugin::new(backend.clone())),
            Arc::new(ScratchPlugin::new(backend)),
        ];

        Self {
            builtin_plugins,
            dynamic_plugins: Vec::new(),
        }
    }

    pub async fn load_dynamic_plugins(&mut self, plugin_dir: &Path) -> Result<()> {
        if !plugin_dir.exists() {
            return Ok(());
        }

        let mut entries = tokio::fs::read_dir(plugin_dir).await?;
        let mut loaded_plugins = Vec::new();

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if let Some(extension) = path.extension() {
                let ext_str = extension.to_str().unwrap_or("");
                if !matches!(ext_str, "so" | "dylib" | "dll") {
                    continue;
                }
            } else {
                continue;
            }

            match self.load_plugin_from_path(&path).await {
                Ok((plugin, lib)) => {
                    loaded_plugins.push(Arc::new(LoadedPlugin {
                        plugin,
                        _library: lib,
                    }));
                }
                Err(e) => {
                    eprintln!("Failed to load plugin {}: {}", path.display(), e);
                }
            }
        }

        self.dynamic_plugins = loaded_plugins;
        Ok(())
    }

    async fn load_plugin_from_path(
        &self,
        path: &Path,
    ) -> Result<(Box<dyn DynamicPlugin>, Library)> {
        unsafe {
            let lib = Library::new(path)?;
            let factory: Symbol<PluginFactory> = lib.get(b"create_plugin")?;
            let plugin = factory();
            Ok((plugin, lib))
        }
    }

    pub async fn discover_all_sessions(
        &self,
        context: &SessionContext,
    ) -> Result<Vec<SessionItem>> {
        let mut collected = Vec::new();
        self.discover_streaming(context, |sessions| collected.extend(sessions))
            .await;
        Ok(finalize_sessions(collected))
    }

    pub async fn discover_streaming<F>(&self, context: &SessionContext, mut on_batch: F)
    where
        F: FnMut(Vec<SessionItem>),
    {
        let mut tasks = JoinSet::new();
        for plugin in &self.builtin_plugins {
            if !plugin_dependencies_met(plugin.as_ref()) {
                continue;
            }
            let plugin = plugin.clone();
            let context = context.clone();
            tasks.spawn(async move { plugin.discover(&context).await.unwrap_or_default() });
        }
        for plugin in &self.dynamic_plugins {
            if !plugin_dependencies_met(plugin.plugin()) {
                continue;
            }
            let plugin = plugin.clone();
            let context = context.clone();
            tasks
                .spawn(async move { plugin.plugin().discover(&context).await.unwrap_or_default() });
        }

        while let Some(result) = tasks.join_next().await {
            if let Ok(sessions) = result {
                if !sessions.is_empty() {
                    on_batch(sessions);
                }
            }
        }
    }

    pub async fn find_plugin_for_session(
        &self,
        session_name: &str,
        context: &SessionContext,
    ) -> Option<&dyn SessionPlugin> {
        for plugin in &self.builtin_plugins {
            if plugin.can_handle(session_name, context).await {
                return Some(plugin.as_ref());
            }
        }
        for plugin in &self.dynamic_plugins {
            if plugin.plugin().can_handle(session_name, context).await {
                return Some(plugin.plugin());
            }
        }
        None
    }

    pub async fn switch_to_session(
        &self,
        session_name: &str,
        context: &SessionContext,
    ) -> Result<()> {
        if let Some(plugin) = self.find_plugin_for_session(session_name, context).await {
            let metadata = plugin.resolve(session_name, context).await?;
            plugin.switch(session_name, &metadata).await
        } else {
            Err(anyhow!("No plugin found for session: {}", session_name))
        }
    }

    pub async fn preview_session(
        &self,
        session_name: &str,
        context: &SessionContext,
    ) -> Result<String> {
        if let Some(plugin) = self.find_plugin_for_session(session_name, context).await {
            let metadata = plugin.resolve(session_name, context).await?;
            plugin.preview(session_name, &metadata).await
        } else {
            Ok(format!(
                "No preview available for session: {}",
                session_name
            ))
        }
    }

    pub async fn kill_session(&self, session_name: &str, context: &SessionContext) -> Result<()> {
        if let Some(plugin) = self.find_plugin_for_session(session_name, context).await {
            plugin.kill(session_name, context).await
        } else {
            Err(anyhow!("No plugin found for session: {}", session_name))
        }
    }

    pub async fn start_session(&self, session_name: &str, context: &SessionContext) -> Result<()> {
        if let Some(plugin) = self.find_plugin_for_session(session_name, context).await {
            let metadata = plugin.resolve(session_name, context).await?;
            plugin.start(session_name, &metadata).await
        } else {
            Err(anyhow!("No plugin found for session: {}", session_name))
        }
    }

    pub fn list_plugins(&self) -> Vec<(&str, &str, u32)> {
        let mut plugins = Vec::new();
        for plugin in &self.builtin_plugins {
            plugins.push((plugin.name(), plugin.description(), plugin.priority()));
        }
        for plugin in &self.dynamic_plugins {
            let plugin = plugin.plugin();
            plugins.push((plugin.name(), plugin.description(), plugin.priority()));
        }
        plugins.sort_by_key(|&(_, _, priority)| priority);
        plugins
    }

    #[allow(dead_code)]
    pub fn get_all_help_text(&self) -> Vec<String> {
        let mut help_lines = Vec::new();
        for plugin in &self.builtin_plugins {
            help_lines.extend(plugin.get_help_text());
        }
        for plugin in &self.dynamic_plugins {
            help_lines.extend(plugin.plugin().get_help_text());
        }
        help_lines
    }
}

fn plugin_dependencies_met(plugin: &dyn SessionPlugin) -> bool {
    plugin.dependencies().iter().all(|dep| command_exists(dep))
}

fn finalize_sessions(sessions: Vec<SessionItem>) -> Vec<SessionItem> {
    let mut session_names = HashMap::new();
    let mut all_sessions = Vec::new();
    for session in sessions {
        if let Some(existing) = session_names.get(&session.name) {
            if session.priority < *existing {
                session_names.insert(session.name.clone(), session.priority);
                all_sessions.retain(|s: &SessionItem| s.name != session.name);
                all_sessions.push(session);
            }
        } else {
            session_names.insert(session.name.clone(), session.priority);
            all_sessions.push(session);
        }
    }
    all_sessions.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| b.timestamp.cmp(&a.timestamp))
    });
    all_sessions
}
