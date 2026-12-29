use std::net::Ipv4Addr;
use std::str::FromStr;
use std::time::{Duration, Instant};

use crate::launcher::server_tracker::{is_roblox_ip, ServerLocation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceHop {
    pub ttl: u8,
    pub ip: Ipv4Addr,
    pub rtt_ms: u32,
    pub reached_target: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetroInfo {
    pub city: &'static str,
    pub region: &'static str,
    pub country: &'static str,
    pub lat: f32,
    pub lon: f32,
}

#[inline]
fn m(
    city: &'static str,
    region: &'static str,
    country: &'static str,
    lat: f32,
    lon: f32,
) -> MetroInfo {
    MetroInfo {
        city,
        region,
        country,
        lat,
        lon,
    }
}

/// Deterministic Haversine great-circle distance in kilometers between two WGS84 lat/lon pairs.
pub fn haversine_km(lat1: f32, lon1: f32, lat2: f32, lon2: f32) -> f64 {
    const EARTH_RADIUS_KM: f64 = 6371.0;
    let d_lat = ((lat2 - lat1) as f64).to_radians();
    let d_lon = ((lon2 - lon1) as f64).to_radians();
    let a1 = (lat1 as f64).to_radians();
    let a2 = (lat2 as f64).to_radians();
    let h = (d_lat * 0.5).sin().powi(2) + a1.cos() * a2.cos() * (d_lon * 0.5).sin().powi(2);
    2.0 * EARTH_RADIUS_KM * h.clamp(0.0, 1.0).sqrt().asin()
}

/// Returns approximate `(lat, lon)` for any known canonical city name (used for metro-proximity
/// hysteresis and speed-of-light RTT sanity checks).
pub fn city_coordinates(city: &str, _country: &str) -> Option<(f32, f32)> {
    let norm: String = city
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if norm.is_empty() {
        return None;
    }
    if norm == "sanmateo" {
        return Some((37.563, -122.326));
    }
    if norm == "frankfurtammain" {
        return Some((50.111, 8.682));
    }
    if norm == "newyorkcity" || norm == "newyork" {
        return Some((40.713, -74.006));
    }
    if norm == "saopaulo" || norm == "sopaulo" {
        return Some((-23.551, -46.633));
    }
    if norm == "leesburg" {
        return Some((39.116, -77.564));
    }
    metro_by_full_or_carrier_token(&norm).map(|info| (info.lat, info.lon))
}

/// Metro-proximity hysteresis rule: returns `true` ONLY when `new_loc` is genuinely in a different
/// region (`> 250 km` away) from `old_loc`. Prevents suburb/adjacent-hub thrashing (e.g.
/// Ashburn <-> Leesburg 15 km, San Jose <-> San Francisco 68 km, NYC <-> Newark 15 km), while
/// deterministically catching real Roblox `/24` relocations (e.g. London -> Manila 10,700 km).
pub fn is_relocation_beyond_metro(old_loc: &ServerLocation, new_loc: &ServerLocation) -> bool {
    if old_loc.city.eq_ignore_ascii_case(&new_loc.city)
        && old_loc.country.eq_ignore_ascii_case(&new_loc.country)
    {
        return false;
    }
    if let (Some((lat1, lon1)), Some((lat2, lon2))) = (
        city_coordinates(&old_loc.city, &old_loc.country),
        city_coordinates(&new_loc.city, &new_loc.country),
    ) {
        return haversine_km(lat1, lon1, lat2, lon2) > 250.0;
    }
    // If coordinates are unavailable, require country change to qualify as a relocation
    !old_loc.country.eq_ignore_ascii_case(&new_loc.country)
}

/// Speed-of-light fiber physics bound: returns `false` if reaching `server_loc` from `user_loc`
/// in `rtt_ms` is physically impossible (`distance_km > rtt_ms * 105 km/ms + 300 km`).
#[allow(dead_code)]
pub fn is_physically_plausible_rtt(
    user_city: &str,
    user_country: &str,
    server_city: &str,
    server_country: &str,
    rtt_ms: u32,
) -> bool {
    let Some((lat1, lon1)) = city_coordinates(user_city, user_country) else {
        return true;
    };
    let Some((lat2, lon2)) = city_coordinates(server_city, server_country) else {
        return true;
    };
    let dist_km = haversine_km(lat1, lon1, lat2, lon2);
    let max_possible_km = (rtt_ms as f64) * 105.0 + 300.0;
    dist_km <= max_possible_km
}

#[inline]
fn is_public_transit_ipv4(ip: Ipv4Addr) -> bool {
    let [o0, o1, _, _] = ip.octets();
    if o0 == 0 || o0 == 10 || o0 == 127 || o0 >= 224 {
        return false;
    }
    if o0 == 100 && (64..=127).contains(&o1) {
        return false; // RFC 6598 CGNAT
    }
    if o0 == 172 && (16..=31).contains(&o1) {
        return false;
    }
    if o0 == 192 && o1 == 168 {
        return false;
    }
    if o0 == 169 && o1 == 254 {
        return false;
    }
    true
}

#[cfg(windows)]
mod win_native {
    use std::net::Ipv4Addr;
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};

    // Exact Windows SDK IPExport.h layout (16B on x64, 8B on x86)
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct IpOptionInformation {
        pub ttl: u8,
        pub tos: u8,
        pub flags: u8,
        pub options_size: u8,
        pub options_data: *mut u8,
    }

    // Exact Windows SDK IPExport.h layout (40B on x64, 28B on x86)
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct IcmpEchoReply {
        pub address: u32,
        pub status: u32,
        pub round_trip_time: u32,
        pub data_size: u16,
        pub reserved: u16,
        pub data: *mut u8,
        pub options: IpOptionInformation,
    }

    pub(super) const IP_SUCCESS: u32 = 0;
    pub(super) const IP_TTL_EXPIRED_TRANSIT: u32 = 11013;

    #[link(name = "iphlpapi")]
    extern "system" {
        fn IcmpCreateFile() -> HANDLE;
        fn IcmpSendEcho(
            icmp_handle: HANDLE,
            destination_address: u32,
            request_data: *const u8,
            request_size: u16,
            request_options: *const std::ffi::c_void,
            reply_buffer: *mut u8,
            reply_size: u32,
            timeout: u32,
        ) -> u32;
        fn IcmpCloseHandle(icmp_handle: HANDLE) -> i32;
    }

    // Exact Windows SDK shared/windnsdef.h layout for DNS_RECORDW PTR response
    #[repr(C)]
    struct DnsRecordPtrW {
        p_next: *mut DnsRecordPtrW,
        p_name: *mut u16,
        w_type: u16,
        w_data_length: u16,
        flags: u32,
        dw_ttl: u32,
        dw_reserved: u32,
        p_name_host: *mut u16,
    }

    const DNS_TYPE_PTR: u16 = 0x000c;
    // DNS_QUERY_NO_NETBT (0x80) | DNS_QUERY_NO_MULTICAST (0x800) | DNS_QUERY_TREAT_AS_FQDN (0x1000)
    const DNS_QUERY_PTR_FAST_FLAGS: u32 = 0x0080 | 0x0800 | 0x1000;
    const DNS_FREE_RECORD_LIST: i32 = 1;

    #[link(name = "dnsapi")]
    extern "system" {
        fn DnsQuery_W(
            psz_name: *const u16,
            w_type: u16,
            options: u32,
            p_extra: *mut std::ffi::c_void,
            pp_query_results: *mut *mut DnsRecordPtrW,
            p_reserved: *mut *mut std::ffi::c_void,
        ) -> i32;
        fn DnsFree(p_data: *mut std::ffi::c_void, free_type: i32);
    }

    pub(super) fn send_ttl_probe(target: Ipv4Addr, ttl: u8, timeout_ms: u32) -> Option<super::TraceHop> {
        let handle = unsafe { IcmpCreateFile() };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let target_u32 = u32::from_ne_bytes(target.octets());
        let send_data = [b'O', b'x', b'T', b'r', b'c'];
        let opts = IpOptionInformation {
            ttl,
            tos: 0,
            flags: 0,
            options_size: 0,
            options_data: std::ptr::null_mut(),
        };
        #[repr(C, align(8))]
        struct AlignedReplyBuf([u8; std::mem::size_of::<IcmpEchoReply>() + 5 + 24]);
        let mut reply_buf = AlignedReplyBuf([0u8; std::mem::size_of::<IcmpEchoReply>() + 5 + 24]);

        let replies = unsafe {
            IcmpSendEcho(
                handle,
                target_u32,
                send_data.as_ptr(),
                send_data.len() as u16,
                &opts as *const IpOptionInformation as *const std::ffi::c_void,
                reply_buf.0.as_mut_ptr(),
                reply_buf.0.len() as u32,
                timeout_ms,
            )
        };
        unsafe {
            IcmpCloseHandle(handle);
        }

        if replies == 0 {
            return None;
        }
        let reply = unsafe { std::ptr::read_unaligned(reply_buf.0.as_ptr() as *const IcmpEchoReply) };
        if reply.status == IP_SUCCESS || reply.status == IP_TTL_EXPIRED_TRANSIT {
            let hop_ip = Ipv4Addr::from(reply.address.to_ne_bytes());
            let reached = reply.status == IP_SUCCESS || hop_ip == target;
            return Some(super::TraceHop {
                ttl,
                ip: hop_ip,
                rtt_ms: reply.round_trip_time,
                reached_target: reached,
            });
        }
        None
    }

    pub(super) fn reverse_dns_ptr(ip: Ipv4Addr) -> Option<String> {
        let [a, b, c, d] = ip.octets();
        let query = format!("{}.{}.{}.{}.in-addr.arpa\0", d, c, b, a);
        let wide: Vec<u16> = query.encode_utf16().collect();
        let mut results: *mut DnsRecordPtrW = std::ptr::null_mut();

        let status = unsafe {
            DnsQuery_W(
                wide.as_ptr(),
                DNS_TYPE_PTR,
                DNS_QUERY_PTR_FAST_FLAGS,
                std::ptr::null_mut(),
                &mut results,
                std::ptr::null_mut(),
            )
        };

        if status != 0 || results.is_null() {
            if !results.is_null() {
                unsafe {
                    DnsFree(results as *mut std::ffi::c_void, DNS_FREE_RECORD_LIST);
                }
            }
            return None;
        }

        let mut out: Option<String> = None;
        let mut cur = results;
        while !cur.is_null() {
            let rec = unsafe { &*cur };
            if rec.w_type == DNS_TYPE_PTR && !rec.p_name_host.is_null() {
                let mut len = 0usize;
                unsafe {
                    while len < 256 && *rec.p_name_host.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(rec.p_name_host, len);
                    let host = String::from_utf16_lossy(slice)
                        .trim_end_matches('.')
                        .to_ascii_lowercase();
                    if !host.is_empty() {
                        out = Some(host);
                        break;
                    }
                }
            }
            cur = rec.p_next;
        }

        unsafe {
            DnsFree(results as *mut std::ffi::c_void, DNS_FREE_RECORD_LIST);
        }
        out
    }
}

/// RAII guard limiting concurrent native traceroute / PTR waves to at most 1 active wave.
#[cfg(windows)]
struct AtomicWaveGuard(&'static std::sync::atomic::AtomicBool);

#[cfg(windows)]
impl AtomicWaveGuard {
    fn try_acquire(flag: &'static std::sync::atomic::AtomicBool) -> Option<Self> {
        use std::sync::atomic::Ordering;
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(flag))
    }
}

#[cfg(windows)]
impl Drop for AtomicWaveGuard {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// Runs a parallel native Win32 TTL-limited traceroute (TTLs 2..=26 — 25 hops covering local
/// ISP edge through long intercontinental paths) in a single ~550ms wall-clock wave with zero
/// external APIs, bounded to at most 1 concurrent wave process-wide.
#[cfg(windows)]
pub fn trace_route_hops(target: Ipv4Addr, hop_timeout_ms: u32) -> Vec<TraceHop> {
    static TRACE_WAVE_ACTIVE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    let Some(_wave_guard) = AtomicWaveGuard::try_acquire(&TRACE_WAVE_ACTIVE) else {
        return Vec::new();
    };

    let ttls: [u8; 25] = [
        2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
        26,
    ];
    let (tx, rx) = std::sync::mpsc::channel::<Option<TraceHop>>();
    for ttl in ttls {
        let tx_c = tx.clone();
        std::thread::spawn(move || {
            let _ = tx_c.send(win_native::send_ttl_probe(target, ttl, hop_timeout_ms));
        });
    }
    drop(tx);

    let deadline = Instant::now() + Duration::from_millis(hop_timeout_ms as u64 + 60);
    let mut hops = Vec::with_capacity(ttls.len());
    for _ in 0..ttls.len() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match rx.recv_timeout(remaining) {
            Ok(Some(hop)) => hops.push(hop),
            Ok(None) => continue,
            Err(_) => break,
        }
    }

    hops.sort_by_key(|h| h.ttl);
    // Truncate right after the earliest TTL that reached the target
    if let Some(first_hit_ttl) = hops.iter().find(|h| h.reached_target).map(|h| h.ttl) {
        hops.retain(|h| h.ttl <= first_hit_ttl);
    }
    hops
}

#[cfg(not(windows))]
pub fn trace_route_hops(_target: Ipv4Addr, _hop_timeout_ms: u32) -> Vec<TraceHop> {
    Vec::new()
}

/// Resolves reverse-DNS PTR records in parallel for up to 6 candidate hops using native
/// Windows `dnsapi.dll` (`DnsQuery_W`) with a strict overall wall-clock cap, bounded to at most
/// 1 concurrent wave process-wide.
#[cfg(windows)]
fn resolve_ptrs_parallel(ips: &[Ipv4Addr], cap_ms: u64) -> Vec<(Ipv4Addr, Option<String>)> {
    if ips.is_empty() {
        return Vec::new();
    }
    static PTR_WAVE_ACTIVE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    let Some(_wave_guard) = AtomicWaveGuard::try_acquire(&PTR_WAVE_ACTIVE) else {
        return ips.iter().map(|&ip| (ip, None)).collect();
    };
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Option<String>)>();
    for (idx, &ip) in ips.iter().enumerate() {
        let tx_c = tx.clone();
        std::thread::spawn(move || {
            let _ = tx_c.send((idx, win_native::reverse_dns_ptr(ip)));
        });
    }
    drop(tx);

    let mut out: Vec<(Ipv4Addr, Option<String>)> = ips.iter().map(|&ip| (ip, None)).collect();
    let deadline = Instant::now() + Duration::from_millis(cap_ms);
    for _ in 0..ips.len() {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        match rx.recv_timeout(remaining) {
            Ok((idx, host)) => {
                if idx < out.len() {
                    out[idx].1 = host;
                }
            }
            Err(_) => break,
        }
    }
    out
}

#[cfg(not(windows))]
fn resolve_ptrs_parallel(ips: &[Ipv4Addr], _cap_ms: u64) -> Vec<(Ipv4Addr, Option<String>)> {
    ips.iter().map(|&ip| (ip, None)).collect()
}

/// Tier 1 (Strict / Low-Collision) global IX & gaming metro codes: safe for generic exact-label
/// matching AND carrier-scoped matching across all 6 inhabited continents (100+ global metros).
fn metro_by_strict_code(code: &str) -> Option<MetroInfo> {
    match code {
        // --- North America (US) ---
        "lax" | "lsan" | "losangeles" => Some(m("Los Angeles", "California", "United States", 34.052, -118.244)),
        "sjc" | "snjs" | "sanjose" | "santaclara" | "sunnyvale" | "fremont" => {
            Some(m("San Jose", "California", "United States", 37.338, -121.886))
        }
        "sfo" | "snfc" | "sanfrancisco" | "529bryant" | "paloalto" => {
            Some(m("San Francisco", "California", "United States", 37.775, -122.419))
        }
        "sacramento" => Some(m("Sacramento", "California", "United States", 38.582, -121.494)),
        "sttl" | "seattle" => Some(m("Seattle", "Washington", "United States", 47.606, -122.332)),
        "pdx" | "portland" | "boardman" => Some(m("Portland", "Oregon", "United States", 45.515, -122.678)),
        "phx" | "phoenix" => Some(m("Phoenix", "Arizona", "United States", 33.448, -112.074)),
        "denver" => Some(m("Denver", "Colorado", "United States", 39.739, -104.990)),
        "slc" | "saltlakecity" => Some(m("Salt Lake City", "Utah", "United States", 40.761, -111.891)),
        "lasvegas" => Some(m("Las Vegas", "Nevada", "United States", 36.170, -115.140)),
        "dfw" | "dlls" | "dallas" => Some(m("Dallas", "Texas", "United States", 32.777, -96.797)),
        "iah" | "houston" => Some(m("Houston", "Texas", "United States", 29.760, -95.370)),
        "austin" => Some(m("Austin", "Texas", "United States", 30.267, -97.743)),
        "sanantonio" => Some(m("San Antonio", "Texas", "United States", 29.424, -98.494)),
        "chcg" | "chicago" | "elkgrove" => Some(m("Chicago", "Illinois", "United States", 41.878, -87.630)),
        "dtw" | "detroit" => Some(m("Detroit", "Michigan", "United States", 42.331, -83.046)),
        "minneapolis" => Some(m("Minneapolis", "Minnesota", "United States", 44.978, -93.265)),
        "desmoines" => Some(m("Des Moines", "Iowa", "United States", 41.587, -93.625)),
        "kansascity" => Some(m("Kansas City", "Missouri", "United States", 39.100, -94.579)),
        "cmh" | "columbus" => Some(m("Columbus", "Ohio", "United States", 39.961, -82.999)),
        "iad" | "asbn" | "ashburn" | "ashburnva" | "dca" | "wdc" | "washington" | "reston"
        | "leesburg" => Some(m("Ashburn", "Virginia", "United States", 39.044, -77.487)),
        "nyc" | "nyk" | "nycm" | "jfk" | "lga" | "ewr" | "newyork" | "newark" | "secaucus"
        | "unioncity" => Some(m("New York City", "New York", "United States", 40.713, -74.006)),
        "phl" | "philadelphia" => Some(m("Philadelphia", "Pennsylvania", "United States", 39.953, -75.165)),
        "bos" | "boston" => Some(m("Boston", "Massachusetts", "United States", 42.360, -71.059)),
        "atl" | "atln" | "atlanta" => Some(m("Atlanta", "Georgia", "United States", 33.749, -84.388)),
        "charlotte" => Some(m("Charlotte", "North Carolina", "United States", 35.227, -80.843)),
        "rdu" | "raleigh" => Some(m("Raleigh", "North Carolina", "United States", 35.780, -78.638)),
        "mia" | "miam" | "miami" => Some(m("Miami", "Florida", "United States", 25.762, -80.192)),
        "tpa" | "tampa" => Some(m("Tampa", "Florida", "United States", 27.951, -82.457)),
        "jax" | "jacksonville" => Some(m("Jacksonville", "Florida", "United States", 30.332, -81.656)),

        // --- North America (Canada & Mexico) ---
        "yyz" | "toronto" => Some(m("Toronto", "Ontario", "Canada", 43.653, -79.383)),
        "yvr" | "vancouver" => Some(m("Vancouver", "British Columbia", "Canada", 49.283, -123.121)),
        "yul" | "montreal" => Some(m("Montreal", "Quebec", "Canada", 45.502, -73.567)),
        "quebeccity" => Some(m("Quebec City", "Quebec", "Canada", 46.814, -71.208)),
        "yyc" | "calgary" => Some(m("Calgary", "Alberta", "Canada", 51.045, -114.072)),
        "mex" | "mexicocity" => Some(m("Mexico City", "CDMX", "Mexico", 19.433, -99.133)),
        "qro" | "queretaro" => Some(m("Queretaro", "Queretaro", "Mexico", 20.589, -100.390)),
        "mty" | "monterrey" => Some(m("Monterrey", "Nuevo Leon", "Mexico", 25.687, -100.316)),

        // --- South America ---
        "gru" | "splo" | "saopaulo" | "barueri" | "osasco" => {
            Some(m("Sao Paulo", "Sao Paulo", "Brazil", -23.551, -46.633))
        }
        "riodejaneiro" => Some(m("Rio de Janeiro", "Rio de Janeiro", "Brazil", -22.907, -43.173)),
        "fortaleza" => Some(m("Fortaleza", "Ceara", "Brazil", -3.732, -38.527)),
        "scl" | "santiago" => Some(m("Santiago", "Santiago Metropolitan", "Chile", -33.449, -70.669)),
        "eze" | "buenosaires" => Some(m("Buenos Aires", "Buenos Aires", "Argentina", -34.604, -58.382)),
        "bogota" => Some(m("Bogota", "Bogota", "Colombia", 4.711, -74.072)),
        "lima" => Some(m("Lima", "Lima", "Peru", -12.046, -77.043)),

        // --- Europe ---
        "lhr" | "ldn" | "lond" | "london" | "slough" | "londra" => {
            Some(m("London", "England", "United Kingdom", 51.507, -0.128))
        }
        "manchester" => Some(m("Manchester", "England", "United Kingdom", 53.481, -2.243)),
        "edinburgh" => Some(m("Edinburgh", "Scotland", "United Kingdom", 55.953, -3.188)),
        "cardiff" => Some(m("Cardiff", "Wales", "United Kingdom", 51.482, -3.179)),
        "dublin" => Some(m("Dublin", "Leinster", "Ireland", 53.350, -6.260)),
        "ffm" | "frnk" | "frankfurt" | "franco" => {
            Some(m("Frankfurt am Main", "Hesse", "Germany", 50.111, 8.682))
        }
        "berlin" => Some(m("Berlin", "Berlin", "Germany", 52.520, 13.405)),
        "munich" | "muenchen" => Some(m("Munich", "Bavaria", "Germany", 48.135, 11.582)),
        "hamburg" => Some(m("Hamburg", "Hamburg", "Germany", 53.551, 9.994)),
        "dus" | "dusseldorf" | "duesseldorf" => Some(m("Dusseldorf", "North Rhine-Westphalia", "Germany", 51.228, 6.773)),
        "stuttgart" => Some(m("Stuttgart", "Baden-Wuerttemberg", "Germany", 48.776, 9.183)),
        "nuremberg" | "nuernberg" => Some(m("Nuremberg", "Bavaria", "Germany", 49.452, 11.077)),
        "falkenstein" => Some(m("Falkenstein", "Saxony", "Germany", 50.478, 12.371)),
        "ams" | "adm" | "amst" | "amsterdam" => {
            Some(m("Amsterdam", "North Holland", "Netherlands", 52.368, 4.904))
        }
        "cdg" | "prs" | "pars" | "paris" | "saintdenis" | "pastourelle" => {
            Some(m("Paris", "Ile-de-France", "France", 48.857, 2.352))
        }
        "marseille" | "marsig" => Some(m("Marseille", "Provence-Alpes-Cote d'Azur", "France", 43.297, 5.370)),
        "bordeaux" => Some(m("Bordeaux", "Nouvelle-Aquitaine", "France", 44.838, -0.579)),
        "gravelines" => Some(m("Gravelines", "Hauts-de-France", "France", 50.987, 2.128)),
        "roubaix" => Some(m("Roubaix", "Hauts-de-France", "France", 50.694, 3.175)),
        "strasbourg" => Some(m("Strasbourg", "Grand Est", "France", 48.573, 7.752)),
        "bru" | "brussels" => Some(m("Brussels", "Brussels", "Belgium", 50.850, 4.352)),
        "zrh" | "zurich" => Some(m("Zurich", "Zurich", "Switzerland", 47.377, 8.542)),
        "geneva" => Some(m("Geneva", "Geneva", "Switzerland", 46.204, 6.143)),
        "vienna" => Some(m("Vienna", "Vienna", "Austria", 48.208, 16.374)),
        "milano" | "milan" => Some(m("Milan", "Lombardy", "Italy", 45.464, 9.190)),
        "rome" | "roma" => Some(m("Rome", "Lazio", "Italy", 41.903, 12.496)),
        "palermo" => Some(m("Palermo", "Sicily", "Italy", 38.116, 13.361)),
        "madrid" => Some(m("Madrid", "Madrid", "Spain", 40.417, -3.704)),
        "bcn" | "barcelona" => Some(m("Barcelona", "Catalonia", "Spain", 41.387, 2.169)),
        "seville" => Some(m("Seville", "Andalusia", "Spain", 37.389, -5.984)),
        "zaragoza" => Some(m("Zaragoza", "Aragon", "Spain", 41.649, -0.889)),
        "lis" | "lisbon" => Some(m("Lisbon", "Lisbon", "Portugal", 38.722, -9.139)),
        "waw" | "warsaw" => Some(m("Warsaw", "Masovian", "Poland", 52.230, 21.012)),
        "arn" | "stockholm" => Some(m("Stockholm", "Stockholm", "Sweden", 59.329, 18.069)),
        "gothenburg" => Some(m("Gothenburg", "Vastra Gotaland", "Sweden", 57.709, 11.975)),
        "osl" | "oslo" => Some(m("Oslo", "Oslo", "Norway", 59.914, 10.752)),
        "cph" | "copenhagen" => Some(m("Copenhagen", "Capital Region", "Denmark", 55.676, 12.568)),
        "helsinki" => Some(m("Helsinki", "Uusimaa", "Finland", 60.170, 24.938)),
        "prague" => Some(m("Prague", "Prague", "Czech Republic", 50.076, 14.438)),
        "budapest" => Some(m("Budapest", "Budapest", "Hungary", 47.498, 19.040)),
        "bucharest" => Some(m("Bucharest", "Bucharest", "Romania", 44.427, 26.103)),
        "sofia" => Some(m("Sofia", "Sofia", "Bulgaria", 42.698, 23.322)),
        "athens" => Some(m("Athens", "Attica", "Greece", 37.984, 23.728)),
        "istanbul" => Some(m("Istanbul", "Istanbul", "Turkey", 41.008, 28.978)),

        // --- Middle East & Africa ---
        "dxb" | "dubai" => Some(m("Dubai", "Dubai", "United Arab Emirates", 25.205, 55.271)),
        "abudhabi" => Some(m("Abu Dhabi", "Abu Dhabi", "United Arab Emirates", 24.454, 54.377)),
        "ruh" | "riyadh" => Some(m("Riyadh", "Riyadh", "Saudi Arabia", 24.714, 46.675)),
        "jed" | "jeddah" => Some(m("Jeddah", "Makkah", "Saudi Arabia", 21.486, 39.193)),
        "doha" => Some(m("Doha", "Doha", "Qatar", 25.285, 51.531)),
        "bahrain" | "manama" => Some(m("Manama", "Capital", "Bahrain", 26.224, 50.588)),
        "muscat" => Some(m("Muscat", "Muscat", "Oman", 23.588, 58.383)),
        "telaviv" => Some(m("Tel Aviv", "Tel Aviv", "Israel", 32.085, 34.782)),
        "jerusalem" => Some(m("Jerusalem", "Jerusalem", "Israel", 31.768, 35.214)),
        "jnb" | "johannesburg" => Some(m("Johannesburg", "Gauteng", "South Africa", -26.204, 28.047)),
        "cpt" | "capetown" => Some(m("Cape Town", "Western Cape", "South Africa", -33.925, 18.424)),
        "lagos" => Some(m("Lagos", "Lagos", "Nigeria", 6.524, 3.379)),
        "abidjan" => Some(m("Abidjan", "Abidjan", "Ivory Coast", 5.360, -4.008)),
        "accra" => Some(m("Accra", "Greater Accra", "Ghana", 5.604, -0.187)),
        "nbo" | "nairobi" => Some(m("Nairobi", "Nairobi", "Kenya", -1.292, 36.822)),
        "cai" | "cairo" => Some(m("Cairo", "Cairo", "Egypt", 30.044, 31.236)),

        // --- Asia-Pacific & Oceania ---
        "mnl" | "manila" | "makati" => Some(m("Manila", "National Capital Region", "Philippines", 14.599, 120.984)),
        "sgp" | "sngp" | "singapore" => Some(m("Singapore", "Singapore", "Singapore", 1.352, 103.820)),
        "nrt" | "hnd" | "tyo" | "toky" | "tokyo" => Some(m("Tokyo", "Tokyo", "Japan", 35.676, 139.650)),
        "kix" | "osaka" => Some(m("Osaka", "Osaka", "Japan", 34.694, 135.502)),
        "hkg" | "hkong" | "hongkong" => Some(m("Hong Kong", "Hong Kong", "Hong Kong", 22.319, 114.169)),
        "tpe" | "taipei" => Some(m("Taipei", "Taipei", "Taiwan", 25.033, 121.565)),
        "icn" | "seoul" => Some(m("Seoul", "Seoul", "South Korea", 37.567, 126.978)),
        "busan" => Some(m("Busan", "Busan", "South Korea", 35.180, 129.076)),
        "beijing" => Some(m("Beijing", "Beijing", "China", 39.904, 116.407)),
        "yinchuan" | "ningxia" => Some(m("Yinchuan", "Ningxia", "China", 38.487, 106.231)),
        "cgk" | "jakarta" => Some(m("Jakarta", "Jakarta", "Indonesia", -6.209, 106.846)),
        "bkk" | "bangkok" => Some(m("Bangkok", "Bangkok", "Thailand", 13.756, 100.502)),
        "kul" | "kualalumpur" => Some(m("Kuala Lumpur", "Kuala Lumpur", "Malaysia", 3.139, 101.687)),
        "sgn" | "hochiminh" => Some(m("Ho Chi Minh City", "Ho Chi Minh", "Vietnam", 10.823, 106.630)),
        "hanoi" => Some(m("Hanoi", "Hanoi", "Vietnam", 21.029, 105.854)),
        "mumb" | "mumbai" => Some(m("Mumbai", "Maharashtra", "India", 19.076, 72.878)),
        "pune" => Some(m("Pune", "Maharashtra", "India", 18.520, 73.857)),
        "maa" | "chennai" => Some(m("Chennai", "Tamil Nadu", "India", 13.083, 80.271)),
        "hyd" | "hyderabad" => Some(m("Hyderabad", "Telangana", "India", 17.385, 78.487)),
        "blr" | "bengaluru" | "bangalore" => Some(m("Bengaluru", "Karnataka", "India", 12.972, 77.595)),
        "newdelhi" | "delhi" => Some(m("New Delhi", "Delhi", "India", 28.614, 77.209)),
        "syd" | "sydn" | "sydney" => Some(m("Sydney", "New South Wales", "Australia", -33.869, 151.209)),
        "mel" | "melbourne" => Some(m("Melbourne", "Victoria", "Australia", -37.814, 144.963)),
        "bne" | "brisbane" => Some(m("Brisbane", "Queensland", "Australia", -27.470, 153.025)),
        "perth" => Some(m("Perth", "Western Australia", "Australia", -31.951, 115.861)),
        "akl" | "auckland" => Some(m("Auckland", "Auckland", "New Zealand", -36.848, 174.763)),
        _ => None,
    }
}

/// Tier 2 (Carrier-Scoped / Digit-Anchored) codes: includes ambiguous 3-letter IATA / carrier
/// codes that collide with English or networking words (`man`, `los`, `sea`, `aus`, `for`, `per`,
/// `par`, `sin`, `mad`, `den`, `mil`, `fra`, `ord`, `dub`, `bom`, `del`, `ber`, `ham`, `lim`,
/// `rio`, `bog`, `bud`, `vie`, `sof`, `prg`, `ath`, `ist`, `bah`, `doh`, `tlv`, `han`, `las`,
/// `hel`, `sat`, `clt`, `msp`, `mci`, `smf`, `edi`, `mrs`, `muc`, `otp`, `sto`, `got`, `lon`,
/// `chi`, `dal`, `ash`, `hou`, `sel`, `tok`, `osa`, `sao`, `fmt`, `pao`, `sjo`, `war`).
/// ONLY invoked inside structured carrier-scoped parsers or digit-anchored site labels (`sin02`, `fra1`)!
fn metro_by_full_or_carrier_token(code: &str) -> Option<MetroInfo> {
    if let Some(info) = metro_by_strict_code(code) {
        return Some(info);
    }
    match code {
        "la" => Some(m("Los Angeles", "California", "United States", 34.052, -118.244)),
        "fmt" | "pao" | "sjo" | "sv" => Some(m("San Jose", "California", "United States", 37.338, -121.886)),
        "sf" => Some(m("San Francisco", "California", "United States", 37.775, -122.419)),
        "smf" => Some(m("Sacramento", "California", "United States", 38.582, -121.494)),
        "sea" => Some(m("Seattle", "Washington", "United States", 47.606, -122.332)),
        "den" => Some(m("Denver", "Colorado", "United States", 39.739, -104.990)),
        "las" => Some(m("Las Vegas", "Nevada", "United States", 36.170, -115.140)),
        "dal" => Some(m("Dallas", "Texas", "United States", 32.777, -96.797)),
        "hou" => Some(m("Houston", "Texas", "United States", 29.760, -95.370)),
        "aus" => Some(m("Austin", "Texas", "United States", 30.267, -97.743)),
        "sat" => Some(m("San Antonio", "Texas", "United States", 29.424, -98.494)),
        "ord" | "chi" => Some(m("Chicago", "Illinois", "United States", 41.878, -87.630)),
        "msp" => Some(m("Minneapolis", "Minnesota", "United States", 44.978, -93.265)),
        "mci" => Some(m("Kansas City", "Missouri", "United States", 39.100, -94.579)),
        "ash" | "was" => Some(m("Ashburn", "Virginia", "United States", 39.044, -77.487)),
        "clt" => Some(m("Charlotte", "North Carolina", "United States", 35.227, -80.843)),
        "mtl" => Some(m("Montreal", "Quebec", "Canada", 45.502, -73.567)),
        "sao" => Some(m("Sao Paulo", "Sao Paulo", "Brazil", -23.551, -46.633)),
        "rio" => Some(m("Rio de Janeiro", "Rio de Janeiro", "Brazil", -22.907, -43.173)),
        "for" => Some(m("Fortaleza", "Ceara", "Brazil", -3.732, -38.527)),
        "bog" => Some(m("Bogota", "Bogota", "Colombia", 4.711, -74.072)),
        "lim" => Some(m("Lima", "Lima", "Peru", -12.046, -77.043)),
        "lon" => Some(m("London", "England", "United Kingdom", 51.507, -0.128)),
        "man" => Some(m("Manchester", "England", "United Kingdom", 53.481, -2.243)),
        "edi" => Some(m("Edinburgh", "Scotland", "United Kingdom", 55.953, -3.188)),
        "dub" => Some(m("Dublin", "Leinster", "Ireland", 53.350, -6.260)),
        "fra" => Some(m("Frankfurt am Main", "Hesse", "Germany", 50.111, 8.682)),
        "ber" => Some(m("Berlin", "Berlin", "Germany", 52.520, 13.405)),
        "muc" => Some(m("Munich", "Bavaria", "Germany", 48.135, 11.582)),
        "ham" => Some(m("Hamburg", "Hamburg", "Germany", 53.551, 9.994)),
        "par" => Some(m("Paris", "Ile-de-France", "France", 48.857, 2.352)),
        "mrs" => Some(m("Marseille", "Provence-Alpes-Cote d'Azur", "France", 43.297, 5.370)),
        "vie" => Some(m("Vienna", "Vienna", "Austria", 48.208, 16.374)),
        "mil" | "mxp" => Some(m("Milan", "Lombardy", "Italy", 45.464, 9.190)),
        "mad" => Some(m("Madrid", "Madrid", "Spain", 40.417, -3.704)),
        "war" => Some(m("Warsaw", "Masovian", "Poland", 52.230, 21.012)),
        "sto" => Some(m("Stockholm", "Stockholm", "Sweden", 59.329, 18.069)),
        "got" => Some(m("Gothenburg", "Vastra Gotaland", "Sweden", 57.709, 11.975)),
        "hel" => Some(m("Helsinki", "Uusimaa", "Finland", 60.170, 24.938)),
        "prg" => Some(m("Prague", "Prague", "Czech Republic", 50.076, 14.438)),
        "bud" => Some(m("Budapest", "Budapest", "Hungary", 47.498, 19.040)),
        "otp" => Some(m("Bucharest", "Bucharest", "Romania", 44.427, 26.103)),
        "sof" => Some(m("Sofia", "Sofia", "Bulgaria", 42.698, 23.322)),
        "ath" => Some(m("Athens", "Attica", "Greece", 37.984, 23.728)),
        "ist" => Some(m("Istanbul", "Istanbul", "Turkey", 41.008, 28.978)),
        "doh" => Some(m("Doha", "Doha", "Qatar", 25.285, 51.531)),
        "bah" => Some(m("Manama", "Capital", "Bahrain", 26.224, 50.588)),
        "tlv" => Some(m("Tel Aviv", "Tel Aviv", "Israel", 32.085, 34.782)),
        "los" => Some(m("Lagos", "Lagos", "Nigeria", 6.524, 3.379)),
        "sin" | "sng" => Some(m("Singapore", "Singapore", "Singapore", 1.352, 103.820)),
        "tok" => Some(m("Tokyo", "Tokyo", "Japan", 35.676, 139.650)),
        "osa" => Some(m("Osaka", "Osaka", "Japan", 34.694, 135.502)),
        "sel" => Some(m("Seoul", "Seoul", "South Korea", 37.567, 126.978)),
        "jkt" => Some(m("Jakarta", "Jakarta", "Indonesia", -6.209, 106.846)),
        "han" => Some(m("Hanoi", "Hanoi", "Vietnam", 21.029, 105.854)),
        "bom" => Some(m("Mumbai", "Maharashtra", "India", 19.076, 72.878)),
        "del" => Some(m("New Delhi", "Delhi", "India", 28.614, 77.209)),
        "per" => Some(m("Perth", "Western Australia", "Australia", -31.951, 115.861)),
        _ => None,
    }
}

/// Verified global Equinix IBX 2-letter metro codes (verified directly against `equinix.com` with
/// zero collisions: `ad`=Abu Dhabi, `ab`=Abidjan, `mc`=Muscat, `mu`=Munich, `st`=Santiago,
/// `sa`=Seville, `cn`=Chennai, `ch`=Chicago, `bx`=Bordeaux, `va`=Vancouver).
fn equinix_ibx_metro(prefix: &str) -> Option<MetroInfo> {
    match prefix {
        // North America
        "sv" => Some(m("San Jose", "California", "United States", 37.338, -121.886)),
        "la" => Some(m("Los Angeles", "California", "United States", 34.052, -118.244)),
        "dc" => Some(m("Ashburn", "Virginia", "United States", 39.044, -77.487)),
        "ny" => Some(m("New York City", "New York", "United States", 40.713, -74.006)),
        "da" => Some(m("Dallas", "Texas", "United States", 32.777, -96.797)),
        "ch" => Some(m("Chicago", "Illinois", "United States", 41.878, -87.630)),
        "at" => Some(m("Atlanta", "Georgia", "United States", 33.749, -84.388)),
        "mi" => Some(m("Miami", "Florida", "United States", 25.762, -80.192)),
        "se" => Some(m("Seattle", "Washington", "United States", 47.606, -122.332)),
        "de" => Some(m("Denver", "Colorado", "United States", 39.739, -104.990)),
        "bo" => Some(m("Boston", "Massachusetts", "United States", 42.360, -71.059)),
        "ph" => Some(m("Philadelphia", "Pennsylvania", "United States", 39.953, -75.165)),
        "ho" => Some(m("Houston", "Texas", "United States", 29.760, -95.370)),
        "tr" => Some(m("Toronto", "Ontario", "Canada", 43.653, -79.383)),
        "mt" => Some(m("Montreal", "Quebec", "Canada", 45.502, -73.567)),
        "va" => Some(m("Vancouver", "British Columbia", "Canada", 49.283, -123.121)),
        "cl" => Some(m("Calgary", "Alberta", "Canada", 51.045, -114.072)),
        // LATAM
        "mx" => Some(m("Mexico City", "CDMX", "Mexico", 19.433, -99.133)),
        "mo" => Some(m("Monterrey", "Nuevo Leon", "Mexico", 25.687, -100.316)),
        "bg" => Some(m("Bogota", "Bogota", "Colombia", 4.711, -74.072)),
        "sp" => Some(m("Sao Paulo", "Sao Paulo", "Brazil", -23.551, -46.633)),
        "rj" => Some(m("Rio de Janeiro", "Rio de Janeiro", "Brazil", -22.907, -43.173)),
        "st" => Some(m("Santiago", "Santiago Metropolitan", "Chile", -33.449, -70.669)),
        "lm" => Some(m("Lima", "Lima", "Peru", -12.046, -77.043)),
        // Europe
        "fr" => Some(m("Frankfurt am Main", "Hesse", "Germany", 50.111, 8.682)),
        "du" => Some(m("Dusseldorf", "North Rhine-Westphalia", "Germany", 51.228, 6.773)),
        "mu" => Some(m("Munich", "Bavaria", "Germany", 48.135, 11.582)),
        "hh" => Some(m("Hamburg", "Hamburg", "Germany", 53.551, 9.994)),
        "ld" => Some(m("London", "England", "United Kingdom", 51.507, -0.128)),
        "ma" => Some(m("Manchester", "England", "United Kingdom", 53.481, -2.243)),
        "am" => Some(m("Amsterdam", "North Holland", "Netherlands", 52.368, 4.904)),
        "pa" => Some(m("Paris", "Ile-de-France", "France", 48.857, 2.352)),
        "bx" => Some(m("Bordeaux", "Nouvelle-Aquitaine", "France", 44.838, -0.579)),
        "wa" => Some(m("Warsaw", "Masovian", "Poland", 52.230, 21.012)),
        "sk" => Some(m("Stockholm", "Stockholm", "Sweden", 59.329, 18.069)),
        "he" => Some(m("Helsinki", "Uusimaa", "Finland", 60.170, 24.938)),
        "db" => Some(m("Dublin", "Leinster", "Ireland", 53.350, -6.260)),
        "md" => Some(m("Madrid", "Madrid", "Spain", 40.417, -3.704)),
        "ba" => Some(m("Barcelona", "Catalonia", "Spain", 41.387, 2.169)),
        "sa" => Some(m("Seville", "Andalusia", "Spain", 37.389, -5.984)),
        "ls" => Some(m("Lisbon", "Lisbon", "Portugal", 38.722, -9.139)),
        "ml" => Some(m("Milan", "Lombardy", "Italy", 45.464, 9.190)),
        "zh" => Some(m("Zurich", "Zurich", "Switzerland", 47.377, 8.542)),
        "gv" => Some(m("Geneva", "Geneva", "Switzerland", 46.204, 6.143)),
        "so" => Some(m("Sofia", "Sofia", "Bulgaria", 42.698, 23.322)),
        "il" => Some(m("Istanbul", "Istanbul", "Turkey", 41.008, 28.978)),
        // Middle East & Africa
        "dx" => Some(m("Dubai", "Dubai", "United Arab Emirates", 25.205, 55.271)),
        "ad" => Some(m("Abu Dhabi", "Abu Dhabi", "United Arab Emirates", 24.454, 54.377)),
        "mc" => Some(m("Muscat", "Muscat", "Oman", 23.588, 58.383)),
        "jn" => Some(m("Johannesburg", "Gauteng", "South Africa", -26.204, 28.047)),
        "lg" => Some(m("Lagos", "Lagos", "Nigeria", 6.524, 3.379)),
        "ab" => Some(m("Abidjan", "Abidjan", "Ivory Coast", 5.360, -4.008)),
        "ac" => Some(m("Accra", "Greater Accra", "Ghana", 5.604, -0.187)),
        // APAC & Oceania
        "ty" => Some(m("Tokyo", "Tokyo", "Japan", 35.676, 139.650)),
        "os" => Some(m("Osaka", "Osaka", "Japan", 34.694, 135.502)),
        "sg" => Some(m("Singapore", "Singapore", "Singapore", 1.352, 103.820)),
        "sy" => Some(m("Sydney", "New South Wales", "Australia", -33.869, 151.209)),
        "me" => Some(m("Melbourne", "Victoria", "Australia", -37.814, 144.963)),
        "pe" => Some(m("Perth", "Western Australia", "Australia", -31.951, 115.861)),
        "br" => Some(m("Brisbane", "Queensland", "Australia", -27.470, 153.025)),
        "hk" => Some(m("Hong Kong", "Hong Kong", "Hong Kong", 22.319, 114.169)),
        "sl" => Some(m("Seoul", "Seoul", "South Korea", 37.567, 126.978)),
        "mb" => Some(m("Mumbai", "Maharashtra", "India", 19.076, 72.878)),
        "cn" => Some(m("Chennai", "Tamil Nadu", "India", 13.083, 80.271)),
        "jk" => Some(m("Jakarta", "Jakarta", "Indonesia", -6.209, 106.846)),
        "kl" => Some(m("Kuala Lumpur", "Kuala Lumpur", "Malaysia", 3.139, 101.687)),
        "mn" => Some(m("Manila", "National Capital Region", "Philippines", 14.599, 120.984)),
        "bk" => Some(m("Bangkok", "Bangkok", "Thailand", 13.756, 100.502)),
        _ => None,
    }
}

fn is_residential_or_noise_ptr(host: &str) -> bool {
    host.starts_with("unknown.")
        || host.ends_with(".pccwglobal.net")
        || host.ends_with(".dip0.t-ipconnect.de")
        || host.contains("cpe-")
        || host.contains("dhcp-")
        || host.contains("dyn-")
        || host.contains("pool-")
        || host.contains("broadband")
        || host.contains(".res.")
        || host.contains("client.")
        || host.contains("tor-exit")
}

fn is_networking_denylist_token(tok: &str) -> bool {
    matches!(
        tok,
        "gig" | "eth" | "cpe" | "wan" | "lan" | "can" | "bar" | "man" | "pos" | "atm" | "ten"
            | "lag" | "agg" | "bdr" | "pop" | "isp" | "vpn" | "nat" | "cdn" | "dns" | "ixp"
            | "oob" | "net" | "com" | "org" | "edu" | "gov" | "int" | "core" | "edge" | "peer"
            | "link" | "cr" | "ar" | "er" | "br" | "pe" | "ce" | "ae" | "be" | "xe" | "ge" | "et"
            | "te" | "hu" | "fo" | "lo" | "vl" | "po" | "fa" | "gi" | "ccr" | "ebr" | "cs" | "rur"
            | "arsc" | "ibone" | "atlas" | "bb" | "ip" | "ip4" | "tcore" | "mpr" | "unknown"
            | "tor" | "war" | "van" | "tun" | "acc" | "san" | "doh" | "clt" | "msp" | "mci"
            | "smf" | "for" | "per" | "del" | "sat" | "gw"
    )
}

fn strip_trailing_digits(s: &str) -> &str {
    s.trim_end_matches(|c: char| c.is_ascii_digit())
}

/// Parses a 6-to-8 char CLLI node label such as `nycmny01`, `tokyjp09`, `chcgil09`, `asbnva01`.
fn parse_clli_label(label: &str) -> Option<MetroInfo> {
    let alpha = strip_trailing_digits(label);
    if alpha.len() != 6 || !alpha.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let city4 = &alpha[0..4];
    let suffix2 = &alpha[4..6];
    let valid_suffix = matches!(
        suffix2,
        "ca" | "wa" | "or" | "az" | "co" | "nv" | "tx" | "il" | "oh" | "va" | "dc" | "ny" | "nj"
            | "ga" | "fl" | "ma" | "pa" | "nc" | "mi" | "mn" | "mo" | "ut" | "on" | "bc" | "qc"
            | "ab" | "jp" | "gb" | "uk" | "de" | "nl" | "fr" | "pl" | "se" | "ie" | "sg" | "hk"
            | "au" | "in" | "br" | "ph" | "kr" | "es" | "it" | "ch" | "at" | "be" | "no" | "dk"
            | "fi" | "cz" | "hu" | "ro" | "bg" | "gr" | "tr" | "ae" | "sa" | "za" | "mx" | "cl"
            | "ar" | "pe" | "id" | "th" | "my" | "vn" | "tw" | "nz"
    );
    if !valid_suffix {
        return None;
    }
    metro_by_full_or_carrier_token(city4)
}

fn aws_region_metro(region: &str) -> Option<MetroInfo> {
    match region {
        "us-east-1" | "compute-1" => metro_by_strict_code("ashburn"),
        "us-east-2" | "us-gov-east-1" => metro_by_strict_code("columbus"),
        "us-west-1" => metro_by_strict_code("sanjose"),
        "us-west-2" | "us-gov-west-1" => metro_by_strict_code("portland"),
        "ca-central-1" => metro_by_strict_code("montreal"),
        "ca-west-1" => metro_by_strict_code("calgary"),
        "mx-central-1" => metro_by_strict_code("queretaro"),
        "sa-east-1" => metro_by_strict_code("saopaulo"),
        "eu-central-1" => metro_by_strict_code("frankfurt"),
        "eu-central-2" => metro_by_strict_code("zurich"),
        "eu-west-1" => metro_by_strict_code("dublin"),
        "eu-west-2" => metro_by_strict_code("london"),
        "eu-west-3" => metro_by_strict_code("paris"),
        "eu-north-1" => metro_by_strict_code("stockholm"),
        "eu-south-1" => metro_by_strict_code("milan"),
        "eu-south-2" => metro_by_strict_code("zaragoza"),
        "me-south-1" => metro_by_strict_code("manama"),
        "me-central-1" => metro_by_strict_code("dubai"),
        "il-central-1" => metro_by_strict_code("telaviv"),
        "af-south-1" => metro_by_strict_code("capetown"),
        "ap-northeast-1" => metro_by_strict_code("tokyo"),
        "ap-northeast-2" => metro_by_strict_code("seoul"),
        "ap-northeast-3" => metro_by_strict_code("osaka"),
        "ap-southeast-1" => metro_by_strict_code("singapore"),
        "ap-southeast-2" => metro_by_strict_code("sydney"),
        "ap-southeast-3" => metro_by_strict_code("jakarta"),
        "ap-southeast-4" => metro_by_strict_code("melbourne"),
        "ap-southeast-5" => metro_by_strict_code("kualalumpur"),
        "ap-southeast-6" => metro_by_strict_code("auckland"),
        "ap-southeast-7" => metro_by_strict_code("bangkok"),
        "ap-south-1" => metro_by_strict_code("mumbai"),
        "ap-south-2" => metro_by_strict_code("hyderabad"),
        "ap-east-1" => metro_by_strict_code("hongkong"),
        "ap-east-2" => metro_by_strict_code("taipei"),
        "cn-north-1" => metro_by_strict_code("beijing"),
        "cn-northwest-1" => metro_by_strict_code("yinchuan"),
        _ => None,
    }
}

fn azure_region_metro(region: &str) -> Option<MetroInfo> {
    match region {
        "eastus" | "eastus2" | "usgovvirginia" => metro_by_strict_code("ashburn"),
        "westus" => metro_by_strict_code("sanjose"),
        "westus2" => metro_by_strict_code("seattle"),
        "westus3" => metro_by_strict_code("phoenix"),
        "centralus" => metro_by_strict_code("desmoines"),
        "northcentralus" => metro_by_strict_code("chicago"),
        "southcentralus" => metro_by_strict_code("sanantonio"),
        "westcentralus" => metro_by_strict_code("denver"),
        "canadacentral" => metro_by_strict_code("toronto"),
        "canadaeast" => metro_by_strict_code("quebeccity"),
        "mexicocentral" => metro_by_strict_code("queretaro"),
        "brazilsouth" => metro_by_strict_code("saopaulo"),
        "brazilsoutheast" => metro_by_strict_code("riodejaneiro"),
        "chilecentral" => metro_by_strict_code("santiago"),
        "uksouth" => metro_by_strict_code("london"),
        "ukwest" => metro_by_strict_code("cardiff"),
        "northeurope" => metro_by_strict_code("dublin"),
        "westeurope" => metro_by_strict_code("amsterdam"),
        "francecentral" => metro_by_strict_code("paris"),
        "francesouth" => metro_by_strict_code("marseille"),
        "germanywestcentral" => metro_by_strict_code("frankfurt"),
        "germanynorth" => metro_by_strict_code("berlin"),
        "switzerlandnorth" => metro_by_strict_code("zurich"),
        "switzerlandwest" => metro_by_strict_code("geneva"),
        "swedencentral" => metro_by_strict_code("stockholm"),
        "italynorth" => metro_by_strict_code("milan"),
        "spaincentral" => metro_by_strict_code("madrid"),
        "polandcentral" => metro_by_strict_code("warsaw"),
        "norwayeast" | "norwaywest" => metro_by_strict_code("oslo"),
        "austriaeast" => metro_by_strict_code("vienna"),
        "israelcentral" => metro_by_strict_code("telaviv"),
        "qatarcentral" => metro_by_strict_code("doha"),
        "uaenorth" => metro_by_strict_code("dubai"),
        "uaecentral" => metro_by_strict_code("abudhabi"),
        "southafricanorth" => metro_by_strict_code("johannesburg"),
        "southafricawest" => metro_by_strict_code("capetown"),
        "japaneast" => metro_by_strict_code("tokyo"),
        "japanwest" => metro_by_strict_code("osaka"),
        "koreacentral" => metro_by_strict_code("seoul"),
        "koreasouth" => metro_by_strict_code("busan"),
        "southeastasia" => metro_by_strict_code("singapore"),
        "eastasia" => metro_by_strict_code("hongkong"),
        "australiaeast" | "australiacentral" | "australiacentral2" => {
            metro_by_strict_code("sydney")
        }
        "australiasoutheast" => metro_by_strict_code("melbourne"),
        "newzealandnorth" => metro_by_strict_code("auckland"),
        "centralindia" => metro_by_strict_code("pune"),
        "westindia" => metro_by_strict_code("mumbai"),
        "southindia" => metro_by_strict_code("chennai"),
        "indonesiacentral" => metro_by_strict_code("jakarta"),
        "malaysiawest" => metro_by_strict_code("kualalumpur"),
        "taiwannorth" => metro_by_strict_code("taipei"),
        _ => None,
    }
}

fn oracle_region_metro(region: &str) -> Option<MetroInfo> {
    match region {
        "us-ashburn-1" => metro_by_strict_code("ashburn"),
        "us-phoenix-1" => metro_by_strict_code("phoenix"),
        "us-sanjose-1" => metro_by_strict_code("sanjose"),
        "us-chicago-1" => metro_by_strict_code("chicago"),
        "ca-toronto-1" => metro_by_strict_code("toronto"),
        "ca-montreal-1" => metro_by_strict_code("montreal"),
        "mx-queretaro-1" => metro_by_strict_code("queretaro"),
        "mx-monterrey-1" => metro_by_strict_code("monterrey"),
        "sa-saopaulo-1" | "sa-vinhedo-1" => metro_by_strict_code("saopaulo"),
        "sa-santiago-1" => metro_by_strict_code("santiago"),
        "sa-bogota-1" => metro_by_strict_code("bogota"),
        "eu-frankfurt-1" => metro_by_strict_code("frankfurt"),
        "uk-london-1" => metro_by_strict_code("london"),
        "uk-cardiff-1" => metro_by_strict_code("cardiff"),
        "eu-amsterdam-1" => metro_by_strict_code("amsterdam"),
        "eu-zurich-1" => metro_by_strict_code("zurich"),
        "eu-paris-1" => metro_by_strict_code("paris"),
        "eu-marseille-1" => metro_by_strict_code("marseille"),
        "eu-milan-1" => metro_by_strict_code("milan"),
        "eu-madrid-1" => metro_by_strict_code("madrid"),
        "eu-stockholm-1" => metro_by_strict_code("stockholm"),
        "me-jeddah-1" => metro_by_strict_code("jeddah"),
        "me-riyadh-1" => metro_by_strict_code("riyadh"),
        "me-dubai-1" => metro_by_strict_code("dubai"),
        "me-abudhabi-1" => metro_by_strict_code("abudhabi"),
        "il-jerusalem-1" => metro_by_strict_code("jerusalem"),
        "af-johannesburg-1" => metro_by_strict_code("johannesburg"),
        "ap-tokyo-1" => metro_by_strict_code("tokyo"),
        "ap-osaka-1" => metro_by_strict_code("osaka"),
        "ap-seoul-1" | "ap-chuncheon-1" => metro_by_strict_code("seoul"),
        "ap-singapore-1" | "ap-singapore-2" => metro_by_strict_code("singapore"),
        "ap-sydney-1" => metro_by_strict_code("sydney"),
        "ap-melbourne-1" => metro_by_strict_code("melbourne"),
        "ap-mumbai-1" => metro_by_strict_code("mumbai"),
        "ap-hyderabad-1" => metro_by_strict_code("hyderabad"),
        _ => None,
    }
}

fn hetzner_site_metro(code: &str) -> Option<MetroInfo> {
    match code {
        "fsn" => metro_by_strict_code("falkenstein"),
        "nbg" => metro_by_strict_code("nuremberg"),
        "hel" => metro_by_strict_code("helsinki"),
        "ash" => metro_by_strict_code("ashburn"),
        "hil" => metro_by_strict_code("portland"),
        "sin" => metro_by_strict_code("singapore"),
        "fra" => metro_by_strict_code("frankfurt"),
        _ => None,
    }
}

fn ovh_site_metro(code: &str) -> Option<MetroInfo> {
    match code {
        "gra" => metro_by_strict_code("gravelines"),
        "rbx" => metro_by_strict_code("roubaix"),
        "sbg" => metro_by_strict_code("strasbourg"),
        "fra" | "lim" => metro_by_strict_code("frankfurt"),
        "lon" | "eri" => metro_by_strict_code("london"),
        "waw" => metro_by_strict_code("warsaw"),
        "bhs" => metro_by_strict_code("montreal"),
        "vin" => metro_by_strict_code("ashburn"),
        "hil" => metro_by_strict_code("portland"),
        "sgp" => metro_by_strict_code("singapore"),
        "syd" => metro_by_strict_code("sydney"),
        "par" => metro_by_strict_code("paris"),
        _ => None,
    }
}

fn linode_region_metro(code: &str) -> Option<MetroInfo> {
    match code {
        "us-east" => metro_by_strict_code("newyork"),
        "us-west" => metro_by_strict_code("sanjose"),
        "us-central" => metro_by_strict_code("dallas"),
        "us-southeast" => metro_by_strict_code("atlanta"),
        "us-ord" => metro_by_strict_code("chicago"),
        "us-iad" => metro_by_strict_code("ashburn"),
        "us-lax" => metro_by_strict_code("losangeles"),
        "us-mia" => metro_by_strict_code("miami"),
        "us-sea" => metro_by_strict_code("seattle"),
        "ca-central" => metro_by_strict_code("toronto"),
        "br-gru" => metro_by_strict_code("saopaulo"),
        "eu-west" | "gb-lon" => metro_by_strict_code("london"),
        "eu-central" | "de-fra" => metro_by_strict_code("frankfurt"),
        "fr-par" => metro_by_strict_code("paris"),
        "nl-ams" => metro_by_strict_code("amsterdam"),
        "se-sto" => metro_by_strict_code("stockholm"),
        "es-mad" => metro_by_strict_code("madrid"),
        "it-mil" => metro_by_strict_code("milan"),
        "ap-south" | "sg-sin" => metro_by_strict_code("singapore"),
        "ap-northeast" | "jp-tyo" => metro_by_strict_code("tokyo"),
        "jp-osa" => metro_by_strict_code("osaka"),
        "ap-west" | "in-bom" => metro_by_strict_code("mumbai"),
        "in-maa" => metro_by_strict_code("chennai"),
        "ap-southeast" => metro_by_strict_code("sydney"),
        "au-mel" => metro_by_strict_code("melbourne"),
        "id-cgk" => metro_by_strict_code("jakarta"),
        _ => None,
    }
}

fn vultr_label_metro(lbl: &str) -> Option<MetroInfo> {
    if lbl.starts_with("nj-us") {
        return metro_by_strict_code("newyork");
    }
    if lbl.starts_with("ga-us") {
        return metro_by_strict_code("atlanta");
    }
    if lbl.starts_with("fl-us") {
        return metro_by_strict_code("miami");
    }
    if lbl.starts_with("il-us") {
        return metro_by_strict_code("chicago");
    }
    if lbl.starts_with("tx-us") {
        return metro_by_strict_code("dallas");
    }
    if lbl.starts_with("wa-us") {
        return metro_by_strict_code("seattle");
    }
    let first = lbl.split('-').next().unwrap_or(lbl);
    let has_hyphen = lbl.contains('-');
    let alpha = strip_trailing_digits(first);
    let has_site_digits = first.len() > alpha.len() && (first.len() - alpha.len()) <= 2;
    if alpha == "osk" {
        return metro_by_strict_code("osaka");
    }
    if alpha == "tor" && (has_site_digits || has_hyphen) {
        return metro_by_strict_code("toronto");
    }
    if alpha.len() < 3
        || !alpha.bytes().all(|b| b.is_ascii_lowercase())
        || is_networking_denylist_token(alpha)
    {
        return None;
    }
    if let Some(info) = metro_by_strict_code(alpha) {
        return Some(info);
    }
    if alpha.len() == 3 && (has_site_digits || has_hyphen) {
        return metro_by_full_or_carrier_token(alpha);
    }
    None
}

fn scaleway_label_metro(lbl: &str) -> Option<MetroInfo> {
    if lbl.starts_with("fr-par") {
        return metro_by_strict_code("paris");
    }
    if lbl.starts_with("nl-ams") {
        return metro_by_strict_code("amsterdam");
    }
    if lbl.starts_with("pl-waw") {
        return metro_by_strict_code("warsaw");
    }
    if lbl.starts_with("it-mil") {
        return metro_by_strict_code("milan");
    }
    for part in lbl.split('-') {
        let alpha = strip_trailing_digits(part);
        let has_digits = part.len() > alpha.len() && (part.len() - alpha.len()) <= 2;
        if has_digits || part == lbl || lbl.contains("-dc") || lbl.contains("-rtr") {
            match alpha {
                "par" => return metro_by_strict_code("paris"),
                "ams" => return metro_by_strict_code("amsterdam"),
                "waw" => return metro_by_strict_code("warsaw"),
                "mil" => return metro_by_strict_code("milan"),
                _ => {}
            }
        }
    }
    None
}

fn digitalocean_slug_metro(tok: &str) -> Option<MetroInfo> {
    let alpha = strip_trailing_digits(tok);
    if tok.len() - alpha.len() != 1 {
        return None;
    }
    match alpha {
        "nyc" => metro_by_strict_code("newyork"),
        "sfo" => metro_by_strict_code("sanfrancisco"),
        "ams" => metro_by_strict_code("amsterdam"),
        "sgp" => metro_by_strict_code("singapore"),
        "lon" => metro_by_strict_code("london"),
        "fra" => metro_by_strict_code("frankfurt"),
        "tor" => metro_by_strict_code("toronto"),
        "blr" => metro_by_strict_code("bengaluru"),
        "syd" => metro_by_strict_code("sydney"),
        "atl" => metro_by_strict_code("atlanta"),
        _ => None,
    }
}

/// Deterministic zero-API cloud & hosting provider PTR hostname -> `(MetroInfo, provider_name)`
/// parser covering Amazon AWS (all 35+ regions + legacy `compute-1`), Microsoft Azure, Oracle
/// Cloud, Hetzner, OVHcloud, Akamai/Linode, Vultr/Choopa, Scaleway, and DigitalOcean.
pub fn parse_cloud_provider_ptr(hostname: &str) -> Option<(MetroInfo, &'static str)> {
    let host = hostname.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || is_residential_or_noise_ptr(&host) {
        return None;
    }

    let labels: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    if labels.len() < 2 {
        return None;
    }

    // Amazon AWS: `*.<region>.compute.amazonaws.com(.cn)`, `*.compute-1.amazonaws.com` (us-east-1)
    if host.ends_with(".amazonaws.com") || host.ends_with(".amazonaws.com.cn") {
        let suffix_len = if host.ends_with(".amazonaws.com.cn") { 3 } else { 2 };
        if labels.len() > suffix_len {
            for &lbl in labels[..labels.len() - suffix_len].iter().rev() {
                if let Some(info) = aws_region_metro(lbl) {
                    return Some((info, "Amazon AWS"));
                }
            }
        }
        return None;
    }

    // Microsoft Azure: `*.<region>.cloudapp.azure.com`
    if host.ends_with(".cloudapp.azure.com") {
        if labels.len() >= 4 {
            if let Some(info) = azure_region_metro(labels[labels.len() - 4]) {
                return Some((info, "Microsoft Azure"));
            }
        }
        return None;
    }

    // Oracle Cloud (OCI): `*.<region>.oraclevcn.com` / `*.oraclecloud.com`
    if host.ends_with(".oraclevcn.com") || host.ends_with(".oraclecloud.com") {
        if labels.len() >= 3 {
            for &lbl in labels[..labels.len() - 2].iter().rev() {
                if let Some(info) = oracle_region_metro(lbl) {
                    return Some((info, "Oracle Cloud"));
                }
            }
        }
        return None;
    }

    // Hetzner: `*.your-server.de` / `*.hetzner.com` / `*.hetzner.de`
    if host.ends_with(".your-server.de")
        || host.ends_with(".hetzner.com")
        || host.ends_with(".hetzner.de")
    {
        if labels.len() >= 3 {
            for &lbl in labels[..labels.len() - 2].iter().rev() {
                for part in lbl.split('-') {
                    let alpha = strip_trailing_digits(part);
                    if let Some(info) = hetzner_site_metro(alpha) {
                        return Some((info, "Hetzner"));
                    }
                }
            }
        }
        return None;
    }

    // OVHcloud: `*.ovh.net` / `*.ovh.ca` / `*.ovh.us` / `*.ip-*.eu`
    let is_ovh_ip_eu = labels.len() >= 3
        && labels[labels.len() - 1] == "eu"
        && labels[labels.len() - 2].starts_with("ip-");
    if host.ends_with(".ovh.net")
        || host.ends_with(".ovh.ca")
        || host.ends_with(".ovh.us")
        || is_ovh_ip_eu
    {
        if labels.len() >= 3 {
            for &lbl in labels[..labels.len() - 2].iter().rev() {
                for part in lbl.split('-') {
                    let alpha = strip_trailing_digits(part);
                    if let Some(info) = ovh_site_metro(alpha) {
                        return Some((info, "OVHcloud"));
                    }
                }
            }
        }
        return None;
    }

    // Akamai / Linode: `*.members.linode.com` / `*.linodeusercontent.com` / `*.linode.com` / `*.akamai.net`
    if host.ends_with(".members.linode.com")
        || host.ends_with(".linodeusercontent.com")
        || host.ends_with(".linode.com")
        || host.ends_with(".akamai.net")
        || host.ends_with(".akamaitechnologies.com")
    {
        let suffix_len = if host.ends_with(".members.linode.com") { 3 } else { 2 };
        if labels.len() > suffix_len {
            for &lbl in labels[..labels.len() - suffix_len].iter().rev() {
                if let Some(info) = linode_region_metro(lbl) {
                    return Some((info, "Akamai / Linode"));
                }
                let stripped_num = lbl.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
                if let Some(info) = linode_region_metro(stripped_num) {
                    return Some((info, "Akamai / Linode"));
                }
                for part in lbl.split('-') {
                    let alpha = strip_trailing_digits(part);
                    let has_site_digits =
                        part.len() > alpha.len() && (part.len() - alpha.len()) <= 2;
                    if alpha.len() < 3
                        || !alpha.bytes().all(|b| b.is_ascii_lowercase())
                        || is_networking_denylist_token(alpha)
                    {
                        continue;
                    }
                    if let Some(info) = metro_by_strict_code(alpha) {
                        return Some((info, "Akamai / Linode"));
                    }
                    if has_site_digits && alpha.len() == 3 {
                        if let Some(info) = metro_by_full_or_carrier_token(alpha) {
                            return Some((info, "Akamai / Linode"));
                        }
                    }
                }
            }
        }
        return None;
    }

    // Vultr / Choopa: `*.vultr.com` / `*.vultrusercontent.com` / `*.choopa.net`
    if host.ends_with(".vultr.com")
        || host.ends_with(".vultrusercontent.com")
        || host.ends_with(".choopa.net")
    {
        if labels.len() >= 3 {
            for &lbl in labels[..labels.len() - 2].iter().rev() {
                if let Some(info) = vultr_label_metro(lbl) {
                    return Some((info, "Vultr"));
                }
            }
        }
        return None;
    }

    // Scaleway: `*.scw.cloud` / `*.scaleway.com` / `*.online.net`
    if host.ends_with(".scw.cloud")
        || host.ends_with(".scaleway.com")
        || host.ends_with(".online.net")
    {
        if labels.len() >= 3 {
            for &lbl in labels[..labels.len() - 2].iter().rev() {
                if let Some(info) = scaleway_label_metro(lbl) {
                    return Some((info, "Scaleway"));
                }
            }
        }
        return None;
    }

    // DigitalOcean: `*.digitalocean.com` / `*.digitaloceanspaces.com`
    if host.ends_with(".digitalocean.com") || host.ends_with(".digitaloceanspaces.com") {
        if labels.len() >= 3 {
            for &lbl in labels[..labels.len() - 2].iter().rev() {
                for part in lbl.split('-') {
                    if let Some(info) = digitalocean_slug_metro(part) {
                        return Some((info, "DigitalOcean"));
                    }
                }
            }
        }
        return None;
    }

    None
}

/// Deterministic zero-API carrier backbone PTR hostname -> `MetroInfo` parser.
/// Applies Cloud Provider PTRs -> 15 Carrier-Scoped Parsers -> CLLI -> Equinix IBX -> Strict
/// Whitelist (with networking denylist and digit-anchored ambiguous IATA protection) for zero
/// false positives worldwide.
pub fn parse_ptr_metro(hostname: &str) -> Option<MetroInfo> {
    let host = hostname.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || is_residential_or_noise_ptr(&host) {
        return None;
    }

    // 0. Cloud & hosting providers with region/datacenter-coded PTR records
    if let Some((info, _provider)) = parse_cloud_provider_ptr(&host) {
        return Some(info);
    }

    let labels: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    if labels.len() < 2 {
        return None;
    }

    // 1. Telstra Global (AS4637): e.g. `i-92.pmvr01.telstraglobal.net`, `i-14208.jtha-core02.telstraglobal.net`
    if host.ends_with(".telstraglobal.net") {
        for lbl in &labels[..labels.len() - 2] {
            if lbl.starts_with("i-") {
                continue;
            }
            let head = lbl.split('-').next().unwrap_or(lbl);
            let alpha = strip_trailing_digits(head);
            match alpha {
                "pmpc" | "pmvr" => return metro_by_strict_code("mnl"),
                "jtha" | "jtko" => return metro_by_strict_code("tyo"),
                "sydp" | "sydn" => return metro_by_strict_code("syd"),
                "sgpl" | "sgpr" => return metro_by_strict_code("sgp"),
                "hknt" | "hkth" => return metro_by_strict_code("hkg"),
                "eqnx" | "lasv" => return metro_by_strict_code("sjc"),
                "laxp" | "laca" => return metro_by_strict_code("lax"),
                "lonp" | "ldnp" => return metro_by_strict_code("lhr"),
                "frap" => return metro_by_strict_code("ffm"),
                _ => {}
            }
        }
        return None;
    }

    // 2. Sparkle / Telecom Italia (AS6762): `<iface>.<city><num>.<sparkle3>.seabone.net`
    // CRITICAL: label -3 is Sparkle's own 3-letter city prefix (NOT IATA: `mar`=Marseille,
    // `san`=Santiago, `new`=New York, `pal`=Palermo, `ash`=Ashburn).
    if host.ends_with(".seabone.net") && labels.len() >= 3 {
        let code3 = labels[labels.len() - 3];
        return match code3 {
            "mil" => metro_by_strict_code("milan"),
            "rom" => metro_by_strict_code("rome"),
            "pal" => metro_by_strict_code("palermo"),
            "fra" => metro_by_strict_code("frankfurt"),
            "lon" => metro_by_strict_code("london"),
            "mar" => metro_by_strict_code("marseille"),
            "mia" => metro_by_strict_code("miami"),
            "new" => metro_by_strict_code("newyork"),
            "ash" => metro_by_strict_code("ashburn"),
            "san" => metro_by_strict_code("santiago"),
            "spa" => metro_by_strict_code("saopaulo"),
            "par" => metro_by_strict_code("paris"),
            "ams" => metro_by_strict_code("amsterdam"),
            "mad" => metro_by_strict_code("madrid"),
            "sin" => metro_by_strict_code("singapore"),
            "ist" => metro_by_strict_code("istanbul"),
            "ath" => metro_by_strict_code("athens"),
            _ => None,
        };
    }

    // 3. Orange / OpenTransit (AS5511): `<iface>.<code3><tr|cr|bb><num>.<city>.opentransit.net`
    if host.ends_with(".opentransit.net") && labels.len() >= 3 {
        let city_lbl = labels[labels.len() - 3];
        if city_lbl == "gw" {
            return None;
        }
        if city_lbl != "-" {
            let norm: String = city_lbl.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            if let Some(info) = metro_by_strict_code(&norm) {
                return Some(info);
            }
        }
        if labels.len() >= 4 {
            let rtr = labels[labels.len() - 4];
            if rtr.is_ascii() && rtr.len() >= 5 {
                match &rtr[0..3] {
                    "pas" => return metro_by_strict_code("paris"),
                    "fft" => return metro_by_strict_code("frankfurt"),
                    "sjo" => return metro_by_strict_code("sanjose"),
                    "nyk" => return metro_by_strict_code("newyork"),
                    "ash" => return metro_by_strict_code("ashburn"),
                    "mad" => return metro_by_strict_code("madrid"),
                    "sin" => return metro_by_strict_code("singapore"),
                    "lon" | "ldn" => return metro_by_strict_code("london"),
                    "hkg" => return metro_by_strict_code("hongkong"),
                    "ams" => return metro_by_strict_code("amsterdam"),
                    _ => {}
                }
            }
        }
        return None;
    }

    // 4. Deutsche Telekom (AS3320): `<rtr>.<CITY>.<CC>.net.dtag.de`
    if host.ends_with(".net.dtag.de") && labels.len() >= 5 {
        let cc = labels[labels.len() - 4];
        let city_code = labels[labels.len() - 5];
        if cc == "de" {
            return match city_code {
                "f" => metro_by_strict_code("frankfurt"),
                "b" => metro_by_strict_code("berlin"),
                "hh" => metro_by_strict_code("hamburg"),
                "m" => metro_by_strict_code("munich"),
                "s" => metro_by_strict_code("stuttgart"),
                "n" => metro_by_strict_code("nuremberg"),
                "d" => metro_by_strict_code("dusseldorf"),
                _ => None,
            };
        }
        return match (city_code, cc) {
            ("ams", "nl") => metro_by_strict_code("amsterdam"),
            ("zrh", "ch") => metro_by_strict_code("zurich"),
            ("nyc" | "ewr", "us") => metro_by_strict_code("newyork"),
            ("was" | "ash" | "iad", "us") => metro_by_strict_code("ashburn"),
            ("par", "fr") => metro_by_strict_code("paris"),
            ("sin", "sg") => metro_by_strict_code("singapore"),
            ("lon" | "lnd" | "lhr", "uk" | "gb") => metro_by_strict_code("london"),
            _ => metro_by_full_or_carrier_token(city_code),
        };
    }

    // 5. PCCW Global (AS3491): `[<cust>.]<iface>.<role>.<city3><digits>.pccwbtn.net`
    if host.ends_with(".pccwbtn.net") && labels.len() >= 3 {
        let site = strip_trailing_digits(labels[labels.len() - 3]);
        return match site {
            "tok" => metro_by_strict_code("tokyo"),
            "tap" => metro_by_strict_code("taipei"),
            "ldn" => metro_by_strict_code("london"),
            "frf" => metro_by_strict_code("frankfurt"),
            "sjo" => metro_by_strict_code("sanjose"),
            "wdc" | "ash" => metro_by_strict_code("ashburn"),
            _ => metro_by_full_or_carrier_token(site),
        };
    }

    // 6. Singtel STiX (AS7473): `xn-<city3><dc>-<role>.ix.singtel.com` or `<city3><site>-<role>.ix.singtel.com`
    if host.ends_with(".ix.singtel.com") && labels.len() >= 4 {
        let lbl = labels[labels.len() - 4];
        if lbl.starts_with("xn--") {
            return None; // Punycode, not Singtel PoP prefix
        }
        let body = lbl.strip_prefix("xn-").unwrap_or(lbl);
        if body.is_ascii() && body.len() >= 3 {
            return match &body[0..3] {
                "sin" | "sng" => metro_by_strict_code("singapore"),
                "jkt" => metro_by_strict_code("jakarta"),
                "tok" => metro_by_strict_code("tokyo"),
                "lhr" => metro_by_strict_code("london"),
                "lax" => metro_by_strict_code("losangeles"),
                "pao" => metro_by_strict_code("sanfrancisco"),
                other => metro_by_full_or_carrier_token(other),
            };
        }
        return None;
    }

    // 7. NTT GIN (AS2914): e.g. `ae-2.r20.nycmny01.us.gin.ntt.net`
    if host.ends_with(".gin.ntt.net") {
        for lbl in &labels[..labels.len().saturating_sub(3)] {
            if let Some(loc) = parse_clli_label(lbl) {
                return Some(loc);
            }
        }
        return None;
    }

    // 8. Arelion / Telia (AS1299): e.g. `nyk-b2-link.ip.arelion.net`, `core1.ash1.arelion.net`
    if host.ends_with(".arelion.net") || host.ends_with(".telia.net") {
        for lbl in &labels[..labels.len() - 2] {
            if let Some(prefix) = lbl.split('-').next() {
                let alpha = strip_trailing_digits(prefix);
                if alpha.len() == 3 && !matches!(alpha, "ip" | "net" | "cr" | "ar") {
                    if let Some(loc) = metro_by_full_or_carrier_token(alpha) {
                        return Some(loc);
                    }
                }
            }
        }
        return None;
    }

    // 9. Cogent (AS174): e.g. `be3495.ccr41.jfk02.atlas.cogentco.com`
    if host.ends_with(".cogentco.com") {
        for (i, &lbl) in labels.iter().enumerate() {
            if (lbl == "atlas" || lbl == "ip") && i > 0 {
                let alpha = strip_trailing_digits(labels[i - 1]);
                if alpha.len() == 3 {
                    if let Some(loc) = metro_by_full_or_carrier_token(alpha) {
                        return Some(loc);
                    }
                }
            }
        }
        return None;
    }

    // 10. Lumen / Level 3 (AS3356): e.g. `ae-5-5.ebr2.Washington1.Level3.net`
    if host.ends_with(".level3.net") || host.ends_with(".lumen.com") {
        if labels.len() >= 3 {
            let city_lbl = strip_trailing_digits(labels[labels.len() - 3]);
            if let Some(loc) = metro_by_full_or_carrier_token(city_lbl) {
                return Some(loc);
            }
        }
        return None;
    }

    // 11. Comcast (AS7922): e.g. `be-33667-cr02.losangeles.ca.ibone.comcast.net`
    if host.ends_with(".comcast.net") {
        for &lbl in &labels[..labels.len() - 2] {
            if lbl.contains('-') {
                continue;
            }
            if let Some(loc) = metro_by_strict_code(lbl) {
                return Some(loc);
            }
        }
        return None;
    }

    // 12. Tata Communications (AS6453): e.g. `ix-X.tcore1.MLV-Mumbai.as6453.net`
    if host.ends_with(".as6453.net") || host.ends_with(".tatacommunications.com") {
        for &lbl in &labels[..labels.len() - 2] {
            if let Some((_, city_part)) = lbl.split_once('-') {
                let alpha = strip_trailing_digits(city_part);
                if let Some(loc) = metro_by_full_or_carrier_token(alpha) {
                    return Some(loc);
                }
            }
        }
        return None;
    }

    // 13. Hurricane Electric (AS6939): e.g. `100gigabitethernet2-2.core1.fra1.he.net`
    if host.ends_with(".he.net") && labels.len() >= 3 {
        let site = strip_trailing_digits(labels[labels.len() - 3]);
        if let Some(loc) = metro_by_full_or_carrier_token(site) {
            return Some(loc);
        }
        return None;
    }

    // 14. Zayo / AboveNet (AS6461): e.g. `ae12.cs1.nyc3.us.eth.zayo.com`
    if host.ends_with(".zayo.com") || host.ends_with(".zayo.net") || host.ends_with(".abovenet.net")
    {
        for (i, &lbl) in labels.iter().enumerate() {
            if matches!(lbl, "us" | "uk" | "eu" | "ca" | "de" | "nl" | "fr") && i > 0 {
                let site = strip_trailing_digits(labels[i - 1]);
                if let Some(loc) = metro_by_full_or_carrier_token(site) {
                    return Some(loc);
                }
            }
        }
        return None;
    }

    // 15. GTT / Tinet (AS3257): e.g. `xe-1-3-0.nyc20.ip4.gtt.net`
    if host.ends_with(".gtt.net") || host.ends_with(".tinet.net") {
        for (i, &lbl) in labels.iter().enumerate() {
            if (lbl == "ip4" || lbl == "gtt" || lbl == "tinet") && i > 0 {
                let site = strip_trailing_digits(labels[i - 1]);
                if let Some(loc) = metro_by_full_or_carrier_token(site) {
                    return Some(loc);
                }
            }
        }
        return None;
    }

    // Strip registrable domain (`example.net` -> last 2 labels) before generic tiers
    let body_labels = &labels[..labels.len() - 2];
    if body_labels.is_empty() {
        return None;
    }

    // 16. Universal CLLI label scan (6-char city+state/cc + digits)
    for &lbl in body_labels.iter().rev() {
        if let Some(loc) = parse_clli_label(lbl) {
            return Some(loc);
        }
    }

    // 17. Equinix IBX matcher (strictly requires `eqx`/`equinix` context)
    if host.contains("equinix") || host.contains("eqx") {
        for &lbl in body_labels.iter().rev() {
            for part in lbl.split('-') {
                let alpha = strip_trailing_digits(part);
                let has_digits = part.len() > alpha.len();
                if has_digits && alpha.len() == 2 {
                    if let Some(loc) = equinix_ibx_metro(alpha) {
                        return Some(loc);
                    }
                }
            }
        }
    }

    // 18. Strict Generic Whitelist:
    // - Full city names (>= 5 chars) & low-collision strict IATA codes match bare or digit-suffixed labels.
    // - Ambiguous 3-letter carrier codes ONLY match when explicitly site-digit-anchored (e.g. `sin02`, `fra03`)
    //   and never in the networking denylist (`man`, `los`, `tor`, `for`, `per`, `del`, `doh`, `sat`, etc.).
    for &lbl in body_labels.iter().rev() {
        if lbl.starts_with("ae")
            || lbl.starts_with("be")
            || lbl.starts_with("xe")
            || lbl.starts_with("et")
            || lbl.starts_with("ge")
            || lbl.starts_with("te")
            || lbl.starts_with("hu")
            || lbl.starts_with("po-")
            || lbl.starts_with("i-")
            || lbl.contains("gigabit")
            || lbl.contains("ethernet")
        {
            continue;
        }
        let alpha = strip_trailing_digits(lbl);
        let has_site_digits = lbl.len() > alpha.len() && (lbl.len() - alpha.len()) <= 2;
        if alpha.len() < 3 || is_networking_denylist_token(alpha) {
            continue;
        }
        if alpha.bytes().all(|b| b.is_ascii_lowercase()) {
            if let Some(loc) = metro_by_strict_code(alpha) {
                return Some(loc);
            }
            if has_site_digits && alpha.len() == 3 {
                if let Some(loc) = metro_by_full_or_carrier_token(alpha) {
                    return Some(loc);
                }
            }
        }
    }

    None
}

#[allow(dead_code)]
pub fn parse_ptr_location(hostname: &str) -> Option<(&'static str, &'static str, &'static str)> {
    parse_ptr_metro(hostname).map(|m| (m.city, m.region, m.country))
}

/// Returns true when the PTR belongs to a global transit carrier or IXP (not a residential access ISP).
fn is_transit_backbone_ptr(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h.ends_with(".telstraglobal.net")
        || h.ends_with(".seabone.net")
        || h.ends_with(".opentransit.net")
        || h.ends_with(".net.dtag.de")
        || h.ends_with(".pccwbtn.net")
        || h.ends_with(".ix.singtel.com")
        || h.ends_with(".gin.ntt.net")
        || h.ends_with(".arelion.net")
        || h.ends_with(".telia.net")
        || h.ends_with(".cogentco.com")
        || h.ends_with(".level3.net")
        || h.ends_with(".lumen.com")
        || h.ends_with(".zayo.com")
        || h.ends_with(".zayo.net")
        || h.ends_with(".abovenet.net")
        || h.ends_with(".gtt.net")
        || h.ends_with(".tinet.net")
        || h.ends_with(".he.net")
        || h.ends_with(".as6453.net")
        || h.ends_with(".tatacommunications.com")
        || h.contains("equinix")
        || h.contains("eqx")
}

/// Evaluates traceroute hops + their PTR hostnames from destination backwards with a strict
/// tail-RTT physics guard. Returns `(ServerLocation, high_confidence)` where `high_confidence`
/// requires either a target ICMP hit or a recognized global transit carrier within `<= 40ms`
/// of target RTT (used to safely trigger automatic relocation overrides).
pub fn select_best_location_from_trace_detailed(
    ip_str: &str,
    hops_with_ptr: &[(TraceHop, Option<String>)],
    measured_target_rtt_ms: Option<u32>,
) -> Option<(ServerLocation, bool)> {
    let any_reached = hops_with_ptr.iter().any(|(h, _)| h.reached_target);
    let ref_rtt = measured_target_rtt_ms.or_else(|| {
        if any_reached {
            hops_with_ptr
                .iter()
                .rev()
                .find(|(h, _)| h.reached_target)
                .map(|(h, _)| h.rtt_ms)
        } else {
            hops_with_ptr
                .iter()
                .rev()
                .find(|(h, _)| is_public_transit_ipv4(h.ip))
                .map(|(h, _)| h.rtt_ms)
        }
    });

    for (hop, ptr_opt) in hops_with_ptr.iter().rev() {
        if !is_public_transit_ipv4(hop.ip) {
            continue;
        }
        let tail_delta = ref_rtt.map(|t| t.saturating_sub(hop.rtt_ms)).unwrap_or(0);
        if ref_rtt.is_some() && tail_delta > 50 {
            continue;
        }
        if let Some(ref ptr) = ptr_opt {
            let cloud_match = parse_cloud_provider_ptr(ptr);
            let is_backbone = is_transit_backbone_ptr(ptr) || cloud_match.is_some();
            if !any_reached && measured_target_rtt_ms.is_none() && !is_backbone {
                continue;
            }
            if let Some((info, cloud_provider)) = cloud_match {
                let high_conf =
                    (any_reached || measured_target_rtt_ms.is_some()) && tail_delta <= 40;
                return Some((
                    ServerLocation {
                        ip: ip_str.to_string(),
                        country: info.country.to_string(),
                        region: info.region.to_string(),
                        city: info.city.to_string(),
                        isp: if is_roblox_ip(ip_str) {
                            Some("Roblox".to_string())
                        } else {
                            Some(cloud_provider.to_string())
                        },
                    },
                    high_conf,
                ));
            }
            if let Some(info) = parse_ptr_metro(ptr) {
                let high_conf = (any_reached || measured_target_rtt_ms.is_some())
                    && is_backbone
                    && tail_delta <= 40;
                return Some((
                    ServerLocation {
                        ip: ip_str.to_string(),
                        country: info.country.to_string(),
                        region: info.region.to_string(),
                        city: info.city.to_string(),
                        isp: if is_roblox_ip(ip_str) {
                            Some("Roblox".to_string())
                        } else {
                            None
                        },
                    },
                    high_conf,
                ));
            }
        }
    }
    None
}

#[allow(dead_code)]
pub fn select_best_location_from_trace(
    ip_str: &str,
    hops_with_ptr: &[(TraceHop, Option<String>)],
    measured_target_rtt_ms: Option<u32>,
) -> Option<ServerLocation> {
    select_best_location_from_trace_detailed(ip_str, hops_with_ptr, measured_target_rtt_ms)
        .map(|(loc, _)| loc)
}

/// Pure helper mapping a destination IP's own reverse-DNS PTR hostname directly to
/// `(ServerLocation, true)` when it encodes a cloud provider region or non-residential metro.
#[cfg_attr(not(windows), allow(dead_code))]
fn location_from_destination_ptr(ip_str: &str, ptr: &str) -> Option<(ServerLocation, bool)> {
    let host = ptr.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || is_residential_or_noise_ptr(&host) {
        return None;
    }
    if let Some((info, provider)) = parse_cloud_provider_ptr(&host) {
        return Some((
            ServerLocation {
                ip: ip_str.to_string(),
                country: info.country.to_string(),
                region: info.region.to_string(),
                city: info.city.to_string(),
                isp: Some(provider.to_string()),
            },
            true,
        ));
    }
    if let Some(info) = parse_ptr_metro(&host) {
        return Some((
            ServerLocation {
                ip: ip_str.to_string(),
                country: info.country.to_string(),
                region: info.region.to_string(),
                city: info.city.to_string(),
                isp: if is_roblox_ip(ip_str) {
                    Some("Roblox".to_string())
                } else {
                    None
                },
            },
            true,
        ));
    }
    None
}

/// Resolves a target IP's location directly from its own native reverse-DNS PTR record via
/// Win32 `DnsQuery_W` (~2-15ms, OS-cached, zero external APIs) before running traceroute.
#[cfg(windows)]
pub fn resolve_destination_ptr_location(ip_str: &str) -> Option<(ServerLocation, bool)> {
    let target = Ipv4Addr::from_str(ip_str).ok()?;
    if !is_public_transit_ipv4(target) {
        return None;
    }
    let ptr = resolve_ptrs_parallel(&[target], 450)
        .into_iter()
        .next()
        .and_then(|(_, p)| p)?;
    location_from_destination_ptr(ip_str, &ptr)
}

#[cfg(not(windows))]
pub fn resolve_destination_ptr_location(_ip_str: &str) -> Option<(ServerLocation, bool)> {
    None
}

/// Pure zero-API native geolocation: checks the destination IP's own PTR first (~2-15ms),
/// then falls back to parallel 25-hop Win32 TTL traceroute (TTLs 4..=28) + native `DnsQuery_W`
/// PTR parsing + tail-RTT physics verification. Returns `(loc, high_confidence)`.
pub fn resolve_via_traceroute_ptr_detailed(
    ip_str: &str,
    measured_target_rtt_ms: Option<u32>,
    preferred_trace_ip: Option<&str>,
) -> Option<(ServerLocation, bool)> {
    let target = Ipv4Addr::from_str(ip_str).ok()?;
    if !is_public_transit_ipv4(target) {
        return None;
    }

    // Step 0: Resolve directly from destination IP's own PTR before running 550ms traceroute
    // (catches AWS/Azure/Oracle/Hetzner/OVH/etc. even when ICMP is dropped on final hops).
    if let Some(direct) = resolve_destination_ptr_location(ip_str) {
        return Some(direct);
    }

    // Prefer the responsive edge gateway (e.g. `.129` or `.3` already proven responsive by ICMP)
    // so the final hop actually reaches the datacenter router and yields an exact target RTT.
    let trace_target = preferred_trace_ip
        .and_then(|s| Ipv4Addr::from_str(s).ok())
        .filter(|&ip| is_public_transit_ipv4(ip))
        .unwrap_or_else(|| {
            if is_roblox_ip(ip_str) {
                let [a, b, c, d] = target.octets();
                if d != 3 && a == 128 && b == 116 {
                    Ipv4Addr::new(a, b, c, 3)
                } else {
                    target
                }
            } else {
                target
            }
        });

    let hops = trace_route_hops(trace_target, 550);
    if hops.is_empty() {
        return None;
    }

    let mut candidate_hops: Vec<TraceHop> = Vec::with_capacity(6);
    for hop in hops.into_iter().rev() {
        if !is_public_transit_ipv4(hop.ip) {
            continue;
        }
        if !candidate_hops.iter().any(|existing| existing.ip == hop.ip) {
            candidate_hops.push(hop);
            if candidate_hops.len() >= 6 {
                break;
            }
        }
    }
    candidate_hops.reverse();

    let candidate_ips: Vec<Ipv4Addr> = candidate_hops.iter().map(|h| h.ip).collect();
    let ptrs = resolve_ptrs_parallel(&candidate_ips, 450);

    let combined: Vec<(TraceHop, Option<String>)> = candidate_hops
        .into_iter()
        .zip(ptrs.into_iter().map(|(_, p)| p))
        .collect();

    select_best_location_from_trace_detailed(ip_str, &combined, measured_target_rtt_ms)
}

#[allow(dead_code)]
pub fn resolve_via_traceroute_ptr(
    ip_str: &str,
    measured_target_rtt_ms: Option<u32>,
) -> Option<ServerLocation> {
    resolve_via_traceroute_ptr_detailed(ip_str, measured_target_rtt_ms, None).map(|(loc, _)| loc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ptr_location_all_15_global_carriers_and_equinix_ibx() {
        // Telstra Global
        assert_eq!(
            parse_ptr_location("i-92.pmvr01.telstraglobal.net"),
            Some(("Manila", "National Capital Region", "Philippines"))
        );
        assert_eq!(
            parse_ptr_location("i-14208.jtha-core02.telstraglobal.net"),
            Some(("Tokyo", "Tokyo", "Japan"))
        );
        assert_eq!(
            parse_ptr_location("i-10242.sydp-core04.telstraglobal.net"),
            Some(("Sydney", "New South Wales", "Australia"))
        );

        // Sparkle / Telecom Italia (non-IATA overrides!)
        assert_eq!(
            parse_ptr_location("xe7-3-0.marsig2.mar.seabone.net"),
            Some(("Marseille", "Provence-Alpes-Cote d'Azur", "France"))
        );
        assert_eq!(
            parse_ptr_location("ae4.santiago7.san.seabone.net"),
            Some(("Santiago", "Santiago Metropolitan", "Chile"))
        );
        assert_eq!(
            parse_ptr_location("xe-1-0-2.newyork51.new.seabone.net"),
            Some(("New York City", "New York", "United States"))
        );
        assert_eq!(
            parse_ptr_location("etrunk42.milano1.mil.seabone.net"),
            Some(("Milan", "Lombardy", "Italy"))
        );

        // Orange / OpenTransit (including `-` placeholder, `gw` ignore, `pas`/`fft`/`sjo` overrides!)
        assert_eq!(
            parse_ptr_location("et-4-1-8-0.pastr3.-.opentransit.net"),
            Some(("Paris", "Ile-de-France", "France"))
        );
        assert_eq!(
            parse_ptr_location("et-4-0-6-0.ffttr6.frankfurt.opentransit.net"),
            Some(("Frankfurt am Main", "Hesse", "Germany"))
        );
        assert_eq!(
            parse_ptr_location("P10-0.SJOCR1.San-jose.opentransit.net"),
            Some(("San Jose", "California", "United States"))
        );
        assert_eq!(parse_ptr_location("akamai.gw.opentransit.net"), None);

        // Deutsche Telekom (Kfz domestic + international)
        assert_eq!(
            parse_ptr_location("f-ed12-i.F.DE.NET.DTAG.DE"),
            Some(("Frankfurt am Main", "Hesse", "Germany"))
        );
        assert_eq!(
            parse_ptr_location("hh-eb5-i.HH.DE.NET.DTAG.DE"),
            Some(("Hamburg", "Hamburg", "Germany"))
        );
        assert_eq!(
            parse_ptr_location("ams-e3-i.ams.nl.net.dtag.de"),
            Some(("Amsterdam", "North Holland", "Netherlands"))
        );
        assert_eq!(
            parse_ptr_location("zrh-sa1-i.zrh.ch.net.dtag.de"),
            Some(("Zurich", "Zurich", "Switzerland"))
        );

        // PCCW Global (overrides + customer static skip)
        assert_eq!(
            parse_ptr_location("Bundle-Ether45.br02.tap04.pccwbtn.net"),
            Some(("Taipei", "Taipei", "Taiwan"))
        );
        assert_eq!(
            parse_ptr_location("hundredge0-0-0-9.clbr01.tok02.pccwbtn.net"),
            Some(("Tokyo", "Tokyo", "Japan"))
        );
        assert_eq!(
            parse_ptr_location("pos3-0.cr02.sjo01.pccwbtn.net"),
            Some(("San Jose", "California", "United States"))
        );
        assert_eq!(parse_ptr_location("63-216-147-42.static.pccwglobal.net"), None);

        // Singtel STiX (`xn-` vs punycode `xn--`)
        assert_eq!(
            parse_ptr_location("xn-jktmrt1-bo701.ix.singtel.com"),
            Some(("Jakarta", "Jakarta", "Indonesia"))
        );
        assert_eq!(
            parse_ptr_location("xn-sineq3-aua01.ix.singtel.com"),
            Some(("Singapore", "Singapore", "Singapore"))
        );
        assert_eq!(
            parse_ptr_location("xn-toknfl-bd703.ix.singtel.com"),
            Some(("Tokyo", "Tokyo", "Japan"))
        );

        // NTT / Cogent / Arelion / Level3 / HE / Tata / Comcast / GTT / Zayo
        assert_eq!(
            parse_ptr_location("ae-2.r20.nycmny01.us.gin.ntt.net"),
            Some(("New York City", "New York", "United States"))
        );
        assert_eq!(
            parse_ptr_location("be3495.ccr41.jfk02.atlas.cogentco.com"),
            Some(("New York City", "New York", "United States"))
        );
        assert_eq!(
            parse_ptr_location("nyk-b2-link.ip.arelion.net"),
            Some(("New York City", "New York", "United States"))
        );
        assert_eq!(
            parse_ptr_location("ae-5-5.ebr2.Washington1.Level3.net"),
            Some(("Ashburn", "Virginia", "United States"))
        );
        assert_eq!(
            parse_ptr_location("100gigabitethernet2-2.core1.fra1.he.net"),
            Some(("Frankfurt am Main", "Hesse", "Germany"))
        );
        assert_eq!(
            parse_ptr_location("ix-4.tcore1.MLV-Mumbai.as6453.net"),
            Some(("Mumbai", "Maharashtra", "India"))
        );
        assert_eq!(
            parse_ptr_location("be-33667-cr02.losangeles.ca.ibone.comcast.net"),
            Some(("Los Angeles", "California", "United States"))
        );

        // Corrected global Equinix IBX codes (Middle East, Africa, LATAM, APAC, EU, NA)
        assert_eq!(
            parse_ptr_location("eqx-dx2.peer.equinix.com"),
            Some(("Dubai", "Dubai", "United Arab Emirates"))
        );
        assert_eq!(
            parse_ptr_location("eqx-ad1.peer.equinix.com"),
            Some(("Abu Dhabi", "Abu Dhabi", "United Arab Emirates"))
        );
        assert_eq!(
            parse_ptr_location("eqx-ab1.peer.equinix.com"),
            Some(("Abidjan", "Abidjan", "Ivory Coast"))
        );
        assert_eq!(
            parse_ptr_location("eqx-jn1.peer.equinix.com"),
            Some(("Johannesburg", "Gauteng", "South Africa"))
        );
        assert_eq!(
            parse_ptr_location("eqx-st3.peer.equinix.com"),
            Some(("Santiago", "Santiago Metropolitan", "Chile"))
        );
        assert_eq!(
            parse_ptr_location("eqx-cn1.peer.equinix.com"),
            Some(("Chennai", "Tamil Nadu", "India"))
        );
        assert_eq!(
            parse_ptr_location("eqx-mu3.peer.equinix.com"),
            Some(("Munich", "Bavaria", "Germany"))
        );
        assert_eq!(
            parse_ptr_location("eqx-va1.peer.equinix.com"),
            Some(("Vancouver", "British Columbia", "Canada"))
        );
    }

    #[test]
    fn test_parse_ptr_location_rejects_networking_and_iata_word_collisions() {
        assert_eq!(
            parse_ptr_location("gig-0-1.cpe-1-2-3-4.eth.lag.pos.example.net"),
            None
        );
        assert_eq!(parse_ptr_location("tor-exit.man.los.for.per.del.example.net"), None);
        assert_eq!(parse_ptr_location("doh.clt.msp.mci.smf.sat.example.net"), None);
        assert_eq!(parse_ptr_location("unknown.telstraglobal.net"), None);
        assert_eq!(parse_ptr_location("pool-12-34-56-78.isp.net"), None);
        assert_eq!(parse_ptr_location("ae-0.core1.net.com"), None);
    }

    #[test]
    fn test_haversine_metro_hysteresis_and_speed_of_light_physics() {
        // Adjacent hubs inside same metro (<250km) must NOT trigger relocation override
        let ashburn = ServerLocation {
            ip: "128.116.74.33".to_string(),
            country: "United States".to_string(),
            region: "Virginia".to_string(),
            city: "Ashburn".to_string(),
            isp: Some("Roblox".to_string()),
        };
        let leesburg = ServerLocation {
            city: "Leesburg".to_string(),
            ..ashburn.clone()
        };
        assert!(!is_relocation_beyond_metro(&ashburn, &leesburg));

        let san_jose = ServerLocation {
            ip: "128.116.81.33".to_string(),
            country: "United States".to_string(),
            region: "California".to_string(),
            city: "San Jose".to_string(),
            isp: Some("Roblox".to_string()),
        };
        let san_fran = ServerLocation {
            city: "San Francisco".to_string(),
            ..san_jose.clone()
        };
        assert!(!is_relocation_beyond_metro(&san_jose, &san_fran));

        // Genuine cross-region/cross-country relocation (>250km) MUST trigger override
        let london = ServerLocation {
            ip: "128.116.33.33".to_string(),
            country: "United Kingdom".to_string(),
            region: "England".to_string(),
            city: "London".to_string(),
            isp: Some("Roblox".to_string()),
        };
        let manila = ServerLocation {
            ip: "128.116.33.33".to_string(),
            country: "Philippines".to_string(),
            region: "National Capital Region".to_string(),
            city: "Manila".to_string(),
            isp: Some("Roblox".to_string()),
        };
        assert!(is_relocation_beyond_metro(&london, &manila));

        // Speed-of-light RTT sanity check
        assert!(!is_physically_plausible_rtt("Los Angeles", "United States", "Tokyo", "Japan", 22));
        assert!(is_physically_plausible_rtt("Los Angeles", "United States", "Manila", "Philippines", 167));
    }

    #[test]
    fn test_tail_rtt_physics_guard_and_high_confidence_flag() {
        let local_only = vec![(
            TraceHop {
                ttl: 9,
                ip: Ipv4Addr::new(96, 110, 33, 90),
                rtt_ms: 15,
                reached_target: false,
            },
            Some("be-3311-pe11.529bryant.ca.ibone.comcast.net".to_string()),
        )];
        assert!(
            select_best_location_from_trace_detailed("128.116.33.33", &local_only, Some(167))
                .is_none()
        );

        let full_path = vec![
            local_only[0].clone(),
            (
                TraceHop {
                    ttl: 12,
                    ip: Ipv4Addr::new(202, 84, 140, 85),
                    rtt_ms: 164,
                    reached_target: false,
                },
                Some("i-14208.jtha-core02.telstraglobal.net".to_string()),
            ),
            (
                TraceHop {
                    ttl: 14,
                    ip: Ipv4Addr::new(202, 84, 229, 153),
                    rtt_ms: 162,
                    reached_target: false,
                },
                Some("i-92.pmvr01.telstraglobal.net".to_string()),
            ),
        ];
        let (loc, high_conf) =
            select_best_location_from_trace_detailed("128.116.33.33", &full_path, Some(167))
                .expect("Must pick final Manila hop within tail-RTT budget");
        assert!(high_conf);
        assert_eq!(loc.city, "Manila");
        assert_eq!(loc.country, "Philippines");
    }

    #[test]
    fn test_parse_cloud_provider_ptr_aws_azure_oracle_hetzner_ovh_and_others() {
        // Exact reported AWS Frankfurt regression case (35.156.247.212)
        let (fra_info, fra_isp) =
            parse_cloud_provider_ptr("ec2-35-156-247-212.eu-central-1.compute.amazonaws.com")
                .expect("Must parse AWS eu-central-1 PTR");
        assert_eq!(fra_info.city, "Frankfurt am Main");
        assert_eq!(fra_info.region, "Hesse");
        assert_eq!(fra_info.country, "Germany");
        assert_eq!(fra_isp, "Amazon AWS");
        assert_eq!(
            parse_ptr_location("ec2-35-156-247-212.eu-central-1.compute.amazonaws.com"),
            Some(("Frankfurt am Main", "Hesse", "Germany"))
        );

        // Legacy AWS us-east-1 format (`compute-1.amazonaws.com`)
        let (ash_info, ash_isp) =
            parse_cloud_provider_ptr("ec2-3-80-1-2.compute-1.amazonaws.com")
                .expect("Must parse legacy AWS compute-1 PTR");
        assert_eq!(ash_info.city, "Ashburn");
        assert_eq!(ash_info.region, "Virginia");
        assert_eq!(ash_info.country, "United States");
        assert_eq!(ash_isp, "Amazon AWS");

        // All 35+ AWS regions (including China `.amazonaws.com.cn`) + coordinates check
        let aws_cases = [
            ("ec2-1-1-1-1.us-east-1.compute.amazonaws.com", "Ashburn", "United States"),
            ("ec2-1-1-1-1.us-east-2.compute.amazonaws.com", "Columbus", "United States"),
            ("ec2-1-1-1-1.us-west-1.compute.amazonaws.com", "San Jose", "United States"),
            ("ec2-1-1-1-1.us-west-2.compute.amazonaws.com", "Portland", "United States"),
            ("ec2-1-1-1-1.ca-central-1.compute.amazonaws.com", "Montreal", "Canada"),
            ("ec2-1-1-1-1.ca-west-1.compute.amazonaws.com", "Calgary", "Canada"),
            ("ec2-1-1-1-1.mx-central-1.compute.amazonaws.com", "Queretaro", "Mexico"),
            ("ec2-1-1-1-1.sa-east-1.compute.amazonaws.com", "Sao Paulo", "Brazil"),
            ("ec2-1-1-1-1.eu-central-1.compute.amazonaws.com", "Frankfurt am Main", "Germany"),
            ("ec2-1-1-1-1.eu-central-2.compute.amazonaws.com", "Zurich", "Switzerland"),
            ("ec2-1-1-1-1.eu-west-1.compute.amazonaws.com", "Dublin", "Ireland"),
            ("ec2-1-1-1-1.eu-west-2.compute.amazonaws.com", "London", "United Kingdom"),
            ("ec2-1-1-1-1.eu-west-3.compute.amazonaws.com", "Paris", "France"),
            ("ec2-1-1-1-1.eu-north-1.compute.amazonaws.com", "Stockholm", "Sweden"),
            ("ec2-1-1-1-1.eu-south-1.compute.amazonaws.com", "Milan", "Italy"),
            ("ec2-1-1-1-1.eu-south-2.compute.amazonaws.com", "Zaragoza", "Spain"),
            ("ec2-1-1-1-1.me-south-1.compute.amazonaws.com", "Manama", "Bahrain"),
            ("ec2-1-1-1-1.me-central-1.compute.amazonaws.com", "Dubai", "United Arab Emirates"),
            ("ec2-1-1-1-1.il-central-1.compute.amazonaws.com", "Tel Aviv", "Israel"),
            ("ec2-1-1-1-1.af-south-1.compute.amazonaws.com", "Cape Town", "South Africa"),
            ("ec2-1-1-1-1.ap-northeast-1.compute.amazonaws.com", "Tokyo", "Japan"),
            ("ec2-1-1-1-1.ap-northeast-2.compute.amazonaws.com", "Seoul", "South Korea"),
            ("ec2-1-1-1-1.ap-northeast-3.compute.amazonaws.com", "Osaka", "Japan"),
            ("ec2-1-1-1-1.ap-southeast-1.compute.amazonaws.com", "Singapore", "Singapore"),
            ("ec2-1-1-1-1.ap-southeast-2.compute.amazonaws.com", "Sydney", "Australia"),
            ("ec2-1-1-1-1.ap-southeast-3.compute.amazonaws.com", "Jakarta", "Indonesia"),
            ("ec2-1-1-1-1.ap-southeast-4.compute.amazonaws.com", "Melbourne", "Australia"),
            ("ec2-1-1-1-1.ap-southeast-5.compute.amazonaws.com", "Kuala Lumpur", "Malaysia"),
            ("ec2-1-1-1-1.ap-southeast-6.compute.amazonaws.com", "Auckland", "New Zealand"),
            ("ec2-1-1-1-1.ap-southeast-7.compute.amazonaws.com", "Bangkok", "Thailand"),
            ("ec2-1-1-1-1.ap-south-1.compute.amazonaws.com", "Mumbai", "India"),
            ("ec2-1-1-1-1.ap-south-2.compute.amazonaws.com", "Hyderabad", "India"),
            ("ec2-1-1-1-1.ap-east-1.compute.amazonaws.com", "Hong Kong", "Hong Kong"),
            ("ec2-1-1-1-1.ap-east-2.compute.amazonaws.com", "Taipei", "Taiwan"),
            ("ec2-54-222-1-2.cn-north-1.compute.amazonaws.com.cn", "Beijing", "China"),
            ("ec2-52-82-1-2.cn-northwest-1.compute.amazonaws.com.cn", "Yinchuan", "China"),
        ];
        for (ptr, exp_city, exp_country) in aws_cases {
            let (info, provider) =
                parse_cloud_provider_ptr(ptr).unwrap_or_else(|| panic!("Failed AWS PTR: {}", ptr));
            assert_eq!(info.city, exp_city, "AWS city mismatch for {}", ptr);
            assert_eq!(info.country, exp_country, "AWS country mismatch for {}", ptr);
            assert_eq!(provider, "Amazon AWS");
            assert_eq!(
                city_coordinates(info.city, info.country),
                Some((info.lat, info.lon)),
                "city_coordinates missing for AWS city {}",
                info.city
            );
        }

        // Microsoft Azure, Oracle Cloud, Hetzner, OVHcloud, Akamai/Linode, Vultr, Scaleway, DigitalOcean
        let multi_cloud_cases = [
            ("myvm.germanywestcentral.cloudapp.azure.com", "Frankfurt am Main", "Germany", "Microsoft Azure"),
            ("app.eastus.cloudapp.azure.com", "Ashburn", "United States", "Microsoft Azure"),
            ("vm1.japaneast.cloudapp.azure.com", "Tokyo", "Japan", "Microsoft Azure"),
            ("svc.centralus.cloudapp.azure.com", "Des Moines", "United States", "Microsoft Azure"),
            ("svc.canadaeast.cloudapp.azure.com", "Quebec City", "Canada", "Microsoft Azure"),
            ("svc.ukwest.cloudapp.azure.com", "Cardiff", "United Kingdom", "Microsoft Azure"),
            ("svc.centralindia.cloudapp.azure.com", "Pune", "India", "Microsoft Azure"),
            ("svc.koreasouth.cloudapp.azure.com", "Busan", "South Korea", "Microsoft Azure"),
            ("svc.indonesiacentral.cloudapp.azure.com", "Jakarta", "Indonesia", "Microsoft Azure"),
            ("host.sub.vcn.eu-frankfurt-1.oraclevcn.com", "Frankfurt am Main", "Germany", "Oracle Cloud"),
            ("gw.uk-london-1.oraclecloud.com", "London", "United Kingdom", "Oracle Cloud"),
            ("gw.il-jerusalem-1.oraclevcn.com", "Jerusalem", "Israel", "Oracle Cloud"),
            ("core21.fsn1.hetzner.com", "Falkenstein", "Germany", "Hetzner"),
            ("hel1-dc2.hetzner.de", "Helsinki", "Finland", "Hetzner"),
            ("node1.ash.your-server.de", "Ashburn", "United States", "Hetzner"),
            ("be100.gra-g1-nc5.ovh.net", "Gravelines", "France", "OVHcloud"),
            ("rtr.rbx1.ovh.net", "Roubaix", "France", "OVHcloud"),
            ("rtr.sbg1.ovh.net", "Strasbourg", "France", "OVHcloud"),
            ("bhs-g1-a75.ovh.ca", "Montreal", "Canada", "OVHcloud"),
            ("gra-node1.ip-51-68-10.eu", "Gravelines", "France", "OVHcloud"),
            ("speedtest.frankfurt.linode.com", "Frankfurt am Main", "Germany", "Akamai / Linode"),
            ("node.fra1.members.linode.com", "Frankfurt am Main", "Germany", "Akamai / Linode"),
            ("edge.ap-northeast.linodeusercontent.com", "Tokyo", "Japan", "Akamai / Linode"),
            ("edge1.sjc2.akamai.net", "San Jose", "United States", "Akamai / Linode"),
            ("fra-de-ping.vultr.com", "Frankfurt am Main", "Germany", "Vultr"),
            ("nj-us-ping.vultr.com", "New York City", "United States", "Vultr"),
            ("core1.ewr1.choopa.net", "New York City", "United States", "Vultr"),
            ("gw.fr-par-1.scw.cloud", "Paris", "France", "Scaleway"),
            ("rtr.nl-ams-1.scaleway.com", "Amsterdam", "Netherlands", "Scaleway"),
            ("par-dc5.online.net", "Paris", "France", "Scaleway"),
            ("fra1.digitaloceanspaces.com", "Frankfurt am Main", "Germany", "DigitalOcean"),
            ("edge.nyc3.digitalocean.com", "New York City", "United States", "DigitalOcean"),
        ];
        for (ptr, exp_city, exp_country, exp_provider) in multi_cloud_cases {
            let (info, provider) =
                parse_cloud_provider_ptr(ptr).unwrap_or_else(|| panic!("Failed cloud PTR: {}", ptr));
            assert_eq!(info.city, exp_city, "City mismatch for {}", ptr);
            assert_eq!(info.country, exp_country, "Country mismatch for {}", ptr);
            assert_eq!(provider, exp_provider, "Provider mismatch for {}", ptr);
            assert_eq!(
                parse_ptr_metro(ptr),
                Some(info),
                "parse_ptr_metro must recognize cloud PTR {}",
                ptr
            );
            assert_eq!(
                city_coordinates(info.city, info.country),
                Some((info.lat, info.lon)),
                "city_coordinates missing for cloud city {}",
                info.city
            );
        }

        // Unencoded/default hosting PTRs must return None (never fabricate a city)
        for noise in [
            "static.123.45.67.89.clients.your-server.de",
            "ip123.ip-51-68-10.eu",
            "vps-ab12cd34.vps.ovh.net",
            "li123-45.members.linode.com",
            "172-104-1-2.ip.linodeusercontent.com",
            "a23-45-67-89.deploy.static.akamaitechnologies.com",
            "45.76.123.45.vultrusercontent.com",
            "123-45-67-89.instances.scw.cloud",
            "www.digitalocean.com",
            "ec2-1-2-3-4.unknown-region-9.compute.amazonaws.com",
        ] {
            assert_eq!(
                parse_cloud_provider_ptr(noise),
                None,
                "Unexpected cloud match for noise PTR: {}",
                noise
            );
        }
    }

    #[test]
    fn test_destination_ptr_mapping_and_cloud_hop_isp_preservation() {
        let (loc, high_conf) = location_from_destination_ptr(
            "35.156.247.212",
            "ec2-35-156-247-212.eu-central-1.compute.amazonaws.com",
        )
        .expect("Destination AWS PTR must resolve cleanly");
        assert!(high_conf);
        assert_eq!(loc.city, "Frankfurt am Main");
        assert_eq!(loc.region, "Hesse");
        assert_eq!(loc.country, "Germany");
        assert_eq!(loc.isp.as_deref(), Some("Amazon AWS"));

        // Residential/noise destination PTR must be rejected
        assert!(location_from_destination_ptr(
            "35.156.247.212",
            "pool-35-156-247-212.isp.net"
        )
        .is_none());

        // Cloud hop in traceroute preserves provider ISP for non-Roblox IPs and keeps
        // high_conf = false when target was not reached and RTT is unknown.
        let unreached_cloud_hop = vec![(
            TraceHop {
                ttl: 14,
                ip: Ipv4Addr::new(213, 239, 245, 1),
                rtt_ms: 35,
                reached_target: false,
            },
            Some("core21.fsn1.hetzner.com".to_string()),
        )];
        let (hop_loc, hop_high_conf) =
            select_best_location_from_trace_detailed("88.198.10.20", &unreached_cloud_hop, None)
                .expect("Must match Hetzner edge hop");
        assert!(!hop_high_conf);
        assert_eq!(hop_loc.city, "Falkenstein");
        assert_eq!(hop_loc.isp.as_deref(), Some("Hetzner"));
    }

    #[test]
    fn test_parse_ptr_metro_non_ascii_hostnames_never_panic() {
        // Multi-byte UTF-8 characters crossing byte index 3 on carrier rules must never panic
        assert_eq!(parse_ptr_metro("ééa1.gw.opentransit.net"), None);
        assert_eq!(parse_ptr_metro("İ1234.-.opentransit.net"), None);
        assert_eq!(parse_ptr_metro("éa.ix.singtel.com"), None);
        assert_eq!(parse_ptr_metro("xn-İx.ix.singtel.com"), None);
        assert_eq!(parse_ptr_metro("日本語ホスト.ix.singtel.com"), None);
    }
}
