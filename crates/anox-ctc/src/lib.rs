//! Reader for Anachronox's proprietary `SMDL` model format (`.ctc` files).
//!
//! `.ctc` files live inside `MODELS.dat` (141 of them in the retail game:
//! 140 `version == 11` plus one `version == 8` `.ctc_new` variant, both
//! parsed by this crate) and are a *different* model format from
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
//!                            uses a different header layout (same payload
//!                            section formats, shorter/variable-offset
//!                            header) — see "What's confirmed for
//!                            `version == 8`" below.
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
//! | `vertex_block_a` | `[s0, s1)` | `raw[5] * 24` | 140/140 — `[position: [f32; 3], normal: [f32; 3]]` (all positions finite; normals unit or zero in 139/140, with 1 `NaN` normal vertex in `objects\commbaseflare1.ctc`) |
//! | `vertex_block_b` | `[s1, s2)` | `raw[5] * 24` | 140/140 — byte-identical copy of `vertex_block_a` across all 140/140 retail files |
//! | `section_c` | `[s2, s3)` | `((raw[6] * 2) + 3) & !3` | 140/140 — `raw[7]` triangles of `[u16; 3]` vertex indices (`raw[6] == 3 * raw[7]`, all `< raw[5]`), padded by 2 bytes to a 4-byte boundary whenever `raw[7]` is odd (107 exact + 33 `+2` = 140/140) |
//! | `tri_block` | `[s3, s4)` | `raw[6] * 8` | 140/140 — per-triangle-corner `[u: f32, v: f32]` texture coordinates (3 per triangle, all finite) |
//! | `block_164` | `[s4, s5)` | `raw[11] * 164` | 140/140 — skeletal bone hierarchy (`parent_1based: u32`, `child_count: u32` ×2, `rest_offset: [f32; 3]`, rest pitch/bank, authored bone length, forward bind matrix `[f32; 16]` at bytes `36..100`, and inverse bind matrix `[f32; 16]` at bytes `100..164`; see "`block_164` record fields" below) |
//! | `stgw_chunk` | `[s5, s6)` | `b"STGW"` + variable | 140/140 — per-vertex blend-skinning weights `[count: u32, (bone_index: u32, weight: f32) * count]`, with `bone_index < raw[11]` (`block_164.len()`) across all 140/140 files |
//! | `block_g` | `[s6, s7)` | `raw[10] * 24` | 140/140 — named animation sequences (`[name: [u8; 16], flags: u32, frame_count: u32]`) |
//! | `section_h_i` | `[s7, s9)` (skips opaque `s8`) | `raw[9] * tracks * 24` | 140/140 — keyframe bone transforms (`[translation: [f32; 3], rotation_deg: [f32; 3]]`), where `tracks` is `raw[11] + 1` (120/140 files, track 0 is root motion) or `raw[11]` (20/140 files, bones directly) |
//! | `names_and_data` | `[s9, s11)` | `raw[12]` morph targets | 140/140 — facial/lip-sync morph targets: empty when `raw[12] == 0` (87/87); when `raw[12] > 0` (53/53 exact), `raw[12] * 32` header records (`name[16]`, `num_verts: u32`, reserved/exporter pointers) followed by each morph's `[vertex_indices: [u32; num_verts], positions: [[f32; 3]; num_verts]]` |
//! | `per_skin_extra` | `[s11, s10)` + `[s10, s12)` | `raw[4] * 4 + raw[4] * 12` | 140/140 — `[s11..s10)` holds `skin_tri_counts: [u32; num_skins]` (sum == `raw[7]`, 140/140); `[s10..s12)` holds `num_skins` 12-byte group descriptors `[name: [u8; 8], end_tri_index: u32]` matching cumulative `skin_tri_counts` (140/140). This explains why `s11 < s10` in the table! |
//! | `bones` | `[s12, s13)` | `raw[15] * 28` | 140/140 — secondary vertex-pair records (`vertex_a`, `vertex_b`, `reserved[8]`, `unknown[3]`), distinct from the primary `block_164` skeleton |
//! | `frames` | `[s13, frame_end)`, `frame_end = s13 + raw[7]*40` | `raw[7] * 40` | 140/140 — per-triangle runtime/exporter struct slots, byte-identical across every triangle in all 140/140 files (leftover exporter memory, not animation frames) |
//! | `frame_tail` | `[frame_end, EOF)` | `raw[17] * 4` | 140/140 — optional per-triangle-corner `[u8; 4]` vertex colors (`raw[17] == 0` or `raw[17] == raw[6]` in all 140/140 files) |
//!
//! All core mesh geometry (`vertices`, `triangles` with per-corner UVs and
//! per-skin group assignments, optional `corner_colors`), skeleton hierarchy
//! (`skeleton_bones`), per-vertex skinning weights (`vertex_weights`),
//! animation headers (`animations`), keyframe bone transforms (`keyframe`),
//! and facial morph targets (`morph_targets`) are now decoded and exposed via
//! typed methods on [`CtcModel`].
//!
//! ## `bones` record fields (confirmed across 52 files / 12,517 records)
//!
//! Each 28-byte secondary `bones` record is 7 little-endian `u32`s, now
//! laid out as [`BoneRecord`]:
//!
//! | bytes | field | meaning |
//!---|---|---|
//! | `0..4` | `vertex_a: u32` | index into `vertex_block_a` |
//! | `4..8` | `vertex_b: u32` | index into `vertex_block_a` |
//! | `8..16` | `reserved: [u8; 8]` | exporter garbage (mostly zero; see below) |
//! | `16..20` | `unknown: f32` | exporter-internal accumulated/sort key (see below) |
//! | `20..28` | `uv_b: [f32; 2]` | `vertex_b`'s UV coordinates |
//!
//! Confirmed invariants (all re-checked by `examples/validate.rs`):
//! - **Vertex indices are in-bounds for 12,498/12,517 records.** The 19
//!   exceptions are all in `fatima\fatima_holo.ctc` (indices up to 343
//!   against a 326-vertex `vertex_block_a`) — a trimmed/"holographic"
//!   LOD variant still carrying bone-index data sized for the base
//!   `fatima.ctc` model's larger vertex set. The two indices are usually
//!   close together (`|vertex_a - vertex_b| == 1` for 2,558 records) —
//!   consistent with each record being a mesh-local "stick" between two
//!   nearby vertices, dominated by the same primary bone on both ends.
//! - **`uv_b` is `vertex_b`'s UV**: it is deterministic per `vertex_b`
//!   (6,201/6,201 records-beyond-the-first within same-`vertex_b` groups
//!   share identical bits), equals vb's *last* `tri_block` corner UV for
//!   11,565/12,517 records, and equals *some* corner occurrence of vb
//!   for 12,137/12,517 (97.0%). Every non-match is accounted for: 302 of
//!   `fatima\fatima_holo.ctc`'s 305 records (its records reference
//!   `fatima.ctc`'s vertex set, per the indices above) and exactly 13
//!   records in each of six `grumpos\` variants (`grumpos.ctc`,
//!   `grumpos_com.ctc`, `grumposcs_2.ctc`, `grumpos_jeff.ctc`,
//!   `grumpos_lab.ctc`, `grumpos_oldbutgood.ctc`). (`cine\newsring.ctc`
//!   and `objects\newsring.ctc` store `(0, 0)` because their `vertex_b`
//!   UVs are themselves `(0, 0)` — untextured props.) Seam vertices have
//!   several distinct corner UVs, which is why "last occurrence" (92.4%)
//!   is weaker than "some occurrence" (97.0%): the stored pair is the
//!   exporter's per-vertex UV, not tied to one triangle.
//! - **`reserved` (bytes 8..16) is exporter stack residue**: zero in
//!   11,446/12,517 records (first `u32`), the literal `0xCDCDCDCD`
//!   MSVC uninitialized-stack sentinel in 628 (`grumpos\boots.ctc`
//!   carries it for every record), and assorted nonzero garbage
//!   elsewhere (186/182 distinct values per slot, no repeats pattern).
//!   Same root cause as the header's known-opaque pointer-like fields.
//! - **`unknown` (bytes 16..20) is an exporter-internal accumulation/
//!   sort key with no recoverable geometric meaning.** Empirically,
//!   corpus-wide: always finite (0 NaN in 12,517; minimum exactly `0.0`
//!   in one file); median ≈500.1–501.6 in every character file checked
//!   (`boots` 500.73, `grumpos` 501.64, `fatima` 500.24, `rho` 500.90,
//!   `stiletto` 500.06) with segment-end medians ≈501–506; nondecreasing
//!   for 93–99% of adjacent record pairs per file, with 411 resets
//!   total; heavy-tailed spikes (per-file maxima: `boots` 5,465.9,
//!   `grumpos` 139,311, `mystech\mys_tornado_3` 39,497,432;
//!   `cine\newsring`/`objects\newsring` are strictly monotonic across
//!   all 84 records, 135,848→8,413,957, with `uv_b` zero). Ruled out by
//!   direct corpus-wide matching: bind- and skinned-pose vertex
//!   distances and squared distances (to origin, to dominant-bone
//!   origins, between the pair), UV-space distances and their
//!   reciprocals (every occurrence variant), STGW weights, and
//!   cumulative `dlen`/`uvd` sums in file order, in value order, and
//!   normalized — none matches above chance (~2%). It is preserved
//!   verbatim as [`BoneRecord::unknown`]; do not interpret it.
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
//! `bone_index` above is now **confirmed** to index into the primary skeleton
//! (`block_164`, length `raw[11]`): `bone_index < block_164.len()` holds for
//! every single influence across all **140/140** real `version == 11` files
//! (including `mystech\hexaura_inner.ctc` and `_outer.ctc`, which have 0
//! secondary `bones` records at `raw[15]` but nonzero `block_164` skeleton
//! bones at `raw[11]`).
//!
//! ## `block_164` record fields (confirmed: 2,622 bones / 141 files)
//!
//! Each 164-byte skeleton-bone record is now fully laid out:
//!
//! | bytes | field | meaning |
//!---|---|---|
//! | `0..4` | `parent_1based: u32` | 0 = root, else parent bone index + 1 |
//! | `4..8` | `child_count: u32` | direct children (see duplicate below) |
//! | `8..12` | `child_count` duplicate `u32` | always equal to bytes `4..8` (2,622/2,622) |
//! | `12..24` | `rest_offset: [f32; 3]` | this bone's origin in its parent's local frame |
//! | `24..28` | `rest_pitch_deg: f32` | rest pitch (degrees) of the relative bind rotation |
//! | `28..32` | `rest_bank_deg: f32` | rest bank (degrees) of the same rotation |
//! | `32..36` | `bone_length: f32` | authored LightWave bone length (joint to tip) |
//! | `36..100` | `bind_matrix: [f32; 16]` | forward bind matrix (row-major, row-vector) |
//! | `100..164` | `inv_bind_matrix: [f32; 16]` | inverse bind matrix |
//!
//! Confirmed invariants (all re-checked by `examples/validate.rs`):
//! - **Stored `child_count` (both copies) equals the children derived from
//!   the `parent` links for 2,620/2,622 bones.** The two exceptions are
//!   `rho\rho.ctc` bones 4 and 8 (stored `2`, derived `1`; both are
//!   coincident duplicate joints sitting exactly on their parent's
//!   origin). The two on-disk copies are equal for 2,622/2,622 bones.
//! - **`rest_offset` is the child origin in parent-local space**: for every
//!   parent→child edge (2,470/2,470, in both bind-matrix classes below) it
//!   equals the child's bind-pose world position transformed by the
//!   parent's `inv_bind_matrix`. For root bones (152/152) it equals
//!   `(-x, +y, -z)` of the bind world position — the LightWave scene frame,
//!   the same axis flip `skin_from_tracks` applies to unweighted vertices.
//!   This corrects an earlier narrow framing of byte `20..24` as a "rest
//!   length": that slot is `rest_offset[2]` (local z), which equals the
//!   Euclidean parent distance only when the offset lies along the local
//!   z axis — exactly the chain-vs-fan-out split seen in the earlier
//!   partial investigation (92.6% of chain edges, 67.1% of fan-out edges
//!   within 1% of the Euclidean distance).
//! - **`rest_pitch_deg`/`rest_bank_deg` are the pitch/bank of the relative
//!   bind rotation** `L = bind(child) · inv_bind(parent)` under this
//!   crate's HPB convention (`hpb_translation_matrix`'s `rot_deg[1]`/`[2]`).
//!   Heading is *not* stored in the record; taking it from `L` itself
//!   (either branch, `h` or `h+180`), `HPB(heading, pitch, bank)`
//!   reconstructs `L`'s rotation (max element diff `< 6e-3`, absorbing the
//!   0.1° quantization of the authored angles) for 2,468/2,470 edges — the
//!   2 misses are `npcs\nox_gal.ctc` bones 42–43, which store pitch exactly
//!   `90.0°` (the gimbal singularity, where heading is undefined), not data
//!   mismatches. 161 edges store `|pitch| > 90°` (the equivalent-matrix
//!   branch that `asin` extraction cannot return), which the forward
//!   reconstruction handles branch-free.
//! - **`bind_matrix` is the forward bind matrix**: it equals
//!   `inverse(inv_bind_matrix)` (max abs diff `3.1e-5`) for 2,063 bones in
//!   125 files, and is stored all-zero for every bone in the other 16
//!   files (`cine\newsring.ctc`, `fatima\fatima_holo.ctc`,
//!   `mystech\bigslow.ctc`, `mystech\kor_disc.ctc`, `npcs\asuka.ctc`,
//!   `npcs\dgooncs_1.ctc`, `npcs\eddie.ctc`, `npcs\flash_detta.ctc`,
//!   `npcs\gannie.ctc`, `npcs\hma.ctc`, `npcs\sluggo.ctc`,
//!   `objects\newsring.ctc`, `paco\paco.ctc`, `rho\rho.ctc`,
//!   `stiletto\flash_stiletto.ctc`, `stiletto\stiletto.ctc`) — never mixed
//!   within a file. Callers needing the forward matrix for those 16 files
//!   must invert `inv_bind_matrix`.
//! - **`bone_length` is an authored property, not a derivable quantity.**
//!   It is LightWave's animator-set bone length (joint to tip): it equals
//!   the first child's `rest_offset[2]` for 1,271/1,691 bones with
//!   children (75%, at `examples/validate.rs`'s tolerance) — the usual
//!   case where the length was set from the continuation joint.
//!   Leaf bones carry nonzero tip lengths, and a few files store values
//!   far outside joint-distance scale (e.g. `cine\newsring.ctc`'s root at
//!   13000), so it must be treated as authored data, never recomputed.
//!
//! # What's confirmed for `version == 8` (`npcs\rowdy.ctc_new`, the only
//! example of it in the retail data — byte-exact, zero gaps/leftover bytes,
//! but necessarily a single-file result since there's no second file to
//! cross-check against)
//!
//! The payload section formats are **identical** to `version == 11` (same
//! `STGW` per-vertex weights, `block_g` named-animation records with the
//! same 1-based `flags` start-keyframe convention, `names_and_data` morph
//! targets named like `1_Mouth_A`/`1_Mouth_B`, `bones` secondary
//! vertex-pair records with the same `0xCDCDCDCD` reserved-field sentinel)
//! and even the meaningful header fields live at the *same* byte offsets
//! through byte 64 (`num_skins` at 20, vertex count at 24, `3*tri_count` at
//! 28, `tri_count` at 32, keyframe count at 40, animation-sequence count at
//! 44, bone count at 48, secondary-bone-record count at 64 — all the same
//! positions [`CtcHeader::raw`] exposes for `version == 11`). What differs:
//! - The header is 132 bytes, not 144 — 3 fewer trailing `u32`s (bytes
//!   `68..80` in the `version == 11` layout don't exist here).
//! - The skins-table byte offset is a **real per-file value** stored at
//!   byte 68 (`132` in the one real file), not the hardcoded constant 144
//!   every `version == 11` file uses — this is *why* it needs a different
//!   header parse at all. The matching table[0]-equivalent (skins-table
//!   end) follows immediately at byte 72.
//! - The remaining section table is 14 entries (bytes `76..132`) instead of
//!   16, with an opaque/uninitialized entry at the same *relative* position
//!   (right after the `block_g` boundary, exactly like `version == 11`'s
//!   known-unreliable entry 8) plus one additional opaque entry at the
//!   relative position where `version == 11` would separate
//!   `per_skin_extra`'s two sub-parts.
//! - `per_skin_extra` only has its `num_skins * 4`-byte triangle-count
//!   prefix on disk — the `num_skins * 12`-byte per-skin name/end-index
//!   descriptor table that `version == 11` always has was never emitted by
//!   this version's exporter. [`CtcModel::skin_groups`] still resolves real
//!   per-skin triangle ranges from the counts alone; its `name` field is
//!   empty for `version == 8` models (not fabricated) since the real
//!   per-skin texture name is already available via [`CtcModel::skins`].
//! - There's no separate stored frame-tail count (`version == 11`'s
//!   `raw[17]`); the corner-color tail is simply whatever bytes remain
//!   after the fixed-size `frames` region (zero, in the one real file).
//!
//! [`CtcModel::parse`] parses this variant directly (no separate error
//! path), validated by re-running every `version == 11` quality check
//! (geometry, skeleton/`STGW` bone-index bounds, keyframe ranges, morph
//! blending, frame-0 skinning) against it in `examples/validate.rs` — all
//! pass, bringing full-corpus `.ctc` coverage to **141/141**.
//!
//! # What's NOT confirmed / explicitly out of scope
//!
//! - Inside `block_164`, every field is now decoded — see the
//!   "`block_164` record fields" section above. (An earlier pass left
//!   bytes `16..100` unconfirmed, noting that offsets 48/64/80 are always
//!   exactly `0.0`: those are the homogeneous column of the forward
//!   `bind_matrix` at bytes `36..100`, which explains the pattern.)//! - Inside `block_g` (animation sequences), `flags` is **confirmed** to be
//!   the sequence's 1-based absolute start keyframe index into the model's
//!   flat `section_h_i` keyframe array (0-based start = `flags - 1`), with
//!   `frame_count` keyframes following it - i.e. sequence `i` occupies
//!   `[flags_i - 1, flags_i - 1 + frame_count_i)`. This was found by testing
//!   whether `flags + frame_count <= num_keyframes + 1` (the 1-based-index
//!   bounds check) across every sequence in all 140 real files: **1369 of
//!   1374** real sequences (99.6%) satisfy it exactly. The original "simple
//!   cumulative running sum" hypothesis (`sum(frame_count) == num_keyframes`)
//!   only coincidentally held for 81/140 files where sequences happen to be
//!   authored contiguously in start-index order - it was never the real
//!   invariant, which is this explicit per-sequence start index, confirmed
//!   to hold (within the above bounds check) regardless of authored order,
//!   including files with genuinely overlapping/shared keyframe spans
//!   (e.g. `grumpos\boots.ctc`'s `lookl_a`/`lookl_b`/`lookl_c` sequences,
//!   whose ranges `[24,51)`/`[30,72)`/`[42,87)` visibly overlap) and files
//!   with literal duplicate sequence entries (e.g. `grumpos\boots.ctc` has
//!   three identical `walk_s` entries). The remaining 5/1374 sequences (all
//!   single-sequence `mystech\*` particle-effect props with `flags == 2`,
//!   e.g. `mystech\mys_wink_cloud.ctc`) are off by 1-2 keyframes past the
//!   bound - a small, isolated residual on minor effect props, not
//!   characters, left undecoded rather than special-cased. See
//!   [`AnimationSeq::keyframe_range`].
//! - Secondary `bones` records (`raw[15] * 28`) are now field-decoded —
//!   see the "`bones` record fields" section above (`uv_b` is
//!   `vertex_b`'s UV; the byte-16 `unknown` float is an opaque
//!   exporter-internal key). Their exact *runtime* role (e.g. secondary
//!   motion/cloth/edge constraints) is still inferred from structure
//!   only — no runtime behavior depends on them in this reimplementation.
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

// `version == 8` (`npcs\rowdy.ctc_new`, the only real example) uses a
// shorter, variable-skin-table-offset header - see the module docs' "What's
// confirmed for `version == 8`" section. Confirmed byte-exact (zero gaps,
// zero leftover bytes) against that one file only; there is no second
// example in the retail corpus to validate further.
const LEGACY_VERSION: u16 = 8;
const LEGACY_RAW_LEN: usize = 16;
const LEGACY_SKIN_START_OFFSET: usize = 68;
const LEGACY_SKINS_END_OFFSET: usize = 72;
const LEGACY_SECTION_TABLE_OFFSET: usize = 76;
const LEGACY_SECTION_TABLE_LEN: usize = 14;
const LEGACY_HEADER_LEN: usize = 132;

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

/// One decoded bind-pose vertex from `vertex_block_a` (`[pos: [f32; 3], normal: [f32; 3]]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CtcVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// One decoded triangle with vertex indices into [`CtcModel::vertices`],
/// per-corner UV texture coordinates, and the assigned skin index into
/// [`CtcModel::skins`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CtcTriangle {
    pub vertex_indices: [u16; 3],
    pub uvs: [[f32; 2]; 3],
    pub skin_index: usize,
}

/// One skin-assigned triangle range decoded from `per_skin_extra` (`[s11..s10)` + `[s10..s12)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinGroup {
    pub name: String,
    pub skin_index: usize,
    pub first_triangle: usize,
    pub triangle_count: usize,
}

/// One decoded primary skeleton bone from `block_164` (`raw[11]` entries).
/// Field layout is confirmed across all 2,622 bones in the 141 retail
/// files — see the module docs' `block_164` section for the per-field
/// invariants and the few documented exceptions.
#[derive(Debug, Clone)]
pub struct SkeletonBone {
    /// Zero-based parent bone index (`None` for the root bone, whose on-disk
    /// 1-based parent field is `0`).
    pub parent: Option<usize>,
    /// Number of direct children of this bone in the skeleton hierarchy
    /// (bytes `4..8`). Equals the children derived from the `parent` links
    /// for 2,620/2,622 retail bones — exceptions: `rho\rho.ctc` bones 4 and
    /// 8 (stored `2`, derived `1`).
    pub child_count: u32,
    /// Duplicate of [`child_count`](Self::child_count) stored at bytes
    /// `8..12` — equal to `child_count` for all 2,622/2,622 retail bones.
    pub child_count_duplicate: u32,
    /// Rest-pose origin of this bone in its parent's local frame (bytes
    /// `12..24`): the child bone's bind-pose world position transformed by
    /// the parent's `inv_bind_matrix` (confirmed 2470/2470 edges). For a
    /// root bone the frame is the LightWave scene frame, i.e.
    /// `(-x, +y, -z)` of its bind world position (152/152 roots).
    pub rest_offset: [f32; 3],
    /// Rest-pose pitch in degrees (byte `24..28`): the pitch component of
    /// the relative bind rotation `bind(this) · inv_bind(parent)` under
    /// this crate's HPB convention. Heading is not stored in the record
    /// (recoverable from the bind matrices); see module docs.
    pub rest_pitch_deg: f32,
    /// Rest-pose bank in degrees (byte `28..32`): the bank component of
    /// the same relative bind rotation as `rest_pitch_deg`.
    pub rest_bank_deg: f32,
    /// Authored LightWave bone-length property in world units (byte
    /// `32..36`): the animator-set joint-to-tip length. Frequently equals
    /// the primary child's parent-local z-offset (first child: 1271/1691
    /// bones with children), but it is authored data — leaf bones carry
    /// nonzero tip lengths — and must not be recomputed from joint
    /// positions. See module docs.
    pub bone_length: f32,
    /// 4×4 forward bind matrix (bytes `36..100`, row-major, row-vector
    /// convention). Equals `inverse(inv_bind_matrix)` (max abs diff
    /// `3.1e-5`) for 2,063 bones in 125 files; stored all-zero for every
    /// bone in 16 files (see module docs) — invert `inv_bind_matrix`
    /// instead for those.
    pub bind_matrix: [f32; 16],
    /// 4×4 inverse bind matrix stored at bytes `100..164` of the 164-byte record.
    pub inv_bind_matrix: [f32; 16],
    /// Raw 164-byte record preserved verbatim.
    pub raw: [u8; 164],
}

/// One named animation sequence header from `block_g` (`raw[10]` entries).
///
/// `flags` is confirmed to be the sequence's 1-based absolute start index
/// into the model's flat keyframe array - see [`AnimationSeq::keyframe_range`]
/// and the module docs' `block_g` discussion for how this was established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationSeq {
    pub name: String,
    pub flags: u32,
    pub frame_count: u32,
}

impl AnimationSeq {
    /// The half-open range of absolute keyframe indices (into
    /// [`CtcModel::keyframe`]/[`CtcModel::num_keyframes`]) this sequence
    /// occupies: `[flags - 1, flags - 1 + frame_count)`. Confirmed against
    /// 1369/1374 real sequences across all 140 retail `.ctc` files - see
    /// module docs for the 5 known small-residual exceptions (minor
    /// `mystech\*` particle-effect props, not characters).
    pub fn keyframe_range(&self) -> std::ops::Range<usize> {
        let start = (self.flags as usize).saturating_sub(1);
        start..start + self.frame_count as usize
    }
}

/// One bone/root transform sample in a keyframe (`section_h_i`, 24 bytes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyframeTransform {
    pub translation: [f32; 3],
    pub rotation_deg: [f32; 3],
}

/// One facial/lip-sync morph target decoded from `names_and_data` (`[s9..s11)`).
///
/// `positions` are **absolute replacement positions** in the same bind-pose
/// model space as [`CtcModel::vertices`] (not deltas) - confirmed by
/// comparing several real morph targets' `positions` against the bind-pose
/// position at the same `vertex_indices`: in every case checked, the target
/// position is a small perturbation of (same magnitude/location as) the base
/// position, e.g. a mouth corner moving a fraction of a unit, not a
/// near-zero delta vector added on top. Blend with weight `w` via
/// `lerp(base_position, target_position, w)` - see [`CtcModel::apply_morph`].
#[derive(Debug, Clone, PartialEq)]
pub struct MorphTarget {
    pub name: String,
    pub vertex_indices: Vec<u32>,
    pub positions: Vec<[f32; 3]>,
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
    /// Bytes 16..20 as an `f32`. An exporter-internal accumulated/sort
    /// key: finite for all 12,517 retail records, median ≈500 in
    /// character files, nondecreasing within runs between resets, with
    /// heavy-tailed spikes. No geometric formula was found despite
    /// corpus-wide tests (distances, squared distances, UV distances
    /// and reciprocals, STGW weights, cumulative sums) — see the module
    /// docs' `bones` section. Preserved verbatim; do not interpret.
    pub unknown: f32,
    /// Bytes 20..28: `vertex_b`'s UV coordinates. Deterministic per
    /// `vertex_b` (6,201/6,201 grouped records share identical bits);
    /// equals vb's last `tri_block` corner UV for 11,565/12,517 records
    /// and some corner occurrence for 12,137/12,517 — see module docs
    /// for the two documented exception groups.
    pub uv_b: [f32; 2],
}

impl BoneRecord {
    fn from_bytes(b: &[u8; 28]) -> Self {
        let mut reserved = [0u8; 8];
        reserved.copy_from_slice(&b[8..16]);
        let unknown = f32::from_le_bytes(b[16..20].try_into().unwrap());
        let uv_b = [
            f32::from_le_bytes(b[20..24].try_into().unwrap()),
            f32::from_le_bytes(b[24..28].try_into().unwrap()),
        ];
        BoneRecord {
            vertex_a: read_u32_le(b, 0),
            vertex_b: read_u32_le(b, 4),
            reserved,
            unknown,
            uv_b,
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
                write!(
                    f,
                    "unsupported SMDL version {v} (only versions 8 and 11 are parsed)"
                )
            }
            CtcError::InvariantViolation(msg) => {
                write!(f, "SMDL structure invariant violated: {msg}")
            }
            CtcError::SectionOutOfBounds(msg) => write!(f, "SMDL section out of bounds: {msg}"),
        }
    }
}

impl std::error::Error for CtcError {}

fn read_u32_le(buf: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(buf[offset..offset + 4].try_into().unwrap())
}

fn read_u16_le(buf: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(buf[offset..offset + 2].try_into().unwrap())
}

fn read_f32_le(buf: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(buf[offset..offset + 4].try_into().unwrap())
}

fn read_cstr(slot: &[u8]) -> String {
    let nul = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
    String::from_utf8_lossy(&slot[..nul]).into_owned()
}

/// Slices `data[start..end)` and errors (rather than panicking) if the
/// range is backwards or out of bounds — secondary sections are not as
/// rock-solid-confirmed as the core container, so malformed-looking real
/// files should surface as a reportable error, not a crash.
fn slice_range<'a>(
    data: &'a [u8],
    start: usize,
    end: usize,
    what: &'static str,
) -> Result<&'a [u8], CtcError> {
    if end < start || end > data.len() {
        return Err(CtcError::SectionOutOfBounds(what));
    }
    Ok(&data[start..end])
}

/// Splits a byte slice into fixed-size records, erroring if its length
/// isn't an exact multiple of `N` or doesn't match `count`.
fn as_records<const N: usize>(
    bytes: &[u8],
    count: usize,
    what: &'static str,
) -> Result<Vec<[u8; N]>, CtcError> {
    if bytes.len() != count * N {
        return Err(CtcError::SectionOutOfBounds(what));
    }
    Ok(bytes.as_chunks::<N>().0.to_vec())
}

impl CtcModel {
    /// Parses a `.ctc` file's bytes (already extracted from `MODELS.dat`
    /// via `anox-adat`).
    pub fn parse(data: &[u8]) -> Result<Self, CtcError> {
        if data.len() < LEGACY_HEADER_LEN {
            return Err(CtcError::TooShort);
        }
        if &data[0..4] != MAGIC {
            return Err(CtcError::BadMagic);
        }

        let version_packed = read_u32_le(data, 4);
        let version = (version_packed & 0xFFFF) as u16;
        let version_extra = (version_packed >> 16) as u16;
        if version == LEGACY_VERSION {
            return parse_legacy_v8(data, version_extra);
        }
        if version != SUPPORTED_VERSION {
            return Err(CtcError::UnsupportedVersion(version));
        }
        if data.len() < HEADER_LEN {
            return Err(CtcError::TooShort);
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
            return Err(CtcError::InvariantViolation(
                "section_table[15] != file length",
            ));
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
        let vertex_weights =
            parse_vertex_weights(&sections.stgw_chunk, sections.vertex_block_a.len());

        Ok(Self {
            header: CtcHeader {
                version,
                version_extra,
                num_skins,
                raw,
            },
            skins,
            section_table,
            payload,
            sections,
            vertex_weights,
        })
    }

    /// Number of triangles in this model (`header.raw[7]`).
    pub fn num_triangles(&self) -> usize {
        self.header.raw[7] as usize
    }

    /// Number of keyframes stored in `sections.section_h_i` (`header.raw[9]`).
    pub fn num_keyframes(&self) -> usize {
        self.header.raw[9] as usize
    }

    /// Decodes all bind-pose vertices (position + normal) from `sections.vertex_block_a`.
    pub fn vertices(&self) -> Vec<CtcVertex> {
        self.sections
            .vertex_block_a
            .iter()
            .map(|b| CtcVertex {
                position: [read_f32_le(b, 0), read_f32_le(b, 4), read_f32_le(b, 8)],
                normal: [read_f32_le(b, 12), read_f32_le(b, 16), read_f32_le(b, 20)],
            })
            .collect()
    }

    /// Decodes the per-skin triangle ranges from `sections.per_skin_extra`
    /// (`[s11..s10)` triangle counts + `[s10..s12)` 12-byte group headers).
    pub fn skin_groups(&self) -> Vec<SkinGroup> {
        let num_skins = self.skins.len();
        let flat: Vec<u8> = self
            .sections
            .per_skin_extra
            .iter()
            .flatten()
            .copied()
            .collect();
        if flat.len() != num_skins * 16 {
            return Vec::new();
        }
        let counts_bytes = &flat[..num_skins * 4];
        let groups_bytes = &flat[num_skins * 4..];

        let mut out = Vec::with_capacity(num_skins);
        let mut cursor = 0usize;
        for i in 0..num_skins {
            let count = read_u32_le(counts_bytes, i * 4) as usize;
            let grp = &groups_bytes[i * 12..(i + 1) * 12];
            let name = read_cstr(&grp[..8]);
            out.push(SkinGroup {
                name,
                skin_index: i,
                first_triangle: cursor,
                triangle_count: count,
            });
            cursor += count;
        }
        out
    }

    /// Decodes all triangles (`section_c` vertex indices + `tri_block` per-corner
    /// UVs + `skin_groups` skin index assignment).
    pub fn triangles(&self) -> Vec<CtcTriangle> {
        let num_tris = self.num_triangles();
        let groups = self.skin_groups();
        let mut skin_for_tri = vec![0usize; num_tris];
        for g in &groups {
            let end = (g.first_triangle + g.triangle_count).min(num_tris);
            for slot in &mut skin_for_tri[g.first_triangle..end] {
                *slot = g.skin_index;
            }
        }

        let mut out = Vec::with_capacity(num_tris);
        for (t, &skin_index) in skin_for_tri.iter().enumerate() {
            let c0 = t * 3;
            let v0 = read_u16_le(&self.sections.section_c, c0 * 2);
            let v1 = read_u16_le(&self.sections.section_c, (c0 + 1) * 2);
            let v2 = read_u16_le(&self.sections.section_c, (c0 + 2) * 2);

            let uv = |corner: usize| {
                let b = &self.sections.tri_block[corner];
                [read_f32_le(b, 0), read_f32_le(b, 4)]
            };

            out.push(CtcTriangle {
                vertex_indices: [v0, v1, v2],
                uvs: [uv(c0), uv(c0 + 1), uv(c0 + 2)],
                skin_index,
            });
        }
        out
    }

    /// Decodes the primary skeletal bone hierarchy from `sections.block_164`.
    pub fn skeleton_bones(&self) -> Vec<SkeletonBone> {
        self.sections
            .block_164
            .iter()
            .map(|b| {
                let parent_1based = read_u32_le(b, 0) as usize;
                let parent = if parent_1based == 0 {
                    None
                } else {
                    Some(parent_1based - 1)
                };
                let child_count = read_u32_le(b, 4);
                let child_count_duplicate = read_u32_le(b, 8);
                let rest_offset = [read_f32_le(b, 12), read_f32_le(b, 16), read_f32_le(b, 20)];
                let rest_pitch_deg = read_f32_le(b, 24);
                let rest_bank_deg = read_f32_le(b, 28);
                let bone_length = read_f32_le(b, 32);
                let mut bind_matrix = [0.0f32; 16];
                for (i, slot) in bind_matrix.iter_mut().enumerate() {
                    *slot = read_f32_le(b, 36 + i * 4);
                }
                let mut inv_bind_matrix = [0.0f32; 16];
                for (i, slot) in inv_bind_matrix.iter_mut().enumerate() {
                    *slot = read_f32_le(b, 100 + i * 4);
                }
                SkeletonBone {
                    parent,
                    child_count,
                    child_count_duplicate,
                    rest_offset,
                    rest_pitch_deg,
                    rest_bank_deg,
                    bone_length,
                    bind_matrix,
                    inv_bind_matrix,
                    raw: *b,
                }
            })
            .collect()
    }

    /// Decodes all named animation sequence headers from `sections.block_g`.
    pub fn animations(&self) -> Vec<AnimationSeq> {
        self.sections
            .block_g
            .iter()
            .map(|b| AnimationSeq {
                name: read_cstr(&b[..16]),
                flags: read_u32_le(b, 16),
                frame_count: read_u32_le(b, 20),
            })
            .collect()
    }

    /// Number of 24-byte transform tracks per keyframe in `sections.section_h_i`:
    /// either `skeleton_bones.len() + 1` (track 0 is root motion, 120/140 retail
    /// files) or `skeleton_bones.len()` (bones directly, 20/140 retail files).
    pub fn keyframe_tracks_per_frame(&self) -> usize {
        let kf = self.num_keyframes();
        if kf == 0 {
            return 0;
        }
        self.sections.section_h_i.len() / (kf * 24)
    }

    /// Returns all transform tracks for `frame_index` (`0..self.num_keyframes()`).
    pub fn keyframe(&self, frame_index: usize) -> Option<Vec<KeyframeTransform>> {
        let kf = self.num_keyframes();
        let tracks = self.keyframe_tracks_per_frame();
        if frame_index >= kf || tracks == 0 {
            return None;
        }
        let base = frame_index * tracks * 24;
        let end = base + tracks * 24;
        let slice = self.sections.section_h_i.get(base..end)?;
        let mut out = Vec::with_capacity(tracks);
        for t in 0..tracks {
            let b = &slice[t * 24..(t + 1) * 24];
            out.push(KeyframeTransform {
                translation: [read_f32_le(b, 0), read_f32_le(b, 4), read_f32_le(b, 8)],
                rotation_deg: [read_f32_le(b, 12), read_f32_le(b, 16), read_f32_le(b, 20)],
            });
        }
        Some(out)
    }

    /// Decodes all facial/lip-sync morph targets from `sections.names_and_data`.
    pub fn morph_targets(&self) -> Vec<MorphTarget> {
        let num_morphs = self.header.raw[12] as usize;
        if num_morphs == 0 {
            return Vec::new();
        }
        let data = &self.sections.names_and_data;
        if data.len() < num_morphs * 32 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(num_morphs);
        let mut body_off = num_morphs * 32;
        for i in 0..num_morphs {
            let h = &data[i * 32..(i + 1) * 32];
            let name = read_cstr(&h[..16]);
            let count = read_u32_le(h, 16) as usize;
            let needed = count * 16;
            if body_off + needed > data.len() {
                break;
            }
            let body = &data[body_off..body_off + needed];
            let mut vertex_indices = Vec::with_capacity(count);
            for k in 0..count {
                vertex_indices.push(read_u32_le(body, k * 4));
            }
            let pos_base = count * 4;
            let mut positions = Vec::with_capacity(count);
            for k in 0..count {
                let p = pos_base + k * 12;
                positions.push([
                    read_f32_le(body, p),
                    read_f32_le(body, p + 4),
                    read_f32_le(body, p + 8),
                ]);
            }
            out.push(MorphTarget {
                name,
                vertex_indices,
                positions,
            });
            body_off += needed;
        }
        out
    }

    /// Optional per-triangle-corner RGBA/BGRA vertex colors (`sections.frame_tail`),
    /// present when `header.raw[17] == 3 * num_triangles()` (`None` when empty).
    pub fn corner_colors(&self) -> Option<Vec<[u8; 4]>> {
        if self.sections.frame_tail.is_empty() {
            None
        } else {
            Some(self.sections.frame_tail.clone())
        }
    }

    /// Evaluates linear blend skinning for `frame_index` (`0..self.num_keyframes()`),
    /// returning skinned vertices (positions + normals) in upright Z-up model space.
    ///
    /// Uses the `skeleton_bones()` hierarchy and `inv_bind_matrix`, `vertex_weights`
    /// (`STGW`), and `keyframe(frame_index)` LightWave HPB bone transforms (skipping
    /// the optional leading LightWave Y-up root track when `tracks == num_bones + 1`
    /// so both `tracks == num_bones` and `tracks == num_bones + 1` models evaluate
    /// directly in Z-up character space).
    ///
    /// Returns `None` if `frame_index` is out of range, `vertex_weights` is missing,
    /// or the model has no skeleton bones.
    pub fn skin_frame(&self, frame_index: usize) -> Option<Vec<CtcVertex>> {
        let kf_tracks = self.keyframe(frame_index)?;
        self.skin_from_tracks(&self.vertices(), &kf_tracks)
    }

    /// Like [`CtcModel::skin_frame`], but evaluates a blended pose between
    /// `frame_a` and `frame_b` at `t` (`0.0` = `frame_a`, `1.0` = `frame_b`),
    /// interpolating each bone's translation linearly and its HPB rotation
    /// (`rotation_deg`) component-wise via shortest-path angle interpolation
    /// (wrapping the delta into `[-180, 180)` before lerping, so e.g.
    /// `179deg -> -179deg` blends through 180 degrees, not back through 0).
    /// This is adjacent-keyframe interpolation only (the two nearest sampled
    /// poses), which is why naive-but-wrap-safe per-component lerp is
    /// sufficient here - a full quaternion slerp would only matter for
    /// interpolating across large, non-adjacent rotation gaps.
    pub fn skin_frame_interpolated(
        &self,
        frame_a: usize,
        frame_b: usize,
        t: f32,
    ) -> Option<Vec<CtcVertex>> {
        let tracks = self.interpolated_tracks(frame_a, frame_b, t)?;
        self.skin_from_tracks(&self.vertices(), &tracks)
    }

    /// Evaluates a skinned pose at normalized time `t` (`0.0..=1.0`) within
    /// one named [`AnimationSeq`] (see [`CtcModel::animations`] /
    /// [`AnimationSeq::keyframe_range`]), interpolating between the two
    /// nearest keyframes in the sequence's range. Returns `None` if the
    /// sequence's keyframe range is empty or out of bounds for this model
    /// (see module docs for the small set of known-residual sequences this
    /// can affect).
    pub fn skin_at_sequence_time(&self, seq: &AnimationSeq, t: f32) -> Option<Vec<CtcVertex>> {
        let (lo, hi, frac) = self.resolve_sequence_frames(seq, t)?;
        self.skin_frame_interpolated(lo, hi, frac)
    }

    /// Like [`CtcModel::skin_at_sequence_time`], but first blends one or more
    /// [`MorphTarget`]s (each a `(target, weight)` pair - `weight` `0.0` = no
    /// effect, `1.0` = fully replaced by the morph's own position) onto the
    /// bind-pose vertices **before** skinning, via [`CtcModel::apply_morph`].
    ///
    /// This order matters: a morph target's `positions` are absolute
    /// positions in bind/rest space (see [`MorphTarget`] docs), which is a
    /// *different* coordinate space per vertex than already-skinned
    /// (posed/world-space) output - every vertex has its own bone transform
    /// applied during skinning. Blending a rest-space target directly onto
    /// posed output mixes two incompatible spaces and produces nonsense for
    /// any vertex whose bone transform differs from identity - confirmed in
    /// practice: an earlier post-skin-blend implementation visibly shot one
    /// vertex far from the character's body into a long, wrong-looking
    /// spike. Blending in rest space first and skinning the *result*
    /// (standard blend-shape practice) is correct because every affected
    /// vertex still gets skinned through its own normal bone weights
    /// afterward.
    pub fn skin_at_sequence_time_morphed(
        &self,
        seq: &AnimationSeq,
        t: f32,
        morphs: &[(&MorphTarget, f32)],
    ) -> Option<Vec<CtcVertex>> {
        let (lo, hi, frac) = self.resolve_sequence_frames(seq, t)?;
        let tracks = self.interpolated_tracks(lo, hi, frac)?;
        let mut bind = self.vertices();
        for (morph, weight) in morphs {
            Self::apply_morph(&mut bind, morph, *weight);
        }
        self.skin_from_tracks(&bind, &tracks)
    }

    /// Resolves the two nearest absolute keyframe indices and the blend
    /// fraction between them for normalized time `t` within `seq`'s
    /// [`AnimationSeq::keyframe_range`]. `None` if that range is empty or
    /// out of bounds for this model.
    fn resolve_sequence_frames(&self, seq: &AnimationSeq, t: f32) -> Option<(usize, usize, f32)> {
        let range = seq.keyframe_range();
        if range.is_empty() || range.end > self.num_keyframes() {
            return None;
        }
        let t = t.clamp(0.0, 1.0);
        let span = (range.len() - 1).max(1) as f32;
        let pos = t * span;
        let lo = range.start + (pos.floor() as usize).min(range.len() - 1);
        let hi = range.start + (pos.ceil() as usize).min(range.len() - 1);
        Some((lo, hi, pos.fract()))
    }

    /// Resolves `frame_a`/`frame_b`'s keyframe tracks and blends them at `t`
    /// (see [`CtcModel::skin_frame_interpolated`] for the interpolation
    /// method). Returns `frame_a`'s (or `frame_b`'s) tracks directly,
    /// unblended, when `frame_a == frame_b` or `t` is at an endpoint.
    fn interpolated_tracks(
        &self,
        frame_a: usize,
        frame_b: usize,
        t: f32,
    ) -> Option<Vec<KeyframeTransform>> {
        if frame_a == frame_b || t <= 0.0 {
            return self.keyframe(frame_a);
        }
        if t >= 1.0 {
            return self.keyframe(frame_b);
        }
        let tracks_a = self.keyframe(frame_a)?;
        let tracks_b = self.keyframe(frame_b)?;
        if tracks_a.len() != tracks_b.len() {
            return None;
        }
        Some(
            tracks_a
                .iter()
                .zip(tracks_b.iter())
                .map(|(a, b)| lerp_keyframe_transform(a, b, t))
                .collect(),
        )
    }

    /// Blends one [`MorphTarget`] onto bind-pose `vertices` (e.g. from
    /// [`CtcModel::vertices`]) in place, at `weight` (`0.0` = no effect,
    /// `1.0` = fully replaced by the morph's own position) - see
    /// [`CtcModel::skin_at_sequence_time_morphed`] for why this must happen
    /// *before* skinning, not after. `positions` are absolute (see
    /// [`MorphTarget`] docs), so this linearly interpolates each affected
    /// vertex's position toward the morph's target position; vertex normals
    /// are left unchanged (no normal data is stored per morph target).
    pub fn apply_morph(vertices: &mut [CtcVertex], morph: &MorphTarget, weight: f32) {
        if weight <= 0.0 {
            return;
        }
        let w = weight.min(1.0);
        for (&vi, &target) in morph.vertex_indices.iter().zip(morph.positions.iter()) {
            let Some(v) = vertices.get_mut(vi as usize) else {
                continue;
            };
            for (p, t) in v.position.iter_mut().zip(target.iter()) {
                *p += (t - *p) * w;
            }
        }
    }

    /// Core linear-blend-skinning evaluator shared by every `skin_*` method:
    /// takes bind-pose vertices (optionally pre-morphed) and already-resolved
    /// (or already-blended) per-track transforms, and evaluates the skeleton
    /// + `STGW` weights against them.
    fn skin_from_tracks(
        &self,
        bind_verts: &[CtcVertex],
        kf_tracks: &[KeyframeTransform],
    ) -> Option<Vec<CtcVertex>> {
        let weights = self.vertex_weights.as_ref()?;
        let bones = self.skeleton_bones();
        if bones.is_empty() {
            return None;
        }
        let nb = bones.len();
        if kf_tracks.len() < nb {
            return None;
        }
        // When `kf_tracks.len() == nb + 1` (120/140 retail files), track 0 is
        // the LightWave scene root node (typically pitch -90° for Y-up); the
        // trailing `nb` tracks are bones `0..nb` directly in Z-up space.
        let track_offset = kf_tracks.len() - nb;

        let mut world = vec![[[0.0f32; 4]; 4]; nb];
        let mut computed = vec![false; nb];

        // Resolve in topological order (parents may occasionally appear after
        // children, though in practice most skeletons are parent-first).
        let mut remaining = nb;
        while remaining > 0 {
            let mut progressed = false;
            for i in 0..nb {
                if computed[i] {
                    continue;
                }
                let parent_ready = bones[i].parent.is_none_or(|p| p < nb && computed[p]);
                if !parent_ready {
                    continue;
                }
                let t = kf_tracks[track_offset + i];
                let local = hpb_translation_matrix(t.translation, t.rotation_deg);
                world[i] = match bones[i].parent {
                    Some(p) if p < nb => mat4_mul(&local, &world[p]),
                    _ => local,
                };
                computed[i] = true;
                remaining -= 1;
                progressed = true;
            }
            if !progressed {
                return None;
            }
        }

        let skin_mats: Vec<[[f32; 4]; 4]> = (0..nb)
            .map(|i| {
                let m = &bones[i].inv_bind_matrix;
                let inv_bind = [
                    [m[0], m[1], m[2], m[3]],
                    [m[4], m[5], m[6], m[7]],
                    [m[8], m[9], m[10], m[11]],
                    [m[12], m[13], m[14], m[15]],
                ];
                mat4_mul(&inv_bind, &world[i])
            })
            .collect();

        let mut out = Vec::with_capacity(bind_verts.len());
        for (vi, v) in bind_verts.iter().enumerate() {
            let ws = &weights[vi];
            if ws.is_empty() {
                out.push(CtcVertex {
                    position: [-v.position[0], v.position[1], -v.position[2]],
                    normal: [-v.normal[0], v.normal[1], -v.normal[2]],
                });
                continue;
            }
            let mut pos = [0.0f32; 3];
            let mut norm = [0.0f32; 3];
            for bw in ws {
                let Some(m) = skin_mats.get(bw.bone_index as usize) else {
                    continue;
                };
                let tp = mat4_mul_point(v.position, m);
                let tn = mat4_mul_vec(v.normal, m);
                for k in 0..3 {
                    pos[k] += tp[k] * bw.weight;
                    norm[k] += tn[k] * bw.weight;
                }
            }
            let nlen = (norm[0] * norm[0] + norm[1] * norm[1] + norm[2] * norm[2]).sqrt();
            if nlen > 1e-6 && nlen.is_finite() {
                norm = [norm[0] / nlen, norm[1] / nlen, norm[2] / nlen];
            }
            out.push(CtcVertex {
                position: pos,
                normal: norm,
            });
        }
        Some(out)
    }
}

fn mat4_mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] =
                a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + a[i][3] * b[3][j];
        }
    }
    out
}

fn mat4_mul_point(v: [f32; 3], m: &[[f32; 4]; 4]) -> [f32; 3] {
    [
        v[0] * m[0][0] + v[1] * m[1][0] + v[2] * m[2][0] + m[3][0],
        v[0] * m[0][1] + v[1] * m[1][1] + v[2] * m[2][1] + m[3][1],
        v[0] * m[0][2] + v[1] * m[1][2] + v[2] * m[2][2] + m[3][2],
    ]
}

fn mat4_mul_vec(v: [f32; 3], m: &[[f32; 4]; 4]) -> [f32; 3] {
    [
        v[0] * m[0][0] + v[1] * m[1][0] + v[2] * m[2][0],
        v[0] * m[0][1] + v[1] * m[1][1] + v[2] * m[2][1],
        v[0] * m[0][2] + v[1] * m[1][2] + v[2] * m[2][2],
    ]
}

/// Interpolates one Euler-angle degree component from `a` to `b` at `t` via
/// the shortest angular path (wrapping the raw difference into `[-180,
/// 180)` first), rather than a naive linear lerp of the raw values - which
/// would go the long way around for e.g. `179deg -> -179deg`.
fn lerp_angle_deg(a: f32, b: f32, t: f32) -> f32 {
    let mut diff = (b - a) % 360.0;
    if diff > 180.0 {
        diff -= 360.0;
    } else if diff < -180.0 {
        diff += 360.0;
    }
    a + diff * t
}

fn lerp_keyframe_transform(
    a: &KeyframeTransform,
    b: &KeyframeTransform,
    t: f32,
) -> KeyframeTransform {
    KeyframeTransform {
        translation: std::array::from_fn(|i| {
            a.translation[i] + (b.translation[i] - a.translation[i]) * t
        }),
        rotation_deg: std::array::from_fn(|i| {
            lerp_angle_deg(a.rotation_deg[i], b.rotation_deg[i], t)
        }),
    }
}

/// Builds a row-vector LightWave HPB (Heading-Y, Pitch-X, Bank-Z) transform
/// matrix `R_bank(b) * R_pitch(p) * R_heading(h)` with translation in row 3.
fn hpb_translation_matrix(t: [f32; 3], rot_deg: [f32; 3]) -> [[f32; 4]; 4] {
    let (sh, ch) = rot_deg[0].to_radians().sin_cos();
    let (sp, cp) = rot_deg[1].to_radians().sin_cos();
    let (sb, cb) = rot_deg[2].to_radians().sin_cos();

    let rh = [
        [ch, 0.0, -sh, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [sh, 0.0, ch, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let rp = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, cp, sp, 0.0],
        [0.0, -sp, cp, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let rb = [
        [cb, sb, 0.0, 0.0],
        [-sb, cb, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    let mut m = mat4_mul(&mat4_mul(&rb, &rp), &rh);
    m[3][0] = t[0];
    m[3][1] = t[1];
    m[3][2] = t[2];
    m
}

/// Attempts the `stgw_chunk` per-vertex blend-weight parse described in the
/// module docs. Returns `None` (rather than guessing) if the chunk doesn't
/// start with `"STGW"`, if any entry's `count`/`weight` look implausible,
/// or if the parse doesn't consume the chunk exactly - matches all
/// 140/140 real `version == 11` files; see the module docs.
fn parse_vertex_weights(
    stgw_chunk: &[u8],
    expected_entries: usize,
) -> Option<Vec<Vec<BoneWeight>>> {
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

fn parse_sections(
    data: &[u8],
    raw: &[u32; 19],
    st: &[u32; SECTION_TABLE_LEN],
) -> Result<CtcSections, CtcError> {
    let s = |i: usize| st[i] as usize;
    let r = |i: usize| raw[i] as usize;

    let vertex_block_a = as_records(
        slice_range(data, s(0), s(1), "vertex_block_a")?,
        r(5),
        "vertex_block_a",
    )?;
    let vertex_block_b = as_records(
        slice_range(data, s(1), s(2), "vertex_block_b")?,
        r(5),
        "vertex_block_b",
    )?;
    let section_c = slice_range(data, s(2), s(3), "section_c")?.to_vec();
    let tri_block = as_records(
        slice_range(data, s(3), s(4), "tri_block")?,
        r(6),
        "tri_block",
    )?;
    if r(6) != r(7) * 3 {
        return Err(CtcError::InvariantViolation("raw[6] != 3 * raw[7]"));
    }
    let expected_sc_len = (r(6) * 2 + 3) & !3;
    if section_c.len() != expected_sc_len {
        return Err(CtcError::InvariantViolation(
            "section_c length != 4-byte-padded 2*raw[6]",
        ));
    }
    let block_164 = as_records(
        slice_range(data, s(4), s(5), "block_164")?,
        r(11),
        "block_164",
    )?;
    let stgw_chunk = slice_range(data, s(5), s(6), "stgw_chunk")?.to_vec();
    let block_g = as_records(slice_range(data, s(6), s(7), "block_g")?, r(10), "block_g")?;
    // section_table[8] is opaque/uninitialized (see module docs) - skip it
    // entirely and span straight from entry 7 to entry 9.
    let section_h_i = slice_range(data, s(7), s(9), "section_h_i")?.to_vec();
    // [s9..s11) holds morph targets (names_and_data); [s11..s10) holds
    // skin_tri_counts (num_skins * 4); [s10..s12) holds skin_groups (num_skins * 12).
    let names_and_data = slice_range(data, s(9), s(11), "names_and_data")?.to_vec();
    let per_skin_extra = as_records(
        slice_range(data, s(11), s(12), "per_skin_extra")?,
        r(4),
        "per_skin_extra",
    )?;
    let bones: Vec<[u8; 28]> =
        as_records(slice_range(data, s(12), s(13), "bones")?, r(15), "bones")?;
    let bones: Vec<BoneRecord> = bones.iter().map(BoneRecord::from_bytes).collect();

    // section_table[14] is sometimes bogus (observed 0), so the
    // frames/frame_tail split is computed from confirmed counts instead
    // of read from the table, then cross-checked against the file length
    // (== section_table[15], already validated above).
    let frame_end = s(13) + r(7) * 40;
    let frames = as_records(
        slice_range(data, s(13), frame_end, "frames")?,
        r(7),
        "frames",
    )?;
    let frame_tail_len = r(17) * 4;
    if frame_end + frame_tail_len != data.len() {
        return Err(CtcError::InvariantViolation(
            "s13 + raw[7]*40 + raw[17]*4 != file length",
        ));
    }
    let frame_tail = as_records(
        slice_range(data, frame_end, data.len(), "frame_tail")?,
        r(17),
        "frame_tail",
    )?;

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

/// Parses the `version == 8` `SMDL` variant (`npcs\rowdy.ctc_new`, the only
/// real example in the retail corpus - see the module docs' "What's
/// confirmed for `version == 8`" section for the byte-exact derivation).
/// Structurally identical to [`parse_sections`]/[`CtcModel::parse`]'s
/// `version == 11` path - same field meanings at the same header byte
/// offsets through `raw[15]` (byte 64), same payload section order and
/// formulas - except: the skins-table start offset is a real per-file value
/// (not the hardcoded constant 144), the header carries 3 fewer trailing
/// `u32`s, and the section table has 15 entries instead of 16 because this
/// version's exporter never emitted the second half of `per_skin_extra`
/// (the `num_skins * 12`-byte per-skin name/end-index descriptors) - only
/// the `num_skins * 4`-byte triangle-count prefix exists on disk.
fn parse_legacy_v8(data: &[u8], version_extra: u16) -> Result<CtcModel, CtcError> {
    let mut raw16 = [0u32; LEGACY_RAW_LEN];
    for (i, slot) in raw16.iter_mut().enumerate() {
        *slot = read_u32_le(data, 4 + i * 4);
    }
    let num_skins = raw16[4];

    let skins_start = read_u32_le(data, LEGACY_SKIN_START_OFFSET);
    let skins_end = read_u32_le(data, LEGACY_SKINS_END_OFFSET);
    if skins_end != skins_start + 64 * num_skins {
        return Err(CtcError::InvariantViolation(
            "v8 skins_end != skins_start + 64*num_skins",
        ));
    }

    // table[0] is the skins-table end (mirrors v11's `section_table[0]`);
    // table[1..15) are the 14 more `u32`s at a fixed offset, ending in EOF.
    // table[8] and table[10] are opaque/uninitialized, exactly like v11's
    // known-unreliable entries - never read directly below.
    let mut table = [0u32; 15];
    table[0] = skins_end;
    for i in 0..LEGACY_SECTION_TABLE_LEN {
        table[1 + i] = read_u32_le(data, LEGACY_SECTION_TABLE_OFFSET + i * 4);
    }
    if table[14] as usize != data.len() {
        return Err(CtcError::InvariantViolation(
            "v8 final section-table entry != file length",
        ));
    }

    let mut skins = Vec::with_capacity(num_skins as usize);
    for i in 0..num_skins as usize {
        let start = skins_start as usize + i * SKIN_SLOT_LEN;
        skins.push(read_cstr(slice_range(
            data,
            start,
            start + SKIN_SLOT_LEN,
            "skins",
        )?));
    }

    let sections = parse_sections_v8(data, &raw16, &table)?;
    let vertex_weights = parse_vertex_weights(&sections.stgw_chunk, sections.vertex_block_a.len());
    let payload = data[skins_end as usize..].to_vec();

    let mut raw19 = [0u32; 19];
    raw19[..LEGACY_RAW_LEN].copy_from_slice(&raw16);
    let mut section_table16 = [0u32; SECTION_TABLE_LEN];
    section_table16[..15].copy_from_slice(&table);
    section_table16[15] = table[14]; // pad to the fixed 16-entry shape with a duplicate EOF, not real file data

    Ok(CtcModel {
        header: CtcHeader {
            version: LEGACY_VERSION,
            version_extra,
            num_skins,
            raw: raw19,
        },
        skins,
        section_table: section_table16,
        payload,
        sections,
        vertex_weights,
    })
}

/// `version == 8` counterpart to [`parse_sections`] - see
/// [`parse_legacy_v8`]'s docs for what differs and why.
fn parse_sections_v8(
    data: &[u8],
    raw: &[u32; LEGACY_RAW_LEN],
    st: &[u32; 15],
) -> Result<CtcSections, CtcError> {
    let s = |i: usize| st[i] as usize;
    let r = |i: usize| raw[i] as usize;

    let vertex_block_a = as_records(
        slice_range(data, s(0), s(1), "vertex_block_a")?,
        r(5),
        "vertex_block_a",
    )?;
    let vertex_block_b = as_records(
        slice_range(data, s(1), s(2), "vertex_block_b")?,
        r(5),
        "vertex_block_b",
    )?;
    let section_c = slice_range(data, s(2), s(3), "section_c")?.to_vec();
    let tri_block = as_records(
        slice_range(data, s(3), s(4), "tri_block")?,
        r(6),
        "tri_block",
    )?;
    if r(6) != r(7) * 3 {
        return Err(CtcError::InvariantViolation("raw[6] != 3 * raw[7]"));
    }
    let expected_sc_len = (r(6) * 2 + 3) & !3;
    if section_c.len() != expected_sc_len {
        return Err(CtcError::InvariantViolation(
            "section_c length != 4-byte-padded 2*raw[6]",
        ));
    }
    let block_164 = as_records(
        slice_range(data, s(4), s(5), "block_164")?,
        r(11),
        "block_164",
    )?;
    let stgw_chunk = slice_range(data, s(5), s(6), "stgw_chunk")?.to_vec();
    let block_g = as_records(slice_range(data, s(6), s(7), "block_g")?, r(10), "block_g")?;
    // table[8] is opaque/uninitialized - skip entirely, span straight from
    // entry 7 to entry 9, exactly like v11's section_table[8].
    let section_h_i = slice_range(data, s(7), s(9), "section_h_i")?.to_vec();
    let names_and_data = slice_range(data, s(9), s(11), "names_and_data")?.to_vec();

    // v8 only stores the `num_skins * 4`-byte triangle-count prefix of
    // `per_skin_extra` - no per-skin name/end-index descriptors exist on
    // disk in this version. Zero-pad each record to the same 16-byte shape
    // `CtcModel::skin_groups` expects so it can be reused unchanged; the
    // real per-skin texture name is already available via `CtcModel::skins`
    // instead (this crate doesn't fabricate the missing name bytes).
    let tri_counts = slice_range(data, s(11), s(12), "per_skin_extra (counts)")?;
    if tri_counts.len() != r(4) * 4 {
        return Err(CtcError::InvariantViolation(
            "v8 skin_tri_counts length != num_skins*4",
        ));
    }
    // Reconstruct the same contiguous [all counts][all zeroed descriptors]
    // byte layout `CtcModel::skin_groups` expects after flattening - the
    // fixed 16-byte-per-record chunking below is just this struct field's
    // storage shape, not a semantic boundary (same as v11's).
    let mut flat = Vec::with_capacity(r(4) * 16);
    flat.extend_from_slice(tri_counts);
    flat.resize(r(4) * 16, 0);
    let per_skin_extra = as_records(&flat, r(4), "per_skin_extra")?;

    let bones: Vec<[u8; 28]> =
        as_records(slice_range(data, s(12), s(13), "bones")?, r(15), "bones")?;
    let bones: Vec<BoneRecord> = bones.iter().map(BoneRecord::from_bytes).collect();

    // There is no separate stored frame_tail count in this header version
    // (unlike v11's `raw[17]`) - the corner-color tail is just whatever
    // remains after the fixed-size `frames` region, exactly like v11's
    // arithmetic (not table-driven) frame/frame_tail split.
    let frame_end = s(13) + r(7) * 40;
    let frames = as_records(
        slice_range(data, s(13), frame_end, "frames")?,
        r(7),
        "frames",
    )?;
    let frame_tail_bytes = slice_range(data, frame_end, data.len(), "frame_tail")?;
    if !frame_tail_bytes.len().is_multiple_of(4) {
        return Err(CtcError::InvariantViolation(
            "v8 frame_tail length not a multiple of 4",
        ));
    }
    let frame_tail = as_records(frame_tail_bytes, frame_tail_bytes.len() / 4, "frame_tail")?;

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
