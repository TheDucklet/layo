//! Secure volatile memory wiping for keystroke buffers.
//! Ensures typed keystrokes are zeroed in RAM immediately after use and cannot be
//! optimized away by the compiler.

use core::ptr;

/// Overwrite a mutable byte slice with zeros using volatile writes.
#[inline]
pub fn zero_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` is a valid, aligned mutable reference to a single byte in `buf`.
        unsafe {
            ptr::write_volatile(b as *mut u8, 0);
        }
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

/// Overwrite a `String`'s backing buffer with zeros before clearing it.
#[inline]
pub fn zero_string(s: &mut String) {
    // SAFETY: We immediately call `clear()` after zeroing the backing bytes, so UTF-8
    // invariants are preserved (empty string is valid UTF-8).
    unsafe {
        zero_bytes(s.as_bytes_mut());
    }
    s.clear();
}
