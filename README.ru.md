<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="assets/logo-light.svg" />
  <img alt="Layo" src="assets/logo-light.svg" width="210" />
</picture>

<p><strong>Сверхлёгкий, приватный, кроссплатформенный автоматический переключатель раскладки клавиатуры.</strong></p>

<p>
  <a href="README.md">🇬🇧 English</a> &nbsp;·&nbsp; <strong>🇷🇺 Русский</strong>
</p>

<p>
  <a href="https://github.com/TheDucklet/layo/actions/workflows/ci.yml"><img src="https://github.com/TheDucklet/layo/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/TheDucklet/layo/releases"><img src="https://img.shields.io/github/v/release/TheDucklet/layo?display_name=tag&color=18181b" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-18181b.svg" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/RAM-~1.5%20MB-18181b.svg" alt="RAM ~1.5 MB" />
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-18181b.svg" alt="Platforms" />
</p>

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/demo-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="assets/demo-light.svg" />
  <img alt="Демонстрация Layo" src="assets/demo-light.svg" width="700" />
</picture>

</div>

---

## Зачем нужен Layo?

Забыл переключить раскладку и набрал `ghbdtn` вместо `привет`, `k.,k.` вместо `люблю`, `sghl` вместо `سلام` или `dkssud` вместо `안녕`?

**Layo** распознаёт ошибочную раскладку за **< 0.1 мс**, сам переключает язык в ОС, атомарно заменяет слово и на секунду показывает аккуратную капсулу **`EN → RU`** прямо над курсором — без телеметрии, навязанных сервисов в установщике и тяжёлых рантаймов на 50+ МБ.

- **~1.5 МБ RAM** в активном фоновом режиме (бинарник демона ~530 КБ, **0% CPU** в простое).
- **Никаких зависимостей для пользователя** — один готовый нативный файл. Не нужно ставить Rust, .NET, Python или VC++ Redistributable.
- **Динамическая поддержка любых раскладок ОС** — программа сама считывает таблицу клавиш напрямую из ОС (`ToUnicodeEx`, `UCKeyTranslate`, `XKB`). Из коробки встроено **25+ компактных языковых моделей** (латиница, кириллица, арабский/иврит/фарси RTL, греческий, армянский, грузинский, тайский, **корейский Hangul 2-bulsik** со встроенной композицией слогов, а также передача **китайского Pinyin и японского Romaji** в системный IME).
- **Удобство без ложных срабатываний:**
  - **Автоисправление + отмена 1 клавишей:** нажми `Esc` сразу после автозамены — слово вернётся обратно и автоматически попадёт в локальный `ignore.txt`.
  - **Режим «Только переключение + капсула»:** не трогает набранный текст, а просто переключает язык для следующего слова.
  - **Ручной хоткей (`Pause`):** конвертирует последнее слово или любую выделенную фразу по нажатию.
  - **Умная защита контекста:** автоматическая пауза в полях паролей, полноэкранных играх и программах разработки (`Code.exe`, `WindowsTerminal.exe`, `cmd.exe` по умолчанию в ручном режиме).
- **Изолированное окно настроек:** фоновый демон вообще не подгружает GUI-фреймворки. При нажатии **Settings...** в трее запускается отдельный процесс (`layo --settings`), который полностью выгружается из памяти после закрытия.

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
