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

struct CachedHighlightJob {
    text_hash: u64,
    selected_line_range: Option<(usize, usize)>,
    job: LayoutJob,
}

#[derive(Clone)]
struct CachedHighlightGalley {
    text_hash: u64,
    wrap_width_bits: u32,
    selected_line_range: Option<(usize, usize)>,
    pixels_per_point_bits: u32,
    font_epoch: u64,
    atlas_size: [usize; 2],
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
    let font_epoch = crate::ui::style::StyleManager::current_font_epoch();
    let atlas_size = ui.fonts(|f| f.font_image_size());

    let galley_cache_id = ui.id().with("oxidestrap_json_galley_cache");
    let job_cache_id = ui.id().with("oxidestrap_json_layout_job_cache");

    // Fast path: reuse baked Arc<Galley> when text, wrap width, selection, DPI, font epoch,
    // and font atlas dimensions are all unchanged (skips layout_job & LayoutJob cloning).
    if let Some(cached) = ui
        .ctx()
        .data(|d| d.get_temp::<CachedHighlightGalley>(galley_cache_id))
    {
        if cached.text_hash == text_hash
            && cached.wrap_width_bits == wrap_width_bits
            && cached.selected_line_range == selected_line_range
            && cached.pixels_per_point_bits == ppp_bits
            && cached.font_epoch == font_epoch
            && cached.atlas_size == atlas_size
            && cached.galley.text() == text
        {
            return Arc::clone(&cached.galley);
        }
    }

    // Secondary cache: reuse tokenized Arc<CachedHighlightJob> (comparing against job.text
    // with zero redundant String copy) when only wrap width, DPI, or font atlas changed.
    if let Some(cached_job) = ui
        .ctx()
        .data(|d| d.get_temp::<Arc<CachedHighlightJob>>(job_cache_id))
    {
        if cached_job.text_hash == text_hash
            && cached_job.selected_line_range == selected_line_range
            && cached_job.job.text == text
        {
            let mut job = cached_job.job.clone();
            job.wrap.max_width = wrap_width;
            let galley = ui.fonts(|f| f.layout_job(job));
            let post_atlas_size = ui.fonts(|f| f.font_image_size());
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    galley_cache_id,
                    CachedHighlightGalley {
                        text_hash,
                        wrap_width_bits,
                        selected_line_range,
                        pixels_per_point_bits: ppp_bits,
                        font_epoch,
                        atlas_size: post_atlas_size,
                        galley: Arc::clone(&galley),
                    },
                );
            });
            return galley;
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

        // 5. Brackets (coalesce contiguous bracket runs on the same line)
        if matches!(b, b'{' | b'}' | b'[' | b']') {
            let start = i;
            let token_line = current_line;
            i += 1;
            while i < len && matches!(bytes[i], b'{' | b'}' | b'[' | b']') {
                i += 1;
            }
            job.append(&text[start..i], 0.0, make_format(OneDarkPro::BRACKET, token_line));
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

        // 7. Coalesce contiguous multi-byte UTF-8 runs on the same line
        let start = i;
        let token_line = current_line;
        while i < len && bytes[i] >= 0x80 {
            if let Some(ch) = text[i..].chars().next() {
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        if i > start {
            job.append(&text[start..i], 0.0, make_format(OneDarkPro::PUNCTUATION, token_line));
        } else {
            break;
        }
    }

    let cached_job = Arc::new(CachedHighlightJob {
        text_hash,
        selected_line_range,
        job: job.clone(),
    });
    let galley = ui.fonts(|f| f.layout_job(job));
    let post_atlas_size = ui.fonts(|f| f.font_image_size());
    ui.ctx().data_mut(|d| {
        d.insert_temp(job_cache_id, cached_job);
        d.insert_temp(
            galley_cache_id,
            CachedHighlightGalley {
                text_hash,
                wrap_width_bits,
                selected_line_range,
                pixels_per_point_bits: ppp_bits,
                font_epoch,
                atlas_size: post_atlas_size,
                galley: Arc::clone(&galley),
            },
        );
    });
    galley
}

#[cfg(test)]
mod tests {
    use super::highlight_json;

    #[test]
    fn test_highlighter_rebakes_galley_after_font_atlas_reset() {
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let sample = "{\n  \"DFIntTaskSchedulerTargetFps\": 240\n}";

        let mut g1 = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                g1 = Some(highlight_json(ui, sample, 600.0, None));
            });
        });
        let first_galley = g1.unwrap();

        // Switch to a different FontTheme so egui::Context replaces FontsDefinitions and resets atlas UVs
        let mut cfg_mc = crate::config::AppConfig::default();
        cfg_mc.font_theme = crate::config::FontTheme::Minecraft;
        crate::ui::style::StyleManager::apply_preview_font(&ctx, &cfg_mc);
        let mut g2 = None;
        let mut fresh_direct = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("ABCDEFGHIJKLMNOPQRSTUVWXYZ 0123456789 Mods Crosshair Classic 2006");
                let highlighted = highlight_json(ui, sample, 600.0, None);
                let direct = ui.fonts(|f| {
                    f.layout_no_wrap(
                        sample.to_string(),
                        egui::FontId::monospace(12.5),
                        egui::Color32::WHITE,
                    )
                });
                g2 = Some(highlighted);
                fresh_direct = Some(direct);
            });
        });

        let second_galley = g2.unwrap();
        let direct_galley = fresh_direct.unwrap();
        assert!(!std::sync::Arc::ptr_eq(&first_galley, &second_galley));
        assert_eq!(
            second_galley.rows[1].glyphs[2].uv_rect,
            direct_galley.rows[1].glyphs[2].uv_rect,
            "Cached highlighter output must use up-to-date font atlas UVs after font reset"
        );
    }

    #[test]
    fn test_highlighter_reuses_arc_galley_on_unchanged_frames_and_rebakes_on_wrap_change() {
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);
        let sample = "{\n  \"DFIntTaskSchedulerTargetFps\": 240\n}";

        let mut g1 = None;
        let mut g2 = None;
        let mut g3 = None;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                g1 = Some(highlight_json(ui, sample, 600.0, None));
                g2 = Some(highlight_json(ui, sample, 600.0, None));
                g3 = Some(highlight_json(ui, sample, 320.0, None));
            });
        });

        let g1 = g1.unwrap();
        let g2 = g2.unwrap();
        let g3 = g3.unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&g1, &g2),
            "Unchanged frame must return cached Arc<Galley> without re-laying out"
        );
        assert!(
            !std::sync::Arc::ptr_eq(&g2, &g3),
            "Changing wrap width must re-bake galley with new wrap width"
        );
    }

    #[test]
    fn test_highlighter_isolates_cache_per_ui_id_and_coalesces_brackets_and_utf8() {
        let ctx = egui::Context::default();
        crate::ui::style::StyleManager::setup_minimal_ascii_fonts(&ctx);
        let text_a = "{{[[]]}} 日本語テスト";
        let text_b = "{\"b\": 2}";

        let mut ga1 = None;
        let mut gb1 = None;
        let mut ga2 = None;
        let mut gb2 = None;

        for frame in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let ga = ui.push_id("editor_a", |ui| highlight_json(ui, text_a, 500.0, None)).inner;
                    let gb = ui.push_id("editor_b", |ui| highlight_json(ui, text_b, 500.0, None)).inner;
                    if frame == 0 {
                        ga1 = Some(ga);
                        gb1 = Some(gb);
                    } else {
                        ga2 = Some(ga);
                        gb2 = Some(gb);
                    }
                });
            });
        }

        let ga1 = ga1.unwrap();
        let ga2 = ga2.unwrap();
        let gb1 = gb1.unwrap();
        let gb2 = gb2.unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&ga1, &ga2),
            "Distinct ui.id() editors must not evict each other's cached galley (editor_a)"
        );
        assert!(
            std::sync::Arc::ptr_eq(&gb1, &gb2),
            "Distinct ui.id() editors must not evict each other's cached galley (editor_b)"
        );
        // Coalesced sections: "{{[[]]}}" (1) + " " (1) + "日本語テスト" (1) == 3 sections total
        assert_eq!(ga1.job.sections.len(), 3);
        assert_eq!(ga1.text(), text_a);
    }
}
