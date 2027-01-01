use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui;

use crate::fastflags::manager::FastFlagManager;
use crate::ui::app::MainWindow;
use crate::ui::i18n::{effective_language, tr_owned, tr_str};
use crate::ui::icons::{icon_small_button, UiIcon};
use crate::ui::style::StyleManager;
use crate::ui::themes::ThemePalette;

const INSPECTOR_PARSE_CACHE_ID: &str = "oxidestrap_fastflags_inspector_parse_cache";

#[derive(Clone)]
struct InspectorParsedCache {
    text_hash: u64,
    text_len: usize,
    rows: Option<Arc<BTreeMap<String, (String, &'static str)>>>,
}

fn hash_editor_text(raw_json: &str) -> (u64, usize) {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    raw_json.hash(&mut hasher);
    (hasher.finish(), raw_json.len())
}

fn parse_inspector_rows(raw_json: &str) -> Option<BTreeMap<String, (String, &'static str)>> {
    let cleaned = FastFlagManager::strip_json_comments(raw_json);
    let map = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&cleaned).ok()?;
    let mut rows = BTreeMap::new();
    for (k, v) in &map {
        let sec = FastFlagManager::classify_flag_section(k).title();
        let val_str = match v {
            serde_json::Value::String(s) => format!("\"{}\"", s),
            other => other.to_string(),
        };
        rows.insert(k.clone(), (val_str, sec));
    }
    Some(rows)
}

fn get_or_update_inspector_rows(
    ctx: &egui::Context,
    raw_json: &str,
) -> Option<Arc<BTreeMap<String, (String, &'static str)>>> {
    let (text_hash, text_len) = hash_editor_text(raw_json);
    let cache_id = egui::Id::new(INSPECTOR_PARSE_CACHE_ID);
    if let Some(cached) = ctx.data_mut(|d| d.get_temp::<InspectorParsedCache>(cache_id)) {
        if cached.text_hash == text_hash && cached.text_len == text_len {
            return cached.rows;
        }
    }
    let rows = parse_inspector_rows(raw_json).map(Arc::new);
    ctx.data_mut(|d| {
        d.insert_temp(
            cache_id,
            InspectorParsedCache {
                text_hash,
                text_len,
                rows: rows.clone(),
            },
        );
    });
    rows
}

impl MainWindow {
    pub(in crate::ui) fn render_active_overrides_inspector(&mut self, ui: &mut egui::Ui) {
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);
        ui.add_space(6.0);
        StyleManager::card_frame(&palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (toggle_icon, toggle_lbl) = if self.qol.inspector_open {
                    (
                        UiIcon::Minus,
                        tr_str(ui_lang, "Hide Active FastFlags Override Table"),
                    )
                } else {
                    (
                        UiIcon::Plus,
                        tr_str(ui_lang, "Inspect / Remove Individual Flags in Table"),
                    )
                };
                if icon_small_button(ui, toggle_icon, palette.accent_primary, toggle_lbl).clicked()
                {
                    self.qol.inspector_open = !self.qol.inspector_open;
                }
                ui.weak(tr_str(
                    ui_lang,
                    "Filter active keys visually and remove individual overrides without editing raw JSON.",
                ));
            });

            if !self.qol.inspector_open {
                return;
            }

            ui.add_space(4.0);
            let Some(all_rows) = get_or_update_inspector_rows(ui.ctx(), &self.flags_editor_text) else {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 115, 115),
                    tr_str(
                        ui_lang,
                        "Fix JSON syntax in the editor below before inspecting individual keys.",
                    ),
                );
                return;
            };

            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "Filter Active Keys:"));
                let filter_w = ui.available_width().clamp(120.0, 220.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.qol.inspector_filter)
                        .id(egui::Id::new("flags_inspector_filter_input"))
                        .hint_text(tr_str(
                            ui_lang,
                            "Type key name (e.g. D3D11, Fps, Render)...",
                        ))
                        .desired_width(filter_w),
                );
                if !self.qol.inspector_filter.is_empty()
                    && icon_small_button(
                        ui,
                        UiIcon::Close,
                        palette.text_muted,
                        tr_str(ui_lang, "Clear"),
                    )
                    .clicked()
                {
                    self.qol.inspector_filter.clear();
                }
                ui.weak(tr_owned(
                    ui_lang,
                    &format!("{} active override(s)", all_rows.len()),
                ));
            });

            let filter_q = self.qol.inspector_filter.trim().to_ascii_lowercase();
            let has_matches = all_rows
                .keys()
                .any(|k| filter_q.is_empty() || k.to_ascii_lowercase().contains(&filter_q));

            ui.add_space(4.0);
            let mut key_to_remove: Option<String> = None;
            egui::ScrollArea::vertical()
                .id_salt("fastflags_active_inspector_scroll")
                .max_height(170.0)
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .show(ui, |ui| {
                    if !has_matches {
                        ui.weak(tr_str(ui_lang, "No matching active FastFlags found."));
                    } else {
                        let avail = ui.available_width().max(120.0);
                        if avail >= 560.0 {
                            let col_gap = 8.0_f32;
                            let rm_w = 92.0_f32;
                            let key_w = (avail * 0.42).clamp(160.0, 340.0);
                            let val_w = (avail * 0.22).clamp(80.0, 180.0);
                            let sec_w = (avail - key_w - val_w - rm_w - col_gap * 3.0).max(70.0);

                            egui::Grid::new("active_overrides_inspector_grid")
                                .num_columns(4)
                                .spacing([col_gap, 4.0])
                                .striped(true)
                                .show(ui, |ui| {
                                    for (k, (val_str, sec)) in all_rows.iter() {
                                        if !filter_q.is_empty()
                                            && !k.to_ascii_lowercase().contains(&filter_q)
                                        {
                                            continue;
                                        }
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(key_w, 18.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_width(key_w);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(k)
                                                            .monospace()
                                                            .size(11.0)
                                                            .color(palette.text_primary),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(k);
                                            },
                                        );
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(val_w, 18.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_width(val_w);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(val_str)
                                                            .monospace()
                                                            .size(11.0)
                                                            .color(palette.accent_primary),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(val_str);
                                            },
                                        );
                                        let sec_text = tr_str(ui_lang, *sec);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(sec_w, 18.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_width(sec_w);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(sec_text)
                                                            .size(11.0)
                                                            .color(palette.text_muted),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(sec_text);
                                            },
                                        );
                                        if icon_small_button(
                                            ui,
                                            UiIcon::Close,
                                            egui::Color32::from_rgb(255, 115, 115),
                                            tr_str(ui_lang, "Remove"),
                                        )
                                        .on_hover_text(tr_owned(
                                            ui_lang,
                                            &format!("Remove '{}' from editor JSON", k),
                                        ))
                                        .clicked()
                                        {
                                            key_to_remove = Some(k.clone());
                                        }
                                        ui.end_row();
                                    }
                                });
                        } else {
                            // Compact responsive 2-line rows so Remove is always 100% reachable on narrow windows
                            let inner_w = (avail - 16.0).max(110.0);
                            for (k, (val_str, sec)) in all_rows.iter() {
                                if !filter_q.is_empty()
                                    && !k.to_ascii_lowercase().contains(&filter_q)
                                {
                                    continue;
                                }
                                StyleManager::inset_frame(&palette)
                                    .inner_margin(egui::Margin::symmetric(6.0, 4.0))
                                    .show(ui, |ui| {
                                        if inner_w >= 210.0 {
                                            let key_line_w = (inner_w - 94.0).max(90.0);
                                            ui.horizontal(|ui| {
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(key_line_w, 18.0),
                                                    egui::Layout::left_to_right(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.set_width(key_line_w);
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(k)
                                                                    .monospace()
                                                                    .size(11.0)
                                                                    .color(palette.text_primary),
                                                            )
                                                            .truncate(),
                                                        )
                                                        .on_hover_text(k);
                                                    },
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if icon_small_button(
                                                            ui,
                                                            UiIcon::Close,
                                                            egui::Color32::from_rgb(255, 115, 115),
                                                            tr_str(ui_lang, "Remove"),
                                                        )
                                                        .on_hover_text(tr_owned(
                                                            ui_lang,
                                                            &format!(
                                                                "Remove '{}' from editor JSON",
                                                                k
                                                            ),
                                                        ))
                                                        .clicked()
                                                        {
                                                            key_to_remove = Some(k.clone());
                                                        }
                                                    },
                                                );
                                            });
                                        } else {
                                            ui.horizontal_wrapped(|ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(k)
                                                            .monospace()
                                                            .size(11.0)
                                                            .color(palette.text_primary),
                                                    )
                                                    .wrap(),
                                                );
                                                if icon_small_button(
                                                    ui,
                                                    UiIcon::Close,
                                                    egui::Color32::from_rgb(255, 115, 115),
                                                    tr_str(ui_lang, "Remove"),
                                                )
                                                .on_hover_text(tr_owned(
                                                    ui_lang,
                                                    &format!("Remove '{}' from editor JSON", k),
                                                ))
                                                .clicked()
                                                {
                                                    key_to_remove = Some(k.clone());
                                                }
                                            });
                                        }

                                        ui.add_space(2.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(val_str)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(palette.accent_primary),
                                                )
                                                .wrap(),
                                            );
                                            egui::Frame::none()
                                                .fill(palette.pill_bg)
                                                .stroke(egui::Stroke::new(
                                                    1.0_f32,
                                                    palette.pill_border,
                                                ))
                                                .rounding(4.0)
                                                .inner_margin(egui::Margin::symmetric(5.0, 1.0))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        egui::RichText::new(tr_str(ui_lang, *sec))
                                                            .size(10.0)
                                                            .color(palette.pill_text),
                                                    );
                                                });
                                        });
                                    });
                                ui.add_space(3.0);
                            }
                        }
                    }
                });

            if let Some(rm_key) = key_to_remove {
                let cleaned = FastFlagManager::strip_json_comments(&self.flags_editor_text);
                if let Ok(mut map) =
                    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&cleaned)
                {
                    map.remove(&rm_key);
                    let formatted = FastFlagManager::format_flags_map_categorized(&map);
                    self.record_active_flags_mutation(formatted);
                    self.flags_syntax_error = None;
                    self.sync_and_autosave_live_editor();
                    self.status_msg = Some((
                        tr_owned(
                            ui_lang,
                            &format!("Removed FastFlag '{}' from editor.", rm_key),
                        ),
                        false,
                        Instant::now(),
                    ));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fastflags_inspector_cache_reuses_arc_and_invalidates_on_change() {
        let ctx = egui::Context::default();
        let json_a = "// comment\n{\"DFIntTaskSchedulerTargetFps\": 240, \"FFlagDebugGraphicsPreferD3D11\": \"True\"}";

        let first = get_or_update_inspector_rows(&ctx, json_a).expect("valid JSON must parse");
        let second = get_or_update_inspector_rows(&ctx, json_a).expect("cached JSON must hit");
        assert!(
            Arc::ptr_eq(&first, &second),
            "Repeated inspector frames with unchanged text must reuse cached Arc without reparsing"
        );
        assert_eq!(first.len(), 2);
        assert_eq!(first["DFIntTaskSchedulerTargetFps"].0, "240");
        assert_eq!(first["FFlagDebugGraphicsPreferD3D11"].0, "\"True\"");

        let json_b = "{\"DFIntTaskSchedulerTargetFps\": 360}";
        let third = get_or_update_inspector_rows(&ctx, json_b).expect("edited JSON must reparse");
        assert!(!Arc::ptr_eq(&first, &third));
        assert_eq!(third.len(), 1);
        assert_eq!(third["DFIntTaskSchedulerTargetFps"].0, "360");

        let invalid = "{ broken json";
        assert!(get_or_update_inspector_rows(&ctx, invalid).is_none());
        assert!(get_or_update_inspector_rows(&ctx, invalid).is_none());
    }
}
