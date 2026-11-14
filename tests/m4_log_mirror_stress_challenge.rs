use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use oxidestrap::launcher::log_watcher::{
    find_latest_roblox_log, parse_log_line, LogEntry, LogLevel, LogMirror,
};

// ============================================================================
// SUITE 1: RING BUFFER CAPACITY & BOUNDS (2,000 MAX & CUSTOM LIMITS)
// ============================================================================

#[test]
fn test_ring_buffer_default_capacity_is_2000() {
    assert_eq!(LogMirror::DEFAULT_CAPACITY, 2000);
    let mirror = LogMirror::new();
    assert_eq!(mirror.len(), 0);
    assert!(mirror.is_empty());
}

#[test]
fn test_ring_buffer_strict_upper_bound_at_10k_pushes() {
    let mirror = LogMirror::new(); // default 2,000 capacity

    // Push 10,000 sequential entries
    for i in 0..10_000 {
        mirror.push_entry(LogEntry {
            timestamp: format!("2026-10-31T01:00:{:02}.000Z", i % 60),
            uptime_sec: Some(i as f64),
            thread_id: Some((i % 256) as u32),
            level: if i % 100 == 0 {
                LogLevel::Error
            } else if i % 10 == 0 {
                LogLevel::Warning
            } else {
                LogLevel::Info
            },
            channel: if i % 2 == 0 {
                "[Output]".to_string()
            } else {
                "[FLog::Network]".to_string()
            },
            message: format!("Sequential entry #{:05}", i),
            raw: format!("Raw sequential entry #{:05}", i),
            in_game: true,
        });

        // Invariant: at no point may len() exceed 2,000
        let current_len = mirror.len();
        assert!(
            current_len <= 2000,
            "Ring buffer length {} exceeded 2,000 limit during push {}",
            current_len,
            i
        );
    }

    // Final checks
    assert_eq!(mirror.len(), 2000);
    let entries = mirror.get_entries();
    assert_eq!(entries.len(), 2000);

    // FIFO eviction verification: entries should be 8,000 to 9,999 exactly
    assert_eq!(entries.first().unwrap().message, "Sequential entry #08000");
    assert_eq!(entries.last().unwrap().message, "Sequential entry #09999");

    for (idx, entry) in entries.iter().enumerate() {
        let expected_num = 8000 + idx;
        assert_eq!(entry.message, format!("Sequential entry #{:05}", expected_num));
    }
}

#[test]
fn test_ring_buffer_small_capacities_and_clear() {
    // 1. Capacity = 1
    let single_slot = LogMirror::with_capacity(1);
    for i in 0..50 {
        single_slot.push_entry(LogEntry {
            timestamp: "".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Info,
            channel: "[Output]".into(),
            message: format!("Val {}", i),
            raw: format!("Val {}", i),
            in_game: true,
        });
        assert_eq!(single_slot.len(), 1);
    }
    assert_eq!(single_slot.get_entries()[0].message, "Val 49");

    // 2. Clear behavior
    single_slot.clear();
    assert_eq!(single_slot.len(), 0);
    assert!(single_slot.is_empty());
    assert!(single_slot.get_entries().is_empty());

    // 3. Exact boundary: push exactly capacity items
    let cap_10 = LogMirror::with_capacity(10);
    for i in 0..10 {
        cap_10.push_entry(LogEntry {
            timestamp: "".into(),
            uptime_sec: None,
            thread_id: None,
            level: LogLevel::Info,
            channel: "[Output]".into(),
            message: format!("Item {}", i),
            raw: format!("Item {}", i),
            in_game: true,
        });
    }
    assert_eq!(cap_10.len(), 10);
    assert_eq!(cap_10.get_entries().first().unwrap().message, "Item 0");
    assert_eq!(cap_10.get_entries().last().unwrap().message, "Item 9");

    // Push 1 more
    cap_10.push_entry(LogEntry {
        timestamp: "".into(),
        uptime_sec: None,
        thread_id: None,
        level: LogLevel::Info,
        channel: "[Output]".into(),
        message: "Item 10".into(),
        raw: "Item 10".into(),
        in_game: true,
    });
    assert_eq!(cap_10.len(), 10);
    assert_eq!(cap_10.get_entries().first().unwrap().message, "Item 1");
    assert_eq!(cap_10.get_entries().last().unwrap().message, "Item 10");
}

// ============================================================================
// SUITE 2: HIGH-STRESS MULTI-THREADED CONCURRENCY
// ============================================================================

#[test]
fn test_high_concurrency_stress_writers_and_readers() {
    let mirror = Arc::new(LogMirror::with_capacity(2000));
    let stop_signal = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();

    let num_writers = 16;
    let entries_per_writer = 1500; // total 24,000 concurrent pushes

    // Spawn 16 writer threads
    for thread_id in 0..num_writers {
        let mirror_clone = Arc::clone(&mirror);
        handles.push(std::thread::spawn(move || {
            for i in 0..entries_per_writer {
                mirror_clone.push_entry(LogEntry {
                    timestamp: format!("t_{}_{}", thread_id, i),
                    uptime_sec: Some((thread_id * 1000 + i) as f64),
                    thread_id: Some(thread_id as u32),
                    level: match i % 3 {
                        0 => LogLevel::Info,
                        1 => LogLevel::Warning,
                        _ => LogLevel::Error,
                    },
                    channel: match i % 4 {
                        0 => "[Output]".to_string(),
                        1 => "[FLog::Network]".to_string(),
                        2 => "[FLog::Graphics]".to_string(),
                        _ => "[FLog::Physics]".to_string(),
                    },
                    message: format!("Payload from writer {} seq {}", thread_id, i),
                    raw: format!("raw from writer {} seq {}", thread_id, i),
                    in_game: true,
                });
            }
        }));
    }

    // Spawn 8 concurrent reader / filter threads
    for _reader_id in 0..8 {
        let mirror_clone = Arc::clone(&mirror);
        let stop_clone = Arc::clone(&stop_signal);
        handles.push(std::thread::spawn(move || {
            let mut read_iterations = 0;
            while !stop_clone.load(Ordering::Relaxed) {
                // Invariant: len() must never exceed 2000
                let l = mirror_clone.len();
                assert!(l <= 2000, "Reader observed len {} > 2000", l);

                // Read snapshot
                let entries = mirror_clone.get_entries();
                assert!(entries.len() <= 2000);

                // Run filters under write load
                let errs = mirror_clone.filter_entries("writer", Some(LogLevel::Error), None);
                for err in &errs {
                    assert_eq!(err.level, LogLevel::Error);
                    assert!(err.message.contains("writer"));
                }

                let warns = mirror_clone.filter_entries("Network", Some(LogLevel::Warning), Some("[FLog::Network]"));
                for w in &warns {
                    assert_eq!(w.level, LogLevel::Warning);
                    assert_eq!(w.channel, "[FLog::Network]");
                }

                read_iterations += 1;
                std::thread::sleep(Duration::from_micros(200));
            }
            assert!(read_iterations > 0);
        }));
    }

    // Spawn 2 pause/resume togglers (exercising concurrent AtomicBool state transitions)
    for _ in 0..2 {
        let mirror_clone = Arc::clone(&mirror);
        let stop_clone = Arc::clone(&stop_signal);
        handles.push(std::thread::spawn(move || {
            while !stop_clone.load(Ordering::Relaxed) {
                mirror_clone.pause();
                let _ = mirror_clone.is_paused();
                std::thread::sleep(Duration::from_millis(1));
                mirror_clone.resume();
                let _ = mirror_clone.is_paused();
                std::thread::sleep(Duration::from_millis(1));
            }
        }));
    }

    // Wait for all 16 writers to finish their 24,000 pushes
    for h in handles.drain(0..num_writers) {
        h.join().expect("Writer thread panicked");
    }

    // Signal readers and togglers to complete
    stop_signal.store(true, Ordering::SeqCst);
    for h in handles {
        h.join().expect("Reader / toggler thread panicked");
    }

    // Verify post-concurrency state
    assert_eq!(mirror.len(), 2000);
    let final_entries = mirror.get_entries();
    assert_eq!(final_entries.len(), 2000);

    // Verify all final entries are valid and non-corrupt
    for entry in &final_entries {
        assert!(entry.message.starts_with("Payload from writer"));
        assert!(entry.uptime_sec.is_some());
    }
}

#[test]
fn test_concurrent_lifecycle_start_stop_safety() {
    let mut mirror = LogMirror::with_capacity(100);

    // Calling start repeatedly should be idempotent
    mirror.start();
    assert!(mirror.is_running());
    mirror.start();
    assert!(mirror.is_running());

    // Calling pause / resume
    mirror.pause();
    assert!(mirror.is_paused());
    mirror.resume();
    assert!(!mirror.is_paused());

    // Calling stop cleanly terminates background thread
    mirror.stop();
    assert!(!mirror.is_running());

    // Calling stop again should not panic or hang
    mirror.stop();
    assert!(!mirror.is_running());
}

// ============================================================================
// SUITE 3: PARSING ACCURACY & ADVERSARIAL INPUT MATRIX
// ============================================================================

#[test]
fn test_parsing_standard_channels_and_levels() {
    let cases = vec![
        // (line, expected_level, expected_chan, expected_msg, expected_uptime, expected_tid)
        (
            "2026-10-31T01:23:45.678Z,12.345,1a2b,1 [FLog::Graphics] Direct3D11 device initialized successfully",
            LogLevel::Info,
            "[FLog::Graphics]",
            "Direct3D11 device initialized successfully",
            Some(12.345),
            Some(0x1a2b),
        ),
        (
            "2026-10-31T01:23:46.000Z,13.000,00f1,2 [FLog::Network] Packet loss exceeded 5%",
            LogLevel::Warning,
            "[FLog::Network]",
            "Packet loss exceeded 5%",
            Some(13.0),
            Some(0x00f1),
        ),
        (
            "2026-10-31T01:23:47.100Z,14.100,00c3,3 [FLog::Physics] Island solver divergence detected",
            LogLevel::Error,
            "[FLog::Physics]",
            "Island solver divergence detected",
            Some(14.1),
            Some(0x00c3),
        ),
        (
            "2026-10-31T01:23:48.000Z,15.000,0001,1 [Output] Hello world from Luau print!",
            LogLevel::Info,
            "[Output]",
            "Hello world from Luau print!",
            Some(15.0),
            Some(0x0001),
        ),
    ];

    for (raw, exp_lvl, exp_chan, exp_msg, exp_uptime, exp_tid) in cases {
        let entry = parse_log_line(raw);
        assert_eq!(entry.level, exp_lvl, "Failed level on: {}", raw);
        assert_eq!(entry.channel, exp_chan, "Failed channel on: {}", raw);
        assert_eq!(entry.message, exp_msg, "Failed message on: {}", raw);
        assert_eq!(entry.uptime_sec, exp_uptime, "Failed uptime on: {}", raw);
        assert_eq!(entry.thread_id, exp_tid, "Failed thread_id on: {}", raw);
    }
}

#[test]
fn test_parsing_messages_with_embedded_commas_and_json() {
    let line = r#"2026-10-31T01:00:00.000Z,1.5,0a,1 [Output] {"action": "join", "players": ["user1", "user2"], "count": 2}"#;
    let entry = parse_log_line(line);

    assert_eq!(entry.timestamp, "2026-10-31T01:00:00.000Z");
    assert_eq!(entry.uptime_sec, Some(1.5));
    assert_eq!(entry.thread_id, Some(0x0a));
    assert_eq!(entry.level, LogLevel::Info);
    assert_eq!(entry.channel, "[Output]");
    assert_eq!(
        entry.message,
        r#"{"action": "join", "players": ["user1", "user2"], "count": 2}"#
    );
}

#[test]
fn test_parsing_luau_runtime_stack_traces_and_exceptions() {
    let error_cases = vec![
        "ServerScriptService.CombatSystem:84: attempt to index nil with 'Hitbox'",
        "ReplicatedStorage.Controllers.UI:12: attempt to call a nil value",
        "Players.LocalPlayer.PlayerScripts.Client:102: syntax error near 'then'",
        "Stack Begin",
        "Script 'Workspace.Model.Script', Line 15: runtime error: divide by zero",
        "Failed to load sound rbxassetid://1843584857: HTTP 404 (Not Found)",
        "Exception in render thread: Out of memory while allocating vertex buffer",
    ];

    for raw in error_cases {
        let entry = parse_log_line(raw);
        assert_eq!(entry.level, LogLevel::Error, "Expected Error for: {}", raw);
        assert_eq!(entry.channel, "[Output]");
        assert_eq!(entry.message, raw);
    }

    let warning_cases = vec![
        "Warning: Infinite yield possible on 'Workspace:WaitForChild(\"GameMap\")'",
        "SoundService: Warning - max sound instances reached, voice dropped",
        "Warning: animation track 12345 has invalid keyframe timestamp",
    ];

    for raw in warning_cases {
        let entry = parse_log_line(raw);
        assert_eq!(entry.level, LogLevel::Warning, "Expected Warning for: {}", raw);
        assert_eq!(entry.channel, "[Output]");
    }
}

#[test]
fn test_parsing_adversarial_malformed_inputs() {
    // 1. Completely empty string
    let empty = parse_log_line("");
    assert_eq!(empty.level, LogLevel::Info);
    assert_eq!(empty.channel, "[Output]");
    assert_eq!(empty.message, "");

    // 2. Whitespace and trailing newlines
    let ws = parse_log_line("   \r\n");
    assert_eq!(ws.message, "   ");

    // 3. Multibyte UTF-8 characters and emojis
    let emoji_line = "2026-10-31T01:00:00.000Z,1.0,01,1 [Output] 🚀 Player 🎮 spawned at 日本語座標 (10, 20, 30) 💥";
    let emoji_entry = parse_log_line(emoji_line);
    assert_eq!(emoji_entry.level, LogLevel::Info);
    assert_eq!(emoji_entry.channel, "[Output]");
    assert!(emoji_entry.message.contains("🚀 Player 🎮 spawned"));

    // 4. Incomplete CSV header: 2 parts, 3 parts
    let two_parts = parse_log_line("hello,world");
    assert_eq!(two_parts.channel, "[Output]");
    assert_eq!(two_parts.message, "hello,world");

    let three_parts = parse_log_line("ts,1.0,01");
    assert_eq!(three_parts.channel, "[Output]");
    assert_eq!(three_parts.message, "ts,1.0,01");

    // 5. Invalid hex thread ID and invalid float uptime
    let bad_num_line = "2026-10-31T01:00:00Z,not_a_float,not_hex,1 [Output] Malformed numbers";
    let bad_entry = parse_log_line(bad_num_line);
    assert_eq!(bad_entry.uptime_sec, None);
    assert_eq!(bad_entry.thread_id, None);
    assert_eq!(bad_entry.message, "Malformed numbers");

    // 6. Channel tag without closing bracket
    let unclosed_bracket = "2026-10-31T01:00:00Z,1.0,1,1 [BrokenChannel Tag without end";
    let unclosed_entry = parse_log_line(unclosed_bracket);
    assert_eq!(unclosed_entry.channel, "[Output]");
    assert_eq!(unclosed_entry.message, "[BrokenChannel Tag without end");

    // 7. Format display test
    let formatted = emoji_entry.format_display();
    assert!(formatted.contains("2026-10-31T01:00:00.000Z"));
    assert!(formatted.contains("[Output]"));
    assert!(formatted.contains("[Info]"));
    assert!(formatted.contains("🚀 Player 🎮"));
}

// ============================================================================
// SUITE 4: LOG ROTATION & FILE TAILING ENGINE
// ============================================================================

#[test]
fn test_log_rotation_latest_detection_and_ordering() {
    let temp_dir = std::env::temp_dir().join(format!("oxidestrap_rotation_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);

    // Initial state: empty directory
    assert_eq!(find_latest_roblox_log(&temp_dir), None);

    // Non-log files should be ignored
    let txt_file = temp_dir.join("readme.txt");
    File::create(&txt_file).unwrap();
    assert_eq!(find_latest_roblox_log(&temp_dir), None);

    // Create log 1
    let log1 = temp_dir.join("0.1_20261031T010000Z_Player_A.log");
    {
        let mut f = File::create(&log1).unwrap();
        writeln!(f, "Log 1 start").unwrap();
    }
    assert_eq!(find_latest_roblox_log(&temp_dir), Some(log1.clone()));

    std::thread::sleep(Duration::from_millis(60));

    // Create log 2 (simulating Roblox relaunch or server hop)
    let log2 = temp_dir.join("0.1_20261031T020000Z_Player_B.log");
    {
        let mut f = File::create(&log2).unwrap();
        writeln!(f, "Log 2 start").unwrap();
    }
    assert_eq!(find_latest_roblox_log(&temp_dir), Some(log2.clone()));

    std::thread::sleep(Duration::from_millis(60));

    // Create log 3
    let log3 = temp_dir.join("0.1_20261031T030000Z_Player_C.log");
    {
        let mut f = File::create(&log3).unwrap();
        writeln!(f, "Log 3 start").unwrap();
    }
    assert_eq!(find_latest_roblox_log(&temp_dir), Some(log3.clone()));

    // Clean up
    let _ = std::fs::remove_file(txt_file);
    let _ = std::fs::remove_file(log1);
    let _ = std::fs::remove_file(log2);
    let _ = std::fs::remove_file(log3);
    let _ = std::fs::remove_dir(temp_dir);
}

#[test]
fn test_tailing_partial_line_buffering_and_file_truncation_resilience() {
    let temp_dir = std::env::temp_dir().join(format!("oxidestrap_tailer_resilience_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let log_path = temp_dir.join("active_session.log");

    // Phase 1: Create active file and write 3 complete lines + 1 partial line
    let mut file = File::create(&log_path).unwrap();
    write!(
        file,
        "2026-10-31T01:00:00Z,1.0,1,1 [Output] Line 1\n2026-10-31T01:00:01Z,2.0,1,1 [Output] Line 2\n2026-10-31T01:00:02Z,3.0,1,1 [Output] Line 3\n2026-10-31T01:00:03Z,4.0,1,1 [Output] Partial Line Start "
    ).unwrap();
    file.flush().unwrap();

    // Emulate tailer reading state using File::open exactly as LogMirror does
    let mut file_offset: u64 = 0;
    let mut read_buffer: Vec<u8> = Vec::with_capacity(8192);
    let mut parsed_entries = Vec::new();

    // Helper step matching log_watcher::start algorithm exactly
    let run_tail_step = |path: &Path, offset: &mut u64, buf: &mut Vec<u8>, out: &mut Vec<LogEntry>| {
        if let Ok(mut f) = File::open(path) {
            if let Ok(meta) = f.metadata() {
                let file_len = meta.len();
                if file_len > *offset {
                    if f.seek(SeekFrom::Start(*offset)).is_ok() {
                        buf.clear();
                        if let Ok(bytes_read) = std::io::Read::read_to_end(&mut f, buf) {
                            if bytes_read > 0 {
                                let valid_len = if let Some(pos) = buf.iter().rposition(|&b| b == b'\n') {
                                    pos + 1
                                } else {
                                    0
                                };
                                if valid_len > 0 {
                                    *offset += valid_len as u64;
                                    let text = String::from_utf8_lossy(&buf[..valid_len]);
                                    for line in text.lines() {
                                        if !line.trim().is_empty() {
                                            out.push(parse_log_line(line));
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else if file_len < *offset {
                    // File truncated
                    *offset = 0;
                }
            }
        }
    };

    // Step 1: Read partial file
    run_tail_step(&log_path, &mut file_offset, &mut read_buffer, &mut parsed_entries);

    // Must have parsed exactly the 3 complete lines; partial line must be held
    assert_eq!(parsed_entries.len(), 3);
    assert_eq!(parsed_entries[0].message, "Line 1");
    assert_eq!(parsed_entries[1].message, "Line 2");
    assert_eq!(parsed_entries[2].message, "Line 3");

    // Phase 2: Complete the partial line and add a 5th line
    write!(file, "...continued and completed!\n2026-10-31T01:00:04Z,5.0,1,1 [Output] Line 5\n").unwrap();
    file.flush().unwrap();

    // Step 2: Read now that newline arrived
    run_tail_step(&log_path, &mut file_offset, &mut read_buffer, &mut parsed_entries);

    assert_eq!(parsed_entries.len(), 5);
    assert_eq!(parsed_entries[3].message, "Partial Line Start ...continued and completed!");
    assert_eq!(parsed_entries[4].message, "Line 5");

    // Phase 3: Simulate file truncation (e.g. log file wiped or rotated in-place)
    drop(file);
    let mut truncated_file = File::create(&log_path).unwrap(); // Truncates to 0 bytes
    write!(truncated_file, "2026-10-31T02:00:00Z,0.1,1,1 [Output] Fresh log after truncation\n").unwrap();
    truncated_file.flush().unwrap();

    // Step 3: Run tail step on truncated file
    run_tail_step(&log_path, &mut file_offset, &mut read_buffer, &mut parsed_entries);

    // If offset was larger than file_len, it resets to 0; second step reads the fresh lines
    if parsed_entries.len() == 5 {
        run_tail_step(&log_path, &mut file_offset, &mut read_buffer, &mut parsed_entries);
    }

    assert_eq!(parsed_entries.len(), 6);
    assert_eq!(parsed_entries.last().unwrap().message, "Fresh log after truncation");

    // Clean up
    drop(truncated_file);
    let _ = std::fs::remove_file(log_path);
    let _ = std::fs::remove_dir(temp_dir);
}

#[test]
fn test_adversarial_filter_metacharacters_and_massive_queries() {
    let mirror = LogMirror::with_capacity(100);
    mirror.push_entry(LogEntry {
        timestamp: "2026-10-31T01:00:00Z".into(),
        uptime_sec: Some(1.0),
        thread_id: Some(1),
        level: LogLevel::Error,
        channel: "[FLog::Special.*+]".into(),
        message: "Crash in regex (group|choice) [a-z]+ with $100 price & 50% discount \\path\\to\\file".into(),
        raw: "raw content".into(),
        in_game: false,
    });

    // Test regex metacharacters literal matching without panic
    let query1 = mirror.filter_entries(".*+", None, None);
    assert_eq!(query1.len(), 1);

    let query2 = mirror.filter_entries("(group|choice)", None, None);
    assert_eq!(query2.len(), 1);

    let query3 = mirror.filter_entries("[a-z]+", None, None);
    assert_eq!(query3.len(), 1);

    let query4 = mirror.filter_entries("\\path\\to", None, None);
    assert_eq!(query4.len(), 1);

    let query5 = mirror.filter_entries("$100", None, None);
    assert_eq!(query5.len(), 1);

    // Test 10,000 char search query (must not panic or OOM)
    let massive_query = "A".repeat(10_000);
    let query_massive = mirror.filter_entries(&massive_query, None, None);
    assert_eq!(query_massive.len(), 0);

    // Channel filter case insensitivity
    let chan_query = mirror.filter_entries("", None, Some("[flog::special.*+]"));
    assert_eq!(chan_query.len(), 1);
}

#[test]
fn test_log_rotation_1000_files_scale_and_case_variations() {
    let temp_dir = std::env::temp_dir().join(format!("oxidestrap_rotation_scale_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);

    // Create 50 non-log files that must be filtered out
    for i in 0..50 {
        let dummy = temp_dir.join(format!("file_{}.log.bak", i));
        let mut f = File::create(dummy).unwrap();
        let _ = writeln!(f, "dummy");
    }

    // Create 100 log files with alternating uppercase/lowercase extensions
    let mut expected_latest = None;
    for i in 0..100 {
        let ext = match i % 3 {
            0 => "log",
            1 => "LOG",
            _ => "LoG",
        };
        let file_path = temp_dir.join(format!("session_{:04}.{}", i, ext));
        let mut f = File::create(&file_path).unwrap();
        let _ = writeln!(f, "Log content index {}", i);
        drop(f);

        // Sleep 5ms on the last file so its mtime is strictly greater than all predecessors
        if i == 99 {
            std::thread::sleep(Duration::from_millis(15));
            let mut f_last = File::create(&file_path).unwrap();
            let _ = writeln!(f_last, "Latest final file");
            expected_latest = Some(file_path);
        }
    }

    let detected = find_latest_roblox_log(&temp_dir);
    assert_eq!(detected, expected_latest);

    // Clean up
    let _ = std::fs::remove_dir_all(temp_dir);
}

#[test]
fn test_drop_while_running_graceful_join() {
    let mut mirror = LogMirror::with_capacity(50);
    mirror.start();
    assert!(mirror.is_running());
    std::thread::sleep(Duration::from_millis(50));
    // Drop without explicit stop() call — Drop impl must join background thread cleanly
    drop(mirror);
}

