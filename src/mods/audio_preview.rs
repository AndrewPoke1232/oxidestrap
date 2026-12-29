use std::fs;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use eframe::egui;
use rodio::{Decoder, OutputStream, Sink, Source};

use crate::config::{AppConfig, SoundTheme};
use crate::mods::asset_manager::AssetModManager;

/// Maximum custom sound file size allowed for live UI preview (32 MiB).
pub const MAX_PREVIEW_AUDIO_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioPreviewSource {
    Embedded {
        label: &'static str,
        bytes: &'static [u8],
    },
    FilePath {
        label: String,
        path: PathBuf,
    },
}

impl AudioPreviewSource {
    pub fn label(&self) -> &str {
        match self {
            Self::Embedded { label, .. } => label,
            Self::FilePath { label, .. } => label.as_str(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSampleInfo {
    pub label: String,
    pub channels: u16,
    pub sample_rate: u32,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioPreviewStatus {
    pub is_playing: bool,
    pub active_label: Option<String>,
    pub last_info: Option<AudioSampleInfo>,
    pub last_error: Option<String>,
}

/// Resolves the configured death sound theme into a concrete embedded or file-backed source
/// and performs upfront path/size/placeholder validation.
pub fn resolve_sound_preview_source(config: &AppConfig) -> Result<AudioPreviewSource, String> {
    match config.sound_theme {
        SoundTheme::Default => Ok(AudioPreviewSource::Embedded {
            label: "Default (Roblox Modern Puff)",
            bytes: crate::assets::SOUND_DEFAULT_PUFF,
        }),
        SoundTheme::ClassicOof => Ok(AudioPreviewSource::Embedded {
            label: "Classic 2006 'OOF'",
            bytes: crate::assets::SOUND_CLASSIC_OOF,
        }),
        SoundTheme::Minecraft => Ok(AudioPreviewSource::Embedded {
            label: "Minecraft Damage / Hurt",
            bytes: crate::assets::SOUND_MINECRAFT_HURT,
        }),
        SoundTheme::Custom => {
            let raw_path = config
                .custom_sound_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "No custom sound file selected. Click Browse to pick a .ogg, .mp3, or .wav file."
                        .to_string()
                })?;

            let path = PathBuf::from(raw_path);
            if !path.exists() || !path.is_file() {
                return Err(format!("Custom sound file not found: {}", path.display()));
            }

            let meta = fs::metadata(&path).map_err(|e| {
                format!("Unable to inspect custom sound file '{}': {}", path.display(), e)
            })?;
            if meta.len() == 0 {
                return Err(format!("Custom sound file is empty: {}", path.display()));
            }
            if meta.len() > MAX_PREVIEW_AUDIO_BYTES {
                return Err(format!(
                    "Custom sound file '{}' exceeds the 32 MB preview limit.",
                    path.display()
                ));
            }
            if AssetModManager::is_corrupt_placeholder(&path) {
                return Err(format!(
                    "Custom sound file '{}' appears to be a corrupt or placeholder file.",
                    path.display()
                ));
            }

            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("Custom Sound");
            Ok(AudioPreviewSource::FilePath {
                label: format!("Custom ({})", file_name),
                path,
            })
        }
    }
}

#[derive(Clone)]
struct SharedAudioVec(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedAudioVec {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

/// Loads bytes from `source`, decodes them with pure-Rust `rodio::Decoder` (Vorbis/WAV/MP3),
/// and verifies that valid audio channels, sample rate, and at least one PCM sample exist
/// without cloning the audio buffer.
pub fn load_and_validate_audio_bytes(
    source: &AudioPreviewSource,
) -> Result<(Vec<u8>, AudioSampleInfo), String> {
    let label = source.label().to_string();
    let bytes: Vec<u8> = match source {
        AudioPreviewSource::Embedded { bytes, .. } => bytes.to_vec(),
        AudioPreviewSource::FilePath { path, .. } => {
            let meta = fs::metadata(path).map_err(|e| {
                format!("Unable to inspect custom sound file '{}': {}", path.display(), e)
            })?;
            if meta.len() == 0 {
                return Err(format!("Custom sound file is empty: {}", path.display()));
            }
            if meta.len() > MAX_PREVIEW_AUDIO_BYTES {
                return Err(format!(
                    "Custom sound file '{}' exceeds the 32 MB preview limit.",
                    path.display()
                ));
            }
            let file = fs::File::open(path).map_err(|e| {
                format!("Failed to open custom sound file '{}': {}", path.display(), e)
            })?;
            let mut buf = Vec::with_capacity((meta.len() as usize).min(256 * 1024));
            file.take(MAX_PREVIEW_AUDIO_BYTES + 1)
                .read_to_end(&mut buf)
                .map_err(|e| {
                    format!("Failed to read custom sound file '{}': {}", path.display(), e)
                })?;
            if buf.len() as u64 > MAX_PREVIEW_AUDIO_BYTES {
                return Err(format!(
                    "Custom sound file '{}' exceeds the 32 MB preview limit.",
                    path.display()
                ));
            }
            buf
        }
    };

    if bytes.is_empty() {
        return Err(format!("Audio source '{}' is empty.", label));
    }

    let shared = SharedAudioVec(Arc::new(bytes));
    let info = {
        let mut decoder = Decoder::new(Cursor::new(shared.clone()))
            .map_err(|e| format!("Failed to decode '{}': {}", label, e))?;

        let channels = decoder.channels();
        let sample_rate = decoder.sample_rate();
        if channels == 0 || sample_rate == 0 {
            return Err(format!(
                "Audio stream '{}' has invalid format ({} ch, {} Hz).",
                label, channels, sample_rate
            ));
        }

        let duration_ms = decoder.total_duration().map(|d| d.as_millis() as u64);
        if decoder.next().is_none() {
            return Err(format!(
                "Audio stream '{}' decoded zero PCM samples.",
                label
            ));
        }

        AudioSampleInfo {
            label,
            channels,
            sample_rate,
            duration_ms,
        }
    };

    let bytes = Arc::try_unwrap(shared.0).unwrap_or_else(|a| (*a).clone());
    Ok((bytes, info))
}

struct AudioPreviewJob {
    source: AudioPreviewSource,
    my_gen: u64,
    repaint_ctx: Option<egui::Context>,
}

#[derive(Default)]
struct AudioWorkerQueue {
    pending: Option<AudioPreviewJob>,
    shutdown: bool,
    worker_spawned: bool,
}

/// Non-blocking, generation-guarded audio preview player.
/// Initializes WASAPI audio hardware lazily on a single persistent background worker only when
/// playback starts, replacing queued requests instead of spawning unbounded concurrent threads.
pub struct AudioPreviewPlayer {
    generation: Arc<AtomicU64>,
    state: Arc<Mutex<AudioPreviewStatus>>,
    queue: Arc<(Mutex<AudioWorkerQueue>, Condvar)>,
}

impl Default for AudioPreviewPlayer {
    fn default() -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            state: Arc::new(Mutex::new(AudioPreviewStatus::default())),
            queue: Arc::new((Mutex::new(AudioWorkerQueue::default()), Condvar::new())),
        }
    }
}

impl AudioPreviewPlayer {
    #[allow(dead_code)]
    pub fn is_playing(&self) -> bool {
        self.state
            .lock()
            .map(|s| s.is_playing)
            .unwrap_or(false)
    }

    pub fn status_snapshot(&self) -> AudioPreviewStatus {
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        {
            let (lock, cvar) = &*self.queue;
            let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
            q.pending = None;
            cvar.notify_one();
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.is_playing = false;
            guard.active_label = None;
            guard.last_error = None;
        }
    }

    pub fn play_config(
        &self,
        config: &AppConfig,
        repaint_ctx: Option<egui::Context>,
    ) -> Result<(), String> {
        self.stop();
        let source = match resolve_sound_preview_source(config) {
            Ok(src) => src,
            Err(err) => {
                if let Ok(mut guard) = self.state.lock() {
                    guard.is_playing = false;
                    guard.active_label = None;
                    guard.last_error = Some(err.clone());
                }
                return Err(err);
            }
        };

        let label = source.label().to_string();
        let my_gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut guard) = self.state.lock() {
            guard.is_playing = true;
            guard.active_label = Some(label);
            guard.last_error = None;
        }

        let (lock, cvar) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.pending = Some(AudioPreviewJob {
            source,
            my_gen,
            repaint_ctx,
        });

        if !q.worker_spawned {
            let gen_arc = Arc::clone(&self.generation);
            let state_arc = Arc::clone(&self.state);
            let queue_arc = Arc::clone(&self.queue);

            let spawn_res = std::thread::Builder::new()
                .name("oxidestrap-audio-preview".to_string())
                .spawn(move || {
                    let (qlock, qcvar) = &*queue_arc;
                    loop {
                        let job = {
                            let mut guard = qlock.lock().unwrap_or_else(|e| e.into_inner());
                            while guard.pending.is_none() && !guard.shutdown {
                                guard = qcvar.wait(guard).unwrap_or_else(|e| e.into_inner());
                            }
                            if guard.shutdown {
                                break;
                            }
                            match guard.pending.take() {
                                Some(j) => j,
                                None => continue,
                            }
                        };

                        if gen_arc.load(Ordering::SeqCst) != job.my_gen {
                            continue;
                        }

                        let outcome: Result<AudioSampleInfo, String> = (|| {
                            let (bytes, info) = load_and_validate_audio_bytes(&job.source)?;
                            if gen_arc.load(Ordering::SeqCst) != job.my_gen {
                                return Ok(info);
                            }

                            let decoder = Decoder::new(Cursor::new(bytes)).map_err(|e| {
                                format!("Failed to create audio decoder for '{}': {}", info.label, e)
                            })?;

                            let (_stream, stream_handle) = OutputStream::try_default().map_err(|e| {
                                format!("Audio output device unavailable: {}", e)
                            })?;
                            let sink = Sink::try_new(&stream_handle).map_err(|e| {
                                format!("Failed to initialize audio playback sink: {}", e)
                            })?;

                            sink.append(decoder);
                            while !sink.empty() {
                                if gen_arc.load(Ordering::SeqCst) != job.my_gen {
                                    sink.stop();
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(25));
                            }
                            Ok(info)
                        })();

                        if gen_arc.load(Ordering::SeqCst) == job.my_gen {
                            if let Ok(mut guard) = state_arc.lock() {
                                guard.is_playing = false;
                                guard.active_label = None;
                                match outcome {
                                    Ok(info) => {
                                        guard.last_info = Some(info);
                                        guard.last_error = None;
                                    }
                                    Err(err) => {
                                        guard.last_error = Some(err);
                                    }
                                }
                            }
                            if let Some(ctx) = job.repaint_ctx {
                                ctx.request_repaint();
                            }
                        }
                    }
                });

            match spawn_res {
                Ok(_) => {
                    q.worker_spawned = true;
                }
                Err(e) => {
                    q.pending = None;
                    drop(q);
                    let msg = format!("Failed to start audio preview thread: {}", e);
                    if self.generation.load(Ordering::SeqCst) == my_gen {
                        if let Ok(mut guard) = self.state.lock() {
                            guard.is_playing = false;
                            guard.active_label = None;
                            guard.last_error = Some(msg.clone());
                        }
                    }
                    return Err(msg);
                }
            }
        }

        cvar.notify_one();
        Ok(())
    }
}

impl Drop for AudioPreviewPlayer {
    fn drop(&mut self) {
        self.stop();
        let (lock, cvar) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.shutdown = true;
        q.pending = None;
        cvar.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_pcm_wav_bytes(sample_rate: u32, channels: u16, num_samples: usize) -> Vec<u8> {
        let bits_per_sample: u16 = 16;
        let block_align = channels * (bits_per_sample / 8);
        let byte_rate = sample_rate * block_align as u32;
        let data_size = (num_samples * block_align as usize) as u32;
        let riff_size = 36 + data_size;

        let mut out = Vec::with_capacity(44 + data_size as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_size.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits_per_sample.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_size.to_le_bytes());
        for i in 0..(num_samples * channels as usize) {
            let sample = ((i as i16).wrapping_mul(120)).to_le_bytes();
            out.extend_from_slice(&sample);
        }
        out
    }

    #[test]
    fn test_embedded_sound_presets_resolve_and_decode_cleanly() {
        let cases = [
            (SoundTheme::Default, 2u16, 48_000u32),
            (SoundTheme::ClassicOof, 1u16, 22_050u32),
            (SoundTheme::Minecraft, 1u16, 44_100u32),
        ];

        for (theme, expected_ch, expected_rate) in cases {
            let mut cfg = AppConfig::default();
            cfg.sound_theme = theme;
            let src = resolve_sound_preview_source(&cfg).expect("resolve embedded sound");
            let (bytes, info) =
                load_and_validate_audio_bytes(&src).expect("decode embedded sound");
            assert!(!bytes.is_empty());
            assert_eq!(info.channels, expected_ch);
            assert_eq!(info.sample_rate, expected_rate);
        }
    }

    #[test]
    fn test_custom_wav_and_ogg_files_decode_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_audio_preview_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let wav_path = dir.join("test_beep.wav");
        fs::write(&wav_path, build_pcm_wav_bytes(44_100, 1, 441)).unwrap();

        let mut cfg = AppConfig::default();
        cfg.sound_theme = SoundTheme::Custom;
        cfg.custom_sound_path = Some(wav_path.to_string_lossy().to_string());
        let src = resolve_sound_preview_source(&cfg).expect("resolve custom wav");
        let (_, wav_info) = load_and_validate_audio_bytes(&src).expect("decode custom wav");
        assert_eq!(wav_info.channels, 1);
        assert_eq!(wav_info.sample_rate, 44_100);
        assert!(wav_info.label.contains("test_beep.wav"));

        let ogg_path = dir.join("custom_death.ogg");
        fs::write(&ogg_path, crate::assets::SOUND_CLASSIC_OOF).unwrap();
        cfg.custom_sound_path = Some(ogg_path.to_string_lossy().to_string());
        let src_ogg = resolve_sound_preview_source(&cfg).expect("resolve custom ogg");
        let (_, ogg_info) = load_and_validate_audio_bytes(&src_ogg).expect("decode custom ogg");
        assert_eq!(ogg_info.channels, 1);
        assert_eq!(ogg_info.sample_rate, 22_050);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_custom_sound_validation_rejects_missing_empty_placeholder_and_corrupt() {
        let dir = std::env::temp_dir().join(format!(
            "oxidestrap_audio_preview_err_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut cfg = AppConfig::default();
        cfg.sound_theme = SoundTheme::Custom;
        cfg.custom_sound_path = None;
        assert!(resolve_sound_preview_source(&cfg).is_err());

        cfg.custom_sound_path = Some(dir.join("missing.ogg").to_string_lossy().to_string());
        assert!(resolve_sound_preview_source(&cfg).is_err());

        let empty_file = dir.join("empty.wav");
        fs::write(&empty_file, b"").unwrap();
        cfg.custom_sound_path = Some(empty_file.to_string_lossy().to_string());
        assert!(resolve_sound_preview_source(&cfg).is_err());

        let placeholder_file = dir.join("ouch.ogg");
        fs::write(&placeholder_file, b"tiny").unwrap();
        cfg.custom_sound_path = Some(placeholder_file.to_string_lossy().to_string());
        assert!(resolve_sound_preview_source(&cfg).is_err());

        let corrupt_file = dir.join("corrupt.ogg");
        fs::write(&corrupt_file, vec![0x55u8; 2048]).unwrap();
        cfg.custom_sound_path = Some(corrupt_file.to_string_lossy().to_string());
        let src = resolve_sound_preview_source(&cfg).expect("corrupt file resolves as path");
        assert!(load_and_validate_audio_bytes(&src).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_audio_preview_player_default_and_stop_cancellation() {
        let player = AudioPreviewPlayer::default();
        assert!(!player.is_playing());
        assert_eq!(player.generation(), 0);

        let mut bad_cfg = AppConfig::default();
        bad_cfg.sound_theme = SoundTheme::Custom;
        bad_cfg.custom_sound_path = None;
        let err = player.play_config(&bad_cfg, None).unwrap_err();
        assert!(err.contains("No custom sound file selected"));
        assert!(!player.is_playing());
        assert_eq!(player.generation(), 1);
        assert_eq!(player.status_snapshot().last_error, Some(err));

        player.stop();
        assert!(!player.is_playing());
        assert_eq!(player.generation(), 2);
        assert_eq!(player.status_snapshot().last_error, None);
    }

    #[test]
    fn test_audio_preview_player_invalid_play_config_cancels_prior_generation_and_stop_clears_error() {
        let player = AudioPreviewPlayer::default();
        // Simulate an active preview generation
        player.generation.store(5, Ordering::SeqCst);
        if let Ok(mut guard) = player.state.lock() {
            guard.is_playing = true;
            guard.active_label = Some("Prior Sound".to_string());
            guard.last_error = None;
        }

        let mut bad_cfg = AppConfig::default();
        bad_cfg.sound_theme = SoundTheme::Custom;
        bad_cfg.custom_sound_path = Some("Z:\\nonexistent\\missing_death_sound.ogg".to_string());
        let err = player.play_config(&bad_cfg, None).unwrap_err();
        assert!(err.contains("not found"));
        assert!(!player.is_playing());
        assert_eq!(player.generation(), 6);
        assert_eq!(player.status_snapshot().active_label, None);
        assert_eq!(player.status_snapshot().last_error, Some(err));

        player.stop();
        assert_eq!(player.generation(), 7);
        assert!(!player.is_playing());
        assert_eq!(player.status_snapshot().last_error, None);
    }
}
