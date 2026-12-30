//! Fixed-capacity, zero-allocation physical keystroke ring buffer.
//! Stores only the current word in RAM and securely wipes memory on every reset.

use crate::wipe;

/// Maximum number of physical keystrokes tracked for a single word.
pub const MAX_WORD_KEYS: usize = 64;

/// A single physical keystroke captured independently of OS keyboard layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyStroke {
    /// Hardware-independent scan code (Windows PS/2 Set 1 / normalized cross-platform code).
    pub scancode: u16,
    /// True if Shift was physically held.
    pub shift: bool,
    /// True if CapsLock toggle was ON (applied ONLY to alphabetic keys, never punctuation/digits).
    pub caps_lock: bool,
    /// True if AltGr (Right Alt / Ctrl+Alt) was active.
    pub altgr: bool,
    /// Number of UTF-16 code units / Backspace steps produced in the target app
    /// (usually 1, 0 for dead keys, or 2 for ligatures like Arabic `لا`).
    pub produced_len: u8,
}

/// Stack-allocated fixed buffer of physical keystrokes for the active word.
pub struct KeyBuffer {
    keys: [KeyStroke; MAX_WORD_KEYS],
    len: usize,
    overflowed: bool,
}

impl Default for KeyBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyBuffer {
    pub const fn new() -> Self {
        Self {
            keys: [KeyStroke {
                scancode: 0,
                shift: false,
                caps_lock: false,
                altgr: false,
                produced_len: 0,
            }; MAX_WORD_KEYS],
            len: 0,
            overflowed: false,
        }
    }

    pub fn push(&mut self, key: KeyStroke) {
        if self.overflowed {
            return;
        }
        if self.len < MAX_WORD_KEYS {
            self.keys[self.len] = key;
            self.len += 1;
        } else {
            self.overflowed = true;
        }
    }

    pub fn pop(&mut self) -> Option<KeyStroke> {
        if self.overflowed {
            self.clear();
            return None;
        }
        if self.len > 0 {
            self.len -= 1;
            let k = self.keys[self.len];
            self.zero_slot(self.len);
            Some(k)
        } else {
            None
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[KeyStroke] {
        &self.keys[..self.len]
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn is_overflowed(&self) -> bool {
        self.overflowed
    }

    /// Total Backspace presses required to erase all characters currently in the buffer.
    pub fn total_backspace_count(&self) -> usize {
        self.keys[..self.len]
            .iter()
            .map(|k| k.produced_len as usize)
            .sum()
    }

    /// Securely wipe all keystroke data in RAM and reset the buffer.
    pub fn clear(&mut self) {
        for i in 0..MAX_WORD_KEYS {
            self.zero_slot(i);
        }
        self.len = 0;
        self.overflowed = false;
    }

    #[inline]
    fn zero_slot(&mut self, idx: usize) {
        let slot = &mut self.keys[idx];
        // SAFETY: `KeyStroke` is a plain-old-data `Copy` struct with no drop glue.
        let bytes = unsafe {
            core::slice::from_raw_parts_mut(
                slot as *mut KeyStroke as *mut u8,
                core::mem::size_of::<KeyStroke>(),
            )
        };
        wipe::zero_bytes(bytes);
    }
}

impl Drop for KeyBuffer {
    fn drop(&mut self) {
        self.clear();
    }
}
