use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(windows)]
use std::sync::atomic::AtomicU8;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM,
    RECT,
};
use windows_sys::Win32::Security::{
    InitializeSecurityDescriptor, SetSecurityDescriptorDacl, SECURITY_ATTRIBUTES,
    SECURITY_DESCRIPTOR,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
    TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentThreadId, OpenEventW, OpenMutexW, OpenProcess,
    ReleaseMutex, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
};

#[link(name = "kernel32")]
extern "system" {
    fn K32EnumProcesses(lpidProcess: *mut u32, cb: u32, lpcbNeeded: *mut u32) -> i32;
    fn QueryFullProcessImageNameW(
        hProcess: HANDLE,
        dwFlags: u32,
        lpExeName: *mut u16,
        lpdwSize: *mut u32,
    ) -> i32;
}

/// Fallback process enumeration via `K32EnumProcesses` and `QueryFullProcessImageNameW`.
/// Used when `CreateToolhelp32Snapshot` fails with `INVALID_HANDLE_VALUE` or `ERROR_ACCESS_DENIED`
/// due to restricted OS tokens, sandboxes, or stripped Windows services.
fn find_pids_by_exe_k32_fallback(target_exe: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let mut pid_buffer = [0u32; 2048];
        let mut bytes_returned = 0u32;
        let cb = (pid_buffer.len() * std::mem::size_of::<u32>()) as u32;

        if K32EnumProcesses(pid_buffer.as_mut_ptr(), cb, &mut bytes_returned) != 0 {
            let count = (bytes_returned as usize) / std::mem::size_of::<u32>();
            for &pid in &pid_buffer[..count] {
                // Skip idle process and System process
                if pid == 0 || pid == 4 {
                    continue;
                }
                let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                    let mut name_buf = [0u16; 512];
                    let mut size = name_buf.len() as u32;
                    if QueryFullProcessImageNameW(handle, 0, name_buf.as_mut_ptr(), &mut size) != 0
                        && size > 0
                    {
                        let path = String::from_utf16_lossy(&name_buf[..size as usize]);
                        let exe_name = path.rsplit('\\').next().unwrap_or(&path);
                        if exe_name.eq_ignore_ascii_case(target_exe) {
                            pids.push(pid);
                        }
                    }
                    CloseHandle(handle);
                }
            }
        }
    }
    pids
}

fn eq_utf16_ascii_case(wide: &[u16], ascii_target: &str) -> bool {
    let tb = ascii_target.as_bytes();
    if wide.len() != tb.len() {
        return false;
    }
    wide.iter()
        .zip(tb.iter())
        .all(|(&w, &b)| w <= 0x7F && (w as u8).eq_ignore_ascii_case(&b))
}

/// Queries running processes for all instances matching the given executable filename (case-insensitive).
/// Dual-pipeline resilient: attempts `CreateToolhelp32Snapshot` first, then seamlessly falls back
/// to `K32EnumProcesses` if restricted tokens or security policies deny snapshot creation.
pub fn find_pids_by_exe(target_exe: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot != INVALID_HANDLE_VALUE {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

            if Process32FirstW(snapshot, &mut entry) != 0 {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    if eq_utf16_ascii_case(&entry.szExeFile[..len], target_exe) {
                        pids.push(entry.th32ProcessID);
                    }

                    if Process32NextW(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }

            CloseHandle(snapshot);
            return pids;
        }
    }

    // Fallback if ToolHelp32 snapshot failed due to restricted token or stripped service
    find_pids_by_exe_k32_fallback(target_exe)
}

/// Fallback process enumeration via K32EnumProcesses for RobloxPlayerBeta.exe.
#[allow(dead_code)]
pub fn find_roblox_pids_k32_fallback() -> Vec<u32> {
    find_pids_by_exe_k32_fallback("robloxplayerbeta.exe")
}

static TEST_SAFETY_GUARD: AtomicBool = AtomicBool::new(false);
static MOCK_ROBLOX_PIDS: RwLock<Option<Vec<u32>>> = RwLock::new(None);

/// Enables or disables the test safety guard.
/// When active, termination routines are blocked from invoking Win32 TerminateProcess on live external Roblox processes.
#[allow(dead_code)]
pub fn set_test_safety_guard(active: bool) {
    TEST_SAFETY_GUARD.store(active, Ordering::SeqCst);
    invalidate_process_cache();
}

/// Returns whether the test safety guard is currently active.
#[allow(dead_code)]
pub fn is_test_safety_guard_active() -> bool {
    TEST_SAFETY_GUARD.load(Ordering::SeqCst)
}

/// Sets mock Roblox PIDs for safe unit and integration testing.
#[allow(dead_code)]
pub fn set_mock_roblox_pids(pids: Option<Vec<u32>>) {
    if let Ok(mut guard) = MOCK_ROBLOX_PIDS.write() {
        *guard = pids;
    }
    invalidate_process_cache();
}

static TEST_GUARD_MUTEX: Mutex<()> = Mutex::new(());

/// Acquires a process test lock to serialize tests that manipulate global test safety flags.
#[allow(dead_code)]
pub fn acquire_process_test_lock() -> std::sync::MutexGuard<'static, ()> {
    TEST_GUARD_MUTEX.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
pub(crate) struct ProcessTestGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl ProcessTestGuard {
    pub(crate) fn acquire() -> Self {
        let _lock = acquire_process_test_lock();
        Self { _lock }
    }

    pub(crate) fn acquire_with_safety_guard() -> Self {
        let _lock = acquire_process_test_lock();
        set_mock_roblox_pids(None);
        set_test_safety_guard(true);
        Self { _lock }
    }
}

#[cfg(test)]
impl Drop for ProcessTestGuard {
    fn drop(&mut self) {
        set_mock_roblox_pids(None);
        set_test_safety_guard(false);
    }
}

/// Queries running processes for all instances of `RobloxPlayerBeta.exe` (case-insensitive).
pub fn find_roblox_pids() -> Vec<u32> {
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        if let Ok(guard) = MOCK_ROBLOX_PIDS.read() {
            if let Some(ref pids) = *guard {
                return pids.clone();
            }
        }
        return Vec::new();
    }
    find_pids_by_exe("robloxplayerbeta.exe")
}

/// Queries running processes for all instances of `RobloxCrashHandler.exe` (case-insensitive).
pub fn find_roblox_crash_handler_pids() -> Vec<u32> {
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        if let Ok(guard) = MOCK_ROBLOX_PIDS.read() {
            if let Some(ref pids) = *guard {
                return pids.clone();
            }
        }
        return Vec::new();
    }
    find_pids_by_exe("robloxcrashhandler.exe")
}

/// Queries running processes for all instances of `RobloxStudioBeta.exe` (case-insensitive).
pub fn find_roblox_studio_pids() -> Vec<u32> {
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return Vec::new();
    }
    find_pids_by_exe("robloxstudiobeta.exe")
}

/// Scans running processes ONCE (a single `CreateToolhelp32Snapshot` kernel call) and returns
/// `(player_pids, studio_pids, crash_handler_pids)`, refreshing both `PROCESS_CACHE` and
/// `STUDIO_PROCESS_CACHE` so subsequent cached queries avoid redundant kernel snapshots.
pub fn find_player_studio_and_crash_pids_single_snapshot() -> (Vec<u32>, Vec<u32>, Vec<u32>) {
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        let mock = MOCK_ROBLOX_PIDS
            .read()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_default();
        let now = Instant::now();
        if let Ok(mut guard) = PROCESS_CACHE.lock() {
            *guard = Some((now, mock.clone()));
        }
        if let Ok(mut guard) = STUDIO_PROCESS_CACHE.lock() {
            *guard = Some((now, Vec::new()));
        }
        return (mock.clone(), Vec::new(), mock);
    }

    let mut player_pids = Vec::new();
    let mut studio_pids = Vec::new();
    let mut crash_pids = Vec::new();
    let mut snap_ok = false;

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot != INVALID_HANDLE_VALUE {
            snap_ok = true;
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

            if Process32FirstW(snapshot, &mut entry) != 0 {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe = &entry.szExeFile[..len];
                    if eq_utf16_ascii_case(exe, "robloxplayerbeta.exe") {
                        player_pids.push(entry.th32ProcessID);
                    } else if eq_utf16_ascii_case(exe, "robloxstudiobeta.exe") {
                        studio_pids.push(entry.th32ProcessID);
                    } else if eq_utf16_ascii_case(exe, "robloxcrashhandler.exe") {
                        crash_pids.push(entry.th32ProcessID);
                    }

                    if Process32NextW(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }

            CloseHandle(snapshot);
        }
    }

    if !snap_ok {
        player_pids = find_pids_by_exe_k32_fallback("robloxplayerbeta.exe");
        studio_pids = find_pids_by_exe_k32_fallback("robloxstudiobeta.exe");
        crash_pids = find_pids_by_exe_k32_fallback("robloxcrashhandler.exe");
    }

    let now = Instant::now();
    if let Ok(mut guard) = PROCESS_CACHE.lock() {
        *guard = Some((now, player_pids.clone()));
    }
    if let Ok(mut guard) = STUDIO_PROCESS_CACHE.lock() {
        *guard = Some((now, studio_pids.clone()));
    }

    (player_pids, studio_pids, crash_pids)
}

/// Scans running processes ONCE (a single `CreateToolhelp32Snapshot` kernel call) and returns
/// `(roblox_player_pids, roblox_studio_pids)`, cutting process-table lock overhead in half.
pub fn find_player_and_studio_pids_single_snapshot() -> (Vec<u32>, Vec<u32>) {
    let (player_pids, studio_pids, _) = find_player_studio_and_crash_pids_single_snapshot();
    (player_pids, studio_pids)
}

/// Minimum interval (seconds) between full ToolHelp32 secondary-PID discovery scans during gameplay.
pub const SECONDARY_PID_DISCOVERY_INTERVAL_SECS: u64 = 30;

/// Pure cadence gate: when `primary_pid` is already known, skip full ToolHelp32 process snapshots
/// until at least `SECONDARY_PID_DISCOVERY_INTERVAL_SECS` have elapsed (O(1) QoS fast-path).
pub fn should_run_full_qos_discovery(primary_pid: Option<u32>, secs_since_last_discovery: u64) -> bool {
    primary_pid.is_none() || secs_since_last_discovery >= SECONDARY_PID_DISCOVERY_INTERVAL_SECS
}

/// Returns whether RobloxPlayerBeta.exe is running immediately without cache.
#[allow(dead_code)]
pub fn is_roblox_running_uncached() -> bool {
    !find_roblox_pids().is_empty()
}

pub struct SafeHandle(pub HANDLE);
unsafe impl Send for SafeHandle {}
unsafe impl Sync for SafeHandle {}

impl Drop for SafeHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}


enum SingletonHandle {
    Mutex {
        handle: SafeHandle,
        owner_tid: Option<u32>,
    },
    Event {
        _handle: SafeHandle,
    },
}

static PROCESS_CACHE: Mutex<Option<(Instant, Vec<u32>)>> = Mutex::new(None);
static PROCESS_CACHE_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
static STUDIO_PROCESS_CACHE: Mutex<Option<(Instant, Vec<u32>)>> = Mutex::new(None);
static MULTI_INSTANCE_HANDLES: Mutex<Vec<SingletonHandle>> = Mutex::new(Vec::new());

/// Returns cached running Roblox PIDs, refreshing at most once per 1500-2000ms.
/// Fast-path uses OpenProcess/GetExitCodeProcess on cached PIDs to eliminate expensive ToolHelp32 kernel snapshots when processes are alive.
pub fn get_cached_roblox_pids() -> Vec<u32> {
    if let Ok(mut guard) = PROCESS_CACHE.lock() {
        if let Some((last_check, ref pids)) = *guard {
            let ttl = if pids.is_empty() {
                Duration::from_millis(1500)
            } else {
                Duration::from_millis(2000)
            };
            if last_check.elapsed() < ttl {
                if pids.is_empty() {
                    return Vec::new();
                }
                // If we have cached PIDs, verify whether they are still alive via lightweight OpenProcess
                let all_still_alive = pids
                    .iter()
                    .all(|&pid| crate::rpc::discord::DiscordRpc::is_process_running(pid));
                if all_still_alive {
                    return pids.clone();
                }
            }
        }
        let fresh = find_roblox_pids();
        *guard = Some((Instant::now(), fresh.clone()));
        fresh
    } else {
        find_roblox_pids()
    }
}

/// Returns cached running Roblox Studio PIDs, refreshing at most once per 1500-2000ms.
pub fn get_cached_roblox_studio_pids() -> Vec<u32> {
    if let Ok(mut guard) = STUDIO_PROCESS_CACHE.lock() {
        if let Some((last_check, ref pids)) = *guard {
            let ttl = if pids.is_empty() {
                Duration::from_millis(1500)
            } else {
                Duration::from_millis(2000)
            };
            if last_check.elapsed() < ttl {
                if pids.is_empty() {
                    return Vec::new();
                }
                let all_still_alive = pids
                    .iter()
                    .all(|&pid| crate::rpc::discord::DiscordRpc::is_process_running(pid));
                if all_still_alive {
                    return pids.clone();
                }
            }
        }
        let fresh = find_roblox_studio_pids();
        *guard = Some((Instant::now(), fresh.clone()));
        fresh
    } else {
        find_roblox_studio_pids()
    }
}

/// Returns whether RobloxPlayerBeta.exe is running, cached to prevent excessive toolhelp snapshots.
pub fn is_roblox_running() -> bool {
    !get_cached_roblox_pids().is_empty()
}

/// Returns whether RobloxStudioBeta.exe is running, cached to prevent excessive toolhelp snapshots.
pub fn is_roblox_studio_running() -> bool {
    !get_cached_roblox_studio_pids().is_empty()
}

/// Invalidate process cache when we know process state might have changed.
pub fn invalidate_process_cache() {
    PROCESS_CACHE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut guard) = PROCESS_CACHE.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = STUDIO_PROCESS_CACHE.lock() {
        *guard = None;
    }
}

/// Initializes a caller-owned `SECURITY_DESCRIPTOR` with a permissive NULL DACL and returns a
/// `SECURITY_ATTRIBUTES` pointing into that caller-owned descriptor (preventing dangling stack pointers).
/// Explicitly grants full access across all integrity levels, low-privilege tokens, and AppContainers.
unsafe fn init_permissive_security_attributes(
    sd: &mut SECURITY_DESCRIPTOR,
) -> Option<SECURITY_ATTRIBUTES> {
    *sd = std::mem::zeroed();
    let sd_ptr = sd as *mut SECURITY_DESCRIPTOR as *mut core::ffi::c_void;
    if InitializeSecurityDescriptor(sd_ptr, 1) == 0 {
        return None;
    }
    if SetSecurityDescriptorDacl(sd_ptr, 1, std::ptr::null_mut(), 0) == 0 {
        return None;
    }
    Some(SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd_ptr,
        bInheritHandle: 0,
    })
}

/// Manages multi-instance synchronization objects (`ROBLOX_singletonMutex` and `ROBLOX_singletonEvent`).
/// When enabled, holding these handles prevents newly spawned RobloxPlayerBeta instances
/// from detecting an existing instance, enabling concurrent multi-account execution without closing.
/// Defensively applies permissive NULL DACL security attributes and passes `bInitialOwner = 0` so
/// short-lived worker threads can never abandon `ROBLOX_singletonMutex`.
pub fn set_multi_instance_enabled(enabled: bool) {
    if let Ok(mut guard) = MULTI_INSTANCE_HANDLES.lock() {
        if enabled {
            if guard.is_empty() {
                let mutex_name: Vec<u16> = "ROBLOX_singletonMutex\0".encode_utf16().collect();
                let event_name: Vec<u16> = "ROBLOX_singletonEvent\0".encode_utf16().collect();

                unsafe {
                    let mut sd: SECURITY_DESCRIPTOR = std::mem::zeroed();
                    let sa_opt = init_permissive_security_attributes(&mut sd);
                    let sa_ptr = sa_opt
                        .as_ref()
                        .map_or(std::ptr::null(), |sa| sa as *const SECURITY_ATTRIBUTES);

                    // 1. Create/acquire ROBLOX_singletonMutex with bInitialOwner = 0 so exiting
                    // worker threads never leave the named mutex in an abandoned state.
                    let mut m_handle = CreateMutexW(sa_ptr, 0, mutex_name.as_ptr());
                    if m_handle.is_null() {
                        m_handle = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
                        if m_handle.is_null() {
                            const SYNCHRONIZE: u32 = 0x00100000;
                            m_handle = OpenMutexW(SYNCHRONIZE, 0, mutex_name.as_ptr());
                        }
                    }
                    if !m_handle.is_null() && m_handle != INVALID_HANDLE_VALUE {
                        guard.push(SingletonHandle::Mutex {
                            handle: SafeHandle(m_handle),
                            owner_tid: None,
                        });
                    }

                    // 2. Create/acquire ROBLOX_singletonEvent (must start non-signaled so booting clients do not receive a spurious wakeup signal)
                    let mut e_handle = CreateEventW(sa_ptr, 1, 0, event_name.as_ptr());
                    if e_handle.is_null() {
                        e_handle = CreateEventW(std::ptr::null(), 1, 0, event_name.as_ptr());
                        if e_handle.is_null() {
                            const SYNCHRONIZE: u32 = 0x00100000;
                            e_handle = OpenEventW(SYNCHRONIZE, 0, event_name.as_ptr());
                        }
                    }
                    if !e_handle.is_null() && e_handle != INVALID_HANDLE_VALUE {
                        guard.push(SingletonHandle::Event {
                            _handle: SafeHandle(e_handle),
                        });
                    }
                }
            }
        } else {
            // Release mutexes only when owned by the current thread; never call ReleaseMutex on Event handles.
            let cur_tid = unsafe { GetCurrentThreadId() };
            for entry in guard.iter() {
                if let SingletonHandle::Mutex {
                    handle,
                    owner_tid: Some(tid),
                } = entry
                {
                    if *tid == cur_tid {
                        unsafe {
                            let _ = ReleaseMutex(handle.0);
                        }
                    }
                }
            }
            guard.clear();
        }
    }
}

#[allow(dead_code)]
pub fn is_multi_instance_active() -> bool {
    if let Ok(guard) = MULTI_INSTANCE_HANDLES.lock() {
        !guard.is_empty()
    } else {
        false
    }
}

/// Attempts to acquire a single-instance watcher lock for the specified Roblox PID.
/// Returns Some(handle) if this process acquired the lock, or None if another watcher is already active.
/// Applies permissive NULL DACL security attributes to handle restricted OS tokens safely.
pub fn acquire_watcher_lock(pid: u32) -> Option<HANDLE> {
    let name: Vec<u16> = format!("Local\\OxideStrap_Watcher_{}\0", pid)
        .encode_utf16()
        .collect();
    unsafe {
        let mut sd: SECURITY_DESCRIPTOR = std::mem::zeroed();
        let sa_opt = init_permissive_security_attributes(&mut sd);
        let sa_ptr = sa_opt
            .as_ref()
            .map_or(std::ptr::null(), |sa| sa as *const SECURITY_ATTRIBUTES);

        let mut handle = CreateMutexW(sa_ptr, 1, name.as_ptr());
        if handle.is_null() {
            handle = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        }
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            return None;
        }
        Some(handle)
    }
}

/// Checks whether an OxideStrap watcher is already running for the specified Roblox PID.
pub fn is_watcher_running(pid: u32) -> bool {
    const SYNCHRONIZE: u32 = 0x00100000;
    let name: Vec<u16> = format!("Local\\OxideStrap_Watcher_{}\0", pid)
        .encode_utf16()
        .collect();
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            CloseHandle(handle);
            true
        } else {
            false
        }
    }
}

#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
    fn timeEndPeriod(uPeriod: u32) -> u32;
}

#[derive(Debug, Default, PartialEq, Eq)]
struct TimerState {
    period_refs: usize,
    sub_ms_refs: usize,
}

impl TimerState {
    fn on_enable(&mut self, sub_ms_acquired: bool) -> bool {
        let should_begin_period = self.period_refs == 0;
        self.period_refs = self.period_refs.saturating_add(1);
        if sub_ms_acquired {
            self.sub_ms_refs = self.sub_ms_refs.saturating_add(1);
        }
        should_begin_period
    }

    /// Computes `(sub_ms_releases, should_end_period)` for an explicit-mode or legacy release.
    fn on_disable(&mut self, explicit_sub_ms: Option<bool>) -> (usize, bool) {
        let mut sub_ms_releases = 0usize;
        let release_one_sub_ms = match explicit_sub_ms {
            Some(true) => self.sub_ms_refs > 0,
            Some(false) => false,
            None => self.sub_ms_refs > 0 && self.period_refs <= self.sub_ms_refs,
        };
        if release_one_sub_ms {
            self.sub_ms_refs -= 1;
            sub_ms_releases += 1;
        }
        let mut should_end_period = false;
        if self.period_refs > 0 {
            self.period_refs -= 1;
            if self.period_refs == 0 {
                should_end_period = true;
                if self.sub_ms_refs > 0 {
                    sub_ms_releases += self.sub_ms_refs;
                    self.sub_ms_refs = 0;
                }
            }
        }
        (sub_ms_releases, should_end_period)
    }
}

#[cfg(windows)]
static HIGH_RES_TIMER_STATE: Mutex<TimerState> = Mutex::new(TimerState {
    period_refs: 0,
    sub_ms_refs: 0,
});

/// Enables high-resolution Windows timer precision (`timeBeginPeriod(1)` + optional `0.500ms`
/// `NtSetTimerResolution` after opting the calling watcher out of Windows 11 `IGNORE_TIMER_RESOLUTION`).
#[allow(dead_code)]
pub fn enable_high_resolution_timer() {
    enable_high_resolution_timer_with_mode(true);
}

pub fn enable_high_resolution_timer_with_mode(sub_ms: bool) {
    #[cfg(windows)]
    {
        let _ = crate::launcher::perf_runtime::opt_out_current_process_timer_throttling();
        let mut state = HIGH_RES_TIMER_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let sub_ms_acquired = if sub_ms {
            crate::launcher::perf_runtime::enable_sub_ms_timer().is_some()
        } else {
            false
        };
        if state.on_enable(sub_ms_acquired) {
            unsafe {
                timeBeginPeriod(1);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = sub_ms;
    }
}

/// Disables high-resolution timer precision with explicit sub-ms mode matching the prior
/// `enable_high_resolution_timer_with_mode(sub_ms)` call so 1ms holders never prematurely cancel 0.5ms holders.
#[allow(dead_code)]
pub fn disable_high_resolution_timer_with_mode(sub_ms: bool) {
    #[cfg(windows)]
    {
        let mut state = HIGH_RES_TIMER_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (sub_ms_releases, should_end_period) = state.on_disable(Some(sub_ms));
        for _ in 0..sub_ms_releases {
            crate::launcher::perf_runtime::disable_sub_ms_timer();
        }
        if should_end_period {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = sub_ms;
    }
}

/// Disables high resolution timer precision (`timeEndPeriod(1)` + sub-ms release) when all Roblox/Studio instances terminate.
/// Backward-compatible: releases a sub-ms ref only when `period_refs <= sub_ms_refs` so a 1ms caller cannot prematurely cancel a 0.5ms caller.
pub fn disable_high_resolution_timer() {
    #[cfg(windows)]
    {
        let mut state = HIGH_RES_TIMER_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (sub_ms_releases, should_end_period) = state.on_disable(None);
        for _ in 0..sub_ms_releases {
            crate::launcher::perf_runtime::disable_sub_ms_timer();
        }
        if should_end_period {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}

/// Sets Roblox process CPU scheduling priority class to ABOVE_NORMAL_PRIORITY_CLASS (0x00008000),
/// enables foreground input quantum boosts (`SetProcessPriorityBoost`), and disables Windows 10/11
#[cfg(windows)]
unsafe fn disable_power_throttling_on_handle(handle: HANDLE) -> bool {
    #[repr(C)]
    struct ProcessPowerThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    // ProcessPowerThrottling = 4 (Windows 8+ / Windows 10 / Windows 11)
    // ControlMask: 0x1 (EXECUTION_SPEED -> HighQoS P-core lock) | 0x4 (IGNORE_TIMER_RESOLUTION -> honor 1ms timer)
    // StateMask: 0 (both throttling modes explicitly disabled)
    if let Some(set_proc_info) = crate::launcher::perf_runtime::cached_set_process_information() {
        let high_qos = ProcessPowerThrottlingState {
            version: 1,
            control_mask: 0x1 | 0x4,
            state_mask: 0,
        };
        return set_proc_info(
            handle,
            4,
            &high_qos as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
        ) != 0;
    }
    false
}

/// Disables Windows 11 Efficiency Mode (EcoQoS) and timer coalescing for a target PID without altering CPU priority class.
pub fn disable_process_power_throttling(pid: u32) -> bool {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_INFORMATION};

        let handle = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            let ok = disable_power_throttling_on_handle(handle);
            CloseHandle(handle);
            return ok;
        }
    }
    false
}

/// Applies launch QoS to a target PID: full Above-Normal priority + power-throttling opt-out when
/// `elevate_priority` is true, or non-invasive Efficiency Mode / timer-coalescing opt-out otherwise.
pub fn apply_process_qos(pid: u32, elevate_priority: bool) -> bool {
    if elevate_priority {
        set_process_above_normal_priority(pid)
    } else {
        disable_process_power_throttling(pid)
    }
}

/// Applies full zero-downgrade launch QoS to a target Player or Studio PID using ONE handle
/// (`PROCESS_SET_INFORMATION | PROCESS_SET_LIMITED_INFORMATION`):
/// - Optional `ABOVE_NORMAL_PRIORITY_CLASS` (skipped when `preserve_startup_burst` is true so an
///   active `HIGH_PRIORITY_CLASS` startup burst is not prematurely overwritten) + priority boost
/// - Windows 11 Efficiency Mode (EcoQoS) & timer-coalescing opt-out (`ProcessPowerThrottling`)
/// - Working-set memory priority protection (`MEMORY_PRIORITY_NORMAL = 5`)
/// - Hybrid CPU P-Core / asymmetric AMD X3D V-Cache CCD soft CPU Set pinning on the same handle
pub fn apply_lossless_process_qos_with_burst(
    pid: u32,
    config: &crate::config::AppConfig,
    preserve_startup_burst: bool,
) -> bool {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return false;
    }
    let mut any_ok = false;
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, SetPriorityClass, SetProcessPriorityBoost, ABOVE_NORMAL_PRIORITY_CLASS,
            PROCESS_SET_INFORMATION, PROCESS_SET_LIMITED_INFORMATION,
        };

        let handle = OpenProcess(
            PROCESS_SET_INFORMATION | PROCESS_SET_LIMITED_INFORMATION,
            0,
            pid,
        );
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            if config.high_priority_process {
                if !preserve_startup_burst
                    && SetPriorityClass(handle, ABOVE_NORMAL_PRIORITY_CLASS) != 0
                {
                    any_ok = true;
                }
                let _ = SetProcessPriorityBoost(handle, 0);
            }
            if disable_power_throttling_on_handle(handle) {
                any_ok = true;
            }
            if config.protect_memory_priority
                && crate::launcher::perf_runtime::apply_memory_priority_normal_on_handle(handle)
            {
                any_ok = true;
            }
            if config.pin_p_cores_enabled
                && crate::launcher::perf_runtime::apply_cpu_set_pinning_on_handle(handle)
            {
                any_ok = true;
            }
            CloseHandle(handle);
        } else if config.pin_p_cores_enabled
            && crate::launcher::perf_runtime::apply_cpu_set_pinning_to_pid(pid, true)
        {
            any_ok = true;
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (config, preserve_startup_burst);
    }
    any_ok
}

/// Applies full zero-downgrade launch QoS to a target Player or Studio PID:
/// - Optional `ABOVE_NORMAL_PRIORITY_CLASS` + foreground priority boost
/// - Windows 11 Efficiency Mode (EcoQoS) & timer-coalescing opt-out
/// - Working-set memory priority protection (`MEMORY_PRIORITY_NORMAL = 5`)
/// - Hybrid CPU P-Core / asymmetric AMD X3D V-Cache CCD soft CPU Set pinning
pub fn apply_lossless_process_qos(pid: u32, config: &crate::config::AppConfig) -> bool {
    apply_lossless_process_qos_with_burst(pid, config, false)
}

#[cfg(windows)]
pub(crate) const fn compute_step_down_priority_class(high_priority_enabled: bool) -> u32 {
    if high_priority_enabled {
        windows_sys::Win32::System::Threading::ABOVE_NORMAL_PRIORITY_CLASS
    } else {
        windows_sys::Win32::System::Threading::NORMAL_PRIORITY_CLASS
    }
}

/// Steps down a temporary startup `HIGH_PRIORITY_CLASS` burst cleanly to steady-state
/// `ABOVE_NORMAL_PRIORITY_CLASS` (when `high_priority_enabled` is true) or `NORMAL_PRIORITY_CLASS`
/// via documented `kernel32!SetPriorityClass`.
#[allow(dead_code)]
pub fn step_down_startup_priority_burst(pid: u32, high_priority_enabled: bool) -> bool {
    if pid == 0
        || pid == 4
        || TEST_SAFETY_GUARD.load(Ordering::SeqCst)
        || crate::launcher::gpu_driver::is_test_harness_active()
    {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, SetPriorityClass, PROCESS_SET_INFORMATION,
        };

        let target_class = compute_step_down_priority_class(high_priority_enabled);
        let handle = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            let ok = SetPriorityClass(handle, target_class) != 0;
            CloseHandle(handle);
            return ok;
        }
    }
    #[cfg(not(windows))]
    {
        let _ = high_priority_enabled;
    }
    false
}

/// Reverts a target process's CPU scheduling priority to `NORMAL_PRIORITY_CLASS` and/or clears
/// process-default soft CPU Set pinning (`SetProcessDefaultCpuSets(h, NULL, 0)`) when the user
/// toggles high priority or P-core pinning off mid-session.
#[allow(dead_code)]
pub fn reset_process_qos_to_normal(
    pid: u32,
    reset_priority: bool,
    reset_cpu_sets: bool,
) -> bool {
    if pid == 0
        || pid == 4
        || (!reset_priority && !reset_cpu_sets)
        || is_qos_os_mutation_blocked()
    {
        return false;
    }
    let mut any_ok = false;
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, SetPriorityClass, NORMAL_PRIORITY_CLASS, PROCESS_SET_INFORMATION,
            PROCESS_SET_LIMITED_INFORMATION,
        };

        let mut access = 0u32;
        if reset_priority {
            access |= PROCESS_SET_INFORMATION;
        }
        if reset_cpu_sets {
            access |= PROCESS_SET_LIMITED_INFORMATION;
        }
        let handle = OpenProcess(access, 0, pid);
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            if reset_priority && SetPriorityClass(handle, NORMAL_PRIORITY_CLASS) != 0 {
                any_ok = true;
            }
            if reset_cpu_sets
                && crate::launcher::perf_runtime::clear_cpu_set_pinning_on_handle(handle)
            {
                any_ok = true;
            }
            CloseHandle(handle);
        }
    }
    any_ok
}

/// Re-asserts HighQoS power-throttling opt-out, working-set memory priority, and soft P-core pinning
/// with an O(1) fast-path: when `allow_full_discovery` is `false` and `primary_pid` is known, re-asserts
/// directly on `primary_pid` with ZERO `CreateToolhelp32Snapshot` kernel scans.
pub fn maintain_lossless_qos_fast(
    primary_pid: Option<u32>,
    include_studio: bool,
    allow_full_discovery: bool,
    config: &crate::config::AppConfig,
) {
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return;
    }
    if !allow_full_discovery {
        if let Some(pid) = primary_pid {
            let _ = apply_lossless_process_qos(pid, config);
            return;
        }
    }

    let (player_pids, studio_pids) = find_player_and_studio_pids_single_snapshot();
    let mut pids: Vec<u32> = Vec::with_capacity(
        1 + player_pids.len() + if include_studio { studio_pids.len() } else { 0 },
    );
    if let Some(pid) = primary_pid {
        pids.push(pid);
    }
    pids.extend(player_pids);
    if include_studio {
        pids.extend(studio_pids);
    }
    pids.sort_unstable();
    pids.dedup();

    for pid in pids {
        let _ = apply_lossless_process_qos(pid, config);
    }
}

/// Re-asserts HighQoS power-throttling opt-out, working-set memory priority, and soft P-core pinning
/// across active Roblox Player and/or Studio processes so Windows 11 does not demote unfocused
/// windows into EcoQoS / standby memory trimming.
#[allow(dead_code)]
pub fn maintain_lossless_qos_for_targets(
    primary_pid: Option<u32>,
    include_studio: bool,
    config: &crate::config::AppConfig,
) {
    maintain_lossless_qos_fast(primary_pid, include_studio, true, config);
}

#[cfg(windows)]
type SetThreadInformationFn = unsafe extern "system" fn(
    h_thread: HANDLE,
    thread_information_class: i32,
    thread_information: *const core::ffi::c_void,
    thread_information_size: u32,
) -> i32;

#[cfg(windows)]
fn cached_set_thread_information() -> Option<SetThreadInformationFn> {
    static FN: OnceLock<Option<SetThreadInformationFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return None;
        }
        GetProcAddress(k32, b"SetThreadInformation\0".as_ptr())
            .map(|p| std::mem::transmute::<_, SetThreadInformationFn>(p))
    })
}

#[cfg(windows)]
type SetProcessWorkingSetSizeExFn = unsafe extern "system" fn(
    h_process: HANDLE,
    dw_minimum_working_set_size: usize,
    dw_maximum_working_set_size: usize,
    flags: u32,
) -> i32;

#[cfg(windows)]
fn cached_set_process_working_set_size_ex() -> Option<SetProcessWorkingSetSizeExFn> {
    static FN: OnceLock<Option<SetProcessWorkingSetSizeExFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return None;
        }
        GetProcAddress(k32, b"SetProcessWorkingSetSizeEx\0".as_ptr())
            .map(|p| std::mem::transmute::<_, SetProcessWorkingSetSizeExFn>(p))
    })
}

fn is_qos_os_mutation_blocked() -> bool {
    cfg!(test)
        || is_test_safety_guard_active()
        || crate::launcher::gpu_driver::is_test_harness_active()
}

pub(crate) fn compute_process_eco_qos_masks(
    enable_execution_speed: bool,
    ignore_timer_resolution: bool,
) -> (u32, u32) {
    let mut control_mask: u32 = 0x1;
    let mut state_mask: u32 = if enable_execution_speed { 0x1 } else { 0 };
    if ignore_timer_resolution {
        control_mask |= 0x4;
        state_mask |= 0x4;
    }
    (control_mask, state_mask)
}

/// Enables or clears Windows 11 Efficiency Mode (EcoQoS) on the CURRENT thread only
/// via dynamically resolved `kernel32!SetThreadInformation(ThreadPowerThrottling = 1)`.
/// Used on background polling threads inside `--watch` without affecting in-process cursor overlay threads.
pub fn set_current_thread_eco_qos(enable: bool) {
    if is_qos_os_mutation_blocked() {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::GetCurrentThread;

        #[repr(C)]
        struct ThreadPowerThrottlingState {
            version: u32,
            control_mask: u32,
            state_mask: u32,
        }

        const THREAD_POWER_THROTTLING: i32 = 1;
        if let Some(set_thread_info) = cached_set_thread_information() {
            let state = ThreadPowerThrottlingState {
                version: 1,
                control_mask: 0x1,
                state_mask: if enable { 0x1 } else { 0 },
            };
            let _ = set_thread_info(
                GetCurrentThread(),
                THREAD_POWER_THROTTLING,
                &state as *const ThreadPowerThrottlingState as *const core::ffi::c_void,
                std::mem::size_of::<ThreadPowerThrottlingState>() as u32,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enable;
    }
}

/// Configures Windows 11 Efficiency Mode (EcoQoS) on the CURRENT process via
/// `SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling = 4, ...)`.
pub fn set_current_process_eco_qos(enable_execution_speed: bool, ignore_timer_resolution: bool) {
    if is_qos_os_mutation_blocked() {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        #[repr(C)]
        struct ProcessPowerThrottlingState {
            version: u32,
            control_mask: u32,
            state_mask: u32,
        }

        const PROCESS_POWER_THROTTLING: i32 = 4;
        if let Some(set_proc_info) = crate::launcher::perf_runtime::cached_set_process_information()
        {
            let (control_mask, state_mask) =
                compute_process_eco_qos_masks(enable_execution_speed, ignore_timer_resolution);
            let state = ProcessPowerThrottlingState {
                version: 1,
                control_mask,
                state_mask,
            };
            let _ = set_proc_info(
                GetCurrentProcess(),
                PROCESS_POWER_THROTTLING,
                &state as *const ProcessPowerThrottlingState as *const core::ffi::c_void,
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (enable_execution_speed, ignore_timer_resolution);
    }
}

/// Restores normal interactive QoS on the CURRENT process using documented `kernel32` APIs only:
/// `PROCESS_MODE_BACKGROUND_END`, `NORMAL_PRIORITY_CLASS`, clearing `ProcessPowerThrottling`
/// `EXECUTION_SPEED`, and restoring `MEMORY_PRIORITY_NORMAL = 5`.
/// Ensures GUI/splash/launcher processes spawned from `--tray` never inherit EcoQoS or low priority.
pub fn restore_current_process_normal_qos() {
    if is_qos_os_mutation_blocked() {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, SetPriorityClass, NORMAL_PRIORITY_CLASS,
            PROCESS_MODE_BACKGROUND_END,
        };

        let cur = GetCurrentProcess();
        let _ = SetPriorityClass(cur, PROCESS_MODE_BACKGROUND_END);
        let _ = SetPriorityClass(cur, NORMAL_PRIORITY_CLASS);
        set_current_process_eco_qos(false, false);
        let _ = crate::launcher::perf_runtime::apply_memory_priority_normal_on_handle(cur);
    }
}

/// Asks Windows Memory Manager to trim unused private working-set pages from the CURRENT process only
/// using documented `kernel32!SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0)`.
pub fn trim_current_process_working_set() {
    if is_qos_os_mutation_blocked() {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        if let Some(set_ws) = cached_set_process_working_set_size_ex() {
            let _ = set_ws(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
        }
    }
}

fn demote_current_process_background_qos(memory_priority: u32) {
    if is_qos_os_mutation_blocked() {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS,
        };

        let cur = GetCurrentProcess();
        let _ = SetPriorityClass(cur, BELOW_NORMAL_PRIORITY_CLASS);
        let _ = crate::launcher::perf_runtime::apply_memory_priority_on_handle(cur, memory_priority);
    }
    #[cfg(not(windows))]
    {
        let _ = memory_priority;
    }
}

/// Demotes OxideStrap's background `--tray` companion process to `BELOW_NORMAL_PRIORITY_CLASS`,
/// `MEMORY_PRIORITY_VERY_LOW (1)`, and full Windows 11 EcoQoS
/// (`EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION`) so idle tray RAM and wakeups stay near zero.
pub fn demote_current_process_for_background_tray() {
    const MEMORY_PRIORITY_VERY_LOW: u32 = 1;
    demote_current_process_background_qos(MEMORY_PRIORITY_VERY_LOW);
    set_current_process_eco_qos(true, true);
}

/// Demotes OxideStrap's background `--watch` companion process to `BELOW_NORMAL_PRIORITY_CLASS`
/// and `MEMORY_PRIORITY_LOW (2)` WITHOUT process-wide `EXECUTION_SPEED` or
/// `IGNORE_TIMER_RESOLUTION` so the in-process cursor overlay and 0.5ms kernel timer stay crisp.
pub fn demote_current_process_for_background_watcher() {
    const MEMORY_PRIORITY_LOW: u32 = 2;
    demote_current_process_background_qos(MEMORY_PRIORITY_LOW);
}

/// Demotes OxideStrap's short-lived `--notify-overlay` HUD process to `BELOW_NORMAL_PRIORITY_CLASS`
/// and `MEMORY_PRIORITY_LOW (2)` so toast banners never preempt Roblox.
pub fn demote_current_process_for_overlay_hud() {
    const MEMORY_PRIORITY_LOW: u32 = 2;
    demote_current_process_background_qos(MEMORY_PRIORITY_LOW);
}

/// Re-asserts HighQoS power-throttling opt-out across active Roblox processes so Windows 11
/// does not demote long-unfocused game windows into EcoQoS / background timer coalescing.
#[allow(dead_code)]
pub fn maintain_power_qos_for_roblox(primary_pid: Option<u32>) {
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return;
    }
    if let Some(pid) = primary_pid {
        let _ = disable_process_power_throttling(pid);
    }
    for r_pid in find_roblox_pids() {
        if Some(r_pid) != primary_pid {
            let _ = disable_process_power_throttling(r_pid);
        }
    }
}

/// EcoQoS / timer-resolution power throttling (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION`)
/// so Intel/AMD Thread Director schedules Roblox RakNet, physics, and render threads on P-cores with 1.0ms timer precision.
pub fn set_process_above_normal_priority(pid: u32) -> bool {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, SetPriorityClass, SetProcessPriorityBoost, ABOVE_NORMAL_PRIORITY_CLASS,
            PROCESS_SET_INFORMATION,
        };

        let handle = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            let ok = SetPriorityClass(handle, ABOVE_NORMAL_PRIORITY_CLASS);
            let _ = SetProcessPriorityBoost(handle, 0);
            let _ = disable_power_throttling_on_handle(handle);

            CloseHandle(handle);
            return ok != 0;
        }
    }
    false
}

#[cfg(windows)]
fn find_client_windows_for_pid(pid: u32) -> Vec<(HWND, bool, bool)> {
    use windows_sys::Win32::Foundation::BOOL;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, IsZoomed};

    struct EnumState {
        target_pid: u32,
        windows: Vec<(HWND, bool, bool)>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut EnumState);
        if IsWindowVisible(hwnd) != 0 {
            let mut w_pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut w_pid);
            if w_pid == state.target_pid {
                let mut cls = [0u16; 128];
                let len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
                if len > 0 {
                    let class_name = String::from_utf16_lossy(&cls[..len as usize]);
                    if class_name.to_ascii_uppercase().contains("WINDOWSCLIENT") {
                        let iconic = IsIconic(hwnd) != 0;
                        let zoomed = IsZoomed(hwnd) != 0;
                        state.windows.push((hwnd, iconic, zoomed));
                    }
                }
            }
        }
        1
    }

    let mut state = EnumState {
        target_pid: pid,
        windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), &mut state as *mut EnumState as LPARAM);
    }
    state.windows
}

/// Reports whether all visible Roblox `WINDOWSCLIENT` windows for `pid` are minimized (`Some(true)`),
/// at least one is visible & unminimized (`Some(false)`), or none are visible (`None`).
pub fn is_window_minimized_for_pid(pid: u32) -> Option<bool> {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return None;
    }
    #[cfg(windows)]
    {
        let wins = find_client_windows_for_pid(pid);
        if wins.is_empty() {
            return None;
        }
        let any_unminimized = wins.iter().any(|&(_, iconic, _)| !iconic);
        Some(!any_unminimized)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Resolves the primary Roblox `WINDOWSCLIENT` window handle (`HWND as isize`) for `pid`,
/// returning the first visible window (or any non-null client window) for O(1) cached probes.
pub fn find_primary_client_hwnd_for_pid(pid: u32) -> Option<isize> {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return None;
    }
    #[cfg(windows)]
    {
        let wins = find_client_windows_for_pid(pid);
        let preferred = wins
            .iter()
            .find(|&&(hwnd, _, _)| !hwnd.is_null() && unsafe { IsWindowVisible(hwnd) != 0 })
            .or_else(|| wins.iter().find(|&&(hwnd, _, _)| !hwnd.is_null()));
        preferred.map(|&(hwnd, _, _)| hwnd as isize)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// O(1) cached Win32 `HWND` validity, visibility, and minimized-state probe.
/// Returns `None` if `hwnd == 0` or the window is no longer valid (`IsWindow == 0`),
/// otherwise returns `Some((is_visible, is_iconic))`.
pub fn check_cached_hwnd_state(hwnd: isize) -> Option<(bool, bool)> {
    if hwnd == 0 {
        return None;
    }
    #[cfg(windows)]
    unsafe {
        let raw = hwnd as HWND;
        if IsWindow(raw) == 0 {
            return None;
        }
        Some((IsWindowVisible(raw) != 0, IsIconic(raw) != 0))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Breaks Roblox Vulkan `VK_ERROR_OUT_OF_DATE_KHR` swapchain deadlocks after minimize or long unfocus
/// by applying a non-activating 1-pixel resize nudge (handling both windowed and maximized windows).
pub fn recover_window_swapchain_resize_nudge(pid: u32) -> bool {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_STYLE, SWP_ASYNCWINDOWPOS,
            SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, WS_MAXIMIZE,
        };

        let wins = find_client_windows_for_pid(pid);
        let mut recovered_any = false;

        for (hwnd, iconic, zoomed) in wins {
            if iconic {
                continue;
            }
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(hwnd, &mut rect) == 0 {
                continue;
            }
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w <= 2 || h <= 2 {
                continue;
            }

            if zoomed {
                let style = GetWindowLongW(hwnd, GWL_STYLE);
                let flags =
                    SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS;
                let _ = SetWindowLongW(hwnd, GWL_STYLE, style & !(WS_MAXIMIZE as i32));
                let _ = SetWindowPos(hwnd, std::ptr::null_mut(), rect.left, rect.top, w - 1, h, flags);
                std::thread::sleep(Duration::from_millis(80));
                let _ = SetWindowLongW(hwnd, GWL_STYLE, style | (WS_MAXIMIZE as i32));
                let _ = SetWindowPos(hwnd, std::ptr::null_mut(), rect.left, rect.top, w, h, flags);
            } else {
                // Windowed Roblox enforces an 800px minimum width via WM_GETMINMAXINFO; grow +1px
                // rather than shrinking -1px so default 800px windows actually emit a resize event.
                let flags = SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS;
                let _ = SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w + 1, h, flags);
                std::thread::sleep(Duration::from_millis(80));
                let _ = SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w, h, flags);
            }
            recovered_any = true;
        }

        recovered_any
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

/// Safely terminates `pid` ONLY if the image basename queried on the exact same Win32 process
/// handle matches `expected_exe_lower` (case-insensitive), eliminating PID-reuse kill races.
pub fn terminate_process_if_exe_matches(
    pid: u32,
    expected_exe_lower: &str,
    exit_code: u32,
) -> bool {
    if pid == 0 || pid == 4 || expected_exe_lower.is_empty() {
        return false;
    }
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        if let Ok(mut guard) = MOCK_ROBLOX_PIDS.write() {
            if let Some(ref mut pids) = *guard {
                if let Some(pos) = pids.iter().position(|&p| p == pid) {
                    pids.remove(pos);
                    return true;
                }
            }
        }
        eprintln!(
            "[OxideStrap Test Safety] Guard intercepted attempt to terminate PID {} ({}) without mock authorization; aborting call to Win32 TerminateProcess.",
            pid, expected_exe_lower
        );
        return false;
    }
    unsafe {
        let handle = OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        );
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut name_buf = [0u16; 512];
        let mut size = name_buf.len() as u32;
        let exe_matches = if QueryFullProcessImageNameW(
            handle,
            0,
            name_buf.as_mut_ptr(),
            &mut size,
        ) != 0
            && size > 0
        {
            let len = (size as usize).min(name_buf.len());
            let full_path = String::from_utf16_lossy(&name_buf[..len]);
            let base = full_path
                .rsplit(|c| c == '\\' || c == '/')
                .next()
                .unwrap_or(&full_path);
            base.eq_ignore_ascii_case(expected_exe_lower)
        } else {
            false
        };
        let terminated = if exe_matches {
            TerminateProcess(handle, exit_code) != 0
        } else {
            false
        };
        CloseHandle(handle);
        terminated
    }
}

/// Safely terminates the process with specified PID.
pub fn terminate_process_by_pid(pid: u32, exit_code: u32) -> bool {
    if pid == 0 || pid == 4 {
        return false;
    }
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        if let Ok(mut guard) = MOCK_ROBLOX_PIDS.write() {
            if let Some(ref mut pids) = *guard {
                if let Some(pos) = pids.iter().position(|&p| p == pid) {
                    pids.remove(pos);
                    return true;
                }
            }
        }
        eprintln!(
            "[OxideStrap Test Safety] Guard intercepted attempt to terminate PID {} without mock authorization; aborting call to Win32 TerminateProcess.",
            pid
        );
        return false;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            let res = TerminateProcess(handle, exit_code);
            CloseHandle(handle);
            res != 0
        } else {
            false
        }
    }
}

/// Brings the target Roblox `WINDOWSCLIENT` window (if any) to the foreground, unminimizing if iconic.
pub fn focus_window_by_pid(pid: u32) -> bool {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };
        let wins = find_client_windows_for_pid(pid);
        if wins.is_empty() {
            return false;
        }
        let mut focused = false;
        for (hwnd, iconic, _) in wins {
            ShowWindow(hwnd, if iconic { SW_RESTORE } else { SW_SHOW });
            if SetForegroundWindow(hwnd) != 0 || iconic {
                focused = true;
            }
        }
        focused
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

/// Terminates only the targeted Roblox session PID, removes it from `ActiveServerState`,
/// invalidates the process cache, and releases any bound auto-profile restore tracking for that PID.
pub fn close_session_by_pid(pid: u32) -> bool {
    if pid == 0 || pid == 4 {
        return false;
    }
    let killed = terminate_process_if_exe_matches(pid, "robloxplayerbeta.exe", 0);
    let already_dead = !killed
        && !TEST_SAFETY_GUARD.load(Ordering::SeqCst)
        && !crate::rpc::discord::DiscordRpc::is_process_running(pid);
    if killed || already_dead {
        crate::launcher::server_tracker::ActiveServerState::remove_session(pid);
        invalidate_process_cache();
        let _ = crate::profiles::ProfileManager::release_auto_profile_pid(Some(pid));
    }
    killed
}

struct WindowEnumContext {
    target_pid: u32,
    has_visible: bool,
}

unsafe extern "system" fn enum_windows_proc(
    hwnd: HWND,
    lparam: LPARAM,
) -> windows_sys::Win32::Foundation::BOOL {
    let ctx = &mut *(lparam as *mut WindowEnumContext);
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);

    if pid == ctx.target_pid {
        if IsWindowVisible(hwnd) != 0 {
            // If the window is iconic (minimized to the taskbar), it is an active top-level user window
            if IsIconic(hwnd) != 0 {
                ctx.has_visible = true;
                return 0; // Found active minimized window, abort early
            }
            let mut rect: RECT = std::mem::zeroed();
            GetWindowRect(hwnd, &mut rect);
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width > 30 && height > 30 {
                ctx.has_visible = true;
                return 0; // Found a visible window, abort early
            }
        }
    }

    1 // Continue enumeration
}

/// Checks whether the target process ID currently owns at least one visible top-level GUI window.
pub fn process_has_visible_window(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let mut ctx = WindowEnumContext {
        target_pid: pid,
        has_visible: false,
    };
    unsafe {
        EnumWindows(
            Some(enum_windows_proc),
            &mut ctx as *mut _ as LPARAM,
        );
    }
    ctx.has_visible
}

fn intentional_kill_marker_path() -> std::path::PathBuf {
    crate::config::Paths::state_file()
        .parent()
        .map(|p| p.join(".intentional_kill_ts"))
        .unwrap_or_else(|| crate::config::Paths::oxidestrap_dir().join(".intentional_kill_ts"))
}

fn now_unix_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn is_intentional_kill_timestamp_recent(ts_ms: u128, now_ms: u128, window: Duration) -> bool {
    const MAX_FUTURE_SKEW_MS: u128 = 5_000;
    if ts_ms == 0 || now_ms == 0 {
        return false;
    }
    if ts_ms > now_ms {
        return ts_ms.saturating_sub(now_ms) <= MAX_FUTURE_SKEW_MS;
    }
    now_ms.saturating_sub(ts_ms) <= window.as_millis()
}

/// Records the current UTC unix-ms timestamp in `.intentional_kill_ts` so background crash
/// watchers recognize OxideStrap-initiated kills and avoid false-positive crash reports.
pub fn mark_intentional_roblox_kill() {
    let path = intentional_kill_marker_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, now_unix_millis().to_string());
}

/// Returns `true` iff `.intentional_kill_ts` holds a valid UTC unix-ms timestamp within
/// `window` of `SystemTime::now()` (returns `false` if missing, corrupt, expired, or >5s in future).
pub fn was_intentional_roblox_kill_recent(window: std::time::Duration) -> bool {
    let path = intentional_kill_marker_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(ts_ms) = raw.trim().parse::<u128>() else {
        return false;
    };
    is_intentional_kill_timestamp_recent(ts_ms, now_unix_millis(), window)
}

/// Immediately terminates all active and hanging `RobloxPlayerBeta.exe` and `RobloxCrashHandler.exe` processes.
/// Employs standard Win32 TerminateProcess calls with process scheduler yield, purges transient server state, and resets multi-instance locks.
pub fn kill_roblox_processes() -> usize {
    mark_intentional_roblox_kill();
    let mut killed = 0;
    let mut target_pids = find_roblox_pids();
    target_pids.extend(find_roblox_crash_handler_pids());
    target_pids.sort();
    target_pids.dedup();

    for &pid in &target_pids {
        if terminate_process_by_pid(pid, 0) {
            killed += 1;
        }
    }

    // Give the kernel scheduler time to finish tearing down terminated processes.
    // Retry termination using standard Win32 API if any remain active, without spawning external command utilities.
    for _ in 0..3 {
        let remaining_roblox = find_roblox_pids();
        let remaining_crash = find_roblox_crash_handler_pids();
        if remaining_roblox.is_empty() && remaining_crash.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        for &pid in remaining_roblox.iter().chain(remaining_crash.iter()) {
            let _ = terminate_process_by_pid(pid, 0);
        }
    }

    let final_remaining = find_roblox_pids().len() + find_roblox_crash_handler_pids().len();
    if target_pids.len() > final_remaining {
        killed = target_pids.len() - final_remaining;
    }

    // Reset multi-instance handles cleanly so state is not locked
    set_multi_instance_enabled(false);
    let config = crate::config::AppConfig::load();
    if config.multi_instance_enabled {
        set_multi_instance_enabled(true);
    }

    // Clear active runtime server sessions and invalidate process cache
    crate::launcher::server_tracker::ActiveServerState::clear();
    invalidate_process_cache();

    killed
}

/// Single ToolHelp32 snapshot returning `(roblox_player_pids, crash_handler_pids)` in one pass.
fn collect_roblox_and_crash_pids() -> (Vec<u32>, Vec<u32>) {
    if TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        if let Ok(guard) = MOCK_ROBLOX_PIDS.read() {
            if let Some(ref pids) = *guard {
                return (pids.clone(), pids.clone());
            }
        }
        return (Vec::new(), Vec::new());
    }

    let mut roblox = Vec::new();
    let mut crash = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot != INVALID_HANDLE_VALUE {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

            if Process32FirstW(snapshot, &mut entry) != 0 {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let wide = &entry.szExeFile[..len];
                    if eq_utf16_ascii_case(wide, "robloxplayerbeta.exe") {
                        roblox.push(entry.th32ProcessID);
                    } else if eq_utf16_ascii_case(wide, "robloxcrashhandler.exe") {
                        crash.push(entry.th32ProcessID);
                    }

                    if Process32NextW(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }

            CloseHandle(snapshot);
            return (roblox, crash);
        }
    }

    (
        find_pids_by_exe_k32_fallback("robloxplayerbeta.exe"),
        find_pids_by_exe_k32_fallback("robloxcrashhandler.exe"),
    )
}

/// Scans running Roblox processes for headless orphans (processes that have NO visible window,
/// NO active game session, and have been abandoned for >= 120 seconds).
fn query_process_image_path(pid: u32) -> Option<String> {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut name_buf = [0u16; 512];
        let mut size = name_buf.len() as u32;
        let path = if QueryFullProcessImageNameW(handle, 0, name_buf.as_mut_ptr(), &mut size) != 0
            && size > 0
        {
            Some(String::from_utf16_lossy(&name_buf[..size as usize]))
        } else {
            None
        };
        CloseHandle(handle);
        path
    }
}

fn is_studio_crash_handler(pid: u32, studio_running: bool, studio_dirs: &[std::path::PathBuf]) -> bool {
    if !studio_running {
        return false;
    }
    if let Some(img_path) = query_process_image_path(pid) {
        let lower = img_path.to_ascii_lowercase();
        if lower.contains("studio") {
            return true;
        }
        let p = std::path::Path::new(&img_path);
        if let Some(parent) = p.parent() {
            if studio_dirs.iter().any(|sd| sd == parent) {
                return true;
            }
        }
    }
    false
}

fn query_process_command_line(pid: u32) -> Option<String> {
    if pid == 0 || pid == 4 || TEST_SAFETY_GUARD.load(Ordering::SeqCst) {
        return None;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

        #[repr(C)]
        struct UnicodeString {
            length: u16,
            maximum_length: u16,
            buffer: *mut u16,
        }

        type NtQueryInformationProcessFn = unsafe extern "system" fn(
            process_handle: HANDLE,
            process_information_class: u32,
            process_information: *mut core::ffi::c_void,
            process_information_length: u32,
            return_length: *mut u32,
        ) -> i32;

        const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
        const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

        let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr());
        if ntdll.is_null() {
            return None;
        }
        let proc_addr = GetProcAddress(ntdll, b"NtQueryInformationProcess\0".as_ptr())?;
        let nt_query: NtQueryInformationProcessFn = std::mem::transmute(proc_addr);

        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }

        let mut words = vec![0usize; 512];
        let mut ret_len = 0u32;
        let mut status = nt_query(
            handle,
            PROCESS_COMMAND_LINE_INFORMATION,
            words.as_mut_ptr() as *mut core::ffi::c_void,
            (words.len() * std::mem::size_of::<usize>()) as u32,
            &mut ret_len,
        );
        if status == STATUS_INFO_LENGTH_MISMATCH && ret_len > 0 {
            let word_sz = std::mem::size_of::<usize>();
            let needed_words = (ret_len as usize + word_sz - 1) / word_sz + 4;
            words.resize(needed_words, 0);
            status = nt_query(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION,
                words.as_mut_ptr() as *mut core::ffi::c_void,
                (words.len() * word_sz) as u32,
                &mut ret_len,
            );
        }
        CloseHandle(handle);

        if status < 0 {
            return None;
        }

        let buf_start = words.as_ptr() as usize;
        let buf_end = buf_start + words.len() * std::mem::size_of::<usize>();
        let us = &*(buf_start as *const UnicodeString);
        if us.buffer.is_null() || us.length < 2 {
            return Some(String::new());
        }
        let str_start = us.buffer as usize;
        let char_len = (us.length as usize) / 2;
        let str_end = str_start.saturating_add(char_len.saturating_mul(2));
        if str_start < buf_start || str_end > buf_end {
            return None;
        }
        let slice = std::slice::from_raw_parts(us.buffer, char_len);
        Some(String::from_utf16_lossy(slice))
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Returns true if a process command line carries `--launch-to-tray` (Roblox's
/// background systray mode spawned when clicking the window Close `X` button).
pub fn is_tray_launch_command_line(cmd_line: &str) -> bool {
    cmd_line
        .split(|c: char| c.is_whitespace() || c == '"' || c == '\'')
        .any(|tok| tok.eq_ignore_ascii_case("--launch-to-tray"))
}

/// Queries whether the target PID was launched with `--launch-to-tray` so OxideStrap can
/// terminate systray holdover orphans immediately without attaching watchers or waiting.
pub fn is_tray_launch_process(pid: u32) -> bool {
    query_process_command_line(pid)
        .as_deref()
        .map(is_tray_launch_command_line)
        .unwrap_or(false)
}

#[cfg(test)]
fn should_terminate_orphan_player_process(
    elapsed: Duration,
    min_age: Duration,
    has_visible_window: bool,
    has_active_session: bool,
    has_watcher: bool,
    enforce_on_exit: bool,
) -> bool {
    should_terminate_orphan_player_process_with_mode(
        elapsed,
        min_age,
        has_visible_window,
        has_active_session,
        has_watcher,
        enforce_on_exit,
        false,
    )
}

fn should_terminate_orphan_player_process_with_mode(
    elapsed: Duration,
    min_age: Duration,
    has_visible_window: bool,
    has_active_session: bool,
    has_watcher: bool,
    enforce_on_exit: bool,
    is_tray_mode: bool,
) -> bool {
    if has_visible_window {
        return false;
    }
    if is_tray_mode {
        // `--launch-to-tray` background holdovers spawned when closing Roblox's X button
        // must be cleaned immediately regardless of age, session state, or stray watchers.
        return true;
    }
    if elapsed < min_age {
        return false;
    }
    if enforce_on_exit {
        // On explicit game/client exit, any headless process without a visible window or live watcher
        // is an orphaned background holdover even if a stale session entry has not yet flushed.
        return !has_watcher;
    }
    !has_active_session && !has_watcher
}

fn clean_orphan_roblox_processes_with_age(min_age: Duration, enforce_on_exit: bool) -> usize {
    let (pids, crash_pids) = collect_roblox_and_crash_pids();
    if pids.is_empty() && crash_pids.is_empty() {
        return 0;
    }

    let mut cleaned = 0;
    let mut killed_roblox = 0;

    if !pids.is_empty() {
        let active_pids: Vec<u32> = crate::launcher::server_tracker::ActiveServerState::get_active_sessions()
            .into_iter()
            .map(|s| s.pid)
            .collect();

        for pid in &pids {
            let has_visible = process_has_visible_window(*pid);
            if has_visible {
                continue;
            }
            if is_tray_launch_process(*pid) {
                eprintln!(
                    "[OxideStrap] Cleaned Roblox `--launch-to-tray` orphan process (PID {}, enforce_exit={})",
                    pid, enforce_on_exit
                );
                if terminate_process_by_pid(*pid, 0) {
                    cleaned += 1;
                    killed_roblox += 1;
                }
                continue;
            }

            let has_active_session = active_pids.contains(pid);
            let has_watcher = is_watcher_running(*pid);

            if let Some(creation_time) = crate::rpc::discord::DiscordRpc::get_process_creation_time(*pid) {
                if let Ok(elapsed) = std::time::SystemTime::now().duration_since(creation_time) {
                    if should_terminate_orphan_player_process_with_mode(
                        elapsed,
                        min_age,
                        false,
                        has_active_session,
                        has_watcher,
                        enforce_on_exit,
                        false,
                    ) {
                        eprintln!(
                            "[OxideStrap] Cleaned abandoned headless Roblox zombie process (PID {}, running for {:?}, enforce_exit={})",
                            pid, elapsed, enforce_on_exit
                        );
                        if terminate_process_by_pid(*pid, 0) {
                            cleaned += 1;
                            killed_roblox += 1;
                        }
                    }
                }
            }
        }
    }

    // Only clean up non-Studio RobloxCrashHandler.exe processes once NO RobloxPlayerBeta remains.
    // RobloxStudioBeta.exe (and its own crash handler) must never be touched.
    if pids.len() == killed_roblox && !crash_pids.is_empty() {
        cleaned += terminate_non_studio_crash_handlers(&crash_pids);
    }

    if cleaned > 0 {
        invalidate_process_cache();
        if !is_roblox_running() {
            set_multi_instance_enabled(false);
            let config = crate::config::AppConfig::load();
            if config.multi_instance_enabled {
                set_multi_instance_enabled(true);
            }
        }
    }
    cleaned
}

fn terminate_non_studio_crash_handlers_with_studio(
    crash_pids: &[u32],
    studio_running: bool,
) -> usize {
    if crash_pids.is_empty() {
        return 0;
    }
    let studio_dirs = if studio_running {
        crate::launcher::updater::RobloxUpdater::get_all_installed_studio_dirs()
    } else {
        Vec::new()
    };
    let mut terminated = 0;
    for &pid in crash_pids {
        if is_studio_crash_handler(pid, studio_running, &studio_dirs) {
            continue;
        }
        if terminate_process_by_pid(pid, 0) {
            terminated += 1;
        }
    }
    terminated
}

fn terminate_non_studio_crash_handlers(crash_pids: &[u32]) -> usize {
    if crash_pids.is_empty() {
        return 0;
    }
    let studio_running = !find_roblox_studio_pids().is_empty();
    terminate_non_studio_crash_handlers_with_studio(crash_pids, studio_running)
}

/// Synchronously clears `--launch-to-tray` holdovers and >=20s abandoned zombies before spawning
/// a new `RobloxPlayerBeta.exe`, without toggling `ROBLOX_singletonMutex`/`ROBLOX_singletonEvent`.
/// Runs a SINGLE `CreateToolhelp32Snapshot` and populates `PROCESS_CACHE` with the surviving
/// `RobloxPlayerBeta.exe` PIDs so subsequent `is_roblox_running()` / `get_cached_roblox_pids()`
/// calls within cache TTL avoid extra kernel snapshots.
/// Returns `(cleaned_count, remaining_roblox_player_count)`.
pub fn clean_tray_holdover_processes_before_launch_with_remaining() -> (usize, usize) {
    let (pids, studio_pids, crash_pids) = find_player_studio_and_crash_pids_single_snapshot();
    if pids.is_empty() && crash_pids.is_empty() {
        return (0, 0);
    }

    let mut cleaned = 0usize;
    let mut surviving_pids: Vec<u32> = Vec::with_capacity(pids.len());
    let active_pids: std::collections::HashSet<u32> = if pids.is_empty() {
        std::collections::HashSet::new()
    } else {
        crate::launcher::server_tracker::ActiveServerState::get_active_sessions()
            .into_iter()
            .map(|s| s.pid)
            .collect()
    };

    for &pid in &pids {
        let has_visible = process_has_visible_window(pid);
        if has_visible {
            surviving_pids.push(pid);
            continue;
        }
        if is_tray_launch_process(pid) {
            eprintln!(
                "[OxideStrap] Cleaned pre-launch `--launch-to-tray` holdover process (PID {})",
                pid
            );
            if terminate_process_by_pid(pid, 0) {
                cleaned += 1;
                continue;
            }
            surviving_pids.push(pid);
            continue;
        }

        let has_active_session = active_pids.contains(&pid);
        let has_watcher = is_watcher_running(pid);
        let mut terminated = false;
        if let Some(creation_time) = crate::rpc::discord::DiscordRpc::get_process_creation_time(pid) {
            if let Ok(elapsed) = std::time::SystemTime::now().duration_since(creation_time) {
                if should_terminate_orphan_player_process_with_mode(
                    elapsed,
                    Duration::from_secs(20),
                    false,
                    has_active_session,
                    has_watcher,
                    false,
                    false,
                ) {
                    eprintln!(
                        "[OxideStrap] Cleaned abandoned pre-launch zombie process (PID {}, age {:?})",
                        pid, elapsed
                    );
                    if terminate_process_by_pid(pid, 0) {
                        cleaned += 1;
                        terminated = true;
                    }
                }
            }
        }
        if !terminated {
            surviving_pids.push(pid);
        }
    }

    if surviving_pids.is_empty() && !crash_pids.is_empty() {
        cleaned += terminate_non_studio_crash_handlers_with_studio(
            &crash_pids,
            !studio_pids.is_empty(),
        );
    }

    let remaining = surviving_pids.len();
    if let Ok(mut guard) = PROCESS_CACHE.lock() {
        *guard = Some((Instant::now(), surviving_pids));
    }
    (cleaned, remaining)
}

/// Synchronously clears `--launch-to-tray` holdovers and >=20s abandoned zombies before spawning
/// a new `RobloxPlayerBeta.exe`, without toggling `ROBLOX_singletonMutex`/`ROBLOX_singletonEvent`.
#[allow(dead_code)]
pub fn clean_tray_holdover_processes_before_launch() -> usize {
    clean_tray_holdover_processes_before_launch_with_remaining().0
}

/// Scans for abandoned headless `RobloxPlayerBeta.exe` processes during periodic ticks
/// (older than 20s with no visible window and no active watcher/session).
/// Also cleans up orphan non-Studio `RobloxCrashHandler.exe` processes when no RobloxPlayerBeta is running.
pub fn clean_orphan_roblox_zombies() -> usize {
    clean_orphan_roblox_processes_with_age(Duration::from_secs(20), false)
}

/// Immediately enforces cleanup of headless orphan `RobloxPlayerBeta.exe` and non-Studio
/// `RobloxCrashHandler.exe` processes when a Roblox client session exits.
/// Visible or minimized active Player windows (multi-instance) and Roblox Studio are never harmed.
pub fn enforce_clean_orphan_roblox_on_exit() -> usize {
    invalidate_process_cache();
    clean_orphan_roblox_processes_with_age(Duration::from_secs(8), true)
}

/// Returns `true` if a `RobloxCrashHandler.exe` command line belongs specifically to Roblox Player
/// (`--crashCounter Win-ROBLOXPlayer-Crash`) and NOT Roblox Studio.
pub fn is_player_crash_handler_cmdline(cmd_line: &str) -> bool {
    let lower = cmd_line.to_ascii_lowercase();
    lower.contains("win-robloxplayer-crash") && !lower.contains("studio")
}

/// Safely terminates the `RobloxCrashHandler.exe` child process owned by `player_pid` after
/// Roblox Player has completed its mandatory `~0.23s` startup Crashpad handshake.
/// Strictly protects Roblox Studio's crash handler and any freshly booting sibling Player instance.
pub fn terminate_child_crash_handler_for_player(player_pid: u32) -> usize {
    if player_pid == 0
        || player_pid == 4
        || TEST_SAFETY_GUARD.load(Ordering::SeqCst)
        || crate::launcher::gpu_driver::is_test_harness_active()
    {
        return 0;
    }

    let mut candidates: Vec<(u32, u32)> = Vec::new();
    #[cfg(windows)]
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if !snapshot.is_null() && snapshot != INVALID_HANDLE_VALUE {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snapshot, &mut entry) != 0 {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    if eq_utf16_ascii_case(&entry.szExeFile[..len], "robloxcrashhandler.exe") {
                        candidates.push((entry.th32ProcessID, entry.th32ParentProcessID));
                    }
                    if Process32NextW(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snapshot);
        }
    }

    if candidates.is_empty() {
        return 0;
    }

    let studio_running = !find_roblox_studio_pids().is_empty();
    let studio_dirs = if studio_running {
        crate::launcher::updater::RobloxUpdater::get_all_installed_studio_dirs()
    } else {
        Vec::new()
    };

    let mut terminated = 0usize;
    for (pid, parent_pid) in candidates {
        if is_studio_crash_handler(pid, studio_running, &studio_dirs) {
            continue;
        }
        let is_direct_child = parent_pid == player_pid;
        let is_mature_player_handler = if !is_direct_child {
            let cmd_ok = query_process_command_line(pid)
                .map(|c| is_player_crash_handler_cmdline(&c))
                .unwrap_or(false);
            let age_ok = crate::rpc::discord::DiscordRpc::get_process_creation_time(pid)
                .and_then(|t| std::time::SystemTime::now().duration_since(t).ok())
                .map(|age| age >= Duration::from_secs(3))
                .unwrap_or(false);
            cmd_ok && age_ok
        } else {
            false
        };

        if (is_direct_child || is_mature_player_handler) && terminate_process_by_pid(pid, 0) {
            terminated += 1;
        }
    }
    terminated
}

/// Terminates orphan non-Studio `RobloxCrashHandler.exe` processes only when no
/// `RobloxPlayerBeta.exe` process is currently running or starting up.
pub fn kill_orphan_crash_handler_processes() -> usize {
    invalidate_process_cache();
    let (pids, crash_pids) = collect_roblox_and_crash_pids();
    if !pids.is_empty() || crash_pids.is_empty() {
        return 0;
    }
    terminate_non_studio_crash_handlers(&crash_pids)
}

/// Terminates all currently active `RobloxCrashHandler.exe` processes.
#[allow(dead_code)]
pub fn kill_crash_handler_processes() -> usize {
    let mut terminated = 0;
    for pid in find_roblox_crash_handler_pids() {
        if terminate_process_by_pid(pid, 0) {
            terminated += 1;
        }
    }
    terminated
}

/// Configures `RobloxCrashHandler.exe` in the specified Roblox version directory.
/// IMPORTANT: `RobloxPlayerBeta.exe` performs a mandatory startup check (`[FLog::CrashReportLog]`)
/// at ~0.23s into boot and throws `std::runtime_error("Failed to initialize crash reporter")`
/// (`CrashReportError: INVAID_HANDLER_PATH`) if `RobloxCrashHandler.exe` is missing or renamed on disk.
/// Therefore, this function ALWAYS ensures `RobloxCrashHandler.exe` is intact on disk (restoring any
/// `.disabled` backup), and when `disable` is true, terminates active `RobloxCrashHandler.exe`
/// child processes after startup.
pub fn configure_crash_handler(version_dir: &Path, _disable: bool) -> std::io::Result<()> {
    let target = version_dir.join("RobloxCrashHandler.exe");
    let disabled = version_dir.join("RobloxCrashHandler.exe.disabled");

    let remove_readonly = |path: &Path| {
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.permissions().readonly() {
                let mut perms = meta.permissions();
                perms.set_readonly(false);
                let _ = std::fs::set_permissions(path, perms);
            }
        }
    };

    // Always restore any previously renamed `.disabled` binary so RobloxPlayerBeta.exe
    // never fails its startup `CrashReportLog` check (`INVAID_HANDLER_PATH`).
    if disabled.is_file() {
        remove_readonly(&disabled);
        let mut last_err: Option<std::io::Error> = None;
        for _ in 0..5 {
            if !target.exists() {
                match std::fs::rename(&disabled, &target) {
                    Ok(()) => {
                        last_err = None;
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            } else {
                match std::fs::remove_file(&disabled) {
                    Ok(()) => {
                        last_err = None;
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if disabled.is_file() && !target.exists() {
            return Err(last_err.unwrap_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "Failed to restore RobloxCrashHandler.exe from RobloxCrashHandler.exe.disabled",
                )
            }));
        }
    }

    Ok(())
}

/// Applies crash handler configuration immediately across all installed Roblox client versions.
pub fn configure_crash_handler_for_installed(disable: bool) -> std::io::Result<()> {
    if crate::launcher::gpu_driver::is_test_harness_active()
        && !crate::config::Paths::has_test_roblox_versions_dir()
    {
        return Ok(());
    }
    let dirs = crate::launcher::updater::RobloxUpdater::get_all_installed_version_dirs();
    if dirs.is_empty() {
        if let Some((_, version_dir)) = crate::launcher::updater::RobloxUpdater::get_installed_version_fast() {
            configure_crash_handler(&version_dir, disable)?;
        }
    } else {
        for version_dir in dirs {
            let _ = configure_crash_handler(&version_dir, disable);
        }
    }
    if disable && !is_roblox_running() {
        let _ = kill_orphan_crash_handler_processes();
    }
    Ok(())
}

/// Visibility state of a top-level application window on the Windows desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowVisibilityState {
    Visible,
    FullyOccluded,
}

#[derive(Default)]
struct OcclusionScratch {
    #[allow(dead_code)]
    occluders: Vec<[i32; 4]>,
    remaining: Vec<[i32; 4]>,
    next: Vec<[i32; 4]>,
}

thread_local! {
    static OCCLUSION_SCRATCH: std::cell::RefCell<OcclusionScratch> =
        std::cell::RefCell::new(OcclusionScratch::default());
}

/// Exact 2D axis-aligned rectangle subtraction using caller-owned scratch buffers so hot
/// 150ms Z-order occlusion probes perform zero per-tick heap allocations.
fn is_rect_fully_covered_with_scratch(
    target: [i32; 4],
    occluders: &[[i32; 4]],
    remaining: &mut Vec<[i32; 4]>,
    next: &mut Vec<[i32; 4]>,
) -> bool {
    const MAX_FRAGMENTS: usize = 64;
    if target[0] >= target[2] || target[1] >= target[3] {
        return true;
    }

    remaining.clear();
    remaining.push(target);

    for &occ in occluders {
        if remaining.is_empty() {
            return true;
        }
        if occ[0] >= occ[2] || occ[1] >= occ[3] {
            continue;
        }
        if occ[2] <= target[0]
            || occ[0] >= target[2]
            || occ[3] <= target[1]
            || occ[1] >= target[3]
        {
            continue;
        }

        next.clear();
        for &r in remaining.iter() {
            let ix0 = r[0].max(occ[0]);
            let iy0 = r[1].max(occ[1]);
            let ix1 = r[2].min(occ[2]);
            let iy1 = r[3].min(occ[3]);

            if ix0 >= ix1 || iy0 >= iy1 {
                next.push(r);
                continue;
            }

            // Split the uncovered portion of `r` into up to 4 non-overlapping strips:
            // Top strip
            if iy0 > r[1] {
                next.push([r[0], r[1], r[2], iy0]);
            }
            // Bottom strip
            if iy1 < r[3] {
                next.push([r[0], iy1, r[2], r[3]]);
            }
            // Left middle strip
            if ix0 > r[0] {
                next.push([r[0], iy0, ix0, iy1]);
            }
            // Right middle strip
            if ix1 < r[2] {
                next.push([ix1, iy0, r[2], iy1]);
            }

            if next.len() > MAX_FRAGMENTS {
                // Conservative fallback under extreme fragmentation: keep rendering as Visible.
                return false;
            }
        }
        std::mem::swap(remaining, next);
    }

    remaining.is_empty()
}

/// Exact 2D axis-aligned rectangle subtraction: returns `true` iff 100% of `target`
/// (`[left, top, right, bottom]`) is covered by the union of `occluders`.
/// Caps intermediate fragment count at 64 so pathological overlapping window stacks never blow up
/// (conservatively returning `false` / visible if the cap would be exceeded).
#[allow(dead_code)]
pub fn is_rect_fully_covered(target: [i32; 4], occluders: &[[i32; 4]]) -> bool {
    OCCLUSION_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        let OcclusionScratch {
            remaining, next, ..
        } = &mut *scratch;
        is_rect_fully_covered_with_scratch(target, occluders, remaining, next)
    })
}

/// Finds the largest visible top-level window belonging to the current process (`GetCurrentProcessId()`),
/// returning `0` in test harness mode or when no window exists yet.
pub fn find_current_process_main_hwnd() -> isize {
    if cfg!(test)
        || is_test_safety_guard_active()
        || crate::launcher::gpu_driver::is_test_harness_active()
    {
        return 0;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::BOOL;
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongW, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        };

        struct MainHwndSearch {
            pid: u32,
            best_hwnd: isize,
            best_area: i64,
            fallback_iconic: isize,
        }

        unsafe extern "system" fn enum_main_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam as *mut MainHwndSearch);
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut w_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut w_pid);
            if w_pid != ctx.pid {
                return 1;
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            // Ignore click-through layered overlay windows (HUD/cursor overlays)
            if (ex & WS_EX_TRANSPARENT) != 0 && (ex & WS_EX_LAYERED) != 0 {
                return 1;
            }
            if IsIconic(hwnd) != 0 {
                if ctx.fallback_iconic == 0 && (ex & WS_EX_TOOLWINDOW) == 0 {
                    ctx.fallback_iconic = hwnd as isize;
                }
                return 1;
            }
            let mut rc: RECT = std::mem::zeroed();
            if GetWindowRect(hwnd, &mut rc) != 0 {
                let w = (rc.right as i64).saturating_sub(rc.left as i64);
                let h = (rc.bottom as i64).saturating_sub(rc.top as i64);
                if w > 0 && h > 0 {
                    let area = w.saturating_mul(h);
                    if area > ctx.best_area {
                        ctx.best_area = area;
                        ctx.best_hwnd = hwnd as isize;
                    }
                }
            }
            1
        }

        let mut ctx = MainHwndSearch {
            pid: GetCurrentProcessId(),
            best_hwnd: 0,
            best_area: 0,
            fallback_iconic: 0,
        };
        let _ = EnumWindows(Some(enum_main_cb), &mut ctx as *mut MainHwndSearch as LPARAM);
        if ctx.best_hwnd != 0 {
            ctx.best_hwnd
        } else {
            ctx.fallback_iconic
        }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

#[cfg(windows)]
unsafe fn query_dwm_or_window_rect(hwnd: HWND) -> Option<[i32; 4]> {
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    let mut rc: RECT = std::mem::zeroed();
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS as u32,
        &mut rc as *mut RECT as *mut core::ffi::c_void,
        std::mem::size_of::<RECT>() as u32,
    ) == 0
    {
        return Some([rc.left, rc.top, rc.right, rc.bottom]);
    }
    if GetWindowRect(hwnd, &mut rc) != 0 {
        return Some([rc.left, rc.top, rc.right, rc.bottom]);
    }
    None
}

#[cfg(windows)]
unsafe fn is_hwnd_dwm_cloaked(hwnd: HWND) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    let mut cloaked: u32 = 0;
    DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        &mut cloaked as *mut u32 as *mut core::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    ) == 0
        && cloaked != 0
}

/// Exact Win32 Z-order occlusion detector for a top-level `HWND`.
/// Returns `WindowVisibilityState::FullyOccluded` iff the window is minimized, hidden, cloaked
/// (e.g. on another Virtual Desktop), off-screen, or 100% covered by opaque higher-Z windows.
/// Any single visible pixel (unfocused side-by-side, half-covered, 99% covered) returns `Visible`.
pub fn probe_hwnd_visibility(hwnd: isize) -> WindowVisibilityState {
    if hwnd == 0
        || cfg!(test)
        || is_test_safety_guard_active()
        || crate::launcher::gpu_driver::is_test_harness_active()
    {
        return WindowVisibilityState::Visible;
    }

    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Graphics::Gdi::{GetWindowRgnBox, COMPLEXREGION, NULLREGION};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetLayeredWindowAttributes, GetSystemMetrics, GetWindow, GetWindowLongW, GWL_EXSTYLE,
            GW_HWNDPREV, LWA_ALPHA, LWA_COLORKEY, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP,
            WS_EX_TRANSPARENT,
        };

        let raw = hwnd as HWND;
        if IsWindow(raw) == 0 {
            return WindowVisibilityState::Visible;
        }
        if IsIconic(raw) != 0 || IsWindowVisible(raw) == 0 {
            return WindowVisibilityState::FullyOccluded;
        }
        if is_hwnd_dwm_cloaked(raw) {
            return WindowVisibilityState::FullyOccluded;
        }

        let Some(self_raw_rect) = query_dwm_or_window_rect(raw) else {
            return WindowVisibilityState::Visible;
        };

        // Clip target rect to the Windows virtual desktop so off-screen overhang doesn't fake visibility
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let target_rect = if vw > 0 && vh > 0 {
            [
                self_raw_rect[0].max(vx),
                self_raw_rect[1].max(vy),
                self_raw_rect[2].min(vx.saturating_add(vw)),
                self_raw_rect[3].min(vy.saturating_add(vh)),
            ]
        } else {
            self_raw_rect
        };
        if target_rect[0] >= target_rect[2] || target_rect[1] >= target_rect[3] {
            return WindowVisibilityState::FullyOccluded;
        }

        OCCLUSION_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let OcclusionScratch {
                occluders,
                remaining,
                next,
            } = &mut *scratch;
            occluders.clear();
            let mut prev = GetWindow(raw, GW_HWNDPREV);
            let mut steps = 0u32;

            while !prev.is_null() && steps < 512 {
                steps += 1;
                if IsWindowVisible(prev) != 0
                    && IsIconic(prev) == 0
                    && !is_hwnd_dwm_cloaked(prev)
                {
                    let ex = GetWindowLongW(prev, GWL_EXSTYLE) as u32;
                    // Skip click-through windows and DirectComposition/UWP WS_EX_NOREDIRECTIONBITMAP overlays
                    let mut skip_transparent =
                        (ex & WS_EX_TRANSPARENT) != 0 || (ex & WS_EX_NOREDIRECTIONBITMAP) != 0;

                    if !skip_transparent && (ex & WS_EX_LAYERED) != 0 {
                        let mut alpha: u8 = 0;
                        let mut flags: u32 = 0;
                        let ok = GetLayeredWindowAttributes(
                            prev,
                            std::ptr::null_mut(),
                            &mut alpha,
                            &mut flags,
                        );
                        // Skip UpdateLayeredWindow (ok == 0), colorkey holes, non-alpha layered, or alpha < 250
                        if ok == 0
                            || (flags & LWA_COLORKEY) != 0
                            || (flags & LWA_ALPHA) == 0
                            || alpha < 250
                        {
                            skip_transparent = true;
                        }
                    }

                    // Conservatively skip shaped/non-rectangular windows (complex or empty window region)
                    if !skip_transparent {
                        let mut rgn_rc: RECT = std::mem::zeroed();
                        let rgn_type = GetWindowRgnBox(prev, &mut rgn_rc);
                        if rgn_type == COMPLEXREGION || rgn_type == NULLREGION {
                            skip_transparent = true;
                        }
                    }

                    if !skip_transparent {
                        if let Some(occ) = query_dwm_or_window_rect(prev) {
                            if occ[0] < occ[2]
                                && occ[1] < occ[3]
                                && occ[2] > target_rect[0]
                                && occ[0] < target_rect[2]
                                && occ[3] > target_rect[1]
                                && occ[1] < target_rect[3]
                            {
                                // Fast-path: single opaque window covers 100% of target_rect
                                if occ[0] <= target_rect[0]
                                    && occ[1] <= target_rect[1]
                                    && occ[2] >= target_rect[2]
                                    && occ[3] >= target_rect[3]
                                {
                                    return WindowVisibilityState::FullyOccluded;
                                }
                                occluders.push(occ);
                            }
                        }
                    }
                }
                prev = GetWindow(prev, GW_HWNDPREV);
            }

            if is_rect_fully_covered_with_scratch(target_rect, occluders, remaining, next) {
                WindowVisibilityState::FullyOccluded
            } else {
                WindowVisibilityState::Visible
            }
        })
    }
    #[cfg(not(windows))]
    {
        WindowVisibilityState::Visible
    }
}

static DISPLAY_POWER_ON_GENERATION: AtomicU64 = AtomicU64::new(0);
#[cfg(windows)]
static DISPLAY_POWER_WATCHER_STARTED: OnceLock<()> = OnceLock::new();
#[cfg(windows)]
static LAST_CONSOLE_DISPLAY_STATE: AtomicU8 = AtomicU8::new(u8::MAX);

/// Pure state-transition detector for `GUID_CONSOLE_DISPLAY_STATE` (`0` = Off, `1` = On, `2` = Dimmed).
/// Returns `true` strictly when display state transitions from `0` (Off) or `2` (Dimmed) -> `1` (On),
/// ignoring the initial `1` event delivered upon `RegisterPowerSettingNotification`.
pub(crate) fn record_display_power_state_transition(
    last_state: &mut Option<u8>,
    new_state: u8,
) -> bool {
    let prev = *last_state;
    *last_state = Some(new_state);
    matches!(prev, Some(0) | Some(2)) && new_state == 1
}

#[cfg(windows)]
fn run_display_power_on_message_loop() {
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleA, GetModuleHandleW, GetProcAddress,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        RegisterClassExW, TranslateMessage, DEVICE_NOTIFY_WINDOW_HANDLE, HWND_MESSAGE, MSG,
        PBT_POWERSETTINGCHANGE, WM_POWERBROADCAST, WNDCLASSEXW,
    };

    const GUID_CONSOLE_DISPLAY_STATE: GUID = GUID {
        data1: 0x6fe6_9556,
        data2: 0x704a,
        data3: 0x47a0,
        data4: [0x8f, 0x24, 0xc2, 0x8d, 0x93, 0x6f, 0xda, 0x47],
    };

    #[repr(C)]
    struct PowerBroadcastSetting {
        power_setting: GUID,
        data_length: u32,
        data: [u8; 1],
    }

    #[inline]
    fn guid_eq(a: &GUID, b: &GUID) -> bool {
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    }

    unsafe extern "system" fn display_power_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_POWERBROADCAST
            && wparam == PBT_POWERSETTINGCHANGE as WPARAM
            && lparam != 0
        {
            let setting = &*(lparam as *const PowerBroadcastSetting);
            if setting.data_length >= 1
                && guid_eq(&setting.power_setting, &GUID_CONSOLE_DISPLAY_STATE)
            {
                let new_state = setting.data[0];
                let prev_raw = LAST_CONSOLE_DISPLAY_STATE.swap(new_state, Ordering::AcqRel);
                let mut prev_opt = if prev_raw == u8::MAX {
                    None
                } else {
                    Some(prev_raw)
                };
                if record_display_power_state_transition(&mut prev_opt, new_state) {
                    DISPLAY_POWER_ON_GENERATION.fetch_add(1, Ordering::Release);
                }
                return 1;
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    type RegisterPowerSettingNotificationFn = unsafe extern "system" fn(
        h_recipient: HANDLE,
        power_setting_guid: *const GUID,
        flags: u32,
    ) -> HANDLE;
    type UnregisterPowerSettingNotificationFn =
        unsafe extern "system" fn(handle: HANDLE) -> i32;

    unsafe {
        let user32 = GetModuleHandleA(b"user32.dll\0".as_ptr());
        if user32.is_null() {
            return;
        }
        let Some(p_reg) = GetProcAddress(user32, b"RegisterPowerSettingNotification\0".as_ptr())
        else {
            return;
        };
        let register_power: RegisterPowerSettingNotificationFn = std::mem::transmute(p_reg);
        let unregister_power: Option<UnregisterPowerSettingNotificationFn> =
            GetProcAddress(user32, b"UnregisterPowerSettingNotification\0".as_ptr())
                .map(|p| std::mem::transmute(p));

        let class_w: Vec<u16> = "OxideStrapDisplayPowerWatcher\0".encode_utf16().collect();
        let title_w: Vec<u16> = "OxideStrapDisplayPower\0".encode_utf16().collect();
        let hinstance = GetModuleHandleW(std::ptr::null());

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(display_power_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_w.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        let _ = RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_w.as_ptr(),
            title_w.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }

        let reg_handle = register_power(
            hwnd as HANDLE,
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );
        if reg_handle.is_null() {
            let _ = DestroyWindow(hwnd);
            return;
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(unreg) = unregister_power {
            let _ = unreg(reg_handle);
        }
        let _ = DestroyWindow(hwnd);
    }
}

/// Starts (once per process) a lightweight Win32 message-only display power-on listener that
/// increments the returned generation counter whenever the console display wakes from Off (`0`)
/// or Dimmed (`2`) -> On (`1`). Returns a static zero counter without spawning any thread in tests.
pub fn start_display_power_on_watcher() -> &'static AtomicU64 {
    if cfg!(test)
        || is_test_safety_guard_active()
        || crate::launcher::gpu_driver::is_test_harness_active()
    {
        return &DISPLAY_POWER_ON_GENERATION;
    }
    #[cfg(windows)]
    {
        DISPLAY_POWER_WATCHER_STARTED.get_or_init(|| {
            let _ = std::thread::Builder::new()
                .name("oxidestrap-display-power".to_string())
                .spawn(run_display_power_on_message_loop);
        });
    }
    &DISPLAY_POWER_ON_GENERATION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_roblox_pids_does_not_panic() {
        let _lock = acquire_process_test_lock();
        let pids = find_roblox_pids();
        let running_uncached = is_roblox_running_uncached();
        assert_eq!(!pids.is_empty(), running_uncached);
        let _ = is_roblox_running();
    }

    #[test]
    fn test_player_crash_handler_cmdline_filter_and_safety_guard() {
        assert!(is_player_crash_handler_cmdline(
            r#""RobloxCrashHandler.exe" --no-rate-limit --crashCounter Win-ROBLOXPlayer-Crash --url=https://upload.crashes.rbxinfra.com"#
        ));
        assert!(!is_player_crash_handler_cmdline(
            r#""RobloxCrashHandler.exe" --crashCounter Win-ROBLOXStudio-Crash"#
        ));
        assert!(!is_player_crash_handler_cmdline(""));

        let _guard = ProcessTestGuard::acquire();
        assert_eq!(terminate_child_crash_handler_for_player(12345), 0);
        assert_eq!(terminate_child_crash_handler_for_player(0), 0);
    }

    #[test]
    fn test_k32_fallback_does_not_panic() {
        let pids = find_roblox_pids_k32_fallback();
        println!("K32 fallback returned {} pids", pids.len());
    }

    #[test]
    fn test_process_cache_invalidation() {
        let _lock = acquire_process_test_lock();
        if let Ok(mut guard) = PROCESS_CACHE.lock() {
            *guard = Some((Instant::now(), vec![999_999]));
        }
        let gen_before = PROCESS_CACHE_GENERATION.load(std::sync::atomic::Ordering::SeqCst);
        invalidate_process_cache();
        let gen_after = PROCESS_CACHE_GENERATION.load(std::sync::atomic::Ordering::SeqCst);
        assert!(gen_after > gen_before);
        if let Ok(guard) = PROCESS_CACHE.lock() {
            // Even if another thread concurrently ran `get_cached_roblox_pids()`, the sentinel entry must be gone
            assert!(guard
                .as_ref()
                .map_or(true, |(_, pids)| pids.as_slice() != [999_999]));
        }
    }

    #[test]
    fn test_watcher_lock_mutex_lifecycle() {
        let test_pid = 987654321;
        assert!(!is_watcher_running(test_pid));

        let lock1 = acquire_watcher_lock(test_pid);
        assert!(lock1.is_some(), "First acquire should succeed");
        assert!(is_watcher_running(test_pid));

        let lock2 = acquire_watcher_lock(test_pid);
        assert!(lock2.is_none(), "Second acquire must return None while locked");

        if let Some(h) = lock1 {
            unsafe {
                CloseHandle(h);
            }
        }

        assert!(!is_watcher_running(test_pid));
    }

    #[test]
    fn test_multi_instance_mutex_lifecycle() {
        let _guard = ProcessTestGuard::acquire();
        struct MultiReset;
        impl Drop for MultiReset {
            fn drop(&mut self) {
                set_multi_instance_enabled(false);
            }
        }
        let _reset = MultiReset;

        set_multi_instance_enabled(false);
        assert!(!is_multi_instance_active());

        set_multi_instance_enabled(true);
        assert!(is_multi_instance_active());

        set_multi_instance_enabled(false);
        assert!(!is_multi_instance_active());
    }


    #[test]
    fn test_process_has_visible_window_does_not_panic() {
        let current_pid = std::process::id();
        let _ = process_has_visible_window(current_pid);
        let _ = process_has_visible_window(0);
        let _ = process_has_visible_window(999999999);
    }

    #[test]
    fn test_terminate_process_invalid_pid_safe() {
        assert!(!terminate_process_by_pid(0, 0));
        assert!(!terminate_process_by_pid(4, 0));
        assert!(!terminate_process_by_pid(999999999, 0));
    }

    #[test]
    fn test_clean_orphan_roblox_zombies_does_not_panic() {
        let _guard = ProcessTestGuard::acquire_with_safety_guard();
        let cleaned = clean_orphan_roblox_zombies();
        let enforced = enforce_clean_orphan_roblox_on_exit();
        println!("Cleaned orphan zombies: {}, enforced: {}", cleaned, enforced);
    }

    #[test]
    fn test_should_terminate_orphan_player_process_guards_active_and_visible() {
        // Visible or minimized active window is never terminated
        assert!(!should_terminate_orphan_player_process(
            Duration::from_secs(300),
            Duration::from_secs(3),
            true,
            false,
            false,
            true,
        ));
        // Newly spawned headless process (< min_age) is protected during startup
        assert!(!should_terminate_orphan_player_process(
            Duration::from_secs(1),
            Duration::from_secs(3),
            false,
            false,
            false,
            true,
        ));
        // Live watcher protects process
        assert!(!should_terminate_orphan_player_process(
            Duration::from_secs(60),
            Duration::from_secs(3),
            false,
            true,
            true,
            true,
        ));
        // Periodic sweep skips headless process if session still active
        assert!(!should_terminate_orphan_player_process(
            Duration::from_secs(30),
            Duration::from_secs(20),
            false,
            true,
            false,
            false,
        ));
        // Enforce-on-exit cleans headless orphan without watcher even if session record remained
        assert!(should_terminate_orphan_player_process(
            Duration::from_secs(10),
            Duration::from_secs(3),
            false,
            true,
            false,
            true,
        ));
        // Periodic sweep cleans headless process >= 20s with no session/watcher
        assert!(should_terminate_orphan_player_process(
            Duration::from_secs(25),
            Duration::from_secs(20),
            false,
            false,
            false,
            false,
        ));
    }

    #[test]
    fn test_tray_launch_command_line_detection_and_immediate_orphan_cleanup() {
        assert!(is_tray_launch_command_line(
            r#""C:\Users\Admin\AppData\Local\Roblox\Versions\version-4ea\RobloxPlayerBeta.exe" --launch-to-tray"#
        ));
        assert!(is_tray_launch_command_line(
            r#"C:\Roblox\RobloxPlayerBeta.exe --LAUNCH-TO-TRAY --app"#
        ));
        assert!(!is_tray_launch_command_line(
            r#""C:\Roblox\RobloxPlayerBeta.exe" roblox://experiences/start?placeId=12345"#
        ));

        // `--launch-to-tray` without a visible window is terminated immediately regardless of age/watcher/session
        assert!(should_terminate_orphan_player_process_with_mode(
            Duration::from_millis(50),
            Duration::from_secs(20),
            false,
            true,
            true,
            false,
            true,
        ));
        // Visible/minimized window still takes precedence and protects active user windows
        assert!(!should_terminate_orphan_player_process_with_mode(
            Duration::from_secs(120),
            Duration::from_secs(3),
            true,
            false,
            false,
            true,
            true,
        ));

        // Live command-line query reads current test binary without panicking and respects safety guard
        let _guard = ProcessTestGuard::acquire();
        set_test_safety_guard(false);
        let self_cmd = query_process_command_line(std::process::id());
        assert!(
            self_cmd.as_deref().map(|s| !s.is_empty()).unwrap_or(false),
            "NtQueryInformationProcess should read non-empty command line for current process"
        );
        set_test_safety_guard(true);
        assert_eq!(query_process_command_line(std::process::id()), None);
        assert!(!is_tray_launch_process(std::process::id()));
    }

    #[test]
    fn test_test_safety_guard_prevents_unauthorized_termination() {
        let _guard = ProcessTestGuard::acquire_with_safety_guard();
        set_mock_roblox_pids(Some(vec![88881, 88882]));

        // Mock authorized PIDs can be simulated as terminated
        assert!(terminate_process_by_pid(88881, 0));
        // Already terminated, so second call returns false
        assert!(!terminate_process_by_pid(88881, 0));

        // Unauthorized PIDs are strictly protected and never invoke Win32 TerminateProcess
        assert!(!terminate_process_by_pid(12345, 0));

        // find_roblox_pids returns remaining mock PIDs
        let pids = find_roblox_pids();
        assert_eq!(pids, vec![88882]);
    }

    #[test]
    fn test_configure_crash_handler_filesystem_lifecycle() {
        let _guard = ProcessTestGuard::acquire();
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_crash_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _dir_guard = TempDirGuard(temp_dir.clone());

        let crash_exe = temp_dir.join("RobloxCrashHandler.exe");
        let disabled_exe = temp_dir.join("RobloxCrashHandler.exe.disabled");

        // 1. If a legacy .disabled file exists, configure_crash_handler(true) must restore it to RobloxCrashHandler.exe
        // so RobloxPlayerBeta.exe passes its startup CrashReportLog check (preventing INVAID_HANDLER_PATH).
        std::fs::write(&disabled_exe, b"MZ_dummy_crash_handler_binary").unwrap();
        assert!(!crash_exe.exists());
        assert!(disabled_exe.is_file());

        configure_crash_handler(&temp_dir, true).unwrap();
        assert!(crash_exe.is_file(), "RobloxCrashHandler.exe must be restored on disk to prevent INVAID_HANDLER_PATH startup crash");
        assert!(!disabled_exe.exists(), "RobloxCrashHandler.exe.disabled must be cleaned up after restoration");
        assert_eq!(std::fs::read(&crash_exe).unwrap(), b"MZ_dummy_crash_handler_binary");

        // 2. Calling disable when RobloxCrashHandler.exe is present preserves the binary on disk
        configure_crash_handler(&temp_dir, true).unwrap();
        assert!(crash_exe.is_file());
        assert!(!disabled_exe.exists());

        // 3. Calling with disable = false also preserves the binary on disk
        configure_crash_handler(&temp_dir, false).unwrap();
        assert!(crash_exe.is_file());
        assert!(!disabled_exe.exists());
    }

    #[test]
    fn test_swapchain_nudge_and_power_throttling_invalid_pid_guards() {
        let _guard = ProcessTestGuard::acquire();
        assert!(!disable_process_power_throttling(0));
        assert!(!disable_process_power_throttling(4));
        assert!(!recover_window_swapchain_resize_nudge(0));
        assert!(!recover_window_swapchain_resize_nudge(4));
        assert_eq!(is_window_minimized_for_pid(0), None);
        assert_eq!(is_window_minimized_for_pid(4), None);

        set_test_safety_guard(true);
        assert!(!disable_process_power_throttling(std::process::id()));
        assert!(!recover_window_swapchain_resize_nudge(std::process::id()));
        assert_eq!(is_window_minimized_for_pid(std::process::id()), None);
    }

    #[test]
    fn test_kill_orphan_crash_handler_processes_spares_when_player_running() {
        let _guard = ProcessTestGuard::acquire_with_safety_guard();
        set_mock_roblox_pids(Some(vec![88890]));
        assert_eq!(kill_orphan_crash_handler_processes(), 0);
    }

    #[test]
    fn test_focus_and_close_session_by_pid_safety_guard() {
        let _proc_guard = ProcessTestGuard::acquire();
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_server_state_path(None);
                let _ = std::fs::remove_file(&self.0);
            }
        }
        let sb_file = std::env::temp_dir().join(format!(
            "oxidestrap_proc_session_test_{}.json",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&sb_file);
        let _guard = Guard(sb_file.clone());
        crate::config::Paths::set_test_server_state_path(Some(sb_file.clone()));

        set_test_safety_guard(true);
        set_mock_roblox_pids(Some(vec![88901, 88902]));

        assert!(!focus_window_by_pid(0));
        assert!(!focus_window_by_pid(4));
        assert!(!focus_window_by_pid(std::process::id()));

        let s1 = crate::launcher::server_tracker::RobloxSession {
            pid: 88901,
            username: Some("Alpha".to_string()),
            server_ip: Some("203.0.113.10".to_string()),
            server_location: Some("Tokyo".to_string()),
            ping_ms: Some(30),
            job_id: Some("job-1".to_string()),
            place_id: Some(1818),
            status: crate::config::ServerStatus::InGame,
            updated_at: 1000,
            ..Default::default()
        };
        let s2 = crate::launcher::server_tracker::RobloxSession {
            pid: 88902,
            username: Some("Beta".to_string()),
            server_ip: Some("203.0.113.20".to_string()),
            server_location: Some("London".to_string()),
            ping_ms: Some(45),
            job_id: Some("job-2".to_string()),
            place_id: Some(920587237),
            status: crate::config::ServerStatus::InGame,
            updated_at: 1001,
            ..Default::default()
        };
        let mut sessions_map = std::collections::HashMap::new();
        sessions_map.insert(88901, s1);
        sessions_map.insert(88902, s2);
        let active_state = crate::launcher::server_tracker::ActiveServerState {
            pid: Some(88901),
            status: crate::config::ServerStatus::InGame,
            updated_at: 1001,
            sessions: sessions_map,
            ..Default::default()
        };
        std::fs::write(&sb_file, serde_json::to_string(&active_state).unwrap()).unwrap();

        let read_sessions = || -> crate::launcher::server_tracker::ActiveServerState {
            let txt = std::fs::read_to_string(&sb_file).unwrap();
            serde_json::from_str(&txt).unwrap()
        };

        // Unauthorized PID must not terminate or remove active sessions
        assert!(!close_session_by_pid(99999));
        assert_eq!(read_sessions().sessions.len(), 2);

        // Targeted close removes ONLY 88901 and keeps 88902 intact
        assert!(close_session_by_pid(88901));
        assert_eq!(find_roblox_pids(), vec![88902]);
        let remaining = read_sessions();
        assert_eq!(remaining.sessions.len(), 1);
        assert!(remaining.sessions.contains_key(&88902));
        assert_eq!(remaining.pid, Some(88902));
    }

    #[test]
    fn test_v040_single_snapshot_and_qos_discovery_cadence() {
        let _guard = ProcessTestGuard::acquire_with_safety_guard();
        set_mock_roblox_pids(Some(vec![44001, 44002]));
        let (players, studios) = find_player_and_studio_pids_single_snapshot();
        assert_eq!(players, vec![44001, 44002]);
        assert!(studios.is_empty());

        // With known primary PID, skip full ToolHelp32 discovery until >= 30s elapsed
        assert!(!should_run_full_qos_discovery(Some(44001), 0));
        assert!(!should_run_full_qos_discovery(Some(44001), 4));
        assert!(!should_run_full_qos_discovery(Some(44001), 29));
        assert!(should_run_full_qos_discovery(Some(44001), 30));
        assert!(should_run_full_qos_discovery(Some(44001), 60));

        // Without known primary PID, always allow discovery
        assert!(should_run_full_qos_discovery(None, 0));
    }

    #[test]
    fn test_cached_hwnd_helpers_and_io_priority_guards() {
        let _guard = ProcessTestGuard::acquire();
        assert_eq!(check_cached_hwnd_state(0), None);
        assert_eq!(check_cached_hwnd_state(0x7FFF_1234), None);

        assert_eq!(find_primary_client_hwnd_for_pid(0), None);
        assert_eq!(find_primary_client_hwnd_for_pid(4), None);

        set_test_safety_guard(true);
        assert_eq!(find_primary_client_hwnd_for_pid(std::process::id()), None);

        // Background watcher/tray/overlay/EcoQoS/trim helpers no-op cleanly under test harness
        demote_current_process_for_background_watcher();
        demote_current_process_for_background_tray();
        demote_current_process_for_overlay_hud();
        restore_current_process_normal_qos();
        set_current_thread_eco_qos(true);
        set_current_thread_eco_qos(false);
        set_current_process_eco_qos(true, true);
        set_current_process_eco_qos(false, false);
        trim_current_process_working_set();

        // Verify pure EcoQoS control/state masks
        assert_eq!(compute_process_eco_qos_masks(true, true), (0x5, 0x5));
        assert_eq!(compute_process_eco_qos_masks(true, false), (0x1, 0x1));
        assert_eq!(compute_process_eco_qos_masks(false, false), (0x1, 0x0));
        assert_eq!(compute_process_eco_qos_masks(false, true), (0x5, 0x4));

        // Verify single-snapshot 3-tuple helper returns consistent player/studio/crash PIDs and refreshes cache
        set_mock_roblox_pids(Some(vec![55001, 55002]));
        let (p_pids, s_pids, c_pids) = find_player_studio_and_crash_pids_single_snapshot();
        assert_eq!(p_pids, vec![55001, 55002]);
        assert!(s_pids.is_empty());
        assert_eq!(c_pids, vec![55001, 55002]);
    }

    #[test]
    fn test_single_snapshot_holdover_cleanup_populates_cache_and_burst_step_down() {
        let _guard = ProcessTestGuard::acquire_with_safety_guard();

        // Empty snapshot returns (0, 0) and populates PROCESS_CACHE with empty vec
        set_mock_roblox_pids(Some(Vec::new()));
        assert_eq!(clean_tray_holdover_processes_before_launch_with_remaining(), (0, 0));
        assert_eq!(clean_tray_holdover_processes_before_launch(), 0);
        if let Ok(cache) = PROCESS_CACHE.lock() {
            assert!(cache.as_ref().map_or(false, |(_, v)| v.is_empty()));
        }
        assert!(!is_roblox_running());

        // Non-empty surviving PIDs are reported in `remaining` and stored directly in PROCESS_CACHE
        set_mock_roblox_pids(Some(vec![77001, 77002]));
        let (cleaned, remaining) = clean_tray_holdover_processes_before_launch_with_remaining();
        assert_eq!(cleaned, 0);
        assert_eq!(remaining, 2);
        if let Ok(cache) = PROCESS_CACHE.lock() {
            assert_eq!(
                cache.as_ref().map(|(_, v)| v.as_slice()),
                Some(&[77001u32, 77002u32][..])
            );
        }

        // Single-handle QoS burst preservation & step-down priority class targets + safety guards
        let cfg = crate::config::AppConfig::default();
        assert!(!apply_lossless_process_qos_with_burst(0, &cfg, true));
        assert!(!apply_lossless_process_qos_with_burst(4, &cfg, false));
        assert!(!apply_lossless_process_qos_with_burst(std::process::id(), &cfg, true));
        assert!(!step_down_startup_priority_burst(0, true));
        assert!(!step_down_startup_priority_burst(4, false));
        assert!(!step_down_startup_priority_burst(std::process::id(), true));

        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                ABOVE_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
            };
            assert_eq!(
                compute_step_down_priority_class(true),
                ABOVE_NORMAL_PRIORITY_CLASS
            );
            assert_eq!(
                compute_step_down_priority_class(false),
                NORMAL_PRIORITY_CLASS
            );
        }
    }

    #[test]
    fn test_is_rect_fully_covered_occlusion_geometry_cases() {
        let target = [100, 100, 1100, 900]; // 1000 x 800 window

        // 0% covered (no occluders or completely disjoint window)
        assert!(!is_rect_fully_covered(target, &[]));
        assert!(!is_rect_fully_covered(target, &[[1200, 100, 1800, 900]]));

        // 50% half-covered (left half occluded, right half visible)
        assert!(!is_rect_fully_covered(target, &[[100, 100, 600, 900]]));

        // 99% covered (1-pixel strip still visible on the right edge)
        assert!(!is_rect_fully_covered(target, &[[100, 100, 1099, 900]]));
        // 99% covered (1-pixel strip still visible on the bottom edge)
        assert!(!is_rect_fully_covered(target, &[[100, 100, 1100, 899]]));

        // 100% covered by a single exact or larger window
        assert!(is_rect_fully_covered(target, &[[100, 100, 1100, 900]]));
        assert!(is_rect_fully_covered(target, &[[0, 0, 1920, 1080]]));

        // 100% covered by 2 adjacent tiling windows (horizontal split and vertical split)
        assert!(is_rect_fully_covered(
            target,
            &[[100, 100, 600, 900], [600, 100, 1100, 900]]
        ));
        assert!(is_rect_fully_covered(
            target,
            &[[100, 100, 1100, 500], [100, 500, 1100, 900]]
        ));

        // 4 surrounding windows leaving a small center hole visible -> NOT covered
        assert!(!is_rect_fully_covered(
            target,
            &[
                [100, 100, 1100, 400], // top
                [100, 600, 1100, 900], // bottom
                [100, 400, 500, 600],  // left
                [700, 400, 1100, 600], // right
            ]
        ));

        // Plugging the center hole completes 100% occlusion
        assert!(is_rect_fully_covered(
            target,
            &[
                [100, 100, 1100, 400],
                [100, 600, 1100, 900],
                [100, 400, 500, 600],
                [700, 400, 1100, 600],
                [500, 400, 700, 600],
            ]
        ));

        // Negative virtual-desktop coordinates (secondary monitor to the left of primary)
        let left_mon = [-1920, 0, -920, 1080];
        assert!(!is_rect_fully_covered(left_mon, &[[-1920, 0, -1420, 1080]]));
        assert!(is_rect_fully_covered(
            left_mon,
            &[[-1920, 0, -1420, 1080], [-1420, 0, -920, 1080]]
        ));

        // Degenerate empty target rect has zero visible area
        assert!(is_rect_fully_covered([100, 100, 100, 200], &[]));

        // Scratch reuse preserves buffer pointer & capacity (zero allocations across repeated ticks)
        let mut rem = Vec::with_capacity(16);
        let mut nxt = Vec::with_capacity(16);
        let rem_ptr = rem.as_ptr();
        let nxt_ptr = nxt.as_ptr();
        let hole_occluders = [
            [100, 100, 1100, 400],
            [100, 600, 1100, 900],
            [100, 400, 500, 600],
            [700, 400, 1100, 600],
        ];
        for _ in 0..8 {
            assert!(!is_rect_fully_covered_with_scratch(
                target,
                &hole_occluders,
                &mut rem,
                &mut nxt
            ));
        }
        assert_eq!(rem.as_ptr(), rem_ptr);
        assert_eq!(nxt.as_ptr(), nxt_ptr);
    }

    #[test]
    fn test_window_visibility_and_display_power_watcher_test_harness_guards() {
        let _guard = ProcessTestGuard::acquire();
        assert_eq!(find_current_process_main_hwnd(), 0);
        assert_eq!(probe_hwnd_visibility(0), WindowVisibilityState::Visible);
        assert_eq!(probe_hwnd_visibility(0x1234), WindowVisibilityState::Visible);

        let gen_counter = start_display_power_on_watcher();
        assert_eq!(gen_counter.load(Ordering::Relaxed), 0);

        // Verify display power-on state machine transitions
        let mut state: Option<u8> = None;
        // Initial Windows notification (On=1) does NOT increment wake counter
        assert!(!record_display_power_state_transition(&mut state, 1));
        assert!(!record_display_power_state_transition(&mut state, 1));
        // On -> Dimmed -> On triggers wake increment
        assert!(!record_display_power_state_transition(&mut state, 2));
        assert!(record_display_power_state_transition(&mut state, 1));
        // On -> Off -> On triggers wake increment
        assert!(!record_display_power_state_transition(&mut state, 0));
        assert!(record_display_power_state_transition(&mut state, 1));
        // Off -> Dimmed does NOT trigger wake increment
        assert!(!record_display_power_state_transition(&mut state, 0));
        assert!(!record_display_power_state_transition(&mut state, 2));
        // Dimmed -> On DOES trigger wake increment
        assert!(record_display_power_state_transition(&mut state, 1));
    }

    #[test]
    fn test_hardening_timer_state_symmetry_security_attrs_and_exe_match_termination() {
        // 1. TimerState symmetry: 1ms caller releasing must NOT prematurely cancel active 0.5ms caller
        let mut ts = TimerState::default();
        assert!(ts.on_enable(true)); // Caller A (0.5ms): period=1, sub_ms=1 -> timeBeginPeriod
        assert!(!ts.on_enable(false)); // Caller B (1ms): period=2, sub_ms=1
        assert_eq!(ts.on_disable(None), (0, false)); // Legacy release by B: sub_ms preserved (period=1, sub_ms=1)
        assert_eq!(ts.on_disable(None), (1, true)); // Legacy release by A: releases sub_ms + timeEndPeriod
        assert_eq!(ts, TimerState { period_refs: 0, sub_ms_refs: 0 });
        assert_eq!(ts.on_disable(None), (0, false)); // Extra release is safe no-op

        // Explicit mode release symmetry
        assert!(ts.on_enable(true));
        assert!(!ts.on_enable(false));
        assert_eq!(ts.on_disable(Some(false)), (0, false));
        assert_eq!(ts.on_disable(Some(true)), (1, true));

        // 2. Caller-owned SECURITY_DESCRIPTOR initializes valid lpSecurityDescriptor pointing to caller stack
        unsafe {
            let mut sd: SECURITY_DESCRIPTOR = std::mem::zeroed();
            let sa = init_permissive_security_attributes(&mut sd)
                .expect("permissive security attributes must initialize");
            assert_eq!(
                sa.lpSecurityDescriptor,
                &mut sd as *mut SECURITY_DESCRIPTOR as *mut core::ffi::c_void
            );
            assert_eq!(sa.nLength, std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32);
        }

        // 3. PID-reuse safe termination rejects mismatched executable names and invalid PIDs
        let _guard = ProcessTestGuard::acquire();
        set_test_safety_guard(false);
        assert!(!terminate_process_if_exe_matches(0, "robloxplayerbeta.exe", 0));
        assert!(!terminate_process_if_exe_matches(4, "robloxplayerbeta.exe", 0));
        assert!(!terminate_process_if_exe_matches(999_999_999, "robloxplayerbeta.exe", 0));
        assert!(!terminate_process_if_exe_matches(
            std::process::id(),
            "robloxplayerbeta.exe",
            0
        ));

        // 4. Mid-session QoS revert helper respects invalid PIDs and test harness guard
        assert!(!reset_process_qos_to_normal(0, true, true));
        assert!(!reset_process_qos_to_normal(4, true, true));
        assert!(!reset_process_qos_to_normal(std::process::id(), false, false));
        assert!(!reset_process_qos_to_normal(std::process::id(), true, true));
    }

    #[test]
    fn test_intentional_roblox_kill_marker_recency_and_edge_cases() {
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_intentional_kill_ts_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();

        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _guard = Guard(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        let marker = temp_dir.join(".intentional_kill_ts");
        assert!(!was_intentional_roblox_kill_recent(Duration::from_secs(10)));

        // Marking writes a valid recent UTC unix-ms timestamp inside the configured directory
        mark_intentional_roblox_kill();
        assert!(marker.is_file());
        assert!(was_intentional_roblox_kill_recent(Duration::from_secs(10)));

        // Corrupt content safely returns false without panicking
        std::fs::write(&marker, "corrupt-not-a-timestamp").unwrap();
        assert!(!was_intentional_roblox_kill_recent(Duration::from_secs(10)));

        // Expired timestamp (60s old vs 10s window) returns false
        let now = now_unix_millis();
        std::fs::write(&marker, now.saturating_sub(60_000).to_string()).unwrap();
        assert!(!was_intentional_roblox_kill_recent(Duration::from_secs(10)));

        // Small future clock skew (<= 5s) is tolerated, while > 5s future skew returns false
        std::fs::write(&marker, now.saturating_add(2_000).to_string()).unwrap();
        assert!(was_intentional_roblox_kill_recent(Duration::from_secs(10)));
        std::fs::write(&marker, now.saturating_add(10_000).to_string()).unwrap();
        assert!(!was_intentional_roblox_kill_recent(Duration::from_secs(10)));
    }
}
