#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaunchParams {
    pub raw: String,
    pub launch_mode: Option<String>,
    pub ticket: Option<String>,
    pub place_launcher_url: Option<String>,
    pub place_id: Option<u64>,
    pub job_id: Option<String>,
    pub launch_time: Option<String>,
    pub is_studio: bool,
    pub local_place_file: Option<String>,
    pub safe_mode: bool,
    pub skip_crash_guard: bool,
    pub install_and_play_update: bool,
    pub force_official_studio: bool,
    pub force_rustudio: bool,
}

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    let sb = s.as_bytes();
    let pb = prefix.as_bytes();
    sb.len() >= pb.len() && sb[..pb.len()].eq_ignore_ascii_case(pb)
}

impl LaunchParams {
    /// Returns true if raw CLI arg is a supported Roblox Player or Roblox Studio protocol URI.
    pub fn is_supported_uri_arg(raw_arg: &str) -> bool {
        let clean = raw_arg.trim_matches('"').trim_matches('\'').trim();
        let after_deeplink = if clean.starts_with('-') {
            if let Some(idx) = clean.find("--deeplink") {
                let after = &clean[idx + "--deeplink".len()..];
                after.trim_matches(|c: char| c.is_whitespace() || c == '=' || c == '"' || c == '\'')
            } else {
                clean
            }
        } else {
            clean
        };
        starts_with_ignore_ascii_case(after_deeplink, "roblox-player:")
            || starts_with_ignore_ascii_case(after_deeplink, "roblox:")
            || starts_with_ignore_ascii_case(after_deeplink, "roblox-studio:")
            || starts_with_ignore_ascii_case(after_deeplink, "roblox-studio-auth:")
            || starts_with_ignore_ascii_case(after_deeplink, "roblox-player%3a")
            || starts_with_ignore_ascii_case(after_deeplink, "roblox%3a")
            || starts_with_ignore_ascii_case(after_deeplink, "roblox-studio%3a")
            || starts_with_ignore_ascii_case(after_deeplink, "roblox-studio-auth%3a")
    }

    /// Returns true if raw CLI arg is a local Roblox Studio place or model file path
    /// (`.rbxl`, `.rbxlx`, `.rbxm`, `.rbxmx`) and not a CLI flag or protocol URI.
    pub fn is_supported_studio_file_arg(raw_arg: &str) -> bool {
        let clean = raw_arg.trim_matches('"').trim_matches('\'').trim();
        if clean.is_empty() || clean.starts_with('-') || Self::is_supported_uri_arg(clean) {
            return false;
        }
        crate::launcher::rbxm_wrapper::is_supported_studio_file_path(std::path::Path::new(clean))
    }

    /// Creates launch parameters for a direct Studio launch from Dashboard or local `.rbxl` / `.rbxlx` / `.rbxm` / `.rbxmx`.
    pub fn from_studio_place(place_path: Option<&std::path::Path>) -> Self {
        Self {
            is_studio: true,
            launch_mode: Some(if place_path.is_some() { "editfile" } else { "studio" }.to_string()),
            local_place_file: place_path.map(|p| p.to_string_lossy().into_owned()),
            ..Default::default()
        }
    }

    pub fn parse(raw_arg: &str) -> Self {
        let trimmed = raw_arg.trim_matches('"').trim_matches('\'').trim();
        let mut params = LaunchParams {
            raw: trimmed.to_string(),
            ..Default::default()
        };

        // Normalize if prefixed with --app or --deeplink (only when the raw arg starts with '-')
        let stripped = if trimmed.starts_with('-') {
            if let Some(idx) = trimmed.find("--deeplink") {
                let after = &trimmed[idx + "--deeplink".len()..];
                after.trim_matches(|c: char| c.is_whitespace() || c == '=' || c == '"' || c == '\'')
            } else {
                trimmed
            }
        } else {
            trimmed
        };

        // Handle percent-encoded scheme prefixes (roblox-player%3A, roblox%3A, roblox-studio%3A, roblox-studio-auth%3A)
        let normalized = if starts_with_ignore_ascii_case(stripped, "roblox-player%3a")
            || starts_with_ignore_ascii_case(stripped, "roblox%3a")
            || starts_with_ignore_ascii_case(stripped, "roblox-studio%3a")
            || starts_with_ignore_ascii_case(stripped, "roblox-studio-auth%3a")
        {
            Self::url_decode(stripped)
        } else {
            stripped.to_string()
        };

        if starts_with_ignore_ascii_case(&normalized, "roblox-studio-auth:") {
            params.is_studio = true;
            params.launch_mode = Some("auth".to_string());
            params.raw = normalized;
            return params;
        }

        if starts_with_ignore_ascii_case(&normalized, "roblox-studio:") {
            params.is_studio = true;
            params.raw = normalized.clone();
            let payload = &normalized["roblox-studio:".len()..];
            if payload.starts_with("//") {
                if let Some(id) = Self::extract_place_id(payload) {
                    params.place_id = Some(id);
                }
                if let Some(jid) = Self::extract_job_id(payload) {
                    params.job_id = Some(jid);
                }
                if params.launch_mode.is_none() {
                    params.launch_mode = Some("edit".to_string());
                }
            } else {
                for part in payload.split('+') {
                    if let Some((key, val)) = part.split_once(':') {
                        let decoded_val = Self::url_decode(val);
                        match key.to_ascii_lowercase().as_str() {
                            "launchmode" => params.launch_mode = Some(decoded_val),
                            "gameinfo" => params.ticket = Some(decoded_val),
                            "launchtime" => params.launch_time = Some(decoded_val),
                            "placeid" => {
                                if let Ok(id) = decoded_val.trim().parse::<u64>() {
                                    if id > 0 {
                                        params.place_id = Some(id);
                                    }
                                }
                            }
                            "placelauncherurl" => {
                                if let Some(id) = Self::extract_place_id(&decoded_val) {
                                    params.place_id = Some(id);
                                }
                                if let Some(jid) = Self::extract_job_id(&decoded_val) {
                                    params.job_id = Some(jid);
                                }
                                params.place_launcher_url = Some(decoded_val);
                            }
                            _ => {}
                        }
                    }
                }
                if params.place_id.is_none() {
                    params.place_id = Self::extract_place_id(payload)
                        .or_else(|| Self::extract_place_id(&Self::url_decode(payload)));
                }
                if params.launch_mode.is_none() {
                    params.launch_mode = Some("edit".to_string());
                }
            }
            return params;
        }

        if starts_with_ignore_ascii_case(&normalized, "roblox:") {
            let query = normalized[7..].trim_start_matches("//");
            let place_id_opt = Self::extract_place_id(query);
            let job_id_opt = Self::extract_job_id(query);

            if let Some(id) = place_id_opt {
                params.place_id = Some(id);
                params.job_id = job_id_opt;
                params.launch_mode = Some("play".to_string());
                params.raw = normalized;
            } else {
                params.launch_mode = Some("app".to_string());
                params.raw = "".to_string();
            }
            return params;
        }

        if !starts_with_ignore_ascii_case(&normalized, "roblox-player:") {
            return params;
        }

        params.raw = normalized.clone();
        let payload = &normalized["roblox-player:".len()..];
        // The payload usually starts with "1+" or similar version prefix
        for part in payload.split('+') {
            if let Some((key, val)) = part.split_once(':') {
                let decoded_val = Self::url_decode(val);
                match key.to_ascii_lowercase().as_str() {
                    "launchmode" => params.launch_mode = Some(decoded_val),
                    "gameinfo" => params.ticket = Some(decoded_val),
                    "launchtime" => params.launch_time = Some(decoded_val),
                    "placelauncherurl" => {
                        // Extract placeId and jobId if present inside the URL
                        if let Some(id) = Self::extract_place_id(&decoded_val) {
                            params.place_id = Some(id);
                        }
                        if let Some(jid) = Self::extract_job_id(&decoded_val) {
                            params.job_id = Some(jid);
                        }
                        params.place_launcher_url = Some(decoded_val);
                    }
                    _ => {}
                }
            }
        }

        params
    }

    pub fn extract_place_id(url_str: &str) -> Option<u64> {
        let lower = url_str.to_ascii_lowercase();
        let patterns = ["placeid=", "place_id=", "placeid:", "/places/", "/games/"];
        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let start = idx + pat.len();
                let slice = &lower[start..];
                let digits: String = slice.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(id) = digits.parse::<u64>() {
                    if id > 0 {
                        return Some(id);
                    }
                }
            }
        }
        None
    }

    /// Returns true if this Studio URI is an OAuth sign-in callback (`roblox-studio-auth:`),
    /// which must always route to official `RobloxStudioBeta.exe` and never to RuStudio.
    pub fn is_studio_auth(&self) -> bool {
        let clean = self.raw.trim_matches('"').trim_matches('\'').trim();
        starts_with_ignore_ascii_case(clean, "roblox-studio-auth:")
            || self
                .launch_mode
                .as_deref()
                .map_or(false, |m| m.eq_ignore_ascii_case("auth"))
    }

    /// Generates CLI arguments for launching RuStudio (`rustudio.exe`):
    /// - Local `.rbxl`/`.rbxlx`/`.rbxm`/`.rbxmx` files are opened natively as positional `[FILE]`.
    /// - Published website Edit links (`place_id: Some(id)`) use `--open-roblox <id>`, which
    ///   opens the place from Roblox cloud and joins live Team Create automatically when enabled.
    /// - Blank Studio launches pass no arguments to open RuStudio's Home screen.
    pub fn to_rustudio_exec_args(&self) -> Vec<std::ffi::OsString> {
        if self.is_studio_auth() {
            return Vec::new();
        }
        if let Some(ref place) = self.local_place_file {
            return vec![std::ffi::OsString::from(place)];
        }
        if let Some(pid) = self.place_id.filter(|&id| id > 0) {
            return vec![
                std::ffi::OsString::from("--open-roblox"),
                std::ffi::OsString::from(pid.to_string()),
            ];
        }
        Vec::new()
    }

    /// Parses a numeric Place ID, `roblox.com/games/<id>/...`, `create.roblox.com/.../places/<id>`,
    /// or `roblox-studio:` / `roblox:` URI into a Place ID for opening directly in RuStudio.
    pub fn parse_studio_edit_place_id(target: &str) -> Result<u64, String> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err(
                "Enter a Place ID, roblox.com/games/... URL, or create.roblox.com/.../places/... link."
                    .to_string(),
            );
        }
        if trimmed.chars().all(|c| c.is_ascii_digit()) {
            return trimmed
                .parse::<u64>()
                .ok()
                .filter(|&id| id > 0)
                .ok_or_else(|| "Place ID must be a positive number.".to_string());
        }
        let parsed = Self::parse(trimmed);
        if let Some(pid) = parsed.place_id.filter(|&id| id > 0) {
            return Ok(pid);
        }
        if let Some(pid) = Self::extract_place_id(trimmed)
            .or_else(|| Self::extract_place_id(&Self::url_decode(trimmed)))
        {
            return Ok(pid);
        }
        // Handle `placeId:jobId` shorthand cleanly too
        if let Some((left, _)) = trimmed.split_once(':') {
            let clean_left = left.trim();
            if !clean_left.is_empty() && clean_left.chars().all(|c| c.is_ascii_digit()) {
                if let Ok(pid) = clean_left.parse::<u64>() {
                    if pid > 0 {
                        return Ok(pid);
                    }
                }
            }
        }
        Err(
            "Could not find a Place ID (try e.g. 101225787418195, a roblox.com/games/... URL, or a create.roblox.com/.../places/... link)."
                .to_string(),
        )
    }

    pub fn extract_job_id(url_str: &str) -> Option<String> {
        let lower = url_str.to_ascii_lowercase();
        let patterns = [
            "gameinstanceid=", "gameinstanceid:",
            "game_instance_id=", "game_instance_id:",
            "gameid=", "gameid:",
            "jobid=", "jobid:",
        ];
        for pat in patterns {
            if let Some(idx) = lower.find(pat) {
                let start = idx + pat.len();
                let slice = &url_str[start..];
                let jid: String = slice
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                if !jid.is_empty() {
                    return Some(jid);
                }
            }
        }
        None
    }

    #[allow(dead_code)]
    pub fn url_encode(s: &str) -> String {
        let mut result = String::with_capacity(s.len() * 2);
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
                result.push(b as char);
            } else {
                result.push_str(&format!("%{:02X}", b));
            }
        }
        result
    }

    fn url_decode(s: &str) -> String {
        let mut out = Vec::with_capacity(s.len());
        let bytes = s.as_bytes();
        let mut i = 0usize;

        while i < bytes.len() {
            if bytes[i] == b'%' {
                if i + 2 < bytes.len() {
                    let hex_str = [bytes[i + 1], bytes[i + 2]];
                    if let Ok(hex_val) = std::str::from_utf8(&hex_str) {
                        if let Ok(byte_val) = u8::from_str_radix(hex_val, 16) {
                            out.push(byte_val);
                            i += 3;
                            continue;
                        }
                    }
                }
                out.push(b'%');
                i += 1;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }

        String::from_utf8_lossy(&out).into_owned()
    }

    /// Concise human-readable description of the active launch handshake for the splash HUD.
    pub fn handshake_summary(&self) -> String {
        let lower = self.raw.to_ascii_lowercase();
        if self.is_studio || starts_with_ignore_ascii_case(&lower, "roblox-studio") {
            if starts_with_ignore_ascii_case(&lower, "roblox-studio-auth:") {
                return "URI Handshake: roblox-studio-auth (Studio OAuth Session)".to_string();
            }
            if let Some(ref place_file) = self.local_place_file {
                let p = std::path::Path::new(place_file);
                let file_name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Studio File");
                if crate::launcher::rbxm_wrapper::is_model_file_path(p) {
                    return format!("Local Model File: {} (Auto-Wrap -> Studio Place)", file_name);
                }
                return format!("Local Place File: {} (Isolated Studio Flags)", file_name);
            }
            return match (self.place_id, self.ticket.as_ref()) {
                (Some(pid), Some(_)) => {
                    format!("URI Handshake: roblox-studio (Edit Place #{} | Auth OK)", pid)
                }
                (Some(pid), None) => format!("URI Handshake: roblox-studio (Edit Place #{})", pid),
                (None, Some(_)) => {
                    let mode = self.launch_mode.as_deref().unwrap_or("edit");
                    format!("URI Handshake: roblox-studio ({} | Auth OK)", mode)
                }
                (None, None) => {
                    if starts_with_ignore_ascii_case(&lower, "roblox-studio:") {
                        "URI Handshake: roblox-studio Protocol".to_string()
                    } else {
                        "Direct Studio Launch | Isolated Studio Flags".to_string()
                    }
                }
            };
        }

        if lower.starts_with("roblox-player:") {
            match (self.place_id, self.ticket.as_ref()) {
                (Some(pid), Some(_)) => {
                    format!("URI Handshake: roblox-player (Place #{} | Auth Ticket OK)", pid)
                }
                (Some(pid), None) => format!("URI Handshake: roblox-player (Place #{})", pid),
                (None, Some(_)) => {
                    let mode = self.launch_mode.as_deref().unwrap_or("play");
                    format!("URI Handshake: roblox-player ({} | Auth Ticket OK)", mode)
                }
                (None, None) => "URI Handshake: roblox-player Protocol".to_string(),
            }
        } else if lower.starts_with("roblox:") || self.place_id.is_some() {
            match (self.place_id, self.job_id.as_ref()) {
                (Some(pid), Some(_)) => {
                    format!("URI Handshake: roblox:// Place #{} (Direct Server)", pid)
                }
                (Some(pid), None) => format!("URI Handshake: roblox:// Place #{}", pid),
                (None, _) => "URI Handshake: roblox:// Deep Link".to_string(),
            }
        } else {
            "Direct Client Launch (--app) | No Browser URI".to_string()
        }
    }

    /// Generates arguments to pass to RobloxPlayerBeta.exe
    pub fn to_exec_args(&self) -> Vec<String> {
        let clean = self.raw.trim_matches('"').trim_matches('\'').trim();
        if (starts_with_ignore_ascii_case(clean, "roblox-player:")
            || starts_with_ignore_ascii_case(clean, "roblox:"))
            && !clean.bytes().any(|b| b.is_ascii_control())
        {
            vec![clean.to_string()]
        } else {
            vec!["--app".to_string()]
        }
    }

    /// Generates arguments to pass to RobloxStudioBeta.exe (`roblox-studio:` website Edit URIs, OAuth URIs, or local `.rbxl`/`.rbxlx` files)
    pub fn to_studio_exec_args(&self) -> Vec<std::ffi::OsString> {
        if let Some(ref place) = self.local_place_file {
            return vec![
                std::ffi::OsString::from("-task"),
                std::ffi::OsString::from("EditFile"),
                std::ffi::OsString::from("-localPlaceFile"),
                std::ffi::OsString::from(place),
            ];
        }
        let clean = self.raw.trim_matches('"').trim_matches('\'').trim();
        if (starts_with_ignore_ascii_case(clean, "roblox-studio:")
            || starts_with_ignore_ascii_case(clean, "roblox-studio-auth:"))
            && !clean.bytes().any(|b| b.is_ascii_control())
        {
            vec![std::ffi::OsString::from(clean)]
        } else {
            Vec::new()
        }
    }

    fn validate_quick_join_job_id(raw: &str) -> Result<String, String> {
        let jid = raw.trim();
        if jid.is_empty() {
            return Err("Job ID cannot be empty.".to_string());
        }
        if !jid
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        {
            return Err(
                "Invalid Job ID: only ASCII letters, digits, '-', '_', and '.' are allowed."
                    .to_string(),
            );
        }
        Ok(jid.to_string())
    }

    /// Parses a Dashboard Direct-Join input (`placeId`, `placeId:jobId`, `roblox.com/games/<id>/...`,
    /// or `roblox://` / `roblox-player:` URI) into a launchable `roblox://` protocol URI.
    pub fn parse_quick_join_input(target: &str, optional_job_id: Option<&str>) -> Result<String, String> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err("Enter a Place ID, roblox.com URL, or roblox:// link.".to_string());
        }
        let job_override = match optional_job_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(jid) => Some(Self::validate_quick_join_job_id(jid)?),
            None => None,
        };

        if starts_with_ignore_ascii_case(trimmed, "roblox-studio:")
            || starts_with_ignore_ascii_case(trimmed, "roblox-studio-auth:")
            || starts_with_ignore_ascii_case(trimmed, "roblox-studio%3a")
            || starts_with_ignore_ascii_case(trimmed, "roblox-studio-auth%3a")
        {
            return Err(
                "Studio URIs are not supported for Player Quick Join. Use a Place ID, roblox.com URL, or roblox:// / roblox-player: link."
                    .to_string(),
            );
        }

        if Self::is_supported_uri_arg(trimmed) {
            let is_player_scheme = starts_with_ignore_ascii_case(trimmed, "roblox-player:")
                || starts_with_ignore_ascii_case(trimmed, "roblox:")
                || starts_with_ignore_ascii_case(trimmed, "roblox-player%3a")
                || starts_with_ignore_ascii_case(trimmed, "roblox%3a");
            if !is_player_scheme {
                return Err(
                    "Only roblox:// and roblox-player: URIs are supported for Player Quick Join."
                        .to_string(),
                );
            }
            if trimmed.bytes().any(|b| b.is_ascii_control()) {
                return Err("Invalid launch URI: control characters are not allowed.".to_string());
            }
            if let Some(ref jid) = job_override {
                if !trimmed.to_ascii_lowercase().contains("gameinstanceid=")
                    && trimmed.to_ascii_lowercase().starts_with("roblox://")
                {
                    let sep = if trimmed.contains('?') { '&' } else { '?' };
                    return Ok(format!("{}{}gameInstanceId={}", trimmed, sep, jid));
                }
            }
            return Ok(trimmed.to_string());
        }

        // Support `123456:job-uuid` shorthand
        let (left_part, inline_job) = if let Some((id_part, j_part)) = trimmed.split_once(':') {
            if id_part.trim().chars().all(|c| c.is_ascii_digit()) && !id_part.trim().is_empty() {
                let parsed_inline = match Some(j_part.trim()).filter(|s| !s.is_empty()) {
                    Some(jid) => Some(Self::validate_quick_join_job_id(jid)?),
                    None => None,
                };
                (id_part.trim(), parsed_inline)
            } else {
                (trimmed, None)
            }
        } else {
            (trimmed, None)
        };

        let effective_job = job_override
            .or(inline_job)
            .or_else(|| Self::extract_job_id(trimmed));

        let place_id = if left_part.chars().all(|c| c.is_ascii_digit()) {
            left_part.parse::<u64>().ok().filter(|&id| id > 0)
        } else if let Some(idx) = left_part.to_ascii_lowercase().find("/games/") {
            let rest = &left_part[idx + "/games/".len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u64>().ok().filter(|&id| id > 0)
        } else {
            Self::extract_place_id(trimmed).filter(|&id| id > 0)
        };

        let pid = place_id.ok_or_else(|| {
            "Could not parse a valid numeric Place ID (try e.g. 286090429 or a roblox.com/games/... URL).".to_string()
        })?;

        if let Some(jid) = effective_job {
            Ok(format!(
                "roblox://experiences/start?placeId={}&gameInstanceId={}",
                pid, jid
            ))
        } else {
            Ok(format!("roblox://experiences/start?placeId={}", pid))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_handshake_summary_variants() {
        let uri_full = "roblox-player:1+launchmode:play+gameinfo:TICKET123+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3FplaceId%3D987654";
        let summary_full = LaunchParams::parse(uri_full).handshake_summary();
        assert!(summary_full.contains("roblox-player"));
        assert!(summary_full.contains("987654"));
        assert!(summary_full.contains("Auth Ticket OK"));

        let deep_link = LaunchParams::parse("roblox://experiences/start?placeId=123456&gameInstanceId=abc-123");
        let summary_deep = deep_link.handshake_summary();
        assert!(summary_deep.contains("123456"));
        assert!(summary_deep.contains("Direct Server"));

        let direct = LaunchParams::default().handshake_summary();
        assert!(direct.contains("Direct Client Launch"));
    }

    #[test]
    fn test_parse_roblox_player_uri() {
        let uri = "roblox-player:1+launchmode:play+gameinfo:TICKET123+launchtime:1700000000+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3Frequest%3DRequestGame%26placeId%3D987654";
        let parsed = LaunchParams::parse(uri);

        assert_eq!(parsed.launch_mode.as_deref(), Some("play"));
        assert_eq!(parsed.ticket.as_deref(), Some("TICKET123"));
        assert_eq!(parsed.place_id, Some(987654));
        assert!(parsed.place_launcher_url.is_some());
    }

    #[test]
    fn test_empty_parse() {
        let parsed = LaunchParams::parse("");
        assert_eq!(parsed.to_exec_args(), vec!["--app".to_string()]);
    }

    #[test]
    fn test_parse_roblox_scheme_with_place_id() {
        let uri = "roblox://experiences/start?placeId=12345678";
        let parsed = LaunchParams::parse(uri);
        assert_eq!(parsed.place_id, Some(12345678));
        assert_eq!(parsed.launch_mode.as_deref(), Some("play"));
        let exec_args = parsed.to_exec_args();
        assert_eq!(exec_args.len(), 1);
        assert!(exec_args[0].starts_with("roblox://experiences/start"));
        assert!(exec_args[0].contains("placeId=12345678"));
    }

    #[test]
    fn test_parse_roblox_scheme_app_fallback() {
        let uri = "roblox://navigation/home";
        let parsed = LaunchParams::parse(uri);
        assert_eq!(parsed.launch_mode.as_deref(), Some("app"));
        assert_eq!(parsed.to_exec_args(), vec!["--app".to_string()]);
    }

    #[test]
    fn test_parse_roblox_scheme_with_job_id() {
        let uri = "roblox://experiences/start?placeId=12345678&gameInstanceId=04216e0f-0dde-4846-9999-abcdef123456";
        let parsed = LaunchParams::parse(uri);
        assert_eq!(parsed.place_id, Some(12345678));
        assert_eq!(parsed.job_id.as_deref(), Some("04216e0f-0dde-4846-9999-abcdef123456"));
        assert_eq!(parsed.launch_mode.as_deref(), Some("play"));
        let exec_args = parsed.to_exec_args();
        assert_eq!(exec_args.len(), 1);
        assert!(exec_args[0].starts_with("roblox://experiences/start"));
        assert!(exec_args[0].contains("04216e0f-0dde-4846-9999-abcdef123456"));
    }

    #[test]
    fn test_parse_roblox_scheme_deeplink_arg_prefix() {
        let raw = "--app --deeplink \"roblox://experiences/start?placeId=1818&gameInstanceId=abc-123-uuid\"";
        let parsed = LaunchParams::parse(raw);
        assert_eq!(parsed.place_id, Some(1818));
        assert_eq!(parsed.job_id.as_deref(), Some("abc-123-uuid"));
        assert_eq!(parsed.launch_mode.as_deref(), Some("play"));
        assert_eq!(parsed.to_exec_args(), vec!["roblox://experiences/start?placeId=1818&gameInstanceId=abc-123-uuid".to_string()]);
    }

    #[test]
    fn test_parse_roblox_scheme_encoded() {
        let raw = "roblox%3A%2F%2Fexperiences%2Fstart%3FplaceId%3D1818%26gameInstanceId%3Dtest-job-id";
        let parsed = LaunchParams::parse(raw);
        assert_eq!(parsed.place_id, Some(1818));
        assert_eq!(parsed.job_id.as_deref(), Some("test-job-id"));
        assert_eq!(parsed.launch_mode.as_deref(), Some("play"));
    }

    #[test]
    fn test_parse_roblox_scheme_preserves_uuid_casing() {
        let uri = "roblox://experiences/start?placeId=999999&gameInstanceId=12345678-ABCD-EF01-2345-6789ABCDEF01";
        let parsed = LaunchParams::parse(uri);
        assert_eq!(parsed.place_id, Some(999999));
        assert_eq!(parsed.job_id.as_deref(), Some("12345678-ABCD-EF01-2345-6789ABCDEF01"));
    }

    #[test]
    fn test_parse_roblox_scheme_place_id_variants() {
        let uri1 = "roblox://experiences/start?place_id=54321&gameId=my-game-id";
        let parsed1 = LaunchParams::parse(uri1);
        assert_eq!(parsed1.place_id, Some(54321));
        assert_eq!(parsed1.job_id.as_deref(), Some("my-game-id"));

        let uri2 = "roblox://experiences/start?placeId:98765&jobId:another-job";
        let parsed2 = LaunchParams::parse(uri2);
        assert_eq!(parsed2.place_id, Some(98765));
        assert_eq!(parsed2.job_id.as_deref(), Some("another-job"));
    }

    #[test]
    fn test_parse_roblox_studio_website_edit_and_auth() {
        let edit_uri = "roblox-studio:1+launchmode:edit+task:EditPlace+placeId:445566+universeId:9988+gameinfo:STUDIO_TICKET+placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx%3Frequest%3DRequestGame%26placeId%3D445566";
        assert!(LaunchParams::is_supported_uri_arg(edit_uri));
        let parsed = LaunchParams::parse(edit_uri);
        assert!(parsed.is_studio);
        assert_eq!(parsed.launch_mode.as_deref(), Some("edit"));
        assert_eq!(parsed.place_id, Some(445566));
        assert_eq!(parsed.ticket.as_deref(), Some("STUDIO_TICKET"));
        assert!(parsed.handshake_summary().contains("roblox-studio"));
        assert!(parsed.handshake_summary().contains("445566"));
        let exec_args = parsed.to_studio_exec_args();
        assert_eq!(exec_args.len(), 1);
        assert_eq!(exec_args[0].to_string_lossy(), edit_uri);

        let auth_uri = "ROBLOX-STUDIO-AUTH:1+code:abc123";
        assert!(LaunchParams::is_supported_uri_arg(auth_uri));
        let parsed_auth = LaunchParams::parse(auth_uri);
        assert!(parsed_auth.is_studio);
        assert_eq!(parsed_auth.launch_mode.as_deref(), Some("auth"));
        assert!(parsed_auth.handshake_summary().contains("roblox-studio-auth"));

        let local_place = LaunchParams::from_studio_place(Some(std::path::Path::new(r"C:\Places\Demo.rbxl")));
        assert!(local_place.is_studio);
        assert!(local_place.handshake_summary().contains("Demo.rbxl"));
        let local_args = local_place.to_studio_exec_args();
        assert_eq!(local_args.len(), 4);
        assert_eq!(local_args[0], "-task");
        assert_eq!(local_args[1], "EditFile");
    }

    #[test]
    fn test_parse_percent_encoded_and_deeplink_roblox_player_uri() {
        let encoded_uri = "roblox-player%3A1%2Blaunchmode%3Aplay%2Bgameinfo%3ATICKET123%2Bplacelauncherurl%3Ahttps%253A%252F%252Fassetgame.roblox.com%252Fgame%252FPlaceLauncher.ashx%253FplaceId%253D123456";
        assert!(LaunchParams::is_supported_uri_arg(encoded_uri));
        let parsed = LaunchParams::parse(encoded_uri);
        assert!(!parsed.is_studio);
        assert_eq!(parsed.launch_mode.as_deref(), Some("play"));
        assert_eq!(parsed.ticket.as_deref(), Some("TICKET123"));
        assert_eq!(parsed.place_id, Some(123456));

        let deeplink_arg = "--deeplink=roblox-player:1+launchmode:play+gameinfo:DL99";
        assert!(LaunchParams::is_supported_uri_arg(deeplink_arg));
        let parsed_dl = LaunchParams::parse(deeplink_arg);
        assert_eq!(parsed_dl.launch_mode.as_deref(), Some("play"));
        assert_eq!(parsed_dl.ticket.as_deref(), Some("DL99"));
    }

    #[test]
    fn test_parse_quick_join_input_variants() {
        assert_eq!(
            LaunchParams::parse_quick_join_input("286090429", None).unwrap(),
            "roblox://experiences/start?placeId=286090429"
        );
        assert_eq!(
            LaunchParams::parse_quick_join_input("286090429:abcd-1234", None).unwrap(),
            "roblox://experiences/start?placeId=286090429&gameInstanceId=abcd-1234"
        );
        assert_eq!(
            LaunchParams::parse_quick_join_input(
                "https://www.roblox.com/games/10449761463/The-Strongest-Battlegrounds",
                Some("srv-99")
            )
            .unwrap(),
            "roblox://experiences/start?placeId=10449761463&gameInstanceId=srv-99"
        );
        assert!(LaunchParams::parse_quick_join_input("not-a-place", None).is_err());
    }

    #[test]
    fn test_protocol_hardening_unicode_deeplink_injection_and_quick_join_scheme_checks() {
        // 1. UTF-8 byte-length-expanding Unicode char 'İ' (U+0130) must not panic extract_job_id
        let unicode_url = "https://example.invalid/\u{0130}\u{0130}/start?placeId=1818&gameInstanceId=AbC-123-XyZ";
        assert_eq!(
            LaunchParams::extract_job_id(unicode_url).as_deref(),
            Some("AbC-123-XyZ")
        );
        assert_eq!(LaunchParams::extract_place_id(unicode_url), Some(1818));

        // 2. roblox-player: --deeplink and percent-encoded '+' preservation + UTF-8 decoding + trailing %X
        let dl = LaunchParams::parse("--deeplink=roblox-player:1+launchmode:play+gameinfo:TK1");
        assert_eq!(dl.raw, "roblox-player:1+launchmode:play+gameinfo:TK1");
        assert_eq!(
            dl.to_exec_args(),
            vec!["roblox-player:1+launchmode:play+gameinfo:TK1".to_string()]
        );

        let encoded_plus = "roblox-player%3A1+launchmode%3Aplay+gameinfo%3ATOKEN1";
        let parsed_plus = LaunchParams::parse(encoded_plus);
        assert_eq!(parsed_plus.raw, "roblox-player:1+launchmode:play+gameinfo:TOKEN1");
        assert_eq!(parsed_plus.launch_mode.as_deref(), Some("play"));
        assert_eq!(parsed_plus.ticket.as_deref(), Some("TOKEN1"));
        assert_eq!(
            parsed_plus.to_exec_args(),
            vec!["roblox-player:1+launchmode:play+gameinfo:TOKEN1".to_string()]
        );

        // UTF-8 percent decoding (no mojibake) and verbatim preservation of truncated trailing %A
        assert_eq!(LaunchParams::url_decode("%E6%97%A5%E6%9C%AC%E8%AA%9E"), "日本語");
        assert_eq!(LaunchParams::url_decode("abc+def%2"), "abc+def%2");
        assert_eq!(LaunchParams::url_decode("abc%"), "abc%");

        // Mid-URI '--deeplink' must NOT be stripped when raw arg does not start with '-'
        let mid_uri = "roblox-player:1+launchmode:play+extra:--deeplink+gameinfo:KEEPME";
        let parsed_mid = LaunchParams::parse(mid_uri);
        assert_eq!(parsed_mid.raw, mid_uri);
        assert_eq!(parsed_mid.launch_mode.as_deref(), Some("play"));
        assert_eq!(parsed_mid.ticket.as_deref(), Some("KEEPME"));

        // 3. to_exec_args & to_studio_exec_args reject arbitrary --flag injection and control chars
        let injected = LaunchParams::parse("--evil-flag");
        assert_eq!(injected.to_exec_args(), vec!["--app".to_string()]);
        assert!(injected.to_studio_exec_args().is_empty());

        let ctrl_player = LaunchParams {
            raw: "roblox-player:1+launchmode:play\r\n--bad".to_string(),
            ..Default::default()
        };
        assert_eq!(ctrl_player.to_exec_args(), vec!["--app".to_string()]);

        let ctrl_studio = LaunchParams {
            raw: "roblox-studio:1+launchmode:edit\0--bad".to_string(),
            is_studio: true,
            ..Default::default()
        };
        assert!(ctrl_studio.to_studio_exec_args().is_empty());

        // 4. parse_quick_join_input rejects roblox-studio: and roblox-studio-auth:
        assert!(LaunchParams::parse_quick_join_input("roblox-studio:1+placeId:445566", None).is_err());
        assert!(LaunchParams::parse_quick_join_input("roblox-studio-auth:1+code:abc", None).is_err());
        assert!(LaunchParams::parse_quick_join_input("roblox-studio%3A1+placeId%3A445566", None).is_err());
        assert!(LaunchParams::parse_quick_join_input("--deeplink=roblox-studio:1+placeId:445566", None).is_err());
        assert_eq!(
            LaunchParams::parse_quick_join_input("roblox://experiences/start?placeId=1818", None).unwrap(),
            "roblox://experiences/start?placeId=1818"
        );
        assert_eq!(
            LaunchParams::parse_quick_join_input("roblox-player:1+launchmode:play", None).unwrap(),
            "roblox-player:1+launchmode:play"
        );
    }

    #[test]
    fn test_rustudio_args_for_website_edit_auth_local_file_and_blank() {
        // 1. Website Edit URI with PlaceId & UniverseId -> `--open-roblox <place_id>`
        let edit_uri = "roblox-studio:1+launchmode:edit+task:EditPlace+placeId:101225787418195+universeId:9883450646+gameinfo:STUDIO_TICKET";
        let parsed = LaunchParams::parse(edit_uri);
        assert!(parsed.is_studio);
        assert!(!parsed.is_studio_auth());
        assert_eq!(parsed.place_id, Some(101225787418195));
        assert_eq!(
            parsed.to_rustudio_exec_args(),
            vec![
                std::ffi::OsString::from("--open-roblox"),
                std::ffi::OsString::from("101225787418195"),
            ]
        );

        // 2. Percent-encoded roblox-studio URI with placelauncherurl
        let enc_edit = "roblox-studio%3A1%2Blaunchmode%3Aedit%2Bplacelauncherurl%3Ahttps%253A%252F%252Fassetgame.roblox.com%252Fgame%252FPlaceLauncher.ashx%253FplaceId%253D118452137375795";
        let parsed_enc = LaunchParams::parse(enc_edit);
        assert!(parsed_enc.is_studio);
        assert_eq!(parsed_enc.place_id, Some(118452137375795));
        assert_eq!(
            parsed_enc.to_rustudio_exec_args(),
            vec![
                std::ffi::OsString::from("--open-roblox"),
                std::ffi::OsString::from("118452137375795"),
            ]
        );

        // 3. OAuth callback MUST be identified as auth and never produce RuStudio open args
        let auth_uri = "roblox-studio-auth:1+code:oauth_secret_code";
        let parsed_auth = LaunchParams::parse(auth_uri);
        assert!(parsed_auth.is_studio);
        assert!(parsed_auth.is_studio_auth());
        assert!(parsed_auth.to_rustudio_exec_args().is_empty());

        // 4. Local .rbxl and .rbxm files pass directly as positional [FILE] (native RuStudio support)
        let local_rbxm = LaunchParams::from_studio_place(Some(std::path::Path::new(r"C:\Models\Sword.rbxm")));
        assert_eq!(
            local_rbxm.to_rustudio_exec_args(),
            vec![std::ffi::OsString::from(r"C:\Models\Sword.rbxm")]
        );

        // 5. Blank Studio launch opens RuStudio Home screen with zero args
        let blank = LaunchParams::from_studio_place(None);
        assert!(blank.to_rustudio_exec_args().is_empty());

        // 6. Direct Place ID / URL parsing for "Edit in RuStudio"
        assert_eq!(
            LaunchParams::parse_studio_edit_place_id("101225787418195").unwrap(),
            101225787418195
        );
        assert_eq!(
            LaunchParams::parse_studio_edit_place_id(
                "https://www.roblox.com/games/101225787418195/World-Mandate"
            )
            .unwrap(),
            101225787418195
        );
        assert_eq!(
            LaunchParams::parse_studio_edit_place_id(
                "https://create.roblox.com/dashboard/creations/experiences/9883450646/places/101225787418195/configure"
            )
            .unwrap(),
            101225787418195
        );
        assert_eq!(
            LaunchParams::parse_studio_edit_place_id("101225787418195:job-abc").unwrap(),
            101225787418195
        );
        assert_eq!(
            LaunchParams::parse_studio_edit_place_id(edit_uri).unwrap(),
            101225787418195
        );
        assert!(LaunchParams::parse_studio_edit_place_id("not-a-valid-place").is_err());
    }
}
