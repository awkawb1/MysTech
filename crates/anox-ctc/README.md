# anox-ctc — Anachronox `SMDL` (`.ctc`) model reader

Reader for the proprietary `SMDL` model format (`.ctc`) inside `MODELS.dat` — Anachronox's
main-character/NPC models (`npcs\*.ctc`, `stiletto\*.ctc`, `rho\*.ctc`, `grumpos\*.ctc`, …) and
"mystech"/particle-style effects. Unlike `.md2` (lightly modified Quake II) and `.bsp`
(byte-identical to Quake II), `SMDL` has no Quake II lineage and no public specification; this
layout was reverse-engineered from the retail files. Part of the [MysTech](../../README.md)
workspace; like the other format crates it takes raw bytes extracted upstream via `anox-adat`,
with no runtime dependency on `anox-adat`.

## Status

Validated against **all 141 retail files — 140 `version == 11` plus one `version == 8`**
(`npcs\rowdy.ctc_new`) — 141/141, with zero exceptions on the confirmed `version == 11`
invariants. Both versions parse through `CtcModel::parse`. Re-run any time with:

```sh
cargo run --release --example validate -p anox-ctc -- /path/to/MODELS.dat
```

## Format

`version == 11` (144-byte header):

```text
[0..4)     magic: b"SMDL"
[4..8)     version_packed — low 16 bits version (11), high 16 opaque
[20..24)   num_skins (duplicated at [56..60) and [60..64))
[80..144)  section_table: [u32; 16] cumulative section-end offsets;
           [0] == 144 + 64*num_skins, [15] == file length (140/140)
[144..s0)  skins table: num_skins * 64-byte NUL-terminated filenames
[s0..EOF)  payload, subdivided by section_table (below)
```

Other header `u32`s are exposed verbatim as `CtcHeader::raw` (4 = `num_skins`, 5 = vertices,
6 = `3*tri_count`, 7 = triangles, 9 = keyframes, 10 = animation sequences, 11 = skeleton bones,
12 = morph targets, 15 = secondary bone records, 17 = corner colors); the rest were not
individually pinned down.

Payload regions in file order (`sN` = `section_table[N]`): `vertex_block_a` `[s0,s1)` `raw[5]*24`
`[pos: [f32;3], normal: [f32;3]]`; `vertex_block_b` `[s1,s2)` same size, byte-identical copy;
`section_c` `[s2,s3)` `((raw[6]*2)+3) & !3` `[u16;3]` indices, 4-byte padded; `tri_block`
`[s3,s4)` `raw[6]*8` per-corner UVs; `block_164` `[s4,s5)` `raw[11]*164` skeleton; `stgw_chunk`
`[s5,s6)` `b"STGW"` + skin weights; `block_g` `[s6,s7)` `raw[10]*24` animation sequences;
`section_h_i` `[s7,s9)` keyframe transforms; `names_and_data` `[s9,s11)` morph targets;
`per_skin_extra` `[s11,s10)`+`[s10,s12)` skin triangle counts + descriptors; `bones` `[s12,s13)`
`raw[15]*28` secondary vertex-pair records; `frames` `[s13, s13+raw[7]*40)` per-triangle
exporter slots (byte-identical within a file, not animation frames); `frame_tail`
`[frame_end,EOF)` `raw[17]*4` optional per-corner colors. Caveats: `section_table[8]` is opaque
uninitialized memory and is skipped; entry 11 < entry 10 (`per_skin_extra`'s halves explain
why); entry 14 is sometimes bogus (`0`), so the `frames`/`frame_tail` split is computed
arithmetically from `raw[7]`/`raw[17]`.

**Skeleton.** Each 164-byte `block_164` record: `parent_1based` (0 = root), duplicated
`child_count`, `rest_offset: [f32;3]` (origin in parent-local frame),
`rest_pitch_deg`/`rest_bank_deg` (pitch/bank of the relative bind rotation), authored LightWave
`bone_length` (joint-to-tip; never recompute), forward `bind_matrix` at 36..100 and
`inv_bind_matrix` at 100..164 (row-major, row-vector). The forward matrix equals
`inverse(inv_bind_matrix)` for 2,063 bones in 125 files and is all-zero for every bone in 16
files — invert `inv_bind_matrix` for those.

**Skinning pipeline.** `stgw_chunk` decodes exactly (zero leftover bytes, 140/140) as one entry
per vertex: `[count: u32][count * (bone_index: u32, weight: f32)]`, exposed as `vertex_weights`;
indices address the `block_164` skeleton and weights sum to 1.0 within `f32` rounding, except 11
zero-influence vertices across 4 `mystech\*` files. `skin_frame` does linear blend skinning in
upright Z-up space: world matrices compose down the hierarchy from `keyframe(i)` LightWave HPB
transforms (Heading-Y, Pitch-X, Bank-Z, translation in row 3), skin matrix = `inv_bind_matrix`
∘ world, vertices blend their `STGW` influences. Tracks are `num_bones + 1` (120/140; track 0
is the Y-up root, skipped) or `num_bones` (20/140). Unweighted vertices get the LightWave→Z-up
flip `(-x,+y,-z)`. `block_g`'s `flags` is the sequence's 1-based absolute start keyframe, so a
sequence spans `[flags-1, flags-1+frame_count)` (1,369/1,374 sequences satisfy the bounds check;
the 5 residuals are `mystech\*` effect props).

**Morphs.** `names_and_data` holds `raw[12]` targets (53/140 files have any): 32-byte headers
(`name`, `num_verts`) then per-morph `[vertex_indices, positions]`. `positions` are absolute
replacement positions in bind/rest space, not deltas — blend via `CtcModel::apply_morph` **before**
skinning (`skin_at_sequence_time_morphed` does this for you).

**`version == 8`.** Sole example `npcs\rowdy.ctc_new` (byte-exact, single-file result). Payload
formats/semantics and meaningful header fields through byte 64 are identical to v11; the header
is 132 bytes, skins offset is a per-file value at byte 68 (132 here) instead of constant 144, the
section table is shorter, `per_skin_extra` lacks the 12-byte descriptors (`skin_groups()` name is
empty, not fabricated), and there is no stored frame-tail count.

**Known opaque fields.** Header bytes 8..20 (two constant `256`s, a pointer-like field, one
`0xCCCCCCCC`), remaining unnamed header `u32`s, and `version_extra`; `bones` `reserved` (exporter
stack residue) and `unknown` (exporter sort/accumulation key — preserved verbatim, do not
interpret; `uv_b` *is* `vertex_b`'s UV); secondary `bones` runtime role is structure-inferred
only. `src/lib.rs` is the authoritative spec, with per-field evidence counts.

## Usage

```rust
use anox_ctc::CtcModel;

let bytes = std::fs::read("path/to/stiletto.ctc")?; // extracted from MODELS.dat
let model = CtcModel::parse(&bytes)?;
let anims = model.animations();
let morphs = model.morph_targets();
let posed = model.skin_frame(0);
if let Some(seq) = anims.first() {
    let pairs: Vec<_> = morphs.iter().map(|m| (m, 1.0)).collect();
    let morphed = model.skin_at_sequence_time_morphed(seq, 0.5, &pairs);
    let _ = morphed;
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

## API

| Item | Description |
| --- | --- |
| `CtcModel::parse(&[u8])` | Parse v11 or v8 bytes into `CtcModel { header, skins, section_table, payload, sections, vertex_weights }`. |
| `vertices()` / `triangles()` / `skin_groups()` | `Vec<CtcVertex>` bind pose; `Vec<CtcTriangle>` (indices, UVs, `skin_index`); `Vec<SkinGroup>` per-skin ranges. |
| `skeleton_bones()` | `Vec<SkeletonBone>` — parent, rest offset/pitch/bank, bone length, both bind matrices. |
| `animations()` | `Vec<AnimationSeq>`; `AnimationSeq::keyframe_range()` gives its absolute keyframe range. |
| `num_triangles()` / `num_keyframes()` / `keyframe_tracks_per_frame()` / `keyframe(i)` | Counts and per-frame `Vec<KeyframeTransform>` tracks. |
| `morph_targets()` / `CtcModel::apply_morph(verts, morph, weight)` | `Vec<MorphTarget>` (absolute bind-space positions); in-place pre-skin blend. |
| `corner_colors()` | `Option<Vec<[u8; 4]>>` from `frame_tail`, when present. |
| `skin_frame(i)` / `skin_frame_interpolated(a, b, t)` | Skinned pose at a keyframe / blended between two (shortest-path HPB lerp). |
| `skin_at_sequence_time(seq, t)` / `skin_at_sequence_time_morphed(seq, t, morphs)` | Pose at normalized `t` in a sequence, optionally morph-blended first. |
| `CtcSections` / `CtcError` | Raw payload regions (`vertex_block_a/b`, `section_c`, `tri_block`, `block_164`, `stgw_chunk`, `block_g`, `section_h_i`, `names_and_data`, `per_skin_extra`, `bones: Vec<BoneRecord>`, `frames`, `frame_tail`); errors `TooShort`, `BadMagic`, `UnsupportedVersion(u16)`, `InvariantViolation`, `SectionOutOfBounds`. |

## Tests

```sh
cargo test -p anox-ctc
```

Tests in `tests/ctc_test.rs`, fixtures (small real retail files, gitignored) in
`tests/fixtures/`: `backdrop_a.ctc`, `newsring.ctc`, `rowdy.ctc_new` (v8), `sparks.ctc`,
`spiece3.ctc`, `stiletto.ctc`. Full-corpus check: `examples/validate.rs` (usage above).

## Dependencies

None at runtime. Dev-only `anox-adat` (path), used by `examples/validate.rs` to read a live
`MODELS.dat`.

## See also

- [`src/lib.rs`](src/lib.rs) — authoritative module documentation for this format, including the
  full section table and evidence.
- Top-level [`README.md`](../../README.md) — workspace overview and the full crate map.
