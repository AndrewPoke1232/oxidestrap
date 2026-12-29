use std::f32::consts::TAU;
use std::fs;
use std::io::Cursor;

use image::codecs::gif::{GifEncoder, Repeat};
use image::codecs::png::PngEncoder;
use image::{Delay, ExtendedColorType, Frame, ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize};

pub const CURSOR_MAKER_CANVAS_SIZE: u32 = 64;
pub const CURSOR_MAKER_ANIM_FRAMES: usize = 18;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum CursorMakerShape {
    Crosshair,
    XCross,
    Dot,
    Ring,
    AngularArrow,
    ArrowCrosshair,
}

impl Default for CursorMakerShape {
    fn default() -> Self {
        CursorMakerShape::Crosshair
    }
}

impl CursorMakerShape {
    pub const ALL: [CursorMakerShape; 6] = [
        CursorMakerShape::Crosshair,
        CursorMakerShape::XCross,
        CursorMakerShape::Dot,
        CursorMakerShape::Ring,
        CursorMakerShape::AngularArrow,
        CursorMakerShape::ArrowCrosshair,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CursorMakerShape::Crosshair => "Crosshair (+)",
            CursorMakerShape::XCross => "X-Cross (x)",
            CursorMakerShape::Dot => "Center Dot",
            CursorMakerShape::Ring => "Target Ring",
            CursorMakerShape::AngularArrow => "Classic Arrow",
            CursorMakerShape::ArrowCrosshair => "Arrow + Target",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            CursorMakerShape::Crosshair => "Classic 4-line aiming crosshair (can also hide top line for T-shape)",
            CursorMakerShape::XCross => "Sharp diagonal X-shaped aiming crosshair",
            CursorMakerShape::Dot => "Clean single dot right at your exact click point",
            CursorMakerShape::Ring => "Hollow circle reticle with optional center dot",
            CursorMakerShape::AngularArrow => "Custom-colored 2013-2021 style sharp angular pointer",
            CursorMakerShape::ArrowCrosshair => "Sharp pointer tip paired with a subtle target reticle",
        }
    }

    pub fn uses_arm_length(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair
                | CursorMakerShape::XCross
                | CursorMakerShape::ArrowCrosshair
        )
    }

    pub fn uses_thickness(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair
                | CursorMakerShape::XCross
                | CursorMakerShape::Ring
                | CursorMakerShape::ArrowCrosshair
        )
    }

    pub fn uses_center_gap(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair
                | CursorMakerShape::XCross
                | CursorMakerShape::ArrowCrosshair
        )
    }

    pub fn uses_ring_radius(self) -> bool {
        matches!(self, CursorMakerShape::Ring)
    }

    pub fn uses_arrow_scale(self) -> bool {
        matches!(
            self,
            CursorMakerShape::AngularArrow | CursorMakerShape::ArrowCrosshair
        )
    }

    pub fn uses_center_dot_toggle(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair | CursorMakerShape::XCross | CursorMakerShape::Ring
        )
    }

    pub fn uses_t_shape(self) -> bool {
        matches!(self, CursorMakerShape::Crosshair)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum CursorMakerAnimation {
    None,
    Breathe,
    Spin,
    Rainbow,
    Expand,
    Blink,
}

impl Default for CursorMakerAnimation {
    fn default() -> Self {
        CursorMakerAnimation::None
    }
}

impl CursorMakerAnimation {
    pub const ALL: [CursorMakerAnimation; 6] = [
        CursorMakerAnimation::None,
        CursorMakerAnimation::Breathe,
        CursorMakerAnimation::Spin,
        CursorMakerAnimation::Rainbow,
        CursorMakerAnimation::Expand,
        CursorMakerAnimation::Blink,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CursorMakerAnimation::None => "None (Still Picture)",
            CursorMakerAnimation::Breathe => "Gentle Breathe",
            CursorMakerAnimation::Spin => "Smooth Spin",
            CursorMakerAnimation::Rainbow => "Rainbow Glow",
            CursorMakerAnimation::Expand => "Target Pulse",
            CursorMakerAnimation::Blink => "Soft Flash",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            CursorMakerAnimation::None => "Saves a crisp static PNG cursor with zero extra CPU",
            CursorMakerAnimation::Breathe => "Smoothly grows and shrinks in a steady loop",
            CursorMakerAnimation::Spin => "Spins smoothly around your exact click point",
            CursorMakerAnimation::Rainbow => "Cycles smoothly through bright neon colors",
            CursorMakerAnimation::Expand => "Crosshair lines or ring pulse outward and snap back",
            CursorMakerAnimation::Blink => "Alternates cleanly between your color and a bright flash",
        }
    }

    pub fn uses_strength(self) -> bool {
        matches!(
            self,
            CursorMakerAnimation::Breathe
                | CursorMakerAnimation::Expand
                | CursorMakerAnimation::Blink
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CursorMakerSpec {
    #[serde(default)]
    pub shape: CursorMakerShape,
    #[serde(default = "default_arm_length")]
    pub arm_length: u8,
    #[serde(default = "default_thickness")]
    pub thickness: u8,
    #[serde(default = "default_center_gap")]
    pub center_gap: u8,
    #[serde(default = "default_ring_radius")]
    pub ring_radius: u8,
    #[serde(default = "default_arrow_scale")]
    pub arrow_scale: u8,
    #[serde(default = "default_true")]
    pub show_center_dot: bool,
    #[serde(default = "default_dot_size")]
    pub dot_size: u8,
    #[serde(default)]
    pub t_shape: bool,
    #[serde(default = "default_true")]
    pub outline: bool,
    #[serde(default = "default_outline_thickness")]
    pub outline_thickness: u8,
    #[serde(default = "default_color_rgb")]
    pub color_rgb: [u8; 3],
    #[serde(default = "default_outline_rgb")]
    pub outline_rgb: [u8; 3],
    #[serde(default)]
    pub animation: CursorMakerAnimation,
    #[serde(default = "default_anim_speed")]
    pub anim_speed: f32,
    #[serde(default = "default_anim_strength")]
    pub anim_strength: f32,
}

fn default_arm_length() -> u8 {
    9
}
fn default_thickness() -> u8 {
    2
}
fn default_center_gap() -> u8 {
    4
}
fn default_ring_radius() -> u8 {
    10
}
fn default_arrow_scale() -> u8 {
    100
}
fn default_true() -> bool {
    true
}
fn default_dot_size() -> u8 {
    2
}
fn default_outline_thickness() -> u8 {
    1
}
fn default_color_rgb() -> [u8; 3] {
    [0, 230, 255]
}
fn default_outline_rgb() -> [u8; 3] {
    [12, 16, 22]
}
fn default_anim_speed() -> f32 {
    1.0
}
fn default_anim_strength() -> f32 {
    0.7
}

impl Default for CursorMakerSpec {
    fn default() -> Self {
        Self::preset_pro_cyan_crosshair()
    }
}

impl CursorMakerSpec {
    pub fn preset_pro_cyan_crosshair() -> Self {
        Self {
            shape: CursorMakerShape::Crosshair,
            arm_length: 9,
            thickness: 2,
            center_gap: 4,
            ring_radius: 10,
            arrow_scale: 100,
            show_center_dot: true,
            dot_size: 2,
            t_shape: false,
            outline: true,
            outline_thickness: 1,
            color_rgb: [0, 230, 255],
            outline_rgb: [12, 16, 22],
            animation: CursorMakerAnimation::None,
            anim_speed: 1.0,
            anim_strength: 0.7,
        }
    }

    pub fn preset_minimal_white_dot() -> Self {
        Self {
            shape: CursorMakerShape::Dot,
            arm_length: 8,
            thickness: 2,
            center_gap: 3,
            ring_radius: 10,
            arrow_scale: 100,
            show_center_dot: true,
            dot_size: 3,
            t_shape: false,
            outline: true,
            outline_thickness: 1,
            color_rgb: [255, 255, 255],
            outline_rgb: [12, 16, 22],
            animation: CursorMakerAnimation::None,
            anim_speed: 1.0,
            anim_strength: 0.7,
        }
    }

    pub fn preset_spinning_neon_ring() -> Self {
        Self {
            shape: CursorMakerShape::XCross,
            arm_length: 8,
            thickness: 2,
            center_gap: 5,
            ring_radius: 11,
            arrow_scale: 100,
            show_center_dot: true,
            dot_size: 2,
            t_shape: false,
            outline: true,
            outline_thickness: 1,
            color_rgb: [80, 255, 165],
            outline_rgb: [12, 16, 22],
            animation: CursorMakerAnimation::Spin,
            anim_speed: 1.0,
            anim_strength: 0.7,
        }
    }

    pub fn preset_classic_2019_arrow() -> Self {
        Self {
            shape: CursorMakerShape::AngularArrow,
            arm_length: 7,
            thickness: 2,
            center_gap: 4,
            ring_radius: 10,
            arrow_scale: 100,
            show_center_dot: false,
            dot_size: 2,
            t_shape: false,
            outline: true,
            outline_thickness: 1,
            color_rgb: [32, 36, 44],
            outline_rgb: [248, 250, 255],
            animation: CursorMakerAnimation::None,
            anim_speed: 1.0,
            anim_strength: 0.7,
        }
    }

    pub const COLOR_SWATCHES: [(&'static str, [u8; 3]); 8] = [
        ("Cyan", [0, 230, 255]),
        ("White", [255, 255, 255]),
        ("Green", [75, 245, 130]),
        ("Yellow", [255, 230, 60]),
        ("Red", [255, 75, 85]),
        ("Pink", [255, 110, 210]),
        ("Purple", [175, 115, 255]),
        ("Black", [28, 32, 40]),
    ];

    pub fn sanitized(&self) -> Self {
        let speed = if self.anim_speed.is_finite() {
            self.anim_speed.clamp(0.5, 2.5)
        } else {
            1.0
        };
        let strength = if self.anim_strength.is_finite() {
            self.anim_strength.clamp(0.2, 1.5)
        } else {
            0.7
        };
        Self {
            shape: self.shape,
            arm_length: self.arm_length.clamp(3, 24),
            thickness: self.thickness.clamp(1, 6),
            center_gap: self.center_gap.clamp(0, 16),
            ring_radius: self.ring_radius.clamp(4, 24),
            arrow_scale: self.arrow_scale.clamp(65, 145),
            show_center_dot: self.show_center_dot,
            dot_size: self.dot_size.clamp(1, 6),
            t_shape: self.t_shape,
            outline: self.outline,
            outline_thickness: self.outline_thickness.clamp(1, 3),
            color_rgb: self.color_rgb,
            outline_rgb: self.outline_rgb,
            animation: self.animation,
            anim_speed: speed,
            anim_strength: strength,
        }
    }

    pub fn is_animated(&self) -> bool {
        self.animation != CursorMakerAnimation::None
    }

    pub fn frame_count(&self) -> usize {
        if self.is_animated() {
            CURSOR_MAKER_ANIM_FRAMES
        } else {
            1
        }
    }

    pub fn frame_delay_ms(&self) -> u32 {
        if !self.is_animated() {
            return 0;
        }
        let s = self.sanitized();
        let base_ms = match s.animation {
            CursorMakerAnimation::Spin | CursorMakerAnimation::Rainbow => 55.0,
            CursorMakerAnimation::Breathe | CursorMakerAnimation::Expand => 60.0,
            CursorMakerAnimation::Blink => 70.0,
            CursorMakerAnimation::None => 0.0,
        };
        (base_ms / s.anim_speed).round().clamp(25.0, 180.0) as u32
    }

    /// Picks a guaranteed readable outline color (automatically flips to white if both fill and
    /// outline are very dark so a black cursor stays visible on dark maps).
    pub fn effective_outline_rgb(&self) -> [u8; 3] {
        let fill_lum = luma_u8(self.color_rgb);
        let out_lum = luma_u8(self.outline_rgb);
        if fill_lum < 65 && out_lum < 65 {
            [248, 250, 255]
        } else if fill_lum > 215 && out_lum > 215 {
            [12, 16, 22]
        } else {
            self.outline_rgb
        }
    }

    /// Deterministic compact signature string for live preview cache invalidation.
    pub fn cache_signature(&self) -> String {
        let s = self.sanitized();
        format!(
            "{:?}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{:02x}{:02x}{:02x}:{:02x}{:02x}{:02x}:{:?}:{:.2}:{:.2}",
            s.shape,
            s.arm_length,
            s.thickness,
            s.center_gap,
            s.ring_radius,
            s.arrow_scale,
            s.show_center_dot as u8,
            s.dot_size,
            s.t_shape as u8,
            s.outline as u8,
            s.outline_thickness,
            s.color_rgb[0],
            s.color_rgb[1],
            s.color_rgb[2],
            s.outline_rgb[0],
            s.outline_rgb[1],
            s.outline_rgb[2],
            s.animation,
            s.anim_speed,
            s.anim_strength,
        )
    }
}

#[inline]
fn luma_u8(rgb: [u8; 3]) -> u32 {
    (rgb[0] as u32 * 299 + rgb[1] as u32 * 587 + rgb[2] as u32 * 114) / 1000
}

fn hsv_to_rgb(h_deg: f32, s: f32, v: f32) -> [u8; 3] {
    let h = ((h_deg % 360.0) + 360.0) % 360.0;
    let c = v * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn rgb_to_hue_deg(rgb: [u8; 3]) -> f32 {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if d < 1e-4 {
        return 190.0; // Default cyan hue when starting from monochrome white/black
    }
    let h = if (max - r).abs() < 1e-5 {
        60.0 * (((g - b) / d) % 6.0)
    } else if (max - g).abs() < 1e-5 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    (h + 360.0) % 360.0
}

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    [
        (a[0] as f32 * inv + b[0] as f32 * t).round().clamp(0.0, 255.0) as u8,
        (a[1] as f32 * inv + b[1] as f32 * t).round().clamp(0.0, 255.0) as u8,
        (a[2] as f32 * inv + b[2] as f32 * t).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Signed distance to an axis-aligned box centered at `(cx, cy)` with half-extents `(hx, hy)`.
#[inline]
fn sd_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32) -> f32 {
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside
}

/// Point-in-polygon check (winding/raycast) for the sharp angular 2013-2021 arrow silhouette.
/// Vertices are in local coordinates with the exact arrow tip at `(0.0, 0.0)`.
fn point_in_poly(px: f32, py: f32, verts: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = verts.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = verts[i];
        let (xj, yj) = verts[j];
        let intersect = ((yi > py) != (yj > py))
            && (px < (xj - xi) * (py - yi) / (yj - yi + 1e-9) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Minimum unsigned distance from `(px, py)` to polygon edges.
fn dist_to_poly_edges(px: f32, py: f32, verts: &[(f32, f32)]) -> f32 {
    let mut min_d2 = f32::INFINITY;
    let n = verts.len();
    for i in 0..n {
        let (ax, ay) = verts[i];
        let (bx, by) = verts[(i + 1) % n];
        let abx = bx - ax;
        let aby = by - ay;
        let apx = px - ax;
        let apy = py - ay;
        let denom = (abx * abx + aby * aby).max(1e-9);
        let t = ((apx * abx + apy * aby) / denom).clamp(0.0, 1.0);
        let cx = ax + abx * t;
        let cy = ay + aby * t;
        let d2 = (px - cx).powi(2) + (py - cy).powi(2);
        if d2 < min_d2 {
            min_d2 = d2;
        }
    }
    min_d2.sqrt()
}

/// Signed distance to a polygon (`<= 0` inside, `> 0` outside).
fn sd_poly(px: f32, py: f32, verts: &[(f32, f32)]) -> f32 {
    let d = dist_to_poly_edges(px, py, verts);
    if point_in_poly(px, py, verts) { -d } else { d }
}

/// Renders one deterministic `64x64` RGBA frame of `spec`.
/// Center click-point is always anchored cleanly at `(32, 32)` (including the tip of `AngularArrow`
/// and `ArrowCrosshair`, matching Roblox's native `64x64` centered `ArrowCursor.png` contract).
/// When `binary_alpha` is true (used for GIF encoding), pixels are strictly transparent (`0`) or
/// opaque (`255`) so 1-bit GIF transparency never produces fuzzy edge halos.
pub fn render_frame_rgba(
    spec: &CursorMakerSpec,
    frame_idx: usize,
    frame_count: usize,
    binary_alpha: bool,
) -> (u32, u32, Vec<u8>) {
    let s = spec.sanitized();
    let size = CURSOR_MAKER_CANVAS_SIZE as usize;
    let total = frame_count.max(1);
    let phase = ((frame_idx % total) as f32) / (total as f32);
    let wave = (phase * TAU).sin(); // -1..1
    let wave01 = 0.5 - 0.5 * (phase * TAU).cos(); // 0..1..0 smooth loop

    // Compute animation modifiers strictly deterministically from phase
    let mut scale_mult = 1.0_f32;
    let mut rot_rad = 0.0_f32;
    let mut extra_gap = 0.0_f32;
    let mut fill_rgb = s.color_rgb;
    let outline_rgb = s.effective_outline_rgb();

    match s.animation {
        CursorMakerAnimation::None => {}
        CursorMakerAnimation::Breathe => {
            scale_mult = 1.0 + wave * 0.22 * s.anim_strength;
        }
        CursorMakerAnimation::Spin => {
            rot_rad = phase * TAU;
        }
        CursorMakerAnimation::Rainbow => {
            let base_hue = rgb_to_hue_deg(s.color_rgb);
            fill_rgb = hsv_to_rgb(base_hue + phase * 360.0, 0.90, 1.0);
        }
        CursorMakerAnimation::Expand => {
            extra_gap = wave01 * 5.0 * s.anim_strength;
            if matches!(
                s.shape,
                CursorMakerShape::Dot | CursorMakerShape::AngularArrow
            ) {
                scale_mult = 1.0 + wave01 * 0.26 * s.anim_strength;
            }
        }
        CursorMakerAnimation::Blink => {
            let flash_target = if luma_u8(s.color_rgb) > 210 {
                [80, 235, 255]
            } else {
                [255, 255, 255]
            };
            let blend = (wave01 * s.anim_strength).clamp(0.0, 1.0);
            fill_rgb = lerp_rgb(s.color_rgb, flash_target, blend);
        }
    }

    let center = (size as f32) * 0.5; // 32.0
    let cos_r = rot_rad.cos();
    let sin_r = rot_rad.sin();

    // Base geometry in local pixel coordinates centered at (0, 0)
    let arm_len = (s.arm_length as f32) * scale_mult;
    let half_thick = ((s.thickness as f32) * 0.5 * scale_mult).max(0.5);
    let gap = (s.center_gap as f32) * scale_mult + extra_gap;
    let ring_r = ((s.ring_radius as f32) * scale_mult + extra_gap * 0.65).clamp(3.0, 26.0);
    let dot_r = ((s.dot_size as f32) * 0.55 * scale_mult).max(0.75);
    let arrow_sc = (s.arrow_scale as f32 / 100.0) * scale_mult;

    // Authentic 2013-2021 angular Roblox pointer geometry (17x24 proportion), tip anchored at (0, 0)
    let arrow_verts: [(f32, f32); 4] = [
        (0.0, 0.0),
        (0.0, 21.0 * arrow_sc),
        (6.2 * arrow_sc, 14.8 * arrow_sc),
        (14.8 * arrow_sc, 14.8 * arrow_sc),
    ];

    // Evaluate signed distance field at every pixel center (x + 0.5, y + 0.5)
    let mut sdf = vec![100.0_f32; size * size];
    for y in 0..size {
        for x in 0..size {
            let gx = (x as f32 + 0.5) - center;
            let gy = (y as f32 + 0.5) - center;
            // Inverse rotate coordinates into shape-local frame
            let lx = gx * cos_r + gy * sin_r;
            let ly = -gx * sin_r + gy * cos_r;

            let mut d = 100.0_f32;

            match s.shape {
                CursorMakerShape::Crosshair => {
                    let mid = gap + arm_len * 0.5;
                    let half_l = arm_len * 0.5;
                    d = d.min(sd_box(lx, ly, mid, 0.0, half_l, half_thick));
                    d = d.min(sd_box(lx, ly, -mid, 0.0, half_l, half_thick));
                    d = d.min(sd_box(lx, ly, 0.0, mid, half_thick, half_l));
                    if !s.t_shape {
                        d = d.min(sd_box(lx, ly, 0.0, -mid, half_thick, half_l));
                    }
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d = d.min(dd);
                    }
                }
                CursorMakerShape::XCross => {
                    // Rotate 45 deg into diagonal frame
                    let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;
                    let dx = (lx - ly) * inv_sqrt2;
                    let dy = (lx + ly) * inv_sqrt2;
                    let mid = gap + arm_len * 0.5;
                    let half_l = arm_len * 0.5;
                    d = d.min(sd_box(dx, dy, mid, 0.0, half_l, half_thick));
                    d = d.min(sd_box(dx, dy, -mid, 0.0, half_l, half_thick));
                    d = d.min(sd_box(dx, dy, 0.0, mid, half_thick, half_l));
                    d = d.min(sd_box(dx, dy, 0.0, -mid, half_thick, half_l));
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d = d.min(dd);
                    }
                }
                CursorMakerShape::Dot => {
                    let r = ((s.dot_size as f32) * 1.15 * scale_mult).max(1.2);
                    d = (gx * gx + gy * gy).sqrt() - r;
                }
                CursorMakerShape::Ring => {
                    let dist = (lx * lx + ly * ly).sqrt();
                    d = (dist - ring_r).abs() - half_thick;
                    // Add 4 subtle cardinal tick marks when Spin is active so rotation is clearly visible!
                    if s.animation == CursorMakerAnimation::Spin {
                        let tick_mid = ring_r + half_thick + 2.0;
                        let tick_h = (half_thick * 0.85).max(0.75);
                        d = d.min(sd_box(lx, ly, tick_mid, 0.0, 2.0, tick_h));
                        d = d.min(sd_box(lx, ly, -tick_mid, 0.0, 2.0, tick_h));
                        d = d.min(sd_box(lx, ly, 0.0, tick_mid, tick_h, 2.0));
                        d = d.min(sd_box(lx, ly, 0.0, -tick_mid, tick_h, 2.0));
                    }
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d = d.min(dd);
                    }
                }
                CursorMakerShape::AngularArrow => {
                    // For non-Spin animations keep the sharp tip pinned at (0, 0)
                    d = sd_poly(lx, ly, &arrow_verts);
                }
                CursorMakerShape::ArrowCrosshair => {
                    d = d.min(sd_poly(lx, ly, &arrow_verts));
                    let sub_len = (arm_len * 0.65).max(3.0);
                    let sub_gap = (gap + 2.0).max(3.0);
                    let mid = sub_gap + sub_len * 0.5;
                    let half_l = sub_len * 0.5;
                    let thin = (half_thick * 0.75).max(0.5);
                    // Top & left subtle reticle arms around the tip so they don't collide with arrow body
                    d = d.min(sd_box(lx, ly, -mid, 0.0, half_l, thin));
                    d = d.min(sd_box(lx, ly, 0.0, -mid, thin, half_l));
                }
            }

            sdf[y * size + x] = d;
        }
    }

    let outline_w = if s.outline {
        s.outline_thickness as f32
    } else {
        0.0
    };

    let mut rgba = vec![0u8; size * size * 4];
    for idx in 0..(size * size) {
        let d = sdf[idx];
        let base = idx * 4;
        if binary_alpha {
            if d <= 0.15 {
                rgba[base] = fill_rgb[0];
                rgba[base + 1] = fill_rgb[1];
                rgba[base + 2] = fill_rgb[2];
                rgba[base + 3] = 255;
            } else if s.outline && d <= outline_w + 0.25 {
                rgba[base] = outline_rgb[0];
                rgba[base + 1] = outline_rgb[1];
                rgba[base + 2] = outline_rgb[2];
                rgba[base + 3] = 255;
            }
        } else {
            // Smooth 1px anti-aliased edge for crisp static PNG cursors
            let fill_cov = (0.5 - d).clamp(0.0, 1.0);
            if s.outline {
                let outer_cov = (outline_w + 0.5 - d).clamp(0.0, 1.0);
                if outer_cov > 0.001 {
                    let rgb = lerp_rgb(outline_rgb, fill_rgb, fill_cov);
                    rgba[base] = rgb[0];
                    rgba[base + 1] = rgb[1];
                    rgba[base + 2] = rgb[2];
                    rgba[base + 3] = (outer_cov * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            } else if fill_cov > 0.001 {
                rgba[base] = fill_rgb[0];
                rgba[base + 1] = fill_rgb[1];
                rgba[base + 2] = fill_rgb[2];
                rgba[base + 3] = (fill_cov * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    (CURSOR_MAKER_CANVAS_SIZE, CURSOR_MAKER_CANVAS_SIZE, rgba)
}

/// Encodes a static `64x64` RGBA PNG cursor deterministically.
pub fn encode_static_png(spec: &CursorMakerSpec) -> Result<Vec<u8>, String> {
    let (w, h, rgba) = render_frame_rgba(spec, 0, 1, false);
    let mut out = Vec::with_capacity(2048);
    let encoder = PngEncoder::new(&mut out);
    encoder
        .write_image(&rgba, w, h, ExtendedColorType::Rgba8)
        .map_err(|e| format!("Failed to encode custom cursor PNG: {}", e))?;
    Ok(out)
}

/// Encodes a smooth looping `64x64` transparent animated GIF cursor deterministically.
pub fn encode_animated_gif(spec: &CursorMakerSpec) -> Result<Vec<u8>, String> {
    let s = spec.sanitized();
    let count = CURSOR_MAKER_ANIM_FRAMES;
    let delay_ms = s.frame_delay_ms().max(25);
    let mut out = Vec::with_capacity(16 * 1024);
    {
        let mut encoder = GifEncoder::new_with_speed(Cursor::new(&mut out), 10);
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|e| format!("Failed to configure GIF loop repeat: {}", e))?;
        for idx in 0..count {
            let (w, h, rgba) = render_frame_rgba(&s, idx, count, true);
            let img = RgbaImage::from_raw(w, h, rgba)
                .ok_or_else(|| "Internal cursor buffer size mismatch".to_string())?;
            let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(delay_ms, 1));
            encoder
                .encode_frame(frame)
                .map_err(|e| format!("Failed to encode animated cursor frame {}: {}", idx, e))?;
        }
    }
    Ok(out)
}

/// Encodes `spec` to either a crisp static PNG (`("png", bytes)`) or a looping animated GIF
/// (`("gif", bytes)`) depending on `spec.animation`.
pub fn encode_cursor_bytes(spec: &CursorMakerSpec) -> Result<(&'static str, Vec<u8>), String> {
    let s = spec.sanitized();
    if s.is_animated() {
        Ok(("gif", encode_animated_gif(&s)?))
    } else {
        Ok(("png", encode_static_png(&s)?))
    }
}

/// Renders and saves `spec` cleanly inside `Paths::cursors_dir()` under a deterministic slot-scoped
/// filename (`maker_<slot_tag>.png` or `.gif`), returning the relative filename stored in config.
pub fn export_to_cursors_dir(spec: &CursorMakerSpec, slot_tag: &str) -> Result<String, String> {
    let (ext, bytes) = encode_cursor_bytes(spec)?;
    let safe_tag: String = slot_tag
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .take(48)
        .collect();
    let safe_tag = if safe_tag.is_empty() {
        "custom".to_string()
    } else {
        safe_tag
    };

    let dir = crate::config::Paths::cursors_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create cursors folder: {}", e))?;

    let rel_name = format!("maker_{}.{}", safe_tag, ext);
    let target = dir.join(&rel_name);
    let seq = {
        static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    };
    let tmp = dir.join(format!(".tmp_{}_{}_{}", std::process::id(), seq, rel_name));
    fs::write(&tmp, &bytes).map_err(|e| format!("Failed to write generated cursor: {}", e))?;

    // Direct atomic replace (MoveFileExW MOVEFILE_REPLACE_EXISTING via fs::rename on Windows)
    // with short retry so a transient file lock never destroys both old and new cursor files.
    let mut last_err = None;
    for attempt in 0..6u32 {
        match fs::rename(&tmp, &target) {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                if attempt < 5 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        }
    }
    if let Some(e) = last_err {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Failed to finalize generated cursor: {}", e));
    }

    // Remove the stale opposite format (e.g. old .png when switching to animated .gif) to prevent clutter
    let alt_ext = if ext == "gif" { "png" } else { "gif" };
    let alt_path = dir.join(format!("maker_{}.{}", safe_tag, alt_ext));
    if alt_path.is_file() {
        let _ = fs::remove_file(&alt_path);
    }

    Ok(rel_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cursor_maker_png_and_gif_are_strictly_deterministic() {
        let static_spec = CursorMakerSpec::preset_pro_cyan_crosshair();
        let png1 = encode_static_png(&static_spec).expect("static PNG must encode");
        let png2 = encode_static_png(&static_spec).expect("second static PNG must encode");
        assert_eq!(png1, png2, "Static PNG output must be byte-for-byte deterministic");
        assert!(png1.starts_with(&[0x89, b'P', b'N', b'G']));

        let anim_spec = CursorMakerSpec::preset_spinning_neon_ring();
        let gif1 = encode_animated_gif(&anim_spec).expect("animated GIF must encode");
        let gif2 = encode_animated_gif(&anim_spec).expect("second animated GIF must encode");
        assert_eq!(gif1, gif2, "Animated GIF output must be byte-for-byte deterministic");
        assert!(gif1.starts_with(b"GIF89a"));
    }

    #[test]
    fn test_all_shapes_render_visible_pixels_with_valid_center_alignment() {
        for shape in CursorMakerShape::ALL {
            let mut spec = CursorMakerSpec::default();
            spec.shape = shape;
            let (w, h, rgba) = render_frame_rgba(&spec, 0, 1, false);
            assert_eq!((w, h), (64, 64));
            let visible = rgba.chunks_exact(4).filter(|p| p[3] > 20).count();
            assert!(visible >= 8, "Shape {:?} rendered too few visible pixels ({})", shape, visible);
        }
    }

    #[test]
    fn test_all_animations_encode_valid_multiframe_gif_decodable_by_cursor_decoder() {
        for anim in [
            CursorMakerAnimation::Breathe,
            CursorMakerAnimation::Spin,
            CursorMakerAnimation::Rainbow,
            CursorMakerAnimation::Expand,
            CursorMakerAnimation::Blink,
        ] {
            let mut spec = CursorMakerSpec::preset_pro_cyan_crosshair();
            spec.animation = anim;
            let (ext, bytes) = encode_cursor_bytes(&spec).expect("animated cursor must encode");
            assert_eq!(ext, "gif");

            let decoded = crate::mods::cursor_decoder::decode_cursor_asset_bytes(&bytes)
                .expect("encoded animated GIF must decode cleanly in OxideStrap cursor_decoder");
            assert!(decoded.is_animated, "Animation {:?} must decode as animated", anim);
            assert_eq!(
                decoded.frames.len(),
                CURSOR_MAKER_ANIM_FRAMES,
                "Animation {:?} must preserve all {} frames",
                anim,
                CURSOR_MAKER_ANIM_FRAMES
            );
            assert_eq!(decoded.frames[0].width, 64);
            assert_eq!(decoded.frames[0].height, 64);
            // At least two frames must differ visibly so the animation actually moves/changes
            let differs = decoded.frames.iter().skip(1).any(|f| f.rgba != decoded.frames[0].rgba);
            assert!(differs, "Animation {:?} frames must actually animate", anim);
        }
    }

    #[test]
    fn test_export_to_cursors_dir_writes_and_cleans_opposite_extension() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_test_cursor_maker_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        let static_spec = CursorMakerSpec::preset_minimal_white_dot();
        let rel_png = export_to_cursors_dir(&static_spec, "unit_slot").unwrap();
        assert_eq!(rel_png, "maker_unit_slot.png");
        assert!(crate::config::Paths::cursors_dir().join(&rel_png).is_file());

        let anim_spec = CursorMakerSpec::preset_spinning_neon_ring();
        let rel_gif = export_to_cursors_dir(&anim_spec, "unit_slot").unwrap();
        assert_eq!(rel_gif, "maker_unit_slot.gif");
        assert!(crate::config::Paths::cursors_dir().join(&rel_gif).is_file());
        assert!(
            !crate::config::Paths::cursors_dir().join(&rel_png).exists(),
            "Old static PNG must be cleaned up when replaced with animated GIF for same slot"
        );

        crate::config::Paths::set_test_oxidestrap_dir(None);
        let _ = fs::remove_dir_all(&temp_dir);
    }
}
