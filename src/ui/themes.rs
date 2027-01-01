use std::f32::consts::{FRAC_PI_2, TAU};
use eframe::egui::epaint::{Mesh, Vertex, WHITE_UV};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Rounding, Shape, Vec2};

use crate::config::{AppConfig, CustomTheme, ThemeEffectStyle, UiTheme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackdropMode {
    WindowAmbient,
    PreviewCard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub window_bg: Color32,
    pub window_border: Color32,
    pub card_bg: Color32,
    pub card_border: Color32,
    pub input_bg: Color32,
    pub button_fill: Color32,
    pub button_stroke: Color32,
    pub button_hover_fill: Color32,
    pub button_hover_stroke: Color32,
    pub button_active_fill: Color32,
    pub button_active_stroke: Color32,
    pub selection_fill: Color32,
    pub selection_stroke: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub title_color: Color32,
    pub accent_primary: Color32,
    pub accent_secondary: Color32,
    pub pill_bg: Color32,
    pub pill_border: Color32,
    pub pill_text: Color32,
    pub hero_card_bg: Color32,
    pub hero_card_border: Color32,
    pub swatch: [Color32; 4],
}

#[inline]
fn alpha_c(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

#[inline]
fn scaled_alpha(base: u8, mult: f32) -> u8 {
    ((base as f32) * mult).round().clamp(0.0, 255.0) as u8
}

#[inline]
fn lerp_color32(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    // egui Color32 stores sRGB-gamma-encoded premultiplied RGBA where RGB bytes legitimately
    // exceed alpha; linear channel interpolation matches egui_glow's hardware vertex shader
    // without crushing clipped vertices toward black.
    let r = (a.r() as f32 * inv + b.r() as f32 * t).round().clamp(0.0, 255.0) as u8;
    let g = (a.g() as f32 * inv + b.g() as f32 * t).round().clamp(0.0, 255.0) as u8;
    let bl = (a.b() as f32 * inv + b.b() as f32 * t).round().clamp(0.0, 255.0) as u8;
    let al = (a.a() as f32 * inv + b.a() as f32 * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(r, g, bl, al)
}

impl ThemePalette {
    pub fn for_theme(theme: UiTheme) -> Self {
        match theme {
            UiTheme::OxideMidnight => Self {
                // Preserves OxideStrap's exact original signature palette
                window_bg: Color32::from_rgba_premultiplied(16, 18, 26, 230),
                window_border: Color32::from_rgb(42, 48, 68),
                card_bg: Color32::from_rgba_premultiplied(24, 28, 40, 220),
                card_border: Color32::from_rgb(42, 48, 68),
                input_bg: Color32::from_rgba_premultiplied(12, 14, 20, 240),
                button_fill: Color32::from_rgba_premultiplied(28, 34, 48, 220),
                button_stroke: Color32::from_rgb(42, 48, 68),
                button_hover_fill: Color32::from_rgba_premultiplied(42, 52, 76, 240),
                button_hover_stroke: Color32::from_rgb(60, 130, 225),
                button_active_fill: Color32::from_rgba_premultiplied(32, 70, 135, 255),
                button_active_stroke: Color32::from_rgb(90, 160, 255),
                selection_fill: Color32::from_rgb(30, 85, 165),
                selection_stroke: Color32::from_rgb(80, 150, 240),
                text_primary: Color32::from_rgb(230, 235, 245),
                text_muted: Color32::from_rgb(155, 165, 188),
                title_color: Color32::from_rgb(240, 245, 255),
                accent_primary: Color32::from_rgb(0, 210, 255),
                accent_secondary: Color32::from_rgb(120, 185, 255),
                pill_bg: Color32::from_rgba_premultiplied(30, 36, 52, 220),
                pill_border: Color32::from_rgb(52, 64, 96),
                pill_text: Color32::from_rgb(120, 185, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(16, 30, 39, 218),
                hero_card_border: Color32::from_rgb(0, 200, 175),
                swatch: [
                    Color32::from_rgb(18, 21, 31),
                    Color32::from_rgb(34, 44, 68),
                    Color32::from_rgb(0, 210, 255),
                    Color32::from_rgb(90, 160, 255),
                ],
            },
            UiTheme::JapaneseSakura => Self {
                window_bg: Color32::from_rgba_unmultiplied(24, 17, 30, 235),
                window_border: Color32::from_rgb(64, 44, 58),
                card_bg: Color32::from_rgba_unmultiplied(34, 24, 42, 204),
                card_border: Color32::from_rgb(58, 42, 64),
                input_bg: Color32::from_rgba_unmultiplied(18, 12, 23, 236),
                button_fill: Color32::from_rgba_unmultiplied(46, 31, 56, 222),
                button_stroke: Color32::from_rgb(66, 46, 72),
                button_hover_fill: Color32::from_rgba_unmultiplied(70, 44, 82, 240),
                button_hover_stroke: Color32::from_rgb(244, 146, 188),
                button_active_fill: Color32::from_rgb(142, 54, 98),
                button_active_stroke: Color32::from_rgb(255, 174, 210),
                selection_fill: Color32::from_rgb(156, 58, 106),
                selection_stroke: Color32::from_rgb(255, 166, 206),
                text_primary: Color32::from_rgb(252, 241, 246),
                text_muted: Color32::from_rgb(198, 168, 186),
                title_color: Color32::from_rgb(255, 238, 246),
                accent_primary: Color32::from_rgb(255, 158, 198),
                accent_secondary: Color32::from_rgb(255, 210, 226),
                pill_bg: Color32::from_rgba_unmultiplied(54, 34, 62, 224),
                pill_border: Color32::from_rgb(86, 54, 78),
                pill_text: Color32::from_rgb(255, 184, 214),
                hero_card_bg: Color32::from_rgba_unmultiplied(42, 25, 48, 202),
                hero_card_border: Color32::from_rgb(142, 84, 116),
                swatch: [
                    Color32::from_rgb(26, 18, 33),
                    Color32::from_rgb(76, 44, 72),
                    Color32::from_rgb(255, 158, 198),
                    Color32::from_rgb(255, 216, 230),
                ],
            },
            UiTheme::KyotoMatcha => Self {
                window_bg: Color32::from_rgba_unmultiplied(16, 24, 20, 236),
                window_border: Color32::from_rgb(44, 62, 52),
                card_bg: Color32::from_rgba_unmultiplied(23, 34, 28, 210),
                card_border: Color32::from_rgb(40, 56, 47),
                input_bg: Color32::from_rgba_unmultiplied(12, 18, 15, 238),
                button_fill: Color32::from_rgba_unmultiplied(29, 44, 36, 224),
                button_stroke: Color32::from_rgb(46, 66, 54),
                button_hover_fill: Color32::from_rgba_unmultiplied(42, 66, 52, 240),
                button_hover_stroke: Color32::from_rgb(144, 224, 158),
                button_active_fill: Color32::from_rgb(46, 110, 74),
                button_active_stroke: Color32::from_rgb(174, 238, 178),
                selection_fill: Color32::from_rgb(44, 108, 72),
                selection_stroke: Color32::from_rgb(144, 224, 158),
                text_primary: Color32::from_rgb(236, 246, 238),
                text_muted: Color32::from_rgb(164, 190, 172),
                title_color: Color32::from_rgb(242, 252, 244),
                accent_primary: Color32::from_rgb(144, 224, 158),
                accent_secondary: Color32::from_rgb(228, 206, 134),
                pill_bg: Color32::from_rgba_unmultiplied(30, 48, 38, 224),
                pill_border: Color32::from_rgb(56, 82, 66),
                pill_text: Color32::from_rgb(166, 236, 176),
                hero_card_bg: Color32::from_rgba_unmultiplied(24, 38, 30, 206),
                hero_card_border: Color32::from_rgb(82, 132, 94),
                swatch: [
                    Color32::from_rgb(16, 24, 20),
                    Color32::from_rgb(44, 72, 56),
                    Color32::from_rgb(144, 224, 158),
                    Color32::from_rgb(228, 206, 134),
                ],
            },
            UiTheme::CrimsonTorii => Self {
                window_bg: Color32::from_rgba_unmultiplied(22, 15, 17, 238),
                window_border: Color32::from_rgb(62, 38, 42),
                card_bg: Color32::from_rgba_unmultiplied(32, 22, 25, 212),
                card_border: Color32::from_rgb(56, 36, 40),
                input_bg: Color32::from_rgba_unmultiplied(15, 10, 12, 242),
                button_fill: Color32::from_rgba_unmultiplied(44, 28, 32, 224),
                button_stroke: Color32::from_rgb(66, 40, 45),
                button_hover_fill: Color32::from_rgba_unmultiplied(68, 36, 42, 242),
                button_hover_stroke: Color32::from_rgb(255, 104, 96),
                button_active_fill: Color32::from_rgb(154, 38, 46),
                button_active_stroke: Color32::from_rgb(255, 132, 120),
                selection_fill: Color32::from_rgb(158, 40, 48),
                selection_stroke: Color32::from_rgb(255, 118, 108),
                text_primary: Color32::from_rgb(248, 238, 238),
                text_muted: Color32::from_rgb(194, 166, 168),
                title_color: Color32::from_rgb(255, 244, 242),
                accent_primary: Color32::from_rgb(255, 108, 98),
                accent_secondary: Color32::from_rgb(245, 198, 138),
                pill_bg: Color32::from_rgba_unmultiplied(52, 26, 30, 226),
                pill_border: Color32::from_rgb(84, 46, 50),
                pill_text: Color32::from_rgb(255, 146, 136),
                hero_card_bg: Color32::from_rgba_unmultiplied(38, 22, 25, 206),
                hero_card_border: Color32::from_rgb(142, 62, 60),
                swatch: [
                    Color32::from_rgb(22, 15, 17),
                    Color32::from_rgb(86, 34, 40),
                    Color32::from_rgb(255, 104, 96),
                    Color32::from_rgb(245, 198, 138),
                ],
            },
            UiTheme::NeoTokyoNeon => Self {
                window_bg: Color32::from_rgba_unmultiplied(15, 13, 30, 236),
                window_border: Color32::from_rgb(52, 42, 74),
                card_bg: Color32::from_rgba_unmultiplied(24, 20, 46, 212),
                card_border: Color32::from_rgb(48, 38, 72),
                input_bg: Color32::from_rgba_unmultiplied(10, 9, 22, 242),
                button_fill: Color32::from_rgba_unmultiplied(33, 27, 62, 224),
                button_stroke: Color32::from_rgb(56, 44, 86),
                button_hover_fill: Color32::from_rgba_unmultiplied(52, 38, 92, 242),
                button_hover_stroke: Color32::from_rgb(255, 88, 212),
                button_active_fill: Color32::from_rgb(116, 40, 168),
                button_active_stroke: Color32::from_rgb(64, 240, 255),
                selection_fill: Color32::from_rgb(114, 38, 164),
                selection_stroke: Color32::from_rgb(64, 240, 255),
                text_primary: Color32::from_rgb(238, 240, 255),
                text_muted: Color32::from_rgb(168, 166, 210),
                title_color: Color32::from_rgb(244, 248, 255),
                accent_primary: Color32::from_rgb(64, 240, 255),
                accent_secondary: Color32::from_rgb(255, 92, 212),
                pill_bg: Color32::from_rgba_unmultiplied(40, 28, 72, 226),
                pill_border: Color32::from_rgb(74, 50, 108),
                pill_text: Color32::from_rgb(255, 132, 224),
                hero_card_bg: Color32::from_rgba_unmultiplied(25, 20, 50, 206),
                hero_card_border: Color32::from_rgb(132, 64, 136),
                swatch: [
                    Color32::from_rgb(15, 13, 30),
                    Color32::from_rgb(66, 36, 114),
                    Color32::from_rgb(64, 240, 255),
                    Color32::from_rgb(255, 92, 212),
                ],
            },
            UiTheme::NordicAurora => Self {
                window_bg: Color32::from_rgba_unmultiplied(12, 20, 29, 236),
                window_border: Color32::from_rgb(36, 60, 68),
                card_bg: Color32::from_rgba_unmultiplied(18, 30, 42, 206),
                card_border: Color32::from_rgb(34, 54, 64),
                input_bg: Color32::from_rgba_unmultiplied(9, 15, 22, 240),
                button_fill: Color32::from_rgba_unmultiplied(25, 42, 56, 224),
                button_stroke: Color32::from_rgb(40, 64, 74),
                button_hover_fill: Color32::from_rgba_unmultiplied(34, 64, 80, 242),
                button_hover_stroke: Color32::from_rgb(82, 248, 196),
                button_active_fill: Color32::from_rgb(24, 112, 116),
                button_active_stroke: Color32::from_rgb(116, 252, 214),
                selection_fill: Color32::from_rgb(22, 108, 114),
                selection_stroke: Color32::from_rgb(86, 246, 198),
                text_primary: Color32::from_rgb(234, 246, 250),
                text_muted: Color32::from_rgb(156, 188, 200),
                title_color: Color32::from_rgb(242, 252, 255),
                accent_primary: Color32::from_rgb(82, 248, 196),
                accent_secondary: Color32::from_rgb(122, 216, 255),
                pill_bg: Color32::from_rgba_unmultiplied(22, 46, 56, 224),
                pill_border: Color32::from_rgb(48, 82, 88),
                pill_text: Color32::from_rgb(116, 246, 210),
                hero_card_bg: Color32::from_rgba_unmultiplied(18, 35, 45, 202),
                hero_card_border: Color32::from_rgb(52, 138, 118),
                swatch: [
                    Color32::from_rgb(12, 20, 29),
                    Color32::from_rgb(28, 66, 82),
                    Color32::from_rgb(82, 248, 196),
                    Color32::from_rgb(138, 112, 252),
                ],
            },
            UiTheme::SunsetVapor => Self {
                window_bg: Color32::from_rgba_unmultiplied(26, 17, 34, 236),
                window_border: Color32::from_rgb(66, 44, 62),
                card_bg: Color32::from_rgba_unmultiplied(38, 25, 48, 210),
                card_border: Color32::from_rgb(62, 42, 68),
                input_bg: Color32::from_rgba_unmultiplied(18, 12, 25, 240),
                button_fill: Color32::from_rgba_unmultiplied(48, 31, 60, 224),
                button_stroke: Color32::from_rgb(72, 48, 76),
                button_hover_fill: Color32::from_rgba_unmultiplied(74, 44, 82, 242),
                button_hover_stroke: Color32::from_rgb(255, 152, 114),
                button_active_fill: Color32::from_rgb(166, 66, 86),
                button_active_stroke: Color32::from_rgb(255, 198, 124),
                selection_fill: Color32::from_rgb(162, 64, 86),
                selection_stroke: Color32::from_rgb(255, 168, 122),
                text_primary: Color32::from_rgb(252, 240, 238),
                text_muted: Color32::from_rgb(198, 168, 180),
                title_color: Color32::from_rgb(255, 244, 236),
                accent_primary: Color32::from_rgb(255, 154, 114),
                accent_secondary: Color32::from_rgb(255, 208, 122),
                pill_bg: Color32::from_rgba_unmultiplied(58, 34, 62, 224),
                pill_border: Color32::from_rgb(92, 54, 76),
                pill_text: Color32::from_rgb(255, 186, 136),
                hero_card_bg: Color32::from_rgba_unmultiplied(44, 26, 48, 206),
                hero_card_border: Color32::from_rgb(148, 86, 78),
                swatch: [
                    Color32::from_rgb(26, 17, 34),
                    Color32::from_rgb(92, 44, 76),
                    Color32::from_rgb(255, 154, 114),
                    Color32::from_rgb(255, 208, 122),
                ],
            },
            UiTheme::ObsidianGold => Self {
                window_bg: Color32::from_rgba_unmultiplied(15, 15, 17, 240),
                window_border: Color32::from_rgb(56, 49, 36),
                card_bg: Color32::from_rgba_unmultiplied(23, 22, 25, 218),
                card_border: Color32::from_rgb(48, 43, 34),
                input_bg: Color32::from_rgba_unmultiplied(10, 10, 12, 244),
                button_fill: Color32::from_rgba_unmultiplied(31, 29, 32, 228),
                button_stroke: Color32::from_rgb(56, 50, 38),
                button_hover_fill: Color32::from_rgba_unmultiplied(48, 43, 36, 244),
                button_hover_stroke: Color32::from_rgb(242, 202, 108),
                button_active_fill: Color32::from_rgb(126, 96, 34),
                button_active_stroke: Color32::from_rgb(252, 222, 138),
                selection_fill: Color32::from_rgb(124, 94, 34),
                selection_stroke: Color32::from_rgb(242, 202, 108),
                text_primary: Color32::from_rgb(246, 242, 232),
                text_muted: Color32::from_rgb(184, 176, 156),
                title_color: Color32::from_rgb(252, 246, 228),
                accent_primary: Color32::from_rgb(242, 202, 108),
                accent_secondary: Color32::from_rgb(246, 232, 186),
                pill_bg: Color32::from_rgba_unmultiplied(38, 34, 24, 230),
                pill_border: Color32::from_rgb(76, 64, 40),
                pill_text: Color32::from_rgb(246, 212, 126),
                hero_card_bg: Color32::from_rgba_unmultiplied(28, 25, 20, 212),
                hero_card_border: Color32::from_rgb(136, 112, 60),
                swatch: [
                    Color32::from_rgb(15, 15, 17),
                    Color32::from_rgb(54, 46, 32),
                    Color32::from_rgb(242, 202, 108),
                    Color32::from_rgb(246, 232, 186),
                ],
            },
            UiTheme::ObsidianSilver => Self {
                window_bg: Color32::from_rgba_unmultiplied(13, 14, 17, 242),
                window_border: Color32::from_rgb(52, 56, 66),
                card_bg: Color32::from_rgba_unmultiplied(21, 22, 26, 220),
                card_border: Color32::from_rgb(46, 50, 60),
                input_bg: Color32::from_rgba_unmultiplied(9, 10, 13, 246),
                button_fill: Color32::from_rgba_unmultiplied(28, 30, 36, 230),
                button_stroke: Color32::from_rgb(54, 59, 70),
                button_hover_fill: Color32::from_rgba_unmultiplied(44, 48, 58, 244),
                button_hover_stroke: Color32::from_rgb(214, 222, 234),
                button_active_fill: Color32::from_rgb(78, 86, 100),
                button_active_stroke: Color32::from_rgb(238, 243, 252),
                selection_fill: Color32::from_rgb(76, 84, 98),
                selection_stroke: Color32::from_rgb(214, 222, 234),
                text_primary: Color32::from_rgb(244, 247, 252),
                text_muted: Color32::from_rgb(172, 180, 194),
                title_color: Color32::from_rgb(248, 250, 255),
                accent_primary: Color32::from_rgb(214, 222, 234),
                accent_secondary: Color32::from_rgb(240, 245, 252),
                pill_bg: Color32::from_rgba_unmultiplied(30, 33, 40, 232),
                pill_border: Color32::from_rgb(74, 80, 94),
                pill_text: Color32::from_rgb(224, 232, 244),
                hero_card_bg: Color32::from_rgba_unmultiplied(22, 24, 30, 214),
                hero_card_border: Color32::from_rgb(118, 128, 146),
                swatch: [
                    Color32::from_rgb(13, 14, 17),
                    Color32::from_rgb(52, 58, 68),
                    Color32::from_rgb(214, 222, 234),
                    Color32::from_rgb(240, 245, 252),
                ],
            },
            UiTheme::AbyssalOcean => Self {
                window_bg: Color32::from_rgba_unmultiplied(11, 22, 31, 236),
                window_border: Color32::from_rgb(32, 58, 72),
                card_bg: Color32::from_rgba_unmultiplied(17, 33, 46, 212),
                card_border: Color32::from_rgb(32, 56, 70),
                input_bg: Color32::from_rgba_unmultiplied(8, 16, 24, 242),
                button_fill: Color32::from_rgba_unmultiplied(22, 43, 58, 224),
                button_stroke: Color32::from_rgb(38, 66, 82),
                button_hover_fill: Color32::from_rgba_unmultiplied(30, 64, 86, 242),
                button_hover_stroke: Color32::from_rgb(64, 232, 248),
                button_active_fill: Color32::from_rgb(18, 100, 128),
                button_active_stroke: Color32::from_rgb(122, 244, 255),
                selection_fill: Color32::from_rgb(18, 98, 126),
                selection_stroke: Color32::from_rgb(76, 234, 250),
                text_primary: Color32::from_rgb(232, 246, 252),
                text_muted: Color32::from_rgb(150, 184, 200),
                title_color: Color32::from_rgb(238, 250, 255),
                accent_primary: Color32::from_rgb(64, 232, 248),
                accent_secondary: Color32::from_rgb(138, 244, 226),
                pill_bg: Color32::from_rgba_unmultiplied(18, 44, 60, 226),
                pill_border: Color32::from_rgb(42, 78, 94),
                pill_text: Color32::from_rgb(114, 236, 250),
                hero_card_bg: Color32::from_rgba_unmultiplied(16, 36, 48, 208),
                hero_card_border: Color32::from_rgb(42, 126, 142),
                swatch: [
                    Color32::from_rgb(11, 22, 31),
                    Color32::from_rgb(26, 66, 86),
                    Color32::from_rgb(64, 232, 248),
                    Color32::from_rgb(138, 244, 226),
                ],
            },
            UiTheme::AmethystVelvet => Self {
                window_bg: Color32::from_rgba_unmultiplied(21, 16, 32, 236),
                window_border: Color32::from_rgb(56, 46, 74),
                card_bg: Color32::from_rgba_unmultiplied(31, 24, 46, 212),
                card_border: Color32::from_rgb(52, 42, 70),
                input_bg: Color32::from_rgba_unmultiplied(14, 11, 23, 240),
                button_fill: Color32::from_rgba_unmultiplied(40, 31, 60, 224),
                button_stroke: Color32::from_rgb(62, 50, 84),
                button_hover_fill: Color32::from_rgba_unmultiplied(58, 44, 88, 242),
                button_hover_stroke: Color32::from_rgb(198, 156, 255),
                button_active_fill: Color32::from_rgb(104, 64, 170),
                button_active_stroke: Color32::from_rgb(218, 184, 255),
                selection_fill: Color32::from_rgb(102, 62, 168),
                selection_stroke: Color32::from_rgb(198, 156, 255),
                text_primary: Color32::from_rgb(242, 238, 252),
                text_muted: Color32::from_rgb(178, 168, 206),
                title_color: Color32::from_rgb(248, 244, 255),
                accent_primary: Color32::from_rgb(198, 156, 255),
                accent_secondary: Color32::from_rgb(156, 198, 255),
                pill_bg: Color32::from_rgba_unmultiplied(44, 32, 68, 226),
                pill_border: Color32::from_rgb(76, 58, 104),
                pill_text: Color32::from_rgb(212, 178, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(34, 26, 52, 206),
                hero_card_border: Color32::from_rgb(114, 88, 154),
                swatch: [
                    Color32::from_rgb(21, 16, 32),
                    Color32::from_rgb(64, 46, 102),
                    Color32::from_rgb(198, 156, 255),
                    Color32::from_rgb(156, 198, 255),
                ],
            },
            UiTheme::SolarSystem => Self {
                window_bg: Color32::from_rgba_unmultiplied(11, 14, 26, 238),
                window_border: Color32::from_rgb(52, 48, 46),
                card_bg: Color32::from_rgba_unmultiplied(18, 22, 38, 214),
                card_border: Color32::from_rgb(42, 42, 54),
                input_bg: Color32::from_rgba_unmultiplied(8, 10, 19, 242),
                button_fill: Color32::from_rgba_unmultiplied(24, 30, 50, 226),
                button_stroke: Color32::from_rgb(50, 50, 64),
                button_hover_fill: Color32::from_rgba_unmultiplied(38, 42, 68, 242),
                button_hover_stroke: Color32::from_rgb(255, 196, 78),
                button_active_fill: Color32::from_rgb(142, 92, 24),
                button_active_stroke: Color32::from_rgb(255, 218, 126),
                selection_fill: Color32::from_rgb(138, 88, 22),
                selection_stroke: Color32::from_rgb(255, 196, 78),
                text_primary: Color32::from_rgb(246, 244, 238),
                text_muted: Color32::from_rgb(172, 178, 196),
                title_color: Color32::from_rgb(255, 248, 234),
                accent_primary: Color32::from_rgb(255, 196, 78),
                accent_secondary: Color32::from_rgb(110, 184, 255),
                pill_bg: Color32::from_rgba_unmultiplied(34, 30, 36, 228),
                pill_border: Color32::from_rgb(74, 62, 48),
                pill_text: Color32::from_rgb(255, 212, 118),
                hero_card_bg: Color32::from_rgba_unmultiplied(20, 24, 42, 208),
                hero_card_border: Color32::from_rgb(142, 110, 56),
                swatch: [
                    Color32::from_rgb(11, 14, 26),
                    Color32::from_rgb(38, 46, 78),
                    Color32::from_rgb(255, 196, 78),
                    Color32::from_rgb(110, 184, 255),
                ],
            },
            UiTheme::StarGazer => Self {
                window_bg: Color32::from_rgba_unmultiplied(9, 13, 27, 238),
                window_border: Color32::from_rgb(38, 48, 70),
                card_bg: Color32::from_rgba_unmultiplied(15, 21, 42, 212),
                card_border: Color32::from_rgb(36, 46, 68),
                input_bg: Color32::from_rgba_unmultiplied(7, 10, 21, 242),
                button_fill: Color32::from_rgba_unmultiplied(20, 29, 56, 226),
                button_stroke: Color32::from_rgb(42, 54, 80),
                button_hover_fill: Color32::from_rgba_unmultiplied(30, 44, 82, 242),
                button_hover_stroke: Color32::from_rgb(132, 212, 255),
                button_active_fill: Color32::from_rgb(36, 78, 148),
                button_active_stroke: Color32::from_rgb(176, 232, 255),
                selection_fill: Color32::from_rgb(34, 74, 142),
                selection_stroke: Color32::from_rgb(132, 212, 255),
                text_primary: Color32::from_rgb(238, 244, 255),
                text_muted: Color32::from_rgb(162, 178, 210),
                title_color: Color32::from_rgb(246, 250, 255),
                accent_primary: Color32::from_rgb(132, 212, 255),
                accent_secondary: Color32::from_rgb(255, 218, 136),
                pill_bg: Color32::from_rgba_unmultiplied(22, 33, 62, 228),
                pill_border: Color32::from_rgb(52, 68, 98),
                pill_text: Color32::from_rgb(164, 226, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(15, 23, 46, 208),
                hero_card_border: Color32::from_rgb(74, 116, 154),
                swatch: [
                    Color32::from_rgb(9, 13, 27),
                    Color32::from_rgb(32, 48, 88),
                    Color32::from_rgb(132, 212, 255),
                    Color32::from_rgb(255, 218, 136),
                ],
            },
            UiTheme::GlacierFrost => Self {
                window_bg: Color32::from_rgba_unmultiplied(14, 22, 34, 236),
                window_border: Color32::from_rgb(44, 62, 80),
                card_bg: Color32::from_rgba_unmultiplied(21, 33, 50, 210),
                card_border: Color32::from_rgb(42, 58, 76),
                input_bg: Color32::from_rgba_unmultiplied(10, 16, 26, 240),
                button_fill: Color32::from_rgba_unmultiplied(28, 46, 68, 224),
                button_stroke: Color32::from_rgb(48, 70, 92),
                button_hover_fill: Color32::from_rgba_unmultiplied(40, 68, 98, 242),
                button_hover_stroke: Color32::from_rgb(132, 218, 255),
                button_active_fill: Color32::from_rgb(34, 96, 146),
                button_active_stroke: Color32::from_rgb(206, 238, 255),
                selection_fill: Color32::from_rgb(32, 92, 142),
                selection_stroke: Color32::from_rgb(132, 218, 255),
                text_primary: Color32::from_rgb(238, 247, 255),
                text_muted: Color32::from_rgb(168, 194, 214),
                title_color: Color32::from_rgb(245, 251, 255),
                accent_primary: Color32::from_rgb(132, 218, 255),
                accent_secondary: Color32::from_rgb(222, 240, 255),
                pill_bg: Color32::from_rgba_unmultiplied(26, 48, 72, 226),
                pill_border: Color32::from_rgb(56, 84, 108),
                pill_text: Color32::from_rgb(198, 236, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(19, 34, 52, 206),
                hero_card_border: Color32::from_rgb(78, 128, 158),
                swatch: [
                    Color32::from_rgb(14, 22, 34),
                    Color32::from_rgb(42, 74, 108),
                    Color32::from_rgb(132, 218, 255),
                    Color32::from_rgb(222, 240, 255),
                ],
            },
            UiTheme::VolcanicMagma => Self {
                window_bg: Color32::from_rgba_unmultiplied(23, 16, 15, 238),
                window_border: Color32::from_rgb(66, 42, 32),
                card_bg: Color32::from_rgba_unmultiplied(35, 24, 21, 212),
                card_border: Color32::from_rgb(60, 40, 32),
                input_bg: Color32::from_rgba_unmultiplied(16, 11, 10, 242),
                button_fill: Color32::from_rgba_unmultiplied(48, 31, 25, 226),
                button_stroke: Color32::from_rgb(70, 46, 36),
                button_hover_fill: Color32::from_rgba_unmultiplied(74, 44, 30, 242),
                button_hover_stroke: Color32::from_rgb(255, 138, 56),
                button_active_fill: Color32::from_rgb(168, 66, 24),
                button_active_stroke: Color32::from_rgb(255, 196, 104),
                selection_fill: Color32::from_rgb(162, 64, 24),
                selection_stroke: Color32::from_rgb(255, 148, 66),
                text_primary: Color32::from_rgb(252, 242, 234),
                text_muted: Color32::from_rgb(204, 172, 156),
                title_color: Color32::from_rgb(255, 246, 238),
                accent_primary: Color32::from_rgb(255, 138, 56),
                accent_secondary: Color32::from_rgb(255, 214, 108),
                pill_bg: Color32::from_rgba_unmultiplied(58, 32, 22, 226),
                pill_border: Color32::from_rgb(90, 54, 36),
                pill_text: Color32::from_rgb(255, 178, 104),
                hero_card_bg: Color32::from_rgba_unmultiplied(40, 24, 20, 206),
                hero_card_border: Color32::from_rgb(148, 80, 42),
                swatch: [
                    Color32::from_rgb(23, 16, 15),
                    Color32::from_rgb(96, 42, 24),
                    Color32::from_rgb(255, 138, 56),
                    Color32::from_rgb(255, 214, 108),
                ],
            },
            UiTheme::EmeraldMatrix => Self {
                window_bg: Color32::from_rgba_unmultiplied(10, 19, 14, 238),
                window_border: Color32::from_rgb(32, 62, 44),
                card_bg: Color32::from_rgba_unmultiplied(15, 29, 21, 212),
                card_border: Color32::from_rgb(30, 54, 40),
                input_bg: Color32::from_rgba_unmultiplied(7, 14, 10, 244),
                button_fill: Color32::from_rgba_unmultiplied(20, 39, 28, 226),
                button_stroke: Color32::from_rgb(36, 64, 46),
                button_hover_fill: Color32::from_rgba_unmultiplied(28, 60, 40, 242),
                button_hover_stroke: Color32::from_rgb(64, 242, 132),
                button_active_fill: Color32::from_rgb(22, 112, 58),
                button_active_stroke: Color32::from_rgb(142, 255, 184),
                selection_fill: Color32::from_rgb(22, 108, 56),
                selection_stroke: Color32::from_rgb(64, 242, 132),
                text_primary: Color32::from_rgb(234, 252, 240),
                text_muted: Color32::from_rgb(150, 198, 168),
                title_color: Color32::from_rgb(240, 255, 245),
                accent_primary: Color32::from_rgb(64, 242, 132),
                accent_secondary: Color32::from_rgb(166, 255, 194),
                pill_bg: Color32::from_rgba_unmultiplied(18, 46, 30, 228),
                pill_border: Color32::from_rgb(42, 82, 56),
                pill_text: Color32::from_rgb(112, 250, 164),
                hero_card_bg: Color32::from_rgba_unmultiplied(14, 33, 22, 208),
                hero_card_border: Color32::from_rgb(44, 136, 78),
                swatch: [
                    Color32::from_rgb(10, 19, 14),
                    Color32::from_rgb(26, 76, 46),
                    Color32::from_rgb(64, 242, 132),
                    Color32::from_rgb(166, 255, 194),
                ],
            },
            UiTheme::StormfrontLightning => Self {
                window_bg: Color32::from_rgba_unmultiplied(17, 21, 31, 236),
                window_border: Color32::from_rgb(48, 58, 78),
                card_bg: Color32::from_rgba_unmultiplied(25, 31, 46, 212),
                card_border: Color32::from_rgb(45, 54, 74),
                input_bg: Color32::from_rgba_unmultiplied(12, 15, 23, 242),
                button_fill: Color32::from_rgba_unmultiplied(33, 41, 60, 226),
                button_stroke: Color32::from_rgb(52, 64, 86),
                button_hover_fill: Color32::from_rgba_unmultiplied(48, 60, 88, 242),
                button_hover_stroke: Color32::from_rgb(156, 206, 255),
                button_active_fill: Color32::from_rgb(54, 78, 142),
                button_active_stroke: Color32::from_rgb(206, 230, 255),
                selection_fill: Color32::from_rgb(52, 76, 138),
                selection_stroke: Color32::from_rgb(156, 206, 255),
                text_primary: Color32::from_rgb(238, 244, 255),
                text_muted: Color32::from_rgb(168, 180, 206),
                title_color: Color32::from_rgb(245, 249, 255),
                accent_primary: Color32::from_rgb(156, 206, 255),
                accent_secondary: Color32::from_rgb(192, 176, 255),
                pill_bg: Color32::from_rgba_unmultiplied(34, 44, 70, 226),
                pill_border: Color32::from_rgb(64, 78, 108),
                pill_text: Color32::from_rgb(192, 222, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(24, 32, 50, 208),
                hero_card_border: Color32::from_rgb(90, 118, 158),
                swatch: [
                    Color32::from_rgb(17, 21, 31),
                    Color32::from_rgb(48, 60, 94),
                    Color32::from_rgb(156, 206, 255),
                    Color32::from_rgb(192, 176, 255),
                ],
            },
            UiTheme::AutumnMaple => Self {
                window_bg: Color32::from_rgba_unmultiplied(28, 19, 16, 238),
                window_border: Color32::from_rgb(68, 46, 36),
                card_bg: Color32::from_rgba_unmultiplied(40, 28, 23, 212),
                card_border: Color32::from_rgb(64, 46, 36),
                input_bg: Color32::from_rgba_unmultiplied(19, 13, 11, 242),
                button_fill: Color32::from_rgba_unmultiplied(54, 36, 29, 226),
                button_stroke: Color32::from_rgb(76, 52, 40),
                button_hover_fill: Color32::from_rgba_unmultiplied(80, 50, 36, 242),
                button_hover_stroke: Color32::from_rgb(255, 152, 76),
                button_active_fill: Color32::from_rgb(156, 74, 32),
                button_active_stroke: Color32::from_rgb(255, 198, 120),
                selection_fill: Color32::from_rgb(152, 72, 32),
                selection_stroke: Color32::from_rgb(255, 158, 84),
                text_primary: Color32::from_rgb(252, 243, 235),
                text_muted: Color32::from_rgb(204, 178, 162),
                title_color: Color32::from_rgb(255, 247, 240),
                accent_primary: Color32::from_rgb(255, 152, 76),
                accent_secondary: Color32::from_rgb(246, 206, 112),
                pill_bg: Color32::from_rgba_unmultiplied(60, 38, 28, 226),
                pill_border: Color32::from_rgb(94, 60, 42),
                pill_text: Color32::from_rgb(255, 188, 124),
                hero_card_bg: Color32::from_rgba_unmultiplied(44, 29, 23, 206),
                hero_card_border: Color32::from_rgb(148, 90, 52),
                swatch: [
                    Color32::from_rgb(28, 19, 16),
                    Color32::from_rgb(102, 52, 32),
                    Color32::from_rgb(255, 152, 76),
                    Color32::from_rgb(246, 206, 112),
                ],
            },
            UiTheme::SolarEclipse => Self {
                window_bg: Color32::from_rgba_unmultiplied(13, 13, 20, 238),
                window_border: Color32::from_rgb(54, 50, 44),
                card_bg: Color32::from_rgba_unmultiplied(21, 21, 31, 212),
                card_border: Color32::from_rgb(46, 44, 46),
                input_bg: Color32::from_rgba_unmultiplied(9, 9, 15, 244),
                button_fill: Color32::from_rgba_unmultiplied(30, 30, 44, 226),
                button_stroke: Color32::from_rgb(56, 52, 52),
                button_hover_fill: Color32::from_rgba_unmultiplied(46, 44, 62, 242),
                button_hover_stroke: Color32::from_rgb(255, 224, 136),
                button_active_fill: Color32::from_rgb(122, 96, 36),
                button_active_stroke: Color32::from_rgb(255, 238, 182),
                selection_fill: Color32::from_rgb(116, 92, 36),
                selection_stroke: Color32::from_rgb(255, 224, 136),
                text_primary: Color32::from_rgb(246, 246, 252),
                text_muted: Color32::from_rgb(182, 182, 198),
                title_color: Color32::from_rgb(252, 250, 255),
                accent_primary: Color32::from_rgb(255, 224, 136),
                accent_secondary: Color32::from_rgb(212, 232, 255),
                pill_bg: Color32::from_rgba_unmultiplied(38, 35, 48, 228),
                pill_border: Color32::from_rgb(78, 70, 58),
                pill_text: Color32::from_rgb(255, 232, 166),
                hero_card_bg: Color32::from_rgba_unmultiplied(22, 22, 34, 208),
                hero_card_border: Color32::from_rgb(142, 124, 78),
                swatch: [
                    Color32::from_rgb(13, 13, 20),
                    Color32::from_rgb(66, 58, 42),
                    Color32::from_rgb(255, 224, 136),
                    Color32::from_rgb(212, 232, 255),
                ],
            },
            UiTheme::RetroSynth => Self {
                window_bg: Color32::from_rgba_unmultiplied(20, 14, 34, 238),
                window_border: Color32::from_rgb(64, 40, 68),
                card_bg: Color32::from_rgba_unmultiplied(31, 21, 50, 212),
                card_border: Color32::from_rgb(56, 38, 70),
                input_bg: Color32::from_rgba_unmultiplied(14, 9, 24, 242),
                button_fill: Color32::from_rgba_unmultiplied(44, 28, 68, 226),
                button_stroke: Color32::from_rgb(68, 44, 82),
                button_hover_fill: Color32::from_rgba_unmultiplied(68, 38, 96, 242),
                button_hover_stroke: Color32::from_rgb(255, 108, 184),
                button_active_fill: Color32::from_rgb(156, 36, 104),
                button_active_stroke: Color32::from_rgb(255, 192, 86),
                selection_fill: Color32::from_rgb(148, 34, 100),
                selection_stroke: Color32::from_rgb(255, 118, 190),
                text_primary: Color32::from_rgb(250, 240, 255),
                text_muted: Color32::from_rgb(194, 170, 208),
                title_color: Color32::from_rgb(255, 245, 255),
                accent_primary: Color32::from_rgb(255, 108, 184),
                accent_secondary: Color32::from_rgb(255, 192, 86),
                pill_bg: Color32::from_rgba_unmultiplied(54, 28, 76, 226),
                pill_border: Color32::from_rgb(90, 50, 94),
                pill_text: Color32::from_rgb(255, 152, 208),
                hero_card_bg: Color32::from_rgba_unmultiplied(34, 22, 56, 208),
                hero_card_border: Color32::from_rgb(146, 66, 116),
                swatch: [
                    Color32::from_rgb(20, 14, 34),
                    Color32::from_rgb(92, 34, 86),
                    Color32::from_rgb(255, 108, 184),
                    Color32::from_rgb(255, 192, 86),
                ],
            },
            UiTheme::MidnightRain => Self {
                window_bg: Color32::from_rgba_unmultiplied(16, 22, 33, 236),
                window_border: Color32::from_rgb(46, 58, 72),
                card_bg: Color32::from_rgba_unmultiplied(24, 32, 46, 212),
                card_border: Color32::from_rgb(44, 54, 68),
                input_bg: Color32::from_rgba_unmultiplied(11, 16, 24, 240),
                button_fill: Color32::from_rgba_unmultiplied(32, 43, 60, 226),
                button_stroke: Color32::from_rgb(52, 64, 80),
                button_hover_fill: Color32::from_rgba_unmultiplied(46, 62, 84, 242),
                button_hover_stroke: Color32::from_rgb(255, 194, 114),
                button_active_fill: Color32::from_rgb(112, 84, 48),
                button_active_stroke: Color32::from_rgb(255, 218, 154),
                selection_fill: Color32::from_rgb(54, 84, 118),
                selection_stroke: Color32::from_rgb(255, 194, 114),
                text_primary: Color32::from_rgb(240, 244, 250),
                text_muted: Color32::from_rgb(168, 182, 200),
                title_color: Color32::from_rgb(246, 249, 254),
                accent_primary: Color32::from_rgb(255, 194, 114),
                accent_secondary: Color32::from_rgb(136, 194, 236),
                pill_bg: Color32::from_rgba_unmultiplied(34, 46, 64, 226),
                pill_border: Color32::from_rgb(64, 78, 96),
                pill_text: Color32::from_rgb(255, 214, 152),
                hero_card_bg: Color32::from_rgba_unmultiplied(23, 33, 48, 206),
                hero_card_border: Color32::from_rgb(138, 110, 74),
                swatch: [
                    Color32::from_rgb(16, 22, 33),
                    Color32::from_rgb(46, 66, 92),
                    Color32::from_rgb(255, 194, 114),
                    Color32::from_rgb(136, 194, 236),
                ],
            },
        }
    }

    /// Deterministically derives a complete, readable dark-glass `ThemePalette` from a simplified
    /// user-authored `CustomTheme` (4 colors + glass opacity), keeping customization effortless.
    pub fn from_custom(custom: &CustomTheme) -> Self {
        let c = custom.sanitized();
        let mix = |a: [u8; 3], b: [u8; 3], t: f32| -> Color32 {
            let t = t.clamp(0.0, 1.0);
            let inv = 1.0 - t;
            Color32::from_rgb(
                (a[0] as f32 * inv + b[0] as f32 * t).round().clamp(0.0, 255.0) as u8,
                (a[1] as f32 * inv + b[1] as f32 * t).round().clamp(0.0, 255.0) as u8,
                (a[2] as f32 * inv + b[2] as f32 * t).round().clamp(0.0, 255.0) as u8,
            )
        };
        let to_arr = |col: Color32| -> [u8; 3] { [col.r(), col.g(), col.b()] };
        let with_a = |col: Color32, a: u8| -> Color32 {
            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a)
        };

        let bg = c.bg_rgb;
        let accent = c.accent_rgb;
        let sec = c.secondary_rgb;
        let text = c.text_rgb;
        let white = [255, 255, 255];
        let black = [0, 0, 0];

        let glass_a = (c.glass_opacity * 255.0).round().clamp(145.0, 255.0) as u8;
        let card_a = ((c.glass_opacity * 0.88) * 255.0).round().clamp(132.0, 242.0) as u8;
        let btn_a = ((c.glass_opacity * 0.94) * 255.0).round().clamp(150.0, 248.0) as u8;

        let base_c = Color32::from_rgb(bg[0], bg[1], bg[2]);
        let accent_c = Color32::from_rgb(accent[0], accent[1], accent[2]);
        let sec_c = Color32::from_rgb(sec[0], sec[1], sec[2]);
        let text_c = Color32::from_rgb(text[0], text[1], text[2]);

        let card_rgb = mix(bg, white, 0.06);
        let input_rgb = mix(bg, black, 0.25);
        let btn_rgb = mix(bg, white, 0.11);
        let btn_hover_rgb = mix(bg, accent, 0.22);
        let sel_rgb = mix(bg, accent, 0.44);
        let border_base = mix(bg, white, 0.08);
        let border_rgb = mix(to_arr(border_base), accent, 0.12);
        let card_border_base = mix(to_arr(card_rgb), white, 0.06);
        let card_border_rgb = mix(to_arr(card_border_base), accent, 0.09);
        let btn_stroke_base = mix(to_arr(btn_rgb), white, 0.06);
        let btn_stroke_rgb = mix(to_arr(btn_stroke_base), accent, 0.10);
        let muted_rgb = mix(text, bg, 0.32);
        let title_rgb = mix(text, white, 0.20);
        let pill_rgb = mix(bg, sec, 0.16);
        let pill_border_base = mix(to_arr(pill_rgb), white, 0.08);
        let pill_border_rgb = mix(to_arr(pill_border_base), accent, 0.14);
        let pill_text_rgb = mix(accent, white, 0.28);
        let hero_tint = mix(accent, sec, 0.20);
        let hero_border_rgb = mix(bg, to_arr(hero_tint), 0.52);

        Self {
            window_bg: with_a(base_c, glass_a),
            window_border: border_rgb,
            card_bg: with_a(card_rgb, card_a),
            card_border: card_border_rgb,
            input_bg: with_a(input_rgb, glass_a.saturating_add(8)),
            button_fill: with_a(btn_rgb, btn_a),
            button_stroke: btn_stroke_rgb,
            button_hover_fill: with_a(btn_hover_rgb, 240),
            button_hover_stroke: accent_c,
            button_active_fill: sel_rgb,
            button_active_stroke: mix(accent, white, 0.22),
            selection_fill: sel_rgb,
            selection_stroke: accent_c,
            text_primary: text_c,
            text_muted: muted_rgb,
            title_color: title_rgb,
            accent_primary: accent_c,
            accent_secondary: sec_c,
            pill_bg: with_a(pill_rgb, btn_a),
            pill_border: pill_border_rgb,
            pill_text: pill_text_rgb,
            hero_card_bg: with_a(mix(bg, sec, 0.08), card_a),
            hero_card_border: hero_border_rgb,
            swatch: [base_c, mix(bg, accent, 0.28), accent_c, sec_c],
        }
    }

    pub fn for_config(config: &AppConfig) -> Self {
        if let Some(ct) = config.active_custom_theme() {
            Self::from_custom(ct)
        } else {
            Self::for_theme(config.ui_theme)
        }
    }

    pub fn is_animated(_theme: UiTheme) -> bool {
        true
    }

    /// Returns `true` for slow-drift ambient themes that stay smooth at ~20 FPS while
    /// saving ~33% CPU, and `false` for brisk-motion themes that stay at 24-30 FPS.
    pub fn prefers_calm_fps(theme: UiTheme) -> bool {
        prefers_calm_fps(theme)
    }
}

/// Returns `true` for slow-drift ambient themes that stay smooth at ~20 FPS while
/// saving ~33% CPU, and `false` for brisk-motion themes that stay at 24-30 FPS.
pub fn prefers_calm_fps(theme: UiTheme) -> bool {
    match theme {
        UiTheme::OxideMidnight
        | UiTheme::KyotoMatcha
        | UiTheme::CrimsonTorii
        | UiTheme::ObsidianGold
        | UiTheme::ObsidianSilver
        | UiTheme::AbyssalOcean
        | UiTheme::AmethystVelvet
        | UiTheme::SunsetVapor
        | UiTheme::SolarEclipse
        | UiTheme::StarGazer
        | UiTheme::GlacierFrost
        | UiTheme::RetroSynth
        | UiTheme::AutumnMaple
        | UiTheme::NordicAurora => true,
        UiTheme::EmeraldMatrix
        | UiTheme::JapaneseSakura
        | UiTheme::NeoTokyoNeon
        | UiTheme::SolarSystem
        | UiTheme::VolcanicMagma
        | UiTheme::StormfrontLightning
        | UiTheme::MidnightRain => false,
    }
}

/// Canonical deterministic SplitMix64 hash for non-repeating, 100% reproducible ambient effects.
#[inline]
pub fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[inline]
fn hash_u64(seed: u64, stream: u64, epoch: u64, slot: u64) -> u64 {
    let h1 = splitmix64(seed ^ stream.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let h2 = splitmix64(h1 ^ epoch.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    splitmix64(h2 ^ slot.wrapping_mul(0x94D0_49BB_1331_11EB))
}

#[inline]
fn hash_unit(seed: u64, stream: u64, epoch: u64, slot: u64) -> f32 {
    let v = (hash_u64(seed, stream, epoch, slot) >> 40) as u32;
    (v as f32) / ((1u32 << 24) as f32)
}

#[inline]
fn hash_range(seed: u64, stream: u64, epoch: u64, slot: u64, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * hash_unit(seed, stream, epoch, slot)
}

#[inline]
fn epoch_life(t: f32, rate: f32, phase: f32) -> (u64, f32) {
    let raw = (t as f64) * (rate as f64) + (phase as f64);
    let fl = raw.floor();
    let frac = (raw - fl) as f32;
    (fl as i64 as u64, frac.clamp(0.0, 1.0))
}

/// Blends incommensurate irrational-ratio harmonics so breezes, waves, nebulae, and auroras
/// evolve organically without ever snapping or visibly looping.
#[inline]
fn organic_wave(t: f32, base_freq: f32, phase: f32) -> f32 {
    const PHI: f32 = 1.618_034;
    const SQRT2: f32 = 1.414_213_5;
    const SQRT3: f32 = 1.732_050_8;
    0.52 * (t * base_freq + phase).sin()
        + 0.30 * (t * base_freq * PHI + phase * SQRT2).sin()
        + 0.18 * (t * base_freq * (1.0 / SQRT3) - phase * PHI).cos()
}

pub fn default_seed_for_theme(theme: UiTheme) -> u64 {
    match theme {
        UiTheme::OxideMidnight => 0x01DE_1101_A1B2_0001,
        UiTheme::JapaneseSakura => 0x5A40_5A40_2202_0002,
        UiTheme::KyotoMatcha => 0x4A7C_4A00_3303_0003,
        UiTheme::CrimsonTorii => 0x7021_1000_4404_0004,
        UiTheme::NeoTokyoNeon => 0x4E07_0C10_5505_0005,
        UiTheme::NordicAurora => 0xA020_2A00_6606_0006,
        UiTheme::SunsetVapor => 0x5045_E700_7707_0007,
        UiTheme::ObsidianGold => 0x0B51_D1A4_8808_0008,
        UiTheme::ObsidianSilver => 0x0B51_511F_2100_0021,
        UiTheme::AbyssalOcean => 0xAB15_5A10_9909_0009,
        UiTheme::AmethystVelvet => 0xA4E7_4157_AA0A_000A,
        UiTheme::SolarSystem => 0x501A_5157_BB0B_000B,
        UiTheme::StarGazer => 0x57A2_6A2E_CC0C_000C,
        UiTheme::GlacierFrost => 0x61AC_1E2F_DD0D_000D,
        UiTheme::VolcanicMagma => 0x701C_A41C_EE0E_000E,
        UiTheme::EmeraldMatrix => 0xE3E2_A1D0_FF0F_000F,
        UiTheme::StormfrontLightning => 0x5702_3F20_1010_0010,
        UiTheme::AutumnMaple => 0xA070_343A_1111_0011,
        UiTheme::SolarEclipse => 0xEC11_95E0_1212_0012,
        UiTheme::RetroSynth => 0x0072_0484_1313_0013,
        UiTheme::MidnightRain => 0x10F1_2A14_1414_0014,
    }
}

/// Computes WCAG 2.1 relative luminance for a straight RGB color.
#[allow(dead_code)]
pub fn relative_luminance(c: Color32) -> f32 {
    let to_linear = |channel: u8| -> f32 {
        let v = (channel as f32) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * to_linear(c.r()) + 0.7152 * to_linear(c.g()) + 0.0722 * to_linear(c.b())
}

/// Computes WCAG contrast ratio between two opaque/straight RGB colors (in `1.0..=21.0`).
#[allow(dead_code)]
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[inline]
#[allow(dead_code)]
fn norm_pos(rect: Rect, u: f32, v: f32) -> Pos2 {
    Pos2::new(rect.left() + rect.width() * u, rect.top() + rect.height() * v)
}

#[inline]
fn quad_bezier(p0: Pos2, p1: Pos2, p2: Pos2, t: f32) -> Pos2 {
    let mt = 1.0 - t;
    let x = mt * mt * p0.x + 2.0 * mt * t * p1.x + t * t * p2.x;
    let y = mt * mt * p0.y + 2.0 * mt * t * p1.y + t * t * p2.y;
    Pos2::new(x, y)
}

#[inline]
#[allow(dead_code)]
fn quad_bezier_tangent(p0: Pos2, p1: Pos2, p2: Pos2, t: f32) -> Vec2 {
    let mt = 1.0 - t;
    Vec2::new(
        2.0 * mt * (p1.x - p0.x) + 2.0 * t * (p2.x - p1.x),
        2.0 * mt * (p1.y - p0.y) + 2.0 * t * (p2.y - p1.y),
    )
}

/// Uniform isotropic coordinate frame anchored to the canonical `780 x 580` OxideStrap canvas.
/// Ensures circles, branches, trees, constellations, skylines, mountains, and rain angles NEVER
/// stretch or distort between `WindowAmbient` (780x580), `PreviewCard` (~360x174), Hero Banner,
/// Custom Studio Preview, or the 178pt Server HUD -- delivering true WYSIWYG parity.
#[derive(Clone, Copy)]
struct SceneFrame {
    rect: Rect,
    /// Uniform isotropic scale fitting the full canonical `780x580` frame inside `rect` (`min`).
    fit_scale: f32,
    /// Uniform isotropic scale covering `rect` edge-to-edge without stretching (`max`).
    cover_scale: f32,
    /// Visual-visibility multiplier: rich & cohesive across both `PreviewCard` and `WindowAmbient`
    /// while keeping UI cards legible over `WindowAmbient`.
    vis: f32,
}

impl SceneFrame {
    const REF_W: f32 = 780.0;
    const REF_H: f32 = 580.0;

    fn new(rect: Rect, mode: BackdropMode, intensity_mult: f32) -> Self {
        let sx = (rect.width() / Self::REF_W).max(0.05);
        let sy = (rect.height() / Self::REF_H).max(0.05);
        let fit_scale = sx.min(sy);
        let cover_scale = sx.max(sy);
        // Subtle 12% softness in WindowAmbient so text stays crisp while WYSIWYG artwork shines
        let base_vis = if matches!(mode, BackdropMode::PreviewCard) { 1.0 } else { 0.88 };
        Self {
            rect,
            fit_scale,
            cover_scale,
            vis: (base_vis * intensity_mult).clamp(0.0, 1.8),
        }
    }

    /// Maps normalized `(u, v) in [0..1]` directly across `rect` (use ONLY for full-bleed sky
    /// washes and horizon bands, never for circular/geometric subjects).
    #[inline]
    fn uv(&self, u: f32, v: f32) -> Pos2 {
        Pos2::new(
            self.rect.left() + self.rect.width() * u,
            self.rect.top() + self.rect.height() * v,
        )
    }

    /// Maps canonical `(vx in 0..780, vy in 0..580)` using uniform `fit_scale`, centered in `rect`.
    /// Circles stay perfectly circular and never clip out of the viewport.
    #[inline]
    fn center_pt(&self, vx: f32, vy: f32) -> Pos2 {
        let cx = self.rect.center().x;
        let cy = self.rect.center().y;
        Pos2::new(
            cx + (vx - Self::REF_W * 0.5) * self.fit_scale,
            cy + (vy - Self::REF_H * 0.5) * self.fit_scale,
        )
    }

    /// Maps canonical `(vx in 0..780, vy in 0..580)` using uniform `fit_scale` anchored to the
    /// **right edge** (`vx = 780` hits `rect.right()`, `vy` centered vertically). Ideal for
    /// right-anchored focal art (Sakura tree, Maple bough, Torii gate, Solar System, Crystals)
    /// so it stays cleanly framed on the right on BOTH `PreviewCard` and `WindowAmbient`!
    #[inline]
    fn right_pt(&self, vx: f32, vy: f32) -> Pos2 {
        Pos2::new(
            self.rect.right() - (Self::REF_W - vx) * self.fit_scale,
            self.rect.center().y + (vy - Self::REF_H * 0.5) * self.fit_scale,
        )
    }

    /// Maps canonical `(vx in 0..780, vy in 0..580)` using uniform `fit_scale` anchored to the
    /// **top-right corner** (`vx = 780` -> `rect.right()`, `vy = 0` -> `rect.top()`).
    #[inline]
    fn top_right_pt(&self, vx: f32, vy: f32) -> Pos2 {
        Pos2::new(
            self.rect.right() - (Self::REF_W - vx) * self.fit_scale,
            self.rect.top() + vy * self.fit_scale,
        )
    }

    /// Maps canonical `(vx in 0..780, vy in 0..580)` using uniform `fit_scale` anchored to the
    /// **bottom-right corner** (`vx = 780` -> `rect.right()`, `vy = 580` -> `rect.bottom()`).
    #[inline]
    fn bot_right_pt(&self, vx: f32, vy: f32) -> Pos2 {
        Pos2::new(
            self.rect.right() - (Self::REF_W - vx) * self.fit_scale,
            self.rect.bottom() - (Self::REF_H - vy) * self.fit_scale,
        )
    }

    /// Maps canonical `(vx in 0..780, vy in 0..580)` using uniform `fit_scale` anchored to the
    /// **bottom-center** (`vx = 390` -> `rect.center().x`, `vy = 580` -> `rect.bottom()`).
    /// Guarantees grounded architecture/horizons (Torii, Skyline, Mountains, Basalt) NEVER float!
    #[inline]
    fn bot_center_pt(&self, vx: f32, vy: f32) -> Pos2 {
        Pos2::new(
            self.rect.center().x + (vx - Self::REF_W * 0.5) * self.fit_scale,
            self.rect.bottom() - (Self::REF_H - vy) * self.fit_scale,
        )
    }

    /// Maps canonical `(vx in 0..780, vy in 0..580)` using uniform `cover_scale` anchored at
    /// `anchor_v in [0..1]` vertically (e.g. `1.0` = pinned to bottom horizon, `0.5` = centered).
    /// Fills the entire viewport edge-to-edge with zero aspect distortion!
    #[inline]
    fn cover_pt(&self, vx: f32, vy: f32, anchor_v: f32) -> Pos2 {
        let cx = self.rect.center().x + (vx - Self::REF_W * 0.5) * self.cover_scale;
        let ay_ref = Self::REF_H * anchor_v;
        let ay_dst = self.rect.top() + self.rect.height() * anchor_v;
        Pos2::new(cx, ay_dst + (vy - ay_ref) * self.cover_scale)
    }

    /// Uniformly scaled length in fit-space (`canonical_px * fit_scale`).
    #[inline]
    fn len(&self, canonical_px: f32) -> f32 {
        canonical_px * self.fit_scale
    }

    /// Uniformly scaled length in cover-space (`canonical_px * cover_scale`).
    #[inline]
    fn clen(&self, canonical_px: f32) -> f32 {
        canonical_px * self.cover_scale
    }

    /// Scales a base `u8` alpha by `self.vis`.
    #[inline]
    fn a(&self, base: u8) -> u8 {
        scaled_alpha(base, self.vis)
    }
}

fn build_rounded_rect_clip_poly_into(rect: Rect, rounding: Rounding, poly: &mut Vec<Pos2>) {
    poly.clear();
    let max_r = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let r_nw = rounding.nw.clamp(0.0, max_r);
    let r_ne = rounding.ne.clamp(0.0, max_r);
    let r_se = rounding.se.clamp(0.0, max_r);
    let r_sw = rounding.sw.clamp(0.0, max_r);

    if poly.capacity() < 28 {
        poly.reserve(28);
    }
    let arc_steps: usize = 6;

    let mut push_corner = |center: Pos2, radius: f32, start_angle: f32| {
        if radius <= 0.25 {
            poly.push(center);
        } else {
            for i in 0..=arc_steps {
                let a = start_angle + (i as f32 / arc_steps as f32) * FRAC_PI_2;
                let p = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
                if poly.last().map_or(true, |last: &Pos2| last.distance_sq(p) > 1e-4) {
                    poly.push(p);
                }
            }
        }
    };

    // Clockwise order in Y-down coordinates: NE (-90..0), SE (0..90), SW (90..180), NW (180..270)
    push_corner(
        Pos2::new(rect.right() - r_ne, rect.top() + r_ne),
        r_ne,
        -FRAC_PI_2,
    );
    push_corner(
        Pos2::new(rect.right() - r_se, rect.bottom() - r_se),
        r_se,
        0.0,
    );
    push_corner(
        Pos2::new(rect.left() + r_sw, rect.bottom() - r_sw),
        r_sw,
        FRAC_PI_2,
    );
    push_corner(
        Pos2::new(rect.left() + r_nw, rect.top() + r_nw),
        r_nw,
        std::f32::consts::PI,
    );

    if poly.len() >= 2 && poly.first().unwrap().distance_sq(*poly.last().unwrap()) <= 1e-4 {
        poly.pop();
    }
}

/// Exact convex polygon builder for an `egui::Rect` with arbitrary per-corner `Rounding`.
/// Uses clockwise winding in Y-down screen space so `cross(b - a, p - a) >= 0` is strictly inside.
pub(crate) fn build_rounded_rect_clip_poly(rect: Rect, rounding: Rounding) -> Vec<Pos2> {
    let mut poly = Vec::with_capacity(28);
    build_rounded_rect_clip_poly_into(rect, rounding, &mut poly);
    poly
}

#[inline]
fn clip_poly_cache_key(rect: Rect, rounding: Rounding) -> ([u32; 4], [u32; 4]) {
    (
        [
            rect.min.x.to_bits(),
            rect.min.y.to_bits(),
            rect.max.x.to_bits(),
            rect.max.y.to_bits(),
        ],
        [
            rounding.nw.to_bits(),
            rounding.ne.to_bits(),
            rounding.se.to_bits(),
            rounding.sw.to_bits(),
        ],
    )
}

#[derive(Default)]
struct CanvasScratchPool {
    clip_key: Option<([u32; 4], [u32; 4])>,
    clip_poly: Vec<Pos2>,
    scratch_a: Vec<(Pos2, Color32)>,
    scratch_b: Vec<(Pos2, Color32)>,
    scratch_solid: Vec<(Pos2, Color32)>,
}

thread_local! {
    static CANVAS_SCRATCH_POOL: std::cell::RefCell<CanvasScratchPool> =
        std::cell::RefCell::new(CanvasScratchPool::default());
}

/// Batched mesh canvas that clips every primitive exactly against a rounded-rectangle boundary,
/// preventing any backdrop glow, aurora, wave, branch, or petal from poking past rounded corners.
struct RoundedClipCanvas {
    bounds: Rect,
    safe_inner: Rect,
    clip_key: ([u32; 4], [u32; 4]),
    clip_poly: Vec<Pos2>,
    mesh: Mesh,
    scratch_a: Vec<(Pos2, Color32)>,
    scratch_b: Vec<(Pos2, Color32)>,
    scratch_solid: Vec<(Pos2, Color32)>,
}

impl RoundedClipCanvas {
    fn new(rect: Rect, rounding: Rounding) -> Self {
        let clip_key = clip_poly_cache_key(rect, rounding);
        let (clip_poly, scratch_a, scratch_b, scratch_solid) =
            CANVAS_SCRATCH_POOL.with(|cell| {
                let mut pool = cell.borrow_mut();
                let mut clip_poly = std::mem::take(&mut pool.clip_poly);
                if pool.clip_key != Some(clip_key) || clip_poly.is_empty() {
                    build_rounded_rect_clip_poly_into(rect, rounding, &mut clip_poly);
                }
                let mut scratch_a = std::mem::take(&mut pool.scratch_a);
                let mut scratch_b = std::mem::take(&mut pool.scratch_b);
                let mut scratch_solid = std::mem::take(&mut pool.scratch_solid);
                if scratch_a.capacity() < 32 {
                    scratch_a.reserve(32);
                }
                if scratch_b.capacity() < 32 {
                    scratch_b.reserve(32);
                }
                if scratch_solid.capacity() < 32 {
                    scratch_solid.reserve(32);
                }
                (clip_poly, scratch_a, scratch_b, scratch_solid)
            });

        let max_r = rounding
            .nw
            .max(rounding.ne)
            .max(rounding.sw)
            .max(rounding.se)
            .max(0.0);
        let safe_inner = if rect.width() > max_r * 2.0 + 2.0 && rect.height() > max_r * 2.0 + 2.0 {
            rect.shrink(max_r)
        } else {
            Rect::NOTHING
        };
        let mut mesh = Mesh::default();
        mesh.vertices.reserve(512);
        mesh.indices.reserve(1024);
        Self {
            bounds: rect,
            safe_inner,
            clip_key,
            clip_poly,
            mesh,
            scratch_a,
            scratch_b,
            scratch_solid,
        }
    }

    fn emit_convex_fan(&mut self, verts: &[(Pos2, Color32)]) {
        if verts.len() < 3 {
            return;
        }
        let base = self.mesh.vertices.len() as u32;
        for &(pos, color) in verts {
            self.mesh.vertices.push(Vertex {
                pos,
                uv: WHITE_UV,
                color,
            });
        }
        for i in 1..(verts.len() - 1) {
            self.mesh.indices.push(base);
            self.mesh.indices.push(base + i as u32);
            self.mesh.indices.push(base + i as u32 + 1);
        }
    }

    fn emit_scratch_a(&mut self) {
        let count = self.scratch_a.len();
        if count < 3 {
            return;
        }
        let base = self.mesh.vertices.len() as u32;
        for &(pos, color) in &self.scratch_a {
            self.mesh.vertices.push(Vertex {
                pos,
                uv: WHITE_UV,
                color,
            });
        }
        for i in 1..(count - 1) {
            self.mesh.indices.push(base);
            self.mesh.indices.push(base + i as u32);
            self.mesh.indices.push(base + i as u32 + 1);
        }
    }

    #[inline]
    fn clip_scratch_axis(&mut self, signed_in: impl Fn(Pos2) -> f32) {
        let len = self.scratch_a.len();
        if len < 3 {
            return;
        }
        self.scratch_b.clear();
        let mut prev = self.scratch_a[len - 1];
        let mut prev_dist = signed_in(prev.0);
        for i in 0..len {
            let curr = self.scratch_a[i];
            let curr_dist = signed_in(curr.0);
            let prev_in = prev_dist >= 0.0;
            let curr_in = curr_dist >= 0.0;
            if curr_in {
                if !prev_in {
                    let denom = prev_dist - curr_dist;
                    if denom.abs() > 1e-6 {
                        let t = (prev_dist / denom).clamp(0.0, 1.0);
                        let ip = Pos2::new(
                            prev.0.x + (curr.0.x - prev.0.x) * t,
                            prev.0.y + (curr.0.y - prev.0.y) * t,
                        );
                        let ic = lerp_color32(prev.1, curr.1, t);
                        self.scratch_b.push((ip, ic));
                    }
                }
                self.scratch_b.push(curr);
            } else if prev_in {
                let denom = prev_dist - curr_dist;
                if denom.abs() > 1e-6 {
                    let t = (prev_dist / denom).clamp(0.0, 1.0);
                    let ip = Pos2::new(
                        prev.0.x + (curr.0.x - prev.0.x) * t,
                        prev.0.y + (curr.0.y - prev.0.y) * t,
                    );
                    let ic = lerp_color32(prev.1, curr.1, t);
                    self.scratch_b.push((ip, ic));
                }
            }
            prev = curr;
            prev_dist = curr_dist;
        }
        std::mem::swap(&mut self.scratch_a, &mut self.scratch_b);
    }

    /// Clips a convex colored polygon against the rounded-rect convex hull via Sutherland-Hodgman
    /// and emits it directly into the batched mesh.
    fn push_convex_poly_colored(&mut self, poly: &[(Pos2, Color32)]) {
        if poly.len() < 3 {
            return;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut all_transparent = true;
        for &(p, c) in poly {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
            if c.a() > 0 {
                all_transparent = false;
            }
        }
        if all_transparent
            || max_x <= self.bounds.left()
            || min_x >= self.bounds.right()
            || max_y <= self.bounds.top()
            || min_y >= self.bounds.bottom()
        {
            return;
        }

        // Fast paths when the polygon's AABB does not intersect any of the 4 rounded corner boxes:
        // (1) fully inside `bounds` skips clipping altogether; (2) crossing straight edges only
        // clips against the 1-4 violated axis-aligned bounds instead of all 28 rounded hull edges.
        if self.safe_inner.is_positive() {
            let touches_corner = (min_x < self.safe_inner.left() && min_y < self.safe_inner.top())
                || (max_x > self.safe_inner.right() && min_y < self.safe_inner.top())
                || (max_x > self.safe_inner.right() && max_y > self.safe_inner.bottom())
                || (min_x < self.safe_inner.left() && max_y > self.safe_inner.bottom());
            if !touches_corner {
                let clip_left = min_x < self.bounds.left();
                let clip_right = max_x > self.bounds.right();
                let clip_top = min_y < self.bounds.top();
                let clip_bottom = max_y > self.bounds.bottom();
                if !clip_left && !clip_right && !clip_top && !clip_bottom {
                    self.emit_convex_fan(poly);
                    return;
                }
                self.scratch_a.clear();
                self.scratch_a.extend_from_slice(poly);
                if clip_left {
                    let bx = self.bounds.left();
                    self.clip_scratch_axis(|p| p.x - bx);
                }
                if clip_right && self.scratch_a.len() >= 3 {
                    let bx = self.bounds.right();
                    self.clip_scratch_axis(|p| bx - p.x);
                }
                if clip_top && self.scratch_a.len() >= 3 {
                    let by = self.bounds.top();
                    self.clip_scratch_axis(|p| p.y - by);
                }
                if clip_bottom && self.scratch_a.len() >= 3 {
                    let by = self.bounds.bottom();
                    self.clip_scratch_axis(|p| by - p.y);
                }
                self.emit_scratch_a();
                return;
            }
        }

        self.scratch_a.clear();
        self.scratch_a.extend_from_slice(poly);

        let edge_count = self.clip_poly.len();
        for e_idx in 0..edge_count {
            if self.scratch_a.len() < 3 {
                return;
            }
            let ea = self.clip_poly[e_idx];
            let eb = self.clip_poly[(e_idx + 1) % edge_count];
            let ex = eb.x - ea.x;
            let ey = eb.y - ea.y;

            self.scratch_b.clear();
            let len = self.scratch_a.len();
            let mut prev = self.scratch_a[len - 1];
            let mut prev_dist = ex * (prev.0.y - ea.y) - ey * (prev.0.x - ea.x);

            for i in 0..len {
                let curr = self.scratch_a[i];
                let curr_dist = ex * (curr.0.y - ea.y) - ey * (curr.0.x - ea.x);
                let prev_in = prev_dist >= 0.0;
                let curr_in = curr_dist >= 0.0;

                if curr_in {
                    if !prev_in {
                        let denom = prev_dist - curr_dist;
                        if denom.abs() > 1e-6 {
                            let t = (prev_dist / denom).clamp(0.0, 1.0);
                            let ip = Pos2::new(
                                prev.0.x + (curr.0.x - prev.0.x) * t,
                                prev.0.y + (curr.0.y - prev.0.y) * t,
                            );
                            let ic = lerp_color32(prev.1, curr.1, t);
                            self.scratch_b.push((ip, ic));
                        }
                    }
                    self.scratch_b.push(curr);
                } else if prev_in {
                    let denom = prev_dist - curr_dist;
                    if denom.abs() > 1e-6 {
                        let t = (prev_dist / denom).clamp(0.0, 1.0);
                        let ip = Pos2::new(
                            prev.0.x + (curr.0.x - prev.0.x) * t,
                            prev.0.y + (curr.0.y - prev.0.y) * t,
                        );
                        let ic = lerp_color32(prev.1, curr.1, t);
                        self.scratch_b.push((ip, ic));
                    }
                }
                prev = curr;
                prev_dist = curr_dist;
            }
            std::mem::swap(&mut self.scratch_a, &mut self.scratch_b);
        }

        self.emit_scratch_a();
    }

    fn push_convex_poly_solid(&mut self, pts: &[Pos2], color: Color32) {
        if pts.len() < 3 || color.a() == 0 {
            return;
        }
        let mut solid = std::mem::take(&mut self.scratch_solid);
        solid.clear();
        solid.reserve(pts.len());
        for &p in pts {
            solid.push((p, color));
        }
        self.push_convex_poly_colored(&solid);
        self.scratch_solid = solid;
    }

    fn push_triangle(
        &mut self,
        p0: Pos2,
        c0: Color32,
        p1: Pos2,
        c1: Color32,
        p2: Pos2,
        c2: Color32,
    ) {
        self.push_convex_poly_colored(&[(p0, c0), (p1, c1), (p2, c2)]);
    }

    fn push_quad(
        &mut self,
        p0: Pos2,
        c0: Color32,
        p1: Pos2,
        c1: Color32,
        p2: Pos2,
        c2: Color32,
        p3: Pos2,
        c3: Color32,
    ) {
        self.push_convex_poly_colored(&[(p0, c0), (p1, c1), (p2, c2), (p3, c3)]);
    }

    /// Smooth 4-stop Gaussian radial gradient glow fading seamlessly to `Color32::TRANSPARENT`
    /// with ZERO hard circular spotlight banding, shared-vertex fast path when safely inside the
    /// rounded bounds (~4.5x fewer vertices), and exact rounded-corner clipping at edges.
    fn push_radial_glow(
        &mut self,
        center: Pos2,
        radius: f32,
        rgb: Color32,
        center_alpha: u8,
        segments: usize,
    ) {
        if radius <= 1.0 || center_alpha == 0 {
            return;
        }
        let segs = segments.clamp(8, 28);
        let c_core = alpha_c(rgb, center_alpha);
        let c_zero = Color32::TRANSPARENT;

        // Compact single-ring fan for tiny particle/star/blossom halos
        if segs <= 10 || radius <= 14.0 {
            if self.safe_inner.is_positive()
                && center.x - radius >= self.safe_inner.left()
                && center.x + radius <= self.safe_inner.right()
                && center.y - radius >= self.safe_inner.top()
                && center.y + radius <= self.safe_inner.bottom()
            {
                let base = self.mesh.vertices.len() as u32;
                self.mesh.vertices.push(Vertex {
                    pos: center,
                    uv: WHITE_UV,
                    color: c_core,
                });
                for i in 0..segs {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.mesh.vertices.push(Vertex {
                        pos: center + Vec2::new(a.cos(), a.sin()) * radius,
                        uv: WHITE_UV,
                        color: c_zero,
                    });
                }
                for i in 0..segs {
                    let next = (i + 1) % segs;
                    self.mesh.indices.push(base);
                    self.mesh.indices.push(base + 1 + i as u32);
                    self.mesh.indices.push(base + 1 + next as u32);
                }
                return;
            }
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * TAU;
                let a1 = ((i + 1) as f32 / segs as f32) * TAU;
                let o0 = center + Vec2::new(a0.cos(), a0.sin()) * radius;
                let o1 = center + Vec2::new(a1.cos(), a1.sin()) * radius;
                self.push_triangle(center, c_core, o0, c_zero, o1, c_zero);
            }
            return;
        }

        // Perceptually sRGB-compensated Gaussian curve across 4 rings -> zero Mach-band outer edge
        let ca = center_alpha as f32;
        let c_r1 = alpha_c(rgb, (ca * 0.54).round() as u8);
        let c_r2 = alpha_c(rgb, (ca * 0.20).round() as u8);
        let c_r3 = alpha_c(rgb, (ca * 0.045).round() as u8);
        let r1 = radius * 0.22;
        let r2 = radius * 0.46;
        let r3 = radius * 0.72;

        // Shared-vertex fast path when completely inside non-corner safe interior
        if self.safe_inner.is_positive()
            && center.x - radius >= self.safe_inner.left()
            && center.x + radius <= self.safe_inner.right()
            && center.y - radius >= self.safe_inner.top()
            && center.y + radius <= self.safe_inner.bottom()
        {
            let base = self.mesh.vertices.len() as u32;
            self.mesh.vertices.push(Vertex {
                pos: center,
                uv: WHITE_UV,
                color: c_core,
            });
            let rings = [(r1, c_r1), (r2, c_r2), (r3, c_r3), (radius, c_zero)];
            for &(rad, col) in &rings {
                for i in 0..segs {
                    let a = (i as f32 / segs as f32) * TAU;
                    self.mesh.vertices.push(Vertex {
                        pos: center + Vec2::new(a.cos(), a.sin()) * rad,
                        uv: WHITE_UV,
                        color: col,
                    });
                }
            }
            let s = segs as u32;
            // Core fan -> ring 0
            for i in 0..s {
                let next = (i + 1) % s;
                self.mesh.indices.push(base);
                self.mesh.indices.push(base + 1 + i);
                self.mesh.indices.push(base + 1 + next);
            }
            // Ring bands 0->1, 1->2, 2->3
            for band in 0..3u32 {
                let inner_off = base + 1 + band * s;
                let outer_off = inner_off + s;
                for i in 0..s {
                    let next = (i + 1) % s;
                    self.mesh.indices.push(inner_off + i);
                    self.mesh.indices.push(outer_off + i);
                    self.mesh.indices.push(outer_off + next);
                    self.mesh.indices.push(inner_off + i);
                    self.mesh.indices.push(outer_off + next);
                    self.mesh.indices.push(inner_off + next);
                }
            }
            return;
        }

        // Edge/corner clipped path: exact Sutherland-Hodgman rounded-corner clipping
        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * TAU;
            let d0 = Vec2::new(a0.cos(), a0.sin());
            let d1 = Vec2::new(a1.cos(), a1.sin());
            let p10 = center + d0 * r1;
            let p11 = center + d1 * r1;
            let p20 = center + d0 * r2;
            let p21 = center + d1 * r2;
            let p30 = center + d0 * r3;
            let p31 = center + d1 * r3;
            let o0 = center + d0 * radius;
            let o1 = center + d1 * radius;

            self.push_triangle(center, c_core, p10, c_r1, p11, c_r1);
            self.push_quad(p10, c_r1, p20, c_r2, p21, c_r2, p11, c_r1);
            self.push_quad(p20, c_r2, p30, c_r3, p31, c_r3, p21, c_r2);
            self.push_quad(p30, c_r3, o0, c_zero, o1, c_zero, p31, c_r3);
        }
    }

    /// Continuous clamped-miter tapered polyline ribbon `(pos, width, color)`.
    /// Eliminates cracked joints and overlapping seams on tree branches, curved roofs,
    /// lightning bolts, orbit rings, and organic silhouettes.
    fn push_tapered_polyline(&mut self, pts: &[(Pos2, f32, Color32)]) {
        let n = pts.len();
        if n < 2 {
            return;
        }
        let mut lefts: Vec<(Pos2, Color32)> = Vec::with_capacity(n);
        let mut rights: Vec<(Pos2, Color32)> = Vec::with_capacity(n);

        for i in 0..n {
            let (p, w, col) = pts[i];
            let hw = (w * 0.5).max(0.25);
            let dir_prev = if i > 0 {
                let d = p - pts[i - 1].0;
                let l = d.length();
                if l > 1e-4 { Some(d / l) } else { None }
            } else {
                None
            };
            let dir_next = if i + 1 < n {
                let d = pts[i + 1].0 - p;
                let l = d.length();
                if l > 1e-4 { Some(d / l) } else { None }
            } else {
                None
            };

            let (n_vec, miter_scale) = match (dir_prev, dir_next) {
                (Some(dp), Some(dn)) => {
                    let np = Vec2::new(-dp.y, dp.x);
                    let nn = Vec2::new(-dn.y, dn.x);
                    let sum = np + nn;
                    let sl = sum.length();
                    if sl > 0.15 {
                        let m = sum / sl;
                        let denom = m.dot(np).max(0.55);
                        (m, (1.0 / denom).min(1.65))
                    } else {
                        (np, 1.0)
                    }
                }
                (Some(dp), None) => (Vec2::new(-dp.y, dp.x), 1.0),
                (None, Some(dn)) => (Vec2::new(-dn.y, dn.x), 1.0),
                (None, None) => (Vec2::new(0.0, 1.0), 1.0),
            };
            let off = n_vec * (hw * miter_scale);
            lefts.push((p + off, col));
            rights.push((p - off, col));
        }

        for i in 0..(n - 1) {
            self.push_quad(
                lefts[i].0,
                lefts[i].1,
                lefts[i + 1].0,
                lefts[i + 1].1,
                rights[i + 1].0,
                rights[i + 1].1,
                rights[i].0,
                rights[i].1,
            );
        }
    }

    /// Smooth continuous quadratic Bezier tapered ribbon with mitered joins.
    fn push_bezier_ribbon(
        &mut self,
        p0: Pos2,
        p1: Pos2,
        p2: Pos2,
        w0: f32,
        w1: f32,
        c0: Color32,
        c1: Color32,
        steps: usize,
    ) {
        let s = steps.clamp(3, 24);
        let mut pts = Vec::with_capacity(s + 1);
        for i in 0..=s {
            let t = i as f32 / s as f32;
            let pos = quad_bezier(p0, p1, p2, t);
            let w = w0 + (w1 - w0) * t;
            let col = lerp_color32(c0, c1, t);
            pts.push((pos, w, col));
        }
        self.push_tapered_polyline(&pts);
    }

    /// True centered symmetric optical diffraction star flare (4 tapered rays fading cleanly
    /// from bright `core_col` at center to `TRANSPARENT` at all 4 tips -- zero L-bracket bugs).
    fn push_star_flare(
        &mut self,
        center: Pos2,
        major_len: f32,
        minor_len: f32,
        core_half_w: f32,
        angle: f32,
        core_col: Color32,
        ray_col: Color32,
    ) {
        if core_col.a() == 0 && ray_col.a() == 0 {
            return;
        }
        let hw = core_half_w.max(0.5);
        let (sa, ca) = angle.sin_cos();
        let axes = [
            (Vec2::new(ca, sa), major_len),
            (Vec2::new(-sa, ca), minor_len),
        ];
        for (dir, len) in axes {
            if len <= 1.0 {
                continue;
            }
            let perp = Vec2::new(-dir.y, dir.x) * hw;
            let tip_a = center + dir * len;
            let tip_b = center - dir * len;
            self.push_triangle(
                center + perp,
                ray_col,
                center - perp,
                ray_col,
                tip_a,
                Color32::TRANSPARENT,
            );
            self.push_triangle(
                center - perp,
                ray_col,
                center + perp,
                ray_col,
                tip_b,
                Color32::TRANSPARENT,
            );
        }
        self.push_circle_filled(center, hw * 0.9, core_col, 10);
    }

    /// Renders a single curved horizontal slice of a circle (`y_top..y_bot`) using exact circular
    /// chord geometry `sqrt(r^2 - dy^2)` -- produces crisp Outrun/Vaporwave sliced suns with
    /// ZERO opaque dark-bar overpaint so background gradients/GIFs shine through cleanly.
    fn push_sliced_circle_band(
        &mut self,
        center: Pos2,
        radius: f32,
        y_top: f32,
        y_bot: f32,
        col_top: Color32,
        col_bot: Color32,
    ) {
        if radius <= 1.0 || y_bot <= y_top {
            return;
        }
        let dy_min = (y_top - center.y).clamp(-radius, radius);
        let dy_max = (y_bot - center.y).clamp(-radius, radius);
        if dy_max - dy_min <= 0.25 {
            return;
        }
        let span_ratio = (dy_max - dy_min) / radius;
        let sub_strips: usize = if span_ratio > 0.30 {
            12
        } else if span_ratio > 0.14 {
            6
        } else {
            3
        };
        for s in 0..sub_strips {
            let t0 = s as f32 / sub_strips as f32;
            let t1 = (s + 1) as f32 / sub_strips as f32;
            let y0 = dy_min + (dy_max - dy_min) * t0;
            let y1 = dy_min + (dy_max - dy_min) * t1;
            let hw0 = (radius * radius - y0 * y0).max(0.0).sqrt();
            let hw1 = (radius * radius - y1 * y1).max(0.0).sqrt();
            if hw0 <= 0.1 && hw1 <= 0.1 {
                continue;
            }
            let c0 = lerp_color32(col_top, col_bot, t0);
            let c1 = lerp_color32(col_top, col_bot, t1);
            self.push_quad(
                Pos2::new(center.x - hw0, center.y + y0),
                c0,
                Pos2::new(center.x + hw0, center.y + y0),
                c0,
                Pos2::new(center.x + hw1, center.y + y1),
                c1,
                Pos2::new(center.x - hw1, center.y + y1),
                c1,
            );
        }
    }

    /// Smooth vertical 2-stop gradient fill across a rectangle.
    fn push_vertical_gradient_rect(&mut self, r: Rect, top_col: Color32, bot_col: Color32) {
        if !r.is_positive() || (top_col.a() == 0 && bot_col.a() == 0) {
            return;
        }
        self.push_quad(
            r.left_top(),
            top_col,
            r.right_top(),
            top_col,
            r.right_bottom(),
            bot_col,
            r.left_bottom(),
            bot_col,
        );
    }

    /// Smooth tilted elliptical arc (used for 3D planetary orbits and Saturn back/front rings).
    fn push_ellipse_arc(
        &mut self,
        center: Pos2,
        rx: f32,
        ry: f32,
        tilt: f32,
        a_start: f32,
        a_end: f32,
        width: f32,
        color: Color32,
        steps: usize,
    ) {
        if rx <= 0.5 || ry <= 0.5 || width <= 0.1 || color.a() == 0 {
            return;
        }
        let s = steps.clamp(6, 48);
        let (st, ct) = tilt.sin_cos();
        let mut pts = Vec::with_capacity(s + 1);
        for i in 0..=s {
            let a = a_start + (a_end - a_start) * (i as f32 / s as f32);
            let lx = a.cos() * rx;
            let ly = a.sin() * ry;
            let px = center.x + lx * ct - ly * st;
            let py = center.y + lx * st + ly * ct;
            pts.push((Pos2::new(px, py), width, color));
        }
        self.push_tapered_polyline(&pts);
    }

    fn push_thick_segment(&mut self, a: Pos2, b: Pos2, width: f32, color: Color32) {
        self.push_thick_segment_gradient(a, color, b, color, width, width);
    }

    fn push_thick_segment_gradient(
        &mut self,
        a: Pos2,
        ca: Color32,
        b: Pos2,
        cb: Color32,
        wa: f32,
        wb: f32,
    ) {
        if ca.a() == 0 && cb.a() == 0 {
            return;
        }
        let d = b - a;
        let len = d.length();
        if len < 0.05 {
            return;
        }
        let n = Vec2::new(-d.y / len, d.x / len);
        let ha = (wa * 0.5).max(0.35);
        let hb = (wb * 0.5).max(0.35);
        let quad = [
            (a + n * ha, ca),
            (b + n * hb, cb),
            (b - n * hb, cb),
            (a - n * ha, ca),
        ];
        self.push_convex_poly_colored(&quad);
    }

    fn push_circle_filled(&mut self, center: Pos2, radius: f32, color: Color32, segments: usize) {
        if radius <= 0.3 || color.a() == 0 {
            return;
        }
        let segs = segments.max(6);
        if segs <= 32 {
            let mut pts = [Pos2::ZERO; 32];
            for (i, slot) in pts.iter_mut().take(segs).enumerate() {
                let a = (i as f32 / segs as f32) * TAU;
                *slot = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
            }
            self.push_convex_poly_solid(&pts[..segs], color);
        } else {
            let mut pts = Vec::with_capacity(segs);
            for i in 0..segs {
                let a = (i as f32 / segs as f32) * TAU;
                pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
            }
            self.push_convex_poly_solid(&pts, color);
        }
    }

    fn push_circle_stroke(
        &mut self,
        center: Pos2,
        radius: f32,
        width: f32,
        color: Color32,
        segments: usize,
    ) {
        if radius <= 0.5 || width <= 0.1 || color.a() == 0 {
            return;
        }
        let segs = segments.max(12);
        let mut prev = Pos2::new(center.x + radius, center.y);
        for i in 1..=segs {
            let a = (i as f32 / segs as f32) * TAU;
            let cur = Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin());
            self.push_thick_segment(prev, cur, width, color);
            prev = cur;
        }
    }

    fn push_rect_filled(&mut self, r: Rect, color: Color32) {
        if !r.is_positive() || color.a() == 0 {
            return;
        }
        self.push_convex_poly_solid(
            &[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()],
            color,
        );
    }

    fn into_mesh(mut self) -> Option<Mesh> {
        if self.mesh.indices.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.mesh))
        }
    }

    fn finish(mut self, painter: &Painter) {
        if !self.mesh.indices.is_empty() {
            let mesh = std::mem::take(&mut self.mesh);
            painter.add(Shape::mesh(mesh));
        }
    }
}

impl Drop for RoundedClipCanvas {
    fn drop(&mut self) {
        const MAX_POOLED_CAP: usize = 4096;
        let _ = CANVAS_SCRATCH_POOL.try_with(|cell| {
            if let Ok(mut pool) = cell.try_borrow_mut() {
                if !self.clip_poly.is_empty() && self.clip_poly.capacity() <= MAX_POOLED_CAP {
                    pool.clip_key = Some(self.clip_key);
                    pool.clip_poly = std::mem::take(&mut self.clip_poly);
                }
                if self.scratch_a.capacity() > pool.scratch_a.capacity()
                    && self.scratch_a.capacity() <= MAX_POOLED_CAP
                {
                    self.scratch_a.clear();
                    pool.scratch_a = std::mem::take(&mut self.scratch_a);
                }
                if self.scratch_b.capacity() > pool.scratch_b.capacity()
                    && self.scratch_b.capacity() <= MAX_POOLED_CAP
                {
                    self.scratch_b.clear();
                    pool.scratch_b = std::mem::take(&mut self.scratch_b);
                }
                if self.scratch_solid.capacity() > pool.scratch_solid.capacity()
                    && self.scratch_solid.capacity() <= MAX_POOLED_CAP
                {
                    self.scratch_solid.clear();
                    pool.scratch_solid = std::mem::take(&mut self.scratch_solid);
                }
            }
        });
    }
}


// ============================================================================
// OxideStrap Procedural Vector Backdrops - Part A (Themes 1-10)
// Museum-grade isotropic WYSIWYG backdrops built on SceneFrame & RoundedClipCanvas
// ============================================================================

#[inline]
fn art_a_smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn art_a_life_alpha(p: f32, fade_in: f32, fade_out: f32) -> f32 {
    art_a_smoothstep(0.0, fade_in, p) * (1.0 - art_a_smoothstep(1.0 - fade_out, 1.0, p))
}

/// Renders an arbitrary (possibly concave) grounded mountain/hill ridge as vertical convex
/// trapezoid quads from each skyline vertex down to `base_y`, with top-to-bottom mist gradient.
fn art_a_mountain_ridge(
    canvas: &mut RoundedClipCanvas,
    pts: &[Pos2],
    base_y: f32,
    top_col: Color32,
    bot_col: Color32,
) {
    if pts.len() < 2 || (top_col.a() == 0 && bot_col.a() == 0) {
        return;
    }
    for i in 0..(pts.len() - 1) {
        let a = pts[i];
        let b = pts[i + 1];
        if (b.x - a.x).abs() < 0.1 {
            continue;
        }
        let by = base_y.max(a.y.max(b.y) + 0.5);
        canvas.push_quad(
            a,
            top_col,
            b,
            top_col,
            Pos2::new(b.x, by),
            bot_col,
            Pos2::new(a.x, by),
            bot_col,
        );
    }
}

/// Renders a feathered two-sided translucent ribbon along a polyline (bright center spine fading
/// smoothly to `Color32::TRANSPARENT` at both outer edges - ideal for glass caustics & silk folds).
fn art_a_feathered_ribbon(
    canvas: &mut RoundedClipCanvas,
    pts: &[(Pos2, f32, Color32)],
) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let mut normals: Vec<Vec2> = Vec::with_capacity(n);
    for i in 0..n {
        let dir = if i == 0 {
            pts[1].0 - pts[0].0
        } else if i + 1 == n {
            pts[i].0 - pts[i - 1].0
        } else {
            pts[i + 1].0 - pts[i - 1].0
        };
        let len = dir.length();
        if len > 1e-4 {
            normals.push(Vec2::new(-dir.y / len, dir.x / len));
        } else {
            normals.push(Vec2::new(0.0, 1.0));
        }
    }
    let zero = Color32::TRANSPARENT;
    for i in 0..(n - 1) {
        let (p0, hw0, c0) = pts[i];
        let (p1, hw1, c1) = pts[i + 1];
        let n0 = normals[i];
        let n1 = normals[i + 1];
        canvas.push_quad(
            p0 + n0 * hw0,
            zero,
            p1 + n1 * hw1,
            zero,
            p1,
            c1,
            p0,
            c0,
        );
        canvas.push_quad(
            p0,
            c0,
            p1,
            c1,
            p1 - n1 * hw1,
            zero,
            p0 - n0 * hw0,
            zero,
        );
    }
}

/// Renders an authentic 5-petal notched Japanese cherry blossom with heart-cleft petal lobes,
/// gradient blush shading, and a warm golden-cream stamen core.
fn art_a_sakura_blossom(
    canvas: &mut RoundedClipCanvas,
    center: Pos2,
    radius: f32,
    rotation: f32,
    outer_col: Color32,
    inner_col: Color32,
    stamen_col: Color32,
) {
    if radius < 1.6 || outer_col.a() == 0 {
        return;
    }
    for i in 0..5 {
        let base_a = rotation + (i as f32) * (TAU / 5.0);
        for &splay in &[-0.20_f32, 0.20_f32] {
            let a = base_a + splay;
            let dir = Vec2::new(a.cos(), a.sin());
            let out_perp = Vec2::new(-dir.y, dir.x) * splay.signum();
            let poly = [
                (center + dir * (radius * 0.10), inner_col),
                (center + dir * (radius * 0.52) + out_perp * (radius * 0.26), outer_col),
                (center + dir * (radius * 0.92) + out_perp * (radius * 0.16), outer_col),
                (center + dir * (radius * 1.04), outer_col),
                (center + dir * (radius * 0.78) - out_perp * (radius * 0.12), outer_col),
            ];
            canvas.push_convex_poly_colored(&poly);
        }
    }
    canvas.push_circle_filled(center, (radius * 0.24).max(0.9), inner_col, 7);
    canvas.push_circle_filled(center, (radius * 0.14).max(0.75), stamen_col, 6);
}

/// Renders a single notched drifting sakura petal with 3D tumble foreshortening.
fn art_a_sakura_petal(
    canvas: &mut RoundedClipCanvas,
    center: Pos2,
    len: f32,
    angle: f32,
    tumble: f32,
    tip_col: Color32,
    base_col: Color32,
) {
    if len < 1.5 || tip_col.a() == 0 {
        return;
    }
    let dir = Vec2::new(angle.cos(), angle.sin());
    let perp = Vec2::new(-dir.y, dir.x);
    let w_scale = 0.34 + 0.66 * tumble.cos().abs();
    let w = len * 0.44 * w_scale;
    // Two slightly splayed lobes form a subtle natural cherry-petal notch at the outer tip
    let base = center - dir * (len * 0.48);
    let notch = center + dir * (len * 0.36);
    let lobe_a = [
        (base, base_col),
        (center - dir * (len * 0.04) + perp * (w * 0.95), tip_col),
        (center + dir * (len * 0.48) + perp * (w * 0.52), tip_col),
        (notch, tip_col),
    ];
    let lobe_b = [
        (base, base_col),
        (notch, tip_col),
        (center + dir * (len * 0.48) - perp * (w * 0.52), tip_col),
        (center - dir * (len * 0.04) - perp * (w * 0.95), tip_col),
    ];
    canvas.push_convex_poly_colored(&lobe_a);
    canvas.push_convex_poly_colored(&lobe_b);
}

/// Draws a single angled hexagonal amethyst crystal prism with shaded left/center/right facets,
/// pyramidal tip, and crisp specular crystal ridge highlights.
fn art_a_amethyst_crystal(
    canvas: &mut RoundedClipCanvas,
    base: Pos2,
    dir: Vec2,
    height: f32,
    half_w: f32,
    col_dark: Color32,
    col_mid: Color32,
    col_light: Color32,
    col_rim: Color32,
) {
    let perp = Vec2::new(-dir.y, dir.x);
    let shoulder_h = height * 0.74;
    let tip = base + dir * height;
    let bl = base - perp * half_w;
    let br = base + perp * half_w;
    let b_mid_l = base - perp * (half_w * 0.24);
    let b_mid_r = base + perp * (half_w * 0.36);

    let sl = base + dir * (shoulder_h * 0.95) - perp * (half_w * 0.92);
    let sr = base + dir * (shoulder_h * 0.98) + perp * (half_w * 0.90);
    let s_mid_l = base + dir * (shoulder_h * 1.03) - perp * (half_w * 0.22);
    let s_mid_r = base + dir * (shoulder_h * 1.05) + perp * (half_w * 0.34);

    // Three prism body facets (left shadow, center translucent violet, right sunlit lavender)
    canvas.push_quad(bl, col_dark, b_mid_l, col_dark, s_mid_l, col_mid, sl, col_dark);
    canvas.push_quad(
        b_mid_l,
        col_mid,
        b_mid_r,
        col_mid,
        s_mid_r,
        col_light,
        s_mid_l,
        col_mid,
    );
    canvas.push_quad(b_mid_r, col_mid, br, col_dark, sr, col_light, s_mid_r, col_light);

    // Three pyramidal termination facets
    canvas.push_triangle(sl, col_dark, s_mid_l, col_mid, tip, col_mid);
    canvas.push_triangle(s_mid_l, col_mid, s_mid_r, col_light, tip, col_rim);
    canvas.push_triangle(s_mid_r, col_light, sr, col_mid, tip, col_light);

    // Crisp specular crystal ridge highlights
    let rw = (half_w * 0.045).clamp(0.65, 1.4);
    canvas.push_thick_segment_gradient(
        tip,
        col_rim,
        s_mid_r,
        col_rim,
        rw,
        rw * 0.78,
    );
    canvas.push_thick_segment_gradient(
        s_mid_r,
        col_rim,
        b_mid_r,
        Color32::TRANSPARENT,
        rw * 0.75,
        rw * 0.5,
    );
    canvas.push_thick_segment_gradient(
        tip,
        col_rim,
        sr,
        Color32::TRANSPARENT,
        rw * 0.85,
        rw * 0.45,
    );
}

/// Renders a smooth `/--\` plateau-feathered Gaussian silk wave (`-hw_outer` transparent ->
/// `-hw_plateau` color -> `+hw_plateau` color -> `+hw_outer` transparent) with ZERO central
/// C0 tent-crease line!
fn art_a_plateau_ribbon(
    canvas: &mut RoundedClipCanvas,
    pts: &[(Pos2, f32, f32, Color32)],
) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let mut normals = [Vec2::ZERO; 40];
    let use_len = n.min(40);
    for i in 0..use_len {
        let dir = if i == 0 {
            pts[1].0 - pts[0].0
        } else if i + 1 == use_len {
            pts[i].0 - pts[i - 1].0
        } else {
            pts[i + 1].0 - pts[i - 1].0
        };
        let len = dir.length();
        normals[i] = if len > 1e-4 {
            Vec2::new(-dir.y / len, dir.x / len)
        } else {
            Vec2::new(0.0, 1.0)
        };
    }
    let zero = Color32::TRANSPARENT;
    let cull_left = canvas.bounds.left() - 8.0;
    let cull_right = canvas.bounds.right() + 8.0;
    let cull_top = canvas.bounds.top() - 8.0;
    let cull_bottom = canvas.bounds.bottom() + 8.0;
    for i in 0..(use_len - 1) {
        let (p0, hp0, ho0, c0) = pts[i];
        let (p1, hp1, ho1, c1) = pts[i + 1];
        if c0.a() == 0 && c1.a() == 0 {
            continue;
        }
        let n0 = normals[i];
        let n1 = normals[i + 1];
        let u0 = p0 + n0 * ho0;
        let u1 = p1 + n1 * ho1;
        let l0 = p0 - n0 * ho0;
        let l1 = p1 - n1 * ho1;
        // Skip ribbon segments completely outside the viewport bounds before emitting 3 quads
        let seg_min_x = u0.x.min(u1.x).min(l0.x).min(l1.x);
        let seg_max_x = u0.x.max(u1.x).max(l0.x).max(l1.x);
        if seg_max_x < cull_left || seg_min_x > cull_right {
            continue;
        }
        let seg_min_y = u0.y.min(u1.y).min(l0.y).min(l1.y);
        let seg_max_y = u0.y.max(u1.y).max(l0.y).max(l1.y);
        if seg_max_y < cull_top || seg_min_y > cull_bottom {
            continue;
        }
        let pu0 = p0 + n0 * hp0;
        let pu1 = p1 + n1 * hp1;
        let pl0 = p0 - n0 * hp0;
        let pl1 = p1 - n1 * hp1;
        // Upper feather skirt
        canvas.push_quad(u0, zero, u1, zero, pu1, c1, pu0, c0);
        // Smooth flat-plateau core (eliminates C0 Mach-band centerline!)
        canvas.push_quad(pu0, c0, pu1, c1, pl1, c1, pl0, c0);
        // Lower feather skirt
        canvas.push_quad(pl0, c0, pl1, c1, l1, zero, l0, zero);
    }
}

// ============================================================================
// 1. OxideMidnight - Seamless Smoked-Glass Volumetric Silk Folds & Soft Bokeh
// ============================================================================
fn paint_oxide_midnight_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let indigo_top = Color32::from_rgb(18, 32, 64);
    let abyss_bot = Color32::from_rgb(9, 14, 28);
    let deep_cobalt = Color32::from_rgb(36, 94, 192);
    let cyan_steel = Color32::from_rgb(36, 148, 214);
    let bokeh_mist = Color32::from_rgb(192, 232, 255);

    // 1. Deep calm smoked-glass base gradient (zero circular spotlight rings or sharp edges)
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.58)),
        alpha_c(indigo_top, sf.a(92)),
        zero,
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.46), sf.uv(1.0, 1.0)),
        zero,
        alpha_c(abyss_bot, sf.a(78)),
    );

    // 2. Three broad, sweeping `/--\` plateau-Gaussian smoked-glass silk swells spanning vx = -580..1360
    // (ZERO sharp C0 centerline creases, ZERO laser stripes, ZERO disconnected endpoints!)
    struct SilkFold {
        y_left: f32,
        y_right: f32,
        amp1: f32,
        amp2: f32,
        freq1: f32,
        freq2: f32,
        speed: f32,
        hp_outer: f32,
        ho_outer: f32,
        hp_inner: f32,
        ho_inner: f32,
        a_outer: u8,
        a_inner: u8,
    }

    let folds = [
        SilkFold {
            y_left: 365.0,
            y_right: 52.0,
            amp1: 84.0,
            amp2: 34.0,
            freq1: 2.30,
            freq2: 4.3,
            speed: 0.21,
            hp_outer: 38.0,
            ho_outer: 168.0,
            hp_inner: 18.0,
            ho_inner: 82.0,
            a_outer: 22,
            a_inner: 22,
        },
        SilkFold {
            y_left: 562.0,
            y_right: 274.0,
            amp1: 76.0,
            amp2: 28.0,
            freq1: 2.02,
            freq2: 3.8,
            speed: 0.17,
            hp_outer: 42.0,
            ho_outer: 176.0,
            hp_inner: 20.0,
            ho_inner: 88.0,
            a_outer: 18,
            a_inner: 17,
        },
        SilkFold {
            y_left: 170.0,
            y_right: -38.0,
            amp1: 56.0,
            amp2: 22.0,
            freq1: 2.70,
            freq2: 5.0,
            speed: 0.25,
            hp_outer: 32.0,
            ho_outer: 142.0,
            hp_inner: 15.0,
            ho_inner: 68.0,
            a_outer: 16,
            a_inner: 15,
        },
    ];

    const FOLD_PTS: usize = 28;
    let mut band_outer = [(Pos2::ZERO, 0.0_f32, 0.0_f32, Color32::TRANSPARENT); FOLD_PTS];
    let mut band_inner = [(Pos2::ZERO, 0.0_f32, 0.0_f32, Color32::TRANSPARENT); FOLD_PTS];
    // Extend virtual-X span past both edges of wide hero banners (e.g. 720x105 Active Theme strip)
    // while keeping standard 780x580 geometry pixel-identical (`half_span_vx == 970.0`).
    let half_span_vx = ((rect.width() * 0.5) / sf.fit_scale.max(0.05) + 320.0).max(970.0);
    let vx_start = 390.0 - half_span_vx;
    let vx_span = half_span_vx * 2.0;

    for (fi, f) in folds.iter().enumerate() {
        let ph1 = hash_range(seed, 11, 0, fi as u64, 0.0, TAU);
        let ph2 = hash_range(seed, 12, 0, fi as u64, 0.0, TAU);
        for i in 0..FOLD_PTS {
            let t_seg = i as f32 / (FOLD_PTS - 1) as f32;
            let vx = vx_start + vx_span * t_seg;
            let u = (vx + 580.0) / 1940.0;
            let base_y = f.y_left + (f.y_right - f.y_left) * u;
            let und = (u * f.freq1 - t * f.speed + ph1).sin() * f.amp1
                + (u * f.freq2 + t * (f.speed * 0.68) + ph2).cos() * f.amp2;
            let pt = sf.center_pt(vx, base_y + und);

            let swell = 0.72 + 0.28 * (u * 3.5 - t * (f.speed * 1.1) + ph1 * 0.8).sin();
            let w_mod = 0.84 + 0.26 * (u * 2.8 + t * (f.speed * 0.75) + ph2).cos();

            band_outer[i] = (
                pt,
                sf.len(f.hp_outer * w_mod),
                sf.len(f.ho_outer * w_mod),
                alpha_c(deep_cobalt, sf.a(((f.a_outer as f32) * swell).round() as u8)),
            );
            band_inner[i] = (
                pt,
                sf.len(f.hp_inner * w_mod),
                sf.len(f.ho_inner * w_mod),
                alpha_c(cyan_steel, sf.a(((f.a_inner as f32) * swell).round() as u8)),
            );
        }
        art_a_plateau_ribbon(canvas, &band_outer);
        art_a_plateau_ribbon(canvas, &band_inner);
    }

    // 3. Twelve subtle out-of-focus ambient bokeh dust motes drifting softly along the silk folds
    for idx in 0..12usize {
        let stream = 140 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.09, 0.16);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.26, 0.28);

        let f_pick = (hash_unit(seed, stream, epoch, 2) * 3.0).floor() as usize;
        let f = &folds[f_pick.min(2)];
        let u0 = hash_range(seed, stream, epoch, 3, 0.24, 0.74);
        let u = u0 + p * 0.07;
        let vx = -580.0 + 1940.0 * u;
        let base_y = f.y_left + (f.y_right - f.y_left) * u;
        let offset_y = hash_range(seed, stream, epoch, 4, -48.0, 48.0) - p * 16.0;
        let pos = sf.center_pt(vx, base_y + offset_y);

        let halo_r = sf.len(hash_range(seed, stream, epoch, 5, 10.0, 21.0));
        if pos.x + halo_r < rect.left()
            || pos.x - halo_r > rect.right()
            || pos.y + halo_r < rect.top()
            || pos.y - halo_r > rect.bottom()
        {
            continue;
        }
        let halo_col = if idx % 2 == 0 { cyan_steel } else { deep_cobalt };
        let halo_a = sf.a((26.0 * life).round().max(1.0) as u8);
        let core_a = sf.a((48.0 * life).round().max(1.0) as u8);
        canvas.push_radial_glow(pos, halo_r, halo_col, halo_a, 10);
        canvas.push_radial_glow(pos, (halo_r * 0.38).max(1.4), bokeh_mist, core_a, 8);
    }
}

// ============================================================================
// 2. JapaneseSakura - Moonlit Kyoto Cherry Bough (100% Connected Tree)
// ============================================================================
fn paint_japanese_sakura_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;

    // 1. Soft Kyoto twilight plum-to-rose atmospheric sky wash
    let sky_top = Color32::from_rgb(36, 18, 48);
    let sky_mid = Color32::from_rgb(70, 32, 66);
    let sky_bot = Color32::from_rgb(104, 46, 82);
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.60)),
        alpha_c(sky_top, sf.a(72)),
        alpha_c(sky_mid, sf.a(84)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.60), sf.uv(1.0, 1.0)),
        alpha_c(sky_mid, sf.a(84)),
        alpha_c(sky_bot, sf.a(76)),
    );

    // 2. Pale full Kyoto moon tucked cleanly at upper-center-right + soft Gaussian lunar mist
    let moon_pos = sf.top_right_pt(468.0, 108.0);
    let moon_r = sf.len(34.0);
    let moon_pulse = 1.0 + 0.045 * organic_wave(t, 0.45, 0.6);
    let moon_blush = Color32::from_rgb(255, 180, 214);
    let moon_ivory = Color32::from_rgb(255, 232, 242);

    canvas.push_radial_glow(moon_pos, moon_r * 3.6 * moon_pulse, moon_blush, sf.a(54), 12);
    canvas.push_radial_glow(moon_pos, moon_r * 1.65, moon_ivory, sf.a(78), 14);
    canvas.push_circle_filled(moon_pos, moon_r, alpha_c(moon_ivory, sf.a(212)), 20);
    // Subtle lunar mare shading tint inside lower-left half
    canvas.push_circle_filled(
        moon_pos + Vec2::new(-moon_r * 0.22, moon_r * 0.16),
        moon_r * 0.52,
        alpha_c(Color32::from_rgb(232, 186, 208), sf.a(34)),
        14,
    );

    // 3. Distant hazy Mount Fuji & Kyoto mountain ridge silhouettes anchored to bottom
    let bot_y = rect.bottom() + 1.0;
    let far_ridge_raw: &[(f32, f32)] = &[
        (-30.0, 526.0),
        (75.0, 512.0),
        (185.0, 524.0),
        (300.0, 502.0),
        (415.0, 514.0),
        (498.0, 492.0),
        (552.0, 456.0),
        (574.0, 455.0),
        (628.0, 494.0),
        (715.0, 506.0),
        (815.0, 496.0),
    ];
    let mut far_pts: Vec<Pos2> = Vec::with_capacity(far_ridge_raw.len());
    for &(vx, vy) in far_ridge_raw {
        far_pts.push(sf.cover_pt(vx, vy, 1.0));
    }
    art_a_mountain_ridge(
        canvas,
        &far_pts,
        bot_y,
        alpha_c(Color32::from_rgb(56, 28, 58), sf.a(148)),
        alpha_c(Color32::from_rgb(30, 16, 36), sf.a(196)),
    );
    // Moonlit snow cap kissing Mount Fuji crown
    let fuji_l = sf.cover_pt(552.0, 456.0, 1.0);
    let fuji_r = sf.cover_pt(574.0, 455.0, 1.0);
    let fuji_sl = sf.cover_pt(532.0, 470.0, 1.0);
    let fuji_sr = sf.cover_pt(595.0, 471.0, 1.0);
    canvas.push_quad(
        fuji_l,
        alpha_c(moon_ivory, sf.a(105)),
        fuji_r,
        alpha_c(moon_ivory, sf.a(95)),
        fuji_sr,
        Color32::TRANSPARENT,
        fuji_sl,
        Color32::TRANSPARENT,
    );

    // Closer soft Kyoto foothill mist ridge
    let near_ridge_raw: &[(f32, f32)] = &[
        (-30.0, 550.0),
        (110.0, 536.0),
        (250.0, 554.0),
        (410.0, 538.0),
        (560.0, 550.0),
        (690.0, 532.0),
        (815.0, 544.0),
    ];
    let mut near_pts: Vec<Pos2> = Vec::with_capacity(near_ridge_raw.len());
    for &(vx, vy) in near_ridge_raw {
        near_pts.push(sf.cover_pt(vx, vy, 1.0));
    }
    art_a_mountain_ridge(
        canvas,
        &near_pts,
        bot_y,
        alpha_c(Color32::from_rgb(38, 19, 42), sf.a(172)),
        alpha_c(Color32::from_rgb(24, 13, 30), sf.a(210)),
    );

    // 4. Connected Hierarchical Parametric Cherry Tree anchored firmly to top-right edge
    let gust_seed = hash_range(seed, 201, 0, 0, 0.0, TAU);
    let gust = 0.65 + 0.35 * organic_wave(t, 0.22, gust_seed);
    let sway_x = organic_wave(t, 0.62, 0.35) * gust;
    let sway_y = organic_wave(t, 0.47, 1.85) * gust;

    let tree_pt = |vx: f32, vy: f32| -> Pos2 {
        let flex = ((808.0 - vx).max(0.0) / 360.0).powf(1.30);
        sf.top_right_pt(vx + sway_x * 9.5 * flex, vy + sway_y * 5.5 * flex)
    };

    #[derive(Clone, Copy)]
    struct BranchSeg {
        p0: Pos2,
        p1: Pos2,
        p2: Pos2,
        w0: f32,
        w1: f32,
        steps: usize,
        rimmed: bool,
    }
    impl BranchSeg {
        #[inline]
        fn eval(&self, u: f32) -> Pos2 {
            quad_bezier(self.p0, self.p1, self.p2, u)
        }
        #[inline]
        fn width_at(&self, u: f32) -> f32 {
            self.w0 + (self.w1 - self.w0) * u
        }
        #[inline]
        fn normal_at(&self, u: f32) -> Vec2 {
            let tan = quad_bezier_tangent(self.p0, self.p1, self.p2, u);
            let l = tan.length();
            if l > 1e-4 {
                Vec2::new(-tan.y / l, tan.x / l)
            } else {
                Vec2::new(0.0, -1.0)
            }
        }
    }

    let mut branches: Vec<BranchSeg> = Vec::with_capacity(17);

    // Index 0: Primary gnarled cherry bough entering cleanly from off right edge
    branches.push(BranchSeg {
        p0: tree_pt(808.0, 172.0),
        p1: tree_pt(642.0, 126.0),
        p2: tree_pt(448.0, 184.0),
        w0: sf.len(24.0),
        w1: sf.len(4.8),
        steps: 12,
        rimmed: true,
    });

    // Helper closure to spawn a strictly parent-rooted child branch at exact attach_t
    let spawn_child = |list: &mut Vec<BranchSeg>,
                       parent_idx: usize,
                       attach_t: f32,
                       ctrl_vx: f32,
                       ctrl_vy: f32,
                       tip_vx: f32,
                       tip_vy: f32,
                       w_ratio: f32,
                       tip_w: f32,
                       steps: usize,
                       rimmed: bool| {
        let parent = list[parent_idx];
        let root = parent.eval(attach_t);
        let w0 = (parent.width_at(attach_t) * w_ratio).max(sf.len(tip_w) + 0.8);
        list.push(BranchSeg {
            p0: root,
            p1: tree_pt(ctrl_vx, ctrl_vy),
            p2: tree_pt(tip_vx, tip_vy),
            w0,
            w1: sf.len(tip_w).max(1.3),
            steps,
            rimmed,
        });
    };

    // Indices 1..=6: Six secondary boughs rooted directly on main bough (index 0)
    // 1: upper-right crown arch
    spawn_child(&mut branches, 0, 0.14, 738.0, 88.0, 672.0, 38.0, 0.68, 2.8, 7, true);
    // 2: graceful lower-right cascading bough
    spawn_child(&mut branches, 0, 0.18, 722.0, 232.0, 636.0, 326.0, 0.68, 3.0, 8, true);
    // 3: upper arch framing the moon cleanly from above-right
    spawn_child(&mut branches, 0, 0.36, 622.0, 74.0, 536.0, 44.0, 0.66, 2.6, 7, true);
    // 4: mid drooping bough beneath the trunk
    spawn_child(&mut branches, 0, 0.46, 602.0, 212.0, 534.0, 276.0, 0.66, 2.6, 7, true);
    // 5: reaching left-upper spray beneath the moon
    spawn_child(&mut branches, 0, 0.72, 496.0, 156.0, 412.0, 146.0, 0.66, 2.4, 6, true);
    // 6: lower-left trailing bough
    spawn_child(&mut branches, 0, 0.76, 492.0, 208.0, 446.0, 250.0, 0.66, 2.4, 6, true);

    // Indices 7..=16: Ten fine twigs rooted strictly on secondary boughs / main bough
    spawn_child(&mut branches, 1, 0.48, 744.0, 66.0, 766.0, 42.0, 0.68, 1.8, 5, true); // 7
    spawn_child(&mut branches, 1, 0.72, 668.0, 44.0, 622.0, 30.0, 0.68, 1.8, 5, true); // 8
    spawn_child(&mut branches, 2, 0.42, 718.0, 278.0, 744.0, 322.0, 0.68, 1.8, 5, true); // 9
    spawn_child(&mut branches, 2, 0.68, 632.0, 304.0, 584.0, 344.0, 0.68, 1.8, 5, true); // 10
    spawn_child(&mut branches, 3, 0.46, 616.0, 54.0, 608.0, 22.0, 0.68, 1.8, 5, true); // 11
    spawn_child(&mut branches, 3, 0.74, 536.0, 54.0, 504.0, 68.0, 0.68, 1.8, 5, true); // 12
    spawn_child(&mut branches, 4, 0.44, 600.0, 240.0, 614.0, 274.0, 0.68, 1.8, 5, true); // 13
    spawn_child(&mut branches, 4, 0.74, 528.0, 266.0, 488.0, 290.0, 0.68, 1.8, 5, true); // 14
    spawn_child(&mut branches, 5, 0.62, 434.0, 134.0, 392.0, 122.0, 0.68, 1.7, 5, true); // 15
    spawn_child(&mut branches, 0, 0.88, 438.0, 188.0, 398.0, 206.0, 0.68, 1.8, 5, true); // 16

    // Paint crisp rich bark ribbons with clear moonlit rose highlight edge along every branch & twig
    let bark_root = alpha_c(Color32::from_rgb(32, 14, 28), sf.a(248));
    let bark_tip = alpha_c(Color32::from_rgb(56, 26, 46), sf.a(242));
    let bark_rim = alpha_c(Color32::from_rgb(192, 118, 156), sf.a(156));

    for b in &branches {
        canvas.push_bezier_ribbon(b.p0, b.p1, b.p2, b.w0, b.w1, bark_root, bark_tip, b.steps);
        if b.rimmed {
            let rim_off = Vec2::new(-b.w0 * 0.14, -b.w0 * 0.24);
            canvas.push_bezier_ribbon(
                b.p0 + rim_off * 0.6,
                b.p1 + rim_off * 0.45,
                b.p2 + rim_off * 0.2,
                (b.w0 * 0.30).max(1.0),
                (b.w1 * 0.32).max(0.75),
                bark_rim,
                alpha_c(Color32::from_rgb(214, 142, 180), sf.a(118)),
                b.steps.min(7),
            );
        }
    }

    // Soft backlit rose canopy halo anchored to key branch clusters
    let halo_anchors: &[(usize, f32, f32)] = &[
        (0, 0.26, 56.0),
        (0, 0.64, 52.0),
        (2, 0.62, 50.0),
        (3, 0.66, 46.0),
        (4, 0.68, 44.0),
    ];
    for &(bi, u, rad) in halo_anchors {
        let p = branches[bi].eval(u);
        canvas.push_radial_glow(p, sf.len(rad), Color32::from_rgb(255, 146, 196), sf.a(30), 10);
    }

    // 5. Thirty Twig-Anchored Lush 5-Petal Notched Sakura Blossoms (ZERO floating flowers!)
    // Tuple: (branch_idx, eval_t, normal_offset_px in -2.5..2.5, radius_px, base_rot, tint)
    let blossom_specs: &[(usize, f32, f32, f32, f32, u8)] = &[
        // Main bough accents
        (0, 0.28, -2.0, 17.5, 0.25, 0),
        (0, 0.56, 2.0, 18.5, 1.10, 1),
        (0, 0.82, -1.5, 16.0, 2.05, 2),
        (0, 0.98, 0.5, 15.0, 0.65, 0),
        // Upper-right crown (sec 1 + twigs 7, 8)
        (1, 0.34, 1.5, 16.5, 1.45, 1),
        (1, 0.64, -2.0, 18.0, 2.40, 0),
        (1, 0.96, 0.5, 16.0, 0.40, 2),
        (7, 0.55, -1.5, 14.0, 1.90, 0),
        (7, 0.96, 1.0, 15.0, 0.80, 1),
        (8, 0.52, 1.5, 14.5, 2.65, 2),
        (8, 0.96, -1.0, 13.5, 1.15, 1),
        // Lower-right cascade (sec 2 + twigs 9, 10)
        (2, 0.30, -2.0, 17.0, 0.50, 2),
        (2, 0.58, 2.0, 18.5, 1.75, 0),
        (2, 0.88, -1.5, 16.5, 2.85, 1),
        (9, 0.56, 1.5, 14.5, 0.95, 1),
        (9, 0.98, -0.5, 15.5, 2.10, 0),
        (10, 0.50, -1.5, 15.0, 1.35, 2),
        (10, 0.96, 1.0, 14.0, 0.30, 0),
        // Upper moon-framing arch (sec 3 + twigs 11, 12)
        (3, 0.36, -1.5, 16.0, 2.20, 0),
        (3, 0.68, 2.0, 17.5, 0.70, 1),
        (3, 0.98, -0.5, 15.5, 1.85, 2),
        (11, 0.72, 1.0, 14.0, 2.55, 1),
        (12, 0.64, -1.5, 14.5, 0.15, 0),
        (12, 0.98, 0.5, 13.5, 1.60, 1),
        // Mid drooping cascade (sec 4 + twigs 13, 14)
        (4, 0.54, 2.0, 17.0, 1.05, 1),
        (4, 0.95, -1.0, 15.5, 2.35, 0),
        (13, 0.88, 1.0, 14.0, 0.55, 2),
        (14, 0.90, -1.0, 14.5, 1.95, 0),
        // Left tips (sec 5, sec 6, twigs 15, 16)
        (5, 0.86, 1.5, 15.5, 2.75, 1),
        (15, 0.92, -0.5, 13.5, 0.85, 0),
        (6, 0.84, 1.5, 15.0, 1.50, 2),
        (16, 0.92, -1.0, 14.0, 2.25, 1),
    ];

    let stamen_col = alpha_c(Color32::from_rgb(255, 234, 162), sf.a(246));
    let out_a = sf.a(248);
    let in_a = sf.a(244);

    for (idx, &(bi, eval_t, n_off, rad_px, base_rot, tint)) in blossom_specs.iter().enumerate() {
        let b = branches[bi];
        let anchor = b.eval(eval_t);
        let nrm = b.normal_at(eval_t);
        let jitter = hash_range(seed, 205, 0, idx as u64, -0.8, 0.8);
        let pos = anchor + nrm * sf.len(n_off + jitter);
        let r = sf.len(rad_px) * hash_range(seed, 206, 0, idx as u64, 0.94, 1.07);
        let rot = base_rot + sway_x * 0.08 + hash_range(seed, 207, 0, idx as u64, -0.18, 0.18);
        let (outer, inner) = match tint {
            0 => (
                alpha_c(Color32::from_rgb(255, 180, 216), out_a),
                alpha_c(Color32::from_rgb(242, 118, 174), in_a),
            ),
            1 => (
                alpha_c(Color32::from_rgb(255, 212, 232), out_a),
                alpha_c(Color32::from_rgb(248, 148, 196), in_a),
            ),
            _ => (
                alpha_c(Color32::from_rgb(255, 156, 204), out_a),
                alpha_c(Color32::from_rgb(228, 96, 156), in_a),
            ),
        };
        art_a_sakura_blossom(canvas, pos, r, rot, outer, inner, stamen_col);
    }

    // 6. Eighteen epoch-driven drifting tumbling sakura petals floating down-left from canopy
    for idx in 0..18usize {
        let stream = 240 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.048, 0.088);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.10, 0.16);
        if life <= 0.01 {
            continue;
        }
        let start_u = hash_range(seed, stream, epoch, 2, 0.44, 1.04);
        let start_v = hash_range(seed, stream, epoch, 3, -0.04, 0.48);
        let drift_u = hash_range(seed, stream, epoch, 4, 0.34, 0.72);
        let drift_v = hash_range(seed, stream, epoch, 5, 0.46, 0.86);
        let flutter_freq = hash_range(seed, stream, epoch, 6, 4.2, 8.2);
        let flutter_phase = hash_range(seed, stream, epoch, 7, 0.0, TAU);

        let u = start_u - drift_u * p + (p * flutter_freq + flutter_phase).sin() * 0.032 + sway_x * 0.014;
        let v = start_v + drift_v * p + (p * flutter_freq * 0.65 + flutter_phase).cos() * 0.018;
        let pos = sf.uv(u, v);

        let len = sf.len(hash_range(seed, stream, epoch, 8, 9.5, 15.5));
        let spin = flutter_phase + p * hash_range(seed, stream, epoch, 9, 5.0, 10.5);
        let tumble = flutter_phase * 0.7 + p * hash_range(seed, stream, epoch, 10, 6.0, 12.0);
        let pa = sf.a((236.0 * life).round() as u8);
        let (tip_rgb, base_rgb) = match idx % 3 {
            0 => (Color32::from_rgb(255, 186, 220), Color32::from_rgb(242, 126, 180)),
            1 => (Color32::from_rgb(255, 218, 236), Color32::from_rgb(248, 158, 202)),
            _ => (Color32::from_rgb(252, 162, 206), Color32::from_rgb(230, 104, 162)),
        };
        art_a_sakura_petal(
            canvas,
            pos,
            len,
            spin,
            tumble,
            alpha_c(tip_rgb, pa),
            alpha_c(base_rgb, pa),
        );
    }
}

// ============================================================================
// 3. KyotoMatcha - Misty Bamboo Grove, Zen Sand Curves & Fireflies
// ============================================================================
fn paint_kyoto_matcha_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;

    // 1. Cedar-mist twilight vertical atmospheric wash
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.62)),
        alpha_c(Color32::from_rgb(13, 24, 19), sf.a(72)),
        alpha_c(Color32::from_rgb(26, 48, 36), sf.a(86)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.62), sf.uv(1.0, 1.0)),
        alpha_c(Color32::from_rgb(26, 48, 36), sf.a(86)),
        alpha_c(Color32::from_rgb(42, 68, 50), sf.a(80)),
    );

    // Whisper-soft crescent moon tucked gently behind misty hills (tapered crescent tips, no orb)
    let moon_c = sf.top_right_pt(492.0, 126.0);
    let moon_r = sf.len(26.0);
    canvas.push_radial_glow(
        moon_c,
        moon_r * 2.5,
        Color32::from_rgb(176, 214, 148),
        sf.a(22),
        14,
    );
    // Tapered organic crescent moon ribbon (thick belly tapering cleanly to razor points at both horns)
    let mut cres_pts = Vec::with_capacity(15);
    for i in 0..=14 {
        let u = i as f32 / 14.0;
        let a = -1.45 + u * 2.90 - 0.35;
        let w = sf.len(6.8) * (u * std::f32::consts::PI).sin().powf(0.85);
        let pos = moon_c + Vec2::new(a.cos(), a.sin()) * moon_r;
        let col = alpha_c(
            Color32::from_rgb(240, 244, 212),
            sf.a((60.0 + 135.0 * (u * std::f32::consts::PI).sin()) as u8),
        );
        cres_pts.push((pos, w.max(0.5), col));
    }
    canvas.push_tapered_polyline(&cres_pts);

    // Distant layered misty Kyoto hills anchored cleanly to bottom
    let bot_y = rect.bottom() + 1.0;
    let far_hills: &[(f32, f32)] = &[
        (-30.0, 505.0),
        (95.0, 468.0),
        (225.0, 492.0),
        (365.0, 452.0),
        (510.0, 482.0),
        (645.0, 448.0),
        (815.0, 476.0),
    ];
    let far_pts: Vec<Pos2> = far_hills.iter().map(|&(x, y)| sf.cover_pt(x, y, 1.0)).collect();
    art_a_mountain_ridge(
        canvas,
        &far_pts,
        bot_y,
        alpha_c(Color32::from_rgb(24, 44, 34), sf.a(142)),
        alpha_c(Color32::from_rgb(14, 26, 20), sf.a(196)),
    );

    let near_hills: &[(f32, f32)] = &[
        (-30.0, 540.0),
        (135.0, 514.0),
        (295.0, 534.0),
        (460.0, 506.0),
        (615.0, 526.0),
        (815.0, 504.0),
    ];
    let near_pts: Vec<Pos2> = near_hills.iter().map(|&(x, y)| sf.cover_pt(x, y, 1.0)).collect();
    art_a_mountain_ridge(
        canvas,
        &near_pts,
        bot_y,
        alpha_c(Color32::from_rgb(19, 34, 26), sf.a(168)),
        alpha_c(Color32::from_rgb(12, 22, 17), sf.a(214)),
    );

    // 2. Subtle raked zen-garden sand curves softly hugging the bottom edge
    let sand_col = Color32::from_rgb(172, 206, 166);
    let zen_center_r = sf.bot_right_pt(650.0, 622.0);
    for i in 0..4usize {
        let rx = sf.len(145.0 + i as f32 * 24.0);
        let ry = sf.len(68.0 + i as f32 * 12.0);
        canvas.push_ellipse_arc(
            zen_center_r,
            rx,
            ry,
            0.0,
            std::f32::consts::PI * 1.06,
            std::f32::consts::PI * 1.94,
            sf.len(1.15).max(0.65),
            alpha_c(sand_col, sf.a((34 - i * 5) as u8)),
            18,
        );
    }
    let zen_center_l = sf.bot_center_pt(275.0, 640.0);
    for i in 0..3usize {
        let rx = sf.len(160.0 + i as f32 * 26.0);
        let ry = sf.len(64.0 + i as f32 * 11.0);
        canvas.push_ellipse_arc(
            zen_center_l,
            rx,
            ry,
            0.0,
            std::f32::consts::PI * 1.12,
            std::f32::consts::PI * 1.88,
            sf.len(1.0).max(0.6),
            alpha_c(sand_col, sf.a((24 - i * 5) as u8)),
            16,
        );
    }

    // 3. Real Bamboo Grove anchored on the right edge (5 depth-layered culms + nodes + leaves)
    let breeze_seed = hash_range(seed, 301, 0, 0, 0.0, TAU);
    let breeze = organic_wave(t, 0.56, breeze_seed);

    // (base_vx, lean_vx, base_w, internodes, depth_0back_1front)
    let culms: &[(f32, f32, f32, usize, f32)] = &[
        (596.0, -14.0, 6.4, 6, 0.25),
        (652.0, 10.0, 8.2, 6, 0.45),
        (748.0, -8.0, 7.6, 6, 0.40),
        (694.0, -18.0, 11.4, 7, 0.85),
        (736.0, 12.0, 12.6, 7, 1.00),
    ];

    for (ci, &(base_vx, lean_vx, base_w, segs, depth)) in culms.iter().enumerate() {
        let c_phase = hash_range(seed, 302, 0, ci as u64, 0.0, TAU);
        let c_sway = (breeze * 0.72 + organic_wave(t, 0.74, c_phase) * 0.28) * (7.5 + depth * 4.5);
        let x_jitter = hash_range(seed, 303, 0, ci as u64, -6.0, 6.0);

        let stalk_rgb = lerp_color32(
            Color32::from_rgb(32, 64, 48),
            Color32::from_rgb(74, 146, 94),
            depth,
        );
        let node_rgb = lerp_color32(
            Color32::from_rgb(108, 162, 114),
            Color32::from_rgb(206, 226, 150),
            depth,
        );
        let leaf_base_rgb = lerp_color32(
            Color32::from_rgb(34, 78, 54),
            Color32::from_rgb(64, 148, 88),
            depth,
        );
        let leaf_tip_rgb = lerp_color32(
            Color32::from_rgb(92, 166, 112),
            Color32::from_rgb(162, 232, 152),
            depth,
        );
        let culm_a = sf.a((128.0 + depth * 102.0).round() as u8);
        let node_a = sf.a((150.0 + depth * 88.0).round() as u8);

        let mut poly_pts: Vec<(Pos2, f32, Color32)> = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let f = i as f32 / segs as f32;
            let vy = 594.0 - f * 612.0;
            let curve = f * f;
            let vx = base_vx + x_jitter + lean_vx * f + c_sway * curve;
            let w = sf.len(base_w * (1.0 - f * 0.34)).max(1.2);
            let shade = lerp_color32(
                alpha_c(stalk_rgb, culm_a),
                alpha_c(leaf_tip_rgb, culm_a),
                f * 0.28,
            );
            poly_pts.push((sf.bot_right_pt(vx, vy), w, shade));
        }
        canvas.push_tapered_polyline(&poly_pts);

        // Pale sunlit highlight edge on foreground culms
        if depth > 0.7 {
            let mut hi_pts: Vec<(Pos2, f32, Color32)> = Vec::with_capacity(segs + 1);
            for &(p, w, _) in &poly_pts {
                hi_pts.push((
                    p + Vec2::new(-w * 0.28, 0.0),
                    (w * 0.22).max(0.7),
                    alpha_c(Color32::from_rgb(174, 234, 164), sf.a(96)),
                ));
            }
            canvas.push_tapered_polyline(&hi_pts);
        }

        // Crisp pale bamboo node rings + node-anchored multi-blade bamboo leaf sprays
        for i in 1..segs {
            let p_curr = poly_pts[i].0;
            let w_curr = poly_pts[i].1;
            let tan = (poly_pts[i + 1].0 - poly_pts[i - 1].0).normalized();
            let perp = Vec2::new(-tan.y, tan.x);

            // Horizontal bamboo node ring protruding slightly past culm edges
            let ring_hw = w_curr * 0.68;
            canvas.push_thick_segment(
                p_curr - perp * ring_hw,
                p_curr + perp * ring_hw,
                sf.len(1.8 + depth * 0.9).max(0.9),
                alpha_c(node_rgb, node_a),
            );

            // Sprout node-anchored leaf sprays on upper & mid nodes
            if i >= 2 && (i + ci) % 2 == 0 {
                let side: f32 = if (i + ci) % 4 == 0 { -1.0 } else { 1.0 };
                let twig_ang = if side < 0.0 {
                    std::f32::consts::PI + 0.38
                } else {
                    -0.38
                } + breeze * 0.06;
                let twig_len = sf.len(18.0 + depth * 14.0);
                let twig_root = p_curr + perp * (side * w_curr * 0.42);
                let twig_tip = twig_root + Vec2::new(twig_ang.cos(), twig_ang.sin()) * twig_len;

                canvas.push_thick_segment(
                    twig_root,
                    twig_tip,
                    sf.len(1.4).max(0.7),
                    alpha_c(stalk_rgb, culm_a),
                );

                // Three pointed lancet bamboo leaf blades radiating directly from the exact twig tip
                let leaf_a = sf.a((135.0 + depth * 92.0).round() as u8);
                let lb_col = alpha_c(leaf_base_rgb, leaf_a);
                let lt_col = alpha_c(leaf_tip_rgb, leaf_a);
                for b_idx in 0..3usize {
                    let spread = (b_idx as f32 - 1.0) * 0.36;
                    let flutter = organic_wave(t, 1.15, c_phase + i as f32 + b_idx as f32) * 0.06;
                    let la = twig_ang + spread + side * 0.12 + flutter;
                    let ldir = Vec2::new(la.cos(), la.sin());
                    let lperp = Vec2::new(-ldir.y, ldir.x);
                    let llen = sf.len((26.0 + depth * 18.0) * if b_idx == 1 { 1.15 } else { 0.88 });
                    let lhw = llen * 0.145;
                    let blade = [
                        (twig_tip, lb_col),
                        (twig_tip + ldir * (llen * 0.34) + lperp * lhw, lb_col),
                        (twig_tip + ldir * llen, lt_col),
                        (twig_tip + ldir * (llen * 0.34) - lperp * lhw, lb_col),
                    ];
                    canvas.push_convex_poly_colored(&blade);
                }
            }
        }
    }

    // 4. Fourteen warm gold-chartreuse fireflies drifting lazily through the grove (epoch_life)
    let ff_glow = Color32::from_rgb(218, 224, 114);
    let ff_core = Color32::from_rgb(252, 248, 196);
    for idx in 0..14usize {
        let stream = 340 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.055, 0.105);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.18, 0.22);
        if life <= 0.01 {
            continue;
        }
        let u0 = hash_range(seed, stream, epoch, 2, 0.16, 0.96);
        let v0 = hash_range(seed, stream, epoch, 3, 0.20, 0.90);
        let du = hash_range(seed, stream, epoch, 4, -0.16, 0.14);
        let dv = hash_range(seed, stream, epoch, 5, -0.24, -0.06);
        let ph = hash_range(seed, stream, epoch, 6, 0.0, TAU);
        let u = u0 + du * p + (p * 5.2 + ph).sin() * 0.024;
        let v = v0 + dv * p + (p * 3.8 + ph).cos() * 0.018;
        let pos = sf.uv(u, v);

        let pulse = 0.54 + 0.46 * (t * hash_range(seed, stream, epoch, 7, 1.8, 3.4) + ph).sin();
        let halo_r = sf.len(hash_range(seed, stream, epoch, 8, 9.0, 15.0)) * (0.75 + 0.25 * pulse);
        let core_r = sf.len(hash_range(seed, stream, epoch, 9, 1.7, 2.7));
        canvas.push_radial_glow(
            pos,
            halo_r,
            ff_glow,
            sf.a((112.0 * life * pulse).round() as u8),
            8,
        );
        canvas.push_circle_filled(
            pos,
            core_r.max(0.9),
            alpha_c(ff_core, sf.a((236.0 * life * (0.55 + 0.45 * pulse)).round() as u8)),
            7,
        );
    }
}

// ============================================================================
// 4. CrimsonTorii - Grounded Shoreline Myojin Torii Gate, Lantern & Embers
// ============================================================================
fn paint_crimson_torii_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    // Grounded shoreline waterline pinned smoothly in bot_right_pt space (always ~90% down!)
    let water_y = sf.bot_right_pt(626.0, 524.0).y;

    // 1. Twilight shrine sky wash + mirrored dark water band below shoreline
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), water_y)),
        alpha_c(Color32::from_rgb(24, 13, 20), sf.a(72)),
        alpha_c(Color32::from_rgb(68, 24, 30), sf.a(96)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), water_y), rect.right_bottom()),
        alpha_c(Color32::from_rgb(28, 12, 16), sf.a(196)),
        alpha_c(Color32::from_rgb(14, 8, 12), sf.a(228)),
    );

    // Warm sacred dusk bloom rising behind the Torii gate
    let dusk_c = sf.bot_right_pt(626.0, 444.0);
    canvas.push_radial_glow(
        dusk_c,
        sf.len(185.0),
        Color32::from_rgb(232, 74, 58),
        sf.a(46),
        14,
    );

    // Distant misty sacred hills anchored cleanly along the shoreline
    let far_hills: &[(f32, f32)] = &[
        (-30.0, 502.0),
        (110.0, 466.0),
        (255.0, 492.0),
        (405.0, 460.0),
        (555.0, 488.0),
        (690.0, 456.0),
        (815.0, 474.0),
    ];
    let far_pts: Vec<Pos2> = far_hills.iter().map(|&(x, y)| sf.cover_pt(x, y, 1.0)).collect();
    art_a_mountain_ridge(
        canvas,
        &far_pts,
        water_y + 1.0,
        alpha_c(Color32::from_rgb(44, 18, 24), sf.a(152)),
        alpha_c(Color32::from_rgb(24, 11, 15), sf.a(198)),
    );

    // Grounded stone shoreline embankment beneath the Torii gate
    let bank_pts = [
        sf.bot_right_pt(472.0, 526.0),
        sf.bot_right_pt(532.0, 518.0),
        sf.bot_right_pt(626.0, 521.0),
        sf.bot_right_pt(732.0, 515.0),
        sf.bot_right_pt(794.0, 520.0),
    ];
    art_a_mountain_ridge(
        canvas,
        &bank_pts,
        sf.bot_right_pt(626.0, 536.0).y,
        alpha_c(Color32::from_rgb(36, 20, 24), sf.a(218)),
        alpha_c(Color32::from_rgb(18, 10, 14), sf.a(236)),
    );

    // 2. Inverted translucent water reflections of Torii pillars & ripples below shoreline
    let vermilion = Color32::from_rgb(224, 58, 52);
    let vermilion_hi = Color32::from_rgb(255, 116, 92);
    let lacquer = Color32::from_rgb(24, 14, 18);
    let gold_accent = Color32::from_rgb(244, 198, 118);

    let ripple_wave = organic_wave(t, 1.35, hash_range(seed, 401, 0, 0, 0.0, TAU));
    for &px in &[556.0_f32, 696.0_f32] {
        for r_i in 0..5usize {
            let fy = 532.0 + r_i as f32 * 9.5;
            let wobble = (t * 2.1 + r_i as f32 * 1.4 + px * 0.02).sin() * (2.5 + r_i as f32 * 1.1);
            let hw = sf.len(7.5 + r_i as f32 * 1.8);
            let c = sf.bot_right_pt(px + wobble, fy);
            let ra = sf.a((88 - r_i * 14) as u8);
            let rw = sf.len(3.4).max(1.1);
            let rcol = alpha_c(vermilion, ra);
            canvas.push_thick_segment_gradient(c - Vec2::new(hw, 0.0), zero, c, rcol, rw, rw);
            canvas.push_thick_segment_gradient(c, rcol, c + Vec2::new(hw, 0.0), zero, rw, rw);
        }
    }
    // Subtle shimmering shoreline mist line
    canvas.push_thick_segment_gradient(
        sf.bot_right_pt(430.0, 527.0),
        zero,
        sf.bot_right_pt(780.0, 527.0),
        alpha_c(Color32::from_rgb(242, 134, 108), sf.a(44)),
        sf.len(1.4).max(0.7),
        sf.len(1.4).max(0.7),
    );

    // 3. Authentic Myojin-style Vermilion Torii Gate (rooted firmly into stone embankment!)
    let v_body = alpha_c(vermilion, sf.a(234));
    let v_dark = alpha_c(Color32::from_rgb(162, 34, 34), sf.a(236));
    let v_rim = alpha_c(vermilion_hi, sf.a(140));
    let lac_col = alpha_c(lacquer, sf.a(244));

    // Left & right inward-angled tapered vermilion pillars (hashira)
    let lp_bot = sf.bot_right_pt(554.0, 527.0);
    let lp_top = sf.bot_right_pt(565.0, 294.0);
    let rp_bot = sf.bot_right_pt(698.0, 527.0);
    let rp_top = sf.bot_right_pt(687.0, 294.0);

    canvas.push_thick_segment_gradient(lp_bot, v_dark, lp_top, v_body, sf.len(16.0), sf.len(12.8));
    canvas.push_thick_segment_gradient(rp_bot, v_dark, rp_top, v_body, sf.len(16.0), sf.len(12.8));

    // Warm inner sunlit edge highlight on both pillars
    canvas.push_thick_segment_gradient(
        lp_bot + Vec2::new(sf.len(4.6), 0.0),
        zero,
        lp_top + Vec2::new(sf.len(3.6), 0.0),
        v_rim,
        sf.len(2.4).max(0.8),
        sf.len(2.0).max(0.8),
    );
    canvas.push_thick_segment_gradient(
        rp_bot - Vec2::new(sf.len(4.6), 0.0),
        zero,
        rp_top - Vec2::new(sf.len(3.6), 0.0),
        v_rim,
        sf.len(2.4).max(0.8),
        sf.len(2.0).max(0.8),
    );

    // Dark-lacquer pillar base plinths (nemaki) grounding pillars solidly into the shoreline
    canvas.push_thick_segment(
        sf.bot_right_pt(553.0, 530.0),
        sf.bot_right_pt(556.0, 494.0),
        sf.len(20.0),
        lac_col,
    );
    canvas.push_thick_segment(
        sf.bot_right_pt(699.0, 530.0),
        sf.bot_right_pt(696.0, 494.0),
        sf.len(20.0),
        lac_col,
    );
    // Dark daiwa collars at pillar tops
    canvas.push_thick_segment(
        sf.bot_right_pt(556.0, 303.0),
        sf.bot_right_pt(574.0, 303.0),
        sf.len(5.0).max(1.5),
        lac_col,
    );
    canvas.push_thick_segment(
        sf.bot_right_pt(678.0, 303.0),
        sf.bot_right_pt(696.0, 303.0),
        sf.len(5.0).max(1.5),
        lac_col,
    );

    // Secondary tie beam (nuki) + tapered dark-lacquer wedges (kusabi)
    canvas.push_thick_segment(
        sf.bot_right_pt(524.0, 340.0),
        sf.bot_right_pt(728.0, 340.0),
        sf.len(11.5),
        v_body,
    );
    canvas.push_thick_segment(
        sf.bot_right_pt(532.0, 336.0),
        sf.bot_right_pt(720.0, 336.0),
        sf.len(2.2).max(0.8),
        v_rim,
    );
    for &kx in &[563.0_f32, 689.0_f32] {
        canvas.push_thick_segment(
            sf.bot_right_pt(kx - 11.0, 340.0),
            sf.bot_right_pt(kx + 11.0, 340.0),
            sf.len(4.5).max(1.4),
            lac_col,
        );
    }

    // Central shrine tablet (gakuzuka) between kasagi and nuki
    let plaque_rect = Rect::from_min_max(
        sf.bot_right_pt(614.0, 298.0),
        sf.bot_right_pt(638.0, 338.0),
    );
    canvas.push_rect_filled(plaque_rect, lac_col);
    canvas.push_rect_filled(
        plaque_rect.shrink(sf.len(2.4).max(0.7)),
        alpha_c(Color32::from_rgb(48, 22, 24), sf.a(236)),
    );
    // Gold calligraphy accent lines inside tablet
    canvas.push_thick_segment(
        sf.bot_right_pt(626.0, 306.0),
        sf.bot_right_pt(626.0, 330.0),
        sf.len(2.0).max(0.8),
        alpha_c(gold_accent, sf.a(205)),
    );
    canvas.push_thick_segment(
        sf.bot_right_pt(620.0, 314.0),
        sf.bot_right_pt(632.0, 314.0),
        sf.len(1.8).max(0.7),
        alpha_c(gold_accent, sf.a(190)),
    );

    // Curved upward-sweeping top lintel (kasagi) + authentic black lacquer cap (shimaki)
    canvas.push_bezier_ribbon(
        sf.bot_right_pt(502.0, 274.0),
        sf.bot_right_pt(626.0, 308.0),
        sf.bot_right_pt(750.0, 274.0),
        sf.len(13.5),
        sf.len(13.5),
        v_body,
        v_body,
        14,
    );
    canvas.push_bezier_ribbon(
        sf.bot_right_pt(496.0, 266.0),
        sf.bot_right_pt(626.0, 299.0),
        sf.bot_right_pt(756.0, 266.0),
        sf.len(8.4),
        sf.len(8.4),
        lac_col,
        lac_col,
        14,
    );
    // Subtle sunlit vermilion rim along the sweeping crest
    canvas.push_bezier_ribbon(
        sf.bot_right_pt(504.0, 262.0),
        sf.bot_right_pt(626.0, 294.0),
        sf.bot_right_pt(748.0, 262.0),
        sf.len(1.6).max(0.6),
        sf.len(1.6).max(0.6),
        alpha_c(Color32::from_rgb(255, 168, 128), sf.a(96)),
        alpha_c(Color32::from_rgb(255, 168, 128), sf.a(96)),
        12,
    );

    // 4. Warm glowing hanging shrine paper lantern (chochin) swaying smoothly under nuki beam
    let sway = organic_wave(t, 0.78, hash_range(seed, 402, 0, 0, 0.0, TAU)) * 5.2;
    let cord_top = sf.bot_right_pt(626.0, 345.0);
    let lantern_c = sf.bot_right_pt(626.0 + sway, 382.0);
    let lantern_pulse = 0.88 + 0.12 * organic_wave(t, 1.9, 0.8);

    canvas.push_thick_segment(
        cord_top,
        lantern_c - Vec2::new(0.0, sf.len(14.0)),
        sf.len(1.3).max(0.65),
        lac_col,
    );
    canvas.push_radial_glow(
        lantern_c,
        sf.len(68.0) * lantern_pulse,
        Color32::from_rgb(255, 164, 82),
        sf.a((92.0 * lantern_pulse).round() as u8),
        12,
    );
    canvas.push_circle_filled(
        lantern_c,
        sf.len(12.5),
        alpha_c(Color32::from_rgb(255, 142, 74), sf.a(236)),
        14,
    );
    canvas.push_circle_filled(
        lantern_c,
        sf.len(8.2),
        alpha_c(Color32::from_rgb(255, 224, 152), sf.a(214)),
        12,
    );
    // Lantern black top/bottom caps & subtle paper ribs
    canvas.push_thick_segment(
        lantern_c + Vec2::new(-sf.len(6.5), -sf.len(12.0)),
        lantern_c + Vec2::new(sf.len(6.5), -sf.len(12.0)),
        sf.len(2.8).max(1.0),
        lac_col,
    );
    canvas.push_thick_segment(
        lantern_c + Vec2::new(-sf.len(6.0), sf.len(12.0)),
        lantern_c + Vec2::new(sf.len(6.0), sf.len(12.0)),
        sf.len(2.8).max(1.0),
        lac_col,
    );
    for &dy in &[-4.5_f32, 0.0, 4.5] {
        canvas.push_thick_segment(
            lantern_c + Vec2::new(-sf.len(11.0), sf.len(dy)),
            lantern_c + Vec2::new(sf.len(11.0), sf.len(dy)),
            sf.len(0.85).max(0.5),
            alpha_c(Color32::from_rgb(138, 32, 24), sf.a(115)),
        );
    }

    // Warm lantern shimmer reflection on water directly beneath the gate
    for r_i in 0..4usize {
        let rw = sf.len(14.0 - r_i as f32 * 2.2);
        let rc = sf.bot_right_pt(
            626.0 + sway * 0.7 + ripple_wave * (3.0 + r_i as f32 * 1.8),
            536.0 + r_i as f32 * 10.5,
        );
        canvas.push_thick_segment(
            rc - Vec2::new(rw, 0.0),
            rc + Vec2::new(rw, 0.0),
            sf.len(2.4).max(0.9),
            alpha_c(gold_accent, sf.a((98 - r_i * 18) as u8)),
        );
    }

    // 5. Four faint drifting shrine incense wisps + 16 rising epoch_life shrine embers
    for w_idx in 0..4usize {
        let stream = 420 + w_idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.045, 0.075);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.20, 0.28);
        if life <= 0.01 {
            continue;
        }
        let base_x = hash_range(seed, stream, epoch, 2, 535.0, 725.0);
        let base_y = 516.0 - p * 165.0;
        let curl = hash_range(seed, stream, epoch, 3, 14.0, 28.0);
        let wa = sf.a((34.0 * life).round() as u8);
        let wcol = alpha_c(Color32::from_rgb(245, 194, 178), wa);
        canvas.push_bezier_ribbon(
            sf.bot_right_pt(base_x, base_y + 42.0),
            sf.bot_right_pt(base_x + curl * (p * 5.0).sin(), base_y + 18.0),
            sf.bot_right_pt(base_x - curl * 0.7 * (p * 5.0).cos(), base_y - 16.0),
            sf.len(5.0),
            sf.len(1.8),
            zero,
            wcol,
            6,
        );
    }

    for idx in 0..16usize {
        let stream = 440 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.072, 0.135);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.14, 0.24);
        if life <= 0.01 {
            continue;
        }
        let u0 = hash_range(seed, stream, epoch, 2, 0.34, 0.98);
        let v0 = hash_range(seed, stream, epoch, 3, 0.62, 0.98);
        let drift_u = hash_range(seed, stream, epoch, 4, -0.10, 0.08);
        let rise_v = hash_range(seed, stream, epoch, 5, 0.38, 0.74);
        let ph = hash_range(seed, stream, epoch, 6, 0.0, TAU);
        let u = u0 + drift_u * p + (p * 5.8 + ph).sin() * 0.018;
        let v = v0 - rise_v * p;
        let pos = sf.uv(u, v);

        let r = sf.len(hash_range(seed, stream, epoch, 7, 1.5, 2.8));
        let col = if idx % 3 == 0 {
            gold_accent
        } else {
            Color32::from_rgb(255, 122, 84)
        };
        canvas.push_radial_glow(pos, r * 3.8, col, sf.a((84.0 * life).round() as u8), 8);
        canvas.push_circle_filled(
            pos,
            r.max(0.85),
            alpha_c(Color32::from_rgb(255, 232, 186), sf.a((230.0 * life).round() as u8)),
            6,
        );
    }
}

// ============================================================================
// 5. NeoTokyoNeon - Rainy Cyberpunk Tokyo Outward-Radiating Mega-City Vista
// ============================================================================
// ============================================================================
// 6. NordicAurora - Polar Starfield, Folding Aurora Curtains & Arctic Fjords
// ============================================================================
// ============================================================================
// 7. SunsetVapor - Chord-Sliced Coral-Gold Sun, Palms & Shimmering Bay
// ============================================================================
fn paint_sunset_vapor_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    // Unified horizon line in bot_center_pt space (~68.6% down across every aspect ratio!)
    let horizon_vy = 398.0_f32;
    let horizon_y = sf.bot_center_pt(390.0, horizon_vy).y;

    // 1. Lush dusk twilight sky wash + dark violet bay below horizon
    let mid_sky_y = rect.top() + (horizon_y - rect.top()) * 0.56;
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), mid_sky_y)),
        alpha_c(Color32::from_rgb(30, 15, 48), sf.a(86)),
        alpha_c(Color32::from_rgb(92, 34, 74), sf.a(106)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), mid_sky_y), Pos2::new(rect.right(), horizon_y)),
        alpha_c(Color32::from_rgb(92, 34, 74), sf.a(106)),
        alpha_c(Color32::from_rgb(186, 82, 92), sf.a(118)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), horizon_y), rect.right_bottom()),
        alpha_c(Color32::from_rgb(28, 15, 42), sf.a(206)),
        alpha_c(Color32::from_rgb(14, 9, 26), sf.a(236)),
    );

    // 2. Crisp Chord-Sliced Coral-Gold Setting Sun (ZERO dark-bar overpaint!)
    let sun_vx = 512.0_f32;
    let sun_vy = 326.0_f32;
    let sun_c = sf.bot_center_pt(sun_vx, sun_vy);
    let sun_r = sf.len(92.0);
    let sun_pulse = 1.0 + 0.035 * organic_wave(t, 0.42, hash_range(seed, 701, 0, 0, 0.0, TAU));

    canvas.push_radial_glow(
        sun_c,
        sun_r * 2.55 * sun_pulse,
        Color32::from_rgb(255, 134, 96),
        sf.a(66),
        16,
    );
    canvas.push_radial_glow(
        sun_c,
        sun_r * 1.48,
        Color32::from_rgb(255, 206, 118),
        sf.a(58),
        14,
    );

    let sun_top = Color32::from_rgb(255, 232, 134);
    let sun_mid = Color32::from_rgb(255, 154, 96);
    let sun_bot = Color32::from_rgb(248, 86, 136);
    let sun_a = sf.a(236);

    // Normalized vertical slices inside [-1..+0.78] (waterline clips cleanly at horizon!)
    let slices: &[(f32, f32)] = &[
        (-1.00, 0.04),
        (0.11, 0.24),
        (0.30, 0.41),
        (0.47, 0.56),
        (0.62, 0.69),
        (0.74, 0.78),
    ];
    for &(f0, f1) in slices {
        let y0 = sun_c.y + f0 * sun_r;
        let y1 = (sun_c.y + f1 * sun_r).min(horizon_y);
        if y1 <= y0 + 0.3 {
            continue;
        }
        let u0 = (f0 + 1.0) * 0.5;
        let u1 = (f1 + 1.0) * 0.5;
        let sample_sun = |u: f32| -> Color32 {
            let rgb = if u < 0.5 {
                lerp_color32(sun_top, sun_mid, u * 2.0)
            } else {
                lerp_color32(sun_mid, sun_bot, (u - 0.5) * 2.0)
            };
            alpha_c(rgb, sun_a)
        };
        canvas.push_sliced_circle_band(sun_c, sun_r, y0, y1, sample_sun(u0), sample_sun(u1));
    }

    // 3. Layered coastal mountain silhouettes anchored cleanly along the horizon
    let coast_far: &[(f32, f32)] = &[
        (-220.0, 364.0),
        (-95.0, 336.0),
        (35.0, 368.0),
        (165.0, 344.0),
        (295.0, 376.0),
        (415.0, 392.0),
        (612.0, 390.0),
        (710.0, 356.0),
        (845.0, 340.0),
        (1020.0, 364.0),
    ];
    let cf_pts: Vec<Pos2> = coast_far.iter().map(|&(x, y)| sf.bot_center_pt(x, y)).collect();
    art_a_mountain_ridge(
        canvas,
        &cf_pts,
        horizon_y + 1.0,
        alpha_c(Color32::from_rgb(56, 24, 62), sf.a(194)),
        alpha_c(Color32::from_rgb(32, 16, 44), sf.a(228)),
    );

    let coast_near: &[(f32, f32)] = &[
        (-220.0, 376.0),
        (-60.0, 362.0),
        (90.0, 384.0),
        (240.0, 372.0),
        (360.0, 396.0),
        (648.0, 396.0),
        (760.0, 370.0),
        (910.0, 362.0),
        (1020.0, 378.0),
    ];
    let cn_pts: Vec<Pos2> = coast_near.iter().map(|&(x, y)| sf.bot_center_pt(x, y)).collect();
    art_a_mountain_ridge(
        canvas,
        &cn_pts,
        horizon_y + 1.0,
        alpha_c(Color32::from_rgb(30, 14, 42), sf.a(226)),
        alpha_c(Color32::from_rgb(18, 10, 30), sf.a(244)),
    );

    // 4. Shimmering golden-peach horizontal sun-path water reflections across the bay
    let wave_seed = hash_range(seed, 702, 0, 0, 0.0, TAU);
    for i in 0..14usize {
        let f = i as f32 / 13.0;
        let ry = horizon_vy + 6.0 + f * f * 162.0;
        let half_span = (82.0 * (1.0 - f * 0.58) + (i as f32 * 1.9 + t * 1.7).sin() * 8.0).max(16.0);
        let shift = organic_wave(t, 1.05 + f * 0.5, wave_seed + i as f32 * 0.7) * (4.0 + f * 10.0);
        let col_rgb = lerp_color32(sun_top, sun_bot, f * 0.82);
        let a = sf.a((176.0 * (1.0 - f * 0.52)).round() as u8);
        let p_c = sf.bot_center_pt(sun_vx + shift, ry);
        let hw = sf.len(half_span);
        canvas.push_thick_segment_gradient(
            p_c - Vec2::new(hw, 0.0),
            zero,
            p_c,
            alpha_c(col_rgb, a),
            sf.len(2.4 + f * 2.2).max(1.0),
            sf.len(2.8 + f * 2.4).max(1.1),
        );
        canvas.push_thick_segment_gradient(
            p_c,
            alpha_c(col_rgb, a),
            p_c + Vec2::new(hw, 0.0),
            zero,
            sf.len(2.8 + f * 2.4).max(1.1),
            sf.len(2.4 + f * 2.2).max(1.0),
        );
    }

    // Fourteen sparkling epoch_life sunlit wave glints dancing across the bay
    for idx in 0..14usize {
        let stream = 730 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.09, 0.18);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.22, 0.26);
        if life <= 0.01 {
            continue;
        }
        let depth = hash_range(seed, stream, epoch, 2, 0.06, 0.94);
        let spread = hash_range(seed, stream, epoch, 3, -110.0, 110.0) * (0.45 + 0.55 * depth);
        let drift = hash_range(seed, stream, epoch, 4, -22.0, 22.0) * p;
        let gp = sf.bot_center_pt(sun_vx + spread + drift, horizon_vy + 10.0 + depth * 158.0);
        let gw = sf.len(hash_range(seed, stream, epoch, 5, 6.0, 14.0));
        let ga = sf.a((214.0 * life).round() as u8);
        canvas.push_thick_segment(
            gp - Vec2::new(gw, 0.0),
            gp + Vec2::new(gw, 0.0),
            sf.len(1.8).max(0.85),
            alpha_c(Color32::from_rgb(255, 232, 168), ga),
        );
    }

    // 5. Two delicate curved palm tree silhouettes anchored firmly to bottom-right shoreline
    let palm_sway = organic_wave(t, 0.65, hash_range(seed, 710, 0, 0, 0.0, TAU));
    let palm_col = alpha_c(Color32::from_rgb(19, 10, 28), sf.a(240));
    let palm_rim = alpha_c(Color32::from_rgb(255, 134, 98), sf.a(115));

    // (base_x, ctrl_x, ctrl_y, crown_x, crown_y, w0, w1, frond_scale)
    let palms: &[(f32, f32, f32, f32, f32, f32, f32, f32)] = &[
        (764.0, 728.0, 444.0, 668.0, 324.0, 13.5, 4.4, 1.0),
        (794.0, 770.0, 492.0, 736.0, 404.0, 10.5, 3.6, 0.76),
    ];

    for (pi, &(bx, cx, cy, tx, ty, w0, w1, fscale)) in palms.iter().enumerate() {
        let sw = palm_sway * (6.5 * fscale);
        let p0 = sf.bot_right_pt(bx, 588.0);
        let p1 = sf.bot_right_pt(cx + sw * 0.45, cy);
        let crown = sf.bot_right_pt(tx + sw, ty + sw * 0.25);

        canvas.push_bezier_ribbon(p0, p1, crown, sf.len(w0), sf.len(w1), palm_col, palm_col, 10);
        canvas.push_bezier_ribbon(
            p0 - Vec2::new(sf.len(w0 * 0.34), 0.0),
            p1 - Vec2::new(sf.len(w0 * 0.24), 0.0),
            crown - Vec2::new(sf.len(w1 * 0.30), 0.0),
            sf.len(2.2).max(0.75),
            sf.len(1.1).max(0.55),
            zero,
            palm_rim,
            8,
        );

        // Seven drooping graceful palm fronds rooted directly at exact `crown`!
        let frond_specs: &[(f32, f32, f32, f32)] = &[
            (-58.0, -34.0, -96.0, 12.0),
            (-42.0, -52.0, -76.0, -30.0),
            (-14.0, -56.0, -34.0, -48.0),
            (22.0, -52.0, 48.0, -38.0),
            (48.0, -36.0, 82.0, 4.0),
            (54.0, -10.0, 78.0, 38.0),
            (-48.0, -4.0, -80.0, 44.0),
        ];
        for (fi, &(fcx, fcy, ftx, fty)) in frond_specs.iter().enumerate() {
            let flutter = organic_wave(t, 0.95, pi as f32 * 2.1 + fi as f32 * 0.9) * 3.8 * fscale;
            let f_ctrl = crown + Vec2::new(sf.len(fcx * fscale), sf.len(fcy * fscale));
            let f_tip = crown
                + Vec2::new(
                    sf.len(ftx * fscale + flutter),
                    sf.len(fty * fscale + flutter.abs() * 0.5),
                );
            canvas.push_bezier_ribbon(
                crown,
                f_ctrl,
                f_tip,
                sf.len(5.8 * fscale).max(1.5),
                sf.len(0.9).max(0.55),
                palm_col,
                palm_col,
                6,
            );
        }
    }
}

// ============================================================================
// 8. ObsidianGold - Art-Deco Architectural Fan-Bursts, Sheen & Diamond Dust
// ============================================================================
fn paint_obsidian_gold_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let gold_bright = Color32::from_rgb(248, 214, 122);
    let gold_mid = Color32::from_rgb(206, 162, 74);
    let gold_deep = Color32::from_rgb(138, 102, 42);
    let ivory_spark = Color32::from_rgb(255, 246, 214);

    // 1. Matte carbon-black surface + slow-drifting diagonal brushed-champagne metallic sheen
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(18, 17, 20), sf.a(72)),
        alpha_c(Color32::from_rgb(28, 23, 16), sf.a(86)),
    );

    let sheen_shift = organic_wave(t, 0.22, hash_range(seed, 801, 0, 0, 0.0, TAU)) * 0.14;
    let s_p0 = sf.uv(0.28 + sheen_shift, -0.05);
    let s_p1 = sf.uv(0.86 + sheen_shift, 1.05);
    let s_mid = Pos2::new((s_p0.x + s_p1.x) * 0.5, (s_p0.y + s_p1.y) * 0.5);
    let sheen_spine = [
        (s_p0, sf.len(78.0), alpha_c(gold_mid, sf.a(14))),
        (s_mid, sf.len(96.0), alpha_c(gold_bright, sf.a(26))),
        (s_p1, sf.len(78.0), alpha_c(gold_deep, sf.a(12))),
    ];
    art_a_feathered_ribbon(canvas, &sheen_spine);

    // 2. Crisp Stepped Art-Deco Corner Fan-Bursts anchored symmetrically top-right & bottom-right
    let tr_origin = sf.top_right_pt(760.0, 20.0);
    let br_origin = sf.bot_right_pt(760.0, 560.0);
    let gold_breathe = 0.84 + 0.16 * organic_wave(t, 0.48, 0.7);

    let deco_fans: &[(Pos2, f32, f32)] = &[
        (tr_origin, FRAC_PI_2, std::f32::consts::PI),
        (br_origin, std::f32::consts::PI, std::f32::consts::PI * 1.5),
    ];

    for (fi, &(origin, a_start, a_end)) in deco_fans.iter().enumerate() {
        // Concentric champagne-gold Deco arcs
        let arc_specs: &[(f32, f32, Color32, u8)] = &[
            (58.0, 1.6, gold_bright, 128),
            (66.0, 0.9, gold_mid, 78),
            (116.0, 1.35, gold_bright, 108),
            (124.0, 0.85, gold_deep, 64),
            (178.0, 1.15, gold_mid, 82),
        ];
        for &(rad, w, col, base_a) in arc_specs {
            let r = sf.len(rad);
            canvas.push_ellipse_arc(
                origin,
                r,
                r,
                0.0,
                a_start,
                a_end,
                sf.len(w).max(0.65),
                alpha_c(col, sf.a(((base_a as f32) * gold_breathe).round() as u8)),
                18,
            );
        }

        // Eleven radial Art-Deco sunray spears alternating tall champagne & bronze needles
        let rays = 11usize;
        for i in 0..rays {
            let frac = i as f32 / (rays - 1) as f32;
            let ang = a_start + (a_end - a_start) * frac;
            let dir = Vec2::new(ang.cos(), ang.sin());
            let major = i % 2 == 0;
            let r0 = sf.len(if major { 26.0 } else { 66.0 });
            let r1 = sf.len(if major { 216.0 } else { 152.0 });
            let col = if major { gold_bright } else { gold_mid };
            let a = sf.a(((if major { 126.0 } else { 78.0 }) * gold_breathe).round() as u8);
            canvas.push_thick_segment_gradient(
                origin + dir * r0,
                alpha_c(col, a),
                origin + dir * r1,
                zero,
                sf.len(if major { 1.8 } else { 1.1 }).max(0.65),
                sf.len(0.6).max(0.45),
            );
        }

        // Inner Deco stepped jewel medallion at corner pivot
        let pivot_r = sf.len(20.0);
        let d_ang = (a_start + a_end) * 0.5;
        let d_dir = Vec2::new(d_ang.cos(), d_ang.sin());
        let jewel_c = origin + d_dir * sf.len(116.0);
        let jr = sf.len(9.5);
        let perp = Vec2::new(-d_dir.y, d_dir.x);
        let diamond = [
            jewel_c + d_dir * jr,
            jewel_c + perp * (jr * 0.62),
            jewel_c - d_dir * jr,
            jewel_c - perp * (jr * 0.62),
        ];
        canvas.push_convex_poly_solid(
            &diamond,
            alpha_c(gold_bright, sf.a((145.0 * gold_breathe).round() as u8)),
        );
        canvas.push_circle_filled(
            origin,
            pivot_r * 0.42,
            alpha_c(gold_mid, sf.a(92)),
            10,
        );
        if fi == 0 {
            // Subtle stepped Deco hairline cornice along top-right edge
            canvas.push_thick_segment_gradient(
                sf.top_right_pt(740.0, 20.0),
                alpha_c(gold_bright, sf.a(110)),
                sf.top_right_pt(460.0, 20.0),
                zero,
                sf.len(1.15).max(0.65),
                sf.len(0.7).max(0.5),
            );
        } else {
            canvas.push_thick_segment_gradient(
                sf.bot_right_pt(740.0, 560.0),
                alpha_c(gold_bright, sf.a(110)),
                sf.bot_right_pt(460.0, 560.0),
                zero,
                sf.len(1.15).max(0.65),
                sf.len(0.7).max(0.5),
            );
        }
    }

    // Vertical double Art-Deco pinstripe linking the top-right and bottom-right fans
    let line_top = sf.top_right_pt(760.0, 78.0);
    let line_bot = sf.bot_right_pt(760.0, 502.0);
    canvas.push_thick_segment(
        line_top,
        line_bot,
        sf.len(1.3).max(0.7),
        alpha_c(gold_mid, sf.a(96)),
    );
    canvas.push_thick_segment(
        sf.top_right_pt(748.0, 146.0),
        sf.bot_right_pt(748.0, 434.0),
        sf.len(0.85).max(0.55),
        alpha_c(gold_deep, sf.a(72)),
    );

    // Center-right nested Art-Deco geometric diamond filigree frame
    let mid_d = sf.right_pt(720.0, 290.0);
    for &(rx, ry, a) in &[(22.0_f32, 46.0_f32, 92u8), (13.0_f32, 28.0_f32, 128u8)] {
        let top = mid_d - Vec2::new(0.0, sf.len(ry));
        let bot = mid_d + Vec2::new(0.0, sf.len(ry));
        let lft = mid_d - Vec2::new(sf.len(rx), 0.0);
        let rgt = mid_d + Vec2::new(sf.len(rx), 0.0);
        let col = alpha_c(gold_bright, sf.a(a));
        let w = sf.len(1.15).max(0.65);
        canvas.push_thick_segment(top, rgt, w, col);
        canvas.push_thick_segment(rgt, bot, w, col);
        canvas.push_thick_segment(bot, lft, w, col);
        canvas.push_thick_segment(lft, top, w, col);
    }

    // 3. Sixteen pinpoint diamond dust sparkles twinkling gracefully along filigree (epoch_life!)
    for idx in 0..16usize {
        let stream = 830 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.085, 0.165);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.24, 0.28);
        if life <= 0.01 {
            continue;
        }
        let pos = if idx < 10 {
            // Anchored along top-right or bottom-right Deco fan arcs & sunrays
            let (origin, a_s, a_e) = deco_fans[idx % 2];
            let ang = hash_range(seed, stream, epoch, 2, a_s + 0.06, a_e - 0.06);
            let rad = sf.len(hash_range(seed, stream, epoch, 3, 56.0, 205.0));
            origin + Vec2::new(ang.cos(), ang.sin()) * rad
        } else {
            // Drifting subtly along the brushed-champagne diagonal sheen
            let su = hash_range(seed, stream, epoch, 2, 0.30, 0.92);
            let sv = hash_range(seed, stream, epoch, 3, 0.10, 0.90);
            sf.uv(su + sheen_shift * 0.5, sv - p * 0.06)
        };
        let sz = sf.len(hash_range(seed, stream, epoch, 4, 5.0, 11.5)) * (0.55 + 0.45 * life);
        let core_a = sf.a((238.0 * life).round() as u8);
        let ray_a = sf.a((170.0 * life).round() as u8);
        canvas.push_star_flare(
            pos,
            sz,
            sz * 0.62,
            sf.len(1.1).max(0.6),
            p * 0.55,
            alpha_c(ivory_spark, core_a),
            alpha_c(gold_bright, ray_a),
        );
    }
}

// ============================================================================
// 8b. ObsidianSilver - Precision Swiss Horology Bezel, Faceted Prisms & Chrome Sheen
// ============================================================================
fn paint_obsidian_silver_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let chrome_bright = Color32::from_rgb(242, 247, 255);
    let sterling = Color32::from_rgb(212, 221, 234);
    let titanium = Color32::from_rgb(138, 148, 166);
    let gunmetal = Color32::from_rgb(68, 75, 88);

    // 1. Matte obsidian-carbon vertical base + two counter-drifting brushed-platinum sheen planes
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(13, 14, 18), sf.a(84)),
        alpha_c(Color32::from_rgb(21, 24, 30), sf.a(96)),
    );

    let sheen_a = organic_wave(t, 0.20, hash_range(seed, 2101, 0, 0, 0.0, TAU)) * 0.14;
    let sa0 = sf.uv(0.22 + sheen_a, -0.06);
    let sa1 = sf.uv(0.84 + sheen_a, 1.06);
    let sa_mid = Pos2::new((sa0.x + sa1.x) * 0.5, (sa0.y + sa1.y) * 0.5);
    let sheen_plane_a = [
        (sa0, sf.len(76.0), alpha_c(titanium, sf.a(14))),
        (sa_mid, sf.len(98.0), alpha_c(sterling, sf.a(24))),
        (sa1, sf.len(76.0), alpha_c(gunmetal, sf.a(12))),
    ];
    art_a_feathered_ribbon(canvas, &sheen_plane_a);

    let sheen_b = organic_wave(t, 0.27, hash_range(seed, 2102, 0, 0, 0.0, TAU)) * 0.12;
    let sb0 = sf.uv(0.56 - sheen_b, -0.05);
    let sb1 = sf.uv(0.96 - sheen_b, 0.94);
    let sb_mid = Pos2::new((sb0.x + sb1.x) * 0.5, (sb0.y + sb1.y) * 0.5);
    let sheen_plane_b = [
        (sb0, sf.len(30.0), alpha_c(sterling, sf.a(10))),
        (sb_mid, sf.len(42.0), alpha_c(chrome_bright, sf.a(22))),
        (sb1, sf.len(30.0), alpha_c(titanium, sf.a(10))),
    ];
    art_a_feathered_ribbon(canvas, &sheen_plane_b);

    let silver_breathe =
        0.86 + 0.14 * organic_wave(t, 0.44, hash_range(seed, 2103, 0, 0, 0.0, TAU));

    // 2. Twin stepped 45-degree chamfered corner bevel brackets + chrome spine & fading trims
    let spine_w = sf.len(1.35).max(0.7);
    let fine_w = sf.len(0.90).max(0.55);
    let col_rail_hi = alpha_c(sterling, sf.a((126.0 * silver_breathe).round() as u8));
    let col_rail_mid = alpha_c(titanium, sf.a((88.0 * silver_breathe).round() as u8));
    let col_rail_low = alpha_c(gunmetal, sf.a(96));

    // Top-right & bottom-right chamfered octagonal corner brackets (45-deg precision bevels)
    let tr_outer = [
        sf.top_right_pt(654.0, 22.0),
        sf.top_right_pt(722.0, 22.0),
        sf.top_right_pt(758.0, 58.0),
        sf.top_right_pt(758.0, 126.0),
    ];
    let tr_inner = [
        sf.top_right_pt(668.0, 34.0),
        sf.top_right_pt(716.0, 34.0),
        sf.top_right_pt(746.0, 64.0),
        sf.top_right_pt(746.0, 114.0),
    ];
    let br_outer = [
        sf.bot_right_pt(654.0, 558.0),
        sf.bot_right_pt(722.0, 558.0),
        sf.bot_right_pt(758.0, 522.0),
        sf.bot_right_pt(758.0, 454.0),
    ];
    let br_inner = [
        sf.bot_right_pt(668.0, 546.0),
        sf.bot_right_pt(716.0, 546.0),
        sf.bot_right_pt(746.0, 516.0),
        sf.bot_right_pt(746.0, 466.0),
    ];
    for i in 0..3usize {
        canvas.push_thick_segment(tr_outer[i], tr_outer[i + 1], spine_w, col_rail_hi);
        canvas.push_thick_segment(tr_inner[i], tr_inner[i + 1], fine_w, col_rail_mid);
        canvas.push_thick_segment(br_outer[i], br_outer[i + 1], spine_w, col_rail_hi);
        canvas.push_thick_segment(br_inner[i], br_inner[i + 1], fine_w, col_rail_mid);
    }

    // Fading platinum trim hairlines gliding along top and bottom margins
    canvas.push_thick_segment_gradient(
        sf.top_right_pt(654.0, 22.0),
        col_rail_hi,
        sf.top_right_pt(420.0, 22.0),
        zero,
        sf.len(1.15).max(0.65),
        sf.len(0.65).max(0.45),
    );
    canvas.push_thick_segment_gradient(
        sf.bot_right_pt(654.0, 558.0),
        col_rail_hi,
        sf.bot_right_pt(420.0, 558.0),
        zero,
        sf.len(1.15).max(0.65),
        sf.len(0.65).max(0.45),
    );

    // Machined vertical chrome spine & recessed gunmetal parallel rail connecting brackets
    canvas.push_thick_segment(
        sf.top_right_pt(758.0, 126.0),
        sf.bot_right_pt(758.0, 454.0),
        spine_w,
        col_rail_mid,
    );
    canvas.push_thick_segment(
        sf.top_right_pt(746.0, 140.0),
        sf.bot_right_pt(746.0, 440.0),
        fine_w,
        col_rail_low,
    );

    // 3. Interlocking Chamfered Silver-Titanium Octagonal Prism Frames & Flanking Chevrons
    let medallion_c = sf.right_pt(650.0, 290.0);
    canvas.push_radial_glow(
        medallion_c,
        sf.len(136.0),
        titanium,
        sf.a((30.0 * silver_breathe).round() as u8),
        16,
    );

    let oct_step = TAU / 8.0;
    let oct_specs: &[(f32, f32, f32, Color32, u8)] = &[
        (124.0, oct_step * 0.5, 1.35, sterling, 96),
        (114.0, oct_step * 0.5, 0.85, gunmetal, 88),
        (96.0, 0.0, 1.15, titanium, 102),
    ];
    for &(rad, rot, w, col, base_a) in oct_specs {
        let r = sf.len(rad);
        let stroke_col = alpha_c(col, sf.a(((base_a as f32) * silver_breathe).round() as u8));
        let sw = sf.len(w).max(0.6);
        let mut prev = medallion_c + Vec2::new(rot.cos() * r, rot.sin() * r);
        for i in 1..=8usize {
            let a = rot + (i as f32) * oct_step;
            let cur = medallion_c + Vec2::new(a.cos() * r, a.sin() * r);
            canvas.push_thick_segment(prev, cur, sw, stroke_col);
            prev = cur;
        }
    }

    // Precision 45-degree chamfered chevron prism wings flanking the octagonal bezel
    let chev_top = [
        sf.right_pt(562.0, 132.0),
        sf.right_pt(650.0, 114.0),
        sf.right_pt(732.0, 152.0),
    ];
    let chev_bot = [
        sf.right_pt(562.0, 448.0),
        sf.right_pt(650.0, 466.0),
        sf.right_pt(732.0, 428.0),
    ];
    canvas.push_thick_segment_gradient(
        chev_top[1],
        col_rail_hi,
        chev_top[0],
        zero,
        sf.len(1.25).max(0.65),
        sf.len(0.65).max(0.45),
    );
    canvas.push_thick_segment(chev_top[1], chev_top[2], sf.len(1.15).max(0.65), col_rail_mid);
    canvas.push_thick_segment_gradient(
        chev_bot[1],
        col_rail_hi,
        chev_bot[0],
        zero,
        sf.len(1.25).max(0.65),
        sf.len(0.65).max(0.45),
    );
    canvas.push_thick_segment(chev_bot[1], chev_bot[2], sf.len(1.15).max(0.65), col_rail_mid);

    // 4. Brushed-Sterling Octagonal Horology Bezel Medallion
    // Recessed matte obsidian dial octagon backing
    let dial_r = sf.len(70.0);
    let mut dial_pts = [Pos2::ZERO; 8];
    for (i, slot) in dial_pts.iter_mut().enumerate() {
        let a = oct_step * 0.5 + (i as f32) * oct_step;
        *slot = medallion_c + Vec2::new(a.cos() * dial_r, a.sin() * dial_r);
    }
    canvas.push_convex_poly_solid(&dial_pts, alpha_c(Color32::from_rgb(10, 11, 15), sf.a(148)));

    // Concentric crisp hairline bezel rings
    canvas.push_circle_stroke(
        medallion_c,
        sf.len(74.0),
        sf.len(1.5).max(0.75),
        alpha_c(sterling, sf.a((138.0 * silver_breathe).round() as u8)),
        32,
    );
    canvas.push_circle_stroke(
        medallion_c,
        sf.len(66.0),
        sf.len(0.85).max(0.55),
        alpha_c(titanium, sf.a((92.0 * silver_breathe).round() as u8)),
        28,
    );
    canvas.push_circle_stroke(
        medallion_c,
        sf.len(46.0),
        sf.len(0.85).max(0.55),
        alpha_c(gunmetal, sf.a(118)),
        24,
    );

    // Twelve Swiss chronometer radial chrome index ticks around the horology bezel
    let sweep_ang = ((time_secs * 0.42 + hash_range(seed, 2104, 0, 0, 0.0, TAU) as f64)
        .rem_euclid(TAU as f64)) as f32;

    for hi in 0..12usize {
        let ang = (hi as f32 / 12.0) * TAU - FRAC_PI_2;
        let dir = Vec2::new(ang.cos(), ang.sin());
        let cardinal = hi % 3 == 0;
        let r_in = sf.len(if cardinal { 49.0 } else { 56.0 });
        let r_out = sf.len(64.5);
        // Subtle specular brightening as the rotating platinum sweep passes each index tick
        let align = 0.5 + 0.5 * (sweep_ang - ang).cos();
        let boost = align * align * align;
        let tick_col = lerp_color32(
            if cardinal { sterling } else { titanium },
            chrome_bright,
            boost * 0.85,
        );
        let tick_a = sf.a(
            ((if cardinal { 148.0 } else { 96.0 } + 82.0 * boost) * silver_breathe)
                .min(245.0)
                .round() as u8,
        );
        canvas.push_thick_segment(
            medallion_c + dir * r_in,
            medallion_c + dir * r_out,
            sf.len(if cardinal { 2.0 } else { 1.05 }).max(0.65),
            alpha_c(tick_col, tick_a),
        );
    }

    // Smooth rotating platinum specular sweep highlight gliding seamlessly around the bezel
    canvas.push_ellipse_arc(
        medallion_c,
        sf.len(70.0),
        sf.len(70.0),
        0.0,
        sweep_ang - 0.62,
        sweep_ang + 0.62,
        sf.len(3.4).max(1.2),
        alpha_c(titanium, sf.a((74.0 * silver_breathe).round() as u8)),
        14,
    );
    canvas.push_ellipse_arc(
        medallion_c,
        sf.len(74.0),
        sf.len(74.0),
        0.0,
        sweep_ang - 0.24,
        sweep_ang + 0.24,
        sf.len(2.1).max(0.95),
        alpha_c(chrome_bright, sf.a((214.0 * silver_breathe).round() as u8)),
        10,
    );
    let sweep_tip = medallion_c + Vec2::new(sweep_ang.cos(), sweep_ang.sin()) * sf.len(74.0);
    canvas.push_star_flare(
        sweep_tip,
        sf.len(11.5),
        sf.len(6.5),
        sf.len(1.15).max(0.6),
        sweep_ang * 0.5,
        alpha_c(chrome_bright, sf.a(228)),
        alpha_c(sterling, sf.a(148)),
    );

    // Faceted center sterling-obsidian diamond prism (4 shaded bevel facets catching sweep light)
    let px = sf.len(18.0);
    let py = sf.len(27.0);
    let d_top = medallion_c - Vec2::new(0.0, py);
    let d_rgt = medallion_c + Vec2::new(px, 0.0);
    let d_bot = medallion_c + Vec2::new(0.0, py);
    let d_lft = medallion_c - Vec2::new(px, 0.0);
    let facet_specs: &[(Pos2, Pos2, f32)] = &[
        (d_top, d_rgt, -std::f32::consts::FRAC_PI_4),
        (d_rgt, d_bot, std::f32::consts::FRAC_PI_4),
        (d_bot, d_lft, std::f32::consts::FRAC_PI_4 * 3.0),
        (d_lft, d_top, -std::f32::consts::FRAC_PI_4 * 3.0),
    ];
    for &(fa, fb, f_ang) in facet_specs {
        let lit = 0.5 + 0.5 * (sweep_ang - f_ang).cos();
        let edge_col = lerp_color32(gunmetal, sterling, 0.25 + 0.65 * lit);
        let core_col = lerp_color32(titanium, chrome_bright, 0.35 + 0.60 * lit);
        canvas.push_triangle(
            medallion_c,
            alpha_c(core_col, sf.a((156.0 * silver_breathe).round() as u8)),
            fa,
            alpha_c(edge_col, sf.a((118.0 * silver_breathe).round() as u8)),
            fb,
            alpha_c(edge_col, sf.a((92.0 * silver_breathe).round() as u8)),
        );
    }
    let prism_outline = alpha_c(chrome_bright, sf.a((176.0 * silver_breathe).round() as u8));
    let pw = sf.len(1.15).max(0.65);
    canvas.push_thick_segment(d_top, d_rgt, pw, prism_outline);
    canvas.push_thick_segment(d_rgt, d_bot, pw, prism_outline);
    canvas.push_thick_segment(d_bot, d_lft, pw, prism_outline);
    canvas.push_thick_segment(d_lft, d_top, pw, prism_outline);
    canvas.push_circle_filled(
        medallion_c,
        sf.len(3.2).max(1.2),
        alpha_c(chrome_bright, sf.a(224)),
        8,
    );

    // 5. Sixteen floating 4-point sterling diamond micro-glints (seamless epoch_life!)
    for idx in 0..16usize {
        let stream = 2130 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.08, 0.155);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.22, 0.28);
        if life <= 0.01 {
            continue;
        }
        let pos = if idx < 9 {
            // Grazing along the chamfered octagonal prism bevels
            let ang = hash_range(seed, stream, epoch, 2, 0.0, TAU);
            let rad = sf.len(hash_range(seed, stream, epoch, 3, 66.0, 132.0));
            medallion_c + Vec2::new(ang.cos(), ang.sin()) * rad + Vec2::new(0.0, -sf.len(12.0 * p))
        } else {
            // Drifting subtly along the diagonal brushed-platinum specular axis
            let su = hash_range(seed, stream, epoch, 2, 0.24, 0.90);
            let sv = hash_range(seed, stream, epoch, 3, 0.08, 0.92);
            sf.uv(su + sheen_a * 0.55 - p * 0.03, sv - p * 0.055)
        };
        let sz = sf.len(hash_range(seed, stream, epoch, 4, 4.8, 10.8)) * (0.55 + 0.45 * life);
        let core_a = sf.a((240.0 * life).round() as u8);
        let ray_a = sf.a((176.0 * life).round() as u8);
        canvas.push_star_flare(
            pos,
            sz,
            sz * 0.58,
            sf.len(1.05).max(0.55),
            p * 0.45 + std::f32::consts::FRAC_PI_4,
            alpha_c(chrome_bright, core_a),
            alpha_c(sterling, ray_a),
        );
    }
}

// ============================================================================
// 9. AbyssalOcean - Volumetric Sunlight God-Rays, Kelp & Bioluminescent Jellyfish
// ============================================================================
// ============================================================================
// 10. AmethystVelvet - Flowing Silk-Veil Light Folds & Faceted Amethyst Crystals
// ============================================================================
// ============================================================================
// OxideStrap Procedural Backdrops - Part B (Themes 11-20)
// Standalone Rust fragment for direct inclusion into `src/ui/themes.rs`.
// All private helpers are prefixed with `art_b_` to prevent symbol clashes.
// ============================================================================

#[inline]
fn art_b_ellipse_pt(center: Pos2, rx: f32, ry: f32, tilt: f32, angle: f32) -> Pos2 {
    let (st, ct) = tilt.sin_cos();
    let lx = angle.cos() * rx;
    let ly = angle.sin() * ry;
    Pos2::new(center.x + lx * ct - ly * st, center.y + lx * st + ly * ct)
}

/// Draws a softly shaded 3D planet sphere with sun-facing crescent illumination and an optional
/// equatorial cloud band (used for Jupiter and Saturn in `SolarSystem`).
#[allow(clippy::too_many_arguments)]
fn art_b_draw_planet(
    canvas: &mut RoundedClipCanvas,
    pos: Pos2,
    sun_c: Pos2,
    radius: f32,
    body_col: Color32,
    shadow_col: Color32,
    highlight_col: Color32,
    alpha: u8,
    eq_band_col: Option<Color32>,
    band_tilt: f32,
) {
    if radius <= 0.6 || alpha == 0 {
        return;
    }
    let to_sun_raw = sun_c - pos;
    let to_sun = if to_sun_raw.length_sq() > 1e-4 {
        to_sun_raw.normalized()
    } else {
        Vec2::new(-1.0, 0.0)
    };

    // Subtle atmospheric scatter around planet limb
    canvas.push_radial_glow(
        pos,
        radius * 2.25,
        highlight_col,
        ((alpha as f32) * 0.24).round() as u8,
        8,
    );
    // Shaded night-side base sphere
    canvas.push_circle_filled(pos, radius, alpha_c(shadow_col, alpha), 14);
    // Illuminated day-side disc shifted gently toward the Sun
    canvas.push_circle_filled(
        pos + to_sun * (radius * 0.14),
        radius * 0.88,
        alpha_c(body_col, alpha),
        12,
    );
    // Optional equatorial cloud belt (gas giants)
    if let Some(band_c) = eq_band_col {
        let (st, ct) = band_tilt.sin_cos();
        let dir = Vec2::new(ct, st);
        let span = radius * 0.82;
        canvas.push_thick_segment(
            pos - dir * span,
            pos + dir * span,
            (radius * 0.24).max(0.8),
            alpha_c(band_c, ((alpha as f32) * 0.56).round() as u8),
        );
    }
    // Crisp sunlit crescent rim highlight
    canvas.push_circle_filled(
        pos + to_sun * (radius * 0.34),
        (radius * 0.42).max(0.8),
        alpha_c(highlight_col, ((alpha as f32) * 0.52).round() as u8),
        8,
    );
}

/// Draws a true 6-point crystalline geometric snowflake (never an asterisk).
/// Hero flakes feature 6 primary arms, 12 symmetric angled chevron side-barbs, and a hexagonal core.
fn art_b_draw_snowflake(
    canvas: &mut RoundedClipCanvas,
    center: Pos2,
    radius: f32,
    rot: f32,
    arm_w: f32,
    col: Color32,
    glow_col: Color32,
    alpha: u8,
    is_hero: bool,
) {
    if radius <= 1.2 || alpha <= 3 {
        return;
    }
    let c_main = alpha_c(col, alpha);
    let c_tip = alpha_c(col, ((alpha as f32) * 0.65).round() as u8);
    let w = arm_w.max(0.6);

    if is_hero {
        canvas.push_radial_glow(
            center,
            radius * 1.45,
            glow_col,
            ((alpha as f32) * 0.24).round() as u8,
            8,
        );
    }

    // 3 full diameters = 6 radiating primary crystal arms
    for arm in 0..3 {
        let ang = rot + (arm as f32) * (std::f32::consts::PI / 3.0);
        let dir = Vec2::new(ang.cos(), ang.sin());
        let p_a = center - dir * radius;
        let p_b = center + dir * radius;
        canvas.push_thick_segment(p_a, p_b, w, c_main);
    }

    // Symmetric chevron side-barbs on all 6 arms for hero crystalline flakes
    if is_hero {
        let barb_angle = 0.82_f32; // ~47 deg crystalline frost branch angle
        let barb_origin = radius * 0.56;
        let barb_len = radius * 0.36;
        let barb_w = (w * 0.78).max(0.5);
        for arm in 0..6 {
            let ang = rot + (arm as f32) * (std::f32::consts::PI / 3.0);
            let dir = Vec2::new(ang.cos(), ang.sin());
            let joint = center + dir * barb_origin;
            for sign in [-1.0_f32, 1.0_f32] {
                let b_ang = ang + sign * barb_angle;
                let b_tip = joint + Vec2::new(b_ang.cos(), b_ang.sin()) * barb_len;
                canvas.push_thick_segment_gradient(joint, c_main, b_tip, c_tip, barb_w, barb_w * 0.55);
            }
        }
    }

    // Hexagonal crystal hub at the center
    canvas.push_circle_filled(center, (radius * 0.22).max(1.0), c_main, 6);
}

/// Draws a recognizable 5-lobed palmate Japanese Momiji maple leaf with pointed diamond lobes
/// radiating from a shared leaf base hub plus a delicate petiole stem.
fn art_b_draw_maple_leaf(
    canvas: &mut RoundedClipCanvas,
    center: Pos2,
    size: f32,
    rot: f32,
    col_base: Color32,
    col_tip: Color32,
    alpha: u8,
) {
    if size <= 1.5 || alpha <= 3 {
        return;
    }
    let (sr, cr) = rot.sin_cos();
    let fwd = Vec2::new(cr, sr);
    let hub = center - fwd * (size * 0.22);
    let c_base = alpha_c(col_base, alpha);
    let c_tip = alpha_c(col_tip, alpha);
    let c_mid = lerp_color32(c_base, c_tip, 0.52);

    // 5 palmate lobes: center main spire, two upper wings, two lower side lobes
    let lobes: [(f32, f32, f32); 5] = [
        (0.0, 1.15, 0.22),
        (-0.70, 0.92, 0.18),
        (0.70, 0.92, 0.18),
        (-1.46, 0.58, 0.13),
        (1.46, 0.58, 0.13),
    ];
    for &(d_ang, len_mul, wid_mul) in &lobes {
        let a = rot + d_ang;
        let dir = Vec2::new(a.cos(), a.sin());
        let perp = Vec2::new(-dir.y, dir.x);
        let len = size * len_mul;
        let hw = size * wid_mul;
        let mid = hub + dir * (len * 0.44);
        let tip = hub + dir * len;
        canvas.push_quad(
            hub,
            c_base,
            mid + perp * hw,
            c_mid,
            tip,
            c_tip,
            mid - perp * hw,
            c_mid,
        );
    }

    // Delicate petiole stem extending backward from the leaf base
    let stem_end = hub - fwd * (size * 0.42);
    canvas.push_thick_segment_gradient(
        hub,
        alpha_c(col_base, ((alpha as f32) * 0.82).round() as u8),
        stem_end,
        alpha_c(col_base, ((alpha as f32) * 0.35).round() as u8),
        (size * 0.10).clamp(0.6, 1.3),
        (size * 0.06).clamp(0.45, 0.9),
    );
}

// ============================================================================
// 11. SolarSystem - Framed 3D Tilted Heliospheric Orrery
// ============================================================================

// ============================================================================
// 12. StarGazer - Observatory Midnight Sky, Milky Way & Recognizable Constellations
// ============================================================================

fn paint_star_gazer_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;

    let star_ice = Color32::from_rgb(138, 216, 255);
    let star_sapphire = Color32::from_rgb(88, 184, 255);
    let star_cyan_core = Color32::from_rgb(112, 206, 255);
    let star_warm = Color32::from_rgb(255, 198, 126);
    let nebula_indigo = Color32::from_rgb(48, 108, 232);
    let nebula_violet = Color32::from_rgb(116, 98, 224);

    // 1. Deep observatory midnight indigo atmospheric sky wash
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(7, 13, 34), sf.a(52)),
        alpha_c(Color32::from_rgb(14, 28, 66), sf.a(44)),
    );

    // 2. Diagonal Milky Way Feathered Star-Dust Ribbon (authentic astrophotography sweep, zero round orbs!)
    let drift_a = organic_wave(t, 0.19, hash_range(seed, 1300, 0, 0, 0.0, TAU)) * sf.len(10.0);
    let drift_b = organic_wave(t, 0.15, hash_range(seed, 1300, 0, 1, 0.0, TAU)) * sf.len(8.0);
    let mut mw_band = |pts_canon: &[(f32, f32)], half_w: f32, col: Color32, a: u8| {
        let mut pts = Vec::with_capacity(pts_canon.len());
        for (i, &(vx, vy)) in pts_canon.iter().enumerate() {
            let edge_taper = if i == 0 || i + 1 == pts_canon.len() { 0.55 } else { 1.0 };
            let p = sf.cover_pt(vx, vy, 0.45) + Vec2::new(drift_a * 0.6, drift_b * 0.4);
            pts.push((p, sf.clen(half_w * edge_taper), alpha_c(col, a)));
        }
        art_a_feathered_ribbon(canvas, &pts);
    };
    mw_band(
        &[(-40.0, 570.0), (185.0, 435.0), (395.0, 310.0), (595.0, 185.0), (820.0, 45.0)],
        138.0,
        nebula_indigo,
        sf.a(34),
    );
    mw_band(
        &[(-30.0, 560.0), (230.0, 415.0), (455.0, 278.0), (645.0, 155.0), (820.0, 38.0)],
        84.0,
        star_sapphire,
        sf.a(42),
    );
    mw_band(
        &[(-10.0, 550.0), (275.0, 390.0), (505.0, 245.0), (675.0, 128.0), (820.0, 32.0)],
        42.0,
        star_cyan_core,
        sf.a(54),
    );
    mw_band(
        &[(-35.0, 545.0), (210.0, 412.0), (415.0, 305.0), (605.0, 206.0), (820.0, 88.0)],
        58.0,
        nebula_violet,
        sf.a(22),
    );

    // Dense fine Milky Way stardust stream (46 tiny diamond specks along the diagonal galactic plane)
    for i in 0..46u64 {
        let s = 1304 + i;
        let along = hash_unit(seed, s, 0, 0);
        let spread = (hash_unit(seed, s, 0, 1) + hash_unit(seed, s, 0, 2) - 1.0) * 95.0;
        let vx = 85.0 + along * 685.0 + spread * 0.48;
        let vy = 480.0 - along * 425.0 + spread * 0.88;
        let pos = sf.cover_pt(vx, vy, 0.45);
        let tw = 0.45 + 0.55 * (0.5 + 0.5 * organic_wave(t, hash_range(seed, s, 0, 3, 0.7, 2.2), i as f32));
        let a = ((sf.a(148) as f32) * tw).round() as u8;
        let r = sf.len(hash_range(seed, s, 0, 4, 0.75, 1.85)).max(0.6);
        let col = if i % 3 == 0 { star_ice } else { star_cyan_core };
        if a > 4 {
            canvas.push_circle_filled(pos, r, alpha_c(col, a), 6);
        }
    }

    // 3. Multi-depth spectral starfield (34 crisp stars with independent twinkles)
    for i in 0..34u64 {
        let s = 1320 + i;
        let u = hash_range(seed, s, 0, 0, 0.03, 0.97);
        let v = hash_range(seed, s, 0, 1, 0.04, 0.86);
        let pos = sf.uv(u, v);
        let r = sf.len(hash_range(seed, s, 0, 2, 0.80, 1.75)).max(0.6);
        let freq = hash_range(seed, s, 0, 3, 0.85, 2.75);
        let ph = hash_range(seed, s, 0, 4, 0.0, TAU);
        let tw = 0.30 + 0.70 * (0.5 + 0.5 * organic_wave(t, freq, ph));
        let a = ((sf.a(158) as f32) * tw).round() as u8;
        let col = match hash_u64(seed, s, 0, 5) % 5 {
            0 | 1 => star_ice,
            2 => star_sapphire,
            3 => star_warm,
            _ => Color32::from_rgb(236, 246, 255),
        };
        if a > 4 {
            canvas.push_circle_filled(pos, r, alpha_c(col, a), 6);
        }
    }

    // 4. Aspect-True Recognizable Constellations (Orion, Cassiopeia, Big Dipper)
    // Seed applies subtle coherent group shift so astronomical proportions remain exact.
    let orion_off = Vec2::new(
        sf.len(hash_range(seed, 1360, 0, 0, -10.0, 10.0)),
        sf.len(hash_range(seed, 1360, 0, 1, -8.0, 8.0)),
    );
    // Orion: 0=Betelgeuse, 1=Bellatrix, 2=Meissa, 3=Alnitak, 4=Alnilam, 5=Mintaka, 6=Saiph, 7=Rigel, 8=Sword
    let orion_pts = [
        sf.right_pt(532.0, 224.0) + orion_off,
        sf.right_pt(614.0, 236.0) + orion_off,
        sf.right_pt(574.0, 198.0) + orion_off,
        sf.right_pt(554.0, 304.0) + orion_off,
        sf.right_pt(573.0, 297.0) + orion_off,
        sf.right_pt(592.0, 290.0) + orion_off,
        sf.right_pt(538.0, 384.0) + orion_off,
        sf.right_pt(618.0, 372.0) + orion_off,
        sf.right_pt(570.0, 332.0) + orion_off,
    ];
    let orion_edges: [(usize, usize); 10] = [
        (2, 0),
        (2, 1),
        (0, 1),
        (0, 3),
        (1, 5),
        (3, 4),
        (4, 5),
        (3, 6),
        (5, 7),
        (6, 7),
    ];

    // Cassiopeia (classic crisp W in upper-right)
    let cass_off = Vec2::new(
        sf.len(hash_range(seed, 1362, 0, 0, -8.0, 8.0)),
        sf.len(hash_range(seed, 1362, 0, 1, -6.0, 6.0)),
    );
    let cass_pts = [
        sf.right_pt(548.0, 96.0) + cass_off,
        sf.right_pt(586.0, 132.0) + cass_off,
        sf.right_pt(626.0, 102.0) + cass_off,
        sf.right_pt(666.0, 138.0) + cass_off,
        sf.right_pt(710.0, 92.0) + cass_off,
    ];
    let cass_edges: [(usize, usize); 4] = [(0, 1), (1, 2), (2, 3), (3, 4)];

    // Big Dipper (Ursa Major bowl + curved handle in upper-left/center)
    let dipper_off = Vec2::new(
        sf.len(hash_range(seed, 1364, 0, 0, -10.0, 10.0)),
        sf.len(hash_range(seed, 1364, 0, 1, -8.0, 8.0)),
    );
    let dipper_pts = [
        sf.center_pt(138.0, 152.0) + dipper_off, // Alkaid
        sf.center_pt(184.0, 136.0) + dipper_off, // Mizar
        sf.center_pt(228.0, 148.0) + dipper_off, // Alioth
        sf.center_pt(268.0, 168.0) + dipper_off, // Megrez
        sf.center_pt(276.0, 214.0) + dipper_off, // Phecda
        sf.center_pt(340.0, 206.0) + dipper_off, // Merak
        sf.center_pt(336.0, 154.0) + dipper_off, // Dubhe
    ];
    let dipper_edges: [(usize, usize); 7] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 4),
        (4, 5),
        (5, 6),
        (6, 3),
    ];

    let line_w = sf.len(0.85).max(0.6);
    let mut draw_constellation_edges = |pts: &[Pos2], edges: &[(usize, usize)], stream_off: u64| {
        for (idx, &(a_i, b_i)) in edges.iter().enumerate() {
            let sh = 0.62 + 0.38 * organic_wave(t, 0.45 + idx as f32 * 0.06, (stream_off + idx as u64) as f32);
            let la = ((sf.a(62) as f32) * sh).round() as u8;
            if la > 3 {
                canvas.push_thick_segment(pts[a_i], pts[b_i], line_w, alpha_c(star_ice, la));
            }
        }
    };
    draw_constellation_edges(&orion_pts, &orion_edges, 10);
    draw_constellation_edges(&cass_pts, &cass_edges, 30);
    draw_constellation_edges(&dipper_pts, &dipper_edges, 50);

    // Subtle Orion Nebula glow on Orion's sword
    canvas.push_radial_glow(
        orion_pts[8],
        sf.len(13.0).max(4.0),
        Color32::from_rgb(132, 188, 255),
        sf.a(88),
        10,
    );

    let mut draw_constellation_star =
        |p: Pos2, tint: Color32, is_hero: bool, radius_canon: f32, star_id: u64| {
            let freq = hash_range(seed, 1380 + star_id, 0, 0, 1.0, 2.3);
            let ph = hash_range(seed, 1380 + star_id, 0, 1, 0.0, TAU);
            let tw = 0.68 + 0.32 * (0.5 + 0.5 * organic_wave(t, freq, ph));
            let a = ((sf.a(235) as f32) * tw).round() as u8;
            let r = sf.len(radius_canon).max(1.0);
            if is_hero {
                canvas.push_radial_glow(
                    p,
                    sf.len(radius_canon * 6.5).max(6.0),
                    tint,
                    ((sf.a(142) as f32) * tw).round() as u8,
                    10,
                );
                let spike = sf.len(radius_canon * 4.4) * (0.82 + 0.24 * tw);
                canvas.push_star_flare(
                    p,
                    spike,
                    spike * 0.78,
                    (r * 0.62).max(0.75),
                    0.0,
                    alpha_c(Color32::WHITE, a),
                    alpha_c(tint, ((a as f32) * 0.90) as u8),
                );
            } else {
                canvas.push_radial_glow(
                    p,
                    sf.len(radius_canon * 3.8).max(4.0),
                    tint,
                    ((sf.a(96) as f32) * tw).round() as u8,
                    8,
                );
                canvas.push_circle_filled(p, r, alpha_c(Color32::WHITE, a), 8);
            }
        };

    // Draw Orion stars (Betelgeuse warm amber, Rigel brilliant sapphire-ice!)
    for (idx, &p) in orion_pts.iter().enumerate() {
        let (tint, hero, rad) = match idx {
            0 => (Color32::from_rgb(255, 182, 114), true, 2.6), // Betelgeuse
            7 => (Color32::from_rgb(136, 220, 255), true, 2.8), // Rigel
            1 => (star_ice, true, 2.1),                         // Bellatrix
            4 => (star_cyan_core, true, 2.2),                   // Alnilam (center belt)
            3 | 5 => (star_ice, false, 1.9),                    // Belt stars
            6 => (star_sapphire, false, 1.9),                   // Saiph
            _ => (star_ice, false, 1.5),
        };
        draw_constellation_star(p, tint, hero, rad, idx as u64);
    }
    for (idx, &p) in cass_pts.iter().enumerate() {
        let (tint, hero, rad) = match idx {
            1 => (star_warm, true, 2.2),      // Schedar
            2 => (star_cyan_core, true, 2.3), // Gamma Cas
            _ => (star_ice, false, 1.75),
        };
        draw_constellation_star(p, tint, hero, rad, 20 + idx as u64);
    }
    for (idx, &p) in dipper_pts.iter().enumerate() {
        let (tint, hero, rad) = match idx {
            2 => (star_cyan_core, true, 2.2), // Alioth
            6 => (star_ice, true, 2.3),       // Dubhe
            _ => (star_ice, false, 1.75),
        };
        draw_constellation_star(p, tint, hero, rad, 40 + idx as u64);
    }

    // 5. Subtle observatory ridge & pine horizon silhouette anchored along the very bottom
    let ridge_dark = alpha_c(Color32::from_rgb(7, 11, 24), sf.a(236));
    let ridge_rim = alpha_c(Color32::from_rgb(56, 112, 186), sf.a(44));
    let ridge_pts: [(f32, f32); 10] = [
        (0.0, 536.0),
        (95.0, 526.0),
        (190.0, 540.0),
        (295.0, 532.0),
        (415.0, 546.0),
        (520.0, 530.0),
        (610.0, 514.0),
        (680.0, 504.0),
        (732.0, 516.0),
        (780.0, 522.0),
    ];
    for i in 0..9 {
        let p0 = sf.cover_pt(ridge_pts[i].0, ridge_pts[i].1, 1.0);
        let p1 = sf.cover_pt(ridge_pts[i + 1].0, ridge_pts[i + 1].1, 1.0);
        let b0 = Pos2::new(p0.x, rect.bottom() + 2.0);
        let b1 = Pos2::new(p1.x, rect.bottom() + 2.0);
        canvas.push_convex_poly_solid(&[p0, p1, b1, b0], ridge_dark);
        canvas.push_thick_segment(p0, p1, sf.clen(1.1).max(0.6), ridge_rim);
    }
    // Silhouetted observatory dome perched cleanly on the right hill crest
    let dome_c = sf.cover_pt(676.0, 505.0, 1.0);
    let dome_r = sf.clen(17.0);
    canvas.push_circle_filled(dome_c, dome_r, ridge_dark, 14);
    canvas.push_thick_segment(
        dome_c + Vec2::new(-dome_r * 0.35, -dome_r * 0.55),
        dome_c + Vec2::new(-dome_r * 0.85, -dome_r * 1.15),
        sf.clen(2.2).max(1.0),
        ridge_dark,
    );
    // Crisp dark pine silhouettes on the left slope
    for &(px, py, ph) in &[(72.0_f32, 530.0_f32, 20.0_f32), (102.0, 526.0, 26.0), (126.0, 532.0, 18.0)] {
        let tip = sf.cover_pt(px, py - ph, 1.0);
        let bl = sf.cover_pt(px - ph * 0.36, py + 8.0, 1.0);
        let br = sf.cover_pt(px + ph * 0.36, py + 8.0, 1.0);
        canvas.push_convex_poly_solid(&[tip, br, bl], ridge_dark);
    }

    // 6. Two rare graceful tapered epoch_life shooting stars with fading cyan-white trails
    for m_idx in 0..2u64 {
        let stream = 1440 + m_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.14, 0.24);
        let (epoch, cycle) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        let active_win = hash_range(seed, stream, epoch, 2, 0.28, 0.44);
        if cycle < active_win {
            let p = cycle / active_win;
            let fade = (p / 0.18).min((1.0 - p) / 0.32).clamp(0.0, 1.0);
            let start_x = hash_range(seed, stream, epoch, 3, 280.0, 760.0);
            let start_y = hash_range(seed, stream, epoch, 4, 24.0, 210.0);
            let ang = hash_range(seed, stream, epoch, 5, 2.38, 2.86);
            let dist = hash_range(seed, stream, epoch, 6, 150.0, 280.0);
            let dir = Vec2::new(ang.cos(), ang.sin());
            let start = sf.center_pt(start_x, start_y);
            let travel = sf.len(dist);
            let head = start + dir * (travel * p);
            let tail = start + dir * (travel * (p - 0.34).max(0.0));
            let a = ((sf.a(208) as f32) * fade).round() as u8;
            if a > 4 {
                let mut pts = [(Pos2::ZERO, 0.0_f32, Color32::TRANSPARENT); 5];
                for k in 0..5 {
                    let frac = k as f32 / 4.0;
                    let pos = tail + (head - tail) * frac;
                    let w = sf.len(0.45 + frac * 1.9).max(0.45);
                    let col = alpha_c(star_ice, ((a as f32) * frac * frac).round() as u8);
                    pts[k] = (pos, w, col);
                }
                canvas.push_tapered_polyline(&pts);
                canvas.push_radial_glow(head, sf.len(8.0).max(3.0), star_cyan_core, ((a as f32) * 0.65) as u8, 8);
                canvas.push_circle_filled(head, sf.len(1.8).max(0.9), alpha_c(Color32::WHITE, a), 6);
            }
        }
    }
}

// ============================================================================
// 13. GlacierFrost - Faceted Crystalline Ice-Shelf, Frost Ferns & 6-Point Snowflakes
// ============================================================================

// ============================================================================
// 14. VolcanicMagma - Grounded Basalt Caldera Terrain & Molten Rock Fissures
// ============================================================================

// ============================================================================
// 15. EmeraldMatrix - Authentic Half-Width Japanese Katakana & Matrix Digit Rain
// ============================================================================

// 44 authentic half-width Japanese Katakana + Matrix numerals encoded purely as
// normalized vector stroke segments `(x0, y0, x1, y1)` in `[-1.0, 1.0] x [-1.0, 1.0]`
// (100% 7-bit ASCII, zero font/tofu dependency, razor-crisp at every DPI).
const MATRIX_KATAKANA_GLYPHS: &[&[(f32, f32, f32, f32)]] = &[
    // 0: A
    &[(-0.82, -0.76, 0.84, -0.76), (0.84, -0.76, 0.22, -0.06), (0.04, -0.32, -0.56, 0.86)],
    // 1: I
    &[(0.72, -0.84, -0.80, 0.10), (0.08, -0.38, 0.08, 0.88)],
    // 2: U
    &[(0.00, -0.92, 0.00, -0.52), (-0.72, -0.52, -0.72, 0.08), (-0.72, -0.52, 0.76, -0.52), (0.76, -0.52, -0.24, 0.88)],
    // 3: E
    &[(-0.68, -0.68, 0.68, -0.68), (0.00, -0.68, 0.00, 0.72), (-0.88, 0.72, 0.88, 0.72)],
    // 4: O
    &[(-0.82, -0.36, 0.82, -0.36), (0.22, -0.88, 0.22, 0.88), (0.22, -0.36, -0.78, 0.68)],
    // 5: KA
    &[(-0.78, -0.38, 0.78, -0.38), (0.78, -0.38, 0.52, 0.86), (0.02, -0.88, -0.64, 0.86)],
    // 6: KI
    &[(-0.72, -0.34, 0.72, -0.52), (-0.84, 0.22, 0.84, 0.02), (-0.18, -0.88, 0.22, 0.88)],
    // 7: KU
    &[(-0.12, -0.88, -0.74, -0.18), (-0.34, -0.58, 0.76, -0.58), (0.76, -0.58, -0.48, 0.88)],
    // 8: KE
    &[(-0.24, -0.86, -0.78, 0.02), (-0.48, -0.34, 0.84, -0.34), (0.22, -0.34, -0.22, 0.88)],
    // 9: KO
    &[(-0.74, -0.68, 0.74, -0.68), (0.74, -0.68, 0.74, 0.74), (-0.74, 0.74, 0.74, 0.74)],
    // 10: SA
    &[(-0.84, -0.22, 0.84, -0.22), (-0.36, -0.78, -0.36, 0.28), (0.38, -0.86, 0.10, 0.88)],
    // 11: SHI
    &[(-0.66, -0.72, -0.20, -0.48), (-0.78, -0.20, -0.30, 0.04), (-0.56, 0.78, 0.80, -0.42)],
    // 12: SU
    &[(-0.76, -0.68, 0.72, -0.68), (0.72, -0.68, -0.74, 0.82), (0.06, 0.12, 0.80, 0.84)],
    // 13: SE
    &[(-0.82, -0.22, 0.82, -0.44), (0.82, -0.44, 0.32, 0.18), (-0.30, -0.86, -0.30, 0.74), (-0.30, 0.74, 0.74, 0.74)],
    // 14: SO
    &[(-0.62, -0.78, -0.30, -0.26), (0.68, -0.80, -0.44, 0.86)],
    // 15: TA
    &[(-0.18, -0.86, -0.76, -0.10), (-0.42, -0.58, 0.72, -0.58), (0.72, -0.58, -0.52, 0.88), (-0.38, -0.12, 0.36, 0.24)],
    // 16: CHI
    &[(0.60, -0.86, -0.62, -0.58), (-0.84, -0.12, 0.84, -0.12), (0.08, -0.70, -0.32, 0.88)],
    // 17: TSU
    &[(-0.72, -0.74, -0.44, -0.20), (-0.12, -0.82, 0.08, -0.26), (0.76, -0.72, -0.32, 0.86)],
    // 18: TE
    &[(-0.58, -0.74, 0.58, -0.74), (-0.84, -0.18, 0.84, -0.18), (0.06, -0.18, -0.32, 0.88)],
    // 19: TO
    &[(-0.26, -0.88, -0.26, 0.88), (-0.26, -0.18, 0.68, 0.22)],
    // 20: NA
    &[(-0.84, -0.24, 0.84, -0.24), (0.06, -0.88, -0.32, 0.88)],
    // 21: NI
    &[(-0.60, -0.46, 0.60, -0.46), (-0.86, 0.52, 0.86, 0.52)],
    // 22: NU
    &[(-0.74, -0.68, 0.70, -0.68), (0.70, -0.68, -0.68, 0.86), (-0.44, -0.18, 0.70, 0.68)],
    // 23: NO
    &[(0.66, -0.84, 0.16, 0.12), (0.16, 0.12, -0.66, 0.86)],
    // 24: HA
    &[(-0.22, -0.74, -0.78, 0.78), (0.22, -0.74, 0.78, 0.78)],
    // 25: HI
    &[(-0.66, -0.84, -0.66, 0.76), (-0.66, 0.76, 0.74, 0.76), (-0.66, -0.08, 0.66, -0.32)],
    // 26: FU
    &[(-0.76, -0.68, 0.76, -0.68), (0.76, -0.68, -0.56, 0.86)],
    // 27: HE
    &[(-0.84, 0.08, -0.28, -0.52), (-0.28, -0.52, 0.84, 0.62)],
    // 28: MA
    &[(-0.82, -0.64, 0.82, -0.64), (0.82, -0.64, 0.02, 0.28), (-0.46, 0.02, 0.42, 0.82)],
    // 29: MI
    &[(-0.58, -0.76, 0.62, -0.48), (-0.66, -0.10, 0.66, 0.16), (-0.74, 0.52, 0.78, 0.82)],
    // 30: MU
    &[(0.06, -0.84, -0.74, 0.68), (-0.74, 0.68, 0.66, 0.50), (0.36, 0.02, 0.82, 0.84)],
    // 31: ME
    &[(0.62, -0.86, -0.68, 0.86), (-0.54, -0.32, 0.64, 0.46)],
    // 32: MO
    &[(-0.64, -0.62, 0.64, -0.62), (-0.84, -0.02, 0.84, -0.02), (-0.08, -0.62, -0.08, 0.76), (-0.08, 0.76, 0.74, 0.76)],
    // 33: YA
    &[(-0.82, -0.16, 0.82, -0.48), (0.82, -0.48, 0.32, 0.20), (-0.34, -0.86, 0.18, 0.88)],
    // 34: YU
    &[(-0.56, -0.62, 0.56, -0.62), (0.56, -0.62, 0.42, 0.72), (-0.86, 0.72, 0.86, 0.72)],
    // 35: YO
    &[(-0.66, -0.68, 0.68, -0.68), (-0.62, 0.02, 0.68, 0.02), (-0.66, 0.74, 0.68, 0.74), (0.68, -0.68, 0.68, 0.74)],
    // 36: RA
    &[(-0.56, -0.78, 0.56, -0.78), (-0.76, -0.24, 0.76, -0.24), (0.76, -0.24, -0.26, 0.88)],
    // 37: RI
    &[(-0.46, -0.76, -0.46, 0.24), (0.46, -0.82, 0.18, 0.88)],
    // 38: RU
    &[(-0.36, -0.78, -0.76, 0.82), (0.22, -0.84, 0.22, 0.76), (0.22, 0.76, 0.86, 0.16)],
    // 39: RE
    &[(-0.44, -0.84, -0.44, 0.78), (-0.44, 0.78, 0.82, -0.10)],
    // 40: RO
    &[(-0.64, -0.66, 0.64, -0.66), (0.64, -0.66, 0.64, 0.68), (0.64, 0.68, -0.64, 0.68), (-0.64, 0.68, -0.64, -0.66)],
    // 41: WA
    &[(-0.68, -0.68, -0.68, 0.06), (-0.68, -0.68, 0.74, -0.68), (0.74, -0.68, -0.18, 0.88)],
    // 42: N
    &[(-0.68, -0.66, -0.18, -0.32), (-0.62, 0.80, 0.78, -0.52)],
    // 43: Digit 7 / Matrix slash-numeral
    &[(-0.68, -0.78, 0.68, -0.78), (0.68, -0.78, -0.28, 0.86), (-0.36, 0.06, 0.44, 0.06)],
];

fn paint_emerald_matrix_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;

    let phosphor_head = Color32::from_rgb(220, 255, 234);
    let matrix_bright = Color32::from_rgb(64, 246, 138);
    let matrix_mid = Color32::from_rgb(30, 184, 94);
    let matrix_deep = Color32::from_rgb(14, 96, 50);

    // 1. Deep CRT phosphor-black atmosphere + subtle ambient emerald glow
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(5, 14, 9), sf.a(56)),
        alpha_c(Color32::from_rgb(9, 25, 15), sf.a(48)),
    );
    let hum = 0.84 + 0.16 * organic_wave(t, 0.55, hash_range(seed, 2300, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(
        sf.right_pt(615.0, 215.0),
        sf.len(185.0),
        matrix_deep,
        ((sf.a(50) as f32) * hum).round() as u8,
        12,
    );
    canvas.push_radial_glow(
        sf.right_pt(495.0, 425.0),
        sf.len(145.0),
        matrix_mid,
        ((sf.a(24) as f32) * hum).round() as u8,
        10,
    );

    // 2. Whisper-subtle horizontal CRT scanlines
    let scan_count = 16usize;
    let scan_col = alpha_c(Color32::from_rgb(34, 128, 72), sf.a(13));
    for i in 0..scan_count {
        let y = rect.top() + rect.height() * ((i as f32 + 0.5) / scan_count as f32);
        canvas.push_rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), y), Pos2::new(rect.right(), y + 1.0)),
            scan_col,
        );
    }

    // 3. 26 Parallax Depth-Layered Japanese Katakana Streams (far, mid, near)
    // Crisp vector strokes, white-mint leading glyph with soft glow, exponential tail decay,
    // and movie-accurate ~15% gentle trailing cell mutation.
    let col_count = 26usize;
    let glyph_count = MATRIX_KATAKANA_GLYPHS.len();

    for i in 0..col_count {
        let s = 2320 + i as u64;
        let depth = i % 3; // 0=far faint tiny, 1=mid-ground, 2=crisp foreground
        let (speed_lo, speed_hi, cell_canon, depth_alpha, trail_cells) = match depth {
            0 => (0.11_f32, 0.19_f32, 10.2_f32, 0.44_f32, 6usize),
            1 => (0.18, 0.30, 14.2, 0.76, 7usize),
            _ => (0.26, 0.42, 18.6, 1.0, 8usize),
        };
        let rate = hash_range(seed, s, 0, 0, speed_lo, speed_hi);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let base_u = (i as f32 + 0.5) / (col_count as f32);
        let lane_u = (base_u + hash_range(seed, s, epoch, 2, -0.018, 0.018)).clamp(0.03, 0.97);
        let x = sf.uv(lane_u, 0.0).x;

        let cell_h = sf.len(cell_canon).max(4.8);
        let cell_w = (cell_h * 0.62).max(3.0);
        let stroke = (cell_h * 0.125).clamp(0.70, 2.05);
        let step_y = cell_h * 1.24;
        let head_y = rect.top() - cell_h + life * (rect.height() + step_y * (trail_cells as f32 + 1.2));
        let end_fade = ((1.0 - life) * 5.0).min(1.0);

        for k in 0..trail_cells {
            let cy = head_y - (k as f32) * step_y;
            if cy < rect.top() - cell_h || cy > rect.bottom() + cell_h {
                continue;
            }
            let decay = (-0.36 * (k as f32)).exp();
            let breathe =
                0.88 + 0.12 * organic_wave(t, 0.85 + (k as f32) * 0.14, (s + k as u64) as f32);
            let base_a: u8 = if k == 0 { 236 } else { 166 };
            let a = ((sf.a(base_a) as f32) * depth_alpha * decay * end_fade * breathe)
                .round()
                .clamp(0.0, 255.0) as u8;
            if a <= 3 {
                continue;
            }

            let col = if k == 0 {
                phosphor_head
            } else if k <= 2 {
                matrix_bright
            } else {
                matrix_mid
            };
            let c_draw = alpha_c(col, a);
            let p = Pos2::new(x, cy);
            let hw = cell_w * 0.48;
            let hh = cell_h * 0.44;

            // Movie-accurate gentle mutation: ~15% of trailing cells smoothly swap every 0.45-0.90s
            let mut_phase = hash_unit(seed, s, epoch, 80 + k as u64);
            let mut_step = if mut_phase < 0.16 {
                (t * hash_range(seed, s, epoch, 90 + k as u64, 1.1, 2.2)).floor() as u64
            } else {
                0
            };
            let glyph_id = (hash_u64(seed, s, epoch, 30 + k as u64)
                .wrapping_add(mut_step.wrapping_mul(7)) as usize)
                % glyph_count;

            for &(x0, y0, x1, y1) in MATRIX_KATAKANA_GLYPHS[glyph_id] {
                let pa = Pos2::new(p.x + x0 * hw, p.y + y0 * hh);
                let pb = Pos2::new(p.x + x1 * hw, p.y + y1 * hh);
                canvas.push_thick_segment(pa, pb, stroke, c_draw);
            }

            if k == 0 {
                canvas.push_radial_glow(
                    p,
                    cell_w * 2.1,
                    matrix_bright,
                    ((a as f32) * 0.38).round() as u8,
                    8,
                );
            }
        }
    }
}

// ============================================================================
// 16. StormfrontLightning - Cumulonimbus Thunderheads, Rain & Branching Bolts
// ============================================================================

// ============================================================================
// 17. AutumnMaple - Connected Maple Bough & True 5-Lobed Palmate Momiji Leaves
// ============================================================================

fn paint_autumn_maple_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;

    let maple_crimson = Color32::from_rgb(218, 52, 34);
    let maple_scarlet = Color32::from_rgb(242, 92, 42);
    let maple_orange = Color32::from_rgb(255, 146, 56);
    let maple_gold = Color32::from_rgb(248, 204, 96);
    let bark_dark = Color32::from_rgb(56, 32, 24);
    let bark_rim = Color32::from_rgb(138, 76, 46);

    // 1. Warm roasted-espresso autumn twilight sky + misty Kyoto autumn hillside (100% seamless gradient, zero orb!)
    let sun_pulse = 0.88 + 0.12 * organic_wave(t, 0.24, hash_range(seed, 2500, 0, 0, 0.0, TAU));
    let mid_y = sf.uv(0.0, 0.62).y;
    let dusk_band = alpha_c(Color32::from_rgb(96, 46, 24), sf.a((64.0 * sun_pulse) as u8));
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), mid_y)),
        alpha_c(Color32::from_rgb(26, 15, 13), sf.a(58)),
        dusk_band,
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), mid_y), rect.right_bottom()),
        dusk_band,
        alpha_c(Color32::from_rgb(44, 21, 15), sf.a(62)),
    );
    let bot_y = rect.bottom() + 1.0;
    let autumn_hills: Vec<Pos2> = [
        (-30.0, 516.0),
        (125.0, 482.0),
        (290.0, 504.0),
        (465.0, 468.0),
        (625.0, 490.0),
        (815.0, 458.0),
    ]
    .iter()
    .map(|&(x, y)| sf.cover_pt(x, y, 1.0))
    .collect();
    art_a_mountain_ridge(
        canvas,
        &autumn_hills,
        bot_y,
        alpha_c(Color32::from_rgb(48, 24, 18), sf.a(168)),
        alpha_c(Color32::from_rgb(24, 14, 12), sf.a(214)),
    );

    // 2. Bold Connected Gnarled Maple Bough entering from upper-right with synchronized breeze sway
    let sway = organic_wave(t, 0.50, hash_range(seed, 2505, 0, 0, 0.0, TAU)) * sf.len(10.0);
    let b0 = sf.top_right_pt(796.0, 96.0);
    let b1 = sf.top_right_pt(592.0, 178.0) + Vec2::new(0.0, sway * 0.55);
    let b2 = sf.top_right_pt(378.0, 146.0) + Vec2::new(0.0, sway);
    let bark_a = sf.a(236);

    // Primary bough ribbon + warm sunlit upper bark rim
    canvas.push_bezier_ribbon(
        b0,
        b1,
        b2,
        sf.len(18.0).max(4.5),
        sf.len(3.2).max(1.2),
        alpha_c(bark_dark, bark_a),
        alpha_c(bark_dark, (bark_a as f32 * 0.88) as u8),
        10,
    );
    let rim_off = Vec2::new(0.0, -sf.len(2.4));
    canvas.push_bezier_ribbon(
        b0 + rim_off,
        b1 + rim_off,
        b2 + rim_off * 0.4,
        sf.len(3.8).max(1.1),
        sf.len(1.0).max(0.55),
        alpha_c(bark_rim, sf.a(138)),
        alpha_c(maple_gold, sf.a(72)),
        8,
    );

    // 4 Mathematically Connected Child Twigs computed via quad_bezier(b0, b1, b2, attach_t)
    struct MapleTwig {
        p0: Pos2,
        p1: Pos2,
        p2: Pos2,
    }
    let twig_specs: [(f32, f32, f32, f32, f32); 4] = [
        (0.20, -56.0, 74.0, -112.0, 134.0),
        (0.42, -52.0, -56.0, -108.0, -82.0),
        (0.64, -62.0, 68.0, -124.0, 114.0),
        (0.84, -54.0, -38.0, -102.0, -52.0),
    ];
    let mut twigs = Vec::with_capacity(4);
    for (idx, &(att_t, mx, my, ex, ey)) in twig_specs.iter().enumerate() {
        let s = 2512 + idx as u64;
        let root = quad_bezier(b0, b1, b2, att_t);
        let jx = hash_range(seed, s, 0, 0, -10.0, 10.0);
        let jy = hash_range(seed, s, 0, 1, -8.0, 8.0);
        let tip_sway = sway * (0.45 + att_t * 0.80);
        let p1 = root + Vec2::new(sf.len(mx + jx * 0.5), sf.len(my + jy * 0.5) + tip_sway * 0.5);
        let p2 = root + Vec2::new(sf.len(ex + jx), sf.len(ey + jy) + tip_sway);
        let w0 = sf.len(7.0 - idx as f32 * 0.8).max(1.8);
        canvas.push_bezier_ribbon(
            root,
            p1,
            p2,
            w0,
            sf.len(1.4).max(0.75),
            alpha_c(bark_dark, bark_a),
            alpha_c(bark_rim, sf.a(168)),
            6,
        );
        twigs.push(MapleTwig { p0: root, p1, p2 });
    }

    // 3. Bold True 5-Lobed Palmate Momiji Leaves anchored directly onto the bough & 4 twigs (18 leaves)
    let leaf_palette: [(Color32, Color32); 3] = [
        (maple_crimson, maple_scarlet),
        (maple_scarlet, maple_orange),
        (maple_orange, maple_gold),
    ];
    // 6 canopy leaves along primary bough
    for i in 0..6usize {
        let lt = 0.14 + (i as f32) * 0.155;
        let s = 2520 + i as u64;
        let anchor = quad_bezier(b0, b1, b2, lt);
        let side = if i % 2 == 0 { -1.0_f32 } else { 1.0_f32 };
        let pos = anchor + Vec2::new(sf.len(hash_range(seed, s, 0, 0, -6.0, 6.0)), side * sf.len(6.0));
        let flutter = organic_wave(t, 1.45, i as f32 * 1.7) * 0.16;
        let rot = hash_range(seed, s, 0, 1, -2.5, 2.5) + flutter;
        let sz = sf.len(hash_range(seed, s, 0, 2, 18.5, 26.5)).max(6.0);
        let (cb, ct) = leaf_palette[(i + (hash_u64(seed, s, 0, 3) as usize)) % 3];
        art_b_draw_maple_leaf(canvas, pos, sz, rot, cb, ct, sf.a(228));
    }
    // 3 canopy leaves per child twig (12 leaves total)
    for (t_idx, twig) in twigs.iter().enumerate() {
        for k in 0..3usize {
            let lt = 0.42 + (k as f32) * 0.28;
            let s = 2530 + (t_idx * 4 + k) as u64;
            let pos = quad_bezier(twig.p0, twig.p1, twig.p2, lt);
            let flutter = organic_wave(t, 1.6 + k as f32 * 0.2, s as f32) * 0.20;
            let rot = hash_range(seed, s, 0, 0, -2.8, 2.8) + flutter;
            let sz = sf.len(hash_range(seed, s, 0, 1, 16.0, 23.0)).max(5.5);
            let (cb, ct) = leaf_palette[(t_idx + k) % 3];
            art_b_draw_maple_leaf(canvas, pos, sz, rot, cb, ct, sf.a(220));
        }
    }

    // 4. 16 Tumbling epoch_life 5-Lobed Palmate Maple Leaves gliding gently across the breeze
    for i in 0..16u64 {
        let s = 2550 + i;
        let rate = hash_range(seed, s, 0, 0, 0.068, 0.145);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.24, 1.06);
        let gust = hash_range(seed, s, epoch, 3, -0.44, -0.14);
        let flutter_u =
            organic_wave(t + i as f32 * 0.75, 1.25, hash_range(seed, s, epoch, 4, 0.0, TAU)) * 0.042;
        let u = start_u + gust * life + flutter_u;
        let v = -0.06 + life * 1.14;
        let pos = sf.uv(u, v);

        let fade = (life * 6.0).min(1.0) * ((1.0 - life) * 4.2).min(1.0);
        let a = ((sf.a(206) as f32) * fade).round() as u8;
        if a <= 3 {
            continue;
        }
        let rot = life * hash_range(seed, s, epoch, 5, 2.4, 5.4) + hash_range(seed, s, epoch, 6, 0.0, TAU);
        let sz = sf.len(hash_range(seed, s, epoch, 7, 10.5, 17.5)).max(4.2);
        let (cb, ct) = leaf_palette[(i as usize + (hash_u64(seed, s, epoch, 8) as usize)) % 3];
        art_b_draw_maple_leaf(canvas, pos, sz, rot, cb, ct, a);
    }
}

// ============================================================================
// 18. SolarEclipse - Totality Corona, Helmet Streamers & Symmetric Diamond Ring
// ============================================================================

fn paint_solar_eclipse_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;

    let corona_pearl = Color32::from_rgb(255, 240, 200);
    let corona_gold = Color32::from_rgb(255, 218, 134);
    let corona_silver = Color32::from_rgb(196, 218, 250);
    let chromo_crimson = Color32::from_rgb(255, 108, 78);
    let umbra_black = Color32::from_rgb(6, 6, 12);

    // 1. Deep totality indigo-black sky wash + distant twilight horizon glow
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(6, 7, 16), sf.a(56)),
        alpha_c(Color32::from_rgb(26, 20, 32), sf.a(46)),
    );

    let ec = sf.right_pt(530.0, 265.0);
    let moon_r = sf.len(60.0).max(12.0);
    let eq_tilt = -0.18_f32;
    let breathe = 0.90 + 0.10 * organic_wave(t, 0.44, hash_range(seed, 2600, 0, 0, 0.0, TAU));

    // 2. Crisp faint stars revealed during totality
    for i in 0..24u64 {
        let s = 2605 + i;
        let u = hash_range(seed, s, 0, 0, 0.03, 0.97);
        let v = hash_range(seed, s, 0, 1, 0.04, 0.95);
        let p = sf.uv(u, v);
        if p.distance(ec) < moon_r * 1.95 {
            continue;
        }
        let tw = 0.35 + 0.65 * (0.5 + 0.5 * organic_wave(t, hash_range(seed, s, 0, 2, 0.8, 2.2), i as f32));
        let a = ((sf.a(134) as f32) * tw).round() as u8;
        let r = sf.len(hash_range(seed, s, 0, 3, 0.75, 1.55)).max(0.6);
        let col = if i % 3 == 0 { corona_gold } else { corona_silver };
        if a > 4 {
            canvas.push_circle_filled(p, r, alpha_c(col, a), 6);
        }
    }

    // 3. Soft wide pearlescent silver-gold Gaussian inner corona (seamless edge dissolution)
    canvas.push_radial_glow(ec, moon_r * 3.85 * breathe, corona_silver, sf.a(22), 20);
    canvas.push_radial_glow(ec, moon_r * 2.25 * breathe, corona_gold, sf.a(68), 20);
    canvas.push_radial_glow(ec, moon_r * 1.42 * breathe, corona_pearl, sf.a(138), 20);

    // 4. Asymmetric Feathery Equatorial Helmet Streamers (smooth Bezier plasma petals)
    let streamer_specs: [(f32, f32, f32, f32, Color32); 6] = [
        (eq_tilt + 0.06, 3.65, 0.36, 0.30, corona_pearl),
        (eq_tilt - 0.16, 2.95, -0.32, 0.24, corona_silver),
        (eq_tilt + 0.24, 2.65, 0.28, 0.20, corona_gold),
        (eq_tilt + std::f32::consts::PI - 0.05, 3.45, -0.34, 0.28, corona_pearl),
        (eq_tilt + std::f32::consts::PI + 0.18, 2.85, 0.30, 0.23, corona_silver),
        (eq_tilt + std::f32::consts::PI - 0.25, 2.50, -0.26, 0.19, corona_gold),
    ];
    for (idx, &(base_a, reach_m, curve_a, w_frac, tint)) in streamer_specs.iter().enumerate() {
        let s = 2635 + idx as u64;
        let sway = organic_wave(t, 0.34 + idx as f32 * 0.05, hash_range(seed, s, 0, 0, 0.0, TAU)) * 0.09;
        let a_root = base_a + hash_range(seed, s, 0, 1, -0.06, 0.06) + sway * 0.4;
        let a_mid = a_root + curve_a * 0.55 + sway;
        let a_tip = a_root + curve_a * 0.22 + sway * 1.2;
        let reach = moon_r * reach_m * hash_range(seed, s, 0, 2, 0.92, 1.08) * breathe;
        let p0 = ec + Vec2::new(a_root.cos(), a_root.sin()) * (moon_r * 0.94);
        let p1 = ec + Vec2::new(a_mid.cos(), a_mid.sin()) * (reach * 0.56);
        let p2 = ec + Vec2::new(a_tip.cos(), a_tip.sin()) * reach;
        canvas.push_bezier_ribbon(
            p0,
            p1,
            p2,
            moon_r * w_frac,
            sf.len(1.2).max(0.5),
            alpha_c(tint, sf.a(62)),
            Color32::TRANSPARENT,
            7,
        );
    }

    // 5. Delicate Magnetic Polar Plumes (North & South fine wispy tufts)
    for pole in 0..2usize {
        let pole_base = eq_tilt + if pole == 0 { -FRAC_PI_2 } else { FRAC_PI_2 };
        for k in 0..3usize {
            let s = 2650 + (pole * 4 + k) as u64;
            let spread = (k as f32 - 1.0) * 0.24;
            let sway = organic_wave(t, 0.46 + k as f32 * 0.09, s as f32) * 0.06;
            let a0 = pole_base + spread + hash_range(seed, s, 0, 0, -0.04, 0.04);
            let a1 = a0 + spread * 0.45 + sway;
            let reach = moon_r * hash_range(seed, s, 0, 1, 1.55, 2.05) * breathe;
            let p0 = ec + Vec2::new(a0.cos(), a0.sin()) * (moon_r * 0.96);
            let p1 = ec + Vec2::new(a1.cos(), a1.sin()) * (reach * 0.65);
            let p2 = ec + Vec2::new((a1 + spread * 0.25).cos(), (a1 + spread * 0.25).sin()) * reach;
            canvas.push_bezier_ribbon(
                p0,
                p1,
                p2,
                moon_r * 0.11,
                sf.len(0.6).max(0.4),
                alpha_c(corona_silver, sf.a(54)),
                Color32::TRANSPARENT,
                5,
            );
        }
    }

    // 6. Whisper-thin glowing crimson-amber chromosphere crescent hugging the sun-ward limb
    canvas.push_ellipse_arc(
        ec,
        moon_r * 1.025,
        moon_r * 1.025,
        0.0,
        -2.98,
        -1.56,
        sf.len(3.0).max(1.1),
        alpha_c(chromo_crimson, sf.a(168)),
        16,
    );
    canvas.push_ellipse_arc(
        ec,
        moon_r * 1.015,
        moon_r * 1.015,
        0.0,
        -2.75,
        -1.82,
        sf.len(1.6).max(0.75),
        alpha_c(corona_gold, sf.a(216)),
        14,
    );

    // 7. Velvet-black lunar umbra disc cleanly occluding the center (smooth 32-gon)
    canvas.push_circle_filled(ec, moon_r, alpha_c(umbra_black, 252), 32);
    canvas.push_ellipse_arc(
        ec,
        moon_r * 1.005,
        moon_r * 1.005,
        0.0,
        0.0,
        TAU,
        sf.len(1.05).max(0.6),
        alpha_c(corona_pearl, sf.a(72)),
        28,
    );

    // 8. True Symmetric Diamond-Ring Flare at upper-left limb via push_star_flare (ZERO L-bracket bug!)
    let bead_pulse = 0.84 + 0.16 * organic_wave(t, 1.35, hash_range(seed, 2670, 0, 0, 0.0, TAU));
    let bead_dir = Vec2::new(-0.72, -0.69).normalized();
    let bead = ec + bead_dir * moon_r;
    canvas.push_radial_glow(
        bead,
        moon_r * 0.82 * bead_pulse,
        corona_gold,
        ((sf.a(158) as f32) * bead_pulse).round() as u8,
        14,
    );
    canvas.push_radial_glow(
        bead,
        moon_r * 0.36 * bead_pulse,
        Color32::WHITE,
        ((sf.a(228) as f32) * bead_pulse).round() as u8,
        10,
    );
    // Primary symmetric 4-point diffraction burst
    canvas.push_star_flare(
        bead,
        sf.len(68.0) * bead_pulse,
        sf.len(50.0) * bead_pulse,
        sf.len(3.4).max(1.2),
        -0.30,
        alpha_c(Color32::WHITE, sf.a(252)),
        alpha_c(corona_pearl, ((sf.a(234) as f32) * bead_pulse).round() as u8),
    );
    // Secondary rotated 4-point optical ice-gold glare (authentic 8-ray lens diffraction)
    canvas.push_star_flare(
        bead,
        sf.len(34.0) * bead_pulse,
        sf.len(26.0) * bead_pulse,
        sf.len(2.0).max(0.85),
        -0.30 + FRAC_PI_2 * 0.5,
        alpha_c(Color32::WHITE, sf.a(228)),
        alpha_c(corona_silver, ((sf.a(168) as f32) * bead_pulse).round() as u8),
    );

    // 9. Whisper-faint coronal solar-wind motes drifting outward across unique epochs
    for i in 0..10u64 {
        let s = 2680 + i;
        let rate = hash_range(seed, s, 0, 0, 0.08, 0.18);
        let (epoch, life) = epoch_life(t, rate, hash_unit(seed, s, 0, 1));
        let side = if i % 2 == 0 { 0.0_f32 } else { std::f32::consts::PI };
        let ang = eq_tilt + side + hash_range(seed, s, epoch, 2, -0.45, 0.45);
        let dist = moon_r * (1.18 + life * hash_range(seed, s, epoch, 3, 1.5, 2.8));
        let p = ec + Vec2::new(ang.cos(), ang.sin()) * dist;
        let fade = (life * 5.0).min(1.0) * ((1.0 - life) * 3.5).min(1.0);
        let a = ((sf.a(132) as f32) * fade).round() as u8;
        if a > 3 {
            let col = if i % 2 == 0 { corona_gold } else { corona_silver };
            canvas.push_circle_filled(p, sf.len(1.5).max(0.75), alpha_c(col, a), 6);
        }
    }
}

// ============================================================================
// 19. RetroSynth - Chord-Sliced Outrun Sun, Wireframe Peaks & 1/z Laser Grid
// ============================================================================

fn paint_retro_synth_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;

    let sun_gold = Color32::from_rgb(255, 214, 78);
    let sun_coral = Color32::from_rgb(255, 114, 88);
    let neon_magenta = Color32::from_rgb(255, 58, 168);
    let laser_cyan = Color32::from_rgb(82, 232, 255);
    let peak_lit = Color32::from_rgb(36, 16, 68);
    let peak_dark = Color32::from_rgb(20, 10, 42);

    let hy = sf.cover_pt(390.0, 355.0, 0.62).y.clamp(rect.top() + 8.0, rect.bottom() - 8.0);
    let sun_r = sf.len(76.0).max(12.0);
    let sun_x = sf.center_pt(510.0, 320.0).x;
    let sun_c = Pos2::new(sun_x, hy - sun_r * 0.44);

    // 1. Iconic 80s Outrun indigo-violet dusk sky + dark synth grid floor
    let sky_rect = Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), hy));
    let floor_rect = Rect::from_min_max(Pos2::new(rect.left(), hy), rect.right_bottom());
    canvas.push_vertical_gradient_rect(
        sky_rect,
        alpha_c(Color32::from_rgb(14, 8, 36), sf.a(58)),
        alpha_c(Color32::from_rgb(94, 24, 84), sf.a(68)),
    );
    canvas.push_vertical_gradient_rect(
        floor_rect,
        alpha_c(Color32::from_rgb(24, 10, 44), sf.a(62)),
        alpha_c(Color32::from_rgb(10, 6, 22), sf.a(54)),
    );

    // Crisp high stars above the Outrun horizon
    for i in 0..18u64 {
        let s = 2700 + i;
        let u = hash_range(seed, s, 0, 0, 0.03, 0.97);
        let v = hash_range(seed, s, 0, 1, 0.04, 0.44);
        let p = sf.uv(u, v);
        if p.y >= hy - sf.len(18.0) || p.distance(sun_c) < sun_r * 1.15 {
            continue;
        }
        let tw = 0.42 + 0.58 * (0.5 + 0.5 * organic_wave(t, hash_range(seed, s, 0, 2, 0.9, 2.4), i as f32));
        let a = ((sf.a(148) as f32) * tw).round() as u8;
        let col = if i % 3 == 0 { laser_cyan } else { Color32::from_rgb(255, 226, 248) };
        if a > 4 {
            canvas.push_circle_filled(p, sf.len(1.3).max(0.65), alpha_c(col, a), 6);
        }
    }

    // 2. Soft magenta-amber horizon bloom behind the sun
    let sun_pulse = 0.92 + 0.08 * organic_wave(t, 0.42, hash_range(seed, 2705, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(sun_c, sun_r * 2.45 * sun_pulse, neon_magenta, sf.a(66), 18);
    canvas.push_radial_glow(sun_c, sun_r * 1.45 * sun_pulse, sun_coral, sf.a(72), 16);

    // 3. Crisp Chord-Sliced Outrun Neon Sun (push_sliced_circle_band - ZERO dark-bar overpaint!)
    let sun_a = sf.a(228);
    let sun_grad = |frac: f32| -> Color32 {
        let f = frac.clamp(0.0, 1.0);
        let rgb = if f < 0.48 {
            lerp_color32(sun_gold, sun_coral, f / 0.48)
        } else {
            lerp_color32(sun_coral, neon_magenta, (f - 0.48) / 0.52)
        };
        alpha_c(rgb, sun_a)
    };
    // Upper solid dome (two smooth chord bands: 0..0.28 and 0.28..0.52 of diameter)
    let bands: [(f32, f32); 8] = [
        (0.00, 0.28),
        (0.28, 0.50),
        (0.525, 0.615),
        (0.648, 0.720),
        (0.760, 0.816),
        (0.862, 0.902),
        (0.946, 0.974),
        (0.988, 1.000),
    ];
    for &(f0, f1) in &bands {
        let y_top = sun_c.y - sun_r + f0 * (sun_r * 2.0);
        let y_bot = (sun_c.y - sun_r + f1 * (sun_r * 2.0)).min(hy);
        if y_bot > y_top + 0.35 {
            canvas.push_sliced_circle_band(
                sun_c,
                sun_r,
                y_top,
                y_bot,
                sun_grad(f0),
                sun_grad(f1),
            );
        }
    }

    // 4. Dual-Tone Faceted Wireframe Mountain Peaks flanking the sun along the horizon
    let mountain_peaks: [(f32, f32, f32); 9] = [
        (35.0, 62.0, 74.0),
        (115.0, 96.0, 92.0),
        (206.0, 72.0, 80.0),
        (292.0, 108.0, 94.0),
        (376.0, 56.0, 68.0),
        (638.0, 68.0, 74.0),
        (698.0, 104.0, 88.0),
        (752.0, 76.0, 68.0),
        (788.0, 58.0, 56.0),
    ];
    let ridge_w = sf.len(1.3).max(0.75);
    let strut_w = sf.len(0.85).max(0.55);
    for (idx, &(px, h_base, hw_base)) in mountain_peaks.iter().enumerate() {
        let s = 2715 + idx as u64;
        let h = sf.clen(h_base * hash_range(seed, s, 0, 0, 0.88, 1.14));
        let hw = sf.clen(hw_base);
        let apex_x = sf.cover_pt(px, 355.0, 0.62).x;
        let apex = Pos2::new(apex_x, (hy - h).max(rect.top() + 8.0));
        let bl = Pos2::new(apex_x - hw, hy);
        let br = Pos2::new(apex_x + hw, hy);
        let bm = Pos2::new(apex_x + hw * hash_range(seed, s, 0, 1, -0.22, 0.22), hy);

        let sun_on_right = apex_x < sun_x;
        let (col_l, col_r, edge_l, edge_r) = if sun_on_right {
            (
                alpha_c(peak_dark, sf.a(236)),
                alpha_c(peak_lit, sf.a(236)),
                alpha_c(neon_magenta, sf.a(158)),
                alpha_c(laser_cyan, sf.a(184)),
            )
        } else {
            (
                alpha_c(peak_lit, sf.a(236)),
                alpha_c(peak_dark, sf.a(236)),
                alpha_c(laser_cyan, sf.a(184)),
                alpha_c(neon_magenta, sf.a(158)),
            )
        };
        canvas.push_convex_poly_solid(&[apex, bm, bl], col_l);
        canvas.push_convex_poly_solid(&[apex, br, bm], col_r);
        canvas.push_thick_segment(bl, apex, ridge_w, edge_l);
        canvas.push_thick_segment(apex, br, ridge_w, edge_r);
        canvas.push_thick_segment_gradient(
            apex,
            alpha_c(laser_cyan, sf.a(118)),
            bm,
            alpha_c(neon_magenta, sf.a(48)),
            strut_w,
            strut_w,
        );
    }

    // 5. Perspective-Foreshortened Scrolling 1/z Outrun Laser Grid
    // Glowing horizon laser beam
    canvas.push_thick_segment(
        Pos2::new(rect.left(), hy),
        Pos2::new(rect.right(), hy),
        sf.len(4.2).max(1.8),
        alpha_c(neon_magenta, sf.a(72)),
    );
    canvas.push_thick_segment(
        Pos2::new(rect.left(), hy),
        Pos2::new(rect.right(), hy),
        sf.len(1.5).max(0.85),
        alpha_c(Color32::from_rgb(255, 196, 232), sf.a(216)),
    );

    let floor_h = (rect.bottom() - hy).max(4.0);
    let z_near = 1.0_f32;
    let z_far = 9.0_f32;
    let inv_near = 1.0 / z_near;
    let inv_far = 1.0 / z_far;
    let project_z = |z: f32| -> f32 {
        ((1.0 / z.max(z_near) - inv_far) / (inv_near - inv_far)).clamp(0.0, 1.0)
    };

    // Outward radiating perspective grid lines from vanishing point
    let vp = Pos2::new(sun_x, hy);
    let ray_count = 13usize;
    for r in 0..ray_count {
        let lane = (r as f32 / (ray_count - 1) as f32) * 2.8 - 1.4;
        let dst = Pos2::new(vp.x + lane * rect.width() * 0.92, rect.bottom() + 2.0);
        canvas.push_thick_segment_gradient(
            vp,
            alpha_c(neon_magenta, sf.a(76)),
            dst,
            alpha_c(laser_cyan, sf.a(144)),
            sf.len(0.75).max(0.55),
            sf.len(1.5).max(0.85),
        );
    }

    // Scrolling 1/z horizontal scan-rails approaching the viewer smoothly
    let rail_count = 9usize;
    let scroll = (t * 0.68).fract();
    for i in 0..rail_count {
        let frac = ((i as f32) + scroll) / (rail_count as f32); // 0=horizon, 1=foreground
        let z = z_far - frac * (z_far - z_near);
        let proj = project_z(z);
        let y = hy + floor_h * proj;
        let fade = (frac * 3.2).min(1.0);
        let col = lerp_color32(neon_magenta, laser_cyan, proj * 0.45);
        let a = ((sf.a(142) as f32) * (0.28 + 0.72 * proj) * fade).round() as u8;
        if a > 3 {
            canvas.push_thick_segment(
                Pos2::new(rect.left(), y),
                Pos2::new(rect.right(), y),
                sf.len(0.75 + proj * 1.15).max(0.6),
                alpha_c(col, a),
            );
        }
    }

    // 6. Epoch-hashed neon horizon pulse glints racing toward the viewer along grid lanes
    for i in 0..8u64 {
        let s = 2750 + i;
        let rate = hash_range(seed, s, 0, 0, 0.24, 0.48);
        let (epoch, life) = epoch_life(t, rate, hash_unit(seed, s, 0, 1));
        let lane = hash_range(seed, s, epoch, 2, -1.1, 1.1);
        let z = z_far - life * (z_far - z_near);
        let proj = project_z(z);
        let p = Pos2::new(vp.x + lane * rect.width() * 0.85 * proj, hy + floor_h * proj);
        let fade = (life * 4.5).min(1.0) * ((1.0 - life) * 3.5).min(1.0);
        let a = ((sf.a(196) as f32) * fade).round() as u8;
        if a > 4 {
            let col = if i % 2 == 0 { sun_gold } else { laser_cyan };
            canvas.push_radial_glow(p, sf.len(5.0 + proj * 7.0).max(2.5), col, ((a as f32) * 0.52) as u8, 8);
            canvas.push_circle_filled(p, sf.len(1.3 + proj * 1.5).max(0.8), alpha_c(Color32::WHITE, a), 6);
        }
    }
}

// ============================================================================
// 20. MidnightRain - Lo-Fi Rain-Soaked Window, True 24-gon Bokeh & Puddle Ripples
// ============================================================================

fn paint_midnight_rain_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;

    let lamp_amber = Color32::from_rgb(255, 194, 108);
    let lamp_peach = Color32::from_rgb(248, 146, 86);
    let mist_cyan = Color32::from_rgb(120, 194, 242);
    let rain_silver = Color32::from_rgb(210, 232, 248);

    // 1. Cozy rain-soaked midnight slate atmospheric sky + wet reflective lower sill
    let sill_y = sf.cover_pt(390.0, 446.0, 0.77).y.clamp(rect.top() + 12.0, rect.bottom() - 8.0);
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), sill_y)),
        alpha_c(Color32::from_rgb(12, 19, 32), sf.a(54)),
        alpha_c(Color32::from_rgb(26, 36, 56), sf.a(48)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), sill_y), rect.right_bottom()),
        alpha_c(Color32::from_rgb(16, 24, 38), sf.a(62)),
        alpha_c(Color32::from_rgb(10, 15, 24), sf.a(54)),
    );

    // 2. Subtle distant rainy city window silhouette band along the lower horizon
    let bldg_col = alpha_c(Color32::from_rgb(14, 20, 34), sf.a(168));
    let bldgs: [(f32, f32, f32); 10] = [
        (0.0, 76.0, 82.0),
        (72.0, 148.0, 118.0),
        (144.0, 212.0, 68.0),
        (208.0, 294.0, 134.0),
        (290.0, 368.0, 92.0),
        (364.0, 444.0, 110.0),
        (440.0, 524.0, 142.0),
        (520.0, 598.0, 86.0),
        (594.0, 686.0, 128.0),
        (682.0, 780.0, 96.0),
    ];
    for (idx, &(x0, x1, h_base)) in bldgs.iter().enumerate() {
        let s = 2800 + idx as u64;
        let h = sf.clen(h_base * hash_range(seed, s, 0, 0, 0.85, 1.15));
        let xl = sf.cover_pt(x0, 446.0, 0.77).x;
        let xr = sf.cover_pt(x1, 446.0, 0.77).x;
        let top_y = (sill_y - h).max(rect.top() + 8.0);
        canvas.push_rect_filled(
            Rect::from_min_max(Pos2::new(xl, top_y), Pos2::new(xr, sill_y)),
            bldg_col,
        );
        // Tiny warm misty apartment window light speck inside silhouette
        let wx = xl + (xr - xl) * hash_range(seed, s, 0, 1, 0.26, 0.74);
        let wy = top_y + (sill_y - top_y) * hash_range(seed, s, 0, 2, 0.22, 0.72);
        let ww = sf.len(3.4).max(1.4);
        let wh = sf.len(4.6).max(1.8);
        let w_col = if idx % 3 == 0 { mist_cyan } else { lamp_amber };
        let w_tw = 0.72 + 0.28 * organic_wave(t, 0.35 + idx as f32 * 0.08, idx as f32 * 1.9);
        canvas.push_rect_filled(
            Rect::from_center_size(Pos2::new(wx, wy), Vec2::new(ww, wh)),
            alpha_c(w_col, ((sf.a(72) as f32) * w_tw).round() as u8),
        );
    }

    // 3. Authentic Optical Out-of-Focus Streetlamp Bokeh (smooth 24-gon translucent discs with soft rim, zero bulls-eye rings!)
    let bokeh_specs: [(f32, f32, f32, usize); 9] = [
        (175.0, 298.0, 20.0, 1),
        (298.0, 252.0, 26.0, 0),
        (414.0, 334.0, 18.0, 2),
        (492.0, 232.0, 32.0, 0),
        (560.0, 320.0, 24.0, 1),
        (622.0, 266.0, 36.0, 0),
        (688.0, 206.0, 22.0, 2),
        (718.0, 322.0, 28.0, 1),
        (544.0, 182.0, 16.0, 0),
    ];
    for (idx, &(bx, by, br, c_kind)) in bokeh_specs.iter().enumerate() {
        let s = 2820 + idx as u64;
        let jx = hash_range(seed, s, 0, 0, -22.0, 22.0);
        let jy = hash_range(seed, s, 0, 1, -16.0, 16.0);
        let drift = organic_wave(t, 0.20 + idx as f32 * 0.04, hash_range(seed, s, 0, 2, 0.0, TAU)) * sf.len(7.0);
        let pulse = 0.80 + 0.20 * organic_wave(t, 0.40 + idx as f32 * 0.08, idx as f32 * 1.3);
        let p = sf.right_pt(bx + jx, by + jy) + Vec2::new(drift, 0.0);
        let r = sf.len(br * hash_range(seed, s, 0, 3, 0.88, 1.15)).max(5.0);
        let col = match c_kind {
            0 => lamp_amber,
            1 => mist_cyan,
            _ => lamp_peach,
        };
        // Whisper-soft fog scatter + uniform optical bokeh disc + delicate optical bright lens rim
        canvas.push_radial_glow(p, r * 1.65, col, ((sf.a(20) as f32) * pulse).round() as u8, 14);
        canvas.push_circle_filled(p, r, alpha_c(col, ((sf.a(30) as f32) * pulse).round() as u8), 24);
        canvas.push_circle_stroke(
            p,
            r * 0.96,
            sf.len(1.15).max(0.65),
            alpha_c(col, ((sf.a(44) as f32) * pulse).round() as u8),
            24,
        );

        // Soft feathered wet-street reflection smear beneath hero lamps on lower sill
        if idx == 3 || idx == 5 || idx == 7 {
            let ref_w = r * 0.95;
            let top_mid = Pos2::new(p.x, sill_y);
            let bot_mid = Pos2::new(p.x, rect.bottom());
            let ref_col = alpha_c(col, ((sf.a(30) as f32) * pulse).round() as u8);
            art_a_feathered_ribbon(
                canvas,
                &[(top_mid, ref_w, ref_col), (bot_mid, ref_w * 1.4, Color32::TRANSPARENT)],
            );
        }
    }

    // 4. Crisp Fine Angled Rain Streaks catching streetlamp light (34 isotropic-angle streaks)
    let rain_dir = Vec2::new(-0.14, 0.99).normalized();
    for i in 0..34u64 {
        let s = 2850 + i;
        let rate = hash_range(seed, s, 0, 0, 0.34, 0.70);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.03, 1.10);
        let origin = Pos2::new(sf.uv(start_u, 0.0).x, rect.top() - sf.len(32.0));
        let travel = (rect.height() + sf.len(68.0)) / rain_dir.y;
        let head = origin + rain_dir * (life * travel);
        let streak_len = sf.len(hash_range(seed, s, epoch, 3, 30.0, 56.0)).max(10.0);
        let tail = head - rain_dir * streak_len;

        let fade = (life * 6.0).min(1.0) * ((1.0 - life) * 5.0).min(1.0);
        let a = ((sf.a(118) as f32) * fade).round() as u8;
        if a > 3 {
            let tint = if i % 4 == 0 { lamp_amber } else { rain_silver };
            canvas.push_thick_segment_gradient(
                tail,
                Color32::TRANSPARENT,
                head,
                alpha_c(tint, a),
                0.45,
                sf.len(1.0).max(0.6),
            );
        }
    }

    // 5. Expanding Concentric Puddle Ripple Rings (horizontal foreshortened ovals ry = rx * 0.28)
    for r_idx in 0..7u64 {
        let s = 2890 + r_idx;
        let rate = hash_range(seed, s, 0, 0, 0.16, 0.28);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let ru = hash_range(seed, s, epoch, 2, 0.10, 0.92);
        let rv_local = hash_range(seed, s, epoch, 3, 0.16, 0.86);
        let center = Pos2::new(
            sf.uv(ru, 0.0).x,
            sill_y + (rect.bottom() - sill_y) * rv_local,
        );
        let max_rx = sf.len(hash_range(seed, s, epoch, 4, 28.0, 46.0)).max(8.0);
        let col = if r_idx % 2 == 0 { mist_cyan } else { lamp_amber };

        // Primary outer expanding oval ripple
        let rx0 = max_rx * (0.14 + life * 0.86);
        let ry0 = rx0 * 0.28;
        let fade0 = (life * 5.0).min(1.0) * (1.0 - life).powf(1.35);
        let a0 = ((sf.a(114) as f32) * fade0).round() as u8;
        if a0 > 3 {
            canvas.push_ellipse_arc(
                center,
                rx0,
                ry0,
                0.0,
                0.0,
                TAU,
                sf.len(1.05).max(0.6),
                alpha_c(col, a0),
                14,
            );
        }

        // Delayed concentric inner echo ring
        if life > 0.20 {
            let l1 = ((life - 0.20) / 0.80).clamp(0.0, 1.0);
            let rx1 = max_rx * (0.10 + l1 * 0.64);
            let ry1 = rx1 * 0.28;
            let fade1 = (l1 * 5.0).min(1.0) * (1.0 - l1).powf(1.5);
            let a1 = ((sf.a(82) as f32) * fade1).round() as u8;
            if a1 > 3 {
                canvas.push_ellipse_arc(
                    center,
                    rx1,
                    ry1,
                    0.0,
                    0.0,
                    TAU,
                    sf.len(0.85).max(0.55),
                    alpha_c(col, a1),
                    12,
                );
            }
        }
    }
}


// ============================================================================
// 3D Volumetric Perspective Themes & Grounded Neo-Tokyo Urban Canyon
// ============================================================================
// ============================================================================
// OxideStrap 3D Volumetric Perspective Vector Backdrops (8 Upgraded Themes)
// Standalone Rust fragment for direct inclusion into `src/ui/themes.rs`.
// All private helpers are prefixed with `vol3d_` to guarantee zero symbol clashes.
// ============================================================================

/// Shared 3D perspective projection camera relative to an explicit screen vanishing point `vp`.
/// `+world_x` is right, `+world_y` is UP, and `world_z > 0.5` is depth into the screen.
/// Returns `(projected_screen_pos, inv_z)`.
#[inline]
fn vol3d_project_from_vp(
    sf: SceneFrame,
    vp: Pos2,
    world_x: f32,
    world_y: f32,
    world_z: f32,
    focal: f32,
) -> (Pos2, f32) {
    let z = world_z.max(0.5);
    let inv_z = 1.0 / z;
    let scale = sf.len(focal) * inv_z;
    (
        Pos2::new(vp.x + world_x * scale, vp.y - world_y * scale),
        inv_z,
    )
}

/// Shared 3D perspective camera helper anchored via `SceneFrame::bot_center_pt(vx_vp, vy_vp)`.
/// `+world_y` is UP, `world_z > 0.5` is depth into screen. Returns `(Pos2, inv_z)`.
#[inline]
fn vol3d_project(
    sf: SceneFrame,
    vx_vp: f32,
    vy_vp: f32,
    world_x: f32,
    world_y: f32,
    world_z: f32,
    focal: f32,
) -> (Pos2, f32) {
    let vp = sf.bot_center_pt(vx_vp, vy_vp);
    vol3d_project_from_vp(sf, vp, world_x, world_y, world_z, focal)
}

/// Exact 3D optical view-grazing column density factor for volumetric sheets & curtains:
/// `view_dir = normalize(X, Z)`, `tan_dir = normalize(dX, dZ)`, `(|view.dot(tan)|)^power`.
/// Peaks dramatically wherever a 3D curtain folds edge-on toward the viewer.
#[inline]
fn vol3d_grazing_factor(x: f32, z: f32, dx: f32, dz: f32, power: f32) -> f32 {
    let vlen = (x * x + z * z).sqrt().max(1e-4);
    let tlen = (dx * dx + dz * dz).sqrt().max(1e-4);
    let dot = ((x * dx + z * dz) / (vlen * tlen)).abs().clamp(0.0, 1.0);
    dot.powf(power)
}

/// Emits a single `/--\` plateau-Gaussian 3D volumetric aurora plasma plume aligned along the
/// geomagnetic field line toward `corona_pt`, using a shared-vertex `4 x 6` grid (`24` verts!)
/// when inside `safe_inner` so 46+ overlapping plumes per curtain fuse into pure silky 3D gas!
#[allow(clippy::too_many_arguments)]
fn vol3d_aurora_plume(
    canvas: &mut RoundedClipCanvas,
    base_pt: Pos2,
    corona_pt: Pos2,
    fringe_len: f32,
    core_h: f32,
    mid_h: f32,
    top_h: f32,
    hw_base: f32,
    c_fringe: Color32,
    c_core: Color32,
    c_mid: Color32,
    c_top: Color32,
) {
    if hw_base < 0.6 || (c_core.a() == 0 && c_mid.a() == 0) {
        return;
    }
    let to_zenith = corona_pt - base_pt;
    let dlen = to_zenith.length();
    let up = if dlen > 1.0 {
        to_zenith / dlen
    } else {
        Vec2::new(0.0, -1.0)
    };
    let perp = Vec2::new(-up.y, up.x);
    let zero = Color32::TRANSPARENT;

    let stations: [(Pos2, f32, Color32); 6] = [
        (base_pt - up * fringe_len, hw_base * 0.88, zero),
        (base_pt, hw_base * 0.96, c_fringe),
        (base_pt + up * core_h, hw_base * 1.05, c_core),
        (base_pt + up * mid_h, hw_base * 1.18, c_mid),
        (base_pt + up * top_h, hw_base * 1.34, c_top),
        (base_pt + up * (top_h * 1.36), hw_base * 1.48, zero),
    ];

    // Check bounding box for shared-vertex `4 x 6 = 24` fast path inside safe non-corner interior
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(pt, hw, _) in &stations {
        for &s in &[-1.0_f32, 1.0_f32] {
            let p = pt + perp * (hw * s);
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
    }
    if max_x <= canvas.bounds.left()
        || min_x >= canvas.bounds.right()
        || max_y <= canvas.bounds.top()
        || min_y >= canvas.bounds.bottom()
    {
        return;
    }

    if canvas.safe_inner.is_positive()
        && min_x >= canvas.safe_inner.left()
        && max_x <= canvas.safe_inner.right()
        && min_y >= canvas.safe_inner.top()
        && max_y <= canvas.safe_inner.bottom()
    {
        let base = canvas.mesh.vertices.len() as u32;
        for &(pt, hw, col) in &stations {
            let hp = hw * 0.28;
            canvas.mesh.vertices.push(Vertex { pos: pt - perp * hw, uv: WHITE_UV, color: zero });
            canvas.mesh.vertices.push(Vertex { pos: pt - perp * hp, uv: WHITE_UV, color: col });
            canvas.mesh.vertices.push(Vertex { pos: pt + perp * hp, uv: WHITE_UV, color: col });
            canvas.mesh.vertices.push(Vertex { pos: pt + perp * hw, uv: WHITE_UV, color: zero });
        }
        for r in 0..5u32 {
            let r0 = base + r * 4;
            let r1 = r0 + 4;
            for c in 0..3u32 {
                canvas.mesh.indices.push(r0 + c);
                canvas.mesh.indices.push(r0 + c + 1);
                canvas.mesh.indices.push(r1 + c + 1);
                canvas.mesh.indices.push(r0 + c);
                canvas.mesh.indices.push(r1 + c + 1);
                canvas.mesh.indices.push(r1 + c);
            }
        }
        return;
    }

    // Exact rounded-corner polygon-clipping fallback for plumes touching viewport borders
    for r in 0..5usize {
        let (pa, hwa, ca) = stations[r];
        let (pb, hwb, cb) = stations[r + 1];
        if ca.a() == 0 && cb.a() == 0 {
            continue;
        }
        let hpa = hwa * 0.28;
        let hpb = hwb * 0.28;
        canvas.push_quad(pa - perp * hwa, zero, pa - perp * hpa, ca, pb - perp * hpb, cb, pb - perp * hwb, zero);
        canvas.push_quad(pa - perp * hpa, ca, pa + perp * hpa, ca, pb + perp * hpb, cb, pb - perp * hpb, cb);
        canvas.push_quad(pa + perp * hpa, ca, pa + perp * hwa, zero, pb + perp * hwb, zero, pb + perp * hpb, cb);
    }
}

// ============================================================================
// 1. NordicAurora - Photorealistic 3D Volumetric Serpentine Aurora & Lofoten Fjord
// ============================================================================
fn paint_nordic_aurora_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let oxy_emerald = Color32::from_rgb(44, 238, 152);
    let fold_mint = Color32::from_rgb(182, 255, 226);
    let glacial_teal = Color32::from_rgb(38, 196, 224);
    let crown_violet = Color32::from_rgb(136, 78, 228);
    let rim_rose = Color32::from_rgb(230, 126, 200);

    // Unified isotropic `bot_center_pt` camera for BOTH 3D aurora AND opaque fjord mountains!
    let vp_vx = 386.0_f32;
    let vp_vy = 408.0_f32;
    let focal = 326.0_f32;
    let corona_pt = sf.bot_center_pt(404.0, -340.0);
    let fjord_y = sf.bot_center_pt(390.0, 526.0).y;
    // Highest alpine peak sits at vy >= 436.0; aurora fringe is strictly clamped <= 398.0!
    let max_aurora_y = sf.bot_center_pt(390.0, 398.0).y;

    // 1. Seamless multi-band polar night sky wash (ZERO circular radial-glow Mach-band rings!)
    let mid_sky_y = sf.bot_center_pt(390.0, 210.0).y;
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), mid_sky_y)),
        alpha_c(Color32::from_rgb(6, 10, 24), sf.a(116)),
        alpha_c(Color32::from_rgb(12, 26, 42), sf.a(124)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), mid_sky_y), Pos2::new(rect.right(), fjord_y + 2.0)),
        alpha_c(Color32::from_rgb(12, 26, 42), sf.a(124)),
        alpha_c(Color32::from_rgb(14, 36, 48), sf.a(138)),
    );

    // 2. Pinpoint polar starfield strictly in the upper sky above the mountain horizon
    let star_white = Color32::from_rgb(230, 244, 255);
    for idx in 0..26usize {
        let su = hash_range(seed, 601, 0, idx as u64, 0.02, 0.98);
        let sv = hash_range(seed, 602, 0, idx as u64, 0.03, 0.63);
        let pos = sf.uv(su, sv);
        if pos.y >= max_aurora_y {
            continue;
        }
        let ph = hash_range(seed, 603, 0, idx as u64, 0.0, TAU);
        let freq = hash_range(seed, 604, 0, idx as u64, 1.1, 2.5);
        let tw = 0.55 + 0.45 * (t * freq + ph).sin();
        let r = sf.len(hash_range(seed, 605, 0, idx as u64, 0.75, 1.40)).max(0.65);
        let col = if idx % 5 == 0 {
            Color32::from_rgb(184, 228, 255)
        } else {
            star_white
        };
        canvas.push_circle_filled(
            pos,
            r,
            alpha_c(col, sf.a((176.0 * tw).round() as u8)),
            6,
        );
    }

    // 3. Genuine 3D Volumetric Serpentine Aurora Borealis Curtains (46 dense `/--\` Gaussian plumes
    // per curtain -- ZERO horizontal wire across ray bottoms, ZERO vertical comb-teeth!)
    struct VolumetricCurtain {
        z_far: f32,
        z_near: f32,
        x_far: f32,
        x_near: f32,
        y_far: f32,
        y_near: f32,
        x_amp: f32,
        z_amp: f32,
        h_scale: f32,
        speed: f32,
        freq: f32,
        alpha_scale: f32,
        stream: u64,
    }

    let curtains = [
        VolumetricCurtain {
            z_far: 9.0,
            z_near: 4.3,
            x_far: -11.4,
            x_near: 10.2,
            y_far: 0.78,
            y_near: 1.42,
            x_amp: 2.30,
            z_amp: 0.55,
            h_scale: 1.95,
            speed: 0.40,
            freq: 4.6,
            alpha_scale: 0.52,
            stream: 610,
        },
        VolumetricCurtain {
            z_far: 8.4,
            z_near: 1.74,
            x_far: 3.8,
            x_near: -3.4,
            y_far: 0.58,
            y_near: 1.14,
            x_amp: 2.85,
            z_amp: 0.72,
            h_scale: 2.15,
            speed: 0.52,
            freq: 5.5,
            alpha_scale: 0.80,
            stream: 611,
        },
        VolumetricCurtain {
            z_far: 7.6,
            z_near: 1.98,
            x_far: -3.6,
            x_near: 4.1,
            y_far: 0.68,
            y_near: 1.24,
            x_amp: 2.45,
            z_amp: 0.60,
            h_scale: 1.92,
            speed: 0.60,
            freq: 5.9,
            alpha_scale: 0.68,
            stream: 612,
        },
    ];

    const PLUMES: usize = 46;
    let mut mirror_x = [0.0_f32; 9];
    let mut mirror_i = [0.0_f32; 9];

    for (ci, cur) in curtains.iter().enumerate() {
        let ph1 = hash_range(seed, cur.stream, 0, 0, 0.0, TAU);
        let ph2 = hash_range(seed, cur.stream, 0, 1, 0.0, TAU);

        let mut wx = [0.0_f32; PLUMES];
        let mut wz = [0.0_f32; PLUMES];
        let mut wy_b = [0.0_f32; PLUMES];
        let mut base_pts = [Pos2::ZERO; PLUMES];
        let mut inv_zs = [0.0_f32; PLUMES];

        for i in 0..PLUMES {
            let s = i as f32 / (PLUMES - 1) as f32;
            let z_lin = cur.z_far + (cur.z_near - cur.z_far) * s;
            let amp_env = 0.45 + 0.75 * s;
            let wave1 = (s * cur.freq - t * cur.speed + ph1).sin();
            let wave2 = (s * (cur.freq * 1.58) + t * (cur.speed * 0.72) + ph2).cos();
            let z = (z_lin + (wave2 * 0.65 + wave1 * 0.35) * cur.z_amp * amp_env).max(1.68);
            let x_lin = cur.x_far + (cur.x_near - cur.x_far) * s;
            let x = x_lin + (wave1 * 0.70 + wave2 * 0.30) * cur.x_amp * amp_env;
            let y_und = (s * 4.4 - t * (cur.speed * 0.8) + ph1).sin() * 0.08;
            let yb = (cur.y_far + (cur.y_near - cur.y_far) * s + y_und).max(0.48);

            wx[i] = x;
            wz[i] = z;
            wy_b[i] = yb;
            let (mut pb, iz) = vol3d_project(sf, vp_vx, vp_vy, x, yb, z, focal);
            let fl = (sf.len(34.0) * iz).clamp(sf.len(4.5), sf.len(17.0));
            if pb.y + fl > max_aurora_y {
                pb.y = max_aurora_y - fl;
            }
            base_pts[i] = pb;
            inv_zs[i] = iz;
        }

        let mut order = [0usize; PLUMES];
        for (idx, slot) in order.iter_mut().enumerate() {
            *slot = idx;
        }
        order.sort_by(|&a, &b| wz[b].total_cmp(&wz[a]));

        for &i in &order {
            let s = i as f32 / (PLUMES - 1) as f32;
            let i_prev = i.saturating_sub(1);
            let i_next = (i + 1).min(PLUMES - 1);
            let dx = wx[i_next] - wx[i_prev];
            let dz = wz[i_next] - wz[i_prev];
            let grazing = vol3d_grazing_factor(wx[i], wz[i], dx, dz, 1.40);
            let ray_ripple = 0.74
                + 0.26 * (s * 26.0 - t * (cur.speed * 2.4) + ph1).sin()
                + 0.16 * (s * 43.0 + t * (cur.speed * 1.6) + ph2).cos();
            let taper_ends = art_a_smoothstep(0.0, 0.14, s) * (1.0 - art_a_smoothstep(0.86, 1.0, s));
            let atmo_trans = art_a_smoothstep(9.8, 3.6, wz[i]) * 0.50 + 0.50;
            let intensity =
                (taper_ends * atmo_trans * cur.alpha_scale * (0.44 + 0.74 * grazing) * ray_ripple)
                    .clamp(0.0, 1.35);
            if intensity < 0.03 {
                continue;
            }

            let yb = wy_b[i];
            let p_base = base_pts[i];
            let inv_z = inv_zs[i];

            let h_world = cur.h_scale * (0.80 + 0.34 * grazing + 0.10 * ray_ripple);
            let (p_core_3d, _) =
                vol3d_project(sf, vp_vx, vp_vy, wx[i], yb + h_world * 0.24, wz[i], focal);
            let (p_mid_3d, _) =
                vol3d_project(sf, vp_vx, vp_vy, wx[i], yb + h_world * 0.56, wz[i], focal);
            let (p_top_3d, _) =
                vol3d_project(sf, vp_vx, vp_vy, wx[i], yb + h_world, wz[i], focal);

            let fringe_len = (sf.len(34.0) * inv_z).clamp(sf.len(4.5), sf.len(17.0));
            let core_h = (p_base.y - p_core_3d.y).max(sf.len(12.0));
            let mid_h = (p_base.y - p_mid_3d.y).max(core_h + sf.len(15.0));
            let top_h = (p_base.y - p_top_3d.y).max(mid_h + sf.len(20.0));
            let hw = (sf.len(76.0) * inv_z).clamp(sf.len(13.0), sf.len(38.0));

            if ci == 1 && i % 5 == 2 && (i / 5) < 9 {
                let slot = i / 5;
                mirror_x[slot] = p_base.x;
                mirror_i[slot] = intensity * 1.3;
            }

            let fold_boost = ((grazing - 0.22) * 1.15).clamp(0.0, 0.85);
            let core_rgb = lerp_color32(oxy_emerald, fold_mint, fold_boost * 0.80);
            let fringe_rgb = lerp_color32(
                lerp_color32(oxy_emerald, fold_mint, 0.50),
                rim_rose,
                fold_boost * 0.46,
            );
            let mid_rgb = lerp_color32(glacial_teal, oxy_emerald, fold_boost * 0.34);

            let a_fringe = sf.a((21.0 * intensity).min(58.0).round() as u8);
            let a_core = sf.a((28.0 * intensity).min(72.0).round() as u8);
            let a_mid = sf.a((18.0 * intensity).min(48.0).round() as u8);
            let a_top = sf.a((12.0 * intensity).min(34.0).round() as u8);

            vol3d_aurora_plume(
                canvas,
                p_base,
                corona_pt,
                fringe_len,
                core_h,
                mid_h,
                top_h,
                hw,
                alpha_c(fringe_rgb, a_fringe),
                alpha_c(core_rgb, a_core),
                alpha_c(mid_rgb, a_mid),
                alpha_c(crown_violet, a_top),
            );
        }
    }

    // 4. Eight delicate 3D substorm field-line shimmer rays gliding along the curtains
    // (epoch_life with rate >= 0.12 guarantees distinct epochs & screen positions at t=2.5 vs t=22.5)
    for idx in 0..8usize {
        let stream = 640 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.12, 0.22);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.22, 0.24);

        let cur = &curtains[idx % curtains.len()];
        let ph1 = hash_range(seed, cur.stream, 0, 0, 0.0, TAU);
        let ph2 = hash_range(seed, cur.stream, 0, 1, 0.0, TAU);
        let s0 = hash_range(seed, stream, epoch, 2, 0.14, 0.62);
        let s = (s0 + p * 0.22).clamp(0.12, 0.86);
        let amp_env = 0.45 + 0.75 * s;
        let wave1 = (s * cur.freq - t * cur.speed + ph1).sin();
        let wave2 = (s * (cur.freq * 1.58) + t * (cur.speed * 0.72) + ph2).cos();
        let z = (cur.z_far + (cur.z_near - cur.z_far) * s + wave2 * cur.z_amp * amp_env * 0.65).max(1.70);
        let x = cur.x_far + (cur.x_near - cur.x_far) * s + wave1 * cur.x_amp * amp_env * 0.70;
        let yb = cur.y_far + (cur.y_near - cur.y_far) * s;

        let (mut pb, iz) = vol3d_project(sf, vp_vx, vp_vy, x, yb + 0.04, z, focal);
        let (pt, _) = vol3d_project(sf, vp_vx, vp_vy, x, yb + cur.h_scale * 0.82, z, focal);
        let fl = (sf.len(20.0) * iz).clamp(sf.len(4.0), sf.len(12.0));
        if pb.y + fl > max_aurora_y {
            pb.y = max_aurora_y - fl;
        }
        let h_tot = (pb.y - pt.y).max(sf.len(26.0));
        let hw = (sf.len(20.0) * iz).clamp(sf.len(3.8), sf.len(12.5));
        let a = sf.a((44.0 * life).round().max(1.0) as u8);
        vol3d_aurora_plume(
            canvas,
            pb,
            corona_pt,
            fl,
            h_tot * 0.36,
            h_tot * 0.72,
            h_tot,
            hw,
            alpha_c(fold_mint, a / 2),
            alpha_c(fold_mint, a),
            alpha_c(glacial_teal, a / 2),
            zero,
        );
    }

    // 5. Three Layered 100%-OPAQUE (`alpha = 255` solid rock!) Organic Lofoten Fjord Mountain Ranges
    // Multi-point natural craggy sub-slopes with zero blocky overlapping skew seams!
    let far_range: &[(f32, f32)] = &[
        (-580.0, 492.0), (-515.0, 472.0), (-458.0, 452.0), (-402.0, 474.0),
        (-342.0, 488.0), (-278.0, 464.0), (-222.0, 446.0), (-168.0, 468.0),
        (-112.0, 484.0), (-58.0, 466.0), (-8.0, 448.0), (38.0, 468.0),
        (86.0, 486.0), (132.0, 462.0), (174.0, 442.0), (218.0, 464.0),
        (266.0, 484.0), (324.0, 502.0), (388.0, 506.0), (446.0, 488.0),
        (488.0, 462.0), (526.0, 440.0), (568.0, 458.0), (612.0, 478.0),
        (658.0, 456.0), (702.0, 438.0), (748.0, 460.0), (798.0, 480.0),
        (856.0, 462.0), (912.0, 444.0), (978.0, 472.0), (1048.0, 486.0),
        (1124.0, 464.0), (1192.0, 448.0), (1274.0, 472.0), (1360.0, 490.0),
    ];
    let far_pts: Vec<Pos2> = far_range
        .iter()
        .enumerate()
        .map(|(i, &(vx, vy))| {
            let j = hash_range(seed, 650, 0, i as u64, -3.5, 3.5);
            sf.bot_center_pt(vx, (vy + j).max(436.0))
        })
        .collect();
    art_a_mountain_ridge(
        canvas,
        &far_pts,
        fjord_y + 3.0,
        Color32::from_rgb(20, 43, 56),
        Color32::from_rgb(10, 21, 32),
    );

    let near_range: &[(f32, f32)] = &[
        (-580.0, 472.0), (-496.0, 458.0), (-418.0, 446.0), (-346.0, 466.0),
        (-272.0, 482.0), (-198.0, 468.0), (-134.0, 454.0), (-78.0, 474.0),
        (-24.0, 488.0), (28.0, 472.0), (74.0, 458.0), (124.0, 482.0),
        (182.0, 506.0), (254.0, 522.0), (385.0, 525.0), (496.0, 520.0),
        (562.0, 502.0), (618.0, 476.0), (668.0, 450.0), (716.0, 466.0),
        (768.0, 480.0), (832.0, 466.0), (892.0, 452.0), (964.0, 474.0),
        (1036.0, 488.0), (1116.0, 468.0), (1188.0, 456.0), (1276.0, 474.0),
        (1360.0, 486.0),
    ];
    let near_pts: Vec<Pos2> = near_range
        .iter()
        .map(|&(vx, vy)| sf.bot_center_pt(vx, vy))
        .collect();
    art_a_mountain_ridge(
        canvas,
        &near_pts,
        fjord_y + 3.0,
        Color32::from_rgb(12, 26, 38),
        Color32::from_rgb(5, 11, 19),
    );

    // 6. 100% Opaque dark Arctic fjord water mirroring soft vertical emerald-teal aurora columns
    let bot_y = rect.bottom() + 2.0;
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), fjord_y), Pos2::new(rect.right(), bot_y)),
        Color32::from_rgb(8, 22, 32),
        Color32::from_rgb(4, 9, 16),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(
            Pos2::new(rect.left(), fjord_y - sf.len(1.5)),
            Pos2::new(rect.right(), fjord_y + sf.len(6.0)),
        ),
        alpha_c(oxy_emerald, sf.a(16)),
        zero,
    );

    let water_h = (rect.bottom() - fjord_y).max(4.0);
    for k in 0..9usize {
        if mirror_i[k] < 0.05 {
            continue;
        }
        let ph = hash_range(seed, 660, 0, k as u64, 0.0, TAU);
        let sway = organic_wave(t, 0.85, ph) * sf.len(6.0);
        let cx = mirror_x[k] + sway;
        let col = if k % 3 == 0 { glacial_teal } else { oxy_emerald };
        let shimmer = 0.74 + 0.26 * organic_wave(t, 1.3, ph + 0.8);
        let ca = sf.a((32.0 * mirror_i[k].min(1.2) * shimmer).round() as u8);
        let col_hw = sf.len(26.0 + (k % 3) as f32 * 8.0);
        let col_spine = [
            (Pos2::new(cx, fjord_y + 1.0), col_hw * 0.75, alpha_c(col, ca)),
            (
                Pos2::new(cx + sway * 0.4, fjord_y + water_h * 0.52),
                col_hw,
                alpha_c(col, (ca as f32 * 0.62) as u8),
            ),
            (Pos2::new(cx, rect.bottom()), col_hw * 1.25, zero),
        ];
        art_a_feathered_ribbon(canvas, &col_spine);
    }

    for r in 0..7usize {
        let ph = hash_range(seed, 665, 0, r as u64, 0.0, TAU);
        let vf = (r as f32 + 0.6) / 7.6;
        let ry = fjord_y + water_h * vf;
        let rx = sf.bot_center_pt(130.0 + (r as f32 * 68.0) % 520.0, 540.0).x
            + organic_wave(t, 0.8, ph) * sf.len(14.0);
        let rw = sf.len(32.0 + vf * 42.0);
        let ra = sf.a((32.0 * (1.0 - vf * 0.35)).round() as u8);
        let c = Pos2::new(rx, ry);
        let w = sf.len(1.0).max(0.6);
        canvas.push_thick_segment_gradient(
            c - Vec2::new(rw, 0.0),
            zero,
            c,
            alpha_c(oxy_emerald, ra),
            w,
            w,
        );
        canvas.push_thick_segment_gradient(
            c,
            alpha_c(oxy_emerald, ra),
            c + Vec2::new(rw, 0.0),
            zero,
            w,
            w,
        );
    }
}

// ============================================================================
// 2. NeoTokyoNeon - Photorealistic Rainy Night Tokyo Bay Panorama, Skyline & Viaduct
// ============================================================================
fn paint_neotokyo_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let bay_y = sf.bot_center_pt(390.0, 484.0).y;
    let deck_y = sf.bot_center_pt(390.0, 466.0).y;

    let cyber_cyan = Color32::from_rgb(72, 214, 248);
    let tokyo_rose = Color32::from_rgb(236, 82, 168);
    let tower_orange = Color32::from_rgb(255, 116, 48);
    let warm_gold = Color32::from_rgb(255, 214, 152);
    let office_ice = Color32::from_rgb(214, 232, 252);
    let office_warm = Color32::from_rgb(252, 228, 188);

    // 1. Overcast nocturnal Tokyo marine sky + seamless warm/cool horizon urban light-dome
    let mid_sky = sf.bot_center_pt(390.0, 230.0).y;
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), mid_sky)),
        alpha_c(Color32::from_rgb(8, 11, 22), sf.a(118)),
        alpha_c(Color32::from_rgb(18, 20, 38), sf.a(132)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), mid_sky), Pos2::new(rect.right(), bay_y + 2.0)),
        alpha_c(Color32::from_rgb(18, 20, 38), sf.a(132)),
        alpha_c(Color32::from_rgb(34, 26, 52), sf.a(152)),
    );
    let pulse = 0.88 + 0.12 * organic_wave(t, 0.45, hash_range(seed, 500, 0, 0, 0.0, TAU));
    // Soft diffused cloud-base city glow behind the central skyline & Tokyo Tower
    canvas.push_radial_glow(
        sf.bot_center_pt(230.0, 370.0),
        sf.len(260.0),
        Color32::from_rgb(32, 118, 176),
        sf.a((28.0 * pulse).round() as u8),
        12,
    );
    canvas.push_radial_glow(
        sf.bot_center_pt(558.0, 345.0),
        sf.len(210.0),
        tower_orange,
        sf.a((26.0 * pulse).round() as u8),
        12,
    );

    // Subtle drifting nocturnal stratus cloud layers high above the towers
    for ci in 0..3usize {
        let ph = hash_range(seed, 501, 0, ci as u64, 0.0, TAU);
        let drift = organic_wave(t, 0.14 + ci as f32 * 0.04, ph) * 24.0;
        let cy = 96.0 + ci as f32 * 56.0;
        let ccol = if ci == 1 {
            Color32::from_rgb(42, 32, 66)
        } else {
            Color32::from_rgb(24, 34, 60)
        };
        let cloud_spine = [
            (sf.bot_center_pt(-540.0 + drift, cy + 14.0), sf.len(36.0), zero),
            (
                sf.bot_center_pt(150.0 + drift, cy),
                sf.len(52.0),
                alpha_c(ccol, sf.a(24)),
            ),
            (
                sf.bot_center_pt(615.0 + drift, cy + 8.0),
                sf.len(46.0),
                alpha_c(ccol, sf.a(22)),
            ),
            (sf.bot_center_pt(1320.0 + drift, cy - 6.0), sf.len(34.0), zero),
        ];
        art_a_feathered_ribbon(canvas, &cloud_spine);
    }

    // 2. Plane 1 -- Far Misty Metropolis Backdrop High-Rises (100% opaque atmospheric slate)
    let far_skyline: &[(f32, f32, f32)] = &[
        (-530.0, 56.0, 332.0), (-456.0, 52.0, 298.0), (-384.0, 62.0, 318.0),
        (-298.0, 54.0, 278.0), (-226.0, 58.0, 304.0), (-142.0, 50.0, 266.0),
        (-74.0, 62.0, 292.0), (8.0, 56.0, 252.0), (82.0, 64.0, 276.0),
        (166.0, 54.0, 242.0), (242.0, 58.0, 268.0), (316.0, 52.0, 248.0),
        (392.0, 58.0, 282.0), (468.0, 48.0, 312.0), (602.0, 52.0, 296.0),
        (672.0, 60.0, 258.0), (754.0, 54.0, 284.0), (832.0, 62.0, 262.0),
        (918.0, 56.0, 294.0), (1004.0, 60.0, 272.0), (1092.0, 58.0, 308.0),
        (1184.0, 66.0, 326.0),
    ];
    for (fi, &(fx, fw, ftop)) in far_skyline.iter().enumerate() {
        let jh = hash_range(seed, 504, 0, fi as u64, -9.0, 9.0);
        let p0 = sf.bot_center_pt(fx, ftop + jh);
        let p1 = sf.bot_center_pt(fx + fw, 484.0);
        let r = Rect::from_min_max(Pos2::new(p0.x, p0.y), Pos2::new(p1.x, deck_y + 2.0));
        canvas.push_vertical_gradient_rect(
            r,
            Color32::from_rgb(24, 27, 48),
            Color32::from_rgb(32, 29, 54),
        );
    }

    // 3. Plane 2 -- Eleven Overlapping Mid-Ground 3D Shiodome/Minato High-Rises + Distant Micro-Windows
    // Eliminates side-by-side gaps between foreground towers so the city reads as a deep dense metropolis!
    let mid_towers: &[(f32, f32, f32, f32)] = &[
        (-418.0, 62.0, 10.0, 222.0),
        (-296.0, 66.0, 10.0, 206.0),
        (-188.0, 60.0, 10.0, 214.0),
        (-86.0, 68.0, 10.0, 192.0),
        (12.0, 64.0, 10.0, 184.0),
        (116.0, 66.0, 9.0, 174.0),
        (232.0, 68.0, 8.0, 186.0),
        (324.0, 62.0, 6.0, 198.0),
        (686.0, 64.0, -9.0, 188.0),
        (786.0, 66.0, -10.0, 196.0),
        (974.0, 68.0, -11.0, 204.0),
    ];
    for (mi, &(mvx, mw, mside, mtop_base)) in mid_towers.iter().enumerate() {
        let mtop = mtop_base + hash_range(seed, 506, 0, mi as u64, -8.0, 8.0);
        let tl = sf.bot_center_pt(mvx, mtop);
        let tr = sf.bot_center_pt(mvx + mw, mtop);
        let br = Pos2::new(tr.x, deck_y + 2.0);
        let bl = Pos2::new(tl.x, deck_y + 2.0);
        let m_face_t = Color32::from_rgb(20, 24, 44);
        let m_face_b = Color32::from_rgb(16, 19, 36);
        let m_side = Color32::from_rgb(13, 15, 30);
        if mside > 0.0 {
            let st = sf.bot_center_pt(mvx + mw + mside, mtop + 5.0);
            canvas.push_quad(tr, m_side, st, m_side, Pos2::new(st.x, deck_y + 2.0), m_side, br, m_side);
        } else {
            let st = sf.bot_center_pt(mvx + mside, mtop + 5.0);
            canvas.push_quad(st, m_side, tl, m_side, bl, m_side, Pos2::new(st.x, deck_y + 2.0), m_side);
        }
        canvas.push_quad(tl, m_face_t, tr, m_face_t, br, m_face_b, bl, m_face_b);

        // Soft atmospheric-hazed micro-windows on mid-ground towers
        let m_floors = ((450.0 - (mtop + 10.0)) / 13.5).floor().clamp(3.0, 18.0) as usize;
        let win_h = sf.len(1.25).max(0.65);
        for fl in 0..m_floors {
            let wy = mtop + 10.0 + fl as f32 * 13.5;
            for bay in 0..3usize {
                if hash_unit(seed, 507 + mi as u64, fl as u64, bay as u64) < 0.62 {
                    continue;
                }
                let bx = mvx + 6.0 + bay as f32 * ((mw - 12.0) / 3.0);
                let blen = ((mw - 12.0) / 3.0) * 0.58;
                canvas.push_thick_segment(
                    sf.bot_center_pt(bx, wy),
                    sf.bot_center_pt(bx + blen, wy),
                    win_h,
                    alpha_c(office_ice, sf.a(92)),
                );
            }
        }
    }

    // 4. Open-Lattice Illuminated Tokyo Tower Spire (vx = 558, authentic airy floodlit steel truss!)
    {
        let tx = 558.0_f32;
        let truss_orange = Color32::from_rgb(246, 116, 52);
        let truss_gold = Color32::from_rgb(255, 198, 126);
        let truss_glow = alpha_c(tower_orange, sf.a(92));

        // Parabolic Eiffel/Tokyo-Tower chord stations (vy, half_width)
        let tiers: &[(f32, f32)] = &[
            (470.0, 33.0),
            (434.0, 20.5),
            (394.0, 14.0),
            (356.0, 10.2),
            (316.0, 7.2),
            (274.0, 4.8),
            (226.0, 2.7),
            (178.0, 1.2),
        ];

        // Open arched base legs straddling ground with clear night sky arch underneath
        let leg_w = sf.len(2.4).max(1.0);
        let arch_l_bot = sf.bot_center_pt(tx - 33.0, 470.0);
        let arch_l_in = sf.bot_center_pt(tx - 21.0, 470.0);
        let arch_r_in = sf.bot_center_pt(tx + 21.0, 470.0);
        let arch_r_bot = sf.bot_center_pt(tx + 33.0, 470.0);
        let t1_l = sf.bot_center_pt(tx - 20.5, 434.0);
        let t1_c_l = sf.bot_center_pt(tx - 9.5, 442.0);
        let t1_c_r = sf.bot_center_pt(tx + 9.5, 442.0);
        let t1_r = sf.bot_center_pt(tx + 20.5, 434.0);

        canvas.push_quad(arch_l_bot, truss_glow, arch_l_in, truss_glow, t1_c_l, truss_glow, t1_l, truss_glow);
        canvas.push_quad(arch_r_in, truss_glow, arch_r_bot, truss_glow, t1_r, truss_glow, t1_c_r, truss_glow);
        canvas.push_thick_segment(arch_l_bot, t1_l, leg_w, alpha_c(truss_orange, sf.a(228)));
        canvas.push_thick_segment(arch_r_bot, t1_r, leg_w, alpha_c(truss_orange, sf.a(228)));
        canvas.push_thick_segment(arch_l_in, t1_c_l, leg_w * 0.7, alpha_c(truss_gold, sf.a(180)));
        canvas.push_thick_segment(arch_r_in, t1_c_r, leg_w * 0.7, alpha_c(truss_gold, sf.a(180)));
        canvas.push_thick_segment(t1_c_l, t1_c_r, leg_w * 0.75, alpha_c(truss_orange, sf.a(210)));

        // Airy translucent warm-lit inner lattice volume + crisp illuminated outer steel chords & X-braces
        for ti in 1..(tiers.len() - 1) {
            let (y0, hw0) = tiers[ti];
            let (y1, hw1) = tiers[ti + 1];
            let bl = sf.bot_center_pt(tx - hw0, y0);
            let br = sf.bot_center_pt(tx + hw0, y0);
            let tl = sf.bot_center_pt(tx - hw1, y1);
            let tr = sf.bot_center_pt(tx + hw1, y1);

            let inner_a = sf.a(if ti % 2 == 0 { 98 } else { 78 });
            let g_col = alpha_c(tower_orange, inner_a);
            canvas.push_quad(tl, g_col, tr, g_col, br, g_col, bl, g_col);

            let chord_w = sf.len(1.7 - ti as f32 * 0.14).max(0.75);
            let brace_w = sf.len(0.95).max(0.55);
            let chord_c = alpha_c(if ti >= 5 { office_warm } else { truss_orange }, sf.a(226));
            let brace_c = alpha_c(truss_gold, sf.a(178));
            canvas.push_thick_segment(bl, tl, chord_w, chord_c);
            canvas.push_thick_segment(br, tr, chord_w, chord_c);
            canvas.push_thick_segment(bl, br, brace_w, chord_c);
            canvas.push_thick_segment(bl, tr, brace_w, brace_c);
            canvas.push_thick_segment(br, tl, brace_w, brace_c);
        }

        // Two-story Main Deck (vy = 394) & Top Special Deck (vy = 274) with warm observation windows
        let main_deck = Rect::from_min_max(
            sf.bot_center_pt(tx - 17.5, 386.0),
            sf.bot_center_pt(tx + 17.5, 397.0),
        );
        canvas.push_rect_filled(main_deck, Color32::from_rgb(36, 26, 40));
        canvas.push_thick_segment(
            sf.bot_center_pt(tx - 16.0, 389.5),
            sf.bot_center_pt(tx + 16.0, 389.5),
            sf.len(1.6).max(0.85),
            warm_gold,
        );
        canvas.push_thick_segment(
            sf.bot_center_pt(tx - 16.0, 394.0),
            sf.bot_center_pt(tx + 16.0, 394.0),
            sf.len(1.3).max(0.75),
            alpha_c(truss_orange, sf.a(230)),
        );

        let top_deck = Rect::from_min_max(
            sf.bot_center_pt(tx - 7.5, 269.0),
            sf.bot_center_pt(tx + 7.5, 277.0),
        );
        canvas.push_rect_filled(top_deck, Color32::from_rgb(40, 28, 44));
        canvas.push_thick_segment(
            sf.bot_center_pt(tx - 6.4, 273.0),
            sf.bot_center_pt(tx + 6.4, 273.0),
            sf.len(1.5).max(0.8),
            warm_gold,
        );

        // Red-and-white upper antenna spire + slow-pulsing red JCAB aviation beacons
        canvas.push_thick_segment(
            sf.bot_center_pt(tx, 178.0),
            sf.bot_center_pt(tx, 156.0),
            sf.len(1.6).max(0.8),
            truss_orange,
        );
        canvas.push_thick_segment(
            sf.bot_center_pt(tx, 156.0),
            sf.bot_center_pt(tx, 136.0),
            sf.len(1.2).max(0.65),
            office_warm,
        );
        let blink = 0.35 + 0.65 * (0.5 + 0.5 * (t * 2.5).sin());
        let red_beacon = Color32::from_rgb(255, 56, 82);
        for &by in &[136.0_f32, 178.0, 269.0] {
            let bp = sf.bot_center_pt(tx, by);
            canvas.push_radial_glow(bp, sf.len(8.0), red_beacon, sf.a((105.0 * blink).round() as u8), 8);
            canvas.push_circle_filled(
                bp,
                sf.len(1.5).max(0.8),
                alpha_c(Color32::from_rgb(255, 194, 200), sf.a((245.0 * blink).round() as u8)),
                6,
            );
        }
    }

    // Subtle mid-harbour marine rain-mist separating mid-ground towers from foreground monoliths
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(
            Pos2::new(rect.left(), sf.bot_center_pt(390.0, 320.0).y),
            Pos2::new(rect.right(), deck_y + 1.0),
        ),
        zero,
        alpha_c(Color32::from_rgb(34, 30, 58), sf.a(52)),
    );

    // 5. Plane 3 -- Twelve Foreground 100%-Opaque 3D Waterfront Skyscrapers
    // Zero cartoonish glowing square Post-its or Tron outlines -- pure 3D architectural shading,
    // foreshortened 3D side-wall windows, vertical atrium glass columns, and dense micro-windows!
    struct SkylineTower {
        vx: f32,
        w: f32,
        side_dx: f32,
        top_vy: f32,
        crown: u8,  // 0=stepped penthouse, 1=Shinjuku twin-crown, 2=chamfered glass, 3=spire landmark
        accent: u8, // 0=cyan, 1=rose, 2=gold
        atrium_col: bool,
    }

    let towers = [
        SkylineTower { vx: -482.0, w: 70.0, side_dx: 15.0, top_vy: 216.0, crown: 0, accent: 0, atrium_col: false },
        SkylineTower { vx: -358.0, w: 74.0, side_dx: 15.0, top_vy: 184.0, crown: 3, accent: 1, atrium_col: true },
        SkylineTower { vx: -236.0, w: 68.0, side_dx: 14.0, top_vy: 236.0, crown: 2, accent: 2, atrium_col: false },
        SkylineTower { vx: -132.0, w: 76.0, side_dx: 15.0, top_vy: 170.0, crown: 0, accent: 0, atrium_col: true },
        SkylineTower { vx: -22.0, w: 70.0, side_dx: 14.0, top_vy: 212.0, crown: 3, accent: 1, atrium_col: false },
        SkylineTower { vx: 82.0, w: 78.0, side_dx: 14.0, top_vy: 162.0, crown: 2, accent: 0, atrium_col: true },
        SkylineTower { vx: 184.0, w: 86.0, side_dx: 13.0, top_vy: 142.0, crown: 1, accent: 2, atrium_col: false },
        SkylineTower { vx: 298.0, w: 70.0, side_dx: 10.0, top_vy: 196.0, crown: 3, accent: 0, atrium_col: true },
        SkylineTower { vx: 404.0, w: 74.0, side_dx: 8.0, top_vy: 176.0, crown: 0, accent: 1, atrium_col: false },
        // Open harbour view corridor (vx = 486..618) showcasing Tokyo Tower & mid-ground skyline
        SkylineTower { vx: 622.0, w: 78.0, side_dx: -13.0, top_vy: 158.0, crown: 3, accent: 0, atrium_col: true },
        SkylineTower { vx: 734.0, w: 72.0, side_dx: -14.0, top_vy: 204.0, crown: 2, accent: 2, atrium_col: false },
        SkylineTower { vx: 842.0, w: 80.0, side_dx: -15.0, top_vy: 168.0, crown: 0, accent: 1, atrium_col: true },
        SkylineTower { vx: 958.0, w: 74.0, side_dx: -16.0, top_vy: 214.0, crown: 3, accent: 0, atrium_col: false },
        SkylineTower { vx: 1072.0, w: 78.0, side_dx: -16.0, top_vy: 182.0, crown: 1, accent: 2, atrium_col: false },
    ];

    for (ti, tw) in towers.iter().enumerate() {
        let jh = hash_range(seed, 510, 0, ti as u64, -10.0, 10.0);
        let top_v = (tw.top_vy + jh).clamp(124.0, 276.0);
        let acc_col = match tw.accent {
            0 => cyber_cyan,
            1 => tokyo_rose,
            _ => warm_gold,
        };

        let face_top = Color32::from_rgb(15, 19, 34);
        let face_bot = Color32::from_rgb(10, 13, 24);
        let side_top = Color32::from_rgb(9, 11, 21);
        let side_bot = Color32::from_rgb(6, 8, 15);

        let tl = sf.bot_center_pt(tw.vx, top_v);
        let tr = sf.bot_center_pt(tw.vx + tw.w, top_v);
        let br = Pos2::new(tr.x, deck_y + 2.0);
        let bl = Pos2::new(tl.x, deck_y + 2.0);

        // 100% Opaque 3D perspective side return wall + subtle foreshortened side-wall floor windows
        let (side_x0, side_x1) = if tw.side_dx > 0.0 {
            let sr_top = sf.bot_center_pt(tw.vx + tw.w + tw.side_dx, top_v + 7.0);
            let sr_bot = Pos2::new(sr_top.x, deck_y + 2.0);
            canvas.push_quad(tr, side_top, sr_top, side_top, sr_bot, side_bot, br, side_bot);
            (tw.vx + tw.w + 2.2, tw.vx + tw.w + tw.side_dx - 2.2)
        } else {
            let sl_top = sf.bot_center_pt(tw.vx + tw.side_dx, top_v + 7.0);
            let sl_bot = Pos2::new(sl_top.x, deck_y + 2.0);
            canvas.push_quad(sl_top, side_top, tl, side_top, bl, side_bot, sl_bot, side_bot);
            (tw.vx + tw.side_dx + 2.2, tw.vx - 2.2)
        };

        // 100% Opaque primary harbour-facing curtain-wall facade
        if tw.crown == 2 {
            let tr_diag = sf.bot_center_pt(tw.vx + tw.w, top_v + 20.0);
            canvas.push_quad(tl, face_top, tr_diag, face_top, br, face_bot, bl, face_bot);
        } else {
            canvas.push_quad(tl, face_top, tr, face_top, br, face_bot, bl, face_bot);
        }

        // Authentic Tokyo rooftop crowns, mechanical penthouses, twin turrets & aviation masts
        match tw.crown {
            0 => {
                let ph0 = sf.bot_center_pt(tw.vx + tw.w * 0.16, top_v - 11.0);
                let ph1 = sf.bot_center_pt(tw.vx + tw.w * 0.84, top_v);
                canvas.push_rect_filled(Rect::from_min_max(ph0, ph1), face_top);
                // Delicate recessed crown cove light band
                canvas.push_thick_segment(
                    sf.bot_center_pt(tw.vx + tw.w * 0.20, top_v - 7.5),
                    sf.bot_center_pt(tw.vx + tw.w * 0.80, top_v - 7.5),
                    sf.len(1.15).max(0.65),
                    alpha_c(acc_col, sf.a(128)),
                );
            }
            1 => {
                for &(c0, c1) in &[(0.08_f32, 0.41_f32), (0.59_f32, 0.92_f32)] {
                    let t0 = sf.bot_center_pt(tw.vx + tw.w * c0, top_v - 20.0);
                    let t1 = sf.bot_center_pt(tw.vx + tw.w * c1, top_v);
                    canvas.push_rect_filled(Rect::from_min_max(t0, t1), face_top);
                    canvas.push_thick_segment(
                        Pos2::new(t0.x + sf.len(2.5), t0.y + sf.len(4.0)),
                        Pos2::new(t1.x - sf.len(2.5), t0.y + sf.len(4.0)),
                        sf.len(1.2).max(0.65),
                        alpha_c(warm_gold, sf.a(152)),
                    );
                }
            }
            3 => {
                let ph0 = sf.bot_center_pt(tw.vx + tw.w * 0.20, top_v - 13.0);
                let ph1 = sf.bot_center_pt(tw.vx + tw.w * 0.80, top_v);
                canvas.push_rect_filled(Rect::from_min_max(ph0, ph1), face_top);
                canvas.push_thick_segment(
                    sf.bot_center_pt(tw.vx + tw.w * 0.24, top_v - 9.0),
                    sf.bot_center_pt(tw.vx + tw.w * 0.76, top_v - 9.0),
                    sf.len(1.15).max(0.65),
                    alpha_c(acc_col, sf.a(142)),
                );
                let mx = tw.vx + tw.w * 0.50;
                let m_base = sf.bot_center_pt(mx, top_v - 13.0);
                let m_tip = sf.bot_center_pt(mx, top_v - 38.0);
                canvas.push_thick_segment(
                    m_base,
                    m_tip,
                    sf.len(1.0).max(0.55),
                    Color32::from_rgb(118, 132, 168),
                );
                let b_pulse = 0.30 + 0.70 * (0.5 + 0.5 * (t * 2.8 + ti as f32 * 1.4).sin());
                canvas.push_circle_filled(
                    m_tip,
                    sf.len(1.35).max(0.75),
                    alpha_c(
                        Color32::from_rgb(255, 62, 88),
                        sf.a((236.0 * b_pulse).round() as u8),
                    ),
                    6,
                );
            }
            _ => {}
        }

        // Subtle recessed vertical elevator/atrium light core on selected modern towers
        if tw.atrium_col {
            let ax = tw.vx + tw.w * 0.50;
            let a_top = sf.bot_center_pt(ax, top_v + 16.0);
            let a_bot = Pos2::new(a_top.x, deck_y - sf.len(4.0));
            canvas.push_thick_segment_gradient(
                a_top,
                alpha_c(acc_col, sf.a(72)),
                a_bot,
                alpha_c(acc_col, sf.a(22)),
                sf.len(2.0).max(0.9),
                sf.len(1.6).max(0.8),
            );
        }

        // Dense realistic-scale micro-window suites across both front facade AND 3D side return!
        let body_start = if tw.crown == 2 { top_v + 22.0 } else { top_v + 7.0 };
        let avail_h = (456.0 - body_start).max(24.0);
        let floors = (avail_h / 9.2).floor().clamp(5.0, 30.0) as usize;
        let bays = 6usize;
        let bay_span = (tw.w - 9.0) / bays as f32;
        let win_h = sf.len(1.4).max(0.72);

        for fl in 0..floors {
            let wy = body_start + fl as f32 * 9.2;
            for bay in 0..bays {
                let h_val = hash_unit(seed, 520 + ti as u64, fl as u64, bay as u64);
                if h_val < 0.54 {
                    continue;
                }
                let wx0 = tw.vx + 4.8 + bay as f32 * bay_span;
                let suite_len =
                    bay_span * hash_range(seed, 540 + ti as u64, fl as u64, bay as u64, 0.36, 0.76);
                let p_a = sf.bot_center_pt(wx0, wy);
                let p_b = sf.bot_center_pt(wx0 + suite_len, wy);

                let w_col = if h_val > 0.94 {
                    acc_col
                } else if h_val > 0.76 {
                    office_warm
                } else {
                    office_ice
                };
                let wa =
                    sf.a(hash_range(seed, 560 + ti as u64, fl as u64, bay as u64, 108.0, 206.0) as u8);
                canvas.push_thick_segment(p_a, p_b, win_h, alpha_c(w_col, wa));
            }

            // Foreshortened lit window slit on the 3D side return face every ~2nd floor
            if fl % 2 == 0 && (side_x1 - side_x0) > 2.5
                && hash_unit(seed, 575 + ti as u64, fl as u64, 0) > 0.52
            {
                let sa = sf.bot_center_pt(side_x0, wy + 2.8);
                let sb = sf.bot_center_pt(side_x0 + (side_x1 - side_x0) * 0.65, wy + 4.2);
                canvas.push_thick_segment(sa, sb, win_h * 0.85, alpha_c(office_warm, sf.a(86)));
            }
        }
    }

    // 6. Grounded Waterfront Seawall & Elevated Shuto Expressway Viaduct (vy = 466..484)
    canvas.push_rect_filled(
        Rect::from_min_max(
            Pos2::new(rect.left(), deck_y),
            Pos2::new(rect.right(), deck_y + sf.len(5.0).max(1.6)),
        ),
        Color32::from_rgb(18, 21, 34),
    );
    canvas.push_rect_filled(
        Rect::from_min_max(
            Pos2::new(rect.left(), bay_y - sf.len(3.8)),
            Pos2::new(rect.right(), bay_y + 1.0),
        ),
        Color32::from_rgb(11, 14, 24),
    );
    let mut pier_vx = -520.0_f32;
    while pier_vx <= 1300.0 {
        let px0 = sf.bot_center_pt(pier_vx, 470.0).x;
        let px1 = sf.bot_center_pt(pier_vx + 8.5, 470.0).x;
        canvas.push_rect_filled(
            Rect::from_min_max(Pos2::new(px0, deck_y + sf.len(3.8)), Pos2::new(px1, bay_y)),
            Color32::from_rgb(13, 15, 26),
        );
        let lp = Pos2::new(px0 + sf.len(4.2), deck_y - sf.len(2.8));
        canvas.push_radial_glow(lp, sf.len(6.5), warm_gold, sf.a(38), 7);
        canvas.push_circle_filled(lp, sf.len(0.85).max(0.5), alpha_c(warm_gold, sf.a(176)), 6);
        pier_vx += 58.0;
    }

    // Live moving Shuto Expressway traffic: warm-gold headlights & ruby-red taillights
    // (epoch_life with rate >= 0.11 guarantees smooth 30 FPS motion + unique positions across epochs!)
    let ruby_tail = Color32::from_rgb(255, 52, 84);
    for idx in 0..16usize {
        let stream = 570 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.11, 0.21);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.10, 0.10);

        let eastbound = idx % 2 == 0;
        let span_start = hash_range(seed, stream, epoch, 2, -460.0, 980.0);
        let travel = hash_range(seed, stream, epoch, 3, 210.0, 360.0);
        let vx = if eastbound {
            span_start + travel * p
        } else {
            span_start + 240.0 - travel * p
        };
        let vy = if eastbound { 464.7 } else { 465.8 };
        let head = sf.bot_center_pt(vx, vy);
        let dir_x = if eastbound { -1.0 } else { 1.0 };
        let tail = Pos2::new(head.x + dir_x * sf.len(10.5), head.y);
        let col = if eastbound { warm_gold } else { ruby_tail };
        let a = sf.a((216.0 * life).round().max(1.0) as u8);
        canvas.push_thick_segment_gradient(
            head,
            alpha_c(col, a),
            tail,
            zero,
            sf.len(1.4).max(0.75),
            sf.len(0.65).max(0.45),
        );
    }

    // 7. 100% Opaque Dark Rain-Rippled Tokyo Bay Water Reflecting Soft Vertical City Glow
    let bot_y = rect.bottom() + 2.0;
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), bay_y), Pos2::new(rect.right(), bot_y)),
        Color32::from_rgb(9, 13, 24),
        Color32::from_rgb(4, 6, 14),
    );

    let bay_h = (rect.bottom() - bay_y).max(4.0);
    let refl_sources: &[(f32, Color32, f32, u8)] = &[
        (-322.0, tokyo_rose, 24.0, 30),
        (-96.0, cyber_cyan, 26.0, 32),
        (16.0, office_warm, 22.0, 26),
        (118.0, cyber_cyan, 26.0, 32),
        (224.0, warm_gold, 30.0, 38),
        (332.0, cyber_cyan, 22.0, 28),
        (438.0, tokyo_rose, 22.0, 28),
        (558.0, tower_orange, 34.0, 50),
        (658.0, cyber_cyan, 28.0, 34),
        (768.0, office_warm, 24.0, 26),
        (880.0, tokyo_rose, 24.0, 30),
        (992.0, cyber_cyan, 24.0, 30),
    ];
    for (ri, &(rvx, rcol, rhw, ra)) in refl_sources.iter().enumerate() {
        let ph = hash_range(seed, 585, 0, ri as u64, 0.0, TAU);
        let sway = organic_wave(t, 1.05, ph) * sf.len(4.5);
        let rx = sf.bot_center_pt(rvx, 486.0).x;
        let hw = sf.len(rhw);
        let ca = sf.a(ra);
        let spine = [
            (Pos2::new(rx, bay_y + 1.0), hw * 0.72, alpha_c(rcol, ca)),
            (
                Pos2::new(rx + sway, bay_y + bay_h * 0.48),
                hw,
                alpha_c(rcol, (ca as f32 * 0.58) as u8),
            ),
            (Pos2::new(rx - sway * 0.5, rect.bottom()), hw * 1.2, zero),
        ];
        art_a_feathered_ribbon(canvas, &spine);
    }

    for wi in 0..10usize {
        let ph = hash_range(seed, 588, 0, wi as u64, 0.0, TAU);
        let vf = (wi as f32 + 0.5) / 10.5;
        let wy = bay_y + bay_h * vf;
        let wx = sf.bot_center_pt(-140.0 + (wi as f32 * 112.0) % 980.0, 510.0).x
            + organic_wave(t, 0.9, ph) * sf.len(12.0);
        let ww = sf.len(26.0 + vf * 36.0);
        let wcol = if wi % 3 == 0 {
            tower_orange
        } else if wi % 2 == 0 {
            cyber_cyan
        } else {
            warm_gold
        };
        let wa = sf.a((28.0 * (1.0 - vf * 0.3)).round() as u8);
        let c = Pos2::new(wx, wy);
        let th = sf.len(0.95).max(0.55);
        canvas.push_thick_segment_gradient(c - Vec2::new(ww, 0.0), zero, c, alpha_c(wcol, wa), th, th);
        canvas.push_thick_segment_gradient(c, alpha_c(wcol, wa), c + Vec2::new(ww, 0.0), zero, th, th);
    }

    // 8. Delicate nocturnal rain mist streaks catching ambient harbour light
    let rdir = Vec2::new(-0.18, 0.984).normalized();
    for idx in 0..15usize {
        let stream = 590 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.55, 0.92);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.10, 0.14);
        if life <= 0.01 {
            continue;
        }
        let u0 = hash_range(seed, stream, epoch, 2, 0.03, 1.08);
        let v0 = hash_range(seed, stream, epoch, 3, -0.05, 0.32);
        let pos = sf.uv(u0 - p * 0.12, v0 + p * 0.76);
        let rlen = sf.len(hash_range(seed, stream, epoch, 4, 15.0, 26.0));
        let rcol = Color32::from_rgb(164, 202, 234);
        let ra = sf.a((36.0 * life).round() as u8);
        canvas.push_thick_segment_gradient(
            pos,
            alpha_c(rcol, ra),
            pos - rdir * rlen,
            zero,
            sf.len(0.75).max(0.5),
            0.4,
        );
    }
}

// ============================================================================
// 3. AbyssalOcean - 3D Volumetric Sunlit Surface, God-Rays & Bioluminescent Trench
// ============================================================================
fn paint_abyssal_ocean_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let aqua_light = Color32::from_rgb(76, 238, 248);
    let seafoam = Color32::from_rgb(138, 248, 224);
    let deep_cyan = Color32::from_rgb(24, 114, 142);
    let biolum_violet = Color32::from_rgb(142, 182, 255);

    let vp_vx = 415.0_f32;
    let vp_vy = 290.0_f32;
    let focal = 285.0_f32;

    // 1. Deep pelagic depth gradient
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.52)),
        alpha_c(Color32::from_rgb(14, 72, 94), sf.a(106)),
        alpha_c(Color32::from_rgb(9, 32, 50), sf.a(98)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.52), sf.uv(1.0, 1.0)),
        alpha_c(Color32::from_rgb(9, 32, 50), sf.a(98)),
        alpha_c(Color32::from_rgb(4, 11, 22), sf.a(156)),
    );

    // 2. True 3D perspective sunlit ocean surface overhead (world_y = +4.2, receding ripples!)
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.14)),
        alpha_c(aqua_light, sf.a(48)),
        zero,
    );
    let wave_phase = time_secs * 0.68 + hash_range(seed, 900, 0, 0, 0.0, 6.0) as f64;
    let base_epoch = wave_phase.floor() as i64;
    let surf_scroll = (wave_phase - base_epoch as f64) as f32;
    for ri in 0..6usize {
        let wave_id = base_epoch - (ri as i64);
        let frac = ((ri as f32 + surf_scroll) / 6.0).clamp(0.0, 1.0);
        let edge_fade =
            art_a_smoothstep(0.0, 0.18, frac) * (1.0 - art_a_smoothstep(0.76, 1.0, frac));
        if edge_fade <= 0.005 {
            continue;
        }
        let wz = 4.15 + 7.4 * frac * frac;
        let depth_vis = (1.0 - frac * 0.68) * edge_fade;
        let wave_offset = hash_range(seed, 900, wave_id as u64, 1, 0.0, TAU);
        let col = if wave_id.rem_euclid(2) == 0 {
            aqua_light
        } else {
            seafoam
        };
        let mut pts = Vec::with_capacity(9);
        for k in 0..=8usize {
            let kf = k as f32 / 8.0;
            let wx = -11.5 + 23.0 * kf;
            let wy = 4.2 + (wx * 0.72 + t * 1.45 + wave_offset).sin() * 0.24;
            let (p, iz) = vol3d_project(sf, vp_vx, vp_vy, wx, wy, wz, focal);
            let env = art_a_smoothstep(0.0, 0.14, kf) * (1.0 - art_a_smoothstep(0.86, 1.0, kf));
            let a = sf.a((74.0 * depth_vis * env).round() as u8);
            pts.push((p, (sf.len(22.0) * iz).clamp(1.2, 5.2), alpha_c(col, a)));
        }
        canvas.push_tapered_polyline(&pts);
    }

    // 3. Volumetric 3D god-ray light shafts descending through pelagic haze (z = 7.8 -> 2.4)
    let ray_specs: &[(f32, f32, f32, f32)] = &[
        (-1.2, 7.6, 0.95, 24.0),
        (2.4, 6.4, 1.05, 30.0),
        (5.4, 5.2, 1.12, 36.0),
        (0.6, 4.1, 1.00, 42.0),
        (3.4, 3.1, 1.18, 48.0),
        (5.2, 2.4, 0.96, 44.0),
    ];
    for (ri, &(rx_top, rz, r_hw, base_a)) in ray_specs.iter().enumerate() {
        let ph = hash_range(seed, 901, 0, ri as u64, 0.0, TAU);
        let sway = organic_wave(t, 0.92 + ri as f32 * 0.08, ph) * 0.55;
        let ripple = 0.66 + 0.34 * organic_wave(t, 1.35, ph + 1.4);
        let depth_contrast = art_a_smoothstep(8.8, 2.2, rz) * 0.65 + 0.35;

        let (p_top, iz_t) = vol3d_project(sf, vp_vx, vp_vy, rx_top + sway * 0.4, 4.35, rz, focal);
        let (p_mid, iz_m) =
            vol3d_project(sf, vp_vx, vp_vy, rx_top - 1.1 + sway * 0.75, 0.9, rz + 0.25, focal);
        let (p_bot, iz_b) =
            vol3d_project(sf, vp_vx, vp_vy, rx_top - 2.3 + sway, -2.5, rz + 0.55, focal);

        let col = if ri % 2 == 0 { aqua_light } else { seafoam };
        let top_a = sf.a((base_a * depth_contrast * ripple).round() as u8);
        let mid_a = sf.a((base_a * 0.54 * depth_contrast * ripple).round() as u8);
        let spine = [
            (p_top, (sf.len(r_hw * 72.0) * iz_t).max(6.0), alpha_c(col, top_a)),
            (p_mid, (sf.len(r_hw * 145.0) * iz_m).max(12.0), alpha_c(col, mid_a)),
            (p_bot, (sf.len(r_hw * 210.0) * iz_b).max(18.0), zero),
        ];
        art_a_feathered_ribbon(canvas, &spine);
    }

    // 4. Far & Mid 3D perspective seabed trench ridges (grounded cleanly to bottom edge)
    let bot_y = rect.bottom() + 1.0;
    let far_trench_wx: &[(f32, f32)] = &[
        (-13.0, -2.1),
        (-7.5, -1.6),
        (-2.5, -2.4),
        (2.8, -1.9),
        (7.2, -1.3),
        (13.0, -1.7),
    ];
    let far_pts: Vec<Pos2> = far_trench_wx
        .iter()
        .enumerate()
        .map(|(i, &(wx, wy))| {
            let j = hash_range(seed, 905, 0, i as u64, -0.18, 0.18);
            vol3d_project(sf, vp_vx, vp_vy, wx, wy + j, 6.8, focal).0
        })
        .collect();
    art_a_mountain_ridge(
        canvas,
        &far_pts,
        bot_y,
        alpha_c(Color32::from_rgb(13, 42, 58), sf.a(148)),
        alpha_c(Color32::from_rgb(6, 18, 30), sf.a(205)),
    );

    // 5. Three depth-sorted layers of translucent 3D volumetric bioluminescent jellyfish!
    // Sorted far -> mid -> near for true aerial pelagic perspective.
    struct JellySpec {
        wx: f32,
        wy: f32,
        wz: f32,
        bell_r: f32,
        violet: bool,
        phase: f32,
        stream: u64,
    }
    let jellies = [
        JellySpec {
            wx: -2.1,
            wy: 0.65,
            wz: 6.4,
            bell_r: 0.92,
            violet: true,
            phase: 1.9,
            stream: 920,
        },
        JellySpec {
            wx: 1.35,
            wy: -0.35,
            wz: 4.3,
            bell_r: 0.88,
            violet: true,
            phase: 0.4,
            stream: 921,
        },
        JellySpec {
            wx: 2.35,
            wy: 0.55,
            wz: 2.75,
            bell_r: 0.82,
            violet: false,
            phase: 2.8,
            stream: 922,
        },
    ];

    for (ji, jl) in jellies.iter().enumerate() {
        let jseed = hash_range(seed, jl.stream, 0, 0, 0.0, TAU) + jl.phase;
        let pulse_phase = t * 1.95 + jseed;
        let contract = pulse_phase.sin();
        let swim_y = organic_wave(t, 0.68, jseed) * 0.42 - contract * 0.12;
        let swim_x = organic_wave(t, 0.46, jseed + 1.7) * 0.34;
        let (jc, iz) = vol3d_project(sf, vp_vx, vp_vy, jl.wx + swim_x, jl.wy + swim_y, jl.wz, focal);

        let depth_vis = art_a_smoothstep(8.2, 2.4, jl.wz) * 0.58 + 0.42;
        let bell_rx = (sf.len(jl.bell_r * 98.0) * iz * (1.0 - 0.11 * contract)).max(4.0);
        let bell_ry = (sf.len(jl.bell_r * 74.0) * iz * (1.0 + 0.14 * contract)).max(3.2);

        let j_main = if jl.violet { biolum_violet } else { aqua_light };
        let j_core = if jl.violet {
            Color32::from_rgb(212, 228, 255)
        } else {
            seafoam
        };
        let j_fog_main = lerp_color32(deep_cyan, j_main, depth_vis);

        // Volumetric bioluminescent pelagic aura
        canvas.push_radial_glow(
            jc,
            bell_rx * 2.25,
            j_fog_main,
            sf.a((64.0 * depth_vis * (0.82 + 0.18 * contract)).round() as u8),
            10,
        );

        // Flowing trailing tentacles rooted strictly along the 3D lower rim of the bell
        let tent_count = if ji == 2 { 5usize } else { 4usize };
        for ti in 0..tent_count {
            let f = (ti as f32 / (tent_count - 1) as f32) * 2.0 - 1.0;
            let root = Pos2::new(jc.x + f * bell_rx * 0.70, jc.y + (1.0 - f * f) * bell_ry * 0.10);
            let tlen = bell_ry * (3.1 + (1.0 - f.abs()) * 1.45);
            let w1 = (pulse_phase - 1.15 + ti as f32 * 0.65).sin() * bell_rx * 0.44;
            let w2 = (pulse_phase - 2.45 + ti as f32 * 0.82).sin() * bell_rx * 0.62;
            canvas.push_bezier_ribbon(
                root,
                Pos2::new(root.x + w1 + f * bell_rx * 0.16, root.y + tlen * 0.48),
                Pos2::new(root.x + w2 + f * bell_rx * 0.28, root.y + tlen),
                (bell_rx * 0.085).max(0.75),
                (bell_rx * 0.025).max(0.45),
                alpha_c(j_core, sf.a((176.0 * depth_vis).round() as u8)),
                alpha_c(j_fog_main, sf.a((20.0 * depth_vis).round() as u8)),
                6,
            );
        }

        // Translucent 3D domed umbrella bell + underside 3D rim cavity for volumetric thickness
        let bell_segs = 10usize;
        let mut bell_poly: Vec<(Pos2, Color32)> = Vec::with_capacity(bell_segs + 1);
        for i in 0..=bell_segs {
            let a = std::f32::consts::PI + (i as f32 / bell_segs as f32) * std::f32::consts::PI;
            let p = Pos2::new(jc.x + a.cos() * bell_rx, jc.y + a.sin() * bell_ry);
            let dome_top = (-a.sin()).clamp(0.0, 1.0);
            let col = lerp_color32(
                alpha_c(j_fog_main, sf.a((112.0 * depth_vis).round() as u8)),
                alpha_c(j_core, sf.a((198.0 * depth_vis).round() as u8)),
                dome_top,
            );
            bell_poly.push((p, col));
        }
        canvas.push_convex_poly_colored(&bell_poly);

        // 3D underside elliptical rim band giving unmistakable translucent bell volume
        canvas.push_ellipse_arc(
            jc,
            bell_rx * 0.94,
            bell_ry * 0.24,
            0.0,
            0.0,
            std::f32::consts::PI,
            (bell_rx * 0.085).max(0.8),
            alpha_c(j_core, sf.a((172.0 * depth_vis).round() as u8)),
            10,
        );
        // Bright outer bell crest arc
        canvas.push_ellipse_arc(
            jc,
            bell_rx,
            bell_ry,
            0.0,
            std::f32::consts::PI,
            TAU,
            (bell_rx * 0.09).max(0.85),
            alpha_c(j_core, sf.a((222.0 * depth_vis).round() as u8)),
            12,
        );
        // Pulsing internal bioluminescent core inside the translucent bell
        let core_pulse = 0.85 + 0.15 * contract;
        canvas.push_circle_filled(
            jc - Vec2::new(0.0, bell_ry * 0.36),
            (bell_rx * 0.33 * core_pulse).max(1.4),
            alpha_c(
                Color32::from_rgb(238, 255, 252),
                sf.a((164.0 * depth_vis * core_pulse).round() as u8),
            ),
            9,
        );
    }

    // 6. Foreground grounded seabed trench ridge + swaying kelp fronds
    let near_trench_wx: &[(f32, f32)] = &[
        (-10.0, -2.55),
        (-5.0, -2.42),
        (-0.6, -2.62),
        (2.4, -2.28),
        (4.8, -1.96),
        (9.5, -2.14),
    ];
    let near_pts: Vec<Pos2> = near_trench_wx
        .iter()
        .map(|&(wx, wy)| vol3d_project(sf, vp_vx, vp_vy, wx, wy, 2.55, focal).0)
        .collect();
    art_a_mountain_ridge(
        canvas,
        &near_pts,
        bot_y,
        alpha_c(Color32::from_rgb(9, 26, 38), sf.a(222)),
        alpha_c(Color32::from_rgb(4, 11, 20), sf.a(248)),
    );

    let kelp_specs: &[(f32, f32, f32, f32)] = &[
        (1.65, 3.25, 1.65, 0.56),
        (2.15, 2.90, 2.05, 0.74),
        (2.45, 2.55, 2.28, 0.96),
        (2.88, 2.70, 1.92, 0.82),
        (3.18, 2.48, 2.12, 0.90),
    ];
    for (ki, &(kx, kz, kh, depth_w)) in kelp_specs.iter().enumerate() {
        let ph = hash_range(seed, 910, 0, ki as u64, 0.0, TAU);
        let sw1 = organic_wave(t, 1.15, ph) * 0.34;
        let sw2 = organic_wave(t, 1.02, ph + 1.3) * 0.54;
        let base_wy = -1.08 * kz;
        let (k0, iz) = vol3d_project(sf, vp_vx, vp_vy, kx, base_wy, kz, focal);
        let (k1, _) = vol3d_project(sf, vp_vx, vp_vy, kx + sw1, base_wy + kh * 0.52, kz, focal);
        let (k2, _) = vol3d_project(sf, vp_vx, vp_vy, kx + sw2, base_wy + kh, kz, focal);

        let k_base = alpha_c(Color32::from_rgb(10, 42, 56), sf.a((156.0 + 80.0 * depth_w) as u8));
        let k_tip = alpha_c(
            lerp_color32(deep_cyan, seafoam, depth_w * 0.58),
            sf.a((142.0 + 76.0 * depth_w) as u8),
        );
        let stalk_w = (sf.len(16.0) * iz).clamp(2.2, 6.8);
        canvas.push_bezier_ribbon(k0, k1, k2, stalk_w, (stalk_w * 0.28).max(0.8), k_base, k_tip, 7);

        for bi in 0..3usize {
            let u = 0.28 + bi as f32 * 0.24;
            let root = quad_bezier(k0, k1, k2, u);
            let side: f32 = if (bi + ki) % 2 == 0 { -1.0 } else { 1.0 };
            let blen = (sf.len(82.0) * iz) * (1.05 - u * 0.32);
            let b_sway = organic_wave(t, 1.45, ph + bi as f32) * sf.len(7.0);
            let b_ctrl = root + Vec2::new(side * blen * 0.55, -blen * 0.35 + b_sway * 0.5);
            let b_tip = root + Vec2::new(side * blen, -blen * 0.20 + b_sway);
            canvas.push_bezier_ribbon(
                root,
                b_ctrl,
                b_tip,
                (stalk_w * 0.68).max(1.1),
                0.55,
                k_base,
                k_tip,
                4,
            );
        }
    }

    // 7. Twenty-two lively rising 3D volumetric plankton & specular bubble glints (epoch_life!)
    for idx in 0..22usize {
        let stream = 940 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.10, 0.21);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.14, 0.18);
        if life <= 0.01 {
            continue;
        }
        let wz = hash_range(seed, stream, epoch, 2, 2.2, 7.6);
        let wx0 = hash_range(seed, stream, epoch, 3, -4.8, 5.2) * (wz / 4.2);
        let wy0 = hash_range(seed, stream, epoch, 4, -3.2, -1.2);
        let rise = hash_range(seed, stream, epoch, 5, 3.6, 6.4);
        let ph = hash_range(seed, stream, epoch, 6, 0.0, TAU);
        let wx = wx0 + (p * 6.4 + ph).sin() * 0.26;
        let wy = wy0 + rise * p;
        let (pos, iz) = vol3d_project(sf, vp_vx, vp_vy, wx, wy, wz, focal);
        let depth_vis = art_a_smoothstep(8.2, 2.2, wz) * 0.62 + 0.38;

        if idx % 3 == 0 {
            let br = (sf.len(14.5) * iz).clamp(1.3, 5.4);
            let ba = sf.a((164.0 * life * depth_vis).round() as u8);
            canvas.push_circle_stroke(pos, br, sf.len(0.95).max(0.6), alpha_c(aqua_light, ba), 10);
            canvas.push_circle_filled(
                pos + Vec2::new(-br * 0.32, -br * 0.32),
                (br * 0.28).max(0.65),
                alpha_c(Color32::from_rgb(238, 254, 255), ba),
                6,
            );
        } else {
            let mr = (sf.len(7.6) * iz).clamp(0.85, 2.8);
            let col = if idx % 2 == 0 { aqua_light } else { seafoam };
            canvas.push_radial_glow(
                pos,
                mr * 4.2,
                col,
                sf.a((92.0 * life * depth_vis).round() as u8),
                8,
            );
            canvas.push_circle_filled(
                pos,
                mr,
                alpha_c(
                    Color32::from_rgb(230, 255, 252),
                    sf.a((228.0 * life * depth_vis).round() as u8),
                ),
                6,
            );
        }
    }
}

// ============================================================================
// 4. SolarSystem - True 3D Perspective Volumetric Orrery & Radiant Golden Sun
// ============================================================================
fn paint_solar_system_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let sun_core = Color32::from_rgb(255, 238, 152);
    let sun_gold = Color32::from_rgb(255, 204, 72);
    let sun_amber = Color32::from_rgb(248, 152, 38);
    let orbit_gold = Color32::from_rgb(236, 200, 126);
    let ring_gold = Color32::from_rgb(250, 222, 144);
    let ring_outer = Color32::from_rgb(228, 186, 110);

    // 1. Deep heliospheric cosmic wash + subtle golden zodiacal dust band
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(8, 12, 28), sf.a(48)),
        alpha_c(Color32::from_rgb(16, 14, 34), sf.a(38)),
    );
    let sun_c = sf.right_pt(490.0, 275.0);
    let dust_drift = organic_wave(t, 0.55, hash_range(seed, 1102, 0, 0, 0.0, TAU)) * sf.len(10.0);
    canvas.push_radial_glow(
        sf.right_pt(370.0, 305.0) + Vec2::new(dust_drift, 0.0),
        sf.len(165.0),
        Color32::from_rgb(176, 132, 66),
        sf.a(16),
        10,
    );
    canvas.push_radial_glow(
        sf.right_pt(610.0, 245.0) - Vec2::new(dust_drift * 0.7, 0.0),
        sf.len(135.0),
        Color32::from_rgb(196, 144, 72),
        sf.a(18),
        10,
    );

    // 2. Crisp twinkling heliosphere starfield (24 stars)
    for i in 0..24u64 {
        let s = 1110 + i;
        let u = hash_range(seed, s, 0, 0, 0.03, 0.97);
        let v = hash_range(seed, s, 0, 1, 0.04, 0.96);
        let pos = sf.uv(u, v);
        if pos.distance(sun_c) < sf.len(52.0) {
            continue;
        }
        let freq = hash_range(seed, s, 0, 2, 1.1, 2.8);
        let ph = hash_range(seed, s, 0, 3, 0.0, TAU);
        let tw = 0.38 + 0.62 * (0.5 + 0.5 * organic_wave(t, freq, ph));
        let r = sf.len(hash_range(seed, s, 0, 4, 0.85, 1.85)).max(0.65);
        let a = ((sf.a(136) as f32) * tw).round() as u8;
        let col = match hash_u64(seed, s, 0, 5) % 4 {
            0 => Color32::from_rgb(255, 232, 174),
            1 => Color32::from_rgb(174, 218, 255),
            _ => Color32::from_rgb(242, 244, 252),
        };
        if a > 4 {
            canvas.push_circle_filled(pos, r, alpha_c(col, a), 6);
        }
    }

    // 3. True 3D perspective camera around `sun_c`:
    // Planets on the near front arc (sin(angle) > 0) genuinely approach the viewer (smaller z_cam)
    // and swell larger & brighter; planets on the far rear arc (sin(angle) < 0) recede cleanly.
    let cam_dist = 9.4_f32;
    let focal = 660.0_f32;
    let pitch = 0.41_f32;
    let roll = -0.22_f32;
    let (sp, cp) = pitch.sin_cos();
    let (sr, cr) = roll.sin_cos();

    let project_ecliptic = |ox: f32, oy: f32, oz: f32| -> (Pos2, f32, f32) {
        let y_tilted = oy * cp - oz * sp;
        let z_cam = (cam_dist - oz * cp - oy * sp).max(2.0);
        let x_rot = ox * cr - y_tilted * sr;
        let y_rot = ox * sr + y_tilted * cr;
        let (pos, inv_z) = vol3d_project_from_vp(sf, sun_c, x_rot, y_rot, z_cam, focal);
        (pos, inv_z, z_cam)
    };

    struct SolarPlanet3D {
        r_world: f32,
        speed: f32,
        radius_canon: f32,
        body: Color32,
        shadow: Color32,
        highlight: Color32,
        eq_band: Option<Color32>,
        has_moon: bool,
        has_rings: bool,
    }

    let planets = [
        SolarPlanet3D {
            r_world: 0.86,
            speed: 1.80,
            radius_canon: 4.1,
            body: Color32::from_rgb(202, 192, 180),
            shadow: Color32::from_rgb(108, 102, 98),
            highlight: Color32::from_rgb(242, 236, 226),
            eq_band: None,
            has_moon: false,
            has_rings: false,
        },
        SolarPlanet3D {
            r_world: 1.26,
            speed: 1.25,
            radius_canon: 6.2,
            body: Color32::from_rgb(248, 206, 134),
            shadow: Color32::from_rgb(156, 114, 58),
            highlight: Color32::from_rgb(255, 238, 192),
            eq_band: None,
            has_moon: false,
            has_rings: false,
        },
        SolarPlanet3D {
            r_world: 1.72,
            speed: 0.85,
            radius_canon: 7.5,
            body: Color32::from_rgb(76, 174, 255),
            shadow: Color32::from_rgb(28, 72, 140),
            highlight: Color32::from_rgb(202, 238, 255),
            eq_band: None,
            has_moon: true,
            has_rings: false,
        },
        SolarPlanet3D {
            r_world: 2.18,
            speed: 0.62,
            radius_canon: 5.8,
            body: Color32::from_rgb(236, 110, 72),
            shadow: Color32::from_rgb(126, 48, 34),
            highlight: Color32::from_rgb(255, 168, 128),
            eq_band: None,
            has_moon: false,
            has_rings: false,
        },
        SolarPlanet3D {
            r_world: 2.74,
            speed: 0.38,
            radius_canon: 11.4,
            body: Color32::from_rgb(236, 180, 120),
            shadow: Color32::from_rgb(134, 86, 52),
            highlight: Color32::from_rgb(255, 226, 184),
            eq_band: Some(Color32::from_rgb(188, 114, 68)),
            has_moon: false,
            has_rings: false,
        },
        SolarPlanet3D {
            r_world: 3.30,
            speed: 0.26,
            radius_canon: 9.8,
            body: Color32::from_rgb(248, 218, 140),
            shadow: Color32::from_rgb(150, 116, 60),
            highlight: Color32::from_rgb(255, 242, 196),
            eq_band: Some(Color32::from_rgb(218, 176, 100)),
            has_moon: false,
            has_rings: true,
        },
    ];

    let mut orbit_angles = [0.0_f32; 6];
    let mut planet_z = [0.0_f32; 6];
    let mut planet_pos = [Pos2::ZERO; 6];
    let mut planet_inv_z = [0.0_f32; 6];
    let mut order: [usize; 6] = [0, 1, 2, 3, 4, 5];

    for i in 0..planets.len() {
        let init_a = hash_range(seed, 1150 + i as u64, 0, 0, 0.0, TAU);
        let ang = init_a + t * planets[i].speed;
        orbit_angles[i] = ang;
        let ox = ang.cos() * planets[i].r_world;
        let oz = ang.sin() * planets[i].r_world;
        let (pos, iz, z_cam) = project_ecliptic(ox, 0.0, oz);
        planet_pos[i] = pos;
        planet_inv_z[i] = iz;
        planet_z[i] = z_cam;
    }

    // Strict back-to-front 3D depth sorting (largest z_cam first)
    order.sort_by(|&a, &b| planet_z[b].total_cmp(&planet_z[a]));

    let draw_orbit_half = |canvas: &mut RoundedClipCanvas,
                           r_world: f32,
                           a_start: f32,
                           a_end: f32,
                           base_a: u8| {
        let steps = 16usize;
        let mut pts = Vec::with_capacity(steps + 1);
        for k in 0..=steps {
            let a = a_start + (a_end - a_start) * (k as f32 / steps as f32);
            let (p, iz, _) = project_ecliptic(a.cos() * r_world, 0.0, a.sin() * r_world);
            let rel_scale = (cam_dist * iz).clamp(0.65, 1.55);
            let w = (sf.len(0.95) * rel_scale).max(0.55);
            let alpha = ((sf.a(base_a) as f32) * (0.68 + 0.36 * rel_scale))
                .clamp(0.0, 255.0)
                .round() as u8;
            pts.push((p, w, alpha_c(orbit_gold, alpha)));
        }
        canvas.push_tapered_polyline(&pts);
    };

    let draw_planet_3d = |canvas: &mut RoundedClipCanvas, idx: usize| {
        let pl = &planets[idx];
        let ang = orbit_angles[idx];
        let pos = planet_pos[idx];
        let rel_scale = (cam_dist * planet_inv_z[idx]).clamp(0.72, 1.48);
        let pr = (sf.len(pl.radius_canon) * rel_scale).max(1.8);
        let depth_bright = art_a_smoothstep(cam_dist + 3.5, cam_dist - 3.0, planet_z[idx]);
        let pa = sf.a((192.0 + 54.0 * depth_bright).round() as u8);

        let saturn_tilt = -0.34_f32;
        if pl.has_rings {
            // Saturn Z-Layer 1: Back translucent ring system (PI..TAU) cleanly behind Saturn
            canvas.push_ellipse_arc(
                pos,
                pr * 2.48,
                pr * 0.82,
                saturn_tilt,
                std::f32::consts::PI,
                TAU,
                (pr * 0.24).max(0.85),
                alpha_c(ring_outer, sf.a((148.0 + 36.0 * depth_bright).round() as u8)),
                14,
            );
            canvas.push_ellipse_arc(
                pos,
                pr * 1.92,
                pr * 0.64,
                saturn_tilt,
                std::f32::consts::PI,
                TAU,
                (pr * 0.30).max(0.95),
                alpha_c(ring_gold, sf.a((192.0 + 36.0 * depth_bright).round() as u8)),
                14,
            );
        }

        // Fast orbiting Moon around Earth (using `art_b_ellipse_pt`)
        let moon_a = t * 4.4 + ang * 2.0;
        let moon_pos = art_b_ellipse_pt(pos, pr * 2.15, pr * 0.84, roll, moon_a);
        let moon_r = (pr * 0.29).max(0.95);
        if pl.has_moon && moon_a.sin() < 0.0 {
            canvas.push_circle_filled(
                moon_pos,
                moon_r,
                alpha_c(Color32::from_rgb(218, 228, 242), sf.a(196)),
                8,
            );
        }

        // Z-Layer 2: Shaded 3D planet sphere via `art_b_draw_planet`
        art_b_draw_planet(
            canvas,
            pos,
            sun_c,
            pr,
            pl.body,
            pl.shadow,
            pl.highlight,
            pa,
            pl.eq_band,
            if pl.has_rings { saturn_tilt } else { roll },
        );

        if pl.has_moon && moon_a.sin() >= 0.0 {
            canvas.push_circle_filled(
                moon_pos,
                moon_r,
                alpha_c(Color32::from_rgb(240, 246, 255), sf.a(234)),
                8,
            );
        }

        if pl.has_rings {
            // Saturn Z-Layer 3: Front translucent ring system (0..PI) wrapping in front of Saturn
            canvas.push_ellipse_arc(
                pos,
                pr * 1.92,
                pr * 0.64,
                saturn_tilt,
                0.0,
                std::f32::consts::PI,
                (pr * 0.30).max(0.95),
                alpha_c(ring_gold, sf.a((216.0 + 30.0 * depth_bright).round() as u8)),
                14,
            );
            canvas.push_ellipse_arc(
                pos,
                pr * 2.48,
                pr * 0.82,
                saturn_tilt,
                0.0,
                std::f32::consts::PI,
                (pr * 0.24).max(0.85),
                alpha_c(ring_outer, sf.a((176.0 + 28.0 * depth_bright).round() as u8)),
                14,
            );
        }
    };

    // 4. PASS 1 (Far 3D Layer): Back orbit arcs (PI..TAU) + all planets behind Sun (z_cam > cam_dist)
    for (idx, pl) in planets.iter().enumerate() {
        let base_a = 48u8.saturating_sub((idx as u8) * 3);
        draw_orbit_half(canvas, pl.r_world, std::f32::consts::PI, TAU, base_a);
    }
    for &idx in &order {
        if planet_z[idx] > cam_dist {
            draw_planet_3d(canvas, idx);
        }
    }

    // 5. PASS 2 (Hero Sun): Volumetric rotating golden coronal streamers + rich golden-amber photosphere
    let sun_r = sf.len(31.0).max(6.8);
    let sun_breathe = 0.94 + 0.06 * organic_wave(t, 0.95, hash_range(seed, 1180, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(sun_c, sf.len(166.0) * sun_breathe, sun_amber, sf.a(82), 14);
    canvas.push_radial_glow(sun_c, sf.len(106.0) * sun_breathe, sun_gold, sf.a(178), 14);
    canvas.push_radial_glow(
        sun_c,
        sf.len(62.0) * sun_breathe,
        Color32::from_rgb(255, 220, 96),
        sf.a(232),
        14,
    );

    // 6 volumetric soft rotating golden coronal streamers curving smoothly outward
    for s_idx in 0..6u64 {
        let base_a = (s_idx as f32) * (TAU / 6.0)
            + hash_range(seed, 1184, 0, s_idx, -0.22, 0.22)
            + t * 0.42;
        let pulse = 0.70 + 0.30 * organic_wave(t, 1.35 + s_idx as f32 * 0.14, s_idx as f32 * 1.4);
        let dir0 = Vec2::new(base_a.cos(), base_a.sin());
        let dir1 = Vec2::new((base_a + 0.16).cos(), (base_a + 0.16).sin());
        let dir2 = Vec2::new((base_a + 0.30).cos(), (base_a + 0.30).sin());
        let reach = sun_r * (2.65 + 0.55 * pulse);
        let sa = sf.a((88.0 * pulse).round() as u8);
        let spine = [
            (sun_c + dir0 * (sun_r * 0.85), sun_r * 0.34, alpha_c(sun_gold, sa)),
            (
                sun_c + dir1 * (reach * 0.54),
                sun_r * 0.44,
                alpha_c(sun_amber, (sa as f32 * 0.52) as u8),
            ),
            (sun_c + dir2 * reach, sun_r * 0.16, zero),
        ];
        art_a_feathered_ribbon(canvas, &spine);
    }

    // 3 curved solar prominence plasma loops hugging the photosphere
    for p_idx in 0..3u64 {
        let s = 1190 + p_idx;
        let base_a = hash_range(seed, s, 0, 0, 0.0, TAU) + t * (0.34 + p_idx as f32 * 0.09);
        let lift = 0.65 + 0.35 * organic_wave(t, 1.25 + p_idx as f32 * 0.19, p_idx as f32 * 1.9);
        let span = 0.54_f32;
        let a0 = base_a - span * 0.5;
        let a2 = base_a + span * 0.5;
        let p0 = sun_c + Vec2::new(a0.cos(), a0.sin()) * (sun_r * 0.95);
        let p2 = sun_c + Vec2::new(a2.cos(), a2.sin()) * (sun_r * 0.95);
        let p1 = sun_c + Vec2::new(base_a.cos(), base_a.sin()) * (sun_r * (1.28 + 0.18 * lift));
        let prom_a = ((sf.a(118) as f32) * lift).round() as u8;
        canvas.push_bezier_ribbon(
            p0,
            p1,
            p2,
            sf.len(2.6).max(0.95),
            sf.len(1.4).max(0.6),
            alpha_c(sun_amber, prom_a),
            alpha_c(sun_gold, prom_a / 2),
            6,
        );
    }

    // Rich golden-amber sunlit photosphere disc (generous warm gold pixel coverage!)
    canvas.push_circle_filled(
        sun_c,
        sun_r,
        alpha_c(Color32::from_rgb(255, 176, 46), sf.a(252)),
        26,
    );
    canvas.push_circle_filled(sun_c, sun_r * 0.89, alpha_c(sun_gold, sf.a(254)), 22);
    canvas.push_circle_filled(sun_c, sun_r * 0.56, alpha_c(sun_core, sf.a(248)), 16);

    // 6. PASS 3 (Near 3D Layer): Front orbit arcs (0..PI) + all planets in front of Sun
    for (idx, pl) in planets.iter().enumerate() {
        let base_a = 72u8.saturating_sub((idx as u8) * 4);
        draw_orbit_half(canvas, pl.r_world, 0.0, std::f32::consts::PI, base_a);
    }
    for &idx in &order {
        if planet_z[idx] <= cam_dist {
            draw_planet_3d(canvas, idx);
        }
    }

    // 7. Crisp curving 3D comet gliding gracefully across the upper cosmos (epoch_life!)
    let c_stream = 1225u64;
    let c_rate = hash_range(seed, c_stream, 0, 0, 0.16, 0.24);
    let (c_epoch, c_cycle) = epoch_life(t, c_rate, hash_unit(seed, c_stream, 0, 1));
    let c_win = 0.68_f32;
    if c_cycle < c_win {
        let p = c_cycle / c_win;
        let fade = art_a_life_alpha(p, 0.16, 0.24);
        let ox0 = hash_range(seed, c_stream, c_epoch, 2, 2.6, 4.0);
        let oy0 = hash_range(seed, c_stream, c_epoch, 3, 2.0, 3.2);
        let oz0 = hash_range(seed, c_stream, c_epoch, 4, -2.4, -0.8);
        let ox2 = hash_range(seed, c_stream, c_epoch, 5, -4.6, -2.4);
        let oy2 = hash_range(seed, c_stream, c_epoch, 6, 0.8, 2.0);
        let oz2 = hash_range(seed, c_stream, c_epoch, 7, 1.2, 2.6);

        let eval_comet = |u: f32| -> (Pos2, f32) {
            let mt = 1.0 - u;
            let cx = mt * ox0 + u * ox2;
            let cy = mt * oy0 + u * oy2 + 0.65 * (u * std::f32::consts::PI).sin();
            let cz = mt * oz0 + u * oz2;
            let (pos, iz, _) = project_ecliptic(cx, cy, cz);
            (pos, iz)
        };

        let ion_col = Color32::from_rgb(154, 232, 255);
        let ca = ((sf.a(194) as f32) * fade).round() as u8;
        if ca > 4 {
            let tail_steps = 6usize;
            let mut tail_pts = Vec::with_capacity(tail_steps + 1);
            for k in 0..=tail_steps {
                let frac = k as f32 / tail_steps as f32;
                let s_t = (p - (1.0 - frac) * 0.24).clamp(0.0, 1.0);
                let (pos, iz) = eval_comet(s_t);
                let w = (sf.len(0.6 + frac * 2.6) * (cam_dist * iz)).max(0.45);
                let col = alpha_c(ion_col, ((ca as f32) * frac * frac).round() as u8);
                tail_pts.push((pos, w, col));
            }
            canvas.push_tapered_polyline(&tail_pts);
            let (head, h_iz) = eval_comet(p);
            let h_scale = (cam_dist * h_iz).clamp(0.75, 1.45);
            canvas.push_radial_glow(
                head,
                (sf.len(10.5) * h_scale).max(3.5),
                ion_col,
                ((ca as f32) * 0.62) as u8,
                8,
            );
            canvas.push_circle_filled(
                head,
                (sf.len(2.2) * h_scale).max(1.0),
                alpha_c(Color32::WHITE, ca),
                8,
            );
        }
    }
}

// ============================================================================
// 5. StormfrontLightning - 3D Volumetric Storm Ceiling & Depth-Layered Bolts
// ============================================================================
fn paint_stormfront_lightning_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let cloud_deep = Color32::from_rgb(20, 26, 44);
    let cloud_mid = Color32::from_rgb(42, 52, 86);
    let cloud_silver = Color32::from_rgb(144, 162, 224);
    let arc_blue = Color32::from_rgb(126, 196, 255);
    let arc_ice = Color32::from_rgb(198, 234, 255);
    let bolt_white = Color32::from_rgb(246, 252, 255);

    let vp_vx = 415.0_f32;
    let vp_vy = 395.0_f32;
    let focal = 285.0_f32;

    // 1. Three lively staggered 3D lightning bolt channels (far z=6.6, mid z=4.2, near z=2.5)
    let bolt_depths: [f32; 3] = [6.6, 4.2, 2.5];
    let mut bolts: [(u64, u64, f32, f32); 3] = [(0, 0, 0.0, 0.0); 3];
    let mut bolt_flash_max = 0.0_f32;

    for b in 0..3usize {
        let s = 2420 + b as u64;
        let rate = match b {
            0 => 0.44,
            1 => 0.36,
            _ => 0.29,
        };
        let phase = (hash_unit(seed, s, 0, 0) + (b as f32) * 0.33).fract();
        let (epoch, life) = epoch_life(t, rate, phase);
        let flash = if (0.02..=0.60).contains(&life) {
            let local = (life - 0.02) / 0.58;
            let primary = (1.0 - (local * 1.82).min(1.0)).powf(1.22);
            let restrike = if local > 0.25 && local < 0.88 {
                let r = (local - 0.25) / 0.63;
                (1.0 - r).powf(1.50) * 0.86
            } else {
                0.0
            };
            primary.max(restrike)
        } else {
            0.0
        };
        let wx_origin = hash_range(seed, s, epoch, 1, -0.6, 3.6) * (bolt_depths[b] / 3.8);
        bolts[b] = (s, epoch, flash, wx_origin);
        bolt_flash_max = bolt_flash_max.max(flash);
    }

    // Distant sheet-lightning pulse illuminating upper thunderheads between direct strikes
    let (sh_ep, sh_life) = epoch_life(t, 0.56, hash_unit(seed, 2418, 0, 0));
    let sheet_flash = if sh_life < 0.38 {
        let q = sh_life / 0.38;
        (q * std::f32::consts::PI).sin().powf(1.45) * hash_range(seed, 2418, sh_ep, 1, 0.42, 0.82)
    } else {
        0.0
    };
    let sky_illum = bolt_flash_max.max(sheet_flash * 0.85);

    // 2. Brooding 3D storm sky wash reacting cleanly to live lightning flash
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(
            lerp_color32(
                Color32::from_rgb(14, 20, 36),
                Color32::from_rgb(60, 82, 142),
                sky_illum * 0.52,
            ),
            sf.a(76),
        ),
        alpha_c(Color32::from_rgb(11, 15, 28), sf.a(54)),
    );

    // Helper: projects one 3D volumetric cumulonimbus cloud deck at depth `wz` with feathered
    // atmospheric mist bottom (ZERO circle seams) and live internal 3D lightning illumination!
    let top_y = rect.top() - 2.0;
    let draw_3d_cloud_ceiling = |canvas: &mut RoundedClipCanvas,
                                 wz: f32,
                                 base_wy: f32,
                                 drift_spd: f32,
                                 deck_illum: f32,
                                 lit_wx: f32,
                                 dark_rgb: Color32,
                                 lit_rgb: Color32,
                                 base_a: f32,
                                 stream: u64| {
        let ph = hash_range(seed, stream, 0, 0, 0.0, TAU);
        let drift_wx = organic_wave(t, drift_spd, ph) * 1.15;
        const SEGS: usize = 10;
        let span_wx = wz * 3.1;

        let mut pts = [Pos2::ZERO; SEGS + 1];
        let mut local_glow = [0.0_f32; SEGS + 1];
        let mut mist_h = [0.0_f32; SEGS + 1];

        for i in 0..=SEGS {
            let f = i as f32 / SEGS as f32;
            let wx = -span_wx + 2.0 * span_wx * f;
            let billow = (wx * 0.58 + t * drift_spd * 1.2 + ph).sin() * 0.34
                + (wx * 1.15 - t * drift_spd * 0.8 + ph * 1.4).cos() * 0.22;
            let wy = base_wy + billow;
            let (p, iz) = vol3d_project(sf, vp_vx, vp_vy, wx + drift_wx, wy, wz, focal);
            pts[i] = p;
            mist_h[i] = (sf.len(165.0) * iz).clamp(18.0, 62.0);
            let dist_x = ((wx - lit_wx) / (wz * 0.95)).abs();
            let prox = (1.0 - dist_x).clamp(0.0, 1.0);
            local_glow[i] = (deck_illum * (0.28 + 0.72 * prox * prox)).clamp(0.0, 1.0);
        }

        for i in 0..SEGS {
            let a = pts[i];
            let b = pts[i + 1];
            let g0 = local_glow[i];
            let g1 = local_glow[i + 1];
            let c_top0 = alpha_c(lerp_color32(dark_rgb, lit_rgb, g0 * 0.55), sf.a(base_a as u8));
            let c_top1 = alpha_c(lerp_color32(dark_rgb, lit_rgb, g1 * 0.55), sf.a(base_a as u8));
            let c_bot0 = alpha_c(
                lerp_color32(dark_rgb, lit_rgb, 0.16 + g0 * 0.78),
                sf.a((base_a * 0.74 + 54.0 * g0).min(242.0) as u8),
            );
            let c_bot1 = alpha_c(
                lerp_color32(dark_rgb, lit_rgb, 0.16 + g1 * 0.78),
                sf.a((base_a * 0.74 + 54.0 * g1).min(242.0) as u8),
            );
            let c_rim0 = alpha_c(
                lerp_color32(dark_rgb, arc_blue, 0.18 + g0 * 0.72),
                sf.a((46.0 + 78.0 * g0).min(210.0) as u8),
            );
            let c_rim1 = alpha_c(
                lerp_color32(dark_rgb, arc_blue, 0.18 + g1 * 0.72),
                sf.a((46.0 + 78.0 * g1).min(210.0) as u8),
            );

            canvas.push_quad(
                Pos2::new(a.x, top_y),
                c_top0,
                Pos2::new(b.x, top_y),
                c_top1,
                b,
                c_bot1,
                a,
                c_bot0,
            );
            // Smooth feathered atmospheric mist underside fading seamlessly to TRANSPARENT
            canvas.push_quad(
                a,
                c_rim0,
                b,
                c_rim1,
                Pos2::new(b.x, b.y + mist_h[i + 1]),
                zero,
                Pos2::new(a.x, a.y + mist_h[i]),
                zero,
            );
        }
    };

    // Helper: draws one 3D perspective forked lightning channel at depth `wz`
    let draw_3d_bolt = |canvas: &mut RoundedClipCanvas,
                        s: u64,
                        epoch: u64,
                        flash: f32,
                        wx_origin: f32,
                        wz: f32,
                        y_top_w: f32| {
        if flash <= 0.03 {
            return;
        }
        let depth_vis = art_a_smoothstep(8.2, 2.2, wz) * 0.58 + 0.42;
        let steps = 7usize;
        let y_bot_w = hash_range(seed, s, epoch, 2, -1.55, -0.65);

        let mut spine = [Pos2::ZERO; 8];
        let mut spine_iz = [0.0_f32; 8];
        let mut cur_x = wx_origin;
        for k in 0..=steps {
            let frac = k as f32 / steps as f32;
            if k > 0 {
                cur_x += hash_range(seed, s, epoch, 10 + k as u64, -0.42, 0.42) * (wz / 3.2);
            }
            let cur_y = y_top_w + (y_bot_w - y_top_w) * frac;
            let (p, iz) = vol3d_project(sf, vp_vx, vp_vy, cur_x, cur_y, wz, focal);
            spine[k] = p;
            spine_iz[k] = iz;
        }

        // Volumetric cloud-base ionized bloom
        canvas.push_radial_glow(
            spine[0],
            (sf.len(320.0) * spine_iz[0]).clamp(26.0, 118.0),
            arc_blue,
            ((sf.a(128) as f32) * flash * depth_vis).round() as u8,
            10,
        );

        let halo_a = ((sf.a(116) as f32) * flash * depth_vis).round() as u8;
        let sheath_a = ((sf.a(188) as f32) * flash * depth_vis).round() as u8;
        let core_a = ((sf.a(250) as f32) * flash * depth_vis).round() as u8;

        let mut halo_pts = Vec::with_capacity(steps + 1);
        let mut sheath_pts = Vec::with_capacity(steps + 1);
        let mut core_pts = Vec::with_capacity(steps + 1);
        for k in 0..=steps {
            let taper = 1.0 - (k as f32 / steps as f32) * 0.66;
            let scale = (spine_iz[k] * 3.1).clamp(0.45, 1.35);
            let p = spine[k];
            halo_pts.push((p, (sf.len(9.6) * taper * scale).max(2.0), alpha_c(arc_blue, halo_a)));
            sheath_pts.push((p, (sf.len(4.2) * taper * scale).max(1.0), alpha_c(arc_ice, sheath_a)));
            core_pts.push((p, (sf.len(1.8) * taper * scale).max(0.6), alpha_c(bolt_white, core_a)));
        }
        canvas.push_tapered_polyline(&halo_pts);
        canvas.push_tapered_polyline(&sheath_pts);
        canvas.push_tapered_polyline(&core_pts);

        // 2-3 secondary organic branches forking off the 3D leader
        for &fork_idx in &[2usize, 4usize, 5usize] {
            if fork_idx == 5 && hash_unit(seed, s, epoch, 28) < 0.45 {
                continue;
            }
            let dir_x = if hash_unit(seed, s, epoch, 30 + fork_idx as u64) > 0.5 {
                1.0_f32
            } else {
                -1.0_f32
            };
            let sc = (spine_iz[fork_idx] * 3.0).clamp(0.45, 1.3);
            let f0 = spine[fork_idx];
            let f1 = f0
                + Vec2::new(
                    sf.len(dir_x * hash_range(seed, s, epoch, 40 + fork_idx as u64, 20.0, 42.0)) * sc,
                    sf.len(hash_range(seed, s, epoch, 50 + fork_idx as u64, 30.0, 54.0)) * sc,
                );
            let f2 = f1
                + Vec2::new(
                    sf.len(dir_x * hash_range(seed, s, epoch, 60 + fork_idx as u64, 16.0, 38.0)) * sc,
                    sf.len(hash_range(seed, s, epoch, 70 + fork_idx as u64, 28.0, 50.0)) * sc,
                );
            canvas.push_tapered_polyline(&[
                (f0, (sf.len(3.8) * sc).max(1.0), alpha_c(arc_blue, (halo_a as f32 * 0.78) as u8)),
                (f1, (sf.len(2.2) * sc).max(0.7), alpha_c(arc_blue, (halo_a as f32 * 0.50) as u8)),
                (f2, 0.5, zero),
            ]);
            canvas.push_tapered_polyline(&[
                (f0, (sf.len(1.3) * sc).max(0.55), alpha_c(bolt_white, (core_a as f32 * 0.84) as u8)),
                (f1, (sf.len(0.85) * sc).max(0.45), alpha_c(arc_ice, (core_a as f32 * 0.56) as u8)),
                (f2, 0.45, zero),
            ]);
        }
    };

    // 3. Interleaved Back-to-Front 3D Cloud Ceilings (z = 7.0 -> 4.2 -> 2.2) & Depth-Matched Bolts!
    // Far ceiling (z = 7.0) + far bolt (z = 6.6)
    draw_3d_cloud_ceiling(
        canvas,
        7.0,
        5.55,
        0.58,
        bolts[0].2.max(sheet_flash * 0.85),
        bolts[0].3,
        cloud_mid,
        cloud_silver,
        152.0,
        2401,
    );
    draw_3d_bolt(canvas, bolts[0].0, bolts[0].1, bolts[0].2, bolts[0].3, bolt_depths[0], 5.4);

    // Mid ceiling (z = 4.2) + mid bolt (z = 4.2)
    draw_3d_cloud_ceiling(
        canvas,
        4.2,
        3.65,
        0.78,
        bolts[1].2.max(sheet_flash * 0.55),
        bolts[1].3,
        Color32::from_rgb(30, 38, 66),
        cloud_silver,
        192.0,
        2402,
    );
    draw_3d_bolt(canvas, bolts[1].0, bolts[1].1, bolts[1].2, bolts[1].3, bolt_depths[1], 3.55);

    // Near ominous overhanging foreground storm ceiling (z = 2.2) + hero near bolt (z = 2.5)
    draw_3d_bolt(canvas, bolts[2].0, bolts[2].1, bolts[2].2, bolts[2].3, bolt_depths[2], 2.52);
    draw_3d_cloud_ceiling(
        canvas,
        2.2,
        2.28,
        1.02,
        bolts[2].2.max(bolts[1].2 * 0.35),
        bolts[2].3,
        cloud_deep,
        arc_blue,
        234.0,
        2403,
    );

    // 4. Two Depth Layers of Isotropic Wind-Driven Storm Rain (far misty + near crisp bright!)
    let rain_dir = Vec2::new(-0.25, 0.968).normalized();
    for i in 0..32u64 {
        let s = 2460 + i;
        let near = i >= 16;
        let rate = hash_range(
            seed,
            s,
            0,
            0,
            if near { 0.78 } else { 0.48 },
            if near { 1.32 } else { 0.84 },
        );
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.04, 1.20);
        let origin = Pos2::new(sf.uv(start_u, 0.0).x, rect.top() - sf.len(38.0));
        let travel = (rect.height() + sf.len(86.0)) / rain_dir.y;
        let head = origin + rain_dir * (life * travel);
        let streak_len = sf.len(hash_range(
            seed,
            s,
            epoch,
            3,
            if near { 42.0 } else { 22.0 },
            if near { 68.0 } else { 38.0 },
        ))
        .max(10.0);
        let tail = head - rain_dir * streak_len;

        let base_a = if near { 86.0 } else { 44.0 };
        let a = ((sf.a(base_a as u8) as f32) * (0.65 + 0.60 * sky_illum))
            .round()
            .clamp(0.0, 255.0) as u8;
        if a > 3 {
            let rcol = if near { arc_ice } else { arc_blue };
            canvas.push_thick_segment_gradient(
                tail,
                zero,
                head,
                alpha_c(rcol, a),
                0.45,
                sf.len(if near { 1.25 } else { 0.75 }).max(0.55),
            );
        }
    }
}

// ============================================================================
// 6. GlacierFrost - 3D Volumetric Ice Cavern, Prism Rays & Branched Snowflakes
// ============================================================================
fn paint_glacier_frost_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let ice_cyan = Color32::from_rgb(132, 224, 255);
    let frost_white = Color32::from_rgb(234, 248, 255);
    let deep_glacier = Color32::from_rgb(38, 108, 180);
    let prism_teal = Color32::from_rgb(88, 196, 246);
    let mist_ice = Color32::from_rgb(76, 152, 214);

    let vp_vx = 415.0_f32;
    let vp_vy = 295.0_f32;
    let focal = 310.0_f32;

    // 1. Crisp arctic cobalt-ice cavern wash + soft glacial light blooms
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(13, 36, 70), sf.a(62)),
        alpha_c(Color32::from_rgb(26, 78, 130), sf.a(54)),
    );
    let glow_drift = organic_wave(t, 0.75, hash_range(seed, 2100, 0, 0, 0.0, TAU)) * sf.len(16.0);
    canvas.push_radial_glow(
        sf.top_right_pt(650.0, 90.0) + Vec2::new(glow_drift * 0.7, 0.0),
        sf.len(175.0),
        ice_cyan,
        sf.a(46),
        12,
    );
    canvas.push_radial_glow(
        sf.bot_right_pt(645.0, 475.0) - Vec2::new(glow_drift * 0.5, 0.0),
        sf.len(190.0),
        deep_glacier,
        sf.a(58),
        12,
    );

    // Helper: draws one 3D faceted glacial ice spire (either rising from floor or hanging from ceiling)
    let draw_3d_ice_spire = |canvas: &mut RoundedClipCanvas,
                             wx: f32,
                             base_wy: f32,
                             tip_dy: f32,
                             half_w: f32,
                             lean: f32,
                             wz: f32,
                             shimmer: f32| {
        let depth_vis = art_a_smoothstep(8.8, 2.2, wz) * 0.62 + 0.38;
        let (b_l, _) = vol3d_project(sf, vp_vx, vp_vy, wx - half_w, base_wy, wz, focal);
        let (b_c, iz) = vol3d_project(sf, vp_vx, vp_vy, wx, base_wy, wz - 0.14, focal);
        let (b_r, _) = vol3d_project(sf, vp_vx, vp_vy, wx + half_w, base_wy, wz, focal);
        let (m_l, _) = vol3d_project(
            sf,
            vp_vx,
            vp_vy,
            wx - half_w * 0.58 + tip_dy * lean * 0.55,
            base_wy + tip_dy * 0.62,
            wz,
            focal,
        );
        let (m_r, _) = vol3d_project(
            sf,
            vp_vx,
            vp_vy,
            wx + half_w * 0.50 + tip_dy * lean * 0.55,
            base_wy + tip_dy * 0.68,
            wz,
            focal,
        );
        let (tip, _) = vol3d_project(
            sf,
            vp_vx,
            vp_vy,
            wx + tip_dy * lean,
            base_wy + tip_dy,
            wz - 0.06,
            focal,
        );

        let sh_rgb = lerp_color32(mist_ice, deep_glacier, depth_vis);
        let lt_rgb = lerp_color32(ice_cyan, frost_white, 0.45 + 0.45 * depth_vis);
        let shadow_a = sf.a((76.0 * depth_vis * shimmer).round() as u8);
        let lit_a = sf.a((112.0 * depth_vis * shimmer).round() as u8);
        let edge_a = sf.a((186.0 * depth_vis * shimmer).round() as u8);

        canvas.push_quad(
            tip,
            alpha_c(prism_teal, lit_a),
            m_l,
            alpha_c(sh_rgb, shadow_a),
            b_l,
            alpha_c(sh_rgb, shadow_a / 2),
            b_c,
            alpha_c(sh_rgb, shadow_a),
        );
        canvas.push_quad(
            tip,
            alpha_c(lt_rgb, lit_a),
            b_c,
            alpha_c(prism_teal, shadow_a),
            b_r,
            alpha_c(sh_rgb, shadow_a / 2),
            m_r,
            alpha_c(ice_cyan, lit_a),
        );
        let rw = (sf.len(4.6) * iz).clamp(0.65, 1.9);
        canvas.push_thick_segment_gradient(tip, alpha_c(frost_white, edge_a), b_c, zero, rw, 0.45);
        canvas.push_thick_segment_gradient(
            tip,
            alpha_c(frost_white, (edge_a as f32 * 0.82) as u8),
            m_r,
            alpha_c(ice_cyan, edge_a / 3),
            (rw * 0.78).max(0.55),
            0.45,
        );
    };

    // 2. Far Misty 3D Ice Cavern Arches & Distant Spires (z = 6.8..7.5, grounded past viewport borders)
    let far_arches: &[(f32, f32, f32, f32, f32, f32)] = &[
        (-5.8, -7.6, 4.6, 2.0, 0.12, 7.2),
        (-1.4, -7.9, 3.8, 1.7, 0.05, 7.5),
        (3.4, -7.4, 5.2, 2.1, -0.08, 7.0),
        (7.2, -7.2, 6.0, 2.3, -0.14, 6.8),
        // Upper cavern stalactite arch overhang (anchored past top border)
        (2.8, 7.6, -4.0, 1.8, -0.10, 7.2),
        (6.6, 7.3, -4.9, 2.2, -0.16, 6.9),
    ];
    for (idx, &(wx, by, dy, hw, lean, wz)) in far_arches.iter().enumerate() {
        let sh = 0.78 + 0.22 * organic_wave(t, 0.72 + idx as f32 * 0.08, idx as f32 * 1.1);
        draw_3d_ice_spire(canvas, wx, by, dy, hw, lean, wz, sh);
    }

    // 3. Sweeping Volumetric Internal Cyan-White Prism Refraction Beams (lively smooth sweep!)
    for b in 0..4u64 {
        let s = 2108 + b;
        let sway = organic_wave(t, 0.88 + b as f32 * 0.14, hash_range(seed, s, 0, 0, 0.0, TAU))
            * sf.len(26.0);
        let top_x = 465.0 + (b as f32) * 96.0 + hash_range(seed, s, 0, 1, -16.0, 16.0);
        let beam_hw = sf.len(hash_range(seed, s, 0, 2, 24.0, 44.0));
        let p_top = sf.top_right_pt(top_x, -12.0) + Vec2::new(sway, 0.0);
        let dir = Vec2::new(-0.55, 0.835).normalized();
        let p_mid = p_top + dir * sf.len(225.0);
        let p_bot = p_top + dir * sf.len(455.0);
        let pulse = 0.68 + 0.32 * organic_wave(t, 1.15 + b as f32 * 0.15, b as f32 * 1.7);
        let ba = ((sf.a(38) as f32) * pulse).round() as u8;
        if ba > 2 {
            let spine = [
                (p_top, beam_hw * 0.55, alpha_c(frost_white, ba)),
                (p_mid, beam_hw * 0.95, alpha_c(ice_cyan, (ba as f32 * 0.54) as u8)),
                (p_bot, beam_hw * 1.25, zero),
            ];
            art_a_feathered_ribbon(canvas, &spine);
        }
    }

    // 4. Mid Translucent Crystalline Spires (z = 4.4..4.7, strictly grounded past floor & ceiling)
    let mid_spires: &[(f32, f32, f32, f32, f32, f32)] = &[
        (1.9, -4.95, 3.25, 0.90, -0.10, 4.7),
        (3.3, -4.75, 3.90, 0.98, -0.05, 4.5),
        (4.6, -4.85, 3.55, 0.92, 0.08, 4.6),
        (3.4, 4.85, -2.85, 0.84, -0.14, 4.6),
        (4.7, 4.65, -3.30, 0.94, -0.06, 4.4),
    ];
    for (idx, &(wx, by, dy, hw, lean, wz)) in mid_spires.iter().enumerate() {
        let s = 2116 + idx as u64;
        let hv = hash_range(seed, s, 0, 0, 0.90, 1.12);
        let sh = 0.74 + 0.26 * organic_wave(t, 0.95 + idx as f32 * 0.11, idx as f32 * 1.5);
        draw_3d_ice_spire(canvas, wx, by, dy * hv, hw, lean, wz, sh);
    }

    // 5. Near Razor-Crisp Bottom-Right & Top-Right Faceted Glacial Ice Clusters (z = 2.4..2.7)
    let near_spires: &[(f32, f32, f32, f32, f32, f32)] = &[
        (1.05, -2.85, 1.48, 0.42, -0.14, 2.7),
        (1.68, -2.72, 2.08, 0.50, -0.06, 2.55),
        (2.26, -2.60, 2.42, 0.54, -0.02, 2.42),
        (2.82, -2.68, 1.88, 0.48, 0.08, 2.52),
        // Hanging razor-crisp upper-right cavern crystal icicles
        (1.98, 2.80, -1.45, 0.36, -0.16, 2.62),
        (2.68, 2.66, -1.78, 0.44, -0.10, 2.48),
    ];
    for (idx, &(wx, by, dy, hw, lean, wz)) in near_spires.iter().enumerate() {
        let s = 2124 + idx as u64;
        let hv = hash_range(seed, s, 0, 0, 0.90, 1.12);
        let sh = 0.74 + 0.26 * organic_wave(t, 1.18 + idx as f32 * 0.13, idx as f32 * 1.6);
        draw_3d_ice_spire(canvas, wx, by, dy * hv, hw, lean, wz, sh);
    }

    // 6. Sixteen Lively Depth-Sorted Rotating 6-Point Branched Crystalline Snowflakes!
    struct Flake3D {
        pos: Pos2,
        wz: f32,
        rad: f32,
        rot: f32,
        arm_w: f32,
        col: Color32,
        alpha: u8,
        is_hero: bool,
    }
    let mut flakes: Vec<Flake3D> = Vec::with_capacity(16);
    for i in 0..16u64 {
        let s = 2150 + i;
        let is_hero = i < 6;
        let wz = if is_hero {
            hash_range(seed, s, 0, 9, 2.1, 3.4)
        } else {
            hash_range(seed, s, 0, 9, 4.0, 6.8)
        };
        let rate = if is_hero {
            hash_range(seed, s, 0, 0, 0.12, 0.22)
        } else {
            hash_range(seed, s, 0, 0, 0.08, 0.15)
        };
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);
        let fade = art_a_life_alpha(life, 0.14, 0.18);
        if fade <= 0.01 {
            continue;
        }
        let span_x = wz * 1.48;
        let span_y = wz * 1.12;
        let wx0 = hash_range(seed, s, epoch, 2, -span_x * 0.85, span_x * 1.15);
        let wind = hash_range(seed, s, epoch, 3, -span_x * 0.35, -span_x * 0.12);
        let sway = organic_wave(t + i as f32 * 0.7, 1.25, hash_range(seed, s, epoch, 4, 0.0, TAU))
            * (wz * 0.08);
        let wx = wx0 + wind * life + sway;
        let wy = span_y - life * (2.22 * span_y);
        let (pos, iz) = vol3d_project(sf, vp_vx, vp_vy, wx, wy, wz, focal);
        let depth_vis = art_a_smoothstep(7.4, 2.0, wz) * 0.56 + 0.44;
        let rad = (sf.len(if is_hero {
            hash_range(seed, s, epoch, 5, 22.0, 32.0)
        } else {
            hash_range(seed, s, epoch, 5, 18.0, 26.0)
        }) * iz)
            .clamp(2.2, 13.5);
        let rot = t * hash_range(seed, s, epoch, 6, 0.65, 1.35)
            * (if i % 2 == 0 { 1.0 } else { -1.0 })
            + hash_range(seed, s, epoch, 7, 0.0, TAU);
        let col = if i % 3 == 0 { frost_white } else { ice_cyan };
        let alpha = sf.a(((if is_hero { 196.0 } else { 142.0 }) * fade * depth_vis).round() as u8);
        flakes.push(Flake3D {
            pos,
            wz,
            rad,
            rot,
            arm_w: (sf.len(if is_hero { 3.2 } else { 2.6 }) * iz).clamp(0.65, 1.45),
            col,
            alpha,
            is_hero,
        });
    }
    // Depth-sort snowflakes back-to-front
    flakes.sort_by(|a, b| b.wz.total_cmp(&a.wz));
    for fl in &flakes {
        art_b_draw_snowflake(
            canvas,
            fl.pos,
            fl.rad,
            fl.rot,
            fl.arm_w,
            fl.col,
            ice_cyan,
            fl.alpha,
            fl.is_hero,
        );
    }

    // 7. Ten twinkling 3D diamond frost-crystal glints (epoch_life!)
    for i in 0..10u64 {
        let s = 2180 + i;
        let rate = hash_range(seed, s, 0, 0, 0.14, 0.28);
        let (epoch, life) = epoch_life(t, rate, hash_unit(seed, s, 0, 1));
        let fade = art_a_life_alpha(life, 0.16, 0.18);
        if fade <= 0.01 {
            continue;
        }
        let u = hash_range(seed, s, epoch, 2, 0.05, 0.96) - life * 0.10;
        let v = -0.04 + life * 1.08;
        let p = sf.uv(u, v);
        let tw = 0.45 + 0.55 * (0.5 + 0.5 * organic_wave(t, 2.8, i as f32 * 1.3));
        let a = ((sf.a(158) as f32) * fade * tw).round() as u8;
        let d = sf.len(hash_range(seed, s, epoch, 3, 1.8, 3.3)).max(1.0);
        if a > 4 {
            canvas.push_convex_poly_solid(
                &[
                    Pos2::new(p.x, p.y - d),
                    Pos2::new(p.x + d * 0.72, p.y),
                    Pos2::new(p.x, p.y + d),
                    Pos2::new(p.x - d * 0.72, p.y),
                ],
                alpha_c(frost_white, a),
            );
        }
    }
}

// ============================================================================
// 7. VolcanicMagma - 3D Perspective Caldera Floor, Molten Rivers & Heat Plumes
// ============================================================================
fn paint_volcanic_magma_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let magma_red = Color32::from_rgb(220, 52, 18);
    let lava_orange = Color32::from_rgb(255, 136, 40);
    let core_gold = Color32::from_rgb(255, 226, 118);
    let basalt_far = Color32::from_rgb(30, 18, 19);
    let basalt_dark = Color32::from_rgb(16, 10, 12);
    let basalt_bevel = Color32::from_rgb(86, 38, 22);

    let vp_vx = 395.0_f32;
    let vp_vy = 328.0_f32;
    let focal = 265.0_f32;
    let cam_h = 1.52_f32;

    let proj = |wx: f32, wy: f32, wz: f32| -> (Pos2, f32) {
        vol3d_project(sf, vp_vx, vp_vy, wx, wy - cam_h, wz, focal)
    };

    // 1. Smoky volcanic sky wash + pulsing horizon caldera heat glow
    let heat_pulse = 0.78 + 0.22 * organic_wave(t, 1.05, hash_range(seed, 2200, 0, 0, 0.0, TAU));
    let horizon_y = proj(0.0, 0.0, 7.6).0.y.clamp(rect.top(), rect.bottom());
    let upper_y = (horizon_y - sf.len(135.0)).clamp(rect.top(), horizon_y);

    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), upper_y)),
        alpha_c(Color32::from_rgb(15, 9, 11), sf.a(62)),
        alpha_c(Color32::from_rgb(42, 16, 13), sf.a(54)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), upper_y), Pos2::new(rect.right(), horizon_y)),
        alpha_c(Color32::from_rgb(42, 16, 13), sf.a(54)),
        alpha_c(magma_red, ((sf.a(102) as f32) * heat_pulse).round() as u8),
    );

    // 2. Soft volumetric undulating volcanic heat-haze & smoke plumes rising off the caldera ridge
    for pi in 0..4usize {
        let ph = hash_range(seed, 2205, 0, pi as u64, 0.0, TAU);
        let base_wx = -5.2 + (pi as f32) * 3.45 + hash_range(seed, 2206, 0, pi as u64, -0.6, 0.6);
        let wz = 6.2 - (pi % 2) as f32 * 1.1;
        let steps = 5usize;
        let mut spine = Vec::with_capacity(steps + 1);
        for k in 0..=steps {
            let f = k as f32 / steps as f32;
            let wy = 0.7 + f * 5.2;
            let curl = (f * 3.6 - t * (1.05 + pi as f32 * 0.14) + ph).sin() * (0.35 + f * 0.95);
            let (p, iz) = proj(base_wx + curl, wy, wz);
            let env = art_a_smoothstep(0.0, 0.20, f) * (1.0 - art_a_smoothstep(0.68, 1.0, f));
            let col = lerp_color32(lava_orange, Color32::from_rgb(68, 34, 30), f.powf(0.7));
            let a = sf.a((48.0 * env * heat_pulse).round() as u8);
            spine.push((p, (sf.len(165.0 + f * 150.0) * iz).max(16.0), alpha_c(col, a)));
        }
        art_a_feathered_ribbon(canvas, &spine);
    }

    // 3. Distant glowing jagged caldera rim ridge at z = 7.5
    let rim_wx: &[(f32, f32)] = &[
        (-15.5, 0.85),
        (-11.0, 1.85),
        (-7.4, 1.18),
        (-3.8, 2.25),
        (-0.8, 1.25),
        (2.4, 2.55),
        (5.8, 1.48),
        (9.2, 2.65),
        (12.6, 1.70),
        (16.0, 1.95),
    ];
    let mut rim_pts = [Pos2::ZERO; 10];
    for i in 0..10 {
        let j = if i == 0 || i == 9 {
            0.0
        } else {
            hash_range(seed, 2210 + i as u64, 0, 0, -0.35, 0.35)
        };
        rim_pts[i] = proj(rim_wx[i].0, rim_wx[i].1 + j, 7.5).0;
    }
    let far_ridge_col = alpha_c(basalt_far, sf.a(240));
    let rim_glow_col = alpha_c(lava_orange, ((sf.a(98) as f32) * heat_pulse).round() as u8);
    let floor_top_y = proj(0.0, 0.0, 7.5).0.y;
    for i in 0..9 {
        let b0 = Pos2::new(rim_pts[i].x, floor_top_y + sf.len(18.0));
        let b1 = Pos2::new(rim_pts[i + 1].x, floor_top_y + sf.len(18.0));
        canvas.push_convex_poly_solid(&[rim_pts[i], rim_pts[i + 1], b1, b0], far_ridge_col);
        canvas.push_thick_segment(rim_pts[i], rim_pts[i + 1], sf.len(1.8).max(0.8), rim_glow_col);
    }

    // 4. Glowing 3D perspective molten magma bed substrate receding from z = 7.5 to z = 1.50
    let bot_y = rect.bottom() + 2.0;
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), floor_top_y), Pos2::new(rect.right(), bot_y)),
        alpha_c(magma_red, sf.a((178.0 * heat_pulse).round() as u8)),
        alpha_c(lava_orange, sf.a((216.0 * heat_pulse).round() as u8)),
    );

    // 5. Three depth rows of 3D fractured dark-basalt tectonic crust slabs leaving perspective
    //    molten magma rivers & fissures snaking cleanly between the plates!
    // Each row: (z_far, z_near, slab_h, x_ranges)
    let draw_basalt_slab = |canvas: &mut RoundedClipCanvas,
                            x_l_far: f32,
                            x_r_far: f32,
                            x_l_near: f32,
                            x_r_near: f32,
                            z_far_l: f32,
                            z_far_r: f32,
                            z_near_l: f32,
                            z_near_r: f32,
                            slab_h: f32| {
        let fog_t = art_a_smoothstep(3.4, 7.4, (z_far_l + z_near_r) * 0.5);
        let top_rgb = lerp_color32(basalt_dark, basalt_far, fog_t * 0.65);
        let bev_rgb = lerp_color32(basalt_bevel, magma_red, 0.25 * heat_pulse);
        let top_col = alpha_c(top_rgb, sf.a(248));
        let bev_col = alpha_c(bev_rgb, sf.a((212.0 - 48.0 * fog_t) as u8));

        let (tf_l, _) = proj(x_l_far, slab_h, z_far_l);
        let (tf_r, _) = proj(x_r_far, slab_h, z_far_r);
        let (tn_r, iz_n) = proj(x_r_near, slab_h, z_near_r);
        let (tn_l, _) = proj(x_l_near, slab_h, z_near_l);
        let (bn_r, _) = proj(x_r_near, 0.0, z_near_r);
        let (bn_l, _) = proj(x_l_near, 0.0, z_near_l);

        // Top dark-basalt obsidian crust surface (irregular fractured polygon, zero straight rows!)
        canvas.push_quad(tf_l, top_col, tf_r, top_col, tn_r, top_col, tn_l, top_col);
        // Glowing heat-lit front cliff bevel facing the viewer
        canvas.push_quad(tn_l, bev_col, tn_r, bev_col, bn_r, top_col, bn_l, top_col);
        // Subtle glowing ember edge along the fractured front lip
        canvas.push_thick_segment(
            tn_l,
            tn_r,
            (sf.len(3.0) * iz_n).clamp(0.65, 1.6),
            alpha_c(lava_orange, sf.a((78.0 * heat_pulse * (1.0 - 0.45 * fog_t)) as u8)),
        );
    };

    // 4 sinuous 3D magma river channels curving from z = 7.4 down to z = 1.55
    let river_centers: [f32; 4] = [-4.2, -1.35, 1.45, 4.35];
    let eval_river_x = |ri: usize, wz: f32| -> f32 {
        let base = river_centers[ri];
        let j = hash_range(seed, 2225, 0, ri as u64, -0.32, 0.32);
        let sign = if ri % 2 == 0 { 1.0_f32 } else { -1.0_f32 };
        base + j + sign * (wz * 0.72 + ri as f32 * 1.1).sin() * 0.58
    };

    let depth_rows: &[(f32, f32, f32)] = &[
        (7.35, 4.95, 0.18),
        (4.78, 2.95, 0.22),
        (2.80, 1.44, 0.26),
    ];

    // Paint 5 organically angled basalt rock plates per depth row (irregular fractured seams!)
    for (row_i, &(zf, zn, sh)) in depth_rows.iter().enumerate() {
        let gap_f = 0.24_f32;
        let gap_n = 0.28_f32;
        for pi in 0..5usize {
            let slot = (row_i * 5 + pi) as u64;
            let zf_l = (zf + hash_range(seed, 2230, slot, 0, -0.32, 0.26)).max(zn + 0.45);
            let zf_r = (zf + hash_range(seed, 2230, slot, 1, -0.32, 0.26)).max(zn + 0.45);
            let zn_l = (zn + hash_range(seed, 2230, slot, 2, -0.22, 0.24)).clamp(1.38, zf_l - 0.35);
            let zn_r = (zn + hash_range(seed, 2230, slot, 3, -0.22, 0.24)).clamp(1.38, zf_r - 0.35);
            let xl_f = if pi == 0 {
                -15.0
            } else {
                eval_river_x(pi - 1, zf_l) + gap_f
            };
            let xr_f = if pi == 4 {
                15.0
            } else {
                eval_river_x(pi, zf_r) - gap_f
            };
            let xl_n = if pi == 0 {
                -15.0
            } else {
                eval_river_x(pi - 1, zn_l) + gap_n
            };
            let xr_n = if pi == 4 {
                15.0
            } else {
                eval_river_x(pi, zn_r) - gap_n
            };
            draw_basalt_slab(canvas, xl_f, xr_f, xl_n, xr_n, zf_l, zf_r, zn_l, zn_r, sh);
        }
    }

    // 6. Glowing animated 3D perspective magma rivers & branching fissures snaking between slabs
    for ri in 0..4usize {
        let ph = hash_range(seed, 2240, 0, ri as u64, 0.0, TAU);
        let steps = 8usize;
        let mut pts_outer = Vec::with_capacity(steps + 1);
        let mut pts_core = Vec::with_capacity(steps + 1);
        for k in 0..=steps {
            let f = k as f32 / steps as f32; // 0 = far z=7.4, 1 = near z=1.55
            let wz = 7.4 - f * (7.4 - 1.55);
            let wx = eval_river_x(ri, wz);
            let (pos, iz) = proj(wx, 0.06, wz);
            // Travelling molten surge flowing briskly forward along the 3D magma river
            let surge = 0.64 + 0.36 * (f * 6.5 - t * 2.25 + ph).sin();
            let oa = sf.a(((188.0 * surge) * (0.52 + 0.48 * f)).round() as u8);
            let ca = sf.a(((242.0 * surge) * (0.58 + 0.42 * f)).round() as u8);
            pts_outer.push((pos, (sf.len(22.0) * iz).clamp(2.2, 13.5), alpha_c(lava_orange, oa)));
            pts_core.push((pos, (sf.len(8.5) * iz).clamp(0.85, 5.2), alpha_c(core_gold, ca)));
        }
        canvas.push_tapered_polyline(&pts_outer);
        canvas.push_tapered_polyline(&pts_core);

        // Glowing cross-fissure connecting plates at the row seam (z ~ 2.84)
        let seam_z = 2.84_f32;
        let sx = eval_river_x(ri, seam_z);
        let dir = if ri % 2 == 0 { 1.0_f32 } else { -1.0_f32 };
        let (f0, iz0) = proj(sx, 0.08, seam_z);
        let (f1, _) = proj(sx + dir * 0.85, 0.08, seam_z - 0.14);
        let (f2, _) = proj(sx + dir * 1.55, 0.08, seam_z - 0.04);
        let fa = sf.a((176.0 * heat_pulse).round() as u8);
        canvas.push_tapered_polyline(&[
            (f0, (sf.len(10.0) * iz0).clamp(1.5, 4.6), alpha_c(lava_orange, fa)),
            (f1, (sf.len(5.8) * iz0).clamp(1.0, 2.8), alpha_c(lava_orange, (fa as f32 * 0.7) as u8)),
            (f2, 0.6, zero),
        ]);
        canvas.push_tapered_polyline(&[
            (f0, (sf.len(4.2) * iz0).clamp(0.8, 2.0), alpha_c(core_gold, fa)),
            (f1, (sf.len(2.4) * iz0).clamp(0.6, 1.2), alpha_c(core_gold, (fa as f32 * 0.6) as u8)),
            (f2, 0.4, zero),
        ]);
    }

    // 7. Twenty-four lively 3D depth-sorted buoyant ash embers rising from the magma rivers
    struct Ember3D {
        head: Pos2,
        tail: Pos2,
        wz: f32,
        iz: f32,
        col: Color32,
        alpha: u8,
    }
    let mut embers: Vec<Ember3D> = Vec::with_capacity(24);
    for i in 0..24u64 {
        let s = 2260 + i;
        let rate = hash_range(seed, s, 0, 0, 0.16, 0.36);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);
        let fade = art_a_life_alpha(life, 0.12, 0.24);
        if fade <= 0.01 {
            continue;
        }
        let wz = hash_range(seed, s, epoch, 2, 1.9, 6.8);
        let wx0 = hash_range(seed, s, epoch, 3, -5.2, 5.2) * (wz / 3.8);
        let rise = hash_range(seed, s, epoch, 4, 2.8, 5.6);
        let ph = hash_range(seed, s, epoch, 5, 0.0, TAU);
        let curl = organic_wave(t + i as f32 * 0.45, 1.75, ph) * 0.42;
        let wx = wx0 + curl * life;
        let wy = 0.18 + life * rise;
        let (head, iz) = proj(wx, wy, wz);
        let (tail, _) = proj(wx - curl * 0.14, (wy - 0.24).max(0.05), wz);
        let depth_vis = art_a_smoothstep(7.6, 1.9, wz) * 0.56 + 0.44;
        let alpha = sf.a((208.0 * fade * depth_vis).round() as u8);
        let col = if life < 0.36 {
            core_gold
        } else if life < 0.72 {
            lava_orange
        } else {
            magma_red
        };
        embers.push(Ember3D {
            head,
            tail,
            wz,
            iz,
            col,
            alpha,
        });
    }
    embers.sort_by(|a, b| b.wz.total_cmp(&a.wz));
    for em in &embers {
        if em.alpha <= 3 {
            continue;
        }
        canvas.push_thick_segment_gradient(
            em.tail,
            zero,
            em.head,
            alpha_c(em.col, em.alpha),
            0.45,
            (sf.len(5.8) * em.iz).clamp(0.85, 2.6),
        );
        canvas.push_radial_glow(
            em.head,
            (sf.len(16.0) * em.iz).clamp(2.4, 7.2),
            lava_orange,
            ((em.alpha as f32) * 0.44) as u8,
            8,
        );
    }
}

// ============================================================================
// 8. AmethystVelvet - 3D Perspective Nebula Silk Curtains & Faceted Crystals
// ============================================================================
fn paint_amethyst_velvet_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let sf = SceneFrame::new(rect, mode, intensity_mult);
    let t = time_secs as f32;
    let zero = Color32::TRANSPARENT;

    let lavender = Color32::from_rgb(208, 164, 255);
    let lavender_hot = Color32::from_rgb(236, 214, 255);
    let periwinkle = Color32::from_rgb(154, 190, 255);
    let royal_violet = Color32::from_rgb(112, 66, 192);
    let deep_plum = Color32::from_rgb(66, 34, 118);
    let crystal_ice = Color32::from_rgb(244, 234, 255);

    let vp_vx = 385.0_f32;
    let vp_vy = 305.0_f32;
    let focal = 325.0_f32;

    // 1. Plush royal-plum velvet atmospheric depth gradient
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.56)),
        alpha_c(Color32::from_rgb(19, 12, 34), sf.a(86)),
        alpha_c(Color32::from_rgb(46, 26, 80), sf.a(98)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.56), sf.uv(1.0, 1.0)),
        alpha_c(Color32::from_rgb(46, 26, 80), sf.a(98)),
        alpha_c(Color32::from_rgb(22, 13, 42), sf.a(126)),
    );

    // 2. Three True 3D Perspective-Folded Celestial Velvet / Nebula Curtains!
    // Sweeping diagonally in 3D space with optical grazing luminance: luminous lavender ridges
    // where the silk folds edge-on toward the viewer, soft royal-plum velvet shadows in troughs.
    struct VelvetCurtain {
        z_far: f32,
        z_near: f32,
        x0: f32,
        x1: f32,
        y0: f32,
        y1: f32,
        x_amp: f32,
        y_amp: f32,
        half_h: f32,
        speed: f32,
        freq: f32,
        base_a: f32,
        col_trough: Color32,
        col_crest: Color32,
        is_hero: bool,
        stream: u64,
    }

    let curtains = [
        VelvetCurtain {
            z_far: 8.4,
            z_near: 4.5,
            x0: -9.8,
            x1: 8.6,
            y0: -2.4,
            y1: 3.1,
            x_amp: 0.95,
            y_amp: 0.85,
            half_h: 1.55,
            speed: 0.92,
            freq: 3.6,
            base_a: 74.0,
            col_trough: deep_plum,
            col_crest: lavender,
            is_hero: false,
            stream: 1001,
        },
        VelvetCurtain {
            z_far: 7.2,
            z_near: 3.1,
            x0: -8.2,
            x1: 6.4,
            y0: -2.8,
            y1: 2.1,
            x_amp: 0.92,
            y_amp: 0.78,
            half_h: 1.38,
            speed: 1.18,
            freq: 4.0,
            base_a: 98.0,
            col_trough: royal_violet,
            col_crest: lavender_hot,
            is_hero: true,
            stream: 1002,
        },
        VelvetCurtain {
            z_far: 5.8,
            z_near: 2.55,
            x0: -6.4,
            x1: 4.8,
            y0: -0.7,
            y1: 2.2,
            x_amp: 0.78,
            y_amp: 0.65,
            half_h: 1.08,
            speed: 1.34,
            freq: 4.4,
            base_a: 68.0,
            col_trough: royal_violet,
            col_crest: periwinkle,
            is_hero: false,
            stream: 1003,
        },
    ];

    const VSTEPS: usize = 20;
    for vc in &curtains {
        let ph = hash_range(seed, vc.stream, 0, 0, 0.0, TAU);
        let ph2 = hash_range(seed, vc.stream, 0, 1, 0.0, TAU);

        let mut wx = [0.0_f32; VSTEPS + 1];
        let mut wy = [0.0_f32; VSTEPS + 1];
        let mut wz = [0.0_f32; VSTEPS + 1];
        let mut p_up = [Pos2::ZERO; VSTEPS + 1];
        let mut p_mid = [Pos2::ZERO; VSTEPS + 1];
        let mut p_dn = [Pos2::ZERO; VSTEPS + 1];
        let mut inv_zs = [0.0_f32; VSTEPS + 1];
        let mut graz = [0.0_f32; VSTEPS + 1];
        let mut env_a = [0.0_f32; VSTEPS + 1];

        for i in 0..=VSTEPS {
            let s = i as f32 / VSTEPS as f32;
            let z_lin = vc.z_far + (vc.z_near - vc.z_far) * s;
            let z_fold = (s * vc.freq * 0.78 + t * vc.speed * 0.90 + ph2).sin() * 0.45;
            wz[i] = (z_lin + z_fold).max(1.9);

            let x_lin = vc.x0 + (vc.x1 - vc.x0) * s;
            let x_fold = (s * vc.freq + t * vc.speed + ph).sin() * 0.65
                + (s * vc.freq * 1.62 - t * vc.speed * 0.72 + ph2).cos() * 0.35;
            wx[i] = x_lin + x_fold * vc.x_amp;

            let y_lin = vc.y0 + (vc.y1 - vc.y0) * s;
            let y_und = (s * 4.4 - t * vc.speed * 0.85 + ph).sin() * vc.y_amp;
            wy[i] = y_lin + y_und;
        }

        for i in 0..=VSTEPS {
            let s = i as f32 / VSTEPS as f32;
            let i_prev = i.saturating_sub(1);
            let i_next = (i + 1).min(VSTEPS);
            let g = vol3d_grazing_factor(
                wx[i],
                wz[i],
                wx[i_next] - wx[i_prev],
                wz[i_next] - wz[i_prev],
                1.22,
            );
            graz[i] = g;
            let end_env = art_a_smoothstep(0.0, 0.14, s) * (1.0 - art_a_smoothstep(0.84, 1.0, s));
            let shimmer = 0.74 + 0.26 * (s * 8.5 - t * (vc.speed * 1.45) + ph).cos();
            env_a[i] = end_env * shimmer;

            let hh = vc.half_h * (0.76 + 0.36 * (s * std::f32::consts::PI).sin());
            let (pu, _) = vol3d_project(sf, vp_vx, vp_vy, wx[i], wy[i] + hh, wz[i], focal);
            let (pm, iz) = vol3d_project(sf, vp_vx, vp_vy, wx[i], wy[i], wz[i], focal);
            let (pd, _) = vol3d_project(sf, vp_vx, vp_vy, wx[i], wy[i] - hh, wz[i], focal);
            p_up[i] = pu;
            p_mid[i] = pm;
            p_dn[i] = pd;
            inv_zs[i] = iz;
        }

        // Back-to-front segment sort for seamless 3D folded silk overlap
        let mut seg_order: [usize; VSTEPS] = [0; VSTEPS];
        for (idx, slot) in seg_order.iter_mut().enumerate() {
            *slot = idx;
        }
        seg_order.sort_by(|&a, &b| (wz[b] + wz[b + 1]).total_cmp(&(wz[a] + wz[a + 1])));

        for &i in &seg_order {
            let g0 = graz[i];
            let g1 = graz[i + 1];
            let c0_rgb = lerp_color32(vc.col_trough, vc.col_crest, (0.22 + 0.78 * g0).clamp(0.0, 1.0));
            let c1_rgb = lerp_color32(vc.col_trough, vc.col_crest, (0.22 + 0.78 * g1).clamp(0.0, 1.0));
            let a0 = sf.a((vc.base_a * env_a[i] * (0.38 + 0.78 * g0)).min(185.0).round() as u8);
            let a1 = sf.a((vc.base_a * env_a[i + 1] * (0.38 + 0.78 * g1)).min(185.0).round() as u8);
            let cm0 = alpha_c(c0_rgb, a0);
            let cm1 = alpha_c(c1_rgb, a1);

            // Feathered upper and lower silk halves fading cleanly to TRANSPARENT
            canvas.push_quad(p_up[i], zero, p_up[i + 1], zero, p_mid[i + 1], cm1, p_mid[i], cm0);
            canvas.push_quad(p_mid[i], cm0, p_mid[i + 1], cm1, p_dn[i + 1], zero, p_dn[i], zero);
        }

        // Luminous grazing velvet crest sheen along the hero 3D silk fold
        if vc.is_hero {
            let mut sheen = Vec::with_capacity(VSTEPS + 1);
            for i in 0..=VSTEPS {
                let sa = sf.a((108.0 * env_a[i] * (0.18 + 0.82 * graz[i])).round() as u8);
                sheen.push((
                    p_mid[i],
                    (sf.len(8.2) * inv_zs[i]).clamp(0.85, 3.0),
                    alpha_c(crystal_ice, sa),
                ));
            }
            canvas.push_tapered_polyline(&sheen);
        }
    }

    // 3. Grounded Bottom-Right 3D Translucent Faceted Amethyst Crystal Cluster + Volumetric Rays
    let aura_c = sf.bot_right_pt(694.0, 506.0);
    let crystal_pulse =
        0.88 + 0.12 * organic_wave(t, 1.15, hash_range(seed, 1010, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(
        aura_c,
        sf.len(185.0) * crystal_pulse,
        lavender,
        sf.a(62),
        12,
    );

    // Internal volumetric lavender-periwinkle crystal prism light rays radiating upward from cluster
    for r_idx in 0..3usize {
        let ph = hash_range(seed, 1012, 0, r_idx as u64, 0.0, TAU);
        let sway = organic_wave(t, 1.05 + r_idx as f32 * 0.18, ph) * 0.08;
        let ray_ang = -FRAC_PI_2 - 0.48 + (r_idx as f32) * 0.26 + sway;
        let dir = Vec2::new(ray_ang.cos(), ray_ang.sin());
        let origin = sf.bot_right_pt(664.0 + r_idx as f32 * 36.0, 560.0);
        let reach = sf.len(255.0 + r_idx as f32 * 32.0);
        let rcol = if r_idx == 1 { periwinkle } else { lavender_hot };
        let ra = sf.a((46.0 * crystal_pulse).round() as u8);
        let spine = [
            (origin, sf.len(14.0), alpha_c(rcol, ra)),
            (origin + dir * (reach * 0.52), sf.len(26.0), alpha_c(rcol, (ra as f32 * 0.52) as u8)),
            (origin + dir * reach, sf.len(42.0), zero),
        ];
        art_a_feathered_ribbon(canvas, &spine);
    }

    // Six interlocking grounded hexagonal crystal prisms (back-to-front depth layering)
    let crystals: &[(f32, f32, f32, f32, f32, f32)] = &[
        (642.0, 596.0, -0.56, 158.0, 22.0, 0.16),
        (754.0, 596.0, 0.19, 178.0, 25.0, 0.28),
        (694.0, 598.0, -0.22, 238.0, 32.0, 0.62),
        (742.0, 598.0, -0.04, 144.0, 23.0, 0.86),
        (616.0, 598.0, -0.70, 114.0, 18.0, 0.72),
        (670.0, 598.0, -0.38, 128.0, 19.0, 0.90),
    ];

    for (ci, &(bx, by, ang, h_px, hw_px, bright)) in crystals.iter().enumerate() {
        let ang_j = hash_range(seed, 1015, 0, ci as u64, -0.04, 0.04);
        let a = -FRAC_PI_2 + ang + ang_j;
        let dir = Vec2::new(a.cos(), a.sin());
        let base = sf.bot_right_pt(bx, by);
        let h = sf.len(h_px);
        let hw = sf.len(hw_px);
        let glint = 0.84 + 0.16 * organic_wave(t, 1.45 + ci as f32 * 0.17, ci as f32 * 1.3);

        let dark_rgb = lerp_color32(
            Color32::from_rgb(36, 18, 66),
            Color32::from_rgb(66, 36, 114),
            bright,
        );
        let mid_rgb = lerp_color32(
            Color32::from_rgb(88, 48, 152),
            Color32::from_rgb(132, 82, 206),
            bright,
        );
        let light_rgb = lerp_color32(lavender, periwinkle, (ci as f32) * 0.15);

        art_a_amethyst_crystal(
            canvas,
            base,
            dir,
            h,
            hw,
            alpha_c(dark_rgb, sf.a(238)),
            alpha_c(mid_rgb, sf.a(228)),
            alpha_c(light_rgb, sf.a((214.0 * crystal_pulse * glint).round() as u8)),
            alpha_c(crystal_ice, sf.a((224.0 * crystal_pulse * glint).round() as u8)),
        );
    }

    // 4. Twenty twinkling depth-sorted 3D celestial stardust glints (epoch_life!)
    struct Dust3D {
        pos: Pos2,
        wz: f32,
        iz: f32,
        life: f32,
        col: Color32,
        is_flare: bool,
        rot: f32,
        size_base: f32,
    }
    let mut dust: Vec<Dust3D> = Vec::with_capacity(20);
    for idx in 0..20usize {
        let stream = 1040 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.11, 0.22);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.20, 0.24);
        if life <= 0.01 {
            continue;
        }
        let is_flare = idx < 8;
        let wz = if is_flare {
            hash_range(seed, stream, epoch, 2, 2.2, 4.4)
        } else {
            hash_range(seed, stream, epoch, 2, 4.2, 7.2)
        };
        let wx0 = hash_range(seed, stream, epoch, 3, -1.2, 1.35) * wz;
        let wy0 = hash_range(seed, stream, epoch, 4, -0.82, 0.90) * wz;
        let dwx = hash_range(seed, stream, epoch, 5, -0.22, 0.34) * wz;
        let dwy = hash_range(seed, stream, epoch, 6, 0.12, 0.42) * wz;
        let (pos, iz) = vol3d_project(sf, vp_vx, vp_vy, wx0 + dwx * p, wy0 + dwy * p, wz, focal);
        let col = if idx % 3 == 0 { periwinkle } else { lavender };
        let size_base = hash_range(seed, stream, epoch, 7, 18.0, 34.0);
        dust.push(Dust3D {
            pos,
            wz,
            iz,
            life,
            col,
            is_flare,
            rot: p * 1.1 + idx as f32 * 0.4,
            size_base,
        });
    }
    dust.sort_by(|a, b| b.wz.total_cmp(&a.wz));
    for d in &dust {
        let depth_vis = art_a_smoothstep(7.8, 2.1, d.wz) * 0.56 + 0.44;
        if d.is_flare {
            let sz = (sf.len(d.size_base) * d.iz * (0.58 + 0.42 * d.life)).clamp(3.2, 14.0);
            canvas.push_star_flare(
                d.pos,
                sz,
                sz * 0.62,
                (sf.len(3.4) * d.iz).clamp(0.6, 1.5),
                d.rot,
                alpha_c(crystal_ice, sf.a((240.0 * d.life * depth_vis).round() as u8)),
                alpha_c(d.col, sf.a((176.0 * d.life * depth_vis).round() as u8)),
            );
        } else {
            let r = (sf.len(d.size_base * 0.28) * d.iz).clamp(0.85, 2.8);
            canvas.push_radial_glow(
                d.pos,
                r * 3.8,
                d.col,
                sf.a((86.0 * d.life * depth_vis).round() as u8),
                8,
            );
            canvas.push_circle_filled(
                d.pos,
                r,
                alpha_c(crystal_ice, sf.a((224.0 * d.life * depth_vis).round() as u8)),
                6,
            );
        }
    }
}

fn paint_effect_style_to_canvas(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    style: ThemeEffectStyle,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    if intensity_mult <= 0.01 || style == ThemeEffectStyle::None {
        return;
    }
    match style {
        ThemeEffectStyle::None => {}
        ThemeEffectStyle::StarGazer => {
            paint_star_gazer_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::SolarSystem => {
            paint_solar_system_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::SakuraPetals => {
            paint_japanese_sakura_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::AuroraCurtains => {
            paint_nordic_aurora_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::ZenFireflies => {
            paint_kyoto_matcha_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::LanternEmbers => {
            paint_crimson_torii_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::CyberGrid => {
            paint_neotokyo_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::SunsetDusk => {
            paint_sunset_vapor_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::GoldFiligree => {
            paint_obsidian_gold_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::SilverPrism => {
            paint_obsidian_silver_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::OceanCurrents => {
            paint_abyssal_ocean_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::OxidePulse => {
            paint_oxide_midnight_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::ArcticSnowfall => {
            paint_glacier_frost_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::MagmaFissures => {
            paint_volcanic_magma_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::MatrixRain => {
            paint_emerald_matrix_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::StormLightning => {
            paint_stormfront_lightning_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::AutumnLeaves => {
            paint_autumn_maple_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::EclipseCorona => {
            paint_solar_eclipse_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::OutrunHorizon => {
            paint_retro_synth_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::MidnightRain => {
            paint_midnight_rain_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        ThemeEffectStyle::AmethystMist => {
            paint_amethyst_velvet_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
    }
}

fn paint_builtin_to_canvas(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    theme: UiTheme,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    match theme {
        UiTheme::OxideMidnight => {
            paint_oxide_midnight_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::JapaneseSakura => {
            paint_japanese_sakura_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::KyotoMatcha => {
            paint_kyoto_matcha_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::CrimsonTorii => {
            paint_crimson_torii_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::NeoTokyoNeon => {
            paint_neotokyo_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::NordicAurora => {
            paint_nordic_aurora_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::SunsetVapor => {
            paint_sunset_vapor_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::ObsidianGold => {
            paint_obsidian_gold_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::ObsidianSilver => {
            paint_obsidian_silver_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::AbyssalOcean => {
            paint_abyssal_ocean_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::AmethystVelvet => {
            paint_amethyst_velvet_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::SolarSystem => {
            paint_solar_system_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::StarGazer => {
            paint_star_gazer_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::GlacierFrost => {
            paint_glacier_frost_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::VolcanicMagma => {
            paint_volcanic_magma_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::EmeraldMatrix => {
            paint_emerald_matrix_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::StormfrontLightning => {
            paint_stormfront_lightning_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::AutumnMaple => {
            paint_autumn_maple_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::SolarEclipse => {
            paint_solar_eclipse_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::RetroSynth => {
            paint_retro_synth_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
        UiTheme::MidnightRain => {
            paint_midnight_rain_backdrop(canvas, rect, mode, time_secs, seed, intensity_mult)
        }
    }
}

/// Builds the clipped procedural aesthetic backdrop mesh for a built-in `UiTheme` variant
/// using an explicit deterministic `seed`.
pub(crate) fn build_theme_backdrop_mesh_with_seed(
    rect: Rect,
    rounding: Rounding,
    theme: UiTheme,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
) -> Option<Mesh> {
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return None;
    }
    let mut canvas = RoundedClipCanvas::new(rect, rounding);
    paint_builtin_to_canvas(&mut canvas, rect, theme, mode, time_secs, seed, 1.0);
    canvas.into_mesh()
}

/// Builds the clipped procedural aesthetic backdrop mesh for a built-in `UiTheme` variant.
#[allow(dead_code)]
pub(crate) fn build_theme_backdrop_mesh(
    rect: Rect,
    rounding: Rounding,
    theme: UiTheme,
    mode: BackdropMode,
    time_secs: f64,
) -> Option<Mesh> {
    build_theme_backdrop_mesh_with_seed(
        rect,
        rounding,
        theme,
        mode,
        time_secs,
        default_seed_for_theme(theme),
    )
}

/// Builds the clipped procedural effect backdrop mesh for a custom theme effect layer.
pub(crate) fn build_custom_effect_backdrop_mesh(
    rect: Rect,
    rounding: Rounding,
    style: ThemeEffectStyle,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) -> Option<Mesh> {
    if rect.width() <= 8.0
        || rect.height() <= 8.0
        || style == ThemeEffectStyle::None
        || intensity_mult <= 0.01
    {
        return None;
    }
    let mut canvas = RoundedClipCanvas::new(rect, rounding);
    paint_effect_style_to_canvas(&mut canvas, rect, mode, style, time_secs, seed, intensity_mult);
    canvas.into_mesh()
}

fn paint_volumetric_aurora_surface(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    rounding: Rounding,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
    cache_tag: &str,
) {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        crate::ui::aurora_volumetric::paint_volumetric_aurora_cpu_texture(
            ctx,
            painter,
            rect,
            rounding,
            time_secs,
            seed,
            intensity_mult,
            cache_tag,
        );
        return;
    }

    if !crate::ui::aurora_volumetric::paint_volumetric_aurora_gpu(
        painter,
        rect,
        rounding,
        time_secs,
        seed,
        intensity_mult,
    ) {
        crate::ui::aurora_volumetric::paint_volumetric_aurora_cpu_texture(
            ctx,
            painter,
            rect,
            rounding,
            time_secs,
            seed,
            intensity_mult,
            cache_tag,
        );
    }
}

/// Paints the animated procedural aesthetic artwork for any of the 20 built-in `UiTheme` variants
/// using an explicit deterministic `seed`, clipped strictly to `rounding`.
/// For `UiTheme::NordicAurora`, uses the real-time GPU GLSL 3D volumetric raymarcher in live
/// OpenGL windows and the 1:1 CPU volumetric textured renderer in software/headless harnesses
/// or legacy OpenGL fallbacks.
pub fn paint_theme_backdrop_with_seed(
    painter: &Painter,
    rect: Rect,
    rounding: Rounding,
    theme: UiTheme,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
) {
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return;
    }
    if theme == UiTheme::NordicAurora {
        let intensity_mult = if matches!(mode, BackdropMode::PreviewCard) {
            1.0
        } else {
            0.92
        };
        let cache_tag = match mode {
            BackdropMode::WindowAmbient => "builtin_aurora_window",
            BackdropMode::PreviewCard => "builtin_aurora_preview",
        };
        paint_volumetric_aurora_surface(
            painter.ctx(),
            painter,
            rect,
            rounding,
            time_secs,
            seed,
            intensity_mult,
            cache_tag,
        );
        return;
    }
    if let Some(mesh) =
        build_theme_backdrop_mesh_with_seed(rect, rounding, theme, mode, time_secs, seed)
    {
        painter.add(Shape::mesh(mesh));
    }
}

/// Paints the animated procedural aesthetic artwork for any of the 20 built-in `UiTheme` variants,
/// clipped with exact rounded-corner geometry matching `rounding` so zero sharp pixels bleed
/// outside rounded window or card borders.
pub fn paint_theme_backdrop(
    painter: &Painter,
    rect: Rect,
    rounding: Rounding,
    theme: UiTheme,
    mode: BackdropMode,
    time_secs: f64,
) {
    paint_theme_backdrop_with_seed(
        painter,
        rect,
        rounding,
        theme,
        mode,
        time_secs,
        default_seed_for_theme(theme),
    );
}

/// Paints a custom user theme using an optional `session_seed_xor` mixed into `custom.seed`:
/// rounded-clipped background image or animated GIF (when set), followed by its deterministic
/// seeded procedural effect layer (when ambient effects are enabled).
/// Returns `true` if continuous animation repaints are needed.
pub fn paint_custom_theme_backdrop_with_seed(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    rounding: Rounding,
    custom: &CustomTheme,
    ambient_effects: bool,
    mode: BackdropMode,
    time_secs: f64,
    session_seed_xor: u64,
) -> bool {
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return false;
    }
    let c = custom.sanitized();
    let effective_seed = c.seed ^ session_seed_xor;
    let gif_animated = crate::ui::theme_media::paint_custom_theme_media(
        ctx,
        painter,
        rect,
        rounding,
        &c,
        time_secs,
    );
    let has_effect = ambient_effects
        && c.effect_style != ThemeEffectStyle::None
        && c.effect_intensity > 0.01;
    if has_effect {
        let has_media = c
            .background_media
            .as_deref()
            .map_or(false, |s| !s.trim().is_empty());
        if c.effect_style == ThemeEffectStyle::AuroraCurtains && !has_media {
            let mode_mult = if matches!(mode, BackdropMode::PreviewCard) {
                1.0
            } else {
                0.92
            };
            let cache_tag = format!(
                "custom_aurora_{}_{}",
                c.id,
                if matches!(mode, BackdropMode::PreviewCard) { "p" } else { "w" }
            );
            paint_volumetric_aurora_surface(
                ctx,
                painter,
                rect,
                rounding,
                time_secs,
                effective_seed,
                c.effect_intensity * mode_mult,
                &cache_tag,
            );
        } else {
            let mut canvas = RoundedClipCanvas::new(rect, rounding);
            paint_effect_style_to_canvas(
                &mut canvas,
                rect,
                mode,
                c.effect_style,
                time_secs,
                effective_seed,
                c.effect_intensity,
            );
            canvas.finish(painter);
        }
    }
    gif_animated || has_effect
}

/// Paints a custom user theme: rounded-clipped background image or animated GIF (when set),
/// followed by its deterministic seeded procedural effect layer (when ambient effects are enabled).
/// Returns `true` if continuous animation repaints are needed (animated GIF or active procedural effect).
pub fn paint_custom_theme_backdrop(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    rounding: Rounding,
    custom: &CustomTheme,
    ambient_effects: bool,
    mode: BackdropMode,
    time_secs: f64,
) -> bool {
    paint_custom_theme_backdrop_with_seed(
        ctx,
        painter,
        rect,
        rounding,
        custom,
        ambient_effects,
        mode,
        time_secs,
        0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn rounded_rect_sdf(rect: Rect, radius: f32, p: Pos2) -> f32 {
        let half = rect.size() * 0.5;
        let c = rect.center();
        let q = Vec2::new((p.x - c.x).abs() - (half.x - radius), (p.y - c.y).abs() - (half.y - radius));
        let out = Vec2::new(q.x.max(0.0), q.y.max(0.0)).length();
        let inside = q.x.max(q.y).min(0.0);
        out + inside - radius
    }

    #[test]
    fn test_all_twenty_themes_have_unique_palettes_and_high_readability_contrast() {
        let themes = UiTheme::all();
        assert_eq!(themes.len(), 21);
        assert!(themes.contains(&UiTheme::JapaneseSakura));
        assert!(themes.contains(&UiTheme::ObsidianSilver));
        assert!(themes.contains(&UiTheme::SolarSystem));
        assert!(themes.contains(&UiTheme::StarGazer));
        assert!(themes.contains(&UiTheme::GlacierFrost));
        assert!(themes.contains(&UiTheme::VolcanicMagma));
        assert!(themes.contains(&UiTheme::EmeraldMatrix));
        assert!(themes.contains(&UiTheme::StormfrontLightning));
        assert!(themes.contains(&UiTheme::AutumnMaple));
        assert!(themes.contains(&UiTheme::SolarEclipse));
        assert!(themes.contains(&UiTheme::RetroSynth));
        assert!(themes.contains(&UiTheme::MidnightRain));

        let mut labels = HashSet::new();
        let mut accents = HashSet::new();

        for &theme in themes {
            assert!(
                labels.insert(theme.label()),
                "Duplicate theme label: {}",
                theme.label()
            );
            let p = ThemePalette::for_theme(theme);
            accents.insert((
                p.window_border.r(),
                p.window_border.g(),
                p.window_border.b(),
                p.accent_primary.r(),
                p.accent_primary.g(),
                p.accent_primary.b(),
            ));

            let ratio_primary = contrast_ratio(p.text_primary, p.swatch[0]);
            assert!(
                ratio_primary >= 10.0,
                "Theme {:?} primary text contrast too low: {:.2}",
                theme,
                ratio_primary
            );
            let ratio_muted = contrast_ratio(p.text_muted, p.swatch[0]);
            assert!(
                ratio_muted >= 5.5,
                "Theme {:?} muted text contrast too low: {:.2}",
                theme,
                ratio_muted
            );
            let ratio_accent = contrast_ratio(p.accent_primary, p.swatch[0]);
            assert!(
                ratio_accent >= 5.0,
                "Theme {:?} accent contrast too low: {:.2}",
                theme,
                ratio_accent
            );
        }

        assert_eq!(
            accents.len(),
            21,
            "All 21 themes must have visually distinct border + accent identities"
        );
    }

    #[test]
    fn test_all_twenty_effect_styles_render_cleanly_inside_rounded_bounds() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 96.0));
        let radius = 8.0_f32;
        let rounding = Rounding::same(radius);
        assert_eq!(ThemeEffectStyle::ALL.len(), 22);
        for &style in &ThemeEffectStyle::ALL {
            let mut c = RoundedClipCanvas::new(rect, rounding);
            paint_effect_style_to_canvas(
                &mut c,
                rect,
                BackdropMode::PreviewCard,
                style,
                3.4,
                0xCAFE_BABE_1234_5678,
                1.0,
            );
            if style == ThemeEffectStyle::None {
                assert!(c.mesh.indices.is_empty());
            } else {
                assert!(
                    !c.mesh.indices.is_empty(),
                    "Effect style {:?} emitted empty preview mesh",
                    style
                );
                for v in &c.mesh.vertices {
                    let d = rounded_rect_sdf(rect, radius, v.pos);
                    assert!(
                        d <= 0.15,
                        "Effect style {:?} vertex {:?} bled outside rounded corner (sdf={:.3})",
                        style,
                        v.pos,
                        d
                    );
                }
            }
        }
    }

    #[test]
    fn test_all_twelve_themes_clip_strictly_inside_rounded_corners_and_animate_efficiently() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(780.0, 580.0));
        let radius = 10.0_f32;
        let rounding = Rounding::same(radius);

        for &theme in UiTheme::all() {
            assert!(ThemePalette::is_animated(theme));
            let seed = default_seed_for_theme(theme);

            let mut c0 = RoundedClipCanvas::new(rect, rounding);
            let mut c1 = RoundedClipCanvas::new(rect, rounding);
            paint_builtin_to_canvas(&mut c0, rect, theme, BackdropMode::WindowAmbient, 0.2, seed, 1.0);
            paint_builtin_to_canvas(&mut c1, rect, theme, BackdropMode::WindowAmbient, 1.7, seed, 1.0);

            assert!(
                !c0.mesh.indices.is_empty(),
                "Theme {:?} emitted empty backdrop mesh",
                theme
            );
            assert!(
                c0.mesh.vertices.len() < 5500,
                "Theme {:?} vertex budget exceeded: {}",
                theme,
                c0.mesh.vertices.len()
            );

            for v in &c0.mesh.vertices {
                let d = rounded_rect_sdf(rect, radius, v.pos);
                assert!(
                    d <= 0.15,
                    "Theme {:?} vertex {:?} bled outside rounded corner (sdf={:.3})",
                    theme,
                    v.pos,
                    d
                );
            }

            let changed = c0.mesh.vertices.len() != c1.mesh.vertices.len()
                || c0
                    .mesh
                    .vertices
                    .iter()
                    .zip(c1.mesh.vertices.iter())
                    .any(|(a, b)| a.pos.distance_sq(b.pos) > 1e-4 || a.color != b.color);
            assert!(
                changed,
                "Theme {:?} did not animate between t=0.2s and t=1.7s",
                theme
            );
        }
    }

    #[test]
    fn test_theme_effects_are_strictly_deterministic_and_unique_across_epochs() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(780.0, 580.0));
        let rounding = Rounding::same(10.0);

        for &theme in UiTheme::all() {
            let seed_a = default_seed_for_theme(theme);
            let seed_b = CustomTheme::next_deterministic_seed(seed_a);

            // 1. Strict determinism: same (seed, t) produces bit-identical vertices & colors
            let mut run1 = RoundedClipCanvas::new(rect, rounding);
            let mut run2 = RoundedClipCanvas::new(rect, rounding);
            paint_builtin_to_canvas(&mut run1, rect, theme, BackdropMode::WindowAmbient, 14.35, seed_a, 1.0);
            paint_builtin_to_canvas(&mut run2, rect, theme, BackdropMode::WindowAmbient, 14.35, seed_a, 1.0);
            assert_eq!(run1.mesh.vertices.len(), run2.mesh.vertices.len());
            for (v1, v2) in run1.mesh.vertices.iter().zip(run2.mesh.vertices.iter()) {
                assert_eq!(v1.pos, v2.pos, "Non-deterministic position in {:?}", theme);
                assert_eq!(v1.color, v2.color, "Non-deterministic color in {:?}", theme);
            }

            // 2. Different seeds yield distinct layouts for seeded effects
            let mut run_alt = RoundedClipCanvas::new(rect, rounding);
            paint_builtin_to_canvas(&mut run_alt, rect, theme, BackdropMode::WindowAmbient, 14.35, seed_b, 1.0);
            let seed_changed = run1.mesh.vertices.len() != run_alt.mesh.vertices.len()
                || run1
                    .mesh
                    .vertices
                    .iter()
                    .zip(run_alt.mesh.vertices.iter())
                    .any(|(a, b)| a.pos.distance_sq(b.pos) > 1e-3 || a.color != b.color);
            assert!(seed_changed, "Theme {:?} ignored deterministic seed variation", theme);

            // 3. Unique across epochs (not identically looping across long intervals)
            let mut ep_a = RoundedClipCanvas::new(rect, rounding);
            let mut ep_b = RoundedClipCanvas::new(rect, rounding);
            paint_builtin_to_canvas(&mut ep_a, rect, theme, BackdropMode::WindowAmbient, 2.5, seed_a, 1.0);
            paint_builtin_to_canvas(&mut ep_b, rect, theme, BackdropMode::WindowAmbient, 22.5, seed_a, 1.0);
            let epoch_unique = ep_a.mesh.vertices.len() != ep_b.mesh.vertices.len()
                || ep_a
                    .mesh
                    .vertices
                    .iter()
                    .zip(ep_b.mesh.vertices.iter())
                    .any(|(a, b)| a.pos.distance_sq(b.pos) > 1.0);
            assert!(
                epoch_unique,
                "Theme {:?} repeated identically across epochs t=2.5 vs t=22.5",
                theme
            );
        }
    }

    #[test]
    fn test_custom_theme_palette_derivation_preserves_contrast_and_determinism() {
        let custom = CustomTheme::from_preset(
            "solar_test".to_string(),
            "Solar Custom".to_string(),
            UiTheme::SolarSystem,
            0xDEAD_BEEF,
        );
        let p1 = ThemePalette::from_custom(&custom);
        let p2 = ThemePalette::from_custom(&custom);
        assert_eq!(p1, p2);
        assert!(contrast_ratio(p1.text_primary, p1.swatch[0]) >= 10.0);
        assert!(contrast_ratio(p1.accent_primary, p1.swatch[0]) >= 5.0);
    }

    #[test]
    fn test_lerp_color32_preserves_egui_gamma_premultiplied_channels_when_clipped() {
        let cobalt_glow = alpha_c(Color32::from_rgb(60, 130, 225), 38);
        assert!(
            cobalt_glow.b() > cobalt_glow.a() * 2,
            "egui gamma-encoded premultiplied blue should exceed alpha"
        );
        let mid = lerp_color32(cobalt_glow, Color32::TRANSPARENT, 0.5);
        assert_eq!(mid.a(), 19);
        assert!(
            mid.b() >= 45,
            "Clipped vertex blue channel was crushed to black: {:?}",
            mid
        );

        // Clipping a radial glow across the top edge must never darken its upper clipped vertices
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(780.0, 580.0));
        let mut c = RoundedClipCanvas::new(rect, Rounding::same(10.0));
        c.push_radial_glow(Pos2::new(660.0, 40.0), 180.0, Color32::from_rgb(60, 130, 225), 38, 20);
        for v in &c.mesh.vertices {
            if v.color.a() >= 10 {
                assert!(
                    v.color.b() > v.color.a(),
                    "Clipped cobalt glow vertex lost gamma blue intensity: pos={:?} color={:?}",
                    v.pos,
                    v.color
                );
            }
        }
    }

    #[test]
    fn test_prefers_calm_fps_partition_and_straight_edge_fast_clip() {
        let calm_themes = [
            UiTheme::OxideMidnight,
            UiTheme::KyotoMatcha,
            UiTheme::CrimsonTorii,
            UiTheme::ObsidianGold,
            UiTheme::ObsidianSilver,
            UiTheme::AbyssalOcean,
            UiTheme::AmethystVelvet,
            UiTheme::SunsetVapor,
            UiTheme::SolarEclipse,
            UiTheme::StarGazer,
            UiTheme::GlacierFrost,
            UiTheme::RetroSynth,
            UiTheme::AutumnMaple,
            UiTheme::NordicAurora,
        ];
        let brisk_themes = [
            UiTheme::EmeraldMatrix,
            UiTheme::JapaneseSakura,
            UiTheme::NeoTokyoNeon,
            UiTheme::SolarSystem,
            UiTheme::VolcanicMagma,
            UiTheme::StormfrontLightning,
            UiTheme::MidnightRain,
        ];
        assert_eq!(calm_themes.len() + brisk_themes.len(), UiTheme::all().len());
        for t in calm_themes {
            assert!(prefers_calm_fps(t), "{:?} should prefer calm FPS", t);
        }
        for t in brisk_themes {
            assert!(!prefers_calm_fps(t), "{:?} should prefer brisk FPS", t);
        }

        // Verify straight-edge axis clipping keeps all vertices strictly inside rounded bounds
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(780.0, 580.0));
        let radius = 10.0_f32;
        let mut canvas = RoundedClipCanvas::new(rect, Rounding::same(radius));
        let c = alpha_c(Color32::from_rgb(36, 148, 214), 48);
        canvas.push_quad(
            Pos2::new(-80.0, 120.0),
            Color32::TRANSPARENT,
            Pos2::new(860.0, 140.0),
            c,
            Pos2::new(860.0, 260.0),
            c,
            Pos2::new(-80.0, 240.0),
            Color32::TRANSPARENT,
        );
        assert!(!canvas.mesh.vertices.is_empty());
        for v in &canvas.mesh.vertices {
            let d = rounded_rect_sdf(rect, radius, v.pos);
            assert!(d <= 0.15, "Straight-edge fast clip bled outside rect: {:?} sdf={:.3}", v.pos, d);
        }
    }

    #[test]
    fn test_abyssal_ocean_surface_ripples_have_zero_wrap_seam_discontinuity() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(780.0, 580.0));
        let rounding = Rounding::same(10.0);
        let seed = default_seed_for_theme(UiTheme::AbyssalOcean);
        let phase0 = hash_range(seed, 900, 0, 0, 0.0, 6.0) as f64;
        let surface_y_cutoff = rect.top() + rect.height() * 0.22;

        // Area-weighted RGBA color energy and vertex bounding box metrics
        let mesh_metrics = |mesh: &Mesh| -> ([f64; 4], [f64; 4], (f32, f32, f32, f32)) {
            let mut total = [0.0_f64; 4];
            let mut surface = [0.0_f64; 4];
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for v in &mesh.vertices {
                min_x = min_x.min(v.pos.x);
                min_y = min_y.min(v.pos.y);
                max_x = max_x.max(v.pos.x);
                max_y = max_y.max(v.pos.y);
            }
            for tri in mesh.indices.chunks_exact(3) {
                let va = mesh.vertices[tri[0] as usize];
                let vb = mesh.vertices[tri[1] as usize];
                let vc = mesh.vertices[tri[2] as usize];
                let area = 0.5
                    * (((vb.pos.x - va.pos.x) * (vc.pos.y - va.pos.y))
                        - ((vb.pos.y - va.pos.y) * (vc.pos.x - va.pos.x)))
                        .abs() as f64;
                let avg = [
                    (va.color.r() as f64 + vb.color.r() as f64 + vc.color.r() as f64) / 3.0,
                    (va.color.g() as f64 + vb.color.g() as f64 + vc.color.g() as f64) / 3.0,
                    (va.color.b() as f64 + vb.color.b() as f64 + vc.color.b() as f64) / 3.0,
                    (va.color.a() as f64 + vb.color.a() as f64 + vc.color.a() as f64) / 3.0,
                ];
                let cy = (va.pos.y + vb.pos.y + vc.pos.y) / 3.0;
                for ch in 0..4 {
                    total[ch] += area * avg[ch];
                    if cy <= surface_y_cutoff {
                        surface[ch] += area * avg[ch];
                    }
                }
            }
            (total, surface, (min_x, min_y, max_x, max_y))
        };

        // Test both an even and an odd integer wrap epoch of `wave_phase`
        let base_int = phase0.floor() as i64;
        for step in [2_i64, 3_i64] {
            let wrap_t = ((base_int + step) as f64 - phase0) / 0.68;
            let t_before = wrap_t - 0.004;
            let t_after = wrap_t + 0.004;

            let mut c_before = RoundedClipCanvas::new(rect, rounding);
            let mut c_after = RoundedClipCanvas::new(rect, rounding);
            paint_abyssal_ocean_backdrop(
                &mut c_before,
                rect,
                BackdropMode::WindowAmbient,
                t_before,
                seed,
                1.0,
            );
            paint_abyssal_ocean_backdrop(
                &mut c_after,
                rect,
                BackdropMode::WindowAmbient,
                t_after,
                seed,
                1.0,
            );

            let (tot_b, surf_b, bb_b) = mesh_metrics(&c_before.mesh);
            let (tot_a, surf_a, bb_a) = mesh_metrics(&c_after.mesh);

            for ch in 0..4 {
                let rel_tot = (tot_a[ch] - tot_b[ch]).abs() / tot_b[ch].max(1.0);
                assert!(
                    rel_tot < 0.015,
                    "Total ocean energy snapped across wrap epoch +{} ch={}: {:.4}%",
                    step,
                    ch,
                    rel_tot * 100.0
                );
                let rel_surf = (surf_a[ch] - surf_b[ch]).abs() / surf_b[ch].max(1.0);
                assert!(
                    rel_surf < 0.015,
                    "Surface ripple energy snapped across wrap epoch +{} ch={}: {:.4}%",
                    step,
                    ch,
                    rel_surf * 100.0
                );
            }

            assert!((bb_a.0 - bb_b.0).abs() < 1.0 && (bb_a.2 - bb_b.2).abs() < 1.0);
            assert!((bb_a.1 - bb_b.1).abs() < 1.0 && (bb_a.3 - bb_b.3).abs() < 1.0);
        }
    }
}
