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
//!   client rect, `ClipCursor` locks the pointer to center, or center-lock detects
//!   First-Person / Shift-Lock.
//! - During Right-Click camera orbit (`LockCurrentPosition`) in Play-Solo, keeps
//!   the cursor visible and cleanly pinned at the right-click anchor (zero 25-FPS
//!   rubberband jitter), switches to Monitor-Hz free tracking if a script allows
//!   free right-click dragging, and stays hidden during Studio Edit-Mode orbiting.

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
    /// True when the Roblox/Studio window is unfocused, not minimized, and is the top visible
    /// non-overlay window physically under the mouse cursor (so hovering an unfocused Roblox
    /// window keeps the animated cursor visible instead of leaving an invisible blank cursor).
    pub target_is_hovered: bool,
    pub target_is_minimized: bool,
    /// True only when Roblox/Studio has hidden the OS hardware cursor (e.g. gameplay 3D viewport).
    /// When false (Ribbon, Explorer, Script Editor, Edit mode), the overlay stays hidden to avoid double cursors.
    pub os_cursor_hidden: bool,
    /// True specifically when the OS cursor is hidden via `ShowCursor(FALSE)` or `SetCursor(NULL)`
    /// (as used during Shift-Lock / First-Person), vs false when `CURSOR_SHOWING` is set with a
    /// blank custom `HCURSOR` (normal gameplay with blanked `ArrowCursor.png`).
    pub os_cursor_suppressed: bool,
    pub client_rect: ScreenRect,
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub rbutton_down: bool,
    pub clip_rect: Option<ScreenRect>,
    /// Monotonic millisecond timestamp (`GetTickCount64()` on Windows) for refresh-rate-independent
    /// debounce and right-click grace timers (identical behavior across 60 Hz, 179 Hz, and 360 Hz).
    pub now_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorOverlayVisibility {
    ShowAt { win_x: i32, win_y: i32 },
    Hide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RButtonMode {
    Released,
    /// Right-click began while overlay was hidden (e.g. Studio Edit-Mode camera orbit or Shift-Lock):
    /// keep overlay hidden until right-click is released so no phantom cursor appears.
    SuppressWhileHeld,
    /// Right-click began while overlay was visible: pin cleanly at the exact right-click anchor
    /// (`clip.center()` or pre-whip `last_visible_pos`) during `LockCurrentPosition`, only
    /// transitioning to `FreeDrag` if no lock/warp occurs for >= 180 ms of sustained free drag.
    Anchored {
        anchor_x: i32,
        anchor_y: i32,
        max_away_dist: i32,
        away_since_ms: Option<u64>,
        locked_confirmed: bool,
    },
    /// Right-click is held in a custom free-cursor drag mode (`MouseBehavior.Default`).
    FreeDrag,
}

impl Default for RButtonMode {
    fn default() -> Self {
        Self::Released
    }
}

/// Tracks Roblox First-Person / Shift-Lock center-warp behavior and Right-Click
/// `LockCurrentPosition` vs free-drag behavior across frames using only read-only
/// OS cursor coordinates and optional `ClipCursor` bounds.
#[derive(Debug, Clone, Default)]
pub struct CursorLockDetector {
    consecutive_center_frames: u8,
    consecutive_free_frames: u8,
    saw_near_center_recently: u8,
    center_locked: bool,
    locked_by_tight_clip: bool,
    prev_os_cursor_suppressed: bool,
    prev_clip_rect: Option<ScreenRect>,
    unlocked_at_center_pos: Option<(i32, i32)>,
    last_frame_visible: bool,
    last_visible_pos: Option<(i32, i32)>,
    os_cursor_visible_since_ms: Option<u64>,
    rmb_release_grace_until_ms: Option<u64>,
    rmb_release_anchor: Option<(i32, i32)>,
    rbutton_mode: RButtonMode,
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
        self.locked_by_tight_clip = false;
        self.prev_os_cursor_suppressed = false;
        self.prev_clip_rect = None;
        self.unlocked_at_center_pos = None;
        self.last_frame_visible = false;
        self.last_visible_pos = None;
        self.os_cursor_visible_since_ms = None;
        self.rmb_release_grace_until_ms = None;
        self.rmb_release_anchor = None;
        self.rbutton_mode = RButtonMode::Released;
    }

    /// Evaluates whether the Monitor-Hz / animated cursor overlay should be shown at `(win_x, win_y)`
    /// or hidden for the current frame.
    pub fn evaluate(
        &mut self,
        sample: CursorFrameSample,
        hotspot_px_x: i32,
        hotspot_px_y: i32,
    ) -> CursorOverlayVisibility {
        if !(sample.target_is_foreground || sample.target_is_hovered) || sample.target_is_minimized {
            self.reset();
            return CursorOverlayVisibility::Hide;
        }

        let in_rmb_grace = self
            .rmb_release_grace_until_ms
            .map_or(false, |until| sample.now_ms <= until);

        if !sample.os_cursor_hidden {
            // Debounce brief Win32 GetCursorInfo/ShowCursor transition glitches (e.g. RMB lock/unlock)
            // using wall-clock milliseconds so 179/240/360 Hz displays don't expire before 1 Roblox frame.
            let in_client = sample.client_rect.contains_point(sample.cursor_x, sample.cursor_y);
            let is_anchored_or_rmb = sample.rbutton_down
                || in_rmb_grace
                || matches!(self.rbutton_mode, RButtonMode::Anchored { .. });
            if self.last_frame_visible && (in_client || is_anchored_or_rmb) {
                let since = *self.os_cursor_visible_since_ms.get_or_insert(sample.now_ms);
                let grace_ms = if is_anchored_or_rmb { 45 } else { 18 };
                if sample.now_ms.saturating_sub(since) < grace_ms {
                    if let Some((px, py)) = self.last_visible_pos {
                        return CursorOverlayVisibility::ShowAt {
                            win_x: px - hotspot_px_x,
                            win_y: py - hotspot_px_y,
                        };
                    }
                }
            }
            self.reset();
            return CursorOverlayVisibility::Hide;
        }
        self.os_cursor_visible_since_ms = None;

        let prev_suppressed = self.prev_os_cursor_suppressed;
        self.prev_os_cursor_suppressed = sample.os_cursor_suppressed;
        let prev_clip = self.prev_clip_rect;
        self.prev_clip_rect = sample.clip_rect;

        let tight_clip_center = sample.clip_rect.and_then(|clip| {
            if clip.width() > 0 && clip.height() > 0 && clip.width() <= 24 && clip.height() <= 24 {
                let (cx, cy) = clip.center();
                if sample.client_rect.contains_point(cx, cy) {
                    Some((cx, cy))
                } else {
                    None
                }
            } else {
                None
            }
        });

        if sample.rbutton_down {
            self.rmb_release_grace_until_ms = None;
            self.rmb_release_anchor = None;
            self.unlocked_at_center_pos = None;
            if matches!(self.rbutton_mode, RButtonMode::Released) {
                if self.last_frame_visible && !self.center_locked {
                    // Anchor priority prevents fast-whip forward drift:
                    // 1. Exact Roblox ClipCursor lock point if already active.
                    // 2. Pre-whip `last_visible_pos` (NOT the forward-moved `sample.cursor_x`) while waiting for ClipCursor.
                    // 3. Fallback to `sample.cursor_x/y`.
                    let (ax, ay, locked_confirmed) = if let Some((cx, cy)) = tight_clip_center {
                        (cx, cy, true)
                    } else if let Some((px, py)) = self.last_visible_pos {
                        if sample.client_rect.contains_point(px, py) {
                            (px, py, false)
                        } else {
                            (sample.cursor_x, sample.cursor_y, false)
                        }
                    } else {
                        (sample.cursor_x, sample.cursor_y, false)
                    };
                    self.rbutton_mode = RButtonMode::Anchored {
                        anchor_x: ax,
                        anchor_y: ay,
                        max_away_dist: 0,
                        away_since_ms: None,
                        locked_confirmed,
                    };
                } else {
                    self.rbutton_mode = RButtonMode::SuppressWhileHeld;
                }
            }

            match self.rbutton_mode {
                RButtonMode::SuppressWhileHeld | RButtonMode::Released => {
                    self.last_frame_visible = false;
                    return CursorOverlayVisibility::Hide;
                }
                RButtonMode::Anchored {
                    anchor_x,
                    anchor_y,
                    mut max_away_dist,
                    mut away_since_ms,
                    mut locked_confirmed,
                } => {
                    if !sample.client_rect.contains_point(anchor_x, anchor_y) {
                        self.reset();
                        return CursorOverlayVisibility::Hide;
                    }

                    // Tight ClipCursor during right-click is Roblox's exact LockCurrentPosition pixel:
                    // snap directly to clip center and confirm lock permanently for this RMB hold.
                    if let Some((clip_cx, clip_cy)) = tight_clip_center {
                        self.rbutton_mode = RButtonMode::Anchored {
                            anchor_x: clip_cx,
                            anchor_y: clip_cy,
                            max_away_dist: 0,
                            away_since_ms: None,
                            locked_confirmed: true,
                        };
                        self.last_frame_visible = true;
                        self.last_visible_pos = Some((clip_cx, clip_cy));
                        return CursorOverlayVisibility::ShowAt {
                            win_x: clip_cx - hotspot_px_x,
                            win_y: clip_cy - hotspot_px_y,
                        };
                    }

                    let dx = (sample.cursor_x - anchor_x).abs();
                    let dy = (sample.cursor_y - anchor_y).abs();
                    let dist = dx.max(dy);

                    // Confirm warp-based LockCurrentPosition if cursor snaps back toward anchor
                    // after moving away; once confirmed, NEVER drift forward or break into FreeDrag.
                    if (dist <= 6 && max_away_dist >= 12)
                        || (max_away_dist >= 20 && dist + 12 <= max_away_dist)
                    {
                        locked_confirmed = true;
                        away_since_ms = None;
                    }
                    if dist > max_away_dist {
                        max_away_dist = dist;
                    }

                    // Only transition to FreeDrag for genuine non-locking right-click drag scripts:
                    // no tight ClipCursor, no snap-back, and continuously > 40 px away for >= 180 ms.
                    if !locked_confirmed
                        && dist > 40
                        && sample.client_rect.contains_point(sample.cursor_x, sample.cursor_y)
                    {
                        let since = *away_since_ms.get_or_insert(sample.now_ms);
                        if sample.now_ms.saturating_sub(since) >= 180 {
                            self.rbutton_mode = RButtonMode::FreeDrag;
                            self.last_frame_visible = true;
                            self.last_visible_pos = Some((sample.cursor_x, sample.cursor_y));
                            return CursorOverlayVisibility::ShowAt {
                                win_x: sample.cursor_x - hotspot_px_x,
                                win_y: sample.cursor_y - hotspot_px_y,
                            };
                        }
                    } else if dist <= 40 {
                        away_since_ms = None;
                    }

                    self.rbutton_mode = RButtonMode::Anchored {
                        anchor_x,
                        anchor_y,
                        max_away_dist,
                        away_since_ms,
                        locked_confirmed,
                    };
                    self.last_frame_visible = true;
                    self.last_visible_pos = Some((anchor_x, anchor_y));
                    return CursorOverlayVisibility::ShowAt {
                        win_x: anchor_x - hotspot_px_x,
                        win_y: anchor_y - hotspot_px_y,
                    };
                }
                RButtonMode::FreeDrag => {
                    if !sample.client_rect.contains_point(sample.cursor_x, sample.cursor_y) {
                        self.last_frame_visible = false;
                        return CursorOverlayVisibility::Hide;
                    }
                    self.last_frame_visible = true;
                    self.last_visible_pos = Some((sample.cursor_x, sample.cursor_y));
                    return CursorOverlayVisibility::ShowAt {
                        win_x: sample.cursor_x - hotspot_px_x,
                        win_y: sample.cursor_y - hotspot_px_y,
                    };
                }
            }
        } else if !matches!(self.rbutton_mode, RButtonMode::Released) {
            if let RButtonMode::Anchored {
                anchor_x, anchor_y, ..
            } = self.rbutton_mode
            {
                // Roblox may take 1-2 game frames after physical RMB release to call ClipCursor(NULL).
                // Hold the cursor visible for up to 80 ms during teardown so it never blinks out.
                self.rmb_release_grace_until_ms = Some(sample.now_ms.saturating_add(80));
                self.rmb_release_anchor = Some((anchor_x, anchor_y));
            } else {
                self.rmb_release_grace_until_ms = None;
                self.rmb_release_anchor = None;
            }
            self.rbutton_mode = RButtonMode::Released;
            // Reset center-lock streak on RMB release so releasing right-click near center does not falsely lock.
            self.consecutive_center_frames = 0;
            self.saw_near_center_recently = 0;
        }

        let in_release_grace = self
            .rmb_release_grace_until_ms
            .map_or(false, |until| sample.now_ms <= until);

        if !sample.client_rect.contains_point(sample.cursor_x, sample.cursor_y) {
            if in_release_grace {
                if let Some((ax, ay)) = self.rmb_release_anchor {
                    if sample.client_rect.contains_point(ax, ay) {
                        self.last_frame_visible = true;
                        self.last_visible_pos = Some((ax, ay));
                        return CursorOverlayVisibility::ShowAt {
                            win_x: ax - hotspot_px_x,
                            win_y: ay - hotspot_px_y,
                        };
                    }
                }
            }
            self.reset();
            return CursorOverlayVisibility::Hide;
        }

        let is_tight_clip = sample.clip_rect.map_or(false, |clip| {
            clip.width() > 0 && clip.height() > 0 && clip.width() <= 24 && clip.height() <= 24
        });
        if is_tight_clip {
            if in_release_grace {
                let (ax, ay) = self
                    .rmb_release_anchor
                    .or(tight_clip_center)
                    .unwrap_or((sample.cursor_x, sample.cursor_y));
                self.last_frame_visible = true;
                self.last_visible_pos = Some((ax, ay));
                return CursorOverlayVisibility::ShowAt {
                    win_x: ax - hotspot_px_x,
                    win_y: ay - hotspot_px_y,
                };
            }
            self.center_locked = true;
            self.locked_by_tight_clip = true;
            self.unlocked_at_center_pos = None;
            self.consecutive_center_frames = 0;
            self.consecutive_free_frames = 0;
            self.saw_near_center_recently = 0;
            self.last_frame_visible = false;
            return CursorOverlayVisibility::Hide;
        } else {
            if self.rmb_release_grace_until_ms.is_some() {
                // ClipCursor cleared normally after RMB release -> resume live pointer tracking immediately.
                self.rmb_release_grace_until_ms = None;
                self.rmb_release_anchor = None;
            }
            let clip_expanded = self.center_locked
                && match (prev_clip, sample.clip_rect) {
                    (Some(prev), Some(cur)) => {
                        cur.width() > prev.width() + 2 || cur.height() > prev.height() + 2
                    }
                    (Some(_), None) => true,
                    _ => false,
                };
            let cursor_unsuppressed =
                self.center_locked && prev_suppressed && !sample.os_cursor_suppressed;
            if self.locked_by_tight_clip || clip_expanded || cursor_unsuppressed {
                // Roblox explicitly exited Shift-Lock / First-Person (ClipCursor released or ShowCursor(TRUE)).
                // Show the animated cursor immediately even before the user moves the mouse, and hold this
                // stationary unlock position so the 4-frame center-warp heuristic does not re-hide it.
                self.locked_by_tight_clip = false;
                self.center_locked = false;
                self.consecutive_center_frames = 0;
                self.consecutive_free_frames = 0;
                self.saw_near_center_recently = 0;
                self.unlocked_at_center_pos = Some((sample.cursor_x, sample.cursor_y));
            }
        }

        let (cx, cy) = sample.client_rect.center();
        let dx = (sample.cursor_x - cx).abs();
        let dy = (sample.cursor_y - cy).abs();
        let at_exact_center = dx <= 2 && dy <= 2;
        let outside_unlock_radius = dx > 12 || dy > 12;

        // If Roblox re-engages ShowCursor(FALSE) while stationary at center, re-lock immediately.
        if !prev_suppressed && sample.os_cursor_suppressed && at_exact_center {
            self.unlocked_at_center_pos = None;
            self.center_locked = true;
            self.consecutive_center_frames = 0;
            self.consecutive_free_frames = 0;
            self.last_frame_visible = false;
            return CursorOverlayVisibility::Hide;
        }

        let resting_at_unlock_pos = if let Some((ux, uy)) = self.unlocked_at_center_pos {
            if (sample.cursor_x - ux).abs() <= 2 && (sample.cursor_y - uy).abs() <= 2 {
                true
            } else {
                self.unlocked_at_center_pos = None;
                false
            }
        } else {
            false
        };

        if !resting_at_unlock_pos {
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
        }

        if self.center_locked {
            self.last_frame_visible = false;
            return CursorOverlayVisibility::Hide;
        }

        self.last_frame_visible = true;
        self.last_visible_pos = Some((sample.cursor_x, sample.cursor_y));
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

struct PreparedCursorFrame {
    hotspot_x: i32,
    hotspot_y: i32,
    delay_ms: u32,
    bgra: Vec<u8>,
}

struct PreparedCursorSprite {
    width: u32,
    height: u32,
    frames: Vec<PreparedCursorFrame>,
}

/// Pure deterministic frame advancement helper for animated `.ani` / `.gif` cursor overlays.
/// Returns `(next_frame_idx, remainder_elapsed_ms)`.
#[allow(dead_code)]
pub(crate) fn advance_animation_frame(
    current_idx: usize,
    elapsed_ms: u64,
    frame_delays_ms: &[u32],
) -> (usize, u64) {
    if frame_delays_ms.len() <= 1 {
        return (0, 0);
    }
    let mut idx = current_idx % frame_delays_ms.len();
    let mut rem = elapsed_ms;
    for _ in 0..frame_delays_ms.len() {
        let dur = (frame_delays_ms[idx].max(20)) as u64;
        if rem < dur {
            break;
        }
        rem -= dur;
        idx = (idx + 1) % frame_delays_ms.len();
    }
    (idx, rem)
}

/// Maps a monotonic system millisecond timestamp to a continuous animation frame index so
/// right-clicks, hide/show cycles, multi-window focus switches, and config hot-reloads
/// never restart the animation back to frame 0 and suffer zero refresh-rate drift.
pub(crate) fn frame_index_at_monotonic_ms(now_ms: u64, frame_delays_ms: &[u32]) -> usize {
    if frame_delays_ms.len() <= 1 {
        return 0;
    }
    let total_ms: u64 = frame_delays_ms.iter().map(|&d| (d.max(20)) as u64).sum();
    if total_ms == 0 {
        return 0;
    }
    let mut offset = now_ms % total_ms;
    for (idx, &d) in frame_delays_ms.iter().enumerate() {
        let dur = (d.max(20)) as u64;
        if offset < dur {
            return idx;
        }
        offset -= dur;
    }
    0
}

/// Exclusive single-overlay ownership arbiter: guarantees at most ONE OxideStrap watcher
/// ever renders an overlay on any foreground Roblox/Studio window (even when multiple
/// Studio windows or Play-Solo test server children are open simultaneously).
pub(crate) fn should_watcher_own_foreground_pid(
    target_pid: u32,
    fg_pid: u32,
    family_pids: &[u32],
    fg_has_own_watcher: bool,
    min_watched_family_pid: Option<u32>,
) -> bool {
    if fg_pid == 0 {
        return false;
    }
    if fg_pid == target_pid {
        return true;
    }
    if !family_pids.contains(&fg_pid) {
        return false;
    }
    if fg_has_own_watcher {
        return false;
    }
    min_watched_family_pid == Some(target_pid)
}

fn prepare_cursor_sprite(config: &AppConfig) -> Option<PreparedCursorSprite> {
    let (asset, _) =
        crate::mods::asset_manager::AssetModManager::load_cursor_asset_for_preview(config).ok()?;
    if asset.frames.is_empty() {
        return None;
    }

    let is_custom = config.cursor_theme == crate::config::CursorTheme::Custom;
    let mut scaled_frames: Vec<(u32, u32, Vec<u8>, i32, i32, u32)> =
        Vec::with_capacity(asset.frames.len());

    for frame in &asset.frames {
        let (raw_hx, raw_hy) = if is_custom {
            crate::mods::cursor_decoder::resolve_hotspot_px(
                frame,
                config.custom_cursor_hotspot_mode,
                config.custom_cursor_hotspot_x,
                config.custom_cursor_hotspot_y,
            )
        } else {
            (frame.width / 2, frame.height / 2)
        };
        let target_px = if is_custom {
            config.custom_cursor_size_px
        } else {
            0
        };
        let (sw, sh, rgba, hx, hy) =
            crate::mods::cursor_decoder::scale_cursor_frame(frame, raw_hx, raw_hy, target_px)
                .ok()?;
        let delay = if asset.frames.len() > 1 {
            frame.delay_ms.clamp(20, 5000)
        } else {
            0
        };
        scaled_frames.push((sw, sh, rgba, hx as i32, hy as i32, delay));
    }

    let max_w = scaled_frames.iter().map(|f| f.0).max().unwrap_or(0).clamp(1, 128);
    let max_h = scaled_frames.iter().map(|f| f.1).max().unwrap_or(0).clamp(1, 128);

    let mut out_frames = Vec::with_capacity(scaled_frames.len());
    for (sw, sh, rgba, hx, hy, delay_ms) in scaled_frames {
        let padded_rgba = if sw == max_w && sh == max_h {
            rgba
        } else {
            let mut buf = vec![0u8; (max_w as usize) * (max_h as usize) * 4];
            let copy_w = sw.min(max_w) as usize;
            let copy_h = sh.min(max_h) as usize;
            for y in 0..copy_h {
                let src_off = y * (sw as usize) * 4;
                let dst_off = y * (max_w as usize) * 4;
                buf[dst_off..dst_off + copy_w * 4]
                    .copy_from_slice(&rgba[src_off..src_off + copy_w * 4]);
            }
            buf
        };
        out_frames.push(PreparedCursorFrame {
            hotspot_x: hx,
            hotspot_y: hy,
            delay_ms,
            bgra: rgba_to_premultiplied_bgra(&padded_rgba),
        });
    }

    if out_frames.is_empty() {
        return None;
    }

    Some(PreparedCursorSprite {
        width: max_w,
        height: max_h,
        frames: out_frames,
    })
}

/// Target Roblox process family tracked by an external Win32 cursor overlay instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorOverlayTarget {
    Studio,
    Player,
}

/// Lightweight fingerprint of all cursor-related `AppConfig` fields + custom cursor file metadata,
/// enabling live 2-second hot-reload in Player & Studio watchers without polling file contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorOverlayConfigSig {
    pub theme: crate::config::CursorTheme,
    pub custom_path: Option<String>,
    pub custom_file_meta: Option<(u64, u64)>,
    pub hotspot_mode: crate::config::CursorHotspotMode,
    pub hotspot_x_bits: u32,
    pub hotspot_y_bits: u32,
    pub size_px: u32,
    pub frame_index: usize,
    pub monitor_hz_cursor_overlay: bool,
}

pub fn cursor_overlay_config_signature(config: &AppConfig) -> CursorOverlayConfigSig {
    let custom_file_meta = config
        .custom_cursor_path
        .as_deref()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| {
            let secs = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            (m.len(), secs)
        });
    CursorOverlayConfigSig {
        theme: config.cursor_theme.clone(),
        custom_path: config.custom_cursor_path.clone(),
        custom_file_meta,
        hotspot_mode: config.custom_cursor_hotspot_mode,
        hotspot_x_bits: config.custom_cursor_hotspot_x.to_bits(),
        hotspot_y_bits: config.custom_cursor_hotspot_y.to_bits(),
        size_px: config.custom_cursor_size_px,
        frame_index: config.custom_cursor_frame_index,
        monitor_hz_cursor_overlay: config.monitor_hz_cursor_overlay,
    }
}

/// Bit-exact detector for transparent/blank Win32 `HCURSOR` bitmaps (handles WORD-padded
/// non-16px-aligned `1x1` blank cursors as well as standard 32x32 monochrome & 32-bpp ARGB cursors).
pub(crate) fn is_cursor_mask_and_color_blank(
    width: usize,
    mask_height: usize,
    mask_stride: usize,
    mask_bits: &[u8],
    color: Option<(usize, usize, usize, u16, &[u8])>,
) -> bool {
    if width == 0 || mask_height == 0 || mask_stride == 0 {
        return false;
    }
    let min_row_bytes = (width + 7) / 8;
    if mask_stride < min_row_bytes {
        return false;
    }

    let row_bits_match = |row_start: usize, row_count: usize, expect_ones: bool| -> bool {
        let full_bytes = width / 8;
        let rem_bits = width % 8;
        let rem_mask = if rem_bits > 0 {
            0xFFu8 << (8 - rem_bits)
        } else {
            0
        };
        let expected_full = if expect_ones { 0xFFu8 } else { 0x00u8 };
        let expected_rem = if expect_ones { rem_mask } else { 0x00u8 };

        for row in row_start..row_start.saturating_add(row_count) {
            let Some(base) = row.checked_mul(mask_stride) else {
                return false;
            };
            if base.saturating_add(min_row_bytes) > mask_bits.len() {
                return false;
            }
            if mask_bits[base..base + full_bytes]
                .iter()
                .any(|&b| b != expected_full)
            {
                return false;
            }
            if rem_bits > 0 && (mask_bits[base + full_bytes] & rem_mask) != expected_rem {
                return false;
            }
        }
        true
    };

    match color {
        None => {
            if mask_height < 2 || mask_height % 2 != 0 {
                return false;
            }
            let half = mask_height / 2;
            row_bits_match(0, half, true) && row_bits_match(half, half, false)
        }
        Some((cw, ch, cstride, cbpp, cbits)) => {
            if cw == 0 || ch == 0 || cstride == 0 {
                return false;
            }
            if !row_bits_match(0, mask_height, true) {
                return false;
            }
            if cbpp == 32 {
                let row_px_bytes = cw.saturating_mul(4);
                if cstride < row_px_bytes {
                    return false;
                }
                for row in 0..ch {
                    let Some(base) = row.checked_mul(cstride) else {
                        return false;
                    };
                    if base.saturating_add(row_px_bytes) > cbits.len() {
                        return false;
                    }
                    for px in cbits[base..base + row_px_bytes].chunks_exact(4) {
                        if px[3] != 0 {
                            return false;
                        }
                    }
                }
                true
            } else {
                let row_px_bytes = ((cw.saturating_mul(cbpp as usize)) + 7) / 8;
                if row_px_bytes == 0 || cstride < row_px_bytes {
                    return false;
                }
                for row in 0..ch {
                    let Some(base) = row.checked_mul(cstride) else {
                        return false;
                    };
                    if base.saturating_add(row_px_bytes) > cbits.len() {
                        return false;
                    }
                    if cbits[base..base + row_px_bytes].iter().any(|&b| b != 0) {
                        return false;
                    }
                }
                true
            }
        }
    }
}

/// Active background thread handle for the external Win32 cursor overlay (Studio Monitor-Hz & animated `.ani`/`.gif`).
/// Dropping the handle signals immediate shutdown and joins the thread cleanly.
pub struct CursorOverlayHandle {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl CursorOverlayHandle {
    /// Starts the Monitor-Hz cursor overlay for a Roblox Studio PID if supported and not in test mode.
    #[allow(dead_code)]
    pub fn start(target_pid: u32, config: &AppConfig) -> Option<Self> {
        Self::start_for_target(target_pid, CursorOverlayTarget::Studio, config)
    }

    /// Starts the external Win32 cursor overlay for either a Roblox Studio or Roblox Player PID.
    pub fn start_for_target(
        target_pid: u32,
        target: CursorOverlayTarget,
        config: &AppConfig,
    ) -> Option<Self> {
        if target_pid == 0
            || cfg!(test)
            || crate::launcher::gpu_driver::is_test_harness_active()
            || crate::launcher::process::is_test_safety_guard_active()
        {
            return None;
        }
        #[cfg(not(windows))]
        {
            let _ = (target, config);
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
                    win32_overlay::run_overlay_loop(target_pid, target, sprite, stop_clone);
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

/// Pure idle-backoff predicate: when Studio is not foreground or is minimized, yield with a
/// low-CPU 50ms sleep instead of waking at 144-360 Hz on `DwmFlush()`, snapping immediately back
/// to Monitor-Hz on the first foreground frame.
pub(crate) fn should_use_idle_backoff(sample: CursorFrameSample) -> bool {
    !(sample.target_is_foreground || sample.target_is_hovered) || sample.target_is_minimized
}

#[cfg(windows)]
mod win32_overlay {
    use super::*;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        FreeLibrary, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
        GetBitmapBits, GetObjectW, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetAncestor,
        GetClientRect, GetCursorInfo, GetCursorPos, GetForegroundWindow, GetIconInfo, GetWindow,
        GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        PeekMessageW, RegisterClassW, SetWindowPos, ShowWindow, TranslateMessage,
        UpdateLayeredWindow, WindowFromPoint, CURSORINFO, CURSOR_SHOWING, GA_ROOT, GWL_EXSTYLE,
        GW_HWNDNEXT, HCURSOR, HTTRANSPARENT, HWND_TOPMOST, ICONINFO, MA_NOACTIVATE, MSG,
        PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA,
        WM_MOUSEACTIVATE, WM_NCHITTEST, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(vKey: i32) -> i16;
        fn GetClipCursor(lpRect: *mut RECT) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }

    const VK_RBUTTON: i32 = 0x02;
    const OVERLAY_CLASS_NAME: &str = "OxideStrapMonitorHzCursorWnd";

    /// Caches `HCURSOR` transparency checks and target foreground PID lookups so steady-state
    /// frames perform zero GDI allocations or ToolHelp process snapshots.
    struct StudioCursorProbeCache {
        target: CursorOverlayTarget,
        last_fg_pid: u32,
        last_fg_matches_target: bool,
        last_fg_check_ms: u64,
        last_hcursor: isize,
        last_hcursor_blank: bool,
    }

    impl StudioCursorProbeCache {
        fn new(target: CursorOverlayTarget) -> Self {
            Self {
                target,
                last_fg_pid: 0,
                last_fg_matches_target: false,
                last_fg_check_ms: 0,
                last_hcursor: 0,
                last_hcursor_blank: false,
            }
        }

        unsafe fn is_target_or_sibling_pid(&mut self, target_pid: u32, fg_pid: u32) -> bool {
            if fg_pid == 0 {
                return false;
            }
            if fg_pid == target_pid {
                return true;
            }
            let now_ms = GetTickCount64();
            let needs_refresh = fg_pid != self.last_fg_pid
                || (self.last_fg_matches_target
                    && now_ms.saturating_sub(self.last_fg_check_ms) >= 1500);
            if needs_refresh {
                self.last_fg_pid = fg_pid;
                self.last_fg_check_ms = now_ms;
                let family_pids = match self.target {
                    CursorOverlayTarget::Studio => {
                        crate::launcher::process::find_roblox_studio_pids()
                    }
                    CursorOverlayTarget::Player => crate::launcher::process::find_roblox_pids(),
                };
                let fg_has_own_watcher = family_pids.contains(&fg_pid)
                    && crate::launcher::process::is_watcher_running(fg_pid);
                let min_watched = family_pids
                    .iter()
                    .copied()
                    .filter(|&pid| {
                        pid == target_pid || crate::launcher::process::is_watcher_running(pid)
                    })
                    .min();
                self.last_fg_matches_target = super::should_watcher_own_foreground_pid(
                    target_pid,
                    fg_pid,
                    &family_pids,
                    fg_has_own_watcher,
                    min_watched,
                );
            }
            self.last_fg_matches_target
        }

        unsafe fn probe_os_cursor_state(&mut self) -> (bool, bool) {
            let mut ci: CURSORINFO = std::mem::zeroed();
            ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
            if GetCursorInfo(&mut ci) == 0 {
                return (false, false);
            }
            if (ci.flags & CURSOR_SHOWING) == 0 || ci.hCursor.is_null() {
                return (true, true);
            }
            let h_val = ci.hCursor as isize;
            if h_val != self.last_hcursor {
                self.last_hcursor = h_val;
                self.last_hcursor_blank = inspect_hcursor_is_blank(ci.hCursor);
            }
            (self.last_hcursor_blank, false)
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
                    if got as usize == total_bytes && bm.bmWidth > 0 {
                        if ii.hbmColor.is_null() {
                            is_blank = super::is_cursor_mask_and_color_blank(
                                bm.bmWidth as usize,
                                bm.bmHeight as usize,
                                bm.bmWidthBytes as usize,
                                &mask_bits,
                                None,
                            );
                        } else {
                            let mut cbm: BITMAP = std::mem::zeroed();
                            if GetObjectW(
                                ii.hbmColor as _,
                                std::mem::size_of::<BITMAP>() as i32,
                                &mut cbm as *mut BITMAP as *mut core::ffi::c_void,
                            ) != 0
                                && cbm.bmWidth > 0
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
                                    if cgot as usize == c_bytes {
                                        is_blank = super::is_cursor_mask_and_color_blank(
                                            bm.bmWidth as usize,
                                            bm.bmHeight as usize,
                                            bm.bmWidthBytes as usize,
                                            &mask_bits,
                                            Some((
                                                cbm.bmWidth as usize,
                                                cbm.bmHeight as usize,
                                                cbm.bmWidthBytes as usize,
                                                cbm.bmBitsPixel,
                                                &color_bits,
                                            )),
                                        );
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

    /// Returns the top visible, non-transparent root window physically under `pt`, skipping our own
    /// `overlay_hwnd` even when called from the same thread that owns `overlay_hwnd`.
    unsafe fn top_root_window_at_point(pt: POINT, overlay_hwnd: HWND) -> HWND {
        let mut hit = WindowFromPoint(pt);
        if !hit.is_null() && hit == overlay_hwnd {
            // Walk Z-order immediately below our topmost overlay to find the real window under `pt`.
            let mut cur = GetWindow(overlay_hwnd, GW_HWNDNEXT);
            hit = std::ptr::null_mut();
            let mut steps = 0u32;
            while !cur.is_null() && steps < 256 {
                steps += 1;
                if IsWindowVisible(cur) != 0 && IsIconic(cur) == 0 {
                    let ex = GetWindowLongW(cur, GWL_EXSTYLE) as u32;
                    let is_clickthrough = (ex & WS_EX_TRANSPARENT) != 0 && (ex & WS_EX_LAYERED) != 0;
                    let mut cloaked: u32 = 0;
                    let is_cloaked = DwmGetWindowAttribute(
                        cur,
                        DWMWA_CLOAKED as u32,
                        &mut cloaked as *mut u32 as *mut core::ffi::c_void,
                        std::mem::size_of::<u32>() as u32,
                    ) == 0
                        && cloaked != 0;
                    if !is_clickthrough && !is_cloaked {
                        let mut wr: RECT = std::mem::zeroed();
                        if GetWindowRect(cur, &mut wr) != 0
                            && pt.x >= wr.left
                            && pt.x < wr.right
                            && pt.y >= wr.top
                            && pt.y < wr.bottom
                        {
                            hit = cur;
                            break;
                        }
                    }
                }
                cur = GetWindow(cur, GW_HWNDNEXT);
            }
        }
        if hit.is_null() {
            return std::ptr::null_mut();
        }
        let root = GetAncestor(hit, GA_ROOT);
        if root.is_null() { hit } else { root }
    }

    unsafe fn sample_frame(
        target_pid: u32,
        overlay_hwnd: HWND,
        probe_cache: &mut StudioCursorProbeCache,
    ) -> CursorFrameSample {
        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);

        let fg = GetForegroundWindow();
        let mut fg_pid: u32 = 0;
        if !fg.is_null() {
            GetWindowThreadProcessId(fg, &mut fg_pid);
        }
        let target_is_foreground =
            !fg.is_null() && probe_cache.is_target_or_sibling_pid(target_pid, fg_pid);

        let mut target_is_hovered = false;
        let active_hwnd = if target_is_foreground {
            fg
        } else {
            let hover_root = top_root_window_at_point(pt, overlay_hwnd);
            if !hover_root.is_null() && IsIconic(hover_root) == 0 {
                let mut hover_pid: u32 = 0;
                GetWindowThreadProcessId(hover_root, &mut hover_pid);
                if probe_cache.is_target_or_sibling_pid(target_pid, hover_pid) {
                    target_is_hovered = true;
                    hover_root
                } else {
                    std::ptr::null_mut()
                }
            } else {
                std::ptr::null_mut()
            }
        };

        let target_is_minimized = if !active_hwnd.is_null() {
            IsIconic(active_hwnd) != 0
        } else {
            true
        };
        let target_active = (target_is_foreground || target_is_hovered) && !target_is_minimized;

        let (os_cursor_hidden, os_cursor_suppressed) = if target_active {
            probe_cache.probe_os_cursor_state()
        } else {
            (false, false)
        };

        let mut client_rect = ScreenRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if target_active && !active_hwnd.is_null() {
            let mut rc: RECT = std::mem::zeroed();
            if GetClientRect(active_hwnd, &mut rc) != 0 {
                let mut tl = POINT {
                    x: rc.left,
                    y: rc.top,
                };
                let mut br = POINT {
                    x: rc.right,
                    y: rc.bottom,
                };
                if ClientToScreen(active_hwnd, &mut tl) != 0
                    && ClientToScreen(active_hwnd, &mut br) != 0
                {
                    client_rect = ScreenRect {
                        left: tl.x,
                        top: tl.y,
                        right: br.x,
                        bottom: br.y,
                    };
                }
            }
        }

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
            target_is_hovered,
            target_is_minimized,
            os_cursor_hidden,
            os_cursor_suppressed,
            client_rect,
            cursor_x: pt.x,
            cursor_y: pt.y,
            rbutton_down,
            clip_rect,
            now_ms: GetTickCount64(),
        }
    }

    pub(super) fn run_overlay_loop(
        target_pid: u32,
        target: CursorOverlayTarget,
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

            let mut frame_bitmaps = Vec::with_capacity(sprite.frames.len());
            for frame in &sprite.frames {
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
                    if !hbmp.is_null() {
                        DeleteObject(hbmp as _);
                    }
                    for b in frame_bitmaps {
                        DeleteObject(b as _);
                    }
                    DeleteDC(mem_dc);
                    DestroyWindow(hwnd);
                    return;
                }
                let dst_slice = std::slice::from_raw_parts_mut(dib_bits as *mut u8, frame.bgra.len());
                dst_slice.copy_from_slice(&frame.bgra);
                frame_bitmaps.push(hbmp);
            }
            if frame_bitmaps.is_empty() {
                DeleteDC(mem_dc);
                DestroyWindow(hwnd);
                return;
            }

            let frame_delays: Vec<u32> = sprite.frames.iter().map(|f| f.delay_ms).collect();
            let mut active_frame_idx: usize =
                super::frame_index_at_monotonic_ms(GetTickCount64(), &frame_delays);
            let old_bmp = SelectObject(mem_dc, frame_bitmaps[active_frame_idx] as _);

            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let sz = SIZE { cx: w, cy: h };

            let pacer = DwmPacer::load();
            let mut probe_cache = StudioCursorProbeCache::new(target);
            let mut detector = CursorLockDetector::new();
            let mut currently_visible = false;
            let mut uploaded_frame_idx: Option<usize> = None;
            let mut last_pos: Option<(i32, i32)> = None;
            let mut topmost_tick: u32 = 0;

            while !stop.load(Ordering::Relaxed) {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                if frame_bitmaps.len() > 1 {
                    let next_idx =
                        super::frame_index_at_monotonic_ms(GetTickCount64(), &frame_delays);
                    if next_idx != active_frame_idx {
                        active_frame_idx = next_idx;
                        SelectObject(mem_dc, frame_bitmaps[active_frame_idx] as _);
                    }
                }

                let cur_frame = &sprite.frames[active_frame_idx];
                let sample = sample_frame(target_pid, hwnd, &mut probe_cache);
                match detector.evaluate(sample, cur_frame.hotspot_x, cur_frame.hotspot_y) {
                    CursorOverlayVisibility::ShowAt { win_x, win_y } => {
                        let pt_dst = POINT { x: win_x, y: win_y };
                        let needs_upload = uploaded_frame_idx != Some(active_frame_idx);
                        if needs_upload {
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
                            uploaded_frame_idx = Some(active_frame_idx);
                            last_pos = Some((win_x, win_y));
                        } else if last_pos != Some((win_x, win_y)) {
                            // Zero-copy DWM move BEFORE showing (prevents 1-frame flash at stale hidden coords)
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
                            topmost_tick = 0;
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

                if super::should_use_idle_backoff(sample) {
                    std::thread::sleep(Duration::from_millis(50));
                } else {
                    pacer.wait_vblank();
                }
            }

            ShowWindow(hwnd, SW_HIDE);
            SelectObject(mem_dc, old_bmp);
            for hbmp in frame_bitmaps {
                DeleteObject(hbmp as _);
            }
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

    fn mk_sample(
        client_rect: ScreenRect,
        os_cursor_hidden: bool,
        cursor_x: i32,
        cursor_y: i32,
        rbutton_down: bool,
        clip_rect: Option<ScreenRect>,
        now_ms: u64,
    ) -> CursorFrameSample {
        CursorFrameSample {
            target_is_foreground: true,
            target_is_hovered: false,
            target_is_minimized: false,
            os_cursor_hidden,
            os_cursor_suppressed: false,
            client_rect,
            cursor_x,
            cursor_y,
            rbutton_down,
            clip_rect,
            now_ms,
        }
    }

    #[test]
    fn test_overlay_visibility_hides_when_studio_os_cursor_visible_and_shows_when_hidden() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();

        // Studio Ribbon / Explorer / Script Editor (OS hardware cursor visible) -> Hide (no double cursor!)
        assert_eq!(
            det.evaluate(mk_sample(rc, false, 300, 200, false, None, 1000), 32, 32),
            CursorOverlayVisibility::Hide
        );

        // Inside Studio Play-Solo / hidden-OS-cursor 3D viewport -> Show smoothly at Monitor Hz
        let vis = det.evaluate(mk_sample(rc, true, 300, 200, false, None, 1010), 32, 32);
        assert_eq!(
            vis,
            CursorOverlayVisibility::ShowAt {
                win_x: 268,
                win_y: 168
            }
        );

        // Right mouse button held during Play-Solo camera orbit -> stay visible and pinned at right-click anchor!
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 300, 200, true, None, 1016), 32, 32),
            CursorOverlayVisibility::ShowAt {
                win_x: 268,
                win_y: 168
            }
        );

        // Transient 25-FPS drift during Right-Click orbit (even crossing window edge before snap-back) stays pinned!
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 1450, 210, true, None, 1022), 32, 32),
            CursorOverlayVisibility::ShowAt {
                win_x: 268,
                win_y: 168
            }
        );

        // Snap-back to anchor confirms LockCurrentPosition; subsequent drift stays rock-solid pinned
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 301, 199, true, None, 1028), 32, 32),
            CursorOverlayVisibility::ShowAt {
                win_x: 268,
                win_y: 168
            }
        );

        // Tight ClipCursor during Play-Solo right-click stays pinned at clip center (does not disappear)
        assert_eq!(
            det.evaluate(
                mk_sample(
                    rc,
                    true,
                    302,
                    201,
                    true,
                    Some(ScreenRect {
                        left: 298,
                        top: 198,
                        right: 302,
                        bottom: 202,
                    }),
                    1034,
                ),
                32,
                32,
            ),
            CursorOverlayVisibility::ShowAt {
                win_x: 268,
                win_y: 168
            }
        );

        // Releasing right-click resumes Monitor-Hz tracking immediately
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 420, 260, false, None, 1040), 32, 32),
            CursorOverlayVisibility::ShowAt {
                win_x: 388,
                win_y: 228
            }
        );

        // Unfocused -> Hide
        let mut unfocused = mk_sample(rc, true, 300, 200, false, None, 1046);
        unfocused.target_is_foreground = false;
        assert_eq!(det.evaluate(unfocused, 32, 32), CursorOverlayVisibility::Hide);

        // Minimized -> Hide
        let mut minimized = mk_sample(rc, true, 300, 200, false, None, 1052);
        minimized.target_is_minimized = true;
        assert_eq!(det.evaluate(minimized, 32, 32), CursorOverlayVisibility::Hide);

        // Outside client rect -> Hide
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 50, 20, false, None, 1058), 32, 32),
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
                mk_sample(
                    rc,
                    true,
                    cx,
                    cy,
                    false,
                    Some(ScreenRect {
                        left: cx - 1,
                        top: cy - 1,
                        right: cx + 1,
                        bottom: cy + 1,
                    }),
                    2000,
                ),
                32,
                32,
            ),
            CursorOverlayVisibility::Hide
        );

        // Fresh detector: simulate Shift-Lock center warp (center -> small delta -> snapped back to center)
        det.reset();
        let _ = det.evaluate(mk_sample(rc, true, cx, cy, false, None, 2010), 32, 32);
        let _ = det.evaluate(mk_sample(rc, true, cx + 10, cy + 4, false, None, 2016), 32, 32);
        // Snapped back to center -> detected as center-locked!
        assert_eq!(
            det.evaluate(mk_sample(rc, true, cx, cy, false, None, 2022), 32, 32),
            CursorOverlayVisibility::Hide
        );

        // Exiting Shift-Lock: cursor moves freely away from center for 2 consecutive frames
        let _ = det.evaluate(mk_sample(rc, true, cx + 60, cy + 40, false, None, 2028), 32, 32);
        let resumed = det.evaluate(mk_sample(rc, true, cx + 80, cy + 50, false, None, 2034), 32, 32);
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

    #[test]
    fn test_right_click_suppresses_edit_mode_orbit_and_supports_custom_free_drag() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();

        // Studio Edit-Mode: OS cursor is visible (overlay hidden) before right-click
        assert_eq!(
            det.evaluate(mk_sample(rc, false, 400, 300, false, None, 3000), 16, 16),
            CursorOverlayVisibility::Hide
        );

        // User holds right-click in Edit Mode (Studio hides OS cursor during Edit camera orbit) -> MUST stay hidden
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 400, 300, true, None, 3010), 16, 16),
            CursorOverlayVisibility::Hide
        );

        // Release right-click in Play-Solo (overlay now visible)
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 400, 300, false, None, 3020), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 384,
                win_y: 284
            }
        );

        // Custom game script free right-click drag (moves >40px away continuously for >= 180 ms with no lock/snap-back)
        let mut last_vis = CursorOverlayVisibility::Hide;
        for step in 1..=10 {
            last_vis = det.evaluate(
                mk_sample(
                    rc,
                    true,
                    400 + step * 25,
                    300 + step * 8,
                    true,
                    None,
                    3020 + (step as u64) * 30,
                ),
                16,
                16,
            );
        }
        assert_eq!(
            last_vis,
            CursorOverlayVisibility::ShowAt {
                win_x: 400 + 10 * 25 - 16,
                win_y: 300 + 10 * 8 - 16
            }
        );
    }

    #[test]
    fn test_v040_idle_backoff_predicate_saves_cpu_when_unfocused_or_minimized() {
        let rc = sample_window();
        let active_fg = mk_sample(rc, true, 400, 300, false, None, 4000);
        assert!(!should_use_idle_backoff(active_fg));

        let unfocused = CursorFrameSample {
            target_is_foreground: false,
            ..active_fg
        };
        assert!(should_use_idle_backoff(unfocused));

        let minimized = CursorFrameSample {
            target_is_minimized: true,
            ..active_fg
        };
        assert!(should_use_idle_backoff(minimized));
    }

    #[test]
    fn test_animated_cursor_frame_advancer() {
        let delays = [100u32, 200u32, 50u32];
        assert_eq!(advance_animation_frame(0, 50, &delays), (0, 50));
        assert_eq!(advance_animation_frame(0, 100, &delays), (1, 0));
        assert_eq!(advance_animation_frame(0, 320, &delays), (2, 20));
        assert_eq!(advance_animation_frame(2, 60, &delays), (0, 10));
        // Static single-frame cursor always stays at index 0
        assert_eq!(advance_animation_frame(0, 5000, &[0]), (0, 0));
    }

    #[test]
    fn test_blank_hcursor_detector_handles_1x1_word_padded_and_32bpp_alpha() {
        // 1x1 monochrome blank cursor: WORD-aligned 2-byte rows; active MSB bit=1 in AND, 0 in XOR; padding bits=0
        let mono_1x1_blank = [0x80u8, 0x00, 0x00, 0x00];
        assert!(is_cursor_mask_and_color_blank(1, 2, 2, &mono_1x1_blank, None));

        // 1x1 monochrome visible cursor (XOR bit = 1) must NOT be treated as blank
        let mono_1x1_visible = [0x80u8, 0x00, 0x80, 0x00];
        assert!(!is_cursor_mask_and_color_blank(1, 2, 2, &mono_1x1_visible, None));

        // 32-bpp color blank cursor with 1x1 active transparent pixel (alpha=0, non-zero unused RGB) + WORD-padded AND=1
        let mask_1x1 = [0x80u8, 0x00];
        let color_zero_alpha = [255u8, 128, 64, 0];
        assert!(is_cursor_mask_and_color_blank(
            1,
            1,
            2,
            &mask_1x1,
            Some((1, 1, 4, 32, &color_zero_alpha))
        ));

        // 32-bpp visible color cursor (alpha=255) must NOT be treated as blank
        let color_visible = [255u8, 255, 255, 255];
        assert!(!is_cursor_mask_and_color_blank(
            1,
            1,
            2,
            &mask_1x1,
            Some((1, 1, 4, 32, &color_visible))
        ));
    }

    #[test]
    fn test_cursor_overlay_config_signature_detects_hotspot_size_and_file_changes() {
        let mut a = AppConfig::default();
        let mut b = a.clone();
        assert_eq!(
            cursor_overlay_config_signature(&a),
            cursor_overlay_config_signature(&b)
        );
        b.custom_cursor_size_px = 50;
        assert_ne!(
            cursor_overlay_config_signature(&a),
            cursor_overlay_config_signature(&b)
        );
        a.custom_cursor_size_px = 50;
        b.custom_cursor_hotspot_x = 0.25;
        assert_ne!(
            cursor_overlay_config_signature(&a),
            cursor_overlay_config_signature(&b)
        );
    }

    #[test]
    fn test_right_click_release_grace_and_1frame_glitch_prevent_blink() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();
        let tight_clip = Some(ScreenRect {
            left: 298,
            top: 198,
            right: 302,
            bottom: 202,
        });

        // 1. Visible inside gameplay viewport
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 300, 200, false, None, 5000), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 284,
                win_y: 184
            }
        );

        // 2. Brief Win32 os_cursor_hidden glitch right as RMB goes down (even 20ms at 179Hz) -> must NOT blink out
        for t in [5006u64, 5012, 5018] {
            assert_eq!(
                det.evaluate(mk_sample(rc, false, 300, 200, true, tight_clip, t), 16, 16),
                CursorOverlayVisibility::ShowAt {
                    win_x: 284,
                    win_y: 184
                }
            );
        }

        // 3. RMB held with tight ClipCursor -> stays pinned
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 301, 199, true, tight_clip, 5024), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 284,
                win_y: 184
            }
        );

        // 4. RMB released while Roblox still takes 30ms to call ClipCursor(NULL) -> NO disappear!
        for t in [5030u64, 5036, 5042, 5054] {
            assert_eq!(
                det.evaluate(mk_sample(rc, true, 300, 200, false, tight_clip, t), 16, 16),
                CursorOverlayVisibility::ShowAt {
                    win_x: 284,
                    win_y: 184
                }
            );
        }

        // 5. ClipCursor clears -> immediately tracks live cursor seamlessly
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 360, 240, false, None, 5060), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 344,
                win_y: 224
            }
        );

        // 6. Sustained OS cursor visible (moving over Studio Ribbon > 18ms) hides cleanly
        let _ = det.evaluate(mk_sample(rc, false, 360, 240, false, None, 5066), 16, 16);
        assert_eq!(
            det.evaluate(mk_sample(rc, false, 360, 240, false, None, 5090), 16, 16),
            CursorOverlayVisibility::Hide
        );
    }

    #[test]
    fn test_fast_whip_right_click_pins_exact_spot_without_moving_forward() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();

        // Cursor hovering at (500, 500) right before RMB down
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 500, 500, false, None, 6000), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 484,
                win_y: 484
            }
        );

        // User right-clicks AND immediately whips mouse +60px forward BEFORE Roblox sets ClipCursor:
        // overlay MUST pin at pre-whip (500, 500), NOT jump forward to (560, 500)!
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 560, 500, true, None, 6006), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 484,
                win_y: 484
            }
        );

        // Mouse briefly slows down at (590, 500) for 2 VBlanks before ClipCursor arrives:
        // overlay must NOT recalibrate/teleport forward to (590, 500)!
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 590, 500, true, None, 6012), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 484,
                win_y: 484
            }
        );
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 591, 500, true, None, 6018), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 484,
                win_y: 484
            }
        );

        // Roblox activates 1x1 ClipCursor at exact click pixel (502, 500) -> locks permanently there!
        let rbx_clip = Some(ScreenRect {
            left: 502,
            top: 500,
            right: 503,
            bottom: 501,
        });
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 502, 500, true, rbx_clip, 6024), 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 486,
                win_y: 484
            }
        );

        // Even if mouse whips wildly for 300ms after lock is confirmed, NEVER breaks out into FreeDrag!
        for step in 1..=20 {
            assert_eq!(
                det.evaluate(
                    mk_sample(
                        rc,
                        true,
                        502 + step * 35,
                        500,
                        true,
                        None,
                        6024 + (step as u64) * 16,
                    ),
                    16,
                    16,
                ),
                CursorOverlayVisibility::ShowAt {
                    win_x: 486,
                    win_y: 484
                }
            );
        }
    }

    #[test]
    fn test_exclusive_overlay_ownership_and_continuous_monotonic_animation_clock() {
        let family = [7408u32, 29076, 35000];
        // Watcher 7408 owns 7408, NOT 29076 (which has its own watcher)
        assert!(should_watcher_own_foreground_pid(7408, 7408, &family, true, Some(7408)));
        assert!(!should_watcher_own_foreground_pid(7408, 29076, &family, true, Some(7408)));
        // Watcher 29076 owns 29076, NOT 7408
        assert!(should_watcher_own_foreground_pid(29076, 29076, &family, true, Some(7408)));
        assert!(!should_watcher_own_foreground_pid(29076, 7408, &family, true, Some(7408)));
        // Unwatched Play-Solo child 35000 is owned ONLY by lowest watched PID (7408)
        assert!(should_watcher_own_foreground_pid(7408, 35000, &family, false, Some(7408)));
        assert!(!should_watcher_own_foreground_pid(29076, 35000, &family, false, Some(7408)));

        // Continuous monotonic animation phase never restarts across ticks/reloads
        let delays = [100u32; 24]; // 2400ms full cycle (like The Radar Pointer Cursor .ani)
        assert_eq!(frame_index_at_monotonic_ms(0, &delays), 0);
        assert_eq!(frame_index_at_monotonic_ms(1050, &delays), 10);
        assert_eq!(frame_index_at_monotonic_ms(2399, &delays), 23);
        assert_eq!(frame_index_at_monotonic_ms(2400, &delays), 0);
        assert_eq!(frame_index_at_monotonic_ms(3450, &delays), 10);
    }

    #[test]
    fn test_unshiftlock_restores_cursor_immediately_without_moving_mouse() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();
        let (cx, cy) = rc.center();
        let tight_clip = Some(ScreenRect {
            left: cx,
            top: cy,
            right: cx + 1,
            bottom: cy + 1,
        });
        let full_screen_clip = Some(ScreenRect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        });

        // 1. Shift-Lock ON via tight ClipCursor at center -> Hide
        assert_eq!(
            det.evaluate(mk_sample(rc, true, cx, cy, false, tight_clip, 7000), 16, 16),
            CursorOverlayVisibility::Hide
        );

        // 2. Un-Shift-Lock (ClipCursor(NULL) -> full screen rect) with ZERO mouse movement:
        // must reappear immediately on frame 1 AND stay visible across 20 stationary frames!
        for step in 0..20u64 {
            assert_eq!(
                det.evaluate(
                    mk_sample(rc, true, cx, cy, false, full_screen_clip, 7010 + step * 6),
                    16,
                    16,
                ),
                CursorOverlayVisibility::ShowAt {
                    win_x: cx - 16,
                    win_y: cy - 16,
                },
                "cursor vanished on stationary unshiftlock frame {}",
                step
            );
        }

        // 3. Re-engaging Shift-Lock without moving mouse hides immediately again
        assert_eq!(
            det.evaluate(mk_sample(rc, true, cx, cy, false, tight_clip, 7200), 16, 16),
            CursorOverlayVisibility::Hide
        );

        // 4. ShowCursor(FALSE) -> ShowCursor(TRUE) (blank ArrowCursor) unlock path without ClipCursor
        det.reset();
        let mut s_sup = mk_sample(rc, true, cx, cy, false, full_screen_clip, 8000);
        s_sup.os_cursor_suppressed = true;
        // Engaging ShowCursor(FALSE) at center hides immediately
        assert_eq!(det.evaluate(s_sup, 16, 16), CursorOverlayVisibility::Hide);
        // Exiting Shift-Lock calls ShowCursor(TRUE) with blank custom HCURSOR (os_cursor_suppressed=false)
        // -> must reappear immediately on frame 1 with zero mouse movement and stay visible!
        for step in 0..15u64 {
            assert_eq!(
                det.evaluate(
                    mk_sample(rc, true, cx, cy, false, full_screen_clip, 8010 + step * 6),
                    16,
                    16,
                ),
                CursorOverlayVisibility::ShowAt {
                    win_x: cx - 16,
                    win_y: cy - 16,
                },
                "cursor vanished on ShowCursor(TRUE) unshiftlock frame {}",
                step
            );
        }
    }

    #[test]
    fn test_unfocused_hover_over_visible_roblox_keeps_animated_cursor_visible() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();

        // 1. Roblox unfocused & cursor is over another app (Chrome/Discord) -> Hide + idle backoff
        let mut away = mk_sample(rc, false, 400, 300, false, None, 9000);
        away.target_is_foreground = false;
        away.target_is_hovered = false;
        assert_eq!(det.evaluate(away, 16, 16), CursorOverlayVisibility::Hide);
        assert!(should_use_idle_backoff(away));

        // 2. User glides mouse back over the visible unfocused Roblox window (WM_SETCURSOR sets blank cursor)
        // -> overlay MUST appear smoothly at Monitor Hz even without clicking to focus!
        let mut hovering_unfocused = mk_sample(rc, true, 420, 310, false, None, 9050);
        hovering_unfocused.target_is_foreground = false;
        hovering_unfocused.target_is_hovered = true;
        assert_eq!(
            det.evaluate(hovering_unfocused, 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: 404,
                win_y: 294,
            }
        );
        assert!(!should_use_idle_backoff(hovering_unfocused));

        // 3. Hovering off unfocused Roblox onto another window hides immediately
        let mut left_again = mk_sample(rc, false, 420, 310, false, None, 9080);
        left_again.target_is_foreground = false;
        left_again.target_is_hovered = false;
        assert_eq!(det.evaluate(left_again, 16, 16), CursorOverlayVisibility::Hide);
        assert!(should_use_idle_backoff(left_again));
    }
}
