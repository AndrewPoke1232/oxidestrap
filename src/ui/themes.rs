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
                window_border: Color32::from_rgb(154, 88, 124),
                card_bg: Color32::from_rgba_unmultiplied(34, 24, 42, 204),
                card_border: Color32::from_rgb(98, 60, 88),
                input_bg: Color32::from_rgba_unmultiplied(18, 12, 23, 236),
                button_fill: Color32::from_rgba_unmultiplied(46, 31, 56, 222),
                button_stroke: Color32::from_rgb(112, 66, 98),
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
                pill_border: Color32::from_rgb(158, 90, 128),
                pill_text: Color32::from_rgb(255, 184, 214),
                hero_card_bg: Color32::from_rgba_unmultiplied(42, 25, 48, 202),
                hero_card_border: Color32::from_rgb(235, 134, 178),
                swatch: [
                    Color32::from_rgb(26, 18, 33),
                    Color32::from_rgb(76, 44, 72),
                    Color32::from_rgb(255, 158, 198),
                    Color32::from_rgb(255, 216, 230),
                ],
            },
            UiTheme::KyotoMatcha => Self {
                window_bg: Color32::from_rgba_unmultiplied(16, 24, 20, 236),
                window_border: Color32::from_rgb(66, 102, 82),
                card_bg: Color32::from_rgba_unmultiplied(23, 34, 28, 210),
                card_border: Color32::from_rgb(52, 82, 66),
                input_bg: Color32::from_rgba_unmultiplied(12, 18, 15, 238),
                button_fill: Color32::from_rgba_unmultiplied(29, 44, 36, 224),
                button_stroke: Color32::from_rgb(62, 96, 76),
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
                pill_border: Color32::from_rgb(76, 120, 92),
                pill_text: Color32::from_rgb(166, 236, 176),
                hero_card_bg: Color32::from_rgba_unmultiplied(24, 38, 30, 206),
                hero_card_border: Color32::from_rgb(132, 210, 148),
                swatch: [
                    Color32::from_rgb(16, 24, 20),
                    Color32::from_rgb(44, 72, 56),
                    Color32::from_rgb(144, 224, 158),
                    Color32::from_rgb(228, 206, 134),
                ],
            },
            UiTheme::CrimsonTorii => Self {
                window_bg: Color32::from_rgba_unmultiplied(22, 15, 17, 238),
                window_border: Color32::from_rgb(138, 54, 62),
                card_bg: Color32::from_rgba_unmultiplied(32, 22, 25, 212),
                card_border: Color32::from_rgb(92, 42, 48),
                input_bg: Color32::from_rgba_unmultiplied(15, 10, 12, 242),
                button_fill: Color32::from_rgba_unmultiplied(44, 28, 32, 224),
                button_stroke: Color32::from_rgb(104, 46, 54),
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
                pill_border: Color32::from_rgb(156, 62, 68),
                pill_text: Color32::from_rgb(255, 146, 136),
                hero_card_bg: Color32::from_rgba_unmultiplied(38, 22, 25, 206),
                hero_card_border: Color32::from_rgb(232, 88, 82),
                swatch: [
                    Color32::from_rgb(22, 15, 17),
                    Color32::from_rgb(86, 34, 40),
                    Color32::from_rgb(255, 104, 96),
                    Color32::from_rgb(245, 198, 138),
                ],
            },
            UiTheme::NeoTokyoNeon => Self {
                window_bg: Color32::from_rgba_unmultiplied(15, 13, 30, 236),
                window_border: Color32::from_rgb(112, 64, 176),
                card_bg: Color32::from_rgba_unmultiplied(24, 20, 46, 212),
                card_border: Color32::from_rgb(76, 48, 122),
                input_bg: Color32::from_rgba_unmultiplied(10, 9, 22, 242),
                button_fill: Color32::from_rgba_unmultiplied(33, 27, 62, 224),
                button_stroke: Color32::from_rgb(88, 54, 142),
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
                pill_border: Color32::from_rgb(138, 68, 198),
                pill_text: Color32::from_rgb(255, 132, 224),
                hero_card_bg: Color32::from_rgba_unmultiplied(25, 20, 50, 206),
                hero_card_border: Color32::from_rgb(225, 86, 206),
                swatch: [
                    Color32::from_rgb(15, 13, 30),
                    Color32::from_rgb(66, 36, 114),
                    Color32::from_rgb(64, 240, 255),
                    Color32::from_rgb(255, 92, 212),
                ],
            },
            UiTheme::NordicAurora => Self {
                window_bg: Color32::from_rgba_unmultiplied(12, 20, 29, 236),
                window_border: Color32::from_rgb(56, 118, 132),
                card_bg: Color32::from_rgba_unmultiplied(18, 30, 42, 206),
                card_border: Color32::from_rgb(44, 88, 102),
                input_bg: Color32::from_rgba_unmultiplied(9, 15, 22, 240),
                button_fill: Color32::from_rgba_unmultiplied(25, 42, 56, 224),
                button_stroke: Color32::from_rgb(52, 98, 112),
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
                pill_border: Color32::from_rgb(64, 138, 142),
                pill_text: Color32::from_rgb(116, 246, 210),
                hero_card_bg: Color32::from_rgba_unmultiplied(18, 35, 45, 202),
                hero_card_border: Color32::from_rgb(76, 228, 186),
                swatch: [
                    Color32::from_rgb(12, 20, 29),
                    Color32::from_rgb(28, 66, 82),
                    Color32::from_rgb(82, 248, 196),
                    Color32::from_rgb(138, 112, 252),
                ],
            },
            UiTheme::SunsetVapor => Self {
                window_bg: Color32::from_rgba_unmultiplied(26, 17, 34, 236),
                window_border: Color32::from_rgb(146, 78, 104),
                card_bg: Color32::from_rgba_unmultiplied(38, 25, 48, 210),
                card_border: Color32::from_rgb(104, 58, 86),
                input_bg: Color32::from_rgba_unmultiplied(18, 12, 25, 240),
                button_fill: Color32::from_rgba_unmultiplied(48, 31, 60, 224),
                button_stroke: Color32::from_rgb(116, 64, 94),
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
                pill_border: Color32::from_rgb(166, 86, 102),
                pill_text: Color32::from_rgb(255, 186, 136),
                hero_card_bg: Color32::from_rgba_unmultiplied(44, 26, 48, 206),
                hero_card_border: Color32::from_rgb(245, 140, 108),
                swatch: [
                    Color32::from_rgb(26, 17, 34),
                    Color32::from_rgb(92, 44, 76),
                    Color32::from_rgb(255, 154, 114),
                    Color32::from_rgb(255, 208, 122),
                ],
            },
            UiTheme::ObsidianGold => Self {
                window_bg: Color32::from_rgba_unmultiplied(15, 15, 17, 240),
                window_border: Color32::from_rgb(134, 110, 58),
                card_bg: Color32::from_rgba_unmultiplied(23, 22, 25, 218),
                card_border: Color32::from_rgb(86, 72, 42),
                input_bg: Color32::from_rgba_unmultiplied(10, 10, 12, 244),
                button_fill: Color32::from_rgba_unmultiplied(31, 29, 32, 228),
                button_stroke: Color32::from_rgb(96, 80, 46),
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
                pill_border: Color32::from_rgb(142, 114, 54),
                pill_text: Color32::from_rgb(246, 212, 126),
                hero_card_bg: Color32::from_rgba_unmultiplied(28, 25, 20, 212),
                hero_card_border: Color32::from_rgb(218, 178, 86),
                swatch: [
                    Color32::from_rgb(15, 15, 17),
                    Color32::from_rgb(54, 46, 32),
                    Color32::from_rgb(242, 202, 108),
                    Color32::from_rgb(246, 232, 186),
                ],
            },
            UiTheme::AbyssalOcean => Self {
                window_bg: Color32::from_rgba_unmultiplied(11, 22, 31, 236),
                window_border: Color32::from_rgb(44, 104, 126),
                card_bg: Color32::from_rgba_unmultiplied(17, 33, 46, 212),
                card_border: Color32::from_rgb(36, 82, 102),
                input_bg: Color32::from_rgba_unmultiplied(8, 16, 24, 242),
                button_fill: Color32::from_rgba_unmultiplied(22, 43, 58, 224),
                button_stroke: Color32::from_rgb(44, 96, 118),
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
                pill_border: Color32::from_rgb(54, 126, 148),
                pill_text: Color32::from_rgb(114, 236, 250),
                hero_card_bg: Color32::from_rgba_unmultiplied(16, 36, 48, 208),
                hero_card_border: Color32::from_rgb(56, 214, 232),
                swatch: [
                    Color32::from_rgb(11, 22, 31),
                    Color32::from_rgb(26, 66, 86),
                    Color32::from_rgb(64, 232, 248),
                    Color32::from_rgb(138, 244, 226),
                ],
            },
            UiTheme::AmethystVelvet => Self {
                window_bg: Color32::from_rgba_unmultiplied(21, 16, 32, 236),
                window_border: Color32::from_rgb(112, 84, 164),
                card_bg: Color32::from_rgba_unmultiplied(31, 24, 46, 212),
                card_border: Color32::from_rgb(78, 60, 118),
                input_bg: Color32::from_rgba_unmultiplied(14, 11, 23, 240),
                button_fill: Color32::from_rgba_unmultiplied(40, 31, 60, 224),
                button_stroke: Color32::from_rgb(90, 68, 136),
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
                pill_border: Color32::from_rgb(124, 92, 178),
                pill_text: Color32::from_rgb(212, 178, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(34, 26, 52, 206),
                hero_card_border: Color32::from_rgb(176, 134, 242),
                swatch: [
                    Color32::from_rgb(21, 16, 32),
                    Color32::from_rgb(64, 46, 102),
                    Color32::from_rgb(198, 156, 255),
                    Color32::from_rgb(156, 198, 255),
                ],
            },
            UiTheme::SolarSystem => Self {
                window_bg: Color32::from_rgba_unmultiplied(11, 14, 26, 238),
                window_border: Color32::from_rgb(122, 96, 56),
                card_bg: Color32::from_rgba_unmultiplied(18, 22, 38, 214),
                card_border: Color32::from_rgb(72, 62, 54),
                input_bg: Color32::from_rgba_unmultiplied(8, 10, 19, 242),
                button_fill: Color32::from_rgba_unmultiplied(24, 30, 50, 226),
                button_stroke: Color32::from_rgb(84, 72, 62),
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
                pill_border: Color32::from_rgb(146, 112, 54),
                pill_text: Color32::from_rgb(255, 212, 118),
                hero_card_bg: Color32::from_rgba_unmultiplied(20, 24, 42, 208),
                hero_card_border: Color32::from_rgb(236, 174, 66),
                swatch: [
                    Color32::from_rgb(11, 14, 26),
                    Color32::from_rgb(38, 46, 78),
                    Color32::from_rgb(255, 196, 78),
                    Color32::from_rgb(110, 184, 255),
                ],
            },
            UiTheme::StarGazer => Self {
                window_bg: Color32::from_rgba_unmultiplied(9, 13, 27, 238),
                window_border: Color32::from_rgb(70, 96, 148),
                card_bg: Color32::from_rgba_unmultiplied(15, 21, 42, 212),
                card_border: Color32::from_rgb(52, 72, 114),
                input_bg: Color32::from_rgba_unmultiplied(7, 10, 21, 242),
                button_fill: Color32::from_rgba_unmultiplied(20, 29, 56, 226),
                button_stroke: Color32::from_rgb(60, 84, 132),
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
                pill_border: Color32::from_rgb(82, 118, 178),
                pill_text: Color32::from_rgb(164, 226, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(15, 23, 46, 208),
                hero_card_border: Color32::from_rgb(112, 194, 248),
                swatch: [
                    Color32::from_rgb(9, 13, 27),
                    Color32::from_rgb(32, 48, 88),
                    Color32::from_rgb(132, 212, 255),
                    Color32::from_rgb(255, 218, 136),
                ],
            },
            UiTheme::GlacierFrost => Self {
                window_bg: Color32::from_rgba_unmultiplied(14, 22, 34, 236),
                window_border: Color32::from_rgb(82, 138, 178),
                card_bg: Color32::from_rgba_unmultiplied(21, 33, 50, 210),
                card_border: Color32::from_rgb(62, 108, 144),
                input_bg: Color32::from_rgba_unmultiplied(10, 16, 26, 240),
                button_fill: Color32::from_rgba_unmultiplied(28, 46, 68, 224),
                button_stroke: Color32::from_rgb(72, 122, 160),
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
                pill_border: Color32::from_rgb(92, 152, 196),
                pill_text: Color32::from_rgb(198, 236, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(19, 34, 52, 206),
                hero_card_border: Color32::from_rgb(122, 206, 248),
                swatch: [
                    Color32::from_rgb(14, 22, 34),
                    Color32::from_rgb(42, 74, 108),
                    Color32::from_rgb(132, 218, 255),
                    Color32::from_rgb(222, 240, 255),
                ],
            },
            UiTheme::VolcanicMagma => Self {
                window_bg: Color32::from_rgba_unmultiplied(23, 16, 15, 238),
                window_border: Color32::from_rgb(164, 78, 36),
                card_bg: Color32::from_rgba_unmultiplied(35, 24, 21, 212),
                card_border: Color32::from_rgb(112, 54, 28),
                input_bg: Color32::from_rgba_unmultiplied(16, 11, 10, 242),
                button_fill: Color32::from_rgba_unmultiplied(48, 31, 25, 226),
                button_stroke: Color32::from_rgb(128, 62, 32),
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
                pill_border: Color32::from_rgb(178, 86, 40),
                pill_text: Color32::from_rgb(255, 178, 104),
                hero_card_bg: Color32::from_rgba_unmultiplied(40, 24, 20, 206),
                hero_card_border: Color32::from_rgb(242, 122, 48),
                swatch: [
                    Color32::from_rgb(23, 16, 15),
                    Color32::from_rgb(96, 42, 24),
                    Color32::from_rgb(255, 138, 56),
                    Color32::from_rgb(255, 214, 108),
                ],
            },
            UiTheme::EmeraldMatrix => Self {
                window_bg: Color32::from_rgba_unmultiplied(10, 19, 14, 238),
                window_border: Color32::from_rgb(44, 134, 78),
                card_bg: Color32::from_rgba_unmultiplied(15, 29, 21, 212),
                card_border: Color32::from_rgb(34, 96, 58),
                input_bg: Color32::from_rgba_unmultiplied(7, 14, 10, 244),
                button_fill: Color32::from_rgba_unmultiplied(20, 39, 28, 226),
                button_stroke: Color32::from_rgb(42, 114, 68),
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
                pill_border: Color32::from_rgb(56, 156, 94),
                pill_text: Color32::from_rgb(112, 250, 164),
                hero_card_bg: Color32::from_rgba_unmultiplied(14, 33, 22, 208),
                hero_card_border: Color32::from_rgb(56, 224, 122),
                swatch: [
                    Color32::from_rgb(10, 19, 14),
                    Color32::from_rgb(26, 76, 46),
                    Color32::from_rgb(64, 242, 132),
                    Color32::from_rgb(166, 255, 194),
                ],
            },
            UiTheme::StormfrontLightning => Self {
                window_bg: Color32::from_rgba_unmultiplied(17, 21, 31, 236),
                window_border: Color32::from_rgb(92, 114, 166),
                card_bg: Color32::from_rgba_unmultiplied(25, 31, 46, 212),
                card_border: Color32::from_rgb(68, 84, 126),
                input_bg: Color32::from_rgba_unmultiplied(12, 15, 23, 242),
                button_fill: Color32::from_rgba_unmultiplied(33, 41, 60, 226),
                button_stroke: Color32::from_rgb(78, 98, 144),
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
                pill_border: Color32::from_rgb(104, 130, 188),
                pill_text: Color32::from_rgb(192, 222, 255),
                hero_card_bg: Color32::from_rgba_unmultiplied(24, 32, 50, 208),
                hero_card_border: Color32::from_rgb(144, 192, 248),
                swatch: [
                    Color32::from_rgb(17, 21, 31),
                    Color32::from_rgb(48, 60, 94),
                    Color32::from_rgb(156, 206, 255),
                    Color32::from_rgb(192, 176, 255),
                ],
            },
            UiTheme::AutumnMaple => Self {
                window_bg: Color32::from_rgba_unmultiplied(28, 19, 16, 238),
                window_border: Color32::from_rgb(158, 86, 52),
                card_bg: Color32::from_rgba_unmultiplied(40, 28, 23, 212),
                card_border: Color32::from_rgb(112, 64, 42),
                input_bg: Color32::from_rgba_unmultiplied(19, 13, 11, 242),
                button_fill: Color32::from_rgba_unmultiplied(54, 36, 29, 226),
                button_stroke: Color32::from_rgb(126, 72, 46),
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
                pill_border: Color32::from_rgb(174, 98, 56),
                pill_text: Color32::from_rgb(255, 188, 124),
                hero_card_bg: Color32::from_rgba_unmultiplied(44, 29, 23, 206),
                hero_card_border: Color32::from_rgb(240, 140, 68),
                swatch: [
                    Color32::from_rgb(28, 19, 16),
                    Color32::from_rgb(102, 52, 32),
                    Color32::from_rgb(255, 152, 76),
                    Color32::from_rgb(246, 206, 112),
                ],
            },
            UiTheme::SolarEclipse => Self {
                window_bg: Color32::from_rgba_unmultiplied(13, 13, 20, 238),
                window_border: Color32::from_rgb(144, 124, 74),
                card_bg: Color32::from_rgba_unmultiplied(21, 21, 31, 212),
                card_border: Color32::from_rgb(98, 86, 56),
                input_bg: Color32::from_rgba_unmultiplied(9, 9, 15, 244),
                button_fill: Color32::from_rgba_unmultiplied(30, 30, 44, 226),
                button_stroke: Color32::from_rgb(112, 98, 64),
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
                pill_border: Color32::from_rgb(164, 140, 82),
                pill_text: Color32::from_rgb(255, 232, 166),
                hero_card_bg: Color32::from_rgba_unmultiplied(22, 22, 34, 208),
                hero_card_border: Color32::from_rgb(240, 206, 118),
                swatch: [
                    Color32::from_rgb(13, 13, 20),
                    Color32::from_rgb(66, 58, 42),
                    Color32::from_rgb(255, 224, 136),
                    Color32::from_rgb(212, 232, 255),
                ],
            },
            UiTheme::RetroSynth => Self {
                window_bg: Color32::from_rgba_unmultiplied(20, 14, 34, 238),
                window_border: Color32::from_rgb(168, 58, 128),
                card_bg: Color32::from_rgba_unmultiplied(31, 21, 50, 212),
                card_border: Color32::from_rgb(116, 46, 98),
                input_bg: Color32::from_rgba_unmultiplied(14, 9, 24, 242),
                button_fill: Color32::from_rgba_unmultiplied(44, 28, 68, 226),
                button_stroke: Color32::from_rgb(132, 50, 110),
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
                pill_border: Color32::from_rgb(184, 68, 142),
                pill_text: Color32::from_rgb(255, 152, 208),
                hero_card_bg: Color32::from_rgba_unmultiplied(34, 22, 56, 208),
                hero_card_border: Color32::from_rgb(245, 98, 174),
                swatch: [
                    Color32::from_rgb(20, 14, 34),
                    Color32::from_rgb(92, 34, 86),
                    Color32::from_rgb(255, 108, 184),
                    Color32::from_rgb(255, 192, 86),
                ],
            },
            UiTheme::MidnightRain => Self {
                window_bg: Color32::from_rgba_unmultiplied(16, 22, 33, 236),
                window_border: Color32::from_rgb(86, 112, 142),
                card_bg: Color32::from_rgba_unmultiplied(24, 32, 46, 212),
                card_border: Color32::from_rgb(64, 84, 108),
                input_bg: Color32::from_rgba_unmultiplied(11, 16, 24, 240),
                button_fill: Color32::from_rgba_unmultiplied(32, 43, 60, 226),
                button_stroke: Color32::from_rgb(74, 98, 126),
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
                pill_border: Color32::from_rgb(106, 134, 164),
                pill_text: Color32::from_rgb(255, 214, 152),
                hero_card_bg: Color32::from_rgba_unmultiplied(23, 33, 48, 206),
                hero_card_border: Color32::from_rgb(232, 178, 106),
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
        let border_rgb = mix(bg, accent, 0.36);
        let card_border_rgb = mix(bg, accent, 0.24);
        let muted_rgb = mix(text, bg, 0.32);
        let title_rgb = mix(text, white, 0.20);
        let pill_rgb = mix(bg, sec, 0.16);
        let pill_border_rgb = mix(bg, accent, 0.42);
        let pill_text_rgb = mix(accent, white, 0.28);

        Self {
            window_bg: with_a(base_c, glass_a),
            window_border: border_rgb,
            card_bg: with_a(card_rgb, card_a),
            card_border: card_border_rgb,
            input_bg: with_a(input_rgb, glass_a.saturating_add(8)),
            button_fill: with_a(btn_rgb, btn_a),
            button_stroke: mix(bg, accent, 0.28),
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
            hero_card_border: mix(accent, sec, 0.20),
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
/// Custom Studio Preview, or the 178pt Server HUD — delivering true WYSIWYG parity.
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

        // Fast path: completely inside the safe non-corner interior skips polygon clipping altogether
        if self.safe_inner.is_positive()
            && min_x >= self.safe_inner.left()
            && max_x <= self.safe_inner.right()
            && min_y >= self.safe_inner.top()
            && max_y <= self.safe_inner.bottom()
        {
            self.emit_convex_fan(poly);
            return;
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

        if self.scratch_a.len() >= 3 {
            let base = self.mesh.vertices.len() as u32;
            for &(pos, color) in &self.scratch_a {
                self.mesh.vertices.push(Vertex {
                    pos,
                    uv: WHITE_UV,
                    color,
                });
            }
            let count = self.scratch_a.len();
            for i in 1..(count - 1) {
                self.mesh.indices.push(base);
                self.mesh.indices.push(base + i as u32);
                self.mesh.indices.push(base + i as u32 + 1);
            }
        }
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
    /// from bright `core_col` at center to `TRANSPARENT` at all 4 tips — zero L-bracket bugs).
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
    /// chord geometry `sqrt(r^2 - dy^2)` — produces crisp Outrun/Vaporwave sliced suns with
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

// ============================================================================
// 1. OxideMidnight - Precision Architectural Glass & Telemetry Instrument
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

    // 1. Deep architectural indigo top atmospheric wash + subtle cyan-steel top-right sheen
    let indigo_top = Color32::from_rgb(24, 38, 72);
    let slate_mid = Color32::from_rgb(16, 24, 44);
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.62)),
        alpha_c(indigo_top, sf.a(96)),
        zero,
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.58), sf.uv(1.0, 1.0)),
        zero,
        alpha_c(slate_mid, sf.a(62)),
    );

    // Crisp linear cyan-steel edge sheen tucked along the top-right edge (zero circular orbs!)
    let cyan_steel = Color32::from_rgb(42, 168, 232);
    let ice_cyan = Color32::from_rgb(0, 214, 255);
    let cobalt = Color32::from_rgb(66, 134, 236);
    let ice_white = Color32::from_rgb(196, 236, 255);
    canvas.push_quad(
        sf.uv(0.36, 0.0),
        zero,
        sf.uv(1.0, 0.0),
        alpha_c(cyan_steel, sf.a(44)),
        sf.uv(1.0, 0.24),
        zero,
        sf.uv(0.54, 0.16),
        zero,
    );

    // 2. Layered chamfered architectural glass light-caustic ribbons sweeping diagonally upper-right
    let drift_seed = hash_range(seed, 10, 0, 0, 0.0, TAU);
    let global_drift = organic_wave(t, 0.24, drift_seed);

    let ribbons: &[(f32, f32, f32, f32, f32, Color32, u8)] = &[
        (360.0, -30.0, 815.0, 265.0, 56.0, cobalt, 28),
        (455.0, -35.0, 825.0, 205.0, 40.0, cyan_steel, 34),
        (530.0, -25.0, 830.0, 168.0, 22.0, ice_cyan, 44),
        (392.0, 55.0, 820.0, 340.0, 48.0, cobalt, 20),
        (600.0, -25.0, 830.0, 118.0, 16.0, ice_white, 30),
    ];

    for (idx, &(x0, y0, x1, y1, half_w, col, base_a)) in ribbons.iter().enumerate() {
        let phase = hash_range(seed, 11, 0, idx as u64, 0.0, TAU);
        let shift = organic_wave(t, 0.30 + idx as f32 * 0.04, phase) * 14.0 + global_drift * 8.0;
        let pulse = 0.78 + 0.22 * organic_wave(t, 0.44, phase + 1.1);
        let a_mid = sf.a(((base_a as f32) * pulse).round() as u8);
        let p_start = sf.top_right_pt(x0 + shift, y0);
        let p_end = sf.top_right_pt(x1 + shift * 0.65, y1);
        let p_mid = Pos2::new(
            (p_start.x + p_end.x) * 0.5,
            (p_start.y + p_end.y) * 0.5,
        );
        let hw = sf.len(half_w);

        let spine = [
            (p_start, hw * 0.85, alpha_c(col, a_mid / 3)),
            (p_mid, hw, alpha_c(col, a_mid)),
            (p_end, hw * 0.80, alpha_c(col, a_mid / 4)),
        ];
        art_a_feathered_ribbon(canvas, &spine);

        // Razor-thin specular chamfer ridge along the caustic crease
        if idx == 1 || idx == 2 || idx == 4 {
            let rim_a = sf.a(((base_a as f32) * 1.15 * pulse).min(255.0) as u8);
            canvas.push_thick_segment_gradient(
                p_start,
                zero,
                p_mid,
                alpha_c(ice_white, rim_a),
                sf.len(0.8),
                sf.len(1.4),
            );
            canvas.push_thick_segment_gradient(
                p_mid,
                alpha_c(ice_white, rim_a),
                p_end,
                zero,
                sf.len(1.4),
                sf.len(0.7),
            );
        }
    }

    // 3. Precision instrument blueprint / radar hairline arcs & tick marks at bottom-right
    let dial_c = sf.bot_right_pt(746.0, 546.0);
    let arc_start = std::f32::consts::PI * 0.98;
    let arc_end = std::f32::consts::PI * 1.52;
    let arc_radii: &[(f32, f32, Color32, u8)] = &[
        (108.0, 1.15, ice_cyan, 56),
        (168.0, 1.35, cyan_steel, 68),
        (236.0, 1.0, cobalt, 48),
        (292.0, 0.85, cobalt, 28),
    ];

    for &(rad, w, col, a) in arc_radii {
        let r = sf.len(rad);
        canvas.push_ellipse_arc(
            dial_c,
            r,
            r,
            0.0,
            arc_start,
            arc_end,
            sf.len(w).max(0.7),
            alpha_c(col, sf.a(a)),
            22,
        );
    }

    // Precision blueprint witness axes fading smoothly outward from dial origin
    let axis_angles = [
        std::f32::consts::PI * 1.06,
        std::f32::consts::PI * 1.25,
        std::f32::consts::PI * 1.44,
    ];
    for (i, &ang) in axis_angles.iter().enumerate() {
        let dir = Vec2::new(ang.cos(), ang.sin());
        let p0 = dial_c + dir * sf.len(76.0);
        let p1 = dial_c + dir * sf.len(if i == 1 { 310.0 } else { 255.0 });
        canvas.push_thick_segment_gradient(
            p0,
            alpha_c(cyan_steel, sf.a(42)),
            p1,
            zero,
            sf.len(0.85).max(0.6),
            sf.len(0.65).max(0.5),
        );
    }

    // Calibrated radial graduation ticks along the 168px precision instrument ring
    let tick_count = 17usize;
    for i in 0..tick_count {
        let frac = i as f32 / (tick_count - 1) as f32;
        let ang = arc_start + (arc_end - arc_start) * frac;
        let dir = Vec2::new(ang.cos(), ang.sin());
        let major = i % 4 == 0;
        let r0 = sf.len(if major { 156.0 } else { 162.0 });
        let r1 = sf.len(if major { 181.0 } else { 174.0 });
        let t_col = if major { ice_cyan } else { cyan_steel };
        let t_a = if major { 92 } else { 52 };
        canvas.push_thick_segment(
            dial_c + dir * r0,
            dial_c + dir * r1,
            sf.len(if major { 1.35 } else { 0.9 }).max(0.65),
            alpha_c(t_col, sf.a(t_a)),
        );
    }

    // Slow sweeping radar sector hairline
    let sweep_phase = hash_range(seed, 12, 0, 0, 0.0, 1.0);
    let sweep_u = 0.5 + 0.5 * organic_wave(t, 0.36, sweep_phase * TAU);
    let sweep_a = arc_start + (arc_end - arc_start) * sweep_u;
    let sweep_dir = Vec2::new(sweep_a.cos(), sweep_a.sin());
    canvas.push_thick_segment_gradient(
        dial_c + sweep_dir * sf.len(108.0),
        alpha_c(ice_cyan, sf.a(96)),
        dial_c + sweep_dir * sf.len(242.0),
        zero,
        sf.len(1.6).max(0.9),
        sf.len(0.7).max(0.5),
    );

    // 4. Travelling cyan telemetry pulse packets along arcs (epoch_life -> unique across epochs!)
    for idx in 0..6usize {
        let stream = 130 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.10, 0.18);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.16, 0.18);
        if life <= 0.01 {
            continue;
        }
        let ring_pick = (hash_unit(seed, stream, epoch, 2) * 3.0).floor() as usize;
        let rad = sf.len(match ring_pick {
            0 => 108.0,
            1 => 168.0,
            _ => 236.0,
        });
        let reverse = hash_unit(seed, stream, epoch, 3) > 0.5;
        let u = if reverse { 1.0 - p } else { p };
        let ang = arc_start + (arc_end - arc_start) * u;
        let tail_ang = ang + (if reverse { 0.075 } else { -0.075 });
        let head = dial_c + Vec2::new(ang.cos(), ang.sin()) * rad;
        let tail = dial_c + Vec2::new(tail_ang.cos(), tail_ang.sin()) * rad;
        let col = if idx % 2 == 0 { ice_cyan } else { ice_white };
        let a = sf.a((175.0 * life).round() as u8);
        canvas.push_thick_segment_gradient(
            head,
            alpha_c(col, a),
            tail,
            zero,
            sf.len(2.4).max(1.2),
            sf.len(0.8).max(0.5),
        );
        canvas.push_circle_filled(head, sf.len(2.2).max(1.1), alpha_c(ice_white, a), 8);
    }

    // 5. Crisp specular micro-glints along the upper-right glass caustic ridges (epoch_life)
    for idx in 0..8usize {
        let stream = 150 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.09, 0.17);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.25, 0.28);
        if life <= 0.01 {
            continue;
        }
        let r_idx = ((hash_unit(seed, stream, epoch, 2) * 3.0).floor() as usize).min(2);
        let along = hash_range(seed, stream, epoch, 3, 0.14, 0.88);
        let (x0, y0, x1, y1, _, _, _) = ribbons[r_idx];
        let gx = x0 + (x1 - x0) * along + global_drift * 8.0;
        let gy = y0 + (y1 - y0) * along + hash_range(seed, stream, epoch, 4, -8.0, 8.0);
        let pos = sf.top_right_pt(gx, gy);
        let sz = sf.len(hash_range(seed, stream, epoch, 5, 5.5, 11.5)) * (0.65 + 0.35 * life);
        let core_a = sf.a((210.0 * life).round() as u8);
        let ray_a = sf.a((145.0 * life).round() as u8);
        canvas.push_star_flare(
            pos,
            sz,
            sz * 0.58,
            sf.len(1.15).max(0.65),
            0.55 + p * 0.45,
            alpha_c(ice_white, core_a),
            alpha_c(ice_cyan, ray_a),
        );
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

    // Horizon & crisp outward vanishing point anchored consistently across all aspect ratios
    let vp_vx = 505.0_f32;
    let vp_vy = 354.0_f32;
    let vp = sf.bot_center_pt(vp_vx, vp_vy);
    let horizon_y = vp.y;

    let neon_cyan = Color32::from_rgb(54, 240, 255);
    let neon_magenta = Color32::from_rgb(255, 72, 206);
    let neon_violet = Color32::from_rgb(138, 76, 255);
    let neon_amber = Color32::from_rgb(255, 198, 78);

    // 1. Deep midnight-violet cyberpunk sky haze + distant neon urban skyglow
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), horizon_y)),
        alpha_c(Color32::from_rgb(12, 10, 28), sf.a(84)),
        alpha_c(Color32::from_rgb(44, 20, 76), sf.a(118)),
    );
    canvas.push_radial_glow(
        vp + Vec2::new(-sf.len(42.0), -sf.len(10.0)),
        sf.len(210.0),
        neon_magenta,
        sf.a(46),
        16,
    );
    canvas.push_radial_glow(
        vp + Vec2::new(sf.len(54.0), -sf.len(14.0)),
        sf.len(195.0),
        neon_cyan,
        sf.a(40),
        16,
    );

    // Wet dark-indigo cyberpunk avenue surface below horizon
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), horizon_y), rect.right_bottom()),
        alpha_c(Color32::from_rgb(20, 12, 40), sf.a(205)),
        alpha_c(Color32::from_rgb(10, 8, 22), sf.a(236)),
    );

    // 2. Layered Tokyo Mega-Tower Skyline framing both right & far-left of the avenue canyon
    // Tuple: (left_vx, width_vx, top_vy, has_spire, accent_kind 0=cyan 1=magenta 2=amber, sign_side -1/0/1)
    let towers: &[(f32, f32, f32, bool, u8, i8)] = &[
        // Extended far-left towers (visible cleanly on wide PreviewCards too!)
        (-150.0, 96.0, 178.0, true, 0, 1),
        (-42.0, 82.0, 224.0, false, 1, 1),
        // Left-side Shinjuku skyline framing the left canyon edge
        (48.0, 78.0, 196.0, true, 0, 1),
        (134.0, 68.0, 248.0, false, 1, 1),
        (214.0, 62.0, 274.0, true, 2, 1),
        (292.0, 56.0, 304.0, false, 0, 0),
        // Distant central canyon towers receding toward vanishing point
        (370.0, 48.0, 316.0, false, 1, 0),
        (426.0, 40.0, 326.0, true, 0, 0),
        // Hero right-side Tokyo mega-towers framing the right canyon wall
        (562.0, 60.0, 256.0, true, 1, -1),
        (630.0, 78.0, 154.0, true, 0, -1),
        (716.0, 84.0, 198.0, true, 1, -1),
        (806.0, 96.0, 172.0, false, 0, -1),
    ];

    let tower_dark = alpha_c(Color32::from_rgb(15, 13, 34), sf.a(236));
    let tower_step = alpha_c(Color32::from_rgb(23, 19, 48), sf.a(232));

    for (ti, &(lx, bw, top_vy, has_spire, accent_kind, sign_side)) in towers.iter().enumerate() {
        let h_var = hash_range(seed, 501, 0, ti as u64, -10.0, 10.0);
        let ty = (top_vy + h_var).clamp(132.0, 338.0);
        let p_tl = sf.bot_center_pt(lx, ty);
        let p_br = sf.bot_center_pt(lx + bw, vp_vy + 6.0);
        let b_rect = Rect::from_min_max(p_tl, p_br);
        canvas.push_rect_filled(b_rect, tower_dark);

        // Futuristic architectural setback crown
        let crown_w = bw * 0.56;
        let crown_lx = lx + (bw - crown_w) * 0.5;
        let crown_h = (vp_vy - ty) * 0.14;
        let crown_rect = Rect::from_min_max(
            sf.bot_center_pt(crown_lx, ty - crown_h),
            sf.bot_center_pt(crown_lx + crown_w, ty + 1.0),
        );
        canvas.push_rect_filled(crown_rect, tower_step);

        let accent = match accent_kind {
            0 => neon_cyan,
            1 => neon_magenta,
            _ => neon_amber,
        };

        // Crisp rooftop neon cornice trim + blinking crimson aviation spire
        canvas.push_thick_segment(
            p_tl,
            Pos2::new(p_br.x, p_tl.y),
            sf.len(1.8).max(0.8),
            alpha_c(accent, sf.a(178)),
        );
        if has_spire {
            let sx = lx + bw * 0.5;
            let spire_base = sf.bot_center_pt(sx, ty - crown_h);
            let spire_tip = sf.bot_center_pt(sx, ty - crown_h - 34.0);
            canvas.push_thick_segment(
                spire_base,
                spire_tip,
                sf.len(1.5).max(0.7),
                alpha_c(Color32::from_rgb(112, 108, 168), sf.a(190)),
            );
            let blink = 0.35 + 0.65 * (0.5 + 0.5 * (t * 2.6 + ti as f32 * 1.7).sin());
            canvas.push_circle_filled(
                spire_tip,
                sf.len(2.4).max(1.0),
                alpha_c(Color32::from_rgb(255, 68, 102), sf.a((235.0 * blink).round() as u8)),
                7,
            );
        }

        // Recessed architectural horizontal window strips (crisp horizontal bands, NOT clutter!)
        let rows = ((vp_vy - ty) / 26.0).floor().clamp(1.0, 6.0) as usize;
        for r in 0..rows {
            let wy = ty + 18.0 + r as f32 * 22.0;
            if wy > vp_vy - 10.0 {
                break;
            }
            let lit = hash_unit(seed, 502, ti as u64, r as u64) > 0.26;
            if !lit {
                continue;
            }
            let w_col = if (r + ti) % 3 == 0 {
                accent
            } else {
                Color32::from_rgb(132, 164, 244)
            };
            canvas.push_thick_segment(
                sf.bot_center_pt(lx + bw * 0.14, wy),
                sf.bot_center_pt(lx + bw * 0.86, wy),
                sf.len(2.2).max(0.85),
                alpha_c(w_col, sf.a(116)),
            );
        }

        // Projecting holographic neon signboards jutting outward from canyon-facing facades
        if sign_side != 0 && (vp_vy - ty) > 65.0 {
            let sign_y = ty + (vp_vy - ty) * 0.36;
            let sign_x = if sign_side < 0 { lx - 16.0 } else { lx + bw + 4.0 };
            let sign_rect = Rect::from_min_max(
                sf.bot_center_pt(sign_x, sign_y),
                sf.bot_center_pt(sign_x + 12.0, sign_y + 42.0),
            );
            let flicker = 0.84 + 0.16 * organic_wave(t, 3.2, ti as f32 * 1.9);
            let sa = sf.a((214.0 * flicker).round() as u8);
            // Outer glow + neon frame + crisp minimalist glyph bars
            canvas.push_radial_glow(sign_rect.center(), sf.len(26.0), accent, sf.a(42), 8);
            canvas.push_rect_filled(sign_rect, alpha_c(Color32::from_rgb(24, 14, 48), sf.a(210)));
            canvas.push_thick_segment(
                sign_rect.left_top(),
                sign_rect.left_bottom(),
                sf.len(1.8).max(0.8),
                alpha_c(accent, sa),
            );
            canvas.push_thick_segment(
                sign_rect.right_top(),
                sign_rect.right_bottom(),
                sf.len(1.8).max(0.8),
                alpha_c(accent, sa),
            );
            for g in 0..3usize {
                let gy = sign_y + 9.0 + g as f32 * 11.0;
                canvas.push_thick_segment(
                    sf.bot_center_pt(sign_x + 3.0, gy),
                    sf.bot_center_pt(sign_x + 9.0, gy),
                    sf.len(2.0).max(0.8),
                    alpha_c(Color32::from_rgb(244, 250, 255), sa),
                );
            }
        }

        // Horizontal holographic rooftop/mid-tower neon billboards on major Shinjuku towers
        if (ti == 2 || ti == 9 || ti == 10) && (vp_vy - ty) > 95.0 {
            let hb_y = ty + 24.0;
            let hb_rect = Rect::from_min_max(
                sf.bot_center_pt(lx + bw * 0.10, hb_y),
                sf.bot_center_pt(lx + bw * 0.90, hb_y + 16.0),
            );
            let hcol = if ti == 9 { neon_magenta } else { neon_cyan };
            let ha = sf.a(206);
            canvas.push_rect_filled(hb_rect, alpha_c(Color32::from_rgb(26, 14, 52), sf.a(214)));
            canvas.push_thick_segment(
                hb_rect.left_top(),
                hb_rect.right_top(),
                sf.len(1.6).max(0.75),
                alpha_c(hcol, ha),
            );
            canvas.push_thick_segment(
                hb_rect.left_bottom(),
                hb_rect.right_bottom(),
                sf.len(1.6).max(0.75),
                alpha_c(hcol, ha),
            );
            canvas.push_thick_segment(
                sf.bot_center_pt(lx + bw * 0.22, hb_y + 8.0),
                sf.bot_center_pt(lx + bw * 0.78, hb_y + 8.0),
                sf.len(2.4).max(0.9),
                alpha_c(Color32::from_rgb(244, 250, 255), ha),
            );
        }
    }

    // 3. True Outward-Radiating Perspective Neon Avenue from vanishing point `vp`!
    // Roadway outer rails + express lanes shooting boldly outward to the full bottom corners
    let lane_targets_vx: &[(f32, Color32, f32, u8)] = &[
        (-210.0, neon_magenta, 2.6, 175),
        (-35.0, neon_violet, 1.8, 128),
        (145.0, neon_cyan, 2.2, 168),
        (325.0, neon_cyan, 1.5, 118),
        (505.0, neon_magenta, 1.8, 152),
        (680.0, neon_cyan, 2.2, 168),
        (850.0, neon_violet, 1.8, 128),
        (1030.0, neon_magenta, 2.6, 175),
    ];

    for &(bx, col, w_bot, base_a) in lane_targets_vx {
        let end_pt = sf.bot_center_pt(bx, 586.0);
        canvas.push_thick_segment_gradient(
            vp,
            alpha_c(col, sf.a(base_a / 2)),
            end_pt,
            alpha_c(col, sf.a(base_a)),
            sf.len(0.75).max(0.5),
            sf.len(w_bot).max(1.1),
        );
    }

    // Receding horizontal perspective road elevation ribs scrolling smoothly outward toward viewer
    let scroll = (t * 0.42 + hash_range(seed, 505, 0, 0, 0.0, 1.0)).fract();
    for i in 0..7usize {
        let z = ((i as f32 + scroll) / 7.0).clamp(0.02, 1.0);
        let z2 = z * z;
        let ry = vp_vy + (584.0 - vp_vy) * z2;
        let x_l = vp_vx + (-210.0 - vp_vx) * z2;
        let x_r = vp_vx + (1030.0 - vp_vx) * z2;
        let col = if i % 2 == 0 { neon_cyan } else { neon_magenta };
        let a = sf.a((128.0 * z * (1.0 - 0.12 * z)).round() as u8);
        canvas.push_thick_segment(
            sf.bot_center_pt(x_l, ry),
            sf.bot_center_pt(x_r, ry),
            sf.len(0.8 + z * 1.4).max(0.6),
            alpha_c(col, a),
        );
    }

    // Wet-street horizontal neon reflection shimmer bands on lower avenue
    for i in 0..8usize {
        let ph = hash_range(seed, 508, 0, i as u64, 0.0, TAU);
        let rx = hash_range(seed, 509, 0, i as u64, 140.0, 740.0);
        let ry = hash_range(seed, 510, 0, i as u64, 388.0, 560.0);
        let rw = hash_range(seed, 511, 0, i as u64, 24.0, 62.0);
        let shimmer = 0.6 + 0.4 * organic_wave(t, 1.6, ph);
        let col = if i % 2 == 0 { neon_cyan } else { neon_magenta };
        let c = sf.bot_center_pt(rx + organic_wave(t, 0.9, ph) * 6.0, ry);
        let sh_col = alpha_c(col, sf.a((48.0 * shimmer).round() as u8));
        let sh_w = sf.len(3.4).max(1.2);
        canvas.push_thick_segment_gradient(c - Vec2::new(sf.len(rw), 0.0), zero, c, sh_col, sh_w, sh_w);
        canvas.push_thick_segment_gradient(c, sh_col, c + Vec2::new(sf.len(rw), 0.0), zero, sh_w, sh_w);
    }

    // 4. Fourteen fast-moving cyber traffic light streaks rushing OUTWARD from `vp` (epoch_life!)
    let traffic_lanes: &[f32] = &[-120.0, 45.0, 235.0, 415.0, 590.0, 760.0, 940.0];
    for idx in 0..14usize {
        let stream = 540 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.24, 0.44);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.08, 0.10);
        if life <= 0.01 {
            continue;
        }
        let lane_i = (hash_unit(seed, stream, epoch, 2) * traffic_lanes.len() as f32).floor() as usize
            % traffic_lanes.len();
        let lane_bx = traffic_lanes[lane_i] + hash_range(seed, stream, epoch, 3, -24.0, 24.0);
        let z_head = (p * p).clamp(0.03, 1.0);
        let z_tail = ((p - 0.14).max(0.0).powi(2)).clamp(0.01, z_head);

        let head = sf.bot_center_pt(
            vp_vx + (lane_bx - vp_vx) * z_head,
            vp_vy + (586.0 - vp_vy) * z_head,
        );
        let tail = sf.bot_center_pt(
            vp_vx + (lane_bx - vp_vx) * z_tail,
            vp_vy + (586.0 - vp_vy) * z_tail,
        );
        let is_cyan = lane_i >= 3;
        let streak_col = if is_cyan { neon_cyan } else { neon_magenta };
        let a = sf.a((232.0 * life * (0.4 + 0.6 * p)).round() as u8);
        canvas.push_thick_segment_gradient(
            head,
            alpha_c(Color32::from_rgb(245, 250, 255), a),
            tail,
            alpha_c(streak_col, a / 4),
            sf.len(1.6 + 3.2 * z_head).max(1.0),
            sf.len(0.8 + 1.2 * z_tail).max(0.6),
        );
    }

    // 5. Sixteen fine diagonal cyber-rain streaks (delicate & angled, never vertical clutter)
    for idx in 0..16usize {
        let stream = 580 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.36, 0.66);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.10, 0.15);
        if life <= 0.01 {
            continue;
        }
        let u0 = hash_range(seed, stream, epoch, 2, 0.04, 1.06);
        let v0 = hash_range(seed, stream, epoch, 3, -0.06, 0.42);
        let pos = sf.uv(u0 - p * 0.14, v0 + p * 0.68);
        let rlen = sf.len(hash_range(seed, stream, epoch, 4, 16.0, 28.0));
        let rdir = Vec2::new(-0.24, 0.97);
        let rcol = if idx % 3 == 0 { neon_magenta } else { neon_cyan };
        canvas.push_thick_segment_gradient(
            pos,
            alpha_c(rcol, sf.a((78.0 * life).round() as u8)),
            pos - rdir * rlen,
            zero,
            sf.len(1.0).max(0.6),
            sf.len(0.55).max(0.45),
        );
    }
}

// ============================================================================
// 6. NordicAurora - Polar Starfield, Folding Aurora Curtains & Arctic Fjords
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

    // 1. Deep polar night sky wash
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.78)),
        alpha_c(Color32::from_rgb(8, 15, 25), sf.a(86)),
        alpha_c(Color32::from_rgb(18, 38, 52), sf.a(96)),
    );

    // 2. Crisp Arctic starfield (seed-varied) + 3 bright polar stars
    let star_white = Color32::from_rgb(232, 248, 255);
    let star_aqua = Color32::from_rgb(142, 232, 248);
    for idx in 0..26usize {
        let su = hash_range(seed, 601, 0, idx as u64, 0.03, 0.97);
        let sv = hash_range(seed, 602, 0, idx as u64, 0.04, 0.62);
        let ph = hash_range(seed, 603, 0, idx as u64, 0.0, TAU);
        let tw = 0.55 + 0.45 * (t * hash_range(seed, 604, 0, idx as u64, 1.1, 2.6) + ph).sin();
        let pos = sf.uv(su, sv);
        let r = sf.len(hash_range(seed, 605, 0, idx as u64, 0.9, 1.8));
        if idx < 3 {
            canvas.push_star_flare(
                pos,
                sf.len(7.5) * tw,
                sf.len(4.8) * tw,
                sf.len(1.0).max(0.6),
                0.0,
                alpha_c(star_white, sf.a((210.0 * tw).round() as u8)),
                alpha_c(star_aqua, sf.a((145.0 * tw).round() as u8)),
            );
        } else {
            canvas.push_circle_filled(
                pos,
                r.max(0.75),
                alpha_c(star_white, sf.a((182.0 * tw).round() as u8)),
                6,
            );
        }
    }

    // 3. Three Layered Folding Aurora Borealis Curtains sweeping across the upper half
    let emerald = Color32::from_rgb(66, 250, 194);
    let aqua = Color32::from_rgb(56, 206, 236);
    let violet = Color32::from_rgb(144, 96, 248);

    // (base_v, wave_amp_v, height_px, freq, speed, base_alpha, seed_stream)
    let curtains: &[(f32, f32, f32, f32, f32, f32, u64)] = &[
        (0.32, 0.075, 138.0, 5.2, 0.34, 92.0, 610),
        (0.42, 0.068, 122.0, 6.4, 0.28, 118.0, 611),
        (0.50, 0.055, 96.0, 4.5, 0.40, 80.0, 612),
    ];

    let cols = 22usize;
    for (ci, &(base_v, amp_v, h_px, freq, speed, base_a, stream)) in curtains.iter().enumerate() {
        let c_seed = hash_range(seed, stream, 0, 0, 0.0, TAU);
        let mut spine_x = [0.0_f32; 23];
        let mut spine_y = [0.0_f32; 23];
        let mut ray_h = [0.0_f32; 23];
        let mut col_i = [0.0_f32; 23];

        for i in 0..=cols {
            let u = -0.04 + 1.08 * (i as f32 / cols as f32);
            let wave1 = (u * freq + t * speed + c_seed).sin();
            let wave2 = (u * freq * 1.73 - t * speed * 0.78 + c_seed * 1.4).cos();
            let fold = 0.5 + 0.5 * (u * (freq + 2.4) + t * speed * 1.35 + c_seed).sin();
            let env = art_a_smoothstep(-0.04, 0.16, u) * (1.0 - art_a_smoothstep(0.84, 1.04, u));
            let v = base_v + (wave1 * 0.64 + wave2 * 0.36) * amp_v;
            let p = sf.uv(u, v);
            spine_x[i] = p.x;
            spine_y[i] = p.y;
            ray_h[i] = sf.len(h_px) * (0.64 + 0.46 * fold);
            col_i[i] = env * (0.45 + 0.55 * fold);
        }

        for i in 0..cols {
            let p0_bot = Pos2::new(spine_x[i], spine_y[i]);
            let p1_bot = Pos2::new(spine_x[i + 1], spine_y[i + 1]);
            let p0_mid = Pos2::new(spine_x[i], spine_y[i] - ray_h[i] * 0.46);
            let p1_mid = Pos2::new(spine_x[i + 1], spine_y[i + 1] - ray_h[i + 1] * 0.46);
            let p0_top = Pos2::new(spine_x[i], spine_y[i] - ray_h[i]);
            let p1_top = Pos2::new(spine_x[i + 1], spine_y[i + 1] - ray_h[i + 1]);

            let a0_b = sf.a((base_a * col_i[i]).round() as u8);
            let a1_b = sf.a((base_a * col_i[i + 1]).round() as u8);
            let a0_m = sf.a((base_a * 0.58 * col_i[i]).round() as u8);
            let a1_m = sf.a((base_a * 0.58 * col_i[i + 1]).round() as u8);

            let bot_rgb = if ci == 0 { aqua } else { emerald };
            let mid_rgb = if ci == 2 { violet } else { aqua };

            // Lower vibrant emerald/aqua curtain band
            canvas.push_quad(
                p0_mid,
                alpha_c(mid_rgb, a0_m),
                p1_mid,
                alpha_c(mid_rgb, a1_m),
                p1_bot,
                alpha_c(bot_rgb, a1_b),
                p0_bot,
                alpha_c(bot_rgb, a0_b),
            );
            // Upper ethereal violet-magenta fade to TRANSPARENT
            canvas.push_quad(
                p0_top,
                zero,
                p1_top,
                zero,
                p1_mid,
                alpha_c(violet, (a1_m as f32 * 0.72) as u8),
                p0_mid,
                alpha_c(violet, (a0_m as f32 * 0.72) as u8),
            );
        }
    }

    // Travelling aurora shimmer pulses gliding smoothly along curtain crests (epoch_life!)
    for idx in 0..10usize {
        let stream = 640 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.065, 0.12);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.20, 0.22);
        if life <= 0.01 {
            continue;
        }
        let ci = idx % curtains.len();
        let (base_v, amp_v, h_px, freq, speed, _, cstream) = curtains[ci];
        let c_seed = hash_range(seed, cstream, 0, 0, 0.0, TAU);
        let start_u = hash_range(seed, stream, epoch, 2, 0.08, 0.62);
        let span_u = hash_range(seed, stream, epoch, 3, 0.22, 0.42);
        let u = start_u + span_u * p;
        let v = base_v + (u * freq + t * speed + c_seed).sin() * amp_v * 0.7;
        let base_pt = sf.uv(u, v);
        let tip_pt = base_pt - Vec2::new(0.0, sf.len(h_px * 0.72));
        let col = if idx % 2 == 0 { emerald } else { aqua };
        canvas.push_thick_segment_gradient(
            base_pt,
            alpha_c(col, sf.a((112.0 * life).round() as u8)),
            tip_pt,
            zero,
            sf.len(4.2).max(1.4),
            sf.len(1.6).max(0.7),
        );
    }

    // 4. Crisp snow-dusted jagged Arctic fjord mountain silhouettes anchored to bottom
    let bot_y = rect.bottom() + 1.0;
    let fjord_y = sf.cover_pt(390.0, 536.0, 1.0).y;

    let back_peaks: &[(f32, f32)] = &[
        (-30.0, 512.0),
        (65.0, 446.0),
        (145.0, 484.0),
        (235.0, 434.0),
        (325.0, 492.0),
        (430.0, 466.0),
        (535.0, 424.0),
        (625.0, 470.0),
        (715.0, 412.0),
        (815.0, 464.0),
    ];
    let back_pts: Vec<Pos2> = back_peaks.iter().map(|&(x, y)| sf.cover_pt(x, y, 1.0)).collect();
    art_a_mountain_ridge(
        canvas,
        &back_pts,
        fjord_y + 2.0,
        alpha_c(Color32::from_rgb(20, 38, 52), sf.a(194)),
        alpha_c(Color32::from_rgb(10, 20, 30), sf.a(228)),
    );

    let front_peaks: &[(f32, f32)] = &[
        (-30.0, 492.0),
        (85.0, 468.0),
        (195.0, 520.0),
        (335.0, 534.0),
        (485.0, 522.0),
        (610.0, 462.0),
        (705.0, 436.0),
        (815.0, 478.0),
    ];
    let front_pts: Vec<Pos2> = front_peaks.iter().map(|&(x, y)| sf.cover_pt(x, y, 1.0)).collect();
    art_a_mountain_ridge(
        canvas,
        &front_pts,
        fjord_y + 2.0,
        alpha_c(Color32::from_rgb(13, 24, 36), sf.a(226)),
        alpha_c(Color32::from_rgb(8, 15, 24), sf.a(244)),
    );

    // Pale moonlit snow rim highlights along prominent mountain ridges
    let snow_rim = alpha_c(Color32::from_rgb(176, 244, 240), sf.a(116));
    let rim_segments: &[((f32, f32), (f32, f32))] = &[
        ((65.0, 446.0), (105.0, 468.0)),
        ((235.0, 434.0), (280.0, 464.0)),
        ((535.0, 424.0), (578.0, 448.0)),
        ((715.0, 412.0), (762.0, 438.0)),
        ((705.0, 436.0), (758.0, 456.0)),
    ];
    for &(a, b) in rim_segments {
        canvas.push_thick_segment_gradient(
            sf.cover_pt(a.0, a.1, 1.0),
            snow_rim,
            sf.cover_pt(b.0, b.1, 1.0),
            zero,
            sf.len(2.0).max(0.85),
            sf.len(0.8).max(0.5),
        );
    }

    // Calm dark Arctic fjord water band with subtle emerald aurora reflection shimmer
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), fjord_y), Pos2::new(rect.right(), bot_y)),
        alpha_c(Color32::from_rgb(12, 26, 36), sf.a(226)),
        alpha_c(Color32::from_rgb(7, 14, 22), sf.a(244)),
    );
    for i in 0..7usize {
        let ph = hash_range(seed, 660, 0, i as u64, 0.0, TAU);
        let ru = hash_range(seed, 661, 0, i as u64, 0.14, 0.86);
        let rv_off = 6.0 + (i as f32) * 5.2;
        let rw = sf.len(hash_range(seed, 662, 0, i as u64, 24.0, 56.0));
        let p = Pos2::new(
            sf.uv(ru, 0.0).x + organic_wave(t, 0.8, ph) * sf.len(8.0),
            fjord_y + sf.len(rv_off),
        );
        let shimmer = 0.55 + 0.45 * organic_wave(t, 1.3, ph);
        let col = if i % 2 == 0 { emerald } else { aqua };
        canvas.push_thick_segment(
            p - Vec2::new(rw, 0.0),
            p + Vec2::new(rw, 0.0),
            sf.len(1.8).max(0.75),
            alpha_c(col, sf.a((54.0 * shimmer).round() as u8)),
        );
    }
}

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
// 9. AbyssalOcean - Volumetric Sunlight God-Rays, Kelp & Bioluminescent Jellyfish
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

    // 1. Deep abyssal pelagic depth gradient
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.52)),
        alpha_c(Color32::from_rgb(16, 66, 86), sf.a(98)),
        alpha_c(Color32::from_rgb(10, 30, 46), sf.a(94)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.52), sf.uv(1.0, 1.0)),
        alpha_c(Color32::from_rgb(10, 30, 46), sf.a(94)),
        alpha_c(Color32::from_rgb(5, 12, 22), sf.a(148)),
    );

    // Subtle rippling sea-surface caustic sheen hugging the top edge
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.07)),
        alpha_c(aqua_light, sf.a(38)),
        zero,
    );

    // 2. Five Volumetric Underwater Sunlight God-Rays descending diagonally from upper-right
    // (top_vx, bot_vx, top_hw, bot_hw, base_alpha)
    let rays: &[(f32, f32, f32, f32, f32)] = &[
        (430.0, 270.0, 18.0, 62.0, 28.0),
        (525.0, 375.0, 26.0, 84.0, 40.0),
        (610.0, 485.0, 22.0, 74.0, 46.0),
        (695.0, 595.0, 24.0, 78.0, 38.0),
        (765.0, 690.0, 18.0, 60.0, 30.0),
    ];

    for (ri, &(tx, bx, thw, bhw, base_a)) in rays.iter().enumerate() {
        let ph = hash_range(seed, 901, 0, ri as u64, 0.0, TAU);
        let sway = organic_wave(t, 0.34 + ri as f32 * 0.04, ph);
        let ripple = 0.68 + 0.32 * organic_wave(t, 0.62, ph + 1.3);
        let p_top = sf.top_right_pt(tx + sway * 10.0, -8.0);
        let p_mid = sf.top_right_pt((tx + bx) * 0.5 + sway * 16.0, 240.0);
        let p_bot = sf.top_right_pt(bx + sway * 22.0, 495.0);
        let col = if ri % 2 == 0 { aqua_light } else { seafoam };
        let top_a = sf.a((base_a * ripple).round() as u8);
        let mid_a = sf.a((base_a * 0.52 * ripple).round() as u8);

        let spine = [
            (p_top, sf.len(thw), alpha_c(col, top_a)),
            (p_mid, sf.len((thw + bhw) * 0.5), alpha_c(col, mid_a)),
            (p_bot, sf.len(bhw), zero),
        ];
        art_a_feathered_ribbon(canvas, &spine);
    }

    // 3. Bioluminescent Deep-Sea Kelp silhouettes anchored firmly to bottom-right seabed
    let seabed: &[(f32, f32)] = &[
        (-30.0, 566.0),
        (165.0, 558.0),
        (360.0, 568.0),
        (540.0, 550.0),
        (670.0, 536.0),
        (815.0, 544.0),
    ];
    let sb_pts: Vec<Pos2> = seabed.iter().map(|&(x, y)| sf.cover_pt(x, y, 1.0)).collect();
    art_a_mountain_ridge(
        canvas,
        &sb_pts,
        rect.bottom() + 1.0,
        alpha_c(Color32::from_rgb(10, 28, 40), sf.a(202)),
        alpha_c(Color32::from_rgb(5, 13, 22), sf.a(240)),
    );

    let kelp_specs: &[(f32, f32, f32, f32)] = &[
        (604.0, 128.0, 4.8, 0.45),
        (648.0, 186.0, 5.8, 0.72),
        (696.0, 218.0, 6.6, 0.95),
        (738.0, 162.0, 5.4, 0.78),
        (766.0, 198.0, 6.0, 0.88),
    ];

    for (ki, &(kx, kh, kw, depth)) in kelp_specs.iter().enumerate() {
        let ph = hash_range(seed, 910, 0, ki as u64, 0.0, TAU);
        let sw1 = organic_wave(t, 0.62, ph) * 16.0;
        let sw2 = organic_wave(t, 0.56, ph + 1.2) * 24.0;
        let k0 = sf.bot_right_pt(kx, 586.0);
        let k1 = sf.bot_right_pt(kx + sw1, 586.0 - kh * 0.52);
        let k2 = sf.bot_right_pt(kx + sw2, 586.0 - kh);

        let k_base = alpha_c(Color32::from_rgb(11, 44, 58), sf.a((150.0 + 82.0 * depth) as u8));
        let k_tip = alpha_c(
            lerp_color32(deep_cyan, seafoam, depth * 0.55),
            sf.a((135.0 + 75.0 * depth) as u8),
        );
        canvas.push_bezier_ribbon(k0, k1, k2, sf.len(kw), sf.len(1.6), k_base, k_tip, 9);

        // Stalk-anchored undulating kelp blades (rooted strictly at exact quad_bezier points!)
        for bi in 0..4usize {
            let u = 0.24 + bi as f32 * 0.20;
            let root = quad_bezier(k0, k1, k2, u);
            let side: f32 = if (bi + ki) % 2 == 0 { -1.0 } else { 1.0 };
            let blen = sf.len((26.0 + depth * 14.0) * (1.1 - u * 0.35));
            let b_sway = organic_wave(t, 0.92, ph + bi as f32) * sf.len(6.0);
            let b_ctrl = root + Vec2::new(side * blen * 0.55, -blen * 0.36 + b_sway * 0.5);
            let b_tip = root + Vec2::new(side * blen, -blen * 0.22 + b_sway);
            canvas.push_bezier_ribbon(
                root,
                b_ctrl,
                b_tip,
                sf.len(4.6 * depth).max(1.2),
                sf.len(0.8).max(0.5),
                k_base,
                k_tip,
                5,
            );
        }
    }

    // 4. Two Delicate Translucent Bioluminescent Jellyfish drifting smoothly upward
    // (vx, vy, scale, tint_is_violet, phase_offset)
    let jellies: &[(f32, f32, f32, bool, f32)] = &[
        (618.0, 224.0, 1.0, false, 0.4),
        (488.0, 342.0, 0.68, true, 2.5),
    ];

    for (ji, &(jvx, jvy, jscale, violet_tint, jph)) in jellies.iter().enumerate() {
        let jseed = hash_range(seed, 920, 0, ji as u64, 0.0, TAU) + jph;
        let pulse_phase = t * 1.15 + jseed;
        let contract = pulse_phase.sin();
        let bob_y = organic_wave(t, 0.38, jseed) * 14.0 - contract * 4.5;
        let bob_x = organic_wave(t, 0.26, jseed + 1.4) * 10.0;
        let jc = sf.right_pt(jvx + bob_x, jvy + bob_y);

        let bell_rx = sf.len(28.0 * jscale * (1.0 - 0.10 * contract));
        let bell_ry = sf.len(21.0 * jscale * (1.0 + 0.12 * contract));
        let j_main = if violet_tint {
            Color32::from_rgb(138, 178, 255)
        } else {
            aqua_light
        };
        let j_core = if violet_tint {
            Color32::from_rgb(206, 222, 255)
        } else {
            seafoam
        };

        canvas.push_radial_glow(jc, bell_rx * 2.1, j_main, sf.a(54), 12);

        // Flowing trailing tentacles rooted strictly along the exact lower rim of the bell
        let tent_count = if ji == 0 { 5usize } else { 4usize };
        for ti in 0..tent_count {
            let f = (ti as f32 / (tent_count - 1) as f32) * 2.0 - 1.0;
            let root = Pos2::new(jc.x + f * bell_rx * 0.72, jc.y - bell_ry * 0.04);
            let tlen = sf.len((64.0 + (1.0 - f.abs()) * 34.0) * jscale);
            let w1 = (pulse_phase - 1.1 + ti as f32 * 0.6).sin() * sf.len(11.0 * jscale);
            let w2 = (pulse_phase - 2.3 + ti as f32 * 0.8).sin() * sf.len(16.0 * jscale);
            canvas.push_bezier_ribbon(
                root,
                Pos2::new(root.x + w1 + f * sf.len(5.0), root.y + tlen * 0.48),
                Pos2::new(root.x + w2 + f * sf.len(8.0), root.y + tlen),
                sf.len(2.2 * jscale).max(0.85),
                sf.len(0.6).max(0.45),
                alpha_c(j_core, sf.a(168)),
                alpha_c(j_main, sf.a(18)),
                7,
            );
        }

        // Translucent domed umbrella bell (convex upper semicircle fan + bright luminous rim arc)
        let bell_segs = 10usize;
        let mut bell_poly: Vec<(Pos2, Color32)> = Vec::with_capacity(bell_segs + 1);
        for i in 0..=bell_segs {
            let a = std::f32::consts::PI + (i as f32 / bell_segs as f32) * std::f32::consts::PI;
            let p = Pos2::new(jc.x + a.cos() * bell_rx, jc.y + a.sin() * bell_ry);
            let dome_top = (-a.sin()).clamp(0.0, 1.0);
            let col = lerp_color32(
                alpha_c(j_main, sf.a(118)),
                alpha_c(j_core, sf.a(188)),
                dome_top,
            );
            bell_poly.push((p, col));
        }
        canvas.push_convex_poly_colored(&bell_poly);

        // Crisp glowing bell crest arc & bioluminescent inner dome nucleus
        canvas.push_ellipse_arc(
            jc,
            bell_rx,
            bell_ry,
            0.0,
            std::f32::consts::PI,
            TAU,
            sf.len(2.2 * jscale).max(0.9),
            alpha_c(j_core, sf.a(214)),
            12,
        );
        canvas.push_circle_filled(
            jc - Vec2::new(0.0, bell_ry * 0.36),
            bell_rx * 0.32,
            alpha_c(Color32::from_rgb(236, 255, 252), sf.a(148)),
            10,
        );
    }

    // 5. Twenty rising epoch_life bioluminescent plankton motes & tiny bubble glints
    for idx in 0..20usize {
        let stream = 940 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.058, 0.125);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.15, 0.18);
        if life <= 0.01 {
            continue;
        }
        let u0 = hash_range(seed, stream, epoch, 2, 0.08, 0.96);
        let v0 = hash_range(seed, stream, epoch, 3, 0.56, 1.04);
        let rise = hash_range(seed, stream, epoch, 4, 0.45, 0.92);
        let ph = hash_range(seed, stream, epoch, 5, 0.0, TAU);
        let u = u0 + (p * 5.6 + ph).sin() * 0.022;
        let v = v0 - rise * p;
        let pos = sf.uv(u, v);

        if idx % 3 == 0 {
            // Crisp specular deep-sea micro-bubble
            let br = sf.len(hash_range(seed, stream, epoch, 6, 2.6, 5.2));
            let ba = sf.a((154.0 * life).round() as u8);
            canvas.push_circle_stroke(pos, br.max(1.2), sf.len(0.95).max(0.6), alpha_c(aqua_light, ba), 12);
            canvas.push_circle_filled(
                pos + Vec2::new(-br * 0.32, -br * 0.32),
                (br * 0.28).max(0.65),
                alpha_c(Color32::from_rgb(236, 254, 255), ba),
                6,
            );
        } else {
            // Bioluminescent plankton mote
            let mr = sf.len(hash_range(seed, stream, epoch, 6, 1.4, 2.5));
            let col = if idx % 2 == 0 { aqua_light } else { seafoam };
            canvas.push_radial_glow(pos, mr * 4.2, col, sf.a((88.0 * life).round() as u8), 8);
            canvas.push_circle_filled(
                pos,
                mr.max(0.8),
                alpha_c(Color32::from_rgb(228, 255, 252), sf.a((224.0 * life).round() as u8)),
                6,
            );
        }
    }
}

// ============================================================================
// 10. AmethystVelvet - Flowing Silk-Veil Light Folds & Faceted Amethyst Crystals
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

    let lavender = Color32::from_rgb(206, 162, 255);
    let periwinkle = Color32::from_rgb(154, 188, 255);
    let royal_violet = Color32::from_rgb(112, 68, 188);
    let crystal_ice = Color32::from_rgb(242, 232, 255);

    // 1. Plush royal-plum velvet atmospheric depth wash
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.0), sf.uv(1.0, 0.56)),
        alpha_c(Color32::from_rgb(20, 13, 34), sf.a(80)),
        alpha_c(Color32::from_rgb(46, 26, 78), sf.a(92)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(sf.uv(0.0, 0.56), sf.uv(1.0, 1.0)),
        alpha_c(Color32::from_rgb(46, 26, 78), sf.a(92)),
        alpha_c(Color32::from_rgb(24, 14, 44), sf.a(118)),
    );

    // 2. Three Flowing Silk-Veil Light Folds drifting diagonally across the canvas
    // (v_start, v_end, amp_v, half_w_px, base_a, col_a, col_b, stream)
    let veils: &[(f32, f32, f32, f32, f32, Color32, Color32, u64)] = &[
        (0.76, 0.14, 0.085, 76.0, 44.0, royal_violet, lavender, 1001),
        (0.92, 0.30, 0.075, 64.0, 52.0, lavender, periwinkle, 1002),
        (0.54, 0.04, 0.068, 52.0, 34.0, periwinkle, lavender, 1003),
    ];

    let steps = 16usize;
    for (vi, &(vs, ve, amp, hw_px, base_a, col_a, col_b, stream)) in veils.iter().enumerate() {
        let ph = hash_range(seed, stream, 0, 0, 0.0, TAU);
        let speed = 0.28 + vi as f32 * 0.07;
        let mut spine: Vec<(Pos2, f32, Color32)> = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let f = i as f32 / steps as f32;
            let u = -0.06 + 1.12 * f;
            let base_v = vs + (ve - vs) * f;
            let undulate = (f * 4.4 + t * speed + ph).sin() * 0.65
                + (f * 7.2 - t * speed * 0.72 + ph * 1.5).cos() * 0.35;
            let v = base_v + undulate * amp;
            let edge_env = art_a_smoothstep(0.0, 0.18, f) * (1.0 - art_a_smoothstep(0.82, 1.0, f));
            let shimmer = 0.72 + 0.28 * (f * 5.0 - t * 0.65 + ph).cos();
            let col_rgb = lerp_color32(col_a, col_b, f);
            let a = sf.a((base_a * edge_env * shimmer).round() as u8);
            let hw = sf.len(hw_px) * (0.78 + 0.34 * (f * std::f32::consts::PI).sin());
            spine.push((sf.uv(u, v), hw, alpha_c(col_rgb, a)));
        }
        art_a_feathered_ribbon(canvas, &spine);

        // Luminous silk crest sheen along the center spine of the hero veil
        if vi == 1 {
            let mut sheen: Vec<(Pos2, f32, Color32)> = Vec::with_capacity(steps + 1);
            for (i, &(p, _, _)) in spine.iter().enumerate() {
                let f = i as f32 / steps as f32;
                let env = art_a_smoothstep(0.05, 0.25, f) * (1.0 - art_a_smoothstep(0.75, 0.95, f));
                sheen.push((
                    p,
                    sf.len(2.4).max(0.9),
                    alpha_c(crystal_ice, sf.a((62.0 * env).round() as u8)),
                ));
            }
            canvas.push_tapered_polyline(&sheen);
        }
    }

    // 3. Faceted Amethyst Crystal Cluster anchored cleanly at bottom-right
    let aura_c = sf.bot_right_pt(698.0, 512.0);
    let crystal_pulse = 0.90 + 0.10 * organic_wave(t, 0.55, hash_range(seed, 1010, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(
        aura_c,
        sf.len(175.0) * crystal_pulse,
        lavender,
        sf.a(54),
        14,
    );

    // Five interlocking hexagonal crystal prisms rising from lower-right corner (back to front)
    // (base_vx, base_vy, angle_rad_from_up, height_px, half_w_px, brightness_shift)
    let crystals: &[(f32, f32, f32, f32, f32, f32)] = &[
        (644.0, 594.0, -0.54, 152.0, 21.0, 0.18),
        (752.0, 594.0, 0.18, 174.0, 24.0, 0.28),
        (694.0, 596.0, -0.22, 232.0, 31.0, 0.60),
        (742.0, 596.0, -0.04, 138.0, 22.0, 0.85),
        (620.0, 596.0, -0.68, 108.0, 17.0, 0.72),
    ];

    for (ci, &(bx, by, ang, h_px, hw_px, bright)) in crystals.iter().enumerate() {
        let ang_j = hash_range(seed, 1015, 0, ci as u64, -0.04, 0.04);
        let a = -FRAC_PI_2 + ang + ang_j;
        let dir = Vec2::new(a.cos(), a.sin());
        let base = sf.bot_right_pt(bx, by);
        let h = sf.len(h_px);
        let hw = sf.len(hw_px);

        let dark_rgb = lerp_color32(Color32::from_rgb(38, 20, 68), Color32::from_rgb(64, 34, 110), bright);
        let mid_rgb = lerp_color32(Color32::from_rgb(86, 48, 148), Color32::from_rgb(126, 78, 198), bright);
        let light_rgb = lerp_color32(lavender, periwinkle, (ci as f32) * 0.16);

        art_a_amethyst_crystal(
            canvas,
            base,
            dir,
            h,
            hw,
            alpha_c(dark_rgb, sf.a(236)),
            alpha_c(mid_rgb, sf.a(228)),
            alpha_c(light_rgb, sf.a((210.0 * crystal_pulse).round() as u8)),
            alpha_c(crystal_ice, sf.a((216.0 * crystal_pulse).round() as u8)),
        );
    }

    // 4. Eighteen twinkling epoch_life celestial stardust glints drifting over silk veils
    for idx in 0..18usize {
        let stream = 1040 + idx as u64;
        let rate = hash_range(seed, stream, 0, 0, 0.072, 0.142);
        let init = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init);
        let life = art_a_life_alpha(p, 0.22, 0.26);
        if life <= 0.01 {
            continue;
        }
        let u0 = hash_range(seed, stream, epoch, 2, 0.08, 0.96);
        let v0 = hash_range(seed, stream, epoch, 3, 0.08, 0.92);
        let du = hash_range(seed, stream, epoch, 4, -0.05, 0.07);
        let dv = hash_range(seed, stream, epoch, 5, -0.08, -0.02);
        let pos = sf.uv(u0 + du * p, v0 + dv * p);
        let col = if idx % 3 == 0 { periwinkle } else { lavender };

        if idx < 8 {
            let sz = sf.len(hash_range(seed, stream, epoch, 6, 6.0, 12.0)) * (0.55 + 0.45 * life);
            canvas.push_star_flare(
                pos,
                sz,
                sz * 0.62,
                sf.len(1.15).max(0.6),
                p * 0.6,
                alpha_c(crystal_ice, sf.a((236.0 * life).round() as u8)),
                alpha_c(col, sf.a((168.0 * life).round() as u8)),
            );
        } else {
            let r = sf.len(hash_range(seed, stream, epoch, 6, 1.5, 2.6));
            canvas.push_radial_glow(pos, r * 3.8, col, sf.a((82.0 * life).round() as u8), 8);
            canvas.push_circle_filled(
                pos,
                r.max(0.8),
                alpha_c(crystal_ice, sf.a((218.0 * life).round() as u8)),
                6,
            );
        }
    }
}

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

    let sun_core = Color32::from_rgb(255, 236, 154);
    let sun_gold = Color32::from_rgb(255, 204, 76);
    let sun_amber = Color32::from_rgb(246, 152, 42);
    let orbit_gold = Color32::from_rgb(232, 198, 128);
    let ring_gold = Color32::from_rgb(248, 220, 146);
    let ring_outer = Color32::from_rgb(224, 186, 114);

    // 1. Deep heliospheric sky wash + faint golden zodiacal dust band
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(8, 12, 28), sf.a(42)),
        alpha_c(Color32::from_rgb(16, 15, 34), sf.a(34)),
    );
    let sun_c = sf.right_pt(495.0, 278.0);
    let orbit_tilt = -0.22_f32;
    let dust_drift = organic_wave(t, 0.16, hash_range(seed, 1102, 0, 0, 0.0, TAU)) * sf.len(8.0);
    canvas.push_radial_glow(
        sf.right_pt(375.0, 308.0) + Vec2::new(dust_drift, 0.0),
        sf.len(165.0),
        Color32::from_rgb(164, 126, 68),
        sf.a(14),
        12,
    );
    canvas.push_radial_glow(
        sf.right_pt(615.0, 248.0) - Vec2::new(dust_drift * 0.7, 0.0),
        sf.len(130.0),
        Color32::from_rgb(186, 140, 74),
        sf.a(16),
        12,
    );

    // 2. Deep starry heliosphere dust field (24 crisp subtle stars)
    for i in 0..24u64 {
        let s = 1110 + i;
        let u = hash_range(seed, s, 0, 0, 0.03, 0.97);
        let v = hash_range(seed, s, 0, 1, 0.04, 0.96);
        let pos = sf.uv(u, v);
        // Keep stars unobtrusive right behind the bright sun disc
        if pos.distance(sun_c) < sf.len(48.0) {
            continue;
        }
        let freq = hash_range(seed, s, 0, 2, 0.75, 2.25);
        let ph = hash_range(seed, s, 0, 3, 0.0, TAU);
        let tw = 0.35 + 0.65 * (0.5 + 0.5 * organic_wave(t, freq, ph));
        let r = sf.len(hash_range(seed, s, 0, 4, 0.85, 1.85)).max(0.65);
        let a = ((sf.a(128) as f32) * tw).round() as u8;
        let col = match hash_u64(seed, s, 0, 5) % 4 {
            0 => Color32::from_rgb(255, 232, 178),
            1 => Color32::from_rgb(174, 218, 255),
            _ => Color32::from_rgb(242, 244, 252),
        };
        if a > 4 {
            canvas.push_circle_filled(pos, r, alpha_c(col, a), 6);
        }
    }

    // 3. Planet definitions - bold framed 3D orrery completely inside viewport (rx <= 258)
    struct SolarPlanet {
        rx_canon: f32,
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
        SolarPlanet {
            rx_canon: 62.0,
            speed: 0.88,
            radius_canon: 3.8,
            body: Color32::from_rgb(196, 188, 178),
            shadow: Color32::from_rgb(108, 102, 98),
            highlight: Color32::from_rgb(240, 234, 224),
            eq_band: None,
            has_moon: false,
            has_rings: false,
        },
        SolarPlanet {
            rx_canon: 94.0,
            speed: 0.59,
            radius_canon: 6.0,
            body: Color32::from_rgb(244, 206, 138),
            shadow: Color32::from_rgb(154, 114, 62),
            highlight: Color32::from_rgb(255, 236, 192),
            eq_band: None,
            has_moon: false,
            has_rings: false,
        },
        SolarPlanet {
            rx_canon: 132.0,
            speed: 0.40,
            radius_canon: 7.4,
            body: Color32::from_rgb(76, 170, 252),
            shadow: Color32::from_rgb(30, 74, 138),
            highlight: Color32::from_rgb(196, 236, 255),
            eq_band: None,
            has_moon: true,
            has_rings: false,
        },
        SolarPlanet {
            rx_canon: 170.0,
            speed: 0.28,
            radius_canon: 5.6,
            body: Color32::from_rgb(232, 108, 72),
            shadow: Color32::from_rgb(126, 48, 34),
            highlight: Color32::from_rgb(255, 166, 126),
            eq_band: None,
            has_moon: false,
            has_rings: false,
        },
        SolarPlanet {
            rx_canon: 214.0,
            speed: 0.175,
            radius_canon: 11.4,
            body: Color32::from_rgb(234, 178, 120),
            shadow: Color32::from_rgb(132, 86, 52),
            highlight: Color32::from_rgb(255, 224, 182),
            eq_band: Some(Color32::from_rgb(186, 112, 68)),
            has_moon: false,
            has_rings: false,
        },
        SolarPlanet {
            rx_canon: 256.0,
            speed: 0.115,
            radius_canon: 9.6,
            body: Color32::from_rgb(246, 216, 142),
            shadow: Color32::from_rgb(148, 116, 62),
            highlight: Color32::from_rgb(255, 240, 196),
            eq_band: Some(Color32::from_rgb(214, 174, 102)),
            has_moon: false,
            has_rings: true,
        },
    ];

    let mut orbit_angles = [0.0_f32; 6];
    let mut order: [usize; 6] = [0, 1, 2, 3, 4, 5];
    for i in 0..planets.len() {
        let init_a = hash_range(seed, 1150 + i as u64, 0, 0, 0.0, TAU);
        orbit_angles[i] = init_a + t * planets[i].speed;
    }
    // Sort planet draw indices back-to-front by orbital depth sin(angle)
    order.sort_by(|&a, &b| {
        orbit_angles[a]
            .sin()
            .total_cmp(&orbit_angles[b].sin())
    });

    let ring_w_base = sf.len(0.95).max(0.6);

    // Helper closure for rendering one planet (including Earth's Moon and 3-layer Z-sorted Saturn!)
    let draw_solar_planet = |canvas: &mut RoundedClipCanvas, idx: usize| {
        let pl = &planets[idx];
        let ang = orbit_angles[idx];
        let rx = sf.len(pl.rx_canon);
        let ry = rx * 0.38;
        let pos = art_b_ellipse_pt(sun_c, rx, ry, orbit_tilt, ang);
        let depth_sin = ang.sin();
        let depth_scale = 0.88 + 0.16 * depth_sin;
        let pr = (sf.len(pl.radius_canon) * depth_scale).max(1.6);
        let pa = sf.a(if depth_sin >= 0.0 { 236 } else { 196 });

        let saturn_tilt = -0.34_f32;
        if pl.has_rings {
            // Saturn Z-Layer 1: Back ring arcs (PI..TAU) cleanly BEHIND Saturn's globe
            let inner_rx = pr * 1.88;
            let inner_ry = pr * 0.62;
            let outer_rx = pr * 2.42;
            let outer_ry = pr * 0.80;
            canvas.push_ellipse_arc(
                pos,
                outer_rx,
                outer_ry,
                saturn_tilt,
                std::f32::consts::PI,
                TAU,
                (pr * 0.24).max(0.85),
                alpha_c(ring_outer, sf.a(152)),
                14,
            );
            canvas.push_ellipse_arc(
                pos,
                inner_rx,
                inner_ry,
                saturn_tilt,
                std::f32::consts::PI,
                TAU,
                (pr * 0.30).max(0.95),
                alpha_c(ring_gold, sf.a(196)),
                14,
            );
        }

        // Earth Moon behind Earth when moon_a.sin() < 0
        let moon_a = t * 2.65 + ang * 2.0;
        let moon_orb_rx = pr * 2.15;
        let moon_orb_ry = pr * 0.82;
        let moon_pos = art_b_ellipse_pt(pos, moon_orb_rx, moon_orb_ry, orbit_tilt, moon_a);
        let moon_r = (pr * 0.29).max(0.95);
        if pl.has_moon && moon_a.sin() < 0.0 {
            canvas.push_circle_filled(
                moon_pos,
                moon_r,
                alpha_c(Color32::from_rgb(218, 228, 242), sf.a(196)),
                8,
            );
        }

        // Planet globe (Z-Layer 2 for Saturn)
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
            if pl.has_rings { saturn_tilt } else { orbit_tilt },
        );

        // Earth Moon in front of Earth when moon_a.sin() >= 0
        if pl.has_moon && moon_a.sin() >= 0.0 {
            canvas.push_circle_filled(
                moon_pos,
                moon_r,
                alpha_c(Color32::from_rgb(236, 242, 252), sf.a(228)),
                8,
            );
        }

        if pl.has_rings {
            // Saturn Z-Layer 3: Front ring arcs (0..PI) wrapping cleanly IN FRONT of Saturn!
            let inner_rx = pr * 1.88;
            let inner_ry = pr * 0.62;
            let outer_rx = pr * 2.42;
            let outer_ry = pr * 0.80;
            canvas.push_ellipse_arc(
                pos,
                inner_rx,
                inner_ry,
                saturn_tilt,
                0.0,
                std::f32::consts::PI,
                (pr * 0.30).max(0.95),
                alpha_c(ring_gold, sf.a(228)),
                14,
            );
            canvas.push_ellipse_arc(
                pos,
                outer_rx,
                outer_ry,
                saturn_tilt,
                0.0,
                std::f32::consts::PI,
                (pr * 0.24).max(0.85),
                alpha_c(ring_outer, sf.a(184)),
                14,
            );
        }
    };

    // 4. PASS 1 (Back 3D Layer): Back half of all tilted orbit rings (PI..TAU)
    for (idx, pl) in planets.iter().enumerate() {
        let rx = sf.len(pl.rx_canon);
        let ry = rx * 0.38;
        let base_a = 44u8.saturating_sub((idx as u8) * 3);
        canvas.push_ellipse_arc(
            sun_c,
            rx,
            ry,
            orbit_tilt,
            std::f32::consts::PI,
            TAU,
            ring_w_base,
            alpha_c(orbit_gold, sf.a(base_a)),
            16,
        );
    }
    // Draw all planets currently BEHIND the Sun (sin(angle) < 0)
    for &idx in &order {
        if orbit_angles[idx].sin() < 0.0 {
            draw_solar_planet(canvas, idx);
        }
    }

    // 5. PASS 2 (Hero Sun): Layered golden-amber Gaussian corona + glowing photosphere disc
    let sun_r = sf.len(27.5).max(6.0);
    let sun_breathe = 0.94 + 0.06 * organic_wave(t, 0.55, hash_range(seed, 1180, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(sun_c, sf.len(154.0) * sun_breathe, sun_amber, sf.a(68), 20);
    canvas.push_radial_glow(sun_c, sf.len(96.0) * sun_breathe, sun_gold, sf.a(156), 20);
    canvas.push_radial_glow(sun_c, sf.len(54.0) * sun_breathe, Color32::from_rgb(255, 222, 108), sf.a(218), 18);

    // Subtle soft curved solar prominence arcs hugging the photosphere (zero rigid needles)
    for p_idx in 0..3u64 {
        let s = 1190 + p_idx;
        let base_a = hash_range(seed, s, 0, 0, 0.0, TAU) + t * (0.14 + p_idx as f32 * 0.05);
        let lift = 0.65 + 0.35 * organic_wave(t, 0.8 + p_idx as f32 * 0.17, p_idx as f32 * 1.9);
        let span = 0.52_f32;
        let a0 = base_a - span * 0.5;
        let a2 = base_a + span * 0.5;
        let p0 = sun_c + Vec2::new(a0.cos(), a0.sin()) * (sun_r * 0.96);
        let p2 = sun_c + Vec2::new(a2.cos(), a2.sin()) * (sun_r * 0.96);
        let p1 = sun_c + Vec2::new(base_a.cos(), base_a.sin()) * (sun_r * (1.26 + 0.18 * lift));
        let prom_a = ((sf.a(96) as f32) * lift).round() as u8;
        canvas.push_bezier_ribbon(
            p0,
            p1,
            p2,
            sf.len(2.4).max(0.9),
            sf.len(1.4).max(0.6),
            alpha_c(sun_amber, prom_a),
            alpha_c(sun_gold, prom_a / 2),
            6,
        );
    }

    // Multi-layered sunlit photosphere disc with warm amber limb darkening
    canvas.push_circle_filled(sun_c, sun_r, alpha_c(Color32::from_rgb(255, 178, 52), sf.a(248)), 28);
    canvas.push_circle_filled(sun_c, sun_r * 0.89, alpha_c(sun_gold, sf.a(252)), 24);
    canvas.push_circle_filled(sun_c, sun_r * 0.58, alpha_c(sun_core, sf.a(246)), 18);

    // 6. PASS 3 (Front 3D Layer): Front half of all orbit rings (0..PI) + foreground planets
    for (idx, pl) in planets.iter().enumerate() {
        let rx = sf.len(pl.rx_canon);
        let ry = rx * 0.38;
        let base_a = 66u8.saturating_sub((idx as u8) * 4);
        canvas.push_ellipse_arc(
            sun_c,
            rx,
            ry,
            orbit_tilt,
            0.0,
            std::f32::consts::PI,
            (ring_w_base * 1.15).max(0.65),
            alpha_c(orbit_gold, sf.a(base_a)),
            16,
        );
    }
    for &idx in &order {
        if orbit_angles[idx].sin() >= 0.0 {
            draw_solar_planet(canvas, idx);
        }
    }

    // 7. One graceful epoch_life deep-space comet gliding cleanly across the upper sky
    let c_stream = 1225u64;
    let c_rate = hash_range(seed, c_stream, 0, 0, 0.11, 0.17);
    let (c_epoch, c_cycle) = epoch_life(t, c_rate, hash_unit(seed, c_stream, 0, 1));
    let c_win = 0.62_f32;
    if c_cycle < c_win {
        let p = c_cycle / c_win;
        let fade = (p / 0.16).min((1.0 - p) / 0.24).clamp(0.0, 1.0);
        let sx = hash_range(seed, c_stream, c_epoch, 2, 650.0, 770.0);
        let sy = hash_range(seed, c_stream, c_epoch, 3, 28.0, 128.0);
        let ex = hash_range(seed, c_stream, c_epoch, 4, 120.0, 340.0);
        let ey = hash_range(seed, c_stream, c_epoch, 5, 110.0, 225.0);
        let arc_lift = hash_range(seed, c_stream, c_epoch, 6, -42.0, -14.0);
        let cp0 = sf.center_pt(sx, sy);
        let cp2 = sf.center_pt(ex, ey);
        let cp1 = sf.center_pt((sx + ex) * 0.5, (sy + ey) * 0.5 + arc_lift);

        let ion_col = Color32::from_rgb(154, 230, 255);
        let ca = ((sf.a(178) as f32) * fade).round() as u8;
        if ca > 4 {
            let tail_steps = 6usize;
            let mut tail_pts = Vec::with_capacity(tail_steps + 1);
            for k in 0..=tail_steps {
                let frac = k as f32 / tail_steps as f32;
                let s_t = (p - (1.0 - frac) * 0.26).clamp(0.0, 1.0);
                let pos = quad_bezier(cp0, cp1, cp2, s_t);
                let w = sf.len(0.5 + frac * 2.4).max(0.45);
                let col = alpha_c(ion_col, ((ca as f32) * frac * frac).round() as u8);
                tail_pts.push((pos, w, col));
            }
            canvas.push_tapered_polyline(&tail_pts);
            let head = quad_bezier(cp0, cp1, cp2, p);
            canvas.push_radial_glow(head, sf.len(9.5).max(3.5), ion_col, ((ca as f32) * 0.58) as u8, 8);
            canvas.push_circle_filled(head, sf.len(2.1).max(1.0), alpha_c(Color32::WHITE, ca), 8);
        }
    }
}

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

    let ice_cyan = Color32::from_rgb(132, 222, 255);
    let frost_white = Color32::from_rgb(232, 246, 255);
    let deep_glacier = Color32::from_rgb(42, 114, 184);
    let prism_teal = Color32::from_rgb(92, 196, 244);

    // 1. Crisp arctic cobalt-ice vertical atmospheric wash + soft glacial blooms
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(14, 38, 72), sf.a(54)),
        alpha_c(Color32::from_rgb(28, 78, 128), sf.a(44)),
    );
    let drift = organic_wave(t, 0.22, hash_range(seed, 2100, 0, 0, 0.0, TAU)) * sf.len(14.0);
    canvas.push_radial_glow(
        sf.top_right_pt(650.0, 95.0) + Vec2::new(drift * 0.6, 0.0),
        sf.len(175.0),
        ice_cyan,
        sf.a(42),
        14,
    );
    canvas.push_radial_glow(
        sf.bot_right_pt(640.0, 470.0) - Vec2::new(drift * 0.5, 0.0),
        sf.len(195.0),
        deep_glacier,
        sf.a(56),
        14,
    );

    // 2. Translucent diagonal ice-prism light refraction beams sweeping from upper-right
    for b in 0..3u64 {
        let s = 2108 + b;
        let sway = organic_wave(t, 0.28 + b as f32 * 0.07, hash_range(seed, s, 0, 0, 0.0, TAU)) * sf.len(18.0);
        let top_x = 520.0 + (b as f32) * 115.0 + hash_range(seed, s, 0, 1, -18.0, 18.0);
        let beam_w = sf.len(hash_range(seed, s, 0, 2, 28.0, 52.0));
        let p_top = sf.top_right_pt(top_x, -10.0) + Vec2::new(sway, 0.0);
        let dir = Vec2::new(-0.56, 0.83).normalized();
        let perp = Vec2::new(-dir.y, dir.x);
        let reach = sf.len(420.0);
        let p_bot = p_top + dir * reach;
        let pulse = 0.72 + 0.28 * organic_wave(t, 0.44 + b as f32 * 0.11, b as f32 * 1.7);
        let ba = ((sf.a(26) as f32) * pulse).round() as u8;
        if ba > 2 {
            let c_top = alpha_c(frost_white, ba);
            let c_mid = alpha_c(ice_cyan, (ba as f32 * 0.45) as u8);
            canvas.push_quad(
                p_top - perp * (beam_w * 0.45),
                c_top,
                p_top + perp * (beam_w * 0.45),
                c_top,
                p_bot + perp * beam_w,
                Color32::TRANSPARENT,
                p_bot - perp * beam_w,
                Color32::TRANSPARENT,
            );
            canvas.push_thick_segment_gradient(p_top, c_mid, p_bot, Color32::TRANSPARENT, sf.len(2.2).max(0.8), 0.5);
        }
    }

    // 3. Faceted Crystalline Ice-Shelf Cluster anchored firmly to bottom-right corner
    let crystal_specs: [(f32, f32, f32, f32); 5] = [
        (540.0, 128.0, 34.0, -0.16),
        (602.0, 194.0, 42.0, -0.08),
        (666.0, 258.0, 48.0, -0.03),
        (722.0, 212.0, 42.0, 0.08),
        (764.0, 168.0, 36.0, 0.14),
    ];
    for (idx, &(bx, h_base, w_base, lean_base)) in crystal_specs.iter().enumerate() {
        let s = 2120 + idx as u64;
        let h = h_base * hash_range(seed, s, 0, 0, 0.88, 1.14);
        let w = w_base * hash_range(seed, s, 0, 1, 0.90, 1.12);
        let lean = lean_base + hash_range(seed, s, 0, 2, -0.05, 0.05);
        let shimmer = 0.72 + 0.28 * organic_wave(t, 0.48 + idx as f32 * 0.09, idx as f32 * 1.4);

        let base_c = sf.bot_right_pt(bx, 586.0);
        let base_l = sf.bot_right_pt(bx - w, 586.0);
        let base_r = sf.bot_right_pt(bx + w, 586.0);
        let mid_l = sf.bot_right_pt(bx - w * 0.62 + h * lean * 0.6, 586.0 - h * 0.62);
        let mid_r = sf.bot_right_pt(bx + w * 0.52 + h * lean * 0.6, 586.0 - h * 0.68);
        let tip = sf.bot_right_pt(bx + h * lean, 586.0 - h);

        let shadow_a = ((sf.a(66) as f32) * shimmer).round() as u8;
        let lit_a = ((sf.a(96) as f32) * shimmer).round() as u8;
        let edge_a = ((sf.a(168) as f32) * shimmer).round() as u8;

        // Shadowed left glacial facet
        canvas.push_quad(
            tip,
            alpha_c(prism_teal, lit_a),
            mid_l,
            alpha_c(deep_glacier, shadow_a),
            base_l,
            alpha_c(deep_glacier, shadow_a / 2),
            base_c,
            alpha_c(deep_glacier, shadow_a),
        );
        // Sunlit right crystalline facet
        canvas.push_quad(
            tip,
            alpha_c(frost_white, lit_a),
            base_c,
            alpha_c(prism_teal, shadow_a),
            base_r,
            alpha_c(deep_glacier, shadow_a / 2),
            mid_r,
            alpha_c(ice_cyan, lit_a),
        );
        // Razor-crisp cyan-white specular facet edges
        canvas.push_thick_segment_gradient(
            tip,
            alpha_c(frost_white, edge_a),
            base_c,
            Color32::TRANSPARENT,
            sf.len(1.6).max(0.75),
            0.5,
        );
        canvas.push_thick_segment_gradient(
            tip,
            alpha_c(frost_white, (edge_a as f32 * 0.85) as u8),
            mid_r,
            alpha_c(ice_cyan, edge_a / 3),
            sf.len(1.2).max(0.6),
            0.5,
        );
    }

    // 4. Branching Frost Fern Rime Needles anchored firmly to top-right corner
    let fern_anchors: [(f32, f32, f32, f32); 3] = [
        (784.0, 26.0, 622.0, 92.0),
        (784.0, 64.0, 656.0, 154.0),
        (742.0, -4.0, 616.0, 56.0),
    ];
    for (idx, &(x0, y0, x2, y2)) in fern_anchors.iter().enumerate() {
        let s = 2132 + idx as u64;
        let shimmer = 0.72 + 0.28 * organic_wave(t, 0.55 + idx as f32 * 0.13, idx as f32 * 2.1);
        let p0 = sf.top_right_pt(x0, y0);
        let p2 = sf.top_right_pt(x2 + hash_range(seed, s, 0, 0, -12.0, 12.0), y2 + hash_range(seed, s, 0, 1, -8.0, 8.0));
        let p1 = Pos2::new((p0.x + p2.x) * 0.5, (p0.y + p2.y) * 0.5 + sf.len(14.0));
        let fa = ((sf.a(144) as f32) * shimmer).round() as u8;
        canvas.push_bezier_ribbon(
            p0,
            p1,
            p2,
            sf.len(2.6).max(1.0),
            sf.len(0.7).max(0.45),
            alpha_c(frost_white, fa),
            alpha_c(ice_cyan, fa / 3),
            6,
        );
        // Rime fern side-needles growing out of the main crystal spine
        for k in 1..=3 {
            let kt = k as f32 * 0.24;
            let joint = quad_bezier(p0, p1, p2, kt);
            let tan = quad_bezier_tangent(p0, p1, p2, kt);
            let base_ang = tan.y.atan2(tan.x);
            let n_len = sf.len(26.0 - k as f32 * 4.5);
            for sign in [-1.0_f32, 1.0_f32] {
                let na = base_ang + sign * 0.72;
                let tip = joint + Vec2::new(na.cos(), na.sin()) * n_len;
                canvas.push_thick_segment_gradient(
                    joint,
                    alpha_c(frost_white, (fa as f32 * 0.8) as u8),
                    tip,
                    Color32::TRANSPARENT,
                    sf.len(1.1).max(0.55),
                    0.4,
                );
            }
        }
    }

    // 5. True 6-Point Branched Geometric Snowflakes (14 drifting epoch_life flakes + 10 frost glints)
    for i in 0..14u64 {
        let s = 2150 + i;
        let rate = hash_range(seed, s, 0, 0, 0.055, 0.135);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.04, 1.04);
        let wind = hash_range(seed, s, epoch, 3, -0.16, -0.05);
        let sway = organic_wave(t + i as f32 * 0.65, 0.85, hash_range(seed, s, epoch, 4, 0.0, TAU)) * 0.024;
        let u = start_u + wind * life + sway;
        let v = -0.06 + life * 1.14;
        let p = sf.uv(u, v);

        let fade = (life * 6.0).min(1.0) * ((1.0 - life) * 5.0).min(1.0);
        let is_hero = i < 6;
        let rad = sf.len(if is_hero {
            hash_range(seed, s, epoch, 5, 7.2, 11.8)
        } else {
            hash_range(seed, s, epoch, 5, 3.6, 5.8)
        });
        let a = ((sf.a(if is_hero { 182 } else { 132 }) as f32) * fade).round() as u8;
        let rot = life * hash_range(seed, s, epoch, 6, 1.4, 3.2) + hash_range(seed, s, epoch, 7, 0.0, TAU);
        let col = if i % 3 == 0 { frost_white } else { ice_cyan };
        art_b_draw_snowflake(
            canvas,
            p,
            rad,
            rot,
            sf.len(if is_hero { 1.15 } else { 0.85 }),
            col,
            ice_cyan,
            a,
            is_hero,
        );
    }

    // Crisp diamond frost dust glints
    for i in 0..10u64 {
        let s = 2180 + i;
        let rate = hash_range(seed, s, 0, 0, 0.08, 0.19);
        let (epoch, life) = epoch_life(t, rate, hash_unit(seed, s, 0, 1));
        let u = hash_range(seed, s, epoch, 2, 0.05, 0.96) - life * 0.09;
        let v = -0.04 + life * 1.08;
        let p = sf.uv(u, v);
        let fade = (life * 5.5).min(1.0) * ((1.0 - life) * 5.0).min(1.0);
        let tw = 0.45 + 0.55 * (0.5 + 0.5 * organic_wave(t, 2.2, i as f32 * 1.3));
        let a = ((sf.a(148) as f32) * fade * tw).round() as u8;
        let d = sf.len(hash_range(seed, s, epoch, 3, 1.8, 3.2)).max(1.0);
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
// 14. VolcanicMagma - Grounded Basalt Caldera Terrain & Molten Rock Fissures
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

    let magma_red = Color32::from_rgb(218, 52, 20);
    let lava_orange = Color32::from_rgb(255, 134, 42);
    let core_gold = Color32::from_rgb(255, 224, 118);
    let basalt_far = Color32::from_rgb(32, 20, 20);
    let basalt_dark = Color32::from_rgb(17, 11, 12);
    let basalt_bevel = Color32::from_rgb(76, 36, 24);

    // 1. Dark smoky volcanic atmosphere wash + smooth horizontal caldera glow (zero round spotlight balls!)
    let heat_pulse = 0.80 + 0.20 * organic_wave(t, 0.52, hash_range(seed, 2200, 0, 0, 0.0, TAU));
    let caldera_top_y = sf.cover_pt(390.0, 270.0, 1.0).y.clamp(rect.top(), rect.bottom());
    let caldera_mid_y = sf.cover_pt(390.0, 415.0, 1.0).y.clamp(caldera_top_y, rect.bottom());
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(rect.left_top(), Pos2::new(rect.right(), caldera_top_y)),
        alpha_c(Color32::from_rgb(16, 10, 11), sf.a(54)),
        alpha_c(Color32::from_rgb(38, 15, 12), sf.a(44)),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), caldera_top_y), Pos2::new(rect.right(), caldera_mid_y)),
        alpha_c(Color32::from_rgb(38, 15, 12), sf.a(44)),
        alpha_c(magma_red, ((sf.a(86) as f32) * heat_pulse).round() as u8),
    );
    canvas.push_vertical_gradient_rect(
        Rect::from_min_max(Pos2::new(rect.left(), caldera_mid_y), rect.right_bottom()),
        alpha_c(lava_orange, ((sf.a(72) as f32) * heat_pulse).round() as u8),
        alpha_c(magma_red, ((sf.a(48) as f32) * heat_pulse).round() as u8),
    );

    // 2. GROUNDED Dark-Basalt Rocky Caldera Ridge anchored firmly to the lower ~38%
    let rim_base: [(f32, f32); 10] = [
        (0.0, 430.0),
        (88.0, 396.0),
        (178.0, 418.0),
        (276.0, 384.0),
        (372.0, 414.0),
        (468.0, 372.0),
        (562.0, 404.0),
        (654.0, 366.0),
        (728.0, 392.0),
        (780.0, 382.0),
    ];
    let mut rim_pts = [Pos2::ZERO; 10];
    for i in 0..10 {
        let j = if i == 0 || i == 9 {
            0.0
        } else {
            hash_range(seed, 2210 + i as u64, 0, 0, -14.0, 14.0)
        };
        rim_pts[i] = sf.cover_pt(rim_base[i].0, rim_base[i].1 + j, 1.0);
    }
    let far_col = alpha_c(basalt_far, sf.a(236));
    let rim_glow_col = alpha_c(lava_orange, ((sf.a(72) as f32) * heat_pulse).round() as u8);
    for i in 0..9 {
        let b0 = Pos2::new(rim_pts[i].x, rect.bottom() + 2.0);
        let b1 = Pos2::new(rim_pts[i + 1].x, rect.bottom() + 2.0);
        canvas.push_convex_poly_solid(&[rim_pts[i], rim_pts[i + 1], b1, b0], far_col);
        canvas.push_thick_segment(rim_pts[i], rim_pts[i + 1], sf.clen(1.5).max(0.75), rim_glow_col);
    }

    // 3. Foreground Fractured Obsidian Basalt Plates (creating rocky seams for molten fissures)
    let plate_bounds: [(f32, f32, f32, f32); 6] = [
        (0.0, 128.0, 456.0, 442.0),
        (134.0, 266.0, 446.0, 464.0),
        (274.0, 412.0, 452.0, 434.0),
        (420.0, 548.0, 438.0, 462.0),
        (558.0, 676.0, 448.0, 424.0),
        (686.0, 780.0, 432.0, 444.0),
    ];
    let plate_col = alpha_c(basalt_dark, sf.a(248));
    let bevel_col = alpha_c(basalt_bevel, sf.a(128));
    for (idx, &(x0, x1, y0, y1)) in plate_bounds.iter().enumerate() {
        let s = 2225 + idx as u64;
        let ym = (y0 + y1) * 0.5 + hash_range(seed, s, 0, 0, -14.0, 8.0);
        let xm = (x0 + x1) * 0.5 + hash_range(seed, s, 0, 1, -14.0, 14.0);
        let p_tl = sf.cover_pt(x0, y0, 1.0);
        let p_tm = sf.cover_pt(xm, ym, 1.0);
        let p_tr = sf.cover_pt(x1, y1, 1.0);
        let p_br = Pos2::new(p_tr.x, rect.bottom() + 2.0);
        let p_bl = Pos2::new(p_tl.x, rect.bottom() + 2.0);
        canvas.push_convex_poly_solid(&[p_tl, p_tm, p_tr, p_br, p_bl], plate_col);
        canvas.push_thick_segment(p_tl, p_tm, sf.clen(1.3).max(0.7), bevel_col);
        canvas.push_thick_segment(p_tm, p_tr, sf.clen(1.3).max(0.7), bevel_col);
    }

    // 4. Glowing Molten Magma Fissures Nestled STRICTLY INSIDE the Basalt Rock Seams
    let seam_roots: [(f32, f32); 5] = [
        (131.0, 452.0),
        (270.0, 456.0),
        (416.0, 442.0),
        (553.0, 450.0),
        (681.0, 432.0),
    ];
    for (f_idx, &(rx, ry_top)) in seam_roots.iter().enumerate() {
        let s = 2240 + f_idx as u64;
        let vein_pulse = 0.68
            + 0.32 * organic_wave(t, 0.72 + f_idx as f32 * 0.13, hash_range(seed, s, 0, 0, 0.0, TAU));
        let steps = 5usize;
        let mut pts_outer = Vec::with_capacity(steps + 1);
        let mut pts_mid = Vec::with_capacity(steps + 1);
        let mut pts_core = Vec::with_capacity(steps + 1);

        let mut cur_x = rx;
        let slant = if f_idx % 2 == 0 { 16.0_f32 } else { -18.0_f32 };
        let y_bot = 584.0_f32;
        for k in 0..=steps {
            let frac = k as f32 / steps as f32; // 0 = top of rock seam, 1 = deep bottom base
            let cur_y = ry_top + (y_bot - ry_top) * frac;
            if k > 0 {
                cur_x += slant * 0.45 + hash_range(seed, s, 0, 10 + k as u64, -19.0, 19.0);
            }
            let pos = sf.cover_pt(cur_x, cur_y, 1.0);
            let width_grow = 0.42 + 0.72 * frac;
            let oa = ((sf.a(118) as f32) * vein_pulse * (0.55 + 0.45 * frac)).round() as u8;
            let ma = ((sf.a(188) as f32) * vein_pulse * (0.60 + 0.40 * frac)).round() as u8;
            let ca = ((sf.a(236) as f32) * vein_pulse * (0.65 + 0.35 * frac)).round() as u8;
            pts_outer.push((pos, sf.clen(9.5 * width_grow).max(2.6), alpha_c(magma_red, oa)));
            pts_mid.push((pos, sf.clen(4.4 * width_grow).max(1.3), alpha_c(lava_orange, ma)));
            pts_core.push((pos, sf.clen(1.7 * width_grow).max(0.65), alpha_c(core_gold, ca)));
        }
        canvas.push_tapered_polyline(&pts_outer);
        canvas.push_tapered_polyline(&pts_mid);
        canvas.push_tapered_polyline(&pts_core);
        // Organic diagonal magma branch splitting off mid-fissure across the basalt plate
        if pts_mid.len() >= 4 {
            let b_root = pts_mid[2].0;
            let b_dir = if f_idx % 2 == 0 { -1.0_f32 } else { 1.0_f32 };
            let b_mid = b_root + Vec2::new(sf.clen(b_dir * 26.0), sf.clen(20.0));
            let b_tip = b_mid + Vec2::new(sf.clen(b_dir * 24.0), sf.clen(14.0));
            let ba = ((sf.a(148) as f32) * vein_pulse).round() as u8;
            canvas.push_tapered_polyline(&[
                (b_root, sf.clen(3.6).max(1.1), alpha_c(lava_orange, ba)),
                (b_mid, sf.clen(2.0).max(0.75), alpha_c(lava_orange, (ba as f32 * 0.65) as u8)),
                (b_tip, sf.clen(0.7).max(0.45), Color32::TRANSPARENT),
            ]);
            canvas.push_tapered_polyline(&[
                (b_root, sf.clen(1.3).max(0.55), alpha_c(core_gold, ba)),
                (b_mid, sf.clen(0.8).max(0.45), alpha_c(core_gold, (ba as f32 * 0.55) as u8)),
                (b_tip, sf.clen(0.4), Color32::TRANSPARENT),
            ]);
        }
    }

    // 5. Buoyant Rising Glowing Ash Embers & Sparks (22 epoch_life particles)
    for i in 0..22u64 {
        let s = 2260 + i;
        let rate = hash_range(seed, s, 0, 0, 0.12, 0.30);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_x = hash_range(seed, s, epoch, 2, 60.0, 745.0);
        let start_y = hash_range(seed, s, epoch, 3, 455.0, 565.0);
        let rise = hash_range(seed, s, epoch, 4, 250.0, 480.0);
        let curl = organic_wave(t + i as f32 * 0.45, 1.35, hash_range(seed, s, epoch, 5, 0.0, TAU))
            * sf.len(26.0);
        let head = sf.cover_pt(start_x, start_y - life * rise, 1.0) + Vec2::new(curl * life, 0.0);
        let tail = head + Vec2::new(-curl * 0.14, sf.len(11.0));

        let fade = (life * 7.0).min(1.0) * ((1.0 - life) * 3.2).min(1.0);
        let a = ((sf.a(192) as f32) * fade).round() as u8;
        if a <= 3 {
            continue;
        }
        let col = if life < 0.38 {
            core_gold
        } else if life < 0.72 {
            lava_orange
        } else {
            magma_red
        };
        canvas.push_thick_segment_gradient(
            tail,
            Color32::TRANSPARENT,
            head,
            alpha_c(col, a),
            0.45,
            sf.len(1.8).max(0.8),
        );
        canvas.push_radial_glow(head, sf.len(5.2).max(2.2), lava_orange, ((a as f32) * 0.42) as u8, 8);
    }
}

// ============================================================================
// 15. EmeraldMatrix - Refined Multi-Depth CRT Digital Rain & Segmented Glyphs
// ============================================================================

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

    let phosphor_head = Color32::from_rgb(206, 255, 224);
    let matrix_bright = Color32::from_rgb(64, 244, 136);
    let matrix_mid = Color32::from_rgb(32, 182, 94);
    let matrix_deep = Color32::from_rgb(16, 98, 52);

    // 1. Deep CRT phosphor-black atmosphere + subtle phosphor bloom
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(Color32::from_rgb(6, 15, 10), sf.a(54)),
        alpha_c(Color32::from_rgb(10, 26, 16), sf.a(46)),
    );
    let hum = 0.84 + 0.16 * organic_wave(t, 0.55, hash_range(seed, 2300, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(
        sf.right_pt(615.0, 215.0),
        sf.len(190.0),
        matrix_deep,
        ((sf.a(52) as f32) * hum).round() as u8,
        14,
    );
    canvas.push_radial_glow(
        sf.right_pt(495.0, 425.0),
        sf.len(150.0),
        matrix_mid,
        ((sf.a(26) as f32) * hum).round() as u8,
        12,
    );

    // 2. Whisper-subtle horizontal CRT scanlines
    let scan_count = 18usize;
    let scan_col = alpha_c(Color32::from_rgb(36, 132, 74), sf.a(14));
    for i in 0..scan_count {
        let y = rect.top() + rect.height() * ((i as f32 + 0.5) / scan_count as f32);
        canvas.push_rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), y), Pos2::new(rect.right(), y + 1.0)),
            scan_col,
        );
    }

    // 3. 22 Depth-Layered Digital Rain Columns (far, mid, near) with segmented glyph ticks
    // Smooth continuous epoch_life velocity and silky exponential tail decay - zero 7Hz strobe!
    let col_count = 22usize;
    for i in 0..col_count {
        let s = 2320 + i as u64;
        let depth = i % 3; // 0=far, 1=mid, 2=near
        let (speed_lo, speed_hi, cell_canon, depth_alpha) = match depth {
            0 => (0.12_f32, 0.21_f32, 11.5_f32, 0.52_f32),
            1 => (0.19, 0.31, 14.5, 0.78),
            _ => (0.27, 0.42, 18.0, 1.0),
        };
        let rate = hash_range(seed, s, 0, 0, speed_lo, speed_hi);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        // Evenly distributed lanes with seeded epoch jitter (no PreviewCard/Window fork!)
        let base_u = (i as f32 + 0.5) / (col_count as f32);
        let lane_u = (base_u + hash_range(seed, s, epoch, 2, -0.022, 0.022)).clamp(0.03, 0.97);
        let x = sf.uv(lane_u, 0.0).x;

        let cell_h = sf.len(cell_canon).max(4.5);
        let cell_w = (cell_h * 0.56).max(2.6);
        let stroke = (cell_h * 0.14).clamp(0.65, 2.0);
        let step_y = cell_h * 1.28;
        let head_y = rect.top() - cell_h + life * (rect.height() + step_y * 8.5);
        let end_fade = ((1.0 - life) * 5.0).min(1.0);
        let trail_cells: usize = if depth == 2 { 8 } else { 7 };

        for k in 0..trail_cells {
            let cy = head_y - (k as f32) * step_y;
            if cy < rect.top() - cell_h || cy > rect.bottom() + cell_h {
                continue;
            }
            // Smooth exponential phosphor decay along tail + whisper-gentle breathing
            let decay = (-0.34 * (k as f32)).exp();
            let breathe = 0.88 + 0.12 * organic_wave(t, 0.9 + (k as f32) * 0.15, (s + k as u64) as f32);
            let base_a: u8 = if k == 0 { 224 } else { 154 };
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
            let hw = cell_w * 0.5;
            let hh = cell_h * 0.44;

            // Deterministically pick a crisp segmented digital glyph silhouette (2-3 micro-strokes)
            let glyph_id = hash_u64(seed, s, epoch, 30 + k as u64) % 6;
            match glyph_id {
                0 => {
                    // Katakana-like top bar + right vertical hook
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw, p.y - hh), Pos2::new(p.x + hw, p.y - hh + stroke)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x + hw - stroke, p.y - hh), Pos2::new(p.x + hw, p.y + hh)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw * 0.4, p.y), Pos2::new(p.x + hw * 0.5, p.y + stroke)),
                        c_draw,
                    );
                }
                1 => {
                    // Split parallel vertical rails + center cross-tick
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw, p.y - hh), Pos2::new(p.x - hw + stroke, p.y + hh * 0.6)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x + hw - stroke, p.y - hh * 0.5), Pos2::new(p.x + hw, p.y + hh)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw * 0.5, p.y - stroke * 0.5), Pos2::new(p.x + hw * 0.5, p.y + stroke * 0.5)),
                        c_draw,
                    );
                }
                2 => {
                    // Stacked asymmetric horizontal data bars
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw, p.y - hh), Pos2::new(p.x + hw * 0.8, p.y - hh + stroke)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw * 0.3, p.y - stroke * 0.5), Pos2::new(p.x + hw, p.y + stroke * 0.5)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw * 0.7, p.y + hh - stroke), Pos2::new(p.x + hw * 0.4, p.y + hh)),
                        c_draw,
                    );
                }
                3 => {
                    // Central spine + upper-left & lower-right ticks
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - stroke * 0.5, p.y - hh), Pos2::new(p.x + stroke * 0.5, p.y + hh)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw, p.y - hh * 0.55), Pos2::new(p.x, p.y - hh * 0.55 + stroke)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x, p.y + hh * 0.35), Pos2::new(p.x + hw, p.y + hh * 0.35 + stroke)),
                        c_draw,
                    );
                }
                4 => {
                    // Bracket frame left + bottom bar
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw, p.y - hh), Pos2::new(p.x - hw + stroke, p.y + hh)),
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw, p.y + hh - stroke), Pos2::new(p.x + hw, p.y + hh)),
                        c_draw,
                    );
                }
                _ => {
                    // Diagonal slash micro-glyph + accent dot
                    canvas.push_thick_segment(
                        Pos2::new(p.x + hw * 0.75, p.y - hh),
                        Pos2::new(p.x - hw * 0.75, p.y + hh),
                        stroke,
                        c_draw,
                    );
                    canvas.push_rect_filled(
                        Rect::from_min_max(Pos2::new(p.x - hw, p.y - hh), Pos2::new(p.x - hw + stroke * 1.4, p.y - hh + stroke * 1.4)),
                        c_draw,
                    );
                }
            }

            if k == 0 {
                canvas.push_radial_glow(p, cell_w * 2.2, matrix_bright, ((a as f32) * 0.36) as u8, 8);
            }
        }
    }
}

// ============================================================================
// 16. StormfrontLightning - Cumulonimbus Thunderheads, Rain & Branching Bolts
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

    let cloud_deep = Color32::from_rgb(24, 30, 50);
    let cloud_mid = Color32::from_rgb(44, 54, 88);
    let cloud_silver = Color32::from_rgb(138, 154, 214);
    let arc_blue = Color32::from_rgb(132, 198, 255);
    let arc_ice = Color32::from_rgb(196, 232, 255);
    let bolt_white = Color32::from_rgb(246, 251, 255);

    // 1. Live multi-channel storm cadence (identical across PreviewCard & WindowAmbient - zero frozen preview!)
    let mut bolt_flash_max = 0.0_f32;
    let mut bolts: [(u64, u64, f32); 3] = [(0, 0, 0.0); 3];
    for b in 0..3usize {
        let s = 2420 + b as u64;
        let rate = match b {
            0 => 0.34,
            1 => 0.27,
            _ => 0.21,
        };
        let phase = (hash_unit(seed, s, 0, 0) + (b as f32) * 0.33).fract();
        let (epoch, life) = epoch_life(t, rate, phase);
        // Natural double-stroke flash with luminous ionized afterglow
        let flash = if (0.02..=0.58).contains(&life) {
            let local = (life - 0.02) / 0.56;
            let primary = (1.0 - (local * 1.85).min(1.0)).powf(1.25);
            let restrike = if local > 0.26 && local < 0.88 {
                let r = (local - 0.26) / 0.62;
                (1.0 - r).powf(1.55) * 0.85
            } else {
                0.0
            };
            primary.max(restrike)
        } else {
            0.0
        };
        bolts[b] = (s, epoch, flash);
        bolt_flash_max = bolt_flash_max.max(flash);
    }

    // Distant sheet-lightning pulse illuminating the thunderheads between direct strikes
    let (sh_ep, sh_life) = epoch_life(t, 0.44, hash_unit(seed, 2418, 0, 0));
    let sheet_flash = if sh_life < 0.38 {
        let q = sh_life / 0.38;
        (q * std::f32::consts::PI).sin().powf(1.5) * hash_range(seed, 2418, sh_ep, 1, 0.38, 0.78)
    } else {
        0.0
    };
    let sky_illum = bolt_flash_max.max(sheet_flash * 0.85);

    // 2. Brooding storm sky atmospheric wash
    canvas.push_vertical_gradient_rect(
        rect,
        alpha_c(
            lerp_color32(Color32::from_rgb(16, 22, 38), Color32::from_rgb(56, 76, 132), sky_illum * 0.48),
            sf.a(68),
        ),
        alpha_c(Color32::from_rgb(13, 17, 29), sf.a(46)),
    );

    // 3. Smooth Layered Cumulonimbus Thunderhead Cloud Decks (NO overlapping circle seams!)
    let cloud_drift = organic_wave(t, 0.16, hash_range(seed, 2400, 0, 0, 0.0, TAU)) * sf.clen(18.0);
    let top_y = rect.top() - 2.0;

    let draw_cloud_deck = |canvas: &mut RoundedClipCanvas,
                           profile: &[(f32, f32)],
                           drift_mult: f32,
                           top_col: Color32,
                           bot_col: Color32,
                           rim_col: Color32| {
        let mut pts = Vec::with_capacity(profile.len());
        for &(vx, vy) in profile {
            pts.push(sf.cover_pt(vx, vy, 0.0) + Vec2::new(cloud_drift * drift_mult, 0.0));
        }
        for i in 0..(pts.len() - 1) {
            let a = pts[i];
            let b = pts[i + 1];
            canvas.push_quad(
                Pos2::new(a.x, top_y),
                top_col,
                Pos2::new(b.x, top_y),
                top_col,
                b,
                bot_col,
                a,
                bot_col,
            );
            // Soft cloud-bottom atmospheric fade mist
            let mist_h = sf.clen(34.0);
            canvas.push_quad(
                a,
                rim_col,
                b,
                rim_col,
                Pos2::new(b.x, b.y + mist_h),
                Color32::TRANSPARENT,
                Pos2::new(a.x, a.y + mist_h),
                Color32::TRANSPARENT,
            );
        }
    };

    // Upper silver-lit anvil bank
    let upper_deck: &[(f32, f32)] = &[
        (-30.0, 122.0),
        (85.0, 142.0),
        (185.0, 108.0),
        (295.0, 136.0),
        (415.0, 102.0),
        (530.0, 144.0),
        (645.0, 112.0),
        (745.0, 138.0),
        (815.0, 118.0),
    ];
    draw_cloud_deck(
        canvas,
        upper_deck,
        0.55,
        alpha_c(lerp_color32(cloud_mid, cloud_silver, 0.20 + 0.45 * sky_illum), sf.a(148)),
        alpha_c(lerp_color32(cloud_mid, cloud_silver, 0.30 + 0.55 * sky_illum), sf.a((84.0 + 52.0 * sky_illum) as u8)),
        alpha_c(lerp_color32(cloud_mid, arc_blue, 0.20 + 0.55 * sky_illum), sf.a((46.0 + 48.0 * sky_illum) as u8)),
    );

    // Lower brooding dark-slate storm belly hanging softly across upper sky
    let lower_deck: &[(f32, f32)] = &[
        (-30.0, 86.0),
        (105.0, 104.0),
        (225.0, 74.0),
        (355.0, 108.0),
        (485.0, 82.0),
        (605.0, 116.0),
        (715.0, 84.0),
        (815.0, 96.0),
    ];
    draw_cloud_deck(
        canvas,
        lower_deck,
        1.0,
        alpha_c(cloud_deep, sf.a(228)),
        alpha_c(cloud_deep, sf.a(172)),
        alpha_c(lerp_color32(cloud_deep, arc_blue, sky_illum * 0.45), sf.a((58.0 + 42.0 * sky_illum) as u8)),
    );

    // 4. Organic Branching Forked Lightning Bolts (continuous mitered tapered polylines)
    for &(s, epoch, flash) in &bolts {
        if flash <= 0.03 {
            continue;
        }
        let start_x = hash_range(seed, s, epoch, 1, 455.0, 718.0);
        let start_y = hash_range(seed, s, epoch, 2, 72.0, 102.0);
        let end_y = hash_range(seed, s, epoch, 3, 450.0, 545.0);
        let steps = 7usize;

        let mut spine = [Pos2::ZERO; 8];
        let mut cur_x = start_x;
        for k in 0..=steps {
            let frac = k as f32 / steps as f32;
            if k > 0 {
                cur_x += hash_range(seed, s, epoch, 10 + k as u64, -34.0, 34.0);
            }
            let cur_y = start_y + (end_y - start_y) * frac;
            spine[k] = sf.right_pt(cur_x.clamp(350.0, 755.0), cur_y);
        }

        // Electric bloom at cloud emergence point
        canvas.push_radial_glow(
            spine[0],
            sf.len(96.0),
            arc_blue,
            ((sf.a(118) as f32) * flash).round() as u8,
            12,
        );

        let halo_a = ((sf.a(108) as f32) * flash).round() as u8;
        let sheath_a = ((sf.a(178) as f32) * flash).round() as u8;
        let core_a = ((sf.a(246) as f32) * flash).round() as u8;

        let mut halo_pts = Vec::with_capacity(steps + 1);
        let mut sheath_pts = Vec::with_capacity(steps + 1);
        let mut core_pts = Vec::with_capacity(steps + 1);
        for k in 0..=steps {
            let taper = 1.0 - (k as f32 / steps as f32) * 0.68;
            let p = spine[k];
            halo_pts.push((p, sf.len(9.2 * taper).max(2.2), alpha_c(arc_blue, halo_a)));
            sheath_pts.push((p, sf.len(4.0 * taper).max(1.1), alpha_c(arc_ice, sheath_a)));
            core_pts.push((p, sf.len(1.7 * taper).max(0.6), alpha_c(bolt_white, core_a)));
        }
        canvas.push_tapered_polyline(&halo_pts);
        canvas.push_tapered_polyline(&sheath_pts);
        canvas.push_tapered_polyline(&core_pts);

        // 2-3 thinner secondary forks branching organically off the main leader
        for &fork_idx in &[2usize, 4usize, 5usize] {
            if fork_idx == 5 && hash_unit(seed, s, epoch, 28) < 0.45 {
                continue;
            }
            let dir_x = if hash_unit(seed, s, epoch, 30 + fork_idx as u64) > 0.5 {
                1.0_f32
            } else {
                -1.0_f32
            };
            let f0 = spine[fork_idx];
            let f1 = f0
                + Vec2::new(
                    sf.len(dir_x * hash_range(seed, s, epoch, 40 + fork_idx as u64, 22.0, 44.0)),
                    sf.len(hash_range(seed, s, epoch, 50 + fork_idx as u64, 34.0, 58.0)),
                );
            let f2 = f1
                + Vec2::new(
                    sf.len(dir_x * hash_range(seed, s, epoch, 60 + fork_idx as u64, 18.0, 42.0)),
                    sf.len(hash_range(seed, s, epoch, 70 + fork_idx as u64, 32.0, 56.0)),
                );
            canvas.push_tapered_polyline(&[
                (f0, sf.len(3.8).max(1.1), alpha_c(arc_blue, (halo_a as f32 * 0.78) as u8)),
                (f1, sf.len(2.2).max(0.75), alpha_c(arc_blue, (halo_a as f32 * 0.52) as u8)),
                (f2, sf.len(0.8).max(0.45), Color32::TRANSPARENT),
            ]);
            canvas.push_tapered_polyline(&[
                (f0, sf.len(1.25).max(0.6), alpha_c(bolt_white, (core_a as f32 * 0.82) as u8)),
                (f1, sf.len(0.85).max(0.5), alpha_c(arc_ice, (core_a as f32 * 0.56) as u8)),
                (f2, sf.len(0.45), Color32::TRANSPARENT),
            ]);
        }
    }

    // 5. Consistent-Angle Wind-Driven Diagonal Storm Rain Streaks (true isotropic slant!)
    let rain_dir = Vec2::new(-0.24, 0.97).normalized();
    for i in 0..28u64 {
        let s = 2460 + i;
        let rate = hash_range(seed, s, 0, 0, 0.52, 1.08);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.04, 1.18);
        let origin = Pos2::new(sf.uv(start_u, 0.0).x, rect.top() - sf.len(36.0));
        let travel = (rect.height() + sf.len(84.0)) / rain_dir.y;
        let head = origin + rain_dir * (life * travel);
        let streak_len = sf.len(hash_range(seed, s, epoch, 3, 34.0, 62.0)).max(12.0);
        let tail = head - rain_dir * streak_len;

        let a = ((sf.a(66) as f32) * (0.65 + 0.55 * sky_illum)).round().clamp(0.0, 255.0) as u8;
        if a > 3 {
            canvas.push_thick_segment_gradient(
                tail,
                Color32::TRANSPARENT,
                head,
                alpha_c(arc_blue, a),
                0.45,
                sf.len(1.05).max(0.65),
            );
        }
    }
}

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

/// Builds the clipped procedural aesthetic backdrop mesh for a built-in `UiTheme` variant.
pub(crate) fn build_theme_backdrop_mesh(
    rect: Rect,
    rounding: Rounding,
    theme: UiTheme,
    mode: BackdropMode,
    time_secs: f64,
) -> Option<Mesh> {
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return None;
    }
    let mut canvas = RoundedClipCanvas::new(rect, rounding);
    let seed = default_seed_for_theme(theme);
    paint_builtin_to_canvas(&mut canvas, rect, theme, mode, time_secs, seed, 1.0);
    canvas.into_mesh()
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
    if let Some(mesh) = build_theme_backdrop_mesh(rect, rounding, theme, mode, time_secs) {
        painter.add(Shape::mesh(mesh));
    }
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
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return false;
    }
    let c = custom.sanitized();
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
        let mut canvas = RoundedClipCanvas::new(rect, rounding);
        paint_effect_style_to_canvas(
            &mut canvas,
            rect,
            mode,
            c.effect_style,
            time_secs,
            c.seed,
            c.effect_intensity,
        );
        canvas.finish(painter);
    }
    gif_animated || has_effect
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
        assert_eq!(themes.len(), 20);
        assert!(themes.contains(&UiTheme::JapaneseSakura));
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
            20,
            "All 20 themes must have visually distinct border + accent identities"
        );
    }

    #[test]
    fn test_all_twenty_effect_styles_render_cleanly_inside_rounded_bounds() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 96.0));
        let radius = 8.0_f32;
        let rounding = Rounding::same(radius);
        assert_eq!(ThemeEffectStyle::ALL.len(), 21);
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
}
