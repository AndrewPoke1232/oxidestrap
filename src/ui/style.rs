use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, Visuals};

static WINDOWS_EMOJI_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_SYMBOL_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_SEGOE_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_CJK_SC_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_CJK_JP_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_CJK_KR_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_INDIC_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static WINDOWS_THAI_FONT_BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
static FONT_EPOCH: AtomicU64 = AtomicU64::new(1);

const CONTEXT_FONT_STATE_ID: &str = "oxidestrap_context_font_state";
const CONTEXT_PREVIEW_FONT_ID: &str = "oxidestrap_context_preview_font_snap";

#[derive(Clone, Copy, Default)]
struct ContextFontState {
    preview_fonts_loaded: bool,
    unicode_fonts_loaded: bool,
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
        if GetFileSizeEx(file, &mut file_size) == 0 || file_size <= 0 {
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
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() {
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

fn append_unicode_fallbacks(family_list: &mut Vec<String>, extra_names: &[&'static str]) {
    for &name in extra_names {
        if !family_list.iter().any(|existing| existing == name) {
            family_list.push(name.to_owned());
        }
    }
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

    pub fn paint_window_outer_frame_themed(
        ctx: &egui::Context,
        is_maximized: bool,
        theme: crate::config::UiTheme,
        ambient_effects: bool,
        time_secs: f64,
    ) {
        let window_rect = ctx.screen_rect();
        if window_rect.width() <= 2.0 || window_rect.height() <= 2.0 {
            return;
        }
        let palette = crate::ui::themes::ThemePalette::for_theme(theme);
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        if is_maximized {
            bg_painter.rect_filled(window_rect, Rounding::ZERO, palette.window_bg);
            if ambient_effects {
                crate::ui::themes::paint_theme_backdrop(
                    &bg_painter,
                    window_rect,
                    Rounding::ZERO,
                    theme,
                    crate::ui::themes::BackdropMode::WindowAmbient,
                    time_secs,
                );
            }
        } else {
            let inset_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET);
            let rounding = Rounding::same(Self::WINDOW_ROUNDING);
            bg_painter.rect_filled(inset_rect, rounding, palette.window_bg);
            if ambient_effects {
                let inner_rect = inset_rect.shrink(0.5);
                let inner_rounding = Rounding::same((Self::WINDOW_ROUNDING - 0.5).max(0.0));
                crate::ui::themes::paint_theme_backdrop(
                    &bg_painter,
                    inner_rect,
                    inner_rounding,
                    theme,
                    crate::ui::themes::BackdropMode::WindowAmbient,
                    time_secs,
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
    pub fn paint_window_outer_frame_custom(
        ctx: &egui::Context,
        is_maximized: bool,
        custom: &crate::config::CustomTheme,
        ambient_effects: bool,
        time_secs: f64,
    ) -> bool {
        let window_rect = ctx.screen_rect();
        if window_rect.width() <= 2.0 || window_rect.height() <= 2.0 {
            return false;
        }
        let palette = crate::ui::themes::ThemePalette::from_custom(custom);
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        if is_maximized {
            bg_painter.rect_filled(window_rect, Rounding::ZERO, palette.window_bg);
            crate::ui::themes::paint_custom_theme_backdrop(
                ctx,
                &bg_painter,
                window_rect,
                Rounding::ZERO,
                custom,
                ambient_effects,
                crate::ui::themes::BackdropMode::WindowAmbient,
                time_secs,
            )
        } else {
            let inset_rect = window_rect.shrink(Self::WINDOW_BORDER_INSET);
            let rounding = Rounding::same(Self::WINDOW_ROUNDING);
            bg_painter.rect_filled(inset_rect, rounding, palette.window_bg);
            let inner_rect = inset_rect.shrink(0.5);
            let inner_rounding = Rounding::same((Self::WINDOW_ROUNDING - 0.5).max(0.0));
            let animated = crate::ui::themes::paint_custom_theme_backdrop(
                ctx,
                &bg_painter,
                inner_rect,
                inner_rounding,
                custom,
                ambient_effects,
                crate::ui::themes::BackdropMode::WindowAmbient,
                time_secs,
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

    /// Unified window frame painter honoring either the active custom theme or built-in `ui_theme`.
    /// Returns `true` when animation repaints (procedural effects or animated GIF) are active.
    pub fn paint_window_outer_frame_for_config(
        ctx: &egui::Context,
        is_maximized: bool,
        config: &crate::config::AppConfig,
        time_secs: f64,
    ) -> bool {
        if let Some(custom) = config.active_custom_theme() {
            Self::paint_window_outer_frame_custom(
                ctx,
                is_maximized,
                custom,
                config.theme_ambient_effects,
                time_secs,
            )
        } else {
            Self::paint_window_outer_frame_themed(
                ctx,
                is_maximized,
                config.ui_theme,
                config.theme_ambient_effects,
                time_secs,
            );
            config.theme_ambient_effects && crate::ui::themes::ThemePalette::is_animated(config.ui_theme)
        }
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
        unicode_loaded: bool,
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
                    unicode_fonts_loaded: unicode_loaded,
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

    fn build_fonts_internal(
        include_preview_fonts: bool,
        include_unicode_fonts: bool,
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
        if include_unicode_fonts {
            for (name, bytes_opt) in [
                ("SegoeUI", cached_segoe_font_bytes()),
                ("YuGothicUI", cached_cjk_jp_font_bytes()),
                ("MicrosoftYaHei", cached_cjk_sc_font_bytes()),
                ("MalgunGothic", cached_cjk_kr_font_bytes()),
                ("NirmalaUI", cached_indic_font_bytes()),
                ("LeelawadeeUI", cached_thai_font_bytes()),
                ("SegoeUIEmoji", cached_emoji_font_bytes()),
                ("SegoeUISymbol", cached_symbol_font_bytes()),
            ] {
                if let Some(bytes) = bytes_opt {
                    fonts
                        .font_data
                        .insert(name.to_owned(), egui::FontData::from_static(bytes));
                    unicode_fallback_names.push(name);
                }
            }
        }

        let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
        proportional.insert(0, "NotoSans".to_owned());
        append_unicode_fallbacks(proportional, &unicode_fallback_names);

        let mut title_family = vec!["Ubuntu-Light".to_owned(), "NotoSans".to_owned()];
        append_unicode_fallbacks(&mut title_family, &unicode_fallback_names);
        fonts.families.insert(FontFamily::Name("TitleFont".into()), title_family);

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
                        .and_then(|p| std::fs::read(&p).ok());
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
            append_unicode_fallbacks(&mut preview_family, &unicode_fallback_names);
            fonts
                .families
                .insert(FontFamily::Name(Self::PREVIEW_FONT_NAME.into()), preview_family);
        } else {
            let mut fallback_preview = vec!["NotoSans".to_owned()];
            append_unicode_fallbacks(&mut fallback_preview, &unicode_fallback_names);
            fonts
                .families
                .insert(FontFamily::Name(Self::PREVIEW_FONT_NAME.into()), fallback_preview);
        }

        fonts
    }

    /// Minimal ASCII font setup: loads NotoSans + default fonts while skipping preview fonts
    /// (BuilderSans/Minecraft/custom) and Windows emoji/symbol system fonts.
    pub fn setup_minimal_ascii_fonts(ctx: &egui::Context) {
        let fonts = Self::build_fonts_internal(false, false, None);
        Self::set_context_fonts(ctx, fonts, false, false);
    }

    /// Lightweight lazy boot font setup: defers preview fonts and memory-mapped Windows
    /// emoji/symbol fonts until the Fonts preview sub-tab or non-ASCII text requires them.
    pub fn setup_fonts_lazy_boot(ctx: &egui::Context, _config: &crate::config::AppConfig) {
        Self::setup_minimal_ascii_fonts(ctx);
    }

    /// Lazily maps and attaches Windows script/Unicode fallback fonts whenever the active
    /// display language requires non-ASCII glyphs (0 KB private RAM via read-only file mapping).
    pub fn ensure_fonts_for_language(ctx: &egui::Context, lang: crate::ui::i18n::AppLanguage) {
        if lang.needs_unicode_fonts() {
            Self::ensure_unicode_fonts_if_needed(ctx, lang.native_name());
        }
    }

    /// Lazily maps and attaches Windows emoji/symbol fallback fonts to `ctx` on first non-ASCII
    /// text, preserving any already-loaded preview font configuration.
    pub fn ensure_unicode_fonts_if_needed(ctx: &egui::Context, text: &str) {
        if text.is_ascii() {
            return;
        }
        let state = Self::context_font_state(ctx);
        if state.unicode_fonts_loaded {
            return;
        }
        let saved_cfg = if state.preview_fonts_loaded {
            ctx.data(|d| {
                d.get_temp::<PreviewFontSnapshot>(egui::Id::new(CONTEXT_PREVIEW_FONT_ID))
            })
            .map(|snap| snap.to_minimal_config())
        } else {
            None
        };
        let fonts = Self::build_fonts_internal(
            state.preview_fonts_loaded,
            true,
            saved_cfg.as_ref(),
        );
        Self::set_context_fonts(ctx, fonts, state.preview_fonts_loaded, true);
    }

    /// Lazily loads preview fonts (`BuilderSans`, `Minecraft`, or custom font theme) on `ctx`
    /// while preserving whether Unicode fallback fonts have already been attached.
    pub fn ensure_preview_fonts_loaded(ctx: &egui::Context, config: &crate::config::AppConfig) {
        let state = Self::context_font_state(ctx);
        if state.preview_fonts_loaded {
            return;
        }
        let snap = PreviewFontSnapshot::from_config(config);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(CONTEXT_PREVIEW_FONT_ID), snap);
        });
        let fonts = Self::build_fonts_internal(true, state.unicode_fonts_loaded, Some(config));
        Self::set_context_fonts(ctx, fonts, true, state.unicode_fonts_loaded);
    }

    #[allow(dead_code)]
    pub fn setup_fonts(ctx: &egui::Context) {
        let fonts = Self::build_fonts_internal(true, true, None);
        Self::set_context_fonts(ctx, fonts, true, true);
    }

    /// Single-pass font setup including the configured preview font theme (avoids double Frame 1 font rebuild).
    #[allow(dead_code)]
    pub fn setup_fonts_for_config(ctx: &egui::Context, config: &crate::config::AppConfig) {
        let snap = PreviewFontSnapshot::from_config(config);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(CONTEXT_PREVIEW_FONT_ID), snap);
        });
        let fonts = Self::build_fonts_internal(true, true, Some(config));
        Self::set_context_fonts(ctx, fonts, true, true);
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
        let fonts = Self::build_fonts_internal(true, state.unicode_fonts_loaded, Some(config));
        Self::set_context_fonts(ctx, fonts, true, state.unicode_fonts_loaded);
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

        // Rounded corners for modern aesthetics
        visuals.widgets.noninteractive.rounding = Rounding::same(6.0);
        visuals.widgets.inactive.rounding = Rounding::same(6.0);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);
        visuals.widgets.active.rounding = Rounding::same(6.0);

        // Group cards, separators, and muted labels harmonize with the active theme
        visuals.widgets.noninteractive.bg_fill = p.card_bg;
        visuals.widgets.noninteractive.weak_bg_fill = p.card_bg;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.card_border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_muted);

        // Refined button and interactive widget styling
        visuals.widgets.inactive.bg_fill = p.button_fill;
        visuals.widgets.inactive.weak_bg_fill = p.button_fill;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.button_stroke);

        visuals.widgets.hovered.bg_fill = p.button_hover_fill;
        visuals.widgets.hovered.weak_bg_fill = p.button_hover_fill;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.button_hover_stroke);

        visuals.widgets.active.bg_fill = p.button_active_fill;
        visuals.widgets.active.weak_bg_fill = p.button_active_fill;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.button_active_stroke);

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
            let base = egui::style::Spacing::default();
            if compact_density {
                let mut compact = base.clone();
                compact.item_spacing = egui::vec2(
                    (base.item_spacing.x * 0.70).clamp(4.0, base.item_spacing.x),
                    (base.item_spacing.y * 0.50)
                        .max(1.0)
                        .min((base.item_spacing.y - 0.5).max(1.0)),
                );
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
}

