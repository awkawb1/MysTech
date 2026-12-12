# anox-bsp — Anachronox map (IBSP v38) reader

Reader for Anachronox's `*.bsp` map entries, which live inside
`MAPS.dat` (an `anox-adat` archive). Unlike most Anachronox formats,
this one is **not** proprietary: it is byte-identical to id Software's
`IBSP` version 38 ("Quake II BSP"), confirmed against every retail
map. `BspFile::parse` decodes all 19 lumps up front, and the crate
also provides the lightmap, PVS, point-classification, and box-trace
helpers a renderer or physics engine needs on top of the raw lumps.

Part of the [MysTech](../../README.md) workspace, which reimplements
the Anachronox engine in Rust.

## Status

Validated against **all 98 retail maps** in `MAPS.dat`: every lump's
record size divides its byte length evenly (including `TEXINFO` at
76 bytes — the lump most likely to have been extended by Ion Storm's
engine fork, which it wasn't), every lit face's lightmap stays in
bounds and reaches the exact end of the `LIGHTING` lump, and the
`POP` lump is the same all-zero 256-byte dead data in every map.
Re-run the full-corpus check any time with:

```sh
cargo run --release --example validate -p anox-bsp -- /path/to/anoxdata/MAPS.dat
```

The validate example takes the path to `MAPS.dat` itself (not the
`anoxdata/` directory) and also checks PVS decoding, downward
`trace_box` floor traces from every `info_player_start`, exact
`trigger_changelevel` containment via `point_in_model`, and oriented
trace identity through rotating doors.

## Format

```text
[0..4)    magic: b"IBSP"
[4..8)    i32 LE  version — always 38
[8..160)  19 lump directory entries, 8 bytes each:
            u32 LE offset, u32 LE length
```

Lump order (record sizes in bytes; `raw` = no fixed record size):

```text
 0 ENTITIES     raw ASCII text, { "key" "value" } blocks
 1 PLANES       20   2 VERTICES    12   3 VISIBILITY raw (PVS/PHS)
 4 NODES        28   5 TEXINFO     76   6 FACES      20
 7 LIGHTING     raw RGB8 luxels   8 LEAFS        28
 9 LEAFFACES    2    10 LEAFBRUSHES 2   11 EDGES     4
12 SURFEDGES    4    13 MODELS     48   14 BRUSHES   12
15 BRUSHSIDES   4    16 POP        raw, fixed 256 bytes, all zero
17 AREAS        8    18 AREAPORTALS 8
```

Lightmaps are standard Quake II: 16 texture units per luxel, 3-byte
RGB8, one slice per active lightstyle in `Face::styles`; `SURF_SKY`
and `SURF_WARP` faces are unlit. The authoritative spec is the
module documentation in `src/lib.rs`.

## Usage

```rust
use anox_bsp::{BspFile, Vec3};
use anox_bsp::{find_entity_origin, parse_entities, CONTENTS_SOLID};

// `bytes` comes from AdatArchive::extract("something.bsp") on MAPS.dat.
let data: Vec<u8> = std::fs::read("zordos.bsp")?;
let bsp = BspFile::parse(&data)?;

println!("{} faces, {} texinfos, {} models",
         bsp.faces.len(), bsp.texinfo.len(), bsp.models.len());

// Baked lightmap for one face (None for sky/warp/unlit faces).
if let Some(lm) = bsp.face_lightmap(0) {
    println!("face 0 lightmap: {}x{}, {} style(s)", lm.width, lm.height, lm.num_styles);
}

// Entities from the ENTITIES lump.
let entities = parse_entities(&bsp.entities);
let start = find_entity_origin(&entities, "info_player_start");

// Is a world point in open space or solid geometry?
let leaf = bsp.leaf_at(Vec3 { x: 0.0, y: 0.0, z: 0.0 });
let solid = leaf.contents & CONTENTS_SOLID != 0;
# let _ = (start, solid);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## API

| Item | Description |
| --- | --- |
| `BspFile::parse(data)` | Decode header + all 19 lumps into typed vectors. |
| `BspFile` fields | `entities`, `planes`, `vertices`, `visibility`, `nodes`, `texinfo`, `faces`, `lighting`, `leafs`, `leaf_faces`, `leaf_brushes`, `edges`, `surf_edges`, `models`, `brushes`, `brush_sides`, `pop`, `areas`, `area_portals`. |
| `BspFile::face_lightmap(i)` | `FaceLightmap` for a face: dimensions, luxel origin, per-style RGB bytes (`style_rgb`, `composite_rgb`, `texel_coords`). |
| `BspFile::world_face_range()` | Face range of static worldspawn geometry (`models[0]`), excluding entity brush submodels. |
| `BspFile::leaf_at(point)` / `leaf_at_in(head_node, point)` | Walk the node tree to the leaf containing a point. |
| `BspFile::point_in_model(i, point)` | Exact point-in-brush test over one submodel. |
| `BspFile::pvs()` | Decoded `Pvs` cluster visibility (`num_clusters`, `visible(from, to)`). |
| `BspFile::trace_box(head, start, end, mins, maxs)` | Quake-style swept-box trace; `trace_box_oriented` generalizes to rotated hull corners. Returns `TraceResult`. |
| `parse_entities(text)` / `find_entity_origin(entities, classname)` | Parse ENTITIES `{ "key" "value" }` blocks into maps; look up an entity's `origin`. |
| Lump record types | `Vec3`, `Plane`, `Node`, `TexInfo`, `Face`, `Leaf`, `Edge`, `Model`, `Brush`, `BrushSide`, `Area`, `AreaPortal`. |
| Constants | `CONTENTS_SOLID`, `SURF_*` texinfo flags, `LIGHTMAP_LUXEL_SIZE` (16.0). |
| `BspError` | `Truncated`, `BadMagic`, `UnsupportedVersion(i32)`. |

## Tests

```sh
cargo test -p anox-bsp
```

Tests live in `tests/bsp_test.rs` (header/lump checks, entity parsing,
lightmap coverage, `trace_box` floor/start-solid behaviour, and
`leaf_at`/`point_in_model` agreement) using three small real retail
maps under `tests/fixtures/` (`zordos.bsp`, `tubbys.bsp`,
`mburger.bsp` — gitignored; retail assets are never committed). The
full-corpus regression check is `examples/validate.rs` (usage above).

## Dependencies

None. The library takes raw `&[u8]` and has **no** `anox-adat`
dependency — callers extract `.bsp` bytes from `MAPS.dat` themselves.
`anox-adat` appears only as a dev-dependency, for the validate
example and tests that pull real retail bytes.

## See also

- [src/lib.rs](src/lib.rs) — the authoritative module documentation
  for this format, including the full lump layout and the confirmed
  lightmap/PVS/trace behaviour.
- Top-level [README.md](../../README.md) — workspace overview and
  the full crate map.
