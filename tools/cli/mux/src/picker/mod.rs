pub mod footer;
pub mod icons;
pub mod matcher;
pub mod preview;
pub mod render;
pub mod state;
pub mod theme;
pub mod update;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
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
use crate::picker::icons::Icons;
use crate::picker::preview::{
    build_preview, git_summary, loading_preview, PreviewCache, PreviewView,
};
use crate::picker::render::DrawCtx;
use crate::picker::state::{InputMode, PickerState};
use crate::picker::theme::Theme;
use crate::plugins::PluginManager;

enum PickerEvent {
    Input(Event),
    Sessions {
        generation: u64,
        sessions: Vec<SessionItem>,
    },
    Replace {
        generation: u64,
        sessions: Vec<SessionItem>,
    },
    Remotes {
        generation: u64,
        sessions: Vec<SessionItem>,
    },
    ReplaceRemotes {
        generation: u64,
        sessions: Vec<SessionItem>,
    },
    Failed {
        generation: u64,
        error: String,
    },
    Loaded {
        generation: u64,
    },
    Preview {
        name: String,
        generation: u64,
        view: PreviewView,
    },
    Context {
        generation: u64,
        context: SessionContext,
    },
    Update(UpdateMsg),
    SwitchFinished {
        generation: u64,
        result: Result<(), String>,
    },
}

enum UpdateMsg {
    Checked {
        manual: bool,
        result: Result<crate::update::LiveCheck, String>,
    },
    Installed {
        result: Result<String, String>,
    },
}

struct PickerRuntime<'a> {
    plugin_manager: &'a Arc<PluginManager>,
    backend: &'a Arc<dyn SessionBackend>,
    context: &'a mut SessionContext,
    cache: &'a mut PreviewCache,
    preview_inflight: &'a mut HashSet<String>,
    preview_generations: &'a mut HashMap<String, u64>,
    tx: &'a mpsc::UnboundedSender<PickerEvent>,
    discovery: &'a mut DiscoveryHandle,
    update_task: &'a mut Option<tokio::task::JoinHandle<()>>,
}

struct DiscoveryHandle {
    generation: Arc<AtomicU64>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl DiscoveryHandle {
    fn current(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn restart(
        &mut self,
        plugin_manager: Arc<PluginManager>,
        backend: Arc<dyn SessionBackend>,
        tx: mpsc::UnboundedSender<PickerEvent>,
        stream: bool,
    ) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.task = Some(if stream {
            spawn_discovery(
                plugin_manager,
                backend,
                tx,
                generation,
                self.generation.clone(),
            )
        } else {
            spawn_refresh(
                plugin_manager,
                backend,
                tx,
                generation,
                self.generation.clone(),
            )
        });
    }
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
    icons: Icons,
) -> Result<()> {
    enable_raw_mode()?;
    let _guard = TerminalGuard;
    execute!(std::io::stdout(), EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(std::io::stdout()))?;

    let mut state = PickerState::new(config.preview_enabled);
    state.update.load_cached();
    let backend_label = backend.kind().as_str().to_string();
    let theme = Theme::load();
    let mut preview_view = PreviewView {
        name: String::new(),
        plugin: String::new(),
        badge: String::new(),
        path: None,
        git: None,
        windows: Vec::new(),
        snapshot: Vec::new(),
    };
    let mut cache = PreviewCache::new();
    let mut preview_inflight = HashSet::new();
    let mut preview_generations = HashMap::new();
    let started = Instant::now();
    let draw_ctx = DrawCtx {
        theme: &theme,
        icons,
        backend: &backend_label,
    };

    terminal.draw(|frame| render::draw(frame, &state, &preview_view, &draw_ctx))?;
    write_timing(started.elapsed().as_secs_f64() * 1000.0);

    let (tx, mut rx) = mpsc::unbounded_channel();
    spawn_input_thread(tx.clone());
    let mut update_task: Option<tokio::task::JoinHandle<()>> = None;
    maybe_start_background_check(&mut state, &tx, &mut update_task);
    let mut discovery = DiscoveryHandle {
        generation: Arc::new(AtomicU64::new(0)),
        task: None,
    };
    discovery.restart(plugin_manager.clone(), backend.clone(), tx.clone(), true);

    let mut context = SessionContext::new();
    let mut preview_deadline: Option<Instant> = None;
    let mut preview_target: Option<String> = None;
    let mut dirty = true;
    let mut switch_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut switch_generation = 0u64;
    let mut switch_started: Option<Instant> = None;
    let mut switch_hold_until: Option<Instant> = None;

    loop {
        if dirty {
            terminal.draw(|frame| render::draw(frame, &state, &preview_view, &draw_ctx))?;
            dirty = false;
        }

        let timeout = if state.switching.is_some() {
            Duration::from_millis(90)
        } else {
            preview_deadline
                .map(|deadline| deadline.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_millis(50))
        };

        tokio::select! {
            maybe_event = rx.recv() => {
                let Some(event) = maybe_event else { break; };
                match event {
                    PickerEvent::Input(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                        match handle_key(
                            key,
                            &mut state,
                            PickerRuntime {
                                plugin_manager: &plugin_manager,
                                backend: &backend,
                                context: &mut context,
                                cache: &mut cache,
                                preview_inflight: &mut preview_inflight,
                                preview_generations: &mut preview_generations,
                                tx: &tx,
                                discovery: &mut discovery,
                                update_task: &mut update_task,
                            },
                        )
                        .await?
                        {
                            KeyOutcome::Exit => break,
                            KeyOutcome::Stay => {}
                            KeyOutcome::CancelSwitch => {
                                if let Some(task) = switch_task.take() {
                                    task.abort();
                                }
                                switch_generation = switch_generation.wrapping_add(1);
                                switch_started = None;
                                switch_hold_until = None;
                                state.switching = None;
                                state.status = None;
                            }
                            KeyOutcome::StartSwitch { name, host, handoff } => {
                                switch_generation = switch_generation.wrapping_add(1);
                                let generation = switch_generation;
                                switch_started = Some(Instant::now());
                                switch_hold_until = None;
                                state.status = None;
                                state.switching = Some(crate::picker::state::Switching {
                                    name: name.clone(),
                                    host,
                                });
                                let plugin_manager = plugin_manager.clone();
                                let context = context.clone();
                                let tx = tx.clone();
                                switch_task = Some(tokio::spawn(async move {
                                    let result = plugin_manager
                                        .switch_to_session(&name, &context)
                                        .await
                                        .map_err(|error| error.to_string());
                                    let _ = handoff;
                                    let _ = tx.send(PickerEvent::SwitchFinished { generation, result });
                                }));
                            }
                        }
                        schedule_preview(
                            &state,
                            &mut preview_deadline,
                            &mut preview_target,
                            &mut preview_view,
                            &cache,
                            &preview_inflight,
                        );
                        dirty = true;
                    }
                    PickerEvent::Input(Event::Resize(_, _)) => dirty = true,
                    PickerEvent::Input(_) => {}
                    PickerEvent::Context {
                        generation,
                        context: next,
                    } => {
                        if generation == discovery.current() {
                            context = next;
                        }
                    }
                    PickerEvent::Sessions {
                        generation,
                        sessions,
                    } => {
                        if generation == discovery.current() {
                            let before = preview_fingerprints(&state);
                            state.merge_sessions(sessions);
                            invalidate_changed_previews(
                                &before,
                                &state,
                                &mut cache,
                                &mut preview_inflight,
                                &mut preview_generations,
                            );
                            schedule_preview(
                                &state,
                                &mut preview_deadline,
                                &mut preview_target,
                                &mut preview_view,
                                &cache,
                                &preview_inflight,
                            );
                            dirty = true;
                        }
                    }
                    PickerEvent::Replace {
                        generation,
                        sessions,
                    } => {
                        if generation == discovery.current() {
                            let before = preview_fingerprints(&state);
                            state.replace_local_sessions(sessions);
                            invalidate_changed_previews(
                                &before,
                                &state,
                                &mut cache,
                                &mut preview_inflight,
                                &mut preview_generations,
                            );
                            schedule_preview(
                                &state,
                                &mut preview_deadline,
                                &mut preview_target,
                                &mut preview_view,
                                &cache,
                                &preview_inflight,
                            );
                            dirty = true;
                        }
                    }
                    PickerEvent::Remotes {
                        generation,
                        sessions,
                    } => {
                        if generation == discovery.current() {
                            add_remote_context(&mut context, &sessions);
                            let before = preview_fingerprints(&state);
                            state.merge_sessions(sessions);
                            invalidate_changed_previews(
                                &before,
                                &state,
                                &mut cache,
                                &mut preview_inflight,
                                &mut preview_generations,
                            );
                            schedule_preview(
                                &state,
                                &mut preview_deadline,
                                &mut preview_target,
                                &mut preview_view,
                                &cache,
                                &preview_inflight,
                            );
                            dirty = true;
                        }
                    }
                    PickerEvent::ReplaceRemotes {
                        generation,
                        sessions,
                    } => {
                        if generation == discovery.current() {
                            add_remote_context(&mut context, &sessions);
                            let before = preview_fingerprints(&state);
                            state.replace_remote_sessions(sessions);
                            invalidate_changed_previews(
                                &before,
                                &state,
                                &mut cache,
                                &mut preview_inflight,
                                &mut preview_generations,
                            );
                            schedule_preview(
                                &state,
                                &mut preview_deadline,
                                &mut preview_target,
                                &mut preview_view,
                                &cache,
                                &preview_inflight,
                            );
                            dirty = true;
                        }
                    }
                    PickerEvent::Failed { generation, error } => {
                        if generation == discovery.current() {
                            state.loading = false;
                            state.status = Some(error);
                            dirty = true;
                        }
                    }
                    PickerEvent::Loaded { generation } => {
                        if generation == discovery.current() {
                            state.loading = false;
                            dirty = true;
                        }
                    }
                    PickerEvent::SwitchFinished { generation, result } => {
                        if generation != switch_generation || state.switching.is_none() {
                            continue;
                        }
                        switch_task = None;
                        match result {
                            Ok(()) => {
                                let handoff = state
                                    .switching
                                    .as_ref()
                                    .is_some_and(|switching| switching.host.as_deref() == Some("Mac"));
                                let elapsed = switch_started
                                    .map(|started| started.elapsed())
                                    .unwrap_or_default();
                                if handoff && elapsed < Duration::from_millis(180) {
                                    switch_hold_until = Some(
                                        Instant::now()
                                            + Duration::from_millis(180).saturating_sub(elapsed),
                                    );
                                } else {
                                    break;
                                }
                            }
                            Err(error) => {
                                state.switching = None;
                                switch_started = None;
                                state.status = Some(format!("switch failed: {error}"));
                            }
                        }
                        dirty = true;
                    }
                    PickerEvent::Preview {
                        name,
                        generation,
                        view,
                    } => {
                        if generation == preview_generation_for(&preview_generations, &name) {
                            preview_inflight.remove(&name);
                            cache.insert(name.clone(), view.clone());
                            if state.selected_item().map(|item| item.name.as_str())
                                == Some(name.as_str())
                            {
                                preview_view = view;
                                dirty = true;
                            }
                        }
                    }
                    PickerEvent::Update(UpdateMsg::Checked { manual, result }) => {
                        state.update.finish_check(result, manual);
                        dirty = true;
                    }
                    PickerEvent::Update(UpdateMsg::Installed { result }) => {
                        state.update.finish_install(result);
                        dirty = true;
                    }
                }
            }
            _ = tokio::time::sleep(timeout) => {
                if state.loading || state.update.busy() || state.switching.is_some() {
                    state.tick_spinner();
                    dirty = true;
                }
                if switch_hold_until.is_some_and(|deadline| Instant::now() >= deadline) {
                    break;
                }
                let before = state.update.transient.clone();
                state.update.tick();
                if state.update.transient != before {
                    dirty = true;
                }
                if maybe_start_background_check(&mut state, &tx, &mut update_task) {
                    dirty = true;
                }
                let preview_visible = state.preview_enabled
                    && terminal.size().map(|size| size.width >= 60).unwrap_or(false);
                if preview_visible
                    && preview_deadline.is_some_and(|deadline| Instant::now() >= deadline)
                {
                    preview_deadline = None;
                    if let Some(name) = preview_target.clone() {
                        if let Some(cached) = cache.get(&name) {
                            preview_view = cached.clone();
                            dirty = true;
                        } else if preview_inflight.contains(&name) {
                            if let Some(item) =
                                state.items.iter().find(|item| item.name == name)
                            {
                                preview_view = loading_preview(item);
                                dirty = true;
                            }
                        } else if let Some(item) =
                            state.items.iter().find(|item| item.name == name).cloned()
                        {
                            let generation = preview_generation_for(&preview_generations, &name);
                            preview_inflight.insert(name);
                            spawn_preview(
                                plugin_manager.clone(),
                                backend.clone(),
                                context.clone(),
                                item.clone(),
                                generation,
                                tx.clone(),
                            );
                            preview_view = loading_preview(&item);
                            dirty = true;
                        }
                    }
                }
            }
        }
    }

    if let Some(task) = update_task.take() {
        if state.update.installing() {
            while !task.is_finished() {
                state.tick_spinner();
                terminal.draw(|frame| render::draw(frame, &state, &preview_view, &draw_ctx))?;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        let _ = task.await;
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
    generation: u64,
    current: Arc<AtomicU64>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let context = match backend.get_session_context().await {
            Ok(context) => context,
            Err(error) => {
                send_if_current(
                    &tx,
                    &current,
                    generation,
                    PickerEvent::Failed {
                        generation,
                        error: format!("could not list sessions: {error}"),
                    },
                );
                return;
            }
        };
        send_if_current(
            &tx,
            &current,
            generation,
            PickerEvent::Context {
                generation,
                context: context.clone(),
            },
        );

        let cached_remotes = backend.cached_remote_sessions();
        if !cached_remotes.is_empty() {
            send_if_current(
                &tx,
                &current,
                generation,
                PickerEvent::Remotes {
                    generation,
                    sessions: remote_items(cached_remotes),
                },
            );
        }

        plugin_manager
            .discover_streaming(&context, |sessions| {
                send_if_current(
                    &tx,
                    &current,
                    generation,
                    PickerEvent::Sessions {
                        generation,
                        sessions,
                    },
                );
            })
            .await;

        if current.load(Ordering::SeqCst) != generation {
            return;
        }

        if let Ok(remotes) = backend.get_remote_sessions().await {
            send_if_current(
                &tx,
                &current,
                generation,
                PickerEvent::ReplaceRemotes {
                    generation,
                    sessions: remote_items(remotes),
                },
            );
        }

        send_if_current(
            &tx,
            &current,
            generation,
            PickerEvent::Loaded { generation },
        );
    })
}

fn spawn_refresh(
    plugin_manager: Arc<PluginManager>,
    backend: Arc<dyn SessionBackend>,
    tx: mpsc::UnboundedSender<PickerEvent>,
    generation: u64,
    current: Arc<AtomicU64>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let context = match backend.get_session_context().await {
            Ok(context) => context,
            Err(error) => {
                send_if_current(
                    &tx,
                    &current,
                    generation,
                    PickerEvent::Failed {
                        generation,
                        error: format!("could not list sessions: {error}"),
                    },
                );
                return;
            }
        };
        send_if_current(
            &tx,
            &current,
            generation,
            PickerEvent::Context {
                generation,
                context: context.clone(),
            },
        );

        match plugin_manager.discover_all_sessions(&context).await {
            Ok(sessions) => send_if_current(
                &tx,
                &current,
                generation,
                PickerEvent::Replace {
                    generation,
                    sessions,
                },
            ),
            Err(error) => send_if_current(
                &tx,
                &current,
                generation,
                PickerEvent::Failed {
                    generation,
                    error: format!("could not refresh sessions: {error}"),
                },
            ),
        }

        if current.load(Ordering::SeqCst) != generation {
            return;
        }

        match backend.get_remote_sessions().await {
            Ok(remotes) => send_if_current(
                &tx,
                &current,
                generation,
                PickerEvent::ReplaceRemotes {
                    generation,
                    sessions: remote_items(remotes),
                },
            ),
            Err(_) => {
                let cached = backend.cached_remote_sessions();
                if !cached.is_empty() {
                    send_if_current(
                        &tx,
                        &current,
                        generation,
                        PickerEvent::Remotes {
                            generation,
                            sessions: remote_items(cached),
                        },
                    );
                }
            }
        }

        send_if_current(
            &tx,
            &current,
            generation,
            PickerEvent::Loaded { generation },
        );
    })
}

fn send_if_current(
    tx: &mpsc::UnboundedSender<PickerEvent>,
    current: &AtomicU64,
    generation: u64,
    event: PickerEvent,
) {
    if current.load(Ordering::SeqCst) == generation {
        let _ = tx.send(event);
    }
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
    backend: Arc<dyn SessionBackend>,
    context: SessionContext,
    item: SessionItem,
    generation: u64,
    tx: mpsc::UnboundedSender<PickerEvent>,
) {
    tokio::spawn(async move {
        let raw = if item.is_current {
            String::new()
        } else {
            plugin_manager
                .preview_session(&item.name, &context)
                .await
                .unwrap_or_else(|_| format!("preview unavailable for {}", item.name))
        };
        let remote = item.name.contains(" (remote:");
        let path = if remote {
            item.metadata.path.clone()
        } else {
            backend
                .get_session_path(&item.name)
                .await
                .ok()
                .flatten()
                .or_else(|| item.metadata.path.clone())
        };
        let git = if remote {
            None
        } else if let Some(path) = path.as_deref() {
            git_summary(path).await
        } else {
            None
        };
        let windows = backend.list_windows(&item.name).await.unwrap_or_default();
        let view = build_preview(&item, &raw, path, git, windows);
        let _ = tx.send(PickerEvent::Preview {
            name: item.name,
            generation,
            view,
        });
    });
}

fn schedule_preview(
    state: &PickerState,
    deadline: &mut Option<Instant>,
    target: &mut Option<String>,
    preview_view: &mut PreviewView,
    cache: &PreviewCache,
    inflight: &HashSet<String>,
) {
    if !state.preview_enabled {
        *preview_view = PreviewView {
            name: String::new(),
            plugin: String::new(),
            badge: String::new(),
            path: None,
            git: None,
            windows: Vec::new(),
            snapshot: Vec::new(),
        };
        *deadline = None;
        *target = None;
        return;
    }
    let Some(item) = state.selected_item() else {
        *preview_view = PreviewView {
            name: String::new(),
            plugin: String::new(),
            badge: String::new(),
            path: None,
            git: None,
            windows: Vec::new(),
            snapshot: Vec::new(),
        };
        *deadline = None;
        *target = None;
        return;
    };
    *target = Some(item.name.clone());
    if let Some(cached) = cache.get(&item.name) {
        *preview_view = cached.clone();
        *deadline = None;
    } else if inflight.contains(&item.name) {
        *preview_view = loading_preview(item);
        *deadline = None;
    } else {
        *preview_view = loading_preview(item);
        *deadline = Some(Instant::now() + Duration::from_millis(60));
    }
}

enum KeyOutcome {
    Stay,
    Exit,
    CancelSwitch,
    StartSwitch {
        name: String,
        host: Option<String>,
        handoff: bool,
    },
}

fn switch_host(name: &str) -> Option<String> {
    name.rsplit_once(" (remote:")
        .and_then(|(_, host)| host.strip_suffix(')'))
        .map(str::to_string)
}

async fn handle_key(
    key: KeyEvent,
    state: &mut PickerState,
    mut runtime: PickerRuntime<'_>,
) -> Result<KeyOutcome> {
    if state.switching.is_some() {
        return Ok(match key.code {
            KeyCode::Esc => KeyOutcome::CancelSwitch,
            KeyCode::Char('?') => {
                state.toggle_help();
                KeyOutcome::Stay
            }
            _ => KeyOutcome::Stay,
        });
    }

    if state.help_visible {
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Enter) {
            state.help_visible = false;
        }
        return Ok(KeyOutcome::Stay);
    }

    match state.mode {
        InputMode::NewSession | InputMode::Rename => {
            return handle_prompt_key(key, state, runtime)
                .await
                .map(|exit| if exit { KeyOutcome::Exit } else { KeyOutcome::Stay });
        }
        _ => {}
    }

    let PickerRuntime {
        plugin_manager,
        backend,
        context,
        cache,
        preview_inflight,
        preview_generations,
        tx,
        discovery,
        update_task,
    } = &mut runtime;
    let plugin_manager = *plugin_manager;
    let backend = *backend;
    let tx = *tx;

    if state.mode == InputMode::ConfirmKill {
        let confirm = matches!(key.code, KeyCode::Enter)
            || matches!(
                key.code,
                KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL)
            );
        if confirm {
            if let Some(name) = state.pending_name.take() {
                if let Err(error) = plugin_manager.kill_session(&name, context).await {
                    state.status = Some(format!("kill failed: {error}"));
                } else {
                    invalidate_preview(&name, cache, preview_inflight, preview_generations);
                    start_refresh(state, plugin_manager, backend, tx, discovery);
                }
            }
            state.mode = InputMode::Search;
        } else if key.code == KeyCode::Esc {
            state.pending_name = None;
            state.mode = InputMode::Search;
        }
        return Ok(KeyOutcome::Stay);
    }

    if !matches!(
        key.code,
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL)
    ) {
        state.update.on_input();
    }

    match key.code {
        KeyCode::Esc => return Ok(KeyOutcome::Exit),
        KeyCode::Enter => {
            if let Some(item) = state.selected_item().cloned() {
                if backend.switch_needs_feedback(&item.name) {
                    let host = switch_host(&item.name).or_else(|| Some("Mac".into()));
                    let handoff = !item.name.contains(" (remote:");
                    return Ok(KeyOutcome::StartSwitch {
                        name: item.name,
                        host,
                        handoff,
                    });
                }
                plugin_manager
                    .switch_to_session(&item.name, context)
                    .await?;
                return Ok(KeyOutcome::Exit);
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
                state.prompt = crate::core::session::remote_display_label(&name).to_string();
                state.pending_name = Some(name);
                state.mode = InputMode::Rename;
            }
        }
        KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.prompt.clear();
            state.mode = InputMode::NewSession;
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            start_update_action(state, tx, update_task);
        }
        KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(item) = state.selected_item().cloned() {
                match plugin_manager.start_session(&item.name, context).await {
                    Ok(()) => {
                        state.status = Some(format!("started {}", item.name));
                        invalidate_preview(
                            &item.name,
                            cache,
                            preview_inflight,
                            preview_generations,
                        );
                        start_refresh(state, plugin_manager, backend, tx, discovery);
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
    Ok(KeyOutcome::Stay)
}

async fn handle_prompt_key(
    key: KeyEvent,
    state: &mut PickerState,
    runtime: PickerRuntime<'_>,
) -> Result<bool> {
    let PickerRuntime {
        plugin_manager,
        backend,
        cache,
        preview_inflight,
        preview_generations,
        tx,
        discovery,
        ..
    } = runtime;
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
                            start_refresh(state, plugin_manager, backend, tx, discovery);
                        }
                    }
                    InputMode::Rename => {
                        if let Some(old) = state.pending_name.take() {
                            let new_display =
                                crate::core::session::rename_display_name(&old, &value);
                            if new_display != old {
                                if let Err(error) = backend.rename_session(&old, &new_display).await
                                {
                                    state.status = Some(format!("rename failed: {error}"));
                                } else {
                                    state.rename_named(&old, new_display);
                                    invalidate_preview(
                                        &old,
                                        cache,
                                        preview_inflight,
                                        preview_generations,
                                    );
                                    start_refresh(state, plugin_manager, backend, tx, discovery);
                                }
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

fn preview_generation_for(preview_generations: &HashMap<String, u64>, name: &str) -> u64 {
    preview_generations.get(name).copied().unwrap_or(0)
}

fn preview_fingerprints(state: &PickerState) -> HashMap<String, PreviewFingerprint> {
    state
        .items
        .iter()
        .map(|item| (item.name.clone(), PreviewFingerprint::from(item)))
        .collect()
}

fn invalidate_changed_previews(
    before: &HashMap<String, PreviewFingerprint>,
    state: &PickerState,
    cache: &mut PreviewCache,
    preview_inflight: &mut HashSet<String>,
    preview_generations: &mut HashMap<String, u64>,
) {
    for item in &state.items {
        let changed = before
            .get(&item.name)
            .is_some_and(|previous| previous != &PreviewFingerprint::from(item));
        if changed {
            invalidate_preview(&item.name, cache, preview_inflight, preview_generations);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewFingerprint {
    plugin_name: String,
    exists: bool,
    is_active: bool,
    is_current: bool,
    path: Option<String>,
}

impl From<&SessionItem> for PreviewFingerprint {
    fn from(item: &SessionItem) -> Self {
        Self {
            plugin_name: item.plugin_name.clone(),
            exists: item.metadata.exists,
            is_active: item.is_active,
            is_current: item.is_current,
            path: item.metadata.path.clone(),
        }
    }
}

fn invalidate_preview(
    name: &str,
    cache: &mut PreviewCache,
    preview_inflight: &mut HashSet<String>,
    preview_generations: &mut HashMap<String, u64>,
) {
    cache.invalidate(name);
    preview_inflight.remove(name);
    let generation = preview_generations.entry(name.to_string()).or_insert(0);
    *generation = generation.wrapping_add(1);
}

fn start_refresh(
    state: &mut PickerState,
    plugin_manager: &Arc<PluginManager>,
    backend: &Arc<dyn SessionBackend>,
    tx: &mpsc::UnboundedSender<PickerEvent>,
    discovery: &mut DiscoveryHandle,
) {
    state.loading = true;
    discovery.restart(plugin_manager.clone(), backend.clone(), tx.clone(), false);
}

fn add_remote_context(context: &mut SessionContext, sessions: &[SessionItem]) {
    context.add_remote_sessions(
        sessions
            .iter()
            .map(|item| crate::core::session::TmuxSession {
                id: item.name.clone(),
                name: item.name.clone(),
                last_attached: item.timestamp,
                windows: 0,
                attached: false,
                current_path: item.metadata.path.clone(),
            })
            .collect(),
    );
}

fn maybe_start_background_check(
    state: &mut PickerState,
    tx: &mpsc::UnboundedSender<PickerEvent>,
    update_task: &mut Option<tokio::task::JoinHandle<()>>,
) -> bool {
    if !state.update.needs_background_check() {
        return false;
    }
    if !state.update.begin_check(false) {
        return false;
    }
    *update_task = Some(spawn_update_check(tx.clone(), false));
    true
}

fn start_update_action(
    state: &mut PickerState,
    tx: &mpsc::UnboundedSender<PickerEvent>,
    update_task: &mut Option<tokio::task::JoinHandle<()>>,
) {
    if state.update.installed {
        return;
    }
    if state.update.busy() {
        state.update.promote_check_to_manual();
        return;
    }
    if state.update.wants_install() {
        if state.update.begin_install().is_some() {
            *update_task = Some(spawn_update_install(tx.clone()));
        }
        return;
    }
    if state.update.begin_check(true) {
        *update_task = Some(spawn_update_check(tx.clone(), true));
    }
}

fn spawn_update_check(
    tx: mpsc::UnboundedSender<PickerEvent>,
    manual: bool,
) -> tokio::task::JoinHandle<()> {
    tokio::task::spawn_blocking(move || {
        let result = crate::update::check_latest().map_err(|error| error.to_string());
        let _ = tx.send(PickerEvent::Update(UpdateMsg::Checked { manual, result }));
    })
}

fn spawn_update_install(tx: mpsc::UnboundedSender<PickerEvent>) -> tokio::task::JoinHandle<()> {
    tokio::task::spawn_blocking(move || {
        let result = crate::update::install_latest().map_err(|error| error.to_string());
        let _ = tx.send(PickerEvent::Update(UpdateMsg::Installed { result }));
    })
}

fn write_timing(first_paint_ms: f64) {
    if let Ok(path) = std::env::var("MUX_TIMING_FILE") {
        let _ = std::fs::write(path, format!("first_paint_ms={first_paint_ms:.3}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::mock::MockBackend;
    use crate::core::session::SessionMetadata;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    struct Harness {
        state: PickerState,
        plugin_manager: Arc<PluginManager>,
        backend: Arc<dyn SessionBackend>,
        context: SessionContext,
        cache: PreviewCache,
        preview_inflight: HashSet<String>,
        preview_generations: HashMap<String, u64>,
        tx: mpsc::UnboundedSender<PickerEvent>,
        _rx: mpsc::UnboundedReceiver<PickerEvent>,
        discovery: DiscoveryHandle,
        update_task: Option<tokio::task::JoinHandle<()>>,
    }

    impl Harness {
        async fn mock() -> Self {
            let backend: Arc<dyn SessionBackend> = Arc::new(MockBackend::demo());
            Self::with_backend(backend).await
        }

        async fn with_backend(backend: Arc<dyn SessionBackend>) -> Self {
            let plugin_manager = Arc::new(PluginManager::with_backend(backend.clone()));
            let context = backend.get_session_context().await.unwrap();
            let mut state = PickerState::new(false);
            let items = plugin_manager
                .discover_all_sessions(&context)
                .await
                .unwrap();
            state.merge_sessions(items);
            let remotes = backend.get_remote_sessions().await.unwrap();
            if !remotes.is_empty() {
                state.merge_sessions(
                    remotes
                        .into_iter()
                        .map(|session| {
                            SessionItem::new(
                                session.name,
                                "active".into(),
                                10,
                                SessionMetadata::new("active".into()),
                            )
                        })
                        .collect(),
                );
            }
            state.loading = false;
            let (tx, rx) = mpsc::unbounded_channel();
            Self {
                state,
                plugin_manager,
                backend,
                context,
                cache: PreviewCache::new(),
                preview_inflight: HashSet::new(),
                preview_generations: HashMap::new(),
                tx,
                _rx: rx,
                discovery: DiscoveryHandle {
                    generation: Arc::new(AtomicU64::new(0)),
                    task: None,
                },
                update_task: None,
            }
        }

        async fn press(&mut self, code: KeyCode, modifiers: KeyModifiers) {
            handle_key(
                KeyEvent::new(code, modifiers),
                &mut self.state,
                PickerRuntime {
                    plugin_manager: &self.plugin_manager,
                    backend: &self.backend,
                    context: &mut self.context,
                    cache: &mut self.cache,
                    preview_inflight: &mut self.preview_inflight,
                    preview_generations: &mut self.preview_generations,
                    tx: &self.tx,
                    discovery: &mut self.discovery,
                    update_task: &mut self.update_task,
                },
            )
            .await
            .unwrap();
        }

        async fn type_text(&mut self, text: &str) {
            for ch in text.chars() {
                self.press(KeyCode::Char(ch), KeyModifiers::NONE).await;
            }
        }

        fn select_named(&mut self, name: &str) {
            let start = self.state.selected;
            loop {
                if self.state.selected_item().map(|item| item.name.as_str()) == Some(name) {
                    return;
                }
                self.state.move_selection(1);
                if self.state.selected == start {
                    panic!("session {name} was not in the picker");
                }
            }
        }

        async fn session_names(&self) -> Vec<String> {
            let mut names: Vec<_> = self
                .backend
                .get_session_context()
                .await
                .unwrap()
                .all_tmux_sessions
                .into_iter()
                .map(|session| session.name)
                .collect();
            names.extend(
                self.backend
                    .get_remote_sessions()
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|session| session.name),
            );
            names
        }
    }

    fn ctrl(ch: char) -> (KeyCode, KeyModifiers) {
        (KeyCode::Char(ch), KeyModifiers::CONTROL)
    }

    #[tokio::test]
    async fn mock_picker_renames_the_selected_session() {
        let mut harness = Harness::mock().await;
        harness.select_named("notes");
        let (code, modifiers) = ctrl('r');
        harness.press(code, modifiers).await;
        assert_eq!(harness.state.mode, InputMode::Rename);
        assert_eq!(harness.state.prompt, "notes");
        for _ in 0..8 {
            harness.press(KeyCode::Backspace, KeyModifiers::NONE).await;
        }
        harness.type_text("journal").await;
        harness.press(KeyCode::Enter, KeyModifiers::NONE).await;
        assert_eq!(harness.state.mode, InputMode::Search);
        assert!(harness.state.status.is_none(), "{:?}", harness.state.status);
        let names = harness.session_names().await;
        assert!(names.iter().any(|name| name == "journal"), "{names:?}");
        assert!(!names.iter().any(|name| name == "notes"), "{names:?}");
    }

    #[tokio::test]
    async fn mock_picker_rename_escape_cancels_and_unchanged_name_is_a_noop() {
        let mut harness = Harness::mock().await;
        harness.select_named("notes");
        let (code, modifiers) = ctrl('r');
        harness.press(code, modifiers).await;
        harness.press(KeyCode::Esc, KeyModifiers::NONE).await;
        assert_eq!(harness.state.mode, InputMode::Search);
        assert!(harness
            .session_names()
            .await
            .iter()
            .any(|name| name == "notes"));

        harness.select_named("notes");
        harness.press(code, modifiers).await;
        harness.press(KeyCode::Enter, KeyModifiers::NONE).await;
        assert!(harness.state.status.is_none(), "{:?}", harness.state.status);
        assert!(harness
            .session_names()
            .await
            .iter()
            .any(|name| name == "notes"));
    }

    #[tokio::test]
    async fn mock_picker_renames_a_remote_row_without_keeping_the_suffix_in_the_prompt() {
        let mut harness = Harness::mock().await;
        harness.select_named("api (remote:studio)");
        let (code, modifiers) = ctrl('r');
        harness.press(code, modifiers).await;
        assert_eq!(harness.state.prompt, "api");
        for _ in 0..4 {
            harness.press(KeyCode::Backspace, KeyModifiers::NONE).await;
        }
        harness.type_text("web").await;
        harness.press(KeyCode::Enter, KeyModifiers::NONE).await;
        let names = harness.session_names().await;
        assert!(
            names.iter().any(|name| name == "web (remote:studio)"),
            "{names:?}"
        );
    }

    #[tokio::test]
    async fn ctrl_x_twice_kills_the_selected_session() {
        let mut harness = Harness::mock().await;
        harness.select_named("notes");
        let (code, modifiers) = ctrl('x');
        harness.press(code, modifiers).await;
        assert_eq!(harness.state.mode, InputMode::ConfirmKill);
        harness.press(code, modifiers).await;
        assert_eq!(harness.state.mode, InputMode::Search);
        let names = harness.session_names().await;
        assert!(!names.iter().any(|name| name == "notes"), "{names:?}");
    }

    #[tokio::test]
    async fn ctrl_x_then_enter_kills_the_selected_session() {
        let mut harness = Harness::mock().await;
        harness.select_named("api");
        let (code, modifiers) = ctrl('x');
        harness.press(code, modifiers).await;
        harness.press(KeyCode::Enter, KeyModifiers::NONE).await;
        let names = harness.session_names().await;
        assert!(!names.iter().any(|name| name == "api"), "{names:?}");
    }

    #[tokio::test]
    async fn ctrl_x_then_escape_cancels_without_killing() {
        let mut harness = Harness::mock().await;
        harness.select_named("notes");
        let (code, modifiers) = ctrl('x');
        harness.press(code, modifiers).await;
        harness.press(KeyCode::Esc, KeyModifiers::NONE).await;
        assert_eq!(harness.state.mode, InputMode::Search);
        let names = harness.session_names().await;
        assert!(names.iter().any(|name| name == "notes"), "{names:?}");
    }
}
