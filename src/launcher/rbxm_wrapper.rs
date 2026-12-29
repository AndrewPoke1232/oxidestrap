//! Deterministic, lossless `.rbxm` / `.rbxmx` Roblox Studio Model Opener.
//!
//! Roblox Studio's `-task EditFile -localPlaceFile` CLI accepts Place files (`.rbxl` / `.rbxlx`)
//! containing top-level DataModel services (`Workspace`, `Lighting`, `StarterGui`, etc.),
//! whereas Model files (`.rbxm` / `.rbxmx`) contain root-level instances parented to `-1`.
//!
//! Rather than deserializing every property through a reflection schema (which breaks whenever
//! Roblox introduces new engine property types), this module wraps binary `.rbxm` files at the
//! chunk layer:
//!   - Every `META`, `SSTR`, `INST`, and `PROP` chunk is preserved bit-for-bit verbatim.
//!   - Original `class_id`s and `referent` IDs are untouched so every `Ref` property stays valid.
//!   - Only `INST` headers and `PRNT` are decompressed (supporting Raw, LZ4 block, and Zstd).
//!   - Missing core DataModel services (`object_format = 1`) are injected with fresh IDs and
//!     `-1` model roots are deterministically routed (`Workspace`, `StarterGui`, `Lighting`, or
//!     DataModel root for service instances).
//!   - XML `.rbxmx` files (including XML files misnamed `.rbxm`) are detected by magic bytes and
//!     wrapped losslessly into `.rbxlx`.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

const ROBLOX_BINARY_MAGIC: &[u8; 14] = b"<roblox!\x89\xff\r\n\x1a\n";
const ZSTD_FRAME_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

const MAX_INPUT_FILE_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB safety cap
const MAX_SINGLE_DECOMPRESSED_CHUNK: usize = 64 * 1024 * 1024; // 64 MiB per INST/PRNT chunk
const MAX_TOTAL_DECOMPRESSED_BUDGET: usize = 64 * 1024 * 1024; // 64 MiB total INST+PRNT budget
const MAX_PREVIEW_SESSIONS_TO_KEEP: usize = 30;
const STALE_PREVIEW_MAX_AGE_SECS: u64 = 7 * 24 * 60 * 60;

/// Core DataModel services guaranteed to exist in every wrapped preview `.rbxl`.
const CORE_PLACE_SERVICES: &[&str] = &[
    "Workspace",
    "Lighting",
    "Players",
    "ReplicatedFirst",
    "ReplicatedStorage",
    "ServerScriptService",
    "ServerStorage",
    "StarterGui",
    "StarterPack",
    "StarterPlayer",
    "SoundService",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedStudioFile {
    pub launch_path: PathBuf,
    pub original_path: PathBuf,
    pub was_wrapped: bool,
    pub format_label: &'static str,
    pub root_instance_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RootTargetService {
    DataModelRoot,
    Workspace,
    StarterGui,
    Lighting,
}

/// Returns `true` if `path` ends with a Roblox Studio place or model extension
/// (`.rbxl`, `.rbxlx`, `.rbxm`, `.rbxmx`, ASCII case-insensitive).
pub fn is_supported_studio_file_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("rbxl" | "rbxlx" | "rbxm" | "rbxmx")
    )
}

/// Returns `true` if `path` ends with a Roblox Studio model extension (`.rbxm` or `.rbxmx`).
pub fn is_model_file_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("rbxm" | "rbxmx")
    )
}

fn is_datamodel_service(class_name: &str) -> bool {
    matches!(
        class_name,
        "Workspace"
            | "Lighting"
            | "Players"
            | "ReplicatedFirst"
            | "ReplicatedStorage"
            | "ServerScriptService"
            | "ServerStorage"
            | "StarterGui"
            | "StarterPack"
            | "StarterPlayer"
            | "SoundService"
            | "Teams"
            | "Chat"
            | "TextChatService"
            | "MaterialService"
            | "LocalizationService"
            | "TestService"
            | "VoiceChatService"
            | "ProximityPromptService"
            | "CollectionService"
            | "TweenService"
            | "RunService"
            | "UserInputService"
            | "ContextActionService"
            | "HttpService"
            | "DataStoreService"
            | "PhysicsService"
            | "PathfindingService"
            | "Debris"
            | "InsertService"
            | "AssetService"
            | "BadgeService"
            | "MarketplaceService"
            | "MemoryStoreService"
            | "MessagingService"
            | "PolicyService"
            | "SocialService"
            | "TeleportService"
            | "VRService"
            | "GuiService"
            | "HapticService"
            | "GamepadService"
            | "Keyframes"
            | "KeyframeSequenceProvider"
            | "AnimationClipProvider"
            | "AvatarEditorService"
            | "AvatarSettings"
            | "AdService"
            | "AnalyticsService"
            | "ExperienceNotificationService"
            | "GroupService"
            | "NetworkClient"
            | "NetworkServer"
            | "Packages"
            | "PermissionsService"
            | "PlayerEmulatorService"
            | "StudioData"
            | "VideoCaptureService"
    )
}

fn route_root_class(class_name: &str) -> RootTargetService {
    if is_datamodel_service(class_name) {
        RootTargetService::DataModelRoot
    } else if class_name == "ScreenGui" {
        RootTargetService::StarterGui
    } else if matches!(
        class_name,
        "Sky"
            | "Atmosphere"
            | "BloomEffect"
            | "BlurEffect"
            | "ColorCorrectionEffect"
            | "DepthOfFieldEffect"
            | "SunRaysEffect"
    ) {
        RootTargetService::Lighting
    } else {
        RootTargetService::Workspace
    }
}

/// Validates and prepares any `.rbxl`, `.rbxlx`, `.rbxm`, or `.rbxmx` path for Roblox Studio.
///
/// - `.rbxl` / `.rbxlx` files pass straight through unchanged.
/// - `.rbxm` / `.rbxmx` files are detected by magic bytes (binary vs XML), wrapped losslessly
///   into a collision-free preview `.rbxl` / `.rbxlx` under `Paths::rbxm_workspace_dir()`,
///   and the original model file is never modified.
pub fn prepare_studio_file_for_launch(source_path: &Path) -> Result<PreparedStudioFile, String> {
    if !source_path.exists() {
        return Err(format!(
            "Studio file not found at {}",
            source_path.display()
        ));
    }
    let meta = fs::metadata(source_path)
        .map_err(|e| format!("Could not read Studio file metadata ({}): {}", source_path.display(), e))?;
    if !meta.is_file() {
        return Err(format!(
            "Studio path is not a regular file: {}",
            source_path.display()
        ));
    }

    if !is_model_file_path(source_path) {
        let format_label = if source_path
            .extension()
            .and_then(|e| e.to_str())
            .map_or(false, |e| e.eq_ignore_ascii_case("rbxlx"))
        {
            "Roblox XML Place (.rbxlx)"
        } else {
            "Roblox Binary Place (.rbxl)"
        };
        return Ok(PreparedStudioFile {
            launch_path: source_path.to_path_buf(),
            original_path: source_path.to_path_buf(),
            was_wrapped: false,
            format_label,
            root_instance_count: 0,
        });
    }

    if meta.len() == 0 {
        return Err(format!(
            "Roblox model file is empty (0 bytes): {}",
            source_path.display()
        ));
    }
    if meta.len() > MAX_INPUT_FILE_BYTES {
        return Err(format!(
            "Roblox model file exceeds 256 MB safety limit ({} bytes): {}",
            meta.len(),
            source_path.display()
        ));
    }

    let raw_bytes = fs::read(source_path)
        .map_err(|e| format!("Failed to read model file {}: {}", source_path.display(), e))?;

    let (wrapped_bytes, out_ext, format_label, root_count) =
        if raw_bytes.starts_with(ROBLOX_BINARY_MAGIC) {
            let (out, roots) = wrap_binary_rbxm_bytes(&raw_bytes)?;
            (out, "rbxl", "Roblox Binary Model (.rbxm)", roots)
        } else if is_xml_roblox_header(&raw_bytes) {
            let (out, roots) = wrap_xml_rbxmx_bytes(&raw_bytes)?;
            (out, "rbxlx", "Roblox XML Model (.rbxmx)", roots)
        } else {
            return Err(format!(
                "File '{}' is not a valid Roblox binary (.rbxm) or XML (.rbxmx) model (unrecognized header).",
                source_path.display()
            ));
        };

    let workspace_root = crate::config::Paths::rbxm_workspace_dir();
    fs::create_dir_all(&workspace_root).map_err(|e| {
        format!(
            "Failed to create OxideStrap RBXM preview workspace directory {:?}: {}",
            workspace_root, e
        )
    })?;

    // Best-effort cleanup of old unlocked preview files before creating a new session
    prune_stale_rbxm_workspaces(&workspace_root);

    let session_dir = workspace_root.join(compute_source_key(source_path, &meta));
    fs::create_dir_all(&session_dir).map_err(|e| {
        format!(
            "Failed to create RBXM preview session directory {:?}: {}",
            session_dir, e
        )
    })?;

    let stem = sanitize_windows_stem(
        source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Model"),
    );

    let launch_path = write_collision_free_preview(&session_dir, &stem, out_ext, &wrapped_bytes)?;

    Ok(PreparedStudioFile {
        launch_path,
        original_path: source_path.to_path_buf(),
        was_wrapped: true,
        format_label,
        root_instance_count: root_count,
    })
}

fn compute_source_key(source_path: &Path, meta: &fs::Metadata) -> String {
    let canonical = fs::canonicalize(source_path).unwrap_or_else(|_| source_path.to_path_buf());
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().to_ascii_lowercase().as_bytes());
    hasher.update(b"|");
    hasher.update(meta.len().to_le_bytes());
    hasher.update(b"|");
    hasher.update(mtime_nanos.to_le_bytes());
    let digest = hasher.finalize();
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    )
}

fn sanitize_windows_stem(raw: &str) -> String {
    let mut cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    cleaned = cleaned.trim_matches(|c: char| c.is_whitespace() || c == '.').to_string();
    if cleaned.is_empty() {
        return "Model".to_string();
    }
    // Clamp to 64 chars so full path stays well under Windows MAX_PATH
    let clamped: String = cleaned.chars().take(64).collect();
    let trimmed = clamped.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    if trimmed.is_empty() {
        return "Model".to_string();
    }
    let upper = trimmed.to_ascii_uppercase();
    let base_before_dot = upper.split('.').next().unwrap_or("").trim_end();
    let is_reserved = matches!(
        base_before_dot,
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        format!("_{}", trimmed)
    } else {
        trimmed.to_string()
    }
}

fn write_collision_free_preview(
    session_dir: &Path,
    stem: &str,
    ext: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    for attempt in 1..=999u32 {
        let filename = if attempt == 1 {
            format!("{} [RBXM Preview].{}", stem, ext)
        } else {
            format!("{} [RBXM Preview] ({}).{}", stem, attempt, ext)
        };
        let candidate = session_dir.join(&filename);
        match OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(bytes).and_then(|_| file.flush()) {
                    let _ = fs::remove_file(&candidate);
                    return Err(format!(
                        "Failed writing RBXM preview place file {:?}: {}",
                        candidate, e
                    ));
                }
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!(
                    "Failed creating RBXM preview place file {:?}: {}",
                    candidate, e
                ));
            }
        }
    }
    Err("Too many simultaneous RBXM preview files exist for this model. Close older preview windows or clear %LocalAppData%\\OxideStrap\\rbxm_workspace.".to_string())
}

fn latest_tree_mtime(path: &Path, depth: usize) -> SystemTime {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return UNIX_EPOCH;
    };
    let mut latest = meta.modified().unwrap_or(UNIX_EPOCH);
    if depth >= 8 || !meta.file_type().is_dir() || meta.file_type().is_symlink() {
        return latest;
    }
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let child_mtime = latest_tree_mtime(&entry.path(), depth + 1);
            if child_mtime > latest {
                latest = child_mtime;
            }
        }
    }
    latest
}

fn is_edited_preview_place_file(path: &Path) -> bool {
    let is_place = matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("rbxl" | "rbxlx")
    );
    if !is_place {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() {
        return false;
    }
    match (meta.created(), meta.modified()) {
        (Ok(created), Ok(modified)) => modified
            .duration_since(created)
            .map_or(false, |d| d >= Duration::from_secs(2)),
        _ => false,
    }
}

fn prune_session_dir_preserving_edited(dir: &Path, depth: usize) {
    if depth >= 8 {
        return;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_type().is_dir() {
                prune_session_dir_preserving_edited(&p, depth + 1);
                let _ = fs::remove_dir(&p);
            } else if !is_edited_preview_place_file(&p) {
                let _ = fs::remove_file(&p);
            }
        }
    }
    let _ = fs::remove_dir(dir);
}

fn prune_stale_rbxm_workspaces(workspace_root: &Path) {
    let Ok(entries) = fs::read_dir(workspace_root) else {
        return;
    };
    let now = SystemTime::now();
    let mut dirs: Vec<(PathBuf, SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let modified = latest_tree_mtime(&path, 0);
        dirs.push((path, modified));
    }
    // Sort newest first
    dirs.sort_by(|a, b| b.1.cmp(&a.1));

    for (idx, (path, modified)) in dirs.into_iter().enumerate() {
        let too_old = now
            .duration_since(modified)
            .map_or(false, |age| age >= Duration::from_secs(STALE_PREVIEW_MAX_AGE_SECS));
        if idx >= MAX_PREVIEW_SESSIONS_TO_KEEP || too_old {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.file_type().is_dir() {
                prune_session_dir_preserving_edited(&path, 0);
            } else if !is_edited_preview_place_file(&path) {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

// ============================================================================
// Binary `.rbxm` -> `.rbxl` Lossless Chunk-Preserving Wrapper
// ============================================================================

struct RawChunk<'a> {
    name: [u8; 4],
    compressed_len: u32,
    uncompressed_len: u32,
    reserved: u32,
    payload: &'a [u8],
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, String> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| "Unexpected EOF reading u16 in Roblox binary file.".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| "Unexpected EOF reading u32 in Roblox binary file.".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Bounds-checked pure-Rust LZ4 raw block decoder (RFC / LZ4 block format used by Roblox binary chunks).
fn lz4_decompress_block(src: &[u8], expected_len: usize) -> Result<Vec<u8>, String> {
    if expected_len > MAX_SINGLE_DECOMPRESSED_CHUNK {
        return Err(format!(
            "LZ4 chunk uncompressed length ({}) exceeds 64 MB safety cap.",
            expected_len
        ));
    }
    let mut out = Vec::with_capacity(expected_len.min(src.len().saturating_mul(8).max(4096)));
    let mut ip: usize = 0;

    while ip < src.len() {
        let token = src[ip];
        ip += 1;

        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                let extra = *src
                    .get(ip)
                    .ok_or_else(|| "Truncated LZ4 literal length extension.".to_string())?;
                ip += 1;
                lit_len = lit_len
                    .checked_add(extra as usize)
                    .ok_or_else(|| "LZ4 literal length overflow.".to_string())?;
                if extra != 255 {
                    break;
                }
            }
        }

        let lit_end = ip
            .checked_add(lit_len)
            .ok_or_else(|| "LZ4 literal bounds overflow.".to_string())?;
        let lit_slice = src
            .get(ip..lit_end)
            .ok_or_else(|| "Truncated LZ4 literal payload.".to_string())?;
        if out.len().saturating_add(lit_slice.len()) > expected_len {
            return Err("LZ4 literal payload exceeds declared uncompressed chunk length.".to_string());
        }
        out.extend_from_slice(lit_slice);
        ip = lit_end;

        // Per LZ4 block format, the last sequence contains only literals.
        if ip >= src.len() {
            break;
        }

        let offset = read_u16_le(src, ip)? as usize;
        ip += 2;
        if offset == 0 || offset > out.len() {
            return Err(format!(
                "Corrupt LZ4 match offset {} at output position {}.",
                offset,
                out.len()
            ));
        }

        let mut match_len = ((token & 0x0F) as usize) + 4;
        if (token & 0x0F) == 15 {
            loop {
                let extra = *src
                    .get(ip)
                    .ok_or_else(|| "Truncated LZ4 match length extension.".to_string())?;
                ip += 1;
                match_len = match_len
                    .checked_add(extra as usize)
                    .ok_or_else(|| "LZ4 match length overflow.".to_string())?;
                if extra != 255 {
                    break;
                }
            }
        }

        if out.len().saturating_add(match_len) > expected_len {
            return Err("LZ4 match copy exceeds declared uncompressed chunk length.".to_string());
        }
        for _ in 0..match_len {
            let b = out[out.len() - offset];
            out.push(b);
        }
    }

    if out.len() != expected_len {
        return Err(format!(
            "LZ4 decompressed size mismatch (got {} bytes, header declared {} bytes).",
            out.len(),
            expected_len
        ));
    }
    Ok(out)
}

fn zstd_decompress_chunk(src: &[u8], expected_len: usize) -> Result<Vec<u8>, String> {
    if expected_len > MAX_SINGLE_DECOMPRESSED_CHUNK {
        return Err(format!(
            "Zstd chunk uncompressed length ({}) exceeds 64 MB safety cap.",
            expected_len
        ));
    }
    let mut decoder = ruzstd::StreamingDecoder::new(Cursor::new(src))
        .map_err(|e| format!("Invalid Zstd frame in Roblox binary chunk: {}", e))?;
    let mut out = Vec::with_capacity(expected_len.min(src.len().saturating_mul(8).max(4096)));
    // Read at most expected_len + 1 bytes to detect oversized decompression bombs cleanly.
    let mut limited = (&mut decoder).take((expected_len as u64).saturating_add(1));
    limited
        .read_to_end(&mut out)
        .map_err(|e| format!("Failed decompressing Zstd Roblox binary chunk: {}", e))?;
    if out.len() != expected_len {
        return Err(format!(
            "Zstd decompressed size mismatch (got {} bytes, header declared {} bytes).",
            out.len(),
            expected_len
        ));
    }
    Ok(out)
}

fn decompress_chunk_payload(
    chunk: &RawChunk<'_>,
    total_budget: &mut usize,
) -> Result<Vec<u8>, String> {
    let expected = chunk.uncompressed_len as usize;
    if expected > MAX_SINGLE_DECOMPRESSED_CHUNK {
        return Err(format!(
            "Chunk {:?} uncompressed length ({} bytes) exceeds 64 MB safety cap.",
            String::from_utf8_lossy(&chunk.name),
            expected
        ));
    }
    let new_total = total_budget
        .checked_add(expected)
        .ok_or_else(|| "Total decompressed chunk budget overflow.".to_string())?;
    if new_total > MAX_TOTAL_DECOMPRESSED_BUDGET {
        return Err(format!(
            "Total decompressed INST/PRNT budget exceeded 64 MB cap ({} bytes).",
            new_total
        ));
    }
    *total_budget = new_total;

    if chunk.compressed_len == 0 {
        if chunk.payload.len() != expected {
            return Err("Uncompressed chunk payload size mismatch.".to_string());
        }
        return Ok(chunk.payload.to_vec());
    }

    if chunk.payload.len() >= 4 && chunk.payload[..4] == ZSTD_FRAME_MAGIC {
        zstd_decompress_chunk(chunk.payload, expected)
    } else {
        lz4_decompress_block(chunk.payload, expected)
    }
}

fn decode_interleaved_referents(buf: &[u8], count: usize) -> Result<Vec<i32>, String> {
    let needed = count
        .checked_mul(4)
        .ok_or_else(|| "Referent count integer overflow.".to_string())?;
    if buf.len() < needed {
        return Err("Truncated interleaved referent array.".to_string());
    }
    let mut out = Vec::with_capacity(count);
    let mut acc: i32 = 0;
    for i in 0..count {
        let u = u32::from_be_bytes([
            buf[i],
            buf[count + i],
            buf[2 * count + i],
            buf[3 * count + i],
        ]);
        let delta = ((u >> 1) as i32) ^ (-((u & 1) as i32));
        acc = acc.wrapping_add(delta);
        out.push(acc);
    }
    Ok(out)
}

fn encode_interleaved_referents(values: &[i32]) -> Vec<u8> {
    let n = values.len();
    let mut out = vec![0u8; n * 4];
    let mut prev: i32 = 0;
    for (i, &val) in values.iter().enumerate() {
        let delta = val.wrapping_sub(prev);
        prev = val;
        let zz = ((delta << 1) ^ (delta >> 31)) as u32;
        let be = zz.to_be_bytes();
        out[i] = be[0];
        out[n + i] = be[1];
        out[2 * n + i] = be[2];
        out[3 * n + i] = be[3];
    }
    out
}

fn build_service_inst_chunk(class_id: u32, class_name: &str, referent: i32) -> Vec<u8> {
    let name_bytes = class_name.as_bytes();
    let mut payload = Vec::with_capacity(4 + 4 + name_bytes.len() + 1 + 4 + 4 + 1);
    payload.extend_from_slice(&class_id.to_le_bytes());
    payload.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
    payload.extend_from_slice(name_bytes);
    payload.push(1u8); // object_format = 1 (DataModel service)
    payload.extend_from_slice(&1u32.to_le_bytes()); // instance_count = 1
    payload.extend_from_slice(&encode_interleaved_referents(&[referent]));
    payload.push(1u8); // service marker = 0x01 (root DataModel service)

    encode_uncompressed_chunk(*b"INST", &payload)
}

fn build_prnt_chunk(children: &[i32], parents: &[i32]) -> Vec<u8> {
    let count = children.len();
    let mut payload = Vec::with_capacity(5 + count * 8);
    payload.push(0u8); // PRNT version = 0
    payload.extend_from_slice(&(count as u32).to_le_bytes());
    payload.extend_from_slice(&encode_interleaved_referents(children));
    payload.extend_from_slice(&encode_interleaved_referents(parents));

    encode_uncompressed_chunk(*b"PRNT", &payload)
}

fn encode_uncompressed_chunk(name: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + payload.len());
    out.extend_from_slice(&name);
    out.extend_from_slice(&0u32.to_le_bytes()); // compressed_len = 0 (raw)
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // reserved = 0
    out.extend_from_slice(payload);
    out
}

fn write_verbatim_chunk(out: &mut Vec<u8>, chunk: &RawChunk<'_>) {
    out.extend_from_slice(&chunk.name);
    out.extend_from_slice(&chunk.compressed_len.to_le_bytes());
    out.extend_from_slice(&chunk.uncompressed_len.to_le_bytes());
    out.extend_from_slice(&chunk.reserved.to_le_bytes());
    out.extend_from_slice(chunk.payload);
}

/// Losslessly wraps a Roblox binary `.rbxm` payload into a valid `.rbxl` place payload.
///
/// Returns `(rbxl_bytes, model_root_instance_count)`.
pub fn wrap_binary_rbxm_bytes(input: &[u8]) -> Result<(Vec<u8>, usize), String> {
    if input.len() < 32 {
        return Err("Roblox binary file is truncated (shorter than 32-byte header).".to_string());
    }
    if &input[..14] != ROBLOX_BINARY_MAGIC {
        return Err("Invalid Roblox binary header magic.".to_string());
    }
    let version = read_u16_le(input, 14)?;
    if version != 0 {
        return Err(format!(
            "Unsupported Roblox binary format version {} (expected 0).",
            version
        ));
    }
    let orig_class_count = read_u32_le(input, 16)?;
    let orig_instance_count = read_u32_le(input, 20)?;
    let header_reserved = &input[24..32];

    let mut chunks: Vec<RawChunk<'_>> = Vec::new();
    let mut off: usize = 32;
    let mut saw_end = false;

    while off < input.len() {
        let header_end = off
            .checked_add(16)
            .ok_or_else(|| "Chunk offset overflow.".to_string())?;
        if header_end > input.len() {
            return Err("Truncated chunk header in Roblox binary file.".to_string());
        }
        let name = [input[off], input[off + 1], input[off + 2], input[off + 3]];
        let compressed_len = read_u32_le(input, off + 4)?;
        let uncompressed_len = read_u32_le(input, off + 8)?;
        let reserved = read_u32_le(input, off + 12)?;
        let data_len = if compressed_len == 0 {
            uncompressed_len as usize
        } else {
            compressed_len as usize
        };
        let payload_end = header_end
            .checked_add(data_len)
            .ok_or_else(|| "Chunk payload length overflow.".to_string())?;
        if payload_end > input.len() {
            return Err(format!(
                "Truncated payload for chunk {:?} (expected {} bytes).",
                String::from_utf8_lossy(&name),
                data_len
            ));
        }

        chunks.push(RawChunk {
            name,
            compressed_len,
            uncompressed_len,
            reserved,
            payload: &input[header_end..payload_end],
        });
        off = payload_end;

        if &name == b"END\0" {
            saw_end = true;
            break;
        }
    }

    if !saw_end {
        return Err("Roblox binary file is truncated (missing END chunk).".to_string());
    }

    let mut decompressed_budget: usize = 0;
    let mut referent_class: HashMap<i32, String> = HashMap::new();
    let mut prnt_children: Vec<i32> = Vec::new();
    let mut prnt_parents: Vec<i32> = Vec::new();
    let mut saw_prnt = false;

    for chunk in &chunks {
        match &chunk.name {
            b"INST" => {
                let raw = decompress_chunk_payload(chunk, &mut decompressed_budget)?;
                if raw.len() < 13 {
                    return Err("Corrupt INST chunk (shorter than minimum header).".to_string());
                }
                let class_id = read_u32_le(&raw, 0)?;
                if class_id >= orig_class_count {
                    return Err(format!(
                        "Corrupt INST chunk: class_id {} >= header class_count {}.",
                        class_id, orig_class_count
                    ));
                }
                let name_len = read_u32_le(&raw, 4)? as usize;
                let name_end = 8usize
                    .checked_add(name_len)
                    .ok_or_else(|| "INST class_name length overflow.".to_string())?;
                let name_bytes = raw
                    .get(8..name_end)
                    .ok_or_else(|| "Truncated class_name in INST chunk.".to_string())?;
                let class_name = std::str::from_utf8(name_bytes)
                    .map_err(|_| "Non-UTF-8 class_name in INST chunk.".to_string())?
                    .to_string();

                let object_format = *raw
                    .get(name_end)
                    .ok_or_else(|| "Truncated object_format in INST chunk.".to_string())?;
                if object_format != 0 && object_format != 1 {
                    return Err(format!(
                        "Unsupported INST object_format {} for class {}.",
                        object_format, class_name
                    ));
                }
                let count = read_u32_le(&raw, name_end + 1)? as usize;
                let refs_start = name_end + 5;
                let refs_bytes_len = count
                    .checked_mul(4)
                    .ok_or_else(|| "INST referent count overflow.".to_string())?;
                let refs_end = refs_start
                    .checked_add(refs_bytes_len)
                    .ok_or_else(|| "INST referent bounds overflow.".to_string())?;
                let refs_slice = raw
                    .get(refs_start..refs_end)
                    .ok_or_else(|| "Truncated referents array in INST chunk.".to_string())?;
                if object_format == 1 {
                    let markers_end = refs_end
                        .checked_add(count)
                        .ok_or_else(|| "INST service marker overflow.".to_string())?;
                    if raw.len() < markers_end {
                        return Err("Truncated service markers in INST chunk.".to_string());
                    }
                }

                let refs = decode_interleaved_referents(refs_slice, count)?;
                for r in refs {
                    if r < 0 || (r as u32) >= orig_instance_count {
                        return Err(format!(
                            "Corrupt INST referent {} outside 0..{} for class {}.",
                            r, orig_instance_count, class_name
                        ));
                    }
                    referent_class.insert(r, class_name.clone());
                }
            }
            b"PRNT" => {
                if saw_prnt {
                    return Err("Duplicate PRNT chunk in Roblox binary file.".to_string());
                }
                saw_prnt = true;
                let raw = decompress_chunk_payload(chunk, &mut decompressed_budget)?;
                if raw.len() < 5 {
                    return Err("Truncated PRNT chunk header.".to_string());
                }
                let prnt_ver = raw[0];
                if prnt_ver != 0 {
                    return Err(format!("Unsupported PRNT version {}.", prnt_ver));
                }
                let count = read_u32_le(&raw, 1)? as usize;
                let expected_size = count
                    .checked_mul(8)
                    .and_then(|n| n.checked_add(5))
                    .ok_or_else(|| "PRNT chunk size overflow.".to_string())?;
                if raw.len() != expected_size {
                    return Err(format!(
                        "Corrupt PRNT chunk length {} (expected {} for {} instances).",
                        raw.len(),
                        expected_size,
                        count
                    ));
                }
                let half = count * 4;
                let children = decode_interleaved_referents(&raw[5..5 + half], count)?;
                let parents = decode_interleaved_referents(&raw[5 + half..5 + half * 2], count)?;
                for (&child, &parent) in children.iter().zip(parents.iter()) {
                    if child < 0 || (child as u32) >= orig_instance_count {
                        return Err(format!(
                            "PRNT child referent {} outside 0..{}.",
                            child, orig_instance_count
                        ));
                    }
                    if parent < -1 || (parent >= 0 && (parent as u32) >= orig_instance_count) {
                        return Err(format!(
                            "PRNT parent referent {} outside -1..{}.",
                            parent, orig_instance_count
                        ));
                    }
                }
                prnt_children = children;
                prnt_parents = parents;
            }
            _ => {}
        }
    }

    if !saw_prnt && orig_instance_count > 0 {
        return Err("Roblox binary file is missing a PRNT hierarchy chunk.".to_string());
    }

    // Track any DataModel services already sitting at root (-1)
    let mut root_service_refs: HashMap<String, i32> = HashMap::new();
    for (&child, &parent) in prnt_children.iter().zip(prnt_parents.iter()) {
        if parent == -1 {
            if let Some(cname) = referent_class.get(&child) {
                if is_datamodel_service(cname) {
                    root_service_refs.entry(cname.clone()).or_insert(child);
                }
            }
        }
    }

    // Inject missing root DataModel services (keyed strictly by root_service_refs, NOT nested
    // instances of the same class name, so a nested Workspace inside a Model never causes a PRNT cycle)
    let mut next_class_id = orig_class_count;
    let mut next_ref = i32::try_from(orig_instance_count)
        .map_err(|_| "Instance count exceeds signed i32 referent limit.".to_string())?;

    let mut injected_services: Vec<(u32, &'static str, i32)> = Vec::new();
    for &svc_name in CORE_PLACE_SERVICES {
        if !root_service_refs.contains_key(svc_name) {
            let cid = next_class_id;
            let r = next_ref;
            next_class_id = next_class_id
                .checked_add(1)
                .ok_or_else(|| "Class count overflow while injecting services.".to_string())?;
            next_ref = next_ref
                .checked_add(1)
                .ok_or_else(|| "Instance count overflow while injecting services.".to_string())?;
            injected_services.push((cid, svc_name, r));
            root_service_refs.insert(svc_name.to_string(), r);
        }
    }

    let workspace_ref = root_service_refs
        .get("Workspace")
        .copied()
        .ok_or_else(|| "Unable to resolve Workspace referent for RBXM wrapper.".to_string())?;
    let starter_gui_ref = root_service_refs
        .get("StarterGui")
        .copied()
        .unwrap_or(workspace_ref);
    let lighting_ref = root_service_refs
        .get("Lighting")
        .copied()
        .unwrap_or(workspace_ref);

    // Rewrite PRNT parents deterministically for every original `-1` root
    let mut new_children = Vec::with_capacity(prnt_children.len() + injected_services.len());
    let mut new_parents = Vec::with_capacity(prnt_parents.len() + injected_services.len());
    let mut model_root_count: usize = 0;

    for (&child, &parent) in prnt_children.iter().zip(prnt_parents.iter()) {
        new_children.push(child);
        if parent == -1 {
            model_root_count += 1;
            let cname = referent_class
                .get(&child)
                .map(String::as_str)
                .unwrap_or("");
            let routed_parent = match route_root_class(cname) {
                RootTargetService::DataModelRoot => -1,
                RootTargetService::Workspace => workspace_ref,
                RootTargetService::StarterGui => starter_gui_ref,
                RootTargetService::Lighting => lighting_ref,
            };
            new_parents.push(routed_parent);
        } else {
            new_parents.push(parent);
        }
    }

    for &(_, _, svc_ref) in &injected_services {
        new_children.push(svc_ref);
        new_parents.push(-1);
    }

    // Assemble output `.rbxl`:
    //   Header -> META/SSTR -> original INST -> injected service INST -> PROP/other -> rewritten PRNT -> END
    let mut out = Vec::with_capacity(input.len() + injected_services.len() * 64 + 128);
    out.extend_from_slice(ROBLOX_BINARY_MAGIC);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&next_class_id.to_le_bytes());
    out.extend_from_slice(&(next_ref as u32).to_le_bytes());
    out.extend_from_slice(header_reserved);

    let mut emitted_injected_insts = false;
    for chunk in &chunks {
        match &chunk.name {
            b"META" | b"SSTR" | b"INST" => {
                write_verbatim_chunk(&mut out, chunk);
            }
            b"PRNT" | b"SIGN" | b"END\0" => {
                // PRNT is rewritten at the end; stale SIGN is stripped; END is emitted last.
            }
            _ => {
                if !emitted_injected_insts {
                    for &(cid, svc_name, svc_ref) in &injected_services {
                        out.extend_from_slice(&build_service_inst_chunk(cid, svc_name, svc_ref));
                    }
                    emitted_injected_insts = true;
                }
                write_verbatim_chunk(&mut out, chunk);
            }
        }
    }

    if !emitted_injected_insts {
        for &(cid, svc_name, svc_ref) in &injected_services {
            out.extend_from_slice(&build_service_inst_chunk(cid, svc_name, svc_ref));
        }
    }

    out.extend_from_slice(&build_prnt_chunk(&new_children, &new_parents));
    out.extend_from_slice(&encode_uncompressed_chunk(*b"END\0", b"</roblox>"));

    Ok((out, model_root_count))
}

// ============================================================================
// XML `.rbxmx` -> `.rbxlx` Lossless Wrapper (CDATA & Comment Safe)
// ============================================================================

fn find_xml_roblox_open_tag(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            return None;
        }
        if text[pos..].starts_with("<!--") {
            let rel = text[pos + 4..].find("-->")?;
            pos = pos + 4 + rel + 3;
            continue;
        }
        if text[pos..].starts_with("<?") {
            let rel = text[pos + 2..].find("?>")?;
            pos = pos + 2 + rel + 2;
            continue;
        }
        if text[pos..].starts_with("<roblox") {
            let next_b = bytes.get(pos + 7).copied();
            if matches!(next_b, Some(b) if b.is_ascii_whitespace() || b == b'>' || b == b'/') {
                return Some(pos);
            }
        }
        return None;
    }
    None
}

fn is_xml_roblox_header(bytes: &[u8]) -> bool {
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let trimmed = stripped
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &stripped[i..])
        .unwrap_or(&[]);
    if trimmed.starts_with(b"<roblox") || trimmed.starts_with(b"<?xml") {
        return true;
    }
    if trimmed.starts_with(b"<!--") {
        if let Ok(s) = std::str::from_utf8(trimmed) {
            return find_xml_roblox_open_tag(s).is_some();
        }
    }
    false
}

/// Losslessly wraps a Roblox XML `.rbxmx` payload (or misnamed XML `.rbxm`) into a valid `.rbxlx`.
///
/// Properly respects `<![CDATA[...]]>` sections (e.g., Luau script source containing `</Item>`),
/// XML comments, `<Meta>`, `<External>`, and `<SharedStrings>`.
pub fn wrap_xml_rbxmx_bytes(input: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let without_bom = input.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(input);
    let text = std::str::from_utf8(without_bom)
        .map_err(|_| "Roblox XML model file is not valid UTF-8.".to_string())?;

    let open_start = find_xml_roblox_open_tag(text)
        .ok_or_else(|| "Missing <roblox> root tag in XML model file.".to_string())?;
    let open_end_rel = find_xml_tag_close(&text[open_start..])
        .ok_or_else(|| "Unterminated <roblox> opening tag in XML model file.".to_string())?;
    let body_start = open_start + open_end_rel + 1;
    let close_start = text
        .rfind("</roblox>")
        .ok_or_else(|| "Missing </roblox> closing tag in XML model file.".to_string())?;
    if close_start < body_start {
        return Err("Malformed <roblox>...</roblox> XML structure.".to_string());
    }

    let prefix = &text[..body_start];
    let body = &text[body_start..close_start];
    let suffix = &text[close_start..];

    let mut non_item_before = String::new();
    let mut non_item_after = String::new();
    let mut root_services: HashMap<String, Vec<String>> = HashMap::new();
    let mut workspace_items: Vec<String> = Vec::new();
    let mut starter_gui_items: Vec<String> = Vec::new();
    let mut lighting_items: Vec<String> = Vec::new();
    let mut saw_any_item = false;
    let mut root_count: usize = 0;

    let bytes = body.as_bytes();
    let mut pos: usize = 0;
    let mut cursor: usize = 0;

    while pos < bytes.len() {
        if bytes[pos] != b'<' {
            pos += 1;
            continue;
        }
        if body[pos..].starts_with("<!--") {
            let end = body[pos + 4..]
                .find("-->")
                .map(|i| pos + 4 + i + 3)
                .ok_or_else(|| "Unterminated XML comment in .rbxmx file.".to_string())?;
            pos = end;
            continue;
        }
        if body[pos..].starts_with("<![CDATA[") {
            let end = body[pos + 9..]
                .find("]]>")
                .map(|i| pos + 9 + i + 3)
                .ok_or_else(|| "Unterminated CDATA section in .rbxmx file.".to_string())?;
            pos = end;
            continue;
        }
        if is_xml_item_open_tag(&body[pos..]) {
            let gap = &body[cursor..pos];
            if !saw_any_item {
                non_item_before.push_str(gap);
            } else {
                non_item_after.push_str(gap);
            }
            saw_any_item = true;

            let item_end = find_matching_xml_item_end(body, pos)?;
            let item_xml = &body[pos..item_end];
            let class_name = extract_xml_item_class(item_xml).unwrap_or("");
            root_count += 1;

            match route_root_class(class_name) {
                RootTargetService::DataModelRoot => {
                    root_services
                        .entry(class_name.to_string())
                        .or_default()
                        .push(item_xml.to_string());
                }
                RootTargetService::StarterGui => starter_gui_items.push(item_xml.to_string()),
                RootTargetService::Lighting => lighting_items.push(item_xml.to_string()),
                RootTargetService::Workspace => workspace_items.push(item_xml.to_string()),
            }

            pos = item_end;
            cursor = item_end;
            continue;
        }
        pos += 1;
    }

    if cursor < body.len() {
        if !saw_any_item {
            non_item_before.push_str(&body[cursor..]);
        } else {
            non_item_after.push_str(&body[cursor..]);
        }
    }

    let mut out = String::with_capacity(text.len() + 512);
    out.push_str(prefix);
    out.push_str(&non_item_before);

    // Emit existing root services preserved verbatim, injecting any matching loose children inside them
    let mut emitted_services: HashSet<String> = HashSet::new();
    let mut ws_consumed = false;
    let mut gui_consumed = false;
    let mut light_consumed = false;

    for (svc_name, blocks) in &root_services {
        emitted_services.insert(svc_name.clone());
        for (idx, block) in blocks.iter().enumerate() {
            out.push('\n');
            if idx == 0 && svc_name == "Workspace" && !workspace_items.is_empty() {
                out.push_str(&append_children_inside_item(block, &workspace_items));
                ws_consumed = true;
            } else if idx == 0 && svc_name == "StarterGui" && !starter_gui_items.is_empty() {
                out.push_str(&append_children_inside_item(block, &starter_gui_items));
                gui_consumed = true;
            } else if idx == 0 && svc_name == "Lighting" && !lighting_items.is_empty() {
                out.push_str(&append_children_inside_item(block, &lighting_items));
                light_consumed = true;
            } else {
                out.push_str(block);
            }
        }
    }

    // Inject missing core services (wrapping Workspace / Lighting / StarterGui model children)
    for &svc in CORE_PLACE_SERVICES {
        if emitted_services.contains(svc) {
            continue;
        }
        let children: &[String] = match svc {
            "Workspace" if !ws_consumed => &workspace_items,
            "StarterGui" if !gui_consumed => &starter_gui_items,
            "Lighting" if !light_consumed => &lighting_items,
            _ => &[],
        };
        out.push_str(&format!("\n\t<Item class=\"{}\">\n\t\t<Properties>\n\t\t\t<string name=\"Name\">{}</string>\n\t\t</Properties>", svc, svc));
        for child in children {
            out.push('\n');
            out.push_str(child);
        }
        out.push_str("\n\t</Item>");
    }

    out.push_str(&non_item_after);
    out.push_str(suffix);

    Ok((out.into_bytes(), root_count))
}

fn append_children_inside_item(item_xml: &str, children: &[String]) -> String {
    if children.is_empty() {
        return item_xml.to_string();
    }
    if let Some(close_idx) = item_xml.rfind("</Item>") {
        let extra: usize = children.iter().map(|c| c.len() + 1).sum();
        let mut out = String::with_capacity(item_xml.len() + extra + 1);
        out.push_str(&item_xml[..close_idx]);
        for c in children {
            out.push('\n');
            out.push_str(c);
        }
        out.push('\n');
        out.push_str(&item_xml[close_idx..]);
        return out;
    }
    let trimmed_end = item_xml.trim_end();
    if let Some(prefix_before_slash) = trimmed_end.strip_suffix("/>") {
        let trailing_ws = &item_xml[trimmed_end.len()..];
        let extra: usize = children.iter().map(|c| c.len() + 1).sum();
        let mut out = String::with_capacity(item_xml.len() + extra + 16);
        out.push_str(prefix_before_slash);
        out.push('>');
        for c in children {
            out.push('\n');
            out.push_str(c);
        }
        out.push_str("\n</Item>");
        out.push_str(trailing_ws);
        return out;
    }
    item_xml.to_string()
}

fn is_xml_item_open_tag(slice: &str) -> bool {
    if !slice.starts_with("<Item") {
        return false;
    }
    match slice.as_bytes().get(5) {
        Some(b) => b.is_ascii_whitespace() || *b == b'>' || *b == b'/',
        None => false,
    }
}

fn find_matching_xml_item_end(body: &str, start: usize) -> Result<usize, String> {
    let bytes = body.as_bytes();
    let mut pos = start;
    let mut depth: usize = 0;

    while pos < bytes.len() {
        if bytes[pos] != b'<' {
            pos += 1;
            continue;
        }
        if body[pos..].starts_with("<!--") {
            let end = body[pos + 4..]
                .find("-->")
                .map(|i| pos + 4 + i + 3)
                .ok_or_else(|| "Unterminated XML comment inside <Item>.".to_string())?;
            pos = end;
            continue;
        }
        if body[pos..].starts_with("<![CDATA[") {
            let end = body[pos + 9..]
                .find("]]>")
                .map(|i| pos + 9 + i + 3)
                .ok_or_else(|| "Unterminated CDATA inside <Item>.".to_string())?;
            pos = end;
            continue;
        }
        if is_xml_item_open_tag(&body[pos..]) {
            let tag_end_rel = find_xml_tag_close(&body[pos..])
                .ok_or_else(|| "Unterminated <Item> start tag in XML model.".to_string())?;
            let tag_slice = &body[pos..pos + tag_end_rel + 1];
            let self_closing = tag_slice.trim_end().ends_with("/>");
            pos += tag_end_rel + 1;
            if self_closing {
                if depth == 0 {
                    return Ok(pos);
                }
            } else {
                depth += 1;
            }
            continue;
        }
        if body[pos..].starts_with("</Item>") {
            pos += "</Item>".len();
            if depth == 0 {
                return Err("Unexpected </Item> closing tag in XML model.".to_string());
            }
            depth -= 1;
            if depth == 0 {
                return Ok(pos);
            }
            continue;
        }
        pos += 1;
    }

    Err("Unterminated <Item> element in XML model file.".to_string())
}

fn find_xml_tag_close(tag_start: &str) -> Option<usize> {
    let mut in_quote: Option<u8> = None;
    for (idx, &b) in tag_start.as_bytes().iter().enumerate() {
        if let Some(q) = in_quote {
            if b == q {
                in_quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_quote = Some(b);
        } else if b == b'>' {
            return Some(idx);
        }
    }
    None
}

fn extract_xml_item_class(item_xml: &str) -> Option<&str> {
    let tag_end = find_xml_tag_close(item_xml)?;
    let header = &item_xml[..tag_end];
    for pat in ["class=\"", "class='"] {
        if let Some(idx) = header.find(pat) {
            let val_start = idx + pat.len();
            let quote = pat.as_bytes()[pat.len() - 1] as char;
            let val_end = header[val_start..].find(quote)?;
            return Some(&header[val_start..val_start + val_end]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_synthetic_binary_rbxm(
        insts: &[(u32, &str, u8, &[i32])],
        props: &[Vec<u8>],
        prnt_children: &[i32],
        prnt_parents: &[i32],
        include_sign: bool,
    ) -> Vec<u8> {
        let total_insts: u32 = insts.iter().map(|(_, _, _, refs)| refs.len() as u32).sum();
        let mut out = Vec::new();
        out.extend_from_slice(ROBLOX_BINARY_MAGIC);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(insts.len() as u32).to_le_bytes());
        out.extend_from_slice(&total_insts.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);

        for &(cid, cname, fmt, refs) in insts {
            let mut p = Vec::new();
            p.extend_from_slice(&cid.to_le_bytes());
            p.extend_from_slice(&(cname.len() as u32).to_le_bytes());
            p.extend_from_slice(cname.as_bytes());
            p.push(fmt);
            p.extend_from_slice(&(refs.len() as u32).to_le_bytes());
            p.extend_from_slice(&encode_interleaved_referents(refs));
            if fmt == 1 {
                p.extend(std::iter::repeat(1u8).take(refs.len()));
            }
            out.extend_from_slice(&encode_uncompressed_chunk(*b"INST", &p));
        }

        for prop_payload in props {
            out.extend_from_slice(&encode_uncompressed_chunk(*b"PROP", prop_payload));
        }

        out.extend_from_slice(&build_prnt_chunk(prnt_children, prnt_parents));
        if include_sign {
            out.extend_from_slice(&encode_uncompressed_chunk(*b"SIGN", b"FAKE_SIGNATURE"));
        }
        out.extend_from_slice(&encode_uncompressed_chunk(*b"END\0", b"</roblox>"));
        out
    }

    #[test]
    fn test_interleaved_referent_roundtrip_edge_values() {
        let samples = vec![-1, 0, 1, 42, -1, 1000, 3, 2, -1, 65535, 0];
        let encoded = encode_interleaved_referents(&samples);
        let decoded = decode_interleaved_referents(&encoded, samples.len()).unwrap();
        assert_eq!(decoded, samples);
    }

    #[test]
    fn test_binary_rbxm_wrap_preserves_unknown_prop_bytes_and_routes_multi_roots() {
        // Synthetic future Roblox property chunk (unknown TypeId 0x7F) MUST survive verbatim
        let future_prop = vec![0x00, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, b'T', b'e', b's', b't', 0x7F, 0xDE, 0xAD, 0xBE, 0xEF];
        let rbxm = build_synthetic_binary_rbxm(
            &[
                (0, "Model", 0, &[0]),
                (1, "Part", 0, &[1]),
                (2, "ScreenGui", 0, &[2]),
                (3, "Atmosphere", 0, &[3]),
                (4, "ReplicatedStorage", 1, &[4]),
            ],
            &[future_prop.clone()],
            &[0, 1, 2, 3, 4],
            &[-1, 0, -1, -1, -1],
            true,
        );

        let (rbxl, root_count) = wrap_binary_rbxm_bytes(&rbxm).expect("wrap should succeed");
        assert_eq!(root_count, 4); // Model, ScreenGui, Atmosphere, ReplicatedStorage

        // ReplicatedStorage was already present, so 10 of 11 core services are injected
        let new_cls = read_u32_le(&rbxl, 16).unwrap();
        let new_inst = read_u32_le(&rbxl, 20).unwrap();
        assert_eq!(new_cls, 5 + (CORE_PLACE_SERVICES.len() as u32 - 1));
        assert_eq!(new_inst, 5 + (CORE_PLACE_SERVICES.len() as u32 - 1));

        // Verify SIGN stripped, future_prop preserved verbatim, and PRNT routed correctly
        let mut off = 32usize;
        let mut found_prop = false;
        let mut found_sign = false;
        let mut inst_by_name: HashMap<String, Vec<i32>> = HashMap::new();
        let mut prnt_map: HashMap<i32, i32> = HashMap::new();

        while off + 16 <= rbxl.len() {
            let name = [rbxl[off], rbxl[off + 1], rbxl[off + 2], rbxl[off + 3]];
            let clen = read_u32_le(&rbxl, off + 4).unwrap();
            let ulen = read_u32_le(&rbxl, off + 8).unwrap();
            let dlen = if clen == 0 { ulen as usize } else { clen as usize };
            let payload = &rbxl[off + 16..off + 16 + dlen];
            if &name == b"PROP" && payload == future_prop.as_slice() {
                found_prop = true;
            }
            if &name == b"SIGN" {
                found_sign = true;
            }
            if &name == b"INST" {
                let nlen = read_u32_le(payload, 4).unwrap() as usize;
                let cname = std::str::from_utf8(&payload[8..8 + nlen]).unwrap().to_string();
                let cnt = read_u32_le(payload, 9 + nlen).unwrap() as usize;
                let refs = decode_interleaved_referents(&payload[13 + nlen..13 + nlen + cnt * 4], cnt).unwrap();
                assert!(!inst_by_name.contains_key(&cname), "Duplicate INST for {}", cname);
                inst_by_name.insert(cname, refs);
            }
            if &name == b"PRNT" {
                let cnt = read_u32_le(payload, 1).unwrap() as usize;
                let kids = decode_interleaved_referents(&payload[5..5 + cnt * 4], cnt).unwrap();
                let pars = decode_interleaved_referents(&payload[5 + cnt * 4..5 + cnt * 8], cnt).unwrap();
                for (k, p) in kids.into_iter().zip(pars.into_iter()) {
                    prnt_map.insert(k, p);
                }
            }
            off += 16 + dlen;
            if &name == b"END\0" {
                break;
            }
        }

        assert!(found_prop, "Unknown future PROP chunk must survive bit-for-bit verbatim");
        assert!(!found_sign, "Stale SIGN chunk must be stripped");

        let ws_ref = inst_by_name["Workspace"][0];
        let gui_ref = inst_by_name["StarterGui"][0];
        let light_ref = inst_by_name["Lighting"][0];

        assert_eq!(prnt_map[&0], ws_ref, "Model must parent to Workspace");
        assert_eq!(prnt_map[&1], 0, "Part child of Model must keep parent 0");
        assert_eq!(prnt_map[&2], gui_ref, "ScreenGui must parent to StarterGui");
        assert_eq!(prnt_map[&3], light_ref, "Atmosphere must parent to Lighting");
        assert_eq!(prnt_map[&4], -1, "Existing ReplicatedStorage service must remain at DataModel root");
    }

    #[test]
    fn test_xml_rbxmx_wrap_handles_cdata_script_closing_item_tags() {
        let xml = concat!(
            "\u{FEFF}<roblox version=\"4\">\n",
            "  <External>null</External>\n",
            "  <Item class=\"Model\" referent=\"RBX0\">\n",
            "    <Properties><string name=\"Name\">TrapModel</string></Properties>\n",
            "    <Item class=\"Script\" referent=\"RBX1\">\n",
            "      <Properties><ProtectedString name=\"Source\"><![CDATA[local s = \"</Item><Item class='Fake'>\"]]></ProtectedString></Properties>\n",
            "    </Item>\n",
            "  </Item>\n",
            "  <Item class=\"ScreenGui\" referent=\"RBX2\">\n",
            "    <Properties><string name=\"Name\">HUD</string></Properties>\n",
            "  </Item>\n",
            "  <SharedStrings></SharedStrings>\n",
            "</roblox>"
        );

        let (wrapped, roots) = wrap_xml_rbxmx_bytes(xml.as_bytes()).expect("XML wrap should succeed");
        assert_eq!(roots, 2);
        let out = String::from_utf8(wrapped).unwrap();
        assert!(out.contains("<Item class=\"Workspace\">"));
        assert!(out.contains("<Item class=\"StarterGui\">"));
        assert!(out.contains("local s = \"</Item><Item class='Fake'>\""));
        assert!(out.contains("<SharedStrings></SharedStrings>"));
        // Verify TrapModel is inside Workspace and HUD is inside StarterGui
        let ws_pos = out.find("<Item class=\"Workspace\">").unwrap();
        let model_pos = out.find("<Item class=\"Model\"").unwrap();
        let gui_pos = out.find("<Item class=\"StarterGui\">").unwrap();
        let hud_pos = out.find("<Item class=\"ScreenGui\"").unwrap();
        assert!(model_pos > ws_pos);
        assert!(hud_pos > gui_pos);
    }

    #[test]
    fn test_adversarial_malformed_and_bomb_inputs_fail_without_panic() {
        // Truncated header
        assert!(wrap_binary_rbxm_bytes(b"<roblox!").is_err());
        // Bad magic
        assert!(wrap_binary_rbxm_bytes(&[0u8; 64]).is_err());
        // Decompression bomb: declared uncompressed_len = 256 MB (> 64 MB cap)
        let mut bomb = Vec::new();
        bomb.extend_from_slice(ROBLOX_BINARY_MAGIC);
        bomb.extend_from_slice(&0u16.to_le_bytes());
        bomb.extend_from_slice(&1u32.to_le_bytes());
        bomb.extend_from_slice(&1u32.to_le_bytes());
        bomb.extend_from_slice(&[0u8; 8]);
        bomb.extend_from_slice(b"INST");
        bomb.extend_from_slice(&4u32.to_le_bytes()); // clen = 4
        bomb.extend_from_slice(&(256u32 * 1024 * 1024).to_le_bytes()); // ulen = 256 MB
        bomb.extend_from_slice(&0u32.to_le_bytes());
        bomb.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
        bomb.extend_from_slice(&encode_uncompressed_chunk(*b"END\0", b"</roblox>"));
        assert!(wrap_binary_rbxm_bytes(&bomb).is_err());

        // Bad LZ4 offset 0
        assert!(lz4_decompress_block(&[0x10, b'A', 0x00, 0x00], 10).is_err());
        // Corrupt Zstd frame
        assert!(zstd_decompress_chunk(&[0x28, 0xB5, 0x2F, 0xFD, 0xFF, 0xFF], 16).is_err());
    }

    #[test]
    fn test_sanitize_windows_stem_handles_reserved_and_long_names() {
        assert_eq!(sanitize_windows_stem("CON"), "_CON");
        assert_eq!(sanitize_windows_stem("NUL.v2"), "_NUL.v2");
        assert_eq!(sanitize_windows_stem("com1.rig"), "_com1.rig");
        assert_eq!(sanitize_windows_stem("my<bad>:model?"), "my_bad__model_");
        assert_eq!(sanitize_windows_stem("...   ..."), "Model");
        assert_eq!(sanitize_windows_stem(&"a".repeat(120)).len(), 64);
    }

    #[test]
    fn test_xml_self_closing_service_and_leading_comment_preserve_children() {
        let xml = concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
            "<!-- comment mentioning <roblox version=\"fake\"> -->\n",
            "<roblox version=\"4\" note=\"a>b\">\n",
            "  <Item class=\"Workspace\" referent=\"RBX0\"/>\n",
            "  <Item class=\"Part\" referent=\"RBX1\">\n",
            "    <Properties><string name=\"Name\">KeptPart</string></Properties>\n",
            "  </Item>\n",
            "</roblox>"
        );
        assert!(is_xml_roblox_header(xml.as_bytes()));
        let (wrapped, roots) = wrap_xml_rbxmx_bytes(xml.as_bytes()).expect("wrap should succeed");
        assert_eq!(roots, 2);
        let out = String::from_utf8(wrapped).unwrap();
        assert!(out.contains("<Item class=\"Workspace\" referent=\"RBX0\">"));
        assert!(out.contains("KeptPart"));
        assert!(out.contains("</Item>"));
        assert!(!out.contains("<Item class=\"Workspace\" referent=\"RBX0\"/>"));
    }

    #[test]
    fn test_binary_nested_workspace_produces_zero_prnt_cycle() {
        // Root Model (ref 0, parent -1) containing a nested Workspace (ref 1, parent 0)
        let rbxm = build_synthetic_binary_rbxm(
            &[(0, "Model", 0, &[0]), (1, "Workspace", 0, &[1])],
            &[],
            &[0, 1],
            &[-1, 0],
            false,
        );
        let (rbxl, root_count) = wrap_binary_rbxm_bytes(&rbxm).expect("wrap should succeed");
        assert_eq!(root_count, 1);

        let mut off = 32usize;
        let mut prnt_map: HashMap<i32, i32> = HashMap::new();
        while off + 16 <= rbxl.len() {
            let name = [rbxl[off], rbxl[off + 1], rbxl[off + 2], rbxl[off + 3]];
            let clen = read_u32_le(&rbxl, off + 4).unwrap();
            let ulen = read_u32_le(&rbxl, off + 8).unwrap();
            let dlen = if clen == 0 { ulen as usize } else { clen as usize };
            let payload = &rbxl[off + 16..off + 16 + dlen];
            if &name == b"PRNT" {
                let cnt = read_u32_le(payload, 1).unwrap() as usize;
                let kids = decode_interleaved_referents(&payload[5..5 + cnt * 4], cnt).unwrap();
                let pars = decode_interleaved_referents(&payload[5 + cnt * 4..5 + cnt * 8], cnt).unwrap();
                for (k, p) in kids.into_iter().zip(pars.into_iter()) {
                    prnt_map.insert(k, p);
                }
            }
            off += 16 + dlen;
            if &name == b"END\0" {
                break;
            }
        }

        // Verify every node walks strictly to -1 with zero cycles
        assert_ne!(prnt_map[&0], 1, "Model must NOT be reparented to its own child Workspace");
        assert_eq!(prnt_map[&1], 0, "Nested Workspace must stay child of Model");
        for &node in prnt_map.keys() {
            let mut cur = node;
            let mut visited = HashSet::new();
            while cur != -1 {
                assert!(visited.insert(cur), "PRNT cycle detected involving referent {}", cur);
                cur = *prnt_map.get(&cur).expect("parent referent must exist");
            }
        }
    }
}
