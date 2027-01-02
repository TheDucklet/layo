<div align="center">

<a href="assets/logo-dark.svg#gh-dark-mode-only"><img alt="Layo" src="assets/logo-dark.svg#gh-dark-mode-only" width="180" /></a><a href="assets/logo-light.svg#gh-light-mode-only"><img alt="Layo" src="assets/logo-light.svg#gh-light-mode-only" width="180" /></a>

<p><strong>Ultra-lightweight (~2 MB RAM), 100% offline, cross-platform automatic keyboard layout switcher written in Rust.</strong></p>

<p>
  <a href="README.md">🇷🇺 Русский</a> &nbsp;·&nbsp; <strong>🇬🇧 English</strong>
</p>

<p>
  <a href="https://github.com/TheDucklet/layo/releases/latest"><img src="https://img.shields.io/github/v/release/TheDucklet/layo?display_name=tag&color=18181b" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-PolyForm%20Noncommercial%201.0-18181b.svg" alt="PolyForm Noncommercial License 1.0.0" /></a>
  <img src="https://img.shields.io/badge/RAM-~2%20MB-18181b.svg" alt="RAM ~2 MB" />
  <img src="https://img.shields.io/badge/offline-100%25-18181b.svg" alt="100% Offline" />
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20(X11%20%2B%20Wayland)-18181b.svg" alt="Platforms" />
</p>

<p>
  <a href="https://github.com/TheDucklet/layo/releases/latest/download/layo-windows-x86_64.exe"><strong>⬇ Windows (.exe)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/TheDucklet/layo/releases/latest/download/layo-macos-arm64"><strong>⬇ macOS (Apple Silicon)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/TheDucklet/layo/releases/latest/download/layo-macos-x86_64"><strong>⬇ macOS (Intel)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/TheDucklet/layo/releases/latest/download/layo-linux-x86_64"><strong>⬇ Linux (X11 + Wayland)</strong></a>
</p>

<br />

<a href="assets/demo-dark.svg#gh-dark-mode-only"><img alt="Layo Demo" src="assets/demo-dark.svg#gh-dark-mode-only" width="700" /></a><a href="assets/demo-light.svg#gh-light-mode-only"><img alt="Layo Demo" src="assets/demo-light.svg#gh-light-mode-only" width="700" /></a>

</div>

---

## Why Layo?

Forgot to switch your keyboard layout and typed `ghbdtn` instead of `привет`, `ццц.нфтвуч.кг` instead of `www.yandex.ru`, `sghl` instead of `سلام`, or `dkssud` instead of `안녕`?

**Layo** catches mistyped layouts in **< 0.1 ms**, switches your OS layout, replaces the word atomically, flashes a subtle **1–2 px ambient screen-edge glow** (emerald green on switch, coral red on Undo, luminous white on fix), and plays a crisp **45 ms synthesized chime** — with zero bloatware, zero telemetry, and zero 50 MB runtimes.

- **~2 MB RAM** in active background mode (**0% CPU** at idle).
- **Zero dependencies for end users** — download a single native executable and run. No Rust, .NET, Python, or VC++ Redistributable required.
- **Autostart out of the box** — toggleable right at the top of Settings → General.
- **Dynamic OS Layout Support** — reads physical keymaps directly from your OS (`ToUnicodeEx`, `UCKeyTranslate`, `XKB`, `evdev`) and hot-reloads live. Ships with **25 compact `LYO2` language models** trained on 50,000-word corpora (Latin, Cyrillic, Arabic/Hebrew/Persian RTL, Greek, Armenian, Georgian, Thai, **Korean Hangul 2-bulsik**, and **Chinese Pinyin / Japanese Romaji** IME handoff). Only your active OS layouts are loaded in memory.
- **Smart Typing UX Without False Positives:**
  - **Wrong-Layout URL & Domain Fix:** Automatically converts `ццц.нфтвуч.кг` / `цццюнфтвучюкг` → `www.yandex.ru`, `пщщпду.сщь` → `google.com`, `пшерги.сщь` → `github.com`, `реезы://пшерги.сщь` → `https://github.com` on `Enter` or `Space` (valid Latin URLs stay untouched).
  - **Auto-Capitalize After Sentence Punctuation:** Capitalizes the next word after `. `, `! `, `? `, while cleanly skipping abbreviations (`e.g.`, `dr.`, `т.д.`), numbered lists (`1. `), and URLs.
  - **Dual-Mode Snippets with Dynamic Placeholders:** Prefix auto-complete (`vect` / `vecto` / `vector` → `Vector Technologies LLC`, default) or exact short trigger (`addr` → full address), with live `{date}`, `{time}`, `{datetime}`, `{iso}`, and `{clip}` variables.
  - **1–2 px Screen-Edge Flash + Instant `< 5 ms` Persistent `waveOut` Audio + Opt-in Scroll Lock LED:** Zero-delay visual & acoustic cues across Windows, macOS, and Linux.
  - **Collapse Extra Spaces + Two-Initial-Caps Fix (`THanks` → `Thanks`, `ПРивет` → `Привет`):** Removes accidental double spaces between words (preserving line-start indentation) and fixes delayed Shift release without touching acronyms or `iPHONE`.
  - **50k-Word Protected Typo Fix, Smart Russian Auto-`ё` & One-File Backup Export/Import:** Inflection-ending & acronym shield keeps Russian `-у`/`-ю` declensions and acronyms untouched, restores `ё` on 350 unambiguous words, and exports/imports full `.toml` backups via native OS dialogs.
  - **Convert Whole Last Line (`Shift+Pause`), Cycle Case (`Ctrl+Shift+U`), & Opt-in Double-Shift:** Convert up to 8 recent words without highlighting, toggle `hello → HELLO → Hello`, or double-tap Shift.
  - **Zero-Blocker Safety Guards:** `Ctrl+Z` / `Cmd+Z` atomic Undo with auto-learning, retroactive 1-letter merge (`z ghbdtn` → `я привет`), mid-word suffix edit guard, hardware-verified CapsLock fix (immune to `iPHONE`), opt-in typo fix & mandatory auto-hyphen, 4-signal gaming & password field auto-pause, and a clean searchable App Picker excluding Windows system utilities.

> **Platform Support:**
> - **Windows:** `WH_KEYBOARD_LL` + 1–2 px edge glow / Sonoma bubble + synthesized chimes + High-DPI tray + Settings UI.
> - **macOS (Apple Silicon & Intel):** `CGEventTap` + Carbon `TIS`/`UCKeyTranslate` + `Cmd+Z` + `IsSecureEventInputEnabled` + LaunchAgent.
> - **Linux (X11 + Wayland):** X11 (`XRecord` + `XKB` + `XTest`) and native **Wayland** (`evdev` + `/dev/uinput`) with automatic Polkit (`pkexec`) GUI permission prompt.

---

## Comparison

| Feature | **Layo** | Punto Switcher | Caramba Switcher | Mahou | EveryLang |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **Source-Available (Free for personal use)** | ✅ | ❌ | ❌ | ✅ | ❌ |
| **100% Offline / Zero Telemetry** | ✅ | ❌ | ❌ | ✅ | ⚠️ |
| **No Bundled Bloatware / Subscriptions** | ✅ | ❌ | ❌ (Pro) | ✅ | ❌ (Pro) |
| **Background RAM** | **~2 MB** | ~25–60 MB | ~20–40 MB | ~25–50 MB | ~40–90 MB |
| **Win / macOS / Linux (X11 + Wayland)** | ✅ | Win / macOS | Win / macOS | Win only | Win only |
| **Snippets + Auto-Cap + URL Fix** | ✅ | Partial | ❌ | Snippets | Partial |
| **1–2 px Edge Glow + 45 ms Chime** | ✅ | Sound | ❌ | Sound / flag | Sound |

---

## Installation

### One-Line Install (with SHA256 Verification)

**Windows (PowerShell):**
```powershell
irm https://raw.githubusercontent.com/TheDucklet/layo/main/packaging/install.ps1 | iex
```

**macOS / Linux:**
```bash
curl -fsSL https://raw.githubusercontent.com/TheDucklet/layo/main/packaging/install.sh | sh
```

### Or Download Manually

Grab the standalone binary from [**GitHub Releases**](https://github.com/TheDucklet/layo/releases/latest):

- **Windows (`x86_64`):** Download `layo-windows-x86_64.exe` and double-click.
- **macOS (`arm64` / `x86_64`):** Download `layo-macos-arm64` (Apple Silicon) or `layo-macos-x86_64`, grant Accessibility permission once, and run.
- **Linux (`x86_64`, X11 + Wayland):** Download `layo-linux-x86_64` (`chmod +x layo-linux-x86_64 && ./layo-linux-x86_64`). On Wayland, Layo automatically prompts via Polkit (`pkexec`) on first run.

---

## Security & Privacy

1. **Zero Network Code:** `layo-core` has zero external dependencies and neither the core nor daemon links any HTTP/TCP/UDP crate.
2. **Zero Disk Persistence of Keystrokes:** Keys stay only in a fixed 64-slot stack buffer wiped via volatile writes (`crates/core/src/wipe.rs`).
3. **Password Field Protection:** Automatically bypasses secure inputs (`ES_PASSWORD` on Windows, `IsSecureEventInputEnabled()` on macOS).
4. **Reproducible CI Releases:** Every binary is built directly from public source on GitHub Actions with `SHA256SUMS.txt`.

---

## Building from Source

```bash
git clone https://github.com/TheDucklet/layo.git
cd layo
cargo test --workspace
cargo build --release -p layo
```

---

## License

> Required Notice: Copyright 2026–2027 Nikita (TheDucklet) (https://github.com/TheDucklet/layo)

- **Personal & noncommercial use:** free under the [**PolyForm Noncommercial License 1.0.0**](LICENSE) (personal computers, study, hobby projects, educational & noncommercial organizations).
- **Commercial use (companies, enterprise deployment, bundling or reselling in commercial products):** requires a separate commercial license — see [**COMMERCIAL_LICENSE.md**](COMMERCIAL_LICENSE.md) to contact the author.

© [Nikita (TheDucklet)](https://github.com/TheDucklet)
