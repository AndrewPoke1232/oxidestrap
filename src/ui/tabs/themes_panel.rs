use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

use crate::config::{
    BackgroundFitMode, CustomTheme, StartupTab, ThemeEffectStyle, UiTheme, WindowLayout,
    UI_SCALE_PRESETS,
};
use crate::ui::app::MainWindow;
use crate::ui::i18n::{effective_language, tr_owned, tr_str, AppLanguage};
use crate::ui::icons::{
    icon_button, icon_button_colored, icon_heading, icon_only_button, icon_small_button,
    paint_ui_icon, UiIcon,
};
use crate::ui::style::StyleManager;
use crate::ui::theme_media::{
    describe_custom_theme_media, import_media_file_for_theme, paint_custom_theme_media,
};
use crate::ui::themes::{
    build_custom_effect_backdrop_mesh, build_theme_backdrop_mesh_with_seed, default_seed_for_theme,
    paint_custom_theme_backdrop_with_seed, paint_theme_backdrop_with_seed, BackdropMode,
    ThemePalette,
};

#[inline]
fn rect_to_bits(rect: Rect) -> [u32; 4] {
    [
        rect.min.x.to_bits(),
        rect.min.y.to_bits(),
        rect.max.x.to_bits(),
        rect.max.y.to_bits(),
    ]
}

#[inline]
fn quantize_card_30fps(time_secs: f64) -> (i64, f64) {
    let tick = (time_secs * 30.0).floor() as i64;
    (tick, (tick as f64) / 30.0)
}

fn paint_builtin_card_backdrop_cached(
    painter: &egui::Painter,
    banner_rect: Rect,
    banner_rounding: Rounding,
    theme: UiTheme,
    _hovered: bool,
    time_secs: f64,
    session_effect_seed: u64,
) {
    thread_local! {
        static BUILTIN_CARD_MESH_CACHE: RefCell<
            HashMap<UiTheme, (u64, [u32; 4], i64, egui::epaint::Mesh)>,
        > = RefCell::new(HashMap::new());
    }

    let seed = default_seed_for_theme(theme) ^ session_effect_seed;
    let rect_bits = rect_to_bits(banner_rect);
    let (tick, quantized_time) = quantize_card_30fps(time_secs);

    let mesh_opt = BUILTIN_CARD_MESH_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some((cached_seed, cached_rect, cached_tick, cached_mesh)) = cache.get(&theme) {
            if *cached_seed == seed && *cached_rect == rect_bits && *cached_tick == tick {
                return Some(cached_mesh.clone());
            }
        }
        let built = build_theme_backdrop_mesh_with_seed(
            banner_rect,
            banner_rounding,
            theme,
            BackdropMode::PreviewCard,
            quantized_time,
            seed,
        );
        if let Some(ref mesh) = built {
            cache.insert(theme, (seed, rect_bits, tick, mesh.clone()));
        }
        built
    });

    if let Some(mesh) = mesh_opt {
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn paint_custom_card_backdrop_cached(
    ctx: &egui::Context,
    painter: &egui::Painter,
    banner_rect: Rect,
    banner_rounding: Rounding,
    custom: &CustomTheme,
    ambient_effects: bool,
    _hovered: bool,
    time_secs: f64,
    session_effect_seed: u64,
) {
    let clean = custom.sanitized();
    let (tick, quantized_time) = quantize_card_30fps(time_secs);
    let _ = paint_custom_theme_media(
        ctx,
        painter,
        banner_rect,
        banner_rounding,
        &clean,
        quantized_time,
    );

    if !ambient_effects
        || clean.effect_style == ThemeEffectStyle::None
        || clean.effect_intensity <= 0.01
    {
        return;
    }

    thread_local! {
        static CUSTOM_CARD_EFFECT_CACHE: RefCell<HashMap<String, (u64, [u32; 4], i64, egui::epaint::Mesh)>> =
            RefCell::new(HashMap::new());
    }

    let effective_seed = clean.seed ^ session_effect_seed;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    clean.effect_style.hash(&mut hasher);
    effective_seed.hash(&mut hasher);
    clean.effect_intensity.to_bits().hash(&mut hasher);
    let effect_sig = hasher.finish();
    let rect_bits = rect_to_bits(banner_rect);

    let mesh_opt = CUSTOM_CARD_EFFECT_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some((sig, cached_rect, cached_tick, cached_mesh)) = cache.get(&clean.id) {
            if *sig == effect_sig && *cached_rect == rect_bits && *cached_tick == tick {
                return Some(cached_mesh.clone());
            }
        }
        let built = build_custom_effect_backdrop_mesh(
            banner_rect,
            banner_rounding,
            clean.effect_style,
            BackdropMode::PreviewCard,
            quantized_time,
            effective_seed,
            clean.effect_intensity,
        );
        if let Some(ref mesh) = built {
            if cache.len() >= 32 && !cache.contains_key(&clean.id) {
                cache.clear();
            }
            cache.insert(clean.id.clone(), (effect_sig, rect_bits, tick, mesh.clone()));
        }
        built
    });

    if let Some(mesh) = mesh_opt {
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn paint_swatch_dots(ui: &mut egui::Ui, swatches: [Color32; 4], dot_r: f32) {
    let total_w = (swatches.len() as f32) * (dot_r * 2.0 + 4.0) - 4.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, dot_r * 2.0 + 2.0), Sense::hover());
    let painter = ui.painter();
    for (idx, col) in swatches.iter().enumerate() {
        let cx = rect.left() + dot_r + (idx as f32) * (dot_r * 2.0 + 4.0);
        let center = Pos2::new(cx, rect.center().y);
        painter.circle_filled(center, dot_r, *col);
        painter.circle_stroke(
            center,
            dot_r,
            Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 70)),
        );
    }
}

fn paint_mini_banner_chrome(
    painter: &egui::Painter,
    banner_rect: Rect,
    p: &ThemePalette,
    is_active: bool,
    badge_label: &str,
) {
    // Sleek translucent miniature OxideStrap window sidebar on the far-left (~26% width)
    // so the entire right & horizon backdrop artwork displays 1:1 WYSIWYG without obstruction.
    let sidebar_w = (banner_rect.width() * 0.25).clamp(76.0, 96.0);
    let sidebar_rect = Rect::from_min_max(
        Pos2::new(banner_rect.left() + 6.0, banner_rect.top() + 6.0),
        Pos2::new(banner_rect.left() + sidebar_w, banner_rect.bottom() - 6.0),
    );
    let glass_sidebar = Color32::from_rgba_unmultiplied(
        p.card_bg.r(),
        p.card_bg.g(),
        p.card_bg.b(),
        148,
    );
    painter.rect_filled(sidebar_rect, Rounding::same(5.0), glass_sidebar);
    painter.rect_stroke(
        sidebar_rect,
        Rounding::same(5.0),
        Stroke::new(0.7_f32, Color32::from_rgba_unmultiplied(p.card_border.r(), p.card_border.g(), p.card_border.b(), 150)),
    );

    let mini_dot = Pos2::new(sidebar_rect.left() + 9.0, sidebar_rect.top() + 10.0);
    painter.circle_filled(mini_dot, 3.0, p.accent_primary);
    painter.text(
        Pos2::new(sidebar_rect.left() + 16.0, sidebar_rect.top() + 10.0),
        egui::Align2::LEFT_CENTER,
        "OXIDE",
        egui::FontId::proportional(8.5),
        p.title_color,
    );

    // Mini active nav pill + 2 quiet ghost nav pills inside the miniature sidebar
    let item_w = (sidebar_rect.width() - 12.0).max(20.0);
    let tab_rect = Rect::from_min_size(
        Pos2::new(sidebar_rect.left() + 6.0, sidebar_rect.top() + 22.0),
        Vec2::new(item_w, 10.0),
    );
    painter.rect_filled(tab_rect, Rounding::same(3.0), p.selection_fill);
    painter.rect_stroke(
        tab_rect,
        Rounding::same(3.0),
        Stroke::new(0.7_f32, p.selection_stroke),
    );

    for row in 0..2 {
        let gy = tab_rect.bottom() + 4.0 + (row as f32) * 12.0;
        if gy + 8.0 < sidebar_rect.bottom() - 12.0 {
            let ghost = Rect::from_min_size(
                Pos2::new(sidebar_rect.left() + 6.0, gy),
                Vec2::new(item_w * (if row == 0 { 0.82 } else { 0.66 }), 8.0),
            );
            painter.rect_filled(
                ghost,
                Rounding::same(2.5),
                Color32::from_rgba_unmultiplied(p.button_fill.r(), p.button_fill.g(), p.button_fill.b(), 155),
            );
        }
    }

    // Subtle accent bar at bottom of mini sidebar
    let mini_bar = Rect::from_min_size(
        Pos2::new(sidebar_rect.left() + 6.0, sidebar_rect.bottom() - 8.0),
        Vec2::new(item_w * 0.72, 2.5),
    );
    painter.rect_filled(mini_bar, Rounding::same(1.2), p.accent_primary);

    // Edition badge pill in top-right corner of preview strip
    let badge_text = badge_label;
    let badge_galley = painter.layout_no_wrap(
        badge_text.to_string(),
        egui::FontId::proportional(8.5),
        if is_active { p.window_bg } else { p.pill_text },
    );
    let badge_size = badge_galley.size() + Vec2::new(9.0, 4.0);
    let badge_rect = Rect::from_min_size(
        Pos2::new(banner_rect.right() - badge_size.x - 7.0, banner_rect.top() + 6.0),
        badge_size,
    );
    if is_active {
        painter.rect_filled(badge_rect, Rounding::same(4.0), p.accent_primary);
        painter.galley(
            badge_rect.min + Vec2::new(4.5, 2.0),
            badge_galley,
            Color32::from_rgb(16, 16, 22),
        );
    } else {
        painter.rect_filled(badge_rect, Rounding::same(4.0), p.pill_bg);
        painter.rect_stroke(
            badge_rect,
            Rounding::same(4.0),
            Stroke::new(0.85_f32, p.pill_border),
        );
        painter.galley(badge_rect.min + Vec2::new(4.5, 2.0), badge_galley, p.pill_text);
    }
}

fn themes_gallery_layout(gallery_avail_w: f32, gap: f32) -> (usize, f32) {
    let avail = gallery_avail_w.max(120.0);
    let cols = if avail < 540.0 {
        1usize
    } else if avail < 1040.0 {
        2usize
    } else {
        3usize
    };
    let card_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32)
        .max(200.0)
        .min(avail);
    (cols, card_w)
}

fn render_theme_card(
    ui: &mut egui::Ui,
    theme: UiTheme,
    is_active: bool,
    ambient_effects: bool,
    card_w: f32,
    time_secs: f64,
    session_effect_seed: u64,
    ui_lang: AppLanguage,
) -> bool {
    let p = ThemePalette::for_theme(theme);
    // Proportioned WYSIWYG preview viewport (~1.85:1, matching the isotropic SceneFrame composition)
    let banner_h = (card_w / 1.95).clamp(124.0, 174.0).round();
    let body_h = if card_w < 300.0 { 92.0 } else { 78.0 };
    let card_h = banner_h + body_h;
    let (card_rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
    if !ui.is_rect_visible(card_rect) {
        return false;
    }
    let hovered = resp.hovered();

    let border_col = if is_active {
        p.accent_primary
    } else if hovered {
        p.button_hover_stroke
    } else {
        p.card_border
    };
    let border_w = if is_active {
        1.8_f32
    } else if hovered {
        1.3_f32
    } else {
        1.0_f32
    };

    let banner_rect = Rect::from_min_size(
        card_rect.min + Vec2::new(1.0, 1.0),
        Vec2::new((card_w - 2.0).max(10.0), banner_h),
    );
    let banner_rounding = Rounding {
        nw: 7.0,
        ne: 7.0,
        sw: 0.0,
        se: 0.0,
    };

    let badge_lbl = if is_active {
        tr_str(ui_lang, "ACTIVE")
    } else {
        tr_str(ui_lang, theme.badge())
    };

    {
        let painter = ui.painter();
        painter.rect_filled(card_rect, Rounding::same(8.0), p.card_bg);
        painter.rect_filled(banner_rect, banner_rounding, p.window_bg);

        if ambient_effects {
            paint_builtin_card_backdrop_cached(
                painter,
                banner_rect,
                banner_rounding,
                theme,
                hovered,
                time_secs,
                session_effect_seed,
            );
        }

        paint_mini_banner_chrome(painter, banner_rect, &p, is_active, badge_lbl);

        painter.line_segment(
            [
                Pos2::new(card_rect.left() + 1.0, banner_rect.bottom()),
                Pos2::new(card_rect.right() - 1.0, banner_rect.bottom()),
            ],
            Stroke::new(1.0_f32, p.card_border),
        );
    }

    let body_rect = Rect::from_min_max(
        Pos2::new(card_rect.left() + 10.0, banner_rect.bottom() + 7.0),
        Pos2::new(card_rect.right() - 10.0, card_rect.bottom() - 6.0),
    );
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("builtin_theme_card_body", theme.label()))
            .max_rect(body_rect)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    body_ui.set_clip_rect(body_ui.clip_rect().intersect(body_rect));
    let title_w = (body_rect.width() - 56.0).max(60.0);
    body_ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(title_w, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(title_w);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(tr_str(ui_lang, theme.label()))
                            .strong()
                            .size(12.5)
                            .color(if is_active {
                                p.accent_primary
                            } else {
                                p.title_color
                            }),
                    )
                    .truncate(),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            paint_swatch_dots(ui, p.swatch, 4.5);
        });
    });
    body_ui.add_space(3.0);
    body_ui.add(
        egui::Label::new(
            egui::RichText::new(tr_str(ui_lang, theme.tagline()))
                .size(10.5)
                .color(p.text_muted),
        )
        .wrap(),
    );

    ui.painter()
        .rect_stroke(card_rect, Rounding::same(8.0), Stroke::new(border_w, border_col));

    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CustomCardAction {
    None,
    Apply,
    Edit,
    Duplicate,
    Delete,
}

fn render_custom_theme_card(
    ui: &mut egui::Ui,
    custom: &CustomTheme,
    is_active: bool,
    ambient_effects: bool,
    card_w: f32,
    time_secs: f64,
    session_effect_seed: u64,
    ui_lang: AppLanguage,
) -> CustomCardAction {
    let p = ThemePalette::from_custom(custom);
    let banner_h = (card_w / 1.95).clamp(124.0, 174.0).round();
    let body_h = if card_w < 320.0 { 126.0 } else { 104.0 };
    let card_h = banner_h + body_h;
    let (card_rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
    if !ui.is_rect_visible(card_rect) {
        return CustomCardAction::None;
    }
    let hovered = resp.hovered();

    let border_col = if is_active {
        p.accent_primary
    } else if hovered {
        p.button_hover_stroke
    } else {
        p.card_border
    };
    let border_w = if is_active {
        1.8_f32
    } else if hovered {
        1.3_f32
    } else {
        1.0_f32
    };

    let banner_rect = Rect::from_min_size(
        card_rect.min + Vec2::new(1.0, 1.0),
        Vec2::new((card_w - 2.0).max(10.0), banner_h),
    );
    let banner_rounding = Rounding {
        nw: 7.0,
        ne: 7.0,
        sw: 0.0,
        se: 0.0,
    };

    let has_gif = custom
        .background_media
        .as_deref()
        .map(|s| s.to_ascii_lowercase().ends_with(".gif"))
        .unwrap_or(false);
    let badge_str = if is_active {
        tr_str(ui_lang, "ACTIVE")
    } else if has_gif {
        tr_str(ui_lang, "CUSTOM GIF")
    } else if custom.background_media.is_some() {
        tr_str(ui_lang, "CUSTOM IMG")
    } else {
        tr_str(ui_lang, "CUSTOM")
    };

    {
        let painter = ui.painter();
        painter.rect_filled(card_rect, Rounding::same(8.0), p.card_bg);
        painter.rect_filled(banner_rect, banner_rounding, p.window_bg);

        paint_custom_card_backdrop_cached(
            ui.ctx(),
            painter,
            banner_rect,
            banner_rounding,
            custom,
            ambient_effects,
            hovered,
            time_secs,
            session_effect_seed,
        );

        paint_mini_banner_chrome(painter, banner_rect, &p, is_active, badge_str);

        painter.line_segment(
            [
                Pos2::new(card_rect.left() + 1.0, banner_rect.bottom()),
                Pos2::new(card_rect.right() - 1.0, banner_rect.bottom()),
            ],
            Stroke::new(1.0_f32, p.card_border),
        );
    }

    let mut action = if resp.clicked() {
        CustomCardAction::Apply
    } else {
        CustomCardAction::None
    };

    let body_rect = Rect::from_min_max(
        Pos2::new(card_rect.left() + 10.0, banner_rect.bottom() + 6.0),
        Pos2::new(card_rect.right() - 10.0, card_rect.bottom() - 6.0),
    );
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("custom_theme_card_body", custom.id.as_str()))
            .max_rect(body_rect)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    body_ui.set_clip_rect(body_ui.clip_rect().intersect(body_rect));
    let title_w = (body_rect.width() - 56.0).max(60.0);
    body_ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(title_w, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_width(title_w);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&custom.name)
                            .strong()
                            .size(12.5)
                            .color(if is_active {
                                p.accent_primary
                            } else {
                                p.title_color
                            }),
                    )
                    .truncate(),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            paint_swatch_dots(ui, p.swatch, 4.5);
        });
    });
    body_ui.add_space(2.0);
    let summary = tr_owned(
        ui_lang,
        &format!(
            "Effect: {} | Seed: {}",
            tr_str(ui_lang, custom.effect_style.label()),
            custom.seed
        ),
    );
    body_ui.add(
        egui::Label::new(
            egui::RichText::new(summary)
                .size(10.0)
                .color(p.text_muted),
        )
        .wrap(),
    );
    body_ui.add_space(5.0);
    body_ui.horizontal_wrapped(|ui| {
        if icon_small_button(
            ui,
            if is_active {
                UiIcon::Check
            } else {
                UiIcon::Sparkles
            },
            p.accent_primary,
            tr_str(ui_lang, if is_active { "Active" } else { "Apply" }),
        )
        .clicked()
        {
            action = CustomCardAction::Apply;
        }
        if icon_small_button(ui, UiIcon::Edit, p.accent_secondary, tr_str(ui_lang, "Edit"))
            .clicked()
        {
            action = CustomCardAction::Edit;
        }
        if icon_small_button(
            ui,
            UiIcon::Plus,
            p.accent_secondary,
            tr_str(ui_lang, "Duplicate"),
        )
        .clicked()
        {
            action = CustomCardAction::Duplicate;
        }
        if icon_only_button(
            ui,
            UiIcon::Trash,
            Color32::from_rgb(255, 115, 115),
            21.0,
        )
        .on_hover_text(tr_str(ui_lang, "Delete"))
        .clicked()
        {
            action = CustomCardAction::Delete;
        }
    });

    ui.painter()
        .rect_stroke(card_rect, Rounding::same(8.0), Stroke::new(border_w, border_col));

    action
}

impl MainWindow {
    pub(in crate::ui) fn compute_active_theme_signature(&self) -> String {
        if let Some(ct) = self.config.active_custom_theme() {
            serde_json::to_string(ct).unwrap_or_else(|_| ct.id.clone())
        } else {
            format!("builtin:{:?}", self.config.ui_theme)
        }
    }

    pub(in crate::ui) fn apply_ui_theme_selection(&mut self, ctx: &egui::Context, theme: UiTheme) {
        let ui_lang = effective_language(&self.config);
        self.config.ui_theme = theme;
        self.config.active_custom_theme_id = None;
        self.active_ui_theme = theme;
        StyleManager::apply_theme_for_config(ctx, &self.config);
        self.qol.active_theme_visual_sig = self.compute_active_theme_signature();
        let theme_lbl = tr_str(ui_lang, theme.label());
        if self.config.autosave_enabled {
            if self.save_config_checked() {
                self.status_msg = Some((
                    tr_owned(
                        ui_lang,
                        &format!("Theme switched to '{}' and saved!", theme_lbl),
                    ),
                    false,
                    Instant::now(),
                ));
            }
        } else {
            self.user_mutated_config_or_flags = true;
            self.status_msg = Some((
                tr_owned(
                    ui_lang,
                    &format!(
                        "Previewing '{}' theme (click Save Settings to persist).",
                        theme_lbl
                    ),
                ),
                false,
                Instant::now(),
            ));
        }
    }

    pub(in crate::ui) fn apply_custom_theme_selection(
        &mut self,
        ctx: &egui::Context,
        custom_id: &str,
    ) {
        let ui_lang = effective_language(&self.config);
        let Some(found_name) = self
            .config
            .custom_themes
            .iter()
            .find(|t| t.id == custom_id)
            .map(|t| t.name.clone())
        else {
            return;
        };
        self.config.active_custom_theme_id = Some(custom_id.to_string());
        StyleManager::apply_theme_for_config(ctx, &self.config);
        self.qol.active_theme_visual_sig = self.compute_active_theme_signature();
        if self.config.autosave_enabled {
            if self.save_config_checked() {
                self.status_msg = Some((
                    tr_owned(
                        ui_lang,
                        &format!("Custom theme '{}' activated and saved!", found_name),
                    ),
                    false,
                    Instant::now(),
                ));
            }
        } else {
            self.user_mutated_config_or_flags = true;
            self.status_msg = Some((
                tr_owned(
                    ui_lang,
                    &format!(
                        "Previewing custom theme '{}' (click Save Settings to persist).",
                        found_name
                    ),
                ),
                false,
                Instant::now(),
            ));
        }
    }

    fn allocate_unique_custom_theme_id(&self, base_name: &str) -> String {
        let base = CustomTheme::sanitize_id(base_name);
        if !self.config.custom_themes.iter().any(|t| t.id == base) {
            return base;
        }
        for n in 2..=9999 {
            let cand = format!("{}_{}", base, n);
            if !self.config.custom_themes.iter().any(|t| t.id == cand) {
                return cand;
            }
        }
        format!("{}_{}", base, self.config.custom_themes.len() + 1)
    }

    fn save_custom_theme_draft(&mut self, ctx: &egui::Context, activate: bool) {
        let Some(raw_draft) = self.qol.custom_theme_draft.clone() else {
            return;
        };
        let mut clean = raw_draft.sanitized();
        if self.qol.custom_theme_draft_is_new {
            clean.id = self.allocate_unique_custom_theme_id(&clean.name);
            self.config.custom_themes.push(clean.clone());
            self.qol.custom_theme_draft_is_new = false;
        } else if let Some(slot) = self
            .config
            .custom_themes
            .iter_mut()
            .find(|t| t.id == clean.id)
        {
            *slot = clean.clone();
        } else {
            clean.id = self.allocate_unique_custom_theme_id(&clean.name);
            self.config.custom_themes.push(clean.clone());
        }
        self.qol.custom_theme_draft = Some(clean.clone());
        self.qol.custom_theme_seed_input = clean.seed.to_string();

        if activate {
            self.apply_custom_theme_selection(ctx, &clean.id);
        } else {
            let ui_lang = effective_language(&self.config);
            if self.config.active_custom_theme_id.as_deref() == Some(clean.id.as_str()) {
                StyleManager::apply_theme_for_config(ctx, &self.config);
                self.qol.active_theme_visual_sig = self.compute_active_theme_signature();
            }
            self.save_config_if_autosave();
            self.status_msg = Some((
                tr_owned(ui_lang, &format!("Saved custom theme '{}'.", clean.name)),
                false,
                Instant::now(),
            ));
        }
    }

    fn render_custom_theme_studio(
        &mut self,
        ui: &mut egui::Ui,
        palette: &ThemePalette,
        time_secs: f64,
    ) {
        let ui_lang = effective_language(&self.config);
        let Some(mut draft) = self.qol.custom_theme_draft.clone() else {
            return;
        };

        // Support drag-and-drop of an image or animated GIF directly into the Theme Studio
        let dropped_files = ui.ctx().input(|i| i.raw.dropped_files.clone());
        for dropped in &dropped_files {
            if let Some(path) = dropped.path.as_ref() {
                match import_media_file_for_theme(&draft.id, path) {
                    Ok((rel_name, summary)) => {
                        draft.background_media = Some(rel_name);
                        self.status_msg = Some((
                            tr_owned(
                                ui_lang,
                                &format!("Attached theme background: {}", summary),
                            ),
                            false,
                            Instant::now(),
                        ));
                    }
                    Err(e) => {
                        self.status_msg = Some((e, true, Instant::now()));
                    }
                }
            }
        }

        let mut close_editor = false;
        let mut do_save_apply = false;
        let mut do_save_only = false;

        StyleManager::card_frame(palette).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                if ui.is_rect_visible(icon_rect) {
                    paint_ui_icon(
                        ui.painter(),
                        icon_rect,
                        UiIcon::Sparkles,
                        palette.accent_primary,
                    );
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "Custom Theme Studio (Simplified & Deterministic)",
                        ))
                        .strong()
                        .size(13.5)
                        .color(palette.accent_primary),
                    )
                    .wrap(),
                );
                if icon_small_button(
                    ui,
                    UiIcon::Close,
                    palette.text_muted,
                    tr_str(ui_lang, "Close"),
                )
                .clicked()
                {
                    close_editor = true;
                }
            });
            ui.label(
                egui::RichText::new(tr_str(
                    ui_lang,
                    "Pick a preset, tweak 4 core colors, drop any animated GIF or image, and lock a deterministic seed.",
                ))
                .size(10.5)
                .color(palette.text_muted),
            );
            ui.add_space(6.0);

            // Live rounded-clipped preview of the draft theme (including animated GIF + seeded effects!)
            let preview_p = ThemePalette::from_custom(&draft);
            let prev_w = ui.available_width().max(120.0);
            let prev_h = (prev_w / 4.2).clamp(118.0, 152.0).round();
            let (prev_rect, _) =
                ui.allocate_exact_size(Vec2::new(prev_w, prev_h), Sense::hover());
            if ui.is_rect_visible(prev_rect) {
                let painter = ui.painter();
                painter.rect_filled(prev_rect, Rounding::same(8.0), preview_p.window_bg);
                let animated = paint_custom_theme_backdrop_with_seed(
                    ui.ctx(),
                    painter,
                    prev_rect.shrink(0.5),
                    Rounding::same(7.5),
                    &draft,
                    self.config.theme_ambient_effects,
                    BackdropMode::PreviewCard,
                    time_secs,
                    self.session_effect_seed,
                );
                let should_animate = ui.ctx().input(|i| {
                    i.viewport().focused.unwrap_or(true) || i.pointer.has_pointer()
                });
                if animated
                    && should_animate
                    && !crate::launcher::gpu_driver::is_test_harness_active()
                {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(33));
                }
                paint_mini_banner_chrome(
                    painter,
                    prev_rect,
                    &preview_p,
                    false,
                    tr_str(ui_lang, "LIVE PREVIEW"),
                );
                painter.rect_stroke(
                    prev_rect,
                    Rounding::same(8.0),
                    Stroke::new(1.2_f32, preview_p.accent_primary),
                );
            }
            ui.add_space(8.0);

            let studio_w = ui.available_width();

            // 1. Name & Start-from-Preset (split across 2 rows on narrow viewports so ComboBox never overflows)
            let render_base_preset = |ui: &mut egui::Ui, draft: &mut CustomTheme| {
                ui.label(tr_str(ui_lang, "Base Preset:"));
                let mut preset_choice = draft.base_preset;
                egui::ComboBox::from_id_salt("custom_theme_base_preset")
                    .selected_text(tr_str(ui_lang, preset_choice.label()))
                    .show_ui(ui, |ui| {
                        for &t in UiTheme::all() {
                            ui.selectable_value(
                                &mut preset_choice,
                                t,
                                tr_str(ui_lang, t.label()),
                            );
                        }
                    });
                if preset_choice != draft.base_preset {
                    let (bg, acc, sec, txt) = preset_choice.default_colors_rgb();
                    draft.base_preset = preset_choice;
                    draft.bg_rgb = bg;
                    draft.accent_rgb = acc;
                    draft.secondary_rgb = sec;
                    draft.text_rgb = txt;
                    draft.effect_style = preset_choice.default_effect_style();
                }
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "Name:"));
                let name_w = (studio_w - 72.0).clamp(110.0, 185.0);
                ui.add(
                    egui::TextEdit::singleline(&mut draft.name)
                        .desired_width(name_w)
                        .hint_text(tr_str(ui_lang, "My Custom Theme")),
                );
                if studio_w >= 520.0 {
                    ui.separator();
                    render_base_preset(ui, &mut draft);
                }
            });
            if studio_w < 520.0 {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    render_base_preset(ui, &mut draft);
                });
            }

            ui.add_space(6.0);

            // 2. Simplified 4-Color Palette + Glass Opacity (keep Slider on its own row when narrow)
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "Base:"));
                ui.color_edit_button_srgb(&mut draft.bg_rgb);
                ui.label(tr_str(ui_lang, "Accent:"));
                ui.color_edit_button_srgb(&mut draft.accent_rgb);
                ui.label(tr_str(ui_lang, "Secondary:"));
                ui.color_edit_button_srgb(&mut draft.secondary_rgb);
                ui.label(tr_str(ui_lang, "Text:"));
                ui.color_edit_button_srgb(&mut draft.text_rgb);
                if studio_w >= 580.0 {
                    ui.separator();
                    ui.label(tr_str(ui_lang, "Glass:"));
                    ui.add(
                        egui::Slider::new(&mut draft.glass_opacity, 0.60..=1.00)
                            .fixed_decimals(2)
                            .show_value(true),
                    );
                }
            });
            if studio_w < 580.0 {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr_str(ui_lang, "Glass:"));
                    ui.add(
                        egui::Slider::new(&mut draft.glass_opacity, 0.60..=1.00)
                            .fixed_decimals(2)
                            .show_value(true),
                    );
                });
            }

            ui.add_space(6.0);

            // 3. Background Image or Animated GIF
            ui.horizontal_wrapped(|ui| {
                if icon_button(
                    ui,
                    palette,
                    UiIcon::Download,
                    tr_str(ui_lang, "Choose Image / GIF..."),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Select any .gif (animated or static), .png, .jpg, or .webp background -- or drag & drop one here",
                ))
                .clicked()
                {
                    if let Some(src) = super::pick_theme_media_file() {
                        match import_media_file_for_theme(&draft.id, &src) {
                            Ok((rel_name, summary)) => {
                                draft.background_media = Some(rel_name);
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!("Loaded background media: {}", summary),
                                    ),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                self.status_msg = Some((e, true, Instant::now()));
                            }
                        }
                    }
                }

                if let Some(desc) = describe_custom_theme_media(&draft) {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(desc)
                                .size(10.5)
                                .color(palette.accent_primary),
                        )
                        .wrap(),
                    );
                    if icon_small_button(
                        ui,
                        UiIcon::Close,
                        Color32::from_rgb(255, 115, 115),
                        tr_str(ui_lang, "Clear Media"),
                    )
                    .clicked()
                    {
                        draft.background_media = None;
                    }
                } else {
                    ui.label(
                        egui::RichText::new(tr_str(
                            ui_lang,
                            "No image/GIF set (or drag & drop a .gif/.png here)",
                        ))
                        .size(10.5)
                        .color(palette.text_muted),
                    );
                }
            });

            if draft.background_media.is_some() {
                ui.add_space(4.0);
                if studio_w >= 640.0 {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr_str(ui_lang, "Fit:"));
                        egui::ComboBox::from_id_salt("custom_theme_media_fit")
                            .selected_text(tr_str(ui_lang, draft.media_fit.label()))
                            .show_ui(ui, |ui| {
                                for &fit in &BackgroundFitMode::ALL {
                                    ui.selectable_value(
                                        &mut draft.media_fit,
                                        fit,
                                        tr_str(ui_lang, fit.label()),
                                    );
                                }
                            });
                        ui.separator();
                        ui.label(tr_str(ui_lang, "Media Opacity:"));
                        ui.add(
                            egui::Slider::new(&mut draft.media_opacity, 0.10..=1.00)
                                .fixed_decimals(2),
                        );
                        ui.separator();
                        ui.label(tr_str(ui_lang, "GIF Speed:"));
                        ui.add(
                            egui::Slider::new(&mut draft.gif_speed, 0.25..=2.50)
                                .suffix("x")
                                .fixed_decimals(2),
                        );
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr_str(ui_lang, "Fit:"));
                        egui::ComboBox::from_id_salt("custom_theme_media_fit")
                            .selected_text(tr_str(ui_lang, draft.media_fit.label()))
                            .show_ui(ui, |ui| {
                                for &fit in &BackgroundFitMode::ALL {
                                    ui.selectable_value(
                                        &mut draft.media_fit,
                                        fit,
                                        tr_str(ui_lang, fit.label()),
                                    );
                                }
                            });
                    });
                    ui.add_space(3.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr_str(ui_lang, "Media Opacity:"));
                        ui.add(
                            egui::Slider::new(&mut draft.media_opacity, 0.10..=1.00)
                                .fixed_decimals(2),
                        );
                    });
                    ui.add_space(3.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr_str(ui_lang, "GIF Speed:"));
                        ui.add(
                            egui::Slider::new(&mut draft.gif_speed, 0.25..=2.50)
                                .suffix("x")
                                .fixed_decimals(2),
                        );
                    });
                }
            }

            ui.add_space(6.0);

            // 4. Deterministic Ambient Effect Layer + Seed
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "Effect:"));
                egui::ComboBox::from_id_salt("custom_theme_effect_style")
                    .selected_text(tr_str(ui_lang, draft.effect_style.label()))
                    .show_ui(ui, |ui| {
                        for &eff in &ThemeEffectStyle::ALL {
                            ui.selectable_value(
                                &mut draft.effect_style,
                                eff,
                                tr_str(ui_lang, eff.label()),
                            );
                        }
                    });
                if studio_w >= 480.0 {
                    ui.separator();
                    ui.label(tr_str(ui_lang, "Intensity:"));
                    ui.add(
                        egui::Slider::new(&mut draft.effect_intensity, 0.0..=1.6)
                            .fixed_decimals(2),
                    );
                }
            });
            if studio_w < 480.0 {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr_str(ui_lang, "Intensity:"));
                    ui.add(
                        egui::Slider::new(&mut draft.effect_intensity, 0.0..=1.6)
                            .fixed_decimals(2),
                    );
                });
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "Deterministic Seed:"));
                let seed_w = ui.available_width().clamp(100.0, 145.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.qol.custom_theme_seed_input)
                        .desired_width(seed_w)
                        .hint_text(tr_str(ui_lang, "Numeric seed")),
                );
                if resp.changed() {
                    if let Ok(parsed) = self.qol.custom_theme_seed_input.trim().parse::<u64>() {
                        if parsed != 0 {
                            draft.seed = parsed;
                        }
                    }
                }
                if icon_button(
                    ui,
                    palette,
                    UiIcon::Refresh,
                    tr_str(ui_lang, "Roll Deterministic Seed"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Advances the seed deterministically via SplitMix64 for a fresh, reproducible star/particle layout",
                ))
                .clicked()
                {
                    draft.seed = CustomTheme::next_deterministic_seed(draft.seed);
                    self.qol.custom_theme_seed_input = draft.seed.to_string();
                }
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if icon_button(
                    ui,
                    palette,
                    UiIcon::Check,
                    tr_str(ui_lang, "Save & Apply Theme"),
                )
                .clicked()
                {
                    do_save_apply = true;
                }
                if icon_button(
                    ui,
                    palette,
                    UiIcon::Sparkles,
                    tr_str(ui_lang, "Save Without Switching"),
                )
                .clicked()
                {
                    do_save_only = true;
                }
                if icon_button(
                    ui,
                    palette,
                    UiIcon::ExternalLink,
                    tr_str(ui_lang, "Export Theme (.json)"),
                )
                .clicked()
                {
                    let fname = format!("{}.json", CustomTheme::sanitize_id(&draft.name));
                    if let Some(dst) = super::pick_theme_json_save_file(&fname) {
                        match serde_json::to_string_pretty(&draft.sanitized())
                            .map_err(|e| e.to_string())
                            .and_then(|s| std::fs::write(&dst, s).map_err(|e| e.to_string()))
                        {
                            Ok(()) => {
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!("Exported custom theme to '{}'.", dst.display()),
                                    ),
                                    false,
                                    Instant::now(),
                                ));
                            }
                            Err(e) => {
                                self.status_msg = Some((
                                    tr_owned(
                                        ui_lang,
                                        &format!("Failed to export theme: {}", e),
                                    ),
                                    true,
                                    Instant::now(),
                                ));
                            }
                        }
                    }
                }
                if icon_button_colored(
                    ui,
                    UiIcon::Close,
                    palette.text_muted,
                    tr_str(ui_lang, "Cancel"),
                    palette.text_primary,
                )
                .clicked()
                {
                    close_editor = true;
                }
            });
        });

        self.qol.custom_theme_draft = Some(draft);
        if do_save_apply {
            self.save_custom_theme_draft(ui.ctx(), true);
        } else if do_save_only {
            self.save_custom_theme_draft(ui.ctx(), false);
        }
        if close_editor {
            self.qol.custom_theme_draft = None;
        }
    }

    pub(in crate::ui) fn render_themes(&mut self, ui: &mut egui::Ui) {
        let ui_lang = effective_language(&self.config);
        let active_theme = self.config.ui_theme;
        let has_active_custom = self.config.active_custom_theme().is_some();
        let palette = ThemePalette::for_config(&self.config);
        let time_secs = ui.ctx().input(|i| i.time);

        icon_heading(
            ui,
            &palette,
            UiIcon::Themes,
            tr_str(ui_lang, "Themes & Visual Appearance"),
        );
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(tr_owned(
                ui_lang,
                &format!(
                    "Choose from {} handcrafted animated themes (including Solar System, Solar Eclipse, Stormfront Lightning & Japanese Sakura Tree) or create your own custom deterministic themes & animated GIFs.",
                    UiTheme::all().len()
                ),
            ))
            .size(11.5)
            .color(palette.text_muted),
        );
        ui.add_space(10.0);

        // --- Active Theme Showcase Hero Banner ---
        let avail_w = ui.available_width().max(120.0);
        let hero_h = if avail_w < 460.0 {
            148.0
        } else {
            (avail_w / 5.0).clamp(132.0, 160.0).round()
        };
        let (hero_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, hero_h), Sense::hover());
        if ui.is_rect_visible(hero_rect) {
            let painter = ui.painter();
            painter.rect_filled(hero_rect, Rounding::same(9.0), palette.window_bg);
            if let Some(custom) = self.config.active_custom_theme() {
                let _ = paint_custom_theme_backdrop_with_seed(
                    ui.ctx(),
                    painter,
                    hero_rect.shrink(0.5),
                    Rounding::same(8.5),
                    custom,
                    self.config.theme_ambient_effects,
                    BackdropMode::PreviewCard,
                    time_secs,
                    self.session_effect_seed,
                );
            } else if self.config.theme_ambient_effects {
                paint_theme_backdrop_with_seed(
                    painter,
                    hero_rect.shrink(0.5),
                    Rounding::same(8.5),
                    active_theme,
                    BackdropMode::PreviewCard,
                    time_secs,
                    default_seed_for_theme(active_theme) ^ self.session_effect_seed,
                );
            }
            painter.rect_stroke(
                hero_rect,
                Rounding::same(9.0),
                Stroke::new(1.3_f32, palette.accent_primary),
            );
        }

        let hero_text_w = if avail_w < 460.0 {
            (avail_w - 28.0).max(80.0)
        } else {
            (avail_w * 0.66).max(240.0)
        };
        let hero_text_rect = Rect::from_min_max(
            hero_rect.min + Vec2::new(14.0, 12.0),
            Pos2::new(
                (hero_rect.left() + 14.0 + hero_text_w).min(hero_rect.right() - 12.0),
                hero_rect.bottom() - 10.0,
            ),
        );
        let mut hero_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("active_theme_hero_banner")
                .max_rect(hero_text_rect)
                .layout(egui::Layout::top_down(egui::Align::LEFT)),
        );
        hero_ui.set_clip_rect(hero_ui.clip_rect().intersect(hero_rect));
        let (hero_name, hero_badge, hero_tagline) =
            if let Some(ct) = self.config.active_custom_theme() {
                (
                    ct.name.clone(),
                    tr_str(ui_lang, "CUSTOM THEME").to_string(),
                    tr_owned(
                        ui_lang,
                        &format!(
                            "Custom deterministic theme (Effect: {} | Seed: {}).",
                            tr_str(ui_lang, ct.effect_style.label()),
                            ct.seed
                        ),
                    ),
                )
            } else {
                (
                    tr_str(ui_lang, active_theme.label()).to_string(),
                    tr_str(ui_lang, active_theme.badge()).to_string(),
                    tr_str(ui_lang, active_theme.tagline()).to_string(),
                )
            };
        hero_ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr_owned(
                    ui_lang,
                    &format!("Active Theme: {}", hero_name),
                ))
                .strong()
                .size(15.0)
                .color(palette.title_color),
            );
            egui::Frame::none()
                .fill(palette.pill_bg)
                .stroke(Stroke::new(1.0_f32, palette.pill_border))
                .rounding(4.0)
                .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(hero_badge)
                            .size(10.0)
                            .strong()
                            .color(palette.pill_text),
                    );
                });
        });
        hero_ui.add_space(4.0);
        hero_ui.add(
            egui::Label::new(
                egui::RichText::new(hero_tagline)
                    .size(11.5)
                    .color(palette.text_primary),
            )
            .wrap(),
        );
        hero_ui.add_space(6.0);
        hero_ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(tr_str(ui_lang, "Palette:"))
                    .size(10.5)
                    .color(palette.text_muted),
            );
            paint_swatch_dots(ui, palette.swatch, 5.5);
        });

        ui.add_space(8.0);

        // --- Quick Controls Strip ---
        let prev_ambient = self.config.theme_ambient_effects;
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(
                &mut self.config.theme_ambient_effects,
                tr_str(ui_lang, "Animated Theme Artwork & Ambient Effects"),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Displays each theme's lightweight, unique non-repeating animated artwork (Solar System, Star Gazer, Sakura Tree, Aurora, and custom effects) clipped cleanly inside rounded glass panels",
            ));

            ui.separator();

            if icon_button(
                ui,
                &palette,
                UiIcon::Eye,
                tr_str(ui_lang, "Preview Notification HUD"),
            )
            .on_hover_text(tr_str(
                ui_lang,
                "Shows a live server notification overlay styled in the currently active theme",
            ))
            .clicked()
            {
                self.save_config_if_autosave();
                let ip_line = if self.config.hide_server_ip {
                    "Hidden (Privacy Mode)"
                } else {
                    "128.116.30.33"
                };
                let sample_msg = format!(
                    "Server Location: Tokyo, Japan\nServer IP: {} | Ping: 24 ms",
                    ip_line
                );
                crate::launcher::notification::OsNotifier::send_notification_with_options(
                    "OxideStrap - Connected to Server",
                    &sample_msg,
                    false,
                    true,
                );
                self.status_msg = Some((
                    tr_owned(
                        ui_lang,
                        &format!(
                            "Previewing '{}' Notification HUD!",
                            self.config.active_theme_label()
                        ),
                    ),
                    false,
                    Instant::now(),
                ));
            }

            if (has_active_custom || active_theme != UiTheme::OxideMidnight)
                && icon_button(
                    ui,
                    &palette,
                    UiIcon::Refresh,
                    tr_str(ui_lang, "Reset to Default"),
                )
                .clicked()
            {
                self.apply_ui_theme_selection(ui.ctx(), UiTheme::OxideMidnight);
            }
        });

        if self.config.theme_ambient_effects != prev_ambient {
            self.save_config_if_autosave();
        }

        ui.add_space(10.0);

        // --- My Custom Themes & GIFs Section ---
        ui.horizontal_wrapped(|ui| {
            let (sp_rect, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
            if ui.is_rect_visible(sp_rect) {
                paint_ui_icon(
                    ui.painter(),
                    sp_rect,
                    UiIcon::Sparkles,
                    palette.accent_primary,
                );
            }
            ui.label(
                egui::RichText::new(tr_str(ui_lang, "My Custom Themes & GIFs"))
                    .strong()
                    .size(13.5)
                    .color(palette.title_color),
            );
            ui.add_space(6.0);
            if icon_button(
                ui,
                &palette,
                UiIcon::Plus,
                tr_str(ui_lang, "Create Custom Theme"),
            )
            .clicked()
            {
                let next_idx = self.config.custom_themes.len() + 1;
                let unique_id =
                    self.allocate_unique_custom_theme_id(&format!("custom_theme_{}", next_idx));
                let seed = CustomTheme::next_deterministic_seed(
                    0x501A_57A2_0001u64.wrapping_add(next_idx as u64),
                );
                let draft = CustomTheme::from_preset(
                    unique_id,
                    format!("Custom Theme {}", next_idx),
                    active_theme,
                    seed,
                );
                self.qol.custom_theme_seed_input = draft.seed.to_string();
                self.qol.custom_theme_draft = Some(draft);
                self.qol.custom_theme_draft_is_new = true;
            }
            if icon_button(
                ui,
                &palette,
                UiIcon::Download,
                tr_str(ui_lang, "Import Theme (.json)"),
            )
            .clicked()
            {
                if let Some(path) = super::pick_theme_json_open_file() {
                    match std::fs::read_to_string(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|s| {
                            serde_json::from_str::<CustomTheme>(&s).map_err(|e| e.to_string())
                        }) {
                        Ok(imported) => {
                            let mut clean = imported.sanitized();
                            clean.id = self.allocate_unique_custom_theme_id(&clean.name);
                            let name = clean.name.clone();
                            let id = clean.id.clone();
                            self.config.custom_themes.push(clean);
                            self.apply_custom_theme_selection(ui.ctx(), &id);
                            self.status_msg = Some((
                                tr_owned(
                                    ui_lang,
                                    &format!("Imported and activated custom theme '{}'.", name),
                                ),
                                false,
                                Instant::now(),
                            ));
                        }
                        Err(e) => {
                            self.status_msg = Some((
                                tr_owned(
                                    ui_lang,
                                    &format!("Could not import custom theme JSON: {}", e),
                                ),
                                true,
                                Instant::now(),
                            ));
                        }
                    }
                }
            }
        });
        ui.add_space(6.0);

        if self.qol.custom_theme_draft.is_some() {
            self.render_custom_theme_studio(ui, &palette, time_secs);
            ui.add_space(8.0);
        }

        let gap = 10.0_f32;
        let gallery_avail_w = ui.available_width();
        let (gallery_cols, card_w) = themes_gallery_layout(gallery_avail_w, gap);

        if !self.config.custom_themes.is_empty() {
            enum ThemeCardAction {
                Apply(usize),
                Edit(usize),
                Duplicate(usize),
                Delete(usize),
            }

            let custom_len = self.config.custom_themes.len();
            let active_id_ref = self.config.active_custom_theme_id.as_deref();
            let ambient = self.config.theme_ambient_effects;
            let session_seed = self.session_effect_seed;
            let mut pending_action: Option<ThemeCardAction> = None;

            for row_start in (0..custom_len).step_by(gallery_cols) {
                let row_end = (row_start + gallery_cols).min(custom_len);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for idx in row_start..row_end {
                        let ct = &self.config.custom_themes[idx];
                        let is_act = active_id_ref == Some(ct.id.as_str());
                        match render_custom_theme_card(
                            ui,
                            ct,
                            is_act,
                            ambient,
                            card_w,
                            time_secs,
                            session_seed,
                            ui_lang,
                        ) {
                            CustomCardAction::Apply => {
                                pending_action = Some(ThemeCardAction::Apply(idx));
                            }
                            CustomCardAction::Edit => {
                                pending_action = Some(ThemeCardAction::Edit(idx));
                            }
                            CustomCardAction::Duplicate => {
                                pending_action = Some(ThemeCardAction::Duplicate(idx));
                            }
                            CustomCardAction::Delete => {
                                pending_action = Some(ThemeCardAction::Delete(idx));
                            }
                            CustomCardAction::None => {}
                        }
                    }
                });
                ui.add_space(gap);
            }

            match pending_action {
                Some(ThemeCardAction::Apply(idx)) => {
                    let id = self.config.custom_themes[idx].id.clone();
                    self.apply_custom_theme_selection(ui.ctx(), &id);
                }
                Some(ThemeCardAction::Edit(idx)) => {
                    let ct = self.config.custom_themes[idx].clone();
                    self.qol.custom_theme_seed_input = ct.seed.to_string();
                    self.qol.custom_theme_draft = Some(ct);
                    self.qol.custom_theme_draft_is_new = false;
                }
                Some(ThemeCardAction::Duplicate(idx)) => {
                    let mut dup = self.config.custom_themes[idx].clone();
                    let orig_seed = dup.seed;
                    dup.name = format!("{} Copy", dup.name);
                    dup.id = self.allocate_unique_custom_theme_id(&dup.name);
                    dup.seed = CustomTheme::next_deterministic_seed(orig_seed);
                    let dup_name = dup.name.clone();
                    self.config.custom_themes.push(dup);
                    self.save_config_if_autosave();
                    self.status_msg = Some((
                        tr_owned(
                            ui_lang,
                            &format!("Duplicated custom theme as '{}'.", dup_name),
                        ),
                        false,
                        Instant::now(),
                    ));
                }
                Some(ThemeCardAction::Delete(idx)) => {
                    let del_id = self.config.custom_themes.remove(idx).id;
                    if self.config.active_custom_theme_id.as_deref() == Some(del_id.as_str()) {
                        self.config.active_custom_theme_id = None;
                        StyleManager::apply_theme_for_config(ui.ctx(), &self.config);
                        self.qol.active_theme_visual_sig = self.compute_active_theme_signature();
                    }
                    if self
                        .qol
                        .custom_theme_draft
                        .as_ref()
                        .map_or(false, |d| d.id == del_id)
                    {
                        self.qol.custom_theme_draft = None;
                    }
                    self.save_config_if_autosave();
                    self.status_msg = Some((
                        tr_str(ui_lang, "Deleted custom theme.").to_string(),
                        false,
                        Instant::now(),
                    ));
                }
                None => {}
            }
        } else if self.qol.custom_theme_draft.is_none() {
            ui.label(
                egui::RichText::new(tr_str(
                    ui_lang,
                    "No custom themes yet - click 'Create Custom Theme' to add your own palette, animated GIF, and deterministic effects.",
                ))
                .size(10.5)
                .color(palette.text_muted),
            );
            ui.add_space(6.0);
        }

        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(tr_owned(
                ui_lang,
                &format!("Built-In Aesthetic Themes ({})", UiTheme::all().len()),
            ))
            .strong()
            .size(13.5)
            .color(palette.title_color),
        );
        ui.add_space(6.0);

        // --- Built-In Aesthetic Themes Responsive Visual Gallery (1/2/3-col responsive) ---
        let mut clicked_theme: Option<UiTheme> = None;
        let active_is_builtin = self.config.active_custom_theme().is_none();
        let session_seed = self.session_effect_seed;

        for row in UiTheme::all().chunks(gallery_cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &theme in row {
                    let is_active = active_is_builtin && theme == self.config.ui_theme;
                    if render_theme_card(
                        ui,
                        theme,
                        is_active,
                        self.config.theme_ambient_effects,
                        card_w,
                        time_secs,
                        session_seed,
                        ui_lang,
                    ) {
                        clicked_theme = Some(theme);
                    }
                }
            });
            ui.add_space(gap);
        }

        if let Some(chosen) = clicked_theme {
            self.apply_ui_theme_selection(ui.ctx(), chosen);
        }

        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(tr_str(
                ui_lang,
                "Tip: Press Ctrl+K from any tab and type a theme name (for example, 'solar', 'star gazer', 'sakura', 'aurora', or any custom theme name) to switch instantly.",
            ))
            .size(10.5)
            .color(palette.text_muted),
        );
    }

    /// Window Layout, UI Scale, Compact Density & Startup Tab card (rendered in Settings & About).
    pub(in crate::ui) fn render_window_ergonomics_card(&mut self, ui: &mut egui::Ui) {
        let ui_lang = effective_language(&self.config);
        let palette = ThemePalette::for_config(&self.config);
        StyleManager::card_frame(&palette).show(ui, |ui| {
            icon_heading(
                ui,
                &palette,
                UiIcon::Sliders,
                tr_str(ui_lang, "Window Layout, UI Scale & Startup"),
            );
            ui.add_space(4.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "UI Layout Style:"));
                for &layout_opt in WindowLayout::all() {
                    let selected = self.config.window_layout == layout_opt;
                    if ui
                        .selectable_label(selected, tr_str(ui_lang, layout_opt.display_name()))
                        .clicked()
                        && !selected
                    {
                        self.config.window_layout = layout_opt;
                        self.save_config_if_autosave();
                        ui.ctx().request_repaint();
                    }
                }
            });

            ui.add_space(4.0);
            if ui
                .checkbox(
                    &mut self.config.subtle_bg_pattern,
                    tr_str(ui_lang, "Subtle Geometric Background Micro-Pattern"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Adds a subtle geometric micro-pattern over the dark glass window backdrop",
                ))
                .changed()
            {
                self.save_config_if_autosave();
                ui.ctx().request_repaint();
            }

            ui.add_space(4.0);
            if ui
                .checkbox(
                    &mut self.config.skip_splash_when_up_to_date,
                    tr_str(ui_lang, "Skip Splash Window When Up-to-Date (Instant Launch)"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Launches Roblox and Studio immediately without opening the Splash window when your local install is already up to date (still opens Splash for downloads, updates, or Crash Doctor warnings)",
                ))
                .changed()
            {
                self.save_config_if_autosave();
                ui.ctx().request_repaint();
            }

            ui.add_space(4.0);
            let mut scale_or_density_changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "UI Scale:"));
                for &preset in &UI_SCALE_PRESETS {
                    let pct_label = format!("{}%", (preset * 100.0).round() as u32);
                    let selected = (self.config.ui_scale - preset).abs() < 0.01;
                    if ui.selectable_label(selected, pct_label).clicked() && !selected {
                        self.config.ui_scale = preset;
                        scale_or_density_changed = true;
                    }
                }
                ui.separator();
                if ui
                    .checkbox(
                        &mut self.config.compact_density,
                        tr_str(ui_lang, "Compact Density Mode (Tighter Padding & Spacing)"),
                    )
                    .on_hover_text(tr_str(
                        ui_lang,
                        "Reduces panel padding and vertical spacing to fit more controls on screen",
                    ))
                    .changed()
                {
                    scale_or_density_changed = true;
                }
            });

            if scale_or_density_changed {
                StyleManager::apply_ui_scale_and_density(
                    ui.ctx(),
                    self.config.ui_scale,
                    self.config.compact_density,
                );
                self.active_ui_scale = crate::config::sanitize_ui_scale(self.config.ui_scale);
                self.active_compact_density = self.config.compact_density;
                self.save_config_if_autosave();
                ui.ctx().request_repaint();
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(tr_str(ui_lang, "Startup Tab:"));
                let prev_tab = self.config.startup_tab;
                egui::ComboBox::from_id_salt("startup_tab_combo")
                    .selected_text(tr_str(ui_lang, self.config.startup_tab.label()))
                    .show_ui(ui, |ui| {
                        for &opt in &StartupTab::ALL {
                            ui.selectable_value(
                                &mut self.config.startup_tab,
                                opt,
                                tr_str(ui_lang, opt.label()),
                            );
                        }
                    });
                if self.config.startup_tab != prev_tab {
                    self.save_config_if_autosave();
                }

                ui.separator();
                if icon_button(
                    ui,
                    &palette,
                    UiIcon::Refresh,
                    tr_str(ui_lang, "Reset Window Position & Size"),
                )
                .on_hover_text(tr_str(
                    ui_lang,
                    "Clears saved window coordinates and dimensions so next launch re-centers at 780x580",
                ))
                .clicked()
                {
                    self.reset_saved_window_geometry(ui.ctx());
                    self.status_msg = Some((
                        tr_str(
                            ui_lang,
                            "Cleared saved window position & size (next launch defaults to centered 780x580).",
                        )
                        .to_string(),
                        false,
                        Instant::now(),
                    ));
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::app::ActiveTab;
    use crate::ui::overlay_hud::{render_banner_to_rgba_image_themed, EguiSoftwareRenderer};
    use crate::ui::style::StyleManager;
    use crate::ui::themes::paint_theme_backdrop;

    struct ThemesTestSandbox {
        _proc: crate::launcher::process::ProcessTestGuard,
        root: std::path::PathBuf,
    }

    impl ThemesTestSandbox {
        fn new(label: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let _proc = crate::launcher::process::ProcessTestGuard::acquire_with_safety_guard();
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let root = std::env::temp_dir().join(format!(
                "oxidestrap_themes_test_{}_{}_{}",
                label,
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            crate::config::Paths::set_test_oxidestrap_dir(Some(root.clone()));
            crate::config::Paths::set_test_roblox_versions_dir(Some(root.join("Versions")));
            crate::config::Paths::set_test_roblox_studio_dir(Some(root.join("Studio")));
            Self { _proc, root }
        }
    }

    impl Drop for ThemesTestSandbox {
        fn drop(&mut self) {
            crate::config::Paths::set_test_roblox_studio_dir(None);
            crate::config::Paths::set_test_roblox_versions_dir(None);
            crate::config::Paths::set_test_oxidestrap_dir(None);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn render_main_window_bgra_and_png(
        theme: UiTheme,
        tab: ActiveTab,
        width: usize,
        height: usize,
    ) -> (Vec<u8>, image::RgbaImage) {
        let _sb = ThemesTestSandbox::new("render");
        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        StyleManager::apply_theme_variant(&ctx, theme);

        let mut win = MainWindow::new();
        win.config.ui_theme = theme;
        win.config.active_custom_theme_id = None;
        win.config.theme_ambient_effects = true;
        win.active_ui_theme = theme;
        win.current_tab = tab;

        let mut soft = EguiSoftwareRenderer::new();
        let mut bgra = Vec::with_capacity(width * height * 4);

        for _pass in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(width as f32, height as f32),
                )),
                time: Some(1.75),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                win.update_ui(ctx);
            });
            soft.render_output_to_bgra(&ctx, out, width, height, &mut bgra);
        }

        let mut rgba = vec![0u8; width * height * 4];
        for i in 0..(width * height) {
            let base = i * 4;
            let b = bgra[base] as f32;
            let g = bgra[base + 1] as f32;
            let r = bgra[base + 2] as f32;
            let a = (bgra[base + 3] as f32) / 255.0;
            let inv = 1.0 - a;
            rgba[base] = (r + 10.0 * inv).round().clamp(0.0, 255.0) as u8;
            rgba[base + 1] = (g + 12.0 * inv).round().clamp(0.0, 255.0) as u8;
            rgba[base + 2] = (b + 18.0 * inv).round().clamp(0.0, 255.0) as u8;
            rgba[base + 3] = 255;
        }
        (bgra, image::RgbaImage::from_raw(width as u32, height as u32, rgba).unwrap())
    }

    #[test]
    fn test_themes_gallery_and_sakura_dashboard_render_cleanly() {
        let (oxide_bgra, oxide_img) =
            render_main_window_bgra_and_png(UiTheme::OxideMidnight, ActiveTab::Themes, 780, 580);
        let (sakura_gal_bgra, gallery_img) =
            render_main_window_bgra_and_png(UiTheme::JapaneseSakura, ActiveTab::Themes, 780, 580);
        let (_, dash_img) =
            render_main_window_bgra_and_png(UiTheme::JapaneseSakura, ActiveTab::Dashboard, 780, 580);
        let (aurora_bgra, aurora_dash) =
            render_main_window_bgra_and_png(UiTheme::NordicAurora, ActiveTab::Dashboard, 780, 580);
        let (solar_bgra, solar_dash) =
            render_main_window_bgra_and_png(UiTheme::SolarSystem, ActiveTab::Dashboard, 780, 580);
        let (star_bgra, star_dash) =
            render_main_window_bgra_and_png(UiTheme::StarGazer, ActiveTab::Dashboard, 780, 580);

        for (name, buf) in [
            ("OxideMidnight", &oxide_bgra),
            ("JapaneseSakura", &sakura_gal_bgra),
            ("NordicAurora", &aurora_bgra),
            ("SolarSystem", &solar_bgra),
            ("StarGazer", &star_bgra),
        ] {
            for &(x, y) in &[
                (0usize, 0usize),
                (1, 0),
                (0, 1),
                (779, 0),
                (778, 0),
                (779, 1),
                (0, 579),
                (1, 579),
                (0, 578),
                (779, 579),
                (778, 579),
                (779, 578),
            ] {
                let alpha = buf[(y * 780 + x) * 4 + 3];
                assert_eq!(
                    alpha, 0,
                    "{} bled non-transparent pixel (a={}) outside rounded corner at ({}, {})",
                    name, alpha, x, y
                );
            }
        }

        let count_sakura_pink = |img: &image::RgbaImage| -> usize {
            img.pixels()
                .filter(|px| px[0] > 180 && px[2] > 130 && px[0] > px[1].saturating_add(25))
                .count()
        };
        assert!(count_sakura_pink(&gallery_img) > 1500);
        assert!(count_sakura_pink(&dash_img) > 1200);

        // Verify visible solar gold pixels on SolarSystem and starlight blue pixels on StarGazer
        let solar_gold_px = solar_dash
            .pixels()
            .filter(|px| px[0] > 165 && px[1] > 120 && px[0] > px[2].saturating_add(45))
            .count();
        assert!(solar_gold_px > 600, "SolarSystem missing golden sun/accent pixels");

        let star_blue_px = star_dash
            .pixels()
            .filter(|px| px[2] > 160 && px[1] > 120 && px[2] > px[0].saturating_add(25))
            .count();
        assert!(star_blue_px > 800, "StarGazer missing starlight blue pixels");

        if let Ok(dump_dir) = std::env::var("OXIDESTRAP_DUMP_THEME_PREVIEWS") {
            let dir = std::path::PathBuf::from(dump_dir);
            let _ = std::fs::create_dir_all(&dir);
            let _ = gallery_img.save(dir.join("preview_sakura_gallery_v2.png"));
            let _ = dash_img.save(dir.join("preview_sakura_dashboard_v2.png"));
            let _ = oxide_img.save(dir.join("preview_oxide_midnight_corners_v2.png"));
            let _ = aurora_dash.save(dir.join("preview_aurora_dashboard_v2.png"));
            let _ = solar_dash.save(dir.join("preview_solar_system_dashboard.png"));
            let _ = star_dash.save(dir.join("preview_star_gazer_dashboard.png"));
            let (_, all12_gal) =
                render_main_window_bgra_and_png(UiTheme::StarGazer, ActiveTab::Themes, 780, 1460);
            let _ = all12_gal.save(dir.join("preview_all12_themes_gallery.png"));
            let hud_img = render_banner_to_rgba_image_themed(
                "OxideStrap - Connected to Server",
                "Server Location: Oslo, Norway\nServer IP: 128.116.30.33 | Ping: 24 ms",
                1.5,
                0.82,
                UiTheme::NordicAurora,
                true,
            );
            let _ = hud_img.save(dir.join("preview_aurora_hud_v2.png"));
        }

        if let Ok(dump_dir) = std::env::var("OXIDESTRAP_DUMP_ALL20_WYSIWYG") {
            let dir = std::path::PathBuf::from(dump_dir);
            let _ = std::fs::create_dir_all(&dir);
            // Render all 20 themes into 4 clean high-res contact sheets (5 themes per sheet:
            // Left = clean WindowAmbient 520x386 (exact 780x580 aspect), Right = exact PreviewCard 348x178)
            let themes = UiTheme::all();
            let render_panel = |theme: UiTheme, mode: BackdropMode, w: usize, h: usize| -> image::RgbaImage {
                let ctx = egui::Context::default();
                StyleManager::setup_fonts(&ctx);
                let p = ThemePalette::for_theme(theme);
                let mut soft = EguiSoftwareRenderer::new();
                let mut bgra = Vec::with_capacity(w * h * 4);
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w as f32, h as f32))),
                    time: Some(3.25),
                    ..Default::default()
                };
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::none())
                        .show(ctx, |ui| {
                            let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(w as f32, h as f32));
                            let painter = ui.painter();
                            let bg_solid = Color32::from_rgb(p.swatch[0].r(), p.swatch[0].g(), p.swatch[0].b());
                            painter.rect_filled(r, Rounding::same(8.0), bg_solid);
                            paint_theme_backdrop(painter, r, Rounding::same(8.0), theme, mode, 3.25);
                            if matches!(mode, BackdropMode::PreviewCard) {
                                paint_mini_banner_chrome(painter, r, &p, false, theme.badge());
                            } else {
                                painter.text(
                                    Pos2::new(14.0, 14.0),
                                    egui::Align2::LEFT_TOP,
                                    format!("{} (Window 780x580 ratio)", theme.label()),
                                    egui::FontId::proportional(13.0),
                                    p.title_color,
                                );
                            }
                            painter.rect_stroke(r, Rounding::same(8.0), Stroke::new(1.2_f32, p.window_border));
                        });
                });
                soft.render_output_to_bgra(&ctx, out, w, h, &mut bgra);
                let mut rgba = vec![0u8; w * h * 4];
                for i in 0..(w * h) {
                    let b_i = i * 4;
                    let b = bgra[b_i] as f32;
                    let g = bgra[b_i + 1] as f32;
                    let r = bgra[b_i + 2] as f32;
                    let a = (bgra[b_i + 3] as f32) / 255.0;
                    let inv = 1.0 - a;
                    rgba[b_i] = (r + 10.0 * inv).round().clamp(0.0, 255.0) as u8;
                    rgba[b_i + 1] = (g + 12.0 * inv).round().clamp(0.0, 255.0) as u8;
                    rgba[b_i + 2] = (b + 18.0 * inv).round().clamp(0.0, 255.0) as u8;
                    rgba[b_i + 3] = 255;
                }
                image::RgbaImage::from_raw(w as u32, h as u32, rgba).unwrap()
            };

            let (win_w, win_h) = (468usize, 348usize); // exact 780:580 (1.345:1)
            let (card_w, card_h) = (350usize, 179usize); // exact PreviewCard 1.95:1
            let pad = 14usize;
            let row_h = win_h + pad;
            let sheet_w = pad + win_w + pad + card_w + pad;
            for (sheet_idx, chunk) in themes.chunks(5).enumerate() {
                let sheet_h = pad + chunk.len() * row_h;
                let mut sheet = image::RgbaImage::from_pixel(
                    sheet_w as u32,
                    sheet_h as u32,
                    image::Rgba([10, 12, 18, 255]),
                );
                for (r_i, &theme) in chunk.iter().enumerate() {
                    let y0 = pad + r_i * row_h;
                    let w_img = render_panel(theme, BackdropMode::WindowAmbient, win_w, win_h);
                    let c_img = render_panel(theme, BackdropMode::PreviewCard, card_w, card_h);
                    image::imageops::overlay(&mut sheet, &w_img, pad as i64, y0 as i64);
                    image::imageops::overlay(
                        &mut sheet,
                        &c_img,
                        (pad + win_w + pad) as i64,
                        (y0 + (win_h - card_h) / 2) as i64,
                    );
                }
                let _ = sheet.save(dir.join(format!("all20_wysiwyg_sheet_{}.png", sheet_idx + 1)));
            }
        }
    }

    #[test]
    fn test_custom_theme_animated_gif_renders_rounded_clipped_and_advances_frames() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame, Rgba, RgbaImage};

        let sb = ThemesTestSandbox::new("custom_gif");
        let themes_dir = crate::config::Paths::themes_dir();
        std::fs::create_dir_all(&themes_dir).unwrap();

        // Write a real 2-frame animated GIF (frame 0 = warm amber, frame 1 = bright cyan)
        let gif_path = themes_dir.join("test_anim.gif");
        let mut gif_bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif_bytes);
            let f0 = RgbaImage::from_pixel(64, 48, Rgba([230, 120, 40, 255]));
            let f1 = RgbaImage::from_pixel(64, 48, Rgba([30, 210, 240, 255]));
            enc.encode_frame(Frame::from_parts(f0, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
            enc.encode_frame(Frame::from_parts(f1, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
        }
        std::fs::write(&gif_path, &gif_bytes).unwrap();

        let mut custom = CustomTheme::from_preset(
            "gif_custom".to_string(),
            "Animated GIF Theme".to_string(),
            UiTheme::StarGazer,
            777_777,
        );
        custom.background_media = Some("test_anim.gif".to_string());
        custom.media_opacity = 0.65;
        custom.effect_style = ThemeEffectStyle::StarGazer;

        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);

        let mut win = MainWindow::new();
        win.config.custom_themes.push(custom.clone());
        win.config.active_custom_theme_id = Some(custom.id.clone());
        win.config.theme_ambient_effects = true;
        win.current_tab = ActiveTab::Dashboard;
        StyleManager::apply_theme_for_config(&ctx, &win.config);

        let (width, height) = (780usize, 580usize);
        let mut soft = EguiSoftwareRenderer::new();
        let mut bgra_f0 = Vec::with_capacity(width * height * 4);
        let mut bgra_f1 = Vec::with_capacity(width * height * 4);

        let render_at = |win: &mut MainWindow, soft: &mut EguiSoftwareRenderer, t: f64, buf: &mut Vec<u8>| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(width as f32, height as f32),
                )),
                time: Some(t),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                win.update_ui(ctx);
            });
            soft.render_output_to_bgra(&ctx, out, width, height, buf);
        };

        render_at(&mut win, &mut soft, 0.04, &mut bgra_f0);
        render_at(&mut win, &mut soft, 0.14, &mut bgra_f1);

        // Verify ALL 4 outer corners remain strictly transparent (alpha == 0) even with full-bleed opaque GIF
        for &(x, y) in &[(0usize, 0usize), (779, 0), (0, 579), (779, 579)] {
            assert_eq!(bgra_f0[(y * width + x) * 4 + 3], 0);
            assert_eq!(bgra_f1[(y * width + x) * 4 + 3], 0);
        }

        // Verify animated GIF frames visibly differ between t=0.04s and t=0.14s
        let diff_px = bgra_f0
            .chunks_exact(4)
            .zip(bgra_f1.chunks_exact(4))
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 20 || a[2].abs_diff(b[2]) > 20)
            .count();
        assert!(
            diff_px > 5000,
            "Expected animated GIF frames to visibly advance across the window (diff_px={})",
            diff_px
        );

        let _ = sb;
    }

    #[test]
    fn test_ui_scale_presets_and_compact_density_render_without_corner_clipping() {
        let _sb = ThemesTestSandbox::new("ui_scale");
        for &scale in &UI_SCALE_PRESETS {
            for compact in [false, true] {
                let ctx = egui::Context::default();
                StyleManager::setup_fonts(&ctx);
                StyleManager::apply_theme_variant(&ctx, UiTheme::OxideMidnight);

                let mut win = MainWindow::new();
                win.config.ui_scale = scale;
                win.config.compact_density = compact;
                win.current_tab = ActiveTab::Themes;

                let width = 780usize;
                let height = 580usize;
                let mut soft = EguiSoftwareRenderer::new();
                let mut bgra = Vec::with_capacity(width * height * 4);

                for _pass in 0..2 {
                    let zoom = ctx.zoom_factor().max(0.1);
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(width as f32 / zoom, height as f32 / zoom),
                        )),
                        time: Some(0.5),
                        ..Default::default()
                    };
                    let out = ctx.run(raw, |ctx| {
                        win.update_ui(ctx);
                    });
                    soft.render_output_to_bgra(&ctx, out, width, height, &mut bgra);
                }

                assert!((ctx.zoom_factor() - scale).abs() < 1e-4);
                for &(x, y) in &[(0usize, 0usize), (779, 0), (0, 579), (779, 579)] {
                    let alpha = bgra[(y * width + x) * 4 + 3];
                    assert_eq!(
                        alpha, 0,
                        "Scale {} compact={} leaked alpha={} at corner ({}, {})",
                        scale, compact, alpha, x, y
                    );
                }
            }
        }
    }

    #[test]
    fn test_offscreen_theme_cards_are_culled_while_preserving_scroll_height() {
        let run_gallery = |viewport_h: f32| -> (usize, f32) {
            let ctx = egui::Context::default();
            StyleManager::setup_fonts(&ctx);
            let mut content_h = 0.0_f32;
            let mut last_shape_count = 0usize;
            for _pass in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, viewport_h))),
                    time: Some(1.0),
                    ..Default::default()
                };
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out_scroll = egui::ScrollArea::vertical().show(ui, |ui| {
                            let gap = 10.0_f32;
                            let card_w = ((ui.available_width() - gap) * 0.5).max(240.0);
                            for row in UiTheme::all().chunks(2) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for &theme in row {
                                        let _ = render_theme_card(
                                            ui,
                                            theme,
                                            false,
                                            true,
                                            card_w,
                                            1.0,
                                            0,
                                            AppLanguage::English,
                                        );
                                    }
                                });
                                ui.add_space(gap);
                            }
                        });
                        content_h = out_scroll.content_size.y;
                    });
                });
                last_shape_count = out.shapes.len();
            }
            (last_shape_count, content_h)
        };

        let (small_shapes, small_content_h) = run_gallery(150.0);
        let (full_shapes, full_content_h) = run_gallery(1600.0);

        assert!(
            (small_content_h - full_content_h).abs() < 1.0,
            "Off-screen culling must preserve exact scroll content height ({} vs {})",
            small_content_h,
            full_content_h
        );
        assert!(
            small_shapes < full_shapes / 2,
            "Scrolled-out theme cards must be culled before painting (small_shapes={}, full_shapes={})",
            small_shapes,
            full_shapes
        );
    }

    #[test]
    fn test_window_ergonomics_card_renders_instant_launch_checkbox() {
        let _sb = ThemesTestSandbox::new("instant_launch_opt");
        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        let mut win = MainWindow::new();
        assert!(!win.config.skip_splash_when_up_to_date);

        for enabled in [false, true] {
            win.config.skip_splash_when_up_to_date = enabled;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 560.0))),
                time: Some(0.5),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    win.render_window_ergonomics_card(ui);
                });
            });
            assert!(!out.shapes.is_empty());
        }
    }

    #[test]
    fn test_themes_gallery_responsive_columns_and_bounds_narrow_to_wide() {
        let _sb = ThemesTestSandbox::new("themes_responsive_bounds");
        let gap = 10.0_f32;

        // Verify 1 / 2 / 3 responsive column breakpoints and card width bounds
        let (c_narrow, w_narrow) = themes_gallery_layout(340.0, gap);
        assert_eq!(c_narrow, 1);
        assert!((w_narrow - 340.0).abs() < 0.01);

        let (c_tiny, w_tiny) = themes_gallery_layout(180.0, gap);
        assert_eq!(c_tiny, 1);
        assert!(w_tiny <= 180.0 + 0.01);

        let (c_mid, w_mid) = themes_gallery_layout(760.0, gap);
        assert_eq!(c_mid, 2);
        assert!((w_mid * 2.0 + gap) <= 760.0 + 0.01);

        let (c_wide, w_wide) = themes_gallery_layout(1680.0, gap);
        assert_eq!(c_wide, 3);
        assert!((w_wide * 3.0 + gap * 2.0) <= 1680.0 + 0.01);

        let ctx = egui::Context::default();
        StyleManager::setup_fonts(&ctx);
        let mut win = MainWindow::new();
        let custom = CustomTheme::from_preset(
            "resp_custom".to_string(),
            "Very Long Custom Theme Name That Must Truncate Cleanly".to_string(),
            UiTheme::JapaneseSakura,
            42_424_242,
        );
        win.config.custom_themes.push(custom.clone());
        win.qol.custom_theme_draft = Some(custom);

        for (vw, vh) in [(512.0_f32, 352.0_f32), (640.0, 440.0), (1920.0, 1080.0)] {
            let mut content_w = 0.0_f32;
            let mut last_out = egui::FullOutput::default();
            for _pass in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(vw, vh))),
                    time: Some(1.0),
                    ..Default::default()
                };
                last_out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let out = egui::ScrollArea::vertical().show(ui, |ui| {
                            win.render_themes(ui);
                        });
                        content_w = out.content_size.x;
                    });
                });
            }
            if content_w > vw + 2.0 {
                let mut wide = Vec::new();
                for cs in &last_out.shapes {
                    let b = cs.shape.visual_bounding_rect();
                    if b.max.x > vw + 1.0 {
                        let label = match &cs.shape {
                            egui::Shape::Text(t) => format!("Text({:?})", t.galley.text()),
                            egui::Shape::Rect(_) => "Rect".to_string(),
                            _ => "Other".to_string(),
                        };
                        wide.push(format!("{} max_x={:.1} rect={:?}", label, b.max.x, b));
                    }
                }
                panic!(
                    "Themes panel overflowed horizontally at {}x{}: content_w={} wide_shapes={:?}",
                    vw, vh, content_w, wide
                );
            }
        }
    }
}
