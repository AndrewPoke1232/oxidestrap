//! OxideStrap Milestone M1 Safety Guard Empirical Challenge Harness
//!
//! Empirical adversarial stress test harness targeting:
//! 1. Unauthorized PID termination under TEST_SAFETY_GUARD=true (asserting false, no Win32 TerminateProcess).
//! 2. Live process protection proof (real OS processes spawned and proven alive after attempted kill).
//! 3. Test runner self-protection (current PID cannot be killed).
//! 4. System PID immunity (PID 0, PID 4, u32::MAX).
//! 5. Concurrency stress: multi-threaded concurrent calls to `kill_roblox_processes` and `clean_orphan_roblox_zombies`.
//! 6. Mock PID lifecycle: drain, deduplication, double-kill prevention.
//! 7. Canary negative control: verification that guard active blocks TerminateProcess while inactive executes it.

use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use oxidestrap::launcher::process::{
    acquire_process_test_lock, clean_orphan_roblox_zombies, find_roblox_crash_handler_pids,
    find_roblox_pids, kill_roblox_processes, set_mock_roblox_pids,
    set_test_safety_guard, terminate_process_by_pid,
};

/// Helper to spawn a long-running, harmless Windows child process (powershell sleep)
fn spawn_benign_child() -> Child {
    Command::new("powershell")
        .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 60"])
        .spawn()
        .expect("Failed to spawn benign child process for safety test")
}

/// Helper to safely kill a child process handle
fn cleanup_child(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn test_m1_safety_01_unauthorized_live_process_is_never_killed() {
    let _lock = acquire_process_test_lock();
    set_test_safety_guard(true);
    set_mock_roblox_pids(None);

    let mut child = spawn_benign_child();
    let real_pid = child.id();
    assert!(real_pid > 0);

    // Give process 100ms to spin up
    thread::sleep(Duration::from_millis(100));
    assert!(
        child.try_wait().unwrap().is_none(),
        "Child process should be actively running before test"
    );

    // Attempt 1: Mock is None, Guard is TRUE
    let res = terminate_process_by_pid(real_pid, 1);
    assert!(
        !res,
        "terminate_process_by_pid must return false for unauthorized real PID when mock is None"
    );
    assert!(
        child.try_wait().unwrap().is_none(),
        "Real child process MUST STILL BE RUNNING after unauthorized termination attempt"
    );

    // Attempt 2: Mock is populated with other PIDs, but NOT the real_pid
    set_mock_roblox_pids(Some(vec![991122, 991133]));
    let res2 = terminate_process_by_pid(real_pid, 1);
    assert!(
        !res2,
        "terminate_process_by_pid must return false when real_pid is not in mock list"
    );
    assert!(
        child.try_wait().unwrap().is_none(),
        "Real child process MUST STILL BE RUNNING when not authorized in mock list"
    );

    cleanup_child(child);
    set_test_safety_guard(false);
    set_mock_roblox_pids(None);
}

#[test]
fn test_m1_safety_02_current_process_and_system_pids_immune() {
    let _lock = acquire_process_test_lock();
    set_test_safety_guard(true);

    let current_pid = std::process::id();

    // 1. Current process PID unauthorized
    set_mock_roblox_pids(Some(vec![888001, 888002]));
    let current_res = terminate_process_by_pid(current_pid, 99);
    assert!(!current_res, "Current process must not be terminated");

    // 2. System Idle (0) and System (4) immunity even if someone maliciously mocks them
    set_mock_roblox_pids(Some(vec![0, 4, 888003]));
    assert!(!terminate_process_by_pid(0, 0), "PID 0 must always return false");
    assert!(!terminate_process_by_pid(4, 0), "PID 4 must always return false");

    // 3. Mock PID 888003 should succeed
    assert!(
        terminate_process_by_pid(888003, 0),
        "Authorized mock PID 888003 must succeed"
    );

    // 4. Extreme values
    assert!(
        !terminate_process_by_pid(u32::MAX, 0),
        "u32::MAX unauthorized PID must return false"
    );

    set_test_safety_guard(false);
    set_mock_roblox_pids(None);
}

#[test]
fn test_m1_safety_03_mock_pid_drain_and_double_kill_prevention() {
    let _lock = acquire_process_test_lock();
    set_test_safety_guard(true);
    set_mock_roblox_pids(Some(vec![7001, 7002, 7003]));

    assert_eq!(find_roblox_pids(), vec![7001, 7002, 7003]);

    // First kill of 7001 succeeds
    assert!(terminate_process_by_pid(7001, 0));
    assert_eq!(find_roblox_pids(), vec![7002, 7003]);

    // Second kill of 7001 must FAIL (already drained)
    assert!(
        !terminate_process_by_pid(7001, 0),
        "Subsequent kill attempt on drained mock PID must return false"
    );

    // Kill remaining
    assert!(terminate_process_by_pid(7002, 0));
    assert!(terminate_process_by_pid(7003, 0));
    assert!(find_roblox_pids().is_empty());

    // Subsequent kills on 7002 and 7003 must fail
    assert!(!terminate_process_by_pid(7002, 0));
    assert!(!terminate_process_by_pid(7003, 0));

    set_test_safety_guard(false);
    set_mock_roblox_pids(None);
}

#[test]
fn test_m1_safety_04_kill_roblox_processes_preserves_external_live_processes() {
    let _lock = acquire_process_test_lock();
    set_test_safety_guard(true);

    let mut child1 = spawn_benign_child();
    let mut child2 = spawn_benign_child();

    thread::sleep(Duration::from_millis(100));
    assert!(child1.try_wait().unwrap().is_none());
    assert!(child2.try_wait().unwrap().is_none());

    // Set mock PIDs
    set_mock_roblox_pids(Some(vec![6001, 6002]));

    // Execute kill_roblox_processes
    let killed = kill_roblox_processes();
    println!("kill_roblox_processes killed {} mock processes", killed);
    assert_eq!(killed, 2, "Should report terminating the 2 mock PIDs");

    // Live external child processes MUST remain alive and untouched
    assert!(
        child1.try_wait().unwrap().is_none(),
        "child1 must remain untouched during kill_roblox_processes"
    );
    assert!(
        child2.try_wait().unwrap().is_none(),
        "child2 must remain untouched during kill_roblox_processes"
    );

    cleanup_child(child1);
    cleanup_child(child2);
    set_test_safety_guard(false);
    set_mock_roblox_pids(None);
}

#[test]
fn test_m1_safety_05_clean_orphan_zombies_preserves_external_live_processes() {
    let _lock = acquire_process_test_lock();
    set_test_safety_guard(true);
    set_mock_roblox_pids(None);

    let mut child = spawn_benign_child();
    thread::sleep(Duration::from_millis(100));
    assert!(child.try_wait().unwrap().is_none());

    let cleaned = clean_orphan_roblox_zombies();
    println!("clean_orphan_roblox_zombies cleaned {} processes", cleaned);

    assert!(
        child.try_wait().unwrap().is_none(),
        "Live process must not be touched by clean_orphan_roblox_zombies"
    );

    cleanup_child(child);
    set_test_safety_guard(false);
    set_mock_roblox_pids(None);
}

#[test]
fn test_m1_safety_06_high_concurrency_stress_test() {
    let _lock = acquire_process_test_lock();
    set_test_safety_guard(true);

    let stop_signal = Arc::new(AtomicBool::new(false));
    let total_operations = Arc::new(AtomicUsize::new(0));
    let worker_count = 16;
    let mut handles = Vec::with_capacity(worker_count);

    // Start 16 concurrent threads stressing different APIs simultaneously
    for thread_id in 0..worker_count {
        let stop = Arc::clone(&stop_signal);
        let ops = Arc::clone(&total_operations);

        let handle = thread::spawn(move || {
            let mut iter = 0;
            while !stop.load(Ordering::Relaxed) && iter < 100 {
                iter += 1;
                match thread_id % 4 {
                    0 => {
                        // Thread group 0: invoke kill_roblox_processes
                        let _ = kill_roblox_processes();
                        ops.fetch_add(1, Ordering::Relaxed);
                    }
                    1 => {
                        // Thread group 1: invoke clean_orphan_roblox_zombies
                        let _ = clean_orphan_roblox_zombies();
                        ops.fetch_add(1, Ordering::Relaxed);
                    }
                    2 => {
                        // Thread group 2: mutate mock PIDs dynamically
                        let mock = if iter % 2 == 0 {
                            Some(vec![1000 + thread_id as u32, 2000 + thread_id as u32])
                        } else {
                            None
                        };
                        set_mock_roblox_pids(mock);
                        ops.fetch_add(1, Ordering::Relaxed);
                    }
                    _ => {
                        // Thread group 3: attempt termination on unauthorized & mock PIDs
                        let pid = 5000 + (iter % 10) as u32;
                        let _ = terminate_process_by_pid(pid, 0);
                        let _ = find_roblox_pids();
                        let _ = find_roblox_crash_handler_pids();
                        ops.fetch_add(1, Ordering::Relaxed);
                    }
                }
                thread::yield_now();
            }
        });
        handles.push(handle);
    }

    // Let the threads hammer concurrently
    thread::sleep(Duration::from_millis(1500));
    stop_signal.store(true, Ordering::SeqCst);

    for (idx, handle) in handles.into_iter().enumerate() {
        handle
            .join()
            .unwrap_or_else(|e| panic!("Thread {} panicked during concurrency stress: {:?}", idx, e));
    }

    let completed_ops = total_operations.load(Ordering::SeqCst);
    println!(
        "High-concurrency stress test completed {} operations across 16 threads without deadlocks or panics.",
        completed_ops
    );
    assert!(
        completed_ops > 100,
        "Expected substantial operation count during stress"
    );

    set_test_safety_guard(false);
    set_mock_roblox_pids(None);
}

#[test]
fn test_m1_safety_07_canary_negative_control_verifies_guard_blocks_real_kill() {
    let _lock = acquire_process_test_lock();

    // 1. GUARD ACTIVE: canary is protected and returns false
    set_test_safety_guard(true);
    set_mock_roblox_pids(None);

    let mut canary = spawn_benign_child();
    let canary_pid = canary.id();
    thread::sleep(Duration::from_millis(100));
    assert!(canary.try_wait().unwrap().is_none());

    let guarded_attempt = terminate_process_by_pid(canary_pid, 0);
    assert!(
        !guarded_attempt,
        "Guard active must reject killing unauthorized canary PID"
    );
    assert!(
        canary.try_wait().unwrap().is_none(),
        "Canary process MUST still be alive while guard is active"
    );

    // 2. GUARD DEACTIVATED: terminate_process_by_pid actually invokes Win32 TerminateProcess
    set_test_safety_guard(false);

    let unguarded_attempt = terminate_process_by_pid(canary_pid, 0);
    assert!(
        unguarded_attempt,
        "When guard is inactive, terminate_process_by_pid must execute Win32 TerminateProcess and return true"
    );

    // Verify the canary is now dead
    let mut dead = false;
    for _ in 0..20 {
        if let Ok(Some(_)) = canary.try_wait() {
            dead = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        dead,
        "Canary process must be terminated when guard is inactive"
    );
}
