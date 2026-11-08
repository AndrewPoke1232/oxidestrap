pub mod hardware_probe;
pub mod registry;

use std::fs;
use std::path::{Path, PathBuf};
use crate::config::{AppState, Paths};
use crate::installer::registry::RegistryManager;

pub struct Installer;

impl Installer {
    pub fn get_target_exe_path() -> PathBuf {
        Paths::oxidestrap_dir().join("OxideStrap.exe")
    }

    /// Evaluates whether two file paths refer to the same underlying file,
    /// resolving NT verbatim prefixes (\\?\), symlinks, and Windows case-insensitivity.
    pub fn is_same_file(p1: &Path, p2: &Path) -> bool {
        if p1 == p2 {
            return true;
        }
        if let (Ok(c1), Ok(c2)) = (fs::canonicalize(p1), fs::canonicalize(p2)) {
            if c1 == c2 {
                return true;
            }
        }
        let s1 = p1.to_string_lossy();
        let s2 = p2.to_string_lossy();
        let clean1 = s1.trim_start_matches(r"\\?\").to_lowercase();
        let clean2 = s2.trim_start_matches(r"\\?\").to_lowercase();
        clean1 == clean2
    }

    /// Safely writes an embedded executable payload (`x64` or `x32`) to `target_exe`,
    /// handling active file locks via NTFS rename fallback.
    pub fn ensure_bytes_installed(payload_bytes: &[u8], target_exe: &Path) -> Result<(), String> {
        if payload_bytes.is_empty() {
            return Err("Embedded executable payload is empty.".to_string());
        }

        if let Some(parent) = target_exe.parent() {
            let _ = fs::create_dir_all(parent);
        }

        if target_exe.is_file() {
            if let Ok(dst_meta) = fs::metadata(target_exe) {
                if dst_meta.len() == payload_bytes.len() as u64 {
                    if let Ok(dst_bytes) = fs::read(target_exe) {
                        if dst_bytes == payload_bytes {
                            return Ok(());
                        }
                    }
                }
            }
        }

        match fs::write(target_exe, payload_bytes) {
            Ok(_) => Ok(()),
            Err(err) => {
                let raw_code = err.raw_os_error();
                let is_locked = raw_code == Some(32)
                    || raw_code == Some(5)
                    || err.kind() == std::io::ErrorKind::PermissionDenied;

                if is_locked {
                    let temp_old = target_exe.with_file_name(format!("OxideStrap.old_{}.tmp", std::process::id()));
                    let _ = fs::remove_file(&temp_old);

                    if fs::rename(target_exe, &temp_old).is_ok() {
                        let write_res = fs::write(target_exe, payload_bytes);
                        let _ = fs::remove_file(&temp_old);
                        if let Err(e) = write_res {
                            let _ = fs::rename(&temp_old, target_exe);
                            return Err(format!("Failed to write executable payload: {}", e));
                        }
                        return Ok(());
                    }

                    if target_exe.exists() {
                        return Ok(());
                    }
                }

                Err(format!("Failed to write executable payload: {}", err))
            }
        }
    }

    /// Installs a specific architecture executable payload (`x64` or `x32`) into `%LocalAppData%\OxideStrap\OxideStrap.exe`,
    /// writes embedded icon assets, registers `roblox-player:` protocols, and creates Desktop & Start Menu shortcuts.
    pub fn install_payload_bytes(payload_bytes: &[u8]) -> Result<PathBuf, String> {
        let _ = Paths::ensure_directories();
        let target_exe = Self::get_target_exe_path();

        // Deploy embedded icon assets
        let _ = fs::write(Paths::icon_png_file(), crate::assets::ICON_PNG);
        let _ = fs::write(Paths::icon_ico_file(), crate::assets::ICON_ICO);

        Self::ensure_bytes_installed(payload_bytes, &target_exe)?;

        RegistryManager::register_protocols(&target_exe)?;
        let _ = RegistryManager::register_aumid();
        let _ = Self::create_desktop_shortcut(&target_exe);
        let _ = Self::create_start_menu_shortcut(&target_exe);

        let mut state = AppState::load();
        state.is_installed = true;
        let _ = state.save();

        Ok(target_exe)
    }

    /// Safely copies or updates the executable into %localappdata%\OxideStrap,
    /// defensively handling active background processes, Windows file locks (ERROR_SHARING_VIOLATION),
    /// and pre-existing identical binaries.
    pub fn ensure_binary_installed(current_exe: &Path, target_exe: &Path) -> Result<(), String> {
        if Self::is_same_file(current_exe, target_exe) {
            return Ok(());
        }

        // If target already exists, check if it is already an identical binary
        if target_exe.is_file() {
            if let (Ok(src_meta), Ok(dst_meta)) = (fs::metadata(current_exe), fs::metadata(target_exe)) {
                if src_meta.len() == dst_meta.len() {
                    if let (Ok(src_bytes), Ok(dst_bytes)) = (fs::read(current_exe), fs::read(target_exe)) {
                        if src_bytes == dst_bytes {
                            // Target binary is already identical. No write needed.
                            return Ok(());
                        }
                    }
                }
            }
        }

        // Attempt direct copy
        match fs::copy(current_exe, target_exe) {
            Ok(_) => Ok(()),
            Err(err) => {
                let raw_code = err.raw_os_error();
                let is_locked = raw_code == Some(32) // ERROR_SHARING_VIOLATION
                    || raw_code == Some(5) // ERROR_ACCESS_DENIED
                    || err.kind() == std::io::ErrorKind::PermissionDenied;

                if is_locked {
                    // Windows NTFS allows renaming an executing binary within the same directory volume.
                    let temp_old = target_exe.with_file_name(format!("OxideStrap.old_{}.tmp", std::process::id()));
                    let _ = fs::remove_file(&temp_old);

                    if fs::rename(target_exe, &temp_old).is_ok() {
                        let copy_res = fs::copy(current_exe, target_exe);
                        let _ = fs::remove_file(&temp_old);
                        if let Err(e) = copy_res {
                            let _ = fs::rename(&temp_old, target_exe);
                            return Err(format!("Failed to copy executable: {}", e));
                        }
                        return Ok(());
                    }

                    // If rename also failed because of an active file lock, but the target executable
                    // already exists on disk, allow proceeding with protocol and shortcut registration
                    // rather than failing the entire operation.
                    if target_exe.exists() {
                        eprintln!(
                            "[OxideStrap Installer] Target binary is locked by an active process; using existing installed executable for protocol registration."
                        );
                        return Ok(());
                    }
                }

                Err(format!("Failed to copy executable: {}", err))
            }
        }
    }

    /// Performs self-installation into %localappdata%\OxideStrap
    pub fn install() -> Result<PathBuf, String> {
        let _ = Paths::ensure_directories();
        let current_exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let target_exe = Self::get_target_exe_path();

        // Safely deploy or verify binary in target directory
        Self::ensure_binary_installed(&current_exe, &target_exe)?;

        // Register Windows Registry protocol handlers for roblox-player:
        RegistryManager::register_protocols(&target_exe)?;

        // Register AppUserModelId for Windows notifications
        let _ = RegistryManager::register_aumid();

        // Create Desktop and Start Menu shortcuts
        let _ = Self::create_desktop_shortcut(&target_exe);
        let _ = Self::create_start_menu_shortcut(&target_exe);

        // Update state
        let mut state = AppState::load();
        state.is_installed = true;
        let _ = state.save();

        Ok(target_exe)
    }

    /// Clean uninstallation
    pub fn uninstall() -> Result<(), String> {
        crate::launcher::gpu_driver::restore_default_gpu_presentation();
        let _ = RegistryManager::unregister_protocols();
        let _ = Self::remove_desktop_shortcut();
        let _ = Self::remove_start_menu_shortcut();

        let mut state = AppState::load();
        state.is_installed = false;
        let _ = state.save();

        Ok(())
    }

    pub fn is_installed() -> bool {
        let target_exe = Self::get_target_exe_path();
        target_exe.exists() && RegistryManager::is_registered(&target_exe)
    }

    fn get_desktop_dir() -> Option<PathBuf> {
        std::env::var("USERPROFILE")
            .ok()
            .map(|p| PathBuf::from(p).join("Desktop"))
    }

    fn create_desktop_shortcut(target_exe: &Path) -> std::io::Result<()> {
        if let Some(desktop) = Self::get_desktop_dir() {
            if desktop.exists() {
                let shortcut_path = desktop.join("OxideStrap.url");
                let exe_str = target_exe.to_string_lossy();
                let content = format!(
                    "[InternetShortcut]\nURL=file:///{}\nIconIndex=0\nIconFile={}\n",
                    exe_str.replace('\\', "/"),
                    exe_str
                );
                fs::write(shortcut_path, content)?;
            }
        }
        Ok(())
    }

    fn remove_desktop_shortcut() -> std::io::Result<()> {
        if let Some(desktop) = Self::get_desktop_dir() {
            let shortcut_path = desktop.join("OxideStrap.url");
            if shortcut_path.exists() {
                fs::remove_file(shortcut_path)?;
            }
        }
        Ok(())
    }

    fn get_start_menu_programs_dir() -> Option<PathBuf> {
        std::env::var("APPDATA")
            .ok()
            .map(|p| PathBuf::from(p).join("Microsoft").join("Windows").join("Start Menu").join("Programs"))
    }

    fn create_start_menu_shortcut(target_exe: &Path) -> std::io::Result<()> {
        if let Some(programs_dir) = Self::get_start_menu_programs_dir() {
            if programs_dir.is_dir() {
                let shortcut_path = programs_dir.join("OxideStrap.lnk");
                let ico_path = Paths::icon_ico_file();
                let script = format!(
                    "$ws = New-Object -ComObject WScript.Shell; \
                     $s = $ws.CreateShortcut('{lnk}'); \
                     $s.TargetPath = '{exe}'; \
                     $s.IconLocation = '{ico},0'; \
                     $s.Description = 'OxideStrap Roblox Bootstrapper & Launcher'; \
                     $s.WorkingDirectory = '{workdir}'; \
                     $s.Save();",
                    lnk = shortcut_path.to_string_lossy().replace('\'', "''"),
                    exe = target_exe.to_string_lossy().replace('\'', "''"),
                    ico = ico_path.to_string_lossy().replace('\'', "''"),
                    workdir = Paths::oxidestrap_dir().to_string_lossy().replace('\'', "''"),
                );
                let mut cmd = std::process::Command::new("powershell.exe");
                cmd.args(["-WindowStyle", "Hidden", "-NoProfile", "-NonInteractive", "-Command", &script]);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    // 0x08000000: Suppresses console allocation in CreateProcessW to eliminate window flashing
                    cmd.creation_flags(0x08000000);
                }
                let _ = cmd.status();
            }
        }
        Ok(())
    }

    fn remove_start_menu_shortcut() -> std::io::Result<()> {
        if let Some(programs_dir) = Self::get_start_menu_programs_dir() {
            let shortcut_path = programs_dir.join("OxideStrap.lnk");
            if shortcut_path.exists() {
                let _ = fs::remove_file(shortcut_path);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_same_file_exact_and_case() {
        let p1 = Path::new(r"C:\Test\OxideStrap.exe");
        let p2 = Path::new(r"c:\test\oxidestrap.exe");
        assert!(Installer::is_same_file(p1, p2));

        let p_verbatim = Path::new(r"\\?\C:\Test\OxideStrap.exe");
        assert!(Installer::is_same_file(p1, p_verbatim));
    }

    #[test]
    fn test_ensure_binary_installed_same_file_noop() {
        let temp = std::env::temp_dir().join(format!("oxidestrap_same_test_{}.tmp", std::process::id()));
        let _ = fs::write(&temp, b"dummy binary data");
        let res = Installer::ensure_binary_installed(&temp, &temp);
        assert!(res.is_ok());
        let _ = fs::remove_file(&temp);
    }

    #[test]
    fn test_ensure_binary_installed_identical_bytes_noop() {
        let dir = std::env::temp_dir().join(format!("oxidestrap_ident_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let src = dir.join("src.exe");
        let dst = dir.join("dst.exe");
        let payload = b"OxideStrap PE binary payload mock 12345";
        fs::write(&src, payload).unwrap();
        fs::write(&dst, payload).unwrap();

        let res = Installer::ensure_binary_installed(&src, &dst);
        assert!(res.is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_ensure_binary_installed_copy_fresh() {
        let dir = std::env::temp_dir().join(format!("oxidestrap_copy_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let src = dir.join("src.exe");
        let dst = dir.join("dst.exe");
        fs::write(&src, b"new binary version 2.0").unwrap();

        let res = Installer::ensure_binary_installed(&src, &dst);
        assert!(res.is_ok());
        assert_eq!(fs::read(&dst).unwrap(), b"new binary version 2.0");

        let _ = fs::remove_dir_all(&dir);
    }
}
