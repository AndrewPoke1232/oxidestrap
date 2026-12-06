//! Roblox Studio Monitor-Hz Hardware-Paced Click-Through Cursor Overlay (Experimental)
//!
//! Renders the selected Roblox cursor sprite inside a dedicated Win32 layered
//! click-through topmost window synchronized directly to the monitor's DWM VBlank
//! (`dwmapi.dll!DwmFlush`) and `GetCursorPos` while Roblox Studio is active.
//! Regular Roblox Player already handles hardware cursor pacing natively, so this
//! overlay runs strictly for Roblox Studio (`--watch <pid> --studio`).
//!
//! Safety & UX invariants:
//! - 100% external Win32 layered window (`WS_EX_LAYERED | WS_EX_TRANSPARENT |
//!   WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`).
//! - Zero DLL injection, zero Studio memory access, zero DirectX/Qt hooks.
//! - Only displays when Studio hides the OS hardware cursor (e.g., inside Play-Solo
//!   or Run 3D viewports via `ShowCursor(FALSE)`, `SetCursor(NULL)`, or `Qt::BlankCursor`),
//!   so Studio's Ribbon, Explorer, Properties, Script Editor, and Edit mode never show
//!   double cursors.
//! - Automatically hides when Studio is unfocused/minimized, cursor is outside the
//!   client rect, right mouse button is held (camera orbit), `ClipCursor` locks the
//!   pointer, or center-lock detects First-Person / Shift-Lock.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::config::AppConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ScreenRect {
    pub fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    pub fn contains_point(self, x: i32, y: i32) -> bool {
        self.width() > 0
            && self.height() > 0
            && x >= self.left
            && x < self.right
            && y >= self.top
            && y < self.bottom
    }

    pub fn center(self) -> (i32, i32) {
        (
            self.left.saturating_add(self.width() / 2),
            self.top.saturating_add(self.height() / 2),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorFrameSample {
    pub target_is_foreground: bool,
    pub target_is_minimized: bool,
    /// True only when Studio has hidden the OS hardware cursor (e.g. Play-Solo 3D viewport).
    /// When false (Ribbon, Explorer, Script Editor, Edit mode), the overlay stays hidden to avoid double cursors.
    pub os_cursor_hidden: bool,
    pub client_rect: ScreenRect,
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub rbutton_down: bool,
    pub clip_rect: Option<ScreenRect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorOverlayVisibility {
    ShowAt { win_x: i32, win_y: i32 },
    Hide,
}

/// Tracks Roblox First-Person / Shift-Lock center-warp behavior across frames
/// using only read-only OS cursor coordinates and optional `ClipCursor` bounds.
#[derive(Debug, Clone, Default)]
pub struct CursorLockDetector {
    consecutive_center_frames: u8,
    consecutive_free_frames: u8,
    saw_near_center_recently: u8,
    center_locked: bool,
}

impl CursorLockDetector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.consecutive_center_frames = 0;
        self.consecutive_free_frames = 0;
        self.saw_near_center_recently = 0;
        self.center_locked = false;
    }

    /// Evaluates whether the Monitor-Hz cursor overlay should be shown at `(win_x, win_y)`
    /// or hidden for the current frame.
    pub fn evaluate(
        &mut self,
        sample: CursorFrameSample,
        hotspot_px_x: i32,
        hotspot_px_y: i32,
    ) -> CursorOverlayVisibility {
        if !sample.target_is_foreground || sample.target_is_minimized || !sample.os_cursor_hidden {
            self.reset();
            return CursorOverlayVisibility::Hide;
        }

        if sample.rbutton_down {
            self.consecutive_free_frames = 0;
            return CursorOverlayVisibility::Hide;
        }

        if !sample.client_rect.contains_point(sample.cursor_x, sample.cursor_y) {
            self.reset();
            return CursorOverlayVisibility::Hide;
        }

        if let Some(clip) = sample.clip_rect {
            if clip.width() > 0 && clip.height() > 0 && clip.width() <= 24 && clip.height() <= 24 {
                self.center_locked = true;
                self.consecutive_free_frames = 0;
                return CursorOverlayVisibility::Hide;
            }
        }

        let (cx, cy) = sample.client_rect.center();
        let dx = (sample.cursor_x - cx).abs();
        let dy = (sample.cursor_y - cy).abs();
        let at_exact_center = dx <= 2 && dy <= 2;
        let outside_unlock_radius = dx > 12 || dy > 12;

        if at_exact_center {
            self.consecutive_center_frames = self.consecutive_center_frames.saturating_add(1);
            self.consecutive_free_frames = 0;
            // Detect either stationary pin at exact center (>= 4 frames) or repeated snap-back
            // after small camera deltas (First-Person / Shift-Lock warp loop).
            if self.consecutive_center_frames >= 4 || self.saw_near_center_recently > 0 {
                self.center_locked = true;
            }
            self.saw_near_center_recently = 3;
        } else {
            self.consecutive_center_frames = 0;
            if self.saw_near_center_recently > 0 {
                if dx <= 48 && dy <= 48 {
                    self.saw_near_center_recently -= 1;
                } else {
                    self.saw_near_center_recently = 0;
                }
            }
            if outside_unlock_radius {
                self.consecutive_free_frames = self.consecutive_free_frames.saturating_add(1);
                if self.consecutive_free_frames >= 2 {
                    self.center_locked = false;
                }
            } else {
                self.consecutive_free_frames = 0;
            }
        }

        if self.center_locked {
            return CursorOverlayVisibility::Hide;
        }

        CursorOverlayVisibility::ShowAt {
            win_x: sample.cursor_x - hotspot_px_x,
            win_y: sample.cursor_y - hotspot_px_y,
        }
    }
}

/// Converts straight-alpha RGBA8 pixels into premultiplied BGRA8 pixels required by
/// Win32 `UpdateLayeredWindow` (`AC_SRC_ALPHA`).
pub fn rgba_to_premultiplied_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut bgra = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        let a = px[3] as u32;
        let r = ((px[0] as u32 * a) + 127) / 255;
        let g = ((px[1] as u32 * a) + 127) / 255;
        let b = ((px[2] as u32 * a) + 127) / 255;
        bgra.push(b as u8);
        bgra.push(g as u8);
        bgra.push(r as u8);
        bgra.push(px[3]);
    }
    bgra
}

struct PreparedCursorSprite {
    width: u32,
    height: u32,
    hotspot_x: i32,
    hotspot_y: i32,
    bgra: Vec<u8>,
}

fn prepare_cursor_sprite(config: &AppConfig) -> Option<PreparedCursorSprite> {
    let (raw_w, raw_h, raw_rgba, _) =
        crate::mods::asset_manager::AssetModManager::load_cursor_preview_rgba(config).ok()?;
    if raw_w == 0 || raw_h == 0 || raw_rgba.len() < (raw_w as usize * raw_h as usize * 4) {
        return None;
    }

    // Clamp overly huge custom PNGs to max 128x128 so the overlay never obscures gameplay.
    let (w, h, rgba) = if raw_w > 128 || raw_h > 128 {
        let img = image::RgbaImage::from_raw(raw_w, raw_h, raw_rgba)?;
        let resized = image::imageops::resize(
            &img,
            raw_w.min(128),
            raw_h.min(128),
            image::imageops::FilterType::Lanczos3,
        );
        let rw = resized.width();
        let rh = resized.height();
        (rw, rh, resized.into_raw())
    } else {
        (raw_w, raw_h, raw_rgba)
    };

    let hotspot_norm = crate::mods::asset_manager::AssetModManager::detect_cursor_hotspot_norm(
        w,
        h,
        &rgba,
        &config.cursor_theme,
    );
    let hotspot_x = ((w as f32) * hotspot_norm[0]).round() as i32;
    let hotspot_y = ((h as f32) * hotspot_norm[1]).round() as i32;
    let bgra = rgba_to_premultiplied_bgra(&rgba);

    Some(PreparedCursorSprite {
        width: w,
        height: h,
        hotspot_x,
        hotspot_y,
        bgra,
    })
}

/// Active background thread handle for the Monitor-Hz cursor overlay.
/// Dropping the handle signals immediate shutdown and joins the thread cleanly.
pub struct CursorOverlayHandle {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl CursorOverlayHandle {
    /// Starts the Monitor-Hz cursor overlay for a Roblox Studio PID if supported and not in test mode.
    pub fn start(target_pid: u32, config: &AppConfig) -> Option<Self> {
        if target_pid == 0
            || cfg!(test)
            || crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return None;
        }
        #[cfg(not(windows))]
        {
            let _ = config;
            return None;
        }
        #[cfg(windows)]
        {
            let sprite = prepare_cursor_sprite(config)?;
            let stop = Arc::new(AtomicBool::new(false));
            let stop_clone = Arc::clone(&stop);
            let worker = std::thread::Builder::new()
                .name("oxidestrap-cursor-overlay".to_string())
                .spawn(move || {
                    win32_overlay::run_overlay_loop(target_pid, sprite, stop_clone);
                })
                .ok()?;
            Some(Self {
                stop,
                worker: Some(worker),
            })
        }
    }
}

impl Drop for CursorOverlayHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(windows)]
mod win32_overlay {
    use super::*;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        FreeLibrary, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
        GetBitmapBits, GetObjectW, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetCursorInfo, GetCursorPos, GetForegroundWindow, GetIconInfo, GetWindowThreadProcessId,
        IsIconic, PeekMessageW, RegisterClassW, SetWindowPos, ShowWindow, TranslateMessage,
        UpdateLayeredWindow, CURSORINFO, CURSOR_SHOWING, HCURSOR, HTTRANSPARENT, HWND_TOPMOST,
        ICONINFO, MA_NOACTIVATE, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WM_MOUSEACTIVATE, WM_NCHITTEST, WNDCLASSW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        WS_POPUP,
    };

    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(vKey: i32) -> i16;
        fn GetClipCursor(lpRect: *mut RECT) -> i32;
    }

    const VK_RBUTTON: i32 = 0x02;
    const OVERLAY_CLASS_NAME: &str = "OxideStrapMonitorHzCursorWnd";

    /// Caches `HCURSOR` transparency checks and Studio foreground PID lookups so steady-state
    /// frames perform zero GDI allocations or ToolHelp process snapshots.
    struct StudioCursorProbeCache {
        last_fg_pid: u32,
        last_fg_is_studio: bool,
        last_hcursor: isize,
        last_hcursor_blank: bool,
    }

    impl StudioCursorProbeCache {
        fn new() -> Self {
            Self {
                last_fg_pid: 0,
                last_fg_is_studio: false,
                last_hcursor: 0,
                last_hcursor_blank: false,
            }
        }

        fn is_target_or_studio_pid(&mut self, target_pid: u32, fg_pid: u32) -> bool {
            if fg_pid == 0 {
                return false;
            }
            if fg_pid == target_pid {
                return true;
            }
            if fg_pid != self.last_fg_pid {
                self.last_fg_pid = fg_pid;
                self.last_fg_is_studio =
                    crate::launcher::process::find_roblox_studio_pids().contains(&fg_pid);
            }
            self.last_fg_is_studio
        }

        unsafe fn is_os_cursor_hidden(&mut self) -> bool {
            let mut ci: CURSORINFO = std::mem::zeroed();
            ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
            if GetCursorInfo(&mut ci) == 0 {
                return false;
            }
            if (ci.flags & CURSOR_SHOWING) == 0 || ci.hCursor.is_null() {
                return true;
            }
            let h_val = ci.hCursor as isize;
            if h_val != self.last_hcursor {
                self.last_hcursor = h_val;
                self.last_hcursor_blank = inspect_hcursor_is_blank(ci.hCursor);
            }
            self.last_hcursor_blank
        }
    }

    /// Detects transparent/blank `HCURSOR` handles (such as Qt6 `Qt::BlankCursor` on Windows)
    /// while freeing all temporary GDI bitmaps immediately.
    unsafe fn inspect_hcursor_is_blank(hcursor: HCURSOR) -> bool {
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hcursor, &mut ii) == 0 {
            return false;
        }
        let mut is_blank = false;
        if !ii.hbmMask.is_null() {
            let mut bm: BITMAP = std::mem::zeroed();
            if GetObjectW(
                ii.hbmMask as _,
                std::mem::size_of::<BITMAP>() as i32,
                &mut bm as *mut BITMAP as *mut core::ffi::c_void,
            ) != 0
                && bm.bmWidthBytes > 0
                && bm.bmHeight > 0
            {
                let total_bytes = (bm.bmWidthBytes as usize).saturating_mul(bm.bmHeight as usize);
                if total_bytes > 0 && total_bytes <= 65_536 {
                    let mut mask_bits = vec![0u8; total_bytes];
                    let got = GetBitmapBits(
                        ii.hbmMask,
                        total_bytes as i32,
                        mask_bits.as_mut_ptr() as *mut core::ffi::c_void,
                    );
                    if got as usize == total_bytes {
                        if ii.hbmColor.is_null() {
                            // Monochrome cursor: top half is AND mask (all 0xFF = preserve screen),
                            // bottom half is XOR mask (all 0x00 = draw nothing).
                            let half = total_bytes / 2;
                            if half > 0
                                && mask_bits[..half].iter().all(|&b| b == 0xFF)
                                && mask_bits[half..].iter().all(|&b| b == 0x00)
                            {
                                is_blank = true;
                            }
                        } else if mask_bits.iter().all(|&b| b == 0xFF) {
                            // Color cursor with all-transparent AND mask: verify color bitmap has zero alpha/color.
                            let mut cbm: BITMAP = std::mem::zeroed();
                            if GetObjectW(
                                ii.hbmColor as _,
                                std::mem::size_of::<BITMAP>() as i32,
                                &mut cbm as *mut BITMAP as *mut core::ffi::c_void,
                            ) != 0
                                && cbm.bmWidthBytes > 0
                                && cbm.bmHeight > 0
                            {
                                let c_bytes = (cbm.bmWidthBytes as usize)
                                    .saturating_mul(cbm.bmHeight as usize);
                                if c_bytes > 0 && c_bytes <= 262_144 {
                                    let mut color_bits = vec![0u8; c_bytes];
                                    let cgot = GetBitmapBits(
                                        ii.hbmColor,
                                        c_bytes as i32,
                                        color_bits.as_mut_ptr() as *mut core::ffi::c_void,
                                    );
                                    if cgot as usize == c_bytes
                                        && color_bits.iter().all(|&b| b == 0)
                                    {
                                        is_blank = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask as _);
        }
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor as _);
        }
        is_blank
    }

    type DwmFlushFn = unsafe extern "system" fn() -> i32;

    struct DwmPacer {
        hmod: windows_sys::Win32::Foundation::HMODULE,
        dwm_flush: Option<DwmFlushFn>,
    }

    impl DwmPacer {
        fn load() -> Self {
            unsafe {
                let dll_w: Vec<u16> = "dwmapi.dll\0".encode_utf16().collect();
                let hmod = LoadLibraryW(dll_w.as_ptr());
                if hmod.is_null() {
                    return Self {
                        hmod: std::ptr::null_mut(),
                        dwm_flush: None,
                    };
                }
                let proc = GetProcAddress(hmod, b"DwmFlush\0".as_ptr());
                let dwm_flush = proc.map(|p| std::mem::transmute::<_, DwmFlushFn>(p));
                Self { hmod, dwm_flush }
            }
        }

        fn wait_vblank(&self) {
            if let Some(flush) = self.dwm_flush {
                let hr = unsafe { flush() };
                if hr == 0 {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    impl Drop for DwmPacer {
        fn drop(&mut self) {
            if !self.hmod.is_null() {
                unsafe {
                    FreeLibrary(self.hmod);
                }
            }
        }
    }

    unsafe extern "system" fn cursor_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn sample_frame(
        target_pid: u32,
        probe_cache: &mut StudioCursorProbeCache,
    ) -> CursorFrameSample {
        let fg = GetForegroundWindow();
        let mut fg_pid: u32 = 0;
        if !fg.is_null() {
            GetWindowThreadProcessId(fg, &mut fg_pid);
        }
        let target_is_foreground =
            !fg.is_null() && probe_cache.is_target_or_studio_pid(target_pid, fg_pid);
        let target_is_minimized = if !fg.is_null() { IsIconic(fg) != 0 } else { true };
        let os_cursor_hidden = if target_is_foreground && !target_is_minimized {
            probe_cache.is_os_cursor_hidden()
        } else {
            false
        };

        let mut client_rect = ScreenRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if target_is_foreground && !target_is_minimized {
            let mut rc: RECT = std::mem::zeroed();
            if GetClientRect(fg, &mut rc) != 0 {
                let mut tl = POINT {
                    x: rc.left,
                    y: rc.top,
                };
                let mut br = POINT {
                    x: rc.right,
                    y: rc.bottom,
                };
                if ClientToScreen(fg, &mut tl) != 0 && ClientToScreen(fg, &mut br) != 0 {
                    client_rect = ScreenRect {
                        left: tl.x,
                        top: tl.y,
                        right: br.x,
                        bottom: br.y,
                    };
                }
            }
        }

        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);
        let rbutton_down = (GetAsyncKeyState(VK_RBUTTON) as u16 & 0x8000) != 0;

        let mut clip_rc: RECT = std::mem::zeroed();
        let clip_rect = if GetClipCursor(&mut clip_rc) != 0 {
            Some(ScreenRect {
                left: clip_rc.left,
                top: clip_rc.top,
                right: clip_rc.right,
                bottom: clip_rc.bottom,
            })
        } else {
            None
        };

        CursorFrameSample {
            target_is_foreground,
            target_is_minimized,
            os_cursor_hidden,
            client_rect,
            cursor_x: pt.x,
            cursor_y: pt.y,
            rbutton_down,
            clip_rect,
        }
    }

    pub(super) fn run_overlay_loop(
        target_pid: u32,
        sprite: PreparedCursorSprite,
        stop: Arc<AtomicBool>,
    ) {
        unsafe {
            let class_w: Vec<u16> = format!("{}\0", OVERLAY_CLASS_NAME).encode_utf16().collect();
            let title_w: Vec<u16> = "OxideStrap Monitor-Hz Cursor\0".encode_utf16().collect();
            let hinstance = GetModuleHandleW(std::ptr::null());

            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(cursor_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_w.as_ptr(),
            };
            let _ = RegisterClassW(&wc);

            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW;

            let w = sprite.width as i32;
            let h = sprite.height as i32;
            let hwnd = CreateWindowExW(
                ex_style,
                class_w.as_ptr(),
                title_w.as_ptr(),
                WS_POPUP,
                0,
                0,
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }

            let mem_dc = CreateCompatibleDC(std::ptr::null_mut());
            if mem_dc.is_null() {
                DestroyWindow(hwnd);
                return;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: (w * h * 4) as u32,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed()],
            };

            let mut dib_bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let hbmp = CreateDIBSection(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut dib_bits,
                std::ptr::null_mut(),
                0,
            );
            if hbmp.is_null() || dib_bits.is_null() {
                DeleteDC(mem_dc);
                DestroyWindow(hwnd);
                return;
            }

            let old_bmp = SelectObject(mem_dc, hbmp as _);
            let dst_slice = std::slice::from_raw_parts_mut(dib_bits as *mut u8, sprite.bgra.len());
            dst_slice.copy_from_slice(&sprite.bgra);

            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let sz = SIZE { cx: w, cy: h };

            let pacer = DwmPacer::load();
            let mut probe_cache = StudioCursorProbeCache::new();
            let mut detector = CursorLockDetector::new();
            let mut currently_visible = false;
            let mut bitmap_uploaded = false;
            let mut last_pos: Option<(i32, i32)> = None;
            let mut topmost_tick: u32 = 0;

            while !stop.load(Ordering::Relaxed) {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                let sample = sample_frame(target_pid, &mut probe_cache);
                match detector.evaluate(sample, sprite.hotspot_x, sprite.hotspot_y) {
                    CursorOverlayVisibility::ShowAt { win_x, win_y } => {
                        let pt_dst = POINT { x: win_x, y: win_y };
                        if !bitmap_uploaded {
                            let _ = UpdateLayeredWindow(
                                hwnd,
                                std::ptr::null_mut(),
                                &pt_dst,
                                &sz,
                                mem_dc,
                                &pt_src,
                                0,
                                &blend,
                                ULW_ALPHA,
                            );
                            bitmap_uploaded = true;
                        }
                        if !currently_visible {
                            SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                win_x,
                                win_y,
                                w,
                                h,
                                SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                            currently_visible = true;
                            last_pos = Some((win_x, win_y));
                            topmost_tick = 0;
                        } else if last_pos != Some((win_x, win_y)) {
                            // Zero-copy DWM move without re-uploading pixel surface
                            let _ = UpdateLayeredWindow(
                                hwnd,
                                std::ptr::null_mut(),
                                &pt_dst,
                                std::ptr::null(),
                                std::ptr::null_mut(),
                                std::ptr::null(),
                                0,
                                std::ptr::null(),
                                0,
                            );
                            last_pos = Some((win_x, win_y));
                        }
                        topmost_tick = topmost_tick.wrapping_add(1);
                        if topmost_tick % 120 == 0 {
                            SetWindowPos(
                                hwnd,
                                HWND_TOPMOST,
                                0,
                                0,
                                0,
                                0,
                                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                            );
                        }
                    }
                    CursorOverlayVisibility::Hide => {
                        if currently_visible {
                            ShowWindow(hwnd, SW_HIDE);
                            currently_visible = false;
                            last_pos = None;
                        }
                    }
                }

                pacer.wait_vblank();
            }

            ShowWindow(hwnd, SW_HIDE);
            SelectObject(mem_dc, old_bmp);
            DeleteObject(hbmp as _);
            DeleteDC(mem_dc);
            DestroyWindow(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_window() -> ScreenRect {
        ScreenRect {
            left: 100,
            top: 50,
            right: 1380,
            bottom: 770,
        }
    }

    #[test]
    fn test_overlay_visibility_hides_when_studio_os_cursor_visible_and_shows_when_hidden() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();

        // Studio Ribbon / Explorer / Script Editor (OS hardware cursor visible) -> Hide (no double cursor!)
        assert_eq!(
            det.evaluate(
                CursorFrameSample {
                    target_is_foreground: true,
                    target_is_minimized: false,
                    os_cursor_hidden: false,
                    client_rect: rc,
                    cursor_x: 300,
                    cursor_y: 200,
                    rbutton_down: false,
                    clip_rect: None,
                },
                32,
                32,
            ),
            CursorOverlayVisibility::Hide
        );

        // Inside Studio Play-Solo / hidden-OS-cursor 3D viewport -> Show smoothly at Monitor Hz
        let vis = det.evaluate(
            CursorFrameSample {
                target_is_foreground: true,
                target_is_minimized: false,
                os_cursor_hidden: true,
                client_rect: rc,
                cursor_x: 300,
                cursor_y: 200,
                rbutton_down: false,
                clip_rect: None,
            },
            32,
            32,
        );
        assert_eq!(
            vis,
            CursorOverlayVisibility::ShowAt {
                win_x: 268,
                win_y: 168
            }
        );

        // Right mouse button held (camera orbit) -> Hide immediately
        assert_eq!(
            det.evaluate(
                CursorFrameSample {
                    target_is_foreground: true,
                    target_is_minimized: false,
                    os_cursor_hidden: true,
                    client_rect: rc,
                    cursor_x: 300,
                    cursor_y: 200,
                    rbutton_down: true,
                    clip_rect: None,
                },
                32,
                32,
            ),
            CursorOverlayVisibility::Hide
        );

        // Unfocused -> Hide
        assert_eq!(
            det.evaluate(
                CursorFrameSample {
                    target_is_foreground: false,
                    target_is_minimized: false,
                    os_cursor_hidden: true,
                    client_rect: rc,
                    cursor_x: 300,
                    cursor_y: 200,
                    rbutton_down: false,
                    clip_rect: None,
                },
                32,
                32,
            ),
            CursorOverlayVisibility::Hide
        );

        // Minimized -> Hide
        assert_eq!(
            det.evaluate(
                CursorFrameSample {
                    target_is_foreground: true,
                    target_is_minimized: true,
                    os_cursor_hidden: true,
                    client_rect: rc,
                    cursor_x: 300,
                    cursor_y: 200,
                    rbutton_down: false,
                    clip_rect: None,
                },
                32,
                32,
            ),
            CursorOverlayVisibility::Hide
        );

        // Outside client rect -> Hide
        assert_eq!(
            det.evaluate(
                CursorFrameSample {
                    target_is_foreground: true,
                    target_is_minimized: false,
                    os_cursor_hidden: true,
                    client_rect: rc,
                    cursor_x: 50,
                    cursor_y: 20,
                    rbutton_down: false,
                    clip_rect: None,
                },
                32,
                32,
            ),
            CursorOverlayVisibility::Hide
        );
    }

    #[test]
    fn test_overlay_detects_shift_lock_first_person_center_warp_and_recovers() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();
        let (cx, cy) = rc.center();

        // Tight ClipCursor -> Hide immediately
        assert_eq!(
            det.evaluate(
                CursorFrameSample {
                    target_is_foreground: true,
                    target_is_minimized: false,
                    os_cursor_hidden: true,
                    client_rect: rc,
                    cursor_x: cx,
                    cursor_y: cy,
                    rbutton_down: false,
                    clip_rect: Some(ScreenRect {
                        left: cx - 1,
                        top: cy - 1,
                        right: cx + 1,
                        bottom: cy + 1,
                    }),
                },
                32,
                32,
            ),
            CursorOverlayVisibility::Hide
        );

        // Fresh detector: simulate Shift-Lock center warp (center -> small delta -> snapped back to center)
        det.reset();
        let _ = det.evaluate(
            CursorFrameSample {
                target_is_foreground: true,
                target_is_minimized: false,
                os_cursor_hidden: true,
                client_rect: rc,
                cursor_x: cx,
                cursor_y: cy,
                rbutton_down: false,
                clip_rect: None,
            },
            32,
            32,
        );
        let _ = det.evaluate(
            CursorFrameSample {
                target_is_foreground: true,
                target_is_minimized: false,
                os_cursor_hidden: true,
                client_rect: rc,
                cursor_x: cx + 10,
                cursor_y: cy + 4,
                rbutton_down: false,
                clip_rect: None,
            },
            32,
            32,
        );
        // Snapped back to center -> detected as center-locked!
        assert_eq!(
            det.evaluate(
                CursorFrameSample {
                    target_is_foreground: true,
                    target_is_minimized: false,
                    os_cursor_hidden: true,
                    client_rect: rc,
                    cursor_x: cx,
                    cursor_y: cy,
                    rbutton_down: false,
                    clip_rect: None,
                },
                32,
                32,
            ),
            CursorOverlayVisibility::Hide
        );

        // Exiting Shift-Lock: cursor moves freely away from center for 2 consecutive frames
        let _ = det.evaluate(
            CursorFrameSample {
                target_is_foreground: true,
                target_is_minimized: false,
                os_cursor_hidden: true,
                client_rect: rc,
                cursor_x: cx + 60,
                cursor_y: cy + 40,
                rbutton_down: false,
                clip_rect: None,
            },
            32,
            32,
        );
        let resumed = det.evaluate(
            CursorFrameSample {
                target_is_foreground: true,
                target_is_minimized: false,
                os_cursor_hidden: true,
                client_rect: rc,
                cursor_x: cx + 80,
                cursor_y: cy + 50,
                rbutton_down: false,
                clip_rect: None,
            },
            32,
            32,
        );
        assert_eq!(
            resumed,
            CursorOverlayVisibility::ShowAt {
                win_x: cx + 80 - 32,
                win_y: cy + 50 - 32
            }
        );
    }

    #[test]
    fn test_rgba_to_premultiplied_bgra_math() {
        let rgba = [
            255, 0, 0, 255, // opaque red -> B=0, G=0, R=255, A=255
            0, 200, 100, 128, // ~50% alpha -> premultiplied
            255, 255, 255, 0, // fully transparent -> all zero
        ];
        let bgra = rgba_to_premultiplied_bgra(&rgba);
        assert_eq!(&bgra[0..4], &[0, 0, 255, 255]);
        assert_eq!(bgra[4], 50); // (100 * 128 + 127) / 255 = 50
        assert_eq!(bgra[5], 100); // (200 * 128 + 127) / 255 = 100
        assert_eq!(bgra[6], 0);
        assert_eq!(bgra[7], 128);
        assert_eq!(&bgra[8..12], &[0, 0, 0, 0]);
    }
}
