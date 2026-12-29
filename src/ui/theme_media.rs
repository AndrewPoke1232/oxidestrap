use std::collections::HashMap;
use std::fs;
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use eframe::egui::epaint::{Mesh, Vertex};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, Rounding, Shape, TextureHandle, TextureOptions, Vec2};
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, DynamicImage, GenericImageView, ImageDecoder};
use sha2::{Digest, Sha256};

use crate::config::{BackgroundFitMode, CustomTheme, Paths};
use crate::ui::themes::build_rounded_rect_clip_poly;

pub const MAX_MEDIA_FILE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_MEDIA_DIM: u32 = 960;
const MAX_MEDIA_SOURCE_DIM: u32 = 4096;
const MAX_MEDIA_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;
const MAX_GIF_FRAMES: usize = 160;
const MAX_GIF_SOURCE_FRAMES_SCANNED: usize = 4096;
const MAX_CACHED_MEDIA_ITEMS: usize = 6;
const MAX_CACHED_MEDIA_RGBA_BYTES: usize = 48 * 1024 * 1024;
const MAX_CONTEXT_TEXTURES: usize = 16;
const MEDIA_STAT_CACHE_TTL: Duration = Duration::from_secs(1);
const MEDIA_STAT_CACHE_MAX_ENTRIES: usize = 64;
const THEME_MEDIA_TEX_CACHE_ID: &str = "oxidestrap_theme_media_tex_cache";

fn strict_media_decode_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_MEDIA_SOURCE_DIM);
    limits.max_image_height = Some(MAX_MEDIA_SOURCE_DIM);
    limits.max_alloc = Some(MAX_MEDIA_DECODE_ALLOC_BYTES);
    limits
}

#[inline]
fn quantize_gif_speed_key(gif_speed: f32) -> u32 {
    let clamped = if gif_speed.is_finite() {
        gif_speed.clamp(0.25, 2.5)
    } else {
        1.0
    };
    (clamped * 100.0).round() as u32
}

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
    pub image: Arc<egui::ColorImage>,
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

    pub fn decoded_rgba_bytes(&self) -> usize {
        self.frames
            .iter()
            .map(|f| f.image.pixels.len().saturating_mul(std::mem::size_of::<Color32>()))
            .sum()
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
    rgba_bytes: usize,
    last_used_seq: u64,
}

#[derive(Default)]
struct GlobalMediaCache {
    seq: u64,
    total_rgba_bytes: usize,
    entries: HashMap<MediaCacheKey, MediaCacheEntry>,
    stat_cache: HashMap<PathBuf, (Instant, MediaCacheKey)>,
    resolve_cache: HashMap<(PathBuf, String), (Instant, Option<PathBuf>)>,
    animated_cache: HashMap<PathBuf, (Instant, bool)>,
}

fn paths_match(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

impl GlobalMediaCache {
    fn insert_with_budget(
        &mut self,
        key: MediaCacheKey,
        media: Arc<DecodedThemeMedia>,
        max_items: usize,
        max_rgba_bytes: usize,
    ) {
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        let new_bytes = media.decoded_rgba_bytes();

        if let Some(prev) = self.entries.remove(&key) {
            self.total_rgba_bytes = self.total_rgba_bytes.saturating_sub(prev.rgba_bytes);
        }

        // Evict LRU entries until both item count and decoded RGBA byte budget are respected,
        // while always allowing at least 1 active item in the cache.
        while !self.entries.is_empty()
            && (self.entries.len() >= max_items
                || self.total_rgba_bytes.saturating_add(new_bytes) > max_rgba_bytes)
        {
            if let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.last_used_seq)
                .map(|(k, _)| k.clone())
            {
                if let Some(removed) = self.entries.remove(&oldest_key) {
                    self.total_rgba_bytes =
                        self.total_rgba_bytes.saturating_sub(removed.rgba_bytes);
                }
            } else {
                break;
            }
        }

        self.total_rgba_bytes = self.total_rgba_bytes.saturating_add(new_bytes);
        self.entries.insert(
            key,
            MediaCacheEntry {
                media,
                rgba_bytes: new_bytes,
                last_used_seq: seq,
            },
        );
    }
}

static GLOBAL_MEDIA_CACHE: OnceLock<Mutex<GlobalMediaCache>> = OnceLock::new();

fn media_cache() -> &'static Mutex<GlobalMediaCache> {
    GLOBAL_MEDIA_CACHE.get_or_init(|| Mutex::new(GlobalMediaCache::default()))
}

#[derive(Clone)]
struct ContextTextureEntry {
    last_frame_idx: usize,
    last_used_seq: u64,
    handle: TextureHandle,
}

#[derive(Clone, Default)]
struct ContextTextureCache {
    seq: u64,
    entries: HashMap<(MediaCacheKey, u32), ContextTextureEntry>,
}

/// Evicts all decoded media entries from `GLOBAL_MEDIA_CACHE` except `active_path`
/// (or clears all entries when `active_path` is `None`).
pub fn evict_unused_theme_media(active_path: Option<&Path>) {
    if let Ok(mut guard) = media_cache().lock() {
        match active_path {
            Some(keep) => {
                let prev_len = guard.entries.len();
                guard.entries.retain(|k, _| paths_match(&k.path, keep));
                guard.total_rgba_bytes = guard
                    .entries
                    .values()
                    .map(|e| e.rgba_bytes)
                    .sum();
                if guard.entries.len() < prev_len {
                    guard.entries.shrink_to_fit();
                }
            }
            None => {
                guard.entries.clear();
                guard.entries.shrink_to_fit();
                guard.total_rgba_bytes = 0;
            }
        }
    }
}

/// Clears all decoded theme media and metadata caches from `GLOBAL_MEDIA_CACHE` and shrinks maps.
pub fn clear_global_media_cache() {
    if let Ok(mut guard) = media_cache().lock() {
        guard.entries.clear();
        guard.entries.shrink_to_fit();
        guard.stat_cache.clear();
        guard.stat_cache.shrink_to_fit();
        guard.resolve_cache.clear();
        guard.resolve_cache.shrink_to_fit();
        guard.animated_cache.clear();
        guard.animated_cache.shrink_to_fit();
        guard.total_rgba_bytes = 0;
    }
}

/// Fast raw GIF87a/89a block scanner that counts `0x2C` image descriptors while skipping
/// Global/Local Color Tables, extension sub-blocks (including Graphic Control Extension
/// `0x21 0xF9`), and LZW image data sub-blocks so `0x2C` payload bytes are never miscounted.
pub(crate) fn count_gif_frames_fast(bytes: &[u8]) -> usize {
    if bytes.len() < 13 || (&bytes[..6] != b"GIF89a" && &bytes[..6] != b"GIF87a") {
        return 0;
    }
    let mut pos: usize = 13;
    let packed = bytes[10];
    if (packed & 0x80) != 0 {
        let gct_entries = 1usize << ((packed & 0x07) as usize + 1);
        pos = pos.saturating_add(gct_entries * 3);
    }

    let mut frame_count: usize = 0;
    while pos < bytes.len() {
        let introducer = bytes[pos];
        pos += 1;
        match introducer {
            0x3B => break, // GIF Trailer
            0x21 => {
                // Extension block: label byte + length-prefixed sub-blocks terminated by 0x00
                if pos >= bytes.len() {
                    break;
                }
                pos += 1;
                while pos < bytes.len() {
                    let sub_len = bytes[pos] as usize;
                    pos += 1;
                    if sub_len == 0 {
                        break;
                    }
                    pos = pos.saturating_add(sub_len);
                }
            }
            0x2C => {
                // Image Descriptor: 9 bytes + optional LCT + 1-byte LZW min code size + sub-blocks
                frame_count += 1;
                if pos.saturating_add(9) > bytes.len() {
                    break;
                }
                let img_packed = bytes[pos + 8];
                pos += 9;
                if (img_packed & 0x80) != 0 {
                    let lct_entries = 1usize << ((img_packed & 0x07) as usize + 1);
                    pos = pos.saturating_add(lct_entries * 3);
                }
                if pos >= bytes.len() {
                    break;
                }
                pos += 1; // LZW minimum code size
                while pos < bytes.len() {
                    let sub_len = bytes[pos] as usize;
                    pos += 1;
                    if sub_len == 0 {
                        break;
                    }
                    pos = pos.saturating_add(sub_len);
                }
            }
            0x00 => {
                // Stray padding byte emitted by some encoders
                continue;
            }
            _ => break,
        }
    }
    frame_count
}

fn file_gif_has_multiple_frames(path: &Path) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut reader = BufReader::with_capacity(8192, file);
    let mut hdr = [0u8; 13];
    if reader.read_exact(&mut hdr).is_err() {
        return false;
    }
    if &hdr[..6] != b"GIF89a" && &hdr[..6] != b"GIF87a" {
        return false;
    }
    if (hdr[10] & 0x80) != 0 {
        let gct_bytes = 3 * (1usize << ((hdr[10] & 0x07) as usize + 1));
        if reader.seek_relative(gct_bytes as i64).is_err() {
            return false;
        }
    }

    let read_u8 = |r: &mut BufReader<fs::File>| -> Option<u8> {
        let mut b = [0u8; 1];
        r.read_exact(&mut b).ok().map(|()| b[0])
    };

    let mut frames: usize = 0;
    while let Some(introducer) = read_u8(&mut reader) {
        match introducer {
            0x3B => return false,
            0x21 => {
                if read_u8(&mut reader).is_none() {
                    return false;
                }
                while let Some(sub_len) = read_u8(&mut reader) {
                    if sub_len == 0 {
                        break;
                    }
                    if reader.seek_relative(sub_len as i64).is_err() {
                        return false;
                    }
                }
            }
            0x2C => {
                frames += 1;
                if frames >= 2 {
                    return true;
                }
                let mut desc = [0u8; 9];
                if reader.read_exact(&mut desc).is_err() {
                    return false;
                }
                if (desc[8] & 0x80) != 0 {
                    let lct_bytes = 3 * (1usize << ((desc[8] & 0x07) as usize + 1));
                    if reader.seek_relative(lct_bytes as i64).is_err() {
                        return false;
                    }
                }
                if read_u8(&mut reader).is_none() {
                    return false;
                }
                while let Some(sub_len) = read_u8(&mut reader) {
                    if sub_len == 0 {
                        break;
                    }
                    if reader.seek_relative(sub_len as i64).is_err() {
                        return false;
                    }
                }
            }
            0x00 => continue,
            _ => return false,
        }
    }
    false
}

/// Fast check returning `true` only when `path` is an animated multi-frame GIF.
/// Returns `false` immediately for static formats (`.png`, `.jpg`, `.jpeg`, `.webp`),
/// checks `GLOBAL_MEDIA_CACHE` if already decoded, and otherwise scans only GIF block headers.
pub fn is_media_path_animated(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
        return false;
    }

    if let Ok(guard) = media_cache().lock() {
        for (k, entry) in &guard.entries {
            if paths_match(&k.path, path) {
                return entry.media.is_animated;
            }
        }
        if let Some((checked_at, cached)) = guard.animated_cache.get(path) {
            if checked_at.elapsed() < MEDIA_STAT_CACHE_TTL {
                return *cached;
            }
        }
    }

    let animated = file_gif_has_multiple_frames(path);
    if let Ok(mut guard) = media_cache().lock() {
        if guard.animated_cache.len() >= MEDIA_STAT_CACHE_MAX_ENTRIES {
            guard
                .animated_cache
                .retain(|_, (ts, _)| ts.elapsed() < MEDIA_STAT_CACHE_TTL);
            if guard.animated_cache.len() >= MEDIA_STAT_CACHE_MAX_ENTRIES {
                guard.animated_cache.clear();
            }
        }
        guard
            .animated_cache
            .insert(path.to_path_buf(), (Instant::now(), animated));
    }
    animated
}

/// Releases all cached theme media GPU textures for the given egui context
/// (for example when minimizing to taskbar or tray to reclaim GPU VRAM).
pub fn clear_context_texture_cache(ctx: &egui::Context) {
    let cache_id = egui::Id::new(THEME_MEDIA_TEX_CACHE_ID);
    ctx.data_mut(|d| {
        d.remove::<ContextTextureCache>(cache_id);
    });
}

fn acquire_or_update_texture(
    ctx: &egui::Context,
    key: &MediaCacheKey,
    speed_key: u32,
    frame_idx: usize,
    frame: &DecodedFrame,
) -> TextureHandle {
    let cache_id = egui::Id::new(THEME_MEDIA_TEX_CACHE_ID);
    let tex_cache_key = (key.clone(), speed_key);
    let existing = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<ContextTextureCache>(cache_id);
        cache.seq = cache.seq.wrapping_add(1);
        let seq = cache.seq;
        if let Some(entry) = cache.entries.get_mut(&tex_cache_key) {
            entry.last_used_seq = seq;
            Some((entry.last_frame_idx, entry.handle.clone()))
        } else {
            None
        }
    });

    match existing {
        Some((last_frame_idx, mut handle)) => {
            if last_frame_idx != frame_idx {
                handle.set(Arc::clone(&frame.image), TextureOptions::LINEAR);
                ctx.data_mut(|d| {
                    let cache = d.get_temp_mut_or_default::<ContextTextureCache>(cache_id);
                    if let Some(entry) = cache.entries.get_mut(&tex_cache_key) {
                        entry.last_frame_idx = frame_idx;
                        entry.handle = handle.clone();
                    }
                });
            }
            handle
        }
        None => {
            let tex_name = format!("theme_media_{}_{}_{}", key.len, key.mtime_nanos, speed_key);
            let handle =
                ctx.load_texture(tex_name, Arc::clone(&frame.image), TextureOptions::LINEAR);
            ctx.data_mut(|d| {
                let cache = d.get_temp_mut_or_default::<ContextTextureCache>(cache_id);
                cache.seq = cache.seq.wrapping_add(1);
                let seq = cache.seq;
                while cache.entries.len() >= MAX_CONTEXT_TEXTURES {
                    if let Some(oldest_key) = cache
                        .entries
                        .iter()
                        .min_by_key(|(_, e)| e.last_used_seq)
                        .map(|(k, _)| k.clone())
                    {
                        cache.entries.remove(&oldest_key);
                    } else {
                        break;
                    }
                }
                cache.entries.insert(
                    tex_cache_key,
                    ContextTextureEntry {
                        last_frame_idx: frame_idx,
                        last_used_seq: seq,
                        handle: handle.clone(),
                    },
                );
            });
            handle
        }
    }
}

fn compute_scaled_dims(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    let max_side = w.max(h);
    if max_side > max_dim && max_side > 0 {
        let scale = (max_dim as f32) / (max_side as f32);
        let nw = ((w as f32) * scale).round().max(1.0) as u32;
        let nh = ((h as f32) * scale).round().max(1.0) as u32;
        (nw, nh)
    } else {
        (w.max(1), h.max(1))
    }
}

fn compute_effective_gif_max_dim(src_w: u32, src_h: u32, expected_kept: usize) -> u32 {
    let kept = expected_kept.max(1);
    let (base_w, base_h) = compute_scaled_dims(src_w.max(1), src_h.max(1), MAX_MEDIA_DIM);
    let base_pixels = (base_w as usize).saturating_mul(base_h as usize).max(1);
    let per_frame_budget_pixels = (MAX_CACHED_MEDIA_RGBA_BYTES / (kept.saturating_mul(4))).max(1);
    if base_pixels <= per_frame_budget_pixels {
        return MAX_MEDIA_DIM;
    }
    let shrink = (per_frame_budget_pixels as f64 / base_pixels as f64).sqrt();
    let base_max = base_w.max(base_h) as f64;
    let mut eff_max_dim = (base_max * shrink)
        .floor()
        .clamp(32.0, MAX_MEDIA_DIM as f64) as u32;
    while eff_max_dim > 32 {
        let (tw, th) = compute_scaled_dims(src_w.max(1), src_h.max(1), eff_max_dim);
        if (tw as usize)
            .saturating_mul(th as usize)
            .saturating_mul(4)
            .saturating_mul(kept)
            <= MAX_CACHED_MEDIA_RGBA_BYTES
        {
            break;
        }
        eff_max_dim -= 1;
    }
    eff_max_dim
}

fn downscale_and_premultiply(img: DynamicImage, max_dim: u32) -> (u32, u32, Arc<egui::ColorImage>) {
    let (w, h) = img.dimensions();
    let max_side = w.max(h);
    let final_img = if max_side > max_dim && max_side > 0 {
        let (nw, nh) = compute_scaled_dims(w, h, max_dim);
        img.resize_exact(nw, nh, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = final_img.to_rgba8();
    let (fw, fh) = rgba.dimensions();
    let color_image = egui::ColorImage::from_rgba_unmultiplied(
        [fw as usize, fh as usize],
        rgba.as_raw(),
    );
    (fw, fh, Arc::new(color_image))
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
        let mut decoder = GifDecoder::new(Cursor::new(bytes))
            .map_err(|e| format!("Failed to decode GIF header: {}", e))?;
        let (src_w, src_h) = decoder.dimensions();
        if src_w == 0
            || src_h == 0
            || src_w > MAX_MEDIA_SOURCE_DIM
            || src_h > MAX_MEDIA_SOURCE_DIM
        {
            return Err(format!(
                "GIF dimensions {}x{} exceed {}x{} safety limit.",
                src_w, src_h, MAX_MEDIA_SOURCE_DIM, MAX_MEDIA_SOURCE_DIM
            ));
        }
        decoder
            .set_limits(strict_media_decode_limits())
            .map_err(|e| format!("GIF exceeds decoder safety limits: {}", e))?;
        let total_frames_est = count_gif_frames_fast(bytes)
            .clamp(1, MAX_GIF_SOURCE_FRAMES_SCANNED);

        // Compute stride and adaptive downscale cap BEFORE decoding frames so streaming decode
        // never buffers all raw frames in RAM and stays strictly inside MAX_CACHED_MEDIA_RGBA_BYTES.
        let stride = ((total_frames_est + MAX_GIF_FRAMES - 1) / MAX_GIF_FRAMES).max(1);
        let expected_kept = ((total_frames_est + stride - 1) / stride).clamp(1, MAX_GIF_FRAMES);
        let effective_max_dim = compute_effective_gif_max_dim(src_w, src_h, expected_kept);

        let mut frames: Vec<DecodedFrame> = Vec::with_capacity(expected_kept);
        let mut cumulative_ends: Vec<f64> = Vec::with_capacity(expected_kept);
        let mut total_dur = 0.0_f64;
        let mut accumulated_bytes: usize = 0;

        for (idx, frame_res) in decoder.into_frames().enumerate() {
            if idx >= MAX_GIF_SOURCE_FRAMES_SCANNED {
                break;
            }
            let frame = frame_res.map_err(|e| format!("Failed to decode GIF frames: {}", e))?;
            let (num, den) = frame.delay().numer_denom_ms();
            let raw_ms = if den == 0 {
                100.0
            } else {
                (num as f64) / (den as f64)
            };
            let clamped_secs = (raw_ms / 1000.0).clamp(0.02, 5.0);

            let want_keep = idx % stride == 0 && frames.len() < MAX_GIF_FRAMES;
            if want_keep {
                let dyn_img = DynamicImage::ImageRgba8(frame.into_buffer());
                let (w, h, image) = downscale_and_premultiply(dyn_img, effective_max_dim);
                let frame_bytes = image
                    .pixels
                    .len()
                    .saturating_mul(std::mem::size_of::<Color32>());
                if frames.is_empty()
                    || accumulated_bytes.saturating_add(frame_bytes) <= MAX_CACHED_MEDIA_RGBA_BYTES
                {
                    accumulated_bytes = accumulated_bytes.saturating_add(frame_bytes);
                    total_dur += clamped_secs;
                    cumulative_ends.push(total_dur);
                    frames.push(DecodedFrame {
                        width: w,
                        height: h,
                        image,
                        delay_secs: clamped_secs,
                    });
                } else if let Some(last) = frames.last_mut() {
                    last.delay_secs += clamped_secs;
                    total_dur += clamped_secs;
                    if let Some(last_end) = cumulative_ends.last_mut() {
                        *last_end = total_dur;
                    }
                    break;
                }
            } else {
                // Immediately drop skipped frame and fold its duration into the previous kept frame
                // so total animation pacing remains identical.
                drop(frame);
                if let Some(last) = frames.last_mut() {
                    last.delay_secs += clamped_secs;
                    total_dur += clamped_secs;
                    if let Some(last_end) = cumulative_ends.last_mut() {
                        *last_end = total_dur;
                    }
                }
            }
        }

        if frames.is_empty() {
            return Err("GIF contains zero frames.".to_string());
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

    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Unsupported or invalid image file: {}", e))?;
    reader.limits(strict_media_decode_limits());
    let img = reader
        .decode()
        .map_err(|e| format!("Unsupported or invalid image file: {}", e))?;
    let (width, height, image) = downscale_and_premultiply(img, MAX_MEDIA_DIM);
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
            image,
            delay_secs: 1.0,
        }],
        cumulative_ends: vec![1.0],
        total_duration_secs: 1.0,
    })
}

fn cache_key_for_path(path: &Path) -> Option<MediaCacheKey> {
    if let Ok(guard) = media_cache().lock() {
        if let Some((checked_at, cached_key)) = guard.stat_cache.get(path) {
            if checked_at.elapsed() < MEDIA_STAT_CACHE_TTL {
                return Some(cached_key.clone());
            }
        }
    }

    let meta = match fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() > 0 && m.len() <= MAX_MEDIA_FILE_BYTES => m,
        _ => {
            if let Ok(mut guard) = media_cache().lock() {
                guard.stat_cache.remove(path);
            }
            return None;
        }
    };
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let key = MediaCacheKey {
        path: path.to_path_buf(),
        len: meta.len(),
        mtime_nanos,
    };

    if let Ok(mut guard) = media_cache().lock() {
        if guard.stat_cache.len() >= MEDIA_STAT_CACHE_MAX_ENTRIES {
            guard
                .stat_cache
                .retain(|_, (ts, _)| ts.elapsed() < MEDIA_STAT_CACHE_TTL);
            if guard.stat_cache.len() >= MEDIA_STAT_CACHE_MAX_ENTRIES {
                guard.stat_cache.clear();
            }
        }
        guard
            .stat_cache
            .insert(path.to_path_buf(), (Instant::now(), key.clone()));
    }

    Some(key)
}

fn resolve_media_path_cached(custom: &CustomTheme) -> Option<PathBuf> {
    let raw = custom.background_media.as_deref()?.trim();
    if raw.is_empty() {
        return None;
    }
    let cache_key = (Paths::themes_dir(), raw.to_string());
    if let Ok(guard) = media_cache().lock() {
        if let Some((checked_at, cached_path)) = guard.resolve_cache.get(&cache_key) {
            if checked_at.elapsed() < MEDIA_STAT_CACHE_TTL {
                return cached_path.clone();
            }
        }
    }

    let resolved = custom.resolve_media_path();
    if let Ok(mut guard) = media_cache().lock() {
        if guard.resolve_cache.len() >= MEDIA_STAT_CACHE_MAX_ENTRIES {
            guard
                .resolve_cache
                .retain(|_, (ts, _)| ts.elapsed() < MEDIA_STAT_CACHE_TTL);
            if guard.resolve_cache.len() >= MEDIA_STAT_CACHE_MAX_ENTRIES {
                guard.resolve_cache.clear();
            }
        }
        guard
            .resolve_cache
            .insert(cache_key, (Instant::now(), resolved.clone()));
    }
    resolved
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

    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            if let Ok(mut guard) = media_cache().lock() {
                guard.stat_cache.remove(path);
            }
            return Err(format!("Failed to read media file: {}", e));
        }
    };
    let decoded = Arc::new(decode_theme_media_bytes(&bytes)?);

    if let Ok(mut guard) = media_cache().lock() {
        guard.insert_with_budget(
            key.clone(),
            Arc::clone(&decoded),
            MAX_CACHED_MEDIA_ITEMS,
            MAX_CACHED_MEDIA_RGBA_BYTES,
        );
    }

    Ok((key, decoded))
}

/// Validates and copies an image or animated GIF into `%LocalAppData%\OxideStrap\themes\`
/// so the custom theme remains portable and unaffected if the user deletes the original download.
/// Returns the stored relative filename plus a short summary string.
pub fn import_media_file_for_theme(theme_id: &str, src_path: &Path) -> Result<(String, String), String> {
    let meta = fs::metadata(src_path)
        .map_err(|e| format!("Selected file does not exist or cannot be inspected: {}", e))?;
    if !meta.is_file() {
        return Err("Selected file does not exist.".to_string());
    }
    if meta.len() == 0 {
        return Err("Media file is empty.".to_string());
    }
    if meta.len() > MAX_MEDIA_FILE_BYTES {
        return Err(format!(
            "Media file exceeds {} MB safety limit.",
            MAX_MEDIA_FILE_BYTES / (1024 * 1024)
        ));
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
    if let Ok(mut guard) = media_cache().lock() {
        guard.stat_cache.remove(&dst);
        guard.animated_cache.remove(&dst);
        guard.resolve_cache.remove(&(themes_dir, rel_name.clone()));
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
    let Some(media_path) = resolve_media_path_cached(custom) else {
        return false;
    };
    let Ok((key, media)) = load_cached_theme_media(&media_path) else {
        return false;
    };
    let frame_idx = media.frame_index_at(time_secs, custom.gif_speed);
    let Some(frame) = media.frames.get(frame_idx) else {
        return false;
    };

    let speed_key = if media.is_animated {
        quantize_gif_speed_key(custom.gif_speed)
    } else {
        0
    };
    let tex_handle = acquire_or_update_texture(ctx, &key, speed_key, frame_idx, frame);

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
    let path = resolve_media_path_cached(custom)?;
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

    #[test]
    fn test_context_texture_cache_reuses_single_handle_across_frames_and_caps_lru() {
        let gif_bytes = build_two_frame_test_gif();
        let decoded = decode_theme_media_bytes(&gif_bytes).expect("2-frame GIF must decode");
        let ctx = egui::Context::default();
        let cache_id = egui::Id::new(THEME_MEDIA_TEX_CACHE_ID);

        let key = MediaCacheKey {
            path: PathBuf::from("anim_reuse.gif"),
            len: gif_bytes.len() as u64,
            mtime_nanos: 12345,
        };

        let speed_key = quantize_gif_speed_key(1.0);
        let h0 = acquire_or_update_texture(&ctx, &key, speed_key, 0, &decoded.frames[0]);
        let h0_same = acquire_or_update_texture(&ctx, &key, speed_key, 0, &decoded.frames[0]);
        let h1 = acquire_or_update_texture(&ctx, &key, speed_key, 1, &decoded.frames[1]);
        let h0_again = acquire_or_update_texture(&ctx, &key, speed_key, 0, &decoded.frames[0]);

        assert_eq!(h0.id(), h0_same.id());
        assert_eq!(h0.id(), h1.id(), "Frame advance must reuse the same GPU texture handle in-place");
        assert_eq!(h0.id(), h0_again.id());

        let (entry_count, stored_idx) = ctx.data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<ContextTextureCache>(cache_id);
            (
                cache.entries.len(),
                cache.entries.get(&(key.clone(), speed_key)).map(|e| e.last_frame_idx),
            )
        });
        assert_eq!(entry_count, 1, "Cache must hold exactly 1 TextureHandle per MediaCacheKey");
        assert_eq!(stored_idx, Some(0));

        // Verify LRU eviction caps distinct media keys at MAX_CONTEXT_TEXTURES
        for i in 1..=(MAX_CONTEXT_TEXTURES + 4) {
            let k = MediaCacheKey {
                path: PathBuf::from(format!("card_{}.gif", i)),
                len: 64 + i as u64,
                mtime_nanos: i as u128,
            };
            let _ = acquire_or_update_texture(&ctx, &k, speed_key, 0, &decoded.frames[0]);
        }
        let capped_len = ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<ContextTextureCache>(cache_id)
                .entries
                .len()
        });
        assert_eq!(capped_len, MAX_CONTEXT_TEXTURES);

        // Clearing context texture cache drops all handles cleanly
        clear_context_texture_cache(&ctx);
        let cleared_len = ctx.data_mut(|d| {
            d.get_temp::<ContextTextureCache>(cache_id)
                .map_or(0, |c| c.entries.len())
        });
        assert_eq!(cleared_len, 0);
    }

    #[test]
    fn test_global_media_cache_enforces_rgba_byte_budget_and_retains_active_item() {
        let make_media = |byte_len: usize| {
            let px_count = (byte_len / 4).max(1);
            Arc::new(DecodedThemeMedia {
                width: px_count as u32,
                height: 1,
                is_animated: false,
                frames: vec![DecodedFrame {
                    width: px_count as u32,
                    height: 1,
                    image: Arc::new(egui::ColorImage {
                        size: [px_count, 1],
                        pixels: vec![Color32::WHITE; px_count],
                    }),
                    delay_secs: 1.0,
                }],
                cumulative_ends: vec![1.0],
                total_duration_secs: 1.0,
            })
        };
        let make_key = |name: &str| MediaCacheKey {
            path: PathBuf::from(name),
            len: 100,
            mtime_nanos: 1,
        };

        let mut cache = GlobalMediaCache::default();
        cache.insert_with_budget(make_key("a"), make_media(600), 6, 1000);
        cache.insert_with_budget(make_key("b"), make_media(360), 6, 1000);
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.total_rgba_bytes, 960);

        // Inserting 400 bytes exceeds 1000-byte budget -> evicts LRU "a" (600B), leaving "b" + "c" (760B)
        cache.insert_with_budget(make_key("c"), make_media(400), 6, 1000);
        assert_eq!(cache.entries.len(), 2);
        assert!(!cache.entries.contains_key(&make_key("a")));
        assert!(cache.entries.contains_key(&make_key("b")));
        assert!(cache.entries.contains_key(&make_key("c")));
        assert_eq!(cache.total_rgba_bytes, 760);

        // Oversized single item (1500B > 1000B budget) evicts older items but is still retained as sole active item
        cache.insert_with_budget(make_key("huge"), make_media(1500), 6, 1000);
        assert_eq!(cache.entries.len(), 1);
        assert!(cache.entries.contains_key(&make_key("huge")));
        assert_eq!(cache.total_rgba_bytes, 1500);
    }

    #[test]
    fn test_streaming_gif_decode_frame_counter_timing_and_adaptive_budget() {
        // Synthetic GIF containing 0x2C bytes inside both Graphic Control Extension and LZW payload
        let mut synthetic = Vec::new();
        synthetic.extend_from_slice(b"GIF89a");
        synthetic.extend_from_slice(&[10, 0, 10, 0, 0x00, 0, 0]); // 10x10, no GCT
        // Graphic Control Extension (0x21 0xF9) containing 0x2C in delay bytes
        synthetic.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 0x2C, 0x00, 0x2C, 0x00]);
        // Image Descriptor #1 (0x2C) with LZW sub-block containing three 0x2C bytes
        synthetic.extend_from_slice(&[0x2C, 0, 0, 0, 0, 10, 0, 10, 0, 0x00]);
        synthetic.push(0x02); // LZW min code size
        synthetic.extend_from_slice(&[0x03, 0x2C, 0x2C, 0x2C, 0x00]); // sub-block + terminator
        // Image Descriptor #2 (0x2C)
        synthetic.extend_from_slice(&[0x2C, 0, 0, 0, 0, 10, 0, 10, 0, 0x00]);
        synthetic.push(0x02);
        synthetic.extend_from_slice(&[0x02, 0x2C, 0x3B, 0x00]);
        synthetic.push(0x3B); // Trailer
        assert_eq!(
            count_gif_frames_fast(&synthetic),
            2,
            "GIF frame counter must ignore 0x2C/0x3B inside extensions and LZW sub-blocks"
        );

        // Verify adaptive effective_max_dim bounds a heavy 160-frame 960x540 GIF within 48 MB
        let eff_dim = compute_effective_gif_max_dim(960, 540, MAX_GIF_FRAMES);
        let (ew, eh) = compute_scaled_dims(960, 540, eff_dim);
        let total_bytes = (ew as usize) * (eh as usize) * 4 * MAX_GIF_FRAMES;
        assert!(
            total_bytes <= MAX_CACHED_MEDIA_RGBA_BYTES,
            "Adaptive GIF downscale exceeded 48 MB budget: {} bytes ({}x{})",
            total_bytes,
            ew,
            eh
        );

        // Encode a 5-frame GIF with distinct delays and verify exact timing preservation
        let mut gif5 = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif5);
            for i in 0..5u8 {
                let img = RgbaImage::from_pixel(12, 12, Rgba([i * 40, 120, 200, 255]));
                enc.encode_frame(Frame::from_parts(
                    img,
                    0,
                    0,
                    Delay::from_numer_denom_ms((i as u32 + 1) * 50, 1),
                ))
                .unwrap();
            }
        }
        assert_eq!(count_gif_frames_fast(&gif5), 5);
        let decoded = decode_theme_media_bytes(&gif5).expect("5-frame GIF must decode");
        assert_eq!(decoded.frames.len(), 5);
        assert!((decoded.total_duration_secs - 0.75).abs() < 0.03);
        assert!(decoded.decoded_rgba_bytes() <= MAX_CACHED_MEDIA_RGBA_BYTES);
    }

    #[test]
    fn test_evict_unused_clear_cache_and_is_media_path_animated() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_theme_media_evict_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let png_path = dir.join("static.png");
        RgbaImage::from_pixel(16, 16, Rgba([100, 150, 220, 255]))
            .save(&png_path)
            .unwrap();

        let anim_gif_path = dir.join("anim.gif");
        fs::write(&anim_gif_path, build_two_frame_test_gif()).unwrap();

        let single_gif_path = dir.join("single.gif");
        let mut single_gif = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut single_gif);
            let f0 = RgbaImage::from_pixel(16, 12, Rgba([20, 180, 100, 255]));
            enc.encode_frame(Frame::from_parts(f0, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
        }
        fs::write(&single_gif_path, &single_gif).unwrap();

        // Check fast animation detection before loading into GLOBAL_MEDIA_CACHE
        assert!(!is_media_path_animated(&png_path));
        assert!(is_media_path_animated(&anim_gif_path));
        assert!(!is_media_path_animated(&single_gif_path));

        // Load both PNG and animated GIF into GLOBAL_MEDIA_CACHE
        let _ = load_cached_theme_media(&png_path).unwrap();
        let _ = load_cached_theme_media(&anim_gif_path).unwrap();

        // Evict everything except anim_gif_path
        evict_unused_theme_media(Some(&anim_gif_path));
        if let Ok(guard) = media_cache().lock() {
            assert!(
                guard.entries.keys().any(|k| paths_match(&k.path, &anim_gif_path)),
                "Active media path must remain cached"
            );
            assert!(
                !guard.entries.keys().any(|k| paths_match(&k.path, &png_path)),
                "Unused media path must be evicted"
            );
        }

        // Full clear removes all cached entries (assert on our test paths to stay race-free under parallel tests)
        clear_global_media_cache();
        if let Ok(guard) = media_cache().lock() {
            assert!(
                !guard.entries.keys().any(|k| paths_match(&k.path, &anim_gif_path)),
                "clear_global_media_cache must drop anim_gif_path"
            );
            assert!(
                !guard.entries.keys().any(|k| paths_match(&k.path, &png_path)),
                "clear_global_media_cache must drop png_path"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_decode_rejects_malformed_65535x65535_gif_bomb_without_oom() {
        // Minimal GIF89a header claiming 65535x65535 logical screen + 1x1 global color table + trailer
        let mut bomb = Vec::new();
        bomb.extend_from_slice(b"GIF89a");
        bomb.extend_from_slice(&65535u16.to_le_bytes()); // width = 65535
        bomb.extend_from_slice(&65535u16.to_le_bytes()); // height = 65535
        bomb.push(0x80); // Global Color Table flag, 2 entries
        bomb.push(0x00); // background color index
        bomb.push(0x00); // pixel aspect ratio
        bomb.extend_from_slice(&[0, 0, 0, 255, 255, 255]); // 2 RGB entries
        bomb.push(0x3B); // GIF trailer

        let err = decode_theme_media_bytes(&bomb)
            .err()
            .expect("65535x65535 GIF header must be rejected before frame allocation");
        assert!(
            err.contains("safety limit") || err.contains("GIF"),
            "Unexpected error message: {}",
            err
        );
    }

    #[test]
    fn test_dual_gif_speed_uses_distinct_context_textures() {
        let ctx = egui::Context::default();
        let decoded = decode_theme_media_bytes(&build_two_frame_test_gif()).unwrap();
        let key = MediaCacheKey {
            path: PathBuf::from("dual_speed_test.gif"),
            len: 123,
            mtime_nanos: 456,
        };
        let tex_slow = acquire_or_update_texture(
            &ctx,
            &key,
            quantize_gif_speed_key(0.5),
            0,
            &decoded.frames[0],
        );
        let tex_fast = acquire_or_update_texture(
            &ctx,
            &key,
            quantize_gif_speed_key(2.0),
            1,
            &decoded.frames[1],
        );
        assert_ne!(
            tex_slow.id(),
            tex_fast.id(),
            "Different gif_speed values on the same GIF must not overwrite each other's texture"
        );
    }
}
