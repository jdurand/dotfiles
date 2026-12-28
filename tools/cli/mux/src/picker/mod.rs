pub mod matcher;
pub mod preview;
pub mod render;
pub mod state;

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::mpsc;

use crate::config::Config;
use crate::core::backend::SessionBackend;
use crate::core::session::{SessionContext, SessionItem, SessionMetadata};
use crate::picker::preview::{summarize_preview, PreviewCache};
use crate::picker::state::{InputMode, PickerState};
use crate::plugins::PluginManager;

enum PickerEvent {
    Input(Event),
    Sessions(Vec<SessionItem>),
    Replace(Vec<SessionItem>),
    Remotes(Vec<SessionItem>),
    Loaded,
    Preview { name: String, text: String },
    Context(SessionContext),
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(std::io::stdout(), LeaveAlternateScreen);
    }
}

pub async fn run(
    config: &mut Config,
    plugin_manager: Arc<PluginManager>,
    backend: Arc<dyn SessionBackend>,
) -> Result<()> {
    enable_raw_mode()?;
    execute!(std::io::stdout(), EnterAlternateScreen)?;
    let _guard = TerminalGuard;
    let mut terminal = Terminal::new(CrosstermBackend::new(std::io::stdout()))?;

    let mut state = PickerState::new(config.preview_enabled);
    let backend_label = backend.kind().as_str().to_string();
    let mut preview_text = String::from("select a session");
    let mut cache = PreviewCache::new();
    let started = Instant::now();

    terminal.draw(|frame| render::draw(frame, &state, &preview_text, &backend_label))?;
    write_timing(started.elapsed().as_secs_f64() * 1000.0);

    let (tx, mut rx) = mpsc::unbounded_channel();
    spawn_input_thread(tx.clone());
    spawn_discovery(plugin_manager.clone(), backend.clone(), tx.clone());

    let mut context = SessionContext::new();
    let mut preview_deadline: Option<Instant> = None;
    let mut preview_target: Option<String> = None;
    let mut dirty = true;

    loop {
        if dirty {
            terminal.draw(|frame| render::draw(frame, &state, &preview_text, &backend_label))?;
            dirty = false;
        }

        let timeout = preview_deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(Duration::from_millis(50));

        tokio::select! {
            maybe_event = rx.recv() => {
                let Some(event) = maybe_event else { break; };
                match event {
                    PickerEvent::Input(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                        if handle_key(
                            key,
                            &mut state,
                            &plugin_manager,
                            &backend,
                            &mut context,
                            &mut cache,
                            &tx,
                        ).await? {
                            break;
                        }
                        schedule_preview(&state, &mut preview_deadline, &mut preview_target, &mut preview_text, &cache);
                        dirty = true;
                    }
                    PickerEvent::Input(Event::Resize(_, _)) => dirty = true,
                    PickerEvent::Input(_) => {}
                    PickerEvent::Context(next) => {
                        context = next;
                    }
                    PickerEvent::Sessions(sessions) => {
                        state.merge_sessions(sessions);
                        schedule_preview(&state, &mut preview_deadline, &mut preview_target, &mut preview_text, &cache);
                        dirty = true;
                    }
                    PickerEvent::Replace(sessions) => {
                        state.replace_sessions(sessions);
                        schedule_preview(&state, &mut preview_deadline, &mut preview_target, &mut preview_text, &cache);
                        dirty = true;
                    }
                    PickerEvent::Remotes(sessions) => {
                        context.add_remote_sessions(
                            sessions.iter().map(|item| crate::core::session::TmuxSession {
                                id: item.name.clone(),
                                name: item.name.clone(),
                                last_attached: item.timestamp,
                                windows: 0,
                                attached: false,
                                current_path: item.metadata.path.clone(),
                            }).collect()
                        );
                        state.merge_sessions(sessions);
                        dirty = true;
                    }
                    PickerEvent::Loaded => {
                        state.loading = false;
                        dirty = true;
                    }
                    PickerEvent::Preview { name, text } => {
                        cache.insert(name.clone(), text.clone());
                        if state.selected_item().map(|item| item.name.as_str()) == Some(name.as_str()) {
                            preview_text = text;
                            dirty = true;
                        }
                    }
                }
            }
            _ = tokio::time::sleep(timeout) => {
                if preview_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                    preview_deadline = None;
                    if let Some(name) = preview_target.clone() {
                        if let Some(cached) = cache.get(&name) {
                            preview_text = cached.to_string();
                            dirty = true;
                        } else if let Some(item) = state.items.iter().find(|item| item.name == name).cloned() {
                            spawn_preview(plugin_manager.clone(), context.clone(), item, tx.clone());
                            preview_text = format!("{name}\nloading preview…");
                            dirty = true;
                        }
                    }
                }
            }
        }
    }

    if config.preview_enabled != state.preview_enabled {
        config.preview_enabled = state.preview_enabled;
        config.save().await?;
    }
    Ok(())
}

fn spawn_input_thread(tx: mpsc::UnboundedSender<PickerEvent>) {
    std::thread::spawn(move || loop {
        match event::poll(Duration::from_millis(100)) {
            Ok(true) => {
                if let Ok(event) = event::read() {
                    if tx.send(PickerEvent::Input(event)).is_err() {
                        break;
                    }
                }
            }
            Ok(false) => {
                if tx.is_closed() {
                    break;
                }
            }
            Err(_) => break,
        }
    });
}

fn spawn_discovery(
    plugin_manager: Arc<PluginManager>,
    backend: Arc<dyn SessionBackend>,
    tx: mpsc::UnboundedSender<PickerEvent>,
) {
    tokio::spawn(async move {
        let context = match backend.get_session_context().await {
            Ok(context) => context,
            Err(_) => {
                let _ = tx.send(PickerEvent::Loaded);
                return;
            }
        };
        let _ = tx.send(PickerEvent::Context(context.clone()));

        let cached_remotes = backend.cached_remote_sessions();
        if !cached_remotes.is_empty() {
            let _ = tx.send(PickerEvent::Remotes(remote_items(cached_remotes)));
            backend.refresh_remote_sessions_in_background();
        }

        plugin_manager
            .discover_streaming(&context, |sessions| {
                let _ = tx.send(PickerEvent::Sessions(sessions));
            })
            .await;

        if let Ok(remotes) = backend.get_remote_sessions().await {
            if !remotes.is_empty() {
                let _ = tx.send(PickerEvent::Remotes(remote_items(remotes)));
            }
        }

        let _ = tx.send(PickerEvent::Loaded);
    });
}

fn remote_items(sessions: Vec<crate::core::session::TmuxSession>) -> Vec<SessionItem> {
    sessions
        .into_iter()
        .map(|remote| {
            SessionItem::new(
                remote.name,
                "active".to_string(),
                10,
                SessionMetadata::new("active".to_string()).with_exists(true),
            )
            .with_timestamp(remote.last_attached)
        })
        .collect()
}

fn spawn_preview(
    plugin_manager: Arc<PluginManager>,
    context: SessionContext,
    item: SessionItem,
    tx: mpsc::UnboundedSender<PickerEvent>,
) {
    tokio::spawn(async move {
        let raw = if item.is_current {
            "current session".to_string()
        } else {
            plugin_manager
                .preview_session(&item.name, &context)
                .await
                .unwrap_or_else(|_| format!("preview unavailable for {}", item.name))
        };
        let text = summarize_preview(&item, &raw);
        let _ = tx.send(PickerEvent::Preview {
            name: item.name,
            text,
        });
    });
}

fn schedule_preview(
    state: &PickerState,
    deadline: &mut Option<Instant>,
    target: &mut Option<String>,
    preview_text: &mut String,
    cache: &PreviewCache,
) {
    if !state.preview_enabled {
        *preview_text = String::new();
        *deadline = None;
        *target = None;
        return;
    }
    let Some(item) = state.selected_item() else {
        *preview_text = if state.loading {
            "finding sessions…".into()
        } else {
            "no session selected".into()
        };
        *deadline = None;
        *target = None;
        return;
    };
    *target = Some(item.name.clone());
    if let Some(cached) = cache.get(&item.name) {
        *preview_text = cached.to_string();
        *deadline = None;
    } else {
        *preview_text = format!("{}\nloading preview…", item.name);
        *deadline = Some(Instant::now() + Duration::from_millis(60));
    }
}

async fn handle_key(
    key: KeyEvent,
    state: &mut PickerState,
    plugin_manager: &PluginManager,
    backend: &Arc<dyn SessionBackend>,
    context: &mut SessionContext,
    cache: &mut PreviewCache,
    tx: &mpsc::UnboundedSender<PickerEvent>,
) -> Result<bool> {
    if state.help_visible {
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Enter) {
            state.help_visible = false;
        }
        return Ok(false);
    }

    match state.mode {
        InputMode::NewSession | InputMode::Rename => {
            return handle_prompt_key(key, state, plugin_manager, backend, context, cache, tx)
                .await;
        }
        InputMode::ConfirmKill => {
            match key.code {
                KeyCode::Enter => {
                    if let Some(name) = state.pending_name.take() {
                        if let Err(error) = plugin_manager.kill_session(&name, context).await {
                            state.status = Some(format!("kill failed: {error}"));
                        } else {
                            cache.invalidate(&name);
                            refresh(plugin_manager, backend, context, tx).await;
                        }
                    }
                    state.mode = InputMode::Search;
                }
                KeyCode::Esc => {
                    state.pending_name = None;
                    state.mode = InputMode::Search;
                }
                _ => {}
            }
            return Ok(false);
        }
        InputMode::Search => {}
    }

    match key.code {
        KeyCode::Esc => return Ok(true),
        KeyCode::Enter => {
            if let Some(item) = state.selected_item().cloned() {
                plugin_manager
                    .switch_to_session(&item.name, context)
                    .await?;
                return Ok(true);
            }
        }
        KeyCode::Char('k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.move_selection(-1);
        }
        KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.move_selection(1);
        }
        KeyCode::Up => state.move_selection(-1),
        KeyCode::Down => state.move_selection(1),
        KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.toggle_preview();
        }
        KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(item) = state.selected_item() {
                if item.is_current {
                    state.status = Some("cannot kill the current session".into());
                } else {
                    state.pending_name = Some(item.name.clone());
                    state.mode = InputMode::ConfirmKill;
                }
            }
        }
        KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(name) = state.selected_item().map(|item| item.name.clone()) {
                state.prompt = name.clone();
                state.pending_name = Some(name);
                state.mode = InputMode::Rename;
            }
        }
        KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.prompt.clear();
            state.mode = InputMode::NewSession;
        }
        KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(item) = state.selected_item().cloned() {
                match plugin_manager.start_session(&item.name, context).await {
                    Ok(()) => {
                        state.status = Some(format!("started {}", item.name));
                        refresh(plugin_manager, backend, context, tx).await;
                    }
                    Err(error) => state.status = Some(format!("start failed: {error}")),
                }
            }
        }
        KeyCode::Char('?') => state.toggle_help(),
        KeyCode::Backspace => state.pop_query_char(),
        KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.status = None;
            state.push_query_char(ch);
        }
        _ => {}
    }
    Ok(false)
}

async fn handle_prompt_key(
    key: KeyEvent,
    state: &mut PickerState,
    plugin_manager: &PluginManager,
    backend: &Arc<dyn SessionBackend>,
    context: &mut SessionContext,
    cache: &mut PreviewCache,
    tx: &mpsc::UnboundedSender<PickerEvent>,
) -> Result<bool> {
    match key.code {
        KeyCode::Esc => {
            state.mode = InputMode::Search;
            state.prompt.clear();
            state.pending_name = None;
        }
        KeyCode::Enter => {
            let value = state.prompt.trim().to_string();
            if !value.is_empty() {
                match state.mode {
                    InputMode::NewSession => {
                        if let Err(error) = backend.new_session(&value, None).await {
                            state.status = Some(format!("create failed: {error}"));
                        } else {
                            refresh(plugin_manager, backend, context, tx).await;
                        }
                    }
                    InputMode::Rename => {
                        if let Some(old) = state.pending_name.take() {
                            if let Err(error) = backend.rename_session(&old, &value).await {
                                state.status = Some(format!("rename failed: {error}"));
                            } else {
                                cache.invalidate(&old);
                                refresh(plugin_manager, backend, context, tx).await;
                            }
                        }
                    }
                    _ => {}
                }
            }
            state.mode = InputMode::Search;
            state.prompt.clear();
        }
        KeyCode::Backspace => {
            state.prompt.pop();
        }
        KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.prompt.push(ch);
        }
        _ => {}
    }
    Ok(false)
}

async fn refresh(
    plugin_manager: &PluginManager,
    backend: &Arc<dyn SessionBackend>,
    context: &mut SessionContext,
    tx: &mpsc::UnboundedSender<PickerEvent>,
) {
    if let Ok(next) = backend.get_session_context().await {
        *context = next.clone();
        let _ = tx.send(PickerEvent::Context(next.clone()));
        if let Ok(sessions) = plugin_manager.discover_all_sessions(&next).await {
            let _ = tx.send(PickerEvent::Replace(sessions));
        }
    }
}

fn write_timing(first_paint_ms: f64) {
    if let Ok(path) = std::env::var("MUX_TIMING_FILE") {
        let _ = std::fs::write(path, format!("first_paint_ms={first_paint_ms:.3}\n"));
    }
}
