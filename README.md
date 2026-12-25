<div align="center">

<p><strong>English</strong> | <a href="README.ru.md">Русский</a></p>

<img src="docs/assets/app-icon.png" alt="Eclipse Studio" width="96" height="96" />

# Eclipse Studio

**All-in-one desktop hub for Steam games, DLCs, online fixes, saves, manifests, OptiScaler, and Windows protection controls**

[![Version](https://img.shields.io/badge/Version-11.1.0-63f5c2?style=for-the-badge&logo=tauri&logoColor=black)](https://github.com/Sparki1337/eclipse-studio/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows_10_|_11_(x64)-0078D6?style=for-the-badge&logo=windows&logoColor=white)](https://microsoft.com/windows)
[![CPU](https://img.shields.io/badge/CPU-AVX2_Required-5c6bc0?style=for-the-badge)](#-about)
[![Stack](https://img.shields.io/badge/Stack-Rust_+_Tauri_v2-f74c00?style=for-the-badge&logo=rust&logoColor=white)](https://tauri.app/)
[![Distribution](https://img.shields.io/badge/Format-Standalone_Portable-a987ff?style=for-the-badge)](https://github.com/Sparki1337/eclipse-studio/releases/latest)
[![Telemetry](https://img.shields.io/badge/Telemetry-None-2ea44f?style=for-the-badge)](#-security--privacy)

<p align="center">
  <a href="https://github.com/Sparki1337/eclipse-studio/releases/latest"><b>Download Latest</b></a> •
  <a href="https://sparki1337.github.io/eclipse-studio/"><b>Website</b></a> •
  <a href="https://t.me/piratestationn"><b>Telegram</b></a> •
  <a href="BUILD.md"><b>Build from Source</b></a>
</p>

---

<p align="center">
  <img src="docs/screenshots/Главная.png" alt="Eclipse Studio interface" width="900" style="max-width: 100%; border-radius: 12px; box-shadow: 0 10px 30px rgba(0,0,0,0.45);" />
</p>

</div>

## 🌒 About

**Eclipse Studio** is a fast, lightweight Windows application built with **Rust (Tauri v2)**. It brings everyday game-management utilities together in a single clean interface—from DLC unlocking and online co-op fixes to save backups, Steam manifests, OptiScaler upscaling, and Windows system toggles.

Originally forked from *Crocodile Gena Studio* (by **LeoBanned**), Eclipse Studio has grown into an independent codebase focused on speed, clean UX, and safety:

- **Native Rust core**: disk, archive, network, and system operations run natively in the background without freezing the UI.
- **Single portable EXE**: no installer needed—drop it anywhere and run. Settings, encrypted keys, and rollback logs are stored locally in your Windows profile.
- **Deep Windows integration**: modern Explorer folder pickers (`IFileOpenDialog`), native Drag & Drop (`WM_DROPFILES`) across UAC elevation levels, and optional Explorer context-menu actions.
- **Customizable UI**: 14 themes, 12 contrast-adapted accents, custom background gradients, 4 seasonal effects, custom sound profiles, UI scaling (85%–140%), resizable sidebar, and quick search (`Ctrl+K`).

---

## 🧩 Features

### 🛠️ Universal Online Fix
- **Online co-op & lobbies**: configures Steam network emulators via Spacewar (`480`) or custom AppIDs (Cube Racer, SteamVR, etc.).
- **Smart folder scan**: automatically detects the game executable, architecture (`x86` / `x64`), Steam libraries, and engine (Unreal Engine, Unity, CryEngine).
- **Epic Online Services (EOS)**: checks `EOSSDK-Win64-Shipping.dll`, installs EpicFix, and lets you revert to the original file anytime.
- **Automatic backups**: saves byte-accurate originals in `.backup_orig` before touching any game files.

### 🔑 DLC Unlocker (SmokeAPI & CreamAPI)
- **SmokeAPI (v4.1.3, recommended)**: unlocks DLC via a proxy DLL (`version.dll`, `winhttp.dll`, or `winmm.dll`) next to the game executable without modifying Steam client files.
- **CreamAPI**: classic `steam_api.dll` / `steam_api64.dll` replacement with automatic backups and an **Extra Protection** option.
- **Full DLC catalog**: scans all local Steam libraries (`libraryfolders.vdf` & `appinfo.vdf`) and pulls complete DLC lists from Steam, including hidden or delisted add-ons.

### 💾 Save Manager
- **15+ save locations**: finds saves across Windows folders (`Saved Games`, `Documents`, `AppData`), Steam `userdata`, and popular emulators (Goldberg, CODEX, EMPRESS, RUNE, FLT, TENOKE, OnlineFix).
- **Clean backups**: skips shader caches, crash dumps, and temporary clutter so archives only contain actual game progress.
- **ZIP & RAR export**: packs saves with an embedded path manifest and restores them safely with path-traversal protection.
- **Sorting & folder access**: sort saves by size or name, open any save folder in Explorer, and restore a game's saves straight from the **Smart Explorer menu** with hash verification, safety backups, and one-click undo.

### 📜 Eclipse Manifest & Steam Manifests
- **Manifest sources**: search and download manifests directly via **HubCap** (recommended, with daily quota tracking) or **Ryuu Generator**.
- **Automatic placement**: drops `.lua` scripts into `config/stplug-in/` and `.manifest` files into `depotcache/` automatically.
- **Built-in OpenSteamTool (rev 3)**: supports both the standard Steam root layout and compatibility mode (`Steam/bin/dwmapi.dll`), online loader updates, and safe Steam process closing to avoid file locks.
- **Local Cloud (CloudRedirect)**: redirects cloud saves for Lua-added games to a local folder on your drive—no third-party cloud accounts required, with automatic `opensteamtool.toml` backup and rollback.
- **Millennium plugin (`Eclipse Manifest` v5.5.0)**: adds a "Get Manifest" button directly onto game pages inside the Steam client.

> [!TIP]
> **If Ryuu Generator fails to connect**: `generator.ryuu.lol` is often blocked by antivirus web shields (such as ESET / NOD32) or ISPs. Add `*generator.ryuu.lol*` to your antivirus allowlist, or switch to the built-in **HubCap** source right in the app.

### 🛡️ Hypervisor & System Controls (Eclipse-HV)
- **Standalone Eclipse-HV v2 launcher**: written in pure Rust to launch games with in-memory Driver Signature Enforcement (DSE) bypass—no BAT scripts and no need to disable Secure Boot. Includes structured logging (`Eclipse-HV.log`), error reports, `--status` diagnostics, and a built-in test code-signing certificate manager (`cert`).
- **Native desktop shortcuts**: creates `.lnk` game shortcuts with proper icons via Windows Shell COM (`IShellLinkW`), toggleable in one click.
- **Denuvo AVX-512 fix (XSAVE / XCR0)**: prevents crashes on modern CPUs (AMD Ryzen Zen 4/5, Intel 12th gen+) automatically without manual `bcdedit` commands.
- **Windows diagnostics & repair**: separate non-destructive checks and live-logged repairs for WMI, SFC, and DISM.
- **VBS, HVCI & UEFI controls**: inspects and manages Virtualization-Based Security, Memory Integrity, and Test Mode with rollback snapshots. Includes **BitLocker** safety checks, optional UEFI `SecConfig.efi` opt-out ([details](docs/UEFI-RECOVERY.md)), and admin-elevation guards ([startup admin behavior](docs/STARTUP-ADMIN.md)).
- **Anti-Cheat Auditor**: scans for residual drivers and services from 12 anti-cheat vendors (EAC, BattlEye, Vanguard, FACEIT, EA AntiCheat, etc.) with registry backups before removal.

### 🎛️ OptiScaler & Frame Generation
- **Releases & local archives**: downloads and caches **Stable** and **Nightly** OptiScaler builds from GitHub, or installs from local `.7z` / `.zip` archives with `OptiPatcher.asi` and `Streamline`.
- **Multi-launcher library scan**: detects games from Steam, Epic, GOG, Xbox, EA, and Ubisoft, identifies existing upscalers (`DLSS`, `FSR`, `XeSS`), and auto-picks Unreal Engine `Win64-Shipping.exe` targets.
- **Proxy DLLs & clean rollback**: switches between `dxgi.dll` and `winmm.dll` (for Vulkan or ReShade compatibility) with full backup and restore.
- **1-click FG presets**: ready-made **No FG** and **With FG** profiles, automatic **MFG Unlocker** and **dlssg-to-xefg** installation, overlay hotkey setup, and a built-in `OptiScaler.ini` editor.
- **Ray Reconstruction tools**: a dedicated **Tools** tab installs **OpenRR** / **OtterRR** plugins for AMD RDNA 3/4 GPUs with version detection, staged commit, and clean rollback.
- **Reliable detection**: recognizes manually renamed proxy DLLs, deep-scans the game folder for upscalers and FG evidence, and skips bundled legacy files and helper executables.

### 🖱️ Optional Windows Explorer Context Menu
- **Opt-in only**: disabled by default; enable in **Settings → Modules** (writes only to `HKCU\Software\Classes` without admin rights and cleans up completely when turned off).
- **Supports shortcuts & folders**: works on `.lnk` shortcuts, Steam `.url` shortcuts (`steam://rungameid/...`), `.exe` files, and game folders.
- **Quick action window**: install or update OptiScaler (`No FG` / `With FG`), uninstall with rollback, or add a game to **Hypervisor** without opening the full studio.
- **Smart Explorer menu**: a compact context window right next to the cursor with dynamic actions for the selected game — install/update/remove OptiScaler, switch the proxy DLL, manage FG modules, restore saves, apply Ray Reconstruction tools, add to Hypervisor, or open the game folder. The classic submenu mode is still available.

### 📥 System Tray & Background Mode
- **Tray icon**: quick navigation to OptiScaler, Lua manifests, Saves, and Hypervisor, plus an update check and restart notice right from the tray menu.
- **Flexible window behavior**: optional **Close to tray**, **Start minimized**, and hiding the tray icon—each toggleable in Settings.
- **Single instance**: launching the EXE again wakes the running window instead of spawning a duplicate process.

### 📦 Crack Vault & External Utilities
- **Crack Vault**: cloud-synced release catalog with 6-part parallel downloads, pause/resume, password support, and 1-click auto-extraction with `.backup_orig` backups.
- **Utilities Hub**: quick access and setup guides for **Zapret2**, **CirnoDownloader**, and **Sigma**.

### 🏠 Customizable Home & In-App Updater
- **Home dashboard**: recent games, backups, active tasks, and alerts—reorder or hide blocks, pick module cards, and choose which section opens on startup.
- **1-click self-updater**: verifies SHA-256 checksums against GitHub releases, swaps the EXE in place (keeping your path and shortcuts), and rolls back automatically if launch verification fails.

---

## 🛡️ Security & Privacy

- **Safe, verifiable rollbacks**: originals are backed up in `.backup_orig` with SHA-256 verification before replacement, blocking accidental overwrites if a file was modified externally.
- **Clean SmokeAPI uninstall**: removes only its own proxy files and configuration—never touches Windows system DLLs.
- **DPAPI-encrypted local storage**: API keys, settings, and rollback logs are encrypted via Windows DPAPI.
- **Zero telemetry**: no analytics, tracking, or background telemetry. Network requests go only to the services you explicitly use (Steam, GitHub, Ryuu, HubCap).

---

## 🚀 Quick Start

> [!NOTE]
> **Requirements**: Windows 10 / 11 (64-bit) and an **AVX2**-capable CPU (Intel 4th gen Haswell+ / AMD Excavator & Ryzen+).

1. Download `Eclipse-Studio-v11.1.0.exe` from the **[Latest Release](https://github.com/Sparki1337/eclipse-studio/releases/latest)**.
2. Place the `.exe` in any folder (no installation required).
3. Run it—administrator privileges are recommended for VBS, Test Mode, and Steam registry operations.

---

## ⌨️ Shortcuts

- <kbd>Ctrl</kbd> + <kbd>K</kbd> — quick search across modules, games, and settings.
- <kbd>F5</kbd> / <kbd>Ctrl</kbd> + <kbd>R</kbd> — refresh the active module.
- <kbd>Esc</kbd> — close modals, logs, and dropdown menus.
- **Drag & Drop** any game folder onto the window to open it directly in **Online Fix**, **DLC Unlocker**, or **OptiScaler**.

---

## 🛠️ Building from Source

Requires **Node.js 22.12+**, **Rust (x64 Windows MSVC)**, and **Visual Studio C++ Build Tools**.

```powershell
git clone https://github.com/Sparki1337/eclipse-studio.git
cd eclipse-studio
npm install
python scripts/build.py
```

**Repository layout:**
```text
eclipse-studio/
├── ui/                 # Frontend (Vanilla JS + CSS): core/, features/, styles/, assets/
├── src-tauri/          # Rust backend (Tauri v2); embedded binaries in src-tauri/resources/
├── eclipse-hv/         # Standalone Eclipse-HV launcher (separate Rust crate)
├── eclipse-manifest/   # Millennium plugin "Eclipse Manifest"
├── millenium/          # Millennium client runtime files
├── scripts/            # build.py, bump_version.py, release.py, dev helpers
├── tests/              # Contract checks & Playwright UI tests (npm test)
├── third_party/        # Third-party sources (CloudRedirect, MIT)
└── docs/               # GitHub Pages website & technical docs
```

> [!TIP]
> Detailed setup and build instructions are available in [**BUILD.md**](BUILD.md) (in Russian).

---

## 👥 Authors & Credits

- **Sparki** ([@Sparki1337](https://github.com/Sparki1337)) — author and maintainer of Eclipse Studio.
- **LeoBanned** ([@LeoBanned](https://github.com/LeoBanned)) — author of the original *Crocodile Gena Studio*.
- **Pirate Station** community — testing, feedback, and release database.

### Third-Party Components & Services
1. **OpenSteamTool** — [GitHub](https://github.com/OpenSteam001/OpenSteamTool) (DLL loader for Lua manifests)
2. **CloudRedirect** — [GitHub](https://github.com/crghofficial/cloudredirect) (Local Cloud save redirection)
3. **Millennium** — [GitHub](https://github.com/SteamClientHomebrew/Millennium) (Steam client plugin framework)
4. **SmokeAPI** by acidicoala — [GitHub](https://github.com/acidicoala/SmokeAPI) (Proxy DLC unlocker)
5. **CreamAPI** — [CS.RIN.RU](https://cs.rin.ru/forum/viewtopic.php?t=70576) (Classic DLC unlocker)
6. **Ryuu Manifests** — [Site](https://generator.ryuu.lol/) & **HubCap** — [Site](https://hubcapmanifest.com/) (Manifest generators)
7. **FreeTP** — [Site](https://freetp.org/) (Online-Fix resources)
8. **Nemirtingas** — [CS.RIN.RU](https://cs.rin.ru/forum/viewtopic.php?f=29&t=105551&hilit=Nemirtingas) (Hypervisor & emulation tools)
9. **OptiScaler** — [GitHub](https://github.com/optiscaler/OptiScaler) (Upscaling & frame-generation proxy)
10. **MFG-Unlocker** — [GitHub](https://github.com/dashdogy/MFG-Unlocker) & **dlssg-to-xefg** — [GitHub](https://github.com/FakeMichau/dlssg-to-xefg) (OptiScaler FG modules)

### Community
- 📢 **[Pirate Station on Telegram](https://t.me/piratestationn)** — news, releases, and discussion
- 💬 **[Eclipse Studio / Sparki](https://t.me/gde_sparki)** — developer channel
- 🐊 **[Crocodile Hub](https://t.me/crocodilehub2)** — original project support group

---

## ⚖️ Disclaimer

This software is provided strictly for educational and research purposes to study Windows application architecture, dynamic library loading, and system virtualization. The developers are not responsible for any consequences of using this software or violating third-party terms of service.

<div align="center">

**Eclipse Studio v11.1.0** • 2026

</div>
