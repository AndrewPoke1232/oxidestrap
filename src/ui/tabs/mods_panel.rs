use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;

use crate::config::{
    CursorHotspotMode, CursorRole, CursorSlotConfig, CursorTheme, CustomCursorTheme,
};
use crate::launcher::cleaner::RobloxCleaner;
use crate::mods::asset_manager::AssetModManager;
use crate::mods::cursor_decoder;
use crate::mods::cursor_studio::{
    self, CanvasTransform, CursorMakerAnimation, CursorMakerMode, CursorMakerShape,
    CursorMakerSpec, CURSOR_MAKER_DRAW_GRID,
};
use crate::ui::app::MainWindow;
use crate::ui::i18n::{effective_language, tr_owned, tr_str, AppLanguage};
use crate::ui::icons::{
    icon_button, icon_heading, icon_small_button, icon_subtab_button, paint_ui_icon, UiIcon,
};
use crate::ui::style::StyleManager;
use crate::ui::themes::{relative_luminance, ThemePalette};

const MAX_CURSOR_PREVIEW_DIM: u32 = 128;
const CURSOR_STAT_CACHE_TTL: Duration = Duration::from_secs(1);
const CURSOR_STAT_CACHE_MAX_ENTRIES: usize = 32;

thread_local! {
    static CURSOR_STAT_CACHE: RefCell<HashMap<PathBuf, (Instant, String)>> =
        RefCell::new(HashMap::new());
}

fn cached_cursor_file_meta_sig(path: &Path) -> String {
    CURSOR_STAT_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some((checked_at, sig)) = cache.get(path) {
            if checked_at.elapsed() < CURSOR_STAT_CACHE_TTL {
                return sig.clone();
            }
        }
        let sig = std::fs::metadata(path)
            .ok()
            .map(|m| {
                let secs = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                format!("{}:{}", m.len(), secs)
            })
            .unwrap_or_default();
        if cache.len() >= CURSOR_STAT_CACHE_MAX_ENTRIES {
            cache.retain(|_, (ts, _)| ts.elapsed() < CURSOR_STAT_CACHE_TTL);
            if cache.len() >= CURSOR_STAT_CACHE_MAX_ENTRIES {
                cache.clear();
            }
        }
        cache.insert(path.to_path_buf(), (Instant::now(), sig.clone()));
        sig
    })
}

fn invalidate_cursor_stat_cache() {
    CURSOR_STAT_CACHE.with(|cell| {
        cell.borrow_mut().clear();
    });
}

fn build_preview_color_image(frame: &cursor_decoder::DecodedCursorFrame) -> Arc<egui::ColorImage> {
    let fw = frame.width.max(1);
    let fh = frame.height.max(1);
    let max_side = fw.max(fh);
    if max_side > MAX_CURSOR_PREVIEW_DIM {
        if let Some(rgba_img) = image::RgbaImage::from_raw(fw, fh, frame.rgba.clone()) {
            let scale = (MAX_CURSOR_PREVIEW_DIM as f32) / (max_side as f32);
            let nw = ((fw as f32) * scale).round().max(1.0) as u32;
            let nh = ((fh as f32) * scale).round().max(1.0) as u32;
            let resized = image::DynamicImage::ImageRgba8(rgba_img)
                .resize_exact(nw, nh, image::imageops::FilterType::Triangle)
                .to_rgba8();
            let (rw, rh) = resized.dimensions();
            return Arc::new(egui::ColorImage::from_rgba_unmultiplied(
                [rw as usize, rh as usize],
                resized.as_raw(),
            ));
        }
    }
    Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [fw as usize, fh as usize],
        &frame.rgba,
    ))
}

pub(in crate::ui) struct DecodedPreviewFrame {
    pub width: u32,
    pub height: u32,
    pub delay_ms: u32,
    pub native_hotspot: Option<(u16, u16)>,
    pub auto_hotspot_px: (u32, u32),
    pub image: Arc<egui::ColorImage>,
}

pub(in crate::ui) struct CursorPreviewData {
    pub format_label: String,
    pub source_label: String,
    pub is_animated: bool,
    pub theme_has_overlay: bool,
    pub frames: Vec<DecodedPreviewFrame>,
    pub tex: egui::TextureHandle,
    pub last_uploaded_frame_idx: usize,
    pub anim_playing: bool,
    pub anim_idx: usize,
    pub anim_last_step: Instant,
    pub test_clicks: u32,
    pub last_test_click: Option<Instant>,
}

pub(in crate::ui) struct CursorMakerPreviewCache {
    pub sig: String,
    pub frames: Vec<Arc<egui::ColorImage>>,
    pub tex: egui::TextureHandle,
    pub last_uploaded_frame_idx: usize,
    pub anim_idx: usize,
    pub anim_last_step: Instant,
}

fn push_maker_undo(stack: &mut Vec<String>, current_rle: &str) {
    if stack.last().map(|s| s.as_str()) == Some(current_rle) {
        return;
    }
    stack.push(current_rle.to_string());
    if stack.len() > 24 {
        stack.remove(0);
    }
}

fn next_surprise_seed() -> u64 {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    now ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn render_maker_color_swatches(
    ui: &mut egui::Ui,
    ui_lang: AppLanguage,
    palette: &ThemePalette,
    color_rgb: &mut [u8; 3],
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(tr_str(ui_lang, "Color:")).size(11.0));
        for (name, rgb) in CursorMakerSpec::COLOR_SWATCHES {
            let col = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let selected = *color_rgb == rgb;
            let text_col =
                if (rgb[0] as u32 * 299 + rgb[1] as u32 * 587 + rgb[2] as u32 * 114) / 1000 > 140 {
                    egui::Color32::from_rgb(16, 20, 28)
                } else {
                    egui::Color32::WHITE
                };
            let btn = egui::Button::new(
                egui::RichText::new(tr_str(ui_lang, name))
                    .size(10.5)
                    .color(text_col),
            )
            .fill(col)
            .stroke(if selected {
                egui::Stroke::new(2.0_f32, egui::Color32::WHITE)
            } else {
                egui::Stroke::new(1.0_f32, palette.card_border)
            });
            if ui.add(btn).clicked() {
                *color_rgb = rgb;
            }
        }
        ui.label(
            egui::RichText::new(tr_str(ui_lang, "Custom:"))
                .size(10.5)
                .color(palette.text_muted),
        );
        ui.color_edit_button_srgb(color_rgb);
    });
}

fn render_maker_outline_row(
    ui: &mut egui::Ui,
    ui_lang: AppLanguage,
    palette: &ThemePalette,
    spec: &mut CursorMakerSpec,
) {
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(
            &mut spec.outline,
            tr_str(ui_lang, "Outline (easier to see on bright maps)"),
        );
        if spec.outline {
            ui.add(
                egui::Slider::new(&mut spec.outline_thickness, 1..=3)
                    .text(tr_str(ui_lang, "Width"))
                    .suffix(" px"),
            );
            ui.label(
                egui::RichText::new(tr_str(ui_lang, "Outline Color:"))
                    .size(10.5)
                    .color(palette.text_muted),
            );
            ui.color_edit_button_srgb(&mut spec.outline_rgb);
        }
    });
}

fn render_maker_glow_row(
    ui: &mut egui::Ui,
    ui_lang: AppLanguage,
    palette: &ThemePalette,
    spec: &mut CursorMakerSpec,
) {
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut spec.glow_enabled, tr_str(ui_lang, "Soft Neon Glow"));
        if spec.glow_enabled {
            ui.add(
                egui::Slider::new(&mut spec.glow_size, 2..=10)
                    .text(tr_str(ui_lang, "Size"))
                    .suffix(" px"),
            );
            ui.label(
                egui::RichText::new(tr_str(ui_lang, "Glow Color:"))
                    .size(10.5)
                    .color(palette.text_muted),
            );
            ui.color_edit_button_srgb(&mut spec.glow_color_rgb);
        }
    });
}

fn render_maker_animation_step(
    ui: &mut egui::Ui,
    ui_lang: AppLanguage,
    palette: &ThemePalette,
    spec: &mut CursorMakerSpec,
) {
    ui.label(
        egui::RichText::new(tr_str(ui_lang, "Step 3: Animate It (Optional)"))
            .strong()
            .size(11.5),
    );
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        for anim in CursorMakerAnimation::ALL {
            ui.selectable_value(&mut spec.animation, anim, tr_str(ui_lang, anim.label()))
                .on_hover_text(tr_str(ui_lang, anim.hint()));
        }
    });
    ui.label(
        egui::RichText::new(tr_str(ui_lang, spec.animation.hint()))
            .size(10.5)
            .color(palette.text_muted),
    );

    if spec.mode == CursorMakerMode::FreehandDraw
        && matches!(
            spec.animation,
            CursorMakerAnimation::ColorWave | CursorMakerAnimation::OrbitSpark
        )
    {
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr_str(ui_lang, "Effect Accent Color:"))
                    .size(10.5)
                    .color(palette.text_muted),
            );
            ui.color_edit_button_srgb(&mut spec.secondary_color_rgb);
        });
    }

    if spec.is_animated() {
        ui.add_space(4.0);
        ui.add(
            egui::Slider::new(&mut spec.anim_speed, 0.5..=2.5)
                .step_by(0.1)
                .text(tr_str(ui_lang, "Animation Speed"))
                .suffix("x"),
        );
        if spec.animation.uses_strength() {
            let mut strength_pct = (spec.anim_strength * 100.0).round().clamp(20.0, 150.0) as u32;
            if ui
                .add(
                    egui::Slider::new(&mut strength_pct, 20..=150)
                        .text(tr_str(ui_lang, "Effect Strength"))
                        .suffix("%"),
                )
                .changed()
            {
                spec.anim_strength = (strength_pct as f32) / 100.0;
            }
        }
    }
}

impl MainWindow {
    /// Handle file drops anywhere on the Mods & Assets tab by routing to Mod Packs automatically.
    pub(in crate::ui) fn handle_mods_tab_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped_files = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped_files.is_empty() {
            self.qol.mods_sub_tab = crate::ui::tabs::ModsSubTab::ModPacks;
            self.handle_mods_dropped_files(&dropped_files);
        }
    }

    pub(in crate::ui) fn render_cursor_theme_section(&mut self, ui: &mut egui::Ui) {
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);

        // --- Mouse Cursor Customization ---
        let prev_cursor_theme = self.config.cursor_theme.clone();
        let prev_cursor_path = self.config.custom_cursor_path.clone();
        let prev_cursor_overlay = self.config.monitor_hz_cursor_overlay;
        let prev_hotspot_mode = self.config.custom_cursor_hotspot_mode;
        let prev_hotspot_x = self.config.custom_cursor_hotspot_x;
        let prev_hotspot_y = self.config.custom_cursor_hotspot_y;
        let prev_size_px = self.config.custom_cursor_size_px;
        let prev_frame_idx = self.config.custom_cursor_frame_index;
        let prev_active_cursor_theme_id = self.config.active_custom_cursor_theme_id.clone();
        let mut cursor_themes_changed = false;

        StyleManager::card_frame(&palette).show(ui, |ui| {
            icon_heading(
                ui,
                &palette,
                UiIcon::Cursor,
                tr_str(ui_lang, "In-Game Mouse Cursor Theme"),
            );
            ui.add_space(4.0);
            ui.label(tr_str(
                ui_lang,
                "Customize Roblox's keyboard/mouse cursors cleanly with automatic vanilla backup & restore, including saved multi-state cursor themes that switch live on Hover/ClickDetector, Grab, Text I-Beam, and ShiftLock.",
            ));
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Default,
                    tr_str(ui_lang, "Default (Vanilla Roblox)"),
                );
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Classic2006,
                    tr_str(ui_lang, "Classic 2006 Arrow"),
                );
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Classic2013,
                    tr_str(ui_lang, "Classic 2013-2021 (Angular)"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Authentic 2013-2021 vanilla Roblox dark-gray angular pointer (ArrowCursor & ArrowFarCursor) - the iconic 2019-era Roblox cursor.",
                ));
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Classic2013HighContrast,
                    tr_str(ui_lang, "Legacy High-Contrast Angular"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Authentic legacy Roblox pure black & pure white high-contrast angular pointer (advCursor-default & advCursor-white).",
                ));
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Crosshair,
                    tr_str(ui_lang, "Precision Cyan Crosshair"),
                );
                ui.radio_value(
                    &mut self.config.cursor_theme,
                    CursorTheme::Custom,
                    tr_str(ui_lang, "Custom Cursor (.cur, .ani, .gif, .png, .ico)"),
                );
            });

            if self.config.cursor_theme == CursorTheme::Custom {
                // Keep active theme ID valid if a theme was removed externally
                if let Some(ref aid) = self.config.active_custom_cursor_theme_id {
                    if !self.config.custom_cursor_themes.iter().any(|t| &t.id == aid) {
                        self.config.active_custom_cursor_theme_id = None;
                    }
                }
                if self.config.active_custom_cursor_theme_id.is_none() {
                    self.qol.selected_cursor_role = CursorRole::Normal;
                }

                ui.add_space(6.0);
                // --- Saved Multi-State Cursor Themes Row ---
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "Cursor Theme:"))
                            .strong()
                            .size(11.5),
                    );
                    let selected_label = self
                        .config
                        .active_custom_cursor_theme()
                        .map(|t| t.name.clone())
                        .unwrap_or_else(|| tr_str(ui_lang, "Single File (Quick)").to_string());
                    egui::ComboBox::from_id_salt("custom_cursor_theme_selector")
                        .selected_text(selected_label)
                        .width(180.0)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_value(
                                    &mut self.config.active_custom_cursor_theme_id,
                                    None,
                                    tr_str(ui_lang, "Single File (Quick)"),
                                )
                                .clicked()
                            {
                                self.qol.selected_cursor_role = CursorRole::Normal;
                            }
                            let theme_choices: Vec<(String, String)> = self
                                .config
                                .custom_cursor_themes
                                .iter()
                                .map(|t| (t.id.clone(), t.name.clone()))
                                .collect();
                            for (tid, tname) in theme_choices {
                                ui.selectable_value(
                                    &mut self.config.active_custom_cursor_theme_id,
                                    Some(tid),
                                    tname,
                                );
                            }
                        });

                    if icon_button(
                        ui,
                        &palette,
                        UiIcon::Plus,
                        tr_str(ui_lang, "New Multi-State Theme"),
                    )
                    .on_hover_text(tr_str(
                        ui_lang,
                        "Create a saved cursor theme with separate icons/animations for Normal, Hover/ClickDetector, Grab, Text I-Beam, and ShiftLock",
                    ))
                    .clicked()
                    {
                        let default_name = format!(
                            "Cursor Theme {}",
                            self.config.custom_cursor_themes.len() + 1
                        );
                        let mut theme = CustomCursorTheme::new_named(&default_name);
                        // Seed Normal slot from existing quick custom cursor if present
                        if let Some(ref existing) = self.config.custom_cursor_path {
                            let p = std::path::Path::new(existing);
                            if p.is_file() {
                                let stored = crate::config::import_cursor_file_for_theme(p)
                                    .unwrap_or_else(|_| existing.clone());
                                theme.normal = CursorSlotConfig {
                                    path: Some(stored),
                                    hotspot_mode: self.config.custom_cursor_hotspot_mode,
                                    hotspot_x: self.config.custom_cursor_hotspot_x,
                                    hotspot_y: self.config.custom_cursor_hotspot_y,
                                    size_px: self.config.custom_cursor_size_px,
                                    frame_index: self.config.custom_cursor_frame_index,
                                };
                            }
                        }
                        let new_id = theme.id.clone();
                        self.config.custom_cursor_themes.push(theme);
                        self.config.active_custom_cursor_theme_id = Some(new_id);
                        self.qol.selected_cursor_role = CursorRole::Normal;
                        cursor_themes_changed = true;
                        invalidate_cursor_stat_cache();
                    }

                    if let Some(active_id) = self.config.active_custom_cursor_theme_id.clone() {
                        if let Some(idx) = self
                            .config
                            .custom_cursor_themes
                            .iter()
                            .position(|t| t.id == active_id)
                        {
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Name:"))
                                    .size(11.0)
                                    .color(palette.text_muted),
                            );
                            let rename_w = ui.available_width().clamp(90.0, 135.0);
                            let rename_resp = ui.add(
                                egui::TextEdit::singleline(
                                    &mut self.config.custom_cursor_themes[idx].name,
                                )
                                .desired_width(rename_w)
                                .hint_text(tr_str(ui_lang, "Theme Name")),
                            );
                            if rename_resp.changed() {
                                self.user_mutated_config_or_flags = true;
                                self.qol.cursor_rename_dirty_since = Some(Instant::now());
                                ui.ctx().request_repaint_after(Duration::from_millis(360));
                            }
                            if self.qol.cursor_rename_dirty_since.is_some()
                                && (rename_resp.lost_focus()
                                    || (rename_resp.has_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                    || self
                                        .qol
                                        .cursor_rename_dirty_since
                                        .map_or(false, |t| t.elapsed() >= Duration::from_millis(350)))
                            {
                                self.qol.cursor_rename_dirty_since = None;
                                cursor_themes_changed = true;
                            }
                            if icon_small_button(
                                ui,
                                UiIcon::Trash,
                                egui::Color32::from_rgb(255, 115, 115),
                                tr_str(ui_lang, "Delete Theme"),
                            )
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Remove this saved custom cursor theme",
                            ))
                            .clicked()
                            {
                                self.config.custom_cursor_themes.remove(idx);
                                self.config.active_custom_cursor_theme_id = self
                                    .config
                                    .custom_cursor_themes
                                    .first()
                                    .map(|t| t.id.clone());
                                self.qol.selected_cursor_role = CursorRole::Normal;
                                cursor_themes_changed = true;
                                invalidate_cursor_stat_cache();
                            }
                        }
                    }

                    if icon_button(
                        ui,
                        &palette,
                        UiIcon::Refresh,
                        tr_str(ui_lang, "Reset to Vanilla Cursor"),
                    )
                    .clicked()
                    {
                        self.config.cursor_theme = CursorTheme::Default;
                        self.config.active_custom_cursor_theme_id = None;
                        self.config.custom_cursor_path = None;
                        self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Auto;
                        self.config.custom_cursor_hotspot_x = 0.0;
                        self.config.custom_cursor_hotspot_y = 0.0;
                        self.config.custom_cursor_size_px = 0;
                        self.config.custom_cursor_frame_index = 0;
                        self.qol.selected_cursor_role = CursorRole::Normal;
                    }
                });

                // --- Per-Role Slot Tabs (Saved Theme) vs Single-File Browse ---
                if let Some(active_id) = self.config.active_custom_cursor_theme_id.clone() {
                    if let Some(idx) = self
                        .config
                        .custom_cursor_themes
                        .iter()
                        .position(|t| t.id == active_id)
                    {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            for role in CursorRole::ALL {
                                let slot_path = self.config.custom_cursor_themes[idx]
                                    .slot(role)
                                    .path
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty());
                                let (role_icon, suffix) = match slot_path {
                                    Some(p) => {
                                        let lower = p.to_ascii_lowercase();
                                        if lower.ends_with(".ani") || lower.ends_with(".gif") {
                                            (UiIcon::Sparkles, " (GIF/ANI)")
                                        } else {
                                            (UiIcon::Check, "")
                                        }
                                    }
                                    None => (UiIcon::Cursor, ""),
                                };
                                let tab_text =
                                    format!("{}{}", tr_str(ui_lang, role.label()), suffix);
                                let selected = self.qol.selected_cursor_role == role;
                                if icon_subtab_button(ui, &palette, selected, role_icon, &tab_text)
                                    .on_hover_text(tr_str(ui_lang, role.hint()))
                                    .clicked()
                                {
                                    self.qol.selected_cursor_role = role;
                                }
                            }
                        });

                        let role = self.qol.selected_cursor_role;
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(tr_str(ui_lang, role.hint()))
                                .size(10.5)
                                .color(palette.text_muted),
                        );
                        ui.add_space(4.0);

                        let slot_has_path =
                            self.config.custom_cursor_themes[idx].slot(role).has_path();
                        ui.horizontal_wrapped(|ui| {
                            let browse_lbl = tr_owned(
                                ui_lang,
                                &format!(
                                    "Browse {} File (.cur, .ani, .gif, .png, .ico)...",
                                    tr_str(ui_lang, role.label())
                                ),
                            );
                            if icon_button(ui, &palette, UiIcon::Download, &browse_lbl).clicked() {
                                if let Some(p) = super::pick_cursor_file() {
                                    match crate::config::import_cursor_file_for_theme(&p) {
                                        Ok(rel_name) => {
                                            let slot = self.config.custom_cursor_themes[idx]
                                                .slot_mut(role);
                                            slot.path = Some(rel_name);
                                            slot.hotspot_mode = CursorHotspotMode::Auto;
                                            slot.hotspot_x = 0.0;
                                            slot.hotspot_y = 0.0;
                                            slot.frame_index = 0;
                                            cursor_themes_changed = true;
                                            invalidate_cursor_stat_cache();
                                        }
                                        Err(e) => {
                                            self.status_msg = Some((e, true, Instant::now()));
                                        }
                                    }
                                }
                            }
                            if slot_has_path
                                && icon_small_button(
                                    ui,
                                    UiIcon::Close,
                                    egui::Color32::from_rgb(255, 115, 115),
                                    tr_str(ui_lang, "Clear Slot"),
                                )
                                .clicked()
                            {
                                *self.config.custom_cursor_themes[idx].slot_mut(role) =
                                    CursorSlotConfig::default();
                                cursor_themes_changed = true;
                                invalidate_cursor_stat_cache();
                            }
                        });

                        if let Some(ref p) = self.config.custom_cursor_themes[idx].slot(role).path {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(tr_owned(
                                        ui_lang,
                                        &format!("{} File:", tr_str(ui_lang, role.label())),
                                    ))
                                    .strong()
                                    .size(11.0),
                                );
                                ui.add(
                                    egui::Label::new(egui::RichText::new(p).monospace().size(10.5))
                                        .wrap(),
                                );
                            });
                        } else if role == CursorRole::Normal {
                            ui.horizontal_wrapped(|ui| {
                                let (w_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(13.0, 13.0),
                                    egui::Sense::hover(),
                                );
                                if ui.is_rect_visible(w_rect) {
                                    paint_ui_icon(
                                        ui.painter(),
                                        w_rect,
                                        UiIcon::Warning,
                                        egui::Color32::YELLOW,
                                    );
                                }
                                ui.colored_label(
                                    egui::Color32::YELLOW,
                                    tr_str(
                                        ui_lang,
                                        "Pick a Normal cursor file above, or select Hover/Grab/I-Beam/ShiftLock tabs to customize specific states.",
                                    ),
                                );
                            });
                        } else {
                            ui.label(
                                egui::RichText::new(tr_owned(
                                    ui_lang,
                                    &format!(
                                        "Optional: Leave {} empty to keep default behavior, or pick a .cur/.ani/.gif/.png/.ico to switch cursor live in-game.",
                                        tr_str(ui_lang, role.label())
                                    ),
                                ))
                                .size(10.5)
                                .color(palette.text_muted),
                            );
                        }
                    }
                } else {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if icon_button(
                            ui,
                            &palette,
                            UiIcon::Download,
                            tr_str(ui_lang, "Browse Cursor File (.cur, .ani, .gif, .png, .ico)..."),
                        )
                        .clicked()
                        {
                            if let Some(p) = super::pick_cursor_file() {
                                self.config.custom_cursor_path =
                                    Some(p.to_string_lossy().to_string());
                                self.config.cursor_theme = CursorTheme::Custom;
                                self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Auto;
                                self.config.custom_cursor_frame_index = 0;
                                invalidate_cursor_stat_cache();
                            }
                        }
                    });
                    if let Some(ref p) = self.config.custom_cursor_path {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Selected Cursor File:"))
                                    .strong()
                                    .size(11.0),
                            );
                            ui.add(
                                egui::Label::new(egui::RichText::new(p).monospace().size(10.5))
                                    .wrap(),
                            );
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            let (w_rect, _) = ui.allocate_exact_size(
                                egui::vec2(13.0, 13.0),
                                egui::Sense::hover(),
                            );
                            if ui.is_rect_visible(w_rect) {
                                paint_ui_icon(
                                    ui.painter(),
                                    w_rect,
                                    UiIcon::Warning,
                                    egui::Color32::YELLOW,
                                );
                            }
                            ui.colored_label(
                                egui::Color32::YELLOW,
                                tr_str(
                                    ui_lang,
                                    "Click 'Browse Cursor File...' above to pick a .cur, .ani, .gif, .png, .ico, .webp, or .jpg cursor, or click 'New Multi-State Theme' for Hover/ClickDetector & ShiftLock icons.",
                                ),
                            );
                        });
                    }
                }
            } else {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if icon_button(
                        ui,
                        &palette,
                        UiIcon::Download,
                        tr_str(ui_lang, "Browse Cursor File (.cur, .ani, .gif, .png, .ico)..."),
                    )
                    .clicked()
                    {
                        if let Some(p) = super::pick_cursor_file() {
                            self.config.custom_cursor_path = Some(p.to_string_lossy().to_string());
                            self.config.active_custom_cursor_theme_id = None;
                            self.config.cursor_theme = CursorTheme::Custom;
                            self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Auto;
                            self.config.custom_cursor_frame_index = 0;
                            invalidate_cursor_stat_cache();
                        }
                    }
                    if self.config.cursor_theme != CursorTheme::Default
                        && icon_button(
                            ui,
                            &palette,
                            UiIcon::Refresh,
                            tr_str(ui_lang, "Reset to Vanilla Cursor"),
                        )
                        .clicked()
                    {
                        self.config.cursor_theme = CursorTheme::Default;
                        self.config.active_custom_cursor_theme_id = None;
                        self.config.custom_cursor_path = None;
                        self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Auto;
                        self.config.custom_cursor_hotspot_x = 0.0;
                        self.config.custom_cursor_hotspot_y = 0.0;
                        self.config.custom_cursor_size_px = 0;
                        self.config.custom_cursor_frame_index = 0;
                    }
                });
            }

            // Deterministic Built-In Cursor & Crosshair Maker (static PNG or animated GIF)
            ui.add_space(8.0);
            if Self::render_cursor_maker_card(self, ui) {
                cursor_themes_changed = true;
            }

            // Live Visual Cursor Preview, Interactive Click-Point (Hotspot) Adjuster & Click-Test Pads
            ui.add_space(8.0);
            if Self::render_cursor_live_preview(self, ui) {
                cursor_themes_changed = true;
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            ui.checkbox(
                &mut self.config.monitor_hz_cursor_overlay,
                tr_str(
                    ui_lang,
                    "Roblox Studio Monitor-Hz Cursor Overlay (Experimental - Smooth Studio Viewport Cursor)",
                ),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Roblox Studio only (regular Roblox Player already paces its cursor natively). Draws the cursor (including live animated .ani and .gif cursors with your exact hotspot) inside a click-through DWM VBlank-synced overlay at your monitor's full refresh rate (60-360+ Hz) whenever Studio hides the OS cursor inside Play-Solo / Run 3D viewports, even if viewport FPS drops to 20-30 FPS. Stays visible and pinned smoothly during Right-Click camera orbit (LockCurrentPosition), follows free right-click drags, and stays hidden over Studio UI panels (Ribbon, Explorer, Properties, Script Editor, Edit mode), Shift-Lock, and First-Person. Note: pure external Win32 mode cannot detect custom script MouseIcon overrides (if a script changes Mouse.Icon to a custom rbxassetid:// image, toggle this off or use SystemCursors). Takes full effect on next Roblox Studio launch.",
            ));
            ui.label(
                egui::RichText::new(tr_str(
                    ui_lang,
                    "Experimental (Roblox Studio only, external Win32): decouples Studio Play-Solo viewport cursor motion from low viewport FPS synced to monitor Hz (zero hooks, zero Studio plugins) and plays animated .ani/.gif custom cursors live.",
                ))
                .size(10.5)
                .color(palette.text_muted),
            );
        });

        let cursor_changed = self.config.cursor_theme != prev_cursor_theme
            || self.config.custom_cursor_path != prev_cursor_path
            || self.config.monitor_hz_cursor_overlay != prev_cursor_overlay
            || self.config.custom_cursor_hotspot_mode != prev_hotspot_mode
            || (self.config.custom_cursor_hotspot_x - prev_hotspot_x).abs() > 1e-5
            || (self.config.custom_cursor_hotspot_y - prev_hotspot_y).abs() > 1e-5
            || self.config.custom_cursor_size_px != prev_size_px
            || self.config.custom_cursor_frame_index != prev_frame_idx
            || self.config.active_custom_cursor_theme_id != prev_active_cursor_theme_id
            || cursor_themes_changed;

        if cursor_changed {
            self.qol.cursor_config_dirty = true;
        }

        // Flush config & re-bake Roblox ArrowCursor.png once pointer drag finishes (avoids disk spam while dragging)
        let pointer_down = ui.ctx().input(|i| i.pointer.any_down());
        if self.qol.cursor_config_dirty && !pointer_down {
            self.qol.cursor_config_dirty = false;
            self.save_config_if_autosave();
            let studio_res = AssetModManager::sync_studio_cursor_overlay_to_installed(&self.config);
            let player_res = AssetModManager::apply_cursor_theme_to_installed(&self.config);
            match (player_res, studio_res) {
                (Ok(_), Ok(_)) => {
                    self.status_msg = Some((
                        if self.config.monitor_hz_cursor_overlay != prev_cursor_overlay {
                            if self.config.monitor_hz_cursor_overlay {
                                tr_str(
                                    ui_lang,
                                    "Enabled Roblox Studio Monitor-Hz Cursor Overlay (applies on next Studio launch)!",
                                )
                                .to_string()
                            } else {
                                tr_str(
                                    ui_lang,
                                    "Disabled Roblox Studio Monitor-Hz Cursor Overlay and restored vanilla Studio cursors!",
                                )
                                .to_string()
                            }
                        } else {
                            tr_str(
                                ui_lang,
                                "Cursor theme & click-point hotspot synced to Roblox client!",
                            )
                            .to_string()
                        },
                        false,
                        Instant::now(),
                    ));
                }
                (Err(e), _) | (_, Err(e)) => {
                    self.status_msg = Some((
                        tr_owned(
                            ui_lang,
                            &format!("Cursor setting saved (applies on next launch: {})", e),
                        ),
                        false,
                        Instant::now(),
                    ));
                }
            }
        }
    }

    pub(in crate::ui) fn render_mod_packs_section(&mut self, ui: &mut egui::Ui) {
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);

        // --- Custom Mod Directory & Modular Mod Packs Manager ---
        StyleManager::card_frame(&palette).show(ui, |ui| {
            icon_heading(
                ui,
                &palette,
                UiIcon::FolderClean,
                tr_str(ui_lang, "Custom Mod Directory"),
            );
            ui.add_space(4.0);
            ui.label(tr_str(
                ui_lang,
                "Drop custom textures, fonts, sounds, cursors, or .zip mod packs anywhere on the Mods & Assets tab or OxideStrap mods folder to have them automatically installed and mirrored into Roblox on launch.",
            ));
            ui.add_space(6.0);
            if icon_button(
                ui,
                &palette,
                UiIcon::FolderClean,
                tr_str(ui_lang, "Open Mods Folder"),
            )
            .clicked()
            {
                if let Err(e) = AssetModManager::open_mods_folder() {
                    self.status_msg = Some((e, true, Instant::now()));
                }
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(tr_str(
                    ui_lang,
                    "Note: Custom fonts, sounds, and cursors configured in the other sub-tabs are managed automatically without manual file copying.",
                ))
                .size(11.0)
                .color(palette.text_muted),
            );
        });

        ui.add_space(12.0);
        let pointer_down = ui.ctx().input(|i| i.pointer.any_down());
        if !pointer_down
            && self
                .mod_packs_cache
                .2
                .map_or(true, |t| t.elapsed() >= Duration::from_secs(5))
        {
            let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
            self.mod_packs_cache = (packs, conflicts, Some(Instant::now()));
        }

        let is_hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());

        let group_stroke = if is_hovering_files {
            egui::Stroke::new(1.5_f32, palette.accent_primary)
        } else {
            egui::Stroke::new(1.0_f32, palette.card_border)
        };

        StyleManager::card_frame(&palette)
            .stroke(group_stroke)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (pkg_rect, _) =
                        ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    if ui.is_rect_visible(pkg_rect) {
                        paint_ui_icon(
                            ui.painter(),
                            pkg_rect,
                            UiIcon::Package,
                            palette.accent_primary,
                        );
                    }
                    ui.label(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "Toggleable Mod Packs & Conflict Checker",
                        ))
                        .strong()
                        .size(13.5)
                        .color(palette.accent_primary),
                    );
                    if icon_small_button(
                        ui,
                        UiIcon::Package,
                        palette.accent_primary,
                        tr_str(ui_lang, "Import .zip Pack..."),
                    )
                    .clicked()
                    {
                        if let Some(zip_path) = super::pick_mod_pack_zip_file() {
                            match AssetModManager::import_mod_pack_from_zip(&zip_path) {
                                Ok(pack) => {
                                    self.refresh_mod_packs_after_mutation(Some(tr_owned(
                                        ui_lang,
                                        &format!(
                                            "Imported mod pack '{}' ({} file(s)).",
                                            pack.name, pack.file_count
                                        ),
                                    )));
                                }
                                Err(e) => {
                                    self.status_msg = Some((e, true, Instant::now()));
                                }
                            }
                        }
                    }
                    if icon_small_button(
                        ui,
                        UiIcon::Refresh,
                        palette.accent_secondary,
                        tr_str(ui_lang, "Rescan Packs"),
                    )
                    .clicked()
                    {
                        let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
                        self.mod_packs_cache = (packs, conflicts, Some(Instant::now()));
                    }
                    if icon_small_button(
                        ui,
                        UiIcon::FolderClean,
                        palette.accent_secondary,
                        tr_str(ui_lang, "Open Mod Packs Folder"),
                    )
                    .clicked()
                    {
                        let dir = crate::config::Paths::mod_packs_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = open::that(dir);
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(tr_str(
                        ui_lang,
                        "Organize custom skyboxes, textures, sounds, and UI files as independent folders under mods/packs/<PackName>/, reorder priority (#1 wins conflicts), or drag & drop .zip packs, folders, or asset files here.",
                    ))
                    .size(11.0)
                    .color(palette.text_muted),
                );

                if is_hovering_files {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        let (dl_rect, _) =
                            ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                        if ui.is_rect_visible(dl_rect) {
                            paint_ui_icon(
                                ui.painter(),
                                dl_rect,
                                UiIcon::Download,
                                palette.accent_primary,
                            );
                        }
                        ui.colored_label(
                            palette.accent_primary,
                            tr_str(
                                ui_lang,
                                "Drop Here: Release .zip mod pack, folder, or asset files to install into mods/packs/",
                            ),
                        );
                    });
                }

                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    let pack_name_w = ui.available_width().clamp(120.0, 220.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_mod_pack_name_input)
                            .hint_text(tr_str(
                                ui_lang,
                                "New pack folder name (e.g. DarkSkyPack)...",
                            ))
                            .desired_width(pack_name_w),
                    );
                    if icon_small_button(
                        ui,
                        UiIcon::Plus,
                        palette.accent_primary,
                        tr_str(ui_lang, "Create Mod Pack"),
                    )
                    .clicked()
                    {
                        let raw_name = self.new_mod_pack_name_input.clone();
                        match AssetModManager::create_mod_pack(&raw_name) {
                            Ok(path) => {
                                self.new_mod_pack_name_input.clear();
                                self.refresh_mod_packs_after_mutation(Some(tr_owned(
                                    ui_lang,
                                    &format!("Created mod pack folder at {}", path.display()),
                                )));
                                let _ = open::that(&path);
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                });

                let conflicts_snapshot = self.mod_packs_cache.1.clone();
                if !conflicts_snapshot.is_empty() {
                    ui.add_space(6.0);
                    let warn_amber = egui::Color32::from_rgb(255, 190, 75);
                    ui.horizontal_wrapped(|ui| {
                        let (w_rect, _) =
                            ui.allocate_exact_size(egui::vec2(13.0, 13.0), egui::Sense::hover());
                        if ui.is_rect_visible(w_rect) {
                            paint_ui_icon(ui.painter(), w_rect, UiIcon::Warning, warn_amber);
                        }
                        ui.colored_label(
                            warn_amber,
                            tr_owned(
                                ui_lang,
                                &format!(
                                    "Asset Conflict Detected ({} overlapping file(s)) - highest priority (#1) wins:",
                                    conflicts_snapshot.len(),
                                ),
                            ),
                        );
                    });
                    for c in conflicts_snapshot.iter().take(6) {
                        let winner = c.winner().unwrap_or("Unknown");
                        let overridden: Vec<&str> =
                            c.packs.iter().skip(1).map(String::as_str).collect();
                        ui.label(
                            egui::RichText::new(tr_owned(
                                ui_lang,
                                &format!(
                                    "  {} -> Conflict Winner: {} (overrides {})",
                                    c.rel_path,
                                    winner,
                                    overridden.join(", ")
                                ),
                            ))
                            .size(11.0)
                            .color(egui::Color32::from_rgb(255, 210, 115)),
                        );
                    }
                    if conflicts_snapshot.len() > 6 {
                        ui.weak(tr_owned(
                            ui_lang,
                            &format!(
                                "  ... and {} more overlapping asset path(s).",
                                conflicts_snapshot.len() - 6
                            ),
                        ));
                    }
                }

                ui.add_space(6.0);
                let packs_snapshot = self.mod_packs_cache.0.clone();
                if packs_snapshot.is_empty() {
                    ui.weak(tr_str(
                        ui_lang,
                        "No mod packs created yet in mods/packs/. Import a .zip pack, drop files here, or create one above.",
                    ));
                } else {
                    let mut pack_toggled = false;
                    let mut pending_move: Option<(String, isize)> = None;
                    let total_packs = packs_snapshot.len();

                    for (idx, pack) in packs_snapshot.into_iter().enumerate() {
                        let mut is_enabled = pack.enabled;
                        let win_count = conflicts_snapshot
                            .iter()
                            .filter(|c| {
                                c.winner()
                                    .map_or(false, |w| w.eq_ignore_ascii_case(&pack.name))
                            })
                            .count();
                        let overridden_count = conflicts_snapshot
                            .iter()
                            .filter(|c| {
                                c.packs
                                    .iter()
                                    .skip(1)
                                    .any(|p| p.eq_ignore_ascii_case(&pack.name))
                            })
                            .count();

                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(format!("#{}", idx + 1))
                                    .strong()
                                    .color(if idx == 0 {
                                        palette.accent_primary
                                    } else {
                                        palette.text_muted
                                    }),
                            );
                            if ui
                                .checkbox(&mut is_enabled, egui::RichText::new(&pack.name).strong())
                                .changed()
                            {
                                if is_enabled {
                                    self.config
                                        .disabled_mod_packs
                                        .retain(|n| !n.eq_ignore_ascii_case(&pack.name));
                                } else if !self
                                    .config
                                    .disabled_mod_packs
                                    .iter()
                                    .any(|n| n.eq_ignore_ascii_case(&pack.name))
                                {
                                    self.config.disabled_mod_packs.push(pack.name.clone());
                                }
                                pack_toggled = true;
                            }
                            ui.weak(tr_owned(
                                ui_lang,
                                &format!(
                                    "({} file(s), {})",
                                    pack.file_count,
                                    RobloxCleaner::format_bytes(pack.total_bytes)
                                ),
                            ));
                            if win_count > 0 {
                                let ok_green = egui::Color32::from_rgb(80, 230, 140);
                                egui::Frame::none()
                                    .fill(palette.pill_bg)
                                    .stroke(egui::Stroke::new(1.0_f32, ok_green))
                                    .rounding(4.0)
                                    .inner_margin(egui::Margin::symmetric(5.0, 1.5))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 3.0;
                                            let (ic_r, _) = ui.allocate_exact_size(
                                                egui::vec2(11.0, 11.0),
                                                egui::Sense::hover(),
                                            );
                                            if ui.is_rect_visible(ic_r) {
                                                paint_ui_icon(
                                                    ui.painter(),
                                                    ic_r,
                                                    UiIcon::Check,
                                                    ok_green,
                                                );
                                            }
                                            ui.colored_label(
                                                ok_green,
                                                egui::RichText::new(tr_owned(
                                                    ui_lang,
                                                    &format!("Winner: {}", win_count),
                                                ))
                                                .size(10.5),
                                            );
                                        });
                                    });
                            }
                            if overridden_count > 0 {
                                let warn_amber = egui::Color32::from_rgb(255, 190, 75);
                                egui::Frame::none()
                                    .fill(palette.pill_bg)
                                    .stroke(egui::Stroke::new(1.0_f32, warn_amber))
                                    .rounding(4.0)
                                    .inner_margin(egui::Margin::symmetric(5.0, 1.5))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 3.0;
                                            let (ic_r, _) = ui.allocate_exact_size(
                                                egui::vec2(11.0, 11.0),
                                                egui::Sense::hover(),
                                            );
                                            if ui.is_rect_visible(ic_r) {
                                                paint_ui_icon(
                                                    ui.painter(),
                                                    ic_r,
                                                    UiIcon::Warning,
                                                    warn_amber,
                                                );
                                            }
                                            ui.colored_label(
                                                warn_amber,
                                                egui::RichText::new(tr_owned(
                                                    ui_lang,
                                                    &format!("Overridden: {}", overridden_count),
                                                ))
                                                .size(10.5),
                                            );
                                        });
                                    });
                            }
                            if ui
                                .add_enabled_ui(idx > 0, |ui| {
                                    icon_small_button(
                                        ui,
                                        UiIcon::ChevronUp,
                                        palette.accent_secondary,
                                        tr_str(ui_lang, "Move Up"),
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                pending_move = Some((pack.name.clone(), -1));
                            }
                            if ui
                                .add_enabled_ui(idx + 1 < total_packs, |ui| {
                                    icon_small_button(
                                        ui,
                                        UiIcon::ChevronDown,
                                        palette.accent_secondary,
                                        tr_str(ui_lang, "Move Down"),
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                pending_move = Some((pack.name.clone(), 1));
                            }
                        });
                    }

                    if let Some((pack_name, delta)) = pending_move {
                        if AssetModManager::move_mod_pack(&mut self.config, &pack_name, delta) {
                            let dir_label = if delta < 0 { "up" } else { "down" };
                            self.refresh_mod_packs_after_mutation(Some(tr_owned(
                                ui_lang,
                                &format!(
                                    "Moved mod pack '{}' {} in priority order.",
                                    pack_name, dir_label
                                ),
                            )));
                        }
                    } else if pack_toggled {
                        self.refresh_mod_packs_after_mutation(None);
                    }
                }

                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(
                            &mut self.config.apply_mods_to_studio,
                            tr_str(
                                ui_lang,
                                "Also apply enabled mods to Roblox Studio on launch",
                            ),
                        )
                        .changed()
                    {
                        let _ = AssetModManager::sync_studio_cursor_overlay_to_installed(
                            &self.config,
                        );
                        self.save_config_if_autosave();
                    }

                    ui.separator();

                    if icon_button(
                        ui,
                        &palette,
                        UiIcon::Refresh,
                        tr_str(ui_lang, "Reset All Mods to Vanilla"),
                    )
                    .on_hover_text(tr_str(
                        ui_lang,
                        "Restores default Roblox font, default death sound, vanilla cursor, and disables toggleable mod packs",
                    ))
                    .clicked()
                    {
                        self.audio_preview.stop();
                        self.config.font_theme = crate::config::FontTheme::Default;
                        self.config.custom_font_path = None;
                        self.config.sound_theme = crate::config::SoundTheme::Default;
                        self.config.custom_sound_path = None;
                        self.config.cursor_theme = CursorTheme::Default;
                        self.config.active_custom_cursor_theme_id = None;
                        self.config.custom_cursor_path = None;
                        self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Auto;
                        self.config.custom_cursor_hotspot_x = 0.0;
                        self.config.custom_cursor_hotspot_y = 0.0;
                        self.config.custom_cursor_size_px = 0;
                        self.config.custom_cursor_frame_index = 0;
                        self.config.monitor_hz_cursor_overlay = false;
                        self.qol.selected_cursor_role = CursorRole::Normal;
                        for pack in &self.mod_packs_cache.0 {
                            if !self
                                .config
                                .disabled_mod_packs
                                .iter()
                                .any(|n| n.eq_ignore_ascii_case(&pack.name))
                            {
                                self.config.disabled_mod_packs.push(pack.name.clone());
                            }
                        }
                        self.save_config_checked();
                        crate::ui::style::StyleManager::apply_preview_font(ui.ctx(), &self.config);
                        let _ = AssetModManager::apply_font_theme_to_installed(&self.config);
                        let _ = AssetModManager::apply_sound_theme_to_installed(&self.config);
                        let _ = AssetModManager::apply_cursor_theme_to_installed(&self.config);
                        let _ = AssetModManager::sync_studio_cursor_overlay_to_installed(
                            &self.config,
                        );
                        let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
                        self.mod_packs_cache = (packs, conflicts, Some(Instant::now()));
                        self.status_msg = Some((
                            tr_str(
                                ui_lang,
                                "Restored vanilla Roblox font, sound, cursor, and disabled active mod packs.",
                            )
                            .to_string(),
                            false,
                            Instant::now(),
                        ));
                    }
                });
            });
    }

    fn refresh_mod_packs_after_mutation(&mut self, status: Option<String>) {
        AssetModManager::sync_mod_pack_order(&mut self.config);
        let (packs, conflicts) = AssetModManager::scan_mod_packs(&self.config);
        self.mod_packs_cache = (packs, conflicts, Some(Instant::now()));
        self.save_config_if_autosave();
        if let Some(msg) = status {
            self.status_msg = Some((msg, false, Instant::now()));
        }
    }

    fn handle_mods_dropped_files(&mut self, dropped_files: &[egui::DroppedFile]) {
        let mut zip_paths = Vec::new();
        let mut dir_paths = Vec::new();
        let mut loose_files = Vec::new();

        for dropped in dropped_files {
            let Some(ref path) = dropped.path else {
                continue;
            };
            if path.is_dir() {
                dir_paths.push(path.clone());
            } else if path.is_file() {
                let is_zip = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map_or(false, |ext| ext.eq_ignore_ascii_case("zip"));
                if is_zip {
                    zip_paths.push(path.clone());
                } else {
                    loose_files.push(path.clone());
                }
            }
        }

        let mut imported_names = Vec::new();
        let mut errors = Vec::new();

        for zip_path in zip_paths {
            match AssetModManager::import_mod_pack_from_zip(&zip_path) {
                Ok(pack) => imported_names.push(pack.name),
                Err(e) => errors.push(e),
            }
        }
        for dir_path in dir_paths {
            match AssetModManager::import_mod_pack_from_dir(&dir_path) {
                Ok(pack) => imported_names.push(pack.name),
                Err(e) => errors.push(e),
            }
        }
        if !loose_files.is_empty() {
            match AssetModManager::import_mod_files_as_pack(&loose_files) {
                Ok(pack) => imported_names.push(pack.name),
                Err(e) => errors.push(e),
            }
        }

        if !imported_names.is_empty() {
            let ui_lang = effective_language(&self.config);
            let msg = if errors.is_empty() {
                tr_owned(
                    ui_lang,
                    &format!("Installed mod pack(s): {}", imported_names.join(", ")),
                )
            } else {
                tr_owned(
                    ui_lang,
                    &format!(
                        "Installed: {} (Errors: {})",
                        imported_names.join(", "),
                        errors.join("; ")
                    ),
                )
            };
            self.refresh_mod_packs_after_mutation(Some(msg));
        } else if !errors.is_empty() {
            self.status_msg = Some((errors.join("; "), true, Instant::now()));
        }
    }

    fn active_preview_cursor_role(&self) -> CursorRole {
        if self.config.cursor_theme == CursorTheme::Custom
            && self.config.active_custom_cursor_theme().is_some()
        {
            self.qol.selected_cursor_role
        } else {
            CursorRole::Normal
        }
    }

    fn cursor_preview_cache_key(&self) -> String {
        let role = self.active_preview_cursor_role();
        let slot = self.config.effective_cursor_slot(role);
        let slot_path = slot
            .as_ref()
            .and_then(|s| s.path.as_deref())
            .unwrap_or("");
        let custom_meta = slot
            .as_ref()
            .and_then(|s| s.resolve_path())
            .map(|p| cached_cursor_file_meta_sig(&p))
            .unwrap_or_default();
        // Include all 5 role slot paths so cached `theme_has_overlay` invalidates if any sibling slot changes
        let mut all_slot_paths = String::new();
        if self.config.cursor_theme == CursorTheme::Custom {
            for r in CursorRole::ALL {
                if !all_slot_paths.is_empty() {
                    all_slot_paths.push(';');
                }
                if let Some(s) = self.config.effective_cursor_slot(r) {
                    if let Some(ref p) = s.path {
                        all_slot_paths.push_str(p);
                    }
                }
            }
        }
        format!(
            "{:?}|{}|{:?}|{}|{}|{}",
            self.config.cursor_theme,
            self.config.active_custom_cursor_theme_id.as_deref().unwrap_or(""),
            role,
            slot_path,
            custom_meta,
            all_slot_paths
        )
    }

    fn read_editable_cursor_slot(&self, role: CursorRole) -> CursorSlotConfig {
        if let Some(theme) = self.config.active_custom_cursor_theme() {
            theme.slot(role).clone()
        } else {
            CursorSlotConfig {
                path: self.config.custom_cursor_path.clone(),
                hotspot_mode: self.config.custom_cursor_hotspot_mode,
                hotspot_x: self.config.custom_cursor_hotspot_x,
                hotspot_y: self.config.custom_cursor_hotspot_y,
                size_px: self.config.custom_cursor_size_px,
                frame_index: self.config.custom_cursor_frame_index,
            }
        }
    }

    fn write_editable_cursor_slot(&mut self, role: CursorRole, updated: CursorSlotConfig) {
        if let Some(active_id) = self.config.active_custom_cursor_theme_id.clone() {
            if let Some(theme) = self
                .config
                .custom_cursor_themes
                .iter_mut()
                .find(|t| t.id == active_id)
            {
                let slot = theme.slot_mut(role);
                slot.hotspot_mode = updated.hotspot_mode;
                slot.hotspot_x = updated.hotspot_x;
                slot.hotspot_y = updated.hotspot_y;
                slot.size_px = updated.size_px;
                slot.frame_index = updated.frame_index;
                return;
            }
        }
        self.config.custom_cursor_hotspot_mode = updated.hotspot_mode;
        self.config.custom_cursor_hotspot_x = updated.hotspot_x;
        self.config.custom_cursor_hotspot_y = updated.hotspot_y;
        self.config.custom_cursor_size_px = updated.size_px;
        self.config.custom_cursor_frame_index = updated.frame_index;
    }

    pub(in crate::ui) fn apply_cursor_maker_to_active_target(&mut self) -> Result<String, String> {
        let is_multi_state = self.config.cursor_theme == CursorTheme::Custom
            && self.config.active_custom_cursor_theme().is_some();

        if is_multi_state {
            let active_id = self
                .config
                .active_custom_cursor_theme_id
                .clone()
                .ok_or_else(|| "No active custom cursor theme selected.".to_string())?;
            let role = self.qol.selected_cursor_role;
            let slot_tag = format!("{}_{:?}", active_id, role).to_ascii_lowercase();
            let rel_name =
                cursor_studio::export_to_cursors_dir(&self.config.cursor_maker_spec, &slot_tag)?;
            if let Some(theme) = self
                .config
                .custom_cursor_themes
                .iter_mut()
                .find(|t| t.id == active_id)
            {
                let slot = theme.slot_mut(role);
                slot.path = Some(rel_name.clone());
                slot.hotspot_mode = CursorHotspotMode::Center;
                slot.hotspot_x = 0.0;
                slot.hotspot_y = 0.0;
                slot.size_px = 0;
                slot.frame_index = 0;
            }
            self.cursor_preview_cache = None;
            invalidate_cursor_stat_cache();
            Ok(rel_name)
        } else {
            let rel_name =
                cursor_studio::export_to_cursors_dir(&self.config.cursor_maker_spec, "quick")?;
            self.config.cursor_theme = CursorTheme::Custom;
            self.config.active_custom_cursor_theme_id = None;
            self.config.custom_cursor_path = Some(rel_name.clone());
            self.config.custom_cursor_hotspot_mode = CursorHotspotMode::Center;
            self.config.custom_cursor_hotspot_x = 0.0;
            self.config.custom_cursor_hotspot_y = 0.0;
            self.config.custom_cursor_size_px = 0;
            self.config.custom_cursor_frame_index = 0;
            self.qol.selected_cursor_role = CursorRole::Normal;
            self.cursor_preview_cache = None;
            invalidate_cursor_stat_cache();
            Ok(rel_name)
        }
    }

    fn render_cursor_maker_card(window: &mut MainWindow, ui: &mut egui::Ui) -> bool {
        let ui_lang = effective_language(&window.config);
        let palette = ThemePalette::for_config(&window.config);
        let mut applied_cursor = false;

        if !window.qol.cursor_maker_open {
            window.cursor_maker_preview = None;
            StyleManager::card_frame(&palette).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (sp_rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    if ui.is_rect_visible(sp_rect) {
                        paint_ui_icon(
                            ui.painter(),
                            sp_rect,
                            UiIcon::Sparkles,
                            palette.accent_primary,
                        );
                    }
                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "Cursor & Crosshair Maker"))
                            .strong()
                            .size(12.5)
                            .color(palette.accent_primary),
                    );
                    ui.label(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "Design your own crosshair, custom shape, or pixel-art cursor (still or animated) right here - no image editor needed.",
                        ))
                        .size(11.0)
                        .color(palette.text_muted),
                    );
                    if icon_button(
                        ui,
                        &palette,
                        UiIcon::Sparkles,
                        tr_str(ui_lang, "Open Cursor Maker"),
                    )
                    .clicked()
                    {
                        window.qol.cursor_maker_open = true;
                    }
                });
            });
            return false;
        }

        if window.qol.cursor_maker_saved_designs.is_none() {
            window.qol.cursor_maker_saved_designs = Some(cursor_studio::load_saved_designs());
        }

        let is_multi_state = window.config.cursor_theme == CursorTheme::Custom
            && window.config.active_custom_cursor_theme().is_some();
        let active_role = window.qol.selected_cursor_role;
        let mut pending_status: Option<(String, bool)> = None;

        StyleManager::card_frame(&palette).show(ui, |ui| {
            // Header row
            ui.horizontal_wrapped(|ui| {
                let (sp_rect, _) =
                    ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                if ui.is_rect_visible(sp_rect) {
                    paint_ui_icon(
                        ui.painter(),
                        sp_rect,
                        UiIcon::Sparkles,
                        palette.accent_primary,
                    );
                }
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "Cursor & Crosshair Maker"))
                        .strong()
                        .size(13.0)
                        .color(palette.accent_primary),
                );
                ui.label(
                    egui::RichText::new(tr_str(
                        ui_lang,
                        "Build from shapes or draw freely on the pixel canvas, then click Apply.",
                    ))
                    .size(11.0)
                    .color(palette.text_muted),
                );
                if icon_small_button(
                    ui,
                    UiIcon::Close,
                    palette.text_muted,
                    tr_str(ui_lang, "Hide Maker"),
                )
                .clicked()
                {
                    window.qol.cursor_maker_open = false;
                    window.cursor_maker_preview = None;
                }
            });

            if !window.qol.cursor_maker_open {
                return;
            }

            ui.add_space(6.0);

            // 2-Tab Mode Switcher: Shape Builder vs Draw Your Own (Canvas)
            ui.horizontal_wrapped(|ui| {
                let is_shape = window.config.cursor_maker_spec.mode == CursorMakerMode::ShapeBuilder;
                let is_draw = window.config.cursor_maker_spec.mode == CursorMakerMode::FreehandDraw;
                if icon_subtab_button(
                    ui,
                    &palette,
                    is_shape,
                    UiIcon::Sliders,
                    tr_str(ui_lang, "Shape Builder"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Pick from 12 crisp shapes, mix colors, gradients, outer rings, glow, and animations.",
                ))
                .clicked()
                {
                    window.config.cursor_maker_spec.mode = CursorMakerMode::ShapeBuilder;
                    window.qol.cursor_maker_draw_prev_px = None;
                    window.qol.cursor_maker_line_start = None;
                }
                if icon_subtab_button(
                    ui,
                    &palette,
                    is_draw,
                    UiIcon::Edit,
                    tr_str(ui_lang, "Draw Your Own (Canvas)"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Paint any pixel-art cursor freely on a 32x32 canvas, or import an image to edit and animate.",
                ))
                .clicked()
                {
                    window.config.cursor_maker_spec.mode = CursorMakerMode::FreehandDraw;
                    window.qol.cursor_maker_draw_prev_px = None;
                    window.qol.cursor_maker_line_start = None;
                }
            });

            ui.add_space(6.0);

            // Quick Starters row (8 starters + Surprise Me!)
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "Quick Starters:"))
                        .strong()
                        .size(11.0),
                );
                let starters: [(&str, &str, fn() -> CursorMakerSpec); 8] = [
                    (
                        "Pro Cyan +",
                        "Clean cyan 4-line crosshair with center dot and outline",
                        CursorMakerSpec::preset_pro_cyan_crosshair,
                    ),
                    (
                        "Minimal White Dot",
                        "Crisp white center dot with dark border",
                        CursorMakerSpec::preset_minimal_white_dot,
                    ),
                    (
                        "Spinning Neon X",
                        "Smoothly spinning neon green X-crosshair (animated GIF)",
                        CursorMakerSpec::preset_spinning_neon_ring,
                    ),
                    (
                        "Custom 2019 Arrow",
                        "Sharp 2013-2021 angular pointer that you can recolor or animate",
                        CursorMakerSpec::preset_classic_2019_arrow,
                    ),
                    (
                        "Neon Diamond Halo",
                        "Glowing diamond reticle with secondary outer ring and smooth color shift",
                        CursorMakerSpec::preset_neon_diamond_halo,
                    ),
                    (
                        "Glowing Star",
                        "Gradient sparkle star with soft neon glow and an orbiting spark",
                        CursorMakerSpec::preset_glowing_star,
                    ),
                    (
                        "Tactical Brackets",
                        "Sci-fi corner brackets with center dot and pulsing target expand",
                        CursorMakerSpec::preset_tactical_brackets,
                    ),
                    (
                        "Pastel Heart",
                        "Smooth gradient heart cursor with soft glow and gentle floating hover",
                        CursorMakerSpec::preset_pastel_heart,
                    ),
                ];
                for (label, tip, build_fn) in starters {
                    if ui
                        .small_button(tr_str(ui_lang, label))
                        .on_hover_text(tr_str(ui_lang, tip))
                        .clicked()
                    {
                        window.config.cursor_maker_spec = build_fn();
                        window.qol.cursor_maker_draw_prev_px = None;
                        window.qol.cursor_maker_line_start = None;
                    }
                }
                if icon_small_button(
                    ui,
                    UiIcon::Sparkles,
                    palette.accent_primary,
                    tr_str(ui_lang, "Surprise Me!"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Generate a fresh, high-contrast random cursor idea automatically",
                ))
                .clicked()
                {
                    window.config.cursor_maker_spec =
                        CursorMakerSpec::randomized(next_surprise_seed());
                    window.qol.cursor_maker_draw_prev_px = None;
                    window.qol.cursor_maker_line_start = None;
                }
            });

            ui.add_space(5.0);

            // Saved Custom Designs bar
            let mut pending_save_design = false;
            let mut pending_load_design: Option<CursorMakerSpec> = None;
            let mut pending_delete_design: Option<String> = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(tr_str(ui_lang, "Saved Designs:"))
                        .strong()
                        .size(11.0),
                );
                let save_name_w = ui.available_width().clamp(100.0, 130.0);
                let name_resp = ui.add(
                    egui::TextEdit::singleline(&mut window.qol.cursor_maker_save_name)
                        .desired_width(save_name_w)
                        .hint_text(tr_str(ui_lang, "Name your design...")),
                );
                if name_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    pending_save_design = true;
                }
                if icon_small_button(
                    ui,
                    UiIcon::Plus,
                    palette.accent_primary,
                    tr_str(ui_lang, "Save Design"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Save your current cursor design so you can load or tweak it again anytime",
                ))
                .clicked()
                {
                    pending_save_design = true;
                }

                if let Some(ref saved_list) = window.qol.cursor_maker_saved_designs {
                    if saved_list.is_empty() {
                        ui.label(
                            egui::RichText::new(tr_str(ui_lang, "No saved designs yet"))
                                .size(10.5)
                                .color(palette.text_muted),
                        );
                    } else {
                        for design in saved_list {
                            egui::Frame::none()
                                .fill(palette.pill_bg)
                                .stroke(egui::Stroke::new(1.0_f32, palette.card_border))
                                .rounding(4.0)
                                .inner_margin(egui::Margin::symmetric(4.0, 1.5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        let chip_label: String =
                                            if design.name.chars().count() > 22 {
                                                format!(
                                                    "{}...",
                                                    design.name.chars().take(19).collect::<String>()
                                                )
                                            } else {
                                                design.name.clone()
                                            };
                                        if ui
                                            .small_button(&chip_label)
                                            .on_hover_text(tr_owned(
                                                ui_lang,
                                                &format!(
                                                    "{}\nClick to load this saved cursor design",
                                                    design.name
                                                ),
                                            ))
                                            .clicked()
                                        {
                                            pending_load_design = Some(design.spec.clone());
                                        }
                                        let del_btn = egui::Button::new(
                                            egui::RichText::new("x")
                                                .size(10.0)
                                                .color(egui::Color32::from_rgb(255, 115, 115)),
                                        )
                                        .frame(false);
                                        if ui
                                            .add(del_btn)
                                            .on_hover_text(tr_str(ui_lang, "Delete saved design"))
                                            .clicked()
                                        {
                                            pending_delete_design = Some(design.name.clone());
                                        }
                                    });
                                });
                        }
                    }
                }
            });

            if pending_save_design {
                let name = window.qol.cursor_maker_save_name.clone();
                match cursor_studio::save_custom_design(&name, &window.config.cursor_maker_spec) {
                    Ok(updated) => {
                        window.qol.cursor_maker_saved_designs = Some(updated);
                        window.qol.cursor_maker_save_name.clear();
                        pending_status = Some((
                            tr_owned(
                                ui_lang,
                                &format!("Saved cursor design '{}'.", name.trim()),
                            ),
                            false,
                        ));
                    }
                    Err(e) => {
                        pending_status = Some((e, true));
                    }
                }
            }
            if let Some(loaded_spec) = pending_load_design {
                window.config.cursor_maker_spec = loaded_spec;
                window.qol.cursor_maker_draw_prev_px = None;
                window.qol.cursor_maker_line_start = None;
            }
            if let Some(del_name) = pending_delete_design {
                match cursor_studio::delete_custom_design(&del_name) {
                    Ok(updated) => {
                        window.qol.cursor_maker_saved_designs = Some(updated);
                    }
                    Err(e) => {
                        pending_status = Some((e, true));
                    }
                }
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);

            // Ensure deterministic single-texture preview cache is up to date
            let spec_sanitized = window.config.cursor_maker_spec.sanitized();
            let sig = spec_sanitized.cache_signature();
            let needs_rebuild = window
                .cursor_maker_preview
                .as_ref()
                .map_or(true, |c| c.sig != sig);
            if needs_rebuild {
                let count = spec_sanitized.frame_count();
                let binary_alpha = spec_sanitized.is_animated();
                let mut frames = Vec::with_capacity(count);
                for i in 0..count {
                    let (w, h, rgba) =
                        cursor_studio::render_frame_rgba(&spec_sanitized, i, count, binary_alpha);
                    frames.push(Arc::new(egui::ColorImage::from_rgba_unmultiplied(
                        [w as usize, h as usize],
                        &rgba,
                    )));
                }
                if let Some(cache) = window.cursor_maker_preview.as_mut() {
                    cache.sig = sig;
                    cache.frames = frames;
                    cache.anim_idx = 0;
                    cache.anim_last_step = Instant::now();
                    cache.tex.set(
                        Arc::clone(&cache.frames[0]),
                        egui::TextureOptions::NEAREST,
                    );
                    cache.last_uploaded_frame_idx = 0;
                } else {
                    let tex = ui.ctx().load_texture(
                        "cursor_maker_live_preview",
                        Arc::clone(&frames[0]),
                        egui::TextureOptions::NEAREST,
                    );
                    window.cursor_maker_preview = Some(CursorMakerPreviewCache {
                        sig,
                        frames,
                        tex,
                        last_uploaded_frame_idx: 0,
                        anim_idx: 0,
                        anim_last_step: Instant::now(),
                    });
                }
            }

            // Step live preview animation without unnecessary GPU uploads or unfocused repaints
            let maker_tex_id = if let Some(cache) = window.cursor_maker_preview.as_mut() {
                if spec_sanitized.is_animated() && cache.frames.len() > 1 {
                    let delay_ms = spec_sanitized.frame_delay_ms().clamp(25, 250) as u64;
                    if cache.anim_last_step.elapsed().as_millis() as u64 >= delay_ms {
                        cache.anim_idx = (cache.anim_idx + 1) % cache.frames.len();
                        cache.anim_last_step = Instant::now();
                    }
                    let should_animate = ui.ctx().input(|i| {
                        i.viewport().focused.unwrap_or(true) || i.pointer.has_pointer()
                    });
                    if should_animate {
                        ui.ctx()
                            .request_repaint_after(Duration::from_millis(delay_ms.min(60)));
                    }
                } else {
                    cache.anim_idx = 0;
                }
                let idx = cache.anim_idx.min(cache.frames.len().saturating_sub(1));
                if idx != cache.last_uploaded_frame_idx {
                    cache.tex.set(
                        Arc::clone(&cache.frames[idx]),
                        egui::TextureOptions::NEAREST,
                    );
                    cache.last_uploaded_frame_idx = idx;
                }
                Some(cache.tex.id())
            } else {
                None
            };

            let mut apply_clicked = false;
            let mut reset_clicked = false;

            let (bg_col, grid_col) = match window.qol.cursor_maker_bg {
                1 => (
                    egui::Color32::from_rgb(232, 236, 244),
                    egui::Color32::from_rgb(214, 220, 232),
                ),
                2 => (
                    egui::Color32::from_rgb(106, 166, 224),
                    egui::Color32::from_rgb(92, 152, 212),
                ),
                _ => (
                    egui::Color32::from_rgb(22, 26, 36),
                    egui::Color32::from_rgb(30, 36, 50),
                ),
            };

            let paint_maker_preview_box =
                |ui: &mut egui::Ui, box_side: f32, show_hotspot: bool| {
                    let box_size = egui::vec2(box_side, box_side);
                    let (rect, _resp) = ui.allocate_exact_size(box_size, egui::Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 6.0, bg_col);
                    let tile = box_side / 8.0;
                    for gy in 0..8 {
                        for gx in 0..8 {
                            if (gx + gy) % 2 == 1 {
                                let r = egui::Rect::from_min_size(
                                    egui::pos2(
                                        rect.left() + gx as f32 * tile,
                                        rect.top() + gy as f32 * tile,
                                    ),
                                    egui::vec2(tile, tile),
                                );
                                painter.rect_filled(r, 0.0, grid_col);
                            }
                        }
                    }

                    if let Some(tex_id) = maker_tex_id {
                        let uv =
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        painter.image(tex_id, rect, uv, egui::Color32::WHITE);
                    }

                    if show_hotspot {
                        let c = rect.center();
                        let hs_stroke = egui::Stroke::new(
                            1.0_f32,
                            egui::Color32::from_rgba_unmultiplied(255, 70, 85, 215),
                        );
                        painter.line_segment(
                            [egui::pos2(c.x - 7.0, c.y), egui::pos2(c.x - 2.0, c.y)],
                            hs_stroke,
                        );
                        painter.line_segment(
                            [egui::pos2(c.x + 2.0, c.y), egui::pos2(c.x + 7.0, c.y)],
                            hs_stroke,
                        );
                        painter.line_segment(
                            [egui::pos2(c.x, c.y - 7.0), egui::pos2(c.x, c.y - 2.0)],
                            hs_stroke,
                        );
                        painter.line_segment(
                            [egui::pos2(c.x, c.y + 2.0), egui::pos2(c.x, c.y + 7.0)],
                            hs_stroke,
                        );
                    }
                    painter.rect_stroke(
                        rect,
                        6.0,
                        egui::Stroke::new(1.0_f32, palette.card_border),
                    );
                };

            let render_maker_preview_controls =
                |ui: &mut egui::Ui,
                 stacked_compact: bool,
                 qol: &mut crate::ui::tabs::QolUiState,
                 apply_clicked: &mut bool,
                 reset_clicked: &mut bool| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(tr_str(ui_lang, "Backdrop:"))
                                .size(10.5)
                                .color(palette.text_muted),
                        );
                        ui.selectable_value(&mut qol.cursor_maker_bg, 0, tr_str(ui_lang, "Dark"));
                        ui.selectable_value(&mut qol.cursor_maker_bg, 1, tr_str(ui_lang, "Bright"));
                        ui.selectable_value(&mut qol.cursor_maker_bg, 2, tr_str(ui_lang, "Sky"));
                    });
                    ui.checkbox(
                        &mut qol.cursor_maker_show_hotspot,
                        tr_str(ui_lang, "Show Click Point (+)"),
                    )
                    .on_hover_text(tr_str(
                        ui_lang,
                        "Shows the exact pixel where your mouse clicks land in Roblox (always locked cleanly to center).",
                    ));

                    ui.add_space(4.0);
                    if spec_sanitized.is_animated() {
                        ui.colored_label(
                            egui::Color32::from_rgb(100, 235, 190),
                            tr_owned(
                                ui_lang,
                                &format!(
                                    "Output: Animated GIF ({} frames)",
                                    spec_sanitized.frame_count()
                                ),
                            ),
                        );
                        ui.label(
                            egui::RichText::new(tr_str(
                                ui_lang,
                                "Plays smoothly in Roblox & Studio",
                            ))
                            .size(10.0)
                            .color(palette.text_muted),
                        );
                    } else {
                        ui.colored_label(
                            palette.accent_secondary,
                            tr_str(ui_lang, "Output: Still Picture (PNG)"),
                        );
                        ui.label(
                            egui::RichText::new(tr_str(ui_lang, "Zero extra CPU usage in-game"))
                                .size(10.0)
                                .color(palette.text_muted),
                        );
                    }

                    ui.add_space(6.0);
                    let apply_label = if is_multi_state {
                        tr_owned(
                            ui_lang,
                            &format!(
                                "Apply to \"{}\" Slot",
                                tr_str(ui_lang, active_role.label())
                            ),
                        )
                    } else {
                        tr_str(ui_lang, "Use This Cursor in Roblox").to_string()
                    };
                    let apply_fg = if relative_luminance(palette.accent_primary) > 0.35 {
                        egui::Color32::from_rgb(10, 16, 24)
                    } else {
                        egui::Color32::WHITE
                    };
                    let apply_btn = egui::Button::new(
                        egui::RichText::new(apply_label).strong().color(apply_fg),
                    )
                    .fill(palette.accent_primary)
                    .min_size(egui::vec2(ui.available_width().min(180.0), 28.0));
                    if stacked_compact {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(apply_btn)
                                .on_hover_text(tr_str(
                                    ui_lang,
                                    "Saves your custom cursor and activates it immediately in Roblox Player & Studio.",
                                ))
                                .clicked()
                            {
                                *apply_clicked = true;
                            }
                            if icon_small_button(
                                ui,
                                UiIcon::Refresh,
                                palette.text_muted,
                                tr_str(ui_lang, "Reset Maker"),
                            )
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Reset the Cursor Maker settings back to default",
                            ))
                            .clicked()
                            {
                                *reset_clicked = true;
                            }
                        });
                    } else {
                        if ui
                            .add(apply_btn)
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Saves your custom cursor and activates it immediately in Roblox Player & Studio.",
                            ))
                            .clicked()
                        {
                            *apply_clicked = true;
                        }
                        ui.add_space(4.0);
                        if icon_small_button(
                            ui,
                            UiIcon::Refresh,
                            palette.text_muted,
                            tr_str(ui_lang, "Reset Maker"),
                        )
                        .on_hover_text(tr_str(
                            ui_lang,
                            "Reset the Cursor Maker settings back to default",
                        ))
                        .clicked()
                        {
                            *reset_clicked = true;
                        }
                    }
                };

            let render_maker_editor = |ui: &mut egui::Ui,
                                       spec: &mut CursorMakerSpec,
                                       qol: &mut crate::ui::tabs::QolUiState,
                                       pending_status: &mut Option<(String, bool)>| {
                if spec.mode == CursorMakerMode::ShapeBuilder {
                        // STEP 1: Choose a Shape (12 shapes)
                        ui.label(
                            egui::RichText::new(tr_str(ui_lang, "Step 1: Choose a Shape"))
                                .strong()
                                .size(11.5),
                        );
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            for shape in CursorMakerShape::ALL {
                                ui.selectable_value(
                                    &mut spec.shape,
                                    shape,
                                    tr_str(ui_lang, shape.label()),
                                )
                                .on_hover_text(tr_str(ui_lang, shape.hint()));
                            }
                        });
                        ui.label(
                            egui::RichText::new(tr_str(ui_lang, spec.shape.hint()))
                                .size(10.5)
                                .color(palette.text_muted),
                        );

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // STEP 2: Style, Colors & Extras
                        ui.label(
                            egui::RichText::new(tr_str(ui_lang, "Step 2: Style, Colors & Extras"))
                                .strong()
                                .size(11.5),
                        );
                        ui.add_space(3.0);

                        render_maker_color_swatches(ui, ui_lang, &palette, &mut spec.color_rgb);

                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(
                                &mut spec.use_gradient,
                                tr_str(ui_lang, "Two-Tone Gradient"),
                            )
                            .on_hover_text(tr_str(
                                ui_lang,
                                "Blends smoothly from your main color into a second accent color across the cursor.",
                            ));
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Second Color:"))
                                    .size(10.5)
                                    .color(palette.text_muted),
                            );
                            ui.color_edit_button_srgb(&mut spec.secondary_color_rgb);
                        });

                        ui.add_space(4.0);

                        if spec.shape.uses_arm_length() {
                            ui.add(
                                egui::Slider::new(&mut spec.arm_length, 3..=20)
                                    .text(tr_str(ui_lang, "Line Length"))
                                    .suffix(" px"),
                            );
                        }
                        if spec.shape.uses_thickness()
                            && !(spec.shape.uses_filled_toggle() && spec.filled)
                        {
                            ui.add(
                                egui::Slider::new(&mut spec.thickness, 1..=5)
                                    .text(tr_str(ui_lang, "Line Thickness"))
                                    .suffix(" px"),
                            );
                        }
                        if spec.shape.uses_center_gap() {
                            ui.add(
                                egui::Slider::new(&mut spec.center_gap, 0..=12)
                                    .text(tr_str(ui_lang, "Center Gap"))
                                    .suffix(" px"),
                            );
                        }
                        if spec.shape.uses_ring_radius() {
                            let radius_lbl = if spec.shape == CursorMakerShape::Ring {
                                tr_str(ui_lang, "Circle Size")
                            } else {
                                tr_str(ui_lang, "Shape Size")
                            };
                            ui.add(
                                egui::Slider::new(&mut spec.ring_radius, 5..=22)
                                    .text(radius_lbl)
                                    .suffix(" px"),
                            );
                        }
                        if spec.shape.uses_arrow_scale() {
                            let scale_lbl = if spec.shape == CursorMakerShape::Triangle {
                                tr_str(ui_lang, "Pointer Size")
                            } else {
                                tr_str(ui_lang, "Arrow Size")
                            };
                            ui.add(
                                egui::Slider::new(&mut spec.arrow_scale, 70..=135)
                                    .text(scale_lbl)
                                    .suffix("%"),
                            );
                        }
                        if spec.shape == CursorMakerShape::Dot {
                            ui.add(
                                egui::Slider::new(&mut spec.dot_size, 1..=6)
                                    .text(tr_str(ui_lang, "Dot Size"))
                                    .suffix(" px"),
                            );
                        }

                        // Rotation Angle slider + quick reset
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::Slider::new(&mut spec.rotation_deg, -180..=180)
                                    .text(tr_str(ui_lang, "Rotation Angle"))
                                    .suffix(" deg"),
                            );
                            if spec.rotation_deg != 0 && ui.small_button("0 deg").clicked() {
                                spec.rotation_deg = 0;
                            }
                        });

                        // Shape toggles (Filled / Rounded Ends / Center Dot / T-Shape)
                        if spec.shape.uses_filled_toggle()
                            || spec.shape.uses_rounded_caps()
                            || spec.shape.uses_center_dot_toggle()
                            || spec.shape.uses_t_shape()
                        {
                            ui.horizontal_wrapped(|ui| {
                                if spec.shape.uses_filled_toggle() {
                                    ui.checkbox(&mut spec.filled, tr_str(ui_lang, "Filled Shape"));
                                }
                                if spec.shape.uses_rounded_caps() {
                                    ui.checkbox(
                                        &mut spec.rounded_caps,
                                        tr_str(ui_lang, "Rounded Ends"),
                                    );
                                }
                                if spec.shape.uses_center_dot_toggle() {
                                    ui.checkbox(
                                        &mut spec.show_center_dot,
                                        tr_str(ui_lang, "Show Center Dot"),
                                    );
                                    if spec.show_center_dot {
                                        ui.add(
                                            egui::Slider::new(&mut spec.dot_size, 1..=5)
                                                .text(tr_str(ui_lang, "Dot Size"))
                                                .suffix(" px"),
                                        );
                                    }
                                }
                                if spec.shape.uses_t_shape() {
                                    ui.checkbox(
                                        &mut spec.t_shape,
                                        tr_str(ui_lang, "Hide Top Line (T-Shape)"),
                                    )
                                    .on_hover_text(tr_str(
                                        ui_lang,
                                        "Hides the top crosshair arm so it never blocks targets above your aim point.",
                                    ));
                                }
                            });
                        }

                        render_maker_outline_row(ui, ui_lang, &palette, spec);

                        ui.add_space(4.0);

                        // Collapsible More Freedom (Outer Ring, Glow & Position Offset)
                        let extras_active = spec.add_outer_ring
                            || spec.glow_enabled
                            || spec.offset_x != 0
                            || spec.offset_y != 0;
                        let extras_title = if extras_active {
                            tr_str(ui_lang, "More Freedom (Outer Ring, Glow & Position) [Active]")
                        } else {
                            tr_str(ui_lang, "More Freedom (Outer Ring, Glow & Position)")
                        };
                        egui::CollapsingHeader::new(
                            egui::RichText::new(extras_title)
                                .strong()
                                .size(11.0)
                                .color(if extras_active {
                                    palette.accent_primary
                                } else {
                                    palette.text_primary
                                }),
                        )
                        .id_salt("cursor_maker_more_freedom")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(
                                    &mut spec.add_outer_ring,
                                    tr_str(ui_lang, "Add Outer Ring around shape"),
                                );
                                if spec.add_outer_ring {
                                    ui.checkbox(
                                        &mut spec.outer_ring_use_secondary,
                                        tr_str(ui_lang, "Use Second Color"),
                                    );
                                }
                            });
                            if spec.add_outer_ring {
                                ui.add(
                                    egui::Slider::new(&mut spec.outer_ring_radius, 6..=26)
                                        .text(tr_str(ui_lang, "Outer Ring Size"))
                                        .suffix(" px"),
                                );
                                ui.add(
                                    egui::Slider::new(&mut spec.outer_ring_thickness, 1..=4)
                                        .text(tr_str(ui_lang, "Outer Ring Width"))
                                        .suffix(" px"),
                                );
                            }

                            ui.add_space(3.0);
                            render_maker_glow_row(ui, ui_lang, &palette, spec);

                            ui.add_space(3.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.add(
                                    egui::Slider::new(&mut spec.offset_x, -16..=16)
                                        .text(tr_str(ui_lang, "Shift Left/Right"))
                                        .suffix(" px"),
                                );
                                ui.add(
                                    egui::Slider::new(&mut spec.offset_y, -16..=16)
                                        .text(tr_str(ui_lang, "Shift Up/Down"))
                                        .suffix(" px"),
                                );
                                if (spec.offset_x != 0 || spec.offset_y != 0)
                                    && ui.small_button(tr_str(ui_lang, "Center (0,0)")).clicked()
                                {
                                    spec.offset_x = 0;
                                    spec.offset_y = 0;
                                }
                            });
                        });

                        ui.add_space(4.0);
                        if icon_small_button(
                            ui,
                            UiIcon::Edit,
                            palette.accent_secondary,
                            tr_str(ui_lang, "Edit This Shape on Draw Canvas"),
                        )
                        .on_hover_text(tr_str(
                            ui_lang,
                            "Copies this shape onto the 32x32 pixel canvas so you can paint or erase freely on top of it.",
                        ))
                        .clicked()
                        {
                            if !spec.canvas_rle.is_empty() {
                                push_maker_undo(&mut qol.cursor_maker_undo_stack, &spec.canvas_rle);
                            }
                            let stamped = cursor_studio::stamp_shape_to_canvas(spec);
                            spec.canvas_rle = cursor_studio::encode_canvas_pixels(&stamped);
                            spec.rotation_deg = 0;
                            spec.offset_x = 0;
                            spec.offset_y = 0;
                            spec.add_outer_ring = false;
                            spec.mode = CursorMakerMode::FreehandDraw;
                            qol.cursor_maker_draw_prev_px = None;
                            qol.cursor_maker_line_start = None;
                        }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // STEP 3: Optional Animation (9 animations)
                        render_maker_animation_step(ui, ui_lang, &palette, spec);
                    } else {
                        // =========================================================
                        // FREEHAND 32x32 PIXEL-ART DRAW CANVAS MODE
                        // =========================================================
                        ui.label(
                            egui::RichText::new(tr_str(
                                ui_lang,
                                "Left-click & drag to paint pixels, right-click to erase. Your drawing can still use Auto-Outline, Glow, and Animations below!",
                            ))
                            .size(10.5)
                            .color(palette.text_muted),
                        );
                        ui.add_space(4.0);

                        // Compact Tool Strip
                        let prev_tool = qol.cursor_maker_tool;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Tool:"))
                                    .strong()
                                    .size(11.0),
                            );
                            ui.selectable_value(
                                &mut qol.cursor_maker_tool,
                                0,
                                tr_str(ui_lang, "Pencil"),
                            );
                            ui.selectable_value(
                                &mut qol.cursor_maker_tool,
                                1,
                                tr_str(ui_lang, "Eraser"),
                            );
                            ui.selectable_value(
                                &mut qol.cursor_maker_tool,
                                2,
                                tr_str(ui_lang, "Line"),
                            );
                            ui.selectable_value(
                                &mut qol.cursor_maker_tool,
                                3,
                                tr_str(ui_lang, "Fill"),
                            );
                            ui.selectable_value(
                                &mut qol.cursor_maker_tool,
                                4,
                                tr_str(ui_lang, "Pick Color"),
                            );

                            ui.separator();
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Brush:"))
                                    .size(10.5)
                                    .color(palette.text_muted),
                            );
                            ui.selectable_value(&mut qol.cursor_maker_brush_size, 1, "1px");
                            ui.selectable_value(&mut qol.cursor_maker_brush_size, 2, "2px");
                            ui.selectable_value(&mut qol.cursor_maker_brush_size, 3, "3px");

                            ui.separator();
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Mirror:"))
                                    .size(10.5)
                                    .color(palette.text_muted),
                            );
                            ui.selectable_value(
                                &mut qol.cursor_maker_symmetry,
                                0,
                                tr_str(ui_lang, "Off"),
                            );
                            ui.selectable_value(
                                &mut qol.cursor_maker_symmetry,
                                1,
                                tr_str(ui_lang, "L-R"),
                            );
                            ui.selectable_value(
                                &mut qol.cursor_maker_symmetry,
                                2,
                                tr_str(ui_lang, "4-Way"),
                            );
                        });
                        if qol.cursor_maker_tool != prev_tool {
                            qol.cursor_maker_line_start = None;
                            qol.cursor_maker_draw_prev_px = None;
                        }

                        ui.add_space(4.0);
                        render_maker_color_swatches(ui, ui_lang, &palette, &mut spec.color_rgb);
                        ui.add_space(6.0);

                        // Responsive interactive 32x32 Crisp Pixel Canvas (scales down & stacks actions cleanly when narrow)
                        let grid = CURSOR_MAKER_DRAW_GRID;
                        let canvas_avail_w = ui.available_width();
                        let side_by_side = canvas_avail_w >= 420.0;
                        let cell_px = if side_by_side {
                            8.0_f32
                        } else {
                            ((canvas_avail_w - 8.0) / grid as f32)
                                .floor()
                                .clamp(4.0, 8.0)
                        };
                        let canvas_side = grid as f32 * cell_px;
                        let mut pixels = cursor_studio::decode_canvas_pixels(&spec.canvas_rle);
                        let mut canvas_modified = false;
                        let brush = qol.cursor_maker_brush_size.clamp(1, 3);
                        let sym = qol.cursor_maker_symmetry;

                        let render_draw_canvas = |ui: &mut egui::Ui,
                                                  spec: &mut CursorMakerSpec,
                                                  qol: &mut crate::ui::tabs::QolUiState,
                                                  pixels: &mut Vec<[u8; 4]>,
                                                  canvas_modified: &mut bool| {
                            let (canvas_rect, canvas_resp) = ui.allocate_exact_size(
                                egui::vec2(canvas_side, canvas_side),
                                egui::Sense::click_and_drag(),
                            );
                            let pos_to_cell = |pos: egui::Pos2| -> (i32, i32) {
                                let gx = ((pos.x - canvas_rect.left()) / cell_px).floor() as i32;
                                let gy = ((pos.y - canvas_rect.top()) / cell_px).floor() as i32;
                                (gx.clamp(0, grid as i32 - 1), gy.clamp(0, grid as i32 - 1))
                            };

                            let (
                                primary_pressed,
                                primary_down,
                                primary_released,
                                secondary_pressed,
                                secondary_down,
                                interact_pos,
                            ) = ui.input(|i| {
                                (
                                    i.pointer.primary_pressed(),
                                    i.pointer.primary_down(),
                                    i.pointer.primary_released(),
                                    i.pointer.secondary_pressed(),
                                    i.pointer.secondary_down(),
                                    i.pointer.interact_pos(),
                                )
                            });

                            let paint_rgba =
                                [spec.color_rgb[0], spec.color_rgb[1], spec.color_rgb[2], 255];

                            // Right-click instant erase (works in any tool!)
                            if secondary_pressed && canvas_resp.hovered() {
                                if let Some(pos) = interact_pos {
                                    let (gx, gy) = pos_to_cell(pos);
                                    push_maker_undo(
                                        &mut qol.cursor_maker_undo_stack,
                                        &spec.canvas_rle,
                                    );
                                    cursor_studio::draw_line_on_canvas(
                                        pixels,
                                        gx,
                                        gy,
                                        gx,
                                        gy,
                                        brush,
                                        [0, 0, 0, 0],
                                        sym,
                                    );
                                    qol.cursor_maker_draw_prev_px = Some((gx, gy));
                                    *canvas_modified = true;
                                }
                            } else if secondary_down && !primary_down {
                                if let (Some((px, py)), Some(pos)) =
                                    (qol.cursor_maker_draw_prev_px, interact_pos)
                                {
                                    let (gx, gy) = pos_to_cell(pos);
                                    if (gx, gy) != (px, py) {
                                        cursor_studio::draw_line_on_canvas(
                                            pixels,
                                            px,
                                            py,
                                            gx,
                                            gy,
                                            brush,
                                            [0, 0, 0, 0],
                                            sym,
                                        );
                                        qol.cursor_maker_draw_prev_px = Some((gx, gy));
                                        *canvas_modified = true;
                                    }
                                }
                            } else {
                                // Left-click tools
                                match qol.cursor_maker_tool {
                                    0 | 1 => {
                                        let tool_rgba = if qol.cursor_maker_tool == 1 {
                                            [0, 0, 0, 0]
                                        } else {
                                            paint_rgba
                                        };
                                        if primary_pressed && canvas_resp.hovered() {
                                            if let Some(pos) = interact_pos {
                                                let (gx, gy) = pos_to_cell(pos);
                                                push_maker_undo(
                                                    &mut qol.cursor_maker_undo_stack,
                                                    &spec.canvas_rle,
                                                );
                                                cursor_studio::draw_line_on_canvas(
                                                    pixels,
                                                    gx,
                                                    gy,
                                                    gx,
                                                    gy,
                                                    brush,
                                                    tool_rgba,
                                                    sym,
                                                );
                                                qol.cursor_maker_draw_prev_px = Some((gx, gy));
                                                *canvas_modified = true;
                                            }
                                        } else if primary_down {
                                            if let (Some((px, py)), Some(pos)) =
                                                (qol.cursor_maker_draw_prev_px, interact_pos)
                                            {
                                                let (gx, gy) = pos_to_cell(pos);
                                                if (gx, gy) != (px, py) {
                                                    cursor_studio::draw_line_on_canvas(
                                                        pixels,
                                                        px,
                                                        py,
                                                        gx,
                                                        gy,
                                                        brush,
                                                        tool_rgba,
                                                        sym,
                                                    );
                                                    qol.cursor_maker_draw_prev_px = Some((gx, gy));
                                                    *canvas_modified = true;
                                                }
                                            }
                                        }
                                    }
                                    2 => {
                                        // Straight-line tool (drag preview, release commit)
                                        if primary_pressed && canvas_resp.hovered() {
                                            if let Some(pos) = interact_pos {
                                                qol.cursor_maker_line_start =
                                                    Some(pos_to_cell(pos));
                                            }
                                        } else if primary_released {
                                            if let Some((sx, sy)) =
                                                qol.cursor_maker_line_start.take()
                                            {
                                                if let Some(pos) = interact_pos {
                                                    let (gx, gy) = pos_to_cell(pos);
                                                    push_maker_undo(
                                                        &mut qol.cursor_maker_undo_stack,
                                                        &spec.canvas_rle,
                                                    );
                                                    cursor_studio::draw_line_on_canvas(
                                                        pixels,
                                                        sx,
                                                        sy,
                                                        gx,
                                                        gy,
                                                        brush,
                                                        paint_rgba,
                                                        sym,
                                                    );
                                                    *canvas_modified = true;
                                                }
                                            }
                                        }
                                    }
                                    3 => {
                                        // Flood fill
                                        if primary_pressed && canvas_resp.hovered() {
                                            if let Some(pos) = interact_pos {
                                                let (gx, gy) = pos_to_cell(pos);
                                                push_maker_undo(
                                                    &mut qol.cursor_maker_undo_stack,
                                                    &spec.canvas_rle,
                                                );
                                                cursor_studio::flood_fill_canvas(
                                                    pixels,
                                                    gx as usize,
                                                    gy as usize,
                                                    paint_rgba,
                                                );
                                                *canvas_modified = true;
                                            }
                                        }
                                    }
                                    4 => {
                                        // Eyedropper / Pick Color
                                        if primary_pressed && canvas_resp.hovered() {
                                            if let Some(pos) = interact_pos {
                                                let (gx, gy) = pos_to_cell(pos);
                                                let picked =
                                                    pixels[(gy as usize) * grid + (gx as usize)];
                                                if picked[3] > 0 {
                                                    spec.color_rgb =
                                                        [picked[0], picked[1], picked[2]];
                                                    qol.cursor_maker_tool = 0;
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            if !primary_down && !secondary_down {
                                qol.cursor_maker_draw_prev_px = None;
                            }

                            // Paint canvas surface
                            let cp = ui.painter_at(canvas_rect);
                            cp.rect_filled(canvas_rect, 4.0, bg_col);
                            let checker = cell_px * 2.0;
                            for cy in 0..(grid / 2) {
                                for cx in 0..(grid / 2) {
                                    if (cx + cy) % 2 == 1 {
                                        let r = egui::Rect::from_min_size(
                                            egui::pos2(
                                                canvas_rect.left() + cx as f32 * checker,
                                                canvas_rect.top() + cy as f32 * checker,
                                            ),
                                            egui::vec2(checker, checker),
                                        );
                                        cp.rect_filled(r, 0.0, grid_col);
                                    }
                                }
                            }

                            // Painted pixels
                            for y in 0..grid {
                                for x in 0..grid {
                                    let p = pixels[y * grid + x];
                                    if p[3] > 0 {
                                        let r = egui::Rect::from_min_size(
                                            egui::pos2(
                                                canvas_rect.left() + x as f32 * cell_px,
                                                canvas_rect.top() + y as f32 * cell_px,
                                            ),
                                            egui::vec2(cell_px, cell_px),
                                        );
                                        cp.rect_filled(
                                            r,
                                            0.0,
                                            egui::Color32::from_rgba_unmultiplied(
                                                p[0], p[1], p[2], p[3],
                                            ),
                                        );
                                    }
                                }
                            }

                            // Live straight-line preview overlay
                            if qol.cursor_maker_tool == 2 && primary_down {
                                if let (Some((sx, sy)), Some(pos)) =
                                    (qol.cursor_maker_line_start, interact_pos)
                                {
                                    let (gx, gy) = pos_to_cell(pos);
                                    let mut preview_buf = vec![[0u8; 4]; grid * grid];
                                    cursor_studio::draw_line_on_canvas(
                                        &mut preview_buf,
                                        sx,
                                        sy,
                                        gx,
                                        gy,
                                        brush,
                                        [spec.color_rgb[0], spec.color_rgb[1], spec.color_rgb[2], 190],
                                        sym,
                                    );
                                    for y in 0..grid {
                                        for x in 0..grid {
                                            let p = preview_buf[y * grid + x];
                                            if p[3] > 0 {
                                                let r = egui::Rect::from_min_size(
                                                    egui::pos2(
                                                        canvas_rect.left() + x as f32 * cell_px,
                                                        canvas_rect.top() + y as f32 * cell_px,
                                                    ),
                                                    egui::vec2(cell_px, cell_px),
                                                );
                                                cp.rect_filled(
                                                    r,
                                                    0.0,
                                                    egui::Color32::from_rgba_unmultiplied(
                                                        p[0], p[1], p[2], p[3],
                                                    ),
                                                );
                                            }
                                        }
                                    }
                                }
                            }

                            // Subtle pixel grid lines
                            let grid_line_col = if qol.cursor_maker_bg == 1 {
                                egui::Color32::from_rgba_unmultiplied(30, 40, 56, 26)
                            } else {
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 20)
                            };
                            let grid_stroke = egui::Stroke::new(0.75_f32, grid_line_col);
                            for i in 1..grid {
                                let off = i as f32 * cell_px;
                                cp.line_segment(
                                    [
                                        egui::pos2(canvas_rect.left() + off, canvas_rect.top()),
                                        egui::pos2(canvas_rect.left() + off, canvas_rect.bottom()),
                                    ],
                                    grid_stroke,
                                );
                                cp.line_segment(
                                    [
                                        egui::pos2(canvas_rect.left(), canvas_rect.top() + off),
                                        egui::pos2(canvas_rect.right(), canvas_rect.top() + off),
                                    ],
                                    grid_stroke,
                                );
                            }

                            // Mirror symmetry guide lines
                            if sym >= 1 {
                                let sym_stroke = egui::Stroke::new(
                                    1.0_f32,
                                    egui::Color32::from_rgba_unmultiplied(0, 225, 255, 110),
                                );
                                let cx = canvas_rect.center().x;
                                cp.line_segment(
                                    [
                                        egui::pos2(cx, canvas_rect.top()),
                                        egui::pos2(cx, canvas_rect.bottom()),
                                    ],
                                    sym_stroke,
                                );
                                if sym >= 2 {
                                    let cy = canvas_rect.center().y;
                                    cp.line_segment(
                                        [
                                            egui::pos2(canvas_rect.left(), cy),
                                            egui::pos2(canvas_rect.right(), cy),
                                        ],
                                        sym_stroke,
                                    );
                                }
                            }

                            // Red center click-point crosshair guide
                            if qol.cursor_maker_show_hotspot {
                                let c = canvas_rect.center();
                                let hs_stroke = egui::Stroke::new(
                                    1.2_f32,
                                    egui::Color32::from_rgba_unmultiplied(255, 70, 85, 210),
                                );
                                cp.line_segment(
                                    [egui::pos2(c.x - 10.0, c.y), egui::pos2(c.x - 2.0, c.y)],
                                    hs_stroke,
                                );
                                cp.line_segment(
                                    [egui::pos2(c.x + 2.0, c.y), egui::pos2(c.x + 10.0, c.y)],
                                    hs_stroke,
                                );
                                cp.line_segment(
                                    [egui::pos2(c.x, c.y - 10.0), egui::pos2(c.x, c.y - 2.0)],
                                    hs_stroke,
                                );
                                cp.line_segment(
                                    [egui::pos2(c.x, c.y + 2.0), egui::pos2(c.x, c.y + 10.0)],
                                    hs_stroke,
                                );
                            }

                            // Hover brush outline preview
                            if let Some(hpos) = canvas_resp.hover_pos() {
                                let (hx, hy) = pos_to_cell(hpos);
                                let (min_c, span) = if qol.cursor_maker_tool <= 2 {
                                    match brush {
                                        2 => ((hx, hy), 2),
                                        3 => ((hx - 1, hy - 1), 3),
                                        _ => ((hx, hy), 1),
                                    }
                                } else {
                                    ((hx, hy), 1)
                                };
                                let hrect = egui::Rect::from_min_size(
                                    egui::pos2(
                                        canvas_rect.left() + min_c.0 as f32 * cell_px,
                                        canvas_rect.top() + min_c.1 as f32 * cell_px,
                                    ),
                                    egui::vec2(span as f32 * cell_px, span as f32 * cell_px),
                                );
                                cp.rect_stroke(
                                    hrect,
                                    0.0,
                                    egui::Stroke::new(1.2_f32, palette.accent_primary),
                                );
                            }

                            cp.rect_stroke(
                                canvas_rect,
                                4.0,
                                egui::Stroke::new(1.2_f32, palette.card_border),
                            );
                        };

                        let render_canvas_actions = |ui: &mut egui::Ui,
                                                     stacked: bool,
                                                     spec: &mut CursorMakerSpec,
                                                     qol: &mut crate::ui::tabs::QolUiState,
                                                     pixels: &mut Vec<[u8; 4]>,
                                                     canvas_modified: &mut bool,
                                                     pending_status: &mut Option<(String, bool)>| {
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Canvas Actions"))
                                    .strong()
                                    .size(11.0),
                            );
                            ui.add_space(2.0);
                            let mut trigger_undo = false;
                            let mut trigger_stamp = false;
                            let mut trigger_import = false;
                            let can_undo = !qol.cursor_maker_undo_stack.is_empty();
                            if stacked {
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add_enabled(
                                            can_undo,
                                            egui::Button::new(tr_str(ui_lang, "Undo")),
                                        )
                                        .clicked()
                                    {
                                        trigger_undo = true;
                                    }
                                    if ui
                                        .small_button(tr_str(ui_lang, "Stamp Current Shape"))
                                        .on_hover_text(tr_str(
                                            ui_lang,
                                            "Copies your Shape Builder design onto this canvas so you can draw on top of it.",
                                        ))
                                        .clicked()
                                    {
                                        trigger_stamp = true;
                                    }
                                    if ui
                                        .small_button(tr_str(ui_lang, "Import Image..."))
                                        .on_hover_text(tr_str(
                                            ui_lang,
                                            "Import any PNG, GIF, CUR, ICO, JPEG, or WebP onto the 32x32 canvas to edit or animate.",
                                        ))
                                        .clicked()
                                    {
                                        trigger_import = true;
                                    }
                                });
                            } else {
                                if ui
                                    .add_enabled(
                                        can_undo,
                                        egui::Button::new(tr_str(ui_lang, "Undo")),
                                    )
                                    .clicked()
                                {
                                    trigger_undo = true;
                                }
                                if ui
                                    .small_button(tr_str(ui_lang, "Stamp Current Shape"))
                                    .on_hover_text(tr_str(
                                        ui_lang,
                                        "Copies your Shape Builder design onto this canvas so you can draw on top of it.",
                                    ))
                                    .clicked()
                                {
                                    trigger_stamp = true;
                                }
                                if ui
                                    .small_button(tr_str(ui_lang, "Import Image..."))
                                    .on_hover_text(tr_str(
                                        ui_lang,
                                        "Import any PNG, GIF, CUR, ICO, JPEG, or WebP onto the 32x32 canvas to edit or animate.",
                                    ))
                                    .clicked()
                                {
                                    trigger_import = true;
                                }
                            }

                            if trigger_undo {
                                if let Some(prev_rle) = qol.cursor_maker_undo_stack.pop() {
                                    spec.canvas_rle = prev_rle;
                                    *pixels =
                                        cursor_studio::decode_canvas_pixels(&spec.canvas_rle);
                                    *canvas_modified = false;
                                }
                            }
                            if trigger_stamp {
                                push_maker_undo(
                                    &mut qol.cursor_maker_undo_stack,
                                    &spec.canvas_rle,
                                );
                                *pixels = cursor_studio::stamp_shape_to_canvas(spec);
                                *canvas_modified = true;
                            }
                            if trigger_import {
                                if let Some(path) = super::pick_cursor_file() {
                                    match std::fs::metadata(&path) {
                                        Ok(meta)
                                            if meta.len() as usize
                                                > cursor_decoder::MAX_CURSOR_FILE_BYTES =>
                                        {
                                            *pending_status = Some((
                                                tr_str(
                                                    ui_lang,
                                                    "Selected image is too large (max 16 MB).",
                                                )
                                                .to_string(),
                                                true,
                                            ));
                                        }
                                        Ok(_) => match std::fs::read(&path) {
                                            Ok(bytes) => {
                                                match cursor_studio::import_image_bytes_to_canvas(
                                                    &bytes,
                                                ) {
                                                    Ok(imported) => {
                                                        push_maker_undo(
                                                            &mut qol.cursor_maker_undo_stack,
                                                            &spec.canvas_rle,
                                                        );
                                                        *pixels = imported;
                                                        *canvas_modified = true;
                                                        *pending_status = Some((
                                                            tr_str(
                                                                ui_lang,
                                                                "Imported image onto the 32x32 draw canvas!",
                                                            )
                                                            .to_string(),
                                                            false,
                                                        ));
                                                    }
                                                    Err(e) => {
                                                        *pending_status = Some((e, true));
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                *pending_status = Some((
                                                    format!("Could not read image: {}", e),
                                                    true,
                                                ));
                                            }
                                        },
                                        Err(e) => {
                                            *pending_status = Some((
                                                format!("Could not open image: {}", e),
                                                true,
                                            ));
                                        }
                                    }
                                }
                            }

                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button(tr_str(ui_lang, "Flip H")).clicked() {
                                    push_maker_undo(
                                        &mut qol.cursor_maker_undo_stack,
                                        &spec.canvas_rle,
                                    );
                                    cursor_studio::transform_canvas(
                                        pixels,
                                        CanvasTransform::FlipHorizontal,
                                    );
                                    *canvas_modified = true;
                                }
                                if ui.small_button(tr_str(ui_lang, "Flip V")).clicked() {
                                    push_maker_undo(
                                        &mut qol.cursor_maker_undo_stack,
                                        &spec.canvas_rle,
                                    );
                                    cursor_studio::transform_canvas(
                                        pixels,
                                        CanvasTransform::FlipVertical,
                                    );
                                    *canvas_modified = true;
                                }
                                if ui.small_button(tr_str(ui_lang, "Rotate 90")).clicked() {
                                    push_maker_undo(
                                        &mut qol.cursor_maker_undo_stack,
                                        &spec.canvas_rle,
                                    );
                                    cursor_studio::transform_canvas(
                                        pixels,
                                        CanvasTransform::Rotate90Cw,
                                    );
                                    *canvas_modified = true;
                                }
                                if stacked
                                    && icon_small_button(
                                        ui,
                                        UiIcon::Trash,
                                        egui::Color32::from_rgb(255, 115, 115),
                                        tr_str(ui_lang, "Clear Canvas"),
                                    )
                                    .clicked()
                                    && !spec.canvas_rle.is_empty()
                                {
                                    push_maker_undo(
                                        &mut qol.cursor_maker_undo_stack,
                                        &spec.canvas_rle,
                                    );
                                    cursor_studio::transform_canvas(pixels, CanvasTransform::Clear);
                                    *canvas_modified = true;
                                }
                            });

                            ui.add_space(3.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(tr_str(ui_lang, "Nudge Canvas:"))
                                        .size(10.5)
                                        .color(palette.text_muted),
                                );
                                for (lbl, op) in [
                                    ("Left", CanvasTransform::NudgeLeft),
                                    ("Up", CanvasTransform::NudgeUp),
                                    ("Down", CanvasTransform::NudgeDown),
                                    ("Right", CanvasTransform::NudgeRight),
                                ] {
                                    if ui.small_button(tr_str(ui_lang, lbl)).clicked() {
                                        push_maker_undo(
                                            &mut qol.cursor_maker_undo_stack,
                                            &spec.canvas_rle,
                                        );
                                        cursor_studio::transform_canvas(pixels, op);
                                        *canvas_modified = true;
                                    }
                                }
                            });

                            if !stacked {
                                ui.add_space(4.0);
                                if icon_small_button(
                                    ui,
                                    UiIcon::Trash,
                                    egui::Color32::from_rgb(255, 115, 115),
                                    tr_str(ui_lang, "Clear Canvas"),
                                )
                                .clicked()
                                    && !spec.canvas_rle.is_empty()
                                {
                                    push_maker_undo(
                                        &mut qol.cursor_maker_undo_stack,
                                        &spec.canvas_rle,
                                    );
                                    cursor_studio::transform_canvas(pixels, CanvasTransform::Clear);
                                    *canvas_modified = true;
                                }
                            }
                        };

                        if side_by_side {
                            let actions_w = (canvas_avail_w - canvas_side - 12.0).max(120.0);
                            ui.horizontal_top(|ui| {
                                render_draw_canvas(
                                    ui,
                                    spec,
                                    qol,
                                    &mut pixels,
                                    &mut canvas_modified,
                                );
                                ui.add_space(8.0);
                                ui.vertical(|ui| {
                                    ui.set_max_width(actions_w);
                                    render_canvas_actions(
                                        ui,
                                        false,
                                        spec,
                                        qol,
                                        &mut pixels,
                                        &mut canvas_modified,
                                        pending_status,
                                    );
                                });
                            });
                        } else {
                            render_draw_canvas(ui, spec, qol, &mut pixels, &mut canvas_modified);
                            ui.add_space(6.0);
                            render_canvas_actions(
                                ui,
                                true,
                                spec,
                                qol,
                                &mut pixels,
                                &mut canvas_modified,
                                pending_status,
                            );
                        }

                        if canvas_modified {
                            spec.canvas_rle = cursor_studio::encode_canvas_pixels(&pixels);
                        }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // Outline, Soft Glow & Optional Tilt on top of Freehand art
                        render_maker_outline_row(ui, ui_lang, &palette, spec);
                        render_maker_glow_row(ui, ui_lang, &palette, spec);
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::Slider::new(&mut spec.rotation_deg, -180..=180)
                                    .text(tr_str(ui_lang, "Tilt / Angle"))
                                    .suffix(" deg"),
                            );
                            if spec.rotation_deg != 0 && ui.small_button("0 deg").clicked() {
                                spec.rotation_deg = 0;
                            }
                        });

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // STEP 3: Optional Animation on top of hand-drawn pixel art!
                        render_maker_animation_step(ui, ui_lang, &palette, spec);
                    }
            };

            let maker_avail_w = ui.available_width();
            if maker_avail_w >= 590.0 {
                let right_col_w = (maker_avail_w - 202.0).max(200.0);
                ui.horizontal_top(|ui| {
                    // --- LEFT COLUMN: Live Zoomed Preview + Apply Button ---
                    ui.vertical(|ui| {
                        ui.set_width(188.0);
                        ui.label(
                            egui::RichText::new(tr_str(ui_lang, "Live Preview (2x Zoom)"))
                                .strong()
                                .size(11.5),
                        );
                        ui.add_space(4.0);
                        paint_maker_preview_box(
                            ui,
                            128.0,
                            window.qol.cursor_maker_show_hotspot,
                        );
                        ui.add_space(4.0);
                        render_maker_preview_controls(
                            ui,
                            false,
                            &mut window.qol,
                            &mut apply_clicked,
                            &mut reset_clicked,
                        );
                    });

                    ui.add_space(10.0);

                    // --- RIGHT COLUMN: Shape Builder OR Freehand Draw Canvas ---
                    ui.vertical(|ui| {
                        ui.set_max_width(right_col_w);
                        render_maker_editor(
                            ui,
                            &mut window.config.cursor_maker_spec,
                            &mut window.qol,
                            &mut pending_status,
                        );
                    });
                });
            } else {
                // Stacked narrow layout: compact preview + Apply header row above full-width editor
                if maker_avail_w >= 320.0 {
                    let ctrl_w = (maker_avail_w - 112.0).max(140.0);
                    ui.horizontal_top(|ui| {
                        paint_maker_preview_box(
                            ui,
                            96.0,
                            window.qol.cursor_maker_show_hotspot,
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(ctrl_w);
                            ui.label(
                                egui::RichText::new(tr_str(ui_lang, "Live Preview (2x Zoom)"))
                                    .strong()
                                    .size(11.5),
                            );
                            render_maker_preview_controls(
                                ui,
                                true,
                                &mut window.qol,
                                &mut apply_clicked,
                                &mut reset_clicked,
                            );
                        });
                    });
                } else {
                    ui.label(
                        egui::RichText::new(tr_str(ui_lang, "Live Preview (2x Zoom)"))
                            .strong()
                            .size(11.5),
                    );
                    ui.add_space(4.0);
                    paint_maker_preview_box(
                        ui,
                        96.0_f32.min(maker_avail_w.max(64.0)),
                        window.qol.cursor_maker_show_hotspot,
                    );
                    ui.add_space(4.0);
                    render_maker_preview_controls(
                        ui,
                        true,
                        &mut window.qol,
                        &mut apply_clicked,
                        &mut reset_clicked,
                    );
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                render_maker_editor(
                    ui,
                    &mut window.config.cursor_maker_spec,
                    &mut window.qol,
                    &mut pending_status,
                );
            }

            if reset_clicked {
                window.config.cursor_maker_spec = CursorMakerSpec::default();
                window.qol.cursor_maker_draw_prev_px = None;
                window.qol.cursor_maker_line_start = None;
            }

            if apply_clicked {
                match window.apply_cursor_maker_to_active_target() {
                    Ok(_rel_name) => {
                        applied_cursor = true;
                    }
                    Err(e) => {
                        pending_status = Some((e, true));
                    }
                }
            }
        });

        if let Some((msg, is_err)) = pending_status {
            window.status_msg = Some((msg, is_err, Instant::now()));
        }

        applied_cursor
    }

    fn render_cursor_live_preview(window: &mut MainWindow, ui: &mut egui::Ui) -> bool {
        let ui_lang = effective_language(&window.config);
        let palette = ThemePalette::for_config(&window.config);
        let active_role = window.active_preview_cursor_role();
        let key = window.cursor_preview_cache_key();
        let needs_reload = window
            .cursor_preview_cache
            .as_ref()
            .map_or(true, |(cached_key, _)| cached_key != &key);

        if needs_reload {
            let loaded = match AssetModManager::load_cursor_asset_for_preview_role(
                &window.config,
                active_role,
            ) {
                Ok((asset, source_label)) => {
                    if asset.frames.is_empty() {
                        Err("Cursor asset contains zero frames.".to_string())
                    } else {
                        let mut decoded_frames = Vec::with_capacity(asset.frames.len());
                        for frame in &asset.frames {
                            let auto_hotspot_px =
                                if window.config.cursor_theme == CursorTheme::Custom {
                                    cursor_decoder::detect_auto_hotspot_px(frame)
                                } else {
                                    (frame.width / 2, frame.height / 2)
                                };
                            let image = build_preview_color_image(frame);
                            decoded_frames.push(DecodedPreviewFrame {
                                width: frame.width,
                                height: frame.height,
                                delay_ms: frame.delay_ms,
                                native_hotspot: frame.native_hotspot,
                                auto_hotspot_px,
                                image,
                            });
                        }
                        let tex = ui.ctx().load_texture(
                            format!("cursor_preview_{}", key),
                            Arc::clone(&decoded_frames[0].image),
                            egui::TextureOptions::LINEAR,
                        );
                        let theme_has_overlay = window.config.cursor_theme == CursorTheme::Custom
                            && (asset.is_animated
                                || AssetModManager::is_animated_custom_cursor(&window.config));
                        Ok(CursorPreviewData {
                            format_label: asset.format_label.to_string(),
                            source_label,
                            is_animated: asset.is_animated,
                            theme_has_overlay,
                            frames: decoded_frames,
                            tex,
                            last_uploaded_frame_idx: 0,
                            anim_playing: true,
                            anim_idx: 0,
                            anim_last_step: Instant::now(),
                            test_clicks: 0,
                            last_test_click: None,
                        })
                    }
                }
                Err(err) => Err(err),
            };
            window.cursor_preview_cache = Some((key, loaded));
        }

        let uv_full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let ppp = ui.ctx().pixels_per_point().max(1.0);
        let is_custom = window.config.cursor_theme == CursorTheme::Custom;
        let mut slot_cfg = window.read_editable_cursor_slot(active_role);
        let orig_slot_cfg = slot_cfg.clone();

        StyleManager::inset_frame(&palette).show(ui, |ui| {
            match window.cursor_preview_cache.as_mut().map(|(_, r)| r) {
                Some(Ok(data)) if !data.frames.is_empty() => {
                    // Advance animated preview clock cleanly when .ani or .gif is playing
                    if data.is_animated && data.anim_playing {
                        let cur_delay = data.frames[data.anim_idx % data.frames.len()]
                            .delay_ms
                            .clamp(20, 5000);
                        let elapsed_ms = data.anim_last_step.elapsed().as_millis() as u64;
                        if elapsed_ms >= cur_delay as u64 {
                            data.anim_idx = (data.anim_idx + 1) % data.frames.len();
                            data.anim_last_step = Instant::now();
                        }
                        let should_animate = ui.ctx().input(|i| {
                            i.viewport().focused.unwrap_or(true) || i.pointer.has_pointer()
                        });
                        if should_animate {
                            ui.ctx().request_repaint_after(Duration::from_millis(
                                (cur_delay as u64).min(60),
                            ));
                        }
                    } else if !data.is_animated {
                        data.anim_idx = 0;
                    } else {
                        data.anim_idx = slot_cfg.frame_index.min(data.frames.len() - 1);
                    }

                    if slot_cfg.frame_index >= data.frames.len() {
                        slot_cfg.frame_index = 0;
                    }

                    let display_idx = data.anim_idx.min(data.frames.len() - 1);
                    if display_idx != data.last_uploaded_frame_idx {
                        data.tex.set(
                            Arc::clone(&data.frames[display_idx].image),
                            egui::TextureOptions::LINEAR,
                        );
                        data.last_uploaded_frame_idx = display_idx;
                    }
                    let fw = data.frames[display_idx].width.max(1);
                    let fh = data.frames[display_idx].height.max(1);
                    let native_hs = data.frames[display_idx].native_hotspot;
                    let auto_hs = data.frames[display_idx].auto_hotspot_px;
                    let tex_id = data.tex.id();

                    // Resolve effective click-point hotspot in source frame pixels
                    let (src_hx, src_hy) = if !is_custom {
                        (fw / 2, fh / 2)
                    } else {
                        match slot_cfg.hotspot_mode {
                            CursorHotspotMode::Auto => auto_hs,
                            CursorHotspotMode::TopLeft => (0, 0),
                            CursorHotspotMode::Center => (fw / 2, fh / 2),
                            CursorHotspotMode::Custom => {
                                let nx = slot_cfg.hotspot_x.clamp(0.0, 1.0);
                                let ny = slot_cfg.hotspot_y.clamp(0.0, 1.0);
                                (
                                    (nx * fw.saturating_sub(1) as f32).round() as u32,
                                    (ny * fh.saturating_sub(1) as f32).round() as u32,
                                )
                            }
                        }
                    };

                    // Compute effective scaled dimensions & baked Roblox canvas preview info
                    let max_dim = fw.max(fh);
                    let desired_max = if is_custom && slot_cfg.size_px > 0 {
                        slot_cfg.size_px.clamp(16, 96)
                    } else if is_custom && max_dim > 80 {
                        48
                    } else {
                        max_dim
                    };
                    let scale_f = (desired_max as f32) / (max_dim as f32);
                    let scaled_w = ((fw as f32) * scale_f).round().max(1.0);
                    let scaled_h = ((fh as f32) * scale_f).round().max(1.0);
                    let scaled_hx = ((src_hx as f32) * scale_f).round().min(scaled_w - 1.0);
                    let scaled_hy = ((src_hy as f32) * scale_f).round().min(scaled_h - 1.0);

                    let baked_half = (scaled_hx as u32)
                        .max((scaled_w as u32).saturating_sub(scaled_hx as u32))
                        .max(scaled_hy as u32)
                        .max((scaled_h as u32).saturating_sub(scaled_hy as u32))
                        .clamp(16, 96);
                    let baked_canvas = baked_half * 2;

                    let draw_size =
                        egui::vec2((scaled_w / ppp).min(96.0), (scaled_h / ppp).min(96.0));
                    let hotspot_norm = [
                        (scaled_hx / scaled_w).clamp(0.0, 1.0),
                        (scaled_hy / scaled_h).clamp(0.0, 1.0),
                    ];

                    let hit_flash = data
                        .last_test_click
                        .map_or(false, |t| t.elapsed() < Duration::from_millis(450));
                    if hit_flash {
                        ui.ctx().request_repaint_after(Duration::from_millis(60));
                    }

                    // Row 1: Dark & Light Hover + Live Click-Accuracy Test Pads (responsive side-by-side or stacked)
                    let row1_avail = ui.available_width();
                    let pad_size = egui::vec2(
                        (draw_size.x + 88.0).max(152.0).min(row1_avail.max(110.0)),
                        (draw_size.y + 46.0).max(112.0),
                    );
                    let render_test_pads = |ui: &mut egui::Ui, data: &mut CursorPreviewData| {
                        let swatches = [
                            (
                                tr_str(ui_lang, "Dark (Hover & Click Target)"),
                                egui::Color32::from_rgb(20, 24, 34),
                                palette.card_border,
                            ),
                            (
                                tr_str(ui_lang, "Light (Hover & Click Target)"),
                                egui::Color32::from_rgb(220, 226, 236),
                                egui::Color32::from_rgb(140, 152, 174),
                            ),
                        ];
                        for (swatch_label, fill, border) in swatches {
                            let (rect, resp) =
                                ui.allocate_exact_size(pad_size, egui::Sense::click());
                            let painter = ui.painter().with_clip_rect(rect);
                            painter.rect_filled(rect, egui::Rounding::same(5.0), fill);
                            painter.rect_stroke(
                                rect,
                                egui::Rounding::same(5.0),
                                egui::Stroke::new(1.0_f32, border),
                            );

                            let label_color = if fill.r() > 128 {
                                egui::Color32::from_rgb(52, 60, 76)
                            } else {
                                egui::Color32::from_rgb(145, 160, 185)
                            };
                            painter.text(
                                egui::pos2(rect.left() + 6.0, rect.top() + 4.0),
                                egui::Align2::LEFT_TOP,
                                swatch_label,
                                egui::FontId::proportional(9.5),
                                label_color,
                            );

                            // Mini live Click-Test target button centered inside the pad
                            let btn_rect = egui::Rect::from_center_size(
                                rect.center() + egui::vec2(0.0, 6.0),
                                egui::vec2(72.0, 22.0),
                            );
                            let hover_on_btn =
                                resp.hover_pos().map_or(false, |p| btn_rect.contains(p));
                            if resp.clicked() && hover_on_btn {
                                data.test_clicks = data.test_clicks.saturating_add(1);
                                data.last_test_click = Some(Instant::now());
                            }
                            let btn_fill = if hit_flash {
                                egui::Color32::from_rgb(40, 195, 110)
                            } else if hover_on_btn {
                                palette.selection_fill
                            } else if fill.r() > 128 {
                                egui::Color32::from_rgb(185, 195, 212)
                            } else {
                                palette.button_fill
                            };
                            painter.rect_filled(btn_rect, egui::Rounding::same(4.0), btn_fill);
                            painter.rect_stroke(
                                btn_rect,
                                egui::Rounding::same(4.0),
                                egui::Stroke::new(1.0_f32, palette.accent_primary),
                            );
                            let btn_txt = if hit_flash {
                                tr_owned(ui_lang, &format!("Hit! #{}", data.test_clicks))
                            } else {
                                tr_str(ui_lang, "Click Me").to_string()
                            };
                            let btn_txt_color = if hit_flash || hover_on_btn || fill.r() <= 128 {
                                egui::Color32::WHITE
                            } else {
                                egui::Color32::from_rgb(20, 26, 38)
                            };
                            painter.text(
                                btn_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                btn_txt,
                                egui::FontId::proportional(10.5),
                                btn_txt_color,
                            );

                            let active_hover = resp.hovered();
                            let anchor_pos = if active_hover {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                                resp.hover_pos().unwrap_or(rect.center())
                            } else {
                                rect.left_bottom() + egui::vec2(26.0, -24.0)
                            };

                            // Place sprite so its resolved click tip sits directly under the mouse
                            let min_pos = anchor_pos
                                - egui::vec2(
                                    draw_size.x * hotspot_norm[0],
                                    draw_size.y * hotspot_norm[1],
                                );
                            let img_rect = egui::Rect::from_min_size(min_pos, draw_size);
                            painter.image(tex_id, img_rect, uv_full, egui::Color32::WHITE);
                        }
                    };

                    let render_preview_meta = |ui: &mut egui::Ui, data: &CursorPreviewData| {
                        ui.label(
                            egui::RichText::new(tr_owned(
                                ui_lang,
                                &format!(
                                    "Live Cursor Preview - {} ({})",
                                    tr_str(ui_lang, active_role.label()),
                                    data.format_label
                                ),
                            ))
                            .strong()
                            .size(12.0)
                            .color(palette.accent_primary),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} ({} x {} px)",
                                data.source_label, fw, fh
                            ))
                            .size(11.0),
                        );
                        if is_custom {
                            let baked_info = if data.is_animated {
                                tr_owned(
                                    ui_lang,
                                    &format!(
                                        "Live Animated Overlay: Auto-enabled for Player & Studio ({} frames, Windowed & Fullscreen)",
                                        data.frames.len()
                                    ),
                                )
                            } else if data.theme_has_overlay {
                                tr_str(
                                    ui_lang,
                                    "Live Multi-State Overlay: Switches cleanly between slots in Player & Studio",
                                )
                                .to_string()
                            } else {
                                tr_owned(
                                    ui_lang,
                                    &format!(
                                        "Baked Roblox PNG: {} x {} px (click tip centered at {}, {})",
                                        baked_canvas, baked_canvas, baked_half, baked_half
                                    ),
                                )
                            };
                            ui.label(
                                egui::RichText::new(baked_info)
                                    .size(10.5)
                                    .color(egui::Color32::from_rgb(140, 235, 185)),
                            );
                        }
                        ui.label(
                            egui::RichText::new(tr_str(
                                ui_lang,
                                "Hover Dark or Light and aim your cursor tip at 'Click Me' to verify alignment live!",
                            ))
                            .size(10.5)
                            .color(palette.text_muted),
                        );
                    };

                    if row1_avail >= (pad_size.x * 2.0 + 180.0).max(520.0) {
                        let meta_w = (row1_avail - pad_size.x * 2.0 - 24.0).max(140.0);
                        ui.horizontal_top(|ui| {
                            render_test_pads(ui, data);
                            ui.vertical(|ui| {
                                ui.set_max_width(meta_w);
                                render_preview_meta(ui, data);
                            });
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            render_test_pads(ui, data);
                        });
                        ui.add_space(6.0);
                        render_preview_meta(ui, data);
                    }

                    // Row 2: Interactive Click-Point (Hotspot), Size & Frame Adjuster (Custom Cursor only)
                    if is_custom {
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(tr_owned(
                                ui_lang,
                                &format!(
                                    "Click-Point (Hotspot) & Size Adjuster ({}) -- Click or drag on the cursor below to set the exact click tip",
                                    tr_str(ui_lang, active_role.label())
                                ),
                            ))
                            .strong()
                            .size(11.5)
                            .color(palette.accent_secondary),
                        );
                        ui.add_space(5.0);

                        let mut pending_custom_px: Option<(u32, u32)> = None;

                        let render_align_canvas =
                            |ui: &mut egui::Ui, pending_custom_px: &mut Option<(u32, u32)>| {
                                // Zoomed interactive 144x144 checkerboard alignment canvas
                                let editor_box = 144.0_f32;
                                let (ed_rect, ed_resp) = ui.allocate_exact_size(
                                    egui::vec2(editor_box, editor_box),
                                    egui::Sense::click_and_drag(),
                                );
                                let ed_painter = ui.painter().with_clip_rect(ed_rect);

                                // Checkerboard transparency grid
                                let cell = 12.0_f32;
                                let cols = (editor_box / cell).ceil() as usize;
                                for r in 0..cols {
                                    for c in 0..cols {
                                        let col = if (r + c) % 2 == 0 {
                                            egui::Color32::from_rgb(38, 44, 56)
                                        } else {
                                            egui::Color32::from_rgb(54, 62, 78)
                                        };
                                        let cell_rect = egui::Rect::from_min_size(
                                            ed_rect.min
                                                + egui::vec2(c as f32 * cell, r as f32 * cell),
                                            egui::vec2(cell, cell),
                                        );
                                        ed_painter.rect_filled(cell_rect, egui::Rounding::ZERO, col);
                                    }
                                }

                                // Fit cursor frame cleanly inside padded alignment square
                                let inner_max = editor_box - 12.0;
                                let fit_scale = (inner_max / fw as f32).min(inner_max / fh as f32);
                                let sprite_rect = egui::Rect::from_center_size(
                                    ed_rect.center(),
                                    egui::vec2(fw as f32 * fit_scale, fh as f32 * fit_scale),
                                );
                                ed_painter.image(tex_id, sprite_rect, uv_full, egui::Color32::WHITE);
                                ed_painter.rect_stroke(
                                    sprite_rect,
                                    egui::Rounding::ZERO,
                                    egui::Stroke::new(1.0_f32, palette.button_stroke),
                                );

                                // Click or drag anywhere inside editor box to place the exact click tip
                                if ed_resp.clicked() || ed_resp.dragged() {
                                    if let Some(pos) = ed_resp.interact_pointer_pos() {
                                        let rx = ((pos.x - sprite_rect.left()) / sprite_rect.width())
                                            .clamp(0.0, 1.0);
                                        let ry = ((pos.y - sprite_rect.top()) / sprite_rect.height())
                                            .clamp(0.0, 1.0);
                                        let px = (rx * fw.saturating_sub(1) as f32).round() as u32;
                                        let py = (ry * fh.saturating_sub(1) as f32).round() as u32;
                                        *pending_custom_px = Some((px, py));
                                    }
                                }

                                // Draw bright high-contrast click-point crosshair on top of the zoomed sprite
                                let cur_x_frac = if fw > 1 {
                                    src_hx as f32 / (fw - 1) as f32
                                } else {
                                    0.5
                                };
                                let cur_y_frac = if fh > 1 {
                                    src_hy as f32 / (fh - 1) as f32
                                } else {
                                    0.5
                                };
                                let cross_pos = egui::pos2(
                                    sprite_rect.left() + cur_x_frac * sprite_rect.width(),
                                    sprite_rect.top() + cur_y_frac * sprite_rect.height(),
                                );
                                let cross_shadow = egui::Stroke::new(3.0_f32, egui::Color32::BLACK);
                                let cross_fg =
                                    egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(255, 65, 95));
                                let arm = 10.0_f32;
                                ed_painter.line_segment(
                                    [
                                        cross_pos - egui::vec2(arm, 0.0),
                                        cross_pos + egui::vec2(arm, 0.0),
                                    ],
                                    cross_shadow,
                                );
                                ed_painter.line_segment(
                                    [
                                        cross_pos - egui::vec2(0.0, arm),
                                        cross_pos + egui::vec2(0.0, arm),
                                    ],
                                    cross_shadow,
                                );
                                ed_painter.line_segment(
                                    [
                                        cross_pos - egui::vec2(arm, 0.0),
                                        cross_pos + egui::vec2(arm, 0.0),
                                    ],
                                    cross_fg,
                                );
                                ed_painter.line_segment(
                                    [
                                        cross_pos - egui::vec2(0.0, arm),
                                        cross_pos + egui::vec2(0.0, arm),
                                    ],
                                    cross_fg,
                                );
                                ed_painter.circle_stroke(
                                    cross_pos,
                                    4.0,
                                    egui::Stroke::new(1.5_f32, palette.accent_primary),
                                );
                                ed_painter.rect_stroke(
                                    ed_rect,
                                    egui::Rounding::same(4.0),
                                    egui::Stroke::new(1.2_f32, palette.card_border),
                                );
                            };

                        let render_hotspot_controls = |ui: &mut egui::Ui,
                                                       slot_cfg: &mut CursorSlotConfig,
                                                       data: &mut CursorPreviewData,
                                                       pending_custom_px: &mut Option<(u32, u32)>| {
                            let native_note = if slot_cfg.hotspot_mode == CursorHotspotMode::Auto
                                && native_hs.is_some()
                            {
                                " (Native .cur/.ani header)"
                            } else {
                                ""
                            };
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(tr_owned(
                                        ui_lang,
                                        &format!(
                                            "Click Point: ({}, {}) px{}",
                                            src_hx, src_hy, native_note
                                        ),
                                    ))
                                    .monospace()
                                    .size(11.0),
                                )
                                .wrap(),
                            );

                            // Preset buttons
                            ui.horizontal_wrapped(|ui| {
                                ui.selectable_value(
                                    &mut slot_cfg.hotspot_mode,
                                    CursorHotspotMode::Auto,
                                    tr_str(ui_lang, "Auto"),
                                );
                                ui.selectable_value(
                                    &mut slot_cfg.hotspot_mode,
                                    CursorHotspotMode::TopLeft,
                                    tr_str(ui_lang, "Top-Left (0,0)"),
                                );
                                ui.selectable_value(
                                    &mut slot_cfg.hotspot_mode,
                                    CursorHotspotMode::Center,
                                    tr_str(ui_lang, "Center"),
                                );
                                if ui.small_button(tr_str(ui_lang, "Up")).clicked() {
                                    *pending_custom_px = Some((src_hx, src_hy.saturating_sub(1)));
                                }
                                if ui.small_button(tr_str(ui_lang, "Down")).clicked() {
                                    *pending_custom_px = Some((src_hx, src_hy.saturating_add(1)));
                                }
                                if ui.small_button(tr_str(ui_lang, "Left")).clicked() {
                                    *pending_custom_px = Some((src_hx.saturating_sub(1), src_hy));
                                }
                                if ui.small_button(tr_str(ui_lang, "Right")).clicked() {
                                    *pending_custom_px = Some((src_hx.saturating_add(1), src_hy));
                                }
                            });

                            // Fine X / Y pixel sliders
                            let mut edit_hx = src_hx;
                            let mut edit_hy = src_hy;
                            if ui
                                .add(
                                    egui::Slider::new(&mut edit_hx, 0..=fw.saturating_sub(1))
                                        .text(tr_str(ui_lang, "Tip X (px)")),
                                )
                                .changed()
                            {
                                *pending_custom_px = Some((edit_hx, src_hy));
                            }
                            if ui
                                .add(
                                    egui::Slider::new(&mut edit_hy, 0..=fh.saturating_sub(1))
                                        .text(tr_str(ui_lang, "Tip Y (px)")),
                                )
                                .changed()
                            {
                                *pending_custom_px = Some((src_hx, edit_hy));
                            }

                            // Cursor size override (Auto vs 16-96px)
                            ui.horizontal_wrapped(|ui| {
                                let mut auto_size = slot_cfg.size_px == 0;
                                if ui
                                    .checkbox(&mut auto_size, tr_str(ui_lang, "Auto Size"))
                                    .changed()
                                {
                                    slot_cfg.size_px =
                                        if auto_size { 0 } else { desired_max.clamp(16, 96) };
                                }
                                if !auto_size {
                                    let mut sz_px = slot_cfg.size_px.clamp(16, 96);
                                    if ui
                                        .add(egui::Slider::new(&mut sz_px, 16..=96).text("px"))
                                        .changed()
                                    {
                                        slot_cfg.size_px = sz_px;
                                    }
                                }
                            });

                            // Animated .ani / .gif frame controls
                            if data.is_animated {
                                let total_frames = data.frames.len();
                                ui.horizontal_wrapped(|ui| {
                                    let (play_icon, play_lbl) = if data.anim_playing {
                                        (UiIcon::Pause, tr_str(ui_lang, "Pause"))
                                    } else {
                                        (UiIcon::Play, tr_str(ui_lang, "Play"))
                                    };
                                    if icon_small_button(
                                        ui,
                                        play_icon,
                                        palette.accent_primary,
                                        play_lbl,
                                    )
                                    .clicked()
                                    {
                                        data.anim_playing = !data.anim_playing;
                                        data.anim_last_step = Instant::now();
                                    }
                                    let mut static_frame_1 =
                                        (slot_cfg.frame_index + 1).clamp(1, total_frames);
                                    if ui
                                        .add(
                                            egui::Slider::new(
                                                &mut static_frame_1,
                                                1..=total_frames,
                                            )
                                            .text(tr_str(ui_lang, "Preview Frame")),
                                        )
                                        .on_hover_text(tr_str(
                                            ui_lang,
                                            "Inspect individual frames here. Animated .ani and .gif cursors automatically play all frames live in both Roblox Player and Roblox Studio (windowed or fullscreen) with live hot-reload.",
                                        ))
                                        .changed()
                                    {
                                        slot_cfg.frame_index = static_frame_1 - 1;
                                        data.anim_playing = false;
                                        data.anim_idx = static_frame_1 - 1;
                                    }
                                });
                            }
                        };

                        let row2_avail = ui.available_width();
                        if row2_avail >= 430.0 {
                            let ctrl_w = (row2_avail - 160.0).max(160.0);
                            ui.horizontal_top(|ui| {
                                render_align_canvas(ui, &mut pending_custom_px);
                                ui.add_space(8.0);
                                ui.vertical(|ui| {
                                    ui.set_max_width(ctrl_w);
                                    render_hotspot_controls(
                                        ui,
                                        &mut slot_cfg,
                                        data,
                                        &mut pending_custom_px,
                                    );
                                });
                            });
                        } else {
                            render_align_canvas(ui, &mut pending_custom_px);
                            ui.add_space(6.0);
                            render_hotspot_controls(
                                ui,
                                &mut slot_cfg,
                                data,
                                &mut pending_custom_px,
                            );
                        }

                        if let Some((new_x, new_y)) = pending_custom_px {
                            let cx = new_x.min(fw.saturating_sub(1));
                            let cy = new_y.min(fh.saturating_sub(1));
                            slot_cfg.hotspot_mode = CursorHotspotMode::Custom;
                            slot_cfg.hotspot_x = if fw > 1 {
                                (cx as f32) / ((fw - 1) as f32)
                            } else {
                                0.0
                            };
                            slot_cfg.hotspot_y = if fh > 1 {
                                (cy as f32) / ((fh - 1) as f32)
                            } else {
                                0.0
                            };
                        }
                    }
                }
                Some(Err(err_msg)) => {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 195, 85),
                        tr_owned(
                            ui_lang,
                            &format!("Cursor preview unavailable: {}", err_msg),
                        ),
                    );
                }
                _ => {}
            }
        });

        if slot_cfg != orig_slot_cfg {
            window.write_editable_cursor_slot(active_role, slot_cfg);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::CursorTheme;

    #[test]
    fn test_cursor_preview_renders_across_themes_without_panicking() {
        let _sb = ModsPanelTestSandbox::new("cursor_preview");
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg = crate::config::AppConfig::default();
        cfg.cursor_theme = CursorTheme::Classic2006;
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);

        let ctx = eframe::egui::Context::default();
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });

        let cached = window
            .cursor_preview_cache
            .as_ref()
            .expect("Cursor preview cache must populate");
        let data = cached.1.as_ref().expect("Classic2006 preview must decode");
        assert_eq!((data.frames[0].width, data.frames[0].height), (80, 80));
        assert_eq!(data.frames[0].auto_hotspot_px, (40, 40));
        assert!(data.source_label.contains("Classic 2006"));
    }

    #[test]
    fn test_multi_state_cursor_theme_ui_renders_role_slots_and_previews() {
        let sb = ModsPanelTestSandbox::new("cursor_multi_theme");
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));

        let cursors_dir = crate::config::Paths::cursors_dir();
        std::fs::create_dir_all(&cursors_dir).unwrap();
        let hover_png = cursors_dir.join("hover_demo.png");
        image::RgbaImage::from_pixel(24, 24, image::Rgba([0, 210, 255, 255]))
            .save(&hover_png)
            .unwrap();

        let mut theme = crate::config::CustomCursorTheme::new_named("SciFi Pack");
        theme.hover.path = Some("hover_demo.png".to_string());
        let tid = theme.id.clone();

        let mut cfg = crate::config::AppConfig::default();
        cfg.cursor_theme = CursorTheme::Custom;
        cfg.custom_cursor_themes = vec![theme];
        cfg.active_custom_cursor_theme_id = Some(tid);

        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);
        window.qol.selected_cursor_role = crate::config::CursorRole::Hover;

        let ctx = eframe::egui::Context::default();
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });

        let cached = window
            .cursor_preview_cache
            .as_ref()
            .expect("Hover slot preview cache must populate");
        let data = cached.1.as_ref().expect("Hover PNG must decode");
        assert_eq!((data.frames[0].width, data.frames[0].height), (24, 24));
        assert!(data.source_label.contains("hover_demo.png"));
        drop(sb);
    }

    struct ModsPanelTestSandbox {
        _proc: crate::launcher::process::ProcessTestGuard,
        root: std::path::PathBuf,
    }

    impl ModsPanelTestSandbox {
        fn new(label: &str) -> Self {
            let _proc = crate::launcher::process::ProcessTestGuard::acquire_with_safety_guard();
            let root = std::env::temp_dir().join(format!(
                "oxidestrap_mods_panel_test_{}_{}",
                label,
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("mods").join("packs")).unwrap();
            crate::config::Paths::set_test_oxidestrap_dir(Some(root.clone()));
            crate::config::Paths::set_test_roblox_versions_dir(Some(root.join("Versions")));
            crate::config::Paths::set_test_roblox_studio_dir(Some(root.join("Studio")));
            Self { _proc, root }
        }
    }

    impl Drop for ModsPanelTestSandbox {
        fn drop(&mut self) {
            crate::config::Paths::set_test_roblox_studio_dir(None);
            crate::config::Paths::set_test_roblox_versions_dir(None);
            crate::config::Paths::set_test_oxidestrap_dir(None);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn collect_text_shapes(shape: &eframe::egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            eframe::egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect_text_shapes(child, out);
                }
            }
            eframe::egui::epaint::Shape::Text(ts) => {
                out.push(ts.galley.text().to_string());
            }
            _ => {}
        }
    }

    #[test]
    fn test_mods_panel_renders_play_test_audio_priority_controls_and_conflict_winner() {
        let _sb = ModsPanelTestSandbox::new("render_controls");
        let packs_dir = crate::config::Paths::mod_packs_dir();
        std::fs::create_dir_all(packs_dir.join("PackLow/content/textures")).unwrap();
        std::fs::create_dir_all(packs_dir.join("PackHigh/content/textures")).unwrap();
        std::fs::write(packs_dir.join("PackLow/content/textures/sky.png"), b"LOW").unwrap();
        std::fs::write(packs_dir.join("PackHigh/content/textures/sky.png"), b"HIGH").unwrap();

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut cfg = crate::config::AppConfig::default();
        cfg.mod_pack_order = vec!["PackHigh".into(), "PackLow".into()];
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);

        let ctx = eframe::egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let screen = Some(eframe::egui::Rect::from_min_size(
            eframe::egui::Pos2::ZERO,
            eframe::egui::vec2(1000.0, 2600.0),
        ));
        // Switch to Mods tab via Ctrl+4 and render full UI frame
        let mut raw = eframe::egui::RawInput::default();
        raw.screen_rect = screen;
        raw.modifiers.ctrl = true;
        raw.events.push(eframe::egui::Event::Key {
            key: eframe::egui::Key::Num4,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: raw.modifiers,
        });
        let _ = ctx.run(raw, |ctx| window.update_ui(ctx));
        // 1. Fonts & Sounds sub-tab renders Play Test Audio
        window.qol.mods_sub_tab = crate::ui::tabs::ModsSubTab::FontsSounds;
        let mut frame_raw = eframe::egui::RawInput::default();
        frame_raw.screen_rect = screen;
        let out_fs = ctx.run(frame_raw, |ctx| window.update_ui(ctx));
        let mut texts_fs = Vec::new();
        for clipped in &out_fs.shapes {
            collect_text_shapes(&clipped.shape, &mut texts_fs);
        }
        let joined_fs = texts_fs.join("\n");
        assert!(joined_fs.contains("Play Test Audio"), "Missing Play Test Audio:\n{}", joined_fs);

        // 2. Mod Packs sub-tab renders Import, Priority Move Up/Down & Conflict Winner
        window.qol.mods_sub_tab = crate::ui::tabs::ModsSubTab::ModPacks;
        let mut frame_raw2 = eframe::egui::RawInput::default();
        frame_raw2.screen_rect = screen;
        let out = ctx.run(frame_raw2, |ctx| window.update_ui(ctx));

        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_text_shapes(&clipped.shape, &mut texts);
        }
        let joined = texts.join("\n");
        assert!(joined.contains("Import .zip Pack..."), "Missing Import .zip Pack:\n{}", joined);
        assert!(joined.contains("Move Up"), "Missing Move Up:\n{}", joined);
        assert!(joined.contains("Move Down"), "Missing Move Down:\n{}", joined);
        assert!(
            joined.contains("Conflict Winner: PackHigh (overrides PackLow)"),
            "Missing Conflict Winner text:\n{}",
            joined
        );
    }

    #[test]
    fn test_mods_panel_drag_and_drop_zip_dir_and_loose_files() {
        use std::io::Write;
        let sb = ModsPanelTestSandbox::new("drag_drop");

        // 1. Zip archive fixture
        let zip_path = sb.root.join("DroppedZip.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("DroppedZip/content/textures/zip_sky.png", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"ZIP_SKY").unwrap();
            writer.finish().unwrap();
        }

        // 2. Folder fixture
        let dir_path = sb.root.join("DroppedFolder");
        std::fs::create_dir_all(dir_path.join("textures")).unwrap();
        std::fs::write(dir_path.join("textures/dir_sky.png"), b"DIR_SKY").unwrap();

        // 3. Loose file fixture
        let loose_png = sb.root.join("loose_crosshair.png");
        std::fs::write(&loose_png, b"LOOSE_PNG").unwrap();

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let cfg = crate::config::AppConfig::default();
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);
        let ctx = eframe::egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);
        let screen = Some(eframe::egui::Rect::from_min_size(
            eframe::egui::Pos2::ZERO,
            eframe::egui::vec2(1000.0, 2600.0),
        ));

        // Switch to Mods tab via Ctrl+4 first
        let mut nav_raw = eframe::egui::RawInput::default();
        nav_raw.screen_rect = screen;
        nav_raw.modifiers.ctrl = true;
        nav_raw.events.push(eframe::egui::Event::Key {
            key: eframe::egui::Key::Num4,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: nav_raw.modifiers,
        });
        let _ = ctx.run(nav_raw, |ctx| window.update_ui(ctx));

        // Deliver dropped files onto the Mods tab
        let mut drop_raw = eframe::egui::RawInput::default();
        drop_raw.screen_rect = screen;
        drop_raw.dropped_files = vec![
            eframe::egui::DroppedFile {
                path: Some(zip_path),
                ..Default::default()
            },
            eframe::egui::DroppedFile {
                path: Some(dir_path),
                ..Default::default()
            },
            eframe::egui::DroppedFile {
                path: Some(loose_png),
                ..Default::default()
            },
        ];
        let _ = ctx.run(drop_raw, |ctx| window.update_ui(ctx));

        let packs_dir = crate::config::Paths::mod_packs_dir();
        assert!(packs_dir.join("DroppedZip/content/textures/zip_sky.png").is_file());
        assert!(packs_dir.join("DroppedFolder/content/textures/dir_sky.png").is_file());
        assert!(packs_dir.join("loose_crosshair/content/textures/loose_crosshair.png").is_file());
        assert!(window.config.mod_pack_order.iter().any(|n| n == "DroppedZip"));
        assert!(window.config.mod_pack_order.iter().any(|n| n == "DroppedFolder"));
        assert!(window.config.mod_pack_order.iter().any(|n| n == "loose_crosshair"));
    }

    #[test]
    fn test_cursor_preview_caches_theme_has_overlay_and_invalidates_on_slot_change() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame, Rgba, RgbaImage};

        let sb = ModsPanelTestSandbox::new("cursor_overlay_cache");
        let cursors_dir = crate::config::Paths::cursors_dir();
        std::fs::create_dir_all(&cursors_dir).unwrap();

        let normal_png = cursors_dir.join("normal_static.png");
        RgbaImage::from_pixel(24, 24, Rgba([220, 220, 255, 255]))
            .save(&normal_png)
            .unwrap();

        let hover_gif = cursors_dir.join("hover_anim.gif");
        let mut gif_bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif_bytes);
            let f0 = RgbaImage::from_pixel(16, 16, Rgba([255, 80, 80, 255]));
            let f1 = RgbaImage::from_pixel(16, 16, Rgba([80, 220, 255, 255]));
            enc.encode_frame(Frame::from_parts(f0, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
            enc.encode_frame(Frame::from_parts(f1, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
        }
        std::fs::write(&hover_gif, &gif_bytes).unwrap();

        let mut theme = crate::config::CustomCursorTheme::new_named("Overlay Cache Pack");
        theme.normal.path = Some("normal_static.png".to_string());
        let tid = theme.id.clone();

        let mut cfg = crate::config::AppConfig::default();
        cfg.cursor_theme = CursorTheme::Custom;
        cfg.custom_cursor_themes = vec![theme];
        cfg.active_custom_cursor_theme_id = Some(tid);

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);
        window.qol.selected_cursor_role = crate::config::CursorRole::Normal;

        let ctx = eframe::egui::Context::default();
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });

        let key_before = window.cursor_preview_cache.as_ref().unwrap().0.clone();
        let data_before = window.cursor_preview_cache.as_ref().unwrap().1.as_ref().unwrap();
        assert!(!data_before.is_animated);
        assert!(!data_before.theme_has_overlay);

        // Assign an animated GIF to the sibling Hover slot while still previewing Normal
        window.config.custom_cursor_themes[0].hover.path = Some("hover_anim.gif".to_string());
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });

        let key_after = window.cursor_preview_cache.as_ref().unwrap().0.clone();
        let data_after = window.cursor_preview_cache.as_ref().unwrap().1.as_ref().unwrap();
        assert_ne!(key_before, key_after, "Cache key must invalidate when sibling role slot changes");
        assert!(!data_after.is_animated);
        assert!(data_after.theme_has_overlay, "Cached theme_has_overlay must detect animated sibling slot");
        drop(sb);
    }

    #[test]
    fn test_cursor_preview_reuses_single_texture_and_downscales_oversized_frames() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame, Rgba, RgbaImage};

        let sb = ModsPanelTestSandbox::new("cursor_single_tex");
        let cursors_dir = crate::config::Paths::cursors_dir();
        std::fs::create_dir_all(&cursors_dir).unwrap();

        let big_gif = cursors_dir.join("big_anim_cursor.gif");
        let mut gif_bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif_bytes);
            let f0 = RgbaImage::from_pixel(192, 160, Rgba([255, 60, 80, 255]));
            let f1 = RgbaImage::from_pixel(192, 160, Rgba([40, 220, 255, 255]));
            enc.encode_frame(Frame::from_parts(f0, 0, 0, Delay::from_numer_denom_ms(20, 1)))
                .unwrap();
            enc.encode_frame(Frame::from_parts(f1, 0, 0, Delay::from_numer_denom_ms(20, 1)))
                .unwrap();
        }
        std::fs::write(&big_gif, &gif_bytes).unwrap();

        let mut cfg = crate::config::AppConfig::default();
        cfg.cursor_theme = CursorTheme::Custom;
        cfg.custom_cursor_path = Some(big_gif.to_string_lossy().to_string());

        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);

        let ctx = eframe::egui::Context::default();
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });

        // Directly verify build_preview_color_image downscales >128px frames to <=128px
        let oversized = crate::mods::cursor_decoder::DecodedCursorFrame {
            width: 192,
            height: 160,
            rgba: vec![255u8; 192 * 160 * 4],
            delay_ms: 50,
            native_hotspot: None,
        };
        let downscaled_img = super::build_preview_color_image(&oversized);
        assert_eq!(downscaled_img.size, [128, 107]);

        let tex_id_before = {
            let data = window.cursor_preview_cache.as_ref().unwrap().1.as_ref().unwrap();
            assert!(data.is_animated);
            assert_eq!(data.frames.len(), 2);
            assert!(data.frames[0].width > 0 && data.frames[0].height > 0);
            assert!(
                data.frames[0].image.size[0] <= 128 && data.frames[0].image.size[1] <= 128,
                "Preview image must be pre-downscaled to <= 128x128, got {:?}",
                data.frames[0].image.size
            );
            assert_eq!(data.last_uploaded_frame_idx, 0);
            data.tex.id()
        };

        // Force animation step to frame 1 and re-render -> must reuse the exact same TextureHandle
        if let Some((_, Ok(ref mut data))) = window.cursor_preview_cache {
            data.anim_last_step = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .unwrap_or_else(|| {
                    let t = std::time::Instant::now();
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    t
                });
        }
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });

        let data_after = window.cursor_preview_cache.as_ref().unwrap().1.as_ref().unwrap();
        assert_eq!(data_after.last_uploaded_frame_idx, 1);
        assert_eq!(
            data_after.tex.id(),
            tex_id_before,
            "Cursor preview must update single TextureHandle in-place via tex.set"
        );
        drop(sb);
    }

    #[test]
    fn test_cursor_maker_ui_renders_all_shapes_and_applies_static_and_animated() {
        let sb = ModsPanelTestSandbox::new("cursor_maker_ui");
        let cfg = crate::config::AppConfig::default();
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);

        let ctx = eframe::egui::Context::default();

        // Collapsed state holds zero preview texture
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });
        assert!(
            window.cursor_maker_preview.is_none(),
            "Closed Cursor Maker must not allocate preview textures"
        );

        // Open Maker and render every shape cleanly while reusing 1 single TextureHandle
        window.qol.cursor_maker_open = true;
        let mut first_tex_id = None;
        for shape in crate::mods::cursor_studio::CursorMakerShape::ALL {
            window.config.cursor_maker_spec.shape = shape;
            let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
                eframe::egui::CentralPanel::default().show(ctx, |ui| {
                    window.render_cursor_theme_section(ui);
                });
            });
            let cache = window
                .cursor_maker_preview
                .as_ref()
                .expect("Open Cursor Maker must populate live preview cache");
            assert_eq!(cache.frames.len(), 1);
            if let Some(prev_id) = first_tex_id {
                assert_eq!(
                    cache.tex.id(),
                    prev_id,
                    "Cursor Maker must reuse 1 TextureHandle across shape changes"
                );
            } else {
                first_tex_id = Some(cache.tex.id());
            }
        }

        // Apply static cursor -> saves maker_quick.png with Center hotspot
        window.config.cursor_maker_spec =
            crate::mods::cursor_studio::CursorMakerSpec::preset_pro_cyan_crosshair();
        let rel_png = window
            .apply_cursor_maker_to_active_target()
            .expect("Static Cursor Maker apply must succeed");
        assert_eq!(rel_png, "maker_quick.png");
        assert_eq!(window.config.cursor_theme, CursorTheme::Custom);
        assert_eq!(
            window.config.custom_cursor_hotspot_mode,
            crate::config::CursorHotspotMode::Center
        );
        assert!(crate::config::Paths::cursors_dir().join(&rel_png).is_file());

        // Switch to animated spin -> renders 18 frames and applies maker_quick.gif
        window.config.cursor_maker_spec =
            crate::mods::cursor_studio::CursorMakerSpec::preset_spinning_neon_ring();
        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });
        assert_eq!(
            window.cursor_maker_preview.as_ref().unwrap().frames.len(),
            crate::mods::cursor_studio::CURSOR_MAKER_ANIM_FRAMES
        );
        let rel_gif = window
            .apply_cursor_maker_to_active_target()
            .expect("Animated Cursor Maker apply must succeed");
        assert_eq!(rel_gif, "maker_quick.gif");
        assert!(crate::config::Paths::cursors_dir().join(&rel_gif).is_file());
        assert!(
            crate::mods::asset_manager::AssetModManager::is_animated_custom_cursor(&window.config),
            "Applied animated maker GIF must activate OxideStrap live cursor animation"
        );

        drop(sb);
    }

    #[test]
    fn test_cursor_maker_freehand_draw_canvas_and_new_presets_render_and_apply() {
        let sb = ModsPanelTestSandbox::new("cursor_maker_freehand_ui");
        let cfg = crate::config::AppConfig::default();
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);
        window.qol.cursor_maker_open = true;

        let ctx = eframe::egui::Context::default();

        // Render all 4 new Shape Builder presets cleanly
        for preset in [
            crate::mods::cursor_studio::CursorMakerSpec::preset_neon_diamond_halo(),
            crate::mods::cursor_studio::CursorMakerSpec::preset_glowing_star(),
            crate::mods::cursor_studio::CursorMakerSpec::preset_tactical_brackets(),
            crate::mods::cursor_studio::CursorMakerSpec::preset_pastel_heart(),
        ] {
            window.config.cursor_maker_spec = preset;
            let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
                eframe::egui::CentralPanel::default().show(ctx, |ui| {
                    window.render_cursor_theme_section(ui);
                });
            });
            assert!(window.cursor_maker_preview.is_some());
        }

        // Switch to FreehandDraw mode with pixel art + outline + glow + OrbitSpark animation
        let mut pixels = vec![[0u8; 4]; 1024];
        crate::mods::cursor_studio::draw_line_on_canvas(
            &mut pixels,
            10,
            16,
            21,
            16,
            2,
            [0, 235, 255, 255],
            2,
        );
        window.config.cursor_maker_spec.mode =
            crate::mods::cursor_studio::CursorMakerMode::FreehandDraw;
        window.config.cursor_maker_spec.canvas_rle =
            crate::mods::cursor_studio::encode_canvas_pixels(&pixels);
        window.config.cursor_maker_spec.outline = true;
        window.config.cursor_maker_spec.glow_enabled = true;
        window.config.cursor_maker_spec.animation =
            crate::mods::cursor_studio::CursorMakerAnimation::OrbitSpark;

        let _ = ctx.run(eframe::egui::RawInput::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                window.render_cursor_theme_section(ui);
            });
        });
        assert_eq!(
            window.cursor_maker_preview.as_ref().unwrap().frames.len(),
            crate::mods::cursor_studio::CURSOR_MAKER_ANIM_FRAMES
        );
        let rel_gif = window
            .apply_cursor_maker_to_active_target()
            .expect("Freehand animated Cursor Maker apply must succeed");
        assert_eq!(rel_gif, "maker_quick.gif");
        assert!(crate::config::Paths::cursors_dir().join(&rel_gif).is_file());

        drop(sb);
    }

    #[test]
    fn test_cursor_maker_and_live_preview_stay_within_bounds_narrow_to_wide() {
        let sb = ModsPanelTestSandbox::new("cursor_maker_responsive_bounds");
        let cfg = crate::config::AppConfig::default();
        let warm_slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let mut window = crate::ui::app::MainWindow::new_fast_with_config(cfg, warm_slot);
        window.qol.cursor_maker_open = true;
        // Apply once so Custom cursor mode + Live Cursor Preview Rows 1 & 2 are active too
        let _ = window.apply_cursor_maker_to_active_target();

        let ctx = eframe::egui::Context::default();
        crate::ui::style::StyleManager::setup_fonts(&ctx);

        for mode in [
            crate::mods::cursor_studio::CursorMakerMode::ShapeBuilder,
            crate::mods::cursor_studio::CursorMakerMode::FreehandDraw,
        ] {
            window.config.cursor_maker_spec.mode = mode;
            for (vw, vh) in [(512.0_f32, 352.0_f32), (640.0, 440.0), (1920.0, 1080.0)] {
                let mut content_w = 0.0_f32;
                for _pass in 0..2 {
                    let raw = eframe::egui::RawInput {
                        screen_rect: Some(eframe::egui::Rect::from_min_size(
                            eframe::egui::Pos2::ZERO,
                            eframe::egui::vec2(vw, vh),
                        )),
                        time: Some(0.5),
                        ..Default::default()
                    };
                    let _ = ctx.run(raw, |ctx| {
                        eframe::egui::CentralPanel::default().show(ctx, |ui| {
                            let out = eframe::egui::ScrollArea::vertical().show(ui, |ui| {
                                window.render_cursor_theme_section(ui);
                            });
                            content_w = out.content_size.x;
                        });
                    });
                }
                assert!(
                    content_w <= vw + 2.0,
                    "Cursor Maker ({:?}) overflowed horizontally at {}x{}: content_w={}",
                    mode,
                    vw,
                    vh,
                    content_w
                );
            }
        }

        drop(sb);
    }
}
