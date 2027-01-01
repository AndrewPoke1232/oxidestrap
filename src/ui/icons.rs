use std::f32::consts::{FRAC_PI_2, PI, TAU};

use eframe::egui::{
    self, Color32, CursorIcon, FontId, Pos2, Rect, Response, Rounding, Sense, Shape, Stroke, Vec2,
};

use crate::ui::themes::ThemePalette;

/// Unified theme-matched vector UI icons rendered via crisp monoline geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiIcon {
    // Main tabs
    Dashboard,
    Performance,
    Console,
    Mods,
    Themes,
    Social,
    Setup,
    Settings,
    // Sub-tabs & sections
    Sliders,
    CpuGpu,
    Code,
    Terminal,
    BugReport,
    Cursor,
    Music,
    Package,
    ChatBubble,
    Globe,
    Users,
    Download,
    History,
    Link,
    FolderClean,
    Info,
    Refresh,
    Sync,
    Lightning,
    Eye,
    Layers,
    Wifi,
    Shield,
    // Actions
    Play,
    Pause,
    Plus,
    Minus,
    Close,
    Check,
    Warning,
    StarFilled,
    StarOutline,
    ChevronUp,
    ChevronDown,
    Search,
    ArrowRight,
    #[allow(dead_code)]
    ArrowLeft,
    ArrowSwap,
    ExternalLink,
    Trash,
    Sparkles,
    Edit,
    // Graphics rendering backends
    BackendAuto,
    BackendVulkan,
    BackendDirectX11,
    BackendDirectX10,
}

impl UiIcon {
    /// Complete list of all 54 built-in UI vector icon variants.
    #[allow(dead_code)]
    pub const ALL: [UiIcon; 54] = [
        Self::Dashboard,
        Self::Performance,
        Self::Console,
        Self::Mods,
        Self::Themes,
        Self::Social,
        Self::Setup,
        Self::Settings,
        Self::Sliders,
        Self::CpuGpu,
        Self::Code,
        Self::Terminal,
        Self::BugReport,
        Self::Cursor,
        Self::Music,
        Self::Package,
        Self::ChatBubble,
        Self::Globe,
        Self::Users,
        Self::Download,
        Self::History,
        Self::Link,
        Self::FolderClean,
        Self::Info,
        Self::Refresh,
        Self::Sync,
        Self::Lightning,
        Self::Eye,
        Self::Layers,
        Self::Wifi,
        Self::Shield,
        Self::Play,
        Self::Pause,
        Self::Plus,
        Self::Minus,
        Self::Close,
        Self::Check,
        Self::Warning,
        Self::StarFilled,
        Self::StarOutline,
        Self::ChevronUp,
        Self::ChevronDown,
        Self::Search,
        Self::ArrowRight,
        Self::ArrowLeft,
        Self::ArrowSwap,
        Self::ExternalLink,
        Self::Trash,
        Self::Sparkles,
        Self::Edit,
        Self::BackendAuto,
        Self::BackendVulkan,
        Self::BackendDirectX11,
        Self::BackendDirectX10,
    ];

    #[allow(dead_code)]
    pub fn all() -> &'static [UiIcon] {
        &Self::ALL
    }
}

struct IconCanvas<'a> {
    painter: &'a egui::Painter,
    origin: Pos2,
    size: f32,
    stroke: Stroke,
    color: Color32,
}

impl<'a> IconCanvas<'a> {
    fn new(painter: &'a egui::Painter, rect: Rect, color: Color32) -> Option<Self> {
        let size = rect.size().min_elem();
        if size <= 1.0 || !size.is_finite() {
            return None;
        }
        let origin = Pos2::new(rect.center().x - size * 0.5, rect.center().y - size * 0.5);
        // Uniform 1.45px monoline weight at standard 15px icon size, scaled cleanly across DPI/sizes.
        let stroke_w = (1.45_f32 * (size / 15.0_f32).clamp(0.82, 1.45)).max(1.0);
        Some(Self {
            painter,
            origin,
            size,
            stroke: Stroke::new(stroke_w, color),
            color,
        })
    }

    #[inline]
    fn pt(&self, nx: f32, ny: f32) -> Pos2 {
        Pos2::new(self.origin.x + nx * self.size, self.origin.y + ny * self.size)
    }

    #[inline]
    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(self.pt(x0, y0), self.pt(x1, y1))
    }

    #[inline]
    fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.painter
            .line_segment([self.pt(x0, y0), self.pt(x1, y1)], self.stroke);
    }

    fn polyline(&self, pts: &[(f32, f32)]) {
        if pts.len() == 2 {
            self.line(pts[0].0, pts[0].1, pts[1].0, pts[1].1);
            return;
        }
        let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.painter.add(Shape::line(mapped, self.stroke));
    }

    fn closed_polyline(&self, pts: &[(f32, f32)]) {
        let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.painter.add(Shape::closed_line(mapped, self.stroke));
    }

    fn convex_filled(&self, pts: &[(f32, f32)], stroke: Stroke) {
        let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.painter
            .add(Shape::convex_polygon(mapped, self.color, stroke));
    }

    fn box_stroke(&self, x0: f32, y0: f32, x1: f32, y1: f32, rounding_norm: f32) {
        self.painter.rect_stroke(
            self.rect(x0, y0, x1, y1),
            Rounding::same(rounding_norm * self.size),
            self.stroke,
        );
    }

    fn circle(&self, cx: f32, cy: f32, r_norm: f32) {
        self.painter
            .circle_stroke(self.pt(cx, cy), r_norm * self.size, self.stroke);
    }

    fn dot(&self, cx: f32, cy: f32, r_norm: f32) {
        let radius = (r_norm * self.size).max(0.85);
        self.painter.circle_filled(self.pt(cx, cy), radius, self.color);
    }

    fn arc(&self, cx: f32, cy: f32, r_norm: f32, start_rad: f32, end_rad: f32, segments: usize) {
        let segs = segments.max(4);
        let mut pts = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let t = (i as f32) / (segs as f32);
            let a = start_rad + (end_rad - start_rad) * t;
            pts.push(self.pt(cx + r_norm * a.cos(), cy + r_norm * a.sin()));
        }
        self.painter.add(Shape::line(pts, self.stroke));
    }

    fn elliptic_arc(
        &self,
        cx: f32,
        cy: f32,
        rx_norm: f32,
        ry_norm: f32,
        start_rad: f32,
        end_rad: f32,
        segments: usize,
    ) {
        let segs = segments.max(4);
        let mut pts = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let t = (i as f32) / (segs as f32);
            let a = start_rad + (end_rad - start_rad) * t;
            pts.push(self.pt(cx + rx_norm * a.cos(), cy + ry_norm * a.sin()));
        }
        self.painter.add(Shape::line(pts, self.stroke));
    }
}

fn star_vertices(cx: f32, cy: f32, outer_r: f32, inner_r: f32) -> [(f32, f32); 10] {
    let mut out = [(0.0_f32, 0.0_f32); 10];
    for (i, slot) in out.iter_mut().enumerate() {
        let r = if i % 2 == 0 { outer_r } else { inner_r };
        let angle = -FRAC_PI_2 + (i as f32) * (TAU / 10.0);
        *slot = (cx + r * angle.cos(), cy + r * angle.sin());
    }
    out
}

/// Paints a crisp, anti-aliased monoline vector icon scaled cleanly into `rect`.
pub fn paint_ui_icon(painter: &egui::Painter, rect: egui::Rect, icon: UiIcon, color: egui::Color32) {
    let Some(c) = IconCanvas::new(painter, rect, color) else {
        return;
    };

    match icon {
        UiIcon::Dashboard => {
            c.box_stroke(0.14, 0.14, 0.45, 0.51, 0.07);
            c.box_stroke(0.55, 0.14, 0.86, 0.39, 0.07);
            c.box_stroke(0.14, 0.61, 0.45, 0.86, 0.07);
            c.box_stroke(0.55, 0.49, 0.86, 0.86, 0.07);
        }
        UiIcon::Performance => {
            c.arc(0.50, 0.62, 0.34, PI * 0.88, PI * 2.12, 16);
            c.line(0.50, 0.62, 0.71, 0.40);
            c.dot(0.50, 0.62, 0.055);
            c.line(0.24, 0.77, 0.34, 0.77);
            c.line(0.66, 0.77, 0.76, 0.77);
        }
        UiIcon::Console => {
            c.box_stroke(0.13, 0.18, 0.87, 0.82, 0.10);
            c.polyline(&[(0.27, 0.39), (0.42, 0.51), (0.27, 0.63)]);
            c.line(0.49, 0.63, 0.71, 0.63);
        }
        UiIcon::Mods => {
            c.box_stroke(0.14, 0.53, 0.46, 0.85, 0.06);
            c.box_stroke(0.14, 0.21, 0.46, 0.53, 0.06);
            c.box_stroke(0.46, 0.53, 0.78, 0.85, 0.06);
            c.box_stroke(0.57, 0.14, 0.86, 0.43, 0.06);
        }
        UiIcon::Themes => {
            let a0 = 0.55_f32;
            let a1 = TAU - 0.10_f32;
            c.arc(0.50, 0.50, 0.35, a0, a1, 22);
            c.polyline(&[
                (0.50 + 0.35 * a1.cos(), 0.50 + 0.35 * a1.sin()),
                (0.66, 0.51),
                (0.64, 0.64),
                (0.50 + 0.35 * a0.cos(), 0.50 + 0.35 * a0.sin()),
            ]);
            c.dot(0.35, 0.40, 0.05);
            c.dot(0.52, 0.30, 0.05);
            c.dot(0.67, 0.41, 0.05);
            c.dot(0.36, 0.61, 0.05);
        }
        UiIcon::Social => {
            c.circle(0.73, 0.25, 0.11);
            c.circle(0.25, 0.50, 0.11);
            c.circle(0.73, 0.75, 0.11);
            c.line(0.35, 0.45, 0.63, 0.30);
            c.line(0.35, 0.55, 0.63, 0.70);
        }
        UiIcon::Setup => {
            let cx = 0.68_f32;
            let cy = 0.32_f32;
            let r = 0.16_f32;
            // Open C-jaw facing top-right, split around the handle entry at bottom-left
            c.arc(cx, cy, r, 2.62, 4.82, 10);
            c.arc(cx, cy, r, -0.10, 2.08, 10);
            c.polyline(&[
                (cx + r * 4.82_f32.cos(), cy + r * 4.82_f32.sin()),
                (0.63, 0.28),
                (0.72, 0.37),
                (cx + r * (-0.10_f32).cos(), cy + r * (-0.10_f32).sin()),
            ]);
            c.polyline(&[
                (cx + r * 2.62_f32.cos(), cy + r * 2.62_f32.sin()),
                (0.18, 0.74),
                (0.26, 0.82),
                (cx + r * 2.08_f32.cos(), cy + r * 2.08_f32.sin()),
            ]);
        }
        UiIcon::Settings => {
            c.circle(0.50, 0.50, 0.13);
            c.circle(0.50, 0.50, 0.26);
            for i in 0..8 {
                let a = (i as f32) * (TAU / 8.0);
                let ca = a.cos();
                let sa = a.sin();
                c.line(
                    0.50 + 0.26 * ca,
                    0.50 + 0.26 * sa,
                    0.50 + 0.37 * ca,
                    0.50 + 0.37 * sa,
                );
            }
        }
        UiIcon::Sliders => {
            // Track 1 with knob at x = 0.35
            c.line(0.14, 0.26, 0.27, 0.26);
            c.circle(0.35, 0.26, 0.08);
            c.line(0.43, 0.26, 0.86, 0.26);
            // Track 2 with knob at x = 0.67
            c.line(0.14, 0.50, 0.59, 0.50);
            c.circle(0.67, 0.50, 0.08);
            c.line(0.75, 0.50, 0.86, 0.50);
            // Track 3 with knob at x = 0.42
            c.line(0.14, 0.74, 0.34, 0.74);
            c.circle(0.42, 0.74, 0.08);
            c.line(0.50, 0.74, 0.86, 0.74);
        }
        UiIcon::CpuGpu => {
            c.box_stroke(0.28, 0.28, 0.72, 0.72, 0.08);
            c.box_stroke(0.40, 0.40, 0.60, 0.60, 0.04);
            for p in [0.40_f32, 0.60_f32] {
                c.line(p, 0.14, p, 0.28);
                c.line(p, 0.72, p, 0.86);
                c.line(0.14, p, 0.28, p);
                c.line(0.72, p, 0.86, p);
            }
        }
        UiIcon::Code => {
            c.polyline(&[(0.32, 0.30), (0.15, 0.50), (0.32, 0.70)]);
            c.polyline(&[(0.68, 0.30), (0.85, 0.50), (0.68, 0.70)]);
            c.line(0.56, 0.24, 0.44, 0.76);
        }
        UiIcon::Terminal => {
            c.polyline(&[(0.18, 0.28), (0.44, 0.50), (0.18, 0.72)]);
            c.line(0.48, 0.72, 0.84, 0.72);
        }
        UiIcon::BugReport => {
            c.box_stroke(0.32, 0.34, 0.68, 0.82, 0.16);
            c.arc(0.50, 0.34, 0.12, PI, TAU, 10);
            c.line(0.42, 0.24, 0.34, 0.15);
            c.line(0.58, 0.24, 0.66, 0.15);
            c.line(0.50, 0.36, 0.50, 0.81);
            c.line(0.16, 0.44, 0.32, 0.48);
            c.line(0.15, 0.58, 0.32, 0.58);
            c.line(0.18, 0.73, 0.32, 0.68);
            c.line(0.84, 0.44, 0.68, 0.48);
            c.line(0.85, 0.58, 0.68, 0.58);
            c.line(0.82, 0.73, 0.68, 0.68);
        }
        UiIcon::Cursor => {
            c.closed_polyline(&[
                (0.24, 0.16),
                (0.24, 0.79),
                (0.41, 0.63),
                (0.54, 0.84),
                (0.64, 0.78),
                (0.51, 0.57),
                (0.76, 0.55),
            ]);
        }
        UiIcon::Music => {
            c.circle(0.28, 0.73, 0.10);
            c.circle(0.70, 0.65, 0.10);
            c.polyline(&[(0.38, 0.73), (0.38, 0.24), (0.80, 0.17), (0.80, 0.65)]);
            c.line(0.38, 0.36, 0.80, 0.29);
        }
        UiIcon::Package => {
            c.closed_polyline(&[
                (0.50, 0.14),
                (0.83, 0.32),
                (0.83, 0.68),
                (0.50, 0.86),
                (0.17, 0.68),
                (0.17, 0.32),
            ]);
            c.line(0.17, 0.32, 0.50, 0.50);
            c.line(0.83, 0.32, 0.50, 0.50);
            c.line(0.50, 0.50, 0.50, 0.86);
            c.line(0.34, 0.23, 0.66, 0.41);
        }
        UiIcon::ChatBubble => {
            c.closed_polyline(&[
                (0.22, 0.18),
                (0.78, 0.18),
                (0.85, 0.25),
                (0.85, 0.62),
                (0.78, 0.69),
                (0.40, 0.69),
                (0.22, 0.83),
                (0.25, 0.69),
                (0.15, 0.62),
                (0.15, 0.25),
            ]);
            c.line(0.31, 0.39, 0.69, 0.39);
            c.line(0.31, 0.52, 0.57, 0.52);
        }
        UiIcon::Globe => {
            c.circle(0.50, 0.50, 0.35);
            c.line(0.15, 0.50, 0.85, 0.50);
            c.elliptic_arc(0.50, 0.50, 0.17, 0.35, -FRAC_PI_2, FRAC_PI_2, 12);
            c.elliptic_arc(0.50, 0.50, 0.17, 0.35, FRAC_PI_2, 3.0 * FRAC_PI_2, 12);
        }
        UiIcon::Users => {
            c.circle(0.38, 0.33, 0.13);
            c.elliptic_arc(0.38, 0.80, 0.24, 0.22, PI, TAU, 14);
            c.circle(0.68, 0.37, 0.10);
            c.elliptic_arc(0.68, 0.78, 0.18, 0.18, PI + 0.55, TAU, 10);
        }
        UiIcon::Download => {
            c.line(0.50, 0.16, 0.50, 0.64);
            c.polyline(&[(0.33, 0.48), (0.50, 0.65), (0.67, 0.48)]);
            c.polyline(&[(0.18, 0.66), (0.18, 0.82), (0.82, 0.82), (0.82, 0.66)]);
        }
        UiIcon::History => {
            c.arc(0.50, 0.50, 0.34, -2.45, 2.35, 20);
            c.polyline(&[(0.22, 0.16), (0.23, 0.30), (0.37, 0.29)]);
            c.polyline(&[(0.50, 0.32), (0.50, 0.52), (0.65, 0.60)]);
        }
        UiIcon::Link => {
            c.polyline(&[(0.43, 0.37), (0.57, 0.23), (0.71, 0.23), (0.77, 0.29), (0.77, 0.43), (0.63, 0.57)]);
            c.polyline(&[(0.57, 0.63), (0.43, 0.77), (0.29, 0.77), (0.23, 0.71), (0.23, 0.57), (0.37, 0.43)]);
            c.line(0.41, 0.59, 0.59, 0.41);
        }
        UiIcon::FolderClean => {
            c.closed_polyline(&[
                (0.14, 0.24),
                (0.41, 0.24),
                (0.49, 0.34),
                (0.86, 0.34),
                (0.86, 0.80),
                (0.14, 0.80),
            ]);
            // Subtle sparkle inside lower-right of folder
            c.line(0.64, 0.47, 0.64, 0.67);
            c.line(0.54, 0.57, 0.74, 0.57);
        }
        UiIcon::Info => {
            c.circle(0.50, 0.50, 0.35);
            c.dot(0.50, 0.33, 0.045);
            c.line(0.50, 0.46, 0.50, 0.69);
        }
        UiIcon::Refresh => {
            c.arc(0.50, 0.50, 0.34, 0.55, TAU - 0.55, 20);
            c.polyline(&[(0.80, 0.18), (0.79, 0.32), (0.65, 0.34)]);
        }
        UiIcon::Sync => {
            c.arc(0.50, 0.50, 0.33, -2.55, -0.45, 12);
            c.polyline(&[(0.81, 0.21), (0.80, 0.36), (0.65, 0.36)]);
            c.arc(0.50, 0.50, 0.33, 0.59, 2.69, 12);
            c.polyline(&[(0.19, 0.79), (0.20, 0.64), (0.35, 0.64)]);
        }
        UiIcon::Lightning => {
            c.closed_polyline(&[
                (0.56, 0.14),
                (0.24, 0.54),
                (0.48, 0.54),
                (0.43, 0.86),
                (0.76, 0.45),
                (0.52, 0.45),
            ]);
        }
        UiIcon::Eye => {
            let mut upper = Vec::with_capacity(13);
            let mut lower = Vec::with_capacity(13);
            for i in 0..=12 {
                let t = (i as f32) / 12.0;
                let x = 0.14 + 0.72 * t;
                let arch = (t * PI).sin() * 0.24;
                upper.push(c.pt(x, 0.50 - arch));
                lower.push(c.pt(x, 0.50 + arch));
            }
            c.painter.add(Shape::line(upper, c.stroke));
            c.painter.add(Shape::line(lower, c.stroke));
            c.circle(0.50, 0.50, 0.13);
            c.dot(0.50, 0.50, 0.04);
        }
        UiIcon::Layers => {
            c.closed_polyline(&[(0.50, 0.16), (0.84, 0.34), (0.50, 0.51), (0.16, 0.34)]);
            c.polyline(&[(0.16, 0.51), (0.50, 0.68), (0.84, 0.51)]);
            c.polyline(&[(0.16, 0.67), (0.50, 0.84), (0.84, 0.67)]);
        }
        UiIcon::Wifi => {
            c.arc(0.50, 0.77, 0.52, -2.34, -0.80, 14);
            c.arc(0.50, 0.77, 0.35, -2.32, -0.82, 12);
            c.arc(0.50, 0.77, 0.19, -2.28, -0.86, 10);
            c.dot(0.50, 0.77, 0.055);
        }
        UiIcon::Shield => {
            c.closed_polyline(&[
                (0.50, 0.14),
                (0.81, 0.25),
                (0.79, 0.54),
                (0.67, 0.74),
                (0.50, 0.86),
                (0.33, 0.74),
                (0.21, 0.54),
                (0.19, 0.25),
            ]);
            c.polyline(&[(0.37, 0.50), (0.47, 0.60), (0.65, 0.40)]);
        }
        UiIcon::Play => {
            c.convex_filled(
                &[(0.29, 0.20), (0.79, 0.50), (0.29, 0.80)],
                Stroke::new(c.stroke.width * 0.5, color),
            );
        }
        UiIcon::Pause => {
            c.box_stroke(0.24, 0.20, 0.42, 0.80, 0.05);
            c.box_stroke(0.58, 0.20, 0.76, 0.80, 0.05);
        }
        UiIcon::Plus => {
            c.line(0.20, 0.50, 0.80, 0.50);
            c.line(0.50, 0.20, 0.50, 0.80);
        }
        UiIcon::Minus => {
            c.line(0.20, 0.50, 0.80, 0.50);
        }
        UiIcon::Close => {
            c.line(0.24, 0.24, 0.76, 0.76);
            c.line(0.76, 0.24, 0.24, 0.76);
        }
        UiIcon::Check => {
            c.polyline(&[(0.19, 0.52), (0.41, 0.74), (0.82, 0.27)]);
        }
        UiIcon::Warning => {
            c.closed_polyline(&[(0.50, 0.16), (0.85, 0.82), (0.15, 0.82)]);
            c.line(0.50, 0.38, 0.50, 0.59);
            c.dot(0.50, 0.71, 0.045);
        }
        UiIcon::StarFilled => {
            let center = (0.50_f32, 0.52_f32);
            let verts = star_vertices(center.0, center.1, 0.36, 0.155);
            for i in 0..10 {
                let next = (i + 1) % 10;
                c.convex_filled(&[center, verts[i], verts[next]], Stroke::NONE);
            }
            c.closed_polyline(&verts);
        }
        UiIcon::StarOutline => {
            let verts = star_vertices(0.50, 0.52, 0.36, 0.155);
            c.closed_polyline(&verts);
        }
        UiIcon::ChevronUp => {
            c.polyline(&[(0.22, 0.62), (0.50, 0.34), (0.78, 0.62)]);
        }
        UiIcon::ChevronDown => {
            c.polyline(&[(0.22, 0.38), (0.50, 0.66), (0.78, 0.38)]);
        }
        UiIcon::Search => {
            c.circle(0.44, 0.44, 0.24);
            c.line(0.62, 0.62, 0.83, 0.83);
        }
        UiIcon::ArrowRight => {
            c.line(0.18, 0.50, 0.80, 0.50);
            c.polyline(&[(0.54, 0.25), (0.80, 0.50), (0.54, 0.75)]);
        }
        UiIcon::ArrowLeft => {
            c.line(0.82, 0.50, 0.20, 0.50);
            c.polyline(&[(0.46, 0.25), (0.20, 0.50), (0.46, 0.75)]);
        }
        UiIcon::ArrowSwap => {
            c.line(0.20, 0.34, 0.80, 0.34);
            c.polyline(&[(0.64, 0.19), (0.80, 0.34), (0.64, 0.49)]);
            c.line(0.80, 0.66, 0.20, 0.66);
            c.polyline(&[(0.36, 0.51), (0.20, 0.66), (0.36, 0.81)]);
        }
        UiIcon::ExternalLink => {
            c.polyline(&[
                (0.54, 0.22),
                (0.20, 0.22),
                (0.20, 0.80),
                (0.78, 0.80),
                (0.78, 0.46),
            ]);
            c.line(0.46, 0.54, 0.82, 0.18);
            c.polyline(&[(0.58, 0.18), (0.82, 0.18), (0.82, 0.42)]);
        }
        UiIcon::Trash => {
            c.line(0.18, 0.27, 0.82, 0.27);
            c.polyline(&[(0.37, 0.27), (0.40, 0.16), (0.60, 0.16), (0.63, 0.27)]);
            c.polyline(&[(0.25, 0.27), (0.29, 0.83), (0.71, 0.83), (0.75, 0.27)]);
            c.line(0.42, 0.41, 0.43, 0.71);
            c.line(0.58, 0.41, 0.57, 0.71);
        }
        UiIcon::Sparkles => {
            c.closed_polyline(&[
                (0.44, 0.18),
                (0.52, 0.44),
                (0.76, 0.52),
                (0.52, 0.60),
                (0.44, 0.84),
                (0.36, 0.60),
                (0.14, 0.52),
                (0.36, 0.44),
            ]);
            c.line(0.77, 0.15, 0.77, 0.35);
            c.line(0.67, 0.25, 0.87, 0.25);
        }
        UiIcon::Edit => {
            c.closed_polyline(&[
                (0.20, 0.80),
                (0.25, 0.62),
                (0.67, 0.20),
                (0.80, 0.33),
                (0.38, 0.75),
            ]);
            c.line(0.58, 0.29, 0.71, 0.42);
        }
        UiIcon::BackendAuto => {
            c.box_stroke(0.15, 0.15, 0.85, 0.85, 0.16);
            c.closed_polyline(&[
                (0.50, 0.27),
                (0.56, 0.44),
                (0.73, 0.50),
                (0.56, 0.56),
                (0.50, 0.73),
                (0.44, 0.56),
                (0.27, 0.50),
                (0.44, 0.44),
            ]);
        }
        UiIcon::BackendVulkan => {
            c.polyline(&[(0.20, 0.20), (0.50, 0.83), (0.80, 0.20)]);
            c.polyline(&[(0.35, 0.20), (0.50, 0.52), (0.65, 0.20)]);
            c.polyline(&[
                (0.14, 0.56),
                (0.28, 0.61),
                (0.48, 0.58),
                (0.68, 0.48),
                (0.85, 0.33),
            ]);
        }
        UiIcon::BackendDirectX11 => {
            c.line(0.14, 0.22, 0.50, 0.78);
            c.line(0.50, 0.22, 0.14, 0.78);
            c.line(0.65, 0.23, 0.65, 0.78);
            c.line(0.59, 0.31, 0.65, 0.23);
            c.line(0.83, 0.23, 0.83, 0.78);
            c.line(0.77, 0.31, 0.83, 0.23);
        }
        UiIcon::BackendDirectX10 => {
            c.line(0.13, 0.22, 0.45, 0.78);
            c.line(0.45, 0.22, 0.13, 0.78);
            c.line(0.57, 0.24, 0.57, 0.78);
            c.line(0.52, 0.31, 0.57, 0.24);
            c.box_stroke(0.68, 0.24, 0.87, 0.78, 0.09);
        }
    }
}

/// Maps a Roblox graphics `RenderingApi` variant to its dedicated vector icon.
pub fn icon_for_rendering_api(api: &crate::config::RenderingApi) -> UiIcon {
    match api {
        crate::config::RenderingApi::Automatic => UiIcon::BackendAuto,
        crate::config::RenderingApi::Vulkan => UiIcon::BackendVulkan,
        crate::config::RenderingApi::Direct3D11 => UiIcon::BackendDirectX11,
        crate::config::RenderingApi::Direct3D10 => UiIcon::BackendDirectX10,
    }
}

/// Returns a distinct, legible accent color for each `RenderingApi` backend badge.
pub fn color_for_rendering_api(
    api: &crate::config::RenderingApi,
    palette: &ThemePalette,
) -> egui::Color32 {
    match api {
        crate::config::RenderingApi::Vulkan => Color32::from_rgb(255, 105, 115),
        crate::config::RenderingApi::Direct3D11 => Color32::from_rgb(75, 225, 165),
        crate::config::RenderingApi::Direct3D10 => Color32::from_rgb(245, 195, 90),
        crate::config::RenderingApi::Automatic => palette.accent_secondary,
    }
}

fn paint_icon_label_button(
    ui: &mut egui::Ui,
    icon: UiIcon,
    icon_color: Color32,
    label: &str,
    text_color: Color32,
    font_size: f32,
    icon_size: f32,
    gap: f32,
    padding: Vec2,
    rounding: Rounding,
) -> Response {
    let font_id = FontId::proportional(font_size);
    let avail_w = if ui.layout().main_wrap() {
        ui.max_rect().width()
    } else {
        ui.available_width()
    };
    let max_text_w = (avail_w - icon_size - gap - padding.x * 2.0).max(40.0);
    let galley_flat = ui.fonts(|f| f.layout_no_wrap(label.to_owned(), font_id.clone(), text_color));
    let galley = if !label.is_empty() && galley_flat.size().x > max_text_w {
        ui.fonts(|f| f.layout(label.to_owned(), font_id, text_color, max_text_w))
    } else {
        galley_flat
    };
    let content_w = if label.is_empty() {
        icon_size
    } else {
        icon_size + gap + galley.size().x.min(max_text_w)
    };
    let content_h = galley.size().y.max(icon_size);
    let desired_size = Vec2::new(content_w + padding.x * 2.0, content_h + padding.y * 2.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click());

    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        ui.painter()
            .rect(rect, rounding, visuals.bg_fill, visuals.bg_stroke);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));

        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + padding.x, rect.center().y - icon_size * 0.5),
            Vec2::splat(icon_size),
        );
        paint_ui_icon(&painter, icon_rect, icon, icon_color);

        if !label.is_empty() {
            let text_pos = Pos2::new(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            );
            painter.galley(text_pos, galley, text_color);
        }
    }

    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn paint_selectable_pill(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    selected: bool,
    icon: UiIcon,
    label: &str,
    font_size: f32,
    icon_size: f32,
    padding: Vec2,
    rounding: Rounding,
) -> Response {
    let gap = 5.0_f32;
    let text_color = if selected {
        palette.title_color
    } else {
        palette.text_primary
    };
    let font_id = FontId::proportional(font_size);
    let avail_w = if ui.layout().main_wrap() {
        ui.max_rect().width()
    } else {
        ui.available_width()
    };
    let max_text_w = (avail_w - icon_size - gap - padding.x * 2.0).max(36.0);
    let galley_flat = ui.fonts(|f| f.layout_no_wrap(label.to_owned(), font_id.clone(), text_color));
    let galley = if !label.is_empty() && galley_flat.size().x > max_text_w {
        ui.fonts(|f| f.layout(label.to_owned(), font_id, text_color, max_text_w))
    } else {
        galley_flat
    };
    let content_w = if label.is_empty() {
        icon_size
    } else {
        icon_size + gap + galley.size().x.min(max_text_w)
    };
    let desired_size = Vec2::new(
        content_w + padding.x * 2.0,
        galley.size().y.max(icon_size) + padding.y * 2.0,
    );
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click());

    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let (fill, stroke, icon_color) = if selected {
            (
                palette.selection_fill,
                Stroke::new(1.0_f32, palette.selection_stroke),
                palette.accent_primary,
            )
        } else if hovered {
            (
                palette.button_hover_fill,
                Stroke::new(1.0_f32, palette.button_hover_stroke),
                palette.accent_secondary,
            )
        } else {
            (Color32::TRANSPARENT, Stroke::NONE, palette.text_muted)
        };
        if fill != Color32::TRANSPARENT || stroke.width > 0.0 {
            ui.painter().rect(rect, rounding, fill, stroke);
        }
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + padding.x, rect.center().y - icon_size * 0.5),
            Vec2::splat(icon_size),
        );
        paint_ui_icon(&painter, icon_rect, icon, icon_color);

        if !label.is_empty() {
            let text_pos = Pos2::new(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            );
            painter.galley(text_pos, galley, text_color);
        }
    }

    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Renders a theme-matched top navigation tab pill with a vector icon and label.
pub fn icon_selectable_tab(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    selected: bool,
    icon: UiIcon,
    label: &str,
) -> egui::Response {
    paint_selectable_pill(
        ui,
        palette,
        selected,
        icon,
        label,
        13.0,
        14.0,
        Vec2::new(8.0, 4.5),
        Rounding::same(6.0),
    )
}

/// Renders a full-width left sidebar navigation tab with a leading vector icon,
/// single-line unbroken label, and a left vertical accent bar when selected.
pub fn icon_sidebar_tab(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    selected: bool,
    icon: UiIcon,
    label: &str,
    text_color_override: Option<egui::Color32>,
    compact: bool,
) -> egui::Response {
    let height = if compact { 25.0_f32 } else { 30.0_f32 };
    let font_size = if compact { 12.0_f32 } else { 12.5_f32 };
    let icon_size = 14.0_f32;
    let width = ui.available_width().max(80.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let text_color = text_color_override.unwrap_or(if selected {
            palette.title_color
        } else {
            palette.text_primary
        });
        let (fill, stroke, icon_color) = if selected {
            (
                palette.selection_fill,
                Stroke::new(1.0_f32, palette.selection_stroke),
                text_color_override.unwrap_or(palette.accent_primary),
            )
        } else if hovered {
            (
                palette.button_hover_fill,
                Stroke::new(1.0_f32, palette.button_hover_stroke),
                text_color_override.unwrap_or(palette.accent_secondary),
            )
        } else {
            (
                Color32::TRANSPARENT,
                Stroke::NONE,
                text_color_override.unwrap_or(palette.text_muted),
            )
        };

        let painter = ui.painter();
        if fill != Color32::TRANSPARENT || stroke.width > 0.0 {
            painter.rect(rect, Rounding::same(6.0), fill, stroke);
        }

        if selected {
            let bar_h = 16.0_f32.min((height - 6.0).max(8.0));
            let bar_rect = Rect::from_min_size(
                Pos2::new(rect.left() + 2.5, rect.center().y - bar_h * 0.5),
                Vec2::new(3.0, bar_h),
            );
            painter.rect_filled(bar_rect, Rounding::same(1.5), palette.accent_primary);
        }

        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 10.0, rect.center().y - icon_size * 0.5),
            Vec2::splat(icon_size),
        );
        paint_ui_icon(painter, icon_rect, icon, icon_color);

        if !label.is_empty() {
            let text_left = icon_rect.right() + 7.0;
            let max_text_w = (rect.right() - 6.0 - text_left).max(12.0);
            let mut galley = ui.fonts(|f| {
                f.layout_no_wrap(label.to_owned(), FontId::proportional(font_size), text_color)
            });
            if galley.size().x > max_text_w && galley.size().x > 1.0 {
                let fitted = (font_size * (max_text_w / galley.size().x)).clamp(9.2, font_size);
                galley = ui.fonts(|f| {
                    f.layout_no_wrap(label.to_owned(), FontId::proportional(fitted), text_color)
                });
            }
            let text_pos = Pos2::new(
                text_left,
                rect.center().y - galley.size().y * 0.5,
            );
            let text_clip = rect.intersect(ui.clip_rect());
            painter.with_clip_rect(text_clip).galley(text_pos, galley, text_color);
        }
    }

    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Renders a slim centered icon-dock button (`38x34`) with an active left vertical
/// accent pip and an optional `5px` top-right status indicator dot.
pub fn icon_dock_button(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    selected: bool,
    icon: UiIcon,
    indicator_dot: Option<egui::Color32>,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(38.0, 34.0), Sense::click());

    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let (fill, stroke, icon_color) = if selected {
            (
                palette.selection_fill,
                Stroke::new(1.0_f32, palette.selection_stroke),
                palette.accent_primary,
            )
        } else if hovered {
            (
                palette.button_hover_fill,
                Stroke::new(1.0_f32, palette.button_hover_stroke),
                palette.accent_secondary,
            )
        } else {
            (Color32::TRANSPARENT, Stroke::NONE, palette.text_muted)
        };

        let painter = ui.painter();
        if fill != Color32::TRANSPARENT || stroke.width > 0.0 {
            painter.rect(rect, Rounding::same(6.0), fill, stroke);
        }

        if selected {
            let pip_h = 16.0_f32;
            let pip_rect = Rect::from_min_size(
                Pos2::new(rect.left() + 2.0, rect.center().y - pip_h * 0.5),
                Vec2::new(3.0, pip_h),
            );
            painter.rect_filled(pip_rect, Rounding::same(1.5), palette.accent_primary);
        }

        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
        paint_ui_icon(painter, icon_rect, icon, icon_color);

        if let Some(dot_color) = indicator_dot {
            let dot_center = Pos2::new(rect.right() - 6.5, rect.top() + 6.5);
            painter.circle_filled(dot_center, 2.5, dot_color);
        }
    }

    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Renders a segmented sub-tab button with a crisp vector icon and clean label.
pub fn icon_subtab_button(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    selected: bool,
    icon: UiIcon,
    label: &str,
) -> egui::Response {
    paint_selectable_pill(
        ui,
        palette,
        selected,
        icon,
        label,
        12.0,
        13.0,
        Vec2::new(7.5, 4.0),
        Rounding::same(5.0),
    )
}

/// Renders a standard theme-matched button with a leading vector icon.
pub fn icon_button(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    icon: UiIcon,
    label: &str,
) -> egui::Response {
    icon_button_colored(ui, icon, palette.accent_primary, label, palette.text_primary)
}

/// Renders a standard button with custom icon and text colors.
pub fn icon_button_colored(
    ui: &mut egui::Ui,
    icon: UiIcon,
    icon_color: egui::Color32,
    label: &str,
    text_color: egui::Color32,
) -> egui::Response {
    let base_pad = ui.spacing().button_padding;
    let padding = Vec2::new(base_pad.x.max(6.0), base_pad.y.max(3.5));
    paint_icon_label_button(
        ui,
        icon,
        icon_color,
        label,
        text_color,
        13.0,
        13.5,
        5.0,
        padding,
        Rounding::same(6.0),
    )
}

/// Renders a compact button with a leading vector icon.
pub fn icon_small_button(
    ui: &mut egui::Ui,
    icon: UiIcon,
    icon_color: egui::Color32,
    label: &str,
) -> egui::Response {
    let text_color = ui.visuals().text_color();
    paint_icon_label_button(
        ui,
        icon,
        icon_color,
        label,
        text_color,
        12.0,
        12.0,
        4.0,
        Vec2::new(5.5, 2.5),
        Rounding::same(5.0),
    )
}

/// Renders a compact square icon-only button (e.g. star/unstar, remove, edit).
pub fn icon_only_button(
    ui: &mut egui::Ui,
    icon: UiIcon,
    icon_color: egui::Color32,
    size: f32,
) -> egui::Response {
    let side = size.max(16.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let painter = ui.painter();
        painter.rect(rect, Rounding::same(5.0), visuals.bg_fill, visuals.bg_stroke);
        let inset = (side * 0.18).max(2.5);
        let icon_rect = rect.shrink(inset);
        paint_ui_icon(painter, icon_rect, icon, icon_color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Renders a clean section heading with a leading accent icon (non-interactive for window drag).
pub fn icon_heading(ui: &mut egui::Ui, palette: &ThemePalette, icon: UiIcon, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
        if ui.is_rect_visible(icon_rect) {
            paint_ui_icon(ui.painter(), icon_rect, icon, palette.accent_primary);
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(text)
                    .size(14.0)
                    .strong()
                    .color(palette.accent_primary),
            )
            .wrap(),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiTheme;

    #[test]
    fn test_all_ui_icons_paint_non_empty_shapes_within_bounds() {
        assert_eq!(UiIcon::all().len(), 54);
        let icon_rect = Rect::from_min_size(Pos2::new(24.0, 24.0), Vec2::splat(16.0));
        let allowed_bounds = icon_rect.expand(2.0);

        for &icon in UiIcon::all() {
            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(120.0, 120.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new(("icon_test", icon)),
                ));
                paint_ui_icon(&painter, icon_rect, icon, Color32::from_rgb(0, 210, 255));
            });

            assert!(
                !out.shapes.is_empty(),
                "UiIcon::{:?} emitted zero shapes",
                icon
            );
            let mut union = Rect::NOTHING;
            for clipped in &out.shapes {
                let b = clipped.shape.visual_bounding_rect();
                if b.is_positive() {
                    union = union.union(b);
                }
            }
            assert!(
                union.is_positive(),
                "UiIcon::{:?} produced degenerate bounds {:?}",
                icon,
                union
            );
            assert!(
                allowed_bounds.contains_rect(union),
                "UiIcon::{:?} painted outside icon bounds: union={:?}, allowed={:?}",
                icon,
                union,
                allowed_bounds
            );
        }
    }

    #[test]
    fn test_paint_ui_icon_handles_degenerate_rect_without_panicking() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_ui_icon(&painter, Rect::ZERO, UiIcon::Dashboard, Color32::WHITE);
            paint_ui_icon(
                &painter,
                Rect::from_min_size(Pos2::ZERO, Vec2::new(0.5, 0.5)),
                UiIcon::StarFilled,
                Color32::WHITE,
            );
        });
    }

    #[test]
    fn test_icon_widget_helpers_render_cleanly_across_themes() {
        for theme in [UiTheme::OxideMidnight, UiTheme::JapaneseSakura, UiTheme::NordicAurora] {
            let palette = ThemePalette::for_theme(theme);
            let ctx = egui::Context::default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 360.0))),
                ..Default::default()
            };
            let mut rects = Vec::new();
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    rects.push(icon_selectable_tab(ui, &palette, true, UiIcon::Dashboard, "Dashboard").rect);
                    rects.push(icon_selectable_tab(ui, &palette, false, UiIcon::Themes, "Themes").rect);
                    rects.push(icon_subtab_button(ui, &palette, true, UiIcon::Sliders, "Visual Tuning").rect);
                    rects.push(icon_subtab_button(ui, &palette, false, UiIcon::Code, "FastFlags").rect);
                    rects.push(icon_button(ui, &palette, UiIcon::Play, "Launch").rect);
                    rects.push(
                        icon_button_colored(
                            ui,
                            UiIcon::Trash,
                            Color32::from_rgb(255, 110, 110),
                            "Delete",
                            palette.text_primary,
                        )
                        .rect,
                    );
                    rects.push(icon_small_button(ui, UiIcon::Refresh, palette.accent_primary, "Reload").rect);
                    rects.push(icon_only_button(ui, UiIcon::StarFilled, palette.accent_primary, 22.0).rect);
                    rects.push(
                        icon_sidebar_tab(
                            ui,
                            &palette,
                            true,
                            UiIcon::Console,
                            "Console & Crashes [3E 1W]",
                            Some(Color32::from_rgb(255, 130, 130)),
                            false,
                        )
                        .rect,
                    );
                    rects.push(
                        icon_sidebar_tab(ui, &palette, false, UiIcon::Dashboard, "Dashboard", None, true)
                            .rect,
                    );
                    rects.push(
                        icon_dock_button(
                            ui,
                            &palette,
                            true,
                            UiIcon::Console,
                            Some(Color32::from_rgb(255, 130, 130)),
                        )
                        .rect,
                    );
                    rects.push(icon_dock_button(ui, &palette, false, UiIcon::Dashboard, None).rect);
                    icon_heading(ui, &palette, UiIcon::Performance, "Framerate Limiter");
                });
            });
            assert!(!out.shapes.is_empty());
            for r in rects {
                assert!(r.width() > 8.0 && r.height() > 8.0, "Widget rect too small: {:?}", r);
            }
        }
    }

    #[test]
    fn test_rendering_api_icon_and_color_mapping() {
        use crate::config::RenderingApi;

        let palette = ThemePalette::for_theme(UiTheme::OxideMidnight);
        assert_eq!(
            icon_for_rendering_api(&RenderingApi::Automatic),
            UiIcon::BackendAuto
        );
        assert_eq!(
            icon_for_rendering_api(&RenderingApi::Vulkan),
            UiIcon::BackendVulkan
        );
        assert_eq!(
            icon_for_rendering_api(&RenderingApi::Direct3D11),
            UiIcon::BackendDirectX11
        );
        assert_eq!(
            icon_for_rendering_api(&RenderingApi::Direct3D10),
            UiIcon::BackendDirectX10
        );

        assert_eq!(
            color_for_rendering_api(&RenderingApi::Automatic, &palette),
            palette.accent_secondary
        );
        assert_eq!(
            color_for_rendering_api(&RenderingApi::Vulkan, &palette),
            Color32::from_rgb(255, 105, 115)
        );
        assert_eq!(
            color_for_rendering_api(&RenderingApi::Direct3D11, &palette),
            Color32::from_rgb(75, 225, 165)
        );
        assert_eq!(
            color_for_rendering_api(&RenderingApi::Direct3D10, &palette),
            Color32::from_rgb(245, 195, 90)
        );
    }

    #[test]
    fn test_wrapping_icon_widgets_stay_within_narrow_200px_container() {
        let palette = ThemePalette::for_theme(UiTheme::OxideMidnight);
        let ctx = egui::Context::default();
        let long_label =
            "Configure Advanced Low-Latency Graphics Pipeline Preset and Custom Shader Engine";
        assert_eq!(long_label.len(), 80);

        let container_w = 200.0_f32;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(container_w, 480.0))),
            ..Default::default()
        };

        let mut btn_rect = Rect::NOTHING;
        let mut small_btn_rect = Rect::NOTHING;
        let mut tab_rect = Rect::NOTHING;
        let mut subtab_rect = Rect::NOTHING;
        let mut heading_rect = Rect::NOTHING;

        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(ctx, |ui| {
                    ui.set_max_width(container_w);
                    btn_rect = icon_button(ui, &palette, UiIcon::Play, long_label).rect;
                    small_btn_rect =
                        icon_small_button(ui, UiIcon::Refresh, palette.accent_primary, long_label)
                            .rect;
                    tab_rect =
                        icon_selectable_tab(ui, &palette, true, UiIcon::Performance, long_label)
                            .rect;
                    subtab_rect =
                        icon_subtab_button(ui, &palette, false, UiIcon::Sliders, long_label).rect;
                    heading_rect = ui
                        .scope(|ui| {
                            icon_heading(ui, &palette, UiIcon::Performance, long_label);
                        })
                        .response
                        .rect;
                });
        });

        for (name, rect) in [
            ("icon_button", btn_rect),
            ("icon_small_button", small_btn_rect),
            ("icon_selectable_tab", tab_rect),
            ("icon_subtab_button", subtab_rect),
            ("icon_heading", heading_rect),
        ] {
            assert!(
                rect.width() <= container_w + 0.5 && rect.right() <= container_w + 0.5,
                "{} exceeded {}px container width: rect={:?}",
                name,
                container_w,
                rect
            );
            assert!(
                rect.height() > 26.0,
                "{} should wrap 80-char label onto multiple lines inside 200px: rect={:?}",
                name,
                rect
            );
        }

        // Verify no painted shape visually extends past the 200px container border
        for clipped in &out.shapes {
            let b = clipped.shape.visual_bounding_rect();
            if b.is_positive() {
                let visible = b.intersect(clipped.clip_rect);
                if visible.is_positive() {
                    assert!(
                        visible.right() <= container_w + 1.0,
                        "Painted shape overflowed 200px container: visible={:?}, shape={:?}",
                        visible,
                        clipped.shape
                    );
                }
            }
        }
    }
}
