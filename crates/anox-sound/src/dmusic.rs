//! Native Microsoft DirectMusic parsers: segment (`.sgt`), style (`.sty`),
//! band, and downloadable-sounds bank (`.dls`) files.
//!
//! Anachronox's original (2001) background music was authored with
//! DirectMusic Producer: APE scripts call `setmusicdir` / `loadmusicseg` /
//! `playmusicseg` / `stopmusicseg` with names like
//! `"SEG Bricks Jazzy 1.0.sgt"`, and the Anachronox Editing Documentation
//! describes the pairing as "`.SEG` file … along with a corresponding `.DLS`
//! file which contains all the samples needed in the `.SEG` file". The GOG
//! re-release replaced every such asset with pre-rendered MP3s under
//! `MUSIC/MP3/…`, so a modern retail install contains **no** `.sgt`, `.sty`,
//! `.dls`, `.mid`, `.xmi`, or `.mss` payloads anywhere (verified against the
//! full loose `anoxdata/` tree and all 10 `.dat` archives). There is therefore
//! no retail corpus to validate against; the layouts below are taken from
//! Microsoft's own `dmusicf.h` definitions (as shipped in the Windows SDK /
//! Wine headers), cross-checked against Wine's `dmime`/`dmusic` loaders
//! (`segment.c`, `seqtrack.c`, `tempotrack.c`, `midi.c`, `band.c`,
//! `instrument.c`) and the loader behavior documented in MSDN's DirectMusic
//! file-format reference. Offline synthesis lives in
//! [`super::dmusic_render`]; this module only decodes file structure.
//!
//! # Confirmed container layout (RIFF, little-endian, word-aligned chunks)
//!
//! ```text
//! RIFF 'DMSG'                                  segment form (.sgt)
//!   'segh'  DMUS_IO_SEGMENT_HEADER             DX7 24 B / DX8 40 B / DX9 56 B
//!   'guid'  16-byte object GUID                (optional)
//!   'vers'  DMUS_IO_VERSION {ms, ls}           (optional)
//!   LIST 'UNFO'  'UNAM'/'UART'/'UCMT'/…        UTF-16LE strings (optional)
//!   LIST 'trkl'                                track list
//!     RIFF 'DMTK' …                            one track form per track
//!       'trkh'  DMUS_IO_TRACK_HEADER           class GUID, position, group,
//!                                            data-chunk FOURCC + list type
//!       'trkx'  DMUS_IO_TRACK_EXTRAS_HEADER    (optional, DX8+)
//!       <track data chunk>                     dispatch on trkh ckid/fccType
//!   RIFF 'DMST'                                style form (.sty, standalone)
//!     'styh'  DMUS_IO_STYLE {timesig, tempo}
//!     LIST 'part' …  LIST 'pttn' …  RIFF 'DMBD' bands …
//! ```
//!
//! Array chunks (`evtl`, `curl`, `tetr`, `cmnd`, `note`, `crve`, …) start
//! with a `u32` element-size prefix followed by packed records of exactly
//! that size (Wine `stream_chunk_get_array`); DX7-era records may omit the
//! trailing DX8 fields, so every record reader below steps by the on-disk
//! element size and only reads fields that fit.
//!
//! Track payloads decoded here (`trkh.ckid` / `fccType`):
//! - `LIST 'seqt'` (`evtl` sequence items + `curl` curve items) — explicit
//!   MIDI-stream content. Status bytes carry no channel nibble (Wine
//!   `midi.c` strips it into `dwPChannel` when converting a standard MIDI
//!   file; Producer-authored tracks do the same); `0x90` items are notes
//!   with a `mtDuration`, everything else is a raw MIDI message.
//! - `tetr` tempo items `{mtTime, pad, dblTempo}` — `dblTempo` is quarter
//!   notes per minute at the performance-wide 768-ticks-per-quarter grid
//!   (`DMUS_PPQ`), matching Wine `performance.c`'s conversion
//!   `seconds = 60 * mt / (tempo * 768)` and its 120 BPM default.
//! - `cmnd` command items (groove level/range, embellishment commands).
//! - `LIST 'cord'` chord track (`crdh` + repeated `crdb` items carrying up
//!   to 4 sub-chords each) used to transpose style music values.
//! - `LIST 'sttr'` style track: timed references (`stmp` + `DMRF` ref list)
//!   to a `.sty` file (by GUID, name, or file name).
//! - `LIST 'segt'` segment-trigger track (motif/segment references) —
//!   parsed and retained; motif expansion is not rendered (see
//!   `super::dmusic_render` module docs).
//! - `MARK` marker track, `mute` mute items, `sysex` SysEx items, `tims`
//!   time-signature items, `wavt` wave track — parsed where they carry
//!   timed data, retained verbatim otherwise.
//! - `RIFF 'DMTK'` whose data is `RIFF 'DMBT'` (band track): timed `bdi{lh}`
//!   items each embedding a full `RIFF 'DMBD'` band (instrument list with
//!   patch/bank/pan/volume/transpose + optional `DMRF` downloadable-sound
//!   references). Bands also appear standalone inside style files.
//!
//! # DLS layout (`RIFF 'DLS '`), per MMA DLS 1 + 2
//!
//! ```text
//! 'dlid' GUID · 'vers' · 'colh' {instrument_count} · LIST 'INFO'
//! 'ptbl' pool table (wave index permutation)
//! LIST 'lins'  LIST 'ins '  'insh' {regions, bank, patch} · 'dlid'
//!                        LIST 'lrgn'/'lrgn2' regions: 'rgnh' key/velocity
//!                          ranges · 'wsmp' unity note/fine tune/gain/loops
//!                          · 'wlnk' wave-table link · 'lart'/'lar2'
//!                          articulations (connection blocks)
//! LIST 'wvpl'  LIST 'wave'  'fmt ' wave format · 'data' samples · 'wsmp'
//! ```
//!
//! Wave `fmt ` tag 1 is PCM (8/16-bit); tag 2 is Microsoft ADPCM, decoded
//! to mono `f32` frames at parse time (see `DlsWave::samples`).

use std::collections::HashMap;

use crate::SoundError;

// ---------------------------------------------------------------------------
// RIFF walker
// ---------------------------------------------------------------------------

/// One RIFF chunk view: `id`, optional form/list `type`, and payload range.
#[derive(Debug, Clone, Copy)]
pub struct RiffChunk<'a> {
    pub id: [u8; 4],
    /// Form/list type for `RIFF`/`LIST` chunks, else `None`.
    pub typ: Option<[u8; 4]>,
    /// Payload bytes (excluding the type FOURCC for RIFF/LIST).
    pub data: &'a [u8],
}

fn fourcc(s: &str) -> [u8; 4] {
    debug_assert_eq!(s.len(), 4);
    let mut out = [0u8; 4];
    out.copy_from_slice(s.as_bytes());
    out
}

/// Splits a chunk payload into its sub-chunks. Malformed tails (short
/// two-byte leftovers, overstated sizes) stop iteration instead of erroring,
/// mirroring the tolerant retail loaders.
pub fn riff_children<'a>(data: &'a [u8]) -> Vec<RiffChunk<'a>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let id = [data[pos], data[pos + 1], data[pos + 2], data[pos + 3]];
        let size = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(data.len());
        let body = &data[body_start..body_end];
        if (id == fourcc("RIFF") || id == fourcc("LIST")) && body.len() >= 4 {
            out.push(RiffChunk {
                id,
                typ: Some([body[0], body[1], body[2], body[3]]),
                data: &body[4..],
            });
        } else {
            out.push(RiffChunk {
                id,
                typ: None,
                data: body,
            });
        }
        // Chunks are word-aligned.
        pos = body_start.saturating_add(size + (size & 1));
        if pos <= body_start {
            break;
        }
    }
    out
}

impl<'a> RiffChunk<'a> {
    pub fn is(&self, id: &str, typ: Option<&str>) -> bool {
        self.id == fourcc(id) && self.typ == typ.map(fourcc)
    }

    pub fn children(&self) -> Vec<RiffChunk<'a>> {
        riff_children(self.data)
    }

    /// Finds the first child chunk with the given id (and type, if given).
    pub fn find(&self, id: &str, typ: Option<&str>) -> Option<RiffChunk<'a>> {
        self.children().into_iter().find(|c| c.is(id, typ))
    }
}

/// Parses the leading `RIFF <size> <form>` header and returns the form type
/// plus the bytes after the form FOURCC.
fn riff_root<'a>(bytes: &'a [u8], what: &str) -> Result<([u8; 4], &'a [u8]), SoundError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" {
        return Err(SoundError::InvalidDmusic(format!(
            "{what}: missing RIFF header"
        )));
    }
    let form = [bytes[8], bytes[9], bytes[10], bytes[11]];
    Ok((form, &bytes[12..]))
}

/// Sequential little-endian reader over a chunk payload; missing bytes read
/// as zero so short DX7-era records degrade gracefully.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn u8(&mut self) -> u8 {
        let v = self.data.get(self.pos).copied().unwrap_or(0);
        self.pos += 1;
        v
    }

    pub fn bytes(&mut self, n: usize) -> &'a [u8] {
        let end = (self.pos + n).min(self.data.len());
        let out = if self.pos < end {
            &self.data[self.pos..end]
        } else {
            &[]
        };
        self.pos += n;
        out
    }

    pub fn u16(&mut self) -> u16 {
        let b = self.bytes(2);
        let mut buf = [0u8; 2];
        buf[..b.len()].copy_from_slice(b);
        u16::from_le_bytes(buf)
    }

    pub fn i16(&mut self) -> i16 {
        self.u16() as i16
    }

    pub fn u32(&mut self) -> u32 {
        let b = self.bytes(4);
        let mut buf = [0u8; 4];
        buf[..b.len()].copy_from_slice(b);
        u32::from_le_bytes(buf)
    }

    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }

    pub fn i64(&mut self) -> i64 {
        let b = self.bytes(8);
        let mut buf = [0u8; 8];
        buf[..b.len()].copy_from_slice(b);
        i64::from_le_bytes(buf)
    }

    pub fn f64(&mut self) -> f64 {
        let b = self.bytes(8);
        let mut buf = [0u8; 8];
        buf[..b.len()].copy_from_slice(b);
        f64::from_le_bytes(buf)
    }

    pub fn seek(&mut self, pos: usize) {
        self.pos = pos;
    }
}

// ---------------------------------------------------------------------------
// Shared little structures: GUID, version, UNFO/INFO strings, references
// ---------------------------------------------------------------------------

/// 16-byte DirectMusic object GUID (raw bytes, compared bytewise).
pub type Guid = [u8; 16];

pub fn guid_string(g: &Guid) -> String {
    g.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join("")
}

/// Decodes a NUL-terminated UTF-16LE string (UNFO payloads). Trailing odd
/// byte / missing terminator tolerated.
pub fn decode_utf16z(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Decodes a NUL-terminated ASCII string (INFO payloads in DLS files).
pub fn decode_ascii_z(data: &[u8]) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    String::from_utf8_lossy(&data[..end]).into_owned()
}

/// `LIST 'UNFO'` string table (name/author/comments), keyed by FOURCC.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnfoInfo {
    pub name: Option<String>,
    pub author: Option<String>,
    pub copyright: Option<String>,
    pub subject: Option<String>,
    pub comment: Option<String>,
    /// Any other UNFO entries, preserved verbatim by FOURCC.
    pub other: HashMap<String, String>,
}

fn parse_unfo(list: &RiffChunk) -> UnfoInfo {
    let mut info = UnfoInfo::default();
    for child in list.children() {
        let key = String::from_utf8_lossy(&child.id).into_owned();
        let text = decode_utf16z(child.data);
        match key.as_str() {
            "UNAM" => info.name = Some(text),
            "UART" => info.author = Some(text),
            "UCOP" => info.copyright = Some(text),
            "USBJ" => info.subject = Some(text),
            "UCMT" => info.comment = Some(text),
            _ => {
                info.other.insert(key, text);
            }
        }
    }
    info
}

/// `LIST 'INFO'` string table used by DLS files (ASCII, NUL-terminated).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InfoTable {
    pub name: Option<String>,
    pub comment: Option<String>,
    pub copyright: Option<String>,
    pub engineer: Option<String>,
    pub subject: Option<String>,
    pub software: Option<String>,
    pub other: HashMap<String, String>,
}

fn parse_info(list: &RiffChunk) -> InfoTable {
    let mut info = InfoTable::default();
    for child in list.children() {
        let key = String::from_utf8_lossy(&child.id).into_owned();
        let text = decode_ascii_z(child.data);
        match key.as_str() {
            "INAM" => info.name = Some(text),
            "ICMT" => info.comment = Some(text),
            "ICOP" => info.copyright = Some(text),
            "IENG" => info.engineer = Some(text),
            "ISBJ" => info.subject = Some(text),
            "ISFT" => info.software = Some(text),
            _ => {
                info.other.insert(key, text);
            }
        }
    }
    info
}

/// `vers` chunk: two DWORDs (major/minor packed by the producer).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DmVersion {
    pub ms: u32,
    pub ls: u32,
}

fn parse_version(chunk: &RiffChunk) -> DmVersion {
    let mut r = Reader::new(chunk.data);
    DmVersion {
        ms: r.u32(),
        ls: r.u32(),
    }
}

fn read_guid(r: &mut Reader) -> Guid {
    let mut guid = [0u8; 16];
    let got = r.bytes(16);
    guid[..got.len()].copy_from_slice(got);
    guid
}

fn parse_guid_chunk(chunk: &RiffChunk) -> Guid {
    let mut guid = [0u8; 16];
    let n = chunk.data.len().min(16);
    guid[..n].copy_from_slice(&chunk.data[..n]);
    guid
}

/// `LIST 'DMRF'` downloadable-object reference: class GUID + valid-data
/// flags + optional embedded object GUID / name / file name (UTF-16LE).
/// `dwValidData` bits: 0x01 class, 0x02 guid, 0x04 name, 0x08 file name,
/// 0x10 date, 0x20 version.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DmReference {
    pub class_id: Guid,
    pub valid_data: u32,
    pub guid: Option<Guid>,
    pub name: Option<String>,
    pub file: Option<String>,
}

fn parse_reference(list: &RiffChunk) -> DmReference {
    let mut reference = DmReference::default();
    for child in list.children() {
        if child.is("refh", None) {
            let mut r = Reader::new(child.data);
            reference.class_id = read_guid(&mut r);
            reference.valid_data = r.u32();
        } else if child.is("guid", None) {
            reference.guid = Some(parse_guid_chunk(&child));
        } else if child.is("name", None) {
            reference.name = Some(decode_utf16z(child.data));
        } else if child.is("file", None) {
            reference.file = Some(decode_utf16z(child.data));
        }
    }
    reference
}

// ---------------------------------------------------------------------------
// Shared array-chunk helper
// ---------------------------------------------------------------------------

/// Iterates records of an array chunk body (`u32 elem_size` prefix followed
/// by packed records), yielding a bounded reader per record.
fn array_records<F: FnMut(Reader)>(data: &[u8], mut f: F) {
    if data.len() < 4 {
        return;
    }
    let mut r = Reader::new(data);
    let elem_size = r.u32() as usize;
    if elem_size == 0 {
        return;
    }
    while r.remaining() >= 1 {
        let start = r.pos;
        let rec_end = (start + elem_size).min(data.len());
        f(Reader::new(&data[start..rec_end]));
        r.pos = start + elem_size;
        if r.pos >= data.len() {
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// Band (DMBD): instrument list shared by segment band tracks and styles
// ---------------------------------------------------------------------------

/// One `DMUS_IO_INSTRUMENT` (`bins` chunk) plus its optional `DMRF`
/// downloadable-sound reference. `dwPatch` packs program in the low byte
/// and bank in the second byte; `dwFlags` bits are the `DMUS_IO_INST_*`
/// validity/collection flags (see `dmusicf.h`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BandInstrument {
    pub patch: u32,
    pub assign_patch: u32,
    pub note_ranges: [u32; 4],
    /// PChannel this instrument is assigned to.
    pub pchannel: u32,
    pub flags: u32,
    pub pan: u8,
    pub volume: u8,
    pub transpose: i16,
    pub channel_priority: u32,
    pub pitch_bend_range: i16,
    pub reference: Option<DmReference>,
}

impl BandInstrument {
    pub fn program(&self) -> u8 {
        (self.patch & 0xFF) as u8
    }

    pub fn bank(&self) -> u8 {
        ((self.patch >> 8) & 0xFF) as u8
    }

    /// True when the instrument flags mark a predefined GM/GS/XG collection
    /// instrument (`DMUS_IO_INST_GM/GS/XG`).
    pub fn is_predefined_collection(&self) -> bool {
        self.flags & 0x0700 != 0
    }
}

/// A parsed `RIFF 'DMBD'` band form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BandFile {
    pub guid: Option<Guid>,
    pub info: UnfoInfo,
    pub instruments: Vec<BandInstrument>,
}

pub fn parse_band_form(form: &RiffChunk) -> BandFile {
    let mut band = BandFile::default();
    for child in form.children() {
        if child.is("guid", None) {
            band.guid = Some(parse_guid_chunk(&child));
        } else if child.is("LIST", Some("UNFO")) {
            band.info = parse_unfo(&child);
        } else if child.is("LIST", Some("lbil")) {
            for inst_list in child.children() {
                if !inst_list.is("LIST", Some("lbin")) {
                    continue;
                }
                let mut inst = BandInstrument::default();
                for part in inst_list.children() {
                    if part.is("bins", None) {
                        let mut r = Reader::new(part.data);
                        inst.patch = r.u32();
                        inst.assign_patch = r.u32();
                        for range in &mut inst.note_ranges {
                            *range = r.u32();
                        }
                        inst.pchannel = r.u32();
                        inst.flags = r.u32();
                        inst.pan = r.u8().min(127);
                        inst.volume = r.u8().min(127);
                        inst.transpose = r.i16();
                        inst.channel_priority = r.u32();
                        inst.pitch_bend_range = r.i16();
                    } else if part.is("LIST", Some("DMRF")) {
                        inst.reference = Some(parse_reference(&part));
                    }
                }
                band.instruments.push(inst);
            }
        }
    }
    band
}

// ---------------------------------------------------------------------------
// Segment (.sgt)
// ---------------------------------------------------------------------------

/// `DMUS_IO_SEGMENT_HEADER` (`segh`). DX7 files carry the first 24 bytes;
/// DX8 adds `rt_length`/`flags`/`reserved` (40 B); DX9 adds the three
/// reference-time loop fields (56 B). Fields past the on-disk size read 0.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SegmentHeader {
    pub repeats: u32,
    pub length: i32,
    pub play_start: i32,
    pub loop_start: i32,
    pub loop_end: i32,
    pub resolution: u32,
    pub rt_length: i64,
    pub flags: u32,
    pub rt_loop_start: i64,
    pub rt_loop_end: i64,
    pub rt_play_start: i64,
    /// On-disk `segh` size (24/40/56 on retail-era files).
    pub disk_size: usize,
}

/// One `DMUS_IO_SEQ_ITEM` from a sequence track's `evtl` list.
/// `status` is the channel-less MIDI status (`0x80`/`0x90`/`0xC0`/…);
/// note-ons carry `duration` ticks (Wine turns them into note messages
/// with an automatic note-off at `time + duration`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeqItem {
    pub time: i32,
    pub duration: i32,
    pub pchannel: u32,
    pub offset: i16,
    pub status: u8,
    pub byte1: u8,
    pub byte2: u8,
}

/// One `DMUS_IO_CURVE_ITEM` from a sequence track's `curl` list.
/// `event_type`: 3 = pitch bend, 4 = control change, 5 = mono aftertouch,
/// 6 = poly aftertouch. `shape`: 0 linear, 1 instant, 2 exp, 3 log, 4 sine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurveItem {
    pub start: i32,
    pub duration: i32,
    pub reset_duration: i32,
    pub pchannel: u32,
    pub offset: i16,
    pub start_value: i16,
    pub end_value: i16,
    pub reset_value: i16,
    pub event_type: u8,
    pub shape: u8,
    pub cc_data: u8,
    pub flags: u8,
    pub param_type: u16,
    pub merge_index: u16,
}

/// One tempo-track item (`tetr`): `mtTime` + tempo in quarter notes/minute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoItem {
    pub time: i32,
    pub tempo: f64,
}

/// One command-track item (`cmnd`). `command`: 0 groove, 1 fill,
/// 2 intro, 3 break, 4 end, 5 end+intro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandItem {
    pub time: i32,
    pub measure: u16,
    pub beat: u8,
    pub command: u8,
    pub groove_level: u8,
    pub groove_range: u8,
    pub repeat_mode: u8,
}

/// One sub-chord (`DMUS_IO_SUBCHORD`) inside a chord-track item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubChord {
    pub chord_pattern: u32,
    pub scale_pattern: u32,
    pub inversion_points: u32,
    pub levels: u32,
    pub chord_root: u8,
    pub scale_root: u8,
}

/// One chord-track item (`crdb`): a named chord at `time` with up to four
/// sub-chords (level-selected by style part references).
#[derive(Debug, Clone, PartialEq)]
pub struct ChordItem {
    pub name: String,
    pub time: i32,
    pub measure: u16,
    pub beat: u8,
    pub silent: bool,
    pub subchords: Vec<SubChord>,
}

/// Time-signature item (`tims`): `beat` is the denominator (0 = 256th).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeSigItem {
    pub time: i32,
    pub beats_per_measure: u8,
    pub beat: u8,
    pub grids_per_beat: u16,
}

/// One timed style reference from a style track (`LIST 'sttr'`):
/// `stmp` time + `DMRF` reference to the `.sty` file.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleRefItem {
    pub time: i32,
    pub reference: DmReference,
}

/// One segment-trigger item (`sgih` + `snam`): play a named segment/motif
/// at `time_logical`. Retained verbatim; motif expansion is not rendered.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentTriggerItem {
    pub time_logical: i32,
    pub time_physical: i32,
    pub play_flags: u32,
    pub flags: u32,
    pub name: Option<String>,
}

/// One timed band assignment from a band track (`bdi{lh}` + embedded band).
#[derive(Debug, Clone, PartialEq)]
pub struct BandTrackItem {
    pub time: i32,
    pub band: BandFile,
}

/// A raw SysEx item (`sysex`): header fields plus the payload bytes that
/// follow the array prefix. Parsed for completeness; not rendered.
#[derive(Debug, Clone, PartialEq)]
pub struct SysExItem {
    pub time: i32,
    pub pchannel: u32,
    pub data: Vec<u8>,
}

/// Marker-track item (`MARK` list: `vals` valid-start / `play` markers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkerItem {
    pub time: i32,
    /// `true` for a `play` marker, `false` for a `vals` valid-start marker.
    pub is_play: bool,
}

/// Decoded contents of one `RIFF 'DMTK'` track form, by payload kind.
/// Unknown track payloads are retained as raw chunk listings so nothing in
/// a retail file is silently dropped.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackData {
    Sequence {
        items: Vec<SeqItem>,
        curves: Vec<CurveItem>,
    },
    Tempo(Vec<TempoItem>),
    Command(Vec<CommandItem>),
    Chord(Vec<ChordItem>),
    StyleRefs(Vec<StyleRefItem>),
    SegmentTriggers(Vec<SegmentTriggerItem>),
    Bands(Vec<BandTrackItem>),
    TimeSignatures(Vec<TimeSigItem>),
    SysEx(Vec<SysExItem>),
    Markers(Vec<MarkerItem>),
    Mutes(Vec<(i32, u32, u32)>),
    /// Any other track payload: `(chunk id, list type)` pairs present.
    Other(Vec<(String, Option<String>)>),
}

/// One track form with its `trkh` header fields.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub class_id: Guid,
    pub position: u32,
    pub group: u32,
    pub chunk_id: String,
    pub chunk_type: Option<String>,
    pub data: TrackData,
}

/// A fully parsed DirectMusic segment (`.sgt`).
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentFile {
    pub header: SegmentHeader,
    pub guid: Option<Guid>,
    pub version: DmVersion,
    pub info: UnfoInfo,
    pub tracks: Vec<Track>,
}

fn parse_seq_track(seqt: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    let mut curves = Vec::new();
    for child in seqt.children() {
        if child.is("LIST", Some("evtl")) {
            array_records(child.data, |mut r| {
                items.push(SeqItem {
                    time: r.i32(),
                    duration: r.i32(),
                    pchannel: r.u32(),
                    offset: r.i16(),
                    status: r.u8(),
                    byte1: r.u8(),
                    byte2: r.u8(),
                });
            });
        } else if child.is("LIST", Some("curl")) {
            array_records(child.data, |mut r| {
                curves.push(CurveItem {
                    start: r.i32(),
                    duration: r.i32(),
                    reset_duration: r.i32(),
                    pchannel: r.u32(),
                    offset: r.i16(),
                    start_value: r.i16(),
                    end_value: r.i16(),
                    reset_value: r.i16(),
                    event_type: r.u8(),
                    shape: r.u8(),
                    cc_data: r.u8(),
                    flags: r.u8(),
                    param_type: r.u16(),
                    merge_index: r.u16(),
                });
            });
        }
    }
    TrackData::Sequence { items, curves }
}

fn parse_tempo_track(chunk: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    array_records(chunk.data, |mut r| {
        let time = r.i32();
        let _pad = r.u32();
        items.push(TempoItem {
            time,
            tempo: r.f64(),
        });
    });
    TrackData::Tempo(items)
}

fn parse_command_track(chunk: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    array_records(chunk.data, |mut r| {
        items.push(CommandItem {
            time: r.i32(),
            measure: r.u16(),
            beat: r.u8(),
            command: r.u8(),
            groove_level: r.u8(),
            groove_range: r.u8(),
            repeat_mode: r.u8(),
        });
    });
    // Retail groove-range sanity (MSDN DMUS_IO_COMMAND): >100 clamps to 0,
    // odd values round down.
    for item in &mut items {
        if item.groove_range > 100 {
            item.groove_range = 0;
        }
        if item.groove_range % 2 == 1 {
            item.groove_range -= 1;
        }
        if item.repeat_mode > 5 {
            item.repeat_mode = 0;
        }
    }
    TrackData::Command(items)
}

fn parse_chord_track(list: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    for child in list.children() {
        if !child.is("crdb", None) {
            continue;
        }
        let mut r = Reader::new(child.data);
        let item_size = r.u32() as usize;
        let chord_end = (r.pos + item_size).min(child.data.len());
        let name_units: Vec<u16> = (0..16).map(|_| r.u16()).collect();
        let name = String::from_utf16_lossy(&name_units)
            .trim_end_matches('\0')
            .to_string();
        let time = r.i32();
        let measure = r.u16();
        let beat = r.u8();
        let silent = r.u8() == 1;
        r.seek(chord_end);
        let sub_count = r.u32() as usize;
        let sub_size = r.u32() as usize;
        let mut subchords = Vec::new();
        if sub_size > 0 {
            for _ in 0..sub_count.min(1024) {
                let start = r.pos;
                subchords.push(SubChord {
                    chord_pattern: r.u32(),
                    scale_pattern: r.u32(),
                    inversion_points: r.u32(),
                    levels: r.u32(),
                    chord_root: r.u8(),
                    scale_root: r.u8(),
                });
                r.pos = start + sub_size;
                if r.pos >= r.data.len() {
                    break;
                }
            }
        }
        items.push(ChordItem {
            name,
            time,
            measure,
            beat,
            silent,
            subchords,
        });
    }
    TrackData::Chord(items)
}

fn parse_style_track(list: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    for child in list.children() {
        if !child.is("LIST", Some("strf")) {
            continue;
        }
        let mut time = 0i32;
        let mut reference = DmReference::default();
        for part in child.children() {
            if part.is("stmp", None) {
                time = Reader::new(part.data).i32();
            } else if part.is("LIST", Some("DMRF")) {
                reference = parse_reference(&part);
            }
        }
        items.push(StyleRefItem { time, reference });
    }
    TrackData::StyleRefs(items)
}

fn parse_segment_trigger_track(list: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    for child in list.children() {
        if !child.is("LIST", Some("lsgl")) {
            continue;
        }
        for entry in child.children() {
            if !entry.is("LIST", Some("lseg")) {
                continue;
            }
            let mut item = SegmentTriggerItem {
                time_logical: 0,
                time_physical: 0,
                play_flags: 0,
                flags: 0,
                name: None,
            };
            for part in entry.children() {
                if part.is("sgih", None) {
                    let mut r = Reader::new(part.data);
                    item.time_logical = r.i32();
                    item.time_physical = r.i32();
                    item.play_flags = r.u32();
                    item.flags = r.u32();
                } else if part.is("snam", None) {
                    item.name = Some(decode_utf16z(part.data));
                }
            }
            items.push(item);
        }
    }
    TrackData::SegmentTriggers(items)
}

fn parse_band_track(form: &RiffChunk) -> TrackData {
    // form is RIFF 'DMBT': LIST 'lbdl' of LIST 'lbnd' items.
    let mut items = Vec::new();
    for child in form.children() {
        if !child.is("LIST", Some("lbdl")) {
            continue;
        }
        for entry in child.children() {
            if !entry.is("LIST", Some("lbnd")) {
                continue;
            }
            let mut time = 0i32;
            let mut band = BandFile::default();
            for part in entry.children() {
                if part.is("bdih", None) || part.is("bd2h", None) {
                    time = Reader::new(part.data).i32();
                } else if part.is("RIFF", Some("DMBD")) {
                    band = parse_band_form(&part);
                }
            }
            items.push(BandTrackItem { time, band });
        }
    }
    TrackData::Bands(items)
}

fn parse_timesig_track(chunk: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    array_records(chunk.data, |mut r| {
        items.push(TimeSigItem {
            time: r.i32(),
            beats_per_measure: r.u8(),
            beat: r.u8(),
            grids_per_beat: r.u16(),
        });
    });
    TrackData::TimeSignatures(items)
}

fn parse_sysex_track(chunk: &RiffChunk) -> TrackData {
    // `sysex` chunk: array of {mtTime, dwPChannel, dwSysExLength} headers
    // each followed by that many payload bytes (Wine `sysextrack.c` layout;
    // item_size in the prefix covers header+payload jointly is *not* used —
    // payloads are length-prefixed individually).
    let mut items = Vec::new();
    let mut r = Reader::new(chunk.data);
    let _elem_size = r.u32();
    while r.remaining() >= 12 {
        let time = r.i32();
        let pchannel = r.u32();
        let len = r.u32() as usize;
        let data = r.bytes(len).to_vec();
        items.push(SysExItem {
            time,
            pchannel,
            data,
        });
        if len == 0 && r.remaining() == 0 {
            break;
        }
    }
    TrackData::SysEx(items)
}

fn parse_marker_track(list: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    for child in list.children() {
        if child.is("vals", None) {
            items.push(MarkerItem {
                time: Reader::new(child.data).i32(),
                is_play: false,
            });
        } else if child.is("play", None) {
            items.push(MarkerItem {
                time: Reader::new(child.data).i32(),
                is_play: true,
            });
        }
    }
    TrackData::Markers(items)
}

fn parse_mute_track(chunk: &RiffChunk) -> TrackData {
    let mut items = Vec::new();
    array_records(chunk.data, |mut r| {
        items.push((r.i32(), r.u32(), r.u32()));
    });
    TrackData::Mutes(items)
}

fn parse_track_form(form: &RiffChunk) -> Track {
    let mut track = Track {
        class_id: [0; 16],
        position: 0,
        group: 0,
        chunk_id: String::new(),
        chunk_type: None,
        data: TrackData::Other(Vec::new()),
    };
    let mut others: Vec<(String, Option<String>)> = Vec::new();
    for child in form.children() {
        if child.is("trkh", None) {
            let mut r = Reader::new(child.data);
            track.class_id = read_guid(&mut r);
            track.position = r.u32();
            track.group = r.u32();
            track.chunk_id = String::from_utf8_lossy(r.bytes(4)).into_owned();
            track.chunk_type = if r.remaining() >= 4 || child.data.len() >= 28 {
                Some(String::from_utf8_lossy(r.bytes(4)).into_owned())
            } else {
                None
            };
            continue;
        }
        if child.is("trkx", None) {
            continue; // DX8+ extras: retained implicitly, no payload needed.
        }
        track.data = match (child.id, child.typ) {
            (c, Some(t)) if c == *b"LIST" && t == *b"seqt" => parse_seq_track(&child),
            (c, _) if c == *b"tetr" => parse_tempo_track(&child),
            (c, _) if c == *b"cmnd" => parse_command_track(&child),
            (c, Some(t)) if c == *b"LIST" && t == *b"cord" => parse_chord_track(&child),
            (c, Some(t)) if c == *b"LIST" && t == *b"sttr" => parse_style_track(&child),
            (c, Some(t)) if c == *b"LIST" && t == *b"segt" => parse_segment_trigger_track(&child),
            (c, Some(t)) if c == *b"RIFF" && t == *b"DMBT" => parse_band_track(&child),
            (c, _) if c == *b"tims" || c == *b"TIMS" => parse_timesig_track(&child),
            (c, _) if c == *b"syex" || c == *b"SYEX" => parse_sysex_track(&child),
            (c, Some(t)) if c == *b"LIST" && t == *b"MARK" => parse_marker_track(&child),
            (c, _) if c == *b"mute" => parse_mute_track(&child),
            _ => {
                others.push((
                    String::from_utf8_lossy(&child.id).into_owned(),
                    child.typ.map(|t| String::from_utf8_lossy(&t).into_owned()),
                ));
                TrackData::Other(Vec::new())
            }
        };
        if matches!(track.data, TrackData::Other(_)) && !others.is_empty() {
            // keep accumulating unknown chunks
        } else if !matches!(track.data, TrackData::Other(_)) {
            others.clear();
        }
    }
    if matches!(track.data, TrackData::Other(_)) {
        track.data = TrackData::Other(others);
    }
    track
}

impl SegmentFile {
    /// Parses a DirectMusic segment (`.sgt`) from raw bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, SoundError> {
        let (form, body) = riff_root(bytes, ".sgt")?;
        if &form != b"DMSG" {
            return Err(SoundError::InvalidDmusic(format!(
                ".sgt: expected RIFF form 'DMSG', got '{}'",
                String::from_utf8_lossy(&form)
            )));
        }
        let mut segment = SegmentFile {
            header: SegmentHeader::default(),
            guid: None,
            version: DmVersion::default(),
            info: UnfoInfo::default(),
            tracks: Vec::new(),
        };
        for child in riff_children(body) {
            if child.is("segh", None) {
                let mut r = Reader::new(child.data);
                segment.header = SegmentHeader {
                    repeats: r.u32(),
                    length: r.i32(),
                    play_start: r.i32(),
                    loop_start: r.i32(),
                    loop_end: r.i32(),
                    resolution: r.u32(),
                    rt_length: r.i64(),
                    flags: r.u32(),
                    rt_loop_start: r.i64(),
                    rt_loop_end: r.i64(),
                    rt_play_start: r.i64(),
                    disk_size: child.data.len(),
                };
            } else if child.is("guid", None) {
                segment.guid = Some(parse_guid_chunk(&child));
            } else if child.is("vers", None) {
                segment.version = parse_version(&child);
            } else if child.is("LIST", Some("UNFO")) {
                segment.info = parse_unfo(&child);
            } else if child.is("LIST", Some("trkl")) {
                for track_form in child.children() {
                    if track_form.is("RIFF", Some("DMTK")) {
                        segment.tracks.push(parse_track_form(&track_form));
                    }
                }
            }
        }
        Ok(segment)
    }

    /// All tempo items across tempo tracks, sorted by time.
    pub fn tempo_items(&self) -> Vec<TempoItem> {
        let mut out = Vec::new();
        for track in &self.tracks {
            if let TrackData::Tempo(items) = &track.data {
                out.extend(items.iter().copied());
            }
        }
        out.sort_by_key(|t| t.time);
        out
    }

    /// All sequence items across sequence tracks (unsorted; producers store
    /// them time-ordered).
    pub fn seq_items(&self) -> Vec<SeqItem> {
        let mut out = Vec::new();
        for track in &self.tracks {
            if let TrackData::Sequence { items, .. } = &track.data {
                out.extend(items.iter().copied());
            }
        }
        out
    }

    /// All curve items across sequence tracks.
    pub fn curve_items(&self) -> Vec<CurveItem> {
        let mut out = Vec::new();
        for track in &self.tracks {
            if let TrackData::Sequence { curves, .. } = &track.data {
                out.extend(curves.iter().copied());
            }
        }
        out
    }

    /// All command items across command tracks, sorted by time.
    pub fn command_items(&self) -> Vec<CommandItem> {
        let mut out = Vec::new();
        for track in &self.tracks {
            if let TrackData::Command(items) = &track.data {
                out.extend(items.iter().copied());
            }
        }
        out.sort_by_key(|c| c.time);
        out
    }

    /// All chord items across chord tracks, sorted by time.
    pub fn chord_items(&self) -> Vec<ChordItem> {
        let mut out: Vec<ChordItem> = Vec::new();
        for track in &self.tracks {
            if let TrackData::Chord(items) = &track.data {
                out.extend(items.iter().cloned());
            }
        }
        out.sort_by_key(|c| c.time);
        out
    }

    /// All time-signature items across time-signature tracks.
    pub fn time_sig(&self) -> Option<TimeSigItem> {
        for track in &self.tracks {
            if let TrackData::TimeSignatures(items) = &track.data {
                if let Some(first) = items.first() {
                    return Some(*first);
                }
            }
        }
        None
    }

    /// All band-track items across band tracks, sorted by time.
    pub fn band_items(&self) -> Vec<BandTrackItem> {
        let mut out = Vec::new();
        for track in &self.tracks {
            if let TrackData::Bands(items) = &track.data {
                out.extend(items.iter().cloned());
            }
        }
        out.sort_by_key(|b| b.time);
        out
    }

    /// All style references across style tracks, sorted by time.
    pub fn style_refs(&self) -> Vec<StyleRefItem> {
        let mut out = Vec::new();
        for track in &self.tracks {
            if let TrackData::StyleRefs(items) = &track.data {
                out.extend(items.iter().cloned());
            }
        }
        out.sort_by_key(|s| s.time);
        out
    }

    /// Effective segment length in ticks: `segh.mtLength`, falling back to
    /// the latest event time when the header says 0.
    pub fn effective_length(&self) -> i32 {
        if self.header.length > 0 {
            return self.header.length;
        }
        let mut latest = 0i32;
        for item in self.seq_items() {
            latest = latest.max(item.time + item.duration.max(0));
        }
        for item in self.curve_items() {
            latest = latest.max(item.start + item.duration.max(0));
        }
        latest
    }
}

// ---------------------------------------------------------------------------
// Style (.sty)
// ---------------------------------------------------------------------------

/// Style time signature (`DMUS_IO_TIMESIG`, packed 4 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeSignature {
    pub beats_per_measure: u8,
    pub beat: u8,
    pub grids_per_beat: u16,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self {
            beats_per_measure: 4,
            beat: 4,
            grids_per_beat: 2,
        }
    }
}

impl TimeSignature {
    /// Ticks per beat at the 768 PPQ performance grid (beat 0 = 256th).
    pub fn beat_ticks(&self) -> i64 {
        crate::dmusic_render::PPQ * 4
            / if self.beat == 0 {
                256
            } else {
                self.beat as i64
            }
            .max(1)
    }

    pub fn measure_ticks(&self) -> i64 {
        (self.beats_per_measure as i64 * self.beat_ticks()).max(1)
    }

    /// Music-time position of grid cell `grid_start` with a signed
    /// `time_offset` (mirrors the documented grid->music-time conversion).
    pub fn grid_to_time(&self, grid_start: i32, time_offset: i16) -> i64 {
        let grids = self.grids_per_beat.max(1) as i64;
        let beat = self.beat_ticks();
        let full = (grid_start as i64 / grids) * beat;
        let partial = (grid_start as i64 % grids) * (beat / grids);
        full + partial + time_offset as i64
    }
}

fn parse_timesig(r: &mut Reader) -> TimeSignature {
    TimeSignature {
        beats_per_measure: r.u8(),
        beat: r.u8(),
        grids_per_beat: r.u16(),
    }
}

/// One `DMUS_IO_STYLENOTE`. `music_value` is the DirectMusic notation
/// value (fixed-mode notes store the MIDI note number directly); the
/// `*_range` fields hold the *corrected* randomization ranges in ticks /
/// velocity units (see `correct_range`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleNote {
    pub grid_start: i32,
    pub variation: u32,
    pub duration: i32,
    pub time_offset: i16,
    pub music_value: u16,
    pub velocity: u8,
    pub time_range: u32,
    pub duration_range: u32,
    pub velocity_range: u8,
    pub inversion_id: u8,
    pub play_mode_flags: u8,
    pub note_flags: u8,
}

/// One `DMUS_IO_STYLECURVE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleCurve {
    pub grid_start: i32,
    pub variation: u32,
    pub duration: i32,
    pub reset_duration: i32,
    pub time_offset: i16,
    pub start_value: i16,
    pub end_value: i16,
    pub reset_value: i16,
    pub event_type: u8,
    pub shape: u8,
    pub cc_data: u8,
    pub flags: u8,
}

/// `DMUS_IO_STYLEMARKER`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleMarker {
    pub grid_start: i32,
    pub variation: u32,
    pub flags: u16,
}

/// `DMUS_IO_STYLERESOLUTION`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleResolution {
    pub variation: u32,
    pub music_value: u16,
    pub inversion_id: u8,
    pub play_mode_flags: u8,
}

/// `DMUS_IO_STYLE_ANTICIPATION`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleAnticipation {
    pub grid_start: i32,
    pub variation: u32,
    pub time_offset: i16,
    pub time_range: u8,
}

/// One style part (`LIST 'part'`): a named instrument line with notes,
/// curves, markers, resolutions, and anticipations.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StylePart {
    pub time_signature: TimeSignature,
    /// 32 variation-choice masks (0 terminates; see
    /// `valid_variation_count`).
    pub variation_choices: [u32; 32],
    pub part_id: Guid,
    pub length_measures: u16,
    pub play_mode_flags: u8,
    pub invert_upper: u8,
    pub invert_lower: u8,
    pub flags: u32,
    pub info: UnfoInfo,
    pub notes: Vec<StyleNote>,
    pub curves: Vec<StyleCurve>,
    pub markers: Vec<StyleMarker>,
    pub resolutions: Vec<StyleResolution>,
    pub anticipations: Vec<StyleAnticipation>,
}

impl StylePart {
    /// Number of playable variations: entries of `variation_choices`
    /// before the first zero (Wine/GothicKit convention).
    pub fn valid_variation_count(&self) -> usize {
        self.variation_choices
            .iter()
            .take_while(|&&v| v & 0x0FFF_FFFF != 0)
            .count()
            .max(1)
    }
}

/// One `DMUS_IO_PARTREF` (`prfc`): binds a pattern slot to a part (by GUID)
/// on a PChannel with sub-chord level and variation lock/selection mode.
/// DX8 records append `wPad` + `dwPChannel` (28 bytes); DX7 records end
/// after the random-variation byte and use `logical_part_id` as channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartRef {
    pub part_id: Guid,
    pub logical_part_id: u16,
    pub variation_lock_id: u8,
    pub subchord_level: u8,
    pub priority: u8,
    pub random_variation: u8,
    pub pchannel: Option<u32>,
}

impl PartRef {
    /// Channel notes from this part reference are played on.
    pub fn channel(&self) -> u32 {
        self.pchannel.unwrap_or(self.logical_part_id as u32)
    }
}

/// One pattern (`LIST 'pttn'`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StylePattern {
    pub time_signature: TimeSignature,
    pub groove_bottom: u8,
    pub groove_top: u8,
    /// Embellishment bitset: NORMAL 0, FILL 1, BREAK 2, INTRO 4, END 8,
    /// MOTIF 0x10.
    pub embellishment: u16,
    pub length_measures: u16,
    pub dest_groove_bottom: u8,
    pub dest_groove_top: u8,
    pub flags: u32,
    pub info: UnfoInfo,
    /// Rhythm bitsets, one dword per measure (chord-matching input;
    /// retained, selection uses groove ranges directly).
    pub rhythm: Vec<u32>,
    pub parts: Vec<PartRef>,
    /// `mtfs` motif settings, when this pattern is a motif.
    pub motif: Option<MotifSettings>,
}

/// `DMUS_IO_MOTIFSETTINGS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotifSettings {
    pub repeats: u32,
    pub play_start: i32,
    pub loop_start: i32,
    pub loop_end: i32,
    pub resolution: u32,
}

/// Chordmap reference inside a style (`prrf` list), retained verbatim.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleChordmapRef {
    pub name: Option<String>,
    pub reference: DmReference,
}

/// A fully parsed DirectMusic style (`.sty`).
#[derive(Debug, Clone, PartialEq)]
pub struct StyleFile {
    pub time_signature: TimeSignature,
    pub tempo: f64,
    pub guid: Option<Guid>,
    pub version: DmVersion,
    pub info: UnfoInfo,
    pub bands: Vec<BandFile>,
    pub parts: Vec<StylePart>,
    pub patterns: Vec<StylePattern>,
    pub chordmap_refs: Vec<StyleChordmapRef>,
}

impl Default for StyleFile {
    fn default() -> Self {
        Self {
            time_signature: TimeSignature::default(),
            tempo: 0.0,
            guid: None,
            version: DmVersion::default(),
            info: UnfoInfo::default(),
            bands: Vec::new(),
            parts: Vec::new(),
            patterns: Vec::new(),
            chordmap_refs: Vec::new(),
        }
    }
}

/// Corrects a style-note randomization range byte per the documented
/// piecewise scale (values > 190 expand superlinearly).
fn correct_range(range: u8) -> u32 {
    let r = range as u32;
    if r <= 190 {
        r
    } else if r <= 212 {
        (r - 190) * 5 + 190
    } else if r <= 232 {
        (r - 212) * 10 + 300
    } else {
        (r - 232) * 50 + 500
    }
}

fn parse_style_part(list: &RiffChunk) -> StylePart {
    let mut part = StylePart::default();
    for child in list.children() {
        if child.is("prth", None) {
            let mut r = Reader::new(child.data);
            part.time_signature = parse_timesig(&mut r);
            for slot in &mut part.variation_choices {
                *slot = r.u32();
            }
            part.part_id = read_guid(&mut r);
            part.length_measures = r.u16();
            part.play_mode_flags = r.u8();
            part.invert_upper = r.u8();
            part.invert_lower = r.u8();
            let _pad = r.bytes(3);
            part.flags = r.u32();
        } else if child.is("LIST", Some("UNFO")) {
            part.info = parse_unfo(&child);
        } else if child.is("note", None) {
            array_records(child.data, |mut r| {
                part.notes.push(StyleNote {
                    grid_start: r.i32(),
                    variation: r.u32(),
                    duration: r.i32(),
                    time_offset: r.i16(),
                    music_value: r.u16(),
                    velocity: r.u8(),
                    time_range: correct_range(r.u8()),
                    duration_range: correct_range(r.u8()),
                    velocity_range: r.u8(),
                    inversion_id: r.u8(),
                    play_mode_flags: r.u8(),
                    note_flags: r.u8(),
                });
            });
        } else if child.is("crve", None) {
            array_records(child.data, |mut r| {
                part.curves.push(StyleCurve {
                    grid_start: r.i32(),
                    variation: r.u32(),
                    duration: r.i32(),
                    reset_duration: r.i32(),
                    time_offset: r.i16(),
                    start_value: r.i16(),
                    end_value: r.i16(),
                    reset_value: r.i16(),
                    event_type: r.u8(),
                    shape: r.u8(),
                    cc_data: r.u8(),
                    flags: r.u8(),
                });
            });
        } else if child.is("mrkr", None) {
            array_records(child.data, |mut r| {
                part.markers.push(StyleMarker {
                    grid_start: r.i32(),
                    variation: r.u32(),
                    flags: r.u16(),
                });
            });
        } else if child.is("rsln", None) {
            array_records(child.data, |mut r| {
                part.resolutions.push(StyleResolution {
                    variation: r.u32(),
                    music_value: r.u16(),
                    inversion_id: r.u8(),
                    play_mode_flags: r.u8(),
                });
            });
        } else if child.is("anpn", None) {
            array_records(child.data, |mut r| {
                part.anticipations.push(StyleAnticipation {
                    grid_start: r.i32(),
                    variation: r.u32(),
                    time_offset: r.i16(),
                    time_range: r.u8(),
                });
            });
        }
    }
    part
}

fn parse_style_pattern(list: &RiffChunk) -> StylePattern {
    let mut pattern = StylePattern::default();
    for child in list.children() {
        if child.is("ptnh", None) {
            let mut r = Reader::new(child.data);
            pattern.time_signature = parse_timesig(&mut r);
            pattern.groove_bottom = r.u8();
            pattern.groove_top = r.u8();
            pattern.embellishment = r.u16();
            pattern.length_measures = r.u16();
            pattern.dest_groove_bottom = r.u8();
            pattern.dest_groove_top = r.u8();
            pattern.flags = r.u32();
        } else if child.is("LIST", Some("UNFO")) {
            pattern.info = parse_unfo(&child);
        } else if child.is("rhtm", None) {
            let mut r = Reader::new(child.data);
            while r.remaining() >= 4 {
                pattern.rhythm.push(r.u32());
            }
        } else if child.is("mtfs", None) {
            let mut r = Reader::new(child.data);
            pattern.motif = Some(MotifSettings {
                repeats: r.u32(),
                play_start: r.i32(),
                loop_start: r.i32(),
                loop_end: r.i32(),
                resolution: r.u32(),
            });
        } else if child.is("LIST", Some("pref")) {
            for pref_child in child.children() {
                if !pref_child.is("prfc", None) {
                    continue;
                }
                let mut r = Reader::new(pref_child.data);
                let mut part_id = [0u8; 16];
                for (i, b) in part_id.iter_mut().enumerate() {
                    *b = r.bytes(1).first().copied().unwrap_or(0);
                    let _ = i;
                }
                let logical = r.u16();
                let lock = r.u8();
                let level = r.u8();
                let priority = r.u8();
                let random_var = r.u8();
                let has_dx8 = pref_child.data.len() >= 28;
                let mut pchannel = None;
                if has_dx8 {
                    let _pad = r.u16();
                    pchannel = Some(r.u32());
                }
                pattern.parts.push(PartRef {
                    part_id,
                    logical_part_id: logical,
                    variation_lock_id: lock,
                    subchord_level: level,
                    priority,
                    random_variation: random_var,
                    pchannel,
                });
            }
        }
    }
    pattern
}

impl StyleFile {
    /// Parses a DirectMusic style (`.sty`) from raw bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, SoundError> {
        let (form, body) = riff_root(bytes, ".sty")?;
        if &form != b"DMST" {
            return Err(SoundError::InvalidDmusic(format!(
                ".sty: expected RIFF form 'DMST', got '{}'",
                String::from_utf8_lossy(&form)
            )));
        }
        let mut style = StyleFile::default();
        for child in riff_children(body) {
            if child.is("styh", None) {
                let mut r = Reader::new(child.data);
                style.time_signature = parse_timesig(&mut r);
                style.tempo = r.f64();
            } else if child.is("guid", None) {
                style.guid = Some(parse_guid_chunk(&child));
            } else if child.is("vers", None) {
                style.version = parse_version(&child);
            } else if child.is("LIST", Some("UNFO")) {
                style.info = parse_unfo(&child);
            } else if child.is("RIFF", Some("DMBD")) {
                style.bands.push(parse_band_form(&child));
            } else if child.is("LIST", Some("part")) {
                style.parts.push(parse_style_part(&child));
            } else if child.is("LIST", Some("pttn")) {
                style.patterns.push(parse_style_pattern(&child));
            } else if child.is("LIST", Some("prrf")) {
                for entry in child.children() {
                    if entry.is("LIST", Some("DMRF")) {
                        let reference = parse_reference(&entry);
                        let name = reference.name.clone().or_else(|| reference.file.clone());
                        style
                            .chordmap_refs
                            .push(StyleChordmapRef { name, reference });
                    }
                }
            }
        }
        Ok(style)
    }

    /// Finds a part by GUID (part-reference resolution).
    pub fn find_part(&self, part_id: &Guid) -> Option<&StylePart> {
        self.parts.iter().find(|p| &p.part_id == part_id)
    }

    /// Patterns whose groove range contains `groove` and whose
    /// embellishment bitset intersects `embellishment` (0 = NORMAL
    /// patterns, whose bitset must be exactly 0).
    pub fn patterns_for(&self, groove: u8, embellishment: u16) -> Vec<&StylePattern> {
        self.patterns
            .iter()
            .filter(|p| {
                groove >= p.groove_bottom
                    && groove <= p.groove_top
                    && (if embellishment == 0 {
                        p.embellishment == 0
                    } else {
                        p.embellishment & embellishment != 0
                    })
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// DLS bank (.dls)
// ---------------------------------------------------------------------------

/// One DLS connection block (`art1`/`art2`): source/control/destination
/// indices plus the signed scale. Destination/source constants follow the
/// MMA DLS tables (`CONN_DST_*` EG1 = 0x0206 attack, 0x0207 decay,
/// 0x0209 release, 0x020A sustain; 0x0001 attenuation; 0x0003 pitch;
/// 0x0004 pan).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArticulationConnection {
    pub source: u16,
    pub control: u16,
    pub destination: u16,
    pub transform: u16,
    pub scale: i32,
}

/// `wsmp` wave-sample header (region-level override or wave-level default).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveSample {
    pub unity_note: u16,
    /// Signed fine tune. Retail banks overwhelmingly author 0; treated as
    /// cents (Wine/FluidSynth pass it straight to the SF2 fine-tune
    /// generator). See `dmusic_render` docs for the unit discussion.
    pub fine_tune_cents: i16,
    /// `lAttenuation` in 1/655360 dB units (positive = quieter).
    pub attenuation: i32,
    pub options: u32,
    pub loops: Vec<WaveLoop>,
}

impl Default for WaveSample {
    fn default() -> Self {
        Self {
            unity_note: 60,
            fine_tune_cents: 0,
            attenuation: 0,
            options: 0,
            loops: Vec::new(),
        }
    }
}

/// One `wsmp` loop (`WLOOP`): type 0 = forward loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaveLoop {
    pub loop_type: u32,
    pub start: u32,
    pub length: u32,
}

/// One DLS instrument region (`rgnh` + optional `wsmp`/`wlnk`/articulations).
#[derive(Debug, Clone, PartialEq)]
pub struct DlsRegion {
    pub key_low: u16,
    pub key_high: u16,
    pub velocity_low: u16,
    pub velocity_high: u16,
    pub nonexclusive: bool,
    pub key_group: u16,
    /// Region-level `wsmp` override (wins wholesale over the wave's).
    pub sample: Option<WaveSample>,
    pub info: InfoTable,
    pub link_phase_master: bool,
    pub link_multi_channel: bool,
    pub link_phase_group: u16,
    pub link_channel: u32,
    /// Index into the wave pool table (`ptbl`-permuted, see `DlsFile`).
    pub wave_table_index: u32,
    pub connections: Vec<ArticulationConnection>,
}

/// One DLS instrument (`LIST 'ins '`).
#[derive(Debug, Clone, PartialEq)]
pub struct DlsInstrument {
    pub guid: Option<Guid>,
    pub info: InfoTable,
    pub bank: u32,
    pub patch: u32,
    pub regions: Vec<DlsRegion>,
    /// Instrument-level articulations (defaults overridden per-region by
    /// matching source/control/destination).
    pub connections: Vec<ArticulationConnection>,
}

/// One decoded wave-pool entry (mono frames at native rate).
#[derive(Debug, Clone, PartialEq)]
pub struct DlsWave {
    pub guid: Option<Guid>,
    pub info: InfoTable,
    /// WAVEFORMATEX `wFormatTag`: 1 = PCM, 2 = MS ADPCM.
    pub format: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub sample: WaveSample,
    /// Decoded mono `f32` frames in `-1.0..=1.0` (stereo waves are mixed
    /// down; DLS banks are mono in practice).
    pub samples: Vec<f32>,
}

/// A parsed DLS collection (`.dls`).
#[derive(Debug, Clone, PartialEq)]
pub struct DlsFile {
    pub guid: Option<Guid>,
    pub version: DmVersion,
    pub info: InfoTable,
    pub instruments: Vec<DlsInstrument>,
    /// `ptbl` permutation: `pool_table[i]` is the wave-pool index that
    /// region `wlnk.ulTableIndex == i` refers to. Identity when absent.
    pub pool_table: Vec<u32>,
    pub waves: Vec<DlsWave>,
}

fn parse_wave_sample(data: &[u8]) -> WaveSample {
    let mut r = Reader::new(data);
    let _cb_size = r.u32();
    let unity_note = r.u16();
    let fine_tune = r.i16();
    let attenuation = r.i32();
    let options = r.u32();
    let loop_count = r.u32();
    let mut loops = Vec::new();
    for _ in 0..loop_count.min(64) {
        let _size = r.u32();
        loops.push(WaveLoop {
            loop_type: r.u32(),
            start: r.u32(),
            length: r.u32(),
        });
    }
    WaveSample {
        unity_note,
        fine_tune_cents: fine_tune,
        attenuation,
        options,
        loops,
    }
}

fn parse_articulations(list: &RiffChunk) -> Vec<ArticulationConnection> {
    let mut out = Vec::new();
    for child in list.children() {
        if !(child.is("art1", None) || child.is("art2", None)) {
            continue;
        }
        let mut r = Reader::new(child.data);
        let _cb_size = r.u32();
        let count = r.u32();
        for _ in 0..count.min(4096) {
            if r.remaining() < 12 {
                break;
            }
            out.push(ArticulationConnection {
                source: r.u16(),
                control: r.u16(),
                destination: r.u16(),
                transform: r.u16(),
                scale: r.i32(),
            });
        }
    }
    out
}

fn parse_dls_region(list: &RiffChunk) -> DlsRegion {
    let mut region = DlsRegion {
        key_low: 0,
        key_high: 127,
        velocity_low: 0,
        velocity_high: 127,
        nonexclusive: false,
        key_group: 0,
        sample: None,
        info: InfoTable::default(),
        link_phase_master: false,
        link_multi_channel: false,
        link_phase_group: 0,
        link_channel: 0,
        wave_table_index: 0,
        connections: Vec::new(),
    };
    let mut level2_connections: Option<Vec<ArticulationConnection>> = None;
    for child in list.children() {
        if child.is("rgnh", None) {
            let mut r = Reader::new(child.data);
            region.key_low = r.u16();
            region.key_high = r.u16();
            region.velocity_low = r.u16();
            region.velocity_high = r.u16();
            region.nonexclusive = r.u16() & 1 != 0;
            region.key_group = r.u16();
        } else if child.is("wsmp", None) {
            region.sample = Some(parse_wave_sample(child.data));
        } else if child.is("LIST", Some("INFO")) {
            region.info = parse_info(&child);
        } else if child.is("wlnk", None) {
            let mut r = Reader::new(child.data);
            let options = r.u16();
            region.link_phase_master = options & 1 != 0;
            region.link_multi_channel = options & 2 != 0;
            region.link_phase_group = r.u16();
            region.link_channel = r.u32();
            region.wave_table_index = r.u32();
        } else if child.is("LIST", Some("lart")) {
            if level2_connections.is_none() {
                region.connections = parse_articulations(&child);
            }
        } else if child.is("LIST", Some("lar2")) {
            level2_connections = Some(parse_articulations(&child));
            region.connections = level2_connections.clone().unwrap();
        }
    }
    region
}

fn parse_dls_instrument(list: &RiffChunk) -> DlsInstrument {
    let mut inst = DlsInstrument {
        guid: None,
        info: InfoTable::default(),
        bank: 0,
        patch: 0,
        regions: Vec::new(),
        connections: Vec::new(),
    };
    let mut level2_connections: Option<Vec<ArticulationConnection>> = None;
    for child in list.children() {
        if child.is("insh", None) {
            let mut r = Reader::new(child.data);
            let _region_count = r.u32();
            inst.bank = r.u32();
            inst.patch = r.u32();
        } else if child.is("dlid", None) {
            inst.guid = Some(parse_guid_chunk(&child));
        } else if child.is("LIST", Some("INFO")) {
            inst.info = parse_info(&child);
        } else if child.is("LIST", Some("lrgn")) {
            for region_list in child.children() {
                if region_list.is("LIST", Some("rgn ")) || region_list.is("LIST", Some("rgn2")) {
                    inst.regions.push(parse_dls_region(&region_list));
                }
            }
        } else if child.is("LIST", Some("lart")) {
            if level2_connections.is_none() {
                inst.connections = parse_articulations(&child);
            }
        } else if child.is("LIST", Some("lar2")) {
            level2_connections = Some(parse_articulations(&child));
            inst.connections = level2_connections.clone().unwrap();
        }
    }
    inst
}

/// Decodes Microsoft ADPCM (DLS wave format 2) block data to mono frames.
/// Each block: per-channel 7-byte headers (predictor class u8, delta i16,
/// sample1 i16, sample2 i16), then 4-bit codes high-nibble-first,
/// frame-interleaved across channels. Prediction uses the two previous
/// samples with the WAVEfmt coefficient pair (>>8), sample = clamp(pred +
/// signed_code * delta). Coefficient pairs come from the fmt extra data
/// (standard MS pairs when absent).
fn decode_ms_adpcm(
    data: &[u8],
    channels: u16,
    block_align: usize,
    coeffs: &[(i16, i16); 7],
    blocks: usize,
) -> Vec<f32> {
    let channels = channels.max(1) as usize;
    let mut out: Vec<f32> = Vec::new();
    let mut block_start = 0usize;
    for _ in 0..blocks {
        if block_align == 0 || block_start + 7 * channels > data.len() {
            break;
        }
        let block_end = (block_start + block_align).min(data.len());
        // Per-channel header state.
        let mut c0 = vec![0i32; channels];
        let mut c1 = vec![0i32; channels];
        let mut delta = vec![0i32; channels];
        let mut history: Vec<Vec<i32>> = vec![Vec::new(); channels];
        for ch in 0..channels {
            let base = block_start + ch * 7;
            let predictor = data[base] as usize;
            let pair = if predictor < 7 {
                coeffs[predictor]
            } else {
                coeffs[0]
            };
            c0[ch] = pair.0 as i32;
            c1[ch] = pair.1 as i32;
            delta[ch] = i16::from_le_bytes([data[base + 1], data[base + 2]]) as i32;
            history[ch].push(i16::from_le_bytes([data[base + 3], data[base + 4]]) as i32);
            history[ch].push(i16::from_le_bytes([data[base + 5], data[base + 6]]) as i32);
        }
        // Nibble stream after the headers, consumed frame by frame.
        let mut nibbles: Vec<i32> = Vec::new();
        let mut pos = block_start + 7 * channels;
        while pos < block_end {
            nibbles.push((data[pos] >> 4) as i32);
            nibbles.push((data[pos] & 0x0F) as i32);
            pos += 1;
        }
        let mut ni = 0usize;
        while ni + channels <= nibbles.len() {
            for ch in 0..channels {
                let code = nibbles[ni + ch];
                let signed = if code >= 8 { code - 16 } else { code };
                let hist = &history[ch];
                let pred = (c0[ch] * hist[hist.len() - 1] + c1[ch] * hist[hist.len() - 2]) >> 8;
                let sample = (pred + signed * delta[ch]).clamp(-32768, 32767);
                history[ch].push(sample);
            }
            ni += channels;
        }
        let frames = history.iter().map(|h| h.len()).min().unwrap_or(0);
        let mut mix_acc = vec![0.0f32; frames];
        for hist in &history {
            for (i, &sample) in hist.iter().take(frames).enumerate() {
                mix_acc[i] += sample as f32 / 32768.0;
            }
        }
        out.extend(mix_acc.iter().map(|m| m / channels as f32));
        block_start = block_end;
    }
    out
}

fn parse_dls_wave(list: &RiffChunk) -> DlsWave {
    let mut wave = DlsWave {
        guid: None,
        info: InfoTable::default(),
        format: 0,
        channels: 1,
        sample_rate: 44100,
        bits_per_sample: 16,
        sample: WaveSample::default(),
        samples: Vec::new(),
    };
    let mut pcm: &[u8] = &[];
    let mut block_align = 0usize;
    let mut coeffs = [
        (256i16, 0i16),
        (512, -256),
        (0, 0),
        (192, 64),
        (240, 0),
        (460, -208),
        (392, -232),
    ];
    for child in list.children() {
        if child.is("LIST", Some("INFO")) {
            wave.info = parse_info(&child);
        } else if child.is("guid", None) {
            wave.guid = Some(parse_guid_chunk(&child));
        } else if child.is("data", None) {
            pcm = child.data;
        } else if child.is("wsmp", None) {
            wave.sample = parse_wave_sample(child.data);
        } else if child.is("fmt ", None) {
            let mut r = Reader::new(child.data);
            wave.format = r.u16();
            wave.channels = r.u16().max(1);
            wave.sample_rate = r.u32();
            let _avg = r.u32();
            block_align = r.u16() as usize;
            if wave.format == 1 {
                wave.bits_per_sample = r.u16();
            } else if wave.format == 2 {
                wave.bits_per_sample = r.u16();
                let coef_count = r.u16();
                let _samples_per_block = r.u16();
                if coef_count == 7 {
                    for slot in &mut coeffs {
                        slot.0 = r.i16();
                        slot.1 = r.i16();
                    }
                }
            }
        }
    }
    wave.samples = match wave.format {
        1 => {
            let ch = wave.channels.max(1) as usize;
            if wave.bits_per_sample == 8 {
                let mut frames = Vec::with_capacity(pcm.len() / ch);
                for frame in pcm.chunks_exact(ch) {
                    let mix: i32 = frame.iter().map(|&b| b as i32 - 128).sum();
                    frames.push(mix as f32 / (128.0 * ch as f32));
                }
                frames
            } else {
                let mut frames = Vec::with_capacity(pcm.len() / (2 * ch));
                for frame in pcm.chunks_exact(2 * ch) {
                    let mut mix = 0.0f32;
                    for c in 0..ch {
                        mix +=
                            i16::from_le_bytes([frame[2 * c], frame[2 * c + 1]]) as f32 / 32768.0;
                    }
                    frames.push(mix / ch as f32);
                }
                frames
            }
        }
        2 => {
            let blocks = pcm.len().checked_div(block_align).unwrap_or(1);
            decode_ms_adpcm(pcm, wave.channels, block_align.max(7), &coeffs, blocks)
        }
        _ => Vec::new(),
    };
    wave
}

impl DlsFile {
    /// Parses a DLS collection (`.dls`) from raw bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, SoundError> {
        let (form, body) = riff_root(bytes, ".dls")?;
        if &form != b"DLS " {
            return Err(SoundError::InvalidDmusic(format!(
                ".dls: expected RIFF form 'DLS ', got '{}'",
                String::from_utf8_lossy(&form)
            )));
        }
        let mut dls = DlsFile {
            guid: None,
            version: DmVersion::default(),
            info: InfoTable::default(),
            instruments: Vec::new(),
            pool_table: Vec::new(),
            waves: Vec::new(),
        };
        for child in riff_children(body) {
            if child.is("dlid", None) {
                dls.guid = Some(parse_guid_chunk(&child));
            } else if child.is("vers", None) {
                dls.version = parse_version(&child);
            } else if child.is("LIST", Some("INFO")) {
                dls.info = parse_info(&child);
            } else if child.is("ptbl", None) {
                let mut r = Reader::new(child.data);
                let _struct_size = r.u32();
                let count = r.u32();
                for _ in 0..count.min(1_000_000) {
                    dls.pool_table.push(r.u32());
                }
            } else if child.is("LIST", Some("lins")) {
                for inst_list in child.children() {
                    if inst_list.is("LIST", Some("ins ")) {
                        dls.instruments.push(parse_dls_instrument(&inst_list));
                    }
                }
            } else if child.is("LIST", Some("wvpl")) {
                for wave_list in child.children() {
                    if wave_list.is("LIST", Some("wave")) {
                        dls.waves.push(parse_dls_wave(&wave_list));
                    }
                }
            }
        }
        Ok(dls)
    }

    /// Resolves a wave-pool index through the `ptbl` permutation.
    pub fn wave_by_table_index(&self, table_index: u32) -> Option<&DlsWave> {
        let idx = if self.pool_table.is_empty() {
            table_index as usize
        } else {
            *self.pool_table.get(table_index as usize)? as usize
        };
        self.waves.get(idx)
    }

    /// Finds the instrument for a bank/patch pair: exact bank match first
    /// (so drum bank 128 does not alias melodic bank 0), then low-7-bit
    /// bank match (mirrors Wine's locale matching for writers that mask
    /// the drum bit). Within a pass, later definitions win.
    pub fn instrument(&self, bank: u32, patch: u32) -> Option<&DlsInstrument> {
        self.instruments
            .iter()
            .rev()
            .find(|i| i.patch == patch && i.bank == bank)
            .or_else(|| {
                self.instruments
                    .iter()
                    .rev()
                    .find(|i| i.patch == patch && (i.bank & 127) == (bank & 127))
            })
    }
}
