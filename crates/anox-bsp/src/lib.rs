//! Reader for Anachronox's map format: `*.bsp` entries inside `MAPS.dat`
//! (an [`anox_adat`](https://docs.rs/anox-adat) archive).
//!
//! Unlike `ADAT`, this format is **not** proprietary: it is byte-identical
//! to id Software's `IBSP` version 38 ("Quake II BSP"), confirmed
//! empirically against every one of the 98 real retail maps (see
//! `examples/validate.rs`) - every lump's record size divides its byte
//! length evenly with zero remainder, including `TEXINFO` (76 bytes),
//! which was the lump most likely to have been extended by Ion Storm's
//! engine fork. It wasn't. No lump in any real map diverges from the
//! vanilla public spec in header layout, lump count, lump order, or
//! record size.
//!
//! This crate takes raw bytes (`&[u8]`) rather than depending on
//! `anox-adat` directly - callers pull the bytes out of `MAPS.dat`
//! themselves via `AdatArchive::extract`.
//!
//! # Binary layout
//!
//! ```text
//! [0..4)    magic: b"IBSP"
//! [4..8)    i32 LE version, always 38
//! [8..160)  19 lump directory entries, 8 bytes each:
//!             0..4  u32 LE offset  - absolute byte offset into the file
//!             4..8  u32 LE length  - byte length of the lump
//! ```
//!
//! Lump order and per-record struct, `0` meaning "raw bytes, no fixed
//! record size":
//!
//! ```text
//!  0 ENTITIES     raw ASCII text: `{ "key" "value" ... }` blocks, one
//!                 per entity, NUL-terminated. Not a fixed-size record.
//!  1 PLANES       20 bytes: vec3 normal, f32 dist, i32 type
//!  2 VERTICES     12 bytes: vec3 point
//!  3 VISIBILITY   raw bytes (PVS/PHS cluster bitmask data - standard id Tech 2
//!                 `dvis_t` + RLE encoding, confirmed across all 98 retail maps
//!                 via [`BspFile::pvs`])
//!  4 NODES        28 bytes: i32 plane_num, [i32;2] children,
//!                 [i16;3] mins, [i16;3] maxs, u16 first_face, u16 num_faces
//!  5 TEXINFO      76 bytes: [[f32;4];2] vecs, i32 flags, i32 value,
//!                 [u8;32] texture (NUL-padded ASCII), i32 next_texinfo
//!  6 FACES        20 bytes: u16 plane_num, i16 side, i32 first_edge,
//!                 i16 num_edges, i16 texinfo, [u8;4] styles, i32 light_ofs
//!  7 LIGHTING     raw RGB8 lightmap luxels (3 bytes per luxel, 16x16 texture
//!                 units per luxel, per-face extents and styles — confirmed
//!                 across all 98 retail maps via [`BspFile::face_lightmap`])
//!  8 LEAFS        28 bytes: i32 contents, i16 cluster, i16 area,
//!                 [i16;3] mins, [i16;3] maxs, u16 first_leaf_face,
//!                 u16 num_leaf_faces, u16 first_leaf_brush, u16 num_leaf_brushes
//!  9 LEAFFACES    2 bytes: u16 face index
//! 10 LEAFBRUSHES  2 bytes: u16 brush index
//! 11 EDGES        4 bytes: [u16;2] vertex indices
//! 12 SURFEDGES    4 bytes: i32 (signed edge index; negative = reversed winding)
//! 13 MODELS       48 bytes: vec3 mins, vec3 maxs, vec3 origin,
//!                 i32 head_node, i32 first_face, i32 num_faces
//! 14 BRUSHES      12 bytes: i32 first_side, i32 num_sides, i32 contents
//! 15 BRUSHSIDES   4 bytes: u16 plane_num, i16 texinfo
//! 16 POP          raw bytes, fixed 256-byte table, unparsed - confirmed
//!                 byte-identical (all zero) across every one of the 98
//!                 real retail maps, i.e. genuinely unused dead data in
//!                 this retail build, not missing map-specific content
//! 17 AREAS        8 bytes: i32 num_area_portals, i32 first_area_portal
//! 18 AREAPORTALS  8 bytes: i32 portal_num, i32 other_area
//! ```

use std::collections::HashMap;

/// A 3D vector of `f32`s, as stored in `VERTICES`, `PLANES`, and `MODELS`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Plane {
    pub normal: Vec3,
    pub dist: f32,
    pub plane_type: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct Node {
    pub plane_num: i32,
    pub children: [i32; 2],
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub first_face: u16,
    pub num_faces: u16,
}

#[derive(Debug, Clone)]
pub struct TexInfo {
    pub vecs: [[f32; 4]; 2],
    pub flags: i32,
    pub value: i32,
    /// NUL-terminated ASCII texture name, decoded from the 32-byte field.
    pub texture: String,
    pub next_texinfo: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct Face {
    pub plane_num: u16,
    pub side: i16,
    pub first_edge: i32,
    pub num_edges: i16,
    pub texinfo: i16,
    pub styles: [u8; 4],
    pub light_ofs: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct Leaf {
    pub contents: i32,
    pub cluster: i16,
    pub area: i16,
    pub mins: [i16; 3],
    pub maxs: [i16; 3],
    pub first_leaf_face: u16,
    pub num_leaf_faces: u16,
    pub first_leaf_brush: u16,
    pub num_leaf_brushes: u16,
}

#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub v: [u16; 2],
}

#[derive(Debug, Clone, Copy)]
pub struct Model {
    pub mins: Vec3,
    pub maxs: Vec3,
    pub origin: Vec3,
    pub head_node: i32,
    pub first_face: i32,
    pub num_faces: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct Brush {
    pub first_side: i32,
    pub num_sides: i32,
    pub contents: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct BrushSide {
    pub plane_num: u16,
    pub texinfo: i16,
}

#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub num_area_portals: i32,
    pub first_area_portal: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct AreaPortal {
    pub portal_num: i32,
    pub other_area: i32,
}

/// A parsed `IBSP` v38 map, with every typed lump decoded up front.
#[derive(Debug, Clone)]
pub struct BspFile {
    /// Raw ENTITIES lump text: `{ "key" "value" ... }` blocks.
    pub entities: String,
    pub planes: Vec<Plane>,
    pub vertices: Vec<Vec3>,
    /// Raw VISIBILITY bytes. Use [`BspFile::pvs`] for the decoded PVS data.
    pub visibility: Vec<u8>,
    pub nodes: Vec<Node>,
    pub texinfo: Vec<TexInfo>,
    pub faces: Vec<Face>,
    /// Raw LIGHTING bytes (RGB8 lightmaps, 3 bytes per luxel). Use
    /// [`BspFile::face_lightmap`] to extract a face's lightmap slice and
    /// luxel extents.
    pub lighting: Vec<u8>,
    pub leafs: Vec<Leaf>,
    pub leaf_faces: Vec<u16>,
    pub leaf_brushes: Vec<u16>,
    pub edges: Vec<Edge>,
    pub surf_edges: Vec<i32>,
    pub models: Vec<Model>,
    pub brushes: Vec<Brush>,
    pub brush_sides: Vec<BrushSide>,
    /// Raw POP bytes (fixed 256-byte table), unparsed.
    pub pop: Vec<u8>,
    pub areas: Vec<Area>,
    pub area_portals: Vec<AreaPortal>,
}

/// Standard id Tech 2 `CONTENTS_SOLID` flag (`bspfile.h`), unchanged here —
/// `anox-bsp`'s lump layout matches vanilla Quake II exactly (see module
/// docs), and this was confirmed by using it below to find real open space
/// next to a `zordos.bsp` `info_player_start` entity for renderer camera
/// placement, which only produced a sane (non-wall-embedded) result once
/// solidity was checked against this exact bit.
pub const CONTENTS_SOLID: i32 = 1;

/// Standard id Tech 2 `SURF_*` bitflags stored in [`TexInfo::flags`].
///
/// Confirmed across all 98 retail maps (`examples/validate.rs`):
/// - `SURF_SKY` (`0x4`) and `SURF_WARP` (`0x8`) surfaces are never lightmapped
///   (`qrad` leaves their `light_ofs` at `0` rather than `-1`; zero `SURF_SKY`
///   faces across all 98 maps have a positive `light_ofs`).
/// - `SURF_NODRAW` (`0x80`) marks non-rendered brush faces (including the few
///   worldspawn trigger/clip faces in `greattree.bsp` and `whitendon.bsp`).
pub const SURF_LIGHT: i32 = 0x1;
pub const SURF_SLICK: i32 = 0x2;
pub const SURF_SKY: i32 = 0x4;
pub const SURF_WARP: i32 = 0x8;
pub const SURF_TRANS33: i32 = 0x10;
pub const SURF_TRANS66: i32 = 0x20;
pub const SURF_FLOWING: i32 = 0x40;
pub const SURF_NODRAW: i32 = 0x80;

/// Texture-space step per lightmap luxel (standard Quake II `16` units).
/// Confirmed across all 98 retail maps: with this step and 3-byte RGB luxels,
/// every non-`SURF_SKY`/non-`SURF_WARP` lit face stays strictly in bounds of
/// `BspFile::lighting`, and the maximum lightmap end offset equals
/// `BspFile::lighting.len()` exactly in all 98/98 maps.
pub const LIGHTMAP_LUXEL_SIZE: f32 = 16.0;

/// Decoded lightmap metadata and borrowed RGB8 luxel bytes for one [`Face`].
///
/// Follows the standard id Tech 2 (`IBSP` v38) lightmap layout: luxels are
/// sampled every 16 texture units across the face's quantized `[min_s, max_s]`
/// × `[min_t, max_t]` bounding box, stored as packed RGB8 (`3` bytes per luxel)
/// sequentially for each active lightstyle in `face.styles` (terminated by
/// `255`).
#[derive(Debug, Clone, Copy)]
pub struct FaceLightmap<'a> {
    pub width: u32,
    pub height: u32,
    /// Minimum S texture coordinate quantized down to a multiple of 16.
    pub min_s: i32,
    /// Minimum T texture coordinate quantized down to a multiple of 16.
    pub min_t: i32,
    /// Number of active lightstyles (`1..=4`) stored back-to-back in `rgb_styles`.
    pub num_styles: usize,
    /// Raw RGB8 bytes for all active styles: `width * height * 3 * num_styles` bytes.
    pub rgb_styles: &'a [u8],
}

impl<'a> FaceLightmap<'a> {
    /// Returns the `width * height * 3` RGB8 slice for one lightstyle slot
    /// (`0..self.num_styles`).
    pub fn style_rgb(&self, style_index: usize) -> Option<&'a [u8]> {
        if style_index >= self.num_styles {
            return None;
        }
        let stride = (self.width as usize) * (self.height as usize) * 3;
        let start = style_index * stride;
        self.rgb_styles.get(start..start + stride)
    }

    /// Sums all active lightstyles into a single RGB8 buffer (`width * height * 3`
    /// bytes), saturating per channel at `255`. For single-style faces this is
    /// identical to style 0.
    pub fn composite_rgb(&self) -> Vec<u8> {
        let stride = (self.width as usize) * (self.height as usize) * 3;
        let mut out = self.rgb_styles[..stride].to_vec();
        for style in 1..self.num_styles {
            let src = &self.rgb_styles[style * stride..(style + 1) * stride];
            for (dst, &val) in out.iter_mut().zip(src.iter()) {
                *dst = dst.saturating_add(val);
            }
        }
        out
    }

    /// Converts unnormalized face texture coordinates `(s, t)` into luxel-space
    /// coordinates clamped to texel centers `[0.5 .. width - 0.5]` ×
    /// `[0.5 .. height - 0.5]`, matching id Tech 2's half-luxel offset so
    /// bilinear atlas sampling never bleeds across neighboring faces.
    pub fn texel_coords(&self, s: f32, t: f32) -> [f32; 2] {
        let u = ((s - self.min_s as f32) / LIGHTMAP_LUXEL_SIZE + 0.5)
            .clamp(0.5, self.width as f32 - 0.5);
        let v = ((t - self.min_t as f32) / LIGHTMAP_LUXEL_SIZE + 0.5)
            .clamp(0.5, self.height as f32 - 0.5);
        [u, v]
    }
}

impl BspFile {
    /// Index range into `self.faces` covering the static worldspawn geometry
    /// (`models[0]`), excluding brush-entity submodels (`models[1..]`, such as
    /// `trigger_changelevel`, doors, and moving platforms).
    pub fn world_face_range(&self) -> std::ops::Range<usize> {
        let Some(world) = self.models.first() else {
            return 0..0;
        };
        let start = (world.first_face.max(0) as usize).min(self.faces.len());
        let end = start
            .saturating_add(world.num_faces.max(0) as usize)
            .min(self.faces.len());
        start..end
    }

    /// Extracts the baked RGB8 lightmap for `faces[face_index]`, or `None` if
    /// the face is unlit (`light_ofs < 0`, zero active styles, `SURF_SKY` or
    /// `SURF_WARP` surface, degenerate edge loop, or out-of-range offset).
    pub fn face_lightmap(&self, face_index: usize) -> Option<FaceLightmap<'_>> {
        let face = self.faces.get(face_index)?;
        if face.light_ofs < 0 || face.num_edges < 3 || face.texinfo < 0 {
            return None;
        }
        let ti = self.texinfo.get(face.texinfo as usize)?;
        if (ti.flags & (SURF_SKY | SURF_WARP)) != 0 {
            return None;
        }
        let num_styles = face.styles.iter().take_while(|&&s| s != 255).count();
        if num_styles == 0 {
            return None;
        }

        let (mut min_s, mut max_s) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut min_t, mut max_t) = (f32::INFINITY, f32::NEG_INFINITY);
        for i in 0..face.num_edges as usize {
            let se = *self.surf_edges.get(face.first_edge as usize + i)?;
            let vi = if se >= 0 {
                self.edges.get(se as usize)?.v[0]
            } else {
                self.edges.get((-se) as usize)?.v[1]
            };
            let v = *self.vertices.get(vi as usize)?;
            let s = v.x * ti.vecs[0][0] + v.y * ti.vecs[0][1] + v.z * ti.vecs[0][2] + ti.vecs[0][3];
            let t = v.x * ti.vecs[1][0] + v.y * ti.vecs[1][1] + v.z * ti.vecs[1][2] + ti.vecs[1][3];
            min_s = min_s.min(s);
            max_s = max_s.max(s);
            min_t = min_t.min(t);
            max_t = max_t.max(t);
        }

        let bmin_s = (min_s / LIGHTMAP_LUXEL_SIZE).floor() as i32;
        let bmax_s = (max_s / LIGHTMAP_LUXEL_SIZE).ceil() as i32;
        let bmin_t = (min_t / LIGHTMAP_LUXEL_SIZE).floor() as i32;
        let bmax_t = (max_t / LIGHTMAP_LUXEL_SIZE).ceil() as i32;
        let width = (bmax_s - bmin_s + 1).max(1) as u32;
        let height = (bmax_t - bmin_t + 1).max(1) as u32;

        let start = face.light_ofs as usize;
        let byte_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(3)?
            .checked_mul(num_styles)?;
        let end = start.checked_add(byte_len)?;
        let rgb_styles = self.lighting.get(start..end)?;

        Some(FaceLightmap {
            width,
            height,
            min_s: bmin_s * (LIGHTMAP_LUXEL_SIZE as i32),
            min_t: bmin_t * (LIGHTMAP_LUXEL_SIZE as i32),
            num_styles,
            rgb_styles,
        })
    }

    /// Classifies `point` by walking the BSP tree from `models[0]`'s
    /// (worldspawn's) head node, returning the [`Leaf`] it falls into.
    /// Standard id Tech 2 convention: a node's `children[i] >= 0` is
    /// another node index; `children[i] < 0` encodes a leaf index as
    /// `-(children[i]) - 1`. Panics if the model/node/leaf indices are out
    /// of range for this file (would indicate a malformed BSP, not normal
    /// runtime input).
    pub fn leaf_at(&self, point: Vec3) -> &Leaf {
        self.leaf_at_in(self.models[0].head_node, point)
    }

    /// Like [`leaf_at`](Self::leaf_at), but walks the tree rooted at an
    /// arbitrary `head_node` — e.g. a brush submodel's own
    /// `models[k].head_node` (as passed to [`trace_box`](Self::trace_box)),
    /// whose geometry `point` must be expressed in to match (brush
    /// submodels without an entity `"origin"` key store geometry directly
    /// in world space; confirmed for all 104 retail `trigger_changelevel`
    /// brushes, whose models also all have `Model::origin == 0`).
    pub fn leaf_at_in(&self, head_node: i32, point: Vec3) -> &Leaf {
        let mut index = head_node;
        loop {
            if index < 0 {
                let leaf_index = (-index - 1) as usize;
                return &self.leafs[leaf_index];
            }
            let node = &self.nodes[index as usize];
            let plane = &self.planes[node.plane_num as usize];
            let dist =
                point.x * plane.normal.x + point.y * plane.normal.y + point.z * plane.normal.z
                    - plane.dist;
            index = if dist >= 0.0 {
                node.children[0]
            } else {
                node.children[1]
            };
        }
    }

    /// Exact point-in-brush test for one submodel: walks
    /// `models[model_index]`'s tree to `point`'s leaf (in the same
    /// coordinate space as [`leaf_at_in`](Self::leaf_at_in)) and reports
    /// whether the point is inside any of that leaf's brushes.
    ///
    /// Two cases, both confirmed across all 104 retail
    /// `trigger_changelevel` brushes: tree submodels subdivide leaves by
    /// brush planes, so a [`CONTENTS_SOLID`] leaf already means "inside"
    /// (98/104 triggers); single-leaf submodels (`head_node < 0`, one
    /// 6-sided brush whose `contents = 0x08010000` has the solid bit
    /// clear — 6/104 triggers) classify every point into the same leaf,
    /// so containment is decided by testing the point against each leaf
    /// brush's side planes instead. Returns `false` for an out-of-range
    /// `model_index` rather than panicking.
    pub fn point_in_model(&self, model_index: usize, point: Vec3) -> bool {
        let Some(model) = self.models.get(model_index) else {
            return false;
        };
        let leaf = self.leaf_at_in(model.head_node, point);
        if leaf.contents & CONTENTS_SOLID != 0 {
            return true;
        }
        let first = leaf.first_leaf_brush as usize;
        let count = leaf.num_leaf_brushes as usize;
        for bi in first..first + count {
            let Some(&brush_index) = self.leaf_brushes.get(bi) else {
                continue;
            };
            let Some(brush) = self.brushes.get(brush_index as usize) else {
                continue;
            };
            if brush.num_sides <= 0 {
                continue;
            }
            let side_first = brush.first_side.max(0) as usize;
            let inside = (side_first..side_first + brush.num_sides as usize).all(|si| {
                let Some(side) = self.brush_sides.get(si) else {
                    return false;
                };
                let Some(plane) = self.planes.get(side.plane_num as usize) else {
                    return false;
                };
                point.x * plane.normal.x + point.y * plane.normal.y + point.z * plane.normal.z
                    - plane.dist
                    <= 0.0
            });
            if inside {
                return true;
            }
        }
        false
    }

    /// Decodes the `VISIBILITY` lump into a queryable [`Pvs`] (potentially
    /// visible set), or `None` if the lump is empty (e.g. a tiny test map
    /// with no real PVS data) or malformed.
    ///
    /// Standard id Tech 2 `dvis_t` layout, confirmed against all 98 real
    /// retail maps (see `examples/validate.rs`): a `i32 LE numclusters`
    /// header, then `numclusters` pairs of `(i32 LE pvs_offset, i32 LE
    /// phs_offset)` - both offsets relative to the start of the
    /// `VISIBILITY` lump - followed by the actual bitmask data, one
    /// run-length-encoded row per cluster at its `pvs_offset`: a `0x00`
    /// byte means "N literal zero bytes follow, where N is the next
    /// byte"; any other byte is 8 literal visibility bits (bit `i` of the
    /// byte at vector-byte-offset `j` means cluster `j*8+i` is visible).
    /// Confirmed across all 98 real maps: every cluster sees itself (the
    /// diagonal bit is always set), every decoded row is exactly
    /// `ceil(numclusters/8)` bytes, and every `pvs_offset` stays in-bounds.
    pub fn pvs(&self) -> Option<Pvs> {
        let data = &self.visibility;
        if data.len() < 4 {
            return None;
        }
        let num_clusters = ri32(data, 0);
        if num_clusters <= 0 {
            return None;
        }
        let num_clusters = num_clusters as usize;
        let row_bytes = num_clusters.div_ceil(8);

        let mut rows = Vec::with_capacity(num_clusters);
        for i in 0..num_clusters {
            let hdr_off = 4 + i * 8;
            if hdr_off + 4 > data.len() {
                return None;
            }
            let pvs_offset = ri32(data, hdr_off);
            if pvs_offset < 0 {
                return None;
            }
            rows.push(decompress_vis_row(data, pvs_offset as usize, row_bytes)?);
        }

        Some(Pvs { num_clusters, rows })
    }
}

/// Run-length-decodes one cluster's PVS/PHS bitmask row starting at
/// absolute byte offset `start` within `data`, stopping once `row_bytes`
/// output bytes have been produced. Returns `None` on a malformed/
/// out-of-bounds encoding (e.g. a zero-run count of `0`, which would never
/// terminate, or running off the end of `data` before `row_bytes` bytes
/// are produced).
fn decompress_vis_row(data: &[u8], mut src: usize, row_bytes: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(row_bytes);
    while out.len() < row_bytes {
        let b = *data.get(src)?;
        if b == 0 {
            let count = *data.get(src + 1)? as usize;
            if count == 0 {
                return None;
            }
            src += 2;
            out.resize(row_bytes.min(out.len() + count), 0);
        } else {
            out.push(b);
            src += 1;
        }
    }
    Some(out)
}

/// A decoded `VISIBILITY` lump: for each cluster, which other clusters
/// are potentially visible from it. See [`BspFile::pvs`] for the format.
#[derive(Debug, Clone)]
pub struct Pvs {
    num_clusters: usize,
    rows: Vec<Vec<u8>>,
}

impl Pvs {
    pub fn num_clusters(&self) -> usize {
        self.num_clusters
    }

    /// Whether `to_cluster` is potentially visible from `from_cluster`.
    /// Returns `true` (fail open, never cull) if either cluster is
    /// negative (the standard id Tech 2 "no cluster" sentinel, e.g. a
    /// solid leaf) or out of range for this `Pvs` - a renderer should
    /// never drop geometry it can't actually prove is invisible.
    pub fn visible(&self, from_cluster: i16, to_cluster: i16) -> bool {
        if from_cluster < 0 || to_cluster < 0 {
            return true;
        }
        let (from, to) = (from_cluster as usize, to_cluster as usize);
        if from >= self.rows.len() || to >= self.num_clusters {
            return true;
        }
        (self.rows[from][to / 8] & (1 << (to % 8))) != 0
    }
}

/// Result of a swept box/ray trace via [`BspFile::trace_box`].
#[derive(Debug, Clone, Copy)]
pub struct TraceResult {
    /// Fraction of the `start..end` segment traveled before the trace
    /// stopped: `1.0` means it reached `end` with no obstruction.
    pub fraction: f32,
    /// `start.lerp(end, fraction)` - the farthest point actually reached.
    pub end_pos: Vec3,
    /// The surface normal of whatever was hit, if the trace was blocked
    /// before reaching `end` (`fraction < 1.0`).
    pub normal: Option<Vec3>,
    /// `true` if `start` (expanded by the trace box) was already
    /// overlapping solid geometry - a degenerate case (e.g. the mover is
    /// already stuck) the caller should handle explicitly rather than
    /// trust `fraction`/`normal`.
    pub start_solid: bool,
}

impl Vec3 {
    fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3 {
            x: self.x - o.x,
            y: self.y - o.y,
            z: self.z - o.z,
        }
    }
    fn add(self, o: Vec3) -> Vec3 {
        Vec3 {
            x: self.x + o.x,
            y: self.y + o.y,
            z: self.z + o.z,
        }
    }
    fn scale(self, s: f32) -> Vec3 {
        Vec3 {
            x: self.x * s,
            y: self.y * s,
            z: self.z * s,
        }
    }
    fn lerp(self, o: Vec3, t: f32) -> Vec3 {
        self.add(o.sub(self).scale(t))
    }
    fn get(self, axis: usize) -> f32 {
        match axis {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }
}

const DIST_EPSILON: f32 = 0.03125; // matches id Tech 2's CM_RecursiveHullCheck

struct TraceCtx<'a> {
    bsp: &'a BspFile,
    /// The trace box's 8 corner offsets relative to the moving point
    /// (`start`/`end` trace the box center). For an axis-aligned box
    /// these are the `mins`/`maxs` combinations; for an oriented box
    /// they are the rotated corners. Plane support in
    /// `clip_box_to_brush` is the corner minimizing dot with the plane
    /// normal, which reduces exactly to the classic per-component
    /// mins/maxs choice for axis-aligned boxes.
    corners: [Vec3; 8],
    extents: [f32; 3], // per-axis max |corner component|, for the fast axial-plane node test
    // The ORIGINAL, full start/end points for the whole trace - brushes are
    // always clipped against these, not the current recursive call's
    // node-local sub-segment (matching upstream CM_TraceToLeaf, where
    // trace_start/trace_end are globals untouched by CM_RecursiveHullCheck's
    // own p1/p2 subdivision).
    trace_start: Vec3,
    trace_end: Vec3,
    checked_brush: Vec<bool>,
    fraction: f32,
    normal: Option<Vec3>,
    start_solid: bool,
    all_solid: bool,
}

impl BspFile {
    /// Sweeps a box (given as local `mins`/`maxs` around a moving point,
    /// e.g. a player bounding box) from `start` to `end` through the BSP
    /// tree rooted at `head_node`, stopping at the first solid brush it
    /// touches. A faithful port of id Tech 2's `CM_RecursiveHullCheck` +
    /// `CM_ClipBoxToBrush` (the real algorithm Quake II uses for *any*
    /// box size, not a precompiled "hull" - it clips directly against
    /// `BRUSHES`/`BRUSHSIDES` planes, expanding each plane's distance by
    /// the box's projection onto its normal). Pass `models[0].head_node`
    /// for the static world, or any other `Model::head_node` to trace
    /// against one brush entity submodel's own small sub-tree in
    /// isolation (submodels are NOT part of the world tree - each has its
    /// own separate `head_node`/leafs, confirmed by `models[1..]`'s tiny
    /// leaf counts relative to `models[0]`).
    ///
    /// Confirmed correct by tracing real maps and checking physically
    /// sane results (see `examples/validate.rs`): a trace straight down
    /// from known open space over a real floor stops with a fraction
    /// `< 1.0` and a close-to-`+Z` normal; a trace down a known-open
    /// corridor with no floor/ceiling in the way returns `1.0`; a trace
    /// into a wall returns a hit whose normal has a negative dot product
    /// with the trace direction (it opposes the motion, as a surface
    /// being walked into should).
    pub fn trace_box(
        &self,
        head_node: i32,
        start: Vec3,
        end: Vec3,
        mins: Vec3,
        maxs: Vec3,
    ) -> TraceResult {
        let corners = [
            Vec3 {
                x: mins.x,
                y: mins.y,
                z: mins.z,
            },
            Vec3 {
                x: maxs.x,
                y: mins.y,
                z: mins.z,
            },
            Vec3 {
                x: mins.x,
                y: maxs.y,
                z: mins.z,
            },
            Vec3 {
                x: maxs.x,
                y: maxs.y,
                z: mins.z,
            },
            Vec3 {
                x: mins.x,
                y: mins.y,
                z: maxs.z,
            },
            Vec3 {
                x: maxs.x,
                y: mins.y,
                z: maxs.z,
            },
            Vec3 {
                x: mins.x,
                y: maxs.y,
                z: maxs.z,
            },
            Vec3 {
                x: maxs.x,
                y: maxs.y,
                z: maxs.z,
            },
        ];
        self.trace_box_oriented(head_node, start, end, corners)
    }

    /// Like [`trace_box`](Self::trace_box), but the swept box is an
    /// oriented box given by its 8 corner offsets relative to the
    /// moving point (`start`/`end` trace the box center). This is the
    /// Quake II `PM_ClipBoxToBrush` formulation: each brush plane is
    /// expanded by the box's support extent along its normal (the
    /// corner minimizing dot with the normal), which is exact for any
    /// box orientation. `trace_box` is the axis-aligned special case
    /// and delegates here, producing identical results.
    ///
    /// Primary use: collision against a rotating brush submodel
    /// (`func_door_rotating`) by rotating the trace (start, end, and
    /// box corners) into the submodel's local frame, tracing there,
    /// and rotating any hit normal back — fractions are invariant
    /// under the rigid transform.
    pub fn trace_box_oriented(
        &self,
        head_node: i32,
        start: Vec3,
        end: Vec3,
        corners: [Vec3; 8],
    ) -> TraceResult {
        let mut extents = [0.0f32; 3];
        for c in &corners {
            extents[0] = extents[0].max(c.x.abs());
            extents[1] = extents[1].max(c.y.abs());
            extents[2] = extents[2].max(c.z.abs());
        }
        let mut ctx = TraceCtx {
            bsp: self,
            corners,
            extents,
            trace_start: start,
            trace_end: end,
            checked_brush: vec![false; self.brushes.len()],
            fraction: 1.0,
            normal: None,
            start_solid: false,
            all_solid: false,
        };
        recursive_hull_check(&mut ctx, head_node, 0.0, 1.0, start, end);
        let fraction = if ctx.all_solid { 0.0 } else { ctx.fraction };
        TraceResult {
            fraction,
            end_pos: start.lerp(end, fraction),
            normal: ctx.normal,
            start_solid: ctx.start_solid,
        }
    }
}

fn trace_to_leaf(ctx: &mut TraceCtx, leaf_index: usize) {
    let leaf = &ctx.bsp.leafs[leaf_index];
    if leaf.contents & CONTENTS_SOLID == 0 {
        return;
    }
    let start = leaf.first_leaf_brush as usize;
    let end = (start + leaf.num_leaf_brushes as usize).min(ctx.bsp.leaf_brushes.len());
    for &brush_index in &ctx.bsp.leaf_brushes[start..end] {
        let brush_index = brush_index as usize;
        if ctx.checked_brush[brush_index] {
            continue;
        }
        ctx.checked_brush[brush_index] = true;
        let brush = &ctx.bsp.brushes[brush_index];
        if brush.contents & CONTENTS_SOLID == 0 {
            continue;
        }
        clip_box_to_brush(ctx, brush);
        if ctx.fraction == 0.0 {
            return;
        }
    }
}

/// Clips the trace stored in `ctx` against one brush's half-space planes
/// (`BrushSide::plane_num`, expanded by the box's projection onto each
/// plane's normal). Updates `ctx.fraction`/`ctx.normal` if this brush
/// blocks earlier than anything already found; sets `ctx.start_solid`
/// (and `ctx.all_solid` if the whole segment never exits the brush).
fn clip_box_to_brush(ctx: &mut TraceCtx, brush: &Brush) {
    if brush.num_sides <= 0 {
        return;
    }
    // Re-run per trace call against `trace_start`/`trace_end` held in the
    // outer recursive walk isn't how the real algorithm threads state -
    // it clips the CURRENT node-local segment, but brushes are tested
    // against the ORIGINAL full start/end, same as upstream CM_TraceToLeaf
    // (trace_start/trace_end are globals in the C source, not the
    // recursive call's local p1/p2) - stored on ctx for that reason.
    let (p1, p2) = (ctx.trace_start, ctx.trace_end);

    let mut enter_frac = -1.0f32;
    let mut leave_frac = 1.0f32;
    let mut clip_normal: Option<Vec3> = None;
    let mut get_out = false;
    let mut start_out = false;

    let bs_start = brush.first_side as usize;
    let bs_end = (bs_start + brush.num_sides as usize).min(ctx.bsp.brush_sides.len());
    for side in &ctx.bsp.brush_sides[bs_start..bs_end] {
        let plane = &ctx.bsp.planes[side.plane_num as usize];
        let n = plane.normal;
        // Support corner: the box corner minimizing dot(corner, n).
        // For an axis-aligned box this is exactly the classic
        // per-component mins/maxs choice; the dot value (all that
        // `dist` depends on) is identical either way.
        let mut ofs = ctx.corners[0];
        let mut ofs_dot = ofs.dot(n);
        for c in &ctx.corners[1..] {
            let d = c.dot(n);
            if d < ofs_dot {
                ofs = *c;
                ofs_dot = d;
            }
        }
        let dist = plane.dist - ofs.dot(n);

        let d1 = p1.dot(n) - dist;
        let d2 = p2.dot(n) - dist;

        if d2 > 0.0 {
            get_out = true;
        }
        if d1 > 0.0 {
            start_out = true;
        }
        if d1 > 0.0 && d2 >= d1 {
            return; // completely in front of this face: no intersection with the brush
        }
        if d1 <= 0.0 && d2 <= 0.0 {
            continue; // never in front of this face
        }

        if d1 > d2 {
            // entering this half-space
            let f = (d1 - DIST_EPSILON) / (d1 - d2);
            if f > enter_frac {
                enter_frac = f;
                clip_normal = Some(n);
            }
        } else {
            // leaving this half-space
            let f = (d1 + DIST_EPSILON) / (d1 - d2);
            if f < leave_frac {
                leave_frac = f;
            }
        }
    }

    if !start_out {
        ctx.start_solid = true;
        if !get_out {
            ctx.all_solid = true;
            ctx.fraction = 0.0;
        }
        return;
    }
    if enter_frac < leave_frac && enter_frac > -1.0 && enter_frac < ctx.fraction {
        ctx.fraction = enter_frac.max(0.0);
        ctx.normal = clip_normal;
    }
}

fn recursive_hull_check(
    ctx: &mut TraceCtx,
    node_index: i32,
    p1f: f32,
    p2f: f32,
    p1: Vec3,
    p2: Vec3,
) {
    if ctx.fraction <= p1f {
        return; // already hit something nearer
    }
    if node_index < 0 {
        let leaf_index = (-node_index - 1) as usize;
        trace_to_leaf(ctx, leaf_index);
        return;
    }

    let node = &ctx.bsp.nodes[node_index as usize];
    let plane = &ctx.bsp.planes[node.plane_num as usize];

    let (t1, t2, offset) = if plane.plane_type < 3 {
        let axis = plane.plane_type as usize;
        (
            p1.get(axis) - plane.dist,
            p2.get(axis) - plane.dist,
            ctx.extents[axis],
        )
    } else {
        let n = plane.normal;
        let t1 = p1.dot(n) - plane.dist;
        let t2 = p2.dot(n) - plane.dist;
        let off = (ctx.extents[0] * n.x).abs()
            + (ctx.extents[1] * n.y).abs()
            + (ctx.extents[2] * n.z).abs();
        (t1, t2, off)
    };

    if t1 >= offset && t2 >= offset {
        recursive_hull_check(ctx, node.children[0], p1f, p2f, p1, p2);
        return;
    }
    if t1 < -offset && t2 < -offset {
        recursive_hull_check(ctx, node.children[1], p1f, p2f, p1, p2);
        return;
    }

    let (side, frac, frac2) = if t1 < t2 {
        let idist = 1.0 / (t1 - t2);
        (
            1usize,
            ((t1 - offset + DIST_EPSILON) * idist).clamp(0.0, 1.0),
            ((t1 + offset + DIST_EPSILON) * idist).clamp(0.0, 1.0),
        )
    } else if t1 > t2 {
        let idist = 1.0 / (t1 - t2);
        (
            0usize,
            ((t1 + offset + DIST_EPSILON) * idist).clamp(0.0, 1.0),
            ((t1 - offset - DIST_EPSILON) * idist).clamp(0.0, 1.0),
        )
    } else {
        (0usize, 1.0, 0.0)
    };

    let mid_f1 = p1f + (p2f - p1f) * frac;
    let mid1 = p1.lerp(p2, frac);
    recursive_hull_check(ctx, node.children[side], p1f, mid_f1, p1, mid1);

    let mid_f2 = p1f + (p2f - p1f) * frac2;
    let mid2 = p1.lerp(p2, frac2);
    recursive_hull_check(ctx, node.children[side ^ 1], mid_f2, p2f, mid2, p2);
}

#[derive(Debug)]
pub enum BspError {
    Truncated,
    BadMagic,
    UnsupportedVersion(i32),
}

impl std::fmt::Display for BspError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BspError::Truncated => write!(
                f,
                "file is too short to contain a valid header/lump directory"
            ),
            BspError::BadMagic => write!(f, "not an IBSP file (bad magic)"),
            BspError::UnsupportedVersion(v) => {
                write!(f, "unsupported IBSP version: {v} (only 38 is known)")
            }
        }
    }
}

impl std::error::Error for BspError {}

const LUMP_COUNT: usize = 19;
const LUMP_ENTITIES: usize = 0;
const LUMP_PLANES: usize = 1;
const LUMP_VERTICES: usize = 2;
const LUMP_VISIBILITY: usize = 3;
const LUMP_NODES: usize = 4;
const LUMP_TEXINFO: usize = 5;
const LUMP_FACES: usize = 6;
const LUMP_LIGHTING: usize = 7;
const LUMP_LEAFS: usize = 8;
const LUMP_LEAFFACES: usize = 9;
const LUMP_LEAFBRUSHES: usize = 10;
const LUMP_EDGES: usize = 11;
const LUMP_SURFEDGES: usize = 12;
const LUMP_MODELS: usize = 13;
const LUMP_BRUSHES: usize = 14;
const LUMP_BRUSHSIDES: usize = 15;
const LUMP_POP: usize = 16;
const LUMP_AREAS: usize = 17;
const LUMP_AREAPORTALS: usize = 18;

fn ri32(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn ru32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn ri16(b: &[u8], off: usize) -> i16 {
    i16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}
fn ru16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}
fn rf32(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn rvec3(b: &[u8], off: usize) -> Vec3 {
    Vec3 {
        x: rf32(b, off),
        y: rf32(b, off + 4),
        z: rf32(b, off + 8),
    }
}

fn chunks<T>(lump: &[u8], rec_size: usize, read: impl FnMut(&[u8]) -> T) -> Vec<T> {
    lump.chunks_exact(rec_size).map(read).collect()
}

impl BspFile {
    pub fn parse(data: &[u8]) -> Result<Self, BspError> {
        if data.len() < 8 + LUMP_COUNT * 8 {
            return Err(BspError::Truncated);
        }
        if &data[0..4] != b"IBSP" {
            return Err(BspError::BadMagic);
        }
        let version = ri32(data, 4);
        if version != 38 {
            return Err(BspError::UnsupportedVersion(version));
        }

        let mut dir = [(0u32, 0u32); LUMP_COUNT];
        for (i, slot) in dir.iter_mut().enumerate() {
            let base = 8 + i * 8;
            *slot = (ru32(data, base), ru32(data, base + 4));
        }
        let lump = |index: usize| -> Result<&[u8], BspError> {
            let (offset, length) = dir[index];
            let (offset, length) = (offset as usize, length as usize);
            data.get(offset..offset + length).ok_or(BspError::Truncated)
        };

        let entities = String::from_utf8_lossy(lump(LUMP_ENTITIES)?)
            .trim_end_matches('\0')
            .to_string();

        let planes = chunks(lump(LUMP_PLANES)?, 20, |r| Plane {
            normal: rvec3(r, 0),
            dist: rf32(r, 12),
            plane_type: ri32(r, 16),
        });

        let vertices = chunks(lump(LUMP_VERTICES)?, 12, |r| rvec3(r, 0));

        let visibility = lump(LUMP_VISIBILITY)?.to_vec();

        let nodes = chunks(lump(LUMP_NODES)?, 28, |r| Node {
            plane_num: ri32(r, 0),
            children: [ri32(r, 4), ri32(r, 8)],
            mins: [ri16(r, 12), ri16(r, 14), ri16(r, 16)],
            maxs: [ri16(r, 18), ri16(r, 20), ri16(r, 22)],
            first_face: ru16(r, 24),
            num_faces: ru16(r, 26),
        });

        let texinfo = chunks(lump(LUMP_TEXINFO)?, 76, |r| {
            let mut vecs = [[0f32; 4]; 2];
            for (row, out_row) in vecs.iter_mut().enumerate() {
                for (col, out) in out_row.iter_mut().enumerate() {
                    *out = rf32(r, row * 16 + col * 4);
                }
            }
            let name_bytes = &r[40..72];
            let nul = name_bytes.iter().position(|&b| b == 0).unwrap_or(32);
            TexInfo {
                vecs,
                flags: ri32(r, 32),
                value: ri32(r, 36),
                texture: String::from_utf8_lossy(&name_bytes[..nul]).into_owned(),
                next_texinfo: ri32(r, 72),
            }
        });

        let faces = chunks(lump(LUMP_FACES)?, 20, |r| Face {
            plane_num: ru16(r, 0),
            side: ri16(r, 2),
            first_edge: ri32(r, 4),
            num_edges: ri16(r, 8),
            texinfo: ri16(r, 10),
            styles: [r[12], r[13], r[14], r[15]],
            light_ofs: ri32(r, 16),
        });

        let lighting = lump(LUMP_LIGHTING)?.to_vec();

        let leafs = chunks(lump(LUMP_LEAFS)?, 28, |r| Leaf {
            contents: ri32(r, 0),
            cluster: ri16(r, 4),
            area: ri16(r, 6),
            mins: [ri16(r, 8), ri16(r, 10), ri16(r, 12)],
            maxs: [ri16(r, 14), ri16(r, 16), ri16(r, 18)],
            first_leaf_face: ru16(r, 20),
            num_leaf_faces: ru16(r, 22),
            first_leaf_brush: ru16(r, 24),
            num_leaf_brushes: ru16(r, 26),
        });

        let leaf_faces = chunks(lump(LUMP_LEAFFACES)?, 2, |r| ru16(r, 0));
        let leaf_brushes = chunks(lump(LUMP_LEAFBRUSHES)?, 2, |r| ru16(r, 0));
        let edges = chunks(lump(LUMP_EDGES)?, 4, |r| Edge {
            v: [ru16(r, 0), ru16(r, 2)],
        });
        let surf_edges = chunks(lump(LUMP_SURFEDGES)?, 4, |r| ri32(r, 0));

        let models = chunks(lump(LUMP_MODELS)?, 48, |r| Model {
            mins: rvec3(r, 0),
            maxs: rvec3(r, 12),
            origin: rvec3(r, 24),
            head_node: ri32(r, 36),
            first_face: ri32(r, 40),
            num_faces: ri32(r, 44),
        });

        let brushes = chunks(lump(LUMP_BRUSHES)?, 12, |r| Brush {
            first_side: ri32(r, 0),
            num_sides: ri32(r, 4),
            contents: ri32(r, 8),
        });

        let brush_sides = chunks(lump(LUMP_BRUSHSIDES)?, 4, |r| BrushSide {
            plane_num: ru16(r, 0),
            texinfo: ri16(r, 2),
        });

        let pop = lump(LUMP_POP)?.to_vec();

        let areas = chunks(lump(LUMP_AREAS)?, 8, |r| Area {
            num_area_portals: ri32(r, 0),
            first_area_portal: ri32(r, 4),
        });

        let area_portals = chunks(lump(LUMP_AREAPORTALS)?, 8, |r| AreaPortal {
            portal_num: ri32(r, 0),
            other_area: ri32(r, 4),
        });

        Ok(BspFile {
            entities,
            planes,
            vertices,
            visibility,
            nodes,
            texinfo,
            faces,
            lighting,
            leafs,
            leaf_faces,
            leaf_brushes,
            edges,
            surf_edges,
            models,
            brushes,
            brush_sides,
            pop,
            areas,
            area_portals,
        })
    }
}

/// Parses the raw `ENTITIES` lump text into its `{ "key" "value" ... }`
/// blocks. Deliberately minimal: no escape-sequence handling, no nested
/// braces, no comments - just what the real lump actually contains
/// (confirmed against all 98 retail maps: flat key/value pairs, one
/// level of `{ }` nesting, values never contain a literal `"`). A key
/// repeated within one block keeps only the last occurrence.
pub fn parse_entities(text: &str) -> Vec<HashMap<String, String>> {
    let mut blocks = Vec::new();
    let mut current: Option<HashMap<String, String>> = None;
    let quoted = text.split('"');
    // Splitting on `"` alternates literal-text segments (even indices,
    // containing `{`/`}`/whitespace) and quoted-string segments (odd
    // indices, containing a key or a value) - walk both views together.
    let mut pending_key: Option<String> = None;
    for (field_index, segment) in quoted.enumerate() {
        if field_index.is_multiple_of(2) {
            // A literal (non-quoted) segment can contain a block's closing
            // `}` immediately followed by the next block's opening `{`
            // (the normal case between back-to-back entities, with no
            // quoted field in between) - walk brace events in order
            // rather than a single `contains` check, or the second event
            // gets silently dropped.
            for ch in segment.chars() {
                match ch {
                    '{' => {
                        current = Some(HashMap::new());
                        pending_key = None;
                    }
                    '}' => {
                        if let Some(block) = current.take() {
                            blocks.push(block);
                        }
                        pending_key = None;
                    }
                    _ => {}
                }
            }
        } else if let Some(map) = current.as_mut() {
            match pending_key.take() {
                None => pending_key = Some(segment.to_string()),
                Some(key) => {
                    map.insert(key, segment.to_string());
                }
            }
        }
    }
    blocks
}

/// Finds the `"origin"` of the first entity block with the given
/// `classname`, parsed as `"x y z"` space-separated floats (the standard
/// Quake-family entity format). Returns `None` if no such entity exists,
/// its `origin` key is missing, or `origin` doesn't parse as exactly 3
/// floats.
pub fn find_entity_origin(entities: &[HashMap<String, String>], classname: &str) -> Option<Vec3> {
    let origin = entities
        .iter()
        .find(|e| e.get("classname").map(String::as_str) == Some(classname))?
        .get("origin")?;
    let mut parts = origin.split_whitespace().map(str::parse::<f32>);
    let (x, y, z) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if parts.next().is_some() {
        return None;
    }
    Some(Vec3 { x, y, z })
}
