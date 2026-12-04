//! Milestone M5 Process Safety & Multi-Arch Verification Empirical Challenge Harness
//!
//! Empirical adversarial test suite targeting:
//! 1. TEST_SAFETY_GUARD interception against real host PIDs (specifically PID 16232).
//! 2. TEST_SAFETY_GUARD simulation isolation: verifying mock draining never touches the Win32 OS process.
//! 3. Live child process preservation under adversarial termination requests.
//! 4. System PID and boundary immunity (PID 0, 4, u32::MAX).
//! 5. `kill_roblox_processes()` safety isolation when guard is enabled.
//! 6. `clean_orphan_roblox_zombies()` headless scan safety under active guard.
//! 7. Multi-threaded concurrency stress on test safety guard and mock PID state.
//! 8. Architectural alignment and handle pointer width invariants across architectures.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::HANDLE;

use oxidestrap::launcher::gpu_driver::set_gpu_driver_test_mode;
use oxidestrap::launcher::process::{
    acquire_process_test_lock, clean_orphan_roblox_zombies, find_roblox_crash_handler_pids,
    find_roblox_pids, kill_roblox_processes, set_mock_roblox_pids,
    set_test_safety_guard, terminate_process_by_pid, SafeHandle,
};

static M5_PROC_ENV_LOCK: Mutex<()> = Mutex::new(());

fn spawn_benign_child() -> Child {
    Command::new("powershell")
        .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 60"])
        .spawn()
        .expect("Failed to spawn benign child process")
}

struct ProcessGuard {
    root: PathBuf,
    prev_vars: Vec<(&'static str, Option<OsString>)>,
    _env_lock: MutexGuard<'static, ()>,
    _lock: MutexGuard<'static, ()>,
}

impl ProcessGuard {
    fn new() -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let _lock = acquire_process_test_lock();
        set_mock_roblox_pids(None);
        oxidestrap::launcher::process::set_test_safety_guard(true);
        set_gpu_driver_test_mode(true);

        let _env_lock = M5_PROC_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let pid_sb = std::env::temp_dir().join(format!("oxidestrap_test_sandbox_{}", std::process::id()));
        let _ = fs::remove_dir_all(&pid_sb);

        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "oxidestrap_m5_proc_sb_{}_{}",
            std::process::id(),
            seq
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
            _lock,
        }
    }
}

impl Drop for ProcessGuard {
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

fn cleanup_child(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn test_m5_challenge_01_guard_blocks_termination_of_real_pid() {
    let _pg = ProcessGuard::new();

    let host_pid = 16232;

    // Unauthorized attempt to terminate host PID 16232 must be rejected
    let res = terminate_process_by_pid(host_pid, 0);
    assert!(!res, "terminate_process_by_pid must return false when guard is active and PID is unauthorized");

}

#[test]
fn test_m5_challenge_02_mock_simulation_never_calls_win32_terminate_on_real_pid() {
    let _pg = ProcessGuard::new();
    // Explicitly inject host PID 16232 as a mock PID
    set_mock_roblox_pids(Some(vec![16232, 999123]));

    assert_eq!(find_roblox_pids(), vec![16232, 999123]);

    // Simulated termination removes it from the mock vector and returns true
    let res = terminate_process_by_pid(16232, 0);
    assert!(res, "Simulated termination of mock PID must return true");

    // Second call must fail because it was drained from the mock list
    let res2 = terminate_process_by_pid(16232, 0);
    assert!(!res2, "Second call on drained mock PID must return false");

    // Remaining mock PID is 999123
    assert_eq!(find_roblox_pids(), vec![999123]);

}

#[test]
fn test_m5_challenge_03_live_external_child_survives_adversarial_termination() {
    let _pg = ProcessGuard::new();
    set_mock_roblox_pids(None);

    let mut child = spawn_benign_child();
    let real_child_pid = child.id();
    thread::sleep(Duration::from_millis(100));
    assert!(child.try_wait().unwrap().is_none(), "Child process must be actively running");

    // Adversarial termination attempt
    let attempt1 = terminate_process_by_pid(real_child_pid, 9);
    assert!(!attempt1, "Guarded termination must return false");
    assert!(child.try_wait().unwrap().is_none(), "Live child must remain running");

    // Adversarial termination attempt with non-empty mock list
    set_mock_roblox_pids(Some(vec![55511, 55522]));
    let attempt2 = terminate_process_by_pid(real_child_pid, 9);
    assert!(!attempt2, "Guarded termination must return false for non-mocked PID");
    assert!(child.try_wait().unwrap().is_none(), "Live child must still remain running");

    cleanup_child(child);
}

#[test]
fn test_m5_challenge_04_system_and_boundary_pid_immunity() {
    let _pg = ProcessGuard::new();

    // Even if maliciously injected into mock list, system PIDs 0 and 4 must return false
    set_mock_roblox_pids(Some(vec![0, 4, 12345]));
    assert!(!terminate_process_by_pid(0, 0), "PID 0 must return false");
    assert!(!terminate_process_by_pid(4, 0), "PID 4 must return false");

    // Authorized non-system PID succeeds
    assert!(terminate_process_by_pid(12345, 0), "PID 12345 must succeed");

    // Boundary PID
    assert!(!terminate_process_by_pid(u32::MAX, 0), "u32::MAX must return false");
}

#[test]
fn test_m5_challenge_05_kill_roblox_processes_isolation() {
    let _pg = ProcessGuard::new();
    set_mock_roblox_pids(Some(vec![44001, 44002, 44003]));

    let killed = kill_roblox_processes();
    assert_eq!(killed, 3, "kill_roblox_processes should terminate all 3 mock PIDs");

    // Confirm mock PIDs are drained
    assert!(find_roblox_pids().is_empty());
    assert!(find_roblox_crash_handler_pids().is_empty());
}

#[test]
fn test_m5_challenge_06_clean_orphan_zombies_isolation() {
    let _pg = ProcessGuard::new();
    set_mock_roblox_pids(Some(vec![33001, 33002]));

    // clean_orphan_roblox_zombies runs safely without panicking or affecting OS
    let _ = clean_orphan_roblox_zombies();
}

#[test]
fn test_m5_challenge_07_concurrency_stress_guard_safety() {
    let _pg = ProcessGuard::new();

    let stop = Arc::new(AtomicBool::new(false));
    let counter = Arc::new(AtomicUsize::new(0));
    let mut threads = Vec::new();

    for tid in 0..8 {
        let stop_clone = Arc::clone(&stop);
        let counter_clone = Arc::clone(&counter);
        threads.push(thread::spawn(move || {
            let mut iter = 0;
            while !stop_clone.load(Ordering::Relaxed) && iter < 150 {
                iter += 1;
                match tid % 3 {
                    0 => {
                        let _ = find_roblox_pids();
                        let _ = find_roblox_crash_handler_pids();
                    }
                    1 => {
                        let mock_pid = 77000 + (iter % 10) as u32;
                        let _ = terminate_process_by_pid(mock_pid, 0);
                    }
                    _ => {
                        let mock = if iter % 2 == 0 {
                            Some(vec![77001, 77002, 77003])
                        } else {
                            None
                        };
                        set_mock_roblox_pids(mock);
                    }
                }
                counter_clone.fetch_add(1, Ordering::Relaxed);
                thread::yield_now();
            }
        }));
    }

    thread::sleep(Duration::from_millis(1000));
    stop.store(true, Ordering::SeqCst);

    for t in threads {
        t.join().expect("Concurrent safety stress thread failed");
    }

    assert!(counter.load(Ordering::SeqCst) > 50);
}

#[test]
fn test_m5_challenge_08_multi_arch_memory_layout_and_handle_invariants() {
    // 1. SafeHandle pointer width invariant
    assert_eq!(
        std::mem::size_of::<SafeHandle>(),
        std::mem::size_of::<HANDLE>(),
        "SafeHandle size must exactly match Win32 HANDLE size on this architecture"
    );

    // 2. SafeHandle pointer alignment invariant
    assert_eq!(
        std::mem::align_of::<SafeHandle>(),
        std::mem::align_of::<HANDLE>(),
        "SafeHandle alignment must match Win32 HANDLE alignment"
    );

    // 3. Pointer size sanity
    let ptr_size = std::mem::size_of::<usize>();
    assert!(
        ptr_size == 4 || ptr_size == 8,
        "Target architecture pointer size must be 4 bytes (i686) or 8 bytes (x86_64/aarch64)"
    );

    // 4. Invariant: pid type is always u32
    assert_eq!(std::mem::size_of::<u32>(), 4);
}
