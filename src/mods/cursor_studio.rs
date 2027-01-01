use std::collections::VecDeque;
use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2, TAU};
use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::codecs::gif::{GifEncoder, Repeat};
use image::codecs::png::PngEncoder;
use image::{Delay, ExtendedColorType, Frame, ImageEncoder, RgbaImage};
use serde::{Deserialize, Serialize};

pub const CURSOR_MAKER_CANVAS_SIZE: u32 = 64;
pub const CURSOR_MAKER_ANIM_FRAMES: usize = 18;
pub const CURSOR_MAKER_DRAW_GRID: usize = 32;

const MAKER_PRESETS_FILENAME: &str = "maker_presets.json";
const MAX_SAVED_DESIGNS: usize = 32;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum CursorMakerMode {
    ShapeBuilder,
    FreehandDraw,
}

impl Default for CursorMakerMode {
    fn default() -> Self {
        CursorMakerMode::ShapeBuilder
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum CursorMakerShape {
    Crosshair,
    XCross,
    Dot,
    Ring,
    AngularArrow,
    ArrowCrosshair,
    Diamond,
    Star,
    Heart,
    Chevron,
    Brackets,
    Triangle,
}

impl Default for CursorMakerShape {
    fn default() -> Self {
        CursorMakerShape::Crosshair
    }
}

impl CursorMakerShape {
    pub const ALL: [CursorMakerShape; 12] = [
        CursorMakerShape::Crosshair,
        CursorMakerShape::XCross,
        CursorMakerShape::Dot,
        CursorMakerShape::Ring,
        CursorMakerShape::AngularArrow,
        CursorMakerShape::ArrowCrosshair,
        CursorMakerShape::Diamond,
        CursorMakerShape::Star,
        CursorMakerShape::Heart,
        CursorMakerShape::Chevron,
        CursorMakerShape::Brackets,
        CursorMakerShape::Triangle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CursorMakerShape::Crosshair => "Crosshair (+)",
            CursorMakerShape::XCross => "X-Cross (x)",
            CursorMakerShape::Dot => "Center Dot",
            CursorMakerShape::Ring => "Target Ring",
            CursorMakerShape::AngularArrow => "Classic Arrow",
            CursorMakerShape::ArrowCrosshair => "Arrow + Target",
            CursorMakerShape::Diamond => "Diamond",
            CursorMakerShape::Star => "Star / Spark",
            CursorMakerShape::Heart => "Heart",
            CursorMakerShape::Chevron => "Chevron (^)",
            CursorMakerShape::Brackets => "Brackets ([ ])",
            CursorMakerShape::Triangle => "Triangle Pointer",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            CursorMakerShape::Crosshair => {
                "Classic 4-line aiming crosshair (can also hide top line for T-shape)"
            }
            CursorMakerShape::XCross => "Sharp diagonal X-shaped aiming crosshair",
            CursorMakerShape::Dot => "Clean single dot right at your exact click point",
            CursorMakerShape::Ring => "Hollow circle reticle with optional center dot",
            CursorMakerShape::AngularArrow => {
                "Custom-colored 2013-2021 style sharp angular pointer"
            }
            CursorMakerShape::ArrowCrosshair => {
                "Sharp pointer tip paired with a subtle target reticle"
            }
            CursorMakerShape::Diamond => {
                "Crisp hollow or solid diamond reticle centered on your click point"
            }
            CursorMakerShape::Star => {
                "Sharp 4-point sparkle star cursor (toggle Hollow or Filled)"
            }
            CursorMakerShape::Heart => {
                "Smooth crisp heart cursor centered on your click point (Hollow or Filled)"
            }
            CursorMakerShape::Chevron => {
                "Sleek tactical V-shaped aiming chevron pointed right at your target"
            }
            CursorMakerShape::Brackets => {
                "Futuristic sci-fi corner brackets framing your exact click point"
            }
            CursorMakerShape::Triangle => {
                "Clean modern triangular esports pointer with tip at your click point"
            }
        }
    }

    pub fn uses_arm_length(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair
                | CursorMakerShape::XCross
                | CursorMakerShape::ArrowCrosshair
                | CursorMakerShape::Chevron
                | CursorMakerShape::Brackets
        )
    }

    pub fn uses_thickness(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair
                | CursorMakerShape::XCross
                | CursorMakerShape::Ring
                | CursorMakerShape::ArrowCrosshair
                | CursorMakerShape::Diamond
                | CursorMakerShape::Star
                | CursorMakerShape::Heart
                | CursorMakerShape::Chevron
                | CursorMakerShape::Brackets
                | CursorMakerShape::Triangle
        )
    }

    pub fn uses_center_gap(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair
                | CursorMakerShape::XCross
                | CursorMakerShape::ArrowCrosshair
                | CursorMakerShape::Chevron
                | CursorMakerShape::Brackets
        )
    }

    pub fn uses_ring_radius(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Ring
                | CursorMakerShape::Diamond
                | CursorMakerShape::Star
                | CursorMakerShape::Heart
        )
    }

    pub fn uses_arrow_scale(self) -> bool {
        matches!(
            self,
            CursorMakerShape::AngularArrow
                | CursorMakerShape::ArrowCrosshair
                | CursorMakerShape::Triangle
        )
    }

    pub fn uses_center_dot_toggle(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair
                | CursorMakerShape::XCross
                | CursorMakerShape::Ring
                | CursorMakerShape::Diamond
                | CursorMakerShape::Star
                | CursorMakerShape::Heart
                | CursorMakerShape::Chevron
                | CursorMakerShape::Brackets
        )
    }

    pub fn uses_t_shape(self) -> bool {
        matches!(self, CursorMakerShape::Crosshair)
    }

    pub fn uses_filled_toggle(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Diamond
                | CursorMakerShape::Star
                | CursorMakerShape::Heart
                | CursorMakerShape::Triangle
        )
    }

    pub fn uses_rounded_caps(self) -> bool {
        matches!(
            self,
            CursorMakerShape::Crosshair
                | CursorMakerShape::XCross
                | CursorMakerShape::ArrowCrosshair
                | CursorMakerShape::Chevron
                | CursorMakerShape::Brackets
        )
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
    ColorWave,
    OrbitSpark,
    HoverBob,
}

impl Default for CursorMakerAnimation {
    fn default() -> Self {
        CursorMakerAnimation::None
    }
}

impl CursorMakerAnimation {
    pub const ALL: [CursorMakerAnimation; 9] = [
        CursorMakerAnimation::None,
        CursorMakerAnimation::Breathe,
        CursorMakerAnimation::Spin,
        CursorMakerAnimation::Rainbow,
        CursorMakerAnimation::Expand,
        CursorMakerAnimation::Blink,
        CursorMakerAnimation::ColorWave,
        CursorMakerAnimation::OrbitSpark,
        CursorMakerAnimation::HoverBob,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CursorMakerAnimation::None => "None (Still Picture)",
            CursorMakerAnimation::Breathe => "Gentle Breathe",
            CursorMakerAnimation::Spin => "Smooth Spin",
            CursorMakerAnimation::Rainbow => "Rainbow Glow",
            CursorMakerAnimation::Expand => "Target Pulse",
            CursorMakerAnimation::Blink => "Soft Flash",
            CursorMakerAnimation::ColorWave => "Color Shift",
            CursorMakerAnimation::OrbitSpark => "Orbiting Spark",
            CursorMakerAnimation::HoverBob => "Gentle Float",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            CursorMakerAnimation::None => {
                "Saves a crisp static PNG cursor with zero extra CPU"
            }
            CursorMakerAnimation::Breathe => "Smoothly grows and shrinks in a steady loop",
            CursorMakerAnimation::Spin => "Spins smoothly around your exact click point",
            CursorMakerAnimation::Rainbow => "Cycles smoothly through bright neon colors",
            CursorMakerAnimation::Expand => {
                "Crosshair lines or reticle pulse outward and snap back"
            }
            CursorMakerAnimation::Blink => {
                "Alternates cleanly between your color and a bright flash"
            }
            CursorMakerAnimation::ColorWave => {
                "Smoothly fades back and forth between your Primary and Secondary colors"
            }
            CursorMakerAnimation::OrbitSpark => {
                "A bright glowing spark orb orbits smoothly around your cursor"
            }
            CursorMakerAnimation::HoverBob => {
                "Smooth gentle up-and-down floating hover motion"
            }
        }
    }

    pub fn uses_strength(self) -> bool {
        matches!(
            self,
            CursorMakerAnimation::Breathe
                | CursorMakerAnimation::Expand
                | CursorMakerAnimation::Blink
                | CursorMakerAnimation::OrbitSpark
                | CursorMakerAnimation::HoverBob
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasTransform {
    FlipHorizontal,
    FlipVertical,
    Rotate90Cw,
    NudgeUp,
    NudgeDown,
    NudgeLeft,
    NudgeRight,
    Clear,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CursorMakerSpec {
    #[serde(default)]
    pub mode: CursorMakerMode,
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
    #[serde(default)]
    pub rotation_deg: i16,
    #[serde(default)]
    pub offset_x: i8,
    #[serde(default)]
    pub offset_y: i8,
    #[serde(default)]
    pub filled: bool,
    #[serde(default)]
    pub rounded_caps: bool,
    #[serde(default = "default_secondary_color_rgb")]
    pub secondary_color_rgb: [u8; 3],
    #[serde(default)]
    pub use_gradient: bool,
    #[serde(default)]
    pub add_outer_ring: bool,
    #[serde(default = "default_outer_ring_radius")]
    pub outer_ring_radius: u8,
    #[serde(default = "default_outer_ring_thickness")]
    pub outer_ring_thickness: u8,
    #[serde(default = "default_true")]
    pub outer_ring_use_secondary: bool,
    #[serde(default)]
    pub glow_enabled: bool,
    #[serde(default = "default_glow_size")]
    pub glow_size: u8,
    #[serde(default = "default_glow_color_rgb")]
    pub glow_color_rgb: [u8; 3],
    #[serde(default)]
    pub canvas_rle: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedCursorDesign {
    pub name: String,
    pub spec: CursorMakerSpec,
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
fn default_secondary_color_rgb() -> [u8; 3] {
    [255, 95, 220]
}
fn default_outer_ring_radius() -> u8 {
    14
}
fn default_outer_ring_thickness() -> u8 {
    2
}
fn default_glow_size() -> u8 {
    4
}
fn default_glow_color_rgb() -> [u8; 3] {
    [0, 230, 255]
}

impl Default for CursorMakerSpec {
    fn default() -> Self {
        Self::preset_pro_cyan_crosshair()
    }
}

impl CursorMakerSpec {
    pub fn preset_pro_cyan_crosshair() -> Self {
        Self {
            mode: CursorMakerMode::ShapeBuilder,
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
            rotation_deg: 0,
            offset_x: 0,
            offset_y: 0,
            filled: false,
            rounded_caps: false,
            secondary_color_rgb: default_secondary_color_rgb(),
            use_gradient: false,
            add_outer_ring: false,
            outer_ring_radius: default_outer_ring_radius(),
            outer_ring_thickness: default_outer_ring_thickness(),
            outer_ring_use_secondary: true,
            glow_enabled: false,
            glow_size: default_glow_size(),
            glow_color_rgb: default_glow_color_rgb(),
            canvas_rle: String::new(),
        }
    }

    pub fn preset_minimal_white_dot() -> Self {
        Self {
            shape: CursorMakerShape::Dot,
            arm_length: 8,
            center_gap: 3,
            dot_size: 3,
            color_rgb: [255, 255, 255],
            ..Self::preset_pro_cyan_crosshair()
        }
    }

    pub fn preset_spinning_neon_ring() -> Self {
        Self {
            shape: CursorMakerShape::XCross,
            arm_length: 8,
            center_gap: 5,
            ring_radius: 11,
            color_rgb: [80, 255, 165],
            animation: CursorMakerAnimation::Spin,
            ..Self::preset_pro_cyan_crosshair()
        }
    }

    pub fn preset_classic_2019_arrow() -> Self {
        Self {
            shape: CursorMakerShape::AngularArrow,
            arm_length: 7,
            show_center_dot: false,
            color_rgb: [32, 36, 44],
            outline_rgb: [248, 250, 255],
            ..Self::preset_pro_cyan_crosshair()
        }
    }

    pub fn preset_neon_diamond_halo() -> Self {
        Self {
            shape: CursorMakerShape::Diamond,
            ring_radius: 9,
            thickness: 2,
            show_center_dot: true,
            dot_size: 2,
            filled: false,
            color_rgb: [0, 235, 255],
            secondary_color_rgb: [255, 85, 220],
            add_outer_ring: true,
            outer_ring_radius: 16,
            outer_ring_thickness: 2,
            outer_ring_use_secondary: true,
            glow_enabled: true,
            glow_size: 5,
            glow_color_rgb: [0, 220, 255],
            animation: CursorMakerAnimation::ColorWave,
            anim_speed: 1.0,
            anim_strength: 0.75,
            ..Self::preset_pro_cyan_crosshair()
        }
    }

    pub fn preset_glowing_star() -> Self {
        Self {
            shape: CursorMakerShape::Star,
            ring_radius: 11,
            thickness: 2,
            show_center_dot: false,
            filled: true,
            color_rgb: [255, 230, 80],
            secondary_color_rgb: [255, 125, 235],
            use_gradient: true,
            glow_enabled: true,
            glow_size: 5,
            glow_color_rgb: [255, 215, 70],
            animation: CursorMakerAnimation::OrbitSpark,
            anim_speed: 1.1,
            anim_strength: 0.8,
            ..Self::preset_pro_cyan_crosshair()
        }
    }

    pub fn preset_tactical_brackets() -> Self {
        Self {
            shape: CursorMakerShape::Brackets,
            arm_length: 8,
            thickness: 2,
            center_gap: 4,
            show_center_dot: true,
            dot_size: 2,
            color_rgb: [75, 245, 130],
            outline: true,
            outline_thickness: 1,
            animation: CursorMakerAnimation::Expand,
            anim_speed: 1.0,
            anim_strength: 0.7,
            ..Self::preset_pro_cyan_crosshair()
        }
    }

    pub fn preset_pastel_heart() -> Self {
        Self {
            shape: CursorMakerShape::Heart,
            ring_radius: 11,
            thickness: 2,
            show_center_dot: false,
            filled: true,
            color_rgb: [255, 115, 185],
            secondary_color_rgb: [175, 135, 255],
            use_gradient: true,
            outline: true,
            outline_thickness: 1,
            outline_rgb: [24, 16, 36],
            glow_enabled: true,
            glow_size: 4,
            glow_color_rgb: [255, 130, 210],
            animation: CursorMakerAnimation::HoverBob,
            anim_speed: 1.0,
            anim_strength: 0.75,
            ..Self::preset_pro_cyan_crosshair()
        }
    }

    /// Deterministic "Surprise Me!" generator producing crisp, readable, high-contrast cursors.
    pub fn randomized(seed: u64) -> Self {
        let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut next_u64 = || -> u64 {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };

        const PALETTES: [([u8; 3], [u8; 3], [u8; 3]); 8] = [
            ([0, 235, 255], [255, 85, 220], [0, 220, 255]),
            ([80, 250, 145], [0, 215, 255], [80, 245, 165]),
            ([255, 225, 70], [255, 105, 85], [255, 200, 75]),
            ([255, 110, 195], [165, 125, 255], [255, 120, 215]),
            ([175, 120, 255], [65, 230, 255], [160, 120, 255]),
            ([255, 85, 95], [255, 215, 80], [255, 95, 105]),
            ([255, 255, 255], [0, 230, 255], [115, 235, 255]),
            ([115, 255, 215], [255, 130, 175], [110, 245, 215]),
        ];

        let shape = CursorMakerShape::ALL[(next_u64() as usize) % CursorMakerShape::ALL.len()];
        let (primary, secondary, glow) = PALETTES[(next_u64() as usize) % PALETTES.len()];
        let anim_roll = (next_u64() % 100) as u32;
        let animation = if anim_roll < 30 {
            CursorMakerAnimation::None
        } else {
            let idx = 1 + ((next_u64() as usize) % (CursorMakerAnimation::ALL.len() - 1));
            CursorMakerAnimation::ALL[idx]
        };

        let filled = shape.uses_filled_toggle() && (next_u64() % 2 == 0);
        let rounded_caps = shape.uses_rounded_caps() && (next_u64() % 2 == 0);
        let use_gradient = (next_u64() % 3) != 0;
        let add_outer_ring = !matches!(shape, CursorMakerShape::Ring) && (next_u64() % 3 == 0);
        let glow_enabled = (next_u64() % 2) == 0;
        let arm_length = 6 + (next_u64() % 6) as u8;
        let thickness = 1 + (next_u64() % 3) as u8;
        let center_gap = 2 + (next_u64() % 5) as u8;
        let ring_radius = 8 + (next_u64() % 6) as u8;
        let show_center_dot = shape.uses_center_dot_toggle() && !filled && (next_u64() % 2 == 0);

        Self {
            mode: CursorMakerMode::ShapeBuilder,
            shape,
            arm_length,
            thickness,
            center_gap,
            ring_radius,
            arrow_scale: 95 + (next_u64() % 25) as u8,
            show_center_dot,
            dot_size: 2,
            t_shape: shape == CursorMakerShape::Crosshair && (next_u64() % 4 == 0),
            outline: true,
            outline_thickness: 1,
            color_rgb: primary,
            outline_rgb: [12, 16, 22],
            animation,
            anim_speed: 0.9 + ((next_u64() % 5) as f32) * 0.1,
            anim_strength: 0.65 + ((next_u64() % 5) as f32) * 0.08,
            rotation_deg: 0,
            offset_x: 0,
            offset_y: 0,
            filled,
            rounded_caps,
            secondary_color_rgb: secondary,
            use_gradient,
            add_outer_ring,
            outer_ring_radius: 14 + (next_u64() % 5) as u8,
            outer_ring_thickness: 2,
            outer_ring_use_secondary: true,
            glow_enabled,
            glow_size: 4 + (next_u64() % 3) as u8,
            glow_color_rgb: glow,
            canvas_rle: String::new(),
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
            mode: self.mode,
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
            rotation_deg: self.rotation_deg.clamp(-180, 180),
            offset_x: self.offset_x.clamp(-16, 16),
            offset_y: self.offset_y.clamp(-16, 16),
            filled: self.filled,
            rounded_caps: self.rounded_caps,
            secondary_color_rgb: self.secondary_color_rgb,
            use_gradient: self.use_gradient,
            add_outer_ring: self.add_outer_ring,
            outer_ring_radius: self.outer_ring_radius.clamp(6, 26),
            outer_ring_thickness: self.outer_ring_thickness.clamp(1, 4),
            outer_ring_use_secondary: self.outer_ring_use_secondary,
            glow_enabled: self.glow_enabled,
            glow_size: self.glow_size.clamp(2, 10),
            glow_color_rgb: self.glow_color_rgb,
            canvas_rle: self.canvas_rle.clone(),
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
            CursorMakerAnimation::Spin
            | CursorMakerAnimation::Rainbow
            | CursorMakerAnimation::OrbitSpark => 55.0,
            CursorMakerAnimation::Breathe
            | CursorMakerAnimation::Expand
            | CursorMakerAnimation::ColorWave
            | CursorMakerAnimation::HoverBob => 60.0,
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
        let canvas_hash = fnv1a64(s.canvas_rle.as_bytes());
        format!(
            "{:?}:{:?}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{:02x}{:02x}{:02x}:{:02x}{:02x}{:02x}:{:?}:{:.2}:{:.2}:{}:{}:{}:{}:{}:{:02x}{:02x}{:02x}:{}:{}:{}:{}:{}:{}:{}:{:02x}{:02x}{:02x}:{}:{:016x}",
            s.mode,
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
            s.rotation_deg,
            s.offset_x,
            s.offset_y,
            s.filled as u8,
            s.rounded_caps as u8,
            s.secondary_color_rgb[0],
            s.secondary_color_rgb[1],
            s.secondary_color_rgb[2],
            s.use_gradient as u8,
            s.add_outer_ring as u8,
            s.outer_ring_radius,
            s.outer_ring_thickness,
            s.outer_ring_use_secondary as u8,
            s.glow_enabled as u8,
            s.glow_size,
            s.glow_color_rgb[0],
            s.glow_color_rgb[1],
            s.glow_color_rgb[2],
            s.canvas_rle.len(),
            canvas_hash,
        )
    }
}

#[inline]
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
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

fn rgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let s = if max > 1e-4 { d / max } else { 0.0 };
    (rgb_to_hue_deg(rgb), s, max)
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

#[inline]
fn composite_over(dst: &mut [u8; 4], src_rgb: [u8; 3], src_a: f32) {
    let sa = src_a.clamp(0.0, 1.0);
    if sa <= 0.001 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.001 {
        *dst = [0, 0, 0, 0];
        return;
    }
    let inv_sa = 1.0 - sa;
    dst[0] = ((src_rgb[0] as f32 * sa + dst[0] as f32 * da * inv_sa) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[1] = ((src_rgb[1] as f32 * sa + dst[1] as f32 * da * inv_sa) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[2] = ((src_rgb[2] as f32 * sa + dst[2] as f32 * da * inv_sa) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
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

/// Unsigned Euclidean distance from `(px, py)` to line segment `(ax, ay) -> (bx, by)`.
#[inline]
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let apx = px - ax;
    let apy = py - ay;
    let denom = (abx * abx + aby * aby).max(1e-9);
    let t = ((apx * abx + apy * aby) / denom).clamp(0.0, 1.0);
    let cx = ax + abx * t;
    let cy = ay + aby * t;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// Exact unit-scale 2D heart SDF (y-up, bottom tip at `(0, 0)`, lobes at `y ~ 1.1`).
#[inline]
fn sd_heart_unit(mut px: f32, py: f32) -> f32 {
    px = px.abs();
    if py + px > 1.0 {
        let dx = px - 0.25;
        let dy = py - 0.75;
        return (dx * dx + dy * dy).sqrt() - SQRT_2 * 0.25;
    }
    let d1 = px * px + (py - 1.0) * (py - 1.0);
    let m = 0.5 * (px + py).max(0.0);
    let d2 = (px - m) * (px - m) + (py - m) * (py - m);
    d1.min(d2).sqrt() * (px - py).signum()
}

/// Point-in-polygon check (winding/raycast) for arbitrary simple polygons.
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

// =============================================================================
// Freehand 32x32 Pixel-Art Canvas Helpers (RLE, Drawing, Fill, Transform, Import)
// =============================================================================

#[inline]
fn normalize_canvas_px(px: [u8; 4]) -> [u8; 4] {
    if px[3] == 0 {
        [0, 0, 0, 0]
    } else {
        px
    }
}

fn parse_hex_byte(s: &str) -> Option<u8> {
    u8::from_str_radix(s, 16).ok()
}

/// Decodes a compact deterministic RLE string into an exact `32x32 = 1024` RGBA8 pixel slice.
/// Empty or malformed strings safely return a transparent canvas without panicking.
pub fn decode_canvas_pixels(rle: &str) -> Vec<[u8; 4]> {
    let total = CURSOR_MAKER_DRAW_GRID * CURSOR_MAKER_DRAW_GRID;
    let mut out = vec![[0u8; 4]; total];
    let trimmed = rle.trim();
    if trimmed.is_empty() {
        return out;
    }

    let mut pos = 0usize;
    for raw_tok in trimmed.split(',') {
        if pos >= total {
            break;
        }
        let tok = raw_tok.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some(rest) = tok.strip_prefix('t').or_else(|| tok.strip_prefix('T')) {
            let count = if rest.is_empty() {
                1usize
            } else {
                match rest.parse::<usize>() {
                    Ok(n) if n > 0 => n,
                    _ => continue,
                }
            };
            pos = pos.saturating_add(count).min(total);
        } else {
            let (hex_part, count) = match tok.split_once('*') {
                Some((h, c)) => {
                    let parsed = match c.parse::<usize>() {
                        Ok(n) if n > 0 => n,
                        _ => continue,
                    };
                    (h, parsed)
                }
                None => (tok, 1usize),
            };
            let px = if hex_part.len() == 6 {
                let (Some(r), Some(g), Some(b)) = (
                    parse_hex_byte(&hex_part[0..2]),
                    parse_hex_byte(&hex_part[2..4]),
                    parse_hex_byte(&hex_part[4..6]),
                ) else {
                    continue;
                };
                [r, g, b, 255]
            } else if hex_part.len() == 8 {
                let (Some(r), Some(g), Some(b), Some(a)) = (
                    parse_hex_byte(&hex_part[0..2]),
                    parse_hex_byte(&hex_part[2..4]),
                    parse_hex_byte(&hex_part[4..6]),
                    parse_hex_byte(&hex_part[6..8]),
                ) else {
                    continue;
                };
                normalize_canvas_px([r, g, b, a])
            } else {
                continue;
            };
            let end = pos.saturating_add(count).min(total);
            for slot in &mut out[pos..end] {
                *slot = px;
            }
            pos = end;
        }
    }

    out
}

/// Encodes a `32x32` RGBA pixel slice into a compact deterministic ASCII RLE string.
/// Returns `""` if all pixels are fully transparent so `config.json` stays tiny.
pub fn encode_canvas_pixels(pixels: &[[u8; 4]]) -> String {
    let total = CURSOR_MAKER_DRAW_GRID * CURSOR_MAKER_DRAW_GRID;
    let mut last_visible: Option<usize> = None;
    for i in 0..total.min(pixels.len()) {
        if pixels[i][3] > 0 {
            last_visible = Some(i);
        }
    }
    let Some(end_idx) = last_visible else {
        return String::new();
    };

    let mut out = String::with_capacity(256);
    let mut i = 0usize;
    while i <= end_idx {
        let cur = normalize_canvas_px(pixels[i]);
        let mut run = 1usize;
        while i + run <= end_idx && normalize_canvas_px(pixels[i + run]) == cur {
            run += 1;
        }
        if !out.is_empty() {
            out.push(',');
        }
        if cur[3] == 0 {
            if run == 1 {
                out.push('t');
            } else {
                out.push('t');
                out.push_str(&run.to_string());
            }
        } else {
            if cur[3] == 255 {
                out.push_str(&format!("{:02x}{:02x}{:02x}", cur[0], cur[1], cur[2]));
            } else {
                out.push_str(&format!(
                    "{:02x}{:02x}{:02x}{:02x}",
                    cur[0], cur[1], cur[2], cur[3]
                ));
            }
            if run > 1 {
                out.push('*');
                out.push_str(&run.to_string());
            }
        }
        i += run;
    }

    out
}

#[inline]
fn set_canvas_px(pixels: &mut [[u8; 4]], x: i32, y: i32, rgba: [u8; 4]) {
    let g = CURSOR_MAKER_DRAW_GRID as i32;
    if x >= 0 && x < g && y >= 0 && y < g {
        pixels[(y as usize) * CURSOR_MAKER_DRAW_GRID + (x as usize)] = rgba;
    }
}

#[inline]
fn plot_with_symmetry(pixels: &mut [[u8; 4]], x: i32, y: i32, rgba: [u8; 4], symmetry: u8) {
    let last = (CURSOR_MAKER_DRAW_GRID as i32) - 1;
    set_canvas_px(pixels, x, y, rgba);
    if symmetry == 1 {
        set_canvas_px(pixels, last - x, y, rgba);
    } else if symmetry >= 2 {
        set_canvas_px(pixels, last - x, y, rgba);
        set_canvas_px(pixels, x, last - y, rgba);
        set_canvas_px(pixels, last - x, last - y, rgba);
    }
}

/// Draws a crisp Bresenham line on the `32x32` freehand canvas with brush size `1..=3`
/// and symmetry (`0 = Off`, `1 = Left-Right Mirror`, `2 = 4-Way Mirror`).
pub fn draw_line_on_canvas(
    pixels: &mut [[u8; 4]],
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    brush_size: u8,
    rgba: [u8; 4],
    symmetry: u8,
) {
    let total = CURSOR_MAKER_DRAW_GRID * CURSOR_MAKER_DRAW_GRID;
    if pixels.len() < total {
        return;
    }
    let norm = normalize_canvas_px(rgba);
    let brush = brush_size.clamp(1, 3);

    let stamp = |buf: &mut [[u8; 4]], cx: i32, cy: i32| match brush {
        1 => plot_with_symmetry(buf, cx, cy, norm, symmetry),
        2 => {
            for dy in 0..=1 {
                for dx in 0..=1 {
                    plot_with_symmetry(buf, cx + dx, cy + dy, norm, symmetry);
                }
            }
        }
        _ => {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    plot_with_symmetry(buf, cx + dx, cy + dy, norm, symmetry);
                }
            }
        }
    };

    let mut cx = x0;
    let mut cy = y0;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    loop {
        stamp(pixels, cx, cy);
        if cx == x1 && cy == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            if cx == x1 {
                break;
            }
            err += dy;
            cx += sx;
        }
        if e2 <= dx {
            if cy == y1 {
                break;
            }
            err += dx;
            cy += sy;
        }
    }
}

/// Iterative 4-connected BFS flood fill on the `32x32` freehand canvas (zero recursion).
pub fn flood_fill_canvas(
    pixels: &mut [[u8; 4]],
    start_x: usize,
    start_y: usize,
    fill_rgba: [u8; 4],
) {
    let g = CURSOR_MAKER_DRAW_GRID;
    let total = g * g;
    if pixels.len() < total || start_x >= g || start_y >= g {
        return;
    }
    let fill = normalize_canvas_px(fill_rgba);
    let target = normalize_canvas_px(pixels[start_y * g + start_x]);
    if target == fill {
        return;
    }

    let mut visited = vec![false; total];
    let mut queue = VecDeque::with_capacity(64);
    let start_idx = start_y * g + start_x;
    visited[start_idx] = true;
    queue.push_back((start_x, start_y));

    while let Some((x, y)) = queue.pop_front() {
        let idx = y * g + x;
        if normalize_canvas_px(pixels[idx]) != target {
            continue;
        }
        pixels[idx] = fill;

        if x > 0 {
            let ni = y * g + (x - 1);
            if !visited[ni] && normalize_canvas_px(pixels[ni]) == target {
                visited[ni] = true;
                queue.push_back((x - 1, y));
            }
        }
        if x + 1 < g {
            let ni = y * g + (x + 1);
            if !visited[ni] && normalize_canvas_px(pixels[ni]) == target {
                visited[ni] = true;
                queue.push_back((x + 1, y));
            }
        }
        if y > 0 {
            let ni = (y - 1) * g + x;
            if !visited[ni] && normalize_canvas_px(pixels[ni]) == target {
                visited[ni] = true;
                queue.push_back((x, y - 1));
            }
        }
        if y + 1 < g {
            let ni = (y + 1) * g + x;
            if !visited[ni] && normalize_canvas_px(pixels[ni]) == target {
                visited[ni] = true;
                queue.push_back((x, y + 1));
            }
        }
    }
}

/// Applies an in-place pixel-grid transform (`Flip`, `Rotate90Cw`, `Nudge`, or `Clear`) to `32x32` pixels.
pub fn transform_canvas(pixels: &mut [[u8; 4]], op: CanvasTransform) {
    let g = CURSOR_MAKER_DRAW_GRID;
    let total = g * g;
    if pixels.len() < total {
        return;
    }
    if op == CanvasTransform::Clear {
        for p in &mut pixels[..total] {
            *p = [0, 0, 0, 0];
        }
        return;
    }
    let src = pixels[..total].to_vec();
    let mut dst = vec![[0u8; 4]; total];
    for y in 0..g {
        for x in 0..g {
            let px = src[y * g + x];
            match op {
                CanvasTransform::FlipHorizontal => dst[y * g + (g - 1 - x)] = px,
                CanvasTransform::FlipVertical => dst[(g - 1 - y) * g + x] = px,
                CanvasTransform::Rotate90Cw => dst[x * g + (g - 1 - y)] = px,
                CanvasTransform::NudgeUp => {
                    if y > 0 {
                        dst[(y - 1) * g + x] = px;
                    }
                }
                CanvasTransform::NudgeDown => {
                    if y + 1 < g {
                        dst[(y + 1) * g + x] = px;
                    }
                }
                CanvasTransform::NudgeLeft => {
                    if x > 0 {
                        dst[y * g + (x - 1)] = px;
                    }
                }
                CanvasTransform::NudgeRight => {
                    if x + 1 < g {
                        dst[y * g + (x + 1)] = px;
                    }
                }
                CanvasTransform::Clear => {}
            }
        }
    }
    pixels[..total].copy_from_slice(&dst);
}

/// Renders the current Shape Builder design cleanly down into a `32x32` pixel-art buffer
/// (stripping outline/glow/animation so users can edit pixels freely and still apply dynamic outline/glow/animation!).
pub fn stamp_shape_to_canvas(spec: &CursorMakerSpec) -> Vec<[u8; 4]> {
    let mut clean = spec.sanitized();
    clean.mode = CursorMakerMode::ShapeBuilder;
    clean.animation = CursorMakerAnimation::None;
    clean.outline = false;
    clean.glow_enabled = false;

    let (w, _h, rgba) = render_frame_rgba(&clean, 0, 1, false);
    let w = w as usize;
    let g = CURSOR_MAKER_DRAW_GRID;
    let mut out = vec![[0u8; 4]; g * g];

    for cy in 0..g {
        for cx in 0..g {
            let mut sum_a = 0u32;
            let mut sum_r = 0u32;
            let mut sum_g = 0u32;
            let mut sum_b = 0u32;
            for oy in 0..2 {
                for ox in 0..2 {
                    let sx = cx * 2 + ox;
                    let sy = cy * 2 + oy;
                    let base = (sy * w + sx) * 4;
                    let a = rgba[base + 3] as u32;
                    sum_a += a;
                    sum_r += rgba[base] as u32 * a;
                    sum_g += rgba[base + 1] as u32 * a;
                    sum_b += rgba[base + 2] as u32 * a;
                }
            }
            let avg_a = sum_a / 4;
            if avg_a >= 96 && sum_a > 0 {
                out[cy * g + cx] = [
                    (sum_r / sum_a).min(255) as u8,
                    (sum_g / sum_a).min(255) as u8,
                    (sum_b / sum_a).min(255) as u8,
                    255,
                ];
            }
        }
    }

    out
}

/// Decodes any supported image/cursor file (`.png`, `.gif`, `.cur`, `.ico`, `.ani`, `.jpg`, `.webp`)
/// and centers it cleanly into the `32x32` freehand pixel canvas while preserving aspect ratio.
pub fn import_image_bytes_to_canvas(bytes: &[u8]) -> Result<Vec<[u8; 4]>, String> {
    let asset = crate::mods::cursor_decoder::decode_cursor_asset_bytes(bytes)?;
    let frame = asset
        .frames
        .first()
        .ok_or_else(|| "Selected image contains no readable frames.".to_string())?;
    let fw = frame.width.max(1);
    let fh = frame.height.max(1);
    let src_img = RgbaImage::from_raw(fw, fh, frame.rgba.clone())
        .ok_or_else(|| "Failed to read image pixel buffer.".to_string())?;

    let g = CURSOR_MAKER_DRAW_GRID as u32;
    let scale = (g as f32 / fw as f32).min(g as f32 / fh as f32);
    let nw = ((fw as f32 * scale).round() as u32).clamp(1, g);
    let nh = ((fh as f32 * scale).round() as u32).clamp(1, g);
    let filter = if fw <= g && fh <= g {
        image::imageops::FilterType::Nearest
    } else {
        image::imageops::FilterType::Triangle
    };
    let resized = image::imageops::resize(&src_img, nw, nh, filter);

    let ox = (g - nw) / 2;
    let oy = (g - nh) / 2;
    let mut out = vec![[0u8; 4]; (g * g) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let p = resized.get_pixel(x, y).0;
            if p[3] >= 24 {
                out[((oy + y) * g + (ox + x)) as usize] = [p[0], p[1], p[2], p[3]];
            }
        }
    }

    Ok(out)
}

// =============================================================================
// Saved Custom User Designs (`maker_presets.json` in `Paths::cursors_dir()`)
// =============================================================================

fn sanitize_design_name(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect::<String>()
        .trim()
        .to_string()
}

fn write_atomic_bytes(dir: &Path, filename: &str, bytes: &[u8]) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Cannot create cursors folder: {}", e))?;
    let target = dir.join(filename);
    let seq = {
        static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    };
    let tmp = dir.join(format!(".tmp_{}_{}_{}", std::process::id(), seq, filename));
    fs::write(&tmp, bytes).map_err(|e| format!("Failed to write {}: {}", filename, e))?;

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
        return Err(format!("Failed to finalize {}: {}", filename, e));
    }
    Ok(())
}

pub fn load_saved_designs_in(dir: &Path) -> Vec<SavedCursorDesign> {
    let path = dir.join(MAKER_PRESETS_FILENAME);
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(list) = serde_json::from_str::<Vec<SavedCursorDesign>>(&text) else {
        return Vec::new();
    };
    list.into_iter()
        .filter_map(|d| {
            let name = sanitize_design_name(&d.name);
            if name.is_empty() {
                None
            } else {
                Some(SavedCursorDesign {
                    name,
                    spec: d.spec.sanitized(),
                })
            }
        })
        .take(MAX_SAVED_DESIGNS)
        .collect()
}

pub fn load_saved_designs() -> Vec<SavedCursorDesign> {
    load_saved_designs_in(&crate::config::Paths::cursors_dir())
}

pub fn save_custom_design_in(
    dir: &Path,
    name: &str,
    spec: &CursorMakerSpec,
) -> Result<Vec<SavedCursorDesign>, String> {
    let clean_name = sanitize_design_name(name);
    if clean_name.is_empty() {
        return Err("Please type a short name for your design first.".to_string());
    }
    let mut designs = load_saved_designs_in(dir);
    let entry = SavedCursorDesign {
        name: clean_name.clone(),
        spec: spec.sanitized(),
    };
    if let Some(existing) = designs
        .iter_mut()
        .find(|d| d.name.eq_ignore_ascii_case(&clean_name))
    {
        *existing = entry;
    } else {
        if designs.len() >= MAX_SAVED_DESIGNS {
            return Err(format!(
                "You can save up to {} custom cursor designs. Delete an old one first.",
                MAX_SAVED_DESIGNS
            ));
        }
        designs.push(entry);
    }

    let json = serde_json::to_vec_pretty(&designs)
        .map_err(|e| format!("Failed to serialize saved designs: {}", e))?;
    write_atomic_bytes(dir, MAKER_PRESETS_FILENAME, &json)?;
    Ok(designs)
}

pub fn save_custom_design(
    name: &str,
    spec: &CursorMakerSpec,
) -> Result<Vec<SavedCursorDesign>, String> {
    save_custom_design_in(&crate::config::Paths::cursors_dir(), name, spec)
}

pub fn delete_custom_design_in(dir: &Path, name: &str) -> Result<Vec<SavedCursorDesign>, String> {
    let clean_name = sanitize_design_name(name);
    let mut designs = load_saved_designs_in(dir);
    designs.retain(|d| !d.name.eq_ignore_ascii_case(&clean_name));
    let json = serde_json::to_vec_pretty(&designs)
        .map_err(|e| format!("Failed to serialize saved designs: {}", e))?;
    write_atomic_bytes(dir, MAKER_PRESETS_FILENAME, &json)?;
    Ok(designs)
}

pub fn delete_custom_design(name: &str) -> Result<Vec<SavedCursorDesign>, String> {
    delete_custom_design_in(&crate::config::Paths::cursors_dir(), name)
}

// =============================================================================
// Core Frame Renderer (Shape Builder + Freehand Draw + Glow + OrbitSpark)
// =============================================================================

/// Exact 2-pass bounded squared Euclidean distance transform on a `size x size` binary mask.
/// Accurate for every pixel within Euclidean distance `<= max_radius`.
fn compute_distance_to_mask(mask: &[bool], size: usize, max_radius: i32) -> Vec<f32> {
    const INF: i32 = 1_000_000;
    let r = max_radius.max(1);
    let mut horiz = vec![INF; size * size];
    for y in 0..size {
        let row = y * size;
        for x in 0..size {
            if mask[row + x] {
                horiz[row + x] = 0;
                continue;
            }
            let x_min = (x as i32 - r).max(0) as usize;
            let x_max = (x as i32 + r).min(size as i32 - 1) as usize;
            let mut best = INF;
            for kx in x_min..=x_max {
                if mask[row + kx] {
                    let dx = x as i32 - kx as i32;
                    let d2 = dx * dx;
                    if d2 < best {
                        best = d2;
                    }
                }
            }
            horiz[row + x] = best;
        }
    }

    let mut dist = vec![100.0_f32; size * size];
    for x in 0..size {
        for y in 0..size {
            let y_min = (y as i32 - r).max(0) as usize;
            let y_max = (y as i32 + r).min(size as i32 - 1) as usize;
            let mut best = INF;
            for ky in y_min..=y_max {
                let h = horiz[ky * size + x];
                if h < INF {
                    let dy = y as i32 - ky as i32;
                    let d2 = h + dy * dy;
                    if d2 < best {
                        best = d2;
                    }
                }
            }
            if best < INF {
                dist[y * size + x] = (best as f32).sqrt();
            }
        }
    }
    dist
}

fn overlay_orbit_spark(
    rgba: &mut [u8],
    size: usize,
    s: &CursorMakerSpec,
    phase: f32,
    center: f32,
    sec_rgb: [u8; 3],
    binary_alpha: bool,
) {
    let ocx = center + s.offset_x as f32;
    let ocy = center + s.offset_y as f32;
    let base_orbit_r = if s.add_outer_ring {
        (s.outer_ring_radius as f32 + 4.0).min(26.0)
    } else {
        15.0
    };
    let orbit_r = (base_orbit_r * (0.72 + 0.42 * s.anim_strength)).clamp(9.0, 27.0);
    let ang = phase * TAU;
    let sx1 = ocx + ang.cos() * orbit_r;
    let sy1 = ocy + ang.sin() * orbit_r;
    let trail_ang = ang - 0.36;
    let sx2 = ocx + trail_ang.cos() * orbit_r;
    let sy2 = ocy + trail_ang.sin() * orbit_r;

    let spark_outer = if s.glow_enabled {
        s.glow_color_rgb
    } else {
        sec_rgb
    };
    let spark_core = lerp_rgb(spark_outer, [255, 255, 255], 0.55);

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let d1 = ((px - sx1).powi(2) + (py - sy1).powi(2)).sqrt();
            let d2 = ((px - sx2).powi(2) + (py - sy2).powi(2)).sqrt();
            let base = (y * size + x) * 4;
            let mut dst = [rgba[base], rgba[base + 1], rgba[base + 2], rgba[base + 3]];

            if binary_alpha {
                if d1 <= 1.65 {
                    dst = [spark_core[0], spark_core[1], spark_core[2], 255];
                } else if d1 <= 2.9 || d2 <= 1.45 {
                    dst = [spark_outer[0], spark_outer[1], spark_outer[2], 255];
                }
            } else {
                let aura1 = (1.0 - (d1 / 4.8)).clamp(0.0, 1.0).powf(1.8) * 0.85;
                let aura2 = (1.0 - (d2 / 2.8)).clamp(0.0, 1.0).powf(1.8) * 0.55;
                let aura = aura1.max(aura2);
                if aura > 0.01 {
                    composite_over(&mut dst, spark_outer, aura);
                }
                let core1 = (2.1 - d1).clamp(0.0, 1.0);
                let core2 = (1.15 - d2).clamp(0.0, 1.0) * 0.75;
                let core = core1.max(core2);
                if core > 0.01 {
                    composite_over(&mut dst, spark_core, core);
                }
            }

            rgba[base] = dst[0];
            rgba[base + 1] = dst[1];
            rgba[base + 2] = dst[2];
            rgba[base + 3] = dst[3];
        }
    }
}

/// Renders one deterministic `64x64` RGBA frame of `spec`.
/// Center click-point is always anchored cleanly at `(32, 32)` (including the tip of `AngularArrow`,
/// `ArrowCrosshair`, and `Triangle`, matching Roblox's native `64x64` centered `ArrowCursor.png` contract).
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
    let base_rot_rad = (s.rotation_deg as f32).to_radians();
    let mut rot_rad = base_rot_rad;
    let mut extra_gap = 0.0_f32;
    let mut bob_y = 0.0_f32;
    let mut fill_rgb = s.color_rgb;
    let mut sec_rgb = s.secondary_color_rgb;
    let outline_rgb = s.effective_outline_rgb();

    match s.animation {
        CursorMakerAnimation::None => {}
        CursorMakerAnimation::Breathe => {
            scale_mult = 1.0 + wave * 0.22 * s.anim_strength;
        }
        CursorMakerAnimation::Spin => {
            rot_rad = base_rot_rad + phase * TAU;
        }
        CursorMakerAnimation::Rainbow => {
            let base_hue = rgb_to_hue_deg(s.color_rgb);
            fill_rgb = hsv_to_rgb(base_hue + phase * 360.0, 0.90, 1.0);
            sec_rgb = hsv_to_rgb(base_hue + 95.0 + phase * 360.0, 0.90, 1.0);
        }
        CursorMakerAnimation::Expand => {
            extra_gap = wave01 * 5.0 * s.anim_strength;
            if s.mode == CursorMakerMode::FreehandDraw
                || matches!(
                    s.shape,
                    CursorMakerShape::Dot
                        | CursorMakerShape::AngularArrow
                        | CursorMakerShape::Triangle
                )
            {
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
            sec_rgb = lerp_rgb(s.secondary_color_rgb, flash_target, blend);
        }
        CursorMakerAnimation::ColorWave => {
            fill_rgb = lerp_rgb(s.color_rgb, s.secondary_color_rgb, wave01);
            sec_rgb = lerp_rgb(s.secondary_color_rgb, s.color_rgb, wave01);
        }
        CursorMakerAnimation::OrbitSpark => {}
        CursorMakerAnimation::HoverBob => {
            bob_y = wave * 3.0 * s.anim_strength;
        }
    }

    let center = (size as f32) * 0.5; // 32.0
    let cos_r = rot_rad.cos();
    let sin_r = rot_rad.sin();
    let outline_w = if s.outline {
        s.outline_thickness as f32
    } else {
        0.0
    };
    let glow_r = if s.glow_enabled {
        s.glow_size as f32
    } else {
        0.0
    };
    let gif_glow_rim = (1.0 + (glow_r - 2.0) * 0.28).clamp(1.1, 3.3);

    // -------------------------------------------------------------------------
    // MODE B: Freehand 32x32 Pixel-Art Draw Canvas (2x crisp upscale to 64x64)
    // -------------------------------------------------------------------------
    if s.mode == CursorMakerMode::FreehandDraw {
        let canvas = decode_canvas_pixels(&s.canvas_rle);
        let inv_sc = 1.0 / scale_mult.max(0.2);
        let g_i = CURSOR_MAKER_DRAW_GRID as i32;
        let half_g = (CURSOR_MAKER_DRAW_GRID as f32) * 0.5;

        let mut base_px = vec![[0u8; 4]; size * size];
        let mut opaque_mask = vec![false; size * size];

        for y in 0..size {
            for x in 0..size {
                let gx = (x as f32 + 0.5) - (center + s.offset_x as f32);
                let gy = (y as f32 + 0.5) - (center + s.offset_y as f32 + bob_y);
                let lx = (gx * cos_r + gy * sin_r) * inv_sc;
                let ly = (-gx * sin_r + gy * cos_r) * inv_sc;

                let sx = (lx * 0.5 + half_g).floor() as i32;
                let sy = (ly * 0.5 + half_g).floor() as i32;
                if sx >= 0 && sx < g_i && sy >= 0 && sy < g_i {
                    let mut p = canvas[(sy as usize) * CURSOR_MAKER_DRAW_GRID + (sx as usize)];
                    if p[3] > 0 {
                        let rgb = [p[0], p[1], p[2]];
                        let mod_rgb = match s.animation {
                            CursorMakerAnimation::Rainbow => {
                                let (h, sat, val) = rgb_to_hsv(rgb);
                                let eff_s = if sat < 0.15 { 0.72 } else { sat };
                                let eff_v = if val < 0.15 { 0.25 } else { val };
                                hsv_to_rgb(h + phase * 360.0, eff_s, eff_v)
                            }
                            CursorMakerAnimation::ColorWave => {
                                lerp_rgb(rgb, s.secondary_color_rgb, wave01 * 0.80)
                            }
                            CursorMakerAnimation::Blink => {
                                let target = if luma_u8(rgb) > 215 {
                                    [80, 235, 255]
                                } else {
                                    [255, 255, 255]
                                };
                                lerp_rgb(rgb, target, (wave01 * s.anim_strength).clamp(0.0, 1.0) * 0.85)
                            }
                            _ => rgb,
                        };
                        p[0] = mod_rgb[0];
                        p[1] = mod_rgb[1];
                        p[2] = mod_rgb[2];
                        if binary_alpha {
                            if p[3] >= 128 {
                                p[3] = 255;
                            } else {
                                p = [0, 0, 0, 0];
                            }
                        }
                        if p[3] > 0 {
                            base_px[y * size + x] = p;
                            if p[3] >= 128 {
                                opaque_mask[y * size + x] = true;
                            }
                        }
                    }
                }
            }
        }

        let need_dist = s.outline || s.glow_enabled;
        let dist = if need_dist {
            let max_r = (outline_w + glow_r + 2.0).ceil() as i32;
            compute_distance_to_mask(&opaque_mask, size, max_r)
        } else {
            Vec::new()
        };

        let freehand_outline_rgb = s.outline_rgb;
        let mut rgba = vec![0u8; size * size * 4];
        for idx in 0..(size * size) {
            let mut dst = [0u8; 4];
            let art = base_px[idx];
            if need_dist && art[3] < 255 {
                let d = dist[idx];
                let d_glow = d - outline_w;
                if binary_alpha {
                    if s.outline && d <= outline_w + 0.35 {
                        dst = [
                            freehand_outline_rgb[0],
                            freehand_outline_rgb[1],
                            freehand_outline_rgb[2],
                            255,
                        ];
                    } else if s.glow_enabled && d_glow > 0.25 && d_glow <= gif_glow_rim {
                        dst = [
                            s.glow_color_rgb[0],
                            s.glow_color_rgb[1],
                            s.glow_color_rgb[2],
                            255,
                        ];
                    }
                } else {
                    if s.glow_enabled && d_glow < glow_r {
                        let ga = (1.0 - (d_glow.max(0.0) / glow_r)).clamp(0.0, 1.0).powf(1.8)
                            * 0.72;
                        composite_over(&mut dst, s.glow_color_rgb, ga);
                    }
                    if s.outline && d <= outline_w + 0.5 {
                        let oa = (outline_w + 0.5 - d).clamp(0.0, 1.0);
                        composite_over(&mut dst, freehand_outline_rgb, oa);
                    }
                }
            }
            if art[3] > 0 {
                if binary_alpha {
                    dst = [art[0], art[1], art[2], 255];
                } else {
                    composite_over(&mut dst, [art[0], art[1], art[2]], art[3] as f32 / 255.0);
                }
            }
            let base = idx * 4;
            rgba[base] = dst[0];
            rgba[base + 1] = dst[1];
            rgba[base + 2] = dst[2];
            rgba[base + 3] = dst[3];
        }

        if s.animation == CursorMakerAnimation::OrbitSpark {
            overlay_orbit_spark(&mut rgba, size, &s, phase, center, sec_rgb, binary_alpha);
        }

        return (CURSOR_MAKER_CANVAS_SIZE, CURSOR_MAKER_CANVAS_SIZE, rgba);
    }

    // -------------------------------------------------------------------------
    // MODE A: Supercharged Composable Vector/SDF Shape Builder
    // -------------------------------------------------------------------------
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

    // Sleek modern triangular esports pointer, exact sharp tip anchored at (0, 0)
    let tri_verts: [(f32, f32); 3] = [
        (0.0, 0.0),
        (3.0 * arrow_sc, 17.5 * arrow_sc),
        (14.0 * arrow_sc, 11.0 * arrow_sc),
    ];

    // Diamond vertices centered on (0, 0)
    let diamond_r = ring_r.clamp(4.0, 24.0);
    let diamond_verts: [(f32, f32); 4] = [
        (0.0, -diamond_r),
        (diamond_r, 0.0),
        (0.0, diamond_r),
        (-diamond_r, 0.0),
    ];

    // Crisp 4-point sparkle star centered on (0, 0)
    let star_outer = (ring_r * 1.15).clamp(5.0, 24.0);
    let star_inner = (star_outer * 0.30).max(1.8);
    let star_verts: [(f32, f32); 8] = [
        (0.0, -star_outer),
        (star_inner, -star_inner),
        (star_outer, 0.0),
        (star_inner, star_inner),
        (0.0, star_outer),
        (-star_inner, star_inner),
        (-star_outer, 0.0),
        (-star_inner, -star_inner),
    ];

    // Heart scale & vertical center alignment
    let heart_scale = (ring_r * 1.75).clamp(7.0, 38.0);

    // Chevron (^) tactical geometry
    let chev_apex_y = (gap * 0.35).clamp(0.0, 10.0);
    let chev_wing = (arm_len * 0.85).clamp(3.0, 19.0);
    let chev_h_diag = half_thick * SQRT_2;
    let chev_h_perp = half_thick * FRAC_1_SQRT_2;
    let chev_sharp_verts: [(f32, f32); 6] = [
        (0.0, chev_apex_y - chev_h_diag),
        (chev_wing + chev_h_perp, chev_apex_y + chev_wing - chev_h_perp),
        (chev_wing - chev_h_perp, chev_apex_y + chev_wing + chev_h_perp),
        (0.0, chev_apex_y + chev_h_diag),
        (-chev_wing + chev_h_perp, chev_apex_y + chev_wing + chev_h_perp),
        (-chev_wing - chev_h_perp, chev_apex_y + chev_wing - chev_h_perp),
    ];

    // Optional Outer Ring parameters
    let outer_ring_r = ((s.outer_ring_radius as f32) * scale_mult + extra_gap * 0.5).clamp(5.0, 27.0);
    let outer_ring_ht = ((s.outer_ring_thickness as f32) * 0.5 * scale_mult).max(0.5);

    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let gx = (x as f32 + 0.5) - (center + s.offset_x as f32);
            let gy = (y as f32 + 0.5) - (center + s.offset_y as f32 + bob_y);
            // Inverse rotate coordinates into shape-local frame
            let lx = gx * cos_r + gy * sin_r;
            let ly = -gx * sin_r + gy * cos_r;

            let mut d_shape = 100.0_f32;

            match s.shape {
                CursorMakerShape::Crosshair => {
                    if s.rounded_caps {
                        d_shape = d_shape
                            .min(sd_segment(lx, ly, gap, 0.0, gap + arm_len, 0.0) - half_thick);
                        d_shape = d_shape
                            .min(sd_segment(lx, ly, -gap, 0.0, -(gap + arm_len), 0.0) - half_thick);
                        d_shape = d_shape
                            .min(sd_segment(lx, ly, 0.0, gap, 0.0, gap + arm_len) - half_thick);
                        if !s.t_shape {
                            d_shape = d_shape.min(
                                sd_segment(lx, ly, 0.0, -gap, 0.0, -(gap + arm_len)) - half_thick,
                            );
                        }
                    } else {
                        let mid = gap + arm_len * 0.5;
                        let half_l = arm_len * 0.5;
                        d_shape = d_shape.min(sd_box(lx, ly, mid, 0.0, half_l, half_thick));
                        d_shape = d_shape.min(sd_box(lx, ly, -mid, 0.0, half_l, half_thick));
                        d_shape = d_shape.min(sd_box(lx, ly, 0.0, mid, half_thick, half_l));
                        if !s.t_shape {
                            d_shape = d_shape.min(sd_box(lx, ly, 0.0, -mid, half_thick, half_l));
                        }
                    }
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d_shape = d_shape.min(dd);
                    }
                }
                CursorMakerShape::XCross => {
                    let dx = (lx - ly) * FRAC_1_SQRT_2;
                    let dy = (lx + ly) * FRAC_1_SQRT_2;
                    if s.rounded_caps {
                        d_shape = d_shape
                            .min(sd_segment(dx, dy, gap, 0.0, gap + arm_len, 0.0) - half_thick);
                        d_shape = d_shape
                            .min(sd_segment(dx, dy, -gap, 0.0, -(gap + arm_len), 0.0) - half_thick);
                        d_shape = d_shape
                            .min(sd_segment(dx, dy, 0.0, gap, 0.0, gap + arm_len) - half_thick);
                        d_shape = d_shape
                            .min(sd_segment(dx, dy, 0.0, -gap, 0.0, -(gap + arm_len)) - half_thick);
                    } else {
                        let mid = gap + arm_len * 0.5;
                        let half_l = arm_len * 0.5;
                        d_shape = d_shape.min(sd_box(dx, dy, mid, 0.0, half_l, half_thick));
                        d_shape = d_shape.min(sd_box(dx, dy, -mid, 0.0, half_l, half_thick));
                        d_shape = d_shape.min(sd_box(dx, dy, 0.0, mid, half_thick, half_l));
                        d_shape = d_shape.min(sd_box(dx, dy, 0.0, -mid, half_thick, half_l));
                    }
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d_shape = d_shape.min(dd);
                    }
                }
                CursorMakerShape::Dot => {
                    let r = ((s.dot_size as f32) * 1.15 * scale_mult).max(1.2);
                    d_shape = (gx * gx + gy * gy).sqrt() - r;
                }
                CursorMakerShape::Ring => {
                    let dist = (lx * lx + ly * ly).sqrt();
                    d_shape = (dist - ring_r).abs() - half_thick;
                    // Add 4 subtle cardinal tick marks when Spin is active so rotation is clearly visible!
                    if s.animation == CursorMakerAnimation::Spin {
                        let tick_mid = ring_r + half_thick + 2.0;
                        let tick_h = (half_thick * 0.85).max(0.75);
                        d_shape = d_shape.min(sd_box(lx, ly, tick_mid, 0.0, 2.0, tick_h));
                        d_shape = d_shape.min(sd_box(lx, ly, -tick_mid, 0.0, 2.0, tick_h));
                        d_shape = d_shape.min(sd_box(lx, ly, 0.0, tick_mid, tick_h, 2.0));
                        d_shape = d_shape.min(sd_box(lx, ly, 0.0, -tick_mid, tick_h, 2.0));
                    }
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d_shape = d_shape.min(dd);
                    }
                }
                CursorMakerShape::AngularArrow => {
                    d_shape = sd_poly(lx, ly, &arrow_verts);
                }
                CursorMakerShape::ArrowCrosshair => {
                    d_shape = d_shape.min(sd_poly(lx, ly, &arrow_verts));
                    let sub_len = (arm_len * 0.65).max(3.0);
                    let sub_gap = (gap + 2.0).max(3.0);
                    let thin = (half_thick * 0.75).max(0.5);
                    if s.rounded_caps {
                        d_shape = d_shape.min(
                            sd_segment(lx, ly, -sub_gap, 0.0, -(sub_gap + sub_len), 0.0) - thin,
                        );
                        d_shape = d_shape.min(
                            sd_segment(lx, ly, 0.0, -sub_gap, 0.0, -(sub_gap + sub_len)) - thin,
                        );
                    } else {
                        let mid = sub_gap + sub_len * 0.5;
                        let half_l = sub_len * 0.5;
                        d_shape = d_shape.min(sd_box(lx, ly, -mid, 0.0, half_l, thin));
                        d_shape = d_shape.min(sd_box(lx, ly, 0.0, -mid, thin, half_l));
                    }
                }
                CursorMakerShape::Diamond => {
                    let dp = sd_poly(lx, ly, &diamond_verts);
                    d_shape = if s.filled { dp } else { dp.abs() - half_thick };
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d_shape = d_shape.min(dd);
                    }
                }
                CursorMakerShape::Star => {
                    let dp = sd_poly(lx, ly, &star_verts);
                    d_shape = if s.filled { dp } else { dp.abs() - half_thick };
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d_shape = d_shape.min(dd);
                    }
                }
                CursorMakerShape::Heart => {
                    let hx = lx / heart_scale;
                    let hy = 0.56 - (ly / heart_scale);
                    let dp = sd_heart_unit(hx, hy) * heart_scale;
                    d_shape = if s.filled { dp } else { dp.abs() - half_thick };
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d_shape = d_shape.min(dd);
                    }
                }
                CursorMakerShape::Chevron => {
                    d_shape = if s.rounded_caps {
                        let left_arm =
                            sd_segment(lx, ly, 0.0, chev_apex_y, -chev_wing, chev_apex_y + chev_wing)
                                - half_thick;
                        let right_arm =
                            sd_segment(lx, ly, 0.0, chev_apex_y, chev_wing, chev_apex_y + chev_wing)
                                - half_thick;
                        left_arm.min(right_arm)
                    } else {
                        sd_poly(lx, ly, &chev_sharp_verts)
                    };
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d_shape = d_shape.min(dd);
                    }
                }
                CursorMakerShape::Brackets => {
                    let ax = lx.abs();
                    let ay = ly.abs();
                    let c = (gap + 5.0).clamp(5.0, 22.0);
                    let leg = (arm_len * 0.65).clamp(2.5, (c - 1.5).max(2.5));
                    d_shape = if s.rounded_caps {
                        let h_bar = sd_segment(ax, ay, c - leg, c, c, c) - half_thick;
                        let v_bar = sd_segment(ax, ay, c, c - leg, c, c) - half_thick;
                        h_bar.min(v_bar)
                    } else {
                        let h_mid = (c - leg + c + half_thick) * 0.5;
                        let h_half = (leg + half_thick) * 0.5;
                        sd_box(ax, ay, h_mid, c, h_half, half_thick)
                            .min(sd_box(ax, ay, c, h_mid, half_thick, h_half))
                    };
                    if s.show_center_dot {
                        let dd = (gx * gx + gy * gy).sqrt() - dot_r;
                        d_shape = d_shape.min(dd);
                    }
                }
                CursorMakerShape::Triangle => {
                    let dp = sd_poly(lx, ly, &tri_verts);
                    d_shape = if s.filled { dp } else { dp.abs() - half_thick };
                }
            }

            let d_outer_ring = if s.add_outer_ring {
                let dist_o = (lx * lx + ly * ly).sqrt();
                let mut dr = (dist_o - outer_ring_r).abs() - outer_ring_ht;
                if s.shape == CursorMakerShape::Dot && s.animation == CursorMakerAnimation::Spin {
                    let tm = outer_ring_r + outer_ring_ht + 1.5;
                    dr = dr
                        .min(sd_box(lx, ly, tm, 0.0, 1.8, 0.9))
                        .min(sd_box(lx, ly, -tm, 0.0, 1.8, 0.9));
                }
                dr
            } else {
                100.0_f32
            };

            let d = d_shape.min(d_outer_ring);
            let px_fill_rgb = if s.add_outer_ring
                && s.outer_ring_use_secondary
                && d_outer_ring < d_shape
            {
                sec_rgb
            } else if s.use_gradient {
                let grad_t = ((gx + gy) / 36.0 + 0.5).clamp(0.0, 1.0);
                lerp_rgb(fill_rgb, sec_rgb, grad_t)
            } else {
                fill_rgb
            };

            let mut dst = [0u8; 4];
            if binary_alpha {
                if d <= 0.15 {
                    dst = [px_fill_rgb[0], px_fill_rgb[1], px_fill_rgb[2], 255];
                } else if s.outline && d <= outline_w + 0.25 {
                    dst = [outline_rgb[0], outline_rgb[1], outline_rgb[2], 255];
                } else if s.glow_enabled {
                    let d_glow = d - outline_w;
                    if d_glow > 0.25 && d_glow <= gif_glow_rim {
                        dst = [
                            s.glow_color_rgb[0],
                            s.glow_color_rgb[1],
                            s.glow_color_rgb[2],
                            255,
                        ];
                    }
                }
            } else {
                // 1. Optional smooth radial neon glow halo underneath
                if s.glow_enabled {
                    let d_glow = d - outline_w;
                    if d_glow < glow_r {
                        let ga = (1.0 - (d_glow.max(0.0) / glow_r)).clamp(0.0, 1.0).powf(1.8)
                            * 0.72;
                        composite_over(&mut dst, s.glow_color_rgb, ga);
                    }
                }

                // 2. Crisp anti-aliased outline + fill composited over glow
                let fill_cov = (0.5 - d).clamp(0.0, 1.0);
                if s.outline {
                    let outer_cov = (outline_w + 0.5 - d).clamp(0.0, 1.0);
                    if outer_cov > 0.001 {
                        let rgb = lerp_rgb(outline_rgb, px_fill_rgb, fill_cov);
                        composite_over(&mut dst, rgb, outer_cov);
                    }
                } else if fill_cov > 0.001 {
                    composite_over(&mut dst, px_fill_rgb, fill_cov);
                }
            }

            let base = (y * size + x) * 4;
            rgba[base] = dst[0];
            rgba[base + 1] = dst[1];
            rgba[base + 2] = dst[2];
            rgba[base + 3] = dst[3];
        }
    }

    if s.animation == CursorMakerAnimation::OrbitSpark {
        overlay_orbit_spark(&mut rgba, size, &s, phase, center, sec_rgb, binary_alpha);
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
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let safe_tag = if safe_tag.is_empty() {
        "custom".to_string()
    } else {
        safe_tag
    };

    let dir = crate::config::Paths::cursors_dir();
    let rel_name = format!("maker_{}.{}", safe_tag, ext);
    write_atomic_bytes(&dir, &rel_name, &bytes)?;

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
        assert_eq!(CursorMakerShape::ALL.len(), 12);
        for shape in CursorMakerShape::ALL {
            for filled in [false, true] {
                if filled && !shape.uses_filled_toggle() {
                    continue;
                }
                let mut spec = CursorMakerSpec::default();
                spec.shape = shape;
                spec.filled = filled;
                let (w, h, rgba) = render_frame_rgba(&spec, 0, 1, false);
                assert_eq!((w, h), (64, 64));
                let visible = rgba.chunks_exact(4).filter(|p| p[3] > 20).count();
                assert!(
                    visible >= 8,
                    "Shape {:?} (filled={}) rendered too few visible pixels ({})",
                    shape,
                    filled,
                    visible
                );
            }
        }
    }

    #[test]
    fn test_all_animations_encode_valid_multiframe_gif_decodable_by_cursor_decoder() {
        assert_eq!(CursorMakerAnimation::ALL.len(), 9);
        for anim in CursorMakerAnimation::ALL
            .into_iter()
            .filter(|a| *a != CursorMakerAnimation::None)
        {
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

    #[test]
    fn test_legacy_spec_json_deserializes_with_safe_defaults() {
        let legacy_json = r#"{
            "shape": "Crosshair",
            "arm_length": 9,
            "thickness": 2,
            "center_gap": 4,
            "ring_radius": 10,
            "arrow_scale": 100,
            "show_center_dot": true,
            "dot_size": 2,
            "t_shape": false,
            "outline": true,
            "outline_thickness": 1,
            "color_rgb": [0, 230, 255],
            "outline_rgb": [12, 16, 22],
            "animation": "None",
            "anim_speed": 1.0,
            "anim_strength": 0.7
        }"#;
        let parsed: CursorMakerSpec =
            serde_json::from_str(legacy_json).expect("Legacy JSON must deserialize cleanly");
        assert_eq!(parsed.mode, CursorMakerMode::ShapeBuilder);
        assert_eq!(parsed.rotation_deg, 0);
        assert_eq!(parsed.offset_x, 0);
        assert_eq!(parsed.offset_y, 0);
        assert!(!parsed.filled);
        assert!(!parsed.rounded_caps);
        assert!(!parsed.use_gradient);
        assert!(!parsed.add_outer_ring);
        assert!(!parsed.glow_enabled);
        assert!(parsed.canvas_rle.is_empty());
    }

    #[test]
    fn test_canvas_rle_draw_symmetry_flood_fill_transforms_and_stamp() {
        let empty = vec![[0u8; 4]; CURSOR_MAKER_DRAW_GRID * CURSOR_MAKER_DRAW_GRID];
        assert_eq!(encode_canvas_pixels(&empty), "");
        assert_eq!(decode_canvas_pixels(""), empty);
        assert_eq!(decode_canvas_pixels("corrupt,xyz*abc,t-5").len(), 1024);

        // Symmetry 0: single pixel
        let mut px = empty.clone();
        let cyan = [0, 230, 255, 255];
        draw_line_on_canvas(&mut px, 4, 5, 4, 5, 1, cyan, 0);
        assert_eq!(px[5 * 32 + 4], cyan);
        assert_eq!(px[5 * 32 + 27], [0, 0, 0, 0]);

        // Symmetry 1: left-right mirror
        let mut px_lr = empty.clone();
        draw_line_on_canvas(&mut px_lr, 4, 5, 6, 5, 1, cyan, 1);
        assert_eq!(px_lr[5 * 32 + 4], cyan);
        assert_eq!(px_lr[5 * 32 + 27], cyan);
        assert_eq!(px_lr[26 * 32 + 4], [0, 0, 0, 0]);

        // Symmetry 2: 4-way mirror
        let mut px_4 = empty.clone();
        draw_line_on_canvas(&mut px_4, 4, 5, 4, 5, 1, cyan, 2);
        assert_eq!(px_4[5 * 32 + 4], cyan);
        assert_eq!(px_4[5 * 32 + 27], cyan);
        assert_eq!(px_4[26 * 32 + 4], cyan);
        assert_eq!(px_4[26 * 32 + 27], cyan);

        // RLE exact round-trip including semi-transparent pixel
        px_4[10 * 32 + 10] = [255, 95, 220, 128];
        let encoded = encode_canvas_pixels(&px_4);
        assert!(!encoded.is_empty());
        assert_eq!(decode_canvas_pixels(&encoded), px_4);

        // Flood fill enclosed 6x6 box
        let mut box_px = empty.clone();
        let white = [255, 255, 255, 255];
        let pink = [255, 110, 210, 255];
        draw_line_on_canvas(&mut box_px, 10, 10, 15, 10, 1, white, 0);
        draw_line_on_canvas(&mut box_px, 10, 15, 15, 15, 1, white, 0);
        draw_line_on_canvas(&mut box_px, 10, 10, 10, 15, 1, white, 0);
        draw_line_on_canvas(&mut box_px, 15, 10, 15, 15, 1, white, 0);
        flood_fill_canvas(&mut box_px, 12, 12, pink);
        assert_eq!(box_px[12 * 32 + 12], pink);
        assert_eq!(box_px[14 * 32 + 14], pink);
        assert_eq!(box_px[9 * 32 + 9], [0, 0, 0, 0], "Fill must stay inside boundary");

        // Transforms (FlipH, FlipV, Rotate90Cw, Nudge, Clear)
        let mut tr = empty.clone();
        tr[2 * 32 + 3] = cyan;
        transform_canvas(&mut tr, CanvasTransform::FlipHorizontal);
        assert_eq!(tr[2 * 32 + 28], cyan);
        transform_canvas(&mut tr, CanvasTransform::FlipVertical);
        assert_eq!(tr[29 * 32 + 28], cyan);
        transform_canvas(&mut tr, CanvasTransform::Rotate90Cw);
        assert_eq!(tr[28 * 32 + 2], cyan);
        transform_canvas(&mut tr, CanvasTransform::NudgeRight);
        assert_eq!(tr[28 * 32 + 3], cyan);
        transform_canvas(&mut tr, CanvasTransform::NudgeUp);
        assert_eq!(tr[27 * 32 + 3], cyan);
        transform_canvas(&mut tr, CanvasTransform::Clear);
        assert_eq!(tr, empty);

        // Stamp shape to canvas + import PNG bytes to canvas
        let heart_spec = CursorMakerSpec::preset_pastel_heart();
        let stamped = stamp_shape_to_canvas(&heart_spec);
        assert_eq!(stamped.len(), 1024);
        let stamped_visible = stamped.iter().filter(|p| p[3] > 0).count();
        assert!(stamped_visible >= 16, "Stamped heart must produce visible 32x32 pixels");

        let png_bytes = encode_static_png(&heart_spec).expect("Heart PNG must encode");
        let imported = import_image_bytes_to_canvas(&png_bytes).expect("PNG must import cleanly");
        assert_eq!(imported.len(), 1024);
        assert!(imported.iter().filter(|p| p[3] > 0).count() >= 16);
    }

    #[test]
    fn test_freehand_mode_png_and_gif_export_with_outline_glow_and_animations() {
        let mut pixels = vec![[0u8; 4]; 1024];
        draw_line_on_canvas(&mut pixels, 10, 16, 21, 16, 2, [0, 235, 255, 255], 0);
        draw_line_on_canvas(&mut pixels, 16, 10, 16, 21, 2, [255, 110, 210, 255], 0);
        let rle = encode_canvas_pixels(&pixels);

        let mut base = CursorMakerSpec::default();
        base.mode = CursorMakerMode::FreehandDraw;
        base.canvas_rle = rle;
        base.outline = true;
        base.outline_thickness = 2;
        base.glow_enabled = true;
        base.glow_size = 5;

        let png1 = encode_static_png(&base).expect("Freehand PNG must encode");
        let png2 = encode_static_png(&base).expect("Freehand PNG must be deterministic");
        assert_eq!(png1, png2);

        for anim in [
            CursorMakerAnimation::Spin,
            CursorMakerAnimation::Rainbow,
            CursorMakerAnimation::OrbitSpark,
            CursorMakerAnimation::HoverBob,
            CursorMakerAnimation::ColorWave,
        ] {
            let mut s = base.clone();
            s.animation = anim;
            let gif1 = encode_animated_gif(&s).expect("Freehand GIF must encode");
            let gif2 = encode_animated_gif(&s).expect("Freehand GIF must be deterministic");
            assert_eq!(gif1, gif2);
            let decoded = crate::mods::cursor_decoder::decode_cursor_asset_bytes(&gif1)
                .expect("Freehand animated GIF must decode in cursor_decoder");
            assert!(decoded.is_animated);
            assert_eq!(decoded.frames.len(), CURSOR_MAKER_ANIM_FRAMES);
            assert!(
                decoded.frames.iter().skip(1).any(|f| f.rgba != decoded.frames[0].rgba),
                "Freehand animation {:?} must visibly animate",
                anim
            );
        }
    }

    #[test]
    fn test_new_presets_randomizer_and_saved_designs_roundtrip() {
        for preset in [
            CursorMakerSpec::preset_neon_diamond_halo(),
            CursorMakerSpec::preset_glowing_star(),
            CursorMakerSpec::preset_tactical_brackets(),
            CursorMakerSpec::preset_pastel_heart(),
            CursorMakerSpec::randomized(42),
            CursorMakerSpec::randomized(1337),
        ] {
            let (_ext, bytes) = encode_cursor_bytes(&preset).expect("Preset must encode");
            let decoded = crate::mods::cursor_decoder::decode_cursor_asset_bytes(&bytes)
                .expect("Preset output must decode cleanly");
            assert!(!decoded.frames.is_empty());
        }
        assert_eq!(CursorMakerSpec::randomized(777), CursorMakerSpec::randomized(777));

        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_test_saved_cursor_designs_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).unwrap();

        assert!(load_saved_designs_in(&temp_dir).is_empty());
        assert!(save_custom_design_in(&temp_dir, "   ", &CursorMakerSpec::default()).is_err());

        let d1 = CursorMakerSpec::preset_neon_diamond_halo();
        let d2 = CursorMakerSpec::preset_pastel_heart();
        let list = save_custom_design_in(&temp_dir, "My Neon", &d1).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "My Neon");

        // Overwrite case-insensitively
        let list2 = save_custom_design_in(&temp_dir, "my neon", &d2).unwrap();
        assert_eq!(list2.len(), 1);
        assert_eq!(list2[0].spec, d2.sanitized());

        let list3 = save_custom_design_in(&temp_dir, "Second One", &d1).unwrap();
        assert_eq!(list3.len(), 2);
        assert_eq!(load_saved_designs_in(&temp_dir).len(), 2);

        let after_del = delete_custom_design_in(&temp_dir, "MY NEON").unwrap();
        assert_eq!(after_del.len(), 1);
        assert_eq!(after_del[0].name, "Second One");

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
