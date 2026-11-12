#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaunchParams {
    pub raw: String,
    pub launch_mode: Option<String>,
    pub ticket: Option<String>,
    pub place_launcher_url: Option<String>,
    pub place_id: Option<u64>,
    pub job_id: Option<String>,
    pub launch_time: Option<String>,
}

impl LaunchParams {
    pub fn parse(raw_arg: &str) -> Self {
        let trimmed = raw_arg.trim_matches('"').trim_matches('\'').trim();
        let mut params = LaunchParams {
            raw: trimmed.to_string(),
            ..Default::default()
        };

        // Normalize if prefixed with --app or --deeplink
        let stripped = if let Some(idx) = trimmed.find("--deeplink") {
            let after = &trimmed[idx + "--deeplink".len()..];
            after.trim_matches(|c: char| c.is_whitespace() || c == '=' || c == '"' || c == '\'')
        } else {
            trimmed
        };

        // Handle percent-encoded roblox%3A scheme
        let normalized = if stripped.starts_with("roblox%3A") || stripped.starts_with("roblox%3a") {
            Self::url_decode(stripped)
        } else {
            stripped.to_string()
        };

        if normalized.starts_with("roblox:") {
            let query = normalized.trim_start_matches("roblox://").trim_start_matches("roblox:");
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

        if !trimmed.starts_with("roblox-player:") {
            return params;
        }

        let payload = &trimmed["roblox-player:".len()..];
        // The payload usually starts with "1+" or similar version prefix
        let parts: Vec<&str> = payload.split('+').collect();

        for part in parts {
            if let Some((key, val)) = part.split_once(':') {
                let decoded_val = Self::url_decode(val);
                match key.to_lowercase().as_str() {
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
        let lower = url_str.to_lowercase();
        let patterns = ["placeid=", "place_id=", "placeid:"];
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

    pub fn extract_job_id(url_str: &str) -> Option<String> {
        let lower = url_str.to_lowercase();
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

    /// Concise human-readable description of the active launch handshake for the splash HUD.
    pub fn handshake_summary(&self) -> String {
        let lower = self.raw.to_ascii_lowercase();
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
        if clean.starts_with("roblox-player:") {
            vec![clean.to_string()]
        } else if clean.starts_with("roblox:") {
            vec![clean.to_string()]
        } else if !clean.is_empty() {
            vec![clean.to_string()]
        } else {
            vec!["--app".to_string()]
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
}
