pub mod context;
pub mod hook;
pub mod inject;
pub mod ipc;
pub mod layout;
pub mod osd;
pub mod tray;

pub use context::{
    active_process_info, focus_existing_settings_window, is_gaming_context, is_password_field,
    is_system_dark_mode, system_ui_lang,
};
pub use hook::run_daemon;
pub use ipc::signal_config_reload;
pub use layout::query_installed_layouts;
pub use tray::set_autostart;
