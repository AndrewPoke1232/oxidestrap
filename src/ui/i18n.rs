use serde::de::DeserializeSeed;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const LOCALES_PACK_ZST: &[u8] = include_bytes!("../../assets/locales_pack.zst");
const WINDOWS_LANG_CACHE_TTL: Duration = Duration::from_secs(5);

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
    pub const COUNT: usize = 22;

    /// All 22 supported languages sorted fairly A-Z by English name.
    pub const ALL: [AppLanguage; Self::COUNT] = [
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

    pub const fn as_index(self) -> usize {
        match self {
            Self::Arabic => 0,
            Self::ChineseSimplified => 1,
            Self::ChineseTraditional => 2,
            Self::Dutch => 3,
            Self::English => 4,
            Self::Filipino => 5,
            Self::French => 6,
            Self::German => 7,
            Self::Hindi => 8,
            Self::Hmong => 9,
            Self::Indonesian => 10,
            Self::Italian => 11,
            Self::Japanese => 12,
            Self::Korean => 13,
            Self::Polish => 14,
            Self::Portuguese => 15,
            Self::Russian => 16,
            Self::Spanish => 17,
            Self::Thai => 18,
            Self::Turkish => 19,
            Self::Ukrainian => 20,
            Self::Vietnamese => 21,
        }
    }

    /// Canonical language code key used inside `assets/locales_pack.zst`.
    pub const fn pack_code(self) -> &'static str {
        match self {
            Self::Arabic => "ar",
            Self::ChineseSimplified => "zh-CN",
            Self::ChineseTraditional => "zh-TW",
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
            Self::Arabic => "\u{0627}\u{0644}\u{0639}\u{0631}\u{0628}\u{064A}\u{0629}",
            Self::ChineseSimplified => "\u{7B80}\u{4F53}\u{4E2D}\u{6587}",
            Self::ChineseTraditional => "\u{7E41}\u{9AD4}\u{4E2D}\u{6587}",
            Self::Dutch => "Nederlands",
            Self::English => "English",
            Self::Filipino => "Filipino",
            Self::French => "Fran\u{00E7}ais",
            Self::German => "Deutsch",
            Self::Hindi => "\u{0939}\u{093F}\u{0928}\u{094D}\u{0926}\u{0940}",
            Self::Hmong => "Hmoob",
            Self::Indonesian => "Bahasa Indonesia",
            Self::Italian => "Italiano",
            Self::Japanese => "\u{65E5}\u{672C}\u{8A9E}",
            Self::Korean => "\u{D55C}\u{AD6D}\u{C5B4}",
            Self::Polish => "Polski",
            Self::Portuguese => "Portugu\u{00EA}s",
            Self::Russian => "\u{0420}\u{0443}\u{0441}\u{0441}\u{043A}\u{0438}\u{0439}",
            Self::Spanish => "Espa\u{00F1}ol",
            Self::Thai => "\u{0E44}\u{0E17}\u{0E22}",
            Self::Turkish => "T\u{00FC}rk\u{00E7}e",
            Self::Ukrainian => "\u{0423}\u{043A}\u{0440}\u{0430}\u{0457}\u{043D}\u{0441}\u{044C}\u{043A}\u{0430}",
            Self::Vietnamese => "Ti\u{1EBF}ng Vi\u{1EC7}t",
        }
    }

    /// Plain display label for dropdown selectors (e.g., `"Hmong (Hmoob)"` or `"English"`).
    /// Shapes Arabic native script into connected visual RTL glyphs for `egui`.
    pub fn display_label(self) -> String {
        let en = self.english_name();
        let nat = self.native_name();
        if en == nat {
            en.to_string()
        } else if self == Self::Arabic {
            format!("{} ({})", en, shape_arabic_for_egui(nat))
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
        !matches!(
            self,
            Self::English | Self::Dutch | Self::Filipino | Self::Hmong | Self::Indonesian
        )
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
            "id" | "in" => Self::Indonesian,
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

fn query_windows_language_uncached() -> (String, AppLanguage) {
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
            fn GetUserDefaultLocaleName(lp_locale_name: *mut u16, cch_locale_name: i32) -> i32;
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
}

static FAST_LANG_EPOCH: OnceLock<Instant> = OnceLock::new();
static FAST_LANG_IDX: AtomicU8 = AtomicU8::new(u8::MAX);
static FAST_LANG_TS_MS: AtomicU64 = AtomicU64::new(0);

fn fast_clock_ms() -> u64 {
    let epoch = FAST_LANG_EPOCH.get_or_init(Instant::now);
    Instant::now()
        .saturating_duration_since(*epoch)
        .as_millis()
        .min((u64::MAX - 1) as u128) as u64
        + 1
}

fn update_fast_windows_lang_cache(lang: AppLanguage) {
    let now_ms = fast_clock_ms();
    FAST_LANG_IDX.store(lang.as_index() as u8, Ordering::Relaxed);
    FAST_LANG_TS_MS.store(now_ms, Ordering::Release);
}

/// Detects the current Windows User UI / Display Language (BCP-47 tag + mapped `AppLanguage`)
/// using native Win32 APIs (`GetUserDefaultUILanguage` / `LCIDToLocaleName` / `GetUserDefaultLocaleName`),
/// refreshed on a lightweight 5-second TTL so OS display language changes take effect live without restarting.
pub fn detect_windows_language() -> (String, AppLanguage) {
    static CACHE: Mutex<Option<(Instant, String, AppLanguage)>> = Mutex::new(None);
    if let Ok(guard) = CACHE.lock() {
        if let Some((checked_at, ref tag, lang)) = *guard {
            if checked_at.elapsed() < WINDOWS_LANG_CACHE_TTL {
                if FAST_LANG_TS_MS.load(Ordering::Acquire) == 0 {
                    update_fast_windows_lang_cache(lang);
                }
                return (tag.clone(), lang);
            }
        }
    }
    let fresh = query_windows_language_uncached();
    update_fast_windows_lang_cache(fresh.1);
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((Instant::now(), fresh.0.clone(), fresh.1));
    }
    fresh
}

/// Lock-free, zero-allocation cached lookup for `effective_language` (called 150-240x/sec).
fn detect_windows_language_fast() -> AppLanguage {
    let ts_ms = FAST_LANG_TS_MS.load(Ordering::Acquire);
    if ts_ms != 0 {
        let now_ms = fast_clock_ms();
        if now_ms.saturating_sub(ts_ms) < WINDOWS_LANG_CACHE_TTL.as_millis() as u64 {
            let idx = FAST_LANG_IDX.load(Ordering::Relaxed) as usize;
            if let Some(&lang) = AppLanguage::ALL.get(idx) {
                return lang;
            }
        }
    }
    detect_windows_language().1
}

/// Resolves the active display language from `AppConfig`:
/// - When `auto_sync_windows_language` is `true` (default), automatically syncs with Windows' display language.
/// - When `auto_sync_windows_language` is `false`, uses the user's manually chosen `ui_language`.
pub fn effective_language(cfg: &crate::config::AppConfig) -> AppLanguage {
    if cfg.auto_sync_windows_language {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return AppLanguage::English;
        }
        detect_windows_language_fast()
    } else {
        cfg.ui_language
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

impl UiKey {
    pub const COUNT: usize = 78;

    pub const ALL: [UiKey; Self::COUNT] = [
        Self::TabDashboard,
        Self::TabPerformance,
        Self::TabFastFlags,
        Self::TabModsAudio,
        Self::TabThemes,
        Self::TabSocialProfiles,
        Self::TabSetupMaintenance,
        Self::TabSettingsAbout,
        Self::TabDevConsole,
        Self::LaunchRobloxClient,
        Self::LaunchSafeMode,
        Self::LaunchRobloxStudio,
        Self::HudBadgeServerConnected,
        Self::HudBadgeUpdateAvailable,
        Self::HudBadgeSystemAlert,
        Self::HudBadgeHighPing,
        Self::HudStatusInGame,
        Self::HudStatusUpdate,
        Self::HudStatusActive,
        Self::HudServerIpLabel,
        Self::HudGlobalEdge,
        Self::HudClickToDismiss,
        Self::HudClickHudToDismiss,
        Self::MapStyleWorldGlobe,
        Self::MapStyleGlobeCloseUp,
        Self::MapStyleCountryStates,
        Self::CornerTopRight,
        Self::CornerTopLeft,
        Self::CornerBottomRight,
        Self::CornerBottomLeft,
        Self::HudLivePreviewTitle,
        Self::HudLivePreviewSubtitle,
        Self::HudSampleServerLabel,
        Self::HudOffPreviewHint,
        Self::HudSettingsTitle,
        Self::HudEnableAlerts,
        Self::HudEnableAlertsDesc,
        Self::HudShowOnScreen,
        Self::HudShowOnScreenDesc,
        Self::HudAlsoWindowsToast,
        Self::HudAlsoWindowsToastDesc,
        Self::HudSectionMap,
        Self::HudShowGlobeCheck,
        Self::HudMapStyleLabel,
        Self::HudMapZoomLabel,
        Self::HudAutoFit,
        Self::HudShowStateBorders,
        Self::HudShowGridLines,
        Self::HudGlowPulseSpeed,
        Self::HudGlowingDotSize,
        Self::HudSectionFlags,
        Self::HudShowFlagsCheck,
        Self::HudUseOfficialCountryNames,
        Self::HudUseOfficialStateNames,
        Self::HudShowCoordinatesCheck,
        Self::HudHideServerIpCheck,
        Self::HudSectionTiming,
        Self::HudScreenCornerLabel,
        Self::HudStayOnScreenLabel,
        Self::HudHighPingLabel,
        Self::HudOffLabel,
        Self::HudPopOutBtn,
        Self::HudTestWindowsBtn,
        Self::HudShowActiveNowBtn,
        Self::HudResetDefaultsBtn,
        Self::LangSectionTitle,
        Self::LangSectionDesc,
        Self::LangAutoSyncCheck,
        Self::LangAutoSyncDesc,
        Self::LangDetectedPrefix,
        Self::LangChooseLabel,
        Self::TrayShowActiveServerHud,
        Self::TrayLaunchRoblox,
        Self::TrayLaunchStudio,
        Self::TrayOpenOxideStrap,
        Self::TrayQuit,
        Self::SplashLaunchingRoblox,
        Self::SplashLaunchingStudio,
    ];

    pub const fn as_index(self) -> usize {
        self as usize
    }

    #[allow(dead_code)]
    pub const fn as_key_name(self) -> &'static str {
        match self {
            Self::TabDashboard => "TabDashboard",
            Self::TabPerformance => "TabPerformance",
            Self::TabFastFlags => "TabFastFlags",
            Self::TabModsAudio => "TabModsAudio",
            Self::TabThemes => "TabThemes",
            Self::TabSocialProfiles => "TabSocialProfiles",
            Self::TabSetupMaintenance => "TabSetupMaintenance",
            Self::TabSettingsAbout => "TabSettingsAbout",
            Self::TabDevConsole => "TabDevConsole",
            Self::LaunchRobloxClient => "LaunchRobloxClient",
            Self::LaunchSafeMode => "LaunchSafeMode",
            Self::LaunchRobloxStudio => "LaunchRobloxStudio",
            Self::HudBadgeServerConnected => "HudBadgeServerConnected",
            Self::HudBadgeUpdateAvailable => "HudBadgeUpdateAvailable",
            Self::HudBadgeSystemAlert => "HudBadgeSystemAlert",
            Self::HudBadgeHighPing => "HudBadgeHighPing",
            Self::HudStatusInGame => "HudStatusInGame",
            Self::HudStatusUpdate => "HudStatusUpdate",
            Self::HudStatusActive => "HudStatusActive",
            Self::HudServerIpLabel => "HudServerIpLabel",
            Self::HudGlobalEdge => "HudGlobalEdge",
            Self::HudClickToDismiss => "HudClickToDismiss",
            Self::HudClickHudToDismiss => "HudClickHudToDismiss",
            Self::MapStyleWorldGlobe => "MapStyleWorldGlobe",
            Self::MapStyleGlobeCloseUp => "MapStyleGlobeCloseUp",
            Self::MapStyleCountryStates => "MapStyleCountryStates",
            Self::CornerTopRight => "CornerTopRight",
            Self::CornerTopLeft => "CornerTopLeft",
            Self::CornerBottomRight => "CornerBottomRight",
            Self::CornerBottomLeft => "CornerBottomLeft",
            Self::HudLivePreviewTitle => "HudLivePreviewTitle",
            Self::HudLivePreviewSubtitle => "HudLivePreviewSubtitle",
            Self::HudSampleServerLabel => "HudSampleServerLabel",
            Self::HudOffPreviewHint => "HudOffPreviewHint",
            Self::HudSettingsTitle => "HudSettingsTitle",
            Self::HudEnableAlerts => "HudEnableAlerts",
            Self::HudEnableAlertsDesc => "HudEnableAlertsDesc",
            Self::HudShowOnScreen => "HudShowOnScreen",
            Self::HudShowOnScreenDesc => "HudShowOnScreenDesc",
            Self::HudAlsoWindowsToast => "HudAlsoWindowsToast",
            Self::HudAlsoWindowsToastDesc => "HudAlsoWindowsToastDesc",
            Self::HudSectionMap => "HudSectionMap",
            Self::HudShowGlobeCheck => "HudShowGlobeCheck",
            Self::HudMapStyleLabel => "HudMapStyleLabel",
            Self::HudMapZoomLabel => "HudMapZoomLabel",
            Self::HudAutoFit => "HudAutoFit",
            Self::HudShowStateBorders => "HudShowStateBorders",
            Self::HudShowGridLines => "HudShowGridLines",
            Self::HudGlowPulseSpeed => "HudGlowPulseSpeed",
            Self::HudGlowingDotSize => "HudGlowingDotSize",
            Self::HudSectionFlags => "HudSectionFlags",
            Self::HudShowFlagsCheck => "HudShowFlagsCheck",
            Self::HudUseOfficialCountryNames => "HudUseOfficialCountryNames",
            Self::HudUseOfficialStateNames => "HudUseOfficialStateNames",
            Self::HudShowCoordinatesCheck => "HudShowCoordinatesCheck",
            Self::HudHideServerIpCheck => "HudHideServerIpCheck",
            Self::HudSectionTiming => "HudSectionTiming",
            Self::HudScreenCornerLabel => "HudScreenCornerLabel",
            Self::HudStayOnScreenLabel => "HudStayOnScreenLabel",
            Self::HudHighPingLabel => "HudHighPingLabel",
            Self::HudOffLabel => "HudOffLabel",
            Self::HudPopOutBtn => "HudPopOutBtn",
            Self::HudTestWindowsBtn => "HudTestWindowsBtn",
            Self::HudShowActiveNowBtn => "HudShowActiveNowBtn",
            Self::HudResetDefaultsBtn => "HudResetDefaultsBtn",
            Self::LangSectionTitle => "LangSectionTitle",
            Self::LangSectionDesc => "LangSectionDesc",
            Self::LangAutoSyncCheck => "LangAutoSyncCheck",
            Self::LangAutoSyncDesc => "LangAutoSyncDesc",
            Self::LangDetectedPrefix => "LangDetectedPrefix",
            Self::LangChooseLabel => "LangChooseLabel",
            Self::TrayShowActiveServerHud => "TrayShowActiveServerHud",
            Self::TrayLaunchRoblox => "TrayLaunchRoblox",
            Self::TrayLaunchStudio => "TrayLaunchStudio",
            Self::TrayOpenOxideStrap => "TrayOpenOxideStrap",
            Self::TrayQuit => "TrayQuit",
            Self::SplashLaunchingRoblox => "SplashLaunchingRoblox",
            Self::SplashLaunchingStudio => "SplashLaunchingStudio",
        }
    }

    fn from_key_name(name: &str) -> Option<Self> {
        Some(match name {
            "TabDashboard" => Self::TabDashboard,
            "TabPerformance" => Self::TabPerformance,
            "TabFastFlags" => Self::TabFastFlags,
            "TabModsAudio" => Self::TabModsAudio,
            "TabThemes" => Self::TabThemes,
            "TabSocialProfiles" => Self::TabSocialProfiles,
            "TabSetupMaintenance" => Self::TabSetupMaintenance,
            "TabSettingsAbout" => Self::TabSettingsAbout,
            "TabDevConsole" => Self::TabDevConsole,
            "LaunchRobloxClient" => Self::LaunchRobloxClient,
            "LaunchSafeMode" => Self::LaunchSafeMode,
            "LaunchRobloxStudio" => Self::LaunchRobloxStudio,
            "HudBadgeServerConnected" => Self::HudBadgeServerConnected,
            "HudBadgeUpdateAvailable" => Self::HudBadgeUpdateAvailable,
            "HudBadgeSystemAlert" => Self::HudBadgeSystemAlert,
            "HudBadgeHighPing" => Self::HudBadgeHighPing,
            "HudStatusInGame" => Self::HudStatusInGame,
            "HudStatusUpdate" => Self::HudStatusUpdate,
            "HudStatusActive" => Self::HudStatusActive,
            "HudServerIpLabel" => Self::HudServerIpLabel,
            "HudGlobalEdge" => Self::HudGlobalEdge,
            "HudClickToDismiss" => Self::HudClickToDismiss,
            "HudClickHudToDismiss" => Self::HudClickHudToDismiss,
            "MapStyleWorldGlobe" => Self::MapStyleWorldGlobe,
            "MapStyleGlobeCloseUp" => Self::MapStyleGlobeCloseUp,
            "MapStyleCountryStates" => Self::MapStyleCountryStates,
            "CornerTopRight" => Self::CornerTopRight,
            "CornerTopLeft" => Self::CornerTopLeft,
            "CornerBottomRight" => Self::CornerBottomRight,
            "CornerBottomLeft" => Self::CornerBottomLeft,
            "HudLivePreviewTitle" => Self::HudLivePreviewTitle,
            "HudLivePreviewSubtitle" => Self::HudLivePreviewSubtitle,
            "HudSampleServerLabel" => Self::HudSampleServerLabel,
            "HudOffPreviewHint" => Self::HudOffPreviewHint,
            "HudSettingsTitle" => Self::HudSettingsTitle,
            "HudEnableAlerts" => Self::HudEnableAlerts,
            "HudEnableAlertsDesc" => Self::HudEnableAlertsDesc,
            "HudShowOnScreen" => Self::HudShowOnScreen,
            "HudShowOnScreenDesc" => Self::HudShowOnScreenDesc,
            "HudAlsoWindowsToast" => Self::HudAlsoWindowsToast,
            "HudAlsoWindowsToastDesc" => Self::HudAlsoWindowsToastDesc,
            "HudSectionMap" => Self::HudSectionMap,
            "HudShowGlobeCheck" => Self::HudShowGlobeCheck,
            "HudMapStyleLabel" => Self::HudMapStyleLabel,
            "HudMapZoomLabel" => Self::HudMapZoomLabel,
            "HudAutoFit" => Self::HudAutoFit,
            "HudShowStateBorders" => Self::HudShowStateBorders,
            "HudShowGridLines" => Self::HudShowGridLines,
            "HudGlowPulseSpeed" => Self::HudGlowPulseSpeed,
            "HudGlowingDotSize" => Self::HudGlowingDotSize,
            "HudSectionFlags" => Self::HudSectionFlags,
            "HudShowFlagsCheck" => Self::HudShowFlagsCheck,
            "HudUseOfficialCountryNames" => Self::HudUseOfficialCountryNames,
            "HudUseOfficialStateNames" => Self::HudUseOfficialStateNames,
            "HudShowCoordinatesCheck" => Self::HudShowCoordinatesCheck,
            "HudHideServerIpCheck" => Self::HudHideServerIpCheck,
            "HudSectionTiming" => Self::HudSectionTiming,
            "HudScreenCornerLabel" => Self::HudScreenCornerLabel,
            "HudStayOnScreenLabel" => Self::HudStayOnScreenLabel,
            "HudHighPingLabel" => Self::HudHighPingLabel,
            "HudOffLabel" => Self::HudOffLabel,
            "HudPopOutBtn" => Self::HudPopOutBtn,
            "HudTestWindowsBtn" => Self::HudTestWindowsBtn,
            "HudShowActiveNowBtn" => Self::HudShowActiveNowBtn,
            "HudResetDefaultsBtn" => Self::HudResetDefaultsBtn,
            "LangSectionTitle" => Self::LangSectionTitle,
            "LangSectionDesc" => Self::LangSectionDesc,
            "LangAutoSyncCheck" => Self::LangAutoSyncCheck,
            "LangAutoSyncDesc" => Self::LangAutoSyncDesc,
            "LangDetectedPrefix" => Self::LangDetectedPrefix,
            "LangChooseLabel" => Self::LangChooseLabel,
            "TrayShowActiveServerHud" => Self::TrayShowActiveServerHud,
            "TrayLaunchRoblox" => Self::TrayLaunchRoblox,
            "TrayLaunchStudio" => Self::TrayLaunchStudio,
            "TrayOpenOxideStrap" => Self::TrayOpenOxideStrap,
            "TrayQuit" => Self::TrayQuit,
            "SplashLaunchingRoblox" => Self::SplashLaunchingRoblox,
            "SplashLaunchingStudio" => Self::SplashLaunchingStudio,
            _ => return None,
        })
    }
}

/// Zero-allocation compile-time English lookup table matching `assets/locales_pack.zst` `ui_keys["en"]` 1:1.
const fn english_ui_key(key: UiKey) -> &'static str {
    match key {
        UiKey::TabDashboard => "Dashboard",
        UiKey::TabPerformance => "Performance",
        UiKey::TabFastFlags => "Performance & FastFlags",
        UiKey::TabModsAudio => "Mods & Assets",
        UiKey::TabThemes => "Themes",
        UiKey::TabSocialProfiles => "Social & Profiles",
        UiKey::TabSetupMaintenance => "Setup & Maintenance",
        UiKey::TabSettingsAbout => "Settings & About",
        UiKey::TabDevConsole => "Console & Crashes",
        UiKey::LaunchRobloxClient => "Launch Roblox Client",
        UiKey::LaunchSafeMode => "Launch in Safe Mode",
        UiKey::LaunchRobloxStudio => "Launch Roblox Studio",
        UiKey::HudBadgeServerConnected => "SERVER CONNECTED",
        UiKey::HudBadgeUpdateAvailable => "UPDATE AVAILABLE",
        UiKey::HudBadgeSystemAlert => "SYSTEM ALERT",
        UiKey::HudBadgeHighPing => "HIGH PING",
        UiKey::HudStatusInGame => "In Game",
        UiKey::HudStatusUpdate => "Update",
        UiKey::HudStatusActive => "Active",
        UiKey::HudServerIpLabel => "Server IP:",
        UiKey::HudGlobalEdge => "Global Edge",
        UiKey::HudClickToDismiss => "Click to Dismiss",
        UiKey::HudClickHudToDismiss => "Click HUD to Dismiss",
        UiKey::MapStyleWorldGlobe => "World Globe",
        UiKey::MapStyleGlobeCloseUp => "Globe Close-Up",
        UiKey::MapStyleCountryStates => "Country & States",
        UiKey::CornerTopRight => "Top-Right",
        UiKey::CornerTopLeft => "Top-Left",
        UiKey::CornerBottomRight => "Bottom-Right",
        UiKey::CornerBottomLeft => "Bottom-Left",
        UiKey::HudLivePreviewTitle => "Live Server HUD Preview",
        UiKey::HudLivePreviewSubtitle => "Updates automatically as you change settings below",
        UiKey::HudSampleServerLabel => "Sample Server:",
        UiKey::HudOffPreviewHint => "On-screen Server HUD is currently turned off below; this preview shows how it will look when turned on.",
        UiKey::HudSettingsTitle => "Server HUD & Alert Settings",
        UiKey::HudEnableAlerts => "Turn On Server Location & Ping Alerts",
        UiKey::HudEnableAlertsDesc => "Shows your Roblox game server's country, state/province, city, IP, and ping every time you join a server.",
        UiKey::HudShowOnScreen => "Show On-Screen Server HUD (Works Over Fullscreen Roblox)",
        UiKey::HudShowOnScreenDesc => "Shows the popup card above without taking focus from Roblox. Hover over it to pause the timer, or click it to close it early.",
        UiKey::HudAlsoWindowsToast => "Also Send a Standard Windows Desktop Notification",
        UiKey::HudAlsoWindowsToastDesc => "Sends a normal Windows 10/11 desktop notification to your Action Center.",
        UiKey::HudSectionMap => "Map & Globe Customization",
        UiKey::HudShowGlobeCheck => "Show Globe / Map on the Left Side of the HUD",
        UiKey::HudMapStyleLabel => "Map Style:",
        UiKey::HudMapZoomLabel => "Map Zoom:",
        UiKey::HudAutoFit => "Auto-Fit",
        UiKey::HudShowStateBorders => "Show State & Province Borders",
        UiKey::HudShowGridLines => "Show Globe Grid Lines",
        UiKey::HudGlowPulseSpeed => "Glow Pulse Speed:",
        UiKey::HudGlowingDotSize => "Glowing Dot Size:",
        UiKey::HudSectionFlags => "Flags, Names & Privacy",
        UiKey::HudShowFlagsCheck => "Show Country & State/Province Flags (Original Proportions)",
        UiKey::HudUseOfficialCountryNames => "Use Official National Names (e.g., United States of America)",
        UiKey::HudUseOfficialStateNames => "Use Official State & Province Names (e.g., State of California)",
        UiKey::HudShowCoordinatesCheck => "Show Map Coordinates (Latitude & Longitude)",
        UiKey::HudHideServerIpCheck => "Hide My Server IP Address (Streamer Privacy Mode)",
        UiKey::HudSectionTiming => "Screen Position, Timing & High-Ping Warning",
        UiKey::HudScreenCornerLabel => "Screen Corner:",
        UiKey::HudStayOnScreenLabel => "Stay On Screen For:",
        UiKey::HudHighPingLabel => "Turn Red for High Ping Above:",
        UiKey::HudOffLabel => "Off",
        UiKey::HudPopOutBtn => "Pop Out On Screen",
        UiKey::HudTestWindowsBtn => "Test Windows Notification",
        UiKey::HudShowActiveNowBtn => "Show Active Server Now (Ctrl+Shift+H)",
        UiKey::HudResetDefaultsBtn => "Reset HUD to Defaults",
        UiKey::LangSectionTitle => "Language & Windows Auto-Sync",
        UiKey::LangSectionDesc => "Change OxideStrap's display language or automatically match your Windows display language.",
        UiKey::LangAutoSyncCheck => "Automatically Match My Windows Language",
        UiKey::LangAutoSyncDesc => "Detects your Windows display language and updates OxideStrap automatically.",
        UiKey::LangDetectedPrefix => "Detected Windows Language:",
        UiKey::LangChooseLabel => "Choose Language:",
        UiKey::TrayShowActiveServerHud => "Show Active Server HUD",
        UiKey::TrayLaunchRoblox => "Launch Roblox",
        UiKey::TrayLaunchStudio => "Launch Roblox Studio",
        UiKey::TrayOpenOxideStrap => "Open OxideStrap",
        UiKey::TrayQuit => "Quit Tray Companion",
        UiKey::SplashLaunchingRoblox => "Launching Roblox Client...",
        UiKey::SplashLaunchingStudio => "Launching Roblox Studio...",
    }
}

// ============================================================================
// ZERO-DEPENDENCY ARABIC CONTEXTUAL SHAPER + VISUAL RTL PASS FOR EGUI 0.29
// ============================================================================

fn is_arabic_codepoint(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
    )
}

fn is_arabic_transparent_mark(ch: char) -> bool {
    matches!(ch as u32, 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED)
}

/// Unicode Arabic Presentation Forms-B table: `(isolated, final, initial, medial)`.
fn arabic_presentation_forms(ch: char) -> Option<(char, Option<char>, Option<char>, Option<char>)> {
    Some(match ch {
        '\u{0621}' => ('\u{FE80}', None, None, None),
        '\u{0622}' => ('\u{FE81}', Some('\u{FE82}'), None, None),
        '\u{0623}' => ('\u{FE83}', Some('\u{FE84}'), None, None),
        '\u{0624}' => ('\u{FE85}', Some('\u{FE86}'), None, None),
        '\u{0625}' => ('\u{FE87}', Some('\u{FE88}'), None, None),
        '\u{0626}' => ('\u{FE89}', Some('\u{FE8A}'), Some('\u{FE8B}'), Some('\u{FE8C}')),
        '\u{0627}' => ('\u{FE8D}', Some('\u{FE8E}'), None, None),
        '\u{0628}' => ('\u{FE8F}', Some('\u{FE90}'), Some('\u{FE91}'), Some('\u{FE92}')),
        '\u{0629}' => ('\u{FE93}', Some('\u{FE94}'), None, None),
        '\u{062A}' => ('\u{FE95}', Some('\u{FE96}'), Some('\u{FE97}'), Some('\u{FE98}')),
        '\u{062B}' => ('\u{FE99}', Some('\u{FE9A}'), Some('\u{FE9B}'), Some('\u{FE9C}')),
        '\u{062C}' => ('\u{FE9D}', Some('\u{FE9E}'), Some('\u{FE9F}'), Some('\u{FEA0}')),
        '\u{062D}' => ('\u{FEA1}', Some('\u{FEA2}'), Some('\u{FEA3}'), Some('\u{FEA4}')),
        '\u{062E}' => ('\u{FEA5}', Some('\u{FEA6}'), Some('\u{FEA7}'), Some('\u{FEA8}')),
        '\u{062F}' => ('\u{FEA9}', Some('\u{FEAA}'), None, None),
        '\u{0630}' => ('\u{FEAB}', Some('\u{FEAC}'), None, None),
        '\u{0631}' => ('\u{FEAD}', Some('\u{FEAE}'), None, None),
        '\u{0632}' => ('\u{FEAF}', Some('\u{FEB0}'), None, None),
        '\u{0633}' => ('\u{FEB1}', Some('\u{FEB2}'), Some('\u{FEB3}'), Some('\u{FEB4}')),
        '\u{0634}' => ('\u{FEB5}', Some('\u{FEB6}'), Some('\u{FEB7}'), Some('\u{FEB8}')),
        '\u{0635}' => ('\u{FEB9}', Some('\u{FEBA}'), Some('\u{FEBB}'), Some('\u{FEBC}')),
        '\u{0636}' => ('\u{FEBD}', Some('\u{FEBE}'), Some('\u{FEBF}'), Some('\u{FEC0}')),
        '\u{0637}' => ('\u{FEC1}', Some('\u{FEC2}'), Some('\u{FEC3}'), Some('\u{FEC4}')),
        '\u{0638}' => ('\u{FEC5}', Some('\u{FEC6}'), Some('\u{FEC7}'), Some('\u{FEC8}')),
        '\u{0639}' => ('\u{FEC9}', Some('\u{FECA}'), Some('\u{FECB}'), Some('\u{FECC}')),
        '\u{063A}' => ('\u{FECD}', Some('\u{FECE}'), Some('\u{FECF}'), Some('\u{FED0}')),
        '\u{0640}' => ('\u{0640}', Some('\u{0640}'), Some('\u{0640}'), Some('\u{0640}')),
        '\u{0641}' => ('\u{FED1}', Some('\u{FED2}'), Some('\u{FED3}'), Some('\u{FED4}')),
        '\u{0642}' => ('\u{FED5}', Some('\u{FED6}'), Some('\u{FED7}'), Some('\u{FED8}')),
        '\u{0643}' => ('\u{FED9}', Some('\u{FEDA}'), Some('\u{FEDB}'), Some('\u{FEDC}')),
        '\u{0644}' => ('\u{FEDD}', Some('\u{FEDE}'), Some('\u{FEDF}'), Some('\u{FEE0}')),
        '\u{0645}' => ('\u{FEE1}', Some('\u{FEE2}'), Some('\u{FEE3}'), Some('\u{FEE4}')),
        '\u{0646}' => ('\u{FEE5}', Some('\u{FEE6}'), Some('\u{FEE7}'), Some('\u{FEE8}')),
        '\u{0647}' => ('\u{FEE9}', Some('\u{FEEA}'), Some('\u{FEEB}'), Some('\u{FEEC}')),
        '\u{0648}' => ('\u{FEED}', Some('\u{FEEE}'), None, None),
        '\u{0649}' => ('\u{FEEF}', Some('\u{FEF0}'), None, None),
        '\u{064A}' => ('\u{FEF1}', Some('\u{FEF2}'), Some('\u{FEF3}'), Some('\u{FEF4}')),
        _ => return None,
    })
}

fn lam_alef_ligature(alef: char) -> Option<(char, char)> {
    match alef {
        '\u{0622}' => Some(('\u{FEF5}', '\u{FEF6}')),
        '\u{0623}' => Some(('\u{FEF7}', '\u{FEF8}')),
        '\u{0625}' => Some(('\u{FEF9}', '\u{FEFA}')),
        '\u{0627}' => Some(('\u{FEFB}', '\u{FEFC}')),
        _ => None,
    }
}

fn shape_arabic_contextual(line: &str) -> Vec<char> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0usize;
    let mut prev_joins_next = false;

    while i < chars.len() {
        let ch = chars[i];
        if is_arabic_transparent_mark(ch) {
            out.push(ch);
            i += 1;
            continue;
        }

        // Mandatory Lam-Alef ligatures (U+0644 + U+0627 / U+0623 / U+0625 / U+0622)
        if ch == '\u{0644}' {
            let mut j = i + 1;
            while j < chars.len() && is_arabic_transparent_mark(chars[j]) {
                j += 1;
            }
            if j < chars.len() {
                if let Some((iso_lig, fin_lig)) = lam_alef_ligature(chars[j]) {
                    out.push(if prev_joins_next { fin_lig } else { iso_lig });
                    for &mark in &chars[(i + 1)..j] {
                        out.push(mark);
                    }
                    prev_joins_next = false;
                    i = j + 1;
                    continue;
                }
            }
        }

        if let Some((iso, fin, init, med)) = arabic_presentation_forms(ch) {
            let mut next_idx = i + 1;
            while next_idx < chars.len() && is_arabic_transparent_mark(chars[next_idx]) {
                next_idx += 1;
            }
            let next_joins_prev = next_idx < chars.len()
                && arabic_presentation_forms(chars[next_idx])
                    .is_some_and(|(_, next_fin, _, _)| next_fin.is_some());
            let join_prev = prev_joins_next && fin.is_some();
            let join_next = next_joins_prev && init.is_some();

            let shaped = match (join_prev, join_next) {
                (true, true) => med.or(fin).unwrap_or(iso),
                (true, false) => fin.unwrap_or(iso),
                (false, true) => init.unwrap_or(iso),
                (false, false) => iso,
            };
            out.push(shaped);
            prev_joins_next = init.is_some();
        } else {
            out.push(ch);
            prev_joins_next = false;
        }
        i += 1;
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BidiKind {
    Rtl,
    Ltr,
    Neutral,
}

fn classify_bidi_char(ch: char) -> BidiKind {
    // Arabic-Indic (U+0660..=U+0669) and Extended Arabic-Indic (U+06F0..=U+06F9) digits
    // are read left-to-right per UAX #9 and must never be reversed inside RTL lines.
    if matches!(ch, '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}') {
        BidiKind::Ltr
    } else if is_arabic_codepoint(ch) {
        BidiKind::Rtl
    } else if ch.is_ascii_alphanumeric() || (ch.is_alphabetic() && !is_arabic_codepoint(ch)) {
        BidiKind::Ltr
    } else {
        BidiKind::Neutral
    }
}

fn mirror_paired_bracket(ch: char) -> char {
    match ch {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        _ => ch,
    }
}

fn is_ltr_bridge_neutral(chars: &[char]) -> bool {
    !chars.is_empty()
        && chars
            .iter()
            .all(|&c| !matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '|'))
}

fn reverse_clusters_for_rtl(chars: &[char], mirror_brackets: bool) -> String {
    let mut clusters: Vec<Vec<char>> = Vec::with_capacity(chars.len());
    for &ch in chars {
        if is_arabic_transparent_mark(ch) {
            if let Some(last) = clusters.last_mut() {
                last.push(ch);
                continue;
            }
        }
        let mapped = if mirror_brackets {
            mirror_paired_bracket(ch)
        } else {
            ch
        };
        clusters.push(vec![mapped]);
    }
    let mut out = String::with_capacity(chars.len() * 3);
    for cluster in clusters.into_iter().rev() {
        for ch in cluster {
            out.push(ch);
        }
    }
    out
}

fn reorder_rtl_line_for_egui(shaped: &[char]) -> String {
    let mut runs: Vec<(BidiKind, Vec<char>)> = Vec::new();
    for (idx, &ch) in shaped.iter().enumerate() {
        let kind = if is_arabic_transparent_mark(ch) {
            runs.last().map_or(BidiKind::Rtl, |r| r.0)
        } else if ch == '.'
            && idx + 1 < shaped.len()
            && classify_bidi_char(shaped[idx + 1]) == BidiKind::Ltr
            && (idx == 0 || classify_bidi_char(shaped[idx - 1]) != BidiKind::Rtl)
        {
            // Keep leading dot on file extensions like ".zip" / ".ttf" attached to the LTR token
            BidiKind::Ltr
        } else {
            classify_bidi_char(ch)
        };
        if let Some(last) = runs.last_mut() {
            if last.0 == kind {
                last.1.push(ch);
                continue;
            }
        }
        runs.push((kind, vec![ch]));
    }

    // Merge Neutral connectors between two LTR runs (e.g. "Roblox Studio", "DirectX 11", "240 FPS", "Ctrl+Shift+H", "128.116.1.2")
    let mut merged: Vec<(BidiKind, Vec<char>)> = Vec::with_capacity(runs.len());
    let mut idx = 0usize;
    while idx < runs.len() {
        if runs[idx].0 == BidiKind::Ltr {
            let mut buf = runs[idx].1.clone();
            idx += 1;
            while idx + 1 < runs.len()
                && runs[idx].0 == BidiKind::Neutral
                && runs[idx + 1].0 == BidiKind::Ltr
                && is_ltr_bridge_neutral(&runs[idx].1)
            {
                buf.extend_from_slice(&runs[idx].1);
                buf.extend_from_slice(&runs[idx + 1].1);
                idx += 2;
            }
            merged.push((BidiKind::Ltr, buf));
        } else {
            merged.push(runs[idx].clone());
            idx += 1;
        }
    }

    let mut out = String::with_capacity(shaped.len() * 3);
    for (kind, chars) in merged.into_iter().rev() {
        match kind {
            BidiKind::Ltr => {
                for ch in chars {
                    out.push(ch);
                }
            }
            BidiKind::Rtl => out.push_str(&reverse_clusters_for_rtl(&chars, false)),
            BidiKind::Neutral => out.push_str(&reverse_clusters_for_rtl(&chars, true)),
        }
    }
    out
}

/// Shapes logical Arabic text into Unicode Presentation Forms-B (`U+FE70..U+FEFF`) connected
/// glyphs (including mandatory `Lam-Alef` ligatures) and performs a visual RTL pass for
/// `egui 0.29` while preserving embedded LTR Latin/ASCII runs (`OxideStrap`, `Roblox`, `Vulkan`,
/// `DirectX 11`, `FPS`, shortcuts, IP addresses, and numbers) in normal LTR reading order.
pub fn shape_arabic_for_egui(input: &str) -> String {
    if !input.chars().any(is_arabic_codepoint) {
        return input.to_string();
    }
    let mut lines_out = Vec::new();
    for line in input.split('\n') {
        if !line.chars().any(is_arabic_codepoint) {
            lines_out.push(line.to_string());
        } else {
            let shaped = shape_arabic_contextual(line);
            lines_out.push(reorder_rtl_line_for_egui(&shaped));
        }
    }
    lines_out.join("\n")
}

// ============================================================================
// EMBEDDED ZSTD PER-LANGUAGE LAZY STREAMING CATALOG + ZERO-ALLOC ENGLISH FAST PATH
// ============================================================================

#[cfg(test)]
#[derive(Deserialize)]
struct RawLocalesPack {
    ui_keys: HashMap<String, HashMap<String, String>>,
    phrases: HashMap<String, HashMap<String, String>>,
}

#[cfg(test)]
fn decode_raw_locales_pack() -> Option<RawLocalesPack> {
    let mut raw_bytes = Vec::with_capacity(2_800_000);
    let mut decoder = ruzstd::StreamingDecoder::new(&LOCALES_PACK_ZST[..]).ok()?;
    decoder.read_to_end(&mut raw_bytes).ok()?;
    serde_json::from_slice::<RawLocalesPack>(&raw_bytes).ok()
}

struct SingleLangTable {
    ui_keys: [&'static str; UiKey::COUNT],
    phrases: HashMap<&'static str, &'static str>,
    arabic_phrases_logical: HashMap<&'static str, &'static str>,
}

static LANG_TABLES: [OnceLock<SingleLangTable>; AppLanguage::COUNT] =
    [const { OnceLock::new() }; AppLanguage::COUNT];

fn leak_str(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Borrows unescaped JSON object keys directly from the input slice with zero heap allocations.
struct FastKeyStr<'de>(Cow<'de, str>);

impl<'de> serde::Deserialize<'de> for FastKeyStr<'de> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct FastKeyVisitor;
        impl<'de> serde::de::Visitor<'de> for FastKeyVisitor {
            type Value = FastKeyStr<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON key string")
            }

            fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(FastKeyStr(Cow::Borrowed(v)))
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(FastKeyStr(Cow::Owned(v.to_owned())))
            }

            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(FastKeyStr(Cow::Owned(v)))
            }
        }
        deserializer.deserialize_str(FastKeyVisitor)
    }
}

struct UiKeysMapSeed<'a> {
    lang: AppLanguage,
    out: &'a mut [&'static str; UiKey::COUNT],
}

impl<'de> serde::de::Visitor<'de> for UiKeysMapSeed<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a map of UiKey names to localized strings")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        while let Some(key) = map.next_key::<FastKeyStr<'de>>()? {
            if let Some(ui_key) = UiKey::from_key_name(key.0.as_ref()) {
                let val: String = map.next_value()?;
                if !val.is_empty() {
                    self.out[ui_key.as_index()] = if self.lang == AppLanguage::Arabic {
                        leak_str(shape_arabic_for_egui(&val))
                    } else {
                        leak_str(val)
                    };
                }
            } else {
                let _ = map.next_value::<serde::de::IgnoredAny>()?;
            }
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for UiKeysMapSeed<'_> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_map(self)
    }
}

struct PhrasesMapSeed<'a> {
    lang: AppLanguage,
    phrases: &'a mut HashMap<&'static str, &'static str>,
    arabic_logical: &'a mut HashMap<&'static str, &'static str>,
}

impl<'de> serde::de::Visitor<'de> for PhrasesMapSeed<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a map of English phrases to localized translations")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        if let Some(hint) = map.size_hint() {
            self.phrases.reserve(hint);
            if self.lang == AppLanguage::Arabic {
                self.arabic_logical.reserve(hint);
            }
        }
        while let Some((en_k, tr_v)) = map.next_entry::<String, String>()? {
            if tr_v.is_empty() {
                continue;
            }
            let k_static = leak_str(en_k);
            if self.lang == AppLanguage::Arabic {
                let shaped_static = leak_str(shape_arabic_for_egui(&tr_v));
                let logical_static = leak_str(tr_v);
                self.arabic_logical.insert(k_static, logical_static);
                self.phrases.insert(k_static, shaped_static);
            } else {
                self.phrases.insert(k_static, leak_str(tr_v));
            }
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for PhrasesMapSeed<'_> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_map(self)
    }
}

struct LangSectionSeed<S> {
    target_code: &'static str,
    inner: Option<S>,
}

impl<'de, S> serde::de::Visitor<'de> for LangSectionSeed<S>
where
    S: DeserializeSeed<'de, Value = ()>,
{
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a map of language codes to translation objects")
    }

    fn visit_map<A>(mut self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        while let Some(code) = map.next_key::<FastKeyStr<'de>>()? {
            if code.0.as_ref() == self.target_code {
                if let Some(seed) = self.inner.take() {
                    map.next_value_seed(seed)?;
                    continue;
                }
            }
            let _ = map.next_value::<serde::de::IgnoredAny>()?;
        }
        Ok(())
    }
}

impl<'de, S> DeserializeSeed<'de> for LangSectionSeed<S>
where
    S: DeserializeSeed<'de, Value = ()>,
{
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_map(self)
    }
}

struct SingleLangPackSeed<'a> {
    lang: AppLanguage,
    ui_keys: &'a mut [&'static str; UiKey::COUNT],
    phrases: &'a mut HashMap<&'static str, &'static str>,
    arabic_logical: &'a mut HashMap<&'static str, &'static str>,
}

impl<'de> serde::de::Visitor<'de> for SingleLangPackSeed<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a locales pack root object containing ui_keys and phrases")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        let target_code = self.lang.pack_code();
        while let Some(section) = map.next_key::<FastKeyStr<'de>>()? {
            match section.0.as_ref() {
                "ui_keys" => {
                    map.next_value_seed(LangSectionSeed {
                        target_code,
                        inner: Some(UiKeysMapSeed {
                            lang: self.lang,
                            out: &mut *self.ui_keys,
                        }),
                    })?;
                }
                "phrases" => {
                    map.next_value_seed(LangSectionSeed {
                        target_code,
                        inner: Some(PhrasesMapSeed {
                            lang: self.lang,
                            phrases: &mut *self.phrases,
                            arabic_logical: &mut *self.arabic_logical,
                        }),
                    })?;
                }
                _ => {
                    let _ = map.next_value::<serde::de::IgnoredAny>()?;
                }
            }
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for SingleLangPackSeed<'_> {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_map(self)
    }
}

fn load_single_language(lang: AppLanguage) -> SingleLangTable {
    let mut ui_keys: [&'static str; UiKey::COUNT] =
        std::array::from_fn(|i| english_ui_key(UiKey::ALL[i]));
    let mut phrases: HashMap<&'static str, &'static str> = HashMap::new();
    let mut arabic_phrases_logical: HashMap<&'static str, &'static str> = HashMap::new();

    if lang == AppLanguage::English {
        return SingleLangTable {
            ui_keys,
            phrases,
            arabic_phrases_logical,
        };
    }

    let mut raw_bytes = Vec::with_capacity(2_800_000);
    if let Ok(mut decoder) = ruzstd::StreamingDecoder::new(&LOCALES_PACK_ZST[..]) {
        if decoder.read_to_end(&mut raw_bytes).is_ok() {
            let mut de = serde_json::Deserializer::from_slice(&raw_bytes);
            let _ = SingleLangPackSeed {
                lang,
                ui_keys: &mut ui_keys,
                phrases: &mut phrases,
                arabic_logical: &mut arabic_phrases_logical,
            }
            .deserialize(&mut de);
        }
    }
    drop(raw_bytes);

    SingleLangTable {
        ui_keys,
        phrases,
        arabic_phrases_logical,
    }
}

fn lang_table_in(
    tables: &[OnceLock<SingleLangTable>; AppLanguage::COUNT],
    lang: AppLanguage,
) -> &SingleLangTable {
    tables[lang.as_index()].get_or_init(|| load_single_language(lang))
}

fn lang_table(lang: AppLanguage) -> &'static SingleLangTable {
    LANG_TABLES[lang.as_index()].get_or_init(|| load_single_language(lang))
}

fn tr_in(
    tables: &[OnceLock<SingleLangTable>; AppLanguage::COUNT],
    lang: AppLanguage,
    key: UiKey,
) -> &'static str {
    if lang == AppLanguage::English {
        return english_ui_key(key);
    }
    lang_table_in(tables, lang).ui_keys[key.as_index()]
}

fn tr_str_in(
    tables: &[OnceLock<SingleLangTable>; AppLanguage::COUNT],
    lang: AppLanguage,
    en: &'static str,
) -> &'static str {
    if lang == AppLanguage::English || en.is_empty() {
        return en;
    }
    lang_table_in(tables, lang)
        .phrases
        .get(en)
        .copied()
        .unwrap_or(en)
}

/// Returns the localized UI string for `(lang, key)` in O(1) time with zero allocations.
/// English returns compile-time `&'static str` literals directly with zero decompression/heap RAM;
/// non-English languages lazily stream only their own table on first access.
pub fn tr(lang: AppLanguage, key: UiKey) -> &'static str {
    tr_in(&LANG_TABLES, lang, key)
}

/// Fast O(1) lookup for static English UI literals across all 22 languages.
/// Returns `en` immediately for `AppLanguage::English` or unknown strings without allocating.
#[allow(dead_code)]
pub fn tr_str(lang: AppLanguage, en: &'static str) -> &'static str {
    tr_str_in(&LANG_TABLES, lang, en)
}

fn lookup_logical_phrase(lang: AppLanguage, en: &str) -> Option<&'static str> {
    if lang == AppLanguage::English {
        return None;
    }
    let table = lang_table(lang);
    if lang == AppLanguage::Arabic {
        table.arabic_phrases_logical.get(en).copied()
    } else {
        table.phrases.get(en).copied()
    }
}

fn translate_dynamic_logical(lang: AppLanguage, text: &str) -> Option<String> {
    if let Some(exact) = lookup_logical_phrase(lang, text) {
        return Some(exact.to_string());
    }

    // 1. Bracketed dynamic tags, e.g. "[Pinned: version-abc]", "[Active: Balanced]"
    if text.starts_with('[') && text.ends_with(']') && text.len() > 2 {
        let inner = &text[1..text.len() - 1];
        if let Some(tr_inner) = translate_dynamic_logical(lang, inner) {
            return Some(format!("[{}]", tr_inner));
        }
    }

    // 2. Trailing parenthesized counter/detail, e.g. "Active Game Sessions (3)", "Update available (v1)"
    if text.ends_with(')') {
        if let Some(open_idx) = text.rfind(" (") {
            let base = &text[..open_idx];
            let inner = &text[open_idx + 2..text.len() - 1];
            if let Some(tr_base) = lookup_logical_phrase(lang, base) {
                let inner_out = lookup_logical_phrase(lang, inner)
                    .map(str::to_string)
                    .unwrap_or_else(|| inner.to_string());
                return Some(format!("{} ({})", tr_base, inner_out));
            }
        }
    }

    // 3. Colon-delimited key/value labels, e.g. "Target FPS: 240", "Server Ping: 42 ms",
    //    "Server IP: 128.116.1.2", "Version: 0.7.0", "Status: Registered as Default Launcher"
    if let Some((lhs, rhs)) = text.split_once(": ") {
        let lhs_colon = format!("{}:", lhs);
        if let Some(tr_prefix) =
            lookup_logical_phrase(lang, &lhs_colon).or_else(|| lookup_logical_phrase(lang, lhs))
        {
            let rhs_out = translate_dynamic_logical(lang, rhs).unwrap_or_else(|| rhs.to_string());
            return Some(format!("{} {}", tr_prefix, rhs_out));
        }
    }

    // 4. Common dynamic sentence prefixes ("Detected ...", "Page ...")
    for prefix in ["Detected", "Page"] {
        if let Some(rest) = text.strip_prefix(prefix).and_then(|s| s.strip_prefix(' ')) {
            if let Some(tr_prefix) = lookup_logical_phrase(lang, prefix) {
                return Some(format!("{} {}", tr_prefix, rest));
            }
        }
    }

    // 5. Leading numeric count + translated phrase, e.g. "12 active override(s)", "3 Different"
    if let Some((num, rest)) = text.split_once(' ') {
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
            if let Some(tr_rest) = lookup_logical_phrase(lang, rest) {
                return Some(format!("{} {}", num, tr_rest));
            }
        }
    }

    None
}

/// Translates both exact phrases and dynamically formatted UI strings (e.g. `"Target FPS: 240"`,
/// `"Server Ping: 42 ms"`, `"Server IP: 128.116.1.2"`, `"Active Game Sessions (3)"`,
/// `"Status: Not Registered"`), applying Arabic contextual shaping cleanly when needed.
#[allow(dead_code)]
pub fn tr_owned(lang: AppLanguage, text: &str) -> String {
    if lang == AppLanguage::English || text.is_empty() {
        return text.to_string();
    }
    if let Some(&exact) = lang_table(lang).phrases.get(text) {
        return exact.to_string();
    }
    if let Some(composed) = translate_dynamic_logical(lang, text) {
        return if lang == AppLanguage::Arabic {
            shape_arabic_for_egui(&composed)
        } else {
            composed
        };
    }
    text.to_string()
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

    #[test]
    fn test_all_22_languages_have_100_percent_uikey_and_phrase_coverage() {
        let pack = decode_raw_locales_pack().expect("assets/locales_pack.zst must decode cleanly");
        assert_eq!(AppLanguage::ALL.len(), 22);
        assert_eq!(pack.ui_keys.len(), 22);
        assert_eq!(pack.phrases.len(), 22);

        let en_ui = pack.ui_keys.get("en").expect("English ui_keys missing");
        let en_phrases = pack.phrases.get("en").expect("English phrases missing");
        assert_eq!(en_ui.len(), UiKey::COUNT);
        assert!(
            en_phrases.len() >= 450,
            "Expected comprehensive phrase catalog (>=450), got {}",
            en_phrases.len()
        );

        for &lang in AppLanguage::all() {
            let code = lang.pack_code();
            let ui_map = pack
                .ui_keys
                .get(code)
                .unwrap_or_else(|| panic!("Missing ui_keys table for {}", code));
            let ph_map = pack
                .phrases
                .get(code)
                .unwrap_or_else(|| panic!("Missing phrases table for {}", code));

            assert_eq!(
                ui_map.len(),
                UiKey::COUNT,
                "UiKey count mismatch for {}",
                code
            );
            assert_eq!(
                ph_map.len(),
                en_phrases.len(),
                "Phrase count mismatch for {}",
                code
            );

            let mut ui_translated = 0usize;
            for key in UiKey::ALL {
                let raw_val = ui_map
                    .get(key.as_key_name())
                    .unwrap_or_else(|| panic!("Missing UiKey {} for {}", key.as_key_name(), code));
                assert!(
                    !raw_val.trim().is_empty(),
                    "Empty UiKey {} for {}",
                    key.as_key_name(),
                    code
                );
                assert!(
                    !tr(lang, key).trim().is_empty(),
                    "Empty runtime tr() for {}::{:?}",
                    code,
                    key
                );
                if raw_val != en_ui.get(key.as_key_name()).unwrap() {
                    ui_translated += 1;
                }
            }

            let mut ph_translated = 0usize;
            for (en_key, en_val) in en_phrases {
                let raw_val = ph_map
                    .get(en_key)
                    .unwrap_or_else(|| panic!("Missing phrase {:?} for {}", en_key, code));
                assert!(
                    !raw_val.trim().is_empty(),
                    "Empty phrase {:?} for {}",
                    en_key,
                    code
                );
                if raw_val != en_val {
                    ph_translated += 1;
                }
            }

            if lang != AppLanguage::English {
                assert!(
                    ui_translated * 100 / UiKey::COUNT >= 85,
                    "{} only translated {}/{} UiKeys",
                    code,
                    ui_translated,
                    UiKey::COUNT
                );
                assert!(
                    ph_translated * 100 / en_phrases.len() >= 80,
                    "{} only translated {}/{} phrases",
                    code,
                    ph_translated,
                    en_phrases.len()
                );
            }
        }
    }

    #[test]
    fn test_arabic_contextual_shaper_joins_letters_and_preserves_embedded_ltr_tokens() {
        let shaped = shape_arabic_for_egui(
            "\u{062A}\u{0634}\u{063A}\u{064A}\u{0644} OxideStrap \u{0648} Roblox 240",
        );
        assert!(
            shaped
                .chars()
                .any(|c| ('\u{FE70}'..='\u{FEFF}').contains(&c)),
            "Arabic shaper must emit Presentation Forms-B glyphs: {:?}",
            shaped
        );
        assert!(
            shaped.contains("OxideStrap"),
            "Embedded 'OxideStrap' token must stay LTR: {:?}",
            shaped
        );
        assert!(
            shaped.contains("Roblox 240"),
            "Embedded 'Roblox 240' tokens must stay LTR: {:?}",
            shaped
        );

        // Mandatory Lam-Alef ligature check (U+0644 + U+0625 -> U+FEF9)
        let settings_shaped = shape_arabic_for_egui(
            "\u{0627}\u{0644}\u{0625}\u{0639}\u{062F}\u{0627}\u{062F}\u{0627}\u{062A}",
        );
        assert!(
            settings_shaped.contains('\u{FEF9}'),
            "Lam-Alef Hamza Below ligature expected in {:?}",
            settings_shaped
        );

        // Parenthesized LTR shortcut check
        let hud_btn = shape_arabic_for_egui(
            "\u{0639}\u{0631}\u{0636} \u{0627}\u{0644}\u{062E}\u{0627}\u{062F}\u{0645} \u{0627}\u{0644}\u{0646}\u{0634}\u{0637} \u{0627}\u{0644}\u{0622}\u{0646} (Ctrl+Shift+H)",
        );
        assert!(
            hud_btn.contains("(Ctrl+Shift+H)"),
            "Parenthesized shortcut must stay balanced LTR: {:?}",
            hud_btn
        );

        // Pure ASCII input passes through untouched
        assert_eq!(shape_arabic_for_egui("OxideStrap 240 FPS"), "OxideStrap 240 FPS");

        // Pre-shaped catalog entries for Arabic have Forms-B glyphs + LTR Roblox
        let launch_ar = tr(AppLanguage::Arabic, UiKey::LaunchRobloxClient);
        assert!(launch_ar.contains("Roblox"));
        assert!(launch_ar
            .chars()
            .any(|c| ('\u{FE70}'..='\u{FEFF}').contains(&c)));
    }

    #[test]
    fn test_english_fast_path_does_not_initialize_non_english_locale_tables() {
        // Isolated per-language table array verifies zero lazy slots initialize on English calls,
        // even when other unit tests load all 22 languages concurrently in global LANG_TABLES.
        let local_tables: [OnceLock<SingleLangTable>; AppLanguage::COUNT] =
            [const { OnceLock::new() }; AppLanguage::COUNT];

        for key in UiKey::ALL {
            assert_eq!(
                tr_in(&local_tables, AppLanguage::English, key),
                english_ui_key(key)
            );
            assert_eq!(tr(AppLanguage::English, key), english_ui_key(key));
        }
        assert_eq!(
            tr_str_in(&local_tables, AppLanguage::English, "Target FPS:"),
            "Target FPS:"
        );
        assert_eq!(
            tr_owned(AppLanguage::English, "Server Ping: 42 ms"),
            "Server Ping: 42 ms"
        );

        // Zero slots in local_tables initialized by English fast-path; global English slot also never initializes.
        assert!(LANG_TABLES[AppLanguage::English.as_index()].get().is_none());
        for &lang in AppLanguage::all() {
            assert!(
                local_tables[lang.as_index()].get().is_none(),
                "English fast path must not initialize locale table for {:?}",
                lang
            );
        }

        // Loading a single non-English language initializes ONLY that language's slot (leaves all 21 others untouched).
        let es_dash = tr_in(&local_tables, AppLanguage::Spanish, UiKey::TabDashboard);
        assert!(!es_dash.is_empty());
        assert!(local_tables[AppLanguage::Spanish.as_index()].get().is_some());
        for &lang in AppLanguage::all() {
            if lang != AppLanguage::Spanish {
                assert!(
                    local_tables[lang.as_index()].get().is_none(),
                    "Loading Spanish must not initialize unrelated locale table {:?}",
                    lang
                );
            }
        }

        // Verify compile-time English table matches embedded locales_pack.zst 100%
        let pack = decode_raw_locales_pack().expect("assets/locales_pack.zst must decode");
        let en_ui = pack.ui_keys.get("en").expect("English ui_keys missing");
        for key in UiKey::ALL {
            assert_eq!(
                english_ui_key(key),
                en_ui.get(key.as_key_name()).unwrap().as_str(),
                "english_ui_key mismatch for {:?}",
                key
            );
        }

        // Lock-free fast Windows language detector agrees with detect_windows_language()
        let (_, slow_lang) = detect_windows_language();
        assert_eq!(detect_windows_language_fast(), slow_lang);
    }

    #[test]
    fn test_tr_owned_handles_dynamic_formatted_labels() {
        let es_ping = tr_owned(AppLanguage::Spanish, "Server Ping: 42 ms");
        assert!(es_ping.contains("42 ms"), "Numeric ping must be preserved: {}", es_ping);
        assert_ne!(es_ping, "Server Ping: 42 ms");

        let ja_fps = tr_owned(AppLanguage::Japanese, "Target FPS: 180");
        assert!(ja_fps.contains("180"), "FPS value must be preserved: {}", ja_fps);
        assert_ne!(ja_fps, "Target FPS: 180");

        let hmn_sessions = tr_owned(AppLanguage::Hmong, "Active Game Sessions (3)");
        assert!(hmn_sessions.ends_with("(3)"), "Count suffix must be preserved: {}", hmn_sessions);
        assert_ne!(hmn_sessions, "Active Game Sessions (3)");

        let fr_status = tr_owned(AppLanguage::French, "Status: Not Registered");
        assert!(!fr_status.contains("Not Registered"));
        assert!(!fr_status.starts_with("Status:"));

        let de_ip = tr_owned(AppLanguage::German, "Server IP: 128.116.1.2");
        assert!(de_ip.contains("128.116.1.2"));
        assert_ne!(de_ip, "Server IP: 128.116.1.2");

        let ko_det = tr_owned(AppLanguage::Korean, "Detected RTX 4090");
        assert!(ko_det.contains("RTX 4090"));
        assert_ne!(ko_det, "Detected RTX 4090");

        let zh_pin = tr_owned(AppLanguage::ChineseSimplified, "[Pinned: version-abc]");
        assert!(zh_pin.starts_with('[') && zh_pin.ends_with(']') && zh_pin.contains("version-abc"));
        assert_ne!(zh_pin, "[Pinned: version-abc]");

        let uk_cnt = tr_owned(AppLanguage::Ukrainian, "12 active override(s)");
        assert!(uk_cnt.starts_with("12 "));
        assert_ne!(uk_cnt, "12 active override(s)");

        let ar_ping = tr_owned(AppLanguage::Arabic, "Server Ping: 42 ms");
        assert!(
            ar_ping.contains("42 ms"),
            "Arabic dynamic label must keep '42 ms' LTR: {:?}",
            ar_ping
        );
        assert!(ar_ping
            .chars()
            .any(|c| ('\u{FE70}'..='\u{FEFF}').contains(&c)));

        assert_eq!(tr_owned(AppLanguage::English, "Server Ping: 42 ms"), "Server Ping: 42 ms");
    }

    #[test]
    fn test_arabic_indic_digits_stay_in_logical_order_during_rtl_shaping() {
        let shaped_only_digits = shape_arabic_for_egui("٢٤٠");
        assert_eq!(
            shaped_only_digits, "٢٤٠",
            "Arabic-Indic digits must not be reversed to '٠٤٢'"
        );

        let shaped_in_sentence = shape_arabic_for_egui("معدل الإطارات ٢٤٠ إطار");
        assert!(
            shaped_in_sentence.contains("٢٤٠"),
            "Arabic-Indic digits inside Arabic sentence must stay in logical order (got {:?})",
            shaped_in_sentence
        );
        assert!(
            !shaped_in_sentence.contains("٠٤٢"),
            "Arabic-Indic digits must never appear reversed (got {:?})",
            shaped_in_sentence
        );

        let shaped_extended = shape_arabic_for_egui("تأخير ۲۴۰ مللي");
        assert!(
            shaped_extended.contains("۲۴۰"),
            "Extended Arabic-Indic digits must stay in logical order (got {:?})",
            shaped_extended
        );
    }
}
