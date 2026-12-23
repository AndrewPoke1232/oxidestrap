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

    /// Smooth radial gradient glow fading seamlessly to `Color32::TRANSPARENT`
    /// with zero hard circle edges and exact rounded-corner clipping.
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
        let segs = segments.max(8);
        let c_core = alpha_c(rgb, center_alpha);
        let c_zero = Color32::TRANSPARENT;

        // Compact single-ring fan for small particle/blossom halos; 2-ring Gaussian-like curve for large sky blooms
        if segs <= 10 {
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * TAU;
                let a1 = ((i + 1) as f32 / segs as f32) * TAU;
                let o0 = center + Vec2::new(a0.cos(), a0.sin()) * radius;
                let o1 = center + Vec2::new(a1.cos(), a1.sin()) * radius;
                self.push_triangle(center, c_core, o0, c_zero, o1, c_zero);
            }
            return;
        }

        let c_r1 = alpha_c(rgb, ((center_alpha as f32) * 0.52).round() as u8);
        let c_r2 = alpha_c(rgb, ((center_alpha as f32) * 0.16).round() as u8);
        let r1 = radius * 0.35;
        let r2 = radius * 0.68;

        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * TAU;
            let d0 = Vec2::new(a0.cos(), a0.sin());
            let d1 = Vec2::new(a1.cos(), a1.sin());
            let p10 = center + d0 * r1;
            let p11 = center + d1 * r1;
            let p20 = center + d0 * r2;
            let p21 = center + d1 * r2;
            let o0 = center + d0 * radius;
            let o1 = center + d1 * radius;

            self.push_triangle(center, c_core, p10, c_r1, p11, c_r1);
            self.push_quad(p10, c_r1, p20, c_r2, p21, c_r2, p11, c_r1);
            self.push_quad(p20, c_r2, o0, c_zero, o1, c_zero, p21, c_r2);
        }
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

fn draw_tapered_branch(
    canvas: &mut RoundedClipCanvas,
    p0: Pos2,
    p1: Pos2,
    p2: Pos2,
    w_start: f32,
    w_end: f32,
    bark_color: Color32,
    highlight_color: Color32,
    steps: usize,
) {
    let n = steps.max(4);
    let mut prev = p0;
    let mut prev_w = w_start;
    for i in 1..=n {
        let t = (i as f32) / (n as f32);
        let cur = quad_bezier(p0, p1, p2, t);
        let cur_w = w_start + (w_end - w_start) * t;
        canvas.push_thick_segment_gradient(
            prev,
            bark_color,
            cur,
            bark_color,
            prev_w.max(0.8),
            cur_w.max(0.8),
        );
        if prev_w >= 2.2 {
            let off = Vec2::new(-prev_w * 0.18, -prev_w * 0.20);
            canvas.push_thick_segment_gradient(
                prev + off,
                highlight_color,
                cur + off,
                highlight_color,
                (prev_w * 0.30).max(0.7),
                (cur_w * 0.30).max(0.7),
            );
        }
        prev = cur;
        prev_w = cur_w;
    }
}

/// Paints a single authentic 5-petal Japanese cherry blossom with convex notched petal lobes
/// and a warm golden stamen cluster, strictly clipped inside the rounded canvas.
fn draw_sakura_blossom(
    canvas: &mut RoundedClipCanvas,
    center: Pos2,
    radius: f32,
    rotation: f32,
    petal_outer: Color32,
    petal_inner: Color32,
    stamen_color: Color32,
    halo_alpha: u8,
) {
    if radius < 1.8 {
        return;
    }
    if halo_alpha > 0 {
        canvas.push_radial_glow(center, radius * 1.85, petal_outer, halo_alpha, 10);
    }

    for i in 0..5 {
        let base_angle = rotation + (i as f32) * (TAU / 5.0);
        for &splay in &[-0.20_f32, 0.20_f32] {
            let a = base_angle + splay;
            let dir = Vec2::new(a.cos(), a.sin());
            let perp = Vec2::new(-dir.y, dir.x);
            let pts = [
                center + dir * (radius * 0.14),
                center + dir * (radius * 0.48) + perp * (radius * 0.27),
                center + dir * (radius * 0.88) + perp * (radius * 0.21),
                center + dir * (radius * 1.04),
                center + dir * (radius * 0.84) - perp * (radius * 0.18),
                center + dir * (radius * 0.44) - perp * (radius * 0.20),
            ];
            canvas.push_convex_poly_solid(&pts, petal_outer);
        }
    }

    canvas.push_circle_filled(center, radius * 0.27, petal_inner, 8);
    for i in 0..5 {
        let a = rotation + (i as f32) * (TAU / 5.0) + 0.31;
        let dot = center + Vec2::new(a.cos(), a.sin()) * (radius * 0.32);
        canvas.push_circle_filled(dot, (radius * 0.085).max(0.75), stamen_color, 6);
    }
}

fn draw_drifting_petal(
    canvas: &mut RoundedClipCanvas,
    center: Pos2,
    len: f32,
    angle: f32,
    fill: Color32,
    highlight: Color32,
) {
    let dir = Vec2::new(angle.cos(), angle.sin());
    let perp = Vec2::new(-dir.y, dir.x);
    let w = len * 0.46;
    let pts = [
        center - dir * (len * 0.50),
        center - dir * (len * 0.10) + perp * (w * 0.85),
        center + dir * (len * 0.38) + perp * (w * 0.55),
        center + dir * (len * 0.55),
        center + dir * (len * 0.34) - perp * (w * 0.55),
        center - dir * (len * 0.12) - perp * (w * 0.80),
    ];
    canvas.push_convex_poly_solid(&pts, fill);
    canvas.push_circle_filled(center + dir * (len * 0.12), (len * 0.14).max(0.6), highlight, 6);
}

fn sakura_blossom_colors(tint: u8, outer_a: u8, inner_a: u8) -> (Color32, Color32, Color32) {
    let outer = match tint {
        0 => Color32::from_rgba_unmultiplied(255, 182, 212, outer_a),
        1 => Color32::from_rgba_unmultiplied(255, 220, 234, outer_a),
        _ => Color32::from_rgba_unmultiplied(245, 138, 184, outer_a),
    };
    let inner = Color32::from_rgba_unmultiplied(226, 94, 146, inner_a);
    let stamen = Color32::from_rgba_unmultiplied(255, 230, 158, inner_a);
    (outer, inner, stamen)
}

fn paint_japanese_sakura_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let w = rect.width();
    let h = rect.height();
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && h < 170.0;
    let mult = intensity_mult.clamp(0.0, 1.8);

    // Organic Kyoto evening breeze gust (incommensurate irrational harmonics never repeat)
    let gust_envelope = 0.65 + 0.35 * organic_wave(t, 0.21, hash_range(seed, 1, 0, 0, 0.0, TAU));
    let sway = organic_wave(t, 0.68, 0.4) * gust_envelope;
    let sway_u = sway * 0.010;
    let sway_v = organic_wave(t, 0.51, 1.9) * 0.006 * gust_envelope;

    // 1. Feathered twilight sakura moon & dusk glow (zero hard halo circles!)
    let moon_center = if compact {
        norm_pos(rect, 0.89, 0.44)
    } else if is_preview {
        norm_pos(rect, 0.85, 0.30)
    } else {
        norm_pos(rect, 0.87, 0.34)
    };
    let moon_r = (w.min(h)
        * if is_preview {
            0.22
        } else if compact {
            0.22
        } else {
            0.092
        })
    .clamp(10.0, 56.0);
    let glow_pink = Color32::from_rgb(236, 128, 174);
    let moon_ivory = Color32::from_rgb(255, 224, 236);
    let moon_pulse = 1.0 + 0.06 * (t * 0.65).sin();

    canvas.push_radial_glow(
        moon_center,
        moon_r * 3.4 * moon_pulse,
        glow_pink,
        if is_preview { 42 } else { 20 },
        20,
    );
    canvas.push_radial_glow(
        moon_center,
        moon_r * 1.45,
        moon_ivory,
        if is_preview { 64 } else { 28 },
        18,
    );
    canvas.push_circle_filled(
        moon_center,
        moon_r * 0.78,
        alpha_c(moon_ivory, if is_preview { 58 } else { 22 }),
        20,
    );

    // Subtle twilight plum-rose horizon warmth (feathered to 0 alpha!)
    canvas.push_radial_glow(
        norm_pos(rect, 0.94, 0.96),
        w.min(h) * 0.50,
        Color32::from_rgb(176, 68, 118),
        if is_preview { 32 } else { 18 },
        18,
    );

    // 2. Sculpted organic Japanese Sakura Tree branches
    let bark_dark = Color32::from_rgba_unmultiplied(
        56,
        28,
        44,
        if is_preview { 232 } else { 168 },
    );
    let bark_hi = Color32::from_rgba_unmultiplied(
        118,
        66,
        92,
        if is_preview { 150 } else { 88 },
    );
    let scale_w = (w.min(h) / 520.0).clamp(0.45, 1.35);

    if compact {
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.99, 0.90),
            norm_pos(rect, 0.90, 0.56),
            norm_pos(rect, 0.77 + sway_u, 0.34 + sway_v),
            5.2 * scale_w,
            1.2 * scale_w,
            bark_dark,
            bark_hi,
            9,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.92, 0.64),
            norm_pos(rect, 0.85, 0.70),
            norm_pos(rect, 0.79 + sway_u * 0.7, 0.78 + sway_v * 0.7),
            2.8 * scale_w,
            0.9 * scale_w,
            bark_dark,
            bark_hi,
            6,
        );

        let compact_blossoms: &[(f32, f32, f32, f32, u8)] = &[
            (0.77, 0.35, 6.8, 0.2, 0),
            (0.83, 0.42, 8.0, 0.9, 1),
            (0.89, 0.50, 7.2, 1.5, 2),
            (0.95, 0.54, 6.4, 2.2, 0),
            (0.80, 0.77, 6.2, 0.6, 1),
            (0.86, 0.68, 7.0, 1.9, 2),
            (0.94, 0.80, 6.0, 2.7, 0),
        ];
        for &(u, v, r, rot, tint) in compact_blossoms {
            let weight = (1.0 - u).clamp(0.0, 0.4) * 2.5;
            let (outer, inner, stamen) = sakura_blossom_colors(tint, 44, 66);
            draw_sakura_blossom(
                canvas,
                norm_pos(rect, u + sway_u * weight, v + sway_v * weight),
                r,
                rot + sway * 0.06,
                outer,
                inner,
                stamen,
                14,
            );
        }
    } else if is_preview {
        let trunk_w = (9.2 * scale_w).clamp(4.4, 9.5);
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.95, 1.00),
            norm_pos(rect, 0.91, 0.68),
            norm_pos(rect, 0.84 + sway_u * 0.4, 0.34 + sway_v * 0.4),
            trunk_w,
            trunk_w * 0.34,
            bark_dark,
            bark_hi,
            10,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.87, 0.48),
            norm_pos(rect, 0.74 + sway_u * 0.6, 0.28 + sway_v * 0.6),
            norm_pos(rect, 0.57 + sway_u * 1.2, 0.36 + sway_v * 1.2),
            trunk_w * 0.56,
            1.1,
            bark_dark,
            bark_hi,
            10,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.85, 0.38),
            norm_pos(rect, 0.77 + sway_u * 0.6, 0.16 + sway_v * 0.6),
            norm_pos(rect, 0.64 + sway_u * 1.0, 0.14 + sway_v * 1.0),
            trunk_w * 0.38,
            0.9,
            bark_dark,
            bark_hi,
            8,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.92, 0.72),
            norm_pos(rect, 0.82 + sway_u * 0.4, 0.62 + sway_v * 0.4),
            norm_pos(rect, 0.71 + sway_u * 0.8, 0.70 + sway_v * 0.8),
            trunk_w * 0.40,
            1.0,
            bark_dark,
            bark_hi,
            8,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.88, 0.42),
            norm_pos(rect, 0.93, 0.28),
            norm_pos(rect, 0.97 + sway_u * 0.5, 0.18 + sway_v * 0.5),
            trunk_w * 0.26,
            0.9,
            bark_dark,
            bark_hi,
            6,
        );

        let base_r = (w.min(h) * 0.088).clamp(4.6, 12.2);
        let preview_blossoms: &[(f32, f32, f32, f32, u8)] = &[
            (0.57, 0.36, 0.90, 0.20, 0),
            (0.62, 0.31, 1.12, 0.95, 1),
            (0.67, 0.34, 0.92, 1.60, 2),
            (0.73, 0.27, 1.18, 2.20, 0),
            (0.79, 0.30, 1.04, 0.45, 1),
            (0.84, 0.35, 1.14, 1.30, 2),
            (0.64, 0.15, 0.88, 1.90, 1),
            (0.70, 0.16, 1.06, 0.60, 0),
            (0.77, 0.19, 1.10, 2.45, 2),
            (0.85, 0.22, 1.16, 1.15, 0),
            (0.91, 0.27, 1.05, 2.70, 1),
            (0.95, 0.19, 0.88, 0.75, 2),
            (0.95, 0.42, 0.96, 1.50, 0),
            (0.71, 0.70, 0.88, 0.50, 1),
            (0.78, 0.64, 1.06, 1.80, 2),
            (0.85, 0.66, 0.98, 2.40, 0),
            (0.91, 0.74, 1.02, 0.95, 1),
            (0.81, 0.84, 0.82, 2.10, 0),
        ];
        for &(u, v, r_scale, rot, tint) in preview_blossoms {
            let weight = ((0.96 - u).max(0.0) * 2.4).min(1.2);
            let (outer, inner, stamen) = sakura_blossom_colors(tint, 118, 168);
            draw_sakura_blossom(
                canvas,
                norm_pos(rect, u + sway_u * weight, v + sway_v * weight),
                base_r * r_scale,
                rot + sway * 0.08 * weight,
                outer,
                inner,
                stamen,
                22,
            );
        }
    } else {
        let trunk_w = 13.0 * scale_w;
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.97, 1.00),
            norm_pos(rect, 0.92, 0.70),
            norm_pos(rect, 0.88 + sway_u * 0.35, 0.36 + sway_v * 0.35),
            trunk_w,
            trunk_w * 0.32,
            bark_dark,
            bark_hi,
            12,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.89, 0.44),
            norm_pos(rect, 0.75 + sway_u * 0.6, 0.28 + sway_v * 0.6),
            norm_pos(rect, 0.56 + sway_u * 1.15, 0.33 + sway_v * 1.15),
            trunk_w * 0.56,
            1.3,
            bark_dark,
            bark_hi,
            12,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.88, 0.37),
            norm_pos(rect, 0.79 + sway_u * 0.6, 0.22 + sway_v * 0.6),
            norm_pos(rect, 0.66 + sway_u * 1.0, 0.21 + sway_v * 1.0),
            trunk_w * 0.36,
            1.1,
            bark_dark,
            bark_hi,
            9,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.73 + sway_u * 0.7, 0.31 + sway_v * 0.7),
            norm_pos(rect, 0.67 + sway_u * 0.9, 0.39 + sway_v * 0.9),
            norm_pos(rect, 0.61 + sway_u * 1.1, 0.45 + sway_v * 1.1),
            trunk_w * 0.24,
            0.9,
            bark_dark,
            bark_hi,
            7,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.93, 0.67),
            norm_pos(rect, 0.82 + sway_u * 0.4, 0.58 + sway_v * 0.4),
            norm_pos(rect, 0.70 + sway_u * 0.8, 0.64 + sway_v * 0.8),
            trunk_w * 0.42,
            1.1,
            bark_dark,
            bark_hi,
            9,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.95, 0.84),
            norm_pos(rect, 0.86 + sway_u * 0.3, 0.80 + sway_v * 0.3),
            norm_pos(rect, 0.77 + sway_u * 0.6, 0.86 + sway_v * 0.6),
            trunk_w * 0.28,
            0.9,
            bark_dark,
            bark_hi,
            7,
        );
        draw_tapered_branch(
            canvas,
            norm_pos(rect, 0.90, 0.40),
            norm_pos(rect, 0.95, 0.29),
            norm_pos(rect, 0.97 + sway_u * 0.4, 0.21 + sway_v * 0.4),
            trunk_w * 0.24,
            0.9,
            bark_dark,
            bark_hi,
            7,
        );

        let base_r = (w.min(h) * 0.024).clamp(6.0, 14.5);
        let blossoms: &[(f32, f32, f32, f32, u8)] = &[
            (0.56, 0.33, 0.88, 0.15, 0),
            (0.61, 0.30, 1.06, 0.85, 1),
            (0.66, 0.32, 0.86, 1.45, 2),
            (0.71, 0.28, 1.14, 2.05, 0),
            (0.76, 0.30, 0.98, 2.75, 1),
            (0.81, 0.33, 1.18, 0.40, 2),
            (0.87, 0.36, 1.06, 1.10, 0),
            (0.66, 0.21, 0.86, 1.90, 1),
            (0.72, 0.22, 1.02, 0.55, 0),
            (0.78, 0.23, 0.96, 2.35, 2),
            (0.84, 0.26, 1.12, 1.25, 1),
            (0.90, 0.30, 1.14, 0.30, 0),
            (0.95, 0.23, 0.90, 2.60, 1),
            (0.96, 0.38, 0.98, 0.80, 2),
            (0.62, 0.45, 0.82, 2.15, 1),
            (0.67, 0.40, 0.92, 0.95, 2),
            (0.70, 0.64, 0.90, 1.35, 0),
            (0.76, 0.60, 1.06, 0.45, 1),
            (0.83, 0.58, 1.14, 2.25, 2),
            (0.89, 0.62, 0.98, 1.05, 0),
            (0.94, 0.67, 1.08, 2.85, 1),
            (0.78, 0.86, 0.84, 0.65, 2),
            (0.86, 0.81, 1.00, 1.85, 0),
            (0.92, 0.85, 0.96, 2.50, 1),
        ];

        for &(u, v, r_scale, rot, tint) in blossoms {
            let weight = ((0.96 - u).max(0.0) * 2.5).min(1.15);
            let (outer, inner, stamen) = sakura_blossom_colors(tint, 40, 62);
            draw_sakura_blossom(
                canvas,
                norm_pos(rect, u + sway_u * weight, v + sway_v * weight),
                base_r * r_scale,
                rot + sway * 0.08 * weight,
                outer,
                inner,
                stamen,
                12,
            );
        }
    }

    // 4. Deterministically unique drifting sakura petals (every spawn epoch hashes a fresh path, tint, size & gust)
    let petal_count: usize = if compact { 6 } else { 15 };
    let petal_size_scale = if is_preview { 0.78 } else if compact { 0.70 } else { 0.92 };
    let base_a = (if is_preview { 142.0 } else { 66.0 }) * mult;

    for idx in 0..petal_count {
        let stream = 100 + idx as u64;
        let base_rate = hash_range(seed, stream, 0, 0, 0.036, 0.068);
        let init_phase = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, base_rate, init_phase);

        // Fresh deterministic spawn parameters per cycle so no petal ever repeats the same path
        let start_u = hash_range(seed, stream, epoch, 2, 0.14, 0.97);
        let start_v = hash_range(seed, stream, epoch, 3, -0.02, 0.24);
        let drift_x = hash_range(seed, stream, epoch, 4, -0.34, -0.08);
        let fall_span = hash_range(seed, stream, epoch, 5, 0.68, 0.96);
        let sway_amp = hash_range(seed, stream, epoch, 6, 0.014, 0.038);
        let sway_freq = hash_range(seed, stream, epoch, 7, 1.4, 3.2);
        let sway_phase = hash_range(seed, stream, epoch, 8, 0.0, TAU);
        let sz = hash_range(seed, stream, epoch, 9, 5.2, 7.6);
        let spin_dir = if hash_unit(seed, stream, epoch, 10) > 0.5 { 1.0 } else { -1.0 };
        let tint = (hash_u64(seed, stream, epoch, 11) % 3) as u8;

        let edge_fade = (p / 0.12).min((1.0 - p) / 0.16).clamp(0.0, 1.0);
        let u = start_u + drift_x * p + (p * sway_freq * TAU + sway_phase).sin() * sway_amp;
        let v = start_v + fall_span * p;
        if u < 0.02 || u > 0.98 || v < 0.02 || v > 0.98 {
            continue;
        }
        let angle = sway_phase + spin_dir * (p * 3.4 + (t * 1.15 + sway_phase).sin() * 0.85);

        let a = (base_a * edge_fade).round().clamp(0.0, 255.0) as u8;
        if a < 4 {
            continue;
        }
        let (fill_rgb, hi_rgb) = match tint {
            0 => (Color32::from_rgb(255, 178, 208), Color32::from_rgb(255, 232, 242)),
            1 => (Color32::from_rgb(255, 214, 230), Color32::from_rgb(255, 246, 250)),
            _ => (Color32::from_rgb(246, 138, 182), Color32::from_rgb(255, 204, 224)),
        };
        draw_drifting_petal(
            canvas,
            norm_pos(rect, u, v),
            sz * petal_size_scale,
            angle,
            alpha_c(fill_rgb, a),
            alpha_c(hi_rgb, (a as f32 * 0.70) as u8),
        );
    }
}

fn paint_kyoto_matcha_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = (if is_preview { 1.55_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let sage = Color32::from_rgb(138, 214, 152);
    let gold = Color32::from_rgb(226, 204, 132);
    let stalk_c = alpha_c(Color32::from_rgb(84, 148, 102), scaled_alpha(84, mult));
    let ring_c = alpha_c(gold, scaled_alpha(96, mult));

    // Soft breathing jade lantern glow (irrational harmonics avoid periodic pulsing)
    let glow_pulse = 1.0 + 0.09 * organic_wave(t, 0.72, 0.5);
    canvas.push_radial_glow(
        norm_pos(rect, 0.86, 0.28),
        rect.width().min(rect.height()) * 0.44 * glow_pulse,
        sage,
        scaled_alpha(28, mult),
        18,
    );

    // Three slender segmented Japanese bamboo stalks gently swaying in organic gusts
    let stalks: &[(f32, f32, f32, f32)] = &[
        (0.84, 0.81, 3.6, 0.0),
        (0.91, 0.89, 5.0, 1.2),
        (0.96, 0.95, 3.0, 2.4),
    ];
    let scale = (rect.height() / 460.0).clamp(0.45, 1.25);
    for &(u_bot, u_top, width, phase) in stalks {
        let tip_sway = organic_wave(t, 0.78, phase) * 0.016;
        let p0 = norm_pos(rect, u_bot, 0.99);
        let p1 = norm_pos(rect, (u_bot + u_top) * 0.5 + tip_sway * 0.45, 0.52);
        let p2 = norm_pos(rect, u_top + tip_sway, 0.03);

        let mut prev = p0;
        for seg in 1..=8 {
            let f = seg as f32 / 8.0;
            let cur = quad_bezier(p0, p1, p2, f);
            canvas.push_thick_segment(prev, cur, width * scale, stalk_c);
            prev = cur;
        }
        for seg in 1..=4 {
            let f = seg as f32 / 5.0;
            let node = quad_bezier(p0, p1, p2, f);
            let hw = width * scale * 0.88;
            canvas.push_thick_segment(
                Pos2::new(node.x - hw, node.y),
                Pos2::new(node.x + hw, node.y),
                1.4,
                ring_c,
            );
        }
    }

    // Calligraphic bamboo leaves gently fluttering with the stalks
    let leaves: &[(f32, f32, f32, f32, f32)] = &[
        (0.82, 0.28, -2.55, 22.0, 0.0),
        (0.83, 0.31, -2.18, 17.0, 0.5),
        (0.89, 0.44, -2.65, 26.0, 1.2),
        (0.90, 0.47, -2.30, 19.0, 1.6),
        (0.85, 0.68, -2.50, 21.0, 0.8),
        (0.93, 0.22, -2.42, 18.0, 2.2),
    ];
    let leaf_fill = alpha_c(sage, scaled_alpha(78, mult));
    for &(u, v, base_angle, len, phase) in leaves {
        let sway_offset = organic_wave(t, 0.78, phase) * 0.012 * (1.0 - v);
        let origin = norm_pos(rect, u + sway_offset, v);
        let angle = base_angle + organic_wave(t, 1.25, phase + 0.7) * 0.11;
        let l = len * scale;
        let dir = Vec2::new(angle.cos(), angle.sin());
        let perp = Vec2::new(-dir.y, dir.x);
        let pts = [
            origin,
            origin + dir * (l * 0.42) + perp * (l * 0.14),
            origin + dir * l,
            origin + dir * (l * 0.42) - perp * (l * 0.14),
        ];
        canvas.push_convex_poly_solid(&pts, leaf_fill);
    }

    // Unique epoch-hashed wandering golden-jade zen fireflies (fresh spawn & blink cadence each visit)
    for i in 0..9u64 {
        let stream = 200 + i;
        let rate = hash_range(seed, stream, 0, 0, 0.065, 0.115);
        let init_phase = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init_phase);
        if hash_unit(seed, stream, epoch, 2) < 0.18 {
            continue;
        }
        let u0 = hash_range(seed, stream, epoch, 3, 0.46, 0.94);
        let v0 = hash_range(seed, stream, epoch, 4, 0.54, 0.94);
        let du = hash_range(seed, stream, epoch, 5, -0.14, 0.08);
        let dv = hash_range(seed, stream, epoch, 6, -0.52, -0.18);
        let arc_amp = hash_range(seed, stream, epoch, 7, 0.015, 0.045);
        let arc_phase = hash_range(seed, stream, epoch, 8, 0.0, TAU);
        let blink_hz = hash_range(seed, stream, epoch, 9, 1.3, 3.1);

        let fade = (p / 0.18).min((1.0 - p) / 0.22).clamp(0.0, 1.0);
        let pulse = 0.25 + 0.75 * (0.5 + 0.5 * (p * blink_hz * TAU + arc_phase).sin()).powi(2);
        let u = (u0 + du * p + (p * TAU + arc_phase).sin() * arc_amp).clamp(0.06, 0.96);
        let v = (v0 + dv * p).clamp(0.06, 0.94);
        let a = (scaled_alpha(86, mult) as f32 * fade * pulse).round() as u8;
        if a > 3 {
            let pos = norm_pos(rect, u, v);
            let col = if hash_unit(seed, stream, epoch, 10) > 0.42 { gold } else { sage };
            let r_glow = hash_range(seed, stream, epoch, 11, 5.5, 9.5) * scale;
            canvas.push_radial_glow(pos, r_glow, col, a, 10);
            canvas.push_circle_filled(pos, 1.4, alpha_c(Color32::from_rgb(252, 248, 224), a), 6);
        }
    }
}

fn paint_crimson_torii_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = intensity_mult.clamp(0.0, 1.8);
    let vermilion = Color32::from_rgb(245, 86, 78);
    let gold = Color32::from_rgb(245, 198, 138);

    // Breathing feathered rising-sun crimson aura
    let sun_c = if is_preview {
        norm_pos(rect, 0.84, 0.42)
    } else {
        norm_pos(rect, 0.86, 0.42)
    };
    let sun_r = (rect.width().min(rect.height()) * if is_preview { 0.24 } else { 0.11 }).clamp(12.0, 62.0);
    let sun_breath = 1.0 + 0.07 * organic_wave(t, 0.68, 1.1);

    canvas.push_radial_glow(
        sun_c,
        sun_r * 2.5 * sun_breath,
        vermilion,
        scaled_alpha(if is_preview { 52 } else { 26 }, mult),
        20,
    );
    canvas.push_circle_filled(
        sun_c,
        sun_r * 0.84,
        alpha_c(vermilion, scaled_alpha(if is_preview { 62 } else { 24 }, mult)),
        24,
    );
    canvas.push_circle_stroke(
        sun_c,
        sun_r * 1.08,
        1.0,
        alpha_c(gold, scaled_alpha(if is_preview { 58 } else { 22 }, mult)),
        24,
    );

    // Stylized minimalist Torii gate silhouette in front of the rising sun
    let torii_c = alpha_c(
        Color32::from_rgb(220, 66, 62),
        scaled_alpha(if is_preview { 154 } else { 62 }, mult),
    );
    let cx = sun_c.x;
    let top_y = sun_c.y - sun_r * 0.42;
    let bot_y = (sun_c.y + sun_r * 1.35).min(rect.bottom() - 2.0);
    let half_w = sun_r * 1.28;
    let pillar_x = sun_r * 0.68;
    let beam_w = (sun_r * 0.15).clamp(2.2, 6.5);

    canvas.push_thick_segment(
        Pos2::new(cx - half_w, top_y - beam_w * 0.6),
        Pos2::new(cx - half_w * 0.55, top_y),
        beam_w * 1.05,
        torii_c,
    );
    canvas.push_thick_segment(
        Pos2::new(cx - half_w * 0.55, top_y),
        Pos2::new(cx + half_w * 0.55, top_y),
        beam_w * 1.1,
        torii_c,
    );
    canvas.push_thick_segment(
        Pos2::new(cx + half_w * 0.55, top_y),
        Pos2::new(cx + half_w, top_y - beam_w * 0.6),
        beam_w * 1.05,
        torii_c,
    );
    let nuki_y = top_y + sun_r * 0.34;
    canvas.push_thick_segment(
        Pos2::new(cx - half_w * 0.88, nuki_y),
        Pos2::new(cx + half_w * 0.88, nuki_y),
        beam_w * 0.78,
        torii_c,
    );
    canvas.push_thick_segment(
        Pos2::new(cx, top_y),
        Pos2::new(cx, nuki_y),
        beam_w * 0.75,
        alpha_c(gold, scaled_alpha(if is_preview { 132 } else { 52 }, mult)),
    );
    canvas.push_thick_segment(
        Pos2::new(cx - pillar_x, top_y + beam_w * 0.2),
        Pos2::new(cx - pillar_x * 1.08, bot_y),
        beam_w * 0.92,
        torii_c,
    );
    canvas.push_thick_segment(
        Pos2::new(cx + pillar_x, top_y + beam_w * 0.2),
        Pos2::new(cx + pillar_x * 1.08, bot_y),
        beam_w * 0.92,
        torii_c,
    );

    // Unique epoch-hashed rising lantern embers with organic thermal swirl & flicker
    let ember_base_a = (if is_preview { 150.0 } else { 80.0 }) * mult;
    for i in 0..11u64 {
        let stream = 300 + i;
        let rate = hash_range(seed, stream, 0, 0, 0.075, 0.145);
        let init_phase = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init_phase);
        let start_u = hash_range(seed, stream, epoch, 2, 0.44, 0.96);
        let drift_u = hash_range(seed, stream, epoch, 3, -0.10, 0.08);
        let rise_span = hash_range(seed, stream, epoch, 4, 0.45, 0.88);
        let swirl_amp = hash_range(seed, stream, epoch, 5, 0.008, 0.032);
        let swirl_freq = hash_range(seed, stream, epoch, 6, 1.5, 3.8);
        let swirl_phase = hash_range(seed, stream, epoch, 7, 0.0, TAU);
        let radius = hash_range(seed, stream, epoch, 8, 1.0, 2.0);
        let flicker = 0.65 + 0.35 * (p * 13.0 + swirl_phase).sin();

        let fade = (p / 0.14).min((1.0 - p) / 0.26).clamp(0.0, 1.0);
        let u = (start_u + drift_u * p + (p * swirl_freq * TAU + swirl_phase).sin() * swirl_amp)
            .clamp(0.04, 0.97);
        let v = (0.96 - rise_span * p).clamp(0.05, 0.96);
        let a = (ember_base_a * fade * flicker).round().clamp(0.0, 255.0) as u8;
        if a > 3 {
            let pos = norm_pos(rect, u, v);
            let col = if hash_unit(seed, stream, epoch, 9) > 0.45 { gold } else { vermilion };
            canvas.push_radial_glow(pos, radius * 4.2, col, (a as f32 * 0.68) as u8, 8);
            canvas.push_circle_filled(pos, radius, alpha_c(gold, a), 6);
        }
    }
}

fn paint_neotokyo_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = (if is_preview { 1.55_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let cyan = Color32::from_rgb(64, 240, 255);
    let magenta = Color32::from_rgb(255, 86, 212);
    let violet = Color32::from_rgb(168, 112, 255);

    // Smooth breathing feathered neon sky glows (organic irrational modulation)
    let pulse_m = 1.0 + 0.10 * organic_wave(t, 0.82, 0.3);
    let pulse_c = 1.0 + 0.10 * organic_wave(t, 0.71, 2.1);
    canvas.push_radial_glow(
        norm_pos(rect, 0.88, 0.20),
        rect.width().min(rect.height()) * 0.48 * pulse_m,
        magenta,
        scaled_alpha(38, mult),
        20,
    );
    canvas.push_radial_glow(
        norm_pos(rect, 0.14, 0.86),
        rect.width().min(rect.height()) * 0.42 * pulse_c,
        cyan,
        scaled_alpha(28, mult),
        18,
    );

    // Continuously scrolling synthwave perspective grid
    let horizon_y = rect.top() + rect.height() * 0.60;
    let grid_left = rect.left() + rect.width() * 0.36;
    let grid_right = rect.right();
    let grid_h = (rect.bottom() - horizon_y).max(8.0);

    canvas.push_thick_segment_gradient(
        Pos2::new(grid_left, horizon_y),
        Color32::TRANSPARENT,
        Pos2::new(grid_right, horizon_y),
        alpha_c(magenta, scaled_alpha(64, mult)),
        1.2,
        1.5,
    );

    // Perspective depth rows
    let scroll = (t * 0.42).rem_euclid(1.0);
    let row_count = 5;
    for row in 0..row_count {
        let f = ((row as f32 + scroll) / (row_count as f32)).clamp(0.0, 1.0);
        let depth = f * f;
        let y = horizon_y + grid_h * depth;
        let row_a = (scaled_alpha(44, mult) as f32 * (0.25 + 0.75 * f)).round() as u8;
        canvas.push_thick_segment_gradient(
            Pos2::new(grid_left, y),
            Color32::TRANSPARENT,
            Pos2::new(grid_right, y),
            alpha_c(cyan, row_a),
            0.9,
            1.1,
        );
    }

    // Converging perspective rays
    let vanish = Pos2::new(rect.left() + rect.width() * 0.78, horizon_y);
    for col in 0..7 {
        let bx = rect.left() + rect.width() * (0.40 + (col as f32) * 0.105);
        canvas.push_thick_segment_gradient(
            vanish,
            alpha_c(magenta, scaled_alpha(12, mult)),
            Pos2::new(bx, rect.bottom()),
            alpha_c(magenta, scaled_alpha(40, mult)),
            0.8,
            1.1,
        );
    }

    // Unique epoch-hashed cyber data pulses racing along random perspective rails + horizon flares
    for stream_idx in 0..4u64 {
        let stream = 400 + stream_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.26, 0.44);
        let init_phase = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init_phase);
        let col_choice = (hash_u64(seed, stream, epoch, 2) % 7) as usize;
        let bx = rect.left() + rect.width() * (0.40 + (col_choice as f32) * 0.105);
        let end_pt = Pos2::new(bx, rect.bottom());
        let pulse_col = match hash_u64(seed, stream, epoch, 3) % 3 {
            0 => cyan,
            1 => magenta,
            _ => violet,
        };
        let depth = p * p;
        let tail_depth = (p - 0.18).max(0.0).powi(2);
        let head = vanish.lerp(end_pt, depth);
        let tail = vanish.lerp(end_pt, tail_depth);
        let fade = (p / 0.18).min((1.0 - p) / 0.22).clamp(0.0, 1.0);
        let a = (scaled_alpha(96, mult) as f32 * fade).round() as u8;
        if a > 4 {
            canvas.push_thick_segment_gradient(tail, Color32::TRANSPARENT, head, alpha_c(pulse_col, a), 1.0, 2.2);
            canvas.push_radial_glow(head, 11.0, pulse_col, (a as f32 * 0.65) as u8, 8);
        }
    }

    // Unique epoch-hashed vertical neon rain streaks in the upper cyberpunk sky
    for r_idx in 0..6u64 {
        let stream = 420 + r_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.30, 0.55);
        let init_phase = hash_unit(seed, stream, 0, 1);
        let (epoch, p) = epoch_life(t, rate, init_phase);
        if hash_unit(seed, stream, epoch, 2) < 0.35 {
            continue;
        }
        let u = hash_range(seed, stream, epoch, 3, 0.42, 0.96);
        let v_start = hash_range(seed, stream, epoch, 4, 0.02, 0.24);
        let len_v = hash_range(seed, stream, epoch, 5, 0.07, 0.16);
        let v_head = v_start + p * 0.48;
        let fade = (p / 0.20).min((1.0 - p) / 0.25).clamp(0.0, 1.0);
        let a = (scaled_alpha(64, mult) as f32 * fade).round() as u8;
        if a > 4 && v_head < 0.60 {
            let col = if hash_unit(seed, stream, epoch, 6) > 0.5 { cyan } else { magenta };
            canvas.push_thick_segment_gradient(
                norm_pos(rect, u, (v_head - len_v).max(0.02)),
                Color32::TRANSPARENT,
                norm_pos(rect, u, v_head),
                alpha_c(col, a),
                0.7,
                1.3,
            );
        }
    }
}

/// Genuine, low-cost simulated Northern Lights (Aurora Borealis):
/// Renders layered undulating vertical ionization curtains driven by incommensurate multi-octave
/// waves + slow geomagnetic substorm surges so folds and brightness evolve uniquely without looping.
fn paint_nordic_aurora_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let intensity = (if is_preview { 1.45_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let seed_off = hash_range(seed, 500, 0, 0, 0.0, TAU);

    // 1. Seeded Arctic polar starfield with independent irrational twinkle frequencies
    let star_count = if compact { 7 } else { 14 };
    for i in 0..star_count as u64 {
        let u = hash_range(seed, 510 + i, 0, 0, 0.08, 0.95);
        let v = hash_range(seed, 510 + i, 0, 1, 0.07, 0.48);
        let r = hash_range(seed, 510 + i, 0, 2, 0.85, 1.45);
        let freq = hash_range(seed, 510 + i, 0, 3, 1.1, 2.7);
        let phase = hash_range(seed, 510 + i, 0, 4, 0.0, TAU);
        let twinkle = 0.35 + 0.65 * (0.5 + 0.5 * organic_wave(t, freq, phase));
        let a = ((if is_preview { 135.0 } else { 88.0 }) * twinkle * intensity_mult.clamp(0.0, 1.6))
            .round()
            .clamp(0.0, 255.0) as u8;
        canvas.push_circle_filled(
            norm_pos(rect, u, v),
            r,
            alpha_c(Color32::from_rgb(214, 242, 255), a),
            6,
        );
    }

    // 2. Soft feathered atmospheric emerald-cyan bounce glow with organic drift
    let substorm = 0.82 + 0.24 * organic_wave(t, 0.17, seed_off);
    canvas.push_radial_glow(
        norm_pos(rect, 0.72 + 0.05 * organic_wave(t, 0.29, seed_off), 0.26),
        rect.width().min(rect.height()) * 0.62,
        Color32::from_rgb(46, 224, 174),
        scaled_alpha(22, intensity * substorm),
        18,
    );

    // 3. Simulated Multi-Curtain Aurora Borealis Ribbons
    struct CurtainSpec {
        u_start: f32,
        u_end: f32,
        v_base: f32,
        v_slope: f32,
        ray_h_frac: f32,
        speed: f32,
        phase: f32,
        alpha_scale: f32,
        col_rim: Color32,
        col_mid: Color32,
        col_top: Color32,
    }

    let curtains = [
        CurtainSpec {
            u_start: if is_preview { 0.08 } else { 0.14 },
            u_end: 1.02,
            v_base: if is_preview { 0.68 } else { 0.46 },
            v_slope: -0.14,
            ray_h_frac: if is_preview { 0.54 } else { 0.34 },
            speed: 0.41,
            phase: 0.6 + seed_off * 0.3,
            alpha_scale: 0.62,
            col_rim: Color32::from_rgb(56, 232, 188),
            col_mid: Color32::from_rgb(66, 178, 248),
            col_top: Color32::from_rgb(138, 86, 245),
        },
        CurtainSpec {
            u_start: if is_preview { 0.16 } else { 0.22 },
            u_end: 1.02,
            v_base: if is_preview { 0.76 } else { 0.54 },
            v_slope: -0.18,
            ray_h_frac: if is_preview { 0.60 } else { 0.36 },
            speed: 0.59,
            phase: 2.1 + seed_off * 0.5,
            alpha_scale: 1.0,
            col_rim: Color32::from_rgb(58, 255, 176),
            col_mid: Color32::from_rgb(48, 218, 224),
            col_top: Color32::from_rgb(112, 108, 248),
        },
        CurtainSpec {
            u_start: if is_preview { 0.32 } else { 0.38 },
            u_end: 1.02,
            v_base: if is_preview { 0.84 } else { 0.62 },
            v_slope: -0.12,
            ray_h_frac: if is_preview { 0.46 } else { 0.26 },
            speed: 0.77,
            phase: 4.3 + seed_off * 0.7,
            alpha_scale: 0.78,
            col_rim: Color32::from_rgb(110, 255, 206),
            col_mid: Color32::from_rgb(56, 228, 208),
            col_top: Color32::from_rgb(92, 146, 250),
        },
    ];

    let cols: usize = if is_preview { 28 } else { 36 };
    let skirt_px = (rect.height() * 0.032).clamp(3.0, 14.0);

    let mut col_x = [0.0_f32; 40];
    let mut col_y_skirt = [0.0_f32; 40];
    let mut col_y_rim = [0.0_f32; 40];
    let mut col_y_mid = [0.0_f32; 40];
    let mut col_y_upper = [0.0_f32; 40];
    let mut col_y_top = [0.0_f32; 40];
    let mut col_c_rim = [Color32::TRANSPARENT; 40];
    let mut col_c_mid = [Color32::TRANSPARENT; 40];
    let mut col_c_upper = [Color32::TRANSPARENT; 40];

    for (c_idx, spec) in curtains.iter().enumerate() {
        let surge = 0.78 + 0.28 * organic_wave(t, 0.23 + c_idx as f32 * 0.09, spec.phase);
        for i in 0..=cols {
            let f = (i as f32) / (cols as f32);
            let end_fade = (f / 0.16).min((1.0 - f) / 0.10).clamp(0.0, 1.0);

            // Incommensurate irrational ratios prevent curtain fold patterns from repeating
            let w1 = (f * 5.2 - t * spec.speed + spec.phase).sin();
            let w2 = (f * 11.4 + t * (spec.speed * 0.618_034) + spec.phase * 1.414_213_5).sin();
            let w3 = (f * 20.3 - t * (spec.speed * 1.314_159) + spec.phase * 0.732_050_8).cos();

            let u = spec.u_start + (spec.u_end - spec.u_start) * f;
            let v_wave = w1 * 0.055 + w2 * 0.028 + w3 * 0.011;
            let v_rim = (spec.v_base + spec.v_slope * f + v_wave).clamp(0.18, 0.96);

            let pillar_wave =
                0.55 + 0.45 * (f * 19.0 - t * (spec.speed * 2.13) + spec.phase * 1.618).sin();
            let fold_boost = 0.72 + 0.28 * (w2 * 0.6 + w3 * 0.4).abs();
            let ray_h = rect.height() * spec.ray_h_frac * (0.76 + 0.34 * pillar_wave) * surge;

            let x = rect.left() + rect.width() * u;
            let y_rim = rect.top() + rect.height() * v_rim;
            let avail_headroom = (y_rim - rect.top()).max(12.0);
            let smooth_ray_h = ray_h.min(avail_headroom * 0.96);

            let energy =
                end_fade * spec.alpha_scale * fold_boost * surge * (0.58 + 0.42 * pillar_wave);
            let a_rim = ((52.0 * intensity * energy).round()).clamp(0.0, 155.0) as u8;
            let a_mid = ((26.0 * intensity * energy).round()).clamp(0.0, 96.0) as u8;
            let a_upper = ((10.0 * intensity * energy).round()).clamp(0.0, 44.0) as u8;

            col_x[i] = x;
            col_y_skirt[i] = y_rim + skirt_px;
            col_y_rim[i] = y_rim;
            col_y_mid[i] = y_rim - smooth_ray_h * 0.42;
            col_y_upper[i] = y_rim - smooth_ray_h * 0.74;
            col_y_top[i] = y_rim - smooth_ray_h;
            col_c_rim[i] = alpha_c(spec.col_rim, a_rim);
            col_c_mid[i] = alpha_c(spec.col_mid, a_mid);
            col_c_upper[i] = alpha_c(spec.col_top, a_upper);
        }

        for i in 0..cols {
            let x0 = col_x[i];
            let x1 = col_x[i + 1];
            canvas.push_quad(
                Pos2::new(x0, col_y_skirt[i]),
                Color32::TRANSPARENT,
                Pos2::new(x1, col_y_skirt[i + 1]),
                Color32::TRANSPARENT,
                Pos2::new(x1, col_y_rim[i + 1]),
                col_c_rim[i + 1],
                Pos2::new(x0, col_y_rim[i]),
                col_c_rim[i],
            );
            canvas.push_quad(
                Pos2::new(x0, col_y_rim[i]),
                col_c_rim[i],
                Pos2::new(x1, col_y_rim[i + 1]),
                col_c_rim[i + 1],
                Pos2::new(x1, col_y_mid[i + 1]),
                col_c_mid[i + 1],
                Pos2::new(x0, col_y_mid[i]),
                col_c_mid[i],
            );
            canvas.push_quad(
                Pos2::new(x0, col_y_mid[i]),
                col_c_mid[i],
                Pos2::new(x1, col_y_mid[i + 1]),
                col_c_mid[i + 1],
                Pos2::new(x1, col_y_upper[i + 1]),
                col_c_upper[i + 1],
                Pos2::new(x0, col_y_upper[i]),
                col_c_upper[i],
            );
            canvas.push_quad(
                Pos2::new(x0, col_y_upper[i]),
                col_c_upper[i],
                Pos2::new(x1, col_y_upper[i + 1]),
                col_c_upper[i + 1],
                Pos2::new(x1, col_y_top[i + 1]),
                Color32::TRANSPARENT,
                Pos2::new(x0, col_y_top[i]),
                Color32::TRANSPARENT,
            );
        }
    }

    // 4. Rare epoch-hashed Arctic ice-diamond sky glints
    for g in 0..3u64 {
        let stream = 540 + g;
        let (epoch, p) = epoch_life(t, 0.22 + g as f32 * 0.05, hash_unit(seed, stream, 0, 0));
        if hash_unit(seed, stream, epoch, 1) > 0.55 {
            continue;
        }
        let u = hash_range(seed, stream, epoch, 2, 0.18, 0.94);
        let v = hash_range(seed, stream, epoch, 3, 0.08, 0.42);
        let fade = (p / 0.25).min((1.0 - p) / 0.35).clamp(0.0, 1.0);
        let a = (scaled_alpha(120, intensity) as f32 * fade).round() as u8;
        if a > 5 {
            let pos = norm_pos(rect, u, v);
            let cr = hash_range(seed, stream, epoch, 4, 3.0, 5.2) * (0.6 + 0.4 * fade);
            canvas.push_thick_segment(Pos2::new(pos.x - cr, pos.y), Pos2::new(pos.x + cr, pos.y), 1.0, alpha_c(Color32::from_rgb(176, 255, 232), a));
            canvas.push_thick_segment(Pos2::new(pos.x, pos.y - cr), Pos2::new(pos.x, pos.y + cr), 1.0, alpha_c(Color32::from_rgb(176, 255, 232), a));
        }
    }
}

fn paint_sunset_vapor_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = (if is_preview { 1.55_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let sun_c = norm_pos(rect, 0.84, 0.38);
    let sun_r = (rect.width().min(rect.height()) * if is_preview { 0.25 } else { 0.115 }).clamp(12.0, 62.0);
    let coral = Color32::from_rgb(255, 134, 114);
    let amber = Color32::from_rgb(255, 206, 118);

    // Feathered warm dusk sunset sky glow with organic non-repeating shimmer
    let pulse = 1.0 + 0.07 * organic_wave(t, 0.62, 0.7);
    canvas.push_radial_glow(sun_c, sun_r * 2.8 * pulse, coral, scaled_alpha(44, mult), 20);
    canvas.push_circle_filled(sun_c, sun_r, alpha_c(amber, scaled_alpha(52, mult)), 24);
    canvas.push_circle_filled(
        Pos2::new(sun_c.x, sun_c.y + sun_r * 0.16),
        sun_r * 0.86,
        alpha_c(coral, scaled_alpha(38, mult)),
        24,
    );

    // Smoothly scrolling retrowave horizontal sun cutout bands rising across the lower sun
    let cut_bg = Color32::from_rgba_unmultiplied(26, 17, 34, 185);
    let stripe_scroll = (t * 0.28).rem_euclid(1.0);
    for s in 0..5 {
        let phase = ((s as f32 + stripe_scroll) / 5.0).clamp(0.0, 1.0);
        let y = sun_c.y + sun_r * (0.04 + phase * 0.92);
        let stripe_h = (sun_r * (0.032 + phase * 0.065)).max(1.0);
        let dy = (y - sun_c.y).abs();
        if dy < sun_r {
            let half_chord = (sun_r * sun_r - dy * dy).sqrt() + 1.5;
            let cut_rect = Rect::from_min_max(
                Pos2::new(sun_c.x - half_chord, y),
                Pos2::new(sun_c.x + half_chord, y + stripe_h),
            );
            canvas.push_rect_filled(cut_rect, cut_bg);
        }
    }

    // Incommensurate sunset water reflection ripples near the bottom-right horizon
    for r in 0..4 {
        let fr = r as f32;
        let v = 0.76 + fr * 0.055;
        let half_w = 0.16 - fr * 0.025 + 0.020 * organic_wave(t, 1.15 + fr * 0.27, fr * 1.9);
        let shift = 0.018 * organic_wave(t, 0.88 + fr * 0.19, fr * 2.7 + 1.1);
        let a = scaled_alpha(42 - r as u8 * 7, mult);
        let y = rect.top() + rect.height() * v;
        let col = if r % 2 == 0 { amber } else { coral };
        canvas.push_thick_segment_gradient(
            Pos2::new(rect.left() + rect.width() * (0.84 - half_w + shift), y),
            Color32::TRANSPARENT,
            Pos2::new(rect.left() + rect.width() * (0.84 + half_w + shift), y),
            alpha_c(col, a),
            1.2,
            1.2,
        );
    }

    // Unique epoch-hashed drifting warm dusk sun-motes & high twilight cloud wisps
    for i in 0..7u64 {
        let stream = 600 + i;
        let rate = hash_range(seed, stream, 0, 0, 0.055, 0.110);
        let (epoch, p) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        let u0 = hash_range(seed, stream, epoch, 2, 0.36, 0.92);
        let v0 = hash_range(seed, stream, epoch, 3, 0.14, 0.78);
        let du = hash_range(seed, stream, epoch, 4, -0.14, 0.12);
        let dv = hash_range(seed, stream, epoch, 5, -0.09, -0.02);
        let fade = (p / 0.22).min((1.0 - p) / 0.24).clamp(0.0, 1.0);
        let a = (scaled_alpha(72, mult) as f32 * fade).round() as u8;
        if a > 4 {
            let pos = norm_pos(rect, (u0 + du * p).clamp(0.04, 0.96), (v0 + dv * p).clamp(0.06, 0.94));
            let col = if hash_unit(seed, stream, epoch, 6) > 0.45 { amber } else { coral };
            canvas.push_radial_glow(pos, hash_range(seed, stream, epoch, 7, 5.0, 11.0), col, (a as f32 * 0.55) as u8, 8);
            canvas.push_circle_filled(pos, 1.2, alpha_c(amber, a), 6);
        }
    }
}

fn paint_obsidian_gold_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = (if is_preview { 1.55_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let gold = Color32::from_rgb(242, 202, 108);
    let ivory = Color32::from_rgb(252, 240, 202);
    let line_c = alpha_c(gold, scaled_alpha(52, mult));
    let faint_c = alpha_c(gold, scaled_alpha(22, mult));

    // Crisp Art-Deco geometric corner filigree lines
    let r = rect.shrink(8.0);
    let span = (r.width().min(r.height()) * if is_preview { 0.44 } else { 0.18 }).clamp(18.0, 96.0);
    let mut rail_segments = Vec::with_capacity(6);
    for step in 0..3 {
        let d = (step as f32) * (span * 0.24);
        let c = if step == 0 { line_c } else { faint_c };
        let top_a = Pos2::new(r.right() - span + d, r.top());
        let top_b = Pos2::new(r.right(), r.top() + span - d);
        let bot_a = Pos2::new(r.right() - span + d, r.bottom());
        let bot_b = Pos2::new(r.right(), r.bottom() - span + d);
        canvas.push_thick_segment(top_a, top_b, 1.0, c);
        canvas.push_thick_segment(bot_a, bot_b, 1.0, c);
        rail_segments.push((top_a, top_b));
        rail_segments.push((bot_a, bot_b));
    }

    // Unique epoch-hashed brushed-gold metallic glints choosing different filigree lines & directions
    for g_idx in 0..2u64 {
        let stream = 700 + g_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.22, 0.36);
        let (epoch, p) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        if hash_unit(seed, stream, epoch, 2) < 0.22 {
            continue;
        }
        let seg_i = (hash_u64(seed, stream, epoch, 3) as usize) % rail_segments.len();
        let (mut sa, mut sb) = rail_segments[seg_i];
        if hash_unit(seed, stream, epoch, 4) > 0.5 {
            std::mem::swap(&mut sa, &mut sb);
        }
        let g_pos = sa.lerp(sb, p);
        let glint_fade = (p / 0.22).min((1.0 - p) / 0.24).clamp(0.0, 1.0);
        canvas.push_radial_glow(
            g_pos,
            hash_range(seed, stream, epoch, 5, 10.0, 17.0),
            ivory,
            (scaled_alpha(78, mult) as f32 * glint_fade).round() as u8,
            10,
        );
    }

    // Organically breathing Art-Deco nested diamond emblem
    let dc = norm_pos(rect, 0.86, 0.50);
    let dr = (span * 0.34).clamp(7.0, 22.0);
    let breath = 1.0 + 0.06 * organic_wave(t, 0.95, 0.8);
    for (idx, &scale) in [1.0_f32, 0.62_f32, 0.28_f32].iter().enumerate() {
        let s = dr * scale * if idx == 1 { breath } else { 1.0 };
        let pts = [
            Pos2::new(dc.x, dc.y - s),
            Pos2::new(dc.x + s * 0.72, dc.y),
            Pos2::new(dc.x, dc.y + s),
            Pos2::new(dc.x - s * 0.72, dc.y),
        ];
        for e in 0..4 {
            canvas.push_thick_segment(pts[e], pts[(e + 1) % 4], 1.0, line_c);
        }
    }

    // Unique epoch-hashed floating champagne dust sparkles
    for i in 0..8u64 {
        let stream = 720 + i;
        let rate = hash_range(seed, stream, 0, 0, 0.055, 0.115);
        let (epoch, p) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        let u0 = hash_range(seed, stream, epoch, 2, 0.54, 0.95);
        let v0 = hash_range(seed, stream, epoch, 3, 0.60, 0.94);
        let du = hash_range(seed, stream, epoch, 4, -0.08, 0.06);
        let rise = hash_range(seed, stream, epoch, 5, 0.35, 0.72);
        let sway_p = hash_range(seed, stream, epoch, 6, 0.0, TAU);
        let fade = (p / 0.20).min((1.0 - p) / 0.24).clamp(0.0, 1.0);
        let twinkle = 0.50 + 0.50 * (p * 9.0 + sway_p).sin();
        let a = (scaled_alpha(86, mult) as f32 * fade * twinkle).round() as u8;
        if a > 4 {
            let u = (u0 + du * p + (p * TAU + sway_p).sin() * 0.015).clamp(0.06, 0.96);
            let v = (v0 - rise * p).clamp(0.06, 0.94);
            let pos = norm_pos(rect, u, v);
            let col = if hash_unit(seed, stream, epoch, 7) > 0.45 { ivory } else { gold };
            canvas.push_circle_filled(pos, hash_range(seed, stream, epoch, 8, 1.0, 1.8), alpha_c(col, a), 6);
        }
    }
}

fn paint_abyssal_ocean_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = (if is_preview { 1.55_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let aqua = Color32::from_rgb(64, 232, 248);
    let foam = Color32::from_rgb(138, 244, 226);
    let seed_off = hash_range(seed, 800, 0, 0, 0.0, TAU);

    // Smoothly flowing layered translucent bioluminescent ocean current ribbons (irrational swells)
    let segs = 22usize;
    for layer in 0..3 {
        let fl = layer as f32;
        let base_v = 0.66 + fl * 0.11;
        let speed = 0.61 + fl * 0.23;
        let ribbon_h = (rect.height() * 0.045).clamp(3.0, 18.0);
        let col = if layer % 2 == 0 { aqua } else { foam };
        let line_a = scaled_alpha(48, mult);
        let band_a = scaled_alpha(18, mult);

        let mut prev_p = Pos2::ZERO;
        for i in 0..=segs {
            let f = i as f32 / segs as f32;
            let wave = (f * TAU * 1.4 - t * speed + fl * 1.4 + seed_off).sin() * 0.034
                + (f * TAU * 2.618 + t * (speed * 0.618) + seed_off * 0.7).cos() * 0.014
                + organic_wave(t, 0.35 + fl * 0.11, f * 4.0 + fl) * 0.008;
            let p = norm_pos(rect, 0.02 + f * 0.96, (base_v + wave).clamp(0.10, 0.96));
            if i > 0 {
                let end_fade = (f / 0.14).min((1.0 - f) / 0.14).clamp(0.0, 1.0);
                let ca = (line_a as f32 * end_fade).round() as u8;
                let ba = (band_a as f32 * end_fade).round() as u8;
                canvas.push_quad(
                    prev_p,
                    alpha_c(col, ba),
                    p,
                    alpha_c(col, ba),
                    Pos2::new(p.x, p.y + ribbon_h),
                    Color32::TRANSPARENT,
                    Pos2::new(prev_p.x, prev_p.y + ribbon_h),
                    Color32::TRANSPARENT,
                );
                canvas.push_thick_segment(prev_p, p, 1.3, alpha_c(col, ca));
            }
            prev_p = p;
        }
    }

    // Unique epoch-hashed rising bioluminescent deep-sea bubbles & glowing plankton motes
    for i in 0..8u64 {
        let stream = 810 + i;
        let rate = hash_range(seed, stream, 0, 0, 0.058, 0.105);
        let (epoch, p) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        let u0 = hash_range(seed, stream, epoch, 2, 0.48, 0.95);
        let wobble_amp = hash_range(seed, stream, epoch, 3, 0.008, 0.028);
        let wobble_freq = hash_range(seed, stream, epoch, 4, 1.4, 3.3);
        let wobble_phase = hash_range(seed, stream, epoch, 5, 0.0, TAU);
        let rise_span = hash_range(seed, stream, epoch, 6, 0.55, 0.88);
        let r = hash_range(seed, stream, epoch, 7, 2.0, 4.5);

        let fade = (p / 0.15).min((1.0 - p) / 0.20).clamp(0.0, 1.0);
        let u = (u0 + (p * wobble_freq * TAU + wobble_phase).sin() * wobble_amp).clamp(0.04, 0.96);
        let v = (0.95 - p * rise_span).clamp(0.06, 0.95);
        let pos = norm_pos(rect, u, v);
        let ga = (scaled_alpha(32, mult) as f32 * fade).round() as u8;
        let sa = (scaled_alpha(80, mult) as f32 * fade).round() as u8;
        if sa > 3 {
            let glow_col = if hash_unit(seed, stream, epoch, 8) > 0.45 { aqua } else { foam };
            canvas.push_radial_glow(pos, r * 2.6, glow_col, ga, 10);
            canvas.push_circle_stroke(pos, r, 1.0, alpha_c(foam, sa), 12);
        }
    }
}

fn paint_amethyst_velvet_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = (if is_preview { 1.55_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let orchid = Color32::from_rgb(198, 156, 255);
    let mist = Color32::from_rgb(156, 198, 255);

    // Feathered softly drifting celestial nebula glow
    let orbit_c = norm_pos(rect, 0.84, 0.44);
    let orbit_r = (rect.width().min(rect.height()) * if is_preview { 0.30 } else { 0.14 }).clamp(14.0, 72.0);
    let neb_pulse = 1.0 + 0.08 * organic_wave(t, 0.42, 1.3);
    canvas.push_radial_glow(
        orbit_c,
        orbit_r * 2.2 * neb_pulse,
        orchid,
        scaled_alpha(26, mult),
        18,
    );

    // Delicate celestial orbital rings + two incommensurate orbiting moon motes
    canvas.push_circle_stroke(orbit_c, orbit_r, 1.0, alpha_c(orchid, scaled_alpha(40, mult)), 28);
    canvas.push_circle_stroke(orbit_c, orbit_r * 0.62, 0.9, alpha_c(mist, scaled_alpha(32, mult)), 24);
    let orb_a1 = t * 0.47 + hash_range(seed, 900, 0, 0, 0.0, TAU);
    let orb_pt1 = Pos2::new(orbit_c.x + orbit_r * orb_a1.cos(), orbit_c.y + orbit_r * orb_a1.sin());
    canvas.push_radial_glow(orb_pt1, 6.5, mist, scaled_alpha(58, mult), 8);
    canvas.push_circle_filled(orb_pt1, 1.8, alpha_c(Color32::WHITE, scaled_alpha(130, mult)), 6);

    let orb_a2 = -t * 0.761 + hash_range(seed, 900, 0, 1, 0.0, TAU);
    let orb_pt2 = Pos2::new(
        orbit_c.x + (orbit_r * 0.62) * orb_a2.cos(),
        orbit_c.y + (orbit_r * 0.62) * orb_a2.sin(),
    );
    canvas.push_circle_filled(orb_pt2, 1.3, alpha_c(orchid, scaled_alpha(115, mult)), 6);

    // Organically twinkling 4-point celestial star sparkles (independent irrational rates)
    for i in 0..8u64 {
        let u = hash_range(seed, 910 + i, 0, 0, 0.54, 0.94);
        let v = hash_range(seed, 910 + i, 0, 1, 0.14, 0.84);
        let r = hash_range(seed, 910 + i, 0, 2, 3.0, 6.0);
        let freq = hash_range(seed, 910 + i, 0, 3, 1.1, 2.5);
        let phase = hash_range(seed, 910 + i, 0, 4, 0.0, TAU);
        let is_mist = i % 2 == 1;
        let twinkle = 0.35 + 0.65 * (0.5 + 0.5 * organic_wave(t, freq, phase));
        let cr = r * (0.78 + 0.28 * twinkle);
        let c = norm_pos(rect, u, v);
        let col = alpha_c(
            if is_mist { mist } else { orchid },
            (scaled_alpha(112, mult) as f32 * twinkle).round() as u8,
        );
        canvas.push_thick_segment(Pos2::new(c.x - cr, c.y), Pos2::new(c.x + cr, c.y), 1.1, col);
        canvas.push_thick_segment(Pos2::new(c.x, c.y - cr), Pos2::new(c.x, c.y + cr), 1.1, col);
        canvas.push_circle_filled(
            c,
            1.3,
            alpha_c(Color32::WHITE, (scaled_alpha(128, mult) as f32 * twinkle).round() as u8),
            6,
        );
    }

    // Unique epoch-hashed shooting stars (fresh sky origin, angle, length & color every event!)
    for m in 0..2u64 {
        let stream = 940 + m;
        let rate = hash_range(seed, stream, 0, 0, 0.16, 0.26);
        let (epoch, cycle) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        let active_window = hash_range(seed, stream, epoch, 2, 0.22, 0.38);
        if cycle < active_window {
            let p = cycle / active_window;
            let fade = (p / 0.22).min((1.0 - p) / 0.32).clamp(0.0, 1.0);
            let u0 = hash_range(seed, stream, epoch, 3, 0.58, 0.96);
            let v0 = hash_range(seed, stream, epoch, 4, 0.06, 0.42);
            let travel_u = hash_range(seed, stream, epoch, 5, -0.34, -0.16);
            let travel_v = hash_range(seed, stream, epoch, 6, 0.10, 0.26);
            let tail_frac = hash_range(seed, stream, epoch, 7, 0.22, 0.36);

            let head = norm_pos(rect, (u0 + travel_u * p).clamp(0.02, 0.98), (v0 + travel_v * p).clamp(0.02, 0.98));
            let tp = (p - tail_frac).max(0.0);
            let tail = norm_pos(rect, (u0 + travel_u * tp).clamp(0.02, 0.98), (v0 + travel_v * tp).clamp(0.02, 0.98));
            let a = (scaled_alpha(122, mult) as f32 * fade).round() as u8;
            let col = if hash_unit(seed, stream, epoch, 8) > 0.45 { mist } else { orchid };
            canvas.push_thick_segment_gradient(tail, Color32::TRANSPARENT, head, alpha_c(col, a), 0.6, 1.7);
            canvas.push_circle_filled(head, 1.5, alpha_c(Color32::WHITE, a), 6);
        }
    }
}

fn paint_oxide_midnight_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = (if is_preview { 1.5_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let cyan = Color32::from_rgb(0, 210, 255);
    let cobalt = Color32::from_rgb(60, 130, 225);

    // Smoothly breathing feathered atmospheric blooms (organic irrational drift)
    let drift_x = organic_wave(t, 0.38, 0.2) * 0.036;
    let drift_y = organic_wave(t, 0.31, 1.8) * 0.028;
    let min_dim = rect.width().min(rect.height());

    canvas.push_radial_glow(
        norm_pos(rect, 0.86 + drift_x, 0.20 + drift_y),
        min_dim * 0.52,
        cobalt,
        scaled_alpha(38, mult),
        22,
    );
    canvas.push_radial_glow(
        norm_pos(rect, 0.14 - drift_x * 0.8, 0.86 - drift_y * 0.8),
        min_dim * 0.44,
        cyan,
        scaled_alpha(24, mult),
        20,
    );

    // Unique epoch-hashed atmospheric cyan-cobalt light streaks appearing at fresh origins & angles
    for s_idx in 0..3u64 {
        let stream = 1000 + s_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.16, 0.28);
        let (epoch, p) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        if hash_unit(seed, stream, epoch, 2) < 0.22 {
            continue;
        }
        let u0 = hash_range(seed, stream, epoch, 3, 0.45, 0.84);
        let v0 = hash_range(seed, stream, epoch, 4, 0.06, 0.72);
        let du = hash_range(seed, stream, epoch, 5, 0.10, 0.24);
        let dv = hash_range(seed, stream, epoch, 6, 0.04, 0.16);
        let seg_len = hash_range(seed, stream, epoch, 7, 0.28, 0.46);

        let s_fade = (p / 0.22).min((1.0 - p) / 0.26).clamp(0.0, 1.0);
        let tp = (p - seg_len).max(0.0);
        let p0 = norm_pos(rect, (u0 + du * tp).clamp(0.02, 0.98), (v0 + dv * tp).clamp(0.02, 0.98));
        let p1 = norm_pos(rect, (u0 + du * p).clamp(0.02, 0.98), (v0 + dv * p).clamp(0.02, 0.98));
        let sa = (scaled_alpha(56, mult) as f32 * s_fade).round() as u8;
        let col = if hash_unit(seed, stream, epoch, 8) > 0.35 { cyan } else { cobalt };
        if sa > 3 {
            canvas.push_thick_segment_gradient(p0, Color32::TRANSPARENT, p1, alpha_c(col, sa), 0.8, 1.4);
        }
    }

    // Unique epoch-hashed pulsing tech horizon nodes fading in and relocating gently
    for n_idx in 0..5u64 {
        let stream = 1020 + n_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.11, 0.20);
        let (epoch, p) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        let u = hash_range(seed, stream, epoch, 2, 0.56, 0.94);
        let v = hash_range(seed, stream, epoch, 3, 0.10, 0.84);
        let fade = (p / 0.28).min((1.0 - p) / 0.32).clamp(0.0, 1.0);
        let pulse = 0.55 + 0.45 * (p * 5.0 * TAU).sin();
        let a = (scaled_alpha(64, mult) as f32 * fade * pulse).round() as u8;
        if a > 3 {
            let pos = norm_pos(rect, u, v);
            canvas.push_radial_glow(pos, 8.5, cyan, (a as f32 * 0.52) as u8, 8);
            canvas.push_circle_filled(pos, 1.35, alpha_c(cyan, a), 6);
        }
    }
}

/// Handcrafted animated Solar System theme:
/// Glowing Sun with unique epoch-hashed coronal flare bursts, 6 distinct planets on tilted
/// elliptical orbits with Kepler-like incommensurate angular velocities (including Earth+Moon
/// and ringed Saturn), deep-space stars, and unique non-repeating comets.
fn paint_solar_system_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.48_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);

    let sun_gold = Color32::from_rgb(255, 200, 84);
    let sun_amber = Color32::from_rgb(255, 134, 48);
    let sun_core = Color32::from_rgb(255, 244, 202);
    let orbit_tint = Color32::from_rgb(122, 162, 224);

    // 1. Seeded deep-space background star dust (independent irrational twinkle frequencies)
    let star_count: u64 = if compact { 12 } else if is_preview { 18 } else { 26 };
    for i in 0..star_count {
        let u = hash_range(seed, 1100 + i, 0, 0, 0.04, 0.96);
        let v = hash_range(seed, 1100 + i, 0, 1, 0.06, 0.94);
        let r = hash_range(seed, 1100 + i, 0, 2, 0.75, 1.35);
        let freq = hash_range(seed, 1100 + i, 0, 3, 0.9, 2.4);
        let ph = hash_range(seed, 1100 + i, 0, 4, 0.0, TAU);
        let tw = 0.35 + 0.65 * (0.5 + 0.5 * organic_wave(t, freq, ph));
        let a = (scaled_alpha(78, mult) as f32 * tw).round().clamp(0.0, 255.0) as u8;
        let col = match i % 4 {
            0 => Color32::from_rgb(194, 222, 255),
            1 => Color32::from_rgb(255, 238, 204),
            _ => Color32::from_rgb(236, 242, 255),
        };
        canvas.push_circle_filled(norm_pos(rect, u, v), r, alpha_c(col, a), 6);
    }

    // 2. Solar System focal center (anchored right-of-center so left UI text stays ultra-clean)
    let sun_c = if is_preview {
        norm_pos(rect, 0.78, 0.52)
    } else if compact {
        norm_pos(rect, 0.84, 0.50)
    } else {
        norm_pos(rect, 0.78, 0.48)
    };
    let min_dim = rect.width().min(rect.height());
    let sys_scale = (min_dim * if is_preview { 0.44 } else if compact { 0.46 } else { 0.40 }).clamp(22.0, 230.0);
    let tilt_y = 0.58_f32;
    let sun_r = (sys_scale * 0.135).clamp(5.5, 24.0);

    // Subtle ecliptic golden-blue heliosphere glow
    let corona_pulse = 1.0 + 0.08 * organic_wave(t, 0.55, hash_range(seed, 1150, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(sun_c, sun_r * 4.4 * corona_pulse, sun_amber, scaled_alpha(34, mult), 20);
    canvas.push_radial_glow(sun_c, sun_r * 2.2, sun_gold, scaled_alpha(64, mult), 18);

    // 3. Elliptical orbital tracks (drawn behind planets)
    struct PlanetSpec {
        orbit_frac: f32,
        speed: f32,
        radius_frac: f32,
        col: Color32,
        glow: Color32,
        has_moon: bool,
        has_rings: bool,
    }
    // Irrational/incommensurate Kepler-like angular speeds so planetary patterns never repeat
    let planets = [
        PlanetSpec {
            orbit_frac: 0.27,
            speed: 0.941,
            radius_frac: 0.028,
            col: Color32::from_rgb(198, 192, 184),
            glow: Color32::from_rgb(218, 212, 202),
            has_moon: false,
            has_rings: false,
        },
        PlanetSpec {
            orbit_frac: 0.40,
            speed: 0.618,
            radius_frac: 0.038,
            col: Color32::from_rgb(242, 204, 146),
            glow: Color32::from_rgb(255, 224, 168),
            has_moon: false,
            has_rings: false,
        },
        PlanetSpec {
            orbit_frac: 0.54,
            speed: 0.414,
            radius_frac: 0.044,
            col: Color32::from_rgb(76, 174, 255),
            glow: Color32::from_rgb(112, 212, 255),
            has_moon: true,
            has_rings: false,
        },
        PlanetSpec {
            orbit_frac: 0.67,
            speed: 0.279,
            radius_frac: 0.034,
            col: Color32::from_rgb(236, 108, 74),
            glow: Color32::from_rgb(255, 142, 98),
            has_moon: false,
            has_rings: false,
        },
        PlanetSpec {
            orbit_frac: 0.84,
            speed: 0.167,
            radius_frac: 0.064,
            col: Color32::from_rgb(228, 172, 118),
            glow: Color32::from_rgb(246, 198, 144),
            has_moon: false,
            has_rings: false,
        },
        PlanetSpec {
            orbit_frac: 1.02,
            speed: 0.109,
            radius_frac: 0.052,
            col: Color32::from_rgb(244, 218, 152),
            glow: Color32::from_rgb(252, 232, 178),
            has_moon: false,
            has_rings: true,
        },
    ];

    let visible_planets = if compact { 4 } else { planets.len() };
    let ellipse_segs = if is_preview { 24 } else { 32 };
    for (p_idx, pl) in planets[..visible_planets].iter().enumerate() {
        let rx = sys_scale * pl.orbit_frac * 1.15;
        let ry = sys_scale * pl.orbit_frac * tilt_y;
        let track_a = scaled_alpha(26 - (p_idx as u8) * 2, mult);
        let track_col = alpha_c(orbit_tint, track_a);
        let mut prev = Pos2::new(sun_c.x + rx, sun_c.y);
        for s in 1..=ellipse_segs {
            let a = (s as f32 / ellipse_segs as f32) * TAU;
            let cur = Pos2::new(sun_c.x + rx * a.cos(), sun_c.y + ry * a.sin());
            canvas.push_thick_segment(prev, cur, 0.85, track_col);
            prev = cur;
        }
    }

    // 4. Sun core + unique epoch-hashed solar flare coronal prominences
    canvas.push_circle_filled(sun_c, sun_r, alpha_c(sun_gold, scaled_alpha(132, mult)), 22);
    canvas.push_circle_filled(sun_c, sun_r * 0.68, alpha_c(sun_core, scaled_alpha(148, mult)), 18);

    for f_idx in 0..3u64 {
        let stream = 1160 + f_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.22, 0.38);
        let (epoch, p) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        if hash_unit(seed, stream, epoch, 2) < 0.35 {
            continue;
        }
        let angle = hash_range(seed, stream, epoch, 3, 0.0, TAU);
        let flare_len = sun_r * hash_range(seed, stream, epoch, 4, 0.55, 1.35);
        let fade = (p / 0.25).min((1.0 - p) / 0.45).clamp(0.0, 1.0);
        let dir = Vec2::new(angle.cos(), angle.sin());
        let base_pt = sun_c + dir * (sun_r * 0.88);
        let tip_pt = sun_c + dir * (sun_r + flare_len * (0.4 + 0.6 * p));
        let fa = (scaled_alpha(96, mult) as f32 * fade).round() as u8;
        if fa > 4 {
            canvas.push_thick_segment_gradient(base_pt, alpha_c(sun_amber, fa), tip_pt, Color32::TRANSPARENT, 2.2, 0.6);
        }
    }

    // 5. Render each orbiting planet (with Earth's moon and Saturn's tilted rings!)
    for (p_idx, pl) in planets[..visible_planets].iter().enumerate() {
        let init_a = hash_range(seed, 1180 + p_idx as u64, 0, 0, 0.0, TAU);
        let angle = init_a + t * pl.speed;
        let rx = sys_scale * pl.orbit_frac * 1.15;
        let ry = sys_scale * pl.orbit_frac * tilt_y;
        let pos = Pos2::new(sun_c.x + rx * angle.cos(), sun_c.y + ry * angle.sin());
        let depth_scale = 0.88 + 0.18 * angle.sin();
        let pr = (sys_scale * pl.radius_frac * depth_scale).clamp(2.2, 11.0);
        let pa = scaled_alpha(if is_preview { 196 } else { 142 }, mult);

        if pl.has_rings {
            // Back + front tilted translucent planetary rings for Saturn
            let ring_rx = pr * 2.25;
            let ring_ry = pr * 0.72;
            let tilt = -0.34_f32;
            let (ct, st) = (tilt.cos(), tilt.sin());
            let ring_c = alpha_c(Color32::from_rgb(248, 224, 166), scaled_alpha(92, mult));
            let r_segs = 18usize;
            let mut prev = Pos2::ZERO;
            for s in 0..=r_segs {
                let ra = (s as f32 / r_segs as f32) * TAU;
                let lx = ring_rx * ra.cos();
                let ly = ring_ry * ra.sin();
                let pt = Pos2::new(pos.x + lx * ct - ly * st, pos.y + lx * st + ly * ct);
                if s > 0 {
                    canvas.push_thick_segment(prev, pt, (pr * 0.26).clamp(1.0, 2.4), ring_c);
                }
                prev = pt;
            }
        }

        canvas.push_radial_glow(pos, pr * 2.8, pl.glow, scaled_alpha(48, mult), 10);
        canvas.push_circle_filled(pos, pr, alpha_c(pl.col, pa), 14);
        // Subtle sunlit crescent highlight toward the Sun
        let to_sun = (sun_c - pos).normalized();
        canvas.push_circle_filled(
            pos + to_sun * (pr * 0.26),
            (pr * 0.42).max(0.9),
            alpha_c(Color32::from_rgb(255, 250, 236), (pa as f32 * 0.42) as u8),
            8,
        );

        if pl.has_moon {
            let moon_a = t * 2.718 + init_a;
            let moon_r_orb = pr * 2.15;
            let moon_pos = Pos2::new(
                pos.x + moon_r_orb * moon_a.cos(),
                pos.y + moon_r_orb * 0.65 * moon_a.sin(),
            );
            canvas.push_circle_filled(
                moon_pos,
                (pr * 0.30).clamp(1.0, 2.4),
                alpha_c(Color32::from_rgb(228, 236, 248), pa),
                8,
            );
        }
    }

    // 6. Unique epoch-hashed deep-space comets sweeping past on fresh non-repeating trajectories
    for c_idx in 0..2u64 {
        let stream = 1220 + c_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.11, 0.19);
        let (epoch, cycle) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        let active_win = hash_range(seed, stream, epoch, 2, 0.34, 0.56);
        if cycle < active_win && hash_unit(seed, stream, epoch, 3) > 0.25 {
            let p = cycle / active_win;
            let fade = (p / 0.20).min((1.0 - p) / 0.28).clamp(0.0, 1.0);
            let from_right = hash_unit(seed, stream, epoch, 4) > 0.35;
            let u0 = if from_right {
                hash_range(seed, stream, epoch, 5, 0.80, 0.99)
            } else {
                hash_range(seed, stream, epoch, 5, 0.18, 0.45)
            };
            let v0 = hash_range(seed, stream, epoch, 6, 0.05, 0.34);
            let du = if from_right {
                hash_range(seed, stream, epoch, 7, -0.52, -0.24)
            } else {
                hash_range(seed, stream, epoch, 7, 0.24, 0.48)
            };
            let dv = hash_range(seed, stream, epoch, 8, 0.14, 0.46);
            let curve = hash_range(seed, stream, epoch, 9, -0.07, 0.07);

            let eval_comet = |s: f32| -> Pos2 {
                let u = (u0 + du * s).clamp(0.02, 0.98);
                let v = (v0 + dv * s + (s * std::f32::consts::PI).sin() * curve).clamp(0.02, 0.98);
                norm_pos(rect, u, v)
            };
            let head = eval_comet(p);
            let tail = eval_comet((p - 0.22).max(0.0));
            let a = (scaled_alpha(126, mult) as f32 * fade).round() as u8;
            let tint = if hash_unit(seed, stream, epoch, 10) > 0.35 {
                Color32::from_rgb(138, 224, 255)
            } else {
                Color32::from_rgb(255, 222, 146)
            };
            if a > 4 {
                canvas.push_thick_segment_gradient(tail, Color32::TRANSPARENT, head, alpha_c(tint, a), 0.7, 2.0);
                canvas.push_radial_glow(head, 7.5, tint, (a as f32 * 0.65) as u8, 8);
                canvas.push_circle_filled(head, 1.7, alpha_c(Color32::WHITE, a), 6);
            }
        }
    }
}

/// Handcrafted animated Star Gazer theme:
/// Drifting Milky Way nebula veil, luminous breathing constellations, multi-depth spectral
/// starfield with diffraction spikes & irrational independent twinkles, and 3 unique
/// non-repeating epoch-hashed shooting star / rare golden bolide meteor streams.
fn paint_star_gazer_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.48_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);

    let star_ice = Color32::from_rgb(154, 220, 255);
    let star_gold = Color32::from_rgb(255, 222, 148);
    let nebula_indigo = Color32::from_rgb(66, 98, 212);
    let nebula_rose = Color32::from_rgb(164, 92, 214);
    let min_dim = rect.width().min(rect.height());

    // 1. Soft Milky Way diagonal nebula dust clouds drifting via irrational harmonics
    let drift_a = organic_wave(t, 0.22, hash_range(seed, 1300, 0, 0, 0.0, TAU)) * 0.032;
    let drift_b = organic_wave(t, 0.19, hash_range(seed, 1300, 0, 1, 0.0, TAU)) * 0.026;
    canvas.push_radial_glow(
        norm_pos(rect, 0.84 + drift_a, 0.24 + drift_b),
        min_dim * 0.56,
        nebula_indigo,
        scaled_alpha(30, mult),
        20,
    );
    canvas.push_radial_glow(
        norm_pos(rect, 0.62 - drift_b, 0.50 + drift_a),
        min_dim * 0.44,
        nebula_rose,
        scaled_alpha(20, mult),
        18,
    );
    canvas.push_radial_glow(
        norm_pos(rect, 0.30 + drift_a * 0.7, 0.78 - drift_b),
        min_dim * 0.42,
        star_ice,
        scaled_alpha(15, mult),
        18,
    );

    // 2. Delicate glowing constellations on the right & upper night sky (independent shimmer)
    let constellation_nodes: &[(f32, f32)] = &[
        // Cluster A (Cassiopeia-like W arc in upper-right)
        (0.64, 0.22),
        (0.71, 0.16),
        (0.78, 0.25),
        (0.85, 0.18),
        (0.92, 0.27),
        // Cluster B (Observatory kite/diamond in lower-right)
        (0.74, 0.52),
        (0.83, 0.44),
        (0.91, 0.58),
        (0.80, 0.72),
        (0.68, 0.66),
    ];
    let constellation_edges: &[(usize, usize)] = &[
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 4),
        (5, 6),
        (6, 7),
        (7, 8),
        (8, 9),
        (9, 5),
        (5, 7),
    ];

    let jitter_node = |idx: usize| -> Pos2 {
        let (bu, bv) = constellation_nodes[idx];
        let ju = hash_range(seed, 1310 + idx as u64, 0, 0, -0.025, 0.025);
        let jv = hash_range(seed, 1310 + idx as u64, 0, 1, -0.025, 0.025);
        norm_pos(rect, (bu + ju).clamp(0.06, 0.96), (bv + jv).clamp(0.08, 0.92))
    };

    let edge_count = if compact { 4 } else { constellation_edges.len() };
    for (e_idx, &(a_i, b_i)) in constellation_edges[..edge_count].iter().enumerate() {
        let shimmer = 0.55 + 0.45 * organic_wave(t, 0.48 + e_idx as f32 * 0.07, e_idx as f32 * 1.3);
        let line_a = (scaled_alpha(36, mult) as f32 * shimmer).round() as u8;
        if line_a > 2 {
            canvas.push_thick_segment(
                jitter_node(a_i),
                jitter_node(b_i),
                0.85,
                alpha_c(star_ice, line_a),
            );
        }
    }

    let node_count = if compact { 5 } else { constellation_nodes.len() };
    for idx in 0..node_count {
        let p = jitter_node(idx);
        let freq = hash_range(seed, 1330 + idx as u64, 0, 0, 1.0, 2.2);
        let ph = hash_range(seed, 1330 + idx as u64, 0, 1, 0.0, TAU);
        let tw = 0.48 + 0.52 * (0.5 + 0.5 * organic_wave(t, freq, ph));
        let a = (scaled_alpha(152, mult) as f32 * tw).round().clamp(0.0, 255.0) as u8;
        let tint = if idx % 3 == 0 { star_gold } else { star_ice };
        let spike = (3.4 + (idx % 3) as f32 * 1.1) * (0.8 + 0.25 * tw);
        canvas.push_radial_glow(p, spike * 2.2, tint, (a as f32 * 0.36) as u8, 8);
        canvas.push_thick_segment(Pos2::new(p.x - spike, p.y), Pos2::new(p.x + spike, p.y), 0.9, alpha_c(tint, a));
        canvas.push_thick_segment(Pos2::new(p.x, p.y - spike), Pos2::new(p.x, p.y + spike), 0.9, alpha_c(tint, a));
        canvas.push_circle_filled(p, 1.5, alpha_c(Color32::WHITE, a), 6);
    }

    // 3. Multi-depth spectral starfield (every star has its own hashed coordinates, color & irrational twinkle)
    let star_count: u64 = if compact { 16 } else if is_preview { 24 } else { 38 };
    for i in 0..star_count {
        let stream = 1360 + i;
        let u = hash_range(seed, stream, 0, 0, 0.04, 0.96);
        let v = hash_range(seed, stream, 0, 1, 0.05, 0.95);
        let r = hash_range(seed, stream, 0, 2, 0.75, 1.85);
        let freq = hash_range(seed, stream, 0, 3, 0.85, 2.95);
        let ph = hash_range(seed, stream, 0, 4, 0.0, TAU);
        let tw = 0.25 + 0.75 * (0.5 + 0.5 * organic_wave(t, freq, ph));
        let a = (scaled_alpha(118, mult) as f32 * tw).round().clamp(0.0, 255.0) as u8;
        let col = match hash_u64(seed, stream, 0, 5) % 5 {
            0 => star_ice,
            1 => star_gold,
            2 => Color32::from_rgb(230, 198, 255),
            _ => Color32::from_rgb(242, 248, 255),
        };
        if a > 4 {
            let pos = norm_pos(rect, u, v);
            canvas.push_circle_filled(pos, r, alpha_c(col, a), 6);
            if r > 1.55 {
                let cr = r * 2.4 * (0.7 + 0.3 * tw);
                canvas.push_thick_segment(Pos2::new(pos.x - cr, pos.y), Pos2::new(pos.x + cr, pos.y), 0.7, alpha_c(col, a / 2));
                canvas.push_thick_segment(Pos2::new(pos.x, pos.y - cr), Pos2::new(pos.x, pos.y + cr), 0.7, alpha_c(col, a / 2));
            }
        }
    }

    // 4. Three independent epoch-hashed shooting star & rare golden bolide meteor streams
    // Every meteor picks a brand-new unique entry point, angle, speed, length, color & quiet gap!
    for m_idx in 0..3u64 {
        let stream = 1440 + m_idx;
        let rate = hash_range(seed, stream, 0, 0, 0.15, 0.29);
        let (epoch, cycle) = epoch_life(t, rate, hash_unit(seed, stream, 0, 1));
        let active_window = hash_range(seed, stream, epoch, 2, 0.16, 0.34);
        let appears = hash_unit(seed, stream, epoch, 3) > 0.22;
        if appears && cycle < active_window {
            let p = cycle / active_window;
            let fade = (p / 0.18).min((1.0 - p) / 0.34).clamp(0.0, 1.0);

            let is_bolide = hash_unit(seed, stream, epoch, 4) > 0.80;
            let start_u = hash_range(seed, stream, epoch, 5, 0.22, 0.98);
            let start_v = hash_range(seed, stream, epoch, 6, 0.04, 0.52);
            let angle = hash_range(seed, stream, epoch, 7, 2.28, 2.94); // varied downward-left sky angles
            let dist = hash_range(seed, stream, epoch, 8, 0.20, 0.44);
            let tail_frac = hash_range(seed, stream, epoch, 9, 0.24, 0.42);

            let du = angle.cos() * dist;
            let dv = angle.sin() * dist * 0.72;
            let tp = (p - tail_frac).max(0.0);
            let head = norm_pos(rect, (start_u + du * p).clamp(0.02, 0.98), (start_v + dv * p).clamp(0.02, 0.98));
            let tail = norm_pos(rect, (start_u + du * tp).clamp(0.02, 0.98), (start_v + dv * tp).clamp(0.02, 0.98));

            let streak_col = if is_bolide {
                star_gold
            } else if hash_unit(seed, stream, epoch, 10) > 0.4 {
                star_ice
            } else {
                Color32::from_rgb(174, 250, 232)
            };
            let base_a = if is_bolide { 172 } else { 132 };
            let a = (scaled_alpha(base_a, mult) as f32 * fade).round().clamp(0.0, 255.0) as u8;
            if a > 4 {
                canvas.push_thick_segment_gradient(
                    tail,
                    Color32::TRANSPARENT,
                    head,
                    alpha_c(streak_col, a),
                    0.5,
                    if is_bolide { 2.4 } else { 1.6 },
                );
                if is_bolide {
                    canvas.push_radial_glow(head, 11.0, star_gold, (a as f32 * 0.65) as u8, 10);
                }
                canvas.push_circle_filled(head, if is_bolide { 2.1 } else { 1.4 }, alpha_c(Color32::WHITE, a), 6);
            }
        }
    }
}

/// Handcrafted Glacier Frost animated backdrop:
/// Faceted crystal ice prisms along the right horizon, subtle polar refraction beams,
/// and deterministic non-repeating wind-drifted 6-point snowflakes & diamond frost dust.
fn paint_glacier_frost_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.48_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let min_dim = rect.width().min(rect.height());

    let ice_cyan = Color32::from_rgb(132, 218, 255);
    let frost_white = Color32::from_rgb(226, 244, 255);
    let deep_glacier = Color32::from_rgb(56, 128, 192);

    // 1. Soft glacial horizon blooms
    let drift = organic_wave(t, 0.24, hash_range(seed, 2100, 0, 0, 0.0, TAU)) * 0.03;
    canvas.push_radial_glow(
        norm_pos(rect, 0.84 + drift, 0.78),
        min_dim * 0.58,
        deep_glacier,
        scaled_alpha(36, mult),
        20,
    );
    canvas.push_radial_glow(
        norm_pos(rect, 0.72 - drift * 0.7, 0.26),
        min_dim * 0.44,
        ice_cyan,
        scaled_alpha(24, mult),
        18,
    );

    // 2. Faceted hexagonal/crystalline ice spires rising along the right edge
    let spire_count = if compact { 3 } else { 5 };
    for i in 0..spire_count {
        let base_u = 0.68 + (i as f32) * 0.068 + hash_range(seed, 2110 + i as u64, 0, 0, -0.015, 0.015);
        let h_frac = hash_range(seed, 2110 + i as u64, 0, 1, 0.24, 0.56);
        let w_frac = hash_range(seed, 2110 + i as u64, 0, 2, 0.025, 0.048);
        let shimmer = 0.65 + 0.35 * organic_wave(t, 0.45 + i as f32 * 0.11, i as f32 * 1.4);

        let base_l = norm_pos(rect, (base_u - w_frac).clamp(0.05, 0.99), 1.02);
        let base_r = norm_pos(rect, (base_u + w_frac).clamp(0.05, 0.99), 1.02);
        let base_m = norm_pos(rect, base_u.clamp(0.05, 0.99), 1.02);
        let tip = norm_pos(rect, (base_u + w_frac * 0.12).clamp(0.05, 0.98), (1.0 - h_frac).clamp(0.18, 0.90));

        let left_a = (scaled_alpha(30, mult) as f32 * shimmer).round() as u8;
        let right_a = (scaled_alpha(48, mult) as f32 * shimmer).round() as u8;
        canvas.push_triangle(
            tip,
            alpha_c(frost_white, right_a),
            base_l,
            alpha_c(deep_glacier, left_a),
            base_m,
            alpha_c(ice_cyan, left_a),
        );
        canvas.push_triangle(
            tip,
            alpha_c(frost_white, right_a),
            base_m,
            alpha_c(ice_cyan, left_a),
            base_r,
            alpha_c(deep_glacier, (left_a as f32 * 0.6) as u8),
        );
        canvas.push_thick_segment_gradient(
            tip,
            alpha_c(frost_white, (scaled_alpha(96, mult) as f32 * shimmer).round() as u8),
            base_m,
            Color32::TRANSPARENT,
            1.1,
            0.6,
        );
    }

    // 3. Unique epoch-hashed drifting 6-point snowflakes & ice dust motes
    let flake_count = if is_preview { 14 } else if compact { 10 } else { 22 };
    for i in 0..flake_count {
        let s = 2140 + i as u64;
        let rate = hash_range(seed, s, 0, 0, 0.065, 0.155);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.04, 1.02);
        let wind = hash_range(seed, s, epoch, 3, -0.14, -0.04);
        let sway = organic_wave(t + i as f32 * 0.7, 0.9, hash_range(seed, s, epoch, 4, 0.0, TAU)) * 0.024;
        let u = start_u + wind * life + sway;
        let v = -0.06 + life * 1.14;
        let p = norm_pos(rect, u, v);

        let fade = (life * 6.0).min(1.0) * ((1.0 - life) * 5.0).min(1.0);
        let radius = hash_range(seed, s, epoch, 5, 1.6, if is_preview { 4.2 } else { 5.4 });
        let a = (scaled_alpha(128, mult) as f32 * fade).round() as u8;
        if a <= 3 {
            continue;
        }
        let col = if i % 3 == 0 { frost_white } else { ice_cyan };
        if radius >= 3.2 {
            let rot = life * 1.6 + hash_range(seed, s, epoch, 6, 0.0, TAU);
            for arm in 0..3 {
                let ang = rot + (arm as f32) * (std::f32::consts::PI / 3.0);
                let dv = Vec2::new(ang.cos(), ang.sin()) * radius;
                canvas.push_thick_segment(p - dv, p + dv, 0.85, alpha_c(col, a));
            }
            canvas.push_radial_glow(p, radius * 1.6, ice_cyan, (a as f32 * 0.35) as u8, 8);
        } else {
            canvas.push_circle_filled(p, radius * 0.65, alpha_c(col, a), 6);
        }
    }
}

/// Handcrafted Volcanic Magma animated backdrop:
/// Basalt magma fissures pulsing with slow convection glow, rising incandescent thermal plumes,
/// and deterministic turbulent volcanic sparks across unique epochs.
fn paint_volcanic_magma_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.48_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let min_dim = rect.width().min(rect.height());

    let magma_red = Color32::from_rgb(218, 56, 22);
    let lava_orange = Color32::from_rgb(255, 138, 48);
    let core_gold = Color32::from_rgb(255, 224, 126);

    // 1. Deep caldera underglow pulsing slowly along bottom-right
    let pulse = 0.72 + 0.28 * organic_wave(t, 0.55, hash_range(seed, 2200, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(
        norm_pos(rect, 0.82, 0.94),
        min_dim * 0.68,
        magma_red,
        (scaled_alpha(48, mult) as f32 * pulse).round() as u8,
        20,
    );
    canvas.push_radial_glow(
        norm_pos(rect, 0.64, 0.98),
        min_dim * 0.48,
        lava_orange,
        (scaled_alpha(34, mult) as f32 * pulse).round() as u8,
        18,
    );

    // 2. Jagged glowing basalt magma fissures radiating upward from bottom-right
    let fissure_count = if compact { 3 } else { 5 };
    for f in 0..fissure_count {
        let s = 2210 + f as u64;
        let mut cur_u = 0.56 + (f as f32) * 0.095 + hash_range(seed, s, 0, 0, -0.02, 0.02);
        let mut cur_v = 1.02_f32;
        let segs = if is_preview { 4 } else { 6 };
        let vein_pulse = 0.60 + 0.40 * organic_wave(t, 0.75 + f as f32 * 0.14, hash_range(seed, s, 0, 1, 0.0, TAU));
        let outer_a = (scaled_alpha(64, mult) as f32 * vein_pulse).round() as u8;
        let inner_a = (scaled_alpha(132, mult) as f32 * vein_pulse).round() as u8;
        for step in 0..segs {
            let frac = (step as f32) / (segs as f32);
            let next_u = (cur_u + hash_range(seed, s, 0, 10 + step as u64, -0.045, 0.045)).clamp(0.42, 0.98);
            let next_v = (cur_v - hash_range(seed, s, 0, 20 + step as u64, 0.08, 0.14)).clamp(0.18, 1.02);
            let p0 = norm_pos(rect, cur_u, cur_v);
            let p1 = norm_pos(rect, next_u, next_v);
            let w0 = (1.0 - frac * 0.7) * 5.2;
            let w1 = (1.0 - (frac + 1.0 / segs as f32) * 0.7).max(0.15) * 5.2;
            canvas.push_thick_segment_gradient(
                p0,
                alpha_c(magma_red, outer_a),
                p1,
                alpha_c(lava_orange, (outer_a as f32 * 0.7) as u8),
                w0,
                w1,
            );
            canvas.push_thick_segment_gradient(
                p0,
                alpha_c(core_gold, inner_a),
                p1,
                alpha_c(lava_orange, (inner_a as f32 * 0.6) as u8),
                w0 * 0.34,
                w1 * 0.34,
            );
            cur_u = next_u;
            cur_v = next_v;
        }
    }

    // 3. Unique epoch-hashed rising incandescent sparks & embers
    let spark_count = if is_preview { 14 } else if compact { 10 } else { 24 };
    for i in 0..spark_count {
        let s = 2250 + i as u64;
        let rate = hash_range(seed, s, 0, 0, 0.14, 0.34);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let base_u = hash_range(seed, s, epoch, 2, 0.12, 0.98);
        let curl = organic_wave(t + i as f32 * 0.4, 1.4, hash_range(seed, s, epoch, 3, 0.0, TAU)) * 0.038;
        let u = base_u + curl * life;
        let v = 1.04 - life * hash_range(seed, s, epoch, 4, 0.65, 1.10);
        let head = norm_pos(rect, u, v);
        let tail = norm_pos(rect, u - curl * 0.15, (v + 0.045).min(1.06));

        let fade = (life * 7.0).min(1.0) * ((1.0 - life) * 3.5).min(1.0);
        let a = (scaled_alpha(154, mult) as f32 * fade).round() as u8;
        if a <= 3 {
            continue;
        }
        let col = if i % 3 == 0 { core_gold } else { lava_orange };
        canvas.push_thick_segment_gradient(tail, Color32::TRANSPARENT, head, alpha_c(col, a), 0.5, 1.7);
        canvas.push_radial_glow(head, 4.8, lava_orange, (a as f32 * 0.42) as u8, 8);
    }
}

/// Handcrafted Emerald Matrix animated backdrop:
/// Multi-depth falling CRT phosphor digital rain columns with bright leading glyphs,
/// fading segmented trails, and subtle emerald terminal bloom.
fn paint_emerald_matrix_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.45_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let min_dim = rect.width().min(rect.height());

    let phosphor_bright = Color32::from_rgb(174, 255, 204);
    let matrix_green = Color32::from_rgb(56, 238, 126);
    let deep_green = Color32::from_rgb(20, 118, 62);

    // 1. Subtle phosphor ambient bloom on right & upper edges
    let hum = 0.78 + 0.22 * organic_wave(t, 0.62, hash_range(seed, 2300, 0, 0, 0.0, TAU));
    canvas.push_radial_glow(
        norm_pos(rect, 0.84, 0.34),
        min_dim * 0.56,
        deep_green,
        (scaled_alpha(38, mult) as f32 * hum).round() as u8,
        18,
    );
    canvas.push_radial_glow(
        norm_pos(rect, 0.66, 0.76),
        min_dim * 0.42,
        matrix_green,
        (scaled_alpha(18, mult) as f32 * hum).round() as u8,
        16,
    );

    // 2. Cascading epoch-hashed digital rain streams
    let col_count = if is_preview { 14 } else if compact { 12 } else { 24 };
    for i in 0..col_count {
        let s = 2320 + i as u64;
        let rate = hash_range(seed, s, 0, 0, 0.18, 0.46);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        // Concentrate slightly more columns on the right half so PreviewCard shines cleanly
        let lane = if is_preview && i < 8 {
            hash_range(seed, s, epoch, 2, 0.46, 0.97)
        } else {
            hash_range(seed, s, epoch, 2, 0.04, 0.97)
        };
        let head_v = -0.10 + life * 1.38;
        let segs: usize = if is_preview { 5 } else { 7 };
        let step_v = hash_range(seed, s, epoch, 3, 0.042, 0.072);
        let col_w = hash_range(seed, s, epoch, 4, 2.0, if is_preview { 3.4 } else { 4.2 });
        let seg_h = (rect.height() * step_v * 0.66).clamp(3.0, 12.0);
        let base_fade = ((1.0 - life) * 4.5).min(1.0);

        for k in 0..segs {
            let sv = head_v - (k as f32) * step_v;
            if sv < -0.05 || sv > 1.05 {
                continue;
            }
            let tail_k = 1.0 - (k as f32 / segs as f32);
            let glyph_flicker = 0.62
                + 0.38 * hash_unit(seed, s, epoch.wrapping_add((t * 7.0) as u64), 20 + k as u64);
            let a = (scaled_alpha(if k == 0 { 164 } else { 96 }, mult) as f32
                * tail_k
                * base_fade
                * glyph_flicker)
                .round()
                .clamp(0.0, 255.0) as u8;
            if a <= 3 {
                continue;
            }
            let p = norm_pos(rect, lane, sv);
            let glyph_w = if k == 0 {
                col_w
            } else {
                col_w * (0.55 + 0.45 * hash_unit(seed, s, epoch, 40 + k as u64))
            };
            let cell = Rect::from_center_size(p, Vec2::new(glyph_w, seg_h));
            let col = if k == 0 { phosphor_bright } else { matrix_green };
            canvas.push_rect_filled(cell, alpha_c(col, a));
            if k == 0 {
                canvas.push_radial_glow(p, col_w * 2.4, matrix_green, (a as f32 * 0.38) as u8, 8);
            }
        }
    }
}

/// Handcrafted Stormfront Lightning animated backdrop:
/// Rolling layered thunderhead clouds along the top horizon, angled wind-driven rain streaks,
/// and deterministic forked lightning discharges illuminating the sky across unique epochs.
fn paint_stormfront_lightning_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.48_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let min_dim = rect.width().min(rect.height());

    let cloud_slate = Color32::from_rgb(54, 68, 108);
    let storm_violet = Color32::from_rgb(138, 126, 224);
    let arc_blue = Color32::from_rgb(156, 212, 255);
    let bolt_white = Color32::from_rgb(242, 248, 255);

    // Compute live lightning flash intensity from 2 independent non-repeating storm bolt epochs
    let mut bolt_flash_total = 0.0_f32;
    let mut active_bolts: [(u64, u64, f32); 2] = [(0, 0, 0.0); 2];
    for b in 0..2usize {
        let s = 2420 + b as u64;
        let rate = if b == 0 { 0.27 } else { 0.19 };
        let phase = hash_unit(seed, s, 0, 0);
        let (epoch, life) = epoch_life(t, rate, phase);
        // Brief dramatic double-flicker discharge during the active window [0.06..0.28]
        let flash = if life >= 0.06 && life <= 0.28 {
            let local = (life - 0.06) / 0.22;
            let primary = (1.0 - (local * 2.2).min(1.0)).powf(1.6);
            let restrike = if local > 0.36 && local < 0.72 {
                let r = (local - 0.36) / 0.36;
                (1.0 - r).powf(2.0) * 0.72
            } else {
                0.0
            };
            primary.max(restrike)
        } else if is_preview && b == 0 {
            // Keep preview cards subtly energized so users always see the lightning identity
            0.48
        } else {
            0.0
        };
        active_bolts[b] = (s, epoch, flash);
        bolt_flash_total = bolt_flash_total.max(flash);
    }

    // 1. Rolling thunderhead cloud bank illuminated by active flashes
    let cloud_drift = organic_wave(t, 0.18, hash_range(seed, 2400, 0, 0, 0.0, TAU)) * 0.04;
    let cloud_boost = 1.0 + bolt_flash_total * 0.9;
    for c in 0..4usize {
        let cu = 0.50 + (c as f32) * 0.15 + cloud_drift * (if c % 2 == 0 { 1.0 } else { -0.7 });
        let cv = 0.10 + (c % 2) as f32 * 0.07;
        let col = if c % 2 == 0 { cloud_slate } else { storm_violet };
        canvas.push_radial_glow(
            norm_pos(rect, cu, cv),
            min_dim * (0.34 + (c % 2) as f32 * 0.10),
            col,
            (scaled_alpha(28, mult) as f32 * cloud_boost).min(110.0) as u8,
            16,
        );
    }

    // 2. Jagged forked lightning bolts
    for &(s, epoch, flash) in &active_bolts {
        if flash <= 0.03 {
            continue;
        }
        let mut cur_u = hash_range(seed, s, epoch, 1, 0.56, 0.92);
        let mut cur_v = 0.04_f32;
        let steps = if is_preview { 5 } else { 7 };
        let origin = norm_pos(rect, cur_u, cur_v + 0.06);
        canvas.push_radial_glow(
            origin,
            min_dim * 0.36,
            arc_blue,
            (scaled_alpha(52, mult) as f32 * flash).round() as u8,
            14,
        );
        for k in 0..steps {
            let next_u = (cur_u + hash_range(seed, s, epoch, 10 + k as u64, -0.055, 0.055)).clamp(0.42, 0.97);
            let next_v = (cur_v + hash_range(seed, s, epoch, 20 + k as u64, 0.10, 0.16)).min(0.96);
            let p0 = norm_pos(rect, cur_u, cur_v);
            let p1 = norm_pos(rect, next_u, next_v);
            let glow_a = (scaled_alpha(96, mult) as f32 * flash).round() as u8;
            let core_a = (scaled_alpha(196, mult) as f32 * flash).round() as u8;
            canvas.push_thick_segment(p0, p1, 4.4, alpha_c(arc_blue, glow_a));
            canvas.push_thick_segment(p0, p1, 1.5, alpha_c(bolt_white, core_a));

            // Deterministic secondary fork branch on middle segments
            if k == 2 || k == 4 {
                let dir = if hash_unit(seed, s, epoch, 30 + k as u64) > 0.5 { 1.0 } else { -1.0 };
                let mid = norm_pos(
                    rect,
                    (next_u + dir * 0.045).clamp(0.35, 0.98),
                    (next_v + 0.09).min(0.96),
                );
                let tip = norm_pos(
                    rect,
                    (next_u + dir * 0.085).clamp(0.32, 0.98),
                    (next_v + 0.17).min(0.98),
                );
                canvas.push_thick_segment(p1, mid, 2.4, alpha_c(arc_blue, (glow_a as f32 * 0.7) as u8));
                canvas.push_thick_segment(p1, mid, 0.95, alpha_c(bolt_white, (core_a as f32 * 0.75) as u8));
                canvas.push_thick_segment_gradient(
                    mid,
                    alpha_c(bolt_white, (core_a as f32 * 0.6) as u8),
                    tip,
                    Color32::TRANSPARENT,
                    0.85,
                    0.4,
                );
            }
            cur_u = next_u;
            cur_v = next_v;
        }
    }

    // 3. Diagonal wind-driven rain streaks across unique epochs
    let rain_count = if is_preview { 14 } else if compact { 12 } else { 24 };
    for i in 0..rain_count {
        let s = 2460 + i as u64;
        let rate = hash_range(seed, s, 0, 0, 0.55, 1.15);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.08, 1.12);
        let u = start_u - life * 0.22;
        let v = -0.08 + life * 1.18;
        let p0 = norm_pos(rect, u, v);
        let p1 = norm_pos(rect, u - 0.022, v + 0.105);
        let a = (scaled_alpha(52, mult) as f32 * (0.65 + 0.35 * bolt_flash_total)).round() as u8;
        if a > 3 {
            canvas.push_thick_segment_gradient(p0, Color32::TRANSPARENT, p1, alpha_c(arc_blue, a), 0.5, 1.0);
        }
    }
}

/// Handcrafted Autumn Maple (Momiji) animated backdrop:
/// Warm golden-hour dusk glow, illustrated silhouetted maple bough along the right edge,
/// and deterministic fluttering crimson-amber maple leaves tumbling on autumn gusts.
fn paint_autumn_maple_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.48_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let min_dim = rect.width().min(rect.height());

    let maple_red = Color32::from_rgb(228, 76, 42);
    let maple_orange = Color32::from_rgb(255, 152, 68);
    let maple_gold = Color32::from_rgb(248, 208, 108);
    let bark = Color32::from_rgb(66, 40, 32);
    let bark_hi = Color32::from_rgb(138, 78, 52);

    // 1. Warm golden-hour twilight haze
    let haze = organic_wave(t, 0.20, hash_range(seed, 2500, 0, 0, 0.0, TAU)) * 0.025;
    canvas.push_radial_glow(
        norm_pos(rect, 0.84 + haze, 0.28),
        min_dim * 0.56,
        maple_orange,
        scaled_alpha(32, mult),
        18,
    );
    canvas.push_radial_glow(
        norm_pos(rect, 0.66 - haze, 0.72),
        min_dim * 0.44,
        maple_gold,
        scaled_alpha(20, mult),
        16,
    );

    // 2. Silhouetted autumn maple bough sweeping from top-right with sway
    let sway = organic_wave(t, 0.48, hash_range(seed, 2505, 0, 0, 0.0, TAU)) * 0.014;
    let b0 = norm_pos(rect, 1.02, 0.16);
    let b1 = norm_pos(rect, 0.82, 0.26 + sway);
    let b2 = norm_pos(rect, 0.62, 0.22 + sway * 1.6);
    let bark_a = scaled_alpha(126, mult);
    draw_tapered_branch(
        canvas,
        b0,
        b1,
        b2,
        if is_preview { 4.2 } else { 7.4 },
        1.2,
        alpha_c(bark, bark_a),
        alpha_c(bark_hi, (bark_a as f32 * 0.55) as u8),
        7,
    );
    let t0 = norm_pos(rect, 0.86, 0.22 + sway * 0.6);
    let t1 = norm_pos(rect, 0.78, 0.36 + sway * 1.2);
    let t2 = norm_pos(rect, 0.70, 0.44 + sway * 1.8);
    draw_tapered_branch(
        canvas,
        t0,
        t1,
        t2,
        if is_preview { 2.6 } else { 4.2 },
        0.9,
        alpha_c(bark, bark_a),
        alpha_c(bark_hi, (bark_a as f32 * 0.5) as u8),
        5,
    );

    // Foliage clusters clinging to the bough
    let clusters = [
        (0.64, 0.22),
        (0.73, 0.24),
        (0.83, 0.20),
        (0.92, 0.16),
        (0.71, 0.42),
        (0.79, 0.34),
    ];
    for (idx, &(cu, cv)) in clusters.iter().enumerate() {
        let p = norm_pos(rect, cu, cv + sway * (1.2 - idx as f32 * 0.12));
        let col = match idx % 3 {
            0 => maple_red,
            1 => maple_orange,
            _ => maple_gold,
        };
        let r = if is_preview { 7.0 } else { 14.0 } * (0.85 + (idx % 3) as f32 * 0.15);
        canvas.push_radial_glow(p, r * 1.45, col, scaled_alpha(48, mult), 10);
        canvas.push_circle_filled(p, r * 0.55, alpha_c(col, scaled_alpha(86, mult)), 7);
    }

    // 3. Unique epoch-hashed tumbling momiji maple leaves
    let leaf_count = if is_preview { 12 } else if compact { 10 } else { 20 };
    for i in 0..leaf_count {
        let s = 2540 + i as u64;
        let rate = hash_range(seed, s, 0, 0, 0.075, 0.165);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.20, 1.04);
        let gust = hash_range(seed, s, epoch, 3, -0.34, -0.10);
        let flutter = organic_wave(t + i as f32 * 0.8, 1.35, hash_range(seed, s, epoch, 4, 0.0, TAU)) * 0.04;
        let u = start_u + gust * life + flutter;
        let v = -0.06 + life * 1.14;
        let p = norm_pos(rect, u, v);

        let fade = (life * 6.0).min(1.0) * ((1.0 - life) * 4.5).min(1.0);
        let a = (scaled_alpha(142, mult) as f32 * fade).round() as u8;
        if a <= 3 {
            continue;
        }
        let rot = life * hash_range(seed, s, epoch, 5, 3.0, 7.0) + hash_range(seed, s, epoch, 6, 0.0, TAU);
        let sz = hash_range(seed, s, epoch, 7, 3.0, if is_preview { 5.2 } else { 7.2 });
        let col = match i % 3 {
            0 => maple_red,
            1 => maple_orange,
            _ => maple_gold,
        };
        // Crisp 3-lobed maple leaf silhouette built from two crossed convex diamonds
        let fwd = Vec2::new(rot.cos(), rot.sin());
        let side = Vec2::new(-fwd.y, fwd.x);
        let lobe_main = [
            p + fwd * sz,
            p + side * (sz * 0.55),
            p - fwd * (sz * 0.55),
            p - side * (sz * 0.55),
        ];
        canvas.push_convex_poly_solid(&lobe_main, alpha_c(col, a));
        let wing_l = [
            p + (fwd * 0.35 + side * 0.92) * sz,
            p + fwd * (sz * 0.35),
            p - fwd * (sz * 0.25),
            p + side * (sz * 0.22),
        ];
        let wing_r = [
            p + (fwd * 0.35 - side * 0.92) * sz,
            p - side * (sz * 0.22),
            p - fwd * (sz * 0.25),
            p + fwd * (sz * 0.35),
        ];
        canvas.push_convex_poly_solid(&wing_l, alpha_c(col, (a as f32 * 0.85) as u8));
        canvas.push_convex_poly_solid(&wing_r, alpha_c(col, (a as f32 * 0.85) as u8));
    }
}

/// Handcrafted Solar Eclipse (Totality) animated backdrop:
/// Occulted pitch-black lunar silhouette ringed by asymmetric plasma corona streamers,
/// a rotating Baily's bead diamond-ring flare, and emerging totality stars & flares.
fn paint_solar_eclipse_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.48_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let min_dim = rect.width().min(rect.height());

    let corona_gold = Color32::from_rgb(255, 218, 126);
    let corona_amber = Color32::from_rgb(232, 146, 62);
    let diamond_ice = Color32::from_rgb(218, 238, 255);
    let umbra_dark = Color32::from_rgb(10, 10, 16);

    let center = norm_pos(rect, 0.78, if is_preview { 0.50 } else { 0.44 });
    let disc_r = (min_dim * if is_preview { 0.27 } else { 0.16 }).clamp(12.0, 76.0);
    let breathe = 0.84 + 0.16 * organic_wave(t, 0.58, hash_range(seed, 2600, 0, 0, 0.0, TAU));

    // 1. Wide atmospheric totality corona blooms
    canvas.push_radial_glow(
        center,
        disc_r * 3.8,
        corona_amber,
        (scaled_alpha(30, mult) as f32 * breathe).round() as u8,
        22,
    );
    canvas.push_radial_glow(
        center,
        disc_r * 2.15,
        corona_gold,
        (scaled_alpha(66, mult) as f32 * breathe).round() as u8,
        20,
    );

    // 2. Asymmetric sweeping plasma corona streamers
    let streamer_count = if compact { 8 } else { 12 };
    for i in 0..streamer_count {
        let s = 2610 + i as u64;
        let base_ang = (i as f32 / streamer_count as f32) * TAU
            + hash_range(seed, s, 0, 0, -0.18, 0.18);
        let sway = organic_wave(t, 0.36 + i as f32 * 0.04, hash_range(seed, s, 0, 1, 0.0, TAU)) * 0.14;
        let ang = base_ang + sway;
        let reach = disc_r * hash_range(seed, s, 0, 2, 1.8, 3.1) * (0.9 + 0.15 * breathe);
        let dir = Vec2::new(ang.cos(), ang.sin());
        let perp = Vec2::new(-dir.y, dir.x);
        let p_in = center + dir * (disc_r * 0.94);
        let p_tip = center + dir * reach;
        let half_w = disc_r * 0.22;
        let a = (scaled_alpha(38, mult) as f32 * (0.7 + 0.3 * breathe)).round() as u8;
        let tint = if i % 4 == 0 { diamond_ice } else { corona_gold };
        canvas.push_triangle(
            p_in + perp * half_w,
            alpha_c(tint, a),
            p_in - perp * half_w,
            alpha_c(tint, a),
            p_tip,
            Color32::TRANSPARENT,
        );
    }

    // 3. Pitch-black occulting lunar disc + razor-sharp luminous chromosphere rim
    canvas.push_circle_filled(center, disc_r, alpha_c(umbra_dark, 245), 24);
    canvas.push_circle_stroke(center, disc_r, 1.8, alpha_c(corona_gold, scaled_alpha(158, mult)), 24);

    // 4. Slow orbiting "Diamond Ring" Baily's bead flare on the solar rim
    let ring_ang = -0.68 + organic_wave(t, 0.24, hash_range(seed, 2630, 0, 0, 0.0, TAU)) * 0.42;
    let bead = center + Vec2::new(ring_ang.cos(), ring_ang.sin()) * disc_r;
    let bead_pulse = 0.72 + 0.28 * organic_wave(t, 1.35, 0.6);
    let bead_a = (scaled_alpha(192, mult) as f32 * bead_pulse).round() as u8;
    canvas.push_radial_glow(bead, disc_r * 0.85, diamond_ice, (bead_a as f32 * 0.6) as u8, 12);
    let spike = disc_r * 0.68 * bead_pulse;
    canvas.push_thick_segment_gradient(
        bead - Vec2::new(spike, 0.0),
        Color32::TRANSPARENT,
        bead + Vec2::new(spike, 0.0),
        alpha_c(Color32::WHITE, bead_a),
        0.5,
        1.4,
    );
    canvas.push_thick_segment_gradient(
        bead - Vec2::new(0.0, spike),
        Color32::TRANSPARENT,
        bead + Vec2::new(0.0, spike),
        alpha_c(Color32::WHITE, bead_a),
        0.5,
        1.4,
    );
    canvas.push_circle_filled(bead, (disc_r * 0.14).max(2.0), alpha_c(Color32::WHITE, bead_a), 8);

    // 5. Unique epoch-hashed totality stars & coronal micro-flares
    let flare_count = if is_preview { 10 } else { 18 };
    for i in 0..flare_count {
        let s = 2650 + i as u64;
        let rate = hash_range(seed, s, 0, 0, 0.09, 0.22);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let ang = hash_range(seed, s, epoch, 2, 0.0, TAU);
        let dist = disc_r * (1.25 + life * hash_range(seed, s, epoch, 3, 1.4, 3.6));
        let p = center + Vec2::new(ang.cos(), ang.sin()) * dist;
        let fade = (life * 5.0).min(1.0) * ((1.0 - life) * 3.5).min(1.0);
        let a = (scaled_alpha(126, mult) as f32 * fade).round() as u8;
        if a > 3 {
            let col = if i % 2 == 0 { diamond_ice } else { corona_gold };
            canvas.push_circle_filled(p, 1.5, alpha_c(col, a), 6);
        }
    }
}

/// Handcrafted Retro Synth Grid (Outrun 84) animated backdrop:
/// Segmented glowing 80s sunset disc, silhouetted wireframe mountain peaks along the horizon,
/// and a scrolling perspective neon laser grid with epoch-hashed horizon pulse glints.
fn paint_retro_synth_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.45_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let min_dim = rect.width().min(rect.height());

    let laser_rose = Color32::from_rgb(255, 86, 178);
    let synth_gold = Color32::from_rgb(255, 194, 86);
    let deep_indigo = Color32::from_rgb(22, 14, 38);
    let grid_cyan = Color32::from_rgb(96, 224, 255);

    let horizon_v = if is_preview { 0.64 } else { 0.62 };
    let horizon_y = rect.top() + rect.height() * horizon_v;
    let sun_center = norm_pos(rect, 0.78, horizon_v - 0.10);
    let sun_r = (min_dim * if is_preview { 0.30 } else { 0.17 }).clamp(12.0, 74.0);

    // 1. Outrun twilight sky glow behind the sun
    canvas.push_radial_glow(sun_center, sun_r * 2.5, laser_rose, scaled_alpha(44, mult), 20);
    canvas.push_radial_glow(sun_center, sun_r * 1.45, synth_gold, scaled_alpha(48, mult), 16);

    // 2. Iconic horizontal-sliced Outrun retro sun above the horizon
    let slice_count = 6usize;
    for s_idx in 0..slice_count {
        let y_top = sun_center.y - sun_r + (s_idx as f32 / slice_count as f32) * (sun_r * 1.65);
        let gap = (s_idx as f32) * (sun_r * 0.032);
        let y_bot = (y_top + (sun_r * 1.65 / slice_count as f32) - gap).min(horizon_y);
        if y_bot <= y_top + 0.6 {
            continue;
        }
        let ym = (y_top + y_bot) * 0.5;
        let dy = (ym - sun_center.y).abs();
        if dy >= sun_r {
            continue;
        }
        let half_w = (sun_r * sun_r - dy * dy).sqrt();
        let frac = s_idx as f32 / (slice_count - 1) as f32;
        let col = Color32::from_rgb(
            255,
            (204.0 * (1.0 - frac) + 74.0 * frac).round() as u8,
            (86.0 * (1.0 - frac) + 178.0 * frac).round() as u8,
        );
        let strip = Rect::from_min_max(
            Pos2::new(sun_center.x - half_w, y_top),
            Pos2::new(sun_center.x + half_w, y_bot),
        );
        canvas.push_rect_filled(strip, alpha_c(col, scaled_alpha(152, mult)));
    }

    // 3. Jagged silhouetted wireframe mountain range along the horizon
    let peaks: &[(f32, f32)] = &[
        (0.46, 0.00),
        (0.54, 0.14),
        (0.61, 0.04),
        (0.68, 0.19),
        (0.75, 0.06),
        (0.84, 0.16),
        (0.92, 0.08),
        (0.99, 0.15),
    ];
    let ridge_a = scaled_alpha(132, mult);
    let mut prev_pt = norm_pos(rect, peaks[0].0, horizon_v);
    for (idx, &(pu, ph)) in peaks.iter().enumerate().skip(1) {
        let j = hash_range(seed, 2710 + idx as u64, 0, 0, -0.02, 0.02);
        let cur = norm_pos(rect, pu, (horizon_v - ph + j).clamp(0.16, horizon_v));
        let base_a = Pos2::new(prev_pt.x, horizon_y);
        let base_b = Pos2::new(cur.x, horizon_y);
        canvas.push_convex_poly_solid(&[prev_pt, cur, base_b, base_a], alpha_c(deep_indigo, 215));
        canvas.push_thick_segment(prev_pt, cur, 1.3, alpha_c(laser_rose, ridge_a));
        prev_pt = cur;
    }

    // 4. Scrolling perspective neon laser floor grid below the horizon
    canvas.push_thick_segment(
        Pos2::new(rect.left(), horizon_y),
        Pos2::new(rect.right(), horizon_y),
        1.5,
        alpha_c(laser_rose, scaled_alpha(148, mult)),
    );
    let h_lines = if compact { 4 } else { 6 };
    let scroll = (t * 0.55).fract();
    for i in 0..h_lines {
        let frac = ((i as f32 + scroll) / h_lines as f32).clamp(0.0, 1.0);
        let depth = frac * frac;
        let y = horizon_y + (rect.bottom() - horizon_y) * depth;
        let a = (scaled_alpha(84, mult) as f32 * (0.35 + 0.65 * frac)).round() as u8;
        canvas.push_thick_segment(
            Pos2::new(rect.left(), y),
            Pos2::new(rect.right(), y),
            0.9 + depth * 0.9,
            alpha_c(laser_rose, a),
        );
    }
    let vp = Pos2::new(sun_center.x, horizon_y);
    let rays = if is_preview { 7 } else { 11 };
    for r in 0..rays {
        let spread = (r as f32 / (rays - 1) as f32) * 2.4 - 1.2;
        let dst = Pos2::new(vp.x + spread * rect.width() * 0.85, rect.bottom() + 4.0);
        canvas.push_thick_segment_gradient(
            vp,
            alpha_c(laser_rose, scaled_alpha(46, mult)),
            dst,
            alpha_c(grid_cyan, scaled_alpha(82, mult)),
            0.7,
            1.3,
        );
    }

    // 5. Unique epoch-hashed synth horizon spark pulses racing toward the viewer
    let pulse_count = if is_preview { 6 } else { 10 };
    for i in 0..pulse_count {
        let s = 2750 + i as u64;
        let rate = hash_range(seed, s, 0, 0, 0.22, 0.48);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);
        let lane = hash_range(seed, s, epoch, 2, -1.0, 1.0);
        let d = life * life;
        let px = vp.x + lane * rect.width() * 0.72 * d;
        let py = horizon_y + (rect.bottom() - horizon_y) * d;
        let p = Pos2::new(px, py);
        let a = (scaled_alpha(150, mult) as f32 * (1.0 - (life - 0.5).abs() * 1.8).max(0.0)).round() as u8;
        if a > 4 {
            let col = if i % 2 == 0 { synth_gold } else { grid_cyan };
            canvas.push_radial_glow(p, 5.5 + d * 4.0, col, (a as f32 * 0.55) as u8, 8);
            canvas.push_circle_filled(p, 1.4 + d * 1.2, alpha_c(Color32::WHITE, a), 6);
        }
    }
}

/// Handcrafted Midnight Rain (Lo-Fi) animated backdrop:
/// Warm blurred streetlamp bokeh halos in the misty night, gentle diagonal rainfall streaks,
/// and deterministic expanding concentric raindrop ripples across unique epochs.
fn paint_midnight_rain_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
    seed: u64,
    intensity_mult: f32,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let mult = (if is_preview { 1.48_f32 } else { 1.0_f32 }) * intensity_mult.clamp(0.0, 1.8);
    let min_dim = rect.width().min(rect.height());

    let lamp_amber = Color32::from_rgb(255, 194, 114);
    let lamp_warm = Color32::from_rgb(248, 146, 86);
    let mist_blue = Color32::from_rgb(122, 186, 236);
    let drop_silver = Color32::from_rgb(210, 232, 248);

    // 1. Soft out-of-focus warm streetlamp bokeh circles breathing softly
    let bokeh_count = if compact { 4 } else { 7 };
    for b in 0..bokeh_count {
        let s = 2800 + b as u64;
        let bu = hash_range(seed, s, 0, 0, if is_preview { 0.48 } else { 0.24 }, 0.94);
        let bv = hash_range(seed, s, 0, 1, 0.18, 0.72);
        let drift = organic_wave(t, 0.22 + b as f32 * 0.04, hash_range(seed, s, 0, 2, 0.0, TAU)) * 0.014;
        let pulse = 0.72 + 0.28 * organic_wave(t, 0.44 + b as f32 * 0.09, b as f32 * 1.1);
        let p = norm_pos(rect, bu + drift, bv);
        let r = min_dim * hash_range(seed, s, 0, 3, 0.08, if is_preview { 0.24 } else { 0.16 });
        let col = match b % 3 {
            0 => lamp_amber,
            1 => mist_blue,
            _ => lamp_warm,
        };
        canvas.push_radial_glow(p, r * 1.7, col, (scaled_alpha(30, mult) as f32 * pulse).round() as u8, 14);
        canvas.push_circle_filled(p, r * 0.42, alpha_c(col, (scaled_alpha(26, mult) as f32 * pulse).round() as u8), 10);
    }

    // 2. Gentle angled lo-fi rainfall streaks across unique epochs
    let drop_count = if is_preview { 14 } else if compact { 12 } else { 24 };
    for i in 0..drop_count {
        let s = 2830 + i as u64;
        let rate = hash_range(seed, s, 0, 0, 0.34, 0.72);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let start_u = hash_range(seed, s, epoch, 2, 0.06, 1.08);
        let u = start_u - life * 0.12;
        let v = -0.06 + life * 1.12;
        let p0 = norm_pos(rect, u, v);
        let p1 = norm_pos(rect, u - 0.012, v + 0.088);
        let fade = (life * 6.0).min(1.0) * ((1.0 - life) * 5.0).min(1.0);
        let a = (scaled_alpha(72, mult) as f32 * fade).round() as u8;
        if a > 3 {
            let tint = if i % 4 == 0 { lamp_amber } else { drop_silver };
            canvas.push_thick_segment_gradient(p0, Color32::TRANSPARENT, p1, alpha_c(tint, a), 0.45, 0.95);
        }
    }

    // 3. Concentric raindrop puddle ripples along the lower reflection zone
    let ripple_count = if is_preview { 4 } else { 7 };
    for r_idx in 0..ripple_count {
        let s = 2870 + r_idx as u64;
        let rate = hash_range(seed, s, 0, 0, 0.16, 0.30);
        let phase = hash_unit(seed, s, 0, 1);
        let (epoch, life) = epoch_life(t, rate, phase);

        let ru = hash_range(seed, s, epoch, 2, if is_preview { 0.48 } else { 0.12 }, 0.94);
        let rv = hash_range(seed, s, epoch, 3, 0.72, 0.94);
        let center = norm_pos(rect, ru, rv);
        let max_rx = (min_dim * if is_preview { 0.22 } else { 0.10 }).clamp(8.0, 42.0);
        let rx = max_rx * (0.18 + life * 0.82);
        let ry = rx * 0.34;
        let fade = (1.0 - life).powf(1.3);
        let a = (scaled_alpha(86, mult) as f32 * fade).round() as u8;
        if a <= 3 {
            continue;
        }
        let col = if r_idx % 2 == 0 { mist_blue } else { lamp_amber };
        let segs = 14usize;
        let mut prev = Pos2::new(center.x + rx, center.y);
        for k in 1..=segs {
            let ang = (k as f32 / segs as f32) * TAU;
            let cur = Pos2::new(center.x + rx * ang.cos(), center.y + ry * ang.sin());
            canvas.push_thick_segment(prev, cur, 0.95, alpha_c(col, a));
            prev = cur;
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
        assert_eq!(ThemeEffectStyle::ALL.len(), 20);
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
