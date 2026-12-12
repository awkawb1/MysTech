//! Parsers for Anachronox's `SOUND.dat` asset formats:
//! - **`.lip`** ([`LipTrack`]): 682 Magpie Pro 30-FPS lip-sync tracks (71,658
//!   keyframes) mapping frames to visemes (`A`–`I`, `closed`, `<none>`) that
//!   drive `.ctc` facial morph targets (`1_Mouth_A`..`1_Mouth_I`,
//!   `1_MouthClosed`).
//! - **`.scn`** ([`SoundScene`]): 943 voiced-dialogue scene descriptors pairing
//!   a `soundfile=` audio clip with one or more `actor<N>=` `.lip` tracks.
//! - **`.wav`** ([`WavAudio`]): 1,932 uncompressed PCM RIFF/WAVE sound effects
//!   and battle voices (8-bit or 16-bit, mono or stereo, 11025/22050/44100 Hz).
//! - **DirectMusic** ([`dmusic`]): native parsers for `.sgt` segment files,
//!   `.sty` style files, band forms, and `.dls` downloadable-sounds banks,
//!   plus an offline renderer ([`dmusic_render::render_segment`]) that
//!   expands sequence/style content with DLS sample voices (or a GM
//!   fallback synth) into an [`AudioClip`]. The GOG retail install ships
//!   no `.sgt`/`.sty`/`.dls` payloads (music was pre-rendered to MP3), so
//!   these parsers are validated against spec-built synthetic fixtures
//!   derived from Microsoft's `dmusicf.h` layouts — see the `dmusic`
//!   module docs.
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

pub mod dmusic;
pub mod dmusic_render;

pub use dmusic::{
    BandFile, BandInstrument, BandTrackItem, ChordItem, CommandItem, CurveItem, DlsFile,
    DlsInstrument, DlsRegion, DlsWave, SegmentFile, SegmentHeader, SeqItem, StyleFile, StyleNote,
    StylePart, StylePattern, TempoItem, TimeSignature, UnfoInfo, WaveSample as DlsWaveSample,
};
pub use dmusic_render::{render_segment, RenderOptions, RenderedSegment, SegmentSources};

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
    MalformedLine {
        line: usize,
        detail: String,
    },
    MissingField(&'static str),
    InvalidWav(&'static str),
    UnsupportedWavFormat {
        format_tag: u16,
        bits_per_sample: u16,
    },
    InvalidMp3(String),
    InvalidDmusic(String),
}

impl fmt::Display for SoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8(e) => write!(f, "invalid UTF-8: {e}"),
            Self::MalformedLine { line, detail } => write!(f, "line {line}: {detail}"),
            Self::MissingField(name) => write!(f, "missing required field `{name}`"),
            Self::InvalidWav(msg) => write!(f, "invalid WAV file: {msg}"),
            Self::UnsupportedWavFormat {
                format_tag,
                bits_per_sample,
            } => {
                write!(
                    f,
                    "unsupported WAV format tag {format_tag} ({bits_per_sample}-bit)"
                )
            }
            Self::InvalidMp3(msg) => write!(f, "invalid MP3 file: {msg}"),
            Self::InvalidDmusic(msg) => write!(f, "invalid DirectMusic file: {msg}"),
        }
    }
}

impl std::error::Error for SoundError {}

impl LipTrack {
    /// Parses a `.lip` file from raw ASCII/UTF-8 bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, SoundError> {
        let text =
            std::str::from_utf8(bytes).map_err(|e| SoundError::InvalidUtf8(e.to_string()))?;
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
            let cols: Vec<String> = trimmed
                .split(',')
                .map(|c| c.trim().to_ascii_lowercase())
                .collect();
            if cols.len() == 2 && cols[0] == "frame#" && cols[1] == "mouth" {
                has_eyes_column = false;
                saw_header = true;
                break;
            } else if cols.len() == 3
                && cols[0] == "frame#"
                && cols[1] == "eyes"
                && cols[2] == "mouth"
            {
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
                    detail: format!(
                        "expected {expected_cols} columns, got {} in `{trimmed}`",
                        cols.len()
                    ),
                });
            }
            let frame = cols[0]
                .parse::<u32>()
                .map_err(|_| SoundError::MalformedLine {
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
        let text =
            std::str::from_utf8(bytes).map_err(|e| SoundError::InvalidUtf8(e.to_string()))?;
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
                let actor_num = num_str
                    .parse::<u32>()
                    .map_err(|_| SoundError::MalformedLine {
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
            let chunk_len =
                u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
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
            return Err(SoundError::UnsupportedWavFormat {
                format_tag,
                bits_per_sample,
            });
        }
        if channels == 0 || sample_rate == 0 {
            return Err(SoundError::InvalidWav("zero channels or sample rate"));
        }
        let data = data.ok_or(SoundError::InvalidWav("missing data chunk"))?;

        Ok(Self {
            channels,
            sample_rate,
            bits_per_sample,
            data,
        })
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

/// Decoded MPEG Layer III (`.mp3`) audio clip (from `SOUND.dat`,
/// `anoxdata/MUSIC/`, or `anoxdata/SOUND/`).
#[derive(Debug, Clone, PartialEq)]
pub struct Mp3Audio {
    pub channels: u16,
    pub sample_rate: u32,
    /// Interleaved normalized `f32` samples in `-1.0..=1.0`.
    pub samples: Vec<f32>,
}

impl Mp3Audio {
    /// Decodes an MP3 byte stream into interleaved `f32` PCM using pure-Rust
    /// `symphonia`.
    pub fn parse(bytes: &[u8]) -> Result<Self, SoundError> {
        use std::io::Cursor;
        use symphonia::core::audio::SampleBuffer;
        use symphonia::core::codecs::DecoderOptions;
        use symphonia::core::errors::Error as SymError;
        use symphonia::core::formats::FormatOptions;
        use symphonia::core::io::MediaSourceStream;
        use symphonia::core::meta::MetadataOptions;
        use symphonia::core::probe::Hint;

        let mss = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("mp3");

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| SoundError::InvalidMp3(e.to_string()))?;

        let mut format = probed.format;
        let track = format
            .default_track()
            .ok_or_else(|| SoundError::InvalidMp3("no default audio track".into()))?;
        let track_id = track.id;
        let mut decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| SoundError::InvalidMp3(e.to_string()))?;

        let mut sample_rate = track.codec_params.sample_rate.unwrap_or(0);
        let mut channels = track
            .codec_params
            .channels
            .map(|c| c.count() as u16)
            .unwrap_or(0);
        let mut samples = Vec::new();
        let mut sample_buf: Option<SampleBuffer<f32>> = None;

        loop {
            let packet = match format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(ref e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    break
                }
                Err(SymError::ResetRequired) => {
                    decoder.reset();
                    continue;
                }
                Err(e) => {
                    if !samples.is_empty() {
                        break;
                    }
                    return Err(SoundError::InvalidMp3(e.to_string()));
                }
            };
            if packet.track_id() != track_id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    if sample_rate == 0 {
                        sample_rate = spec.rate;
                    }
                    if channels == 0 {
                        channels = spec.channels.count() as u16;
                    }
                    let buf = sample_buf.get_or_insert_with(|| {
                        SampleBuffer::<f32>::new(decoded.capacity() as u64, spec)
                    });
                    if buf.capacity() < decoded.frames() * spec.channels.count() {
                        *buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                    }
                    buf.copy_interleaved_ref(decoded);
                    samples.extend_from_slice(buf.samples());
                }
                Err(SymError::DecodeError(_)) => continue,
                Err(e) => {
                    if !samples.is_empty() {
                        break;
                    }
                    return Err(SoundError::InvalidMp3(e.to_string()));
                }
            }
        }

        if sample_rate == 0 || channels == 0 || samples.is_empty() {
            return Err(SoundError::InvalidMp3("decoded 0 audio samples".into()));
        }

        Ok(Self {
            channels,
            sample_rate,
            samples,
        })
    }

    pub fn frame_count(&self) -> usize {
        self.samples
            .len()
            .checked_div(self.channels as usize)
            .unwrap_or(0)
    }

    pub fn duration_sec(&self) -> f64 {
        self.frame_count() as f64 / self.sample_rate as f64
    }
}

/// Unified decoded `f32` PCM audio clip (from either `.wav` or `.mp3`), ready
/// for multi-voice playback inside [`AudioMixer`].
#[derive(Debug, Clone, PartialEq)]
pub struct AudioClip {
    pub channels: u16,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

impl AudioClip {
    pub fn from_wav(wav: &WavAudio) -> Self {
        Self {
            channels: wav.channels,
            sample_rate: wav.sample_rate,
            samples: wav.samples_f32(),
        }
    }

    pub fn from_mp3(mp3: Mp3Audio) -> Self {
        Self {
            channels: mp3.channels,
            sample_rate: mp3.sample_rate,
            samples: mp3.samples,
        }
    }

    pub fn frame_count(&self) -> usize {
        self.samples
            .len()
            .checked_div(self.channels as usize)
            .unwrap_or(0)
    }

    pub fn duration_sec(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frame_count() as f64 / self.sample_rate as f64
        }
    }

    /// Linearly interpolates stereo `(left, right)` samples at fractional frame
    /// position `pos`.
    pub fn sample_stereo_at(&self, pos: f64) -> (f32, f32) {
        let frames = self.frame_count();
        if frames == 0 || self.channels == 0 {
            return (0.0, 0.0);
        }
        let i0 = (pos.floor() as isize).clamp(0, frames as isize - 1) as usize;
        let i1 = (i0 + 1).min(frames - 1);
        let frac = (pos - i0 as f64).clamp(0.0, 1.0) as f32;
        let ch = self.channels as usize;

        let read_pair = |idx: usize| -> (f32, f32) {
            let base = idx * ch;
            let l = self.samples.get(base).copied().unwrap_or(0.0);
            let r = if ch >= 2 {
                self.samples.get(base + 1).copied().unwrap_or(l)
            } else {
                l
            };
            (l, r)
        };
        let (l0, r0) = read_pair(i0);
        let (l1, r1) = read_pair(i1);
        (l0 + (l1 - l0) * frac, r0 + (r1 - r0) * frac)
    }
}

/// Output sample rate used by [`AudioMixer`] and [`AudioOutput`].
pub const MIXER_SAMPLE_RATE: u32 = 44_100;

/// Live metering snapshot produced by [`AudioMixer::mix_into`] for real-time
/// HUD visualizers (stereo peak/RMS, 16-band log spectrum, 64-point waveform).
#[derive(Debug, Clone, Copy)]
pub struct MixMeters {
    pub peak_l: f32,
    pub peak_r: f32,
    pub rms_l: f32,
    pub rms_r: f32,
    pub bands: [f32; 16],
    pub waveform: [f32; 64],
}

impl Default for MixMeters {
    fn default() -> Self {
        Self {
            peak_l: 0.0,
            peak_r: 0.0,
            rms_l: 0.0,
            rms_r: 0.0,
            bands: [0.0; 16],
            waveform: [0.0; 64],
        }
    }
}

struct ActiveVoice {
    clip: std::sync::Arc<AudioClip>,
    frame_pos: f64,
    volume: f32,
    pan: f32,
    /// `None` loops forever; `Some(n)` is the total number of plays remaining,
    /// including the current pass.
    plays_remaining: Option<u32>,
    /// Optional caller-chosen handle (APE `loopsound`/`stopsound` paths and
    /// ambient names), matched case-insensitively by
    /// [`AudioMixer::stop_sfx_named`].
    name: Option<String>,
    /// Optional loop region in clip frames (DirectMusic segment
    /// `loop_start`/`loop_end`): playback wraps from `loop_end` back to
    /// `loop_start` while plays remain, instead of wrapping at the clip
    /// end. `plays_remaining` then counts loop-region passes.
    loop_start_frame: Option<f64>,
    loop_end_frame: Option<f64>,
}

/// Pure-Rust real-time stereo software audio mixer (44.1 kHz) supporting one
/// looping music track and arbitrary concurrent SFX / voiced-dialogue clips
/// with linear resampling, stereo panning, soft limiting, and live metering.
pub struct AudioMixer {
    pub sample_rate: u32,
    pub master_volume: f32,
    pub muted: bool,
    music: Option<ActiveVoice>,
    /// APE `pauselevelmusic`/`resumelevelmusic`: while true the music voice
    /// stays loaded at its current position but is not advanced or mixed.
    music_paused: bool,
    sfx: Vec<ActiveVoice>,
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self::new(MIXER_SAMPLE_RATE)
    }
}

impl AudioMixer {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000),
            master_volume: 0.85,
            muted: false,
            music: None,
            music_paused: false,
            sfx: Vec::new(),
        }
    }

    pub fn play_music(&mut self, clip: std::sync::Arc<AudioClip>, volume: f32, looping: bool) {
        self.music_paused = false;
        self.music = Some(ActiveVoice {
            clip,
            frame_pos: 0.0,
            volume: volume.clamp(0.0, 2.0),
            pan: 0.0,
            plays_remaining: if looping { None } else { Some(1) },
            name: None,
            loop_start_frame: None,
            loop_end_frame: None,
        });
    }

    /// Starts a music clip for a finite number of complete plays. A count of
    /// zero is treated as one play. This is used by legacy APE
    /// `playmusicseg <segment> <repeat-count>` calls.
    pub fn play_music_n_times(
        &mut self,
        clip: std::sync::Arc<AudioClip>,
        volume: f32,
        play_count: u32,
    ) {
        self.music_paused = false;
        self.music = Some(ActiveVoice {
            clip,
            frame_pos: 0.0,
            volume: volume.clamp(0.0, 2.0),
            pan: 0.0,
            plays_remaining: Some(play_count.max(1)),
            name: None,
            loop_start_frame: None,
            loop_end_frame: None,
        });
    }

    /// Starts a music clip that loops the region
    /// `[loop_start_frame, loop_end_frame)` (clip frames) instead of the
    /// whole clip — the DirectMusic segment `loop_start`/`loop_end`
    /// semantics. The intro before `loop_start_frame` plays once; each
    /// arrival at `loop_end_frame` wraps back to `loop_start_frame` while
    /// plays remain. `plays` counts loop-region passes (`None` = forever,
    /// `Some(0)` treated as one pass). A degenerate region (`end <= start`
    /// or beyond the clip) falls back to whole-clip looping.
    pub fn play_music_with_loop(
        &mut self,
        clip: std::sync::Arc<AudioClip>,
        volume: f32,
        plays: Option<u32>,
        loop_start_frame: Option<usize>,
        loop_end_frame: Option<usize>,
    ) {
        self.music_paused = false;
        let frames = clip.frame_count() as f64;
        let (ls, le) = match (loop_start_frame, loop_end_frame) {
            (Some(s), Some(e)) if e > s && (e as f64) <= frames && s < e => {
                (Some(s as f64), Some(e as f64))
            }
            _ => (None, None),
        };
        self.music = Some(ActiveVoice {
            clip,
            frame_pos: 0.0,
            volume: volume.clamp(0.0, 2.0),
            pan: 0.0,
            plays_remaining: plays.map(|n| n.max(1)),
            name: None,
            loop_start_frame: ls,
            loop_end_frame: le,
        });
    }

    pub fn stop_music(&mut self) {
        self.music = None;
        self.music_paused = false;
    }

    /// APE `pauselevelmusic`: holds the current music voice at its position
    /// (not mixed, not advanced) until [`AudioMixer::resume_music`].
    pub fn pause_music(&mut self) {
        if self.music.is_some() {
            self.music_paused = true;
        }
    }

    /// APE `resumelevelmusic`: undoes [`AudioMixer::pause_music`].
    pub fn resume_music(&mut self) {
        self.music_paused = false;
    }

    pub fn music_paused(&self) -> bool {
        self.music_paused && self.music.is_some()
    }

    /// Starts a one-shot SFX or voiced dialogue clip (`pan` in `-1.0..=1.0`).
    pub fn play_sfx(&mut self, clip: std::sync::Arc<AudioClip>, volume: f32, pan: f32) {
        self.sfx.push(ActiveVoice {
            clip,
            frame_pos: 0.0,
            volume: volume.clamp(0.0, 2.0),
            pan: pan.clamp(-1.0, 1.0),
            plays_remaining: Some(1),
            name: None,
            loop_start_frame: None,
            loop_end_frame: None,
        });
    }

    /// Starts a named SFX voice (optionally looping) that
    /// [`AudioMixer::stop_sfx_named`] can later stop by name - the APE
    /// `loopsound`/`stopsound` and ambient-sound pairs.
    pub fn play_named_sfx(
        &mut self,
        clip: std::sync::Arc<AudioClip>,
        volume: f32,
        pan: f32,
        looping: bool,
        name: impl Into<String>,
    ) {
        self.sfx.push(ActiveVoice {
            clip,
            frame_pos: 0.0,
            volume: volume.clamp(0.0, 2.0),
            pan: pan.clamp(-1.0, 1.0),
            plays_remaining: if looping { None } else { Some(1) },
            name: Some(name.into()),
            loop_start_frame: None,
            loop_end_frame: None,
        });
    }

    /// Stops every SFX voice started with this name (case-insensitive),
    /// returning how many voices were removed.
    pub fn stop_sfx_named(&mut self, name: &str) -> usize {
        let before = self.sfx.len();
        self.sfx.retain(|v| {
            !v.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        });
        before - self.sfx.len()
    }

    pub fn active_voice_count(&self) -> usize {
        self.sfx.len() + usize::from(self.music.is_some())
    }

    pub fn music_position_sec(&self) -> f64 {
        self.music
            .as_ref()
            .map(|m| m.frame_pos / m.clip.sample_rate.max(1) as f64)
            .unwrap_or(0.0)
    }

    pub fn music_duration_sec(&self) -> f64 {
        self.music
            .as_ref()
            .map(|m| m.clip.duration_sec())
            .unwrap_or(0.0)
    }

    /// Mixes `out_stereo.len() / 2` stereo frames into `out_stereo`
    /// (interleaved `[L0, R0, L1, R1, ...]`) and returns live [`MixMeters`].
    pub fn mix_into(&mut self, out_stereo: &mut [f32]) -> MixMeters {
        out_stereo.fill(0.0);
        let num_frames = out_stereo.len() / 2;
        if num_frames == 0 {
            return MixMeters::default();
        }

        let out_sr = self.sample_rate as f64;
        let gain = if self.muted { 0.0 } else { self.master_volume };

        let mix_voice = |v: &mut ActiveVoice, dst: &mut [f32]| -> bool {
            let clip_frames = v.clip.frame_count();
            if clip_frames == 0 {
                return false;
            }
            let step = v.clip.sample_rate as f64 / out_sr;
            let pan_l = ((1.0 - v.pan) * 0.5).sqrt() * v.volume;
            let pan_r = ((1.0 + v.pan) * 0.5).sqrt() * v.volume;
            for f in 0..num_frames {
                // Loop region (DirectMusic segments): wrap at loop_end
                // back to loop_start while plays remain. The loop region
                // counts as one play per pass through it.
                if let (Some(ls), Some(le)) = (v.loop_start_frame, v.loop_end_frame) {
                    if v.frame_pos >= le {
                        let span = le - ls;
                        loop {
                            match &mut v.plays_remaining {
                                None => {}
                                Some(remaining) if *remaining > 1 => *remaining -= 1,
                                Some(_) => return false,
                            }
                            v.frame_pos -= span;
                            if v.frame_pos < le {
                                break;
                            }
                        }
                    }
                } else if v.frame_pos >= clip_frames as f64 {
                    match &mut v.plays_remaining {
                        None => v.frame_pos %= clip_frames as f64,
                        Some(remaining) if *remaining > 1 => {
                            *remaining -= 1;
                            v.frame_pos %= clip_frames as f64;
                        }
                        Some(_) => return false,
                    }
                }
                let (l, r) = v.clip.sample_stereo_at(v.frame_pos);
                dst[f * 2] += l * pan_l;
                dst[f * 2 + 1] += r * pan_r;
                v.frame_pos += step;
            }
            if let (Some(_ls), Some(le)) = (v.loop_start_frame, v.loop_end_frame) {
                v.plays_remaining.is_none()
                    || v.plays_remaining
                        .is_some_and(|remaining| remaining > 1 || v.frame_pos < le)
            } else {
                v.plays_remaining.is_none()
                    || v.plays_remaining
                        .is_some_and(|remaining| remaining > 1 || v.frame_pos < clip_frames as f64)
            }
        };

        if !self.music_paused {
            if let Some(ref mut m) = self.music {
                if !mix_voice(m, out_stereo) {
                    self.music = None;
                }
            }
        }
        self.sfx.retain_mut(|v| mix_voice(v, out_stereo));

        let mut peak_l = 0.0f32;
        let mut peak_r = 0.0f32;
        let mut sum_sq_l = 0.0f64;
        let mut sum_sq_r = 0.0f64;
        for f in 0..num_frames {
            let l = (out_stereo[f * 2] * gain).tanh();
            let r = (out_stereo[f * 2 + 1] * gain).tanh();
            out_stereo[f * 2] = l;
            out_stereo[f * 2 + 1] = r;
            peak_l = peak_l.max(l.abs());
            peak_r = peak_r.max(r.abs());
            sum_sq_l += (l as f64) * (l as f64);
            sum_sq_r += (r as f64) * (r as f64);
        }

        let mut waveform = [0.0f32; 64];
        for (i, w) in waveform.iter_mut().enumerate() {
            let idx = (i * num_frames) / 64;
            *w = 0.5 * (out_stereo[idx * 2] + out_stereo[idx * 2 + 1]);
        }

        // 16 logarithmically-spaced Goertzel energy bands from 60 Hz to 12 kHz
        let mut bands = [0.0f32; 16];
        let n_goertzel = num_frames.min(512);
        let freqs: [f32; 16] = [
            60.0, 95.0, 140.0, 210.0, 310.0, 450.0, 650.0, 950.0, 1350.0, 1950.0, 2800.0, 4000.0,
            5600.0, 7600.0, 9800.0, 12000.0,
        ];
        for (bi, &freq) in freqs.iter().enumerate() {
            let omega = 2.0 * std::f32::consts::PI * freq / (self.sample_rate as f32);
            let coeff = 2.0 * omega.cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for f in 0..n_goertzel {
                let x = 0.5 * (out_stereo[f * 2] + out_stereo[f * 2 + 1]);
                let s0 = x + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
            let mag = (power.sqrt() / (n_goertzel as f32 * 0.045)).clamp(0.0, 1.0);
            bands[bi] = mag.powf(0.65);
        }

        MixMeters {
            peak_l,
            peak_r,
            rms_l: (sum_sq_l / num_frames as f64).sqrt() as f32,
            rms_r: (sum_sq_r / num_frames as f64).sqrt() as f32,
            bands,
            waveform,
        }
    }
}

/// Optional live streaming audio output thread backed by [`AudioMixer`].
/// Streams 44.1 kHz stereo s16 PCM to PipeWire (`pw-cat`), PulseAudio
/// (`pacat`), or ALSA (`aplay`) when `enable_device` is `true`, and gracefully
/// falls back to silent real-time software mixing if no audio daemon is
/// reachable (or in automated/headless demo runs).
pub struct AudioOutput {
    mixer: std::sync::Arc<std::sync::Mutex<AudioMixer>>,
    meters: std::sync::Arc<std::sync::Mutex<MixMeters>>,
    stop_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    backend_name: &'static str,
}

impl AudioOutput {
    pub fn start(enable_device: bool) -> Self {
        use std::io::Write;
        use std::process::{Command, Stdio};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        let mixer = Arc::new(Mutex::new(AudioMixer::new(MIXER_SAMPLE_RATE)));
        let meters = Arc::new(Mutex::new(MixMeters::default()));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let mut child_and_name: Option<(std::process::Child, &'static str)> = None;
        if enable_device {
            let candidates: [(&'static str, &[&str]); 3] = [
                (
                    "pw-cat",
                    &[
                        "--playback",
                        "--raw",
                        "--rate",
                        "44100",
                        "--channels",
                        "2",
                        "--format",
                        "s16",
                        "-",
                    ],
                ),
                (
                    "pacat",
                    &[
                        "--playback",
                        "--raw",
                        "--rate=44100",
                        "--channels=2",
                        "--format=s16le",
                    ],
                ),
                (
                    "aplay",
                    &[
                        "-q", "-t", "raw", "-f", "S16_LE", "-r", "44100", "-c", "2", "-",
                    ],
                ),
            ];
            for (bin, args) in candidates {
                if let Ok(ch) = Command::new(bin)
                    .args(args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    child_and_name = Some((ch, bin));
                    break;
                }
            }
        }

        let backend_name = child_and_name
            .as_ref()
            .map(|(_, n)| *n)
            .unwrap_or("software-silent");
        let mixer_t = Arc::clone(&mixer);
        let meters_t = Arc::clone(&meters);
        let stop_t = Arc::clone(&stop_flag);

        std::thread::spawn(move || {
            let mut child = child_and_name.map(|(c, _)| c);
            let mut stdin = child.as_mut().and_then(|c| c.stdin.take());
            let mut fbuf = vec![0.0f32; 1024 * 2]; // ~23ms chunk @ 44.1 kHz stereo
            let mut bbuf = vec![0u8; 1024 * 2 * 2];
            while !stop_t.load(Ordering::Relaxed) {
                let m = {
                    let mut guard = mixer_t.lock().unwrap();
                    guard.mix_into(&mut fbuf)
                };
                if let Ok(mut mg) = meters_t.lock() {
                    *mg = m;
                }
                if let Some(ref mut pipe) = stdin {
                    for (i, &s) in fbuf.iter().enumerate() {
                        let q = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                        let le = q.to_le_bytes();
                        bbuf[i * 2] = le[0];
                        bbuf[i * 2 + 1] = le[1];
                    }
                    if pipe.write_all(&bbuf).is_err() {
                        stdin = None;
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(23));
                }
            }
            drop(stdin);
            if let Some(mut c) = child {
                let _ = c.kill();
                let _ = c.wait();
            }
        });

        Self {
            mixer,
            meters,
            stop_flag,
            backend_name,
        }
    }

    pub fn backend_name(&self) -> &'static str {
        self.backend_name
    }

    pub fn mixer(&self) -> &std::sync::Arc<std::sync::Mutex<AudioMixer>> {
        &self.mixer
    }

    pub fn meters(&self) -> MixMeters {
        *self.meters.lock().unwrap()
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.stop_flag
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
