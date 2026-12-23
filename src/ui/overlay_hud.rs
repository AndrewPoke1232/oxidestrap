use std::collections::HashMap;
use std::time::{Duration, Instant};
use eframe::egui;

pub const OVERLAY_WINDOW_TITLE: &str = "OxideStrap Notification HUD";
pub const OVERLAY_WINDOW_CLASS: &str = "OxideStrapEguiHudOverlayWnd";
pub const OVERLAY_WIDTH: f32 = 432.0;
pub const OVERLAY_HEIGHT: f32 = 128.0;
const OVERLAY_MARGIN_X: f32 = 18.0;
const OVERLAY_MARGIN_Y: f32 = 18.0;

const FADE_IN_SECS: f32 = 0.14;
const HOLD_SECS: f32 = 4.35;
const FADE_OUT_SECS: f32 = 0.36;
const CLICK_FADE_OUT_SECS: f32 = 0.22;
const MAX_WINDOW_ALPHA: u8 = 255;

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayOptions {
    pub duration_secs: f32,
    pub position: crate::config::OverlayPosition,
    pub ui_theme: crate::config::UiTheme,
    pub custom_theme: Option<crate::config::CustomTheme>,
    pub theme_ambient_effects: bool,
    pub high_ping_alert_threshold_ms: u32,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        Self {
            duration_secs: HOLD_SECS,
            position: crate::config::OverlayPosition::TopRight,
            ui_theme: crate::config::UiTheme::OxideMidnight,
            custom_theme: None,
            theme_ambient_effects: true,
            high_ping_alert_threshold_ms: 150,
        }
    }
}

pub fn is_high_ping_alert(ping_ms: Option<u32>, high_ping_alert_threshold_ms: u32) -> bool {
    high_ping_alert_threshold_ms > 0
        && ping_ms.map_or(false, |ms| ms > high_ping_alert_threshold_ms)
}

#[derive(Debug, Clone)]
pub struct OverlayLifecycle {
    hold_duration_secs: f32,
    active_elapsed_secs: f32,
    dismiss_fade: Option<(u8, f32)>,
}

impl OverlayLifecycle {
    pub fn new(hold_duration_secs: f32) -> Self {
        Self {
            hold_duration_secs: hold_duration_secs.clamp(1.5, 15.0),
            active_elapsed_secs: 0.0,
            dismiss_fade: None,
        }
    }

    pub fn is_dismissing(&self) -> bool {
        self.dismiss_fade.is_some()
    }

    pub fn current_alpha(&self) -> u8 {
        if let Some((start_a, d_el)) = self.dismiss_fade {
            let t = (d_el / CLICK_FADE_OUT_SECS).clamp(0.0, 1.0);
            let rem = (1.0 - t).powi(3);
            return ((start_a as f32) * rem).round().clamp(0.0, 255.0) as u8;
        }
        Self::alpha_for_active_elapsed(self.active_elapsed_secs, self.hold_duration_secs)
            .unwrap_or(0)
    }

    pub fn remaining_ratio(&self) -> f32 {
        let total_visible = FADE_IN_SECS + self.hold_duration_secs;
        if self.active_elapsed_secs <= total_visible {
            1.0 - (self.active_elapsed_secs / total_visible).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn trigger_click_dismiss(&mut self) {
        if self.dismiss_fade.is_none() {
            let start_alpha = self.current_alpha().max(28);
            self.dismiss_fade = Some((start_alpha, 0.0));
        }
    }

    /// Advances the overlay animation timeline by `dt_secs` and returns `(alpha, remaining_ratio)`.
    /// Hovering pauses countdown during the hold window; clicking eases alpha out smoothly to zero.
    pub fn step(&mut self, dt_secs: f32, is_hovered: bool) -> Option<(u8, f32)> {
        let dt = dt_secs.max(0.0);
        if let Some((start_a, ref mut d_el)) = self.dismiss_fade {
            *d_el += dt;
            if *d_el >= CLICK_FADE_OUT_SECS {
                return None;
            }
            let t = (*d_el / CLICK_FADE_OUT_SECS).clamp(0.0, 1.0);
            let rem = (1.0 - t).powi(3);
            let alpha = ((start_a as f32) * rem).round().clamp(0.0, 255.0) as u8;
            return Some((alpha, self.remaining_ratio()));
        }

        if self.active_elapsed_secs < FADE_IN_SECS {
            self.active_elapsed_secs += dt;
        } else if self.active_elapsed_secs < FADE_IN_SECS + self.hold_duration_secs {
            if !is_hovered {
                self.active_elapsed_secs =
                    (self.active_elapsed_secs + dt).min(FADE_IN_SECS + self.hold_duration_secs);
            }
        } else {
            self.active_elapsed_secs += dt;
        }

        let alpha =
            Self::alpha_for_active_elapsed(self.active_elapsed_secs, self.hold_duration_secs)?;
        Some((alpha, self.remaining_ratio()))
    }

    fn alpha_for_active_elapsed(elapsed_secs: f32, hold_secs: f32) -> Option<u8> {
        let total_secs = FADE_IN_SECS + hold_secs + FADE_OUT_SECS;
        if elapsed_secs >= total_secs {
            return None;
        }
        if elapsed_secs < FADE_IN_SECS {
            let t = (elapsed_secs / FADE_IN_SECS).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - t).powi(3);
            let alpha = (28.0 + (MAX_WINDOW_ALPHA as f32 - 28.0) * eased)
                .round()
                .clamp(1.0, MAX_WINDOW_ALPHA as f32) as u8;
            Some(alpha)
        } else if elapsed_secs < FADE_IN_SECS + hold_secs {
            Some(MAX_WINDOW_ALPHA)
        } else {
            let fade_elapsed = elapsed_secs - (FADE_IN_SECS + hold_secs);
            let t = (fade_elapsed / FADE_OUT_SECS).clamp(0.0, 1.0);
            let remaining = (1.0 - t).powi(2);
            let alpha = ((MAX_WINDOW_ALPHA as f32) * remaining)
                .round()
                .clamp(0.0, MAX_WINDOW_ALPHA as f32) as u8;
            Some(alpha)
        }
    }
}

pub fn compute_overlay_workarea_origin(
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    phys_w: i32,
    phys_h: i32,
    ppp: f32,
    position: crate::config::OverlayPosition,
) -> (i32, i32) {
    let mx = (OVERLAY_MARGIN_X * ppp).round() as i32;
    let my = (OVERLAY_MARGIN_Y * ppp).round() as i32;
    let min_x = work_left + mx;
    let max_x = (work_right - phys_w - mx).max(min_x);
    let min_y = work_top + my;
    let max_y = (work_bottom - phys_h - my).max(min_y);

    match position {
        crate::config::OverlayPosition::TopRight => (max_x, min_y),
        crate::config::OverlayPosition::TopLeft => (min_x, min_y),
        crate::config::OverlayPosition::BottomRight => (max_x, max_y),
        crate::config::OverlayPosition::BottomLeft => (min_x, max_y),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayBannerKind {
    ServerConnected,
    UpdateAvailable,
    Generic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedOverlayBanner {
    pub kind: OverlayBannerKind,
    pub badge_text: &'static str,
    pub headline: String,
    pub detail: String,
    pub ping_ms: Option<u32>,
}

impl ParsedOverlayBanner {
    pub fn parse(title: &str, message: &str) -> Self {
        let normalized_msg = if !message.contains('\n') && message.contains(" | Server IP:") {
            message.replacen(" | Server IP:", "\nServer IP:", 1)
        } else {
            message.to_string()
        };
        let mut lines = normalized_msg
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty());
        let line1 = lines.next().unwrap_or("").to_string();
        let line2 = lines.next().unwrap_or("").to_string();

        let title_trimmed = title.trim();
        let title_lower = title_trimmed.to_ascii_lowercase();
        let is_server = title_lower.contains("connected to server")
            || line2.starts_with("Server IP:")
            || line1.starts_with("Server IP:");

        if is_server {
            let (raw_loc, raw_ip_line) = if line1.starts_with("Server IP:") && line2.is_empty() {
                ("Connected to Roblox Game Server".to_string(), line1)
            } else {
                let loc = if line1.is_empty() {
                    "Connected to Roblox Game Server".to_string()
                } else {
                    line1
                };
                (loc, line2)
            };

            let (ip_display, ping_ms) = Self::extract_ip_and_ping(&raw_ip_line);
            return Self {
                kind: OverlayBannerKind::ServerConnected,
                badge_text: "SERVER CONNECTED",
                headline: raw_loc,
                detail: ip_display,
                ping_ms,
            };
        }

        let clean_title = title_trimmed
            .strip_prefix("OxideStrap - ")
            .or_else(|| title_trimmed.strip_prefix("OxideStrap: "))
            .unwrap_or(title_trimmed)
            .trim();

        let is_update =
            title_lower.contains("update") || line1.to_ascii_lowercase().contains("update");
        let (kind, badge_text) = if is_update {
            (OverlayBannerKind::UpdateAvailable, "UPDATE AVAILABLE")
        } else {
            (OverlayBannerKind::Generic, "SYSTEM ALERT")
        };

        let (headline, detail) = if !line1.is_empty() && !line2.is_empty() {
            (line1, line2)
        } else if !line1.is_empty() {
            let head = if clean_title.is_empty() || clean_title.eq_ignore_ascii_case("OxideStrap") {
                "OxideStrap Notification".to_string()
            } else {
                clean_title.to_string()
            };
            (head, line1)
        } else {
            let head = if clean_title.is_empty() {
                "OxideStrap Notification".to_string()
            } else {
                clean_title.to_string()
            };
            (head, String::new())
        };

        Self {
            kind,
            badge_text,
            headline,
            detail,
            ping_ms: None,
        }
    }

    fn extract_ip_and_ping(raw_ip_line: &str) -> (String, Option<u32>) {
        let trimmed = raw_ip_line.trim();
        if trimmed.is_empty() {
            return ("Unavailable".to_string(), None);
        }

        let without_prefix = trimmed
            .strip_prefix("Server IP:")
            .map(str::trim)
            .unwrap_or(trimmed);

        if let Some(before_ms) = without_prefix.strip_suffix(" ms)") {
            if let Some(open_idx) = before_ms.rfind('(') {
                let candidate_num = before_ms[open_idx + 1..].trim();
                if !candidate_num.is_empty() && candidate_num.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(ms) = candidate_num.parse::<u32>() {
                        let ip_only = before_ms[..open_idx].trim();
                        let final_ip = if ip_only.is_empty() {
                            "Unavailable".to_string()
                        } else {
                            ip_only.to_string()
                        };
                        return (final_ip, Some(ms));
                    }
                }
            }
        }

        if let Some((left_ip, right_ping)) = without_prefix.rsplit_once('|') {
            let ping_trimmed = right_ping.trim();
            if ping_trimmed.len() >= 5 && ping_trimmed[..5].eq_ignore_ascii_case("ping:") {
                let after_ping = ping_trimmed[5..].trim();
                let ms_part = if after_ping.len() >= 2
                    && after_ping[after_ping.len() - 2..].eq_ignore_ascii_case("ms")
                {
                    after_ping[..after_ping.len() - 2].trim()
                } else {
                    ""
                };
                if !ms_part.is_empty() && ms_part.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(ms) = ms_part.parse::<u32>() {
                        let ip_only = left_ip.trim();
                        let final_ip = if ip_only.is_empty() {
                            "Unavailable".to_string()
                        } else {
                            ip_only.to_string()
                        };
                        return (final_ip, Some(ms));
                    }
                }
            }
        }

        (without_prefix.to_string(), None)
    }
}

fn truncate_single_line(text: &str, max_chars: usize) -> String {
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = text.chars().take(keep).collect();
    out.push_str("...");
    out
}

#[allow(dead_code)]
pub fn compute_overlay_alpha(elapsed_secs: f32) -> Option<u8> {
    let total_secs = FADE_IN_SECS + HOLD_SECS + FADE_OUT_SECS;
    if elapsed_secs >= total_secs {
        return None;
    }
    if elapsed_secs < FADE_IN_SECS {
        let t = (elapsed_secs / FADE_IN_SECS).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        let alpha = (28.0 + (MAX_WINDOW_ALPHA as f32 - 28.0) * eased)
            .round()
            .clamp(1.0, MAX_WINDOW_ALPHA as f32) as u8;
        Some(alpha)
    } else if elapsed_secs < FADE_IN_SECS + HOLD_SECS {
        Some(MAX_WINDOW_ALPHA)
    } else {
        let fade_elapsed = elapsed_secs - (FADE_IN_SECS + HOLD_SECS);
        let t = (fade_elapsed / FADE_OUT_SECS).clamp(0.0, 1.0);
        let remaining = (1.0 - t).powi(2);
        let alpha = ((MAX_WINDOW_ALPHA as f32) * remaining)
            .round()
            .clamp(0.0, MAX_WINDOW_ALPHA as f32) as u8;
        Some(alpha)
    }
}

struct SoftTexture {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
    linear: bool,
}

#[inline]
fn rgba8_to_norm(c: [u8; 4]) -> [f32; 4] {
    const INV_255: f32 = 1.0 / 255.0;
    [
        c[0] as f32 * INV_255,
        c[1] as f32 * INV_255,
        c[2] as f32 * INV_255,
        c[3] as f32 * INV_255,
    ]
}

impl SoftTexture {
    #[inline]
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let u = u.clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);

        if !self.linear || (self.width == 1 && self.height == 1) {
            let x = ((u * self.width as f32).floor() as usize).min(self.width - 1);
            let y = ((v * self.height as f32).floor() as usize).min(self.height - 1);
            return rgba8_to_norm(self.pixels[y * self.width + x]);
        }

        let fx = u * (self.width as f32) - 0.5;
        let fy = v * (self.height as f32) - 0.5;
        let x0_i = fx.floor() as isize;
        let y0_i = fy.floor() as isize;
        let tx = fx - (x0_i as f32);
        let ty = fy - (y0_i as f32);

        let max_x = self.width as isize - 1;
        let max_y = self.height as isize - 1;
        let x0 = x0_i.clamp(0, max_x) as usize;
        let x1 = (x0_i + 1).clamp(0, max_x) as usize;
        let y0 = y0_i.clamp(0, max_y) as usize;
        let y1 = (y0_i + 1).clamp(0, max_y) as usize;

        if tx == 0.0 && ty == 0.0 {
            return rgba8_to_norm(self.pixels[y0 * self.width + x0]);
        }

        let c00 = self.pixels[y0 * self.width + x0];
        let c10 = self.pixels[y0 * self.width + x1];
        let c01 = self.pixels[y1 * self.width + x0];
        let c11 = self.pixels[y1 * self.width + x1];

        const INV_255: f32 = 1.0 / 255.0;
        let inv_tx = 1.0 - tx;
        let inv_ty = 1.0 - ty;
        let w00 = inv_tx * inv_ty * INV_255;
        let w10 = tx * inv_ty * INV_255;
        let w01 = inv_tx * ty * INV_255;
        let w11 = tx * ty * INV_255;

        [
            c00[0] as f32 * w00 + c10[0] as f32 * w10 + c01[0] as f32 * w01 + c11[0] as f32 * w11,
            c00[1] as f32 * w00 + c10[1] as f32 * w10 + c01[1] as f32 * w01 + c11[1] as f32 * w11,
            c00[2] as f32 * w00 + c10[2] as f32 * w10 + c01[2] as f32 * w01 + c11[2] as f32 * w11,
            c00[3] as f32 * w00 + c10[3] as f32 * w10 + c01[3] as f32 * w01 + c11[3] as f32 * w11,
        ]
    }
}

#[inline]
fn color32_to_norm(c: egui::Color32) -> [f32; 4] {
    const INV_255: f32 = 1.0 / 255.0;
    [
        c.r() as f32 * INV_255,
        c.g() as f32 * INV_255,
        c.b() as f32 * INV_255,
        c.a() as f32 * INV_255,
    ]
}

#[inline]
fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

/// Exact premultiplied sRGBA software rasterizer matching `egui_glow` (`fragment.glsl` + `GL_ONE, GL_ONE_MINUS_SRC_ALPHA`),
/// outputting top-down 32-bpp premultiplied BGRA directly for Win32 `UpdateLayeredWindow`.
pub struct EguiSoftwareRenderer {
    textures: HashMap<egui::TextureId, SoftTexture>,
    accum_fb: Vec<[f32; 4]>,
}

impl Default for EguiSoftwareRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl EguiSoftwareRenderer {
    pub fn new() -> Self {
        Self {
            textures: HashMap::new(),
            accum_fb: Vec::new(),
        }
    }

    fn apply_textures_set(&mut self, set: &[(egui::TextureId, egui::epaint::ImageDelta)]) {
        for (tex_id, delta) in set {
            let [dw, dh] = delta.image.size();
            let linear = matches!(delta.options.magnification, egui::TextureFilter::Linear)
                || matches!(delta.options.minification, egui::TextureFilter::Linear);

            let patch_pixels: Vec<[u8; 4]> = match &delta.image {
                egui::ImageData::Color(color_img) => color_img
                    .pixels
                    .iter()
                    .map(|c| [c.r(), c.g(), c.b(), c.a()])
                    .collect(),
                egui::ImageData::Font(font_img) => font_img
                    .srgba_pixels(None)
                    .map(|c| [c.r(), c.g(), c.b(), c.a()])
                    .collect(),
            };

            if let Some([ox, oy]) = delta.pos {
                if let Some(existing) = self.textures.get_mut(tex_id) {
                    existing.linear = linear;
                    for row in 0..dh {
                        let dst_y = oy + row;
                        if dst_y >= existing.height {
                            break;
                        }
                        for col in 0..dw {
                            let dst_x = ox + col;
                            if dst_x >= existing.width {
                                break;
                            }
                            existing.pixels[dst_y * existing.width + dst_x] =
                                patch_pixels[row * dw + col];
                        }
                    }
                }
            } else {
                self.textures.insert(
                    *tex_id,
                    SoftTexture {
                        width: dw,
                        height: dh,
                        pixels: patch_pixels,
                        linear,
                    },
                );
            }
        }
    }

    pub fn render_output_to_bgra(
        &mut self,
        ctx: &egui::Context,
        full_output: egui::FullOutput,
        phys_w: usize,
        phys_h: usize,
        bgra_out: &mut Vec<u8>,
    ) {
        self.apply_textures_set(&full_output.textures_delta.set);
        let ppp = full_output.pixels_per_point;
        let clipped_primitives = ctx.tessellate(full_output.shapes, ppp);

        let pixel_count = phys_w * phys_h;
        if self.accum_fb.len() != pixel_count {
            self.accum_fb.resize(pixel_count, [0.0; 4]);
        } else {
            self.accum_fb.fill([0.0; 4]);
        }

        for egui::ClippedPrimitive {
            clip_rect,
            primitive,
        } in clipped_primitives
        {
            let egui::epaint::Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            if mesh.indices.len() < 3 || mesh.vertices.is_empty() {
                continue;
            }

            let clip_min_x = ((clip_rect.min.x * ppp).floor() as isize).clamp(0, phys_w as isize);
            let clip_min_y = ((clip_rect.min.y * ppp).floor() as isize).clamp(0, phys_h as isize);
            let clip_max_x = ((clip_rect.max.x * ppp).ceil() as isize).clamp(0, phys_w as isize);
            let clip_max_y = ((clip_rect.max.y * ppp).ceil() as isize).clamp(0, phys_h as isize);
            if clip_min_x >= clip_max_x || clip_min_y >= clip_max_y {
                continue;
            }

            let tex = self.textures.get(&mesh.texture_id);

            for tri in mesh.indices.chunks_exact(3) {
                let v0 = &mesh.vertices[tri[0] as usize];
                let v1 = &mesh.vertices[tri[1] as usize];
                let v2 = &mesh.vertices[tri[2] as usize];

                let p0x = v0.pos.x * ppp;
                let p0y = v0.pos.y * ppp;
                let p1x = v1.pos.x * ppp;
                let p1y = v1.pos.y * ppp;
                let p2x = v2.pos.x * ppp;
                let p2y = v2.pos.y * ppp;

                let area = edge_fn(p0x, p0y, p1x, p1y, p2x, p2y);
                if area.abs() < 1e-6 {
                    continue;
                }
                let inv_area = 1.0 / area;

                let min_x = ((p0x.min(p1x).min(p2x) - 0.5).floor() as isize)
                    .max(clip_min_x)
                    .min(clip_max_x);
                let max_x = ((p0x.max(p1x).max(p2x) + 0.5).ceil() as isize)
                    .max(clip_min_x)
                    .min(clip_max_x);
                let min_y = ((p0y.min(p1y).min(p2y) - 0.5).floor() as isize)
                    .max(clip_min_y)
                    .min(clip_max_y);
                let max_y = ((p0y.max(p1y).max(p2y) + 0.5).ceil() as isize)
                    .max(clip_min_y)
                    .min(clip_max_y);

                if min_x >= max_x || min_y >= max_y {
                    continue;
                }

                let c0 = color32_to_norm(v0.color);
                let c1 = color32_to_norm(v1.color);
                let c2 = color32_to_norm(v2.color);
                let uniform_color = v0.color == v1.color && v1.color == v2.color;
                let uniform_uv = v0.uv == v1.uv && v1.uv == v2.uv;
                let const_tex = if uniform_uv {
                    Some(match tex {
                        Some(t) => t.sample(v0.uv.x, v0.uv.y),
                        None => [1.0, 1.0, 1.0, 1.0],
                    })
                } else {
                    None
                };

                for py_i in min_y..max_y {
                    let py = py_i as f32 + 0.5;
                    let row_offset = (py_i as usize) * phys_w;
                    for px_i in min_x..max_x {
                        let px = px_i as f32 + 0.5;
                        let w0 = edge_fn(p1x, p1y, p2x, p2y, px, py) * inv_area;
                        let w1 = edge_fn(p2x, p2y, p0x, p0y, px, py) * inv_area;
                        let w2 = 1.0 - w0 - w1;

                        if w0 < -1e-5 || w1 < -1e-5 || w2 < -1e-5 {
                            continue;
                        }

                        let vert_rgba = if uniform_color {
                            c0
                        } else {
                            [
                                (c0[0] * w0 + c1[0] * w1 + c2[0] * w2).clamp(0.0, 1.0),
                                (c0[1] * w0 + c1[1] * w1 + c2[1] * w2).clamp(0.0, 1.0),
                                (c0[2] * w0 + c1[2] * w1 + c2[2] * w2).clamp(0.0, 1.0),
                                (c0[3] * w0 + c1[3] * w1 + c2[3] * w2).clamp(0.0, 1.0),
                            ]
                        };

                        let tex_rgba = match const_tex {
                            Some(ct) => ct,
                            None => {
                                let u = v0.uv.x * w0 + v1.uv.x * w1 + v2.uv.x * w2;
                                let v = v0.uv.y * w0 + v1.uv.y * w1 + v2.uv.y * w2;
                                match tex {
                                    Some(t) => t.sample(u, v),
                                    None => [1.0, 1.0, 1.0, 1.0],
                                }
                            }
                        };

                        let src_a = (vert_rgba[3] * tex_rgba[3]).clamp(0.0, 1.0);
                        if src_a <= (0.5 / 255.0) {
                            continue;
                        }
                        let src_r = vert_rgba[0] * tex_rgba[0];
                        let src_g = vert_rgba[1] * tex_rgba[1];
                        let src_b = vert_rgba[2] * tex_rgba[2];

                        let dst = &mut self.accum_fb[row_offset + (px_i as usize)];
                        let inv_src_a = 1.0 - src_a;
                        dst[0] = src_r + dst[0] * inv_src_a;
                        dst[1] = src_g + dst[1] * inv_src_a;
                        dst[2] = src_b + dst[2] * inv_src_a;
                        dst[3] = src_a + dst[3] * inv_src_a;
                    }
                }
            }
        }

        for id in &full_output.textures_delta.free {
            self.textures.remove(id);
        }

        let byte_len = pixel_count * 4;
        bgra_out.resize(byte_len, 0);
        for (idx, px) in self.accum_fb.iter().enumerate() {
            let a = (px[3] * 255.0).round().clamp(0.0, 255.0) as u8;
            let r = ((px[0] * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
            let g = ((px[1] * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
            let b = ((px[2] * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
            let base = idx * 4;
            bgra_out[base] = b;
            bgra_out[base + 1] = g;
            bgra_out[base + 2] = r;
            bgra_out[base + 3] = a;
        }
    }
}

fn build_sharp_icon_image(pixels_per_point: f32) -> egui::ColorImage {
    let target_px = ((19.0 * pixels_per_point).round() as u32).clamp(16, 128);
    if let Some(src) = image::RgbaImage::from_raw(
        crate::assets::icon_data::ICON_WIDTH,
        crate::assets::icon_data::ICON_HEIGHT,
        crate::assets::icon_data::ICON_RGBA.to_vec(),
    ) {
        let resized = image::imageops::resize(
            &src,
            target_px,
            target_px,
            image::imageops::FilterType::Lanczos3,
        );
        return egui::ColorImage::from_rgba_unmultiplied(
            [target_px as usize, target_px as usize],
            resized.as_raw(),
        );
    }
    crate::assets::icon_data::get_color_image()
}

/// Updates ONLY the ~2.5 pt bottom progress bar strip inside a cached premultiplied BGRA
/// notification card buffer, restoring the track from `base_bgra` and compositing an anti-aliased
/// rounded bar fill in exact premultiplied sRGBA BGRA without re-running full triangle rasterization.
pub(crate) fn paint_progress_bar_strip_bgra(
    base_bgra: &[u8],
    dst_bgra: &mut [u8],
    phys_w: usize,
    phys_h: usize,
    ppp: f32,
    bar_rect: egui::Rect,
    remaining_ratio: f32,
    fill_color: egui::Color32,
) {
    let expected_len = phys_w.saturating_mul(phys_h).saturating_mul(4);
    if phys_w == 0 || phys_h == 0 || base_bgra.len() < expected_len || dst_bgra.len() < expected_len
    {
        return;
    }

    let y0 = ((bar_rect.min.y * ppp).floor() as isize - 1).clamp(0, phys_h as isize) as usize;
    let y1 = ((bar_rect.max.y * ppp).ceil() as isize + 1).clamp(0, phys_h as isize) as usize;
    let x0 = ((bar_rect.min.x * ppp).floor() as isize - 1).clamp(0, phys_w as isize) as usize;
    let x1 = ((bar_rect.max.x * ppp).ceil() as isize + 1).clamp(0, phys_w as isize) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    // 1. Restore only the bar strip from the cached empty-track base card.
    for y in y0..y1 {
        let row_start = (y * phys_w + x0) * 4;
        let row_end = (y * phys_w + x1) * 4;
        dst_bgra[row_start..row_end].copy_from_slice(&base_bgra[row_start..row_end]);
    }

    let fill_w_pt = (bar_rect.width() * remaining_ratio.clamp(0.0, 1.0)).max(0.0);
    if fill_w_pt <= 0.5 {
        return;
    }

    // 2. Composite anti-aliased rounded fill rect over the restored strip.
    let fx0 = bar_rect.min.x * ppp;
    let fy0 = bar_rect.min.y * ppp;
    let fx1 = (bar_rect.min.x + fill_w_pt) * ppp;
    let fy1 = bar_rect.max.y * ppp;
    let half_w = (fx1 - fx0) * 0.5;
    let half_h = (fy1 - fy0) * 0.5;
    if half_w <= 0.0 || half_h <= 0.0 {
        return;
    }
    let cx = (fx0 + fx1) * 0.5;
    let cy = (fy0 + fy1) * 0.5;
    let rad = (1.5 * ppp).min(half_w).min(half_h);
    let inner_hw = (half_w - rad).max(0.0);
    let inner_hh = (half_h - rad).max(0.0);

    let fill_x0 = ((fx0.floor() as isize) - 1).clamp(x0 as isize, x1 as isize) as usize;
    let fill_x1 = ((fx1.ceil() as isize) + 1).clamp(x0 as isize, x1 as isize) as usize;

    const INV_255: f32 = 1.0 / 255.0;
    let fc_r = fill_color.r() as f32 * INV_255;
    let fc_g = fill_color.g() as f32 * INV_255;
    let fc_b = fill_color.b() as f32 * INV_255;
    let fc_a = fill_color.a() as f32 * INV_255;

    for py_i in y0..y1 {
        let py = py_i as f32 + 0.5;
        let qy = (py - cy).abs() - inner_hh;
        let row_off = py_i * phys_w;
        for px_i in fill_x0..fill_x1 {
            let px = px_i as f32 + 0.5;
            let qx = (px - cx).abs() - inner_hw;
            let outside = qx.max(0.0).hypot(qy.max(0.0));
            let inside = qx.max(qy).min(0.0);
            let sdf = outside + inside - rad;
            let cov = (0.5 - sdf).clamp(0.0, 1.0);
            if cov <= (0.5 / 255.0) {
                continue;
            }

            let src_a = (fc_a * cov).clamp(0.0, 1.0);
            let src_r = fc_r * cov;
            let src_g = fc_g * cov;
            let src_b = fc_b * cov;

            let base = (row_off + px_i) * 4;
            let dst_b = dst_bgra[base] as f32 * INV_255;
            let dst_g = dst_bgra[base + 1] as f32 * INV_255;
            let dst_r = dst_bgra[base + 2] as f32 * INV_255;
            let dst_a = dst_bgra[base + 3] as f32 * INV_255;

            let inv = 1.0 - src_a;
            let out_a = (src_a + dst_a * inv).clamp(0.0, 1.0);
            let out_r = (src_r + dst_r * inv).clamp(0.0, 1.0);
            let out_g = (src_g + dst_g * inv).clamp(0.0, 1.0);
            let out_b = (src_b + dst_b * inv).clamp(0.0, 1.0);

            let a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            let r_u8 = ((out_r * 255.0).round().clamp(0.0, 255.0) as u8).min(a_u8);
            let g_u8 = ((out_g * 255.0).round().clamp(0.0, 255.0) as u8).min(a_u8);
            let b_u8 = ((out_b * 255.0).round().clamp(0.0, 255.0) as u8).min(a_u8);

            dst_bgra[base] = b_u8;
            dst_bgra[base + 1] = g_u8;
            dst_bgra[base + 2] = r_u8;
            dst_bgra[base + 3] = a_u8;
        }
    }
}

pub struct ServerOverlayApp {
    banner: ParsedOverlayBanner,
    icon_tex: Option<egui::TextureHandle>,
    cached_icon_ppp: f32,
    ui_theme: crate::config::UiTheme,
    custom_theme: Option<crate::config::CustomTheme>,
    theme_ambient_effects: bool,
    high_ping_alert_threshold_ms: u32,
    last_progress_bar_rect: Option<egui::Rect>,
}

impl ServerOverlayApp {
    #[allow(dead_code)]
    pub fn new(banner: ParsedOverlayBanner) -> Self {
        Self::new_themed(banner, crate::config::UiTheme::OxideMidnight, true)
    }

    pub fn new_themed(
        banner: ParsedOverlayBanner,
        ui_theme: crate::config::UiTheme,
        theme_ambient_effects: bool,
    ) -> Self {
        Self {
            banner,
            icon_tex: None,
            cached_icon_ppp: 0.0,
            ui_theme,
            custom_theme: None,
            theme_ambient_effects,
            high_ping_alert_threshold_ms: 150,
            last_progress_bar_rect: None,
        }
    }

    pub fn new_with_options(banner: ParsedOverlayBanner, options: OverlayOptions) -> Self {
        Self {
            banner,
            icon_tex: None,
            cached_icon_ppp: 0.0,
            ui_theme: options.ui_theme,
            custom_theme: options.custom_theme,
            theme_ambient_effects: options.theme_ambient_effects,
            high_ping_alert_threshold_ms: options.high_ping_alert_threshold_ms,
            last_progress_bar_rect: None,
        }
    }

    pub(crate) fn progress_bar_fill_color(&self) -> egui::Color32 {
        let high_ping =
            is_high_ping_alert(self.banner.ping_ms, self.high_ping_alert_threshold_ms);
        if high_ping {
            egui::Color32::from_rgb(255, 95, 75)
        } else if let Some(ref ct) = self.custom_theme {
            crate::ui::themes::ThemePalette::from_custom(ct).accent_primary
        } else {
            crate::ui::themes::ThemePalette::for_theme(self.ui_theme).accent_primary
        }
    }

    #[allow(dead_code)]
    pub fn run(title: String, message: String) -> Result<(), String> {
        let cfg = crate::config::AppConfig::load();
        Self::run_with_options(
            title,
            message,
            OverlayOptions {
                duration_secs: cfg.overlay_duration_secs,
                position: cfg.overlay_position,
                ui_theme: cfg.ui_theme,
                custom_theme: cfg.active_custom_theme().cloned(),
                theme_ambient_effects: cfg.theme_ambient_effects,
                high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
            },
        )
    }

    pub fn run_with_options(
        title: String,
        message: String,
        options: OverlayOptions,
    ) -> Result<(), String> {
        let banner = ParsedOverlayBanner::parse(&title, &message);
        #[cfg(windows)]
        {
            run_win32_layered_egui_overlay(banner, options)
        }
        #[cfg(not(windows))]
        {
            let _ = (banner, options);
            Ok(())
        }
    }

    fn render_menu_blue_pill(
        ui: &mut egui::Ui,
        label: &str,
        palette: &crate::ui::themes::ThemePalette,
    ) {
        let badge_frame = egui::Frame::none()
            .fill(palette.pill_bg)
            .stroke(egui::Stroke::new(1.0_f32, palette.pill_border))
            .rounding(4.0)
            .inner_margin(egui::Margin::symmetric(6.0, 2.0));
        badge_frame.show(ui, |ui| {
            ui.label(
                egui::RichText::new(label)
                    .size(10.5)
                    .color(palette.pill_text)
                    .strong(),
            );
        });
    }

    fn render_high_ping_alert_pill(ui: &mut egui::Ui) {
        let badge_frame = egui::Frame::none()
            .fill(egui::Color32::from_rgb(130, 24, 34))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 90, 90)))
            .rounding(4.0)
            .inner_margin(egui::Margin::symmetric(6.0, 2.0));
        badge_frame.show(ui, |ui| {
            ui.label(
                egui::RichText::new("HIGH PING")
                    .size(10.5)
                    .color(egui::Color32::from_rgb(255, 225, 225))
                    .strong(),
            );
        });
    }

    fn render_status_pill(
        ui: &mut egui::Ui,
        banner: &ParsedOverlayBanner,
        high_ping_alert_threshold_ms: u32,
        palette: &crate::ui::themes::ThemePalette,
    ) {
        let high_ping = is_high_ping_alert(banner.ping_ms, high_ping_alert_threshold_ms);
        let (dot_color, status_label) = match banner.ping_ms {
            Some(ms) => {
                let color = if high_ping {
                    egui::Color32::from_rgb(255, 75, 75)
                } else if ms < 60 {
                    egui::Color32::from_rgb(80, 220, 120)
                } else if ms < 120 {
                    egui::Color32::from_rgb(255, 215, 0)
                } else {
                    egui::Color32::from_rgb(255, 100, 100)
                };
                (color, format!("{} ms", ms))
            }
            None => match banner.kind {
                OverlayBannerKind::ServerConnected => (
                    egui::Color32::from_rgb(80, 220, 120),
                    "In Game".to_string(),
                ),
                OverlayBannerKind::UpdateAvailable => (
                    egui::Color32::from_rgb(255, 200, 80),
                    "Update".to_string(),
                ),
                OverlayBannerKind::Generic => (
                    palette.accent_primary,
                    "Active".to_string(),
                ),
            },
        };

        let pill_border = if high_ping {
            egui::Color32::from_rgb(255, 90, 90)
        } else {
            palette.card_border
        };
        let pill_fill = if high_ping {
            egui::Color32::from_rgb(56, 18, 24)
        } else {
            palette.card_bg
        };

        let pill_frame = egui::Frame::none()
            .fill(pill_fill)
            .stroke(egui::Stroke::new(1.0_f32, pill_border))
            .rounding(4.0)
            .inner_margin(egui::Margin::symmetric(7.0, 2.0));

        pill_frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(
                    egui::RichText::new(status_label)
                        .size(11.0)
                        .color(dot_color)
                        .strong(),
                );
                let (dot_rect, _) =
                    ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, dot_color);
            });
        });
    }

    pub fn render_contents(&mut self, ctx: &egui::Context, remaining_ratio: f32, is_hovered: bool) {
        let palette = if let Some(ref ct) = self.custom_theme {
            crate::ui::themes::ThemePalette::from_custom(ct)
        } else {
            crate::ui::themes::ThemePalette::for_theme(self.ui_theme)
        };
        let ppp = ctx.pixels_per_point();
        if self.icon_tex.is_none() || (self.cached_icon_ppp - ppp).abs() > 0.05 {
            self.cached_icon_ppp = ppp;
            self.icon_tex = Some(ctx.load_texture(
                "overlay_hud_app_icon",
                build_sharp_icon_image(ppp),
                egui::TextureOptions::LINEAR,
            ));
        }
        let icon_id = self.icon_tex.as_ref().unwrap().id();

        // Paint the exact same unified outer dark-glass background, active theme motif (or custom GIF/image), & 4-edge
        // foreground border used by MainWindow and SplashApp (with themed hover accent on cursor hover).
        let petal_phase = ((1.0 - remaining_ratio.clamp(0.0, 1.0)) * 3.0) as f64 + 0.6;
        if let Some(ref ct) = self.custom_theme {
            let _ = crate::ui::style::StyleManager::paint_window_outer_frame_custom(
                ctx,
                false,
                ct,
                self.theme_ambient_effects,
                petal_phase,
            );
        } else {
            crate::ui::style::StyleManager::paint_window_outer_frame_themed(
                ctx,
                false,
                self.ui_theme,
                self.theme_ambient_effects,
                petal_phase,
            );
        }
        if is_hovered {
            let hover_rect = ctx.screen_rect().shrink(crate::ui::style::StyleManager::WINDOW_BORDER_INSET);
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("oxide_hud_hover_border"),
            ))
            .rect_stroke(
                hover_rect,
                egui::Rounding::same(crate::ui::style::StyleManager::WINDOW_ROUNDING),
                egui::Stroke::new(1.0_f32, palette.accent_primary),
            );
        }

        let central_frame = egui::Frame::none().inner_margin(egui::Margin {
            left: 13.0,
            right: 13.0,
            top: 10.0,
            bottom: 9.0,
        });

        let high_ping = is_high_ping_alert(self.banner.ping_ms, self.high_ping_alert_threshold_ms);

        egui::CentralPanel::default().frame(central_frame).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(1.0);
                ui.image((icon_id, egui::vec2(19.0, 19.0)));
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("OXIDESTRAP")
                        .font(crate::ui::style::StyleManager::title_font(14.5))
                        .color(palette.title_color),
                );
                Self::render_menu_blue_pill(ui, self.banner.badge_text, &palette);
                if high_ping {
                    Self::render_high_ping_alert_pill(ui);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let dismiss_bg = if is_hovered {
                        egui::Color32::from_rgba_premultiplied(180, 48, 60, 220)
                    } else {
                        palette.button_fill
                    };
                    let dismiss_fg = if is_hovered {
                        egui::Color32::WHITE
                    } else {
                        palette.text_muted
                    };
                    egui::Frame::none()
                        .fill(dismiss_bg)
                        .stroke(egui::Stroke::new(1.0_f32, palette.pill_border))
                        .rounding(4.0)
                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("x").size(10.5).color(dismiss_fg).strong());
                        });
                    ui.add_space(4.0);
                    Self::render_status_pill(ui, &self.banner, self.high_ping_alert_threshold_ms, &palette);
                });
            });

            ui.add_space(4.0);
            ui.separator();
            ui.add_space(5.0);

            let card_border = if high_ping {
                egui::Color32::from_rgb(255, 90, 90)
            } else {
                palette.card_border
            };
            let card_frame = egui::Frame::none()
                .fill(palette.card_bg)
                .stroke(egui::Stroke::new(1.0_f32, card_border))
                .rounding(egui::Rounding::same(6.0))
                .inner_margin(egui::Margin::symmetric(10.0, 7.0));

            card_frame.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match self.banner.kind {
                    OverlayBannerKind::ServerConnected => {
                        let headline_trimmed = truncate_single_line(&self.banner.headline, 44);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dot_rect, _) = ui
                                .allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(
                                dot_rect.center(),
                                3.5,
                                egui::Color32::from_rgb(80, 220, 120),
                            );
                            ui.label(
                                egui::RichText::new("In Game")
                                    .size(12.0)
                                    .color(egui::Color32::from_rgb(80, 220, 120))
                                    .strong(),
                            );
                            ui.label(
                                egui::RichText::new("|")
                                    .size(12.0)
                                    .color(palette.text_muted),
                            );
                            ui.label(
                                egui::RichText::new(headline_trimmed)
                                    .size(12.5)
                                    .color(palette.accent_primary)
                                    .strong(),
                            );
                        });

                        ui.add_space(3.0);

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                egui::RichText::new("Server IP:")
                                    .size(11.0)
                                    .color(palette.text_muted),
                            );
                            let is_hidden = self.banner.detail.contains("Hidden");
                            let ip_color = if is_hidden {
                                palette.text_muted
                            } else {
                                palette.text_primary
                            };
                            ui.label(
                                egui::RichText::new(truncate_single_line(&self.banner.detail, 36))
                                    .font(egui::FontId::monospace(11.0))
                                    .color(ip_color),
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let (hint_text, hint_color) = if is_hovered {
                                        ("Click to Dismiss", palette.accent_primary)
                                    } else {
                                        ("Click HUD to Dismiss", palette.text_muted)
                                    };
                                    ui.label(
                                        egui::RichText::new(hint_text)
                                            .size(10.0)
                                            .color(hint_color),
                                    );
                                },
                            );
                        });
                    }
                    OverlayBannerKind::UpdateAvailable | OverlayBannerKind::Generic => {
                        let accent = if self.banner.kind == OverlayBannerKind::UpdateAvailable {
                            egui::Color32::from_rgb(255, 200, 80)
                        } else {
                            palette.accent_primary
                        };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dot_rect, _) = ui
                                .allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot_rect.center(), 3.5, accent);
                            ui.label(
                                egui::RichText::new(truncate_single_line(&self.banner.headline, 48))
                                    .size(12.5)
                                    .color(accent)
                                    .strong(),
                            );
                        });

                        if !self.banner.detail.is_empty() {
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(truncate_single_line(&self.banner.detail, 46))
                                        .size(11.5)
                                        .color(palette.text_primary),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let (hint_text, hint_color) = if is_hovered {
                                            ("Click to Dismiss", palette.accent_primary)
                                        } else {
                                            ("Click HUD to Dismiss", palette.text_muted)
                                        };
                                        ui.label(egui::RichText::new(hint_text).size(10.0).color(hint_color));
                                    },
                                );
                            });
                        }
                    }
                }
            });

            ui.add_space(6.0);

            let bar_width = ui.available_width().max(1.0);
            let (bar_rect, _) =
                ui.allocate_exact_size(egui::vec2(bar_width, 2.5), egui::Sense::hover());
            self.last_progress_bar_rect = Some(bar_rect);
            let painter = ui.painter();
            painter.rect_filled(bar_rect, 1.5, palette.input_bg);
            let fill_w = (bar_rect.width() * remaining_ratio.clamp(0.0, 1.0)).max(0.0);
            if fill_w > 0.5 {
                let fill_rect =
                    egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_rect.height()));
                let bar_color = if high_ping {
                    egui::Color32::from_rgb(255, 95, 75)
                } else {
                    palette.accent_primary
                };
                painter.rect_filled(fill_rect, 1.5, bar_color);
            }
        });
    }
}

/// Renders the HUD banner into a straight RGBA `image::RgbaImage` at the given `pixels_per_point`
/// for deterministic visual verification and unit testing.
#[allow(dead_code)]
pub fn render_banner_to_rgba_image(
    title: &str,
    message: &str,
    pixels_per_point: f32,
    remaining_ratio: f32,
) -> image::RgbaImage {
    render_banner_to_rgba_image_themed(
        title,
        message,
        pixels_per_point,
        remaining_ratio,
        crate::config::UiTheme::OxideMidnight,
        true,
    )
}

#[allow(dead_code)]
pub fn render_banner_to_rgba_image_themed(
    title: &str,
    message: &str,
    pixels_per_point: f32,
    remaining_ratio: f32,
    theme: crate::config::UiTheme,
    ambient_effects: bool,
) -> image::RgbaImage {
    render_banner_to_rgba_image_with_options(
        title,
        message,
        pixels_per_point,
        remaining_ratio,
        OverlayOptions {
            ui_theme: theme,
            theme_ambient_effects: ambient_effects,
            ..Default::default()
        },
    )
}

#[allow(dead_code)]
pub fn render_banner_to_rgba_image_with_options(
    title: &str,
    message: &str,
    pixels_per_point: f32,
    remaining_ratio: f32,
    options: OverlayOptions,
) -> image::RgbaImage {
    let ppp = pixels_per_point.clamp(1.0, 4.0);
    let phys_w = (OVERLAY_WIDTH * ppp).round() as usize;
    let phys_h = (OVERLAY_HEIGHT * ppp).round() as usize;

    let ctx = egui::Context::default();
    crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);
    crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(&ctx, title);
    crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(&ctx, message);
    if let Some(ref ct) = options.custom_theme {
        crate::ui::style::StyleManager::apply_palette(
            &ctx,
            crate::ui::themes::ThemePalette::from_custom(ct),
        );
    } else {
        crate::ui::style::StyleManager::apply_theme_variant(&ctx, options.ui_theme);
    }

    let mut app = ServerOverlayApp::new_with_options(
        ParsedOverlayBanner::parse(title, message),
        options,
    );
    let mut soft = EguiSoftwareRenderer::new();
    let mut bgra = Vec::with_capacity(phys_w * phys_h * 4);

    // Pass 0 warm-up ensures right-to-left layout and font atlas settle completely
    for pass in 0..2 {
        let mut raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(OVERLAY_WIDTH, OVERLAY_HEIGHT),
            )),
            ..Default::default()
        };
        raw_input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);

        let out = ctx.run(raw_input, |ctx| {
            app.render_contents(ctx, remaining_ratio, false);
        });
        if pass == 0 {
            soft.apply_textures_set(&out.textures_delta.set);
            for id in &out.textures_delta.free {
                soft.textures.remove(id);
            }
        } else {
            soft.render_output_to_bgra(&ctx, out, phys_w, phys_h, &mut bgra);
        }
    }

    let mut rgba = vec![0u8; phys_w * phys_h * 4];
    for i in 0..(phys_w * phys_h) {
        let base = i * 4;
        let b = bgra[base];
        let g = bgra[base + 1];
        let r = bgra[base + 2];
        let a = bgra[base + 3];
        if a > 0 {
            let inv_a = 255.0 / (a as f32);
            rgba[base] = ((r as f32 * inv_a).round().clamp(0.0, 255.0)) as u8;
            rgba[base + 1] = ((g as f32 * inv_a).round().clamp(0.0, 255.0)) as u8;
            rgba[base + 2] = ((b as f32 * inv_a).round().clamp(0.0, 255.0)) as u8;
            rgba[base + 3] = a;
        }
    }

    image::RgbaImage::from_raw(phys_w as u32, phys_h as u32, rgba)
        .unwrap_or_else(|| image::RgbaImage::new(phys_w as u32, phys_h as u32))
}

#[cfg(windows)]
fn detect_primary_monitor_dpi() -> u32 {
    unsafe {
        use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

        let user32_name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let hmod = GetModuleHandleW(user32_name.as_ptr());
        if !hmod.is_null() {
            if let Some(proc_addr) = GetProcAddress(hmod, b"GetDpiForSystem\0".as_ptr()) {
                let get_dpi_for_system: unsafe extern "system" fn() -> u32 =
                    std::mem::transmute(proc_addr);
                let dpi = get_dpi_for_system();
                if (96..=480).contains(&dpi) {
                    return dpi;
                }
            }
        }

        let hdc = GetDC(std::ptr::null_mut());
        if !hdc.is_null() {
            let dpi = GetDeviceCaps(hdc, LOGPIXELSX as i32);
            ReleaseDC(std::ptr::null_mut(), hdc);
            if (96..=480).contains(&dpi) {
                return dpi as u32;
            }
        }
        96
    }
}

#[cfg(windows)]
fn close_existing_overlay_windows() {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return;
    }
    unsafe {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowTextW, GetWindowThreadProcessId, PostMessageW, ShowWindow,
            SW_HIDE, WM_CLOSE,
        };

        unsafe extern "system" fn close_prev_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let self_pid = lparam as u32;
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 && pid != self_pid {
                let mut buf = [0u16; 64];
                let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                if len > 0 {
                    let title = String::from_utf16_lossy(&buf[..len as usize]);
                    if title == OVERLAY_WINDOW_TITLE {
                        ShowWindow(hwnd, SW_HIDE);
                        let _ = PostMessageW(hwnd, WM_CLOSE, 0 as WPARAM, 0 as LPARAM);
                    }
                }
            }
            1
        }

        let self_pid = GetCurrentProcessId();
        EnumWindows(Some(close_prev_proc), self_pid as LPARAM);
    }
}

#[cfg(windows)]
fn run_win32_layered_egui_overlay(
    banner: ParsedOverlayBanner,
    options: OverlayOptions,
) -> Result<(), String> {
    if crate::launcher::gpu_driver::is_test_harness_active() {
        return Ok(());
    }

    close_existing_overlay_windows();

    unsafe {
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
        use windows_sys::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
            AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
        };
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
            GetSystemMetrics, LoadCursorW, PeekMessageW, RegisterClassW, SetCursor, SetWindowPos,
            ShowWindow, SystemParametersInfoW, TranslateMessage, UpdateLayeredWindow, HTCLIENT,
            HWND_TOPMOST, IDC_HAND, MA_NOACTIVATE, MSG, PM_REMOVE, SM_CXSCREEN, SM_CYSCREEN,
            SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SW_SHOWNOACTIVATE, ULW_ALPHA, WM_CLOSE, WM_DESTROY, WM_LBUTTONDOWN, WM_MBUTTONDOWN,
            WM_MOUSEACTIVATE, WM_NCHITTEST, WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSW,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        };

        static CLOSE_SIGNALED: AtomicBool = AtomicBool::new(false);
        static DISMISS_CLICKED: AtomicBool = AtomicBool::new(false);
        CLOSE_SIGNALED.store(false, Ordering::SeqCst);
        DISMISS_CLICKED.store(false, Ordering::SeqCst);

        unsafe extern "system" fn overlay_wndproc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            match msg {
                WM_NCHITTEST => HTCLIENT as LRESULT,
                WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
                WM_SETCURSOR => {
                    let hand = LoadCursorW(std::ptr::null_mut(), IDC_HAND);
                    if !hand.is_null() {
                        SetCursor(hand);
                    }
                    1
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    DISMISS_CLICKED.store(true, Ordering::SeqCst);
                    0
                }
                WM_CLOSE | WM_DESTROY => {
                    CLOSE_SIGNALED.store(true, Ordering::SeqCst);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }

        let dpi = detect_primary_monitor_dpi();
        let ppp = (dpi as f32 / 96.0).clamp(1.0, 4.0);
        let phys_w = (OVERLAY_WIDTH * ppp).round() as i32;
        let phys_h = (OVERLAY_HEIGHT * ppp).round() as i32;

        let mut work_rc = RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        };
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            &mut work_rc as *mut RECT as *mut core::ffi::c_void,
            0,
        );
        let (pos_x, pos_y) = compute_overlay_workarea_origin(
            work_rc.left,
            work_rc.top,
            work_rc.right,
            work_rc.bottom,
            phys_w,
            phys_h,
            ppp,
            options.position,
        );

        let class_w: Vec<u16> = format!("{}\0", OVERLAY_WINDOW_CLASS)
            .encode_utf16()
            .collect();
        let title_w: Vec<u16> = format!("{}\0", OVERLAY_WINDOW_TITLE)
            .encode_utf16()
            .collect();
        let hinstance = GetModuleHandleW(std::ptr::null());

        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(overlay_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_HAND),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_w.as_ptr(),
        };
        let _ = RegisterClassW(&wc);

        // No WS_EX_TRANSPARENT so clicks inside the opaque/semi-transparent HUD card are delivered
        // to overlay_wndproc for click-to-dismiss while transparent corners pass through naturally.
        let ex_style =
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;

        let hwnd = CreateWindowExW(
            ex_style,
            class_w.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP,
            pos_x,
            pos_y,
            phys_w,
            phys_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err("Failed to create layered HUD window".to_string());
        }

        let mem_dc = CreateCompatibleDC(std::ptr::null_mut());
        if mem_dc.is_null() {
            DestroyWindow(hwnd);
            return Err("Failed to create memory DC".to_string());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: phys_w,
                biHeight: -phys_h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: (phys_w * phys_h * 4) as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };

        let mut dib_bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(
            mem_dc,
            &bmi,
            DIB_RGB_COLORS,
            &mut dib_bits,
            std::ptr::null_mut(),
            0,
        );
        if hbmp.is_null() || dib_bits.is_null() {
            DeleteDC(mem_dc);
            DestroyWindow(hwnd);
            return Err("Failed to allocate 32-bpp DIB section".to_string());
        }
        let old_bmp = SelectObject(mem_dc, hbmp as _);

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);
        crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(&ctx, &banner.headline);
        crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(&ctx, &banner.detail);
        if let Some(ref ct) = options.custom_theme {
            crate::ui::style::StyleManager::apply_palette(
                &ctx,
                crate::ui::themes::ThemePalette::from_custom(ct),
            );
        } else {
            crate::ui::style::StyleManager::apply_theme_variant(&ctx, options.ui_theme);
        }

        let duration_secs = options.duration_secs;
        let mut app = ServerOverlayApp::new_with_options(banner, options);
        let mut soft = EguiSoftwareRenderer::new();
        let bar_fill_color = app.progress_bar_fill_color();

        // Warm-up pass 0 so font atlas and right-to-left pill alignment settle before first paint
        {
            let mut warm_in = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(OVERLAY_WIDTH, OVERLAY_HEIGHT),
                )),
                ..Default::default()
            };
            warm_in
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(ppp);
            let out = ctx.run(warm_in, |ctx| {
                app.render_contents(ctx, 0.0, false);
            });
            soft.apply_textures_set(&out.textures_delta.set);
            for id in &out.textures_delta.free {
                soft.textures.remove(id);
            }
        }

        let dst_pt = POINT { x: pos_x, y: pos_y };
        let src_pt = POINT { x: 0, y: 0 };
        let win_size = SIZE {
            cx: phys_w,
            cy: phys_h,
        };
        let byte_count = (phys_w as usize) * (phys_h as usize) * 4;

        // Cache static card pixel buffers once per hover state (unhovered / hovered) with an empty
        // progress track so countdown ticks update ONLY the ~2.5pt progress bar strip in <5 us
        // instead of re-running full software triangle rasterization 41.7-100 times/sec.
        let mut base_unhovered: Option<Vec<u8>> = None;
        let mut base_hovered: Option<Vec<u8>> = None;
        let mut active_base_hovered: Option<bool> = None;
        let mut cached_bar_rect: Option<egui::Rect> = app.last_progress_bar_rect;

        let mut render_and_present =
            |remaining_ratio: f32, alpha: u8, is_hovered: bool, bar_dirty: bool| {
                let state_changed = active_base_hovered != Some(is_hovered);
                if state_changed {
                    let target_slot = if is_hovered {
                        &mut base_hovered
                    } else {
                        &mut base_unhovered
                    };
                    if target_slot.is_none() {
                        let mut raw_input = egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(OVERLAY_WIDTH, OVERLAY_HEIGHT),
                            )),
                            ..Default::default()
                        };
                        raw_input
                            .viewports
                            .entry(egui::ViewportId::ROOT)
                            .or_default()
                            .native_pixels_per_point = Some(ppp);

                        let out = ctx.run(raw_input, |ctx| {
                            app.render_contents(ctx, 0.0, is_hovered);
                        });
                        if let Some(rect) = app.last_progress_bar_rect {
                            cached_bar_rect = Some(rect);
                        }
                        let mut buf = Vec::with_capacity(byte_count);
                        soft.render_output_to_bgra(
                            &ctx,
                            out,
                            phys_w as usize,
                            phys_h as usize,
                            &mut buf,
                        );
                        *target_slot = Some(buf);
                    }
                    if let Some(base) = target_slot.as_deref() {
                        std::ptr::copy_nonoverlapping(
                            base.as_ptr(),
                            dib_bits as *mut u8,
                            byte_count,
                        );
                    }
                    active_base_hovered = Some(is_hovered);
                }

                if state_changed || bar_dirty {
                    let active_base = if is_hovered {
                        base_hovered.as_deref()
                    } else {
                        base_unhovered.as_deref()
                    };
                    if let (Some(base), Some(bar_rect)) = (active_base, cached_bar_rect) {
                        let dib_slice =
                            std::slice::from_raw_parts_mut(dib_bits as *mut u8, byte_count);
                        paint_progress_bar_strip_bgra(
                            base,
                            dib_slice,
                            phys_w as usize,
                            phys_h as usize,
                            ppp,
                            bar_rect,
                            remaining_ratio,
                            bar_fill_color,
                        );
                    }
                }

                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    hwnd,
                    std::ptr::null_mut(),
                    &dst_pt,
                    &win_size,
                    mem_dc,
                    &src_pt,
                    0,
                    &blend,
                    ULW_ALPHA,
                );
            };

        render_and_present(1.0, 28, false, true);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            pos_x,
            pos_y,
            phys_w,
            phys_h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );

        let mut lifecycle = OverlayLifecycle::new(duration_secs);
        let mut last_tick = Instant::now();
        let mut last_topmost_refresh = Instant::now();
        let mut last_ratio_bucket: i32 = 420;
        let mut msg: MSG = std::mem::zeroed();

        loop {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_CLOSE {
                    CLOSE_SIGNALED.store(true, Ordering::SeqCst);
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if CLOSE_SIGNALED.load(Ordering::SeqCst) {
                break;
            }

            if DISMISS_CLICKED.swap(false, Ordering::SeqCst) {
                lifecycle.trigger_click_dismiss();
            }

            let mut cursor_pt = POINT { x: -1, y: -1 };
            let is_hovered = if GetCursorPos(&mut cursor_pt) != 0 {
                cursor_pt.x >= pos_x
                    && cursor_pt.x < pos_x + phys_w
                    && cursor_pt.y >= pos_y
                    && cursor_pt.y < pos_y + phys_h
            } else {
                false
            };

            let now = Instant::now();
            let dt = now.duration_since(last_tick).as_secs_f32();
            last_tick = now;

            let Some((alpha, remaining_ratio)) = lifecycle.step(dt, is_hovered) else {
                break;
            };

            let ratio_bucket = (remaining_ratio * 420.0).round() as i32;
            let bar_dirty = ratio_bucket != last_ratio_bucket;
            if bar_dirty {
                last_ratio_bucket = ratio_bucket;
            }

            render_and_present(remaining_ratio, alpha, is_hovered, bar_dirty);

            if !lifecycle.is_dismissing() && last_topmost_refresh.elapsed() >= Duration::from_millis(400) {
                last_topmost_refresh = Instant::now();
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
            }

            let sleep_ms = if lifecycle.is_dismissing() || alpha < MAX_WINDOW_ALPHA {
                10
            } else {
                24
            };
            std::thread::sleep(Duration::from_millis(sleep_ms));
        }

        SelectObject(mem_dc, old_bmp);
        DeleteObject(hbmp as _);
        DeleteDC(mem_dc);
        DestroyWindow(hwnd);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_server_connected_with_ping() {
        let parsed = ParsedOverlayBanner::parse(
            "OxideStrap - Connected to Server",
            "United States, Los Angeles, California\nServer IP: 128.116.63.1 (22 ms)",
        );
        assert_eq!(parsed.kind, OverlayBannerKind::ServerConnected);
        assert_eq!(parsed.badge_text, "SERVER CONNECTED");
        assert_eq!(parsed.headline, "United States, Los Angeles, California");
        assert_eq!(parsed.detail, "128.116.63.1");
        assert_eq!(parsed.ping_ms, Some(22));
    }

    #[test]
    fn test_parse_server_connected_privacy_mode_and_no_ping() {
        let with_ping = ParsedOverlayBanner::parse(
            "OxideStrap - Connected to Server",
            "Ashburn, Virginia, United States\nServer IP: [Hidden by Privacy Mode] (48 ms)",
        );
        assert_eq!(with_ping.kind, OverlayBannerKind::ServerConnected);
        assert_eq!(with_ping.detail, "[Hidden by Privacy Mode]");
        assert_eq!(with_ping.ping_ms, Some(48));

        let no_ping = ParsedOverlayBanner::parse(
            "OxideStrap - Connected to Server",
            "Tokyo, Japan\nServer IP: [Hidden by Privacy Mode]",
        );
        assert_eq!(no_ping.kind, OverlayBannerKind::ServerConnected);
        assert_eq!(no_ping.detail, "[Hidden by Privacy Mode]");
        assert_eq!(no_ping.ping_ms, None);
    }

    #[test]
    fn test_parse_update_and_generic_notifications() {
        let upd = ParsedOverlayBanner::parse(
            "OxideStrap - Roblox Update Available",
            "New client build version-abc123def456 is live.",
        );
        assert_eq!(upd.kind, OverlayBannerKind::UpdateAvailable);
        assert_eq!(upd.badge_text, "UPDATE AVAILABLE");
        assert_eq!(upd.headline, "Roblox Update Available");
        assert_eq!(upd.detail, "New client build version-abc123def456 is live.");
        assert_eq!(upd.ping_ms, None);
    }

    #[test]
    fn test_overlay_alpha_envelope_lifecycle() {
        assert!(compute_overlay_alpha(0.0).unwrap() >= 28);
        assert_eq!(compute_overlay_alpha(1.0), Some(MAX_WINDOW_ALPHA));
        let fading = compute_overlay_alpha(FADE_IN_SECS + HOLD_SECS + 0.18).unwrap();
        assert!(fading < MAX_WINDOW_ALPHA && fading > 0);
        assert_eq!(
            compute_overlay_alpha(FADE_IN_SECS + HOLD_SECS + FADE_OUT_SECS + 0.05),
            None
        );
    }

    #[test]
    fn test_software_rasterizer_renders_antialiased_rounded_hud_card() {
        let img = render_banner_to_rgba_image(
            "OxideStrap - Connected to Server",
            "United States, Los Angeles, California\nServer IP: 128.116.63.1 (22 ms)",
            1.25,
            0.78,
        );
        assert_eq!(img.width(), (OVERLAY_WIDTH * 1.25).round() as u32);
        assert_eq!(img.height(), (OVERLAY_HEIGHT * 1.25).round() as u32);

        // All 4 exterior corners outside the 10pt radius must be 100% transparent (never clipped)
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(img.get_pixel(img.width() - 1, 0)[3], 0);
        assert_eq!(img.get_pixel(0, img.height() - 1)[3], 0);
        assert_eq!(img.get_pixel(img.width() - 1, img.height() - 1)[3], 0);

        // All 4 straight perimeter edges (top, bottom, left, right midpoints) must show the border stroke
        let mid_x = img.width() / 2;
        let mid_y = img.height() / 2;
        for (edge_name, px) in [
            ("top", img.get_pixel(mid_x, 0)),
            ("bottom", img.get_pixel(mid_x, img.height() - 1)),
            ("left", img.get_pixel(0, mid_y)),
            ("right", img.get_pixel(img.width() - 1, mid_y)),
        ] {
            assert!(
                px[3] >= 180 && px[2] >= 55,
                "Expected visible border stroke on {} edge, got {:?}",
                edge_name,
                px
            );
        }

        // Interior pixels must carry the dark-glass OxideStrap background and crisp bright glyphs
        let mut bright_glyph_pixels = 0usize;
        let mut cyan_accent_pixels = 0usize;
        for px in img.pixels() {
            if px[3] > 200 && px[0] > 210 && px[1] > 215 && px[2] > 225 {
                bright_glyph_pixels += 1;
            }
            if px[3] > 200 && px[0] < 40 && px[1] > 180 && px[2] > 220 {
                cyan_accent_pixels += 1;
            }
        }
        assert!(
            bright_glyph_pixels > 150,
            "Expected crisp white/silver title and IP glyphs, got {}",
            bright_glyph_pixels
        );
        assert!(
            cyan_accent_pixels > 200,
            "Expected OxideStrap cyan region text and progress bar pixels, got {}",
            cyan_accent_pixels
        );
    }

    #[test]
    fn test_overlay_click_dismiss_smooth_fade_and_hover_pause() {
        let mut lc = OverlayLifecycle::new(4.5);
        assert_eq!(lc.step(0.15, false).unwrap().0, MAX_WINDOW_ALPHA);

        // Hovering pauses the hold timer
        let (_, ratio_before_hover) = lc.step(0.20, true).unwrap();
        let (_, ratio_during_hover) = lc.step(2.00, true).unwrap();
        assert!((ratio_before_hover - ratio_during_hover).abs() < 1e-5);

        // Clicking triggers smooth monotonic fade-out to zero and exit
        lc.trigger_click_dismiss();
        assert!(lc.is_dismissing());
        let mut prev_a = MAX_WINDOW_ALPHA;
        for _ in 0..4 {
            let (a, _) = lc.step(0.04, false).expect("still fading out");
            assert!(a < prev_a, "Alpha must decrease monotonically: {} vs {}", a, prev_a);
            prev_a = a;
        }
        assert!(lc.step(0.15, false).is_none(), "Dismiss fade must finish cleanly");
    }

    #[test]
    fn test_overlay_workarea_corner_positions() {
        let w = (OVERLAY_WIDTH * 1.0) as i32;
        let h = (OVERLAY_HEIGHT * 1.0) as i32;
        let (tr_x, tr_y) = compute_overlay_workarea_origin(0, 0, 1920, 1040, w, h, 1.0, crate::config::OverlayPosition::TopRight);
        let (tl_x, tl_y) = compute_overlay_workarea_origin(0, 0, 1920, 1040, w, h, 1.0, crate::config::OverlayPosition::TopLeft);
        let (br_x, br_y) = compute_overlay_workarea_origin(0, 0, 1920, 1040, w, h, 1.0, crate::config::OverlayPosition::BottomRight);
        let (bl_x, bl_y) = compute_overlay_workarea_origin(0, 0, 1920, 1040, w, h, 1.0, crate::config::OverlayPosition::BottomLeft);

        assert_eq!((tl_x, tl_y), (18, 18));
        assert_eq!(tr_x, 1920 - w - 18);
        assert_eq!(tr_y, 18);
        assert_eq!((br_x, br_y), (1920 - w - 18, 1040 - h - 18));
        assert_eq!((bl_x, bl_y), (18, 1040 - h - 18));
    }

    #[test]
    fn test_overlay_sakura_theme_renders_sakura_pink_accents_cleanly() {
        let img = render_banner_to_rgba_image_themed(
            "OxideStrap - Connected to Server",
            "Server Location: Tokyo, Japan\nServer IP: 128.116.30.33 | Ping: 24 ms",
            1.0,
            0.85,
            crate::config::UiTheme::JapaneseSakura,
            true,
        );
        let mut sakura_pink_pixels = 0usize;
        for px in img.pixels() {
            // Sakura accent pink & cherry blossom petals (high R, lower G, high B)
            if px[3] > 180 && px[0] > 200 && px[2] > 150 && px[0] > px[1].saturating_add(25) {
                sakura_pink_pixels += 1;
            }
        }
        assert!(
            sakura_pink_pixels > 250,
            "Expected visible Japanese Sakura pink accents & blossoms in HUD, got {}",
            sakura_pink_pixels
        );
    }

    #[test]
    fn test_high_ping_alert_threshold_and_rasterized_badge() {
        assert!(!is_high_ping_alert(Some(999), 0));
        assert!(!is_high_ping_alert(None, 150));
        assert!(!is_high_ping_alert(Some(120), 120));
        assert!(is_high_ping_alert(Some(121), 120));

        let alert_img = render_banner_to_rgba_image_with_options(
            "OxideStrap - Connected to Server",
            "Tokyo, Japan\nServer IP: 128.116.30.33 (210 ms)",
            1.0,
            0.85,
            OverlayOptions {
                high_ping_alert_threshold_ms: 150,
                ..Default::default()
            },
        );
        let mut red_alert_pixels = 0usize;
        for px in alert_img.pixels() {
            if px[3] > 200 && px[0] > 210 && px[1] < 110 && px[2] < 110 {
                red_alert_pixels += 1;
            }
        }
        assert!(
            red_alert_pixels > 80,
            "Expected red HIGH PING alert pixels in HUD, got {}",
            red_alert_pixels
        );
    }

    #[test]
    fn test_soft_texture_u8_sampling_preserves_nearest_and_bilinear_blending() {
        let tex = SoftTexture {
            width: 2,
            height: 2,
            pixels: vec![
                [255, 0, 0, 255],
                [0, 255, 0, 255],
                [0, 0, 255, 255],
                [255, 255, 255, 255],
            ],
            linear: true,
        };
        let center = tex.sample(0.5, 0.5);
        assert!((center[0] - 0.5).abs() < 1e-4);
        assert!((center[1] - 0.5).abs() < 1e-4);
        assert!((center[2] - 0.5).abs() < 1e-4);
        assert!((center[3] - 1.0).abs() < 1e-4);

        let nearest = SoftTexture {
            linear: false,
            ..tex
        };
        let top_left = nearest.sample(0.1, 0.1);
        assert_eq!(top_left, [1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn test_progress_bar_strip_updates_only_strip_and_clears_shrink_trail() {
        let w = 200usize;
        let h = 40usize;
        let mut base = vec![0u8; w * h * 4];
        for px in base.chunks_exact_mut(4) {
            // Premultiplied dark track BGRA (B=20, G=14, R=12, A=240)
            px.copy_from_slice(&[20, 14, 12, 240]);
        }
        let mut dst = base.clone();
        let bar_rect = egui::Rect::from_min_size(egui::pos2(10.0, 30.0), egui::vec2(180.0, 2.5));
        let cyan = egui::Color32::from_rgb(0, 210, 255);

        // Full bar fill (1.0)
        paint_progress_bar_strip_bgra(&base, &mut dst, w, h, 1.0, bar_rect, 1.0, cyan);

        // Pixels outside the strip (top 20 rows) must remain byte-for-byte untouched
        assert_eq!(&dst[0..(20 * w * 4)], &base[0..(20 * w * 4)]);
        // Pixel inside right half of bar (x=150, y=31) must now be cyan (B=255, G=210, R=0, A=255)
        let right_idx = (31 * w + 150) * 4;
        assert_eq!(&dst[right_idx..right_idx + 4], &[255, 210, 0, 255]);

        // Shrink to 0.5: right half must cleanly revert to base track with zero ghost trail
        paint_progress_bar_strip_bgra(&base, &mut dst, w, h, 1.0, bar_rect, 0.5, cyan);
        assert_eq!(&dst[right_idx..right_idx + 4], &[20, 14, 12, 240]);
        let left_idx = (31 * w + 40) * 4;
        assert_eq!(&dst[left_idx..left_idx + 4], &[255, 210, 0, 255]);

        // Premultiplied alpha invariant (B, G, R <= A) must hold for every pixel
        for px in dst.chunks_exact(4) {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        }
    }
}
