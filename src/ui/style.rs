use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, Visuals};

pub struct StyleManager;

impl StyleManager {
    pub const PREVIEW_FONT_NAME: &'static str = "ActiveFontTheme";

    pub fn setup_fonts(ctx: &egui::Context) {
        let mut fonts = egui::FontDefinitions::default();

        // 1. Embed and register Noto Sans
        fonts.font_data.insert(
            "NotoSans".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/NotoSans-Regular.ttf")),
        );

        // 2. Embed and register authentic Roblox Builder Sans & Minecraft
        fonts.font_data.insert(
            "BuilderSans".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/BuilderSans-Regular.otf")),
        );
        fonts.font_data.insert(
            "Minecraft".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/Minecraft.otf")),
        );

        // 3. Put NotoSans as the primary font for all Proportional UI text
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "NotoSans".to_owned());

        // 4. Register a dedicated TitleFont family (using default sans/light for distinct branding)
        fonts.families.insert(
            FontFamily::Name("TitleFont".into()),
            vec!["Ubuntu-Light".to_owned(), "NotoSans".to_owned()],
        );

        // 5. Default ActiveFontTheme to BuilderSans
        fonts.families.insert(
            FontFamily::Name(Self::PREVIEW_FONT_NAME.into()),
            vec!["BuilderSans".to_owned(), "NotoSans".to_owned()],
        );

        ctx.set_fonts(fonts);
    }

    /// Lightweight font setup for fast-boot splash windows (skips preview fonts like Minecraft/BuilderSans).
    pub fn setup_splash_fonts(ctx: &egui::Context) {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "NotoSans".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/NotoSans-Regular.ttf")),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "NotoSans".to_owned());
        fonts.families.insert(
            FontFamily::Name("TitleFont".into()),
            vec!["Ubuntu-Light".to_owned(), "NotoSans".to_owned()],
        );
        ctx.set_fonts(fonts);
    }

    pub fn apply_preview_font(ctx: &egui::Context, config: &crate::config::AppConfig) {
        let mut fonts = egui::FontDefinitions::default();

        // 1. Base fonts
        fonts.font_data.insert(
            "NotoSans".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/NotoSans-Regular.ttf")),
        );
        fonts.font_data.insert(
            "BuilderSans".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/BuilderSans-Regular.otf")),
        );
        fonts.font_data.insert(
            "Minecraft".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/Minecraft.otf")),
        );

        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "NotoSans".to_owned());

        fonts.families.insert(
            FontFamily::Name("TitleFont".into()),
            vec!["Ubuntu-Light".to_owned(), "NotoSans".to_owned()],
        );

        // 2. Resolve preview font based on theme
        match config.font_theme {
            crate::config::FontTheme::Default => {
                fonts.families.insert(
                    FontFamily::Name(Self::PREVIEW_FONT_NAME.into()),
                    vec!["BuilderSans".to_owned(), "NotoSans".to_owned()],
                );
            }
            crate::config::FontTheme::Minecraft => {
                fonts.families.insert(
                    FontFamily::Name(Self::PREVIEW_FONT_NAME.into()),
                    vec!["Minecraft".to_owned(), "NotoSans".to_owned()],
                );
            }
            _ => {
                let custom_bytes = if let Some(font_path) = crate::mods::asset_manager::AssetModManager::resolve_font_source(config) {
                    std::fs::read(&font_path).ok()
                } else {
                    None
                };

                if let Some(bytes) = custom_bytes {
                    fonts.font_data.insert(
                        Self::PREVIEW_FONT_NAME.to_owned(),
                        egui::FontData::from_owned(bytes),
                    );
                    fonts.families.insert(
                        FontFamily::Name(Self::PREVIEW_FONT_NAME.into()),
                        vec![Self::PREVIEW_FONT_NAME.to_owned(), "NotoSans".to_owned()],
                    );
                } else {
                    fonts.families.insert(
                        FontFamily::Name(Self::PREVIEW_FONT_NAME.into()),
                        vec!["BuilderSans".to_owned(), "NotoSans".to_owned()],
                    );
                }
            }
        }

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
}

