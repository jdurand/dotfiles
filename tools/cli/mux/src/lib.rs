pub mod config;
pub mod core;
pub mod picker;
pub mod plugins;
pub mod update;

// Re-export commonly used items for testing
pub use config::Config;
pub use core::backend::{BackendKind, SessionBackend};
pub use core::session::{SessionContext, SessionItem, SessionMetadata, TmuxSession};
pub use core::tmux::TmuxClient;
pub use picker::footer::fit_footer;
pub use picker::icons::Icons;
pub use picker::state::PickerState;
pub use picker::theme::Theme;
pub use picker::update::UpdateUi;
pub use plugins::{PluginManager, SessionPlugin};
