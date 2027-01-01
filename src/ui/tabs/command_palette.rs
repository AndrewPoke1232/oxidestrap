use std::time::Instant;

use eframe::egui;

use crate::config::{UiTheme, UNLIMITED_FPS};
use crate::launcher::cleaner::RobloxCleaner;
use crate::launcher::cpu_features::CpuFeatures;
use crate::launcher::crash_doctor::{CrashDoctor, DiagnosticReport};
use crate::launcher::updater::RobloxUpdater;
use crate::profiles::BuiltInPreset;
use crate::ui::app::{ActiveTab, MainWindow};
use crate::ui::i18n::{
    effective_language, shape_arabic_for_egui, tr_owned, tr_str, AppLanguage,
};
use crate::ui::icons::{icon_button_colored, paint_ui_icon, UiIcon};
use crate::ui::style::StyleManager;
use crate::ui::tabs::{
    ModsSubTab, PerformanceSubTab, SettingsSubTab, SetupSubTab, SocialProfilesSubTab,
};
use crate::ui::themes::ThemePalette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum PaletteAction {
    SwitchTab(ActiveTab),
    OpenPerfSubTab(PerformanceSubTab),
    OpenCrashReports,
    OpenModsSubTab(ModsSubTab),
    OpenSocialSubTab(SocialProfilesSubTab),
    OpenSetupSubTab(SetupSubTab),
    OpenSettingsSubTab(SettingsSubTab),
    SetUiTheme(UiTheme),
    SaveSettings,
    RevertUnsaved,
    LaunchPlayer,
    LaunchSafeMode,
    LaunchStudio,
    LaunchRuStudio,
    LaunchOfficialStudio,
    ToggleRuStudio,
    CleanCache,
    KillRoblox,
    ApplyPreset(BuiltInPreset),
    TogglePrivacyMode,
    SwitchFastFlagsTarget(bool),
    CopyDiagReport,
    OpenShortcutsHelp,
    OpenReleaseNotes,
    CheckLauncherUpdates,
    ToggleTray,
    ShowActiveServerHud,
}

pub(in crate::ui) struct PaletteItem {
    pub title: &'static str,
    pub subtitle: &'static str,
    pub keywords: &'static str,
    pub action: PaletteAction,
}

const PALETTE_ITEMS: &[PaletteItem] = &[
    PaletteItem {
        title: "Tab: Dashboard & Launch Overview",
        subtitle: "Launch Roblox/Studio, Smart FPS trigger, Active Server, Quick-Join, Recent Servers",
        keywords: "dashboard home server rejoin history quick join launch",
        action: PaletteAction::SwitchTab(ActiveTab::Dashboard),
    },
    PaletteItem {
        title: "Tab: Performance & FastFlags",
        subtitle: "Target FPS, graphics, OS/GPU/input latency tuning, live JSON FastFlags editor",
        keywords: "performance fastflags fps vulkan d3d11 graphics lighting json editor latency",
        action: PaletteAction::SwitchTab(ActiveTab::FastFlags),
    },
    PaletteItem {
        title: "Section: Performance -> OS, GPU & Latency Tuning",
        subtitle: "CPU priority, P-core pinning, 0.5ms timer, Game Mode, NVAPI/ADLX/IGCL, 3s benchmarker",
        keywords: "os gpu latency priority timer pcore x3d power game mode mouse accel benchmark nvapi",
        action: PaletteAction::OpenPerfSubTab(PerformanceSubTab::OsGpuLatency),
    },
    PaletteItem {
        title: "Section: Performance -> FastFlags Code Editor & Studio Sync",
        subtitle: "Live ClientAppSettings.json editor, Studio <-> Player diff, 29K+ CDN catalog, Crash Doctor",
        keywords: "fastflags editor json code studio sync diff catalog autocomplete crash doctor",
        action: PaletteAction::OpenPerfSubTab(PerformanceSubTab::FastFlagsEditor),
    },
    PaletteItem {
        title: "Tab: Console & Crashes",
        subtitle: "Live Roblox Player / Studio log stream, filter, search, and crash reports",
        keywords: "console logs luau output error warning stream crashes",
        action: PaletteAction::SwitchTab(ActiveTab::DeveloperConsole),
    },
    PaletteItem {
        title: "Section: Console & Crashes -> Crash Reports & Settings",
        subtitle: "Inspect saved Roblox/Studio/OxideStrap crash reports, 1-click send, and crash preferences",
        keywords: "crash reports snapshots send developers automatic crash settings",
        action: PaletteAction::OpenCrashReports,
    },
    PaletteItem {
        title: "Tab: Mods & Assets",
        subtitle: "Multi-state cursors, custom fonts, death sounds, and modular mod packs",
        keywords: "mods assets cursor font sound oof pack custom",
        action: PaletteAction::SwitchTab(ActiveTab::Mods),
    },
    PaletteItem {
        title: "Section: Mods & Assets -> Cursors",
        subtitle: "Built-in & multi-state custom cursor themes, hotspot adjuster, Studio Monitor-Hz overlay",
        keywords: "cursor mouse hotspot ani gif cur crosshair studio overlay shiftlock",
        action: PaletteAction::OpenModsSubTab(ModsSubTab::Cursors),
    },
    PaletteItem {
        title: "Section: Mods & Assets -> Fonts & Sounds",
        subtitle: "11 in-game font presets + live preview, Classic OOF / Minecraft / custom death sound",
        keywords: "fonts ttf otf sounds oof minecraft death audio preview",
        action: PaletteAction::OpenModsSubTab(ModsSubTab::FontsSounds),
    },
    PaletteItem {
        title: "Section: Mods & Assets -> Mod Packs",
        subtitle: "Drag & drop .zip packs, priority order, conflict checker, apply mods to Studio",
        keywords: "mod packs zip conflicts priority folder studio mods",
        action: PaletteAction::OpenModsSubTab(ModsSubTab::ModPacks),
    },
    PaletteItem {
        title: "Tab: Themes & Visual Appearance (20 Themes + Custom & GIFs)",
        subtitle: "Switch 20 built-in animated themes or design custom color/GIF themes",
        keywords: "themes appearance skin color sakura solar system star gazer gif custom japan dark glass",
        action: PaletteAction::SwitchTab(ActiveTab::Themes),
    },
    PaletteItem {
        title: "Theme: Oxide Midnight (Default)",
        subtitle: "Signature deep navy-slate glass with electric cyan & cobalt accents",
        keywords: "theme oxide midnight default blue cyan dark glass",
        action: PaletteAction::SetUiTheme(UiTheme::OxideMidnight),
    },
    PaletteItem {
        title: "Theme: Japanese Sakura Tree (Japan Edition)",
        subtitle: "Twilight Kyoto plum glass with illustrated cherry-blossom tree & drifting petals",
        keywords: "theme sakura cherry blossom japan japanese tree pink petals kyoto anime",
        action: PaletteAction::SetUiTheme(UiTheme::JapaneseSakura),
    },
    PaletteItem {
        title: "Theme: Kyoto Matcha Zen (Japan Zen)",
        subtitle: "Calm forest-jade charcoal glass with ceremonial matcha sage & bamboo stalks",
        keywords: "theme matcha kyoto zen japan green bamboo forest tea",
        action: PaletteAction::SetUiTheme(UiTheme::KyotoMatcha),
    },
    PaletteItem {
        title: "Theme: Crimson Torii (Japan Lacquer)",
        subtitle: "Sumi-ink lacquer glass with vermilion torii red & subtle rising sun halo",
        keywords: "theme crimson torii red japan samurai ronin lacquer shrine",
        action: PaletteAction::SetUiTheme(UiTheme::CrimsonTorii),
    },
    PaletteItem {
        title: "Theme: Neo-Tokyo Cyber (Cyberpunk)",
        subtitle: "Electric midnight violet glass with synthwave cyan & hot magenta neon",
        keywords: "theme neo tokyo cyber cyberpunk neon magenta purple synthwave",
        action: PaletteAction::SetUiTheme(UiTheme::NeoTokyoNeon),
    },
    PaletteItem {
        title: "Theme: Nordic Aurora (Northern Lights)",
        subtitle: "Polar slate-blue glass with glacial emerald & aurora ribbons",
        keywords: "theme nordic aurora northern lights emerald mint frost ice",
        action: PaletteAction::SetUiTheme(UiTheme::NordicAurora),
    },
    PaletteItem {
        title: "Theme: Sunset Vaporwave (Retrowave)",
        subtitle: "Warm twilight violet glass with coral-peach & amber sunset stripes",
        keywords: "theme sunset vaporwave retrowave peach coral orange amber dusk",
        action: PaletteAction::SetUiTheme(UiTheme::SunsetVapor),
    },
    PaletteItem {
        title: "Theme: Obsidian & Gold (Luxury)",
        subtitle: "Matte carbon-black glass accented with brushed champagne gold & filigree",
        keywords: "theme obsidian gold black luxury champagne deco carbon",
        action: PaletteAction::SetUiTheme(UiTheme::ObsidianGold),
    },
    PaletteItem {
        title: "Theme: Black & Silver (Platinum)",
        subtitle: "Matte obsidian-black glass accented with brushed sterling silver prisms & chrome sheen",
        keywords: "theme black silver obsidian platinum chrome sterling luxury prism bezel",
        action: PaletteAction::SetUiTheme(UiTheme::ObsidianSilver),
    },
    PaletteItem {
        title: "Theme: Abyssal Deep Sea (Bioluminescent)",
        subtitle: "Deep ocean trench teal-navy glass with bioluminescent aqua currents",
        keywords: "theme abyssal ocean deep sea aqua teal water wave",
        action: PaletteAction::SetUiTheme(UiTheme::AbyssalOcean),
    },
    PaletteItem {
        title: "Theme: Amethyst Velvet (Celestial)",
        subtitle: "Royal plum-charcoal glass with luminous lavender mist & stardust",
        keywords: "theme amethyst velvet purple lavender orchid violet stars celestial",
        action: PaletteAction::SetUiTheme(UiTheme::AmethystVelvet),
    },
    PaletteItem {
        title: "Theme: Solar System (Cosmos)",
        subtitle: "Heliospheric obsidian glass with glowing sun, orbiting planets, ringed Saturn & comets",
        keywords: "theme solar system cosmos planets sun saturn orbit space comets galaxy",
        action: PaletteAction::SetUiTheme(UiTheme::SolarSystem),
    },
    PaletteItem {
        title: "Theme: Star Gazer (Observatory)",
        subtitle: "Deep indigo night sky with glowing constellations, nebulae & unique shooting stars",
        keywords: "theme star gazer stargazer observatory stars constellations shooting meteor nebula night",
        action: PaletteAction::SetUiTheme(UiTheme::StarGazer),
    },
    PaletteItem {
        title: "Theme: Glacier Frost (Arctic)",
        subtitle: "Crisp arctic cobalt-ice glass with crystalline frost prisms & drifting snowflakes",
        keywords: "theme glacier frost arctic snow ice winter crystal cold blue white",
        action: PaletteAction::SetUiTheme(UiTheme::GlacierFrost),
    },
    PaletteItem {
        title: "Theme: Volcanic Magma (Inferno)",
        subtitle: "Basalt obsidian glass veined with glowing molten fissures & rising volcanic sparks",
        keywords: "theme volcanic magma lava inferno fire ember orange basalt volcano",
        action: PaletteAction::SetUiTheme(UiTheme::VolcanicMagma),
    },
    PaletteItem {
        title: "Theme: Emerald Matrix (Terminal)",
        subtitle: "Deep CRT phosphor-black glass with cascading digital rain columns & green glow",
        keywords: "theme emerald matrix terminal hacker code digital rain green crt phosphor",
        action: PaletteAction::SetUiTheme(UiTheme::EmeraldMatrix),
    },
    PaletteItem {
        title: "Theme: Stormfront Lightning (Tempest)",
        subtitle: "Thunderhead storm-slate glass lit by rolling clouds, rain & forked lightning",
        keywords: "theme stormfront storm lightning thunder tempest electric rain clouds",
        action: PaletteAction::SetUiTheme(UiTheme::StormfrontLightning),
    },
    PaletteItem {
        title: "Theme: Autumn Maple (Momiji)",
        subtitle: "Warm roasted-espresso glass with a silhouetted maple bough & tumbling momiji leaves",
        keywords: "theme autumn maple fall momiji leaves japan orange amber gold bough",
        action: PaletteAction::SetUiTheme(UiTheme::AutumnMaple),
    },
    PaletteItem {
        title: "Theme: Solar Eclipse (Totality)",
        subtitle: "Total eclipse umbra glass ringed by blazing plasma corona & diamond-ring flare",
        keywords: "theme solar eclipse totality corona sun moon space dark gold diamond ring",
        action: PaletteAction::SetUiTheme(UiTheme::SolarEclipse),
    },
    PaletteItem {
        title: "Theme: Retro Synth Grid (Outrun 84)",
        subtitle: "80s Outrun indigo glass with a sliced neon sun, wireframe peaks & laser grid",
        keywords: "theme retro synth outrun 80s grid laser neon sun mountain vaporwave synthwave",
        action: PaletteAction::SetUiTheme(UiTheme::RetroSynth),
    },
    PaletteItem {
        title: "Theme: Midnight Rain (Lo-Fi)",
        subtitle: "Cozy rain-soaked blue-charcoal glass with warm streetlamp bokeh & puddle ripples",
        keywords: "theme midnight rain lofi lo-fi cozy night bokeh streetlamp puddle chill",
        action: PaletteAction::SetUiTheme(UiTheme::MidnightRain),
    },
    PaletteItem {
        title: "Tab: Social & Profiles",
        subtitle: "Discord Rich Presence, Server HUD & Ping Alerts, Saved Profiles & Backups",
        keywords: "social integrations discord notification hud corner duration privacy profiles backup bloxstrap",
        action: PaletteAction::SwitchTab(ActiveTab::Integrations),
    },
    PaletteItem {
        title: "Section: Social & Profiles -> Server HUD & Alerts",
        subtitle: "Windows Toast, Fullscreen HUD corner/duration, Streamer IP mask, High-Ping threshold",
        keywords: "server hud overlay notifications toast corner duration ping threshold streamer privacy",
        action: PaletteAction::OpenSocialSubTab(SocialProfilesSubTab::ServerHud),
    },
    PaletteItem {
        title: "Section: Social & Profiles -> Profiles & Backups",
        subtitle: "1-click presets, saved profiles, portable .zip backup, PlaceId auto-rules, Bloxstrap import",
        keywords: "profiles presets backup zip export import placeid rules bloxstrap migration",
        action: PaletteAction::OpenSocialSubTab(SocialProfilesSubTab::ProfilesBackups),
    },
    PaletteItem {
        title: "Tab: Setup & Maintenance",
        subtitle: "Roblox/Studio updates, version pinning & rollback, protocols, shortcuts, cache cleaner",
        keywords: "setup maintenance installation protocol shortcuts version pin rollback channel prune clean cache",
        action: PaletteAction::SwitchTab(ActiveTab::Installation),
    },
    PaletteItem {
        title: "Section: Setup & Maintenance -> Versions & Rollback",
        subtitle: "Pin older Player builds, 1-click rollback, deployment channel (LIVE/zcanary), prune builds",
        keywords: "versions pin rollback older build channel live zcanary prune",
        action: PaletteAction::OpenSetupSubTab(SetupSubTab::VersionsRollback),
    },
    PaletteItem {
        title: "Section: Setup & Maintenance -> Protocols & Shortcuts",
        subtitle: "Register roblox-player://, roblox-studio://, .rbxm/.rbxmx, Desktop & Taskbar shortcuts",
        keywords: "protocols register rbxm rbxmx shortcuts desktop taskbar pin",
        action: PaletteAction::OpenSetupSubTab(SetupSubTab::ProtocolsShortcuts),
    },
    PaletteItem {
        title: "Section: Setup & Maintenance -> Cache & Storage",
        subtitle: "Selective cache/log cleaner, retention days, auto-clean on launch/exit, AppData folder",
        keywords: "cache storage cleaner logs retention appdata disk space",
        action: PaletteAction::OpenSetupSubTab(SetupSubTab::CacheStorage),
    },
    PaletteItem {
        title: "Tab: Settings & About",
        subtitle: "UI Scale, Compact Density, Startup Tab, Multi-Instance, System Tray, OxideStrap updates",
        keywords: "settings about donate update tray scale compact density startup tab multi instance diagnostic",
        action: PaletteAction::SwitchTab(ActiveTab::AboutDonate),
    },
    PaletteItem {
        title: "Section: Settings & About -> OxideStrap Updates & About",
        subtitle: "Check GitHub releases, self-update, donation link, CPU portability & diagnostics",
        keywords: "about donate self update github releases hardware cpu portability diagnostic",
        action: PaletteAction::OpenSettingsSubTab(SettingsSubTab::UpdatesAbout),
    },
    PaletteItem {
        title: "Action: Launch Roblox Client (Ctrl+Shift+L)",
        subtitle: "Open Splash HUD and start Roblox Player Beta",
        keywords: "launch play start roblox player hotkey",
        action: PaletteAction::LaunchPlayer,
    },
    PaletteItem {
        title: "Action: Launch Roblox in Safe Mode",
        subtitle: "Launch Roblox with zero custom FastFlags and no asset mods (non-destructive)",
        keywords: "safe mode launch clean zero fastflags no mods vanilla",
        action: PaletteAction::LaunchSafeMode,
    },
    PaletteItem {
        title: "Action: Launch Roblox Studio",
        subtitle: "Open Studio (uses RuStudio if enabled, or official Roblox Studio with FastFlags)",
        keywords: "launch open roblox studio edit rustudio",
        action: PaletteAction::LaunchStudio,
    },
    PaletteItem {
        title: "Action: Launch RuStudio (Fast Native Editor)",
        subtitle: "Launch RuStudio directly without toggling your default Studio setting",
        keywords: "launch open rustudio fast rust studio editor",
        action: PaletteAction::LaunchRuStudio,
    },
    PaletteItem {
        title: "Action: Launch Official Roblox Studio",
        subtitle: "Launch official RobloxStudioBeta.exe once even when RuStudio mode is enabled",
        keywords: "launch open official roblox studio beta fastflags",
        action: PaletteAction::LaunchOfficialStudio,
    },
    PaletteItem {
        title: "Toggle: Use RuStudio for Roblox Studio",
        subtitle: "Switch between RuStudio fast editor and official Roblox Studio for launches & website Edit links",
        keywords: "toggle rustudio roblox studio fast editor website edit",
        action: PaletteAction::ToggleRuStudio,
    },
    PaletteItem {
        title: "Action: Save Settings Now (Ctrl+S)",
        subtitle: "Persist configuration, FastFlags, XML FPS cap, and mod themes",
        keywords: "save write settings json",
        action: PaletteAction::SaveSettings,
    },
    PaletteItem {
        title: "Action: Revert Unsaved Changes",
        subtitle: "Restore last saved config and discard pending FastFlags edits",
        keywords: "revert undo discard changes",
        action: PaletteAction::RevertUnsaved,
    },
    PaletteItem {
        title: "Action: Clean Roblox Cache & Logs",
        subtitle: "Free disk space by clearing stale logs, HTTP cache, and crash dumps",
        keywords: "clean purge cache logs disk storage",
        action: PaletteAction::CleanCache,
    },
    PaletteItem {
        title: "Action: Kill All Roblox Processes",
        subtitle: "Terminate active or stuck RobloxPlayerBeta and CrashHandler processes",
        keywords: "kill close stop force terminate roblox",
        action: PaletteAction::KillRoblox,
    },
    PaletteItem {
        title: "Preset: Apply Balanced Default (240 FPS, D3D11)",
        subtitle: "Standard visuals with responsive 240 FPS target",
        keywords: "preset balanced 240",
        action: PaletteAction::ApplyPreset(BuiltInPreset::BalancedDefault),
    },
    PaletteItem {
        title: "Preset: Apply Competitive FPS (Uncapped)",
        subtitle: "Uncapped FPS, Voxel, Low textures, No PostFX/Grass, 60Hz network",
        keywords: "preset competitive fps boost uncapped pvp",
        action: PaletteAction::ApplyPreset(BuiltInPreset::CompetitiveFps),
    },
    PaletteItem {
        title: "Preset: Apply Max Graphics (Future Is Bright, 4x MSAA)",
        subtitle: "Maximum visual fidelity at 144 FPS",
        keywords: "preset max graphics quality msaa lighting",
        action: PaletteAction::ApplyPreset(BuiltInPreset::MaxGraphics),
    },
    PaletteItem {
        title: "Preset: Apply AFK / Low Power (30 FPS)",
        subtitle: "Minimum GPU/CPU power draw while idling",
        keywords: "preset afk low power 30 fps",
        action: PaletteAction::ApplyPreset(BuiltInPreset::AfkLowPower),
    },
    PaletteItem {
        title: "Toggle: Streamer / Privacy Mode (Hide Public Server IP)",
        subtitle: "Mask public IPv4 across Dashboard, History, Toasts, and HUD overlay",
        keywords: "privacy streamer hide ip mask",
        action: PaletteAction::TogglePrivacyMode,
    },
    PaletteItem {
        title: "FastFlags: Edit Roblox Player Flags",
        subtitle: "Switch live editor to RobloxPlayerBeta.exe flags",
        keywords: "player fastflags edit",
        action: PaletteAction::SwitchFastFlagsTarget(false),
    },
    PaletteItem {
        title: "FastFlags: Edit Roblox Studio Flags",
        subtitle: "Switch live editor to isolated RobloxStudioBeta.exe flags",
        keywords: "studio fastflags edit",
        action: PaletteAction::SwitchFastFlagsTarget(true),
    },
    PaletteItem {
        title: "Tool: Copy Sanitized Diagnostic Report",
        subtitle: "Copy hardware, build versions, FPS, and Crash Doctor summary (IP-safe)",
        keywords: "diagnostic report copy support debug crash",
        action: PaletteAction::CopyDiagReport,
    },
    PaletteItem {
        title: "System: Start / Focus System Tray Companion",
        subtitle: "Keep lightweight tray icon in notification area",
        keywords: "tray notification background toggle companion",
        action: PaletteAction::ToggleTray,
    },
    PaletteItem {
        title: "HUD: Show Active Server HUD Overlay (Ctrl+Shift+H)",
        subtitle: "Re-display the active Roblox game server location, IP, and ping HUD",
        keywords: "hud overlay server ping show reshow active",
        action: PaletteAction::ShowActiveServerHud,
    },
    PaletteItem {
        title: "Help: View Keyboard Shortcuts (F1)",
        subtitle: "Show all OxideStrap global & editor hotkeys",
        keywords: "help shortcuts hotkeys keys f1",
        action: PaletteAction::OpenShortcutsHelp,
    },
    PaletteItem {
        title: "Help: What's New (Plain-English Release Notes)",
        subtitle: "Quick plain-English summary of recent OxideStrap updates",
        keywords: "whats new release notes changelog update summary",
        action: PaletteAction::OpenReleaseNotes,
    },
    PaletteItem {
        title: "Updater: Check for OxideStrap Updates",
        subtitle: "Query GitHub Releases for newer OxideStrap builds",
        keywords: "update github release check",
        action: PaletteAction::CheckLauncherUpdates,
    },
];

#[allow(dead_code)]
pub fn filter_palette_indices(query: &str) -> Vec<usize> {
    filter_palette_indices_localized(query, AppLanguage::English)
}

pub fn filter_palette_indices_localized(query: &str, lang: AppLanguage) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..PALETTE_ITEMS.len()).collect();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    PALETTE_ITEMS
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            let en_hay = format!(
                "{} {} {}",
                item.title.to_lowercase(),
                item.subtitle.to_lowercase(),
                item.keywords.to_lowercase()
            );
            let tr_title = tr_str(lang, item.title).to_lowercase();
            let tr_sub = tr_str(lang, item.subtitle).to_lowercase();
            terms.iter().all(|t| {
                if en_hay.contains(t) || tr_title.contains(t) || tr_sub.contains(t) {
                    return true;
                }
                if lang == AppLanguage::Arabic {
                    let shaped_t = shape_arabic_for_egui(t).to_lowercase();
                    return tr_title.contains(&shaped_t) || tr_sub.contains(&shaped_t);
                }
                false
            })
        })
        .map(|(i, _)| i)
        .collect()
}

pub fn format_diagnostic_report_markdown(
    config: &crate::config::AppConfig,
    installed_player: Option<&str>,
    installed_studio: Option<&str>,
    monitors: &[crate::launcher::display::MonitorInfo],
    diag_healthy: bool,
    diag_issue_count: usize,
) -> String {
    let cpu = CpuFeatures::detect();
    let fps_str = if config.target_fps >= UNLIMITED_FPS {
        format!("Uncapped ({})", config.target_fps)
    } else {
        format!("{} FPS", config.target_fps)
    };
    let mon_summary = if monitors.is_empty() {
        "Unknown".to_string()
    } else {
        monitors
            .iter()
            .map(|m| {
                format!(
                    "{} ({} Hz{})",
                    m.label,
                    m.refresh_rate,
                    if m.is_primary { ", Primary" } else { "" }
                )
            })
            .collect::<Vec<_>>()
            .join(" | ")
    };

    format!(
        "### OxideStrap Diagnostic Report\n\
        - **OxideStrap Version:** {} ({})\n\
        - **Architecture:** {} ({}-bit)\n\
        - **CPU Features:** {}\n\
        - **Monitors:** {}\n\
        - **Roblox Player Build:** {}\n\
        - **Roblox Studio Build:** {}\n\
        - **Deployment Channel:** {}\n\
        - **Active Profile:** {}\n\
        - **Target FPS / Renderer:** {} / {:?}\n\
        - **Custom FastFlags:** Player={} | Studio={}\n\
        - **Privacy Mode (Mask IP):** {}\n\
        - **Crash Doctor:** {}",
        env!("CARGO_PKG_VERSION"),
        crate::launcher::updater::OxideStrapUpdater::CURRENT_VERSION,
        std::env::consts::ARCH,
        std::mem::size_of::<usize>() * 8,
        cpu.summary(),
        mon_summary,
        installed_player.unwrap_or("Not Installed"),
        installed_studio.unwrap_or("Not Installed"),
        config.roblox_channel,
        config.active_profile_name.as_deref().unwrap_or("Default"),
        fps_str,
        config.rendering_api,
        config.custom_flags.len(),
        config.studio_custom_flags.len(),
        if config.hide_server_ip { "Enabled (IP Masked)" } else { "Off" },
        if diag_healthy {
            "Healthy (0 issues)".to_string()
        } else {
            format!("{} issue(s) detected", diag_issue_count)
        }
    )
}

impl MainWindow {
    pub(in crate::ui) fn build_sanitized_diagnostic_report(&self) -> String {
        let diag = CrashDoctor::diagnose_with_cached_log_crash(
            &self.config,
            Some(&self.flags_editor_text),
            self.qol.cached_log_crash.0.clone(),
        );
        format_diagnostic_report_markdown(
            &self.config,
            self.installed_version.as_deref(),
            self.installed_studio_version.as_deref(),
            &self.cached_monitors,
            diag.is_healthy,
            diag.issues.len(),
        )
    }

    pub(in crate::ui) fn revert_unsaved_changes(&mut self, ctx: &egui::Context) {
        self.config = self.last_saved_config.clone();
        let reverted_text = self.flags_editor_last_clean_text.clone();
        self.record_active_flags_mutation(reverted_text);
        self.flags_syntax_error = None;
        crate::launcher::process::set_multi_instance_enabled(self.config.multi_instance_enabled);
        crate::ui::style::StyleManager::apply_preview_font(ctx, &self.config);
        crate::ui::style::StyleManager::apply_theme_for_config(ctx, &self.config);
        crate::ui::style::StyleManager::apply_ui_scale_and_density(
            ctx,
            self.config.ui_scale,
            self.config.compact_density,
        );
        self.active_ui_theme = self.config.ui_theme;
        self.qol.active_theme_visual_sig = self.compute_active_theme_signature();
        self.active_ui_scale = crate::config::sanitize_ui_scale(self.config.ui_scale);
        self.active_compact_density = self.config.compact_density;
        self.active_preview_theme = Some(self.config.font_theme.clone());
        self.active_preview_custom_path = self.config.custom_font_path.clone();
        let ui_lang = effective_language(&self.config);
        self.status_msg = Some((
            tr_str(ui_lang, "Reverted all unsaved settings and FastFlags changes.").to_string(),
            false,
            Instant::now(),
        ));
    }

    pub(in crate::ui) fn invalidate_version_and_pack_caches(&mut self) {
        self.qol.cached_studio_info.1 = None;
        self.qol.cached_player_versions.1 = None;
        self.mod_packs_cache.2 = None;
    }

    pub(in crate::ui) fn cached_local_studio_info(
        &mut self,
    ) -> Option<crate::launcher::updater::RobloxStudioInfo> {
        if self
            .qol
            .cached_studio_info
            .1
            .map_or(true, |t| t.elapsed() >= std::time::Duration::from_secs(3))
        {
            let info = RobloxUpdater::find_local_studio();
            if let Some(ref s) = info {
                self.installed_studio_version = Some(s.version_name.clone());
            }
            self.qol.cached_studio_info = (info, Some(Instant::now()));
        }
        self.qol.cached_studio_info.0.clone()
    }

    pub(in crate::ui) fn cached_installed_player_versions(
        &mut self,
    ) -> Vec<crate::launcher::updater::InstalledPlayerVersion> {
        if self
            .qol
            .cached_player_versions
            .1
            .map_or(true, |t| t.elapsed() >= std::time::Duration::from_secs(3))
        {
            let list = RobloxUpdater::list_installed_player_versions();
            self.qol.cached_player_versions = (list, Some(Instant::now()));
        }
        self.qol.cached_player_versions.0.clone()
    }

    pub(in crate::ui) fn cached_crash_doctor_report(&mut self) -> DiagnosticReport {
        if !crate::launcher::gpu_driver::is_test_harness_active()
            && self
                .qol
                .cached_log_crash
                .1
                .map_or(true, |t| t.elapsed() >= std::time::Duration::from_secs(12))
        {
            let fp = CrashDoctor::recent_logs_fingerprint(None);
            if self.qol.cached_log_crash_fp != Some(fp) {
                self.qol.cached_log_crash = (
                    CrashDoctor::inspect_recent_logs_for_crashes(None),
                    Some(Instant::now()),
                );
                self.qol.cached_log_crash_fp = Some(fp);
            } else {
                self.qol.cached_log_crash.1 = Some(Instant::now());
            }
        }
        self.ensure_flags_metadata_cache();
        if self.qol.cached_diag_hash != self.flags_cached_hash {
            self.qol.cached_diag_report = CrashDoctor::diagnose_with_cached_log_crash(
                &self.config,
                Some(&self.flags_editor_text),
                self.qol.cached_log_crash.0.clone(),
            );
            self.qol.cached_diag_hash = self.flags_cached_hash;
        }
        self.qol.cached_diag_report.clone()
    }

    pub(in crate::ui) fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        let mut toggle_palette = false;
        let mut save_now = false;
        let mut switch_tab: Option<ActiveTab> = None;
        let mut focus_search = false;
        let mut toggle_help = false;
        let mut refresh_now = false;
        let mut dismiss_escape = false;
        let mut launch_roblox_now = false;
        let mut show_server_hud = false;

        // Evaluate focus BEFORE acquiring ctx.input(...) lock to avoid re-entrant egui::Context RwLock deadlock.
        let flags_editor_focused = self.flags_editor_has_focus(ctx);

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) {
                dismiss_escape = true;
            }
            if i.key_pressed(egui::Key::F1) {
                toggle_help = true;
            }
            if i.key_pressed(egui::Key::F5) {
                refresh_now = true;
            }
            if i.modifiers.ctrl && !i.modifiers.alt {
                if i.modifiers.shift {
                    if i.key_pressed(egui::Key::L) {
                        launch_roblox_now = true;
                    }
                    if i.key_pressed(egui::Key::H) {
                        show_server_hud = true;
                    }
                } else {
                    if i.key_pressed(egui::Key::K) {
                        toggle_palette = true;
                    }
                    if i.key_pressed(egui::Key::S) {
                        save_now = true;
                    }
                    if i.key_pressed(egui::Key::F) && !flags_editor_focused {
                        focus_search = true;
                    }
                    if i.key_pressed(egui::Key::Num1) {
                        switch_tab = Some(ActiveTab::Dashboard);
                    } else if i.key_pressed(egui::Key::Num2) {
                        switch_tab = Some(ActiveTab::FastFlags);
                    } else if i.key_pressed(egui::Key::Num3) {
                        switch_tab = Some(ActiveTab::DeveloperConsole);
                    } else if i.key_pressed(egui::Key::Num4) {
                        switch_tab = Some(ActiveTab::Mods);
                    } else if i.key_pressed(egui::Key::Num5) {
                        switch_tab = Some(ActiveTab::Themes);
                    } else if i.key_pressed(egui::Key::Num6) {
                        switch_tab = Some(ActiveTab::Integrations);
                    } else if i.key_pressed(egui::Key::Num7) {
                        switch_tab = Some(ActiveTab::Installation);
                    } else if i.key_pressed(egui::Key::Num8) {
                        switch_tab = Some(ActiveTab::AboutDonate);
                    }
                }
            }
        });

        if dismiss_escape {
            if self.qol.command_palette_open {
                self.qol.command_palette_open = false;
            } else if self.qol.shortcuts_modal_open {
                self.qol.shortcuts_modal_open = false;
            } else if self.pending_shortcut_prompt.is_some() {
                self.pending_shortcut_prompt = None;
            } else if self.show_os_warning_modal {
                self.show_os_warning_modal = false;
            } else if self.crash_doctor_guard_issues.is_some() {
                self.crash_doctor_guard_issues = None;
            } else if self.pending_import_diff.is_some() {
                self.pending_import_diff = None;
            } else if self.update_prompt.is_some() {
                self.update_prompt = None;
            }
        }

        if toggle_palette {
            self.qol.command_palette_open = !self.qol.command_palette_open;
            if self.qol.command_palette_open {
                self.qol.command_palette_query.clear();
                self.qol.command_palette_sel = 0;
                self.qol.command_palette_just_opened = true;
            }
        }
        if toggle_help {
            self.qol.shortcuts_modal_open = !self.qol.shortcuts_modal_open;
        }
        if let Some(tab) = switch_tab {
            self.current_tab = tab;
        }
        if save_now {
            self.save_settings();
        }
        if focus_search {
            let has_visible_tab_search = match self.current_tab {
                ActiveTab::Dashboard => !self.state.server_history.is_empty(),
                ActiveTab::FastFlags => self.qol.perf_sub_tab != PerformanceSubTab::OsGpuLatency,
                ActiveTab::DeveloperConsole => !self.qol.dev_console_show_crash_reports,
                _ => false,
            };
            if has_visible_tab_search {
                self.qol.focus_tab_search_requested = true;
            } else {
                self.qol.focus_tab_search_requested = false;
                self.qol.command_palette_open = true;
                self.qol.command_palette_query.clear();
                self.qol.command_palette_sel = 0;
                self.qol.command_palette_just_opened = true;
            }
        }
        if launch_roblox_now {
            let blocking_modal = self.crash_doctor_guard_issues.is_some()
                || self.show_os_warning_modal
                || self.pending_shortcut_prompt.is_some()
                || self.pending_import_diff.is_some()
                || self.update_prompt.is_some();
            if !blocking_modal {
                self.qol.command_palette_open = false;
                self.qol.shortcuts_modal_open = false;
                self.launch_roblox();
            }
        }
        if show_server_hud {
            self.show_active_server_hud();
        }
        if refresh_now {
            let ui_lang = effective_language(&self.config);
            self.invalidate_version_and_pack_caches();
            self.spawn_server_history_probe();
            self.status_msg = Some((
                tr_str(
                    ui_lang,
                    "Refreshed live server ping, version cache, and mod packs.",
                )
                .to_string(),
                false,
                Instant::now(),
            ));
        }
    }

    fn flags_editor_has_focus(&self, ctx: &egui::Context) -> bool {
        let editor_id = self
            .flags_editor_id
            .unwrap_or_else(|| egui::Id::new("flags_main_code_editor"));
        ctx.memory(|m| m.has_focus(editor_id))
    }

    fn execute_palette_action(&mut self, ctx: &egui::Context, action: PaletteAction) {
        match action {
            PaletteAction::SwitchTab(tab) => {
                self.current_tab = tab;
            }
            PaletteAction::OpenPerfSubTab(sub) => {
                self.current_tab = ActiveTab::FastFlags;
                self.qol.perf_sub_tab = sub;
            }
            PaletteAction::OpenCrashReports => {
                self.current_tab = ActiveTab::DeveloperConsole;
                self.qol.dev_console_show_crash_reports = true;
                self.refresh_crash_reports_cache(true);
            }
            PaletteAction::OpenModsSubTab(sub) => {
                self.current_tab = ActiveTab::Mods;
                self.qol.mods_sub_tab = sub;
            }
            PaletteAction::OpenSocialSubTab(sub) => {
                self.current_tab = ActiveTab::Integrations;
                self.qol.social_sub_tab = sub;
            }
            PaletteAction::OpenSetupSubTab(sub) => {
                self.current_tab = ActiveTab::Installation;
                self.qol.setup_sub_tab = sub;
            }
            PaletteAction::OpenSettingsSubTab(sub) => {
                self.current_tab = ActiveTab::AboutDonate;
                self.qol.settings_sub_tab = sub;
            }
            PaletteAction::SetUiTheme(theme) => {
                self.apply_ui_theme_selection(ctx, theme);
            }
            PaletteAction::SaveSettings => {
                self.save_settings();
            }
            PaletteAction::RevertUnsaved => {
                self.revert_unsaved_changes(ctx);
            }
            PaletteAction::LaunchPlayer => {
                self.launch_roblox();
            }
            PaletteAction::LaunchSafeMode => {
                self.launch_roblox_safe_mode();
            }
            PaletteAction::LaunchStudio => {
                self.launch_roblox_studio(None);
            }
            PaletteAction::LaunchRuStudio => {
                self.launch_roblox_studio_with_mode(None, &["--rustudio"]);
            }
            PaletteAction::LaunchOfficialStudio => {
                self.launch_roblox_studio_with_mode(None, &["--official-studio"]);
            }
            PaletteAction::ToggleRuStudio => {
                self.config.use_rustudio_for_studio = !self.config.use_rustudio_for_studio;
                self.refresh_rustudio_detection();
                self.save_config_if_autosave();
                let ui_lang = effective_language(&self.config);
                let msg = if self.config.use_rustudio_for_studio {
                    if self.cached_rustudio_exe.is_some() {
                        "RuStudio enabled for Roblox Studio & website Edit links!"
                    } else {
                        "RuStudio enabled (browse for rustudio.exe in Setup & Maintenance)."
                    }
                } else {
                    "Switched back to official Roblox Studio."
                };
                self.status_msg = Some((
                    tr_str(ui_lang, msg).to_string(),
                    false,
                    Instant::now(),
                ));
            }
            PaletteAction::CleanCache => {
                let ui_lang = effective_language(&self.config);
                let res = RobloxCleaner::clean_with_config(None, &self.config);
                self.qol.cached_cleaner_report =
                    Some(RobloxCleaner::analyze_cache_with_config(None, &self.config));
                self.status_msg = Some((
                    tr_owned(
                        ui_lang,
                        &format!(
                            "Cleaned {} across {} temporary cache and log files.",
                            RobloxCleaner::format_bytes(res.bytes_freed),
                            res.files_deleted
                        ),
                    ),
                    false,
                    Instant::now(),
                ));
            }
            PaletteAction::KillRoblox => {
                let ui_lang = effective_language(&self.config);
                let killed = crate::launcher::process::kill_roblox_processes();
                self.cached_roblox_running = false;
                self.cached_active_sessions.clear();
                self.status_msg = Some((
                    tr_owned(
                        ui_lang,
                        &format!("Terminated {} Roblox process(es).", killed),
                    ),
                    false,
                    Instant::now(),
                ));
            }
            PaletteAction::ApplyPreset(preset) => {
                let ui_lang = effective_language(&self.config);
                let msg = preset.apply_to_config(&mut self.config);
                self.refresh_after_config_replace();
                self.status_msg = Some((tr_str(ui_lang, msg).to_string(), false, Instant::now()));
            }
            PaletteAction::TogglePrivacyMode => {
                let ui_lang = effective_language(&self.config);
                self.config.hide_server_ip = !self.config.hide_server_ip;
                self.save_config_if_autosave();
                let label = if self.config.hide_server_ip {
                    tr_str(
                        ui_lang,
                        "Enabled Streamer / Privacy Mode (Public Server IPs masked).",
                    )
                } else {
                    tr_str(ui_lang, "Disabled Streamer / Privacy Mode.")
                };
                self.status_msg = Some((label.to_string(), false, Instant::now()));
            }
            PaletteAction::SwitchFastFlagsTarget(to_studio) => {
                self.current_tab = ActiveTab::FastFlags;
                self.qol.perf_sub_tab = PerformanceSubTab::FastFlagsEditor;
                self.switch_fastflags_profile_target(to_studio);
            }
            PaletteAction::CopyDiagReport => {
                let ui_lang = effective_language(&self.config);
                let report = self.build_sanitized_diagnostic_report();
                ctx.output_mut(|o| o.copied_text = report);
                self.status_msg = Some((
                    tr_str(
                        ui_lang,
                        "Copied sanitized OxideStrap diagnostic report to clipboard!",
                    )
                    .to_string(),
                    false,
                    Instant::now(),
                ));
            }
            PaletteAction::OpenShortcutsHelp => {
                self.qol.shortcuts_modal_open = true;
            }
            PaletteAction::OpenReleaseNotes => {
                self.open_current_release_notes_modal();
            }
            PaletteAction::CheckLauncherUpdates => {
                self.current_tab = ActiveTab::AboutDonate;
                self.qol.settings_sub_tab = SettingsSubTab::UpdatesAbout;
                self.launcher_check_manual = true;
                self.start_launcher_update_check();
            }
            PaletteAction::ToggleTray => {
                let ui_lang = effective_language(&self.config);
                let _ = crate::tray::TrayCompanion::spawn_background_tray();
                self.status_msg = Some((
                    tr_str(
                        ui_lang,
                        "System Tray Companion is active in notification area.",
                    )
                    .to_string(),
                    false,
                    Instant::now(),
                ));
            }
            PaletteAction::ShowActiveServerHud => {
                self.show_active_server_hud();
            }
        }
    }

    pub(in crate::ui) fn render_command_palette_and_shortcuts_modals(&mut self, ctx: &egui::Context) {
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);

        if self.qol.command_palette_open {
            let static_matches =
                filter_palette_indices_localized(&self.qol.command_palette_query, ui_lang);
            let q_lower = self.qol.command_palette_query.trim().to_lowercase();
            let q_terms: Vec<&str> = q_lower.split_whitespace().collect();
            let custom_matches: Vec<(String, String, String)> = self
                .config
                .custom_themes
                .iter()
                .filter(|ct| {
                    if q_terms.is_empty() {
                        return true;
                    }
                    let eff_en = ct.effect_style.label().to_lowercase();
                    let eff_tr = tr_str(ui_lang, ct.effect_style.label()).to_lowercase();
                    let hay = format!(
                        "custom theme gif {} {} {} {}",
                        ct.name.to_lowercase(),
                        ct.id.to_lowercase(),
                        eff_en,
                        eff_tr
                    );
                    q_terms.iter().all(|t| hay.contains(t))
                })
                .map(|ct| {
                    let media_tag = if ct.background_media.is_some() {
                        tr_str(ui_lang, "with media/GIF")
                    } else {
                        tr_str(ui_lang, "procedural")
                    };
                    (
                        ct.id.clone(),
                        tr_owned(ui_lang, &format!("Custom Theme: {}", ct.name)),
                        tr_owned(
                            ui_lang,
                            &format!(
                                "Deterministic custom theme ({}, effect: {}, seed: {})",
                                media_tag,
                                tr_str(ui_lang, ct.effect_style.label()),
                                ct.seed
                            ),
                        ),
                    )
                })
                .collect();

            let total_matches = static_matches.len() + custom_matches.len();
            if total_matches > 0 && self.qol.command_palette_sel >= total_matches {
                self.qol.command_palette_sel = 0;
            }

            let mut commit_action: Option<PaletteAction> = None;
            let mut commit_custom_theme: Option<String> = None;
            ctx.input(|i| {
                if total_matches > 0 {
                    if i.key_pressed(egui::Key::ArrowDown) {
                        self.qol.command_palette_sel =
                            (self.qol.command_palette_sel + 1) % total_matches;
                    }
                    if i.key_pressed(egui::Key::ArrowUp) {
                        self.qol.command_palette_sel =
                            (self.qol.command_palette_sel + total_matches - 1) % total_matches;
                    }
                    if i.key_pressed(egui::Key::Enter) {
                        if let Some(&idx) = static_matches.get(self.qol.command_palette_sel) {
                            commit_action = Some(PALETTE_ITEMS[idx].action);
                        } else if let Some(rel) =
                            self.qol.command_palette_sel.checked_sub(static_matches.len())
                        {
                            if let Some((id, _, _)) = custom_matches.get(rel) {
                                commit_custom_theme = Some(id.clone());
                            }
                        }
                    }
                }
            });

            let mut open = self.qol.command_palette_open;
            let scr = ctx.screen_rect();
            let top_y = (scr.height() * 0.08).clamp(12.0, 56.0);
            // Account for egui::Window card_frame margins (20px) + title bar (~28px) so outer rect stays strictly inside scr
            let pal_w = (scr.width() - 48.0).clamp(240.0, 540.0);
            let pal_h = (scr.height() - top_y - 76.0).clamp(160.0, 348.0);
            egui::Window::new(tr_str(
                ui_lang,
                "Quick Command & Settings Palette (Ctrl+K)",
            ))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .frame(StyleManager::card_frame(&palette))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, top_y))
            .fixed_size(egui::vec2(pal_w, pal_h))
            .show(ctx, |ui| {
                StyleManager::inset_frame(&palette)
                    .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) = ui.allocate_exact_size(
                                egui::vec2(15.0, 15.0),
                                egui::Sense::hover(),
                            );
                            if ui.is_rect_visible(icon_rect) {
                                paint_ui_icon(
                                    ui.painter(),
                                    icon_rect,
                                    UiIcon::Search,
                                    palette.accent_primary,
                                );
                            }
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.qol.command_palette_query)
                                    .hint_text(tr_str(
                                        ui_lang,
                                        "Type a tab, setting, theme, preset, or action...",
                                    ))
                                    .frame(false)
                                    .desired_width(f32::INFINITY),
                            );
                            if self.qol.command_palette_just_opened {
                                resp.request_focus();
                                self.qol.command_palette_just_opened = false;
                            }
                            if resp.changed() {
                                self.qol.command_palette_sel = 0;
                            }
                        });
                    });
                ui.add_space(6.0);

                egui::ScrollArea::vertical()
                    .max_height((pal_h - 52.0).max(90.0))
                    .auto_shrink([false, false])
                    .drag_to_scroll(false)
                    .show(ui, |ui| {
                        if total_matches == 0 {
                            ui.weak(tr_str(
                                ui_lang,
                                "No matching OxideStrap actions or settings found.",
                            ));
                        } else {
                            for (row_i, &item_idx) in static_matches.iter().enumerate() {
                                let item = &PALETTE_ITEMS[item_idx];
                                let selected = row_i == self.qol.command_palette_sel;
                                let fill = if selected {
                                    palette.selection_fill
                                } else {
                                    palette.card_bg
                                };
                                let stroke_c = if selected {
                                    palette.accent_primary
                                } else {
                                    palette.card_border
                                };
                                let frame_resp = StyleManager::inset_frame(&palette)
                                    .fill(fill)
                                    .stroke(egui::Stroke::new(1.0_f32, stroke_c))
                                    .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            egui::RichText::new(tr_str(ui_lang, item.title))
                                                .strong()
                                                .size(12.0)
                                                .color(palette.title_color),
                                        );
                                        ui.label(
                                            egui::RichText::new(tr_str(ui_lang, item.subtitle))
                                                .size(10.5)
                                                .color(palette.text_muted),
                                        );
                                    });
                                if frame_resp.response.interact(egui::Sense::click()).clicked() {
                                    commit_action = Some(item.action);
                                }
                            }
                            for (c_i, (cid, ctitle, csub)) in custom_matches.iter().enumerate() {
                                let row_i = static_matches.len() + c_i;
                                let selected = row_i == self.qol.command_palette_sel;
                                let fill = if selected {
                                    palette.selection_fill
                                } else {
                                    palette.card_bg
                                };
                                let stroke_c = if selected {
                                    palette.accent_primary
                                } else {
                                    palette.card_border
                                };
                                let frame_resp = StyleManager::inset_frame(&palette)
                                    .fill(fill)
                                    .stroke(egui::Stroke::new(1.0_f32, stroke_c))
                                    .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            egui::RichText::new(ctitle)
                                                .strong()
                                                .size(12.0)
                                                .color(palette.accent_primary),
                                        );
                                        ui.label(
                                            egui::RichText::new(csub)
                                                .size(10.5)
                                                .color(palette.text_muted),
                                        );
                                    });
                                if frame_resp.response.interact(egui::Sense::click()).clicked() {
                                    commit_custom_theme = Some(cid.clone());
                                }
                                ui.add_space(3.0);
                            }
                        }
                    });
            });
            self.qol.command_palette_open = open;

            if let Some(act) = commit_action {
                self.qol.command_palette_open = false;
                self.execute_palette_action(ctx, act);
            } else if let Some(cid) = commit_custom_theme {
                self.qol.command_palette_open = false;
                self.apply_custom_theme_selection(ctx, &cid);
            }
        }

        if self.qol.shortcuts_modal_open {
            let mut open = self.qol.shortcuts_modal_open;
            let scr = ctx.screen_rect();
            let modal_w = (scr.width() - 52.0).clamp(240.0, 480.0);
            let scroll_h = (scr.height() - 136.0).clamp(120.0, 360.0);
            let shortcuts = [
                ("Ctrl + K", "Open Quick Command & Settings Palette (20 UI Themes + Custom)"),
                ("Ctrl + S", "Save Settings & Sync FastFlags Now"),
                ("Ctrl + 1 .. 8", "Switch directly between tabs 1..8"),
                ("Ctrl + F", "Focus search box on active tab"),
                ("Ctrl + Shift + L", "Launch Roblox Player from anywhere in OxideStrap"),
                ("Ctrl + Shift + H", "Re-show Active Server HUD overlay on demand"),
                ("F5", "Refresh Live Ping, Version Cache & Mod Packs"),
                ("F1", "Toggle this Keyboard Shortcuts Help window"),
                ("Esc", "Close active popup / dismiss modal / exit multi-cursor"),
                ("Ctrl + Space", "Trigger Roblox FastFlags Autocomplete inside editor"),
                ("Shift + Alt + Up/Down", "Add multiple synchronized cursors in JSON editor"),
            ];
            egui::Window::new(tr_str(ui_lang, "Keyboard Shortcuts & Tips (F1)"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .max_width(modal_w)
                .frame(StyleManager::card_frame(&palette))
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ctx, |ui| {
                    ui.set_max_width(modal_w);
                    egui::ScrollArea::vertical()
                        .id_salt("shortcuts_help_scroll")
                        .max_height(scroll_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let inner_w = (modal_w - 14.0).max(180.0);
                            if modal_w < 340.0 {
                                for (key_combo, desc) in shortcuts {
                                    ui.monospace(
                                        egui::RichText::new(key_combo)
                                            .strong()
                                            .color(palette.accent_primary),
                                    );
                                    ui.add(egui::Label::new(tr_str(ui_lang, desc)).wrap());
                                    ui.add_space(4.0);
                                }
                            } else {
                                let key_col_w = 142.0_f32;
                                let desc_w = (inner_w - key_col_w - 22.0).max(120.0);
                                egui::Grid::new("shortcuts_help_grid")
                                    .num_columns(2)
                                    .spacing([14.0, 6.0])
                                    .show(ui, |ui| {
                                        for (key_combo, desc) in shortcuts {
                                            ui.allocate_ui(egui::vec2(key_col_w, 0.0), |ui| {
                                                ui.set_max_width(key_col_w);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(key_combo)
                                                            .monospace()
                                                            .strong()
                                                            .color(palette.accent_primary),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                            ui.allocate_ui(egui::vec2(desc_w, 0.0), |ui| {
                                                ui.set_max_width(desc_w);
                                                ui.add(
                                                    egui::Label::new(tr_str(ui_lang, desc)).wrap(),
                                                );
                                            });
                                            ui.end_row();
                                        }
                                    });
                            }
                        });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if icon_button_colored(
                            ui,
                            UiIcon::Close,
                            palette.text_muted,
                            tr_str(ui_lang, "Close (Esc)"),
                            palette.text_primary,
                        )
                        .clicked()
                        {
                            self.qol.shortcuts_modal_open = false;
                        }
                    });
                });
            if !open {
                self.qol.shortcuts_modal_open = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::launcher::display::MonitorInfo;

    #[test]
    fn test_filter_palette_indices_multi_term_and_empty() {
        let all = filter_palette_indices("");
        assert_eq!(all.len(), PALETTE_ITEMS.len());

        let tray = filter_palette_indices("tray toggle");
        assert!(!tray.is_empty());
        assert!(tray
            .iter()
            .all(|&idx| PALETTE_ITEMS[idx].action == PaletteAction::ToggleTray));

        let none = filter_palette_indices("nonexistent_xyz_token_123");
        assert!(none.is_empty());

        let sakura = filter_palette_indices("sakura");
        assert!(
            sakura
                .iter()
                .any(|&idx| PALETTE_ITEMS[idx].action == PaletteAction::SetUiTheme(UiTheme::JapaneseSakura)),
            "Ctrl+K search for 'sakura' must surface Japanese Sakura Tree theme"
        );
        for &theme in UiTheme::all() {
            assert!(
                PALETTE_ITEMS
                    .iter()
                    .any(|it| it.action == PaletteAction::SetUiTheme(theme)),
                "Missing Ctrl+K entry for theme {:?}",
                theme
            );
        }
    }

    #[test]
    fn test_format_diagnostic_report_markdown_sanitized() {
        let mut cfg = AppConfig::default();
        cfg.target_fps = 144;
        cfg.hide_server_ip = true;
        let mons = vec![MonitorInfo {
            index: 1,
            name: "\\\\.\\DISPLAY1".to_string(),
            label: "Primary Display".to_string(),
            refresh_rate: 144,
            is_primary: true,
        }];
        let md = format_diagnostic_report_markdown(
            &cfg,
            Some("version-player-abc"),
            Some("version-studio-xyz"),
            &mons,
            true,
            0,
        );
        assert!(md.contains("OxideStrap Diagnostic Report"));
        assert!(md.contains("version-player-abc"));
        assert!(md.contains("version-studio-xyz"));
        assert!(md.contains("144 FPS"));
        assert!(md.contains("Enabled (IP Masked)"));
        assert!(md.contains("Healthy (0 issues)"));
    }

    #[test]
    fn test_filter_palette_matches_safe_mode() {
        let hits = filter_palette_indices("safe mode");
        assert!(!hits.is_empty());
        assert!(hits
            .iter()
            .any(|&idx| PALETTE_ITEMS[idx].action == PaletteAction::LaunchSafeMode));
    }

    #[test]
    fn test_global_hotkeys_ctrl_f_no_deadlock_ctrl_1_to_8_and_ctrl_shift_l() {
        struct Sandbox {
            _proc: crate::launcher::process::ProcessTestGuard,
            root: std::path::PathBuf,
        }
        impl Drop for Sandbox {
            fn drop(&mut self) {
                crate::config::Paths::set_test_roblox_studio_dir(None);
                crate::config::Paths::set_test_roblox_versions_dir(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.root);
            }
        }
        let _proc = crate::launcher::process::ProcessTestGuard::acquire_with_safety_guard();
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_cmd_palette_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        crate::config::Paths::set_test_oxidestrap_dir(Some(root.clone()));
        crate::config::Paths::set_test_roblox_versions_dir(Some(root.join("Versions")));
        crate::config::Paths::set_test_roblox_studio_dir(Some(root.join("Studio")));
        let _sb = Sandbox { _proc, root };

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win = MainWindow::new_fast_with_config(AppConfig::default(), warm_slot);

        let key_event = |key: egui::Key, shift: bool| {
            let mods = egui::Modifiers {
                ctrl: true,
                shift,
                ..Default::default()
            };
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(780.0, 580.0),
                )),
                modifiers: mods,
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                }],
                ..Default::default()
            }
        };

        // Ctrl+1..8 switches all 8 tabs
        let expected_tabs = [
            (egui::Key::Num2, ActiveTab::FastFlags),
            (egui::Key::Num3, ActiveTab::DeveloperConsole),
            (egui::Key::Num4, ActiveTab::Mods),
            (egui::Key::Num5, ActiveTab::Themes),
            (egui::Key::Num6, ActiveTab::Integrations),
            (egui::Key::Num7, ActiveTab::Installation),
            (egui::Key::Num8, ActiveTab::AboutDonate),
            (egui::Key::Num1, ActiveTab::Dashboard),
        ];
        for (key, tab) in expected_tabs {
            let _ = ctx.run(key_event(key, false), |ctx| {
                win.update_ui(ctx);
            });
            assert_eq!(win.current_tab, tab);
        }

        // Ctrl+Shift+2 must NOT switch tab due to !i.modifiers.shift guard
        win.current_tab = ActiveTab::Dashboard;
        let _ = ctx.run(key_event(egui::Key::Num2, true), |ctx| {
            win.update_ui(ctx);
        });
        assert_eq!(win.current_tab, ActiveTab::Dashboard);

        // Ctrl+F on Dashboard with empty server_history opens Command Palette fallback without deadlock
        win.state.server_history.clear();
        let _ = ctx.run(key_event(egui::Key::F, false), |ctx| {
            win.update_ui(ctx);
        });
        assert!(win.qol.command_palette_open);
        assert!(!win.qol.focus_tab_search_requested);
        win.qol.command_palette_open = false;

        // Ctrl+F on FastFlags (unfocused AND focused editor) completes without RwLock deadlock
        win.current_tab = ActiveTab::FastFlags;
        let _ = ctx.run(key_event(egui::Key::F, false), |ctx| {
            win.update_ui(ctx);
        });
        if let Some(id) = win.flags_editor_id {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let _ = ctx.run(key_event(egui::Key::F, false), |ctx| {
            win.update_ui(ctx);
        });

        // Ctrl+Shift+L triggers launch_roblox() from any tab (e.g., Themes)
        win.current_tab = ActiveTab::Themes;
        win.editing_studio_flags = false;
        win.flags_editor_text = r#"{
            "FFlagDebugGraphicsPreferVulkan": "True",
            "FFlagDebugGraphicsPreferD3D11": "True"
        }"#
        .to_string();
        let _ = ctx.run(key_event(egui::Key::L, true), |ctx| {
            win.update_ui(ctx);
        });
        assert!(
            win.crash_doctor_guard_issues.is_some(),
            "Ctrl+Shift+L must invoke launch_roblox() from any tab"
        );

        // Command palette matches ShowActiveServerHud and Ctrl+Shift+H invokes it without deadlock
        let hud_matches = filter_palette_indices("hud");
        assert!(
            hud_matches
                .iter()
                .any(|&idx| PALETTE_ITEMS[idx].action == PaletteAction::ShowActiveServerHud),
            "Palette query 'hud' must match ShowActiveServerHud"
        );
        let _ = ctx.run(key_event(egui::Key::H, true), |ctx| {
            win.update_ui(ctx);
        });
        assert!(
            win.status_msg
                .as_ref()
                .map_or(false, |(m, _, _)| m.contains("HUD")),
            "Ctrl+Shift+H must execute show_active_server_hud"
        );
    }

    #[test]
    fn test_command_palette_and_shortcuts_modals_stay_within_viewport_bounds() {
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut win = MainWindow::new_fast_with_config(AppConfig::default(), warm_slot);

        for (vw, vh) in [(512.0_f32, 352.0_f32), (640.0, 440.0), (1920.0, 1080.0)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(vw, vh));

            // 1. Quick Command & Settings Palette
            let ctx = egui::Context::default();
            crate::ui::style::StyleManager::setup_fonts(&ctx);
            win.qol.command_palette_open = true;
            win.qol.shortcuts_modal_open = false;
            for _pass in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx.run(raw, |ctx| {
                    win.render_command_palette_and_shortcuts_modals(ctx);
                });
            }
            let pal_rect = ctx
                .memory(|m| m.area_rect(egui::Id::new("Quick Command & Settings Palette (Ctrl+K)")))
                .expect("Command palette window must have a recorded area rect");
            assert!(
                pal_rect.left() >= screen.left() - 1.0
                    && pal_rect.right() <= screen.right() + 1.0
                    && pal_rect.top() >= screen.top() - 1.0
                    && pal_rect.bottom() <= screen.bottom() + 1.0,
                "Command palette {:?} escaped viewport {:?} ({}x{})",
                pal_rect,
                screen,
                vw,
                vh
            );

            // 2. Keyboard Shortcuts & Tips Modal
            let ctx2 = egui::Context::default();
            crate::ui::style::StyleManager::setup_fonts(&ctx2);
            win.qol.command_palette_open = false;
            win.qol.shortcuts_modal_open = true;
            for _pass in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let _ = ctx2.run(raw, |ctx| {
                    win.render_command_palette_and_shortcuts_modals(ctx);
                });
            }
            let sc_rect = ctx2
                .memory(|m| m.area_rect(egui::Id::new("Keyboard Shortcuts & Tips (F1)")))
                .expect("Shortcuts modal window must have a recorded area rect");
            assert!(
                sc_rect.left() >= screen.left() - 1.0
                    && sc_rect.right() <= screen.right() + 1.0
                    && sc_rect.top() >= screen.top() - 1.0
                    && sc_rect.bottom() <= screen.bottom() + 1.0,
                "Shortcuts modal {:?} escaped viewport {:?} ({}x{})",
                sc_rect,
                screen,
                vw,
                vh
            );
        }
    }
}
