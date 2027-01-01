<div align="center">

# ⚡ OxideStrap (`v0.4.1` Pre-Release)
### Early Testing & Early Access — Native Rust Roblox Bootstrapper for Windows

[![Pre-Release v0.4.1](https://img.shields.io/badge/PRE--RELEASE-v0.4.1%20(Early%20Testing)-f59e0b?style=for-the-badge)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.4.1)
[![Platform](https://img.shields.io/badge/Windows-x64%20%7C%20x32-0078D6?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.4.1)
[![Built in Rust](https://img.shields.io/badge/100%25-Native%20Rust-dea584?style=for-the-badge&logo=rust&logoColor=black)](https://github.com/AndrewPoke1232/oxidestrap)
[![License: MIT](https://img.shields.io/badge/License-MIT-green?style=for-the-badge)](LICENSE)

---

### 📥 Direct Pre-Release Downloads (`v0.4.1` — Early Testing)

[![Download Installer](https://img.shields.io/badge/%E2%AC%87%20Download%20Installer%20(Recommended)-OxideStrap--Installer.exe-00c853?style=for-the-badge)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.4.1/OxideStrap-Installer.exe)

[![Download x64](https://img.shields.io/badge/%E2%AC%87%2064--Bit%20Standalone-OxideStrap--x64.exe-00b0ff?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.4.1/OxideStrap-x64.exe)
[![Download x32](https://img.shields.io/badge/%E2%AC%87%2032--Bit%20Standalone-OxideStrap--x32.exe-00b0ff?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.4.1/OxideStrap-x32.exe)
[![View Pre-Release Notes](https://img.shields.io/badge/%F0%9F%93%A6%20View%20Pre--Release%20Page-v0.4.1-f59e0b?style=flat-square)](https://github.com/AndrewPoke1232/oxidestrap/releases/tag/v0.4.1)

</div>

> **⚠️ Pre-Release / Early Testing Notice (`v0.4.1`)**
> This build is a **Pre-Release (`v0.4.1`) in Early Testing & Early Access** — not a finished `1.0` release. Features, FastFlag presets, and UI layouts are actively evolving during testing, and updates roll out automatically with a consent prompt through OxideStrap's built-in Self-Updater.

---

## 📦 Which File Should I Download?

| File | Description |
| :--- | :--- |
| **[`OxideStrap-Installer.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.4.1/OxideStrap-Installer.exe)** | **Recommended for new users.** Windows-only installer that detects whether your OS is `x64` or `x32`, lets you place shortcuts on your **Desktop**, **Taskbar**, both, or neither, and installs the matching executable automatically. |
| **[`OxideStrap-x64.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.4.1/OxideStrap-x64.exe)** | Standalone 64-bit Windows launcher (also used automatically by the built-in self-updater on 64-bit PCs). |
| **[`OxideStrap-x32.exe`](https://github.com/AndrewPoke1232/oxidestrap/releases/download/v0.4.1/OxideStrap-x32.exe)** | Standalone 32-bit (`i686`) Windows launcher (also used automatically by the built-in self-updater on 32-bit PCs). |

---

## 🚀 Key Features (`v0.4.1` Pre-Release)

* **🎯 Deterministic Zero-Overhead Input Lag Reduction Suite (Player + Studio):**
  * **1-Click `[Ultra-Low Input Lag]` Zero-Queue Preset** preserves 100% native visuals while engaging a VRR / zero-saturation headroom FPS cap (preventing 99% GPU queue buildup), **GPU Ultra Low Latency** (`Off` / `On` / `Ultra` across NVIDIA NVAPI DRS `0x10835000`+`0x0005F543`, Intel IGCL Boost Mode with fallback, and AMD ADLX Anti-Lag + Enhanced Sync Off with crash-safe restore), `0.5ms` timer, crash-safe session-scoped **1:1 Raw Pointer Linearity (`SPI_SETMOUSE`)**, HKCU cleanup of conflicting `DISABLEDXMAXIMIZEDWINDOWEDMODE` compat layers, and 60Hz/LowLatency replication.
  * Cuts OxideStrap's own background overhead by **>80%** via O(1) live-PID QoS re-assertion + single-snapshot 30s discovery, `BELOW_NORMAL` / `MEMORY_PRIORITY_LOW` `--tray` self-demotion, and 50ms idle backoff on unfocused/minimized Studio overlays — plus a read-only **Input Latency Pipeline Audit** (MPO, HAGS, VBS/HVCI, FilterKeys, Pointer Precision, FSO conflicts) and on-demand **`[Measure Timer Jitter & Mouse Hz (3s)]`** verifier.

* **📦 Deterministic `.rbxm` / `.rbxmx` Roblox Studio Model Opener:**
  * Double-click `.rbxm` or `.rbxmx` model files in Windows Explorer, drag & drop them onto the OxideStrap Dashboard, or pick them via **Open Place / Model in Studio...** to open them directly in **Roblox Studio** with your Studio FastFlags active.
  * Uses a **format-preserving lossless chunk wrapper** (supporting Raw, LZ4, Zstd, and XML models by magic bytes) that copies every `PROP`, `SSTR`, and `META` chunk bit-for-bit verbatim, deterministically routes roots (`Workspace`, `StarterGui`, `Lighting`, or root services), never modifies your original `.rbxm` file, handles duplicate launches without file locks, and leaves existing `.rbxl`/`.rbxlx` bindings untouched.

* **⚡ Zero-Downgrade Deterministic FPS & 3-Vendor GPU Tuning (Player + Studio):**
  * **Zero-Downgrade FPS Boost** unlocks hardware-safe FPS with **100% native visuals untouched**, engaging Hybrid P-Core / AMD X3D V-Cache soft CPU-set pinning, `0.5ms` `NtSetTimerResolution` (with Win11 watcher throttling opt-out), working-set memory priority protection, and crash-safe AC-only Best Performance power mode.
  * Native lossless driver tuning across **NVIDIA NVAPI DRS**, **AMD ADLX** (Anti-Lag, Chill-Off, VSync/FRTC bypass with crash-safe restore), and **Intel IGCL** (Xe Low Latency, Endurance Gaming Off on AC), plus titlebar-safe Dedicated GPU preference (`GpuPreference=2`) and continuous runtime parity for **Roblox Studio**.
* **🎨 12 Animated Aesthetic Themes, Custom GIF Theme Studio & Authentic 2006 Cursor:**
  * Includes **Solar System**, **Star Gazer**, **Oxide Midnight**, **Japanese Sakura Tree**, **Nordic Aurora**, and 7 more built-in themes with unique deterministic non-repeating ambient effects, plus a simplified **Custom Themes & Animated GIF Studio** and authentic **Classic 2006 Roblox Cursor**.
* **🛡 Automatic Crash Reports (Player, Studio & OxideStrap) + Auto-Send to Developers:**
  * Automatically captures and submits privacy-redacted crash reports (Windows NTSTATUS exit code, Crashpad `.dmp` metadata, active FastFlags, hardware/runtime info, and sanitized log tail) even when `RobloxCrashHandler.exe` is disabled — **enabled by default** so crashes get fixed quickly (no account required, protected by SHA-256 Proof-of-Work and double redaction with zero usernames, local paths, cookies, tokens, or auth tickets), and easily turned off anytime in **Console & Crashes -> Crash Reports & Settings** or **Settings -> Updates & About**, with manual 1-click send and pre-filled GitHub Issue fallback.
* **🖱 Experimental Roblox Studio Monitor-Hz Cursor Overlay:**
  * Optional pure external Win32 DWM VBlank-synced click-through overlay for Roblox Studio Play-Solo viewports that keeps the cursor smooth at full monitor refresh rate during low viewport FPS, stays anchored (never disappearing) during right-click camera orbit while still supporting free right-click drag scripts, and sleeps at 50ms idle backoff when Studio is unfocused or minimized.
* **🛡 Launch Safety, Per-Game Auto-Profiles & Portable Backups:**
  * **Per-Game Auto-Profiles (`PlaceId` Rules):** Automatically apply a saved profile when joining bound experiences and restore your default afterward.
  * **1-Click Safe Mode (`--safe-mode`):** Launch Roblox with zero custom FastFlags or mods without touching your saved configuration.
  * **Pre-Launch Crash Doctor Guard:** Detects conflicting rendering APIs or crash-prone flags before launch with 1-click Auto-Repair.
  * **Full `.zip` Portable Backup & Restore + 1-Click Player Rollback:** Bundle config, profiles, mods/packs, custom assets, and server favorites/notes into one archive, and roll back to the previous working Roblox Player build in one click.
* **🖥 System Tray Companion, Multi-Instance & Window Ergonomics:**
  * Right-click tray submenus for **Switch Profile/Preset**, **Favorite Servers (1-Click Join)**, **Clean Cache**, and optional **Start with Windows**.
  * Per-session **Multi-Instance Controls** (Focus Window, Copy Server Link, Close PID), persistent window size/position/tab, **UI Scale (`90%–125%`) & Compact Density**, and global hotkeys (`Ctrl+K`, `Ctrl+1..8`, `Ctrl+F`, `Ctrl+Shift+L`).
* **🎛 Unified FastFlags Search, Undo/Redo & Bidirectional Studio Sync:**
  * Filter visual toggles, engineering presets, and catalog flags from one search bar; multi-step JSON Undo/Redo with Import Diff Preview; selective bidirectional Player <-> Studio FastFlag sync & diff.
  * **1-Click Hardware-Aware "Maximize FPS" Optimizer** with Undo/Restore, plus full Roblox Studio installer and update checker.
* **🔊 Mods Hub with Live Audio Preview, Pack Priority & `.zip`/Drag-and-Drop Import:**
  * Live **Play Test Audio** preview for death sounds (`Default`, `Classic OOF`, `Minecraft`, `Custom`), live font & dark/light cursor previews, Move Up/Down mod pack priority ordering with conflict-winner badges, and 1-click `.zip` / drag-and-drop mod pack import.
* **🌐 Server History, Re-Showable HUD, Developer Console & Discord Privacy:**
  * Full Server History view with Favorites/max-ping filters, visit counts, best ping stats, JSON/CSV export, and flexible link copy (`roblox://`, web URL, `placeId:jobId`).
  * Live Server HUD Overlay with on-demand re-show and configurable **High-Ping Alert** threshold.
  * Developer Console live error/warning tab badge, **Prev / Next Error** jump, `-exclude` filters, `FLog::*` channel pills, and case-sensitive/regex search.
  * Granular **Discord Rich Presence** privacy controls (hide game name, hide Join button, custom Studio detail) and **Auto / Selective Cache & Log Cleaner**.
* **🔄 Auto-Update Notifier & Atomic Verified Self-Updater:**
  * Checks `AndrewPoke1232/oxidestrap` automatically on startup & every 30 minutes with an **Update Now / Remind Me Later / Skip This Version** choice and exact file-size + **SHA-256** verification before installing.

---

## 🛠 Command-Line Interface

| Command | Action |
| :--- | :--- |
| `OxideStrap.exe` | Opens the OxideStrap Configuration Dashboard. |
| `OxideStrap.exe "roblox-player:..."` | Intercepts browser launch, applies FastFlags & mods, and boots Roblox. |
| `OxideStrap.exe "path\to\model.rbxm"` | Wraps a `.rbxm` / `.rbxmx` model losslessly into a preview Studio place and opens Roblox Studio. |
| `OxideStrap.exe --safe-mode` | Launches Roblox in Safe Mode with zero custom FastFlags or asset mods without overwriting saved settings. |
| `OxideStrap.exe --install` | Installs to `%LocalAppData%\OxideStrap\` and registers protocol handlers. |
| `OxideStrap.exe --uninstall` | Restores default Roblox protocol handlers and cleans shortcuts. |
| `OxideStrap.exe --sync-settings` | Synchronizes `config.json` and `ClientAppSettings.json` headlessly. |

---

## 🏗 Building from Source

Requires Rust (`1.75+`) with `x86_64-pc-windows-msvc` and `i686-pc-windows-msvc` targets on Windows:

```powershell
.\build_all.ps1
```

Outputs release artifacts into `dist\OxideStrap-x64.exe`, `dist\OxideStrap-x32.exe`, and `dist\OxideStrap-Installer.exe`.

---

## 🔒 Security, Privacy & Code Signing

* **Open Source & MIT Licensed:** Full source code is public under the [MIT License](LICENSE). You can inspect every line and build the exact binaries yourself via `.\build_all.ps1` or GitHub Actions (`.github/workflows/release.yml`).
* **Antivirus False Positives on Pre-Releases:** Early pre-release builds not yet signed by a publicly trusted Certificate Authority can occasionally trigger 1–2 generic machine-learning warnings on VirusTotal (such as `SecureAge` or `Trapmine`) because OxideStrap embeds icon/audio assets and calls standard Windows tuning APIs (`OpenProcess` CPU-set pinning, `ntdll.dll` timer resolution, and GPU vendor driver libraries). See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md) for our release integrity, signing roadmap, and privacy guarantees.
