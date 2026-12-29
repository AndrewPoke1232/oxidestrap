#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_os = "windows"))]
compile_error!("OxideStrap Installer is strictly compatible with Windows ONLY (macOS is not supported).");

use oxidestrap::installer::hardware_probe::HardwareDiagnosticReport;
use oxidestrap::ui::installer_wizard::{InstallerPayloads, InstallerWizardApp};

const EMBEDDED_X64_EXE: &[u8] = include_bytes!("../../dist/x64/OxideStrap.exe");
const EMBEDDED_X32_EXE: &[u8] = include_bytes!("../../dist/x32/OxideStrap.exe");

fn attach_parent_console_if_available() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();

    if args
        .iter()
        .skip(1)
        .any(|a| a == "--help" || a == "-h" || a == "/?")
    {
        attach_parent_console_if_available();
        println!("OxideStrap Windows Installer");
        println!("Usage:");
        println!("  OxideStrap-Installer.exe             Launch interactive GUI installer");
        println!("  OxideStrap-Installer.exe --report    Print hardware & architecture diagnostic report");
        println!("  OxideStrap-Installer.exe --help      Show this help message");
        return Ok(());
    }

    if args.iter().skip(1).any(|a| a == "--report") {
        attach_parent_console_if_available();
        let report = HardwareDiagnosticReport::gather();
        println!("=== OxideStrap Windows Hardware & Architecture Diagnostic ===");
        println!("OS Edition:            {}", report.os_product_name);
        println!("Native OS Arch:        {}", report.native_os_arch.display_title());
        println!("CPU Model:             {} ({} Logical Cores)", report.cpu_brand, report.cpu_logical_cores);
        println!("Instruction Sets:      {}", report.supported_instruction_sets_summary());
        println!("CPU Compatibility:     {}", report.cpu_compat_tier.badge_text());
        println!("Right Executable:      {}", report.recommended_binary.label());
        println!("Distribution Path:     {}", report.recommended_binary.relative_dist_path());
        println!("Reason:                {}", report.recommendation_reason);
        return Ok(());
    }

    InstallerWizardApp::run(InstallerPayloads {
        x64_bytes: EMBEDDED_X64_EXE,
        x32_bytes: EMBEDDED_X32_EXE,
    })?;

    Ok(())
}
