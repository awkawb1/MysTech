//! Parser for Anachronox's `.mda` format (138 real files, all inside
//! `MODELS.dat`).
//!
//! This is a small nested-block scripting language layered on top of an
//! `.md2` base model, used for two purposes observed in the real corpus:
//! attaching a separate head mesh at fixed vertex indices for close-up
//! dialogue rendering (`basemodel`/`headtri`), and defining alternate
//! skin "profiles" - e.g. a damaged/hurt look, or a seasonal palette
//! swap - as a tree of `profile { skin { pass { ... } } }` blocks, very
//! much in the spirit of Quake III's `.shader` scripts.
//!
//! The grammar below was confirmed by reading every one of the 138 real
//! `.mda` files (not just the single sample originally spotted), via
//! `examples/validate.rs` against a live `MODELS.dat`.
//!
//! # Lexical structure
//!
//! - First non-empty line must be exactly `MDA1` (the `\r\n` line ending
//!   is not part of the magic).
//! - `#` starts a line comment (observed only as whole-line comments in
//!   the corpus).
//! - Blank lines are ignored anywhere.
//! - A line's first whitespace-separated token is a *keyword*. If that
//!   token itself contains a literal `=` (the single exception,
//!   `basemodel=models/boots/boots.md2`, vs. every other file's
//!   space-separated `basemodel models/...`), the keyword is the part
//!   before `=` and the part after becomes the first argument - i.e.
//!   `key=value` and `key value` are accepted interchangeably.
//! - Remaining tokens on the line are *arguments*, tokenized with
//!   `"..."`-aware whitespace splitting: a double-quoted span (which may
//!   contain spaces, slashes, or backslashes - backslash is a literal
//!   path separator here, not an escape character) is one argument with
//!   the quotes stripped; everything else splits on whitespace runs.
//! - If a keyword's own line is immediately followed (skipping blank/
//!   comment lines) by a line that is exactly `{`, that keyword opens a
//!   block: all statements up to the matching `}` become its `body`.
//!   Braces are always on their own line in the real corpus - `name {`
//!   on one line was never observed.
//!
//! # Grammar (every keyword found across all 138 real files)
//!
//! - `basemodel <path>` - top-level, present in 137/138 files (missing
//!   only in the one `$TEST`-blob outlier, see below). Path to the base
//!   `.md2` this attachment data applies to.
//! - `headtri <v0> <v1> <v2>` - top-level, present in 52/138 files.
//!   Three decimal vertex indices on the base model's first frame,
//!   presumably the attachment triangle for a separate head mesh.
//! - `profile [NAME]` `{ ... }` - a named (bare identifier, e.g. `HURT`,
//!   `LABC`) or anonymous skin-profile block. Body statements seen:
//!   `evaluate "<expr>"` (a game-state condition string gating this
//!   profile/skin, e.g. `"mystech_active==1"`) and one or more `skin`
//!   blocks.
//! - `skin` `{ ... }` - a set of texture passes; body is one or more
//!   `pass` blocks.
//! - `pass` `{ ... }` - body is a flat list of directives, every one of
//!   which was observed with exactly these keyword/argument shapes:
//!   - `map <path>` / `clampmap <path>` (path bare or quoted)
//!   - `blendmode <add|multiply|none|normal>`
//!   - `cull <back|front|disable>`
//!   - `alphafunc <ge128|gt0|lt128>`
//!   - `rgbgen <ambient|diffusezero|identity|...>`
//!   - `depthfunc <equal|less>`
//!   - `depthwrite <0|1>`
//!   - `uvgen <sphere|...>`
//!   - `uvmod scroll <dx> <dy>` (floats, e.g. `-.008`, `0.25`)
//!   - `sort <blend|opaque>`
//!
//!   This parser does not hardcode that directive vocabulary: every
//!   statement (block or leaf) is captured generically as a
//!   [`Statement`] with a `name` and raw string `args`, so an
//!   unrecognized future directive still parses instead of erroring.
//!
//! # Encoded/"armored" binary blobs
//!
//! 54 of the 138 real files (not just the one originally spotted) embed
//! one or more binary blobs instead of, or alongside, plaintext
//! `profile` blocks - preceded by a comment reading "ABSOLUTELY do not
//! modify the following! It is binary data used by Anachronox." Each
//! blob is a line shaped like `$MARKER:AAAAAAAA:BBBBBBBB:CCCCCCCC`
//! (three 8-hex-digit fields) followed by one or more `&`-prefixed
//! lines of armored text. Four markers occur in the real corpus:
//! `$ANIP` (53 files), `$BONE` (50), `$MRPH` (49), and `$TEST` (1 - the
//! original sample, `boots\boots.mda`). These are plausibly per-bone
//! animation-pose, skeleton, and morph-target data for the (much more
//! common, 54/138 files) skeletal character rig used for close-up
//! dialogue rendering - as opposed to the plaintext-`profile`-only
//! files, which use the simpler flat `.md2` vertex-animation rig.
//!
//! ## The armor encoding (confirmed)
//!
//! Stripping the leading `&` and line breaks from every armor line and
//! concatenating them gives a text string using a **64-symbol
//! alphabet**: `0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz./`
//! (digits, then uppercase, then lowercase, then `.` and `/` - i.e.
//! plain base64 with the digits moved to the front of the alphabet
//! instead of standard base64's `A...Za...z0...9+/` ordering). Each
//! group of 4 characters decodes to 3 bytes exactly like standard
//! base64 (6 bits/char, MSB-first). This was confirmed two ways:
//!
//! 1. **Arithmetic**: the `BBBBBBBB` field is *always* exactly
//!    `3 * (armor character count / 4)` - i.e. it is precisely the
//!    decoded byte length, and in every real instance checked it is a
//!    multiple of 3, so the armor text is always an exact multiple of 4
//!    characters with no padding character needed. (`AAAAAAAA` is a
//!    second, smaller size whose exact meaning was not pinned down -
//!    its relationship to `BBBBBBBB` varies per instance, e.g. two real
//!    `$BONE` blobs differ by 0 bytes and 16 bytes respectively, ruling
//!    out both "fixed per-marker header size" and "simple round-up
//!    padding" as explanations. Not needed to recover the raw bytes.)
//! 2. **Content cross-check**: decoding the `$BONE` blob in
//!    `newface\boots\boots.mda` with this alphabet gives bytes 8..12
//!    and 12..16 as little-endian `u32`s `677` and `623` - which are
//!    exactly the file's own plaintext `headtri 677 623 624` values
//!    (first two of three). This is essentially impossible by chance
//!    and confirms both the alphabet and that this data is raw
//!    (uncompressed), not a zlib/deflate stream - deflated bytes
//!    wouldn't reproduce an unrelated plaintext value verbatim at a
//!    fixed offset.
//!
//! [`MdaFile::encoded_blobs`] exposes every blob as a structured
//! [`EncodedBlob`] (marker name, unpadded payload length `field_a`,
//! armor-decoded byte length `encoded_len`, checksum, and raw armor
//! text), with [`EncodedBlob::decode`] performing the armor decode.
//!
//! ## Decoded binary blob layouts (100% validated across all 138 retail files)
//!
//! Across all 138 retail `.mda` files in `MODELS.dat`, every production
//! binary blob (`53/53 $ANIP`, `50/50 $BONE`, `49/49 $MRPH`) decodes
//! cleanly using `field_a` as the exact unpadded payload length (trimmed
//! from the 3-byte-multiple `encoded_len` armor buffer). All three share
//! an 8-byte prefix `[checksum: u32, md2_stamp: u32]`:
//!
//! - **`$ANIP` ([`AnipBlob`], 53/53)**: named animation sequence index
//!   into the `.md2` frame array:
//!   - `bytes[8..12]`: `count: u32`
//!   - `bytes[12 .. 12 + count * 20]`: `count` × 20-byte [`AnipSequence`]
//!     records: `[name: [u8; 8], variant: [u8; 4], start_frame: u32,
//!     frame_count: u32]` (e.g. `"amb"` / `"a"`, frames `0..30`;
//!     `"climb"` / `"a"`, frames `30..42`), followed by one 20-byte
//!     uninitialized MSVC `0xCD` slack record (`12 + (count + 1) * 20 ==
//!     field_a` on all 53 files).
//! - **`$BONE` ([`BoneBlob`], 50/50)**: per-`.md2`-frame rigid `HEAD`
//!   coordinate frame derived from `headtri`:
//!   - `bytes[8..20]`: `head_tris: [u32; 3]` — **triangle indices** into
//!     the `.md2` mesh (confirmed `< num_tris` on 52/52 retail `.mda`
//!     files with `headtri`, e.g. nose + left crown + right crown
//!     triangles on `newface\boots\model\boots.md2`), NOT vertex indices
//!     and NOT a separate head mesh.
//!   - `bytes[20..24]`: 4-byte ASCII bone tag (`"HEAD"` on all 50 files).
//!   - `bytes[24 .. 24 + num_frames * 64]`: one 4×4 row-vector matrix
//!     ([`BoneFrame`]) per `.md2` animation frame (`row 3` = centroid of
//!     the three `headtri` triangle centers; `rows 0..3` = uniformly
//!     scaled orthogonal basis with `row 0 = (c1 - c0) / 2`).
//!   - Note: `stiletto\stiletto.mda` (an older dev copy pointing at
//!     455-frame `stiletto_dance.md2`) retains a 598-frame `$BONE` from
//!     `newface\stiletto\model\stiletto.md2` (`num_frames = 598`).
//! - **`$MRPH` ([`MorphBlob`], 49/49)**: per-vertex facial/lip-sync morph
//!   deltas stored in `HEAD`-bone local space:
//!   - `bytes[8..12]`: 4-byte ASCII bone tag (`"HEAD"` on all 49 files).
//!   - `bytes[12..16]`: `count: u32` (typically `19`: rest `"-000"`,
//!     mouth shapes `"mp01"`–`"mp09"`, facial expressions `"ex01"`–`"ex08"`).
//!   - `bytes[16 .. 16 + count * 12]`: directory of `[tag: [u8; 4],
//!     data_offset: u32, num_verts: u32]`.
//!   - At each `data_offset`: `num_verts` × 16-byte [`MorphDelta`]
//!     records `[vertex_index: u32, delta_local: [f32; 3]]`.
//!   - At runtime ([`MdaFile::apply_morph`]), for animation frame `f`,
//!     each `delta_local` is transformed by row-vector multiplication
//!     `delta_world = dx * row0 + dy * row1 + dz * row2` using
//!     `$BONE.frames[f]` and added onto `vertices[vertex_index]` scaled
//!     by `weight` — enabling lip-sync and facial expressions on any
//!     baked `.md2` body animation regardless of head rotation.
//!
//! ## The one file that still doesn't decode: `boots\boots.mda`
//!
//! The original `$TEST` sample contains one character (`[`, at a fixed
//! position) that is not in the confirmed 64-symbol alphabet. This was
//! checked against real extraction (not a bug in this project's
//! `ADAT` reader, which round-trips 100% of the real corpus
//! byte-for-byte) and against all 64 possible substitutions for that
//! position (none produce recognizably-structured output). Given the
//! marker is literally named `TEST` and is the *only* one of 153 real
//! blobs with an out-of-alphabet character, it is leftover dev/test
//! data rather than a decoder gap; `decode()` reports it as
//! [`ArmorError::InvalidChar`].

use std::fmt;

/// One parsed statement: a keyword, its raw string arguments, and - if
/// the keyword opened a `{ ... }` block - its nested body statements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub name: String,
    pub args: Vec<String>,
    pub body: Vec<Statement>,
}

/// A parsed `.mda` file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MdaFile {
    /// From the top-level `basemodel <path>` statement, if present.
    pub basemodel: Option<String>,
    /// From the top-level `headtri <a> <b> <c>` statement, if present.
    pub headtri: Option<[u32; 3]>,
    /// All top-level statements in file order, including `basemodel`,
    /// `headtri`, and any `profile { ... }` blocks. Provided alongside
    /// the convenience fields above so nothing in the plaintext grammar
    /// is lost.
    pub statements: Vec<Statement>,
    /// Every `$MARKER:...` armored binary blob found in the file, in
    /// file order. See the module docs for the armor encoding.
    pub encoded_blobs: Vec<EncodedBlob>,
}

/// One `$MARKER:AAAAAAAA:BBBBBBBB:CCCCCCCC` armored binary blob. See
/// the module docs for what's confirmed about these fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedBlob {
    /// The marker name, e.g. `"BONE"`, `"ANIP"`, `"MRPH"`, `"TEST"`.
    pub marker: String,
    /// The `AAAAAAAA` header field: exact unpadded byte length of the
    /// decoded binary payload inside the 3-byte-multiple armor buffer.
    pub field_a: u32,
    /// The `BBBBBBBB` header field: confirmed to equal exactly the
    /// number of raw bytes the armor text decodes to.
    pub encoded_len: u32,
    /// The `CCCCCCCC` header field. Likely a checksum; algorithm
    /// unconfirmed (not needed to decode the blob).
    pub checksum: u32,
    /// The raw armor text: every `&`-prefixed line's content, with the
    /// leading `&` and line breaks stripped, concatenated in order.
    pub armor: String,
}

/// 64-symbol alphabet used by the armor encoding: digits, then
/// uppercase, then lowercase, then `.` and `/`. See module docs.
const ARMOR_ALPHABET: &[u8; 64] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz./";

/// Errors from [`EncodedBlob::decode`].
#[derive(Debug)]
pub enum ArmorError {
    /// The armor text's length isn't a multiple of 4 characters.
    BadLength(usize),
    /// A character at the given byte offset (into the armor text) is
    /// not in [`ARMOR_ALPHABET`].
    InvalidChar { offset: usize, char: char },
    /// Decoded successfully, but the byte count didn't match
    /// [`EncodedBlob::encoded_len`].
    LengthMismatch { expected: u32, actual: usize },
}

impl fmt::Display for ArmorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArmorError::BadLength(len) => {
                write!(f, "armor text length {len} is not a multiple of 4")
            }
            ArmorError::InvalidChar { offset, char } => {
                write!(f, "invalid armor character '{char}' at offset {offset}")
            }
            ArmorError::LengthMismatch { expected, actual } => write!(
                f,
                "decoded {actual} bytes but encoded_len declares {expected}"
            ),
        }
    }
}

impl std::error::Error for ArmorError {}

fn armor_value(c: char) -> Option<u8> {
    ARMOR_ALPHABET
        .iter()
        .position(|&a| a as char == c)
        .map(|p| p as u8)
}

impl EncodedBlob {
    /// Decodes [`Self::armor`] to raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>, ArmorError> {
        let chars: Vec<char> = self.armor.chars().collect();
        if !chars.len().is_multiple_of(4) {
            return Err(ArmorError::BadLength(chars.len()));
        }

        let mut out = Vec::with_capacity(chars.len() / 4 * 3);
        for (group_idx, group) in chars.chunks(4).enumerate() {
            let mut vals = [0u8; 4];
            for (i, &c) in group.iter().enumerate() {
                vals[i] = armor_value(c).ok_or(ArmorError::InvalidChar {
                    offset: group_idx * 4 + i,
                    char: c,
                })?;
            }
            let n = (vals[0] as u32) << 18
                | (vals[1] as u32) << 12
                | (vals[2] as u32) << 6
                | (vals[3] as u32);
            out.push((n >> 16) as u8);
            out.push((n >> 8) as u8);
            out.push(n as u8);
        }

        if out.len() != self.encoded_len as usize {
            return Err(ArmorError::LengthMismatch {
                expected: self.encoded_len,
                actual: out.len(),
            });
        }
        Ok(out)
    }

    /// Decodes the armor and trims the trailing padding bytes to the exact
    /// unpadded payload length declared by [`Self::field_a`].
    pub fn decode_payload(&self) -> Result<Vec<u8>, ArmorError> {
        let mut raw = self.decode()?;
        let len = (self.field_a as usize).min(raw.len());
        raw.truncate(len);
        Ok(raw)
    }
}

/// Errors returned while decoding structured `$ANIP`, `$BONE`, or `$MRPH`
/// binary blob payloads.
#[derive(Debug)]
pub enum BlobParseError {
    Armor(ArmorError),
    Truncated {
        expected_min: usize,
        actual: usize,
    },
    UnexpectedMarker {
        expected: &'static str,
        actual: String,
    },
    BadLayout(String),
}

impl fmt::Display for BlobParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Armor(e) => write!(f, "armor decode error: {e}"),
            Self::Truncated {
                expected_min,
                actual,
            } => {
                write!(
                    f,
                    "blob payload truncated: need at least {expected_min} bytes, got {actual}"
                )
            }
            Self::UnexpectedMarker { expected, actual } => {
                write!(f, "expected ${expected} blob, got ${actual}")
            }
            Self::BadLayout(msg) => write!(f, "invalid blob layout: {msg}"),
        }
    }
}

impl std::error::Error for BlobParseError {}

impl From<ArmorError> for BlobParseError {
    fn from(e: ArmorError) -> Self {
        Self::Armor(e)
    }
}

fn read_u32_le(bytes: &[u8], off: usize) -> Result<u32, BlobParseError> {
    let slice: [u8; 4] = bytes
        .get(off..off + 4)
        .ok_or(BlobParseError::Truncated {
            expected_min: off + 4,
            actual: bytes.len(),
        })?
        .try_into()
        .unwrap();
    Ok(u32::from_le_bytes(slice))
}

fn read_f32_le(bytes: &[u8], off: usize) -> Result<f32, BlobParseError> {
    let slice: [u8; 4] = bytes
        .get(off..off + 4)
        .ok_or(BlobParseError::Truncated {
            expected_min: off + 4,
            actual: bytes.len(),
        })?
        .try_into()
        .unwrap();
    Ok(f32::from_le_bytes(slice))
}

fn read_cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

/// One named `.md2` animation sequence entry from an `$ANIP` blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnipSequence {
    pub name: String,
    pub variant: String,
    pub start_frame: u32,
    pub frame_count: u32,
}

/// Decoded `$ANIP` animation-index blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnipBlob {
    pub checksum: u32,
    pub md2_stamp: u32,
    pub sequences: Vec<AnipSequence>,
}

impl AnipBlob {
    /// Parses a decoded `$ANIP` payload (`blob.decode_payload()`).
    pub fn parse(bytes: &[u8]) -> Result<Self, BlobParseError> {
        if bytes.len() < 12 {
            return Err(BlobParseError::Truncated {
                expected_min: 12,
                actual: bytes.len(),
            });
        }
        let checksum = read_u32_le(bytes, 0)?;
        let md2_stamp = read_u32_le(bytes, 4)?;
        let count = read_u32_le(bytes, 8)? as usize;
        let needed = 12 + count * 20;
        if bytes.len() < needed {
            return Err(BlobParseError::Truncated {
                expected_min: needed,
                actual: bytes.len(),
            });
        }
        let mut sequences = Vec::with_capacity(count);
        for i in 0..count {
            let off = 12 + i * 20;
            sequences.push(AnipSequence {
                name: read_cstr(&bytes[off..off + 8]),
                variant: read_cstr(&bytes[off + 8..off + 12]),
                start_frame: read_u32_le(bytes, off + 12)?,
                frame_count: read_u32_le(bytes, off + 16)?,
            });
        }
        Ok(Self {
            checksum,
            md2_stamp,
            sequences,
        })
    }
}

/// One per-frame 4×4 row-vector `HEAD` coordinate frame from a `$BONE` blob.
///
/// `rows[0..3]` hold the uniformly-scaled orthogonal basis axes (with
/// `rows[0] == (center(headtri[1]) - center(headtri[0])) * 0.5`) and `rows[3]`
/// holds the head triangle centroid `[tx, ty, tz, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneFrame {
    pub rows: [[f32; 4]; 4],
}

impl BoneFrame {
    /// Returns the world-space head bone origin (`rows[3][0..3]`).
    pub fn origin(&self) -> [f32; 3] {
        [self.rows[3][0], self.rows[3][1], self.rows[3][2]]
    }

    /// Transforms a `HEAD`-local morph displacement vector `[dx, dy, dz]` into
    /// `.md2` frame space via row-vector multiplication
    /// `dx * rows[0] + dy * rows[1] + dz * rows[2]`.
    pub fn transform_delta(&self, d: [f32; 3]) -> [f32; 3] {
        [
            d[0] * self.rows[0][0] + d[1] * self.rows[1][0] + d[2] * self.rows[2][0],
            d[0] * self.rows[0][1] + d[1] * self.rows[1][1] + d[2] * self.rows[2][1],
            d[0] * self.rows[0][2] + d[1] * self.rows[1][2] + d[2] * self.rows[2][2],
        ]
    }
}

/// Decoded `$BONE` per-frame `HEAD` coordinate-frame blob.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneBlob {
    pub checksum: u32,
    pub md2_stamp: u32,
    pub head_tris: [u32; 3],
    pub tag: String,
    pub frames: Vec<BoneFrame>,
}

impl BoneBlob {
    /// Parses a decoded `$BONE` payload (`blob.decode_payload()`).
    pub fn parse(bytes: &[u8]) -> Result<Self, BlobParseError> {
        if bytes.len() < 24 {
            return Err(BlobParseError::Truncated {
                expected_min: 24,
                actual: bytes.len(),
            });
        }
        let checksum = read_u32_le(bytes, 0)?;
        let md2_stamp = read_u32_le(bytes, 4)?;
        let head_tris = [
            read_u32_le(bytes, 8)?,
            read_u32_le(bytes, 12)?,
            read_u32_le(bytes, 16)?,
        ];
        let tag = read_cstr(&bytes[20..24]);
        let rem = bytes.len() - 24;
        if !rem.is_multiple_of(64) {
            return Err(BlobParseError::BadLayout(format!(
                "$BONE frame payload length {rem} is not a multiple of 64"
            )));
        }
        let num_frames = rem / 64;
        let mut frames = Vec::with_capacity(num_frames);
        for f in 0..num_frames {
            let base = 24 + f * 64;
            let mut rows = [[0.0f32; 4]; 4];
            for (r, row) in rows.iter_mut().enumerate() {
                for (c, cell) in row.iter_mut().enumerate() {
                    *cell = read_f32_le(bytes, base + (r * 4 + c) * 4)?;
                }
            }
            frames.push(BoneFrame { rows });
        }
        Ok(Self {
            checksum,
            md2_stamp,
            head_tris,
            tag,
            frames,
        })
    }
}

/// One per-vertex displacement inside a [`MorphTarget`] (stored in `HEAD`-bone
/// local coordinates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphDelta {
    pub vertex_index: u32,
    pub delta: [f32; 3],
}

/// One named facial expression or lip-sync phoneme morph target from `$MRPH`
/// (e.g. `"mp01"`–`"mp09"` mouth shapes, `"ex01"`–`"ex08"` expressions).
#[derive(Debug, Clone, PartialEq)]
pub struct MorphTarget {
    pub tag: String,
    pub deltas: Vec<MorphDelta>,
}

/// Decoded `$MRPH` facial morph-target blob.
#[derive(Debug, Clone, PartialEq)]
pub struct MorphBlob {
    pub checksum: u32,
    pub md2_stamp: u32,
    pub tag: String,
    pub targets: Vec<MorphTarget>,
}

impl MorphBlob {
    /// Parses a decoded `$MRPH` payload (`blob.decode_payload()`).
    pub fn parse(bytes: &[u8]) -> Result<Self, BlobParseError> {
        if bytes.len() < 16 {
            return Err(BlobParseError::Truncated {
                expected_min: 16,
                actual: bytes.len(),
            });
        }
        let checksum = read_u32_le(bytes, 0)?;
        let md2_stamp = read_u32_le(bytes, 4)?;
        let tag = read_cstr(&bytes[8..12]);
        let count = read_u32_le(bytes, 12)? as usize;
        let dir_end = 16 + count * 12;
        if bytes.len() < dir_end {
            return Err(BlobParseError::Truncated {
                expected_min: dir_end,
                actual: bytes.len(),
            });
        }
        let mut targets = Vec::with_capacity(count);
        for i in 0..count {
            let doff = 16 + i * 12;
            let mtag = read_cstr(&bytes[doff..doff + 4]);
            let data_off = read_u32_le(bytes, doff + 4)? as usize;
            let num_verts = read_u32_le(bytes, doff + 8)? as usize;
            let end = data_off + num_verts * 16;
            if end > bytes.len() {
                return Err(BlobParseError::Truncated {
                    expected_min: end,
                    actual: bytes.len(),
                });
            }
            let mut deltas = Vec::with_capacity(num_verts);
            for vi in 0..num_verts {
                let voff = data_off + vi * 16;
                deltas.push(MorphDelta {
                    vertex_index: read_u32_le(bytes, voff)?,
                    delta: [
                        read_f32_le(bytes, voff + 4)?,
                        read_f32_le(bytes, voff + 8)?,
                        read_f32_le(bytes, voff + 12)?,
                    ],
                });
            }
            targets.push(MorphTarget { tag: mtag, deltas });
        }
        Ok(Self {
            checksum,
            md2_stamp,
            tag,
            targets,
        })
    }

    /// Finds a morph target by tag (case-insensitive), e.g. `"mp08"` or `"ex04"`.
    pub fn target(&self, tag: &str) -> Option<&MorphTarget> {
        self.targets
            .iter()
            .find(|t| t.tag.eq_ignore_ascii_case(tag))
    }
}

/// Errors from parsing an [`MdaFile`].
#[derive(Debug)]
pub enum MdaError {
    BadMagic,
    /// A `headtri` statement didn't have exactly 3 integer arguments.
    BadHeadtri(Vec<String>),
    /// A `{` block was opened but never closed before EOF.
    UnterminatedBlock(String),
    /// A `}` appeared with no matching open block.
    UnmatchedClose,
}

impl fmt::Display for MdaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MdaError::BadMagic => write!(f, "not an MDA file (expected 'MDA1' on the first line)"),
            MdaError::BadHeadtri(args) => {
                write!(f, "headtri expects 3 integer arguments, got {args:?}")
            }
            MdaError::UnterminatedBlock(name) => {
                write!(f, "block '{name}' opened with '{{' but never closed")
            }
            MdaError::UnmatchedClose => write!(f, "'}}' with no matching open block"),
        }
    }
}

impl std::error::Error for MdaError {}

/// Splits a line into whitespace-separated tokens, treating a
/// `"..."`-quoted span as one token with the quotes stripped.
fn tokenize(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        if chars.peek() == Some(&'"') {
            chars.next();
            let mut tok = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                tok.push(c);
            }
            tokens.push(tok);
        } else {
            let mut tok = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                tok.push(c);
                chars.next();
            }
            tokens.push(tok);
        }
    }
    tokens
}

/// Tokenizes one statement line into `(keyword, args)`, handling the
/// `key=value` form (only ever seen on `basemodel=...`) by splitting
/// the first token on `=` if it contains one.
fn tokenize_statement(line: &str) -> (String, Vec<String>) {
    let mut tokens = tokenize(line);
    if tokens.is_empty() {
        return (String::new(), Vec::new());
    }
    let first = tokens.remove(0);
    if let Some(eq) = first.find('=') {
        let name = first[..eq].to_string();
        let rest = &first[eq + 1..];
        let mut args = Vec::new();
        if !rest.is_empty() {
            args.push(rest.to_string());
        }
        args.extend(tokens);
        (name, args)
    } else {
        (first, tokens)
    }
}

struct Lines<'a> {
    iter: std::iter::Peekable<std::vec::IntoIter<&'a str>>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let lines: Vec<&str> = text
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        Lines {
            iter: lines.into_iter().peekable(),
        }
    }

    fn next(&mut self) -> Option<&'a str> {
        self.iter.next()
    }

    fn peek(&mut self) -> Option<&&'a str> {
        self.iter.peek()
    }
}

fn parse_block(lines: &mut Lines) -> Result<Vec<Statement>, MdaError> {
    let mut statements = Vec::new();
    while let Some(&line) = lines.peek() {
        if line == "}" {
            return Ok(statements);
        }
        lines.next();
        let (name, args) = tokenize_statement(line);
        let body = if lines.peek() == Some(&"{") {
            lines.next();
            let body = parse_block(lines)?;
            match lines.next() {
                Some("}") => {}
                _ => return Err(MdaError::UnterminatedBlock(name.clone())),
            }
            body
        } else {
            Vec::new()
        };
        statements.push(Statement { name, args, body });
    }
    Ok(statements)
}

impl MdaFile {
    /// Parses a `.mda` file's decompressed text content.
    pub fn parse(text: &str) -> Result<Self, MdaError> {
        let mut raw_lines = text.lines().map(|l| l.trim_end_matches('\r'));
        let magic = raw_lines.find(|l| !l.trim().is_empty());
        if magic.map(|l| l.trim()) != Some("MDA1") {
            return Err(MdaError::BadMagic);
        }

        // Split off every raw $MARKER:/& armor block before handing the
        // rest to the normal statement tokenizer, since their content
        // isn't valid statement grammar. A file may contain several
        // (e.g. $ANIP, $BONE, $MRPH back to back) - see module docs.
        let rest_start = text.find("MDA1").map(|i| i + 4).unwrap_or(0);
        let rest = &text[rest_start..];

        let mut plain_lines = Vec::new();
        let mut encoded_blobs = Vec::new();
        let mut current: Option<(String, u32, u32, u32, String)> = None;
        for line in rest.lines() {
            let trimmed = line.trim_end_matches('\r');
            if let Some((_, _, _, _, armor)) = current.as_mut() {
                if let Some(rest) = trimmed.trim_start().strip_prefix('&') {
                    armor.push_str(rest);
                    continue;
                }
                let (marker, field_a, encoded_len, checksum, armor) = current.take().unwrap();
                encoded_blobs.push(EncodedBlob {
                    marker,
                    field_a,
                    encoded_len,
                    checksum,
                    armor,
                });
            }
            if let Some(header) = parse_blob_header(trimmed.trim_start()) {
                current = Some((header.0, header.1, header.2, header.3, String::new()));
                continue;
            }
            plain_lines.push(trimmed);
        }
        if let Some((marker, field_a, encoded_len, checksum, armor)) = current {
            encoded_blobs.push(EncodedBlob {
                marker,
                field_a,
                encoded_len,
                checksum,
                armor,
            });
        }

        let plain_text = plain_lines.join("\n");
        let mut lines = Lines::new(&plain_text);
        let statements = parse_block(&mut lines)?;
        if lines.next().is_some() {
            return Err(MdaError::UnmatchedClose);
        }

        let mut basemodel = None;
        let mut headtri = None;
        for stmt in &statements {
            match stmt.name.as_str() {
                "basemodel" if !stmt.args.is_empty() => {
                    basemodel = Some(stmt.args[0].clone());
                }
                "headtri" => {
                    if stmt.args.len() != 3 {
                        return Err(MdaError::BadHeadtri(stmt.args.clone()));
                    }
                    let parsed: Result<Vec<u32>, _> =
                        stmt.args.iter().map(|a| a.parse::<u32>()).collect();
                    match parsed {
                        Ok(v) => headtri = Some([v[0], v[1], v[2]]),
                        Err(_) => return Err(MdaError::BadHeadtri(stmt.args.clone())),
                    }
                }
                _ => {}
            }
        }

        Ok(MdaFile {
            basemodel,
            headtri,
            statements,
            encoded_blobs,
        })
    }

    /// Decodes the `$ANIP` animation sequence table, if present.
    pub fn decode_anip(&self) -> Result<Option<AnipBlob>, BlobParseError> {
        let Some(blob) = self.encoded_blobs.iter().find(|b| b.marker == "ANIP") else {
            return Ok(None);
        };
        Ok(Some(AnipBlob::parse(&blob.decode_payload()?)?))
    }

    /// Decodes the `$BONE` per-frame `HEAD` coordinate frame table, if present.
    pub fn decode_bone(&self) -> Result<Option<BoneBlob>, BlobParseError> {
        let Some(blob) = self.encoded_blobs.iter().find(|b| b.marker == "BONE") else {
            return Ok(None);
        };
        Ok(Some(BoneBlob::parse(&blob.decode_payload()?)?))
    }

    /// Decodes the `$MRPH` facial morph-target table, if present.
    pub fn decode_morph(&self) -> Result<Option<MorphBlob>, BlobParseError> {
        let Some(blob) = self.encoded_blobs.iter().find(|b| b.marker == "MRPH") else {
            return Ok(None);
        };
        Ok(Some(MorphBlob::parse(&blob.decode_payload()?)?))
    }

    /// Applies one named `$MRPH` morph target (e.g. `"mp08"` or `"ex04"`) at
    /// `weight` onto an `.md2` frame's vertex positions using `$BONE`'s `HEAD`
    /// coordinate frame for `frame_index`. Returns the number of vertices
    /// displaced (0 if `$BONE`/`$MRPH`/frame/target is absent).
    pub fn apply_morph(
        &self,
        frame_index: usize,
        morph_tag: &str,
        weight: f32,
        vertices: &mut [[f32; 3]],
    ) -> Result<usize, BlobParseError> {
        if weight == 0.0 {
            return Ok(0);
        }
        let (Some(bone), Some(morph)) = (self.decode_bone()?, self.decode_morph()?) else {
            return Ok(0);
        };
        let Some(bone_frame) = bone.frames.get(frame_index) else {
            return Ok(0);
        };
        let Some(target) = morph.target(morph_tag) else {
            return Ok(0);
        };
        let mut count = 0usize;
        for d in &target.deltas {
            if let Some(v) = vertices.get_mut(d.vertex_index as usize) {
                let wd = bone_frame.transform_delta(d.delta);
                v[0] += wd[0] * weight;
                v[1] += wd[1] * weight;
                v[2] += wd[2] * weight;
                count += 1;
            }
        }
        Ok(count)
    }
}

/// Parses a `$MARKER:AAAAAAAA:BBBBBBBB:CCCCCCCC` header line into
/// `(marker, field_a, encoded_len, checksum)`. Returns `None` if `line`
/// doesn't match that shape.
fn parse_blob_header(line: &str) -> Option<(String, u32, u32, u32)> {
    let rest = line.strip_prefix('$')?;
    let mut parts = rest.split(':');
    let marker = parts.next()?;
    if marker.is_empty() || !marker.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let field_a = u32::from_str_radix(parts.next()?, 16).ok()?;
    let encoded_len = u32::from_str_radix(parts.next()?, 16).ok()?;
    let checksum = u32::from_str_radix(parts.next()?, 16).ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((marker.to_string(), field_a, encoded_len, checksum))
}
