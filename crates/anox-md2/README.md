# anox-md2 — Anachronox MD2-variant model reader

Reader for Anachronox's model format: `*.md2` entries inside
`MODELS.dat` (an `anox_adat` archive) — the common model format for
the vast majority of the game's meshes. The magic (`IDP2`) matches
id Software's Quake II MD2, but the format is not vanilla MD2: the
header is extended from 68 to 96 bytes, the `version` field packs
vertex-precision flags, per-vertex records vary in stride, and two
extra tables follow `glcmds`. No public specification exists; the
layout was reverse-engineered from the retail files.

Part of the [MysTech](../../README.md) workspace, which reimplements
the Anachronox engine in Rust. Callers extract raw bytes via
`anox_adat::AdatArchive::extract` and hand them to `Md2Model::parse`;
this crate has no runtime dependencies of its own.

## Status

Validated against **all 1,953 real `.md2` entries** in the retail
`MODELS.dat`, with zero exceptions on the derived per-vertex record
size `(framesize - 40) / num_xyz`. `ofs_skins == 96` on all
1,953/1,953 files, `num_surfaces == num_skins` on all 1,953/1,953,
and every `tri_index` is `< num_tris` (3,656 tags across 1,923 files;
30 files have `num_tags == 0`). Re-triangulating `glcmds` reproduces
the `triangles` lump's vertex-index multiset for 1,947/1,953 files
(the remaining 6 carry one authoring-pipeline degenerate triangle).
Re-run the full-corpus check any time with:

```sh
cargo run --release --example validate -p anox-md2 -- /path/to/anoxdata/MODELS.dat
```

## Format

Only the differences from vanilla Quake II MD2 are listed here; the
authoritative spec is the module documentation in `src/lib.rs`.

- **Packed `version`**: low 16 bits are the base version
  (`base_version = version & 0xFFFF`; observed 15 on 1,943 files,
  14 on 9, 12 on 1), high 16 bits are precision `flags` (0, 1, 2).
- **Variable per-vertex records**, size `(framesize - 40) / num_xyz`,
  followed by trailing normal/lighting bytes kept verbatim as
  `Vertex::extra`:
  - `flags == 0` (1,341 files, 5 bytes/vertex): `[u8; 3]` + 2-byte normal.
  - `flags == 1` (539 files, 6 bytes/vertex; 8 in the v12
    `objects\sphere.md2`): 11-10-11 bitpacked `u32` + trailing normal.
  - `flags == 2` (73 files, 8 bytes/vertex): `[u16; 3]` + 2-byte normal.
- **Extended header `[68..96)`** (28 bytes): `num_surfaces` (i32,
  equals `num_skins`), `ofs_surfaces` (i32, equals
  `ofs_glcmds + num_glcmds * 4`), `resolution: [f32; 3]`
  (export/quantization scale, finite and positive on all 1,953
  files), `num_tags` (i32, `0..=28`), `ofs_tags` (i32).
- **Per-skin strip counts** at `ofs_surfaces`: `num_surfaces` × `u16`
  LE counts into `glcmds` (349 multi-skin models, up to 22 skins;
  counts sum to the exact total number of strips/fans).
- **Tagged surfaces** at `ofs_tags`: `num_tags` × 12-byte records
  (`[name: [u8; 8], tri_index: u32]`) — attachment points such as
  `Hand_L`, `Weap_A`, `glue_a`, `muzzle_1` and LightWave surface
  starts such as `Boots1`, `Hair`.
- Skins (64 bytes), texcoords (4 bytes), triangles (12 bytes), and
  the `glcmds` strip/fan encoding are byte-identical to vanilla MD2.
  The 30 files with `num_tags == 0` carry the explained `+1`
  `ofs_end` quirk (exporter wrote `ofs_end` one byte short).

## Usage

```rust
use anox_md2::{Md2Model, TagFrame};

let bytes: Vec<u8> = std::fs::read("model.md2")?;
let model = Md2Model::parse(&bytes)?;

println!(
    "{} frames, {} skins, {} tags",
    model.frames.len(),
    model.skins.len(),
    model.tags.len()
);

// Per-skin triangle groups with full-precision float UVs from glcmds,
// avoiding coarse i16 quantization on small skinwidth/skinheight models.
for group in model.surface_groups() {
    println!("skin {}: {} triangles", group.skin_index, group.triangles.len());
}

// Attachment frame for a tagged triangle on a given pose, and a rigid
// transform placing a child model's tag frame onto a parent's.
if let (Some(parent), Some(child)) =
    (model.tag_frame(0, "Weap_A"), model.tag_frame(0, "glue_a"))
{
    let m: [[f32; 4]; 4] = TagFrame::attach_transform(parent, child);
    let _ = m;
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

## API

| Item | Description |
| --- | --- |
| `Md2Model::parse(data)` | Parse the 96-byte header, skins, texcoords, triangles, frames (dequantized `scale * raw + translate`), `glcmds`, strip counts, and tags. |
| `Md2Model::surface_groups()` | Partition `glcmds` by `skin_strip_counts` into per-skin `SurfaceGroup`s with exact float UVs (falls back to `triangles` + `texcoords` when `glcmds` is empty). |
| `Md2Model::tag(name)` | Case-insensitive lookup of a `TaggedSurface` by name. |
| `Md2Model::tag_frame(frame_index, name)` | Orthonormal `TagFrame` for a tag on one frame (`None` if missing, out of range, or degenerate). |
| `Md2Model::tag_frame_from_positions(positions, name)` | Same, from caller-supplied positions (e.g. after morphs/interpolation). |
| `TagFrame::from_triangle(p0, p1, p2)` | Build a frame from three points (centroid origin, `x` along `p1-p0`, `z` face normal). |
| `TagFrame::attach_transform(parent, child)` | Column-major 4×4 rigid transform mapping a child tag frame onto a parent tag frame. |
| `Md2Model` fields | `header`, `skins`, `texcoords`, `triangles`, `frames`, `glcmds`, `skin_strip_counts`, `tags`. |
| `Md2Header` | `version`, `base_version`, `flags`, dimensions/counts, `num_surfaces`, `resolution`, `num_tags`. |
| `Md2Error` | `BadMagic`, `Truncated`, `IndivisibleVertexSize`. |

## Tests

```sh
cargo test -p anox-md2
```

Tests live in `tests/md2_test.rs` with four small real retail files
under `tests/fixtures/` (`tritest1.md2`, `psi-sphere.md2`,
`6sphere.md2`, `sphere.md2` — gitignored; retail assets are never
committed), covering all three vertex encodings. The full-corpus
regression check is `examples/validate.rs` (usage above).

## Dependencies

None at runtime. `anox-adat` is a dev-dependency only, used by the
validate example and tests to extract bytes from a real
`MODELS.dat`. The library takes raw `&[u8]` directly.

## See also

- [`src/lib.rs`](src/lib.rs) — the authoritative module documentation
  for this format, including the full binary layout and the
  `+1` `ofs_end` quirk.
- Top-level [`README.md`](../../README.md) — workspace overview and
  the full crate map.
