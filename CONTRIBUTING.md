# Contributing to Layo

Thank you for your interest in contributing to **Layo**!

## Architecture Overview

- `crates/core` (`layo-core`): 100% OS-independent detection engine, keymap tables, N-gram `LYO1` reader, Hangul composer, CJK syllable validators, rules, and config parser. **Keep zero external dependencies here.**
- `crates/platform` (`layo-platform`): OS backends (`windows/`, `macos/`, `linux/`).
- `crates/settings-ui` (`layo-settings-ui`): On-demand Settings UI process spawned only on `--settings`.
- `crates/app` (`layo`): Thin CLI & daemon entrypoint.
- `tools/build_lang_packs.py`: Offline build-time `.lang` pack compiler.

## Running Tests Locally

```bash
# Recompile binary language packs (optional)
python tools/build_lang_packs.py

# Run core detection & safety tests
cargo test -p layo-core

# Build minimal headless daemon
cargo build --release -p layo --no-default-features

# Build full binary with on-demand Settings UI
cargo build --release -p layo
```

## Adding a New Language Pack

1. Add a frequency corpus or seed vocabulary for the ISO 639-1 language code in `tools/build_lang_packs.py`.
2. Run `python tools/build_lang_packs.py` to generate `assets/lang/<code>.lang`.
3. Register the file in `crates/core/src/packs.rs` and add unit tests in `crates/core/tests/engine_tests.rs`.

## Strict Rules

- **No network crates** in `layo-core` or the daemon path.
- **No heavy runtimes** (Tokio, Electron, Qt) in the background daemon — keep Private RAM **≤ 2 MB**.
- Ensure `cargo test -p layo-core` passes before opening a PR.
