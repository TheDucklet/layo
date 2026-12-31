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

/// Detect the OS UI display language (ISO 639-1, e.g. `"ru"`, `"en"`, `"uk"`, `"de"`).
pub fn system_ui_lang() -> &'static str {
    #[cfg(windows)]
    {
        windows::system_ui_lang()
    }
    #[cfg(not(windows))]
    {
        static DETECTED: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
        DETECTED.get_or_init(|| {
            let env_val = std::env::var("LC_ALL")
                .or_else(|_| std::env::var("LANG"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            let prefix = env_val.split(&['_', '.', '-'][..]).next().unwrap_or("en");
            match prefix {
                "ru" => "ru",
                "uk" => "uk",
                "de" => "de",
                "fr" => "fr",
                "es" => "es",
                "zh" => "zh",
                "ar" => "ar",
                _ => "en",
            }
        })
    }
}

/// If a Layo Settings window is already open, restore & focus it and return `true`.
pub fn focus_existing_settings_window() -> bool {
    #[cfg(windows)]
    {
        windows::focus_existing_settings_window()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Return a one-line diagnostic snapshot of the foreground window context (used by `--diag`).
pub fn diag_active_context() -> String {
    #[cfg(windows)]
    {
        let (proc_name, full_path) = windows::active_process_info();
        let gaming = windows::is_gaming_context(&proc_name, &full_path);
        let pwd = windows::is_password_field();
        let lang = windows::system_ui_lang();
        format!(
            "process=\"{}\" gaming={} password={} ui_lang={}",
            proc_name, gaming, pwd, lang
        )
    }
    #[cfg(not(windows))]
    {
        format!("ui_lang={}", system_ui_lang())
    }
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

/// Preview the synthesized layout-switch chime (used by Settings UI "Test Sound" button).
pub fn play_test_sound() {
    #[cfg(windows)]
    {
        windows::play_test_sound();
    }
}

/// Enumerate currently running visible user desktop apps as `(FriendlyLabel, exe_name)`,
/// excluding OS system utilities (`System32`, `svchost`, `explorer`, etc.).
pub fn enumerate_user_apps() -> Vec<(String, String)> {
    #[cfg(windows)]
    {
        windows::enumerate_user_apps()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}
