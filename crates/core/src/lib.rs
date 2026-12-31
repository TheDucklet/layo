//! `layo-core` — Platform-independent keyboard layout detection and switching engine.
//! Zero external dependencies, zero network code, zero disk persistence of typed text.

pub mod buffer;
pub mod config;
pub mod detector;
pub mod engine;
pub mod keymap;
pub mod packs;
pub mod rules;
pub mod snippets;
pub mod wipe;
