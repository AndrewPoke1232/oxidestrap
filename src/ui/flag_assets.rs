use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};

const FLAGS_ATLAS_ZST: &[u8] = include_bytes!("../../assets/flags_atlas.zst");

struct RawFlagEntry {
    #[allow(dead_code)]
    width: u16,
    #[allow(dead_code)]
    height: u16,
    png_bytes: Vec<u8>,
}

static RAW_FLAGS_MAP: OnceLock<HashMap<String, RawFlagEntry>> = OnceLock::new();
static DECODED_RGBA_CACHE: OnceLock<Mutex<HashMap<String, (u32, u32, Arc<Vec<u8>>)>>> =
    OnceLock::new();

/// Complete offline ISO-3166-1 alpha-2 table (`(iso2, short_name, official_formal_name)`) covering
/// all 250+ nations and territories in `assets/flags_atlas.zst` so any future Roblox server region
/// anywhere on Earth automatically receives its authentic native-ratio flag and formal name.
const COUNTRY_TABLE: &[([u8; 2], &str, &str)] = &[
    (*b"AD", "Andorra", "Principality of Andorra"),
    (*b"AE", "United Arab Emirates", "United Arab Emirates"),
    (*b"AF", "Afghanistan", "Afghanistan"),
    (*b"AG", "Antigua and Barbuda", "Antigua and Barbuda"),
    (*b"AI", "Anguilla", "Anguilla"),
    (*b"AL", "Albania", "Republic of Albania"),
    (*b"AM", "Armenia", "Republic of Armenia"),
    (*b"AO", "Angola", "Republic of Angola"),
    (*b"AQ", "Antarctica", "Antarctica"),
    (*b"AR", "Argentina", "Argentine Republic"),
    (*b"AS", "American Samoa", "Territory of American Samoa"),
    (*b"AT", "Austria", "Republic of Austria"),
    (*b"AU", "Australia", "Commonwealth of Australia"),
    (*b"AW", "Aruba", "Aruba"),
    (*b"AX", "Aland Islands", "Aland Islands"),
    (*b"AZ", "Azerbaijan", "Republic of Azerbaijan"),
    (*b"BA", "Bosnia and Herzegovina", "Bosnia and Herzegovina"),
    (*b"BB", "Barbados", "Barbados"),
    (*b"BD", "Bangladesh", "People's Republic of Bangladesh"),
    (*b"BE", "Belgium", "Kingdom of Belgium"),
    (*b"BF", "Burkina Faso", "Burkina Faso"),
    (*b"BG", "Bulgaria", "Republic of Bulgaria"),
    (*b"BH", "Bahrain", "Kingdom of Bahrain"),
    (*b"BI", "Burundi", "Republic of Burundi"),
    (*b"BJ", "Benin", "Republic of Benin"),
    (*b"BL", "Saint Barthelemy", "Collectivity of Saint Barthelemy"),
    (*b"BM", "Bermuda", "Bermuda"),
    (*b"BN", "Brunei", "Nation of Brunei, the Abode of Peace"),
    (*b"BO", "Bolivia", "Plurinational State of Bolivia"),
    (*b"BQ", "Caribbean Netherlands", "Caribbean Netherlands"),
    (*b"BR", "Brazil", "Federative Republic of Brazil"),
    (*b"BS", "Bahamas", "Commonwealth of The Bahamas"),
    (*b"BT", "Bhutan", "Kingdom of Bhutan"),
    (*b"BV", "Bouvet Island", "Bouvet Island"),
    (*b"BW", "Botswana", "Republic of Botswana"),
    (*b"BY", "Belarus", "Republic of Belarus"),
    (*b"BZ", "Belize", "Belize"),
    (*b"CA", "Canada", "Canada"),
    (*b"CC", "Cocos Islands", "Territory of Cocos (Keeling) Islands"),
    (*b"CD", "DR Congo", "Democratic Republic of the Congo"),
    (*b"CF", "Central African Republic", "Central African Republic"),
    (*b"CG", "Republic of the Congo", "Republic of the Congo"),
    (*b"CH", "Switzerland", "Swiss Confederation"),
    (*b"CI", "Ivory Coast", "Republic of Cote d'Ivoire"),
    (*b"CK", "Cook Islands", "Cook Islands"),
    (*b"CL", "Chile", "Republic of Chile"),
    (*b"CM", "Cameroon", "Republic of Cameroon"),
    (*b"CN", "China", "People's Republic of China"),
    (*b"CO", "Colombia", "Republic of Colombia"),
    (*b"CR", "Costa Rica", "Republic of Costa Rica"),
    (*b"CU", "Cuba", "Republic of Cuba"),
    (*b"CV", "Cabo Verde", "Republic of Cabo Verde"),
    (*b"CW", "Curacao", "Country of Curacao"),
    (*b"CX", "Christmas Island", "Territory of Christmas Island"),
    (*b"CY", "Cyprus", "Republic of Cyprus"),
    (*b"CZ", "Czechia", "Czech Republic"),
    (*b"DE", "Germany", "Federal Republic of Germany"),
    (*b"DJ", "Djibouti", "Republic of Djibouti"),
    (*b"DK", "Denmark", "Kingdom of Denmark"),
    (*b"DM", "Dominica", "Commonwealth of Dominica"),
    (*b"DO", "Dominican Republic", "Dominican Republic"),
    (*b"DZ", "Algeria", "People's Democratic Republic of Algeria"),
    (*b"EC", "Ecuador", "Republic of Ecuador"),
    (*b"EE", "Estonia", "Republic of Estonia"),
    (*b"EG", "Egypt", "Arab Republic of Egypt"),
    (*b"EH", "Western Sahara", "Western Sahara"),
    (*b"ER", "Eritrea", "State of Eritrea"),
    (*b"ES", "Spain", "Kingdom of Spain"),
    (*b"ET", "Ethiopia", "Federal Democratic Republic of Ethiopia"),
    (*b"EU", "European Union", "European Union"),
    (*b"FI", "Finland", "Republic of Finland"),
    (*b"FJ", "Fiji", "Republic of Fiji"),
    (*b"FK", "Falkland Islands", "Falkland Islands"),
    (*b"FM", "Micronesia", "Federated States of Micronesia"),
    (*b"FO", "Faroe Islands", "Faroe Islands"),
    (*b"FR", "France", "French Republic"),
    (*b"GA", "Gabon", "Gabonese Republic"),
    (*b"GB", "United Kingdom", "United Kingdom of Great Britain and Northern Ireland"),
    (*b"GD", "Grenada", "Grenada"),
    (*b"GE", "Georgia", "Georgia"),
    (*b"GF", "French Guiana", "French Guiana"),
    (*b"GG", "Guernsey", "Bailiwick of Guernsey"),
    (*b"GH", "Ghana", "Republic of Ghana"),
    (*b"GI", "Gibraltar", "Gibraltar"),
    (*b"GL", "Greenland", "Greenland"),
    (*b"GM", "Gambia", "Republic of The Gambia"),
    (*b"GN", "Guinea", "Republic of Guinea"),
    (*b"GP", "Guadeloupe", "Guadeloupe"),
    (*b"GQ", "Equatorial Guinea", "Republic of Equatorial Guinea"),
    (*b"GR", "Greece", "Hellenic Republic"),
    (*b"GS", "South Georgia", "South Georgia and the South Sandwich Islands"),
    (*b"GT", "Guatemala", "Republic of Guatemala"),
    (*b"GU", "Guam", "Territory of Guam"),
    (*b"GW", "Guinea-Bissau", "Republic of Guinea-Bissau"),
    (*b"GY", "Guyana", "Co-operative Republic of Guyana"),
    (*b"HK", "Hong Kong", "Hong Kong Special Administrative Region"),
    (*b"HM", "Heard Island", "Heard Island and McDonald Islands"),
    (*b"HN", "Honduras", "Republic of Honduras"),
    (*b"HR", "Croatia", "Republic of Croatia"),
    (*b"HT", "Haiti", "Republic of Haiti"),
    (*b"HU", "Hungary", "Hungary"),
    (*b"ID", "Indonesia", "Republic of Indonesia"),
    (*b"IE", "Ireland", "Ireland"),
    (*b"IL", "Israel", "State of Israel"),
    (*b"IM", "Isle of Man", "Isle of Man"),
    (*b"IN", "India", "Republic of India"),
    (*b"IO", "British Indian Ocean Territory", "British Indian Ocean Territory"),
    (*b"IQ", "Iraq", "Republic of Iraq"),
    (*b"IR", "Iran", "Islamic Republic of Iran"),
    (*b"IS", "Iceland", "Iceland"),
    (*b"IT", "Italy", "Italian Republic"),
    (*b"JE", "Jersey", "Bailiwick of Jersey"),
    (*b"JM", "Jamaica", "Jamaica"),
    (*b"JO", "Jordan", "Hashemite Kingdom of Jordan"),
    (*b"JP", "Japan", "State of Japan"),
    (*b"KE", "Kenya", "Republic of Kenya"),
    (*b"KG", "Kyrgyzstan", "Kyrgyz Republic"),
    (*b"KH", "Cambodia", "Kingdom of Cambodia"),
    (*b"KI", "Kiribati", "Republic of Kiribati"),
    (*b"KM", "Comoros", "Union of the Comoros"),
    (*b"KN", "Saint Kitts and Nevis", "Federation of Saint Christopher and Nevis"),
    (*b"KP", "North Korea", "Democratic People's Republic of Korea"),
    (*b"KR", "South Korea", "Republic of Korea"),
    (*b"KW", "Kuwait", "State of Kuwait"),
    (*b"KY", "Cayman Islands", "Cayman Islands"),
    (*b"KZ", "Kazakhstan", "Republic of Kazakhstan"),
    (*b"LA", "Laos", "Lao People's Democratic Republic"),
    (*b"LB", "Lebanon", "Lebanese Republic"),
    (*b"LC", "Saint Lucia", "Saint Lucia"),
    (*b"LI", "Liechtenstein", "Principality of Liechtenstein"),
    (*b"LK", "Sri Lanka", "Democratic Socialist Republic of Sri Lanka"),
    (*b"LR", "Liberia", "Republic of Liberia"),
    (*b"LS", "Lesotho", "Kingdom of Lesotho"),
    (*b"LT", "Lithuania", "Republic of Lithuania"),
    (*b"LU", "Luxembourg", "Grand Duchy of Luxembourg"),
    (*b"LV", "Latvia", "Republic of Latvia"),
    (*b"LY", "Libya", "State of Libya"),
    (*b"MA", "Morocco", "Kingdom of Morocco"),
    (*b"MC", "Monaco", "Principality of Monaco"),
    (*b"MD", "Moldova", "Republic of Moldova"),
    (*b"ME", "Montenegro", "Montenegro"),
    (*b"MF", "Saint Martin", "Collectivity of Saint Martin"),
    (*b"MG", "Madagascar", "Republic of Madagascar"),
    (*b"MH", "Marshall Islands", "Republic of the Marshall Islands"),
    (*b"MK", "North Macedonia", "Republic of North Macedonia"),
    (*b"ML", "Mali", "Republic of Mali"),
    (*b"MM", "Myanmar", "Republic of the Union of Myanmar"),
    (*b"MN", "Mongolia", "Mongolia"),
    (*b"MO", "Macao", "Macao Special Administrative Region"),
    (*b"MP", "Northern Mariana Islands", "Commonwealth of the Northern Mariana Islands"),
    (*b"MQ", "Martinique", "Martinique"),
    (*b"MR", "Mauritania", "Islamic Republic of Mauritania"),
    (*b"MS", "Montserrat", "Montserrat"),
    (*b"MT", "Malta", "Republic of Malta"),
    (*b"MU", "Mauritius", "Republic of Mauritius"),
    (*b"MV", "Maldives", "Republic of Maldives"),
    (*b"MW", "Malawi", "Republic of Malawi"),
    (*b"MX", "Mexico", "United Mexican States"),
    (*b"MY", "Malaysia", "Malaysia"),
    (*b"MZ", "Mozambique", "Republic of Mozambique"),
    (*b"NA", "Namibia", "Republic of Namibia"),
    (*b"NC", "New Caledonia", "New Caledonia"),
    (*b"NE", "Niger", "Republic of the Niger"),
    (*b"NF", "Norfolk Island", "Territory of Norfolk Island"),
    (*b"NG", "Nigeria", "Federal Republic of Nigeria"),
    (*b"NI", "Nicaragua", "Republic of Nicaragua"),
    (*b"NL", "Netherlands", "Kingdom of the Netherlands"),
    (*b"NO", "Norway", "Kingdom of Norway"),
    (*b"NP", "Nepal", "Federal Democratic Republic of Nepal"),
    (*b"NR", "Nauru", "Republic of Nauru"),
    (*b"NU", "Niue", "Niue"),
    (*b"NZ", "New Zealand", "New Zealand"),
    (*b"OM", "Oman", "Sultanate of Oman"),
    (*b"PA", "Panama", "Republic of Panama"),
    (*b"PE", "Peru", "Republic of Peru"),
    (*b"PF", "French Polynesia", "French Polynesia"),
    (*b"PG", "Papua New Guinea", "Independent State of Papua New Guinea"),
    (*b"PH", "Philippines", "Republic of the Philippines"),
    (*b"PK", "Pakistan", "Islamic Republic of Pakistan"),
    (*b"PL", "Poland", "Republic of Poland"),
    (*b"PM", "Saint Pierre and Miquelon", "Territorial Collectivity of Saint Pierre and Miquelon"),
    (*b"PN", "Pitcairn Islands", "Pitcairn, Henderson, Ducie and Oeno Islands"),
    (*b"PR", "Puerto Rico", "Commonwealth of Puerto Rico"),
    (*b"PS", "Palestine", "State of Palestine"),
    (*b"PT", "Portugal", "Portuguese Republic"),
    (*b"PW", "Palau", "Republic of Palau"),
    (*b"PY", "Paraguay", "Republic of Paraguay"),
    (*b"QA", "Qatar", "State of Qatar"),
    (*b"RE", "Reunion", "Reunion"),
    (*b"RO", "Romania", "Romania"),
    (*b"RS", "Serbia", "Republic of Serbia"),
    (*b"RU", "Russia", "Russian Federation"),
    (*b"RW", "Rwanda", "Republic of Rwanda"),
    (*b"SA", "Saudi Arabia", "Kingdom of Saudi Arabia"),
    (*b"SB", "Solomon Islands", "Solomon Islands"),
    (*b"SC", "Seychelles", "Republic of Seychelles"),
    (*b"SD", "Sudan", "Republic of the Sudan"),
    (*b"SE", "Sweden", "Kingdom of Sweden"),
    (*b"SG", "Singapore", "Republic of Singapore"),
    (*b"SH", "Saint Helena", "Saint Helena, Ascension and Tristan da Cunha"),
    (*b"SI", "Slovenia", "Republic of Slovenia"),
    (*b"SJ", "Svalbard and Jan Mayen", "Svalbard and Jan Mayen"),
    (*b"SK", "Slovakia", "Slovak Republic"),
    (*b"SL", "Sierra Leone", "Republic of Sierra Leone"),
    (*b"SM", "San Marino", "Republic of San Marino"),
    (*b"SN", "Senegal", "Republic of Senegal"),
    (*b"SO", "Somalia", "Federal Republic of Somalia"),
    (*b"SR", "Suriname", "Republic of Suriname"),
    (*b"SS", "South Sudan", "Republic of South Sudan"),
    (*b"ST", "Sao Tome and Principe", "Democratic Republic of Sao Tome and Principe"),
    (*b"SV", "El Salvador", "Republic of El Salvador"),
    (*b"SX", "Sint Maarten", "Sint Maarten"),
    (*b"SY", "Syria", "Syrian Arab Republic"),
    (*b"SZ", "Eswatini", "Kingdom of Eswatini"),
    (*b"TC", "Turks and Caicos Islands", "Turks and Caicos Islands"),
    (*b"TD", "Chad", "Republic of Chad"),
    (*b"TF", "French Southern Territories", "French Southern and Antarctic Lands"),
    (*b"TG", "Togo", "Togolese Republic"),
    (*b"TH", "Thailand", "Kingdom of Thailand"),
    (*b"TJ", "Tajikistan", "Republic of Tajikistan"),
    (*b"TK", "Tokelau", "Tokelau"),
    (*b"TL", "Timor-Leste", "Democratic Republic of Timor-Leste"),
    (*b"TM", "Turkmenistan", "Turkmenistan"),
    (*b"TN", "Tunisia", "Republic of Tunisia"),
    (*b"TO", "Tonga", "Kingdom of Tonga"),
    (*b"TR", "Turkiye", "Republic of Turkiye"),
    (*b"TT", "Trinidad and Tobago", "Republic of Trinidad and Tobago"),
    (*b"TV", "Tuvalu", "Tuvalu"),
    (*b"TW", "Taiwan", "Taiwan"),
    (*b"TZ", "Tanzania", "United Republic of Tanzania"),
    (*b"UA", "Ukraine", "Ukraine"),
    (*b"UG", "Uganda", "Republic of Uganda"),
    (*b"UM", "US Minor Outlying Islands", "United States Minor Outlying Islands"),
    (*b"UN", "United Nations", "United Nations"),
    (*b"US", "United States", "United States of America"),
    (*b"UY", "Uruguay", "Oriental Republic of Uruguay"),
    (*b"UZ", "Uzbekistan", "Republic of Uzbekistan"),
    (*b"VA", "Vatican City", "Vatican City State"),
    (*b"VC", "Saint Vincent and the Grenadines", "Saint Vincent and the Grenadines"),
    (*b"VE", "Venezuela", "Bolivarian Republic of Venezuela"),
    (*b"VG", "British Virgin Islands", "Virgin Islands"),
    (*b"VI", "US Virgin Islands", "Virgin Islands of the United States"),
    (*b"VN", "Vietnam", "Socialist Republic of Vietnam"),
    (*b"VU", "Vanuatu", "Republic of Vanuatu"),
    (*b"WF", "Wallis and Futuna", "Territory of the Wallis and Futuna Islands"),
    (*b"WS", "Samoa", "Independent State of Samoa"),
    (*b"XK", "Kosovo", "Republic of Kosovo"),
    (*b"YE", "Yemen", "Republic of Yemen"),
    (*b"YT", "Mayotte", "Department of Mayotte"),
    (*b"ZA", "South Africa", "Republic of South Africa"),
    (*b"ZM", "Zambia", "Republic of Zambia"),
    (*b"ZW", "Zimbabwe", "Republic of Zimbabwe"),
];

fn decode_flags_atlas() -> HashMap<String, RawFlagEntry> {
    let mut raw = Vec::with_capacity(280 * 1024);
    let Ok(mut decoder) = ruzstd::StreamingDecoder::new(&FLAGS_ATLAS_ZST[..]) else {
        return HashMap::new();
    };
    if decoder.read_to_end(&mut raw).is_err() || raw.len() < 8 || &raw[0..4] != b"OXFL" {
        return HashMap::new();
    }

    let mut off = 6usize;
    let Some(count_bytes) = raw.get(off..off + 2) else {
        return HashMap::new();
    };
    let count = u16::from_le_bytes([count_bytes[0], count_bytes[1]]) as usize;
    off += 2;

    let mut map = HashMap::with_capacity(count);
    for _ in 0..count {
        let Some(&code_len) = raw.get(off) else {
            break;
        };
        off += 1;
        let code_len = code_len as usize;
        let Some(code_slice) = raw.get(off..off + code_len) else {
            break;
        };
        let code = String::from_utf8_lossy(code_slice).to_ascii_uppercase();
        off += code_len;

        let Some(hdr) = raw.get(off..off + 8) else {
            break;
        };
        let width = u16::from_le_bytes([hdr[0], hdr[1]]);
        let height = u16::from_le_bytes([hdr[2], hdr[3]]);
        let png_len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
        off += 8;

        let Some(png_slice) = raw.get(off..off + png_len) else {
            break;
        };
        off += png_len;

        if width > 0 && height > 0 && !png_slice.is_empty() {
            map.insert(
                code,
                RawFlagEntry {
                    width,
                    height,
                    png_bytes: png_slice.to_vec(),
                },
            );
        }
    }
    map
}

fn raw_flags() -> &'static HashMap<String, RawFlagEntry> {
    RAW_FLAGS_MAP.get_or_init(decode_flags_atlas)
}

/// Returns the native `(width, height)` pixel dimensions of an embedded flag (preserving its exact
/// official aspect ratio; e.g. US `76x40`, Switzerland `40x40`, Philippines `80x40`, California `60x40`).
#[allow(dead_code)]
pub fn flag_native_size(code: &str) -> Option<(u32, u32)> {
    let key = code.trim().to_ascii_uppercase();
    raw_flags()
        .get(&key)
        .map(|e| (e.width as u32, e.height as u32))
}

/// Decodes and caches an embedded native-aspect-ratio flag as straight RGBA8 `(width, height, rgba)`.
pub fn get_flag_rgba(code: &str) -> Option<(u32, u32, Arc<Vec<u8>>)> {
    let key = code.trim().to_ascii_uppercase();
    let cache = DECODED_RGBA_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&key) {
            return Some(hit.clone());
        }
    }

    let entry = raw_flags().get(&key)?;
    let img = image::load_from_memory_with_format(&entry.png_bytes, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let w = img.width();
    let h = img.height();
    let arc = Arc::new(img.into_raw());
    let val = (w, h, arc);

    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 128 {
            guard.clear();
        }
        guard.insert(key, val.clone());
    }
    Some(val)
}

/// Returns the official formal English national name for any ISO-3166-1 alpha-2 country code.
pub fn formal_country_name(iso2: [u8; 2]) -> Option<&'static str> {
    COUNTRY_TABLE
        .binary_search_by_key(&iso2, |e| e.0)
        .ok()
        .map(|i| COUNTRY_TABLE[i].2)
}

/// Returns the short common English country name for any ISO-3166-1 alpha-2 country code.
pub fn short_country_name(iso2: [u8; 2]) -> Option<&'static str> {
    COUNTRY_TABLE
        .binary_search_by_key(&iso2, |e| e.0)
        .ok()
        .map(|i| COUNTRY_TABLE[i].1)
}

fn norm_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Universally resolves any country name (short, formal, or common English alias) across all
/// 250+ nations/territories into its ISO-3166-1 alpha-2 code.
pub fn lookup_country_iso2_by_name(text: &str) -> Option<[u8; 2]> {
    static NAME_INDEX: OnceLock<HashMap<String, [u8; 2]>> = OnceLock::new();
    let map = NAME_INDEX.get_or_init(|| {
        let mut m = HashMap::with_capacity(COUNTRY_TABLE.len() * 2 + 24);
        for &(iso, short, formal) in COUNTRY_TABLE {
            m.insert(norm_key(short), iso);
            m.insert(norm_key(formal), iso);
        }
        // Common alternate spellings
        for &(alias, iso) in &[
            ("usa", *b"US"),
            ("unitedstatesofamerica", *b"US"),
            ("uk", *b"GB"),
            ("greatbritain", *b"GB"),
            ("britain", *b"GB"),
            ("england", *b"GB"),
            ("scotland", *b"GB"),
            ("wales", *b"GB"),
            ("uae", *b"AE"),
            ("turkey", *b"TR"),
            ("czechrepublic", *b"CZ"),
            ("korea", *b"KR"),
            ("republicofkorea", *b"KR"),
            ("holland", *b"NL"),
            ("thenetherlands", *b"NL"),
            ("cotedivoire", *b"CI"),
            ("burma", *b"MM"),
            ("capeverde", *b"CV"),
            ("swaziland", *b"SZ"),
            ("macedonia", *b"MK"),
            ("macau", *b"MO"),
            ("easttimor", *b"TL"),
        ] {
            m.insert(alias.to_string(), iso);
        }
        m
    });

    // Check comma-separated parts first (exact match prevents substring collisions like "Georgia" vs "South Georgia")
    let mut cleaned = text.trim();
    if let Some(rest) = cleaned.strip_prefix("Server Location:") {
        cleaned = rest.trim();
    }
    if let Some(paren_idx) = cleaned.rfind('(') {
        if cleaned.ends_with(')') {
            cleaned = cleaned[..paren_idx].trim();
        }
    }
    for part in cleaned.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let k = norm_key(part);
        if let Some(&iso) = map.get(&k) {
            // Disambiguate "Georgia" (US state) when "United States" also appears in the headline
            if iso == *b"GE" && cleaned.to_ascii_lowercase().contains("united states") {
                continue;
            }
            return Some(iso);
        }
    }
    let full = norm_key(cleaned);
    map.get(&full).copied()
}

/// Maps `(country_iso2, token)` to `(optional_embedded_flag_code, short_name, official_formal_name)`
/// for all 50 US states + DC, UK nations, and major global states/provinces/prefectures/cantons.
pub fn resolve_subdivision_info(
    country_iso2: [u8; 2],
    token: &str,
) -> Option<(Option<&'static str>, &'static str, &'static str)> {
    let k = norm_key(token);
    if k.is_empty() {
        return None;
    }
    let (flag_code, short_lbl, formal_lbl): (&'static str, &'static str, &'static str) =
        match &country_iso2 {
            b"US" => match k.as_str() {
                "alabama" | "al" => ("US-AL", "Alabama", "State of Alabama"),
                "alaska" | "ak" => ("US-AK", "Alaska", "State of Alaska"),
                "arizona" | "az" => ("US-AZ", "Arizona", "State of Arizona"),
                "arkansas" | "ar" => ("US-AR", "Arkansas", "State of Arkansas"),
                "california" | "ca" => ("US-CA", "California", "State of California"),
                "colorado" | "co" => ("US-CO", "Colorado", "State of Colorado"),
                "connecticut" | "ct" => ("US-CT", "Connecticut", "State of Connecticut"),
                "delaware" | "de" => ("US-DE", "Delaware", "State of Delaware"),
                "districtofcolumbia" | "washingtondc" | "dc" => {
                    ("US-DC", "District of Columbia", "District of Columbia")
                }
                "florida" | "fl" => ("US-FL", "Florida", "State of Florida"),
                "georgia" | "ga" => ("US-GA", "Georgia", "State of Georgia"),
                "hawaii" | "hi" => ("US-HI", "Hawaii", "State of Hawaii"),
                "idaho" | "id" => ("US-ID", "Idaho", "State of Idaho"),
                "illinois" | "il" => ("US-IL", "Illinois", "State of Illinois"),
                "indiana" | "in" => ("US-IN", "Indiana", "State of Indiana"),
                "iowa" | "ia" => ("US-IA", "Iowa", "State of Iowa"),
                "kansas" | "ks" => ("US-KS", "Kansas", "State of Kansas"),
                "kentucky" | "ky" => ("US-KY", "Kentucky", "Commonwealth of Kentucky"),
                "louisiana" | "la" => ("US-LA", "Louisiana", "State of Louisiana"),
                "maine" | "me" => ("US-ME", "Maine", "State of Maine"),
                "maryland" | "md" => ("US-MD", "Maryland", "State of Maryland"),
                "massachusetts" | "ma" => {
                    ("US-MA", "Massachusetts", "Commonwealth of Massachusetts")
                }
                "michigan" | "mi" => ("US-MI", "Michigan", "State of Michigan"),
                "minnesota" | "mn" => ("US-MN", "Minnesota", "State of Minnesota"),
                "mississippi" | "ms" => ("US-MS", "Mississippi", "State of Mississippi"),
                "missouri" | "mo" => ("US-MO", "Missouri", "State of Missouri"),
                "montana" | "mt" => ("US-MT", "Montana", "State of Montana"),
                "nebraska" | "ne" => ("US-NE", "Nebraska", "State of Nebraska"),
                "nevada" | "nv" => ("US-NV", "Nevada", "State of Nevada"),
                "newhampshire" | "nh" => ("US-NH", "New Hampshire", "State of New Hampshire"),
                "newjersey" | "nj" => ("US-NJ", "New Jersey", "State of New Jersey"),
                "newmexico" | "nm" => ("US-NM", "New Mexico", "State of New Mexico"),
                "newyork" | "newyorkcity" | "ny" => ("US-NY", "New York", "State of New York"),
                "northcarolina" | "nc" => ("US-NC", "North Carolina", "State of North Carolina"),
                "northdakota" | "nd" => ("US-ND", "North Dakota", "State of North Dakota"),
                "ohio" | "oh" => ("US-OH", "Ohio", "State of Ohio"),
                "oklahoma" | "ok" => ("US-OK", "Oklahoma", "State of Oklahoma"),
                "oregon" | "or" => ("US-OR", "Oregon", "State of Oregon"),
                "pennsylvania" | "pa" => {
                    ("US-PA", "Pennsylvania", "Commonwealth of Pennsylvania")
                }
                "rhodeisland" | "ri" => ("US-RI", "Rhode Island", "State of Rhode Island"),
                "southcarolina" | "sc" => ("US-SC", "South Carolina", "State of South Carolina"),
                "southdakota" | "sd" => ("US-SD", "South Dakota", "State of South Dakota"),
                "tennessee" | "tn" => ("US-TN", "Tennessee", "State of Tennessee"),
                "texas" | "tx" => ("US-TX", "Texas", "State of Texas"),
                "utah" | "ut" => ("US-UT", "Utah", "State of Utah"),
                "vermont" | "vt" => ("US-VT", "Vermont", "State of Vermont"),
                "virginia" | "va" => ("US-VA", "Virginia", "Commonwealth of Virginia"),
                "washington" | "wa" => ("US-WA", "Washington", "State of Washington"),
                "westvirginia" | "wv" => ("US-WV", "West Virginia", "State of West Virginia"),
                "wisconsin" | "wi" => ("US-WI", "Wisconsin", "State of Wisconsin"),
                "wyoming" | "wy" => ("US-WY", "Wyoming", "State of Wyoming"),
                _ => return None,
            },
            b"GB" => match k.as_str() {
                "england" | "london" | "manchester" => ("GB-ENG", "England", "England"),
                "scotland" | "edinburgh" => ("GB-SCT", "Scotland", "Scotland"),
                "wales" => ("GB-WLS", "Wales", "Wales"),
                "northernireland" => ("GB-NIR", "Northern Ireland", "Northern Ireland"),
                _ => return None,
            },
            b"DE" => match k.as_str() {
                "hesse" | "hessen" | "frankfurt" | "frankfurtammain" => {
                    ("DE-HE", "Hesse", "State of Hesse")
                }
                "bavaria" | "bayern" | "munich" | "nuremberg" => {
                    ("DE-BY", "Bavaria", "Free State of Bavaria")
                }
                "berlin" => ("DE-BE", "Berlin", "State of Berlin"),
                "hamburg" => ("DE-HH", "Hamburg", "Free and Hanseatic City of Hamburg"),
                "northrhinewestphalia" | "dusseldorf" => {
                    ("DE-NW", "North Rhine-Westphalia", "State of North Rhine-Westphalia")
                }
                "badenwurttemberg" | "stuttgart" => {
                    ("DE-BW", "Baden-Wurttemberg", "State of Baden-Wurttemberg")
                }
                _ => return None,
            },
            b"JP" => match k.as_str() {
                "tokyo" => ("JP-13", "Tokyo", "Tokyo Metropolis"),
                "osaka" => ("JP-27", "Osaka", "Osaka Prefecture"),
                _ => return None,
            },
            b"BR" => match k.as_str() {
                "saopaulo" | "sopaulo" => ("BR-SP", "Sao Paulo", "State of Sao Paulo"),
                "riodejaneiro" => ("BR-RJ", "Rio de Janeiro", "State of Rio de Janeiro"),
                "ceara" | "fortaleza" => ("BR-CE", "Ceara", "State of Ceara"),
                _ => return None,
            },
            b"AU" => match k.as_str() {
                "newsouthwales" | "sydney" => {
                    ("AU-NSW", "New South Wales", "State of New South Wales")
                }
                "victoria" | "melbourne" => ("AU-VIC", "Victoria", "State of Victoria"),
                "queensland" | "brisbane" => ("AU-QLD", "Queensland", "State of Queensland"),
                "westernaustralia" | "perth" => {
                    ("AU-WA", "Western Australia", "State of Western Australia")
                }
                _ => return None,
            },
            b"CA" => match k.as_str() {
                "ontario" | "toronto" => ("CA-ON", "Ontario", "Province of Ontario"),
                "britishcolumbia" | "vancouver" => {
                    ("CA-BC", "British Columbia", "Province of British Columbia")
                }
                "quebec" | "montreal" => ("CA-QC", "Quebec", "Province of Quebec"),
                "alberta" | "calgary" => ("CA-AB", "Alberta", "Province of Alberta"),
                _ => return None,
            },
            b"NL" => match k.as_str() {
                "northholland" | "noordholland" | "amsterdam" => {
                    ("NL-NH", "North Holland", "Province of North Holland")
                }
                _ => return None,
            },
            b"FR" => match k.as_str() {
                "iledefrance" | "paris" => ("FR-IDF", "Ile-de-France", "Region of Ile-de-France"),
                "provencealpescotedazur" | "marseille" => (
                    "FR-PAC",
                    "Provence-Alpes-Cote d'Azur",
                    "Region of Provence-Alpes-Cote d'Azur",
                ),
                "nouvelleaquitaine" | "bordeaux" => (
                    "FR-NAQ",
                    "Nouvelle-Aquitaine",
                    "Region of Nouvelle-Aquitaine",
                ),
                _ => return None,
            },
            b"ES" => match k.as_str() {
                "madrid" | "communityofmadrid" => ("ES-MD", "Madrid", "Community of Madrid"),
                "catalonia" | "barcelona" => {
                    ("ES-CT", "Catalonia", "Autonomous Community of Catalonia")
                }
                "andalusia" | "seville" => {
                    ("ES-AN", "Andalusia", "Autonomous Community of Andalusia")
                }
                _ => return None,
            },
            b"IT" => match k.as_str() {
                "lombardy" | "milan" => ("IT-25", "Lombardy", "Lombardy Region"),
                "lazio" | "rome" => ("IT-62", "Lazio", "Lazio Region"),
                "sicily" | "palermo" => ("IT-82", "Sicily", "Sicilian Region"),
                _ => return None,
            },
            b"PH" => match k.as_str() {
                "nationalcapitalregion" | "metromanila" | "manila" | "ncr" => {
                    ("PH-00", "Metro Manila", "National Capital Region (Metro Manila)")
                }
                _ => return None,
            },
            b"AE" => match k.as_str() {
                "dubai" => ("AE-DU", "Dubai", "Emirate of Dubai"),
                "abudhabi" => ("AE-AZ", "Abu Dhabi", "Emirate of Abu Dhabi"),
                _ => return None,
            },
            b"CH" => match k.as_str() {
                "zurich" => ("CH-ZH", "Zurich", "Canton of Zurich"),
                "geneva" => ("CH-GE", "Geneva", "Republic and Canton of Geneva"),
                _ => return None,
            },
            b"KR" => match k.as_str() {
                "seoul" => ("KR-11", "Seoul", "Seoul Special City"),
                _ => return None,
            },
            b"PL" => match k.as_str() {
                "masovian" | "masovia" | "warsaw" => ("PL-14", "Masovia", "Masovian Voivodeship"),
                _ => return None,
            },
            b"MX" => match k.as_str() {
                "mexicocity" | "cdmx" => ("MX-CMX", "Mexico City", "Mexico City"),
                "nuevoleon" | "monterrey" => (
                    "MX-NLE",
                    "Nuevo Leon",
                    "Free and Sovereign State of Nuevo Leon",
                ),
                "queretaro" => (
                    "MX-QUE",
                    "Queretaro",
                    "Free and Sovereign State of Queretaro",
                ),
                _ => return None,
            },
            b"MY" => match k.as_str() {
                "kualalumpur" => (
                    "MY-14",
                    "Kuala Lumpur",
                    "Federal Territory of Kuala Lumpur",
                ),
                _ => return None,
            },
            b"TH" => match k.as_str() {
                "bangkok" => ("TH-10", "Bangkok", "Bangkok Metropolitan Administration"),
                _ => return None,
            },
            b"CL" => match k.as_str() {
                "santiago" | "metropolitanregion" | "santiagometropolitan" => (
                    "CL-RM",
                    "Santiago Metropolitan",
                    "Santiago Metropolitan Region",
                ),
                _ => return None,
            },
            b"AR" => match k.as_str() {
                "buenosaires" => ("AR-C", "Buenos Aires", "Autonomous City of Buenos Aires"),
                _ => return None,
            },
            b"CO" => match k.as_str() {
                "bogota" => ("CO-DC", "Bogota", "Bogota, Capital District"),
                _ => return None,
            },
            b"AT" => match k.as_str() {
                "vienna" | "wien" => ("AT-9", "Vienna", "Federal State of Vienna"),
                _ => return None,
            },
            b"CZ" => match k.as_str() {
                "prague" | "praha" => ("CZ-10", "Prague", "Capital City of Prague"),
                _ => return None,
            },
            b"BE" => match k.as_str() {
                "brussels" | "bruxelles" => ("BE-BRU", "Brussels", "Brussels-Capital Region"),
                _ => return None,
            },
            b"TW" => match k.as_str() {
                "taipei" => ("TW-TPE", "Taipei", "Taipei City"),
                _ => return None,
            },
            b"FI" => match k.as_str() {
                "uusimaa" | "helsinki" => ("FI-18", "Uusimaa", "Region of Uusimaa"),
                _ => return None,
            },
            b"NO" => match k.as_str() {
                "oslo" => ("NO-03", "Oslo", "City of Oslo"),
                _ => return None,
            },
            b"UA" => match k.as_str() {
                "kyiv" | "kiev" => ("UA-30", "Kyiv", "City of Kyiv"),
                _ => return None,
            },
            b"RO" => match k.as_str() {
                "bucharest" => ("RO-B", "Bucharest", "Municipality of Bucharest"),
                _ => return None,
            },
            b"HU" => match k.as_str() {
                "budapest" => ("HU-BU", "Budapest", "Capital City of Budapest"),
                _ => return None,
            },
            b"SE" => match k.as_str() {
                "stockholm" => ("SE-AB", "Stockholm", "Stockholm County"),
                _ => return None,
            },
            b"PT" => match k.as_str() {
                "lisbon" | "lisboa" => ("PT-11", "Lisbon", "Lisbon District"),
                _ => return None,
            },
            b"IN" => match k.as_str() {
                "maharashtra" | "mumbai" | "pune" => ("", "Maharashtra", "State of Maharashtra"),
                "delhi" | "newdelhi" => ("", "Delhi", "National Capital Territory of Delhi"),
                "karnataka" | "bengaluru" | "bangalore" => ("", "Karnataka", "State of Karnataka"),
                "tamilnadu" | "chennai" => ("", "Tamil Nadu", "State of Tamil Nadu"),
                _ => return None,
            },
            b"ID" => match k.as_str() {
                "jakarta" => ("", "Jakarta", "Special Capital Region of Jakarta"),
                _ => return None,
            },
            b"ZA" => match k.as_str() {
                "gauteng" | "johannesburg" => ("", "Gauteng", "Gauteng Province"),
                "westerncape" | "capetown" => ("", "Western Cape", "Western Cape Province"),
                _ => return None,
            },
            _ => return None,
        };

    let embedded_flag = if !flag_code.is_empty() && raw_flags().contains_key(flag_code) {
        Some(flag_code)
    } else {
        None
    };
    Some((embedded_flag, short_lbl, formal_lbl))
}

/// Structured location hierarchy extracted from a Server Connected banner for displaying authentic
/// native-ratio country & state/province flags alongside official formal national & state names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocationDisplayInfo {
    pub country_iso2: Option<[u8; 2]>,
    pub country_short_name: Option<String>,
    pub country_formal_name: Option<String>,
    pub country_flag_code: Option<String>,
    pub subdivision_name: Option<String>,
    pub subdivision_formal_name: Option<String>,
    pub subdivision_flag_code: Option<String>,
    pub city_name: Option<String>,
}

/// Extracts structured `(country, formal name, state/province, formal state name, city, flag codes)`
/// from any OxideStrap server banner headline.
pub fn parse_location_hierarchy(
    headline: &str,
    country_iso2: Option<[u8; 2]>,
) -> LocationDisplayInfo {
    let mut info = LocationDisplayInfo {
        country_iso2,
        ..Default::default()
    };

    let Some(iso) = country_iso2 else {
        return info;
    };

    let iso_str = std::str::from_utf8(&iso).unwrap_or("").to_ascii_uppercase();
    if raw_flags().contains_key(&iso_str) {
        info.country_flag_code = Some(iso_str);
    }
    info.country_short_name = short_country_name(iso).map(str::to_string);
    info.country_formal_name = formal_country_name(iso)
        .or_else(|| short_country_name(iso))
        .map(str::to_string);

    let mut cleaned = headline.trim();
    if let Some(rest) = cleaned.strip_prefix("Server Location:") {
        cleaned = rest.trim();
    }
    if let Some(paren_idx) = cleaned.rfind('(') {
        if cleaned.ends_with(')') {
            cleaned = cleaned[..paren_idx].trim();
        }
    }

    let parts: Vec<&str> = cleaned
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    let short_norm = info
        .country_short_name
        .as_deref()
        .map(norm_key)
        .unwrap_or_default();
    let formal_norm = info
        .country_formal_name
        .as_deref()
        .map(norm_key)
        .unwrap_or_default();
    let iso_norm = std::str::from_utf8(&iso)
        .unwrap_or("")
        .to_ascii_lowercase();

    let is_country_part = |p: &str| {
        let nk = norm_key(p);
        nk == short_norm
            || nk == formal_norm
            || nk == iso_norm
            || matches!(nk.as_str(), "usa" | "uk" | "uae")
    };

    // 1. Identify subdivision (flag + short + official formal state/province name)
    let mut matched_sub_part_norm: Option<String> = None;
    for &part in parts.iter().rev() {
        if is_country_part(part) {
            continue;
        }
        if let Some((flag_opt, short_lbl, formal_lbl)) = resolve_subdivision_info(iso, part) {
            info.subdivision_flag_code = flag_opt.map(str::to_string);
            info.subdivision_name = Some(short_lbl.to_string());
            info.subdivision_formal_name = Some(formal_lbl.to_string());
            matched_sub_part_norm = Some(norm_key(part));
            break;
        }
    }

    // 2. Identify city (and region fallback if country has subdivisions not in explicit list)
    let non_country: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|p| !is_country_part(p))
        .collect();

    let sub_short_norm = info
        .subdivision_name
        .as_deref()
        .map(norm_key)
        .unwrap_or_default();
    let sub_formal_norm = info
        .subdivision_formal_name
        .as_deref()
        .map(norm_key)
        .unwrap_or_default();

    for &part in &non_country {
        let pk = norm_key(part);
        let is_matched_region_token = matched_sub_part_norm.as_deref() == Some(pk.as_str())
            && non_country.len() >= 2;
        let redundant_with_sub = !sub_short_norm.is_empty()
            && (pk == sub_short_norm || pk == sub_formal_norm || is_matched_region_token);
        if !redundant_with_sub && info.city_name.is_none() {
            info.city_name = Some(part.to_string());
        }
    }

    if info.subdivision_name.is_none() && non_country.len() >= 2 {
        info.city_name = Some(non_country[0].to_string());
        info.subdivision_name = Some(non_country[1].to_string());
        info.subdivision_formal_name = Some(non_country[1].to_string());
    } else if info.city_name.is_none() && info.subdivision_name.is_none() && non_country.len() == 1
    {
        info.city_name = Some(non_country[0].to_string());
    }

    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flags_atlas_loads_native_aspect_ratios_without_stretching() {
        let (us_w, us_h) = flag_native_size("US").expect("US flag missing");
        let (ch_w, ch_h) = flag_native_size("CH").expect("CH flag missing");
        let (ph_w, ph_h) = flag_native_size("PH").expect("PH flag missing");
        let (ca_w, ca_h) = flag_native_size("US-CA").expect("US-CA flag missing");
        let (he_w, he_h) = flag_native_size("DE-HE").expect("DE-HE flag missing");
        let (jp13_w, jp13_h) = flag_native_size("JP-13").expect("JP-13 flag missing");
        let (my14_w, my14_h) = flag_native_size("MY-14").expect("MY-14 flag missing");
        let (clrm_w, clrm_h) = flag_native_size("CL-RM").expect("CL-RM flag missing");

        assert!((us_w as f32 / us_h as f32 - 1.9).abs() < 0.08);
        assert!((ch_w as f32 / ch_h as f32 - 1.0).abs() < 0.05);
        assert!((ph_w as f32 / ph_h as f32 - 2.0).abs() < 0.08);
        assert!((ca_w as f32 / ca_h as f32 - 1.5).abs() < 0.08);
        assert!(he_w > 0 && he_h == 40);
        assert!(jp13_w > 0 && jp13_h == 40);
        assert!((my14_w as f32 / my14_h as f32 - 2.0).abs() < 0.08);
        assert!((clrm_w as f32 / clrm_h as f32 - 1.5).abs() < 0.08);

        let (dw, dh, rgba) = get_flag_rgba("US-CA").expect("US-CA RGBA decode failed");
        assert_eq!((dw, dh), (ca_w, ca_h));
        assert_eq!(rgba.len(), (dw * dh * 4) as usize);

        // Verify COUNTRY_TABLE is strictly sorted for binary_search and covers 250+ nations
        assert!(COUNTRY_TABLE.len() >= 250);
        for pair in COUNTRY_TABLE.windows(2) {
            assert!(pair[0].0 < pair[1].0, "COUNTRY_TABLE must be sorted by ISO2");
        }
        // Future-proof check: emerging nations outside current Roblox hubs resolve cleanly
        assert_eq!(lookup_country_iso2_by_name("Iceland, Reykjavik"), Some(*b"IS"));
        assert_eq!(formal_country_name(*b"VN"), Some("Socialist Republic of Vietnam"));
        assert_eq!(formal_country_name(*b"UY"), Some("Oriental Republic of Uruguay"));
        assert!(flag_native_size("IS").is_some());
        assert!(flag_native_size("VN").is_some());
        assert!(flag_native_size("UY").is_some());
    }

    #[test]
    fn test_parse_location_hierarchy_extracts_formal_country_and_state_flags() {
        let la = parse_location_hierarchy(
            "United States, Los Angeles, California (Roblox)",
            Some(*b"US"),
        );
        assert_eq!(la.country_flag_code.as_deref(), Some("US"));
        assert_eq!(
            la.country_formal_name.as_deref(),
            Some("United States of America")
        );
        assert_eq!(la.subdivision_flag_code.as_deref(), Some("US-CA"));
        assert_eq!(la.subdivision_name.as_deref(), Some("California"));
        assert_eq!(
            la.subdivision_formal_name.as_deref(),
            Some("State of California")
        );
        assert_eq!(la.city_name.as_deref(), Some("Los Angeles"));

        let va = parse_location_hierarchy(
            "United States, Ashburn, Virginia (Roblox)",
            Some(*b"US"),
        );
        assert_eq!(va.subdivision_flag_code.as_deref(), Some("US-VA"));
        assert_eq!(va.subdivision_name.as_deref(), Some("Virginia"));
        assert_eq!(
            va.subdivision_formal_name.as_deref(),
            Some("Commonwealth of Virginia")
        );

        let manila = parse_location_hierarchy(
            "Philippines, Manila, National Capital Region (Roblox)",
            Some(*b"PH"),
        );
        assert_eq!(manila.country_flag_code.as_deref(), Some("PH"));
        assert_eq!(
            manila.country_formal_name.as_deref(),
            Some("Republic of the Philippines")
        );
        assert_eq!(manila.subdivision_flag_code.as_deref(), Some("PH-00"));
        assert_eq!(manila.subdivision_name.as_deref(), Some("Metro Manila"));
        assert_eq!(
            manila.subdivision_formal_name.as_deref(),
            Some("National Capital Region (Metro Manila)")
        );

        let fra = parse_location_hierarchy(
            "Germany, Frankfurt am Main, Hesse (Roblox)",
            Some(*b"DE"),
        );
        assert_eq!(fra.country_flag_code.as_deref(), Some("DE"));
        assert_eq!(
            fra.country_formal_name.as_deref(),
            Some("Federal Republic of Germany")
        );
        assert_eq!(fra.subdivision_flag_code.as_deref(), Some("DE-HE"));
        assert_eq!(fra.subdivision_name.as_deref(), Some("Hesse"));
        assert_eq!(fra.subdivision_formal_name.as_deref(), Some("State of Hesse"));
        assert_eq!(fra.city_name.as_deref(), Some("Frankfurt am Main"));

        let sg = parse_location_hierarchy("Singapore, Singapore (Roblox)", Some(*b"SG"));
        assert_eq!(sg.country_flag_code.as_deref(), Some("SG"));
        assert_eq!(
            sg.country_formal_name.as_deref(),
            Some("Republic of Singapore")
        );
        assert_eq!(sg.subdivision_flag_code, None);
    }

    #[test]
    fn test_parse_location_hierarchy_preserves_city_names_sharing_state_prefix_and_dedups_exact() {
        let indy = parse_location_hierarchy("Indianapolis, Indiana, United States", Some(*b"US"));
        assert_eq!(indy.city_name.as_deref(), Some("Indianapolis"));
        assert_eq!(indy.subdivision_name.as_deref(), Some("Indiana"));
        assert_eq!(indy.subdivision_flag_code.as_deref(), Some("US-IN"));

        let okc = parse_location_hierarchy("Oklahoma City, Oklahoma, United States", Some(*b"US"));
        assert_eq!(okc.city_name.as_deref(), Some("Oklahoma City"));
        assert_eq!(okc.subdivision_name.as_deref(), Some("Oklahoma"));
        assert_eq!(okc.subdivision_flag_code.as_deref(), Some("US-OK"));

        let nyc = parse_location_hierarchy("New York City, New York, United States", Some(*b"US"));
        assert_eq!(nyc.city_name.as_deref(), Some("New York City"));
        assert_eq!(nyc.subdivision_name.as_deref(), Some("New York"));
        assert_eq!(nyc.subdivision_flag_code.as_deref(), Some("US-NY"));

        let kc = parse_location_hierarchy("Kansas City, Kansas, United States", Some(*b"US"));
        assert_eq!(kc.city_name.as_deref(), Some("Kansas City"));
        assert_eq!(kc.subdivision_name.as_deref(), Some("Kansas"));

        let tokyo = parse_location_hierarchy("Tokyo, Tokyo, Japan", Some(*b"JP"));
        assert_eq!(tokyo.city_name, None);
        assert_eq!(tokyo.subdivision_name.as_deref(), Some("Tokyo"));
        assert_eq!(tokyo.subdivision_flag_code.as_deref(), Some("JP-13"));
    }
}
