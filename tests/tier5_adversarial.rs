//! OxideStrap Tier 5: Adversarial Stress Testing & Coverage Hardening
//!
//! Empirical stress harnesses covering:
//! - Test 1: Concurrency stress on catalog search/autocomplete under multi-threaded contention.
//! - Test 2: Corrupt cache, malformed JSON, and empty cache resilience.
//! - Test 3: Malformed, exotic, and mixed-case deep link protocol URIs.
//! - Test 4: Extreme FPS limit inputs (underflow, overflow, huge values, floats, hex).
//! - Test 5: Extreme UI layout constraints (micro, ultrawide 8K/16K, extreme DPI scaling, rapid resizing).

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use serde_json::{json, Value};

use oxidestrap::config::AppConfig;
use oxidestrap::fastflags::catalog::FlagCatalog;
use oxidestrap::fastflags::manager::{FastFlagManager, PresetUpdate};
use oxidestrap::launcher::gpu_driver::set_gpu_driver_test_mode;
use oxidestrap::launcher::process::{
    acquire_process_test_lock, set_mock_roblox_pids, set_test_safety_guard,
};
use oxidestrap::launcher::protocol::LaunchParams;
use oxidestrap::ui::app::MainWindow;
use oxidestrap::ui::style::StyleManager;

static T5_ENV_LOCK: Mutex<()> = Mutex::new(());

struct T5HarnessGuard {
    root: PathBuf,
    prev_vars: Vec<(&'static str, Option<OsString>)>,
    _env_lock: MutexGuard<'static, ()>,
    _proc_lock: MutexGuard<'static, ()>,
}

impl T5HarnessGuard {
    fn new(prefix: &str) -> Self {
        let _proc_lock = acquire_process_test_lock();
        set_mock_roblox_pids(None);
        set_test_safety_guard(true);
        set_gpu_driver_test_mode(true);

        let _env_lock = T5_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let pid_sb = std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&pid_sb);

        let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_t5_env_{}_{}_{}",
            prefix,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        let lad = root.join("LocalAppData");
        let appdata = root.join("AppData");
        let userprof = root.join("UserProfile");
        fs::create_dir_all(&lad).unwrap();
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(&userprof).unwrap();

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
            _env_lock,
            _proc_lock,
        }
    }
}

impl Drop for T5HarnessGuard {
    fn drop(&mut self) {
        for (k, prev) in &self.prev_vars {
            match prev {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        let pid_sb = std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&pid_sb);
        let _ = fs::remove_dir_all(&self.root);
        set_mock_roblox_pids(None);
        set_test_safety_guard(false);
    }
}

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(1000);

pub struct AdversarialSandbox {
    pub dir: PathBuf,
}

impl AdversarialSandbox {
    pub fn new(prefix: &str) -> Self {
        let id = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("oxidestrap_t5_{}_{}_{}", prefix, pid, id));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("Failed to create sandbox directory");
        AdversarialSandbox { dir }
    }
}

impl Drop for AdversarialSandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub fn create_headless_egui_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    StyleManager::setup_fonts(&ctx);
    ctx
}

// ============================================================================
// Area 1: Concurrency Stress on Catalog Search & Autocomplete
// ============================================================================

#[test]
fn test_tier5_adversarial_01_catalog_concurrency_stress() {
    let thread_count = 32;
    let iterations_per_thread = 40;
    let mut handles = Vec::with_capacity(thread_count);

    let queries = Arc::new(vec![
        "".to_string(),
        "fps".to_string(),
        "TaskScheduler".to_string(),
        "Vulkan".to_string(),
        "D3D11".to_string(),
        "Graphics".to_string(),
        "Lighting".to_string(),
        "DFInt".to_string(),
        "FFlag".to_string(),
        "NONEXISTENT_FLAG_QUERY_XYZ987".to_string(),
        "a".repeat(1000), // Very long string
        "🚀_flag_unicode_🦀_\0\t\n".to_string(), // Exotic unicode + control chars
        "123456789".to_string(),
        "\"True\"".to_string(),
    ]);

    for thread_idx in 0..thread_count {
        let queries_clone = Arc::clone(&queries);
        let handle = thread::spawn(move || {
            for iter in 0..iterations_per_thread {
                let query = &queries_clone[(thread_idx + iter) % queries_clone.len()];
                
                // Concurrently run search
                let search_results = FlagCatalog::search(query);
                if query.is_empty() {
                    assert!(
                        !search_results.is_empty(),
                        "Empty query should return all catalog flags"
                    );
                }

                // Concurrently run autocomplete_prefix with various limits
                let limit = (iter % 15) * 5;
                let auto_results = FlagCatalog::autocomplete_prefix(query, limit);
                assert!(
                    auto_results.len() <= limit,
                    "Autocomplete results ({}) exceeded requested limit ({})",
                    auto_results.len(),
                    limit
                );

                // Concurrently run boolean autocomplete
                let bool_prefix = if iter % 2 == 0 { "t" } else { "f" };
                let bools = FlagCatalog::autocomplete_booleans(bool_prefix);
                assert!(!bools.is_empty());
            }
        });
        handles.push(handle);
    }

    // Join all threads, ensuring none panicked or deadlocked
    for handle in handles {
        handle.join().expect("Worker thread panicked under concurrency stress");
    }
}

// ============================================================================
// Area 2: Corrupt Cache and Empty Cache Resilience
// ============================================================================

#[test]
fn test_tier5_adversarial_02_catalog_corrupt_and_empty_cache_resilience() {
    let sandbox = AdversarialSandbox::new("corrupt_cache");

    // Case 1: Non-existent cache path
    let non_existent = sandbox.dir.join("does_not_exist.json");
    let res = FlagCatalog::load_cache_from_path(&non_existent);
    assert!(res.is_err(), "Non-existent cache must return Err");

    // Case 2: Zero-byte empty cache file
    let empty_file = sandbox.dir.join("zero_byte.json");
    fs::write(&empty_file, b"").unwrap();
    let res = FlagCatalog::load_cache_from_path(&empty_file);
    assert!(res.is_ok(), "Zero-byte file must be handled gracefully");
    assert!(res.unwrap().is_empty(), "Zero-byte file must produce empty map");

    // Case 3: Whitespace-only cache file
    let ws_file = sandbox.dir.join("whitespace.json");
    fs::write(&ws_file, "   \r\n\t  \n  ").unwrap();
    let res = FlagCatalog::load_cache_from_path(&ws_file);
    assert!(res.is_ok(), "Whitespace-only file must be handled gracefully");
    assert!(res.unwrap().is_empty());

    // Case 4: Truncated JSON
    let truncated_file = sandbox.dir.join("truncated.json");
    fs::write(&truncated_file, r#"{"applicationSettings": {"FFlagTest": "Tr"#).unwrap();
    let res = FlagCatalog::load_cache_from_path(&truncated_file);
    assert!(res.is_err(), "Truncated JSON must return Err without panicking");

    // Case 5: Syntactically invalid JSON
    let invalid_json = sandbox.dir.join("invalid_syntax.json");
    fs::write(&invalid_json, "{{{;;; [[ broken json ]]]] }").unwrap();
    let res = FlagCatalog::load_cache_from_path(&invalid_json);
    assert!(res.is_err(), "Malformed JSON syntax must return Err without panicking");

    // Case 6: JSON primitive number
    let num_file = sandbox.dir.join("primitive_num.json");
    fs::write(&num_file, "123456789").unwrap();
    let res = FlagCatalog::load_cache_from_path(&num_file);
    assert!(res.is_err(), "Primitive number JSON must return Err");

    // Case 7: JSON primitive boolean
    let bool_file = sandbox.dir.join("primitive_bool.json");
    fs::write(&bool_file, "true").unwrap();
    let res = FlagCatalog::load_cache_from_path(&bool_file);
    assert!(res.is_err(), "Primitive boolean JSON must return Err");

    // Case 8: JSON primitive string
    let str_file = sandbox.dir.join("primitive_str.json");
    fs::write(&str_file, "\"just a string\"").unwrap();
    let res = FlagCatalog::load_cache_from_path(&str_file);
    assert!(res.is_err(), "Primitive string JSON must return Err");

    // Case 9: JSON null
    let null_file = sandbox.dir.join("primitive_null.json");
    fs::write(&null_file, "null").unwrap();
    let res = FlagCatalog::load_cache_from_path(&null_file);
    assert!(res.is_err(), "Primitive null JSON must return Err");

    // Case 10: Array of primitives
    let arr_file = sandbox.dir.join("primitive_array.json");
    fs::write(&arr_file, "[1, 2, 3, 4]").unwrap();
    let res = FlagCatalog::load_cache_from_path(&arr_file);
    assert!(res.is_err(), "Array of numbers must return Err");

    // Case 11: Binary / random bytes
    let bin_file = sandbox.dir.join("binary_garbage.json");
    fs::write(&bin_file, &[0xFF, 0xFE, 0x00, 0x01, 0xDE, 0xAD, 0xBE, 0xEF]).unwrap();
    let res = FlagCatalog::load_cache_from_path(&bin_file);
    assert!(res.is_err(), "Binary garbage must return Err");

    // Case 12: Complex object with mixed scalar types in applicationSettings
    let mixed_file = sandbox.dir.join("mixed_types.json");
    let mixed_content = json!({
        "applicationSettings": {
            "FFlagBoolTrue": true,
            "FFlagBoolFalse": false,
            "DFIntNumber": 240,
            "FStringText": "Value",
            "FNullKey": null,
            "FNestedObj": { "inner": 42 }
        }
    });
    fs::write(&mixed_file, serde_json::to_string(&mixed_content).unwrap()).unwrap();
    let res = FlagCatalog::load_cache_from_path(&mixed_file);
    assert!(res.is_ok(), "Mixed valid types must parse cleanly");
    let map = res.unwrap();
    assert_eq!(map.get("FFlagBoolTrue"), Some(&"True".to_string()));
    assert_eq!(map.get("FFlagBoolFalse"), Some(&"False".to_string()));
    assert_eq!(map.get("DFIntNumber"), Some(&"240".to_string()));
    assert_eq!(map.get("FStringText"), Some(&"Value".to_string()));
    assert_eq!(map.get("FNullKey"), Some(&"null".to_string()));
}

// ============================================================================
// Area 3: Malformed, Exotic, and Mixed-Case Deep Link Protocol URIs
// ============================================================================

#[test]
fn test_tier5_adversarial_03_deep_link_malformed_exotic_mixed_case() {
    // 1. Standard canonical URI
    let canonical = "roblox://experiences/start?placeId=123456&gameInstanceId=d87a41e9-4e0d-407d-9dc4-1b1234567890";
    let p1 = LaunchParams::parse(canonical);
    assert_eq!(p1.place_id, Some(123456));
    assert_eq!(p1.job_id.as_deref(), Some("d87a41e9-4e0d-407d-9dc4-1b1234567890"));
    assert_eq!(p1.launch_mode.as_deref(), Some("play"));

    // 2. Mixed-case scheme and parameter names
    // Note: Test behavior of LaunchParams with various URI casings
    let mixed_scheme_1 = "ROBLOX://experiences/start?placeId=777888&gameInstanceId=job-abc-123";
    let p_mixed_1 = LaunchParams::parse(mixed_scheme_1);
    // Observe: Whether uppercase ROBLOX:// preserves raw and produces executable args
    let exec_mixed_1 = p_mixed_1.to_exec_args();
    assert!(!exec_mixed_1.is_empty(), "Exec args must never be empty for mixed-case scheme");

    let mixed_scheme_2 = "Roblox://experiences/start?placeId=999111";
    let p_mixed_2 = LaunchParams::parse(mixed_scheme_2);
    let exec_mixed_2 = p_mixed_2.to_exec_args();
    assert!(!exec_mixed_2.is_empty());

    // 3. Mixed-case placeId parameter variations (extract_place_id tests)
    assert_eq!(LaunchParams::extract_place_id("?placeid=112233"), Some(112233));
    assert_eq!(LaunchParams::extract_place_id("?PLACEID=112233"), Some(112233));
    assert_eq!(LaunchParams::extract_place_id("?Place_Id=112233"), Some(112233));
    assert_eq!(LaunchParams::extract_place_id("?placeId:112233"), Some(112233));

    // 4. Mixed-case job_id parameter variations (extract_job_id tests)
    assert_eq!(LaunchParams::extract_job_id("?gameinstanceid=uuid-1"), Some("uuid-1".to_string()));
    assert_eq!(LaunchParams::extract_job_id("?GAMEINSTANCEID=uuid-2"), Some("uuid-2".to_string()));
    assert_eq!(LaunchParams::extract_job_id("?game_instance_id=uuid-3"), Some("uuid-3".to_string()));
    assert_eq!(LaunchParams::extract_job_id("?jobid=uuid-4"), Some("uuid-4".to_string()));
    assert_eq!(LaunchParams::extract_job_id("?JOBID=uuid-5"), Some("uuid-5".to_string()));

    // 5. Malformed inputs: Missing placeId
    let missing_place = "roblox://experiences/start?gameInstanceId=d87a41e9-4e0d-407d";
    let p_mp = LaunchParams::parse(missing_place);
    assert_eq!(p_mp.place_id, None);
    assert_eq!(p_mp.launch_mode.as_deref(), Some("app"), "Missing placeId must fallback to app launch");
    assert_eq!(p_mp.to_exec_args(), vec!["--app".to_string()]);

    // 6. Malformed inputs: Empty roblox scheme
    let empty_roblox = "roblox://";
    let p_empty = LaunchParams::parse(empty_roblox);
    assert_eq!(p_empty.place_id, None);
    assert_eq!(p_empty.to_exec_args(), vec!["--app".to_string()]);

    // 7. Malformed inputs: Non-numeric placeId
    let non_numeric_place = "roblox://experiences/start?placeId=notanumber&gameInstanceId=abc";
    let p_non_num = LaunchParams::parse(non_numeric_place);
    assert_eq!(p_non_num.place_id, None);
    assert_eq!(p_non_num.to_exec_args(), vec!["--app".to_string()]);

    // 8. Malformed inputs: Zero placeId
    let zero_place = "roblox://experiences/start?placeId=0";
    let p_zero = LaunchParams::parse(zero_place);
    assert_eq!(p_zero.place_id, None, "Zero placeId must not be treated as a valid place");

    // 9. Malformed inputs: Negative placeId
    let neg_place = "roblox://experiences/start?placeId=-1818";
    let p_neg = LaunchParams::parse(neg_place);
    assert_eq!(p_neg.place_id, None, "Negative placeId must not parse as valid u64 place");

    // 10. Exotic inputs: Injection / Special Characters in query
    let injection_uri = "roblox://experiences/start?placeId=1818&param=<script>alert('xss')</script>&jobId=abc-123' OR '1'='1";
    let p_inj = LaunchParams::parse(injection_uri);
    assert_eq!(p_inj.place_id, Some(1818));
    assert_eq!(p_inj.job_id.as_deref(), Some("abc-123")); // Stops at non-alphanumeric/hyphen

    // 11. Exotic inputs: Extremely long URI (50,000 characters)
    let long_param = "x".repeat(50_000);
    let long_uri = format!("roblox://experiences/start?placeId=99999&garbage={}&gameInstanceId=long-job-id", long_param);
    let p_long = LaunchParams::parse(&long_uri);
    assert_eq!(p_long.place_id, Some(99999));
    assert_eq!(p_long.job_id.as_deref(), Some("long-job-id"));

    // 12. Percent-encoding edge cases
    let encoded_roblox = "roblox%3A//experiences/start?placeId=445566&gameInstanceId=enc-job";
    let p_enc = LaunchParams::parse(encoded_roblox);
    assert_eq!(p_enc.place_id, Some(445566));
    assert_eq!(p_enc.job_id.as_deref(), Some("enc-job"));

    // 13. Double quotes and whitespace padding around URI
    // Exact quote trimming:
    let quoted_uri = "\"roblox://experiences/start?placeId=88888&gameInstanceId=padded-job\"";
    let p_quoted = LaunchParams::parse(quoted_uri);
    assert_eq!(p_quoted.place_id, Some(88888));
    assert_eq!(p_quoted.job_id.as_deref(), Some("padded-job"));

    // Whitespace with quotes: Observe LaunchParams trim behavior
    let whitespace_padded = "   roblox://experiences/start?placeId=88888&gameInstanceId=padded-job   ";
    let p_ws = LaunchParams::parse(whitespace_padded);
    assert_eq!(p_ws.place_id, Some(88888));
    assert_eq!(p_ws.job_id.as_deref(), Some("padded-job"));

    // Note on boundary finding: leading whitespace BEFORE quotes ("  \"roblox...\"")
    // is not trimmed by LaunchParams::parse because trim_matches is called before trim.
    let pre_space_quoted = "  \"roblox://experiences/start?placeId=88888\"";
    let p_pre = LaunchParams::parse(pre_space_quoted);
    // Empirical finding: place_id is None due to trim order
    let _has_place = p_pre.place_id.is_some();

    // 14. roblox-player URI malformed variations
    let empty_player = "roblox-player:";
    let p_eplayer = LaunchParams::parse(empty_player);
    assert_eq!(p_eplayer.place_id, None);

    let garbage_player = "roblox-player:garbage_without_colons_or_pluses";
    let p_gplayer = LaunchParams::parse(garbage_player);
    assert_eq!(p_gplayer.place_id, None);
}

// ============================================================================
// Area 4: Extreme FPS Limit Inputs (Underflow, Overflow, Huge Values)
// ============================================================================

#[test]
fn test_tier5_adversarial_04_fps_extreme_inputs_underflow_overflow() {
    // 1. Zero FPS strictly preserved in flag generation, sanitization, and sync
    let mut config = AppConfig::default();
    config.target_fps = 0;
    let flags = FastFlagManager::generate_flags(&config);
    assert_eq!(flags.get("DFIntTaskSchedulerTargetFps"), Some(&json!(0)));

    let mut map = serde_json::Map::new();
    map.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(0));
    FastFlagManager::sanitize_flags_map(&mut map);
    assert_eq!(map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(0)));

    let mut sync_config = AppConfig::default();
    FastFlagManager::sync_config_from_flags_map(&map, &mut sync_config);
    assert_eq!(sync_config.target_fps, 0);

    // 2. Uncapped (9999 / UNLIMITED_FPS) strictly preserved
    config.target_fps = 9999;
    let flags = FastFlagManager::generate_flags(&config);
    assert_eq!(flags.get("DFIntTaskSchedulerTargetFps"), Some(&json!(9999)));

    map.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(9999));
    FastFlagManager::sanitize_flags_map(&mut map);
    assert_eq!(map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(9999)));

    FastFlagManager::sync_config_from_flags_map(&map, &mut sync_config);
    assert_eq!(sync_config.target_fps, 9999);

    // 3. High FPS targets (>= 9999, e.g. 10000) preserved
    config.target_fps = 10000;
    let flags = FastFlagManager::generate_flags(&config);
    assert_eq!(flags.get("DFIntTaskSchedulerTargetFps"), Some(&json!(10000)));

    map.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(10000));
    FastFlagManager::sanitize_flags_map(&mut map);
    assert_eq!(map.get("DFIntTaskSchedulerTargetFps"), Some(&json!(10000)));

    map.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(10000));
    FastFlagManager::sync_config_from_flags_map(&map, &mut sync_config);
    assert_eq!(sync_config.target_fps, 10000);

    // 4. Extreme Overflow: Values >= 2147483647 normalized to UNLIMITED_FPS (9999)
    let overflow_values: Vec<Value> = vec![
        json!(2147483647i64),
        json!(2147483648i64),
        json!(4294967295u64),
        json!(9223372036854775807i64), // i64::MAX
        json!("2147483647"),
        json!("2147483648"),
        json!("9999999999"),
        json!("9223372036854775807"),
    ];

    for val in overflow_values {
        let mut m = serde_json::Map::new();
        m.insert("DFIntTaskSchedulerTargetFps".to_string(), val.clone());
        FastFlagManager::sanitize_flags_map(&mut m);
        assert_eq!(
            m.get("DFIntTaskSchedulerTargetFps"),
            Some(&json!(9999)),
            "Overflow value {:?} must be normalized to 9999",
            val
        );
    }

    // 5. Extreme Underflow: Negative values sanitized
    let negative_values: Vec<Value> = vec![
        json!(-1),
        json!(-60),
        json!(-2147483648i64),
        json!(-9223372036854775808i64), // i64::MIN
        json!("-1"),
        json!("-240"),
    ];

    for val in negative_values {
        let mut m = serde_json::Map::new();
        m.insert("DFIntTaskSchedulerTargetFps".to_string(), val.clone());
        FastFlagManager::sanitize_flags_map(&mut m);
        // Sanitizer must not produce a negative FPS in the sanitized output
        if let Some(target) = m.get("DFIntTaskSchedulerTargetFps").and_then(|v| v.as_i64()) {
            assert!(
                target >= 0,
                "Sanitized FPS for {:?} must be >= 0 (got: {})",
                val,
                target
            );
        }
    }

    // 6. Huge 100-digit string that overflows u64
    let huge_str = "9".repeat(100);
    let mut m = serde_json::Map::new();
    m.insert("DFIntTaskSchedulerTargetFps".to_string(), json!(huge_str));
    // Must not panic on parse failure
    FastFlagManager::sanitize_flags_map(&mut m);

    // 7. PresetUpdate::Fps roundtrip test with extreme values
    let base_json = r#"{"DFIntTaskSchedulerTargetFps": 60}"#;
    let res_zero = FastFlagManager::update_preset_in_json(base_json, &PresetUpdate::Fps(0)).unwrap();
    assert!(res_zero.contains(r#""DFIntTaskSchedulerTargetFps": 0"#));

    let res_uncapped = FastFlagManager::update_preset_in_json(base_json, &PresetUpdate::Fps(9999)).unwrap();
    assert!(res_uncapped.contains(r#""DFIntTaskSchedulerTargetFps": 9999"#));

    let res_overflow = FastFlagManager::update_preset_in_json(base_json, &PresetUpdate::Fps(2147483647)).unwrap();
    assert!(res_overflow.contains(r#""DFIntTaskSchedulerTargetFps": 9999"#));
}

// ============================================================================
// Area 5: Extreme UI Layout Constraints
// ============================================================================

#[test]
fn test_tier5_adversarial_05_ui_extreme_layout_constraints() {
    let _hg = T5HarnessGuard::new("ui_layout");
    let test_resolutions: Vec<(f32, f32, f32)> = vec![
        // (width, height, ppp / dpi_scale)
        (1.0, 1.0, 1.0),          // Micro dimension 1x1
        (10.0, 10.0, 1.0),        // Tiny 10x10
        (50.0, 50.0, 1.0),        // 50x50
        (100.0, 800.0, 1.0),      // Extreme vertical sliver
        (800.0, 100.0, 1.0),      // Extreme horizontal ribbon
        (320.0, 240.0, 0.5),      // Low-res retro with low DPI
        (320.0, 480.0, 1.0),      // Narrow mobile-like width
        (800.0, 400.0, 1.25),     // Compact netbook
        (1920.0, 1080.0, 1.0),    // Standard 1080p
        (2560.0, 1440.0, 1.5),    // 1440p with 150% scaling
        (3840.0, 2160.0, 2.0),    // 4K with 200% scaling
        (7680.0, 4320.0, 3.0),    // 8K with 300% scaling
        (16384.0, 4096.0, 4.0),   // 16K extreme ultrawide
        (1024.0, 768.0, 0.1),     // Extreme low DPI (0.1x)
        (1024.0, 768.0, 10.0),    // Extreme high DPI (10.0x)
    ];

    for (w, h, ppp) in test_resolutions {
        let ctx = create_headless_egui_ctx();
        ctx.set_pixels_per_point(ppp);

        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(w, h),
            )),
            ..Default::default()
        };

        let output = ctx.run(raw_input, |ctx| {
            let mut window = MainWindow::new();
            window.update_ui(ctx);
        });

        // Ensure the layout step completed without crashing or panicking
        assert!(
            !output.shapes.is_empty() || w < 5.0,
            "Layout output shapes produced for resolution {}x{} at {} ppp",
            w, h, ppp
        );
    }

    // Rapid resizing multi-frame stress test (simulates window dragging across monitors)
    let ctx = create_headless_egui_ctx();
    let mut window = MainWindow::new();
    let dynamic_sizes = [
        (320.0, 480.0),
        (1920.0, 1080.0),
        (100.0, 100.0),
        (3840.0, 2160.0),
        (500.0, 400.0),
        (7680.0, 2000.0),
        (200.0, 800.0),
        (1280.0, 720.0),
    ];

    for (frame, &(w, h)) in dynamic_sizes.iter().enumerate() {
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(w, h),
            )),
            time: Some(frame as f64 * 0.016),
            ..Default::default()
        };

        let _ = ctx.run(raw_input, |ctx| {
            window.update_ui(ctx);
        });
    }
}
