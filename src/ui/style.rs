use std::path::PathBuf;
use std::sync::OnceLock;
use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, Visuals};

static WINDOWS_EMOJI_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_SYMBOL_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();

fn load_windows_system_font(filename: &str) -> Option<&'static [u8]> {
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let candidates = [
        windir.join("Fonts").join(filename),
        PathBuf::from(r"C:\Windows\Fonts").join(filename),
    ];
    for path in &candidates {
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() {
                let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                return Some(leaked);
            }
        }
    }
    None
}

fn cached_emoji_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_EMOJI_FONT_BYTES.get_or_init(|| load_windows_system_font("seguiemj.ttf"))
}

fn cached_symbol_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_SYMBOL_FONT_BYTES.get_or_init(|| load_windows_system_font("seguisym.ttf"))
}

fn append_emoji_fallbacks(family_list: &mut Vec<String>, has_emoji: bool, has_symbol: bool) {
    if has_emoji && !family_list.iter().any(|name| name == "SegoeUIEmoji") {
        family_list.push("SegoeUIEmoji".to_owned());
    }
    if has_symbol && !family_list.iter().any(|name| name == "SegoeUISymbol") {
        family_list.push("SegoeUISymbol".to_owned());
    }
}

pub struct StyleManager;

impl StyleManager {
    pub const PREVIEW_FONT_NAME: &'static str = "ActiveFontTheme";

    /// Pre-loads Windows emoji/symbol fallback font buffers in parallel before GUI initialization.
    pub fn prewarm_system_fonts() {
        std::thread::scope(|s| {
            s.spawn(|| {
                let _ = cached_emoji_font_bytes();
            });
            s.spawn(|| {
                let _ = cached_symbol_font_bytes();
            });
        });
    }

    fn build_fonts_internal(
        include_preview_fonts: bool,
        config: Option<&crate::config::AppConfig>,
    ) -> egui::FontDefinitions {
        let mut fonts = egui::FontDefinitions::default();

        fonts.font_data.insert(
            "NotoSans".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/NotoSans-Regular.ttf")),
        );

        if include_preview_fonts {
            fonts.font_data.insert(
                "BuilderSans".to_owned(),
                egui::FontData::from_static(include_bytes!("../assets/BuilderSans-Regular.otf")),
            );
            fonts.font_data.insert(
                "Minecraft".to_owned(),
                egui::FontData::from_static(include_bytes!("../assets/Minecraft.otf")),
            );
        }

        let has_emoji = if let Some(bytes) = cached_emoji_font_bytes() {
            fonts.font_data.insert(
                "SegoeUIEmoji".to_owned(),
                egui::FontData::from_static(bytes),
            );
            true
        } else {
            false
        };

        let has_symbol = if let Some(bytes) = cached_symbol_font_bytes() {
            fonts.font_data.insert(
                "SegoeUISymbol".to_owned(),
                egui::FontData::from_static(bytes),
            );
            true
        } else {
            false
        };

        let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
        proportional.insert(0, "NotoSans".to_owned());
        append_emoji_fallbacks(proportional, has_emoji, has_symbol);

        let mut title_family = vec!["Ubuntu-Light".to_owned(), "NotoSans".to_owned()];
        append_emoji_fallbacks(&mut title_family, has_emoji, has_symbol);
        fonts.families.insert(FontFamily::Name("TitleFont".into()), title_family);

        if include_preview_fonts {
            let mut preview_family = match config.map(|c| &c.font_theme) {
                Some(crate::config::FontTheme::Minecraft) => {
                    vec!["Minecraft".to_owned(), "NotoSans".to_owned()]
                }
                Some(crate::config::FontTheme::Default) | None => {
                    vec!["BuilderSans".to_owned(), "NotoSans".to_owned()]
                }
                Some(_) => {
                    let custom_bytes = config
                        .and_then(crate::mods::asset_manager::AssetModManager::resolve_font_source)
                        .and_then(|p| std::fs::read(&p).ok());
                    if let Some(bytes) = custom_bytes {
                        fonts.font_data.insert(
                            Self::PREVIEW_FONT_NAME.to_owned(),
                            egui::FontData::from_owned(bytes),
                        );
                        vec![Self::PREVIEW_FONT_NAME.to_owned(), "NotoSans".to_owned()]
                    } else {
                        vec!["BuilderSans".to_owned(), "NotoSans".to_owned()]
                    }
                }
            };
            append_emoji_fallbacks(&mut preview_family, has_emoji, has_symbol);
            fonts
                .families
                .insert(FontFamily::Name(Self::PREVIEW_FONT_NAME.into()), preview_family);
        }

        fonts
    }

    pub fn setup_fonts(ctx: &egui::Context) {
        let fonts = Self::build_fonts_internal(true, None);
        ctx.set_fonts(fonts);
    }

    /// Single-pass font setup including the configured preview font theme (avoids double Frame 1 font rebuild).
    pub fn setup_fonts_for_config(ctx: &egui::Context, config: &crate::config::AppConfig) {
        let fonts = Self::build_fonts_internal(true, Some(config));
        ctx.set_fonts(fonts);
    }

    /// Lightweight font setup for fast-boot splash windows (skips preview fonts like Minecraft/BuilderSans).
    pub fn setup_splash_fonts(ctx: &egui::Context) {
        let fonts = Self::build_fonts_internal(false, None);
        ctx.set_fonts(fonts);
    }

    pub fn apply_preview_font(ctx: &egui::Context, config: &crate::config::AppConfig) {
        let fonts = Self::build_fonts_internal(true, Some(config));
        ctx.set_fonts(fonts);
    }

    pub fn preview_font(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(Self::PREVIEW_FONT_NAME.into()))
    }

    pub fn apply_theme(ctx: &egui::Context) {
        let mut visuals = Visuals::dark();

        // Slightly transparent dark-glass palette (compatible with Windows 7 - Windows 11)
        let bg_glass = Color32::from_rgba_premultiplied(16, 18, 26, 230); // ~90% opacity
        let container_glass = Color32::from_rgba_premultiplied(24, 28, 40, 220);
        let border_subtle = Color32::from_rgba_premultiplied(42, 48, 68, 255);

        visuals.override_text_color = Some(Color32::from_rgb(230, 235, 245));
        visuals.panel_fill = bg_glass;
        visuals.window_fill = bg_glass;
        visuals.faint_bg_color = container_glass;
        visuals.extreme_bg_color = Color32::from_rgba_premultiplied(12, 14, 20, 240);

        // Window and dialog rounding for consistent aesthetic curves
        visuals.window_rounding = Rounding::same(10.0);
        visuals.menu_rounding = Rounding::same(8.0);

        // Rounded corners for modern aesthetics
        visuals.widgets.noninteractive.rounding = Rounding::same(6.0);
        visuals.widgets.inactive.rounding = Rounding::same(6.0);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);
        visuals.widgets.active.rounding = Rounding::same(6.0);

        // Refined button and interactive widget styling
        visuals.widgets.inactive.bg_fill = Color32::from_rgba_premultiplied(28, 34, 48, 220);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border_subtle);

        visuals.widgets.hovered.bg_fill = Color32::from_rgba_premultiplied(42, 52, 76, 240);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(60, 130, 225));

        visuals.widgets.active.bg_fill = Color32::from_rgba_premultiplied(32, 70, 135, 255);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(90, 160, 255));

        // Accents & Sliders
        visuals.selection.bg_fill = Color32::from_rgb(30, 85, 165);
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(80, 150, 240));

        ctx.set_visuals(visuals);
    }

    pub fn title_font(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("TitleFont".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, FontTheme};

    #[test]
    fn test_style_manager_font_setup_and_preview_switching() {
        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);

        let mut config = AppConfig::default();
        config.font_theme = FontTheme::Default;
        StyleManager::apply_preview_font(&ctx, &config);

        config.font_theme = FontTheme::ComicSans;
        StyleManager::apply_preview_font(&ctx, &config);

        config.font_theme = FontTheme::Verdana;
        StyleManager::apply_preview_font(&ctx, &config);

        config.font_theme = FontTheme::Custom;
        config.custom_font_path = Some("nonexistent_font.ttf".to_string());
        StyleManager::apply_preview_font(&ctx, &config);

        let preview_fid = StyleManager::preview_font(13.5);
        assert_eq!(preview_fid.size, 13.5);
        assert_eq!(preview_fid.family, FontFamily::Name(StyleManager::PREVIEW_FONT_NAME.into()));
    }

    #[test]
    fn test_style_manager_emoji_font_fallback_loads_cleanly() {
        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);

        let sample = "Game \u{1F525} Title \u{2694}\u{FE0F} v2";
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                let galley = fonts.layout_no_wrap(
                    sample.to_string(),
                    FontId::proportional(14.0),
                    Color32::WHITE,
                );
                assert!(!galley.rows.is_empty());
            });
        });

        // If Windows emoji font exists on host, ensure it loads and caches cleanly
        if std::path::Path::new(r"C:\Windows\Fonts\seguiemj.ttf").is_file() {
            assert!(cached_emoji_font_bytes().is_some());
        }
    }
}

