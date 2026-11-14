use std::hash::{Hash, Hasher};
use std::sync::Arc;
use egui::text::LayoutJob;
use egui::{Color32, FontId, TextFormat};

pub struct OneDarkPro;

impl OneDarkPro {
    pub const BG: Color32 = Color32::from_rgb(40, 44, 52);             // #282c34
    pub const KEY: Color32 = Color32::from_rgb(224, 108, 117);         // #e06c75 (Coral Red)
    pub const STRING: Color32 = Color32::from_rgb(152, 195, 121);      // #98c379 (Green)
    pub const NUMBER: Color32 = Color32::from_rgb(209, 154, 102);      // #d19a66 (Dark Orange)
    pub const BOOLEAN: Color32 = Color32::from_rgb(86, 182, 194);      // #56b6c2 (Cyan)
    pub const PUNCTUATION: Color32 = Color32::from_rgb(171, 178, 191); // #abb2bf (Light Slate)
    pub const BRACKET: Color32 = Color32::from_rgb(229, 192, 123);     // #e5c07b (Chalky Gold)
    pub const COMMENT: Color32 = Color32::from_rgb(92, 99, 112);       // #5c6370 (Muted Slate)
    pub const SELECTION_BG: Color32 = Color32::from_rgb(62, 68, 81);   // #3e4451 (One Dark Selection)
}

#[derive(Clone)]
struct CachedHighlightGalley {
    text_hash: u64,
    text: String,
    wrap_width_bits: u32,
    selected_line_range: Option<(usize, usize)>,
    ppp_bits: u32,
    galley: Arc<egui::Galley>,
}

fn hash_text(s: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

pub fn highlight_json(
    ui: &egui::Ui,
    text: &str,
    wrap_width: f32,
    selected_line_range: Option<(usize, usize)>,
) -> Arc<egui::Galley> {
    let text_hash = hash_text(text);
    let wrap_width_bits = wrap_width.to_bits();
    let ppp_bits = ui.ctx().pixels_per_point().to_bits();
    let cache_id = egui::Id::new("oxidestrap_json_galley_cache");

    if let Some(cached) = ui.ctx().data(|d| d.get_temp::<CachedHighlightGalley>(cache_id)) {
        if cached.text_hash == text_hash
            && cached.wrap_width_bits == wrap_width_bits
            && cached.selected_line_range == selected_line_range
            && cached.ppp_bits == ppp_bits
            && cached.text == text
        {
            return cached.galley;
        }
    }

    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;

    let font_id = FontId::monospace(12.5);

    let is_line_selected = |line: usize| -> bool {
        if let Some((start, end)) = selected_line_range {
            let s = start.min(end);
            let e = start.max(end);
            line >= s && line <= e
        } else {
            false
        }
    };

    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut current_line: usize = 1;

    let make_format = |color: Color32, line: usize| -> TextFormat {
        let bg = if is_line_selected(line) {
            OneDarkPro::SELECTION_BG
        } else {
            Color32::TRANSPARENT
        };
        TextFormat {
            font_id: font_id.clone(),
            color,
            background: bg,
            ..Default::default()
        }
    };

    // Zero-allocation byte-indexed scanner directly over `text` slices
    while i < len {
        let b = bytes[i];

        // 1. Line Comments (// ...)
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            let start = i;
            let token_line = current_line;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            job.append(&text[start..i], 0.0, make_format(OneDarkPro::COMMENT, token_line));
            continue;
        }

        // 2. Strings: Object Keys vs Values
        if b == b'"' {
            let start = i;
            let token_line = current_line;
            i += 1;
            while i < len {
                let cur = bytes[i];
                if cur == b'\\' && i + 1 < len {
                    // Advance past escaped byte (if UTF-8 lead follows backslash, jump to next char boundary cleanly)
                    i += 1;
                    if let Some(ch) = text[i..].chars().next() {
                        i += ch.len_utf8();
                    } else {
                        i += 1;
                    }
                } else if cur == b'"' {
                    i += 1;
                    break;
                } else if cur == b'\n' {
                    break;
                } else {
                    i += 1;
                }
            }
            let slice = &text[start..i];

            let mut lookahead = i;
            while lookahead < len && matches!(bytes[lookahead], b' ' | b'\t' | b'\r' | b'\n') {
                lookahead += 1;
            }
            let color = if lookahead < len && bytes[lookahead] == b':' {
                OneDarkPro::KEY
            } else {
                OneDarkPro::STRING
            };
            job.append(slice, 0.0, make_format(color, token_line));
            continue;
        }

        // 3. Numbers
        if b.is_ascii_digit() || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit()) {
            let start = i;
            let token_line = current_line;
            if b == b'-' {
                i += 1;
            }
            while i < len
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            job.append(&text[start..i], 0.0, make_format(OneDarkPro::NUMBER, token_line));
            continue;
        }

        // 4. Booleans & Null
        if b.is_ascii_alphabetic() {
            let start = i;
            let token_line = current_line;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let slice = &text[start..i];
            let color = match slice {
                "true" | "false" | "null" | "True" | "False" => OneDarkPro::BOOLEAN,
                _ => OneDarkPro::PUNCTUATION,
            };
            job.append(slice, 0.0, make_format(color, token_line));
            continue;
        }

        // 5. Brackets (coalesced run when adjacent or single byte slice)
        if matches!(b, b'{' | b'}' | b'[' | b']') {
            let token_line = current_line;
            job.append(&text[i..i + 1], 0.0, make_format(OneDarkPro::BRACKET, token_line));
            i += 1;
            continue;
        }

        // 6. Whitespace / Punctuation runs on the same line (dramatically cuts LayoutJob section count)
        if b < 0x80 {
            let start = i;
            let token_line = current_line;
            if b == b'\n' {
                current_line += 1;
                i += 1;
            } else {
                i += 1;
                while i < len {
                    let nb = bytes[i];
                    if nb < 0x80
                        && nb != b'\n'
                        && nb != b'/'
                        && nb != b'"'
                        && !nb.is_ascii_alphanumeric()
                        && !(nb == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit())
                        && !matches!(nb, b'{' | b'}' | b'[' | b']')
                    {
                        i += 1;
                    } else {
                        break;
                    }
                }
            }
            job.append(&text[start..i], 0.0, make_format(OneDarkPro::PUNCTUATION, token_line));
            continue;
        }

        // 7. Multi-byte UTF-8 character
        let token_line = current_line;
        if let Some(ch) = text[i..].chars().next() {
            let end = i + ch.len_utf8();
            job.append(&text[i..end], 0.0, make_format(OneDarkPro::PUNCTUATION, token_line));
            i = end;
        } else {
            break;
        }
    }

    let galley = ui.fonts(|f| f.layout_job(job));
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            cache_id,
            CachedHighlightGalley {
                text_hash,
                text: text.to_owned(),
                wrap_width_bits,
                selected_line_range,
                ppp_bits,
                galley: Arc::clone(&galley),
            },
        );
    });
    galley
}
