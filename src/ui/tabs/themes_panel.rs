use std::time::Instant;

use eframe::egui::{self, Color32, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

use crate::config::{StartupTab, UiTheme, UI_SCALE_PRESETS};
use crate::ui::app::MainWindow;
use crate::ui::style::StyleManager;
use crate::ui::themes::{paint_theme_backdrop, BackdropMode, ThemePalette};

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

fn render_theme_card(
    ui: &mut egui::Ui,
    theme: UiTheme,
    is_active: bool,
    ambient_effects: bool,
    card_w: f32,
    time_secs: f64,
) -> bool {
    let p = ThemePalette::for_theme(theme);
    let card_h = 138.0_f32;
    let (card_rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
    let hovered = resp.hovered();

    let border_col = if is_active {
        p.accent_primary
    } else if hovered {
        p.button_hover_stroke
    } else {
        p.card_border
    };
    let border_w = if is_active { 1.8_f32 } else if hovered { 1.3_f32 } else { 1.0_f32 };

    // Top mini visual preview strip with each theme's bespoke procedural artwork
    let banner_h = 62.0_f32;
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

    {
        let painter = ui.painter();
        // Outer card shell
        painter.rect_filled(card_rect, Rounding::same(8.0), p.card_bg);
        painter.rect_filled(banner_rect, banner_rounding, p.window_bg);

        if ambient_effects {
            paint_theme_backdrop(
                painter,
                banner_rect,
                banner_rounding,
                theme,
                BackdropMode::PreviewCard,
                time_secs,
            );
        }

        // Mini simulated OxideStrap titlebar inside the preview banner (left-aligned so right artwork shines)
        let mini_dot = Pos2::new(banner_rect.left() + 12.0, banner_rect.top() + 14.0);
        painter.circle_filled(mini_dot, 3.6, p.accent_primary);
        painter.text(
            Pos2::new(banner_rect.left() + 21.0, banner_rect.top() + 14.0),
            egui::Align2::LEFT_CENTER,
            "OXIDESTRAP",
            egui::FontId::proportional(9.5),
            p.title_color,
        );

        // Mini accent pill bar & mock active tab pill inside the preview strip
        let tab_rect = Rect::from_min_size(
            Pos2::new(banner_rect.left() + 10.0, banner_rect.top() + 28.0),
            Vec2::new(56.0, 12.0),
        );
        painter.rect_filled(tab_rect, Rounding::same(3.0), p.selection_fill);
        painter.rect_stroke(tab_rect, Rounding::same(3.0), Stroke::new(0.8_f32, p.selection_stroke));

        let ghost_tab = Rect::from_min_size(
            Pos2::new(tab_rect.right() + 5.0, tab_rect.top()),
            Vec2::new(40.0, 12.0),
        );
        painter.rect_filled(ghost_tab, Rounding::same(3.0), p.button_fill);

        // Subtle mini progress/accent bar at bottom of preview strip
        let mini_bar = Rect::from_min_size(
            Pos2::new(banner_rect.left() + 10.0, banner_rect.bottom() - 10.0),
            Vec2::new(82.0, 3.0),
        );
        painter.rect_filled(mini_bar, Rounding::same(1.5), p.accent_primary);

        // Edition badge pill in top-right corner of preview strip
        let badge_text = if is_active { "ACTIVE" } else { theme.badge() };
        let badge_galley = painter.layout_no_wrap(
            badge_text.to_string(),
            egui::FontId::proportional(9.0),
            if is_active { p.window_bg } else { p.pill_text },
        );
        let badge_size = badge_galley.size() + Vec2::new(10.0, 4.0);
        let badge_rect = Rect::from_min_size(
            Pos2::new(banner_rect.right() - badge_size.x - 7.0, banner_rect.top() + 6.0),
            badge_size,
        );
        if is_active {
            painter.rect_filled(badge_rect, Rounding::same(4.0), p.accent_primary);
            painter.galley(
                badge_rect.min + Vec2::new(5.0, 2.0),
                badge_galley,
                Color32::from_rgb(16, 16, 22),
            );
        } else {
            painter.rect_filled(badge_rect, Rounding::same(4.0), p.pill_bg);
            painter.rect_stroke(badge_rect, Rounding::same(4.0), Stroke::new(0.9_f32, p.pill_border));
            painter.galley(badge_rect.min + Vec2::new(5.0, 2.0), badge_galley, p.pill_text);
        }

        // Divider between artwork banner and metadata body
        painter.line_segment(
            [
                Pos2::new(card_rect.left() + 1.0, banner_rect.bottom()),
                Pos2::new(card_rect.right() - 1.0, banner_rect.bottom()),
            ],
            Stroke::new(1.0_f32, p.card_border),
        );
    }

    // Card metadata body (theme label, swatches, and concise wrapped tagline)
    let body_rect = Rect::from_min_max(
        Pos2::new(card_rect.left() + 10.0, banner_rect.bottom() + 7.0),
        Pos2::new(card_rect.right() - 10.0, card_rect.bottom() - 6.0),
    );
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    body_ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(theme.label())
                .strong()
                .size(12.5)
                .color(if is_active { p.accent_primary } else { p.title_color }),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            paint_swatch_dots(ui, p.swatch, 4.5);
        });
    });
    body_ui.add_space(3.0);
    body_ui.add(
        egui::Label::new(
            egui::RichText::new(theme.tagline())
                .size(10.5)
                .color(p.text_muted),
        )
        .wrap(),
    );

    // Crisp outer card stroke drawn on top
    ui.painter()
        .rect_stroke(card_rect, Rounding::same(8.0), Stroke::new(border_w, border_col));

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.clicked()
}

impl MainWindow {
    pub(in crate::ui) fn apply_ui_theme_selection(&mut self, ctx: &egui::Context, theme: UiTheme) {
        self.config.ui_theme = theme;
        self.active_ui_theme = theme;
        crate::ui::style::StyleManager::apply_theme_variant(ctx, theme);
        if self.config.autosave_enabled {
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
            self.status_msg = Some((
                format!("Theme switched to '{}' and saved!", theme.label()),
                false,
                Instant::now(),
            ));
        } else {
            self.status_msg = Some((
                format!(
                    "Previewing '{}' theme (click Save Settings to persist).",
                    theme.label()
                ),
                false,
                Instant::now(),
            ));
        }
    }

    pub(in crate::ui) fn render_themes(&mut self, ui: &mut egui::Ui) {
        let active_theme = self.config.ui_theme;
        let palette = ThemePalette::for_theme(active_theme);
        let time_secs = ui.ctx().input(|i| i.time);

        ui.heading("Themes & Visual Appearance");
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(
                "Choose from 10 handcrafted aesthetic themes. Themes switch live across the Main Menu, Launch Splash HUD, Server Notification Banner, and Installer.",
            )
            .size(11.5)
            .color(palette.text_muted),
        );
        ui.add_space(10.0);

        // --- Active Theme Showcase Hero Banner ---
        let avail_w = ui.available_width().max(320.0);
        let hero_h = 104.0_f32;
        let (hero_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, hero_h), Sense::hover());
        {
            let painter = ui.painter();
            painter.rect_filled(hero_rect, Rounding::same(9.0), palette.window_bg);
            if self.config.theme_ambient_effects {
                paint_theme_backdrop(
                    painter,
                    hero_rect.shrink(0.5),
                    Rounding::same(8.5),
                    active_theme,
                    BackdropMode::PreviewCard,
                    time_secs,
                );
            }
            painter.rect_stroke(
                hero_rect,
                Rounding::same(9.0),
                Stroke::new(1.3_f32, palette.accent_primary),
            );
        }

        // Left-aligned hero text so the right-hand artwork (Sakura Tree / Torii / Bamboo / Aurora) stays unobstructed
        let hero_text_rect = Rect::from_min_max(
            hero_rect.min + Vec2::new(14.0, 12.0),
            Pos2::new(hero_rect.left() + (avail_w * 0.62).max(260.0), hero_rect.bottom() - 10.0),
        );
        let mut hero_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(hero_text_rect)
                .layout(egui::Layout::top_down(egui::Align::LEFT)),
        );
        hero_ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(format!("Active Theme: {}", active_theme.label()))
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
                        egui::RichText::new(active_theme.badge())
                            .size(10.0)
                            .strong()
                            .color(palette.pill_text),
                    );
                });
        });
        hero_ui.add_space(4.0);
        hero_ui.add(
            egui::Label::new(
                egui::RichText::new(active_theme.tagline())
                    .size(11.5)
                    .color(palette.text_primary),
            )
            .wrap(),
        );
        hero_ui.add_space(6.0);
        hero_ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Palette:")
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
                "Animated Theme Artwork & Ambient Effects",
            )
            .on_hover_text(
                "Displays each theme's lightweight animated procedural artwork (simulated Northern Lights, Japanese Sakura Tree & petals, bamboo breeze, cyber grid, and more) clipped cleanly inside rounded glass panels",
            );

            ui.separator();

            if ui
                .button("Preview Notification HUD")
                .on_hover_text("Shows a live server notification overlay styled in the currently active theme")
                .clicked()
            {
                // Persist active theme so the spawned overlay process reads it immediately
                let _ = self.config.save();
                if self.config.autosave_enabled {
                    self.last_saved_config = self.config.clone();
                }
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
                    format!("Previewing '{}' Notification HUD!", active_theme.label()),
                    false,
                    Instant::now(),
                ));
            }

            if active_theme != UiTheme::OxideMidnight && ui.button("Reset to Default").clicked() {
                self.apply_ui_theme_selection(ui.ctx(), UiTheme::OxideMidnight);
            }
        });

        if self.config.theme_ambient_effects != prev_ambient && self.config.autosave_enabled {
            let _ = self.config.save();
            self.last_saved_config = self.config.clone();
        }

        ui.add_space(10.0);

        // --- Window Layout, UI Scale & Startup Ergonomics ---
        ui.group(|ui| {
            ui.label(
                egui::RichText::new("Window Layout, UI Scale & Startup")
                    .strong()
                    .size(13.0)
                    .color(palette.title_color),
            );
            ui.add_space(4.0);

            let mut scale_or_density_changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.label("UI Scale:");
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
                        "Compact Density Mode (Tighter Padding & Spacing)",
                    )
                    .on_hover_text("Reduces panel padding and vertical spacing to fit more controls on screen")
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
                if self.config.autosave_enabled {
                    let _ = self.config.save();
                    self.last_saved_config = self.config.clone();
                }
                ui.ctx().request_repaint();
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("Startup Tab:");
                let prev_tab = self.config.startup_tab;
                egui::ComboBox::from_id_salt("startup_tab_combo")
                    .selected_text(self.config.startup_tab.label())
                    .show_ui(ui, |ui| {
                        for &opt in &StartupTab::ALL {
                            ui.selectable_value(&mut self.config.startup_tab, opt, opt.label());
                        }
                    });
                if self.config.startup_tab != prev_tab && self.config.autosave_enabled {
                    let _ = self.config.save();
                    self.last_saved_config = self.config.clone();
                }

                ui.separator();
                if ui
                    .button("Reset Window Position & Size")
                    .on_hover_text("Clears saved window coordinates and dimensions so next launch re-centers at 780x580")
                    .clicked()
                {
                    self.reset_saved_window_geometry(ui.ctx());
                    self.status_msg = Some((
                        "Cleared saved window position & size (next launch defaults to centered 780x580).".to_string(),
                        false,
                        Instant::now(),
                    ));
                }
            });
        });

        ui.add_space(10.0);

        // --- 10 Aesthetic Themes 2-Column Visual Gallery ---
        let mut clicked_theme: Option<UiTheme> = None;
        let gap = 10.0_f32;
        let card_w = ((ui.available_width() - gap) * 0.5).max(240.0);

        for row in UiTheme::all().chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &theme in row {
                    if render_theme_card(
                        ui,
                        theme,
                        theme == self.config.ui_theme,
                        self.config.theme_ambient_effects,
                        card_w,
                        time_secs,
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
            egui::RichText::new(
                "Tip: Press Ctrl+K from any tab and type a theme name (for example, 'sakura', 'matcha', 'gold', or 'aurora') to switch themes instantly.",
            )
            .size(10.5)
            .color(palette.text_muted),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::app::ActiveTab;
    use crate::ui::overlay_hud::{render_banner_to_rgba_image_themed, EguiSoftwareRenderer};
    use crate::ui::style::StyleManager;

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

        // Composite premultiplied BGRA over a neutral dark desktop surface (10, 12, 18)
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

        // Verify ALL 4 outer corner pixels outside the 10px rounded border arc stay 100% transparent (alpha == 0)
        for (name, buf) in [
            ("OxideMidnight", &oxide_bgra),
            ("JapaneseSakura", &sakura_gal_bgra),
            ("NordicAurora", &aurora_bgra),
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

        // Verify visible sakura-pink accent/blossom pixels in both Themes Gallery and Dashboard
        let count_sakura_pink = |img: &image::RgbaImage| -> usize {
            img.pixels()
                .filter(|px| px[0] > 180 && px[2] > 130 && px[0] > px[1].saturating_add(25))
                .count()
        };
        assert!(count_sakura_pink(&gallery_img) > 1500);
        assert!(count_sakura_pink(&dash_img) > 1200);

        if let Ok(dump_dir) = std::env::var("OXIDESTRAP_DUMP_THEME_PREVIEWS") {
            let dir = std::path::PathBuf::from(dump_dir);
            let _ = std::fs::create_dir_all(&dir);
            let _ = gallery_img.save(dir.join("preview_sakura_gallery_v2.png"));
            let _ = dash_img.save(dir.join("preview_sakura_dashboard_v2.png"));
            let _ = oxide_img.save(dir.join("preview_oxide_midnight_corners_v2.png"));
            let _ = aurora_dash.save(dir.join("preview_aurora_dashboard_v2.png"));
            let (_, aurora_gal) =
                render_main_window_bgra_and_png(UiTheme::NordicAurora, ActiveTab::Themes, 780, 1080);
            let _ = aurora_gal.save(dir.join("preview_aurora_all10_v2.png"));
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
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(width as f32, height as f32),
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
}
