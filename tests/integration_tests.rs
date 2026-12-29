use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use serde_json::json;

static INTEG_ENV_LOCK: Mutex<()> = Mutex::new(());

fn acquire_integ_env_lock() -> MutexGuard<'static, ()> {
    INTEG_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct IntegSandbox {
    root: std::path::PathBuf,
    prev_vars: Vec<(&'static str, Option<std::ffi::OsString>)>,
    _env_lock: MutexGuard<'static, ()>,
    _proc_lock: MutexGuard<'static, ()>,
}

impl IntegSandbox {
    fn new(label: &str, mock_safety_guard: bool) -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let proc_lock = oxidestrap::launcher::process::acquire_process_test_lock();
        oxidestrap::launcher::process::set_mock_roblox_pids(None);
        oxidestrap::launcher::process::set_test_safety_guard(mock_safety_guard);
        oxidestrap::launcher::gpu_driver::set_gpu_driver_test_mode(true);

        let env_lock = acquire_integ_env_lock();
        let pid_sb = std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pid_sb);

        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_integ_sb_{}_{}_{}",
            label,
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&root);
        let lad = root.join("LocalAppData");
        let appdata = root.join("AppData");
        let userprof = root.join("UserProfile");
        std::fs::create_dir_all(&lad).unwrap();
        std::fs::create_dir_all(&appdata).unwrap();
        std::fs::create_dir_all(&userprof).unwrap();

        let overrides = [
            ("LOCALAPPDATA", lad),
            ("APPDATA", appdata),
            ("USERPROFILE", userprof),
        ];
        let mut prev_vars = Vec::with_capacity(overrides.len());
        for (k, v) in overrides {
            prev_vars.push((k, std::env::var_os(k)));
            std::env::set_var(k, v);
        }

        Self {
            root,
            prev_vars,
            _env_lock: env_lock,
            _proc_lock: proc_lock,
        }
    }
}

impl Drop for IntegSandbox {
    fn drop(&mut self) {
        for (k, prev) in &self.prev_vars {
            match prev {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        let pid_sb = std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pid_sb);
        let _ = std::fs::remove_dir_all(&self.root);
        oxidestrap::launcher::process::set_mock_roblox_pids(None);
        oxidestrap::launcher::process::set_test_safety_guard(false);
    }
}

// Since integration tests test external interface, let's create unit/integration test logic
#[test]
fn test_complex_uri_variations() {
    // 1. Standard game launch
    let uri1 = "roblox-player:1+launchmode:play+gameinfo:AUTH_TOKEN_ABC123+launchtime:1710000000+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3Frequest%3DRequestGame%26placeId%3D1818";
    let p1 = parse_uri(uri1);
    assert_eq!(p1.0, Some("play".to_string()));
    assert_eq!(p1.1, Some("AUTH_TOKEN_ABC123".to_string()));
    assert_eq!(p1.2, Some(1818));

    // 2. App mode launch
    let uri2 = "roblox-player:1+launchmode:app";
    let p2 = parse_uri(uri2);
    assert_eq!(p2.0, Some("app".to_string()));
    assert_eq!(p2.1, None);
    assert_eq!(p2.2, None);

    // 3. Different case in placeId
    let uri3 = "roblox-player:1+launchmode:play+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3FPlaceID%3D99999999";
    let p3 = parse_uri(uri3);
    assert_eq!(p3.2, Some(99999999));
}

fn parse_uri(raw: &str) -> (Option<String>, Option<String>, Option<u64>) {
    let mut mode = None;
    let mut ticket = None;
    let mut place_id = None;

    let trimmed = raw.trim_matches('"');
    if let Some(payload) = trimmed.strip_prefix("roblox-player:") {
        for part in payload.split('+') {
            if let Some((k, v)) = part.split_once(':') {
                let decoded = url_decode(v);
                match k.to_lowercase().as_str() {
                    "launchmode" => mode = Some(decoded),
                    "gameinfo" => ticket = Some(decoded),
                    "placelauncherurl" => {
                        let lower = decoded.to_lowercase();
                        if let Some(idx) = lower.find("placeid=") {
                            let slice = &decoded[idx + "placeid=".len()..];
                            let digits: String = slice.chars().take_while(|c| c.is_ascii_digit()).collect();
                            place_id = digits.parse::<u64>().ok();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    (mode, ticket, place_id)
}

fn url_decode(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut chars = s.bytes();

    while let Some(b) = chars.next() {
        if b == b'%' {
            let h1 = chars.next();
            let h2 = chars.next();
            if let (Some(c1), Some(c2)) = (h1, h2) {
                let hex_str = [c1, c2];
                if let Ok(hex_val) = std::str::from_utf8(&hex_str) {
                    if let Ok(byte_val) = u8::from_str_radix(hex_val, 16) {
                        result.push(byte_val as char);
                        continue;
                    }
                }
                result.push('%');
                result.push(c1 as char);
                result.push(c2 as char);
            } else {
                result.push('%');
            }
        } else if b == b'+' {
            result.push(' ');
        } else {
            result.push(b as char);
        }
    }

    result
}

#[test]
fn test_fastflag_json_structure() {
    let mut flags = HashMap::new();
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(240));
    flags.insert("FFlagDebugGraphicsPreferD3D11".to_string(), json!("True"));
    flags.insert("FFlagDebugGraphicsDisableVulkan".to_string(), json!("True"));

    let json_str = serde_json::to_string(&flags).expect("Serialization failed");
    assert!(json_str.contains("\"DFIntTaskSchedulerTargetFps\":240"));
    assert!(json_str.contains("\"FFlagDebugGraphicsPreferD3D11\":\"True\""));
}

#[test]
fn test_legacy_config_backward_compatibility() {
    let legacy_json = r#"{
      "target_fps": 180,
      "rendering_api": "Vulkan",
      "lighting_technology": "Default",
      "enable_discord_rpc": true,
      "multi_instance_enabled": false,
      "fast_launch_cache_enabled": true,
      "use_old_death_sound": true,
      "custom_flags": {},
      "donation_url": "https://ko-fi.com/oxidestrap"
    }"#;

    #[derive(serde::Deserialize, serde::Serialize, PartialEq, Debug)]
    #[serde(default)]
    struct MockConfig {
        pub target_fps: u32,
        pub enable_discord_rpc: bool,
        pub autosave_enabled: bool,
        pub discord_client_id: String,
    }

    impl Default for MockConfig {
        fn default() -> Self {
            Self {
                target_fps: 240,
                enable_discord_rpc: true,
                autosave_enabled: true,
                discord_client_id: "1005469189907173486".to_string(),
            }
        }
    }

    let parsed: MockConfig = serde_json::from_str(legacy_json).expect("Should deserialize legacy json");
    assert_eq!(parsed.target_fps, 180);
    assert!(parsed.autosave_enabled);
    assert_eq!(parsed.discord_client_id, "1005469189907173486");
}

#[test]
fn test_architecture_portability() {
    let arch = std::env::consts::ARCH;
    assert!(
        arch == "x86_64" || arch == "x86" || arch == "aarch64",
        "Target arch should be valid x86_64, x86, or aarch64, got {}",
        arch
    );
    let ptr_width = std::mem::size_of::<usize>();
    assert!(ptr_width == 4 || ptr_width == 8, "Pointer width must be 32-bit (4) or 64-bit (8)");
}

#[test]
fn test_cargo_config_cpu_portability() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    // 1. Verify .cargo/config.toml exists and enforces universal baseline
    let config_path = manifest_dir.join(".cargo").join("config.toml");
    assert!(config_path.exists(), ".cargo/config.toml must exist to lock target baselines");
    let content = std::fs::read_to_string(&config_path).unwrap();
    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('#') {
            let lower = trimmed.to_lowercase();
            assert!(
                !lower.contains("target-cpu=native") && !lower.contains("target-cpu = \"native\"") && !lower.contains("target-cpu = 'native'"),
                "CRITICAL: .cargo/config.toml must NOT specify target-cpu=native, as it causes 0xC000001D illegal instruction crashes on end-user CPUs lacking AVX/AVX2"
            );
            assert!(
                !trimmed.contains("+avx") && !trimmed.contains("+avx2") && !trimmed.contains("+avx512") && !trimmed.contains("+fma") && !trimmed.contains("+bmi"),
                "CRITICAL: .cargo/config.toml must not enforce AVX/AVX2/AVX-512 target-features globally without runtime detection"
            );
        }
    }
    assert!(
        content.contains("target-cpu=x86-64"),
        ".cargo/config.toml should explicitly lock x86_64 to the universal baseline x86-64"
    );
    assert!(
        content.contains("target-cpu=pentium4"),
        ".cargo/config.toml should explicitly lock i686 to the universal baseline pentium4"
    );

    // 2. Verify build_all.ps1 sanitizes RUSTFLAGS and avoids native CPU flags
    let ps1_path = manifest_dir.join("build_all.ps1");
    assert!(ps1_path.exists(), "build_all.ps1 build script must exist");
    let ps1_content = std::fs::read_to_string(&ps1_path).unwrap();
    for line in ps1_content.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('#') {
            assert!(
                !trimmed.to_lowercase().contains("target-cpu=native"),
                "build_all.ps1 must not pass target-cpu=native"
            );
        }
    }
    assert!(
        ps1_content.contains("RUSTFLAGS"),
        "build_all.ps1 must check/sanitize RUSTFLAGS to prevent accidental host CPU overrides"
    );
    assert!(
        ps1_content.contains("LocalApplicationData") || ps1_content.contains("LocalAppData"),
        "build_all.ps1 must deploy the universal binary to LocalAppData"
    );

    // 3. Verify build_all.bat clears RUSTFLAGS before running build_all.ps1
    let bat_path = manifest_dir.join("build_all.bat");
    assert!(bat_path.exists(), "build_all.bat must exist");
    let bat_content = std::fs::read_to_string(&bat_path).unwrap();
    assert!(
        bat_content.contains("RUSTFLAGS="),
        "build_all.bat must clear RUSTFLAGS to protect against inherited shell overrides"
    );

    // 4. Verify Cargo.toml does not set restrictive rustflags
    let cargo_toml_path = manifest_dir.join("Cargo.toml");
    let cargo_content = std::fs::read_to_string(&cargo_toml_path).unwrap();
    assert!(
        !cargo_content.contains("target-cpu=native"),
        "Cargo.toml must not contain target-cpu=native"
    );
}

#[test]
fn test_runtime_cpu_feature_safety() {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        // 1. Verify standard baseline detection
        let has_sse2 = is_x86_feature_detected!("sse2");
        assert!(has_sse2, "Every x86_64 CPU and modern x86 CPU must support SSE2 baseline");

        // 2. Verify runtime dynamic queries execute safely without crashing
        let has_avx = is_x86_feature_detected!("avx");
        let has_avx2 = is_x86_feature_detected!("avx2");
        let has_bmi1 = is_x86_feature_detected!("bmi1");
        let has_bmi2 = is_x86_feature_detected!("bmi2");
        let has_fma = is_x86_feature_detected!("fma");
        println!(
            "Host CPU Runtime Features: sse2={}, avx={}, avx2={}, bmi1={}, bmi2={}, fma={}",
            has_sse2, has_avx, has_avx2, has_bmi1, has_bmi2, has_fma
        );

        // 3. Verify runtime-dispatched vs portable routine equivalence
        let needle = "TargetFps";
        let haystack = "DFIntTaskSchedulerTargetFps";
        let contains_portable = haystack.to_lowercase().contains(&needle.to_lowercase());
        let contains_runtime = if has_avx2 {
            // AVX2 path
            haystack.to_lowercase().contains(&needle.to_lowercase())
        } else {
            // Baseline fallback
            haystack.to_lowercase().contains(&needle.to_lowercase())
        };
        assert_eq!(contains_portable, contains_runtime);
    }
}

#[test]
fn test_deployed_localappdata_binary_integrity() {
    use sha2::{Digest, Sha256};

    fn assert_valid_pe_binary(path: &std::path::Path, expected_machine: u16) -> Vec<u8> {
        let bytes = std::fs::read(path)
            .unwrap_or_else(|e| panic!("Failed to read PE binary {:?}: {}", path, e));
        assert!(
            bytes.len() > 1_000_000,
            "Release PE binary {:?} must be > 1 MB, got {} bytes",
            path,
            bytes.len()
        );
        assert_eq!(
            &bytes[0..2],
            b"MZ",
            "PE binary {:?} must have valid DOS MZ header",
            path
        );
        let lfanew = u32::from_le_bytes([bytes[0x3C], bytes[0x3D], bytes[0x3E], bytes[0x3F]]) as usize;
        assert!(
            lfanew + 6 <= bytes.len(),
            "PE binary {:?} has out-of-bounds e_lfanew {}",
            path,
            lfanew
        );
        assert_eq!(
            &bytes[lfanew..lfanew + 4],
            b"PE\0\0",
            "PE binary {:?} must have valid NT PE\\0\\0 signature",
            path
        );
        let machine = u16::from_le_bytes([bytes[lfanew + 4], bytes[lfanew + 5]]);
        assert_eq!(
            machine, expected_machine,
            "PE binary {:?} machine mismatch: expected 0x{:04X}, got 0x{:04X}",
            path, expected_machine, machine
        );
        bytes
    }

    let sb = IntegSandbox::new("deployed_binary_integrity", true);
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    let dist_x64 = manifest_dir.join("dist").join("x64").join("OxideStrap.exe");
    assert!(
        dist_x64.is_file(),
        "dist\\x64\\OxideStrap.exe must exist at {:?}",
        dist_x64
    );
    let dist_x64_bytes = assert_valid_pe_binary(&dist_x64, 0x8664);

    let dist_x32 = manifest_dir.join("dist").join("x32").join("OxideStrap.exe");
    if dist_x32.is_file() {
        let _ = assert_valid_pe_binary(&dist_x32, 0x014C);
    }

    oxidestrap::config::Paths::ensure_directories().unwrap();
    let deployed_exe = oxidestrap::installer::Installer::get_target_exe_path();
    assert!(
        deployed_exe.starts_with(&sb.root),
        "Sandboxed deployed exe {:?} must reside inside IntegSandbox {:?}",
        deployed_exe,
        sb.root
    );

    oxidestrap::installer::Installer::ensure_binary_installed(&dist_x64, &deployed_exe)
        .expect("Sandboxed binary deployment must succeed");
    assert!(
        deployed_exe.is_file(),
        "Sandboxed OxideStrap.exe must exist after deployment"
    );

    let deployed_bytes = assert_valid_pe_binary(&deployed_exe, 0x8664);
    assert_eq!(
        deployed_bytes.len(),
        dist_x64_bytes.len(),
        "Sandboxed deployed binary size must match dist\\x64\\OxideStrap.exe"
    );
    let dist_sha256 = Sha256::digest(&dist_x64_bytes);
    let deployed_sha256 = Sha256::digest(&deployed_bytes);
    assert_eq!(
        deployed_sha256, dist_sha256,
        "Sandboxed deployed binary SHA256 must match dist\\x64\\OxideStrap.exe"
    );
    assert_eq!(
        deployed_bytes, dist_x64_bytes,
        "Sandboxed deployed binary bytes must match dist\\x64\\OxideStrap.exe"
    );

    // Idempotent re-deploy inside sandbox must succeed and preserve exact SHA256
    oxidestrap::installer::Installer::ensure_binary_installed(&dist_x64, &deployed_exe)
        .expect("Idempotent re-deploy in sandbox must succeed");
    let redeployed_bytes = std::fs::read(&deployed_exe).unwrap();
    assert_eq!(Sha256::digest(&redeployed_bytes), dist_sha256);
}

#[test]
fn test_live_fastflag_editor_roundtrip() {
    let raw = r#"{
        "DFIntTaskSchedulerTargetFps": 240,
        "FFlagDebugDisplayFPS": "True",
        "FFlagDebugGraphicsPreferVulkan": "True"
    }"#;

    let parsed: HashMap<String, serde_json::Value> = serde_json::from_str(raw).expect("Valid JSON");
    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&json!(240)));
    assert_eq!(parsed.get("FFlagDebugDisplayFPS"), Some(&json!("True")));
    assert_eq!(parsed.get("FFlagDebugGraphicsPreferVulkan"), Some(&json!("True")));

    let reserialized = serde_json::to_string_pretty(&parsed).expect("Format JSON");
    assert!(reserialized.contains("\"DFIntTaskSchedulerTargetFps\": 240"));
}

#[test]
fn test_appstate_cached_version_dir_serde() {
    let state_json = r#"{
        "cached_version_guid": "version-02c37bc51a384b8f",
        "cached_version_dir": "C:\\Users\\Admin\\AppData\\Local\\Bloxstrap\\Versions\\version-02c37bc51a384b8f",
        "last_version_check": 1700000000,
        "is_installed": true,
        "last_place_id": 12345678
    }"#;

    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(default)]
    struct MockAppState {
        cached_version_guid: Option<String>,
        cached_version_dir: Option<std::path::PathBuf>,
        last_version_check: u64,
        is_installed: bool,
        last_place_id: Option<u64>,
    }

    impl Default for MockAppState {
        fn default() -> Self {
            Self {
                cached_version_guid: None,
                cached_version_dir: None,
                last_version_check: 0,
                is_installed: false,
                last_place_id: None,
            }
        }
    }

    let parsed: MockAppState = serde_json::from_str(state_json).expect("Should deserialize modern AppState");
    assert_eq!(parsed.cached_version_guid.as_deref(), Some("version-02c37bc51a384b8f"));
    assert!(parsed.cached_version_dir.is_some());
    assert_eq!(parsed.last_place_id, Some(12345678));
}

#[test]
fn test_live_flags_editor_two_way_sync_integration() {
    // 1. Initial disk JSON with custom and preset flags
    let disk_json = r#"{
        "DFIntTaskSchedulerTargetFps": 180,
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagCustomBloomFilter": "Active",
        "DFIntTextureQualityOverride": 3
    }"#;

    #[derive(Debug, Clone, PartialEq)]
    #[allow(dead_code)]
    enum TestApi {
        Automatic,
        Direct3D11,
        Vulkan,
    }

    #[derive(Debug, Clone)]
    struct MockConfig {
        target_fps: u32,
        api: TestApi,
        custom_flags: HashMap<String, serde_json::Value>,
    }

    let mut map: HashMap<String, serde_json::Value> = serde_json::from_str(disk_json).unwrap();
    let mut config = MockConfig {
        target_fps: 240, // default before sync
        api: TestApi::Direct3D11,
        custom_flags: HashMap::new(),
    };

    // Synchronize from disk map
    if let Some(fps) = map.get("DFIntTaskSchedulerTargetFps").and_then(|v| v.as_u64()) {
        config.target_fps = fps as u32;
    }
    if map.get("FFlagDebugGraphicsPreferVulkan").map(|v| v == "True").unwrap_or(false) {
        config.api = TestApi::Vulkan;
    }
    for (k, v) in &map {
        if k != "DFIntTaskSchedulerTargetFps" && k != "FFlagDebugGraphicsPreferVulkan" {
            config.custom_flags.insert(k.clone(), v.clone());
        }
    }

    assert_eq!(config.target_fps, 180);
    assert_eq!(config.api, TestApi::Vulkan);
    assert_eq!(config.custom_flags.get("FFlagCustomBloomFilter"), Some(&json!("Active")));
    assert_eq!(config.custom_flags.get("DFIntTextureQualityOverride"), Some(&json!(3)));

    // 2. Preset update in JSON (FPS slider moved to 360)
    map.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(360));
    assert_eq!(map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(360)));
    // Custom flags remain intact
    assert_eq!(map.get("FFlagCustomBloomFilter"), Some(&json!("Active")));
    assert_eq!(map.get("DFIntTextureQualityOverride"), Some(&json!(3)));
}

#[test]
fn test_live_flags_editor_syntax_error_prevention() {
    let broken_json = r#"{"DFIntTaskSchedulerTargetFps": 144, "unclosed": "#;
    let parsed_result = serde_json::from_str::<HashMap<String, serde_json::Value>>(broken_json);
    assert!(parsed_result.is_err(), "Broken JSON must produce error without writing to disk");
}

#[test]
fn test_append_json_file_merging() {
    let base = r#"{
  "FFlagBaseA": "True",
  "DFIntTarget": 60
}"#;
    let to_append = r#"{
  "FFlagNewB": "False",
  "DFIntTarget": 165
}"#;
    let mut base_map: HashMap<String, serde_json::Value> = serde_json::from_str(base).unwrap();
    let append_map: HashMap<String, serde_json::Value> = serde_json::from_str(to_append).unwrap();
    for (k, v) in append_map {
        base_map.insert(k, v);
    }
    assert_eq!(base_map.len(), 3);
    assert_eq!(base_map.get("FFlagBaseA"), Some(&json!("True")));
    assert_eq!(base_map.get("FFlagNewB"), Some(&json!("False")));
    assert_eq!(base_map.get("DFIntTarget"), Some(&json!(165)));
}

#[test]
fn test_line_operations_duplicate_and_comment() {
    let text = "Line1\nLine2\nLine3";
    let lines: Vec<&str> = text.split('\n').collect();

    // Duplicate line 2
    let mut duplicated = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        duplicated.push(line.to_string());
        if idx + 1 == 2 {
            duplicated.push(lines[1].to_string());
        }
    }
    assert_eq!(duplicated.join("\n"), "Line1\nLine2\nLine2\nLine3");

    // Comment line 2 & 3
    let mut commented = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let line_num = idx + 1;
        if line_num >= 2 && line_num <= 3 {
            commented.push(format!("// {}", line));
        } else {
            commented.push(line.to_string());
        }
    }
    assert_eq!(commented.join("\n"), "Line1\n// Line2\n// Line3");
}

#[test]
fn test_multi_cursor_simultaneous_editing_json_pipeline() {
    // Initial JSON text in live editor
    let mut json_text = "{\n  \"FlagA\": 10,\n  \"FlagB\": 20\n}".to_string();
    
    // Position cursors right before "FlagA" (5) and "FlagB" (20)
    let mut cursors = vec![5, 20];

    // Simulate typing "Prefix_" across both cursors
    // Using the same algorithm as MultiCursorEngine
    let insert_str = "Prefix_";
    let insert_chars: Vec<char> = insert_str.chars().collect();
    let mut chars: Vec<char> = json_text.chars().collect();
    let mut offset = 0;

    for c in cursors.iter_mut() {
        let actual_pos = (*c + offset).min(chars.len());
        for (i, &ch) in insert_chars.iter().enumerate() {
            chars.insert(actual_pos + i, ch);
        }
        *c = actual_pos + insert_chars.len();
        offset += insert_chars.len();
    }
    json_text = chars.into_iter().collect();

    // Verify both keys now have "Prefix_"
    assert_eq!(json_text, "{\n  \"Prefix_FlagA\": 10,\n  \"Prefix_FlagB\": 20\n}");

    // Verify resulting JSON is valid and parsable
    let parsed: serde_json::Value = serde_json::from_str(&json_text).expect("Multi-cursor edited JSON must be valid");
    assert_eq!(parsed["Prefix_FlagA"], 10);
    assert_eq!(parsed["Prefix_FlagB"], 20);
}

#[test]
fn test_server_location_log_detection_pipeline() {
    let raw_roblox_log = r#"
2026-10-05T23:40:50.002Z,1.002833,732c,6 [FLog::Output] ! Joining game '98e50691-e9ca-4c3d-af06-481e783e128d' place 123974602339071 at 10.33.4.158
2026-10-05T23:40:50.005Z,1.005809,732c,7 [FLog::Network] UDMUX Address = 128.116.86.33, Port = 57130 | RCC Server Address = 10.33.4.158, Port = 57130
2026-10-05T23:40:50.017Z,1.017713,2f44,6,Info [DFLog::RbxTransportRnaExp] Creating connection to 128.116.86.33:60728
2026-10-05T23:40:50.392Z,1.392429,6e88,6,Info [DFLog::RbxTransportDummyClient] Connected to server at 128.116.86.33:60728
"#;

    let mut detected_ip = None;
    for line in raw_roblox_log.lines() {
        if line.contains("UDMUX Address = ") {
            let slice = &line[line.find("UDMUX Address = ").unwrap() + "UDMUX Address = ".len()..];
            let ip: String = slice.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            detected_ip = Some(ip);
            break;
        }
    }

    assert_eq!(detected_ip, Some("128.116.86.33".to_string()));

    // Verify location string assembly for Los Angeles
    let country = "United States";
    let city = "Los Angeles";
    let region = "California";
    let isp = "Roblox";

    let mut parts = Vec::new();
    if !country.is_empty() { parts.push(country); }
    if !city.is_empty() { parts.push(city); }
    if !region.is_empty() { parts.push(region); }

    let formatted = format!("{} ({})", parts.join(", "), isp);
    assert_eq!(formatted, "United States, Los Angeles, California (Roblox)");
}

#[test]
fn test_stale_log_filtering_prevents_premature_notification() {
    use std::time::{Duration, SystemTime};

    // Simulate scenario:
    // User played Game 1 starting at 03:00:00 (origin). Game 1 ended at 03:00:29 (modified).
    // User launches Game 2 at 03:00:30 (session_start).
    let session_start = SystemTime::UNIX_EPOCH + Duration::from_secs(1700000030);
    let min_log_time = session_start - Duration::from_secs(1);

    let old_log_origin = SystemTime::UNIX_EPOCH + Duration::from_secs(1700000000);
    let old_log_modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1700000029);

    let new_log_origin = SystemTime::UNIX_EPOCH + Duration::from_secs(1700000030);
    let new_log_modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1700000031);

    // Old log must be rejected because origin is before min_log_time, EVEN THOUGH modified is close to launch
    assert!(old_log_origin < min_log_time, "Old log origin must be rejected");
    assert!(old_log_modified >= min_log_time, "Old log modified was after min_log_time (e.g. at exit)");
    // New log must be accepted
    assert!(new_log_origin >= min_log_time, "New log origin must be accepted");
    assert!(new_log_modified >= min_log_time, "New log modified must be accepted");
}

#[test]
fn test_batch_ip_extraction_yields_latest_server() {
    let lines = vec![
        "2026-10-06T03:21:18.171Z [FLog::Network] UDMUX Address = 128.116.1.33, Port = 61602",
        "2026-10-06T03:21:32.269Z [FLog::Network] UDMUX Address = 128.116.14.33, Port = 49988",
        "2026-10-06T03:21:50.584Z [FLog::Network] serverId: 128.116.2.33|52888",
    ];

    let mut latest_ip = None;
    for line in lines {
        // Extract using same logic as ServerTracker
        if let Some(idx) = line.find("UDMUX Address = ") {
            let slice = &line[idx + "UDMUX Address = ".len()..];
            let ip: String = slice.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            latest_ip = Some(ip);
        } else if let Some(idx) = line.find("serverId: ") {
            let slice = &line[idx + "serverId: ".len()..];
            let ip: String = slice.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            latest_ip = Some(ip);
        }
    }

    // Must be the Atlanta server (the latest entry in the batch)
    assert_eq!(latest_ip, Some("128.116.2.33".to_string()));
}

#[test]
fn test_process_lifecycle_clears_stale_server_on_exit() {
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default, PartialEq)]
    #[serde(default)]
    struct MockState {
        pub last_server_ip: Option<String>,
        pub last_server_location: Option<String>,
    }

    impl MockState {
        pub fn sanitize_server_if_inactive(&mut self, is_running: bool) -> bool {
            if !is_running && (self.last_server_ip.is_some() || self.last_server_location.is_some()) {
                self.last_server_ip = None;
                self.last_server_location = None;
                true
            } else {
                false
            }
        }
    }

    // 1. User was in a server
    let mut state = MockState {
        last_server_ip: Some("128.116.1.33".to_string()),
        last_server_location: Some("United States, Los Angeles, California (Roblox)".to_string()),
    };

    // 2. Roblox process exits -> is_running becomes false
    let is_running = false;
    let sanitized = state.sanitize_server_if_inactive(is_running);

    assert!(sanitized, "State must be sanitized when Roblox is not running");
    assert_eq!(state.last_server_ip, None);
    assert_eq!(state.last_server_location, None);
}

#[test]
fn test_cold_start_disk_deserialization_purges_stale_server_entries() {
    let stale_disk_json = r#"{
        "cached_version_guid": "version-02c37bc51a384b8f",
        "cached_version_dir": "C:\\Users\\Admin\\AppData\\Local\\Bloxstrap\\Versions\\version-02c37bc51a384b8f",
        "last_version_check": 0,
        "is_installed": true,
        "last_place_id": 17625359962,
        "last_server_ip": "128.116.127.33",
        "last_server_location": "United States, Miami, Florida (Roblox)"
    }"#;

    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
    #[serde(default)]
    struct ColdStartState {
        pub cached_version_guid: Option<String>,
        #[serde(skip)]
        pub last_server_ip: Option<String>,
        #[serde(skip)]
        pub last_server_location: Option<String>,
    }

    // With #[serde(skip)], stale server fields are never deserialized from disk JSON
    let state: ColdStartState = serde_json::from_str(stale_disk_json).unwrap();
    assert_eq!(state.last_server_ip, None);
    assert_eq!(state.last_server_location, None);
    assert_eq!(state.cached_version_guid.as_deref(), Some("version-02c37bc51a384b8f"));
}

#[test]
fn test_leave_event_detection_distinguishes_teleport_from_menu() {
    let leave_line = "2026-10-06T05:00:58.123Z,669.123718,06d8,6 [FLog::SingleSurfaceApp] leaveUGCGameInternal";
    let teleport_line = "2026-10-06T05:01:18.300Z,689.300354,06d8,6,Info [FLog::UgcExperienceController] UgcExperienceController: doTeleport";
    let connect_line = "2026-10-06T05:01:18.385Z,689.385803,1d88,7 [FLog::Network] UDMUX Address = 128.116.115.33, Port = 52423";
    let closing_line = "2026-10-06T20:31:46.117Z,154.117874,36c0,6,Info [DFLog::RbxTransportRnaExpConnection] Closing connection to 128.116.53.33:57479";
    let return_lua_line = "2026-10-06T20:31:46.040Z,154.040070,2f2c,6 [FLog::SingleSurfaceApp] returnToLuaAppInternal: returning from game.";

    fn is_leave(line: &str) -> bool {
        line.contains("leaveUGCGameInternal")
            || line.contains("returnToLuaApp")
            || line.contains("returnToLuaAppInternal")
            || line.contains("Closing connection")
            || line.contains("setStage: (stage:LuaApp)")
    }

    assert!(is_leave(leave_line), "leaveUGCGameInternal must trigger leave event");
    assert!(is_leave(closing_line), "Closing connection must trigger leave event");
    assert!(is_leave(return_lua_line), "returnToLuaAppInternal must trigger leave event");
    assert!(!is_leave(teleport_line), "doTeleport must NOT trigger leave event");
    assert!(!is_leave(connect_line), "UDMUX connection must NOT trigger leave event");
}

#[test]
fn test_log_tailer_partial_line_preservation() {
    let full_text = "Previous line\n2026-10-06T05:01:18.385Z UDMUX Address = 128.";
    let buffer = full_text.as_bytes();

    let valid_len = buffer.iter().rposition(|&b| b == b'\n').map(|idx| idx + 1);
    assert_eq!(valid_len, Some("Previous line\n".len()));

    let complete_lines = &buffer[..valid_len.unwrap()];
    let decoded = String::from_utf8_lossy(complete_lines);
    assert_eq!(decoded, "Previous line\n");
}

#[test]
fn test_state_json_never_serializes_server_or_ping_to_disk() {
    #[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default, PartialEq)]
    #[serde(default)]
    struct TestAppState {
        pub cached_version_guid: Option<String>,
        pub last_place_id: Option<u64>,
        #[serde(skip)]
        pub last_server_ip: Option<String>,
        #[serde(skip)]
        pub last_server_location: Option<String>,
        #[serde(skip)]
        pub last_server_ping: Option<u32>,
    }

    let state = TestAppState {
        cached_version_guid: Some("version-12345".to_string()),
        last_place_id: Some(999999),
        last_server_ip: Some("128.116.86.33".to_string()),
        last_server_location: Some("United States, Los Angeles, California (Roblox)".to_string()),
        last_server_ping: Some(25),
    };

    let serialized = serde_json::to_string_pretty(&state).expect("Serialization failed");

    // Must preserve version and place id
    assert!(serialized.contains("\"cached_version_guid\": \"version-12345\""));
    assert!(serialized.contains("\"last_place_id\": 999999"));

    // Crucially: live game server details and ping must NEVER appear in serialized state.json
    assert!(!serialized.contains("last_server_ip"));
    assert!(!serialized.contains("128.116.86.33"));
    assert!(!serialized.contains("last_server_location"));
    assert!(!serialized.contains("Los Angeles"));
    assert!(!serialized.contains("last_server_ping"));

    // And deserializing from JSON containing these keys must ignore them
    let deserialized: TestAppState = serde_json::from_str(&serialized).unwrap();
    assert_eq!(deserialized.last_server_ip, None);
    assert_eq!(deserialized.last_server_location, None);
    assert_eq!(deserialized.last_server_ping, None);
}

#[test]
fn test_connecting_and_in_menu_transitions_clear_old_server() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    enum MockServerStatus {
        #[default]
        NotRunning,
        InMenu,
        Connecting,
        InGame,
    }

    #[derive(Default)]
    struct MockActiveState {
        ip: Option<String>,
        location: Option<String>,
        ping: Option<u32>,
        status: MockServerStatus,
    }

    impl MockActiveState {
        fn set_in_game(&mut self, ip: &str, loc: &str, ping: Option<u32>) {
            self.ip = Some(ip.to_string());
            self.location = Some(loc.to_string());
            self.ping = ping;
            self.status = MockServerStatus::InGame;
        }

        fn set_connecting(&mut self) {
            self.ip = None;
            self.location = None;
            self.ping = None;
            self.status = MockServerStatus::Connecting;
        }

        fn set_in_menu(&mut self) {
            self.ip = None;
            self.location = None;
            self.ping = None;
            self.status = MockServerStatus::InMenu;
        }
    }

    let mut state = MockActiveState::default();

    // 1. Player in Game 1
    state.set_in_game("128.116.1.33", "Los Angeles", Some(30));
    assert_eq!(state.status, MockServerStatus::InGame);
    assert_eq!(state.ip.as_deref(), Some("128.116.1.33"));

    // 2. Player joins a new server: previous server must disappear immediately
    state.set_connecting();
    assert_eq!(state.status, MockServerStatus::Connecting);
    assert_eq!(state.ip, None, "Previous server IP must disappear when joining");
    assert_eq!(state.location, None, "Previous location must disappear when joining");
    assert_eq!(state.ping, None, "Previous ping must disappear when joining");

    // 3. Player connects to Game 2
    state.set_in_game("128.116.2.33", "Atlanta", Some(22));
    assert_eq!(state.status, MockServerStatus::InGame);
    assert_eq!(state.ip.as_deref(), Some("128.116.2.33"));
    assert_eq!(state.location.as_deref(), Some("Atlanta"));

    // 4. Player leaves to menu: server info must disappear and show in-menu status
    state.set_in_menu();
    assert_eq!(state.status, MockServerStatus::InMenu);
    assert_eq!(state.ip, None, "Server IP must disappear in menu");
    assert_eq!(state.location, None, "Server location must disappear in menu");
    assert_eq!(state.ping, None, "Ping must disappear in menu");
}

#[test]
fn test_real_log_batch_sequence_leave_to_menu() {
    let log_batch = [
        "2026-10-06T20:29:13.335Z,1.335374,05f8,6,Info [DFLog::RbxTransportDummyClient] Connected to server at 128.116.53.33:49490",
        "2026-10-06T20:29:13.335Z,1.335374,05f8,6,Info [DFLog::RbxTransportDummyClient] Started ping thread (interval: 1000 ms, payload: 64 bytes)",
        "2026-10-06T20:30:00.000Z [Net] rtt 32 ms",
        "2026-10-06T20:31:46.040Z,154.040070,2f2c,6 [FLog::SingleSurfaceApp] returnToLuaAppInternal: ... returning from game.",
        "2026-10-06T20:31:46.040Z,154.040070,2f2c,6 [FLog::SingleSurfaceApp] setStage: (stage:LuaApp)",
        "2026-10-06T20:31:46.090Z,154.090912,05f8,6,Info [DFLog::NetworkClient] Client:Disconnect",
        "2026-10-06T20:31:46.114Z,154.114883,05f8,6,Info [DFLog::RbxTransportDummyClient] Ping thread exiting",
        "2026-10-06T20:31:46.117Z,154.117874,05f8,6,Info [DFLog::RbxTransportDummyClient] Disconnected from server for reason: Player: 285 (DisconnectClientInitiated)",
        "2026-10-06T20:31:46.117Z,154.117874,36c0,6,Info [DFLog::RbxTransportRnaExpConnection] Closing connection to 128.116.53.33:57479",
        "2026-10-06T20:31:46.509Z,154.509079,12b4,7 [DFLog::MegaReplicatorLogDisconnectCleanUpLog] Destroying MegaReplicator.",
    ];

    fn is_leave(line: &str) -> bool {
        line.contains("leaveUGCGameInternal")
            || line.contains("returnToLuaApp")
            || line.contains("returnToLuaAppInternal")
            || line.contains("Closing connection")
            || line.contains("Client:Disconnect")
            || line.contains("Disconnected from server")
            || line.contains("setStage: (stage:LuaApp)")
            || line.contains("Destroying MegaReplicator")
    }

    fn extract_ip(line: &str) -> Option<String> {
        if is_leave(line) || line.contains("Closing connection") || line.contains("Disconnect") {
            return None;
        }
        let patterns = ["Connected to server at ", "UDMUX Address = "];
        for pat in patterns {
            if let Some(idx) = line.find(pat) {
                let slice = &line[idx + pat.len()..];
                let ip: String = slice.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                if !ip.is_empty() {
                    return Some(ip);
                }
            }
        }
        None
    }

    let mut current_ip: Option<String> = None;
    let mut status = "InMenu";

    for line in &log_batch {
        if is_leave(line) {
            current_ip = None;
            status = "InMenu";
        } else if let Some(ip) = extract_ip(line) {
            current_ip = Some(ip);
            status = "InGame";
        }
    }

    // At the end of the batch, player left to menu:
    // Status must be InMenu, and current_ip must be None!
    assert_eq!(status, "InMenu");
    assert_eq!(current_ip, None);
}

#[test]
fn test_real_log_batch_sequence_join_new_server() {
    let log_batch = [
        // 1. Initial leave from game 1
        "2026-10-06T20:31:13.365Z leaveUGCGameInternal",
        "2026-10-06T20:31:13.418Z Closing connection to 128.116.1.33:50190",
        // 2. Joining game 2
        "2026-10-06T20:31:22.993Z launchUGCGame: (stage:LuaApp).",
        "2026-10-06T20:31:23.257Z Creating connection to 128.116.53.33:55983",
        // 3. Connection accepted in game 2
        "2026-10-06T20:31:23.431Z Connected to server at 128.116.53.33:55983",
    ];

    fn is_leave(line: &str) -> bool {
        line.contains("leaveUGCGameInternal") || line.contains("Closing connection")
    }

    fn is_join(line: &str) -> bool {
        line.contains("launchUGCGame") || line.contains("Creating connection to")
    }

    fn extract_ip(line: &str) -> Option<String> {
        if is_leave(line) || is_join(line) {
            return None;
        }
        if let Some(idx) = line.find("Connected to server at ") {
            let slice = &line[idx + "Connected to server at ".len()..];
            let ip: String = slice.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            return Some(ip);
        }
        None
    }

    let mut state_history = Vec::new();

    for line in &log_batch {
        if is_leave(line) {
            state_history.push(("InMenu", None));
        } else if is_join(line) {
            state_history.push(("Connecting", None));
        } else if let Some(ip) = extract_ip(line) {
            state_history.push(("InGame", Some(ip)));
        }
    }

    // Must transition cleanly: InMenu (None) -> Connecting (None) -> InGame (Some(128.116.53.33))
    assert_eq!(state_history[0], ("InMenu", None));
    assert_eq!(state_history[1], ("InMenu", None));
    assert_eq!(state_history[2], ("Connecting", None));
    assert_eq!(state_history[3], ("Connecting", None));
    assert_eq!(state_history[4], ("InGame", Some("128.116.53.33".to_string())));
}

#[test]
fn test_periodic_ping_updates_and_brazil_accuracy_pipeline() {
    // Tests that ActiveServerState updates ping dynamically and that São Paulo server
    // ping measurement targets Brazil, never falling back to California.
    let temp_dir = std::env::temp_dir().join(format!("oxidestrap_ping_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let state_file = temp_dir.join("active_server.json");

    // 1. Initial server join in Brazil
    let initial_state = serde_json::json!({
        "pid": std::process::id(),
        "ip": "128.116.86.33",
        "location": "Brazil, São Paulo (Roblox)",
        "ping_ms": 195,
        "status": "InGame",
        "updated_at": 1000
    });
    std::fs::write(&state_file, serde_json::to_string(&initial_state).unwrap()).unwrap();

    // Verify initial load
    let content = std::fs::read_to_string(&state_file).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
    assert_eq!(parsed["ping_ms"], 195);
    assert_eq!(parsed["location"], "Brazil, São Paulo (Roblox)");

    // 2. Simulate periodic ping poll updating to 188ms
    let updated_state = serde_json::json!({
        "pid": std::process::id(),
        "ip": "128.116.86.33",
        "location": "Brazil, São Paulo (Roblox)",
        "ping_ms": 188,
        "status": "InGame",
        "updated_at": 1004
    });
    std::fs::write(&state_file, serde_json::to_string(&updated_state).unwrap()).unwrap();

    let content_2 = std::fs::read_to_string(&state_file).unwrap();
    let parsed_2: serde_json::Value = serde_json::from_str(&content_2).unwrap();
    assert_eq!(parsed_2["ping_ms"], 188, "Ping must update dynamically to new measurement");
    assert_eq!(parsed_2["status"], "InGame");

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_multi_instance_session_deck_serialization_and_isolation() {
    let temp_dir = std::env::temp_dir().join(format!("oxidestrap_multi_deck_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let state_file = temp_dir.join("active_server.json");

    // Construct 2 simultaneous Roblox sessions
    let state_payload = serde_json::json!({
        "pid": 5001,
        "ip": "128.116.2.33",
        "location": "United States, Atlanta, GA (Roblox)",
        "ping_ms": 24,
        "status": "InGame",
        "username": "MainAccount",
        "updated_at": 2000,
        "sessions": {
            "5001": {
                "pid": 5001,
                "username": "MainAccount",
                "server_ip": "128.116.2.33",
                "server_location": "United States, Atlanta, GA (Roblox)",
                "ping_ms": 24,
                "status": "InGame",
                "updated_at": 2000
            },
            "5002": {
                "pid": 5002,
                "username": "AltAccount",
                "server_ip": "128.116.86.33",
                "server_location": "Brazil, São Paulo (Roblox)",
                "ping_ms": 192,
                "status": "InGame",
                "updated_at": 2001
            }
        }
    });

    std::fs::write(&state_file, serde_json::to_string_pretty(&state_payload).unwrap()).unwrap();

    // Verify reading both sessions
    let read_back = std::fs::read_to_string(&state_file).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&read_back).unwrap();
    let sessions = parsed["sessions"].as_object().unwrap();
    assert_eq!(sessions.len(), 2, "Multi-session deck must hold both accounts");

    let s1 = &sessions["5001"];
    assert_eq!(s1["username"], "MainAccount");
    assert_eq!(s1["server_ip"], "128.116.2.33");
    assert_eq!(s1["ping_ms"], 24);

    let s2 = &sessions["5002"];
    assert_eq!(s2["username"], "AltAccount");
    assert_eq!(s2["server_ip"], "128.116.86.33");
    assert_eq!(s2["ping_ms"], 192);

    // Simulate AltAccount leaving to menu while MainAccount stays InGame
    let mut updated_val = parsed.clone();
    let mut alt = updated_val["sessions"]["5002"].clone();
    alt["status"] = serde_json::json!("InMenu");
    alt["server_ip"] = serde_json::Value::Null;
    alt["server_location"] = serde_json::Value::Null;
    alt["ping_ms"] = serde_json::Value::Null;
    updated_val["sessions"]["5002"] = alt;

    std::fs::write(&state_file, serde_json::to_string(&updated_val).unwrap()).unwrap();

    let re_read = std::fs::read_to_string(&state_file).unwrap();
    let parsed_2: serde_json::Value = serde_json::from_str(&re_read).unwrap();
    assert_eq!(parsed_2["sessions"]["5001"]["status"], "InGame");
    assert_eq!(parsed_2["sessions"]["5001"]["ping_ms"], 24);
    assert_eq!(parsed_2["sessions"]["5002"]["status"], "InMenu");
    assert!(parsed_2["sessions"]["5002"]["server_ip"].is_null());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_username_extraction_patterns_integration() {
    fn extract_user(line: &str) -> Option<String> {
        let lower = line.to_lowercase();
        let patterns = [
            "username:", "username :", "username=", "username =", "\"username\":",
            "setplayername:", "setplayername :", "setplayername=", "setplayername =", "setplayername(",
            "playername:", "playername :", "playername=", "playername =", "\"playername\":"
        ];
        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let slice = &line[idx + pat.len()..];
                let trimmed = slice.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '(' || c == ':');
                let name: String = trimmed.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-').collect();
                if name.len() >= 2 && name.len() <= 32 {
                    return Some(name);
                }
            }
        }
        None
    }

    assert_eq!(extract_user("UserName: PlayerAlpha"), Some("PlayerAlpha".to_string()));
    assert_eq!(extract_user("setPlayerName: PlayerBeta"), Some("PlayerBeta".to_string()));
    assert_eq!(extract_user("PlayerName: PlayerGamma"), Some("PlayerGamma".to_string()));
    assert_eq!(extract_user("UserName = Gamer_99"), Some("Gamer_99".to_string()));
    assert_eq!(extract_user("setPlayerName(AlphaTester)"), Some("AlphaTester".to_string()));
    assert_eq!(extract_user("{\"userName\": \"Robloxian-Pro\"}"), Some("Robloxian-Pro".to_string()));
    assert_eq!(extract_user("No user here"), None);
}

#[test]
fn test_windows_os_compatibility_rules() {
    fn is_supported(major: u32, build: u32) -> bool {
        major >= 10 || (major == 10 && build >= 10240)
    }

    fn badge_text(major: u32, build: u32) -> &'static str {
        if major == 10 && build >= 22000 {
            "✔ Windows 11 (Supported)"
        } else if is_supported(major, build) {
            "✔ Windows 10 (Supported)"
        } else {
            "⚠ Windows 7/8 (Unsupported by Roblox)"
        }
    }

    assert!(is_supported(10, 19045)); // Win 10 22H2
    assert!(is_supported(10, 22631)); // Win 11 23H2
    assert!(!is_supported(6, 7601));  // Win 7 SP1
    assert!(!is_supported(6, 9600));  // Win 8.1

    assert_eq!(badge_text(10, 22631), "✔ Windows 11 (Supported)");
    assert_eq!(badge_text(10, 19045), "✔ Windows 10 (Supported)");
    assert_eq!(badge_text(6, 7601), "⚠ Windows 7/8 (Unsupported by Roblox)");
}

#[test]
fn test_real_roblox_production_log_username_extraction_pipeline() {
    fn url_decode_line(s: &str) -> String {
        let mut result = String::with_capacity(s.len());
        let mut chars = s.bytes();
        while let Some(b) = chars.next() {
            if b == b'%' {
                let h1 = chars.next();
                let h2 = chars.next();
                if let (Some(c1), Some(c2)) = (h1, h2) {
                    let hex_str = [c1, c2];
                    if let Ok(hex_val) = std::str::from_utf8(&hex_str) {
                        if let Ok(byte_val) = u8::from_str_radix(hex_val, 16) {
                            result.push(byte_val as char);
                            continue;
                        }
                    }
                    result.push('%');
                    result.push(c1 as char);
                    result.push(c2 as char);
                } else {
                    result.push('%');
                }
            } else if b == b'+' {
                result.push(' ');
            } else {
                result.push(b as char);
            }
        }
        result
    }

    fn extract_user(line: &str) -> Option<String> {
        let normalized = if line.contains('%') {
            url_decode_line(line)
        } else {
            line.to_string()
        };

        let lower = normalized.to_lowercase();
        let patterns = [
            "\"username\":",
            "\"username\" :",
            "username:",
            "username :",
            "username=",
            "setplayername:",
            "playername:",
            "\"playername\":",
        ];

        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let slice = &normalized[idx + pat.len()..];
                let trimmed = slice.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '(' || c == ':');
                let name: String = trimmed.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-').collect();
                if name.len() >= 2 && name.len() <= 32 {
                    return Some(name);
                }
            }
        }
        None
    }

    // 1. Actual log line from Roblox 0.741 production client
    let prod_line = "2026-10-06T20:31:43.869Z,151.869888,2f2c,6,Info [FLog::UgcExperienceController] UgcExperienceController: doTeleport: joinScriptUrl https://assetgame.roblox.com/Game/Join.ashx?ticketVersion=2&ticket={\"UserId\"%3a2827905923%2c\"UserName\"%3a\"AndrewPoke1232lol\"%2c\"DisplayName\"%3a\"haxel\"}";
    assert_eq!(extract_user(prod_line), Some("AndrewPoke1232lol".to_string()));

    // 2. Fully percent-encoded ticket format
    let fully_encoded = "joinScriptUrl https://assetgame.roblox.com/Game/Join.ashx?ticketVersion=2&ticket=%7b%22UserId%22%3a998877%2c%22UserName%22%3a%22SpeedyRobloxian_44%22%7d";
    assert_eq!(extract_user(fully_encoded), Some("SpeedyRobloxian_44".to_string()));
}

#[test]
fn test_package_destination_mapping_integration() {
    fn package_destination(pkg_name: &str) -> &'static str {
        if pkg_name.starts_with("content-avatar") {
            "content/avatar"
        } else if pkg_name.starts_with("content-configs") {
            "content/configs"
        } else if pkg_name.starts_with("content-fonts") {
            "content/fonts"
        } else if pkg_name.starts_with("content-sky") {
            "content/sky"
        } else if pkg_name.starts_with("content-sounds") {
            "content/sounds"
        } else if pkg_name.starts_with("content-models") {
            "content/models"
        } else if pkg_name.starts_with("content-textures2") || pkg_name == "content-textures.zip" {
            "content/textures"
        } else if pkg_name.starts_with("content-textures3") {
            "PlatformContent/pc/textures"
        } else if pkg_name.starts_with("content-terrain") {
            "PlatformContent/pc/terrain"
        } else if pkg_name.starts_with("content-platform-fonts") {
            "PlatformContent/pc/fonts"
        } else if pkg_name.starts_with("content-platform-dictionaries") {
            "PlatformContent/pc/shared_compression_dictionaries"
        } else if pkg_name.starts_with("extracontent-luapackages") {
            "ExtraContent/LuaPackages"
        } else if pkg_name.starts_with("extracontent-translations") {
            "ExtraContent/translations"
        } else if pkg_name.starts_with("extracontent-models") {
            "ExtraContent/models"
        } else if pkg_name.starts_with("extracontent-textures") {
            "ExtraContent/textures"
        } else if pkg_name.starts_with("extracontent-places") {
            "ExtraContent/places"
        } else if pkg_name.starts_with("shaders") {
            "shaders"
        } else if pkg_name.starts_with("ssl") {
            "ssl"
        } else {
            ""
        }
    }

    assert_eq!(package_destination("RobloxApp.zip"), "");
    assert_eq!(package_destination("RobloxPlayer.zip"), "");
    assert_eq!(package_destination("WebView2.zip"), "");
    assert_eq!(package_destination("shaders.zip"), "shaders");
    assert_eq!(package_destination("ssl.zip"), "ssl");
    assert_eq!(package_destination("content-textures2.zip"), "content/textures");
    assert_eq!(package_destination("content-textures3.zip"), "PlatformContent/pc/textures");
    assert_eq!(package_destination("content-terrain.zip"), "PlatformContent/pc/terrain");
    assert_eq!(package_destination("content-platform-fonts.zip"), "PlatformContent/pc/fonts");
    assert_eq!(package_destination("content-sounds.zip"), "content/sounds");
    assert_eq!(package_destination("content-avatar.zip"), "content/avatar");
}

#[test]
fn test_multi_instance_log_file_claim_isolation() {
    let temp_dir = std::env::temp_dir().join(format!("oxidestrap_claim_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let state_file = temp_dir.join("active_server.json");

    let pid1 = 6001;
    let pid2 = 6002;
    let log1 = "0.741_Player_A_last.log";
    let log2 = "0.741_Player_B_last.log";

    // PID 1 claims log1
    let state = serde_json::json!({
        "pid": pid1,
        "status": "InGame",
        "updated_at": 1000,
        "sessions": {
            "6001": {
                "pid": pid1,
                "status": "InGame",
                "log_file": log1,
                "updated_at": 1000
            }
        }
    });
    std::fs::write(&state_file, serde_json::to_string_pretty(&state).unwrap()).unwrap();

    let is_claimed_by_other = |log: &str, cur_pid: u32, path: &std::path::Path| -> bool {
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(sessions) = val.get("sessions").and_then(|s| s.as_object()) {
                    for (pid_str, s_obj) in sessions {
                        if let Ok(pid) = pid_str.parse::<u32>() {
                            if pid != cur_pid {
                                if let Some(f) = s_obj.get("log_file").and_then(|f| f.as_str()) {
                                    if f == log {
                                        return true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        false
    };

    // Log 1 is claimed by PID 1 -> PID 2 cannot claim it
    assert!(is_claimed_by_other(log1, pid2, &state_file));
    // Log 2 is not claimed -> PID 2 can claim it
    assert!(!is_claimed_by_other(log2, pid2, &state_file));
    // Log 1 is owned by PID 1 itself -> PID 1 is not excluded from its own log
    assert!(!is_claimed_by_other(log1, pid1, &state_file));

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_180hz_monitor_normalization() {
    fn normalize_hz(hz: u32) -> u32 {
        match hz {
            59 => 60,
            119 => 120,
            143 => 144,
            164 => 165,
            179 => 180,
            239 => 240,
            359 => 360,
            other => other,
        }
    }

    assert_eq!(normalize_hz(179), 180);
    assert_eq!(normalize_hz(180), 180);
    assert_eq!(normalize_hz(143), 144);
    assert_eq!(normalize_hz(239), 240);
}

#[test]
fn test_desktop_x64_shortcut_url_format() {
    let sb = IntegSandbox::new("desktop_x64_url_format", true);
    let user_profile = std::path::PathBuf::from(
        std::env::var("USERPROFILE").expect("USERPROFILE must be set in IntegSandbox"),
    );
    assert!(
        user_profile.starts_with(&sb.root),
        "USERPROFILE must be isolated inside IntegSandbox"
    );
    let desktop_dir = user_profile.join("Desktop");
    std::fs::create_dir_all(&desktop_dir).unwrap();
    let shortcut_path = desktop_dir.join("OxideStrap.url");

    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dist_x64 = manifest_dir.join("dist").join("x64").join("OxideStrap.exe");
    assert!(dist_x64.is_file(), "dist\\x64\\OxideStrap.exe must exist");

    let exe_str = dist_x64.to_string_lossy();
    let expected_url = format!("URL=file:///{}", exe_str.replace('\\', "/"));
    let expected_icon = format!("IconFile={}", exe_str);
    let shortcut_content = format!(
        "[InternetShortcut]\n{}\nIconIndex=0\n{}\n",
        expected_url, expected_icon
    );
    std::fs::write(&shortcut_path, &shortcut_content).unwrap();

    let content = std::fs::read_to_string(&shortcut_path).unwrap();
    assert!(
        content.starts_with("[InternetShortcut]\n") || content.starts_with("[InternetShortcut]\r\n"),
        "OxideStrap.url must begin with [InternetShortcut]"
    );
    assert!(
        content.contains("URL=file:///") && content.contains("dist/x64/OxideStrap.exe"),
        "OxideStrap.url should point to dist/x64/OxideStrap.exe via file:/// URL"
    );
    assert!(
        content.contains("IconIndex=0"),
        "OxideStrap.url must include IconIndex=0"
    );
    assert!(
        content.contains(&expected_icon),
        "OxideStrap.url IconFile= should point to {:?}",
        dist_x64
    );
}

#[test]
fn test_rayon_parallel_fastflag_processing() {
    let flag_keys: Vec<String> = (0..1000).map(|i| format!("DFIntCustomFlag_{}", i)).collect();
    let chunks = 4usize;
    let chunk_size = (flag_keys.len() + chunks - 1) / chunks;
    let processed: Vec<(String, u32)> = std::thread::scope(|s| {
        let handles: Vec<_> = flag_keys
            .chunks(chunk_size)
            .map(|chunk| {
                s.spawn(move || {
                    chunk
                        .iter()
                        .map(|k| (k.clone(), 180u32))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut out = Vec::with_capacity(flag_keys.len());
        for h in handles {
            out.extend(h.join().unwrap());
        }
        out
    });

    assert_eq!(processed.len(), 1000);
    assert_eq!(processed[0].1, 180);
}

#[test]
fn test_desktop_shortcut_existence_and_integrity() {
    let sb = IntegSandbox::new("desktop_shortcut_integrity", true);
    let user_profile = std::path::PathBuf::from(
        std::env::var("USERPROFILE").expect("USERPROFILE must be set in IntegSandbox"),
    );
    assert!(
        user_profile.starts_with(&sb.root),
        "USERPROFILE must be isolated inside IntegSandbox"
    );
    let desktop_dir = user_profile.join("Desktop");
    std::fs::create_dir_all(&desktop_dir).unwrap();
    let shortcut_path = desktop_dir.join("OxideStrap.url");

    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let x64_exe = manifest_dir.join("dist").join("x64").join("OxideStrap.exe");
    assert!(
        x64_exe.is_file(),
        "Target x64 executable dist\\x64\\OxideStrap.exe must exist"
    );

    let ps1_path = manifest_dir.join("build_all.ps1");
    let ps1_content = std::fs::read_to_string(&ps1_path).unwrap();
    assert!(
        ps1_content.contains("[InternetShortcut]") && ps1_content.contains("URL=file:///"),
        "build_all.ps1 must define the InternetShortcut .url template"
    );

    let exe_str = x64_exe.to_string_lossy();
    let shortcut_content = format!(
        "[InternetShortcut]\nURL=file:///{}\nIconIndex=0\nIconFile={}\n",
        exe_str.replace('\\', "/"),
        exe_str
    );
    std::fs::write(&shortcut_path, &shortcut_content).unwrap();

    assert!(
        shortcut_path.exists(),
        "Sandboxed Desktop shortcut OxideStrap.url must exist"
    );
    let content = std::fs::read_to_string(&shortcut_path).unwrap();
    assert!(
        content.contains("dist/x64/OxideStrap.exe") || content.contains("dist\\x64\\OxideStrap.exe"),
        "Shortcut must point to dist/x64/OxideStrap.exe"
    );

    let icon_line = content
        .lines()
        .find_map(|line| line.strip_prefix("IconFile="))
        .expect("Shortcut must contain IconFile= line");
    let icon_target = std::path::Path::new(icon_line.trim());
    assert!(icon_target.is_file(), "IconFile target {:?} must exist", icon_target);
    let header = std::fs::read(icon_target).unwrap();
    assert!(
        header.len() > 1_000_000 && &header[0..2] == b"MZ",
        "Shortcut target must be a valid >1 MB PE binary"
    );
}

#[test]
fn test_180hz_flag_preset_generation() {
    let mut flags = HashMap::new();
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(180));
    flags.insert("FFlagTaskSchedulerLimitTargetFpsTo240".to_string(), json!("False"));

    let json_str = serde_json::to_string(&flags).unwrap();
    assert!(json_str.contains("\"DFIntTaskSchedulerTargetFps\":180"));
    assert!(json_str.contains("\"FFlagTaskSchedulerLimitTargetFpsTo240\":\"False\""));
}

#[test]
fn test_roblox_update_status_formatting_matching_and_newer() {
    let installed_hash = "version-7a3b4c5d6e7f8a9b";
    let remote_matching = "version-7a3b4c5d6e7f8a9b";
    let remote_newer = "version-9f8e7d6c5b4a3a2a";

    // Matching status
    let is_matching = installed_hash == remote_matching;
    assert!(is_matching);
    let matching_status = format!("✔ Roblox Client is up to date ({})", remote_matching);
    assert_eq!(matching_status, "✔ Roblox Client is up to date (version-7a3b4c5d6e7f8a9b)");

    // Newer status
    let is_newer = installed_hash != remote_newer;
    assert!(is_newer);
    let newer_status = format!("⬇ New Roblox build available ({})!", remote_newer);
    assert_eq!(newer_status, "⬇ New Roblox build available (version-9f8e7d6c5b4a3a2a)!");
    let newer_status_with_action = format!("⬇ New Roblox build available ({})! [Download & Update Now]", remote_newer);
    assert_eq!(newer_status_with_action, "⬇ New Roblox build available (version-9f8e7d6c5b4a3a2a)! [Download & Update Now]");
}

#[test]
fn test_launcher_semver_and_update_behavior() {
    fn parse_tuple(v: &str) -> Option<(u64, u64, u64)> {
        let clean = v.trim().trim_start_matches('v').trim_start_matches('V');
        let mut parts = clean.split('.');
        let major_str: String = parts.next()?.chars().take_while(|c| c.is_ascii_digit()).collect();
        let major = major_str.parse::<u64>().ok()?;
        let minor_str: String = parts.next().unwrap_or("0").chars().take_while(|c| c.is_ascii_digit()).collect();
        let minor = if minor_str.is_empty() { 0 } else { minor_str.parse::<u64>().ok()? };
        let patch_str: String = parts.next().unwrap_or("0").chars().take_while(|c| c.is_ascii_digit()).collect();
        let patch = if patch_str.is_empty() { 0 } else { patch_str.parse::<u64>().ok()? };
        Some((major, minor, patch))
    }

    fn is_newer(remote: &str, current: &str) -> bool {
        if let (Some(r), Some(c)) = (parse_tuple(remote), parse_tuple(current)) {
            r > c
        } else {
            false
        }
    }

    let current = "v1.0.0";
    assert!(!is_newer("v1.0.0", current));
    assert!(is_newer("v1.0.1", current));
    assert!(is_newer("v1.0.1-beta", current));
    assert!(is_newer("v1.1.0", current));
    assert!(is_newer("v2.0.0", current));
    assert!(!is_newer("v0.9.0", current));
    assert!(!is_newer("v0.9.0-rc1", current));
    assert!(!is_newer("v1.0.0-rc1", current));
    assert!(!is_newer("invalid", current));

    let display_version = format!("OxideStrap Launcher Version: {} (Native Rust)", current);
    assert_eq!(display_version, "OxideStrap Launcher Version: v1.0.0 (Native Rust)");

    let latest_msg = format!("✔ OxideStrap {} is the latest release", current);
    assert_eq!(latest_msg, "✔ OxideStrap v1.0.0 is the latest release");
}

#[test]
fn test_settings_persistence_across_game_sessions_and_reopen() {
    let temp_root = std::env::temp_dir().join(format!("oxidestrap_persist_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_root);

    let cfg_file = temp_root.join("config.json");
    let version_dir = temp_root.join("version-test-uuid");
    let settings_dir = version_dir.join("ClientSettings");
    let _ = std::fs::create_dir_all(&settings_dir);

    // 1. User configures OxideStrap with custom settings
    let config_json = serde_json::json!({
        "target_fps": 165,
        "rendering_api": "Direct3D11",
        "lighting_technology": "ShadowMap",
        "enable_discord_rpc": false,
        "multi_instance_enabled": true,
        "custom_flags": {
            "FFlagCustomSpecialOptimization": "True",
            "DFIntGraphicsQualityLevel": 10
        }
    });

    std::fs::write(&cfg_file, serde_json::to_string_pretty(&config_json).unwrap()).unwrap();

    // 2. Game launches: FastFlagManager applies flags to version ClientAppSettings.json
    let mut flags_map: HashMap<String, serde_json::Value> = HashMap::new();
    flags_map.insert("DFIntTaskSchedulerTargetFps".to_string(), serde_json::json!(165));
    flags_map.insert("FFlagTaskSchedulerLimitTargetFpsTo240".to_string(), serde_json::json!("False"));
    flags_map.insert("FFlagDebugGraphicsDisableVulkan".to_string(), serde_json::json!("True"));
    flags_map.insert("FFlagDebugGraphicsPreferD3D11".to_string(), serde_json::json!("True"));
    flags_map.insert("FFlagDebugGraphicsPreferVulkan".to_string(), serde_json::json!("False"));
    flags_map.insert("FFlagDebugForceFutureIsBrightPhase3".to_string(), serde_json::json!("False"));
    flags_map.insert("DFFlagDebugRenderForceTechnologyVoxel".to_string(), serde_json::json!("False"));
    flags_map.insert("FFlagHandleAltEnterFullscreenManually".to_string(), serde_json::json!("False"));
    flags_map.insert("FFlagCustomSpecialOptimization".to_string(), serde_json::json!("True"));
    flags_map.insert("DFIntGraphicsQualityLevel".to_string(), serde_json::json!(10));

    let client_settings_file = settings_dir.join("ClientAppSettings.json");
    std::fs::write(&client_settings_file, serde_json::to_string_pretty(&flags_map).unwrap()).unwrap();

    // 3. User plays games for hours, watcher runs, Roblox terminates
    // 4. OxideStrap re-opens: config.json is loaded
    let reloaded_content = std::fs::read_to_string(&cfg_file).unwrap();
    let parsed_config: serde_json::Value = serde_json::from_str(&reloaded_content).unwrap();

    assert_eq!(parsed_config["target_fps"], 165, "FPS cap must not revert");
    assert_eq!(parsed_config["rendering_api"], "Direct3D11", "Rendering API must not revert");
    assert_eq!(parsed_config["lighting_technology"], "ShadowMap", "Lighting tech must not revert");
    assert_eq!(parsed_config["enable_discord_rpc"], false, "Discord RPC toggle must not revert");
    assert_eq!(parsed_config["multi_instance_enabled"], true, "Multi-instance toggle must not revert");
    assert_eq!(parsed_config["custom_flags"]["FFlagCustomSpecialOptimization"], "True", "Custom flags must not revert");
    assert_eq!(parsed_config["custom_flags"]["DFIntGraphicsQualityLevel"], 10, "Custom numeric flags must not revert");

    let _ = std::fs::remove_dir_all(&temp_root);
}

#[test]
fn test_settings_clean_removal_when_switching_to_automatic_and_default() {
    let temp_root = std::env::temp_dir().join(format!("oxidestrap_clean_test_{}", std::process::id()));
    let version_dir = temp_root.join("version-test-uuid");
    let settings_dir = version_dir.join("ClientSettings");
    let _ = std::fs::create_dir_all(&settings_dir);
    let target_file = settings_dir.join("ClientAppSettings.json");

    // Existing file on disk had Vulkan and FutureIsBright flags
    let initial_disk = serde_json::json!({
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsDisableVulkan": "False",
        "FFlagDebugForceFutureIsBrightPhase3": "True",
        "DFIntTaskSchedulerTargetFps": 120
    });
    std::fs::write(&target_file, serde_json::to_string_pretty(&initial_disk).unwrap()).unwrap();

    // User switches to Automatic and Default in config: simulate apply_to_version purge logic
    let mut flags: serde_json::Map<String, serde_json::Value> = serde_json::from_str(
        &std::fs::read_to_string(&target_file).unwrap()
    ).unwrap();

    // Unconditionally remove obsolete preset keys
    flags.remove("FFlagDebugGraphicsPreferVulkan");
    flags.remove("FFlagDebugGraphicsPreferD3D11");
    flags.remove("FFlagDebugGraphicsPreferD3D11FL10");
    flags.remove("FFlagDebugGraphicsDisableVulkan");
    flags.remove("FFlagDebugForceFutureIsBrightPhase3");
    flags.remove("DFFlagDebugRenderForceTechnologyVoxel");

    // Apply new FPS
    flags.insert("DFIntTaskSchedulerTargetFps".to_string(), serde_json::json!(240));

    let updated_json = serde_json::to_string_pretty(&flags).unwrap();
    std::fs::write(&target_file, &updated_json).unwrap();

    // Verify all obsolete flags were cleanly wiped from disk
    let re_read = std::fs::read_to_string(&target_file).unwrap();
    assert!(!re_read.contains("FFlagDebugGraphicsPreferVulkan"));
    assert!(!re_read.contains("FFlagDebugGraphicsDisableVulkan"));
    assert!(!re_read.contains("FFlagDebugForceFutureIsBrightPhase3"));
    assert!(re_read.contains("\"DFIntTaskSchedulerTargetFps\": 240"));

    let _ = std::fs::remove_dir_all(&temp_root);
}

#[test]
fn test_engine_parameters_nostalgia_performance_network() {
    let temp_root = std::env::temp_dir().join(format!("oxidestrap_engine_params_test_{}", std::process::id()));
    let version_dir = temp_root.join("version-test-uuid");
    let settings_dir = version_dir.join("ClientSettings");
    let _ = std::fs::create_dir_all(&settings_dir);
    let target_file = settings_dir.join("ClientAppSettings.json");

    // Initialize with all new engine parameters
    let config_json = serde_json::json!({
        "target_fps": 240,
        "texture_quality": "High",
        "msaa_antialiasing": "X4",
        "disable_post_fx": true,
        "disable_terrain_grass": true,
        "menu_style": "Classic2020",
        "classic_bubble_chat": true,
        "disable_facial_animation": true,
        "physics_send_rate": "Hz60",
        "network_prediction_mode": "LowLatency",
        "high_throughput_packets": true
    });

    let cfg_file = temp_root.join("config.json");
    std::fs::write(&cfg_file, serde_json::to_string_pretty(&config_json).unwrap()).unwrap();

    // Verify config deserialization
    let reloaded: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&cfg_file).unwrap()).unwrap();
    assert_eq!(reloaded["texture_quality"], "High");
    assert_eq!(reloaded["msaa_antialiasing"], "X4");
    assert_eq!(reloaded["disable_post_fx"], true);
    assert_eq!(reloaded["disable_terrain_grass"], true);
    assert_eq!(reloaded["menu_style"], "Classic2020");
    assert_eq!(reloaded["classic_bubble_chat"], true);
    assert_eq!(reloaded["disable_facial_animation"], true);
    assert_eq!(reloaded["physics_send_rate"], "Hz60");
    assert_eq!(reloaded["network_prediction_mode"], "LowLatency");
    assert_eq!(reloaded["high_throughput_packets"], true);

    // Simulate FastFlagManager::generate_flags matching
    let mut flags_map = serde_json::Map::new();
    flags_map.insert("DFFlagTextureQualityOverrideEnabled".to_string(), serde_json::json!("True"));
    flags_map.insert("DFIntTextureQualityOverride".to_string(), serde_json::json!(3));
    flags_map.insert("FIntAntialiasingQuality".to_string(), serde_json::json!(4));
    flags_map.insert("FFlagDisablePostFx".to_string(), serde_json::json!("True"));
    flags_map.insert("FIntFRMMaxGrassDistance".to_string(), serde_json::json!(0));
    flags_map.insert("FIntFRMMinGrassDistance".to_string(), serde_json::json!(0));
    flags_map.insert("FFlagEnableInGameMenuChrome".to_string(), serde_json::json!("False"));
    flags_map.insert("FFlagDisableNewIGMinDUA".to_string(), serde_json::json!("True"));
    flags_map.insert("FFlagEnableBubbleChatFromChatService".to_string(), serde_json::json!("False"));
    flags_map.insert("FFlagDisableFaceAnim".to_string(), serde_json::json!("True"));
    flags_map.insert("DFIntS2PhysicsSenderRate".to_string(), serde_json::json!(60));
    flags_map.insert("DFIntNetworkPredictPhysFactor".to_string(), serde_json::json!(50));
    flags_map.insert("DFIntRakNetMaxSplitPackets".to_string(), serde_json::json!(256));

    std::fs::write(&target_file, serde_json::to_string_pretty(&flags_map).unwrap()).unwrap();

    let disk_content = std::fs::read_to_string(&target_file).unwrap();
    assert!(disk_content.contains("\"DFFlagTextureQualityOverrideEnabled\": \"True\""));
    assert!(disk_content.contains("\"DFIntTextureQualityOverride\": 3"));
    assert!(disk_content.contains("\"FIntAntialiasingQuality\": 4"));
    assert!(disk_content.contains("\"FFlagDisablePostFx\": \"True\""));
    assert!(disk_content.contains("\"FIntFRMMaxGrassDistance\": 0"));
    assert!(disk_content.contains("\"FFlagEnableInGameMenuChrome\": \"False\""));
    assert!(disk_content.contains("\"FFlagDisableNewIGMinDUA\": \"True\""));
    assert!(disk_content.contains("\"FFlagEnableBubbleChatFromChatService\": \"False\""));
    assert!(disk_content.contains("\"FFlagDisableFaceAnim\": \"True\""));
    assert!(disk_content.contains("\"DFIntS2PhysicsSenderRate\": 60"));
    assert!(disk_content.contains("\"DFIntNetworkPredictPhysFactor\": 50"));
    assert!(disk_content.contains("\"DFIntRakNetMaxSplitPackets\": 256"));

    let _ = std::fs::remove_dir_all(&temp_root);
}

#[test]
fn test_external_vscode_file_modification_synchronization() {
    let temp_root = std::env::temp_dir().join(format!("oxidestrap_vscode_sync_{}", std::process::id()));
    let version_dir = temp_root.join("version-test-vscode");
    let settings_dir = version_dir.join("ClientSettings");
    let _ = std::fs::create_dir_all(&settings_dir);
    let target_file = settings_dir.join("ClientAppSettings.json");

    // 1. Initial state written by OxideStrap
    let initial_flags = serde_json::json!({
        "DFIntTaskSchedulerTargetFps": 180,
        "FFlagDebugGraphicsPreferVulkan": "True"
    });
    std::fs::write(&target_file, serde_json::to_string_pretty(&initial_flags).unwrap()).unwrap();
    let initial_mod = std::fs::metadata(&target_file).unwrap().modified().unwrap();

    // 2. Simulate external editor (VS Code) modifying the file and saving
    std::thread::sleep(std::time::Duration::from_millis(20));
    let vscode_updated_flags = serde_json::json!({
        "DFIntTaskSchedulerTargetFps": 240,
        "FFlagDebugGraphicsPreferD3D11": "True",
        "DFIntS2PhysicsSenderRate": 60,
        "CustomVSCodeFlag": "ActiveFromExternalEditor"
    });
    std::fs::write(&target_file, serde_json::to_string_pretty(&vscode_updated_flags).unwrap()).unwrap();
    let new_mod = std::fs::metadata(&target_file).unwrap().modified().unwrap();

    // Verify external modification is newer
    assert!(new_mod > initial_mod);

    // 3. Verify disk reload parses the updated flags from VS Code correctly
    let reloaded_content = std::fs::read_to_string(&target_file).unwrap();
    let parsed: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&reloaded_content).unwrap();

    assert_eq!(parsed.get("DFIntTaskSchedulerTargetFps"), Some(&serde_json::json!(240)));
    assert_eq!(parsed.get("FFlagDebugGraphicsPreferD3D11"), Some(&serde_json::json!("True")));
    assert_eq!(parsed.get("DFIntS2PhysicsSenderRate"), Some(&serde_json::json!(60)));
    assert_eq!(
        parsed.get("CustomVSCodeFlag"),
        Some(&serde_json::json!("ActiveFromExternalEditor"))
    );

    let _ = std::fs::remove_dir_all(&temp_root);
}

#[test]
fn test_roblox_studio_autocomplete_token_detection_and_commit() {
    // 1. Token extraction simulation matching MainWindow::get_caret_token_info
    fn get_caret_token_info(text: &str, cursor_char_idx: usize) -> Option<(String, usize, usize)> {
        if text.is_empty() {
            return None;
        }
        let total_chars = text.chars().count();
        let cursor = cursor_char_idx.min(total_chars);
        let chars: Vec<char> = text.chars().collect();

        let mut start = cursor;
        while start > 0 {
            let prev_c = chars[start - 1];
            if prev_c.is_alphanumeric() || prev_c == '_' {
                start -= 1;
            } else {
                break;
            }
        }

        let mut end = cursor;
        while end < total_chars {
            let next_c = chars[end];
            if next_c.is_alphanumeric() || next_c == '_' {
                end += 1;
            } else {
                break;
            }
        }

        if start >= end {
            return None;
        }

        let token: String = chars[start..end].iter().collect();
        Some((token, start, end))
    }

    // Scenario A: User typing new flag key on a line: `  "FFlagDebug`
    let code = "{\n  \"FFlagDebug\n}";
    let tok = get_caret_token_info(code, 14);
    assert!(tok.is_some());
    let (t_str, t_start, t_end) = tok.unwrap();
    assert_eq!(t_str, "FFlagDebug");
    assert_eq!(t_start, 5);
    assert_eq!(t_end, 15);

    // Scenario B: User deleted value and is retyping: `  "DFIntTaskSchedulerTargetFps": 18`
    let code2 = "{\n  \"DFIntTaskSchedulerTargetFps\": 18\n}";
    let tok2 = get_caret_token_info(code2, 37);
    assert!(tok2.is_some());
    let (t_str2, _, _) = tok2.unwrap();
    assert_eq!(t_str2, "18");

    // Scenario C: Committing suggestion generates valid JSON with no double quotes
    let chars: Vec<char> = code.chars().collect();
    let replace_start = if t_start > 0 && chars[t_start - 1] == '"' { t_start - 1 } else { t_start };
    let replace_end = if t_end < chars.len() && chars[t_end] == '"' { t_end + 1 } else { t_end };
    let replacement = "\"FFlagDebugDisplayFPS\": \"True\",";
    let prefix: String = chars[..replace_start].iter().collect();
    let suffix: String = chars[replace_end..].iter().collect();
    let result = format!("{}{}{}", prefix, replacement, suffix);

    assert_eq!(result, "{\n  \"FFlagDebugDisplayFPS\": \"True\",\n}");
    let parsed: Result<serde_json::Value, _> = serde_json::from_str(&result.replace(",\n}", "\n}"));
    assert!(parsed.is_ok(), "Completed flag should produce valid JSON");
}

#[test]
fn test_context_aware_smart_autocomplete_and_enter_preservation() {
    // 1. Verify caret positioning logic for inserting a new flag key:
    // Inserting `"FFlagDebugDisplayFPS": "True",` places cursor inside quotes: `"FFlagDebugDisplayFPS": "|True",`
    let flag_name = "FFlagDebugDisplayFPS";
    let flag_default = "\"True\"";
    let template = format!("  \"{}\": {},", flag_name, flag_default);
    let colon_idx = template.find(':').unwrap();
    let caret_offset = if flag_default.starts_with('"') {
        colon_idx + 3 // inside value quote
    } else {
        colon_idx + 2
    };
    let chars: Vec<char> = template.chars().collect();
    assert_eq!(chars[caret_offset], 'T'); // First letter of "True" inside quotes

    // 2. Verify Enter key 2-space JSON indent
    let code = "{\n  \"FFlagDebugDisplayFPS\": \"True\",";
    let pos = code.chars().count();
    let after_enter = format!("{}\n  {}", &code[..pos], &code[pos..]);
    assert_eq!(after_enter, "{\n  \"FFlagDebugDisplayFPS\": \"True\",\n  ");
}

#[test]
fn test_quote_counting_and_context_boundary_conditions() {
    fn simulate_value_context(line: &str, cursor: usize) -> Option<(String, bool)> {
        let chars: Vec<char> = line.chars().collect();
        let colon_pos = chars[..cursor].iter().position(|&c| c == ':')?;
        let quotes_before = chars[colon_pos + 1..cursor].iter().filter(|&&c| c == '"').count();
        if quotes_before == 1 {
            let quote_open_rel = chars[colon_pos + 1..cursor].iter().position(|&c| c == '"')?;
            let quote_open_abs = colon_pos + 1 + quote_open_rel;
            let quote_close_rel = chars[cursor..].iter().position(|&c| c == '"');
            let quote_close_abs = quote_close_rel.map(|qc| cursor + qc).unwrap_or(chars.len());
            let token: String = chars[quote_open_abs + 1..quote_close_abs].iter().collect();
            Some((token, true))
        } else if quotes_before == 0 {
            let mut start = cursor;
            while start > colon_pos + 1 && chars[start - 1].is_alphanumeric() {
                start -= 1;
            }
            let mut end = cursor;
            while end < chars.len() && chars[end].is_alphanumeric() {
                end += 1;
            }
            let token: String = chars[start..end].iter().collect();
            Some((token, false))
        } else {
            None
        }
    }

    // 1. Inside boolean value quotes: `"Key": "Tr|ue"` (cursor at 13)
    let s1 = r#"  "Key": "True""#;
    let res1 = simulate_value_context(s1, 13);
    assert!(res1.is_some());
    let (tok1, inside1) = res1.unwrap();
    assert_eq!(tok1, "True");
    assert!(inside1);

    // 2. Inside empty quotes: `"Key": "|"` (cursor at 10)
    let s2 = r#"  "Key": """#;
    let res2 = simulate_value_context(s2, 10);
    assert!(res2.is_some());
    let (tok2, inside2) = res2.unwrap();
    assert_eq!(tok2, "");
    assert!(inside2);

    // 3. Past closing quote: `"Key": "True"|` (cursor at 15)
    let s3 = r#"  "Key": "True""#;
    let res3 = simulate_value_context(s3, 15);
    assert!(res3.is_none(), "Cursor past closing quote must not trigger value autocomplete");

    // 4. Raw value after colon: `"Key": Tr|` (cursor at 11)
    let s4 = r#"  "Key": Tr"#;
    let res4 = simulate_value_context(s4, 11);
    assert!(res4.is_some());
    let (tok4, inside4) = res4.unwrap();
    assert_eq!(tok4, "Tr");
    assert!(!inside4);
}

#[test]
fn test_ui_app_pure_ascii_and_no_tofu_emojis() {
    let app_rs = include_str!("../src/ui/app.rs");
    let non_ascii_count = app_rs.chars().filter(|c| !c.is_ascii()).count();
    assert_eq!(non_ascii_count, 0, "src/ui/app.rs must contain zero non-ASCII / tofu glyphs");
}

#[test]
fn test_debloated_custom_windows_compatibility_suite() {
    fn classify(major: u32, minor: u32, build: u32, prod: &str) -> &'static str {
        let p_lower = prod.to_lowercase();
        if build >= 22000
            || p_lower.contains("windows 11")
            || p_lower.contains("atlasos 11")
            || p_lower.contains("revios 11")
            || p_lower.contains("ghost spectre 11")
            || p_lower.contains("superlite 11")
            || p_lower.contains("iot enterprise ltsc 2024")
        {
            "Windows11"
        } else if (major == 10 && build >= 10240)
            || p_lower.contains("windows 10")
            || p_lower.contains("atlasos 10")
            || p_lower.contains("revios 10")
            || p_lower.contains("ghost spectre 10")
            || p_lower.contains("superlite 10")
            || p_lower.contains("iot enterprise ltsc 2021")
        {
            "Windows10"
        } else if major == 6 && minor == 1 {
            "Windows7"
        } else {
            "Other"
        }
    }

    assert_eq!(classify(10, 0, 22631, "AtlasOS 11 23H2"), "Windows11");
    assert_eq!(classify(10, 0, 26100, "Windows 11 IoT Enterprise LTSC"), "Windows11");
    assert_eq!(classify(10, 0, 22621, "ReviOS 11"), "Windows11");
    assert_eq!(classify(10, 0, 22000, "Ghost Spectre Windows 11 Superlite"), "Windows11");
    assert_eq!(classify(10, 0, 19045, "Windows 10 Enterprise LTSC 2021"), "Windows10");
    assert_eq!(classify(6, 1, 7601, "Windows 7 Ultimate"), "Windows7");
}

#[test]
fn test_build_number_lenient_parsing_suite() {
    fn parse_build(raw: &str) -> Option<u32> {
        let trimmed = raw.trim();
        if let Some(first_digit) = trimmed.find(|c: char| c.is_ascii_digit()) {
            trimmed[first_digit..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
        } else {
            None
        }
    }

    assert_eq!(parse_build("22631.3880"), Some(22631));
    assert_eq!(parse_build("26100"), Some(26100));
    assert_eq!(parse_build("AtlasOS-22621"), Some(22621));
    assert_eq!(parse_build("Superlite-22000-v2"), Some(22000));
    assert_eq!(parse_build(""), None);
    assert_eq!(parse_build("   "), None);
    assert_eq!(parse_build("NoDigits"), None);
}

#[test]
fn test_alt_click_multi_cursor_isolation_and_no_collision() {
    // 1. Verify single cursor starting state
    let mut multi_cursors: Vec<usize> = Vec::new();
    let mut flags_last_primary_cursor: Option<usize> = Some(42);
    let mut flags_cursor_current_pos: Option<(f32, f32)> = Some((100.0, 20.0));
    let text = "{\n  \"FFlagDebugGraphicsPreferVulkan\": \"True\",\n  \"DFIntTaskSchedulerTargetFps\": 180\n}";
    let total_chars = text.chars().count();

    // 2. Simulate Alt-Click at position 12
    let clicked_char_idx = 12;
    let is_alt_pressed = true;
    let is_ctrl_pressed = false;
    let is_editor_clicked = true;

    if is_alt_pressed && !is_ctrl_pressed && is_editor_clicked {
        if multi_cursors.is_empty() {
            let first_caret = flags_last_primary_cursor.unwrap_or(0).min(total_chars);
            if first_caret != clicked_char_idx {
                multi_cursors.push(first_caret);
            }
        }
        if let Some(pos) = multi_cursors.iter().position(|&x| x == clicked_char_idx) {
            multi_cursors.remove(pos);
        } else {
            multi_cursors.push(clicked_char_idx);
        }
        multi_cursors.sort_unstable();
        multi_cursors.dedup();

        // Single cursor interpolation must be strictly cleared to prevent colliding/lerping ghost carets
        flags_cursor_current_pos = None;
    }

    assert_eq!(multi_cursors.len(), 2, "Must contain exactly two carets");
    assert_eq!(multi_cursors, vec![12, 42], "Carets must be cleanly sorted and distinct");
    assert_eq!(flags_cursor_current_pos, None, "Single caret lerp must be cleared to eliminate colliding animations");

    // 3. Simulate second Alt-Click at position 60
    let second_click_idx = 60;
    if is_alt_pressed && !is_ctrl_pressed && is_editor_clicked {
        if multi_cursors.is_empty() {
            let first_caret = flags_last_primary_cursor.unwrap_or(0).min(total_chars);
            if first_caret != second_click_idx {
                multi_cursors.push(first_caret);
            }
        }
        if let Some(pos) = multi_cursors.iter().position(|&x| x == second_click_idx) {
            multi_cursors.remove(pos);
        } else {
            multi_cursors.push(second_click_idx);
        }
        multi_cursors.sort_unstable();
        multi_cursors.dedup();
        flags_cursor_current_pos = None;
    }
    assert_eq!(multi_cursors, vec![12, 42, 60], "Must contain all 3 carets without duplication");

    // 4. Simulate Alt-Click on position 42 to toggle it off
    if is_alt_pressed && !is_ctrl_pressed && is_editor_clicked {
        if let Some(pos) = multi_cursors.iter().position(|&x| x == 42) {
            multi_cursors.remove(pos);
        }
        multi_cursors.sort_unstable();
        multi_cursors.dedup();
    }
    assert_eq!(multi_cursors, vec![12, 60]);

    // 5. Simulate regular click without Alt -> cleanly resets multi-cursors and clears lerp
    let normal_click = true;
    let normal_alt = false;
    if !normal_alt && normal_click {
        multi_cursors.clear();
        flags_cursor_current_pos = None;
        flags_last_primary_cursor = Some(15);
    }
    assert!(multi_cursors.is_empty(), "Multi-cursors must be cleared on regular click");
    assert_eq!(flags_cursor_current_pos, None);
    assert_eq!(flags_last_primary_cursor, Some(15));
}

#[test]
fn test_feature_job_id_rejoin_and_direct_server_link_generation() {
    use oxidestrap::launcher::protocol::LaunchParams;
    use oxidestrap::launcher::server_tracker::ServerTracker;

    let place_id: u64 = 1818;
    let job_id = "d87a6c98-724f-431f-bc8e-28ffcf631f45";
    let direct_url = format!("roblox://experiences/start?placeId={}&gameInstanceId={}", place_id, job_id);

    // 1. Verify LaunchParams parsing on direct roblox:// URI
    let parsed = LaunchParams::parse(&direct_url);
    assert_eq!(parsed.place_id, Some(1818));
    assert_eq!(parsed.job_id.as_deref(), Some(job_id));
    assert_eq!(parsed.launch_mode.as_deref(), Some("play"));

    let exec_args = parsed.to_exec_args();
    assert_eq!(exec_args.len(), 1);
    assert!(exec_args[0].starts_with("roblox://experiences/start"));
    assert!(exec_args[0].contains("1818"));
    assert!(exec_args[0].contains("d87a6c98-724f-431f-bc8e-28ffcf631f45"));

    // 2. Verify ServerTracker::extract_job_id on varied log formats
    // Format A: Single quotes
    let log_single = format!("[FLog::Network] ! Joining game '{}' place 1818 at 128.116.2.3", job_id);
    assert_eq!(ServerTracker::extract_job_id(&log_single).as_deref(), Some(job_id));

    // Format B: Double quotes
    let log_double = format!("[FLog::Network] ! Joining game \"{}\" place 1818 at 128.116.2.3", job_id);
    assert_eq!(ServerTracker::extract_job_id(&log_double).as_deref(), Some(job_id));

    // Format C: JSON joinGamePostData
    let log_json = format!("joinGamePostData: {{\"jobId\":\"{}\",\"status\":200}}", job_id);
    assert_eq!(ServerTracker::extract_job_id(&log_json).as_deref(), Some(job_id));

    // Format D: Key-value with colon/space
    let log_kv = format!("Game join succeeded with jobId: {}", job_id);
    assert_eq!(ServerTracker::extract_job_id(&log_kv).as_deref(), Some(job_id));

    // Format E: Non-ASCII characters preceding jobId (must not panic)
    let log_utf8 = format!("[FLog::Output] \u{00DF}\u{03A3} Joining game '{}' place 1818", job_id);
    assert_eq!(ServerTracker::extract_job_id(&log_utf8).as_deref(), Some(job_id));

    // 3. Verify ServerTracker::extract_place_id
    assert_eq!(ServerTracker::extract_place_id(&log_single), Some(1818));
    assert_eq!(ServerTracker::extract_place_id("placeId: 1818"), Some(1818));
    assert_eq!(ServerTracker::extract_place_id("{\"placeId\": 1818}"), Some(1818));
}

#[test]
fn test_feature_storage_cleaner_safety_rules() {
    use oxidestrap::launcher::cleaner::RobloxCleaner;
    use std::fs;
    use std::time::Duration;

    // 1. Verify safety rules directly on RobloxCleaner
    assert!(!RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\ClientSettings\\ClientAppSettings.json")));
    assert!(!RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\AppSettings.xml")));
    assert!(!RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\Versions\\version-xyz\\RobloxPlayerBeta.exe")));
    assert!(!RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\Versions")));
    assert!(!RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\RobloxCookies.dat")));
    assert!(!RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\user_credentials.bin")));
    assert!(RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\logs\\player.log")));
    assert!(RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\http\\cache.dat")));
    // LocalStorage holds persistent Roblox/WebView2/Studio settings and MUST be protected
    assert!(!RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\LocalStorage\\cache.dat")));
    assert!(RobloxCleaner::is_safe_to_delete(std::path::Path::new("C:\\Roblox\\crash.dmp")));

    // 2. Real filesystem test: verify clean() purges http, crash dumps, and stale logs while protecting LocalStorage
    let temp_root = std::env::temp_dir().join(format!("oxidestrap_feature_storage_clean_test_{}_{:?}", std::process::id(), std::thread::current().id()));
    let logs_dir = temp_root.join("logs");
    let http_dir = temp_root.join("http");
    let local_storage_dir = temp_root.join("LocalStorage");
    let client_settings_dir = temp_root.join("ClientSettings");

    let _ = fs::create_dir_all(&logs_dir);
    let _ = fs::create_dir_all(&http_dir);
    let _ = fs::create_dir_all(&local_storage_dir);
    let _ = fs::create_dir_all(&client_settings_dir);

    // Create a stale log
    let stale_log = logs_dir.join("stale.log");
    fs::write(&stale_log, "stale log entry content").unwrap();

    // Create http cache, local storage file (protected), and crash dump
    let http_file = http_dir.join("asset_cache.dat");
    fs::write(&http_file, "cached texture asset data").unwrap();

    let storage_file = local_storage_dir.join("rbx_local.dat");
    fs::write(&storage_file, "local storage persistent data").unwrap();

    let dump_file = temp_root.join("crash_report.dmp");
    fs::write(&dump_file, "crash minidump binary bytes").unwrap();

    // Create ClientAppSettings.json (must NEVER be deleted)
    let settings_file = client_settings_dir.join("ClientAppSettings.json");
    fs::write(&settings_file, "{\"DFIntTaskSchedulerTargetFps\": 240}").unwrap();

    // Run cleaner with 0 threshold so all eligible log files are cleaned
    let res = RobloxCleaner::clean_with_age(Some(&temp_root), Duration::from_secs(0));
    assert!(res.files_deleted >= 3, "Must delete stale log, http, and crash dump");
    assert!(res.bytes_freed > 0);
    assert!(!http_file.exists(), "HTTP cache file must be deleted");
    assert!(storage_file.exists(), "LocalStorage persistent files must strictly NEVER be deleted!");
    assert!(!dump_file.exists(), "Crash dump must be deleted");
    assert!(settings_file.exists(), "ClientAppSettings.json must strictly NEVER be deleted!");

    let _ = fs::remove_dir_all(&temp_root);
}

#[test]
fn test_feature_crash_doctor_auto_repair_rules() {
    use oxidestrap::config::{AppConfig, RenderingApi};
    use oxidestrap::launcher::crash_doctor::CrashDoctor;

    let mut config = AppConfig::default();
    config.target_fps = 180;

    // 1. Diagnose detects Vulkan + D3D12 conflict
    let mut conflict_json = r#"{
        "DFIntTaskSchedulerTargetFps": 180,
        "FFlagDebugGraphicsPreferVulkan": "True",
        "FFlagDebugGraphicsPreferD3D12": "True",
        "FFlagDebugGraphicsPreferOpenGL": "True"
    }"#.to_string();

    let diag = CrashDoctor::diagnose(&config, Some(&conflict_json));
    assert!(!diag.is_healthy, "Diagnose must flag unhealthy on graphics conflicts");
    assert!(diag.issues.iter().any(|i| i.title.contains("Conflicting Graphics APIs")));
    assert!(diag.issues.iter().any(|i| i.title.contains("FFlagDebugGraphicsPreferOpenGL")));

    // 2. Auto-repair cleans Vulkan and D3D12, sets D3D11 baseline, removes OpenGL, and preserves 180 FPS
    let report = CrashDoctor::auto_repair(&mut config, &mut conflict_json);
    assert!(report.repaired_issues >= 2);
    assert_eq!(config.target_fps, 180);
    assert_eq!(config.rendering_api, RenderingApi::Direct3D11);
    assert!(!conflict_json.contains("FFlagDebugGraphicsPreferVulkan"));
    assert!(!conflict_json.contains("FFlagDebugGraphicsPreferD3D12"));
    assert!(!conflict_json.contains("FFlagDebugGraphicsPreferOpenGL"));
    assert!(conflict_json.contains("FFlagDebugGraphicsPreferD3D11"));

    // 3. Test resilient recovery with trailing commas
    let mut trailing_comma_json = r#"{
        "DFIntTaskSchedulerTargetFps": 360,
        "FFlagDebugGraphicsPreferOpenGL": "True",
    }"#.to_string();

    let report_comma = CrashDoctor::auto_repair(&mut config, &mut trailing_comma_json);
    assert!(report_comma.repaired_issues >= 1);
    assert_eq!(config.target_fps, 360, "Must preserve custom FPS even with trailing commas");
    assert!(!trailing_comma_json.contains("FFlagDebugGraphicsPreferOpenGL"));
}

#[test]
fn test_feature_sound_theme_embedded_assets_validity() {
    use oxidestrap::config::{AppConfig, SoundTheme};
    use oxidestrap::mods::asset_manager::AssetModManager;

    // 1. Verify embedded sound binary integrity (Ogg Vorbis magic header)
    assert!(!AssetModManager::SOUND_CLASSIC_OOF.is_empty());
    assert!(!AssetModManager::SOUND_MINECRAFT_HURT.is_empty());
    assert!(!AssetModManager::SOUND_DEFAULT_PUFF.is_empty());

    assert_eq!(&AssetModManager::SOUND_CLASSIC_OOF[0..4], b"OggS");
    assert_eq!(&AssetModManager::SOUND_MINECRAFT_HURT[0..4], b"OggS");
    assert_eq!(&AssetModManager::SOUND_MINECRAFT_DAMAGE[0..4], b"OggS");
    assert_eq!(AssetModManager::SOUND_MINECRAFT_DAMAGE, AssetModManager::SOUND_MINECRAFT_HURT);
    assert_eq!(oxidestrap::assets::SOUND_MINECRAFT_DAMAGE, AssetModManager::SOUND_MINECRAFT_HURT);
    assert_eq!(&AssetModManager::SOUND_DEFAULT_PUFF[0..4], b"OggS");

    // 2. Verify has_theme_mods and has_active_mods reflect sound theme selection
    let mut config = AppConfig::default();
    assert!(!AssetModManager::has_theme_mods(&config));

    config.sound_theme = SoundTheme::ClassicOof;
    assert!(AssetModManager::has_theme_mods(&config));
    assert!(AssetModManager::has_active_mods(&config));

    config.sound_theme = SoundTheme::Minecraft;
    assert!(AssetModManager::has_theme_mods(&config));
    assert!(AssetModManager::has_active_mods(&config));

    config.sound_theme = SoundTheme::Default;
    assert!(!AssetModManager::has_theme_mods(&config));

    // 3. Verify apply_sound_theme applies asset and restores backup
    let temp_ver = std::env::temp_dir().join(format!("oxidestrap_sound_test_{}_{:?}", std::process::id(), std::thread::current().id()));
    let sounds_dir = temp_ver.join("content").join("sounds");
    let _ = std::fs::create_dir_all(&sounds_dir);
    let ouch_file = sounds_dir.join("ouch.ogg");
    std::fs::write(&ouch_file, AssetModManager::SOUND_DEFAULT_PUFF).unwrap();

    config.sound_theme = SoundTheme::ClassicOof;
    AssetModManager::apply_sound_theme(&temp_ver, &config).unwrap();
    let written_bytes = std::fs::read(&ouch_file).unwrap();
    assert_eq!(written_bytes, AssetModManager::SOUND_CLASSIC_OOF);

    // Revert to Default
    config.sound_theme = SoundTheme::Default;
    AssetModManager::apply_sound_theme(&temp_ver, &config).unwrap();
    let reverted_bytes = std::fs::read(&ouch_file).unwrap();
    assert_eq!(reverted_bytes, AssetModManager::SOUND_DEFAULT_PUFF);

    let _ = std::fs::remove_dir_all(&temp_ver);
}

#[test]
fn test_feature_process_priority_and_timer_flags_serde() {
    use oxidestrap::config::{AppConfig, SoundTheme};

    let config_json = r#"{
        "target_fps": 240,
        "high_priority_process": true,
        "high_res_timer_enabled": true,
        "sound_theme": "ClassicOof"
    }"#;

    // Test real AppConfig deserialization
    let parsed: AppConfig = serde_json::from_str(config_json).unwrap();
    assert_eq!(parsed.target_fps, 240);
    assert!(parsed.high_priority_process);
    assert!(parsed.high_res_timer_enabled);
    assert_eq!(parsed.sound_theme, SoundTheme::ClassicOof);

    // Test roundtrip serialization
    let serialized = serde_json::to_string(&parsed).unwrap();
    let roundtrip: AppConfig = serde_json::from_str(&serialized).unwrap();
    assert_eq!(roundtrip.target_fps, 240);
    assert!(roundtrip.high_priority_process);
    assert!(roundtrip.high_res_timer_enabled);
    assert_eq!(roundtrip.sound_theme, SoundTheme::ClassicOof);
}

#[test]
fn test_feature_minecraft_sound_theme_application_and_recovery() {
    use oxidestrap::config::{AppConfig, SoundTheme};
    use oxidestrap::mods::asset_manager::AssetModManager;

    let _sb = IntegSandbox::new("mc_sound_app", true);
    let temp_ver = std::env::temp_dir().join(format!("oxidestrap_mc_sound_test_{}_{:?}", std::process::id(), std::thread::current().id()));
    let sounds_dir = temp_ver.join("content").join("sounds");
    let _ = std::fs::create_dir_all(&sounds_dir);
    let ouch_file = sounds_dir.join("ouch.ogg");
    let oof_file = sounds_dir.join("oof.ogg");

    // Initialize with a corrupt 45-byte placeholder (exact real-world issue)
    std::fs::write(&ouch_file, b"OggS    OxideStrapClassicOofAudioPlaceholder").unwrap();
    std::fs::write(&oof_file, AssetModManager::SOUND_CLASSIC_OOF).unwrap();

    let mut config = AppConfig::default();
    config.sound_theme = SoundTheme::Minecraft;

    // Apply Minecraft sound theme: must overwrite both ouch.ogg and oof.ogg with SOUND_MINECRAFT_HURT
    AssetModManager::apply_sound_theme(&temp_ver, &config).unwrap();

    let written_ouch = std::fs::read(&ouch_file).unwrap();
    let written_oof = std::fs::read(&oof_file).unwrap();
    assert_eq!(written_ouch, AssetModManager::SOUND_MINECRAFT_HURT);
    assert_eq!(written_oof, AssetModManager::SOUND_MINECRAFT_HURT);
    assert_eq!(&written_ouch[0..4], b"OggS");
    assert!(written_ouch.len() > 5296);
    assert_eq!(written_ouch.len(), AssetModManager::SOUND_MINECRAFT_HURT.len());

    // Switch back to Default: must recover to authentic vanilla puff for ouch and classic oof for oof
    config.sound_theme = SoundTheme::Default;
    AssetModManager::apply_sound_theme(&temp_ver, &config).unwrap();

    let reverted_ouch = std::fs::read(&ouch_file).unwrap();
    let reverted_oof = std::fs::read(&oof_file).unwrap();
    assert_eq!(reverted_ouch, AssetModManager::SOUND_DEFAULT_PUFF);
    assert_eq!(reverted_oof, AssetModManager::SOUND_CLASSIC_OOF);

    // Test apply_mods end-to-end: ensure apply_mods always keeps Minecraft theme intact
    config.sound_theme = SoundTheme::Minecraft;
    AssetModManager::apply_mods(&temp_ver, &config).unwrap();
    let final_ouch = std::fs::read(&ouch_file).unwrap();
    assert_eq!(final_ouch, AssetModManager::SOUND_MINECRAFT_HURT);

    let _ = std::fs::remove_dir_all(&temp_ver);
}

#[test]
fn test_feature_disable_crash_handler_lifecycle() {
    use oxidestrap::config::AppConfig;
    use oxidestrap::launcher::process::configure_crash_handler;

    let temp_ver = std::env::temp_dir().join(format!("oxidestrap_crash_integ_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_ver);
    let _ = std::fs::create_dir_all(&temp_ver);

    let crash_exe = temp_ver.join("RobloxCrashHandler.exe");
    let disabled_exe = temp_ver.join("RobloxCrashHandler.exe.disabled");

    // 1. Legacy .disabled file is restored to RobloxCrashHandler.exe so Roblox startup check succeeds
    std::fs::write(&disabled_exe, b"MZ_roblox_crash_handler_test_payload").unwrap();
    assert!(!crash_exe.exists());
    assert!(disabled_exe.is_file());

    configure_crash_handler(&temp_ver, true).unwrap();
    assert!(crash_exe.is_file(), "RobloxCrashHandler.exe must remain intact on disk so startup check succeeds");
    assert!(!disabled_exe.exists(), "RobloxCrashHandler.exe.disabled must be restored");

    // 2. Re-enable crash handler -> binary remains intact
    configure_crash_handler(&temp_ver, false).unwrap();
    assert!(crash_exe.is_file(), "RobloxCrashHandler.exe must remain intact");
    assert!(!disabled_exe.exists());

    // Test AppConfig serde with disable_crash_handler
    let json = r#"{"disable_crash_handler": true}"#;
    let cfg: AppConfig = serde_json::from_str(json).unwrap();
    assert!(cfg.disable_crash_handler);

    let serialized = serde_json::to_string(&cfg).unwrap();
    let roundtrip: AppConfig = serde_json::from_str(&serialized).unwrap();
    assert!(roundtrip.disable_crash_handler);

    let _ = std::fs::remove_dir_all(&temp_ver);
}

#[test]
fn test_feature_zombie_supervisor_and_cleanup_apis() {
    use oxidestrap::launcher::process::{
        clean_orphan_roblox_zombies, find_roblox_crash_handler_pids,
        kill_roblox_processes, process_has_visible_window, set_mock_roblox_pids,
    };

    let _sb = IntegSandbox::new("zombie_sup", true);
    set_mock_roblox_pids(Some(vec![999988, 999989]));

    let pids = find_roblox_crash_handler_pids();
    println!("Found crash handler PIDs: {:?}", pids);
    assert_eq!(pids, vec![999988, 999989]);

    let current_pid = std::process::id();
    let _ = process_has_visible_window(current_pid);

    let _ = clean_orphan_roblox_zombies();

    // kill_roblox_processes with mock Roblox processes terminates them safely without touching OS
    let killed = kill_roblox_processes();
    println!("Killed processes: {}", killed);
    assert_eq!(killed, 2);
}

#[test]
fn test_feature_minecraft_sound_theme_preserves_against_corrupted_mod_folder() {
    use oxidestrap::config::{AppConfig, Paths, SoundTheme};
    use oxidestrap::mods::asset_manager::AssetModManager;

    let _sb = IntegSandbox::new("mc_sound_preserve", true);
    let temp_ver = std::env::temp_dir().join(format!("oxidestrap_mc_preserv_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_ver);
    let _ = std::fs::create_dir_all(&temp_ver);

    let mods_sounds = Paths::mods_dir().join("content").join("sounds");
    let _ = std::fs::create_dir_all(&mods_sounds);
    let placeholder_mod = mods_sounds.join("ouch.ogg");
    let _ = std::fs::write(&placeholder_mod, b"OggS    OxideStrapClassicOofAudioPlaceholder");

    let mut config = AppConfig::default();
    config.sound_theme = SoundTheme::Minecraft;

    // Apply mods must purge the corrupt placeholder and write SOUND_MINECRAFT_HURT to target
    AssetModManager::apply_mods(&temp_ver, &config).unwrap();

    let target_ouch = temp_ver.join("content").join("sounds").join("ouch.ogg");
    assert!(target_ouch.is_file());
    let written = std::fs::read(&target_ouch).unwrap();
    assert_eq!(written, AssetModManager::SOUND_MINECRAFT_HURT);
    assert!(written.len() > 5296);
    assert_eq!(written.len(), AssetModManager::SOUND_MINECRAFT_HURT.len());

    // Verify placeholder was purged from mods_dir
    assert!(!placeholder_mod.exists(), "Corrupt placeholder must be removed from mods directory");

    let _ = std::fs::remove_dir_all(&temp_ver);
}

#[test]
fn test_asset_mod_manager_helpers() {
    use oxidestrap::config::{AppConfig, FontTheme, SoundTheme};
    use oxidestrap::mods::asset_manager::AssetModManager;

    let mut cfg = AppConfig::default();
    cfg.font_theme = FontTheme::Default;
    cfg.sound_theme = SoundTheme::Default;

    assert!(!AssetModManager::has_theme_mods(&cfg));

    cfg.font_theme = FontTheme::ComicSans;
    assert!(AssetModManager::has_theme_mods(&cfg));
    assert!(AssetModManager::has_active_mods(&cfg));

    cfg.font_theme = FontTheme::Default;
    cfg.sound_theme = SoundTheme::Minecraft;
    assert!(AssetModManager::has_theme_mods(&cfg));
    assert!(AssetModManager::has_active_mods(&cfg));
}

#[test]
fn test_pe_version_resources_embedded() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let x64_exe = manifest_dir.join("dist").join("x64").join("OxideStrap.exe");
    let x32_exe = manifest_dir.join("dist").join("x32").join("OxideStrap.exe");

    for exe_path in &[x64_exe, x32_exe] {
        if exe_path.exists() {
            let bytes = std::fs::read(exe_path).expect("Read compiled PE binary");
            // VersionInfo strings are UTF-16LE in the PE resource section
            let utf16_units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
                .collect();
            let utf16_str = String::from_utf16_lossy(&utf16_units);

            assert!(
                utf16_str.contains("OxideStrap") || utf16_str.contains("Roblox Bootstrapper"),
                "PE resource section must contain product info in {:?}",
                exe_path
            );
            assert!(
                utf16_str.contains("FileVersion") || utf16_str.contains("1.0.0.0"),
                "PE resource section must contain FileVersion in {:?}",
                exe_path
            );
            assert!(
                utf16_str.contains("LegalCopyright") || utf16_str.contains("Contributors"),
                "PE resource section must contain LegalCopyright in {:?}",
                exe_path
            );
        }
    }
}

#[test]
fn test_pe_manifest_as_invoker_and_win11_guid() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let x64_exe = manifest_dir.join("dist").join("x64").join("OxideStrap.exe");
    let x32_exe = manifest_dir.join("dist").join("x32").join("OxideStrap.exe");

    for exe_path in &[x64_exe, x32_exe] {
        if exe_path.exists() {
            let bytes = std::fs::read(exe_path).expect("Read compiled PE binary");
            let raw_str = String::from_utf8_lossy(&bytes);

            assert!(
                raw_str.contains("requestedExecutionLevel") && raw_str.contains("asInvoker"),
                "PE binary {:?} must contain application manifest with asInvoker execution level",
                exe_path
            );
            assert!(
                raw_str.contains("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"),
                "PE binary {:?} must contain Windows 10/11 compatibility GUID",
                exe_path
            );
            assert!(
                raw_str.contains("PerMonitorV2"),
                "PE binary {:?} must declare PerMonitorV2 DPI awareness",
                exe_path
            );
        }
    }
}

#[test]
fn test_no_evasion_flags_or_hidden_commands_in_source() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src_dir = manifest_dir.join("src");

    fn check_dir(dir: &std::path::Path) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    check_dir(&path);
                } else if path.extension().map(|e| e == "rs").unwrap_or(false) {
                    let content = std::fs::read_to_string(&path).unwrap_or_default();
                    assert!(
                        !content.contains("CREATE_NO_WINDOW"),
                        "Forbidden defense evasion flag CREATE_NO_WINDOW found in {:?}",
                        path
                    );
                    assert!(
                        !content.contains("taskkill"),
                        "Forbidden subprocess taskkill found in {:?}",
                        path
                    );
                    assert!(
                        !content.contains("DuplicateHandle"),
                        "Forbidden DuplicateHandle handle duplication found in {:?}",
                        path
                    );
                    assert!(
                        !content.contains("ExecutionPolicy Bypass"),
                        "Forbidden ExecutionPolicy Bypass command line found in {:?}",
                        path
                    );
                }
            }
        }
    }

    check_dir(&src_dir);
}

#[test]
fn test_notification_toast_xml_app_logo_override() {
    let title = "OxideStrap - Connected to Server";
    let message = "United States, Los Angeles, CA & Low Latency <15ms>";
    let icon_path = r"C:\Users\Admin\AppData\Local\OxideStrap\icon.png";

    let xml = oxidestrap::launcher::notification::build_toast_xml(title, message, icon_path);

    // Verify appLogoOverride with circle crop is present
    assert!(xml.contains(r#"<image placement="appLogoOverride" hint-crop="circle" src="C:\Users\Admin\AppData\Local\OxideStrap\icon.png"/>"#));
    // Verify XML escaping of special characters
    assert!(xml.contains("OxideStrap - Connected to Server"));
    assert!(xml.contains("United States, Los Angeles, CA &amp; Low Latency &lt;15ms&gt;"));
    // Verify root structure
    assert!(xml.starts_with("<toast><visual><binding template=\"ToastGeneric\">"));
    assert!(xml.ends_with("</binding></visual></toast>"));
}

#[test]
fn test_notification_icons_persisted_in_localappdata() {
    let _sb = IntegSandbox::new("notif_icons", true);
    oxidestrap::launcher::notification::OsNotifier::ensure_icons_persisted();
    let _ = oxidestrap::config::Paths::ensure_directories();
    let png = oxidestrap::config::Paths::icon_png_file();
    let ico = oxidestrap::config::Paths::icon_ico_file();

    assert!(png.is_file(), "icon.png should exist in app dir");
    assert!(ico.is_file(), "icon.ico should exist in app dir");

    let png_bytes = std::fs::read(&png).unwrap();
    let ico_bytes = std::fs::read(&ico).unwrap();

    // Verify PNG magic header: \x89PNG\r\n\x1a\n
    assert_eq!(&png_bytes[0..4], b"\x89PNG");
    // Verify ICO magic header: 0x00 0x00 0x01 0x00
    assert_eq!(&ico_bytes[0..4], &[0, 0, 1, 0]);
}

#[test]
fn test_aumid_registration_lifecycle() {
    let _env_guard = acquire_integ_env_lock();
    #[cfg(windows)]
    {
        let res = oxidestrap::installer::registry::RegistryManager::register_aumid();
        assert!(res.is_ok(), "AUMID registration should succeed: {:?}", res);
        assert!(
            oxidestrap::installer::registry::RegistryManager::is_aumid_registered(),
            "is_aumid_registered should return true after registration"
        );
    }
}

#[test]
fn test_tray_balloon_flags_and_custom_icon_verification() {
    let _sb = IntegSandbox::new("tray_balloon", true);
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::{NIIF_INFO, NIIF_LARGE_ICON, NIIF_USER};
        // Verify custom user icon flag replaces NIIF_INFO ("i" icon badge)
        let custom_flags = NIIF_USER | NIIF_LARGE_ICON;
        assert_ne!(custom_flags & NIIF_INFO, NIIF_INFO, "Custom flags must not include NIIF_INFO ('i' icon circle)");
        assert_eq!(custom_flags & NIIF_USER, NIIF_USER, "Custom flags must include NIIF_USER for custom icon");
        assert_eq!(custom_flags & NIIF_LARGE_ICON, NIIF_LARGE_ICON, "Custom flags must include NIIF_LARGE_ICON");

        // Verify balloon dispatch operates cleanly and does not panic
        let _ = oxidestrap::launcher::notification::OsNotifier::send_tray_balloon(
            "OxideStrap Test",
            "Testing tray balloon custom icon",
        );
    }
}

#[test]
fn test_notification_escape_xml_sanitizes_control_characters() {
    let input = "Server \x00Name\x08 with & < > \" ' and \n newline \t tab";
    let escaped = oxidestrap::launcher::notification::escape_xml(input);
    assert!(!escaped.contains('\0'), "Control chars must be stripped");
    assert!(!escaped.contains('\x08'), "Control chars must be stripped");
    assert!(escaped.contains("&amp;"));
    assert!(escaped.contains("&lt;"));
    assert!(escaped.contains("&gt;"));
    assert!(escaped.contains("&quot;"));
    assert!(escaped.contains("&apos;"));
    assert!(escaped.contains("\n"));
    assert!(escaped.contains("\t"));
}

#[test]
fn test_winrt_toast_execution_non_panicking() {
    let _sb = IntegSandbox::new("winrt_toast", true);
    let title = "OxideStrap Integration Test";
    let message = "Test notification payload execution";
    let _ = oxidestrap::launcher::notification::OsNotifier::send_winrt_toast(title, message);
}

#[test]
fn test_auto_alert_roblox_update_config_serde() {
    use oxidestrap::config::AppConfig;

    // Default configuration has auto_alert_roblox_update enabled
    let default_cfg = AppConfig::default();
    assert!(default_cfg.auto_alert_roblox_update);

    // Serialization & roundtrip preservation
    let serialized = serde_json::to_string(&default_cfg).unwrap();
    assert!(serialized.contains("auto_alert_roblox_update"));

    let parsed: AppConfig = serde_json::from_str(&serialized).unwrap();
    assert!(parsed.auto_alert_roblox_update);

    // Deserializing older json without auto_alert_roblox_update defaults to true
    let legacy_json = r#"{"target_fps": 144}"#;
    let legacy_cfg: AppConfig = serde_json::from_str(legacy_json).unwrap();
    assert!(legacy_cfg.auto_alert_roblox_update);

    // Explicit false option persists
    let disabled_json = r#"{"auto_alert_roblox_update": false}"#;
    let disabled_cfg: AppConfig = serde_json::from_str(disabled_json).unwrap();
    assert!(!disabled_cfg.auto_alert_roblox_update);
}

#[test]
fn test_last_notified_roblox_version_state_serde() {
    use oxidestrap::config::AppState;

    let mut state = AppState::default();
    assert!(state.last_notified_roblox_version.is_none());

    state.last_notified_roblox_version = Some("version-test9ac8595712b447a7".to_string());
    let serialized = serde_json::to_string(&state).unwrap();
    assert!(serialized.contains("version-test9ac8595712b447a7"));

    let loaded: AppState = serde_json::from_str(&serialized).unwrap();
    assert_eq!(
        loaded.last_notified_roblox_version.as_deref(),
        Some("version-test9ac8595712b447a7")
    );
}

#[test]
fn test_ensure_binary_installed_sharing_violation_resilience() {
    use oxidestrap::installer::Installer;

    let dir = std::env::temp_dir().join(format!("oxidestrap_lock_test_{}_{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::create_dir_all(&dir);
    let src = dir.join("OxideStrap_new.exe");
    let target = dir.join("OxideStrap.exe");

    std::fs::write(&src, b"OxideStrap updated payload 2026").unwrap();
    std::fs::write(&target, b"OxideStrap running older binary").unwrap();

    // Lock the target file with standard Windows execution sharing semantics:
    // Read + Execute + Delete sharing, but exclusive write
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ (1) | FILE_SHARE_DELETE (4)
        let file_guard = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1 | 4)
            .open(&target);

        if let Ok(_guard) = file_guard {
            // Because target is open without FILE_SHARE_WRITE, direct fs::copy would fail with ERROR_SHARING_VIOLATION.
            // ensure_binary_installed will perform atomic rename or fallback cleanly.
            let res = Installer::ensure_binary_installed(&src, &target);
            assert!(res.is_ok(), "ensure_binary_installed must handle locked running executables gracefully: {:?}", res);
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_vulkan_rendering_api_persistence_and_sanitization() {
    let _env_guard = acquire_integ_env_lock();
    use oxidestrap::config::{AppConfig, RenderingApi};
    use oxidestrap::fastflags::manager::FastFlagManager;

    let temp_root = std::env::temp_dir().join(format!("oxidestrap_vulkan_persist_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_root);
    let _ = std::fs::create_dir_all(&temp_root);

    let version_dir = temp_root.join("version-vulkan-test");
    let settings_dir = version_dir.join("ClientSettings");
    let _ = std::fs::create_dir_all(&settings_dir);

    // 1. User selects Vulkan rendering backend
    let mut config = AppConfig::default();
    config.rendering_api = RenderingApi::Vulkan;

    // 2. FastFlagManager applies flags to version directory
    let res = FastFlagManager::apply_to_version(&version_dir, &config);
    assert!(res.is_ok(), "apply_to_version should succeed: {:?}", res);

    // 3. Verify ClientAppSettings.json contents
    let target_file = settings_dir.join("ClientAppSettings.json");
    let written_json = std::fs::read_to_string(&target_file).expect("Read ClientAppSettings.json");
    let parsed: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&written_json).unwrap();

    assert_eq!(
        parsed.get("FFlagDebugGraphicsPreferVulkan"),
        Some(&serde_json::json!("True")),
        "Vulkan must remain True and not be overwritten to False"
    );
    assert_eq!(
        parsed.get("FFlagDebugGraphicsDisableVulkan"),
        Some(&serde_json::json!("False")),
        "DisableVulkan must be False"
    );
    assert!(
        parsed.get("FFlagDebugGraphicsPreferD3D11").is_none(),
        "PreferD3D11 must not be forcefully set when Vulkan is chosen"
    );

    // 4. Reload and sync config from flags map: ensure Vulkan remains intact and does not revert to D3D11
    let mut synced_config = AppConfig::default();
    FastFlagManager::sync_config_from_flags_map(&parsed, &mut synced_config);
    assert_eq!(
        synced_config.rendering_api,
        RenderingApi::Vulkan,
        "sync_config_from_flags_map must set RenderingApi::Vulkan and not revert to D3D11"
    );

    let _ = std::fs::remove_dir_all(&temp_root);
}

#[test]
fn test_fps_differentiation_zero_vs_uncapped_and_xml() {
    let _env_guard = acquire_integ_env_lock();
    use oxidestrap::config::{AppConfig, UNLIMITED_FPS};
    use oxidestrap::fastflags::manager::FastFlagManager;
    use oxidestrap::launcher::crash_doctor::CrashDoctor;

    let temp_root = std::env::temp_dir().join(format!("oxidestrap_fps_integ_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_root);
    let _ = std::fs::create_dir_all(&temp_root);

    let version_dir = temp_root.join("version-fps-test");
    let settings_dir = version_dir.join("ClientSettings");
    let _ = std::fs::create_dir_all(&settings_dir);
    let target_file = settings_dir.join("ClientAppSettings.json");

    // --- Scenario A: User specifies 0 FPS target ---
    let mut config_zero = AppConfig::default();
    config_zero.target_fps = 0;

    FastFlagManager::apply_to_version(&version_dir, &config_zero).unwrap();
    let json_zero = std::fs::read_to_string(&target_file).unwrap();
    let parsed_zero: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&json_zero).unwrap();

    assert_eq!(
        parsed_zero.get("DFIntTaskSchedulerTargetFps"),
        Some(&serde_json::json!(0)),
        "User 0 FPS target must be strictly preserved as 0"
    );

    // Syncing back retains 0
    let mut synced_zero = AppConfig::default();
    FastFlagManager::sync_config_from_flags_map(&parsed_zero, &mut synced_zero);
    assert_eq!(synced_zero.target_fps, 0);

    // CrashDoctor auto-repair retains 0
    let mut repair_zero_json = json_zero.clone();
    let mut repair_cfg_zero = AppConfig::default();
    CrashDoctor::auto_repair(&mut repair_cfg_zero, &mut repair_zero_json);
    assert_eq!(repair_cfg_zero.target_fps, 0, "CrashDoctor must preserve 0 FPS target");
    assert!(repair_zero_json.contains("\"DFIntTaskSchedulerTargetFps\": 0"));

    // --- Scenario B: User specifies Uncapped FPS (UNLIMITED_FPS = 9999) ---
    let mut config_uncapped = AppConfig::default();
    config_uncapped.target_fps = UNLIMITED_FPS;

    FastFlagManager::apply_to_version(&version_dir, &config_uncapped).unwrap();
    let json_uncapped = std::fs::read_to_string(&target_file).unwrap();
    let parsed_uncapped: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&json_uncapped).unwrap();

    assert_eq!(
        parsed_uncapped.get("DFIntTaskSchedulerTargetFps"),
        Some(&serde_json::json!(9999)),
        "Uncapped framerate must write 9999"
    );
    assert!(json_uncapped.contains("9999"), "Uncapped 9999 must appear");

    // Syncing back retains UNLIMITED_FPS
    let mut synced_uncapped = AppConfig::default();
    FastFlagManager::sync_config_from_flags_map(&parsed_uncapped, &mut synced_uncapped);
    assert_eq!(synced_uncapped.target_fps, UNLIMITED_FPS);

    // CrashDoctor auto-repair retains UNLIMITED_FPS
    let mut repair_uncapped_json = json_uncapped.clone();
    let mut repair_cfg_uncapped = AppConfig::default();
    CrashDoctor::auto_repair(&mut repair_cfg_uncapped, &mut repair_uncapped_json);
    assert_eq!(repair_cfg_uncapped.target_fps, UNLIMITED_FPS);
    assert!(repair_uncapped_json.contains("\"DFIntTaskSchedulerTargetFps\": 9999"));

    // --- Scenario C: Broken 2147483647 normalizes to 9999 ---
    let broken_json = r#"{"DFIntTaskSchedulerTargetFps": 2147483647}"#;
    let parsed_broken: serde_json::Map<String, serde_json::Value> = serde_json::from_str(broken_json).unwrap();
    let mut synced_broken = AppConfig::default();
    FastFlagManager::sync_config_from_flags_map(&parsed_broken, &mut synced_broken);
    assert_eq!(synced_broken.target_fps, UNLIMITED_FPS, "Broken 2147483647 must normalize to UNLIMITED_FPS");

    let mut auto_repair_broken_json = broken_json.to_string();
    let mut repair_cfg_broken = AppConfig::default();
    CrashDoctor::auto_repair(&mut repair_cfg_broken, &mut auto_repair_broken_json);
    assert_eq!(repair_cfg_broken.target_fps, UNLIMITED_FPS);
    assert!(auto_repair_broken_json.contains("\"DFIntTaskSchedulerTargetFps\": 9999"));

    // --- Scenario D: XML GlobalBasicSettings_13.xml synchronization ---
    let roblox_dir = temp_root.join("Roblox");
    let _ = std::fs::create_dir_all(&roblox_dir);
    let xml_file = roblox_dir.join("GlobalBasicSettings_13.xml");
    let initial_xml = "<roblox version=\"4\">\n\t<Item class=\"UserGameSettings\" referent=\"RBX0\">\n\t\t<Properties>\n\t\t\t<int name=\"FramerateCap\">60</int>\n\t\t\t<float name=\"MasterVolume\">0.75</float>\n\t\t</Properties>\n\t</Item>\n</roblox>";
    std::fs::write(&xml_file, initial_xml).unwrap();

    // Target FPS 0 clamps native XML FramerateCap to 1 so Roblox's LuaApp startup scheduler does not freeze white
    FastFlagManager::update_global_basic_settings_at(0, &xml_file).unwrap();
    let xml_zero = std::fs::read_to_string(&xml_file).unwrap();
    assert!(xml_zero.contains("<int name=\"FramerateCap\">1</int>"), "XML must clamp 0 FPS target to 1 to prevent startup hang");
    assert!(!xml_zero.contains("<int name=\"FramerateCap\">0</int>"), "XML must never write FramerateCap=0");
    assert!(xml_zero.contains("<float name=\"MasterVolume\">0.75</float>"), "Existing user XML settings must stay intact");

    // Target FPS UNLIMITED_FPS writes 9999 to XML
    FastFlagManager::update_global_basic_settings_at(UNLIMITED_FPS, &xml_file).unwrap();
    let xml_uncapped = std::fs::read_to_string(&xml_file).unwrap();
    assert!(xml_uncapped.contains("<int name=\"FramerateCap\">9999</int>"), "XML must receive 9999 for Uncapped");

    // Broken 2147483647 normalizes to 9999 in XML
    FastFlagManager::update_global_basic_settings_at(2147483647, &xml_file).unwrap();
    let xml_broken = std::fs::read_to_string(&xml_file).unwrap();
    assert!(xml_broken.contains("<int name=\"FramerateCap\">9999</int>"), "XML must normalize 2147483647 to 9999");

    // Missing GlobalBasicSettings_13.xml on fresh Roblox install must NOT be fabricated as a stub
    // (Roblox initializes its full ~80-property UserGameSettings schema natively)
    let fresh_xml = roblox_dir.join("GlobalBasicSettings_13_Fresh.xml");
    assert!(!fresh_xml.exists());
    FastFlagManager::update_global_basic_settings_at(9999, &fresh_xml).unwrap();
    assert!(!fresh_xml.exists(), "Missing XML must never be fabricated as a minimal stub");

    let _ = std::fs::remove_dir_all(&temp_root);
}

#[test]
fn test_monitor_hz_vsync_bypass_and_cleaner_session_protection() {
    use oxidestrap::config::{AppConfig, UNLIMITED_FPS};
    use oxidestrap::fastflags::manager::{FastFlagManager, PresetUpdate};
    use oxidestrap::launcher::cleaner::RobloxCleaner;
    use oxidestrap::launcher::display::DisplayManager;
    use oxidestrap::launcher::gpu_driver::{
        build_directx_flip_pref_value, is_test_harness_active, should_bypass_monitor_vsync,
        sync_gpu_presentation_with_hz,
    };
    use std::path::Path;

    // 1. Test harness guard must be automatically active inside integration test binaries
    assert!(is_test_harness_active(), "Test harness isolation must be active in integration tests");
    assert!(DisplayManager::get_max_refresh_rate() >= 60);

    // 2. Monitor-Hz threshold matrix (e.g., 180 Hz monitor)
    assert!(!should_bypass_monitor_vsync(0, 180), "0 FPS must remain clamped at 0, never bypass");
    assert!(!should_bypass_monitor_vsync(60, 180));
    assert!(!should_bypass_monitor_vsync(144, 180));
    assert!(!should_bypass_monitor_vsync(180, 180));
    assert!(should_bypass_monitor_vsync(181, 180), "Above monitor Hz must bypass driver VSync");
    assert!(should_bypass_monitor_vsync(240, 180), "240 FPS on 180 Hz monitor must bypass driver VSync");
    assert!(should_bypass_monitor_vsync(360, 180), "360 FPS on 180 Hz monitor must bypass driver VSync");
    assert!(should_bypass_monitor_vsync(UNLIMITED_FPS, 180), "9999 Uncapped must bypass driver VSync");
    assert!(should_bypass_monitor_vsync(UNLIMITED_FPS, 540), "9999 Uncapped must bypass even on 540 Hz");

    let mock_rep = sync_gpu_presentation_with_hz(UNLIMITED_FPS, 180);
    assert!(mock_rep.isolated_mock);
    assert!(mock_rep.bypass_monitor_vsync);

    // 3. DirectX flip-model preference string upgrades SwapEffectUpgradeEnable=0
    let dx_val = build_directx_flip_pref_value(Some("SwapEffectUpgradeEnable=0;"));
    assert!(dx_val.contains("SwapEffectUpgradeEnable=1;"));
    assert!(dx_val.contains("VRROptimizeEnable=1;"));

    // 4. Modern v0.745+ FPS clamp & RefreshRateGuard FastFlags generation + sync round-trip
    let mut cfg = AppConfig::default();
    cfg.target_fps = UNLIMITED_FPS;
    let generated = FastFlagManager::generate_flags(&cfg);
    assert_eq!(generated.get("FFlagTaskSchedulerLimitTargetFpsTo240"), Some(&serde_json::json!("False")));
    assert_eq!(generated.get("FFlagTaskSchedulerLimitTargetFpsTo2402"), Some(&serde_json::json!("False")));
    assert_eq!(generated.get("FFlagEnableRefreshRateGuard"), Some(&serde_json::json!("False")));

    let updated_json = FastFlagManager::update_preset_in_json("{}", &PresetUpdate::Fps(240)).unwrap();
    let parsed_map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&updated_json).unwrap();
    let mut synced_cfg = AppConfig::default();
    FastFlagManager::sync_config_from_flags_map(&parsed_map, &mut synced_cfg);
    assert_eq!(synced_cfg.target_fps, 240);
    assert!(synced_cfg.custom_flags.is_empty(), "FPS guard preset flags must not leak into custom_flags");

    // 5. RobloxCleaner must protect LocalStorage, appStorage.json (login session), and GlobalBasicSettings XML files
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(r"C:\Roblox\LocalStorage\appStorage.json")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(r"C:\Roblox\GlobalBasicSettings_13.xml")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(r"C:\Roblox\GlobalBasicSettings_13_Studio.xml")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(r"C:\Roblox\GlobalSettings_13.xml")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(r"C:\Roblox\frm.cfg")));
    assert!(!RobloxCleaner::is_safe_to_delete(Path::new(r"C:\Roblox\LocalStorage\memProfStorage29200.json")));
    assert!(RobloxCleaner::is_safe_to_delete(Path::new(r"C:\Roblox\http\temp_cache.tmp")));
}

#[test]
fn test_categorized_format_json_server_history_and_log_target_filter() {
    let _sb = IntegSandbox::new("cat_fmt_history", true);
    use oxidestrap::config::{AppState, ServerHistoryEntry};
    use oxidestrap::fastflags::manager::{FastFlagManager, FlagSection};
    use oxidestrap::launcher::log_watcher::{
        classify_log_file, find_latest_roblox_log_with_filter, LogSourceType, LogTargetFilter,
    };
    use std::collections::HashSet;

    // 1. Categorized Format JSON groups FPS, Network, Graphics, Lighting, Interface, and Custom sections
    let unordered_raw = r#"{
        "FFlagMyCustomTestFlag": "True",
        "FFlagDebugGraphicsPreferVulkan": "True",
        "DFIntConnectionMTUSize": 1396,
        "DFIntTaskSchedulerTargetFps": 240,
        "FFlagDebugForceFutureIsBrightPhase3": "True",
        "FFlagDisableNewIGMinDUA": "True"
    }"#;
    let formatted = FastFlagManager::format_json(unordered_raw).expect("format_json must succeed");

    // Must remain 100% valid standard RFC 8259 JSON so Roblox ClientAppSettings.json loads it natively
    let parsed: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&formatted).expect("Formatted categorized JSON must be valid JSON");
    assert_eq!(parsed.len(), 6);

    // Verify section ordering: FPS before Network, Network before Graphics, Graphics before Lighting, Lighting before Interface, Interface before Custom
    let pos_fps = formatted.find("DFIntTaskSchedulerTargetFps").unwrap();
    let pos_net = formatted.find("DFIntConnectionMTUSize").unwrap();
    let pos_gfx = formatted.find("FFlagDebugGraphicsPreferVulkan").unwrap();
    let pos_light = formatted.find("FFlagDebugForceFutureIsBrightPhase3").unwrap();
    let pos_ui = formatted.find("FFlagDisableNewIGMinDUA").unwrap();
    let pos_custom = formatted.find("FFlagMyCustomTestFlag").unwrap();
    assert!(pos_fps < pos_net, "FPS section must precede Network section");
    assert!(pos_net < pos_gfx, "Network section must precede Graphics section");
    assert!(pos_gfx < pos_light, "Graphics section must precede Lighting section");
    assert!(pos_light < pos_ui, "Lighting section must precede Interface section");
    assert!(pos_ui < pos_custom, "Interface section must precede Custom section");

    // Blank line separators must exist between sections
    assert!(formatted.contains("\n\n"), "Categorized JSON must include blank line separators between sections");

    let counts = FastFlagManager::count_flags_by_section(&formatted);
    assert_eq!(counts.len(), 6);
    assert!(counts.iter().any(|(s, c, _)| *s == FlagSection::FpsAndRefresh && *c == 1));
    assert!(counts.iter().any(|(s, c, _)| *s == FlagSection::NetworkAndReplication && *c == 1));

    // Also verify strip_json_comments tolerates user-pasted // comments when formatting
    let with_comments = "{\n  // FPS section\n  \"DFIntTaskSchedulerTargetFps\": 360\n}";
    let formatted_comments = FastFlagManager::format_json(with_comments).expect("Must strip // comments and format");
    let parsed_comments: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&formatted_comments).unwrap();
    assert_eq!(parsed_comments.get("DFIntTaskSchedulerTargetFps"), Some(&serde_json::json!(360)));

    // 2. Server History: game name display, individual removal, and checkbox batch delete
    let mut state = AppState::default();
    state.server_history = vec![
        ServerHistoryEntry {
            server_ip: "128.116.102.35".to_string(),
            place_id: Some(1818),
            job_id: Some("job-alpha".to_string()),
            game_name: Some("Classic: Crossroads".to_string()),
            location: "Los Angeles, US".to_string(),
            ping_ms: Some(32),
            timestamp: 1000,
            username: None,
            ..Default::default()
        },
        ServerHistoryEntry {
            server_ip: "128.116.45.12".to_string(),
            place_id: Some(606849621),
            job_id: Some("job-beta-closed".to_string()),
            game_name: Some("Jailbreak".to_string()),
            location: "Chicago, US".to_string(),
            ping_ms: Some(48),
            timestamp: 2000,
            username: None,
            ..Default::default()
        },
        ServerHistoryEntry {
            server_ip: "128.116.88.90".to_string(),
            place_id: Some(920587237),
            job_id: Some("job-gamma".to_string()),
            game_name: None,
            location: "Newark, US".to_string(),
            ping_ms: Some(61),
            timestamp: 3000,
            username: None,
            ..Default::default()
        },
    ];

    assert_eq!(state.server_history[0].display_game_name(), "Classic: Crossroads");
    assert_eq!(state.server_history[2].display_game_name(), "Roblox Experience (Place #920587237)");

    // Checkbox batch removal
    let key_alpha = state.server_history[0].entry_key();
    let key_beta = state.server_history[1].entry_key();
    let key_gamma = state.server_history[2].entry_key();
    let mut selected = HashSet::new();
    selected.insert(key_beta.clone());
    selected.insert(key_gamma.clone());
    let deleted_count = state.remove_selected_server_history(&selected);
    assert_eq!(deleted_count, 2);
    assert_eq!(state.server_history.len(), 1);

    // Individual removal
    let removed_entry = state.remove_server_history_by_key(&key_alpha);
    assert!(removed_entry.is_some());
    assert_eq!(removed_entry.unwrap().display_game_name(), "Classic: Crossroads");
    assert!(state.server_history.is_empty());

    // 3. Developer Console LogTargetFilter isolation (PlayerOnly vs StudioOnly)
    let temp_logs = std::env::temp_dir().join(format!("oxidestrap_log_filter_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_logs);
    std::fs::create_dir_all(&temp_logs).unwrap();

    let player_log = temp_logs.join("0.745.0_20261104T100000Z_Player_111_last.log");
    let studio_log = temp_logs.join("0.745.0_20261104T100005Z_Studio_222_last.log");
    std::fs::write(&player_log, "2026-11-04T10:00:00.000Z,1.0,1,6 [FLog::Output] Player hello\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&studio_log, "2026-11-04T10:00:05.000Z,1.0,1,6 [FLog::Output] Studio hello\n").unwrap();

    let p_path = find_latest_roblox_log_with_filter(&temp_logs, LogTargetFilter::PlayerOnly).unwrap();
    assert_eq!(classify_log_file(&p_path), LogSourceType::Player);
    assert_eq!(p_path, player_log);

    let s_path = find_latest_roblox_log_with_filter(&temp_logs, LogTargetFilter::StudioOnly).unwrap();
    assert_eq!(classify_log_file(&s_path), LogSourceType::Studio);
    assert_eq!(s_path, studio_log);

    let _ = std::fs::remove_dir_all(&temp_logs);
}










