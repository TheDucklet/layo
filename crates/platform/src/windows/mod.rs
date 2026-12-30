pub mod context;
pub mod hook;
pub mod inject;
pub mod ipc;
pub mod layout;
pub mod osd;
pub mod tray;

pub use context::{is_system_dark_mode, system_ui_lang};
pub use hook::run_daemon;
pub use ipc::signal_config_reload;
pub use layout::query_installed_layouts;
pub use tray::set_autostart;
