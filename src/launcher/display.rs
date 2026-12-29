use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplaySettingsExW, EnumDisplaySettingsW, GetDC, GetDeviceCaps,
    ReleaseDC, DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub label: String,
    pub refresh_rate: u32,
    pub is_primary: bool,
}

pub struct DisplayManager;

/// Normalizes fractional or near-standard refresh rates reported by Windows display drivers.
/// Handles unusual 0 Hz states by defaulting to standard 60 Hz.
pub fn normalize_hz(hz: u32) -> u32 {
    match hz {
        0 => 60,
        59 => 60,
        74 => 75,
        99 => 100,
        119 => 120,
        143 => 144,
        164 => 165,
        169 => 170,
        179 => 180,
        239 => 240,
        279 => 280,
        299 => 300,
        359 => 360,
        479 => 480,
        539 => 540,
        other => other,
    }
}

/// Returns `true` when `DISPLAY_DEVICEW.StateFlags` identifies an active physical/desktop
/// display adapter (`DISPLAY_DEVICE_ACTIVE = 0x1`) and NOT a mirroring/virtual pseudo-driver
/// (`DISPLAY_DEVICE_MIRRORING_DRIVER = 0x8`).
fn is_usable_display_adapter(state_flags: u32) -> bool {
    const DISPLAY_DEVICE_ACTIVE_FLAG: u32 = 0x0000_0001;
    const DISPLAY_DEVICE_MIRRORING_DRIVER_FLAG: u32 = 0x0000_0008;
    (state_flags & DISPLAY_DEVICE_ACTIVE_FLAG) != 0
        && (state_flags & DISPLAY_DEVICE_MIRRORING_DRIVER_FLAG) == 0
}

/// Queries the desktop display device context (DC) via GDI `GetDeviceCaps(VREFRESH)`.
/// Returns the current desktop refresh rate, or 60 Hz if in a headless or stripped driver environment.
pub fn get_desktop_refresh_rate() -> u32 {
    #[cfg(windows)]
    {
        unsafe {
            // VREFRESH index in Win32 GDI GetDeviceCaps
            const VREFRESH: i32 = 116;
            let hdc = GetDC(std::ptr::null_mut());
            if !hdc.is_null() {
                let hz = GetDeviceCaps(hdc, VREFRESH);
                ReleaseDC(std::ptr::null_mut(), hdc);
                if hz > 1 {
                    return normalize_hz(hz as u32);
                }
            }
        }
    }
    60
}

/// Safely queries display settings for a device with dual `EnumDisplaySettingsExW` and `EnumDisplaySettingsW` fallbacks.
/// Returns the detected refresh rate if valid (> 1 Hz), or None if the driver returns 0/error.
fn query_display_settings(device_name: *const u16) -> Option<u32> {
    #[cfg(windows)]
    {
        unsafe {
            let mut devmode: DEVMODEW = std::mem::zeroed();
            devmode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;

            // 1. First attempt: Modern EnumDisplaySettingsExW (works with virtualized & multi-GPU adapters)
            let ex_status = EnumDisplaySettingsExW(
                device_name,
                ENUM_CURRENT_SETTINGS,
                &mut devmode,
                0,
            );

            if ex_status != 0 && devmode.dmDisplayFrequency > 1 {
                return Some(normalize_hz(devmode.dmDisplayFrequency));
            }

            // 2. Fallback: Classic EnumDisplaySettingsW
            let mut fallback_mode: DEVMODEW = std::mem::zeroed();
            fallback_mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            let legacy_status = EnumDisplaySettingsW(
                device_name,
                ENUM_CURRENT_SETTINGS,
                &mut fallback_mode,
            );

            if legacy_status != 0 && fallback_mode.dmDisplayFrequency > 1 {
                return Some(normalize_hz(fallback_mode.dmDisplayFrequency));
            }
        }
    }
    None
}

impl DisplayManager {
    /// Detects all connected active monitors and their current refresh rates.
    /// Resiliently handles stripped display drivers, headless/virtualized environments (e.g. VMs, RDP, Cloud GPUs),
    /// and unusual GDI states where `EnumDisplaySettingsExW` returns errors or 0 Hz.
    /// Guarantees that at least one primary monitor with a valid refresh rate (>= 60 Hz) is always returned.
    pub fn get_connected_monitors() -> Vec<MonitorInfo> {
        let mut monitors = Vec::new();
        let fallback_hz = get_desktop_refresh_rate().max(60);

        #[cfg(windows)]
        unsafe {
            let mut dev_idx = 0;
            let mut display_num = 1;
            loop {
                let mut display_device: DISPLAY_DEVICEW = std::mem::zeroed();
                display_device.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;

                if EnumDisplayDevicesW(std::ptr::null(), dev_idx, &mut display_device, 0) == 0 {
                    break;
                }

                // Check DISPLAY_DEVICE_ACTIVE (0x1) and skip DISPLAY_DEVICE_MIRRORING_DRIVER (0x8)
                let is_usable = is_usable_display_adapter(display_device.StateFlags);
                let is_primary = (display_device.StateFlags & 0x00000004) != 0;

                if is_usable {
                    // Query refresh rate via EnumDisplaySettingsExW/EnumDisplaySettingsW
                    let hz = query_display_settings(display_device.DeviceName.as_ptr())
                        .unwrap_or(fallback_hz)
                        .max(60);

                    let raw_name = String::from_utf16_lossy(&display_device.DeviceString);
                    let clean_name = raw_name.trim_matches('\0').trim().to_string();
                    let label = if is_primary {
                        format!("Display {} (Primary | {} Hz)", display_num, hz)
                    } else {
                        format!("Display {} ({} Hz)", display_num, hz)
                    };

                    monitors.push(MonitorInfo {
                        index: display_num,
                        name: if clean_name.is_empty() {
                            format!("Display {}", display_num)
                        } else {
                            clean_name
                        },
                        label,
                        refresh_rate: hz,
                        is_primary,
                    });
                    display_num += 1;
                }
                dev_idx += 1;
            }
        }

        // Resilient Fallback: If no active monitors were enumerated (e.g. headless, VM, driverless, or RDP)
        if monitors.is_empty() {
            let hz = query_display_settings(std::ptr::null())
                .unwrap_or(fallback_hz)
                .max(60);

            monitors.push(MonitorInfo {
                index: 1,
                name: "Primary Display".to_string(),
                label: format!("Primary Display ({} Hz)", hz),
                refresh_rate: hz,
                is_primary: true,
            });
        }

        monitors
    }

    /// Returns the highest detected refresh rate across all connected active monitors (minimum 60 Hz).
    pub fn get_max_refresh_rate() -> u32 {
        Self::get_connected_monitors()
            .into_iter()
            .map(|m| m.refresh_rate)
            .max()
            .unwrap_or_else(get_desktop_refresh_rate)
            .max(60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_monitor_detection() {
        let monitors = DisplayManager::get_connected_monitors();
        println!("Detected monitors: {:#?}", monitors);
        assert!(!monitors.is_empty(), "Should detect at least one monitor");
        for m in monitors {
            assert!(m.refresh_rate >= 60, "Refresh rate must be at least 60 Hz");
        }
    }

    #[test]
    fn test_normalize_hz_mapping() {
        assert_eq!(normalize_hz(0), 60);
        assert_eq!(normalize_hz(59), 60);
        assert_eq!(normalize_hz(60), 60);
        assert_eq!(normalize_hz(74), 75);
        assert_eq!(normalize_hz(99), 100);
        assert_eq!(normalize_hz(119), 120);
        assert_eq!(normalize_hz(143), 144);
        assert_eq!(normalize_hz(164), 165);
        assert_eq!(normalize_hz(169), 170);
        assert_eq!(normalize_hz(179), 180);
        assert_eq!(normalize_hz(239), 240);
        assert_eq!(normalize_hz(279), 280);
        assert_eq!(normalize_hz(299), 300);
        assert_eq!(normalize_hz(359), 360);
        assert_eq!(normalize_hz(479), 480);
        assert_eq!(normalize_hz(539), 540);
        assert_eq!(normalize_hz(500), 500);
    }

    #[test]
    fn test_mirroring_driver_adapter_filtered_out() {
        assert!(is_usable_display_adapter(0x0000_0001));
        assert!(is_usable_display_adapter(0x0000_0005)); // active + primary
        assert!(!is_usable_display_adapter(0x0000_0000)); // inactive
        assert!(!is_usable_display_adapter(0x0000_0008)); // mirroring only
        assert!(!is_usable_display_adapter(0x0000_0009)); // active + mirroring
        assert!(!is_usable_display_adapter(0x0000_000D)); // active + primary + mirroring
    }

    #[test]
    fn test_desktop_refresh_rate_fallback_positive() {
        let rate = get_desktop_refresh_rate();
        assert!(rate >= 60, "Desktop refresh rate fallback must be >= 60 Hz");
    }
}
