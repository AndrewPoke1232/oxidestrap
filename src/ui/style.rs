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
    pub const WINDOW_BG_FILL: Color32 = Color32::from_rgba_premultiplied(16, 18, 26, 230);
    pub const WINDOW_BORDER_COLOR: Color32 = Color32::from_rgb(42, 48, 68);
    pub const WINDOW_ROUNDING: f32 = 10.0;
    pub const WINDOW_BORDER_INSET: f32 = 0.5;

    /// Builds the unified OxideStrap outer window shape.
    /// Shrinking `window_rect` by `1.0` when windowed keeps `epaint`'s `1.0px` outside stroke
    /// (`[0.0..1.0]` and `[W-1.0..W]`) completely inside the viewport on all four straight edges
    /// as well as all four rounded corners.
    #[allow(dead_code)]
    pub fn build_window_outer_shape(window_rect: egui::Rect, is_maximized: bool) -> egui::Shape {
        if is_maximized {
            egui::Frame::none()
                .fill(Self::WINDOW_BG_FILL)
                .rounding(Rounding::ZERO)
                .paint(window_rect)
        } else {
            let inset_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET);
            egui::Frame::none()
                .fill(Self::WINDOW_BG_FILL)
                .stroke(Stroke::new(1.0_f32, Self::WINDOW_BORDER_COLOR))
                .rounding(Rounding::same(Self::WINDOW_ROUNDING))
                .paint(inset_rect)
        }
    }

    #[allow(dead_code)]
    pub fn paint_window_outer_frame(ctx: &egui::Context, is_maximized: bool) {
        Self::paint_window_outer_frame_themed(
            ctx,
            is_maximized,
            crate::config::UiTheme::OxideMidnight,
            false,
            0.0,
        );
    }

    pub fn paint_window_outer_frame_themed(
        ctx: &egui::Context,
        is_maximized: bool,
        theme: crate::config::UiTheme,
        ambient_effects: bool,
        time_secs: f64,
    ) {
        let window_rect = ctx.screen_rect();
        if window_rect.width() <= 2.0 || window_rect.height() <= 2.0 {
            return;
        }
        let palette = crate::ui::themes::ThemePalette::for_theme(theme);
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        if is_maximized {
            bg_painter.rect_filled(window_rect, Rounding::ZERO, palette.window_bg);
            if ambient_effects {
                crate::ui::themes::paint_theme_backdrop(
                    &bg_painter,
                    window_rect,
                    Rounding::ZERO,
                    theme,
                    crate::ui::themes::BackdropMode::WindowAmbient,
                    time_secs,
                );
            }
        } else {
            let inset_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET);
            let rounding = Rounding::same(Self::WINDOW_ROUNDING);
            bg_painter.rect_filled(inset_rect, rounding, palette.window_bg);
            if ambient_effects {
                let inner_rect = inset_rect.shrink(0.5);
                let inner_rounding = Rounding::same((Self::WINDOW_ROUNDING - 0.5).max(0.0));
                crate::ui::themes::paint_theme_backdrop(
                    &bg_painter,
                    inner_rect,
                    inner_rounding,
                    theme,
                    crate::ui::themes::BackdropMode::WindowAmbient,
                    time_secs,
                );
            }
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("oxide_window_outer_border"),
            ))
            .rect_stroke(
                inset_rect,
                rounding,
                Stroke::new(1.0_f32, palette.window_border),
            );
        }
    }

    /// Paints the window outer frame for a custom user theme (including rounded-clipped
    /// background image/GIF and deterministic effects). Returns `true` if animation repaints are needed.
    pub fn paint_window_outer_frame_custom(
        ctx: &egui::Context,
        is_maximized: bool,
        custom: &crate::config::CustomTheme,
        ambient_effects: bool,
        time_secs: f64,
    ) -> bool {
        let window_rect = ctx.screen_rect();
        if window_rect.width() <= 2.0 || window_rect.height() <= 2.0 {
            return false;
        }
        let palette = crate::ui::themes::ThemePalette::from_custom(custom);
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        if is_maximized {
            bg_painter.rect_filled(window_rect, Rounding::ZERO, palette.window_bg);
            crate::ui::themes::paint_custom_theme_backdrop(
                ctx,
                &bg_painter,
                window_rect,
                Rounding::ZERO,
                custom,
                ambient_effects,
                crate::ui::themes::BackdropMode::WindowAmbient,
                time_secs,
            )
        } else {
            let inset_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET);
            let rounding = Rounding::same(Self::WINDOW_ROUNDING);
            bg_painter.rect_filled(inset_rect, rounding, palette.window_bg);
            let inner_rect = inset_rect.shrink(0.5);
            let inner_rounding = Rounding::same((Self::WINDOW_ROUNDING - 0.5).max(0.0));
            let animated = crate::ui::themes::paint_custom_theme_backdrop(
                ctx,
                &bg_painter,
                inner_rect,
                inner_rounding,
                custom,
                ambient_effects,
                crate::ui::themes::BackdropMode::WindowAmbient,
                time_secs,
            );
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("oxide_window_outer_border"),
            ))
            .rect_stroke(
                inset_rect,
                rounding,
                Stroke::new(1.0_f32, palette.window_border),
            );
            animated
        }
    }

    /// Unified window frame painter honoring either the active custom theme or built-in `ui_theme`.
    /// Returns `true` when animation repaints (procedural effects or animated GIF) are active.
    pub fn paint_window_outer_frame_for_config(
        ctx: &egui::Context,
        is_maximized: bool,
        config: &crate::config::AppConfig,
        time_secs: f64,
    ) -> bool {
        if let Some(custom) = config.active_custom_theme() {
            Self::paint_window_outer_frame_custom(
                ctx,
                is_maximized,
                custom,
                config.theme_ambient_effects,
                time_secs,
            )
        } else {
            Self::paint_window_outer_frame_themed(
                ctx,
                is_maximized,
                config.ui_theme,
                config.theme_ambient_effects,
                time_secs,
            );
            config.theme_ambient_effects && crate::ui::themes::ThemePalette::is_animated(config.ui_theme)
        }
    }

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

    #[allow(dead_code)]
    pub fn apply_theme(ctx: &egui::Context) {
        Self::apply_theme_variant(ctx, crate::config::UiTheme::OxideMidnight);
    }

    pub fn apply_palette(ctx: &egui::Context, p: crate::ui::themes::ThemePalette) {
        let mut visuals = Visuals::dark();

        // Translucent dark-glass palette (compatible with Windows 7 - Windows 11)
        visuals.override_text_color = Some(p.text_primary);
        visuals.panel_fill = p.window_bg;
        visuals.window_fill = p.window_bg;
        visuals.window_stroke = Stroke::new(1.0_f32, p.window_border);
        visuals.faint_bg_color = p.card_bg;
        visuals.extreme_bg_color = p.input_bg;
        visuals.hyperlink_color = p.accent_primary;

        // Window and dialog rounding for consistent aesthetic curves
        visuals.window_rounding = Rounding::same(10.0);
        visuals.menu_rounding = Rounding::same(8.0);

        // Rounded corners for modern aesthetics
        visuals.widgets.noninteractive.rounding = Rounding::same(6.0);
        visuals.widgets.inactive.rounding = Rounding::same(6.0);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);
        visuals.widgets.active.rounding = Rounding::same(6.0);

        // Group cards, separators, and muted labels harmonize with the active theme
        visuals.widgets.noninteractive.bg_fill = p.card_bg;
        visuals.widgets.noninteractive.weak_bg_fill = p.card_bg;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_muted);

        // Refined button and interactive widget styling
        visuals.widgets.inactive.bg_fill = p.button_fill;
        visuals.widgets.inactive.weak_bg_fill = p.button_fill;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.button_stroke);

        visuals.widgets.hovered.bg_fill = p.button_hover_fill;
        visuals.widgets.hovered.weak_bg_fill = p.button_hover_fill;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.button_hover_stroke);

        visuals.widgets.active.bg_fill = p.button_active_fill;
        visuals.widgets.active.weak_bg_fill = p.button_active_fill;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.button_active_stroke);

        // Accents, tabs, sliders & checkboxes
        visuals.selection.bg_fill = p.selection_fill;
        visuals.selection.stroke = Stroke::new(1.0_f32, p.selection_stroke);

        ctx.set_visuals(visuals);
        ctx.style_mut(|style| {
            // Keep static labels/headings/weak descriptions inert (Sense::hover) so dragging
            // anywhere across text, headings, cards, or empty space moves the window cleanly,
            // while TextEdit boxes and explicit Sense::click() copy labels remain interactive.
            style.interaction.selectable_labels = false;
        });
    }

    pub fn apply_theme_variant(ctx: &egui::Context, theme: crate::config::UiTheme) {
        Self::apply_palette(ctx, crate::ui::themes::ThemePalette::for_theme(theme));
    }

    pub fn apply_theme_for_config(ctx: &egui::Context, config: &crate::config::AppConfig) {
        Self::apply_palette(ctx, crate::ui::themes::ThemePalette::for_config(config));
    }

    pub fn apply_ui_scale_and_density(
        ctx: &egui::Context,
        ui_scale: f32,
        compact_density: bool,
    ) {
        let scale = crate::config::sanitize_ui_scale(ui_scale);
        ctx.set_zoom_factor(scale);
        ctx.style_mut(|style| {
            let base = egui::style::Spacing::default();
            if compact_density {
                let mut compact = base.clone();
                compact.item_spacing = egui::vec2(
                    (base.item_spacing.x * 0.70).clamp(4.0, base.item_spacing.x),
                    (base.item_spacing.y * 0.50)
                        .max(1.0)
                        .min((base.item_spacing.y - 0.5).max(1.0)),
                );
                compact.button_padding = egui::vec2(
                    (base.button_padding.x * 0.75).max(2.5),
                    (base.button_padding.y * 0.50).max(0.5),
                );
                compact.window_margin = egui::Margin::same(4.0);
                compact.indent = (base.indent * 0.80).max(12.0);
                style.spacing = compact;
            } else {
                style.spacing = base;
            }
            style.interaction.selectable_labels = false;
        });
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

    #[test]
    fn test_window_outer_shape_border_never_clips_viewport_edges() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(780.0, 580.0));
        let windowed_shape = StyleManager::build_window_outer_shape(screen, false);
        let bounds = windowed_shape.visual_bounding_rect();
        assert!(
            bounds.min.x >= 0.0 && bounds.min.y >= 0.0,
            "Top/left border stroke clipped outside viewport: {:?}",
            bounds
        );
        assert!(
            bounds.max.x <= 780.0 && bounds.max.y <= 580.0,
            "Bottom/right border stroke clipped outside viewport: {:?}",
            bounds
        );
        assert!((bounds.min.x - 0.0).abs() < 1e-4);
        assert!((bounds.max.x - 780.0).abs() < 1e-4);
        assert!((bounds.min.y - 0.0).abs() < 1e-4);
        assert!((bounds.max.y - 580.0).abs() < 1e-4);

        let maximized_shape = StyleManager::build_window_outer_shape(screen, true);
        assert_eq!(maximized_shape.visual_bounding_rect(), screen);
    }

    #[test]
    fn test_apply_theme_variant_preserves_window_drag_and_sets_distinct_visuals() {
        let ctx = egui::Context::default();
        for &theme in crate::config::UiTheme::all() {
            StyleManager::apply_theme_variant(&ctx, theme);
            let p = crate::ui::themes::ThemePalette::for_theme(theme);
            let selectable = ctx.style().interaction.selectable_labels;
            assert!(
                !selectable,
                "Theme {:?} must keep selectable_labels=false for window-wide dragging",
                theme
            );
            assert_eq!(ctx.style().visuals.panel_fill, p.window_bg);
            assert_eq!(ctx.style().visuals.selection.bg_fill, p.selection_fill);
            assert_eq!(ctx.style().visuals.hyperlink_color, p.accent_primary);
        }
    }

    #[test]
    fn test_apply_ui_scale_and_density_preserves_visuals_and_avoids_compounding() {
        let ctx = egui::Context::default();
        StyleManager::apply_theme_variant(&ctx, crate::config::UiTheme::JapaneseSakura);
        let expected_panel_fill = ctx.style().visuals.panel_fill;

        StyleManager::apply_ui_scale_and_density(&ctx, 1.0, false);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let normal_spacing = ctx.style().spacing.clone();
        assert!((ctx.zoom_factor() - 1.0).abs() < 1e-5);
        assert!(!ctx.style().interaction.selectable_labels);

        StyleManager::apply_ui_scale_and_density(&ctx, 1.25, true);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let compact_1 = ctx.style().spacing.clone();
        assert!((ctx.zoom_factor() - 1.25).abs() < 1e-5);
        assert!(compact_1.item_spacing.y < normal_spacing.item_spacing.y);
        assert!(compact_1.button_padding.y <= normal_spacing.button_padding.y);
        assert_eq!(ctx.style().visuals.panel_fill, expected_panel_fill);
        assert!(!ctx.style().interaction.selectable_labels);

        // Toggling normal -> compact again must yield identical spacing without compounding
        StyleManager::apply_ui_scale_and_density(&ctx, 0.90, false);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        assert!((ctx.zoom_factor() - 0.90).abs() < 1e-5);
        assert_eq!(ctx.style().spacing.item_spacing, normal_spacing.item_spacing);

        StyleManager::apply_ui_scale_and_density(&ctx, 1.15, true);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let compact_2 = ctx.style().spacing.clone();
        assert!((ctx.zoom_factor() - 1.15).abs() < 1e-5);
        assert_eq!(compact_2.item_spacing, compact_1.item_spacing);
        assert_eq!(compact_2.button_padding, compact_1.button_padding);
    }
}

