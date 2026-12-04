use std::collections::BTreeMap;
use std::time::Instant;

use eframe::egui;

use crate::fastflags::manager::FastFlagManager;
use crate::ui::app::MainWindow;

impl MainWindow {
    pub(in crate::ui) fn render_active_overrides_inspector(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                let toggle_lbl = if self.qol.inspector_open {
                    "[-] Hide Active FastFlags Override Table"
                } else {
                    "[+] Inspect / Remove Individual Flags in Table"
                };
                if ui.small_button(toggle_lbl).clicked() {
                    self.qol.inspector_open = !self.qol.inspector_open;
                }
                ui.weak("Filter active keys visually and remove individual overrides without editing raw JSON.");
            });

            if !self.qol.inspector_open {
                return;
            }

            ui.add_space(4.0);
            let cleaned = FastFlagManager::strip_json_comments(&self.flags_editor_text);
            let parsed = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&cleaned);
            let Ok(mut map) = parsed else {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 115, 115),
                    "Fix JSON syntax in the editor below before inspecting individual keys.",
                );
                return;
            };

            ui.horizontal_wrapped(|ui| {
                ui.label("Filter Active Keys:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.qol.inspector_filter)
                        .id(egui::Id::new("flags_inspector_filter_input"))
                        .hint_text("Type key name (e.g. D3D11, Fps, Render)...")
                        .desired_width(220.0),
                );
                if !self.qol.inspector_filter.is_empty() && ui.small_button("Clear").clicked() {
                    self.qol.inspector_filter.clear();
                }
                ui.weak(format!("{} active override(s)", map.len()));
            });

            let filter_q = self.qol.inspector_filter.trim().to_ascii_lowercase();
            let mut rows: BTreeMap<String, (String, &'static str)> = BTreeMap::new();
            for (k, v) in &map {
                if !filter_q.is_empty() && !k.to_ascii_lowercase().contains(&filter_q) {
                    continue;
                }
                let sec = FastFlagManager::classify_flag_section(k).title();
                let val_str = match v {
                    serde_json::Value::String(s) => format!("\"{}\"", s),
                    other => other.to_string(),
                };
                rows.insert(k.clone(), (val_str, sec));
            }

            ui.add_space(4.0);
            let mut key_to_remove: Option<String> = None;
            egui::ScrollArea::vertical()
                .id_salt("fastflags_active_inspector_scroll")
                .max_height(170.0)
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .show(ui, |ui| {
                    if rows.is_empty() {
                        ui.weak("No matching active FastFlags found.");
                    } else {
                        egui::Grid::new("active_overrides_inspector_grid")
                            .num_columns(4)
                            .spacing([12.0, 4.0])
                            .striped(true)
                            .show(ui, |ui| {
                                for (k, (val_str, sec)) in &rows {
                                    ui.monospace(
                                        egui::RichText::new(k)
                                            .size(11.0)
                                            .color(egui::Color32::from_rgb(225, 232, 245)),
                                    );
                                    ui.monospace(
                                        egui::RichText::new(val_str)
                                            .size(11.0)
                                            .color(egui::Color32::from_rgb(0, 215, 255)),
                                    );
                                    ui.weak(*sec);
                                    if ui
                                        .small_button("[x] Remove")
                                        .on_hover_text(format!("Remove '{}' from editor JSON", k))
                                        .clicked()
                                    {
                                        key_to_remove = Some(k.clone());
                                    }
                                    ui.end_row();
                                }
                            });
                    }
                });

            if let Some(rm_key) = key_to_remove {
                map.remove(&rm_key);
                let formatted = FastFlagManager::format_flags_map_categorized(&map);
                self.record_active_flags_mutation(formatted);
                self.flags_syntax_error = None;
                self.sync_and_autosave_live_editor();
                self.status_msg = Some((
                    format!("Removed FastFlag '{}' from editor.", rm_key),
                    false,
                    Instant::now(),
                ));
            }
        });
    }
}
