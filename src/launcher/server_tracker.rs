use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::launcher::notification::OsNotifier;

static LOCATION_CACHE: OnceLock<Mutex<HashMap<String, ServerLocation>>> = OnceLock::new();
const ICMP_WINNER_CACHE_CAP: usize = 64;
const STATIC_LOOKUP_CACHE_CAP: usize = 256;
const DATACENTER_CACHE_TTL_SECS: u64 = 7 * 24 * 3600;
const DATACENTER_CACHE_MAX_ENTRIES: usize = 512;
const CURRENT_DATACENTER_CACHE_SCHEMA: u8 = 2;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct CachedDatacenterEntry {
    pub country: String,
    pub region: String,
    pub city: String,
    #[serde(default)]
    pub isp: Option<String>,
    pub verified_at: u64,
    #[serde(default)]
    pub is_override: bool,
    #[serde(default)]
    pub cache_schema: u8,
}

impl CachedDatacenterEntry {
    fn to_server_location(&self, ip: &str) -> ServerLocation {
        ServerLocation {
            ip: ip.to_string(),
            country: self.country.clone(),
            region: self.region.clone(),
            city: self.city.clone(),
            isp: self.isp.clone(),
        }
    }
}

struct PersistentDatacenterStore {
    path: PathBuf,
    disk_sig: Option<(std::time::SystemTime, u64)>,
    entries: HashMap<String, CachedDatacenterEntry>,
}

static PERSISTENT_DC_CACHE: OnceLock<Mutex<Option<PersistentDatacenterStore>>> = OnceLock::new();
static RELOC_VERIFY_IN_FLIGHT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static SESSION_VERIFIED_PREFIXES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

#[cfg(windows)]
fn cached_datacenter_cache_mutex_handle() -> windows_sys::Win32::Foundation::HANDLE {
    static DC_MUTEX_HANDLE: OnceLock<isize> = OnceLock::new();
    let raw = *DC_MUTEX_HANDLE.get_or_init(|| {
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let name_str = if cfg!(test) {
            format!(
                "Local\\OxideStrap_DatacenterCache_Lock_Test_{}\0",
                std::process::id()
            )
        } else {
            "Local\\OxideStrap_DatacenterCache_Lock\0".to_string()
        };
        let name: Vec<u16> = name_str.encode_utf16().collect();
        unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) as isize }
    });
    raw as windows_sys::Win32::Foundation::HANDLE
}

struct DatacenterCacheFileLock {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(windows)]
    acquired: bool,
}

impl DatacenterCacheFileLock {
    fn acquire() -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::WaitForSingleObject;
            let handle = cached_datacenter_cache_mutex_handle();
            let mut acquired = false;
            if !handle.is_null() {
                let res = unsafe { WaitForSingleObject(handle, 5000) };
                if res == 0 || res == 0x80 {
                    acquired = true;
                }
            }
            Self { handle, acquired }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }
}

impl Drop for DatacenterCacheFileLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::ReleaseMutex;
            unsafe {
                if !self.handle.is_null() && self.acquired {
                    ReleaseMutex(self.handle);
                }
            }
        }
    }
}

fn file_disk_sig(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn persistent_dc_mutex() -> &'static Mutex<Option<PersistentDatacenterStore>> {
    PERSISTENT_DC_CACHE.get_or_init(|| Mutex::new(None))
}

fn reloc_in_flight_mutex() -> &'static Mutex<HashSet<String>> {
    RELOC_VERIFY_IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

fn session_verified_prefixes_mutex() -> &'static Mutex<HashSet<String>> {
    SESSION_VERIFIED_PREFIXES.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Canonical `/24` cache key for unicast IPv4 datacenters so learning or verifying any single
/// game server IP automatically accelerates every other host in that same `/24` datacenter block.
pub fn datacenter_cache_key(ip: &str) -> String {
    if let Ok(addr) = Ipv4Addr::from_str(ip) {
        let [o0, o1, o2, _] = addr.octets();
        return format!("{}.{}.{}", o0, o1, o2);
    }
    ip.to_string()
}

fn load_persistent_dc_map_from_disk(path: &std::path::Path) -> HashMap<String, CachedDatacenterEntry> {
    if let Ok(content) = std::fs::read_to_string(path) {
        if let Ok(map) = serde_json::from_str::<HashMap<String, CachedDatacenterEntry>>(&content) {
            return map;
        }
    }
    HashMap::new()
}

fn ensure_persistent_dc_loaded<'a>(
    guard: &'a mut Option<PersistentDatacenterStore>,
) -> &'a mut PersistentDatacenterStore {
    let target_path = crate::config::Paths::datacenter_cache_file();
    let cur_sig = file_disk_sig(&target_path);
    let needs_reload = guard
        .as_ref()
        .map_or(true, |s| s.path != target_path || s.disk_sig != cur_sig);
    if needs_reload {
        let entries = load_persistent_dc_map_from_disk(&target_path);
        *guard = Some(PersistentDatacenterStore {
            path: target_path,
            disk_sig: cur_sig,
            entries,
        });
    }
    guard.as_mut().expect("store initialized")
}

/// Looks up a fresh (< 7 days) learned or verified-relocation datacenter entry for `ip`.
/// Skips global anycast prefixes because anycast PoP depends on the user's current network/VPN.
pub fn lookup_persistent_datacenter(ip: &str) -> Option<ServerLocation> {
    lookup_persistent_datacenter_at(ip, current_unix_secs())
}

fn lookup_persistent_datacenter_at(ip: &str, now_secs: u64) -> Option<ServerLocation> {
    if is_roblox_global_anycast_ip(ip) {
        return None;
    }
    let key = datacenter_cache_key(ip);
    let mut guard = persistent_dc_mutex().lock().ok()?;
    let store = ensure_persistent_dc_loaded(&mut guard);
    let entry = store.entries.get(&key)?;
    if now_secs.saturating_sub(entry.verified_at) >= DATACENTER_CACHE_TTL_SECS {
        return None;
    }
    // Self-heal pre-v2 transit-hop-only cache entries for non-Roblox IPs (whose isp was None
    // before destination-PTR cloud geolocation existed) while keeping Roblox entries fast.
    if !is_roblox_ip(ip)
        && entry.cache_schema < CURRENT_DATACENTER_CACHE_SCHEMA
        && entry.isp.is_none()
    {
        return None;
    }
    Some(entry.to_server_location(ip))
}

fn has_fresh_persistent_datacenter_entry(ip: &str) -> bool {
    lookup_persistent_datacenter(ip).is_some()
}

fn save_persistent_datacenter_at(
    ip: &str,
    loc: &ServerLocation,
    is_override: bool,
    now_secs: u64,
) {
    if is_roblox_global_anycast_ip(ip) || loc.city.trim().is_empty() || loc.country.trim().is_empty()
    {
        return;
    }
    let key = datacenter_cache_key(ip);
    let entry = CachedDatacenterEntry {
        country: loc.country.clone(),
        region: loc.region.clone(),
        city: loc.city.clone(),
        isp: loc.isp.clone(),
        verified_at: now_secs,
        is_override,
        cache_schema: CURRENT_DATACENTER_CACHE_SCHEMA,
    };

    let _file_lock = DatacenterCacheFileLock::acquire();
    if let Ok(mut guard) = persistent_dc_mutex().lock() {
        let target_path = crate::config::Paths::datacenter_cache_file();
        let cur_sig = file_disk_sig(&target_path);
        match guard.as_mut() {
            Some(store) if store.path == target_path => {
                if store.disk_sig != cur_sig {
                    // Disk changed externally (e.g., another watcher process): reload-merge before writing
                    let disk_entries = load_persistent_dc_map_from_disk(&target_path);
                    for (dk, dv) in disk_entries {
                        store
                            .entries
                            .entry(dk)
                            .and_modify(|existing| {
                                if dv.verified_at > existing.verified_at {
                                    *existing = dv.clone();
                                }
                            })
                            .or_insert(dv);
                    }
                    store.disk_sig = cur_sig;
                }
            }
            _ => {
                let entries = load_persistent_dc_map_from_disk(&target_path);
                *guard = Some(PersistentDatacenterStore {
                    path: target_path.clone(),
                    disk_sig: cur_sig,
                    entries,
                });
            }
        }
        let store = guard.as_mut().expect("store initialized");
        store.entries.insert(key, entry);
        if store.entries.len() > DATACENTER_CACHE_MAX_ENTRIES {
            store
                .entries
                .retain(|_, v| now_secs.saturating_sub(v.verified_at) < DATACENTER_CACHE_TTL_SECS);
            while store.entries.len() > DATACENTER_CACHE_MAX_ENTRIES {
                if let Some(oldest_key) = store
                    .entries
                    .iter()
                    .min_by_key(|(_, v)| v.verified_at)
                    .map(|(k, _)| k.clone())
                {
                    store.entries.remove(&oldest_key);
                } else {
                    break;
                }
            }
        }
        if let Ok(json) = serde_json::to_string_pretty(&store.entries) {
            if crate::config::atomic_write_file_nosync(&store.path, &json).is_ok() {
                store.disk_sig = file_disk_sig(&store.path);
            }
        }
    }
}

fn save_persistent_datacenter(ip: &str, loc: &ServerLocation, is_override: bool) {
    save_persistent_datacenter_at(ip, loc, is_override, current_unix_secs());
}

fn persist_traceroute_location_if_confident(
    ip: &str,
    loc: &ServerLocation,
    is_anycast: bool,
    high_conf: bool,
) -> bool {
    if !is_anycast && high_conf {
        save_persistent_datacenter(ip, loc, false);
        true
    } else {
        false
    }
}

#[cfg(test)]
fn reset_geo_caches_for_test() {
    if let Ok(mut c) = get_cache().lock() {
        c.clear();
    }
    if let Ok(mut g) = persistent_dc_mutex().lock() {
        *g = None;
    }
    if let Ok(mut s) = session_verified_prefixes_mutex().lock() {
        s.clear();
    }
}

fn bounded_cache_insert<K, V>(map: &mut HashMap<K, V>, key: K, value: V, cap: usize)
where
    K: std::hash::Hash + Eq + Clone,
{
    if !map.contains_key(&key) && map.len() >= cap {
        let remove_count = (map.len() / 2).max(1);
        let keys_to_remove: Vec<K> = map.keys().take(remove_count).cloned().collect();
        for k in keys_to_remove {
            map.remove(&k);
        }
    }
    map.insert(key, value);
}

#[cfg(windows)]
mod icmp_native {
    use std::cell::RefCell;
    use windows_sys::Win32::Foundation::{
        GetLastError, BOOL, ERROR_INVALID_HANDLE, HANDLE, INVALID_HANDLE_VALUE,
    };

    #[link(name = "iphlpapi")]
    extern "system" {
        pub(super) fn IcmpCreateFile() -> HANDLE;
        pub(super) fn IcmpSendEcho(
            icmp_handle: HANDLE,
            destination_address: u32,
            request_data: *const u8,
            request_size: u16,
            request_options: *const std::ffi::c_void,
            reply_buffer: *mut u8,
            reply_size: u32,
            timeout: u32,
        ) -> u32;
        pub(super) fn IcmpCloseHandle(icmp_handle: HANDLE) -> BOOL;
    }

    struct ThreadIcmpHandle {
        handle: HANDLE,
    }

    impl ThreadIcmpHandle {
        fn get_or_open(&mut self) -> Option<HANDLE> {
            if self.handle.is_null() || self.handle == INVALID_HANDLE_VALUE {
                let h = unsafe { IcmpCreateFile() };
                if h.is_null() || h == INVALID_HANDLE_VALUE {
                    return None;
                }
                self.handle = h;
            }
            Some(self.handle)
        }

        fn reset(&mut self) {
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                unsafe {
                    IcmpCloseHandle(self.handle);
                }
                self.handle = std::ptr::null_mut();
            }
        }
    }

    impl Drop for ThreadIcmpHandle {
        fn drop(&mut self) {
            self.reset();
        }
    }

    thread_local! {
        static THREAD_ICMP_HANDLE: RefCell<ThreadIcmpHandle> = RefCell::new(ThreadIcmpHandle {
            handle: std::ptr::null_mut(),
        });
    }

    pub(super) fn send_echo_reused(
        target_ip_u32: u32,
        send_data: &[u8],
        reply_buf: &mut [u8],
        timeout_ms: u32,
    ) -> u32 {
        THREAD_ICMP_HANDLE.with(|cell| {
            let mut guard = cell.borrow_mut();
            let Some(handle) = guard.get_or_open() else {
                return 0;
            };
            let replies = unsafe {
                IcmpSendEcho(
                    handle,
                    target_ip_u32,
                    send_data.as_ptr(),
                    send_data.len() as u16,
                    std::ptr::null(),
                    reply_buf.as_mut_ptr(),
                    reply_buf.len() as u32,
                    timeout_ms,
                )
            };
            if replies == 0 && unsafe { GetLastError() } == ERROR_INVALID_HANDLE {
                guard.reset();
            }
            replies
        })
    }
}

struct IcmpWinnerCache {
    entries: HashMap<String, String>,
}

impl IcmpWinnerCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    fn get(&self, server_ip: &str) -> Option<String> {
        self.entries.get(server_ip).cloned()
    }

    fn insert(&mut self, server_ip: &str, winning_ip: String) {
        if !self.entries.contains_key(server_ip) && self.entries.len() >= ICMP_WINNER_CACHE_CAP {
            if let Some(evict_key) = self.entries.keys().next().cloned() {
                self.entries.remove(&evict_key);
            }
        }
        self.entries.insert(server_ip.to_string(), winning_ip);
    }

    fn remove(&mut self, server_ip: &str) {
        self.entries.remove(server_ip);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

static ICMP_WINNER_CACHE: OnceLock<Mutex<IcmpWinnerCache>> = OnceLock::new();

fn get_cache() -> &'static Mutex<HashMap<String, ServerLocation>> {
    LOCATION_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn get_icmp_winner_cache() -> &'static Mutex<IcmpWinnerCache> {
    ICMP_WINNER_CACHE.get_or_init(|| Mutex::new(IcmpWinnerCache::new()))
}

fn get_cached_icmp_winner(server_ip: &str) -> Option<String> {
    get_icmp_winner_cache()
        .lock()
        .ok()
        .and_then(|c| c.get(server_ip))
}

fn store_cached_icmp_winner(server_ip: &str, winning_ip: String) {
    if let Ok(mut cache) = get_icmp_winner_cache().lock() {
        cache.insert(server_ip, winning_ip);
    }
}

fn evict_cached_icmp_winner(server_ip: &str) {
    if let Ok(mut cache) = get_icmp_winner_cache().lock() {
        cache.remove(server_ip);
    }
}

/// Fast zero-allocation ASCII case-insensitive substring check (`needle` must be ASCII).
#[inline]
fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    let hb = haystack.as_bytes();
    let n = needle.len();
    if n == 0 {
        return true;
    }
    if hb.len() < n {
        return false;
    }
    hb.windows(n).any(|w| w.eq_ignore_ascii_case(needle))
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ServerLocation {
    pub ip: String,
    pub country: String,
    pub region: String,
    pub city: String,
    pub isp: Option<String>,
}

impl ServerLocation {
    pub fn formatted_string(&self) -> String {
        let mut parts = Vec::new();
        if !self.country.trim().is_empty() {
            parts.push(self.country.trim());
        }
        if !self.city.trim().is_empty() && !parts.contains(&self.city.trim()) {
            parts.push(self.city.trim());
        }
        if !self.region.trim().is_empty() && !parts.contains(&self.region.trim()) {
            parts.push(self.region.trim());
        }

        let base = if parts.is_empty() {
            "Unknown Location".to_string()
        } else {
            parts.join(", ")
        };

        if let Some(ref isp) = self.isp {
            if !isp.trim().is_empty() {
                return format!("{} ({})", base, isp.trim());
            }
        }
        base
    }
}



pub struct ServerTracker;

/// Normalizes 2-letter ISO country codes into full English names for clean display
#[allow(dead_code)]
pub fn canonicalize_country(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_uppercase().as_str() {
        "US" | "USA" => "United States".to_string(),
        "CA" | "CAN" => "Canada".to_string(),
        "GB" | "UK" => "United Kingdom".to_string(),
        "DE" => "Germany".to_string(),
        "FR" => "France".to_string(),
        "NL" => "Netherlands".to_string(),
        "JP" => "Japan".to_string(),
        "AU" => "Australia".to_string(),
        "BR" => "Brazil".to_string(),
        "SG" => "Singapore".to_string(),
        "PH" => "Philippines".to_string(),
        "IN" => "India".to_string(),
        "HK" => "Hong Kong".to_string(),
        "KR" => "South Korea".to_string(),
        "SE" => "Sweden".to_string(),
        "NO" => "Norway".to_string(),
        "FI" => "Finland".to_string(),
        "DK" => "Denmark".to_string(),
        "ES" => "Spain".to_string(),
        "IT" => "Italy".to_string(),
        "MX" => "Mexico".to_string(),
        "NZ" => "New Zealand".to_string(),
        "PL" => "Poland".to_string(),
        "IE" => "Ireland".to_string(),
        "CH" => "Switzerland".to_string(),
        "AT" => "Austria".to_string(),
        "BE" => "Belgium".to_string(),
        "ZA" => "South Africa".to_string(),
        "CL" => "Chile".to_string(),
        "AR" => "Argentina".to_string(),
        _ => trimmed.to_string(),
    }
}

/// Cleans raw ASN prefixes like "AS22697 Roblox" into clean ISP names like "Roblox"
#[allow(dead_code)]
pub fn clean_isp_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("AS") {
        if let Some(space_idx) = trimmed.find(' ') {
            return trimmed[space_idx + 1..].trim().to_string();
        }
    }
    trimmed.to_string()
}

/// Checks whether an IPv4 address belongs to Roblox Autonomous System blocks (AS22697, AS11281).
/// Verified against live ARIN (`RC-376`), APNIC (`ROBLOX-AP`), and RIPEstat BGP announcements.
pub fn is_roblox_ip(ip: &str) -> bool {
    let Ok(addr) = Ipv4Addr::from_str(ip) else {
        return false;
    };
    let [o0, o1, o2, _] = addr.octets();
    // AS22697: 128.116.0.0/17
    if o0 == 128 && o1 == 116 && o2 <= 127 {
        return true;
    }
    // AS22697: 103.140.28.0/23 (global anycast)
    if o0 == 103 && o1 == 140 && (o2 == 28 || o2 == 29) {
        return true;
    }
    // AS22697: 141.193.3.0/24 (global anycast; note 141.193.32.0/23 is Mailgun, not Roblox)
    if o0 == 141 && o1 == 193 && o2 == 3 {
        return true;
    }
    // AS22697: 205.201.62.0/24 (global anycast; /24 only)
    if o0 == 205 && o1 == 201 && o2 == 62 {
        return true;
    }
    // AS11281 (Roblox Corporate): 204.13.168.0/21, 204.9.184.0/24, 23.173.192.0/24
    if o0 == 204 && o1 == 13 && (168..=175).contains(&o2) {
        return true;
    }
    if o0 == 204 && o1 == 9 && o2 == 184 {
        return true;
    }
    if o0 == 23 && o1 == 173 && o2 == 192 {
        return true;
    }
    false
}

/// Returns true for known Roblox AS22697 global anycast prefixes that are simultaneously announced
/// across NA, EU, and APAC (must be localized via live traceroute PTR rather than a single city).
pub fn is_roblox_global_anycast_ip(ip: &str) -> bool {
    let Ok(addr) = Ipv4Addr::from_str(ip) else {
        return false;
    };
    let [o0, o1, o2, _] = addr.octets();
    (o0 == 128 && o1 == 116 && o2 == 64)
        || (o0 == 103 && o1 == 140 && (o2 == 28 || o2 == 29))
        || (o0 == 141 && o1 == 193 && o2 == 3)
        || (o0 == 205 && o1 == 201 && o2 == 62)
}

/// Tier 1A: Authoritative mapping table for live BGP-verified Roblox unicast datacenters
/// (verified via NTT AS2914, Arelion AS1299, SG.GS AS24482 BGP communities & PeeringDB AS22697).
/// Sub-microsecond lookup, zero external APIs.
pub fn lookup_roblox_datacenter(ip: &str) -> Option<ServerLocation> {
    let addr = Ipv4Addr::from_str(ip).ok()?;
    let [o0, o1, o2, _] = addr.octets();

    // AS22697: 128.116.0.0/17 live BGP-announced unicast /24 datacenters
    if o0 == 128 && o1 == 116 {
        let (city, region, country) = match o2 {
            // US East / Southeast: Atlanta, GA
            2 => ("Atlanta", "Georgia", "United States"),

            // US West: Los Angeles, CA
            1 | 63 | 116 => ("Los Angeles", "California", "United States"),

            // US South / Central: Dallas, TX
            14 | 95 => ("Dallas", "Texas", "United States"),

            // US Midwest: Chicago / Elk Grove Village, IL
            48 | 84 | 88 | 112 => ("Chicago", "Illinois", "United States"),

            // US Mid-Atlantic: Ashburn, VA
            0 | 11 | 53 | 56 | 80 | 87 | 92 => ("Ashburn", "Virginia", "United States"),

            // US Mid-Atlantic: Leesburg, VA
            74 | 93 | 94 | 102 => ("Leesburg", "Virginia", "United States"),

            // US East: New York City / Secaucus, NJ
            30 | 32 => ("New York City", "New York", "United States"),

            // US Southeast: Miami, FL
            45 | 127 => ("Miami", "Florida", "United States"),

            // US West: San Jose / Santa Clara, CA
            81 | 105 => ("San Jose", "California", "United States"),

            // US Northwest: Seattle, WA
            115 => ("Seattle", "Washington", "United States"),

            // Europe: Frankfurt, Germany
            5 | 44 => ("Frankfurt am Main", "Hesse", "Germany"),

            // Europe: Paris, France
            13 => ("Paris", "Ile-de-France", "France"),

            // Europe: Amsterdam, Netherlands
            21 => ("Amsterdam", "North Holland", "Netherlands"),

            // Europe: London / Slough, United Kingdom
            31 => ("London", "England", "United Kingdom"),

            // Asia-Pacific: Manila / Makati, Philippines (VITRO Makati 2 / BBIX Manila)
            33 => ("Manila", "National Capital Region", "Philippines"),

            // Asia-Pacific: Singapore
            46 | 50 | 54 | 97 => ("Singapore", "Singapore", "Singapore"),

            // Asia-Pacific: Mumbai, India
            47 => ("Mumbai", "Maharashtra", "India"),

            // Asia-Pacific: Sydney, Australia
            51 => ("Sydney", "New South Wales", "Australia"),

            // Asia-Pacific: Tokyo, Japan
            55 | 120 => ("Tokyo", "Tokyo", "Japan"),

            // South America: Sao Paulo / Barueri, Brazil
            86 => ("Sao Paulo", "Sao Paulo", "Brazil"),

            _ => return None,
        };

        return Some(ServerLocation {
            ip: ip.to_string(),
            country: country.to_string(),
            region: region.to_string(),
            city: city.to_string(),
            isp: Some("Roblox".to_string()),
        });
    }

    // AS11281 Corporate blocks -> San Mateo HQ
    if (o0 == 204 && o1 == 13 && (168..=175).contains(&o2))
        || (o0 == 204 && o1 == 9 && o2 == 184)
        || (o0 == 23 && o1 == 173 && o2 == 192)
    {
        return Some(ServerLocation {
            ip: ip.to_string(),
            country: "United States".to_string(),
            region: "California".to_string(),
            city: "San Mateo".to_string(),
            isp: Some("Roblox".to_string()),
        });
    }

    None
}

/// Tier 2B: Soft historical fallback for covered-by-/17 Roblox subnets (only consulted AFTER
/// live native traceroute PTR yields no higher-confidence carrier hop, e.g. ICMP-blocked networks).
pub fn lookup_roblox_historical_soft_fallback(ip: &str) -> Option<ServerLocation> {
    let addr = Ipv4Addr::from_str(ip).ok()?;
    let [o0, o1, o2, _] = addr.octets();
    if o0 != 128 || o1 != 116 {
        return None;
    }
    let (city, region, country) = match o2 {
        22 | 24 | 25 | 99 => ("Atlanta", "Georgia", "United States"),
        10 | 52 | 70 | 71 | 75 | 76 | 77 | 78 | 96 | 114 => ("Ashburn", "Virginia", "United States"),
        15 | 16 | 17 | 23 | 65 | 66 => ("New York City", "New York", "United States"),
        27 | 28 | 29 | 34 | 101 | 113 => ("Chicago", "Illinois", "United States"),
        18 | 37 | 38 | 85 => ("Miami", "Florida", "United States"),
        3 => ("Dallas", "Texas", "United States"),
        49 => ("Los Angeles", "California", "United States"),
        57 | 67 | 69 | 117 => ("San Jose", "California", "United States"),
        62 => ("Seattle", "Washington", "United States"),
        35 | 36 | 72 | 73 | 89 | 119 => ("London", "England", "United Kingdom"),
        4 | 19 | 20 | 26 | 122 => ("Paris", "Ile-de-France", "France"),
        8 | 39 | 40 | 41 | 42 | 43 | 123 => ("Frankfurt am Main", "Hesse", "Germany"),
        6 | 58 | 59 | 60 | 82 | 83 => ("Tokyo", "Tokyo", "Japan"),
        79 => ("Singapore", "Singapore", "Singapore"),
        7 | 9 | 104 => ("Mumbai", "Maharashtra", "India"),
        100 => ("Sao Paulo", "Sao Paulo", "Brazil"),
        _ => return None,
    };
    Some(ServerLocation {
        ip: ip.to_string(),
        country: country.to_string(),
        region: region.to_string(),
        city: city.to_string(),
        isp: Some("Roblox".to_string()),
    })
}

impl ServerTracker {
    /// Inspects a Roblox client log line and extracts the public game server IP address
    pub fn extract_server_ip(line: &str) -> Option<String> {
        let mut candidate: Option<&str> = None;

        // Pattern 1: UDMUX Address = 128.116.86.33, Port = 57130 | RCC Server Address = 10.33.4.158
        if let Some(idx) = line.find("UDMUX Address = ") {
            let slice = &line[idx + "UDMUX Address = ".len()..];
            let ip_len = slice.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
            let ip = &slice[..ip_len];
            if Self::is_valid_public_ipv4(ip) {
                candidate = Some(ip);
            }
        }

        // Pattern 2: Bloxstrap serverId: 128.116.2.33|49672
        if candidate.is_none() {
            if let Some(idx) = line.find("serverId: ") {
                let slice = &line[idx + "serverId: ".len()..];
                let ip_len = slice.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
                let ip = &slice[..ip_len];
                if Self::is_valid_public_ipv4(ip) {
                    candidate = Some(ip);
                }
            }
        }

        // Pattern 3: Established connection log strings
        if candidate.is_none() {
            let patterns = [
                "Connected to server at ",
                "Connection accepted from ",
                "Creating connection to ",
                "will connect to server ",
                "Connecting to ",
            ];

            for pat in patterns {
                if let Some(idx) = line.find(pat) {
                    let slice = &line[idx + pat.len()..];
                    let ip_len = slice.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
                    let ip = &slice[..ip_len];
                    if Self::is_valid_public_ipv4(ip) {
                        candidate = Some(ip);
                        break;
                    }
                }
            }
        }

        let ip = candidate?;
        // Disconnection, leave, and cleanup log lines must NEVER be interpreted as connection events!
        if Self::is_leave_event(line)
            || line.contains("Closing connection")
            || line.contains("Closed connection")
            || line.contains("Disconnect")
        {
            return None;
        }
        Some(ip.to_string())
    }

    /// Validates that an IPv4 address is public and routable (filtering out RFC1918 private / loopback)
    pub fn is_valid_public_ipv4(ip: &str) -> bool {
        let Ok(addr) = Ipv4Addr::from_str(ip) else {
            return false;
        };
        let [o0, o1, _, _] = addr.octets();

        // 0.0.0.0/8
        if o0 == 0 { return false; }
        // 10.0.0.0/8 (RFC 1918 private)
        if o0 == 10 { return false; }
        // 100.64.0.0/10 (RFC 6598 Carrier-Grade NAT / Shared Address Space)
        if o0 == 100 && (64..=127).contains(&o1) { return false; }
        // 127.0.0.0/8 (Loopback)
        if o0 == 127 { return false; }
        // 172.16.0.0/12 (RFC 1918 private)
        if o0 == 172 && (16..=31).contains(&o1) { return false; }
        // 192.168.0.0/16 (RFC 1918 private)
        if o0 == 192 && o1 == 168 { return false; }
        // 169.254.0.0/16 (Link local)
        if o0 == 169 && o1 == 254 { return false; }
        // 224.0.0.0+ (Multicast / Reserved)
        if o0 >= 224 { return false; }

        true
    }

    #[allow(dead_code)]
    pub fn is_roblox_hq_fallback_loc(ip: &str, loc: &ServerLocation) -> bool {
        ip.starts_with("128.116.")
            && loc.city.eq_ignore_ascii_case("San Mateo")
            && loc.region.eq_ignore_ascii_case("California")
    }

    fn cache_resolved_location(ip: &str, loc: &ServerLocation) {
        if let Ok(mut cache) = get_cache().lock() {
            bounded_cache_insert(
                &mut cache,
                ip.to_string(),
                loc.clone(),
                STATIC_LOOKUP_CACHE_CAP,
            );
        }
    }

    /// Non-blocking read of the in-memory `LOCATION_CACHE` for an already-resolved server IP.
    pub fn get_cached_location(ip: &str) -> Option<ServerLocation> {
        get_cache()
            .lock()
            .ok()
            .and_then(|cache| cache.get(ip).cloned())
    }

    /// Resolves geolocation metadata (Country, Region/State, City, ISP) with ZERO external GeoIP APIs:
    /// 1. In-memory cache (<1us)
    /// 2. Persistent local datacenter cache (`datacenter_cache.json`, 7-day TTL, `/24` unicast)
    ///    - Instantly returns newly learned servers AND high-confidence relocation overrides
    /// 3. Tier 1A: Live BGP-verified Roblox unicast datacenter table (<1us)
    /// 4. Tier 2: Native Win32 25-hop parallel TTL traceroute + `DnsQuery_W` carrier PTR + tail-RTT physics
    ///    (auto-persists newly learned unicast `/24` servers to `datacenter_cache.json`)
    /// 5. Tier 2B: Soft historical /17 fallback (for ICMP-blocked networks)
    /// 6. Honest `"Roblox Global Network"` / `"Roblox Edge Anycast"` fallback (never fabricates San Mateo HQ)
    #[allow(dead_code)]
    pub fn resolve_location(ip: &str) -> Option<ServerLocation> {
        Self::resolve_location_with_rtt(ip, None)
    }

    pub fn resolve_location_with_rtt(
        ip: &str,
        measured_rtt_ms: Option<u32>,
    ) -> Option<ServerLocation> {
        // 1. Check in-memory cache
        if let Ok(cache) = get_cache().lock() {
            if let Some(loc) = cache.get(ip) {
                return Some(loc.clone());
            }
        }

        let is_anycast = is_roblox_global_anycast_ip(ip);

        // 2. Persistent local datacenter cache (learned brand-new servers + relocation overrides)
        if !is_anycast {
            if let Some(loc) = lookup_persistent_datacenter(ip) {
                Self::cache_resolved_location(ip, &loc);
                return Some(loc);
            }
        }

        // 3. Tier 1A: Authoritative live BGP-verified unicast Roblox datacenter table (<1us)
        if !is_anycast {
            if let Some(loc) = lookup_roblox_datacenter(ip) {
                Self::cache_resolved_location(ip, &loc);
                return Some(loc);
            }
        }

        // 4. Tier 2: Native zero-API destination PTR (cloud/datacenter) -> 25-hop parallel TTL traceroute + Windows DnsQuery_W PTR + tail-RTT guard
        if !crate::launcher::gpu_driver::is_test_harness_active() {
            let preferred_edge = get_cached_icmp_winner(ip);
            if let Some((loc, high_conf)) =
                crate::launcher::net_geo::resolve_via_traceroute_ptr_detailed(
                    ip,
                    measured_rtt_ms,
                    preferred_edge.as_deref(),
                )
            {
                persist_traceroute_location_if_confident(ip, &loc, is_anycast, high_conf);
                Self::cache_resolved_location(ip, &loc);
                return Some(loc);
            }
        }

        // 5. Tier 2B: Soft historical /17 fallback when ICMP/PTR cannot resolve an unannounced subnet
        if !is_anycast {
            if let Some(loc) = lookup_roblox_historical_soft_fallback(ip) {
                Self::cache_resolved_location(ip, &loc);
                return Some(loc);
            }
        }

        // 6. Honest Roblox fallback (never fabricate San Mateo HQ for unmapped/anycast game servers)
        if is_roblox_ip(ip) {
            let loc = ServerLocation {
                ip: ip.to_string(),
                country: if is_anycast {
                    "Roblox Edge Anycast".to_string()
                } else {
                    "Roblox Global Network".to_string()
                },
                region: String::new(),
                city: String::new(),
                isp: Some("Roblox".to_string()),
            };
            Self::cache_resolved_location(ip, &loc);
            return Some(loc);
        }

        None
    }

    /// Pure deterministic evaluator for silent background Tier 1A relocation self-healing.
    /// Applies a relocation override ONLY when live traceroute reaches a recognized global transit
    /// carrier within the strict tail-RTT budget (`high_confidence == true`) AND the traced city
    /// is genuinely outside the Tier 1A metro (`> 250 km`). Returns `Some(new_loc)` on override.
    fn apply_relocation_verification_result(
        ip: &str,
        tier1a_loc: &ServerLocation,
        trace_result: Option<(ServerLocation, bool)>,
        pid: Option<u32>,
    ) -> Option<ServerLocation> {
        match trace_result {
            Some((traced_loc, true)) => {
                if crate::launcher::net_geo::is_relocation_beyond_metro(tier1a_loc, &traced_loc) {
                    save_persistent_datacenter(ip, &traced_loc, true);
                    Self::cache_resolved_location(ip, &traced_loc);
                    let formatted = traced_loc.formatted_string();
                    let _ = ActiveServerState::update_location_for_pid_if_ip(pid, ip, &formatted);
                    Some(traced_loc)
                } else {
                    // Verified still inside the same metro: stamp 7-day verification timestamp
                    save_persistent_datacenter(ip, tier1a_loc, false);
                    None
                }
            }
            _ => None,
        }
    }

    /// Spawns a single deduplicated EcoQoS background probe (at most once per `/24` per 7 days,
    /// and never repeated within the same process if ICMP is blocked) to self-heal if Roblox
    /// silently migrates a Tier 1A `/24` datacenter subnet to another region/country.
    fn spawn_background_relocation_verify(
        ip: &str,
        tier1a_loc: ServerLocation,
        measured_rtt_ms: Option<u32>,
        pid: Option<u32>,
    ) {
        if crate::launcher::gpu_driver::is_test_harness_active() || is_roblox_global_anycast_ip(ip)
        {
            return;
        }
        let key = datacenter_cache_key(ip);
        if let Ok(seen) = session_verified_prefixes_mutex().lock() {
            if seen.contains(&key) {
                return;
            }
        }
        if let Ok(mut in_flight) = reloc_in_flight_mutex().lock() {
            if !in_flight.insert(key.clone()) {
                return;
            }
        } else {
            return;
        }

        let ip_owned = ip.to_string();
        std::thread::spawn(move || {
            struct InFlightGuard(String);
            impl Drop for InFlightGuard {
                fn drop(&mut self) {
                    if let Ok(mut set) = reloc_in_flight_mutex().lock() {
                        set.remove(&self.0);
                    }
                }
            }
            let _guard = InFlightGuard(key.clone());
            crate::launcher::process::set_current_thread_eco_qos(true);

            let preferred_edge = get_cached_icmp_winner(&ip_owned);
            let trace_result = crate::launcher::net_geo::resolve_via_traceroute_ptr_detailed(
                &ip_owned,
                measured_rtt_ms,
                preferred_edge.as_deref(),
            );
            let _ = Self::apply_relocation_verification_result(
                &ip_owned,
                &tier1a_loc,
                trace_result,
                pid,
            );

            if let Ok(mut seen) = session_verified_prefixes_mutex().lock() {
                if seen.len() >= STATIC_LOOKUP_CACHE_CAP {
                    seen.clear();
                }
                seen.insert(key);
            }
        });
    }

    /// Hard session-exit / menu-return events that unambiguously terminate an active UGC game session.
    pub fn is_hard_leave_event(line: &str) -> bool {
        line.contains("leaveUGCGameInternal")
            || line.contains("returnToLuaApp")
            || line.contains("returnToLuaAppInternal")
            || line.contains("destroyLuaApp: (stage:UGCGame)")
            || line.contains("setStage: (stage:Native)")
            || line.contains("setStage: (stage:LuaApp)")
            || line.contains("setStage: (stage:InitializedLuaApp)")
            || line.contains("Entered app session")
            || line.contains("returning from game")
            || line.contains("shutDown: (stage:UGCGame)")
            || line.contains("Destroying MegaReplicator")
            || line.contains("Replicator destroyed")
            || line.contains("Mobile.rbxl")
            || line.contains("User exit app")
            || line.contains("Disconnected - stop()")
            || line.contains("RobloxStarter destroyed")
            || line.contains("internal browser session end")
            || line.contains("leaving game")
            || line.contains("LeaveGame")
            || line.contains("leaveGame")
            || line.contains("GameEnded")
            || line.contains("game ended")
    }

    /// Per-socket soft disconnect events that routinely fire for an old server socket during
    /// teleports or for secondary transport/ping sockets — must NEVER wipe a newly established
    /// `InGame` IP in the same batch or an active `InGame` server on a different IP.
    pub fn is_soft_disconnect_event(line: &str) -> bool {
        line.contains("Client:Disconnect")
            || line.contains("Disconnected from server")
            || line.contains("Disconnection Notification")
            || line.contains("Connection lost")
            || line.contains("Closing connection")
            || line.contains("Closed connection")
            || line.contains("Stopped ping thread")
            || line.contains("Ping thread exiting")
    }

    /// Extracts the public IPv4 address referenced on a soft-disconnect line (e.g.
    /// `Closing connection to 128.116.1.33:58899`) if present.
    pub fn extract_disconnect_ip(line: &str) -> Option<String> {
        for token in line.split(|c: char| c.is_whitespace() || c == ',' || c == '|' || c == '(' || c == ')') {
            let candidate = token.split(':').next().unwrap_or(token).trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
            if candidate.contains('.') && Self::is_valid_public_ipv4(candidate) {
                return Some(candidate.to_string());
            }
        }
        None
    }

    /// Checks whether a log line indicates either a hard leave or soft disconnect event.
    pub fn is_leave_event(line: &str) -> bool {
        Self::is_hard_leave_event(line) || Self::is_soft_disconnect_event(line)
    }

    /// Checks whether a log line indicates that the client is attempting to join/connect to a game.
    pub fn is_join_attempt_event(line: &str) -> bool {
        line.contains("! Joining game")
            || line.contains("launchUGCGame")
            || line.contains("Creating connection to")
            || line.contains("will connect to server")
            || line.contains("RbxTransport DummyClient will connect")
            || line.contains("doTeleport")
            || line.contains("Connecting to ")
    }

    /// Extracts initial round-trip ping (in ms) directly from Roblox's own transport handshake
    /// timestamps (`Creating connection to IP:PORT` -> `IP:PORT. Handshake complete.` or
    /// `Connected to server at IP:PORT`). Tracks up to 8 concurrent pending endpoints so an
    /// interleaved VoiceChat/DummyClient connection never overwrites the game server timestamp.
    pub fn extract_handshake_rtt(
        line: &str,
        pending_connects: &mut Vec<(String, f64)>,
    ) -> Option<u32> {
        // Roblox log prefix format: `2026-12-24T03:58:42.862Z,7420.862305,...`
        let comma1 = line.find(',')?;
        let rest = &line[comma1 + 1..];
        let comma2 = rest.find(',')?;
        let log_secs: f64 = rest[..comma2].trim().parse().ok()?;
        if !log_secs.is_finite() {
            return None;
        }

        if let Some(idx) = line.find("Creating connection to ") {
            let endpoint: String = line[idx + "Creating connection to ".len()..]
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ':')
                .collect();
            if endpoint.contains(':') && endpoint.contains('.') {
                if let Some(slot) = pending_connects.iter_mut().find(|(ep, _)| ep == &endpoint) {
                    slot.1 = log_secs;
                } else {
                    if pending_connects.len() >= 8 {
                        pending_connects.remove(0);
                    }
                    pending_connects.push((endpoint, log_secs));
                }
            }
            return None;
        }

        let matched_ep: Option<String> = if let Some(hc_idx) = line.find(". Handshake complete.") {
            let before = &line[..hc_idx];
            pending_connects
                .iter()
                .rev()
                .find(|(ep, _)| before.ends_with(ep.as_str()))
                .map(|(ep, _)| ep.clone())
        } else if let Some(conn_idx) = line.find("Connected to server at ") {
            let ep: String = line[conn_idx + "Connected to server at ".len()..]
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ':')
                .collect();
            if pending_connects.iter().any(|(e, _)| e == &ep) {
                Some(ep)
            } else {
                None
            }
        } else {
            None
        };

        if let Some(ep) = matched_ep {
            if let Some(pos) = pending_connects.iter().rposition(|(e, _)| e == &ep) {
                let (_, start_secs) = pending_connects.remove(pos);
                let delta_ms = (log_secs - start_secs) * 1000.0;
                // QUIC/RbxTransport initial handshake completes in ~2 RTTs
                let est_rtt = (delta_ms * 0.5).round() as i64;
                if (1..=2000).contains(&est_rtt) {
                    return Some(est_rtt as u32);
                }
            }
        }
        None
    }

    /// Extracts ping / round-trip latency in milliseconds from Roblox client log lines if reported.
    /// Enforces a strict word boundary before `rtt`/`ping`/`latency` so English words like
    /// `dropping 120`, `skipping 5`, `sleeping 16`, or `mapping 128` never produce false pings.
    pub fn extract_ping(line: &str) -> Option<u32> {
        if !contains_ascii_ci(line, b"rtt")
            && !contains_ascii_ci(line, b"ping")
            && !contains_ascii_ci(line, b"latency")
        {
            return None;
        }
        let lower = line.to_ascii_lowercase();
        let bytes = lower.as_bytes();
        let patterns = ["rtt ", "rtt: ", "ping: ", "ping ", "latency: ", "latency "];
        for pat in patterns {
            let mut search_from = 0usize;
            while let Some(rel) = lower[search_from..].find(pat) {
                let idx = search_from + rel;
                let boundary_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
                if boundary_ok {
                    let slice = &lower[idx + pat.len()..];
                    let num_len = slice.bytes().take_while(|b| b.is_ascii_digit()).count();
                    if let Ok(ping) = slice[..num_len].parse::<u32>() {
                        if (1..=2000).contains(&ping) {
                            return Some(ping);
                        }
                    }
                }
                search_from = idx + pat.len();
            }
        }
        None
    }

    /// Extracts account username from Roblox client log lines if reported.
    /// Handles production patterns: URL-encoded joinScriptUrl ticket `"UserName"%3a"<Name>"`,
    /// raw JSON `"userName": "<Name>"`, "UserName: <Name>", "setPlayerName: <Name>", "PlayerName: <Name>",
    /// "UserName=<Name>", "setPlayerName(<Name>)", etc.
    pub fn extract_username(line: &str) -> Option<String> {
        if !contains_ascii_ci(line, b"name")
            || (!contains_ascii_ci(line, b"user") && !contains_ascii_ci(line, b"player"))
        {
            return None;
        }
        let normalized: Cow<'_, str> = if line.contains('%') {
            Cow::Owned(Self::url_decode_line(line))
        } else {
            Cow::Borrowed(line)
        };

        let lower = normalized.to_ascii_lowercase();
        let patterns = [
            "\"username\":",
            "\"username\" :",
            "username:",
            "username :",
            "username=",
            "username =",
            "setplayername:",
            "setplayername :",
            "setplayername=",
            "setplayername =",
            "setplayername(",
            "\"playername\":",
            "\"playername\" :",
            "playername:",
            "playername :",
            "playername=",
            "playername =",
        ];

        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let slice = &normalized[idx + pat.len()..];
                let trimmed = slice.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '(' || c == ':');
                let name: String = trimmed
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                if name.len() >= 2 && name.len() <= 32 {
                    return Some(name);
                }
            }
        }
        None
    }

    /// Extracts numeric Roblox `userid` from client log lines (for example
    /// `[FLog::GameJoinLoadTime] Report game_join_loadtime: ..., userid:2827905923,`).
    pub fn extract_user_id(line: &str) -> Option<u64> {
        if !contains_ascii_ci(line, b"userid") && !contains_ascii_ci(line, b"user_id") {
            return None;
        }
        let normalized: Cow<'_, str> = if line.contains('%') {
            Cow::Owned(Self::url_decode_line(line))
        } else {
            Cow::Borrowed(line)
        };
        let lower = normalized.to_ascii_lowercase();
        let patterns = [
            "\"userid\":",
            "\"userid\" :",
            "userid:",
            "userid :",
            "userid=",
            "userid =",
            "\"user_id\":",
            "user_id:",
            "user_id=",
        ];

        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let slice = &normalized[idx + pat.len()..];
                let trimmed = slice.trim_start_matches(|c: char| {
                    c.is_whitespace() || c == '"' || c == '\'' || c == ':' || c == '='
                });
                let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
                if let Ok(uid) = trimmed[..digit_len].parse::<u64>() {
                    if uid > 0 {
                        return Some(uid);
                    }
                }
            }
        }
        None
    }

    /// Helper to decode percent-encoded UTF-8 byte sequences (%3a, %22, %E2%9C%93, etc.) in log lines,
    /// preserving any incomplete trailing `%` or `%X` sequence verbatim.
    pub fn url_decode_line(s: &str) -> String {
        let raw = s.as_bytes();
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0usize;

        while i < raw.len() {
            let b = raw[i];
            if b == b'%' {
                if i + 2 < raw.len() {
                    if let (Some(h1), Some(h2)) =
                        ((raw[i + 1] as char).to_digit(16), (raw[i + 2] as char).to_digit(16))
                    {
                        out.push(((h1 << 4) | h2) as u8);
                        i += 3;
                        continue;
                    }
                }
                out.push(b'%');
                i += 1;
            } else if b == b'+' {
                out.push(b' ');
                i += 1;
            } else {
                out.push(b);
                i += 1;
            }
        }

        String::from_utf8_lossy(&out).into_owned()
    }

    /// Extracts game instance JobId (UUID) from Roblox client log lines
    pub fn extract_job_id(line: &str) -> Option<String> {
        if !contains_ascii_ci(line, b"joining game ")
            && !contains_ascii_ci(line, b"job")
            && !contains_ascii_ci(line, b"gameid")
            && !contains_ascii_ci(line, b"instance")
        {
            return None;
        }
        let lower = line.to_ascii_lowercase();

        // Pattern 1: Joining game 'UUID' or "UUID" or UUID
        if let Some(idx) = lower.find("joining game ") {
            let slice = &lower[idx + "joining game ".len()..];
            let trimmed = slice.trim_start_matches(|c: char| c == '\'' || c == '"' || c.is_whitespace());
            let jid_len = trimmed
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
                .count();
            if jid_len >= 8 {
                return Some(trimmed[..jid_len].to_string());
            }
        }

        // Pattern 2: JSON and key-value formats ("jobId": "...", jobId: ..., gameInstanceId: ...)
        let patterns = [
            "\"jobid\":", "\"jobid\" :",
            "\"gameid\":", "\"gameid\" :",
            "\"gameinstanceid\":", "\"gameinstanceid\" :",
            "jobid:", "jobid=", "jobid :", "jobid =", "jobid ",
            "job id:", "job id=", "job id :", "job id =", "job id ",
            "gameinstanceid:", "gameinstanceid=", "gameinstanceid :", "gameinstanceid =", "gameinstanceid ",
            "game instance id:", "game instance id=", "game instance id ",
        ];

        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let slice = &lower[idx + pat.len()..];
                let trimmed = slice.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ':');
                let jid_len = trimmed
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-')
                    .count();
                if jid_len >= 8 {
                    return Some(trimmed[..jid_len].to_string());
                }
            }
        }

        None
    }

    /// Extracts place ID from Roblox client log lines
    pub fn extract_place_id(line: &str) -> Option<u64> {
        if !contains_ascii_ci(line, b"place") {
            return None;
        }
        let lower = line.to_ascii_lowercase();

        // Pattern 1: place 117398147513099 (e.g. from "! Joining game '...' place 12345 at ...")
        if let Some(idx) = lower.find(" place ") {
            let slice = &lower[idx + " place ".len()..];
            let digit_len = slice.bytes().take_while(|b| b.is_ascii_digit()).count();
            if let Ok(id) = slice[..digit_len].parse::<u64>() {
                if id > 0 {
                    return Some(id);
                }
            }
        }

        // Pattern 2: standard key-value and json formats
        let patterns = [
            "placeid:", "placeid=", "placeid :", "placeid =", "placeid ",
            "\"placeid\":", "\"placeid\" :", "\"place_id\":", "\"place_id\" :",
            "place id:", "place id=", "place id :", "place id ",
            "place:", "place=",
        ];

        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let slice = &lower[idx + pat.len()..];
                let trimmed = slice.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == ':');
                let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
                if let Ok(id) = trimmed[..digit_len].parse::<u64>() {
                    if id > 0 {
                        return Some(id);
                    }
                }
            }
        }

        None
    }

    /// Returns the verified regional datacenter edge router IP for Roblox datacenters.
    /// In Roblox's architecture, individual game container hosts drop ICMP to mitigate DDoS,
    /// but edge routers at host .3 / .4 in the corresponding facility subnet respond with
    /// authoritative latency to that exact datacenter facility.
    ///
    /// CRITICAL: Never return a US/California IP for foreign datacenters (e.g. Brazil, Europe, Asia),
    /// which would cause a false ~20ms ping reading when the true latency is ~200ms.
    pub fn get_regional_edge_ip(ip: &str) -> Option<&'static str> {
        let addr = Ipv4Addr::from_str(ip).ok()?;
        let [o0, o1, o2, _] = addr.octets();

        if o0 == 128 && o1 == 116 {
            return match o2 {
                // South America: São Paulo, Brazil
                86 => Some("128.116.86.3"),

                // US East / Southeast: Atlanta, GA
                2 | 22 | 99 => Some("128.116.2.3"),

                // US South / Central: Dallas, TX
                14 | 95 => Some("128.116.14.3"),

                // US Midwest: Chicago, IL
                48 | 84 | 88 | 101 | 112 => Some("128.116.48.3"),

                // US East: New York City / NJ
                15 | 16 | 17 | 30 | 32 => Some("128.116.30.3"),

                // US Southeast: Miami, FL
                45 | 127 => Some("128.116.45.3"),

                // US Northwest: Seattle, WA
                115 => Some("128.116.115.3"),

                // US West: Los Angeles, CA
                1 | 63 | 116 => Some("128.116.116.3"),

                // US Mid-Atlantic: Ashburn & Leesburg, VA (verified responding edge)
                0 | 11 | 53 | 56 | 80 | 87 | 74 | 92 | 93 | 94 | 102 => Some("128.116.56.3"),

                // US West: San Jose / Santa Clara, CA (verified .129 upper /25 gateway)
                67 | 81 | 105 => Some("128.116.81.129"),

                // Europe: London, United Kingdom
                31 | 35 | 72 => Some("128.116.31.3"),

                // Europe: Frankfurt, Germany
                5 | 44 => Some("128.116.5.3"),

                // Europe: Paris & Amsterdam
                13 => Some("128.116.13.3"),
                21 => Some("128.116.21.3"),

                // Asia-Pacific: Manila, Philippines (verified .3 edge router)
                33 => Some("128.116.33.3"),

                // Asia-Pacific: Singapore
                46 | 50 | 54 | 97 => Some("128.116.50.3"),

                // Asia-Pacific: Tokyo, Japan
                55 | 120 => Some("128.116.120.3"),

                // Asia-Pacific: Sydney, Australia
                51 => Some("128.116.51.3"),

                // Asia-Pacific: Mumbai, India
                7 | 47 => Some("128.116.47.3"),

                _ => None,
            };
        }

        // Global anycast blocks (103.140.28/23, 141.193.3/24, 205.201.62/24) must NOT force a
        // fixed distant regional edge router (probe direct + local /24 gateways instead).
        None
    }

    #[cfg(windows)]
    fn icmp_ping_once_u32(target_ip_u32: u32, timeout_ms: u32) -> Option<u32> {
        // Exact Windows SDK IPExport.h layout (16B on x64, 8B on x86)
        #[repr(C)]
        #[allow(non_snake_case)]
        struct IpOptionInformation {
            Ttl: u8,
            Tos: u8,
            Flags: u8,
            OptionsSize: u8,
            OptionsData: *mut u8,
        }

        // Exact Windows SDK IPExport.h layout (40B on x64, 28B on x86)
        #[repr(C)]
        #[allow(non_snake_case)]
        struct IcmpEchoReply {
            Address: u32,
            Status: u32,
            RoundTripTime: u32,
            DataSize: u16,
            Reserved: u16,
            Data: *mut u8,
            Options: IpOptionInformation,
        }

        // Microsoft IcmpSendEcho requires >= sizeof(ICMP_ECHO_REPLY) + RequestSize + 8 bytes
        #[repr(C, align(8))]
        struct AlignedReplyBuf([u8; std::mem::size_of::<IcmpEchoReply>() + 5 + 24]);

        let send_data = [b'O', b'x', b'i', b'd', b'e'];
        let mut reply_buf = AlignedReplyBuf([0u8; std::mem::size_of::<IcmpEchoReply>() + 5 + 24]);

        let replies = icmp_native::send_echo_reused(
            target_ip_u32,
            &send_data,
            &mut reply_buf.0,
            timeout_ms,
        );

        if replies > 0 {
            let reply =
                unsafe { std::ptr::read_unaligned(reply_buf.0.as_ptr() as *const IcmpEchoReply) };
            if reply.Status == 0 {
                return Some(reply.RoundTripTime);
            }
        }
        None
    }

    #[cfg(windows)]
    fn icmp_ping_once(target_ip: &str, timeout_ms: u32) -> Option<u32> {
        let ipv4 = Ipv4Addr::from_str(target_ip).ok()?;
        let ip_u32 = u32::from_ne_bytes(ipv4.octets());
        Self::icmp_ping_once_u32(ip_u32, timeout_ms)
    }

    /// Measures live ICMP round-trip latency in milliseconds using Windows native iphlpapi.
    /// Uses a 550ms timeout so high-latency overseas datacenters (Manila, Mumbai, Sydney, Brazil)
    /// never drop out, and returns immediately on the FIRST valid reply without waiting for dead
    /// hosts to time out.
    #[cfg(windows)]
    pub fn measure_ping(ip_str: &str) -> Option<u32> {
        let ipv4 = Ipv4Addr::from_str(ip_str).ok()?;

        // Fast path: reuse the previously discovered winning ICMP endpoint for this server IP
        // with a single synchronous probe (zero thread fanout on steady-state polls).
        if let Some(winning_ip) = get_cached_icmp_winner(ip_str) {
            if let Some(rtt) = Self::icmp_ping_once(&winning_ip, 450) {
                return Some(rtt);
            }
            evict_cached_icmp_winner(ip_str);
        }

        let ip_bytes = ipv4.octets();

        // Build compact deduplicated target list tailored to Roblox vs generic hosts so we never
        // spray non-responding .1/.2 routers (which only trigger /24 ICMP rate limiting).
        let mut probe_targets: Vec<(Ipv4Addr, u32)> = Vec::with_capacity(5);
        let push_unique = |list: &mut Vec<(Ipv4Addr, u32)>, addr: Ipv4Addr| {
            let u = u32::from_ne_bytes(addr.octets());
            if !list.iter().any(|&(_, existing)| existing == u) {
                list.push((addr, u));
            }
        };

        if is_roblox_ip(ip_str) {
            if let Some(edge_ip_str) = Self::get_regional_edge_ip(ip_str) {
                if let Ok(edge_v4) = Ipv4Addr::from_str(edge_ip_str) {
                    push_unique(&mut probe_targets, edge_v4);
                }
            }
            // Roblox datacenter edge gateways: .3 (lower /25), .129 (upper /25), .4 (backup)
            for host in [3u8, 129, 4] {
                if host != ip_bytes[3] {
                    push_unique(
                        &mut probe_targets,
                        Ipv4Addr::from([ip_bytes[0], ip_bytes[1], ip_bytes[2], host]),
                    );
                }
            }
            push_unique(&mut probe_targets, ipv4);
        } else {
            push_unique(&mut probe_targets, ipv4);
            for host in [1u8, 3, 4] {
                if host != ip_bytes[3] && ip_bytes[0] != 127 {
                    push_unique(
                        &mut probe_targets,
                        Ipv4Addr::from([ip_bytes[0], ip_bytes[1], ip_bytes[2], host]),
                    );
                }
            }
        }

        if probe_targets.len() == 1 {
            let (addr, target) = probe_targets[0];
            if let Some(rtt) = Self::icmp_ping_once_u32(target, 550) {
                store_cached_icmp_winner(ip_str, addr.to_string());
                return Some(rtt);
            }
            return None;
        }

        // First-valid-reply-wins: returns in ~15-170ms as soon as the responsive gateway replies
        // instead of blocking on all silent hosts to hit the full timeout.
        let (tx, rx) = std::sync::mpsc::channel::<(Ipv4Addr, Option<u32>)>();
        let total = probe_targets.len();
        for (addr, target) in probe_targets {
            let tx_c = tx.clone();
            std::thread::spawn(move || {
                let _ = tx_c.send((addr, Self::icmp_ping_once_u32(target, 550)));
            });
        }
        drop(tx);

        let deadline = std::time::Instant::now() + Duration::from_millis(600);
        for _ in 0..total {
            let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            match rx.recv_timeout(remaining) {
                Ok((winner_addr, Some(rtt))) => {
                    store_cached_icmp_winner(ip_str, winner_addr.to_string());
                    return Some(rtt);
                }
                Ok((_, None)) => continue,
                Err(_) => break,
            }
        }
        None
    }

    #[cfg(not(windows))]
    pub fn measure_ping(_ip_str: &str) -> Option<u32> {
        None
    }

    fn game_name_cache() -> &'static std::sync::Mutex<HashMap<u64, String>> {
        static CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, String>>> = std::sync::OnceLock::new();
        CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
    }

    fn unreachable_strikes_cache() -> &'static std::sync::Mutex<HashMap<String, u8>> {
        static STRIKES: std::sync::OnceLock<std::sync::Mutex<HashMap<String, u8>>> = std::sync::OnceLock::new();
        STRIKES.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
    }

    /// Returns a cached Roblox experience name for `place_id` without making network requests
    pub fn get_cached_game_name(place_id: Option<u64>) -> Option<String> {
        let pid = place_id?;
        if pid == 0 {
            return None;
        }
        Self::game_name_cache()
            .lock()
            .ok()
            .and_then(|g| g.get(&pid).cloned())
    }

    /// Resolves a Roblox Place ID to its human-readable Experience / Game Name via Roblox APIs with in-memory caching
    pub fn resolve_game_name(place_id: u64) -> Option<String> {
        if place_id == 0 {
            return None;
        }
        if let Some(cached) = Self::get_cached_game_name(Some(place_id)) {
            return Some(cached);
        }

        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| {
                ureq::AgentBuilder::new()
                    .timeout_connect(std::time::Duration::from_millis(2000))
                    .timeout_read(std::time::Duration::from_millis(2500))
                    .user_agent("OxideStrap/0.1")
                    .build()
            });

        // 1. Resolve placeId -> universeId -> game name via official Roblox APIs
        let universe_url = format!(
            "https://apis.roblox.com/universes/v1/places/{}/universe",
            place_id
        );
        if let Ok(resp) = agent
            .get(&universe_url)
            .timeout(Duration::from_millis(2500))
            .call()
        {
            if let Ok(text) = resp.into_string() {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(univ_id) = val.get("universeId").and_then(|u| u.as_u64()) {
                        if univ_id > 0 {
                            let games_url = format!(
                                "https://games.roblox.com/v1/games?universeIds={}",
                                univ_id
                            );
                            if let Ok(g_resp) = agent
                                .get(&games_url)
                                .timeout(Duration::from_millis(2500))
                                .call()
                            {
                                if let Ok(g_text) = g_resp.into_string() {
                                    if let Ok(g_val) = serde_json::from_str::<serde_json::Value>(&g_text) {
                                        if let Some(name) = g_val
                                            .get("data")
                                            .and_then(|d| d.as_array())
                                            .and_then(|arr| arr.first())
                                            .and_then(|item| item.get("name"))
                                            .and_then(|n| n.as_str())
                                        {
                                            let clean = name.trim().to_string();
                                            if !clean.is_empty() {
                                                if let Ok(mut guard) = Self::game_name_cache().lock() {
                                                    bounded_cache_insert(
                                                        &mut guard,
                                                        place_id,
                                                        clean.clone(),
                                                        STATIC_LOOKUP_CACHE_CAP,
                                                    );
                                                }
                                                return Some(clean);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Fallback: place details endpoint
        let details_url = format!(
            "https://www.roblox.com/places/api-get-details?assetId={}",
            place_id
        );
        if let Ok(resp) = agent
            .get(&details_url)
            .timeout(Duration::from_millis(2500))
            .call()
        {
            if let Ok(text) = resp.into_string() {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(name) = val.get("Name").and_then(|n| n.as_str()) {
                        let clean = name.trim().to_string();
                        if !clean.is_empty() {
                            if let Ok(mut guard) = Self::game_name_cache().lock() {
                                bounded_cache_insert(
                                    &mut guard,
                                    place_id,
                                    clean.clone(),
                                    STATIC_LOOKUP_CACHE_CAP,
                                );
                            }
                            return Some(clean);
                        }
                    }
                }
            }
        }

        None
    }

    /// Probes a recorded game server for live ping (`ms`) and checks whether the server instance has closed.
    /// Returns `(ping_ms, is_closed)`.
    pub fn probe_server_status(
        ip_str: &str,
        place_id: Option<u64>,
        job_id: Option<&str>,
        timestamp: u64,
        is_currently_connected: bool,
    ) -> (Option<u32>, bool) {
        let key = format!("{}|{}", ip_str, job_id.unwrap_or(""));
        let ping_ms = Self::measure_ping(ip_str);

        if is_currently_connected {
            if let Ok(mut strikes) = Self::unreachable_strikes_cache().lock() {
                strikes.remove(&key);
            }
            return (ping_ms, false);
        }

        // Check if Roblox public server list indicates the job_id instance has shut down
        let now_secs = current_unix_secs();
        let age_secs = now_secs.saturating_sub(timestamp);
        if let (Some(pid), Some(jid)) = (place_id, job_id) {
            if pid > 0 && !jid.is_empty() && age_secs >= 30 {
                let api_closed = Self::is_job_closed_on_roblox_api(pid, jid, timestamp);
                if api_closed == Some(true) {
                    if let Ok(mut strikes) = Self::unreachable_strikes_cache().lock() {
                        strikes.remove(&key);
                    }
                    return (ping_ms, true);
                }
                // If a recorded server is 12+ hours old (e.g. 18 hours ago) and not confirmed active on the public list, prune it
                if age_secs >= 12 * 3600 && api_closed != Some(false) {
                    if let Ok(mut strikes) = Self::unreachable_strikes_cache().lock() {
                        strikes.remove(&key);
                    }
                    return (ping_ms, true);
                }
            }
        } else if age_secs >= 12 * 3600 {
            if let Ok(mut strikes) = Self::unreachable_strikes_cache().lock() {
                strikes.remove(&key);
            }
            return (ping_ms, true);
        }

        match ping_ms {
            Some(rtt) => {
                if let Ok(mut strikes) = Self::unreachable_strikes_cache().lock() {
                    strikes.remove(&key);
                }
                (Some(rtt), false)
            }
            None => {
                // Do NOT auto-prune live servers solely on ICMP timeout (many ISPs/firewalls/VPNs
                // drop ICMP echo while UDP game traffic remains fully reachable).
                (None, false)
            }
        }
    }

    pub fn is_job_closed_on_roblox_api(place_id: u64, job_id: &str, _timestamp: u64) -> Option<bool> {
        type ServerListCache = HashMap<u64, (u64, bool, Vec<String>)>;
        static SERVER_CACHE: std::sync::OnceLock<std::sync::Mutex<ServerListCache>> = std::sync::OnceLock::new();
        static LAST_SERVERS_API_CALL: std::sync::OnceLock<std::sync::Mutex<Option<std::time::Instant>>> =
            std::sync::OnceLock::new();

        let cache = SERVER_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
        let rate_limiter = LAST_SERVERS_API_CALL.get_or_init(|| std::sync::Mutex::new(None));

        let now = current_unix_secs();

        if let Ok(guard) = cache.lock() {
            if let Some((fetched_at, is_complete_page, ids)) = guard.get(&place_id) {
                if now.saturating_sub(*fetched_at) < 90 {
                    if ids.iter().any(|id| id == job_id) {
                        return Some(false);
                    }
                    if *is_complete_page {
                        return Some(true);
                    }
                    return None;
                }
            }
        }

        // Respect Roblox games.roblox.com/v1/games/{place_id}/servers/Public rate limit (~2-3 req / 10s)
        // without blocking ICMP ping probes across the batch: allow 1 uncached API query per 2.8s window.
        if let Ok(mut guard) = rate_limiter.lock() {
            if let Some(last) = *guard {
                if last.elapsed() < std::time::Duration::from_millis(2800) {
                    return None;
                }
            }
            *guard = Some(std::time::Instant::now());
        }

        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| {
                ureq::AgentBuilder::new()
                    .timeout_connect(std::time::Duration::from_millis(1800))
                    .timeout_read(std::time::Duration::from_millis(2000))
                    .user_agent("OxideStrap/0.1")
                    .build()
            });

        let url = format!(
            "https://games.roblox.com/v1/games/{}/servers/Public?limit=100",
            place_id
        );
        if let Ok(resp) = agent.get(&url).timeout(Duration::from_millis(2200)).call() {
            if let Ok(text) = resp.into_string() {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(data) = val.get("data").and_then(|d| d.as_array()) {
                        let next_cursor_is_null = val
                            .get("nextPageCursor")
                            .map(|c| c.is_null())
                            .unwrap_or(false);
                        let mut ids = Vec::with_capacity(data.len());
                        for item in data {
                            if let Some(id_str) = item.get("id").and_then(|i| i.as_str()) {
                                ids.push(id_str.to_string());
                            }
                        }
                        let found = ids.iter().any(|id| id == job_id);
                        if let Ok(mut guard) = cache.lock() {
                            if guard.len() >= STATIC_LOOKUP_CACHE_CAP {
                                guard.retain(|_, (fetched_at, _, _)| {
                                    now.saturating_sub(*fetched_at) < 90
                                });
                            }
                            bounded_cache_insert(
                                &mut guard,
                                place_id,
                                (now, next_cursor_is_null, ids),
                                STATIC_LOOKUP_CACHE_CAP,
                            );
                        }
                        if found {
                            return Some(false);
                        }
                        if next_cursor_is_null {
                            return Some(true);
                        }
                    }
                }
            }
        }
        None
    }

    /// Detects log lines emitted when a join attempt fails because the target game server instance has ended or is unavailable
    pub fn is_failed_join_or_ended_server_line(line: &str) -> bool {
        line.contains("sendAnalyticsBeforeLeave: sending event None_None")
            || line.contains("This experience has ended")
            || line.contains("server became unavailable")
            || line.contains("GameEnded")
            || line.contains("Error code: 524")
            || line.contains("Error code: 523")
            || line.contains("status: 524")
            || line.contains("status: 523")
    }

    /// Removes a closed/ended server from `AppState::server_history` when a join attempt into `(place_id, job_id)` fails
    pub fn prune_ended_server_on_join_failure(
        place_id: Option<u64>,
        job_id: Option<&str>,
    ) -> Option<String> {
        let _cfg_lock = crate::config::ConfigFileLock::acquire();
        let mut state = crate::config::AppState::load_raw();
        let target_pos = if let Some(jid) = job_id.filter(|s| !s.is_empty()) {
            state
                .server_history
                .iter()
                .position(|e| e.job_id.as_deref() == Some(jid))
        } else if let Some(pid) = place_id.filter(|&p| p > 0) {
            state
                .server_history
                .iter()
                .position(|e| e.place_id == Some(pid))
        } else {
            None
        };

        if let Some(pos) = target_pos {
            let removed = state.server_history.remove(pos);
            let title = removed.display_game_name();
            let desc = format!("{} ({} - {})", title, removed.server_ip, removed.location);
            let now_secs = current_unix_secs();
            state.last_auto_removed_server_notice = Some((desc.clone(), now_secs));
            let _ = state.save();
            return Some(desc);
        }
        None
    }

    /// Reads both `(UserId, Username)` from a LocalStorage `appStorage.json` file.
    pub fn detect_account_from_app_storage_file(path: &std::path::Path) -> Option<(Option<u64>, String)> {
        let content = std::fs::read_to_string(path).ok()?;
        let val: serde_json::Value = serde_json::from_str(&content).ok()?;
        let raw_name = val.get("Username").and_then(|v| v.as_str())?;
        let trimmed = raw_name.trim();
        if !(2..=32).contains(&trimmed.len()) {
            return None;
        }
        let user_id = val.get("UserId").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        });
        let clean_uid = user_id.filter(|&id| id > 0);
        Some((clean_uid, trimmed.to_string()))
    }

    /// Reads `(Option<UserId>, Username)` from `%LocalAppData%\Roblox\LocalStorage\appStorage.json`.
    /// Returns `None` inside test harnesses so live host credentials never leak into unit tests.
    pub fn detect_local_roblox_account() -> Option<(Option<u64>, String)> {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return None;
        }
        let app_storage = crate::config::Paths::roblox_dir()
            .join("LocalStorage")
            .join("appStorage.json");
        Self::detect_account_from_app_storage_file(&app_storage)
    }

    fn user_id_username_cache() -> &'static std::sync::Mutex<HashMap<u64, String>> {
        static CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<u64, String>>> =
            std::sync::OnceLock::new();
        CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
    }

    pub fn cache_user_id_username(user_id: u64, username: &str) {
        let clean = username.trim();
        if user_id == 0 || !(2..=32).contains(&clean.len()) {
            return;
        }
        if let Ok(mut guard) = Self::user_id_username_cache().lock() {
            bounded_cache_insert(
                &mut guard,
                user_id,
                clean.to_string(),
                STATIC_LOOKUP_CACHE_CAP,
            );
        }
    }

    pub fn get_cached_username_by_user_id(user_id: u64) -> Option<String> {
        if user_id == 0 {
            return None;
        }
        if let Ok(guard) = Self::user_id_username_cache().lock() {
            if let Some(name) = guard.get(&user_id) {
                return Some(name.clone());
            }
        }
        if let Some((Some(local_uid), local_name)) = Self::detect_local_roblox_account() {
            if local_uid == user_id {
                Self::cache_user_id_username(user_id, &local_name);
                return Some(local_name);
            }
        }
        None
    }

    /// Resolves a Roblox numeric UserId to its current `@username` via cache/local storage or `users.roblox.com`.
    pub fn resolve_username_by_user_id(user_id: u64) -> Option<String> {
        if user_id == 0 {
            return None;
        }
        if let Some(cached) = Self::get_cached_username_by_user_id(user_id) {
            return Some(cached);
        }
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return None;
        }
        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent().ok()?;
        let url = format!("https://users.roblox.com/v1/users/{}", user_id);
        let resp = agent
            .get(&url)
            .timeout(Duration::from_millis(2500))
            .call()
            .ok()?;
        let text = resp.into_string().ok()?;
        let val: serde_json::Value = serde_json::from_str(&text).ok()?;
        let raw_name = val.get("name").and_then(|v| v.as_str())?;
        let trimmed = raw_name.trim();
        if (2..=32).contains(&trimmed.len()) {
            Self::cache_user_id_username(user_id, trimmed);
            Some(trimmed.to_string())
        } else {
            None
        }
    }

    /// Formats a public server IP for UI, overlays, and toast alerts, masking it when Privacy Mode is enabled.
    pub fn format_server_ip_display(ip: &str, hide_ip: bool) -> String {
        if hide_ip {
            "[Hidden by Privacy Mode]".to_string()
        } else {
            ip.to_string()
        }
    }

    /// Handles detection of a newly joined server: resolves geolocation + ping in parallel and sends OS Toast immediately.
    #[allow(dead_code)]
    pub fn on_server_detected(
        ip: &str,
        enable_notification: bool,
        initial_ping: Option<u32>,
        pid: Option<u32>,
    ) {
        Self::on_server_detected_with_config(ip, enable_notification, initial_ping, pid, None);
    }

    /// Handles detection of a newly joined server while reusing caller's already-loaded `AppConfig`.
    /// Publishes `InGame` immediately for instant Tier 1A datacenters (<1ms), resolves ping in parallel,
    /// and honors optional session-generation cancellation so a stale thread can never overwrite `InMenu`
    /// or fire a stale toast after a server hop.
    pub fn on_server_detected_with_config(
        ip: &str,
        enable_notification: bool,
        initial_ping: Option<u32>,
        pid: Option<u32>,
        live_cfg: Option<&crate::config::AppConfig>,
    ) -> Option<u32> {
        Self::on_server_detected_cancellable(
            ip,
            enable_notification,
            initial_ping,
            pid,
            live_cfg,
            None,
        )
    }

    pub fn on_server_detected_cancellable(
        ip: &str,
        enable_notification: bool,
        initial_ping: Option<u32>,
        pid: Option<u32>,
        live_cfg: Option<&crate::config::AppConfig>,
        cancel_guard: Option<(&std::sync::atomic::AtomicU64, u64)>,
    ) -> Option<u32> {
        let is_cancelled = || {
            cancel_guard.map_or(false, |(gen_arc, expected)| {
                gen_arc.load(std::sync::atomic::Ordering::Acquire) != expected
            })
        };

        if is_cancelled() {
            return None;
        }

        // Fast-path: If RAM cache, persistent learned/verified cache, or Tier 1A knows the exact
        // datacenter instantaneously (<1us), publish `InGame` BEFORE waiting on ICMP ping so the
        // Dashboard shows the exact city in <1ms AND concurrent handshake/ICMP pings apply cleanly.
        let is_anycast = is_roblox_global_anycast_ip(ip);
        let tier1a_for_bg_verify = if !is_anycast && !has_fresh_persistent_datacenter_entry(ip) {
            lookup_roblox_datacenter(ip)
        } else {
            None
        };
        let instant_loc = if !is_anycast {
            get_cache()
                .lock()
                .ok()
                .and_then(|c| c.get(ip).cloned())
                .or_else(|| lookup_persistent_datacenter(ip))
                .or_else(|| tier1a_for_bg_verify.clone())
        } else {
            get_cache().lock().ok().and_then(|c| c.get(ip).cloned())
        };

        let (summary, ping) = if let Some(loc) = instant_loc {
            Self::cache_resolved_location(ip, &loc);
            let sum = loc.formatted_string();
            ActiveServerState::set_in_game(ip, &sum, initial_ping, pid);
            let measured = initial_ping.or_else(|| Self::measure_ping(ip));
            if is_cancelled() {
                return None;
            }
            if let Some(rtt) = measured {
                let _ = ActiveServerState::update_ping_for_pid_if_ip(pid, ip, rtt);
            }
            if let Some(t1_loc) = tier1a_for_bg_verify {
                Self::spawn_background_relocation_verify(ip, t1_loc, measured, pid);
            }
            (sum, measured)
        } else {
            // Unmapped or global anycast IP: measure ping first (or concurrently), then run Tier 2
            // native TTL traceroute + PTR using measured RTT for the tail-RTT physics guard.
            let measured = initial_ping.or_else(|| Self::measure_ping(ip));
            if is_cancelled() {
                return None;
            }
            let location = Self::resolve_location_with_rtt(ip, measured).unwrap_or_else(|| {
                ServerLocation {
                    ip: ip.to_string(),
                    country: "Unknown Location".to_string(),
                    region: String::new(),
                    city: String::new(),
                    isp: if is_roblox_ip(ip) {
                        Some("Roblox".to_string())
                    } else {
                        None
                    },
                }
            });
            if is_cancelled() {
                return None;
            }
            let sum = location.formatted_string();
            ActiveServerState::set_in_game(ip, &sum, measured, pid);
            (sum, measured)
        };

        if is_cancelled() {
            return None;
        }

        // Trigger configured server join notification channels with verified city + ping
        if enable_notification {
            let owned_cfg;
            let cfg = match live_cfg {
                Some(c) => c,
                None => {
                    owned_cfg = crate::config::AppConfig::load();
                    &owned_cfg
                }
            };
            if cfg.enable_server_notification
                && (cfg.server_notify_windows_toast || cfg.server_notify_top_right_overlay)
            {
                let title = "OxideStrap - Connected to Server";
                let ping_str = ping.map(|p| format!(" ({} ms)", p)).unwrap_or_default();
                let ip_display = Self::format_server_ip_display(ip, cfg.hide_server_ip);
                let message = format!("{}\nServer IP: {}{}", summary, ip_display, ping_str);
                OsNotifier::send_notification_with_options(
                    title,
                    &message,
                    cfg.server_notify_windows_toast,
                    cfg.server_notify_top_right_overlay,
                );
            }
        }

        ping
    }
}

fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Individual Roblox game session information for a specific PID
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Default)]
pub struct RobloxSession {
    pub pid: u32,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub user_id: Option<u64>,
    #[serde(default)]
    pub username_verified: bool,
    pub server_ip: Option<String>,
    pub server_location: Option<String>,
    pub ping_ms: Option<u32>,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub place_id: Option<u64>,
    pub status: crate::config::ServerStatus,
    pub updated_at: u64,
    #[serde(default)]
    pub log_file: Option<String>,
}

static INTRA_PROCESS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(windows)]
fn cached_active_state_mutex_handle() -> windows_sys::Win32::Foundation::HANDLE {
    static MUTEX_HANDLE: OnceLock<isize> = OnceLock::new();
    let raw = *MUTEX_HANDLE.get_or_init(|| {
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let name_str = if cfg!(test) {
            format!(
                "Local\\OxideStrap_ActiveState_Lock_Test_{}\0",
                std::process::id()
            )
        } else {
            "Local\\OxideStrap_ActiveState_Lock\0".to_string()
        };
        let name: Vec<u16> = name_str.encode_utf16().collect();
        unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) as isize }
    });
    raw as windows_sys::Win32::Foundation::HANDLE
}

/// Named mutex lock for safely coordinating read/write access to active_server.json
/// across multiple simultaneous Roblox watcher processes, reusing a process-lifetime Win32 mutex handle.
struct ActiveStateFileLock {
    _intra_guard: std::sync::MutexGuard<'static, ()>,
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(windows)]
    acquired: bool,
}

impl ActiveStateFileLock {
    fn acquire() -> Self {
        let guard = INTRA_PROCESS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::WaitForSingleObject;
            let handle = cached_active_state_mutex_handle();
            let mut acquired = false;
            if !handle.is_null() {
                let res = unsafe { WaitForSingleObject(handle, 5000) };
                // WAIT_OBJECT_0 = 0, WAIT_ABANDONED = 0x80
                if res == 0 || res == 0x80 {
                    acquired = true;
                }
            }
            ActiveStateFileLock {
                _intra_guard: guard,
                handle,
                acquired,
            }
        }
        #[cfg(not(windows))]
        {
            ActiveStateFileLock { _intra_guard: guard }
        }
    }
}

impl Drop for ActiveStateFileLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::ReleaseMutex;
            unsafe {
                if !self.handle.is_null() && self.acquired {
                    ReleaseMutex(self.handle);
                }
            }
        }
    }
}

/// Transient runtime active server state stored separately from state.json
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Default)]
pub struct ActiveServerState {
    #[serde(default)]
    pub pid: Option<u32>,
    pub ip: Option<String>,
    pub location: Option<String>,
    pub ping_ms: Option<u32>,
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub place_id: Option<u64>,
    pub status: crate::config::ServerStatus,
    pub updated_at: u64,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub sessions: HashMap<u32, RobloxSession>,
}

impl ActiveServerState {
    pub fn is_stale(&self) -> bool {
        // 1. If sessions map has entries, check if all sessions belong to dead processes
        if !self.sessions.is_empty() {
            let all_dead = self.sessions.values().all(|s| {
                s.pid != 0 && !crate::rpc::discord::DiscordRpc::is_process_running(s.pid)
            });
            if all_dead {
                return true;
            }
        } else if let Some(pid) = self.pid {
            // If associated with a PID, verify whether that specific process is still alive
            if pid != 0 && !crate::rpc::discord::DiscordRpc::is_process_running(pid) {
                return true;
            }
        }

        // 2. Check system boot time: state cannot have been written before this computer's boot
        #[cfg(all(windows, not(test)))]
        {
            let uptime_ms = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
            let uptime_secs = uptime_ms / 1000;
            let now = current_unix_secs();
            // If updated_at is older than system uptime (with 5s grace margin), it's from prior boot session
            if now.saturating_sub(self.updated_at) > uptime_secs + 5 {
                return true;
            }
        }

        false
    }

    fn sync_primary(&mut self) {
        if self.sessions.is_empty() {
            if self.pid.is_some() || self.status != crate::config::ServerStatus::InGame {
                self.ip = None;
                self.location = None;
                self.ping_ms = None;
                if self.pid.is_some() {
                    self.status = crate::config::ServerStatus::NotRunning;
                    self.pid = None;
                }
            }
            return;
        }
        let primary = self.sessions.values().max_by_key(|s| {
            let priority = match s.status {
                crate::config::ServerStatus::InGame => 3,
                crate::config::ServerStatus::Connecting => 2,
                crate::config::ServerStatus::InMenu => 1,
                crate::config::ServerStatus::NotRunning => 0,
            };
            (priority, s.updated_at)
        });

        if let Some(p) = primary {
            self.pid = Some(p.pid);
            if p.status == crate::config::ServerStatus::InGame {
                self.ip = p.server_ip.clone();
                self.location = p.server_location.clone();
                self.ping_ms = p.ping_ms;
                self.job_id = p.job_id.clone();
                self.place_id = p.place_id;
            } else {
                self.ip = None;
                self.location = None;
                self.ping_ms = None;
                if p.job_id.is_some() {
                    self.job_id = p.job_id.clone();
                }
                if p.place_id.is_some() {
                    self.place_id = p.place_id;
                }
            }
            self.status = p.status;
            self.username = p.username.clone();
            self.updated_at = p.updated_at;
        } else {
            self.ip = None;
            self.location = None;
            self.ping_ms = None;
            self.status = crate::config::ServerStatus::NotRunning;
            self.pid = None;
        }
    }

    fn load_raw_or_default() -> Self {
        let path = crate::config::Paths::server_state_file();
        if path.exists() {
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(state) = serde_json::from_str::<ActiveServerState>(&content) {
                    return state;
                }
            }
        }
        ActiveServerState::default()
    }

    pub fn format_hud_reshow_payload(&self, cfg: &crate::config::AppConfig) -> Option<(String, String)> {
        if self.status != crate::config::ServerStatus::InGame {
            return None;
        }
        let loc = self
            .location
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Connected to Roblox Game Server");
        let ip_disp = self
            .ip
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|ip| ServerTracker::format_server_ip_display(ip, cfg.hide_server_ip))
            .unwrap_or_else(|| "Unavailable".to_string());
        let ping_str = self
            .ping_ms
            .map(|p| format!(" ({} ms)", p))
            .unwrap_or_default();
        Some((
            "OxideStrap - Connected to Server".to_string(),
            format!("{}\nServer IP: {}{}", loc, ip_disp, ping_str),
        ))
    }

    pub fn load_hud_reshow_payload(cfg: &crate::config::AppConfig) -> Option<(String, String)> {
        if let Some(payload) = Self::load().and_then(|s| s.format_hud_reshow_payload(cfg)) {
            return Some(payload);
        }
        Self::recover_active_session_from_live_logs()
            .and_then(|s| s.format_hud_reshow_payload(cfg))
    }

    /// Scans a single live Roblox Player log file from start to end using UTF-8-lossy byte reads
    /// and reconstructs the current `InGame` `RobloxSession` non-blockingly (cached / Tier 1A /
    /// history / Tier 2B without synchronous ICMP/traceroute on UI threads).
    pub fn parse_live_log_session(
        log_path: &std::path::Path,
        pid: u32,
    ) -> Option<RobloxSession> {
        use std::io::{BufRead, BufReader};

        let file = std::fs::File::open(log_path).ok()?;
        let mut reader = BufReader::with_capacity(16 * 1024, file);
        let mut raw_buf: Vec<u8> = Vec::with_capacity(512);
        let mut latest_ip: Option<String> = None;
        let mut latest_ping: Option<u32> = None;
        let mut latest_handshake_ping: Option<u32> = None;
        let mut latest_job_id: Option<String> = None;
        let mut latest_place_id: Option<u64> = None;
        let mut latest_username: Option<String> = None;
        let mut latest_user_id: Option<u64> = None;
        let mut pending_handshake: Vec<(String, f64)> = Vec::new();

        loop {
            raw_buf.clear();
            let n = reader.read_until(b'\n', &mut raw_buf).ok()?;
            if n == 0 {
                break;
            }
            let line = String::from_utf8_lossy(&raw_buf);
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(hs) = ServerTracker::extract_handshake_rtt(trimmed, &mut pending_handshake)
            {
                latest_handshake_ping = Some(hs);
            }
            if let Some(uname) = ServerTracker::extract_username(trimmed) {
                latest_username = Some(uname);
            }
            if let Some(uid) = ServerTracker::extract_user_id(trimmed) {
                latest_user_id = Some(uid);
            }
            if ServerTracker::is_join_attempt_event(trimmed) {
                latest_ip = None;
                latest_ping = None;
                if trimmed.contains("! Joining game")
                    || trimmed.contains("launchUGCGame")
                    || trimmed.contains("doTeleport")
                {
                    latest_job_id = None;
                }
            }
            if let Some(jid) = ServerTracker::extract_job_id(trimmed) {
                latest_job_id = Some(jid);
            }
            if let Some(plid) = ServerTracker::extract_place_id(trimmed)
                .or_else(|| crate::rpc::discord::DiscordRpc::extract_place_id(trimmed))
            {
                latest_place_id = Some(plid);
            }
            if let Some(p) = ServerTracker::extract_ping(trimmed) {
                latest_ping = Some(p);
            }
            if ServerTracker::is_hard_leave_event(trimmed) {
                latest_ip = None;
                latest_ping = None;
                latest_handshake_ping = None;
                latest_job_id = None;
            } else if ServerTracker::is_soft_disconnect_event(trimmed) {
                // Soft per-socket disconnects (e.g. old server socket closing during a teleport)
                // must NEVER wipe a newly established InGame server IP!
            } else if let Some(ip) = ServerTracker::extract_server_ip(trimmed) {
                latest_ip = Some(ip);
            }
        }

        let server_ip = latest_ip?;
        let history = crate::config::AppState::load_raw().server_history;
        let hist_match = history.iter().find(|h| {
            h.server_ip == server_ip
                && latest_job_id
                    .as_deref()
                    .map_or(true, |jid| h.job_id.as_deref() == Some(jid))
        });

        // Non-blocking: use history / log / handshake ping without synchronous ICMP on UI thread
        let ping_ms = hist_match
            .and_then(|h| h.ping_ms)
            .or(latest_ping)
            .or(latest_handshake_ping);

        // Non-blocking: resolve from in-memory cache / persistent DC / Tier 1A / history / Tier 2B
        // without running synchronous traceroute/PTR probes on the UI thread.
        let is_anycast = is_roblox_global_anycast_ip(&server_ip);
        let location = if let Ok(cache) = get_cache().lock() {
            cache.get(&server_ip).map(|l| l.formatted_string())
        } else {
            None
        }
        .or_else(|| {
            if is_anycast {
                None
            } else {
                lookup_persistent_datacenter(&server_ip).map(|l| l.formatted_string())
            }
        })
        .or_else(|| {
            if is_anycast {
                None
            } else {
                lookup_roblox_datacenter(&server_ip).map(|l| l.formatted_string())
            }
        })
        .or_else(|| {
            hist_match
                .map(|h| h.location.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            if is_anycast {
                None
            } else {
                lookup_roblox_historical_soft_fallback(&server_ip).map(|l| l.formatted_string())
            }
        })
        .unwrap_or_else(|| {
            if is_anycast {
                "Roblox Edge Anycast (Roblox)".to_string()
            } else {
                "Roblox Global Network (Roblox)".to_string()
            }
        });

        let resolved_username = latest_username
            .or_else(|| latest_user_id.and_then(ServerTracker::get_cached_username_by_user_id))
            .or_else(|| hist_match.and_then(|h| h.username.clone()));

        let log_file = log_path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string);

        Some(RobloxSession {
            pid,
            username: resolved_username,
            user_id: latest_user_id,
            username_verified: latest_user_id.is_some(),
            server_ip: Some(server_ip),
            server_location: Some(location),
            ping_ms,
            job_id: latest_job_id,
            place_id: latest_place_id,
            status: crate::config::ServerStatus::InGame,
            updated_at: current_unix_secs(),
            log_file,
        })
    }

    /// Live self-healing fallback: when `RobloxPlayerBeta.exe` is genuinely running in-game
    /// but `active_server.json` is missing or empty (e.g. Roblox was launched directly without
    /// OxideStrap, or transient state was cleared externally), reconstructs and persists the
    /// active session straight from the live Player log file matched to its owning PID via TIDs.
    pub fn recover_active_session_from_live_logs() -> Option<Self> {
        if crate::launcher::gpu_driver::is_test_harness_active() {
            return None;
        }
        let live_pids: Vec<u32> = crate::launcher::process::find_roblox_pids()
            .into_iter()
            .filter(|&pid| !crate::launcher::process::is_tray_launch_process(pid))
            .collect();
        if live_pids.is_empty() {
            return None;
        }

        let logs_dir = crate::config::Paths::roblox_logs_dir();
        if !logs_dir.is_dir() {
            return None;
        }

        let oldest_proc_start = live_pids
            .iter()
            .filter_map(|&pid| crate::rpc::discord::DiscordRpc::get_process_creation_time(pid))
            .min();
        let min_log_time = oldest_proc_start.and_then(|t| t.checked_sub(Duration::from_secs(45)));

        let mut candidates: Vec<(std::time::SystemTime, std::path::PathBuf)> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&logs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !fname.ends_with(".log")
                    || fname.contains("CrashHandler")
                    || !fname.contains("Player")
                {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                let origin_time =
                    crate::rpc::discord::LogTailer::parse_roblox_log_filename_time(&path)
                        .or_else(|| meta.created().ok())
                        .unwrap_or(modified);
                if let Some(min_t) = min_log_time {
                    if origin_time < min_t {
                        continue;
                    }
                }
                candidates.push((modified, path));
            }
        }
        if candidates.is_empty() {
            return None;
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0));

        // Match candidate logs to owning PIDs via live Win32 thread IDs before claiming
        let pid_threads: Vec<(u32, HashSet<u32>)> = live_pids
            .iter()
            .map(|&pid| (pid, crate::rpc::discord::DiscordRpc::get_process_threads(pid)))
            .collect();

        for (_, log_path) in candidates.into_iter().take(6) {
            let log_tids = crate::rpc::discord::LogTailer::extract_log_thread_ids(&log_path);
            let matched_pid = pid_threads
                .iter()
                .find(|(_, tids)| log_tids.iter().any(|t| tids.contains(t)))
                .map(|(pid, _)| *pid)
                .or_else(|| {
                    if live_pids.len() == 1 {
                        Some(live_pids[0])
                    } else {
                        None
                    }
                });
            let Some(owner_pid) = matched_pid else {
                continue;
            };
            if let Some(session) = Self::parse_live_log_session(&log_path, owner_pid) {
                if let (Some(ref ip), Some(ref loc)) =
                    (&session.server_ip, &session.server_location)
                {
                    Self::update_session_game_info(
                        session.pid,
                        session.job_id.as_deref(),
                        session.place_id,
                    );
                    if let Some(ref uname) = session.username {
                        Self::update_session_username(session.pid, uname);
                    }
                    if let Some(ref lf) = session.log_file {
                        Self::claim_log_file(session.pid, lf);
                    }
                    Self::set_in_game(ip, loc, session.ping_ms, Some(session.pid));
                    return Self::load();
                }
            }
        }
        None
    }

    pub fn load() -> Option<Self> {
        let _lock = ActiveStateFileLock::acquire();
        let path = crate::config::Paths::server_state_file();
        if path.exists() {
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Ok(mut state) = serde_json::from_str::<ActiveServerState>(&content) {
                    if state.is_stale() {
                        Self::clear_unlocked();
                        return None;
                    }

                    let orig_count = state.sessions.len();
                    // Prune any dead process sessions from registry
                    state.sessions.retain(|&pid, _| {
                        pid == 0 || crate::rpc::discord::DiscordRpc::is_process_running(pid)
                    });

                    // Synthesize session if loaded from legacy format without sessions map
                    if state.sessions.is_empty() && state.pid.is_some() && state.pid != Some(0) {
                        let p = state.pid.unwrap();
                        state.sessions.insert(p, RobloxSession {
                            pid: p,
                            username: state.username.clone(),
                            server_ip: state.ip.clone(),
                            server_location: state.location.clone(),
                            ping_ms: state.ping_ms,
                            job_id: state.job_id.clone(),
                            place_id: state.place_id,
                            status: state.status,
                            updated_at: state.updated_at,
                            ..Default::default()
                        });
                    }

                    if orig_count != state.sessions.len() && !state.sessions.is_empty() && orig_count > 0 {
                        state.sync_primary();
                        let _ = state.save_unlocked();
                    } else if state.sessions.is_empty() && orig_count > 0 {
                        Self::clear_unlocked();
                        return None;
                    }

                    state.sync_primary();
                    return Some(state);
                }
            }
        }
        None
    }

    fn save_unlocked(&self) -> std::io::Result<()> {
        let _ = crate::config::Paths::ensure_directories();
        let json = serde_json::to_string(self)?;
        let target_path = crate::config::Paths::server_state_file();
        if let Some(parent) = target_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_path = target_path.with_extension(format!("tmp.{}.{}", std::process::id(), count));

        std::fs::write(&tmp_path, &json)?;

        let mut last_err: Option<std::io::Error> = None;
        for attempt in 0..15u32 {
            match std::fs::rename(&tmp_path, &target_path) {
                Ok(()) => {
                    last_err = None;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 14 {
                        std::thread::sleep(std::time::Duration::from_millis(8));
                    }
                }
            }
        }

        if let Some(err) = last_err {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn save(&self) -> std::io::Result<()> {
        let _lock = ActiveStateFileLock::acquire();
        self.save_unlocked()
    }

    fn clear_unlocked() {
        let path = crate::config::Paths::server_state_file();
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn clear() {
        if !crate::config::Paths::server_state_file().exists() {
            return;
        }
        let _lock = ActiveStateFileLock::acquire();
        Self::clear_unlocked();
    }

    pub fn get_active_sessions() -> Vec<RobloxSession> {
        let loaded = Self::load().or_else(|| {
            use std::sync::atomic::{AtomicU64, Ordering};
            static LAST_RECOVERY_ATTEMPT: AtomicU64 = AtomicU64::new(0);
            if crate::launcher::gpu_driver::is_test_harness_active() {
                return None;
            }
            let now = current_unix_secs();
            let prev = LAST_RECOVERY_ATTEMPT.load(Ordering::Relaxed);
            if now.saturating_sub(prev) < 4 {
                return None;
            }
            LAST_RECOVERY_ATTEMPT.store(now, Ordering::Relaxed);
            Self::recover_active_session_from_live_logs()
        });
        if let Some(state) = loaded {
            if !state.sessions.is_empty() {
                let mut list: Vec<RobloxSession> = state.sessions.into_values().collect();
                list.sort_by_key(|s| s.pid);
                return list;
            } else if state.status != crate::config::ServerStatus::NotRunning {
                return vec![RobloxSession {
                    pid: state.pid.unwrap_or(0),
                    username: state.username,
                    server_ip: state.ip,
                    server_location: state.location,
                    ping_ms: state.ping_ms,
                    job_id: state.job_id,
                    place_id: state.place_id,
                    status: state.status,
                    updated_at: state.updated_at,
                    ..Default::default()
                }];
            }
        }
        Vec::new()
    }

    /// Associates a session with a parsed Roblox numeric `user_id`.
    /// Immediately applies any cached/matching local username; otherwise clears any unverified
    /// `appStorage.json` fallback username so a different account from an old login is never stamped.
    pub fn set_session_user_id_pending(pid: Option<u32>, user_id: u64) -> Option<String> {
        let resolved_cached = ServerTracker::get_cached_username_by_user_id(user_id);
        let history_target = {
            let _lock = ActiveStateFileLock::acquire();
            let mut state = Self::load_raw_or_default();
            let now = current_unix_secs();
            if let Some(p) = pid {
                let session = state.sessions.entry(p).or_insert_with(|| RobloxSession {
                    pid: p,
                    status: crate::config::ServerStatus::Connecting,
                    updated_at: now,
                    ..Default::default()
                });
                let switched_uid = session.user_id.is_some() && session.user_id != Some(user_id);
                session.user_id = Some(user_id);
                session.updated_at = now;
                if let Some(ref name) = resolved_cached {
                    session.username = Some(name.clone());
                    session.username_verified = true;
                    if state.pid == Some(p) || state.pid.is_none() {
                        state.username = Some(name.clone());
                    }
                } else if switched_uid || !session.username_verified {
                    session.username = None;
                    session.username_verified = false;
                    if state.pid == Some(p) || state.pid.is_none() {
                        state.username = None;
                    }
                }
                let meta = (
                    session.place_id.or(state.place_id),
                    session.job_id.clone().or_else(|| state.job_id.clone()),
                    session.server_ip.clone().or_else(|| state.ip.clone()),
                );
                state.sync_primary();
                let _ = state.save_unlocked();
                meta
            } else {
                if let Some(ref name) = resolved_cached {
                    state.username = Some(name.clone());
                } else {
                    state.username = None;
                }
                state.updated_at = now;
                let meta = (state.place_id, state.job_id.clone(), state.ip.clone());
                let _ = state.save_unlocked();
                meta
            }
        };

        if let Some(ref name) = resolved_cached {
            if history_target.2.is_some() || history_target.1.is_some() {
                crate::config::AppState::update_server_history_username(
                    history_target.0,
                    history_target.1.as_deref(),
                    history_target.2.as_deref(),
                    name,
                );
            }
        }
        resolved_cached
    }

    /// Updates a session's authoritative account username (and optional user_id) and propagates
    /// it to both `active_server.json` and matching entries in `server_history`.
    pub fn update_session_verified_account(pid: Option<u32>, user_id: Option<u64>, username: &str) {
        let clean = username.trim();
        if clean.is_empty() {
            return;
        }
        if let Some(uid) = user_id {
            ServerTracker::cache_user_id_username(uid, clean);
        }
        let (sess_place, sess_job, sess_ip) = {
            let _lock = ActiveStateFileLock::acquire();
            let mut state = Self::load_raw_or_default();
            let now = current_unix_secs();
            if let Some(p) = pid {
                let session = state.sessions.entry(p).or_insert_with(|| RobloxSession {
                    pid: p,
                    status: crate::config::ServerStatus::InMenu,
                    updated_at: now,
                    ..Default::default()
                });
                if let Some(uid) = user_id {
                    session.user_id = Some(uid);
                }
                session.username = Some(clean.to_string());
                session.username_verified = true;
                session.updated_at = now;
                if state.pid == Some(p) || state.pid.is_none() {
                    state.username = Some(clean.to_string());
                }
                let meta = (
                    session.place_id.or(state.place_id),
                    session.job_id.clone().or_else(|| state.job_id.clone()),
                    session.server_ip.clone().or_else(|| state.ip.clone()),
                );
                state.sync_primary();
                let _ = state.save_unlocked();
                meta
            } else {
                state.username = Some(clean.to_string());
                state.updated_at = now;
                for session in state.sessions.values_mut() {
                    if user_id.is_none() || session.user_id == user_id || session.user_id.is_none() {
                        if let Some(uid) = user_id {
                            session.user_id = Some(uid);
                        }
                        session.username = Some(clean.to_string());
                        session.username_verified = true;
                    }
                }
                let meta = (state.place_id, state.job_id.clone(), state.ip.clone());
                let _ = state.save_unlocked();
                meta
            }
        };

        if sess_ip.is_some() || sess_job.is_some() {
            crate::config::AppState::update_server_history_username(
                sess_place,
                sess_job.as_deref(),
                sess_ip.as_deref(),
                clean,
            );
        }
    }

    pub fn update_session_username(pid: u32, username: &str) {
        Self::update_session_verified_account(Some(pid), None, username);
    }

    pub fn update_session_game_info(pid: u32, job_id: Option<&str>, place_id: Option<u64>) {
        // Release ActiveStateFileLock BEFORE touching AppState (ConfigFileLock) to prevent AB-BA lock inversion
        let (session_ip, session_job) = {
            let _lock = ActiveStateFileLock::acquire();
            let mut state = Self::load_raw_or_default();
            let now = current_unix_secs();
            let session = state.sessions.entry(pid).or_insert_with(|| RobloxSession {
                pid,
                status: crate::config::ServerStatus::Connecting,
                updated_at: now,
                ..Default::default()
            });
            if let Some(jid) = job_id {
                session.job_id = Some(jid.to_string());
                state.job_id = Some(jid.to_string());
            }
            if let Some(p_id) = place_id {
                session.place_id = Some(p_id);
                state.place_id = Some(p_id);
            }
            session.updated_at = now;
            let meta = (session.server_ip.clone(), session.job_id.clone());
            state.sync_primary();
            let _ = state.save_unlocked();
            meta
        };

        // Also persist to AppState on disk under ConfigFileLock, matching server_history entry by
        // this session's server_ip / job_id instead of blindly mutating server_history[0].
        let _cfg_lock = crate::config::ConfigFileLock::acquire();
        let mut app_state = crate::config::AppState::load_raw();
        let mut changed = false;
        if let Some(jid) = job_id {
            app_state.last_job_id = Some(jid.to_string());
            changed = true;
        }
        if let Some(p_id) = place_id {
            app_state.last_place_id = Some(p_id);
            changed = true;
        }
        let target_hist = app_state.server_history.iter_mut().find(|h| {
            let job_matches = session_job
                .as_deref()
                .map_or(false, |jid| h.job_id.as_deref() == Some(jid));
            let ip_matches = session_ip
                .as_deref()
                .map_or(false, |ip| h.server_ip == ip);
            job_matches || ip_matches
        });
        if let Some(hist) = target_hist {
            if let Some(p_id) = place_id {
                if hist.place_id.is_none() {
                    hist.place_id = Some(p_id);
                    changed = true;
                }
            }
            if let Some(jid) = job_id {
                if hist.job_id.is_none() {
                    hist.job_id = Some(jid.to_string());
                    changed = true;
                }
            }
        }
        if changed {
            let _ = app_state.save();
        }
    }

    pub fn set_in_menu(pid: Option<u32>) {
        let _lock = ActiveStateFileLock::acquire();
        let mut state = Self::load_raw_or_default();
        let now = current_unix_secs();
        if let Some(p) = pid {
            let session = state.sessions.entry(p).or_insert_with(|| RobloxSession {
                pid: p,
                ..Default::default()
            });
            session.server_ip = None;
            session.server_location = None;
            session.ping_ms = None;
            session.job_id = None;
            session.place_id = None;
            session.status = crate::config::ServerStatus::InMenu;
            session.updated_at = now;
        } else {
            // Prune dead PIDs only; NEVER wipe live sibling multi-instance sessions on None PID
            state.sessions.retain(|&p, _| {
                p != 0 && crate::rpc::discord::DiscordRpc::is_process_running(p)
            });
            if state.sessions.is_empty() {
                state.pid = None;
                state.ip = None;
                state.location = None;
                state.ping_ms = None;
                state.job_id = None;
                state.place_id = None;
                state.status = crate::config::ServerStatus::InMenu;
                state.updated_at = now;
            }
        }
        state.sync_primary();
        let _ = state.save_unlocked();
    }

    pub fn set_connecting(pid: Option<u32>) {
        let _lock = ActiveStateFileLock::acquire();
        let mut state = Self::load_raw_or_default();
        let now = current_unix_secs();
        if let Some(p) = pid {
            let session = state.sessions.entry(p).or_insert_with(|| RobloxSession {
                pid: p,
                ..Default::default()
            });
            session.server_ip = None;
            session.server_location = None;
            session.ping_ms = None;
            session.status = crate::config::ServerStatus::Connecting;
            session.updated_at = now;
        } else {
            state.sessions.retain(|&p, _| {
                p != 0 && crate::rpc::discord::DiscordRpc::is_process_running(p)
            });
            if state.sessions.is_empty() {
                state.pid = None;
                state.ip = None;
                state.location = None;
                state.ping_ms = None;
                state.status = crate::config::ServerStatus::Connecting;
                state.updated_at = now;
            }
        }
        state.sync_primary();
        let _ = state.save_unlocked();
    }

    pub fn set_in_game(ip: &str, location: &str, ping_ms: Option<u32>, pid: Option<u32>) {
        let (recorded_place, recorded_job, recorded_user, recorded_ping) = {
            let _lock = ActiveStateFileLock::acquire();
            let mut state = Self::load_raw_or_default();
            let now = current_unix_secs();
            let local_account = ServerTracker::detect_local_roblox_account();
            let (sess_place, sess_job, sess_user, eff_ping) = if let Some(p) = pid {
                let session = state.sessions.entry(p).or_insert_with(|| RobloxSession {
                    pid: p,
                    ..Default::default()
                });
                let same_server = session.server_ip.as_deref() == Some(ip);
                session.server_ip = Some(ip.to_string());
                session.server_location = Some(location.to_string());
                // Only preserve prior ping if staying on the EXACT same server IP (never bleed
                // Server A's 22ms ping onto Server B on a server hop!)
                let next_ping = ping_ms.or_else(|| if same_server { session.ping_ms } else { None });
                session.ping_ms = next_ping;
                if let Some(uid) = session.user_id {
                    if !session.username_verified {
                        if let Some(resolved) = ServerTracker::get_cached_username_by_user_id(uid) {
                            session.username = Some(resolved);
                            session.username_verified = true;
                        } else if let Some((Some(local_uid), ref local_name)) = local_account {
                            if local_uid == uid {
                                session.username = Some(local_name.clone());
                                session.username_verified = true;
                            }
                        }
                    }
                } else if session.username.is_none() {
                    session.username = local_account.as_ref().map(|(_, u)| u.clone());
                }
                session.status = crate::config::ServerStatus::InGame;
                session.updated_at = now;
                state.pid = Some(p);
                (
                    session.place_id.or(state.place_id),
                    session.job_id.clone().or_else(|| state.job_id.clone()),
                    session.username.clone(),
                    next_ping,
                )
            } else {
                // Prune dead PIDs only; preserve any live sibling multi-instance sessions
                state.sessions.retain(|&p, _| {
                    p != 0 && crate::rpc::discord::DiscordRpc::is_process_running(p)
                });
                if state.sessions.is_empty() {
                    state.pid = None;
                }
                (
                    state.place_id,
                    state.job_id.clone(),
                    local_account.map(|(_, u)| u).or_else(|| state.username.clone()),
                    ping_ms,
                )
            };
            if pid.is_some() || state.sessions.is_empty() {
                state.ip = Some(ip.to_string());
                state.location = Some(location.to_string());
                state.ping_ms = eff_ping;
                state.username = sess_user.clone();
                state.status = crate::config::ServerStatus::InGame;
                state.updated_at = now;
            }
            state.sync_primary();
            let _ = state.save_unlocked();
            (sess_place, sess_job, sess_user, eff_ping)
        };

        crate::config::AppState::record_server_history_with_user(
            ip,
            location,
            recorded_ping,
            recorded_place,
            recorded_job,
            recorded_user,
        );
    }

    #[allow(dead_code)]
    pub fn update_ping(ping_ms: u32) {
        let _ = Self::update_ping_for_pid(None, ping_ms);
    }

    /// Fast-path watcher ping publisher: skips mutex locking and `active_server.json`
    /// read/write completely when `ping_ms` matches `last_published_ping_ms`, while
    /// ONLY caching `last_published_ping_ms` when the ping was actually applied to an active
    /// `InGame` session (prevents permanent "Measuring..." deadlock if called during `Connecting`).
    pub fn update_ping_if_changed(
        pid: Option<u32>,
        ping_ms: u32,
        last_published_ping_ms: &mut Option<u32>,
    ) -> bool {
        if *last_published_ping_ms == Some(ping_ms) {
            return false;
        }
        if Self::update_ping_for_pid(pid, ping_ms) {
            *last_published_ping_ms = Some(ping_ms);
            true
        } else {
            false
        }
    }

    /// Updates ping for `pid` only if the active session is `InGame` AND still connected to
    /// `expected_ip` (prevents delayed probes from stamping an old server's ping after a hop).
    pub fn update_ping_for_pid_if_ip(
        pid: Option<u32>,
        expected_ip: &str,
        ping_ms: u32,
    ) -> bool {
        Self::update_ping_for_pid_inner(pid, Some(expected_ip), ping_ms)
    }

    /// Updates live location for `pid` only if the active session is `InGame` AND still connected
    /// to `expected_ip`, and heals matching entries in persistent `server_history`.
    pub fn update_location_for_pid_if_ip(
        pid: Option<u32>,
        expected_ip: &str,
        new_location: &str,
    ) -> bool {
        let clean_loc = new_location.trim();
        if expected_ip.trim().is_empty() || clean_loc.is_empty() {
            return false;
        }
        let updated_live = {
            let _lock = ActiveStateFileLock::acquire();
            let mut state = Self::load_raw_or_default();
            let now = current_unix_secs();
            let mut matched = false;
            let mut changed = false;

            if let Some(p) = pid {
                if let Some(session) = state.sessions.get_mut(&p) {
                    if session.status == crate::config::ServerStatus::InGame
                        && session.server_ip.as_deref() == Some(expected_ip)
                    {
                        matched = true;
                        if session.server_location.as_deref() != Some(clean_loc) {
                            session.server_location = Some(clean_loc.to_string());
                            session.updated_at = now;
                            changed = true;
                        }
                    }
                } else if state.sessions.is_empty()
                    && state.status == crate::config::ServerStatus::InGame
                    && state.ip.as_deref() == Some(expected_ip)
                {
                    matched = true;
                    if state.location.as_deref() != Some(clean_loc) {
                        state.location = Some(clean_loc.to_string());
                        state.updated_at = now;
                        changed = true;
                    }
                }
            } else if !state.sessions.is_empty() {
                for session in state.sessions.values_mut() {
                    if session.status == crate::config::ServerStatus::InGame
                        && session.server_ip.as_deref() == Some(expected_ip)
                    {
                        matched = true;
                        if session.server_location.as_deref() != Some(clean_loc) {
                            session.server_location = Some(clean_loc.to_string());
                            session.updated_at = now;
                            changed = true;
                        }
                    }
                }
            } else if state.status == crate::config::ServerStatus::InGame
                && state.ip.as_deref() == Some(expected_ip)
            {
                matched = true;
                if state.location.as_deref() != Some(clean_loc) {
                    state.location = Some(clean_loc.to_string());
                    state.updated_at = now;
                    changed = true;
                }
            }

            if changed {
                state.sync_primary();
                let _ = state.save_unlocked();
            }
            matched
        };

        crate::config::AppState::update_server_history_location(expected_ip, clean_loc);
        updated_live
    }

    /// Returns `true` if an active `InGame` session existed (either updated or already matching
    /// `ping_ms`), or `false` if dropped because the session was not `InGame` yet.
    pub fn update_ping_for_pid(pid: Option<u32>, ping_ms: u32) -> bool {
        Self::update_ping_for_pid_inner(pid, None, ping_ms)
    }

    fn update_ping_for_pid_inner(
        pid: Option<u32>,
        expected_ip: Option<&str>,
        ping_ms: u32,
    ) -> bool {
        let _lock = ActiveStateFileLock::acquire();
        let mut state = Self::load_raw_or_default();
        let now = current_unix_secs();
        let mut matched_in_game = false;
        let mut changed = false;

        if let Some(p) = pid {
            if let Some(session) = state.sessions.get_mut(&p) {
                let ip_ok = expected_ip.map_or(true, |exp| session.server_ip.as_deref() == Some(exp));
                if session.status == crate::config::ServerStatus::InGame && ip_ok {
                    matched_in_game = true;
                    if session.ping_ms == Some(ping_ms) {
                        return true;
                    }
                    session.ping_ms = Some(ping_ms);
                    session.updated_at = now;
                    changed = true;
                }
            } else if state.sessions.is_empty()
                && state.status == crate::config::ServerStatus::InGame
                && expected_ip.map_or(true, |exp| state.ip.as_deref() == Some(exp))
            {
                matched_in_game = true;
                if state.ping_ms == Some(ping_ms) {
                    return true;
                }
                state.ping_ms = Some(ping_ms);
                state.updated_at = now;
                changed = true;
            }
        } else if !state.sessions.is_empty() {
            for session in state.sessions.values_mut() {
                let ip_ok = expected_ip.map_or(true, |exp| session.server_ip.as_deref() == Some(exp));
                if session.status == crate::config::ServerStatus::InGame && ip_ok {
                    matched_in_game = true;
                    if session.ping_ms != Some(ping_ms) {
                        session.ping_ms = Some(ping_ms);
                        session.updated_at = now;
                        changed = true;
                    }
                }
            }
        } else if state.status == crate::config::ServerStatus::InGame
            && expected_ip.map_or(true, |exp| state.ip.as_deref() == Some(exp))
        {
            matched_in_game = true;
            if state.ping_ms == Some(ping_ms) {
                return true;
            }
            state.ping_ms = Some(ping_ms);
            state.updated_at = now;
            changed = true;
        }

        if !matched_in_game {
            return false;
        }
        if !changed {
            return true;
        }
        if state.sessions.is_empty() && state.status == crate::config::ServerStatus::InGame {
            state.ping_ms = Some(ping_ms);
            state.updated_at = now;
        }
        state.sync_primary();
        let _ = state.save_unlocked();
        true
    }

    pub fn remove_session(pid: u32) {
        let _lock = ActiveStateFileLock::acquire();
        let mut state = Self::load_raw_or_default();
        state.sessions.remove(&pid);
        if state.sessions.is_empty() {
            Self::clear_unlocked();
        } else {
            state.sync_primary();
            let _ = state.save_unlocked();
        }
    }

    pub fn claim_log_file(pid: u32, log_file: &str) {
        let _lock = ActiveStateFileLock::acquire();
        let mut state = Self::load_raw_or_default();
        let now = current_unix_secs();
        let session = state.sessions.entry(pid).or_insert_with(|| RobloxSession {
            pid,
            status: crate::config::ServerStatus::InMenu,
            updated_at: now,
            ..Default::default()
        });
        session.log_file = Some(log_file.to_string());
        session.updated_at = now;
        state.sync_primary();
        let _ = state.save_unlocked();
    }

    pub fn is_log_file_claimed(log_file: &str, exclude_pid: u32) -> bool {
        let _lock = ActiveStateFileLock::acquire();
        let state = Self::load_raw_or_default();
        for (pid, session) in &state.sessions {
            if *pid != exclude_pid && (*pid == 0 || crate::rpc::discord::DiscordRpc::is_process_running(*pid)) {
                if let Some(ref claimed) = session.log_file {
                    if claimed == log_file {
                        return true;
                    }
                }
            }
        }
        false
    }

    #[allow(dead_code)]
    pub fn touch() {
        let _lock = ActiveStateFileLock::acquire();
        let mut state = Self::load_raw_or_default();
        state.updated_at = current_unix_secs();
        let _ = state.save_unlocked();
    }
}

/// Central session registry API for querying and controlling multi-account Roblox instances
#[allow(dead_code)]
pub struct SessionRegistry;

#[allow(dead_code)]
impl SessionRegistry {
    pub fn get_sessions() -> Vec<RobloxSession> {
        ActiveServerState::get_active_sessions()
    }

    pub fn remove_session(pid: u32) {
        ActiveServerState::remove_session(pid);
    }

    pub fn update_username(pid: u32, username: &str) {
        ActiveServerState::update_session_username(pid, username);
    }

    pub fn update_game_info(pid: u32, job_id: Option<&str>, place_id: Option<u64>) {
        ActiveServerState::update_session_game_info(pid, job_id, place_id);
    }

    pub fn update_ping(pid: u32, ping_ms: u32) {
        ActiveServerState::update_ping_for_pid(Some(pid), ping_ms);
    }

    pub fn claim_log_file(pid: u32, log_file: &str) {
        ActiveServerState::claim_log_file(pid, log_file);
    }

    pub fn is_log_file_claimed(log_file: &str, exclude_pid: u32) -> bool {
        ActiveServerState::is_log_file_claimed(log_file, exclude_pid)
    }

    pub fn clear() {
        ActiveServerState::clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_server_ip_udmux() {
        let line = "2026-10-05T23:40:50.005Z,1.005809,732c,7 [FLog::Network] UDMUX Address = 128.116.86.33, Port = 57130 | RCC Server Address = 10.33.4.158, Port = 57130";
        let ip = ServerTracker::extract_server_ip(line);
        assert_eq!(ip, Some("128.116.86.33".to_string()));
    }

    #[test]
    fn test_extract_server_ip_connected_to_server() {
        let line = "2026-10-05T23:40:50.392Z,1.392429,6e88,6,Info [DFLog::RbxTransportDummyClient] Connected to server at 128.116.86.33:60728";
        let ip = ServerTracker::extract_server_ip(line);
        assert_eq!(ip, Some("128.116.86.33".to_string()));
    }

    #[test]
    fn test_extract_server_ip_creating_connection() {
        let line = "2026-10-05T23:40:50.017Z,1.017713,2f44,6,Info [DFLog::RbxTransportRnaExp] Creating connection to 209.206.40.1:60728";
        let ip = ServerTracker::extract_server_ip(line);
        assert_eq!(ip, Some("209.206.40.1".to_string()));
    }

    #[test]
    fn test_rejects_private_ip() {
        let line = "! Joining game '98e50691-e9ca-4c3d' place 12345 at 10.33.4.158";
        let ip = ServerTracker::extract_server_ip(line);
        assert_eq!(ip, None);

        assert!(!ServerTracker::is_valid_public_ipv4("10.33.4.158"));
        assert!(!ServerTracker::is_valid_public_ipv4("192.168.1.1"));
        assert!(!ServerTracker::is_valid_public_ipv4("127.0.0.1"));
        assert!(ServerTracker::is_valid_public_ipv4("128.116.86.33"));
    }

    #[test]
    fn test_server_location_formatted_string() {
        let loc = ServerLocation {
            ip: "128.116.86.33".to_string(),
            country: "United States".to_string(),
            region: "California".to_string(),
            city: "Los Angeles".to_string(),
            isp: Some("Roblox".to_string()),
        };

        assert_eq!(
            loc.formatted_string(),
            "United States, Los Angeles, California (Roblox)"
        );
    }

    #[test]
    fn test_resolve_atlanta_georgia_server_not_poland() {
        // User's explicit bug report: Atlanta, Georgia server (128.116.2.x) was falsely reported as Poland
        let loc = ServerTracker::resolve_location("128.116.2.33").expect("Must resolve 128.116.2.33");
        assert_eq!(loc.city, "Atlanta");
        assert_eq!(loc.region, "Georgia");
        assert_eq!(loc.country, "United States");
        assert_ne!(loc.country, "Poland");
        assert_ne!(loc.city, "Warsaw");
        assert_eq!(loc.isp.as_deref(), Some("Roblox"));
        assert_eq!(loc.formatted_string(), "United States, Atlanta, Georgia (Roblox)");
    }

    #[test]
    fn test_resolve_dallas_texas_server() {
        let loc = ServerTracker::resolve_location("128.116.14.33").expect("Must resolve 128.116.14.33");
        assert_eq!(loc.city, "Dallas");
        assert_eq!(loc.region, "Texas");
        assert_eq!(loc.country, "United States");
        assert_ne!(loc.country, "Hong Kong");
    }

    #[test]
    fn test_resolve_chicago_illinois_server() {
        let loc = ServerTracker::resolve_location("128.116.48.33").expect("Must resolve 128.116.48.33");
        assert_eq!(loc.city, "Chicago");
        assert_eq!(loc.region, "Illinois");
        assert_eq!(loc.country, "United States");
    }

    #[test]
    fn test_canonicalize_country() {
        assert_eq!(canonicalize_country("US"), "United States");
        assert_eq!(canonicalize_country("GB"), "United Kingdom");
        assert_eq!(canonicalize_country("DE"), "Germany");
        assert_eq!(canonicalize_country("JP"), "Japan");
        assert_eq!(canonicalize_country("United States"), "United States");
    }

    #[test]
    fn test_clean_isp_name() {
        assert_eq!(clean_isp_name("AS22697 Roblox"), "Roblox");
        assert_eq!(clean_isp_name("Roblox"), "Roblox");
        assert_eq!(clean_isp_name("  AS13335 Cloudflare, Inc.  "), "Cloudflare, Inc.");
    }

    #[test]
    fn test_all_major_roblox_datacenter_hubs() {
        let hubs = [
            ("128.116.2.1", "Atlanta", "Georgia", "United States"),
            ("128.116.1.1", "Los Angeles", "California", "United States"),
            ("128.116.14.1", "Dallas", "Texas", "United States"),
            ("128.116.48.1", "Chicago", "Illinois", "United States"),
            ("128.116.80.1", "Ashburn", "Virginia", "United States"),
            ("128.116.30.1", "New York City", "New York", "United States"),
            ("128.116.45.1", "Miami", "Florida", "United States"),
            ("128.116.115.1", "Seattle", "Washington", "United States"),
            ("128.116.5.1", "Frankfurt am Main", "Hesse", "Germany"),
            ("128.116.31.1", "London", "England", "United Kingdom"),
            ("128.116.55.1", "Tokyo", "Tokyo", "Japan"),
            ("128.116.50.1", "Singapore", "Singapore", "Singapore"),
        ];

        for (ip, expected_city, expected_region, expected_country) in hubs {
            let loc = ServerTracker::resolve_location(ip)
                .unwrap_or_else(|| panic!("Failed to resolve hub IP: {}", ip));
            assert_eq!(loc.city, expected_city, "City mismatch for {}", ip);
            assert_eq!(loc.region, expected_region, "Region mismatch for {}", ip);
            assert_eq!(loc.country, expected_country, "Country mismatch for {}", ip);
        }
    }

    #[test]
    fn test_extract_server_ip_server_id() {
        let line = "2026-10-06T03:40:17.616Z,1.616161,18e4,7 [FLog::Network] serverId: 128.116.2.33|49672";
        let ip = ServerTracker::extract_server_ip(line);
        assert_eq!(ip, Some("128.116.2.33".to_string()));
    }

    #[test]
    fn test_all_atlanta_subnets_resolve_correctly() {
        let atlanta_ips = ["128.116.2.33", "128.116.22.10", "128.116.99.5"];
        for ip in atlanta_ips {
            let loc = ServerTracker::resolve_location(ip).unwrap_or_else(|| panic!("Failed to resolve {}", ip));
            assert_eq!(loc.city, "Atlanta", "City failed for {}", ip);
            assert_eq!(loc.region, "Georgia", "Region failed for {}", ip);
            assert_eq!(loc.country, "United States", "Country failed for {}", ip);
            assert_ne!(loc.country, "Poland");
        }
    }

    #[test]
    fn test_additional_subnets_and_corporate() {
        // Real BGP-verified Roblox AS22697 global anycast prefixes (must not be hardcoded to wrong cities;
        // 141.193.32.0/23 belongs to Mailgun per ARIN RDAP, NOT Roblox)
        assert!(!is_roblox_ip("141.193.32.1"));
        assert!(is_roblox_ip("141.193.3.1"));
        assert!(is_roblox_global_anycast_ip("141.193.3.1"));
        assert!(is_roblox_global_anycast_ip("205.201.62.1"));
        assert!(is_roblox_global_anycast_ip("103.140.28.1"));
        assert!(is_roblox_global_anycast_ip("128.116.64.1"));

        // Live BGP-verified Chicago (112) & Santa Clara/San Jose (105)
        assert_eq!(ServerTracker::resolve_location("128.116.112.33").unwrap().city, "Chicago");
        assert_eq!(ServerTracker::resolve_location("128.116.105.33").unwrap().city, "San Jose");

        // Corporate AS11281 San Mateo HQ
        let loc = ServerTracker::resolve_location("204.13.168.1").unwrap();
        assert_eq!(loc.city, "San Mateo");
        let loc = ServerTracker::resolve_location("204.9.184.1").unwrap();
        assert_eq!(loc.city, "San Mateo");
        let loc = ServerTracker::resolve_location("23.173.192.1").unwrap();
        assert_eq!(loc.city, "San Mateo");
    }

    #[test]
    fn test_is_leave_event() {
        let leave_line = "2026-10-06T03:40:42.757Z,26.757805,65f8,6 [FLog::SingleSurfaceApp] leaveUGCGameInternal";
        assert!(ServerTracker::is_leave_event(leave_line));

        let return_line = "2026-10-06T04:34:58.255Z,14.255848,62d8,6 [FLog::SingleSurfaceApp] returnToLuaApp: (stage:UGCGame).";
        assert!(ServerTracker::is_leave_event(return_line));

        let disconnect_line = "2026-10-06T03:45:20.574Z,260.574158,2694,6,Info [DFLog::NetworkClient] Client:Disconnect";
        assert!(ServerTracker::is_leave_event(disconnect_line));

        let stopped_ping_line = "2026-10-06T03:45:20.634Z,260.634186,2694,6,Info [DFLog::RbxTransportDummyClient] Stopped ping thread";
        assert!(ServerTracker::is_leave_event(stopped_ping_line));

        let native_stage_line = "2026-10-06T03:45:20.807Z,260.807068,2694,6 [FLog::SingleSurfaceApp] setStage: (stage:Native)";
        assert!(ServerTracker::is_leave_event(native_stage_line));

        let teleport_line = "2026-10-06T04:50:36.610Z,47.610870,06d8,6,Info [FLog::UgcExperienceController] UgcExperienceController: doTeleport";
        assert!(!ServerTracker::is_leave_event(teleport_line));

        let mobile_line = "2026-10-06T05:00:58.243Z,669.243835,632c,6,Info [FLog::CreatorOutput] Info: DataModel Loading rbxasset://places/Mobile.rbxl";
        assert!(ServerTracker::is_leave_event(mobile_line));

        let normal_line = "2026-10-06T04:49:50.070Z,1.070352,0f00,7 [FLog::Network] UDMUX Address = 128.116.1.33, Port = 53618";
        assert!(!ServerTracker::is_leave_event(normal_line));
    }

    #[test]
    fn test_extract_ping() {
        let rtt_line = "2026-10-06T04:36:34.326Z,110.326149,1c24,6,Info [FLog::CreatorOutput] [Net] rtt 26 ms jitter 22 ms seq 6606581";
        assert_eq!(ServerTracker::extract_ping(rtt_line), Some(26));

        let rtt_line_2 = "2026-10-06T05:52:48.703Z,3779.703613,632c,6,Info [FLog::CreatorOutput] [Net] rtt 67 ms jitter 11 ms seq 7109536";
        assert_eq!(ServerTracker::extract_ping(rtt_line_2), Some(67));

        let ping_line = "ping: 45 ms";
        assert_eq!(ServerTracker::extract_ping(ping_line), Some(45));

        let latency_line = "latency: 89 ms";
        assert_eq!(ServerTracker::extract_ping(latency_line), Some(89));

        let normal_line = "2026-10-06T04:49:50.070Z [FLog::Network] UDMUX Address = 128.116.1.33";
        assert_eq!(ServerTracker::extract_ping(normal_line), None);
    }

    #[test]
    fn test_is_join_attempt_event() {
        let join_line = "2026-10-06T03:41:00.935Z,0.935344,2978,6 [FLog::Output] ! Joining game '1456f354-e64b-4968' place 123 at 10.37.9.207";
        assert!(ServerTracker::is_join_attempt_event(join_line));

        let creating_line = "2026-10-05T23:40:50.017Z Creating connection to 128.116.86.33:60728";
        assert!(ServerTracker::is_join_attempt_event(creating_line));

        let teleport_line = "2026-10-06T04:50:36.610Z doTeleport";
        assert!(ServerTracker::is_join_attempt_event(teleport_line));

        let stage_ugc = "2026-10-06T03:41:01.061Z setStage: (stage:UGCGame)";
        assert!(!ServerTracker::is_join_attempt_event(stage_ugc));

        let leave_line = "leaveUGCGameInternal";
        assert!(!ServerTracker::is_join_attempt_event(leave_line));
    }

    #[test]
    fn test_batch_precedence_and_mobile_menu_transition() {
        // 1. Verify batch priority: UDMUX Address followed by old server disconnects preserves InGame
        let teleport_batch = [
            "2026-10-06T04:50:36.669Z Client:Disconnect",
            "2026-10-06T04:50:36.701Z ! Joining game '04216e0f-0dde-4846' place 117398147513099 at 10.204.7.145",
            "2026-10-06T04:50:36.706Z UDMUX Address = 128.116.127.33, Port = 61938 | RCC Server Address = 10.204.7.145, Port = 61938",
            "2026-10-06T04:50:36.767Z Connection lost",
            "2026-10-06T04:50:36.767Z Disconnection Notification. Reason: 285",
            "2026-10-06T04:50:36.783Z Closing connection to 128.116.1.33:58899",
        ];

        let mut current_batch_ip = None;
        let mut has_join = false;
        let mut has_leave = false;

        for line in &teleport_batch {
            if let Some(ip) = ServerTracker::extract_server_ip(line) {
                current_batch_ip = Some(ip);
            }
            if ServerTracker::is_join_attempt_event(line) {
                has_join = true;
            }
            if ServerTracker::is_leave_event(line) {
                has_leave = true;
            }
        }

        let status = if current_batch_ip.is_some() {
            "InGame"
        } else if has_join {
            "Connecting"
        } else if has_leave {
            "InMenu"
        } else {
            "NoChange"
        };

        assert_eq!(status, "InGame");
        assert_eq!(current_batch_ip.as_deref(), Some("128.116.127.33"));

        // 2. Verify Mobile.rbxl menu transition
        let menu_batch = [
            "2026-10-06T05:00:58.145Z Client:Disconnect",
            "2026-10-06T05:00:58.243Z setStage: (stage:LuaApp)",
            "2026-10-06T05:00:58.243Z Info: DataModel Loading rbxasset://places/Mobile.rbxl",
            "2026-10-06T05:00:58.286Z Closing connection to 128.116.14.33:52402",
        ];

        let mut menu_batch_ip = None;
        let mut menu_has_join = false;
        let mut menu_has_leave = false;

        for line in &menu_batch {
            if let Some(ip) = ServerTracker::extract_server_ip(line) {
                menu_batch_ip = Some(ip);
            }
            if ServerTracker::is_join_attempt_event(line) {
                menu_has_join = true;
            }
            if ServerTracker::is_leave_event(line) {
                menu_has_leave = true;
            }
        }

        let menu_status = if menu_batch_ip.is_some() {
            "InGame"
        } else if menu_has_join {
            "Connecting"
        } else if menu_has_leave {
            "InMenu"
        } else {
            "NoChange"
        };

        assert_eq!(menu_status, "InMenu");
        assert_eq!(menu_batch_ip, None);

        // 3. Verify setStage: (stage:UGCGame) does not wipe in-game state
        assert!(!ServerTracker::is_join_attempt_event("setStage: (stage:UGCGame)"));
    }

    #[test]
    fn test_extract_server_ip_rejects_closing_connection() {
        let closing_line = "2026-10-06T20:31:46.117Z,154.117874,36c0,6,Info [DFLog::RbxTransportRnaExpConnection] Closing connection to 128.116.53.33:57479";
        assert_eq!(ServerTracker::extract_server_ip(closing_line), None);

        let disconnect_line = "2026-10-06T20:31:46.117Z Disconnected from server for reason: Player: 285";
        assert_eq!(ServerTracker::extract_server_ip(disconnect_line), None);

        let leave_line = "2026-10-06T20:31:46.040Z [FLog::SingleSurfaceApp] returnToLuaAppInternal: returning from game.";
        assert_eq!(ServerTracker::extract_server_ip(leave_line), None);
    }

    #[test]
    fn test_active_server_state_transient_lifecycle() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_server_state_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_unit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let test_file = temp_dir.join("test_active_server.json");
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_server_state_path(Some(test_file.clone()));

        // Test setting in-menu
        ActiveServerState::set_in_menu(None);
        let loaded = ActiveServerState::load().expect("Should load active server state");
        assert_eq!(loaded.status, crate::config::ServerStatus::InMenu);
        assert_eq!(loaded.ip, None);
        assert_eq!(loaded.location, None);
        assert_eq!(loaded.ping_ms, None);

        // Test setting connecting
        ActiveServerState::set_connecting(None);
        let loaded = ActiveServerState::load().expect("Should load active server state");
        assert_eq!(loaded.status, crate::config::ServerStatus::Connecting);
        assert_eq!(loaded.ip, None);
        assert_eq!(loaded.location, None);
        assert_eq!(loaded.ping_ms, None);

        // Test setting in-game with server and ping
        ActiveServerState::set_in_game("128.116.2.33", "United States, Atlanta, Georgia (Roblox)", Some(28), None);
        let loaded = ActiveServerState::load().expect("Should load active server state");
        assert_eq!(loaded.status, crate::config::ServerStatus::InGame);
        assert_eq!(loaded.ip.as_deref(), Some("128.116.2.33"));
        assert_eq!(loaded.location.as_deref(), Some("United States, Atlanta, Georgia (Roblox)"));
        assert_eq!(loaded.ping_ms, Some(28));

        // Test updating ping
        ActiveServerState::update_ping(35);
        let loaded = ActiveServerState::load().expect("Should load active server state");
        assert_eq!(loaded.ping_ms, Some(35));

        // Test dead PID rejection
        ActiveServerState::set_in_game("128.116.2.33", "United States, Atlanta, Georgia (Roblox)", Some(28), Some(99999999));
        assert!(ActiveServerState::load().is_none(), "Dead PID must be rejected as stale");

        // Test clear
        ActiveServerState::clear();
        assert!(ActiveServerState::load().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn test_measure_ping_loopback() {
        // Loopback 127.0.0.1 responds to ICMP echo on Windows
        let ping = ServerTracker::measure_ping("127.0.0.1");
        assert!(ping.is_some(), "Loopback ping should succeed on Windows");
    }

    #[test]
    fn test_regional_edge_mapping_prevents_california_cross_region_fallback() {
        // Critical user bug: São Paulo, Brazil server previously fell back to California (128.116.116.3),
        // displaying false 20ms ping instead of true in-game ~200ms latency.
        assert_eq!(
            ServerTracker::get_regional_edge_ip("128.116.86.33"),
            Some("128.116.86.3"),
            "Brazil server must map to São Paulo edge router, never California"
        );
        assert_ne!(
            ServerTracker::get_regional_edge_ip("128.116.86.33"),
            Some("128.116.116.3")
        );

        // Verify other major international & domestic hubs
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.55.33"), Some("128.116.120.3")); // Tokyo
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.31.33"), Some("128.116.31.3"));  // London
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.5.33"), Some("128.116.5.3"));    // Frankfurt
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.50.33"), Some("128.116.50.3"));  // Singapore
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.51.33"), Some("128.116.51.3"));  // Sydney
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.14.33"), Some("128.116.14.3"));  // Dallas
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.48.33"), Some("128.116.48.3"));  // Chicago
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.1.33"), Some("128.116.116.3"));  // Los Angeles
    }

    #[cfg(windows)]
    #[test]
    fn test_measure_ping_sao_paulo_brazil_accuracy() {
        // When online, pinging 128.116.86.33 probes the São Paulo edge router (128.116.86.3).
        // From North America, latency is ~150-250ms (never 20ms).
        if let Some(ping) = ServerTracker::measure_ping("128.116.86.33") {
            assert!(
                ping >= 100,
                "São Paulo Brazil ping from North America must be realistic (>100ms, actual: {}ms), never false 20ms",
                ping
            );
        }
    }

    #[test]
    fn test_extract_username_patterns() {
        assert_eq!(
            ServerTracker::extract_username("2026-10-06T12:00:00.000Z UserName: Builderman"),
            Some("Builderman".to_string())
        );
        assert_eq!(
            ServerTracker::extract_username("setPlayerName: Shedletsky"),
            Some("Shedletsky".to_string())
        );
        assert_eq!(
            ServerTracker::extract_username("PlayerName: RobloxGod99"),
            Some("RobloxGod99".to_string())
        );
        assert_eq!(
            ServerTracker::extract_username("{\"userName\": \"ProGamer_123\"}"),
            Some("ProGamer_123".to_string())
        );
        assert_eq!(
            ServerTracker::extract_username("setPlayerName(AlphaTester)"),
            Some("AlphaTester".to_string())
        );
        assert_eq!(
            ServerTracker::extract_username("userName = Cool-Dude_42"),
            Some("Cool-Dude_42".to_string())
        );
        // Real production Roblox log lines:
        assert_eq!(
            ServerTracker::extract_username("2026-10-06T20:31:43.869Z,151.869888,2f2c,6,Info [FLog::UgcExperienceController] UgcExperienceController: doTeleport: joinScriptUrl https://assetgame.roblox.com/Game/Join.ashx?ticketVersion=2&ticket={\"UserId\"%3a2827905923%2c\"UserName\"%3a\"AndrewPoke1232lol\"%2c\"DisplayName\"%3a\"haxel\"}"),
            Some("AndrewPoke1232lol".to_string())
        );
        assert_eq!(
            ServerTracker::extract_username("joinScriptUrl https://assetgame.roblox.com/Game/Join.ashx?ticket=%7b%22UserId%22%3a123%2c%22UserName%22%3a%22Shedletsky_Pro%22%7d"),
            Some("Shedletsky_Pro".to_string())
        );
        assert_eq!(
            ServerTracker::extract_username("Unrelated log line without username"),
            None
        );
    }

    #[test]
    fn test_session_registry_multi_account_isolation() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_server_state_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_sess_reg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let test_file = temp_dir.join("test_multi_sessions.json");
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_server_state_path(Some(test_file.clone()));

        SessionRegistry::clear();
        assert!(SessionRegistry::get_sessions().is_empty());

        let pid1 = 0; // Exempt from process termination check
        let pid2 = std::process::id(); // Currently executing living process

        // Register Account 1 (pid1)
        ActiveServerState::set_in_game("128.116.2.33", "United States, Atlanta, GA", Some(25), Some(pid1));
        SessionRegistry::update_username(pid1, "AccountOne");

        // Register Account 2 (pid2)
        ActiveServerState::set_in_game("128.116.86.33", "Brazil, São Paulo", Some(190), Some(pid2));
        SessionRegistry::update_username(pid2, "AccountTwo");

        let sessions = SessionRegistry::get_sessions();
        assert_eq!(sessions.len(), 2, "Both accounts must be tracked simultaneously");

        let s1 = sessions.iter().find(|s| s.pid == pid1).expect("pid1 found");
        assert_eq!(s1.username.as_deref(), Some("AccountOne"));
        assert_eq!(s1.server_ip.as_deref(), Some("128.116.2.33"));
        assert_eq!(s1.server_location.as_deref(), Some("United States, Atlanta, GA"));
        assert_eq!(s1.ping_ms, Some(25));

        let s2 = sessions.iter().find(|s| s.pid == pid2).expect("pid2 found");
        assert_eq!(s2.username.as_deref(), Some("AccountTwo"));
        assert_eq!(s2.server_ip.as_deref(), Some("128.116.86.33"));
        assert_eq!(s2.server_location.as_deref(), Some("Brazil, São Paulo"));
        assert_eq!(s2.ping_ms, Some(190));

        // Update ping for pid1 only; pid2 must remain isolated
        SessionRegistry::update_ping(pid1, 28);
        let updated = SessionRegistry::get_sessions();
        let u1 = updated.iter().find(|s| s.pid == pid1).unwrap();
        let u2 = updated.iter().find(|s| s.pid == pid2).unwrap();
        assert_eq!(u1.ping_ms, Some(28), "pid1 ping updated");
        assert_eq!(u2.ping_ms, Some(190), "pid2 ping untouched");

        // Transition Account 1 to InMenu; Account 2 must remain InGame
        ActiveServerState::set_in_menu(Some(pid1));
        let menu_sessions = SessionRegistry::get_sessions();
        let m1 = menu_sessions.iter().find(|s| s.pid == pid1).unwrap();
        let m2 = menu_sessions.iter().find(|s| s.pid == pid2).unwrap();
        assert_eq!(m1.status, crate::config::ServerStatus::InMenu);
        assert_eq!(m1.server_ip, None);
        assert_eq!(m2.status, crate::config::ServerStatus::InGame);
        assert_eq!(m2.server_ip.as_deref(), Some("128.116.86.33"));

        // Close Account 1 (process exit removes session pid1); Account 2 remains
        SessionRegistry::remove_session(pid1);
        let remaining = SessionRegistry::get_sessions();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].pid, pid2);
        assert_eq!(remaining[0].username.as_deref(), Some("AccountTwo"));

        SessionRegistry::clear();
        assert!(SessionRegistry::get_sessions().is_empty());
    }

    #[test]
    fn test_concurrent_multi_session_writes_mutex_contention() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_server_state_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_stress_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let test_file = temp_dir.join("test_stress_sessions.json");
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_server_state_path(Some(test_file.clone()));

        SessionRegistry::clear();

        let num_threads = 6;
        let mut handles = Vec::new();

        for i in 0..num_threads {
            let thread_dir = temp_dir.clone();
            let thread_file = test_file.clone();
            let thread_handle = std::thread::spawn(move || {
                struct ThreadPathsGuard;
                impl Drop for ThreadPathsGuard {
                    fn drop(&mut self) {
                        crate::config::Paths::set_test_server_state_path(None);
                        crate::config::Paths::set_test_oxidestrap_dir(None);
                    }
                }
                let _tg = ThreadPathsGuard;
                crate::config::Paths::set_test_oxidestrap_dir(Some(thread_dir));
                crate::config::Paths::set_test_server_state_path(Some(thread_file));
                let pid = if i == 0 { 0 } else { 100 + i };
                for step in 0..15 {
                    ActiveServerState::set_in_game(
                        "128.116.2.33",
                        "United States, Atlanta, GA",
                        Some(20 + i * 2 + step),
                        Some(pid),
                    );
                    SessionRegistry::update_username(pid, &format!("User{}", i));
                    ActiveServerState::update_ping_for_pid(Some(pid), 30 + i * 2 + step);
                    std::thread::yield_now();
                }
            });
            handles.push(thread_handle);
        }

        for h in handles {
            h.join().expect("Thread joined successfully without deadlock or panic");
        }

        // Verify state is non-corrupt, valid JSON, and readable
        let loaded = ActiveServerState::load().expect("State file must remain valid and uncorrupted");
        assert_eq!(loaded.status, crate::config::ServerStatus::InGame);
        assert!(loaded.ip.is_some());

        SessionRegistry::clear();
        assert!(SessionRegistry::get_sessions().is_empty());
    }

    #[test]
    fn test_ended_server_join_failure_detection_and_pruning() {
        assert!(ServerTracker::is_failed_join_or_ended_server_line(
            "2026-11-05T22:54:15.367Z,12.367641,2e3c,6,Info [FLog::UgcExperienceController] UgcExperienceController: sendAnalyticsBeforeLeave: sending event None_None"
        ));
        assert!(ServerTracker::is_failed_join_or_ended_server_line(
            "This experience has ended, or the server became unavailable unexpectedly due to a system error"
        ));
        assert!(!ServerTracker::is_failed_join_or_ended_server_line(
            "UgcExperienceController: join: initialized: placeId 8444591321"
        ));

        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_ended_srv_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));

        crate::config::AppState::record_server_history(
            "128.116.45.34",
            "United States, Chicago, IL",
            Some(63),
            Some(8444591321),
            Some("bd0075bb-1363-4447-b73f-09c41f7cf3ee".to_string()),
        );
        assert_eq!(crate::config::AppState::load_raw().server_history.len(), 1);

        let removed_desc = ServerTracker::prune_ended_server_on_join_failure(
            Some(8444591321),
            Some("bd0075bb-1363-4447-b73f-09c41f7cf3ee"),
        );
        assert!(removed_desc.is_some());
        let after = crate::config::AppState::load_raw();
        assert!(after.server_history.is_empty());
        assert!(after.last_auto_removed_server_notice.is_some());
    }

    #[test]
    fn test_parallel_measure_ping_timeout_bound_and_datacenter_accuracy() {
        // Test-only RFC 5737 blackhole IP: parallel probes must finish in ~300ms (< 1100ms),
        // never 2500ms sequential timeouts.
        let t0 = std::time::Instant::now();
        let _ = ServerTracker::measure_ping("192.0.2.33");
        let elapsed = t0.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(1100),
            "Parallel measure_ping exceeded 1100ms timeout bound: {:?}",
            elapsed
        );

        let nyc = ServerTracker::resolve_location("128.116.30.33").unwrap();
        assert_eq!(nyc.country, "United States");
        assert_eq!(nyc.city, "New York City");
    }

    #[test]
    fn test_manila_and_ashburn_datacenter_accuracy_and_handshake_rtt() {
        // User-reported bug: 128.116.33.33 was falsely labeled San Mateo, CA instead of Manila, PH
        let manila = ServerTracker::resolve_location("128.116.33.33")
            .expect("Must resolve 128.116.33.33");
        assert_eq!(manila.country, "Philippines");
        assert_eq!(manila.city, "Manila");
        assert_eq!(manila.region, "National Capital Region");
        assert_eq!(
            manila.formatted_string(),
            "Philippines, Manila, National Capital Region (Roblox)"
        );
        assert_eq!(
            ServerTracker::get_regional_edge_ip("128.116.33.33"),
            Some("128.116.33.3")
        );

        // 128.116.0.x is Ashburn, VA (not San Mateo HQ), and 128.116.81.x uses verified .129 edge
        let ashburn = ServerTracker::resolve_location("128.116.0.33")
            .expect("Must resolve 128.116.0.33");
        assert_eq!(ashburn.city, "Ashburn");
        assert_eq!(ashburn.region, "Virginia");
        assert_eq!(
            ServerTracker::get_regional_edge_ip("128.116.81.33"),
            Some("128.116.81.129")
        );

        // Anti-San-Mateo-HQ-poison guard helper
        let bogus_hq = ServerLocation {
            ip: "128.116.33.33".to_string(),
            country: "United States".to_string(),
            region: "California".to_string(),
            city: "San Mateo".to_string(),
            isp: Some("Roblox".to_string()),
        };
        assert!(ServerTracker::is_roblox_hq_fallback_loc("128.116.33.33", &bogus_hq));
        assert!(!ServerTracker::is_roblox_hq_fallback_loc("128.116.33.33", &manila));

        // Real Roblox RbxTransport handshake RTT extraction (Manila ~180ms, LA ~26ms),
        // even with interleaved VoiceChat/DummyClient connection attempts!
        let mut pending = Vec::new();
        assert_eq!(
            ServerTracker::extract_handshake_rtt(
                "2026-12-24T03:58:42.862Z,7420.862305,86e4,6,Info [DFLog::RbxTransportRnaExp] Creating connection to 128.116.33.33:57419",
                &mut pending
            ),
            None
        );
        // Interleaved second endpoint must NOT overwrite 128.116.33.33:57419
        assert_eq!(
            ServerTracker::extract_handshake_rtt(
                "2026-12-24T03:58:42.900Z,7420.900000,86e4,6,Info [DFLog::Voice] Creating connection to 10.0.0.5:40000",
                &mut pending
            ),
            None
        );
        assert_eq!(
            ServerTracker::extract_handshake_rtt(
                "2026-12-24T03:58:43.223Z,7421.223145,7988,6,Info [DFLog::RbxTransportRnaExpConnection] 128.116.33.33:57419. Handshake complete. scid=abc",
                &mut pending
            ),
            Some(180)
        );
        assert_eq!(
            ServerTracker::extract_handshake_rtt(
                "2026-12-24T01:14:45.114Z,265.114258,8734,6,Info [DFLog::RbxTransportRnaExp] Creating connection to 128.116.63.33:57000",
                &mut pending
            ),
            None
        );
        assert_eq!(
            ServerTracker::extract_handshake_rtt(
                "2026-12-24T01:14:45.166Z,265.166260,644c,6,Info [DFLog::RbxTransportRnaExpConnection] 128.116.63.33:57000. Handshake complete. scid=def",
                &mut pending
            ),
            Some(26)
        );

        // Word-boundary check on extract_ping: English words ending in -ping must NEVER match
        assert_eq!(ServerTracker::extract_ping("dropping 120 stale packets"), None);
        assert_eq!(ServerTracker::extract_ping("skipping 5 frames during load"), None);
        assert_eq!(ServerTracker::extract_ping("sleeping 16 ms in worker"), None);
        assert_eq!(ServerTracker::extract_ping("clamping 60 fps"), None);
        assert_eq!(ServerTracker::extract_ping("mapping 128 bytes"), None);
    }

    #[test]
    fn test_update_ping_if_changed_does_not_cache_dropped_connecting_ping_and_hop_clears_stale_ping() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                ActiveServerState::clear();
                crate::config::Paths::set_test_server_state_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_ping_race_fix_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_server_state_path(Some(temp_dir.join("active_server.json")));

        let pid = std::process::id();
        // 1. Session is Connecting: update_ping_if_changed must return false and NOT poison cache
        ActiveServerState::set_connecting(Some(pid));
        let mut last_pub = None;
        assert!(!ActiveServerState::update_ping_if_changed(
            Some(pid),
            160,
            &mut last_pub
        ));
        assert_eq!(
            last_pub, None,
            "Dropped ping during Connecting must never poison last_published_ping_ms"
        );

        // 2. Once InGame with ping=None, the exact same 160ms MUST now publish cleanly!
        ActiveServerState::set_in_game(
            "128.116.33.33",
            "Philippines, Manila, National Capital Region (Roblox)",
            None,
            Some(pid),
        );
        assert!(ActiveServerState::update_ping_if_changed(
            Some(pid),
            160,
            &mut last_pub
        ));
        assert_eq!(last_pub, Some(160));
        assert_eq!(
            ActiveServerState::load_raw_or_default()
                .sessions
                .get(&pid)
                .unwrap()
                .ping_ms,
            Some(160)
        );

        // 3. Server hop to Los Angeles with ping=None must NOT bleed Manila's 160ms!
        ActiveServerState::set_in_game(
            "128.116.63.33",
            "United States, Los Angeles, California (Roblox)",
            None,
            Some(pid),
        );
        assert_eq!(
            ActiveServerState::load_raw_or_default()
                .sessions
                .get(&pid)
                .unwrap()
                .ping_ms,
            None,
            "Hopping to a different server IP must clear prior server's ping"
        );

        // 4. Delayed stale probe for old IP (128.116.33.33) must be rejected by update_ping_for_pid_if_ip
        assert!(!ActiveServerState::update_ping_for_pid_if_ip(
            Some(pid),
            "128.116.33.33",
            160
        ));
        assert!(ActiveServerState::update_ping_for_pid_if_ip(
            Some(pid),
            "128.116.63.33",
            21
        ));
        assert_eq!(
            ActiveServerState::load_raw_or_default()
                .sessions
                .get(&pid)
                .unwrap()
                .ping_ms,
            Some(21)
        );
    }

    #[test]
    fn test_user_id_extraction_and_account_switch_overrides_stale_fallback() {
        let log_line = "2026-11-15T01:26:51.285Z,1.285949,5d00,6 [FLog::GameJoinLoadTime] Report game_join_loadtime: placeid:10449761463, join_time:0.65, universeid:3808081382, referral_page:RequestGameJob, sid:124e539e, clienttime:1794706012.0, userid:2827905923,";
        assert_eq!(ServerTracker::extract_user_id(log_line), Some(2827905923));
        assert_eq!(ServerTracker::extract_user_id("no user id here"), None);

        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                ActiveServerState::clear();
                crate::config::Paths::set_test_server_state_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!("oxidestrap_acct_sw_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let storage_file = temp_dir.join("appStorage.json");
        std::fs::write(&storage_file, r#"{"Username":"shchukinFederation","UserId":"11828153769"}"#).unwrap();
        let parsed = ServerTracker::detect_account_from_app_storage_file(&storage_file);
        assert_eq!(parsed, Some((Some(11828153769), "shchukinFederation".to_string())));

        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_server_state_path(Some(temp_dir.join("active_server.json")));

        let live_pid = std::process::id();
        // Simulate unverified fallback from previous login on live_pid, then switch to UserId 2827905923
        ActiveServerState::update_session_game_info(live_pid, Some("job-switch-test"), Some(10449761463));
        ActiveServerState::set_in_game("128.116.1.33", "Los Angeles, US", Some(24), Some(live_pid));
        {
            // Force unverified legacy username before user_id arrives
            let _lock = ActiveStateFileLock::acquire();
            let mut st = ActiveServerState::load_raw_or_default();
            if let Some(s) = st.sessions.get_mut(&live_pid) {
                s.username = Some("shchukinFederation".to_string());
                s.username_verified = false;
            }
            st.username = Some("shchukinFederation".to_string());
            let _ = st.save_unlocked();
        }

        // Switching to uncached new userid must clear unverified stale fallback instead of keeping it
        let immediate = ActiveServerState::set_session_user_id_pending(Some(live_pid), 2827905923);
        assert!(immediate.is_none());
        let pending_state = ActiveServerState::load().unwrap();
        assert!(pending_state.username.is_none());

        // Verified account resolution stamps the new username into both session state and server_history
        ActiveServerState::update_session_verified_account(Some(live_pid), Some(2827905923), "AndrewPoke1232lol");
        let resolved_state = ActiveServerState::load().unwrap();
        assert_eq!(resolved_state.username.as_deref(), Some("AndrewPoke1232lol"));

        let hist = crate::config::AppState::load_raw();
        let entry = hist.server_history.iter().find(|e| e.job_id.as_deref() == Some("job-switch-test")).unwrap();
        assert_eq!(entry.username.as_deref(), Some("AndrewPoke1232lol"));

        drop(_guard);

        assert_eq!(
            ServerTracker::format_server_ip_display("128.116.2.33", false),
            "128.116.2.33"
        );
        assert_eq!(
            ServerTracker::format_server_ip_display("128.116.2.33", true),
            "[Hidden by Privacy Mode]"
        );
    }

    #[test]
    fn test_icmp_winner_cache_bounded_cap_and_eviction() {
        // Verify bounded cap (64 entries) deterministically on an isolated cache instance
        let mut local_cache = IcmpWinnerCache::new();
        for i in 0..80u8 {
            local_cache.insert(&format!("198.51.100.{}", i), format!("198.51.100.{}", i));
        }
        assert!(
            local_cache.len() <= ICMP_WINNER_CACHE_CAP,
            "ICMP winner cache exceeded cap {}: actual {}",
            ICMP_WINNER_CACHE_CAP,
            local_cache.len()
        );

        // Verify store, hit, and explicit eviction
        local_cache.insert("203.0.113.10", "203.0.113.3".to_string());
        assert_eq!(
            local_cache.get("203.0.113.10").as_deref(),
            Some("203.0.113.3")
        );
        local_cache.remove("203.0.113.10");
        assert_eq!(local_cache.get("203.0.113.10"), None);

        #[cfg(windows)]
        {
            // Inject stale blackhole winner for 127.0.0.1 -> measure_ping must evict stale entry,
            // fall back to parallel probe, succeed, and cache 127.0.0.1 as winner.
            store_cached_icmp_winner("127.0.0.1", "192.0.2.33".to_string());
            let rtt = ServerTracker::measure_ping("127.0.0.1");
            assert!(rtt.is_some(), "Loopback ping must recover from stale cached winner");
            assert_eq!(
                get_cached_icmp_winner("127.0.0.1").as_deref(),
                Some("127.0.0.1")
            );
            // Second call hits single-probe cached fast path
            assert!(ServerTracker::measure_ping("127.0.0.1").is_some());
        }
    }

    #[test]
    fn test_update_ping_for_pid_skips_unchanged_disk_rewrite() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                ActiveServerState::clear();
                crate::config::Paths::set_test_server_state_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_ping_skip_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let state_file = temp_dir.join("active_server.json");
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_server_state_path(Some(state_file.clone()));

        let pid = std::process::id();
        ActiveServerState::set_in_game("128.116.2.33", "Atlanta, US", Some(42), Some(pid));

        // Stamp a deterministic sentinel timestamp into active_server.json
        {
            let _lock = ActiveStateFileLock::acquire();
            let mut st = ActiveServerState::load_raw_or_default();
            st.updated_at = 12345;
            if let Some(s) = st.sessions.get_mut(&pid) {
                s.updated_at = 12345;
            }
            st.save_unlocked().unwrap();
        }

        // Updating with the exact same ping (42) must skip rewriting active_server.json
        ActiveServerState::update_ping_for_pid(Some(pid), 42);
        let after_same = ActiveServerState::load_raw_or_default();
        assert_eq!(after_same.updated_at, 12345);
        assert_eq!(after_same.sessions.get(&pid).unwrap().updated_at, 12345);
        assert_eq!(after_same.sessions.get(&pid).unwrap().ping_ms, Some(42));

        // Updating with a changed ping (47) writes the new ping and updates timestamp
        ActiveServerState::update_ping_for_pid(Some(pid), 47);
        let after_diff = ActiveServerState::load_raw_or_default();
        assert_eq!(after_diff.sessions.get(&pid).unwrap().ping_ms, Some(47));
        assert_ne!(after_diff.sessions.get(&pid).unwrap().updated_at, 12345);
    }

    #[test]
    fn test_log_extractors_zero_alloc_prefilters_and_ipv4_parsing() {
        // Verify prefilters preserve all production extraction formats
        assert_eq!(
            ServerTracker::extract_job_id(
                "2026-10-06T03:41:00.935Z ! Joining game '1456f354-e64b-4968' place 12345 at 10.37.9.207"
            ),
            Some("1456f354-e64b-4968".to_string())
        );
        assert_eq!(
            ServerTracker::extract_job_id(r#"{"GameId": "abcdef12-3456-7890"}"#),
            Some("abcdef12-3456-7890".to_string())
        );
        assert_eq!(
            ServerTracker::extract_job_id("GameInstanceId = 99887766-5544-3322"),
            Some("99887766-5544-3322".to_string())
        );
        assert_eq!(
            ServerTracker::extract_place_id(
                "! Joining game '1456f354-e64b-4968' place 117398147513099 at 10.37.9.207"
            ),
            Some(117398147513099)
        );
        assert_eq!(ServerTracker::extract_place_id("unrelated log line"), None);
        assert_eq!(ServerTracker::extract_job_id("unrelated log line"), None);
        assert_eq!(ServerTracker::extract_ping("unrelated log line"), None);

        // Strict IPv4 parsing rejects malformed octets cleanly
        assert!(!is_roblox_ip("128.116.2.999"));
        assert!(!is_roblox_ip("128.116.2"));
        assert!(is_roblox_ip("128.116.2.33"));
        assert!(!ServerTracker::is_valid_public_ipv4("128.116.2.999"));
        assert!(lookup_roblox_datacenter("128.116.2.999").is_none());
        assert_eq!(ServerTracker::get_regional_edge_ip("128.116.2.999"), None);
    }

    #[test]
    fn test_bounded_static_lookup_cache_caps_at_256_entries() {
        let mut map: HashMap<u64, String> = HashMap::new();
        for i in 0..400u64 {
            bounded_cache_insert(&mut map, i, format!("val_{}", i), STATIC_LOOKUP_CACHE_CAP);
            assert!(
                map.len() <= STATIC_LOOKUP_CACHE_CAP,
                "Cache exceeded cap {}: actual {}",
                STATIC_LOOKUP_CACHE_CAP,
                map.len()
            );
        }
        assert_eq!(map.get(&399).map(String::as_str), Some("val_399"));
    }

    #[test]
    fn test_update_ping_if_changed_skips_unchanged_reads_and_writes() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                ActiveServerState::clear();
                crate::config::Paths::set_test_server_state_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_ping_unchanged_skip_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let state_file = temp_dir.join("active_server.json");
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_server_state_path(Some(state_file.clone()));

        let pid = std::process::id();
        ActiveServerState::set_in_game("128.116.2.33", "Atlanta, US", Some(30), Some(pid));

        let mut last_published: Option<u32> = None;
        // First publish always runs
        assert!(ActiveServerState::update_ping_if_changed(
            Some(pid),
            35,
            &mut last_published
        ));
        assert_eq!(last_published, Some(35));
        assert_eq!(
            ActiveServerState::load_raw_or_default()
                .sessions
                .get(&pid)
                .unwrap()
                .ping_ms,
            Some(35)
        );

        // Unchanged ping skips lock/read/write completely
        assert!(!ActiveServerState::update_ping_if_changed(
            Some(pid),
            35,
            &mut last_published
        ));

        // Changed ping publishes immediately
        assert!(ActiveServerState::update_ping_if_changed(
            Some(pid),
            41,
            &mut last_published
        ));
        assert_eq!(last_published, Some(41));
        assert_eq!(
            ActiveServerState::load_raw_or_default()
                .sessions
                .get(&pid)
                .unwrap()
                .ping_ms,
            Some(41)
        );
    }

    #[test]
    fn test_persistent_datacenter_cache_roundtrip_relocation_self_heal_and_ttl() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                ActiveServerState::clear();
                reset_geo_caches_for_test();
                crate::config::Paths::set_test_server_state_path(None);
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_dc_cache_universal_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        let state_file = temp_dir.join("active_server.json");
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        crate::config::Paths::set_test_server_state_path(Some(state_file));
        reset_geo_caches_for_test();

        let pid = std::process::id();
        // 1. Newly learned brand-new Roblox /24 (not in Tier 1A): persists to disk & serves whole /24
        let new_dubai = ServerLocation {
            ip: "128.116.124.33".to_string(),
            country: "United Arab Emirates".to_string(),
            region: "Dubai".to_string(),
            city: "Dubai".to_string(),
            isp: Some("Roblox".to_string()),
        };
        save_persistent_datacenter("128.116.124.33", &new_dubai, false);
        assert!(crate::config::Paths::datacenter_cache_file().is_file());

        // Clear RAM caches to simulate full app restart and resolve a sibling IP in the same /24
        reset_geo_caches_for_test();
        let resolved_sibling = ServerTracker::resolve_location_with_rtt("128.116.124.91", Some(45))
            .expect("Must resolve sibling IP from persisted /24 datacenter cache");
        assert_eq!(resolved_sibling.city, "Dubai");
        assert_eq!(resolved_sibling.country, "United Arab Emirates");

        // 2. Global anycast prefix must NEVER persist to disk (depends on user's current ISP/VPN)
        let anycast_loc = ServerLocation {
            ip: "128.116.64.10".to_string(),
            country: "Germany".to_string(),
            region: "Hesse".to_string(),
            city: "Frankfurt am Main".to_string(),
            isp: Some("Roblox".to_string()),
        };
        save_persistent_datacenter("128.116.64.10", &anycast_loc, false);
        assert!(lookup_persistent_datacenter("128.116.64.10").is_none());

        // 3. Background relocation self-healing on a Tier 1A /24:
        //    - Same-metro hub (<250km, e.g. Ashburn vs Leesburg) must NOT trigger override
        let tier1a_ashburn = lookup_roblox_datacenter("128.116.56.33").unwrap();
        let leesburg = ServerLocation {
            ip: "128.116.56.33".to_string(),
            country: "United States".to_string(),
            region: "Virginia".to_string(),
            city: "Leesburg".to_string(),
            isp: Some("Roblox".to_string()),
        };
        assert!(ServerTracker::apply_relocation_verification_result(
            "128.116.56.33",
            &tier1a_ashburn,
            Some((leesburg, true)),
            Some(pid),
        )
        .is_none());
        assert_eq!(
            lookup_persistent_datacenter("128.116.56.33").unwrap().city,
            "Ashburn"
        );

        //    - Genuine cross-region relocation (>250km, high_confidence = true) MUST override Tier 1A,
        //      update live ActiveServerState, heal server_history, and survive restart!
        let tier1a_london = lookup_roblox_datacenter("128.116.31.33").unwrap();
        ActiveServerState::set_in_game(
            "128.116.31.33",
            &tier1a_london.formatted_string(),
            Some(150),
            Some(pid),
        );
        let relocated_dublin = ServerLocation {
            ip: "128.116.31.33".to_string(),
            country: "Ireland".to_string(),
            region: "Leinster".to_string(),
            city: "Dublin".to_string(),
            isp: Some("Roblox".to_string()),
        };
        // Low-confidence trace must NOT override Tier 1A
        assert!(ServerTracker::apply_relocation_verification_result(
            "128.116.31.33",
            &tier1a_london,
            Some((relocated_dublin.clone(), false)),
            Some(pid),
        )
        .is_none());

        // High-confidence trace overrides Tier 1A and updates live session + history
        let applied = ServerTracker::apply_relocation_verification_result(
            "128.116.31.33",
            &tier1a_london,
            Some((relocated_dublin.clone(), true)),
            Some(pid),
        );
        assert!(applied.is_some());
        let expected_fmt = relocated_dublin.formatted_string();
        assert_eq!(
            ActiveServerState::load_raw_or_default()
                .sessions
                .get(&pid)
                .unwrap()
                .server_location
                .as_deref(),
            Some(expected_fmt.as_str())
        );
        let history = crate::config::AppState::load_raw().server_history;
        assert_eq!(
            history
                .iter()
                .find(|e| e.server_ip == "128.116.31.33")
                .map(|e| e.location.as_str()),
            Some(expected_fmt.as_str())
        );

        // Wrong IP must be rejected by update_location_for_pid_if_ip (protects against hop race)
        assert!(!ActiveServerState::update_location_for_pid_if_ip(
            Some(pid),
            "128.116.50.33",
            "Singapore"
        ));

        // Override beats Tier 1A even after full cache reload
        reset_geo_caches_for_test();
        let after_restart = ServerTracker::resolve_location_with_rtt("128.116.31.88", Some(150))
            .expect("Must resolve relocated /24 from persisted override");
        assert_eq!(after_restart.city, "Dublin");
        assert_eq!(after_restart.country, "Ireland");

        // 4. Entries older than 7-day TTL expire cleanly
        let past_ts = 1_000_000u64;
        save_persistent_datacenter_at("128.116.125.10", &new_dubai, false, past_ts);
        assert!(
            lookup_persistent_datacenter_at("128.116.125.10", past_ts + DATACENTER_CACHE_TTL_SECS - 1)
                .is_some()
        );
        assert!(
            lookup_persistent_datacenter_at("128.116.125.10", past_ts + DATACENTER_CACHE_TTL_SECS)
                .is_none()
        );
    }

    #[test]
    fn test_parse_live_log_session_recovers_ingame_and_ignores_left_sessions() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_live_log_recover_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let ingame_log = dir.join("0.751.0_20261227T024454Z_Player_TEST1_last.log");
        std::fs::write(
            &ingame_log,
            concat!(
                "2026-12-27T02:44:55.786Z,1.786666,4020,6 [DFLog::SignalRCoreError] ID: 1 Disconnected - stop() called\n",
                "2026-12-27T02:44:57.821Z,3.821004,5530,6 [FLog::Output] ! Joining game 'f7749eb2-16f3-4530-aad3-72aa234836bd' place 101225787418195 at 10.26.9.138\n",
                "2026-12-27T02:44:57.826Z,3.826011,7978,7 [FLog::Network] UDMUX Address = 128.116.63.33, Port = 62740 | RCC Server Address = 10.26.9.138, Port = 62740\n",
                "2026-12-27T02:44:57.826Z,3.826011,7978,6,Info [DFLog::RbxTransportRnaExp] Creating connection to 128.116.63.33:62740\n",
                "2026-12-27T02:44:57.852Z,3.852011,5a58,6,Info [DFLog::RbxTransportRnaExpConnection] 128.116.63.33:62740. Handshake complete. scid=abc\n",
            ),
        )
        .unwrap();

        let sess = ActiveServerState::parse_live_log_session(&ingame_log, 34320)
            .expect("Must recover active InGame session from live log");
        assert_eq!(sess.pid, 34320);
        assert_eq!(sess.status, crate::config::ServerStatus::InGame);
        assert_eq!(sess.server_ip.as_deref(), Some("128.116.63.33"));
        assert_eq!(
            sess.server_location.as_deref(),
            Some("United States, Los Angeles, California (Roblox)")
        );
        assert_eq!(sess.place_id, Some(101225787418195));
        assert_eq!(
            sess.job_id.as_deref(),
            Some("f7749eb2-16f3-4530-aad3-72aa234836bd")
        );
        assert!(sess.ping_ms.is_some());

        // Appending a leave event must cause recovery to return None (player back in menu)
        let left_log = dir.join("0.751.0_20261227T024454Z_Player_TEST2_last.log");
        let mut left_text = std::fs::read_to_string(&ingame_log).unwrap();
        left_text.push_str("2026-12-27T02:50:00.000Z,305.0,5530,6 [FLog::Output] leaveUGCGameInternal\n");
        std::fs::write(&left_log, left_text).unwrap();
        assert!(ActiveServerState::parse_live_log_session(&left_log, 34320).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_legacy_non_roblox_datacenter_cache_self_heal_and_schema_v2() {
        struct Guard(std::path::PathBuf);
        impl Drop for Guard {
            fn drop(&mut self) {
                reset_geo_caches_for_test();
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "oxidestrap_dc_cache_schema_v2_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&temp_dir);
        let _ = std::fs::create_dir_all(&temp_dir);
        let _guard = Guard(temp_dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(temp_dir.clone()));
        reset_geo_caches_for_test();

        let now = current_unix_secs();
        let legacy_json = format!(
            r#"{{
  "35.156.247": {{
    "country": "United Kingdom",
    "region": "England",
    "city": "London",
    "isp": null,
    "verified_at": {now},
    "is_override": false
  }},
  "52.192.10": {{
    "country": "United Kingdom",
    "region": "England",
    "city": "London",
    "isp": null,
    "verified_at": {now},
    "is_override": false,
    "cache_schema": 1
  }},
  "128.116.122": {{
    "country": "France",
    "region": "Ile-de-France",
    "city": "Paris",
    "isp": "Roblox",
    "verified_at": {now},
    "is_override": false
  }},
  "128.116.126": {{
    "country": "Japan",
    "region": "Tokyo",
    "city": "Tokyo",
    "isp": null,
    "verified_at": {now},
    "is_override": false
  }}
}}"#
        );
        let cache_file = crate::config::Paths::datacenter_cache_file();
        if let Some(parent) = cache_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&cache_file, legacy_json).unwrap();

        // 1. Legacy schema-0 and schema-1 non-Roblox transit-hop entries (isp: null) must miss
        //    so the next lookup re-resolves via Step 0 destination PTR and self-heals.
        assert!(lookup_persistent_datacenter_at("35.156.247.212", now).is_none());
        assert!(lookup_persistent_datacenter_at("52.192.10.5", now).is_none());

        // 2. Legacy Roblox 128.116.x.x entries stay unaffected (<1us fast path).
        let rbx_paris = lookup_persistent_datacenter_at("128.116.122.33", now)
            .expect("Legacy Roblox entry must remain valid");
        assert_eq!(rbx_paris.city, "Paris");
        assert_eq!(rbx_paris.isp.as_deref(), Some("Roblox"));
        let rbx_tokyo = lookup_persistent_datacenter_at("128.116.126.33", now)
            .expect("Legacy Roblox entry must remain valid even without isp");
        assert_eq!(rbx_tokyo.city, "Tokyo");

        // 3. Self-healed save stamps cache_schema == 2 and immediately resolves Frankfurt (Amazon AWS)
        //    even across a full cache reload.
        let frankfurt_aws = ServerLocation {
            ip: "35.156.247.212".to_string(),
            country: "Germany".to_string(),
            region: "Hesse".to_string(),
            city: "Frankfurt am Main".to_string(),
            isp: Some("Amazon AWS".to_string()),
        };
        save_persistent_datacenter_at("35.156.247.212", &frankfurt_aws, false, now);
        reset_geo_caches_for_test();

        let saved_raw = std::fs::read_to_string(&cache_file).unwrap();
        let saved_map: HashMap<String, CachedDatacenterEntry> =
            serde_json::from_str(&saved_raw).unwrap();
        assert_eq!(
            saved_map.get("35.156.247").map(|e| e.cache_schema),
            Some(CURRENT_DATACENTER_CACHE_SCHEMA)
        );

        let healed = lookup_persistent_datacenter_at("35.156.247.212", now)
            .expect("Schema-2 AWS entry must hit cache immediately");
        assert_eq!(healed.city, "Frankfurt am Main");
        assert_eq!(healed.region, "Hesse");
        assert_eq!(healed.country, "Germany");
        assert_eq!(healed.isp.as_deref(), Some("Amazon AWS"));

        let resolved = ServerTracker::resolve_location_with_rtt("35.156.247.212", None)
            .expect("resolve_location_with_rtt must serve schema-2 AWS entry");
        assert_eq!(resolved.city, "Frankfurt am Main");
        assert_eq!(resolved.isp.as_deref(), Some("Amazon AWS"));

        // 4. Schema-2 non-Roblox entry with isp: None (no cloud PTR) must NOT endlessly miss.
        let third_party = ServerLocation {
            ip: "198.51.100.42".to_string(),
            country: "Netherlands".to_string(),
            region: "North Holland".to_string(),
            city: "Amsterdam".to_string(),
            isp: None,
        };
        save_persistent_datacenter_at("198.51.100.42", &third_party, false, now);
        reset_geo_caches_for_test();
        let cached_third_party = lookup_persistent_datacenter_at("198.51.100.42", now)
            .expect("Schema-2 non-Roblox entry with isp: None must stay cached");
        assert_eq!(cached_third_party.city, "Amsterdam");
        assert_eq!(cached_third_party.isp, None);
    }

    #[test]
    fn test_unicode_turkish_i_extractors_cgnat_url_decode_teleport_and_dc_confidence() {
        // 1. Unicode 'İ' (expands under to_lowercase) must never panic in extractors
        let line_u = "İİİ \"UserName\":\"TestPlayer_99\", userid:12345678, place 987654321, jobId:abcdef12-3456-7890";
        assert_eq!(
            ServerTracker::extract_username(line_u).as_deref(),
            Some("TestPlayer_99")
        );
        assert_eq!(ServerTracker::extract_user_id(line_u), Some(12345678));
        assert_eq!(ServerTracker::extract_place_id(line_u), Some(987654321));
        assert_eq!(
            ServerTracker::extract_job_id(line_u).as_deref(),
            Some("abcdef12-3456-7890")
        );

        // 2. RFC 6598 CGNAT (100.64.0.0/10) rejected by is_valid_public_ipv4
        assert!(!ServerTracker::is_valid_public_ipv4("100.64.0.1"));
        assert!(!ServerTracker::is_valid_public_ipv4("100.127.255.254"));
        assert!(ServerTracker::is_valid_public_ipv4("100.63.255.254"));
        assert!(ServerTracker::is_valid_public_ipv4("100.128.0.1"));

        // 3. url_decode_line decodes multi-byte UTF-8 and preserves trailing %X cleanly
        assert_eq!(
            ServerTracker::url_decode_line("Hello+%E2%9C%93+100%25%2"),
            "Hello \u{2713} 100%%2"
        );
        assert_eq!(ServerTracker::url_decode_line("trail%"), "trail%");

        // 4. Teleport soft disconnects must NOT wipe a newly established InGame IP in parse_live_log_session
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_st_hardening_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("0.751.0_Player_teleport.log");
        let mut raw_log = Vec::new();
        raw_log.extend_from_slice(
            b"2026-10-06T04:50:36.669Z,10.0,1a2b,6 Client:Disconnect\n\
              2026-10-06T04:50:36.701Z,10.1,1a2b,6 ! Joining game '04216e0f-0dde-4846' place 117398147513099 at 10.204.7.145\n\
              2026-10-06T04:50:36.706Z,10.2,1a2b,6 UDMUX Address = 128.116.127.33, Port = 61938\n\
              2026-10-06T04:50:36.767Z,10.3,1a2b,6 Connection lost\n\
              2026-10-06T04:50:36.767Z,10.4,1a2b,6 Disconnection Notification. Reason: 285\n\
              2026-10-06T04:50:36.783Z,10.5,1a2b,6 Closing connection to 128.116.1.33:58899\n\
              invalid utf8 byte -> \xFF\xFE still alive\n",
        );
        std::fs::write(&log_path, raw_log).unwrap();

        let sess = ActiveServerState::parse_live_log_session(&log_path, std::process::id())
            .expect("teleport soft disconnects and invalid UTF-8 must not wipe InGame session");
        assert_eq!(sess.server_ip.as_deref(), Some("128.116.127.33"));
        assert_eq!(sess.job_id.as_deref(), Some("04216e0f-0dde-4846"));
        assert_eq!(sess.place_id, Some(117398147513099));

        // 5. datacenter_cache skips low-confidence traceroute results
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                crate::config::Paths::set_test_oxidestrap_dir(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _dc_guard = TempDirGuard(dir.clone());
        crate::config::Paths::set_test_oxidestrap_dir(Some(dir.clone()));
        reset_geo_caches_for_test();
        let low_conf_loc = ServerLocation {
            ip: "198.51.100.77".to_string(),
            country: "Germany".to_string(),
            region: "Hesse".to_string(),
            city: "Frankfurt am Main".to_string(),
            isp: Some("Transit".to_string()),
        };
        assert!(!persist_traceroute_location_if_confident(
            "198.51.100.77",
            &low_conf_loc,
            false,
            false
        ));
        assert!(lookup_persistent_datacenter("198.51.100.77").is_none());

        assert!(persist_traceroute_location_if_confident(
            "198.51.100.77",
            &low_conf_loc,
            false,
            true
        ));
        assert!(lookup_persistent_datacenter("198.51.100.77").is_some());
    }
}
