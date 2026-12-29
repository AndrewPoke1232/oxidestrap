//! Non-blocking Standby Page-Cache Warmer & Parallel OS DNS Pre-Warmer (`load_accelerator`).
//!
//! Strictly read-only, strictly scoped to `GetCurrentProcess()` with ZERO cross-process memory APIs,
//! ZERO `ntdll` calls, and ZERO new Cargo dependencies.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::config::RenderingApi;

/// Offset-aligned map window (exact multiple of 64 KB Win32 allocation granularity):
/// 4 MB on 32-bit `i686` to keep virtual address pressure minimal, 32 MB on 64-bit builds.
#[cfg(target_pointer_width = "32")]
pub const PREFETCH_CHUNK_BYTES: usize = 4 * 1024 * 1024;
#[cfg(not(target_pointer_width = "32"))]
pub const PREFETCH_CHUNK_BYTES: usize = 32 * 1024 * 1024;
#[cfg(windows)]
const ALLOC_GRANULARITY_BYTES: usize = 64 * 1024;
const READ_FALLBACK_BUF_BYTES: usize = 1024 * 1024;
const DNS_PREWARM_WORKERS: usize = 4;
const DNS_PREWARM_COOLDOWN_SECS: u64 = 60;
const DNS_PREWARM_STACK_BYTES: usize = 128 * 1024;

const STUDIO_CORE_DLLS: &[&str] = &[
    "Qt5Core.dll",
    "Qt5Gui.dll",
    "Qt5Widgets.dll",
    "Qt5Network.dll",
    "QtitanBase.dll",
    "QtitanDocking.dll",
    "libfbxsdk.dll",
    "dd-win-prof.dll",
];

const PLAYER_DNS_HOSTS: &[&str] = &[
    "clientsettings.roblox.com",
    "assetdelivery.roblox.com",
    "apis.roblox.com",
    "thumbnails.roblox.com",
    "tr.rbxcdn.com",
    "c0.rbxcdn.com",
    "gamejoin.roblox.com",
    "economy.roblox.com",
    "avatar.roblox.com",
];

const STUDIO_DNS_HOSTS: &[&str] = &[
    "clientsettings.roblox.com",
    "assetdelivery.roblox.com",
    "apis.roblox.com",
    "thumbnails.roblox.com",
    "tr.rbxcdn.com",
    "c0.rbxcdn.com",
    "create.roblox.com",
    "publish.roblox.com",
    "develop.roblox.com",
];

#[derive(Debug)]
struct WarmHandleInner {
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl Drop for WarmHandleInner {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

/// Non-blocking cancellation handle for an in-flight background page-cache warm pass.
/// Dropping the last handle automatically cancels warming without blocking; call
/// [`WarmHandle::cancel`] or [`WarmHandle::cancel_and_wait`] to stop warming explicitly.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct WarmHandle {
    inner: Arc<WarmHandleInner>,
}

impl WarmHandle {
    #[allow(dead_code)]
    pub fn cancel(&self) {
        self.inner.cancel.store(true, Ordering::Release);
    }

    /// Cancels warming and waits up to `timeout` for the background thread to unmap any active views.
    /// Returns `true` if the worker finished within `timeout`.
    #[allow(dead_code)]
    pub fn cancel_and_wait(&self, timeout: Duration) -> bool {
        self.cancel();
        let start = Instant::now();
        while !self.inner.done.load(Ordering::Acquire) {
            if start.elapsed() >= timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }
}

/// Returns the ordered list of existing Roblox Player files to warm into the Windows standby cache
/// for the active rendering API (active shader pack first, then DLL and EXE).
#[allow(dead_code)]
pub fn player_warm_paths(version_dir: &Path, api: RenderingApi) -> Vec<PathBuf> {
    let shaders_dir = version_dir.join("shaders");
    let mut candidates = Vec::with_capacity(4);
    match api {
        RenderingApi::Vulkan => {
            candidates.push(shaders_dir.join("shaders_vulkan_desktop.pack"));
        }
        RenderingApi::Direct3D10 => {
            candidates.push(shaders_dir.join("shaders_d3d10.pack"));
            candidates.push(shaders_dir.join("shaders_d3d10_1.pack"));
        }
        RenderingApi::Direct3D11 | RenderingApi::Automatic => {
            candidates.push(shaders_dir.join("shaders_d3d11.pack"));
        }
    }
    candidates.push(version_dir.join("RobloxPlayerBeta.dll"));
    candidates.push(version_dir.join("RobloxPlayerBeta.exe"));
    candidates.into_iter().filter(|p| p.is_file()).collect()
}

/// Returns the ordered list of existing Roblox Studio files to warm into the Windows standby cache
/// (core Qt/Qtitan/FBX/profiler DLLs first, then `RobloxStudioBeta.exe`).
#[allow(dead_code)]
pub fn studio_warm_paths(version_dir: &Path, exe_path: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::with_capacity(STUDIO_CORE_DLLS.len() + 1);
    for dll in STUDIO_CORE_DLLS {
        candidates.push(version_dir.join(dll));
    }
    candidates.push(exe_path.to_path_buf());
    candidates.into_iter().filter(|p| p.is_file()).collect()
}

#[cfg(windows)]
type PrefetchVirtualMemoryFn = unsafe extern "system" fn(
    h_process: windows_sys::Win32::Foundation::HANDLE,
    number_of_entries: usize,
    virtual_addresses: *const windows_sys::Win32::System::Memory::WIN32_MEMORY_RANGE_ENTRY,
    flags: u32,
) -> i32;

#[cfg(windows)]
fn cached_prefetch_virtual_memory() -> Option<PrefetchVirtualMemoryFn> {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    static FN: OnceLock<Option<PrefetchVirtualMemoryFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let k32 = GetModuleHandleA(b"kernel32.dll\0".as_ptr());
        if k32.is_null() {
            return None;
        }
        GetProcAddress(k32, b"PrefetchVirtualMemory\0".as_ptr())
            .map(|p| std::mem::transmute::<_, PrefetchVirtualMemoryFn>(p))
    })
}

#[cfg(windows)]
struct WinHandleGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for WinHandleGuard {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
struct MappedViewGuard(windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS);

#[cfg(windows)]
impl Drop for MappedViewGuard {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::UnmapViewOfFile;
        if !self.0.Value.is_null() {
            unsafe {
                let _ = UnmapViewOfFile(self.0);
            }
        }
    }
}

#[cfg(windows)]
unsafe fn warm_file_handle_read_fallback(
    file_handle: windows_sys::Win32::Foundation::HANDLE,
    cancel: &AtomicBool,
) -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn ReadFile(
            h_file: windows_sys::Win32::Foundation::HANDLE,
            lp_buffer: *mut u8,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut core::ffi::c_void,
        ) -> i32;
    }

    let mut buf = vec![0u8; READ_FALLBACK_BUF_BYTES];
    let mut warmed: u64 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut read_bytes: u32 = 0;
        let ok = ReadFile(
            file_handle,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut read_bytes,
            std::ptr::null_mut(),
        );
        if ok == 0 || read_bytes == 0 {
            break;
        }
        warmed = warmed.saturating_add(read_bytes as u64);
    }
    warmed
}

fn warm_file_pages_chunked_with_size(
    path: &Path,
    cancel: &AtomicBool,
    chunk_bytes: usize,
) -> u64 {
    if cancel.load(Ordering::Relaxed) {
        return 0;
    }

    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, GetFileSizeEx, FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MapViewOfFile, FILE_MAP_READ, PAGE_READONLY,
            WIN32_MEMORY_RANGE_ENTRY,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let aligned_chunk = chunk_bytes
            .max(ALLOC_GRANULARITY_BYTES)
            .min(PREFETCH_CHUNK_BYTES);
        let chunk_len = ((aligned_chunk + ALLOC_GRANULARITY_BYTES - 1) / ALLOC_GRANULARITY_BYTES)
            * ALLOC_GRANULARITY_BYTES;
        let chunk_len = chunk_len.min(PREFETCH_CHUNK_BYTES);

        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let file_handle = CreateFileW(
                wide_path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_SEQUENTIAL_SCAN,
                std::ptr::null_mut(),
            );
            if file_handle.is_null() || file_handle == INVALID_HANDLE_VALUE {
                return 0;
            }
            let _file_guard = WinHandleGuard(file_handle);

            let mut raw_size: i64 = 0;
            if GetFileSizeEx(file_handle, &mut raw_size) == 0 || raw_size <= 0 {
                return 0;
            }
            let file_size = raw_size as u64;

            if let Some(prefetch_fn) = cached_prefetch_virtual_memory() {
                let mapping_handle = CreateFileMappingW(
                    file_handle,
                    std::ptr::null(),
                    PAGE_READONLY,
                    0,
                    0,
                    std::ptr::null(),
                );
                if !mapping_handle.is_null() && mapping_handle != INVALID_HANDLE_VALUE {
                    let _mapping_guard = WinHandleGuard(mapping_handle);
                    let current_proc = GetCurrentProcess();
                    let mut offset: u64 = 0;
                    let mut warmed: u64 = 0;

                    while offset < file_size {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let to_map = (file_size - offset).min(chunk_len as u64) as usize;
                        let off_high = (offset >> 32) as u32;
                        let off_low = (offset & 0xFFFF_FFFF) as u32;

                        let view = MapViewOfFile(
                            mapping_handle,
                            FILE_MAP_READ,
                            off_high,
                            off_low,
                            to_map,
                        );
                        if view.Value.is_null() {
                            break;
                        }
                        let view_guard = MappedViewGuard(view);
                        let entry = WIN32_MEMORY_RANGE_ENTRY {
                            VirtualAddress: view.Value,
                            NumberOfBytes: to_map,
                        };
                        let ok = prefetch_fn(current_proc, 1, &entry, 0);
                        drop(view_guard);

                        if ok == 0 {
                            break;
                        }
                        warmed = warmed.saturating_add(to_map as u64);
                        offset = offset.saturating_add(to_map as u64);
                    }
                    if warmed > 0 || cancel.load(Ordering::Relaxed) {
                        return warmed;
                    }
                }
            }

            // Fallback when PrefetchVirtualMemory is unavailable (Win7) or MapViewOfFile/PrefetchVirtualMemory failed
            warm_file_handle_read_fallback(file_handle, cancel)
        }
    }

    #[cfg(not(windows))]
    {
        use std::io::Read;
        let _ = chunk_bytes;
        let Ok(mut file) = std::fs::File::open(path) else {
            return 0;
        };
        let mut buf = vec![0u8; READ_FALLBACK_BUF_BYTES];
        let mut warmed: u64 = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => warmed = warmed.saturating_add(n as u64),
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        warmed
    }
}

/// Read-only chunked standby page-cache warmer for a single file on `GetCurrentProcess()`.
/// Maps strictly `32 MB` read-only windows, calls `PrefetchVirtualMemory` (or 1 MB sequential
/// `ReadFile` on Win7), immediately unmaps each window, and checks `cancel` before every chunk.
/// Returns the number of bytes warmed.
#[allow(dead_code)]
pub fn warm_file_pages_chunked(path: &Path, cancel: &AtomicBool) -> u64 {
    warm_file_pages_chunked_with_size(path, cancel, PREFETCH_CHUNK_BYTES)
}

struct DoneOnDrop(Arc<AtomicBool>);

impl Drop for DoneOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Spawns a single non-blocking background thread to warm `paths` into the Windows standby cache.
/// Returns immediately with a [`WarmHandle`] that cancels warming automatically on drop.
/// No-ops cleanly in tests or when `paths` is empty.
#[allow(dead_code)]
pub fn spawn_target_binary_prefetch(paths: Vec<PathBuf>) -> WarmHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(true));
    if paths.is_empty() || cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return WarmHandle {
            inner: Arc::new(WarmHandleInner { cancel, done }),
        };
    }

    done.store(false, Ordering::Release);
    let worker_cancel = Arc::clone(&cancel);
    let worker_done = Arc::clone(&done);
    if std::thread::Builder::new()
        .name("oxidestrap-prefetch".to_string())
        .spawn(move || {
            let _done_guard = DoneOnDrop(worker_done);
            for path in paths {
                if worker_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let _ = warm_file_pages_chunked(&path, &worker_cancel);
            }
        })
        .is_err()
    {
        done.store(true, Ordering::Release);
    }

    WarmHandle {
        inner: Arc::new(WarmHandleInner { cancel, done }),
    }
}

/// Returns the list of Roblox hostnames to pre-resolve into the Windows `dnscache` service.
#[allow(dead_code)]
pub fn dns_warm_hosts(is_studio: bool) -> &'static [&'static str] {
    if is_studio {
        STUDIO_DNS_HOSTS
    } else {
        PLAYER_DNS_HOSTS
    }
}

struct DnsPrewarmGate {
    in_flight: AtomicBool,
    last_run_epoch_secs: AtomicU64,
}

impl DnsPrewarmGate {
    const fn new() -> Self {
        Self {
            in_flight: AtomicBool::new(false),
            last_run_epoch_secs: AtomicU64::new(0),
        }
    }

    fn try_begin(&self, now_secs: u64) -> bool {
        if self
            .in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        let last = self.last_run_epoch_secs.load(Ordering::Acquire);
        if last > 0 && now_secs >= last && (now_secs - last) < DNS_PREWARM_COOLDOWN_SECS {
            self.in_flight.store(false, Ordering::Release);
            return false;
        }
        true
    }

    fn finish(&self, finished_epoch_secs: u64) {
        self.last_run_epoch_secs
            .store(finished_epoch_secs.max(1), Ordering::Release);
        self.in_flight.store(false, Ordering::Release);
    }

    fn abort(&self) {
        self.in_flight.store(false, Ordering::Release);
    }
}

static DNS_PREWARM_GATES: [DnsPrewarmGate; 2] = [DnsPrewarmGate::new(), DnsPrewarmGate::new()];

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

struct DnsGateFinishGuard(&'static DnsPrewarmGate);

impl Drop for DnsGateFinishGuard {
    fn drop(&mut self) {
        self.0.finish(unix_now_secs());
    }
}

/// Spawns a single-flight, 60s-cooldown-gated background thread that warms the Windows OS DNS
/// resolver cache across [`dns_warm_hosts`] in parallel using 4 scoped worker threads.
/// No-ops cleanly under test harnesses.
#[allow(dead_code)]
pub fn spawn_dns_prewarm(is_studio: bool) {
    if cfg!(test) || crate::launcher::gpu_driver::is_test_harness_active() {
        return;
    }

    let gate = &DNS_PREWARM_GATES[usize::from(is_studio)];
    if !gate.try_begin(unix_now_secs()) {
        return;
    }

    let hosts = dns_warm_hosts(is_studio);
    if std::thread::Builder::new()
        .name("oxidestrap-dns-prewarm".to_string())
        .stack_size(DNS_PREWARM_STACK_BYTES)
        .spawn(move || {
            use std::net::ToSocketAddrs;

            let _finish_guard = DnsGateFinishGuard(gate);
            let next_idx = AtomicUsize::new(0);
            let worker_count = DNS_PREWARM_WORKERS.min(hosts.len()).max(1);
            std::thread::scope(|s| {
                for _ in 0..worker_count {
                    let _ = std::thread::Builder::new()
                        .stack_size(DNS_PREWARM_STACK_BYTES)
                        .spawn_scoped(s, || loop {
                            let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                            let Some(&host) = hosts.get(idx) else {
                                break;
                            };
                            let _ = (host, 443u16).to_socket_addrs();
                        });
                }
            });
        })
        .is_err()
    {
        gate.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_temp_dir(tag: &str) -> TempDirGuard {
        static SEQ: AtomicUsize = AtomicUsize::new(1);
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_load_accel_{}_{}_{}",
            tag,
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDirGuard(dir)
    }

    #[test]
    fn test_player_warm_paths_selects_active_shader_pack_only_and_preserves_order() {
        let dir = make_temp_dir("player_paths");
        let shaders = dir.0.join("shaders");
        fs::create_dir_all(&shaders).unwrap();

        let vk = shaders.join("shaders_vulkan_desktop.pack");
        let d10 = shaders.join("shaders_d3d10.pack");
        let d10_1 = shaders.join("shaders_d3d10_1.pack");
        let d11 = shaders.join("shaders_d3d11.pack");
        let dll = dir.0.join("RobloxPlayerBeta.dll");
        let exe = dir.0.join("RobloxPlayerBeta.exe");

        for p in [&vk, &d10, &d10_1, &d11, &dll, &exe] {
            fs::write(p, b"pack").unwrap();
        }

        assert_eq!(
            player_warm_paths(&dir.0, RenderingApi::Vulkan),
            vec![vk.clone(), dll.clone(), exe.clone()]
        );
        assert_eq!(
            player_warm_paths(&dir.0, RenderingApi::Direct3D10),
            vec![d10.clone(), d10_1.clone(), dll.clone(), exe.clone()]
        );
        assert_eq!(
            player_warm_paths(&dir.0, RenderingApi::Direct3D11),
            vec![d11.clone(), dll.clone(), exe.clone()]
        );
        assert_eq!(
            player_warm_paths(&dir.0, RenderingApi::Automatic),
            vec![d11.clone(), dll.clone(), exe.clone()]
        );

        // Missing files are gracefully omitted without panicking
        fs::remove_file(&dll).unwrap();
        assert_eq!(
            player_warm_paths(&dir.0, RenderingApi::Vulkan),
            vec![vk, exe]
        );
    }

    #[test]
    fn test_studio_warm_paths_orders_core_dlls_before_exe_and_filters_missing() {
        let dir = make_temp_dir("studio_paths");
        let qt_core = dir.0.join("Qt5Core.dll");
        let qt_widgets = dir.0.join("Qt5Widgets.dll");
        let fbx = dir.0.join("libfbxsdk.dll");
        let studio_exe = dir.0.join("RobloxStudioBeta.exe");

        for p in [&qt_core, &qt_widgets, &fbx, &studio_exe] {
            fs::write(p, b"MZ").unwrap();
        }

        assert_eq!(
            studio_warm_paths(&dir.0, &studio_exe),
            vec![qt_core, qt_widgets, fbx, studio_exe]
        );
    }

    #[test]
    fn test_dns_warm_hosts_distinct_player_and_studio_sets() {
        let player = dns_warm_hosts(false);
        let studio = dns_warm_hosts(true);

        assert_eq!(player.len(), 9);
        assert_eq!(studio.len(), 9);
        assert!(player.contains(&"clientsettings.roblox.com"));
        assert!(player.contains(&"gamejoin.roblox.com"));
        assert!(player.contains(&"economy.roblox.com"));
        assert!(player.contains(&"avatar.roblox.com"));
        assert!(!player.contains(&"create.roblox.com"));

        assert!(studio.contains(&"clientsettings.roblox.com"));
        assert!(studio.contains(&"create.roblox.com"));
        assert!(studio.contains(&"publish.roblox.com"));
        assert!(studio.contains(&"develop.roblox.com"));
        assert!(!studio.contains(&"gamejoin.roblox.com"));

        // Safe no-op under cfg!(test)
        spawn_dns_prewarm(false);
        spawn_dns_prewarm(true);
    }

    #[test]
    fn test_warm_file_pages_chunked_full_multichunk_cancel_and_edge_cases() {
        let dir = make_temp_dir("warm_chunks");
        let missing = dir.0.join("does_not_exist.bin");
        let empty = dir.0.join("empty.bin");
        let data_file = dir.0.join("multi_chunk.bin");

        fs::write(&empty, &[]).unwrap();
        // 200 KB (> 3 x 64 KB allocation-granularity chunks, testing non-multiple tail chunk)
        let payload = vec![0x5Au8; 200 * 1024];
        fs::write(&data_file, &payload).unwrap();

        let cancel = AtomicBool::new(false);
        assert_eq!(warm_file_pages_chunked(&missing, &cancel), 0);
        assert_eq!(warm_file_pages_chunked(&empty, &cancel), 0);

        // Full warm via standard 32 MB chunk size
        let warmed_single = warm_file_pages_chunked(&data_file, &cancel);
        assert_eq!(warmed_single, payload.len() as u64);

        // Multi-chunk warm via 64 KB step (3 full 64 KB chunks + 1 partial 8 KB tail chunk)
        let warmed_multi = warm_file_pages_chunked_with_size(&data_file, &cancel, 64 * 1024);
        assert_eq!(warmed_multi, payload.len() as u64);

        // Cancel-before-start returns 0 immediately without touching file
        let cancelled = AtomicBool::new(true);
        assert_eq!(warm_file_pages_chunked(&data_file, &cancelled), 0);
        assert_eq!(
            warm_file_pages_chunked_with_size(&data_file, &cancelled, 64 * 1024),
            0
        );

        // WarmHandle cancel, drop cancellation & cancel_and_wait under test harness
        let handle = spawn_target_binary_prefetch(vec![data_file.clone()]);
        assert!(!handle.inner.cancel.load(Ordering::Relaxed));
        handle.cancel();
        assert!(handle.inner.cancel.load(Ordering::Relaxed));
        assert!(handle.cancel_and_wait(Duration::from_millis(50)));
        drop(handle);

        // Dropping the last WarmHandle automatically signals cancellation
        let drop_handle = spawn_target_binary_prefetch(vec![data_file.clone()]);
        let cancel_flag = Arc::clone(&drop_handle.inner.cancel);
        assert!(!cancel_flag.load(Ordering::Acquire));
        drop(drop_handle);
        assert!(cancel_flag.load(Ordering::Acquire));

        let empty_handle = spawn_target_binary_prefetch(Vec::new());
        drop(empty_handle);
    }

    #[test]
    fn test_dns_prewarm_single_flight_and_cooldown_gate() {
        let gate = DnsPrewarmGate::new();
        let t0: u64 = 1_750_000_000;

        // First call succeeds and claims single-flight lock
        assert!(gate.try_begin(t0));
        // Concurrent second call while in-flight is rejected
        assert!(!gate.try_begin(t0));
        assert!(!gate.try_begin(t0 + 120));

        // Abort (e.g. spawn failure) clears in-flight without arming cooldown
        gate.abort();
        assert!(gate.try_begin(t0));

        // Finishing arms the 60s cooldown
        gate.finish(t0);
        assert!(!gate.try_begin(t0));
        assert!(!gate.try_begin(t0 + 30));
        assert!(!gate.try_begin(t0 + DNS_PREWARM_COOLDOWN_SECS - 1));

        // Once 60s elapsed, a new prewarm pass is allowed
        assert!(gate.try_begin(t0 + DNS_PREWARM_COOLDOWN_SECS));
        gate.finish(t0 + DNS_PREWARM_COOLDOWN_SECS);
    }

    #[cfg(windows)]
    #[test]
    fn test_read_fallback_warms_full_file_and_honors_cancel() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, OPEN_EXISTING,
        };

        let dir = make_temp_dir("read_fallback");
        let path = dir.0.join("fallback.bin");
        let payload = vec![0xA5u8; 128 * 1024];
        fs::write(&path, &payload).unwrap();

        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let h = CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_SEQUENTIAL_SCAN,
                std::ptr::null_mut(),
            );
            assert!(!h.is_null() && h != INVALID_HANDLE_VALUE);
            let _g = WinHandleGuard(h);
            let cancel = AtomicBool::new(false);
            assert_eq!(
                warm_file_handle_read_fallback(h, &cancel),
                payload.len() as u64
            );
        }

        unsafe {
            let h = CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_SEQUENTIAL_SCAN,
                std::ptr::null_mut(),
            );
            assert!(!h.is_null() && h != INVALID_HANDLE_VALUE);
            let _g = WinHandleGuard(h);
            let cancelled = AtomicBool::new(true);
            assert_eq!(warm_file_handle_read_fallback(h, &cancelled), 0);
        }
    }
}
