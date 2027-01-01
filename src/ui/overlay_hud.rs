use std::collections::HashMap;
use std::time::{Duration, Instant};
use eframe::egui;

pub const OVERLAY_WINDOW_TITLE: &str = "OxideStrap Notification HUD";
pub const OVERLAY_WINDOW_CLASS: &str = "OxideStrapEguiHudOverlayWnd";
pub const OVERLAY_WIDTH: f32 = 540.0;
pub const OVERLAY_HEIGHT: f32 = 178.0;
pub const DASHBOARD_HUD_CARD_HEIGHT: f32 = 112.0;
const OVERLAY_MARGIN_X: f32 = 18.0;
const OVERLAY_MARGIN_Y: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudRenderMode {
    #[default]
    FullBanner,
    DashboardInfoCardOnly,
}

impl HudRenderMode {
    pub const fn card_size(self) -> egui::Vec2 {
        match self {
            Self::FullBanner => egui::vec2(OVERLAY_WIDTH, OVERLAY_HEIGHT),
            Self::DashboardInfoCardOnly => egui::vec2(OVERLAY_WIDTH, DASHBOARD_HUD_CARD_HEIGHT),
        }
    }
}

const FADE_IN_SECS: f32 = 0.14;
const HOLD_SECS: f32 = 4.35;
const FADE_OUT_SECS: f32 = 0.36;
const CLICK_FADE_OUT_SECS: f32 = 0.22;
const MAX_WINDOW_ALPHA: u8 = 255;

#[derive(Debug, Clone, PartialEq)]
pub struct OverlayOptions {
    pub duration_secs: f32,
    pub position: crate::config::OverlayPosition,
    pub globe_style: crate::config::OverlayGlobeStyle,
    pub show_map: bool,
    pub map_custom_zoom: Option<f32>,
    pub show_state_borders: bool,
    pub show_grid_lines: bool,
    pub show_flags: bool,
    pub show_formal_country_name: bool,
    pub show_formal_state_name: bool,
    pub show_coordinates: bool,
    pub beacon_pulse_speed: f32,
    pub beacon_scale: f32,
    pub ui_language: crate::ui::i18n::AppLanguage,
    pub ui_theme: crate::config::UiTheme,
    pub custom_theme: Option<crate::config::CustomTheme>,
    pub theme_ambient_effects: bool,
    pub high_ping_alert_threshold_ms: u32,
    pub session_effect_seed: u64,
}

impl Default for OverlayOptions {
    fn default() -> Self {
        Self {
            duration_secs: HOLD_SECS,
            position: crate::config::OverlayPosition::TopRight,
            globe_style: crate::config::OverlayGlobeStyle::WorldGlobe,
            show_map: true,
            map_custom_zoom: None,
            show_state_borders: true,
            show_grid_lines: true,
            show_flags: true,
            show_formal_country_name: true,
            show_formal_state_name: true,
            show_coordinates: true,
            beacon_pulse_speed: 1.0,
            beacon_scale: 1.0,
            ui_language: crate::ui::i18n::AppLanguage::English,
            ui_theme: crate::config::UiTheme::OxideMidnight,
            custom_theme: None,
            theme_ambient_effects: true,
            high_ping_alert_threshold_ms: 150,
            session_effect_seed: 0,
        }
    }
}

impl OverlayOptions {
    pub fn from_config(cfg: &crate::config::AppConfig) -> Self {
        Self {
            duration_secs: cfg.overlay_duration_secs,
            position: cfg.overlay_position,
            globe_style: cfg.overlay_globe_style,
            show_map: cfg.overlay_show_map,
            map_custom_zoom: cfg.overlay_map_custom_zoom.map(|z| z.clamp(1.0, 12.0)),
            show_state_borders: cfg.overlay_show_state_borders,
            show_grid_lines: cfg.overlay_show_grid_lines,
            show_flags: cfg.overlay_show_flags,
            show_formal_country_name: cfg.overlay_show_formal_country_name,
            show_formal_state_name: cfg.overlay_show_formal_state_name,
            show_coordinates: cfg.overlay_show_coordinates,
            beacon_pulse_speed: cfg.overlay_beacon_pulse_speed.clamp(0.4, 2.5),
            beacon_scale: cfg.overlay_beacon_scale.clamp(0.7, 1.6),
            ui_language: crate::ui::i18n::effective_language(cfg),
            ui_theme: cfg.ui_theme,
            custom_theme: cfg.active_custom_theme().cloned(),
            theme_ambient_effects: cfg.theme_ambient_effects,
            high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
            session_effect_seed: 0,
        }
    }

    pub fn with_session_seed(mut self, seed: u64) -> Self {
        self.session_effect_seed = seed;
        self
    }

    pub fn globe_render_config(&self) -> crate::ui::globe_geo::GlobeRenderConfig {
        crate::ui::globe_geo::GlobeRenderConfig {
            style: self.globe_style,
            custom_zoom: self.map_custom_zoom.map(|z| z.clamp(1.0, 12.0)),
            show_state_borders: self.show_state_borders,
            show_grid_lines: self.show_grid_lines,
            pulse_speed: self.beacon_pulse_speed.clamp(0.4, 2.5),
            beacon_scale: self.beacon_scale.clamp(0.7, 1.6),
        }
    }
}

fn uses_volumetric_aurora(options: &OverlayOptions) -> Option<(u64, f32)> {
    if !options.theme_ambient_effects {
        return None;
    }
    if let Some(ref ct) = options.custom_theme {
        let clean = ct.sanitized();
        if clean.background_media.is_none()
            && clean.effect_style == crate::config::ThemeEffectStyle::AuroraCurtains
        {
            return Some((
                clean.seed ^ options.session_effect_seed,
                clean.effect_intensity,
            ));
        }
        None
    } else if options.ui_theme == crate::config::UiTheme::NordicAurora {
        let seed =
            crate::ui::themes::default_seed_for_theme(crate::config::UiTheme::NordicAurora)
                ^ options.session_effect_seed;
        Some((seed, 1.0))
    } else {
        None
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

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedOverlayBanner {
    pub kind: OverlayBannerKind,
    pub badge_text: &'static str,
    pub headline: String,
    pub detail: String,
    pub ping_ms: Option<u32>,
    pub coords: Option<(f32, f32)>,
    pub country_iso2: Option<[u8; 2]>,
    pub location_info: crate::ui::flag_assets::LocationDisplayInfo,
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
            let coords = crate::ui::globe_geo::resolve_banner_coordinates(&raw_loc, &ip_display);
            let country_iso2 =
                crate::ui::globe_geo::resolve_banner_country_iso2(&raw_loc, &ip_display, coords);
            let location_info =
                crate::ui::flag_assets::parse_location_hierarchy(&raw_loc, country_iso2);
            return Self {
                kind: OverlayBannerKind::ServerConnected,
                badge_text: "SERVER CONNECTED",
                headline: raw_loc,
                detail: ip_display,
                ping_ms,
                coords,
                country_iso2,
                location_info,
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
            coords: None,
            country_iso2: None,
            location_info: crate::ui::flag_assets::LocationDisplayInfo::default(),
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
            let ping_bytes = ping_trimmed.as_bytes();
            if ping_bytes.len() >= 5 && ping_bytes[..5].eq_ignore_ascii_case(b"ping:") {
                let after_ping = ping_trimmed[5..].trim();
                let after_bytes = after_ping.as_bytes();
                let ms_part = if after_bytes.len() >= 2
                    && after_bytes[after_bytes.len() - 2..].eq_ignore_ascii_case(b"ms")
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

fn truncate_to_pixel_width(
    painter: &egui::Painter,
    text: &str,
    font_id: &egui::FontId,
    max_width_px: f32,
) -> String {
    if text.is_empty() || !max_width_px.is_finite() || max_width_px <= 0.0 {
        return String::new();
    }
    let full_w = painter
        .layout_no_wrap(text.to_string(), font_id.clone(), egui::Color32::WHITE)
        .rect
        .width();
    if full_w <= max_width_px + 0.25 {
        return text.to_string();
    }

    const ELLIPSIS: &str = "...";
    let ellipsis_w = painter
        .layout_no_wrap(ELLIPSIS.to_string(), font_id.clone(), egui::Color32::WHITE)
        .rect
        .width();
    if ellipsis_w >= max_width_px {
        return String::new();
    }

    let boundaries: Vec<usize> = text
        .char_indices()
        .map(|(idx, _)| idx)
        .chain(std::iter::once(text.len()))
        .collect();

    // Pre-shaped Arabic strings from `i18n.rs` are visually reordered for egui so the beginning
    // of the sentence sits at the RIGHT end; truncate from the LEFT to preserve the start.
    let is_preshaped_rtl = text
        .chars()
        .any(|c| matches!(c, '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'));
    if is_preshaped_rtl {
        let mut lo = 0usize;
        let mut hi = boundaries.len().saturating_sub(1);
        let mut best = hi;

        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let tail = text[boundaries[mid]..].trim_start();
            let mut candidate = String::with_capacity(ELLIPSIS.len() + tail.len());
            candidate.push_str(ELLIPSIS);
            candidate.push_str(tail);
            let w = painter
                .layout_no_wrap(candidate, font_id.clone(), egui::Color32::WHITE)
                .rect
                .width();
            if w <= max_width_px {
                best = mid;
                if mid == 0 {
                    break;
                }
                hi = mid - 1;
            } else {
                lo = mid + 1;
            }
        }

        let tail = text[boundaries[best]..].trim_start();
        let mut out = String::with_capacity(ELLIPSIS.len() + tail.len());
        out.push_str(ELLIPSIS);
        out.push_str(tail);
        return out;
    }

    let mut lo = 0usize;
    let mut hi = boundaries.len().saturating_sub(1);
    let mut best = 0usize;

    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let byte_end = boundaries[mid];
        let mut candidate = String::with_capacity(byte_end + ELLIPSIS.len());
        candidate.push_str(text[..byte_end].trim_end());
        candidate.push_str(ELLIPSIS);
        let w = painter
            .layout_no_wrap(candidate, font_id.clone(), egui::Color32::WHITE)
            .rect
            .width();
        if w <= max_width_px {
            best = mid;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }

    let mut out = String::with_capacity(boundaries[best] + ELLIPSIS.len());
    out.push_str(text[..boundaries[best]].trim_end());
    out.push_str(ELLIPSIS);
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
    wrap_mode: egui::TextureWrapMode,
}

#[inline]
fn wrap_uv_coord(coord: f32, mode: egui::TextureWrapMode) -> f32 {
    if !coord.is_finite() {
        return 0.0;
    }
    match mode {
        egui::TextureWrapMode::ClampToEdge => coord.clamp(0.0, 1.0),
        egui::TextureWrapMode::Repeat => coord.rem_euclid(1.0),
        egui::TextureWrapMode::MirroredRepeat => {
            let m = coord.rem_euclid(2.0);
            if m <= 1.0 {
                m
            } else {
                (2.0 - m).clamp(0.0, 1.0)
            }
        }
    }
}

#[inline]
fn wrap_texel_index(idx: isize, len: usize, mode: egui::TextureWrapMode) -> usize {
    let len_i = len as isize;
    match mode {
        egui::TextureWrapMode::ClampToEdge => idx.clamp(0, len_i - 1) as usize,
        egui::TextureWrapMode::Repeat => idx.rem_euclid(len_i) as usize,
        egui::TextureWrapMode::MirroredRepeat => {
            let period = len_i * 2;
            let m = idx.rem_euclid(period);
            if m < len_i {
                m as usize
            } else {
                (period - 1 - m) as usize
            }
        }
    }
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
        let u = wrap_uv_coord(u, self.wrap_mode);
        let v = wrap_uv_coord(v, self.wrap_mode);

        if !self.linear || (self.width == 1 && self.height == 1) {
            let x = wrap_texel_index(
                (u * self.width as f32).floor() as isize,
                self.width,
                self.wrap_mode,
            );
            let y = wrap_texel_index(
                (v * self.height as f32).floor() as isize,
                self.height,
                self.wrap_mode,
            );
            return rgba8_to_norm(self.pixels[y * self.width + x]);
        }

        let fx = u * (self.width as f32) - 0.5;
        let fy = v * (self.height as f32) - 0.5;
        let x0_i = fx.floor() as isize;
        let y0_i = fy.floor() as isize;
        let tx = fx - (x0_i as f32);
        let ty = fy - (y0_i as f32);

        let x0 = wrap_texel_index(x0_i, self.width, self.wrap_mode);
        let x1 = wrap_texel_index(x0_i + 1, self.width, self.wrap_mode);
        let y0 = wrap_texel_index(y0_i, self.height, self.wrap_mode);
        let y1 = wrap_texel_index(y0_i + 1, self.height, self.wrap_mode);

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
    aurora_shell_scratch: Vec<u8>,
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
            aurora_shell_scratch: Vec::new(),
        }
    }

    /// Releases cached software textures and pixel scratch buffers back to the allocator.
    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.textures = HashMap::new();
        self.accum_fb = Vec::new();
        self.aurora_shell_scratch = Vec::new();
    }

    fn apply_textures_set(&mut self, set: &[(egui::TextureId, egui::epaint::ImageDelta)]) {
        for (tex_id, delta) in set {
            let [dw, dh] = delta.image.size();
            let linear = matches!(delta.options.magnification, egui::TextureFilter::Linear)
                || matches!(delta.options.minification, egui::TextureFilter::Linear);
            let wrap_mode = delta.options.wrap_mode;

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
                    existing.wrap_mode = wrap_mode;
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
                        wrap_mode,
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

    /// Zero-layout fast layered compositor for live animated HUD theme backdrops:
    /// Starts from pre-baked `shell_bgra` (solid rounded glass window fill), rasterizes ONLY
    /// the single untextured procedural `backdrop_mesh`, and premultiplied-alpha composites the
    /// pre-baked static `fg_overlay_bgra` (UI text, flags, borders, static globe) cleanly on top.
    pub fn compose_animated_backdrop_bgra(
        &mut self,
        shell_bgra: &[u8],
        backdrop_mesh: Option<&egui::epaint::Mesh>,
        fg_overlay_bgra: &[u8],
        phys_w: usize,
        phys_h: usize,
        ppp: f32,
        bgra_out: &mut [u8],
    ) {
        let pixel_count = phys_w.saturating_mul(phys_h);
        let byte_len = pixel_count.saturating_mul(4);
        if pixel_count == 0
            || shell_bgra.len() < byte_len
            || fg_overlay_bgra.len() < byte_len
            || bgra_out.len() < byte_len
        {
            return;
        }
        if self.accum_fb.len() != pixel_count {
            self.accum_fb.resize(pixel_count, [0.0; 4]);
        }
        const INV_255: f32 = 1.0 / 255.0;
        for (idx, dst) in self.accum_fb.iter_mut().enumerate() {
            let base = idx * 4;
            dst[0] = shell_bgra[base + 2] as f32 * INV_255;
            dst[1] = shell_bgra[base + 1] as f32 * INV_255;
            dst[2] = shell_bgra[base] as f32 * INV_255;
            dst[3] = shell_bgra[base + 3] as f32 * INV_255;
        }

        if let Some(mesh) = backdrop_mesh {
            if mesh.indices.len() >= 3 && !mesh.vertices.is_empty() {
                let max_x_bound = phys_w as isize;
                let max_y_bound = phys_h as isize;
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

                    let min_x = ((p0x.min(p1x).min(p2x) - 0.5).floor() as isize).clamp(0, max_x_bound);
                    let max_x = ((p0x.max(p1x).max(p2x) + 0.5).ceil() as isize).clamp(0, max_x_bound);
                    let min_y = ((p0y.min(p1y).min(p2y) - 0.5).floor() as isize).clamp(0, max_y_bound);
                    let max_y = ((p0y.max(p1y).max(p2y) + 0.5).ceil() as isize).clamp(0, max_y_bound);
                    if min_x >= max_x || min_y >= max_y {
                        continue;
                    }

                    let c0 = color32_to_norm(v0.color);
                    let c1 = color32_to_norm(v1.color);
                    let c2 = color32_to_norm(v2.color);
                    let uniform_color = v0.color == v1.color && v1.color == v2.color;

                    for py_i in min_y..max_y {
                        let py = py_i as f32 + 0.5;
                        let row_off = (py_i as usize) * phys_w;
                        for px_i in min_x..max_x {
                            let px = px_i as f32 + 0.5;
                            let w0 = edge_fn(p1x, p1y, p2x, p2y, px, py) * inv_area;
                            let w1 = edge_fn(p2x, p2y, p0x, p0y, px, py) * inv_area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -1e-5 || w1 < -1e-5 || w2 < -1e-5 {
                                continue;
                            }
                            let src = if uniform_color {
                                c0
                            } else {
                                [
                                    (c0[0] * w0 + c1[0] * w1 + c2[0] * w2).clamp(0.0, 1.0),
                                    (c0[1] * w0 + c1[1] * w1 + c2[1] * w2).clamp(0.0, 1.0),
                                    (c0[2] * w0 + c1[2] * w1 + c2[2] * w2).clamp(0.0, 1.0),
                                    (c0[3] * w0 + c1[3] * w1 + c2[3] * w2).clamp(0.0, 1.0),
                                ]
                            };
                            if src[3] <= (0.5 / 255.0) {
                                continue;
                            }
                            let dst = &mut self.accum_fb[row_off + (px_i as usize)];
                            // Respect rounded outer shell silhouette so zero alpha ever leaks past corners
                            let mask = dst[3];
                            if mask <= (0.5 / 255.0) {
                                continue;
                            }
                            let sa = src[3] * mask;
                            let inv = 1.0 - sa;
                            dst[0] = (src[0] * mask + dst[0] * inv).min(mask);
                            dst[1] = (src[1] * mask + dst[1] * inv).min(mask);
                            dst[2] = (src[2] * mask + dst[2] * inv).min(mask);
                        }
                    }
                }
            }
        }

        // Composite pre-baked foreground UI + static globe over animated backdrop and pack BGRA
        for (idx, dst) in self.accum_fb.iter().enumerate() {
            let base = idx * 4;
            let fa_u8 = fg_overlay_bgra[base + 3];
            let (or, og, ob, oa) = if fa_u8 == 0 {
                (dst[0], dst[1], dst[2], dst[3])
            } else if fa_u8 == 255 {
                (
                    fg_overlay_bgra[base + 2] as f32 * INV_255,
                    fg_overlay_bgra[base + 1] as f32 * INV_255,
                    fg_overlay_bgra[base] as f32 * INV_255,
                    1.0,
                )
            } else {
                let fr = fg_overlay_bgra[base + 2] as f32 * INV_255;
                let fg = fg_overlay_bgra[base + 1] as f32 * INV_255;
                let fb = fg_overlay_bgra[base] as f32 * INV_255;
                let fa = fa_u8 as f32 * INV_255;
                let inv = 1.0 - fa;
                (
                    fr + dst[0] * inv,
                    fg + dst[1] * inv,
                    fb + dst[2] * inv,
                    fa + dst[3] * inv,
                )
            };
            let a = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
            let r = ((or * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
            let g = ((og * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
            let b = ((ob * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
            bgra_out[base] = b;
            bgra_out[base + 1] = g;
            bgra_out[base + 2] = r;
            bgra_out[base + 3] = a;
        }
    }

    /// Layered animated backdrop compositor supporting both procedural mesh themes and the
    /// pixel-continuous 3D volumetric raymarched Nordic Aurora (`composite_volumetric_aurora_into_bgra`)
    /// with strict rounded-corner alpha masking and premultiplied foreground UI compositing.
    pub fn compose_animated_backdrop_bgra_with_options(
        &mut self,
        shell_bgra: &[u8],
        backdrop_mesh: Option<&egui::epaint::Mesh>,
        fg_overlay_bgra: &[u8],
        phys_w: usize,
        phys_h: usize,
        ppp: f32,
        options: &OverlayOptions,
        anim_secs: f64,
        bgra_out: &mut [u8],
    ) {
        if let Some((seed, intensity)) = uses_volumetric_aurora(options) {
            let pixel_count = phys_w.saturating_mul(phys_h);
            let byte_len = pixel_count.saturating_mul(4);
            if pixel_count == 0
                || shell_bgra.len() < byte_len
                || fg_overlay_bgra.len() < byte_len
                || bgra_out.len() < byte_len
            {
                return;
            }
            if self.aurora_shell_scratch.len() != byte_len {
                self.aurora_shell_scratch.resize(byte_len, 0);
            }
            self.aurora_shell_scratch[..byte_len].copy_from_slice(&shell_bgra[..byte_len]);
            crate::ui::aurora_volumetric::composite_volumetric_aurora_into_bgra(
                &mut self.aurora_shell_scratch[..byte_len],
                phys_w,
                phys_h,
                anim_secs,
                seed,
                intensity,
            );

            const INV_255: f32 = 1.0 / 255.0;
            for i in 0..pixel_count {
                let base = i * 4;
                let fa_u8 = fg_overlay_bgra[base + 3];
                if fa_u8 == 0 {
                    bgra_out[base..base + 4]
                        .copy_from_slice(&self.aurora_shell_scratch[base..base + 4]);
                } else if fa_u8 == 255 {
                    bgra_out[base..base + 4].copy_from_slice(&fg_overlay_bgra[base..base + 4]);
                } else {
                    let fb = fg_overlay_bgra[base] as f32 * INV_255;
                    let fg = fg_overlay_bgra[base + 1] as f32 * INV_255;
                    let fr = fg_overlay_bgra[base + 2] as f32 * INV_255;
                    let fa = fa_u8 as f32 * INV_255;
                    let inv = 1.0 - fa;
                    let db = self.aurora_shell_scratch[base] as f32 * INV_255;
                    let dg = self.aurora_shell_scratch[base + 1] as f32 * INV_255;
                    let dr = self.aurora_shell_scratch[base + 2] as f32 * INV_255;
                    let da = self.aurora_shell_scratch[base + 3] as f32 * INV_255;
                    let oa = (fa + da * inv).clamp(0.0, 1.0);
                    let a = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
                    let r = (((fr + dr * inv) * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
                    let g = (((fg + dg * inv) * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
                    let b = (((fb + db * inv) * 255.0).round().clamp(0.0, 255.0) as u8).min(a);
                    bgra_out[base] = b;
                    bgra_out[base + 1] = g;
                    bgra_out[base + 2] = r;
                    bgra_out[base + 3] = a;
                }
            }
            return;
        }

        self.compose_animated_backdrop_bgra(
            shell_bgra,
            backdrop_mesh,
            fg_overlay_bgra,
            phys_w,
            phys_h,
            ppp,
            bgra_out,
        );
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
    country_flag_tex: Option<(String, u32, u32, egui::TextureHandle)>,
    subdiv_flag_tex: Option<(String, u32, u32, egui::TextureHandle)>,
    globe_cfg: crate::ui::globe_geo::GlobeRenderConfig,
    show_map: bool,
    show_flags: bool,
    show_formal_country_name: bool,
    show_formal_state_name: bool,
    show_coordinates: bool,
    ui_language: crate::ui::i18n::AppLanguage,
    ui_theme: crate::config::UiTheme,
    custom_theme: Option<crate::config::CustomTheme>,
    theme_ambient_effects: bool,
    session_effect_seed: u64,
    high_ping_alert_threshold_ms: u32,
    render_mode: HudRenderMode,
    last_progress_bar_rect: Option<egui::Rect>,
    last_globe_rect: Option<egui::Rect>,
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
        Self::new_with_options(
            banner,
            OverlayOptions {
                ui_theme,
                theme_ambient_effects,
                ..Default::default()
            },
        )
    }

    pub fn new_with_options(banner: ParsedOverlayBanner, options: OverlayOptions) -> Self {
        Self::new_with_options_and_mode(banner, options, HudRenderMode::FullBanner)
    }

    pub fn new_with_options_and_mode(
        banner: ParsedOverlayBanner,
        options: OverlayOptions,
        render_mode: HudRenderMode,
    ) -> Self {
        let globe_cfg = options.globe_render_config();
        Self {
            banner,
            icon_tex: None,
            cached_icon_ppp: 0.0,
            country_flag_tex: None,
            subdiv_flag_tex: None,
            globe_cfg,
            show_map: options.show_map,
            show_flags: options.show_flags,
            show_formal_country_name: options.show_formal_country_name,
            show_formal_state_name: options.show_formal_state_name,
            show_coordinates: options.show_coordinates,
            ui_language: options.ui_language,
            ui_theme: options.ui_theme,
            custom_theme: options.custom_theme,
            theme_ambient_effects: options.theme_ambient_effects,
            session_effect_seed: options.session_effect_seed,
            high_ping_alert_threshold_ms: options.high_ping_alert_threshold_ms,
            render_mode,
            last_progress_bar_rect: None,
            last_globe_rect: None,
        }
    }

    fn flag_draw_width(info: Option<(egui::TextureId, u32, u32)>, height_pt: f32) -> f32 {
        match info {
            Some((_, fw, fh)) => height_pt * (fw as f32 / fh.max(1) as f32).clamp(0.5, 3.0),
            None => 0.0,
        }
    }

    fn localized_ip_text<'a>(detail: &'a str, lang: crate::ui::i18n::AppLanguage) -> &'a str {
        if detail.eq_ignore_ascii_case("Unavailable") {
            crate::ui::i18n::tr_str(lang, "Unavailable")
        } else {
            detail
        }
    }

    fn ensure_flag_texture(
        ctx: &egui::Context,
        slot: &mut Option<(String, u32, u32, egui::TextureHandle)>,
        code_opt: Option<&str>,
        tex_prefix: &str,
    ) -> Option<(egui::TextureId, u32, u32)> {
        let code = code_opt?;
        if let Some((ref cached_code, w, h, ref handle)) = slot {
            if cached_code == code {
                return Some((handle.id(), *w, *h));
            }
        }
        let (w, h, rgba) = crate::ui::flag_assets::get_flag_rgba(code)?;
        let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        let handle = ctx.load_texture(
            format!("{}_{}", tex_prefix, code),
            img,
            egui::TextureOptions::LINEAR,
        );
        let id = handle.id();
        *slot = Some((code.to_string(), w, h, handle));
        Some((id, w, h))
    }

    /// Renders a flag at its exact authentic native aspect ratio (`width = height * native_w / native_h`)
    /// so flags are never stretched or forced into fixed squares.
    fn render_native_flag(
        ui: &mut egui::Ui,
        tex_id: egui::TextureId,
        native_w: u32,
        native_h: u32,
        height_pt: f32,
        border_color: egui::Color32,
    ) {
        let aspect = (native_w as f32 / native_h.max(1) as f32).clamp(0.5, 3.0);
        let draw_size = egui::vec2(height_pt * aspect, height_pt);
        let resp = ui.add(egui::Image::new((tex_id, draw_size)).rounding(1.0));
        ui.painter().rect_stroke(
            resp.rect,
            1.0,
            egui::Stroke::new(0.6_f32, border_color),
        );
    }

    pub(crate) fn active_palette(&self) -> crate::ui::themes::ThemePalette {
        if let Some(ref ct) = self.custom_theme {
            crate::ui::themes::ThemePalette::from_custom(ct)
        } else {
            crate::ui::themes::ThemePalette::for_theme(self.ui_theme)
        }
    }

    pub(crate) fn globe_theme_colors(&self) -> crate::ui::globe_geo::GlobeThemeColors {
        let palette = self.active_palette();
        let high_ping =
            is_high_ping_alert(self.banner.ping_ms, self.high_ping_alert_threshold_ms);
        crate::ui::globe_geo::GlobeThemeColors::from_palette(&palette, high_ping)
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
        Self::run_with_options(title, message, OverlayOptions::from_config(&cfg))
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

    fn render_high_ping_alert_pill(ui: &mut egui::Ui, label: &str) {
        let badge_frame = egui::Frame::none()
            .fill(egui::Color32::from_rgb(130, 24, 34))
            .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 90, 90)))
            .rounding(4.0)
            .inner_margin(egui::Margin::symmetric(6.0, 2.0));
        badge_frame.show(ui, |ui| {
            ui.label(
                egui::RichText::new(label)
                    .size(10.5)
                    .color(egui::Color32::from_rgb(255, 225, 225))
                    .strong(),
            );
        });
    }

    fn resolve_status_pill_content(
        banner: &ParsedOverlayBanner,
        high_ping_alert_threshold_ms: u32,
        palette: &crate::ui::themes::ThemePalette,
        lang: crate::ui::i18n::AppLanguage,
    ) -> (egui::Color32, String) {
        let high_ping = is_high_ping_alert(banner.ping_ms, high_ping_alert_threshold_ms);
        match banner.ping_ms {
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
                    crate::ui::i18n::tr(lang, crate::ui::i18n::UiKey::HudStatusInGame).to_string(),
                ),
                OverlayBannerKind::UpdateAvailable => (
                    egui::Color32::from_rgb(255, 200, 80),
                    crate::ui::i18n::tr(lang, crate::ui::i18n::UiKey::HudStatusUpdate).to_string(),
                ),
                OverlayBannerKind::Generic => (
                    palette.accent_primary,
                    crate::ui::i18n::tr(lang, crate::ui::i18n::UiKey::HudStatusActive).to_string(),
                ),
            },
        }
    }

    fn render_status_pill(
        ui: &mut egui::Ui,
        banner: &ParsedOverlayBanner,
        high_ping_alert_threshold_ms: u32,
        palette: &crate::ui::themes::ThemePalette,
        lang: crate::ui::i18n::AppLanguage,
    ) {
        let high_ping = is_high_ping_alert(banner.ping_ms, high_ping_alert_threshold_ms);
        let (dot_color, status_label) =
            Self::resolve_status_pill_content(banner, high_ping_alert_threshold_ms, palette, lang);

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

    fn render_subdivision_and_city_row(
        ui: &mut egui::Ui,
        sub_display: Option<&str>,
        city_name: Option<&str>,
        subdiv_flag_info: Option<(egui::TextureId, u32, u32)>,
        flag_border: egui::Color32,
        palette: &crate::ui::themes::ThemePalette,
        row_width: f32,
    ) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mut avail_w = row_width.max(0.0);
            if let Some((tex_id, fw, fh)) = subdiv_flag_info {
                Self::render_native_flag(ui, tex_id, fw, fh, 11.5, flag_border);
                avail_w = (avail_w - Self::flag_draw_width(Some((tex_id, fw, fh)), 11.5) - 6.0)
                    .max(0.0);
            }
            let text_font = egui::FontId::proportional(11.4);
            match (sub_display, city_name) {
                (Some(sub), Some(city)) => {
                    let sep_w = ui
                        .painter()
                        .layout_no_wrap(
                            "|".to_string(),
                            egui::FontId::proportional(11.0),
                            palette.text_muted,
                        )
                        .rect
                        .width()
                        + 12.0;
                    let text_budget = (avail_w - sep_w).max(0.0);
                    let city_raw_w = ui
                        .painter()
                        .layout_no_wrap(city.to_string(), text_font.clone(), palette.text_primary)
                        .rect
                        .width();
                    let city_cap = city_raw_w.min(text_budget * 0.42);
                    let city_fit = truncate_to_pixel_width(ui.painter(), city, &text_font, city_cap);
                    let city_actual_w = ui
                        .painter()
                        .layout_no_wrap(city_fit.clone(), text_font.clone(), palette.text_primary)
                        .rect
                        .width();
                    let sub_cap = (text_budget - city_actual_w).max(0.0);
                    let sub_fit = truncate_to_pixel_width(ui.painter(), sub, &text_font, sub_cap);

                    let has_sub = !sub_fit.is_empty();
                    if has_sub {
                        ui.label(
                            egui::RichText::new(sub_fit)
                                .size(11.4)
                                .color(palette.text_primary)
                                .strong(),
                        );
                    }
                    if !city_fit.is_empty() {
                        if has_sub {
                            ui.label(
                                egui::RichText::new("|")
                                    .size(11.0)
                                    .color(palette.text_muted),
                            );
                        }
                        ui.label(
                            egui::RichText::new(city_fit)
                                .size(11.4)
                                .color(palette.text_primary),
                        );
                    }
                }
                (Some(sub), None) => {
                    let sub_fit = truncate_to_pixel_width(ui.painter(), sub, &text_font, avail_w);
                    if !sub_fit.is_empty() {
                        ui.label(
                            egui::RichText::new(sub_fit)
                                .size(11.4)
                                .color(palette.text_primary)
                                .strong(),
                        );
                    }
                }
                (None, Some(city)) => {
                    let city_fit = truncate_to_pixel_width(ui.painter(), city, &text_font, avail_w);
                    if !city_fit.is_empty() {
                        ui.label(
                            egui::RichText::new(city_fit)
                                .size(11.4)
                                .color(palette.text_primary),
                        );
                    }
                }
                (None, None) => {}
            }
        });
    }

    #[allow(dead_code)]
    pub fn render_contents(&mut self, ctx: &egui::Context, remaining_ratio: f32, is_hovered: bool) {
        let petal_phase = ((1.0 - remaining_ratio.clamp(0.0, 1.0)) * 3.0) as f64 + 0.6;
        self.render_contents_layer(ctx, remaining_ratio, is_hovered, true, petal_phase);
    }

    fn render_dashboard_info_card_layer(
        &mut self,
        ctx: &egui::Context,
        paint_outer_shell: bool,
        anim_secs: f64,
    ) {
        self.last_globe_rect = None;
        self.last_progress_bar_rect = None;
        let palette = self.active_palette();
        let high_ping = is_high_ping_alert(self.banner.ping_ms, self.high_ping_alert_threshold_ms);
        let card_border = if high_ping {
            egui::Color32::from_rgb(255, 90, 90)
        } else {
            palette.card_border
        };

        if paint_outer_shell {
            if let Some(ref ct) = self.custom_theme {
                let _ = crate::ui::style::StyleManager::paint_window_outer_frame_custom_with_seed(
                    ctx,
                    false,
                    ct,
                    self.theme_ambient_effects,
                    anim_secs,
                    self.session_effect_seed,
                );
            } else {
                crate::ui::style::StyleManager::paint_window_outer_frame_themed_with_seed(
                    ctx,
                    false,
                    self.ui_theme,
                    self.theme_ambient_effects,
                    anim_secs,
                    self.session_effect_seed,
                );
            }
        }
        let inset_rect = ctx
            .screen_rect()
            .shrink(crate::ui::style::StyleManager::WINDOW_BORDER_INSET);
        let rounding = egui::Rounding::same(crate::ui::style::StyleManager::WINDOW_ROUNDING);
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("oxide_dashboard_hud_card_border"),
        ))
        .rect_stroke(inset_rect, rounding, egui::Stroke::new(1.0_f32, card_border));

        let country_flag_info = if self.show_flags {
            Self::ensure_flag_texture(
                ctx,
                &mut self.country_flag_tex,
                self.banner.location_info.country_flag_code.as_deref(),
                "hud_country_flag",
            )
        } else {
            None
        };
        let subdiv_flag_info = if self.show_flags {
            Self::ensure_flag_texture(
                ctx,
                &mut self.subdiv_flag_tex,
                self.banner.location_info.subdivision_flag_code.as_deref(),
                "hud_subdiv_flag",
            )
        } else {
            None
        };
        let flag_border = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 64);

        let central_frame = egui::Frame::none().inner_margin(egui::Margin {
            left: 9.0,
            right: 9.0,
            top: 8.0,
            bottom: 8.0,
        });

        let hud_card_fill = egui::Color32::from_rgba_unmultiplied(
            palette.swatch[0].r().saturating_add(8),
            palette.swatch[0].g().saturating_add(10),
            palette.swatch[0].b().saturating_add(14),
            168,
        );
        let inner_border = egui::Color32::from_rgba_unmultiplied(
            card_border.r(),
            card_border.g(),
            card_border.b(),
            165,
        );
        let card_frame = egui::Frame::none()
            .fill(hud_card_fill)
            .stroke(egui::Stroke::new(1.0_f32, inner_border))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(12.0, 9.0));

        egui::CentralPanel::default().frame(central_frame).show(ctx, |ui| {
            card_frame.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let loc = &self.banner.location_info;
                let country_label = if self.show_formal_country_name {
                    loc.country_formal_name
                        .as_deref()
                        .or(loc.country_short_name.as_deref())
                } else {
                    loc.country_short_name
                        .as_deref()
                        .or(loc.country_formal_name.as_deref())
                };
                let raw_country = country_label.unwrap_or(&self.banner.headline);
                let has_sub_row = loc.subdivision_name.is_some() || loc.city_name.is_some();
                let stack_top_pad: f32 = if has_sub_row { 2.0 } else { 11.0 };

                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 78.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if self.show_map {
                            let (globe_rect, _) = ui.allocate_exact_size(
                                egui::vec2(76.0, 76.0),
                                egui::Sense::hover(),
                            );
                            self.last_globe_rect = Some(globe_rect);
                        }

                        let stack_w = ui.available_width().max(120.0);
                        ui.vertical(|ui| {
                            ui.set_width(stack_w);
                            ui.spacing_mut().item_spacing.y = 2.5;
                            if stack_top_pad > 0.5 {
                                ui.add_space(stack_top_pad);
                            }

                            // Row 1: Green dot + Country Flag + Formal Country Name + Right-Aligned Ping
                            let (ping_text, ping_color) = match self.banner.ping_ms {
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
                                    (format!("{} ms", ms), color)
                                }
                                None => (
                                    crate::ui::i18n::tr_str(self.ui_language, "Measuring...")
                                        .to_string(),
                                    palette.text_muted,
                                ),
                            };
                            let ping_font = egui::FontId::proportional(11.4);
                            let ping_w = ui
                                .painter()
                                .layout_no_wrap(ping_text.clone(), ping_font, ping_color)
                                .rect
                                .width();
                            let flag_w = if country_flag_info.is_some() {
                                Self::flag_draw_width(country_flag_info, 13.0) + 6.0
                            } else {
                                0.0
                            };
                            let country_font = egui::FontId::proportional(12.2);
                            let country_max_w =
                                (stack_w - 8.0 - 6.0 - flag_w - ping_w - 14.0).max(60.0);
                            let country_fit = truncate_to_pixel_width(
                                ui.painter(),
                                raw_country,
                                &country_font,
                                country_max_w,
                            );

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let (dot_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(8.0, 8.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(
                                    dot_rect.center(),
                                    3.5,
                                    egui::Color32::from_rgb(80, 220, 120),
                                );
                                if let Some((tex_id, fw, fh)) = country_flag_info {
                                    Self::render_native_flag(
                                        ui,
                                        tex_id,
                                        fw,
                                        fh,
                                        13.0,
                                        flag_border,
                                    );
                                }
                                ui.label(
                                    egui::RichText::new(country_fit)
                                        .size(12.2)
                                        .color(palette.accent_primary)
                                        .strong(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(ping_text)
                                                .size(11.4)
                                                .color(ping_color)
                                                .strong(),
                                        );
                                    },
                                );
                            });

                            // Row 2: State/Province Flag + Formal State/Province Name | City
                            if has_sub_row {
                                let sub_display = if self.show_formal_state_name {
                                    loc.subdivision_formal_name
                                        .as_deref()
                                        .or(loc.subdivision_name.as_deref())
                                } else {
                                    loc.subdivision_name
                                        .as_deref()
                                        .or(loc.subdivision_formal_name.as_deref())
                                };
                                Self::render_subdivision_and_city_row(
                                    ui,
                                    sub_display,
                                    loc.city_name.as_deref(),
                                    subdiv_flag_info,
                                    flag_border,
                                    &palette,
                                    stack_w,
                                );
                            }

                            // Row 3: Server IP value ONLY in monospace (no "Server IP:" prefix label)
                            let ip_raw = Self::localized_ip_text(&self.banner.detail, self.ui_language);
                            let is_hidden = self.banner.detail.contains("Hidden")
                                || self.banner.detail.eq_ignore_ascii_case("Unavailable");
                            let ip_color = if is_hidden {
                                palette.text_muted
                            } else {
                                palette.text_primary
                            };
                            let ip_font = egui::FontId::monospace(11.0);
                            let ip_fit =
                                truncate_to_pixel_width(ui.painter(), ip_raw, &ip_font, stack_w);
                            ui.label(egui::RichText::new(ip_fit).font(ip_font).color(ip_color));

                            // Row 4: Coordinates only (no dismiss hint, no buttons, no countdown bar)
                            if self.show_coordinates {
                                let coord_raw = match self.banner.coords {
                                    Some((lat, lon)) => {
                                        crate::ui::globe_geo::format_coords_compact(lat, lon)
                                    }
                                    None => crate::ui::i18n::tr(
                                        self.ui_language,
                                        crate::ui::i18n::UiKey::HudGlobalEdge,
                                    )
                                    .to_string(),
                                };
                                let coord_font = egui::FontId::monospace(10.0);
                                let coord_fit = truncate_to_pixel_width(
                                    ui.painter(),
                                    &coord_raw,
                                    &coord_font,
                                    stack_w,
                                );
                                ui.label(
                                    egui::RichText::new(coord_fit)
                                        .font(coord_font)
                                        .color(palette.text_muted),
                                );
                            }
                        });
                    },
                );
            });
        });
    }

    /// Renders either the complete HUD card (`paint_outer_shell = true`) or ONLY the transparent
    /// foreground layer (`paint_outer_shell = false`, including the outer 1px border, header,
    /// inner glass card, flags, and text) so animated backdrop meshes composite cleanly underneath
    /// at 30 FPS with zero per-frame egui layout work.
    pub(crate) fn render_contents_layer(
        &mut self,
        ctx: &egui::Context,
        remaining_ratio: f32,
        is_hovered: bool,
        paint_outer_shell: bool,
        anim_secs: f64,
    ) {
        if self.render_mode == HudRenderMode::DashboardInfoCardOnly {
            self.render_dashboard_info_card_layer(ctx, paint_outer_shell, anim_secs);
            return;
        }

        self.last_globe_rect = None;
        let palette = self.active_palette();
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

        if paint_outer_shell {
            if let Some(ref ct) = self.custom_theme {
                let _ = crate::ui::style::StyleManager::paint_window_outer_frame_custom_with_seed(
                    ctx,
                    false,
                    ct,
                    self.theme_ambient_effects,
                    anim_secs,
                    self.session_effect_seed,
                );
            } else {
                crate::ui::style::StyleManager::paint_window_outer_frame_themed_with_seed(
                    ctx,
                    false,
                    self.ui_theme,
                    self.theme_ambient_effects,
                    anim_secs,
                    self.session_effect_seed,
                );
            }
        } else {
            // Paint crisp outer 1px window border on the foreground layer so it sits cleanly above the animated backdrop
            let inset_rect = ctx
                .screen_rect()
                .shrink(crate::ui::style::StyleManager::WINDOW_BORDER_INSET);
            let rounding = egui::Rounding::same(crate::ui::style::StyleManager::WINDOW_ROUNDING);
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("oxide_window_outer_border"),
            ))
            .rect_stroke(
                inset_rect,
                rounding,
                egui::Stroke::new(1.0_f32, palette.window_border),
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
            let header_w = ui.available_width().max(240.0);
            let (_, status_preview_label) = Self::resolve_status_pill_content(
                &self.banner,
                self.high_ping_alert_threshold_ms,
                &palette,
                self.ui_language,
            );
            let status_text_w = ui
                .painter()
                .layout_no_wrap(
                    status_preview_label,
                    egui::FontId::proportional(11.0),
                    palette.text_primary,
                )
                .rect
                .width();
            let brand_text_w = ui
                .painter()
                .layout_no_wrap(
                    "OXIDESTRAP".to_string(),
                    crate::ui::style::StyleManager::title_font(14.5),
                    palette.title_color,
                )
                .rect
                .width();
            let brand_w = 1.0 + 19.0 + 3.0 + brand_text_w + 14.0;
            let right_w = 24.0 + 4.0 + status_text_w + 5.0 + 8.0 + 16.0 + 10.0;
            let avail_badges_w = (header_w - brand_w - right_w).max(56.0);

            let badge_font = egui::FontId::proportional(10.5);
            let badge_label = match self.banner.kind {
                OverlayBannerKind::ServerConnected => crate::ui::i18n::tr(
                    self.ui_language,
                    crate::ui::i18n::UiKey::HudBadgeServerConnected,
                ),
                OverlayBannerKind::UpdateAvailable => crate::ui::i18n::tr(
                    self.ui_language,
                    crate::ui::i18n::UiKey::HudBadgeUpdateAvailable,
                ),
                OverlayBannerKind::Generic => crate::ui::i18n::tr(
                    self.ui_language,
                    crate::ui::i18n::UiKey::HudBadgeSystemAlert,
                ),
            };
            let (badge_fit, high_ping_fit) = if high_ping {
                let hp_label = crate::ui::i18n::tr(
                    self.ui_language,
                    crate::ui::i18n::UiKey::HudBadgeHighPing,
                );
                let b_raw_w = ui
                    .painter()
                    .layout_no_wrap(
                        badge_label.to_string(),
                        badge_font.clone(),
                        palette.pill_text,
                    )
                    .rect
                    .width();
                let hp_raw_w = ui
                    .painter()
                    .layout_no_wrap(hp_label.to_string(), badge_font.clone(), palette.pill_text)
                    .rect
                    .width();
                if (b_raw_w + 14.0) + 6.0 + (hp_raw_w + 14.0) <= avail_badges_w {
                    (badge_label.to_string(), Some(hp_label.to_string()))
                } else {
                    let hp_cap = ((avail_badges_w * 0.36) - 14.0).clamp(32.0, hp_raw_w);
                    let hp_str =
                        truncate_to_pixel_width(ui.painter(), hp_label, &badge_font, hp_cap);
                    let hp_actual_w = ui
                        .painter()
                        .layout_no_wrap(hp_str.clone(), badge_font.clone(), palette.pill_text)
                        .rect
                        .width();
                    let b_cap = (avail_badges_w - (hp_actual_w + 14.0) - 6.0 - 14.0).max(40.0);
                    let b_str =
                        truncate_to_pixel_width(ui.painter(), badge_label, &badge_font, b_cap);
                    (b_str, Some(hp_str))
                }
            } else {
                let b_cap = (avail_badges_w - 14.0).max(48.0);
                (
                    truncate_to_pixel_width(ui.painter(), badge_label, &badge_font, b_cap),
                    None,
                )
            };

            ui.horizontal(|ui| {
                ui.add_space(1.0);
                ui.image((icon_id, egui::vec2(19.0, 19.0)));
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("OXIDESTRAP")
                        .font(crate::ui::style::StyleManager::title_font(14.5))
                        .color(palette.title_color),
                );
                Self::render_menu_blue_pill(ui, &badge_fit, &palette);
                if let Some(ref hp_str) = high_ping_fit {
                    Self::render_high_ping_alert_pill(ui, hp_str);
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
                    Self::render_status_pill(
                        ui,
                        &self.banner,
                        self.high_ping_alert_threshold_ms,
                        &palette,
                        self.ui_language,
                    );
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
            // Translucent smoked glass inner panel so live animated theme backdrops shine cleanly behind it
            let hud_card_fill = egui::Color32::from_rgba_unmultiplied(
                palette.swatch[0].r().saturating_add(8),
                palette.swatch[0].g().saturating_add(10),
                palette.swatch[0].b().saturating_add(14),
                172,
            );
            let card_frame = egui::Frame::none()
                .fill(hud_card_fill)
                .stroke(egui::Stroke::new(1.0_f32, card_border))
                .rounding(egui::Rounding::same(6.0))
                .inner_margin(egui::Margin::symmetric(12.0, 10.0));

            let country_flag_info = if self.show_flags {
                Self::ensure_flag_texture(
                    ctx,
                    &mut self.country_flag_tex,
                    self.banner.location_info.country_flag_code.as_deref(),
                    "hud_country_flag",
                )
            } else {
                None
            };
            let subdiv_flag_info = if self.show_flags {
                Self::ensure_flag_texture(
                    ctx,
                    &mut self.subdiv_flag_tex,
                    self.banner.location_info.subdivision_flag_code.as_deref(),
                    "hud_subdiv_flag",
                )
            } else {
                None
            };
            let flag_border = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 64);

            card_frame.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match self.banner.kind {
                    OverlayBannerKind::ServerConnected => {
                        let loc = &self.banner.location_info;
                        let country_label = if self.show_formal_country_name {
                            loc.country_formal_name
                                .as_deref()
                                .or(loc.country_short_name.as_deref())
                        } else {
                            loc.country_short_name
                                .as_deref()
                                .or(loc.country_formal_name.as_deref())
                        };
                        let raw_primary = country_label.unwrap_or(&self.banner.headline);
                        let has_sub_row =
                            loc.subdivision_name.is_some() || loc.city_name.is_some();

                        // Fixed symmetric row height guarantees the 74x74pt circular globe and
                        // right-hand info stack share identical top/bottom/left card breathing room.
                        let row_h: f32 = if self.show_map { 76.0 } else { 72.0 };
                        let stack_top_pad: f32 = if has_sub_row { 1.0 } else { 10.0 };

                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), row_h),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                if self.show_map {
                                    let (globe_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(74.0, 74.0),
                                        egui::Sense::hover(),
                                    );
                                    self.last_globe_rect = Some(globe_rect);
                                }

                                let stack_w = ui.available_width().max(120.0);
                                ui.vertical(|ui| {
                                    ui.set_width(stack_w);
                                    ui.spacing_mut().item_spacing.y = 2.5;
                                    if stack_top_pad > 0.5 {
                                        ui.add_space(stack_top_pad);
                                    }

                                    // Row 1: Live indicator + Native-ratio Country Flag + Official National Name
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(8.0, 8.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            dot_rect.center(),
                                            3.5,
                                            egui::Color32::from_rgb(80, 220, 120),
                                        );
                                        let flag_w = if let Some((tex_id, fw, fh)) = country_flag_info {
                                            Self::render_native_flag(
                                                ui,
                                                tex_id,
                                                fw,
                                                fh,
                                                13.0,
                                                flag_border,
                                            );
                                            Self::flag_draw_width(Some((tex_id, fw, fh)), 13.0)
                                                + 6.0
                                        } else {
                                            0.0
                                        };
                                        let primary_font = egui::FontId::proportional(12.2);
                                        let primary_max_w = (stack_w - 14.0 - flag_w).max(60.0);
                                        let primary_fit = truncate_to_pixel_width(
                                            ui.painter(),
                                            raw_primary,
                                            &primary_font,
                                            primary_max_w,
                                        );
                                        ui.label(
                                            egui::RichText::new(primary_fit)
                                                .size(12.2)
                                                .color(palette.accent_primary)
                                                .strong(),
                                        );
                                    });

                                    // Row 2: Native-ratio State/Province Flag + State/Province | City
                                    if has_sub_row {
                                        let sub_display = if self.show_formal_state_name {
                                            loc.subdivision_formal_name
                                                .as_deref()
                                                .or(loc.subdivision_name.as_deref())
                                        } else {
                                            loc.subdivision_name
                                                .as_deref()
                                                .or(loc.subdivision_formal_name.as_deref())
                                        };
                                        Self::render_subdivision_and_city_row(
                                            ui,
                                            sub_display,
                                            loc.city_name.as_deref(),
                                            subdiv_flag_info,
                                            flag_border,
                                            &palette,
                                            stack_w,
                                        );
                                    }

                                    // Row 3: Server IP (or Streamer Privacy mask)
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let ip_prefix = crate::ui::i18n::tr(
                                            self.ui_language,
                                            crate::ui::i18n::UiKey::HudServerIpLabel,
                                        );
                                        let prefix_w = ui
                                            .painter()
                                            .layout_no_wrap(
                                                ip_prefix.to_string(),
                                                egui::FontId::proportional(10.8),
                                                palette.text_muted,
                                            )
                                            .rect
                                            .width();
                                        ui.label(
                                            egui::RichText::new(ip_prefix)
                                                .size(10.8)
                                                .color(palette.text_muted),
                                        );
                                        let ip_raw = Self::localized_ip_text(
                                            &self.banner.detail,
                                            self.ui_language,
                                        );
                                        let is_hidden = self.banner.detail.contains("Hidden")
                                            || self
                                                .banner
                                                .detail
                                                .eq_ignore_ascii_case("Unavailable");
                                        let ip_color = if is_hidden {
                                            palette.text_muted
                                        } else {
                                            palette.text_primary
                                        };
                                        let ip_font = egui::FontId::monospace(10.8);
                                        let ip_max_w = (stack_w - prefix_w - 8.0).max(60.0);
                                        let ip_fit = truncate_to_pixel_width(
                                            ui.painter(),
                                            ip_raw,
                                            &ip_font,
                                            ip_max_w,
                                        );
                                        ui.label(
                                            egui::RichText::new(ip_fit)
                                                .font(ip_font)
                                                .color(ip_color),
                                        );
                                    });

                                    // Row 4: Coordinates (optional) + Click-to-dismiss hint
                                    ui.horizontal(|ui| {
                                        let (hint_text, hint_color) = if is_hovered {
                                            (
                                                crate::ui::i18n::tr(
                                                    self.ui_language,
                                                    crate::ui::i18n::UiKey::HudClickToDismiss,
                                                ),
                                                palette.accent_primary,
                                            )
                                        } else {
                                            (
                                                crate::ui::i18n::tr(
                                                    self.ui_language,
                                                    crate::ui::i18n::UiKey::HudClickHudToDismiss,
                                                ),
                                                palette.text_muted,
                                            )
                                        };
                                        let hint_font = egui::FontId::proportional(9.8);
                                        let hint_cap = if self.show_coordinates {
                                            (stack_w * 0.56).max(80.0)
                                        } else {
                                            stack_w
                                        };
                                        let hint_fit = truncate_to_pixel_width(
                                            ui.painter(),
                                            hint_text,
                                            &hint_font,
                                            hint_cap,
                                        );
                                        let hint_w = ui
                                            .painter()
                                            .layout_no_wrap(hint_fit.clone(), hint_font, hint_color)
                                            .rect
                                            .width();

                                        if self.show_coordinates {
                                            let coord_text = match self.banner.coords {
                                                Some((lat, lon)) => {
                                                    crate::ui::globe_geo::format_coords_compact(
                                                        lat, lon,
                                                    )
                                                }
                                                None => crate::ui::i18n::tr(
                                                    self.ui_language,
                                                    crate::ui::i18n::UiKey::HudGlobalEdge,
                                                )
                                                .to_string(),
                                            };
                                            let coord_font = egui::FontId::monospace(9.8);
                                            let coord_max_w = (stack_w - hint_w - 10.0).max(52.0);
                                            let coord_fit = truncate_to_pixel_width(
                                                ui.painter(),
                                                &coord_text,
                                                &coord_font,
                                                coord_max_w,
                                            );
                                            ui.label(
                                                egui::RichText::new(coord_fit)
                                                    .font(coord_font)
                                                    .color(palette.text_muted),
                                            );
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(hint_fit)
                                                        .size(9.8)
                                                        .color(hint_color),
                                                );
                                            },
                                        );
                                    });
                                });
                            },
                        );
                    }
                    OverlayBannerKind::UpdateAvailable | OverlayBannerKind::Generic => {
                        let inner_w = ui.available_width().max(160.0);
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
                            let head_font = egui::FontId::proportional(12.5);
                            let head_fit = truncate_to_pixel_width(
                                ui.painter(),
                                &self.banner.headline,
                                &head_font,
                                (inner_w - 16.0).max(80.0),
                            );
                            ui.label(
                                egui::RichText::new(head_fit)
                                    .size(12.5)
                                    .color(accent)
                                    .strong(),
                            );
                        });

                        if !self.banner.detail.is_empty() {
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                let (hint_text, hint_color) = if is_hovered {
                                    (
                                        crate::ui::i18n::tr(
                                            self.ui_language,
                                            crate::ui::i18n::UiKey::HudClickToDismiss,
                                        ),
                                        palette.accent_primary,
                                    )
                                } else {
                                    (
                                        crate::ui::i18n::tr(
                                            self.ui_language,
                                            crate::ui::i18n::UiKey::HudClickHudToDismiss,
                                        ),
                                        palette.text_muted,
                                    )
                                };
                                let hint_font = egui::FontId::proportional(10.0);
                                let hint_fit = truncate_to_pixel_width(
                                    ui.painter(),
                                    hint_text,
                                    &hint_font,
                                    (inner_w * 0.42).max(80.0),
                                );
                                let hint_w = ui
                                    .painter()
                                    .layout_no_wrap(hint_fit.clone(), hint_font, hint_color)
                                    .rect
                                    .width();
                                let detail_font = egui::FontId::proportional(11.5);
                                let detail_max_w = (inner_w - hint_w - 12.0).max(80.0);
                                let detail_fit = truncate_to_pixel_width(
                                    ui.painter(),
                                    &self.banner.detail,
                                    &detail_font,
                                    detail_max_w,
                                );
                                ui.label(
                                    egui::RichText::new(detail_fit)
                                        .size(11.5)
                                        .color(palette.text_primary),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(hint_fit)
                                                .size(10.0)
                                                .color(hint_color),
                                        );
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

fn render_hud_to_rgba_image_internal(
    title: &str,
    message: &str,
    pixels_per_point: f32,
    remaining_ratio: f32,
    options: OverlayOptions,
    mode: HudRenderMode,
    anim_secs: f32,
) -> image::RgbaImage {
    let ppp = pixels_per_point.clamp(1.0, 4.0);
    let card_size = mode.card_size();
    let phys_w = (card_size.x * ppp).round() as usize;
    let phys_h = (card_size.y * ppp).round() as usize;

    let ctx = egui::Context::default();
    crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);
    crate::ui::style::StyleManager::ensure_fonts_for_language(&ctx, options.ui_language);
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

    let mut app = ServerOverlayApp::new_with_options_and_mode(
        ParsedOverlayBanner::parse(title, message),
        options.clone(),
        mode,
    );
    let mut soft = EguiSoftwareRenderer::new();
    let shell_bgra =
        render_hud_outer_shell_bgra(&ctx, &mut soft, &options, card_size, phys_w, phys_h, ppp);
    let mut fg_bgra = Vec::with_capacity(phys_w * phys_h * 4);

    // Pass 0 warm-up ensures right-to-left layout and font atlas settle completely
    for pass in 0..2 {
        let mut raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, card_size)),
            ..Default::default()
        };
        raw_input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);

        let out = ctx.run(raw_input, |ctx| {
            app.render_contents_layer(ctx, remaining_ratio, false, false, anim_secs as f64);
        });
        if pass == 0 {
            soft.apply_textures_set(&out.textures_delta.set);
            for id in &out.textures_delta.free {
                soft.textures.remove(id);
            }
        } else {
            soft.render_output_to_bgra(&ctx, out, phys_w, phys_h, &mut fg_bgra);
        }
    }

    let mut bgra = vec![0u8; phys_w * phys_h * 4];
    let backdrop_mesh = build_hud_backdrop_mesh(&options, card_size, anim_secs as f64);
    soft.compose_animated_backdrop_bgra_with_options(
        &shell_bgra,
        backdrop_mesh.as_ref(),
        &fg_bgra,
        phys_w,
        phys_h,
        ppp,
        &options,
        anim_secs as f64,
        &mut bgra,
    );

    if let Some(globe_rect) = app.last_globe_rect {
        let globe_colors = app.globe_theme_colors();
        let globe_cfg = app.globe_cfg;
        crate::ui::globe_geo::paint_static_globe_bgra(
            &mut bgra,
            phys_w,
            phys_h,
            ppp,
            globe_rect,
            app.banner.coords,
            app.banner.country_iso2,
            globe_cfg,
            globe_colors,
        );
        let base_with_globe = bgra.clone();
        crate::ui::globe_geo::paint_globe_beacon_bgra(
            &base_with_globe,
            &mut bgra,
            phys_w,
            phys_h,
            ppp,
            globe_rect,
            app.banner.coords,
            app.banner.country_iso2,
            globe_cfg,
            globe_colors,
            0.35,
        );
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

#[allow(dead_code)]
pub fn render_banner_to_rgba_image_with_options(
    title: &str,
    message: &str,
    pixels_per_point: f32,
    remaining_ratio: f32,
    options: OverlayOptions,
) -> image::RgbaImage {
    let anim_secs = (1.0 - remaining_ratio.clamp(0.0, 1.0)) * 3.0 + 0.6;
    render_hud_to_rgba_image_internal(
        title,
        message,
        pixels_per_point,
        remaining_ratio,
        options,
        HudRenderMode::FullBanner,
        anim_secs,
    )
}

#[allow(dead_code)]
pub fn render_dashboard_info_card_to_rgba_image(
    title: &str,
    message: &str,
    pixels_per_point: f32,
    options: OverlayOptions,
) -> image::RgbaImage {
    render_hud_to_rgba_image_internal(
        title,
        message,
        pixels_per_point,
        0.78,
        options,
        HudRenderMode::DashboardInfoCardOnly,
        1.25,
    )
}

fn build_hud_backdrop_mesh(
    options: &OverlayOptions,
    card_size: egui::Vec2,
    anim_secs: f64,
) -> Option<egui::epaint::Mesh> {
    if !options.theme_ambient_effects || uses_volumetric_aurora(options).is_some() {
        return None;
    }
    let inset_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, card_size)
        .shrink(crate::ui::style::StyleManager::WINDOW_BORDER_INSET);
    let inner_rect = inset_rect.shrink(0.5);
    let inner_rounding =
        egui::Rounding::same((crate::ui::style::StyleManager::WINDOW_ROUNDING - 0.5).max(0.0));
    if let Some(ref ct) = options.custom_theme {
        let clean = ct.sanitized();
        crate::ui::themes::build_custom_effect_backdrop_mesh(
            inner_rect,
            inner_rounding,
            clean.effect_style,
            crate::ui::themes::BackdropMode::WindowAmbient,
            anim_secs,
            clean.seed ^ options.session_effect_seed,
            clean.effect_intensity,
        )
    } else {
        let seed = crate::ui::themes::default_seed_for_theme(options.ui_theme)
            ^ options.session_effect_seed;
        crate::ui::themes::build_theme_backdrop_mesh_with_seed(
            inner_rect,
            inner_rounding,
            options.ui_theme,
            crate::ui::themes::BackdropMode::WindowAmbient,
            anim_secs,
            seed,
        )
    }
}

fn render_hud_outer_shell_bgra(
    off_ctx: &egui::Context,
    soft: &mut EguiSoftwareRenderer,
    options: &OverlayOptions,
    card_size: egui::Vec2,
    phys_w: usize,
    phys_h: usize,
    ppp: f32,
) -> Vec<u8> {
    let mut raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, card_size)),
        ..Default::default()
    };
    raw_input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .native_pixels_per_point = Some(ppp);

    let out = off_ctx.run(raw_input, |ctx| {
        let inset_rect = ctx
            .screen_rect()
            .shrink(crate::ui::style::StyleManager::WINDOW_BORDER_INSET);
        let rounding = egui::Rounding::same(crate::ui::style::StyleManager::WINDOW_ROUNDING);
        let palette = if let Some(ref ct) = options.custom_theme {
            crate::ui::themes::ThemePalette::from_custom(ct)
        } else {
            crate::ui::themes::ThemePalette::for_theme(options.ui_theme)
        };
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        bg_painter.rect_filled(inset_rect, rounding, palette.window_bg);
        if let Some(ref ct) = options.custom_theme {
            let clean = ct.sanitized();
            if clean.background_media.is_some() {
                let inner_rect = inset_rect.shrink(0.5);
                let inner_rounding = egui::Rounding::same(
                    (crate::ui::style::StyleManager::WINDOW_ROUNDING - 0.5).max(0.0),
                );
                let _ = crate::ui::theme_media::paint_custom_theme_media(
                    ctx,
                    &bg_painter,
                    inner_rect,
                    inner_rounding,
                    &clean,
                    0.0,
                );
            }
        }
    });
    let mut shell = Vec::with_capacity(phys_w * phys_h * 4);
    soft.render_output_to_bgra(off_ctx, out, phys_w, phys_h, &mut shell);
    shell
}

/// Real-time embedded animated preview renderer for the `Server HUD & Alerts` settings panel
/// and Dashboard info-only Live Server card.
/// Pre-bakes the rounded glass shell and static foreground UI + solid 50m globe ONCE when settings
/// change, then composites ONLY the lightweight procedural theme backdrop mesh (or 3D volumetric
/// raymarched aurora) + glowing beacon at 30 FPS (zero per-frame egui layout work).
#[allow(dead_code)]
pub struct EmbeddedHudPreviewState {
    last_key: Option<(String, String, OverlayOptions, i32, HudRenderMode)>,
    phys_w: usize,
    phys_h: usize,
    ppp: f32,
    shell_bgra: Vec<u8>,
    fg_overlay_bgra: Vec<u8>,
    base_bgra: Vec<u8>,
    frame_bgra: Vec<u8>,
    soft: EguiSoftwareRenderer,
    globe_rect: Option<egui::Rect>,
    globe_colors: crate::ui::globe_geo::GlobeThemeColors,
    globe_cfg: crate::ui::globe_geo::GlobeRenderConfig,
    banner_coords: Option<(f32, f32)>,
    banner_country_iso2: Option<[u8; 2]>,
    texture: Option<egui::TextureHandle>,
    last_anim_bucket: i32,
}

impl Default for EmbeddedHudPreviewState {
    fn default() -> Self {
        Self {
            last_key: None,
            phys_w: 0,
            phys_h: 0,
            ppp: 1.0,
            shell_bgra: Vec::new(),
            fg_overlay_bgra: Vec::new(),
            base_bgra: Vec::new(),
            frame_bgra: Vec::new(),
            soft: EguiSoftwareRenderer::new(),
            globe_rect: None,
            globe_colors: crate::ui::globe_geo::GlobeThemeColors::from_palette(
                &crate::ui::themes::ThemePalette::for_theme(crate::config::UiTheme::OxideMidnight),
                false,
            ),
            globe_cfg: crate::ui::globe_geo::GlobeRenderConfig::default(),
            banner_coords: None,
            banner_country_iso2: None,
            texture: None,
            last_anim_bucket: -1,
        }
    }
}

#[allow(dead_code)]
impl EmbeddedHudPreviewState {
    /// Frees cached preview pixel buffers and GPU texture when leaving the Server HUD panel.
    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.last_key = None;
        self.shell_bgra = Vec::new();
        self.fg_overlay_bgra = Vec::new();
        self.base_bgra = Vec::new();
        self.frame_bgra = Vec::new();
        self.soft.clear();
        self.texture = None;
        self.last_anim_bucket = -1;
    }

    fn upload_frame_to_texture(&mut self, host_ctx: &egui::Context, mode: HudRenderMode) {
        let mut pixels = Vec::with_capacity(self.phys_w * self.phys_h);
        for px in self.frame_bgra.chunks_exact(4) {
            pixels.push(egui::Color32::from_rgba_premultiplied(
                px[2], px[1], px[0], px[3],
            ));
        }
        let img = egui::ColorImage {
            size: [self.phys_w, self.phys_h],
            pixels,
        };
        if let Some(ref mut tex) = self.texture {
            tex.set(img, egui::TextureOptions::LINEAR);
        } else {
            let tex_name = match mode {
                HudRenderMode::FullBanner => "oxidestrap_live_hud_preview",
                HudRenderMode::DashboardInfoCardOnly => "oxidestrap_dashboard_hud_card",
            };
            self.texture = Some(host_ctx.load_texture(
                tex_name,
                img,
                egui::TextureOptions::LINEAR,
            ));
        }
    }

    fn render_frame_for_mode(
        &mut self,
        host_ctx: &egui::Context,
        title: &str,
        message: &str,
        options: &OverlayOptions,
        anim_secs: f32,
        mode: HudRenderMode,
    ) -> Option<(egui::TextureId, egui::Vec2)> {
        let card_size = mode.card_size();
        let ppp = host_ctx.pixels_per_point().clamp(1.0, 2.0);
        let ppp_bucket = (ppp * 100.0).round() as i32;
        let key = (
            title.to_string(),
            message.to_string(),
            options.clone(),
            ppp_bucket,
            mode,
        );

        let needs_rebuild = self.last_key.as_ref() != Some(&key) || self.texture.is_none();
        if needs_rebuild {
            let phys_w = (card_size.x * ppp).round() as usize;
            let phys_h = (card_size.y * ppp).round() as usize;
            if self.phys_w != phys_w || self.phys_h != phys_h {
                self.texture = None;
            }

            let off_ctx = egui::Context::default();
            crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&off_ctx);
            crate::ui::style::StyleManager::ensure_fonts_for_language(&off_ctx, options.ui_language);
            crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(&off_ctx, title);
            crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(&off_ctx, message);
            if let Some(ref ct) = options.custom_theme {
                crate::ui::style::StyleManager::apply_palette(
                    &off_ctx,
                    crate::ui::themes::ThemePalette::from_custom(ct),
                );
            } else {
                crate::ui::style::StyleManager::apply_theme_variant(&off_ctx, options.ui_theme);
            }

            let mut app = ServerOverlayApp::new_with_options_and_mode(
                ParsedOverlayBanner::parse(title, message),
                options.clone(),
                mode,
            );
            let mut soft = EguiSoftwareRenderer::new();
            let shell_bgra = render_hud_outer_shell_bgra(
                &off_ctx,
                &mut soft,
                options,
                card_size,
                phys_w,
                phys_h,
                ppp,
            );
            let mut fg_bgra = Vec::with_capacity(phys_w * phys_h * 4);

            for pass in 0..2 {
                let mut raw_input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, card_size)),
                    ..Default::default()
                };
                raw_input
                    .viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .native_pixels_per_point = Some(ppp);

                let out = off_ctx.run(raw_input, |ctx| {
                    app.render_contents_layer(ctx, 0.78, false, false, 0.0);
                });
                if pass == 0 {
                    soft.apply_textures_set(&out.textures_delta.set);
                    for id in &out.textures_delta.free {
                        soft.textures.remove(id);
                    }
                } else {
                    soft.render_output_to_bgra(&off_ctx, out, phys_w, phys_h, &mut fg_bgra);
                }
            }

            let globe_colors = app.globe_theme_colors();
            let globe_cfg = app.globe_cfg;
            if let Some(g_rect) = app.last_globe_rect {
                crate::ui::globe_geo::paint_static_globe_bgra(
                    &mut fg_bgra,
                    phys_w,
                    phys_h,
                    ppp,
                    g_rect,
                    app.banner.coords,
                    app.banner.country_iso2,
                    globe_cfg,
                    globe_colors,
                );
            }

            let byte_len = phys_w * phys_h * 4;
            self.phys_w = phys_w;
            self.phys_h = phys_h;
            self.ppp = ppp;
            self.globe_rect = app.last_globe_rect;
            self.globe_colors = globe_colors;
            self.globe_cfg = globe_cfg;
            self.banner_coords = app.banner.coords;
            self.banner_country_iso2 = app.banner.country_iso2;
            self.shell_bgra = shell_bgra;
            self.fg_overlay_bgra = fg_bgra;
            self.base_bgra.resize(byte_len, 0);
            self.frame_bgra.resize(byte_len, 0);
            self.last_key = Some(key);
            self.last_anim_bucket = -1;

            // Initial static composite when ambient effects are disabled
            if !options.theme_ambient_effects {
                self.soft.compose_animated_backdrop_bgra_with_options(
                    &self.shell_bgra,
                    None,
                    &self.fg_overlay_bgra,
                    phys_w,
                    phys_h,
                    ppp,
                    options,
                    0.0,
                    &mut self.base_bgra,
                );
                self.frame_bgra.copy_from_slice(&self.base_bgra);
                if self.globe_rect.is_none() {
                    self.upload_frame_to_texture(host_ctx, mode);
                }
            }
        }

        let animate_backdrop = options.theme_ambient_effects;
        let animate_globe = self.globe_rect.is_some();
        if animate_backdrop || animate_globe || self.texture.is_none() {
            let bucket = (anim_secs.max(0.0) * 30.0).floor() as i32;
            if bucket != self.last_anim_bucket || self.texture.is_none() {
                self.last_anim_bucket = bucket;
                if animate_backdrop {
                    let mesh =
                        build_hud_backdrop_mesh(options, card_size, anim_secs.max(0.0) as f64);
                    self.soft.compose_animated_backdrop_bgra_with_options(
                        &self.shell_bgra,
                        mesh.as_ref(),
                        &self.fg_overlay_bgra,
                        self.phys_w,
                        self.phys_h,
                        self.ppp,
                        options,
                        anim_secs.max(0.0) as f64,
                        &mut self.base_bgra,
                    );
                }
                self.frame_bgra.copy_from_slice(&self.base_bgra);
                if let Some(g_rect) = self.globe_rect {
                    crate::ui::globe_geo::paint_globe_beacon_bgra(
                        &self.base_bgra,
                        &mut self.frame_bgra,
                        self.phys_w,
                        self.phys_h,
                        self.ppp,
                        g_rect,
                        self.banner_coords,
                        self.banner_country_iso2,
                        self.globe_cfg,
                        self.globe_colors,
                        anim_secs,
                    );
                }
                self.upload_frame_to_texture(host_ctx, mode);
            }
        }

        self.texture.as_ref().map(|t| (t.id(), card_size))
    }

    /// Renders (or updates) the real-time animated HUD preview texture matching the exact desktop
    /// Server HUD appearance (including live animated theme backdrops + pulsing globe beacon)
    /// and returns `(TextureId, logical_size)`.
    pub fn render_live_frame(
        &mut self,
        host_ctx: &egui::Context,
        title: &str,
        message: &str,
        options: &OverlayOptions,
        anim_secs: f32,
    ) -> Option<(egui::TextureId, egui::Vec2)> {
        self.render_frame_for_mode(
            host_ctx,
            title,
            message,
            options,
            anim_secs,
            HudRenderMode::FullBanner,
        )
    }

    /// Renders (or updates) the compact Dashboard Info-Only Live Server HUD card texture
    /// (`540x112`) with live animated theme backdrop, 76x76 animated globe, native flags,
    /// formal names, live ping, raw IP, and coordinates (no header/badges/buttons/countdown).
    pub fn render_dashboard_info_card_frame(
        &mut self,
        host_ctx: &egui::Context,
        title: &str,
        message: &str,
        options: &OverlayOptions,
        anim_secs: f32,
    ) -> Option<(egui::TextureId, egui::Vec2)> {
        self.render_frame_for_mode(
            host_ctx,
            title,
            message,
            options,
            anim_secs,
            HudRenderMode::DashboardInfoCardOnly,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NativeGlobeCacheKey {
    coords_bits: Option<(u32, u32)>,
    country_iso2: Option<[u8; 2]>,
    style: crate::config::OverlayGlobeStyle,
    custom_zoom_bits: Option<u32>,
    show_state_borders: bool,
    show_grid_lines: bool,
    globe_colors: crate::ui::globe_geo::GlobeThemeColors,
    tex_px: usize,
}

/// Hardware GPU-native embedded Server HUD preview and Dashboard Live Server Info Card renderer.
/// Uses ZERO CPU raymarching and ZERO CPU software rasterization: caches ONLY a tiny static
/// `76*ppp x 76*ppp` globe texture (~23 KB @1x / ~92 KB @2x) plus native-ratio flag/logo textures
/// and parsed banner metadata, while painting theme backdrops (including 44-step GPU GLSL Nordic
/// Aurora), smoked-glass panels, typography, and pulsing vector radar rings natively on the GPU.
#[derive(Default)]
pub struct NativeHudCardCache {
    banner_key: Option<(String, String)>,
    parsed_banner: Option<ParsedOverlayBanner>,
    globe_key: Option<NativeGlobeCacheKey>,
    globe_tex: Option<egui::TextureHandle>,
    globe_beacon_norm_pos: Option<egui::Vec2>,
    #[allow(dead_code)]
    globe_rebuild_count: u64,
    country_flag_tex: Option<(String, u32, u32, egui::TextureHandle)>,
    subdiv_flag_tex: Option<(String, u32, u32, egui::TextureHandle)>,
    icon_tex: Option<egui::TextureHandle>,
    cached_icon_ppp: f32,
}

impl NativeHudCardCache {
    /// Drops all cached GPU textures and parsed banner metadata cleanly.
    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.banner_key = None;
        self.parsed_banner = None;
        self.globe_key = None;
        self.globe_tex = None;
        self.globe_beacon_norm_pos = None;
        self.globe_rebuild_count = 0;
        self.country_flag_tex = None;
        self.subdiv_flag_tex = None;
        self.icon_tex = None;
        self.cached_icon_ppp = 0.0;
    }

    fn palette_for_options(options: &OverlayOptions) -> crate::ui::themes::ThemePalette {
        if let Some(ref ct) = options.custom_theme {
            crate::ui::themes::ThemePalette::from_custom(ct)
        } else {
            crate::ui::themes::ThemePalette::for_theme(options.ui_theme)
        }
    }

    fn paint_native_backdrop(
        ui: &egui::Ui,
        inset_rect: egui::Rect,
        options: &OverlayOptions,
        anim_secs: f32,
    ) {
        let inner_rect = inset_rect.shrink(0.5);
        let inner_rounding =
            egui::Rounding::same((crate::ui::style::StyleManager::WINDOW_ROUNDING - 0.5).max(0.0));
        let time_secs = anim_secs.max(0.0) as f64;
        if let Some(ref ct) = options.custom_theme {
            let _ = crate::ui::themes::paint_custom_theme_backdrop_with_seed(
                ui.ctx(),
                ui.painter(),
                inner_rect,
                inner_rounding,
                ct,
                options.theme_ambient_effects,
                crate::ui::themes::BackdropMode::WindowAmbient,
                time_secs,
                options.session_effect_seed,
            );
        } else if options.theme_ambient_effects {
            let seed = crate::ui::themes::default_seed_for_theme(options.ui_theme)
                ^ options.session_effect_seed;
            crate::ui::themes::paint_theme_backdrop_with_seed(
                ui.painter(),
                inner_rect,
                inner_rounding,
                options.ui_theme,
                crate::ui::themes::BackdropMode::WindowAmbient,
                time_secs,
                seed,
            );
        }
    }

    fn ensure_parsed_banner(&mut self, ctx: &egui::Context, title: &str, message: &str) {
        let hit = self
            .banner_key
            .as_ref()
            .map_or(false, |(t, m)| t == title && m == message)
            && self.parsed_banner.is_some();
        if hit {
            return;
        }
        crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(ctx, title);
        crate::ui::style::StyleManager::ensure_unicode_fonts_if_needed(ctx, message);
        self.parsed_banner = Some(ParsedOverlayBanner::parse(title, message));
        self.banner_key = Some((title.to_string(), message.to_string()));
    }

    fn ensure_icon_texture(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let ppp = ctx.pixels_per_point();
        if self.icon_tex.is_none() || (self.cached_icon_ppp - ppp).abs() > 0.05 {
            self.cached_icon_ppp = ppp;
            self.icon_tex = Some(ctx.load_texture(
                "oxidestrap_native_hud_app_icon",
                build_sharp_icon_image(ppp),
                egui::TextureOptions::LINEAR,
            ));
        }
        self.icon_tex.as_ref().unwrap().id()
    }

    fn compute_beacon_norm_pos(
        coords: Option<(f32, f32)>,
        country_iso2: Option<[u8; 2]>,
        cfg: crate::ui::globe_geo::GlobeRenderConfig,
    ) -> Option<egui::Vec2> {
        use crate::config::OverlayGlobeStyle;
        match (cfg.style, coords) {
            (_, None) => None,
            (OverlayGlobeStyle::GlobeCloseUp, Some(_)) => Some(egui::vec2(0.5, 0.5)),
            (OverlayGlobeStyle::WorldGlobe, Some(_))
                if cfg.custom_zoom.map_or(false, |z| z > 1.05) =>
            {
                Some(egui::vec2(0.5, 0.5))
            }
            (OverlayGlobeStyle::WorldGlobe, Some((lat, lon))) => {
                let (cam_lat, cam_lon) = crate::ui::globe_geo::globe_camera_center(Some((lat, lon)));
                let eff_zoom = cfg.custom_zoom.unwrap_or(1.0).clamp(1.0, 12.0);
                let r_norm = (38.0 - 2.0) / 76.0;
                crate::ui::globe_geo::project_lat_lon_to_globe(lat, lon, cam_lat, cam_lon).map(
                    |(nx, ny)| {
                        egui::vec2(
                            0.5 + nx * r_norm * eff_zoom,
                            0.5 - ny * r_norm * eff_zoom,
                        )
                    },
                )
            }
            (OverlayGlobeStyle::CountryOnly, Some(c)) => {
                // One-time 76x76 probe isolating the white-hot beacon center to match CountryOnly's
                // private cluster framing without duplicating atlas decoding or editing globe_geo.rs.
                const PROBE_PX: usize = 76;
                let local_rect =
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(76.0, 76.0));
                let probe_base = vec![0u8; PROBE_PX * PROBE_PX * 4];
                let mut probe_dst = vec![0u8; PROBE_PX * PROBE_PX * 4];
                let probe_cfg = crate::ui::globe_geo::GlobeRenderConfig {
                    pulse_speed: 1.0,
                    beacon_scale: 0.7,
                    ..cfg
                };
                let probe_colors = crate::ui::globe_geo::GlobeThemeColors {
                    ocean_rgb: [0, 0, 0],
                    land_rgb: [0, 0, 0],
                    highlight_land_rgb: [0, 0, 0],
                    border_rgb: [0, 0, 0],
                    state_border_rgb: [0, 0, 0],
                    grid_rgb: [0, 0, 0],
                    rim_rgb: [0, 0, 0],
                    beacon_rgb: [0, 0, 0],
                };
                crate::ui::globe_geo::paint_globe_beacon_bgra(
                    &probe_base,
                    &mut probe_dst,
                    PROBE_PX,
                    PROBE_PX,
                    1.0,
                    local_rect,
                    Some(c),
                    country_iso2,
                    probe_cfg,
                    probe_colors,
                    0.0,
                );
                let mut sum_w = 0.0_f64;
                let mut sum_x = 0.0_f64;
                let mut sum_y = 0.0_f64;
                for y in 0..PROBE_PX {
                    let row_off = y * PROBE_PX;
                    for x in 0..PROBE_PX {
                        let r = probe_dst[(row_off + x) * 4 + 2];
                        if r > 0 {
                            let w = r as f64;
                            sum_w += w;
                            sum_x += (x as f64 + 0.5) * w;
                            sum_y += (y as f64 + 0.5) * w;
                        }
                    }
                }
                if sum_w > 0.0 {
                    Some(egui::vec2(
                        (sum_x / sum_w) as f32 / PROBE_PX as f32,
                        (sum_y / sum_w) as f32 / PROBE_PX as f32,
                    ))
                } else {
                    Some(egui::vec2(0.5, 0.5))
                }
            }
        }
    }

    fn ensure_globe_texture(
        &mut self,
        ctx: &egui::Context,
        coords: Option<(f32, f32)>,
        country_iso2: Option<[u8; 2]>,
        options: &OverlayOptions,
        palette: &crate::ui::themes::ThemePalette,
    ) -> (egui::TextureId, Option<egui::Vec2>) {
        let ppp = ctx.pixels_per_point().clamp(1.0, 4.0);
        let tex_px = (76.0 * ppp).round().clamp(32.0, 304.0) as usize;
        // High-ping alert rim & beacon are painted live on GPU so ping spikes never rebuild the texture.
        let base_colors = crate::ui::globe_geo::GlobeThemeColors::from_palette(palette, false);
        let key = NativeGlobeCacheKey {
            coords_bits: coords.map(|(la, lo)| (la.to_bits(), lo.to_bits())),
            country_iso2,
            style: options.globe_style,
            custom_zoom_bits: options
                .map_custom_zoom
                .map(|z| z.clamp(1.0, 12.0).to_bits()),
            show_state_borders: options.show_state_borders,
            show_grid_lines: options.show_grid_lines,
            globe_colors: base_colors,
            tex_px,
        };

        if self.globe_key == Some(key) {
            if let Some(ref tex) = self.globe_tex {
                return (tex.id(), self.globe_beacon_norm_pos);
            }
        }

        let mut bgra = vec![0u8; tex_px * tex_px * 4];
        let local_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(76.0, 76.0));
        let bake_ppp = tex_px as f32 / 76.0;
        let cfg = options.globe_render_config();
        crate::ui::globe_geo::paint_static_globe_bgra(
            &mut bgra,
            tex_px,
            tex_px,
            bake_ppp,
            local_rect,
            coords,
            country_iso2,
            cfg,
            base_colors,
        );

        let mut pixels = Vec::with_capacity(tex_px * tex_px);
        for px in bgra.chunks_exact(4) {
            pixels.push(egui::Color32::from_rgba_premultiplied(
                px[2], px[1], px[0], px[3],
            ));
        }
        let img = egui::ColorImage {
            size: [tex_px, tex_px],
            pixels,
        };
        if let Some(ref mut tex) = self.globe_tex {
            tex.set(img, egui::TextureOptions::LINEAR);
        } else {
            self.globe_tex = Some(ctx.load_texture(
                "oxidestrap_native_hud_globe",
                img,
                egui::TextureOptions::LINEAR,
            ));
        }
        self.globe_beacon_norm_pos = Self::compute_beacon_norm_pos(coords, country_iso2, cfg);
        self.globe_key = Some(key);
        self.globe_rebuild_count = self.globe_rebuild_count.saturating_add(1);
        (self.globe_tex.as_ref().unwrap().id(), self.globe_beacon_norm_pos)
    }

    fn paint_circle_ring_clipped_to_globe(
        painter: &egui::Painter,
        center: egui::Pos2,
        ring_r: f32,
        stroke_w: f32,
        color: egui::Color32,
        globe_center: egui::Pos2,
        clip_r: f32,
    ) {
        if color.a() == 0 || ring_r <= 0.25 {
            return;
        }
        let stroke = egui::Stroke::new(stroke_w, color);
        if (center - globe_center).length() + ring_r + stroke_w <= clip_r {
            painter.circle_stroke(center, ring_r, stroke);
            return;
        }
        const SEGS: usize = 36;
        let clip_r_sq = clip_r * clip_r;
        let mut run: Vec<egui::Pos2> = Vec::with_capacity(SEGS + 1);
        for i in 0..=SEGS {
            let a = (i as f32 / SEGS as f32) * std::f32::consts::TAU;
            let p = center + egui::vec2(a.cos() * ring_r, a.sin() * ring_r);
            if (p - globe_center).length_sq() <= clip_r_sq {
                run.push(p);
            } else if run.len() >= 2 {
                painter.add(egui::Shape::line(std::mem::take(&mut run), stroke));
            } else {
                run.clear();
            }
        }
        if run.len() >= 2 {
            painter.add(egui::Shape::line(run, stroke));
        }
    }

    fn paint_native_globe_beacon_gpu(
        painter: &egui::Painter,
        globe_rect: egui::Rect,
        beacon_norm_pos: Option<egui::Vec2>,
        options: &OverlayOptions,
        palette: &crate::ui::themes::ThemePalette,
        high_ping: bool,
        anim_secs: f32,
    ) {
        let globe_colors = crate::ui::globe_geo::GlobeThemeColors::from_palette(palette, high_ping);
        let globe_center = globe_rect.center();
        let side = globe_rect.width().min(globe_rect.height());
        let globe_r = side * (36.0 / 76.0);
        let clip_r = (globe_r - 0.8).max(2.0);
        let t = anim_secs.max(0.0) * options.beacon_pulse_speed.clamp(0.4, 2.5);
        let b_scale = options.beacon_scale.clamp(0.7, 1.6);

        let clipped = painter.with_clip_rect(painter.clip_rect().intersect(globe_rect));
        let [br, bg, bb] = globe_colors.beacon_rgb;
        let [or, og, ob] = globe_colors.ocean_rgb;

        if high_ping {
            let [rr, rg, rb] = globe_colors.rim_rgb;
            clipped.circle_stroke(
                globe_center,
                (globe_r - 0.625).max(1.0),
                egui::Stroke::new(1.25_f32, egui::Color32::from_rgb(rr, rg, rb)),
            );
        }

        if let Some(norm) = beacon_norm_pos {
            let dot_pos = egui::pos2(
                globe_rect.min.x + norm.x * globe_rect.width(),
                globe_rect.min.y + norm.y * globe_rect.height(),
            );
            let breath = 0.5 + 0.5 * (t * std::f32::consts::TAU / 1.5).sin();
            let glow_radius = (7.0 + 3.5 * breath) * b_scale;
            let ring_cycle = 1.65_f32;
            let p0 = (t / ring_cycle).fract();
            let p1 = ((t / ring_cycle) + 0.5).fract();
            let ring0_r = (2.6 + p0 * 11.2) * b_scale;
            let ring0_a = ((1.0 - p0).powi(2) * 0.78 * 255.0).round().clamp(0.0, 255.0) as u8;
            let ring1_r = (2.6 + p1 * 11.2) * b_scale;
            let ring1_a = ((1.0 - p1).powi(2) * 0.78 * 255.0).round().clamp(0.0, 255.0) as u8;

            // Soft radial glow fan clipped exactly to the circular globe interior
            let offset = dot_pos - globe_center;
            let o_len_sq = offset.length_sq();
            if o_len_sq < clip_r * clip_r && glow_radius > 0.5 {
                const GLOW_SEGS: usize = 24;
                let center_a_f = (0.34 + 0.24 * breath) * 255.0;
                let center_col = egui::Color32::from_rgba_unmultiplied(
                    br,
                    bg,
                    bb,
                    center_a_f.round().clamp(0.0, 255.0) as u8,
                );
                let mut mesh = egui::epaint::Mesh::default();
                mesh.vertices.reserve(GLOW_SEGS + 1);
                mesh.indices.reserve(GLOW_SEGS * 3);
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: dot_pos,
                    uv: egui::epaint::WHITE_UV,
                    color: center_col,
                });
                let c_term = o_len_sq - clip_r * clip_r;
                for i in 0..GLOW_SEGS {
                    let a = (i as f32 / GLOW_SEGS as f32) * std::f32::consts::TAU;
                    let dir = egui::vec2(a.cos(), a.sin());
                    let b_term = offset.dot(dir);
                    let disc = (b_term * b_term - c_term).max(0.0);
                    let s_max = (-b_term + disc.sqrt()).max(0.0);
                    let eff_r = glow_radius.min(s_max);
                    let rim_alpha = if eff_r < glow_radius {
                        ((1.0 - eff_r / glow_radius).powi(2) * center_a_f)
                            .round()
                            .clamp(0.0, 255.0) as u8
                    } else {
                        0
                    };
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: dot_pos + dir * eff_r,
                        uv: egui::epaint::WHITE_UV,
                        color: egui::Color32::from_rgba_unmultiplied(br, bg, bb, rim_alpha),
                    });
                }
                for i in 0..GLOW_SEGS {
                    let next = (i + 1) % GLOW_SEGS;
                    mesh.indices.push(0);
                    mesh.indices.push((i + 1) as u32);
                    mesh.indices.push((next + 1) as u32);
                }
                clipped.add(egui::Shape::mesh(mesh));
            }

            Self::paint_circle_ring_clipped_to_globe(
                &clipped,
                dot_pos,
                ring0_r,
                1.5,
                egui::Color32::from_rgba_unmultiplied(br, bg, bb, ring0_a),
                globe_center,
                clip_r,
            );
            Self::paint_circle_ring_clipped_to_globe(
                &clipped,
                dot_pos,
                ring1_r,
                1.5,
                egui::Color32::from_rgba_unmultiplied(br, bg, bb, ring1_a),
                globe_center,
                clip_r,
            );

            let dark_ring_r = 3.35 * b_scale;
            let core_r = 2.55 * b_scale;
            let hot_r = 1.25 * b_scale;
            let wr = (br as f32 * 0.18 + 255.0 * 0.82).round().clamp(0.0, 255.0) as u8;
            let wg = (bg as f32 * 0.18 + 255.0 * 0.82).round().clamp(0.0, 255.0) as u8;
            let wb = (bb as f32 * 0.18 + 255.0 * 0.82).round().clamp(0.0, 255.0) as u8;
            let hot_a = ((0.82 + 0.18 * breath) * 255.0).round().clamp(0.0, 255.0) as u8;

            clipped.circle_filled(
                dot_pos,
                dark_ring_r,
                egui::Color32::from_rgba_unmultiplied(or, og, ob, 217),
            );
            clipped.circle_filled(dot_pos, core_r, egui::Color32::from_rgb(br, bg, bb));
            clipped.circle_filled(
                dot_pos,
                hot_r,
                egui::Color32::from_rgba_unmultiplied(wr, wg, wb, hot_a),
            );
        } else {
            // Unresolved / global anycast fallback: scanning meridian glow clipped inside globe circle
            let sweep_phase = (t / 2.2).fract();
            let sweep_nx = (sweep_phase * 2.0 - 1.0) * 0.85;
            let band_hw = 0.14 * globe_r;
            let min_x = globe_center.x - clip_r;
            let max_x = globe_center.x + clip_r;
            let sx_c = (globe_center.x + sweep_nx * globe_r).clamp(min_x, max_x);
            let sx_l = (sx_c - band_hw).clamp(min_x, max_x);
            let sx_r = (sx_c + band_hw).clamp(min_x, max_x);

            if sx_r - sx_l > 0.5 {
                let peak_col = egui::Color32::from_rgba_unmultiplied(br, bg, bb, 72);
                let zero_col = egui::Color32::TRANSPARENT;
                let chord_y = |x: f32| -> (f32, f32) {
                    let dx = x - globe_center.x;
                    let hh = (clip_r * clip_r - dx * dx).max(0.0).sqrt();
                    (globe_center.y - hh, globe_center.y + hh)
                };
                let (yl_t, yl_b) = chord_y(sx_l);
                let (yc_t, yc_b) = chord_y(sx_c);
                let (yr_t, yr_b) = chord_y(sx_r);

                let mut mesh = egui::epaint::Mesh::default();
                mesh.vertices = vec![
                    egui::epaint::Vertex { pos: egui::pos2(sx_l, yl_t), uv: egui::epaint::WHITE_UV, color: zero_col },
                    egui::epaint::Vertex { pos: egui::pos2(sx_l, yl_b), uv: egui::epaint::WHITE_UV, color: zero_col },
                    egui::epaint::Vertex { pos: egui::pos2(sx_c, yc_t), uv: egui::epaint::WHITE_UV, color: peak_col },
                    egui::epaint::Vertex { pos: egui::pos2(sx_c, yc_b), uv: egui::epaint::WHITE_UV, color: peak_col },
                    egui::epaint::Vertex { pos: egui::pos2(sx_r, yr_t), uv: egui::epaint::WHITE_UV, color: zero_col },
                    egui::epaint::Vertex { pos: egui::pos2(sx_r, yr_b), uv: egui::epaint::WHITE_UV, color: zero_col },
                ];
                mesh.indices = vec![0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5];
                clipped.add(egui::Shape::mesh(mesh));
            }
        }
    }

    /// Renders the exact `540x178` Live Server HUD preview natively on GPU inside `ui`
    /// with zero CPU raymarching and zero software rasterizer overhead.
    pub fn render_live_preview_native(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        message: &str,
        options: &OverlayOptions,
        anim_secs: f32,
    ) {
        let ctx = ui.ctx().clone();
        self.ensure_parsed_banner(&ctx, title, message);
        let palette = Self::palette_for_options(options);

        let (coords, country_iso2, banner_kind, ping_ms, country_flag_code, subdiv_flag_code) = {
            let b = self.parsed_banner.as_ref().unwrap();
            (
                b.coords,
                b.country_iso2,
                b.kind,
                b.ping_ms,
                b.location_info.country_flag_code.clone(),
                b.location_info.subdivision_flag_code.clone(),
            )
        };
        let high_ping = is_high_ping_alert(ping_ms, options.high_ping_alert_threshold_ms);
        let icon_id = self.ensure_icon_texture(&ctx);
        let country_flag_info = if options.show_flags {
            ServerOverlayApp::ensure_flag_texture(
                &ctx,
                &mut self.country_flag_tex,
                country_flag_code.as_deref(),
                "native_hud_country_flag",
            )
        } else {
            None
        };
        let subdiv_flag_info = if options.show_flags {
            ServerOverlayApp::ensure_flag_texture(
                &ctx,
                &mut self.subdiv_flag_tex,
                subdiv_flag_code.as_deref(),
                "native_hud_subdiv_flag",
            )
        } else {
            None
        };
        let globe_info = if options.show_map && banner_kind == OverlayBannerKind::ServerConnected {
            Some(self.ensure_globe_texture(&ctx, coords, country_iso2, options, &palette))
        } else {
            None
        };

        let banner = self.parsed_banner.as_ref().unwrap();
        let card_w = ui.available_width().min(OVERLAY_WIDTH).max(1.0);
        let (card_rect, card_resp) =
            ui.allocate_exact_size(egui::vec2(card_w, OVERLAY_HEIGHT), egui::Sense::hover());
        let is_hovered = card_resp.hovered();

        let inset_rect = card_rect.shrink(crate::ui::style::StyleManager::WINDOW_BORDER_INSET);
        let rounding = egui::Rounding::same(crate::ui::style::StyleManager::WINDOW_ROUNDING);
        ui.painter().rect_filled(inset_rect, rounding, palette.window_bg);
        Self::paint_native_backdrop(ui, inset_rect, options, anim_secs);

        let content_rect = egui::Rect::from_min_max(
            egui::pos2(card_rect.min.x + 13.0, card_rect.min.y + 10.0),
            egui::pos2(card_rect.max.x - 13.0, card_rect.max.y - 9.0),
        );
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child_ui.set_clip_rect(child_ui.clip_rect().intersect(card_rect));
        child_ui.spacing_mut().item_spacing = egui::vec2(8.0, 3.0);
        child_ui.visuals_mut().widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0_f32, palette.card_border);

        {
            let ui = &mut child_ui;
            let header_w = ui.available_width().max(0.0);
            let (_, status_preview_label) = ServerOverlayApp::resolve_status_pill_content(
                banner,
                options.high_ping_alert_threshold_ms,
                &palette,
                options.ui_language,
            );
            let status_text_w = ui
                .painter()
                .layout_no_wrap(
                    status_preview_label,
                    egui::FontId::proportional(11.0),
                    palette.text_primary,
                )
                .rect
                .width();
            let brand_text_w = ui
                .painter()
                .layout_no_wrap(
                    "OXIDESTRAP".to_string(),
                    crate::ui::style::StyleManager::title_font(14.5),
                    palette.title_color,
                )
                .rect
                .width();
            let brand_w = 1.0 + 19.0 + 8.0 + 3.0 + brand_text_w + 8.0;
            let right_w = 24.0 + 4.0 + status_text_w + 5.0 + 8.0 + 16.0 + 10.0;
            let raw_avail = header_w - brand_w - right_w - 8.0;

            let badge_font = egui::FontId::proportional(10.5);
            let badge_label = match banner.kind {
                OverlayBannerKind::ServerConnected => crate::ui::i18n::tr(
                    options.ui_language,
                    crate::ui::i18n::UiKey::HudBadgeServerConnected,
                ),
                OverlayBannerKind::UpdateAvailable => crate::ui::i18n::tr(
                    options.ui_language,
                    crate::ui::i18n::UiKey::HudBadgeUpdateAvailable,
                ),
                OverlayBannerKind::Generic => crate::ui::i18n::tr(
                    options.ui_language,
                    crate::ui::i18n::UiKey::HudBadgeSystemAlert,
                ),
            };
            let (badge_fit, high_ping_fit): (Option<String>, Option<String>) = if raw_avail < 40.0 {
                (None, None)
            } else if high_ping {
                let hp_label = crate::ui::i18n::tr(
                    options.ui_language,
                    crate::ui::i18n::UiKey::HudBadgeHighPing,
                );
                let b_raw_w = ui
                    .painter()
                    .layout_no_wrap(
                        badge_label.to_string(),
                        badge_font.clone(),
                        palette.pill_text,
                    )
                    .rect
                    .width();
                let hp_raw_w = ui
                    .painter()
                    .layout_no_wrap(
                        hp_label.to_string(),
                        badge_font.clone(),
                        palette.pill_text,
                    )
                    .rect
                    .width();
                let pill_gap = 8.0_f32;
                if (b_raw_w + 14.0) + pill_gap + (hp_raw_w + 14.0) <= raw_avail {
                    (Some(badge_label.to_string()), Some(hp_label.to_string()))
                } else if raw_avail >= 96.0 {
                    let hp_cap = ((raw_avail * 0.40) - 14.0).clamp(24.0, hp_raw_w);
                    let hp_str =
                        truncate_to_pixel_width(ui.painter(), hp_label, &badge_font, hp_cap);
                    let hp_actual_w = ui
                        .painter()
                        .layout_no_wrap(hp_str.clone(), badge_font.clone(), palette.pill_text)
                        .rect
                        .width();
                    let b_avail = raw_avail - (hp_actual_w + 14.0) - pill_gap - 14.0;
                    if b_avail >= 30.0 {
                        let b_str =
                            truncate_to_pixel_width(ui.painter(), badge_label, &badge_font, b_avail);
                        (
                            (!b_str.is_empty()).then_some(b_str),
                            (!hp_str.is_empty()).then_some(hp_str),
                        )
                    } else {
                        // Drop badge_label pill first when tight; keep HIGH PING alert pill
                        let hp_solo = truncate_to_pixel_width(
                            ui.painter(),
                            hp_label,
                            &badge_font,
                            (raw_avail - 14.0).max(0.0),
                        );
                        (None, (!hp_solo.is_empty()).then_some(hp_solo))
                    }
                } else {
                    // Tight header: drop badge_label pill first and keep HIGH PING only if it fits
                    let hp_solo = truncate_to_pixel_width(
                        ui.painter(),
                        hp_label,
                        &badge_font,
                        (raw_avail - 14.0).max(0.0),
                    );
                    (None, (!hp_solo.is_empty()).then_some(hp_solo))
                }
            } else {
                let b_cap = (raw_avail - 14.0).max(0.0);
                let b_str = truncate_to_pixel_width(ui.painter(), badge_label, &badge_font, b_cap);
                ((!b_str.is_empty()).then_some(b_str), None)
            };

            ui.horizontal(|ui| {
                ui.add_space(1.0);
                ui.image((icon_id, egui::vec2(19.0, 19.0)));
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("OXIDESTRAP")
                        .font(crate::ui::style::StyleManager::title_font(14.5))
                        .color(palette.title_color),
                );
                if let Some(ref badge_str) = badge_fit {
                    ServerOverlayApp::render_menu_blue_pill(ui, badge_str, &palette);
                }
                if let Some(ref hp_str) = high_ping_fit {
                    ServerOverlayApp::render_high_ping_alert_pill(ui, hp_str);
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
                            ui.label(
                                egui::RichText::new("x")
                                    .size(10.5)
                                    .color(dismiss_fg)
                                    .strong(),
                            );
                        });
                    ui.add_space(4.0);
                    ServerOverlayApp::render_status_pill(
                        ui,
                        banner,
                        options.high_ping_alert_threshold_ms,
                        &palette,
                        options.ui_language,
                    );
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
            let hud_card_fill = egui::Color32::from_rgba_unmultiplied(
                palette.swatch[0].r().saturating_add(8),
                palette.swatch[0].g().saturating_add(10),
                palette.swatch[0].b().saturating_add(14),
                172,
            );
            let card_frame = egui::Frame::none()
                .fill(hud_card_fill)
                .stroke(egui::Stroke::new(1.0_f32, card_border))
                .rounding(egui::Rounding::same(6.0))
                .inner_margin(egui::Margin::symmetric(12.0, 10.0));
            let flag_border = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 64);

            card_frame.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match banner.kind {
                    OverlayBannerKind::ServerConnected => {
                        let loc = &banner.location_info;
                        let country_label = if options.show_formal_country_name {
                            loc.country_formal_name
                                .as_deref()
                                .or(loc.country_short_name.as_deref())
                        } else {
                            loc.country_short_name
                                .as_deref()
                                .or(loc.country_formal_name.as_deref())
                        };
                        let raw_primary = country_label.unwrap_or(&banner.headline);
                        let has_sub_row =
                            loc.subdivision_name.is_some() || loc.city_name.is_some();
                        let row_h: f32 = if options.show_map { 76.0 } else { 72.0 };
                        let stack_top_pad: f32 = if has_sub_row { 1.0 } else { 10.0 };

                        let globe_t = ((card_w - 290.0) / 40.0).clamp(0.0, 1.0);
                        let globe_size = 52.0 + globe_t * 22.0;

                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), row_h),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x =
                                    if card_w < 330.0 { 9.0 } else { 12.0 };
                                if let Some((globe_tex_id, beacon_norm)) = globe_info {
                                    let (globe_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(globe_size, globe_size),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().image(
                                        globe_tex_id,
                                        globe_rect,
                                        egui::Rect::from_min_max(
                                            egui::Pos2::ZERO,
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        egui::Color32::WHITE,
                                    );
                                    Self::paint_native_globe_beacon_gpu(
                                        ui.painter(),
                                        globe_rect,
                                        beacon_norm,
                                        options,
                                        &palette,
                                        high_ping,
                                        anim_secs,
                                    );
                                }

                                let stack_w = ui.available_width().max(1.0);
                                ui.vertical(|ui| {
                                    ui.set_width(stack_w);
                                    ui.spacing_mut().item_spacing.y = 2.5;
                                    if stack_top_pad > 0.5 {
                                        ui.add_space(stack_top_pad);
                                    }

                                    // Row 1: Green dot + Native Country Flag + Formal/Short Country
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(8.0, 8.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            dot_rect.center(),
                                            3.5,
                                            egui::Color32::from_rgb(80, 220, 120),
                                        );
                                        let flag_w =
                                            if let Some((tex_id, fw, fh)) = country_flag_info {
                                                ServerOverlayApp::render_native_flag(
                                                    ui,
                                                    tex_id,
                                                    fw,
                                                    fh,
                                                    13.0,
                                                    flag_border,
                                                );
                                                ServerOverlayApp::flag_draw_width(
                                                    Some((tex_id, fw, fh)),
                                                    13.0,
                                                ) + 6.0
                                            } else {
                                                0.0
                                            };
                                        let primary_font = egui::FontId::proportional(12.2);
                                        let primary_max_w = (stack_w - 14.0 - flag_w).max(0.0);
                                        let primary_fit = truncate_to_pixel_width(
                                            ui.painter(),
                                            raw_primary,
                                            &primary_font,
                                            primary_max_w,
                                        );
                                        if !primary_fit.is_empty() {
                                            ui.label(
                                                egui::RichText::new(primary_fit)
                                                    .size(12.2)
                                                    .color(palette.accent_primary)
                                                    .strong(),
                                            );
                                        }
                                    });

                                    // Row 2: State Flag + Formal/Short State | City
                                    if has_sub_row {
                                        let sub_display = if options.show_formal_state_name {
                                            loc.subdivision_formal_name
                                                .as_deref()
                                                .or(loc.subdivision_name.as_deref())
                                        } else {
                                            loc.subdivision_name
                                                .as_deref()
                                                .or(loc.subdivision_formal_name.as_deref())
                                        };
                                        ServerOverlayApp::render_subdivision_and_city_row(
                                            ui,
                                            sub_display,
                                            loc.city_name.as_deref(),
                                            subdiv_flag_info,
                                            flag_border,
                                            &palette,
                                            stack_w,
                                        );
                                    }

                                    // Row 3: Server IP
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let ip_prefix = crate::ui::i18n::tr(
                                            options.ui_language,
                                            crate::ui::i18n::UiKey::HudServerIpLabel,
                                        );
                                        let prefix_w = ui
                                            .painter()
                                            .layout_no_wrap(
                                                ip_prefix.to_string(),
                                                egui::FontId::proportional(10.8),
                                                palette.text_muted,
                                            )
                                            .rect
                                            .width();
                                        ui.label(
                                            egui::RichText::new(ip_prefix)
                                                .size(10.8)
                                                .color(palette.text_muted),
                                        );
                                        let ip_raw = ServerOverlayApp::localized_ip_text(
                                            &banner.detail,
                                            options.ui_language,
                                        );
                                        let is_hidden = banner.detail.contains("Hidden")
                                            || banner.detail.eq_ignore_ascii_case("Unavailable");
                                        let ip_color = if is_hidden {
                                            palette.text_muted
                                        } else {
                                            palette.text_primary
                                        };
                                        let ip_font = egui::FontId::monospace(10.8);
                                        let ip_max_w = (stack_w - prefix_w - 8.0).max(0.0);
                                        let ip_fit = truncate_to_pixel_width(
                                            ui.painter(),
                                            ip_raw,
                                            &ip_font,
                                            ip_max_w,
                                        );
                                        if !ip_fit.is_empty() {
                                            ui.label(
                                                egui::RichText::new(ip_fit)
                                                    .font(ip_font)
                                                    .color(ip_color),
                                            );
                                        }
                                    });

                                    // Row 4: Coordinates + Click HUD to Dismiss
                                    ui.horizontal(|ui| {
                                        let (hint_text, hint_color) = if is_hovered {
                                            (
                                                crate::ui::i18n::tr(
                                                    options.ui_language,
                                                    crate::ui::i18n::UiKey::HudClickToDismiss,
                                                ),
                                                palette.accent_primary,
                                            )
                                        } else {
                                            (
                                                crate::ui::i18n::tr(
                                                    options.ui_language,
                                                    crate::ui::i18n::UiKey::HudClickHudToDismiss,
                                                ),
                                                palette.text_muted,
                                            )
                                        };
                                        let hint_font = egui::FontId::proportional(9.8);
                                        let hint_cap = if options.show_coordinates {
                                            (stack_w * 0.56).min(stack_w)
                                        } else {
                                            stack_w
                                        };
                                        let hint_fit = truncate_to_pixel_width(
                                            ui.painter(),
                                            hint_text,
                                            &hint_font,
                                            hint_cap,
                                        );
                                        let hint_w = ui
                                            .painter()
                                            .layout_no_wrap(hint_fit.clone(), hint_font, hint_color)
                                            .rect
                                            .width();

                                        if options.show_coordinates {
                                            let coord_text = match banner.coords {
                                                Some((lat, lon)) => {
                                                    crate::ui::globe_geo::format_coords_compact(
                                                        lat, lon,
                                                    )
                                                }
                                                None => crate::ui::i18n::tr(
                                                    options.ui_language,
                                                    crate::ui::i18n::UiKey::HudGlobalEdge,
                                                )
                                                .to_string(),
                                            };
                                            let coord_font = egui::FontId::monospace(9.8);
                                            let coord_max_w = (stack_w - hint_w - 10.0).max(0.0);
                                            let coord_fit = truncate_to_pixel_width(
                                                ui.painter(),
                                                &coord_text,
                                                &coord_font,
                                                coord_max_w,
                                            );
                                            if !coord_fit.is_empty() {
                                                ui.label(
                                                    egui::RichText::new(coord_fit)
                                                        .font(coord_font)
                                                        .color(palette.text_muted),
                                                );
                                            }
                                        }

                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if !hint_fit.is_empty() {
                                                    ui.label(
                                                        egui::RichText::new(hint_fit)
                                                            .size(9.8)
                                                            .color(hint_color),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                });
                            },
                        );
                    }
                    OverlayBannerKind::UpdateAvailable | OverlayBannerKind::Generic => {
                        let inner_w = ui.available_width().max(1.0);
                        let accent = if banner.kind == OverlayBannerKind::UpdateAvailable {
                            egui::Color32::from_rgb(255, 200, 80)
                        } else {
                            palette.accent_primary
                        };
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dot_rect, _) = ui
                                .allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot_rect.center(), 3.5, accent);
                            let head_font = egui::FontId::proportional(12.5);
                            let head_fit = truncate_to_pixel_width(
                                ui.painter(),
                                &banner.headline,
                                &head_font,
                                (inner_w - 16.0).max(0.0),
                            );
                            if !head_fit.is_empty() {
                                ui.label(
                                    egui::RichText::new(head_fit)
                                        .size(12.5)
                                        .color(accent)
                                        .strong(),
                                );
                            }
                        });
                        if !banner.detail.is_empty() {
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                let (hint_text, hint_color) = if is_hovered {
                                    (
                                        crate::ui::i18n::tr(
                                            options.ui_language,
                                            crate::ui::i18n::UiKey::HudClickToDismiss,
                                        ),
                                        palette.accent_primary,
                                    )
                                } else {
                                    (
                                        crate::ui::i18n::tr(
                                            options.ui_language,
                                            crate::ui::i18n::UiKey::HudClickHudToDismiss,
                                        ),
                                        palette.text_muted,
                                    )
                                };
                                let hint_font = egui::FontId::proportional(10.0);
                                let hint_fit = truncate_to_pixel_width(
                                    ui.painter(),
                                    hint_text,
                                    &hint_font,
                                    (inner_w * 0.42).min(inner_w),
                                );
                                let hint_w = ui
                                    .painter()
                                    .layout_no_wrap(hint_fit.clone(), hint_font, hint_color)
                                    .rect
                                    .width();
                                let detail_font = egui::FontId::proportional(11.5);
                                let detail_max_w = (inner_w - hint_w - 12.0).max(0.0);
                                let detail_fit = truncate_to_pixel_width(
                                    ui.painter(),
                                    &banner.detail,
                                    &detail_font,
                                    detail_max_w,
                                );
                                if !detail_fit.is_empty() {
                                    ui.label(
                                        egui::RichText::new(detail_fit)
                                            .size(11.5)
                                            .color(palette.text_primary),
                                    );
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if !hint_fit.is_empty() {
                                            ui.label(
                                                egui::RichText::new(hint_fit)
                                                    .size(10.0)
                                                    .color(hint_color),
                                            );
                                        }
                                    },
                                );
                            });
                        }
                    }
                }
            });

            ui.add_space(6.0);

            // Bottom 2.5pt animated countdown bar
            let bar_width = ui.available_width().max(1.0);
            let (bar_rect, _) =
                ui.allocate_exact_size(egui::vec2(bar_width, 2.5), egui::Sense::hover());
            let cycle_secs = options.duration_secs.clamp(1.5, 15.0);
            let remaining_ratio = 1.0 - (anim_secs.max(0.0) % cycle_secs) / cycle_secs;
            ui.painter().rect_filled(bar_rect, 1.5, palette.input_bg);
            let fill_w = (bar_rect.width() * remaining_ratio.clamp(0.0, 1.0)).max(0.0);
            if fill_w > 0.5 {
                let fill_rect =
                    egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_rect.height()));
                let bar_color = if high_ping {
                    egui::Color32::from_rgb(255, 95, 75)
                } else {
                    palette.accent_primary
                };
                ui.painter().rect_filled(fill_rect, 1.5, bar_color);
            }
        }

        let outer_border = if high_ping {
            egui::Color32::from_rgb(255, 90, 90)
        } else if is_hovered {
            palette.accent_primary
        } else {
            palette.window_border
        };
        ui.painter()
            .rect_stroke(inset_rect, rounding, egui::Stroke::new(1.0_f32, outer_border));
    }

    /// Renders the exact `540x112` Pure Info-Only Dashboard Server HUD Card natively on GPU
    /// inside `ui` (zero header, zero badges, zero dismiss/countdown bar, zero buttons).
    pub fn render_dashboard_info_card_native(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        message: &str,
        options: &OverlayOptions,
        anim_secs: f32,
    ) {
        let ctx = ui.ctx().clone();
        self.ensure_parsed_banner(&ctx, title, message);
        let palette = Self::palette_for_options(options);

        let (coords, country_iso2, ping_ms, country_flag_code, subdiv_flag_code) = {
            let b = self.parsed_banner.as_ref().unwrap();
            (
                b.coords,
                b.country_iso2,
                b.ping_ms,
                b.location_info.country_flag_code.clone(),
                b.location_info.subdivision_flag_code.clone(),
            )
        };
        let high_ping = is_high_ping_alert(ping_ms, options.high_ping_alert_threshold_ms);
        let card_border = if high_ping {
            egui::Color32::from_rgb(255, 90, 90)
        } else {
            palette.card_border
        };
        let country_flag_info = if options.show_flags {
            ServerOverlayApp::ensure_flag_texture(
                &ctx,
                &mut self.country_flag_tex,
                country_flag_code.as_deref(),
                "native_hud_country_flag",
            )
        } else {
            None
        };
        let subdiv_flag_info = if options.show_flags {
            ServerOverlayApp::ensure_flag_texture(
                &ctx,
                &mut self.subdiv_flag_tex,
                subdiv_flag_code.as_deref(),
                "native_hud_subdiv_flag",
            )
        } else {
            None
        };
        let globe_info = if options.show_map {
            Some(self.ensure_globe_texture(&ctx, coords, country_iso2, options, &palette))
        } else {
            None
        };

        let banner = self.parsed_banner.as_ref().unwrap();
        let card_w = ui.available_width().min(OVERLAY_WIDTH).max(1.0);
        let (card_rect, _) = ui.allocate_exact_size(
            egui::vec2(card_w, DASHBOARD_HUD_CARD_HEIGHT),
            egui::Sense::hover(),
        );

        let inset_rect = card_rect.shrink(crate::ui::style::StyleManager::WINDOW_BORDER_INSET);
        let rounding = egui::Rounding::same(crate::ui::style::StyleManager::WINDOW_ROUNDING);
        ui.painter().rect_filled(inset_rect, rounding, palette.window_bg);
        Self::paint_native_backdrop(ui, inset_rect, options, anim_secs);

        let content_rect = egui::Rect::from_min_max(
            egui::pos2(card_rect.min.x + 9.0, card_rect.min.y + 8.0),
            egui::pos2(card_rect.max.x - 9.0, card_rect.max.y - 8.0),
        );
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child_ui.set_clip_rect(child_ui.clip_rect().intersect(card_rect));
        child_ui.spacing_mut().item_spacing = egui::vec2(8.0, 3.0);

        let hud_card_fill = egui::Color32::from_rgba_unmultiplied(
            palette.swatch[0].r().saturating_add(8),
            palette.swatch[0].g().saturating_add(10),
            palette.swatch[0].b().saturating_add(14),
            172,
        );
        let inner_border = egui::Color32::from_rgba_unmultiplied(
            card_border.r(),
            card_border.g(),
            card_border.b(),
            165,
        );
        let card_frame = egui::Frame::none()
            .fill(hud_card_fill)
            .stroke(egui::Stroke::new(1.0_f32, inner_border))
            .rounding(egui::Rounding::same(6.0))
            .inner_margin(egui::Margin::symmetric(12.0, 9.0));
        let flag_border = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 64);

        card_frame.show(&mut child_ui, |ui| {
            ui.set_min_width(ui.available_width());
            let loc = &banner.location_info;
            let country_label = if options.show_formal_country_name {
                loc.country_formal_name
                    .as_deref()
                    .or(loc.country_short_name.as_deref())
            } else {
                loc.country_short_name
                    .as_deref()
                    .or(loc.country_formal_name.as_deref())
            };
            let raw_country = country_label.unwrap_or(&banner.headline);
            let has_sub_row = loc.subdivision_name.is_some() || loc.city_name.is_some();
            let stack_top_pad: f32 = if has_sub_row { 2.0 } else { 11.0 };

            let globe_t = ((card_w - 290.0) / 40.0).clamp(0.0, 1.0);
            let globe_size = 52.0 + globe_t * 24.0;

            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 78.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = if card_w < 330.0 { 9.0 } else { 12.0 };
                    if let Some((globe_tex_id, beacon_norm)) = globe_info {
                        let (globe_rect, _) = ui.allocate_exact_size(
                            egui::vec2(globe_size, globe_size),
                            egui::Sense::hover(),
                        );
                        ui.painter().image(
                            globe_tex_id,
                            globe_rect,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                        Self::paint_native_globe_beacon_gpu(
                            ui.painter(),
                            globe_rect,
                            beacon_norm,
                            options,
                            &palette,
                            high_ping,
                            anim_secs,
                        );
                    }

                    let stack_w = ui.available_width().max(1.0);
                    ui.vertical(|ui| {
                        ui.set_width(stack_w);
                        ui.spacing_mut().item_spacing.y = 2.5;
                        if stack_top_pad > 0.5 {
                            ui.add_space(stack_top_pad);
                        }

                        // Row 1: Green dot + Country Flag + Formal/Short Country + Right-Aligned Ping (when it fits)
                        let (ping_text, ping_color) = match banner.ping_ms {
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
                                (format!("{} ms", ms), color)
                            }
                            None => (
                                crate::ui::i18n::tr_str(options.ui_language, "Measuring...")
                                    .to_string(),
                                palette.text_muted,
                            ),
                        };
                        let ping_font = egui::FontId::proportional(11.4);
                        let ping_w = ui
                            .painter()
                            .layout_no_wrap(ping_text.clone(), ping_font, ping_color)
                            .rect
                            .width();
                        let flag_w = if country_flag_info.is_some() {
                            ServerOverlayApp::flag_draw_width(country_flag_info, 13.0) + 6.0
                        } else {
                            0.0
                        };
                        let country_font = egui::FontId::proportional(12.2);
                        let raw_country_w = stack_w - 8.0 - 6.0 - flag_w - ping_w - 14.0;
                        let show_ping_in_row1 = raw_country_w >= 48.0;
                        let country_max_w = if show_ping_in_row1 {
                            raw_country_w
                        } else {
                            (stack_w - flag_w - 20.0).max(0.0)
                        };
                        let country_fit = truncate_to_pixel_width(
                            ui.painter(),
                            raw_country,
                            &country_font,
                            country_max_w,
                        );

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dot_rect, _) = ui
                                .allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                            ui.painter().circle_filled(
                                dot_rect.center(),
                                3.5,
                                egui::Color32::from_rgb(80, 220, 120),
                            );
                            if let Some((tex_id, fw, fh)) = country_flag_info {
                                ServerOverlayApp::render_native_flag(
                                    ui,
                                    tex_id,
                                    fw,
                                    fh,
                                    13.0,
                                    flag_border,
                                );
                            }
                            if !country_fit.is_empty() {
                                ui.label(
                                    egui::RichText::new(country_fit)
                                        .size(12.2)
                                        .color(palette.accent_primary)
                                        .strong(),
                                );
                            }
                            if show_ping_in_row1 {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(ping_text.as_str())
                                                .size(11.4)
                                                .color(ping_color)
                                                .strong(),
                                        );
                                    },
                                );
                            }
                        });

                        // Row 2: State/Province Flag + Formal/Short State/Province | City
                        if has_sub_row {
                            let sub_display = if options.show_formal_state_name {
                                loc.subdivision_formal_name
                                    .as_deref()
                                    .or(loc.subdivision_name.as_deref())
                            } else {
                                loc.subdivision_name
                                    .as_deref()
                                    .or(loc.subdivision_formal_name.as_deref())
                            };
                            ServerOverlayApp::render_subdivision_and_city_row(
                                ui,
                                sub_display,
                                loc.city_name.as_deref(),
                                subdiv_flag_info,
                                flag_border,
                                &palette,
                                stack_w,
                            );
                        }

                        // Row 3: Monospace IP value ONLY (plus right-aligned ping when Row 1 is too narrow)
                        let ip_raw = ServerOverlayApp::localized_ip_text(
                            &banner.detail,
                            options.ui_language,
                        );
                        let is_hidden = banner.detail.contains("Hidden")
                            || banner.detail.eq_ignore_ascii_case("Unavailable");
                        let ip_color = if is_hidden {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        };
                        let ip_font = egui::FontId::monospace(11.0);
                        if show_ping_in_row1 {
                            let ip_fit =
                                truncate_to_pixel_width(ui.painter(), ip_raw, &ip_font, stack_w);
                            if !ip_fit.is_empty() {
                                ui.label(egui::RichText::new(ip_fit).font(ip_font).color(ip_color));
                            }
                        } else {
                            let footer_ping_font = egui::FontId::proportional(11.0);
                            let ping_fit = truncate_to_pixel_width(
                                ui.painter(),
                                &ping_text,
                                &footer_ping_font,
                                (stack_w * 0.48).min(stack_w),
                            );
                            let ping_fit_w = ui
                                .painter()
                                .layout_no_wrap(ping_fit.clone(), footer_ping_font, ping_color)
                                .rect
                                .width();
                            let ip_max_w = (stack_w - ping_fit_w - 8.0).max(0.0);
                            let ip_fit =
                                truncate_to_pixel_width(ui.painter(), ip_raw, &ip_font, ip_max_w);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if !ip_fit.is_empty() {
                                    ui.label(
                                        egui::RichText::new(ip_fit).font(ip_font).color(ip_color),
                                    );
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if !ping_fit.is_empty() {
                                            ui.label(
                                                egui::RichText::new(ping_fit)
                                                    .size(11.0)
                                                    .color(ping_color)
                                                    .strong(),
                                            );
                                        }
                                    },
                                );
                            });
                        }

                        // Row 4: Compact coordinates or Global Edge (zero buttons/dismiss/bar)
                        if options.show_coordinates {
                            let coord_raw = match banner.coords {
                                Some((lat, lon)) => {
                                    crate::ui::globe_geo::format_coords_compact(lat, lon)
                                }
                                None => crate::ui::i18n::tr(
                                    options.ui_language,
                                    crate::ui::i18n::UiKey::HudGlobalEdge,
                                )
                                .to_string(),
                            };
                            let coord_font = egui::FontId::monospace(10.0);
                            let coord_fit = truncate_to_pixel_width(
                                ui.painter(),
                                &coord_raw,
                                &coord_font,
                                stack_w,
                            );
                            ui.label(
                                egui::RichText::new(coord_fit)
                                    .font(coord_font)
                                    .color(palette.text_muted),
                            );
                        }
                    });
                },
            );
        });

        ui.painter()
            .rect_stroke(inset_rect, rounding, egui::Stroke::new(1.0_f32, card_border));
    }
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
fn detect_monitor_dpi_for_hmonitor(
    hmon: windows_sys::Win32::Graphics::Gdi::HMONITOR,
) -> Option<u32> {
    if hmon.is_null() {
        return None;
    }
    unsafe {
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::Graphics::Gdi::HMONITOR;
        use windows_sys::Win32::System::LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
        };

        let shcore_w: Vec<u16> = "shcore.dll\0".encode_utf16().collect();
        let hmod = LoadLibraryExW(
            shcore_w.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if hmod.is_null() {
            return None;
        }
        let mut out_dpi = None;
        if let Some(proc_addr) = GetProcAddress(hmod, b"GetDpiForMonitor\0".as_ptr()) {
            let get_dpi_for_monitor: unsafe extern "system" fn(
                HMONITOR,
                i32,
                *mut u32,
                *mut u32,
            ) -> i32 = std::mem::transmute(proc_addr);
            let mut dpi_x: u32 = 0;
            let mut dpi_y: u32 = 0;
            // MDT_EFFECTIVE_DPI = 0, S_OK = 0
            if get_dpi_for_monitor(hmon, 0, &mut dpi_x, &mut dpi_y) == 0
                && (96..=480).contains(&dpi_x)
            {
                out_dpi = Some(dpi_x);
            }
        }
        FreeLibrary(hmod);
        out_dpi
    }
}

#[cfg(windows)]
fn detect_target_monitor_work_area_and_dpi() -> (windows_sys::Win32::Foundation::RECT, u32) {
    unsafe {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId,
            IsIconic, IsWindowVisible, SystemParametersInfoW, SM_CXSCREEN, SM_CYSCREEN,
            SPI_GETWORKAREA,
        };

        let mut roblox_pids = crate::launcher::process::find_roblox_pids();
        roblox_pids.extend(crate::launcher::process::find_roblox_studio_pids());

        let fg = GetForegroundWindow();
        let mut target_hwnd: HWND = std::ptr::null_mut();
        if !fg.is_null() && IsWindowVisible(fg) != 0 && IsIconic(fg) == 0 {
            let mut fg_pid: u32 = 0;
            GetWindowThreadProcessId(fg, &mut fg_pid);
            if roblox_pids.contains(&fg_pid) {
                target_hwnd = fg;
            }
        }

        if target_hwnd.is_null() && !roblox_pids.is_empty() {
            struct RobloxHwndSearch<'a> {
                pids: &'a [u32],
                found: HWND,
            }
            unsafe extern "system" fn find_roblox_hwnd(hwnd: HWND, lparam: LPARAM) -> BOOL {
                let st = &mut *(lparam as *mut RobloxHwndSearch<'_>);
                if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
                    let mut pid: u32 = 0;
                    GetWindowThreadProcessId(hwnd, &mut pid);
                    if st.pids.contains(&pid) {
                        st.found = hwnd;
                        return 0;
                    }
                }
                1
            }
            let mut search = RobloxHwndSearch {
                pids: &roblox_pids,
                found: std::ptr::null_mut(),
            };
            EnumWindows(
                Some(find_roblox_hwnd),
                &mut search as *mut RobloxHwndSearch<'_> as LPARAM,
            );
            target_hwnd = search.found;
        }

        if target_hwnd.is_null() && !fg.is_null() {
            target_hwnd = fg;
        }

        let hmon = MonitorFromWindow(target_hwnd, MONITOR_DEFAULTTONEAREST);
        if !hmon.is_null() {
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(hmon, &mut mi) != 0
                && mi.rcWork.right > mi.rcWork.left
                && mi.rcWork.bottom > mi.rcWork.top
            {
                let dpi = detect_monitor_dpi_for_hmonitor(hmon)
                    .unwrap_or_else(detect_primary_monitor_dpi);
                return (mi.rcWork, dpi);
            }
        }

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
        (work_rc, detect_primary_monitor_dpi())
    }
}

#[cfg(all(windows, target_pointer_width = "64"))]
unsafe fn set_overlay_user_data(
    hwnd: windows_sys::Win32::Foundation::HWND,
    value: isize,
) -> isize {
    windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
        hwnd,
        windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
        value,
    )
}

#[cfg(all(windows, target_pointer_width = "32"))]
unsafe fn set_overlay_user_data(
    hwnd: windows_sys::Win32::Foundation::HWND,
    value: isize,
) -> isize {
    windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongW(
        hwnd,
        windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
        value as i32,
    ) as isize
}

#[cfg(all(windows, target_pointer_width = "64"))]
unsafe fn get_overlay_user_data(hwnd: windows_sys::Win32::Foundation::HWND) -> isize {
    windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
        hwnd,
        windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
    )
}

#[cfg(all(windows, target_pointer_width = "32"))]
unsafe fn get_overlay_user_data(hwnd: windows_sys::Win32::Foundation::HWND) -> isize {
    windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongW(
        hwnd,
        windows_sys::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
    ) as isize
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
        use std::sync::Arc;
        use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
        use windows_sys::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
            AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
        };
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
            LoadCursorW, PeekMessageW, RegisterClassW, SetCursor, SetWindowPos, ShowWindow,
            TranslateMessage, UpdateLayeredWindow, HTCLIENT, HWND_TOPMOST, IDC_HAND, MA_NOACTIVATE,
            MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SW_SHOWNOACTIVATE, ULW_ALPHA, WM_CLOSE, WM_DESTROY, WM_LBUTTONDOWN, WM_MBUTTONDOWN,
            WM_MOUSEACTIVATE, WM_NCDESTROY, WM_NCHITTEST, WM_RBUTTONDOWN, WM_SETCURSOR, WNDCLASSW,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        };

        struct OverlayWindowState {
            close_signaled: AtomicBool,
            dismiss_clicked: AtomicBool,
        }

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
                    let ptr = get_overlay_user_data(hwnd) as *const OverlayWindowState;
                    if !ptr.is_null() {
                        (*ptr).dismiss_clicked.store(true, Ordering::SeqCst);
                    }
                    0
                }
                WM_CLOSE | WM_DESTROY => {
                    let ptr = get_overlay_user_data(hwnd) as *const OverlayWindowState;
                    if !ptr.is_null() {
                        (*ptr).close_signaled.store(true, Ordering::SeqCst);
                    }
                    0
                }
                WM_NCDESTROY => {
                    let prev = set_overlay_user_data(hwnd, 0);
                    if prev != 0 {
                        drop(Arc::from_raw(prev as *const OverlayWindowState));
                    }
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }

        let (work_rc, dpi) = detect_target_monitor_work_area_and_dpi();
        let ppp = (dpi as f32 / 96.0).clamp(1.0, 4.0);
        let phys_w = (OVERLAY_WIDTH * ppp).round() as i32;
        let phys_h = (OVERLAY_HEIGHT * ppp).round() as i32;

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

        let win_state = Arc::new(OverlayWindowState {
            close_signaled: AtomicBool::new(false),
            dismiss_clicked: AtomicBool::new(false),
        });
        let raw_win_state = Arc::into_raw(Arc::clone(&win_state));
        let _ = set_overlay_user_data(hwnd, raw_win_state as isize);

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
            if !hbmp.is_null() {
                DeleteObject(hbmp as _);
            }
            DeleteDC(mem_dc);
            DestroyWindow(hwnd);
            return Err("Failed to allocate 32-bpp DIB section".to_string());
        }
        let old_bmp = SelectObject(mem_dc, hbmp as _);

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);
        crate::ui::style::StyleManager::ensure_fonts_for_language(&ctx, options.ui_language);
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
        let banner_coords = banner.coords;
        let banner_country_iso2 = banner.country_iso2;
        let globe_cfg = options.globe_render_config();
        let options_for_backdrop = options.clone();
        let animate_backdrop = options.theme_ambient_effects;
        let mut app = ServerOverlayApp::new_with_options(banner, options);
        let mut soft = EguiSoftwareRenderer::new();
        let bar_fill_color = app.progress_bar_fill_color();
        let globe_colors = app.globe_theme_colors();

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
                app.render_contents_layer(ctx, 0.0, false, false, 0.0);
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

        // Pre-bake the rounded glass shell ONCE and foreground UI + static 50m globe ONCE per
        // hover state so animated desktop HUD frames composite ONLY the lightweight backdrop mesh
        // (or 3D volumetric raymarched aurora), 2.5pt progress bar strip, and glowing globe beacon
        // with zero per-frame layout.
        let hud_card_size = egui::vec2(OVERLAY_WIDTH, OVERLAY_HEIGHT);
        let shell_bgra = render_hud_outer_shell_bgra(
            &ctx,
            &mut soft,
            &options_for_backdrop,
            hud_card_size,
            phys_w as usize,
            phys_h as usize,
            ppp,
        );
        let mut fg_unhovered: Option<Vec<u8>> = None;
        let mut fg_hovered: Option<Vec<u8>> = None;
        let mut composed_base = vec![0u8; byte_count];
        let mut active_base_hovered: Option<bool> = None;
        let mut cached_bar_rect: Option<egui::Rect> = app.last_progress_bar_rect;
        let mut cached_globe_rect: Option<egui::Rect> = app.last_globe_rect;

        let mut render_and_present = |remaining_ratio: f32,
                                      alpha: u8,
                                      is_hovered: bool,
                                      bar_dirty: bool,
                                      anim_secs: f32| {
            let state_changed = active_base_hovered != Some(is_hovered);
            if state_changed {
                let target_slot = if is_hovered {
                    &mut fg_hovered
                } else {
                    &mut fg_unhovered
                };
                if target_slot.is_none() {
                    let mut raw_input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            hud_card_size,
                        )),
                        ..Default::default()
                    };
                    raw_input
                        .viewports
                        .entry(egui::ViewportId::ROOT)
                        .or_default()
                        .native_pixels_per_point = Some(ppp);

                    let out = ctx.run(raw_input, |ctx| {
                        app.render_contents_layer(ctx, 0.0, is_hovered, false, 0.0);
                    });
                    if let Some(rect) = app.last_progress_bar_rect {
                        cached_bar_rect = Some(rect);
                    }
                    if let Some(g_rect) = app.last_globe_rect {
                        cached_globe_rect = Some(g_rect);
                    }
                    let mut buf = Vec::with_capacity(byte_count);
                    soft.render_output_to_bgra(
                        &ctx,
                        out,
                        phys_w as usize,
                        phys_h as usize,
                        &mut buf,
                    );
                    if let Some(g_rect) = cached_globe_rect {
                        crate::ui::globe_geo::paint_static_globe_bgra(
                            &mut buf,
                            phys_w as usize,
                            phys_h as usize,
                            ppp,
                            g_rect,
                            banner_coords,
                            banner_country_iso2,
                            globe_cfg,
                            globe_colors,
                        );
                    }
                    *target_slot = Some(buf);
                }
                if !animate_backdrop {
                    if let Some(fg) = target_slot.as_deref() {
                        soft.compose_animated_backdrop_bgra_with_options(
                            &shell_bgra,
                            None,
                            fg,
                            phys_w as usize,
                            phys_h as usize,
                            ppp,
                            &options_for_backdrop,
                            0.0,
                            &mut composed_base,
                        );
                        std::ptr::copy_nonoverlapping(
                            composed_base.as_ptr(),
                            dib_bits as *mut u8,
                            byte_count,
                        );
                    }
                }
                active_base_hovered = Some(is_hovered);
            }

            let active_fg = if is_hovered {
                fg_hovered.as_deref()
            } else {
                fg_unhovered.as_deref()
            };

            if let Some(fg) = active_fg {
                let dib_slice = std::slice::from_raw_parts_mut(dib_bits as *mut u8, byte_count);
                if animate_backdrop {
                    let mesh = build_hud_backdrop_mesh(
                        &options_for_backdrop,
                        hud_card_size,
                        anim_secs as f64,
                    );
                    soft.compose_animated_backdrop_bgra_with_options(
                        &shell_bgra,
                        mesh.as_ref(),
                        fg,
                        phys_w as usize,
                        phys_h as usize,
                        ppp,
                        &options_for_backdrop,
                        anim_secs as f64,
                        &mut composed_base,
                    );
                    dib_slice.copy_from_slice(&composed_base);
                }
                if animate_backdrop || state_changed || bar_dirty {
                    if let Some(bar_rect) = cached_bar_rect {
                        paint_progress_bar_strip_bgra(
                            &composed_base,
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
                if let Some(g_rect) = cached_globe_rect {
                    crate::ui::globe_geo::paint_globe_beacon_bgra(
                        &composed_base,
                        dib_slice,
                        phys_w as usize,
                        phys_h as usize,
                        ppp,
                        g_rect,
                        banner_coords,
                        banner_country_iso2,
                        globe_cfg,
                        globe_colors,
                        anim_secs,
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

        render_and_present(1.0, 28, false, true, 0.0);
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
        let mut anim_elapsed_secs: f32 = 0.0;
        let mut msg: MSG = std::mem::zeroed();

        loop {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_CLOSE {
                    win_state.close_signaled.store(true, Ordering::SeqCst);
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if win_state.close_signaled.load(Ordering::SeqCst) {
                break;
            }

            if win_state.dismiss_clicked.swap(false, Ordering::SeqCst) {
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
            anim_elapsed_secs += dt.max(0.0);

            let Some((alpha, remaining_ratio)) = lifecycle.step(dt, is_hovered) else {
                break;
            };

            let ratio_bucket = (remaining_ratio * 420.0).round() as i32;
            let bar_dirty = ratio_bucket != last_ratio_bucket;
            if bar_dirty {
                last_ratio_bucket = ratio_bucket;
            }

            render_and_present(remaining_ratio, alpha, is_hovered, bar_dirty, anim_elapsed_secs);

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
            wrap_mode: egui::TextureWrapMode::ClampToEdge,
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
    fn test_soft_texture_repeat_wrap_mode_tiles_seamlessly() {
        let pixels = vec![
            [255, 0, 0, 255],   // (0, 0) red
            [0, 255, 0, 255],   // (1, 0) green
            [0, 0, 255, 255],   // (0, 1) blue
            [255, 255, 0, 255], // (1, 1) yellow
        ];

        // Repeat (nearest): periodic across positive and negative tile offsets
        let repeat_nearest = SoftTexture {
            width: 2,
            height: 2,
            pixels: pixels.clone(),
            linear: false,
            wrap_mode: egui::TextureWrapMode::Repeat,
        };
        assert_eq!(repeat_nearest.sample(0.25, 0.25), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(repeat_nearest.sample(1.25, 2.25), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(repeat_nearest.sample(-1.75, -0.75), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(repeat_nearest.sample(1.75, 0.25), [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(repeat_nearest.sample(0.25, 1.75), [0.0, 0.0, 1.0, 1.0]);

        // Repeat (bilinear): seamless wrap across u = 0.0 / 1.0 boundary (50% red + 50% green on row 0)
        let repeat_linear = SoftTexture {
            linear: true,
            ..repeat_nearest
        };
        let seam_0 = repeat_linear.sample(0.0, 0.25);
        let seam_1 = repeat_linear.sample(1.0, 0.25);
        let seam_2 = repeat_linear.sample(-2.0, 0.25);
        for s in [seam_0, seam_1, seam_2] {
            assert!((s[0] - 0.5).abs() < 1e-4, "expected 0.5 R at repeat seam, got {:?}", s);
            assert!((s[1] - 0.5).abs() < 1e-4, "expected 0.5 G at repeat seam, got {:?}", s);
            assert!(s[2].abs() < 1e-4, "expected 0.0 B at repeat seam, got {:?}", s);
        }

        // MirroredRepeat: reflects symmetrically across u = 1.0
        let mirrored = SoftTexture {
            width: 2,
            height: 2,
            pixels,
            linear: true,
            wrap_mode: egui::TextureWrapMode::MirroredRepeat,
        };
        assert_eq!(mirrored.sample(0.25, 0.25), mirrored.sample(1.75, 0.25));
        assert_eq!(mirrored.sample(0.75, 0.25), mirrored.sample(1.25, 0.25));

        // Verify EguiSoftwareRenderer preserves delta.options.wrap_mode
        let mut soft = EguiSoftwareRenderer::new();
        let img = egui::ColorImage::from_rgba_unmultiplied([2, 2], &[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ]);
        let delta = egui::epaint::ImageDelta::full(
            img,
            egui::TextureOptions {
                magnification: egui::TextureFilter::Linear,
                minification: egui::TextureFilter::Linear,
                wrap_mode: egui::TextureWrapMode::Repeat,
                mipmap_mode: None,
            },
        );
        let tid = egui::TextureId::Managed(42);
        soft.apply_textures_set(&[(tid, delta)]);
        let stored = soft.textures.get(&tid).expect("texture stored");
        assert_eq!(stored.wrap_mode, egui::TextureWrapMode::Repeat);
        soft.accum_fb = vec![[0.0; 4]; 16];
        soft.aurora_shell_scratch = vec![0u8; 64];
        soft.clear();
        assert!(soft.textures.is_empty());
        assert_eq!(soft.accum_fb.capacity(), 0);
        assert_eq!(soft.aurora_shell_scratch.capacity(), 0);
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

    #[test]
    fn test_server_popup_solid_themed_globe_renders_across_themes_and_skips_non_server() {
        use crate::config::{OverlayGlobeStyle, UiTheme};
        use crate::ui::i18n::AppLanguage;
        let cases = [
            (
                "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)",
                UiTheme::OxideMidnight,
                OverlayGlobeStyle::WorldGlobe,
                None,
                150u32,
                AppLanguage::English,
            ),
            (
                "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)",
                UiTheme::OxideMidnight,
                OverlayGlobeStyle::GlobeCloseUp,
                None,
                150u32,
                AppLanguage::English,
            ),
            (
                "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)",
                UiTheme::OxideMidnight,
                OverlayGlobeStyle::CountryOnly,
                None,
                150u32,
                AppLanguage::Hmong,
            ),
            (
                "United States, Ashburn, Virginia (Roblox)\nServer IP: 128.116.53.33 (18 ms)",
                UiTheme::NordicAurora,
                OverlayGlobeStyle::CountryOnly,
                None,
                150u32,
                AppLanguage::English,
            ),
            (
                "Server Location: Tokyo, Japan\nServer IP: 128.116.120.33 (38 ms)",
                UiTheme::JapaneseSakura,
                OverlayGlobeStyle::CountryOnly,
                None,
                150u32,
                AppLanguage::Japanese,
            ),
            (
                "Iceland, Reykjavik (Roblox)\nServer IP: 185.22.14.10 (94 ms)",
                UiTheme::ObsidianGold,
                OverlayGlobeStyle::CountryOnly,
                None,
                150u32,
                AppLanguage::Spanish,
            ),
        ];

        let mut rendered = Vec::with_capacity(cases.len());
        for (msg, theme, style, custom_zoom, thresh, lang) in cases {
            let img = render_banner_to_rgba_image_with_options(
                "OxideStrap - Connected to Server",
                msg,
                1.5,
                0.78,
                OverlayOptions {
                    ui_theme: theme,
                    globe_style: style,
                    map_custom_zoom: custom_zoom,
                    high_ping_alert_threshold_ms: thresh,
                    ui_language: lang,
                    ..Default::default()
                },
            );
            assert_eq!(img.width(), (OVERLAY_WIDTH * 1.5).round() as u32);
            assert_eq!(img.height(), (OVERLAY_HEIGHT * 1.5).round() as u32);
            // Map region (left side of inner card) must contain bright glowing beacon pixels
            let mut glow_core_px = 0usize;
            for y in 75..215 {
                for x in 30..160 {
                    let p = img.get_pixel(x, y);
                    if p[3] > 220 && p[0].max(p[1]).max(p[2]) > 210 {
                        glow_core_px += 1;
                    }
                }
            }
            assert!(
                glow_core_px >= 12,
                "Expected glowing location beacon inside map for theme {:?} style {:?}, got {}",
                theme,
                style,
                glow_core_px
            );
            rendered.push(img);
        }

        // Auto-fit vs Custom Zoom 4.5x on US must render distinctly
        assert_ne!(rendered[0].as_raw(), rendered[1].as_raw());

        // Same location + theme across the 3 map styles must render distinctly
        let world_us = render_banner_to_rgba_image_with_options(
            "OxideStrap - Connected to Server",
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)",
            1.0,
            0.78,
            OverlayOptions {
                globe_style: OverlayGlobeStyle::WorldGlobe,
                ..Default::default()
            },
        );
        let closeup_us = render_banner_to_rgba_image_with_options(
            "OxideStrap - Connected to Server",
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)",
            1.0,
            0.78,
            OverlayOptions {
                globe_style: OverlayGlobeStyle::GlobeCloseUp,
                ..Default::default()
            },
        );
        let country_us = render_banner_to_rgba_image_with_options(
            "OxideStrap - Connected to Server",
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)",
            1.0,
            0.78,
            OverlayOptions {
                globe_style: OverlayGlobeStyle::CountryOnly,
                ..Default::default()
            },
        );
        assert_ne!(world_us.as_raw(), closeup_us.as_raw());
        assert_ne!(closeup_us.as_raw(), country_us.as_raw());
        assert_ne!(world_us.as_raw(), country_us.as_raw());

        // Embedded real-time preview helper must produce a valid texture and clear cleanly
        let preview_ctx = egui::Context::default();
        let mut preview = EmbeddedHudPreviewState::default();
        let live_frame = preview.render_live_frame(
            &preview_ctx,
            "OxideStrap - Connected to Server",
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)",
            &OverlayOptions::default(),
            0.4,
        );
        assert!(live_frame.is_some());
        preview.clear();
        assert!(preview.texture.is_none());

        // UpdateAvailable banners must not resolve coordinates or allocate a map
        let upd = ParsedOverlayBanner::parse(
            "OxideStrap - Roblox Update Available",
            "New client build version-abc123 is live.",
        );
        assert_eq!(upd.coords, None);
        assert_eq!(upd.country_iso2, None);

        if let Ok(out_path) = std::env::var("OXIDESTRAP_DUMP_GLOBE_PREVIEW") {
            let pad = 16u32;
            let card_w = rendered[0].width();
            let card_h = rendered[0].height();
            let cols = 2u32;
            let rows = ((rendered.len() as u32) + cols - 1) / cols;
            let mut sheet = image::RgbaImage::from_pixel(
                card_w * cols + pad * (cols + 1),
                card_h * rows + pad * (rows + 1),
                image::Rgba([10, 12, 16, 255]),
            );
            for (i, card) in rendered.iter().enumerate() {
                let col = (i as u32) % cols;
                let row = (i as u32) / cols;
                let ox = pad + col * (card_w + pad);
                let oy = pad + row * (card_h + pad);
                for y in 0..card_h {
                    for x in 0..card_w {
                        let s = card.get_pixel(x, y);
                        let a = s[3] as f32 / 255.0;
                        let inv = 1.0 - a;
                        let bg = sheet.get_pixel(ox + x, oy + y);
                        let r = (s[0] as f32 * a + bg[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                        let g = (s[1] as f32 * a + bg[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                        let b = (s[2] as f32 * a + bg[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
                        sheet.put_pixel(ox + x, oy + y, image::Rgba([r, g, b, 255]));
                    }
                }
            }
            let _ = sheet.save(&out_path);
        }
    }

    #[test]
    fn test_embedded_hud_preview_animates_theme_backdrop_outside_globe_cleanly() {
        let ctx = egui::Context::default();
        let mut preview = EmbeddedHudPreviewState::default();
        let opts = OverlayOptions {
            ui_theme: crate::config::UiTheme::NordicAurora,
            theme_ambient_effects: true,
            show_map: false, // Disable globe so ONLY the animated theme backdrop can change pixels!
            ..Default::default()
        };
        let title = "OxideStrap - Connected to Server";
        let msg = "United States, Los Angeles, California\nServer IP: 128.116.63.1 (22 ms)";

        assert!(preview.render_live_frame(&ctx, title, msg, &opts, 0.25).is_some());
        let f0 = preview.frame_bgra.clone();
        assert!(preview.render_live_frame(&ctx, title, msg, &opts, 1.75).is_some());
        let f1 = preview.frame_bgra.clone();

        // Corners stay strictly alpha == 0
        let pw = preview.phys_w;
        let ph = preview.phys_h;
        for &(x, y) in &[(0usize, 0usize), (pw - 1, 0), (0, ph - 1), (pw - 1, ph - 1)] {
            assert_eq!(f0[(y * pw + x) * 4 + 3], 0);
            assert_eq!(f1[(y * pw + x) * 4 + 3], 0);
        }

        let changed_bg_px = f0
            .chunks_exact(4)
            .zip(f1.chunks_exact(4))
            .filter(|(a, b)| {
                a[0].abs_diff(b[0]) > 4 || a[1].abs_diff(b[1]) > 4 || a[2].abs_diff(b[2]) > 4
            })
            .count();
        assert!(
            changed_bg_px > 250,
            "Server HUD theme backdrop must visibly animate across frames (changed_bg_px={})",
            changed_bg_px
        );
    }

    #[test]
    fn test_dashboard_info_card_renders_clean_non_empty_card_with_volumetric_aurora_and_globe() {
        let title = "OxideStrap - Connected to Server";
        let msg = "United States, Los Angeles, California\nServer IP: 128.116.63.1 (22 ms)";
        let opts_a = OverlayOptions {
            ui_theme: crate::config::UiTheme::NordicAurora,
            theme_ambient_effects: true,
            show_map: true,
            show_flags: true,
            show_coordinates: true,
            ..Default::default()
        }
        .with_session_seed(0x1122_3344_5566_7788);
        let opts_b = opts_a.clone().with_session_seed(0x99AA_BBCC_DDEE_FF01);

        assert!(uses_volumetric_aurora(&opts_a).is_some());
        assert!(build_hud_backdrop_mesh(
            &opts_a,
            HudRenderMode::DashboardInfoCardOnly.card_size(),
            1.25
        )
        .is_none());

        let img_a = render_dashboard_info_card_to_rgba_image(title, msg, 1.5, opts_a.clone());
        let expected_w = (OVERLAY_WIDTH * 1.5).round() as u32;
        let expected_h = (DASHBOARD_HUD_CARD_HEIGHT * 1.5).round() as u32;
        assert_eq!(img_a.dimensions(), (expected_w, expected_h));

        // Exterior corners outside rounded radius must stay 100% transparent (zero corner bleed)
        for &(cx, cy) in &[
            (0u32, 0u32),
            (expected_w - 1, 0),
            (0, expected_h - 1),
            (expected_w - 1, expected_h - 1),
        ] {
            assert_eq!(
                img_a.get_pixel(cx, cy)[3],
                0,
                "Expected transparent rounded corner at ({}, {})",
                cx,
                cy
            );
        }

        // Visible 3D volumetric emerald/teal aurora glow pixels in card background
        let aurora_emerald_px = img_a
            .pixels()
            .filter(|p| p[3] > 200 && p[1] >= 75 && p[1] > p[0].saturating_add(15))
            .count();
        assert!(
            aurora_emerald_px > 200,
            "Expected volumetric Nordic Aurora emerald/teal pixels in dashboard info card, got {}",
            aurora_emerald_px
        );

        // Glowing globe beacon pixels inside the left 76x76 globe area (scaled 1.5x)
        let mut globe_bright_px = 0usize;
        for y in 20..(expected_h - 20) {
            for x in 20..165 {
                let p = img_a.get_pixel(x, y);
                if p[3] > 220 && p[0].max(p[1]).max(p[2]) > 200 {
                    globe_bright_px += 1;
                }
            }
        }
        assert!(
            globe_bright_px >= 16,
            "Expected visible animated globe & beacon on left of dashboard card, got {}",
            globe_bright_px
        );

        // Crisp text glyph pixels on the right info stack
        let mut right_text_px = 0usize;
        for y in 16..(expected_h - 16) {
            for x in 170..(expected_w - 16) {
                let p = img_a.get_pixel(x, y);
                if p[3] > 200 && p[0] > 180 && p[1] > 190 && p[2] > 190 {
                    right_text_px += 1;
                }
            }
        }
        assert!(
            right_text_px > 120,
            "Expected crisp text glyphs in right info stack of dashboard card, got {}",
            right_text_px
        );

        // Distinct session_effect_seed must produce distinct volumetric aurora pixels
        let img_b = render_dashboard_info_card_to_rgba_image(title, msg, 1.5, opts_b);
        assert_ne!(img_a.as_raw(), img_b.as_raw());

        // EmbeddedHudPreviewState supports both DashboardInfoCardOnly and FullBanner cleanly
        let ctx = egui::Context::default();
        let mut preview = EmbeddedHudPreviewState::default();
        let (_, card_sz) = preview
            .render_dashboard_info_card_frame(&ctx, title, msg, &opts_a, 0.4)
            .expect("dashboard info card frame must render");
        assert_eq!(card_sz, egui::vec2(OVERLAY_WIDTH, DASHBOARD_HUD_CARD_HEIGHT));
        let frame0 = preview.frame_bgra.clone();
        assert!(preview
            .render_dashboard_info_card_frame(&ctx, title, msg, &opts_a, 1.9)
            .is_some());
        assert_ne!(frame0, preview.frame_bgra);

        let (_, full_sz) = preview
            .render_live_frame(&ctx, title, msg, &opts_a, 0.4)
            .expect("switching back to full banner must render cleanly");
        assert_eq!(full_sz, egui::vec2(OVERLAY_WIDTH, OVERLAY_HEIGHT));
    }

    #[test]
    fn test_truncate_to_pixel_width_respects_cjk_wide_glyphs() {
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);
        crate::ui::style::StyleManager::ensure_fonts_for_language(
            &ctx,
            crate::ui::i18n::AppLanguage::Japanese,
        );

        // 24 wide CJK glyphs vs 24 narrow ASCII 'i' characters
        let cjk_text = "\u{6771}\u{4EAC}\u{90FD}\u{65B0}\u{5BBF}\u{533A}\u{897F}\u{65B0}\u{5BBF}\u{30B5}\u{30FC}\u{30D0}\u{30FC}\u{63A5}\u{7D9A}\u{5148}\u{30CD}\u{30C3}\u{30C8}\u{30EF}\u{30FC}\u{30AF}\u{5730}\u{57DF}";
        let narrow_ascii = "iiiiiiiiiiiiiiiiiiiiiiii";
        let max_w = 110.0_f32;
        let font_id = egui::FontId::proportional(12.0);

        let mut cjk_out = String::new();
        let mut ascii_out = String::new();
        let mut cjk_rendered_w = 0.0_f32;
        let mut ascii_rendered_w = 0.0_f32;

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 120.0),
                )),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                cjk_out = truncate_to_pixel_width(&painter, cjk_text, &font_id, max_w);
                ascii_out = truncate_to_pixel_width(&painter, narrow_ascii, &font_id, max_w);
                cjk_rendered_w = painter
                    .layout_no_wrap(cjk_out.clone(), font_id.clone(), egui::Color32::WHITE)
                    .rect
                    .width();
                ascii_rendered_w = painter
                    .layout_no_wrap(ascii_out.clone(), font_id.clone(), egui::Color32::WHITE)
                    .rect
                    .width();
            },
        );

        assert_eq!(ascii_out, narrow_ascii, "Narrow ASCII string must fit without truncation");
        assert!(
            cjk_out.ends_with("..."),
            "Wide CJK string must truncate to pixel budget: {:?}",
            cjk_out
        );
        assert!(
            cjk_out.chars().count() < narrow_ascii.chars().count(),
            "CJK truncation must keep fewer chars than narrow ASCII ({} vs {})",
            cjk_out.chars().count(),
            narrow_ascii.chars().count()
        );
        assert!(
            cjk_rendered_w <= max_w + 0.5,
            "Truncated CJK width ({:.2}) exceeded max_w ({:.2})",
            cjk_rendered_w,
            max_w
        );
        assert!(
            ascii_rendered_w <= max_w + 0.5,
            "ASCII width ({:.2}) exceeded max_w ({:.2})",
            ascii_rendered_w,
            max_w
        );
    }

    #[test]
    fn test_native_hud_card_cache_renders_live_preview_and_dashboard_card_without_software_rasterizer() {
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);

        let title = "OxideStrap - Connected to Server";
        let msg_22ms =
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)";
        let msg_48ms =
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (48 ms)";
        let msg_high_ping =
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (215 ms)";

        let mut opts = OverlayOptions {
            ui_theme: crate::config::UiTheme::NordicAurora,
            theme_ambient_effects: true,
            globe_style: crate::config::OverlayGlobeStyle::WorldGlobe,
            show_map: true,
            show_flags: true,
            show_coordinates: true,
            ..Default::default()
        };

        let mut live_cache = NativeHudCardCache::default();
        let run_live = |cache: &mut NativeHudCardCache,
                        msg: &str,
                        o: &OverlayOptions,
                        anim_secs: f32| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 240.0),
                )),
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(1.0);
            ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    cache.render_live_preview_native(ui, title, msg, o, anim_secs);
                });
            })
        };

        // Pass 1: builds compact 76x76 (~23 KB) static globe texture once
        let out1 = run_live(&mut live_cache, msg_22ms, &opts, 0.35);
        assert!(!out1.shapes.is_empty());
        assert_eq!(live_cache.globe_rebuild_count, 1);
        let globe_tex_1 = live_cache
            .globe_tex
            .as_ref()
            .expect("native globe texture must be cached");
        assert_eq!(globe_tex_1.size(), [76, 76]);
        assert!(globe_tex_1.byte_size() <= 24 * 1024);
        let first_globe_id = globe_tex_1.id();
        assert!(live_cache.icon_tex.is_some());
        assert!(live_cache.country_flag_tex.is_some());

        // Pass 2: ping updates (including crossing high-ping threshold!), beacon slider drags,
        // duration/corner changes, and animation frames MUST reuse the exact globe texture (0 rebuilds!)
        opts.beacon_pulse_speed = 2.2;
        opts.beacon_scale = 1.45;
        opts.duration_secs = 9.5;
        opts.position = crate::config::OverlayPosition::BottomLeft;
        let _ = run_live(&mut live_cache, msg_48ms, &opts, 1.15);
        let _ = run_live(&mut live_cache, msg_high_ping, &opts, 2.05);
        assert_eq!(
            live_cache.globe_rebuild_count, 1,
            "Ping updates & beacon/duration/corner changes must NEVER rebuild static globe texture"
        );
        assert_eq!(
            live_cache.globe_tex.as_ref().unwrap().id(),
            first_globe_id
        );

        // Pass 3: switching globe style to CountryOnly rebuilds globe & projects exact beacon coord
        opts.globe_style = crate::config::OverlayGlobeStyle::CountryOnly;
        let _ = run_live(&mut live_cache, msg_22ms, &opts, 2.4);
        assert_eq!(live_cache.globe_rebuild_count, 2);
        let pos = live_cache
            .globe_beacon_norm_pos
            .expect("CountryOnly must resolve normalized beacon position");
        assert!(
            (0.05..=0.95).contains(&pos.x) && (0.05..=0.95).contains(&pos.y),
            "CountryOnly beacon norm pos out of globe bounds: {:?}",
            pos
        );

        // Dashboard Info-Only Native Card: renders cleanly with ZERO icon header & reuses globe across pings
        let mut dash_cache = NativeHudCardCache::default();
        let mut dash_rect_h = 0.0_f32;
        let run_dash = |cache: &mut NativeHudCardCache,
                        msg: &str,
                        o: &OverlayOptions,
                        anim_secs: f32,
                        out_h: &mut f32| {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 200.0),
                )),
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(1.0);
            ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let before_y = ui.cursor().min.y;
                    cache.render_dashboard_info_card_native(ui, title, msg, o, anim_secs);
                    *out_h = ui.cursor().min.y - before_y;
                });
            })
        };

        let dash_out = run_dash(&mut dash_cache, msg_22ms, &opts, 0.5, &mut dash_rect_h);
        assert!(!dash_out.shapes.is_empty());
        assert!(
            dash_rect_h >= DASHBOARD_HUD_CARD_HEIGHT && dash_rect_h <= DASHBOARD_HUD_CARD_HEIGHT + 12.0,
            "Unexpected dashboard card vertical allocation: {}",
            dash_rect_h
        );
        assert!(
            dash_cache.icon_tex.is_none(),
            "Dashboard info-only card must not load OXIDESTRAP header icon"
        );
        assert_eq!(dash_cache.globe_rebuild_count, 1);

        opts.beacon_pulse_speed = 0.7;
        opts.beacon_scale = 0.85;
        let _ = run_dash(&mut dash_cache, msg_48ms, &opts, 1.8, &mut dash_rect_h);
        assert_eq!(dash_cache.globe_rebuild_count, 1);

        // Clearing drops all cached textures cleanly
        live_cache.clear();
        dash_cache.clear();
        assert!(live_cache.globe_tex.is_none());
        assert!(live_cache.icon_tex.is_none());
        assert!(live_cache.country_flag_tex.is_none());
        assert!(live_cache.subdiv_flag_tex.is_none());
        assert!(live_cache.parsed_banner.is_none());
        assert!(dash_cache.globe_tex.is_none());
    }

    #[test]
    fn test_extract_ip_and_ping_handles_non_ascii_pipe_strings_without_panicking() {
        // Japanese / multi-byte UTF-8 after '|' where byte offset 5 or len-2 splits a char
        let (ip_jp, ping_jp) =
            ParsedOverlayBanner::extract_ip_and_ping("128.116.50.10 | 遅延: 42ミリ秒");
        assert_eq!(ip_jp, "128.116.50.10 | 遅延: 42ミリ秒");
        assert_eq!(ping_jp, None);

        // ASCII "Ping:" followed by multi-byte suffix (byte len-2 splits a Japanese char)
        let (ip_mix, ping_mix) =
            ParsedOverlayBanner::extract_ip_and_ping("128.116.50.10 | Ping: 42ミリ");
        assert_eq!(ip_mix, "128.116.50.10 | Ping: 42ミリ");
        assert_eq!(ping_mix, None);

        // Valid ASCII ping after '|' continues to parse accurately
        let (ip_ok, ping_ok) =
            ParsedOverlayBanner::extract_ip_and_ping("128.116.50.10 | Ping: 37ms");
        assert_eq!(ip_ok, "128.116.50.10");
        assert_eq!(ping_ok, Some(37));

        // Negative secondary-monitor work area coordinates remain intact
        let (neg_x, neg_y) = compute_overlay_workarea_origin(
            -1920,
            0,
            0,
            1040,
            420,
            136,
            1.0,
            crate::config::OverlayPosition::TopRight,
        );
        assert!(neg_x < 0, "Secondary left-monitor X must stay negative (got {})", neg_x);
        assert!(neg_y >= 0);
    }

    #[test]
    fn test_truncate_to_pixel_width_left_truncates_preshaped_rtl_arabic() {
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);
        crate::ui::style::StyleManager::ensure_fonts_for_language(
            &ctx,
            crate::ui::i18n::AppLanguage::Arabic,
        );

        // Shape a real Arabic sentence via i18n::shape_arabic_for_egui so the sentence start
        // sits on the RIGHT end and the tail sits on the LEFT end (matching live egui HUD labels).
        let start_word = crate::ui::i18n::shape_arabic_for_egui("بداية");
        let rtl_sample = crate::ui::i18n::shape_arabic_for_egui(
            "بداية الجملة العربية الطويلة جداً للتحقق من القص الصحيح من جهة اليسار",
        );

        let mut truncated = String::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let font_id = egui::FontId::proportional(13.0);
            truncated = truncate_to_pixel_width(&painter, &rtl_sample, &font_id, 110.0);
        });

        assert!(
            truncated.starts_with("..."),
            "Pre-shaped RTL Arabic text must truncate from the LEFT (got {:?})",
            truncated
        );
        assert!(
            truncated.ends_with(&start_word),
            "Pre-shaped RTL Arabic left-truncation must preserve the sentence start on the right (got {:?}, expected suffix {:?})",
            truncated,
            start_word
        );
    }

    #[test]
    fn test_narrow_hud_cards_have_zero_right_border_overflow_or_header_collision() {
        fn collect_text_rects(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Text(t) => {
                    let r = t.visual_bounding_rect();
                    if r.is_positive() {
                        out.push(r);
                    }
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_text_rects(child, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);

        let title = "OxideStrap - Connected to Server";
        let messages = [
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (22 ms)",
            "United States, Los Angeles, California (Roblox)\nServer IP: 128.116.63.1 (245 ms)",
            "United Kingdom, London, England (Roblox)\nServer IP: 128.116.102.40",
        ];
        let opts = OverlayOptions {
            show_map: true,
            show_flags: true,
            show_coordinates: true,
            show_formal_country_name: true,
            show_formal_state_name: true,
            high_ping_alert_threshold_ms: 150,
            theme_ambient_effects: false,
            ..Default::default()
        };

        let mut live_cache = NativeHudCardCache::default();
        let mut dash_cache = NativeHudCardCache::default();

        for width in [290.0_f32, 350.0_f32] {
            for msg in messages {
                // 1. Live Preview Native Card
                let mut raw_live = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 220.0),
                    )),
                    ..Default::default()
                };
                raw_live
                    .viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .native_pixels_per_point = Some(1.0);
                let live_out = ctx.run(raw_live, |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::none())
                        .show(ctx, |ui| {
                            live_cache.render_live_preview_native(ui, title, msg, &opts, 0.5);
                        });
                });
                assert!(!live_out.shapes.is_empty());

                let mut live_text_rects = Vec::new();
                for clipped in &live_out.shapes {
                    let b = clipped.shape.visual_bounding_rect();
                    if b.is_positive() {
                        let vis = b.intersect(clipped.clip_rect);
                        if vis.is_positive() {
                            assert!(
                                vis.right() <= width + 0.5,
                                "render_live_preview_native overflowed {}px right border: vis={:?}",
                                width,
                                vis
                            );
                        }
                    }
                    collect_text_rects(&clipped.shape, &mut live_text_rects);
                }
                for r in &live_text_rects {
                    assert!(
                        r.right() <= width + 0.5,
                        "render_live_preview_native text exceeded {}px right border: rect={:?}",
                        width,
                        r
                    );
                }
                for i in 0..live_text_rects.len() {
                    for j in (i + 1)..live_text_rects.len() {
                        let inter = live_text_rects[i].intersect(live_text_rects[j]);
                        assert!(
                            !(inter.width() > 0.5 && inter.height() > 1.0),
                            "render_live_preview_native text collision at {}px: {:?} vs {:?}",
                            width,
                            live_text_rects[i],
                            live_text_rects[j]
                        );
                    }
                }

                // 2. Dashboard Info-Only Native Card
                let mut raw_dash = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 160.0),
                    )),
                    ..Default::default()
                };
                raw_dash
                    .viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .native_pixels_per_point = Some(1.0);
                let dash_out = ctx.run(raw_dash, |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::none())
                        .show(ctx, |ui| {
                            dash_cache.render_dashboard_info_card_native(ui, title, msg, &opts, 0.5);
                        });
                });
                assert!(!dash_out.shapes.is_empty());

                let mut dash_text_rects = Vec::new();
                for clipped in &dash_out.shapes {
                    let b = clipped.shape.visual_bounding_rect();
                    if b.is_positive() {
                        let vis = b.intersect(clipped.clip_rect);
                        if vis.is_positive() {
                            assert!(
                                vis.right() <= width + 0.5,
                                "render_dashboard_info_card_native overflowed {}px right border: vis={:?}",
                                width,
                                vis
                            );
                        }
                    }
                    collect_text_rects(&clipped.shape, &mut dash_text_rects);
                }
                for r in &dash_text_rects {
                    assert!(
                        r.right() <= width + 0.5,
                        "render_dashboard_info_card_native text exceeded {}px right border: rect={:?}",
                        width,
                        r
                    );
                }
                for i in 0..dash_text_rects.len() {
                    for j in (i + 1)..dash_text_rects.len() {
                        let inter = dash_text_rects[i].intersect(dash_text_rects[j]);
                        assert!(
                            !(inter.width() > 0.5 && inter.height() > 1.0),
                            "render_dashboard_info_card_native text collision at {}px: {:?} vs {:?}",
                            width,
                            dash_text_rects[i],
                            dash_text_rects[j]
                        );
                    }
                }
            }
        }
    }
}
