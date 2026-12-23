use std::borrow::Cow;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::launcher::notification::OsNotifier;

static LOCATION_CACHE: OnceLock<Mutex<HashMap<String, ServerLocation>>> = OnceLock::new();
const ICMP_WINNER_CACHE_CAP: usize = 64;
const STATIC_LOOKUP_CACHE_CAP: usize = 256;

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

#[allow(dead_code)]
#[derive(Debug, serde::Deserialize)]
struct IpInfoResp {
    pub ip: Option<String>,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub org: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
struct IpWhoIsResp {
    pub success: Option<bool>,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub connection: Option<IpWhoIsConnection>,
}

#[derive(Debug, serde::Deserialize)]
struct IpWhoIsConnection {
    pub isp: Option<String>,
    pub org: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
struct IpApiResp {
    pub status: Option<String>,
    pub country: Option<String>,
    #[serde(rename = "regionName")]
    pub region_name: Option<String>,
    pub city: Option<String>,
    pub isp: Option<String>,
    pub org: Option<String>,
    #[serde(rename = "as")]
    pub as_field: Option<String>,
}

/// Normalizes 2-letter ISO country codes into full English names for clean display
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
pub fn clean_isp_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("AS") {
        if let Some(space_idx) = trimmed.find(' ') {
            return trimmed[space_idx + 1..].trim().to_string();
        }
    }
    trimmed.to_string()
}

/// Checks whether an IPv4 address belongs to Roblox Autonomous System blocks (AS22697, AS11281)
pub fn is_roblox_ip(ip: &str) -> bool {
    let Ok(addr) = Ipv4Addr::from_str(ip) else {
        return false;
    };
    let [o0, o1, o2, _] = addr.octets();
    // AS22697: 128.116.0.0/16
    if o0 == 128 && o1 == 116 { return true; }
    // AS22697: 103.140.28.0/23
    if o0 == 103 && o1 == 140 && (o2 == 28 || o2 == 29) { return true; }
    // AS22697: 205.201.62.0/23
    if o0 == 205 && o1 == 201 && (o2 == 62 || o2 == 63) { return true; }
    // AS22697: 141.193.32.0/23
    if o0 == 141 && o1 == 193 && (o2 == 32 || o2 == 33) { return true; }
    // AS11281 / AS11284 (Roblox Corporate): 204.13.168.0/21
    if o0 == 204 && o1 == 13 && (168..=175).contains(&o2) { return true; }
    // AS11281 / AS11284: 204.9.184.0/24
    if o0 == 204 && o1 == 9 && o2 == 184 { return true; }
    // AS11281 / AS11284: 23.173.192.0/24
    if o0 == 23 && o1 == 173 && o2 == 192 { return true; }
    false
}

/// Authoritative mapping table for known Roblox datacenters and game server subnets.
/// Sub-millisecond lookup, eliminates false provider mapping (e.g. Poland for Atlanta, Hong Kong for Dallas).
pub fn lookup_roblox_datacenter(ip: &str) -> Option<ServerLocation> {
    let addr = Ipv4Addr::from_str(ip).ok()?;
    let [o0, o1, o2, _] = addr.octets();

    // AS22697: 128.116.0.0/16
    if o0 == 128 && o1 == 116 {
        let (city, region, country) = match o2 {
            // US East / Southeast: Atlanta, GA (Fixes user-reported "Poland" false location)
            2 | 22 | 99 => ("Atlanta", "Georgia", "United States"),

            // US West: Los Angeles, CA
            1 | 63 | 116 => ("Los Angeles", "California", "United States"),

            // US South / Central: Dallas, TX
            14 | 95 => ("Dallas", "Texas", "United States"),

            // US Midwest: Chicago, IL
            48 | 84 | 88 | 101 => ("Chicago", "Illinois", "United States"),

            // US Mid-Atlantic: Ashburn, VA
            11 | 53 | 56 | 80 | 87 => ("Ashburn", "Virginia", "United States"),

            // US Mid-Atlantic: Leesburg, VA
            74 | 92 | 93 | 94 | 102 => ("Leesburg", "Virginia", "United States"),

            // US East: New York City / NJ
            15 | 16 | 17 | 30 | 32 => ("New York City", "New York", "United States"),

            // US Southeast: Miami, FL
            45 | 127 => ("Miami", "Florida", "United States"),

            // US West: San Jose / Silicon Valley, CA
            67 | 81 => ("San Jose", "California", "United States"),

            // US Northwest: Seattle, WA
            115 => ("Seattle", "Washington", "United States"),

            // US West: San Mateo HQ, CA
            0 | 20 | 24 | 40 | 57 | 60 | 64 | 70 | 100 | 105 | 117 => {
                ("San Mateo", "California", "United States")
            }

            // Europe: Frankfurt, Germany
            5 | 44 => ("Frankfurt am Main", "Hesse", "Germany"),

            // Europe: Paris, France
            13 => ("Paris", "Île-de-France", "France"),

            // Europe: Amsterdam, Netherlands
            21 => ("Amsterdam", "North Holland", "Netherlands"),

            // Europe: London, United Kingdom
            31 | 35 | 72 => ("London", "England", "United Kingdom"),

            // Asia-Pacific: Singapore
            46 | 50 | 54 | 97 => ("Singapore", "Singapore", "Singapore"),

            // Asia-Pacific: Mumbai, India
            7 | 47 => ("Mumbai", "Maharashtra", "India"),

            // Asia-Pacific: Sydney, Australia
            51 => ("Sydney", "New South Wales", "Australia"),

            // Asia-Pacific: Tokyo, Japan
            55 | 120 => ("Tokyo", "Tokyo", "Japan"),

            // South America: São Paulo, Brazil
            86 => ("São Paulo", "São Paulo", "Brazil"),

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

    // Other AS22697 prefixes
    if o0 == 103 && o1 == 140 {
        if o2 == 28 {
            return Some(ServerLocation {
                ip: ip.to_string(),
                country: "Singapore".to_string(),
                region: "Singapore".to_string(),
                city: "Singapore".to_string(),
                isp: Some("Roblox".to_string()),
            });
        } else if o2 == 29 {
            return Some(ServerLocation {
                ip: ip.to_string(),
                country: "Japan".to_string(),
                region: "Tokyo".to_string(),
                city: "Tokyo".to_string(),
                isp: Some("Roblox".to_string()),
            });
        }
    }

    if o0 == 205 && o1 == 201 && (o2 == 62 || o2 == 63) {
        return Some(ServerLocation {
            ip: ip.to_string(),
            country: "United States".to_string(),
            region: "California".to_string(),
            city: "San Jose".to_string(),
            isp: Some("Roblox".to_string()),
        });
    }

    if o0 == 141 && o1 == 193 && (o2 == 32 || o2 == 33) {
        return Some(ServerLocation {
            ip: ip.to_string(),
            country: "United States".to_string(),
            region: "Illinois".to_string(),
            city: "Chicago".to_string(),
            isp: Some("Roblox".to_string()),
        });
    }

    // Corporate blocks default to San Mateo HQ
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

    /// Resolves an IP address to geographical location details (Country, City, Region, ISP).
    /// Uses an authoritative Roblox datacenter table first, then Bloxstrap's primary provider (ipinfo.io),
    /// followed by ipwho.is, and ip-api.com as fallback with anti-false-location validation.
    fn query_ipinfo_location(agent: &ureq::Agent, ip: &str) -> Option<ServerLocation> {
        let ipinfo_url = format!("https://ipinfo.io/{}/json", ip);
        let resp = agent
            .get(&ipinfo_url)
            .set("User-Agent", "OxideStrap-Roblox-Launcher/0.1")
            .timeout(Duration::from_millis(650))
            .call()
            .ok()?;
        let parsed = resp.into_json::<IpInfoResp>().ok()?;
        let country_raw = parsed.country.unwrap_or_default();
        if country_raw.trim().is_empty() {
            return None;
        }
        Some(ServerLocation {
            ip: ip.to_string(),
            country: canonicalize_country(&country_raw),
            region: parsed.region.unwrap_or_default(),
            city: parsed.city.unwrap_or_default(),
            isp: parsed.org.map(|o| clean_isp_name(&o)),
        })
    }

    fn query_ipwhois_location(agent: &ureq::Agent, ip: &str) -> Option<ServerLocation> {
        let ipwhois_url = format!("https://ipwho.is/{}", ip);
        let resp = agent
            .get(&ipwhois_url)
            .set("User-Agent", "OxideStrap-Roblox-Launcher/0.1")
            .timeout(Duration::from_millis(650))
            .call()
            .ok()?;
        let parsed = resp.into_json::<IpWhoIsResp>().ok()?;
        if !parsed.success.unwrap_or(false) {
            return None;
        }
        let country_raw = parsed.country.unwrap_or_default();
        if country_raw.trim().is_empty() {
            return None;
        }
        Some(ServerLocation {
            ip: ip.to_string(),
            country: canonicalize_country(&country_raw),
            region: parsed.region.unwrap_or_default(),
            city: parsed.city.unwrap_or_default(),
            isp: parsed
                .connection
                .and_then(|c| c.isp.or(c.org))
                .map(|i| clean_isp_name(&i)),
        })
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

    /// Resolves geolocation metadata (Country, Region/State, City, ISP) for a Roblox game server IP
    pub fn resolve_location(ip: &str) -> Option<ServerLocation> {
        // 1. Check in-memory cache
        if let Ok(cache) = get_cache().lock() {
            if let Some(loc) = cache.get(ip) {
                return Some(loc.clone());
            }
        }

        // 2. Authoritative Roblox datacenter routing table (sub-millisecond & 100% accurate)
        if let Some(loc) = lookup_roblox_datacenter(ip) {
            Self::cache_resolved_location(ip, &loc);
            return Some(loc);
        }

        let agent = crate::fastflags::catalog::DynamicFlagAggregator::create_agent()
            .unwrap_or_else(|_| ureq::agent());

        // 3 & 4. Race Primary (ipinfo.io) + Secondary (ipwho.is) in parallel (max 650ms total)
        let (ipinfo_res, ipwhois_res) = std::thread::scope(|s| {
            let a1 = agent.clone();
            let a2 = agent.clone();
            let h1 = s.spawn(move || Self::query_ipinfo_location(&a1, ip));
            let h2 = s.spawn(move || Self::query_ipwhois_location(&a2, ip));
            (h1.join().ok().flatten(), h2.join().ok().flatten())
        });

        if let Some(loc) = ipinfo_res.or(ipwhois_res) {
            Self::cache_resolved_location(ip, &loc);
            return Some(loc);
        }

        // 5. Fallback Provider: ip-api.com with ANTI-POISON / FALSE-LOCATION GUARD
        let ipapi_url = format!("http://ip-api.com/json/{}?fields=status,country,regionName,city,isp,org,as", ip);
        if let Ok(resp) = agent.get(&ipapi_url)
            .timeout(Duration::from_millis(650))
            .call()
        {
            if let Ok(parsed) = resp.into_json::<IpApiResp>() {
                if parsed.status.as_deref() == Some("success") {
                    let country_raw = parsed.country.unwrap_or_default();
                    let region = parsed.region_name.unwrap_or_default();
                    let city = parsed.city.unwrap_or_default();

                    // CRITICAL VALIDATION GUARD:
                    // ip-api.com is known to report "Poland" / "Warsaw" for US Roblox server IP blocks (e.g. 128.116.2.x Atlanta),
                    // and "Hong Kong" for US Dallas blocks (128.116.14.x).
                    // If an IP belongs to Roblox ASN blocks, reject these poisoned / impossible responses!
                    let is_roblox = is_roblox_ip(ip)
                        || parsed.isp.as_deref().map_or(false, |s| s.to_ascii_lowercase().contains("roblox"))
                        || parsed.org.as_deref().map_or(false, |s| s.to_ascii_lowercase().contains("roblox"))
                        || parsed.as_field.as_deref().map_or(false, |s| s.to_ascii_lowercase().contains("roblox"));

                    let is_poisoned = is_roblox && (
                        country_raw == "Poland"
                        || city == "Warsaw"
                        || (country_raw == "Hong Kong" && ip.starts_with("128.116."))
                    );

                    if !is_poisoned && !country_raw.trim().is_empty() {
                        let isp = parsed.isp.or(parsed.org).map(|i| clean_isp_name(&i));
                        let loc = ServerLocation {
                            ip: ip.to_string(),
                            country: canonicalize_country(&country_raw),
                            region,
                            city,
                            isp,
                        };
                        Self::cache_resolved_location(ip, &loc);
                        return Some(loc);
                    }
                }
            }
        }

        // 6. Ultimate Roblox ASN fallback (if network is completely offline for a Roblox server IP)
        if is_roblox_ip(ip) {
            let loc = ServerLocation {
                ip: ip.to_string(),
                country: "United States".to_string(),
                region: "California".to_string(),
                city: "San Mateo".to_string(),
                isp: Some("Roblox".to_string()),
            };
            Self::cache_resolved_location(ip, &loc);
            return Some(loc);
        }

        None
    }

    /// Checks whether a log line indicates that the player has left an active game back to the menu or disconnected.
    pub fn is_leave_event(line: &str) -> bool {
        line.contains("leaveUGCGameInternal")
            || line.contains("returnToLuaApp")
            || line.contains("returnToLuaAppInternal")
            || line.contains("destroyLuaApp: (stage:UGCGame)")
            || line.contains("setStage: (stage:Native)")
            || line.contains("setStage: (stage:LuaApp)")
            || line.contains("setStage: (stage:InitializedLuaApp)")
            || line.contains("Entered app session")
            || line.contains("returning from game")
            || line.contains("Client:Disconnect")
            || line.contains("Disconnected from server")
            || line.contains("Disconnection Notification")
            || line.contains("Connection lost")
            || line.contains("Closing connection")
            || line.contains("Closed connection")
            || line.contains("Stopped ping thread")
            || line.contains("Ping thread exiting")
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

    /// Extracts ping / round-trip latency in milliseconds from Roblox client log lines if reported.
    /// Handles engine outputs such as: "[Net] rtt 26 ms", "ping: 45 ms", etc.
    pub fn extract_ping(line: &str) -> Option<u32> {
        if !contains_ascii_ci(line, b"rtt")
            && !contains_ascii_ci(line, b"ping")
            && !contains_ascii_ci(line, b"latency")
        {
            return None;
        }
        let lower = line.to_lowercase();
        let patterns = ["rtt ", "rtt: ", "ping: ", "ping ", "latency: ", "latency "];
        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let slice = &lower[idx + pat.len()..];
                let num_len = slice.bytes().take_while(|b| b.is_ascii_digit()).count();
                if let Ok(ping) = slice[..num_len].parse::<u32>() {
                    if (1..=2000).contains(&ping) {
                        return Some(ping);
                    }
                }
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

        let lower = normalized.to_lowercase();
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
        let lower = normalized.to_lowercase();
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

    /// Helper to decode percent-encoded characters (%3a, %22, %2c, etc.) in log lines
    pub fn url_decode_line(s: &str) -> String {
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

    /// Extracts game instance JobId (UUID) from Roblox client log lines
    pub fn extract_job_id(line: &str) -> Option<String> {
        if !contains_ascii_ci(line, b"joining game ")
            && !contains_ascii_ci(line, b"job")
            && !contains_ascii_ci(line, b"gameid")
            && !contains_ascii_ci(line, b"instance")
        {
            return None;
        }
        let lower = line.to_lowercase();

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
        let lower = line.to_lowercase();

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
                48 | 84 | 88 | 101 => Some("128.116.48.3"),

                // US East: New York City / NJ
                15 | 16 | 17 | 30 | 32 => Some("128.116.30.3"),

                // US Southeast: Miami, FL
                45 | 127 => Some("128.116.45.3"),

                // US Northwest: Seattle, WA
                115 => Some("128.116.115.3"),

                // US West: Los Angeles, CA
                1 | 63 | 116 => Some("128.116.116.3"),

                // US Mid-Atlantic: Ashburn & Leesburg, VA (uses East Coast edge)
                11 | 53 | 56 | 80 | 87 | 74 | 92 | 93 | 94 | 102 => Some("128.116.2.3"),

                // US West: San Jose & San Mateo HQ, CA
                67 | 81 | 0 | 20 | 24 | 40 | 57 | 60 | 64 | 70 | 100 | 105 | 117 => {
                    Some("128.116.116.3")
                }

                // Europe: London, United Kingdom
                31 | 35 | 72 => Some("128.116.31.3"),

                // Europe: Frankfurt, Germany
                5 | 44 => Some("128.116.5.3"),

                // Europe: Paris & Amsterdam (uses Europe regional hub)
                13 | 21 => Some("128.116.31.3"),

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

        // Other Roblox AS22697 prefixes
        if o0 == 103 && o1 == 140 {
            if o2 == 28 {
                return Some("128.116.50.3"); // Singapore
            } else if o2 == 29 {
                return Some("128.116.120.3"); // Tokyo
            }
        }

        if o0 == 205 && o1 == 201 && (o2 == 62 || o2 == 63) {
            return Some("128.116.116.3"); // San Jose
        }

        if o0 == 141 && o1 == 193 && (o2 == 32 || o2 == 33) {
            return Some("128.116.48.3"); // Chicago
        }

        None
    }

    #[cfg(windows)]
    fn icmp_ping_once_u32(target_ip_u32: u32, timeout_ms: u32) -> Option<u32> {
        #[repr(C)]
        #[allow(non_snake_case)]
        struct IcmpEchoReply {
            Address: u32,
            Status: u32,
            RoundTripTime: u32,
            DataSize: u16,
            Reserved: u16,
            Data: *mut u8,
            Options: [u8; 8],
        }

        #[repr(C, align(8))]
        struct AlignedReplyBuf([u8; std::mem::size_of::<IcmpEchoReply>() + 5 + 8]);

        let send_data = [b'O', b'x', b'i', b'd', b'e'];
        let mut reply_buf = AlignedReplyBuf([0u8; std::mem::size_of::<IcmpEchoReply>() + 5 + 8]);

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
    #[cfg(windows)]
    pub fn measure_ping(ip_str: &str) -> Option<u32> {
        let ipv4 = Ipv4Addr::from_str(ip_str).ok()?;

        // Fast path: reuse the previously discovered winning ICMP endpoint for this server IP
        // with a single synchronous probe (zero 6-thread fanout on steady-state 3.5s polls).
        if let Some(winning_ip) = get_cached_icmp_winner(ip_str) {
            if let Some(rtt) = Self::icmp_ping_once(&winning_ip, 300) {
                return Some(rtt);
            }
            evict_cached_icmp_winner(ip_str);
        }

        let ip_bytes = ipv4.octets();
        let ip_u32 = u32::from_ne_bytes(ip_bytes);

        // Build ordered priority probe list (direct IP -> /24 subnet edge nodes -> regional facility edge)
        // and execute concurrently to cap worst-case timeout at ~300ms instead of 2.5s sequential wait.
        let mut probe_targets: Vec<(Ipv4Addr, u32)> = Vec::with_capacity(6);
        probe_targets.push((ipv4, ip_u32));
        for host in [3, 4, 1, 2] {
            if host != ip_bytes[3] {
                let edge_octets = [ip_bytes[0], ip_bytes[1], ip_bytes[2], host];
                let edge_v4 = Ipv4Addr::from(edge_octets);
                probe_targets.push((edge_v4, u32::from_ne_bytes(edge_octets)));
            }
        }
        if let Some(edge_ip_str) = Self::get_regional_edge_ip(ip_str) {
            if let Ok(edge_v4) = Ipv4Addr::from_str(edge_ip_str) {
                let edge_u32 = u32::from_ne_bytes(edge_v4.octets());
                if !probe_targets.iter().any(|&(_, u)| u == edge_u32) {
                    probe_targets.push((edge_v4, edge_u32));
                }
            }
        }

        let results: Vec<(Ipv4Addr, Option<u32>)> = std::thread::scope(|s| {
            let handles: Vec<_> = probe_targets
                .iter()
                .map(|&(addr, target)| {
                    s.spawn(move || (addr, Self::icmp_ping_once_u32(target, 300)))
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });

        for (winner_addr, rtt_opt) in results {
            if let Some(rtt) = rtt_opt {
                store_cached_icmp_winner(ip_str, winner_addr.to_string());
                return Some(rtt);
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
        if let Ok(resp) = agent.get(&universe_url).call() {
            if let Ok(text) = resp.into_string() {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(univ_id) = val.get("universeId").and_then(|u| u.as_u64()) {
                        if univ_id > 0 {
                            let games_url = format!(
                                "https://games.roblox.com/v1/games?universeIds={}",
                                univ_id
                            );
                            if let Ok(g_resp) = agent.get(&games_url).call() {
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
        if let Ok(resp) = agent.get(&details_url).call() {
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
                let count = if let Ok(mut strikes) = Self::unreachable_strikes_cache().lock() {
                    let next_count = strikes.get(&key).copied().unwrap_or(0).saturating_add(1);
                    bounded_cache_insert(
                        &mut strikes,
                        key.clone(),
                        next_count,
                        STATIC_LOOKUP_CACHE_CAP,
                    );
                    next_count
                } else {
                    2
                };
                if count >= 2 {
                    if let Ok(mut strikes) = Self::unreachable_strikes_cache().lock() {
                        strikes.remove(&key);
                    }
                    (None, true)
                } else {
                    (None, false)
                }
            }
        }
    }

    pub fn is_job_closed_on_roblox_api(place_id: u64, job_id: &str, timestamp: u64) -> Option<bool> {
        type ServerListCache = HashMap<u64, (u64, bool, Vec<String>)>;
        static SERVER_CACHE: std::sync::OnceLock<std::sync::Mutex<ServerListCache>> = std::sync::OnceLock::new();
        static LAST_SERVERS_API_CALL: std::sync::OnceLock<std::sync::Mutex<Option<std::time::Instant>>> =
            std::sync::OnceLock::new();

        let cache = SERVER_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
        let rate_limiter = LAST_SERVERS_API_CALL.get_or_init(|| std::sync::Mutex::new(None));

        let now = current_unix_secs();
        let age_secs = now.saturating_sub(timestamp);

        if let Ok(guard) = cache.lock() {
            if let Some((fetched_at, is_complete_page, ids)) = guard.get(&place_id) {
                if now.saturating_sub(*fetched_at) < 90 {
                    if ids.iter().any(|id| id == job_id) {
                        return Some(false);
                    }
                    if *is_complete_page || age_secs >= 4 * 3600 {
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
        if let Ok(resp) = agent.get(&url).call() {
            if let Ok(text) = resp.into_string() {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(data) = val.get("data").and_then(|d| d.as_array()) {
                        let next_cursor_is_null = val
                            .get("nextPageCursor")
                            .map(|c| c.is_null())
                            .unwrap_or(true);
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
                        if next_cursor_is_null || age_secs >= 4 * 3600 {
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
        let resp = agent.get(&url).call().ok()?;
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

    /// Handles detection of a newly joined server while reusing caller's already-loaded `AppConfig`
    /// to avoid redundant disk reads and JSON parses on join.
    pub fn on_server_detected_with_config(
        ip: &str,
        enable_notification: bool,
        initial_ping: Option<u32>,
        pid: Option<u32>,
        live_cfg: Option<&crate::config::AppConfig>,
    ) {
        let (location_opt, ping) = std::thread::scope(|s| {
            let loc_handle = s.spawn(|| Self::resolve_location(ip));
            let ping_handle = s.spawn(|| initial_ping.or_else(|| Self::measure_ping(ip)));
            (
                loc_handle.join().ok().flatten(),
                ping_handle.join().ok().flatten(),
            )
        });

        let location = location_opt.unwrap_or_else(|| ServerLocation {
            ip: ip.to_string(),
            country: "Unknown Location".to_string(),
            region: String::new(),
            city: String::new(),
            isp: if is_roblox_ip(ip) { Some("Roblox".to_string()) } else { None },
        });
        let summary = location.formatted_string();

        // Trigger configured server join notification channels first for minimal UI latency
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

        // Update persistent transient runtime state so the UI displays active server info, username & ping
        ActiveServerState::set_in_game(ip, &summary, ping, pid);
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
        Self::load().and_then(|s| s.format_hud_reshow_payload(cfg))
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

        static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_path = target_path.with_extension(format!("tmp.{}.{}", std::process::id(), count));

        std::fs::write(&tmp_path, &json)?;

        let mut replaced = false;
        for _ in 0..10 {
            if std::fs::rename(&tmp_path, &target_path).is_ok() {
                replaced = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        if !replaced {
            let _ = std::fs::write(&target_path, &json);
            let _ = std::fs::remove_file(&tmp_path);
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
        if let Some(state) = Self::load() {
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
        state.sync_primary();
        let _ = state.save_unlocked();

        // Also persist to AppState on disk so rejoin remains possible after restart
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
        if let Some(first_hist) = app_state.server_history.first_mut() {
            if let Some(p_id) = place_id {
                if first_hist.place_id.is_none() {
                    first_hist.place_id = Some(p_id);
                    changed = true;
                }
            }
            if let Some(jid) = job_id {
                if first_hist.job_id.is_none() {
                    first_hist.job_id = Some(jid.to_string());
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
            state.pid = None;
            state.ip = None;
            state.location = None;
            state.ping_ms = None;
            state.job_id = None;
            state.place_id = None;
            state.status = crate::config::ServerStatus::InMenu;
            state.updated_at = now;
            state.sessions.clear();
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
            state.pid = None;
            state.ip = None;
            state.location = None;
            state.ping_ms = None;
            state.status = crate::config::ServerStatus::Connecting;
            state.updated_at = now;
            state.sessions.clear();
        }
        state.sync_primary();
        let _ = state.save_unlocked();
    }

    pub fn set_in_game(ip: &str, location: &str, ping_ms: Option<u32>, pid: Option<u32>) {
        let (recorded_place, recorded_job, recorded_user) = {
            let _lock = ActiveStateFileLock::acquire();
            let mut state = Self::load_raw_or_default();
            let now = current_unix_secs();
            let local_account = ServerTracker::detect_local_roblox_account();
            let (sess_place, sess_job, sess_user) = if let Some(p) = pid {
                let session = state.sessions.entry(p).or_insert_with(|| RobloxSession {
                    pid: p,
                    ..Default::default()
                });
                session.server_ip = Some(ip.to_string());
                session.server_location = Some(location.to_string());
                session.ping_ms = ping_ms.or(session.ping_ms);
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
                )
            } else {
                state.pid = None;
                state.sessions.clear();
                (
                    state.place_id,
                    state.job_id.clone(),
                    local_account.map(|(_, u)| u).or_else(|| state.username.clone()),
                )
            };
            state.ip = Some(ip.to_string());
            state.location = Some(location.to_string());
            state.ping_ms = ping_ms;
            state.username = sess_user.clone();
            state.status = crate::config::ServerStatus::InGame;
            state.updated_at = now;
            state.sync_primary();
            let _ = state.save_unlocked();
            (sess_place, sess_job, sess_user)
        };

        crate::config::AppState::record_server_history_with_user(
            ip,
            location,
            ping_ms,
            recorded_place,
            recorded_job,
            recorded_user,
        );
    }

    #[allow(dead_code)]
    pub fn update_ping(ping_ms: u32) {
        Self::update_ping_for_pid(None, ping_ms);
    }

    /// Fast-path watcher ping publisher: skips mutex locking and `active_server.json`
    /// read/write completely when `ping_ms` matches `last_published_ping_ms`, while
    /// keeping the first publish (`None`) and any changed value instant.
    pub fn update_ping_if_changed(
        pid: Option<u32>,
        ping_ms: u32,
        last_published_ping_ms: &mut Option<u32>,
    ) -> bool {
        if *last_published_ping_ms == Some(ping_ms) {
            return false;
        }
        Self::update_ping_for_pid(pid, ping_ms);
        *last_published_ping_ms = Some(ping_ms);
        true
    }

    pub fn update_ping_for_pid(pid: Option<u32>, ping_ms: u32) {
        let _lock = ActiveStateFileLock::acquire();
        let mut state = Self::load_raw_or_default();
        let now = current_unix_secs();
        let mut changed = false;

        if let Some(p) = pid {
            if let Some(session) = state.sessions.get_mut(&p) {
                if session.status == crate::config::ServerStatus::InGame {
                    if session.ping_ms == Some(ping_ms) {
                        return;
                    }
                    session.ping_ms = Some(ping_ms);
                    session.updated_at = now;
                    changed = true;
                }
            } else if state.sessions.is_empty()
                && state.status == crate::config::ServerStatus::InGame
            {
                if state.ping_ms == Some(ping_ms) {
                    return;
                }
                state.ping_ms = Some(ping_ms);
                state.updated_at = now;
                changed = true;
            }
        } else if !state.sessions.is_empty() {
            for session in state.sessions.values_mut() {
                if session.status == crate::config::ServerStatus::InGame
                    && session.ping_ms != Some(ping_ms)
                {
                    session.ping_ms = Some(ping_ms);
                    session.updated_at = now;
                    changed = true;
                }
            }
        } else if state.status == crate::config::ServerStatus::InGame {
            if state.ping_ms == Some(ping_ms) {
                return;
            }
            state.ping_ms = Some(ping_ms);
            state.updated_at = now;
            changed = true;
        }

        if !changed {
            return;
        }
        if state.sessions.is_empty() && state.status == crate::config::ServerStatus::InGame {
            state.ping_ms = Some(ping_ms);
            state.updated_at = now;
        }
        state.sync_primary();
        let _ = state.save_unlocked();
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
        // Chicago AS22697
        let loc = ServerTracker::resolve_location("141.193.32.1").unwrap();
        assert_eq!(loc.city, "Chicago");
        let loc = ServerTracker::resolve_location("141.193.33.1").unwrap();
        assert_eq!(loc.city, "Chicago");

        // San Jose AS22697
        let loc = ServerTracker::resolve_location("205.201.62.1").unwrap();
        assert_eq!(loc.city, "San Jose");
        let loc = ServerTracker::resolve_location("205.201.63.1").unwrap();
        assert_eq!(loc.city, "San Jose");

        // Singapore & Tokyo AS22697
        let loc = ServerTracker::resolve_location("103.140.28.1").unwrap();
        assert_eq!(loc.city, "Singapore");
        let loc = ServerTracker::resolve_location("103.140.29.1").unwrap();
        assert_eq!(loc.city, "Tokyo");

        // Corporate San Mateo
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
}
