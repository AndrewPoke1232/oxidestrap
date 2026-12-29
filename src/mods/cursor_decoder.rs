//! Universal Custom Cursor Decoder & Roblox Center-Hotspot Rebaker
//!
//! Pure-Rust, zero-new-dependency decoder for:
//! - Windows Static Cursors (`.cur`) & Icons (`.ico`) - embedded PNG or DIB (32/24/8/4/1-bpp + AND mask),
//!   preserving exact native `(wHotspotX, wHotspotY)` click coordinates from `ICONDIRENTRY`.
//! - Windows Animated Cursors (`.ani`) - RIFF `ACON` container (`anih`, `rate`, `seq `, `LIST 'fram'`).
//! - Animated & Static GIFs (`.gif`) - streaming frame compositing & per-frame timing via `image::codecs::gif`.
//! - Standard Images (`.png`, `.jpg`/`.jpeg`, `.webp`).
//!
//! Also provides deterministic center-hotspot rebaking so any custom cursor's click tip `(hx, hy)`
//! lands on the exact canvas center `(W/2, H/2)` where Roblox anchors `ArrowCursor.png` and `ArrowFarCursor.png`.

use std::io::{Cursor, Read, Seek, SeekFrom};

use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, ImageDecoder};

use crate::config::CursorHotspotMode;

pub const MAX_CURSOR_FILE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_CURSOR_ANIM_FRAMES: usize = 60;
pub const MAX_CURSOR_SINGLE_DIM: u32 = 2048;
/// Maximum total decoded RGBA8 bytes across all frames of an animated cursor (`.ani`/`.gif`).
pub const MAX_CURSOR_ANIM_RGBA_BYTES: usize = 32 * 1024 * 1024;
/// Maximum per-frame dimension for animated cursor frames; oversized frames are downscaled during decode.
const MAX_CURSOR_ANIM_FRAME_DIM: u32 = 256;
/// Hard cap on total source GIF frames iterated before stopping to prevent CPU/memory DoS.
const MAX_GIF_SOURCE_FRAMES: usize = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCursorFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Frame display duration in milliseconds (`0` for single static images).
    pub delay_ms: u32,
    /// Native click-point hotspot parsed from `.cur` / `.ani` `ICONDIRENTRY` (`None` for PNG/GIF/ICO).
    pub native_hotspot: Option<(u16, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCursorAsset {
    pub format_label: &'static str,
    pub frames: Vec<DecodedCursorFrame>,
    pub is_animated: bool,
}

impl DecodedCursorAsset {
    pub fn frame_at(&self, index: usize) -> Option<&DecodedCursorFrame> {
        if self.frames.is_empty() {
            None
        } else {
            Some(&self.frames[index.min(self.frames.len() - 1)])
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BakedRobloxCursor {
    /// Scaled source sprite dimensions before center-padding.
    pub scaled_width: u32,
    pub scaled_height: u32,
    /// Resolved click hotspot inside the scaled sprite `(0..scaled_width, 0..scaled_height)`.
    pub scaled_hotspot_x: u32,
    pub scaled_hotspot_y: u32,
    /// Baked symmetric even square canvas dimensions (`canvas_size x canvas_size`) for Roblox.
    pub canvas_width: u32,
    pub canvas_height: u32,
    /// RGBA8 pixels where `(scaled_hotspot_x, scaled_hotspot_y)` lands at exact `(canvas_width/2, canvas_height/2)`.
    pub canvas_rgba: Vec<u8>,
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let slice = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32_le(buf: &[u8], off: usize) -> Option<i32> {
    let slice = buf.get(off..off + 4)?;
    Some(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_exact_bytes<R: Read>(reader: &mut R, mut dst: &mut [u8]) -> std::io::Result<bool> {
    while !dst.is_empty() {
        match reader.read(dst) {
            Ok(0) => return Ok(false),
            Ok(n) => dst = &mut dst[n..],
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

fn skip_exact_bytes<R: Read>(reader: &mut R, mut remaining: usize) -> std::io::Result<bool> {
    let mut scratch = [0u8; 256];
    while remaining > 0 {
        let step = remaining.min(scratch.len());
        if !read_exact_bytes(reader, &mut scratch[..step])? {
            return Ok(false);
        }
        remaining -= step;
    }
    Ok(true)
}

fn skip_gif_sub_blocks<R: Read>(reader: &mut R) -> std::io::Result<bool> {
    let mut len_buf = [0u8; 1];
    loop {
        if !read_exact_bytes(reader, &mut len_buf)? {
            return Ok(false);
        }
        let block_len = len_buf[0] as usize;
        if block_len == 0 {
            return Ok(true);
        }
        if !skip_exact_bytes(reader, block_len)? {
            return Ok(false);
        }
    }
}

/// Counts GIF image descriptor (`0x2C`) frames via header-only block scanning without decoding LZW pixels,
/// stopping early once `cap` frames are observed.
pub fn count_gif_frames_capped<R: Read>(mut reader: R, cap: usize) -> Option<usize> {
    if cap == 0 {
        return Some(0);
    }
    let mut header = [0u8; 6];
    if !read_exact_bytes(&mut reader, &mut header).ok()? {
        return None;
    }
    if &header != b"GIF89a" && &header != b"GIF87a" {
        return None;
    }
    let mut lsd = [0u8; 7];
    if !read_exact_bytes(&mut reader, &mut lsd).ok()? {
        return None;
    }
    let gct_flag = (lsd[4] & 0x80) != 0;
    if gct_flag {
        let gct_bytes = 3usize << ((lsd[4] & 0x07) as usize + 1);
        if !skip_exact_bytes(&mut reader, gct_bytes).ok()? {
            return None;
        }
    }

    let mut frame_count = 0usize;
    let mut intro = [0u8; 1];
    while read_exact_bytes(&mut reader, &mut intro).ok().unwrap_or(false) {
        match intro[0] {
            0x3B => break, // GIF Trailer
            0x00 => continue, // Benign padding byte
            0x2C => {
                // Image Descriptor
                frame_count += 1;
                if frame_count >= cap {
                    return Some(frame_count);
                }
                let mut desc = [0u8; 9];
                if !read_exact_bytes(&mut reader, &mut desc).ok().unwrap_or(false) {
                    break;
                }
                if (desc[8] & 0x80) != 0 {
                    let lct_bytes = 3usize << ((desc[8] & 0x07) as usize + 1);
                    if !skip_exact_bytes(&mut reader, lct_bytes).ok().unwrap_or(false) {
                        break;
                    }
                }
                // LZW minimum code size byte
                let mut lzw_min = [0u8; 1];
                if !read_exact_bytes(&mut reader, &mut lzw_min).ok().unwrap_or(false) {
                    break;
                }
                if !skip_gif_sub_blocks(&mut reader).ok().unwrap_or(false) {
                    break;
                }
            }
            0x21 => {
                // Extension block: 1-byte label + length-prefixed sub-blocks terminated by 0x00
                let mut label = [0u8; 1];
                if !read_exact_bytes(&mut reader, &mut label).ok().unwrap_or(false) {
                    break;
                }
                if !skip_gif_sub_blocks(&mut reader).ok().unwrap_or(false) {
                    break;
                }
            }
            _ => break,
        }
    }

    if frame_count > 0 {
        Some(frame_count)
    } else {
        None
    }
}

/// Fast header-only GIF frame count across an in-memory GIF slice.
#[allow(dead_code)]
pub fn count_gif_frames_in_bytes(bytes: &[u8]) -> Option<usize> {
    count_gif_frames_capped(Cursor::new(bytes), usize::MAX)
}

/// Header-only check whether a Windows RIFF `ACON` (`.ani`) stream contains >1 animation frame/step.
/// Parses `anih` (`nFrames`/`nSteps`) directly without reading cursor bitmap payloads.
pub fn ani_has_multiple_frames_reader<R: Read + Seek>(reader: &mut R) -> bool {
    if reader.seek(SeekFrom::Start(0)).is_err() {
        return false;
    }
    let mut header = [0u8; 12];
    if !read_exact_bytes(reader, &mut header).ok().unwrap_or(false) {
        return false;
    }
    if &header[0..4] != b"RIFF" || &header[8..12] != b"ACON" {
        return false;
    }
    let riff_size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as u64;
    let riff_end = 8u64.saturating_add(riff_size);

    let mut pos: u64 = 12;
    let mut fram_list_bounds: Option<(u64, u64)> = None;
    let mut chunk_hdr = [0u8; 8];

    while pos.saturating_add(8) <= riff_end {
        if reader.seek(SeekFrom::Start(pos)).is_err() {
            break;
        }
        if !read_exact_bytes(reader, &mut chunk_hdr).ok().unwrap_or(false) {
            break;
        }
        let chunk_id = &chunk_hdr[0..4];
        let chunk_size = u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]) as u64;
        let data_start = pos.saturating_add(8);
        let data_end = data_start.saturating_add(chunk_size);
        if data_end > riff_end {
            break;
        }

        if chunk_id == b"anih" && chunk_size >= 36 {
            let mut anih = [0u8; 36];
            if read_exact_bytes(reader, &mut anih).ok().unwrap_or(false) {
                let n_frames = u32::from_le_bytes([anih[4], anih[5], anih[6], anih[7]]);
                let n_steps = u32::from_le_bytes([anih[8], anih[9], anih[10], anih[11]]);
                return n_steps > 1 || n_frames > 1;
            }
            return false;
        } else if chunk_id == b"LIST" && chunk_size >= 4 && fram_list_bounds.is_none() {
            let mut list_type = [0u8; 4];
            if read_exact_bytes(reader, &mut list_type).ok().unwrap_or(false) && &list_type == b"fram" {
                fram_list_bounds = Some((data_start.saturating_add(4), data_end));
            }
        }

        let padded_next = data_end.saturating_add(chunk_size & 1);
        if padded_next <= pos {
            break;
        }
        pos = padded_next;
    }

    // Fallback for malformed .ani files missing `anih`: count `icon` chunks inside `LIST 'fram'`
    if let Some((mut fpos, fend)) = fram_list_bounds {
        let mut icon_count = 0usize;
        while fpos.saturating_add(8) <= fend {
            if reader.seek(SeekFrom::Start(fpos)).is_err() {
                break;
            }
            if !read_exact_bytes(reader, &mut chunk_hdr).ok().unwrap_or(false) {
                break;
            }
            let sub_size = u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]) as u64;
            let sub_end = fpos.saturating_add(8).saturating_add(sub_size);
            if sub_end > fend {
                break;
            }
            if &chunk_hdr[0..4] == b"icon" {
                icon_count += 1;
                if icon_count > 1 {
                    return true;
                }
            }
            let padded_next = sub_end.saturating_add(sub_size & 1);
            if padded_next <= fpos {
                break;
            }
            fpos = padded_next;
        }
    }

    false
}

/// Validates image dimensions from header bytes BEFORE pixel allocation, then decodes RGBA8 with strict limits.
fn decode_bounded_static_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let probe = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Unsupported or invalid cursor image: {}", e))?;
    let (w, h) = probe
        .into_dimensions()
        .map_err(|e| format!("Unsupported or invalid cursor image: {}", e))?;
    if w == 0 || h == 0 || w > MAX_CURSOR_SINGLE_DIM || h > MAX_CURSOR_SINGLE_DIM {
        return Err(format!(
            "Cursor image dimensions ({}x{}) are out of safe bounds (1..={}).",
            w, h, MAX_CURSOR_SINGLE_DIM
        ));
    }

    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Unsupported or invalid cursor image: {}", e))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_CURSOR_SINGLE_DIM);
    limits.max_image_height = Some(MAX_CURSOR_SINGLE_DIM);
    reader.limits(limits);

    let img = reader
        .decode()
        .map_err(|e| format!("Unsupported or invalid cursor image: {}", e))?;
    let rgba = img.to_rgba8();
    let (rw, rh) = rgba.dimensions();
    if rw == 0 || rh == 0 || rw > MAX_CURSOR_SINGLE_DIM || rh > MAX_CURSOR_SINGLE_DIM {
        return Err(format!(
            "Cursor image dimensions ({}x{}) are out of safe bounds (1..={}).",
            rw, rh, MAX_CURSOR_SINGLE_DIM
        ));
    }
    Ok((rw, rh, rgba.into_raw()))
}

/// Decodes any supported cursor file (`.cur`, `.ani`, `.gif`, `.ico`, `.png`, `.jpg`, `.webp`)
/// strictly by magic bytes with bounded memory & frame caps.
pub fn decode_cursor_asset_bytes(bytes: &[u8]) -> Result<DecodedCursorAsset, String> {
    if bytes.is_empty() {
        return Err("Cursor file is empty.".to_string());
    }
    if bytes.len() > MAX_CURSOR_FILE_BYTES {
        return Err(format!(
            "Cursor file exceeds {} MB safety limit.",
            MAX_CURSOR_FILE_BYTES / (1024 * 1024)
        ));
    }

    // 1. Windows Animated Cursor: RIFF .... ACON
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"ACON" {
        return decode_ani_bytes(bytes);
    }

    // 2. Animated / Static GIF: GIF89a / GIF87a
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF89a" || &bytes[0..6] == b"GIF87a") {
        return decode_gif_bytes(bytes);
    }

    // 3. Windows Static Cursor (.cur, idType=2) or Icon (.ico, idType=1)
    if bytes.len() >= 6
        && bytes[0] == 0
        && bytes[1] == 0
        && (bytes[2] == 1 || bytes[2] == 2)
        && bytes[3] == 0
    {
        let is_cur = bytes[2] == 2;
        let frame = decode_cur_or_ico_bytes(bytes)?;
        return Ok(DecodedCursorAsset {
            format_label: if is_cur { "CUR" } else { "ICO" },
            frames: vec![frame],
            is_animated: false,
        });
    }

    // 4. Standard static images (.png, .jpg/.jpeg, .webp)
    let format_label = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "PNG"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "WEBP"
    } else if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        "JPEG"
    } else {
        "IMG"
    };

    let (w, h, rgba) = decode_bounded_static_rgba(bytes)?;

    Ok(DecodedCursorAsset {
        format_label,
        frames: vec![DecodedCursorFrame {
            width: w,
            height: h,
            rgba,
            delay_ms: 0,
            native_hotspot: None,
        }],
        is_animated: false,
    })
}

/// Decodes a Windows `.cur` or `.ico` binary buffer, selecting the best-fit resolution
/// (preferring crisp 32-64px highest bit-depth entries) and extracting exact native `(wHotspotX, wHotspotY)` for `.cur`.
pub fn decode_cur_or_ico_bytes(bytes: &[u8]) -> Result<DecodedCursorFrame, String> {
    if bytes.len() < 6 {
        return Err("CUR/ICO file is truncated.".to_string());
    }
    let reserved = read_u16_le(bytes, 0).ok_or("Truncated CUR/ICO header")?;
    let icon_type = read_u16_le(bytes, 2).ok_or("Truncated CUR/ICO header")?;
    let count = read_u16_le(bytes, 4).ok_or("Truncated CUR/ICO header")? as usize;
    if reserved != 0 || (icon_type != 1 && icon_type != 2) || count == 0 {
        return Err("Invalid Windows CUR/ICO header.".to_string());
    }
    let capped_count = count.min(64);
    let table_end = 6usize
        .checked_add(capped_count * 16)
        .ok_or("CUR/ICO entry table overflow")?;
    if bytes.len() < table_end {
        return Err("CUR/ICO directory table is truncated.".to_string());
    }

    #[derive(Clone, Copy)]
    struct Entry {
        width: u32,
        height: u32,
        hotspot_x: u16,
        hotspot_y: u16,
        size: usize,
        offset: usize,
        score: i64,
    }

    let mut entries: Vec<Entry> = Vec::with_capacity(capped_count);
    for i in 0..capped_count {
        let base = 6 + i * 16;
        let w = match bytes[base] {
            0 => 256u32,
            v => v as u32,
        };
        let h = match bytes[base + 1] {
            0 => 256u32,
            v => v as u32,
        };
        let planes_or_hx = read_u16_le(bytes, base + 4).unwrap_or(0);
        let bpp_or_hy = read_u16_le(bytes, base + 6).unwrap_or(0);
        let res_size = read_u32_le(bytes, base + 8).unwrap_or(0) as usize;
        let res_off = read_u32_le(bytes, base + 12).unwrap_or(0) as usize;
        let Some(end) = res_off.checked_add(res_size) else {
            continue;
        };
        if res_size < 16 || end > bytes.len() {
            continue;
        }
        let payload = &bytes[res_off..end];
        let is_png = payload.starts_with(b"\x89PNG\r\n\x1a\n");
        let bpp_hint = if is_png {
            32i64
        } else if payload.len() >= 16 {
            read_u16_le(payload, 14).unwrap_or(bpp_or_hy) as i64
        } else {
            bpp_or_hy as i64
        };

        // Score prefers standard crisp cursor sizes (32-64 px) and 32-bit/PNG payloads
        let max_dim = w.max(h) as i64;
        let size_score = if (32..=64).contains(&max_dim) {
            10_000 + max_dim * 10
        } else if max_dim > 64 && max_dim <= 128 {
            8_000 - max_dim
        } else if max_dim > 128 {
            5_000 - max_dim
        } else {
            3_000 + max_dim * 10
        };
        let score = size_score + bpp_hint * 100 + if is_png { 500 } else { 0 };
        entries.push(Entry {
            width: w,
            height: h,
            hotspot_x: planes_or_hx,
            hotspot_y: bpp_or_hy,
            size: res_size,
            offset: res_off,
            score,
        });
    }

    if entries.is_empty() {
        return Err("CUR/ICO file contains no readable image entries.".to_string());
    }
    entries.sort_by(|a, b| b.score.cmp(&a.score));

    let mut last_err = "Failed to decode CUR/ICO entries.".to_string();
    for e in entries {
        let payload = &bytes[e.offset..e.offset + e.size];
        let decoded = if payload.starts_with(b"\x89PNG\r\n\x1a\n") {
            decode_bounded_static_rgba(payload)
                .map_err(|err| format!("Embedded PNG error: {}", err))
        } else {
            decode_ico_dib_payload(payload, e.width, e.height)
        };

        match decoded {
            Ok((w, h, rgba)) => {
                let native_hotspot = if icon_type == 2 {
                    Some((
                        (e.hotspot_x as u32).min(w.saturating_sub(1)) as u16,
                        (e.hotspot_y as u32).min(h.saturating_sub(1)) as u16,
                    ))
                } else {
                    None
                };
                return Ok(DecodedCursorFrame {
                    width: w,
                    height: h,
                    rgba,
                    delay_ms: 0,
                    native_hotspot,
                });
            }
            Err(err) => last_err = err,
        }
    }

    Err(last_err)
}

/// Validates a DIB `BI_BITFIELDS` channel mask (must be contiguous non-zero bits).
fn is_valid_contiguous_mask(mask: u32) -> bool {
    if mask == 0 {
        return false;
    }
    let shifted = mask >> mask.trailing_zeros();
    shifted.checked_add(1).map_or(false, |v| (shifted & v) == 0)
}

#[inline]
fn extract_masked_channel(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    let raw = (pixel & mask) >> shift;
    if max_val == 255 {
        raw as u8
    } else if max_val == 0 {
        0
    } else {
        (((raw as u64) * 255 + (max_val as u64) / 2) / (max_val as u64)) as u8
    }
}

/// Downscales an oversized animated cursor frame (`> MAX_CURSOR_ANIM_FRAME_DIM`) in place during decode
/// so animated `.ani`/`.gif` assets stay well within `MAX_CURSOR_ANIM_RGBA_BYTES`.
fn downscale_anim_frame_if_needed(frame: &mut DecodedCursorFrame) {
    let max_dim = frame.width.max(frame.height);
    if max_dim <= MAX_CURSOR_ANIM_FRAME_DIM || frame.width == 0 || frame.height == 0 {
        return;
    }
    let expected = match (frame.width as usize)
        .checked_mul(frame.height as usize)
        .and_then(|p| p.checked_mul(4))
    {
        Some(n) if frame.rgba.len() >= n => n,
        _ => return,
    };
    let scale = (MAX_CURSOR_ANIM_FRAME_DIM as f64) / (max_dim as f64);
    let nw = ((frame.width as f64 * scale).round() as u32).max(1);
    let nh = ((frame.height as f64 * scale).round() as u32).max(1);
    if let Some(img) = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(
        frame.width,
        frame.height,
        &frame.rgba[..expected],
    ) {
        let resized =
            image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
        if let Some((hx, hy)) = frame.native_hotspot {
            let nhx = ((hx as f64 * scale).round() as u32).min(nw.saturating_sub(1)) as u16;
            let nhy = ((hy as f64 * scale).round() as u32).min(nh.saturating_sub(1)) as u16;
            frame.native_hotspot = Some((nhx, nhy));
        }
        frame.width = nw;
        frame.height = nh;
        frame.rgba = resized.into_raw();
    }
}

/// Decodes a Windows CUR/ICO DIB payload (`BITMAPINFOHEADER` + XOR color bitmap + 1-bpp AND mask).
fn decode_ico_dib_payload(
    payload: &[u8],
    entry_w: u32,
    entry_h: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    if payload.len() < 40 {
        return Err("CUR/ICO DIB header is truncated.".to_string());
    }
    let header_size = read_u32_le(payload, 0).ok_or("Missing DIB header size")? as usize;
    if header_size < 40 || header_size > payload.len() {
        return Err(format!("Unsupported CUR/ICO DIB header size ({}).", header_size));
    }
    let bi_width = read_i32_le(payload, 4).ok_or("Missing DIB width")?;
    let bi_height = read_i32_le(payload, 8).ok_or("Missing DIB height")?;
    let bi_bpp = read_u16_le(payload, 14).ok_or("Missing DIB bit count")?;
    let bi_compression = read_u32_le(payload, 16).ok_or("Missing DIB compression")?;
    let bi_clr_used = read_u32_le(payload, 32).ok_or("Missing DIB color count")?;

    // Validate bit depth BEFORE computing strides or allocating pixel buffers.
    if !matches!(bi_bpp, 1 | 4 | 8 | 24 | 32) {
        return Err(format!("Unsupported CUR/ICO bit depth ({}-bpp).", bi_bpp));
    }
    if bi_compression != 0 && bi_compression != 3 {
        return Err(format!("Unsupported CUR/ICO DIB compression ({}).", bi_compression));
    }
    if bi_compression == 3 && bi_bpp != 32 {
        return Err(format!(
            "Unsupported CUR/ICO BI_BITFIELDS bit depth ({}-bpp).",
            bi_bpp
        ));
    }

    let w = if bi_width > 0 { bi_width as u32 } else { entry_w };
    let top_down = bi_height < 0;
    let abs_h = bi_height.unsigned_abs();
    // In CUR/ICO DIBs, biHeight is normally 2 * actual_height (XOR bitmap + 1-bpp AND mask).
    let h = if abs_h == entry_h.saturating_mul(2) && entry_h > 0 {
        entry_h
    } else if abs_h >= 2 && abs_h % 2 == 0 {
        abs_h / 2
    } else if entry_h > 0 {
        entry_h
    } else {
        abs_h
    };

    if w == 0 || h == 0 || w > MAX_CURSOR_SINGLE_DIM || h > MAX_CURSOR_SINGLE_DIM {
        return Err(format!("Invalid CUR/ICO DIB dimensions ({}x{}).", w, h));
    }

    // Parse BI_BITFIELDS masks (either trailing 12 bytes after 40-byte header or inline in V2/V3/V4/V5 header)
    let bitfield_masks: Option<(u32, u32, u32, u32)> = if bi_compression == 3 {
        let (r_mask, g_mask, b_mask, mut a_mask) = if header_size == 40 {
            if payload.len() < 52 {
                return Err("CUR/ICO BI_BITFIELDS masks are truncated.".to_string());
            }
            (
                read_u32_le(payload, 40).ok_or("Missing R bitmask")?,
                read_u32_le(payload, 44).ok_or("Missing G bitmask")?,
                read_u32_le(payload, 48).ok_or("Missing B bitmask")?,
                0u32,
            )
        } else if header_size >= 52 {
            let a = if header_size >= 56 {
                read_u32_le(payload, 52).unwrap_or(0)
            } else {
                0
            };
            (
                read_u32_le(payload, 40).ok_or("Missing R bitmask")?,
                read_u32_le(payload, 44).ok_or("Missing G bitmask")?,
                read_u32_le(payload, 48).ok_or("Missing B bitmask")?,
                a,
            )
        } else {
            return Err(format!(
                "Unsupported CUR/ICO BI_BITFIELDS header size ({}).",
                header_size
            ));
        };

        if !is_valid_contiguous_mask(r_mask)
            || !is_valid_contiguous_mask(g_mask)
            || !is_valid_contiguous_mask(b_mask)
            || (r_mask & g_mask) != 0
            || (r_mask & b_mask) != 0
            || (g_mask & b_mask) != 0
        {
            return Err("Invalid CUR/ICO BI_BITFIELDS RGB color masks.".to_string());
        }
        let rgb_union = r_mask | g_mask | b_mask;
        if a_mask != 0 {
            if !is_valid_contiguous_mask(a_mask) || (a_mask & rgb_union) != 0 {
                return Err("Invalid CUR/ICO BI_BITFIELDS alpha mask.".to_string());
            }
        } else {
            let leftover = !rgb_union;
            if is_valid_contiguous_mask(leftover) {
                a_mask = leftover;
            }
        }
        Some((r_mask, g_mask, b_mask, a_mask))
    } else {
        None
    };

    // Palette (present for <= 8 bpp; BI_BITFIELDS adds 12 bytes of masks if header_size == 40)
    let palette_entries: usize = match bi_bpp {
        1 | 4 | 8 => {
            let max_c = 1usize << bi_bpp;
            if bi_clr_used > 0 {
                (bi_clr_used as usize).min(max_c)
            } else {
                max_c
            }
        }
        _ => {
            if bi_compression == 3 && header_size == 40 {
                3 // 3 DWORD bitmasks (12 bytes)
            } else {
                bi_clr_used as usize
            }
        }
    };
    let palette_bytes = palette_entries
        .checked_mul(4)
        .ok_or("DIB palette overflow")?;
    let xor_offset = header_size
        .checked_add(palette_bytes)
        .ok_or("DIB XOR offset overflow")?;
    if xor_offset > payload.len() {
        return Err("CUR/ICO DIB color table exceeds payload size.".to_string());
    }
    let palette = &payload[header_size..xor_offset];

    let xor_row_stride = (((w as usize) * (bi_bpp as usize) + 31) / 32) * 4;
    let xor_size = xor_row_stride
        .checked_mul(h as usize)
        .ok_or("DIB XOR size overflow")?;
    let xor_end = xor_offset
        .checked_add(xor_size)
        .ok_or("DIB XOR end overflow")?;
    if xor_end > payload.len() {
        return Err("CUR/ICO DIB pixel data is truncated.".to_string());
    }
    let xor_data = &payload[xor_offset..xor_end];

    // Optional 1-bpp AND transparency mask immediately after XOR bitmap
    let and_row_stride = (((w as usize) + 31) / 32) * 4;
    let and_size = and_row_stride.saturating_mul(h as usize);
    let and_data = if xor_end.saturating_add(and_size) <= payload.len() {
        Some(&payload[xor_end..xor_end + and_size])
    } else {
        None
    };

    let and_is_transparent = |x: usize, src_row: usize| -> bool {
        let Some(mask) = and_data else {
            return false;
        };
        let byte = mask[src_row * and_row_stride + (x / 8)];
        let bit = (byte >> (7 - (x % 8))) & 1;
        bit != 0
    };

    let rgba_len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or("CUR/ICO DIB pixel buffer overflow")?;
    let mut rgba = vec![0u8; rgba_len];
    let mut any_nonzero_alpha = false;

    for y in 0..h as usize {
        let src_row = if top_down { y } else { (h as usize - 1) - y };
        let row_slice = &xor_data[src_row * xor_row_stride..(src_row + 1) * xor_row_stride];
        for x in 0..w as usize {
            let dst = (y * w as usize + x) * 4;
            match bi_bpp {
                32 => {
                    let (r, g, b, a) = if let Some((rm, gm, bm, am)) = bitfield_masks {
                        let px = u32::from_le_bytes([
                            row_slice[x * 4],
                            row_slice[x * 4 + 1],
                            row_slice[x * 4 + 2],
                            row_slice[x * 4 + 3],
                        ]);
                        (
                            extract_masked_channel(px, rm),
                            extract_masked_channel(px, gm),
                            extract_masked_channel(px, bm),
                            extract_masked_channel(px, am),
                        )
                    } else {
                        (
                            row_slice[x * 4 + 2],
                            row_slice[x * 4 + 1],
                            row_slice[x * 4],
                            row_slice[x * 4 + 3],
                        )
                    };
                    if a != 0 {
                        any_nonzero_alpha = true;
                    }
                    rgba[dst] = r;
                    rgba[dst + 1] = g;
                    rgba[dst + 2] = b;
                    rgba[dst + 3] = a;
                }
                24 => {
                    let b = row_slice[x * 3];
                    let g = row_slice[x * 3 + 1];
                    let r = row_slice[x * 3 + 2];
                    let a = if and_is_transparent(x, src_row) { 0 } else { 255 };
                    rgba[dst] = r;
                    rgba[dst + 1] = g;
                    rgba[dst + 2] = b;
                    rgba[dst + 3] = a;
                }
                8 | 4 | 1 => {
                    let color_idx = match bi_bpp {
                        8 => row_slice[x] as usize,
                        4 => {
                            let byte = row_slice[x / 2];
                            if x % 2 == 0 {
                                (byte >> 4) as usize
                            } else {
                                (byte & 0x0F) as usize
                            }
                        }
                        1 => {
                            let byte = row_slice[x / 8];
                            ((byte >> (7 - (x % 8))) & 1) as usize
                        }
                        _ => 0,
                    };
                    let (r, g, b) = if color_idx * 4 + 3 < palette.len() {
                        (
                            palette[color_idx * 4 + 2],
                            palette[color_idx * 4 + 1],
                            palette[color_idx * 4],
                        )
                    } else {
                        (0, 0, 0)
                    };
                    let transparent = and_is_transparent(x, src_row);
                    // Classic Windows XOR-inverted cursor pixels (AND=1, XOR=white) render as visible outline
                    if transparent && (r > 0 || g > 0 || b > 0) {
                        rgba[dst] = r;
                        rgba[dst + 1] = g;
                        rgba[dst + 2] = b;
                        rgba[dst + 3] = 200;
                    } else {
                        rgba[dst] = r;
                        rgba[dst + 1] = g;
                        rgba[dst + 2] = b;
                        rgba[dst + 3] = if transparent { 0 } else { 255 };
                    }
                }
                _ => {
                    return Err(format!("Unsupported CUR/ICO bit depth ({}-bpp).", bi_bpp));
                }
            }
        }
    }

    // Legacy 32-bpp cursors with all-zero alpha channel rely on the 1-bpp AND mask for transparency
    if bi_bpp == 32 && !any_nonzero_alpha {
        for y in 0..h as usize {
            let src_row = if top_down { y } else { (h as usize - 1) - y };
            for x in 0..w as usize {
                let dst = (y * w as usize + x) * 4;
                rgba[dst + 3] = if and_is_transparent(x, src_row) { 0 } else { 255 };
            }
        }
    }

    Ok((w, h, rgba))
}

/// Decodes a Windows RIFF `ACON` animated cursor (`.ani`) including `anih`, `rate`, `seq `, and `LIST 'fram'`.
pub fn decode_ani_bytes(bytes: &[u8]) -> Result<DecodedCursorAsset, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"ACON" {
        return Err("Invalid Windows ANI (RIFF ACON) header.".to_string());
    }
    let riff_size = read_u32_le(bytes, 4).unwrap_or(0) as usize;
    let riff_end = (8usize.saturating_add(riff_size)).min(bytes.len());

    let mut default_jiffies: u32 = 6; // 6/60s = 100ms fallback
    let mut rates: Vec<u32> = Vec::new();
    let mut seq: Vec<u32> = Vec::new();
    let mut raw_frames: Vec<DecodedCursorFrame> = Vec::new();
    let mut raw_rgba_bytes: usize = 0;

    let mut pos = 12usize;
    while pos + 8 <= riff_end {
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size = read_u32_le(bytes, pos + 4).unwrap_or(0) as usize;
        let data_start = pos + 8;
        let Some(data_end) = data_start.checked_add(chunk_size) else {
            break;
        };
        if data_end > riff_end {
            break;
        }
        let chunk_data = &bytes[data_start..data_end];

        if chunk_id == b"anih" && chunk_data.len() >= 36 {
            // ANIHEADER: cbSize(0), nFrames(4), nSteps(8), iWidth(12), iHeight(16),
            //            iBitCount(20), nPlanes(24), iDispRate(28), bfAttributes(32)
            let disp_rate = read_u32_le(chunk_data, 28).unwrap_or(6);
            if disp_rate > 0 {
                default_jiffies = disp_rate;
            }
        } else if chunk_id == b"rate" {
            for off in (0..chunk_data.len().saturating_sub(3)).step_by(4) {
                if let Some(j) = read_u32_le(chunk_data, off) {
                    rates.push(j);
                }
            }
        } else if chunk_id == b"seq " {
            for off in (0..chunk_data.len().saturating_sub(3)).step_by(4) {
                if let Some(idx) = read_u32_le(chunk_data, off) {
                    seq.push(idx);
                }
            }
        } else if chunk_id == b"LIST" && chunk_data.len() >= 4 && &chunk_data[0..4] == b"fram" {
            let mut fpos = 4usize;
            while fpos + 8 <= chunk_data.len() && raw_frames.len() < MAX_CURSOR_ANIM_FRAMES {
                let sub_id = &chunk_data[fpos..fpos + 4];
                let sub_size = read_u32_le(chunk_data, fpos + 4).unwrap_or(0) as usize;
                let sub_start = fpos + 8;
                let Some(sub_end) = sub_start.checked_add(sub_size) else {
                    break;
                };
                if sub_end > chunk_data.len() {
                    break;
                }
                if sub_id == b"icon" {
                    let mut frame = decode_cur_or_ico_bytes(&chunk_data[sub_start..sub_end])?;
                    downscale_anim_frame_if_needed(&mut frame);
                    let next_bytes = raw_rgba_bytes.saturating_add(frame.rgba.len());
                    if next_bytes > MAX_CURSOR_ANIM_RGBA_BYTES {
                        if raw_frames.is_empty() {
                            return Err("ANI frame exceeds decoded RGBA memory budget.".to_string());
                        }
                        break;
                    }
                    raw_rgba_bytes = next_bytes;
                    raw_frames.push(frame);
                }
                fpos = sub_end + (sub_size & 1);
            }
        }

        // RIFF chunks are 2-byte word-aligned
        pos = data_end + (chunk_size & 1);
    }

    if raw_frames.is_empty() {
        return Err("ANI file contains zero readable cursor frames.".to_string());
    }

    let jiffies_to_ms = |jiffies: u32| -> u32 {
        let j = if jiffies == 0 { default_jiffies.max(1) } else { jiffies };
        (((j as f64) * (1000.0 / 60.0)).round() as u32).clamp(20, 5000)
    };

    let ordered_frames: Vec<DecodedCursorFrame> = if seq.is_empty() {
        let mut frames = raw_frames;
        for (step_idx, frame) in frames.iter_mut().enumerate() {
            let step_jiffies = rates.get(step_idx).copied().unwrap_or(default_jiffies);
            frame.delay_ms = jiffies_to_ms(step_jiffies);
        }
        frames
    } else {
        let step_indices: Vec<usize> = seq
            .into_iter()
            .filter_map(|i| {
                let idx = i as usize;
                if idx < raw_frames.len() { Some(idx) } else { None }
            })
            .take(MAX_CURSOR_ANIM_FRAMES)
            .collect();

        if step_indices.is_empty() {
            let mut f = raw_frames.remove(0);
            f.delay_ms = jiffies_to_ms(default_jiffies);
            vec![f]
        } else {
            // Track remaining uses so the last reference moves without cloning frame pixels.
            let mut remaining_uses = vec![0usize; raw_frames.len()];
            for &fi in &step_indices {
                remaining_uses[fi] += 1;
            }
            let mut slots: Vec<Option<DecodedCursorFrame>> =
                raw_frames.into_iter().map(Some).collect();
            let mut out = Vec::with_capacity(step_indices.len());
            let mut out_rgba_bytes: usize = 0;
            for (step_idx, &frame_idx) in step_indices.iter().enumerate() {
                let frame_len = slots[frame_idx]
                    .as_ref()
                    .map_or(0, |f| f.rgba.len());
                if !out.is_empty()
                    && out_rgba_bytes.saturating_add(frame_len) > MAX_CURSOR_ANIM_RGBA_BYTES
                {
                    break;
                }
                remaining_uses[frame_idx] = remaining_uses[frame_idx].saturating_sub(1);
                let mut frame = if remaining_uses[frame_idx] == 0 {
                    slots[frame_idx].take().expect("ani frame slot present")
                } else {
                    slots[frame_idx].as_ref().expect("ani frame slot present").clone()
                };
                out_rgba_bytes = out_rgba_bytes.saturating_add(frame.rgba.len());
                let step_jiffies = rates.get(step_idx).copied().unwrap_or(default_jiffies);
                frame.delay_ms = jiffies_to_ms(step_jiffies);
                out.push(frame);
            }
            out
        }
    };

    let is_animated = ordered_frames.len() > 1;
    Ok(DecodedCursorAsset {
        format_label: "ANI",
        frames: ordered_frames,
        is_animated,
    })
}

/// Decodes single- or multi-frame GIF bytes using streaming `GifDecoder::into_frames()`,
/// checking dimensions upfront and subsampling long GIFs one frame at a time without OOM spikes.
pub fn decode_gif_bytes(bytes: &[u8]) -> Result<DecodedCursorAsset, String> {
    let mut decoder = GifDecoder::new(Cursor::new(bytes))
        .map_err(|e| format!("Failed to decode GIF cursor header: {}", e))?;
    let (gif_w, gif_h) = decoder.dimensions();
    if gif_w == 0 || gif_h == 0 || gif_w > MAX_CURSOR_SINGLE_DIM || gif_h > MAX_CURSOR_SINGLE_DIM {
        return Err(format!("GIF cursor dimensions ({}x{}) out of bounds.", gif_w, gif_h));
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_CURSOR_SINGLE_DIM);
    limits.max_image_height = Some(MAX_CURSOR_SINGLE_DIM);
    limits.max_alloc = Some(MAX_CURSOR_ANIM_RGBA_BYTES as u64);
    decoder
        .set_limits(limits)
        .map_err(|e| format!("GIF cursor exceeds decoder resource limits: {}", e))?;

    let estimated_total = count_gif_frames_capped(Cursor::new(bytes), MAX_GIF_SOURCE_FRAMES)
        .unwrap_or(1)
        .max(1);
    let stride = ((estimated_total + MAX_CURSOR_ANIM_FRAMES - 1) / MAX_CURSOR_ANIM_FRAMES).max(1);
    let expected_kept = ((estimated_total + stride - 1) / stride).clamp(1, MAX_CURSOR_ANIM_FRAMES);
    let mut frames = Vec::with_capacity(expected_kept);
    let mut total_rgba_bytes: usize = 0;
    let mut pending_ms: u32 = 0;

    for (idx, frame_res) in decoder.into_frames().enumerate() {
        if idx >= MAX_GIF_SOURCE_FRAMES {
            break;
        }
        let frame = frame_res
            .map_err(|e| format!("Failed to decode GIF cursor frames: {}", e))?;
        let (num, den) = frame.delay().numer_denom_ms();
        let raw_ms = if den == 0 {
            100.0
        } else {
            (num as f64) / (den as f64)
        };
        let frame_ms = if raw_ms <= 0.0 {
            100u32
        } else {
            (raw_ms.round() as u32).clamp(20, 5000)
        };
        pending_ms = pending_ms.saturating_add(frame_ms);

        if idx % stride == 0 && frames.len() < MAX_CURSOR_ANIM_FRAMES {
            let rgba_img = frame.into_buffer();
            let (w, h) = rgba_img.dimensions();
            if w == 0 || h == 0 || w > MAX_CURSOR_SINGLE_DIM || h > MAX_CURSOR_SINGLE_DIM {
                return Err(format!("GIF cursor dimensions ({}x{}) out of bounds.", w, h));
            }
            let mut decoded_frame = DecodedCursorFrame {
                width: w,
                height: h,
                rgba: rgba_img.into_raw(),
                delay_ms: pending_ms.clamp(20, 5000),
                native_hotspot: None,
            };
            downscale_anim_frame_if_needed(&mut decoded_frame);
            let next_bytes = total_rgba_bytes.saturating_add(decoded_frame.rgba.len());
            if next_bytes > MAX_CURSOR_ANIM_RGBA_BYTES {
                if frames.is_empty() {
                    return Err("GIF cursor exceeds decoded RGBA memory budget.".to_string());
                }
                break;
            }
            total_rgba_bytes = next_bytes;
            frames.push(decoded_frame);
            pending_ms = 0;
            if frames.len() >= MAX_CURSOR_ANIM_FRAMES {
                break;
            }
        }
    }

    if frames.is_empty() {
        return Err("GIF cursor contains zero frames.".to_string());
    }
    if pending_ms > 0 {
        if let Some(last) = frames.last_mut() {
            last.delay_ms = last.delay_ms.saturating_add(pending_ms).clamp(20, 5000);
        }
    }

    let is_animated = frames.len() > 1;
    Ok(DecodedCursorAsset {
        format_label: "GIF",
        frames,
        is_animated,
    })
}

/// Automatically detects the best click hotspot `(hx, hy)` in source pixels:
/// 1. Prefers native `.cur` / `.ani` `(wHotspotX, wHotspotY)` when present.
/// 2. If the sprite already has a Roblox-style transparent top-left border, returns exact center `(w/2, h/2)`.
/// 3. If tight-cropped near top-left (typical downloaded arrow PNG/GIF), finds the top-leftmost opaque tip pixel.
pub fn detect_auto_hotspot_px(frame: &DecodedCursorFrame) -> (u32, u32) {
    let w = frame.width;
    let h = frame.height;
    if w == 0 || h == 0 {
        return (0, 0);
    }
    if let Some((nx, ny)) = frame.native_hotspot {
        return (
            (nx as u32).min(w.saturating_sub(1)),
            (ny as u32).min(h.saturating_sub(1)),
        );
    }

    let border_x = (w as usize / 6).max(2).min(w as usize);
    let border_y = (h as usize / 6).max(2).min(h as usize);
    let mut top_left_opaque = false;
    'outer: for y in 0..border_y {
        for x in 0..border_x {
            let idx = (y * w as usize + x) * 4;
            if frame.rgba.get(idx + 3).copied().unwrap_or(0) > 20 {
                top_left_opaque = true;
                break 'outer;
            }
        }
    }
    if !top_left_opaque {
        return (w / 2, h / 2);
    }

    // Find the true top-leftmost opaque pixel inside the upper-left third (minimizing x + y)
    let search_x = (w as usize / 3).max(border_x).min(w as usize);
    let search_y = (h as usize / 3).max(border_y).min(h as usize);
    let mut best: Option<(usize, usize, usize)> = None; // (x+y, y, x)
    for y in 0..search_y {
        for x in 0..search_x {
            let idx = (y * w as usize + x) * 4;
            if frame.rgba.get(idx + 3).copied().unwrap_or(0) > 20 {
                let key = (x + y, y, x);
                if best.map_or(true, |b| key < b) {
                    best = Some(key);
                }
            }
        }
    }
    if let Some((_, by, bx)) = best {
        (bx as u32, by as u32)
    } else {
        (0, 0)
    }
}

/// Resolves the click hotspot `(hx, hy)` in source frame coordinates for the active `CursorHotspotMode`.
pub fn resolve_hotspot_px(
    frame: &DecodedCursorFrame,
    mode: CursorHotspotMode,
    custom_norm_x: f32,
    custom_norm_y: f32,
) -> (u32, u32) {
    let w = frame.width;
    let h = frame.height;
    if w == 0 || h == 0 {
        return (0, 0);
    }
    match mode {
        CursorHotspotMode::Auto => detect_auto_hotspot_px(frame),
        CursorHotspotMode::TopLeft => (0, 0),
        CursorHotspotMode::Center => (w / 2, h / 2),
        CursorHotspotMode::Custom => {
            let nx = if custom_norm_x.is_finite() {
                custom_norm_x.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let ny = if custom_norm_y.is_finite() {
                custom_norm_y.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let hx = (nx * (w.saturating_sub(1) as f32)).round() as u32;
            let hy = (ny * (h.saturating_sub(1) as f32)).round() as u32;
            (hx.min(w.saturating_sub(1)), hy.min(h.saturating_sub(1)))
        }
    }
}

/// Scales a cursor frame and its `(hx, hy)` click hotspot cleanly:
/// - `target_size_px > 0`: fits longest edge to `target_size_px.clamp(16, 96)`.
/// - `target_size_px == 0` (Auto): keeps `<= 80 px` cursors crisp `1:1`, auto-fits oversized `> 80 px` uploads to `48 px`.
pub fn scale_cursor_frame(
    frame: &DecodedCursorFrame,
    hx: u32,
    hy: u32,
    target_size_px: u32,
) -> Result<(u32, u32, Vec<u8>, u32, u32), String> {
    let w = frame.width;
    let h = frame.height;
    let expected_len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "Cursor frame dimensions overflow.".to_string())?;
    if w == 0 || h == 0 || frame.rgba.len() < expected_len {
        return Err("Cursor frame buffer is invalid.".to_string());
    }
    let max_dim = w.max(h);
    let desired_max = if target_size_px > 0 {
        target_size_px.clamp(16, 96)
    } else if max_dim > 80 {
        48
    } else {
        max_dim
    };

    if desired_max == max_dim {
        return Ok((w, h, frame.rgba.clone(), hx.min(w.saturating_sub(1)), hy.min(h.saturating_sub(1))));
    }

    let scale = (desired_max as f64) / (max_dim as f64);
    let sw = ((w as f64 * scale).round() as u32).max(1);
    let sh = ((h as f64 * scale).round() as u32).max(1);
    let img = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(w, h, &frame.rgba[..expected_len])
        .ok_or_else(|| "Failed to wrap RGBA cursor buffer for scaling.".to_string())?;
    let filter = if sw > w || sh > h {
        // Keep pixel-art / small Windows cursors crisp when enlarged
        image::imageops::FilterType::Nearest
    } else {
        image::imageops::FilterType::Lanczos3
    };
    let resized = image::imageops::resize(&img, sw, sh, filter);
    let shx = ((hx as f64 * scale).round() as u32).min(sw.saturating_sub(1));
    let shy = ((hy as f64 * scale).round() as u32).min(sh.saturating_sub(1));
    Ok((sw, sh, resized.into_raw(), shx, shy))
}

/// Rebakes any decoded cursor frame into a symmetric even-dimension transparent RGBA canvas
/// where the resolved click tip `(hx, hy)` lands on the EXACT center `(canvas_w / 2, canvas_h / 2)`
/// expected by Roblox's `ArrowCursor.png` and `ArrowFarCursor.png` renderer.
pub fn bake_roblox_centered_cursor_rgba(
    frame: &DecodedCursorFrame,
    mode: CursorHotspotMode,
    custom_norm_x: f32,
    custom_norm_y: f32,
    target_size_px: u32,
) -> Result<BakedRobloxCursor, String> {
    let (raw_hx, raw_hy) = resolve_hotspot_px(frame, mode, custom_norm_x, custom_norm_y);
    let (sw, sh, scaled_rgba, hx, hy) = scale_cursor_frame(frame, raw_hx, raw_hy, target_size_px)?;

    // Choose symmetric half-extent around (hx, hy) so zero pixels are clipped (32..=192 px canvas)
    let half_w = hx.max(sw.saturating_sub(hx));
    let half_h = hy.max(sh.saturating_sub(hy));
    let half = half_w.max(half_h).clamp(16, 96);
    let canvas = half * 2;
    let dx = (half as i32) - (hx as i32);
    let dy = (half as i32) - (hy as i32);

    let mut out = vec![0u8; (canvas as usize) * (canvas as usize) * 4];
    for sy in 0..sh as i32 {
        let ty = sy + dy;
        if ty < 0 || ty >= canvas as i32 {
            continue;
        }
        for sx in 0..sw as i32 {
            let tx = sx + dx;
            if tx < 0 || tx >= canvas as i32 {
                continue;
            }
            let src_idx = ((sy as usize) * (sw as usize) + (sx as usize)) * 4;
            let dst_idx = ((ty as usize) * (canvas as usize) + (tx as usize)) * 4;
            out[dst_idx..dst_idx + 4].copy_from_slice(&scaled_rgba[src_idx..src_idx + 4]);
        }
    }

    Ok(BakedRobloxCursor {
        scaled_width: sw,
        scaled_height: sh,
        scaled_hotspot_x: hx,
        scaled_hotspot_y: hy,
        canvas_width: canvas,
        canvas_height: canvas,
        canvas_rgba: out,
    })
}

pub fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    let expected_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "Invalid RGBA buffer dimensions for PNG encoding.".to_string())?;
    if width == 0 || height == 0 || rgba.len() != expected_len {
        return Err("Invalid RGBA buffer dimensions for PNG encoding.".to_string());
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|e| format!("Failed to encode cursor PNG: {}", e))?;
    Ok(out)
}

pub fn bake_roblox_centered_cursor_png(
    frame: &DecodedCursorFrame,
    mode: CursorHotspotMode,
    custom_norm_x: f32,
    custom_norm_y: f32,
    target_size_px: u32,
) -> Result<(BakedRobloxCursor, Vec<u8>), String> {
    let baked =
        bake_roblox_centered_cursor_rgba(frame, mode, custom_norm_x, custom_norm_y, target_size_px)?;
    let png = encode_rgba_to_png(baked.canvas_width, baked.canvas_height, &baked.canvas_rgba)?;
    Ok((baked, png))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbaImage;

    fn build_synthetic_cur_32bpp(
        w: u8,
        h: u8,
        hx: u16,
        hy: u16,
        pixel_bgra: [u8; 4],
        zero_alpha_use_and_mask: bool,
    ) -> Vec<u8> {
        let wi = w as usize;
        let hi = h as usize;
        let xor_stride = wi * 4;
        let and_stride = ((wi + 31) / 32) * 4;
        let dib_size = 40 + xor_stride * hi + and_stride * hi;

        let mut buf = Vec::new();
        // ICONDIR: reserved=0, type=2 (.cur), count=1
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        // ICONDIRENTRY
        buf.push(w);
        buf.push(h);
        buf.push(0);
        buf.push(0);
        buf.extend_from_slice(&hx.to_le_bytes());
        buf.extend_from_slice(&hy.to_le_bytes());
        buf.extend_from_slice(&(dib_size as u32).to_le_bytes());
        buf.extend_from_slice(&(22u32).to_le_bytes()); // offset = 6 + 16
        // BITMAPINFOHEADER (40 bytes)
        buf.extend_from_slice(&40u32.to_le_bytes());
        buf.extend_from_slice(&(wi as i32).to_le_bytes());
        buf.extend_from_slice(&((hi * 2) as i32).to_le_bytes()); // 2*h for XOR+AND
        buf.extend_from_slice(&1u16.to_le_bytes()); // planes
        buf.extend_from_slice(&32u16.to_le_bytes()); // bpp
        buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&0i32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        // XOR bitmap (bottom-up): top-left pixel (x=0, y=0) sits in the LAST row (src_row = hi - 1)
        for src_row in 0..hi {
            for x in 0..wi {
                if src_row == hi - 1 && x == 0 {
                    if zero_alpha_use_and_mask {
                        buf.extend_from_slice(&[pixel_bgra[0], pixel_bgra[1], pixel_bgra[2], 0]);
                    } else {
                        buf.extend_from_slice(&pixel_bgra);
                    }
                } else {
                    buf.extend_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        // AND mask (bottom-up): all transparent (1) EXCEPT top-left pixel (src_row = hi - 1, x = 0) = 0
        for src_row in 0..hi {
            let mut row = vec![0xFFu8; and_stride];
            if src_row == hi - 1 {
                row[0] = 0x7F; // bit 7 (x=0) = 0 (opaque)
            }
            buf.extend_from_slice(&row);
        }
        buf
    }

    fn build_synthetic_cur_embedded_png(hx: u16, hy: u16) -> Vec<u8> {
        let mut rgba = vec![0u8; 32 * 32 * 4];
        rgba[0..4].copy_from_slice(&[10, 220, 255, 255]);
        let png = encode_rgba_to_png(32, 32, &rgba).unwrap();

        let mut buf = Vec::new();
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.push(32);
        buf.push(32);
        buf.push(0);
        buf.push(0);
        buf.extend_from_slice(&hx.to_le_bytes());
        buf.extend_from_slice(&hy.to_le_bytes());
        buf.extend_from_slice(&(png.len() as u32).to_le_bytes());
        buf.extend_from_slice(&22u32.to_le_bytes());
        buf.extend_from_slice(&png);
        buf
    }

    fn build_synthetic_ani(frames_cur: &[Vec<u8>], rates: &[u32], seq: &[u32]) -> Vec<u8> {
        let mut body = Vec::new();
        // anih chunk (36 bytes)
        body.extend_from_slice(b"anih");
        body.extend_from_slice(&36u32.to_le_bytes());
        body.extend_from_slice(&36u32.to_le_bytes()); // cbSize
        body.extend_from_slice(&(frames_cur.len() as u32).to_le_bytes()); // nFrames
        body.extend_from_slice(&(seq.len() as u32).to_le_bytes()); // nSteps
        body.extend_from_slice(&32u32.to_le_bytes()); // iWidth
        body.extend_from_slice(&32u32.to_le_bytes()); // iHeight
        body.extend_from_slice(&32u32.to_le_bytes()); // iBitCount
        body.extend_from_slice(&1u32.to_le_bytes()); // nPlanes
        body.extend_from_slice(&6u32.to_le_bytes()); // iDispRate (6 jiffies = 100ms)
        body.extend_from_slice(&1u32.to_le_bytes()); // bfAttributes (AF_ICON)

        if !rates.is_empty() {
            body.extend_from_slice(b"rate");
            body.extend_from_slice(&((rates.len() * 4) as u32).to_le_bytes());
            for &r in rates {
                body.extend_from_slice(&r.to_le_bytes());
            }
        }
        if !seq.is_empty() {
            body.extend_from_slice(b"seq ");
            body.extend_from_slice(&((seq.len() * 4) as u32).to_le_bytes());
            for &s in seq {
                body.extend_from_slice(&s.to_le_bytes());
            }
        }

        let mut fram_body = Vec::new();
        fram_body.extend_from_slice(b"fram");
        for cur in frames_cur {
            fram_body.extend_from_slice(b"icon");
            fram_body.extend_from_slice(&(cur.len() as u32).to_le_bytes());
            fram_body.extend_from_slice(cur);
            if cur.len() & 1 == 1 {
                fram_body.push(0);
            }
        }
        body.extend_from_slice(b"LIST");
        body.extend_from_slice(&(fram_body.len() as u32).to_le_bytes());
        body.extend_from_slice(&fram_body);

        let mut riff = Vec::new();
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
        riff.extend_from_slice(b"ACON");
        riff.extend_from_slice(&body);
        riff
    }

    #[test]
    fn test_decode_cur_32bpp_legacy_and_embedded_png_with_native_hotspots() {
        // 32-bpp BGRA with explicit alpha + hotspot (5, 3)
        let cur = build_synthetic_cur_32bpp(32, 32, 5, 3, [255, 128, 10, 255], false);
        let asset = decode_cursor_asset_bytes(&cur).expect("decode 32bpp .cur");
        assert_eq!(asset.format_label, "CUR");
        assert!(!asset.is_animated);
        let f = asset.frame_at(0).unwrap();
        assert_eq!((f.width, f.height), (32, 32));
        assert_eq!(f.native_hotspot, Some((5, 3)));
        assert_eq!(&f.rgba[0..4], &[10, 128, 255, 255]); // RGBA converted from BGRA
        assert_eq!(f.rgba[4 + 3], 0); // pixel (1,0) transparent

        // Legacy 32-bpp zero-alpha falls back to 1-bpp AND mask cleanly
        let legacy_cur = build_synthetic_cur_32bpp(32, 32, 2, 1, [0, 255, 0, 0], true);
        let legacy = decode_cursor_asset_bytes(&legacy_cur).expect("decode legacy .cur");
        let lf = legacy.frame_at(0).unwrap();
        assert_eq!(lf.native_hotspot, Some((2, 1)));
        assert_eq!(&lf.rgba[0..4], &[0, 255, 0, 255]);
        assert_eq!(lf.rgba[4 + 3], 0);

        // Embedded PNG inside .cur
        let png_cur = build_synthetic_cur_embedded_png(7, 4);
        let png_asset = decode_cursor_asset_bytes(&png_cur).expect("decode PNG .cur");
        assert_eq!(png_asset.format_label, "CUR");
        assert_eq!(png_asset.frame_at(0).unwrap().native_hotspot, Some((7, 4)));
        assert_eq!(&png_asset.frame_at(0).unwrap().rgba[0..4], &[10, 220, 255, 255]);
    }

    #[test]
    fn test_decode_ani_riff_acon_with_rate_and_seq_ordering() {
        let f0 = build_synthetic_cur_32bpp(32, 32, 1, 2, [0, 0, 255, 255], false); // Red
        let f1 = build_synthetic_cur_32bpp(32, 32, 4, 6, [0, 255, 0, 255], false); // Green
        let ani = build_synthetic_ani(&[f0, f1], &[6, 12, 3], &[1, 0, 1]);

        let asset = decode_cursor_asset_bytes(&ani).expect("decode .ani");
        assert_eq!(asset.format_label, "ANI");
        assert!(asset.is_animated);
        assert_eq!(asset.frames.len(), 3);
        // Step 0 -> frame 1 (Green), 6 jiffies = 100ms
        assert_eq!(&asset.frames[0].rgba[0..4], &[0, 255, 0, 255]);
        assert_eq!(asset.frames[0].native_hotspot, Some((4, 6)));
        assert_eq!(asset.frames[0].delay_ms, 100);
        // Step 1 -> frame 0 (Red), 12 jiffies = 200ms
        assert_eq!(&asset.frames[1].rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(asset.frames[1].native_hotspot, Some((1, 2)));
        assert_eq!(asset.frames[1].delay_ms, 200);
        // Step 2 -> frame 1 (Green), 3 jiffies = 50ms
        assert_eq!(asset.frames[2].delay_ms, 50);
    }

    #[test]
    fn test_decode_animated_gif_cursor() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame};

        let mut gif_bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif_bytes);
            let mut img1 = RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 0]));
            img1.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
            let mut img2 = RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 0]));
            img2.put_pixel(0, 0, image::Rgba([0, 255, 255, 255]));
            enc.encode_frame(Frame::from_parts(img1, 0, 0, Delay::from_numer_denom_ms(80, 1)))
                .unwrap();
            enc.encode_frame(Frame::from_parts(img2, 0, 0, Delay::from_numer_denom_ms(120, 1)))
                .unwrap();
        }
        let asset = decode_cursor_asset_bytes(&gif_bytes).expect("decode animated .gif");
        assert_eq!(asset.format_label, "GIF");
        assert!(asset.is_animated);
        assert_eq!(asset.frames.len(), 2);
        assert_eq!(asset.frames[0].delay_ms, 80);
        assert_eq!(asset.frames[1].delay_ms, 120);
    }

    #[test]
    fn test_bake_roblox_centered_cursor_lands_exact_hotspot_at_canvas_center() {
        // 32x32 arrow with bright red tip at (10, 2)
        let mut rgba = vec![0u8; 32 * 32 * 4];
        let tip_idx = (2 * 32 + 10) * 4;
        rgba[tip_idx..tip_idx + 4].copy_from_slice(&[255, 20, 30, 255]);
        let frame = DecodedCursorFrame {
            width: 32,
            height: 32,
            rgba,
            delay_ms: 0,
            native_hotspot: Some((10, 2)),
        };

        let baked = bake_roblox_centered_cursor_rgba(
            &frame,
            CursorHotspotMode::Auto,
            0.0,
            0.0,
            0,
        )
        .expect("bake centered cursor");
        assert_eq!((baked.scaled_hotspot_x, baked.scaled_hotspot_y), (10, 2));
        // half = max(10, 22, 2, 30) = 30 -> canvas = 60x60
        assert_eq!((baked.canvas_width, baked.canvas_height), (60, 60));
        // The bright red tip pixel MUST sit at exact center (30, 30)!
        let center_idx = (30 * 60 + 30) * 4;
        assert_eq!(&baked.canvas_rgba[center_idx..center_idx + 4], &[255, 20, 30, 255]);

        // Top-Left (0, 0) on 32x32 -> 64x64 with pixel (0,0) at (32,32)
        let mut tl_rgba = vec![0u8; 32 * 32 * 4];
        tl_rgba[0..4].copy_from_slice(&[0, 255, 180, 255]);
        let tl_frame = DecodedCursorFrame {
            width: 32,
            height: 32,
            rgba: tl_rgba,
            delay_ms: 0,
            native_hotspot: None,
        };
        let tl_baked = bake_roblox_centered_cursor_rgba(
            &tl_frame,
            CursorHotspotMode::TopLeft,
            0.0,
            0.0,
            0,
        )
        .expect("bake top-left");
        assert_eq!((tl_baked.canvas_width, tl_baked.canvas_height), (64, 64));
        let c64 = (32 * 64 + 32) * 4;
        assert_eq!(&tl_baked.canvas_rgba[c64..c64 + 4], &[0, 255, 180, 255]);

        // Oversized 256x256 auto-scales to 48px cleanly
        let big = DecodedCursorFrame {
            width: 256,
            height: 256,
            rgba: vec![255u8; 256 * 256 * 4],
            delay_ms: 0,
            native_hotspot: None,
        };
        let big_baked =
            bake_roblox_centered_cursor_rgba(&big, CursorHotspotMode::Center, 0.0, 0.0, 0)
                .expect("bake oversized");
        assert_eq!((big_baked.scaled_width, big_baked.scaled_height), (48, 48));
        assert_eq!((big_baked.canvas_width, big_baked.canvas_height), (48, 48));
    }

    #[test]
    fn test_corrupt_and_malformed_cursors_rejected_safely() {
        assert!(decode_cursor_asset_bytes(&[]).is_err());
        assert!(decode_cursor_asset_bytes(b"<html>404</html>").is_err());
        // Truncated CUR header
        assert!(decode_cursor_asset_bytes(&[0, 0, 2, 0, 1, 0, 32, 32]).is_err());
        // Empty RIFF ACON with zero frames
        assert!(decode_cursor_asset_bytes(b"RIFF\x04\x00\x00\x00ACON").is_err());
        // Invalid GIF magic
        assert!(decode_cursor_asset_bytes(b"GIF89a\x00\x00").is_err());
    }

    #[test]
    fn test_real_windows_system_cur_and_ani_files_decode_and_bake_cleanly() {
        let cur_path = std::path::Path::new(r"C:\Windows\Cursors\aero_arrow.cur");
        if cur_path.is_file() {
            let bytes = std::fs::read(cur_path).expect("read aero_arrow.cur");
            let asset = decode_cursor_asset_bytes(&bytes).expect("decode aero_arrow.cur");
            assert_eq!(asset.format_label, "CUR");
            let f = asset.frame_at(0).unwrap();
            assert!(f.width >= 16 && f.height >= 16);
            assert!(f.native_hotspot.is_some());
            let (baked, png) =
                bake_roblox_centered_cursor_png(f, CursorHotspotMode::Auto, 0.0, 0.0, 0)
                    .expect("bake aero_arrow.cur");
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert_eq!(baked.canvas_width, baked.canvas_height);
            assert_eq!(baked.canvas_width % 2, 0);
        }

        let ani_path = std::path::Path::new(r"C:\Windows\Cursors\aero_busy.ani");
        if ani_path.is_file() {
            let bytes = std::fs::read(ani_path).expect("read aero_busy.ani");
            let asset = decode_cursor_asset_bytes(&bytes).expect("decode aero_busy.ani");
            assert_eq!(asset.format_label, "ANI");
            assert!(asset.is_animated);
            assert!(asset.frames.len() > 1);
            for frame in &asset.frames {
                assert!(frame.width >= 16 && frame.height >= 16);
                assert!(frame.delay_ms >= 20);
            }
            let (_, png) = bake_roblox_centered_cursor_png(
                asset.frame_at(0).unwrap(),
                CursorHotspotMode::Auto,
                0.0,
                0.0,
                0,
            )
            .expect("bake aero_busy.ani frame 0");
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
    }

    #[test]
    fn test_streaming_gif_decode_subsampling_timing_parity_and_header_scanners() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame};

        // 75-frame animated GIF (> MAX_CURSOR_ANIM_FRAMES=60 -> stride=2 -> 38 kept frames)
        let mut gif_bytes = Vec::new();
        let mut expected_total_ms: u32 = 0;
        {
            let mut enc = GifEncoder::new(&mut gif_bytes);
            for i in 0..75u32 {
                let mut img = RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 0, 0]));
                img.put_pixel(0, 0, image::Rgba([(i * 3) as u8, 120, 255, 255]));
                // Alternate 40ms / 60ms (exact centiseconds in GIF format)
                let delay = if i % 2 == 0 { 40 } else { 60 };
                expected_total_ms += delay;
                enc.encode_frame(Frame::from_parts(
                    img,
                    0,
                    0,
                    Delay::from_numer_denom_ms(delay, 1),
                ))
                .unwrap();
            }
        }

        assert_eq!(count_gif_frames_in_bytes(&gif_bytes), Some(75));
        assert_eq!(count_gif_frames_capped(Cursor::new(&gif_bytes), 2), Some(2));

        let decoded = decode_gif_bytes(&gif_bytes).expect("streaming GIF decode");
        assert!(decoded.is_animated);
        assert_eq!(decoded.frames.len(), 38);
        assert!(decoded.frames.len() <= MAX_CURSOR_ANIM_FRAMES);
        let decoded_total_ms: u32 = decoded.frames.iter().map(|f| f.delay_ms).sum();
        assert_eq!(decoded_total_ms, expected_total_ms);

        // Single-frame GIF header scanner reports 1 frame
        let mut static_gif = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut static_gif);
            let img = RgbaImage::from_pixel(8, 8, image::Rgba([10, 20, 30, 255]));
            enc.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
        }
        assert_eq!(count_gif_frames_in_bytes(&static_gif), Some(1));
        assert_eq!(count_gif_frames_capped(Cursor::new(&static_gif), 2), Some(1));

        // ANI header-only reader distinguishes 1-frame vs multi-frame without decoding bitmaps
        let f0 = build_synthetic_cur_32bpp(32, 32, 1, 1, [0, 0, 255, 255], false);
        let f1 = build_synthetic_cur_32bpp(32, 32, 2, 2, [0, 255, 0, 255], false);
        let ani_single = build_synthetic_ani(&[f0.clone()], &[6], &[0]);
        let ani_multi = build_synthetic_ani(&[f0, f1], &[6, 6], &[]);
        assert!(!ani_has_multiple_frames_reader(&mut Cursor::new(&ani_single)));
        assert!(ani_has_multiple_frames_reader(&mut Cursor::new(&ani_multi)));

        // Direct move path in decode_ani_bytes when seq is empty preserves delays & pixels
        let ani_no_seq = decode_ani_bytes(&ani_multi).expect("decode ani without seq");
        assert!(ani_no_seq.is_animated);
        assert_eq!(ani_no_seq.frames.len(), 2);
        assert_eq!(ani_no_seq.frames[0].delay_ms, 100);
        assert_eq!(ani_no_seq.frames[1].delay_ms, 100);

        // Oversized PNG (2049x1) is rejected upfront by into_dimensions() BEFORE decoding pixels
        let oversized_rgba = vec![0u8; (MAX_CURSOR_SINGLE_DIM as usize + 1) * 4];
        let oversized_png = encode_rgba_to_png(MAX_CURSOR_SINGLE_DIM + 1, 1, &oversized_rgba)
            .expect("encode oversized test png");
        let err = decode_cursor_asset_bytes(&oversized_png).unwrap_err();
        assert!(err.contains("out of safe bounds"));
    }

    #[test]
    fn test_dib_zero_bpp_rejected_before_allocation_and_bitfields_decoded() {
        // Malformed 0-bpp DIB header claiming 2048x2048 pixels must be rejected before allocation
        let mut bad_dib = vec![0u8; 40];
        bad_dib[0..4].copy_from_slice(&40u32.to_le_bytes()); // biSize
        bad_dib[4..8].copy_from_slice(&2048i32.to_le_bytes()); // biWidth
        bad_dib[8..12].copy_from_slice(&4096i32.to_le_bytes()); // biHeight (2 * 2048)
        bad_dib[12..14].copy_from_slice(&1u16.to_le_bytes()); // biPlanes
        bad_dib[14..16].copy_from_slice(&0u16.to_le_bytes()); // biBitCount = 0 (invalid)
        let err = decode_ico_dib_payload(&bad_dib, 256, 256).unwrap_err();
        assert!(err.contains("bit depth"), "unexpected err: {}", err);

        // Valid 32-bpp BI_BITFIELDS DIB with swapped R/B masks (0x000000FF = R, 0x0000FF00 = G, 0x00FF0000 = B)
        let mut bf_dib = vec![0u8; 40 + 12 + 4 + 4];
        bf_dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        bf_dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        bf_dib[8..12].copy_from_slice(&2i32.to_le_bytes()); // 2 * 1
        bf_dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        bf_dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        bf_dib[16..20].copy_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
        bf_dib[40..44].copy_from_slice(&0x0000_00FFu32.to_le_bytes()); // R
        bf_dib[44..48].copy_from_slice(&0x0000_FF00u32.to_le_bytes()); // G
        bf_dib[48..52].copy_from_slice(&0x00FF_0000u32.to_le_bytes()); // B
        // Pixel: R=0x11, G=0x22, B=0x33, A=0xFF -> little-endian u32 = 0xFF332211
        bf_dib[52..56].copy_from_slice(&0xFF33_2211u32.to_le_bytes());
        let (w, h, rgba) = decode_ico_dib_payload(&bf_dib, 1, 1).expect("decode BI_BITFIELDS");
        assert_eq!((w, h), (1, 1));
        assert_eq!(rgba, vec![0x11, 0x22, 0x33, 0xFF]);

        // Overlapping BI_BITFIELDS masks must be rejected cleanly
        bf_dib[44..48].copy_from_slice(&0x0000_00FFu32.to_le_bytes());
        assert!(decode_ico_dib_payload(&bf_dib, 1, 1).is_err());
    }

    #[test]
    fn test_multiframe_gif_and_ani_stay_within_rgba_budget_and_downscale() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame};

        // 4-frame 320x320 GIF (> 256px) must be downscaled to <= 256px and stay well under 32 MiB
        let mut gif_bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif_bytes);
            for i in 0..4u8 {
                let img = RgbaImage::from_pixel(320, 320, image::Rgba([i * 50, 120, 200, 255]));
                enc.encode_frame(Frame::from_parts(
                    img,
                    0,
                    0,
                    Delay::from_numer_denom_ms(40, 1),
                ))
                .unwrap();
            }
        }
        let decoded_gif = decode_gif_bytes(&gif_bytes).expect("decode oversized gif");
        assert_eq!(decoded_gif.frames.len(), 4);
        let gif_total_bytes: usize = decoded_gif.frames.iter().map(|f| f.rgba.len()).sum();
        assert!(gif_total_bytes <= MAX_CURSOR_ANIM_RGBA_BYTES);
        for f in &decoded_gif.frames {
            assert!(f.width <= MAX_CURSOR_ANIM_FRAME_DIM && f.height <= MAX_CURSOR_ANIM_FRAME_DIM);
        }

        // Multi-frame ANI using repeated seq indices stays within MAX_CURSOR_ANIM_RGBA_BYTES
        let f0 = build_synthetic_cur_32bpp(32, 32, 1, 1, [0, 0, 255, 255], false);
        let f1 = build_synthetic_cur_32bpp(32, 32, 2, 2, [0, 255, 0, 255], false);
        let seq: Vec<u32> = (0..80).map(|i| i % 2).collect();
        let ani = build_synthetic_ani(&[f0, f1], &[6, 6], &seq);
        let decoded_ani = decode_ani_bytes(&ani).expect("decode multi-frame ani");
        assert!(decoded_ani.frames.len() <= MAX_CURSOR_ANIM_FRAMES);
        let ani_total_bytes: usize = decoded_ani.frames.iter().map(|f| f.rgba.len()).sum();
        assert!(ani_total_bytes <= MAX_CURSOR_ANIM_RGBA_BYTES);
    }
}
