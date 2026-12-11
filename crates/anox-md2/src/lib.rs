//! Reader for Anachronox's model format: `*.md2` entries inside
//! `MODELS.dat` (an [`anox_adat`](https://docs.rs/anox-adat) archive).
//!
//! The magic (`"IDP2"`) matches id Software's Quake II MD2 format, but
//! the `version` field and per-vertex record size do **not** match
//! vanilla MD2 (which is always version 8 with a fixed 4-byte vertex
//! record). This was confirmed empirically against all 1953 real `.md2`
//! entries in the retail `MODELS.dat` (see `examples/validate.rs`):
//!
//! - The header's `version` field is not a plain version number - it
//!   packs a "base version" in the low 16 bits and a "flags" value in
//!   the high 16 bits (`base_version = version & 0xFFFF`,
//!   `flags = (version >> 16) & 0xFFFF`). Observed `base_version`:
//!   15 (1944 files), 14 (9 files), 12 (1 file). Observed `flags`: 0, 1, 2.
//! - The per-vertex record is **not** the vanilla 4 bytes. Its total size
//!   varies per file and was confirmed, with zero exceptions across all 1953
//!   real files, to equal `(framesize - 40) / num_xyz` (where 40 is the
//!   unchanged frame header: 12-byte scale + 12-byte translate + 16-byte
//!   name). `flags` selects the quantized position encoding, followed by a
//!   trailing normal/lighting payload (2 bytes in v14/v15; 4 bytes in the
//!   single v12 outlier `objects\sphere.md2`):
//!   - `flags == 0` (1,341 files, 5 bytes/vertex): 3 bytes `(u8, u8, u8)`
//!     (`0..255` per axis) + 2-byte normal.
//!   - `flags == 1` (539 files, 6 bytes/vertex in v14/v15; 8 bytes/vertex in
//!     v12 `objects\sphere.md2`): 4-byte `u32` LE bitpacked **11-10-11**
//!     (`x = p & 0x7FF`, `y = (p >> 11) & 0x3FF`, `z = (p >> 21) & 0x7FF`,
//!     ranges `0..2047`, `0..1023`, `0..2047`) + trailing normal.
//!   - `flags == 2` (73 files, 8 bytes/vertex): 6 bytes `[u16 LE; 3]`
//!     (`0..65535` per axis) + 2-byte normal.
//!
//!   Confirmed across all 1953 real `.md2` files (including Ion Storm's own
//!   precision test suite `objects\3sphere.md2` / `4sphere.md2` / `6sphere.md2`
//!   / `sphere.md2`, all four of which decode to the exact same
//!   `148.3 × 148.3 × 136.0` sphere under this rule). Any trailing bytes after
//!   the quantized coordinates are preserved verbatim as [`Vertex::extra`].
//! - Skins (64 bytes/entry), texcoords (4 bytes/entry: `i16 s, i16 t`),
//!   and triangles (12 bytes/entry: `[u16; 3]` vertex indices + `[u16; 3]`
//!   st indices) are byte-identical to vanilla MD2, confirmed with zero
//!   mismatches across all 1953 files by checking that the gaps between
//!   consecutive `ofs_*` header fields equal `count * record_size`.
//! - 30 of the 1953 files are exactly 1 byte longer than their own
//!   `ofs_end` field claims (always `+1`, never anything else) - a
//!   harmless trailing pad byte. This parser only requires
//!   `data.len() >= ofs_end as usize`, not equality.
//!
//! GL commands (`glcmds`) are exposed as a raw `&[i32]`. The vanilla Quake
//! II render-hint encoding (a sequence of `i32 count` followed by `|count|`
//! groups of `[f32 s, f32 t, i32 vertex_index]`, terminated by `count == 0`;
//! `count > 0` is a `GL_TRIANGLE_STRIP`, `count < 0` is a `GL_TRIANGLE_FAN`)
//! is now confirmed, not just assumed: decoding every real file's `glcmds`
//! under this rule and re-triangulating the strips/fans reproduces the
//! exact same triangle vertex-index multiset as the independently-decoded
//! `triangles` lump for 1,947/1,953 real files, with zero out-of-bounds
//! reads or missing terminators anywhere in the corpus (see
//! `examples/validate.rs`). The remaining 6 files (`monsters\crimocon.md2`,
//! `monsters\rbhamster.md2`, `monsters\sservant.md2`,
//! `objects\arcade_bugaboo.md2`, `objects\arcade_pooper.md2`,
//! `objects\cas-arcade-2.md2`) each differ by exactly one triangle: the
//! `triangles` lump stores a degenerate triangle (two identical vertex
//! indices, e.g. `[99, 117, 117]`) at the position where `glcmds`'s
//! strip/fan re-triangulation produces a real, non-degenerate one (e.g.
//! `[99, 111, 117]`) - a real authoring-pipeline inconsistency between the
//! format's two redundant triangle encodings in the original retail data,
//! not a decoding error (both encodings still parse and triangulate
//! cleanly; only that one triangle's vertices differ).
//!
//! # Binary layout
//!
//! ```text
//! [0..4)   magic: b"IDP2"
//! [4..68)  header: 16 x i32 LE
//!            4   version     - packed base_version | (flags << 16), see above
//!            8   skinwidth
//!            12  skinheight
//!            16  framesize   - bytes per frame, see vertex-size note above
//!            20  num_skins
//!            24  num_xyz     - vertices per frame
//!            28  num_st      - texcoords
//!            32  num_tris
//!            36  num_glcmds
//!            40  num_frames
//!            44  ofs_skins
//!            48  ofs_st
//!            52  ofs_tris
//!            56  ofs_frames
//!            60  ofs_glcmds
//!            64  ofs_end     - should equal file length; off by +1 for 30/1953 real files
//! ```
//!
//! - Skins: `num_skins` x 64-byte NUL-padded ASCII path, at `ofs_skins`.
//! - Texcoords: `num_st` x `{i16 s, i16 t}` (4 bytes), at `ofs_st`.
//! - Triangles: `num_tris` x `{[u16; 3] vertex_indices, [u16; 3] st_indices}`
//!   (12 bytes), at `ofs_tris`.
//! - Frames: `num_frames` x `framesize`-byte records, at `ofs_frames`:
//!   `{vec3 f32 scale, vec3 f32 translate, [u8; 16] name}` (40 bytes),
//!   followed by `num_xyz` vertex records of
//!   `(framesize - 40) / num_xyz` bytes each (first 3 bytes are
//!   quantized `x, y, z`; remainder is opaque, see above).
//! - GL commands: raw `i32` LE slice, `num_glcmds` entries, at `ofs_glcmds`.
//!
//! # Related formats in `MODELS.dat`, not implemented here
//!
//! `MODELS.dat` has several other entry types alongside `.md2`, noted
//! here so they don't need rediscovering:
//!
//! - `.mda` (138 entries): plaintext, magic `b"MDA1\r\n"`, then lines like
//!   `basemodel models/stiletto/stiletto_dance.md2` and
//!   `headtri 633 462 482`. Looks like head-attachment-point metadata
//!   layered on an `.md2` base model, likely for Anachronox's close-up
//!   dialogue head rendering.
//! - `.atd` (88 entries): plaintext, magic `b"ATD1\r\n"`, then `key = value`
//!   lines like `type = whitenoise`, `width = 64`, `height = 64`.
//!   Procedural/animated texture definitions.
//! - `.ctc` (140 entries): a different binary format entirely, magic
//!   `b"SMDL"` - not MD2-related. E.g. `mystech\backdrop_a.ctc`. Totally
//!   unparsed; worth a dedicated future task.

use std::fmt;

const MAGIC: &[u8; 4] = b"IDP2";
const HEADER_LEN: usize = 68;
const FRAME_HEADER_LEN: usize = 40;
const SKIN_LEN: usize = 64;
const TEXCOORD_LEN: usize = 4;
const TRIANGLE_LEN: usize = 12;

/// Parsed `MD2` header fields. See the module docs for what `version`
/// really encodes.
#[derive(Debug, Clone, Copy)]
pub struct Md2Header {
    pub version: i32,
    pub base_version: i32,
    pub flags: i32,
    pub skinwidth: i32,
    pub skinheight: i32,
    pub framesize: i32,
    pub num_skins: i32,
    pub num_xyz: i32,
    pub num_st: i32,
    pub num_tris: i32,
    pub num_glcmds: i32,
    pub num_frames: i32,
}

/// A texture coordinate, in texel units (divide by `skinwidth`/`skinheight`
/// for normalized UVs).
#[derive(Debug, Clone, Copy)]
pub struct TexCoord {
    pub s: i16,
    pub t: i16,
}

/// One triangle: indices into a frame's [`Vertex`] list and the model's
/// [`TexCoord`] list.
#[derive(Debug, Clone, Copy)]
pub struct Triangle {
    pub vertex_indices: [u16; 3],
    pub st_indices: [u16; 3],
}

/// One vertex within a [`Frame`]. `position` is already dequantized
/// (`scale * raw + translate`). `extra` holds whatever trailing bytes
/// the real per-vertex record has beyond `x, y, z` (see module docs) -
/// presumably lighting/normal data, not reverse-engineered, kept raw.
#[derive(Debug, Clone)]
pub struct Vertex {
    pub position: [f32; 3],
    pub extra: Vec<u8>,
}

/// One keyframe: a name and a dequantized vertex position for every
/// entry in the model's shared vertex/triangle topology.
#[derive(Debug, Clone)]
pub struct Frame {
    pub name: String,
    pub vertices: Vec<Vertex>,
}

/// A fully parsed `.md2` model.
#[derive(Debug, Clone)]
pub struct Md2Model {
    pub header: Md2Header,
    pub skins: Vec<String>,
    pub texcoords: Vec<TexCoord>,
    pub triangles: Vec<Triangle>,
    pub frames: Vec<Frame>,
    pub glcmds: Vec<i32>,
}

/// Errors from parsing an [`Md2Model`].
#[derive(Debug)]
pub enum Md2Error {
    BadMagic,
    Truncated { what: &'static str, needed: usize, available: usize },
    /// `(framesize - 40)` doesn't divide evenly by `num_xyz`, so the
    /// real per-vertex record size can't be derived. Every one of the
    /// 1953 real retail `.md2` files divides evenly - this only fires
    /// on a file this parser hasn't seen a variant of yet.
    IndivisibleVertexSize { framesize: i32, num_xyz: i32 },
}

impl fmt::Display for Md2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Md2Error::BadMagic => write!(f, "not an MD2 model (bad magic)"),
            Md2Error::Truncated { what, needed, available } => write!(
                f,
                "truncated while reading {what}: needed {needed} bytes, had {available}"
            ),
            Md2Error::IndivisibleVertexSize { framesize, num_xyz } => write!(
                f,
                "framesize {framesize} minus 40-byte frame header doesn't divide evenly \
                 by num_xyz {num_xyz}; can't derive per-vertex record size"
            ),
        }
    }
}

impl std::error::Error for Md2Error {}

fn read_i32(data: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}
fn read_f32(data: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(data[off..off + 4].try_into().unwrap())
}
fn read_i16(data: &[u8], off: usize) -> i16 {
    i16::from_le_bytes(data[off..off + 2].try_into().unwrap())
}
fn read_u16(data: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(data[off..off + 2].try_into().unwrap())
}

fn nul_trimmed(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn slice_at<'a>(data: &'a [u8], off: usize, len: usize, what: &'static str) -> Result<&'a [u8], Md2Error> {
    data.get(off..off + len).ok_or(Md2Error::Truncated {
        what,
        needed: off + len,
        available: data.len(),
    })
}

impl Md2Model {
    /// Parses a `.md2` model from raw bytes (as extracted from an
    /// `ADAT` archive via `anox_adat::AdatArchive::extract`).
    pub fn parse(data: &[u8]) -> Result<Self, Md2Error> {
        if data.len() < HEADER_LEN || &data[0..4] != MAGIC {
            return Err(Md2Error::BadMagic);
        }

        let version = read_i32(data, 4);
        let header = Md2Header {
            version,
            base_version: version & 0xFFFF,
            flags: (version >> 16) & 0xFFFF,
            skinwidth: read_i32(data, 8),
            skinheight: read_i32(data, 12),
            framesize: read_i32(data, 16),
            num_skins: read_i32(data, 20),
            num_xyz: read_i32(data, 24),
            num_st: read_i32(data, 28),
            num_tris: read_i32(data, 32),
            num_glcmds: read_i32(data, 36),
            num_frames: read_i32(data, 40),
        };
        let ofs_skins = read_i32(data, 44) as usize;
        let ofs_st = read_i32(data, 48) as usize;
        let ofs_tris = read_i32(data, 52) as usize;
        let ofs_frames = read_i32(data, 56) as usize;
        let ofs_glcmds = read_i32(data, 60) as usize;

        let skins = (0..header.num_skins as usize)
            .map(|i| {
                let bytes = slice_at(data, ofs_skins + i * SKIN_LEN, SKIN_LEN, "skin")?;
                Ok(nul_trimmed(bytes))
            })
            .collect::<Result<_, Md2Error>>()?;

        let texcoords = (0..header.num_st as usize)
            .map(|i| {
                let off = ofs_st + i * TEXCOORD_LEN;
                slice_at(data, off, TEXCOORD_LEN, "texcoord")?;
                Ok(TexCoord { s: read_i16(data, off), t: read_i16(data, off + 2) })
            })
            .collect::<Result<_, Md2Error>>()?;

        let triangles = (0..header.num_tris as usize)
            .map(|i| {
                let off = ofs_tris + i * TRIANGLE_LEN;
                slice_at(data, off, TRIANGLE_LEN, "triangle")?;
                Ok(Triangle {
                    vertex_indices: [
                        read_u16(data, off),
                        read_u16(data, off + 2),
                        read_u16(data, off + 4),
                    ],
                    st_indices: [
                        read_u16(data, off + 6),
                        read_u16(data, off + 8),
                        read_u16(data, off + 10),
                    ],
                })
            })
            .collect::<Result<_, Md2Error>>()?;

        let bytes_per_vertex = if header.num_xyz == 0 {
            0
        } else {
            let remainder = header.framesize - FRAME_HEADER_LEN as i32;
            if remainder % header.num_xyz != 0 {
                return Err(Md2Error::IndivisibleVertexSize {
                    framesize: header.framesize,
                    num_xyz: header.num_xyz,
                });
            }
            (remainder / header.num_xyz) as usize
        };

        let frames = (0..header.num_frames as usize)
            .map(|i| {
                let frame_off = ofs_frames + i * header.framesize as usize;
                let frame_bytes = slice_at(data, frame_off, header.framesize as usize, "frame")?;

                let scale = [read_f32(frame_bytes, 0), read_f32(frame_bytes, 4), read_f32(frame_bytes, 8)];
                let translate =
                    [read_f32(frame_bytes, 12), read_f32(frame_bytes, 16), read_f32(frame_bytes, 20)];
                let name = nul_trimmed(&frame_bytes[24..FRAME_HEADER_LEN]);

                let vertices = (0..header.num_xyz as usize)
                    .map(|v| {
                        let voff = FRAME_HEADER_LEN + v * bytes_per_vertex;
                        let raw = &frame_bytes[voff..voff + bytes_per_vertex];
                        let (qx, qy, qz, pos_bytes) = match header.flags {
                            1 if raw.len() >= 4 => {
                                let packed = u32::from_le_bytes(raw[0..4].try_into().unwrap());
                                (
                                    (packed & 0x7FF) as f32,
                                    ((packed >> 11) & 0x3FF) as f32,
                                    ((packed >> 21) & 0x7FF) as f32,
                                    4usize,
                                )
                            }
                            2 if raw.len() >= 6 => (
                                read_u16(raw, 0) as f32,
                                read_u16(raw, 2) as f32,
                                read_u16(raw, 4) as f32,
                                6usize,
                            ),
                            _ => (raw[0] as f32, raw[1] as f32, raw[2] as f32, 3usize),
                        };
                        let position = [
                            scale[0] * qx + translate[0],
                            scale[1] * qy + translate[1],
                            scale[2] * qz + translate[2],
                        ];
                        Vertex { position, extra: raw[pos_bytes..].to_vec() }
                    })
                    .collect();

                Ok(Frame { name, vertices })
            })
            .collect::<Result<_, Md2Error>>()?;

        let glcmds = (0..header.num_glcmds as usize)
            .map(|i| {
                let off = ofs_glcmds + i * 4;
                slice_at(data, off, 4, "glcmds")?;
                Ok(read_i32(data, off))
            })
            .collect::<Result<_, Md2Error>>()?;

        Ok(Md2Model { header, skins, texcoords, triangles, frames, glcmds })
    }
}
