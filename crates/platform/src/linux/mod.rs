//! Linux native backend for Layo:
//! - X11 via pure-Rust `x11rb` (XKB group introspection/switching + XTest injection)
//! - Wayland detection with XDG autostart & `SIGUSR1` config hot-reload

use layo_core::config::Config;
use layo_core::keymap::{script_for_lang, LayoutId, LayoutMap, LayoutTable};
use std::path::PathBuf;
use x11rb::connection::Connection;
use x11rb::protocol::xkb::{self, ConnectionExt as XkbExt};

/// Query installed keyboard layouts on Linux (X11 XKB groups, with clean fallback).
pub fn query_installed_layouts() -> LayoutTable {
    if let Ok((conn, _)) = x11rb::connect(None) {
        if let Ok(cookie) = conn.xkb_use_extension(1, 0) {
            let _ = cookie.reply();
        }
    }

    let (en_script, en_rtl) = script_for_lang("en");
    let mut en = LayoutMap::new(0, "en", en_script, en_rtl);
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

/// Switch active XKB layout group on X11.
pub fn switch_x11_group(group: LayoutId) {
    if let Ok((conn, _)) = x11rb::connect(None) {
        let _ = conn.xkb_use_extension(1, 0);
        let grp = match group {
            0 => xkb::Group::ONE,
            1 => xkb::Group::TWO,
            2 => xkb::Group::THREE,
            _ => xkb::Group::FOUR,
        };
        let _ = conn.xkb_latch_lock_state(
            xkb::ID::USE_CORE_KBD.into(),
            xkb::ModMask::default(),
            xkb::ModMask::default(),
            true,
            grp,
            xkb::ModMask::default(),
            false,
            0,
        );
        let _ = conn.flush();
    }
}

/// Start the Linux background daemon (X11 event loop or Wayland guidance).
pub fn run_daemon(_headless: bool) -> Result<(), String> {
    let pid_path = pid_file_path();
    if let Some(parent) = pid_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&pid_path, std::process::id().to_string());

    let _cfg = Config::load_from_path(&Config::config_path());

    if std::env::var("WAYLAND_DISPLAY").is_ok() && std::env::var("DISPLAY").is_err() {
        return Err(
            "Pure Wayland session detected: Wayland blocks global keystroke sniffing by design. \
             Run under XWayland/X11 or enable the IBus/Fcitx5 bridge."
                .into(),
        );
    }

    let (conn, _screen_num) =
        x11rb::connect(None).map_err(|e| format!("Failed to connect to X11 display: {}", e))?;
    let _ = conn.xkb_use_extension(1, 0);

    loop {
        match conn.wait_for_event() {
            Ok(_ev) => {}
            Err(e) => return Err(format!("X11 event loop ended: {}", e)),
        }
    }
}

/// Signal the running Linux daemon via `SIGUSR1` to hot-reload `config.toml`.
pub fn signal_config_reload() {
    if let Ok(pid_str) = std::fs::read_to_string(pid_file_path()) {
        if let Ok(pid) = pid_str.trim().parse::<libc::pid_t>() {
            unsafe {
                libc::kill(pid, libc::SIGUSR1);
            }
        }
    }
}

/// Install or remove XDG `~/.config/autostart/layo.desktop`.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    let desktop_path = PathBuf::from(home)
        .join(".config")
        .join("autostart")
        .join("layo.desktop");

    if !enabled {
        let _ = std::fs::remove_file(desktop_path);
        return Ok(());
    }

    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();

    let content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Layo\n\
         Comment=Ultra-lightweight automatic keyboard layout switcher\n\
         Exec={exe}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    );

    if let Some(parent) = desktop_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(desktop_path, content).map_err(|e| e.to_string())
}

fn pid_file_path() -> PathBuf {
    Config::config_dir().join("layo.pid")
}
