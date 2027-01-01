#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(feature = "settings-ui")]
use layo_core::config::Config;
use layo_core::detector::{detect_wrong_layout, DetectionResult};
use layo_core::packs::registry_all;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("layo {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Layo {} — Ultra-lightweight, privacy-first keyboard layout switcher\n\n\
             USAGE:\n  \
               layo                  Start background daemon with system tray\n  \
               layo --headless       Start background daemon without tray icon\n  \
               layo --settings       Open on-demand Settings window (exits on close)\n  \
               layo --layouts        Print detected OS keyboard layouts\n  \
               layo --check-word <w> Test wrong-layout detection on a word\n  \
               layo --version        Print version",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }

    if args.iter().any(|a| a == "--diag") {
        let table = layo_platform::query_installed_layouts();
        println!(
            "Layo {} diag: {} layouts={}",
            env!("CARGO_PKG_VERSION"),
            layo_platform::diag_active_context(),
            table.layouts.len()
        );
        return;
    }

    if args.iter().any(|a| a == "--layouts") {
        let table = layo_platform::query_installed_layouts();
        println!("Detected {} OS keyboard layout(s):", table.layouts.len());
        for l in &table.layouts {
            println!(
                "  - [{}] lang={} script={:?} rtl={} id=0x{:X}",
                l.badge, l.lang_code, l.script, l.is_rtl, l.id
            );
        }
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--check-word") {
        if let Some(word) = args.get(pos + 1) {
            let table = layo_platform::query_installed_layouts();
            let models = registry_all();
            if let Some(src) = table
                .layouts
                .iter()
                .max_by_key(|l| l.text_to_keys(word).iter().flatten().count())
            {
                let keys: Vec<_> = src.text_to_keys(word).into_iter().flatten().collect();
                let res = detect_wrong_layout(&keys, src.id, &table, &models, 1.0);
                match res {
                    DetectionResult::KeepCurrent => {
                        println!("\"{}\" -> Keep current [{}]", word, src.badge);
                    }
                    DetectionResult::SwitchLayout {
                        target_badge,
                        replacement,
                        trailing_suffix,
                        confidence,
                        ..
                    } => {
                        println!(
                            "\"{}\" -> \"{}\" [{} -> {}, confidence={:.1}]",
                            word,
                            format!("{}{}", replacement, trailing_suffix),
                            src.badge,
                            target_badge,
                            confidence
                        );
                    }
                    DetectionResult::ImeHandoff {
                        target_badge,
                        latin_keys,
                        ..
                    } => {
                        println!(
                            "\"{}\" -> IME handoff \"{}\" [{} -> {}]",
                            word, latin_keys, src.badge, target_badge
                        );
                    }
                }
            }
        }
        return;
    }

    if args.iter().any(|a| a == "--settings") {
        if layo_platform::focus_existing_settings_window() {
            return;
        }
        #[cfg(feature = "settings-ui")]
        {
            let cfg_path = Config::config_path();
            let cfg = Config::load_from_path(&cfg_path);
            if cfg.migrated {
                let _ = cfg.save_to_path(&cfg_path);
                if cfg.start_with_os {
                    let _ = layo_platform::set_autostart(true);
                }
            }
            let layouts = layo_platform::query_installed_layouts();
            let running_apps = layo_platform::enumerate_user_apps();
            let sys_lang = layo_platform::system_ui_lang();
            let fixed_count = args
                .iter()
                .position(|a| a == "--fixed-count")
                .and_then(|i| args.get(i + 1))
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0);
            if let Err(e) = layo_settings_ui::run_settings_window(
                cfg,
                layouts,
                running_apps,
                sys_lang,
                fixed_count,
                layo_settings_ui::SettingsCallbacks {
                    tz_offset_secs: layo_platform::local_tz_offset_secs(),
                    on_saved: Box::new(|start_with_os| {
                        let _ = layo_platform::set_autostart(start_with_os);
                        layo_platform::signal_config_reload();
                    }),
                    on_test_sound: Box::new(|| {
                        layo_platform::play_test_sound();
                    }),
                    on_preview_indicator: Box::new(|ind, style, theme, dur| {
                        layo_platform::preview_indicator(ind, style, &theme, dur);
                    }),
                    on_pick_save: Box::new(|| layo_platform::pick_save_backup_path()),
                    on_pick_open: Box::new(|| layo_platform::pick_open_backup_path()),
                    on_open_url: Box::new(|url| layo_platform::open_url(&url)),
                },
            ) {
                eprintln!("Settings UI error: {}", e);
            }
        }
        #[cfg(not(feature = "settings-ui"))]
        {
            eprintln!("Built without `settings-ui` feature.");
        }
        return;
    }

    let headless = args.iter().any(|a| a == "--headless");
    if let Err(e) = layo_platform::run_daemon(headless) {
        eprintln!("Layo daemon exited: {}", e);
    }
}
