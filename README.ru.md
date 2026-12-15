<div align="center">

<p><a href="README.md">English</a> | <strong>Русский</strong></p>

<img src="docs/assets/app-icon.png" alt="Eclipse Studio" width="96" height="96" />

# Eclipse Studio

**Автономный центр управления Steam-играми, дополнениями, сетевыми фиксами, OptiScaler и системной средой**

[![Версия](https://img.shields.io/badge/Версия-11.0.0-63f5c2?style=for-the-badge&logo=tauri&logoColor=black)](https://github.com/Sparki1337/eclipse-studio/releases/latest)
[![Платформа](https://img.shields.io/badge/Платформа-Windows_10_|_11_(x64)-0078D6?style=for-the-badge&logo=windows&logoColor=white)](https://microsoft.com/windows)
[![Процессоры](https://img.shields.io/badge/CPU-Поддержка_AVX2-5c6bc0?style=for-the-badge)](#-о-проекте)
[![Стек](https://img.shields.io/badge/Стек-Rust_+_Tauri_v2-f74c00?style=for-the-badge&logo=rust&logoColor=white)](https://tauri.app/)
[![Формат](https://img.shields.io/badge/Формат-Standalone_Portable-a987ff?style=for-the-badge)](https://github.com/Sparki1337/eclipse-studio/releases/latest)
[![Телеметрия](https://img.shields.io/badge/Телеметрия-0%25_Без_слежки-2ea44f?style=for-the-badge)](#-безопасность-и-приватность)

<p align="center">
  <a href="https://github.com/Sparki1337/eclipse-studio/releases/latest"><b>⚡ Скачать последнюю версию</b></a> •
  <a href="https://sparki1337.github.io/eclipse-studio/"><b>🌐 Официальный сайт</b></a> •
  <a href="https://t.me/piratestationn"><b>💬 Telegram-канал</b></a> •
  <a href="BUILD.md"><b>🛠️ Сборка из исходников</b></a>
</p>

---

<p align="center">
  <img src="docs/screenshots/Главная.png" alt="Интерфейс Eclipse Studio" width="900" style="max-width: 100%; border-radius: 12px; box-shadow: 0 10px 30px rgba(0,0,0,0.45);" />
</p>

</div>

## 🌒 О проекте

**Eclipse Studio** — быстрое и лёгкое приложение для Windows на базе **Rust (Tauri v2)**, объединяющее ключевые инструменты для работы с играми в одном окне: от разблокировки DLC и настройки кооператива до бэкапа сохранений, манифестов Steam, OptiScaler и управления системными защитами Windows.

Проект вырос из форка *Crocodile Gena Studio* (автор **LeoBanned**) в самостоятельную кодовую базу с упором на скорость, удобство и предсказуемость:

- **Нативное ядро на Rust**: работа с диском, архивами, сетью и системой выполняется в фоне без подвисаний интерфейса.
- **Один portable-файл**: не требует установки — положите EXE в любую папку и запускайте. Настройки, ключи (под защитой DPAPI) и журналы отката хранятся локально в профиле Windows.
- **Глубокая интеграция с Windows**: системный проводниковый выбор папок (`IFileOpenDialog`), перетаскивание Drag & Drop (`WM_DROPFILES`) даже при запуске от администратора и опциональное меню Проводника.
- **Гибкий интерфейс**: 14 тем оформления, 12 контрастных акцентов, конструктор градиента, 4 сезонных эффекта, звуковые профили, масштаб (85%–140%), изменение ширины сайдбара и быстрый поиск по `Ctrl+K`.

---

## 🧩 Ключевые возможности

### 🛠️ Universal Online Fix
- **Кооператив по сети**: автоматическая настройка сетевых эмуляторов через Spacewar (`480`) или кастомные AppID (Cube Racer, SteamVR и др.).
- **Умное сканирование папки игры**: определяет исполняемый файл, разрядность (`x86` / `x64`), библиотеки Steam и движок (Unreal Engine, Unity, CryEngine).
- **Поддержка Epic Online Services (EOS)**: проверяет `EOSSDK-Win64-Shipping.dll`, устанавливает EpicFix и позволяет мгновенно вернуть оригинал.
- **Автоматические бэкапы**: сохраняет побайтовые копии исходных файлов в `.backup_orig` перед любыми изменениями.

### 🔑 DLC Unlocker (SmokeAPI & CreamAPI)
- **SmokeAPI (v4.1.3, рекомендуется)**: разблокирует дополнения через прокси-DLL (`version.dll`, `winhttp.dll` или `winmm.dll`) рядом с игрой, не затрагивая файлы клиента Steam.
- **CreamAPI**: классический метод с заменой `steam_api.dll` / `steam_api64.dll`, автоматическим бэкапом и опцией **Extra Protection**.
- **Полный каталог DLC**: сканирует все диски и библиотеки Steam (`libraryfolders.vdf`, `appinfo.vdf`) и загружает данные из Steam Store, включая скрытые и снятые с продажи DLC.

### 💾 Менеджер сохранений (Save Manager)
- **Поиск в 15+ источниках**: находит сохранения в системных папках (`Saved Games`, `Documents`, `AppData`), `userdata` Steam и каталогах популярных эмуляторов (Goldberg, CODEX, EMPRESS, RUNE, FLT, TENOKE, OnlineFix).
- **Только нужные файлы**: автоматически отсекает кэш шейдеров, дампы памяти и временные логи.
- **Экспорт в ZIP/RAR и безопасный откат**: сохраняет точные системные пути в манифесте архива и защищает распаковку от выхода за пределы целевого каталога.

### 📜 Eclipse Manifest и загрузка манифестов
- **Источники манифестов**: поиск и скачивание через **HubCap** (рекомендуется, с отображением дневного лимита) и **Ryuu Generator**.
- **Автоматическая раскладка**: переносит `.lua` в `config/stplug-in/` и `.manifest` в `depotcache/` без ручных действий.
- **Встроенный OpenSteamTool (rev 3)**: поддерживает стандартную установку в корень Steam и режим совместимости (`Steam/bin/dwmapi.dll`), онлайн-обновление загрузчика и безопасное закрытие Steam перед записью.
- **Локальное облако (CloudRedirect)**: сохраняет прогресс игр из Lua/манифестов в выбранную папку на вашем диске вместо облака — с автоматическим бэкапом `opensteamtool.toml` и откатом при ошибке.
- **Плагин Millennium («Eclipse Manifest» v5.5.0)**: добавляет кнопку «Получить манифест» прямо на страницы игр в клиенте Steam.

> [!TIP]
> **Если генератор Ryuu недоступен**: домен `generator.ryuu.lol` часто блокируется веб-защитой антивирусов (например, ESET / NOD32) или провайдером. Добавьте `*generator.ryuu.lol*` в исключения антивируса или переключитесь на **HubCap** прямо в интерфейсе.

### 🛡️ Гипервизор и системные защиты (Eclipse-HV)
- **Автономный лаунчер Eclipse-HV v2**: написан на чистом Rust для запуска игр с обходом проверки подписей драйверов (DSE) в памяти — без BAT-файлов и отключения Secure Boot. Ведёт подробный лог (`Eclipse-HV.log`), отчёты об ошибках, диагностику `--status` и управляет тестовым сертификатом (`cert`).
- **Нативные ярлыки на рабочем столе**: автоматическое создание `.lnk`-ярлыков с иконками игр через Windows Shell COM (`IShellLinkW`), с быстрым управлением в интерфейсе.
- **Фикс Denuvo для современных CPU (XSAVE / XCR0)**: автоматически устраняет вылеты на процессорах с AVX-512 (AMD Ryzen Zen 4/5, Intel 12+ поколений) без ручных команд в `bcdedit`.
- **Диагностика и ремонт Windows**: раздельные неразрушающие проверки и восстановление WMI, SFC и DISM с потоковым логом в реальном времени.
- **Управление VBS, HVCI и UEFI**: проверяет и настраивает изоляцию ядра, VBS и Test Mode со снимками отката. Поддерживает защитную проверку **BitLocker**, опциональный UEFI Opt-Out `SecConfig.efi` ([подробнее](docs/UEFI-RECOVERY.md)) и контроль прав администратора ([поведение UAC при запуске](docs/STARTUP-ADMIN.md)).
- **Аудит античитов**: находит и очищает остаточные службы и драйверы 12 античит-систем (EAC, BattlEye, Vanguard, FACEIT, EA AntiCheat и др.) с обязательным бэкапом ветки реестра.

### 🎛️ OptiScaler и генерация кадров (FG)
- **Сборки и архивы**: загрузка и кэширование **Stable** / **Nightly** релизов OptiScaler с GitHub, а также установка из локальных `.7z` и `.zip` с `OptiPatcher.asi` и `Streamline`.
- **Умный поиск игр**: сканирует библиотеки Steam, Epic, GOG, Xbox, EA и Ubisoft, определяет встроенные апскейлеры (`DLSS`, `FSR`, `XeSS`) и выбирает нужный `Win64-Shipping.exe` для Unreal Engine.
- **Proxy DLL и откат**: переключение между `dxgi.dll` и `winmm.dll` (для Vulkan и совместимости с ReShade) с автоматическим резервным копированием и восстановлением.
- **Профили FG в 1 клик**: пресеты **«БЕЗ FG»** и **«С FG»**, установка и обновление **MFG Unlocker** и **dlssg-to-xefg**, настройка клавиши оверлея и встроенный редактор `OptiScaler.ini`.

### 🖱️ Контекстное меню Проводника (опционально)
- **Включается по желанию**: выключено по умолчанию; настраивается в **Настройки → Модули** с записью только в `HKCU\Software\Classes` (без прав администратора и с полной очисткой при отключении).
- **Поддержка ярлыков и папок**: работает для `.lnk`, Steam-ярлыков `.url` (`steam://rungameid/…`), `.exe` и папок игр.
- **Окно быстрых операций**: установка/обновление профилей OptiScaler, удаление с откатом или добавление игры в **Гипервизор** без запуска всей студии.

### 📦 Каталог кряков (Crack Vault) и Утилиты
- **Crack Vault**: облачный каталог релизов с 6-поточным загрузчиком, паузой, поддержкой паролей и автоустановкой в 1 клик с бэкапом оригиналов.
- **Внешние утилиты**: быстрый доступ и инструкции по настройке **Zapret2**, **CirnoDownloader** и **Sigma**.

### 🏠 Настраиваемая главная и автообновление
- **Персонализация**: настраивайте блоки главной, список модулей и стартовый экран (включая вкладки Гипервизора).
- **Обновление в 1 клик**: сверяет SHA-256 с релизом на GitHub, заменяет EXE на месте (сохраняя ярлыки и расположение) и откатывается при сбое проверки запуска.

---

## 🛡️ Безопасность и приватность

- **Проверяемый откат**: перед заменой файлов оригиналы сохраняются в `.backup_orig` с контролем SHA-256, чтобы не затереть файлы, изменённые вручную или извне.
- **Чистое удаление SmokeAPI**: удаляются строго собственные прокси-библиотеки и конфиги без вмешательства в системные файлы Windows.
- **Защита данных через DPAPI**: локальное состояние, API-ключи и журналы отката шифруются средствами Windows DPAPI.
- **0% телеметрии**: программа не собирает статистику и не отправляет скрытых отчётов. Сетевые запросы идут только к тем сервисам, которые вы используете (Steam, GitHub, Ryuu, HubCap).

---

## 🚀 Быстрый старт

> [!NOTE]
> **Требования**: Windows 10 / 11 (64-bit) и процессор с поддержкой инструкций **AVX2** (Intel Core 4-го поколения Haswell+ / AMD Excavator и Ryzen+).

1. Скачайте актуальный файл `Eclipse-Studio-v11.0.0.exe` в разделе **[Releases](https://github.com/Sparki1337/eclipse-studio/releases/latest)**.
2. Поместите файл в любую папку (установка не нужна).
3. Запустите программу — для работы с VBS, Test Mode и реестром Steam рекомендуется запуск от имени администратора.

---

## ⌨️ Горячие клавиши

- <kbd>Ctrl</kbd> + <kbd>K</kbd> — быстрый поиск по модулям, играм и настройкам.
- <kbd>F5</kbd> / <kbd>Ctrl</kbd> + <kbd>R</kbd> — обновление данных активного модуля.
- <kbd>Esc</kbd> — закрытие модальных окон, логов и меню.
- **Drag & Drop** — перетащите папку игры на окно программы, чтобы сразу открыть её в **Online Fix**, **DLC Unlocker** или **OptiScaler**.

---

## 🛠️ Сборка из исходного кода

Потребуются **Node.js 22.12+**, **Rust (x64 Windows MSVC)** и **Visual Studio C++ Build Tools**.

```powershell
git clone https://github.com/Sparki1337/eclipse-studio.git
cd eclipse-studio
npm install
python scripts/build.py
```

**Структура репозитория:**
```text
eclipse-studio/
├── ui/                 # Интерфейс (Vanilla JS + CSS): core/, features/, styles/, assets/
├── src-tauri/          # Rust-бэкенд (Tauri v2); бинарные ресурсы — в src-tauri/resources/
├── eclipse-hv/         # Автономный лаунчер Eclipse-HV (отдельный Rust-крейт)
├── eclipse-manifest/   # Плагин Millennium «Eclipse Manifest»
├── millenium/          # Файлы клиента Millennium
├── scripts/            # build.py, bump_version.py, release.py и служебные скрипты
├── tests/              # Проверки контрактов и UI-тесты Playwright (npm test)
├── third_party/        # Исходники сторонних компонентов (CloudRedirect, MIT)
└── docs/               # Сайт на GitHub Pages и техническая документация
```

> [!TIP]
> Подробное руководство по настройке окружения и компиляции доступно в файле [**BUILD.md**](BUILD.md).

---

## 👥 Авторы и благодарности

- **Sparki** ([@Sparki1337](https://github.com/Sparki1337)) — автор и разработчик Eclipse Studio.
- **LeoBanned** ([@LeoBanned](https://github.com/LeoBanned)) — автор оригинального проекта *Crocodile Gena Studio*.
- Сообществу **Пиратской Станции** за тестирование, идеи и базу релизов.

### Используемые компоненты и сервисы
1. **OpenSteamTool** — [GitHub](https://github.com/OpenSteam001/OpenSteamTool) (загрузчик DLL для Lua-манифестов)
2. **CloudRedirect** — [GitHub](https://github.com/crghofficial/cloudredirect) (локальное облако сохранений)
3. **Millennium** — [GitHub](https://github.com/SteamClientHomebrew/Millennium) (фреймворк плагинов для Steam)
4. **SmokeAPI** от acidicoala — [GitHub](https://github.com/acidicoala/SmokeAPI) (прокси-анлокер DLC)
5. **CreamAPI** — [Тема на CS.RIN.RU](https://cs.rin.ru/forum/viewtopic.php?t=70576) (классический анлокер DLC)
6. **Ryuu Manifests** — [Сайт](https://generator.ryuu.lol/) и **HubCap** — [Сайт](https://hubcapmanifest.com/) (сервисы манифестов)
7. **FreeTP** — [Сайт](https://freetp.org/) (ресурс для Online-Fix)
8. **Nemirtingas** — [Тема на CS.RIN.RU](https://cs.rin.ru/forum/viewtopic.php?f=29&t=105551&hilit=Nemirtingas) (инструменты для эмуляции и гипервизора)
9. **OptiScaler** — [GitHub](https://github.com/optiscaler/OptiScaler) (прокси-модуль апскейлинга и генерации кадров)
10. **MFG-Unlocker** — [GitHub](https://github.com/dashdogy/MFG-Unlocker) и **dlssg-to-xefg** — [GitHub](https://github.com/FakeMichau/dlssg-to-xefg) (модули генерации кадров для OptiScaler)

### Сообщество
- 📢 **[Пиратская Станция в Telegram](https://t.me/piratestationn)** — новости, релизы и обсуждение
- 💬 **[Eclipse Studio / Sparki](https://t.me/gde_sparki)** — канал разработчика
- 🐊 **[Crocodile Hub](https://t.me/crocodilehub2)** — группа поддержки оригинального проекта

---

## ⚖️ Дисклеймер

Программное обеспечение предоставляется исключительно в ознакомительных, исследовательских и образовательных целях для изучения архитектуры приложений Windows, взаимодействия динамических библиотек и системной виртуализации. Разработчики не несут ответственности за возможные последствия использования данного ПО или нарушение пользовательских соглашений сторонних сервисов.

<div align="center">

**Eclipse Studio v11.0.0** • 2026

</div>
