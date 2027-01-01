//! Single-instance mutex, Named Event IPC, and automatic self-install / in-place upgrade
//! on Windows (`%LOCALAPPDATA%\Layo\layo.exe`).
//!
//! When a user downloads a fresh `layo-windows-x86_64.exe` from GitHub Releases and double-clicks it:
//! 1. Any currently running older Layo daemon (and open Settings window) is gracefully asked to exit
//!    so its tray icon disappears cleanly and file locks are released.
//! 2. The binary overwrites `%LOCALAPPDATA%\Layo\layo.exe` (preserving `%APPDATA%\Layo\config.toml`
//!    and `ignore.txt`), then launches the updated `%LOCALAPPDATA%\Layo\layo.exe`!
//! 3. Double-clicking the already-installed `%LOCALAPPDATA%\Layo\layo.exe` simply opens Settings.
//! 4. Developer builds inside `\target\release\` or `\target\debug\` run in-place without copying.

use crate::windows::tray::CMD_EXIT;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent,
    TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE, WM_COMMAND,
};

const MUTEX_NAME: &str = "Local\\LayoSingleInstanceMutex\0";
const RELOAD_EVENT_NAME: &str = "Local\\LayoConfigReloadEvent\0";
const EVENT_MODIFY_STATE: u32 = 0x0002;

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Acquire the single-instance mutex. Returns `None` if another Layo daemon is already running.
    pub fn try_acquire() -> Option<Self> {
        let name: Vec<u16> = MUTEX_NAME.encode_utf16().collect();
        unsafe {
            let h = CreateMutexW(core::ptr::null(), 1, name.as_ptr());
            if h.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(h);
                return None;
            }
            Some(Self { handle: h })
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

/// Canonical per-user Windows install path (`%LOCALAPPDATA%\Layo\layo.exe`, matching `install.ps1`).
pub fn canonical_install_exe() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("Layo").join("layo.exe"))
}

fn normalize_path_key(p: &Path) -> String {
    let resolved = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = resolved.to_string_lossy().to_ascii_lowercase();
    s.strip_prefix("\\\\?\\").unwrap_or(&s).to_string()
}

fn same_path(a: &Path, b: &Path) -> bool {
    normalize_path_key(a) == normalize_path_key(b)
}

fn is_dev_build_path(p: &Path) -> bool {
    let low = p.to_string_lossy().to_ascii_lowercase();
    low.contains("\\target\\release\\") || low.contains("\\target\\debug\\")
}

unsafe fn process_exe_path(pid: u32) -> Option<PathBuf> {
    if pid == 0 {
        return None;
    }
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if h.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
    CloseHandle(h);
    if ok != 0 && len > 0 {
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    } else {
        None
    }
}

/// Locate a currently running Layo daemon via its hidden tray window (`LayoTrayWindowClass`).
pub fn find_running_daemon() -> Option<(HWND, u32, Option<PathBuf>)> {
    let cls: Vec<u16> = "LayoTrayWindowClass\0".encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(cls.as_ptr(), core::ptr::null());
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let path = process_exe_path(pid);
        Some((hwnd, pid, path))
    }
}

unsafe fn wait_or_terminate_pid(pid: u32, graceful_ms: u32) {
    let h = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid);
    if h.is_null() {
        return;
    }
    if WaitForSingleObject(h, graceful_ms) != WAIT_OBJECT_0 {
        let _ = TerminateProcess(h, 0);
        let _ = WaitForSingleObject(h, 500);
    }
    CloseHandle(h);
}

/// Gracefully stop any running Layo daemon and Settings window other than `self_pid`
/// so tray icons clean up neatly and `%LOCALAPPDATA%\Layo\layo.exe` has zero file locks.
pub fn stop_other_layo_instances(self_pid: u32) {
    unsafe {
        // 1. Close any open Layo Settings window first (releases locks on the old binary)
        let title: Vec<u16> = "Layo\0".encode_utf16().collect();
        let settings_hwnd = FindWindowW(core::ptr::null(), title.as_ptr());
        if !settings_hwnd.is_null() {
            let mut spid = 0u32;
            GetWindowThreadProcessId(settings_hwnd, &mut spid);
            if spid != 0 && spid != self_pid {
                let is_layo = process_exe_path(spid)
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()))
                    .map(|n| n.starts_with("layo") && n.ends_with(".exe"))
                    .unwrap_or(false);
                if is_layo {
                    PostMessageW(settings_hwnd, WM_CLOSE, 0, 0);
                    wait_or_terminate_pid(spid, 1500);
                }
            }
        }

        // 2. Ask any running Layo daemon to exit cleanly via its tray window (`CMD_EXIT`)
        if let Some((tray_hwnd, dpid, _)) = find_running_daemon() {
            if dpid != self_pid {
                PostMessageW(tray_hwnd, WM_COMMAND, CMD_EXIT, 0);
                wait_or_terminate_pid(dpid, 2500);
            }
        }
    }
}

/// Result of the startup self-install / upgrade / single-instance handshake.
pub enum StartupOutcome {
    /// Proceed with running the background daemon in this process.
    RunDaemon {
        guard: SingleInstanceGuard,
        open_settings: bool,
    },
    /// Either handed off to the newly overwritten `%LOCALAPPDATA%\Layo\layo.exe`,
    /// or opened Settings on the already-running identical instance — exit now.
    ExitNow,
}

/// Handle seamless in-place `.exe` self-install & upgrade:
/// - Running a downloaded `layo-windows-x86_64.exe` automatically stops any older Layo,
///   overwrites `%LOCALAPPDATA%\Layo\layo.exe`, preserves all user settings, and starts the new version.
/// - Running the already-installed `%LOCALAPPDATA%\Layo\layo.exe` while active just opens Settings.
/// - Developer builds in `\target\release\` or `\target\debug\` run directly in-place and replace
///   any running older daemon from another path.
pub fn handle_self_install_or_acquire(
    headless: bool,
    no_self_install: bool,
    open_settings_flag: bool,
    on_already_running_same_exe: impl FnOnce(),
) -> StartupOutcome {
    let self_pid = std::process::id();
    let current_exe = std::env::current_exe().ok();
    let install_exe = canonical_install_exe();

    // Case 1: User double-clicked a downloaded `.exe` (not a dev build, not already in `%LOCALAPPDATA%\Layo\`)
    if !headless && !no_self_install {
        if let (Some(ref cur), Some(ref target)) = (&current_exe, &install_exe) {
            if !is_dev_build_path(cur) && !same_path(cur, target) {
                stop_other_layo_instances(self_pid);

                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }

                // Retry copy briefly while Windows finishes releasing the old exe mapping
                let mut copied = false;
                for _ in 0..20 {
                    if std::fs::copy(cur, target).is_ok() {
                        copied = true;
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }

                if copied {
                    let _ = Command::new(target)
                        .arg("--no-self-install")
                        .arg("--open-settings")
                        .spawn();
                    return StartupOutcome::ExitNow;
                }
            }
        }
    }

    // Case 2: Normal startup (installed `%LOCALAPPDATA%\Layo\layo.exe`, dev build, or fallback)
    if let Some(guard) = SingleInstanceGuard::try_acquire() {
        return StartupOutcome::RunDaemon {
            guard,
            open_settings: open_settings_flag,
        };
    }

    // Another Layo daemon holds the mutex -> check whether it's the SAME exe or a DIFFERENT one!
    let running_same = match (&current_exe, find_running_daemon().and_then(|(_, _, p)| p)) {
        (Some(cur), Some(old)) => same_path(cur, &old),
        _ => true,
    };

    if running_same {
        if !headless {
            on_already_running_same_exe();
        }
        return StartupOutcome::ExitNow;
    }

    // Running daemon is a different path (e.g. dev build replacing installed Layo, or upgraded binary):
    // gracefully stop the old one and take over cleanly!
    stop_other_layo_instances(self_pid);
    for _ in 0..20 {
        if let Some(guard) = SingleInstanceGuard::try_acquire() {
            return StartupOutcome::RunDaemon {
                guard,
                open_settings: open_settings_flag,
            };
        }
        thread::sleep(Duration::from_millis(100));
    }

    if !headless {
        on_already_running_same_exe();
    }
    StartupOutcome::ExitNow
}

/// Create the config-reload event listened to by the daemon.
pub fn create_reload_event() -> HANDLE {
    let name: Vec<u16> = RELOAD_EVENT_NAME.encode_utf16().collect();
    unsafe { CreateEventW(core::ptr::null(), 0, 0, name.as_ptr()) }
}

/// Non-blocking check whether the Settings UI signaled a config reload.
pub fn poll_reload_event(handle: HANDLE) -> bool {
    if handle.is_null() {
        return false;
    }
    unsafe { WaitForSingleObject(handle, 0) == 0 }
}

/// Signal the running Layo daemon to hot-reload `config.toml` and `ignore.txt`.
pub fn signal_config_reload() {
    let name: Vec<u16> = RELOAD_EVENT_NAME.encode_utf16().collect();
    unsafe {
        let h = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !h.is_null() {
            SetEvent(h);
            CloseHandle(h);
        }
    }
}
