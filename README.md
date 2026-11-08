<div align="center">

# ⚡ OxideStrap (`v0.1.0` Pre-Release)
### Early Testing & Early Access — Native Rust Roblox Bootstrapper for Windows

[![Pre-Release v0.1.0](https://img.shields.io/badge/PRE--RELEASE-v0.1.0%20(Early%20Testing)-f59e0b?style=for-the-badge)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.1.0)
[![Platform](https://img.shields.io/badge/Windows-x64%20%7C%20x32-0078D6?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.1.0)
[![Built in Rust](https://img.shields.io/badge/100%25-Native%20Rust-dea584?style=for-the-badge&logo=rust&logoColor=black)](https://github.com/AndrewPoke1232/oxidestrap)

---

### 📥 Direct Pre-Release Downloads (`v0.1.0` — Early Testing)

[![Download Installer](https://img.shields.io/badge/%E2%AC%87%20Download%20Installer%20(Recommended)-OxideStrap--Installer.exe-00c853?style=for-the-badge)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.1.0/OxideStrap-Installer.exe)

[![Download x64](https://img.shields.io/badge/%E2%AC%87%2064--Bit%20Standalone-OxideStrap--x64.exe-00b0ff?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.1.0/OxideStrap-x64.exe)
[![Download x32](https://img.shields.io/badge/%E2%AC%87%2032--Bit%20Standalone-OxideStrap--x32.exe-00b0ff?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.1.0/OxideStrap-x32.exe)
[![View Pre-Release Notes](https://img.shields.io/badge/%F0%9F%93%A6%20View%20Pre--Release%20Page-v0.1.0-f59e0b?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.1.0)

</div>

> **⚠️ Pre-Release / Early Testing Notice (`v0.1.0`)**
> This build is a **Pre-Release (`v0.1.0`) in Early Testing & Early Access** — not a finished `1.0` release. Features, FastFlag presets, and UI layouts are actively evolving during testing, and updates (`v0.1.1`, `v0.2.0`, etc.) roll out automatically through OxideStrap's built-in Self-Updater.

---

## 📦 Which File Should I Download?

| File | Description |
| :--- | :--- |
| **[`OxideStrap-Installer.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.1.0/OxideStrap-Installer.exe)** | **Recommended for new users.** Windows-only installer that detects whether your OS is `x64` or `x32`, checks CPU compatibility, and installs the matching signed executable automatically. |
| **[`OxideStrap-x64.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.1.0/OxideStrap-x64.exe)** | Standalone 64-bit Windows launcher (also used automatically by the built-in self-updater on 64-bit PCs). |
| **[`OxideStrap-x32.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.1.0/OxideStrap-x32.exe)** | Standalone 32-bit (`i686`) Windows launcher (also used automatically by the built-in self-updater on 32-bit PCs). |

---

## 🚀 Key Features

* **🔄 Built-In GitHub Self-Updater:** Checks `AndrewPoke1232/oxidestrap` releases directly inside the launcher, verifies the Windows PE (`MZ`) signature, and atomically updates `OxideStrap.exe` in-place.
* **🌐 Live Server Geolocation, Ping (`ms`) & Closed-Server Detection:**
  * Tracks Recent Game Servers with Experience Name, Country/City, IP, and live RTT ping (`ms`), automatically pruning closed servers.
  * Configurable **Windows System Notifications** (Native WinRT Toast / Action Center) and **Custom Top-Right Screen HUD Overlay** (`OxideStrapHudBanner`, click-through over Fullscreen Roblox).
* **🎛 Real Engine FastFlags & 1-Click Boosters:**
  * Framerate unlocks (`60`, `144`, `165`, `240`, `360`, `Uncapped`) and Graphics API selector (`Direct3D 11`, `Direct3D 10`, `Vulkan`, `OpenGL`).
  * Verified Roblox C++ engine network/scheduler profiles with structured JSON organization and live highlight-on-apply.
  * Separate Player (`RobloxPlayerBeta.exe`) and Studio (`RobloxStudioBeta.exe`) FastFlag isolation plus live Developer Console log streaming.
* **🎨 Asset & Mod Customization:** Custom fonts, classic death sound themes, and automatic `%LocalAppData%\OxideStrap\mods` mirroring.
* **🔌 Discord Rich Presence (RPC):** Zero-setup IPC integration (`\\.\pipe\discord-ipc-0`) showing active experience, Place ID, and session timer.

---

## 🛠 Command-Line Interface

| Command | Action |
| :--- | :--- |
| `OxideStrap.exe` | Opens the OxideStrap Configuration Dashboard. |
| `OxideStrap.exe "roblox-player:..."` | Intercepts browser launch, applies FastFlags & mods, and boots Roblox. |
| `OxideStrap.exe --install` | Installs to `%LocalAppData%\OxideStrap\` and registers protocol handlers. |
| `OxideStrap.exe --uninstall` | Restores default Roblox protocol handlers and cleans shortcuts. |
| `OxideStrap.exe --sync-settings` | Synchronizes `config.json` and `ClientAppSettings.json` headlessly. |

---

## 🏗 Building from Source

Requires Rust (`1.75+`) with `x86_64-pc-windows-msvc` and `i686-pc-windows-msvc` targets on Windows:

```powershell
.\build_all.ps1
```

Outputs signed release artifacts into `dist\OxideStrap-x64.exe`, `dist\OxideStrap-x32.exe`, and `dist\OxideStrap-Installer.exe`.
