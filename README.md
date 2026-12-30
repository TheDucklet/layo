<div align="center">

<a href="assets/logo-dark.svg#gh-dark-mode-only"><img alt="Layo" src="assets/logo-dark.svg#gh-dark-mode-only" width="180" /></a><a href="assets/logo-light.svg#gh-light-mode-only"><img alt="Layo" src="assets/logo-light.svg#gh-light-mode-only" width="180" /></a>

<p><strong>Ultra-lightweight, 100% offline, cross-platform automatic keyboard layout switcher.</strong></p>

<p>
  <strong>🇬🇧 English</strong> &nbsp;·&nbsp; <a href="README.ru.md">🇷🇺 Русский</a>
</p>

<p>
  <a href="https://github.com/TheDucklet/layo/releases/latest"><img src="https://img.shields.io/github/v/release/TheDucklet/layo?display_name=tag&color=18181b" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-18181b.svg" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/RAM-%3C2%20MB-18181b.svg" alt="RAM < 2 MB" />
  <img src="https://img.shields.io/badge/offline-100%25-18181b.svg" alt="100% Offline" />
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-18181b.svg" alt="Platforms" />
</p>

<p>
  <a href="https://github.com/TheDucklet/layo/releases/latest/download/layo-windows-x86_64.exe"><strong>⬇ Download for Windows (.exe)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/TheDucklet/layo/releases/latest">All Releases &amp; Checksums</a>
</p>

<br />

<a href="assets/demo-dark.svg#gh-dark-mode-only"><img alt="Layo Demo" src="assets/demo-dark.svg#gh-dark-mode-only" width="700" /></a><a href="assets/demo-light.svg#gh-light-mode-only"><img alt="Layo Demo" src="assets/demo-light.svg#gh-light-mode-only" width="700" /></a>

</div>

---

## Why Layo?

Forgot to switch your keyboard layout and typed `ghbdtn` instead of `привет`, `sghl` instead of `سلام`, or `dkssud` instead of `안녕`?

**Layo** catches mistyped layouts in **< 0.1 ms**, switches your OS layout, replaces the word atomically, and flashes a subtle non-intrusive **`EN → RU`** capsule right above your cursor — without bloatware, telemetry, installers bundling unrelated apps, or 50 MB runtimes.

- **~1.5 MB RAM** in active background mode (~530 KB standalone daemon binary, **0% CPU** at idle).
- **Zero dependencies for end users** — download a single native executable and run. No Rust, .NET, Python, or VC++ Redistributable required.
- **Dynamic OS Layout Support** — reads physical keymaps directly from your OS (`ToUnicodeEx`, `UCKeyTranslate`, `XKB`) and hot-reloads automatically when you add a new language in OS settings. Ships with **25 compact `LYO2` language models** trained on 50,000-word frequency corpora (Latin, Cyrillic, Arabic/Hebrew/Persian RTL, Greek, Armenian, Georgian, Thai, **Korean Hangul 2-bulsik** syllable composition, and **Chinese Pinyin / Japanese Romaji** native IME handoff). Only your active OS layouts are loaded in memory.
- **Zero-Blocker UX:**
  - **Auto-Fix + `Ctrl+Z` / `Cmd+Z` Undo:** Press `Ctrl+Z` (macOS: `Cmd+Z`) right after an auto-switch to revert the word, restore the layout, and automatically add it to your local `ignore.txt`.
  - **Retroactive 1-Letter Merge:** Forgot layout on a short word like `z ghbdtn` or `f rfr` or `ш ерштл`? As soon as the next word switches, Layo fixes both (`я привет`, `а как`, `i think`).
  - **Mid-Word / Suffix Edit Guard:** Go back to fix the ending of a word (`адм` + `ин`, `красив` + `ая`) via mouse, arrows, or Backspace — Layo never corrupts the ending.
  - **Hardware-Verified CapsLock Fix:** Accidentally left CapsLock ON and typed `пРИВЕТ` or `hELLO`? Layo fixes it to `Привет` / `Hello` and turns CapsLock OFF — while intentional mixed-case words like `iPHONE` / `iOS` / `eBay` are 100% untouched.
  - **Hyphens, Slang & Trailing Punctuation:** Handles hyphenated words (`ult-nj` → `где-то`), everyday chat slang, and both shifted & direct trailing punctuation (`cjukfcty&` or `cjukfcty?` → `согласен?`, `ghbdtn/` → `привет.`, `ghbdtn!` → `привет!`, `(ghbdtn)` → `(привет)`).
  - **Opt-in Typo Fix & Smart Auto-Hyphen (OFF by default):** Enable in Settings → General for Damerau-Levenshtein-1 slip correction across 15,000+ everyday words (`поробовал` → `попробовал`, `начаьт` → `начать`, `првиет` → `привет`) and closed-class mandatory hyphenation for both spaced and merged forms (`что то` / `чтото` → `что-то`, `где то` / `гдето` → `где-то`, `из за` / `изза` → `из-за`, never touching loose pairs like `супер дупер`).
  - **Sonoma-Style Micro-Bubble (`EN→RU` or `RU`):** Compact `46×17 px` bubble with soft shadow floating top-right above the replaced word, auto-matching the dark/light background behind your cursor.
  - **Manual Hotkey (`Ctrl+Shift+Space` or `Pause`):** Convert the last word or any highlighted phrase on demand — works on every laptop without a Pause key.
  - **4-Signal Gaming & Context Guard:** Automatically pauses (with zero popups!) in exclusive D3D fullscreen, borderless fullscreen, cursor-locked 3D games (`ClipCursor`), Steam/Epic/Riot/Roblox/Battle.net paths, WASD hold-repeats, password fields, and developer apps (`Code.exe`, `WindowsTerminal.exe`, `cmd.exe`).
- **Localized On-Demand Settings UI:** Automatically matches your OS display language (EN / RU / UK / DE / ES / FR / ZH / AR) with System/Light/Dark theme, instant auto-save, shortcut recorder, and live phrase Test Lab. Click the tray icon (or launch `layo` again) to open; exits completely on close so the daemon retains **0 bytes** of GUI memory.

> **Platform Support:** **Windows** (`WH_KEYBOARD_LL` + lazy MSAA caret + Sonoma Bubble OSD + High-DPI tray + Settings UI), **macOS** (`CGEventTap` + Carbon `TIS`/`UCKeyTranslate` + `Cmd+Z` + `IsSecureEventInputEnabled`), and **Linux X11** (`XRecord` + `XKB` + `XTest` + `Ctrl+Z`). *(Wayland blocks global keystroke sniffing by design; use XWayland/X11.)*

---

## Comparison

| Feature | **Layo** | Punto Switcher | Mahou | XNeur |
| :--- | :---: | :---: | :---: | :---: |
| **Open Source (MIT)** | ✅ | ❌ | ✅ | ✅ |
| **Zero Telemetry / 100% Offline** | ✅ | ❌ | ✅ | ✅ |
| **No Bundled Bloatware** | ✅ | ❌ | ✅ | ✅ |
| **Background RAM** | **~1.5 MB** | ~25–60 MB | ~25–50 MB | ~15–30 MB |
| **Cross-Platform (Win / macOS / Linux)** | ✅ | Win / macOS | Windows only | Linux X11 only |
| **25+ Languages (incl. RTL, Hangul, CJK)** | ✅ | Limited | Manual | Limited |
| **Floating Cursor Capsule (`EN → RU`)** | ✅ | ❌ | ❌ | ❌ |

---

## Installation

### Download Pre-built Binaries (No Rust Required)

Grab the latest standalone binary for your OS from [**GitHub Releases**](https://github.com/TheDucklet/layo/releases):

- **Windows (`x86_64`):** Download `layo-windows-x86_64.exe` and double-click — it sits quietly in your system tray.
- **macOS (`arm64` / `x86_64`):** Download `layo-macos-arm64` (Apple Silicon) or `layo-macos-x86_64`, grant Accessibility permission once, and run.
- **Linux (`x86_64`):** Download `layo-linux-x86_64` (`chmod +x layo-linux-x86_64 && ./layo-linux-x86_64`).

### CLI Flags

```bash
layo                   # Start background daemon with system tray
layo --headless        # Start background daemon without tray icon
layo --settings        # Open on-demand Settings window (exits on close)
layo --layouts         # Inspect detected OS keyboard layouts
layo --check-word TEXT # Test detection on a word using live OS layouts
```

---

## Security & Privacy ("Is this a keylogger?")

Any software that observes keyboard events deserves strict scrutiny. Layo is engineered to be **provably safe**:

1. **Zero Network Code:** `layo-core` has **zero** external dependencies, and neither the core nor the daemon links any HTTP/TCP/UDP crate. Verify directly in [`Cargo.toml`](Cargo.toml).
2. **Zero Disk Persistence of Keystrokes:** Typed physical keys live only in a fixed 64-slot stack buffer (`[KeyStroke; 64]`) and are overwritten via volatile memory writes (`crates/core/src/wipe.rs`) on every word boundary, mouse click, window switch, or password field.
3. **Password Field Protection:** Automatically detects secure inputs (`ES_PASSWORD` on Windows, `IsSecureEventInputEnabled()` on macOS) and immediately wipes the buffer.
4. **Reproducible CI Releases:** Every release binary is compiled directly from public source on GitHub Actions with `SHA256SUMS.txt`.

---

## Architecture

```text
crates/
├── core/         # Platform-independent engine (0 deps): KeyBuffer, LayoutTable, LYO2 N-grams, Hangul, CJK FSM
├── platform/     # OS backends: Windows (Win32 hooks/OSD/tray), macOS (CGEventTap/TIS), Linux (X11/Wayland)
├── settings-ui/  # Isolated on-demand Settings window (runs only on --settings, 0 daemon RAM)
└── app/          # Thin binary entrypoint
tools/
└── build_lang_packs.py  # Offline compiler generating 25 compact binary LYO2 .lang models (read-only .rdata, 0 B Private RAM)
```

---

## Building from Source (Developers)

```bash
git clone https://github.com/TheDucklet/layo.git
cd layo

# Run unit tests (EN/RU/DE/AR/HE/KO/CJK + anti-false-positive & safety checks)
cargo test -p layo-core

# Build minimal standalone daemon (~530 KB on Windows)
cargo build --release -p layo --no-default-features

# Build full binary with on-demand Settings UI
cargo build --release -p layo
```

---

## License

MIT © [Nikita (TheDucklet)](https://github.com/TheDucklet)
