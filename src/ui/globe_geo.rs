use std::f32::consts::TAU;
use std::io::Read;
use std::sync::OnceLock;

use eframe::egui;

use crate::config::OverlayGlobeStyle;
use crate::ui::themes::ThemePalette;

#[allow(dead_code)]
const LAND_MASK_W: usize = 256;
#[allow(dead_code)]
const LAND_MASK_H: usize = 128;
const CLOSEUP_ZOOM: f32 = 2.75;

/// Embedded 256x128 1-bit equirectangular Earth landmass silhouette (4,096 bytes,
/// generated offline from public-domain Natural Earth 50m coastline geometry).
#[allow(dead_code)]
const EARTH_LAND_MASK: &[u8; (LAND_MASK_W * LAND_MASK_H) / 8] =
    include_bytes!("../../assets/earth_land_mask_256x128.bin");

/// Embedded Zstandard-compressed OXGA v3 vector atlas (182 KB) containing 233 country
/// polygons, 12,656 internal Admin-1 state/province border polylines, and 674 unified
/// lake-free 50m landmass outer rings from Natural Earth.
const WORLD_BORDERS_ATLAS_ZST: &[u8] =
    include_bytes!("../../assets/world_borders_atlas.zst");

#[derive(Debug, Clone)]
struct CountryGeom {
    iso2: [u8; 2],
    rings: Vec<Vec<(f32, f32)>>,       // (lon_deg, lat_deg)
    ring_bboxes: Vec<(f32, f32, f32, f32)>,
    state_lines: Vec<Vec<(f32, f32)>>, // (lon_deg, lat_deg)
    bbox: (f32, f32, f32, f32),
}

struct WorldBordersAtlas {
    countries: Vec<CountryGeom>,
    pub land_rings: Vec<Vec<(f32, f32)>>,
    pub land_ring_bboxes: Vec<(f32, f32, f32, f32)>,
}

static WORLD_ATLAS: OnceLock<WorldBordersAtlas> = OnceLock::new();

fn read_u16_le(buf: &[u8], off: &mut usize) -> Option<u16> {
    let slice = buf.get(*off..(*off + 2))?;
    *off += 2;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_i16_le(buf: &[u8], off: &mut usize) -> Option<i16> {
    let slice = buf.get(*off..(*off + 2))?;
    *off += 2;
    Some(i16::from_le_bytes([slice[0], slice[1]]))
}

fn decode_world_atlas() -> WorldBordersAtlas {
    let empty = || WorldBordersAtlas {
        countries: Vec::new(),
        land_rings: Vec::new(),
        land_ring_bboxes: Vec::new(),
    };
    let mut raw = Vec::with_capacity(280 * 1024);
    let Ok(mut decoder) = ruzstd::StreamingDecoder::new(&WORLD_BORDERS_ATLAS_ZST[..]) else {
        return empty();
    };
    if decoder.read_to_end(&mut raw).is_err() || raw.len() < 8 || &raw[0..4] != b"OXGA" {
        return empty();
    }

    let mut off = 4usize;
    let Some(version) = read_u16_le(&raw, &mut off) else {
        return empty();
    };
    let Some(country_count) = read_u16_le(&raw, &mut off) else {
        return empty();
    };
    let land_ring_count = if version >= 3 {
        match read_u16_le(&raw, &mut off) {
            Some(n) => n,
            None => return empty(),
        }
    } else {
        0
    };

    let mut countries = Vec::with_capacity(country_count as usize);
    for _ in 0..country_count {
        let Some(iso_slice) = raw.get(off..off + 2) else {
            break;
        };
        let iso2 = [iso_slice[0], iso_slice[1]];
        off += 2;
        let Some(ring_count) = read_u16_le(&raw, &mut off) else {
            break;
        };
        let Some(state_count) = read_u16_le(&raw, &mut off) else {
            break;
        };

        let mut rings = Vec::with_capacity(ring_count as usize);
        let mut ring_bboxes = Vec::with_capacity(ring_count as usize);
        let mut c_min_x = f32::INFINITY;
        let mut c_min_y = f32::INFINITY;
        let mut c_max_x = f32::NEG_INFINITY;
        let mut c_max_y = f32::NEG_INFINITY;

        for _ in 0..ring_count {
            let Some(pt_count) = read_u16_le(&raw, &mut off) else {
                break;
            };
            let mut pts = Vec::with_capacity(pt_count as usize);
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for _ in 0..pt_count {
                let (Some(qx), Some(qy)) = (read_i16_le(&raw, &mut off), read_i16_le(&raw, &mut off))
                else {
                    break;
                };
                let lon = qx as f32 * 0.01;
                let lat = qy as f32 * 0.01;
                min_x = min_x.min(lon);
                min_y = min_y.min(lat);
                max_x = max_x.max(lon);
                max_y = max_y.max(lat);
                pts.push((lon, lat));
            }
            if pts.len() >= 3 {
                c_min_x = c_min_x.min(min_x);
                c_min_y = c_min_y.min(min_y);
                c_max_x = c_max_x.max(max_x);
                c_max_y = c_max_y.max(max_y);
                ring_bboxes.push((min_x, min_y, max_x, max_y));
                rings.push(pts);
            }
        }

        let mut state_lines = Vec::with_capacity(state_count as usize);
        for _ in 0..state_count {
            let Some(pt_count) = read_u16_le(&raw, &mut off) else {
                break;
            };
            let mut pts = Vec::with_capacity(pt_count as usize);
            for _ in 0..pt_count {
                let (Some(qx), Some(qy)) = (read_i16_le(&raw, &mut off), read_i16_le(&raw, &mut off))
                else {
                    break;
                };
                pts.push((qx as f32 * 0.01, qy as f32 * 0.01));
            }
            if pts.len() >= 2 {
                state_lines.push(pts);
            }
        }

        if !rings.is_empty() {
            countries.push(CountryGeom {
                iso2,
                rings,
                ring_bboxes,
                state_lines,
                bbox: (c_min_x, c_min_y, c_max_x, c_max_y),
            });
        }
    }

    let mut land_rings = Vec::with_capacity(land_ring_count as usize);
    let mut land_ring_bboxes = Vec::with_capacity(land_ring_count as usize);
    for _ in 0..land_ring_count {
        let Some(pt_count) = read_u16_le(&raw, &mut off) else {
            break;
        };
        let mut pts = Vec::with_capacity(pt_count as usize);
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for _ in 0..pt_count {
            let (Some(qx), Some(qy)) = (read_i16_le(&raw, &mut off), read_i16_le(&raw, &mut off))
            else {
                break;
            };
            let lon = qx as f32 * 0.01;
            let lat = qy as f32 * 0.01;
            min_x = min_x.min(lon);
            min_y = min_y.min(lat);
            max_x = max_x.max(lon);
            max_y = max_y.max(lat);
            pts.push((lon, lat));
        }
        if pts.len() >= 3 {
            land_ring_bboxes.push((min_x, min_y, max_x, max_y));
            land_rings.push(pts);
        }
    }

    WorldBordersAtlas {
        countries,
        land_rings,
        land_ring_bboxes,
    }
}

fn world_atlas() -> &'static WorldBordersAtlas {
    WORLD_ATLAS.get_or_init(decode_world_atlas)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlobeRenderConfig {
    pub style: OverlayGlobeStyle,
    pub custom_zoom: Option<f32>,
    pub show_state_borders: bool,
    pub show_grid_lines: bool,
    pub pulse_speed: f32,
    pub beacon_scale: f32,
}

impl Default for GlobeRenderConfig {
    fn default() -> Self {
        Self {
            style: OverlayGlobeStyle::WorldGlobe,
            custom_zoom: None,
            show_state_borders: true,
            show_grid_lines: true,
            pulse_speed: 1.0,
            beacon_scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlobeThemeColors {
    pub ocean_rgb: [u8; 3],
    pub land_rgb: [u8; 3],
    pub highlight_land_rgb: [u8; 3],
    pub border_rgb: [u8; 3],
    pub state_border_rgb: [u8; 3],
    pub grid_rgb: [u8; 3],
    pub rim_rgb: [u8; 3],
    pub beacon_rgb: [u8; 3],
}

#[inline]
fn rgb_of(c: egui::Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

#[inline]
fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    [
        (a[0] as f32 * inv + b[0] as f32 * t).round().clamp(0.0, 255.0) as u8,
        (a[1] as f32 * inv + b[1] as f32 * t).round().clamp(0.0, 255.0) as u8,
        (a[2] as f32 * inv + b[2] as f32 * t).round().clamp(0.0, 255.0) as u8,
    ]
}

#[inline]
fn luma(rgb: [u8; 3]) -> f32 {
    0.299 * rgb[0] as f32 + 0.587 * rgb[1] as f32 + 0.114 * rgb[2] as f32
}

impl GlobeThemeColors {
    /// Derives a pure flat solid-color map palette directly from the active OxideStrap theme
    /// (supporting all 20 built-in themes, custom user themes, and High Ping alert styling).
    pub fn from_palette(palette: &ThemePalette, high_ping: bool) -> Self {
        let input_rgb = rgb_of(palette.input_bg);
        let win_rgb = rgb_of(palette.window_bg);
        let border_rgb_raw = rgb_of(palette.card_border);
        let pill_border_rgb = rgb_of(palette.pill_border);
        let accent_rgb = rgb_of(palette.accent_primary);
        let sec_rgb = rgb_of(palette.accent_secondary);

        let ocean_rgb = mix_rgb(input_rgb, win_rgb, 0.28);

        // Flat solid landmass silhouette with guaranteed readable contrast against ocean_rgb.
        let mut land_rgb = mix_rgb(mix_rgb(border_rgb_raw, pill_border_rgb, 0.45), sec_rgb, 0.24);
        let ocean_luma = luma(ocean_rgb);
        let land_luma = luma(land_rgb);
        if (land_luma - ocean_luma).abs() < 34.0 {
            let target = if ocean_luma < 128.0 { sec_rgb } else { [34, 40, 52] };
            land_rgb = mix_rgb(land_rgb, target, 0.42);
        }

        let highlight_land_rgb = mix_rgb(land_rgb, sec_rgb, 0.20);
        let border_rgb = mix_rgb(land_rgb, ocean_rgb, 0.68);
        let state_border_rgb = mix_rgb(land_rgb, ocean_rgb, 0.50);
        let grid_rgb = mix_rgb(border_rgb_raw, sec_rgb, 0.35);

        let (rim_rgb, beacon_rgb) = if high_ping {
            let alert = [255, 82, 74];
            (mix_rgb(border_rgb_raw, alert, 0.65), alert)
        } else {
            (mix_rgb(border_rgb_raw, accent_rgb, 0.48), accent_rgb)
        };

        Self {
            ocean_rgb,
            land_rgb,
            highlight_land_rgb,
            border_rgb,
            state_border_rgb,
            grid_rgb,
            rim_rgb,
            beacon_rgb,
        }
    }
}

/// Samples the embedded 256x128 1-bit world landmass mask at WGS84 `(lat_deg, lon_deg)`.
#[inline]
#[allow(dead_code)]
pub fn is_land_at(lat_deg: f32, lon_deg: f32) -> bool {
    let wrapped_lon = ((lon_deg + 180.0).rem_euclid(360.0)) / 360.0;
    let clamped_lat = ((90.0 - lat_deg.clamp(-90.0, 90.0)) / 180.0).clamp(0.0, 0.999_99);
    let ix = ((wrapped_lon * LAND_MASK_W as f32).floor() as usize) % LAND_MASK_W;
    let iy = ((clamped_lat * LAND_MASK_H as f32).floor() as usize).min(LAND_MASK_H - 1);
    let idx = iy * LAND_MASK_W + ix;
    (EARTH_LAND_MASK[idx >> 3] & (1u8 << (idx & 7))) != 0
}

fn country_token_to_iso2(token: &str) -> Option<[u8; 2]> {
    let norm: String = token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let code: &[u8; 2] = match norm.as_str() {
        "unitedstates" | "usa" | "us" => b"US",
        "canada" | "ca" => b"CA",
        "mexico" | "mx" => b"MX",
        "brazil" | "br" => b"BR",
        "argentina" | "ar" => b"AR",
        "chile" | "cl" => b"CL",
        "colombia" | "co" => b"CO",
        "peru" | "pe" => b"PE",
        "unitedkingdom" | "uk" | "gb" | "england" | "scotland" | "wales" => b"GB",
        "ireland" | "ie" => b"IE",
        "france" | "fr" => b"FR",
        "germany" | "de" => b"DE",
        "netherlands" | "nl" => b"NL",
        "belgium" | "be" => b"BE",
        "switzerland" | "ch" => b"CH",
        "austria" | "at" => b"AT",
        "italy" | "it" => b"IT",
        "spain" | "es" => b"ES",
        "portugal" | "pt" => b"PT",
        "poland" | "pl" => b"PL",
        "czechia" | "czechrepublic" | "cz" => b"CZ",
        "sweden" | "se" => b"SE",
        "norway" | "no" => b"NO",
        "finland" | "fi" => b"FI",
        "denmark" | "dk" => b"DK",
        "hungary" | "hu" => b"HU",
        "romania" | "ro" => b"RO",
        "bulgaria" | "bg" => b"BG",
        "greece" | "gr" => b"GR",
        "turkey" | "turkiye" | "tr" => b"TR",
        "israel" | "il" => b"IL",
        "unitedarabemirates" | "uae" | "ae" => b"AE",
        "saudiarabia" | "sa" => b"SA",
        "qatar" | "qa" => b"QA",
        "bahrain" | "bh" => b"BH",
        "oman" | "om" => b"OM",
        "egypt" | "eg" => b"EG",
        "southafrica" | "za" => b"ZA",
        "nigeria" | "ng" => b"NG",
        "kenya" | "ke" => b"KE",
        "ghana" | "gh" => b"GH",
        "ivorycoast" | "cotedivoire" | "ci" => b"CI",
        "india" | "in" => b"IN",
        "singapore" | "sg" => b"SG",
        "malaysia" | "my" => b"MY",
        "indonesia" | "id" => b"ID",
        "thailand" | "th" => b"TH",
        "vietnam" | "vn" => b"VN",
        "philippines" | "ph" => b"PH",
        "taiwan" | "tw" => b"TW",
        "hongkong" | "hk" => b"HK",
        "japan" | "jp" => b"JP",
        "southkorea" | "korea" | "kr" => b"KR",
        "australia" | "au" => b"AU",
        "newzealand" | "nz" => b"NZ",
        _ => return None,
    };
    Some(*code)
}

fn country_centroid_coordinates(token: &str) -> Option<(f32, f32)> {
    let iso = country_token_to_iso2(token)?;
    match &iso {
        b"US" => Some((39.8, -98.6)),
        b"CA" => Some((56.1, -106.3)),
        b"MX" => Some((23.6, -102.5)),
        b"BR" => Some((-14.2, -51.9)),
        b"AR" => Some((-38.4, -63.6)),
        b"CL" => Some((-35.7, -71.5)),
        b"CO" => Some((4.6, -74.3)),
        b"PE" => Some((-9.2, -75.0)),
        b"GB" => Some((54.0, -2.0)),
        b"IE" => Some((53.1, -8.2)),
        b"FR" => Some((46.2, 2.2)),
        b"DE" => Some((51.2, 10.4)),
        b"NL" => Some((52.1, 5.3)),
        b"BE" => Some((50.5, 4.5)),
        b"CH" => Some((46.8, 8.2)),
        b"AT" => Some((47.5, 14.5)),
        b"IT" => Some((41.9, 12.6)),
        b"ES" => Some((40.5, -3.7)),
        b"PT" => Some((39.4, -8.2)),
        b"PL" => Some((51.9, 19.1)),
        b"CZ" => Some((49.8, 15.5)),
        b"SE" => Some((60.1, 18.6)),
        b"NO" => Some((60.5, 8.5)),
        b"FI" => Some((61.9, 25.7)),
        b"DK" => Some((56.3, 9.5)),
        b"HU" => Some((47.2, 19.5)),
        b"RO" => Some((45.9, 25.0)),
        b"BG" => Some((42.7, 25.5)),
        b"GR" => Some((39.1, 21.8)),
        b"TR" => Some((39.0, 35.2)),
        b"IL" => Some((31.0, 34.9)),
        b"AE" => Some((24.4, 54.4)),
        b"SA" => Some((23.9, 45.1)),
        b"QA" => Some((25.3, 51.2)),
        b"BH" => Some((26.0, 50.5)),
        b"OM" => Some((21.5, 55.9)),
        b"EG" => Some((26.8, 30.8)),
        b"ZA" => Some((-30.6, 22.9)),
        b"NG" => Some((9.1, 8.7)),
        b"KE" => Some((-0.02, 37.9)),
        b"GH" => Some((7.9, -1.0)),
        b"CI" => Some((7.5, -5.5)),
        b"IN" => Some((20.6, 79.0)),
        b"SG" => Some((1.35, 103.82)),
        b"MY" => Some((4.2, 101.9)),
        b"ID" => Some((-2.5, 118.0)),
        b"TH" => Some((15.9, 100.9)),
        b"VN" => Some((14.1, 108.3)),
        b"PH" => Some((12.9, 121.8)),
        b"TW" => Some((23.7, 121.0)),
        b"HK" => Some((22.32, 114.17)),
        b"JP" => Some((36.2, 138.3)),
        b"KR" => Some((35.9, 127.8)),
        b"AU" => Some((-25.3, 133.8)),
        b"NZ" => Some((-40.9, 174.9)),
        _ => None,
    }
}

fn strip_headline_decorations(headline: &str) -> &str {
    let mut cleaned = headline.trim();
    if let Some(rest) = cleaned.strip_prefix("Server Location:") {
        cleaned = rest.trim();
    }
    if let Some(paren_idx) = cleaned.rfind('(') {
        if cleaned.ends_with(')') {
            cleaned = cleaned[..paren_idx].trim();
        }
    }
    cleaned
}

fn is_placeholder_headline(cleaned: &str) -> bool {
    let lower = cleaned.to_ascii_lowercase();
    lower.is_empty()
        || lower.contains("unknown location")
        || lower.contains("roblox global network")
        || lower.contains("roblox edge anycast")
        || lower.contains("connected to roblox game server")
}

/// Resolves exact WGS84 `(lat_deg, lon_deg)` for a Server Connected HUD banner without any
/// external APIs. Returns `None` for unresolved placeholders (`Roblox Global Network`,
/// `Roblox Edge Anycast`, `Unknown Location`) so we never display a fabricated pin.
pub fn resolve_banner_coordinates(headline: &str, detail_ip: &str) -> Option<(f32, f32)> {
    let cleaned = strip_headline_decorations(headline);
    if !is_placeholder_headline(cleaned) {
        let parts: Vec<&str> = cleaned
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();

        // Pass 1: exact metro/city match from OxideStrap's 100+ global metro database
        for &part in &parts {
            if let Some(coords) = crate::launcher::net_geo::city_coordinates(part, "") {
                return Some(coords);
            }
        }
        // Pass 2: country-centroid fallback (explicit table + universal 233-country vector atlas)
        for &part in &parts {
            if let Some(coords) = country_centroid_coordinates(part) {
                return Some(coords);
            }
        }
        if let Some(iso) = crate::ui::flag_assets::lookup_country_iso2_by_name(cleaned) {
            if let Some(coords) = country_centroid_from_atlas(iso) {
                return Some(coords);
            }
        }
    }

    // Pass 3: if headline was generic and detail has an unmasked public IP, resolve locally
    let ip_trim = detail_ip.trim();
    if crate::launcher::server_tracker::ServerTracker::is_valid_public_ipv4(ip_trim)
        && !crate::launcher::server_tracker::is_roblox_global_anycast_ip(ip_trim)
    {
        if let Some(loc) =
            crate::launcher::server_tracker::lookup_persistent_datacenter(ip_trim)
                .or_else(|| crate::launcher::server_tracker::lookup_roblox_datacenter(ip_trim))
        {
            if let Some(coords) =
                crate::launcher::net_geo::city_coordinates(&loc.city, &loc.country)
            {
                return Some(coords);
            }
            if let Some(coords) = country_centroid_coordinates(&loc.country) {
                return Some(coords);
            }
            if let Some(iso) = crate::ui::flag_assets::lookup_country_iso2_by_name(&loc.country) {
                if let Some(coords) = country_centroid_from_atlas(iso) {
                    return Some(coords);
                }
            }
        }
    }

    None
}

fn country_centroid_from_atlas(iso2: [u8; 2]) -> Option<(f32, f32)> {
    let atlas = world_atlas();
    let country = atlas.countries.iter().find(|c| c.iso2 == iso2)?;
    // Use the largest polygon ring (index 0, sorted by descending area) so overseas islands
    // don't pull the centroid out into the ocean.
    let &(x0, y0, x1, y1) = country.ring_bboxes.first()?;
    Some((0.5 * (y0 + y1), 0.5 * (x0 + x1)))
}

/// Resolves the ISO-3166-1 alpha-2 country code (e.g. `*b"US"`, `*b"PH"`, `*b"DE"`, `*b"JP"`)
/// for a Server Connected banner, matching all 250+ nations/territories by name and falling
/// back to polygon point-in-country lookup across the embedded offline 50m vector atlas.
pub fn resolve_banner_country_iso2(
    headline: &str,
    detail_ip: &str,
    coords: Option<(f32, f32)>,
) -> Option<[u8; 2]> {
    let cleaned = strip_headline_decorations(headline);
    if !is_placeholder_headline(cleaned) {
        for part in cleaned.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(iso) = country_token_to_iso2(part) {
                return Some(iso);
            }
        }
        if let Some(iso) = crate::ui::flag_assets::lookup_country_iso2_by_name(cleaned) {
            return Some(iso);
        }
    }

    let ip_trim = detail_ip.trim();
    if crate::launcher::server_tracker::ServerTracker::is_valid_public_ipv4(ip_trim)
        && !crate::launcher::server_tracker::is_roblox_global_anycast_ip(ip_trim)
    {
        if let Some(loc) =
            crate::launcher::server_tracker::lookup_persistent_datacenter(ip_trim)
                .or_else(|| crate::launcher::server_tracker::lookup_roblox_datacenter(ip_trim))
        {
            if let Some(iso) = country_token_to_iso2(&loc.country)
                .or_else(|| crate::ui::flag_assets::lookup_country_iso2_by_name(&loc.country))
            {
                return Some(iso);
            }
        }
    }

    if let Some((lat, lon)) = coords {
        return find_country_iso2_by_coords(lat, lon);
    }
    None
}

fn point_in_ring(px: f32, py: f32, ring: &[(f32, f32)]) -> bool {
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = ring[i];
        let (xj, yj) = ring[j];
        let intersects = ((yi > py) != (yj > py))
            && (px < (xj - xi) * (py - yi) / (yj - yi + 1e-12) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[inline]
fn dist_sq_point_to_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1e-12 {
        (((px - ax) * vx + (py - ay) * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cx = ax + t * vx;
    let cy = ay + t * vy;
    (px - cx) * (px - cx) + (py - cy) * (py - cy)
}

fn find_country_iso2_by_coords(lat: f32, lon: f32) -> Option<[u8; 2]> {
    let atlas = world_atlas();
    for c in &atlas.countries {
        let (x0, y0, x1, y1) = c.bbox;
        if lon < x0 || lon > x1 || lat < y0 || lat > y1 {
            continue;
        }
        for (ring, &(rx0, ry0, rx1, ry1)) in c.rings.iter().zip(c.ring_bboxes.iter()) {
            if lon >= rx0 && lon <= rx1 && lat >= ry0 && lat <= ry1 && point_in_ring(lon, lat, ring)
            {
                return Some(c.iso2);
            }
        }
    }
    // Nearest-coastline fallback within 1.5 degrees for coastal/peninsula cities
    let mut best: Option<([u8; 2], f32)> = None;
    for c in &atlas.countries {
        let (x0, y0, x1, y1) = c.bbox;
        if lon < x0 - 1.5 || lon > x1 + 1.5 || lat < y0 - 1.5 || lat > y1 + 1.5 {
            continue;
        }
        for ring in &c.rings {
            let n = ring.len();
            for i in 0..n {
                let (ax, ay) = ring[i];
                let (bx, by) = ring[(i + 1) % n];
                let d2 = dist_sq_point_to_seg(lon, lat, ax, ay, bx, by);
                if d2 <= 2.25 && best.map_or(true, |(_, bd)| d2 < bd) {
                    best = Some((c.iso2, d2));
                }
            }
        }
    }
    best.map(|(iso, _)| iso)
}

/// Formats WGS84 coordinates as compact pure-ASCII telemetry (e.g., `14.6 N, 121.0 E`).
pub fn format_coords_compact(lat_deg: f32, lon_deg: f32) -> String {
    let ns = if lat_deg >= 0.0 { 'N' } else { 'S' };
    let ew = if lon_deg >= 0.0 { 'E' } else { 'W' };
    format!("{:.1} {}, {:.1} {}", lat_deg.abs(), ns, lon_deg.abs(), ew)
}

/// Computes the orthographic camera center `(cam_lat_deg, cam_lon_deg)` facing the target
/// location with latitude clamped to `[-55, 55]` so surrounding continents frame high-latitude
/// cities cleanly while keeping the target strictly on the front visible hemisphere.
#[inline]
pub fn globe_camera_center(target_coords: Option<(f32, f32)>) -> (f32, f32) {
    match target_coords {
        Some((lat, lon)) => ((lat * 0.85).clamp(-55.0, 55.0), lon),
        None => (18.0, -15.0),
    }
}

/// Projects WGS84 `(lat_deg, lon_deg)` into normalized orthographic globe coords `(nx, ny)` in
/// `[-1, 1]` (`+nx` = right/east, `+ny` = up/north) relative to `(cam_lat_deg, cam_lon_deg)`.
/// Returns `None` if the point lies on the hidden back hemisphere.
pub fn project_lat_lon_to_globe(
    lat_deg: f32,
    lon_deg: f32,
    cam_lat_deg: f32,
    cam_lon_deg: f32,
) -> Option<(f32, f32)> {
    let phi = lat_deg.to_radians();
    let phi0 = cam_lat_deg.to_radians();
    let d_lam = (lon_deg - cam_lon_deg).to_radians();

    let (sin_p, cos_p) = phi.sin_cos();
    let (sin_p0, cos_p0) = phi0.sin_cos();
    let (sin_dl, cos_dl) = d_lam.sin_cos();

    let z = sin_p0 * sin_p + cos_p0 * cos_p * cos_dl;
    if z < 0.0 {
        return None;
    }
    let nx = cos_p * sin_dl;
    let ny = cos_p0 * sin_p - sin_p0 * cos_p * cos_dl;
    Some((nx, ny))
}

#[inline]
fn blend_premul_bgra(dst: &mut [u8], base: usize, rgb: [u8; 3], alpha: f32) {
    let src_a = alpha.clamp(0.0, 1.0);
    if src_a <= (0.5 / 255.0) {
        return;
    }
    const INV_255: f32 = 1.0 / 255.0;
    let sr = (rgb[0] as f32 * INV_255) * src_a;
    let sg = (rgb[1] as f32 * INV_255) * src_a;
    let sb = (rgb[2] as f32 * INV_255) * src_a;

    let db = dst[base] as f32 * INV_255;
    let dg = dst[base + 1] as f32 * INV_255;
    let dr = dst[base + 2] as f32 * INV_255;
    let da = dst[base + 3] as f32 * INV_255;

    let inv = 1.0 - src_a;
    let oa = (src_a + da * inv).clamp(0.0, 1.0);
    let or = (sr + dr * inv).clamp(0.0, 1.0);
    let og = (sg + dg * inv).clamp(0.0, 1.0);
    let ob = (sb + db * inv).clamp(0.0, 1.0);

    let a_u8 = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
    let r_u8 = ((or * 255.0).round().clamp(0.0, 255.0) as u8).min(a_u8);
    let g_u8 = ((og * 255.0).round().clamp(0.0, 255.0) as u8).min(a_u8);
    let b_u8 = ((ob * 255.0).round().clamp(0.0, 255.0) as u8).min(a_u8);

    dst[base] = b_u8;
    dst[base + 1] = g_u8;
    dst[base + 2] = r_u8;
    dst[base + 3] = a_u8;
}

#[derive(Clone, Copy)]
struct CircleClip {
    cx: f32,
    cy: f32,
    r: f32,
}

impl CircleClip {
    #[inline]
    fn coverage(&self, px: f32, py: f32) -> f32 {
        (self.r - (px - self.cx).hypot(py - self.cy) + 0.5).clamp(0.0, 1.0)
    }
}

fn draw_aa_segment_clipped(
    dst: &mut [u8],
    phys_w: usize,
    phys_h: usize,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    half_width: f32,
    rgb: [u8; 3],
    alpha: f32,
    clip: CircleClip,
) {
    let pad = (half_width + 1.5).ceil() as isize;
    let x0 = (ax.min(bx).floor() as isize - pad).clamp(0, phys_w as isize) as usize;
    let x1 = (ax.max(bx).ceil() as isize + pad).clamp(0, phys_w as isize) as usize;
    let y0 = (ay.min(by).floor() as isize - pad).clamp(0, phys_h as isize) as usize;
    let y1 = (ay.max(by).ceil() as isize + pad).clamp(0, phys_h as isize) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    for py_i in y0..y1 {
        let py = py_i as f32 + 0.5;
        let row_off = py_i * phys_w;
        for px_i in x0..x1 {
            let px = px_i as f32 + 0.5;
            let clip_cov = clip.coverage(px, py);
            if clip_cov <= 0.0 {
                continue;
            }
            let dist = dist_sq_point_to_seg(px, py, ax, ay, bx, by).sqrt();
            let line_cov = (half_width + 0.5 - dist).clamp(0.0, 1.0);
            if line_cov > 0.0 {
                blend_premul_bgra(dst, (row_off + px_i) * 4, rgb, line_cov * alpha * clip_cov);
            }
        }
    }
}

/// Fills projected 2D polygon rings cleanly with 2x2 supersampled anti-aliasing inside `clip`.
fn fill_projected_rings_clipped(
    dst: &mut [u8],
    phys_w: usize,
    _phys_h: usize,
    rings_px: &[Vec<(f32, f32)>],
    rgb: [u8; 3],
    clip: CircleClip,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) {
    if rings_px.is_empty() {
        return;
    }
    let bboxes: Vec<(f32, f32, f32, f32)> = rings_px
        .iter()
        .map(|r| {
            let (mut bx0, mut by0, mut bx1, mut by1) =
                (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
            for &(x, y) in r {
                bx0 = bx0.min(x);
                by0 = by0.min(y);
                bx1 = bx1.max(x);
                by1 = by1.max(y);
            }
            (bx0, by0, bx1, by1)
        })
        .collect();

    const SUB: [(f32, f32); 4] = [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)];
    for py_i in y0..y1 {
        let py_c = py_i as f32 + 0.5;
        let row_off = py_i * phys_w;
        for px_i in x0..x1 {
            let px_c = px_i as f32 + 0.5;
            let clip_cov = clip.coverage(px_c, py_c);
            if clip_cov <= 0.0 {
                continue;
            }
            let mut hits = 0u8;
            for &(ox, oy) in &SUB {
                let sx = px_c + ox;
                let sy = py_c + oy;
                // All atlas rings are solid landmass outer rings (no holes): union short-circuits fast.
                let mut inside = false;
                for (ring, &(bx0, by0, bx1, by1)) in rings_px.iter().zip(bboxes.iter()) {
                    if sx >= bx0 && sx <= bx1 && sy >= by0 && sy <= by1 && point_in_ring(sx, sy, ring)
                    {
                        inside = true;
                        break;
                    }
                }
                if inside {
                    hits += 1;
                }
            }
            if hits > 0 {
                let cov = (hits as f32 * 0.25) * clip_cov;
                blend_premul_bgra(dst, (row_off + px_i) * 4, rgb, cov);
            }
        }
    }
}

/// Spherical orthographic framing for `OverlayGlobeStyle::CountryOnly`: selects the primary
/// territory cluster around `target_coords` (excluding distant overseas territories like
/// Alaska/Hawaii/French Guiana when on the mainland), computes exact 2D projected bounding-box
/// centering `(center_nx, center_ny)` so EVERY country (including the curved United States) sits
/// symmetrically dead-center inside the circular globe, and applies optional custom zoom.
#[derive(Debug, Clone, Copy)]
struct CountryGlobeFrame {
    cam_lat: f32,
    cam_lon: f32,
    center_nx: f32,
    center_ny: f32,
    zoom: f32,
    cx: f32,
    cy: f32,
    radius: f32,
    cluster_bbox: (f32, f32, f32, f32),
}

impl CountryGlobeFrame {
    #[inline]
    fn zoomed_radius(&self) -> f32 {
        self.radius * self.zoom
    }

    #[inline]
    fn project(&self, lon: f32, lat: f32) -> Option<(f32, f32)> {
        let (nx, ny) = project_lat_lon_to_globe(lat, lon, self.cam_lat, self.cam_lon)?;
        let zr = self.zoomed_radius();
        Some((
            self.cx + (nx - self.center_nx) * zr,
            self.cy - (ny - self.center_ny) * zr,
        ))
    }
}

fn select_country_globe_cluster(
    country: &CountryGeom,
    target_coords: (f32, f32),
    globe_rect: egui::Rect,
    ppp: f32,
    custom_zoom: Option<f32>,
) -> (Vec<usize>, CountryGlobeFrame) {
    let (t_lat, t_lon) = target_coords;

    // 1. Pick anchor ring: ring containing target, else nearest ring to target
    let mut anchor_idx = 0usize;
    let mut found_inside = false;
    for (idx, (ring, &(x0, y0, x1, y1))) in country
        .rings
        .iter()
        .zip(country.ring_bboxes.iter())
        .enumerate()
    {
        if t_lon >= x0 && t_lon <= x1 && t_lat >= y0 && t_lat <= y1 && point_in_ring(t_lon, t_lat, ring)
        {
            anchor_idx = idx;
            found_inside = true;
            break;
        }
    }
    if !found_inside {
        let mut best_d2 = f32::INFINITY;
        for (idx, &(x0, y0, x1, y1)) in country.ring_bboxes.iter().enumerate() {
            let clamped_x = t_lon.clamp(x0, x1);
            let clamped_y = t_lat.clamp(y0, y1);
            let d2 = (t_lon - clamped_x).powi(2) + (t_lat - clamped_y).powi(2);
            if d2 < best_d2 {
                best_d2 = d2;
                anchor_idx = idx;
            }
        }
    }

    let (mut min_x, mut min_y, mut max_x, mut max_y) = country.ring_bboxes[anchor_idx];
    let anchor_span = (max_x - min_x).max(max_y - min_y);
    let anchor_max_y = max_y;

    // 2. Iteratively attach nearby archipelago/coastal rings (gap <= 3.2 deg) while skipping
    //    distant overseas territories and high-latitude detachments (e.g. Alaska when on Lower 48).
    let mut included = vec![false; country.rings.len()];
    included[anchor_idx] = true;
    let mut changed = true;
    while changed {
        changed = false;
        for (idx, &(rx0, ry0, rx1, ry1)) in country.ring_bboxes.iter().enumerate() {
            if included[idx] {
                continue;
            }
            let gap_x = (rx0 - max_x).max(min_x - rx1).max(0.0);
            let gap_y = (ry0 - max_y).max(min_y - ry1).max(0.0);
            if gap_x <= 3.2 && gap_y <= 3.2 {
                if anchor_span > 25.0 && ry0 > anchor_max_y + 1.5 {
                    continue;
                }
                let next_min_x = min_x.min(rx0);
                let next_max_x = max_x.max(rx1);
                if next_max_x - next_min_x > 160.0 {
                    continue;
                }
                included[idx] = true;
                min_x = next_min_x;
                min_y = min_y.min(ry0);
                max_x = next_max_x;
                max_y = max_y.max(ry1);
                changed = true;
            }
        }
    }

    min_x = min_x.min(t_lon - 0.4);
    max_x = max_x.max(t_lon + 0.4);
    min_y = min_y.min(t_lat - 0.4);
    max_y = max_y.max(t_lat + 0.4);

    let base_cam_lon = 0.5 * (min_x + max_x);
    let base_cam_lat = (0.5 * (min_y + max_y)).clamp(-75.0, 75.0);

    let indices: Vec<usize> = included
        .iter()
        .enumerate()
        .filter_map(|(i, &on)| on.then_some(i))
        .collect();

    // 3. Compute exact projected 2D orthographic bounding box so the curved country silhouette
    //    sits symmetrically dead-center inside the circular globe (zero upward/sideways drift).
    let mut p_min_x = f32::INFINITY;
    let mut p_max_x = f32::NEG_INFINITY;
    let mut p_min_y = f32::INFINITY;
    let mut p_max_y = f32::NEG_INFINITY;
    for &idx in &indices {
        for &(lon, lat) in &country.rings[idx] {
            if let Some((nx, ny)) = project_lat_lon_to_globe(lat, lon, base_cam_lat, base_cam_lon) {
                p_min_x = p_min_x.min(nx);
                p_max_x = p_max_x.max(nx);
                p_min_y = p_min_y.min(ny);
                p_max_y = p_max_y.max(ny);
            }
        }
    }
    if let Some((nx, ny)) = project_lat_lon_to_globe(t_lat, t_lon, base_cam_lat, base_cam_lon) {
        p_min_x = p_min_x.min(nx);
        p_max_x = p_max_x.max(nx);
        p_min_y = p_min_y.min(ny);
        p_max_y = p_max_y.max(ny);
    }

    let base_center_nx = if p_min_x.is_finite() {
        0.5 * (p_min_x + p_max_x)
    } else {
        0.0
    };
    let base_center_ny = if p_min_y.is_finite() {
        0.5 * (p_min_y + p_max_y)
    } else {
        0.0
    };

    let mut max_rho = 0.025_f32;
    for &idx in &indices {
        for &(lon, lat) in &country.rings[idx] {
            if let Some((nx, ny)) = project_lat_lon_to_globe(lat, lon, base_cam_lat, base_cam_lon) {
                max_rho = max_rho.max((nx - base_center_nx).hypot(ny - base_center_ny));
            }
        }
    }
    if let Some((nx, ny)) = project_lat_lon_to_globe(t_lat, t_lon, base_cam_lat, base_cam_lon) {
        max_rho = max_rho.max((nx - base_center_nx).hypot(ny - base_center_ny));
    }

    let auto_zoom = (0.80 / max_rho).clamp(1.15, 14.0);
    let (cam_lat, cam_lon, center_nx, center_ny, zoom) = if let Some(cz) = custom_zoom {
        let z_clamped = cz.clamp(1.0, 12.0);
        // Scale relative to whole-country baseline (2.0x = exact whole country, >2.0x zooms
        // closer onto the exact server city while keeping the glowing dot centered!).
        let mult = z_clamped / 2.0;
        let eff_zoom = (auto_zoom * mult).clamp(1.0, 24.0);
        let focus_t = ((mult - 1.0) / 1.5).clamp(0.0, 1.0);
        let eff_lat = base_cam_lat + (t_lat - base_cam_lat) * focus_t;
        let eff_lon = base_cam_lon + (t_lon - base_cam_lon) * focus_t;
        let eff_cnx = base_center_nx * (1.0 - focus_t);
        let eff_cny = base_center_ny * (1.0 - focus_t);
        (eff_lat, eff_lon, eff_cnx, eff_cny, eff_zoom)
    } else {
        (base_cam_lat, base_cam_lon, base_center_nx, base_center_ny, auto_zoom)
    };

    let radius = (globe_rect.width().min(globe_rect.height()) * 0.5 - 2.0).max(6.0) * ppp;

    (
        indices,
        CountryGlobeFrame {
            cam_lat,
            cam_lon,
            center_nx,
            center_ny,
            zoom,
            cx: globe_rect.center().x * ppp,
            cy: globe_rect.center().y * ppp,
            radius,
            cluster_bbox: (min_x, min_y, max_x, max_y),
        },
    )
}

fn find_country_for_style(
    country_iso2: Option<[u8; 2]>,
    target_coords: Option<(f32, f32)>,
) -> Option<&'static CountryGeom> {
    let atlas = world_atlas();
    let iso = country_iso2.or_else(|| target_coords.and_then(|(la, lo)| find_country_iso2_by_coords(la, lo)))?;
    atlas.countries.iter().find(|c| c.iso2 == iso)
}

/// Projects `(lat_deg, lon_deg)` into camera-space 3D unit sphere coordinates `(x, y, z)` where
/// `+x` = east/right, `+y` = north/up, `+z` = toward viewer (`z >= 0` is the visible hemisphere).
#[inline]
fn lat_lon_to_cam_xyz(
    lat_deg: f32,
    lon_deg: f32,
    sin_p0: f32,
    cos_p0: f32,
    cam_lon_deg: f32,
) -> (f32, f32, f32) {
    let (sin_p, cos_p) = lat_deg.to_radians().sin_cos();
    let (sin_dl, cos_dl) = (lon_deg - cam_lon_deg).to_radians().sin_cos();
    let x = cos_p * sin_dl;
    let y = cos_p0 * sin_p - sin_p0 * cos_p * cos_dl;
    let z = sin_p0 * sin_p + cos_p0 * cos_p * cos_dl;
    (x, y, z)
}

/// Clips a closed geographic polygon ring cleanly against the visible orthographic hemisphere
/// (`z >= 0`) and projects it to screen pixels, tracing smooth arcs along the globe limb whenever
/// a continent wraps past the horizon (zero straight-chord limb artifacts).
fn project_ring_hemisphere_clipped(
    ring: &[(f32, f32)],
    sin_p0: f32,
    cos_p0: f32,
    cam_lon: f32,
    cx: f32,
    cy: f32,
    zoomed_r: f32,
    clip_r: f32,
) -> Option<Vec<(f32, f32)>> {
    if ring.len() < 3 {
        return None;
    }
    let mut first_front: Option<usize> = None;
    let mut all_front = true;
    let mut pts3d: Vec<(f32, f32, f32)> = Vec::with_capacity(ring.len());
    for (idx, &(lon, lat)) in ring.iter().enumerate() {
        let p = lat_lon_to_cam_xyz(lat, lon, sin_p0, cos_p0, cam_lon);
        if p.2 >= 0.0 {
            if first_front.is_none() {
                first_front = Some(idx);
            }
        } else {
            all_front = false;
        }
        pts3d.push(p);
    }
    let start_idx = first_front?;

    let mut out: Vec<(f32, f32)> = Vec::with_capacity(pts3d.len() + 16);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    let mut push_norm = |nx: f32, ny: f32| {
        let px = cx + nx * zoomed_r;
        let py = cy - ny * zoomed_r;
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
        out.push((px, py));
    };

    if all_front {
        for &(x, y, _) in &pts3d {
            push_norm(x, y);
        }
    } else {
        // Start at a front-hemisphere vertex so every horizon exit is matched by a re-entry arc.
        let n = pts3d.len();
        let mut last_exit_norm: Option<(f32, f32)> = None;
        for k in 0..n {
            let a = pts3d[(start_idx + k) % n];
            let b = pts3d[(start_idx + k + 1) % n];
            let a_in = a.2 >= 0.0;
            let b_in = b.2 >= 0.0;

            if a_in && b_in {
                push_norm(a.0, a.1);
            } else if a_in && !b_in {
                push_norm(a.0, a.1);
                let t = a.2 / (a.2 - b.2).max(1e-6);
                let ix = a.0 + t * (b.0 - a.0);
                let iy = a.1 + t * (b.1 - a.1);
                let len = ix.hypot(iy).max(1e-5);
                let nx = ix / len;
                let ny = iy / len;
                push_norm(nx, ny);
                last_exit_norm = Some((nx, ny));
            } else if !a_in && b_in {
                let t = a.2 / (a.2 - b.2).min(-1e-6);
                let ix = a.0 + t * (b.0 - a.0);
                let iy = a.1 + t * (b.1 - a.1);
                let len = ix.hypot(iy).max(1e-5);
                let nx = ix / len;
                let ny = iy / len;
                if let Some((ex, ey)) = last_exit_norm.take() {
                    let a0 = ey.atan2(ex);
                    let mut da = ny.atan2(nx) - a0;
                    while da > std::f32::consts::PI {
                        da -= TAU;
                    }
                    while da < -std::f32::consts::PI {
                        da += TAU;
                    }
                    let steps = ((da.abs() / 0.14).ceil() as usize).clamp(1, 24);
                    for s in 1..steps {
                        let ang = a0 + da * (s as f32 / steps as f32);
                        let (sy, sx) = ang.sin_cos();
                        push_norm(sx, sy);
                    }
                }
                push_norm(nx, ny);
            }
        }
    }

    // Use 2D bbox overlap with the circular globe lens so zooming deep inside a continent keeps it.
    if out.len() >= 3
        && max_x >= cx - clip_r
        && min_x <= cx + clip_r
        && max_y >= cy - clip_r
        && min_y <= cy + clip_r
    {
        Some(out)
    } else {
        None
    }
}

/// Projects an open geographic polyline onto the visible hemisphere, clipping individual segments
/// cleanly at the horizon limb `z = 0`.
fn project_polyline_hemisphere_clipped(
    line: &[(f32, f32)],
    sin_p0: f32,
    cos_p0: f32,
    cam_lon: f32,
    cx: f32,
    cy: f32,
    zoomed_r: f32,
    clip_r: f32,
    out_segs: &mut Vec<((f32, f32), (f32, f32))>,
) {
    if line.len() < 2 {
        return;
    }
    let frame_r = clip_r * 1.18;
    let mut prev = lat_lon_to_cam_xyz(line[0].1, line[0].0, sin_p0, cos_p0, cam_lon);
    for &(lon, lat) in &line[1..] {
        let curr = lat_lon_to_cam_xyz(lat, lon, sin_p0, cos_p0, cam_lon);
        let p_in = prev.2 >= 0.0;
        let c_in = curr.2 >= 0.0;
        if p_in && c_in {
            let ax = cx + prev.0 * zoomed_r;
            let ay = cy - prev.1 * zoomed_r;
            let bx = cx + curr.0 * zoomed_r;
            let by = cy - curr.1 * zoomed_r;
            if (ax - cx).hypot(ay - cy) <= frame_r || (bx - cx).hypot(by - cy) <= frame_r {
                out_segs.push(((ax, ay), (bx, by)));
            }
        } else if p_in != c_in {
            let denom = prev.2 - curr.2;
            if denom.abs() > 1e-6 {
                let t = (prev.2 / denom).clamp(0.0, 1.0);
                let ix = prev.0 + t * (curr.0 - prev.0);
                let iy = prev.1 + t * (curr.1 - prev.1);
                let len = ix.hypot(iy).max(1e-5);
                let hx = cx + (ix / len) * zoomed_r;
                let hy = cy - (iy / len) * zoomed_r;
                let (vx, vy) = if p_in {
                    (cx + prev.0 * zoomed_r, cy - prev.1 * zoomed_r)
                } else {
                    (cx + curr.0 * zoomed_r, cy - curr.1 * zoomed_r)
                };
                if (vx - cx).hypot(vy - cy) <= frame_r || (hx - cx).hypot(hy - cy) <= frame_r {
                    out_segs.push(((vx, vy), (hx, hy)));
                }
            }
        }
        prev = curr;
    }
}

#[inline]
fn bbox_near_camera(
    bbox: (f32, f32, f32, f32),
    cam_lat: f32,
    cam_lon: f32,
    lat_pad: f32,
    lon_pad: f32,
) -> bool {
    let (bx0, by0, bx1, by1) = bbox;
    if by1 < cam_lat - lat_pad || by0 > cam_lat + lat_pad {
        return false;
    }
    (bx1 >= cam_lon - lon_pad && bx0 <= cam_lon + lon_pad)
        || (bx1 + 360.0 >= cam_lon - lon_pad && bx0 + 360.0 <= cam_lon + lon_pad)
        || (bx1 - 360.0 >= cam_lon - lon_pad && bx0 - 360.0 <= cam_lon + lon_pad)
}

/// Unified vector 3D sphere renderer shared by both `WorldGlobe` and `GlobeCloseUp`:
/// - `WorldGlobe`: pure borderless, lake-free unified 50m land silhouettes on solid themed ocean
///   (zero national borders, zero state borders, zero active-country highlight, zero seam cracks).
/// - `GlobeCloseUp`: renders the exact same lake-free 50m `land_rings` continental base first,
///   then layers the active country highlight, national borders, and optional state/province lines.
fn paint_vector_sphere_static_bgra(
    dst_bgra: &mut [u8],
    phys_w: usize,
    phys_h: usize,
    ppp: f32,
    globe_rect: egui::Rect,
    cam_lat: f32,
    cam_lon: f32,
    eff_zoom: f32,
    target_coords: Option<(f32, f32)>,
    country_iso2: Option<[u8; 2]>,
    cfg: GlobeRenderConfig,
    colors: GlobeThemeColors,
) {
    let cx = globe_rect.center().x * ppp;
    let cy = globe_rect.center().y * ppp;
    let radius = (globe_rect.width().min(globe_rect.height()) * 0.5 - 2.0).max(6.0) * ppp;
    let rim_thickness = (1.25 * ppp).max(1.0);
    let eff_zoom = eff_zoom.clamp(1.0, 12.0);
    let zoomed_r = radius * eff_zoom;

    let pad = (rim_thickness + 2.0).ceil() as isize;
    let x0 = ((cx - radius).floor() as isize - pad).clamp(0, phys_w as isize) as usize;
    let x1 = ((cx + radius).ceil() as isize + pad).clamp(0, phys_w as isize) as usize;
    let y0 = ((cy - radius).floor() as isize - pad).clamp(0, phys_h as isize) as usize;
    let y1 = ((cy + radius).ceil() as isize + pad).clamp(0, phys_h as isize) as usize;

    let clip = CircleClip {
        cx,
        cy,
        r: (radius - rim_thickness * 0.5).max(2.0),
    };

    // 1. Solid themed ocean circle + optional adaptive curved graticule
    let (sin_p0, cos_p0) = cam_lat.to_radians().sin_cos();
    let inv_zr = 1.0 / zoomed_r;
    let (grid_step, grid_half) = if eff_zoom < 1.6 {
        (30.0_f32, 1.15_f32)
    } else if eff_zoom < 4.0 {
        (10.0_f32, 0.42_f32)
    } else if eff_zoom < 8.0 {
        (5.0_f32, 0.22_f32)
    } else {
        (2.0_f32, 0.10_f32)
    };
    for py_i in y0..y1 {
        let py = py_i as f32 + 0.5;
        let row_off = py_i * phys_w;
        for px_i in x0..x1 {
            let px = px_i as f32 + 0.5;
            let dist = (px - cx).hypot(py - cy);
            let cov = (radius - dist + 0.5).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let rgb = if cfg.show_grid_lines {
                let nx = (px - cx) * inv_zr;
                let ny = -(py - cy) * inv_zr;
                let rho2 = (nx * nx + ny * ny).min(0.9999);
                let cos_c = (1.0 - rho2).sqrt();
                let lat_deg = (cos_c * sin_p0 + ny * cos_p0)
                    .clamp(-1.0, 1.0)
                    .asin()
                    .to_degrees();
                let lon_deg = cam_lon + nx.atan2(cos_p0 * cos_c - ny * sin_p0).to_degrees();

                let lat_mod =
                    (lat_deg.abs() % grid_step).min(grid_step - (lat_deg.abs() % grid_step));
                let lon_wrap = lon_deg.rem_euclid(grid_step);
                let lon_mod = lon_wrap.min(grid_step - lon_wrap);
                let lon_scale = lat_deg.to_radians().cos().max(0.2);
                let on_grid =
                    lat_mod < grid_half || (lon_mod * lon_scale < grid_half && lat_deg.abs() < 80.0);
                if on_grid {
                    mix_rgb(colors.ocean_rgb, colors.grid_rgb, 0.20)
                } else {
                    colors.ocean_rgb
                }
            } else {
                colors.ocean_rgb
            };
            blend_premul_bgra(dst_bgra, (row_off + px_i) * 4, rgb, cov);
        }
    }

    // 2. Unified lake-free 50m landmass base (single pass: zero lakes, zero inter-country seams)
    let atlas = world_atlas();
    let lat_pad = if eff_zoom <= 1.15 {
        180.0
    } else {
        (98.0 / eff_zoom).clamp(16.0, 120.0)
    };
    let lon_pad = if eff_zoom <= 1.15 || cam_lat.abs() + lat_pad >= 88.0 {
        180.0
    } else {
        ((115.0 / eff_zoom) / cam_lat.to_radians().cos().max(0.25)).min(180.0)
    };

    let mut land_rings_px: Vec<Vec<(f32, f32)>> = Vec::new();
    if !atlas.land_rings.is_empty() {
        for (ring, &bbox) in atlas.land_rings.iter().zip(atlas.land_ring_bboxes.iter()) {
            if eff_zoom > 1.15 && !bbox_near_camera(bbox, cam_lat, cam_lon, lat_pad, lon_pad) {
                continue;
            }
            if let Some(ppts) = project_ring_hemisphere_clipped(
                ring, sin_p0, cos_p0, cam_lon, cx, cy, zoomed_r, radius,
            ) {
                land_rings_px.push(ppts);
            }
        }
    } else {
        for country in &atlas.countries {
            if eff_zoom > 1.15
                && !bbox_near_camera(country.bbox, cam_lat, cam_lon, lat_pad, lon_pad)
            {
                continue;
            }
            for ring in &country.rings {
                if let Some(ppts) = project_ring_hemisphere_clipped(
                    ring, sin_p0, cos_p0, cam_lon, cx, cy, zoomed_r, radius,
                ) {
                    land_rings_px.push(ppts);
                }
            }
        }
    }
    fill_projected_rings_clipped(
        dst_bgra,
        phys_w,
        phys_h,
        &land_rings_px,
        colors.land_rgb,
        clip,
        x0,
        x1,
        y0,
        y1,
    );

    // 3. Political overlays (GlobeCloseUp only): active-country highlight + national/state borders.
    //    WorldGlobe intentionally skips this entire stage for a pure borderless landmass sphere.
    if cfg.style != OverlayGlobeStyle::WorldGlobe {
        let active_iso = country_iso2
            .or_else(|| target_coords.and_then(|(la, lo)| find_country_iso2_by_coords(la, lo)));

        let mut border_segs: Vec<((f32, f32), (f32, f32))> = Vec::new();
        let mut state_segs: Vec<((f32, f32), (f32, f32))> = Vec::new();

        for country in &atlas.countries {
            if eff_zoom > 1.15
                && !bbox_near_camera(country.bbox, cam_lat, cam_lon, lat_pad, lon_pad)
            {
                continue;
            }

            let is_active = active_iso == Some(country.iso2);
            if is_active {
                let mut active_rings_px: Vec<Vec<(f32, f32)>> = Vec::new();
                for ring in &country.rings {
                    if let Some(ppts) = project_ring_hemisphere_clipped(
                        ring, sin_p0, cos_p0, cam_lon, cx, cy, zoomed_r, radius,
                    ) {
                        active_rings_px.push(ppts);
                    }
                }
                if !active_rings_px.is_empty() {
                    fill_projected_rings_clipped(
                        dst_bgra,
                        phys_w,
                        phys_h,
                        &active_rings_px,
                        colors.highlight_land_rgb,
                        clip,
                        x0,
                        x1,
                        y0,
                        y1,
                    );
                }
            }

            for ring in &country.rings {
                if ring.len() >= 3 {
                    project_polyline_hemisphere_clipped(
                        ring,
                        sin_p0,
                        cos_p0,
                        cam_lon,
                        cx,
                        cy,
                        zoomed_r,
                        radius,
                        &mut border_segs,
                    );
                    let closing = [ring[ring.len() - 1], ring[0]];
                    project_polyline_hemisphere_clipped(
                        &closing,
                        sin_p0,
                        cos_p0,
                        cam_lon,
                        cx,
                        cy,
                        zoomed_r,
                        radius,
                        &mut border_segs,
                    );
                }
            }

            if is_active && cfg.show_state_borders {
                for sline in &country.state_lines {
                    project_polyline_hemisphere_clipped(
                        sline,
                        sin_p0,
                        cos_p0,
                        cam_lon,
                        cx,
                        cy,
                        zoomed_r,
                        radius,
                        &mut state_segs,
                    );
                }
            }
        }

        let state_hw = if eff_zoom < 1.5 {
            (0.30 * ppp).max(0.28)
        } else {
            (0.42 * ppp).max(0.40)
        };
        let state_alpha = if eff_zoom < 1.5 { 0.62 } else { 0.80 };
        for (a, b) in &state_segs {
            draw_aa_segment_clipped(
                dst_bgra,
                phys_w,
                phys_h,
                a.0,
                a.1,
                b.0,
                b.1,
                state_hw,
                colors.state_border_rgb,
                state_alpha,
                clip,
            );
        }

        let nat_hw = if eff_zoom < 1.5 {
            (0.36 * ppp).max(0.34)
        } else {
            (0.58 * ppp).max(0.52)
        };
        let nat_alpha = if eff_zoom < 1.5 { 0.72 } else { 0.90 };
        for (a, b) in &border_segs {
            draw_aa_segment_clipped(
                dst_bgra,
                phys_w,
                phys_h,
                a.0,
                a.1,
                b.0,
                b.1,
                nat_hw,
                colors.border_rgb,
                nat_alpha,
                clip,
            );
        }
    }

    // 4. Crisp solid circular globe rim on top
    for py_i in y0..y1 {
        let py = py_i as f32 + 0.5;
        let row_off = py_i * phys_w;
        for px_i in x0..x1 {
            let px = px_i as f32 + 0.5;
            let dist = (px - cx).hypot(py - cy);
            let outer = (radius - dist + 0.5).clamp(0.0, 1.0);
            let inner = (dist - (radius - rim_thickness) + 0.5).clamp(0.0, 1.0);
            let rim_cov = outer * inner;
            if rim_cov > 0.0 {
                blend_premul_bgra(dst_bgra, (row_off + px_i) * 4, colors.rim_rgb, rim_cov);
            }
        }
    }
}

fn world_globe_camera(
    target_coords: Option<(f32, f32)>,
    custom_zoom: Option<f32>,
) -> (f32, f32, f32) {
    let eff_zoom = custom_zoom.unwrap_or(1.0).clamp(1.0, 12.0);
    if eff_zoom > 1.05 {
        if let Some((lat, lon)) = target_coords {
            return (lat, lon, eff_zoom);
        }
    }
    let (cam_lat, cam_lon) = globe_camera_center(target_coords);
    (cam_lat, cam_lon, eff_zoom)
}

fn paint_country_only_static_bgra(
    dst_bgra: &mut [u8],
    phys_w: usize,
    phys_h: usize,
    ppp: f32,
    globe_rect: egui::Rect,
    target_coords: (f32, f32),
    country: &CountryGeom,
    cfg: GlobeRenderConfig,
    colors: GlobeThemeColors,
) {
    let (cluster_indices, frame) =
        select_country_globe_cluster(country, target_coords, globe_rect, ppp, cfg.custom_zoom);
    let cx = frame.cx;
    let cy = frame.cy;
    let radius = frame.radius;
    let rim_thickness = (1.25 * ppp).max(1.0);
    let zoomed_r = frame.zoomed_radius();
    let inv_zr = 1.0 / zoomed_r;

    let pad = (rim_thickness + 2.0).ceil() as isize;
    let x0 = ((cx - radius).floor() as isize - pad).clamp(0, phys_w as isize) as usize;
    let x1 = ((cx + radius).ceil() as isize + pad).clamp(0, phys_w as isize) as usize;
    let y0 = ((cy - radius).floor() as isize - pad).clamp(0, phys_h as isize) as usize;
    let y1 = ((cy + radius).ceil() as isize + pad).clamp(0, phys_h as isize) as usize;

    let clip = CircleClip {
        cx,
        cy,
        r: (radius - rim_thickness * 0.5).max(2.0),
    };

    // 1. Solid themed circular ocean globe + optional curved spherical latitude/longitude grid
    let (sin_p0, cos_p0) = frame.cam_lat.to_radians().sin_cos();
    let (grid_step, grid_half) = if frame.zoom < 3.2 {
        (10.0_f32, 0.42_f32)
    } else if frame.zoom < 7.5 {
        (5.0_f32, 0.22_f32)
    } else {
        (2.0_f32, 0.10_f32)
    };

    for py_i in y0..y1 {
        let py = py_i as f32 + 0.5;
        let row_off = py_i * phys_w;
        for px_i in x0..x1 {
            let px = px_i as f32 + 0.5;
            let dist = (px - cx).hypot(py - cy);
            let cov = (radius - dist + 0.5).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let rgb = if cfg.show_grid_lines {
                let nx = (px - cx) * inv_zr + frame.center_nx;
                let ny = -(py - cy) * inv_zr + frame.center_ny;
                let rho2 = (nx * nx + ny * ny).min(0.9999);
                let cos_c = (1.0 - rho2).sqrt();
                let lat_deg = (cos_c * sin_p0 + ny * cos_p0)
                    .clamp(-1.0, 1.0)
                    .asin()
                    .to_degrees();
                let lon_deg = frame.cam_lon + nx.atan2(cos_p0 * cos_c - ny * sin_p0).to_degrees();

                let lat_mod = (lat_deg.abs() % grid_step).min(grid_step - (lat_deg.abs() % grid_step));
                let lon_wrap = lon_deg.rem_euclid(grid_step);
                let lon_mod = lon_wrap.min(grid_step - lon_wrap);
                let lon_scale = lat_deg.to_radians().cos().max(0.2);
                let on_grid =
                    lat_mod < grid_half || (lon_mod * lon_scale < grid_half && lat_deg.abs() < 80.0);
                if on_grid {
                    mix_rgb(colors.ocean_rgb, colors.grid_rgb, 0.22)
                } else {
                    colors.ocean_rgb
                }
            } else {
                colors.ocean_rgb
            };
            blend_premul_bgra(dst_bgra, (row_off + px_i) * 4, rgb, cov);
        }
    }

    // 2. Project ONLY this country's cluster rings symmetrically centered onto the curved 3D globe
    let mut rings_px: Vec<Vec<(f32, f32)>> = Vec::with_capacity(cluster_indices.len());
    for &idx in &cluster_indices {
        let ring = &country.rings[idx];
        let ppts: Vec<(f32, f32)> = ring
            .iter()
            .filter_map(|&(lon, lat)| frame.project(lon, lat))
            .collect();
        if ppts.len() >= 3 {
            rings_px.push(ppts);
        }
    }

    fill_projected_rings_clipped(
        dst_bgra,
        phys_w,
        phys_h,
        &rings_px,
        colors.highlight_land_rgb,
        clip,
        x0,
        x1,
        y0,
        y1,
    );

    // 3. Draw curved internal state/province/prefecture border lines on the 3D globe surface
    if cfg.show_state_borders {
        let (bx0, by0, bx1, by1) = frame.cluster_bbox;
        let state_hw = (0.44 * ppp).max(0.4);
        for sline in &country.state_lines {
            let in_cluster = sline.iter().any(|&(lon, lat)| {
                lon >= bx0 - 0.5 && lon <= bx1 + 0.5 && lat >= by0 - 0.5 && lat <= by1 + 0.5
            });
            if !in_cluster {
                continue;
            }
            let ppts: Vec<(f32, f32)> = sline
                .iter()
                .filter_map(|&(lon, lat)| frame.project(lon, lat))
                .collect();
            for seg in ppts.windows(2) {
                draw_aa_segment_clipped(
                    dst_bgra,
                    phys_w,
                    phys_h,
                    seg[0].0,
                    seg[0].1,
                    seg[1].0,
                    seg[1].1,
                    state_hw,
                    colors.state_border_rgb,
                    0.85,
                    clip,
                );
            }
        }
    }

    // 4. Crisp curved outer national border outline around the country silhouette
    let out_hw = (0.58 * ppp).max(0.5);
    let outline_rgb = mix_rgb(colors.highlight_land_rgb, colors.rim_rgb, 0.45);
    for ring in &rings_px {
        let n = ring.len();
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            draw_aa_segment_clipped(
                dst_bgra,
                phys_w,
                phys_h,
                a.0,
                a.1,
                b.0,
                b.1,
                out_hw,
                outline_rgb,
                0.90,
                clip,
            );
        }
    }

    // 5. Crisp circular 3D globe border rim
    for py_i in y0..y1 {
        let py = py_i as f32 + 0.5;
        let row_off = py_i * phys_w;
        for px_i in x0..x1 {
            let px = px_i as f32 + 0.5;
            let dist = (px - cx).hypot(py - cy);
            let outer = (radius - dist + 0.5).clamp(0.0, 1.0);
            let inner = (dist - (radius - rim_thickness) + 0.5).clamp(0.0, 1.0);
            let rim_cov = outer * inner;
            if rim_cov > 0.0 {
                blend_premul_bgra(dst_bgra, (row_off + px_i) * 4, colors.rim_rgb, rim_cov);
            }
        }
    }
}

/// Pre-bakes the static, solid-color themed map (`WorldGlobe`, `GlobeCloseUp`, or `CountryOnly`)
/// once into a cached premultiplied BGRA card buffer. Zero textures, zero external APIs.
pub fn paint_static_globe_bgra(
    dst_bgra: &mut [u8],
    phys_w: usize,
    phys_h: usize,
    ppp: f32,
    globe_rect: egui::Rect,
    target_coords: Option<(f32, f32)>,
    country_iso2: Option<[u8; 2]>,
    cfg: GlobeRenderConfig,
    colors: GlobeThemeColors,
) {
    let expected = phys_w.saturating_mul(phys_h).saturating_mul(4);
    if phys_w == 0 || phys_h == 0 || dst_bgra.len() < expected {
        return;
    }

    match (cfg.style, target_coords) {
        (OverlayGlobeStyle::CountryOnly, Some(coords)) => {
            if let Some(country) = find_country_for_style(country_iso2, Some(coords)) {
                paint_country_only_static_bgra(
                    dst_bgra, phys_w, phys_h, ppp, globe_rect, coords, country, cfg, colors,
                );
                return;
            }
            let eff_zoom = cfg.custom_zoom.unwrap_or(CLOSEUP_ZOOM);
            paint_vector_sphere_static_bgra(
                dst_bgra,
                phys_w,
                phys_h,
                ppp,
                globe_rect,
                coords.0,
                coords.1,
                eff_zoom,
                Some(coords),
                country_iso2,
                cfg,
                colors,
            );
        }
        (OverlayGlobeStyle::GlobeCloseUp, Some(coords)) => {
            let eff_zoom = cfg.custom_zoom.unwrap_or(CLOSEUP_ZOOM);
            paint_vector_sphere_static_bgra(
                dst_bgra,
                phys_w,
                phys_h,
                ppp,
                globe_rect,
                coords.0,
                coords.1,
                eff_zoom,
                Some(coords),
                country_iso2,
                cfg,
                colors,
            );
        }
        _ => {
            // WorldGlobe renders the borderless, lake-free unified 50m land silhouettes;
            // GlobeCloseUp layers active-country highlight and borders onto the exact same base.
            let (cam_lat, cam_lon, eff_zoom) =
                world_globe_camera(target_coords, cfg.custom_zoom);
            paint_vector_sphere_static_bgra(
                dst_bgra,
                phys_w,
                phys_h,
                ppp,
                globe_rect,
                cam_lat,
                cam_lon,
                eff_zoom,
                target_coords,
                country_iso2,
                cfg,
                colors,
            );
        }
    }
}

/// Fast per-frame dirty-rect compositor (`< 0.05 ms/frame`) that restores ONLY the map bounding
/// box from `base_bgra` and composites the constantly animated glowing location dot + staggered
/// radar rings at `anim_secs` for any `GlobeRenderConfig`.
pub fn paint_globe_beacon_bgra(
    base_bgra: &[u8],
    dst_bgra: &mut [u8],
    phys_w: usize,
    phys_h: usize,
    ppp: f32,
    globe_rect: egui::Rect,
    target_coords: Option<(f32, f32)>,
    country_iso2: Option<[u8; 2]>,
    cfg: GlobeRenderConfig,
    colors: GlobeThemeColors,
    anim_secs: f32,
) {
    let expected = phys_w.saturating_mul(phys_h).saturating_mul(4);
    if phys_w == 0 || phys_h == 0 || base_bgra.len() < expected || dst_bgra.len() < expected {
        return;
    }

    let cx = globe_rect.center().x * ppp;
    let cy = globe_rect.center().y * ppp;
    let radius = (globe_rect.width().min(globe_rect.height()) * 0.5 - 2.0).max(6.0) * ppp;

    let pad = (2.5 * ppp).ceil() as isize + 1;
    let x0 = ((globe_rect.min.x * ppp).floor() as isize - pad).clamp(0, phys_w as isize) as usize;
    let x1 = ((globe_rect.max.x * ppp).ceil() as isize + pad).clamp(0, phys_w as isize) as usize;
    let y0 = ((globe_rect.min.y * ppp).floor() as isize - pad).clamp(0, phys_h as isize) as usize;
    let y1 = ((globe_rect.max.y * ppp).ceil() as isize + pad).clamp(0, phys_h as isize) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    // 1. Restore only the map bounding box from the cached static map base buffer.
    for y in y0..y1 {
        let row_start = (y * phys_w + x0) * 4;
        let row_end = (y * phys_w + x1) * 4;
        dst_bgra[row_start..row_end].copy_from_slice(&base_bgra[row_start..row_end]);
    }

    let t = anim_secs.max(0.0) * cfg.pulse_speed.clamp(0.4, 2.5);
    let b_scale = cfg.beacon_scale.clamp(0.7, 1.6);

    // All 3 styles render inside the unified circular 3D globe lens; resolve projected beacon pos.
    let clip_shape = CircleClip {
        cx,
        cy,
        r: (radius - 0.8 * ppp).max(2.0),
    };
    let dot_pos_opt = match (cfg.style, target_coords) {
        (OverlayGlobeStyle::CountryOnly, Some((lat, lon))) => {
            if let Some(country) = find_country_for_style(country_iso2, Some((lat, lon))) {
                let (_, frame) = select_country_globe_cluster(
                    country,
                    (lat, lon),
                    globe_rect,
                    ppp,
                    cfg.custom_zoom,
                );
                frame.project(lon, lat).or(Some((cx, cy)))
            } else {
                Some((cx, cy))
            }
        }
        (OverlayGlobeStyle::GlobeCloseUp, Some(_)) => Some((cx, cy)),
        (OverlayGlobeStyle::WorldGlobe, Some(_))
            if cfg.custom_zoom.map_or(false, |z| z > 1.05) =>
        {
            Some((cx, cy))
        }
        (_, Some((lat, lon))) => {
            let (cam_lat, cam_lon, eff_zoom) =
                world_globe_camera(Some((lat, lon)), cfg.custom_zoom);
            let zr = radius * eff_zoom;
            project_lat_lon_to_globe(lat, lon, cam_lat, cam_lon)
                .map(|(nx, ny)| (cx + nx * zr, cy - ny * zr))
        }
        (_, None) => None,
    };

    if let Some((dot_x, dot_y)) = dot_pos_opt {
        let breath = 0.5 + 0.5 * (t * TAU / 1.5).sin();
        let glow_radius = (7.0 + 3.5 * breath) * ppp * b_scale;
        let ring_cycle = 1.65_f32;
        let p0 = (t / ring_cycle).fract();
        let p1 = ((t / ring_cycle) + 0.5).fract();
        let ring0_r = (2.6 + p0 * 11.2) * ppp * b_scale;
        let ring0_a = (1.0 - p0).powi(2) * 0.78;
        let ring1_r = (2.6 + p1 * 11.2) * ppp * b_scale;
        let ring1_a = (1.0 - p1).powi(2) * 0.78;
        let ring_half_w = (0.95 * ppp).max(0.75);

        let dark_ring_r = 3.35 * ppp * b_scale;
        let core_r = 2.55 * ppp * b_scale;
        let hot_r = 1.25 * ppp * b_scale;
        let max_effect_r = (14.5 * ppp * b_scale).max(glow_radius + 2.0);

        let bx0 = ((dot_x - max_effect_r).floor() as isize).clamp(x0 as isize, x1 as isize) as usize;
        let bx1 = ((dot_x + max_effect_r).ceil() as isize).clamp(x0 as isize, x1 as isize) as usize;
        let by0 = ((dot_y - max_effect_r).floor() as isize).clamp(y0 as isize, y1 as isize) as usize;
        let by1 = ((dot_y + max_effect_r).ceil() as isize).clamp(y0 as isize, y1 as isize) as usize;

        let white_core = mix_rgb(colors.beacon_rgb, [255, 255, 255], 0.82);

        for py_i in by0..by1 {
            let py = py_i as f32 + 0.5;
            let row_off = py_i * phys_w;
            for px_i in bx0..bx1 {
                let px = px_i as f32 + 0.5;
                let clip_cov = clip_shape.coverage(px, py);
                if clip_cov <= 0.0 {
                    continue;
                }
                let d = (px - dot_x).hypot(py - dot_y);
                if d > max_effect_r {
                    continue;
                }

                let base = (row_off + px_i) * 4;

                if d < glow_radius {
                    let norm = d / glow_radius;
                    let falloff = (1.0 - norm).powi(2);
                    let glow_a = falloff * (0.34 + 0.24 * breath) * clip_cov;
                    blend_premul_bgra(dst_bgra, base, colors.beacon_rgb, glow_a);
                }

                let d0 = (d - ring0_r).abs();
                if d0 < ring_half_w + 0.7 {
                    let cov = ((ring_half_w + 0.5 - d0) / 1.0).clamp(0.0, 1.0);
                    blend_premul_bgra(dst_bgra, base, colors.beacon_rgb, cov * ring0_a * clip_cov);
                }
                let d1 = (d - ring1_r).abs();
                if d1 < ring_half_w + 0.7 {
                    let cov = ((ring_half_w + 0.5 - d1) / 1.0).clamp(0.0, 1.0);
                    blend_premul_bgra(dst_bgra, base, colors.beacon_rgb, cov * ring1_a * clip_cov);
                }

                if d < dark_ring_r + 0.6 {
                    let cov = (dark_ring_r - d + 0.5).clamp(0.0, 1.0);
                    blend_premul_bgra(dst_bgra, base, colors.ocean_rgb, cov * 0.85 * clip_cov);
                }

                if d < core_r + 0.6 {
                    let cov = (core_r - d + 0.5).clamp(0.0, 1.0);
                    blend_premul_bgra(dst_bgra, base, colors.beacon_rgb, cov * clip_cov);
                }
                if d < hot_r + 0.6 {
                    let cov = (hot_r - d + 0.5).clamp(0.0, 1.0);
                    blend_premul_bgra(
                        dst_bgra,
                        base,
                        white_core,
                        cov * (0.82 + 0.18 * breath) * clip_cov,
                    );
                }
            }
        }
    } else {
        // Unresolved / global anycast fallback: subtle animated scanning meridian arc (no fake pin)
        let sweep_phase = (t / 2.2).fract();
        let sweep_nx = (sweep_phase * 2.0 - 1.0) * 0.85;
        let band_w = 0.14_f32;
        let inv_r = 1.0 / radius;

        for py_i in y0..y1 {
            let py = py_i as f32 + 0.5;
            let row_off = py_i * phys_w;
            for px_i in x0..x1 {
                let px = px_i as f32 + 0.5;
                let clip_cov = clip_shape.coverage(px, py);
                if clip_cov <= 0.0 {
                    continue;
                }
                let nx = (px - cx) * inv_r;
                let dist_band = (nx - sweep_nx).abs();
                if dist_band < band_w {
                    let alpha = (1.0 - dist_band / band_w).powi(2) * 0.28 * clip_cov;
                    blend_premul_bgra(dst_bgra, (row_off + px_i) * 4, colors.beacon_rgb, alpha);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiTheme;

    #[test]
    fn test_world_borders_atlas_decodes_cleanly_with_states_worldwide() {
        let atlas = world_atlas();
        assert!(
            atlas.countries.len() >= 200,
            "Expected >= 200 countries, got {}",
            atlas.countries.len()
        );
        for code in [b"US", b"PH", b"DE", b"JP", b"GB", b"BR", b"CA", b"AU", b"FR"] {
            let c = atlas
                .countries
                .iter()
                .find(|c| &c.iso2 == code)
                .unwrap_or_else(|| panic!("Missing country {:?}", std::str::from_utf8(code)));
            assert!(!c.rings.is_empty());
            assert!(
                !c.state_lines.is_empty(),
                "Expected internal state/province borders for {:?}",
                std::str::from_utf8(code)
            );
        }
    }

    #[test]
    fn test_resolve_banner_coordinates_and_iso2_across_formats() {
        let la = resolve_banner_coordinates(
            "United States, Los Angeles, California (Roblox)",
            "128.116.63.1",
        )
        .expect("Los Angeles must resolve");
        assert!((la.0 - 34.05).abs() < 1.0 && (la.1 - (-118.24)).abs() < 1.0);
        assert_eq!(
            resolve_banner_country_iso2(
                "United States, Los Angeles, California (Roblox)",
                "128.116.63.1",
                Some(la)
            ),
            Some(*b"US")
        );

        let manila = resolve_banner_coordinates(
            "Philippines, Manila, National Capital Region (Roblox)",
            "128.116.33.33",
        )
        .expect("Manila must resolve");
        assert_eq!(
            resolve_banner_country_iso2(
                "Philippines, Manila, National Capital Region (Roblox)",
                "128.116.33.33",
                Some(manila)
            ),
            Some(*b"PH")
        );

        // Coordinate-only point-in-country fallback when banner omits country name
        assert_eq!(
            resolve_banner_country_iso2("Frankfurt", "[Hidden]", Some((50.11, 8.68))),
            Some(*b"DE")
        );

        // Unresolved placeholders must return None (never fabricate a pin!)
        assert_eq!(
            resolve_banner_coordinates("Roblox Global Network (Roblox)", "203.0.113.10"),
            None
        );
        assert_eq!(
            resolve_banner_coordinates("Roblox Edge Anycast (Roblox)", "128.116.64.10"),
            None
        );
    }

    #[test]
    fn test_land_mask_sanity_checks_major_continents_and_oceans() {
        assert!(is_land_at(34.05, -118.24), "Los Angeles should be land");
        assert!(is_land_at(51.51, -0.13), "London should be land");
        assert!(is_land_at(50.11, 8.68), "Frankfurt should be land");
        assert!(is_land_at(35.68, 139.65), "Tokyo should be land");
        assert!(is_land_at(14.60, 120.98), "Manila should be land");
        assert!(is_land_at(-23.55, -46.63), "Sao Paulo should be land");
        assert!(is_land_at(-33.87, 151.21), "Sydney should be land");
        assert!(!is_land_at(0.0, -150.0), "Mid-Pacific should be ocean");
        assert!(!is_land_at(25.0, -45.0), "Mid-Atlantic should be ocean");
    }

    #[test]
    fn test_globe_theme_colors_adapt_to_all_themes_and_high_ping() {
        let midnight =
            GlobeThemeColors::from_palette(&ThemePalette::for_theme(UiTheme::OxideMidnight), false);
        let sakura =
            GlobeThemeColors::from_palette(&ThemePalette::for_theme(UiTheme::JapaneseSakura), false);
        let high_ping =
            GlobeThemeColors::from_palette(&ThemePalette::for_theme(UiTheme::OxideMidnight), true);

        assert_ne!(midnight.beacon_rgb, sakura.beacon_rgb);
        assert_ne!(midnight.ocean_rgb, sakura.ocean_rgb);
        assert!(high_ping.beacon_rgb[0] > 230 && high_ping.beacon_rgb[1] < 100);
        for theme in [
            UiTheme::OxideMidnight,
            UiTheme::JapaneseSakura,
            UiTheme::NordicAurora,
            UiTheme::ObsidianGold,
        ] {
            let c = GlobeThemeColors::from_palette(&ThemePalette::for_theme(theme), false);
            assert!((luma(c.land_rgb) - luma(c.ocean_rgb)).abs() >= 24.0);
        }
    }

    #[test]
    fn test_all_three_globe_styles_render_distinctly_animate_and_preserve_premultiplied_alpha() {
        let w = 120usize;
        let h = 100usize;
        let globe_rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(62.0, 62.0));
        let colors =
            GlobeThemeColors::from_palette(&ThemePalette::for_theme(UiTheme::OxideMidnight), false);
        let coords = Some((34.05, -118.24));
        let iso = Some(*b"US");

        let mut static_frames = Vec::new();
        for style in OverlayGlobeStyle::all() {
            let cfg = GlobeRenderConfig {
                style: *style,
                ..Default::default()
            };
            let mut base = vec![0u8; w * h * 4];
            for px in base.chunks_exact_mut(4) {
                px.copy_from_slice(&[24, 18, 16, 230]);
            }
            paint_static_globe_bgra(&mut base, w, h, 1.0, globe_rect, coords, iso, cfg, colors);

            let mut frame_a = base.clone();
            let mut frame_b = base.clone();
            paint_globe_beacon_bgra(
                &base, &mut frame_a, w, h, 1.0, globe_rect, coords, iso, cfg, colors, 0.10,
            );
            paint_globe_beacon_bgra(
                &base, &mut frame_b, w, h, 1.0, globe_rect, coords, iso, cfg, colors, 0.65,
            );

            assert_ne!(frame_a, frame_b, "Style {:?} beacon must animate across time", style);
            for y in 0..h {
                let start = (y * w + 85) * 4;
                let end = (y * w + w) * 4;
                assert_eq!(&frame_a[start..end], &base[start..end]);
            }
            for px in frame_a.chunks_exact(4).chain(frame_b.chunks_exact(4)) {
                assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
            }
            static_frames.push(base);
        }

        // All 3 styles must render visually distinct static maps
        assert_ne!(static_frames[0], static_frames[1]);
        assert_ne!(static_frames[1], static_frames[2]);
        assert_ne!(static_frames[0], static_frames[2]);
    }

    fn is_in_land_rings(atlas: &WorldBordersAtlas, lat: f32, lon: f32) -> bool {
        atlas
            .land_rings
            .iter()
            .zip(atlas.land_ring_bboxes.iter())
            .any(|(ring, &(x0, y0, x1, y1))| {
                lon >= x0 && lon <= x1 && lat >= y0 && lat <= y1 && point_in_ring(lon, lat, ring)
            })
    }

    #[test]
    fn test_land_rings_exclude_all_major_inland_lakes_and_preserve_oceans_and_islands() {
        let atlas = world_atlas();
        assert!(
            atlas.land_rings.len() >= 400,
            "Expected >= 400 unified 50m land rings, got {}",
            atlas.land_rings.len()
        );
        assert_eq!(atlas.land_rings.len(), atlas.land_ring_bboxes.len());

        // Major inland lakes & endorheic seas must all be solid land (zero lake voids).
        for (name, lat, lon) in [
            ("Lake Superior", 47.7, -87.5),
            ("Lake Michigan", 44.0, -87.0),
            ("Lake Huron", 44.8, -82.4),
            ("Lake Erie", 42.2, -81.2),
            ("Lake Ontario", 43.6, -77.9),
            ("Caspian Sea center", 42.0, 50.0),
            ("Caspian Sea north", 44.5, 50.0),
            ("Caspian Sea south", 39.5, 51.0),
            ("Lake Victoria center", -1.0, 33.0),
            ("Lake Victoria north", -0.5, 33.0),
            ("Lake Victoria south", -1.8, 33.0),
            ("Lake Tanganyika", -6.0, 29.6),
            ("Lake Malawi", -12.0, 34.5),
            ("Lake Baikal", 53.5, 108.0),
            ("Aral Sea", 45.2, 59.8),
            ("Great Bear Lake", 66.0, -121.0),
            ("Great Slave Lake", 61.5, -114.0),
            ("Lake Winnipeg", 52.0, -97.5),
        ] {
            assert!(
                is_in_land_rings(atlas, lat, lon),
                "{} ({}, {}) must be covered as solid land in land_rings",
                name,
                lat,
                lon
            );
        }

        // Major continents & crisp islands must remain solid land.
        for (name, lat, lon) in [
            ("Greenland", 72.0, -40.0),
            ("Great Britain", 53.0, -1.5),
            ("Ireland", 53.2, -8.0),
            ("Iceland", 65.0, -18.5),
            ("Japan Honshu", 36.2, 138.5),
            ("Philippines Luzon", 15.5, 121.0),
            ("Madagascar", -19.0, 46.5),
            ("New Zealand South", -43.5, 170.5),
            ("Cuba", 22.0, -79.5),
            ("Sri Lanka", 7.8, 80.7),
            ("Taiwan", 23.7, 121.0),
            ("Singapore", 1.35, 103.82),
        ] {
            assert!(
                is_in_land_rings(atlas, lat, lon),
                "Island {} ({}, {}) must be present in land_rings",
                name,
                lat,
                lon
            );
        }

        // Real oceans & marine seas must remain open water.
        for (name, lat, lon) in [
            ("Mid-Pacific", 0.0, -150.0),
            ("Mid-Atlantic", 25.0, -45.0),
            ("Indian Ocean", -20.0, 80.0),
            ("Mediterranean Sea", 35.5, 18.0),
            ("Black Sea", 43.2, 34.0),
        ] {
            assert!(
                !is_in_land_rings(atlas, lat, lon),
                "Ocean/sea {} ({}, {}) must remain water",
                name,
                lat,
                lon
            );
        }
    }

    #[test]
    fn test_world_globe_is_borderless_uniform_land_while_closeup_and_country_render_borders_lakefree()
    {
        let w = 160usize;
        let h = 160usize;
        let globe_rect = egui::Rect::from_min_size(egui::pos2(8.0, 8.0), egui::vec2(144.0, 144.0));
        let cx = 80.0_f32;
        let cy = 80.0_f32;
        let radius = 70.0_f32;

        // Distinct sentinel channels so any leaked border, state line, or highlight tint is caught.
        let sentinel = GlobeThemeColors {
            ocean_rgb: [16, 28, 48],
            land_rgb: [72, 108, 148],
            highlight_land_rgb: [240, 210, 40],
            border_rgb: [240, 30, 30],
            state_border_rgb: [30, 230, 60],
            grid_rgb: [120, 140, 180],
            rim_rgb: [200, 200, 220],
            beacon_rgb: [255, 120, 200],
        };

        let make_canvas = || {
            let mut buf = vec![0u8; w * h * 4];
            for px in buf.chunks_exact_mut(4) {
                px.copy_from_slice(&[12, 12, 12, 255]);
            }
            buf
        };
        let sample_rgb = |buf: &[u8], x: usize, y: usize| -> [u8; 3] {
            let idx = (y * w + x) * 4;
            [buf[idx + 2], buf[idx + 1], buf[idx]]
        };
        let rgb_close = |a: [u8; 3], b: [u8; 3], tol: i16| -> bool {
            (a[0] as i16 - b[0] as i16).abs() <= tol
                && (a[1] as i16 - b[1] as i16).abs() <= tol
                && (a[2] as i16 - b[2] as i16).abs() <= tol
        };

        // 1. WorldGlobe: bit-for-bit identical with/without active country & state borders,
        //    strictly uniform land_rgb on ocean_rgb with ZERO borders/highlights/lakes.
        let chicago = Some((41.88, -87.63));
        let mut wg_a = make_canvas();
        let mut wg_b = make_canvas();
        paint_static_globe_bgra(
            &mut wg_a,
            w,
            h,
            1.0,
            globe_rect,
            chicago,
            Some(*b"US"),
            GlobeRenderConfig {
                style: OverlayGlobeStyle::WorldGlobe,
                show_state_borders: true,
                show_grid_lines: false,
                ..Default::default()
            },
            sentinel,
        );
        paint_static_globe_bgra(
            &mut wg_b,
            w,
            h,
            1.0,
            globe_rect,
            chicago,
            None,
            GlobeRenderConfig {
                style: OverlayGlobeStyle::WorldGlobe,
                show_state_borders: false,
                show_grid_lines: false,
                ..Default::default()
            },
            sentinel,
        );
        assert_eq!(
            wg_a, wg_b,
            "WorldGlobe must ignore country highlight and state borders"
        );

        let mut wg_land_px = 0usize;
        let mut wg_ocean_px = 0usize;
        for py_i in 0..h {
            let py = py_i as f32 + 0.5;
            for px_i in 0..w {
                let px = px_i as f32 + 0.5;
                if (px - cx).hypot(py - cy) >= radius - 3.5 {
                    continue;
                }
                let rgb = sample_rgb(&wg_a, px_i, py_i);
                assert!(
                    rgb[0] <= 76 && rgb[1] <= 112,
                    "WorldGlobe drew unexpected non-land/non-ocean color {:?} at ({}, {})",
                    rgb,
                    px_i,
                    py_i
                );
                if rgb_close(rgb, sentinel.land_rgb, 2) {
                    wg_land_px += 1;
                } else if rgb_close(rgb, sentinel.ocean_rgb, 2) {
                    wg_ocean_px += 1;
                }
            }
        }
        assert!(wg_land_px > 1000 && wg_ocean_px > 1000);

        // Lake Michigan on WorldGlobe must be exact solid land_rgb.
        let (wg_lat, wg_lon, wg_zoom) = world_globe_camera(chicago, None);
        let (lm_nx, lm_ny) = project_lat_lon_to_globe(44.0, -87.0, wg_lat, wg_lon).unwrap();
        let lm_px = (cx + lm_nx * radius * wg_zoom).floor() as usize;
        let lm_py = (cy - lm_ny * radius * wg_zoom).floor() as usize;
        assert!(rgb_close(sample_rgb(&wg_a, lm_px, lm_py), sentinel.land_rgb, 3));

        // 2. GlobeCloseUp: renders active highlight, national borders, state lines, and zero lakes.
        let mut cu_on = make_canvas();
        let mut cu_off = make_canvas();
        paint_static_globe_bgra(
            &mut cu_on,
            w,
            h,
            1.0,
            globe_rect,
            chicago,
            Some(*b"US"),
            GlobeRenderConfig {
                style: OverlayGlobeStyle::GlobeCloseUp,
                show_state_borders: true,
                show_grid_lines: false,
                ..Default::default()
            },
            sentinel,
        );
        paint_static_globe_bgra(
            &mut cu_off,
            w,
            h,
            1.0,
            globe_rect,
            chicago,
            Some(*b"US"),
            GlobeRenderConfig {
                style: OverlayGlobeStyle::GlobeCloseUp,
                show_state_borders: false,
                show_grid_lines: false,
                ..Default::default()
            },
            sentinel,
        );
        assert_ne!(cu_on, cu_off, "GlobeCloseUp must draw state borders when enabled");

        let mut cu_hi_px = 0usize;
        let mut cu_border_px = 0usize;
        let mut cu_state_px = 0usize;
        for py_i in 0..h {
            let py = py_i as f32 + 0.5;
            for px_i in 0..w {
                let px = px_i as f32 + 0.5;
                if (px - cx).hypot(py - cy) >= radius - 3.5 {
                    continue;
                }
                let rgb = sample_rgb(&cu_on, px_i, py_i);
                if rgb_close(rgb, sentinel.highlight_land_rgb, 6) {
                    cu_hi_px += 1;
                } else if rgb[0] > 170 && rgb[1] < 110 && rgb[2] < 110 {
                    cu_border_px += 1;
                } else if rgb[1] > 180 && rgb[0] < 160 {
                    cu_state_px += 1;
                }
            }
        }
        assert!(cu_hi_px > 500, "GlobeCloseUp must fill active country highlight");
        assert!(cu_border_px > 20, "GlobeCloseUp must draw national borders");
        assert!(cu_state_px > 20, "GlobeCloseUp must draw state borders");

        // Caspian Sea and Lake Victoria must be solid land_rgb on GlobeCloseUp (zero ocean void).
        for (label, target_lat, target_lon, probe_lat, probe_lon) in [
            ("Caspian Sea", 42.0_f32, 50.0_f32, 42.0_f32, 50.0_f32),
            ("Lake Victoria north", -1.0_f32, 33.0_f32, -0.5_f32, 33.0_f32),
            ("Lake Victoria south", -1.0_f32, 33.0_f32, -1.8_f32, 33.0_f32),
        ] {
            let mut buf = make_canvas();
            paint_static_globe_bgra(
                &mut buf,
                w,
                h,
                1.0,
                globe_rect,
                Some((target_lat, target_lon)),
                None,
                GlobeRenderConfig {
                    style: OverlayGlobeStyle::GlobeCloseUp,
                    show_state_borders: false,
                    show_grid_lines: false,
                    ..Default::default()
                },
                sentinel,
            );
            let (nx, ny) =
                project_lat_lon_to_globe(probe_lat, probe_lon, target_lat, target_lon).unwrap();
            let px = (cx + nx * radius * CLOSEUP_ZOOM).floor() as usize;
            let py = (cy - ny * radius * CLOSEUP_ZOOM).floor() as usize;
            let got = sample_rgb(&buf, px, py);
            assert!(
                !rgb_close(got, sentinel.ocean_rgb, 10),
                "{} rendered as ocean {:?} on GlobeCloseUp",
                label,
                got
            );
        }

        // 3. CountryOnly: renders active country highlight + state lines with zero inland lake holes.
        let mut co_on = make_canvas();
        let mut co_off = make_canvas();
        paint_static_globe_bgra(
            &mut co_on,
            w,
            h,
            1.0,
            globe_rect,
            chicago,
            Some(*b"US"),
            GlobeRenderConfig {
                style: OverlayGlobeStyle::CountryOnly,
                show_state_borders: true,
                show_grid_lines: false,
                ..Default::default()
            },
            sentinel,
        );
        paint_static_globe_bgra(
            &mut co_off,
            w,
            h,
            1.0,
            globe_rect,
            chicago,
            Some(*b"US"),
            GlobeRenderConfig {
                style: OverlayGlobeStyle::CountryOnly,
                show_state_borders: false,
                show_grid_lines: false,
                ..Default::default()
            },
            sentinel,
        );
        assert_ne!(co_on, co_off, "CountryOnly must draw state borders when enabled");

        let us_country = find_country_for_style(Some(*b"US"), chicago).expect("US in atlas");
        let (_, us_frame) =
            select_country_globe_cluster(us_country, chicago.unwrap(), globe_rect, 1.0, None);
        let (mi_x, mi_y) = us_frame.project(-86.8, 44.0).expect("Lake Michigan projects");
        let mi_rgb = sample_rgb(&co_off, mi_x.floor() as usize, mi_y.floor() as usize);
        assert!(
            rgb_close(mi_rgb, sentinel.highlight_land_rgb, 6),
            "Lake Michigan must be solid land in CountryOnly US, got {:?}",
            mi_rgb
        );

        let nairobi = (-1.29_f32, 36.82_f32);
        let mut ke_off = make_canvas();
        paint_static_globe_bgra(
            &mut ke_off,
            w,
            h,
            1.0,
            globe_rect,
            Some(nairobi),
            Some(*b"KE"),
            GlobeRenderConfig {
                style: OverlayGlobeStyle::CountryOnly,
                show_state_borders: false,
                show_grid_lines: false,
                ..Default::default()
            },
            sentinel,
        );
        let ke_country = find_country_for_style(Some(*b"KE"), Some(nairobi)).expect("KE in atlas");
        let (_, ke_frame) =
            select_country_globe_cluster(ke_country, nairobi, globe_rect, 1.0, None);
        let (tk_x, tk_y) = ke_frame.project(36.1, 3.5).expect("Lake Turkana projects");
        let tk_rgb = sample_rgb(&ke_off, tk_x.floor() as usize, tk_y.floor() as usize);
        assert!(
            rgb_close(tk_rgb, sentinel.highlight_land_rgb, 6),
            "Lake Turkana must be solid land in CountryOnly KE, got {:?}",
            tk_rgb
        );
    }

    #[test]
    fn test_dump_globe_styles_lakefree_proof_png() {
        let Ok(raw_env) = std::env::var("OXIDESTRAP_DUMP_GLOBE_PROOF") else {
            return;
        };
        let trimmed = raw_env.trim();
        if trimmed.is_empty() || trimmed == "0" || trimmed.eq_ignore_ascii_case("false") {
            return;
        }
        let out_path = if trimmed.to_ascii_lowercase().ends_with(".png") {
            std::path::PathBuf::from(trimmed)
        } else if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") {
            std::path::PathBuf::from("globe_styles_lakefree_proof.png")
        } else {
            std::path::PathBuf::from(trimmed).join("globe_styles_lakefree_proof.png")
        };
        if let Some(parent) = out_path.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }

        // 3x3 comparison PNG:
        // Rows = North America/Great Lakes (Chicago), Europe/Caspian (Frankfurt), East Africa/Lake Victoria (Nairobi)
        // Cols = World Globe, Globe Close-Up, Country & States
        let rows: [((f32, f32), [u8; 2]); 3] = [
            ((41.88, -87.63), *b"US"),
            ((50.11, 8.68), *b"DE"),
            ((-1.29, 36.82), *b"KE"),
        ];
        let cols: [OverlayGlobeStyle; 3] = [
            OverlayGlobeStyle::WorldGlobe,
            OverlayGlobeStyle::GlobeCloseUp,
            OverlayGlobeStyle::CountryOnly,
        ];

        let ppp = 2.0_f32;
        let cell_logical = 110.0_f32;
        let pad_logical = 8.0_f32;
        let cell_px = (cell_logical * ppp) as usize;
        let pad_px = (pad_logical * ppp) as usize;
        let total_w = pad_px * 4 + cell_px * 3;
        let total_h = pad_px * 4 + cell_px * 3;

        let colors =
            GlobeThemeColors::from_palette(&ThemePalette::for_theme(UiTheme::OxideMidnight), false);
        let mut bgra = vec![0u8; total_w * total_h * 4];
        for px in bgra.chunks_exact_mut(4) {
            px.copy_from_slice(&[28, 22, 18, 255]);
        }

        for (r_idx, &(coords, iso)) in rows.iter().enumerate() {
            for (c_idx, &style) in cols.iter().enumerate() {
                let ox = pad_logical + c_idx as f32 * (cell_logical + pad_logical);
                let oy = pad_logical + r_idx as f32 * (cell_logical + pad_logical);
                let globe_rect = egui::Rect::from_min_size(
                    egui::pos2(ox + 5.0, oy + 5.0),
                    egui::vec2(cell_logical - 10.0, cell_logical - 10.0),
                );
                let cfg = GlobeRenderConfig {
                    style,
                    show_state_borders: true,
                    show_grid_lines: true,
                    ..Default::default()
                };
                let mut base = bgra.clone();
                paint_static_globe_bgra(
                    &mut base,
                    total_w,
                    total_h,
                    ppp,
                    globe_rect,
                    Some(coords),
                    Some(iso),
                    cfg,
                    colors,
                );
                paint_globe_beacon_bgra(
                    &base,
                    &mut bgra,
                    total_w,
                    total_h,
                    ppp,
                    globe_rect,
                    Some(coords),
                    Some(iso),
                    cfg,
                    colors,
                    0.25,
                );
            }
        }

        let mut rgba = vec![0u8; total_w * total_h * 4];
        for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        let img = image::RgbaImage::from_raw(total_w as u32, total_h as u32, rgba)
            .expect("valid proof RGBA buffer");
        img.save(&out_path)
            .unwrap_or_else(|e| panic!("failed to write {}: {}", out_path.display(), e));
    }
}
