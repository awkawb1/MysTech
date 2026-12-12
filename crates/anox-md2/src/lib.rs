//! Reader for Anachronox's model format: `*.md2` entries inside
//! `MODELS.dat` (an [`anox_adat`](https://docs.rs/anox-adat) archive).
//!
//! The magic (`"IDP2"`) matches id Software's Quake II MD2 format, but
//! the header is extended from vanilla's 68 bytes to **96 bytes**, the
//! `version` field packs vertex-precision flags, per-vertex records vary
//! in stride, and two extra tables follow `glcmds`: a per-skin `glcmds`
//! strip-count table and a tagged-surface (attachment/surface) table.
//! All of these were confirmed empirically against all 1,953 real `.md2`
//! entries in the retail `MODELS.dat` (see `examples/validate.rs`):
//!
//! - The header's `version` field is not a plain version number - it
//!   packs a "base version" in the low 16 bits and a "flags" value in
//!   the high 16 bits (`base_version = version & 0xFFFF`,
//!   `flags = (version >> 16) & 0xFFFF`). Observed `base_version`:
//!   15 (1,943 files), 14 (9 files), 12 (1 file). Observed `flags`: 0, 1, 2.
//! - The per-vertex record is **not** the vanilla 4 bytes. Its total size
//!   varies per file and was confirmed, with zero exceptions across all 1,953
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
//!   Confirmed across all 1,953 real `.md2` files (including Ion Storm's own
//!   precision test suite `objects\3sphere.md2` / `4sphere.md2` / `6sphere.md2`
//!   / `sphere.md2`, all four of which decode to the exact same
//!   `148.3 × 148.3 × 136.0` sphere under this rule). Any trailing bytes after
//!   the quantized coordinates are preserved verbatim as [`Vertex::extra`].
//! - Skins (64 bytes/entry), texcoords (4 bytes/entry: `i16 s, i16 t`),
//!   and triangles (12 bytes/entry: `[u16; 3]` vertex indices + `[u16; 3]`
//!   st indices) are byte-identical to vanilla MD2, confirmed with zero
//!   mismatches across all 1,953 files by checking that the gaps between
//!   consecutive `ofs_*` header fields equal `count * record_size`.
//! - **Extended 96-byte header (`[68..96)`)**, confirmed on all 1,953/1,953
//!   retail files (`ofs_skins == 96` across v12, v14, and v15):
//!   - `[68..72)`: `num_surfaces: i32` — always equals `num_skins` (1,953/1,953).
//!   - `[72..76)`: `ofs_surfaces: i32` — always equals `ofs_glcmds + num_glcmds * 4`
//!     (1,953/1,953). Points to `num_surfaces` × `u16` LE per-skin `glcmds`
//!     strip/fan counts ([`Md2Model::skin_strip_counts`]). Across all 1,953
//!     files (349 multi-skin models, up to 22 skins), the sum of these counts
//!     equals the exact total number of strips/fans in `glcmds` (0 mismatches,
//!     0 zero-count skins).
//!   - `[76..88)`: `resolution: [f32; 3]` — per-axis export/quantization
//!     resolution scale (finite and positive on 1,953/1,953 files; e.g.
//!     `[1.3, 1.3, 1.3]` on 1,595 files, `[1.1, 1.1, 1.1]` on `boots.md2`,
//!     `[0.01, 3.0, 3.0]` on flat-card `npcs\gor_dancer.md2`).
//!   - `[88..92)`: `num_tags: i32` — number of tagged-surface records (`0..=28`,
//!     3,656 total across the corpus).
//!   - `[92..96)`: `ofs_tags: i32` — byte offset of `num_tags` × 12-byte
//!     [`TaggedSurface`] records (`[name: [u8; 8], tri_index: u32]`). Every
//!     `tri_index` is strictly `< num_tris` (3,656/3,656) and tag names are
//!     unique per file (0 duplicates). Examples include attachment points
//!     (`Hand_L`, `Hand_R`, `Weap_A`, `Foot_L`, `Foot_R`, `glue_a`, `muzzle_1`,
//!     `effect_1`) and LightWave surface start triangles (`Boots1`, `Boots2`,
//!     `Hair`, `Auto_1`).
//! - **Explained `+1` `ofs_end` quirk (30/1,953 files)**: the exact 30 files
//!   where `data.len() == ofs_end + 1` are precisely the 30 files with
//!   `num_tags == 0` and `ofs_tags == 0`. Their exporter wrote `ofs_end`
//!   one byte short of `ofs_surfaces + num_surfaces * 2` while still writing
//!   the full 2-byte `u16` strip count to disk; on all remaining 1,923 files,
//!   `ofs_tags == ofs_surfaces + num_surfaces * 2` and
//!   `ofs_tags + num_tags * 12 == ofs_end == data.len()`.
//!
//! GL commands (`glcmds`) follow the vanilla Quake II strip/fan encoding
//! (repeated `i32 count` followed by `|count|` groups of
//! `[f32 s, f32 t, i32 vertex_index]`, terminated by `count == 0`;
//! `count > 0` is `GL_TRIANGLE_STRIP`, `count < 0` is `GL_TRIANGLE_FAN`).
//! Partitioning `glcmds` by [`Md2Model::skin_strip_counts`] via
//! [`Md2Model::surface_groups`] yields each skin's triangles with exact
//! full-precision floating-point `(s, t)` UVs (avoiding the coarse integer
//! `i16` quantization of `texcoords` on models with small `skinwidth`/
//! `skinheight`, such as `newface\stiletto\model\stiletto.md2` where
//! `skinwidth == skinheight == 32`). Re-triangulating `glcmds` reproduces
//! the exact triangle vertex-index multiset of `triangles` for 1,947/1,953
//! files (the remaining 6 files each have one authoring-pipeline degenerate
//! triangle in `triangles` where `glcmds` stores a real non-degenerate one;
//! see `examples/validate.rs`).
//!
//! # Binary layout
//!
//! ```text
//! [0..4)    magic: b"IDP2"
//! [4..68)   vanilla header: 16 x i32 LE
//!             4   version      - packed base_version | (flags << 16), see above
//!             8   skinwidth
//!             12  skinheight
//!             16  framesize    - bytes per frame, see vertex-size note above
//!             20  num_skins
//!             24  num_xyz      - vertices per frame
//!             28  num_st       - texcoords
//!             32  num_tris
//!             36  num_glcmds
//!             40  num_frames
//!             44  ofs_skins    - 96 on all 1,953 retail files
//!             48  ofs_st
//!             52  ofs_tris
//!             56  ofs_frames
//!             60  ofs_glcmds
//!             64  ofs_end      - off by -1 on the 30 num_tags == 0 retail files
//! [68..96)  Anachronox extended header (28 bytes):
//!             68  num_surfaces - i32, equals num_skins
//!             72  ofs_surfaces - i32, equals ofs_glcmds + num_glcmds * 4
//!             76  resolution   - [f32; 3] export/quantization resolution
//!             88  num_tags     - i32, count of 12-byte TaggedSurface records
//!             92  ofs_tags     - i32, offset of TaggedSurface records (0 when num_tags == 0)
//! ```
//!
//! - Skins: `num_skins` x 64-byte NUL-padded ASCII path, at `ofs_skins`.
//! - Texcoords: `num_st` x `{i16 s, i16 t}` (4 bytes), at `ofs_st`.
//! - Triangles: `num_tris` x `{[u16; 3] vertex_indices, [u16; 3] st_indices}`
//!   (12 bytes), at `ofs_tris`.
//! - Frames: `num_frames` x `framesize`-byte records, at `ofs_frames`:
//!   `{vec3 f32 scale, vec3 f32 translate, [u8; 16] name}` (40 bytes),
//!   followed by `num_xyz` vertex records of
//!   `(framesize - 40) / num_xyz` bytes each.
//! - GL commands: raw `i32` LE slice, `num_glcmds` entries, at `ofs_glcmds`.
//! - Surface strip counts: `num_surfaces` x `u16` LE at `ofs_surfaces`.
//! - Tagged surfaces: `num_tags` x `{[u8; 8] name, u32 tri_index}` (12 bytes)
//!   at `ofs_tags`.

use std::fmt;

const MAGIC: &[u8; 4] = b"IDP2";
const VANILLA_HEADER_LEN: usize = 68;
const EXTENDED_HEADER_LEN: usize = 96;
const FRAME_HEADER_LEN: usize = 40;
const SKIN_LEN: usize = 64;
const TEXCOORD_LEN: usize = 4;
const TRIANGLE_LEN: usize = 12;
const TAG_RECORD_LEN: usize = 12;

/// Parsed `MD2` header fields (including Anachronox's 28-byte extended header
/// at offsets `68..96`). See the module docs for what `version` encodes.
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
    /// Number of per-skin `glcmds` strip-count entries at `ofs_surfaces`
    /// (equals `num_skins` on all 1,953 retail files; `0` on vanilla 68-byte headers).
    pub num_surfaces: i32,
    /// Per-axis export/quantization resolution scale (`header[76..88]`).
    pub resolution: [f32; 3],
    /// Number of 12-byte [`TaggedSurface`] records at `ofs_tags`.
    pub num_tags: i32,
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
/// presumably lighting/normal data, kept raw.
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

/// A 12-byte Anachronox MD2 tagged-surface record (`ofs_tags`): pairs an
/// up-to-8-character LightWave surface/tag name (e.g. `"Hand_L"`, `"Weap_A"`,
/// `"glue_a"`, `"muzzle_1"`, `"Hair"`, `"Boots1"`) with a zero-based triangle
/// index into [`Md2Model::triangles`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaggedSurface {
    pub name: String,
    pub tri_index: u32,
}

/// Right-handed orthonormal coordinate frame evaluated on a tagged triangle
/// `(p0, p1, p2)` at a given animation pose.
///
/// - `origin` is the triangle centroid `(p0 + p1 + p2) / 3`.
/// - `x_axis` is `normalize(p1 - p0)`.
/// - `z_axis` is `normalize((p1 - p0) × (p2 - p0))` (triangle face normal).
/// - `y_axis` is `z_axis × x_axis`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TagFrame {
    pub origin: [f32; 3],
    pub x_axis: [f32; 3],
    pub y_axis: [f32; 3],
    pub z_axis: [f32; 3],
}

impl TagFrame {
    /// Evaluates a rigid orthonormal frame from triangle vertices `(p0, p1, p2)`.
    /// Returns `None` if the triangle is degenerate (collapsed to a point or line,
    /// as happens for inactive attachment tags like `Weap_A` on non-weapon frames).
    pub fn from_triangle(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]) -> Option<Self> {
        let e1 = vec3_sub(p1, p0);
        let e2 = vec3_sub(p2, p0);
        let x_axis = vec3_normalize(e1)?;
        let z_axis = vec3_normalize(vec3_cross(x_axis, e2))?;
        let y_axis = vec3_cross(z_axis, x_axis);
        let origin = [
            (p0[0] + p1[0] + p2[0]) / 3.0,
            (p0[1] + p1[1] + p2[1]) / 3.0,
            (p0[2] + p1[2] + p2[2]) / 3.0,
        ];
        Some(Self {
            origin,
            x_axis,
            y_axis,
            z_axis,
        })
    }

    /// Returns a column-major 4×4 rigid transform matrix that places a child
    /// model's `child` tag frame onto a parent model's `parent` tag frame
    /// (i.e. `M * child.origin == parent.origin` and `M * child.basis == parent.basis`).
    pub fn attach_transform(parent: TagFrame, child: TagFrame) -> [[f32; 4]; 4] {
        // R = P_basis * C_basis^T  (where columns of *_basis are [x, y, z])
        let p = [parent.x_axis, parent.y_axis, parent.z_axis];
        let c = [child.x_axis, child.y_axis, child.z_axis];
        let mut r = [[0.0f32; 3]; 3]; // columns r[col][row]
        for col in 0..3 {
            for row in 0..3 {
                r[col][row] = p[0][row] * c[0][col] + p[1][row] * c[1][col] + p[2][row] * c[2][col];
            }
        }
        // t = parent.origin - R * child.origin
        let rc = [
            r[0][0] * child.origin[0] + r[1][0] * child.origin[1] + r[2][0] * child.origin[2],
            r[0][1] * child.origin[0] + r[1][1] * child.origin[1] + r[2][1] * child.origin[2],
            r[0][2] * child.origin[0] + r[1][2] * child.origin[1] + r[2][2] * child.origin[2],
        ];
        let t = vec3_sub(parent.origin, rc);
        [
            [r[0][0], r[0][1], r[0][2], 0.0],
            [r[1][0], r[1][1], r[1][2], 0.0],
            [r[2][0], r[2][1], r[2][2], 0.0],
            [t[0], t[1], t[2], 1.0],
        ]
    }
}

/// One triangle corner decoded from a `glcmds` strip/fan, carrying its vertex
/// index and exact floating-point normalized UV coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceCorner {
    pub vertex_index: u16,
    pub uv: [f32; 2],
}

/// One triangle belonging to a [`SurfaceGroup`], preserving the exact winding
/// order of [`Md2Model::triangles`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceTriangle {
    pub corners: [SurfaceCorner; 3],
}

/// One skin's subset of triangles decoded from `glcmds` via the v15
/// `skin_strip_counts` table.
#[derive(Debug, Clone)]
pub struct SurfaceGroup {
    /// Zero-based index into [`Md2Model::skins`].
    pub skin_index: usize,
    /// Number of `glcmds` strips/fans assigned to this skin.
    pub strip_count: u16,
    /// Re-triangulated triangles for this skin, with exact `glcmds` float UVs.
    pub triangles: Vec<SurfaceTriangle>,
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
    /// Per-skin `glcmds` strip/fan counts from `ofs_surfaces`
    /// (`len == header.num_surfaces == header.num_skins` on all 1,953 retail files).
    pub skin_strip_counts: Vec<u16>,
    /// Tagged-surface / attachment records from `ofs_tags`.
    pub tags: Vec<TaggedSurface>,
}

/// Errors from parsing an [`Md2Model`].
#[derive(Debug)]
pub enum Md2Error {
    BadMagic,
    Truncated {
        what: &'static str,
        needed: usize,
        available: usize,
    },
    /// `(framesize - 40)` doesn't divide evenly by `num_xyz`, so the
    /// real per-vertex record size can't be derived. Every one of the
    /// 1,953 real retail `.md2` files divides evenly - this only fires
    /// on a file this parser hasn't seen a variant of yet.
    IndivisibleVertexSize {
        framesize: i32,
        num_xyz: i32,
    },
}

impl fmt::Display for Md2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Md2Error::BadMagic => write!(f, "not an MD2 model (bad magic)"),
            Md2Error::Truncated {
                what,
                needed,
                available,
            } => write!(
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
fn read_u32(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(data[off..off + 4].try_into().unwrap())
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

fn vec3_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vec3_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn vec3_normalize(a: [f32; 3]) -> Option<[f32; 3]> {
    let len = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if len > 1e-6 && len.is_finite() {
        Some([a[0] / len, a[1] / len, a[2] / len])
    } else {
        None
    }
}

fn nul_trimmed(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn slice_at<'a>(
    data: &'a [u8],
    off: usize,
    len: usize,
    what: &'static str,
) -> Result<&'a [u8], Md2Error> {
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
        if data.len() < VANILLA_HEADER_LEN || &data[0..4] != MAGIC {
            return Err(Md2Error::BadMagic);
        }

        let version = read_i32(data, 4);
        let ofs_skins = read_i32(data, 44) as usize;
        let ofs_st = read_i32(data, 48) as usize;
        let ofs_tris = read_i32(data, 52) as usize;
        let ofs_frames = read_i32(data, 56) as usize;
        let ofs_glcmds = read_i32(data, 60) as usize;

        let has_extended = ofs_skins >= EXTENDED_HEADER_LEN && data.len() >= EXTENDED_HEADER_LEN;
        let (num_surfaces, ofs_surfaces, resolution, num_tags, ofs_tags) = if has_extended {
            (
                read_i32(data, 68),
                read_i32(data, 72) as usize,
                [read_f32(data, 76), read_f32(data, 80), read_f32(data, 84)],
                read_i32(data, 88),
                read_i32(data, 92) as usize,
            )
        } else {
            (0, 0, [1.0, 1.0, 1.0], 0, 0)
        };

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
            num_surfaces,
            resolution,
            num_tags,
        };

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
                Ok(TexCoord {
                    s: read_i16(data, off),
                    t: read_i16(data, off + 2),
                })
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

                let scale = [
                    read_f32(frame_bytes, 0),
                    read_f32(frame_bytes, 4),
                    read_f32(frame_bytes, 8),
                ];
                let translate = [
                    read_f32(frame_bytes, 12),
                    read_f32(frame_bytes, 16),
                    read_f32(frame_bytes, 20),
                ];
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
                        Vertex {
                            position,
                            extra: raw[pos_bytes..].to_vec(),
                        }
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

        let skin_strip_counts = if has_extended && header.num_surfaces > 0 {
            (0..header.num_surfaces as usize)
                .map(|i| {
                    let off = ofs_surfaces + i * 2;
                    slice_at(data, off, 2, "skin_strip_counts")?;
                    Ok(read_u16(data, off))
                })
                .collect::<Result<_, Md2Error>>()?
        } else {
            Vec::new()
        };

        let tags = if has_extended && header.num_tags > 0 && ofs_tags > 0 {
            (0..header.num_tags as usize)
                .map(|i| {
                    let off = ofs_tags + i * TAG_RECORD_LEN;
                    let rec = slice_at(data, off, TAG_RECORD_LEN, "tagged_surface")?;
                    Ok(TaggedSurface {
                        name: nul_trimmed(&rec[0..8]),
                        tri_index: read_u32(rec, 8),
                    })
                })
                .collect::<Result<_, Md2Error>>()?
        } else {
            Vec::new()
        };

        Ok(Md2Model {
            header,
            skins,
            texcoords,
            triangles,
            frames,
            glcmds,
            skin_strip_counts,
            tags,
        })
    }

    /// Splits the model's `glcmds` stream into per-skin [`SurfaceGroup`]s using
    /// [`Md2Model::skin_strip_counts`], re-triangulating each `GL_TRIANGLE_STRIP`
    /// and `GL_TRIANGLE_FAN` with exact winding and full-precision float UVs.
    ///
    /// Falls back to a single skin-0 group built from `triangles` + `texcoords`
    /// if `glcmds` or `skin_strip_counts` is empty (e.g. synthetic test models).
    pub fn surface_groups(&self) -> Vec<SurfaceGroup> {
        if !self.glcmds.is_empty() && !self.skin_strip_counts.is_empty() {
            let mut groups = Vec::with_capacity(self.skin_strip_counts.len());
            let mut cursor = 0usize;

            for (skin_index, &strip_count) in self.skin_strip_counts.iter().enumerate() {
                let mut triangles = Vec::new();
                for _ in 0..strip_count {
                    let Some(&count) = self.glcmds.get(cursor) else {
                        break;
                    };
                    cursor += 1;
                    if count == 0 {
                        break;
                    }
                    let is_fan = count < 0;
                    let n = count.unsigned_abs() as usize;
                    if cursor + n * 3 > self.glcmds.len() {
                        break;
                    }
                    let corners: Vec<SurfaceCorner> = (0..n)
                        .map(|k| {
                            let s = f32::from_bits(self.glcmds[cursor + k * 3] as u32);
                            let t = f32::from_bits(self.glcmds[cursor + k * 3 + 1] as u32);
                            let v = self.glcmds[cursor + k * 3 + 2] as u16;
                            SurfaceCorner {
                                vertex_index: v,
                                uv: [s, t],
                            }
                        })
                        .collect();
                    cursor += n * 3;

                    if is_fan {
                        for k in 1..n.saturating_sub(1) {
                            triangles.push(SurfaceTriangle {
                                corners: [corners[0], corners[k], corners[k + 1]],
                            });
                        }
                    } else {
                        for k in 0..n.saturating_sub(2) {
                            let tri = if k % 2 == 0 {
                                [corners[k], corners[k + 1], corners[k + 2]]
                            } else {
                                [corners[k + 1], corners[k], corners[k + 2]]
                            };
                            triangles.push(SurfaceTriangle { corners: tri });
                        }
                    }
                }
                groups.push(SurfaceGroup {
                    skin_index,
                    strip_count,
                    triangles,
                });
            }
            return groups;
        }

        // Fallback for models without glcmds / skin_strip_counts (e.g. synthetic tests).
        let skinw = (self.header.skinwidth as f32).max(1.0);
        let skinh = (self.header.skinheight as f32).max(1.0);
        let triangles = self
            .triangles
            .iter()
            .map(|tri| SurfaceTriangle {
                corners: std::array::from_fn(|i| {
                    let tc = self.texcoords[tri.st_indices[i] as usize];
                    SurfaceCorner {
                        vertex_index: tri.vertex_indices[i],
                        uv: [tc.s as f32 / skinw, tc.t as f32 / skinh],
                    }
                }),
            })
            .collect();
        vec![SurfaceGroup {
            skin_index: 0,
            strip_count: 0,
            triangles,
        }]
    }

    /// Looks up a [`TaggedSurface`] by name (case-insensitive, since retail
    /// models mix e.g. `"Weap_A"` / `"weap_a"` and `"Effect_1"` / `"effect_1"`).
    pub fn tag(&self, name: &str) -> Option<&TaggedSurface> {
        self.tags.iter().find(|t| t.name.eq_ignore_ascii_case(name))
    }

    /// Evaluates the orthonormal [`TagFrame`] for the named tag on `frame_index`.
    /// Returns `None` if the tag doesn't exist, `frame_index` is out of range,
    /// or the tag triangle is degenerate on that frame.
    pub fn tag_frame(&self, frame_index: usize, name: &str) -> Option<TagFrame> {
        let tag = self.tag(name)?;
        let frame = self.frames.get(frame_index)?;
        let tri = self.triangles.get(tag.tri_index as usize)?;
        let p0 = frame.vertices.get(tri.vertex_indices[0] as usize)?.position;
        let p1 = frame.vertices.get(tri.vertex_indices[1] as usize)?.position;
        let p2 = frame.vertices.get(tri.vertex_indices[2] as usize)?.position;
        TagFrame::from_triangle(p0, p1, p2)
    }

    /// Evaluates the orthonormal [`TagFrame`] for the named tag using caller-supplied
    /// vertex positions (e.g. after applying `.mda` morphs or frame interpolation).
    pub fn tag_frame_from_positions(&self, positions: &[[f32; 3]], name: &str) -> Option<TagFrame> {
        let tag = self.tag(name)?;
        let tri = self.triangles.get(tag.tri_index as usize)?;
        let p0 = *positions.get(tri.vertex_indices[0] as usize)?;
        let p1 = *positions.get(tri.vertex_indices[1] as usize)?;
        let p2 = *positions.get(tri.vertex_indices[2] as usize)?;
        TagFrame::from_triangle(p0, p1, p2)
    }
}
