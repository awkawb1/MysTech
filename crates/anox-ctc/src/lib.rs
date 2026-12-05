//! Reader for Anachronox's proprietary `SMDL` model format (`.ctc` files).
//!
//! `.ctc` files live inside `MODELS.dat` (140 of them in the retail game,
//! plus one `.ctc_new` variant) and are a *different* model format from
//! `.md2` ([`anox_md2`]) entirely — used for Anachronox's main characters
//! (`npcs\*.ctc`, `stiletto\*.ctc`, `rho\*.ctc`, `grumpos\*.ctc`, ...) and
//! for "mystech"/particle-style effects. Unlike `.md2` (a lightly modified
//! Quake II format) and `.bsp` (byte-identical to Quake II), `SMDL` has no
//! public specification and no Quake II lineage at all — the layout below
//! was reverse-engineered from scratch by hex-inspecting the retail files,
//! exactly like `anox_adat`'s `ADAT` container was.
//!
//! # What's confirmed (verified against all 140 real `version == 11` files,
//! zero exceptions)
//!
//! ```text
//! [0..4)     magic: b"SMDL"
//! [4..8)     u32 LE  version_packed
//!              low 16 bits:  base version. 11 in 140/141 real files; one
//!                            file (`npcs\rowdy.ctc_new`) has 8 instead and
//!                            uses a different, unconfirmed header layout —
//!                            NOT supported by this crate (see below).
//!              high 16 bits: usually 0; occasionally a small nonzero value
//!                            (8, 18) or the classic MSVC debug-heap
//!                            "uninitialized memory" sentinel 0xCCCC. Opaque
//!                            — not needed to parse the rest of the file.
//! [8..12)    u32 LE  = 256, always (every real file). Meaning unconfirmed;
//!              possibly an internal struct-size/magic-number for the
//!              authoring tool. Checked, not otherwise used.
//! [12..16)   u32 LE  = 256, always. Same status as above.
//! [16..20)   u32 LE  opaque. Dominant value 1243532 in 109/141 files, with
//!              a handful of nearby values (1243384, 1243352) and, in one
//!              file, the literal MSVC debug sentinel 0xCCCCCCCC
//!              (3435973836). This is a leftover raw pointer/address from
//!              the exporter tool's process memory, not file content —
//!              non-deterministic, not meaningful, not exposed.
//! [20..24)   u32 LE  num_skins — see Skins section below. Confirmed
//!              against all 140 files: also duplicated at [56..60) and
//!              [60..64), always equal to this field (redundant storage,
//!              reason unconfirmed).
//! [24..76)   13 more u32 LE fields whose exact individual semantics were
//!              NOT pinned down (model complexity clearly correlates with
//!              several of them — likely vertex/face/bone/frame-ish
//!              counts — but no further structural proof was found).
//!              Exposed verbatim as [`CtcHeader::raw`] for forward use.
//!              Two of these ([36..40) and [68..72)) occasionally carry
//!              the same MSVC debug sentinel seen at [16..20), confirming
//!              they too can be left-uninitialized/opaque in some files.
//! [76..80)   u32 LE  = 144, always — the (constant) byte offset of the
//!              skins table below. Not separately exposed since it never
//!              varies.
//! [80..144)  [u32 LE; 16]  section_table — cumulative, ascending, absolute
//!              byte offsets into the file, each marking the *end* of one
//!              section. Confirmed invariants (all 140/140 files):
//!                section_table[0]  == 144 + 64 * num_skins  (end of skins table)
//!                section_table[15] == the file's total length, exactly  (EOF)
//!              The remaining middle entries were NOT individually decoded
//!              (see Payload below) — two of them (index 8 and index 13,
//!              i.e. absolute offsets 112 and 132) occasionally show the
//!              same MSVC debug sentinel as above and are known-unreliable;
//!              the rest look like genuine monotonic offsets but their
//!              section contents are unidentified.
//! [144..section_table[0])  Skins table: num_skins fixed 64-byte slots,
//!              each a NUL-terminated (NUL-padded) ASCII texture filename
//!              — identical in spirit to vanilla Quake II MD2's skin-name
//!              convention. This arrangement is what made `num_skins` and
//!              `section_table[0]` provable: for every file, regardless of
//!              its actual texture filename lengths, `section_table[0]`
//!              lands exactly on `144 + 64*num_skins`, never on the
//!              shorter "end of the actual string bytes" position.
//! [section_table[0]..EOF)  Payload — see "Payload sections" below. The
//!              16-entry section_table subdivides this further; most (not
//!              all) of those subdivisions are now understood at the
//!              count*stride level, though hardly any individual *field*
//!              inside a record has been decoded. Character `.ctc` files
//!              run multi-hundred-KB to 1.5MB+, vastly larger than the
//!              header+skins table, so the vast majority of file content
//!              lives here.
//! ```
//!
//! # Payload sections (confirmed across all 140 real `version == 11` files)
//!
//! The payload is a sequence of regions, each ending at one of
//! `section_table`'s 16 entries. Two entries are not reliable cumulative
//! offsets at all:
//!
//! - `section_table[8]` is **opaque / leftover uninitialized memory**, the
//!   same root cause as the header's pointer-like garbage field at
//!   `[16..20)`: its dominant value is the small constant `10` (115/140
//!   files), but the other files show pointer-magnitude values, and one
//!   file literally contains the MSVC debug-heap sentinel `0xCCCCCCCC`.
//!   Not a byte offset. The region that would otherwise be split at this
//!   entry is instead treated as one combined span from `section_table[7]`
//!   to `section_table[9]`.
//! - `section_table[11]` *is* a real, meaningful offset — proven by
//!   `section_table[12] - section_table[11]` matching `num_skins * 16`
//!   exactly in all 140 files — but it is positioned *before*
//!   `section_table[10]` in the file (confirmed: `section_table[11] <
//!   section_table[10]` in every single file). The table is evidently not
//!   required to be physically monotonic by index; entry 11 just marks the
//!   start of section 12's span and is not exposed as an independent
//!   region boundary.
//! - `section_table[14]` is unreliable in some files (observed `0`, which
//!   is impossible for a real cumulative offset, in the three character
//!   models checked by hand). The frame/tail split below is therefore
//!   computed arithmetically from confirmed counts rather than trusted
//!   from this table entry directly.
//!
//! With those two caveats, the confirmed regions (in file order) are:
//!
//! | region | span | size formula | confirmed how |
//! |---|---|---|---|
//! | skins | `[144, s0)` | `num_skins * 64` | existing invariant, 140/140 |
//! | `vertex_block_a` | `[s0, s1)` | `raw[5] * 24` | 140/140 |
//! | `vertex_block_b` | `[s1, s2)` | `raw[5] * 24` | 140/140 (parallel array, same count as `a`) |
//! | `section_c` | `[s2, s3)` | not decoded | only ~88% match to any single-field formula; exposed as raw bytes |
//! | `tri_block` | `[s3, s4)` | `raw[6] * 8` | 140/140 (`raw[6] == raw[17]` whenever `raw[17] != 0`) |
//! | `block_164` | `[s4, s5)` | `raw[11] * 164` | 140/140 |
//! | `stgw_chunk` | `[s5, s6)` | not decoded | starts with its own 4-byte magic `b"STGW"` in every file checked (5/5 sampled, including non-character props) — a nested sub-format with its own self-describing length, not explained by any outer-header count |
//! | `block_g` | `[s6, s7)` | `raw[10] * 24` | 140/140 |
//! | `section_h_i` | `[s7, s9)` (skips the opaque `s8`) | not decoded | best single-field match only 46/140; genuinely unexplained |
//! | `names_and_data` | `[s9, s10)` | not decoded | contains a short prefix of real NUL-terminated ASCII names (e.g. `stiletto\stiletto.ctc` has `1_Mouth_A`..`1_Mouth_I`, `1_MouthClosed`, `4_Expr_1`..`4_Expr_8`, matching Anachronox's known lip-sync/facial-expression tech referenced from `.mda`), followed by binary data that isn't further decoded. Size doesn't correlate with any header count — likely genuinely variable-length content, not a fixed-stride array. |
//! | `per_skin_extra` | `[s11, s12)` | `raw[4] * 16` | 140/140 (same count as `num_skins`; `s11` is the physically-reordered entry described above) |
//! | `bones` | `[s12, s13)` | `raw[15] * 28` | 140/140. See "`bones` record fields" below — two of its seven `u32`s are now decoded |
//! | `frames` | `[s13, frame_end)`, `frame_end = s13 + raw[7]*40` | `raw[7] * 40` | 140/140 by total-size arithmetic. **Tested and refuted**: despite 40 bytes being exactly vanilla MD2's `scale(12)+translate(12)+name[16]` frame-header size, a sample record's trailing 16 bytes do **not** contain a clean padded ASCII name (checked by hand on `stiletto\stiletto.ctc`) — so this is NOT simply reused MD2 frame-header layout, just a same-sized record of undecoded fields |
//! | `frame_tail` | `[frame_end, EOF)` | `raw[17] * 4` | 140/140; `frame_end + raw[17]*4 == section_table[15]` (file length) holds in every file, which is what makes `frame_end` trustworthy in place of the sometimes-bogus `section_table[14]` |
//!
//! Past the region boundaries above, two record-level internal layouts are
//! now decoded (`bones`, and `stgw_chunk` via [`CtcModel::vertex_weights`])
//! by cross-referencing against `vertex_block_a`'s own count and, for
//! `stgw_chunk`, an exact byte-for-byte structural parse validated across
//! the whole corpus (see below). The rest (`tri_block`, `block_164`,
//! `block_g`, `per_skin_extra`, `frames`, `section_h_i`, `names_and_data`)
//! remain undecoded at the individual-field level — see "What's NOT
//! confirmed" below for exactly which, plus a documented near-miss on
//! `section_c`.
//!
//! ## `bones` record fields (confirmed: 2 of 7 `u32`s, across 139/140 real
//! character files with a nonempty `bones` array)
//!
//! Each 28-byte `bones` record is 7 little-endian `u32`s. Interpreting the
//! first two as indices into this same file's `vertex_block_a` array and
//! checking `index < vertex_block_a.len()` holds for every bone record in
//! **139 of the 140 real character/NPC `.ctc` files with a nonempty
//! `bones` array** (51 files total have bones; see [`BoneRecord`]). In the
//! real data these two indices are usually close together (e.g.
//! `(353, 352)`, `(231, 232)`) — consistent with each bone being the
//! "stick" between two specific vertices of the base mesh, a simple
//! vertex-anchored skeleton rather than a hierarchical joint tree with its
//! own independent transform space. The one exception,
//! `fatima\fatima_holo.ctc`, has indices up to 343 against a
//! `vertex_block_a` of only 326 — plausibly a trimmed/"holographic" LOD
//! variant that still carries bone-index data sized for the base
//! `fatima.ctc` model's larger vertex set, not a counterexample to the
//! general rule.
//!
//! The remaining two `u32`s (bytes 8..16) were hypothesized to always be
//! zero from a small sample, but checking the full corpus refutes that:
//! many real files carry nonzero, non-repeating values there, including in
//! at least one file (`grumpos\boots.ctc`) the literal `0xCDCDCDCD`
//! pattern — MSVC's classic "uninitialized stack memory" debug-heap
//! sentinel (distinct from the `0xCCCCCCCC` *heap* sentinel seen elsewhere
//! in this format's header). This is the same root cause as the header's
//! known-opaque pointer-like fields: leftover exporter-tool memory, not
//! real content. Exposed as [`BoneRecord::reserved`] rather than hidden,
//! but not meaningful.
//!
//! The last three `u32`s (bytes 16..28) are plausible as three `f32`s by
//! magnitude (small-to-moderate values observed, e.g. `0.0005`, `0.57`,
//! `0.71` for one real bone) and are exposed as [`BoneRecord::unknown`],
//! but their exact semantic role (bone length? a blend/stretch parameter?
//! something else?) was not pinned down.
//!
//! ## `stgw_chunk` - fully decoded as a per-vertex blend-weight table
//! (confirmed: 140/140 real `version == 11` files)
//!
//! Past its 4-byte `"STGW"` magic, `stgw_chunk` is a sequence of exactly
//! `vertex_block_a.len()` entries, one per vertex, each shaped
//! `[count: u32][count * (bone_index: u32, weight: f32)]` - classic linear
//! blend-skinning weights, parsed greedily with **zero leftover bytes** at
//! the chunk's end, for *every single* `version == 11` `.ctc` file in the
//! retail game, no exceptions. Of the resulting entries, all but 11
//! individual vertices (spread across just 4 files -
//! `mystech\fount_coretube_a.ctc` and `_b.ctc` (1 each),
//! `mystech\hecomet.ctc` (6), `mystech\kor_disc.ctc` (2); every other file
//! has zero such vertices) have a nonempty weight list whose weights sum
//! to `1.0` within `f32` rounding error (deviation consistently on the
//! order of `3e-8`, about one `f32` ULP at this magnitude - not a
//! meaningfully different value; checking `(sum - 1.0).abs() < 1e-5` is
//! what this crate's tests and `examples/validate.rs` actually use, not
//! exact equality, since summing several independently-rounded `f32`
//! weights isn't exact even when the true value is 1.0). The 11
//! exceptions simply have `count == 0` - a vertex with no bone influence
//! at all (plausibly an unused/degenerate vertex in those models) - not a
//! parse failure or a counterexample to the weight-sum rule, which holds
//! with zero exceptions among the tens of thousands of *other* vertices
//! checked. `STGW` most plausibly abbreviates something like
//! "skeleton-to-geometry weights". [`CtcModel::vertex_weights`] exposes
//! this as `Some(Vec<Vec<BoneWeight>>)` for every file that parses (i.e.
//! every `version == 11` file); it would only be `None` if a future file
//! outside this corpus doesn't match the structure.
//!
//! `bone_index` above was checked only for a plausible range (no more
//! than 32 influences per vertex, each weight in `[0, 1.0001]`) - it was
//! *not* independently bound-checked against `bones.len()` or
//! `vertex_block_a.len()` in the shipped parser, because doing so turned
//! out to reject real files for no good reason: an earlier, more
//! conservative version of this check required `bone_index < bones.len()`,
//! which incorrectly rejected two real files that have zero `bones`
//! entirely - `mystech\hexaura_inner.ctc` and `_outer.ctc` - even though
//! their `stgw_chunk` parses and sums correctly under the looser check
//! this crate actually ships. So `bone_index`'s exact target (the `bones`
//! array vs. something else) remains unconfirmed - only the structural
//! parse and the weight-sum-to-1 invariant are.
//!
//! ## `section_c` — a documented near-miss, not a confirmed decode
//!
//! `section_c.len() == 2 * tri_block.len()` holds exactly for 107 of 140
//! real files (and the values, read as `u16` LE, fall in a plausible small
//! range — e.g. `0..363` for `stiletto.ctc` against its 364-entry
//! `vertex_block_a`, suggesting a per-triangle vertex/material/smoothing-
//! group index). The other 33 files are off by **exactly** `+2` bytes
//! (never any other amount), e.g. `grumpos\grumpos.ctc` has
//! `section_c.len() == 4052` against an expected `4050`. This precise,
//! constant discrepancy is a solid lead (a 1-entry/2-byte header, or an
//! extra trailing record present in some files but not others) but was not
//! resolved — documented here rather than guessed at further.
//!
//! `stgw_chunk`'s own bytes `4..8` (right after the `"STGW"` magic, before
//! the per-vertex entries) were seen as small integers like `2`, possibly
//! a version or stride field, but were not decoded — the per-vertex parse
//! above starts right after `stgw_chunk[4..8)` is consumed as part of the
//! first entry's own `count` field, so this doesn't affect that parse's
//! correctness, only whether those 4 bytes mean anything on their own.
//!
//! `section_h_i` and `names_and_data` (beyond its name-string prefix) were
//! not further decoded.
//!
//! # What's NOT confirmed / explicitly out of scope
//!
//! - The `version == 8` variant (`npcs\rowdy.ctc_new`, the only example of
//!   it in the retail data) uses a different header layout entirely — its
//!   skins table is not at a fixed byte 144, and this crate does not parse
//!   it. [`CtcModel::parse`] returns [`CtcError::UnsupportedVersion`] for it.
//! - `tri_block`, `block_164`, `block_g`, `per_skin_extra`, and `frames`:
//!   record size and count confirmed, no individual field decoded.
//! - `section_c` (see the documented near-miss above), `section_h_i`, and
//!   `names_and_data` (beyond its name-string prefix) have no confirmed
//!   internal structure at all, just confirmed byte ranges.
//! - Most of [`CtcHeader::raw`]'s unlabeled fields: real counts, but
//!   unconfirmed which count means what beyond the ones named above.
//! - A cross-reference against `anox-mda`'s decoded `$BONE`/`$ANIP`/`$MRPH`
//!   armor blobs (three real characters — `fatima`, `mystech\hexaura`, and
//!   `stiletto` — have both a `.ctc` and a `.mda` with these blobs) was
//!   attempted and did not transfer directly: `stiletto.mda`'s `$BONE`
//!   blob's `basemodel` is `models/stiletto/stiletto_dance.md2`, an
//!   **`.md2`**, not `stiletto.ctc` — so it's a separate head-attachment
//!   rig layered on the simpler MD2 vertex-animation path, not the same
//!   skeleton as the `.ctc` file of the same character name. Its internal
//!   structure (a leading 20-byte header whose first two `u32`s are
//!   opaque, `headtri` echoed at bytes 8..20, a `"HEAD"`-tagged 64-byte
//!   sub-record, then 594 further 64-byte records each starting with a
//!   constant `1.0f`) was explored but not tied to anything in this crate —
//!   recorded here only so a future attempt doesn't retread it.

use std::fmt;

const MAGIC: &[u8; 4] = b"SMDL";
const HEADER_LEN: usize = 144;
const SKIN_SLOT_LEN: usize = 64;
const SECTION_TABLE_OFFSET: usize = 80;
const SECTION_TABLE_LEN: usize = 16;
const SUPPORTED_VERSION: u16 = 11;

/// The fixed 144-byte `SMDL` header, with only the confirmed fields named.
#[derive(Debug, Clone)]
pub struct CtcHeader {
    /// Low 16 bits of the version field. Only `11` is supported by this crate.
    pub version: u16,
    /// High 16 bits of the version field. Opaque — see module docs.
    pub version_extra: u16,
    /// Number of 64-byte skin-name slots in the skins table.
    pub num_skins: u32,
    /// All 19 header `u32`s from byte offset 4 up to (not including) 76, in
    /// file order, for fields whose individual meaning is unconfirmed.
    /// Index 0 is `version_packed` (same value as `version`/`version_extra`
    /// combined), index 4 is `num_skins` (same as [`CtcHeader::num_skins`]).
    pub raw: [u32; 19],
}

/// A parsed `.ctc` (`SMDL`) model.
#[derive(Debug, Clone)]
pub struct CtcModel {
    pub header: CtcHeader,
    /// `num_skins` texture filenames, one per fixed 64-byte slot.
    pub skins: Vec<String>,
    /// The 16 cumulative section-end byte offsets at `[80..144)`. Entry 8
    /// is opaque/uninitialized and entry 11 is physically out of order —
    /// see module docs. Kept for reference; prefer [`CtcModel::sections`]
    /// for actually slicing the payload.
    pub section_table: [u32; SECTION_TABLE_LEN],
    /// Raw bytes from the end of the skins table to EOF, unsliced. Kept
    /// for backward compatibility / as an escape hatch; prefer
    /// [`CtcModel::sections`] for the subdivided view.
    pub payload: Vec<u8>,
    /// The payload subdivided into the regions confirmed in the module
    /// docs. Record-level fields within each array are NOT decoded.
    pub sections: CtcSections,
    /// `sections.stgw_chunk` parsed as a per-vertex blend-weight table -
    /// see the module docs' "`stgw_chunk` - fully decoded" section.
    /// `Some(weights)` with `weights.len() == sections.vertex_block_a.len()`
    /// for all 140/140 real `version == 11` files; `None` only if a
    /// future file outside this corpus doesn't match the structure
    /// (parse fails rather than guessing).
    pub vertex_weights: Option<Vec<Vec<BoneWeight>>>,
}

/// One `(bone_index, weight)` pair from a [`CtcModel::vertex_weights`] entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneWeight {
    pub bone_index: u32,
    pub weight: f32,
}

/// The `.ctc` payload subdivided into its confirmed regions. See the
/// module-level "Payload sections" table for how each was confirmed and
/// what, if anything, remains unknown about each one's internal layout.
#[derive(Debug, Clone)]
pub struct CtcSections {
    /// `[s0, s1)`, `raw[5]` records of 24 bytes each. Internal field
    /// layout not decoded.
    pub vertex_block_a: Vec<[u8; 24]>,
    /// `[s1, s2)`, `raw[5]` records of 24 bytes each — parallel to
    /// `vertex_block_a` (same count, same stride, different bytes).
    pub vertex_block_b: Vec<[u8; 24]>,
    /// `[s2, s3)`, raw bytes. No count/stride formula confirmed.
    pub section_c: Vec<u8>,
    /// `[s3, s4)`, `raw[6]` records of 8 bytes each.
    pub tri_block: Vec<[u8; 8]>,
    /// `[s4, s5)`, `raw[11]` records of 164 bytes each.
    pub block_164: Vec<[u8; 164]>,
    /// `[s5, s6)`, raw bytes. Starts with its own `b"STGW"` magic in every
    /// file sampled; a nested, self-describing sub-format not decoded
    /// further.
    pub stgw_chunk: Vec<u8>,
    /// `[s6, s7)`, `raw[10]` records of 24 bytes each.
    pub block_g: Vec<[u8; 24]>,
    /// `[s7, s9)` — spans what would be sections 8 and 9, since
    /// `section_table[8]` is opaque/uninitialized, not a real offset. No
    /// count/stride formula confirmed.
    pub section_h_i: Vec<u8>,
    /// `[s9, s10)`, raw bytes. Contains a short prefix of real
    /// NUL-terminated ASCII names (facial-expression/lip-sync presets in
    /// every character model sampled) followed by undecoded binary data.
    pub names_and_data: Vec<u8>,
    /// `[s11, s12)`, `raw[4]` (== `num_skins`) records of 16 bytes each.
    pub per_skin_extra: Vec<[u8; 16]>,
    /// `[s12, s13)`, `raw[15]` records of 28 bytes each. Empty for
    /// simple props/effects; a plausible bone count for every named
    /// character/NPC model sampled. See [`BoneRecord`] for which fields
    /// are decoded.
    pub bones: Vec<BoneRecord>,
    /// `[s13, frame_end)`, `raw[7]` records of 40 bytes each.
    /// `frame_end = s13 + raw[7]*40` is computed, not read from
    /// `section_table[14]` (sometimes bogus — see module docs). Despite
    /// matching vanilla MD2's frame-header size, a sample record's last
    /// 16 bytes do not look like a padded ASCII name, so the MD2
    /// frame-header hypothesis is refuted, not confirmed.
    pub frames: Vec<[u8; 40]>,
    /// `[frame_end, EOF)`, `raw[17]` records of 4 bytes each.
    pub frame_tail: Vec<[u8; 4]>,
}

/// One decoded 28-byte `bones` record. See the module docs' "`bones`
/// record fields" section for exactly how each field was (or wasn't)
/// confirmed.
#[derive(Debug, Clone, Copy)]
pub struct BoneRecord {
    /// First vertex-index field (bytes 0..4). Confirmed `< vertex_block_a.len()`
    /// for 139/140 real files with nonempty `bones` — see module docs.
    pub vertex_a: u32,
    /// Second vertex-index field (bytes 4..8). Same confirmation as `vertex_a`.
    pub vertex_b: u32,
    /// Bytes 8..16. Hypothesized to always be zero from a small sample;
    /// refuted on the full corpus — many real files carry nonzero,
    /// non-repeating (including known debug-sentinel) values here. Opaque.
    pub reserved: [u8; 8],
    /// Bytes 16..28 as three `f32`s. Plausible by magnitude, but their
    /// semantic meaning was not confirmed.
    pub unknown: [f32; 3],
}

impl BoneRecord {
    fn from_bytes(b: &[u8; 28]) -> Self {
        let mut reserved = [0u8; 8];
        reserved.copy_from_slice(&b[8..16]);
        let unknown = [
            f32::from_le_bytes(b[16..20].try_into().unwrap()),
            f32::from_le_bytes(b[20..24].try_into().unwrap()),
            f32::from_le_bytes(b[24..28].try_into().unwrap()),
        ];
        BoneRecord {
            vertex_a: read_u32_le(b, 0),
            vertex_b: read_u32_le(b, 4),
            reserved,
            unknown,
        }
    }
}

#[derive(Debug)]
pub enum CtcError {
    TooShort,
    BadMagic,
    UnsupportedVersion(u16),
    /// A confirmed invariant (skins-table end offset, or EOF offset) didn't
    /// hold — this file doesn't match the reverse-engineered structure.
    InvariantViolation(&'static str),
    /// A confirmed region's byte range fell outside the file, or a region
    /// boundary went backwards. Distinct from `InvariantViolation` because
    /// this can only happen for the *secondary* sections layered on top of
    /// the core container parse, which always succeeds on its own.
    SectionOutOfBounds(&'static str),
}

impl fmt::Display for CtcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CtcError::TooShort => write!(f, "file too short to contain an SMDL header"),
            CtcError::BadMagic => write!(f, "not an SMDL file (bad magic)"),
            CtcError::UnsupportedVersion(v) => {
                write!(f, "unsupported SMDL version {v} (only version 11 is parsed)")
            }
            CtcError::InvariantViolation(msg) => write!(f, "SMDL structure invariant violated: {msg}"),
            CtcError::SectionOutOfBounds(msg) => write!(f, "SMDL section out of bounds: {msg}"),
        }
    }
}

impl std::error::Error for CtcError {}

fn read_u32_le(buf: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(buf[offset..offset + 4].try_into().unwrap())
}

/// Slices `data[start..end)` and errors (rather than panicking) if the
/// range is backwards or out of bounds — secondary sections are not as
/// rock-solid-confirmed as the core container, so malformed-looking real
/// files should surface as a reportable error, not a crash.
fn slice_range<'a>(data: &'a [u8], start: usize, end: usize, what: &'static str) -> Result<&'a [u8], CtcError> {
    if end < start || end > data.len() {
        return Err(CtcError::SectionOutOfBounds(what));
    }
    Ok(&data[start..end])
}

/// Splits a byte slice into fixed-size records, erroring if its length
/// isn't an exact multiple of `N` or doesn't match `count`.
fn as_records<const N: usize>(bytes: &[u8], count: usize, what: &'static str) -> Result<Vec<[u8; N]>, CtcError> {
    if bytes.len() != count * N {
        return Err(CtcError::SectionOutOfBounds(what));
    }
    Ok(bytes.chunks_exact(N).map(|c| c.try_into().unwrap()).collect())
}

impl CtcModel {
    /// Parses a `.ctc` file's bytes (already extracted from `MODELS.dat`
    /// via `anox-adat`).
    pub fn parse(data: &[u8]) -> Result<Self, CtcError> {
        if data.len() < HEADER_LEN {
            return Err(CtcError::TooShort);
        }
        if &data[0..4] != MAGIC {
            return Err(CtcError::BadMagic);
        }

        let version_packed = read_u32_le(data, 4);
        let version = (version_packed & 0xFFFF) as u16;
        let version_extra = (version_packed >> 16) as u16;
        if version != SUPPORTED_VERSION {
            return Err(CtcError::UnsupportedVersion(version));
        }

        let mut raw = [0u32; 19];
        for (i, slot) in raw.iter_mut().enumerate() {
            *slot = read_u32_le(data, 4 + i * 4);
        }
        let num_skins = raw[4];

        let mut section_table = [0u32; SECTION_TABLE_LEN];
        for (i, slot) in section_table.iter_mut().enumerate() {
            *slot = read_u32_le(data, SECTION_TABLE_OFFSET + i * 4);
        }

        let skins_table_end = 144 + 64 * num_skins;
        if section_table[0] != skins_table_end {
            return Err(CtcError::InvariantViolation(
                "section_table[0] != 144 + 64*num_skins",
            ));
        }
        if section_table[15] as usize != data.len() {
            return Err(CtcError::InvariantViolation("section_table[15] != file length"));
        }

        let mut skins = Vec::with_capacity(num_skins as usize);
        for i in 0..num_skins as usize {
            let start = HEADER_LEN + i * SKIN_SLOT_LEN;
            let slot = &data[start..start + SKIN_SLOT_LEN];
            let nul = slot.iter().position(|&b| b == 0).unwrap_or(SKIN_SLOT_LEN);
            skins.push(String::from_utf8_lossy(&slot[..nul]).into_owned());
        }

        let payload = data[skins_table_end as usize..].to_vec();

        let sections = parse_sections(data, &raw, &section_table)?;
        let vertex_weights = parse_vertex_weights(&sections.stgw_chunk, sections.vertex_block_a.len());

        Ok(Self {
            header: CtcHeader { version, version_extra, num_skins, raw },
            skins,
            section_table,
            payload,
            sections,
            vertex_weights,
        })
    }
}

/// Attempts the `stgw_chunk` per-vertex blend-weight parse described in the
/// module docs. Returns `None` (rather than guessing) if the chunk doesn't
/// start with `"STGW"`, if any entry's `count`/`weight` look implausible,
/// or if the parse doesn't consume the chunk exactly - matches all
/// 140/140 real `version == 11` files; see the module docs.
fn parse_vertex_weights(stgw_chunk: &[u8], expected_entries: usize) -> Option<Vec<Vec<BoneWeight>>> {
    if !stgw_chunk.starts_with(b"STGW") {
        return None;
    }
    let body = &stgw_chunk[4..];
    let mut pos = 0usize;
    let mut entries = Vec::new();

    while pos < body.len() {
        if pos + 4 > body.len() {
            return None;
        }
        let count = read_u32_le(body, pos) as usize;
        if count > 32 {
            return None; // not a plausible per-vertex influence count
        }
        pos += 4;

        let mut weights = Vec::with_capacity(count);
        for _ in 0..count {
            if pos + 8 > body.len() {
                return None;
            }
            let bone_index = read_u32_le(body, pos);
            let weight = f32::from_le_bytes(body[pos + 4..pos + 8].try_into().unwrap());
            if !(0.0..=1.0001).contains(&weight) {
                return None;
            }
            weights.push(BoneWeight { bone_index, weight });
            pos += 8;
        }
        entries.push(weights);
    }

    if pos != body.len() || entries.len() != expected_entries {
        return None;
    }
    Some(entries)
}

fn parse_sections(data: &[u8], raw: &[u32; 19], st: &[u32; SECTION_TABLE_LEN]) -> Result<CtcSections, CtcError> {
    let s = |i: usize| st[i] as usize;
    let r = |i: usize| raw[i] as usize;

    let vertex_block_a = as_records(slice_range(data, s(0), s(1), "vertex_block_a")?, r(5), "vertex_block_a")?;
    let vertex_block_b = as_records(slice_range(data, s(1), s(2), "vertex_block_b")?, r(5), "vertex_block_b")?;
    let section_c = slice_range(data, s(2), s(3), "section_c")?.to_vec();
    let tri_block = as_records(slice_range(data, s(3), s(4), "tri_block")?, r(6), "tri_block")?;
    let block_164 = as_records(slice_range(data, s(4), s(5), "block_164")?, r(11), "block_164")?;
    let stgw_chunk = slice_range(data, s(5), s(6), "stgw_chunk")?.to_vec();
    let block_g = as_records(slice_range(data, s(6), s(7), "block_g")?, r(10), "block_g")?;
    // section_table[8] is opaque/uninitialized (see module docs) - skip it
    // entirely and span straight from entry 7 to entry 9.
    let section_h_i = slice_range(data, s(7), s(9), "section_h_i")?.to_vec();
    let names_and_data = slice_range(data, s(9), s(10), "names_and_data")?.to_vec();
    // section_table[11] is a real offset but physically precedes entry 10
    // (see module docs) - it's only used as this section's start, not
    // exposed as an independent boundary.
    let per_skin_extra = as_records(slice_range(data, s(11), s(12), "per_skin_extra")?, r(4), "per_skin_extra")?;
    let bones: Vec<[u8; 28]> = as_records(slice_range(data, s(12), s(13), "bones")?, r(15), "bones")?;
    let bones: Vec<BoneRecord> = bones.iter().map(BoneRecord::from_bytes).collect();

    // section_table[14] is sometimes bogus (observed 0), so the
    // frames/frame_tail split is computed from confirmed counts instead
    // of read from the table, then cross-checked against the file length
    // (== section_table[15], already validated above).
    let frame_end = s(13) + r(7) * 40;
    let frames = as_records(slice_range(data, s(13), frame_end, "frames")?, r(7), "frames")?;
    let frame_tail_len = r(17) * 4;
    if frame_end + frame_tail_len != data.len() {
        return Err(CtcError::InvariantViolation("s13 + raw[7]*40 + raw[17]*4 != file length"));
    }
    let frame_tail = as_records(slice_range(data, frame_end, data.len(), "frame_tail")?, r(17), "frame_tail")?;

    Ok(CtcSections {
        vertex_block_a,
        vertex_block_b,
        section_c,
        tri_block,
        block_164,
        stgw_chunk,
        block_g,
        section_h_i,
        names_and_data,
        per_skin_extra,
        bones,
        frames,
        frame_tail,
    })
}
