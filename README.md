<div align="center">

# ⚡ OxideStrap (`v0.3.0` Pre-Release)
### Early Testing & Early Access — Native Rust Roblox Bootstrapper for Windows

[![Pre-Release v0.3.0](https://img.shields.io/badge/PRE--RELEASE-v0.3.0%20(Early%20Testing)-f59e0b?style=for-the-badge)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.3.0)
[![Platform](https://img.shields.io/badge/Windows-x64%20%7C%20x32-0078D6?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.3.0)
[![Built in Rust](https://img.shields.io/badge/100%25-Native%20Rust-dea584?style=for-the-badge&logo=rust&logoColor=black)](https://github.com/AndrewPoke1232/oxidestrap)

---

### 📥 Direct Pre-Release Downloads (`v0.3.0` — Early Testing)

[![Download Installer](https://img.shields.io/badge/%E2%AC%87%20Download%20Installer%20(Recommended)-OxideStrap--Installer.exe-00c853?style=for-the-badge)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.3.0/OxideStrap-Installer.exe)

[![Download x64](https://img.shields.io/badge/%E2%AC%87%2064--Bit%20Standalone-OxideStrap--x64.exe-00b0ff?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.3.0/OxideStrap-x64.exe)
[![Download x32](https://img.shields.io/badge/%E2%AC%87%2032--Bit%20Standalone-OxideStrap--x32.exe-00b0ff?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.3.0/OxideStrap-x32.exe)
[![View Pre-Release Notes](https://img.shields.io/badge/%F0%9F%93%A6%20View%20Pre--Release%20Page-v0.3.0-f59e0b?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.3.0)

</div>

> **⚠️ Pre-Release / Early Testing Notice (`v0.3.0`)**
> This build is a **Pre-Release (`v0.3.0`) in Early Testing & Early Access** — not a finished `1.0` release. Features, FastFlag presets, and UI layouts are actively evolving during testing, and updates roll out automatically with a consent prompt through OxideStrap's built-in Self-Updater.

---

## 📦 Which File Should I Download?

| File | Description |
| :--- | :--- |
| **[`OxideStrap-Installer.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.3.0/OxideStrap-Installer.exe)** | **Recommended for new users.** Windows-only installer that detects whether your OS is `x64` or `x32`, lets you place shortcuts on your **Desktop**, **Taskbar**, both, or neither, and installs the matching signed executable automatically. |
| **[`OxideStrap-x64.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.3.0/OxideStrap-x64.exe)** | Standalone 64-bit Windows launcher (also used automatically by the built-in self-updater on 64-bit PCs). |
| **[`OxideStrap-x32.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.3.0/OxideStrap-x32.exe)** | Standalone 32-bit (`i686`) Windows launcher (also used automatically by the built-in self-updater on 32-bit PCs). |

---

## 🚀 Key Features (`v0.3.0` Pre-Release)

* **🔄 Auto-Update Notifier & Atomic Verified Self-Updater:**
  * Checks `AndrewPoke1232/oxidestrap` automatically on startup & every 30 minutes and notifies you with an **Update Now / Remind Me Later / Skip This Version** choice (never updates without your permission).
  * Enforces complete multi-architecture GitHub releases plus exact file-size & **SHA-256** verification before updating so a half-uploaded release can never break your install.
* **⚡ Live Fast-Indicate Splash HUD (`URI Handshake` | `FastFlags & GPU` | `Asset Mods` | `Client Spawn`):**
  * Shows live `roblox-player:` / `roblox://` URI handshake details and real millisecond pipeline execution telemetry with near-instant launch turnaround.
* **⚡ 1-Click Hardware-Aware "Maximize FPS" Optimizer:**
  * Designed for players who want maximum FPS without needing technical PC knowledge.
  * Automatically reads your real PC hardware (**CPU cores & SIMD, system RAM, GPU model & dedicated VRAM, and Monitor refresh rate `Hz`**), unlocks FPS smartly for your exact hardware tier without thermal-throttling entry-level laptops or locking your in-game 1–10 Roblox Graphics slider, and includes a **1-click Undo / Restore Previous Settings** button.
* **🛠 Roblox Studio Downloader, Installer & Update Checker:**
  * Downloads, extracts, and installs official `RobloxStudioBeta.exe` packages directly from `setup.rbxcdn.com` and checks for Roblox Studio updates just like `RobloxPlayerBeta.exe`.
* **📌 Desktop & Taskbar Shortcut Manager (Installer + In-App Menu):**
  * Choose **Desktop**, **Taskbar**, **Both**, or **None** during installation — and if you missed it, add shortcuts anytime from the **Dashboard** or **Installation** tab (with a smart confirmation prompt if the shortcut is already on your Desktop or Taskbar).
* **🌐 Live Server Geolocation, Ping (`ms`) & Closed-Server Detection:**
  * Tracks Recent Game Servers with Experience Name, Country/City, IP, and live RTT ping (`ms`), automatically pruning closed servers.
  * Configurable **Windows System Notifications** (Native WinRT Toast / Action Center) and **Custom Top-Right Screen HUD Overlay** (`OxideStrapHudBanner`, click-through over Fullscreen Roblox).
* **🎛 Real Engine FastFlags & Dual Player/Studio Profiles:**
  * Framerate unlocks (`60`, `144`, `165`, `240`, `360`, `Uncapped`) and Graphics API selector (`Direct3D 11`, `Direct3D 10`, `Vulkan`, `OpenGL`).
  * Separate Player (`RobloxPlayerBeta.exe`) and Studio (`RobloxStudioBeta.exe`) FastFlag isolation plus live Developer Console log streaming.
* **🎨 Asset & Mod Customization + Discord Rich Presence (RPC):** Custom fonts, classic death sound themes, `%LocalAppData%\OxideStrap\mods` mirroring, and zero-setup Discord IPC Rich Presence.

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
