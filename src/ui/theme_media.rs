use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Rounding, Shape, TextureHandle, TextureOptions, Vec2};
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, DynamicImage, GenericImageView};
use sha2::{Digest, Sha256};

use crate::config::{BackgroundFitMode, CustomTheme, Paths};
use crate::ui::themes::build_rounded_rect_clip_poly;

pub const MAX_MEDIA_FILE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_MEDIA_DIM: u32 = 960;
const MAX_GIF_FRAMES: usize = 160;
const MAX_CACHED_MEDIA_ITEMS: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MediaCacheKey {
    path: PathBuf,
    len: u64,
    mtime_nanos: u128,
}

#[derive(Clone)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub delay_secs: f64,
}

#[derive(Clone)]
pub struct DecodedThemeMedia {
    pub width: u32,
    pub height: u32,
    pub is_animated: bool,
    pub frames: Vec<DecodedFrame>,
    pub cumulative_ends: Vec<f64>,
    pub total_duration_secs: f64,
}

impl DecodedThemeMedia {
    /// Deterministically selects the active frame index for `(time_secs, gif_speed)`.
    pub fn frame_index_at(&self, time_secs: f64, gif_speed: f32) -> usize {
        if self.frames.len() <= 1 || self.total_duration_secs <= 1e-6 {
            return 0;
        }
        let speed = if gif_speed.is_finite() {
            (gif_speed as f64).clamp(0.25, 2.5)
        } else {
            1.0
        };
        let t = (time_secs.max(0.0) * speed).rem_euclid(self.total_duration_secs);
        match self
            .cumulative_ends
            .binary_search_by(|end| end.partial_cmp(&t).unwrap_or(std::cmp::Ordering::Less))
        {
            Ok(idx) => (idx + 1).min(self.frames.len() - 1),
            Err(idx) => idx.min(self.frames.len() - 1),
        }
    }

    pub fn summary_label(&self) -> String {
        if self.is_animated {
            format!(
                "ANIMATED GIF ({} frames, {}x{})",
                self.frames.len(),
                self.width,
                self.height
            )
        } else {
            format!("STATIC IMAGE ({}x{})", self.width, self.height)
        }
    }
}

struct MediaCacheEntry {
    media: Arc<DecodedThemeMedia>,
    last_used_seq: u64,
}

#[derive(Default)]
struct GlobalMediaCache {
    seq: u64,
    entries: HashMap<MediaCacheKey, MediaCacheEntry>,
}

static GLOBAL_MEDIA_CACHE: OnceLock<Mutex<GlobalMediaCache>> = OnceLock::new();

fn media_cache() -> &'static Mutex<GlobalMediaCache> {
    GLOBAL_MEDIA_CACHE.get_or_init(|| Mutex::new(GlobalMediaCache::default()))
}

#[derive(Clone, Default)]
struct ContextTextureCache {
    entries: HashMap<(MediaCacheKey, usize), TextureHandle>,
}

fn downscale_if_needed(img: DynamicImage) -> (u32, u32, Vec<u8>) {
    let (w, h) = img.dimensions();
    let max_side = w.max(h);
    let final_img = if max_side > MAX_MEDIA_DIM && max_side > 0 {
        let scale = (MAX_MEDIA_DIM as f32) / (max_side as f32);
        let nw = ((w as f32) * scale).round().max(1.0) as u32;
        let nh = ((h as f32) * scale).round().max(1.0) as u32;
        img.resize_exact(nw, nh, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = final_img.to_rgba8();
    let (fw, fh) = rgba.dimensions();
    (fw, fh, rgba.into_raw())
}

/// Decodes PNG, JPEG, WebP, or single/multi-frame GIF bytes into a normalized `DecodedThemeMedia`.
pub fn decode_theme_media_bytes(bytes: &[u8]) -> Result<DecodedThemeMedia, String> {
    if bytes.is_empty() {
        return Err("Media file is empty.".to_string());
    }
    if bytes.len() as u64 > MAX_MEDIA_FILE_BYTES {
        return Err(format!(
            "Media file exceeds {} MB safety limit.",
            MAX_MEDIA_FILE_BYTES / (1024 * 1024)
        ));
    }

    let is_gif_magic = bytes.len() >= 6 && (&bytes[..6] == b"GIF89a" || &bytes[..6] == b"GIF87a");
    if is_gif_magic {
        let decoder = GifDecoder::new(Cursor::new(bytes))
            .map_err(|e| format!("Failed to decode GIF header: {}", e))?;
        let raw_frames = decoder
            .into_frames()
            .collect_frames()
            .map_err(|e| format!("Failed to decode GIF frames: {}", e))?;
        if raw_frames.is_empty() {
            return Err("GIF contains zero frames.".to_string());
        }

        // Uniformly subsample ultra-long GIFs while preserving total animation timing
        let stride = ((raw_frames.len() + MAX_GIF_FRAMES - 1) / MAX_GIF_FRAMES).max(1);
        let mut frames = Vec::with_capacity((raw_frames.len() / stride).max(1));
        let mut cumulative_ends = Vec::with_capacity((raw_frames.len() / stride).max(1));
        let mut total_dur = 0.0_f64;
        let mut pending_delay = 0.0_f64;

        for (idx, frame) in raw_frames.into_iter().enumerate() {
            let (num, den) = frame.delay().numer_denom_ms();
            let raw_ms = if den == 0 {
                100.0
            } else {
                (num as f64) / (den as f64)
            };
            let clamped_secs = (raw_ms / 1000.0).clamp(0.02, 5.0);
            pending_delay += clamped_secs;

            if idx % stride == 0 {
                let dyn_img = DynamicImage::ImageRgba8(frame.into_buffer());
                let (w, h, rgba) = downscale_if_needed(dyn_img);
                let dur = pending_delay.max(0.02);
                total_dur += dur;
                cumulative_ends.push(total_dur);
                frames.push(DecodedFrame {
                    width: w,
                    height: h,
                    rgba,
                    delay_secs: dur,
                });
                pending_delay = 0.0;
            }
        }
        if pending_delay > 0.0 {
            if let Some(last) = frames.last_mut() {
                last.delay_secs += pending_delay;
                total_dur += pending_delay;
                if let Some(last_end) = cumulative_ends.last_mut() {
                    *last_end = total_dur;
                }
            }
        }

        let (width, height) = frames
            .first()
            .map(|f| (f.width, f.height))
            .unwrap_or((1, 1));
        let is_animated = frames.len() > 1;
        return Ok(DecodedThemeMedia {
            width,
            height,
            is_animated,
            frames,
            cumulative_ends,
            total_duration_secs: total_dur,
        });
    }

    let img = image::load_from_memory(bytes)
        .map_err(|e| format!("Unsupported or invalid image file: {}", e))?;
    let (width, height, rgba) = downscale_if_needed(img);
    if width == 0 || height == 0 {
        return Err("Image has zero dimensions.".to_string());
    }
    Ok(DecodedThemeMedia {
        width,
        height,
        is_animated: false,
        frames: vec![DecodedFrame {
            width,
            height,
            rgba,
            delay_secs: 1.0,
        }],
        cumulative_ends: vec![1.0],
        total_duration_secs: 1.0,
    })
}

fn cache_key_for_path(path: &Path) -> Option<MediaCacheKey> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_MEDIA_FILE_BYTES {
        return None;
    }
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some(MediaCacheKey {
        path: path.to_path_buf(),
        len: meta.len(),
        mtime_nanos,
    })
}

/// Loads (or retrieves from cache) a decoded static image or animated GIF from disk.
pub fn load_cached_theme_media(path: &Path) -> Result<(MediaCacheKey, Arc<DecodedThemeMedia>), String> {
    let key = cache_key_for_path(path)
        .ok_or_else(|| format!("Theme media file missing or exceeds limit: {}", path.display()))?;

    if let Ok(mut guard) = media_cache().lock() {
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        if let Some(entry) = guard.entries.get_mut(&key) {
            entry.last_used_seq = seq;
            return Ok((key, Arc::clone(&entry.media)));
        }
    }

    let bytes = fs::read(path).map_err(|e| format!("Failed to read media file: {}", e))?;
    let decoded = Arc::new(decode_theme_media_bytes(&bytes)?);

    if let Ok(mut guard) = media_cache().lock() {
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        if guard.entries.len() >= MAX_CACHED_MEDIA_ITEMS {
            if let Some(oldest_key) = guard
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_used_seq)
                .map(|(k, _)| k.clone())
            {
                guard.entries.remove(&oldest_key);
            }
        }
        guard.entries.insert(
            key.clone(),
            MediaCacheEntry {
                media: Arc::clone(&decoded),
                last_used_seq: seq,
            },
        );
    }

    Ok((key, decoded))
}

/// Validates and copies an image or animated GIF into `%LocalAppData%\OxideStrap\themes\`
/// so the custom theme remains portable and unaffected if the user deletes the original download.
/// Returns the stored relative filename plus a short summary string.
pub fn import_media_file_for_theme(theme_id: &str, src_path: &Path) -> Result<(String, String), String> {
    if !src_path.is_file() {
        return Err("Selected file does not exist.".to_string());
    }
    let ext = src_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "gif" | "png" | "jpg" | "jpeg" | "webp") {
        return Err("Unsupported format. Please select a .gif, .png, .jpg, or .webp file.".to_string());
    }

    let bytes = fs::read(src_path).map_err(|e| format!("Could not read selected file: {}", e))?;
    let decoded = decode_theme_media_bytes(&bytes)?;
    let summary = decoded.summary_label();

    let themes_dir = Paths::themes_dir();
    fs::create_dir_all(&themes_dir)
        .map_err(|e| format!("Failed to create themes directory: {}", e))?;

    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = hasher.finalize();
    let short_hash: String = digest.iter().take(6).map(|b| format!("{:02x}", b)).collect();
    let safe_id = CustomTheme::sanitize_id(theme_id);
    let rel_name = format!("{}_{}.{}", safe_id, short_hash, ext);
    let dst = themes_dir.join(&rel_name);

    if fs::read(&dst).ok().as_deref() != Some(bytes.as_slice()) {
        fs::write(&dst, &bytes).map_err(|e| format!("Failed to save theme media: {}", e))?;
    }

    Ok((rel_name, summary))
}

/// Clips a convex textured polygon `(Pos2, Pos2 /*uv*/)` against a clockwise rounded-rect clip hull.
fn clip_textured_poly(
    poly: &[(Pos2, Pos2)],
    clip_poly: &[Pos2],
) -> Vec<(Pos2, Pos2)> {
    let mut current: Vec<(Pos2, Pos2)> = poly.to_vec();
    let mut next: Vec<(Pos2, Pos2)> = Vec::with_capacity(32);
    let edge_count = clip_poly.len();

    for e_idx in 0..edge_count {
        if current.len() < 3 {
            return Vec::new();
        }
        let ea = clip_poly[e_idx];
        let eb = clip_poly[(e_idx + 1) % edge_count];
        let ex = eb.x - ea.x;
        let ey = eb.y - ea.y;

        next.clear();
        let len = current.len();
        let mut prev = current[len - 1];
        let mut prev_dist = ex * (prev.0.y - ea.y) - ey * (prev.0.x - ea.x);

        for &curr in &current {
            let curr_dist = ex * (curr.0.y - ea.y) - ey * (curr.0.x - ea.x);
            let prev_in = prev_dist >= 0.0;
            let curr_in = curr_dist >= 0.0;

            let intersect = |a: (Pos2, Pos2), b: (Pos2, Pos2), da: f32, db: f32| -> Option<(Pos2, Pos2)> {
                let denom = da - db;
                if denom.abs() <= 1e-6 {
                    return None;
                }
                let t = (da / denom).clamp(0.0, 1.0);
                let pos = Pos2::new(a.0.x + (b.0.x - a.0.x) * t, a.0.y + (b.0.y - a.0.y) * t);
                let uv = Pos2::new(a.1.x + (b.1.x - a.1.x) * t, a.1.y + (b.1.y - a.1.y) * t);
                Some((pos, uv))
            };

            if curr_in {
                if !prev_in {
                    if let Some(ip) = intersect(prev, curr, prev_dist, curr_dist) {
                        next.push(ip);
                    }
                }
                next.push(curr);
            } else if prev_in {
                if let Some(ip) = intersect(prev, curr, prev_dist, curr_dist) {
                    next.push(ip);
                }
            }
            prev = curr;
            prev_dist = curr_dist;
        }
        std::mem::swap(&mut current, &mut next);
    }
    current
}

/// Computes target screen quad + UV bounds for `Cover`, `Contain`, or `Stretch` fit.
fn compute_fit_quad(
    rect: Rect,
    img_w: u32,
    img_h: u32,
    fit: BackgroundFitMode,
) -> (Rect, Rect) {
    let rw = rect.width().max(1.0);
    let rh = rect.height().max(1.0);
    let iw = (img_w.max(1)) as f32;
    let ih = (img_h.max(1)) as f32;
    let rect_aspect = rw / rh;
    let img_aspect = iw / ih;

    match fit {
        BackgroundFitMode::Stretch => (
            rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        ),
        BackgroundFitMode::Cover => {
            if img_aspect > rect_aspect {
                let uv_w = (rect_aspect / img_aspect).clamp(0.01, 1.0);
                let pad = (1.0 - uv_w) * 0.5;
                (
                    rect,
                    Rect::from_min_max(Pos2::new(pad, 0.0), Pos2::new(1.0 - pad, 1.0)),
                )
            } else {
                let uv_h = (img_aspect / rect_aspect).clamp(0.01, 1.0);
                let pad = (1.0 - uv_h) * 0.5;
                (
                    rect,
                    Rect::from_min_max(Pos2::new(0.0, pad), Pos2::new(1.0, 1.0 - pad)),
                )
            }
        }
        BackgroundFitMode::Contain => {
            let (dw, dh) = if img_aspect > rect_aspect {
                (rw, rw / img_aspect)
            } else {
                (rh * img_aspect, rh)
            };
            let sub = Rect::from_center_size(rect.center(), Vec2::new(dw, dh));
            (
                sub,
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            )
        }
    }
}

/// Paints a custom theme's static image or animated GIF inside `rect`, strictly clipped
/// to `rounding` so zero sharp pixels bleed outside rounded window or preview corners.
/// Returns `true` if animated GIF frames are active (so callers know to keep repainting).
pub fn paint_custom_theme_media(
    ctx: &egui::Context,
    painter: &Painter,
    rect: Rect,
    rounding: Rounding,
    custom: &CustomTheme,
    time_secs: f64,
) -> bool {
    if rect.width() <= 8.0 || rect.height() <= 8.0 {
        return false;
    }
    let Some(media_path) = custom.resolve_media_path() else {
        return false;
    };
    let Ok((key, media)) = load_cached_theme_media(&media_path) else {
        return false;
    };
    let frame_idx = media.frame_index_at(time_secs, custom.gif_speed);
    let Some(frame) = media.frames.get(frame_idx) else {
        return false;
    };

    let cache_id = egui::Id::new("oxidestrap_theme_media_tex_cache");
    let tex_handle: TextureHandle = {
        let existing = ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<ContextTextureCache>(cache_id)
                .entries
                .get(&(key.clone(), frame_idx))
                .cloned()
        });
        if let Some(h) = existing {
            h
        } else {
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width as usize, frame.height as usize],
                &frame.rgba,
            );
            let tex_name = format!(
                "theme_media_{}_{}_{}",
                key.len, key.mtime_nanos, frame_idx
            );
            let handle = ctx.load_texture(tex_name, color_image, TextureOptions::LINEAR);
            ctx.data_mut(|d| {
                let cache = d.get_temp_mut_or_default::<ContextTextureCache>(cache_id);
                // Keep per-context texture cache bounded when user switches many GIFs
                if cache.entries.len() > MAX_GIF_FRAMES * 2 {
                    cache.entries.retain(|(k, _), _| k == &key);
                }
                cache.entries.insert((key.clone(), frame_idx), handle.clone());
            });
            handle
        }
    };

    let (quad_rect, uv_rect) = compute_fit_quad(rect, frame.width, frame.height, custom.media_fit);
    let clip_poly = build_rounded_rect_clip_poly(rect, rounding);
    if clip_poly.len() < 3 {
        return media.is_animated;
    }

    let src_poly = [
        (quad_rect.left_top(), uv_rect.left_top()),
        (quad_rect.right_top(), uv_rect.right_top()),
        (quad_rect.right_bottom(), uv_rect.right_bottom()),
        (quad_rect.left_bottom(), uv_rect.left_bottom()),
    ];
    let clipped = clip_textured_poly(&src_poly, &clip_poly);
    if clipped.len() >= 3 {
        let opacity = if custom.media_opacity.is_finite() {
            custom.media_opacity.clamp(0.05, 1.0)
        } else {
            0.42
        };
        let alpha = (opacity * 255.0).round().clamp(1.0, 255.0) as u8;
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);

        let mut mesh = Mesh::with_texture(tex_handle.id());
        for &(pos, uv) in &clipped {
            mesh.vertices.push(Vertex {
                pos,
                uv,
                color: tint,
            });
        }
        for i in 1..(clipped.len() - 1) {
            mesh.indices.push(0);
            mesh.indices.push(i as u32);
            mesh.indices.push(i as u32 + 1);
        }
        painter.add(Shape::mesh(mesh));
    }

    media.is_animated
}

/// Returns a brief metadata label for a custom theme's current background media, if valid.
pub fn describe_custom_theme_media(custom: &CustomTheme) -> Option<String> {
    let path = custom.resolve_media_path()?;
    let (_, media) = load_cached_theme_media(&path).ok()?;
    Some(media.summary_label())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, Rgba, RgbaImage};

    fn build_two_frame_test_gif() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut out);
            let f1 = RgbaImage::from_pixel(16, 12, Rgba([255, 60, 80, 255]));
            let f2 = RgbaImage::from_pixel(16, 12, Rgba([40, 220, 255, 255]));
            enc.encode_frame(Frame::from_parts(f1, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
            enc.encode_frame(Frame::from_parts(f2, 0, 0, Delay::from_numer_denom_ms(200, 1)))
                .unwrap();
        }
        out
    }

    #[test]
    fn test_decode_animated_gif_and_deterministic_frame_selection() {
        let gif_bytes = build_two_frame_test_gif();
        let decoded = decode_theme_media_bytes(&gif_bytes).expect("2-frame GIF must decode");
        assert!(decoded.is_animated);
        assert_eq!(decoded.frames.len(), 2);
        assert_eq!((decoded.width, decoded.height), (16, 12));
        assert!((decoded.total_duration_secs - 0.30).abs() < 0.02);

        // Deterministic frame selection at identical timestamps
        assert_eq!(decoded.frame_index_at(0.05, 1.0), 0);
        assert_eq!(decoded.frame_index_at(0.15, 1.0), 1);
        assert_eq!(decoded.frame_index_at(0.35, 1.0), 0);
        assert_eq!(
            decoded.frame_index_at(1.23, 1.5),
            decoded.frame_index_at(1.23, 1.5)
        );
    }

    #[test]
    fn test_textured_rounded_clip_never_bleeds_outside_corners() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 240.0));
        let radius = 12.0_f32;
        let clip = build_rounded_rect_clip_poly(rect, Rounding::same(radius));
        let (quad, uv) = compute_fit_quad(rect, 320, 240, BackgroundFitMode::Cover);
        let src = [
            (quad.left_top(), uv.left_top()),
            (quad.right_top(), uv.right_top()),
            (quad.right_bottom(), uv.right_bottom()),
            (quad.left_bottom(), uv.left_bottom()),
        ];
        let clipped = clip_textured_poly(&src, &clip);
        assert!(clipped.len() >= 8);
        for &(p, u) in &clipped {
            assert!(u.x >= -1e-4 && u.x <= 1.0 + 1e-4);
            assert!(u.y >= -1e-4 && u.y <= 1.0 + 1e-4);
            // Distance from outer corner (0, 0) must stay inside rounded arc
            if p.x < radius && p.y < radius {
                let d = p.distance(Pos2::new(radius, radius));
                assert!(d <= radius + 0.15, "Corner bleed at {:?} (d={})", p, d);
            }
        }
    }
}
