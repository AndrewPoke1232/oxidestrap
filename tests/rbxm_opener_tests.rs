//! Integration & adversarial tests for OxideStrap v0.3.3 `.rbxm` / `.rbxmx` Roblox Studio Opener.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use oxidestrap::launcher::protocol::LaunchParams;
use oxidestrap::launcher::rbxm_wrapper::{
    is_model_file_path, is_supported_studio_file_path, prepare_studio_file_for_launch,
    wrap_binary_rbxm_bytes, wrap_xml_rbxmx_bytes,
};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(1);

struct TempDirGuard {
    dir: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_rbxm_test_{}_{}_{}",
            tag,
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn enable_test_harness() {
    std::env::set_var("OXIDESTRAP_TEST_HARNESS", "1");
}

#[test]
fn test_extension_detection_and_protocol_helpers() {
    assert!(is_supported_studio_file_path(Path::new("C:\\a\\b\\Rig.rbxm")));
    assert!(is_supported_studio_file_path(Path::new("C:\\a\\b\\Rig.RBXMX")));
    assert!(is_supported_studio_file_path(Path::new("C:\\a\\b\\World.rbxl")));
    assert!(is_supported_studio_file_path(Path::new("C:\\a\\b\\World.RBXLX")));
    assert!(!is_supported_studio_file_path(Path::new("C:\\a\\b\\Notes.txt")));

    assert!(is_model_file_path(Path::new("Model.rbxm")));
    assert!(is_model_file_path(Path::new("Model.rbxmx")));
    assert!(!is_model_file_path(Path::new("Place.rbxl")));
    assert!(!is_model_file_path(Path::new("Place.rbxlx")));

    assert!(LaunchParams::is_supported_studio_file_arg(r#""C:\Downloads\My Model.rbxm""#));
    assert!(!LaunchParams::is_supported_studio_file_arg("--safe-mode"));
    assert!(!LaunchParams::is_supported_studio_file_arg("roblox-studio:1+launchmode:edit"));

    let p = LaunchParams::from_studio_place(Some(Path::new(r"C:\Downloads\R6.rbxm")));
    assert!(p.handshake_summary().contains("Local Model File: R6.rbxm"));
}

#[test]
fn test_prepare_misnamed_xml_as_rbxm_and_collision_free_reopen() {
    enable_test_harness();
    let td = TempDirGuard::new("xml_as_rbxm");

    // XML model saved with `.rbxm` extension (common real-world loophole)
    let xml = r#"<roblox version="4">
  <External>null</External>
  <Item class="Model" referent="RBX0">
    <Properties><string name="Name">SwordModel</string></Properties>
  </Item>
</roblox>"#;
    let src = td.dir.join("SwordModel.rbxm");
    fs::write(&src, xml).unwrap();

    let prep1 = prepare_studio_file_for_launch(&src).expect("first prepare should succeed");
    assert!(prep1.was_wrapped);
    assert_eq!(prep1.root_instance_count, 1);
    assert_eq!(
        prep1.launch_path.extension().and_then(|e| e.to_str()),
        Some("rbxlx"),
        "XML payload misnamed .rbxm must output valid .rbxlx"
    );
    assert!(
        prep1
            .launch_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("[RBXM Preview]")
    );

    // Re-opening the same model while first preview exists must create a collision-free (2) file
    let prep2 = prepare_studio_file_for_launch(&src).expect("second prepare should succeed");
    assert_ne!(prep1.launch_path, prep2.launch_path);
    assert!(
        prep2
            .launch_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("(2)")
    );

    // Original file must remain byte-for-byte untouched
    assert_eq!(fs::read_to_string(&src).unwrap(), xml);

    // Cleanup generated previews
    let _ = fs::remove_file(&prep1.launch_path);
    let _ = fs::remove_file(&prep2.launch_path);
}

#[test]
fn test_prepare_rejects_empty_missing_directory_and_garbage_rbxm() {
    enable_test_harness();
    let td = TempDirGuard::new("invalid");

    assert!(prepare_studio_file_for_launch(&td.dir.join("missing.rbxm")).is_err());
    assert!(prepare_studio_file_for_launch(&td.dir).is_err());

    let empty = td.dir.join("empty.rbxm");
    fs::write(&empty, b"").unwrap();
    assert!(prepare_studio_file_for_launch(&empty).is_err());

    let html_404 = td.dir.join("broken.rbxm");
    fs::write(&html_404, b"<!DOCTYPE html><html>404 Not Found</html>").unwrap();
    assert!(prepare_studio_file_for_launch(&html_404).is_err());

    // Place files pass straight through without wrapping
    let place = td.dir.join("World.rbxl");
    fs::write(&place, b"placeholder").unwrap();
    let prep_place = prepare_studio_file_for_launch(&place).unwrap();
    assert!(!prep_place.was_wrapped);
    assert_eq!(prep_place.launch_path, place);
}

#[test]
fn test_wrap_xml_hybrid_existing_workspace_plus_loose_items_no_duplicate_workspace() {
    let xml = r#"<roblox version="4">
  <Item class="Workspace">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part"><Properties><string name="Name">Existing</string></Properties></Item>
  </Item>
  <Item class="Model"><Properties><string name="Name">LooseModel</string></Properties></Item>
</roblox>"#;
    let (wrapped, roots) = wrap_xml_rbxmx_bytes(xml.as_bytes()).unwrap();
    assert_eq!(roots, 2);
    let out = String::from_utf8(wrapped).unwrap();
    assert_eq!(
        out.matches("<Item class=\"Workspace\">").count(),
        1,
        "Must merge loose model into existing Workspace without duplicating Workspace"
    );
    assert!(out.contains("Existing"));
    assert!(out.contains("LooseModel"));
}

#[test]
fn test_real_world_lz4_and_zstd_rbxm_files_when_present_on_host() {
    enable_test_harness();

    let candidates = [
        PathBuf::from(r"C:\Users\Admin\Downloads\R6.rbxm"),
        PathBuf::from(r"C:\Users\Admin\Downloads\Ro-Volumetrics.rbxm"),
    ];

    for path in &candidates {
        if !path.is_file() {
            continue;
        }
        let raw = fs::read(path).unwrap();
        let (wrapped, roots) = wrap_binary_rbxm_bytes(&raw)
            .unwrap_or_else(|e| panic!("Failed wrapping real {:?}: {}", path, e));
        assert!(roots >= 1, "Expected >= 1 root instance in {:?}", path);
        assert!(wrapped.starts_with(b"<roblox!\x89\xff\r\n\x1a\n"));
        // Re-wrapping the produced .rbxl must also succeed cleanly (idempotent place validation)
        let (rewrapped, _) = wrap_binary_rbxm_bytes(&wrapped)
            .unwrap_or_else(|e| panic!("Output .rbxl for {:?} failed self-parse: {}", path, e));
        assert!(rewrapped.starts_with(b"<roblox!\x89\xff\r\n\x1a\n"));
    }

    // Also validate a live Studio 2026 Zstd-compressed BuiltInPlugin .rbxm if installed
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let versions_dir = PathBuf::from(local_app_data).join("Roblox").join("Versions");
        if let Ok(entries) = fs::read_dir(versions_dir) {
            'outer: for entry in entries.flatten() {
                let plugin_dir = entry
                    .path()
                    .join("BuiltInPlugins")
                    .join("Optimized_Embedded_Signature");
                if let Ok(plugins) = fs::read_dir(plugin_dir) {
                    for p in plugins.flatten() {
                        let pp = p.path();
                        if pp.extension().and_then(|e| e.to_str()) == Some("rbxm") {
                            let raw = fs::read(&pp).unwrap();
                            let (wrapped, _) = wrap_binary_rbxm_bytes(&raw).unwrap_or_else(|e| {
                                panic!("Failed wrapping real Zstd Studio plugin {:?}: {}", pp, e)
                            });
                            assert!(wrapped.starts_with(b"<roblox!\x89\xff\r\n\x1a\n"));
                            // Re-parse our output to prove full structural validity
                            let _ = wrap_binary_rbxm_bytes(&wrapped).unwrap();
                            break 'outer;
                        }
                    }
                }
            }
        }
    }
}
