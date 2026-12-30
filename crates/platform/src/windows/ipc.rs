//! Single-instance mutex & Named Event IPC so `layo --settings` can trigger
//! instant config hot-reload in the running background daemon.

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject};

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
