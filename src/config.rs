use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use serde::{Deserialize, Serialize};

pub const UNLIMITED_FPS: u32 = 9999;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum RenderingApi {
    Automatic,
    Direct3D11,
    Direct3D10,
    Vulkan,
}

impl Default for RenderingApi {
    fn default() -> Self {
        RenderingApi::Automatic
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum LightingTech {
    Default,
    FutureIsBright,
    ShadowMap,
    Voxel,
}

impl Default for LightingTech {
    fn default() -> Self {
        LightingTech::Default
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TextureQuality {
    Default,
    Low,
    Medium,
    High,
}

impl Default for TextureQuality {
    fn default() -> Self {
        TextureQuality::Default
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum MsaaLevel {
    Default,
    Off,
    X2,
    X4,
}

impl Default for MsaaLevel {
    fn default() -> Self {
        MsaaLevel::Default
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum MenuStyle {
    Default,
    Classic2020,
}

impl Default for MenuStyle {
    fn default() -> Self {
        MenuStyle::Default
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum PhysicsSendRate {
    Default,
    Hz30,
    Hz60,
}

impl Default for PhysicsSendRate {
    fn default() -> Self {
        PhysicsSendRate::Default
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum NetworkPredictionMode {
    Default,
    LowLatency,
    HighSmoothing,
}

impl Default for NetworkPredictionMode {
    fn default() -> Self {
        NetworkPredictionMode::Default
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum FontTheme {
    Default,
    ComicSans,
    SegoeUI,
    Consolas,
    Arial,
    Impact,
    TrebuchetMS,
    Tahoma,
    Verdana,
    Minecraft,
    Custom,
}

impl Default for FontTheme {
    fn default() -> Self {
        FontTheme::Default
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SoundTheme {
    Default,
    ClassicOof,
    Minecraft,
    Custom,
}

impl Default for SoundTheme {
    fn default() -> Self {
        SoundTheme::Default
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum CursorTheme {
    Default,
    Classic2006,
    Classic2013,
    Classic2013HighContrast,
    Crosshair,
    Custom,
}

impl Default for CursorTheme {
    fn default() -> Self {
        CursorTheme::Default
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum CursorHotspotMode {
    /// Uses native `.cur`/`.ani` hotspot header when present, otherwise auto-detects
    /// tight top-left arrow tips vs already-centered Roblox sprites.
    Auto,
    /// Anchors click point at the top-left corner `(0, 0)` of the cursor image.
    TopLeft,
    /// Anchors click point at the exact center `(w/2, h/2)` of the cursor image.
    Center,
    /// Uses the user's custom normalized click point `(custom_cursor_hotspot_x, custom_cursor_hotspot_y)`.
    Custom,
}

impl Default for CursorHotspotMode {
    fn default() -> Self {
        CursorHotspotMode::Auto
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum CursorRole {
    /// Standard gameplay pointer (`ArrowCursor.png`, `ArrowFarCursor.png`).
    Normal,
    /// ClickDetector & DragDetector hover pointer (`DragCursor.png`, `HoverCursor.png`, `advCursor-openedHand.png`).
    Hover,
    /// Active drag / grabbed object pointer (`ActivatedCursor.png`, `advClosed-hand.png`).
    Grab,
    /// Text input / chat box cursor (`IBeamCursor.png`).
    IBeam,
    /// ShiftLock center reticle (`MouseLockedCursor.png`).
    ShiftLock,
}

impl Default for CursorRole {
    fn default() -> Self {
        CursorRole::Normal
    }
}

impl CursorRole {
    pub const ALL: [CursorRole; 5] = [
        CursorRole::Normal,
        CursorRole::Hover,
        CursorRole::Grab,
        CursorRole::IBeam,
        CursorRole::ShiftLock,
    ];

    pub const fn as_index(self) -> usize {
        match self {
            CursorRole::Normal => 0,
            CursorRole::Hover => 1,
            CursorRole::Grab => 2,
            CursorRole::IBeam => 3,
            CursorRole::ShiftLock => 4,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            CursorRole::Normal => "Normal",
            CursorRole::Hover => "Hover / Click",
            CursorRole::Grab => "Grab / Drag",
            CursorRole::IBeam => "Text I-Beam",
            CursorRole::ShiftLock => "ShiftLock",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            CursorRole::Normal => "Default in-game pointer (ArrowCursor)",
            CursorRole::Hover => "ClickDetector & DragDetector hover icon (DragCursor / HoverCursor)",
            CursorRole::Grab => "Active DragDetector grabbed icon (ActivatedCursor)",
            CursorRole::IBeam => "Chat & TextBox typing cursor (IBeamCursor)",
            CursorRole::ShiftLock => "ShiftLock center crosshair (MouseLockedCursor)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CursorSlotConfig {
    /// Either a filename relative to `Paths::cursors_dir()` or an existing absolute path.
    pub path: Option<String>,
    pub hotspot_mode: CursorHotspotMode,
    pub hotspot_x: f32,
    pub hotspot_y: f32,
    /// `0` inherits the theme's `default_size_px` (or Auto if `0`).
    pub size_px: u32,
    pub frame_index: usize,
}

impl Default for CursorSlotConfig {
    fn default() -> Self {
        Self {
            path: None,
            hotspot_mode: CursorHotspotMode::Auto,
            hotspot_x: 0.0,
            hotspot_y: 0.0,
            size_px: 0,
            frame_index: 0,
        }
    }
}

fn is_safe_relative_subpath(raw: &str) -> bool {
    if raw.is_empty()
        || raw.contains('\0')
        || raw.contains(':')
        || raw.starts_with('/')
        || raw.starts_with('\\')
    {
        return false;
    }
    let mut has_normal = false;
    for comp in std::path::Path::new(raw).components() {
        match comp {
            std::path::Component::Normal(_) => has_normal = true,
            _ => return false,
        }
    }
    has_normal
}

impl CursorSlotConfig {
    pub fn has_path(&self) -> bool {
        self.path
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    /// Resolves a stored cursor slot path safely against `Paths::cursors_dir()` (blocking traversal,
    /// drive-relative, rooted-relative, and UNC paths) or returns an existing local absolute file path.
    pub fn resolve_path(&self) -> Option<PathBuf> {
        let raw = self.path.as_deref()?.trim();
        if raw.is_empty() || raw.contains('\0') || raw.starts_with("\\\\") || raw.starts_with("//") {
            return None;
        }
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            return if p.is_file() { Some(p) } else { None };
        }
        if !is_safe_relative_subpath(raw) {
            return None;
        }
        let candidate = Paths::cursors_dir().join(&p);
        if candidate.is_file() {
            Some(candidate)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CustomCursorTheme {
    pub id: String,
    pub name: String,
    pub default_size_px: u32,
    pub normal: CursorSlotConfig,
    pub hover: CursorSlotConfig,
    pub grab: CursorSlotConfig,
    pub ibeam: CursorSlotConfig,
    pub shift_lock: CursorSlotConfig,
}

impl Default for CustomCursorTheme {
    fn default() -> Self {
        Self {
            id: "cursor_theme_default".to_string(),
            name: "My Cursor Theme".to_string(),
            default_size_px: 0,
            normal: CursorSlotConfig::default(),
            hover: CursorSlotConfig::default(),
            grab: CursorSlotConfig::default(),
            ibeam: CursorSlotConfig::default(),
            shift_lock: CursorSlotConfig::default(),
        }
    }
}

impl CustomCursorTheme {
    pub fn new_named(name: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            id: format!("ctheme_{}_{}", ts, n),
            name: if name.trim().is_empty() {
                "Custom Cursor Theme".to_string()
            } else {
                name.trim().to_string()
            },
            ..Self::default()
        }
    }

    pub fn slot(&self, role: CursorRole) -> &CursorSlotConfig {
        match role {
            CursorRole::Normal => &self.normal,
            CursorRole::Hover => &self.hover,
            CursorRole::Grab => &self.grab,
            CursorRole::IBeam => &self.ibeam,
            CursorRole::ShiftLock => &self.shift_lock,
        }
    }

    pub fn slot_mut(&mut self, role: CursorRole) -> &mut CursorSlotConfig {
        match role {
            CursorRole::Normal => &mut self.normal,
            CursorRole::Hover => &mut self.hover,
            CursorRole::Grab => &mut self.grab,
            CursorRole::IBeam => &mut self.ibeam,
            CursorRole::ShiftLock => &mut self.shift_lock,
        }
    }
}

/// Copies a browsed cursor file into `Paths::cursors_dir()` so saved cursor themes stay
/// portable and resilient to deleting files from Downloads. Returns the relative filename.
pub fn import_cursor_file_for_theme(src: &std::path::Path) -> Result<String, String> {
    static CURSOR_IMPORT_SEQ: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(1);
    const ALLOWED_CURSOR_EXTS: &[&str] = &[
        "png", "cur", "ani", "ico", "gif", "webp", "jpg", "jpeg", "bmp",
    ];

    if !src.is_file() {
        return Err("Selected cursor file does not exist.".to_string());
    }
    let ext = src
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ALLOWED_CURSOR_EXTS.contains(&ext.as_str()) {
        return Err(format!(
            "Unsupported cursor file extension '.{}'. Allowed: png, cur, ani, ico, gif, webp, jpg, jpeg, bmp.",
            ext
        ));
    }
    let meta = fs::metadata(src).map_err(|e| format!("Cannot read cursor file: {}", e))?;
    if meta.len() == 0 || meta.len() > 16 * 1024 * 1024 {
        return Err("Cursor file must be between 1 byte and 16 MB.".to_string());
    }
    let dir = Paths::cursors_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create cursors folder: {}", e))?;
    // If already inside cursors_dir, reuse its existing filename directly.
    if let (Ok(c_src), Ok(c_dir)) = (src.canonicalize(), dir.canonicalize()) {
        if let Ok(rel) = c_src.strip_prefix(&c_dir) {
            if let Some(name) = rel.to_str() {
                let norm = name.replace('\\', "/");
                if is_safe_relative_subpath(&norm) {
                    return Ok(norm);
                }
            }
        }
    }
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("cursor")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(40)
        .collect::<String>();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = CURSOR_IMPORT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let fname = format!(
        "{}_{}_{}.{}",
        if stem.is_empty() { "cursor" } else { &stem },
        ts % 10_000_000,
        seq,
        ext
    );
    let dst = dir.join(&fname);
    fs::copy(src, &dst).map_err(|e| format!("Failed to copy cursor file: {}", e))?;
    Ok(fname)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum UiTheme {
    OxideMidnight,
    JapaneseSakura,
    KyotoMatcha,
    CrimsonTorii,
    NeoTokyoNeon,
    NordicAurora,
    SunsetVapor,
    ObsidianGold,
    ObsidianSilver,
    AbyssalOcean,
    AmethystVelvet,
    SolarSystem,
    StarGazer,
    GlacierFrost,
    VolcanicMagma,
    EmeraldMatrix,
    StormfrontLightning,
    AutumnMaple,
    SolarEclipse,
    RetroSynth,
    MidnightRain,
}

impl Default for UiTheme {
    fn default() -> Self {
        UiTheme::OxideMidnight
    }
}

impl UiTheme {
    pub const ALL: [UiTheme; 21] = [
        UiTheme::OxideMidnight,
        UiTheme::JapaneseSakura,
        UiTheme::KyotoMatcha,
        UiTheme::CrimsonTorii,
        UiTheme::NeoTokyoNeon,
        UiTheme::NordicAurora,
        UiTheme::SunsetVapor,
        UiTheme::ObsidianGold,
        UiTheme::ObsidianSilver,
        UiTheme::AbyssalOcean,
        UiTheme::AmethystVelvet,
        UiTheme::SolarSystem,
        UiTheme::StarGazer,
        UiTheme::GlacierFrost,
        UiTheme::VolcanicMagma,
        UiTheme::EmeraldMatrix,
        UiTheme::StormfrontLightning,
        UiTheme::AutumnMaple,
        UiTheme::SolarEclipse,
        UiTheme::RetroSynth,
        UiTheme::MidnightRain,
    ];

    pub fn all() -> &'static [UiTheme] {
        &Self::ALL
    }

    pub fn label(&self) -> &'static str {
        match self {
            UiTheme::OxideMidnight => "Oxide Midnight",
            UiTheme::JapaneseSakura => "Japanese Sakura Tree",
            UiTheme::KyotoMatcha => "Kyoto Matcha Zen",
            UiTheme::CrimsonTorii => "Crimson Torii",
            UiTheme::NeoTokyoNeon => "Neo-Tokyo Cyber",
            UiTheme::NordicAurora => "Nordic Aurora",
            UiTheme::SunsetVapor => "Sunset Vaporwave",
            UiTheme::ObsidianGold => "Obsidian & Gold",
            UiTheme::ObsidianSilver => "Black & Silver",
            UiTheme::AbyssalOcean => "Abyssal Deep Sea",
            UiTheme::AmethystVelvet => "Amethyst Velvet",
            UiTheme::SolarSystem => "Solar System",
            UiTheme::StarGazer => "Star Gazer",
            UiTheme::GlacierFrost => "Glacier Frost",
            UiTheme::VolcanicMagma => "Volcanic Magma",
            UiTheme::EmeraldMatrix => "Emerald Matrix",
            UiTheme::StormfrontLightning => "Stormfront Lightning",
            UiTheme::AutumnMaple => "Autumn Maple",
            UiTheme::SolarEclipse => "Solar Eclipse",
            UiTheme::RetroSynth => "Retro Synth Grid",
            UiTheme::MidnightRain => "Midnight Rain",
        }
    }

    pub fn badge(&self) -> &'static str {
        match self {
            UiTheme::OxideMidnight => "DEFAULT",
            UiTheme::JapaneseSakura => "JAPAN EDITION",
            UiTheme::KyotoMatcha => "JAPAN ZEN",
            UiTheme::CrimsonTorii => "JAPAN LACQUER",
            UiTheme::NeoTokyoNeon => "CYBERPUNK",
            UiTheme::NordicAurora => "AURORA",
            UiTheme::SunsetVapor => "RETROWAVE",
            UiTheme::ObsidianGold => "LUXURY",
            UiTheme::ObsidianSilver => "PLATINUM",
            UiTheme::AbyssalOcean => "BIOLUMINESCENT",
            UiTheme::AmethystVelvet => "CELESTIAL",
            UiTheme::SolarSystem => "COSMOS",
            UiTheme::StarGazer => "OBSERVATORY",
            UiTheme::GlacierFrost => "ARCTIC",
            UiTheme::VolcanicMagma => "INFERNO",
            UiTheme::EmeraldMatrix => "TERMINAL",
            UiTheme::StormfrontLightning => "TEMPEST",
            UiTheme::AutumnMaple => "MOMIJI",
            UiTheme::SolarEclipse => "TOTALITY",
            UiTheme::RetroSynth => "OUTRUN 84",
            UiTheme::MidnightRain => "LO-FI",
        }
    }

    pub fn tagline(&self) -> &'static str {
        match self {
            UiTheme::OxideMidnight => {
                "Signature deep navy-slate glass with crisp electric cyan & cobalt accents."
            }
            UiTheme::JapaneseSakura => {
                "Twilight Kyoto plum glass with an illustrated cherry-blossom tree & unique drifting petals."
            }
            UiTheme::KyotoMatcha => {
                "Serene cedar-charcoal glass with ceremonial matcha sage, bamboo stalks & wandering fireflies."
            }
            UiTheme::CrimsonTorii => {
                "Sumi-ink lacquer glass framed by vermilion torii accents & rising shrine embers."
            }
            UiTheme::NeoTokyoNeon => {
                "Electric midnight violet glass with synthwave cyan-magenta neon & live cyber pulses."
            }
            UiTheme::NordicAurora => {
                "Polar night slate-blue glass illuminated by glacial emerald & shifting northern lights."
            }
            UiTheme::SunsetVapor => {
                "Warm twilight violet glass with coral-peach horizons, golden amber & dusk shimmer."
            }
            UiTheme::ObsidianGold => {
                "Matte carbon-black glass accented with brushed champagne gold & Art-Deco filigree."
            }
            UiTheme::ObsidianSilver => {
                "Matte obsidian-black glass accented with brushed sterling silver prisms & chrome sheen."
            }
            UiTheme::AbyssalOcean => {
                "Deep ocean trench teal-navy glass with bioluminescent aqua currents & rising sea glow."
            }
            UiTheme::AmethystVelvet => {
                "Plush royal plum-charcoal glass with luminous lavender mist & celestial stardust."
            }
            UiTheme::SolarSystem => {
                "Deep heliospheric glass with a glowing golden sun, orbiting planets, ringed Saturn & comets."
            }
            UiTheme::StarGazer => {
                "Midnight observatory indigo with constellations, drifting nebulae & unique shooting stars."
            }
            UiTheme::GlacierFrost => {
                "Crisp arctic cobalt-ice glass with crystalline frost prisms & drifting 6-point snowflakes."
            }
            UiTheme::VolcanicMagma => {
                "Basalt obsidian glass veined with glowing molten fissures, heat plumes & rising embers."
            }
            UiTheme::EmeraldMatrix => {
                "Deep CRT phosphor-black glass with cascading digital rain columns & luminous green glow."
            }
            UiTheme::StormfrontLightning => {
                "Thunderhead storm-slate glass lit by rolling clouds, angled rain & live forked lightning."
            }
            UiTheme::AutumnMaple => {
                "Warm roasted-espresso glass with a silhouetted maple bough & tumbling momiji leaves."
            }
            UiTheme::SolarEclipse => {
                "Total eclipse umbra glass ringed by blazing plasma corona streamers & a diamond-ring flare."
            }
            UiTheme::RetroSynth => {
                "80s Outrun indigo glass with a sliced neon sun, wireframe peaks & scrolling laser grid."
            }
            UiTheme::MidnightRain => {
                "Cozy rain-soaked blue-charcoal glass with warm streetlamp bokeh, soft rain & puddle ripples."
            }
        }
    }

    pub fn default_effect_style(&self) -> ThemeEffectStyle {
        match self {
            UiTheme::OxideMidnight => ThemeEffectStyle::OxidePulse,
            UiTheme::JapaneseSakura => ThemeEffectStyle::SakuraPetals,
            UiTheme::KyotoMatcha => ThemeEffectStyle::ZenFireflies,
            UiTheme::CrimsonTorii => ThemeEffectStyle::LanternEmbers,
            UiTheme::NeoTokyoNeon => ThemeEffectStyle::CyberGrid,
            UiTheme::NordicAurora => ThemeEffectStyle::AuroraCurtains,
            UiTheme::SunsetVapor => ThemeEffectStyle::SunsetDusk,
            UiTheme::ObsidianGold => ThemeEffectStyle::GoldFiligree,
            UiTheme::ObsidianSilver => ThemeEffectStyle::SilverPrism,
            UiTheme::AbyssalOcean => ThemeEffectStyle::OceanCurrents,
            UiTheme::AmethystVelvet => ThemeEffectStyle::AmethystMist,
            UiTheme::SolarSystem => ThemeEffectStyle::SolarSystem,
            UiTheme::StarGazer => ThemeEffectStyle::StarGazer,
            UiTheme::GlacierFrost => ThemeEffectStyle::ArcticSnowfall,
            UiTheme::VolcanicMagma => ThemeEffectStyle::MagmaFissures,
            UiTheme::EmeraldMatrix => ThemeEffectStyle::MatrixRain,
            UiTheme::StormfrontLightning => ThemeEffectStyle::StormLightning,
            UiTheme::AutumnMaple => ThemeEffectStyle::AutumnLeaves,
            UiTheme::SolarEclipse => ThemeEffectStyle::EclipseCorona,
            UiTheme::RetroSynth => ThemeEffectStyle::OutrunHorizon,
            UiTheme::MidnightRain => ThemeEffectStyle::MidnightRain,
        }
    }

    pub fn default_colors_rgb(&self) -> ([u8; 3], [u8; 3], [u8; 3], [u8; 3]) {
        match self {
            UiTheme::OxideMidnight => ([16, 18, 26], [0, 210, 255], [120, 185, 255], [230, 235, 245]),
            UiTheme::JapaneseSakura => ([24, 17, 30], [255, 158, 198], [255, 210, 226], [252, 241, 246]),
            UiTheme::KyotoMatcha => ([16, 24, 20], [144, 224, 158], [228, 206, 134], [236, 246, 238]),
            UiTheme::CrimsonTorii => ([22, 15, 17], [255, 108, 98], [245, 198, 138], [248, 238, 238]),
            UiTheme::NeoTokyoNeon => ([15, 13, 30], [64, 240, 255], [255, 92, 212], [238, 240, 255]),
            UiTheme::NordicAurora => ([12, 20, 29], [82, 248, 196], [122, 216, 255], [234, 246, 250]),
            UiTheme::SunsetVapor => ([26, 17, 34], [255, 154, 114], [255, 208, 122], [252, 240, 238]),
            UiTheme::ObsidianGold => ([15, 15, 17], [242, 202, 108], [246, 232, 186], [246, 242, 232]),
            UiTheme::ObsidianSilver => ([13, 14, 17], [214, 222, 234], [240, 245, 252], [244, 247, 252]),
            UiTheme::AbyssalOcean => ([11, 22, 31], [64, 232, 248], [138, 244, 226], [232, 246, 252]),
            UiTheme::AmethystVelvet => ([21, 16, 32], [198, 156, 255], [156, 198, 255], [242, 238, 252]),
            UiTheme::SolarSystem => ([11, 14, 26], [255, 196, 78], [110, 184, 255], [246, 244, 238]),
            UiTheme::StarGazer => ([9, 13, 27], [132, 212, 255], [255, 218, 136], [238, 244, 255]),
            UiTheme::GlacierFrost => ([14, 22, 34], [132, 218, 255], [222, 240, 255], [238, 247, 255]),
            UiTheme::VolcanicMagma => ([23, 16, 15], [255, 138, 56], [255, 214, 108], [252, 242, 234]),
            UiTheme::EmeraldMatrix => ([10, 19, 14], [64, 242, 132], [166, 255, 194], [234, 252, 240]),
            UiTheme::StormfrontLightning => ([17, 21, 31], [156, 206, 255], [192, 176, 255], [238, 244, 255]),
            UiTheme::AutumnMaple => ([28, 19, 16], [255, 152, 76], [246, 206, 112], [252, 243, 235]),
            UiTheme::SolarEclipse => ([13, 13, 20], [255, 224, 136], [212, 232, 255], [246, 246, 252]),
            UiTheme::RetroSynth => ([20, 14, 34], [255, 108, 184], [255, 192, 86], [250, 240, 255]),
            UiTheme::MidnightRain => ([16, 22, 33], [255, 194, 114], [136, 194, 236], [240, 244, 250]),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ThemeEffectStyle {
    None,
    StarGazer,
    SolarSystem,
    SakuraPetals,
    AuroraCurtains,
    ZenFireflies,
    LanternEmbers,
    CyberGrid,
    SunsetDusk,
    GoldFiligree,
    SilverPrism,
    OceanCurrents,
    OxidePulse,
    ArcticSnowfall,
    MagmaFissures,
    MatrixRain,
    StormLightning,
    AutumnLeaves,
    EclipseCorona,
    OutrunHorizon,
    MidnightRain,
    AmethystMist,
}

impl Default for ThemeEffectStyle {
    fn default() -> Self {
        ThemeEffectStyle::StarGazer
    }
}

impl ThemeEffectStyle {
    pub const ALL: [ThemeEffectStyle; 22] = [
        ThemeEffectStyle::None,
        ThemeEffectStyle::StarGazer,
        ThemeEffectStyle::SolarSystem,
        ThemeEffectStyle::SakuraPetals,
        ThemeEffectStyle::AuroraCurtains,
        ThemeEffectStyle::ZenFireflies,
        ThemeEffectStyle::LanternEmbers,
        ThemeEffectStyle::CyberGrid,
        ThemeEffectStyle::SunsetDusk,
        ThemeEffectStyle::GoldFiligree,
        ThemeEffectStyle::SilverPrism,
        ThemeEffectStyle::OceanCurrents,
        ThemeEffectStyle::OxidePulse,
        ThemeEffectStyle::ArcticSnowfall,
        ThemeEffectStyle::MagmaFissures,
        ThemeEffectStyle::MatrixRain,
        ThemeEffectStyle::StormLightning,
        ThemeEffectStyle::AutumnLeaves,
        ThemeEffectStyle::EclipseCorona,
        ThemeEffectStyle::OutrunHorizon,
        ThemeEffectStyle::MidnightRain,
        ThemeEffectStyle::AmethystMist,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            ThemeEffectStyle::None => "None (Clean Background)",
            ThemeEffectStyle::StarGazer => "Star Gazer & Meteors",
            ThemeEffectStyle::SolarSystem => "Solar System Orbits",
            ThemeEffectStyle::SakuraPetals => "Sakura Blossom Petals",
            ThemeEffectStyle::AuroraCurtains => "Aurora Borealis Curtains",
            ThemeEffectStyle::ZenFireflies => "Kyoto Bamboo & Fireflies",
            ThemeEffectStyle::LanternEmbers => "Shrine Lantern Embers",
            ThemeEffectStyle::CyberGrid => "Neo-Tokyo Cyber Grid",
            ThemeEffectStyle::SunsetDusk => "Sunset Horizon Shimmer",
            ThemeEffectStyle::GoldFiligree => "Gold Art-Deco Sparkles",
            ThemeEffectStyle::SilverPrism => "Silver Prism & Chrome Sheen",
            ThemeEffectStyle::OceanCurrents => "Bioluminescent Ocean",
            ThemeEffectStyle::OxidePulse => "Oxide Tech Streaks",
            ThemeEffectStyle::ArcticSnowfall => "Glacier Crystals & Snowfall",
            ThemeEffectStyle::MagmaFissures => "Volcanic Magma & Sparks",
            ThemeEffectStyle::MatrixRain => "Emerald Matrix Rain",
            ThemeEffectStyle::StormLightning => "Stormfront & Forked Lightning",
            ThemeEffectStyle::AutumnLeaves => "Autumn Maple Bough & Leaves",
            ThemeEffectStyle::EclipseCorona => "Total Solar Eclipse Corona",
            ThemeEffectStyle::OutrunHorizon => "Retro Synth Sun & Laser Grid",
            ThemeEffectStyle::MidnightRain => "Midnight Rain & Warm Bokeh",
            ThemeEffectStyle::AmethystMist => "Amethyst Silk & Crystal Glow",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum BackgroundFitMode {
    Cover,
    Contain,
    Stretch,
}

impl Default for BackgroundFitMode {
    fn default() -> Self {
        BackgroundFitMode::Cover
    }
}

impl BackgroundFitMode {
    pub const ALL: [BackgroundFitMode; 3] = [
        BackgroundFitMode::Cover,
        BackgroundFitMode::Contain,
        BackgroundFitMode::Stretch,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            BackgroundFitMode::Cover => "Fill (Crop)",
            BackgroundFitMode::Contain => "Fit (Whole)",
            BackgroundFitMode::Stretch => "Stretch",
        }
    }
}

fn default_glass_opacity() -> f32 {
    0.90
}

fn default_media_opacity() -> f32 {
    0.42
}

fn default_gif_speed() -> f32 {
    1.0
}

fn default_effect_intensity() -> f32 {
    1.0
}

fn default_theme_seed() -> u64 {
    0x501A_57A2_0001
}

/// Simplified, fully deterministic user-authored custom theme supporting custom colors,
/// static images or animated GIF backgrounds, and seeded non-repeating procedural effects.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub base_preset: UiTheme,
    pub bg_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    pub secondary_rgb: [u8; 3],
    pub text_rgb: [u8; 3],
    #[serde(default = "default_glass_opacity")]
    pub glass_opacity: f32,
    pub background_media: Option<String>,
    pub media_fit: BackgroundFitMode,
    #[serde(default = "default_media_opacity")]
    pub media_opacity: f32,
    #[serde(default = "default_gif_speed")]
    pub gif_speed: f32,
    pub effect_style: ThemeEffectStyle,
    #[serde(default = "default_effect_intensity")]
    pub effect_intensity: f32,
    #[serde(default = "default_theme_seed")]
    pub seed: u64,
}

impl Default for CustomTheme {
    fn default() -> Self {
        Self::from_preset(
            "custom_default".to_string(),
            "My Custom Theme".to_string(),
            UiTheme::StarGazer,
            default_theme_seed(),
        )
    }
}

impl CustomTheme {
    pub fn from_preset(id: String, name: String, preset: UiTheme, seed: u64) -> Self {
        let (bg_rgb, accent_rgb, secondary_rgb, text_rgb) = preset.default_colors_rgb();
        Self {
            id: Self::sanitize_id(&id),
            name: if name.trim().is_empty() {
                "Custom Theme".to_string()
            } else {
                name.trim().to_string()
            },
            base_preset: preset,
            bg_rgb,
            accent_rgb,
            secondary_rgb,
            text_rgb,
            glass_opacity: default_glass_opacity(),
            background_media: None,
            media_fit: BackgroundFitMode::Cover,
            media_opacity: default_media_opacity(),
            gif_speed: default_gif_speed(),
            effect_style: preset.default_effect_style(),
            effect_intensity: default_effect_intensity(),
            seed: if seed == 0 { default_theme_seed() } else { seed },
        }
    }

    pub fn sanitize_id(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len().max(8));
        for ch in raw.chars() {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                out.push(ch.to_ascii_lowercase());
            } else if ch.is_whitespace() && !out.ends_with('_') {
                out.push('_');
            }
        }
        let trimmed = out.trim_matches(|c| c == '_' || c == '-').to_string();
        if trimmed.is_empty() {
            "custom_theme".to_string()
        } else {
            trimmed.chars().take(48).collect()
        }
    }

    /// Deterministically advances `seed` using SplitMix64 mixing so clicking "Roll Seed"
    /// yields a fresh, reproducible visual layout without relying on OS randomness.
    pub fn next_deterministic_seed(current: u64) -> u64 {
        let mut z = current.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let out = z ^ (z >> 31);
        if out == 0 {
            default_theme_seed()
        } else {
            out
        }
    }

    pub fn sanitized(&self) -> Self {
        let mut c = self.clone();
        c.id = Self::sanitize_id(&c.id);
        let trimmed_name = c.name.trim();
        c.name = if trimmed_name.is_empty() {
            "Custom Theme".to_string()
        } else {
            trimmed_name.chars().take(48).collect()
        };
        c.glass_opacity = if c.glass_opacity.is_finite() {
            c.glass_opacity.clamp(0.55, 1.0)
        } else {
            default_glass_opacity()
        };
        c.media_opacity = if c.media_opacity.is_finite() {
            c.media_opacity.clamp(0.05, 1.0)
        } else {
            default_media_opacity()
        };
        c.gif_speed = if c.gif_speed.is_finite() {
            c.gif_speed.clamp(0.25, 2.5)
        } else {
            default_gif_speed()
        };
        c.effect_intensity = if c.effect_intensity.is_finite() {
            c.effect_intensity.clamp(0.0, 1.6)
        } else {
            default_effect_intensity()
        };
        if c.seed == 0 {
            c.seed = default_theme_seed();
        }
        c.background_media = c
            .background_media
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        c
    }

    pub fn resolve_media_path(&self) -> Option<PathBuf> {
        let raw = self.background_media.as_deref()?.trim();
        if raw.is_empty() || raw.contains('\0') || raw.starts_with("\\\\") || raw.starts_with("//") {
            return None;
        }
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            if p.is_file() {
                return Some(p);
            }
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if is_safe_relative_subpath(name) {
                    let fallback = Paths::themes_dir().join(name);
                    if fallback.is_file() {
                        return Some(fallback);
                    }
                }
            }
            None
        } else {
            // Prevent path traversal, drive-relative (C:foo), or rooted (\foo) escapes outside themes_dir
            if !is_safe_relative_subpath(raw) {
                return None;
            }
            let joined = Paths::themes_dir().join(raw);
            if joined.is_file() {
                Some(joined)
            } else {
                None
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum OverlayPosition {
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
}

impl Default for OverlayPosition {
    fn default() -> Self {
        OverlayPosition::TopRight
    }
}

impl OverlayPosition {
    pub fn as_cli_arg(&self) -> &'static str {
        match self {
            OverlayPosition::TopRight => "top-right",
            OverlayPosition::TopLeft => "top-left",
            OverlayPosition::BottomRight => "bottom-right",
            OverlayPosition::BottomLeft => "bottom-left",
        }
    }

    pub fn from_cli_arg(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "top-left" | "topleft" => OverlayPosition::TopLeft,
            "bottom-right" | "bottomright" => OverlayPosition::BottomRight,
            "bottom-left" | "bottomleft" => OverlayPosition::BottomLeft,
            _ => OverlayPosition::TopRight,
        }
    }

    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            OverlayPosition::TopRight => "Top-Right",
            OverlayPosition::TopLeft => "Top-Left",
            OverlayPosition::BottomRight => "Bottom-Right",
            OverlayPosition::BottomLeft => "Bottom-Left",
        }
    }

    pub fn all() -> &'static [OverlayPosition] {
        &[
            OverlayPosition::TopRight,
            OverlayPosition::TopLeft,
            OverlayPosition::BottomRight,
            OverlayPosition::BottomLeft,
        ]
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum OverlayGlobeStyle {
    WorldGlobe,
    GlobeCloseUp,
    CountryOnly,
}

impl Default for OverlayGlobeStyle {
    fn default() -> Self {
        OverlayGlobeStyle::WorldGlobe
    }
}

impl OverlayGlobeStyle {
    pub fn as_cli_arg(&self) -> &'static str {
        match self {
            OverlayGlobeStyle::WorldGlobe => "world-globe",
            OverlayGlobeStyle::GlobeCloseUp => "globe-closeup",
            OverlayGlobeStyle::CountryOnly => "country-only",
        }
    }

    pub fn from_cli_arg(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "globe-closeup" | "closeup" | "close-up" => OverlayGlobeStyle::GlobeCloseUp,
            "country-only" | "country" | "country-borders" => OverlayGlobeStyle::CountryOnly,
            _ => OverlayGlobeStyle::WorldGlobe,
        }
    }

    #[allow(dead_code)]
    pub fn label(&self) -> &'static str {
        match self {
            OverlayGlobeStyle::WorldGlobe => "World Globe",
            OverlayGlobeStyle::GlobeCloseUp => "Globe Close-Up",
            OverlayGlobeStyle::CountryOnly => "Country & States",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            OverlayGlobeStyle::WorldGlobe => {
                "Full solid-color themed Earth globe showing the connected hemisphere"
            }
            OverlayGlobeStyle::GlobeCloseUp => {
                "Zoomed-in globe close-up showing crisp coastlines, national borders, and state/province lines"
            }
            OverlayGlobeStyle::CountryOnly => {
                "Curved 3D globe focused strictly on the connected country, showing internal state/province borders"
            }
        }
    }

    pub fn all() -> &'static [OverlayGlobeStyle] {
        &[
            OverlayGlobeStyle::WorldGlobe,
            OverlayGlobeStyle::GlobeCloseUp,
            OverlayGlobeStyle::CountryOnly,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerHistorySort {
    FavoritesFirst,
    Newest,
    LowestPing,
}

impl Default for ServerHistorySort {
    fn default() -> Self {
        ServerHistorySort::FavoritesFirst
    }
}

impl ServerHistorySort {
    pub fn label(&self) -> &'static str {
        match self {
            ServerHistorySort::FavoritesFirst => "Favorites First",
            ServerHistorySort::Newest => "Newest",
            ServerHistorySort::LowestPing => "Lowest Ping",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum GpuLowLatencyMode {
    Off,
    On,
    Ultra,
}

impl Default for GpuLowLatencyMode {
    fn default() -> Self {
        GpuLowLatencyMode::Ultra
    }
}

impl GpuLowLatencyMode {
    pub fn label(&self) -> &'static str {
        match self {
            GpuLowLatencyMode::Off => "Off",
            GpuLowLatencyMode::On => "On",
            GpuLowLatencyMode::Ultra => "Ultra",
        }
    }
}

fn default_gpu_low_latency_mode() -> GpuLowLatencyMode {
    GpuLowLatencyMode::Ultra
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SmartFpsBackup {
    pub target_fps: u32,
    pub rendering_api: RenderingApi,
    pub lighting_technology: LightingTech,
    pub texture_quality: TextureQuality,
    pub msaa_antialiasing: MsaaLevel,
    pub disable_post_fx: bool,
    pub disable_terrain_grass: bool,
    pub high_priority_process: bool,
    pub high_res_timer_enabled: bool,
    pub active_network_boost: Option<String>,
    #[serde(default = "default_true")]
    pub pin_p_cores_enabled: bool,
    #[serde(default = "default_true")]
    pub sub_ms_timer_enabled: bool,
    #[serde(default = "default_true")]
    pub protect_memory_priority: bool,
    #[serde(default = "default_true")]
    pub auto_best_performance_power: bool,
    #[serde(default = "default_true")]
    pub gpu_driver_max_perf_enabled: bool,
    #[serde(default = "default_true")]
    pub gpu_low_latency_enabled: bool,
    #[serde(default = "default_gpu_low_latency_mode")]
    pub gpu_low_latency_mode: GpuLowLatencyMode,
    #[serde(default = "default_true")]
    pub enforce_dedicated_gpu: bool,
    #[serde(default)]
    pub disable_mouse_accel_while_playing: bool,
    #[serde(default)]
    pub vrr_low_latency_cap_enabled: bool,
    #[serde(default = "default_true")]
    pub clean_conflicting_fullscreen_compat: bool,
    #[serde(default)]
    pub network_prediction_mode: NetworkPredictionMode,
    #[serde(default)]
    pub physics_send_rate: PhysicsSendRate,
    #[serde(default)]
    pub disable_crash_handler: bool,
    #[serde(default)]
    pub high_throughput_packets: bool,
    #[serde(default = "default_true")]
    pub auto_windows_game_mode: bool,
    #[serde(default = "default_true")]
    pub vulkan_dxgi_layered_present: bool,
    #[serde(default)]
    pub custom_flags: Option<HashMap<String, serde_json::Value>>,
}

impl Default for SmartFpsBackup {
    fn default() -> Self {
        Self {
            target_fps: 240,
            rendering_api: RenderingApi::Direct3D11,
            lighting_technology: LightingTech::Default,
            texture_quality: TextureQuality::Default,
            msaa_antialiasing: MsaaLevel::Default,
            disable_post_fx: false,
            disable_terrain_grass: false,
            high_priority_process: true,
            high_res_timer_enabled: true,
            active_network_boost: None,
            pin_p_cores_enabled: true,
            sub_ms_timer_enabled: true,
            protect_memory_priority: true,
            auto_best_performance_power: true,
            gpu_driver_max_perf_enabled: true,
            gpu_low_latency_enabled: true,
            gpu_low_latency_mode: GpuLowLatencyMode::Ultra,
            enforce_dedicated_gpu: true,
            disable_mouse_accel_while_playing: false,
            vrr_low_latency_cap_enabled: false,
            clean_conflicting_fullscreen_compat: true,
            network_prediction_mode: NetworkPredictionMode::Default,
            physics_send_rate: PhysicsSendRate::Default,
            disable_crash_handler: false,
            high_throughput_packets: false,
            auto_windows_game_mode: true,
            vulkan_dxgi_layered_present: true,
            custom_flags: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct AmdAdlxGpuSnapshot {
    pub gpu_index: u32,
    pub anti_lag_enabled: Option<bool>,
    pub chill_enabled: Option<bool>,
    pub vsync_mode: Option<i32>,
    pub frtc_enabled: Option<bool>,
    pub frtc_fps: Option<i32>,
    pub enhanced_sync_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct AmdAdlxSessionSnapshot {
    pub gpus: Vec<AmdAdlxGpuSnapshot>,
}

pub const UI_SCALE_PRESETS: [f32; 4] = [0.90, 1.00, 1.15, 1.25];

pub fn sanitize_ui_scale(scale: f32) -> f32 {
    if !scale.is_finite() || scale <= 0.0 {
        1.0
    } else {
        scale.clamp(0.90, 1.25)
    }
}

fn default_ui_scale() -> f32 {
    1.0
}

fn deserialize_ui_scale<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    let raw = match val {
        serde_json::Value::Number(n) => n.as_f64().map(|f| f as f32).unwrap_or(1.0),
        _ => 1.0,
    };
    Ok(sanitize_ui_scale(raw))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum StartupTab {
    RememberLast,
    Dashboard,
    FastFlags,
    DeveloperConsole,
    Mods,
    Themes,
    Integrations,
    Installation,
    AboutDonate,
}

impl Default for StartupTab {
    fn default() -> Self {
        StartupTab::RememberLast
    }
}

impl StartupTab {
    pub const ALL: [StartupTab; 9] = [
        StartupTab::RememberLast,
        StartupTab::Dashboard,
        StartupTab::FastFlags,
        StartupTab::DeveloperConsole,
        StartupTab::Mods,
        StartupTab::Themes,
        StartupTab::Integrations,
        StartupTab::Installation,
        StartupTab::AboutDonate,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            StartupTab::RememberLast => "Remember Last Active Tab",
            StartupTab::Dashboard => "Dashboard",
            StartupTab::FastFlags => "Performance & FastFlags",
            StartupTab::DeveloperConsole => "Console & Crashes",
            StartupTab::Mods => "Mods & Assets",
            StartupTab::Themes => "Themes",
            StartupTab::Integrations => "Social & Profiles",
            StartupTab::Installation => "Setup & Maintenance",
            StartupTab::AboutDonate => "Settings & About",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        let norm: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match norm.as_str() {
            "rememberlast" | "last" | "lasttab" | "rememberlasttab" => StartupTab::RememberLast,
            "dashboard" => StartupTab::Dashboard,
            "fastflags" | "fastflagsfps" | "performance" | "performancefastflags" => StartupTab::FastFlags,
            "developerconsole" | "devconsole" | "console" | "consolecrashes" | "crashes" => StartupTab::DeveloperConsole,
            "mods" | "modsassets" => StartupTab::Mods,
            "themes" => StartupTab::Themes,
            "integrations" | "social" | "profiles" | "socialprofiles" => StartupTab::Integrations,
            "installation" | "setup" | "maintenance" | "setupmaintenance" => StartupTab::Installation,
            "aboutdonate" | "about" | "donate" | "settings" | "settingsabout" => StartupTab::AboutDonate,
            _ => StartupTab::RememberLast,
        }
    }
}

fn deserialize_startup_tab<'de, D>(deserializer: D) -> Result<StartupTab, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    Ok(match val {
        serde_json::Value::String(s) => StartupTab::from_str_lossy(&s),
        _ => StartupTab::RememberLast,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WindowLayout {
    TopTabs,
    #[default]
    LeftSidebar,
    SlimIconDock,
}

impl WindowLayout {
    pub const fn all() -> &'static [Self] {
        &[Self::LeftSidebar, Self::TopTabs, Self::SlimIconDock]
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::LeftSidebar => "Left Sidebar Rail (Default)",
            Self::TopTabs => "Classic Top Tabs",
            Self::SlimIconDock => "Slim Icon Dock",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_log_retention_days() -> u32 {
    1
}

fn default_high_ping_threshold() -> u32 {
    150
}

fn default_visit_count() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    pub target_fps: u32,
    pub rendering_api: RenderingApi,
    pub lighting_technology: LightingTech,
    pub enable_discord_rpc: bool,
    pub discord_client_id: String,
    pub multi_instance_enabled: bool,
    pub fast_launch_cache_enabled: bool,
    pub autosave_enabled: bool,
    #[serde(default = "default_true")]
    pub enable_server_notification: bool,
    #[serde(default)]
    pub server_notify_windows_toast: bool,
    #[serde(default = "default_true")]
    pub server_notify_top_right_overlay: bool,
    pub custom_flags: HashMap<String, serde_json::Value>,
    pub donation_url: String,
    pub github_repo: String,

    // Performance Engine Parameters
    pub texture_quality: TextureQuality,
    pub msaa_antialiasing: MsaaLevel,
    pub disable_post_fx: bool,
    pub disable_terrain_grass: bool,
    pub high_priority_process: bool,
    pub high_res_timer_enabled: bool,

    // Nostalgia & Interface Customization
    pub menu_style: MenuStyle,
    pub classic_bubble_chat: bool,
    pub disable_facial_animation: bool,

    // Replication & Network Parameters
    pub physics_send_rate: PhysicsSendRate,
    pub network_prediction_mode: NetworkPredictionMode,
    pub high_throughput_packets: bool,
    pub active_network_boost: Option<String>,

    // Asset & Mod Customization
    pub font_theme: FontTheme,
    pub custom_font_path: Option<String>,
    pub sound_theme: SoundTheme,
    pub custom_sound_path: Option<String>,

    // Process & Crash Handling
    pub disable_crash_handler: bool,

    // Notification & Update Automation
    pub auto_alert_roblox_update: bool,
    #[serde(default = "default_true")]
    pub auto_update_roblox_player: bool,
    #[serde(default = "default_true")]
    pub auto_update_roblox_studio: bool,

    // Independent Roblox Studio FastFlags Profile
    pub studio_custom_flags: HashMap<String, serde_json::Value>,

    // Optional Pinned Roblox Player Version (Strictly Player Only; Never Studio)
    pub pinned_player_version: Option<String>,

    // Smart Hardware-Aware 1-Click FPS Maximizer Backup & Summary
    pub smart_fps_backup: Option<SmartFpsBackup>,
    pub smart_fps_summary: Option<String>,

    // FastFlags Live Code Editor Scroll & Persistent Highlight Preferences
    pub auto_scroll_on_engine_boost: bool,
    pub highlight_updated_flags: bool,

    // OxideStrap Self-Update & Protocol Registration Preferences
    pub auto_check_launcher_updates: bool,
    #[serde(default = "default_true")]
    pub auto_update_oxidestrap: bool,
    #[serde(default = "default_true")]
    pub splash_auto_launch_after_update: bool,
    #[serde(default)]
    pub skip_splash_when_up_to_date: bool,
    #[serde(default = "default_true")]
    pub register_player_protocol: bool,
    #[serde(default = "default_true")]
    pub register_studio_protocol: bool,
    pub skipped_launcher_version: Option<String>,

    // Deployment Channel, Privacy Mode, Cursor Theme, Mod Packs & Named Profiles
    pub roblox_channel: String,
    pub hide_server_ip: bool,
    pub cursor_theme: CursorTheme,
    pub custom_cursor_path: Option<String>,
    #[serde(default)]
    pub custom_cursor_hotspot_mode: CursorHotspotMode,
    #[serde(default)]
    pub custom_cursor_hotspot_x: f32,
    #[serde(default)]
    pub custom_cursor_hotspot_y: f32,
    #[serde(default)]
    pub custom_cursor_size_px: u32,
    #[serde(default)]
    pub custom_cursor_frame_index: usize,
    #[serde(default)]
    pub custom_cursor_themes: Vec<CustomCursorTheme>,
    #[serde(default)]
    pub active_custom_cursor_theme_id: Option<String>,
    #[serde(default)]
    pub cursor_maker_spec: crate::mods::cursor_studio::CursorMakerSpec,
    pub disabled_mod_packs: Vec<String>,
    pub mod_pack_order: Vec<String>,
    pub apply_mods_to_studio: bool,
    pub active_profile_name: Option<String>,

    // Notification HUD Timing, Corner, Map/Flag Customization + Tray Window Close Behavior
    pub overlay_duration_secs: f32,
    pub overlay_position: OverlayPosition,
    #[serde(default)]
    pub overlay_globe_style: OverlayGlobeStyle,
    #[serde(default = "default_true")]
    pub overlay_show_map: bool,
    #[serde(default)]
    pub overlay_map_custom_zoom: Option<f32>,
    #[serde(default = "default_true")]
    pub overlay_show_state_borders: bool,
    #[serde(default = "default_true")]
    pub overlay_show_grid_lines: bool,
    #[serde(default = "default_true")]
    pub overlay_show_flags: bool,
    #[serde(default = "default_true")]
    pub overlay_show_formal_country_name: bool,
    #[serde(default = "default_true")]
    pub overlay_show_formal_state_name: bool,
    #[serde(default = "default_true")]
    pub overlay_show_coordinates: bool,
    #[serde(default = "default_one_f32")]
    pub overlay_beacon_pulse_speed: f32,
    #[serde(default = "default_one_f32")]
    pub overlay_beacon_scale: f32,
    pub close_to_tray: bool,

    // Display Language & Automatic Windows Display Language Sync
    #[serde(default = "default_true")]
    pub auto_sync_windows_language: bool,
    #[serde(default)]
    pub ui_language: crate::ui::i18n::AppLanguage,

    // UI Visual Theme, Custom Themes (GIF/Image + Deterministic Effects) & Ambient Artwork
    pub ui_theme: UiTheme,
    pub theme_ambient_effects: bool,
    #[serde(default)]
    pub custom_themes: Vec<CustomTheme>,
    #[serde(default)]
    pub active_custom_theme_id: Option<String>,

    // M1: Per-Game Auto-Profiles (PlaceId -> saved profile name) & Player Update Retention
    pub place_profile_rules: std::collections::BTreeMap<u64, String>,
    pub auto_pin_on_update: bool,

    // M2: Window Geometry, Startup Tab Persistence, UI Scale & Compact Density
    pub window_x: Option<f32>,
    pub window_y: Option<f32>,
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    #[serde(default, deserialize_with = "deserialize_startup_tab")]
    pub startup_tab: StartupTab,
    pub last_active_tab: Option<String>,
    #[serde(default = "default_ui_scale", deserialize_with = "deserialize_ui_scale")]
    pub ui_scale: f32,
    pub compact_density: bool,
    #[serde(default)]
    pub window_layout: WindowLayout,
    #[serde(default = "default_true")]
    pub subtle_bg_pattern: bool,

    // M5: Selective & Automatic Cache/Log Maintenance + High-Ping Alert Threshold
    #[serde(default = "default_true")]
    pub clean_logs: bool,
    #[serde(default = "default_true")]
    pub clean_http_cache: bool,
    #[serde(default = "default_true")]
    pub clean_crash_dumps: bool,
    #[serde(default = "default_log_retention_days")]
    pub log_retention_days: u32,
    #[serde(default)]
    pub auto_clean_on_launch: bool,
    #[serde(default)]
    pub auto_clean_on_exit: bool,
    #[serde(default = "default_high_ping_threshold")]
    pub high_ping_alert_threshold_ms: u32,

    // M6: Granular Discord Rich Presence Privacy & Studio Controls
    #[serde(default)]
    pub discord_hide_experience_name: bool,
    #[serde(default)]
    pub discord_hide_join_button: bool,
    #[serde(default)]
    pub discord_studio_detail: String,
    #[serde(default = "default_true")]
    pub discord_enable_studio_rpc: bool,

    // Zero-Downgrade Deterministic FPS & Frametime Runtime (Player + Studio)
    #[serde(default = "default_true")]
    pub pin_p_cores_enabled: bool,
    #[serde(default = "default_true")]
    pub sub_ms_timer_enabled: bool,
    #[serde(default = "default_true")]
    pub protect_memory_priority: bool,
    #[serde(default = "default_true")]
    pub auto_best_performance_power: bool,
    #[serde(default = "default_true")]
    pub gpu_driver_max_perf_enabled: bool,
    #[serde(default = "default_true")]
    pub gpu_low_latency_enabled: bool,
    #[serde(default = "default_gpu_low_latency_mode")]
    pub gpu_low_latency_mode: GpuLowLatencyMode,
    #[serde(default = "default_true")]
    pub enforce_dedicated_gpu: bool,
    #[serde(default)]
    pub disable_mouse_accel_while_playing: bool,
    #[serde(default)]
    pub vrr_low_latency_cap_enabled: bool,
    #[serde(default = "default_true")]
    pub clean_conflicting_fullscreen_compat: bool,
    #[serde(default = "default_true")]
    pub auto_windows_game_mode: bool,
    #[serde(default = "default_true")]
    pub vulkan_dxgi_layered_present: bool,

    // Experimental: Monitor-Hz Hardware-Paced Click-Through Cursor Overlay (Roblox Studio Only)
    #[serde(default)]
    pub monitor_hz_cursor_overlay: bool,
    // Automatic local crash reports for Roblox Player, Roblox Studio, and OxideStrap panics
    #[serde(default = "default_true")]
    pub enable_crash_reports: bool,
    // Automatic background submission of privacy-redacted crash reports to OxideStrap's D1 inbox
    #[serde(default = "default_true")]
    pub auto_send_crash_reports: bool,
    /// One-time migration flag ensuring existing users upgrading from <= v0.8.0 have
    /// automatic crash report submission enabled once, while permanently honoring any
    /// subsequent user opt-out across restarts.
    #[serde(default)]
    pub auto_send_crash_reports_migrated_v2: bool,

    // Optional RuStudio Fast Editor integration for Roblox Studio launches & website Edit URIs
    #[serde(default)]
    pub use_rustudio_for_studio: bool,
    #[serde(default)]
    pub rustudio_exe_path: Option<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            target_fps: 240,
            rendering_api: RenderingApi::Direct3D11,
            lighting_technology: LightingTech::Default,
            enable_discord_rpc: true,
            discord_client_id: "1005469189907173486".to_string(),
            multi_instance_enabled: false,
            fast_launch_cache_enabled: true,
            autosave_enabled: true,
            enable_server_notification: true,
            server_notify_windows_toast: false,
            server_notify_top_right_overlay: true,
            custom_flags: HashMap::new(),
            donation_url: "https://ko-fi.com/oxidestrap".to_string(),
            github_repo: "AndrewPoke1232/oxidestrap".to_string(),

            // Performance
            texture_quality: TextureQuality::Default,
            msaa_antialiasing: MsaaLevel::Default,
            disable_post_fx: false,
            disable_terrain_grass: false,
            high_priority_process: true,
            high_res_timer_enabled: true,

            // Nostalgia
            menu_style: MenuStyle::Default,
            classic_bubble_chat: false,
            disable_facial_animation: false,

            // Replication & Network
            physics_send_rate: PhysicsSendRate::Default,
            network_prediction_mode: NetworkPredictionMode::Default,
            high_throughput_packets: false,
            active_network_boost: None,

            // Asset & Mod Customization
            font_theme: FontTheme::Default,
            custom_font_path: None,
            sound_theme: SoundTheme::Default,
            custom_sound_path: None,

            // Process & Crash Handling
            disable_crash_handler: false,

            // Notification & Update Automation
            auto_alert_roblox_update: true,
            auto_update_roblox_player: true,
            auto_update_roblox_studio: true,

            // Independent Studio Flags & Player Version Pinning
            studio_custom_flags: HashMap::new(),
            pinned_player_version: None,

            // Smart Hardware-Aware FPS Maximizer State
            smart_fps_backup: None,
            smart_fps_summary: None,

            // FastFlags Live Code Editor Scroll & Persistent Highlight Preferences
            auto_scroll_on_engine_boost: true,
            highlight_updated_flags: true,

            // OxideStrap Self-Update & Protocol Registration Preferences
            auto_check_launcher_updates: true,
            auto_update_oxidestrap: true,
            splash_auto_launch_after_update: true,
            skip_splash_when_up_to_date: false,
            register_player_protocol: true,
            register_studio_protocol: true,
            skipped_launcher_version: None,

            // Deployment Channel, Privacy Mode, Cursor Theme, Mod Packs & Named Profiles
            roblox_channel: "LIVE".to_string(),
            hide_server_ip: false,
            cursor_theme: CursorTheme::Default,
            custom_cursor_path: None,
            custom_cursor_hotspot_mode: CursorHotspotMode::Auto,
            custom_cursor_hotspot_x: 0.0,
            custom_cursor_hotspot_y: 0.0,
            custom_cursor_size_px: 0,
            custom_cursor_frame_index: 0,
            custom_cursor_themes: Vec::new(),
            active_custom_cursor_theme_id: None,
            cursor_maker_spec: crate::mods::cursor_studio::CursorMakerSpec::default(),
            disabled_mod_packs: Vec::new(),
            mod_pack_order: Vec::new(),
            apply_mods_to_studio: false,
            active_profile_name: None,

            // Notification HUD Timing, Corner, Map/Flag Customization + Tray Window Close Behavior
            overlay_duration_secs: 4.5,
            overlay_position: OverlayPosition::TopRight,
            overlay_globe_style: OverlayGlobeStyle::WorldGlobe,
            overlay_show_map: true,
            overlay_map_custom_zoom: None,
            overlay_show_state_borders: true,
            overlay_show_grid_lines: true,
            overlay_show_flags: true,
            overlay_show_formal_country_name: true,
            overlay_show_formal_state_name: true,
            overlay_show_coordinates: true,
            overlay_beacon_pulse_speed: 1.0,
            overlay_beacon_scale: 1.0,
            close_to_tray: false,

            // Display Language & Automatic Windows Language Sync (on by default)
            auto_sync_windows_language: true,
            ui_language: crate::ui::i18n::AppLanguage::English,

            // UI Visual Theme & Ambient Artwork Effects
            ui_theme: UiTheme::OxideMidnight,
            theme_ambient_effects: true,
            custom_themes: Vec::new(),
            active_custom_theme_id: None,

            // M1: Per-Game Auto-Profiles & Player Update Retention
            place_profile_rules: std::collections::BTreeMap::new(),
            auto_pin_on_update: true,

            // M2: Window Geometry, Startup Tab Persistence, UI Scale & Compact Density
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            startup_tab: StartupTab::RememberLast,
            last_active_tab: None,
            ui_scale: 1.0,
            compact_density: false,
            window_layout: WindowLayout::LeftSidebar,
            subtle_bg_pattern: true,

            // M5: Selective & Automatic Cache/Log Maintenance + High-Ping Alert Threshold
            clean_logs: true,
            clean_http_cache: true,
            clean_crash_dumps: true,
            log_retention_days: 1,
            auto_clean_on_launch: false,
            auto_clean_on_exit: false,
            high_ping_alert_threshold_ms: 150,

            // M6: Granular Discord Rich Presence Privacy & Studio Controls
            discord_hide_experience_name: false,
            discord_hide_join_button: false,
            discord_studio_detail: String::new(),
            discord_enable_studio_rpc: true,

            // Zero-Downgrade Deterministic FPS & Frametime Runtime
            pin_p_cores_enabled: true,
            sub_ms_timer_enabled: true,
            protect_memory_priority: true,
            auto_best_performance_power: true,
            gpu_driver_max_perf_enabled: true,
            gpu_low_latency_enabled: true,
            gpu_low_latency_mode: GpuLowLatencyMode::Ultra,
            enforce_dedicated_gpu: true,
            disable_mouse_accel_while_playing: false,
            vrr_low_latency_cap_enabled: false,
            clean_conflicting_fullscreen_compat: true,
            auto_windows_game_mode: true,
            vulkan_dxgi_layered_present: true,
            monitor_hz_cursor_overlay: false,
            enable_crash_reports: true,
            auto_send_crash_reports: true,
            auto_send_crash_reports_migrated_v2: true,
            use_rustudio_for_studio: false,
            rustudio_exe_path: None,
        }
    }
}

impl AppConfig {
    /// Returns the effective GPU driver low-latency tier, keeping legacy
    /// `gpu_low_latency_enabled = false` configs and tests cleanly mapped to `Off`.
    pub fn effective_gpu_low_latency_mode(&self) -> GpuLowLatencyMode {
        if !self.gpu_low_latency_enabled {
            GpuLowLatencyMode::Off
        } else {
            self.gpu_low_latency_mode
        }
    }

    pub fn set_gpu_low_latency_mode(&mut self, mode: GpuLowLatencyMode) {
        self.gpu_low_latency_mode = mode;
        self.gpu_low_latency_enabled = mode != GpuLowLatencyMode::Off;
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ServerStatus {
    NotRunning,
    InMenu,
    Connecting,
    InGame,
}

impl Default for ServerStatus {
    fn default() -> Self {
        ServerStatus::NotRunning
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerHistoryEntry {
    pub place_id: Option<u64>,
    pub job_id: Option<String>,
    #[serde(default)]
    pub game_name: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    pub server_ip: String,
    pub location: String,
    pub ping_ms: Option<u32>,
    pub timestamp: u64,
    #[serde(default = "default_visit_count")]
    pub visit_count: u32,
    #[serde(default)]
    pub best_ping_ms: Option<u32>,
}

impl Default for ServerHistoryEntry {
    fn default() -> Self {
        Self {
            place_id: None,
            job_id: None,
            game_name: None,
            username: None,
            server_ip: String::new(),
            location: String::new(),
            ping_ms: None,
            timestamp: 0,
            visit_count: 1,
            best_ping_ms: None,
        }
    }
}

impl ServerHistoryEntry {
    pub fn entry_key(&self) -> String {
        format!(
            "{}|{}",
            self.server_ip,
            self.job_id.as_deref().unwrap_or("")
        )
    }

    pub fn stable_id(&self) -> String {
        if let Some(jid) = self
            .job_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            format!("job:{}", jid.to_ascii_lowercase())
        } else {
            format!("ip:{}|{}", self.place_id.unwrap_or(0), self.server_ip)
        }
    }

    /// Returns true when `self` represents the same game server instance as `(server_ip, place_id, job_id)`.
    /// Matches identical non-empty `job_id` across Roblox relay IP rotations, or matching `server_ip` when `job_id`
    /// is missing on either side and `place_id` does not conflict.
    pub fn server_identity_matches(
        &self,
        server_ip: &str,
        place_id: Option<u64>,
        job_id: Option<&str>,
    ) -> bool {
        let self_jid = self.job_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let new_jid = job_id.map(str::trim).filter(|s| !s.is_empty());

        if let (Some(a), Some(b)) = (self_jid, new_jid) {
            return a.eq_ignore_ascii_case(b);
        }

        if self.server_ip == server_ip {
            if let (Some(p1), Some(p2)) = (self.place_id, place_id) {
                if p1 != p2 {
                    return false;
                }
            }
            return true;
        }

        false
    }

    pub fn display_game_name(&self) -> String {
        if let Some(ref name) = self.game_name {
            if !name.trim().is_empty() {
                return name.trim().to_string();
            }
        }
        if let Some(pid) = self.place_id {
            if let Some(cached) = crate::launcher::server_tracker::ServerTracker::get_cached_game_name(Some(pid)) {
                return cached;
            }
            return format!("Roblox Experience (Place #{})", pid);
        }
        "Roblox Experience".to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct AutoProfileRestoreState {
    pub original_config: AppConfig,
    pub active_pids: Vec<u32>,
    #[serde(default)]
    pub pending_launcher_pids: Vec<u32>,
    pub last_applied_profile: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PlainReleaseNoteItem {
    pub tag: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PostUpdateReleaseNotes {
    pub from_version: Option<String>,
    pub to_version: String,
    pub release_url: String,
    pub raw_body: String,
    pub items: Vec<PlainReleaseNoteItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct AppState {
    pub cached_version_guid: Option<String>,
    pub cached_version_dir: Option<PathBuf>,
    pub last_version_check: u64,
    pub is_installed: bool,
    pub last_place_id: Option<u64>,
    pub last_job_id: Option<String>,
    pub last_notified_roblox_version: Option<String>,
    pub last_notified_studio_version: Option<String>,
    pub cached_studio_dir: Option<PathBuf>,
    pub cached_studio_exe: Option<PathBuf>,
    pub cached_studio_version: Option<String>,
    #[serde(default)]
    pub last_studio_version_check: u64,
    #[serde(default)]
    pub cached_versions_dir_mtime_ms: Option<u64>,
    #[serde(default)]
    pub cached_studio_versions_dir_mtime_ms: Option<u64>,
    #[serde(default)]
    pub cached_gpu_sync_sig: Option<String>,
    #[serde(default)]
    pub cached_gpu_sync_at: u64,
    #[serde(default)]
    pub server_history: Vec<ServerHistoryEntry>,
    #[serde(default)]
    pub favorite_servers: std::collections::HashSet<String>,
    #[serde(default)]
    pub server_notes: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub last_auto_removed_server_notice: Option<(String, u64)>,
    #[serde(default)]
    pub auto_profile_restore: Option<AutoProfileRestoreState>,
    #[serde(default)]
    pub previous_player_version: Option<String>,
    #[serde(default)]
    pub managed_custom_flag_keys: Vec<String>,
    #[serde(default)]
    pub saved_power_overlay_guid: Option<String>,
    #[serde(default)]
    pub saved_power_scheme_guid: Option<String>,
    #[serde(default)]
    pub power_mode_managed_by_oxidestrap: bool,
    #[serde(default)]
    pub saved_amd_adlx_snapshot: Option<AmdAdlxSessionSnapshot>,
    #[serde(default)]
    pub previous_mouse_params: Option<[u32; 3]>,
    #[serde(default)]
    pub previous_game_mode_enabled: Option<u32>,
    #[serde(default)]
    pub game_mode_managed_by_oxidestrap: bool,
    #[serde(default)]
    pub cached_version_channel: Option<String>,
    #[serde(default)]
    pub last_unread_crash_report_id: Option<String>,
    #[serde(default)]
    pub vc_runtime_prompt_dismissed: bool,
    #[serde(default)]
    pub first_install_prompt_completed: bool,
    #[serde(default)]
    pub last_oxidestrap_update_check: u64,
    #[serde(default)]
    pub last_seen_oxidestrap_version: Option<String>,
    #[serde(default)]
    pub pending_post_update_notes: Option<PostUpdateReleaseNotes>,
    #[serde(default)]
    pub last_release_notes_cache: Option<PostUpdateReleaseNotes>,
    #[serde(skip)]
    pub last_server_ip: Option<String>,
    #[serde(skip)]
    pub last_server_location: Option<String>,
    #[serde(skip)]
    pub last_server_ping: Option<u32>,
    #[serde(skip)]
    pub server_status: ServerStatus,
}

pub struct Paths;

#[cfg(test)]
thread_local! {
    static TEST_SERVER_STATE_PATH: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    static TEST_CONFIG_PATH: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    static TEST_CONFIG_BACKUP_PATH: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    static TEST_OXIDESTRAP_DIR: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    static TEST_ROBLOX_STUDIO_DIR: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
    static TEST_ROBLOX_VERSIONS_DIR: std::cell::RefCell<Option<PathBuf>> = std::cell::RefCell::new(None);
}

static INTRA_CONFIG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

thread_local! {
    static CONFIG_LOCK_REENTRANT_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CONFIG_LOCK_REENTRANT_LOCKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Named Win32 mutex and intra-process lock for coordinating concurrent config/state access
/// across OxideStrap GUI, splash screen, tray, and watcher processes without sharing violations.
/// Thread-local re-entrant so nested acquisitions on the same thread never deadlock.
pub struct ConfigFileLock {
    _intra_guard: Option<std::sync::MutexGuard<'static, ()>>,
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(windows)]
    acquired: bool,
    #[allow(dead_code)]
    locked: bool,
}

impl ConfigFileLock {
    const DEFAULT_WAIT_MS: u32 = 15_000;

    pub fn acquire() -> Self {
        let depth = CONFIG_LOCK_REENTRANT_DEPTH.with(|d| d.get());
        if depth > 0 {
            CONFIG_LOCK_REENTRANT_DEPTH.with(|d| d.set(depth + 1));
            let locked = CONFIG_LOCK_REENTRANT_LOCKED.with(|l| l.get());
            return ConfigFileLock {
                _intra_guard: None,
                #[cfg(windows)]
                handle: std::ptr::null_mut(),
                #[cfg(windows)]
                acquired: false,
                locked,
            };
        }

        let guard = INTRA_CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
            let name: Vec<u16> = "Local\\OxideStrap_ConfigFile_Lock\0".encode_utf16().collect();
            unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
                let mut acquired = false;
                if !handle.is_null() {
                    let res = WaitForSingleObject(handle, Self::DEFAULT_WAIT_MS);
                    // 0 = WAIT_OBJECT_0, 0x80 = WAIT_ABANDONED
                    if res == 0 || res == 0x80 {
                        acquired = true;
                    }
                }
                CONFIG_LOCK_REENTRANT_DEPTH.with(|d| d.set(1));
                CONFIG_LOCK_REENTRANT_LOCKED.with(|l| l.set(acquired));
                ConfigFileLock {
                    _intra_guard: Some(guard),
                    handle,
                    acquired,
                    locked: acquired,
                }
            }
        }
        #[cfg(not(windows))]
        {
            CONFIG_LOCK_REENTRANT_DEPTH.with(|d| d.set(1));
            CONFIG_LOCK_REENTRANT_LOCKED.with(|l| l.set(true));
            ConfigFileLock {
                _intra_guard: Some(guard),
                locked: true,
            }
        }
    }

    /// Attempts to acquire both intra-process and cross-process config locks within `timeout_ms`.
    /// Returns `None` if the lock could not be acquired in time rather than proceeding unlocked.
    #[allow(dead_code)]
    pub fn try_acquire(timeout_ms: u32) -> Option<Self> {
        let depth = CONFIG_LOCK_REENTRANT_DEPTH.with(|d| d.get());
        if depth > 0 {
            if !CONFIG_LOCK_REENTRANT_LOCKED.with(|l| l.get()) {
                return None;
            }
            CONFIG_LOCK_REENTRANT_DEPTH.with(|d| d.set(depth + 1));
            return Some(ConfigFileLock {
                _intra_guard: None,
                #[cfg(windows)]
                handle: std::ptr::null_mut(),
                #[cfg(windows)]
                acquired: false,
                locked: true,
            });
        }

        let start = std::time::Instant::now();
        let budget = std::time::Duration::from_millis(timeout_ms as u64);
        let guard = loop {
            match INTRA_CONFIG_LOCK.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if start.elapsed() >= budget {
                        return None;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
        };

        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
            let remaining_ms = budget
                .saturating_sub(start.elapsed())
                .as_millis()
                .min(u32::MAX as u128) as u32;
            let name: Vec<u16> = "Local\\OxideStrap_ConfigFile_Lock\0".encode_utf16().collect();
            unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
                if handle.is_null() {
                    return None;
                }
                let res = WaitForSingleObject(handle, remaining_ms);
                if res == 0 || res == 0x80 {
                    CONFIG_LOCK_REENTRANT_DEPTH.with(|d| d.set(1));
                    CONFIG_LOCK_REENTRANT_LOCKED.with(|l| l.set(true));
                    Some(ConfigFileLock {
                        _intra_guard: Some(guard),
                        handle,
                        acquired: true,
                        locked: true,
                    })
                } else {
                    CloseHandle(handle);
                    None
                }
            }
        }
        #[cfg(not(windows))]
        {
            CONFIG_LOCK_REENTRANT_DEPTH.with(|d| d.set(1));
            CONFIG_LOCK_REENTRANT_LOCKED.with(|l| l.set(true));
            Some(ConfigFileLock {
                _intra_guard: Some(guard),
                locked: true,
            })
        }
    }

    #[allow(dead_code)]
    pub fn is_locked(&self) -> bool {
        self.locked
    }
}

impl Drop for ConfigFileLock {
    fn drop(&mut self) {
        let next_depth = CONFIG_LOCK_REENTRANT_DEPTH.with(|d| {
            let cur = d.get();
            let next = cur.saturating_sub(1);
            d.set(next);
            next
        });
        if next_depth == 0 {
            CONFIG_LOCK_REENTRANT_LOCKED.with(|l| l.set(false));
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Threading::ReleaseMutex;
            unsafe {
                if !self.handle.is_null() {
                    if self.acquired {
                        ReleaseMutex(self.handle);
                    }
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

fn make_atomic_temp_path(target_path: &std::path::Path, counter: u64) -> PathBuf {
    let orig_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("oxidestrap");
    let tmp_name = format!("{}.tmp.{}.{}", orig_name, std::process::id(), counter);
    match target_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
}

struct TempFileCleanupGuard {
    path: PathBuf,
    armed: bool,
}

impl TempFileCleanupGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFileCleanupGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn replace_file_atomic_once(tmp_path: &std::path::Path, target_path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let src_w: Vec<u16> = tmp_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dst_w: Vec<u16> = target_path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let ok = unsafe {
            MoveFileExW(
                src_w.as_ptr(),
                dst_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(not(windows))]
    {
        fs::rename(tmp_path, target_path)
    }
}

fn atomic_write_bytes_inner(
    target_path: &std::path::Path,
    content: &[u8],
    fsync: bool,
) -> std::io::Result<()> {
    if let Some(parent) = target_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = make_atomic_temp_path(target_path, count);
    let mut cleanup = TempFileCleanupGuard::new(tmp_path.clone());

    {
        use std::io::Write;
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(content)?;
        if fsync {
            file.sync_all()?;
        }
    }

    // Exponential backoff (~12 attempts totaling ~600ms) for transient Windows AV/handle locks.
    // Never falls back to destructive in-place `fs::write` truncation.
    const BACKOFF_MS: [u64; 12] = [5, 10, 15, 25, 40, 55, 70, 80, 90, 100, 110, 0];
    let mut last_err: Option<std::io::Error> = None;
    for (idx, &sleep_ms) in BACKOFF_MS.iter().enumerate() {
        match replace_file_atomic_once(&tmp_path, target_path) {
            Ok(()) => {
                cleanup.disarm();
                return Ok(());
            }
            Err(e) => {
                last_err = Some(e);
                if idx + 1 < BACKOFF_MS.len() && sleep_ms > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
                }
            }
        }
    }

    Err(last_err.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("Failed to atomically replace {:?}", target_path),
        )
    }))
}

/// Atomically writes raw bytes to a target file using a unique sibling temp file,
/// physical disk sync (`sync_all`), and atomic `MoveFileExW` replacement.
pub fn atomic_write_bytes(target_path: &std::path::Path, content: &[u8]) -> std::io::Result<()> {
    atomic_write_bytes_inner(target_path, content, true)
}

/// Atomically writes content to a target file using a unique process-isolated temp file,
/// physical disk sync (`sync_all`), and atomic rename.
pub fn atomic_write_file(target_path: &std::path::Path, content: &str) -> std::io::Result<()> {
    atomic_write_bytes_inner(target_path, content.as_bytes(), true)
}

/// Atomically writes content using a temp file and atomic rename without calling `sync_all`.
/// Suitable for redundant backup files (such as `config.json.bak`) where the primary file is
/// already crash-safely flushed with `sync_all`.
pub fn atomic_write_file_nosync(
    target_path: &std::path::Path,
    content: &str,
) -> std::io::Result<()> {
    atomic_write_bytes_inner(target_path, content.as_bytes(), false)
}

/// Strictly atomically writes content to a target file, propagating any write/rename failure.
pub fn atomic_write_file_strict(target_path: &std::path::Path, content: &str) -> Result<(), String> {
    atomic_write_bytes_inner(target_path, content.as_bytes(), true)
        .map_err(|e| format!("Failed to atomically replace {:?}: {}", target_path, e))
}

impl Paths {
    pub fn local_app_data() -> PathBuf {
        std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("C:\\Users\\Default\\AppData\\Local"))
    }

    #[cfg(test)]
    pub fn set_test_oxidestrap_dir(path: Option<PathBuf>) {
        TEST_OXIDESTRAP_DIR.with(|p| *p.borrow_mut() = path);
    }

    pub fn oxidestrap_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir;
            }
        }
        Self::local_app_data().join("OxideStrap")
    }

    #[cfg(test)]
    pub fn set_test_config_path(path: Option<PathBuf>) {
        let backup = path.as_ref().map(|p| p.with_extension("json.bak"));
        TEST_CONFIG_PATH.with(|p| *p.borrow_mut() = path);
        TEST_CONFIG_BACKUP_PATH.with(|p| *p.borrow_mut() = backup);
    }

    fn test_harness_sandbox_dir() -> PathBuf {
        if let Some(dir) = std::env::var_os("OXIDESTRAP_TEST_SANDBOX_DIR") {
            if !dir.is_empty() {
                return PathBuf::from(dir);
            }
        }
        std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()))
    }

    pub fn config_file() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(path) = TEST_CONFIG_PATH.with(|p| p.borrow().clone()) {
                return path;
            }
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("config.json");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("config.json");
        }
        Self::oxidestrap_dir().join("config.json")
    }

    pub fn config_backup_file() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(path) = TEST_CONFIG_BACKUP_PATH.with(|p| p.borrow().clone()) {
                return path;
            }
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("config.json.bak");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("config.json.bak");
        }
        Self::oxidestrap_dir().join("config.json.bak")
    }

    pub fn state_file() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("state.json");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("state.json");
        }
        Self::oxidestrap_dir().join("state.json")
    }

    pub fn state_backup_file() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("state.json.bak");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("state.json.bak");
        }
        Self::oxidestrap_dir().join("state.json.bak")
    }

    #[cfg(test)]
    pub fn set_test_server_state_path(path: Option<PathBuf>) {
        TEST_SERVER_STATE_PATH.with(|p| *p.borrow_mut() = path);
    }

    pub fn server_state_file() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(path) = TEST_SERVER_STATE_PATH.with(|p| p.borrow().clone()) {
                return path;
            }
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("active_server.json");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("active_server.json");
        }
        Self::oxidestrap_dir().join("active_server.json")
    }

    pub fn datacenter_cache_file() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("datacenter_cache.json");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("datacenter_cache.json");
        }
        Self::oxidestrap_dir().join("datacenter_cache.json")
    }

    pub fn mods_dir() -> PathBuf {
        Self::oxidestrap_dir().join("mods")
    }

    pub fn mod_packs_dir() -> PathBuf {
        Self::mods_dir().join("packs")
    }

    pub fn profiles_dir() -> PathBuf {
        Self::oxidestrap_dir().join("profiles")
    }

    pub fn themes_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("themes");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("themes");
        }
        Self::oxidestrap_dir().join("themes")
    }

    pub fn cursors_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("cursors");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("cursors");
        }
        Self::oxidestrap_dir().join("cursors")
    }

    pub fn crash_reports_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("crash_reports");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("crash_reports");
        }
        Self::oxidestrap_dir().join("crash_reports")
    }

    pub fn rbxm_workspace_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("rbxm_workspace");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("rbxm_workspace");
        }
        Self::oxidestrap_dir().join("rbxm_workspace")
    }

    pub fn roblox_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("_test_roblox");
            }
        }
        Self::local_app_data().join("Roblox")
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn set_test_roblox_versions_dir(path: Option<PathBuf>) {
        TEST_ROBLOX_VERSIONS_DIR.with(|p| *p.borrow_mut() = path);
    }

    pub fn has_test_roblox_versions_dir() -> bool {
        #[cfg(test)]
        {
            return TEST_ROBLOX_VERSIONS_DIR.with(|d| d.borrow().is_some());
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    pub fn roblox_versions_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_ROBLOX_VERSIONS_DIR.with(|d| d.borrow().clone()) {
                return dir;
            }
        }
        Self::roblox_dir().join("Versions")
    }

    pub fn bloxstrap_versions_dir() -> PathBuf {
        Self::local_app_data().join("Bloxstrap").join("Versions")
    }

    pub fn roblox_logs_dir() -> PathBuf {
        let standard_logs = Self::roblox_dir().join("logs");
        if standard_logs.exists() {
            return standard_logs;
        }
        let bloxstrap_logs = Self::local_app_data().join("Bloxstrap").join("Logs");
        if bloxstrap_logs.exists() {
            return bloxstrap_logs;
        }
        standard_logs
    }

    pub fn roblox_client_settings_file() -> PathBuf {
        Self::roblox_dir().join("ClientSettings").join("ClientAppSettings.json")
    }

    #[cfg(test)]
    pub fn set_test_roblox_studio_dir(path: Option<PathBuf>) {
        TEST_ROBLOX_STUDIO_DIR.with(|p| *p.borrow_mut() = path);
    }

    pub fn has_test_roblox_studio_dir() -> bool {
        #[cfg(test)]
        {
            return TEST_ROBLOX_STUDIO_DIR.with(|d| d.borrow().is_some());
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    #[allow(dead_code)]
    pub fn roblox_studio_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_ROBLOX_STUDIO_DIR.with(|d| d.borrow().clone()) {
                return dir;
            }
        }
        Self::local_app_data().join("Roblox Studio")
    }

    #[allow(dead_code)]
    pub fn roblox_studio_exe() -> PathBuf {
        Self::roblox_studio_dir().join("RobloxStudioBeta.exe")
    }

    #[allow(dead_code)]
    pub fn roblox_studio_client_settings_file() -> PathBuf {
        Self::roblox_studio_dir().join("ClientSettings").join("ClientAppSettings.json")
    }

    pub fn studio_flags_file() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("studio_flags.json");
            }
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return Self::test_harness_sandbox_dir().join("studio_flags.json");
        }
        Self::oxidestrap_dir().join("studio_flags.json")
    }

    #[allow(dead_code)]
    pub fn version_client_settings_file(version_dir: &std::path::Path) -> PathBuf {
        version_dir.join("ClientSettings").join("ClientAppSettings.json")
    }

    pub fn bloxstrap_dir() -> PathBuf {
        #[cfg(test)]
        {
            if let Some(dir) = TEST_OXIDESTRAP_DIR.with(|d| d.borrow().clone()) {
                return dir.join("_test_bloxstrap");
            }
        }
        Self::local_app_data().join("Bloxstrap")
    }

    pub fn bloxstrap_modifications_client_settings_file() -> PathBuf {
        Self::bloxstrap_dir().join("Modifications").join("ClientSettings").join("ClientAppSettings.json")
    }

    pub fn oxidestrap_mods_client_settings_file() -> PathBuf {
        Self::mods_dir().join("ClientSettings").join("ClientAppSettings.json")
    }

    pub fn icon_png_file() -> PathBuf {
        Self::oxidestrap_dir().join("icon.png")
    }

    pub fn icon_ico_file() -> PathBuf {
        Self::oxidestrap_dir().join("icon.ico")
    }

    pub fn clean_stale_app_artifacts_in(
        dir: &std::path::Path,
        min_tmp_age: std::time::Duration,
    ) -> usize {
        let mut cleaned = 0;
        let now = std::time::SystemTime::now();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                let is_old_bin = (name.starts_with("OxideStrap.old_")
                    || name.starts_with("OxideStrap.old.")
                    || name.starts_with("OxideStrap.exe.old.")
                    || name.ends_with(".old"))
                    && !name.ends_with(".tmp");
                let is_temp_state = (name.starts_with("OxideStrap.old_") && name.ends_with(".tmp"))
                    || (name.starts_with("OxideStrap.new.") && name.ends_with(".tmp"))
                    || (name.contains(".tmp.")
                        && (name.starts_with("state.tmp.")
                            || name.starts_with("state.json.tmp.")
                            || name.starts_with("state.json.bak.tmp.")
                            || name.starts_with("config.tmp.")
                            || name.starts_with("config.json.tmp.")
                            || name.starts_with("config.json.bak.tmp.")
                            || name.starts_with("studio_flags.tmp.")
                            || name.starts_with("studio_flags.json.tmp.")
                            || name.starts_with("active_server.tmp.")
                            || name.starts_with("active_server.json.tmp.")
                            || name.starts_with("datacenter_cache.tmp.")
                            || name.starts_with("datacenter_cache.json.tmp.")
                            || name.starts_with("icon.png.tmp.")
                            || name.starts_with("icon.ico.tmp.")));
                if !is_old_bin && !is_temp_state {
                    continue;
                }
                let old_enough = if min_tmp_age.is_zero() {
                    true
                } else {
                    entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|m| now.duration_since(m).ok())
                        .map_or(false, |age| age >= min_tmp_age)
                };
                if old_enough && fs::remove_file(&path).is_ok() {
                    cleaned += 1;
                }
            }
        }
        cleaned
    }

    fn sync_embedded_asset(path: &std::path::Path, expected: &[u8]) {
        if fs::read(path).map_or(true, |b| b.as_slice() != expected) {
            let _ = atomic_write_bytes(path, expected);
        }
    }

    pub fn ensure_directories() -> std::io::Result<()> {
        static ENSURED_DIR: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

        let root_dir = Self::oxidestrap_dir();
        {
            let guard = ENSURED_DIR.lock().unwrap_or_else(|e| e.into_inner());
            if guard.as_ref() == Some(&root_dir)
                && root_dir.is_dir()
                && root_dir.join("mods").is_dir()
            {
                return Ok(());
            }
        }

        fs::create_dir_all(&root_dir)?;
        fs::create_dir_all(Self::profiles_dir())?;
        fs::create_dir_all(Self::themes_dir())?;
        fs::create_dir_all(Self::cursors_dir())?;
        fs::create_dir_all(Self::crash_reports_dir())?;
        fs::create_dir_all(Self::mods_dir())?;
        fs::create_dir_all(Self::mod_packs_dir())?;
        fs::create_dir_all(Self::mods_dir().join("content").join("sounds"))?;
        fs::create_dir_all(Self::mods_dir().join("content").join("textures"))?;
        fs::create_dir_all(Self::mods_dir().join("content").join("fonts"))?;
        fs::create_dir_all(Self::mods_dir().join("ClientSettings"))?;

        // Keep persistent icon assets synced with the embedded binary assets on upgrade
        Self::sync_embedded_asset(&Self::icon_png_file(), crate::assets::ICON_PNG);
        Self::sync_embedded_asset(&Self::icon_ico_file(), crate::assets::ICON_ICO);

        // Clean up any stale temporary update binaries (.old.*, .old_*) and orphaned temp files
        let _ = Self::clean_stale_app_artifacts_in(
            &root_dir,
            std::time::Duration::from_secs(30),
        );

        let mut guard = ENSURED_DIR.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(root_dir);
        Ok(())
    }
}

enum ReadFileOutcome {
    Missing,
    Ok(String),
    Empty,
    IoTransient(std::io::Error),
}

fn read_text_with_retry(path: &std::path::Path) -> ReadFileOutcome {
    const RETRY_MS: [u64; 10] = [5, 10, 15, 25, 40, 50, 60, 75, 90, 0];
    let mut saw_empty = false;
    let mut last_err: Option<std::io::Error> = None;

    for (idx, &sleep_ms) in RETRY_MS.iter().enumerate() {
        match fs::read_to_string(path) {
            Ok(content) if !content.trim().is_empty() => return ReadFileOutcome::Ok(content),
            Ok(_) => {
                saw_empty = true;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return ReadFileOutcome::Missing;
            }
            Err(e) => {
                let raw = e.raw_os_error();
                let is_retryable = matches!(raw, Some(32) | Some(33) | Some(5))
                    || e.kind() == std::io::ErrorKind::PermissionDenied;
                last_err = Some(e);
                if !is_retryable {
                    break;
                }
            }
        }
        if idx + 1 < RETRY_MS.len() && sleep_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
        }
    }

    if saw_empty && last_err.is_none() {
        ReadFileOutcome::Empty
    } else if let Some(err) = last_err {
        ReadFileOutcome::IoTransient(err)
    } else {
        ReadFileOutcome::Missing
    }
}

fn normalize_loaded_config(config: &mut AppConfig) -> bool {
    let mut migrated = false;
    if config.github_repo.trim().is_empty()
        || config.github_repo.trim().eq_ignore_ascii_case("oxidestrap/oxidestrap")
    {
        config.github_repo = "AndrewPoke1232/oxidestrap".to_string();
    }
    if !config.gpu_low_latency_enabled {
        config.gpu_low_latency_mode = GpuLowLatencyMode::Off;
    } else if config.gpu_low_latency_mode == GpuLowLatencyMode::Off {
        config.gpu_low_latency_enabled = false;
    }
    if !config.auto_send_crash_reports_migrated_v2 {
        config.auto_send_crash_reports = true;
        config.auto_send_crash_reports_migrated_v2 = true;
        migrated = true;
    }
    migrated
}

/// Parses `AppConfig` strictly first; if strict deserialization fails on a syntactically valid JSON
/// object (e.g., an unrecognized future enum variant or single invalid field), merges every valid
/// field cleanly onto `AppConfig::default()` without quarantining or wiping `config.json`.
/// Returns `Ok((config, was_lenient_merge, was_migrated))` or `Err(reason)` on genuine JSON syntax corruption.
fn parse_config_lenient(raw: &str) -> Result<(AppConfig, bool, bool), String> {
    let clean = raw.trim_start_matches('\u{FEFF}');
    if let Ok(mut config) = serde_json::from_str::<AppConfig>(clean) {
        let migrated = normalize_loaded_config(&mut config);
        return Ok((config, false, migrated));
    }

    let parsed_val = serde_json::from_str::<serde_json::Value>(clean)
        .map_err(|e| format!("JSON syntax error: {}", e))?;
    let serde_json::Value::Object(raw_map) = parsed_val else {
        return Err("Config JSON root is not an object".to_string());
    };

    let serde_json::Value::Object(mut merged) = serde_json::to_value(AppConfig::default())
        .map_err(|e| format!("Failed to serialize default AppConfig: {}", e))?
    else {
        return Err("Default AppConfig did not serialize to JSON object".to_string());
    };

    let mut fallback_fields: Vec<String> = Vec::new();
    for (k, v) in raw_map {
        if !merged.contains_key(&k) {
            continue;
        }
        let mut probe = serde_json::Map::with_capacity(1);
        probe.insert(k.clone(), v.clone());
        if serde_json::from_value::<AppConfig>(serde_json::Value::Object(probe)).is_ok() {
            merged.insert(k, v);
        } else {
            fallback_fields.push(k);
        }
    }

    let mut config = serde_json::from_value::<AppConfig>(serde_json::Value::Object(merged))
        .map_err(|e| format!("Lenient merge deserialization failed: {}", e))?;
    let migrated = normalize_loaded_config(&mut config);
    if !fallback_fields.is_empty() {
        eprintln!(
            "[OxideStrap] Preserved config.json via lenient field merge; defaulted incompatible field(s): {}",
            fallback_fields.join(", ")
        );
    }
    Ok((config, true, migrated))
}

fn quarantine_corrupted_config(path: &std::path::Path, content: &str) {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(content.as_bytes());
    let mut hash16 = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut hash16, "{:02x}", b);
    }
    let quarantine = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(format!("config.corrupted.{}", hash16))
        }
        _ => PathBuf::from(format!("config.corrupted.{}", hash16)),
    };
    if quarantine.is_file() {
        return;
    }
    if fs::copy(path, &quarantine).is_ok() {
        eprintln!(
            "[OxideStrap] Quarantined corrupted configuration file to {:?}",
            quarantine
        );
    }
}

impl AppConfig {
    /// Returns the currently active custom theme when `active_custom_theme_id` matches an entry in `custom_themes`.
    pub fn active_custom_theme(&self) -> Option<&CustomTheme> {
        let id = self.active_custom_theme_id.as_deref()?;
        self.custom_themes.iter().find(|t| t.id == id)
    }

    /// Returns the currently active saved multi-state cursor theme if selected.
    pub fn active_custom_cursor_theme(&self) -> Option<&CustomCursorTheme> {
        let id = self.active_custom_cursor_theme_id.as_deref()?;
        self.custom_cursor_themes.iter().find(|t| t.id == id)
    }

    /// Returns the effective custom cursor slot configuration for `role`, seamlessly falling back
    /// to legacy single-file `custom_cursor_*` fields for `CursorRole::Normal` when no multi-state
    /// cursor theme is active.
    pub fn effective_cursor_slot(&self, role: CursorRole) -> Option<CursorSlotConfig> {
        if self.cursor_theme != CursorTheme::Custom {
            return None;
        }
        if let Some(theme) = self.active_custom_cursor_theme() {
            let mut slot = theme.slot(role).clone();
            if !slot.has_path() {
                return None;
            }
            if slot.size_px == 0 && theme.default_size_px > 0 {
                slot.size_px = theme.default_size_px;
            }
            return Some(slot);
        }
        if role == CursorRole::Normal {
            let path = self
                .custom_cursor_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())?;
            return Some(CursorSlotConfig {
                path: Some(path.to_string()),
                hotspot_mode: self.custom_cursor_hotspot_mode,
                hotspot_x: self.custom_cursor_hotspot_x,
                hotspot_y: self.custom_cursor_hotspot_y,
                size_px: self.custom_cursor_size_px,
                frame_index: self.custom_cursor_frame_index,
            });
        }
        None
    }

    /// Returns a display-friendly label for the active theme (built-in or custom).
    pub fn active_theme_label(&self) -> String {
        if let Some(ct) = self.active_custom_theme() {
            ct.name.clone()
        } else {
            self.ui_theme.label().to_string()
        }
    }

    /// Fallible configuration loader that returns `Err` on transient I/O errors or unrecoverable
    /// syntax corruption so background mutators can refuse destructive read-modify-write saves.
    pub fn try_load() -> Result<Self, String> {
        let _lock = ConfigFileLock::acquire();
        Self::try_load_unlocked()
    }

    pub fn try_load_unlocked() -> Result<Self, String> {
        let res = Self::try_load_unlocked_inner();
        if let Ok(ref cfg) = res {
            crate::launcher::crash_reports::set_crash_reports_enabled_cache(
                cfg.enable_crash_reports,
            );
        }
        res
    }

    fn try_load_unlocked_inner() -> Result<Self, String> {
        let path = Paths::config_file();
        let backup_path = Paths::config_backup_file();

        match read_text_with_retry(&path) {
            ReadFileOutcome::Ok(content) => match parse_config_lenient(&content) {
                Ok((config, was_lenient, migrated)) => {
                    if !was_lenient {
                        if migrated {
                            if let Ok(migrated_json) = serde_json::to_string_pretty(&config) {
                                let _ = atomic_write_file(&path, &migrated_json);
                                let _ = atomic_write_file_nosync(&backup_path, &migrated_json);
                            }
                        } else if !backup_path.is_file() {
                            let _ = atomic_write_file_nosync(&backup_path, &content);
                        }
                    }
                    Ok(config)
                }
                Err(syntax_err) => {
                    eprintln!(
                        "[OxideStrap] Warning: Corrupted config.json encountered ({}). Attempting recovery from backup...",
                        syntax_err
                    );
                    if let ReadFileOutcome::Ok(backup_content) = read_text_with_retry(&backup_path) {
                        if let Ok((config, was_lenient, migrated)) =
                            parse_config_lenient(&backup_content)
                        {
                            eprintln!("[OxideStrap] Successfully restored configuration from verified backup!");
                            if !was_lenient {
                                if migrated {
                                    if let Ok(migrated_json) = serde_json::to_string_pretty(&config)
                                    {
                                        let _ = atomic_write_file(&path, &migrated_json);
                                        let _ =
                                            atomic_write_file_nosync(&backup_path, &migrated_json);
                                    }
                                } else {
                                    let _ = atomic_write_file(&path, &backup_content);
                                }
                            }
                            return Ok(config);
                        }
                    }
                    quarantine_corrupted_config(&path, &content);
                    Err(format!(
                        "Corrupted config.json with no valid backup available ({})",
                        syntax_err
                    ))
                }
            },
            ReadFileOutcome::IoTransient(err) => {
                // Never quarantine or overwrite on transient sharing/access I/O errors.
                if let ReadFileOutcome::Ok(backup_content) = read_text_with_retry(&backup_path) {
                    if let Ok((config, _, _)) = parse_config_lenient(&backup_content) {
                        return Ok(config);
                    }
                }
                Err(format!("Transient I/O error reading config.json: {}", err))
            }
            ReadFileOutcome::Empty => {
                if let ReadFileOutcome::Ok(backup_content) = read_text_with_retry(&backup_path) {
                    if let Ok((config, was_lenient, migrated)) =
                        parse_config_lenient(&backup_content)
                    {
                        if !was_lenient {
                            if migrated {
                                if let Ok(migrated_json) = serde_json::to_string_pretty(&config) {
                                    let _ = atomic_write_file(&path, &migrated_json);
                                    let _ = atomic_write_file_nosync(&backup_path, &migrated_json);
                                }
                            } else {
                                let _ = atomic_write_file(&path, &backup_content);
                            }
                        }
                        return Ok(config);
                    }
                }
                Err("config.json was empty and no valid backup is available".to_string())
            }
            ReadFileOutcome::Missing => match read_text_with_retry(&backup_path) {
                ReadFileOutcome::Ok(backup_content) => {
                    if let Ok((config, was_lenient, migrated)) =
                        parse_config_lenient(&backup_content)
                    {
                        if !was_lenient {
                            if migrated {
                                if let Ok(migrated_json) = serde_json::to_string_pretty(&config) {
                                    let _ = atomic_write_file(&path, &migrated_json);
                                    let _ = atomic_write_file_nosync(&backup_path, &migrated_json);
                                }
                            } else {
                                let _ = atomic_write_file(&path, &backup_content);
                            }
                        }
                        Ok(config)
                    } else {
                        Err("config.json missing and config.json.bak is unreadable".to_string())
                    }
                }
                ReadFileOutcome::Missing => {
                    // Clean first launch: neither primary nor backup exists
                    let config = AppConfig::default();
                    if let Ok(json) = serde_json::to_string_pretty(&config) {
                        let _ = Paths::ensure_directories();
                        let _ = atomic_write_file(&path, &json);
                        let _ = atomic_write_file_nosync(&backup_path, &json);
                    }
                    Ok(config)
                }
                ReadFileOutcome::Empty => {
                    Err("config.json missing and config.json.bak is empty".to_string())
                }
                ReadFileOutcome::IoTransient(err) => {
                    Err(format!("Transient I/O error reading config.json.bak: {}", err))
                }
            },
        }
    }

    pub fn load() -> Self {
        let _lock = ConfigFileLock::acquire();
        Self::load_unlocked()
    }

    pub fn load_unlocked() -> Self {
        Self::try_load_unlocked().unwrap_or_else(|_| AppConfig::default())
    }

    /// Fast metadata-guarded loader for polling loops: only locks and re-parses `config.json`
    /// when its `(modified_time, byte_len)` actually changes on disk. Never caches a default
    /// fallback if `try_load()` fails transiently.
    #[allow(dead_code)]
    pub fn load_if_changed(
        cache: &mut Option<(std::time::SystemTime, u64, AppConfig)>,
    ) -> Self {
        let path = Paths::config_file();
        if let Ok(meta) = fs::metadata(&path) {
            if let Ok(modified) = meta.modified() {
                let len = meta.len();
                if let Some((c_mod, c_len, ref cfg)) = cache {
                    if *c_mod == modified && *c_len == len {
                        return cfg.clone();
                    }
                }
                match Self::try_load() {
                    Ok(loaded) => {
                        *cache = Some((modified, len, loaded.clone()));
                        return loaded;
                    }
                    Err(_) => {
                        if let Some((_, _, ref prev)) = cache {
                            return prev.clone();
                        }
                        return AppConfig::default();
                    }
                }
            }
        }
        Self::try_load().unwrap_or_else(|_| {
            cache
                .as_ref()
                .map(|(_, _, prev)| prev.clone())
                .unwrap_or_else(AppConfig::default)
        })
    }

    pub fn save(&self) -> std::io::Result<()> {
        let _lock = ConfigFileLock::acquire();
        self.save_unlocked()
    }

    pub fn save_unlocked(&self) -> std::io::Result<()> {
        let _ = Paths::ensure_directories();
        let json = serde_json::to_string_pretty(self)?;
        let path = Paths::config_file();
        atomic_write_file(&path, &json)?;
        crate::launcher::crash_reports::set_crash_reports_enabled_cache(
            self.enable_crash_reports,
        );

        let backup_path = Paths::config_backup_file();
        let _ = atomic_write_file_nosync(&backup_path, &json);
        Ok(())
    }
}

impl AppState {
    fn apply_live_server_state(&mut self, is_running: bool) {
        if is_running {
            if let Some(active) = crate::launcher::server_tracker::ActiveServerState::load() {
                self.last_server_ip = active.ip;
                self.last_server_location = active.location;
                self.last_server_ping = active.ping_ms;
                self.server_status = active.status;
            } else {
                self.last_server_ip = None;
                self.last_server_location = None;
                self.last_server_ping = None;
                self.server_status = ServerStatus::InMenu;
            }
        } else {
            // Cold start or Roblox closed: unconditionally purge transient server data
            self.last_server_ip = None;
            self.last_server_location = None;
            self.last_server_ping = None;
            self.server_status = ServerStatus::NotRunning;
            crate::launcher::server_tracker::ActiveServerState::clear();
        }
    }

    pub fn load() -> Self {
        let mut state = Self::load_raw();
        let is_running = crate::launcher::process::is_roblox_running();
        state.apply_live_server_state(is_running);
        state
    }

    /// Clears transient game server fields if Roblox is not running.
    /// Returns true if state was modified (i.e. stale values were sanitized).
    #[allow(dead_code)]
    pub fn sanitize_server_if_inactive(&mut self, is_running: bool) -> bool {
        if !is_running
            && (self.last_server_ip.is_some()
                || self.last_server_location.is_some()
                || self.last_server_ping.is_some()
                || self.server_status != ServerStatus::NotRunning)
        {
            self.last_server_ip = None;
            self.last_server_location = None;
            self.last_server_ping = None;
            self.server_status = ServerStatus::NotRunning;
            true
        } else {
            false
        }
    }

    fn finalize_loaded_state(content: &str, mut state: AppState) -> (AppState, bool) {
        let had_stale_disk_keys = content.contains("last_server_ip")
            || content.contains("last_server_location")
            || content.contains("last_server_ping")
            || content.contains("server_status");

        state.last_server_ip = None;
        state.last_server_location = None;
        state.last_server_ping = None;
        state.server_status = ServerStatus::NotRunning;

        let mut healed_stale_loc = false;
        for entry in &mut state.server_history {
            let looks_stale = entry.location.trim().is_empty()
                || entry.location.contains("San Mateo")
                || entry.location == "Unknown Location"
                || entry.location.starts_with("Roblox Global Network")
                || entry.location.starts_with("Roblox Edge Anycast")
                || entry.location.starts_with("Poland,")
                || entry.location.starts_with("Hong Kong,");
            if looks_stale {
                if let Some(auth) =
                    crate::launcher::server_tracker::lookup_persistent_datacenter(&entry.server_ip)
                        .or_else(|| {
                            crate::launcher::server_tracker::lookup_roblox_datacenter(
                                &entry.server_ip,
                            )
                        })
                {
                    if !auth.city.eq_ignore_ascii_case("San Mateo") {
                        let fixed = auth.formatted_string();
                        if entry.location != fixed {
                            entry.location = fixed;
                            healed_stale_loc = true;
                        }
                    }
                }
            }
        }
        (state, had_stale_disk_keys || healed_stale_loc)
    }

    pub fn load_raw() -> Self {
        let _lock = ConfigFileLock::acquire();
        Self::load_raw_unlocked()
    }

    pub fn load_raw_unlocked() -> Self {
        let path = Paths::state_file();
        let backup_path = Paths::state_backup_file();

        let primary_outcome = read_text_with_retry(&path);
        let primary_transient = matches!(primary_outcome, ReadFileOutcome::IoTransient(_));
        if let ReadFileOutcome::Ok(content) = primary_outcome {
            let clean = content.trim_start_matches('\u{FEFF}');
            if let Ok(parsed) = serde_json::from_str::<AppState>(clean) {
                let (state, needs_resave) = Self::finalize_loaded_state(clean, parsed);
                if needs_resave {
                    let _ = state.save_unlocked();
                } else if !backup_path.is_file() {
                    let _ = atomic_write_file_nosync(&backup_path, &content);
                }
                return state;
            }
        }

        // Recover from state.json.bak on missing, empty, corrupt, or transiently unreadable primary
        if let ReadFileOutcome::Ok(bak_content) = read_text_with_retry(&backup_path) {
            let clean_bak = bak_content.trim_start_matches('\u{FEFF}');
            if let Ok(parsed) = serde_json::from_str::<AppState>(clean_bak) {
                let (state, needs_resave) = Self::finalize_loaded_state(clean_bak, parsed);
                if !primary_transient {
                    if needs_resave {
                        let _ = state.save_unlocked();
                    } else {
                        let _ = atomic_write_file(&path, &bak_content);
                    }
                }
                return state;
            }
        }

        AppState::default()
    }

    /// Fast metadata-guarded loader for UI refresh loops: only re-reads `state.json` when
    /// `(modified_time, byte_len)` actually changed on disk, while keeping live Roblox session state fresh.
    #[allow(dead_code)]
    pub fn load_if_changed(
        cache: &mut Option<(std::time::SystemTime, u64, AppState)>,
    ) -> Self {
        let path = Paths::state_file();
        let mut base_state = None;
        if let Ok(meta) = fs::metadata(&path) {
            if let Ok(modified) = meta.modified() {
                let len = meta.len();
                if let Some((c_mod, c_len, ref cached)) = cache {
                    if *c_mod == modified && *c_len == len {
                        base_state = Some(cached.clone());
                    }
                }
                if base_state.is_none() {
                    let raw = Self::load_raw();
                    *cache = Some((modified, len, raw.clone()));
                    base_state = Some(raw);
                }
            }
        }
        let mut state = base_state.unwrap_or_else(Self::load_raw);
        let is_running = crate::launcher::process::is_roblox_running();
        state.apply_live_server_state(is_running);
        state
    }

    /// Zero-clone in-place refresh for UI polling loops: checks `state.json` `(modified, len)`
    /// and only re-reads `state.json` when disk metadata actually changed, updating only the
    /// 4 transient `ActiveServerState` fields otherwise.
    pub fn refresh_in_place(
        &mut self,
        disk_meta: &mut Option<(std::time::SystemTime, u64)>,
    ) {
        let is_running = crate::launcher::process::is_roblox_running();
        self.refresh_in_place_with_running(disk_meta, is_running);
    }

    /// Variant of `refresh_in_place` that reuses an already-known `is_roblox_running` flag
    /// to avoid running a redundant ToolHelp32 process snapshot in callers that already probed PIDs.
    pub fn refresh_in_place_with_running(
        &mut self,
        disk_meta: &mut Option<(std::time::SystemTime, u64)>,
        is_roblox_running: bool,
    ) {
        let path = Paths::state_file();
        match fs::metadata(&path).and_then(|m| m.modified().map(|t| (t, m.len()))) {
            Ok((modified, len)) => {
                if *disk_meta != Some((modified, len)) {
                    *self = Self::load_raw();
                    *disk_meta = Some((modified, len));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                *self = AppState::default();
                *disk_meta = None;
            }
            Err(_) => {
                // Transient metadata error: retain existing in-memory state instead of resetting
            }
        }
        self.apply_live_server_state(is_roblox_running);
    }

    pub fn save(&self) -> std::io::Result<()> {
        let _lock = ConfigFileLock::acquire();
        self.save_unlocked()
    }

    pub fn save_unlocked(&self) -> std::io::Result<()> {
        let _ = Paths::ensure_directories();
        // Live server details and ping are marked #[serde(skip)] on AppState,
        // so serializing `self` directly never persists them and avoids cloning
        // the full server history on every save.
        let json = serde_json::to_string_pretty(self)?;
        atomic_write_file(&Paths::state_file(), &json)?;
        let _ = atomic_write_file_nosync(&Paths::state_backup_file(), &json);
        Ok(())
    }

    /// Fast atomic persist for pure cache/TTL fields (`last_version_check`, `cached_gpu_sync_at`,
    /// etc.) without blocking on physical `FlushFileBuffers` (`sync_all`) during launch hot paths.
    #[allow(dead_code)]
    pub fn save_cache_fast(&self) -> std::io::Result<()> {
        let _lock = ConfigFileLock::acquire();
        let _ = Paths::ensure_directories();
        let json = serde_json::to_string_pretty(self)?;
        atomic_write_file_nosync(&Paths::state_file(), &json)?;
        let _ = atomic_write_file_nosync(&Paths::state_backup_file(), &json);
        Ok(())
    }

    /// Atomically reloads `state.json`, applies mutation `f`, and persists both primary and backup
    /// under `ConfigFileLock`.
    pub fn update_atomic<F, R>(f: F) -> std::io::Result<R>
    where
        F: FnOnce(&mut AppState) -> R,
    {
        let _lock = ConfigFileLock::acquire();
        let mut state = Self::load_raw_unlocked();
        let out = f(&mut state);
        state.save_unlocked()?;
        Ok(out)
    }

    /// Fast lock-free pre-check for whether `state.json` may contain a non-null `auto_profile_restore`
    /// snapshot so launches with empty `place_profile_rules` skip `ConfigFileLock` + full JSON parse.
    pub fn state_file_may_have_auto_profile_restore() -> bool {
        let state_path = Paths::state_file();
        match fs::read_to_string(&state_path) {
            Ok(raw) => {
                let Some(idx) = raw.find("\"auto_profile_restore\"") else {
                    return false;
                };
                let after_key = &raw[idx + "\"auto_profile_restore\"".len()..];
                let Some(colon) = after_key.find(':') else {
                    return true;
                };
                let after_colon = after_key[colon + 1..].trim_start();
                !after_colon.starts_with("null")
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => true,
        }
    }

    pub const MAX_SERVER_HISTORY: usize = 500;

    /// Records a newly joined game server in persistent history, or keeps an existing matching server
    /// in place without duplicating or resetting its resolved state.
    #[allow(dead_code)]
    pub fn record_server_history(
        server_ip: &str,
        location: &str,
        ping_ms: Option<u32>,
        place_id: Option<u64>,
        job_id: Option<String>,
    ) {
        Self::record_server_history_with_user(
            server_ip,
            location,
            ping_ms,
            place_id,
            job_id,
            None,
        );
    }

    /// Records or merges a detected game server in persistent history (with played Roblox account username).
    pub fn record_server_history_with_user(
        server_ip: &str,
        location: &str,
        ping_ms: Option<u32>,
        place_id: Option<u64>,
        job_id: Option<String>,
        username: Option<String>,
    ) {
        let mut need_async_name_lookup: Option<u64> = None;
        {
            let _lock = ConfigFileLock::acquire();
            let mut state = Self::load_raw();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();

            // Only inherit last_place_id/last_job_id when joining the same server IP or no conflicting entry exists
            // (prevents a new server IP from being merged into a prior game's JobId when UDMUX logs first).
            let safe_to_inherit_last = state
                .server_history
                .first()
                .map_or(true, |first| first.server_ip == server_ip);
            let resolved_place = place_id.or_else(|| if safe_to_inherit_last { state.last_place_id } else { None });
            let resolved_job = job_id.or_else(|| {
                if safe_to_inherit_last {
                    state.last_job_id.clone()
                } else {
                    None
                }
            });
            let clean_user = username.and_then(|u| {
                let t = u.trim().to_string();
                if t.is_empty() { None } else { Some(t) }
            });

            if let Some(mut existing_idx) = state.server_history.iter().position(|e| {
                e.server_identity_matches(server_ip, resolved_place, resolved_job.as_deref())
            }) {
                // Rejoining the same server: preserve its state and position in-place; enrich fields & track visit stats.
                {
                    let existing = &mut state.server_history[existing_idx];
                    existing.visit_count = existing.visit_count.max(1).saturating_add(1);
                    existing.timestamp = existing.timestamp.max(now);
                    let prev_best = existing.best_ping_ms.or(existing.ping_ms);
                    if existing.place_id.is_none() {
                        existing.place_id = resolved_place;
                    }
                    if existing.job_id.is_none() {
                        existing.job_id = resolved_job.clone();
                    }
                    if existing.username.is_none() || clean_user.is_some() {
                        if let Some(ref u) = clean_user {
                            existing.username = Some(u.clone());
                        }
                    }
                    if let Some(p) = ping_ms {
                        existing.ping_ms = Some(p);
                        existing.best_ping_ms = Some(prev_best.map_or(p, |b| b.min(p)));
                    } else if existing.best_ping_ms.is_none() {
                        existing.best_ping_ms = prev_best;
                    }
                    let existing_is_placeholder = existing.location.trim().is_empty()
                        || existing.location == "Unknown Location"
                        || existing.location.starts_with("Roblox Global Network")
                        || existing.location.starts_with("Roblox Edge Anycast")
                        || existing.location.contains("San Mateo");
                    let new_is_placeholder = location.trim().is_empty()
                        || location == "Unknown Location"
                        || location.starts_with("Roblox Global Network");
                    if !new_is_placeholder && existing_is_placeholder {
                        existing.location = location.to_string();
                    }
                    if existing.game_name.is_none() {
                        existing.game_name =
                            crate::launcher::server_tracker::ServerTracker::get_cached_game_name(
                                existing.place_id,
                            );
                        if existing.game_name.is_none() {
                            need_async_name_lookup = existing.place_id;
                        }
                    }
                }

                // Remove any older redundant duplicates that match the same server identity
                let kept_ip = state.server_history[existing_idx].server_ip.clone();
                let kept_place = state.server_history[existing_idx].place_id;
                let kept_job = state.server_history[existing_idx].job_id.clone();
                let mut i = 0;
                while i < state.server_history.len() {
                    if i != existing_idx
                        && state.server_history[i].server_identity_matches(
                            &kept_ip,
                            kept_place,
                            kept_job.as_deref(),
                        )
                    {
                        state.server_history.remove(i);
                        if i < existing_idx {
                            existing_idx -= 1;
                        }
                    } else {
                        i += 1;
                    }
                }
            } else {
                let initial_game_name =
                    crate::launcher::server_tracker::ServerTracker::get_cached_game_name(
                        resolved_place,
                    );
                if initial_game_name.is_none() {
                    need_async_name_lookup = resolved_place;
                }

                state.server_history.insert(
                    0,
                    ServerHistoryEntry {
                        place_id: resolved_place,
                        job_id: resolved_job,
                        game_name: initial_game_name,
                        username: clean_user,
                        server_ip: server_ip.to_string(),
                        location: location.to_string(),
                        ping_ms,
                        timestamp: now,
                        visit_count: 1,
                        best_ping_ms: ping_ms,
                    },
                );

                while state.server_history.len() > Self::MAX_SERVER_HISTORY {
                    if let Some(drop_idx) = state
                        .server_history
                        .iter()
                        .rposition(|e| !state.favorite_servers.contains(&e.stable_id()))
                    {
                        state.server_history.remove(drop_idx);
                    } else {
                        state.server_history.pop();
                    }
                }
            }

            let _ = state.save();
        }

        // Asynchronously resolve experience name from Place ID if not yet cached
        if let Some(pid) = need_async_name_lookup {
            if !crate::launcher::gpu_driver::is_test_harness_active() {
                std::thread::spawn(move || {
                    if let Some(resolved_name) =
                        crate::launcher::server_tracker::ServerTracker::resolve_game_name(pid)
                    {
                        Self::update_server_history_game_name(pid, &resolved_name);
                    }
                });
            }
        }
    }

    /// Stamps `username` onto any recent server history entries matching the active server/session.
    pub fn update_server_history_username(
        place_id: Option<u64>,
        job_id: Option<&str>,
        server_ip: Option<&str>,
        username: &str,
    ) {
        let clean = username.trim();
        if clean.is_empty() {
            return;
        }
        let active_job = job_id.map(str::trim).filter(|j| !j.is_empty());
        let _lock = ConfigFileLock::acquire();
        let mut state = Self::load_raw();
        let mut changed = false;
        for entry in &mut state.server_history {
            let entry_job = entry.job_id.as_deref().map(str::trim).filter(|j| !j.is_empty());
            let has_conflicting_job = match (active_job, entry_job) {
                (Some(aj), Some(ej)) => !aj.eq_ignore_ascii_case(ej),
                _ => false,
            };
            if has_conflicting_job {
                continue;
            }
            let matches_job = active_job.map_or(false, |aj| entry_job.map_or(false, |ej| aj.eq_ignore_ascii_case(ej)));
            let matches_ip = server_ip
                .filter(|ip| !ip.is_empty())
                .map_or(false, |ip| entry.server_ip == ip);
            let matches_place = place_id
                .filter(|&p| p > 0)
                .map_or(false, |p| entry.place_id == Some(p) && entry.username.is_none());

            if (matches_job || matches_ip || matches_place)
                && entry.username.as_deref() != Some(clean)
            {
                entry.username = Some(clean.to_string());
                changed = true;
            }
        }
        if changed {
            let _ = state.save();
        }
    }

    /// Clears `last_auto_removed_server_notice` atomically on disk so a dismissed alert never pops back up.
    pub fn dismiss_auto_removed_server_notice(&mut self) {
        self.last_auto_removed_server_notice = None;
        let _lock = ConfigFileLock::acquire();
        let mut disk = Self::load_raw();
        if disk.last_auto_removed_server_notice.is_some() {
            disk.last_auto_removed_server_notice = None;
            let _ = disk.save();
        }
    }

    /// Updates the game_name for all server history entries matching `place_id`
    pub fn update_server_history_game_name(place_id: u64, game_name: &str) {
        let _lock = ConfigFileLock::acquire();
        let mut state = Self::load_raw();
        let mut changed = false;
        for entry in &mut state.server_history {
            if entry.place_id == Some(place_id) && entry.game_name.as_deref() != Some(game_name) {
                entry.game_name = Some(game_name.to_string());
                changed = true;
            }
        }
        if changed {
            let _ = state.save();
        }
    }

    /// Updates the resolved location string for server history entries matching `server_ip`
    /// (used when background relocation verification proves a datacenter subnet moved).
    pub fn update_server_history_location(server_ip: &str, new_location: &str) {
        let clean_ip = server_ip.trim();
        let clean_loc = new_location.trim();
        if clean_ip.is_empty() || clean_loc.is_empty() {
            return;
        }
        let _lock = ConfigFileLock::acquire();
        let mut state = Self::load_raw();
        let mut changed = false;
        for entry in &mut state.server_history {
            if entry.server_ip == clean_ip && entry.location != clean_loc {
                entry.location = clean_loc.to_string();
                changed = true;
            }
        }
        if changed {
            let _ = state.save();
        }
    }

    /// Removes a single server history entry matching `entry_key()`
    pub fn remove_server_history_by_key(&mut self, key: &str) -> Option<ServerHistoryEntry> {
        let _lock = ConfigFileLock::acquire();
        if let Some(pos) = self.server_history.iter().position(|e| e.entry_key() == key) {
            let removed = self.server_history.remove(pos);
            let mut disk = Self::load_raw();
            disk.server_history.retain(|e| e.entry_key() != key);
            let _ = disk.save();
            return Some(removed);
        }
        None
    }

    pub fn is_server_favorite(&self, entry: &ServerHistoryEntry) -> bool {
        self.favorite_servers.contains(&entry.stable_id())
    }

    pub fn toggle_server_favorite(&mut self, entry: &ServerHistoryEntry) -> bool {
        let id = entry.stable_id();
        let now_fav = if self.favorite_servers.contains(&id) {
            self.favorite_servers.remove(&id);
            false
        } else {
            self.favorite_servers.insert(id.clone());
            true
        };
        let _lock = ConfigFileLock::acquire();
        let mut disk = Self::load_raw();
        if now_fav {
            disk.favorite_servers.insert(id);
        } else {
            disk.favorite_servers.remove(&id);
        }
        let _ = disk.save();
        now_fav
    }

    pub fn get_server_note(&self, entry: &ServerHistoryEntry) -> Option<&str> {
        self.server_notes
            .get(&entry.stable_id())
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    pub fn set_server_note(&mut self, entry: &ServerHistoryEntry, note: &str) {
        let id = entry.stable_id();
        let trimmed = note.trim();
        if trimmed.is_empty() {
            self.server_notes.remove(&id);
        } else {
            self.server_notes.insert(id.clone(), trimmed.to_string());
        }
        let _lock = ConfigFileLock::acquire();
        let mut disk = Self::load_raw();
        if trimmed.is_empty() {
            disk.server_notes.remove(&id);
        } else {
            disk.server_notes.insert(id, trimmed.to_string());
        }
        let _ = disk.save();
    }

    pub fn clear_unstarred_server_history(&mut self) -> usize {
        let _lock = ConfigFileLock::acquire();
        let before = self.server_history.len();
        let favs = self.favorite_servers.clone();
        self.server_history
            .retain(|e| favs.contains(&e.stable_id()));
        let removed = before.saturating_sub(self.server_history.len());
        let mut disk = Self::load_raw();
        disk.server_history
            .retain(|e| disk.favorite_servers.contains(&e.stable_id()));
        let _ = disk.save();
        removed
    }

    /// Removes all server history entries whose `entry_key()` is in `selected_keys`
    pub fn remove_selected_server_history(&mut self, selected_keys: &std::collections::HashSet<String>) -> usize {
        let _lock = ConfigFileLock::acquire();
        let before = self.server_history.len();
        self.server_history.retain(|e| !selected_keys.contains(&e.entry_key()));
        let removed_count = before.saturating_sub(self.server_history.len());
        if removed_count > 0 {
            let mut disk = Self::load_raw();
            disk.server_history.retain(|e| !selected_keys.contains(&e.entry_key()));
            let _ = disk.save();
        }
        removed_count
    }

    /// Applies background ping & closed-server probe results to disk and returns descriptions of any closed servers removed
    pub fn apply_server_history_probe_results(
        results: &[(String, Option<u32>, Option<String>, bool)],
    ) -> Vec<String> {
        let _lock = ConfigFileLock::acquire();
        let mut state = Self::load_raw_unlocked();
        let mut changed = false;
        let mut removed_notices = Vec::new();

        for (key, new_ping, new_game_name, is_closed) in results {
            if let Some(pos) = state.server_history.iter().position(|e| &e.entry_key() == key) {
                if *is_closed && !state.is_server_favorite(&state.server_history[pos]) {
                    let entry = state.server_history.remove(pos);
                    let title = entry.display_game_name();
                    let desc = format!(
                        "{} ({} - {})",
                        title, entry.server_ip, entry.location
                    );
                    let now_secs = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    state.last_auto_removed_server_notice = Some((desc.clone(), now_secs));
                    removed_notices.push(desc);
                    changed = true;
                } else {
                    let entry = &mut state.server_history[pos];
                    if let Some(p) = new_ping {
                        let prev_best = entry.best_ping_ms.or(entry.ping_ms);
                        if entry.ping_ms != Some(*p) {
                            entry.ping_ms = Some(*p);
                            changed = true;
                        }
                        let new_best = Some(prev_best.map_or(*p, |b| b.min(*p)));
                        if entry.best_ping_ms != new_best {
                            entry.best_ping_ms = new_best;
                            changed = true;
                        }
                    }
                    if let Some(ref gname) = new_game_name {
                        if entry.game_name.as_deref() != Some(gname.as_str()) {
                            entry.game_name = Some(gname.clone());
                            changed = true;
                        }
                    }
                }
            }
        }

        if changed {
            let _ = state.save_unlocked();
        }
        removed_notices
    }

    /// Clears all saved game server history entries atomically under `ConfigFileLock`.
    pub fn clear_server_history(&mut self) {
        self.server_history.clear();
        let _lock = ConfigFileLock::acquire();
        let mut disk = Self::load_raw_unlocked();
        disk.server_history.clear();
        let _ = disk.save_unlocked();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_server_when_not_running() {
        let mut state = AppState {
            last_server_ip: Some("128.116.1.33".to_string()),
            last_server_location: Some("United States, Los Angeles, California (Roblox)".to_string()),
            last_server_ping: Some(42),
            server_status: ServerStatus::InGame,
            ..Default::default()
        };

        // When Roblox is not running, stale values must be purged
        let modified = state.sanitize_server_if_inactive(false);
        assert!(modified);
        assert_eq!(state.last_server_ip, None);
        assert_eq!(state.last_server_location, None);
        assert_eq!(state.last_server_ping, None);
        assert_eq!(state.server_status, ServerStatus::NotRunning);

        // Calling again on already clean state should return false
        assert!(!state.sanitize_server_if_inactive(false));
    }

    #[test]
    fn test_preserve_server_when_running() {
        let mut state = AppState {
            last_server_ip: Some("128.116.1.33".to_string()),
            last_server_location: Some("United States, Los Angeles, California (Roblox)".to_string()),
            last_server_ping: Some(35),
            server_status: ServerStatus::InGame,
            ..Default::default()
        };

        // When Roblox IS running, active server values must be preserved
        let modified = state.sanitize_server_if_inactive(true);
        assert!(!modified);
        assert_eq!(state.last_server_ip.as_deref(), Some("128.116.1.33"));
        assert_eq!(
            state.last_server_location.as_deref(),
            Some("United States, Los Angeles, California (Roblox)")
        );
        assert_eq!(state.last_server_ping, Some(35));
        assert_eq!(state.server_status, ServerStatus::InGame);
    }

    #[test]
    fn test_config_atomic_save_and_backup_creation() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_cfg_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let cfg_path = temp_dir.join("config.json");
        let bak_path = temp_dir.join("config.json.bak");

        Paths::set_test_config_path(Some(cfg_path.clone()));

        let mut config = AppConfig::default();
        config.target_fps = 165;
        config.rendering_api = RenderingApi::Direct3D11;
        config.custom_flags.insert("FFlagMySpecialTest".to_string(), serde_json::json!("Active"));

        config.save().expect("Save must succeed");

        assert!(cfg_path.is_file(), "config.json must exist after save");
        assert!(bak_path.is_file(), "config.json.bak must exist after save");

        let loaded = AppConfig::load();
        assert_eq!(loaded.target_fps, 165);
        assert_eq!(loaded.rendering_api, RenderingApi::Direct3D11);
        assert_eq!(loaded.custom_flags.get("FFlagMySpecialTest"), Some(&serde_json::json!("Active")));

        Paths::set_test_config_path(None);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_config_load_recovers_from_corrupted_primary_using_backup() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_cfg_recover_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let cfg_path = temp_dir.join("config.json");
        let bak_path = temp_dir.join("config.json.bak");

        Paths::set_test_config_path(Some(cfg_path.clone()));

        let mut config = AppConfig::default();
        config.target_fps = 144;
        config.rendering_api = RenderingApi::Vulkan;
        config.save().expect("Initial save must succeed");
        assert!(bak_path.is_file(), "Backup file must exist after initial save");

        // Simulate file corruption in primary config.json (e.g. truncated / bad json)
        fs::write(&cfg_path, "{ broken invalid json...").unwrap();

        // Load must detect corruption and restore from verified backup!
        let recovered = AppConfig::load();
        assert_eq!(recovered.target_fps, 144);
        assert_eq!(recovered.rendering_api, RenderingApi::Vulkan);

        // Verify primary file was healed from backup
        let healed_content = fs::read_to_string(&cfg_path).unwrap();
        assert!(healed_content.contains("\"target_fps\": 144"));

        Paths::set_test_config_path(None);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_config_load_does_not_overwrite_corrupted_disk_if_no_backup() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_cfg_no_wipe_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let cfg_path = temp_dir.join("config.json");
        let bak_path = temp_dir.join("config.json.bak");

        Paths::set_test_config_path(Some(cfg_path.clone()));

        // Corrupted file with no backup available
        let bad_content = "{\"target_fps\": 999, broken syntax";
        fs::write(&cfg_path, bad_content).unwrap();
        if bak_path.exists() {
            let _ = fs::remove_file(&bak_path);
        }

        // Loading should NOT wipe config.json with defaults!
        let loaded = AppConfig::load();
        assert_eq!(loaded.target_fps, 240); // In-memory default
        assert!(!bak_path.exists(), "Backup should not be created for corrupted file");

        // On-disk file must NOT have been overwritten with default!
        let disk_content = fs::read_to_string(&cfg_path).unwrap();
        assert_eq!(disk_content, bad_content, "Corrupted file must never be destructively overwritten!");

        Paths::set_test_config_path(None);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_config_concurrent_save_and_load() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_cfg_conc_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let cfg_path = temp_dir.join("config.json");

        Paths::set_test_config_path(Some(cfg_path.clone()));

        let initial = AppConfig::default();
        initial.save().unwrap();

        let mut handles = Vec::new();
        for i in 0..8 {
            let p = cfg_path.clone();
            handles.push(std::thread::spawn(move || {
                Paths::set_test_config_path(Some(p));
                for j in 0..10 {
                    let mut cfg = AppConfig::load();
                    cfg.target_fps = 60 + ((i * 10 + j) % 300) as u32;
                    let _ = cfg.save();
                }
            }));
        }

        for h in handles {
            h.join().unwrap();
        }

        // After all concurrent writes, final load must be valid and readable
        let final_cfg = AppConfig::load();
        assert!(final_cfg.target_fps >= 60);

        Paths::set_test_config_path(None);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_roblox_studio_paths() {
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_studio_paths_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);

        Paths::set_test_roblox_studio_dir(Some(temp_dir.clone()));

        assert_eq!(Paths::roblox_studio_dir(), temp_dir);
        assert_eq!(Paths::roblox_studio_exe(), temp_dir.join("RobloxStudioBeta.exe"));
        assert_eq!(
            Paths::roblox_studio_client_settings_file(),
            temp_dir.join("ClientSettings").join("ClientAppSettings.json")
        );

        Paths::set_test_roblox_studio_dir(None);
        assert_eq!(
            Paths::roblox_studio_dir(),
            Paths::local_app_data().join("Roblox Studio")
        );
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_server_history_rejoin_in_place_emoji_title_username_and_dismiss() {
        struct DirGuard;
        impl Drop for DirGuard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                Paths::set_test_server_state_path(None);
            }
        }

        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_state_hist_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let _guard = DirGuard;
        Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        Paths::set_test_server_state_path(Some(temp_dir.join("active_server.json")));

        // Initial server join captures username + emoji title cleanly
        AppState::record_server_history_with_user(
            "128.116.102.35",
            "Los Angeles, US",
            Some(28),
            Some(123456),
            Some("job-same-server-uuid".to_string()),
            Some("AndrewPoke1232lol".to_string()),
        );
        AppState::update_server_history_game_name(123456, "Anime Fighters \u{1F525}\u{2694}\u{FE0F}");

        // Second different server pushed to index 0
        AppState::record_server_history_with_user(
            "128.116.88.10",
            "Dallas, US",
            Some(45),
            Some(999999),
            Some("job-other-server".to_string()),
            Some("AndrewPoke1232lol".to_string()),
        );

        // Rejoining the first server (even via another relay IP with same job_id or Unknown location)
        // must keep it in place (no duplicate, preserves emoji title & resolved location!)
        AppState::record_server_history_with_user(
            "128.116.102.99",
            "Unknown",
            None,
            Some(123456),
            Some("job-same-server-uuid".to_string()),
            None,
        );

        let state = AppState::load_raw();
        assert_eq!(state.server_history.len(), 2, "Rejoin must not create duplicate history entry");
        // Verify original entry stays at index 1 and kept resolved title, location, ping, and username
        let rejoined = &state.server_history[1];
        assert_eq!(rejoined.job_id.as_deref(), Some("job-same-server-uuid"));
        assert_eq!(rejoined.game_name.as_deref(), Some("Anime Fighters \u{1F525}\u{2694}\u{FE0F}"));
        assert_eq!(rejoined.location, "Los Angeles, US");
        assert_eq!(rejoined.ping_ms, Some(28));
        assert_eq!(rejoined.username.as_deref(), Some("AndrewPoke1232lol"));

        // Closed server dismiss persistence clears both memory and disk so reload won't resurrect it
        let mut live_state = AppState::load_raw();
        live_state.last_auto_removed_server_notice = Some(("Closed Server #1".to_string(), 9999999999));
        let _ = live_state.save();
        live_state.dismiss_auto_removed_server_notice();
        assert!(live_state.last_auto_removed_server_notice.is_none());
        let reloaded = AppState::load_raw();
        assert!(reloaded.last_auto_removed_server_notice.is_none());

        // Switching accounts across two servers sharing the same Roblox edge IP must keep each server's own username,
        // and rejoining a server on a different account must update that server's username.
        AppState::record_server_history_with_user(
            "128.116.1.33",
            "Los Angeles, US",
            Some(22),
            Some(10449761463),
            Some("job-acct-a".to_string()),
            Some("shchukinFederation".to_string()),
        );
        AppState::record_server_history_with_user(
            "128.116.1.33",
            "Los Angeles, US",
            Some(23),
            Some(10449761463),
            Some("job-acct-b".to_string()),
            None,
        );
        AppState::update_server_history_username(
            Some(10449761463),
            Some("job-acct-b"),
            Some("128.116.1.33"),
            "AndrewPoke1232lol",
        );
        let after_switch = AppState::load_raw();
        let entry_a = after_switch.server_history.iter().find(|e| e.job_id.as_deref() == Some("job-acct-a")).unwrap();
        let entry_b = after_switch.server_history.iter().find(|e| e.job_id.as_deref() == Some("job-acct-b")).unwrap();
        assert_eq!(entry_a.username.as_deref(), Some("shchukinFederation"));
        assert_eq!(entry_b.username.as_deref(), Some("AndrewPoke1232lol"));

        // Rejoining job-acct-a on Account B must update job-acct-a's username
        AppState::record_server_history_with_user(
            "128.116.1.33",
            "Los Angeles, US",
            Some(21),
            Some(10449761463),
            Some("job-acct-a".to_string()),
            Some("AndrewPoke1232lol".to_string()),
        );
        let after_rejoin = AppState::load_raw();
        let entry_a2 = after_rejoin.server_history.iter().find(|e| e.job_id.as_deref() == Some("job-acct-a")).unwrap();
        assert_eq!(entry_a2.username.as_deref(), Some("AndrewPoke1232lol"));

        drop(_guard);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_clean_stale_app_artifacts_removes_old_binaries_and_temps() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_artifact_clean_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let old_exe = temp_dir.join("OxideStrap.exe.old.1794768609010");
        let old_legacy = temp_dir.join("OxideStrap.old_12345");
        let old_tmp = temp_dir.join("state.tmp.15412.2");
        let live_cfg = temp_dir.join("config.json");
        let live_state = temp_dir.join("state.json");

        fs::write(&old_exe, b"old_bin").unwrap();
        fs::write(&old_legacy, b"old_legacy").unwrap();
        fs::write(&old_tmp, b"").unwrap();
        fs::write(&live_cfg, b"{}").unwrap();
        fs::write(&live_state, b"{}").unwrap();

        let cleaned = Paths::clean_stale_app_artifacts_in(
            &temp_dir,
            std::time::Duration::from_secs(0),
        );
        assert_eq!(cleaned, 3);
        assert!(!old_exe.exists());
        assert!(!old_legacy.exists());
        assert!(!old_tmp.exists());
        assert!(live_cfg.exists());
        assert!(live_state.exists());

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_overlay_position_roundtrip_and_favorites_notes_persistence() {
        for pos in [
            OverlayPosition::TopRight,
            OverlayPosition::TopLeft,
            OverlayPosition::BottomRight,
            OverlayPosition::BottomLeft,
        ] {
            assert_eq!(OverlayPosition::from_cli_arg(pos.as_cli_arg()), pos);
        }
        for style in OverlayGlobeStyle::all() {
            assert_eq!(OverlayGlobeStyle::from_cli_arg(style.as_cli_arg()), *style);
        }
        assert_eq!(OverlayGlobeStyle::default(), OverlayGlobeStyle::WorldGlobe);

        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_fav_notes_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        struct DirGuard;
        impl Drop for DirGuard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                Paths::set_test_server_state_path(None);
            }
        }

        let _guard = DirGuard;
        Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        let fav_entry = ServerHistoryEntry {
            place_id: Some(111),
            job_id: Some("job-fav-01".to_string()),
            game_name: Some("Fav Game".to_string()),
            username: Some("dj".to_string()),
            server_ip: "128.116.10.1".to_string(),
            location: "Los Angeles, US".to_string(),
            ping_ms: Some(18),
            timestamp: 100,
            visit_count: 1,
            best_ping_ms: Some(18),
        };
        let other_entry = ServerHistoryEntry {
            place_id: Some(222),
            job_id: Some("job-other-02".to_string()),
            game_name: Some("Other Game".to_string()),
            username: None,
            server_ip: "128.116.10.2".to_string(),
            location: "Dallas, US".to_string(),
            ping_ms: Some(40),
            timestamp: 200,
            visit_count: 1,
            best_ping_ms: Some(40),
        };

        let mut state = AppState::default();
        state.server_history = vec![other_entry.clone(), fav_entry.clone()];
        let _ = state.save();

        assert!(state.toggle_server_favorite(&fav_entry));
        assert!(state.is_server_favorite(&fav_entry));
        state.set_server_note(&fav_entry, "Low Ping Scrim Server");
        assert_eq!(state.get_server_note(&fav_entry), Some("Low Ping Scrim Server"));

        let removed = state.clear_unstarred_server_history();
        assert_eq!(removed, 1);
        assert_eq!(state.server_history.len(), 1);
        assert_eq!(state.server_history[0].stable_id(), fav_entry.stable_id());

        // Starred entry survives rollover even when MAX_SERVER_HISTORY + 2 new servers are recorded
        {
            let mut seeded = AppState::load_raw();
            for i in 0..AppState::MAX_SERVER_HISTORY.saturating_sub(1) {
                seeded.server_history.push(ServerHistoryEntry {
                    place_id: Some(5000 + i as u64),
                    job_id: Some(format!("job-roll-{}", i)),
                    game_name: None,
                    username: None,
                    server_ip: format!("128.116.50.{}", (i % 200) + 1),
                    location: "Tokyo, JP".to_string(),
                    ping_ms: Some(35),
                    timestamp: 100 + i as u64,
                    visit_count: 1,
                    best_ping_ms: Some(35),
                });
            }
            let _ = seeded.save();
        }
        for i in 0..2 {
            let idx = AppState::MAX_SERVER_HISTORY + i;
            AppState::record_server_history_with_user(
                &format!("128.116.51.{}", (idx % 200) + 1),
                "Tokyo, JP",
                Some(35),
                Some(5000 + idx as u64),
                Some(format!("job-roll-{}", idx)),
                None,
            );
        }
        let reloaded = AppState::load_raw();
        assert!(
            reloaded
                .server_history
                .iter()
                .any(|e| e.stable_id() == fav_entry.stable_id()),
            "Starred server must be protected from history rollover"
        );
        assert_eq!(reloaded.get_server_note(&fav_entry), Some("Low Ping Scrim Server"));

        drop(_guard);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_ui_theme_serialization_and_legacy_config_defaults() {
        assert_eq!(UiTheme::all().len(), 21);
        assert!(UiTheme::all().contains(&UiTheme::JapaneseSakura));
        assert!(UiTheme::all().contains(&UiTheme::ObsidianSilver));
        assert!(UiTheme::all().contains(&UiTheme::SolarSystem));
        assert!(UiTheme::all().contains(&UiTheme::StarGazer));
        assert!(UiTheme::all().contains(&UiTheme::GlacierFrost));
        assert!(UiTheme::all().contains(&UiTheme::SolarEclipse));
        assert!(UiTheme::all().contains(&UiTheme::RetroSynth));
        assert!(UiTheme::all().contains(&UiTheme::MidnightRain));

        // Legacy config JSON without ui_theme / custom_themes must cleanly default
        let legacy: AppConfig = serde_json::from_str(r#"{"target_fps": 144}"#).unwrap();
        assert_eq!(legacy.ui_theme, UiTheme::OxideMidnight);
        assert!(legacy.theme_ambient_effects);
        assert!(legacy.custom_themes.is_empty());
        assert_eq!(legacy.active_custom_theme_id, None);
        assert_eq!(legacy.target_fps, 144);

        // Round-trip every one of the 12 built-in themes cleanly through AppConfig JSON
        for &theme in UiTheme::all() {
            assert!(!theme.label().is_empty());
            assert!(!theme.badge().is_empty());
            assert!(!theme.tagline().is_empty());
            let mut cfg = AppConfig::default();
            cfg.ui_theme = theme;
            cfg.theme_ambient_effects = theme == UiTheme::JapaneseSakura;
            let json = serde_json::to_string(&cfg).unwrap();
            let parsed: AppConfig = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed.ui_theme, theme);
            assert_eq!(parsed.theme_ambient_effects, theme == UiTheme::JapaneseSakura);
        }

        // Round-trip CustomTheme with GIF settings and deterministic seed
        let mut custom = CustomTheme::from_preset(
            "my_nebula".to_string(),
            "My Nebula GIF".to_string(),
            UiTheme::StarGazer,
            987654321,
        );
        custom.background_media = Some("my_nebula_bg.gif".to_string());
        custom.media_fit = BackgroundFitMode::Contain;
        custom.media_opacity = 0.55;
        custom.gif_speed = 1.25;
        custom.effect_style = ThemeEffectStyle::SolarSystem;
        let mut cfg = AppConfig::default();
        cfg.custom_themes.push(custom.clone());
        cfg.active_custom_theme_id = Some(custom.id.clone());
        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.active_custom_theme().unwrap(), &custom);
        assert_eq!(
            CustomTheme::next_deterministic_seed(12345),
            CustomTheme::next_deterministic_seed(12345)
        );
        assert_ne!(CustomTheme::next_deterministic_seed(12345), 12345);
    }

    #[test]
    fn test_icon_assets_valid_and_sync_refreshes_stale_files() {
        use crate::assets::{icon_data, ICON_ICO, ICON_PNG};

        assert_eq!(
            icon_data::ICON_RGBA.len(),
            (icon_data::ICON_WIDTH * icon_data::ICON_HEIGHT * 4) as usize
        );
        assert_eq!(icon_data::ICON_RGBA[3], 0, "top-left corner must be transparent");
        let center_idx = (((icon_data::ICON_HEIGHT / 2) * icon_data::ICON_WIDTH
            + (icon_data::ICON_WIDTH / 2))
            * 4) as usize;
        assert_eq!(
            icon_data::ICON_RGBA[center_idx + 3],
            255,
            "icon center must be fully opaque"
        );
        assert!(ICON_PNG.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(ICON_ICO.starts_with(&[0, 0, 1, 0]));

        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_icon_sync_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        let png_path = temp_dir.join("icon.png");
        let ico_path = temp_dir.join("icon.ico");
        fs::write(&png_path, b"stale-old-png").unwrap();
        fs::write(&ico_path, b"stale-old-ico").unwrap();

        Paths::sync_embedded_asset(&png_path, ICON_PNG);
        Paths::sync_embedded_asset(&ico_path, ICON_ICO);

        assert_eq!(fs::read(&png_path).unwrap(), ICON_PNG);
        assert_eq!(fs::read(&ico_path).unwrap(), ICON_ICO);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_m2_window_ergonomics_ui_scale_and_startup_tab_defaults_and_sanitization() {
        // Legacy JSON missing all M2 fields deserializes cleanly with defaults
        let legacy: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.window_x, None);
        assert_eq!(legacy.window_y, None);
        assert_eq!(legacy.window_width, None);
        assert_eq!(legacy.window_height, None);
        assert_eq!(legacy.startup_tab, StartupTab::RememberLast);
        assert_eq!(legacy.last_active_tab, None);
        assert!((legacy.ui_scale - 1.0).abs() < 1e-5);
        assert!(!legacy.compact_density);

        // sanitize_ui_scale handles extreme and non-finite inputs
        assert!((sanitize_ui_scale(f32::NAN) - 1.0).abs() < 1e-5);
        assert!((sanitize_ui_scale(f32::INFINITY) - 1.0).abs() < 1e-5);
        assert!((sanitize_ui_scale(f32::NEG_INFINITY) - 1.0).abs() < 1e-5);
        assert!((sanitize_ui_scale(0.0) - 1.0).abs() < 1e-5);
        assert!((sanitize_ui_scale(-1.0) - 1.0).abs() < 1e-5);
        assert!((sanitize_ui_scale(0.5) - 0.90).abs() < 1e-5);
        assert!((sanitize_ui_scale(1.15) - 1.15).abs() < 1e-5);
        assert!((sanitize_ui_scale(5.0) - 1.25).abs() < 1e-5);
        assert!((sanitize_ui_scale(999.0) - 1.25).abs() < 1e-5);

        // Invalid startup_tab & extreme ui_scale values in JSON never fail deserialization
        let weird: AppConfig = serde_json::from_str(
            r#"{
                "startup_tab": "NonExistentTab_99",
                "ui_scale": 999.0,
                "compact_density": true,
                "window_x": -32000.0,
                "window_width": 0.0
            }"#,
        )
        .unwrap();
        assert_eq!(weird.startup_tab, StartupTab::RememberLast);
        assert!((weird.ui_scale - 1.25).abs() < 1e-5);
        assert!(weird.compact_density);

        let num_tab: AppConfig = serde_json::from_str(r#"{"startup_tab": 12345, "ui_scale": -1.0}"#).unwrap();
        assert_eq!(num_tab.startup_tab, StartupTab::RememberLast);
        assert!((num_tab.ui_scale - 1.0).abs() < 1e-5);

        // Round-trip all StartupTab variants
        for &tab in &StartupTab::ALL {
            let mut cfg = AppConfig::default();
            cfg.startup_tab = tab;
            cfg.ui_scale = 1.15;
            let json = serde_json::to_string(&cfg).unwrap();
            let parsed: AppConfig = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed.startup_tab, tab);
            assert!((parsed.ui_scale - 1.15).abs() < 1e-5);
        }
    }

    #[test]
    fn test_m5_config_defaults_and_server_history_visit_stats() {
        let legacy_cfg: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(legacy_cfg.clean_logs);
        assert!(legacy_cfg.clean_http_cache);
        assert!(legacy_cfg.clean_crash_dumps);
        assert_eq!(legacy_cfg.log_retention_days, 1);
        assert!(!legacy_cfg.auto_clean_on_launch);
        assert!(!legacy_cfg.auto_clean_on_exit);
        assert_eq!(legacy_cfg.high_ping_alert_threshold_ms, 150);

        let legacy_entry: ServerHistoryEntry = serde_json::from_str(
            r#"{"place_id":1818,"job_id":"j1","server_ip":"1.2.3.4","location":"US","ping_ms":42,"timestamp":100}"#,
        )
        .unwrap();
        assert_eq!(legacy_entry.visit_count, 1);
        assert_eq!(legacy_entry.best_ping_ms, None);

        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_m5_cfg_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
            }
        }
        let _g = Guard;
        Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        for ping in [68, 21, 44] {
            AppState::record_server_history_with_user(
                "128.116.5.5",
                "Tokyo, JP",
                Some(ping),
                Some(1818),
                Some("job-m5-visit".to_string()),
                Some("Tester".to_string()),
            );
        }
        let s = AppState::load_raw();
        assert_eq!(s.server_history.len(), 1);
        assert_eq!(s.server_history[0].visit_count, 3);
        assert_eq!(s.server_history[0].best_ping_ms, Some(21));
        assert_eq!(s.server_history[0].ping_ms, Some(44));

        let key = s.server_history[0].entry_key();
        AppState::apply_server_history_probe_results(&[(key, Some(15), None, false)]);
        let s2 = AppState::load_raw();
        assert_eq!(s2.server_history[0].visit_count, 3);
        assert_eq!(s2.server_history[0].best_ping_ms, Some(15));
        assert_eq!(s2.server_history[0].ping_ms, Some(15));

        drop(_g);
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_m6_discord_privacy_and_studio_config_defaults_and_roundtrip() {
        let legacy: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(!legacy.discord_hide_experience_name);
        assert!(!legacy.discord_hide_join_button);
        assert_eq!(legacy.discord_studio_detail, "");
        assert!(legacy.discord_enable_studio_rpc);

        let mut cfg = AppConfig::default();
        cfg.discord_hide_experience_name = true;
        cfg.discord_hide_join_button = true;
        cfg.discord_studio_detail = "  Editing \u{1F680} Map  ".to_string();
        cfg.discord_enable_studio_rpc = false;

        let json = serde_json::to_string(&cfg).unwrap();
        let roundtrip: AppConfig = serde_json::from_str(&json).unwrap();
        assert!(roundtrip.discord_hide_experience_name);
        assert!(roundtrip.discord_hide_join_button);
        assert_eq!(roundtrip.discord_studio_detail, "  Editing \u{1F680} Map  ");
        assert!(!roundtrip.discord_enable_studio_rpc);
    }

    #[test]
    fn test_app_state_save_skips_transient_and_refresh_in_place_tracks_disk_meta() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_test_refresh_in_place_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                Paths::set_test_server_state_path(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _g = Guard(temp_dir.clone());
        Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        Paths::set_test_server_state_path(Some(temp_dir.join("active_server.json")));

        // 1. AppState::save() must serialize directly without persisting #[serde(skip)] fields
        let mut st = AppState::default();
        st.last_place_id = Some(424242);
        st.last_server_ip = Some("128.116.1.2".to_string());
        st.last_server_location = Some("Frankfurt, DE".to_string());
        st.last_server_ping = Some(29);
        st.server_status = ServerStatus::InGame;
        st.save().unwrap();

        let disk_text = fs::read_to_string(Paths::state_file()).unwrap();
        assert!(disk_text.contains("424242"));
        assert!(!disk_text.contains("last_server_ip"));
        assert!(!disk_text.contains("last_server_location"));
        assert!(!disk_text.contains("last_server_ping"));
        assert!(!disk_text.contains("server_status"));

        // 2. refresh_in_place_with_running loads once on cold disk_meta, then skips disk re-read
        let mut live = AppState::default();
        let mut disk_meta = None;
        live.refresh_in_place_with_running(&mut disk_meta, false);
        assert_eq!(live.last_place_id, Some(424242));
        assert!(disk_meta.is_some());
        assert_eq!(live.server_status, ServerStatus::NotRunning);

        // Mutate a persistent field in memory to prove unchanged disk_meta does NOT re-read disk
        live.last_place_id = Some(999999);
        live.refresh_in_place_with_running(&mut disk_meta, false);
        assert_eq!(
            live.last_place_id,
            Some(999999),
            "Unchanged state.json metadata must not reload or overwrite in-place state"
        );

        // Write updated state.json with a different length -> refresh_in_place must reload
        st.last_place_id = Some(777777777);
        st.last_job_id = Some("job-updated-refresh".to_string());
        st.save().unwrap();

        live.refresh_in_place_with_running(&mut disk_meta, false);
        assert_eq!(live.last_place_id, Some(777777777));
        assert_eq!(live.last_job_id.as_deref(), Some("job-updated-refresh"));

        // 3. AppConfig::save() writes both config.json and non-fsync config.json.bak
        let mut cfg = AppConfig::default();
        cfg.target_fps = 240;
        cfg.save().unwrap();
        assert!(Paths::config_file().is_file());
        assert!(Paths::config_backup_file().is_file());
        let bak_text = fs::read_to_string(Paths::config_backup_file()).unwrap();
        assert!(bak_text.contains("\"target_fps\": 240"));
    }

    #[test]
    fn test_default_server_notification_prefers_hud_over_windows_toast() {
        let def = AppConfig::default();
        assert!(def.enable_server_notification);
        assert!(!def.server_notify_windows_toast);
        assert!(def.server_notify_top_right_overlay);

        let from_empty: AppConfig = serde_json::from_str("{}").expect("empty JSON deserializes");
        assert!(from_empty.enable_server_notification);
        assert!(!from_empty.server_notify_windows_toast);
        assert!(from_empty.server_notify_top_right_overlay);
    }

    #[test]
    fn test_window_layout_and_subtle_pattern_defaults_and_roundtrip() {
        assert_eq!(WindowLayout::default(), WindowLayout::LeftSidebar);
        assert_eq!(
            WindowLayout::all(),
            &[
                WindowLayout::LeftSidebar,
                WindowLayout::TopTabs,
                WindowLayout::SlimIconDock,
            ]
        );
        for &layout in WindowLayout::all() {
            assert!(!layout.display_name().is_empty());
        }

        let def = AppConfig::default();
        assert_eq!(def.window_layout, WindowLayout::LeftSidebar);
        assert!(def.subtle_bg_pattern);

        let legacy: AppConfig = serde_json::from_str("{}").expect("legacy JSON deserializes");
        assert_eq!(legacy.window_layout, WindowLayout::LeftSidebar);
        assert!(legacy.subtle_bg_pattern);

        for &layout in WindowLayout::all() {
            for subtle in [false, true] {
                let mut cfg = AppConfig::default();
                cfg.window_layout = layout;
                cfg.subtle_bg_pattern = subtle;
                let json = serde_json::to_string(&cfg).unwrap();
                let parsed: AppConfig = serde_json::from_str(&json).unwrap();
                assert_eq!(parsed.window_layout, layout);
                assert_eq!(parsed.subtle_bg_pattern, subtle);
            }
        }
    }

    #[test]
    fn test_atomic_write_file_failure_returns_err_without_truncating_existing() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_atomic_fail_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let target = temp_dir.join("protected.json");
        let original = r#"{"target_fps":165,"keep":"yes"}"#;
        fs::write(&target, original).unwrap();

        struct RoGuard(PathBuf, PathBuf);
        impl Drop for RoGuard {
            fn drop(&mut self) {
                if let Ok(m) = fs::metadata(&self.0) {
                    let mut p = m.permissions();
                    p.set_readonly(false);
                    let _ = fs::set_permissions(&self.0, p);
                }
                let _ = fs::remove_dir_all(&self.1);
            }
        }
        let _guard = RoGuard(target.clone(), temp_dir.clone());

        let mut perms = fs::metadata(&target).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&target, perms).unwrap();

        let res = atomic_write_file(&target, r#"{"target_fps":60}"#);
        assert!(res.is_err(), "atomic_write_file must return Err on failed replace");
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            original,
            "Existing target file must never be truncated or modified when atomic replace fails"
        );
        // No orphaned temp files left behind
        let tmp_count = fs::read_dir(&temp_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .count();
        assert_eq!(tmp_count, 0, "Temp file must be cleaned up on atomic write failure");
    }

    #[test]
    fn test_config_load_lenient_merge_on_unknown_enum_variant_no_quarantine() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_lenient_cfg_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let cfg_path = temp_dir.join("config.json");

        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_config_path(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Guard(temp_dir.clone());
        Paths::set_test_config_path(Some(cfg_path.clone()));

        let future_json = r#"{
            "target_fps": 360,
            "hide_server_ip": true,
            "ui_theme": "FutureUnknownTheme999",
            "future_unrecognized_field": 42
        }"#;
        fs::write(&cfg_path, future_json).unwrap();

        let loaded = AppConfig::try_load().expect("Lenient load must succeed on unknown enum");
        assert_eq!(loaded.target_fps, 360);
        assert!(loaded.hide_server_ip);
        assert_eq!(loaded.ui_theme, UiTheme::OxideMidnight);

        // Zero quarantine files created and disk file preserved intact
        let quarantined = fs::read_dir(&temp_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("corrupted"))
            .count();
        assert_eq!(quarantined, 0, "Unknown enum variant must never trigger quarantine");
        assert_eq!(fs::read_to_string(&cfg_path).unwrap(), future_json);
    }

    #[test]
    fn test_server_history_probe_preserves_favorites_and_record_index_shift() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_hist_probe_shift_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Guard(temp_dir.clone());
        Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        let fav = ServerHistoryEntry {
            place_id: Some(1818),
            job_id: Some("job-fav-keep".to_string()),
            game_name: Some("FavGame".to_string()),
            username: None,
            server_ip: "128.116.10.10".to_string(),
            location: "Tokyo, JP".to_string(),
            ping_ms: Some(25),
            timestamp: 100,
            visit_count: 1,
            best_ping_ms: Some(25),
        };
        let non_fav = ServerHistoryEntry {
            place_id: Some(1818),
            job_id: Some("job-drop-me".to_string()),
            game_name: Some("DropGame".to_string()),
            username: None,
            server_ip: "128.116.10.11".to_string(),
            location: "Dallas, US".to_string(),
            ping_ms: Some(40),
            timestamp: 101,
            visit_count: 1,
            best_ping_ms: Some(40),
        };
        let mut st = AppState::default();
        st.favorite_servers.insert(fav.stable_id());
        st.server_history = vec![fav.clone(), non_fav.clone()];
        st.save().unwrap();

        let removed = AppState::apply_server_history_probe_results(&[
            (fav.entry_key(), None, None, true),
            (non_fav.entry_key(), None, None, true),
        ]);
        assert_eq!(removed.len(), 1);
        let after_probe = AppState::load_raw();
        assert_eq!(after_probe.server_history.len(), 1);
        assert_eq!(after_probe.server_history[0].job_id.as_deref(), Some("job-fav-keep"));

        // Index-shift regression: earlier entry matches kept IP (no job_id), later entry matches job_id
        let mut shift_state = AppState::default();
        shift_state.server_history = vec![
            ServerHistoryEntry {
                place_id: Some(555),
                job_id: None,
                game_name: None,
                username: None,
                server_ip: "128.116.20.20".to_string(),
                location: "Unknown Location".to_string(),
                ping_ms: Some(50),
                timestamp: 10,
                visit_count: 1,
                best_ping_ms: Some(50),
            },
            ServerHistoryEntry {
                place_id: Some(555),
                job_id: Some("job-shift-keep".to_string()),
                game_name: Some("ShiftGame".to_string()),
                username: None,
                server_ip: "128.116.20.20".to_string(),
                location: "Los Angeles, US".to_string(),
                ping_ms: Some(20),
                timestamp: 20,
                visit_count: 1,
                best_ping_ms: Some(20),
            },
        ];
        shift_state.save().unwrap();

        // Matching by different relay IP + same job_id picks existing_idx == 1,
        // while index 0 matches kept_ip ("128.116.20.20") and is removed at i == 0 < existing_idx!
        AppState::record_server_history_with_user(
            "128.116.20.99",
            "Los Angeles, US",
            Some(19),
            Some(555),
            Some("job-shift-keep".to_string()),
            None,
        );
        let after_shift = AppState::load_raw();
        assert_eq!(
            after_shift.server_history.len(),
            1,
            "Earlier duplicate must be removed without also deleting the shifted kept entry"
        );
        assert_eq!(
            after_shift.server_history[0].job_id.as_deref(),
            Some("job-shift-keep")
        );
    }

    #[test]
    fn test_config_file_lock_same_thread_reentrancy_no_deadlock() {
        let outer = ConfigFileLock::acquire();
        assert!(outer.is_locked());
        let inner = ConfigFileLock::acquire();
        assert!(inner.is_locked());
        let tried = ConfigFileLock::try_acquire(100);
        assert!(tried.is_some());
        assert!(tried.as_ref().unwrap().is_locked());
        drop(tried);
        drop(inner);
        drop(outer);

        let after = ConfigFileLock::try_acquire(5_000);
        assert!(after.is_some());
    }

    #[test]
    fn test_cursor_and_theme_resolve_path_blocks_drive_relative_and_rooted_paths() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_resolve_path_sec_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("cursors")).unwrap();
        fs::create_dir_all(temp_dir.join("themes")).unwrap();
        fs::write(temp_dir.join("cursors").join("ok.png"), b"png").unwrap();
        fs::write(temp_dir.join("themes").join("ok.gif"), b"gif").unwrap();

        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_oxidestrap_dir(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Guard(temp_dir.clone());
        Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        for bad in [
            "C:foo.png",
            "\\foo.png",
            "/foo.png",
            "../secret.png",
            "..\\secret.png",
            "\\\\server\\share\\a.png",
            "ok.png:ads",
        ] {
            let slot = CursorSlotConfig {
                path: Some(bad.to_string()),
                ..Default::default()
            };
            assert!(
                slot.resolve_path().is_none(),
                "CursorSlotConfig must reject unsafe path {:?}",
                bad
            );
            let mut ct = CustomTheme::default();
            ct.background_media = Some(bad.to_string());
            assert!(
                ct.resolve_media_path().is_none(),
                "CustomTheme must reject unsafe path {:?}",
                bad
            );
        }

        let good_slot = CursorSlotConfig {
            path: Some("ok.png".to_string()),
            ..Default::default()
        };
        assert_eq!(good_slot.resolve_path(), Some(temp_dir.join("cursors").join("ok.png")));

        let mut good_ct = CustomTheme::default();
        good_ct.background_media = Some("ok.gif".to_string());
        assert_eq!(good_ct.resolve_media_path(), Some(temp_dir.join("themes").join("ok.gif")));
    }

    #[test]
    fn test_app_state_game_mode_and_smart_fps_backup_contracts() {
        let def_state = AppState::default();
        assert_eq!(def_state.previous_game_mode_enabled, None);
        assert!(!def_state.game_mode_managed_by_oxidestrap);
        assert_eq!(def_state.cached_version_channel, None);

        // Legacy state.json compatibility (previous_game_mode_enabled null or number)
        let st_null: AppState =
            serde_json::from_str(r#"{"previous_game_mode_enabled": null}"#).unwrap();
        assert_eq!(st_null.previous_game_mode_enabled, None);
        assert!(!st_null.game_mode_managed_by_oxidestrap);

        let st_val: AppState = serde_json::from_str(
            r#"{"previous_game_mode_enabled": 1, "game_mode_managed_by_oxidestrap": true, "cached_version_channel": "LIVE"}"#,
        )
        .unwrap();
        assert_eq!(st_val.previous_game_mode_enabled, Some(1));
        assert!(st_val.game_mode_managed_by_oxidestrap);
        assert_eq!(st_val.cached_version_channel.as_deref(), Some("LIVE"));

        // SmartFpsBackup partial JSON deserializes cleanly with #[serde(default)] + custom_flags
        let partial_backup: SmartFpsBackup =
            serde_json::from_str(r#"{"target_fps": 144}"#).unwrap();
        assert_eq!(partial_backup.target_fps, 144);
        assert_eq!(partial_backup.custom_flags, None);
    }

    #[test]
    fn test_auto_send_crash_reports_defaults_one_time_migration_and_permanent_opt_out() {
        // 1. Fresh AppConfig::default() starts enabled and already migrated
        let fresh = AppConfig::default();
        assert!(fresh.enable_crash_reports);
        assert!(fresh.auto_send_crash_reports);
        assert!(fresh.auto_send_crash_reports_migrated_v2);

        // Minimal empty JSON defaults auto_send_crash_reports to true while migrated flag starts false
        let minimal: AppConfig = serde_json::from_str("{}").unwrap();
        assert!(minimal.enable_crash_reports);
        assert!(minimal.auto_send_crash_reports);
        assert!(!minimal.auto_send_crash_reports_migrated_v2);

        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_auto_send_mig_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        let cfg_path = temp_dir.join("config.json");
        let bak_path = temp_dir.join("config.json.bak");

        struct Guard(PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                Paths::set_test_config_path(None);
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Guard(temp_dir.clone());
        Paths::set_test_config_path(Some(cfg_path.clone()));

        // 2. Old pre-upgrade config.json with auto_send_crash_reports=false and no migrated_v2 key
        //    automatically migrates once and persists both flags to disk immediately.
        let legacy_json = r#"{
            "target_fps": 165,
            "enable_crash_reports": true,
            "auto_send_crash_reports": false
        }"#;
        fs::write(&cfg_path, legacy_json).unwrap();

        let migrated = AppConfig::try_load().expect("Legacy config migration load must succeed");
        assert_eq!(migrated.target_fps, 165);
        assert!(migrated.enable_crash_reports);
        assert!(migrated.auto_send_crash_reports);
        assert!(migrated.auto_send_crash_reports_migrated_v2);

        // Verify disk file and backup were persisted immediately with migration flags set
        let persisted_raw: AppConfig =
            serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
        assert!(persisted_raw.auto_send_crash_reports);
        assert!(persisted_raw.auto_send_crash_reports_migrated_v2);
        assert!(bak_path.is_file());
        let persisted_bak: AppConfig =
            serde_json::from_str(&fs::read_to_string(&bak_path).unwrap()).unwrap();
        assert!(persisted_bak.auto_send_crash_reports);
        assert!(persisted_bak.auto_send_crash_reports_migrated_v2);

        // 3. User disables auto_send_crash_reports and saves -> opt-out persists permanently across reloads
        let mut opted_out = migrated;
        opted_out.auto_send_crash_reports = false;
        opted_out.save().unwrap();

        let reloaded_1 = AppConfig::try_load().unwrap();
        assert!(!reloaded_1.auto_send_crash_reports);
        assert!(reloaded_1.auto_send_crash_reports_migrated_v2);

        let reloaded_2 = AppConfig::load();
        assert!(!reloaded_2.auto_send_crash_reports);
        assert!(reloaded_2.auto_send_crash_reports_migrated_v2);
    }
}
