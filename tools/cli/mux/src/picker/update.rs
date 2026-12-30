use std::time::{Duration, Instant};

use crate::update::{self, CachedUpdate, LiveCheck};

const TRANSIENT_TTL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateBusy {
    Checking { manual: bool },
    Installing { version: String },
}

#[derive(Debug, Clone)]
pub struct UpdateUi {
    pub available: Option<String>,
    pub busy: Option<UpdateBusy>,
    pub transient: Option<String>,
    pub transient_error: bool,
    pub installed: bool,
    transient_until: Option<Instant>,
    next_auto_check: Instant,
}

impl Default for UpdateUi {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateUi {
    pub fn new() -> Self {
        Self {
            available: None,
            busy: None,
            transient: None,
            transient_error: false,
            installed: false,
            transient_until: None,
            next_auto_check: Instant::now(),
        }
    }

    /// Apply a still-fresh cache entry. Disk-only; never hits the network.
    pub fn load_cached(&mut self) {
        if update::auto_check_disabled() || self.installed {
            return;
        }
        match update::cached_update() {
            CachedUpdate::Available { version } => {
                self.available = Some(version);
                update::mark_update_surfaced();
                self.defer_auto_check();
            }
            CachedUpdate::Current => {
                self.available = None;
                self.defer_auto_check();
            }
            CachedUpdate::Stale => {
                self.next_auto_check = Instant::now();
            }
        }
    }

    pub fn needs_background_check(&self) -> bool {
        if update::auto_check_disabled() || self.busy.is_some() || self.installed {
            return false;
        }
        Instant::now() >= self.next_auto_check
    }

    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }

    pub fn installing(&self) -> bool {
        matches!(self.busy, Some(UpdateBusy::Installing { .. }))
    }

    /// Show progress and results for a check that is already running.
    pub fn promote_check_to_manual(&mut self) -> bool {
        match &mut self.busy {
            Some(UpdateBusy::Checking { manual }) if !*manual => {
                *manual = true;
                true
            }
            _ => false,
        }
    }

    pub fn begin_check(&mut self, manual: bool) -> bool {
        if self.busy.is_some() {
            return false;
        }
        self.transient = None;
        self.transient_until = None;
        self.transient_error = false;
        self.busy = Some(UpdateBusy::Checking { manual });
        true
    }

    pub fn begin_install(&mut self) -> Option<String> {
        if self.busy.is_some() || self.installed {
            return None;
        }
        let version = self.available.clone()?;
        self.transient = None;
        self.transient_until = None;
        self.transient_error = false;
        self.busy = Some(UpdateBusy::Installing {
            version: version.clone(),
        });
        Some(version)
    }

    pub fn wants_install(&self) -> bool {
        self.available.is_some() && !self.installed && self.busy.is_none()
    }

    pub fn finish_check(&mut self, result: Result<LiveCheck, String>, manual: bool) {
        let manual = manual || matches!(self.busy, Some(UpdateBusy::Checking { manual: true }));
        self.busy = None;
        self.next_auto_check = Instant::now() + update::check_ttl();
        match result {
            Ok(LiveCheck::Available { version }) => {
                self.available = Some(version);
                self.transient = None;
                self.transient_until = None;
                update::mark_update_surfaced();
            }
            Ok(LiveCheck::Current { version }) => {
                self.available = None;
                if manual {
                    self.set_transient(format!("Up to date (v{version})"), false, true);
                }
            }
            Err(error) => {
                if manual {
                    self.set_transient(short_error("update check failed", &error), true, true);
                }
            }
        }
    }

    pub fn finish_install(&mut self, result: Result<String, String>) {
        self.busy = None;
        match result {
            Ok(version) => {
                self.available = None;
                self.installed = true;
                update::mark_updated_in_ui();
                self.set_transient(
                    format!("Updated to v{version} — reopen mux to use it"),
                    false,
                    false,
                );
            }
            Err(error) => {
                self.set_transient(short_error("update failed", &error), true, true);
            }
        }
    }

    pub fn on_input(&mut self) {
        if self.busy.is_none() {
            self.transient = None;
            self.transient_until = None;
            self.transient_error = false;
        }
    }

    pub fn tick(&mut self) {
        if self.busy.is_some() {
            return;
        }
        if self
            .transient_until
            .is_some_and(|until| Instant::now() >= until)
        {
            self.transient = None;
            self.transient_until = None;
            self.transient_error = false;
        }
    }

    /// Prefer the full prompt, then a compact form that still names `^u`.
    pub fn banner_for_width(&self, budget: usize) -> Option<String> {
        if self.installed {
            return None;
        }
        let version = self.available.as_ref()?;
        let full = format!("Update v{version} available — press ^u to update");
        if display_width(&full) <= budget {
            return Some(full);
        }
        let compact = format!("^u update v{version}");
        if display_width(&compact) <= budget {
            return Some(compact);
        }
        Some("^u update".into())
    }

    fn defer_auto_check(&mut self) {
        self.next_auto_check =
            Instant::now() + update::cache_fresh_for().unwrap_or_else(update::check_ttl);
    }

    pub fn status_text(&self, spinner: &str) -> Option<String> {
        match &self.busy {
            Some(UpdateBusy::Checking { manual: true }) => {
                Some(format!("{spinner} Checking for updates…"))
            }
            Some(UpdateBusy::Installing { version }) => {
                Some(format!("{spinner} Updating to v{version}…"))
            }
            Some(UpdateBusy::Checking { manual: false }) | None => self.transient.clone(),
        }
    }

    fn set_transient(&mut self, text: String, error: bool, expires: bool) {
        self.transient = Some(text);
        self.transient_error = error;
        self.transient_until = expires.then(|| Instant::now() + TRANSIENT_TTL);
    }
}

fn display_width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

fn short_error(prefix: &str, error: &str) -> String {
    let first = error.lines().next().unwrap_or(error).trim();
    let clipped: String = first.chars().take(72).collect();
    if clipped.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}: {clipped}")
    }
}
