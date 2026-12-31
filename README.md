<div align="center">

<a href="assets/logo-dark.svg#gh-dark-mode-only"><img alt="Layo" src="assets/logo-dark.svg#gh-dark-mode-only" width="180" /></a><a href="assets/logo-light.svg#gh-light-mode-only"><img alt="Layo" src="assets/logo-light.svg#gh-light-mode-only" width="180" /></a>

<p><strong>Сверхлёгкий (~2 МБ RAM), 100% офлайн, кроссплатформенный автоматический переключатель раскладки клавиатуры на Rust.</strong></p>

<p>
  <strong>🇷🇺 Русский</strong> &nbsp;·&nbsp; <a href="README.en.md">🇬🇧 English</a>
</p>

<p>
  <a href="https://github.com/TheDucklet/layo/releases/latest"><img src="https://img.shields.io/github/v/release/TheDucklet/layo?display_name=tag&color=18181b" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-18181b.svg" alt="MIT License" /></a>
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

<a href="assets/demo-dark.svg#gh-dark-mode-only"><img alt="Демонстрация Layo" src="assets/demo-dark.svg#gh-dark-mode-only" width="700" /></a><a href="assets/demo-light.svg#gh-light-mode-only"><img alt="Демонстрация Layo" src="assets/demo-light.svg#gh-light-mode-only" width="700" /></a>

</div>

---

## Зачем нужен Layo?

Забыл переключить раскладку и набрал `ghbdtn` вместо `привет`, `ццц.нфтвуч.кг` вместо `www.yandex.ru`, `sghl` вместо `سلام` или `dkssud` вместо `안녕`?

**Layo** распознаёт ошибочную раскладку за **< 0.1 мс**, сам переключает язык в ОС, атомарно заменяет слово, подсвечивает **1–2 px края экрана** мягкой вспышкой (зелёный — переключение, красный — отмена, белый — правка) и отдаёт короткий приятный **звук (45 мс)** — без телеметрии, навязанных сервисов в установщике и тяжёлых рантаймов на 50+ МБ.

- **~2 МБ RAM** в активном фоновом режиме (**0% CPU** в простое).
- **Никаких зависимостей для пользователя** — один готовый нативный файл. Не нужно ставить Rust, .NET, Python или VC++ Redistributable.
- **Автозапуск из коробки** — настраивается прямо в самом верху вкладки «Основные» в один клик.
- **Динамическая поддержка любых раскладок ОС** — программа сама считывает таблицу клавиш напрямую из ОС (`ToUnicodeEx`, `UCKeyTranslate`, `XKB`, `evdev`) и автоматически подхватывает новые языки без перезапуска. Встроено **25 компактных `LYO2`-моделей**, обученных на 50 000-словных корпусах (латиница, кириллица, арабский/иврит/фарси RTL, греческий, армянский, грузинский, тайский, **корейский Hangul 2-bulsik**, **китайский Pinyin и японский Romaji**). В памяти активны только раскладки, реально установленные в твоей ОС.
- **Умные функции набора без ложных срабатываний:**
  - **Автоисправление URL и доменов в неверной раскладке:** `ццц.нфтвуч.кг` / `цццюнфтвучюкг` → `www.yandex.ru`, `пщщпду.сщь` → `google.com`, `пшерги.сщь` → `github.com`, `реезы://пшерги.сщь` → `https://github.com` прямо по `Enter` или `Пробелу` (валидные латинские URL никогда не трогаются).
  - **Заглавная буква после точки с пробелом:** автоматически делает заглавной первую букву после `. `, `! `, `? ` (`привет. как` → `привет. Как`), аккуратно пропуская сокращения (`т.д.`, `г.`, `др.`, `e.g.`), списки (`1. `) и домены.
  - **Сокращения (Сниппеты / Автотекст) с динамическими подстановками:** собственная вкладка в настройках — вбиваешь `мирэа` → `ФГБОУ ВО «РТУ МИРЭА»` или `;дата` → `Отчёт от {дата} ({время})`, поддерживаются `{дата}`/`{date}`, `{время}`/`{time}`, `{датавремя}`, `{iso}` и `{буфер}`/`{clip}` (отмена по `Ctrl+Z` без поломки сниппета).
  - **Подсветка краёв экрана (1–2 px) + короткий приятный звук (Win / macOS / Linux) + опц. Scroll Lock LED:** заметно боковым зрением, не загораживает текст; в настройках есть кнопки «Проверить» для индикатора и звука, выбор баббла и опциональный светодиод Scroll Lock на клавиатуре (0 байт RAM).
  - **Отмена по `Ctrl+Z` (`Cmd+Z` на macOS):** мгновенно возвращает слово и раскладку и автоматически запоминает слово в локальный `ignore.txt`.
  - **Учёт 1-буквенных слов (`z ghbdtn` → `я привет`):** если перед переключённым словом было `z`, `f`, `d`, `ш`, Layo исправит оба слова сразу (`я привет`, `а как`, `i think`).
  - **Перевод всей последней строки (`Shift+Pause`) и смена регистра выделенного (`Ctrl+Shift+U`):** как в Mahou и Punto Switcher — можно перевести до 8 слов назад без выделения, сменить регистр `привет → ПРИВЕТ → Привет` или включить **двойной Shift** в настройках хоткеев.
  - **Защита дописывания окончаний:** возврат мышью, стрелками или `Backspace` в конец слова (`адм` + `ин`, `красив` + `ая`) никогда не портит дописанное окончание.
  - **Умный фикс случайного CapsLock:** `пРИВЕТ` / `hELLO` → `Привет` / `Hello` с выключением CapsLock, при этом `iPHONE` / `iOS` / `eBay` с выключенным CapsLock никогда не трогаются.
  - **Опционально (Настройки → Основные):** исправление опечаток (`поробовал` → `попробовал`, `начаьт` → `начать`, `првиет` → `привет`), обязательный авто-дефис (`что то` / `чтото` → `что-то`, `где то` → `где-то`) и **умная авто-«ё»** для 280+ однозначных русских слов (`еще` → `ещё`, `идет` → `идёт`, `самолет` → `самолёт`, никогда не трогает спорные пары вроде `все/всё`, `небо/нёбо`, `ведро/вёдро`).
  - **Экспорт и импорт всех настроек одним `.toml`-файлом:** перенос сниппетов, правил приложений и исключений между рабочим и домашним ПК через нативный диалог ОС.
  - **4-уровневая защита в играх и паролях + красивый выбор приложений:** автоматическая пауза в играх (D3D, borderless, `ClipCursor`, Steam/Epic/Riot/Roblox/Battle.net), полях паролей и IDE; в правилах приложений системные утилиты Windows автоматически отфильтрованы.
- **Окно настроек по запросу (русский по умолчанию + EN и ещё 7 языков):** зелёные/серые тумблеры, живой выбор запущенных приложений, раздельный сброс текущей вкладки и глобальный сброс настроек, Тест-лаборатория. При закрытии процесс полностью выгружается (**0 байт** в RAM демона).

> **Поддержка платформ:**
> - **Windows:** `WH_KEYBOARD_LL` + 1–2 px подсветка краёв / Sonoma-баббл + синтезированный звук + High-DPI трей + Settings UI.
> - **macOS (Apple Silicon & Intel):** `CGEventTap` + Carbon `TIS`/`UCKeyTranslate` + `Cmd+Z` + `IsSecureEventInputEnabled` + LaunchAgent.
> - **Linux (X11 + Wayland):** X11 (`XRecord` + `XKB` + `XTest`) и нативный **Wayland** (`evdev` + `/dev/uinput`) с автоматическим графическим запросом прав через **Polkit (`pkexec`)**.

---

## Сравнение с аналогами на Windows

| Параметр | **Layo** | Punto Switcher | Caramba Switcher | Mahou | EveryLang |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **Open Source (MIT)** | ✅ | ❌ | ❌ | ✅ | ❌ |
| **100% офлайн / без телеметрии** | ✅ | ❌ | ❌ | ✅ | ⚠️ |
| **Без навязанного софта и подписок** | ✅ | ❌ | ❌ (Pro) | ✅ | ❌ (Pro) |
| **Потребление RAM в фоне** | **~2 МБ** | ~25–60 МБ | ~20–40 МБ | ~25–50 МБ | ~40–90 МБ |
| **Windows / macOS / Linux (X11 + Wayland)** | ✅ | Win / macOS | Win / macOS | Только Win | Только Win |
| **Сокращения (сниппеты) + авто-заглавная + URL** | ✅ | Частично | ❌ | Сниппеты | Частично |
| **Подсветка краёв (1–2 px) + звук 45 мс** | ✅ | Звук | ❌ | Звук / флаг | Звук |

---

## Установка

### Быстрая установка в одну команду (с проверкой SHA256)

**Windows (PowerShell):**
```powershell
irm https://raw.githubusercontent.com/TheDucklet/layo/main/packaging/install.ps1 | iex
```

**macOS / Linux:**
```bash
curl -fsSL https://raw.githubusercontent.com/TheDucklet/layo/main/packaging/install.sh | sh
```

### Или скачать вручную (Rust НЕ нужен)

Скачай готовый автономный файл для своей ОС из раздела [**GitHub Releases**](https://github.com/TheDucklet/layo/releases/latest):

- **Windows (`x86_64`):** скачай `layo-windows-x86_64.exe` и запусти — откроются настройки, включится автозапуск и появится иконка **L** в трее.
- **macOS (`arm64` / `x86_64`):** скачай `layo-macos-arm64` (Apple Silicon) или `layo-macos-x86_64`, выдай разрешение *Accessibility* один раз и запускай.
- **Linux (`x86_64`, X11 + Wayland):** скачай `layo-linux-x86_64` (`chmod +x layo-linux-x86_64 && ./layo-linux-x86_64`). На Wayland при первом запуске Layo сам покажет системное окно запроса прав (`pkexec`).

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

1. **Ноль сетевого кода:** у ядра `layo-core` нет внешних зависимостей, а в демоне нет ни одного сетевого крейта (HTTP/TCP/UDP) — легко проверить в [`Cargo.toml`](Cargo.toml).
2. **Нажатия никогда не пишутся на диск:** физические клавиши хранятся только в фиксированном буфере `[KeyStroke; 64]` на стеке и принудительно зануляются в памяти (`crates/core/src/wipe.rs`) после каждого слова, клика мыши, смены окна или поля пароля.
3. **Защита полей паролей:** автоматический обход защищённых полей (`ES_PASSWORD` в Windows, `IsSecureEventInputEnabled()` в macOS).
4. **Прозрачные сборки в CI:** все релизы компилируются напрямую из открытого кода в GitHub Actions с контрольными суммами `SHA256SUMS.txt`.

---

## Сборка из исходников (для разработчиков)

```bash
git clone https://github.com/TheDucklet/layo.git
cd layo

# Запуск юнит-тестов
cargo test --workspace

# Минимальный фоновый демон без UI
cargo build --release -p layo --no-default-features

# Полная сборка с окном настроек по запросу
cargo build --release -p layo
```

---

## Лицензия

MIT © [Nikita (TheDucklet)](https://github.com/TheDucklet)
