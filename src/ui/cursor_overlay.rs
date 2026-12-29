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

use crate::config::{AppConfig, CursorRole, CursorSlotConfig, CursorTheme};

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
    /// Decoded active cursor role from Roblox's current `HCURSOR` (`Normal`, `Hover`, `Grab`,
    /// `IBeam`, or `ShiftLock`) via zero-injection `4x4 A=2` role-tag classification.
    pub active_role: CursorRole,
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
#[derive(Debug, Clone)]
pub struct CursorLockDetector {
    consecutive_free_frames: u8,
    /// True when the previous frame was at exact screen center `(cx, cy)`.
    /// Stationary resting at center after Un-ShiftLock NEVER triggers center-lock;
    /// only a genuine leave-and-snap-back warp loop does.
    prev_at_center: bool,
    /// Countdown set ONLY on the transition from exact center -> small delta (<= 48 px);
    /// snapping back to exact center while > 0 proves a warp-based center lock.
    left_center_recently: u8,
    center_locked: bool,
    locked_by_tight_clip: bool,
    prev_os_cursor_suppressed: bool,
    prev_clip_rect: Option<ScreenRect>,
    last_frame_visible: bool,
    last_visible_pos: Option<(i32, i32)>,
    os_cursor_visible_since_ms: Option<u64>,
    rmb_release_grace_until_ms: Option<u64>,
    rmb_release_anchor: Option<(i32, i32)>,
    rbutton_mode: RButtonMode,
    /// Player suppresses the OS cursor via `ShowCursor(FALSE)` only during Shift-Lock/First-Person,
    /// whereas Studio Play-Solo suppresses it during normal free-cursor gameplay too; gate
    /// immediate center-suppression lock to Player so Studio cursors crossing center stay visible.
    allow_immediate_suppressed_center_lock: bool,
}

impl Default for CursorLockDetector {
    fn default() -> Self {
        Self::for_target(CursorOverlayTarget::Player)
    }
}

impl CursorLockDetector {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn for_target(target: CursorOverlayTarget) -> Self {
        Self {
            consecutive_free_frames: 0,
            prev_at_center: false,
            left_center_recently: 0,
            center_locked: false,
            locked_by_tight_clip: false,
            prev_os_cursor_suppressed: false,
            prev_clip_rect: None,
            last_frame_visible: false,
            last_visible_pos: None,
            os_cursor_visible_since_ms: None,
            rmb_release_grace_until_ms: None,
            rmb_release_anchor: None,
            rbutton_mode: RButtonMode::Released,
            allow_immediate_suppressed_center_lock: target == CursorOverlayTarget::Player,
        }
    }

    pub fn reset(&mut self) {
        self.consecutive_free_frames = 0;
        self.prev_at_center = false;
        self.left_center_recently = 0;
        self.center_locked = false;
        self.locked_by_tight_clip = false;
        self.prev_os_cursor_suppressed = false;
        self.prev_clip_rect = None;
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

        let custom_shiftlock_active =
            sample.active_role == CursorRole::ShiftLock && !sample.os_cursor_suppressed;

        if sample.rbutton_down {
            self.rmb_release_grace_until_ms = None;
            self.rmb_release_anchor = None;
            if matches!(self.rbutton_mode, RButtonMode::Released) {
                if (self.last_frame_visible && !self.center_locked) || custom_shiftlock_active {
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
            // Reset snap-back tracker on RMB release so releasing right-click near center never falsely locks.
            self.prev_at_center = false;
            self.left_center_recently = 0;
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

        // Custom ShiftLock sprite slot active (`MouseLockedCursor.png` carries our ShiftLock role tag
        // and Roblox has NOT suppressed the cursor via First-Person `ShowCursor(FALSE)`):
        // pin the custom ShiftLock sprite at the lock center instead of hiding it.
        if custom_shiftlock_active {
            let (sx, sy) = tight_clip_center.unwrap_or((sample.cursor_x, sample.cursor_y));
            self.center_locked = false;
            self.locked_by_tight_clip = false;
            self.consecutive_free_frames = 0;
            self.prev_at_center = true;
            self.left_center_recently = 0;
            self.last_frame_visible = true;
            self.last_visible_pos = Some((sx, sy));
            return CursorOverlayVisibility::ShowAt {
                win_x: sx - hotspot_px_x,
                win_y: sy - hotspot_px_y,
            };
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
            self.consecutive_free_frames = 0;
            self.prev_at_center = true;
            self.left_center_recently = 0;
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
                // Show the animated cursor immediately even before the user moves the mouse.
                self.locked_by_tight_clip = false;
                self.center_locked = false;
                self.consecutive_free_frames = 0;
                self.left_center_recently = 0;
            }
        }

        let (cx, cy) = sample.client_rect.center();
        let dx = (sample.cursor_x - cx).abs();
        let dy = (sample.cursor_y - cy).abs();
        let at_exact_center = dx <= 2 && dy <= 2;
        let outside_unlock_radius = dx > 12 || dy > 12;

        // Level-triggered suppression lock (Player only): whenever Roblox Player actively suppresses
        // the OS cursor (`ShowCursor(FALSE)` / `SetCursor(NULL)`) at center, stay hidden immediately.
        // Studio Play-Solo uses `ShowCursor(FALSE)` even during free-mouse play, so Studio relies on
        // `tight_clip` or leave-and-snap-back warp confirmation instead.
        if self.allow_immediate_suppressed_center_lock && sample.os_cursor_suppressed && at_exact_center
        {
            self.center_locked = true;
            self.prev_at_center = true;
            self.left_center_recently = 0;
            self.consecutive_free_frames = 0;
            self.last_frame_visible = false;
            return CursorOverlayVisibility::Hide;
        }

        // True snap-back warp detector ONLY: stationary resting at `(cx, cy)` (e.g., right after
        // Un-ShiftLock with zero mouse movement or hovering a centered UI button) NEVER locks.
        // Only a genuine leave-from-center (`prev_at_center -> small delta <= 48 px`) followed by
        // snapping back to exact center triggers `center_locked`.
        if at_exact_center {
            self.consecutive_free_frames = 0;
            if !self.prev_at_center && self.left_center_recently > 0 {
                self.center_locked = true;
                self.left_center_recently = 0;
            }
            self.prev_at_center = true;
        } else {
            if self.prev_at_center && dx <= 48 && dy <= 48 {
                self.left_center_recently = 3;
            } else if self.left_center_recently > 0 {
                if dx <= 48 && dy <= 48 {
                    self.left_center_recently -= 1;
                } else {
                    self.left_center_recently = 0;
                }
            }
            self.prev_at_center = false;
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

struct PreparedCursorSet {
    slots: [Option<PreparedCursorSprite>; 5],
}

impl PreparedCursorSet {
    fn resolve_role_idx(&self, role: CursorRole) -> Option<usize> {
        let idx = role.as_index();
        if self.slots[idx].is_some() {
            Some(idx)
        } else if self.slots[CursorRole::Normal.as_index()].is_some() {
            Some(CursorRole::Normal.as_index())
        } else {
            None
        }
    }

    fn max_dimensions(&self) -> (i32, i32) {
        let mut max_w = 0u32;
        let mut max_h = 0u32;
        for slot in self.slots.iter().flatten() {
            max_w = max_w.max(slot.width);
            max_h = max_h.max(slot.height);
        }
        if max_w == 0 || max_h == 0 {
            (32, 32)
        } else {
            (max_w as i32, max_h as i32)
        }
    }
}

/// Copies a top-down 32-bpp BGRA sprite `(src_w, src_h)` into the top-left region of
/// a reusable `(dst_w, dst_h)` top-down 32-bpp DIB pixel buffer.
pub(crate) fn blit_bgra_into_reusable_dib(
    src_bgra: &[u8],
    src_w: usize,
    src_h: usize,
    dst_bgra: &mut [u8],
    dst_w: usize,
    dst_h: usize,
) {
    let copy_w = src_w.min(dst_w);
    let copy_h = src_h.min(dst_h);
    if copy_w == 0 || copy_h == 0 {
        return;
    }
    let row_bytes = copy_w * 4;
    if src_w == dst_w && copy_h == src_h {
        let total = copy_h * row_bytes;
        if src_bgra.len() >= total && dst_bgra.len() >= total {
            dst_bgra[..total].copy_from_slice(&src_bgra[..total]);
        }
        return;
    }
    let src_stride = src_w * 4;
    let dst_stride = dst_w * 4;
    for y in 0..copy_h {
        let s_off = y * src_stride;
        let d_off = y * dst_stride;
        if s_off + row_bytes <= src_bgra.len() && d_off + row_bytes <= dst_bgra.len() {
            dst_bgra[d_off..d_off + row_bytes]
                .copy_from_slice(&src_bgra[s_off..s_off + row_bytes]);
        }
    }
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
#[allow(dead_code)]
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

/// Precomputes `(frame_ends_ms, total_cycle_ms)` cumulative animation deadlines once at sprite load
/// so VBlank frame selection avoids summing `frame_delays_ms` on every frame.
pub(crate) fn precompute_animation_deadlines(frame_delays_ms: &[u32]) -> (Vec<u64>, u64) {
    let mut frame_ends_ms = Vec::with_capacity(frame_delays_ms.len());
    let mut acc = 0u64;
    for &d in frame_delays_ms {
        acc = acc.saturating_add((d.max(20)) as u64);
        frame_ends_ms.push(acc);
    }
    (frame_ends_ms, acc)
}

/// Fast O(log N) animation frame lookup using precomputed cumulative deadlines.
pub(crate) fn frame_index_from_deadlines(
    now_ms: u64,
    frame_ends_ms: &[u64],
    total_cycle_ms: u64,
) -> usize {
    if frame_ends_ms.len() <= 1 || total_cycle_ms == 0 {
        return 0;
    }
    let offset = now_ms % total_cycle_ms;
    frame_ends_ms
        .partition_point(|&end| end <= offset)
        .min(frame_ends_ms.len() - 1)
}

const PID_CACHE_SLOTS: usize = 16;
const PID_CACHE_TTL_MS: u64 = 1500;
const PID_CACHE_FOREIGN_TTL_MS: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PidOwnershipOutcome {
    /// Target PID or sibling owned by this watcher (short 1.5s TTL).
    Owned,
    /// Roblox-family sibling PID currently owned by another watcher (short 1.5s TTL for fast failover).
    SiblingOwnedElsewhere,
    /// Unrelated non-Roblox executable (long 30s TTL).
    ForeignExe,
}

/// Fixed 16-entry TTL cache for `(pid, outcome, checked_at_ms)` lookups so alternating
/// foreground and hovered foreign PIDs never evict each other or trigger ToolHelp snapshot storms.
/// True foreign non-Roblox PIDs are cached for 30s; Roblox-family PIDs (both owned and
/// arbitration-deferred siblings) refresh after 1.5s.
#[derive(Debug, Clone)]
pub(crate) struct PidOwnershipCache {
    pid_cache: [(u32, PidOwnershipOutcome, u64); PID_CACHE_SLOTS],
    pid_cache_next: usize,
}

impl PidOwnershipCache {
    pub(crate) fn new() -> Self {
        Self {
            pid_cache: [(0, PidOwnershipOutcome::ForeignExe, 0); PID_CACHE_SLOTS],
            pid_cache_next: 0,
        }
    }

    pub(crate) fn lookup_or_compute_classified(
        &mut self,
        target_pid: u32,
        query_pid: u32,
        now_ms: u64,
        compute: impl FnOnce() -> PidOwnershipOutcome,
    ) -> bool {
        if query_pid == 0 {
            return false;
        }
        if query_pid == target_pid {
            return true;
        }
        for &(cached_pid, cached_outcome, checked_ms) in &self.pid_cache {
            if cached_pid == query_pid {
                let ttl = match cached_outcome {
                    PidOwnershipOutcome::Owned | PidOwnershipOutcome::SiblingOwnedElsewhere => {
                        PID_CACHE_TTL_MS
                    }
                    PidOwnershipOutcome::ForeignExe => PID_CACHE_FOREIGN_TTL_MS,
                };
                if now_ms.saturating_sub(checked_ms) < ttl {
                    return cached_outcome == PidOwnershipOutcome::Owned;
                }
                break;
            }
        }
        let outcome = compute();
        if let Some(slot) = self.pid_cache.iter_mut().find(|e| e.0 == query_pid) {
            *slot = (query_pid, outcome, now_ms);
        } else {
            self.pid_cache[self.pid_cache_next] = (query_pid, outcome, now_ms);
            self.pid_cache_next = (self.pid_cache_next + 1) % PID_CACHE_SLOTS;
        }
        outcome == PidOwnershipOutcome::Owned
    }

    #[cfg(test)]
    pub(crate) fn lookup_or_compute(
        &mut self,
        target_pid: u32,
        query_pid: u32,
        now_ms: u64,
        compute: impl FnOnce() -> bool,
    ) -> bool {
        self.lookup_or_compute_classified(target_pid, query_pid, now_ms, || {
            if compute() {
                PidOwnershipOutcome::Owned
            } else {
                PidOwnershipOutcome::ForeignExe
            }
        })
    }
}

pub(crate) const HOVER_CACHE_TTL_MS: u64 = 250;

/// Caches unfocused hover Z-order probes (`top_root_window_at_point`) across 50 ms `Idle50Ms`
/// sleeps with a 250 ms TTL, invalidating immediately on >2 px pointer movement, foreground HWND
/// switch, or destroyed cached root HWND.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HoverProbeCache {
    pub pt: (i32, i32),
    pub root: isize,
    pub fg_hwnd: isize,
    pub ms: u64,
    pub valid: bool,
}

impl HoverProbeCache {
    pub(crate) fn is_hit_with(
        &self,
        pt_x: i32,
        pt_y: i32,
        fg_hwnd: isize,
        now_ms: u64,
        is_window_valid: impl FnOnce(isize) -> bool,
    ) -> bool {
        self.valid
            && now_ms.saturating_sub(self.ms) < HOVER_CACHE_TTL_MS
            && self.fg_hwnd == fg_hwnd
            && (pt_x - self.pt.0).abs() <= 2
            && (pt_y - self.pt.1).abs() <= 2
            && (self.root == 0 || is_window_valid(self.root))
    }

    pub(crate) fn update(
        &mut self,
        pt_x: i32,
        pt_y: i32,
        fg_hwnd: isize,
        root: isize,
        now_ms: u64,
    ) {
        self.pt = (pt_x, pt_y);
        self.fg_hwnd = fg_hwnd;
        self.root = root;
        self.ms = now_ms;
        self.valid = true;
    }

    pub(crate) fn invalidate(&mut self) {
        self.valid = false;
    }
}

const HCURSOR_CACHE_SLOTS: usize = 8;

/// Fixed 8-entry LRU cache mapping Win32 `HCURSOR` handle values (`isize`) to classified
/// `ProbedHcursor` results so Normal <-> Hover <-> Grab <-> IBeam transitions perform zero
/// `GetIconInfo` / `GetBitmapBits` GDI churn.
#[derive(Debug, Clone)]
pub(crate) struct HcursorLruCache {
    entries: [(isize, ProbedHcursor); HCURSOR_CACHE_SLOTS],
    len: usize,
}

impl HcursorLruCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: [(0, ProbedHcursor::VisibleOsCursor); HCURSOR_CACHE_SLOTS],
            len: 0,
        }
    }

    pub(crate) fn lookup_or_probe(
        &mut self,
        h_val: isize,
        probe: impl FnOnce() -> ProbedHcursor,
    ) -> ProbedHcursor {
        for idx in 0..self.len {
            if self.entries[idx].0 == h_val {
                let entry = self.entries[idx];
                if idx > 0 {
                    self.entries.copy_within(0..idx, 1);
                    self.entries[0] = entry;
                }
                return entry.1;
            }
        }
        let probed = probe();
        let shift_end = if self.len < HCURSOR_CACHE_SLOTS {
            let old_len = self.len;
            self.len += 1;
            old_len
        } else {
            HCURSOR_CACHE_SLOTS - 1
        };
        if shift_end > 0 {
            self.entries.copy_within(0..shift_end, 1);
        }
        self.entries[0] = (h_val, probed);
        probed
    }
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

/// Computes DPI-scaled cursor pixel size for default auto-sized cursors (`size_px == 0`),
/// clamped to `16..=128` px so cursors remain crisp on 125%–250% PerMonitorV2 displays.
pub(crate) fn compute_dpi_scaled_cursor_px(base_px: u32, monitor_dpi: u32) -> u32 {
    let dpi = monitor_dpi.clamp(96, 480) as f64;
    ((base_px.max(1) as f64) * (dpi / 96.0))
        .round()
        .clamp(16.0, 128.0) as u32
}

fn config_has_auto_sized_cursor(config: &AppConfig, target: CursorOverlayTarget) -> bool {
    if config.cursor_theme != CursorTheme::Custom {
        return true;
    }
    let mut any_slot = false;
    for role in CursorRole::ALL {
        if let Some(slot) = config.effective_cursor_slot(role) {
            any_slot = true;
            if slot.size_px == 0 {
                return true;
            }
        }
    }
    !any_slot && target == CursorOverlayTarget::Studio && config.monitor_hz_cursor_overlay
}

fn build_prepared_sprite_from_asset(
    asset: &crate::mods::cursor_decoder::DecodedCursorAsset,
    slot: Option<&CursorSlotConfig>,
    monitor_dpi: u32,
) -> Option<PreparedCursorSprite> {
    if asset.frames.is_empty() {
        return None;
    }

    let mut scaled_frames: Vec<(u32, u32, Vec<u8>, i32, i32, u32)> =
        Vec::with_capacity(asset.frames.len());

    let explicit_px = slot.map(|s| s.size_px).unwrap_or(0);
    for frame in &asset.frames {
        let (raw_hx, raw_hy) = if let Some(s) = slot {
            crate::mods::cursor_decoder::resolve_hotspot_px(
                frame,
                s.hotspot_mode,
                s.hotspot_x,
                s.hotspot_y,
            )
        } else {
            (frame.width / 2, frame.height / 2)
        };
        let (mut sw, mut sh, mut rgba, mut hx, mut hy) =
            crate::mods::cursor_decoder::scale_cursor_frame(frame, raw_hx, raw_hy, explicit_px)
                .ok()?;

        // Auto-sized (`size_px == 0`) cursors scale cleanly with the active monitor's DPI up to 128px.
        if explicit_px == 0 && monitor_dpi > 96 {
            let base_max = sw.max(sh).max(1);
            let desired_max = compute_dpi_scaled_cursor_px(base_max, monitor_dpi);
            if desired_max != base_max {
                let scale = (desired_max as f64) / (base_max as f64);
                let nw = ((sw as f64) * scale).round().clamp(1.0, 128.0) as u32;
                let nh = ((sh as f64) * scale).round().clamp(1.0, 128.0) as u32;
                if let Some(img) = image::RgbaImage::from_raw(sw, sh, rgba.clone()) {
                    let filter = if nw > sw || nh > sh {
                        image::imageops::FilterType::Nearest
                    } else {
                        image::imageops::FilterType::Lanczos3
                    };
                    let resized = image::imageops::resize(&img, nw, nh, filter);
                    hx = ((hx as f64) * (nw as f64 / sw.max(1) as f64))
                        .round()
                        .clamp(0.0, (nw.saturating_sub(1)) as f64) as u32;
                    hy = ((hy as f64) * (nh as f64 / sh.max(1) as f64))
                        .round()
                        .clamp(0.0, (nh.saturating_sub(1)) as f64) as u32;
                    sw = nw;
                    sh = nh;
                    rgba = resized.into_raw();
                }
            }
        }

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

fn prepare_cursor_set_for_dpi(
    config: &AppConfig,
    target: CursorOverlayTarget,
    monitor_dpi: u32,
) -> Option<PreparedCursorSet> {
    use crate::mods::asset_manager::AssetModManager;

    let mut slots: [Option<PreparedCursorSprite>; 5] = [None, None, None, None, None];

    if config.cursor_theme == CursorTheme::Custom {
        for role in CursorRole::ALL {
            if let Some(slot_cfg) = config.effective_cursor_slot(role) {
                if let Ok((asset, _)) = AssetModManager::load_cursor_asset_for_slot(&slot_cfg) {
                    slots[role.as_index()] =
                        build_prepared_sprite_from_asset(&asset, Some(&slot_cfg), monitor_dpi);
                }
            }
        }
        // Studio Monitor-Hz fallback: if Custom theme left Normal blank, fall back to Roblox Default
        // for the Normal slot so Monitor-Hz mode still renders a pointer.
        if slots[CursorRole::Normal.as_index()].is_none()
            && target == CursorOverlayTarget::Studio
            && config.monitor_hz_cursor_overlay
        {
            let mut fallback = config.clone();
            fallback.cursor_theme = CursorTheme::Default;
            if let Ok((asset, _)) =
                AssetModManager::load_cursor_asset_for_preview_role(&fallback, CursorRole::Normal)
            {
                slots[CursorRole::Normal.as_index()] =
                    build_prepared_sprite_from_asset(&asset, None, monitor_dpi);
            }
        }
    } else if let Ok((asset, _)) =
        AssetModManager::load_cursor_asset_for_preview_role(config, CursorRole::Normal)
    {
        slots[CursorRole::Normal.as_index()] =
            build_prepared_sprite_from_asset(&asset, None, monitor_dpi);
    }

    if slots.iter().all(Option::is_none) {
        return None;
    }

    Some(PreparedCursorSet { slots })
}

/// Target Roblox process family tracked by an external Win32 cursor overlay instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorOverlayTarget {
    Studio,
    Player,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorSlotSig {
    pub path: Option<String>,
    pub file_meta: Option<(u64, u64)>,
    pub hotspot_mode: crate::config::CursorHotspotMode,
    pub hotspot_x_bits: u32,
    pub hotspot_y_bits: u32,
    pub size_px: u32,
    pub frame_index: usize,
}

/// Lightweight fingerprint of all cursor-related `AppConfig` fields + all 5 role slots' file metadata,
/// enabling live 2-second hot-reload in Player & Studio watchers without polling file contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorOverlayConfigSig {
    pub theme: crate::config::CursorTheme,
    pub active_theme_id: Option<String>,
    pub custom_path: Option<String>,
    pub custom_file_meta: Option<(u64, u64)>,
    pub hotspot_mode: crate::config::CursorHotspotMode,
    pub hotspot_x_bits: u32,
    pub hotspot_y_bits: u32,
    pub size_px: u32,
    pub frame_index: usize,
    pub slots: [Option<CursorSlotSig>; 5],
    pub monitor_hz_cursor_overlay: bool,
    pub apply_mods_to_studio: bool,
}

fn file_meta_sig(path: &std::path::Path) -> Option<(u64, u64)> {
    std::fs::metadata(path).ok().map(|m| {
        let secs = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        (m.len(), secs)
    })
}

pub fn cursor_overlay_config_signature(config: &AppConfig) -> CursorOverlayConfigSig {
    let custom_file_meta = config
        .custom_cursor_path
        .as_deref()
        .and_then(|p| file_meta_sig(std::path::Path::new(p)));

    let mut slots: [Option<CursorSlotSig>; 5] = [None, None, None, None, None];
    for role in CursorRole::ALL {
        if let Some(slot) = config.effective_cursor_slot(role) {
            let meta = slot.resolve_path().and_then(|p| file_meta_sig(&p));
            slots[role.as_index()] = Some(CursorSlotSig {
                path: slot.path,
                file_meta: meta,
                hotspot_mode: slot.hotspot_mode,
                hotspot_x_bits: slot.hotspot_x.to_bits(),
                hotspot_y_bits: slot.hotspot_y.to_bits(),
                size_px: slot.size_px,
                frame_index: slot.frame_index,
            });
        }
    }

    CursorOverlayConfigSig {
        theme: config.cursor_theme.clone(),
        active_theme_id: config.active_custom_cursor_theme_id.clone(),
        custom_path: config.custom_cursor_path.clone(),
        custom_file_meta,
        hotspot_mode: config.custom_cursor_hotspot_mode,
        hotspot_x_bits: config.custom_cursor_hotspot_x.to_bits(),
        hotspot_y_bits: config.custom_cursor_hotspot_y.to_bits(),
        size_px: config.custom_cursor_size_px,
        frame_index: config.custom_cursor_frame_index,
        slots,
        monitor_hz_cursor_overlay: config.monitor_hz_cursor_overlay,
        apply_mods_to_studio: config.apply_mods_to_studio,
    }
}

/// Classification result for an inspected Win32 `HCURSOR` bitmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbedHcursor {
    /// Real visible OS, Studio, or game cursor (`alpha > 3` or non-blank mask) -> hide overlay.
    VisibleOsCursor,
    /// Blank (`alpha == 0`) or invisible `4x4 A=2` OxideStrap role tag -> show overlay with `CursorRole`.
    BlankOrTagged(CursorRole),
}

/// Bit-exact classifier for Win32 `HCURSOR` bitmaps: distinguishes real visible cursors from
/// blank `1x1` cursors (`Normal`) and OxideStrap's invisible `4x4 A=2` role-tag cursors
/// (`Hover`, `Grab`, `IBeam`, `ShiftLock`) across both straight and premultiplied 32-bpp BGRA.
pub(crate) fn classify_cursor_bitmap(
    width: usize,
    mask_height: usize,
    mask_stride: usize,
    mask_bits: &[u8],
    color: Option<(usize, usize, usize, u16, &[u8])>,
) -> ProbedHcursor {
    if width == 0 || mask_height == 0 || mask_stride == 0 {
        return ProbedHcursor::VisibleOsCursor;
    }
    let min_row_bytes = (width + 7) / 8;
    if mask_stride < min_row_bytes {
        return ProbedHcursor::VisibleOsCursor;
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
                return ProbedHcursor::VisibleOsCursor;
            }
            let half = mask_height / 2;
            if row_bits_match(0, half, true) && row_bits_match(half, half, false) {
                ProbedHcursor::BlankOrTagged(CursorRole::Normal)
            } else {
                ProbedHcursor::VisibleOsCursor
            }
        }
        Some((cw, ch, cstride, cbpp, cbits)) => {
            if cw == 0 || ch == 0 || cstride == 0 {
                return ProbedHcursor::VisibleOsCursor;
            }
            if cbpp == 32 {
                let row_px_bytes = cw.saturating_mul(4);
                if cstride < row_px_bytes {
                    return ProbedHcursor::VisibleOsCursor;
                }
                let mut max_alpha = 0u8;
                let mut votes = [0u32; 8];
                for row in 0..ch {
                    let Some(base) = row.checked_mul(cstride) else {
                        return ProbedHcursor::VisibleOsCursor;
                    };
                    if base.saturating_add(row_px_bytes) > cbits.len() {
                        return ProbedHcursor::VisibleOsCursor;
                    }
                    for px in cbits[base..base + row_px_bytes].chunks_exact(4) {
                        let a = px[3];
                        if a > 3 {
                            return ProbedHcursor::VisibleOsCursor;
                        }
                        if a > max_alpha {
                            max_alpha = a;
                        }
                        if a >= 1 {
                            // Win32 32-bpp HBITMAP pixel order is BGRA: px[0]=B, px[1]=G, px[2]=R, px[3]=A.
                            let bits = ((px[2] > 0) as usize) << 2
                                | ((px[1] > 0) as usize) << 1
                                | ((px[0] > 0) as usize);
                            votes[bits] = votes[bits].saturating_add(1);
                        }
                    }
                }
                if max_alpha == 0 {
                    if row_bits_match(0, mask_height, true) {
                        return ProbedHcursor::BlankOrTagged(CursorRole::Normal);
                    }
                    return ProbedHcursor::VisibleOsCursor;
                }
                // 1 <= max_alpha <= 3: invisible role tag (Win32 ignores AND mask for 32-bpp ARGB cursors).
                let mut best_bits = 0usize;
                let mut best_votes = 0u32;
                for bits in 1..8usize {
                    if votes[bits] > best_votes {
                        best_votes = votes[bits];
                        best_bits = bits;
                    }
                }
                let role = match best_bits {
                    0b010 => CursorRole::Hover,
                    0b001 => CursorRole::Grab,
                    0b110 => CursorRole::IBeam,
                    0b011 => CursorRole::ShiftLock,
                    _ => CursorRole::Normal,
                };
                ProbedHcursor::BlankOrTagged(role)
            } else {
                if !row_bits_match(0, mask_height, true) {
                    return ProbedHcursor::VisibleOsCursor;
                }
                let row_px_bytes = ((cw.saturating_mul(cbpp as usize)) + 7) / 8;
                if row_px_bytes == 0 || cstride < row_px_bytes {
                    return ProbedHcursor::VisibleOsCursor;
                }
                for row in 0..ch {
                    let Some(base) = row.checked_mul(cstride) else {
                        return ProbedHcursor::VisibleOsCursor;
                    };
                    if base.saturating_add(row_px_bytes) > cbits.len() {
                        return ProbedHcursor::VisibleOsCursor;
                    }
                    if cbits[base..base + row_px_bytes].iter().any(|&b| b != 0) {
                        return ProbedHcursor::VisibleOsCursor;
                    }
                }
                ProbedHcursor::BlankOrTagged(CursorRole::Normal)
            }
        }
    }
}

/// Bit-exact detector for transparent/blank Win32 `HCURSOR` bitmaps (handles WORD-padded
/// non-16px-aligned `1x1` blank cursors as well as standard 32x32 monochrome & 32-bpp ARGB cursors).
#[allow(dead_code)]
pub(crate) fn is_cursor_mask_and_color_blank(
    width: usize,
    mask_height: usize,
    mask_stride: usize,
    mask_bits: &[u8],
    color: Option<(usize, usize, usize, u16, &[u8])>,
) -> bool {
    matches!(
        classify_cursor_bitmap(width, mask_height, mask_stride, mask_bits, color),
        ProbedHcursor::BlankOrTagged(_)
    )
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
            let initial_dpi = win32_overlay::detect_system_dpi();
            let cursor_set = prepare_cursor_set_for_dpi(config, target, initial_dpi)?;
            let config_clone = config.clone();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_clone = Arc::clone(&stop);
            let worker = std::thread::Builder::new()
                .name("oxidestrap-cursor-overlay".to_string())
                .spawn(move || {
                    win32_overlay::run_overlay_loop(
                        target_pid,
                        target,
                        config_clone,
                        cursor_set,
                        initial_dpi,
                        stop_clone,
                    );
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

const SUSTAINED_HIDDEN_BACKOFF_MS: u64 = 250;
const SUSTAINED_OS_CURSOR_VISIBLE_BACKOFF_MS: u64 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayPacingMode {
    /// Normal Monitor-Hz DwmFlush pacing.
    MonitorHz,
    /// Low-CPU 12 ms sleep during sustained foreground hidden states while OS cursor is still
    /// hidden/suppressed (e.g. continuous First-Person / Shift-Lock) after >= 250 ms hidden with RMB released.
    SustainedHidden12Ms,
    /// Deeper 35 ms sleep during sustained Studio Edit Mode / UI navigation where target is active,
    /// overlay is hidden, and `!os_cursor_hidden && !os_cursor_suppressed` continuously for > 500 ms.
    SustainedVisibleOsCursor35Ms,
    /// Idle 50 ms backoff when target is unfocused, not hovered, or minimized.
    Idle50Ms,
}

/// Selects the wait mode for the overlay render loop while keeping ShiftLock -> Un-ShiftLock and
/// right-click transitions strictly at MonitorHz / 12 ms fast-wake.
pub(crate) fn select_overlay_pacing_mode(
    sample: CursorFrameSample,
    currently_visible: bool,
    hidden_since_ms: &mut Option<u64>,
    visible_os_since_ms: &mut Option<u64>,
) -> OverlayPacingMode {
    if should_use_idle_backoff(sample) {
        *hidden_since_ms = None;
        *visible_os_since_ms = None;
        return OverlayPacingMode::Idle50Ms;
    }
    if !currently_visible && !sample.rbutton_down {
        let since = *hidden_since_ms.get_or_insert(sample.now_ms);
        if !sample.os_cursor_hidden && !sample.os_cursor_suppressed {
            let vis_since = *visible_os_since_ms.get_or_insert(sample.now_ms);
            if sample.now_ms.saturating_sub(vis_since) > SUSTAINED_OS_CURSOR_VISIBLE_BACKOFF_MS {
                return OverlayPacingMode::SustainedVisibleOsCursor35Ms;
            }
        } else {
            *visible_os_since_ms = None;
        }
        if sample.now_ms.saturating_sub(since) >= SUSTAINED_HIDDEN_BACKOFF_MS {
            return OverlayPacingMode::SustainedHidden12Ms;
        }
    } else {
        *hidden_since_ms = None;
        *visible_os_since_ms = None;
    }
    OverlayPacingMode::MonitorHz
}

#[cfg(windows)]
mod win32_overlay {
    use super::*;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        CloseHandle, FreeLibrary, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, POINT, RECT,
        SIZE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
        GetBitmapBits, GetObjectW, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LoadLibraryW,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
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
        fn IsWindow(hWnd: HWND) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
        fn GetCurrentThread() -> HANDLE;
        fn SetThreadPriority(hThread: HANDLE, nPriority: i32) -> i32;
        fn QueryFullProcessImageNameW(
            hProcess: HANDLE,
            dwFlags: u32,
            lpExeName: *mut u16,
            lpdwSize: *mut u32,
        ) -> i32;
    }

    /// O(1) executable basename check via `QueryFullProcessImageNameW` so foreign foreground/hovered
    /// windows immediately return `Some(false)` without taking a global `TH32CS_SNAPPROCESS` snapshot.
    unsafe fn query_pid_matches_target_exe(
        query_pid: u32,
        target: CursorOverlayTarget,
    ) -> Option<bool> {
        if query_pid == 0 || query_pid == 4 {
            return Some(false);
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, query_pid);
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return None;
        }
        let wide = &buf[..(len as usize).min(buf.len())];
        let basename = match wide
            .iter()
            .rposition(|&c| c == b'\\' as u16 || c == b'/' as u16)
        {
            Some(idx) => &wide[idx + 1..],
            None => wide,
        };
        let expected = match target {
            CursorOverlayTarget::Studio => b"RobloxStudioBeta.exe".as_slice(),
            CursorOverlayTarget::Player => b"RobloxPlayerBeta.exe".as_slice(),
        };
        let matches = basename.len() == expected.len()
            && basename
                .iter()
                .zip(expected.iter())
                .all(|(&w, &b)| w <= 0x7F && (w as u8).eq_ignore_ascii_case(&b));
        Some(matches)
    }

    const VK_RBUTTON: i32 = 0x02;
    const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
    const OVERLAY_CLASS_NAME: &str = "OxideStrapMonitorHzCursorWnd";
    const MMCSS_IDLE_RELEASE_MS: u64 = 1000;

    type AvSetMmThreadCharacteristicsWFn =
        unsafe extern "system" fn(task_name: *const u16, task_index: *mut u32) -> HANDLE;
    type AvRevertMmThreadCharacteristicsFn = unsafe extern "system" fn(avrt_handle: HANDLE) -> i32;

    /// Elevates ONLY the overlay render thread priority, explicitly opts out of thread EcoQoS
    /// (so E-core throttling never degrades cursor smoothness), and dynamically manages MMCSS
    /// "Window Manager" registration (releasing after >1s idle and re-acquiring immediately on wake).
    struct OverlayThreadPriorityGuard {
        hmod: windows_sys::Win32::Foundation::HMODULE,
        avrt_handle: HANDLE,
        set_fn: Option<AvSetMmThreadCharacteristicsWFn>,
        revert_fn: Option<AvRevertMmThreadCharacteristicsFn>,
    }

    impl OverlayThreadPriorityGuard {
        unsafe fn enter() -> Self {
            crate::launcher::process::set_current_thread_eco_qos(false);
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);

            let dll_w: Vec<u16> = "avrt.dll\0".encode_utf16().collect();
            let hmod = LoadLibraryW(dll_w.as_ptr());
            if hmod.is_null() {
                return Self {
                    hmod: std::ptr::null_mut(),
                    avrt_handle: std::ptr::null_mut(),
                    set_fn: None,
                    revert_fn: None,
                };
            }

            let set_proc = GetProcAddress(hmod, b"AvSetMmThreadCharacteristicsW\0".as_ptr());
            let revert_proc = GetProcAddress(hmod, b"AvRevertMmThreadCharacteristics\0".as_ptr());
            let (Some(set_p), Some(rev_p)) = (set_proc, revert_proc) else {
                FreeLibrary(hmod);
                return Self {
                    hmod: std::ptr::null_mut(),
                    avrt_handle: std::ptr::null_mut(),
                    set_fn: None,
                    revert_fn: None,
                };
            };

            let set_fn: AvSetMmThreadCharacteristicsWFn = std::mem::transmute(set_p);
            let revert_fn: AvRevertMmThreadCharacteristicsFn = std::mem::transmute(rev_p);
            let mut guard = Self {
                hmod,
                avrt_handle: std::ptr::null_mut(),
                set_fn: Some(set_fn),
                revert_fn: Some(revert_fn),
            };
            guard.ensure_mmcss_active();
            if guard.avrt_handle.is_null() {
                FreeLibrary(guard.hmod);
                guard.hmod = std::ptr::null_mut();
                guard.set_fn = None;
                guard.revert_fn = None;
            }
            guard
        }

        unsafe fn ensure_mmcss_active(&mut self) {
            if !self.avrt_handle.is_null() {
                return;
            }
            if let Some(set_fn) = self.set_fn {
                let task_w: [u16; 15] = [
                    b'W' as u16, b'i' as u16, b'n' as u16, b'd' as u16, b'o' as u16, b'w' as u16,
                    b' ' as u16, b'M' as u16, b'a' as u16, b'n' as u16, b'a' as u16, b'g' as u16,
                    b'e' as u16, b'r' as u16, 0,
                ];
                let mut task_index: u32 = 0;
                let h = set_fn(task_w.as_ptr(), &mut task_index);
                if !h.is_null() {
                    self.avrt_handle = h;
                }
            }
        }

        unsafe fn release_mmcss(&mut self) {
            if !self.avrt_handle.is_null() {
                if let Some(revert) = self.revert_fn {
                    let _ = revert(self.avrt_handle);
                }
                self.avrt_handle = std::ptr::null_mut();
            }
        }
    }

    impl Drop for OverlayThreadPriorityGuard {
        fn drop(&mut self) {
            unsafe {
                self.release_mmcss();
                if !self.hmod.is_null() {
                    FreeLibrary(self.hmod);
                    self.hmod = std::ptr::null_mut();
                }
            }
        }
    }

    type GetDpiForWindowFn = unsafe extern "system" fn(hwnd: HWND) -> u32;
    type GetDpiForSystemFn = unsafe extern "system" fn() -> u32;

    pub(super) fn detect_system_dpi() -> u32 {
        unsafe {
            let user32_w: Vec<u16> = "user32.dll\0".encode_utf16().collect();
            let hmod = GetModuleHandleW(user32_w.as_ptr());
            if !hmod.is_null() {
                if let Some(p) = GetProcAddress(hmod, b"GetDpiForSystem\0".as_ptr()) {
                    let f: GetDpiForSystemFn = std::mem::transmute(p);
                    let dpi = f();
                    if (96..=480).contains(&dpi) {
                        return dpi;
                    }
                }
            }
            96
        }
    }

    unsafe fn resolve_get_dpi_for_window() -> Option<GetDpiForWindowFn> {
        let user32_w: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let hmod = GetModuleHandleW(user32_w.as_ptr());
        if hmod.is_null() {
            return None;
        }
        GetProcAddress(hmod, b"GetDpiForWindow\0".as_ptr()).map(|p| std::mem::transmute(p))
    }

    /// Caches `HCURSOR` role/transparency checks, multi-PID ownership lookups, client rects,
    /// per-window DPI, and unfocused hover Z-order probes so steady-state frames avoid GDI
    /// allocations, ToolHelp snapshots, and redundant DWM ALPC IPCs.
    struct StudioCursorProbeCache {
        target: CursorOverlayTarget,
        pid_cache: super::PidOwnershipCache,
        hcursor_cache: super::HcursorLruCache,
        mask_buf: Vec<u8>,
        color_buf: Vec<u8>,
        cached_client_rect_hwnd: isize,
        cached_client_rect: ScreenRect,
        cached_client_rect_ms: u64,
        cached_window_dpi: u32,
        get_dpi_for_window: Option<GetDpiForWindowFn>,
        hover_cache: super::HoverProbeCache,
    }

    impl StudioCursorProbeCache {
        fn new(target: CursorOverlayTarget, initial_dpi: u32) -> Self {
            Self {
                target,
                pid_cache: super::PidOwnershipCache::new(),
                hcursor_cache: super::HcursorLruCache::new(),
                mask_buf: Vec::new(),
                color_buf: Vec::new(),
                cached_client_rect_hwnd: 0,
                cached_client_rect: ScreenRect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                cached_client_rect_ms: 0,
                cached_window_dpi: initial_dpi,
                get_dpi_for_window: unsafe { resolve_get_dpi_for_window() },
                hover_cache: super::HoverProbeCache::default(),
            }
        }

        unsafe fn is_target_or_sibling_pid(
            &mut self,
            target_pid: u32,
            query_pid: u32,
            now_ms: u64,
        ) -> bool {
            let target = self.target;
            self.pid_cache
                .lookup_or_compute_classified(target_pid, query_pid, now_ms, || {
                    if query_pid_matches_target_exe(query_pid, target) == Some(false) {
                        return super::PidOwnershipOutcome::ForeignExe;
                    }
                    let family_pids = match target {
                        CursorOverlayTarget::Studio => {
                            crate::launcher::process::find_roblox_studio_pids()
                        }
                        CursorOverlayTarget::Player => crate::launcher::process::find_roblox_pids(),
                    };
                    let query_has_own_watcher = family_pids.contains(&query_pid)
                        && crate::launcher::process::is_watcher_running(query_pid);
                    let min_watched = family_pids
                        .iter()
                        .copied()
                        .filter(|&pid| {
                            pid == target_pid || crate::launcher::process::is_watcher_running(pid)
                        })
                        .min();
                    if super::should_watcher_own_foreground_pid(
                        target_pid,
                        query_pid,
                        &family_pids,
                        query_has_own_watcher,
                        min_watched,
                    ) {
                        super::PidOwnershipOutcome::Owned
                    } else if family_pids.contains(&query_pid) {
                        super::PidOwnershipOutcome::SiblingOwnedElsewhere
                    } else {
                        super::PidOwnershipOutcome::ForeignExe
                    }
                })
        }

        /// Returns `(os_cursor_hidden, os_cursor_suppressed, active_role)`.
        unsafe fn probe_os_cursor_state(&mut self) -> (bool, bool, CursorRole) {
            let mut ci: CURSORINFO = std::mem::zeroed();
            ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
            if GetCursorInfo(&mut ci) == 0 {
                return (false, false, CursorRole::Normal);
            }
            if (ci.flags & CURSOR_SHOWING) == 0 || ci.hCursor.is_null() {
                return (true, true, CursorRole::Normal);
            }
            let h_val = ci.hCursor as isize;
            let mask_buf = &mut self.mask_buf;
            let color_buf = &mut self.color_buf;
            let probed = self.hcursor_cache.lookup_or_probe(h_val, || {
                inspect_hcursor_role(ci.hCursor, mask_buf, color_buf)
            });
            match probed {
                ProbedHcursor::VisibleOsCursor => (false, false, CursorRole::Normal),
                ProbedHcursor::BlankOrTagged(role) => (true, false, role),
            }
        }
    }

    /// Classifies an `HCURSOR` handle into `VisibleOsCursor` vs `BlankOrTagged(role)` while
    /// reusing caller scratch buffers and freeing all temporary GDI bitmaps immediately.
    unsafe fn inspect_hcursor_role(
        hcursor: HCURSOR,
        mask_buf: &mut Vec<u8>,
        color_buf: &mut Vec<u8>,
    ) -> ProbedHcursor {
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hcursor, &mut ii) == 0 {
            return ProbedHcursor::VisibleOsCursor;
        }
        let mut result = ProbedHcursor::VisibleOsCursor;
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
                    mask_buf.resize(total_bytes, 0);
                    let got = GetBitmapBits(
                        ii.hbmMask,
                        total_bytes as i32,
                        mask_buf.as_mut_ptr() as *mut core::ffi::c_void,
                    );
                    if got as usize == total_bytes && bm.bmWidth > 0 {
                        if ii.hbmColor.is_null() {
                            result = super::classify_cursor_bitmap(
                                bm.bmWidth as usize,
                                bm.bmHeight as usize,
                                bm.bmWidthBytes as usize,
                                &mask_buf[..total_bytes],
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
                                    color_buf.resize(c_bytes, 0);
                                    let cgot = GetBitmapBits(
                                        ii.hbmColor,
                                        c_bytes as i32,
                                        color_buf.as_mut_ptr() as *mut core::ffi::c_void,
                                    );
                                    if cgot as usize == c_bytes {
                                        result = super::classify_cursor_bitmap(
                                            bm.bmWidth as usize,
                                            bm.bmHeight as usize,
                                            bm.bmWidthBytes as usize,
                                            &mask_buf[..total_bytes],
                                            Some((
                                                cbm.bmWidth as usize,
                                                cbm.bmHeight as usize,
                                                cbm.bmWidthBytes as usize,
                                                cbm.bmBitsPixel,
                                                &color_buf[..c_bytes],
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
        result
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
                    if !is_clickthrough {
                        let mut wr: RECT = std::mem::zeroed();
                        if GetWindowRect(cur, &mut wr) != 0
                            && pt.x >= wr.left
                            && pt.x < wr.right
                            && pt.y >= wr.top
                            && pt.y < wr.bottom
                        {
                            let mut cloaked: u32 = 0;
                            let is_cloaked = DwmGetWindowAttribute(
                                cur,
                                DWMWA_CLOAKED as u32,
                                &mut cloaked as *mut u32 as *mut core::ffi::c_void,
                                std::mem::size_of::<u32>() as u32,
                            ) == 0
                                && cloaked != 0;
                            if !is_cloaked {
                                hit = cur;
                                break;
                            }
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
    ) -> (CursorFrameSample, Option<u32>) {
        let now_ms = GetTickCount64();
        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);

        let fg = GetForegroundWindow();
        let mut fg_pid: u32 = 0;
        if !fg.is_null() {
            GetWindowThreadProcessId(fg, &mut fg_pid);
        }
        let target_is_foreground =
            !fg.is_null() && probe_cache.is_target_or_sibling_pid(target_pid, fg_pid, now_ms);

        let mut target_is_hovered = false;
        let fg_val = fg as isize;
        let active_hwnd = if target_is_foreground {
            probe_cache.hover_cache.invalidate();
            fg
        } else {
            let hover_hit_valid = probe_cache
                .hover_cache
                .is_hit_with(pt.x, pt.y, fg_val, now_ms, |root| {
                    IsWindow(root as HWND) != 0
                });
            let hover_root = if hover_hit_valid {
                probe_cache.hover_cache.root as HWND
            } else {
                let root = top_root_window_at_point(pt, overlay_hwnd);
                probe_cache
                    .hover_cache
                    .update(pt.x, pt.y, fg_val, root as isize, now_ms);
                root
            };
            if !hover_root.is_null() && IsIconic(hover_root) == 0 {
                let mut hover_pid: u32 = 0;
                GetWindowThreadProcessId(hover_root, &mut hover_pid);
                if probe_cache.is_target_or_sibling_pid(target_pid, hover_pid, now_ms) {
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

        let (os_cursor_hidden, os_cursor_suppressed, active_role) = if target_active {
            probe_cache.probe_os_cursor_state()
        } else {
            (false, false, CursorRole::Normal)
        };

        let mut active_dpi: Option<u32> = None;
        let client_rect = if target_active && !active_hwnd.is_null() {
            let hwnd_val = active_hwnd as isize;
            if probe_cache.cached_client_rect_hwnd == hwnd_val
                && now_ms.saturating_sub(probe_cache.cached_client_rect_ms) < 100
            {
                active_dpi = Some(probe_cache.cached_window_dpi);
                probe_cache.cached_client_rect
            } else {
                let mut rect = ScreenRect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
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
                        rect = ScreenRect {
                            left: tl.x,
                            top: tl.y,
                            right: br.x,
                            bottom: br.y,
                        };
                    }
                }
                if let Some(get_dpi) = probe_cache.get_dpi_for_window {
                    let d = get_dpi(active_hwnd);
                    if (96..=480).contains(&d) {
                        probe_cache.cached_window_dpi = d;
                    }
                }
                active_dpi = Some(probe_cache.cached_window_dpi);
                probe_cache.cached_client_rect_hwnd = hwnd_val;
                probe_cache.cached_client_rect = rect;
                probe_cache.cached_client_rect_ms = now_ms;
                rect
            }
        } else {
            probe_cache.cached_client_rect_hwnd = 0;
            ScreenRect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            }
        };

        let (rbutton_down, clip_rect) = if target_active {
            // Gate right-button orbit tracking on foreground ownership so hovering an unfocused
            // Roblox window while right-clicking in another app never triggers RMB anchoring.
            let rbtn = target_is_foreground && (GetAsyncKeyState(VK_RBUTTON) as u16 & 0x8000) != 0;
            let mut clip_rc: RECT = std::mem::zeroed();
            let clip = if GetClipCursor(&mut clip_rc) != 0 {
                Some(ScreenRect {
                    left: clip_rc.left,
                    top: clip_rc.top,
                    right: clip_rc.right,
                    bottom: clip_rc.bottom,
                })
            } else {
                None
            };
            (rbtn, clip)
        } else {
            (false, None)
        };

        (
            CursorFrameSample {
                target_is_foreground,
                target_is_hovered,
                target_is_minimized,
                os_cursor_hidden,
                os_cursor_suppressed,
                active_role,
                client_rect,
                cursor_x: pt.x,
                cursor_y: pt.y,
                rbutton_down,
                clip_rect,
                now_ms,
            },
            active_dpi,
        )
    }

    struct RoleFrameMeta {
        width: i32,
        height: i32,
        frame_ends_ms: Vec<u64>,
        total_cycle_ms: u64,
    }

    fn build_role_meta(cursor_set: &PreparedCursorSet) -> [Option<RoleFrameMeta>; 5] {
        let mut role_meta: [Option<RoleFrameMeta>; 5] = [None, None, None, None, None];
        for (role_idx, maybe_sprite) in cursor_set.slots.iter().enumerate() {
            let Some(sprite) = maybe_sprite else {
                continue;
            };
            if sprite.frames.is_empty() {
                continue;
            }
            let delays: Vec<u32> = sprite.frames.iter().map(|f| f.delay_ms).collect();
            let (frame_ends_ms, total_cycle_ms) = super::precompute_animation_deadlines(&delays);
            role_meta[role_idx] = Some(RoleFrameMeta {
                width: sprite.width as i32,
                height: sprite.height as i32,
                frame_ends_ms,
                total_cycle_ms,
            });
        }
        role_meta
    }

    unsafe fn create_reusable_dib(
        mem_dc: HDC,
        dib_w: i32,
        dib_h: i32,
    ) -> Option<(HBITMAP, *mut core::ffi::c_void)> {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: dib_w,
                biHeight: -dib_h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: (dib_w * dib_h * 4) as u32,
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
            if !hbmp.is_null() {
                DeleteObject(hbmp as _);
            }
            return None;
        }
        Some((hbmp, dib_bits))
    }

    pub(super) fn run_overlay_loop(
        target_pid: u32,
        target: CursorOverlayTarget,
        config: AppConfig,
        mut cursor_set: PreparedCursorSet,
        initial_dpi: u32,
        stop: Arc<AtomicBool>,
    ) {
        unsafe {
            let mut priority_guard = OverlayThreadPriorityGuard::enter();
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

            let (mut dib_w, mut dib_h) = cursor_set.max_dimensions();
            let hwnd = CreateWindowExW(
                ex_style,
                class_w.as_ptr(),
                title_w.as_ptr(),
                WS_POPUP,
                0,
                0,
                dib_w,
                dib_h,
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

            let mut role_meta = build_role_meta(&cursor_set);
            if role_meta.iter().all(Option::is_none) {
                DeleteDC(mem_dc);
                DestroyWindow(hwnd);
                return;
            }

            // Single reusable top-down 32-bpp DIB (eliminates up to 300 GDI HBITMAPs and 2x BGRA RAM).
            let Some((mut hbmp, mut dib_bits)) = create_reusable_dib(mem_dc, dib_w, dib_h) else {
                DeleteDC(mem_dc);
                DestroyWindow(hwnd);
                return;
            };
            let old_bmp = SelectObject(mem_dc, hbmp as _);
            let mut dib_byte_len = (dib_w as usize) * (dib_h as usize) * 4;
            let mut uploaded_slot_frame: Option<(usize, usize)> = None;
            let mut current_dpi = initial_dpi;
            let has_auto_sized = super::config_has_auto_sized_cursor(&config, target);

            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let pt_src = POINT { x: 0, y: 0 };

            let pacer = DwmPacer::load();
            let mut probe_cache = StudioCursorProbeCache::new(target, initial_dpi);
            let mut detector = CursorLockDetector::for_target(target);
            let mut currently_visible = false;
            let mut hidden_since_ms: Option<u64> = None;
            let mut visible_os_since_ms: Option<u64> = None;
            let mut idle_since_ms: Option<u64> = None;
            let mut last_pos: Option<(i32, i32)> = None;
            let mut last_topmost_ms: u64 = 0;

            let pace_frame = |sample: CursorFrameSample,
                              currently_visible: bool,
                              hidden_since_ms: &mut Option<u64>,
                              visible_os_since_ms: &mut Option<u64>,
                              idle_since_ms: &mut Option<u64>,
                              priority_guard: &mut OverlayThreadPriorityGuard| {
                let mode = super::select_overlay_pacing_mode(
                    sample,
                    currently_visible,
                    hidden_since_ms,
                    visible_os_since_ms,
                );
                match mode {
                    super::OverlayPacingMode::Idle50Ms => {
                        let since = *idle_since_ms.get_or_insert(sample.now_ms);
                        if sample.now_ms.saturating_sub(since) > MMCSS_IDLE_RELEASE_MS {
                            priority_guard.release_mmcss();
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    super::OverlayPacingMode::SustainedVisibleOsCursor35Ms => {
                        if idle_since_ms.take().is_some() {
                            priority_guard.ensure_mmcss_active();
                        }
                        std::thread::sleep(Duration::from_millis(35));
                    }
                    super::OverlayPacingMode::SustainedHidden12Ms => {
                        if idle_since_ms.take().is_some() {
                            priority_guard.ensure_mmcss_active();
                        }
                        std::thread::sleep(Duration::from_millis(12));
                    }
                    super::OverlayPacingMode::MonitorHz => {
                        if idle_since_ms.take().is_some() {
                            priority_guard.ensure_mmcss_active();
                        }
                        pacer.wait_vblank();
                    }
                }
            };

            while !stop.load(Ordering::Relaxed) {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                let (sample, active_dpi_opt) = sample_frame(target_pid, hwnd, &mut probe_cache);

                // Rebuild auto-sized cursor sprites cleanly when moving Roblox/Studio across monitors with different DPI.
                if let Some(new_dpi) = active_dpi_opt {
                    if new_dpi != current_dpi {
                        current_dpi = new_dpi;
                        if has_auto_sized {
                            if let Some(new_set) =
                                super::prepare_cursor_set_for_dpi(&config, target, new_dpi)
                            {
                                let new_meta = build_role_meta(&new_set);
                                if new_meta.iter().any(Option::is_some) {
                                    let (new_w, new_h) = new_set.max_dimensions();
                                    let dib_ready = if (new_w, new_h) != (dib_w, dib_h) {
                                        if let Some((new_hbmp, new_bits)) =
                                            create_reusable_dib(mem_dc, new_w, new_h)
                                        {
                                            SelectObject(mem_dc, new_hbmp as _);
                                            DeleteObject(hbmp as _);
                                            hbmp = new_hbmp;
                                            dib_bits = new_bits;
                                            dib_w = new_w;
                                            dib_h = new_h;
                                            dib_byte_len =
                                                (new_w as usize) * (new_h as usize) * 4;
                                            true
                                        } else {
                                            false
                                        }
                                    } else {
                                        true
                                    };
                                    if dib_ready {
                                        cursor_set = new_set;
                                        role_meta = new_meta;
                                        uploaded_slot_frame = None;
                                        last_pos = None;
                                    }
                                }
                            }
                        }
                    }
                }

                let resolved = cursor_set
                    .resolve_role_idx(sample.active_role)
                    .and_then(|idx| {
                        let sprite = cursor_set.slots[idx].as_ref()?;
                        let meta = role_meta[idx].as_ref()?;
                        Some((idx, sprite, meta))
                    });

                let Some((role_idx, sprite, meta)) = resolved else {
                    let _ = detector.evaluate(sample, 0, 0);
                    if currently_visible {
                        ShowWindow(hwnd, SW_HIDE);
                        currently_visible = false;
                        last_pos = None;
                    }
                    pace_frame(
                        sample,
                        currently_visible,
                        &mut hidden_since_ms,
                        &mut visible_os_since_ms,
                        &mut idle_since_ms,
                        &mut priority_guard,
                    );
                    continue;
                };

                let active_frame_idx = if sprite.frames.len() > 1 {
                    super::frame_index_from_deadlines(
                        sample.now_ms,
                        &meta.frame_ends_ms,
                        meta.total_cycle_ms,
                    )
                } else {
                    0
                };
                let cur_frame = &sprite.frames[active_frame_idx];

                match detector.evaluate(sample, cur_frame.hotspot_x, cur_frame.hotspot_y) {
                    CursorOverlayVisibility::ShowAt { win_x, win_y } => {
                        let pt_dst = POINT { x: win_x, y: win_y };
                        let needs_upload = uploaded_slot_frame != Some((role_idx, active_frame_idx));
                        if needs_upload {
                            let dib_slice =
                                std::slice::from_raw_parts_mut(dib_bits as *mut u8, dib_byte_len);
                            super::blit_bgra_into_reusable_dib(
                                &cur_frame.bgra,
                                meta.width as usize,
                                meta.height as usize,
                                dib_slice,
                                dib_w as usize,
                                dib_h as usize,
                            );
                            let sz = SIZE {
                                cx: meta.width,
                                cy: meta.height,
                            };
                            let ok = UpdateLayeredWindow(
                                hwnd,
                                std::ptr::null_mut(),
                                &pt_dst,
                                &sz,
                                mem_dc,
                                &pt_src,
                                0,
                                &blend,
                                ULW_ALPHA,
                            ) != 0;
                            if ok {
                                uploaded_slot_frame = Some((role_idx, active_frame_idx));
                                last_pos = Some((win_x, win_y));
                            }
                        } else if last_pos != Some((win_x, win_y)) {
                            // Zero-copy DWM move BEFORE showing (prevents 1-frame flash at stale hidden coords)
                            let ok = UpdateLayeredWindow(
                                hwnd,
                                std::ptr::null_mut(),
                                &pt_dst,
                                std::ptr::null(),
                                std::ptr::null_mut(),
                                std::ptr::null(),
                                0,
                                std::ptr::null(),
                                0,
                            ) != 0;
                            if ok {
                                last_pos = Some((win_x, win_y));
                            } else {
                                // Reset upload latch so static cursors recover on the next frame
                                uploaded_slot_frame = None;
                                last_pos = None;
                            }
                        }
                        if uploaded_slot_frame.is_some() {
                            if !currently_visible {
                                SetWindowPos(
                                    hwnd,
                                    HWND_TOPMOST,
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
                                );
                                currently_visible = true;
                                last_topmost_ms = sample.now_ms;
                            } else if sample.now_ms.saturating_sub(last_topmost_ms) >= 2000 {
                                SetWindowPos(
                                    hwnd,
                                    HWND_TOPMOST,
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                                );
                                last_topmost_ms = sample.now_ms;
                            }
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

                pace_frame(
                    sample,
                    currently_visible,
                    &mut hidden_since_ms,
                    &mut visible_os_since_ms,
                    &mut idle_since_ms,
                    &mut priority_guard,
                );
            }

            ShowWindow(hwnd, SW_HIDE);
            if !old_bmp.is_null() {
                SelectObject(mem_dc, old_bmp);
            }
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
            active_role: CursorRole::Normal,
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
        a.custom_cursor_hotspot_x = 0.25;
        b.monitor_hz_cursor_overlay = !a.monitor_hz_cursor_overlay;
        assert_ne!(
            cursor_overlay_config_signature(&a),
            cursor_overlay_config_signature(&b)
        );
        a.monitor_hz_cursor_overlay = b.monitor_hz_cursor_overlay;
        b.apply_mods_to_studio = !a.apply_mods_to_studio;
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

    #[test]
    fn test_vanilla_shiftlock_visible_hcursor_to_unshiftlock_never_vanishes_stationary() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();
        let (cx, cy) = rc.center();
        let full_screen_clip = Some(ScreenRect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        });

        // 1. Normal gameplay before ShiftLock -> visible
        assert_eq!(
            det.evaluate(mk_sample(rc, true, 400, 300, false, full_screen_clip, 10000), 16, 16),
            CursorOverlayVisibility::ShowAt { win_x: 384, win_y: 284 }
        );

        // 2. Vanilla ShiftLock ON: Roblox displays opaque MouseLockedCursor.png (os_cursor_hidden=false)
        // for > 18 ms -> detector resets cleanly and hides overlay so vanilla reticle shows alone.
        let _ = det.evaluate(mk_sample(rc, false, cx, cy, false, full_screen_clip, 10010), 16, 16);
        assert_eq!(
            det.evaluate(mk_sample(rc, false, cx, cy, false, full_screen_clip, 10050), 16, 16),
            CursorOverlayVisibility::Hide
        );

        // 3. Un-ShiftLock with ZERO mouse movement: Roblox switches HCURSOR back to blank ArrowCursor.png
        // while pointer sits motionless at (cx, cy) for 60 VBlanks -> MUST stay visible on EVERY frame!
        for step in 0..60u64 {
            assert_eq!(
                det.evaluate(
                    mk_sample(rc, true, cx, cy, false, full_screen_clip, 10100 + step * 6),
                    16,
                    16,
                ),
                CursorOverlayVisibility::ShowAt {
                    win_x: cx - 16,
                    win_y: cy - 16,
                },
                "vanilla ShiftLock -> Un-ShiftLock cursor vanished on stationary frame {}",
                step
            );
        }
    }

    #[test]
    fn test_custom_shiftlock_role_stays_pinned_and_visible_during_tight_clip() {
        let mut det = CursorLockDetector::new();
        let rc = sample_window();
        let (cx, cy) = rc.center();
        let tight_clip = Some(ScreenRect {
            left: cx - 1,
            top: cy - 1,
            right: cx + 1,
            bottom: cy + 1,
        });

        // Custom ShiftLock sprite active (4x4 A=2 ShiftLock tag, NOT suppressed by First-Person ShowCursor(FALSE))
        let mut s = mk_sample(rc, true, cx, cy, false, tight_clip, 11000);
        s.active_role = CursorRole::ShiftLock;
        assert_eq!(
            det.evaluate(s, 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: cx - 16,
                win_y: cy - 16,
            }
        );

        // Switching to First-Person (ShowCursor(FALSE) -> os_cursor_suppressed=true) hides cleanly
        let mut fp = s;
        fp.os_cursor_suppressed = true;
        fp.now_ms = 11010;
        assert_eq!(det.evaluate(fp, 16, 16), CursorOverlayVisibility::Hide);

        // Exiting ShiftLock back to Normal stationary at (cx, cy) stays visible immediately
        let mut normal_after = mk_sample(rc, true, cx, cy, false, None, 11020);
        normal_after.active_role = CursorRole::Normal;
        assert_eq!(
            det.evaluate(normal_after, 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: cx - 16,
                win_y: cy - 16,
            }
        );
    }

    #[test]
    fn test_classify_cursor_bitmap_decodes_all_role_tags_and_rejects_visible_cursors() {
        let mask_4x4 = [0xF0u8, 0x00, 0xF0, 0x00, 0xF0, 0x00, 0xF0, 0x00];
        let mask_zero = [0x00u8; 8];

        // Straight RGBA->BGRA and premultiplied BGRA (A=2 -> channel=1 or 2) across all 4 non-Normal roles
        let cases = [
            (CursorRole::Hover, [0u8, 255, 0, 2], [0u8, 1, 0, 2]),
            (CursorRole::Grab, [255u8, 0, 0, 2], [1u8, 0, 0, 2]),
            (CursorRole::IBeam, [0u8, 255, 255, 2], [0u8, 2, 2, 2]),
            (CursorRole::ShiftLock, [255u8, 255, 0, 2], [1u8, 1, 0, 2]),
        ];
        for (expected_role, straight_bgra, premul_bgra) in cases {
            let buf_straight: Vec<u8> = straight_bgra.repeat(16);
            let buf_premul: Vec<u8> = premul_bgra.repeat(16);
            // Works even when AND mask is all-zero (Win32 ignores AND mask for 32-bpp ARGB)
            assert_eq!(
                classify_cursor_bitmap(4, 4, 2, &mask_zero, Some((4, 4, 16, 32, &buf_straight))),
                ProbedHcursor::BlankOrTagged(expected_role)
            );
            assert_eq!(
                classify_cursor_bitmap(4, 4, 2, &mask_4x4, Some((4, 4, 16, 32, &buf_premul))),
                ProbedHcursor::BlankOrTagged(expected_role)
            );
        }

        // Visible cursor (even a single pixel with alpha > 3) MUST return VisibleOsCursor
        let mut visible = [0u8, 1, 0, 2].repeat(16);
        visible[3] = 4;
        assert_eq!(
            classify_cursor_bitmap(4, 4, 2, &mask_4x4, Some((4, 4, 16, 32, &visible))),
            ProbedHcursor::VisibleOsCursor
        );
    }

    #[test]
    fn test_cursor_overlay_config_signature_detects_multi_state_theme_slot_changes() {
        let mut theme = crate::config::CustomCursorTheme::new_named("TestTheme");
        theme.normal.path = Some("normal.ani".to_string());
        let id = theme.id.clone();

        let mut a = AppConfig::default();
        a.cursor_theme = CursorTheme::Custom;
        a.custom_cursor_themes = vec![theme];
        a.active_custom_cursor_theme_id = Some(id);

        let mut b = a.clone();
        assert_eq!(
            cursor_overlay_config_signature(&a),
            cursor_overlay_config_signature(&b)
        );
        b.custom_cursor_themes[0].hover.path = Some("hover.ani".to_string());
        assert_ne!(
            cursor_overlay_config_signature(&a),
            cursor_overlay_config_signature(&b)
        );
        a.custom_cursor_themes[0].hover.path = Some("hover.ani".to_string());
        b.custom_cursor_themes[0].hover.size_px = 48;
        assert_ne!(
            cursor_overlay_config_signature(&a),
            cursor_overlay_config_signature(&b)
        );
    }

    #[test]
    fn test_pid_ownership_cache_alternating_fg_and_hover_pids_never_thrashes() {
        let mut cache = PidOwnershipCache::new();
        let target_pid = 4200;
        let fg_pid = 1001; // e.g. browser foreground window
        let hover_pid = 2002; // e.g. sibling or unfocused hovered window
        let mut calls = 0usize;

        // Alternate fg_pid and hover_pid across 200 frames within the 1500 ms TTL window:
        // each PID must be computed exactly ONCE (total 2 calls, zero cache thrashing!).
        for step in 0..200u64 {
            let now_ms = 10_000 + step * 5;
            let fg_res = cache.lookup_or_compute(target_pid, fg_pid, now_ms, || {
                calls += 1;
                false
            });
            assert!(!fg_res);

            let hover_res = cache.lookup_or_compute(target_pid, hover_pid, now_ms, || {
                calls += 1;
                true
            });
            assert!(hover_res);

            // Direct target_pid match always returns true with zero compute calls
            let self_res = cache.lookup_or_compute(target_pid, target_pid, now_ms, || {
                calls += 1;
                false
            });
            assert!(self_res);
        }
        assert_eq!(calls, 2, "Alternating fg_pid and hover_pid must not evict each other");

        // Once 1500 ms TTL expires, matching PID refreshes cleanly while foreign PID stays cached up to 30s
        let expired_match_ms = 10_000 + PID_CACHE_TTL_MS;
        assert!(!cache.lookup_or_compute(target_pid, fg_pid, expired_match_ms, || {
            calls += 1;
            false
        }));
        assert_eq!(calls, 2, "Foreign non-matching PID must remain cached past 1.5s");
        assert!(cache.lookup_or_compute(target_pid, hover_pid, expired_match_ms, || {
            calls += 1;
            true
        }));
        assert_eq!(calls, 3);

        // Once 30s foreign TTL expires, foreign PID refreshes cleanly in place
        let expired_foreign_ms = 10_000 + PID_CACHE_FOREIGN_TTL_MS;
        assert!(!cache.lookup_or_compute(target_pid, fg_pid, expired_foreign_ms, || {
            calls += 1;
            false
        }));
        assert_eq!(calls, 4);
    }

    #[test]
    fn test_foreign_pid_cache_16_slot_capacity() {
        let mut cache = PidOwnershipCache::new();
        let target_pid = 9000;
        let mut calls = 0usize;

        // Fill all 16 distinct foreign PIDs once at t = 1000 ms
        for i in 1..=16u32 {
            let matched = cache.lookup_or_compute(target_pid, 5000 + i, 1000, || {
                calls += 1;
                false
            });
            assert!(!matched);
        }
        assert_eq!(calls, 16);

        // Re-querying all 16 foreign PIDs within 30s must achieve 100% cache hit rate
        for i in 1..=16u32 {
            let matched = cache.lookup_or_compute(target_pid, 5000 + i, 25_000, || {
                calls += 1;
                true
            });
            assert!(!matched);
        }
        assert_eq!(calls, 16, "All 16 foreign PID slots must stay cached within 30s TTL");
    }

    #[test]
    fn test_hover_probe_cache_hits_across_50ms_idle_and_invalidates_on_move_or_fg_change() {
        let mut hc = HoverProbeCache::default();
        hc.update(500, 300, 101, 202, 10_000);

        // Hit across multiple 50 ms Idle50Ms sleeps up to 249 ms when pointer moves <= 2 px
        assert!(hc.is_hit_with(500, 300, 101, 10_050, |_| true));
        assert!(hc.is_hit_with(502, 298, 101, 10_150, |_| true));
        assert!(hc.is_hit_with(498, 302, 101, 10_249, |_| true));

        // Miss once 250 ms TTL expires
        assert!(!hc.is_hit_with(500, 300, 101, 10_250, |_| true));

        // Immediate miss on > 2 px movement (instant hover activation onto unfocused Roblox/Studio)
        assert!(!hc.is_hit_with(503, 300, 101, 10_050, |_| true));
        assert!(!hc.is_hit_with(500, 303, 101, 10_050, |_| true));

        // Immediate miss on foreground HWND change or destroyed root window
        assert!(!hc.is_hit_with(500, 300, 999, 10_050, |_| true));
        assert!(!hc.is_hit_with(500, 300, 101, 10_050, |_| false));
    }

    #[test]
    fn test_blit_bgra_into_reusable_dib_handles_equal_and_smaller_roles() {
        // 2x2 source into 4x4 reusable DIB
        let src = [
            1u8, 2, 3, 255, 4, 5, 6, 255,
            7, 8, 9, 255, 10, 11, 12, 255,
        ];
        let mut dst = vec![0u8; 4 * 4 * 4];
        blit_bgra_into_reusable_dib(&src, 2, 2, &mut dst, 4, 4);
        assert_eq!(&dst[0..8], &src[0..8]);
        assert_eq!(&dst[16..24], &src[8..16]);
        assert_eq!(&dst[8..16], &[0u8; 8]);

        // Same-size fast path (2x2 into 2x2)
        let mut same = vec![0u8; 2 * 2 * 4];
        blit_bgra_into_reusable_dib(&src, 2, 2, &mut same, 2, 2);
        assert_eq!(same.as_slice(), &src);
    }

    #[test]
    fn test_hcursor_lru_cache_8_entries_and_normal_hover_transitions() {
        let mut cache = HcursorLruCache::new();
        let mut probes = 0usize;

        let roles = [
            (101isize, ProbedHcursor::BlankOrTagged(CursorRole::Normal)),
            (102, ProbedHcursor::BlankOrTagged(CursorRole::Hover)),
            (103, ProbedHcursor::BlankOrTagged(CursorRole::Grab)),
            (104, ProbedHcursor::BlankOrTagged(CursorRole::IBeam)),
            (105, ProbedHcursor::BlankOrTagged(CursorRole::ShiftLock)),
            (106, ProbedHcursor::VisibleOsCursor),
            (107, ProbedHcursor::VisibleOsCursor),
            (108, ProbedHcursor::VisibleOsCursor),
        ];

        // Fill all 8 slots once
        for &(h, expected) in &roles {
            let got = cache.lookup_or_probe(h, || {
                probes += 1;
                expected
            });
            assert_eq!(got, expected);
        }
        assert_eq!(probes, 8);

        // Rapid Normal <-> Hover ClickDetector transitions hit LRU cache with zero extra probes
        for _ in 0..50 {
            assert_eq!(
                cache.lookup_or_probe(101, || {
                    probes += 1;
                    ProbedHcursor::VisibleOsCursor
                }),
                ProbedHcursor::BlankOrTagged(CursorRole::Normal)
            );
            assert_eq!(
                cache.lookup_or_probe(102, || {
                    probes += 1;
                    ProbedHcursor::VisibleOsCursor
                }),
                ProbedHcursor::BlankOrTagged(CursorRole::Hover)
            );
        }
        assert_eq!(probes, 8);

        // Touching 101 and 102 promoted them to MRU; 103 is now the oldest LRU entry.
        // Inserting a 9th handle (109) evicts 103 while keeping 101 and 102 hot.
        assert_eq!(
            cache.lookup_or_probe(109, || {
                probes += 1;
                ProbedHcursor::VisibleOsCursor
            }),
            ProbedHcursor::VisibleOsCursor
        );
        assert_eq!(probes, 9);
        assert_eq!(
            cache.lookup_or_probe(101, || {
                probes += 1;
                ProbedHcursor::VisibleOsCursor
            }),
            ProbedHcursor::BlankOrTagged(CursorRole::Normal)
        );
        assert_eq!(probes, 9);
        assert_eq!(
            cache.lookup_or_probe(103, || {
                probes += 1;
                ProbedHcursor::BlankOrTagged(CursorRole::Grab)
            }),
            ProbedHcursor::BlankOrTagged(CursorRole::Grab)
        );
        assert_eq!(probes, 10);
    }

    #[test]
    fn test_precomputed_animation_deadlines_match_monotonic_lookup() {
        let delays = [100u32, 200, 50, 10, 80];
        let (ends, total) = precompute_animation_deadlines(&delays);
        assert_eq!(total, 100 + 200 + 50 + 20 + 80);
        for t in 0..1000u64 {
            assert_eq!(
                frame_index_from_deadlines(t, &ends, total),
                frame_index_at_monotonic_ms(t, &delays),
                "mismatch at monotonic timestamp {}",
                t
            );
        }
        let (single_ends, single_total) = precompute_animation_deadlines(&[0]);
        assert_eq!(frame_index_from_deadlines(5000, &single_ends, single_total), 0);
    }

    #[test]
    fn test_sustained_hidden_backoff_preserves_shiftlock_and_rmb_responsiveness() {
        let rc = sample_window();
        let mut hidden_since: Option<u64> = None;
        let mut visible_os_since: Option<u64> = None;

        // Visible foreground frame stays full MonitorHz
        let visible_sample = mk_sample(rc, true, 400, 300, false, None, 1000);
        assert_eq!(
            select_overlay_pacing_mode(visible_sample, true, &mut hidden_since, &mut visible_os_since),
            OverlayPacingMode::MonitorHz
        );
        assert_eq!(hidden_since, None);
        assert_eq!(visible_os_since, None);

        // Hidden foreground < 250 ms stays MonitorHz (quick ShiftLock -> Un-ShiftLock unaffected)
        let h0 = mk_sample(rc, false, 400, 300, false, None, 2000);
        assert_eq!(
            select_overlay_pacing_mode(h0, false, &mut hidden_since, &mut visible_os_since),
            OverlayPacingMode::MonitorHz
        );
        let h249 = mk_sample(rc, false, 400, 300, false, None, 2249);
        assert_eq!(
            select_overlay_pacing_mode(h249, false, &mut hidden_since, &mut visible_os_since),
            OverlayPacingMode::MonitorHz
        );

        // Sustained hidden >= 250 ms with RMB released enters 12 ms low-CPU backoff
        let h250 = mk_sample(rc, false, 400, 300, false, None, 2250);
        assert_eq!(
            select_overlay_pacing_mode(h250, false, &mut hidden_since, &mut visible_os_since),
            OverlayPacingMode::SustainedHidden12Ms
        );

        // Studio Edit Mode: OS cursor continuously visible for > 500 ms enters 35 ms backoff
        let h501 = mk_sample(rc, false, 400, 300, false, None, 2501);
        assert_eq!(
            select_overlay_pacing_mode(h501, false, &mut hidden_since, &mut visible_os_since),
            OverlayPacingMode::SustainedVisibleOsCursor35Ms
        );

        // ShiftLock / First-Person (os_cursor_hidden=true or os_cursor_suppressed=true) NEVER enters 35 ms backoff
        let mut shiftlock = mk_sample(rc, true, 400, 300, false, None, 2600);
        shiftlock.os_cursor_suppressed = true;
        assert_eq!(
            select_overlay_pacing_mode(shiftlock, false, &mut hidden_since, &mut visible_os_since),
            OverlayPacingMode::SustainedHidden12Ms
        );
        assert_eq!(visible_os_since, None);

        // Holding RMB immediately snaps back to full MonitorHz
        let rmb = mk_sample(rc, false, 400, 300, true, None, 2700);
        assert_eq!(
            select_overlay_pacing_mode(rmb, false, &mut hidden_since, &mut visible_os_since),
            OverlayPacingMode::MonitorHz
        );
        assert_eq!(hidden_since, None);

        // Unfocused / minimized enters 50 ms Idle50Ms backoff
        let mut unfocused = mk_sample(rc, false, 400, 300, false, None, 2800);
        unfocused.target_is_foreground = false;
        assert_eq!(
            select_overlay_pacing_mode(unfocused, false, &mut hidden_since, &mut visible_os_since),
            OverlayPacingMode::Idle50Ms
        );
    }

    #[test]
    fn test_studio_play_solo_center_pass_stays_visible_without_tight_clip_or_warp() {
        let mut studio_det = CursorLockDetector::for_target(CursorOverlayTarget::Studio);
        let rc = sample_window();
        let (cx, cy) = rc.center();

        // Studio Play-Solo hides OS cursor via ShowCursor(FALSE) (os_cursor_suppressed=true)
        // even during free-mouse play: gliding smoothly across exact center MUST stay visible!
        let mut s_approach = mk_sample(rc, true, cx - 20, cy, false, None, 12_000);
        s_approach.os_cursor_suppressed = true;
        assert_eq!(
            studio_det.evaluate(s_approach, 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: cx - 36,
                win_y: cy - 16
            }
        );

        let mut s_center = mk_sample(rc, true, cx, cy, false, None, 12_006);
        s_center.os_cursor_suppressed = true;
        assert_eq!(
            studio_det.evaluate(s_center, 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: cx - 16,
                win_y: cy - 16
            },
            "Studio Play-Solo cursor passing through center without tight_clip/warp must stay visible"
        );

        // Continuing across center remains visible
        let mut s_past = mk_sample(rc, true, cx + 25, cy, false, None, 12_012);
        s_past.os_cursor_suppressed = true;
        assert_eq!(
            studio_det.evaluate(s_past, 16, 16),
            CursorOverlayVisibility::ShowAt {
                win_x: cx + 9,
                win_y: cy - 16
            }
        );

        // Genuine leave-and-snap-back warp in Studio DOES hide cleanly
        let mut w0 = mk_sample(rc, true, cx, cy, false, None, 12_100);
        w0.os_cursor_suppressed = true;
        let _ = studio_det.evaluate(w0, 16, 16);
        let mut w1 = mk_sample(rc, true, cx + 12, cy + 5, false, None, 12_106);
        w1.os_cursor_suppressed = true;
        let _ = studio_det.evaluate(w1, 16, 16);
        let mut w2 = mk_sample(rc, true, cx, cy, false, None, 12_112);
        w2.os_cursor_suppressed = true;
        assert_eq!(
            studio_det.evaluate(w2, 16, 16),
            CursorOverlayVisibility::Hide,
            "Studio Play-Solo genuine center warp must still lock and hide"
        );

        // Verify sibling arbitration TTL (1.5s) vs foreign exe TTL (30s) and DPI scaling helper
        let mut cache = PidOwnershipCache::new();
        let mut calls = 0usize;
        assert!(!cache.lookup_or_compute_classified(100, 200, 1_000, || {
            calls += 1;
            PidOwnershipOutcome::SiblingOwnedElsewhere
        }));
        assert!(!cache.lookup_or_compute_classified(100, 300, 1_000, || {
            calls += 1;
            PidOwnershipOutcome::ForeignExe
        }));
        assert_eq!(calls, 2);
        // At +1500ms: sibling refreshes (calls=3), foreign stays cached (still 3)
        assert!(cache.lookup_or_compute_classified(100, 200, 2_500, || {
            calls += 1;
            PidOwnershipOutcome::Owned
        }));
        assert!(!cache.lookup_or_compute_classified(100, 300, 2_500, || {
            calls += 1;
            PidOwnershipOutcome::Owned
        }));
        assert_eq!(calls, 3);

        assert_eq!(compute_dpi_scaled_cursor_px(32, 96), 32);
        assert_eq!(compute_dpi_scaled_cursor_px(32, 144), 48);
        assert_eq!(compute_dpi_scaled_cursor_px(64, 192), 128);
        assert_eq!(compute_dpi_scaled_cursor_px(64, 288), 128);
    }
}
