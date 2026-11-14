#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod fastflags;
mod installer;
mod launcher;
mod mods;
mod rpc;
mod ui;
pub mod assets;

use std::env;
use config::AppConfig;
use installer::Installer;
use launcher::protocol::LaunchParams;
use ui::app::MainWindow;
use ui::splash::SplashApp;




fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    let config = AppConfig::load();

    // Headless settings & GPU VSync/DirectX synchronization without touching running sessions
    if args.get(1).map(|s| s.as_str()) == Some("--sync-settings") {
        let _ = crate::launcher::gpu_driver::sync_gpu_presentation_force(config.target_fps);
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
        if let Some((_, ref path)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
            let _ = crate::fastflags::manager::FastFlagManager::apply_to_version(path, &config);
        }
        crate::fastflags::manager::FastFlagManager::sync_to_installed_studio(&config);
        return Ok(());
    }

    // Initialize Multi-Instance mutex if configured
    crate::launcher::process::set_multi_instance_enabled(config.multi_instance_enabled);

    // Clean up any stale headless zombie Roblox processes lingering from prior sessions
    crate::launcher::process::clean_orphan_roblox_zombies();

    // Cold Start / Boot sanitation:
    // Live game server details and ping are strictly transient runtime states.
    // If Roblox is not running on cold boot, purge any transient server state and ensure state.json is clean.
    if !crate::launcher::process::is_roblox_running() {
        crate::launcher::server_tracker::ActiveServerState::clear();
        let mut state = config::AppState::load_raw();
        state.last_server_ip = None;
        state.last_server_location = None;
        state.last_server_ping = None;
        state.server_status = config::ServerStatus::NotRunning;
        let _ = state.save();
    }

    // Check if invoked via URI protocol (roblox-player:, roblox:, roblox-studio:, roblox-studio-auth:)
    if let Some(uri_arg) = args.iter().skip(1).find(|a| LaunchParams::is_supported_uri_arg(a)) {
        let params = LaunchParams::parse(uri_arg);
        SplashApp::run(params, config)?;
        return Ok(());
    }

    // Support -player / --player or -studio / --studio arguments from external launchers / shortcuts
    if let Some(player_idx) = args.iter().position(|a| a == "-player" || a == "--player") {
        if let Some(uri_arg) = args.get(player_idx + 1) {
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
        let params = LaunchParams::default();
        SplashApp::run(params, config)?;
        return Ok(());
    }

    // Check specific CLI flags
    if args.len() > 1 {
        match args[1].as_str() {
            "--watch" => {
                if let Some(pid_str) = args.get(2) {
                    if let Ok(pid) = pid_str.parse::<u32>() {
                        let start_time_secs = args.get(3).and_then(|s| s.parse::<u64>().ok());
                        crate::rpc::discord::DiscordRpc::run_process_monitor(pid, start_time_secs, &config);
                        return Ok(());
                    }
                }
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
            "--menu" => {
                MainWindow::run()?;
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
                println!("  --menu                    Open the Configuration & Modding GUI");
                println!("  -h, --help       Print help information");
                return Ok(());
            }
            _ => {}
        }
    }

    // Default action: Open Configuration Dashboard
    MainWindow::run()?;
    Ok(())
}
