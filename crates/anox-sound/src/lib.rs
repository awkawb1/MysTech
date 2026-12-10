//! Parsers for Anachronox's `SOUND.dat` asset formats:
//! - **`.lip`** ([`LipTrack`]): 682 Magpie Pro 30-FPS lip-sync tracks (71,658
//!   keyframes) mapping frames to visemes (`A`–`I`, `closed`, `<none>`) that
//!   drive `.ctc` facial morph targets (`1_Mouth_A`..`1_Mouth_I`,
//!   `1_MouthClosed`).
//! - **`.scn`** ([`SoundScene`]): 943 voiced-dialogue scene descriptors pairing
//!   a `soundfile=` audio clip with one or more `actor<N>=` `.lip` tracks.
//! - **`.wav`** ([`WavAudio`]): 1,932 uncompressed PCM RIFF/WAVE sound effects
//!   and battle voices (8-bit or 16-bit, mono or stereo, 11025/22050/44100 Hz).
//!
//! Together these cover **3,557 / 3,570** entries in retail `SOUND.dat`
//! (the remaining 13 entries are 2 `.mp3` clips, 9 Magpie UI `.bmp` icons, and
//! 2 Magpie Pro project files `paco.mge`/`paco_impaco.mgp`, from which the
//! 30 FPS rate `FramesPerSecond=30.000000` was confirmed).
//!
//! This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat`
//! directly — callers extract entries from `SOUND.dat` and pass them to
//! [`LipTrack::parse`], [`SoundScene::parse`], or [`WavAudio::parse`].
//!
//! # Confirmed retail layouts (validated 100% across `SOUND.dat`)
//!
//! ### `.lip` (682 / 682 files, pure ASCII CSV)
//! - Header line is one of three variants:
//!   - `Frame#,Mouth` (608 files)
//!   - `Frame#,mouth` (72 files)
//!   - `Frame#,eyes,Mouth` (2 files: `dialog\boots\magpie\sockb.lip` and
//!     `sockg.lip`, where `sockg.lip` also uses **sparse** non-contiguous frame
//!     numbers `0, 135, 136, 139, ...`).
//! - Data rows are `<frame_u32>,[<eyes>,]<viseme>` where `<viseme>` is
//!   case-insensitively one of `<none>`, `closed`, or `A`..`I`, mapping 1-to-1
//!   to `.ctc` character morph targets (`1_Mouth_A`..`1_Mouth_I` and
//!   `1_MouthClosed`, confirmed on `boots.ctc`, `grumpos.ctc`, `rho.ctc`, and
//!   `stiletto.ctc`).
//!
//! ### `.scn` (943 / 943 files, pure ASCII `key=value`)
//! - Always contains `soundfile=<relative_path>` (943 / 943).
//! - Optionally contains `actor1=<lip_stem>` (691 files) and `actor2=<lip_stem>`
//!   (1 file: `dialog\boots\sock.scn`, referencing both `sockb` and `sockg`).
//!
//! ### `.wav` (1,932 / 1,932 files, RIFF/WAVE PCM)
//! - 100% standard RIFF/WAVE `format_tag == 1` (uncompressed PCM):
//!   - 1,790 mono 22050 Hz 16-bit
//!   - 77 mono 22050 Hz 8-bit
//!   - 44 mono 44100 Hz 16-bit
//!   - 10 stereo 44100 Hz 16-bit
//!   - 10 mono 11025 Hz 16-bit
//!   - 1 stereo 22050 Hz 16-bit

use std::fmt;

/// Default Magpie Pro lip-sync frame rate (`FramesPerSecond=30.000000`,
/// confirmed from `SOUND.dat :: dialog\paco\magpie\magpiefiles\paco_impaco.mgp`).
pub const DEFAULT_LIP_FPS: f32 = 30.0;

/// Mouth viseme shape in a `.lip` lip-sync track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Viseme {
    #[default]
    None,
    Closed,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
}

impl Viseme {
    /// Parses a `.lip` CSV viseme token (`<none>`, `closed`, `A`..`I`,
    /// case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "<none>" | "" => Some(Self::None),
            "closed" => Some(Self::Closed),
            "a" => Some(Self::A),
            "b" => Some(Self::B),
            "c" => Some(Self::C),
            "d" => Some(Self::D),
            "e" => Some(Self::E),
            "f" => Some(Self::F),
            "g" => Some(Self::G),
            "h" => Some(Self::H),
            "i" => Some(Self::I),
            _ => None,
        }
    }

    /// Returns the matching `.ctc` character morph target name (confirmed
    /// identical across `boots.ctc`, `grumpos.ctc`, `rho.ctc`, and
    /// `stiletto.ctc`), or `None` for [`Viseme::None`] (neutral rest pose).
    pub fn ctc_morph_name(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Closed => Some("1_MouthClosed"),
            Self::A => Some("1_Mouth_A"),
            Self::B => Some("1_Mouth_B"),
            Self::C => Some("1_Mouth_C"),
            Self::D => Some("1_Mouth_D"),
            Self::E => Some("1_Mouth_E"),
            Self::F => Some("1_Mouth_F"),
            Self::G => Some("1_Mouth_G"),
            Self::H => Some("1_Mouth_H"),
            Self::I => Some("1_Mouth_I"),
        }
    }
}

/// One row of a parsed `.lip` lip-sync track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LipKeyframe {
    pub frame: u32,
    pub mouth: Viseme,
    /// Optional value from the `eyes` column (`None` when absent or `<none>`).
    pub eyes: Option<String>,
}

/// Parsed Magpie Pro `.lip` lip-sync track (30 FPS).
#[derive(Debug, Clone, PartialEq)]
pub struct LipTrack {
    pub fps: f32,
    pub has_eyes_column: bool,
    /// Keyframes sorted by ascending `frame` (may be sparse, e.g. `sockg.lip`).
    pub keyframes: Vec<LipKeyframe>,
}

/// Parsed `.scn` voiced-dialogue descriptor pairing an audio clip with one or
/// more actor `.lip` tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundScene {
    pub soundfile: String,
    /// `(actor_number, lip_path_stem)` pairs in order (e.g. `(1, "dialog/boots/magpie/sockb")`).
    pub actors: Vec<(u32, String)>,
}

/// Decoded RIFF/WAVE uncompressed PCM audio (`.wav`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavAudio {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    /// Raw PCM bytes from the `data` chunk.
    pub data: Vec<u8>,
}

/// Errors returned while parsing `.lip`, `.scn`, or `.wav` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundError {
    InvalidUtf8(String),
    MalformedLine { line: usize, detail: String },
    MissingField(&'static str),
    InvalidWav(&'static str),
    UnsupportedWavFormat { format_tag: u16, bits_per_sample: u16 },
}

impl fmt::Display for SoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8(e) => write!(f, "invalid UTF-8: {e}"),
            Self::MalformedLine { line, detail } => write!(f, "line {line}: {detail}"),
            Self::MissingField(name) => write!(f, "missing required field `{name}`"),
            Self::InvalidWav(msg) => write!(f, "invalid WAV file: {msg}"),
            Self::UnsupportedWavFormat { format_tag, bits_per_sample } => {
                write!(f, "unsupported WAV format tag {format_tag} ({bits_per_sample}-bit)")
            }
        }
    }
}

impl std::error::Error for SoundError {}

impl LipTrack {
    /// Parses a `.lip` file from raw ASCII/UTF-8 bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, SoundError> {
        let text = std::str::from_utf8(bytes).map_err(|e| SoundError::InvalidUtf8(e.to_string()))?;
        Self::parse_str(text)
    }

    /// Parses a `.lip` file from a `&str`.
    pub fn parse_str(text: &str) -> Result<Self, SoundError> {
        let mut lines = text.lines().enumerate();
        let mut has_eyes_column = false;
        let mut saw_header = false;

        for (idx, raw) in lines.by_ref() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let cols: Vec<String> = trimmed.split(',').map(|c| c.trim().to_ascii_lowercase()).collect();
            if cols.len() == 2 && cols[0] == "frame#" && cols[1] == "mouth" {
                has_eyes_column = false;
                saw_header = true;
                break;
            } else if cols.len() == 3 && cols[0] == "frame#" && cols[1] == "eyes" && cols[2] == "mouth" {
                has_eyes_column = true;
                saw_header = true;
                break;
            } else {
                return Err(SoundError::MalformedLine {
                    line: idx + 1,
                    detail: format!("unexpected .lip header `{trimmed}`"),
                });
            }
        }
        if !saw_header {
            return Err(SoundError::MissingField("Frame#,Mouth header"));
        }

        let expected_cols = if has_eyes_column { 3 } else { 2 };
        let mut keyframes = Vec::new();
        for (idx, raw) in lines {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
            if cols.len() != expected_cols {
                return Err(SoundError::MalformedLine {
                    line: line_no,
                    detail: format!("expected {expected_cols} columns, got {} in `{trimmed}`", cols.len()),
                });
            }
            let frame = cols[0].parse::<u32>().map_err(|_| SoundError::MalformedLine {
                line: line_no,
                detail: format!("invalid frame number `{}`", cols[0]),
            })?;
            let (eyes, mouth_str) = if has_eyes_column {
                let e = cols[1];
                let eyes_opt = if e.is_empty() || e.eq_ignore_ascii_case("<none>") {
                    None
                } else {
                    Some(e.to_string())
                };
                (eyes_opt, cols[2])
            } else {
                (None, cols[1])
            };
            let mouth = Viseme::parse(mouth_str).ok_or_else(|| SoundError::MalformedLine {
                line: line_no,
                detail: format!("unknown mouth viseme `{mouth_str}`"),
            })?;
            keyframes.push(LipKeyframe { frame, mouth, eyes });
        }

        keyframes.sort_by_key(|k| k.frame);
        Ok(Self {
            fps: DEFAULT_LIP_FPS,
            has_eyes_column,
            keyframes,
        })
    }

    /// Returns the active [`Viseme`] at `frame` via step-hold lookup (handles
    /// both dense per-frame tables and sparse tracks like `sockg.lip`).
    pub fn viseme_at_frame(&self, frame: u32) -> Viseme {
        if self.keyframes.is_empty() {
            return Viseme::None;
        }
        let idx = self.keyframes.partition_point(|k| k.frame <= frame);
        if idx == 0 {
            Viseme::None
        } else {
            self.keyframes[idx - 1].mouth
        }
    }

    /// Returns the active [`Viseme`] at playback timestamp `time_sec` (using
    /// `self.fps`, default 30.0).
    pub fn viseme_at_time(&self, time_sec: f32) -> Viseme {
        if time_sec < 0.0 || !time_sec.is_finite() {
            return Viseme::None;
        }
        let frame = (time_sec * self.fps).floor() as u32;
        self.viseme_at_frame(frame)
    }

    /// Total track duration in seconds (`(last_frame + 1) / fps`).
    pub fn duration_sec(&self) -> f32 {
        match self.keyframes.last() {
            Some(last) => (last.frame + 1) as f32 / self.fps,
            None => 0.0,
        }
    }
}

impl SoundScene {
    /// Parses a `.scn` file from raw ASCII/UTF-8 bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, SoundError> {
        let text = std::str::from_utf8(bytes).map_err(|e| SoundError::InvalidUtf8(e.to_string()))?;
        Self::parse_str(text)
    }

    /// Parses a `.scn` file from a `&str`.
    pub fn parse_str(text: &str) -> Result<Self, SoundError> {
        let mut soundfile: Option<String> = None;
        let mut actors: Vec<(u32, String)> = Vec::new();

        for (idx, raw) in text.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((raw_k, raw_v)) = trimmed.split_once('=') else {
                return Err(SoundError::MalformedLine {
                    line: line_no,
                    detail: format!("expected `key=value`, got `{trimmed}`"),
                });
            };
            let key = raw_k.trim().to_ascii_lowercase();
            let val = raw_v.trim().to_string();
            if key == "soundfile" {
                soundfile = Some(val);
            } else if let Some(num_str) = key.strip_prefix("actor") {
                let actor_num = num_str.parse::<u32>().map_err(|_| SoundError::MalformedLine {
                    line: line_no,
                    detail: format!("invalid actor key `{key}`"),
                })?;
                actors.push((actor_num, val));
            } else {
                return Err(SoundError::MalformedLine {
                    line: line_no,
                    detail: format!("unknown .scn key `{key}`"),
                });
            }
        }

        let soundfile = soundfile.ok_or(SoundError::MissingField("soundfile"))?;
        Ok(Self { soundfile, actors })
    }

    /// Normalizes each `actor<N>` stem (e.g. `"dialog/boots/magpie/sockb"`)
    /// into its backslash-separated `SOUND.dat` `.lip` entry path
    /// (`"dialog\\boots\\magpie\\sockb.lip"`).
    pub fn actor_lip_archive_paths(&self) -> Vec<(u32, String)> {
        self.actors
            .iter()
            .map(|(n, stem)| {
                let norm = stem.replace('/', "\\");
                let with_ext = if norm.to_ascii_lowercase().ends_with(".lip") {
                    norm
                } else {
                    format!("{norm}.lip")
                };
                (*n, with_ext)
            })
            .collect()
    }
}

impl WavAudio {
    /// Parses a standard uncompressed PCM RIFF/WAVE file (`format_tag == 1`,
    /// 8-bit or 16-bit).
    pub fn parse(bytes: &[u8]) -> Result<Self, SoundError> {
        if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(SoundError::InvalidWav("missing RIFF/WAVE header"));
        }

        let mut fmt: Option<(u16, u16, u32, u16)> = None;
        let mut data: Option<Vec<u8>> = None;
        let mut pos = 12usize;

        while pos + 8 <= bytes.len() {
            let chunk_id = &bytes[pos..pos + 4];
            let chunk_len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let body_start = pos + 8;
            let body_end = body_start.saturating_add(chunk_len).min(bytes.len());
            let body = &bytes[body_start..body_end];

            if chunk_id == b"fmt " {
                if body.len() < 16 {
                    return Err(SoundError::InvalidWav("truncated fmt chunk"));
                }
                let format_tag = u16::from_le_bytes([body[0], body[1]]);
                let channels = u16::from_le_bytes([body[2], body[3]]);
                let sample_rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                let bits_per_sample = u16::from_le_bytes([body[14], body[15]]);
                fmt = Some((format_tag, channels, sample_rate, bits_per_sample));
            } else if chunk_id == b"data" {
                data = Some(body.to_vec());
            }

            // RIFF chunks are word-aligned (padded to even length).
            let padded = chunk_len.saturating_add(chunk_len & 1);
            pos = match body_start.checked_add(padded) {
                Some(next) if next > pos => next,
                _ => break,
            };
        }

        let (format_tag, channels, sample_rate, bits_per_sample) =
            fmt.ok_or(SoundError::InvalidWav("missing fmt chunk"))?;
        if format_tag != 1 || (bits_per_sample != 8 && bits_per_sample != 16) {
            return Err(SoundError::UnsupportedWavFormat { format_tag, bits_per_sample });
        }
        if channels == 0 || sample_rate == 0 {
            return Err(SoundError::InvalidWav("zero channels or sample rate"));
        }
        let data = data.ok_or(SoundError::InvalidWav("missing data chunk"))?;

        Ok(Self { channels, sample_rate, bits_per_sample, data })
    }

    /// Number of audio frames (samples per channel).
    pub fn frame_count(&self) -> usize {
        let bytes_per_frame = (self.channels as usize) * ((self.bits_per_sample as usize) / 8);
        self.data.len().checked_div(bytes_per_frame).unwrap_or(0)
    }

    /// Playback duration in seconds.
    pub fn duration_sec(&self) -> f64 {
        self.frame_count() as f64 / self.sample_rate as f64
    }

    /// Decodes PCM audio into interleaved signed 16-bit samples.
    pub fn samples_i16(&self) -> Vec<i16> {
        if self.bits_per_sample == 16 {
            self.data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c))
                .collect()
        } else {
            // Standard 8-bit WAV PCM is unsigned [0..=255] centered at 128.
            self.data.iter().map(|&b| ((b as i16) - 128) << 8).collect()
        }
    }

    /// Decodes PCM audio into interleaved normalized `f32` samples in `-1.0..=1.0`.
    pub fn samples_f32(&self) -> Vec<f32> {
        self.samples_i16()
            .into_iter()
            .map(|s| s as f32 / 32768.0)
            .collect()
    }
}
