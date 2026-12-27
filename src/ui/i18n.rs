use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Supported OxideStrap display languages, listed in strictly fair alphabetical order by English
/// name (`Arabic` through `Vietnamese`, with `Hmong` placed fairly at `H`, never prioritized first).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum AppLanguage {
    Arabic,
    ChineseSimplified,
    ChineseTraditional,
    Dutch,
    English,
    Filipino,
    French,
    German,
    Hindi,
    Hmong,
    Indonesian,
    Italian,
    Japanese,
    Korean,
    Polish,
    Portuguese,
    Russian,
    Spanish,
    Thai,
    Turkish,
    Ukrainian,
    Vietnamese,
}

impl Default for AppLanguage {
    fn default() -> Self {
        AppLanguage::English
    }
}

impl AppLanguage {
    /// All 22 supported languages sorted fairly A-Z by English name.
    pub const ALL: [AppLanguage; 22] = [
        AppLanguage::Arabic,
        AppLanguage::ChineseSimplified,
        AppLanguage::ChineseTraditional,
        AppLanguage::Dutch,
        AppLanguage::English,
        AppLanguage::Filipino,
        AppLanguage::French,
        AppLanguage::German,
        AppLanguage::Hindi,
        AppLanguage::Hmong,
        AppLanguage::Indonesian,
        AppLanguage::Italian,
        AppLanguage::Japanese,
        AppLanguage::Korean,
        AppLanguage::Polish,
        AppLanguage::Portuguese,
        AppLanguage::Russian,
        AppLanguage::Spanish,
        AppLanguage::Thai,
        AppLanguage::Turkish,
        AppLanguage::Ukrainian,
        AppLanguage::Vietnamese,
    ];

    pub fn all() -> &'static [AppLanguage] {
        &Self::ALL
    }

    pub fn english_name(self) -> &'static str {
        match self {
            Self::Arabic => "Arabic",
            Self::ChineseSimplified => "Chinese (Simplified)",
            Self::ChineseTraditional => "Chinese (Traditional)",
            Self::Dutch => "Dutch",
            Self::English => "English",
            Self::Filipino => "Filipino",
            Self::French => "French",
            Self::German => "German",
            Self::Hindi => "Hindi",
            Self::Hmong => "Hmong",
            Self::Indonesian => "Indonesian",
            Self::Italian => "Italian",
            Self::Japanese => "Japanese",
            Self::Korean => "Korean",
            Self::Polish => "Polish",
            Self::Portuguese => "Portuguese",
            Self::Russian => "Russian",
            Self::Spanish => "Spanish",
            Self::Thai => "Thai",
            Self::Turkish => "Turkish",
            Self::Ukrainian => "Ukrainian",
            Self::Vietnamese => "Vietnamese",
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Self::Arabic => "العربية",
            Self::ChineseSimplified => "简体中文",
            Self::ChineseTraditional => "繁體中文",
            Self::Dutch => "Nederlands",
            Self::English => "English",
            Self::Filipino => "Filipino",
            Self::French => "Français",
            Self::German => "Deutsch",
            Self::Hindi => "हिन्दी",
            Self::Hmong => "Hmoob",
            Self::Indonesian => "Bahasa Indonesia",
            Self::Italian => "Italiano",
            Self::Japanese => "日本語",
            Self::Korean => "한국어",
            Self::Polish => "Polski",
            Self::Portuguese => "Português",
            Self::Russian => "Русский",
            Self::Spanish => "Español",
            Self::Thai => "ไทย",
            Self::Turkish => "Türkçe",
            Self::Ukrainian => "Українська",
            Self::Vietnamese => "Tiếng Việt",
        }
    }

    /// Plain display label for dropdown selectors (e.g., `"Hmong — Hmoob"` or `"English"`).
    pub fn display_label(self) -> String {
        let en = self.english_name();
        let nat = self.native_name();
        if en == nat {
            en.to_string()
        } else {
            format!("{} ({})", en, nat)
        }
    }

    pub fn as_cli_arg(self) -> &'static str {
        match self {
            Self::Arabic => "ar",
            Self::ChineseSimplified => "zh-hans",
            Self::ChineseTraditional => "zh-hant",
            Self::Dutch => "nl",
            Self::English => "en",
            Self::Filipino => "fil",
            Self::French => "fr",
            Self::German => "de",
            Self::Hindi => "hi",
            Self::Hmong => "hmn",
            Self::Indonesian => "id",
            Self::Italian => "it",
            Self::Japanese => "ja",
            Self::Korean => "ko",
            Self::Polish => "pl",
            Self::Portuguese => "pt",
            Self::Russian => "ru",
            Self::Spanish => "es",
            Self::Thai => "th",
            Self::Turkish => "tr",
            Self::Ukrainian => "uk",
            Self::Vietnamese => "vi",
        }
    }

    /// Returns `true` when this language uses non-ASCII glyphs requiring Windows Unicode font fallbacks.
    pub fn needs_unicode_fonts(self) -> bool {
        !matches!(self, Self::English | Self::Dutch | Self::Filipino | Self::Hmong | Self::Indonesian)
    }

    /// Maps any Windows BCP-47 locale tag (e.g. `"en-US"`, `"zh-TW"`, `"mww-US"`, `"ja-JP"`)
    /// into the matching `AppLanguage`, falling back cleanly to `English`.
    pub fn from_windows_locale_tag(tag: &str) -> Self {
        let lower = tag.trim().to_ascii_lowercase().replace('_', "-");
        if lower.is_empty() {
            return Self::English;
        }
        let primary = lower.split('-').next().unwrap_or("");
        match primary {
            "ar" => Self::Arabic,
            "zh" => {
                if lower.contains("hant")
                    || lower.contains("-tw")
                    || lower.contains("-hk")
                    || lower.contains("-mo")
                {
                    Self::ChineseTraditional
                } else {
                    Self::ChineseSimplified
                }
            }
            "nl" => Self::Dutch,
            "en" => Self::English,
            "fil" | "tl" => Self::Filipino,
            "fr" => Self::French,
            "de" => Self::German,
            "hi" => Self::Hindi,
            "hmn" | "mww" | "hnj" => Self::Hmong,
            "id" => Self::Indonesian,
            "it" => Self::Italian,
            "ja" => Self::Japanese,
            "ko" => Self::Korean,
            "pl" => Self::Polish,
            "pt" => Self::Portuguese,
            "ru" => Self::Russian,
            "es" => Self::Spanish,
            "th" => Self::Thai,
            "tr" => Self::Turkish,
            "uk" => Self::Ukrainian,
            "vi" => Self::Vietnamese,
            _ => Self::English,
        }
    }

    /// Maps a Windows Win32 `LANGID` primary language identifier fallback into `AppLanguage`.
    #[cfg(windows)]
    fn from_win32_langid(lang_id: u16) -> Self {
        let primary = lang_id & 0x03FF;
        let sub = (lang_id >> 10) & 0x3F;
        match primary {
            0x01 => Self::Arabic,
            0x04 => match sub {
                0x01 | 0x03 | 0x05 => Self::ChineseTraditional,
                _ => Self::ChineseSimplified,
            },
            0x13 => Self::Dutch,
            0x09 => Self::English,
            0x64 => Self::Filipino,
            0x0C => Self::French,
            0x07 => Self::German,
            0x39 => Self::Hindi,
            0x21 => Self::Indonesian,
            0x10 => Self::Italian,
            0x11 => Self::Japanese,
            0x12 => Self::Korean,
            0x15 => Self::Polish,
            0x16 => Self::Portuguese,
            0x19 => Self::Russian,
            0x0A => Self::Spanish,
            0x1E => Self::Thai,
            0x1F => Self::Turkish,
            0x22 => Self::Ukrainian,
            0x2A => Self::Vietnamese,
            _ => Self::English,
        }
    }
}

/// Detects the current Windows User UI / Display Language (BCP-47 tag + mapped `AppLanguage`)
/// using native Win32 APIs (`GetUserDefaultUILanguage` / `LCIDToLocaleName` / `GetUserDefaultLocaleName`),
/// cached per process for zero runtime overhead.
pub fn detect_windows_language() -> (String, AppLanguage) {
    static DETECTED: OnceLock<(String, AppLanguage)> = OnceLock::new();
    DETECTED
        .get_or_init(|| {
            #[cfg(windows)]
            {
                #[link(name = "kernel32")]
                extern "system" {
                    fn GetUserDefaultUILanguage() -> u16;
                    fn LCIDToLocaleName(
                        locale: u32,
                        lp_name: *mut u16,
                        cch_name: i32,
                        dw_flags: u32,
                    ) -> i32;
                    fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32)
                        -> i32;
                }
                unsafe {
                    // 1. Prefer Windows Display UI Language (matches Windows Settings -> Display language)
                    let ui_lang_id = GetUserDefaultUILanguage();
                    let mut buf = [0u16; 85];
                    let ui_len =
                        LCIDToLocaleName(ui_lang_id as u32, buf.as_mut_ptr(), buf.len() as i32, 0);
                    if ui_len > 1 {
                        let tag = String::from_utf16_lossy(&buf[..(ui_len as usize - 1)]);
                        let trimmed = tag.trim();
                        if !trimmed.is_empty() {
                            return (
                                trimmed.to_string(),
                                AppLanguage::from_windows_locale_tag(trimmed),
                            );
                        }
                    }

                    // 2. Fallback to User Default Locale Name
                    let loc_len = GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32);
                    if loc_len > 1 {
                        let tag = String::from_utf16_lossy(&buf[..(loc_len as usize - 1)]);
                        let trimmed = tag.trim();
                        if !trimmed.is_empty() {
                            return (
                                trimmed.to_string(),
                                AppLanguage::from_windows_locale_tag(trimmed),
                            );
                        }
                    }

                    if ui_lang_id != 0 {
                        let mapped = AppLanguage::from_win32_langid(ui_lang_id);
                        return (mapped.as_cli_arg().to_string(), mapped);
                    }
                }
            }
            ("en-US".to_string(), AppLanguage::English)
        })
        .clone()
}

/// Resolves the active display language from `AppConfig`:
/// - When `auto_sync_windows_language` is `true` (default), automatically syncs with Windows' display language.
/// - When `auto_sync_windows_language` is `false`, uses the user's manually chosen `ui_language`.
pub fn effective_language(cfg: &crate::config::AppConfig) -> AppLanguage {
    if cfg.auto_sync_windows_language {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return AppLanguage::English;
        }
        detect_windows_language().1
    } else {
        cfg.ui_language
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiKey {
    // Primary Navigation Tabs
    TabDashboard,
    #[allow(dead_code)]
    TabPerformance,
    TabFastFlags,
    TabModsAudio,
    TabThemes,
    TabSocialProfiles,
    TabSetupMaintenance,
    TabSettingsAbout,
    TabDevConsole,

    // Dashboard Primary Launch Actions
    LaunchRobloxClient,
    LaunchSafeMode,
    LaunchRobloxStudio,

    // Server HUD Overlay Banner
    HudBadgeServerConnected,
    HudBadgeUpdateAvailable,
    HudBadgeSystemAlert,
    HudBadgeHighPing,
    HudStatusInGame,
    HudStatusUpdate,
    HudStatusActive,
    HudServerIpLabel,
    HudGlobalEdge,
    HudClickToDismiss,
    HudClickHudToDismiss,

    // Map Styles & Screen Corners
    MapStyleWorldGlobe,
    MapStyleGlobeCloseUp,
    MapStyleCountryStates,
    CornerTopRight,
    CornerTopLeft,
    CornerBottomRight,
    CornerBottomLeft,

    // Server HUD & Alerts Panel (Plain Language)
    HudLivePreviewTitle,
    HudLivePreviewSubtitle,
    HudSampleServerLabel,
    HudOffPreviewHint,
    HudSettingsTitle,
    HudEnableAlerts,
    HudEnableAlertsDesc,
    HudShowOnScreen,
    HudShowOnScreenDesc,
    HudAlsoWindowsToast,
    HudAlsoWindowsToastDesc,
    HudSectionMap,
    HudShowGlobeCheck,
    HudMapStyleLabel,
    HudMapZoomLabel,
    HudAutoFit,
    HudShowStateBorders,
    HudShowGridLines,
    HudGlowPulseSpeed,
    HudGlowingDotSize,
    HudSectionFlags,
    HudShowFlagsCheck,
    HudUseOfficialCountryNames,
    HudUseOfficialStateNames,
    HudShowCoordinatesCheck,
    HudHideServerIpCheck,
    HudSectionTiming,
    HudScreenCornerLabel,
    HudStayOnScreenLabel,
    HudHighPingLabel,
    HudOffLabel,
    HudPopOutBtn,
    HudTestWindowsBtn,
    HudShowActiveNowBtn,
    HudResetDefaultsBtn,

    // Language & Windows Auto-Sync Settings
    LangSectionTitle,
    LangSectionDesc,
    LangAutoSyncCheck,
    LangAutoSyncDesc,
    LangDetectedPrefix,
    LangChooseLabel,

    // Splash & Tray Core Labels
    TrayShowActiveServerHud,
    TrayLaunchRoblox,
    TrayLaunchStudio,
    TrayOpenOxideStrap,
    TrayQuit,
    SplashLaunchingRoblox,
    SplashLaunchingStudio,
}

/// Returns the localized UI string for `(lang, key)`.
pub fn tr(lang: AppLanguage, key: UiKey) -> &'static str {
    use AppLanguage::*;
    use UiKey::*;

    match (lang, key) {
        // ==================== ENGLISH ====================
        (English, TabDashboard) => "Dashboard",
        (English, TabPerformance) => "Performance",
        (English, TabFastFlags) => "Performance & FastFlags",
        (English, TabModsAudio) => "Mods & Assets",
        (English, TabThemes) => "Themes",
        (English, TabSocialProfiles) => "Social & Profiles",
        (English, TabSetupMaintenance) => "Setup & Maintenance",
        (English, TabSettingsAbout) => "Settings & About",
        (English, TabDevConsole) => "Console & Crashes",
        (English, LaunchRobloxClient) => "Launch Roblox Client",
        (English, LaunchSafeMode) => "Launch in Safe Mode",
        (English, LaunchRobloxStudio) => "Launch Roblox Studio",
        (English, HudBadgeServerConnected) => "SERVER CONNECTED",
        (English, HudBadgeUpdateAvailable) => "UPDATE AVAILABLE",
        (English, HudBadgeSystemAlert) => "SYSTEM ALERT",
        (English, HudBadgeHighPing) => "HIGH PING",
        (English, HudStatusInGame) => "In Game",
        (English, HudStatusUpdate) => "Update",
        (English, HudStatusActive) => "Active",
        (English, HudServerIpLabel) => "Server IP:",
        (English, HudGlobalEdge) => "Global Edge",
        (English, HudClickToDismiss) => "Click to Dismiss",
        (English, HudClickHudToDismiss) => "Click HUD to Dismiss",
        (English, MapStyleWorldGlobe) => "World Globe",
        (English, MapStyleGlobeCloseUp) => "Globe Close-Up",
        (English, MapStyleCountryStates) => "Country & States",
        (English, CornerTopRight) => "Top-Right",
        (English, CornerTopLeft) => "Top-Left",
        (English, CornerBottomRight) => "Bottom-Right",
        (English, CornerBottomLeft) => "Bottom-Left",
        (English, HudLivePreviewTitle) => "Live Server HUD Preview",
        (English, HudLivePreviewSubtitle) => "Updates automatically as you change settings below",
        (English, HudSampleServerLabel) => "Sample Server:",
        (English, HudOffPreviewHint) => "On-screen Server HUD is currently turned off below; this preview shows how it will look when turned on.",
        (English, HudSettingsTitle) => "Server HUD & Alert Settings",
        (English, HudEnableAlerts) => "Turn On Server Location & Ping Alerts",
        (English, HudEnableAlertsDesc) => "Shows your Roblox game server's country, state/province, city, IP, and ping every time you join a server.",
        (English, HudShowOnScreen) => "Show On-Screen Server HUD (Works Over Fullscreen Roblox)",
        (English, HudShowOnScreenDesc) => "Shows the popup card above without taking focus from Roblox. Hover over it to pause the timer, or click it to close it early.",
        (English, HudAlsoWindowsToast) => "Also Send a Standard Windows Desktop Notification",
        (English, HudAlsoWindowsToastDesc) => "Sends a normal Windows 10/11 desktop notification to your Action Center.",
        (English, HudSectionMap) => "Map & Globe Customization",
        (English, HudShowGlobeCheck) => "Show Globe / Map on the Left Side of the HUD",
        (English, HudMapStyleLabel) => "Map Style:",
        (English, HudMapZoomLabel) => "Map Zoom:",
        (English, HudAutoFit) => "Auto-Fit",
        (English, HudShowStateBorders) => "Show State & Province Borders",
        (English, HudShowGridLines) => "Show Globe Grid Lines",
        (English, HudGlowPulseSpeed) => "Glow Pulse Speed:",
        (English, HudGlowingDotSize) => "Glowing Dot Size:",
        (English, HudSectionFlags) => "Flags, Names & Privacy",
        (English, HudShowFlagsCheck) => "Show Country & State/Province Flags (Original Proportions)",
        (English, HudUseOfficialCountryNames) => "Use Official National Names (e.g., United States of America)",
        (English, HudUseOfficialStateNames) => "Use Official State & Province Names (e.g., State of California)",
        (English, HudShowCoordinatesCheck) => "Show Map Coordinates (Latitude & Longitude)",
        (English, HudHideServerIpCheck) => "Hide My Server IP Address (Streamer Privacy Mode)",
        (English, HudSectionTiming) => "Screen Position, Timing & High-Ping Warning",
        (English, HudScreenCornerLabel) => "Screen Corner:",
        (English, HudStayOnScreenLabel) => "Stay On Screen For:",
        (English, HudHighPingLabel) => "Turn Red for High Ping Above:",
        (English, HudOffLabel) => "Off",
        (English, HudPopOutBtn) => "Pop Out On Screen",
        (English, HudTestWindowsBtn) => "Test Windows Notification",
        (English, HudShowActiveNowBtn) => "Show Active Server Now (Ctrl+Shift+H)",
        (English, HudResetDefaultsBtn) => "Reset HUD to Defaults",
        (English, LangSectionTitle) => "Language & Windows Auto-Sync",
        (English, LangSectionDesc) => "Change OxideStrap's display language or automatically match your Windows display language.",
        (English, LangAutoSyncCheck) => "Automatically Match My Windows Language",
        (English, LangAutoSyncDesc) => "Detects your Windows display language and updates OxideStrap automatically.",
        (English, LangDetectedPrefix) => "Detected Windows Language:",
        (English, LangChooseLabel) => "Choose Language:",
        (English, TrayShowActiveServerHud) => "Show Active Server HUD",
        (English, TrayLaunchRoblox) => "Launch Roblox",
        (English, TrayLaunchStudio) => "Launch Roblox Studio",
        (English, TrayOpenOxideStrap) => "Open OxideStrap",
        (English, TrayQuit) => "Quit Tray Companion",
        (English, SplashLaunchingRoblox) => "Launching Roblox Client...",
        (English, SplashLaunchingStudio) => "Launching Roblox Studio...",

        // ==================== HMONG (Hmoob Dawb RPA) ====================
        (Hmong, TabDashboard) => "Tsev Pib",
        (Hmong, TabPerformance) => "Kev Ua Haujlwm",
        (Hmong, TabFastFlags) => "FastFlags",
        (Hmong, TabModsAudio) => "Mods & Suab",
        (Hmong, TabThemes) => "Xim & Duab",
        (Hmong, TabSocialProfiles) => "Kev Sib Txuas",
        (Hmong, TabSetupMaintenance) => "Teeb Tsa & Kho",
        (Hmong, TabSettingsAbout) => "Kev Teeb Tsa",
        (Hmong, TabDevConsole) => "Dev Console",
        (Hmong, LaunchRobloxClient) => "Qhib Roblox Client",
        (Hmong, LaunchSafeMode) => "Qhib Hauv Safe Mode",
        (Hmong, LaunchRobloxStudio) => "Qhib Roblox Studio",
        (Hmong, HudBadgeServerConnected) => "TXUAS RAU SERVER LAWM",
        (Hmong, HudBadgeUpdateAvailable) => "MUAB HLOOV TSHIAB",
        (Hmong, HudBadgeSystemAlert) => "CEEB TOOM",
        (Hmong, HudBadgeHighPing) => "PING SIAB",
        (Hmong, HudStatusInGame) => "Hauv Kev Ua Si",
        (Hmong, HudStatusUpdate) => "Hloov Tshiab",
        (Hmong, HudStatusActive) => "Ua Haujlwm",
        (Hmong, HudServerIpLabel) => "Server IP:",
        (Hmong, HudGlobalEdge) => "Ntiaj Teb Network",
        (Hmong, HudClickToDismiss) => "Nias kom kaw",
        (Hmong, HudClickHudToDismiss) => "Nias HUD txhawm rau kaw",
        (Hmong, MapStyleWorldGlobe) => "Ntiaj Teb Tag Nrho",
        (Hmong, MapStyleGlobeCloseUp) => "Saib Ntiaj Teb Ze",
        (Hmong, MapStyleCountryStates) => "Teb Chaws & Xeev",
        (Hmong, CornerTopRight) => "Sab Xis Saum",
        (Hmong, CornerTopLeft) => "Sab Laug Saum",
        (Hmong, CornerBottomRight) => "Sab Xis Hauv Qab",
        (Hmong, CornerBottomLeft) => "Sab Laug Hauv Qab",
        (Hmong, HudLivePreviewTitle) => "Saib Server HUD Tam Sim No",
        (Hmong, HudLivePreviewSubtitle) => "Hloov kiag tam sim thaum koj hloov cov kev teeb tsa hauv qab",
        (Hmong, HudSampleServerLabel) => "Server Piv Txwv:",
        (Hmong, HudOffPreviewHint) => "Server HUD saum npo tseem kaw nyob hauv qab; qhov no qhia seb nws zoo li cas thaum qhib.",
        (Hmong, HudSettingsTitle) => "Kev Teeb Tsa Server HUD & Ceeb Toom",
        (Hmong, HudEnableAlerts) => "Qhib Ceeb Toom Chaw Nyob Server & Ping",
        (Hmong, HudEnableAlertsDesc) => "Qhia koj lub Roblox server lub teb chaws, xeev, nroog, IP, thiab ping txhua zaus koj nkag server.",
        (Hmong, HudShowOnScreen) => "Qhia Server HUD Saum Npo (Ua Haujlwm Saum Fullscreen Roblox)",
        (Hmong, HudShowOnScreenDesc) => "Qhia daim npav ceeb toom saum toj yam tsis cuam tshuam Roblox. Tso nas rau saum kom nres sij hawm, lossis nias kom kaw.",
        (Hmong, HudAlsoWindowsToast) => "Kuj Xa Windows Ceeb Toom Ib Yam",
        (Hmong, HudAlsoWindowsToastDesc) => "Xa Windows 10/11 ceeb toom mus rau koj lub Action Center.",
        (Hmong, HudSectionMap) => "Kho Daim Duab Ntiaj Teb & Map",
        (Hmong, HudShowGlobeCheck) => "Qhia Ntiaj Teb / Map Sab Laug Hauv HUD",
        (Hmong, HudMapStyleLabel) => "Hom Map:",
        (Hmong, HudMapZoomLabel) => "Zoom Map:",
        (Hmong, HudAutoFit) => "Haum Tsis Taus",
        (Hmong, HudShowStateBorders) => "Qhia Ciam Xeev & Cheeb Tsam",
        (Hmong, HudShowGridLines) => "Qhia Kab Ntiaj Teb",
        (Hmong, HudGlowPulseSpeed) => "Ceev Ntawm Lub Teeb:",
        (Hmong, HudGlowingDotSize) => "Loj Ntawm Lub Teeb:",
        (Hmong, HudSectionFlags) => "Chij, Npe & Kev Tiv Thaiv",
        (Hmong, HudShowFlagsCheck) => "Qhia Chij Teb Chaws & Xeev (Qhov Loj Tiag)",
        (Hmong, HudUseOfficialCountryNames) => "Siv Lub Npe Teb Chaws Tiag (piv txwv: United States of America)",
        (Hmong, HudUseOfficialStateNames) => "Siv Lub Npe Xeev Tiag (piv txwv: State of California)",
        (Hmong, HudShowCoordinatesCheck) => "Qhia Chaw Nyob Map (Latitude & Longitude)",
        (Hmong, HudHideServerIpCheck) => "Zais Kuv Tus Server IP (Streamer Privacy)",
        (Hmong, HudSectionTiming) => "Chaw Saum Npo, Sij Hawm & Ceeb Toom Ping Siab",
        (Hmong, HudScreenCornerLabel) => "Ces Kaum Npo:",
        (Hmong, HudStayOnScreenLabel) => "Nyob Saum Npo:",
        (Hmong, HudHighPingLabel) => "Hloov Xim Liab Yog Ping Tshaj:",
        (Hmong, HudOffLabel) => "Kaw",
        (Hmong, HudPopOutBtn) => "Sim Saum Npo",
        (Hmong, HudTestWindowsBtn) => "Sim Windows Ceeb Toom",
        (Hmong, HudShowActiveNowBtn) => "Qhia Server Tam Sim No (Ctrl+Shift+H)",
        (Hmong, HudResetDefaultsBtn) => "Rov Teeb HUD Li Qub",
        (Hmong, LangSectionTitle) => "Hom Lus & Windows Auto-Sync",
        (Hmong, LangSectionDesc) => "Hloov OxideStrap hom lus lossis cia nws hloov raws koj lub Windows hom lus.",
        (Hmong, LangAutoSyncCheck) => "Hloov Hom Lus Raws Kuv Lub Windows",
        (Hmong, LangAutoSyncDesc) => "Nrhiav koj lub Windows hom lus thiab hloov OxideStrap kiag.",
        (Hmong, LangDetectedPrefix) => "Windows Hom Lus Pom:",
        (Hmong, LangChooseLabel) => "Xaiv Hom Lus:",
        (Hmong, TrayShowActiveServerHud) => "Qhia Server HUD Tam Sim No",
        (Hmong, TrayLaunchRoblox) => "Qhib Roblox",
        (Hmong, TrayLaunchStudio) => "Qhib Roblox Studio",
        (Hmong, TrayOpenOxideStrap) => "Qhib OxideStrap",
        (Hmong, TrayQuit) => "Kaw Tray Companion",
        (Hmong, SplashLaunchingRoblox) => "Tab tom qhib Roblox...",
        (Hmong, SplashLaunchingStudio) => "Tab tom qhib Roblox Studio...",

        // ==================== SPANISH (Español) ====================
        (Spanish, TabDashboard) => "Inicio",
        (Spanish, TabPerformance) => "Rendimiento",
        (Spanish, TabFastFlags) => "FastFlags",
        (Spanish, TabModsAudio) => "Mods y Audio",
        (Spanish, TabThemes) => "Temas",
        (Spanish, TabSocialProfiles) => "Social y Perfiles",
        (Spanish, TabSetupMaintenance) => "Instalación y Mantenimiento",
        (Spanish, TabSettingsAbout) => "Ajustes y Acerca de",
        (Spanish, TabDevConsole) => "Consola Dev",
        (Spanish, LaunchRobloxClient) => "Iniciar Roblox",
        (Spanish, LaunchSafeMode) => "Iniciar en Modo Seguro",
        (Spanish, LaunchRobloxStudio) => "Iniciar Roblox Studio",
        (Spanish, HudBadgeServerConnected) => "SERVIDOR CONECTADO",
        (Spanish, HudBadgeUpdateAvailable) => "ACTUALIZACIÓN DISPONIBLE",
        (Spanish, HudBadgeSystemAlert) => "ALERTA DEL SISTEMA",
        (Spanish, HudBadgeHighPing) => "PING ALTO",
        (Spanish, HudStatusInGame) => "En Juego",
        (Spanish, HudStatusUpdate) => "Actualizar",
        (Spanish, HudStatusActive) => "Activo",
        (Spanish, HudServerIpLabel) => "IP del Servidor:",
        (Spanish, HudGlobalEdge) => "Red Global",
        (Spanish, HudClickToDismiss) => "Clic para cerrar",
        (Spanish, HudClickHudToDismiss) => "Clic en el HUD para cerrar",
        (Spanish, MapStyleWorldGlobe) => "Globo Mundial",
        (Spanish, MapStyleGlobeCloseUp) => "Globo de Cerca",
        (Spanish, MapStyleCountryStates) => "País y Estados",
        (Spanish, CornerTopRight) => "Arriba Derecha",
        (Spanish, CornerTopLeft) => "Arriba Izquierda",
        (Spanish, CornerBottomRight) => "Abajo Derecha",
        (Spanish, CornerBottomLeft) => "Abajo Izquierda",
        (Spanish, HudLivePreviewTitle) => "Vista Previa del HUD en Vivo",
        (Spanish, HudLivePreviewSubtitle) => "Se actualiza automáticamente al cambiar los ajustes abajo",
        (Spanish, HudSampleServerLabel) => "Servidor de Ejemplo:",
        (Spanish, HudSettingsTitle) => "Ajustes del HUD y Alertas",
        (Spanish, HudEnableAlerts) => "Activar Alertas de Ubicación y Ping del Servidor",
        (Spanish, HudShowOnScreen) => "Mostrar HUD en Pantalla (Funciona sobre Roblox en Pantalla Completa)",
        (Spanish, HudAlsoWindowsToast) => "También Enviar Notificación Estándar de Windows",
        (Spanish, HudSectionMap) => "Personalización del Mapa y Globo",
        (Spanish, HudShowGlobeCheck) => "Mostrar Globo / Mapa a la Izquierda",
        (Spanish, HudMapStyleLabel) => "Estilo de Mapa:",
        (Spanish, HudMapZoomLabel) => "Zoom del Mapa:",
        (Spanish, HudAutoFit) => "Ajuste Automático",
        (Spanish, HudShowStateBorders) => "Mostrar Fronteras de Estados y Provincias",
        (Spanish, HudShowGridLines) => "Mostrar Líneas de Cuadrícula",
        (Spanish, HudGlowPulseSpeed) => "Velocidad del Brillo:",
        (Spanish, HudGlowingDotSize) => "Tamaño del Punto Brillante:",
        (Spanish, HudSectionFlags) => "Banderas, Nombres y Privacidad",
        (Spanish, HudShowFlagsCheck) => "Mostrar Banderas de País y Estado (Proporción Original)",
        (Spanish, HudUseOfficialCountryNames) => "Usar Nombres Oficiales de Países",
        (Spanish, HudUseOfficialStateNames) => "Usar Nombres Oficiales de Estados y Provincias",
        (Spanish, HudShowCoordinatesCheck) => "Mostrar Coordenadas del Mapa",
        (Spanish, HudHideServerIpCheck) => "Ocultar Mi IP del Servidor (Modo Streamer)",
        (Spanish, HudSectionTiming) => "Posición, Duración y Alerta de Ping Alto",
        (Spanish, HudScreenCornerLabel) => "Esquina de Pantalla:",
        (Spanish, HudStayOnScreenLabel) => "Duración en Pantalla:",
        (Spanish, HudHighPingLabel) => "Alerta Roja si el Ping Supera:",
        (Spanish, HudOffLabel) => "Apagado",
        (Spanish, HudPopOutBtn) => "Probar en Pantalla",
        (Spanish, HudTestWindowsBtn) => "Probar Notificación de Windows",
        (Spanish, HudShowActiveNowBtn) => "Mostrar Servidor Activo Ahora (Ctrl+Shift+H)",
        (Spanish, HudResetDefaultsBtn) => "Restablecer HUD",
        (Spanish, LangSectionTitle) => "Idioma y Sincronización con Windows",
        (Spanish, LangSectionDesc) => "Cambia el idioma de OxideStrap o sincronízalo automáticamente con Windows.",
        (Spanish, LangAutoSyncCheck) => "Usar Automáticamente el Idioma de Windows",
        (Spanish, LangAutoSyncDesc) => "Detecta el idioma de Windows y actualiza OxideStrap automáticamente.",
        (Spanish, LangDetectedPrefix) => "Idioma de Windows Detectado:",
        (Spanish, LangChooseLabel) => "Elegir Idioma:",
        (Spanish, TrayShowActiveServerHud) => "Mostrar HUD del Servidor Activo",
        (Spanish, TrayLaunchRoblox) => "Iniciar Roblox",
        (Spanish, TrayLaunchStudio) => "Iniciar Roblox Studio",
        (Spanish, TrayOpenOxideStrap) => "Abrir OxideStrap",
        (Spanish, TrayQuit) => "Salir",
        (Spanish, SplashLaunchingRoblox) => "Iniciando Roblox...",
        (Spanish, SplashLaunchingStudio) => "Iniciando Roblox Studio...",

        // ==================== FRENCH (Français) ====================
        (French, TabDashboard) => "Tableau de bord",
        (French, TabPerformance) => "Performance",
        (French, TabFastFlags) => "FastFlags",
        (French, TabModsAudio) => "Mods et Audio",
        (French, TabThemes) => "Thèmes",
        (French, TabSocialProfiles) => "Social et Profils",
        (French, TabSetupMaintenance) => "Installation et Maintenance",
        (French, TabSettingsAbout) => "Paramètres et À propos",
        (French, TabDevConsole) => "Console Dev",
        (French, LaunchRobloxClient) => "Lancer Roblox",
        (French, LaunchSafeMode) => "Lancer en Mode Sans Échec",
        (French, LaunchRobloxStudio) => "Lancer Roblox Studio",
        (French, HudBadgeServerConnected) => "SERVEUR CONNECTÉ",
        (French, HudBadgeUpdateAvailable) => "MISE À JOUR DISPONIBLE",
        (French, HudBadgeSystemAlert) => "ALERTE SYSTÈME",
        (French, HudBadgeHighPing) => "PING ÉLEVÉ",
        (French, HudStatusInGame) => "En Jeu",
        (French, HudServerIpLabel) => "IP du Serveur :",
        (French, HudClickToDismiss) => "Cliquer pour fermer",
        (French, HudClickHudToDismiss) => "Cliquer sur le HUD pour fermer",
        (French, MapStyleWorldGlobe) => "Globe Mondial",
        (French, MapStyleGlobeCloseUp) => "Globe Rapproché",
        (French, MapStyleCountryStates) => "Pays et Régions",
        (French, CornerTopRight) => "Haut-Droite",
        (French, CornerTopLeft) => "Haut-Gauche",
        (French, CornerBottomRight) => "Bas-Droite",
        (French, CornerBottomLeft) => "Bas-Gauche",
        (French, HudLivePreviewTitle) => "Aperçu du HUD en Direct",
        (French, HudLivePreviewSubtitle) => "Se met à jour automatiquement selon vos réglages ci-dessous",
        (French, HudSampleServerLabel) => "Serveur d'exemple :",
        (French, HudSettingsTitle) => "Paramètres du HUD et des Alertes",
        (French, HudEnableAlerts) => "Activer les Alertes de Localisation et de Ping",
        (French, HudShowOnScreen) => "Afficher le HUD à l'Écran (Plein Écran Roblox)",
        (French, HudAlsoWindowsToast) => "Envoyer Aussi une Notification Windows",
        (French, HudSectionMap) => "Personnalisation du Globe et de la Carte",
        (French, HudShowGlobeCheck) => "Afficher le Globe / la Carte à Gauche",
        (French, HudMapStyleLabel) => "Style de Carte :",
        (French, HudMapZoomLabel) => "Zoom de Carte :",
        (French, HudAutoFit) => "Ajustement Auto",
        (French, HudShowStateBorders) => "Afficher les Frontières d'États / Régions",
        (French, HudShowGridLines) => "Afficher la Grille du Globe",
        (French, HudSectionFlags) => "Drapeaux, Noms et Confidentialité",
        (French, HudShowFlagsCheck) => "Afficher les Drapeaux (Proportions Originales)",
        (French, HudUseOfficialCountryNames) => "Utiliser les Noms Officiels des Pays",
        (French, HudUseOfficialStateNames) => "Utiliser les Noms Officiels des États / Régions",
        (French, HudShowCoordinatesCheck) => "Afficher les Coordonnées",
        (French, HudHideServerIpCheck) => "Masquer l'IP du Serveur (Mode Streamer)",
        (French, HudSectionTiming) => "Position, Durée et Alerte de Ping Élevé",
        (French, HudScreenCornerLabel) => "Coin de l'Écran :",
        (French, HudStayOnScreenLabel) => "Durée d'Affichage :",
        (French, HudHighPingLabel) => "Alerte Rouge au-delà de :",
        (French, HudOffLabel) => "Désactivé",
        (French, HudPopOutBtn) => "Tester à l'Écran",
        (French, HudTestWindowsBtn) => "Tester Notification Windows",
        (French, HudShowActiveNowBtn) => "Afficher le Serveur Actif (Ctrl+Shift+H)",
        (French, HudResetDefaultsBtn) => "Réinitialiser le HUD",
        (French, LangSectionTitle) => "Langue et Synchronisation Windows",
        (French, LangAutoSyncCheck) => "Synchroniser Automatiquement avec Windows",
        (French, LangDetectedPrefix) => "Langue Windows Détectée :",
        (French, LangChooseLabel) => "Choisir la Langue :",
        (French, TrayShowActiveServerHud) => "Afficher le HUD Serveur Actif",
        (French, TrayLaunchRoblox) => "Lancer Roblox",
        (French, TrayLaunchStudio) => "Lancer Roblox Studio",
        (French, TrayOpenOxideStrap) => "Ouvrir OxideStrap",
        (French, TrayQuit) => "Quitter",
        (French, SplashLaunchingRoblox) => "Lancement de Roblox...",
        (French, SplashLaunchingStudio) => "Lancement de Roblox Studio...",

        // ==================== GERMAN (Deutsch) ====================
        (German, TabDashboard) => "Übersicht",
        (German, TabPerformance) => "Leistung",
        (German, TabFastFlags) => "FastFlags",
        (German, TabModsAudio) => "Mods & Audio",
        (German, TabThemes) => "Designs",
        (German, TabSocialProfiles) => "Soziales & Profile",
        (German, TabSetupMaintenance) => "Setup & Wartung",
        (German, TabSettingsAbout) => "Einstellungen & Info",
        (German, TabDevConsole) => "Entwicklerkonsole",
        (German, LaunchRobloxClient) => "Roblox Starten",
        (German, LaunchSafeMode) => "Im Abgesicherten Modus Starten",
        (German, LaunchRobloxStudio) => "Roblox Studio Starten",
        (German, HudBadgeServerConnected) => "SERVER VERBUNDEN",
        (German, HudBadgeHighPing) => "HOHER PING",
        (German, HudStatusInGame) => "Im Spiel",
        (German, HudServerIpLabel) => "Server-IP:",
        (German, HudClickToDismiss) => "Klicken zum Schließen",
        (German, HudClickHudToDismiss) => "HUD anklicken zum Schließen",
        (German, MapStyleWorldGlobe) => "Weltglobus",
        (German, MapStyleGlobeCloseUp) => "Globus Nahansicht",
        (German, MapStyleCountryStates) => "Land & Bundesländer",
        (German, CornerTopRight) => "Oben Rechts",
        (German, CornerTopLeft) => "Oben Links",
        (German, CornerBottomRight) => "Unten Rechts",
        (German, CornerBottomLeft) => "Unten Links",
        (German, HudLivePreviewTitle) => "Live-Vorschau des Server-HUD",
        (German, HudSettingsTitle) => "Server-HUD & Benachrichtigungen",
        (German, HudEnableAlerts) => "Server-Standort- & Ping-Benachrichtigungen aktivieren",
        (German, HudShowOnScreen) => "Bildschirm-HUD anzeigen (über Roblox Vollbild)",
        (German, HudAlsoWindowsToast) => "Auch Standard-Windows-Benachrichtigung senden",
        (German, HudAutoFit) => "Automatisch",
        (German, HudShowFlagsCheck) => "Länder- & Bundeslandflaggen anzeigen (Originalformat)",
        (German, HudUseOfficialCountryNames) => "Offizielle Ländernamen verwenden",
        (German, HudUseOfficialStateNames) => "Offizielle Bundesland-/Staatsnamen verwenden",
        (German, HudShowActiveNowBtn) => "Aktiven Server jetzt anzeigen (Ctrl+Shift+H)",
        (German, HudResetDefaultsBtn) => "HUD zurücksetzen",
        (German, LangSectionTitle) => "Sprache & Windows-Synchronisierung",
        (German, LangAutoSyncCheck) => "Automatisch an Windows-Sprache anpassen",
        (German, LangDetectedPrefix) => "Erkannte Windows-Sprache:",
        (German, LangChooseLabel) => "Sprache wählen:",
        (German, TrayShowActiveServerHud) => "Aktives Server-HUD anzeigen",
        (German, TrayLaunchRoblox) => "Roblox starten",
        (German, TrayLaunchStudio) => "Roblox Studio starten",
        (German, TrayOpenOxideStrap) => "OxideStrap öffnen",
        (German, TrayQuit) => "Beenden",
        (German, SplashLaunchingRoblox) => "Roblox wird gestartet...",
        (German, SplashLaunchingStudio) => "Roblox Studio wird gestartet...",

        // ==================== JAPANESE (日本語) ====================
        (Japanese, TabDashboard) => "ダッシュボード",
        (Japanese, TabPerformance) => "パフォーマンス",
        (Japanese, TabFastFlags) => "FastFlags",
        (Japanese, TabModsAudio) => "Mod & サウンド",
        (Japanese, TabThemes) => "テーマ",
        (Japanese, TabSocialProfiles) => "ソーシャル & プロファイル",
        (Japanese, TabSetupMaintenance) => "セットアップ & 保守",
        (Japanese, TabSettingsAbout) => "設定 & 情報",
        (Japanese, TabDevConsole) => "開発コンソール",
        (Japanese, LaunchRobloxClient) => "Roblox を起動",
        (Japanese, LaunchSafeMode) => "セーフモードで起動",
        (Japanese, LaunchRobloxStudio) => "Roblox Studio を起動",
        (Japanese, HudBadgeServerConnected) => "サーバー接続済み",
        (Japanese, HudBadgeUpdateAvailable) => "アップデート利用可能",
        (Japanese, HudBadgeSystemAlert) => "システム通知",
        (Japanese, HudBadgeHighPing) => "高PING",
        (Japanese, HudStatusInGame) => "プレイ中",
        (Japanese, HudServerIpLabel) => "サーバーIP:",
        (Japanese, HudClickToDismiss) => "クリックして閉じる",
        (Japanese, HudClickHudToDismiss) => "HUDをクリックして閉じる",
        (Japanese, MapStyleWorldGlobe) => "地球儀",
        (Japanese, MapStyleGlobeCloseUp) => "拡大地球儀",
        (Japanese, MapStyleCountryStates) => "国と州・都道府県",
        (Japanese, CornerTopRight) => "右上",
        (Japanese, CornerTopLeft) => "左上",
        (Japanese, CornerBottomRight) => "右下",
        (Japanese, CornerBottomLeft) => "左下",
        (Japanese, HudLivePreviewTitle) => "ライブサーバーHUDプレビュー",
        (Japanese, HudLivePreviewSubtitle) => "下の設定を変更するとリアルタイムで更新されます",
        (Japanese, HudSampleServerLabel) => "サンプルサーバー:",
        (Japanese, HudSettingsTitle) => "サーバーHUDと通知の設定",
        (Japanese, HudEnableAlerts) => "サーバー位置とPing通知を有効にする",
        (Japanese, HudShowOnScreen) => "画面上にサーバーHUDを表示（フルスクリーン対応）",
        (Japanese, HudAlsoWindowsToast) => "標準のWindows通知も送信する",
        (Japanese, HudSectionMap) => "マップと地球儀のカスタマイズ",
        (Japanese, HudShowGlobeCheck) => "左側に地球儀 / マップを表示",
        (Japanese, HudMapStyleLabel) => "マップスタイル:",
        (Japanese, HudMapZoomLabel) => "マップズーム:",
        (Japanese, HudAutoFit) => "自動調整",
        (Japanese, HudShowStateBorders) => "州・都道府県の境界線を表示",
        (Japanese, HudShowGridLines) => "地球儀のグリッド線を表示",
        (Japanese, HudSectionFlags) => "国旗・正式名称・プライバシー",
        (Japanese, HudShowFlagsCheck) => "国旗と州・都道府県旗を表示（元の比率を保持）",
        (Japanese, HudUseOfficialCountryNames) => "国の正式名称を使用する",
        (Japanese, HudUseOfficialStateNames) => "州・都道府県の正式名称を使用する",
        (Japanese, HudShowCoordinatesCheck) => "マップ座標を表示",
        (Japanese, HudHideServerIpCheck) => "サーバーIPを隠す（配信者プライバシー）",
        (Japanese, HudScreenCornerLabel) => "表示位置:",
        (Japanese, HudStayOnScreenLabel) => "表示時間:",
        (Japanese, HudHighPingLabel) => "高Ping赤警告のしきい値:",
        (Japanese, HudOffLabel) => "オフ",
        (Japanese, HudPopOutBtn) => "画面に表示してテスト",
        (Japanese, HudTestWindowsBtn) => "Windows通知をテスト",
        (Japanese, HudShowActiveNowBtn) => "現在のサーバーを今すぐ表示 (Ctrl+Shift+H)",
        (Japanese, HudResetDefaultsBtn) => "HUD設定をリセット",
        (Japanese, LangSectionTitle) => "言語とWindows自動同期",
        (Japanese, LangAutoSyncCheck) => "Windowsの表示言語に自動で合わせる",
        (Japanese, LangDetectedPrefix) => "検出されたWindows言語:",
        (Japanese, LangChooseLabel) => "言語を選択:",
        (Japanese, TrayShowActiveServerHud) => "アクティブサーバーHUDを表示",
        (Japanese, TrayLaunchRoblox) => "Robloxを起動",
        (Japanese, TrayLaunchStudio) => "Roblox Studioを起動",
        (Japanese, TrayOpenOxideStrap) => "OxideStrapを開く",
        (Japanese, TrayQuit) => "終了",
        (Japanese, SplashLaunchingRoblox) => "Roblox を起動しています...",
        (Japanese, SplashLaunchingStudio) => "Roblox Studio を起動しています...",

        // ==================== KOREAN (한국어) ====================
        (Korean, TabDashboard) => "대시보드",
        (Korean, TabPerformance) => "성능",
        (Korean, TabFastFlags) => "FastFlags",
        (Korean, TabModsAudio) => "모드 & 오디오",
        (Korean, TabThemes) => "테마",
        (Korean, TabSocialProfiles) => "소셜 & 프로필",
        (Korean, TabSetupMaintenance) => "설치 & 관리",
        (Korean, TabSettingsAbout) => "설정 & 정보",
        (Korean, TabDevConsole) => "개발자 콘솔",
        (Korean, LaunchRobloxClient) => "Roblox 실행",
        (Korean, LaunchSafeMode) => "안전 모드로 실행",
        (Korean, LaunchRobloxStudio) => "Roblox Studio 실행",
        (Korean, HudBadgeServerConnected) => "서버 연결됨",
        (Korean, HudBadgeHighPing) => "높은 핑",
        (Korean, HudStatusInGame) => "게임 중",
        (Korean, HudServerIpLabel) => "서버 IP:",
        (Korean, HudClickToDismiss) => "클릭하여 닫기",
        (Korean, HudClickHudToDismiss) => "HUD를 클릭하여 닫기",
        (Korean, MapStyleWorldGlobe) => "세계 지구본",
        (Korean, MapStyleGlobeCloseUp) => "지구본 확대",
        (Korean, MapStyleCountryStates) => "국가 및 주/도",
        (Korean, CornerTopRight) => "오른쪽 위",
        (Korean, CornerTopLeft) => "왼쪽 위",
        (Korean, CornerBottomRight) => "오른쪽 아래",
        (Korean, CornerBottomLeft) => "왼쪽 아래",
        (Korean, HudLivePreviewTitle) => "실시간 서버 HUD 미리보기",
        (Korean, HudSettingsTitle) => "서버 HUD 및 알림 설정",
        (Korean, HudEnableAlerts) => "서버 위치 및 핑 알림 켜기",
        (Korean, HudShowOnScreen) => "화면 서버 HUD 표시 (전체 화면 Roblox 지원)",
        (Korean, HudAlsoWindowsToast) => "기본 Windows 데스크톱 알림도 보내기",
        (Korean, HudAutoFit) => "자동 맞춤",
        (Korean, HudShowFlagsCheck) => "국기 및 주/도 기 표시 (원본 비율 유지)",
        (Korean, HudUseOfficialCountryNames) => "공식 국가명 사용",
        (Korean, HudUseOfficialStateNames) => "공식 주/도 명칭 사용",
        (Korean, HudShowActiveNowBtn) => "현재 서버 바로 보기 (Ctrl+Shift+H)",
        (Korean, HudResetDefaultsBtn) => "HUD 기본값으로 초기화",
        (Korean, LangSectionTitle) => "언어 및 Windows 자동 동기화",
        (Korean, LangAutoSyncCheck) => "Windows 표시 언어에 자동으로 맞추기",
        (Korean, LangDetectedPrefix) => "감지된 Windows 언어:",
        (Korean, LangChooseLabel) => "언어 선택:",
        (Korean, TrayShowActiveServerHud) => "활성 서버 HUD 표시",
        (Korean, TrayLaunchRoblox) => "Roblox 실행",
        (Korean, TrayLaunchStudio) => "Roblox Studio 실행",
        (Korean, TrayOpenOxideStrap) => "OxideStrap 열기",
        (Korean, TrayQuit) => "종료",
        (Korean, SplashLaunchingRoblox) => "Roblox 실행 중...",
        (Korean, SplashLaunchingStudio) => "Roblox Studio 실행 중...",

        // ==================== CHINESE SIMPLIFIED (简体中文) ====================
        (ChineseSimplified, TabDashboard) => "主页",
        (ChineseSimplified, TabPerformance) => "性能优化",
        (ChineseSimplified, TabFastFlags) => "FastFlags",
        (ChineseSimplified, TabModsAudio) => "模组与音频",
        (ChineseSimplified, TabThemes) => "主题外观",
        (ChineseSimplified, TabSocialProfiles) => "社交与配置",
        (ChineseSimplified, TabSetupMaintenance) => "安装与维护",
        (ChineseSimplified, TabSettingsAbout) => "设置与关于",
        (ChineseSimplified, TabDevConsole) => "开发者控制台",
        (ChineseSimplified, LaunchRobloxClient) => "启动 Roblox 客户端",
        (ChineseSimplified, LaunchSafeMode) => "安全模式启动",
        (ChineseSimplified, LaunchRobloxStudio) => "启动 Roblox Studio",
        (ChineseSimplified, HudBadgeServerConnected) => "已连接服务器",
        (ChineseSimplified, HudBadgeHighPing) => "高延迟",
        (ChineseSimplified, HudStatusInGame) => "游戏中",
        (ChineseSimplified, HudServerIpLabel) => "服务器 IP:",
        (ChineseSimplified, HudClickToDismiss) => "点击关闭",
        (ChineseSimplified, HudClickHudToDismiss) => "点击 HUD 关闭",
        (ChineseSimplified, MapStyleWorldGlobe) => "世界地球仪",
        (ChineseSimplified, MapStyleGlobeCloseUp) => "地球仪特写",
        (ChineseSimplified, MapStyleCountryStates) => "国家与省州",
        (ChineseSimplified, CornerTopRight) => "右上角",
        (ChineseSimplified, CornerTopLeft) => "左上角",
        (ChineseSimplified, CornerBottomRight) => "右下角",
        (ChineseSimplified, CornerBottomLeft) => "左下角",
        (ChineseSimplified, HudLivePreviewTitle) => "实时服务器 HUD 预览",
        (ChineseSimplified, HudSettingsTitle) => "服务器 HUD 与通知设置",
        (ChineseSimplified, HudEnableAlerts) => "开启服务器位置与延迟通知",
        (ChineseSimplified, HudShowOnScreen) => "显示屏幕服务器 HUD（支持全屏 Roblox）",
        (ChineseSimplified, HudAlsoWindowsToast) => "同时发送标准 Windows 桌面通知",
        (ChineseSimplified, HudAutoFit) => "自动适应",
        (ChineseSimplified, HudShowFlagsCheck) => "显示国旗与省州旗帜（保持原始比例）",
        (ChineseSimplified, HudUseOfficialCountryNames) => "使用官方国家全称",
        (ChineseSimplified, HudUseOfficialStateNames) => "使用官方省/州全称",
        (ChineseSimplified, HudShowActiveNowBtn) => "立即显示当前服务器 (Ctrl+Shift+H)",
        (ChineseSimplified, HudResetDefaultsBtn) => "恢复默认 HUD",
        (ChineseSimplified, LangSectionTitle) => "语言与 Windows 自动同步",
        (ChineseSimplified, LangAutoSyncCheck) => "自动匹配 Windows 系统语言",
        (ChineseSimplified, LangDetectedPrefix) => "检测到的 Windows 语言:",
        (ChineseSimplified, LangChooseLabel) => "选择语言:",
        (ChineseSimplified, TrayShowActiveServerHud) => "显示当前服务器 HUD",
        (ChineseSimplified, TrayLaunchRoblox) => "启动 Roblox",
        (ChineseSimplified, TrayLaunchStudio) => "启动 Roblox Studio",
        (ChineseSimplified, TrayOpenOxideStrap) => "打开 OxideStrap",
        (ChineseSimplified, TrayQuit) => "退出",
        (ChineseSimplified, SplashLaunchingRoblox) => "正在启动 Roblox...",
        (ChineseSimplified, SplashLaunchingStudio) => "正在启动 Roblox Studio...",

        // ==================== CHINESE TRADITIONAL (繁體中文) ====================
        (ChineseTraditional, TabDashboard) => "主頁",
        (ChineseTraditional, TabPerformance) => "效能優化",
        (ChineseTraditional, TabFastFlags) => "FastFlags",
        (ChineseTraditional, TabModsAudio) => "模組與音效",
        (ChineseTraditional, TabThemes) => "主題外觀",
        (ChineseTraditional, TabSocialProfiles) => "社交與設定檔",
        (ChineseTraditional, TabSetupMaintenance) => "安裝與維護",
        (ChineseTraditional, TabSettingsAbout) => "設定與關於",
        (ChineseTraditional, TabDevConsole) => "開發者主控台",
        (ChineseTraditional, LaunchRobloxClient) => "啟動 Roblox 客戶端",
        (ChineseTraditional, LaunchSafeMode) => "安全模式啟動",
        (ChineseTraditional, LaunchRobloxStudio) => "啟動 Roblox Studio",
        (ChineseTraditional, HudBadgeServerConnected) => "已連線至伺服器",
        (ChineseTraditional, HudBadgeHighPing) => "高延遲",
        (ChineseTraditional, HudStatusInGame) => "遊戲中",
        (ChineseTraditional, HudServerIpLabel) => "伺服器 IP:",
        (ChineseTraditional, HudClickToDismiss) => "點擊關閉",
        (ChineseTraditional, HudClickHudToDismiss) => "點擊 HUD 關閉",
        (ChineseTraditional, MapStyleWorldGlobe) => "世界地球儀",
        (ChineseTraditional, MapStyleGlobeCloseUp) => "地球儀特寫",
        (ChineseTraditional, MapStyleCountryStates) => "國家與省州",
        (ChineseTraditional, HudLivePreviewTitle) => "即時伺服器 HUD 預覽",
        (ChineseTraditional, HudSettingsTitle) => "伺服器 HUD 與通知設定",
        (ChineseTraditional, HudShowFlagsCheck) => "顯示國旗與省州旗幟（保持原始比例）",
        (ChineseTraditional, HudUseOfficialCountryNames) => "使用官方國家全稱",
        (ChineseTraditional, HudUseOfficialStateNames) => "使用官方省/州全稱",
        (ChineseTraditional, HudShowActiveNowBtn) => "立即顯示目前伺服器 (Ctrl+Shift+H)",
        (ChineseTraditional, LangSectionTitle) => "語言與 Windows 自動同步",
        (ChineseTraditional, LangAutoSyncCheck) => "自動符合 Windows 系統語言",
        (ChineseTraditional, LangDetectedPrefix) => "偵測到的 Windows 語言:",
        (ChineseTraditional, LangChooseLabel) => "選擇語言:",
        (ChineseTraditional, SplashLaunchingRoblox) => "正在啟動 Roblox...",
        (ChineseTraditional, SplashLaunchingStudio) => "正在啟動 Roblox Studio...",

        // ==================== PORTUGUESE (Português) ====================
        (Portuguese, TabDashboard) => "Painel",
        (Portuguese, TabPerformance) => "Desempenho",
        (Portuguese, TabFastFlags) => "FastFlags",
        (Portuguese, TabModsAudio) => "Mods e Áudio",
        (Portuguese, TabThemes) => "Temas",
        (Portuguese, TabSocialProfiles) => "Social e Perfis",
        (Portuguese, TabSetupMaintenance) => "Instalação e Manutenção",
        (Portuguese, TabSettingsAbout) => "Configurações e Sobre",
        (Portuguese, TabDevConsole) => "Console Dev",
        (Portuguese, LaunchRobloxClient) => "Iniciar Roblox",
        (Portuguese, LaunchSafeMode) => "Iniciar em Modo Seguro",
        (Portuguese, LaunchRobloxStudio) => "Iniciar Roblox Studio",
        (Portuguese, HudBadgeServerConnected) => "SERVIDOR CONECTADO",
        (Portuguese, HudBadgeHighPing) => "PING ALTO",
        (Portuguese, HudStatusInGame) => "No Jogo",
        (Portuguese, HudServerIpLabel) => "IP do Servidor:",
        (Portuguese, HudClickToDismiss) => "Clique para fechar",
        (Portuguese, HudClickHudToDismiss) => "Clique no HUD para fechar",
        (Portuguese, MapStyleWorldGlobe) => "Globo Mundial",
        (Portuguese, MapStyleGlobeCloseUp) => "Globo de Perto",
        (Portuguese, MapStyleCountryStates) => "País e Estados",
        (Portuguese, HudLivePreviewTitle) => "Prévia do HUD ao Vivo",
        (Portuguese, HudSettingsTitle) => "Configurações do HUD e Alertas",
        (Portuguese, HudShowFlagsCheck) => "Mostrar Bandeiras de País e Estado (Proporção Original)",
        (Portuguese, HudUseOfficialCountryNames) => "Usar Nomes Oficiais dos Países",
        (Portuguese, HudUseOfficialStateNames) => "Usar Nomes Oficiais de Estados e Províncias",
        (Portuguese, HudShowActiveNowBtn) => "Mostrar Servidor Ativo Agora (Ctrl+Shift+H)",
        (Portuguese, LangSectionTitle) => "Idioma e Sincronização com o Windows",
        (Portuguese, LangAutoSyncCheck) => "Usar Automaticamente o Idioma do Windows",
        (Portuguese, LangDetectedPrefix) => "Idioma do Windows Detectado:",
        (Portuguese, LangChooseLabel) => "Escolher Idioma:",

        // ==================== RUSSIAN (Русский) ====================
        (Russian, TabDashboard) => "Главная",
        (Russian, TabPerformance) => "Производительность",
        (Russian, TabFastFlags) => "FastFlags",
        (Russian, TabModsAudio) => "Моды и Звук",
        (Russian, TabThemes) => "Темы",
        (Russian, TabSocialProfiles) => "Сеть и Профили",
        (Russian, TabSetupMaintenance) => "Установка и Обслуживание",
        (Russian, TabSettingsAbout) => "Настройки и О программе",
        (Russian, TabDevConsole) => "Консоль",
        (Russian, LaunchRobloxClient) => "Запустить Roblox",
        (Russian, LaunchSafeMode) => "Безопасный режим",
        (Russian, LaunchRobloxStudio) => "Запустить Roblox Studio",
        (Russian, HudBadgeServerConnected) => "СЕРВЕР ПОДКЛЮЧЕН",
        (Russian, HudBadgeHighPing) => "ВЫСОКИЙ ПИНГ",
        (Russian, HudStatusInGame) => "В игре",
        (Russian, HudServerIpLabel) => "IP сервера:",
        (Russian, HudClickToDismiss) => "Нажмите, чтобы закрыть",
        (Russian, HudClickHudToDismiss) => "Нажмите на HUD для закрытия",
        (Russian, MapStyleWorldGlobe) => "Глобус мира",
        (Russian, MapStyleGlobeCloseUp) => "Глобус крупно",
        (Russian, MapStyleCountryStates) => "Страна и регионы",
        (Russian, HudLivePreviewTitle) => "Предпросмотр HUD в реальном времени",
        (Russian, HudSettingsTitle) => "Настройки HUD и уведомлений",
        (Russian, HudShowFlagsCheck) => "Показывать флаги стран и регионов (исходные пропорции)",
        (Russian, HudUseOfficialCountryNames) => "Использовать официальные названия стран",
        (Russian, HudUseOfficialStateNames) => "Использовать официальные названия регионов",
        (Russian, HudShowActiveNowBtn) => "Показать текущий сервер (Ctrl+Shift+H)",
        (Russian, LangSectionTitle) => "Язык и синхронизация с Windows",
        (Russian, LangAutoSyncCheck) => "Автоматически использовать язык Windows",
        (Russian, LangDetectedPrefix) => "Язык Windows:",
        (Russian, LangChooseLabel) => "Выбрать язык:",

        // ==================== FILIPINO ====================
        (Filipino, TabDashboard) => "Tahanan",
        (Filipino, TabPerformance) => "Bilis at Lakas",
        (Filipino, TabFastFlags) => "FastFlags",
        (Filipino, TabModsAudio) => "Mods at Tunog",
        (Filipino, TabThemes) => "Mga Tema",
        (Filipino, TabSocialProfiles) => "Sosyal at Profile",
        (Filipino, TabSetupMaintenance) => "Setup at Pagpapanatili",
        (Filipino, TabSettingsAbout) => "Mga Setting at Tungkol",
        (Filipino, TabDevConsole) => "Dev Console",
        (Filipino, LaunchRobloxClient) => "Buksan ang Roblox",
        (Filipino, LaunchSafeMode) => "Buksan sa Safe Mode",
        (Filipino, LaunchRobloxStudio) => "Buksan ang Roblox Studio",
        (Filipino, HudBadgeServerConnected) => "KONEKTADO SA SERVER",
        (Filipino, HudBadgeHighPing) => "MATAAS NA PING",
        (Filipino, HudStatusInGame) => "Naglalaro",
        (Filipino, HudServerIpLabel) => "Server IP:",
        (Filipino, HudClickToDismiss) => "I-click para isara",
        (Filipino, HudClickHudToDismiss) => "I-click ang HUD para isara",
        (Filipino, MapStyleWorldGlobe) => "Globo ng Mundo",
        (Filipino, MapStyleGlobeCloseUp) => "Malapitang Globo",
        (Filipino, MapStyleCountryStates) => "Bansa at Lalawigan",
        (Filipino, HudLivePreviewTitle) => "Live na Preview ng Server HUD",
        (Filipino, HudSettingsTitle) => "Mga Setting ng Server HUD at Alerto",
        (Filipino, HudShowFlagsCheck) => "Ipakita ang Watawat ng Bansa at Lalawigan (Orihinal na Sukat)",
        (Filipino, HudUseOfficialCountryNames) => "Gamitin ang Opisyal na Pangalan ng Bansa",
        (Filipino, HudUseOfficialStateNames) => "Gamitin ang Opisyal na Pangalan ng Lalawigan/Estado",
        (Filipino, HudShowActiveNowBtn) => "Ipakita ang Aktibong Server Ngayon (Ctrl+Shift+H)",
        (Filipino, LangSectionTitle) => "Wika at Auto-Sync sa Windows",
        (Filipino, LangAutoSyncCheck) => "Awtomatikong Itugma sa Wika ng Windows",
        (Filipino, LangDetectedPrefix) => "Natukoy na Wika ng Windows:",
        (Filipino, LangChooseLabel) => "Pumili ng Wika:",

        // ==================== VIETNAMESE (Tiếng Việt) ====================
        (Vietnamese, TabDashboard) => "Trang chủ",
        (Vietnamese, TabPerformance) => "Hiệu năng",
        (Vietnamese, TabFastFlags) => "FastFlags",
        (Vietnamese, TabModsAudio) => "Mod & Âm thanh",
        (Vietnamese, TabThemes) => "Giao diện",
        (Vietnamese, TabSocialProfiles) => "Xã hội & Hồ sơ",
        (Vietnamese, TabSetupMaintenance) => "Cài đặt & Bảo trì",
        (Vietnamese, TabSettingsAbout) => "Tùy chỉnh & Giới thiệu",
        (Vietnamese, TabDevConsole) => "Bảng điều khiển",
        (Vietnamese, LaunchRobloxClient) => "Mở Roblox",
        (Vietnamese, LaunchSafeMode) => "Mở Chế độ An toàn",
        (Vietnamese, LaunchRobloxStudio) => "Mở Roblox Studio",
        (Vietnamese, HudBadgeServerConnected) => "ĐÃ KẾT NỐI MÁY CHỦ",
        (Vietnamese, HudBadgeHighPing) => "PING CAO",
        (Vietnamese, HudStatusInGame) => "Trong game",
        (Vietnamese, HudServerIpLabel) => "IP Máy chủ:",
        (Vietnamese, HudClickToDismiss) => "Nhấn để đóng",
        (Vietnamese, HudClickHudToDismiss) => "Nhấn vào HUD để đóng",
        (Vietnamese, MapStyleWorldGlobe) => "Quả địa cầu",
        (Vietnamese, MapStyleGlobeCloseUp) => "Phóng to địa cầu",
        (Vietnamese, MapStyleCountryStates) => "Quốc gia & Bang/Tỉnh",
        (Vietnamese, HudLivePreviewTitle) => "Xem trước HUD Máy chủ Trực tiếp",
        (Vietnamese, HudSettingsTitle) => "Cài đặt HUD & Cảnh báo Máy chủ",
        (Vietnamese, HudShowFlagsCheck) => "Hiện Cờ Quốc gia & Tỉnh/Bang (Tỷ lệ gốc)",
        (Vietnamese, HudUseOfficialCountryNames) => "Dùng Tên Chính thức của Quốc gia",
        (Vietnamese, HudUseOfficialStateNames) => "Dùng Tên Chính thức của Tỉnh/Bang",
        (Vietnamese, HudShowActiveNowBtn) => "Hiện Máy chủ Đang chơi Ngay (Ctrl+Shift+H)",
        (Vietnamese, LangSectionTitle) => "Ngôn ngữ & Tự đồng bộ Windows",
        (Vietnamese, LangAutoSyncCheck) => "Tự động đồng bộ theo ngôn ngữ Windows",
        (Vietnamese, LangDetectedPrefix) => "Ngôn ngữ Windows phát hiện:",
        (Vietnamese, LangChooseLabel) => "Chọn ngôn ngữ:",

        // ==================== INDONESIAN (Bahasa Indonesia) ====================
        (Indonesian, TabDashboard) => "Beranda",
        (Indonesian, TabPerformance) => "Performa",
        (Indonesian, TabModsAudio) => "Mod & Audio",
        (Indonesian, TabThemes) => "Tema",
        (Indonesian, TabSocialProfiles) => "Sosial & Profil",
        (Indonesian, TabSetupMaintenance) => "Pengaturan & Perawatan",
        (Indonesian, TabSettingsAbout) => "Setelan & Tentang",
        (Indonesian, LaunchRobloxClient) => "Buka Roblox",
        (Indonesian, LaunchSafeMode) => "Buka Mode Aman",
        (Indonesian, LaunchRobloxStudio) => "Buka Roblox Studio",
        (Indonesian, HudBadgeServerConnected) => "SERVER TERHUBUNG",
        (Indonesian, HudBadgeHighPing) => "PING TINGGI",
        (Indonesian, HudStatusInGame) => "Dalam Game",
        (Indonesian, HudClickToDismiss) => "Klik untuk menutup",
        (Indonesian, HudClickHudToDismiss) => "Klik HUD untuk menutup",
        (Indonesian, MapStyleWorldGlobe) => "Bola Dunia",
        (Indonesian, MapStyleGlobeCloseUp) => "Bola Dunia Dekat",
        (Indonesian, MapStyleCountryStates) => "Negara & Provinsi",
        (Indonesian, HudLivePreviewTitle) => "Pratinjau HUD Server Langsung",
        (Indonesian, HudSettingsTitle) => "Setelan HUD & Peringatan Server",
        (Indonesian, LangSectionTitle) => "Bahasa & Sinkronisasi Windows",
        (Indonesian, LangAutoSyncCheck) => "Cocokkan Otomatis dengan Bahasa Windows",
        (Indonesian, LangChooseLabel) => "Pilih Bahasa:",

        // ==================== ITALIAN (Italiano) ====================
        (Italian, TabDashboard) => "Dashboard",
        (Italian, TabPerformance) => "Prestazioni",
        (Italian, TabModsAudio) => "Mod e Audio",
        (Italian, TabThemes) => "Temi",
        (Italian, TabSocialProfiles) => "Social e Profili",
        (Italian, TabSetupMaintenance) => "Configurazione",
        (Italian, TabSettingsAbout) => "Impostazioni e Info",
        (Italian, LaunchRobloxClient) => "Avvia Roblox",
        (Italian, LaunchSafeMode) => "Avvia in Modalità Provvisoria",
        (Italian, LaunchRobloxStudio) => "Avvia Roblox Studio",
        (Italian, HudBadgeServerConnected) => "SERVER CONNESSO",
        (Italian, HudBadgeHighPing) => "PING ALTO",
        (Italian, HudStatusInGame) => "In Gioco",
        (Italian, HudClickToDismiss) => "Clicca per chiudere",
        (Italian, HudClickHudToDismiss) => "Clicca HUD per chiudere",
        (Italian, MapStyleWorldGlobe) => "Globo Mondiale",
        (Italian, MapStyleGlobeCloseUp) => "Globo Ravvicinato",
        (Italian, MapStyleCountryStates) => "Paese e Regioni",
        (Italian, HudLivePreviewTitle) => "Anteprima HUD Server in Tempo Reale",
        (Italian, LangSectionTitle) => "Lingua e Sincronizzazione Windows",
        (Italian, LangAutoSyncCheck) => "Sincronizza Automaticamente con Windows",
        (Italian, LangChooseLabel) => "Scegli Lingua:",

        // ==================== DUTCH (Nederlands) ====================
        (Dutch, TabDashboard) => "Overzicht",
        (Dutch, TabPerformance) => "Prestaties",
        (Dutch, TabModsAudio) => "Mods & Audio",
        (Dutch, TabThemes) => "Thema's",
        (Dutch, TabSocialProfiles) => "Sociaal & Profielen",
        (Dutch, TabSetupMaintenance) => "Installatie & Onderhoud",
        (Dutch, TabSettingsAbout) => "Instellingen & Info",
        (Dutch, LaunchRobloxClient) => "Start Roblox",
        (Dutch, LaunchSafeMode) => "Start in Veilige Modus",
        (Dutch, LaunchRobloxStudio) => "Start Roblox Studio",
        (Dutch, HudBadgeServerConnected) => "SERVER VERBONDEN",
        (Dutch, HudBadgeHighPing) => "HOGE PING",
        (Dutch, HudStatusInGame) => "In Spel",
        (Dutch, HudClickToDismiss) => "Klik om te sluiten",
        (Dutch, HudClickHudToDismiss) => "Klik HUD om te sluiten",
        (Dutch, MapStyleWorldGlobe) => "Wereldbol",
        (Dutch, MapStyleGlobeCloseUp) => "Globe Close-Up",
        (Dutch, MapStyleCountryStates) => "Land & Provincies",
        (Dutch, LangSectionTitle) => "Taal & Windows-synchronisatie",
        (Dutch, LangAutoSyncCheck) => "Automatisch aanpassen aan Windows-taal",
        (Dutch, LangChooseLabel) => "Kies taal:",

        // ==================== POLISH (Polski) ====================
        (Polish, TabDashboard) => "Panel główny",
        (Polish, TabPerformance) => "Wydajność",
        (Polish, TabModsAudio) => "Mody i Dźwięk",
        (Polish, TabThemes) => "Motywy",
        (Polish, TabSocialProfiles) => "Społeczność i Profile",
        (Polish, TabSetupMaintenance) => "Instalacja i Konserwacja",
        (Polish, TabSettingsAbout) => "Ustawienia i Informacje",
        (Polish, LaunchRobloxClient) => "Uruchom Roblox",
        (Polish, LaunchSafeMode) => "Uruchom w Trybie Awaryjnym",
        (Polish, LaunchRobloxStudio) => "Uruchom Roblox Studio",
        (Polish, HudBadgeServerConnected) => "POŁĄCZONO Z SERWEREM",
        (Polish, HudBadgeHighPing) => "WYSOKI PING",
        (Polish, HudStatusInGame) => "W grze",
        (Polish, HudClickToDismiss) => "Kliknij, aby zamknąć",
        (Polish, HudClickHudToDismiss) => "Kliknij HUD, aby zamknąć",
        (Polish, MapStyleWorldGlobe) => "Globus świata",
        (Polish, MapStyleGlobeCloseUp) => "Zbliżenie globusa",
        (Polish, MapStyleCountryStates) => "Kraj i regiony",
        (Polish, LangSectionTitle) => "Język i synchronizacja z Windows",
        (Polish, LangAutoSyncCheck) => "Automatycznie dopasuj do języka Windows",
        (Polish, LangChooseLabel) => "Wybierz język:",

        // ==================== TURKISH (Türkçe) ====================
        (Turkish, TabDashboard) => "Ana Sayfa",
        (Turkish, TabPerformance) => "Performans",
        (Turkish, TabModsAudio) => "Modlar ve Ses",
        (Turkish, TabThemes) => "Temalar",
        (Turkish, TabSocialProfiles) => "Sosyal ve Profiller",
        (Turkish, TabSetupMaintenance) => "Kurulum ve Bakım",
        (Turkish, TabSettingsAbout) => "Ayarlar ve Hakkında",
        (Turkish, LaunchRobloxClient) => "Roblox'u Başlat",
        (Turkish, LaunchSafeMode) => "Güvenli Modda Başlat",
        (Turkish, LaunchRobloxStudio) => "Roblox Studio'yu Başlat",
        (Turkish, HudBadgeServerConnected) => "SUNUCUYA BAĞLANDI",
        (Turkish, HudBadgeHighPing) => "YÜKSEK PİNG",
        (Turkish, HudStatusInGame) => "Oyunda",
        (Turkish, HudClickToDismiss) => "Kapatmak için tıklayın",
        (Turkish, HudClickHudToDismiss) => "Kapatmak için HUD'a tıklayın",
        (Turkish, MapStyleWorldGlobe) => "Dünya Küresi",
        (Turkish, MapStyleGlobeCloseUp) => "Yakın Küre",
        (Turkish, MapStyleCountryStates) => "Ülke ve Bölgeler",
        (Turkish, LangSectionTitle) => "Dil ve Windows Otomatik Eşitleme",
        (Turkish, LangAutoSyncCheck) => "Windows Diliyle Otomatik Eşleştir",
        (Turkish, LangChooseLabel) => "Dil Seçin:",

        // ==================== UKRAINIAN (Українська) ====================
        (Ukrainian, TabDashboard) => "Головна",
        (Ukrainian, TabPerformance) => "Продуктивність",
        (Ukrainian, TabModsAudio) => "Моди та Звук",
        (Ukrainian, TabThemes) => "Теми",
        (Ukrainian, TabSocialProfiles) => "Соцмережі та Профілі",
        (Ukrainian, TabSetupMaintenance) => "Встановлення та Обслуговування",
        (Ukrainian, TabSettingsAbout) => "Налаштування та Про програму",
        (Ukrainian, LaunchRobloxClient) => "Запустити Roblox",
        (Ukrainian, LaunchSafeMode) => "Безпечний режим",
        (Ukrainian, LaunchRobloxStudio) => "Запустити Roblox Studio",
        (Ukrainian, HudBadgeServerConnected) => "СЕРВЕР ПІДКЛЮЧЕНО",
        (Ukrainian, HudBadgeHighPing) => "ВИСОКИЙ ПІНГ",
        (Ukrainian, HudStatusInGame) => "У грі",
        (Ukrainian, HudClickToDismiss) => "Натисніть, щоб закрити",
        (Ukrainian, HudClickHudToDismiss) => "Натисніть HUD, щоб закрити",
        (Ukrainian, LangSectionTitle) => "Мова та синхронізація з Windows",
        (Ukrainian, LangAutoSyncCheck) => "Автоматично використовувати мову Windows",
        (Ukrainian, LangChooseLabel) => "Вибрати мову:",

        // ==================== THAI (ไทย) ====================
        (Thai, TabDashboard) => "หน้าหลัก",
        (Thai, TabPerformance) => "ประสิทธิภาพ",
        (Thai, TabModsAudio) => "ม็อดและเสียง",
        (Thai, TabThemes) => "ธีม",
        (Thai, TabSocialProfiles) => "โซเชียลและโปรไฟล์",
        (Thai, TabSetupMaintenance) => "ติดตั้งและบำรุงรักษา",
        (Thai, TabSettingsAbout) => "การตั้งค่าและเกี่ยวกับ",
        (Thai, LaunchRobloxClient) => "เปิด Roblox",
        (Thai, LaunchSafeMode) => "เปิดในเซฟโหมด",
        (Thai, LaunchRobloxStudio) => "เปิด Roblox Studio",
        (Thai, HudBadgeServerConnected) => "เชื่อมต่อเซิร์ฟเวอร์แล้ว",
        (Thai, HudBadgeHighPing) => "ปิงสูง",
        (Thai, HudStatusInGame) => "กำลังเล่น",
        (Thai, HudClickToDismiss) => "คลิกเพื่อปิด",
        (Thai, HudClickHudToDismiss) => "คลิก HUD เพื่อปิด",
        (Thai, LangSectionTitle) => "ภาษาและการซิงค์กับ Windows",
        (Thai, LangAutoSyncCheck) => "ปรับภาษาตาม Windows อัตโนมัติ",
        (Thai, LangChooseLabel) => "เลือกภาษา:",

        // ==================== ARABIC (العربية) ====================
        (Arabic, TabDashboard) => "الرئيسية",
        (Arabic, TabPerformance) => "الأداء",
        (Arabic, TabModsAudio) => "التعديلات والصوت",
        (Arabic, TabThemes) => "المظاهر",
        (Arabic, TabSocialProfiles) => "التواصل والملفات",
        (Arabic, TabSetupMaintenance) => "التثبيت والصيانة",
        (Arabic, TabSettingsAbout) => "الإعدادات وحول",
        (Arabic, LaunchRobloxClient) => "تشغيل Roblox",
        (Arabic, LaunchSafeMode) => "التشغيل بالوضع الآمن",
        (Arabic, LaunchRobloxStudio) => "تشغيل Roblox Studio",
        (Arabic, HudBadgeServerConnected) => "تم الاتصال بالخادم",
        (Arabic, HudBadgeHighPing) => "بينغ مرتفع",
        (Arabic, HudStatusInGame) => "في اللعبة",
        (Arabic, HudClickToDismiss) => "انقر للإغلاق",
        (Arabic, HudClickHudToDismiss) => "انقر على الإشعار للإغلاق",
        (Arabic, LangSectionTitle) => "اللغة والمزامنة التلقائية مع Windows",
        (Arabic, LangAutoSyncCheck) => "مطابقة لغة Windows تلقائياً",
        (Arabic, LangChooseLabel) => "اختر اللغة:",

        // ==================== HINDI (हिन्दी) ====================
        (Hindi, TabDashboard) => "डैशबोर्ड",
        (Hindi, TabPerformance) => "प्रदर्शन",
        (Hindi, TabModsAudio) => "मॉड्स और ऑडियो",
        (Hindi, TabThemes) => "थीम्स",
        (Hindi, TabSocialProfiles) => "सोशल और प्रोफ़ाइल",
        (Hindi, TabSetupMaintenance) => "सेटअप और रखरखाव",
        (Hindi, TabSettingsAbout) => "सेटिंग्स और परिचय",
        (Hindi, LaunchRobloxClient) => "Roblox शुरू करें",
        (Hindi, LaunchSafeMode) => "सेफ़ मोड में शुरू करें",
        (Hindi, LaunchRobloxStudio) => "Roblox Studio शुरू करें",
        (Hindi, HudBadgeServerConnected) => "सर्वर कनेक्टेड",
        (Hindi, HudBadgeHighPing) => "उच्च पिंग",
        (Hindi, HudStatusInGame) => "गेम में",
        (Hindi, HudClickToDismiss) => "बंद करने के लिए क्लिक करें",
        (Hindi, HudClickHudToDismiss) => "बंद करने के लिए HUD क्लिक करें",
        (Hindi, LangSectionTitle) => "भाषा और Windows ऑटो-सिंक",
        (Hindi, LangAutoSyncCheck) => "Windows भाषा के साथ अपने आप सिंक करें",
        (Hindi, LangChooseLabel) => "भाषा चुनें:",

        // Fallback to English for any minor untranslated secondary phrase
        (_, k) => tr(English, k),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_language_list_is_fairly_alphabetical_with_hmong_not_first() {
        let all = AppLanguage::all();
        assert_eq!(all.len(), 22);
        for pair in all.windows(2) {
            assert!(
                pair[0].english_name() < pair[1].english_name(),
                "Language list must be strictly alphabetical: {} vs {}",
                pair[0].english_name(),
                pair[1].english_name()
            );
        }
        assert_ne!(all[0], AppLanguage::Hmong, "Hmong must not be placed first");
        let hmong_pos = all
            .iter()
            .position(|&l| l == AppLanguage::Hmong)
            .expect("Hmong must be present");
        assert!(hmong_pos > 0 && hmong_pos < all.len() - 1);
    }

    #[test]
    fn test_windows_bcp47_locale_detection_maps_all_supported_languages() {
        assert_eq!(AppLanguage::from_windows_locale_tag("en-US"), AppLanguage::English);
        assert_eq!(AppLanguage::from_windows_locale_tag("hmn"), AppLanguage::Hmong);
        assert_eq!(AppLanguage::from_windows_locale_tag("mww-US"), AppLanguage::Hmong);
        assert_eq!(AppLanguage::from_windows_locale_tag("hnj-LA"), AppLanguage::Hmong);
        assert_eq!(AppLanguage::from_windows_locale_tag("ja-JP"), AppLanguage::Japanese);
        assert_eq!(AppLanguage::from_windows_locale_tag("ko-KR"), AppLanguage::Korean);
        assert_eq!(AppLanguage::from_windows_locale_tag("zh-CN"), AppLanguage::ChineseSimplified);
        assert_eq!(AppLanguage::from_windows_locale_tag("zh-TW"), AppLanguage::ChineseTraditional);
        assert_eq!(AppLanguage::from_windows_locale_tag("zh-HK"), AppLanguage::ChineseTraditional);
        assert_eq!(AppLanguage::from_windows_locale_tag("es-MX"), AppLanguage::Spanish);
        assert_eq!(AppLanguage::from_windows_locale_tag("fr-FR"), AppLanguage::French);
        assert_eq!(AppLanguage::from_windows_locale_tag("de-DE"), AppLanguage::German);
        assert_eq!(AppLanguage::from_windows_locale_tag("pt-BR"), AppLanguage::Portuguese);
        assert_eq!(AppLanguage::from_windows_locale_tag("fil-PH"), AppLanguage::Filipino);
        assert_eq!(AppLanguage::from_windows_locale_tag("tl-PH"), AppLanguage::Filipino);
        assert_eq!(AppLanguage::from_windows_locale_tag("vi-VN"), AppLanguage::Vietnamese);
        assert_eq!(AppLanguage::from_windows_locale_tag("ar-SA"), AppLanguage::Arabic);
        assert_eq!(AppLanguage::from_windows_locale_tag("hi-IN"), AppLanguage::Hindi);
        assert_eq!(AppLanguage::from_windows_locale_tag("th-TH"), AppLanguage::Thai);
        assert_eq!(AppLanguage::from_windows_locale_tag("ru-RU"), AppLanguage::Russian);
        assert_eq!(AppLanguage::from_windows_locale_tag("uk-UA"), AppLanguage::Ukrainian);
        assert_eq!(AppLanguage::from_windows_locale_tag("xx-UNKNOWN"), AppLanguage::English);
    }

    #[test]
    fn test_all_languages_return_non_empty_core_translations() {
        for &lang in AppLanguage::all() {
            assert!(!tr(lang, UiKey::TabDashboard).is_empty());
            assert!(!tr(lang, UiKey::LaunchRobloxClient).is_empty());
            assert!(!tr(lang, UiKey::HudBadgeServerConnected).is_empty());
            assert!(!tr(lang, UiKey::LangAutoSyncCheck).is_empty());
        }
        assert_eq!(tr(AppLanguage::Hmong, UiKey::TabDashboard), "Tsev Pib");
        assert_eq!(
            tr(AppLanguage::Hmong, UiKey::HudBadgeServerConnected),
            "TXUAS RAU SERVER LAWM"
        );
    }
}
