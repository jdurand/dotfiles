use anyhow::Result;
use clap::{Arg, Command};
use std::sync::Arc;

mod config;
mod core;
mod picker;
mod plugins;
mod update;

use config::Config;
use core::{
    backend::SessionBackend, command::command_exists, mock::MockBackend, rex::RexClient,
    tmux::TmuxClient,
};
use plugins::PluginManager;

#[tokio::main]
async fn main() -> Result<()> {
    let argv: Vec<String> = std::env::args().collect();
    if let Some(parsed) = update::parse_update(&argv) {
        match parsed {
            Ok(update::UpdateCommand::Help) => {
                println!("{}", update::help_text());
                std::process::exit(0);
            }
            Ok(update::UpdateCommand::Run(req)) => std::process::exit(update::run_update(req)),
            Err(msg) => {
                eprintln!("{msg}");
                std::process::exit(2);
            }
        }
    }

    let matches = Command::new(update::invoked_name())
        .version(env!("CARGO_PKG_VERSION"))
        .author("Jim Durand <hello@jdurand.com>")
        .about("High-performance tmux and Rex session manager")
        .arg(
            Arg::new("backend")
                .long("backend")
                .value_parser(["auto", "tmux", "rex", "mock"])
                .default_value("auto")
                .help("Session backend to use (default: auto)"),
        )
        .arg(
            Arg::new("doctor")
                .long("doctor")
                .help("Check plugin health and dependencies")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            Arg::new("info")
                .long("info")
                .help("Show session info and troubleshooting")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            Arg::new("no-popup")
                .long("no-popup")
                .help("Draw the picker in the current terminal instead of a tmux popup")
                .action(clap::ArgAction::SetTrue),
        )
        .arg(
            Arg::new("rex-snapshot")
                .long("rex-snapshot")
                .help("JSON snapshot of local Rex sessions, captured on the client")
                .value_name("JSON"),
        )
        .arg(
            Arg::new("no-icons")
                .long("no-icons")
                .help("Use ASCII fallbacks instead of Nerd Font icons")
                .action(clap::ArgAction::SetTrue),
        )
        .get_matches();

    let mut config = Config::load().await?;
    let requested_backend = matches
        .get_one::<String>("backend")
        .map(String::as_str)
        .unwrap_or("auto");
    let requested_backend = if requested_backend == "auto" {
        config.default_backend.as_deref().unwrap_or("auto")
    } else {
        requested_backend
    };
    let backend: Arc<dyn SessionBackend> = match requested_backend {
        "tmux" => Arc::new(TmuxClient::new()),
        "rex" => Arc::new(
            RexClient::new()
                .with_remotes(config.rex_remotes.clone())
                .with_origin_server(config.rex_origin_server.clone())
                .with_snapshot(
                    matches
                        .get_one::<String>("rex-snapshot")
                        .map(String::as_str),
                ),
        ),
        "mock" => Arc::new(MockBackend::demo()),
        _ if RexClient::new().is_inside() => Arc::new(
            RexClient::new()
                .with_remotes(config.rex_remotes.clone())
                .with_origin_server(config.rex_origin_server.clone())
                .with_snapshot(
                    matches
                        .get_one::<String>("rex-snapshot")
                        .map(String::as_str),
                ),
        ),
        _ => Arc::new(TmuxClient::new()),
    };

    if matches.get_flag("doctor") || matches.get_flag("info") {
        let mut plugin_manager = PluginManager::with_backend(backend.clone());
        let plugin_dir = config.get_plugin_dir();
        if let Err(e) = plugin_manager.load_dynamic_plugins(&plugin_dir).await {
            eprintln!("Warning: Failed to load dynamic plugins: {}", e);
        }
        let result = if matches.get_flag("doctor") {
            doctor_command(&plugin_manager, backend.as_ref()).await
        } else {
            info_command(
                &plugin_manager,
                backend.as_ref(),
                matches
                    .get_one::<String>("rex-snapshot")
                    .map(String::as_str),
            )
            .await
        };
        update::print_cached_notice();
        return result;
    }

    let force_no_popup = matches.get_flag("no-popup");
    if backend.kind() == core::backend::BackendKind::Tmux && backend.is_inside() && !force_no_popup
    {
        let result = show_tmux_popup(&matches);
        // The popup child runs the picker with `--no-popup` and owns update UI.
        return result;
    }

    let mut plugin_manager = PluginManager::with_backend(backend.clone());
    let plugin_dir = config.get_plugin_dir();
    if let Err(e) = plugin_manager.load_dynamic_plugins(&plugin_dir).await {
        eprintln!("Warning: Failed to load dynamic plugins: {}", e);
    }

    let icons =
        picker::icons::Icons::resolve(config.ui_settings.icons, matches.get_flag("no-icons"));
    let result = picker::run(&mut config, Arc::new(plugin_manager), backend, icons).await;
    update::print_pending_notice();
    result
}

fn show_tmux_popup(matches: &clap::ArgMatches) -> Result<()> {
    let exe = std::env::current_exe()?;
    let mut command = shell_quote(&exe.display().to_string());
    if let Some(backend) = matches.get_one::<String>("backend") {
        command.push_str(" --backend ");
        command.push_str(&shell_quote(backend));
    }
    if matches.get_flag("no-icons") {
        command.push_str(" --no-icons");
    }
    command.push_str(" --no-popup");
    std::process::Command::new("tmux")
        .args(["display-popup", "-E", "-w", "60%", "-h", "40%", &command])
        .status()?;
    Ok(())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

async fn doctor_command(
    plugin_manager: &PluginManager,
    backend: &dyn SessionBackend,
) -> Result<()> {
    println!(
        "{} doctor ({})",
        update::invoked_name(),
        backend.kind().as_str()
    );
    println!("==========================");
    println!("{}", update::version_line());
    println!();

    println!("Plugin Status:");
    println!("--------------");

    let plugins = plugin_manager.list_plugins();

    if plugins.is_empty() {
        println!("\x1b[0;31mNo plugins loaded\x1b[0m");
        return Ok(());
    }

    let mut error_count = 0;
    let all_dependencies = backend.dependencies();

    for (name, description, _priority) in &plugins {
        println!("\x1b[1;32m✓ {}\x1b[0m: {}", name, description);
    }

    println!();
    println!("System Dependencies:");
    println!("-------------------");

    for dep in &all_dependencies {
        if command_exists(dep) {
            println!("\x1b[1;32m✓ {}\x1b[0m: available", dep);
        } else {
            println!("\x1b[0;31m✗ {}\x1b[0m: not found", dep);
            error_count += 1;
        }
    }

    println!();
    println!("Summary:");
    println!("--------");
    println!("Plugins loaded: {}", plugins.len());

    if error_count == 0 {
        println!("\x1b[1;32mAll systems operational!\x1b[0m");
    } else {
        println!(
            "\x1b[0;31mFound {} issue(s) that may affect functionality\x1b[0m",
            error_count
        );
    }

    Ok(())
}

async fn info_command(
    plugin_manager: &PluginManager,
    backend: &dyn SessionBackend,
    rex_snapshot: Option<&str>,
) -> Result<()> {
    println!(
        "{} info ({})",
        update::invoked_name(),
        backend.kind().as_str()
    );
    println!("=========================");
    println!();

    println!("Build:");
    println!("------");
    println!("Version: {}", env!("CARGO_PKG_VERSION"));
    println!("Git: {}", option_env!("GIT_HASH").unwrap_or("unknown"));
    println!("Built: {}", option_env!("BUILD_TIME").unwrap_or("unknown"));
    println!(
        "Target: {}",
        option_env!("TARGET").unwrap_or(std::env::consts::ARCH)
    );
    println!("Command: {}", update::invoked_name());
    println!();

    println!("Environment:");
    println!("------------");

    let current_session = if backend.is_inside() {
        backend
            .get_session_context()
            .await?
            .current_session
            .unwrap_or_else(|| "NOT IN MULTIPLEXER".to_string())
    } else {
        "NOT IN MULTIPLEXER".to_string()
    };

    println!("Current session: {}", current_session);
    println!("Working directory: {}", std::env::current_dir()?.display());
    println!();

    if backend.kind() == core::backend::BackendKind::Rex {
        let client = RexClient::new()
            .with_remotes(Config::load().await?.rex_remotes)
            .with_snapshot(rex_snapshot);
        println!("{}", client.context_diagnostics().await);
        println!();
    }

    println!("Plugin loading:");
    println!("---------------");

    let plugins = plugin_manager.list_plugins();
    println!("Plugins loaded: {}", plugins.len());

    for (name, description, priority) in &plugins {
        println!("  ✓ {} (priority: {}) - {}", name, priority, description);
    }
    println!();

    println!("Session generation:");
    println!("------------------");

    let context = backend.get_session_context().await?;
    let sessions = plugin_manager.discover_all_sessions(&context).await?;

    println!("Session count: {}", sessions.len());

    let mut plugin_counts = std::collections::HashMap::new();
    for session in &sessions {
        *plugin_counts.entry(&session.plugin_name).or_insert(0) += 1;
    }

    for (plugin_name, count) in &plugin_counts {
        println!("{} sessions: {}", plugin_name, count);
    }
    println!();

    println!("Full session list:");
    for session in &sessions {
        println!("{}", session.format_for_display());
    }

    Ok(())
}
