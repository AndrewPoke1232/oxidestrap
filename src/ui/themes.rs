use std::f32::consts::{FRAC_PI_2, TAU};
use eframe::egui::epaint::{Mesh, Vertex, WHITE_UV};
use eframe::egui::{Color32, Painter, Pos2, Rect, Rounding, Shape, Vec2};

use crate::config::UiTheme;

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
        }
    }

    pub fn is_animated(_theme: UiTheme) -> bool {
        true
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

/// Exact convex polygon builder for an `egui::Rect` with arbitrary per-corner `Rounding`.
/// Uses clockwise winding in Y-down screen space so `cross(b - a, p - a) >= 0` is strictly inside.
fn build_rounded_rect_clip_poly(rect: Rect, rounding: Rounding) -> Vec<Pos2> {
    let max_r = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let r_nw = rounding.nw.clamp(0.0, max_r);
    let r_ne = rounding.ne.clamp(0.0, max_r);
    let r_se = rounding.se.clamp(0.0, max_r);
    let r_sw = rounding.sw.clamp(0.0, max_r);

    let mut poly = Vec::with_capacity(28);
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
    poly
}

/// Batched mesh canvas that clips every primitive exactly against a rounded-rectangle boundary,
/// preventing any backdrop glow, aurora, wave, branch, or petal from poking past rounded corners.
struct RoundedClipCanvas {
    bounds: Rect,
    safe_inner: Rect,
    clip_poly: Vec<Pos2>,
    mesh: Mesh,
    scratch_a: Vec<(Pos2, Color32)>,
    scratch_b: Vec<(Pos2, Color32)>,
}

impl RoundedClipCanvas {
    fn new(rect: Rect, rounding: Rounding) -> Self {
        let clip_poly = build_rounded_rect_clip_poly(rect, rounding);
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
        Self {
            bounds: rect,
            safe_inner,
            clip_poly,
            mesh: Mesh::default(),
            scratch_a: Vec::with_capacity(32),
            scratch_b: Vec::with_capacity(32),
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
        let mut colored: Vec<(Pos2, Color32)> = Vec::with_capacity(pts.len());
        for &p in pts {
            colored.push((p, color));
        }
        self.push_convex_poly_colored(&colored);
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
        let mut pts = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = (i as f32 / segs as f32) * TAU;
            pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
        }
        self.push_convex_poly_solid(&pts, color);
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

    fn finish(self, painter: &Painter) {
        if !self.mesh.indices.is_empty() {
            painter.add(Shape::mesh(self.mesh));
        }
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
) {
    let w = rect.width();
    let h = rect.height();
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && h < 170.0;

    // Gentle Kyoto evening breeze sway (anchors trunk, subtly breathes outer branches & blossoms)
    let sway = (t * 0.72).sin();
    let sway_u = sway * 0.008;
    let sway_v = (t * 0.55 + 0.8).cos() * 0.006;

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

    // 4. Gently drifting sakura petals floating across the glass canvas
    let petal_specs: &[(f32, f32, f32, f32, f32, u8)] = &[
        (0.14, 0.12, 0.032, 0.022, 6.8, 0),
        (0.24, 0.68, 0.026, 0.018, 5.8, 1),
        (0.33, 0.35, 0.035, 0.025, 7.2, 2),
        (0.41, 0.84, 0.029, 0.020, 6.2, 0),
        (0.49, 0.18, 0.038, 0.024, 7.0, 1),
        (0.57, 0.52, 0.027, 0.019, 5.8, 2),
        (0.64, 0.07, 0.033, 0.021, 6.6, 0),
        (0.71, 0.74, 0.031, 0.017, 6.2, 1),
        (0.78, 0.41, 0.028, 0.022, 7.0, 2),
        (0.85, 0.89, 0.036, 0.016, 6.0, 0),
        (0.20, 0.45, 0.024, 0.020, 5.6, 1),
        (0.38, 0.61, 0.030, 0.023, 6.4, 2),
        (0.60, 0.88, 0.025, 0.018, 5.8, 0),
        (0.89, 0.56, 0.034, 0.015, 6.6, 1),
    ];

    let petal_count = if compact { 6 } else { petal_specs.len() };
    let petal_size_scale = if is_preview { 0.78 } else if compact { 0.70 } else { 0.92 };

    for &(base_u, phase_v, speed, sway_amp, sz, tint) in &petal_specs[..petal_count] {
        let v_raw = (phase_v + t * speed).rem_euclid(1.0);
        let edge_fade = (v_raw / 0.12).min((1.0 - v_raw) / 0.14).clamp(0.0, 1.0);
        let drift_u = (base_u - v_raw * 0.14 + (t * 0.9 + phase_v * TAU).sin() * sway_amp)
            .rem_euclid(0.92)
            + 0.04;
        let v = 0.06 + v_raw * 0.88;
        let angle = phase_v * TAU + (t * 1.15 + base_u * 9.0).sin() * 0.95 + v_raw * 1.8;

        let base_a = if is_preview { 142.0 } else { 64.0 };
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
            norm_pos(rect, drift_u, v),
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
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.55_f32 } else { 1.0_f32 };
    let sage = Color32::from_rgb(138, 214, 152);
    let gold = Color32::from_rgb(226, 204, 132);
    let stalk_c = alpha_c(Color32::from_rgb(84, 148, 102), scaled_alpha(84, mult));
    let ring_c = alpha_c(gold, scaled_alpha(96, mult));

    // Soft breathing jade lantern glow (feathered smoothly to transparent!)
    let glow_pulse = 1.0 + 0.08 * (t * 0.8).sin();
    canvas.push_radial_glow(
        norm_pos(rect, 0.86, 0.28),
        rect.width().min(rect.height()) * 0.44 * glow_pulse,
        sage,
        scaled_alpha(28, mult),
        18,
    );

    // Three slender segmented Japanese bamboo stalks gently swaying in the breeze
    let stalks: &[(f32, f32, f32, f32)] = &[
        (0.84, 0.81, 3.6, 0.0),
        (0.91, 0.89, 5.0, 1.2),
        (0.96, 0.95, 3.0, 2.4),
    ];
    let scale = (rect.height() / 460.0).clamp(0.45, 1.25);
    for &(u_bot, u_top, width, phase) in stalks {
        let tip_sway = (t * 0.85 + phase).sin() * 0.014;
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
        let sway_offset = (t * 0.85 + phase).sin() * 0.011 * (1.0 - v);
        let origin = norm_pos(rect, u + sway_offset, v);
        let angle = base_angle + (t * 1.3 + phase).sin() * 0.09;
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

    // Rising golden-jade zen firefly motes
    for i in 0..8 {
        let fi = i as f32;
        let v_raw = (fi * 0.137 + t * (0.042 + (i % 3) as f32 * 0.008)).rem_euclid(1.0);
        let fade = (v_raw / 0.16).min((1.0 - v_raw) / 0.18).clamp(0.0, 1.0);
        let pulse = 0.55 + 0.45 * (t * 2.1 + fi * 1.9).sin();
        let u = 0.58 + ((fi * 0.19) % 0.36) + (t * 0.7 + fi).sin() * 0.025;
        let v = 0.92 - v_raw * 0.84;
        let a = (scaled_alpha(76, mult) as f32 * fade * pulse).round() as u8;
        if a > 3 {
            let p = norm_pos(rect, u, v);
            let col = if i % 2 == 0 { gold } else { sage };
            canvas.push_radial_glow(p, 7.5 * scale, col, a, 10);
            canvas.push_circle_filled(p, 1.4, alpha_c(Color32::from_rgb(252, 248, 224), a), 6);
        }
    }
}

fn paint_crimson_torii_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let vermilion = Color32::from_rgb(245, 86, 78);
    let gold = Color32::from_rgb(245, 198, 138);

    // Breathing feathered rising-sun crimson aura
    let sun_c = if is_preview {
        norm_pos(rect, 0.84, 0.42)
    } else {
        norm_pos(rect, 0.86, 0.42)
    };
    let sun_r = (rect.width().min(rect.height()) * if is_preview { 0.24 } else { 0.11 }).clamp(12.0, 62.0);
    let sun_breath = 1.0 + 0.07 * (t * 0.75).sin();

    canvas.push_radial_glow(
        sun_c,
        sun_r * 2.5 * sun_breath,
        vermilion,
        if is_preview { 52 } else { 26 },
        20,
    );
    canvas.push_circle_filled(sun_c, sun_r * 0.84, alpha_c(vermilion, if is_preview { 62 } else { 24 }), 24);
    canvas.push_circle_stroke(
        sun_c,
        sun_r * 1.08,
        1.0,
        alpha_c(gold, if is_preview { 58 } else { 22 }),
        24,
    );

    // Stylized minimalist Torii gate silhouette in front of the rising sun
    let torii_c = alpha_c(Color32::from_rgb(220, 66, 62), if is_preview { 154 } else { 62 });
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
        alpha_c(gold, if is_preview { 132 } else { 52 }),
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

    // Lazily rising lantern embers / sparks
    let ember_base_a = if is_preview { 148.0 } else { 78.0 };
    for i in 0..10 {
        let fi = i as f32;
        let v_raw = (fi * 0.113 + t * (0.065 + (i % 3) as f32 * 0.015)).rem_euclid(1.0);
        let fade = (v_raw / 0.12).min((1.0 - v_raw) / 0.22).clamp(0.0, 1.0);
        let u = (0.56 + ((fi * 0.17) % 0.40) + (t * 1.1 + fi * 2.1).sin() * 0.018).clamp(0.05, 0.96);
        let v = 0.95 - v_raw * 0.86;
        let a = (ember_base_a * fade).round() as u8;
        if a > 3 {
            let p = norm_pos(rect, u, v);
            let col = if i % 2 == 0 { gold } else { vermilion };
            canvas.push_radial_glow(p, 5.5, col, (a as f32 * 0.7) as u8, 8);
            canvas.push_circle_filled(p, 1.3, alpha_c(gold, a), 6);
        }
    }
}

fn paint_neotokyo_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.55_f32 } else { 1.0_f32 };
    let cyan = Color32::from_rgb(64, 240, 255);
    let magenta = Color32::from_rgb(255, 86, 212);

    // Smooth breathing feathered neon sky glows (zero hard circle edges!)
    let pulse_m = 1.0 + 0.09 * (t * 0.9).sin();
    let pulse_c = 1.0 + 0.09 * (t * 0.8 + 1.7).cos();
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

    // Continuously scrolling synthwave perspective grid gliding forward smoothly
    let horizon_y = rect.top() + rect.height() * 0.60;
    let grid_left = rect.left() + rect.width() * 0.36;
    let grid_right = rect.right();
    let grid_h = (rect.bottom() - horizon_y).max(8.0);

    // Glowing horizon baseline with traveling cyan scan pulse
    canvas.push_thick_segment_gradient(
        Pos2::new(grid_left, horizon_y),
        Color32::TRANSPARENT,
        Pos2::new(grid_right, horizon_y),
        alpha_c(magenta, scaled_alpha(64, mult)),
        1.2,
        1.5,
    );
    let scan_u = 0.40 + ((t * 0.22).rem_euclid(1.0)) * 0.58;
    canvas.push_radial_glow(
        Pos2::new(rect.left() + rect.width() * scan_u, horizon_y),
        18.0,
        cyan,
        scaled_alpha(66, mult),
        10,
    );

    // Animated perspective depth rows scrolling smoothly toward the viewer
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
}

/// Genuine, low-cost simulated Northern Lights (Aurora Borealis):
/// Renders layered undulating vertical ionization curtains driven by traveling multi-octave
/// harmonic waves with fold-angle brightness intensification, dancing vertical light pillars,
/// authentic O2-emerald -> glacial-teal -> N2-violet vertical color dispersion, and polar stars.
fn paint_nordic_aurora_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && rect.height() < 170.0;
    let intensity = if is_preview { 1.45_f32 } else { 1.0_f32 };

    // 1. Subtle twinkling Arctic polar starfield behind the aurora curtains
    let stars: &[(f32, f32, f32, f32)] = &[
        (0.12, 0.14, 1.2, 0.4),
        (0.26, 0.22, 1.0, 1.7),
        (0.41, 0.11, 1.4, 2.9),
        (0.55, 0.26, 1.1, 0.9),
        (0.68, 0.15, 1.3, 3.8),
        (0.79, 0.24, 1.0, 2.1),
        (0.91, 0.12, 1.4, 4.7),
        (0.34, 0.34, 0.9, 5.2),
        (0.62, 0.36, 1.1, 1.3),
        (0.86, 0.38, 1.2, 3.3),
        (0.19, 0.42, 0.9, 2.5),
        (0.74, 0.46, 1.0, 0.2),
    ];
    let star_count = if compact { 6 } else { stars.len() };
    for &(u, v, r, phase) in &stars[..star_count] {
        let twinkle = 0.42 + 0.58 * (t * 1.9 + phase).sin().abs();
        let a = ((if is_preview { 135.0 } else { 88.0 }) * twinkle).round() as u8;
        canvas.push_circle_filled(
            norm_pos(rect, u, v),
            r,
            alpha_c(Color32::from_rgb(214, 242, 255), a),
            6,
        );
    }

    // 2. Soft feathered atmospheric emerald-cyan bounce glow in upper-right polar sky
    canvas.push_radial_glow(
        norm_pos(rect, 0.72 + 0.04 * (t * 0.35).sin(), 0.26),
        rect.width().min(rect.height()) * 0.62,
        Color32::from_rgb(46, 224, 174),
        scaled_alpha(22, intensity),
        18,
    );

    // 3. Simulated Multi-Curtain Aurora Borealis Ribbons
    // Each curtain has its own base altitude, horizontal span, traveling wave frequencies,
    // ray height, and vertical emission spectrum (emerald rim -> teal mid -> arctic violet top).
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
        // Back deep-sky violet-teal curtain (tallest, ethereal)
        CurtainSpec {
            u_start: if is_preview { 0.08 } else { 0.14 },
            u_end: 1.02,
            v_base: if is_preview { 0.68 } else { 0.46 },
            v_slope: -0.14,
            ray_h_frac: if is_preview { 0.54 } else { 0.34 },
            speed: 0.42,
            phase: 0.6,
            alpha_scale: 0.62,
            col_rim: Color32::from_rgb(56, 232, 188),
            col_mid: Color32::from_rgb(66, 178, 248),
            col_top: Color32::from_rgb(138, 86, 245),
        },
        // Primary bright emerald-mint magnetic arc (signature Aurora Borealis)
        CurtainSpec {
            u_start: if is_preview { 0.16 } else { 0.22 },
            u_end: 1.02,
            v_base: if is_preview { 0.76 } else { 0.54 },
            v_slope: -0.18,
            ray_h_frac: if is_preview { 0.60 } else { 0.36 },
            speed: 0.58,
            phase: 2.1,
            alpha_scale: 1.0,
            col_rim: Color32::from_rgb(58, 255, 176),
            col_mid: Color32::from_rgb(48, 218, 224),
            col_top: Color32::from_rgb(112, 108, 248),
        },
        // Foreground fast-shimmering lower fold ribbon
        CurtainSpec {
            u_start: if is_preview { 0.32 } else { 0.38 },
            u_end: 1.02,
            v_base: if is_preview { 0.84 } else { 0.62 },
            v_slope: -0.12,
            ray_h_frac: if is_preview { 0.46 } else { 0.26 },
            speed: 0.76,
            phase: 4.3,
            alpha_scale: 0.78,
            col_rim: Color32::from_rgb(110, 255, 206),
            col_mid: Color32::from_rgb(56, 228, 208),
            col_top: Color32::from_rgb(92, 146, 250),
        },
    ];

    let cols: usize = if is_preview { 28 } else { 36 };
    let skirt_px = (rect.height() * 0.032).clamp(3.0, 14.0);

    // Pre-allocated small stack-friendly column sample arrays per curtain (36+1 = 37 max)
    let mut col_x = [0.0_f32; 40];
    let mut col_y_skirt = [0.0_f32; 40];
    let mut col_y_rim = [0.0_f32; 40];
    let mut col_y_mid = [0.0_f32; 40];
    let mut col_y_upper = [0.0_f32; 40];
    let mut col_y_top = [0.0_f32; 40];
    let mut col_c_rim = [Color32::TRANSPARENT; 40];
    let mut col_c_mid = [Color32::TRANSPARENT; 40];
    let mut col_c_upper = [Color32::TRANSPARENT; 40];

    for spec in &curtains {
        for i in 0..=cols {
            let f = (i as f32) / (cols as f32);
            // Smooth fade at both ends of each curtain ribbon so arcs taper naturally in the sky
            let end_fade = (f / 0.16).min((1.0 - f) / 0.10).clamp(0.0, 1.0);

            // Multi-octave traveling harmonic wave simulates undulating magnetic-field fold lines
            let w1 = (f * 5.2 - t * spec.speed + spec.phase).sin();
            let w2 = (f * 11.4 + t * (spec.speed * 0.72) + spec.phase * 1.7).sin();
            let w3 = (f * 21.0 - t * (spec.speed * 1.35) + spec.phase * 0.5).cos();

            // Strictly monotonic horizontal sampling prevents self-crossing curtain seams
            let u = spec.u_start + (spec.u_end - spec.u_start) * f;
            let v_wave = w1 * 0.055 + w2 * 0.026 + w3 * 0.010;
            let v_rim = (spec.v_base + spec.v_slope * f + v_wave).clamp(0.18, 0.96);

            // Dancing vertical ionization pillars: brightness & height ripple along traveling waves
            let pillar_wave =
                0.55 + 0.45 * (f * 19.0 - t * (spec.speed * 2.1) + spec.phase).sin();
            let fold_boost = 0.72 + 0.28 * (w2 * 0.6 + w3 * 0.4).abs();
            let ray_h = rect.height() * spec.ray_h_frac * (0.76 + 0.32 * pillar_wave);

            let x = rect.left() + rect.width() * u;
            let y_rim = rect.top() + rect.height() * v_rim;
            // Smooth proportional vertical headroom scaling avoids any flat horizontal ceiling crease
            let avail_headroom = (y_rim - rect.top()).max(12.0);
            let smooth_ray_h = ray_h.min(avail_headroom * 0.96);

            let energy = end_fade * spec.alpha_scale * fold_boost * (0.58 + 0.42 * pillar_wave);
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
            // Band 0: Soft feathered lower skirt (Transparent -> Bright Emerald Rim)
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
            // Band 1: Bright Lower Ionization Rim -> Glacial Teal Mid-Curtain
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
            // Band 2: Mid-Curtain -> Ethereal Upper Arctic Violet Veil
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
            // Band 3: Upper Veil -> Seamless Transparent Arctic Sky Fade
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
}

fn paint_sunset_vapor_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.55_f32 } else { 1.0_f32 };
    let sun_c = norm_pos(rect, 0.84, 0.38);
    let sun_r = (rect.width().min(rect.height()) * if is_preview { 0.25 } else { 0.115 }).clamp(12.0, 62.0);
    let coral = Color32::from_rgb(255, 134, 114);
    let amber = Color32::from_rgb(255, 206, 118);

    // Feathered warm dusk sunset sky glow
    let pulse = 1.0 + 0.06 * (t * 0.7).sin();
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

    // Gently shimmering sunset reflection ripples near the bottom-right horizon
    for r in 0..4 {
        let fr = r as f32;
        let v = 0.76 + fr * 0.055;
        let half_w = 0.16 - fr * 0.025 + 0.015 * (t * 1.4 + fr * 1.3).sin();
        let shift = 0.012 * (t * 1.1 + fr * 2.0).cos();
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
}

fn paint_obsidian_gold_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.55_f32 } else { 1.0_f32 };
    let gold = Color32::from_rgb(242, 202, 108);
    let ivory = Color32::from_rgb(252, 240, 202);
    let line_c = alpha_c(gold, scaled_alpha(52, mult));
    let faint_c = alpha_c(gold, scaled_alpha(22, mult));

    // Crisp Art-Deco geometric corner filigree lines
    let r = rect.shrink(8.0);
    let span = (r.width().min(r.height()) * if is_preview { 0.44 } else { 0.18 }).clamp(18.0, 96.0);
    for step in 0..3 {
        let d = (step as f32) * (span * 0.24);
        let c = if step == 0 { line_c } else { faint_c };
        canvas.push_thick_segment(
            Pos2::new(r.right() - span + d, r.top()),
            Pos2::new(r.right(), r.top() + span - d),
            1.0,
            c,
        );
        canvas.push_thick_segment(
            Pos2::new(r.right() - span + d, r.bottom()),
            Pos2::new(r.right(), r.bottom() - span + d),
            1.0,
            c,
        );
    }

    // Traveling brushed-gold metallic glint gliding along the primary upper-right filigree line
    let glint_t = (t * 0.36).rem_euclid(1.0);
    let g_pos = Pos2::new(
        (r.right() - span) + span * glint_t,
        r.top() + span * glint_t,
    );
    let glint_fade = (glint_t / 0.2).min((1.0 - glint_t) / 0.2).clamp(0.0, 1.0);
    canvas.push_radial_glow(
        g_pos,
        14.0,
        ivory,
        (scaled_alpha(72, mult) as f32 * glint_fade).round() as u8,
        10,
    );

    // Subtly breathing Art-Deco nested diamond emblem
    let dc = norm_pos(rect, 0.86, 0.50);
    let dr = (span * 0.34).clamp(7.0, 22.0);
    let breath = 1.0 + 0.05 * (t * 1.1).sin();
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

    // Subtle floating champagne dust sparkles
    for i in 0..6 {
        let fi = i as f32;
        let phase = (fi * 0.17 + t * 0.045).rem_euclid(1.0);
        let fade = (phase / 0.2).min((1.0 - phase) / 0.2).clamp(0.0, 1.0);
        let u = 0.66 + ((fi * 0.11) % 0.28) + (t * 0.5 + fi).sin() * 0.012;
        let v = 0.88 - phase * 0.76;
        let a = (scaled_alpha(78, mult) as f32 * fade).round() as u8;
        if a > 4 {
            canvas.push_circle_filled(norm_pos(rect, u, v), 1.3, alpha_c(ivory, a), 6);
        }
    }
}

fn paint_abyssal_ocean_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.55_f32 } else { 1.0_f32 };
    let aqua = Color32::from_rgb(64, 232, 248);
    let foam = Color32::from_rgb(138, 244, 226);

    // Smoothly flowing layered translucent bioluminescent ocean current ribbons
    let segs = 22usize;
    for layer in 0..3 {
        let fl = layer as f32;
        let base_v = 0.66 + fl * 0.11;
        let speed = 0.65 + fl * 0.22;
        let ribbon_h = (rect.height() * 0.045).clamp(3.0, 18.0);
        let col = if layer % 2 == 0 { aqua } else { foam };
        let line_a = scaled_alpha(48, mult);
        let band_a = scaled_alpha(18, mult);

        let mut prev_p = Pos2::ZERO;
        for i in 0..=segs {
            let f = i as f32 / segs as f32;
            let wave = (f * TAU * 1.4 - t * speed + fl * 1.4).sin() * 0.036
                + (f * TAU * 2.7 + t * (speed * 0.6)).cos() * 0.012;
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

    // Continuously rising bioluminescent deep-sea bubbles
    for &(base_u, phase_v, speed, r) in &[
        (0.76, 0.12_f32, 0.075_f32, 3.0_f32),
        (0.83, 0.44, 0.062, 4.2),
        (0.90, 0.72, 0.085, 2.6),
        (0.86, 0.28, 0.058, 3.5),
        (0.72, 0.85, 0.070, 2.3),
        (0.93, 0.56, 0.068, 3.0),
    ] {
        let v_raw = (phase_v + t * speed).rem_euclid(1.0);
        let fade = (v_raw / 0.14).min((1.0 - v_raw) / 0.18).clamp(0.0, 1.0);
        let u = base_u + (t * 1.4 + phase_v * TAU).sin() * 0.014;
        let v = 0.94 - v_raw * 0.84;
        let p = norm_pos(rect, u, v);
        let ga = (scaled_alpha(30, mult) as f32 * fade).round() as u8;
        let sa = (scaled_alpha(78, mult) as f32 * fade).round() as u8;
        if sa > 3 {
            canvas.push_radial_glow(p, r * 2.6, aqua, ga, 10);
            canvas.push_circle_stroke(p, r, 1.0, alpha_c(foam, sa), 12);
        }
    }
}

fn paint_amethyst_velvet_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.55_f32 } else { 1.0_f32 };
    let orchid = Color32::from_rgb(198, 156, 255);
    let mist = Color32::from_rgb(156, 198, 255);

    // Feathered softly drifting celestial nebula glow
    let orbit_c = norm_pos(rect, 0.84, 0.44);
    let orbit_r = (rect.width().min(rect.height()) * if is_preview { 0.30 } else { 0.14 }).clamp(14.0, 72.0);
    canvas.push_radial_glow(
        orbit_c,
        orbit_r * 2.2,
        orchid,
        scaled_alpha(26, mult),
        18,
    );

    // Delicate celestial orbital rings + orbiting moon mote
    canvas.push_circle_stroke(orbit_c, orbit_r, 1.0, alpha_c(orchid, scaled_alpha(40, mult)), 28);
    canvas.push_circle_stroke(orbit_c, orbit_r * 0.62, 0.9, alpha_c(mist, scaled_alpha(32, mult)), 24);
    let orb_a = t * 0.48;
    let orb_pt = Pos2::new(orbit_c.x + orbit_r * orb_a.cos(), orbit_c.y + orbit_r * orb_a.sin());
    canvas.push_radial_glow(orb_pt, 6.5, mist, scaled_alpha(58, mult), 8);
    canvas.push_circle_filled(orb_pt, 1.8, alpha_c(Color32::WHITE, scaled_alpha(130, mult)), 6);

    // Softly twinkling 4-point celestial star sparkles
    for &(u, v, r, is_mist, phase) in &[
        (0.85, 0.24, 6.2_f32, false, 0.3_f32),
        (0.75, 0.38, 4.8, true, 1.4),
        (0.91, 0.44, 4.2, false, 2.8),
        (0.67, 0.22, 3.6, true, 4.1),
        (0.81, 0.66, 5.2, false, 0.9),
        (0.92, 0.76, 3.8, true, 3.5),
        (0.58, 0.32, 3.4, false, 2.0),
    ] {
        let twinkle = 0.50 + 0.50 * (t * 2.0 + phase).sin();
        let cr = r * (0.82 + 0.24 * twinkle);
        let c = norm_pos(rect, u, v);
        let col = alpha_c(
            if is_mist { mist } else { orchid },
            (scaled_alpha(108, mult) as f32 * twinkle).round() as u8,
        );
        canvas.push_thick_segment(Pos2::new(c.x - cr, c.y), Pos2::new(c.x + cr, c.y), 1.1, col);
        canvas.push_thick_segment(Pos2::new(c.x, c.y - cr), Pos2::new(c.x, c.y + cr), 1.1, col);
        canvas.push_circle_filled(
            c,
            1.3,
            alpha_c(Color32::WHITE, (scaled_alpha(125, mult) as f32 * twinkle).round() as u8),
            6,
        );
    }

    // Subtle periodic shooting star gliding across the upper-right velvet sky
    let meteor_cycle = (t * 0.22).rem_euclid(1.0);
    if meteor_cycle < 0.34 {
        let p = meteor_cycle / 0.34;
        let fade = (p / 0.25).min((1.0 - p) / 0.35).clamp(0.0, 1.0);
        let head = norm_pos(rect, 0.92 - p * 0.28, 0.12 + p * 0.16);
        let tail = norm_pos(rect, (0.92 - p * 0.28) + 0.08, (0.12 + p * 0.16) - 0.045);
        let a = (scaled_alpha(115, mult) as f32 * fade).round() as u8;
        canvas.push_thick_segment_gradient(
            tail,
            Color32::TRANSPARENT,
            head,
            alpha_c(mist, a),
            0.6,
            1.6,
        );
        canvas.push_circle_filled(head, 1.5, alpha_c(Color32::WHITE, a), 6);
    }
}

fn paint_oxide_midnight_backdrop(
    canvas: &mut RoundedClipCanvas,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let t = time_secs as f32;
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.5_f32 } else { 1.0_f32 };
    let cyan = Color32::from_rgb(0, 210, 255);
    let cobalt = Color32::from_rgb(60, 130, 225);

    // Smoothly breathing feathered atmospheric blooms (replaces flat hard-edge circles!)
    let drift_x = (t * 0.42).sin() * 0.03;
    let drift_y = (t * 0.33).cos() * 0.025;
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

    // Subtle gliding electric-cyan atmospheric light streaks
    let sweep = (t * 0.20).rem_euclid(1.0);
    let s_fade = (sweep / 0.22).min((1.0 - sweep) / 0.25).clamp(0.0, 1.0);
    let u0 = 0.62 + sweep * 0.22;
    let v0 = 0.10 + sweep * 0.14;
    let p0 = norm_pos(rect, u0, v0);
    let p1 = norm_pos(rect, u0 + 0.14, v0 + 0.10);
    let sa = (scaled_alpha(52, mult) as f32 * s_fade).round() as u8;
    canvas.push_thick_segment_gradient(p0, Color32::TRANSPARENT, p1, alpha_c(cyan, sa), 0.8, 1.3);

    // Gently pulsing cobalt-cyan tech horizon nodes
    for &(u, v, phase) in &[(0.84_f32, 0.28_f32, 0.0_f32), (0.91, 0.46, 1.8), (0.76, 0.18, 3.1)] {
        let pulse = 0.45 + 0.55 * (t * 1.5 + phase).sin();
        let a = (scaled_alpha(58, mult) as f32 * pulse).round() as u8;
        let p = norm_pos(rect, u, v);
        canvas.push_radial_glow(p, 8.0, cyan, (a as f32 * 0.55) as u8, 8);
        canvas.push_circle_filled(p, 1.3, alpha_c(cyan, a), 6);
    }
}

/// Paints the animated procedural aesthetic artwork for any of the 10 `UiTheme` variants,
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
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return;
    }
    let mut canvas = RoundedClipCanvas::new(rect, rounding);
    match theme {
        UiTheme::OxideMidnight => paint_oxide_midnight_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::JapaneseSakura => paint_japanese_sakura_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::KyotoMatcha => paint_kyoto_matcha_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::CrimsonTorii => paint_crimson_torii_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::NeoTokyoNeon => paint_neotokyo_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::NordicAurora => paint_nordic_aurora_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::SunsetVapor => paint_sunset_vapor_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::ObsidianGold => paint_obsidian_gold_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::AbyssalOcean => paint_abyssal_ocean_backdrop(&mut canvas, rect, mode, time_secs),
        UiTheme::AmethystVelvet => paint_amethyst_velvet_backdrop(&mut canvas, rect, mode, time_secs),
    }
    canvas.finish(painter);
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
    fn test_all_ten_themes_have_unique_palettes_and_high_readability_contrast() {
        let themes = UiTheme::all();
        assert_eq!(themes.len(), 10);
        assert!(themes.contains(&UiTheme::JapaneseSakura));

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
            10,
            "All 10 themes must have visually distinct border + accent identities"
        );
    }

    #[test]
    fn test_all_ten_themes_clip_strictly_inside_rounded_corners_and_animate_efficiently() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(780.0, 580.0));
        let radius = 10.0_f32;
        let rounding = Rounding::same(radius);

        for &theme in UiTheme::all() {
            assert!(ThemePalette::is_animated(theme));

            let mut c0 = RoundedClipCanvas::new(rect, rounding);
            let mut c1 = RoundedClipCanvas::new(rect, rounding);
            match theme {
                UiTheme::OxideMidnight => {
                    paint_oxide_midnight_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_oxide_midnight_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::JapaneseSakura => {
                    paint_japanese_sakura_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_japanese_sakura_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::KyotoMatcha => {
                    paint_kyoto_matcha_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_kyoto_matcha_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::CrimsonTorii => {
                    paint_crimson_torii_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_crimson_torii_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::NeoTokyoNeon => {
                    paint_neotokyo_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_neotokyo_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::NordicAurora => {
                    paint_nordic_aurora_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_nordic_aurora_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::SunsetVapor => {
                    paint_sunset_vapor_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_sunset_vapor_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::ObsidianGold => {
                    paint_obsidian_gold_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_obsidian_gold_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::AbyssalOcean => {
                    paint_abyssal_ocean_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_abyssal_ocean_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
                UiTheme::AmethystVelvet => {
                    paint_amethyst_velvet_backdrop(&mut c0, rect, BackdropMode::WindowAmbient, 0.2);
                    paint_amethyst_velvet_backdrop(&mut c1, rect, BackdropMode::WindowAmbient, 1.7);
                }
            }

            assert!(
                !c0.mesh.indices.is_empty(),
                "Theme {:?} emitted empty backdrop mesh",
                theme
            );
            // Keep vertex count lightweight for low CPU/GPU overhead
            assert!(
                c0.mesh.vertices.len() < 4500,
                "Theme {:?} vertex budget exceeded: {}",
                theme,
                c0.mesh.vertices.len()
            );

            // Prove EVERY single emitted vertex lies strictly inside the rounded-rect boundary (zero sharp corner bleed!)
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

            // Prove every theme genuinely animates between t=0.2 and t=1.7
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
