use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, Visuals};

static WINDOWS_EMOJI_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_SYMBOL_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_SEGOE_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_CJK_SC_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_CJK_TC_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_CJK_JP_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_CJK_KR_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_INDIC_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_THAI_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static FONT_EPOCH: AtomicU64 = AtomicU64::new(1);

const CONTEXT_FONT_STATE_ID: &str = "oxidestrap_context_font_state";
const CONTEXT_PREVIEW_FONT_ID: &str = "oxidestrap_context_preview_font_snap";
const SUBTLE_PATTERN_TEX_ID: &str = "oxidestrap_subtle_micro_pattern_tex";
const MAX_FONT_FILE_BYTES: usize = 32 * 1024 * 1024;

const FONT_BIT_SEGOE_UI: u16 = 1 << 0;
const FONT_BIT_CJK_SC: u16 = 1 << 1;
const FONT_BIT_CJK_TC: u16 = 1 << 2;
const FONT_BIT_CJK_JP: u16 = 1 << 3;
const FONT_BIT_CJK_KR: u16 = 1 << 4;
const FONT_BIT_INDIC: u16 = 1 << 5;
const FONT_BIT_THAI: u16 = 1 << 6;
const FONT_BIT_EMOJI: u16 = 1 << 7;
const FONT_BIT_SYMBOL: u16 = 1 << 8;
const FONT_BITS_ALL_UNICODE: u16 = (1 << 9) - 1;

#[derive(Clone, Copy, Default)]
struct ContextFontState {
    preview_fonts_loaded: bool,
    unicode_fonts_loaded: bool,
    all_unicode_loaded: bool,
    loaded_font_mask: u16,
    ad_hoc_font_mask: u16,
    last_font_lang: Option<crate::ui::i18n::AppLanguage>,
    rebuilds: u32,
}

#[derive(Clone)]
struct PreviewFontSnapshot {
    font_theme: crate::config::FontTheme,
    custom_font_path: Option<String>,
}

impl PreviewFontSnapshot {
    fn from_config(config: &crate::config::AppConfig) -> Self {
        Self {
            font_theme: config.font_theme.clone(),
            custom_font_path: config.custom_font_path.clone(),
        }
    }

    fn to_minimal_config(&self) -> crate::config::AppConfig {
        let mut cfg = crate::config::AppConfig::default();
        cfg.font_theme = self.font_theme.clone();
        cfg.custom_font_path = self.custom_font_path.clone();
        cfg
    }
}

/// Returns the monotonically increasing font generation counter incremented on every
/// `StyleManager` font atlas update so galley caches know when to re-bake UVs.
pub fn current_font_epoch() -> u64 {
    FONT_EPOCH.load(Ordering::SeqCst)
}

#[cfg(windows)]
fn map_readonly_file_static(path: &Path) -> Option<&'static [u8]> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileSizeEx, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
        OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, FILE_MAP_READ, PAGE_READONLY,
    };

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.is_empty() || wide.contains(&0) {
        return None;
    }
    wide.push(0);

    unsafe {
        let file = CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if file == INVALID_HANDLE_VALUE || file.is_null() {
            return None;
        }

        let mut file_size: i64 = 0;
        if GetFileSizeEx(file, &mut file_size) == 0
            || file_size < 12
            || (file_size as u64) > MAX_FONT_FILE_BYTES as u64
        {
            CloseHandle(file);
            return None;
        }
        let Some(len) = usize::try_from(file_size).ok() else {
            CloseHandle(file);
            return None;
        };

        let mapping = CreateFileMappingW(
            file,
            std::ptr::null(),
            PAGE_READONLY,
            0,
            0,
            std::ptr::null(),
        );
        CloseHandle(file);
        if mapping.is_null() || mapping == INVALID_HANDLE_VALUE {
            return None;
        }

        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len);
        CloseHandle(mapping);
        if view.Value.is_null() {
            return None;
        }

        // Intentional process-lifetime read-only file mapping: Windows keeps the mapped view
        // valid after closing file & mapping handles until process exit (0 KB private RAM).
        Some(std::slice::from_raw_parts(view.Value as *const u8, len))
    }
}

#[cfg(not(windows))]
fn map_readonly_file_static(path: &Path) -> Option<&'static [u8]> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() < 12 || meta.len() > MAX_FONT_FILE_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 12 || bytes.len() > MAX_FONT_FILE_BYTES {
        return None;
    }
    Some(Box::leak(bytes.into_boxed_slice()))
}

fn load_windows_system_font(filename: &str) -> Option<&'static [u8]> {
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let candidates = [
        windir.join("Fonts").join(filename),
        PathBuf::from(r"C:\Windows\Fonts").join(filename),
    ];
    for path in &candidates {
        if let Some(mapped) = map_readonly_file_static(path) {
            return Some(mapped);
        }
    }
    None
}

fn cached_emoji_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_EMOJI_FONT_BYTES.get_or_init(|| load_windows_system_font("seguiemj.ttf"))
}

fn cached_symbol_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_SYMBOL_FONT_BYTES.get_or_init(|| load_windows_system_font("seguisym.ttf"))
}

fn cached_segoe_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_SEGOE_FONT_BYTES.get_or_init(|| load_windows_system_font("segoeui.ttf"))
}

fn cached_cjk_sc_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_CJK_SC_FONT_BYTES.get_or_init(|| load_windows_system_font("msyh.ttc"))
}

fn cached_cjk_tc_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_CJK_TC_FONT_BYTES.get_or_init(|| load_windows_system_font("msjh.ttc"))
}

fn cached_cjk_jp_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_CJK_JP_FONT_BYTES.get_or_init(|| load_windows_system_font("YuGothM.ttc"))
}

fn cached_cjk_kr_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_CJK_KR_FONT_BYTES.get_or_init(|| load_windows_system_font("malgun.ttf"))
}

fn cached_indic_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_INDIC_FONT_BYTES.get_or_init(|| load_windows_system_font("Nirmala.ttc"))
}

fn cached_thai_font_bytes() -> Option<&'static [u8]> {
    *WINDOWS_THAI_FONT_BYTES.get_or_init(|| load_windows_system_font("LeelawUI.ttf"))
}

/// Validates SFNT (`.ttf`/`.otf`) or TrueType Collection (`.ttc`) structure, table directory
/// bounds, and required glyph/metrics tables in pure Rust so malformed or truncated font files
/// never trigger an unrecoverable `epaint` / `ab_glyph` panic under `panic = "abort"`.
pub(crate) fn is_valid_sfnt_or_ttc_font(bytes: &[u8], font_index: u32) -> bool {
    if bytes.len() < 12 || bytes.len() > MAX_FONT_FILE_BYTES {
        return false;
    }

    let is_valid_sfnt_tag = |tag: &[u8]| -> bool {
        matches!(tag, b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"typ1")
    };

    let sfnt_offset = if &bytes[0..4] == b"ttcf" {
        let num_fonts = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        if num_fonts == 0 || font_index >= num_fonts {
            return false;
        }
        let Some(entry_off) = (font_index as usize)
            .checked_mul(4)
            .and_then(|o| 12usize.checked_add(o))
        else {
            return false;
        };
        let Some(entry_end) = entry_off.checked_add(4) else {
            return false;
        };
        if entry_end > bytes.len() {
            return false;
        }
        let off = u32::from_be_bytes([
            bytes[entry_off],
            bytes[entry_off + 1],
            bytes[entry_off + 2],
            bytes[entry_off + 3],
        ]) as usize;
        let Some(hdr_end) = off.checked_add(12) else {
            return false;
        };
        if hdr_end > bytes.len() || !is_valid_sfnt_tag(&bytes[off..off + 4]) {
            return false;
        }
        off
    } else if font_index == 0 && is_valid_sfnt_tag(&bytes[0..4]) {
        0usize
    } else {
        return false;
    };

    let num_tables = u16::from_be_bytes([bytes[sfnt_offset + 4], bytes[sfnt_offset + 5]]) as usize;
    if num_tables == 0 {
        return false;
    }
    let dir_start = sfnt_offset + 12;
    let Some(dir_len) = num_tables.checked_mul(16) else {
        return false;
    };
    let Some(dir_end) = dir_start.checked_add(dir_len) else {
        return false;
    };
    if dir_end > bytes.len() {
        return false;
    }

    let mut has_head = false;
    let mut has_hhea = false;
    let mut has_maxp = false;
    let mut has_cmap = false;
    let mut has_hmtx = false;
    let mut has_glyf = false;
    let mut has_loca = false;
    let mut has_cff = false;

    for i in 0..num_tables {
        let rec_off = dir_start + i * 16;
        let tag = &bytes[rec_off..rec_off + 4];
        let table_offset = u32::from_be_bytes([
            bytes[rec_off + 8],
            bytes[rec_off + 9],
            bytes[rec_off + 10],
            bytes[rec_off + 11],
        ]) as usize;
        let table_len = u32::from_be_bytes([
            bytes[rec_off + 12],
            bytes[rec_off + 13],
            bytes[rec_off + 14],
            bytes[rec_off + 15],
        ]) as usize;
        let Some(table_end) = table_offset.checked_add(table_len) else {
            return false;
        };
        if table_end > bytes.len() {
            return false;
        }

        match tag {
            b"head" => {
                if table_len < 54 {
                    return false;
                }
                let magic = &bytes[table_offset + 12..table_offset + 16];
                let upem = u16::from_be_bytes([bytes[table_offset + 18], bytes[table_offset + 19]]);
                if magic != [0x5Fu8, 0x0F, 0x3C, 0xF5].as_slice() || upem < 16 {
                    return false;
                }
                has_head = true;
            }
            b"hhea" => {
                if table_len < 36 {
                    return false;
                }
                let num_hmetrics =
                    u16::from_be_bytes([bytes[table_offset + 34], bytes[table_offset + 35]]);
                if num_hmetrics == 0 {
                    return false;
                }
                has_hhea = true;
            }
            b"maxp" => {
                if table_len < 6 {
                    return false;
                }
                let num_glyphs =
                    u16::from_be_bytes([bytes[table_offset + 4], bytes[table_offset + 5]]);
                if num_glyphs == 0 {
                    return false;
                }
                has_maxp = true;
            }
            b"cmap" => {
                if table_len < 4 {
                    return false;
                }
                has_cmap = true;
            }
            b"hmtx" => {
                if table_len < 4 {
                    return false;
                }
                has_hmtx = true;
            }
            b"glyf" => {
                has_glyf = true;
            }
            b"loca" => {
                if table_len >= 4 {
                    has_loca = true;
                }
            }
            b"CFF " => {
                if table_len >= 4 {
                    has_cff = true;
                }
            }
            b"CFF2" => {
                if table_len >= 5 {
                    has_cff = true;
                }
            }
            _ => {}
        }
    }

    has_head && has_hhea && has_maxp && has_cmap && has_hmtx && ((has_glyf && has_loca) || has_cff)
}

/// Parses an OpenType/TrueType Collection (`ttcf`) header and returns the number of font faces
/// contained in `bytes`, or `1` for standard single-face `.ttf`/`.otf` files.
pub(crate) fn ttc_face_count(bytes: &[u8]) -> u32 {
    if bytes.len() >= 12 && &bytes[0..4] == b"ttcf" {
        let count = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let min_header_len = 12usize.saturating_add((count as usize).saturating_mul(4));
        if count >= 1 && bytes.len() >= min_header_len {
            return count;
        }
    }
    1
}

/// Selects `preferred_index` when `bytes` is a TrueType Collection with enough faces,
/// otherwise safely falls back to face `0`.
pub(crate) fn resolve_font_face_index(bytes: &[u8], preferred_index: u32) -> u32 {
    if preferred_index > 0 && ttc_face_count(bytes) > preferred_index {
        preferred_index
    } else {
        0
    }
}

/// Returns the minimal set of Windows system font keys required to render `lang`.
/// Latin-Extended, Cyrillic, Vietnamese, Turkish, Polish, Hmong, and shaped Arabic all fit
/// inside `SegoeUI` (~0.9 MiB) so inactive CJK/Indic/Thai fonts stay completely unmapped.
fn fonts_needed_for_language(
    lang: Option<crate::ui::i18n::AppLanguage>,
) -> &'static [&'static str] {
    use crate::ui::i18n::AppLanguage;
    match lang {
        Some(AppLanguage::ChineseSimplified) => &["MicrosoftYaHeiUI", "SegoeUI"],
        Some(AppLanguage::ChineseTraditional) => &["MicrosoftJhengHeiUI", "SegoeUI"],
        Some(AppLanguage::Japanese) => &["YuGothicUI", "SegoeUI"],
        Some(AppLanguage::Korean) => &["MalgunGothic", "SegoeUI"],
        Some(AppLanguage::Hindi) => &["NirmalaUI", "SegoeUI"],
        Some(AppLanguage::Thai) => &["LeelawadeeUI", "SegoeUI"],
        _ => &["SegoeUI"],
    }
}

#[inline]
fn font_name_to_bit(name: &str) -> u16 {
    match name {
        "SegoeUI" => FONT_BIT_SEGOE_UI,
        "MicrosoftYaHeiUI" => FONT_BIT_CJK_SC,
        "MicrosoftJhengHeiUI" => FONT_BIT_CJK_TC,
        "YuGothicUI" => FONT_BIT_CJK_JP,
        "MalgunGothic" => FONT_BIT_CJK_KR,
        "NirmalaUI" => FONT_BIT_INDIC,
        "LeelawadeeUI" => FONT_BIT_THAI,
        "SegoeUIEmoji" => FONT_BIT_EMOJI,
        "SegoeUISymbol" => FONT_BIT_SYMBOL,
        _ => 0,
    }
}

fn font_mask_for_names(names: &[&'static str]) -> u16 {
    let mut mask = 0u16;
    for &name in names {
        mask |= font_name_to_bit(name);
    }
    mask
}

/// Inspects non-ASCII codepoints in `text` and returns only the minimal script font bitmask
/// required to render them, avoiding eager loading of unrelated CJK/Indic/Thai font files.
fn script_font_mask_for_text(
    text: &str,
    active_lang: Option<crate::ui::i18n::AppLanguage>,
) -> u16 {
    use crate::ui::i18n::AppLanguage;
    let mut mask = 0u16;
    for ch in text.chars() {
        let cp = ch as u32;
        if cp <= 0x7F {
            continue;
        }
        match cp {
            // Emoji variation selectors / ZWJ
            0x200D | 0xFE00..=0xFE0F => {
                mask |= FONT_BIT_EMOJI | FONT_BIT_SYMBOL;
            }
            // Latin-Ext, Greek, Cyrillic, Armenian, Hebrew, Arabic (+ Presentation Forms), Vietnamese, Punctuation
            0x0080..=0x08FF | 0x1E00..=0x206F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => {
                mask |= FONT_BIT_SEGOE_UI;
            }
            // Devanagari & Indic scripts
            0x0900..=0x0DFF => {
                mask |= FONT_BIT_INDIC;
            }
            // Thai & Lao
            0x0E00..=0x0EFF => {
                mask |= FONT_BIT_THAI;
            }
            // Hangul (Korean)
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => {
                mask |= FONT_BIT_CJK_KR;
            }
            // Hiragana / Katakana (Japanese)
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF65..=0xFF9F => {
                mask |= FONT_BIT_CJK_JP;
            }
            // CJK Unified Ideographs / CJK Symbols / Fullwidth Forms
            0x2E80..=0x303F
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFF64 => {
                mask |= match active_lang {
                    Some(AppLanguage::ChineseTraditional) => FONT_BIT_CJK_TC,
                    Some(AppLanguage::Japanese) => FONT_BIT_CJK_JP,
                    Some(AppLanguage::Korean) => FONT_BIT_CJK_KR,
                    _ => FONT_BIT_CJK_SC,
                };
            }
            // Arrows, math/technical symbols, dingbats, geometric shapes, pictographs & emoji
            0x2070..=0x2BFF | 0x1F000..=0x1FFFF => {
                mask |= FONT_BIT_EMOJI | FONT_BIT_SYMBOL;
            }
            _ => {
                mask |= FONT_BIT_SEGOE_UI | FONT_BIT_SYMBOL;
            }
        }
    }
    mask
}

/// Returns the ordered list of calibrated Windows UI Unicode fallback font keys for `lang`.
/// CJK locales place their regional UI face first so Han unification glyphs stay consistent.
pub(crate) fn unicode_fallback_priority_for_language(
    lang: Option<crate::ui::i18n::AppLanguage>,
) -> [&'static str; 9] {
    use crate::ui::i18n::AppLanguage;
    match lang {
        Some(AppLanguage::ChineseSimplified) => [
            "MicrosoftYaHeiUI",
            "MicrosoftJhengHeiUI",
            "YuGothicUI",
            "MalgunGothic",
            "SegoeUI",
            "NirmalaUI",
            "LeelawadeeUI",
            "SegoeUIEmoji",
            "SegoeUISymbol",
        ],
        Some(AppLanguage::ChineseTraditional) => [
            "MicrosoftJhengHeiUI",
            "MicrosoftYaHeiUI",
            "YuGothicUI",
            "MalgunGothic",
            "SegoeUI",
            "NirmalaUI",
            "LeelawadeeUI",
            "SegoeUIEmoji",
            "SegoeUISymbol",
        ],
        Some(AppLanguage::Japanese) => [
            "YuGothicUI",
            "MicrosoftYaHeiUI",
            "MicrosoftJhengHeiUI",
            "MalgunGothic",
            "SegoeUI",
            "NirmalaUI",
            "LeelawadeeUI",
            "SegoeUIEmoji",
            "SegoeUISymbol",
        ],
        Some(AppLanguage::Korean) => [
            "MalgunGothic",
            "MicrosoftYaHeiUI",
            "YuGothicUI",
            "MicrosoftJhengHeiUI",
            "SegoeUI",
            "NirmalaUI",
            "LeelawadeeUI",
            "SegoeUIEmoji",
            "SegoeUISymbol",
        ],
        _ => [
            "SegoeUI",
            "MicrosoftYaHeiUI",
            "MicrosoftJhengHeiUI",
            "YuGothicUI",
            "MalgunGothic",
            "NirmalaUI",
            "LeelawadeeUI",
            "SegoeUIEmoji",
            "SegoeUISymbol",
        ],
    }
}

fn load_calibrated_unicode_font_data(name: &'static str) -> Option<egui::FontData> {
    // Baseline calibration relative to NotoSans-Regular (upem=1000, hhea asc=1069, desc=-293).
    // Windows CJK TTC collections place the zero-lineGap UI face at index 1 (fixes Yu Gothic Medium's
    // -4.33pt shift), and FontTweak aligns mixed Latin/CJK/Indic/Thai/Emoji to one flat baseline.
    let (bytes, preferred_index, y_offset_factor) = match name {
        "SegoeUI" => (cached_segoe_font_bytes()?, 0, -0.025_f32),
        "MicrosoftYaHeiUI" => (cached_cjk_sc_font_bytes()?, 1, 0.0_f32),
        "MicrosoftJhengHeiUI" => (cached_cjk_tc_font_bytes()?, 1, 0.0_f32),
        "YuGothicUI" => (cached_cjk_jp_font_bytes()?, 1, -0.025_f32),
        "MalgunGothic" => (cached_cjk_kr_font_bytes()?, 0, -0.035_f32),
        "NirmalaUI" => (cached_indic_font_bytes()?, 0, -0.025_f32),
        "LeelawadeeUI" => (cached_thai_font_bytes()?, 0, -0.025_f32),
        "SegoeUIEmoji" => (cached_emoji_font_bytes()?, 0, 0.18_f32),
        "SegoeUISymbol" => (cached_symbol_font_bytes()?, 0, -0.025_f32),
        _ => return None,
    };
    let idx = resolve_font_face_index(bytes, preferred_index);
    if !is_valid_sfnt_or_ttc_font(bytes, idx) {
        return None;
    }
    let mut data = egui::FontData::from_static(bytes);
    data.index = idx;
    if y_offset_factor != 0.0 {
        data.tweak = egui::FontTweak {
            y_offset_factor,
            ..Default::default()
        };
    }
    Some(data)
}

fn insert_unicode_fallbacks(
    family_list: &mut Vec<String>,
    extra_names: &[&'static str],
    insert_at: usize,
) {
    let mut pos = insert_at.min(family_list.len());
    for &name in extra_names {
        if !family_list.iter().any(|existing| existing == name) {
            family_list.insert(pos, name.to_owned());
            pos += 1;
        }
    }
}

/// Generates a repeatable 16x16 white alpha-mask geometric micro-pattern tile (1 KB RGBA)
/// inspired by Nintendo Switch / Wii U / 3DS tactile backgrounds. White RGB allows a single
/// cached texture per context to tint cleanly to any active theme palette at draw time.
fn build_subtle_micro_pattern_image() -> egui::ColorImage {
    const SIZE: usize = 16;
    let mut rgba = [0u8; SIZE * SIZE * 4];
    for px in rgba.chunks_exact_mut(4) {
        px[0] = 255;
        px[1] = 255;
        px[2] = 255;
        px[3] = 0;
    }

    let mut set_alpha = |x: usize, y: usize, a: u8| {
        let idx = (y * SIZE + x) * 4;
        rgba[idx + 3] = a;
    };

    // Ultra-delicate Nintendo-inspired micro-cross/dot lattice (fine 1px center + soft 3px halo)
    for &(cx, cy) in &[(4usize, 4usize), (12usize, 12usize)] {
        set_alpha(cx, cy, 255);
        set_alpha(cx - 1, cy, 95);
        set_alpha(cx + 1, cy, 95);
        set_alpha(cx, cy - 1, 95);
        set_alpha(cx, cy + 1, 95);
    }

    // Whisper-soft diagonal micro-dots on alternating half-grid intersections
    set_alpha(12, 4, 115);
    set_alpha(4, 12, 115);

    egui::ColorImage::from_rgba_unmultiplied([SIZE, SIZE], &rgba)
}

fn get_or_create_subtle_micro_pattern_tex(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new(SUBTLE_PATTERN_TEX_ID);
    if let Some(existing) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return existing;
    }
    let handle = ctx.load_texture(
        "oxidestrap_subtle_micro_pattern",
        build_subtle_micro_pattern_image(),
        egui::TextureOptions::LINEAR_REPEAT,
    );
    ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
    handle
}

/// Sutherland-Hodgman UV clipping of a convex textured polygon against a clockwise rounded-rect hull.
fn clip_textured_poly_sutherland_hodgman(
    poly: &[(egui::Pos2, egui::Pos2)],
    clip_poly: &[egui::Pos2],
) -> Vec<(egui::Pos2, egui::Pos2)> {
    let mut current: Vec<(egui::Pos2, egui::Pos2)> = poly.to_vec();
    let mut next: Vec<(egui::Pos2, egui::Pos2)> = Vec::with_capacity(32);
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

            let intersect = |a: (egui::Pos2, egui::Pos2),
                             b: (egui::Pos2, egui::Pos2),
                             da: f32,
                             db: f32|
             -> Option<(egui::Pos2, egui::Pos2)> {
                let denom = da - db;
                if denom.abs() <= 1e-6 {
                    return None;
                }
                let t = (da / denom).clamp(0.0, 1.0);
                let pos = egui::Pos2::new(
                    a.0.x + (b.0.x - a.0.x) * t,
                    a.0.y + (b.0.y - a.0.y) * t,
                );
                let uv = egui::Pos2::new(
                    a.1.x + (b.1.x - a.1.x) * t,
                    a.1.y + (b.1.y - a.1.y) * t,
                );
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

fn build_textured_rounded_rect_mesh(
    rect: egui::Rect,
    rounding: egui::Rounding,
    tex_id: egui::TextureId,
    uv_rect: egui::Rect,
    tint: Color32,
) -> Option<egui::epaint::Mesh> {
    if rect.width() <= 0.5 || rect.height() <= 0.5 {
        return None;
    }
    let clip_poly = crate::ui::themes::build_rounded_rect_clip_poly(rect, rounding);
    if clip_poly.len() < 3 {
        return None;
    }
    let src_poly = [
        (rect.left_top(), uv_rect.left_top()),
        (rect.right_top(), uv_rect.right_top()),
        (rect.right_bottom(), uv_rect.right_bottom()),
        (rect.left_bottom(), uv_rect.left_bottom()),
    ];
    let clipped = clip_textured_poly_sutherland_hodgman(&src_poly, &clip_poly);
    if clipped.len() < 3 {
        return None;
    }
    let mut mesh = egui::epaint::Mesh::with_texture(tex_id);
    mesh.vertices.reserve(clipped.len());
    mesh.indices.reserve((clipped.len() - 2) * 3);
    for &(pos, uv) in &clipped {
        mesh.vertices.push(egui::epaint::Vertex {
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
    Some(mesh)
}

/// Paints a textured rectangle clipped strictly to `rounding` via Sutherland-Hodgman UV clipping
/// so zero pixels bleed past rounded corners, with a 4-vertex quad fast-path for `Rounding::ZERO`.
pub(crate) fn paint_textured_rounded_rect(
    painter: &egui::Painter,
    rect: egui::Rect,
    rounding: egui::Rounding,
    tex_id: egui::TextureId,
    uv_rect: egui::Rect,
    tint: egui::Color32,
) {
    if rect.width() <= 0.5 || rect.height() <= 0.5 {
        return;
    }
    if rounding == Rounding::ZERO {
        painter.image(tex_id, rect, uv_rect, tint);
        return;
    }
    if let Some(mesh) = build_textured_rounded_rect_mesh(rect, rounding, tex_id, uv_rect, tint) {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Paints an ultra-subtle Nintendo-inspired geometric micro-pattern across `rect`, strictly clipped
/// to `rounding` and softly tinted to the active theme's `accent_primary` + `text_primary`.
pub fn paint_subtle_micro_pattern(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: egui::Rect,
    rounding: egui::Rounding,
    palette: &crate::ui::themes::ThemePalette,
) {
    if rect.width() <= 2.0 || rect.height() <= 2.0 {
        return;
    }
    let tex = get_or_create_subtle_micro_pattern_tex(ctx);
    let accent = palette.accent_primary;
    let text = palette.text_primary;
    let r = ((accent.r() as u16 * 45 + text.r() as u16 * 55) / 100) as u16;
    let g = ((accent.g() as u16 * 45 + text.g() as u16 * 55) / 100) as u16;
    let b = ((accent.b() as u16 * 45 + text.b() as u16 * 55) / 100) as u16;
    // Use premultiplied gamma-space alpha (~9% sRGB) directly instead of `from_rgba_unmultiplied`
    // (whose linear->sRGB gamma boost would inflate a=14 to ~27% brightness over dark glass).
    const PATTERN_ALPHA: u16 = 22;
    let tint = Color32::from_rgba_premultiplied(
        ((r * PATTERN_ALPHA + 127) / 255) as u8,
        ((g * PATTERN_ALPHA + 127) / 255) as u8,
        ((b * PATTERN_ALPHA + 127) / 255) as u8,
        PATTERN_ALPHA as u8,
    );
    let uv_rect = egui::Rect::from_min_max(
        egui::Pos2::ZERO,
        egui::Pos2::new(rect.width() / 16.0, rect.height() / 16.0),
    );
    paint_textured_rounded_rect(painter, rect, rounding, tex.id(), uv_rect, tint);
}

pub struct StyleManager;

impl StyleManager {
    pub const PREVIEW_FONT_NAME: &'static str = "ActiveFontTheme";
    pub const WINDOW_BG_FILL: Color32 = Color32::from_rgba_premultiplied(16, 18, 26, 230);
    pub const WINDOW_BORDER_COLOR: Color32 = Color32::from_rgb(42, 48, 68);
    pub const WINDOW_ROUNDING: f32 = 10.0;
    pub const WINDOW_BORDER_INSET: f32 = 0.5;

    /// Builds the unified OxideStrap outer window shape.
    /// Shrinking `window_rect` by `1.0` when windowed keeps `epaint`'s `1.0px` outside stroke
    /// (`[0.0..1.0]` and `[W-1.0..W]`) completely inside the viewport on all four straight edges
    /// as well as all four rounded corners.
    #[allow(dead_code)]
    pub fn build_window_outer_shape(window_rect: egui::Rect, is_maximized: bool) -> egui::Shape {
        if is_maximized {
            egui::Frame::none()
                .fill(Self::WINDOW_BG_FILL)
                .rounding(Rounding::ZERO)
                .paint(window_rect)
        } else {
            let inset_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET);
            egui::Frame::none()
                .fill(Self::WINDOW_BG_FILL)
                .stroke(Stroke::new(1.0_f32, Self::WINDOW_BORDER_COLOR))
                .rounding(Rounding::same(Self::WINDOW_ROUNDING))
                .paint(inset_rect)
        }
    }

    #[allow(dead_code)]
    pub fn paint_window_outer_frame(ctx: &egui::Context, is_maximized: bool) {
        Self::paint_window_outer_frame_themed(
            ctx,
            is_maximized,
            crate::config::UiTheme::OxideMidnight,
            false,
            0.0,
        );
    }

    /// Canonical theme-harmonized card container frame.
    pub fn card_frame(palette: &crate::ui::themes::ThemePalette) -> egui::Frame {
        egui::Frame::none()
            .fill(palette.card_bg)
            .stroke(Stroke::new(1.0_f32, palette.card_border))
            .rounding(Rounding::same(8.0))
            .inner_margin(egui::Margin::same(10.0))
    }

    /// Canonical theme-harmonized segmented sub-tab bar frame.
    pub fn subtab_bar_frame(palette: &crate::ui::themes::ThemePalette) -> egui::Frame {
        egui::Frame::none()
            .fill(palette.card_bg)
            .stroke(Stroke::new(1.0_f32, palette.card_border))
            .rounding(Rounding::same(7.0))
            .inner_margin(egui::Margin::symmetric(8.0, 5.0))
    }

    /// Canonical theme-harmonized inset frame for code, preview, and search containers.
    pub fn inset_frame(palette: &crate::ui::themes::ThemePalette) -> egui::Frame {
        egui::Frame::none()
            .fill(palette.window_bg)
            .stroke(Stroke::new(1.0_f32, palette.card_border))
            .rounding(Rounding::same(6.0))
            .inner_margin(egui::Margin::same(8.0))
    }

    pub fn paint_window_outer_frame_themed(
        ctx: &egui::Context,
        is_maximized: bool,
        theme: crate::config::UiTheme,
        ambient_effects: bool,
        time_secs: f64,
    ) {
        Self::paint_window_outer_frame_themed_with_seed(
            ctx,
            is_maximized,
            theme,
            ambient_effects,
            time_secs,
            0,
        );
    }

    pub fn paint_window_outer_frame_themed_with_seed(
        ctx: &egui::Context,
        is_maximized: bool,
        theme: crate::config::UiTheme,
        ambient_effects: bool,
        time_secs: f64,
        session_seed_xor: u64,
    ) {
        let window_rect = ctx.screen_rect();
        if window_rect.width() <= 2.0 || window_rect.height() <= 2.0 {
            return;
        }
        let palette = crate::ui::themes::ThemePalette::for_theme(theme);
        let seed = crate::ui::themes::default_seed_for_theme(theme) ^ session_seed_xor;
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        if is_maximized {
            bg_painter.rect_filled(window_rect, Rounding::ZERO, palette.window_bg);
            if ambient_effects {
                crate::ui::themes::paint_theme_backdrop_with_seed(
                    &bg_painter,
                    window_rect,
                    Rounding::ZERO,
                    theme,
                    crate::ui::themes::BackdropMode::WindowAmbient,
                    time_secs,
                    seed,
                );
            }
        } else {
            let inset_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET);
            let rounding = Rounding::same(Self::WINDOW_ROUNDING);
            bg_painter.rect_filled(inset_rect, rounding, palette.window_bg);
            if ambient_effects {
                let inner_rect = inset_rect.shrink(0.5);
                let inner_rounding = Rounding::same((Self::WINDOW_ROUNDING - 0.5).max(0.0));
                crate::ui::themes::paint_theme_backdrop_with_seed(
                    &bg_painter,
                    inner_rect,
                    inner_rounding,
                    theme,
                    crate::ui::themes::BackdropMode::WindowAmbient,
                    time_secs,
                    seed,
                );
            }
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("oxide_window_outer_border"),
            ))
            .rect_stroke(
                inset_rect,
                rounding,
                Stroke::new(1.0_f32, palette.window_border),
            );
        }
    }

    /// Paints the window outer frame for a custom user theme (including rounded-clipped
    /// background image/GIF and deterministic effects). Returns `true` if animation repaints are needed.
    #[allow(dead_code)]
    pub fn paint_window_outer_frame_custom(
        ctx: &egui::Context,
        is_maximized: bool,
        custom: &crate::config::CustomTheme,
        ambient_effects: bool,
        time_secs: f64,
    ) -> bool {
        Self::paint_window_outer_frame_custom_with_seed(
            ctx,
            is_maximized,
            custom,
            ambient_effects,
            time_secs,
            0,
        )
    }

    /// Paints the window outer frame for a custom user theme with a session-level seed XOR.
    /// Returns `true` if animation repaints are needed.
    pub fn paint_window_outer_frame_custom_with_seed(
        ctx: &egui::Context,
        is_maximized: bool,
        custom: &crate::config::CustomTheme,
        ambient_effects: bool,
        time_secs: f64,
        session_seed_xor: u64,
    ) -> bool {
        let window_rect = ctx.screen_rect();
        if window_rect.width() <= 2.0 || window_rect.height() <= 2.0 {
            return false;
        }
        let palette = crate::ui::themes::ThemePalette::from_custom(custom);
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        if is_maximized {
            bg_painter.rect_filled(window_rect, Rounding::ZERO, palette.window_bg);
            crate::ui::themes::paint_custom_theme_backdrop_with_seed(
                ctx,
                &bg_painter,
                window_rect,
                Rounding::ZERO,
                custom,
                ambient_effects,
                crate::ui::themes::BackdropMode::WindowAmbient,
                time_secs,
                session_seed_xor,
            )
        } else {
            let inset_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET);
            let rounding = Rounding::same(Self::WINDOW_ROUNDING);
            bg_painter.rect_filled(inset_rect, rounding, palette.window_bg);
            let inner_rect = inset_rect.shrink(0.5);
            let inner_rounding = Rounding::same((Self::WINDOW_ROUNDING - 0.5).max(0.0));
            let animated = crate::ui::themes::paint_custom_theme_backdrop_with_seed(
                ctx,
                &bg_painter,
                inner_rect,
                inner_rounding,
                custom,
                ambient_effects,
                crate::ui::themes::BackdropMode::WindowAmbient,
                time_secs,
                session_seed_xor,
            );
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("oxide_window_outer_border"),
            ))
            .rect_stroke(
                inset_rect,
                rounding,
                Stroke::new(1.0_f32, palette.window_border),
            );
            animated
        }
    }

    /// Unified window frame painter honoring either the active custom theme or built-in `ui_theme`,
    /// varying procedural backdrop layout via `session_seed_xor`.
    /// Returns `true` when animation repaints (procedural effects or animated GIF) are active.
    pub fn paint_window_outer_frame_for_config_with_seed(
        ctx: &egui::Context,
        is_maximized: bool,
        config: &crate::config::AppConfig,
        time_secs: f64,
        session_seed_xor: u64,
    ) -> bool {
        let animated = if let Some(custom) = config.active_custom_theme() {
            Self::paint_window_outer_frame_custom_with_seed(
                ctx,
                is_maximized,
                custom,
                config.theme_ambient_effects,
                time_secs,
                session_seed_xor,
            )
        } else {
            Self::paint_window_outer_frame_themed_with_seed(
                ctx,
                is_maximized,
                config.ui_theme,
                config.theme_ambient_effects,
                time_secs,
                session_seed_xor,
            );
            config.theme_ambient_effects
                && crate::ui::themes::ThemePalette::is_animated(config.ui_theme)
        };

        if config.subtle_bg_pattern {
            let window_rect = ctx.screen_rect();
            if window_rect.width() > 2.0 && window_rect.height() > 2.0 {
                let palette = crate::ui::themes::ThemePalette::for_config(config);
                let bg_painter = ctx.layer_painter(egui::LayerId::background());
                let (pat_rect, pat_rounding) = if is_maximized {
                    (window_rect, Rounding::ZERO)
                } else {
                    let inner_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET + 0.5);
                    let inner_rounding =
                        Rounding::same((Self::WINDOW_ROUNDING - 0.5).max(0.0));
                    (inner_rect, inner_rounding)
                };
                paint_subtle_micro_pattern(ctx, &bg_painter, pat_rect, pat_rounding, &palette);
            }
        }

        animated
    }

    /// Unified window frame painter honoring either the active custom theme or built-in `ui_theme`.
    /// Returns `true` when animation repaints (procedural effects or animated GIF) are active.
    pub fn paint_window_outer_frame_for_config(
        ctx: &egui::Context,
        is_maximized: bool,
        config: &crate::config::AppConfig,
        time_secs: f64,
    ) -> bool {
        Self::paint_window_outer_frame_for_config_with_seed(ctx, is_maximized, config, time_secs, 0)
    }

    /// Returns the monotonically increasing font generation counter incremented on every
    /// `StyleManager` font atlas update so galley caches know when to re-bake UVs.
    pub fn current_font_epoch() -> u64 {
        current_font_epoch()
    }

    fn context_font_state(ctx: &egui::Context) -> ContextFontState {
        ctx.data(|d| d.get_temp::<ContextFontState>(egui::Id::new(CONTEXT_FONT_STATE_ID)))
            .unwrap_or_default()
    }

    fn set_context_fonts(
        ctx: &egui::Context,
        fonts: egui::FontDefinitions,
        preview_loaded: bool,
        loaded_font_mask: u16,
        ad_hoc_font_mask: u16,
        all_unicode_loaded: bool,
        last_font_lang: Option<crate::ui::i18n::AppLanguage>,
    ) {
        ctx.set_fonts(fonts);
        ctx.data_mut(|d| {
            let id = egui::Id::new(CONTEXT_FONT_STATE_ID);
            let prev_rebuilds = d
                .get_temp::<ContextFontState>(id)
                .map_or(0, |s| s.rebuilds);
            d.insert_temp(
                id,
                ContextFontState {
                    preview_fonts_loaded: preview_loaded,
                    unicode_fonts_loaded: loaded_font_mask != 0,
                    all_unicode_loaded,
                    loaded_font_mask,
                    ad_hoc_font_mask,
                    last_font_lang,
                    rebuilds: prev_rebuilds.saturating_add(1),
                },
            );
        });
        FONT_EPOCH.fetch_add(1, Ordering::SeqCst);
    }

    /// No-op: Windows emoji/symbol fallback fonts are lazily memory-mapped on first non-ASCII text
    /// instead of eagerly reading ~14.7 MB into private heap at boot.
    #[allow(dead_code)]
    pub fn prewarm_system_fonts() {}

    #[allow(dead_code)]
    fn build_fonts_internal(
        include_preview_fonts: bool,
        include_unicode_fonts: bool,
        active_lang: Option<crate::ui::i18n::AppLanguage>,
        config: Option<&crate::config::AppConfig>,
    ) -> egui::FontDefinitions {
        let mask = if include_unicode_fonts {
            FONT_BITS_ALL_UNICODE
        } else {
            0
        };
        Self::build_fonts_with_mask(include_preview_fonts, mask, active_lang, config)
    }

    fn build_fonts_with_mask(
        include_preview_fonts: bool,
        font_mask: u16,
        active_lang: Option<crate::ui::i18n::AppLanguage>,
        config: Option<&crate::config::AppConfig>,
    ) -> egui::FontDefinitions {
        let mut fonts = egui::FontDefinitions::default();

        fonts.font_data.insert(
            "NotoSans".to_owned(),
            egui::FontData::from_static(include_bytes!("../assets/NotoSans-Regular.ttf")),
        );

        if include_preview_fonts {
            fonts.font_data.insert(
                "BuilderSans".to_owned(),
                egui::FontData::from_static(include_bytes!("../assets/BuilderSans-Regular.otf")),
            );
            fonts.font_data.insert(
                "Minecraft".to_owned(),
                egui::FontData::from_static(include_bytes!("../assets/Minecraft.otf")),
            );
        }

        let mut unicode_fallback_names: Vec<&'static str> = Vec::new();
        if font_mask != 0 {
            for name in unicode_fallback_priority_for_language(active_lang) {
                if (font_mask & font_name_to_bit(name)) == 0 {
                    continue;
                }
                if let Some(data) = load_calibrated_unicode_font_data(name) {
                    fonts.font_data.insert(name.to_owned(), data);
                    unicode_fallback_names.push(name);
                }
            }
        }

        // Proportional: NotoSans -> calibrated Windows UI fallbacks -> builtin Ubuntu-Light/emoji fallbacks
        let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
        proportional.insert(0, "NotoSans".to_owned());
        insert_unicode_fallbacks(proportional, &unicode_fallback_names, 1);

        // Monospace: Hack -> calibrated Windows UI fallbacks -> builtin fallbacks (prevents CJK/i18n tofu)
        let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
        let mono_insert = usize::from(!monospace.is_empty());
        insert_unicode_fallbacks(monospace, &unicode_fallback_names, mono_insert);

        // TitleFont: Ubuntu-Light -> NotoSans -> calibrated Windows UI fallbacks -> builtin emoji fallbacks
        let mut title_family = vec!["Ubuntu-Light".to_owned(), "NotoSans".to_owned()];
        insert_unicode_fallbacks(&mut title_family, &unicode_fallback_names, 2);
        let title_tail = title_family.len();
        insert_unicode_fallbacks(
            &mut title_family,
            &["NotoEmoji-Regular", "emoji-icon-font"],
            title_tail,
        );
        fonts
            .families
            .insert(FontFamily::Name("TitleFont".into()), title_family);

        if include_preview_fonts {
            let mut preview_family = match config.map(|c| &c.font_theme) {
                Some(crate::config::FontTheme::Minecraft) => {
                    vec!["Minecraft".to_owned(), "NotoSans".to_owned()]
                }
                Some(crate::config::FontTheme::Default) | None => {
                    vec!["BuilderSans".to_owned(), "NotoSans".to_owned()]
                }
                Some(_) => {
                    let custom_bytes = config
                        .and_then(crate::mods::asset_manager::AssetModManager::resolve_font_source)
                        .and_then(|p| {
                            let meta = std::fs::metadata(&p).ok()?;
                            if !meta.is_file()
                                || meta.len() < 12
                                || meta.len() > MAX_FONT_FILE_BYTES as u64
                            {
                                return None;
                            }
                            let bytes = std::fs::read(&p).ok()?;
                            if is_valid_sfnt_or_ttc_font(&bytes, 0) {
                                Some(bytes)
                            } else {
                                None
                            }
                        });
                    if let Some(bytes) = custom_bytes {
                        fonts.font_data.insert(
                            Self::PREVIEW_FONT_NAME.to_owned(),
                            egui::FontData::from_owned(bytes),
                        );
                        vec![Self::PREVIEW_FONT_NAME.to_owned(), "NotoSans".to_owned()]
                    } else {
                        vec!["BuilderSans".to_owned(), "NotoSans".to_owned()]
                    }
                }
            };
            insert_unicode_fallbacks(&mut preview_family, &unicode_fallback_names, 2);
            let preview_tail = preview_family.len();
            insert_unicode_fallbacks(
                &mut preview_family,
                &["Ubuntu-Light", "NotoEmoji-Regular", "emoji-icon-font"],
                preview_tail,
            );
            fonts
                .families
                .insert(FontFamily::Name(Self::PREVIEW_FONT_NAME.into()), preview_family);
        } else {
            let mut fallback_preview = vec!["NotoSans".to_owned()];
            insert_unicode_fallbacks(&mut fallback_preview, &unicode_fallback_names, 1);
            let fallback_tail = fallback_preview.len();
            insert_unicode_fallbacks(
                &mut fallback_preview,
                &["Ubuntu-Light", "NotoEmoji-Regular", "emoji-icon-font"],
                fallback_tail,
            );
            fonts
                .families
                .insert(FontFamily::Name(Self::PREVIEW_FONT_NAME.into()), fallback_preview);
        }

        fonts
    }

    fn rebuild_fonts_with_mask(
        ctx: &egui::Context,
        state: ContextFontState,
        font_mask: u16,
        ad_hoc_font_mask: u16,
        all_unicode_loaded: bool,
        lang: Option<crate::ui::i18n::AppLanguage>,
    ) {
        let saved_cfg = if state.preview_fonts_loaded {
            ctx.data(|d| {
                d.get_temp::<PreviewFontSnapshot>(egui::Id::new(CONTEXT_PREVIEW_FONT_ID))
            })
            .map(|snap| snap.to_minimal_config())
        } else {
            None
        };
        let fonts = Self::build_fonts_with_mask(
            state.preview_fonts_loaded,
            font_mask,
            lang,
            saved_cfg.as_ref(),
        );
        Self::set_context_fonts(
            ctx,
            fonts,
            state.preview_fonts_loaded,
            font_mask,
            ad_hoc_font_mask,
            all_unicode_loaded,
            lang,
        );
    }

    /// Minimal ASCII font setup: loads NotoSans + default fonts while skipping preview fonts
    /// (BuilderSans/Minecraft/custom) and Windows emoji/symbol system fonts.
    pub fn setup_minimal_ascii_fonts(ctx: &egui::Context) {
        let fonts = Self::build_fonts_with_mask(false, 0, None, None);
        Self::set_context_fonts(ctx, fonts, false, 0, 0, false, None);
    }

    /// Lightweight lazy boot font setup: defers preview fonts and memory-mapped Windows
    /// emoji/symbol fonts until the Fonts preview sub-tab or non-ASCII text requires them.
    pub fn setup_fonts_lazy_boot(ctx: &egui::Context, _config: &crate::config::AppConfig) {
        Self::setup_minimal_ascii_fonts(ctx);
    }

    /// Lazily maps and attaches ONLY the minimal Windows script font(s) needed by `lang`,
    /// keeping unused CJK/Indic/Thai fonts unmapped while dynamically reordering CJK priority
    /// when switching between SC, TC, JP, and KR.
    pub fn ensure_fonts_for_language(ctx: &egui::Context, lang: crate::ui::i18n::AppLanguage) {
        let state = Self::context_font_state(ctx);
        let priority_changed = unicode_fallback_priority_for_language(state.last_font_lang)
            != unicode_fallback_priority_for_language(Some(lang));
        if !lang.needs_unicode_fonts() {
            if state.unicode_fonts_loaded {
                let target_mask = if state.all_unicode_loaded {
                    FONT_BITS_ALL_UNICODE
                } else {
                    state.ad_hoc_font_mask
                };
                if priority_changed || state.loaded_font_mask != target_mask {
                    Self::rebuild_fonts_with_mask(
                        ctx,
                        state,
                        target_mask,
                        state.ad_hoc_font_mask,
                        state.all_unicode_loaded,
                        Some(lang),
                    );
                }
            }
            return;
        }
        let target_mask = if state.all_unicode_loaded {
            FONT_BITS_ALL_UNICODE
        } else {
            state.ad_hoc_font_mask | font_mask_for_names(fonts_needed_for_language(Some(lang)))
        };
        let needs_rebuild =
            !state.unicode_fonts_loaded || state.loaded_font_mask != target_mask || priority_changed;
        if needs_rebuild {
            Self::rebuild_fonts_with_mask(
                ctx,
                state,
                target_mask,
                state.ad_hoc_font_mask,
                state.all_unicode_loaded,
                Some(lang),
            );
        }
    }

    /// Eagerly attaches all 9 calibrated Windows Unicode script fallback fonts using `active_lang`'s
    /// preferred CJK priority so multi-script pickers (such as the Language ComboBox when opened)
    /// display every native language name immediately with zero tofu glyphs.
    pub fn ensure_all_unicode_fonts_loaded(
        ctx: &egui::Context,
        active_lang: crate::ui::i18n::AppLanguage,
    ) {
        let state = Self::context_font_state(ctx);
        let needs_rebuild = !state.all_unicode_loaded
            || state.loaded_font_mask != FONT_BITS_ALL_UNICODE
            || unicode_fallback_priority_for_language(state.last_font_lang)
                != unicode_fallback_priority_for_language(Some(active_lang));
        if needs_rebuild {
            Self::rebuild_fonts_with_mask(
                ctx,
                state,
                FONT_BITS_ALL_UNICODE,
                state.ad_hoc_font_mask,
                true,
                Some(active_lang),
            );
        }
    }

    /// Lazily maps and attaches ONLY the script-specific Windows fallback font(s) required by
    /// non-ASCII codepoints actually present in `text`, preserving preview font configuration.
    pub fn ensure_unicode_fonts_if_needed(ctx: &egui::Context, text: &str) {
        if text.is_ascii() {
            return;
        }
        let state = Self::context_font_state(ctx);
        if state.all_unicode_loaded {
            return;
        }
        let needed_mask = script_font_mask_for_text(text, state.last_font_lang);
        if needed_mask == 0 || (state.loaded_font_mask & needed_mask) == needed_mask {
            return;
        }
        let new_ad_hoc = state.ad_hoc_font_mask | needed_mask;
        let new_mask = state.loaded_font_mask | needed_mask;
        Self::rebuild_fonts_with_mask(
            ctx,
            state,
            new_mask,
            new_ad_hoc,
            false,
            state.last_font_lang,
        );
    }

    /// Lazily loads preview fonts (`BuilderSans`, `Minecraft`, or custom font theme) on `ctx`
    /// while preserving whether Unicode fallback fonts and language priority are already active.
    pub fn ensure_preview_fonts_loaded(ctx: &egui::Context, config: &crate::config::AppConfig) {
        let state = Self::context_font_state(ctx);
        if state.preview_fonts_loaded {
            return;
        }
        let snap = PreviewFontSnapshot::from_config(config);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(CONTEXT_PREVIEW_FONT_ID), snap);
        });
        let fonts = Self::build_fonts_with_mask(
            true,
            state.loaded_font_mask,
            state.last_font_lang,
            Some(config),
        );
        Self::set_context_fonts(
            ctx,
            fonts,
            true,
            state.loaded_font_mask,
            state.ad_hoc_font_mask,
            state.all_unicode_loaded,
            state.last_font_lang,
        );
    }

    #[allow(dead_code)]
    pub fn setup_fonts(ctx: &egui::Context) {
        let fonts = Self::build_fonts_with_mask(true, FONT_BITS_ALL_UNICODE, None, None);
        Self::set_context_fonts(ctx, fonts, true, FONT_BITS_ALL_UNICODE, 0, true, None);
    }

    /// Single-pass font setup including the configured preview font theme (avoids double Frame 1 font rebuild).
    #[allow(dead_code)]
    pub fn setup_fonts_for_config(ctx: &egui::Context, config: &crate::config::AppConfig) {
        let snap = PreviewFontSnapshot::from_config(config);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(CONTEXT_PREVIEW_FONT_ID), snap);
        });
        let lang = Some(crate::ui::i18n::effective_language(config));
        let fonts =
            Self::build_fonts_with_mask(true, FONT_BITS_ALL_UNICODE, lang, Some(config));
        Self::set_context_fonts(ctx, fonts, true, FONT_BITS_ALL_UNICODE, 0, true, lang);
    }

    /// Lightweight font setup for fast-boot splash & overlay HUD windows (skips preview fonts
    /// and eager system emoji/symbol fonts).
    pub fn setup_splash_fonts(ctx: &egui::Context) {
        Self::setup_minimal_ascii_fonts(ctx);
    }

    pub fn apply_preview_font(ctx: &egui::Context, config: &crate::config::AppConfig) {
        let state = Self::context_font_state(ctx);
        let snap = PreviewFontSnapshot::from_config(config);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(CONTEXT_PREVIEW_FONT_ID), snap);
        });
        let fonts = Self::build_fonts_with_mask(
            true,
            state.loaded_font_mask,
            state.last_font_lang,
            Some(config),
        );
        Self::set_context_fonts(
            ctx,
            fonts,
            true,
            state.loaded_font_mask,
            state.ad_hoc_font_mask,
            state.all_unicode_loaded,
            state.last_font_lang,
        );
    }

    pub fn preview_font(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(Self::PREVIEW_FONT_NAME.into()))
    }

    #[allow(dead_code)]
    pub fn apply_theme(ctx: &egui::Context) {
        Self::apply_theme_variant(ctx, crate::config::UiTheme::OxideMidnight);
    }

    pub fn apply_palette(ctx: &egui::Context, p: crate::ui::themes::ThemePalette) {
        let mut visuals = Visuals::dark();

        // Translucent dark-glass palette (compatible with Windows 7 - Windows 11)
        visuals.override_text_color = Some(p.text_primary);
        visuals.panel_fill = p.window_bg;
        visuals.window_fill = p.window_bg;
        visuals.window_stroke = Stroke::new(1.0_f32, p.window_border);
        visuals.faint_bg_color = p.card_bg;
        visuals.extreme_bg_color = p.input_bg;
        visuals.hyperlink_color = p.accent_primary;

        // Window and dialog rounding for consistent aesthetic curves
        visuals.window_rounding = Rounding::same(10.0);
        visuals.menu_rounding = Rounding::same(8.0);

        // Rounded corners for modern aesthetics (including ComboBox/menu `open` state so clicking
        // dropdown buttons never reverts to egui's default sharp gray open widget style)
        visuals.widgets.noninteractive.rounding = Rounding::same(6.0);
        visuals.widgets.inactive.rounding = Rounding::same(6.0);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);
        visuals.widgets.active.rounding = Rounding::same(6.0);
        visuals.widgets.open.rounding = Rounding::same(6.0);

        // Group cards, separators, and muted labels harmonize with the active theme
        visuals.widgets.noninteractive.bg_fill = p.card_bg;
        visuals.widgets.noninteractive.weak_bg_fill = p.card_bg;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_muted);

        // Refined button and interactive widget styling (zero expansion wobble across states)
        visuals.widgets.inactive.bg_fill = p.button_fill;
        visuals.widgets.inactive.weak_bg_fill = p.button_fill;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.button_stroke);
        visuals.widgets.inactive.expansion = 0.0;

        visuals.widgets.hovered.bg_fill = p.button_hover_fill;
        visuals.widgets.hovered.weak_bg_fill = p.button_hover_fill;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.button_hover_stroke);
        visuals.widgets.hovered.expansion = 0.0;

        visuals.widgets.active.bg_fill = p.button_active_fill;
        visuals.widgets.active.weak_bg_fill = p.button_active_fill;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.button_active_stroke);
        visuals.widgets.active.expansion = 0.0;

        visuals.widgets.open.bg_fill = p.button_fill;
        visuals.widgets.open.weak_bg_fill = p.button_fill;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.button_stroke);
        visuals.widgets.open.fg_stroke = visuals.widgets.inactive.fg_stroke;
        visuals.widgets.open.expansion = 0.0;

        // Accents, tabs, sliders & checkboxes
        visuals.selection.bg_fill = p.selection_fill;
        visuals.selection.stroke = Stroke::new(1.0_f32, p.selection_stroke);

        ctx.set_visuals(visuals);
        ctx.style_mut(|style| {
            // Keep static labels/headings/weak descriptions inert (Sense::hover) so dragging
            // anywhere across text, headings, cards, or empty space moves the window cleanly,
            // while TextEdit boxes and explicit Sense::click() copy labels remain interactive.
            style.interaction.selectable_labels = false;
        });
    }

    pub fn apply_theme_variant(ctx: &egui::Context, theme: crate::config::UiTheme) {
        Self::apply_palette(ctx, crate::ui::themes::ThemePalette::for_theme(theme));
    }

    pub fn apply_theme_for_config(ctx: &egui::Context, config: &crate::config::AppConfig) {
        Self::apply_palette(ctx, crate::ui::themes::ThemePalette::for_config(config));
    }

    pub fn apply_ui_scale_and_density(
        ctx: &egui::Context,
        ui_scale: f32,
        compact_density: bool,
    ) {
        let scale = crate::config::sanitize_ui_scale(ui_scale);
        ctx.set_zoom_factor(scale);
        ctx.style_mut(|style| {
            let mut base = egui::style::Spacing::default();
            // Symmetrical horizontal and vertical spacing across wrapped button grids and panels
            base.item_spacing = egui::vec2(8.0, 8.0);
            if compact_density {
                let mut compact = base.clone();
                compact.item_spacing = egui::vec2(5.5, 5.5);
                compact.button_padding = egui::vec2(
                    (base.button_padding.x * 0.75).max(2.5),
                    (base.button_padding.y * 0.50).max(0.5),
                );
                compact.window_margin = egui::Margin::same(4.0);
                compact.indent = (base.indent * 0.80).max(12.0);
                style.spacing = compact;
            } else {
                style.spacing = base;
            }
            style.interaction.selectable_labels = false;
        });
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("oxidestrap_applied_scale_density"),
                (scale.to_bits(), compact_density),
            );
        });
    }

    pub fn is_ui_scale_and_density_applied(
        ctx: &egui::Context,
        ui_scale: f32,
        compact_density: bool,
    ) -> bool {
        let scale = crate::config::sanitize_ui_scale(ui_scale);
        ctx.data(|d| {
            d.get_temp::<(u32, bool)>(egui::Id::new("oxidestrap_applied_scale_density"))
                == Some((scale.to_bits(), compact_density))
        })
    }

    pub fn title_font(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name("TitleFont".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, FontTheme};

    #[test]
    fn test_style_manager_font_setup_and_preview_switching() {
        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);

        let mut config = AppConfig::default();
        config.font_theme = FontTheme::Default;
        StyleManager::apply_preview_font(&ctx, &config);

        config.font_theme = FontTheme::ComicSans;
        StyleManager::apply_preview_font(&ctx, &config);

        config.font_theme = FontTheme::Verdana;
        StyleManager::apply_preview_font(&ctx, &config);

        config.font_theme = FontTheme::Custom;
        config.custom_font_path = Some("nonexistent_font.ttf".to_string());
        StyleManager::apply_preview_font(&ctx, &config);

        let preview_fid = StyleManager::preview_font(13.5);
        assert_eq!(preview_fid.size, 13.5);
        assert_eq!(preview_fid.family, FontFamily::Name(StyleManager::PREVIEW_FONT_NAME.into()));
    }

    #[test]
    fn test_style_manager_emoji_font_fallback_loads_cleanly() {
        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);

        let sample = "Game \u{1F525} Title \u{2694}\u{FE0F} v2";
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                let galley = fonts.layout_no_wrap(
                    sample.to_string(),
                    FontId::proportional(14.0),
                    Color32::WHITE,
                );
                assert!(!galley.rows.is_empty());
            });
        });

        // If Windows emoji font exists on host, ensure it loads and caches cleanly
        if std::path::Path::new(r"C:\Windows\Fonts\seguiemj.ttf").is_file() {
            assert!(cached_emoji_font_bytes().is_some());
        }
    }

    #[test]
    fn test_window_outer_shape_border_never_clips_viewport_edges() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(780.0, 580.0));
        let windowed_shape = StyleManager::build_window_outer_shape(screen, false);
        let bounds = windowed_shape.visual_bounding_rect();
        assert!(
            bounds.min.x >= 0.0 && bounds.min.y >= 0.0,
            "Top/left border stroke clipped outside viewport: {:?}",
            bounds
        );
        assert!(
            bounds.max.x <= 780.0 && bounds.max.y <= 580.0,
            "Bottom/right border stroke clipped outside viewport: {:?}",
            bounds
        );
        assert!((bounds.min.x - 0.0).abs() < 1e-4);
        assert!((bounds.max.x - 780.0).abs() < 1e-4);
        assert!((bounds.min.y - 0.0).abs() < 1e-4);
        assert!((bounds.max.y - 580.0).abs() < 1e-4);

        let maximized_shape = StyleManager::build_window_outer_shape(screen, true);
        assert_eq!(maximized_shape.visual_bounding_rect(), screen);
    }

    #[test]
    fn test_apply_theme_variant_preserves_window_drag_and_sets_distinct_visuals() {
        let ctx = egui::Context::default();
        for &theme in crate::config::UiTheme::all() {
            StyleManager::apply_theme_variant(&ctx, theme);
            let p = crate::ui::themes::ThemePalette::for_theme(theme);
            let selectable = ctx.style().interaction.selectable_labels;
            assert!(
                !selectable,
                "Theme {:?} must keep selectable_labels=false for window-wide dragging",
                theme
            );
            assert_eq!(ctx.style().visuals.panel_fill, p.window_bg);
            assert_eq!(ctx.style().visuals.selection.bg_fill, p.selection_fill);
            assert_eq!(ctx.style().visuals.hyperlink_color, p.accent_primary);
        }
    }

    #[test]
    fn test_apply_ui_scale_and_density_preserves_visuals_and_avoids_compounding() {
        let ctx = egui::Context::default();
        StyleManager::apply_theme_variant(&ctx, crate::config::UiTheme::JapaneseSakura);
        let expected_panel_fill = ctx.style().visuals.panel_fill;

        StyleManager::apply_ui_scale_and_density(&ctx, 1.0, false);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let normal_spacing = ctx.style().spacing.clone();
        assert!((ctx.zoom_factor() - 1.0).abs() < 1e-5);
        assert!(!ctx.style().interaction.selectable_labels);

        StyleManager::apply_ui_scale_and_density(&ctx, 1.25, true);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let compact_1 = ctx.style().spacing.clone();
        assert!((ctx.zoom_factor() - 1.25).abs() < 1e-5);
        assert!(compact_1.item_spacing.y < normal_spacing.item_spacing.y);
        assert!(compact_1.button_padding.y <= normal_spacing.button_padding.y);
        assert_eq!(ctx.style().visuals.panel_fill, expected_panel_fill);
        assert!(!ctx.style().interaction.selectable_labels);

        // Toggling normal -> compact again must yield identical spacing without compounding
        StyleManager::apply_ui_scale_and_density(&ctx, 0.90, false);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        assert!((ctx.zoom_factor() - 0.90).abs() < 1e-5);
        assert_eq!(ctx.style().spacing.item_spacing, normal_spacing.item_spacing);

        StyleManager::apply_ui_scale_and_density(&ctx, 1.15, true);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let compact_2 = ctx.style().spacing.clone();
        assert!((ctx.zoom_factor() - 1.15).abs() < 1e-5);
        assert_eq!(compact_2.item_spacing, compact_1.item_spacing);
        assert_eq!(compact_2.button_padding, compact_1.button_padding);
    }

    #[test]
    fn test_lazy_minimal_ascii_fonts_unicode_upgrade_and_font_epoch() {
        let ctx = egui::Context::default();
        let cfg = AppConfig::default();

        let e0 = current_font_epoch();
        StyleManager::setup_minimal_ascii_fonts(&ctx);
        let e1 = StyleManager::current_font_epoch();
        assert!(e1 > e0, "setup_minimal_ascii_fonts must increment FONT_EPOCH");
        let s1 = StyleManager::context_font_state(&ctx);
        assert!(!s1.unicode_fonts_loaded);
        assert!(!s1.preview_fonts_loaded);
        assert_eq!(s1.rebuilds, 1);

        // Pure ASCII text must be a zero-cost no-op (no font rebuild on this context)
        StyleManager::ensure_unicode_fonts_if_needed(&ctx, "OxideStrap FastFlags 240 FPS");
        let s1_after = StyleManager::context_font_state(&ctx);
        assert!(!s1_after.unicode_fonts_loaded);
        assert_eq!(s1_after.rebuilds, 1);

        // Non-ASCII text lazily attaches memory-mapped emoji/symbol fonts once
        StyleManager::ensure_unicode_fonts_if_needed(&ctx, "Roblox \u{1F525} Experience");
        let e2 = StyleManager::current_font_epoch();
        assert!(e2 > e1, "Non-ASCII text must trigger lazy unicode font attachment");
        let s2 = StyleManager::context_font_state(&ctx);
        assert!(s2.unicode_fonts_loaded);
        assert!(!s2.preview_fonts_loaded);
        assert_eq!(s2.rebuilds, 2);

        // Second non-ASCII call on same context is a no-op
        StyleManager::ensure_unicode_fonts_if_needed(&ctx, "Another \u{2694}\u{FE0F}");
        assert_eq!(StyleManager::context_font_state(&ctx).rebuilds, 2);

        // Lazy preview font load bumps epoch once and preserves unicode flag
        StyleManager::ensure_preview_fonts_loaded(&ctx, &cfg);
        let e3 = StyleManager::current_font_epoch();
        assert!(e3 > e2);
        let s3 = StyleManager::context_font_state(&ctx);
        assert!(s3.preview_fonts_loaded);
        assert!(s3.unicode_fonts_loaded);
        assert_eq!(s3.rebuilds, 3);

        StyleManager::ensure_preview_fonts_loaded(&ctx, &cfg);
        assert_eq!(StyleManager::context_font_state(&ctx).rebuilds, 3);

        // apply_preview_font always increments FONT_EPOCH
        let mut cfg_mc = AppConfig::default();
        cfg_mc.font_theme = FontTheme::Minecraft;
        StyleManager::apply_preview_font(&ctx, &cfg_mc);
        let e4 = StyleManager::current_font_epoch();
        assert!(e4 > e3, "apply_preview_font must increment FONT_EPOCH");
        assert_eq!(StyleManager::context_font_state(&ctx).rebuilds, 4);

        // Layout renders cleanly across both ASCII and emoji after lazy upgrades
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                let g = fonts.layout_no_wrap(
                    "Ready \u{1F525}".to_string(),
                    FontId::proportional(13.0),
                    Color32::WHITE,
                );
                assert!(!g.rows.is_empty());
            });
        });
    }

    #[test]
    fn test_ttc_face_index_detection_and_system_ui_faces() {
        // Synthetic valid 2-face TrueType Collection header ("ttcf" + v1.0 + numFonts=2 + 2 offsets)
        let mut ttc2 = Vec::new();
        ttc2.extend_from_slice(b"ttcf");
        ttc2.extend_from_slice(&1u16.to_be_bytes());
        ttc2.extend_from_slice(&0u16.to_be_bytes());
        ttc2.extend_from_slice(&2u32.to_be_bytes());
        ttc2.extend_from_slice(&20u32.to_be_bytes());
        ttc2.extend_from_slice(&64u32.to_be_bytes());
        assert_eq!(ttc_face_count(&ttc2), 2);
        assert_eq!(resolve_font_face_index(&ttc2, 1), 1);
        assert_eq!(resolve_font_face_index(&ttc2, 2), 0);

        // Synthetic 1-face TTC falls back safely to index 0
        let mut ttc1 = Vec::new();
        ttc1.extend_from_slice(b"ttcf");
        ttc1.extend_from_slice(&1u16.to_be_bytes());
        ttc1.extend_from_slice(&0u16.to_be_bytes());
        ttc1.extend_from_slice(&1u32.to_be_bytes());
        ttc1.extend_from_slice(&16u32.to_be_bytes());
        assert_eq!(ttc_face_count(&ttc1), 1);
        assert_eq!(resolve_font_face_index(&ttc1, 1), 0);

        // Standard single-face TTF header and truncated buffers fall back safely to index 0
        let ttf_hdr = [0x00, 0x01, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x03, 0x00, 0x20];
        assert_eq!(ttc_face_count(&ttf_hdr), 1);
        assert_eq!(resolve_font_face_index(&ttf_hdr, 1), 0);
        assert_eq!(resolve_font_face_index(b"ttcf\x00\x01\x00\x00\x00\x00\x00\x02", 1), 0);

        // Verify real Windows CJK TTC UI faces resolve to index 1 when present on host
        if let Some(bytes) = cached_cjk_jp_font_bytes() {
            assert_eq!(resolve_font_face_index(bytes, 1), 1);
        }
        if let Some(bytes) = cached_cjk_sc_font_bytes() {
            assert_eq!(resolve_font_face_index(bytes, 1), 1);
        }
        if let Some(bytes) = cached_cjk_tc_font_bytes() {
            assert_eq!(resolve_font_face_index(bytes, 1), 1);
        }
    }

    #[test]
    fn test_cjk_fallback_priority_ordering_and_language_switching() {
        use crate::ui::i18n::AppLanguage;

        let sc = unicode_fallback_priority_for_language(Some(AppLanguage::ChineseSimplified));
        assert_eq!(
            &sc[..4],
            &["MicrosoftYaHeiUI", "MicrosoftJhengHeiUI", "YuGothicUI", "MalgunGothic"]
        );

        let tc = unicode_fallback_priority_for_language(Some(AppLanguage::ChineseTraditional));
        assert_eq!(
            &tc[..4],
            &["MicrosoftJhengHeiUI", "MicrosoftYaHeiUI", "YuGothicUI", "MalgunGothic"]
        );

        let jp = unicode_fallback_priority_for_language(Some(AppLanguage::Japanese));
        assert_eq!(
            &jp[..4],
            &["YuGothicUI", "MicrosoftYaHeiUI", "MicrosoftJhengHeiUI", "MalgunGothic"]
        );

        let kr = unicode_fallback_priority_for_language(Some(AppLanguage::Korean));
        assert_eq!(
            &kr[..4],
            &["MalgunGothic", "MicrosoftYaHeiUI", "YuGothicUI", "MicrosoftJhengHeiUI"]
        );

        let other = unicode_fallback_priority_for_language(Some(AppLanguage::English));
        assert_eq!(
            &other[..7],
            &[
                "SegoeUI",
                "MicrosoftYaHeiUI",
                "MicrosoftJhengHeiUI",
                "YuGothicUI",
                "MalgunGothic",
                "NirmalaUI",
                "LeelawadeeUI",
            ]
        );

        // Verify NotoSans + Windows UI fallbacks precede builtin Ubuntu-Light/emoji fonts,
        // and Monospace also includes Unicode fallbacks.
        let defs = StyleManager::build_fonts_internal(false, true, Some(AppLanguage::Japanese), None);
        let prop = defs.families.get(&FontFamily::Proportional).unwrap();
        assert_eq!(prop[0], "NotoSans");
        if let (Some(yu_pos), Some(ubuntu_pos)) = (
            prop.iter().position(|n| n == "YuGothicUI"),
            prop.iter().position(|n| n == "Ubuntu-Light"),
        ) {
            assert!(
                yu_pos < ubuntu_pos,
                "Windows UI fallbacks must precede Ubuntu-Light: {:?}",
                prop
            );
        }
        if let Some(mono) = defs.families.get(&FontFamily::Monospace) {
            assert_eq!(mono[0], "Hack");
            if defs.font_data.contains_key("YuGothicUI") {
                assert!(mono.iter().any(|n| n == "YuGothicUI"));
            }
        }
        if let Some(emoji) = defs.font_data.get("SegoeUIEmoji") {
            assert!((emoji.tweak.y_offset_factor - 0.18).abs() < 1e-5);
        }

        // Verify ensure_fonts_for_language loads Unicode for ASCII-native-name Latin-extended languages
        // (German/Italian/Polish) and dynamically reorders across CJK switches.
        let ctx = egui::Context::default();
        StyleManager::setup_minimal_ascii_fonts(&ctx);
        assert!(!StyleManager::context_font_state(&ctx).unicode_fonts_loaded);

        StyleManager::ensure_fonts_for_language(&ctx, AppLanguage::German);
        let s_de = StyleManager::context_font_state(&ctx);
        assert!(s_de.unicode_fonts_loaded);
        let rebuilds_de = s_de.rebuilds;

        // Same priority bucket (German -> Italian) avoids redundant atlas rebuilds
        StyleManager::ensure_fonts_for_language(&ctx, AppLanguage::Italian);
        assert_eq!(StyleManager::context_font_state(&ctx).rebuilds, rebuilds_de);

        // Switching across CJK languages triggers priority reorder rebuilds cleanly
        StyleManager::ensure_fonts_for_language(&ctx, AppLanguage::Japanese);
        let rebuilds_jp = StyleManager::context_font_state(&ctx).rebuilds;
        assert_eq!(rebuilds_jp, rebuilds_de + 1);
        assert_eq!(
            StyleManager::context_font_state(&ctx).last_font_lang,
            Some(AppLanguage::Japanese)
        );

        StyleManager::ensure_fonts_for_language(&ctx, AppLanguage::ChineseTraditional);
        let rebuilds_tc = StyleManager::context_font_state(&ctx).rebuilds;
        assert_eq!(rebuilds_tc, rebuilds_jp + 1);

        // Repeated call for active language is a zero-cost no-op
        StyleManager::ensure_fonts_for_language(&ctx, AppLanguage::ChineseTraditional);
        assert_eq!(StyleManager::context_font_state(&ctx).rebuilds, rebuilds_tc);

        // Language picker preloader attaches Unicode fonts even while active language is English
        let picker_ctx = egui::Context::default();
        StyleManager::setup_minimal_ascii_fonts(&picker_ctx);
        StyleManager::ensure_all_unicode_fonts_loaded(&picker_ctx, AppLanguage::English);
        assert!(StyleManager::context_font_state(&picker_ctx).unicode_fonts_loaded);
    }

    #[test]
    fn test_style_manager_canonical_frame_helpers_match_theme_palette() {
        for &theme in crate::config::UiTheme::all() {
            let p = crate::ui::themes::ThemePalette::for_theme(theme);
            let card = StyleManager::card_frame(&p);
            assert_eq!(card.fill, p.card_bg);
            assert_eq!(card.stroke, Stroke::new(1.0_f32, p.card_border));
            assert_eq!(card.rounding, Rounding::same(8.0));
            assert_eq!(card.inner_margin, egui::Margin::same(10.0));

            let subtab = StyleManager::subtab_bar_frame(&p);
            assert_eq!(subtab.fill, p.card_bg);
            assert_eq!(subtab.stroke, Stroke::new(1.0_f32, p.card_border));

            let inset = StyleManager::inset_frame(&p);
            assert_eq!(inset.fill, p.window_bg);
            assert_eq!(inset.stroke, Stroke::new(1.0_f32, p.card_border));

            // ComboBox / dropdown open widget state must match inactive button style with zero expansion jump
            let ctx = egui::Context::default();
            StyleManager::apply_palette(&ctx, p);
            let w = &ctx.style().visuals.widgets;
            assert_eq!(w.open.rounding, w.inactive.rounding);
            assert_eq!(w.open.bg_fill, w.inactive.bg_fill);
            assert_eq!(w.open.weak_bg_fill, w.inactive.weak_bg_fill);
            assert_eq!(w.open.bg_stroke, w.inactive.bg_stroke);
            assert_eq!(w.open.expansion, 0.0);
            assert_eq!(w.hovered.expansion, 0.0);
            assert_eq!(w.active.expansion, 0.0);
        }

        // Symmetrical horizontal & vertical item_spacing in both normal and compact modes
        let sctx = egui::Context::default();
        StyleManager::apply_ui_scale_and_density(&sctx, 1.0, false);
        let norm = sctx.style().spacing.item_spacing;
        assert_eq!(norm.x, norm.y);
        assert_eq!(norm.x, 8.0);
        StyleManager::apply_ui_scale_and_density(&sctx, 1.0, true);
        let comp = sctx.style().spacing.item_spacing;
        assert_eq!(comp.x, comp.y);
        assert!(comp.x < norm.x);
    }

    #[test]
    fn test_per_language_minimal_font_loading_masks_and_script_detection() {
        use crate::ui::i18n::AppLanguage;

        assert_eq!(fonts_needed_for_language(None), &["SegoeUI"]);
        for &lang in &[
            AppLanguage::English,
            AppLanguage::Spanish,
            AppLanguage::French,
            AppLanguage::German,
            AppLanguage::Portuguese,
            AppLanguage::Russian,
            AppLanguage::Vietnamese,
            AppLanguage::Indonesian,
            AppLanguage::Filipino,
            AppLanguage::Hmong,
            AppLanguage::Turkish,
            AppLanguage::Polish,
            AppLanguage::Dutch,
            AppLanguage::Italian,
            AppLanguage::Ukrainian,
            AppLanguage::Arabic,
        ] {
            assert_eq!(fonts_needed_for_language(Some(lang)), &["SegoeUI"]);
        }
        assert_eq!(
            fonts_needed_for_language(Some(AppLanguage::ChineseSimplified)),
            &["MicrosoftYaHeiUI", "SegoeUI"]
        );
        assert_eq!(
            fonts_needed_for_language(Some(AppLanguage::ChineseTraditional)),
            &["MicrosoftJhengHeiUI", "SegoeUI"]
        );
        assert_eq!(
            fonts_needed_for_language(Some(AppLanguage::Japanese)),
            &["YuGothicUI", "SegoeUI"]
        );
        assert_eq!(
            fonts_needed_for_language(Some(AppLanguage::Korean)),
            &["MalgunGothic", "SegoeUI"]
        );
        assert_eq!(
            fonts_needed_for_language(Some(AppLanguage::Hindi)),
            &["NirmalaUI", "SegoeUI"]
        );
        assert_eq!(
            fonts_needed_for_language(Some(AppLanguage::Thai)),
            &["LeelawadeeUI", "SegoeUI"]
        );

        let ctx = egui::Context::default();
        StyleManager::setup_minimal_ascii_fonts(&ctx);

        // German loads ONLY SegoeUI (not all 9 fonts)
        StyleManager::ensure_fonts_for_language(&ctx, AppLanguage::German);
        let s_de = StyleManager::context_font_state(&ctx);
        assert!(s_de.unicode_fonts_loaded);
        assert!(!s_de.all_unicode_loaded);
        assert_eq!(s_de.loaded_font_mask, FONT_BIT_SEGOE_UI);

        // Japanese loads ONLY YuGothicUI + SegoeUI
        StyleManager::ensure_fonts_for_language(&ctx, AppLanguage::Japanese);
        let s_jp = StyleManager::context_font_state(&ctx);
        assert!(!s_jp.all_unicode_loaded);
        assert_eq!(s_jp.loaded_font_mask, FONT_BIT_CJK_JP | FONT_BIT_SEGOE_UI);

        // Language picker loads all 9 calibrated Unicode fonts
        StyleManager::ensure_all_unicode_fonts_loaded(&ctx, AppLanguage::Japanese);
        let s_all = StyleManager::context_font_state(&ctx);
        assert!(s_all.all_unicode_loaded);
        assert_eq!(s_all.loaded_font_mask, FONT_BITS_ALL_UNICODE);

        // Script-specific ad-hoc detection loads only emoji/symbol without pulling CJK/Indic/Thai
        let ctx2 = egui::Context::default();
        StyleManager::setup_minimal_ascii_fonts(&ctx2);
        StyleManager::ensure_unicode_fonts_if_needed(&ctx2, "Server \u{1F525}");
        let s2 = StyleManager::context_font_state(&ctx2);
        assert!(!s2.all_unicode_loaded);
        assert_eq!(s2.loaded_font_mask, FONT_BIT_EMOJI | FONT_BIT_SYMBOL);
    }

    #[test]
    fn test_subtle_micro_pattern_clips_strictly_inside_rounded_corners() {
        let img = build_subtle_micro_pattern_image();
        assert_eq!(img.size, [16, 16]);
        assert!(img.pixels.iter().any(|c| c.a() == 255));
        assert!(img.pixels.iter().any(|c| c.a() == 0));

        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(200.0, 120.0));
        let radius = 14.0_f32;
        let rounding = Rounding::same(radius);
        let uv_rect = egui::Rect::from_min_max(
            egui::Pos2::ZERO,
            egui::Pos2::new(rect.width() / 16.0, rect.height() / 16.0),
        );

        let rounded_rect_sdf = |r: egui::Rect, rad: f32, p: egui::Pos2| -> f32 {
            let half = r.size() * 0.5;
            let c = r.center();
            let q = egui::vec2(
                (p.x - c.x).abs() - (half.x - rad),
                (p.y - c.y).abs() - (half.y - rad),
            );
            let out = egui::vec2(q.x.max(0.0), q.y.max(0.0)).length();
            let inside = q.x.max(q.y).min(0.0);
            out + inside - rad
        };

        let mesh = build_textured_rounded_rect_mesh(
            rect,
            rounding,
            egui::TextureId::Managed(1),
            uv_rect,
            Color32::from_rgba_unmultiplied(200, 220, 255, 14),
        )
        .expect("rounded textured mesh must build");
        assert!(mesh.vertices.len() >= 12);
        assert!(mesh.indices.len() >= 30);

        for v in &mesh.vertices {
            assert!(
                v.pos.x >= rect.min.x - 1e-3 && v.pos.x <= rect.max.x + 1e-3,
                "Vertex x out of rect bounds: {:?}",
                v.pos
            );
            assert!(
                v.pos.y >= rect.min.y - 1e-3 && v.pos.y <= rect.max.y + 1e-3,
                "Vertex y out of rect bounds: {:?}",
                v.pos
            );
            let sdf = rounded_rect_sdf(rect, radius, v.pos);
            assert!(
                sdf <= 1e-2,
                "Textured micro-pattern vertex {:?} bled outside rounded corner (sdf={})",
                v.pos,
                sdf
            );
            let expected_u = ((v.pos.x - rect.min.x) / rect.width()) * uv_rect.max.x;
            let expected_v = ((v.pos.y - rect.min.y) / rect.height()) * uv_rect.max.y;
            assert!((v.uv.x - expected_u).abs() < 1e-3);
            assert!((v.uv.y - expected_v).abs() < 1e-3);
        }

        // Verify paint_subtle_micro_pattern reuses a single 16x16 texture per Context and clips cleanly
        let ctx = egui::Context::default();
        let palette = crate::ui::themes::ThemePalette::for_theme(crate::config::UiTheme::OxideMidnight);
        let tex_a = get_or_create_subtle_micro_pattern_tex(&ctx);
        let tex_b = get_or_create_subtle_micro_pattern_tex(&ctx);
        assert_eq!(tex_a.id(), tex_b.id());

        let out = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_subtle_micro_pattern(ctx, &painter, rect, rounding, &palette);
        });
        let mut found_pattern_mesh = false;
        let mut inspect_shape = |shape: &egui::Shape| {
            let mut stack = vec![shape];
            while let Some(s) = stack.pop() {
                match s {
                    egui::Shape::Mesh(m) if m.texture_id == tex_a.id() => {
                        found_pattern_mesh = true;
                        for v in &m.vertices {
                            let sdf = rounded_rect_sdf(rect, radius, v.pos);
                            assert!(
                                sdf <= 1e-2,
                                "Rendered pattern vertex {:?} bled past rounded corner (sdf={})",
                                v.pos,
                                sdf
                            );
                        }
                    }
                    egui::Shape::Vec(children) => {
                        for child in children {
                            stack.push(child);
                        }
                    }
                    _ => {}
                }
            }
        };
        for clipped_shape in &out.shapes {
            inspect_shape(&clipped_shape.shape);
        }
        assert!(found_pattern_mesh, "Expected rounded clipped pattern mesh in egui output");

        // Fast-path: Rounding::ZERO emits a single 4-vertex quad via painter.image(...)
        let out_zero = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint_subtle_micro_pattern(ctx, &painter, rect, Rounding::ZERO, &palette);
        });
        let mut found_zero_quad = false;
        for clipped_shape in &out_zero.shapes {
            if let egui::Shape::Mesh(m) = &clipped_shape.shape {
                if m.texture_id == tex_a.id() {
                    assert_eq!(m.vertices.len(), 4);
                    assert_eq!(m.indices.len(), 6);
                    found_zero_quad = true;
                }
            }
        }
        assert!(found_zero_quad, "Expected 4-vertex quad fast-path for Rounding::ZERO");
    }

    #[test]
    fn test_is_valid_sfnt_or_ttc_font_validates_embedded_and_rejects_corrupt_bytes() {
        let builder_otf = include_bytes!("../assets/BuilderSans-Regular.otf");
        let noto_ttf = include_bytes!("../assets/NotoSans-Regular.ttf");
        let minecraft_otf = include_bytes!("../assets/Minecraft.otf");

        assert!(is_valid_sfnt_or_ttc_font(builder_otf, 0));
        assert!(is_valid_sfnt_or_ttc_font(noto_ttf, 0));
        assert!(is_valid_sfnt_or_ttc_font(minecraft_otf, 0));
        // Standalone OTF/TTF cannot request font_index > 0
        assert!(!is_valid_sfnt_or_ttc_font(builder_otf, 1));

        // Reject empty, short, text/HTML, and truncated font files
        assert!(!is_valid_sfnt_or_ttc_font(&[], 0));
        assert!(!is_valid_sfnt_or_ttc_font(b"not a font file at all", 0));
        assert!(!is_valid_sfnt_or_ttc_font(&builder_otf[..12], 0));
        assert!(!is_valid_sfnt_or_ttc_font(&builder_otf[..builder_otf.len() / 2], 0));

        // Corrupt a table length past EOF -> rejected
        let mut corrupt_len = builder_otf.to_vec();
        corrupt_len[24..28].copy_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
        assert!(!is_valid_sfnt_or_ttc_font(&corrupt_len, 0));

        // Corrupt head magic number -> rejected
        let mut bad_ttc = Vec::new();
        bad_ttc.extend_from_slice(b"ttcf");
        bad_ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        bad_ttc.extend_from_slice(&1u32.to_be_bytes());
        bad_ttc.extend_from_slice(&16u32.to_be_bytes());
        bad_ttc.extend_from_slice(b"NOT_SFNT_HDR_BYTES");
        assert!(!is_valid_sfnt_or_ttc_font(&bad_ttc, 0));
        assert!(!is_valid_sfnt_or_ttc_font(&bad_ttc, 1));
    }
}

