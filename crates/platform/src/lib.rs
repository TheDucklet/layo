//! `layo-platform` — OS Platform Abstraction Layer (Windows, macOS, Linux).

use layo_core::keymap::{LayoutId, LayoutTable};

#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "linux")]
pub mod linux;

#[derive(Clone, Copy, Debug, Default)]
pub struct CaretRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Default)]
pub struct ActiveContext {
    pub process_name: String,
    pub current_layout: LayoutId,
    pub is_password: bool,
    pub is_fullscreen_game: bool,
}

/// Platform-independent interface implemented by Windows, macOS, and Linux backends.
pub trait PlatformBackend {
    fn query_layouts(&self) -> LayoutTable;
    fn active_context(&self) -> ActiveContext;
    fn switch_layout(&self, target: LayoutId);
    fn replace_text(&self, backspace_count: usize, text: &str, delimiter: Option<char>);
    fn show_osd(&self, from_badge: &str, to_badge: &str, is_undo: bool);
    fn set_autostart(&self, enabled: bool) -> Result<(), String>;
}

/// Run the platform-native Layo background daemon.
pub fn run_daemon(headless: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::run_daemon(headless)
    }
    #[cfg(target_os = "macos")]
    {
        macos::run_daemon(headless)
    }
    #[cfg(target_os = "linux")]
    {
        linux::run_daemon(headless)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = headless;
        Err("Unsupported operating system".into())
    }
}

/// Query all installed OS keyboard layouts dynamically.
pub fn query_installed_layouts() -> LayoutTable {
    #[cfg(windows)]
    {
        windows::query_installed_layouts()
    }
    #[cfg(target_os = "macos")]
    {
        macos::query_installed_layouts()
    }
    #[cfg(target_os = "linux")]
    {
        linux::query_installed_layouts()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        LayoutTable::default()
    }
}

/// Signal the running Layo daemon to hot-reload `config.toml` and `ignore.txt`.
pub fn signal_config_reload() {
    #[cfg(windows)]
    windows::signal_config_reload();
    #[cfg(target_os = "macos")]
    macos::signal_config_reload();
    #[cfg(target_os = "linux")]
    linux::signal_config_reload();
}

/// Toggle OS login autostart for Layo.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::set_autostart(enabled)
    }
    #[cfg(target_os = "macos")]
    {
        macos::set_autostart(enabled)
    }
    #[cfg(target_os = "linux")]
    {
        linux::set_autostart(enabled)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = enabled;
        Err("Unsupported operating system".into())
    }
}
