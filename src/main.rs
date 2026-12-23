#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backup;
mod config;
mod fastflags;
mod installer;
mod launcher;
mod mods;
mod profiles;
mod rpc;
mod tray;
mod ui;
pub mod assets;

use std::env;
use config::AppConfig;
use installer::Installer;
use launcher::protocol::LaunchParams;
use ui::app::MainWindow;
use ui::splash::SplashApp;




#[derive(Debug, Clone, PartialEq)]
enum CliLaunchIntent {
    PreviewSplash { is_studio: bool },
    LaunchSplash(LaunchParams),
}

fn parse_cli_launch_intent(args: &[String]) -> Option<CliLaunchIntent> {
    if args.iter().any(|a| a == "--preview-splash-studio") {
        return Some(CliLaunchIntent::PreviewSplash { is_studio: true });
    }
    if args.iter().any(|a| a == "--preview-splash") {
        return Some(CliLaunchIntent::PreviewSplash { is_studio: false });
    }

    let safe_mode = args
        .iter()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case("--safe-mode"));
    let skip_crash_guard = args
        .iter()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case("--skip-crash-guard"));
    let install_and_play_update = args
        .iter()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case("--install-and-play"));

    let positional: Vec<&str> = args
        .iter()
        .skip(1)
        .map(String::as_str)
        .filter(|a| {
            !a.eq_ignore_ascii_case("--safe-mode")
                && !a.eq_ignore_ascii_case("--skip-crash-guard")
                && !a.eq_ignore_ascii_case("--install-and-play")
        })
        .collect();

    if let Some(splash_idx) = positional.iter().position(|&a| a == "--splash-studio") {
        let place_path = positional.get(splash_idx + 1).map(std::path::Path::new);
        let mut params = LaunchParams::from_studio_place(place_path);
        params.safe_mode = safe_mode;
        params.skip_crash_guard = skip_crash_guard;
        params.install_and_play_update = install_and_play_update;
        return Some(CliLaunchIntent::LaunchSplash(params));
    }

    if positional.contains(&"--splash") {
        let params = LaunchParams {
            safe_mode,
            skip_crash_guard,
            install_and_play_update,
            ..Default::default()
        };
        return Some(CliLaunchIntent::LaunchSplash(params));
    }

    if let Some(&uri_arg) = positional
        .iter()
        .find(|&&a| LaunchParams::is_supported_uri_arg(a))
    {
        let mut params = LaunchParams::parse(uri_arg);
        params.safe_mode = safe_mode;
        params.skip_crash_guard = skip_crash_guard;
        params.install_and_play_update = install_and_play_update;
        return Some(CliLaunchIntent::LaunchSplash(params));
    }

    if let Some(player_idx) = positional
        .iter()
        .position(|&a| a == "-player" || a == "--player")
    {
        if let Some(&uri_arg) = positional.get(player_idx + 1) {
            let mut params = LaunchParams::parse(uri_arg);
            params.safe_mode = safe_mode;
            params.skip_crash_guard = skip_crash_guard;
            params.install_and_play_update = install_and_play_update;
            return Some(CliLaunchIntent::LaunchSplash(params));
        }
    }

    if let Some(studio_idx) = positional
        .iter()
        .position(|&a| a == "-studio" || a == "--studio")
    {
        let mut params = if let Some(&arg_val) = positional.get(studio_idx + 1) {
            if LaunchParams::is_supported_studio_file_arg(arg_val) {
                let clean = arg_val.trim_matches('"').trim_matches('\'').trim();
                LaunchParams::from_studio_place(Some(std::path::Path::new(clean)))
            } else {
                let mut p = LaunchParams::parse(arg_val);
                p.is_studio = true;
                p
            }
        } else {
            LaunchParams::from_studio_place(None)
        };
        params.safe_mode = safe_mode;
        params.skip_crash_guard = skip_crash_guard;
        params.install_and_play_update = install_and_play_update;
        return Some(CliLaunchIntent::LaunchSplash(params));
    }

    if let Some(&file_arg) = positional
        .iter()
        .find(|&&a| LaunchParams::is_supported_studio_file_arg(a))
    {
        let clean = file_arg.trim_matches('"').trim_matches('\'').trim();
        let mut params = LaunchParams::from_studio_place(Some(std::path::Path::new(clean)));
        params.safe_mode = safe_mode;
        params.skip_crash_guard = skip_crash_guard;
        params.install_and_play_update = install_and_play_update;
        return Some(CliLaunchIntent::LaunchSplash(params));
    }

    if safe_mode {
        let params = LaunchParams {
            safe_mode: true,
            skip_crash_guard,
            install_and_play_update,
            ..Default::default()
        };
        return Some(CliLaunchIntent::LaunchSplash(params));
    }

    None
}

fn prepare_player_launch_env(multi_instance_enabled: bool) {
    // Synchronously reap any leftover `--launch-to-tray` or >=20s zombie holdovers before
    // configuring multi-instance handles and launching `RobloxPlayerBeta.exe`.
    crate::launcher::process::clean_tray_holdover_processes_before_launch();
    if crate::config::Paths::server_state_file().exists()
        && !crate::launcher::process::is_roblox_running()
    {
        crate::launcher::server_tracker::ActiveServerState::clear();
    }
    crate::launcher::process::set_multi_instance_enabled(multi_instance_enabled);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    crate::launcher::crash_reports::CrashReportManager::install_panic_hook();
    let args: Vec<String> = env::args().collect();

    // Fast-path headless / informational flags before any process scans or AppConfig locks
    if let Some(arg1) = args.get(1).map(|s| s.as_str()) {
        match arg1 {
            "--notify-overlay" => {
                crate::launcher::process::demote_current_process_for_overlay_hud();
                let title = args
                    .get(2)
                    .cloned()
                    .unwrap_or_else(|| "OxideStrap - Connected to Server".to_string());
                let message = args.get(3).cloned().unwrap_or_default();
                let cfg = AppConfig::load();
                let options = if args.len() > 4 {
                    let duration_secs = args
                        .get(4)
                        .and_then(|s| s.parse::<f32>().ok())
                        .unwrap_or(cfg.overlay_duration_secs);
                    let position = args
                        .get(5)
                        .map(|s| crate::config::OverlayPosition::from_cli_arg(s))
                        .unwrap_or(cfg.overlay_position);
                    crate::ui::overlay_hud::OverlayOptions {
                        duration_secs,
                        position,
                        ui_theme: cfg.ui_theme,
                        custom_theme: cfg.active_custom_theme().cloned(),
                        theme_ambient_effects: cfg.theme_ambient_effects,
                        high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
                    }
                } else {
                    crate::ui::overlay_hud::OverlayOptions {
                        duration_secs: cfg.overlay_duration_secs,
                        position: cfg.overlay_position,
                        ui_theme: cfg.ui_theme,
                        custom_theme: cfg.active_custom_theme().cloned(),
                        theme_ambient_effects: cfg.theme_ambient_effects,
                        high_ping_alert_threshold_ms: cfg.high_ping_alert_threshold_ms,
                    }
                };
                crate::ui::overlay_hud::ServerOverlayApp::run_with_options(title, message, options)?;
                return Ok(());
            }
            "--tray" => {
                crate::launcher::process::demote_current_process_for_background_tray();
                crate::tray::TrayCompanion::run()?;
                return Ok(());
            }
            "--watch" => {
                if let Some(pid_str) = args.get(2) {
                    if let Ok(pid) = pid_str.parse::<u32>() {
                        crate::launcher::process::demote_current_process_for_background_watcher();
                        let start_time_secs = args
                            .iter()
                            .skip(3)
                            .find(|s| !s.starts_with("--"))
                            .and_then(|s| s.parse::<u64>().ok());
                        let watch_safe_mode = args
                            .iter()
                            .skip(2)
                            .any(|a| a.eq_ignore_ascii_case("--safe-mode"));
                        let watch_studio_explicit = args
                            .iter()
                            .skip(2)
                            .any(|a| a.eq_ignore_ascii_case("--studio"));
                        let watch_player_explicit = args
                            .iter()
                            .skip(2)
                            .any(|a| a.eq_ignore_ascii_case("--player"));
                        let watch_studio = watch_studio_explicit
                            || (!watch_player_explicit
                                && crate::launcher::process::find_roblox_studio_pids().contains(&pid));
                        let config = AppConfig::load();
                        if watch_studio {
                            crate::rpc::discord::DiscordRpc::run_studio_process_monitor(
                                pid,
                                start_time_secs,
                                &config,
                            );
                        } else {
                            crate::rpc::discord::DiscordRpc::run_process_monitor_with_mode(
                                pid,
                                start_time_secs,
                                &config,
                                watch_safe_mode,
                            );
                        }
                        return Ok(());
                    }
                }
                return Ok(());
            }
            "--help" | "-h" => {
                println!("OxideStrap - High-Performance Roblox Bootstrapper & Launcher");
                println!();
                println!("Usage: oxidestrap.exe [OPTIONS] [URI | FILE]");
                println!();
                println!("Arguments:");
                println!("  [URI]            Roblox launch URI (e.g. roblox-player:1+...)");
                println!("  [FILE]           Local Roblox Studio file (.rbxm, .rbxmx, .rbxl, .rbxlx)");
                println!();
                println!("Options:");
                println!("  --installer      Open the Windows OS (x32/x64) & CPU Compatibility Installer Wizard");
                println!("  --install        Install OxideStrap and register protocol handlers");
                println!("  --uninstall      Unregister protocol handlers and clean shortcuts");
                println!("  --sync-settings           Headlessly synchronize FastFlags, XML FPS cap, and GPU VSync overrides");
                println!("  --safe-mode               Launch Roblox with zero custom FastFlags and no asset mods (non-destructive)");
                println!("  --preview-splash-studio   Preview the Roblox Studio Splash HUD without launching Studio");
                println!("  --preview-splash          Preview the Player Beta Splash HUD without launching Roblox");
                println!("  --notify-overlay <T> <M>  Display native GPU Top-Right Notification HUD banner");
                println!("  --tray                    Run persistent OxideStrap System Tray companion icon & menu");
                println!("  --menu                    Open the Configuration & Modding GUI");
                println!("  -h, --help       Print help information");
                return Ok(());
            }
            "--install" => {
                match Installer::install() {
                    Ok(path) => println!("OxideStrap installed to {:?}", path),
                    Err(e) => eprintln!("Installation failed: {}", e),
                }
                return Ok(());
            }
            "--uninstall" => {
                match Installer::uninstall() {
                    Ok(_) => println!("OxideStrap uninstalled successfully."),
                    Err(e) => eprintln!("Uninstall failed: {}", e),
                }
                return Ok(());
            }
            "--installer" => {
                crate::launcher::process::restore_current_process_normal_qos();
                crate::ui::installer_wizard::InstallerWizardApp::run(
                    crate::ui::installer_wizard::InstallerPayloads {
                        x64_bytes: &[],
                        x32_bytes: &[],
                    },
                )?;
                return Ok(());
            }
            _ => {}
        }
    }

    // Clear any inherited EcoQoS / low memory / very-low I/O priority when launched from `--tray`
    crate::launcher::process::restore_current_process_normal_qos();

    if args.get(1).map(|s| s.as_str()) != Some("--sync-settings") {
        let _ = crate::profiles::ProfileManager::reconcile_auto_profile_restore_if_idle();
    }

    let config = AppConfig::load();

    // Headless settings & GPU VSync/DirectX synchronization without touching running sessions
    if args.get(1).map(|s| s.as_str()) == Some("--sync-settings") {
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_force(config.target_fps);
        std::thread::scope(|s| {
            s.spawn(|| {
                if let Some(profile) = config
                    .active_network_boost
                    .as_deref()
                    .and_then(crate::fastflags::manager::NetworkBoostProfile::from_config_key)
                {
                    let _ = crate::fastflags::manager::FastFlagManager::apply_engine_xml_boost_profile(
                        config.target_fps,
                        Some(profile),
                    );
                } else {
                    let _ = crate::fastflags::manager::FastFlagManager::update_global_basic_settings(config.target_fps);
                }
            });
            s.spawn(|| {
                if let Some((_, ref path)) = crate::launcher::updater::RobloxUpdater::resolve_player_version_for_launch(&config) {
                    let _ = crate::fastflags::manager::FastFlagManager::apply_to_version(path, &config);
                    let is_live_roblox = path.starts_with(crate::config::Paths::roblox_versions_dir())
                        || path.starts_with(crate::config::Paths::bloxstrap_versions_dir());
                    if !is_live_roblox {
                        let _ = crate::fastflags::manager::FastFlagManager::sync_authoritative_mirrors_only(&config);
                    }
                } else {
                    let _ = crate::fastflags::manager::FastFlagManager::sync_authoritative_mirrors_only(&config);
                }
            });
            s.spawn(|| {
                crate::fastflags::manager::FastFlagManager::sync_to_installed_studio(&config);
            });
        });
        return Ok(());
    }

    match parse_cli_launch_intent(&args) {
        Some(CliLaunchIntent::PreviewSplash { is_studio }) => {
            SplashApp::run_preview(is_studio, config)?;
            return Ok(());
        }
        Some(CliLaunchIntent::LaunchSplash(params)) => {
            if !params.is_studio {
                prepare_player_launch_env(config.multi_instance_enabled);
            }
            SplashApp::run(params, config)?;
            return Ok(());
        }
        None => {}
    }

    crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);

    #[cfg(windows)]
    unsafe {
        let aumid: Vec<u16> = "OxideStrap\0".encode_utf16().collect();
        let _ = windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(aumid.as_ptr());
    }

    // Single-instance Main Window reuse: bring any existing OxideStrap GUI to front cleanly
    if crate::ui::focus_existing_main_window() {
        return Ok(());
    }

    // Default action / --menu: Open Configuration Dashboard with pre-loaded config
    MainWindow::run_with_config(config)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn test_cli_safe_mode_flag_combinations() {
        assert_eq!(parse_cli_launch_intent(&s(&["oxidestrap.exe"])), None);

        match parse_cli_launch_intent(&s(&["oxidestrap.exe", "--safe-mode"])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.safe_mode);
                assert!(!p.is_studio);
            }
            other => panic!("Unexpected intent: {:?}", other),
        }

        match parse_cli_launch_intent(&s(&["oxidestrap.exe", "--safe-mode", "--splash"])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.safe_mode);
                assert!(!p.is_studio);
            }
            other => panic!("Unexpected intent: {:?}", other),
        }

        match parse_cli_launch_intent(&s(&[
            "oxidestrap.exe",
            "roblox://experiences/start?placeId=1818",
            "--safe-mode",
        ])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.safe_mode);
                assert_eq!(p.place_id, Some(1818));
                assert!(!p.is_studio);
            }
            other => panic!("Unexpected intent: {:?}", other),
        }

        match parse_cli_launch_intent(&s(&[
            "oxidestrap.exe",
            "--safe-mode",
            "-player",
            "roblox-player:1+launchmode:play+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3FplaceId%3D987654",
        ])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.safe_mode);
                assert_eq!(p.place_id, Some(987654));
                assert!(!p.is_studio);
            }
            other => panic!("Unexpected intent: {:?}", other),
        }

        match parse_cli_launch_intent(&s(&[
            "oxidestrap.exe",
            "--safe-mode",
            "--splash-studio",
            "C:\\Places\\Test.rbxl",
        ])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.safe_mode);
                assert!(p.is_studio);
                assert_eq!(p.local_place_file.as_deref(), Some("C:\\Places\\Test.rbxl"));
            }
            other => panic!("Unexpected intent: {:?}", other),
        }

        match parse_cli_launch_intent(&s(&[
            "oxidestrap.exe",
            "--splash",
            "--skip-crash-guard",
        ])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(!p.safe_mode);
                assert!(p.skip_crash_guard);
                assert!(!p.install_and_play_update);
            }
            other => panic!("Unexpected intent: {:?}", other),
        }

        match parse_cli_launch_intent(&s(&[
            "oxidestrap.exe",
            "--splash-studio",
            "--install-and-play",
        ])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.is_studio);
                assert!(p.install_and_play_update);
            }
            other => panic!("Unexpected intent: {:?}", other),
        }
    }

    #[test]
    fn test_cli_local_rbxm_and_studio_file_arguments() {
        // Bare .rbxm double-click from Windows Explorer
        match parse_cli_launch_intent(&s(&[
            "oxidestrap.exe",
            r"C:\Users\Admin\Downloads\My Model (1).rbxm",
        ])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.is_studio);
                assert!(!p.safe_mode);
                assert_eq!(
                    p.local_place_file.as_deref(),
                    Some(r"C:\Users\Admin\Downloads\My Model (1).rbxm")
                );
            }
            other => panic!("Unexpected intent for bare .rbxm: {:?}", other),
        }

        // Case-insensitive .RBXMX with --safe-mode
        match parse_cli_launch_intent(&s(&[
            "oxidestrap.exe",
            "--safe-mode",
            r"C:\Roblox\日本語\Sword.RBXMX",
        ])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.is_studio);
                assert!(p.safe_mode);
                assert_eq!(
                    p.local_place_file.as_deref(),
                    Some(r"C:\Roblox\日本語\Sword.RBXMX")
                );
            }
            other => panic!("Unexpected intent for .RBXMX: {:?}", other),
        }

        // --studio with local .rbxm
        match parse_cli_launch_intent(&s(&[
            "oxidestrap.exe",
            "--studio",
            r"\\server\share\Rig.rbxm",
        ])) {
            Some(CliLaunchIntent::LaunchSplash(p)) => {
                assert!(p.is_studio);
                assert_eq!(
                    p.local_place_file.as_deref(),
                    Some(r"\\server\share\Rig.rbxm")
                );
            }
            other => panic!("Unexpected intent for --studio .rbxm: {:?}", other),
        }

        // Non-Roblox file or unrelated flag must NOT launch Studio
        assert_eq!(
            parse_cli_launch_intent(&s(&["oxidestrap.exe", r"C:\Temp\notes.txt"])),
            None
        );
        assert_eq!(
            parse_cli_launch_intent(&s(&["oxidestrap.exe", "--menu"])),
            None
        );
    }
}
