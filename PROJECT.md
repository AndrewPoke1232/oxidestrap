# Project: OxideStrap Fix & Enhancement Suite

## Architecture
OxideStrap is a native Rust-based bootstrapper, launcher, and FastFlag editor for Roblox on Windows (utilizing `eframe`/`egui 0.29`, `ureq 2.10`, and `windows-sys 0.59`).

### Core Subsystems:
1. **Rendering & FastFlag Engine** (`src/fastflags/`, `src/config/`):
   - `FastFlagManager` maintains in-memory flag state, presets, sanitization, and serialization to `ClientAppSettings.json`.
   - `sync_config_from_flags_map` syncs UI state with active flags.
2. **Audio & Asset Modification** (`src/assets/`, `src/launcher/asset_mod.rs`):
   - `AssetModManager` extracts/replaces Roblox client sound assets with custom sound themes.
   - Embedded Vorbis assets in `src/assets/sounds/` compile directly into the binary.
3. **FastFlag Catalog & CDN Sync** (`src/fastflags/catalog.rs`):
   - Catalog management providing autocomplete, search, descriptions, and presets.
   - Caches CDN responses (`https://clientsettingscdn.roblox.com/v1/settings/application?applicationName=PCDesktopClient`) locally to `%LocalAppData%\OxideStrap\fastflags_catalog_cache.json`.
4. **Launch & Deep Link Protocol Engine** (`src/launcher/protocol.rs`, `src/launcher/server_tracker.rs`, `src/launcher/fast_launch.rs`):
   - Intercepts and parses Roblox launch protocols and deep links (`roblox://experiences/start?...`).
   - Translates or passes deep link parameters to `RobloxPlayerBeta.exe` using native `--app --deeplink` flags.
5. **Dashboard & UI Layer** (`src/ui/app.rs`):
   - Renders tabbed interface with bottom status and action bars.

## Feature Inventory
| # | Feature | Description | Milestone | Source |
|---|---------|-------------|-----------|--------|
| 1 | Vulkan Persistence | Prevent automated sanitization override to D3D11; keep `FFlagDebugGraphicsPreferVulkan: True` | M1 | ORIGINAL_REQUEST §R1 |
| 2 | FPS 0 vs Uncapped | Decouple 0 FPS from uncapped; use `2147483647` for Uncapped; remove legacy `9999` | M1 | ORIGINAL_REQUEST §R2 |
| 3 | Full Minecraft Sound | Replace truncated ~280ms asset with authentic full Vorbis damage audio (>400ms) | M2 | ORIGINAL_REQUEST §R3 |
| 4 | Online Flag Catalog | Fetch ~23,900+ flags from Roblox CDN; local cache in `%LocalAppData%\OxideStrap` with offline fallback | M3 | ORIGINAL_REQUEST §R4 |
| 5 | Deep Link Rejoin | Rejoin direct instance via `--app --deeplink` protocol handling instead of PlaceLauncher fallback | M4 | ORIGINAL_REQUEST §R5 |
| 6 | Dashboard UI Wrap | Remove redundant install button; wrap bottom action bar with `ui.horizontal_wrapped` | M5 | ORIGINAL_REQUEST §R6 |
| 7 | Full E2E & Hardening | Pass 100% of E2E and regression test suite (Tiers 1-5) | M6 | ORIGINAL_REQUEST Acceptance Criteria |

## Milestones
| # | Name | Scope | Dependencies | Status |
|---|------|-------|-------------|--------|
| M1 | Rendering & FPS Differentiation | Fix Vulkan persistence in `sanitize_flags_map` & `sync_config_from_flags_map`; decouple 0 FPS and Uncapped (`2147483647`) | none | PLANNED |
| M2 | Authentic Minecraft Audio | Update `ouch_minecraft.ogg` with full-length Vorbis audio; update tests and verification | none | PLANNED |
| M3 | Online FastFlag Catalog & Caching | Implement CDN fetcher, local persistent cache file, catalog search/autocomplete | none | PLANNED |
| M4 | Deep-Link Rejoining | Fix `LaunchParams` protocol parsing to pass `--app --deeplink` for instance rejoining | none | PLANNED |
| M5 | Dashboard Bottom Bar Refinement | Remove redundant install button; wrap bottom bar buttons in `ui.horizontal_wrapped` | none | PLANNED |
| M6 | Final Verification & E2E Suite Pass | Pass all E2E test tiers (1-4) and adversarial coverage hardening (Tier 5) | M1, M2, M3, M4, M5 | PLANNED |

## Interface Contracts
### Rendering & FastFlag Manager Contract
- `RenderingApi::Vulkan`: When selected, `sanitize_flags_map` MUST preserve `FFlagDebugGraphicsPreferVulkan: "True"` and `FFlagDebugGraphicsDisableVulkan: "False"`, and MUST NOT force `FFlagDebugGraphicsPreferD3D11: "True"`.
- `DFIntTaskSchedulerTargetFps`:
  - Target FPS = 0 -> serialized as `"0"`.
  - Target FPS = Uncapped -> serialized as `"2147483647"`.
  - Target FPS = N (> 0) -> serialized as `N.to_string()`.
  - Legacy `"9999"` -> parsed and upgraded to `2147483647`.
- FastFlag Catalog Contract:
  - Cache path: `%LocalAppData%\OxideStrap\fastflags_catalog_cache.json`.
  - In-memory struct: `CatalogFlag` with flags map from CDN response.
- Protocol Contract:
  - Input: `roblox://experiences/start?placeId=<P>&gameInstanceId=<J>`
  - Output launch args: `--app --deeplink "roblox://experiences/start?placeId=<P>&gameInstanceId=<J>"` (or preserved URI).

## Code Layout
- `src/config/mod.rs` & `src/config/rendering.rs`: Configuration types.
- `src/fastflags/manager.rs`: FastFlag sanitization, sync, and generation.
- `src/fastflags/catalog.rs`: Catalog definition, fetcher, caching, autocomplete.
- `src/assets/sounds/ouch_minecraft.ogg`: Sound asset.
- `src/launcher/asset_mod.rs`: Sound theme injection.
- `src/launcher/protocol.rs`: Protocol URI parsing and execution argument generation.
- `src/ui/app.rs`: Dashboard UI bottom bar layout.
- `tests/`: Integration and E2E verification suites.
