pub mod icon_data;

/// Embedded audio assets for death sound customization
pub const SOUND_CLASSIC_OOF: &'static [u8] = include_bytes!("sounds/ouch_classic.ogg");
pub const SOUND_MINECRAFT_HURT: &'static [u8] = include_bytes!("sounds/ouch_minecraft.ogg");
/// Canonical alias for Minecraft hurt/damage sound
pub const SOUND_MINECRAFT_DAMAGE: &'static [u8] = SOUND_MINECRAFT_HURT;
pub const SOUND_DEFAULT_PUFF: &'static [u8] = include_bytes!("sounds/ouch_default.ogg");

/// Embedded application icon PNG for Windows Toast Notifications
pub const ICON_PNG: &'static [u8] = include_bytes!("../../assets/icon.png");

/// Embedded application icon ICO for Windows Shell tray balloons and Win32 icon loading
pub const ICON_ICO: &'static [u8] = include_bytes!("../../assets/icon.ico");
