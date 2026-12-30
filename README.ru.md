<div align="center">

<a href="assets/logo-dark.svg#gh-dark-mode-only"><img alt="Layo" src="assets/logo-dark.svg#gh-dark-mode-only" width="180" /></a><a href="assets/logo-light.svg#gh-light-mode-only"><img alt="Layo" src="assets/logo-light.svg#gh-light-mode-only" width="180" /></a>

<p><strong>Сверхлёгкий, 100% офлайн, кроссплатформенный автоматический переключатель раскладки клавиатуры.</strong></p>

<p>
  <a href="README.md">🇬🇧 English</a> &nbsp;·&nbsp; <strong>🇷🇺 Русский</strong>
</p>

<p>
  <a href="https://github.com/TheDucklet/layo/releases/latest"><img src="https://img.shields.io/github/v/release/TheDucklet/layo?display_name=tag&color=18181b" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-18181b.svg" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/RAM-%3C2%20MB-18181b.svg" alt="RAM < 2 MB" />
  <img src="https://img.shields.io/badge/offline-100%25-18181b.svg" alt="100% Offline" />
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-18181b.svg" alt="Platforms" />
</p>

<p>
  <a href="https://github.com/TheDucklet/layo/releases/latest/download/layo-windows-x86_64.exe"><strong>⬇ Скачать для Windows (.exe)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/TheDucklet/layo/releases/latest">Все релизы и SHA256</a>
</p>

<br />

<a href="assets/demo-dark.svg#gh-dark-mode-only"><img alt="Демонстрация Layo" src="assets/demo-dark.svg#gh-dark-mode-only" width="700" /></a><a href="assets/demo-light.svg#gh-light-mode-only"><img alt="Демонстрация Layo" src="assets/demo-light.svg#gh-light-mode-only" width="700" /></a>

</div>

---

## Зачем нужен Layo?

Забыл переключить раскладку и набрал `ghbdtn` вместо `привет`, `k.,k.` вместо `люблю`, `sghl` вместо `سلام` или `dkssud` вместо `안녕`?

**Layo** распознаёт ошибочную раскладку за **< 0.1 мс**, сам переключает язык в ОС, атомарно заменяет слово и на секунду показывает аккуратную капсулу **`EN → RU`** прямо над курсором — без телеметрии, навязанных сервисов в установщике и тяжёлых рантаймов на 50+ МБ.

- **~1.5 МБ RAM** в активном фоновом режиме (бинарник демона ~530 КБ, **0% CPU** в простое).
- **Никаких зависимостей для пользователя** — один готовый нативный файл. Не нужно ставить Rust, .NET, Python или VC++ Redistributable.
- **Динамическая поддержка любых раскладок ОС** — программа сама считывает таблицу клавиш напрямую из ОС (`ToUnicodeEx`, `UCKeyTranslate`, `XKB`) и автоматически подхватывает новые языки без перезапуска. Встроено **25 компактных `LYO2`-моделей**, обученных на реальных 50 000-словных частотных корпусах (латиница, кириллица, арабский/иврит/фарси RTL, греческий, армянский, грузинский, тайский, **корейский Hangul 2-bulsik**, **китайский Pinyin и японский Romaji**). В памяти активны только раскладки, реально установленные в твоей ОС.
- **Удобство без ложных срабатываний:**
  - **Автоисправление + отмена по `Ctrl+Z` (`Cmd+Z` на macOS):** нажми `Ctrl+Z` сразу после автозамены — слово и раскладка вернутся обратно, а слово автоматически попадёт в локальный `ignore.txt`.
  - **Учёт 1-буквенных слов (`z ghbdtn` → `я привет`):** если перед переключённым словом было `z`, `f`, `d`, `ш` и т.п., Layo исправит оба слова сразу (`я привет`, `а как`, `в городе`, `i think`).
  - **Защита дописывания окончаний:** если вернуться мышью, стрелками или `Backspace` в конец слова (`адм` + `ин`, `красив` + `ая`), Layo не испортит дописанное окончание.
  - **Умный фикс случайного CapsLock:** если CapsLock забыт включённым и вышло `пРИВЕТ` / `hELLO`, Layo исправит на `Привет` / `Hello` и выключит CapsLock — при этом `iPHONE` / `iOS` / `eBay` с выключенным CapsLock никогда не трогаются.
  - **Дефисы, сленг и знаки препинания:** понимает живой сленг, слова через дефис (`ult-nj` → `где-то`) и оба варианта пунктуации в конце слова (`cjukfcty&` и `cjukfcty?` → `согласен?`, `ghbdtn/` → `привет.`, `ghbdtn!` → `привет!`, `(ghbdtn)` → `(привет)`).
  - **Опционально (выкл. по умолчанию):** аккуратное исправление опечаток (`првиет` → `привет`) и обязательный авто-дефис (`где то` → `где-то`, `из за` → `из-за`, не трогая свободные пары вроде `супер дупер`).
  - **Микро-баббл в стиле macOS Sonoma (`EN→RU` или `RU`):** аккуратный бейдж `46×17 px` с мягкой тенью справа сверху над словом, сам подстраивающийся под светлый/тёмный фон приложения под курсором.
  - **Ручной хоткей (`Ctrl+Shift+Space` или `Pause`):** работает на любых ноутбуках без клавиши `Pause` — конвертирует выделенную фразу или последнее слово.
  - **4-уровневая защита в играх и паролях:** автоматическая пауза без единого всплывающего окна в эксклюзивном D3D fullscreen, безрамочных играх, играх с захватом курсора (`ClipCursor`), играх из Steam/Epic/Riot/Roblox/Battle.net, при удержании WASD, в полях паролей и IDE (`Code.exe`, `WindowsTerminal.exe`, `cmd.exe`).
- **Локализованное окно настроек по запросу:** автоматически подстраивается под язык системы (RU / EN / UK / DE / ES / FR / ZH / AR) и светлую/тёмную тему, с автосохранением, записью хоткеев и живой Тест-лабораторией. Левый клик по иконке **L** в трее открывает настройки; при закрытии процесс полностью выгружается (**0 байт** в RAM демона).

> **Поддержка платформ:** **Windows** (`WH_KEYBOARD_LL` + ленивый MSAA + Sonoma-баббл + High-DPI трей + Settings UI), **macOS** (`CGEventTap` + Carbon `TIS`/`UCKeyTranslate` + `Cmd+Z` + `IsSecureEventInputEnabled`), **Linux X11** (`XRecord` + `XKB` + `XTest` + `Ctrl+Z`). *(Чистый Wayland блокирует глобальный перехват клавиш на уровне протокола — используйте XWayland/X11.)*

---

## Сравнение с аналогами

| Параметр | **Layo** | Punto Switcher | Mahou | XNeur |
| :--- | :---: | :---: | :---: | :---: |
| **Open Source (MIT)** | ✅ | ❌ | ✅ | ✅ |
| **Без телеметрии / 100% офлайн** | ✅ | ❌ | ✅ | ✅ |
| **Без навязанного софта** | ✅ | ❌ | ✅ | ✅ |
| **Потребление RAM в фоне** | **~1.5 МБ** | ~25–60 МБ | ~25–50 МБ | ~15–30 МБ |
| **Кроссплатформенность (Win / macOS / Linux)** | ✅ | Win / macOS | Только Windows | Только Linux X11 |
| **25+ языков (вкл. RTL, Hangul, CJK)** | ✅ | Ограниченно | Вручную | Ограниченно |
| **Плавающая капсула над курсором (`EN → RU`)** | ✅ | ❌ | ❌ | ❌ |

---

## Установка

### Готовые сборки (Rust НЕ нужен)

Скачай готовый автономный файл для своей ОС из раздела [**GitHub Releases**](https://github.com/TheDucklet/layo/releases):

- **Windows (`x86_64`):** скачай `layo-windows-x86_64.exe` и просто запусти — появится аккуратная иконка в трее.
- **macOS (`arm64` / `x86_64`):** скачай `layo-macos-arm64` (Apple Silicon) или `layo-macos-x86_64`, один раз выдай разрешение Accessibility и запускай.
- **Linux (`x86_64`):** скачай `layo-linux-x86_64` (`chmod +x layo-linux-x86_64 && ./layo-linux-x86_64`).

### Аргументы командной строки

```bash
layo                   # Запуск фонового демона с иконкой в трее
layo --headless        # Запуск демона без иконки в трее
layo --settings        # Открыть окно настроек (выгружается при закрытии)
layo --layouts         # Показать найденные раскладки клавиатуры ОС
layo --check-word TEXT # Проверить определение языка на конкретном слове
```

---

## Безопасность и приватность («Это не кейлоггер?»)

Любая утилита, работающая с клавиатурой, должна быть прозрачной. Layo спроектирован так, чтобы его приватность можно было **проверить по коду**:

1. **Ноль сетевого кода:** у ядра `layo-core` вообще нет внешних зависимостей, а в демоне нет ни одного сетевого крейта (HTTP/TCP/UDP) — легко проверить в [`Cargo.toml`](Cargo.toml).
2. **Нажатия никогда не пишутся на диск:** физические клавиши хранятся только в фиксированном буфере `[KeyStroke; 64]` на стеке и принудительно зануляются в памяти (`crates/core/src/wipe.rs`) после каждого слова, клика мыши, смены окна или поля пароля.
3. **Защита полей паролей:** автоматический обход защищённых полей (`ES_PASSWORD` в Windows, `IsSecureEventInputEnabled()` в macOS).
4. **Прозрачные сборки в CI:** все релизы компилируются напрямую из открытого кода в GitHub Actions с контрольными суммами `SHA256SUMS.txt`.

---

## Сборка из исходников (для разработчиков)

```bash
git clone https://github.com/TheDucklet/layo.git
cd layo

# Запуск юнит-тестов (EN/RU/DE/AR/HE/KO/CJK + защита от ложных срабатываний)
cargo test -p layo-core

# Минимальный фоновый демон (~530 КБ на Windows)
cargo build --release -p layo --no-default-features

# Полная сборка с окном настроек по запросу
cargo build --release -p layo
```

---

## Лицензия

MIT © [Nikita (TheDucklet)](https://github.com/TheDucklet)
