#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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
    let args: Vec<String> = env::args().collect();

    // Fast-path headless / informational flags before any process scans or AppConfig locks
    if let Some(arg1) = args.get(1).map(|s| s.as_str()) {
        match arg1 {
            "--notify-overlay" => {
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
                        theme_ambient_effects: cfg.theme_ambient_effects,
                    }
                } else {
                    crate::ui::overlay_hud::OverlayOptions {
                        duration_secs: cfg.overlay_duration_secs,
                        position: cfg.overlay_position,
                        ui_theme: cfg.ui_theme,
                        theme_ambient_effects: cfg.theme_ambient_effects,
                    }
                };
                crate::ui::overlay_hud::ServerOverlayApp::run_with_options(title, message, options)?;
                return Ok(());
            }
            "--tray" => {
                crate::tray::TrayCompanion::run()?;
                return Ok(());
            }
            "--watch" => {
                if let Some(pid_str) = args.get(2) {
                    if let Ok(pid) = pid_str.parse::<u32>() {
                        let start_time_secs = args.get(3).and_then(|s| s.parse::<u64>().ok());
                        let config = AppConfig::load();
                        crate::rpc::discord::DiscordRpc::run_process_monitor(pid, start_time_secs, &config);
                        return Ok(());
                    }
                }
                return Ok(());
            }
            "--help" | "-h" => {
                println!("OxideStrap - High-Performance Roblox Bootstrapper & Launcher");
                println!();
                println!("Usage: oxidestrap.exe [OPTIONS] [URI]");
                println!();
                println!("Arguments:");
                println!("  [URI]            Roblox launch URI (e.g. roblox-player:1+...)");
                println!();
                println!("Options:");
                println!("  --installer      Open the Windows OS (x32/x64) & CPU Compatibility Installer Wizard");
                println!("  --install        Install OxideStrap and register protocol handlers");
                println!("  --uninstall      Unregister protocol handlers and clean shortcuts");
                println!("  --sync-settings           Headlessly synchronize FastFlags, XML FPS cap, and GPU VSync overrides");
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
                if let Some((_, ref path)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
                    let _ = crate::fastflags::manager::FastFlagManager::apply_to_version(path, &config);
                }
            });
            s.spawn(|| {
                crate::fastflags::manager::FastFlagManager::sync_to_installed_studio(&config);
            });
        });
        return Ok(());
    }

    // Check if invoked purely as a safe visual preview of the Studio or Player Splash HUD
    if args.iter().any(|a| a == "--preview-splash-studio") {
        SplashApp::run_preview(true, config)?;
        return Ok(());
    }
    if args.iter().any(|a| a == "--preview-splash") {
        SplashApp::run_preview(false, config)?;
        return Ok(());
    }

    // Check if invoked to show Studio splash loader from UI (--splash-studio [optional_place_file])
    if let Some(splash_idx) = args.iter().position(|a| a == "--splash-studio") {
        let place_path = args.get(splash_idx + 1).map(std::path::Path::new);
        let params = LaunchParams::from_studio_place(place_path);
        SplashApp::run(params, config)?;
        return Ok(());
    }

    // Check if invoked to show Player loader from UI play button (--splash)
    if args.iter().any(|a| a == "--splash") {
        prepare_player_launch_env(config.multi_instance_enabled);
        let params = LaunchParams::default();
        SplashApp::run(params, config)?;
        return Ok(());
    }

    // Check if invoked via URI protocol (roblox-player:, roblox:, roblox-studio:, roblox-studio-auth:)
    if let Some(uri_arg) = args.iter().skip(1).find(|a| LaunchParams::is_supported_uri_arg(a)) {
        let params = LaunchParams::parse(uri_arg);
        if !params.is_studio {
            prepare_player_launch_env(config.multi_instance_enabled);
        }
        SplashApp::run(params, config)?;
        return Ok(());
    }

    // Support -player / --player or -studio / --studio arguments from external launchers / shortcuts
    if let Some(player_idx) = args.iter().position(|a| a == "-player" || a == "--player") {
        if let Some(uri_arg) = args.get(player_idx + 1) {
            prepare_player_launch_env(config.multi_instance_enabled);
            let params = LaunchParams::parse(uri_arg);
            SplashApp::run(params, config)?;
            return Ok(());
        }
    }
    if let Some(studio_idx) = args.iter().position(|a| a == "-studio" || a == "--studio") {
        if let Some(uri_arg) = args.get(studio_idx + 1) {
            let mut params = LaunchParams::parse(uri_arg);
            params.is_studio = true;
            SplashApp::run(params, config)?;
            return Ok(());
        } else {
            let params = LaunchParams::from_studio_place(None);
            SplashApp::run(params, config)?;
            return Ok(());
        }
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
