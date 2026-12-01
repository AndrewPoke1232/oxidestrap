use std::f32::consts::TAU;
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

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
                window_bg: Color32::from_rgba_unmultiplied(14, 23, 31, 236),
                window_border: Color32::from_rgb(56, 112, 126),
                card_bg: Color32::from_rgba_unmultiplied(21, 34, 45, 212),
                card_border: Color32::from_rgb(44, 86, 98),
                input_bg: Color32::from_rgba_unmultiplied(10, 17, 24, 240),
                button_fill: Color32::from_rgba_unmultiplied(27, 45, 58, 224),
                button_stroke: Color32::from_rgb(52, 98, 112),
                button_hover_fill: Color32::from_rgba_unmultiplied(36, 66, 82, 242),
                button_hover_stroke: Color32::from_rgb(88, 242, 202),
                button_active_fill: Color32::from_rgb(26, 108, 118),
                button_active_stroke: Color32::from_rgb(120, 248, 216),
                selection_fill: Color32::from_rgb(24, 108, 116),
                selection_stroke: Color32::from_rgb(92, 242, 204),
                text_primary: Color32::from_rgb(234, 246, 250),
                text_muted: Color32::from_rgb(156, 186, 198),
                title_color: Color32::from_rgb(242, 252, 255),
                accent_primary: Color32::from_rgb(88, 242, 202),
                accent_secondary: Color32::from_rgb(122, 216, 255),
                pill_bg: Color32::from_rgba_unmultiplied(24, 48, 58, 224),
                pill_border: Color32::from_rgb(64, 134, 140),
                pill_text: Color32::from_rgb(116, 244, 212),
                hero_card_bg: Color32::from_rgba_unmultiplied(20, 38, 46, 206),
                hero_card_border: Color32::from_rgb(80, 222, 188),
                swatch: [
                    Color32::from_rgb(14, 23, 31),
                    Color32::from_rgb(30, 68, 82),
                    Color32::from_rgb(88, 242, 202),
                    Color32::from_rgb(122, 216, 255),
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

    pub fn is_animated(theme: UiTheme) -> bool {
        matches!(theme, UiTheme::JapaneseSakura)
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

fn draw_tapered_branch(
    painter: &Painter,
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
    for i in 1..=n {
        let t = (i as f32) / (n as f32);
        let cur = quad_bezier(p0, p1, p2, t);
        let w = w_start + (w_end - w_start) * t;
        painter.line_segment([prev, cur], Stroke::new(w.max(0.8), bark_color));
        if w >= 2.2 {
            let off = Vec2::new(-w * 0.18, -w * 0.22);
            painter.line_segment(
                [prev + off, cur + off],
                Stroke::new((w * 0.34).max(0.7), highlight_color),
            );
        }
        prev = cur;
    }
}

/// Paints a single authentic 5-petal Japanese cherry blossom with convex notched petal lobes
/// and a warm golden stamen cluster.
fn draw_sakura_blossom(
    painter: &Painter,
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
        painter.circle_filled(center, radius * 1.48, alpha_c(petal_outer, halo_alpha));
    }

    // Each of the 5 cherry-blossom petals is built from two slightly splayed convex almond lobes
    // whose union produces the classic notched sakura petal silhouette with guaranteed convexity.
    for i in 0..5 {
        let base_angle = rotation + (i as f32) * (TAU / 5.0);
        for &splay in &[-0.20_f32, 0.20_f32] {
            let a = base_angle + splay;
            let dir = Vec2::new(a.cos(), a.sin());
            let perp = Vec2::new(-dir.y, dir.x);
            let pts = vec![
                center + dir * (radius * 0.14),
                center + dir * (radius * 0.48) + perp * (radius * 0.27),
                center + dir * (radius * 0.88) + perp * (radius * 0.21),
                center + dir * (radius * 1.04),
                center + dir * (radius * 0.84) - perp * (radius * 0.18),
                center + dir * (radius * 0.44) - perp * (radius * 0.20),
            ];
            painter.add(Shape::convex_polygon(pts, petal_outer, Stroke::NONE));
        }
    }

    painter.circle_filled(center, radius * 0.27, petal_inner);
    for i in 0..5 {
        let a = rotation + (i as f32) * (TAU / 5.0) + 0.31;
        let dot = center + Vec2::new(a.cos(), a.sin()) * (radius * 0.32);
        painter.circle_filled(dot, (radius * 0.085).max(0.75), stamen_color);
    }
}

/// Paints a single softly falling convex sakura petal.
fn draw_drifting_petal(
    painter: &Painter,
    center: Pos2,
    len: f32,
    angle: f32,
    fill: Color32,
    highlight: Color32,
) {
    let dir = Vec2::new(angle.cos(), angle.sin());
    let perp = Vec2::new(-dir.y, dir.x);
    let w = len * 0.46;
    let pts = vec![
        center - dir * (len * 0.50),
        center - dir * (len * 0.10) + perp * (w * 0.85),
        center + dir * (len * 0.38) + perp * (w * 0.55),
        center + dir * (len * 0.55),
        center + dir * (len * 0.34) - perp * (w * 0.55),
        center - dir * (len * 0.12) - perp * (w * 0.80),
    ];
    painter.add(Shape::convex_polygon(pts, fill, Stroke::NONE));
    painter.circle_filled(center + dir * (len * 0.12), (len * 0.14).max(0.6), highlight);
}

fn paint_japanese_sakura_backdrop(
    painter: &Painter,
    rect: Rect,
    mode: BackdropMode,
    time_secs: f64,
) {
    let w = rect.width();
    let h = rect.height();
    let is_preview = mode == BackdropMode::PreviewCard;
    let compact = !is_preview && h < 170.0;

    // 1. Calm twilight sakura moon & dusk glow (kept subtle so header/tab text stays razor-sharp)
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

    painter.circle_filled(
        moon_center,
        moon_r * 2.8,
        alpha_c(glow_pink, if is_preview { 14 } else { 6 }),
    );
    painter.circle_filled(
        moon_center,
        moon_r * 1.8,
        alpha_c(glow_pink, if is_preview { 22 } else { 10 }),
    );
    painter.circle_filled(
        moon_center,
        moon_r * 1.24,
        alpha_c(moon_ivory, if is_preview { 28 } else { 12 }),
    );
    painter.circle_filled(
        moon_center,
        moon_r,
        alpha_c(moon_ivory, if is_preview { 54 } else { 20 }),
    );

    // Subtle twilight plum-rose warmth along the lower-right horizon
    painter.circle_filled(
        norm_pos(rect, 0.94, 0.96),
        w.min(h) * 0.40,
        alpha_c(Color32::from_rgb(176, 68, 118), if is_preview { 14 } else { 7 }),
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
        // Compact HUD banner sprig curving cleanly along the right margin
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.99, 0.90),
            norm_pos(rect, 0.90, 0.56),
            norm_pos(rect, 0.77, 0.34),
            5.2 * scale_w,
            1.2 * scale_w,
            bark_dark,
            bark_hi,
            9,
        );
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.92, 0.64),
            norm_pos(rect, 0.85, 0.70),
            norm_pos(rect, 0.79, 0.78),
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
            let (outer, inner, stamen) = sakura_blossom_colors(tint, 44, 66);
            draw_sakura_blossom(
                painter,
                norm_pos(rect, u, v),
                r,
                rot,
                outer,
                inner,
                stamen,
                8,
            );
        }
    } else if is_preview {
        // Showcase / Card Sakura Tree framed cleanly in the right half so left title stays 100% clear
        let trunk_w = (9.2 * scale_w).clamp(4.4, 9.5);
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.95, 1.00),
            norm_pos(rect, 0.91, 0.68),
            norm_pos(rect, 0.84, 0.34),
            trunk_w,
            trunk_w * 0.34,
            bark_dark,
            bark_hi,
            10,
        );
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.87, 0.48),
            norm_pos(rect, 0.74, 0.28),
            norm_pos(rect, 0.57, 0.36),
            trunk_w * 0.56,
            1.1,
            bark_dark,
            bark_hi,
            10,
        );
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.85, 0.38),
            norm_pos(rect, 0.77, 0.16),
            norm_pos(rect, 0.64, 0.14),
            trunk_w * 0.38,
            0.9,
            bark_dark,
            bark_hi,
            8,
        );
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.92, 0.72),
            norm_pos(rect, 0.82, 0.62),
            norm_pos(rect, 0.71, 0.70),
            trunk_w * 0.40,
            1.0,
            bark_dark,
            bark_hi,
            8,
        );
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.88, 0.42),
            norm_pos(rect, 0.93, 0.28),
            norm_pos(rect, 0.97, 0.18),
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
            let (outer, inner, stamen) = sakura_blossom_colors(tint, 118, 168);
            draw_sakura_blossom(
                painter,
                norm_pos(rect, u, v),
                base_r * r_scale,
                rot,
                outer,
                inner,
                stamen,
                16,
            );
        }
    } else {
        // Full MainWindow / Splash Sakura Tree: arches gracefully below the tab bar (v >= 0.20)
        // along the right flank so titlebar, tab labels, and main content keep effortless legibility
        let trunk_w = 13.0 * scale_w;
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.97, 1.00),
            norm_pos(rect, 0.92, 0.70),
            norm_pos(rect, 0.88, 0.36),
            trunk_w,
            trunk_w * 0.32,
            bark_dark,
            bark_hi,
            12,
        );
        // Sweeping horizontal-arch canopy bough extending cleanly across the upper-right backdrop
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.89, 0.44),
            norm_pos(rect, 0.75, 0.28),
            norm_pos(rect, 0.56, 0.33),
            trunk_w * 0.56,
            1.3,
            bark_dark,
            bark_hi,
            12,
        );
        // Upper crown branch reaching gracefully below the tab bar toward the moon
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.88, 0.37),
            norm_pos(rect, 0.79, 0.22),
            norm_pos(rect, 0.66, 0.21),
            trunk_w * 0.36,
            1.1,
            bark_dark,
            bark_hi,
            9,
        );
        // Delicate drooping blossom twig
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.73, 0.31),
            norm_pos(rect, 0.67, 0.39),
            norm_pos(rect, 0.61, 0.45),
            trunk_w * 0.24,
            0.9,
            bark_dark,
            bark_hi,
            7,
        );
        // Mid-right overhanging bough framing the right flank
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.93, 0.67),
            norm_pos(rect, 0.82, 0.58),
            norm_pos(rect, 0.70, 0.64),
            trunk_w * 0.42,
            1.1,
            bark_dark,
            bark_hi,
            9,
        );
        // Lower-right accent sprig
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.95, 0.84),
            norm_pos(rect, 0.86, 0.80),
            norm_pos(rect, 0.77, 0.86),
            trunk_w * 0.28,
            0.9,
            bark_dark,
            bark_hi,
            7,
        );
        // Right-edge outer sprig
        draw_tapered_branch(
            painter,
            norm_pos(rect, 0.90, 0.40),
            norm_pos(rect, 0.95, 0.29),
            norm_pos(rect, 0.97, 0.21),
            trunk_w * 0.24,
            0.9,
            bark_dark,
            bark_hi,
            7,
        );

        let base_r = (w.min(h) * 0.024).clamp(6.0, 14.5);
        let blossoms: &[(f32, f32, f32, f32, u8)] = &[
            // Sweeping canopy cluster (below tab bar)
            (0.56, 0.33, 0.88, 0.15, 0),
            (0.61, 0.30, 1.06, 0.85, 1),
            (0.66, 0.32, 0.86, 1.45, 2),
            (0.71, 0.28, 1.14, 2.05, 0),
            (0.76, 0.30, 0.98, 2.75, 1),
            (0.81, 0.33, 1.18, 0.40, 2),
            (0.87, 0.36, 1.06, 1.10, 0),
            // Crown cluster near twilight moon
            (0.66, 0.21, 0.86, 1.90, 1),
            (0.72, 0.22, 1.02, 0.55, 0),
            (0.78, 0.23, 0.96, 2.35, 2),
            (0.84, 0.26, 1.12, 1.25, 1),
            (0.90, 0.30, 1.14, 0.30, 0),
            (0.95, 0.23, 0.90, 2.60, 1),
            (0.96, 0.38, 0.98, 0.80, 2),
            // Hanging twig blossoms
            (0.62, 0.45, 0.82, 2.15, 1),
            (0.67, 0.40, 0.92, 0.95, 2),
            // Mid-right & lower-right blossom clusters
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
            let (outer, inner, stamen) = sakura_blossom_colors(tint, 40, 62);
            draw_sakura_blossom(
                painter,
                norm_pos(rect, u, v),
                base_r * r_scale,
                rot,
                outer,
                inner,
                stamen,
                6,
            );
        }
    }

    // 4. Gently drifting sakura petals floating across the glass canvas
    let petal_specs: &[(f32, f32, f32, f32, f32, u8)] = &[
        // (base_u, phase_v, speed, sway_amp, size, tint)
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

    let t = time_secs as f32;
    let petal_count = if compact { 6 } else { petal_specs.len() };
    let petal_size_scale = if is_preview { 0.78 } else if compact { 0.70 } else { 0.92 };

    for &(base_u, phase_v, speed, sway_amp, sz, tint) in &petal_specs[..petal_count] {
        let v_raw = (phase_v + t * speed).rem_euclid(1.0);
        // Smooth edge fade near top and bottom borders so petals never pop harshly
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
            painter,
            norm_pos(rect, drift_u, v),
            sz * petal_size_scale,
            angle,
            alpha_c(fill_rgb, a),
            alpha_c(hi_rgb, (a as f32 * 0.70) as u8),
        );
    }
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

fn paint_kyoto_matcha_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.65 } else { 1.0 };
    let sage = Color32::from_rgb(138, 214, 152);
    let gold = Color32::from_rgb(226, 204, 132);
    let stalk_c = alpha_c(Color32::from_rgb(84, 148, 102), scaled_alpha(86, mult));
    let ring_c = alpha_c(gold, scaled_alpha(96, mult));

    // Soft jade lantern glow in upper-right
    painter.circle_filled(
        norm_pos(rect, 0.86, 0.24),
        rect.width().min(rect.height()) * 0.34,
        alpha_c(sage, scaled_alpha(12, mult)),
    );

    // Three slender segmented Japanese bamboo stalks along the right flank
    let stalks: &[(f32, f32, f32)] = &[
        (0.84, 0.81, 3.6),
        (0.91, 0.89, 5.0),
        (0.96, 0.95, 3.0),
    ];
    let scale = (rect.height() / 460.0).clamp(0.45, 1.25);
    for &(u_bot, u_top, width) in stalks {
        let p0 = norm_pos(rect, u_bot, 0.98);
        let p1 = norm_pos(rect, u_top, 0.04);
        painter.line_segment([p0, p1], Stroke::new(width * scale, stalk_c));
        for seg in 1..=4 {
            let f = (seg as f32) / 5.0;
            let node = Pos2::new(p0.x + (p1.x - p0.x) * f, p0.y + (p1.y - p0.y) * f);
            let hw = width * scale * 0.85;
            painter.line_segment(
                [Pos2::new(node.x - hw, node.y), Pos2::new(node.x + hw, node.y)],
                Stroke::new(1.3_f32, ring_c),
            );
        }
    }

    // Minimalist angled bamboo leaves
    let leaves: &[(f32, f32, f32, f32)] = &[
        (0.82, 0.28, -2.55, 22.0),
        (0.83, 0.31, -2.18, 17.0),
        (0.89, 0.44, -2.65, 26.0),
        (0.90, 0.47, -2.30, 19.0),
        (0.85, 0.68, -2.50, 21.0),
        (0.93, 0.22, -2.42, 18.0),
    ];
    let leaf_fill = alpha_c(sage, scaled_alpha(78, mult));
    for &(u, v, angle, len) in leaves {
        let origin = norm_pos(rect, u, v);
        let l = len * scale;
        let dir = Vec2::new(angle.cos(), angle.sin());
        let perp = Vec2::new(-dir.y, dir.x);
        let pts = vec![
            origin,
            origin + dir * (l * 0.42) + perp * (l * 0.14),
            origin + dir * l,
            origin + dir * (l * 0.42) - perp * (l * 0.14),
        ];
        painter.add(Shape::convex_polygon(pts, leaf_fill, Stroke::NONE));
    }
}

fn paint_crimson_torii_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.6 } else { 1.0 };
    let vermilion = Color32::from_rgb(245, 86, 78);
    let gold = Color32::from_rgb(245, 198, 138);

    // Rising sun crimson-gold halo in upper-right (kept calm on WindowAmbient)
    let sun_c = if is_preview {
        norm_pos(rect, 0.84, 0.38)
    } else {
        norm_pos(rect, 0.86, 0.42)
    };
    let sun_r = (rect.width().min(rect.height()) * if is_preview { 0.24 } else { 0.11 }).clamp(12.0, 62.0);
    painter.circle_filled(sun_c, sun_r * 2.1, alpha_c(vermilion, if is_preview { 18 } else { 8 }));
    painter.circle_filled(sun_c, sun_r, alpha_c(vermilion, if is_preview { 64 } else { 24 }));
    painter.circle_stroke(sun_c, sun_r * 1.18, Stroke::new(1.0_f32, alpha_c(gold, if is_preview { 62 } else { 24 })));

    // Stylized minimalist Torii gate silhouette in front of the rising sun
    let torii_c = alpha_c(Color32::from_rgb(220, 66, 62), if is_preview { 148 } else { 58 });
    let cx = sun_c.x;
    let top_y = sun_c.y - sun_r * 0.42;
    let bot_y = (sun_c.y + sun_r * 1.35).min(rect.bottom() - 4.0);
    let half_w = sun_r * 1.28;
    let pillar_x = sun_r * 0.68;
    let beam_w = (sun_r * 0.15).clamp(2.2, 6.5);

    // Top curved kasagi lintel
    painter.line_segment(
        [Pos2::new(cx - half_w, top_y - beam_w * 0.6), Pos2::new(cx - half_w * 0.55, top_y)],
        Stroke::new(beam_w * 1.05, torii_c),
    );
    painter.line_segment(
        [Pos2::new(cx - half_w * 0.55, top_y), Pos2::new(cx + half_w * 0.55, top_y)],
        Stroke::new(beam_w * 1.1, torii_c),
    );
    painter.line_segment(
        [Pos2::new(cx + half_w * 0.55, top_y), Pos2::new(cx + half_w, top_y - beam_w * 0.6)],
        Stroke::new(beam_w * 1.05, torii_c),
    );
    // Secondary nuki crossbeam
    let nuki_y = top_y + sun_r * 0.34;
    painter.line_segment(
        [Pos2::new(cx - half_w * 0.88, nuki_y), Pos2::new(cx + half_w * 0.88, nuki_y)],
        Stroke::new(beam_w * 0.78, torii_c),
    );
    // Center tablet (gakuzuka) + twin tapered pillars
    painter.line_segment(
        [Pos2::new(cx, top_y), Pos2::new(cx, nuki_y)],
        Stroke::new(beam_w * 0.75, alpha_c(gold, scaled_alpha(90, mult))),
    );
    painter.line_segment(
        [Pos2::new(cx - pillar_x, top_y + beam_w * 0.2), Pos2::new(cx - pillar_x * 1.08, bot_y)],
        Stroke::new(beam_w * 0.92, torii_c),
    );
    painter.line_segment(
        [Pos2::new(cx + pillar_x, top_y + beam_w * 0.2), Pos2::new(cx + pillar_x * 1.08, bot_y)],
        Stroke::new(beam_w * 0.92, torii_c),
    );
}

fn paint_neotokyo_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.6 } else { 1.0 };
    let cyan = Color32::from_rgb(64, 240, 255);
    let magenta = Color32::from_rgb(255, 86, 212);

    // Dual neon corner bloom
    painter.circle_filled(
        norm_pos(rect, 0.88, 0.18),
        rect.width().min(rect.height()) * 0.34,
        alpha_c(magenta, scaled_alpha(18, mult)),
    );
    painter.circle_filled(
        norm_pos(rect, 0.14, 0.86),
        rect.width().min(rect.height()) * 0.30,
        alpha_c(cyan, scaled_alpha(14, mult)),
    );

    // Subtle cyber perspective grid along bottom-right
    let horizon_y = rect.top() + rect.height() * 0.62;
    let grid_c = alpha_c(cyan, scaled_alpha(32, mult));
    for row in 0..4 {
        let f = (row as f32) / 3.0;
        let y = horizon_y + (rect.bottom() - 4.0 - horizon_y) * (f * f);
        painter.line_segment(
            [Pos2::new(rect.left() + rect.width() * 0.45, y), Pos2::new(rect.right() - 4.0, y)],
            Stroke::new(1.0_f32, grid_c),
        );
    }
    let vanish = Pos2::new(rect.left() + rect.width() * 0.78, horizon_y);
    for col in 0..6 {
        let bx = rect.left() + rect.width() * (0.46 + (col as f32) * 0.11);
        painter.line_segment(
            [vanish, Pos2::new(bx.min(rect.right() - 4.0), rect.bottom() - 4.0)],
            Stroke::new(1.0_f32, alpha_c(magenta, scaled_alpha(28, mult))),
        );
    }
}

fn paint_nordic_aurora_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.65 } else { 1.0 };
    let bands: &[(f32, Color32, f32)] = &[
        (0.18, Color32::from_rgb(88, 242, 202), 18.0),
        (0.27, Color32::from_rgb(106, 206, 255), 14.0),
        (0.36, Color32::from_rgb(124, 152, 255), 10.0),
    ];
    let scale = (rect.height() / 360.0).clamp(0.45, 1.3);
    for &(base_v, col, thickness) in bands {
        let mut pts = Vec::with_capacity(14);
        for i in 0..14 {
            let f = (i as f32) / 13.0;
            let u = 0.25 + f * 0.73;
            let wave = (f * 5.0 + base_v * 8.0).sin() * 0.055;
            pts.push(norm_pos(rect, u, (base_v + wave).clamp(0.06, 0.90)));
        }
        painter.add(Shape::line(
            pts.clone(),
            Stroke::new(thickness * scale, alpha_c(col, scaled_alpha(18, mult))),
        ));
        painter.add(Shape::line(
            pts,
            Stroke::new((thickness * 0.35 * scale).max(1.2), alpha_c(col, scaled_alpha(44, mult))),
        ));
    }
}

fn paint_sunset_vapor_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.6 } else { 1.0 };
    let sun_c = norm_pos(rect, 0.84, 0.34);
    let sun_r = (rect.width().min(rect.height()) * if is_preview { 0.25 } else { 0.115 }).clamp(12.0, 62.0);
    let coral = Color32::from_rgb(255, 134, 114);
    let amber = Color32::from_rgb(255, 206, 118);

    painter.circle_filled(sun_c, sun_r * 2.1, alpha_c(coral, scaled_alpha(14, mult)));
    painter.circle_filled(sun_c, sun_r, alpha_c(amber, scaled_alpha(52, mult)));
    painter.circle_filled(
        Pos2::new(sun_c.x, sun_c.y + sun_r * 0.16),
        sun_r * 0.86,
        alpha_c(coral, scaled_alpha(38, mult)),
    );

    // Classic horizontal vaporwave sun stripe cutouts across the lower half of the sun
    let cut_bg = Color32::from_rgba_unmultiplied(26, 17, 34, scaled_alpha(165, 1.0));
    for s in 0..4 {
        let y = sun_c.y + sun_r * (0.14 + (s as f32) * 0.22);
        let stripe_h = (sun_r * (0.045 + (s as f32) * 0.018)).max(1.2);
        let cut_rect = Rect::from_min_max(
            Pos2::new(sun_c.x - sun_r * 1.05, y),
            Pos2::new(sun_c.x + sun_r * 1.05, y + stripe_h),
        );
        painter.rect_filled(cut_rect, 0.0, cut_bg);
    }
}

fn paint_obsidian_gold_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.6 } else { 1.0 };
    let gold = Color32::from_rgb(242, 202, 108);
    let line_c = alpha_c(gold, scaled_alpha(52, mult));
    let faint_c = alpha_c(gold, scaled_alpha(22, mult));

    // Crisp Art-Deco geometric corner filigree lines
    let r = rect.shrink(8.0);
    let span = (r.width().min(r.height()) * if is_preview { 0.44 } else { 0.18 }).clamp(18.0, 96.0);
    for step in 0..3 {
        let d = (step as f32) * (span * 0.24);
        painter.line_segment(
            [Pos2::new(r.right() - span + d, r.top()), Pos2::new(r.right(), r.top() + span - d)],
            Stroke::new(1.0_f32, if step == 0 { line_c } else { faint_c }),
        );
        painter.line_segment(
            [Pos2::new(r.right() - span + d, r.bottom()), Pos2::new(r.right(), r.bottom() - span + d)],
            Stroke::new(1.0_f32, if step == 0 { line_c } else { faint_c }),
        );
    }

    // Refined Art-Deco nested diamond emblem
    let dc = norm_pos(rect, 0.86, 0.50);
    let dr = (span * 0.34).clamp(7.0, 22.0);
    for &scale in &[1.0_f32, 0.62_f32, 0.28_f32] {
        let s = dr * scale;
        let pts = vec![
            Pos2::new(dc.x, dc.y - s),
            Pos2::new(dc.x + s * 0.72, dc.y),
            Pos2::new(dc.x, dc.y + s),
            Pos2::new(dc.x - s * 0.72, dc.y),
            Pos2::new(dc.x, dc.y - s),
        ];
        painter.add(Shape::line(pts, Stroke::new(1.0_f32, line_c)));
    }
}

fn paint_abyssal_ocean_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.6 } else { 1.0 };
    let aqua = Color32::from_rgb(64, 232, 248);
    let foam = Color32::from_rgb(138, 244, 226);

    // Bioluminescent wave contours along the bottom
    for layer in 0..3 {
        let base_v = 0.68 + (layer as f32) * 0.11;
        let mut pts = Vec::with_capacity(16);
        for i in 0..16 {
            let f = (i as f32) / 15.0;
            let wave = (f * TAU * 1.4 + (layer as f32) * 1.3).sin() * 0.04;
            pts.push(norm_pos(rect, 0.04 + f * 0.92, (base_v + wave).clamp(0.10, 0.96)));
        }
        let c = if layer % 2 == 0 { aqua } else { foam };
        painter.add(Shape::line(pts, Stroke::new(1.4_f32, alpha_c(c, scaled_alpha(44, mult)))));
    }

    // Bioluminescent bubble motes rising along the right edge
    for &(u, v, r) in &[
        (0.78, 0.24, 3.2_f32),
        (0.84, 0.42, 4.4),
        (0.90, 0.30, 2.6),
        (0.87, 0.64, 3.6),
        (0.74, 0.56, 2.4),
        (0.93, 0.50, 3.0),
    ] {
        let p = norm_pos(rect, u, v);
        painter.circle_filled(p, r * 2.1, alpha_c(aqua, scaled_alpha(14, mult)));
        painter.circle_stroke(p, r, Stroke::new(1.0_f32, alpha_c(foam, scaled_alpha(70, mult))));
    }
}

fn paint_amethyst_velvet_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.65 } else { 1.0 };
    let orchid = Color32::from_rgb(198, 156, 255);
    let mist = Color32::from_rgb(156, 198, 255);

    // Delicate celestial orbital rings & soft starlight halo
    let orbit_c = norm_pos(rect, 0.84, 0.44);
    let orbit_r = (rect.width().min(rect.height()) * if is_preview { 0.30 } else { 0.14 }).clamp(14.0, 72.0);
    painter.circle_stroke(orbit_c, orbit_r, Stroke::new(1.0_f32, alpha_c(orchid, scaled_alpha(38, mult))));
    painter.circle_stroke(orbit_c, orbit_r * 0.62, Stroke::new(0.9_f32, alpha_c(mist, scaled_alpha(30, mult))));

    // Crisp 4-point celestial star sparkles
    for &(u, v, r, is_mist) in &[
        (0.85, 0.24, 6.2_f32, false),
        (0.75, 0.38, 4.8, true),
        (0.91, 0.44, 4.2, false),
        (0.67, 0.22, 3.6, true),
        (0.81, 0.66, 5.2, false),
        (0.92, 0.76, 3.8, true),
        (0.58, 0.32, 3.4, false),
    ] {
        let c = norm_pos(rect, u, v);
        let col = alpha_c(if is_mist { mist } else { orchid }, scaled_alpha(104, mult));
        painter.line_segment([Pos2::new(c.x - r, c.y), Pos2::new(c.x + r, c.y)], Stroke::new(1.1_f32, col));
        painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r)], Stroke::new(1.1_f32, col));
        painter.circle_filled(c, 1.3, alpha_c(Color32::WHITE, scaled_alpha(118, mult)));
    }
}

fn paint_oxide_midnight_backdrop(painter: &Painter, rect: Rect, mode: BackdropMode) {
    let is_preview = mode == BackdropMode::PreviewCard;
    let mult = if is_preview { 1.6 } else { 1.0 };
    let cyan = Color32::from_rgb(0, 210, 255);
    let cobalt = Color32::from_rgb(60, 130, 225);

    painter.circle_filled(
        norm_pos(rect, 0.88, 0.18),
        rect.width().min(rect.height()) * 0.30,
        alpha_c(cobalt, scaled_alpha(14, mult)),
    );
    painter.circle_filled(
        norm_pos(rect, 0.14, 0.88),
        rect.width().min(rect.height()) * 0.24,
        alpha_c(cyan, scaled_alpha(8, mult)),
    );
    if is_preview {
        let p0 = norm_pos(rect, 0.68, 0.16);
        let p1 = norm_pos(rect, 0.94, 0.42);
        painter.line_segment([p0, p1], Stroke::new(1.0_f32, alpha_c(cyan, 46)));
    }
}

/// Paints the signature procedural aesthetic artwork for any of the 10 `UiTheme` variants
/// safely clipped inside `rect`.
pub fn paint_theme_backdrop(
    painter: &Painter,
    rect: Rect,
    theme: UiTheme,
    mode: BackdropMode,
    time_secs: f64,
) {
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return;
    }
    let clipped = painter.with_clip_rect(rect.shrink(1.5));
    match theme {
        UiTheme::OxideMidnight => paint_oxide_midnight_backdrop(&clipped, rect, mode),
        UiTheme::JapaneseSakura => paint_japanese_sakura_backdrop(&clipped, rect, mode, time_secs),
        UiTheme::KyotoMatcha => paint_kyoto_matcha_backdrop(&clipped, rect, mode),
        UiTheme::CrimsonTorii => paint_crimson_torii_backdrop(&clipped, rect, mode),
        UiTheme::NeoTokyoNeon => paint_neotokyo_backdrop(&clipped, rect, mode),
        UiTheme::NordicAurora => paint_nordic_aurora_backdrop(&clipped, rect, mode),
        UiTheme::SunsetVapor => paint_sunset_vapor_backdrop(&clipped, rect, mode),
        UiTheme::ObsidianGold => paint_obsidian_gold_backdrop(&clipped, rect, mode),
        UiTheme::AbyssalOcean => paint_abyssal_ocean_backdrop(&clipped, rect, mode),
        UiTheme::AmethystVelvet => paint_amethyst_velvet_backdrop(&clipped, rect, mode),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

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

            // Composite translucent dark-glass palette over a mid-dark desktop (24, 24, 28)
            // and verify WCAG AA+ contrast for both primary text and muted text.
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
    fn test_paint_theme_backdrop_renders_shapes_for_every_theme_and_sakura_blossoms() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(780.0, 580.0));
        for &theme in UiTheme::all() {
            for mode in [BackdropMode::WindowAmbient, BackdropMode::PreviewCard] {
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ctx| {
                        let painter = ctx.layer_painter(egui::LayerId::background());
                        paint_theme_backdrop(&painter, rect, theme, mode, 1.25);
                    },
                );
                assert!(
                    !out.shapes.is_empty(),
                    "Theme {:?} ({:?}) produced zero backdrop shapes",
                    theme,
                    mode
                );
                if theme == UiTheme::JapaneseSakura {
                    // Sakura tree has trunk, branches, 25 five-petal blossoms, moon, and drifting petals
                    assert!(
                        out.shapes.len() > 150,
                        "JapaneseSakura backdrop expected rich branch+blossom geometry, got {}",
                        out.shapes.len()
                    );
                }
            }
        }
    }
}
