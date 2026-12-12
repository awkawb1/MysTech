//! Offline DirectMusic segment renderer: expands a parsed `.sgt` (plus any
//! supplied `.sty` styles and `.dls` banks) into a stereo [`AudioClip`]
//! that the existing live [`crate::AudioMixer`] can play.
//!
//! The renderer is an offline, deterministic reimplementation of the parts
//! of DirectMusic playback that produce audible notes:
//!
//! - **Timing.** `MUSIC_TIME` ticks run at the performance-wide 768
//!   ticks-per-quarter-note grid (`DMUS_PPQ`); tempo-track items give
//!   quarter-notes-per-minute (default 120, as in Wine's `performance.c`,
//!   where `seconds = 60 * mt / (tempo * 768)` per tempo span). The
//!   `segh.dwResolution` field is *not* used for conversion: retail
//!   loaders already store `.sgt` times on the 768 grid (MIDI-file
//!   segments are rescaled at load time, Wine `midi.c`).
//! - **Sequence tracks** become timed MIDI events. Channel-less status
//!   bytes are combined with the item's PChannel; note-ons schedule an
//!   automatic note-off at `time + mtDuration` (Wine `seqtrack.c`
//!   behavior), and curve items become stepped pitch-bend/control events
//!   every 5 ticks with the documented shape functions (linear / instant /
//!   exp = phase^4 / log = sqrt / sine). A curve's reset value is emitted
//!   as a step at `start + duration + reset_duration` when the reset flag
//!   is set — a documented simplification of the retail ramp-to-reset.
//! - **Style tracks** are expanded by a small conductor mirroring the
//!   documented groove system: command items set the groove level/range
//!   (randomized within range by the seeded RNG) and embellishment
//!   (groove/fill/intro/break/end); patterns are selected from the active
//!   style by groove range + embellishment and repeated at their measure
//!   length until the next command; part notes are variation-filtered by
//!   bitmask, timed through the part's grid time signature, and
//!   transposed from music values through the active chord's sub-chord
//!   (scale/chord patterns, accidental, octave) following the algorithm
//!   as implemented by the GothicKit `dmusic` project
//!   (MIT-Modern-Variant) and cross-checked against the MSDN bit layout
//!   (octave [15:12], chord position [11:8], scale position [6:4],
//!   accidental [3:0]). Two deliberate deviations from that implementation:
//!   a note's `duration_range` randomizes its *duration* (the field's
//!   documented meaning) rather than its start offset, and notes whose
//!   variation bitmask is 0 are played in every variation (defensive; the
//!   documented semantics would silence them).
//! - **Instruments.** Band-track and style-band assignments map PChannels
//!   to patch/bank/transpose/pan/volume. Sample voices come from DLS
//!   regions matching the (transposed) key and velocity, pitch-shifted by
//!   unity note + fine tune (treated as cents, following the
//!   Wine/FluidSynth generator path; most banks author 0), with the
//!   volume envelope built from constant-connection articulations
//!   (attack/decay/release time-cents `2^(tc/1200)` s, sustain level in
//!   0.1% units against the 96 dB range, attenuation in 1/655360 dB).
//!   Velocity/key-scaled articulations, LFO/modulation destinations, and
//!   filter connections are not evaluated. When no DLS instrument matches,
//!   a small fixed GM-style oscillator voice is used (documented
//!   approximation: harmonic stacks by program family, noise/tone bursts
//!   for drum notes) so standalone segments always render something.
//! - **Looping.** The returned [`RenderedSegment`] carries the `segh` loop
//!   region in clip frames; [`crate::AudioMixer::play_music_with_loop`]
//!   repeats that region for the requested play count. One pass
//!   (`play_start..length` plus a release tail) is rendered into the clip.
//!
//! Not rendered (parsed and retained in the model, documented here):
//! segment-trigger/motif expansion, marker/resolution/anticipation style
//! data, SysEx, lyric/script tracks, wave tracks, audio-path effects, and
//! chordmap-file transposition (chord *tracks* inside the segment are
//! used). DLS references are resolved by bank/patch pool search across
//! the supplied banks; reference file-name/GUID matching against specific
//! banks is not performed because `DlsFile` carries no source filename.

use std::collections::HashMap;

use crate::dmusic::{
    BandInstrument, ChordItem, CommandItem, DlsFile, DmReference, SegmentFile, StyleFile,
    StylePattern, SubChord, TempoItem, TimeSignature,
};
use crate::{AudioClip, SoundError};

/// DirectMusic performance ticks per quarter note (`DMUS_PPQ`).
pub const PPQ: i64 = 768;
/// Default tempo when a segment has no tempo items (quarters/minute).
pub const DEFAULT_TEMPO: f64 = 120.0;
/// Release tail appended after the last tick so envelopes can ring out.
pub const RELEASE_TAIL_SEC: f64 = 1.5;

/// Tunable offline-render parameters.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub sample_rate: u32,
    /// Seed for pattern/variation/groove randomization (retail DirectMusic
    /// is intentionally nondeterministic here; ours is reproducible).
    pub seed: u64,
    /// Hard cap on rendered duration (seconds); longer segments are cut.
    pub max_duration_sec: f64,
    /// Maximum simultaneously sounding voices (oldest are stolen).
    pub max_voices: usize,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            sample_rate: crate::MIXER_SAMPLE_RATE,
            seed: 0xD15E_5EED,
            max_duration_sec: 1200.0,
            max_voices: 48,
        }
    }
}

/// External data a segment may reference: style files and DLS banks.
#[derive(Debug, Default)]
pub struct SegmentSources<'a> {
    pub styles: Vec<&'a StyleFile>,
    pub dls: Vec<&'a DlsFile>,
}

impl<'a> SegmentSources<'a> {
    /// Resolves a style-track reference by file name, then object name,
    /// then GUID; falls back to the only supplied style when exactly one
    /// exists and the reference carries no usable key.
    pub fn resolve_style(&self, reference: &DmReference) -> Option<&'a StyleFile> {
        let norm = |s: &str| {
            s.trim()
                .trim_end_matches(['"', '\0'])
                .replace('\\', "/")
                .to_ascii_lowercase()
        };
        if let Some(file) = &reference.file {
            let want = norm(file);
            let base = want.rsplit('/').next().unwrap_or(&want).to_string();
            if let Some(s) = self.styles.iter().find(|s| {
                s.info
                    .name
                    .as_ref()
                    .is_some_and(|n| norm(n) == want || norm(n) == base)
            }) {
                return Some(s);
            }
        }
        if let Some(name) = &reference.name {
            let want = norm(name);
            if let Some(s) = self
                .styles
                .iter()
                .find(|s| s.info.name.as_ref().is_some_and(|n| norm(n) == want))
            {
                return Some(s);
            }
        }
        if let Some(guid) = &reference.guid {
            if let Some(s) = self.styles.iter().find(|s| s.guid.as_ref() == Some(guid)) {
                return Some(s);
            }
        }
        if self.styles.len() == 1 {
            return Some(self.styles[0]);
        }
        None
    }

    /// First DLS instrument matching bank/patch across the supplied banks
    /// (later banks win on ties, mirroring "last definition overrides").
    fn find_instrument(
        &self,
        bank: u32,
        patch: u32,
    ) -> Option<(&'a DlsFile, &'a crate::dmusic::DlsInstrument)> {
        for &dls in self.dls.iter().rev() {
            if let Some(inst) = dls.instrument(bank, patch) {
                return Some((dls, inst));
            }
        }
        None
    }
}

/// Result of rendering one segment: the clip plus its loop region in
/// clip frames (when the segment header defines one).
#[derive(Debug, Clone)]
pub struct RenderedSegment {
    pub clip: AudioClip,
    pub loop_start_frame: Option<usize>,
    pub loop_end_frame: Option<usize>,
    pub length_ticks: i32,
    pub play_start_ticks: i32,
}

impl RenderedSegment {
    pub fn duration_sec(&self) -> f64 {
        self.clip.duration_sec()
    }
}

// ---------------------------------------------------------------------------
// Deterministic RNG (splitmix64)
// ---------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next_u64() % n
        }
    }

    /// Symmetric jitter in `[-range/2, +range/2]`.
    fn jitter(&mut self, range: u32) -> i64 {
        if range == 0 {
            return 0;
        }
        self.below(range as u64 + 1) as i64 - (range / 2) as i64
    }
}

// ---------------------------------------------------------------------------
// Tempo map
// ---------------------------------------------------------------------------

struct TempoMap {
    /// `(from_tick, tempo)` sorted; the first entry covers `-inf`.
    points: Vec<(i64, f64)>,
}

impl TempoMap {
    fn new(items: &[TempoItem], default_tempo: f64) -> Self {
        let mut points: Vec<(i64, f64)> = vec![(i64::MIN / 4, default_tempo)];
        for item in items {
            if item.tempo > 0.0 && item.tempo.is_finite() {
                points.push((item.time as i64, item.tempo));
            }
        }
        points.sort_by_key(|p| p.0);
        points.dedup_by_key(|p| p.0);
        Self { points }
    }

    /// Seconds from tick 0 to `tick` (negative before 0).
    fn seconds_at(&self, tick: i64) -> f64 {
        let mut sec = 0.0f64;
        if tick >= 0 {
            let mut cursor = 0i64;
            let mut tempo = self.tempo_at(0);
            let mut segs: Vec<(i64, f64)> = self
                .points
                .iter()
                .copied()
                .filter(|p| p.0 > 0 && p.0 < tick)
                .collect();
            segs.sort_by_key(|p| p.0);
            for (t, tp) in segs {
                sec += (t - cursor) as f64 * 60.0 / (tempo * PPQ as f64);
                cursor = t;
                tempo = tp;
            }
            sec += (tick - cursor) as f64 * 60.0 / (tempo * PPQ as f64);
            sec
        } else {
            let mut cursor = 0i64;
            let mut tempo = self.tempo_at(-1);
            let mut segs: Vec<(i64, f64)> = self
                .points
                .iter()
                .copied()
                .filter(|p| p.0 > tick && p.0 <= 0)
                .collect();
            segs.sort_by_key(|p| std::cmp::Reverse(p.0));
            for (t, tp) in segs {
                sec -= (cursor - t) as f64 * 60.0 / (tempo * PPQ as f64);
                cursor = t;
                tempo = tp;
            }
            sec -= (cursor - tick) as f64 * 60.0 / (tempo * PPQ as f64);
            sec
        }
    }

    fn tempo_at(&self, tick: i64) -> f64 {
        let mut tempo = self.points.first().map(|p| p.1).unwrap_or(DEFAULT_TEMPO);
        for &(t, tp) in &self.points {
            if t <= tick {
                tempo = tp;
            } else {
                break;
            }
        }
        tempo
    }
}

// ---------------------------------------------------------------------------
// Compiled event timeline (in ticks)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum EventKind {
    NoteOn { note: u8, velocity: u8 },
    NoteOff { note: u8 },
    Program { program: u8 },
    Control { cc: u8, value: u8 },
    Bend { value: i16 },
}

#[derive(Debug, Clone, Copy)]
struct Event {
    tick: i64,
    channel: u32,
    kind: EventKind,
    /// Lower sorts earlier at equal ticks (offs before control before ons).
    order: u8,
}

impl Event {
    fn note_on(tick: i64, channel: u32, note: u8, velocity: u8) -> Self {
        Self {
            tick,
            channel,
            kind: EventKind::NoteOn { note, velocity },
            order: 2,
        }
    }
    fn note_off(tick: i64, channel: u32, note: u8) -> Self {
        Self {
            tick,
            channel,
            kind: EventKind::NoteOff { note },
            order: 0,
        }
    }
}

fn curve_shape(shape: u8, phase: f64, start: f64, end: f64) -> f64 {
    let p = phase.clamp(0.0, 1.0);
    let t = match shape {
        1 => return end,
        2 => p.powi(4),
        3 => p.sqrt(),
        4 => ((p - 0.5) * std::f64::consts::PI).sin() * 0.5 + 0.5,
        _ => p,
    };
    start + (end - start) * t
}

#[allow(clippy::too_many_arguments)]
fn expand_curve(
    events: &mut Vec<Event>,
    start_tick: i64,
    duration: i64,
    reset_duration: i64,
    channel: u32,
    event_type: u8,
    shape: u8,
    cc_data: u8,
    flags: u8,
    start_value: i16,
    end_value: i16,
    reset_value: i16,
) {
    if duration <= 0 {
        return;
    }
    let mut t = 0i64;
    while t < duration {
        let phase = t as f64 / duration as f64;
        let value = curve_shape(shape, phase, start_value as f64, end_value as f64);
        let tick = start_tick + t;
        match event_type {
            3 => events.push(Event {
                tick,
                channel,
                kind: EventKind::Bend {
                    value: value.round().clamp(-8192.0, 8192.0) as i16,
                },
                order: 1,
            }),
            4 => events.push(Event {
                tick,
                channel,
                kind: EventKind::Control {
                    cc: cc_data,
                    value: value.round().clamp(0.0, 127.0) as u8,
                },
                order: 1,
            }),
            _ => {}
        }
        t += 5;
    }
    if flags & 1 != 0 {
        let tick = start_tick + duration + reset_duration.max(0);
        match event_type {
            3 => events.push(Event {
                tick,
                channel,
                kind: EventKind::Bend {
                    value: reset_value.clamp(-8192, 8192),
                },
                order: 1,
            }),
            4 => events.push(Event {
                tick,
                channel,
                kind: EventKind::Control {
                    cc: cc_data,
                    value: reset_value.clamp(0, 127) as u8,
                },
                order: 1,
            }),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Music-value -> MIDI transposition (style notes)
// ---------------------------------------------------------------------------

const FALLBACK_SCALES: [u32; 12] = [
    0xab5ab5, 0x6ad6ad, 0x5ab5ab, 0xad5ad5, 0x6b56b5, 0x5ad5ad, 0x56b56b, 0xd5ad5a, 0xb56b56,
    0xd6ad6a, 0xb5ab5a, 0xad6ad6,
];

fn bit_count(mut v: u32) -> u32 {
    let mut n = 0;
    while v != 0 {
        n += v & 1;
        v >>= 1;
    }
    n
}

fn fixup_scale(scale_in: u32, scale_root: u8) -> u32 {
    let mut scale = (scale_in & 0x0FFF) | ((scale_in & 0x0FFF) << 12);
    scale >>= 12 - ((scale_root as u32) & 12);
    scale = (scale & 0x0FFF) | ((scale & 0x0FFF) << 12);
    if bit_count(scale & 0xFFF) <= 4 {
        let mut best = FALLBACK_SCALES[0];
        let mut best_score = 0;
        for &cand in &FALLBACK_SCALES {
            let score = bit_count((cand & scale) & 0xFFF);
            if score > best_score {
                best = cand;
                best_score = score;
            }
        }
        scale = best;
    }
    if scale & 0xFF00_0000 == 0 {
        scale |= (scale & 0xFFF000) << 12;
    }
    scale
}

/// Converts a style-note music value to a MIDI note under `subchord`.
/// Returns -1 when the value cannot be realized (mirrors the reference
/// algorithm's failure cases). Play-mode bits: 1 key root, 2 chord root,
/// 4 scale intervals, 8 chord intervals; 0 (FIXED) is handled by the
/// caller and never reaches here.
fn music_value_to_midi(chord: &SubChord, mode: u8, value_in: u16) -> i32 {
    let mut value = value_in as i32;
    let mut offset: i32 = 0;
    while value >= 0xE000 {
        value += 0x1000;
        offset -= 12;
    }
    value &= 0xFFFF;
    // Trim scale index so +7 cannot overflow into the chord field.
    let music_tmp = (value & 0x00F0) + 0x0070;
    if music_tmp & 0x0F00 != 0 {
        value = (value & !0x00F0) | (music_tmp & 0x00F0);
        offset -= 12;
    }
    if mode & 1 != 0 {
        return -1; // KEY_ROOT: no key context in an offline render.
    }
    let root: i32 = if mode & 2 != 0 {
        chord.chord_root as i32
    } else {
        0
    };
    if mode & (4 | 8) == 0 {
        return -1;
    }
    let mut scale_pattern = if chord.scale_pattern != 0 {
        chord.scale_pattern
    } else {
        0xab5ab5
    };
    scale_pattern = fixup_scale(scale_pattern, chord.scale_root);
    let mut chord_pattern = chord.chord_pattern;
    if chord_pattern == 0 {
        chord_pattern = 1;
    }
    let chord_position = (value >> 8) & 0xF;
    let scale_position = (value >> 4) & 0x7;
    let mut accidentals = value & 0xF;
    if accidentals > 8 {
        accidentals -= 16;
    }
    let root_octave = root % 12;
    let chord_bits = bit_count(chord_pattern) as i32;

    let mut note_value: i32 = 0;
    let note_offset: i32;
    let mut note_pattern: u32;
    let mut note_position: i32;

    if mode & 8 != 0 && scale_position == 0 && chord_position < chord_bits {
        note_offset = root + accidentals;
        note_pattern = chord_pattern;
        note_position = chord_position;
        note_value = 0;
    } else if mode & 8 != 0 && chord_position < chord_bits {
        note_pattern = chord_pattern;
        note_position = chord_position;
        if note_pattern != 0 {
            while note_pattern & 1 == 0 {
                note_pattern >>= 1;
                note_value += 1;
            }
        }
        if note_position > 0 {
            loop {
                note_pattern >>= 1;
                note_value += 1;
                if note_pattern & 1 != 0 {
                    note_position -= 1;
                }
                if note_pattern == 0 {
                    note_value += note_position;
                    break;
                }
                if note_position <= 0 {
                    break;
                }
            }
        }
        note_value += root_octave;
        note_offset = accidentals + root - root_octave;
        note_pattern = scale_pattern >> (note_value % 12);
        note_position = scale_position;
    } else if mode & 4 != 0 {
        note_value = root_octave;
        note_offset = accidentals + root - root_octave;
        note_pattern = scale_pattern >> root_octave;
        note_position = chord_position * 2 + scale_position;
    } else {
        return -1;
    }

    note_position += 1;
    while note_position > 0 {
        note_value += 1;
        if note_pattern & 1 != 0 {
            note_position -= 1;
        }
        note_pattern >>= 1;
        if note_pattern == 0 {
            note_value += note_position;
            break;
        }
    }
    note_value -= 1;
    note_value += note_offset + offset;
    let octave = (value >> 12) & 0xF;
    if mode & 2 != 0 {
        octave * 12 + note_value - 12
    } else {
        octave * 12 + note_value
    }
}

const DEFAULT_SUBCHORD: SubChord = SubChord {
    chord_pattern: 0,
    scale_pattern: 0,
    inversion_points: 0,
    levels: 0,
    chord_root: 0,
    scale_root: 0,
};

// ---------------------------------------------------------------------------
// Instrument assignment
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
struct InstrumentSpec {
    bank: u32,
    patch: u32,
    /// Semitone transpose from the band instrument.
    transpose: i16,
    /// -1.0..=1.0 pan offset from the band instrument (0.0 = none).
    pan: f32,
    /// 0.0..=1.0 volume from the band instrument (1.0 = none/unspecified).
    volume: f32,
    pitch_bend_range: i16,
}

impl InstrumentSpec {
    fn from_band(inst: &BandInstrument) -> Self {
        let has_volume = inst.flags & 0x0040 != 0;
        let has_pan = inst.flags & 0x0020 != 0;
        Self {
            bank: inst.bank() as u32,
            patch: inst.program() as u32,
            transpose: if inst.flags & 0x0080 != 0 {
                inst.transpose
            } else {
                0
            },
            pan: if has_pan {
                (inst.pan as f32 - 64.0) / 64.0
            } else {
                0.0
            },
            volume: if has_volume {
                inst.volume as f32 / 127.0
            } else {
                1.0
            },
            pitch_bend_range: if inst.flags & 0x2000 != 0 && inst.pitch_bend_range != 0 {
                inst.pitch_bend_range
            } else {
                200
            },
        }
    }

    fn is_drums(&self) -> bool {
        self.bank >= 128
    }
}

// ---------------------------------------------------------------------------
// Style expansion (conductor)
// ---------------------------------------------------------------------------

struct Conductor {
    events: Vec<Event>,
    /// `(tick, InstrumentSpec)` assignments per channel, in time order.
    assignments: Vec<(i64, u32, InstrumentSpec)>,
    rng: Rng,
}

impl Conductor {
    fn expand_pattern(
        &mut self,
        pattern: &StylePattern,
        style: &StyleFile,
        pattern_time: i64,
        seq: i64,
        chord: &ChordItem,
        lockmap: &mut HashMap<u8, i64>,
    ) {
        for pref in &pattern.parts {
            let Some(part) = style.find_part(&pref.part_id) else {
                continue;
            };
            // Variation selection (documented modes; random-start and
            // no-repeat simplified as in the reference implementation).
            let picked =
                if pref.variation_lock_id == 0 || !lockmap.contains_key(&pref.variation_lock_id) {
                    let v = match pref.random_variation {
                        1 | 3 | 4 => self.rng.next_u64() as i64,
                        _ => seq,
                    };
                    lockmap.insert(pref.variation_lock_id, v);
                    v
                } else {
                    lockmap[&pref.variation_lock_id]
                };
            let valid = part.valid_variation_count().max(1) as i64;
            let variation_bit: u32 = 1u32.wrapping_shl(((picked % valid) as u32) & 31);
            // Sub-chord by level bit, else first, else default.
            let subchord: SubChord = chord
                .subchords
                .iter()
                .find(|s| s.levels & (1u32 << pref.subchord_level) != 0)
                .copied()
                .or_else(|| chord.subchords.first().copied())
                .unwrap_or(DEFAULT_SUBCHORD);
            let channel = pref.channel();
            for note in &part.notes {
                if note.variation != 0 && note.variation & variation_bit == 0 {
                    continue;
                }
                let flags = if note.play_mode_flags == 16 {
                    part.play_mode_flags
                } else {
                    note.play_mode_flags
                };
                let midi: i32 = if flags == 0 {
                    note.music_value as i32
                } else {
                    music_value_to_midi(&subchord, flags, note.music_value)
                };
                if !(0..=127).contains(&midi) {
                    continue;
                }
                let mut start = pattern_time
                    + part
                        .time_signature
                        .grid_to_time(note.grid_start, note.time_offset);
                start += self.rng.jitter(note.time_range);
                let mut duration = note.duration as i64 + self.rng.jitter(note.duration_range);
                if duration <= 0 {
                    duration = 1;
                }
                let mut velocity =
                    note.velocity as i64 + self.rng.jitter(note.velocity_range as u32);
                velocity = velocity.clamp(1, 127);
                self.events
                    .push(Event::note_on(start, channel, midi as u8, velocity as u8));
                self.events
                    .push(Event::note_off(start + duration, channel, midi as u8));
            }
            for curve in &part.curves {
                if curve.variation != 0 && curve.variation & variation_bit == 0 {
                    continue;
                }
                let start = pattern_time
                    + part
                        .time_signature
                        .grid_to_time(curve.grid_start, curve.time_offset);
                expand_curve(
                    &mut self.events,
                    start,
                    curve.duration as i64,
                    curve.reset_duration as i64,
                    channel,
                    curve.event_type,
                    curve.shape,
                    curve.cc_data,
                    curve.flags,
                    curve.start_value,
                    curve.end_value,
                    curve.reset_value,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Synth voices
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Envelope {
    attack: f64,
    decay: f64,
    sustain: f32,
    release: f64,
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            attack: 0.002,
            decay: 0.0,
            sustain: 1.0,
            release: 0.05,
        }
    }
}

impl Envelope {
    fn level_at(&self, t: f64) -> f32 {
        if t < self.attack {
            if self.attack <= 0.0 {
                1.0
            } else {
                (t / self.attack) as f32
            }
        } else if self.decay > 0.0 && t < self.attack + self.decay {
            let phase = ((t - self.attack) / self.decay).clamp(0.0, 1.0) as f32;
            1.0 + (self.sustain - 1.0) * phase
        } else {
            self.sustain
        }
    }
}

fn time_cents_to_secs(scale: i32) -> Option<f64> {
    if scale == i32::MIN {
        return None;
    }
    let tc = scale as f64 / 65536.0;
    Some(2f64.powf(tc / 1200.0).clamp(0.0, 60.0))
}

fn gain_to_linear_db(scale: i32) -> f32 {
    // 1 unit = 1/655360 dB; positive scale = attenuation.
    let db = (scale as f64 / 655_360.0).clamp(-24.0, 96.0);
    10f32.powf((-db / 20.0) as f32)
}

enum VoiceSource<'a> {
    Sample {
        samples: &'a [f32],
        sample_rate: f64,
        /// Source frames per output frame at unity pitch bend.
        base_ratio: f64,
        loop_start: Option<usize>,
        loop_len: usize,
        /// DLS loop type: 0 forward (loop until envelope dies), 1 release.
        loop_type: u32,
        pos: f64,
    },
    Osc {
        freq: f64,
        harmonics: Vec<f32>,
        phase: f64,
        kind: OscKind,
        noise_seed: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum OscKind {
    Tone,
    Square,
    Saw,
    Noise,
    Kick,
}

struct Voice<'a> {
    channel: u32,
    note: u8,
    start_sec: f64,
    off_sec: Option<f64>,
    env: Envelope,
    gain: f32,
    pan_l: f32,
    pan_r: f32,
    pitch_bend_range_cents: f64,
    source: VoiceSource<'a>,
    /// Set when a note-off arrived while sustain pedal was held.
    pedal_held: bool,
    dead: bool,
}

impl<'a> Voice<'a> {
    fn level(&self, now: f64) -> f32 {
        if let Some(off) = self.off_sec {
            if self.env.release <= 0.0 {
                return 0.0;
            }
            let at_off = self.env.level_at((off - self.start_sec).max(0.0));
            let phase = ((now - off) / self.env.release).clamp(0.0, 1.0) as f32;
            at_off * (1.0 - phase)
        } else {
            self.env.level_at((now - self.start_sec).max(0.0))
        }
    }

    fn finished(&self, now: f64) -> bool {
        if let Some(off) = self.off_sec {
            now >= off + self.env.release.max(0.0)
        } else {
            false
        }
    }
}

#[derive(Clone)]
struct ChannelState {
    program: u8,
    bank: u32,
    bend: i16,
    volume: u8,
    expression: u8,
    pan_cc: u8,
    sustain: bool,
    instrument: Option<InstrumentSpec>,
}

impl Default for ChannelState {
    fn default() -> Self {
        Self {
            program: 0,
            bank: 0,
            bend: 0,
            volume: 100,
            expression: 127,
            pan_cc: 64,
            sustain: false,
            instrument: None,
        }
    }
}

fn osc_harmonics(program: u8, drums: bool) -> (OscKind, Vec<f32>) {
    if drums {
        return (OscKind::Noise, vec![1.0]);
    }
    match program {
        0..=7 => (OscKind::Tone, vec![1.0, 0.5, 0.25, 0.12]), // piano-ish
        8..=15 => (OscKind::Tone, vec![1.0, 0.8, 0.5, 0.3]),  // pitched percussion / organ-ish
        16..=23 => (OscKind::Tone, vec![1.0, 0.6, 0.3, 0.15]), // organ
        24..=31 => (OscKind::Tone, vec![1.0, 0.4, 0.2]),      // guitar
        32..=39 => (OscKind::Tone, vec![1.0, 0.9, 0.4, 0.2]), // bass
        40..=47 => (OscKind::Tone, vec![1.0, 0.7, 0.35, 0.2, 0.1]), // strings
        48..=55 => (OscKind::Tone, vec![1.0, 0.6, 0.2]),      // ensemble
        56..=63 => (OscKind::Saw, vec![1.0, 0.5, 0.33, 0.25, 0.2]), // brass-ish saw
        64..=71 => (OscKind::Saw, vec![1.0, 0.5, 0.33, 0.25]), // reed
        72..=79 => (OscKind::Tone, vec![1.0, 0.5, 0.25, 0.12, 0.06]), // pipe
        80..=87 => (OscKind::Square, vec![1.0, 0.0, 0.33, 0.0, 0.2]), // synth lead
        88..=95 => (OscKind::Saw, vec![1.0, 0.6, 0.4, 0.3, 0.2, 0.15]), // synth pad
        96..=103 => (OscKind::Square, vec![1.0, 0.0, 0.3, 0.0, 0.14]), // synth effects
        104..=111 => (OscKind::Noise, vec![1.0]),             // ethnic (noise-ish fallback)
        _ => (OscKind::Tone, vec![1.0, 0.5, 0.25]),           // percussive/misc
    }
}

fn midi_freq(note: u8) -> f64 {
    440.0 * 2f64.powf((note as f64 - 69.0) / 12.0)
}

/// Expands and renders a segment to a stereo clip. See module docs for the
/// exact playback semantics and simplifications.
pub fn render_segment(
    segment: &SegmentFile,
    sources: &SegmentSources,
    options: &RenderOptions,
) -> Result<RenderedSegment, SoundError> {
    let seg_length = segment.effective_length() as i64;
    let play_start = segment.header.play_start as i64;
    if seg_length <= play_start {
        return Err(SoundError::InvalidDmusic(
            ".sgt: segment length does not exceed play start".into(),
        ));
    }
    let mut conductor = Conductor {
        events: Vec::new(),
        assignments: Vec::new(),
        rng: Rng(options.seed),
    };

    // -- Default tempo: first tempo item, else style tempo (filled in
    //    after style resolution below), else 120.
    let tempo_items = segment.tempo_items();
    let style_refs = segment.style_refs();
    let mut default_tempo = DEFAULT_TEMPO;
    if tempo_items.is_empty() {
        if let Some(first_ref) = style_refs.first() {
            if let Some(style) = sources.resolve_style(&first_ref.reference) {
                if style.tempo > 0.0 {
                    default_tempo = style.tempo;
                }
            }
        }
    }
    // Include style tempos as tempo items only when the segment has none
    // of its own (a style's styh tempo is the performance tempo while it
    // is active; segment tempo tracks override it).
    let mut effective_tempos = tempo_items.clone();
    if effective_tempos.is_empty() {
        for r in &style_refs {
            if let Some(style) = sources.resolve_style(&r.reference) {
                if style.tempo > 0.0 {
                    effective_tempos.push(TempoItem {
                        time: r.time,
                        tempo: style.tempo,
                    });
                }
            }
        }
    }
    let tempo_map = TempoMap::new(&effective_tempos, default_tempo);

    // -- Sequence events -------------------------------------------------
    let mut seq_items = segment.seq_items();
    seq_items.sort_by_key(|i| i.time);
    for item in &seq_items {
        let tick = item.time as i64;
        if tick < play_start || tick >= seg_length {
            continue;
        }
        let note = (item.byte1 as i32 + item.offset as i32).clamp(0, 127) as u8;
        match item.status & 0xF0 {
            0x90 if item.byte2 > 0 => {
                conductor
                    .events
                    .push(Event::note_on(tick, item.pchannel, note, item.byte2));
                let off = if item.duration > 0 {
                    tick + item.duration as i64
                } else {
                    seg_length
                };
                conductor
                    .events
                    .push(Event::note_off(off.min(seg_length), item.pchannel, note));
            }
            0x80 | 0x90 => conductor
                .events
                .push(Event::note_off(tick, item.pchannel, note)),
            0xC0 => conductor.events.push(Event {
                tick,
                channel: item.pchannel,
                kind: EventKind::Program {
                    program: item.byte1,
                },
                order: 1,
            }),
            0xB0 => conductor.events.push(Event {
                tick,
                channel: item.pchannel,
                kind: EventKind::Control {
                    cc: item.byte1,
                    value: item.byte2,
                },
                order: 1,
            }),
            0xE0 => conductor.events.push(Event {
                tick,
                channel: item.pchannel,
                kind: EventKind::Bend {
                    value: (((item.byte2 as i16) << 7) | item.byte1 as i16) - 8192,
                },
                order: 1,
            }),
            0xD0 => conductor.events.push(Event {
                tick,
                channel: item.pchannel,
                kind: EventKind::Control {
                    cc: 0xD0,
                    value: item.byte1,
                },
                order: 1,
            }),
            _ => {}
        }
    }
    for curve in segment.curve_items() {
        if curve.start < play_start as i32 {
            continue;
        }
        expand_curve(
            &mut conductor.events,
            curve.start as i64,
            curve.duration as i64,
            curve.reset_duration as i64,
            curve.pchannel,
            curve.event_type,
            curve.shape,
            curve.cc_data,
            curve.flags,
            curve.start_value,
            curve.end_value,
            curve.reset_value,
        );
    }

    // -- Style-track expansion ------------------------------------------
    let commands = segment.command_items();
    let chords = segment.chord_items();
    let band_items = segment.band_items();
    for item in &band_items {
        for inst in &item.band.instruments {
            conductor.assignments.push((
                item.time as i64,
                inst.pchannel,
                InstrumentSpec::from_band(inst),
            ));
        }
    }
    // Style bands become defaults at each style-ref time.
    for r in &style_refs {
        if let Some(style) = sources.resolve_style(&r.reference) {
            for band in &style.bands {
                for inst in &band.instruments {
                    conductor.assignments.push((
                        r.time as i64,
                        inst.pchannel,
                        InstrumentSpec::from_band(inst),
                    ));
                }
            }
        }
    }

    expand_styles(
        &mut conductor,
        segment,
        sources,
        &style_refs,
        &commands,
        &chords,
        play_start,
        seg_length,
    );

    conductor.assignments.sort_by_key(|a| a.0);
    let mut events = std::mem::take(&mut conductor.events);
    // Keep note-offs landing exactly on seg_length (release tail), drop
    // note-ons there (the expansion already filters those out).
    events.retain(|e| e.tick >= play_start && e.tick <= seg_length);
    events.sort_by_key(|e| (e.tick, e.order));

    // -- Synth ------------------------------------------------------------
    let sr = options.sample_rate.max(8000) as f64;
    let total_sec = (tempo_map.seconds_at(seg_length) - tempo_map.seconds_at(play_start)
        + RELEASE_TAIL_SEC)
        .min(options.max_duration_sec)
        .max(0.05);
    let total_frames = (total_sec * sr).ceil() as usize;
    let mut buffer = vec![0.0f32; total_frames * 2];

    let mut voices: Vec<Voice> = Vec::new();
    let mut channels: HashMap<u32, ChannelState> = HashMap::new();
    let mut assign_idx = 0usize;
    let mut frame_cursor = 0usize;
    let mut voice_counter: u64 = 0;

    let mut ev_idx = 0usize;
    while ev_idx < events.len() {
        let tick = events[ev_idx].tick;
        let t_sec = (tempo_map.seconds_at(tick) - tempo_map.seconds_at(play_start)).max(0.0);
        let target_frame = ((t_sec * sr).round() as usize).min(total_frames);
        if target_frame > frame_cursor {
            render_voices_into(
                &mut voices,
                &channels,
                frame_cursor,
                target_frame,
                sr,
                &mut buffer,
            );
            frame_cursor = target_frame;
        }
        while assign_idx < conductor.assignments.len()
            && conductor.assignments[assign_idx].0 <= tick
        {
            let (_, ach, spec) = &conductor.assignments[assign_idx];
            channels.entry(*ach).or_default().instrument = Some(spec.clone());
            assign_idx += 1;
        }
        // Apply every event at this tick before rendering further.
        while ev_idx < events.len() && events[ev_idx].tick == tick {
            let ev = events[ev_idx];
            let ch = channels.entry(ev.channel).or_default();
            match ev.kind {
                EventKind::NoteOn { note, velocity } => {
                    spawn_voices(
                        &mut voices,
                        ch,
                        ev.channel,
                        note,
                        velocity,
                        t_sec,
                        sources,
                        options.max_voices,
                        &mut voice_counter,
                    );
                }
                EventKind::NoteOff { note } => {
                    for v in voices.iter_mut().filter(|v| {
                        v.channel == ev.channel && v.note == note && v.off_sec.is_none()
                    }) {
                        if ch.sustain {
                            v.pedal_held = true;
                        } else {
                            v.off_sec = Some(t_sec);
                        }
                    }
                }
                EventKind::Program { program } => {
                    ch.program = program;
                    if ev.channel == 9 {
                        ch.instrument = Some(InstrumentSpec {
                            bank: 128,
                            patch: program as u32,
                            transpose: 0,
                            pan: 0.0,
                            volume: 1.0,
                            pitch_bend_range: 200,
                        });
                    } else if ch.instrument.is_none() {
                        ch.instrument = Some(InstrumentSpec {
                            bank: ch.bank,
                            patch: program as u32,
                            transpose: 0,
                            pan: 0.0,
                            volume: 1.0,
                            pitch_bend_range: 200,
                        });
                    } else if let Some(spec) = &mut ch.instrument {
                        // Program change on a band-assigned channel only
                        // retunes the patch when no band ever assigned it;
                        // band assignments carry their own patches. Keep the
                        // band patch (documented in module docs).
                        let _ = spec;
                    }
                }
                EventKind::Control { cc, value } => match cc {
                    0 | 32 => ch.bank = value as u32,
                    7 => ch.volume = value,
                    10 => ch.pan_cc = value,
                    11 => ch.expression = value,
                    64 => {
                        ch.sustain = value >= 64;
                        if !ch.sustain {
                            for v in voices
                                .iter_mut()
                                .filter(|v| v.channel == ev.channel && v.pedal_held)
                            {
                                v.off_sec = Some(t_sec);
                                v.pedal_held = false;
                            }
                        }
                    }
                    _ => {}
                },
                EventKind::Bend { value } => {
                    ch.bend = value;
                }
            }
            ev_idx += 1;
        }
        voices.retain(|v| !v.finished(t_sec) && !v.dead);
    }
    if frame_cursor < total_frames {
        render_voices_into(
            &mut voices,
            &channels,
            frame_cursor,
            total_frames,
            sr,
            &mut buffer,
        );
    }

    // Peak-normalize to the renderer's headroom (mixer soft-limits too).
    let peak = buffer.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 0.98 {
        let scale = 0.98 / peak;
        for s in &mut buffer {
            *s *= scale;
        }
    }

    let loop_start_frame = resolve_loop_frame(
        segment,
        seg_length,
        play_start,
        &tempo_map,
        sr,
        true,
        total_frames,
    );
    let loop_end_frame = resolve_loop_frame(
        segment,
        seg_length,
        play_start,
        &tempo_map,
        sr,
        false,
        total_frames,
    );

    Ok(RenderedSegment {
        clip: AudioClip {
            channels: 2,
            sample_rate: options.sample_rate,
            samples: buffer,
        },
        loop_start_frame,
        loop_end_frame,
        length_ticks: seg_length as i32,
        play_start_ticks: play_start as i32,
    })
}

fn resolve_loop_frame(
    segment: &SegmentFile,
    seg_length: i64,
    play_start: i64,
    tempo_map: &TempoMap,
    sr: f64,
    is_start: bool,
    total_frames: usize,
) -> Option<usize> {
    let loop_end = if segment.header.loop_end == 0 {
        seg_length
    } else {
        segment.header.loop_end as i64
    };
    let loop_start = segment.header.loop_start as i64;
    if loop_end <= loop_start || (loop_start == 0 && segment.header.loop_end == 0) {
        return None;
    }
    let tick = if is_start { loop_start } else { loop_end };
    if tick < play_start {
        return None;
    }
    let sec = tempo_map.seconds_at(tick) - tempo_map.seconds_at(play_start);
    let frame = (sec * sr).round() as usize;
    if frame == 0 && !is_start {
        return None;
    }
    Some(frame.min(total_frames))
}

#[allow(clippy::too_many_arguments)]
fn expand_styles(
    conductor: &mut Conductor,
    segment: &SegmentFile,
    sources: &SegmentSources,
    style_refs: &[crate::dmusic::StyleRefItem],
    commands: &[CommandItem],
    chords: &[ChordItem],
    play_start: i64,
    seg_length: i64,
) {
    // Fast path: nothing style-driven to expand.
    if style_refs.is_empty() {
        return;
    }
    let segment_timesig = segment.time_sig();
    let mut style: Option<&StyleFile> = None;
    let mut groove_level: u8 = 1;
    let mut groove_range: u8 = 0;
    let mut embellishment: u16 = 0;
    let mut repeat_mode: u8 = 0;
    let mut last_pattern_idx: Option<usize> = None;
    let mut pattern_seq: i64 = 0;
    let mut next_pattern_time: i64 = play_start;
    let mut cmd_idx = 0usize;
    let mut style_idx = 0usize;
    let mut active_timesig = segment_timesig
        .map(|t| TimeSignature {
            beats_per_measure: t.beats_per_measure,
            beat: t.beat,
            grids_per_beat: t.grids_per_beat,
        })
        .unwrap_or_default();

    // Control boundaries: command times and style-ref times.
    let mut boundaries: Vec<i64> = Vec::new();
    boundaries.extend(commands.iter().map(|c| c.time as i64));
    boundaries.extend(style_refs.iter().map(|s| s.time as i64));
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries.push(seg_length);

    let mut boundary_idx = 0usize;
    while next_pattern_time < seg_length {
        // Apply any style changes at or before the cursor.
        while style_idx < style_refs.len()
            && (style_refs[style_idx].time as i64) <= next_pattern_time
        {
            let r = &style_refs[style_idx];
            if let Some(resolved) = sources.resolve_style(&r.reference) {
                style = Some(resolved);
                if segment_timesig.is_none() {
                    active_timesig = resolved.time_signature;
                }
                next_pattern_time = next_pattern_time.max(r.time as i64);
            }
            style_idx += 1;
        }
        // Apply commands at or before the cursor (groove state only;
        // pattern (re)selection happens at the next pattern boundary).
        let mut command_fired = false;
        while cmd_idx < commands.len() && (commands[cmd_idx].time as i64) <= next_pattern_time {
            let c = &commands[cmd_idx];
            match c.command {
                0 => {
                    groove_level = c.groove_level;
                    groove_range = c.groove_range;
                    embellishment = 0;
                }
                1 => embellishment = 1,
                2 => embellishment = 4,
                3 => embellishment = 2,
                4 => embellishment = 8,
                5 => embellishment = 8,
                _ => {}
            }
            repeat_mode = c.repeat_mode;
            command_fired = true;
            cmd_idx += 1;
        }
        let _ = command_fired;

        let Some(style) = style else {
            // No active style: jump to the next boundary.
            next_pattern_time = next_boundary(
                &boundaries,
                &mut boundary_idx,
                next_pattern_time,
                seg_length,
            );
            if style.is_none() && style_idx >= style_refs.len() {
                break;
            }
            continue;
        };

        // Groove randomization per pattern selection.
        let groove = if groove_range > 0 {
            let jitter =
                conductor.rng.below(groove_range as u64 + 1) as i64 - (groove_range / 2) as i64;
            (groove_level as i64 + jitter).clamp(0, 100) as u8
        } else {
            groove_level
        };
        let mut candidates: Vec<usize> = style
            .patterns
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                groove >= p.groove_bottom
                    && groove <= p.groove_top
                    && p.length_measures > 0
                    && (if embellishment == 0 {
                        p.embellishment == 0
                    } else {
                        p.embellishment & embellishment != 0
                    })
            })
            .map(|(i, _)| i)
            .collect();
        if candidates.is_empty() && embellishment != 0 {
            candidates = style
                .patterns
                .iter()
                .enumerate()
                .filter(|(_, p)| {
                    groove >= p.groove_bottom
                        && groove <= p.groove_top
                        && p.embellishment == 0
                        && p.length_measures > 0
                })
                .map(|(i, _)| i)
                .collect();
        }
        if candidates.is_empty() {
            // Silence for one measure, then retry.
            next_pattern_time += active_timesig.measure_ticks();
            continue;
        }
        let chosen_global_idx = match repeat_mode {
            1 => last_pattern_idx
                .filter(|i| candidates.contains(i))
                .unwrap_or(candidates[0]),
            2 => candidates[(pattern_seq as usize) % candidates.len()],
            4 => {
                if candidates.len() == 1 {
                    candidates[0]
                } else {
                    loop {
                        let i = candidates[conductor.rng.below(candidates.len() as u64) as usize];
                        if Some(i) != last_pattern_idx {
                            break i;
                        }
                    }
                }
            }
            _ => candidates[conductor.rng.below(candidates.len() as u64) as usize],
        };
        last_pattern_idx = Some(chosen_global_idx);
        let pattern: &StylePattern = &style.patterns[chosen_global_idx];
        // Active chord at pattern start (last chord <= start).
        let chord: ChordItem = chords
            .iter()
            .rev()
            .find(|c| (c.time as i64) <= next_pattern_time)
            .cloned()
            .unwrap_or_else(|| ChordItem {
                name: String::new(),
                time: next_pattern_time as i32,
                measure: 0,
                beat: 0,
                silent: false,
                subchords: vec![DEFAULT_SUBCHORD],
            });
        let mut lockmap: HashMap<u8, i64> = HashMap::new();
        conductor.expand_pattern(
            pattern,
            style,
            next_pattern_time,
            pattern_seq,
            &chord,
            &mut lockmap,
        );
        pattern_seq += 1;
        let pat_timesig = if pattern.time_signature.beats_per_measure == 0 {
            active_timesig
        } else {
            pattern.time_signature
        };
        let advance = (pat_timesig.measure_ticks() * pattern.length_measures as i64).max(1);
        next_pattern_time += advance;
    }
}

fn next_boundary(boundaries: &[i64], idx: &mut usize, cursor: i64, fallback: i64) -> i64 {
    while *idx < boundaries.len() && boundaries[*idx] <= cursor {
        *idx += 1;
    }
    boundaries.get(*idx).copied().unwrap_or(fallback)
}

// ---------------------------------------------------------------------------
// Voice spawning / rendering
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn spawn_voices<'s>(
    voices: &mut Vec<Voice<'s>>,
    chan: &ChannelState,
    channel: u32,
    note: u8,
    velocity: u8,
    t_sec: f64,
    sources: &SegmentSources<'s>,
    max_voices: usize,
    voice_counter: &mut u64,
) {
    // Steal the oldest voice when at the cap.
    if voices.len() >= max_voices {
        if let Some(oldest) = voices
            .iter()
            .enumerate()
            .min_by(|a, b| {
                a.1.start_sec
                    .partial_cmp(&b.1.start_sec)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i)
        {
            voices.remove(oldest);
        }
    }
    let spec = chan.instrument.clone().unwrap_or(InstrumentSpec {
        bank: if channel == 9 { 128 } else { chan.bank },
        patch: chan.program as u32,
        transpose: 0,
        pan: 0.0,
        volume: 1.0,
        pitch_bend_range: 200,
    });
    let drums = spec.is_drums() || channel == 9;
    let eff_note = (note as i32 + spec.transpose as i32).clamp(0, 127) as u8;
    let vel_gain = ((velocity as f32 / 127.0).powf(1.5))
        * (chan.volume as f32 / 127.0)
        * (chan.expression as f32 / 127.0);
    let pan = (spec.pan + (chan.pan_cc as f32 - 64.0) / 64.0).clamp(-1.0, 1.0);
    let pan_l = ((1.0 - pan) * 0.5).sqrt();
    let pan_r = ((1.0 + pan) * 0.5).sqrt();
    let bend_range_cents = spec.pitch_bend_range as f64;

    let mut spawned = false;
    if let Some((dls, inst)) = sources.find_instrument(spec.bank, spec.patch) {
        // Merge instrument articulations (constants only).
        let mut regions_matched = 0usize;
        for region in &inst.regions {
            if eff_note < region.key_low as u8 || eff_note > region.key_high as u8 {
                continue;
            }
            if velocity < region.velocity_low as u8 || velocity > region.velocity_high as u8 {
                continue;
            }
            let Some(wave) = dls.wave_by_table_index(region.wave_table_index) else {
                continue;
            };
            if wave.samples.is_empty() || wave.sample_rate == 0 {
                continue;
            }
            let wsmp = region.sample.as_ref().unwrap_or(&wave.sample);
            let connections: Vec<crate::dmusic::ArticulationConnection> =
                merged_connections(&inst.connections, &region.connections);
            let env = envelope_from_connections(&connections);
            let mut gain = vel_gain * spec.volume * gain_to_linear_db(wsmp.attenuation);
            for conn in &connections {
                if conn.source == 0
                    && conn.control == 0
                    && conn.destination == 0x0001
                    && conn.scale != i32::MIN
                {
                    gain *= gain_to_linear_db(conn.scale);
                }
            }
            let pitch_cents = wsmp.fine_tune_cents as f64
                + connections
                    .iter()
                    .filter(|c| {
                        c.source == 0
                            && c.control == 0
                            && c.destination == 0x0003
                            && c.scale != i32::MIN
                    })
                    .map(|c| c.scale as f64 / 65536.0)
                    .sum::<f64>();
            let semitones = (eff_note as i32 - wsmp.unity_note as i32) as f64 + pitch_cents / 100.0;
            let base_ratio = 2f64.powf(semitones / 12.0);
            let (loop_start, loop_len, loop_type) = if let Some(first) = wsmp.loops.first() {
                if first.length > 0 {
                    (
                        Some(first.start as usize),
                        first.length as usize,
                        first.loop_type,
                    )
                } else {
                    (None, 0, 0)
                }
            } else {
                (None, 0, 0)
            };
            voices.push(Voice {
                channel,
                note,
                start_sec: t_sec,
                off_sec: None,
                env,
                gain,
                pan_l,
                pan_r,
                pitch_bend_range_cents: bend_range_cents,
                source: VoiceSource::Sample {
                    samples: &wave.samples,
                    sample_rate: wave.sample_rate as f64,
                    base_ratio,
                    loop_start,
                    loop_len,
                    loop_type,
                    pos: 0.0,
                },
                pedal_held: false,
                dead: false,
            });
            spawned = true;
            regions_matched += 1;
            if regions_matched >= 4 {
                break;
            }
        }
    }
    if spawned {
        *voice_counter += 1;
        return;
    }
    // Fallback oscillator voice.
    let (kind, harmonics) = osc_harmonics(spec.patch as u8, drums);
    let kind = if drums {
        match note {
            35..=37 => OscKind::Kick,
            _ => OscKind::Noise,
        }
    } else {
        kind
    };
    let env = if drums {
        Envelope {
            attack: 0.001,
            decay: 0.12,
            sustain: 0.0,
            release: 0.03,
        }
    } else {
        Envelope {
            attack: 0.005,
            decay: 0.3,
            sustain: 0.85,
            release: 0.08,
        }
    };
    voices.push(Voice {
        channel,
        note,
        start_sec: t_sec,
        off_sec: None,
        env,
        gain: vel_gain * spec.volume * 0.6,
        pan_l,
        pan_r,
        pitch_bend_range_cents: bend_range_cents,
        source: VoiceSource::Osc {
            freq: midi_freq(eff_note),
            harmonics,
            phase: 0.0,
            kind,
            noise_seed: 0x2545_F491_4F6C_DD1D
                ^ ((*voice_counter).wrapping_mul(0x9E37_79B9) ^ (note as u64) << 8),
        },
        pedal_held: false,
        dead: false,
    });
    *voice_counter += 1;
}

fn merged_connections(
    instrument: &[crate::dmusic::ArticulationConnection],
    region: &[crate::dmusic::ArticulationConnection],
) -> Vec<crate::dmusic::ArticulationConnection> {
    let mut out: Vec<_> = instrument.to_vec();
    for rc in region {
        if let Some(existing) = out.iter_mut().find(|c| {
            c.source == rc.source && c.control == rc.control && c.destination == rc.destination
        }) {
            *existing = *rc;
        } else {
            out.push(*rc);
        }
    }
    out
}

fn envelope_from_connections(conns: &[crate::dmusic::ArticulationConnection]) -> Envelope {
    let mut env = Envelope::default();
    for conn in conns {
        if conn.source != 0 || conn.control != 0 {
            continue;
        }
        match conn.destination {
            0x0206 => {
                if let Some(v) = time_cents_to_secs(conn.scale) {
                    env.attack = v;
                }
            }
            0x0207 => {
                if let Some(v) = time_cents_to_secs(conn.scale) {
                    env.decay = v * 100.0 / 96.0;
                }
            }
            0x0209 => {
                if let Some(v) = time_cents_to_secs(conn.scale) {
                    env.release = v * 100.0 / 96.0;
                }
            }
            0x020A if conn.scale != i32::MIN => {
                let level = (conn.scale as f64 / 65536.0).clamp(0.0, 1000.0);
                let db_down = 96.0 * (1.0 - level / 1000.0);
                env.sustain = 10f32.powf((-db_down / 20.0) as f32);
            }
            _ => {}
        }
    }
    env
}

fn render_voices_into(
    voices: &mut Vec<Voice>,
    channels: &HashMap<u32, ChannelState>,
    from_frame: usize,
    to_frame: usize,
    sr: f64,
    buffer: &mut [f32],
) {
    let count = to_frame - from_frame;
    if count == 0 {
        return;
    }
    for idx in 0..count {
        let frame = from_frame + idx;
        let now = frame as f64 / sr;
        for voice in voices.iter_mut() {
            if voice.now_before_start(now) {
                continue;
            }
            let bend = channels.get(&voice.channel).map(|c| c.bend).unwrap_or(0);
            let bend_factor =
                2f64.powf((bend as f64 / 8192.0) * voice.pitch_bend_range_cents / 1200.0);
            let level = voice.level(now);
            if level <= 0.0 && voice.off_sec.is_some() {
                voice.dead = true;
                continue;
            }
            let sample = voice.next_sample(bend_factor, sr, now);
            if voice.dead {
                continue;
            }
            let v = sample * level * voice.gain;
            buffer[frame * 2] += v * voice.pan_l;
            buffer[frame * 2 + 1] += v * voice.pan_r;
        }
    }
}

impl<'a> Voice<'a> {
    fn now_before_start(&self, now: f64) -> bool {
        now < self.start_sec
    }

    fn next_sample(&mut self, bend_factor: f64, sr: f64, now: f64) -> f32 {
        match &mut self.source {
            VoiceSource::Sample {
                samples,
                sample_rate,
                base_ratio,
                loop_start,
                loop_len,
                loop_type,
                pos,
            } => {
                let step = (*sample_rate / sr) * (*base_ratio) * bend_factor;
                if step <= 0.0 || *pos >= samples.len() as f64 {
                    self.dead = true;
                    return 0.0;
                }
                let i0 = *pos as usize;
                let frac = (*pos - i0 as f64) as f32;
                let s0 = samples.get(i0).copied().unwrap_or(0.0);
                let s1 = samples.get(i0 + 1).copied().unwrap_or(s0);
                let out = s0 + (s1 - s0) * frac;
                *pos += step;
                if let (Some(ls), llen) = (*loop_start, *loop_len) {
                    let loop_end = ls + llen;
                    // Forward loops (type 0) and any loop while held wrap;
                    // release loops (type 1) fall through to the end once
                    // released.
                    if *pos >= loop_end as f64
                        && (*loop_type == 0 || self.off_sec.is_none())
                        && llen > 0
                    {
                        *pos = ls as f64 + (*pos - loop_end as f64) % (llen as f64);
                    }
                }
                if *pos >= samples.len() as f64 {
                    self.dead = true;
                }
                let _ = now;
                out
            }
            VoiceSource::Osc {
                freq,
                harmonics,
                phase,
                kind,
                noise_seed,
            } => {
                *phase += 2.0 * std::f64::consts::PI * (*freq) * bend_factor / sr;
                let p = *phase % (2.0 * std::f64::consts::PI);
                match kind {
                    OscKind::Tone | OscKind::Saw => {
                        let mut s = 0.0f64;
                        for (hi, &amp) in harmonics.iter().enumerate() {
                            s += (amp as f64) * (p * (hi as f64 + 1.0)).sin();
                        }
                        if *kind == OscKind::Saw {
                            s = (p / std::f64::consts::PI - 1.0) * 0.6;
                        }
                        s as f32 * 0.5
                    }
                    OscKind::Square => {
                        let fundamental = p.sin();
                        let mut s = fundamental;
                        for (hi, &amp) in harmonics.iter().enumerate().skip(1) {
                            if amp != 0.0 {
                                s += (amp as f64) * (p * (hi as f64 + 1.0)).sin();
                            }
                        }
                        (s * 0.5) as f32
                    }
                    OscKind::Noise => {
                        // Deterministic xorshift noise.
                        let mut x =
                            *noise_seed ^ ((*phase * 1_000_000.0) as u64).wrapping_add(0x9E37_79B9);
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        *noise_seed = x;
                        ((x % 20000) as i32 - 10000) as f32 / 10000.0
                    }
                    OscKind::Kick => {
                        let t = (now - self.start_sec).max(0.0);
                        let f = 40.0 + 90.0 * (-t * 18.0).exp();
                        let ph = 2.0 * std::f64::consts::PI * f * t;
                        ph.sin() as f32
                    }
                }
            }
        }
    }
}
