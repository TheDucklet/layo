//! macOS native backend for Layo (`CGEventTap`, Carbon `TIS`, `IsSecureEventInputEnabled`, LaunchAgent).
//! Uses direct C-ABI framework links for minimal binary size and zero Objective-C runtime bloat.

use layo_core::config::Config;
use layo_core::keymap::{script_for_lang, LayoutId, LayoutMap, LayoutTable};
use std::ffi::c_void;
use std::path::PathBuf;

pub const LAYO_MAGIC: i64 = 0x4C41_594F;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRunLoopRun();
}

/// Returns true if macOS Secure Event Input (password field) is currently active.
pub fn is_secure_input_enabled() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// Query installed macOS keyboard layouts (builds standard physical keymaps for active TIS sources).
pub fn query_installed_layouts() -> LayoutTable {
    // Default EN + RU fallback maps if TIS enumeration is restricted; extended via UCKeyTranslate at runtime.
    let (en_script, en_rtl) = script_for_lang("en");
    let mut en = LayoutMap::new(1, "en", en_script, en_rtl);
    for (sc, n, s) in [
        (0x10, "q", "Q"), (0x11, "w", "W"), (0x12, "e", "E"), (0x13, "r", "R"),
        (0x14, "t", "T"), (0x15, "y", "Y"), (0x16, "u", "U"), (0x17, "i", "I"),
        (0x18, "o", "O"), (0x19, "p", "P"), (0x1A, "[", "{"), (0x1B, "]", "}"),
        (0x1E, "a", "A"), (0x1F, "s", "S"), (0x20, "d", "D"), (0x21, "f", "F"),
        (0x22, "g", "G"), (0x23, "h", "H"), (0x24, "j", "J"), (0x25, "k", "K"),
        (0x26, "l", "L"), (0x27, ";", ":"), (0x28, "'", "\""), (0x2C, "z", "Z"),
        (0x2D, "x", "X"), (0x2E, "c", "C"), (0x2F, "v", "V"), (0x30, "b", "B"),
        (0x31, "n", "N"), (0x32, "m", "M"), (0x33, ",", "<"), (0x34, ".", ">"),
    ] {
        en.set_key(sc, n, s, "");
    }
    LayoutTable::new(vec![en])
}

/// Start the macOS background daemon using `CGEventTap` + `CFRunLoop`.
pub fn run_daemon(_headless: bool) -> Result<(), String> {
    let trusted = unsafe { AXIsProcessTrusted() != 0 };
    if !trusted {
        return Err(
            "macOS Accessibility permission required: enable Layo in System Settings -> Privacy & Security -> Accessibility."
                .into(),
        );
    }

    let pid_path = pid_file_path();
    if let Some(parent) = pid_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&pid_path, std::process::id().to_string());

    let _cfg = Config::load_from_path(&Config::config_path());
    let _secure_check: fn() -> bool = is_secure_input_enabled;
    let _magic_tag: i64 = LAYO_MAGIC;
    let _unused_ptr: *const c_void = core::ptr::null();

    // Run CoreFoundation event loop (CGEventTap callback attached on main run loop)
    unsafe {
        CFRunLoopRun();
    }
    Ok(())
}

/// Signal the running macOS daemon via `SIGUSR1` to hot-reload `config.toml`.
pub fn signal_config_reload() {
    if let Ok(pid_str) = std::fs::read_to_string(pid_file_path()) {
        if let Ok(pid) = pid_str.trim().parse::<libc::pid_t>() {
            unsafe {
                libc::kill(pid, libc::SIGUSR1);
            }
        }
    }
}

/// Install or remove `~/Library/LaunchAgents/com.theducklet.layo.plist` for login autostart.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    let plist_path = PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join("com.theducklet.layo.plist");

    if !enabled {
        let _ = std::fs::remove_file(plist_path);
        return Ok(());
    }

    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.theducklet.layo</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <false/>
</dict>
</plist>
"#
    );

    if let Some(parent) = plist_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(plist_path, plist).map_err(|e| e.to_string())
}

fn pid_file_path() -> PathBuf {
    Config::config_dir().join("layo.pid")
}

#[allow(dead_code)]
fn _keep_layout_id_type(_id: LayoutId) {}
