# MEMORY.md

Shared working notes for this repo (across all AI agents and contributors) -
decisions, known bugs, and open questions that don't belong in `AGENTS.md`
(stable architecture). Update this as things are learned or resolved; prune
entries once they're no longer relevant.

## Known bugs fixed

- **ADAT: `compressed_size == 0` means stored-raw, not a parse failure**:
  the first full-corpus validation pass against all 10 real archives
  failed on 1,252 entries (mostly `.png` textures) with "incomplete
  deflate stream." Root cause: when `compressed_size == 0`, the entry is
  stored uncompressed - read `decompressed_size` bytes directly, no
  zlib. Confirmed by reading the raw bytes at a failing entry's offset
  and finding a genuine PNG magic header. Fixed in `anox-adat::extract`.
- **ADAT directory `checksum` field (offset `140..144`) — SOLVED**: not a
  payload integrity checksum at all, but a 32-bit case-insensitive,
  path-separator-ignoring **filename hash** (`anox_adat::name_hash`):
  uppercase ASCII (`a`–`z` -> `A`–`Z`), skip `\` (and `/`), and
  wrapping-add `(byte as u32) << shift` with `shift = (shift + 4) & 31`
  (plain 32-bit left shift, NOT bit rotation). Confirmed **18,645/18,645**
  (0 mismatches) across all 10 retail `.dat` archives. The earlier note
  claiming every archive's values were distinct missed 14 natural
  within-archive collisions across the full corpus (`GAMEFLOW.dat`: 5,
  `GRAPHICS.dat`: 6, `SOUND.dat`: 1, `TEXTURES.dat`: 2) — e.g.
  `bugaboo\balien0.pcx` vs `bugaboo\ralien0.pcx` both hash to
  `0xa5890056` because `('R' - 'B') << 28 == 0x10 << 28 == 0 mod 2^32`.
  Disassembling retail v1.02's `anoxaux.dll` also confirmed that the
  runtime AFS loader ignores offset `140` on mount and re-hashes names
  internally with `auxPerlHash`.
- **anox-md2: version field packs vertex precision flags (`u8×3` / `11-10-11` / `u16×3`)**:
  the `version` field packs a base version (low 16 bits) + flags (high 16
  bits), and the per-vertex record size is not vanilla's fixed 4 bytes.
  Originally `anox-md2` derived the per-vertex stride arithmetically
  (`(framesize - 40) / num_xyz`) to handle the single base-version-12
  outlier (`objects/sphere.md2`, 8-byte stride), **but still read the
  first 3 bytes as `[u8; 3]`** on every file — which silently garbled all
  539 `flags == 1` models (shrinking NPCs to ~9 units tall and turning
  `objects/health_box.md2` into a spiky abstract blob) and all 73
  `flags == 2` models. Confirmed via Ion Storm's own precision test
  spheres (`3sphere.md2`/`4sphere.md2`/`6sphere.md2`/`sphere.md2`, all
  matching `148.3 × 148.3 × 136.0` bounds) and visually on
  `health_box.md2` (now a crisp 3D red medical cross in a golden ring)
  and full-height `zordos.bsp` NPCs:
  - `flags == 0`: `[u8; 3]` (1,341 files)
  - `flags == 1`: `u32` LE **11-10-11** bitpacked (`x = p & 0x7FF`,
    `y = (p >> 11) & 0x3FF`, `z = (p >> 21) & 0x7FF`, 539 files +
    `objects/sphere.md2`, which has a 4-byte trailing normal instead of
    2-byte)
  - `flags == 2`: `[u16; 3]` LE (73 files)
  Validated against all 1,953/1,953 retail `.md2` models.
- **anox-viewer: model placed at an entity origin rendered invisible**:
  traced through three compounding issues, each confirmed by actually
  rendering and looking at the output, not by reasoning alone:
  1. The default establishing-shot camera sits outside the level looking
     in - an interior-placed model is legitimately occluded by exterior
     walls from that angle. Not a bug, just the wrong camera for the job.
  2. A first attempt at an interior "closeup" camera used a blind fixed
     offset (`origin + (60,60,150)`) that landed *inside* wall geometry,
     producing a blurry single-texture close-up instead of a room view.
     Fixed by adding `BspFile::leaf_at`/`CONTENTS_SOLID` (walks the BSP
     node tree) and `anox-viewer::find_vantage`, which searches for a
     point confirmed open via the BSP's own solidity data.
  3. Even with a real interior camera, the model was *still* invisible:
     its `.md2` mesh pivot isn't at its own base (confirmed on
     `objects/health_box.md2`: local Z range entirely negative), so
     placing it at the floor-level entity origin buried it underground,
     behind the floor's depth buffer. Fixed with `place_on_floor`, which
     aligns the model's lowest vertex to the origin instead of
     translating its raw pivot there.
- **anox-viewer: `find_vantage`'s size-bias didn't actually apply**: a
  first fix added a `min_distance` parameter but sorted preferred
  distances *within* each direction's inner loop - so the current
  direction's "too close" fallback distances were exhausted before ever
  trying a farther distance in the *next* direction, letting direction
  order silently override the distance preference. A barrel-sized prop
  still got a camera almost inside it. Fixed by restructuring into two
  full passes: try every direction at acceptable (`>= min_distance`)
  distances first, only fall back to closer ones if nothing anywhere
  clears both the open-space and line-of-sight checks.
- **Clippy drift from a session that got cut off mid-task** (see
  "Environment quirks" below): an interrupted subagent left `anox-bsp`'s new
  entity-parsing code and a few `anox-viewer` functions failing `cargo
  clippy --workspace -- -D warnings` (`while_let_on_iterator`,
  `manual_is_multiple_of`, `explicit_counter_loop`, `needless_range_loop`,
  two legitimate `too_many_arguments` on render functions that take a
  map mesh + a model mesh + transforms). All fixed; the two
  `too_many_arguments` got `#[allow(...)]` matching the existing pattern
  already used on their `_async` counterparts, not a restructure -
  these functions' argument count is inherent to what they do, not
  accidental complexity.
- **anox-viewer: giant `"trigger"` wall blocking `zordos.bsp` doorway**:
  `build_textured_mesh` originally walked all of `bsp.faces`, which includes
  brush-entity submodels (`models[1..]`, e.g. `zordos.bsp`'s `*1`
  `trigger_changelevel`) as well as `SURF_NODRAW` world faces (present in
  `greattree.bsp` and `whitendon.bsp`). Fixed by iterating
  `BspFile::world_face_range()` (`models[0]`) and skipping
  `SURF_NODRAW | SURF_SKY`.
- **anox-viewer: BSP lightmaps crushed near black when uploaded as sRGB**:
  `qrad` bakes linear radiosity into the `LIGHTING` lump; uploading the
  lightmap atlas as `Rgba8UnormSrgb` applied an extra `^2.2` darken on top
  of the `Rgba8UnormSrgb` diffuse texture. Uploading the lightmap atlas as
  linear `Rgba8Unorm` lets the `Rgba8UnormSrgb` render target apply display
  gamma once to `diffuse_linear * lightmap_linear`, producing accurate neon
  lighting and shadow falloff (visually verified on `zordos.bsp` and
  `tubbys.bsp`).
- **anox-viewer: opaque green display cases in `zordos.bsp` and white catwalk in `tubbys.bsp`**:
  two separate transparency mechanisms were previously ignored:
  1. 32-bit TGA textures with alpha cutouts (`bricks/empty` has `a = 0`
     everywhere; `BRICKS/RAIL` and `tubbys.bsp`'s grated catwalk use
     `a = 0` holes). Fixed by adding `if (c.a < 0.5) { discard; }` in
     `fs_main`.
  2. `SURF_TRANS33` / `SURF_TRANS66` world faces (e.g. `bricks/color9`
     neon-green display-case glass in `zordos.bsp`, `flags = 0x11`).
     Fixed by drawing translucent batches after opaque world + entity
     models using a dedicated `translucent_pipeline` (`BlendState::ALPHA_BLENDING`,
     `depth_write_enabled: false`, `FrontFace::Cw` + `cull_mode: Some(Face::Back)`
     to match Quake II's CW front-face winding and prevent double-blending
     both sides of glass panes). Visually verified on both `zordos.bsp`
     and `tubbys.bsp`.
- **anox-viewer: BSP entity `"rgb"` is an additive lighting bias, not a multiplicative tint**:
  initially `load_map_entities` applied BSP `"rgb"` as a multiplicative
  color tint, which crushed dark props like `onegatestn.bsp`'s `ob_tourstube`
  (`"rgb" "0.4 0.4 0.4"`, dark charcoal `tourstube2.tga` avg 23/255) and
  `zordos.bsp`'s `t_twire2` (`"0.1 0.1 0.1"`) to near-black. Inspecting all
  5,471 non-light `"rgb"` entities across the 98 retail maps showed values
  ranging from `-5.0` to `+10.0` (e.g. `5.0 -5.0 -5.0` on `slutopia.bsp`
  path corners, `1 1 1` on glowing windows/billboards, `0.4 0.4 0.4` on
  `ob_tourstube` hanging over unlit skybox void) — confirming `"rgb"` adds
  to entity lighting (`max(0, lighting + light_bias)`). Added
  `SceneModel::light_bias` + shader `u.light_bias`; visually verified on
  both `onegatestn.bsp` and `zordos.bsp`.
- **anox-atd: `GAMEFLOW.dat :: hivegame\shot\hiveshot.atd` uses `//` comments**:
  validating `anox-atd` beyond `MODELS.dat` (88 files) to `TEXTURES.dat`
  (53), `GAMEFLOW.dat` (44), and `GRAPHICS.dat` (10) caught a single file
  using `// frame index 16` instead of `#`. Accepting both `#` and `//`
  comments brought validation to 195/195 across all 4 archives.
- **anox-viewer: brush submodel UV/lightmap coordinates & `func_door` `angle`**:
  in Quake II BSPs, `func_door`'s `"angle"` key is its slide direction
  (`-2`/`-1`/`0`/`90`/`180`/`270`), NOT a mesh rotation, and brush
  submodels with an `"origin"` key (e.g. `func_door_rotating`) have their
  `texinfo.vecs` and `qrad` lightmaps computed in untranslated local
  vertex space before adding `origin`. Confirmed visually on
  `onegatestn.bsp` (78 visible brush submodels).
- **anox-viewer: skyboxes live in `GRAPHICS.dat :: sky\<name>{rt,lf,bk,ft,up,dn}.*`**:
  68/68 retail maps with a `worldspawn` `"sky"` key resolve all 6 faces in
  `GRAPHICS.dat` (NOT `TEXTURES.dat` or `env\`). Uses vanilla Quake II
  `gl_warp.c` `st_to_vec` face ordering and `ClampToEdge` sampling.
- **anox-ctc (`SMDL`) exploded bind poses & orientation**:
  raw `vertex_block_a` vertices have `-Z` pointing up (matching
  `inv_bind_matrix`'s `(-1, 1, -1)` diagonal) AND several main characters
  (`grumpos\boots.ctc`, `grumpos\grumpos.ctc`, `rho\rho.ctc`) were authored
  with LightWave "exploded" bind poses (neck/beard/legs pulled apart in
  bind pose so weight falloff boxes wouldn't bleed). Caught immediately
  by visually inspecting isolated renders (`boots_iso.png`, `grumpos_iso.png`,
  `rho_iso.png`). Fixed by decoding the primary skeleton (`block_164` parent
  index + 4×4 row-vector `inv_bind_matrix`) and LightWave HPB keyframe
  tracks (`section_h_i`, skipping the optional leading LightWave Y-up root
  track when `tracks == num_bones + 1`) and evaluating linear blend skinning
  (`CtcModel::skin_frame(0)`), which snaps every character cleanly into
  upright Z-up animated pose. Also discovered one retail vertex normal
  (`objects\commbaseflare1.ctc` vertex 70) is `[NaN, NaN, NaN]` from the
  exporter — guarded with face-normal fallback in `anox-viewer`.
- **anox-ctc: `block_g.flags` is the sequence's 1-based absolute start
  keyframe index, not a bitmask or a shared-span marker**: validated by
  testing `flags + frame_count <= num_keyframes + 1` across every sequence
  in all 140 real files - holds for 1369/1374 (99.6%), with only 5 small
  `mystech\*` particle-effect sequences (not characters) slightly over.
  The old "`sum(frame_count) == num_keyframes`" hypothesis only
  coincidentally held for 81/140 files where sequences happen to be
  authored contiguously; it was never the real invariant, which explains
  genuinely overlapping sequences (`grumpos\boots.ctc`'s
  `lookl_a`/`lookl_b`/`lookl_c` ranges visibly overlap) and literal
  duplicate sequence entries (three identical `walk_s` entries in the same
  file) that broke the cumulative-sum model. See
  `AnimationSeq::keyframe_range`.
- **anox-ctc: morph target blending must happen in bind/rest space,
  *before* skinning, not on already-skinned output**: a first
  implementation blended a `MorphTarget`'s absolute target position
  directly onto already-skinned (posed) vertices. This is wrong because
  skinning applies a *different* transform per vertex (depending on that
  vertex's bone weights) - mixing a rest-space target position into
  world-space posed output visibly shot one affected vertex far from the
  character's body (e.g. a 60+-unit-long stray "pole" hanging off
  `grumpos\boots.ctc` when blending the `1_Mouth_A` morph onto an
  animated frame). Fixed by blending the morph onto the bind-pose vertices
  first (`CtcModel::apply_morph` on `self.vertices()`), then skinning the
  *result* through the normal per-vertex bone weights - standard blend-
  shape practice, and the only way every affected vertex still gets
  skinned through its own correct transform. See
  `CtcModel::skin_at_sequence_time_morphed`'s docs for the full
  explanation. Caught by rendering and looking at the output, not by the
  validation suite (which only checked numeric finite-ness/blend-amount,
  not plausibility of the resulting silhouette) - another case for
  "screenshots must actually be inspected," see "Workflow conventions."
- **anox-ctc: `version == 8` (`npcs\rowdy.ctc_new`) decoded - the last
  remaining unsupported `.ctc` file**: previously left as
  `CtcError::UnsupportedVersion` since its skins table isn't at the fixed
  byte 144 every `version == 11` file uses. Hex-inspecting the one real
  example by hand (following this project's standard method: compute
  every header `u32`, cross-check candidate section boundaries against
  known-format strings like the `names_and_data` morph names, then verify
  the full file is accounted for with zero gaps/leftover bytes) found the
  payload section formats are byte-identical to `version == 11`
  (`STGW` weights, `block_g` named animations with the same 1-based
  `flags` start-keyframe convention, `1_Mouth_A`-style morph names, `bones`
  records with the same `0xCDCDCDCD` sentinel) at the *same* meaningful
  header offsets through byte 64. Only the header shape differs: it's 132
  bytes (not 144), the skins-table offset is a real per-file value stored
  at byte 68 (not the hardcoded 144 constant), the section table has 14
  entries instead of 16, and `per_skin_extra` only has its
  `num_skins * 4`-byte triangle-count prefix on disk - the
  `num_skins * 12`-byte per-skin name/end-index descriptor table
  `version == 11` always has was never emitted by this earlier exporter
  version. Confirmed byte-exact (every one of the 269,700 bytes in the one
  real file accounted for, zero gaps, zero overlap) before writing any
  parsing code, per this project's "arithmetic first, then implement"
  discipline - not guessed at despite being a single-file sample with no
  second example to cross-check against. `CtcModel::parse` now handles it
  directly (`parse_legacy_v8`/`parse_sections_v8`), reusing
  `CtcModel::skin_groups`/`vertices`/`triangles`/`skeleton_bones`/
  `vertex_weights`/`morph_targets` unchanged; `skin_groups()`'s `name`
  field is empty for this version (not fabricated) since the real per-skin
  texture name is already in `CtcModel::skins`. Re-running
  `examples/validate.rs`'s full quality-check suite (geometry, skeleton +
  `STGW` bone-index bounds, keyframe ranges, morph blending, frame-0
  skinning) against the live `anoxdata/MODELS.dat` now passes **141/141**,
  up from 140/141.
- **Interactive viewer's `--flythrough` camera looked at the wrong thing on
  its last leg**: computed `look_dir` by extrapolating the raw travel
  direction (`b - a`) rather than aiming at the destination waypoint `b`
  itself. Once the camera got close to the final waypoint this pointed it
  *past* the destination into unintended territory, producing a near-
  black frame (faint triangle silhouettes only - the exact visual
  signature of a prior "camera embedded in a wall" bug, which made it
  worth checking `BspFile::leaf_at`/`CONTENTS_SOLID` at that exact eye
  position before concluding anything - it came back open, ruling that
  theory out and pointing at the look-direction math instead). Fixed by
  aiming from `eye` toward `b` (falling back to the old travel-direction
  vector only in the last instant before `eye` reaches `b` exactly).
- **`--flythrough` silently skipped a whole waypoint**: stepped its
  animation clock from wall-clock `Instant::elapsed()`, so a single slow
  frame (the Vulkan surface-support warning below was enough on this
  machine) could let real elapsed time jump straight past an entire
  leg's time window between two `AboutToWait` ticks, and its last-leg
  index tracking only fires once per *newly observed* leg - a skipped
  leg index never gets a screenshot. Fixed by advancing a fixed virtual
  time step per frame instead of real elapsed time, so every leg is
  visited at least once regardless of how slow any individual frame is
  (the whole fly-through just takes longer in wall-clock time if
  rendering is slow).
- **New walking-physics verification path froze all movement from frame
  one - three independent real bugs, found by direct measurement, not
  guessed at**: debug-logging every tick showed `wish`/`velocity` were
  always nonzero but `slide_move` never moved the player at all.
  1. `pick_waypoints` validated candidate spawn points via a zero-size
     point classification (`BspFile::leaf_at`), not the actual player
     collision box - a point can sit in open space while the real
     16x16x56 box around it still overlaps nearby solid geometry (a nearby
     wall, a low ceiling a few units off to one side). Confirmed directly:
     one real `zordos.bsp` waypoint's point check passed, but
     `trace_box(..., start, start, mins, maxs).start_solid` at that exact
     spot was `true`. Fixed by validating with a real zero-length
     `trace_box` call (the actual player box), not `leaf_at`.
  2. The ground-check probe only looked 2 units below the current
     position. Measured directly on a real `zordos.bsp` point: the actual
     floor was 23.97 units below the eye-height reference point, not
     flush against it - a floor-contact entity `"origin"` isn't
     guaranteed flush against *this specific player hull's* collision
     geometry once offset to eye height. With grounding never detected,
     gravity accelerated unbounded every tick until the player either
     tunneled through thin geometry or fell into the always-solid outer
     void below the map, getting permanently stuck there (`start_solid`
     from then on - the same symptom as bug 1, different cause). Fixed by
     widening the probe to 48 units, adding an explicit `drop_to_floor`
     snap at every spawn point (initial spawn and post-map-transition
     respawn), and capping fall speed as a tunneling safety net.
  3. Even after eye/velocity were confirmed moving correctly, the first
     screenshot was a flat, fully blank frame despite PVS reporting 1000+
     potentially visible faces. Cause: the scripted camera's look
     direction used the *full 3D* vector to the target; right after
     `drop_to_floor`'s small Z correction, `eye` and `target` were nearly
     identical in X/Y, leaving a nearly-pure-vertical residual vector that
     pointed the camera straight up into empty space. Fixed by deriving
     look direction from the horizontal-only vector (already computed for
     movement input) instead.
  Each of these was isolated with a standalone debug binary reproducing
  the exact real coordinates before being accepted as the cause - the
  "camera inside a wall" look of a blank frame was specifically checked
  against `leaf_at`/`CONTENTS_SOLID` and ruled out before looking
  elsewhere, following this project's established "verify, don't assume"
  discipline even under time pressure to just try something.
- **anox-gfx (`GRAPHICS.dat`, `GAMEFLOW.dat`, `SPRITES.dat`) full-corpus
  findings (828 `.pcx` + 5 `.sp2`)**:
  1. **`.pcx` (828/828)**: 807 are 8-bit palettized (`planes=1`, trailing
     `0x0C` + 768-byte VGA palette; font/icon sheets such as
     `fonts\anox12new.pcx` and `icon_player_boots.pcx` use palette index
     `255` as the transparent color key, matching Quake II) and 21 are 24-bit
     planar RGB (`planes=3`, `pal=0`, with even-padded `bytes_per_line`, e.g.
     `291x206` with `bpl=292` in `fonts\bigfont1.pcx`).
  2. **`.sp2` (5/5 in `GRAPHICS.dat`)**: vanilla id Tech 2 `IDS2` v2
     (`12-byte header` + `num_frames * 80-byte dsprframe_t`) followed by an
     extra 80-byte all-zero trailing padding record (`12 + (num_frames + 1) *
     80`) from the C `dsprframe_t frames[1]` struct sizing off-by-one.
- **anox-battle (`BATTLE.dat` `.bed` / `ai\*.txt` / `.ape` / `.scc`)
  full-corpus findings (100% covered)**:
  1. **`.bed` / `.bed_old` (187/187)**: Quake-entity-style `{ "key" "value" }`
     files (`info_battle_manager`, `info_battle_posp` with `alisttext` edges
     `|<uid>*<no|seq>`, and monster spawns using `OBJECTS.dat` `#monster`
     names). Two `.bed` files (`bricksc0.bed`, `routubes23.bed`) and both
     `.bed_old` backups glue the opening `{` onto `// START OF BATTLE FILE{`.
  2. **`ai\*.txt` (93/93)**: recursive condition-block AI DSL (boss scripts
     like `rictus.txt`, `wimpa.txt`, `left_detta_mechanic.txt` nest condition
     blocks inside outer blocks); `ai\hive_queen.txt` contains one
     Windows-1252 `0x92` byte in a comment.
  3. **`BATTLE.dat` `.ape` (38/38)**: confirmed identical format to
     `GAMEFLOW.dat` (`anox-ape` validates 38/38, 3,211 strings, 0 problems).
  4. **`.scc` (3 files)**: `vssver.scc` (`34 12 01 00`) — Microsoft Visual
     SourceSafe metadata accidentally packed into `BATTLE.dat`.
- **anox-sound (`SOUND.dat` + `anoxdata/MUSIC/` + `anoxdata/SOUND/`) full-corpus findings
  (100% validated across all 4,666 audio/lip/scn files)**:
  1. **`.scn` files (943/943) are voiced-dialogue descriptors, NOT
     soundscapes**: every `.scn` contains `soundfile=<audio>` plus optional
     `actor1=` (691) and `actor2=` (1: `dialog\boots\sock.scn`) pointing to
     Magpie `.lip` tracks.
  2. **`.lip` files (682/682, 71,658 keyframes) are 30-FPS Magpie Pro CSV
     tables** (`FramesPerSecond=30.000000` confirmed from `paco_impaco.mgp`).
     Two files (`sockb.lip`, `sockg.lip`) have a 3-column `Frame#,eyes,Mouth`
     header and `sockg.lip` uses **sparse** non-contiguous frame numbers
     (`0, 135, 136, 139, ...`), requiring binary-search step-hold lookup.
     All 11 observed viseme tokens (`<none>`, `closed`, `A`..`I`) map 1-to-1
     to `.ctc` character morph targets (`1_Mouth_A`..`1_Mouth_I`,
     `1_MouthClosed`).
  3. **`.wav` files (1,935/1,935)**: 1,932 in `SOUND.dat` + 2 in `MUSIC/` + 1
     in `SOUND/`; 100% uncompressed PCM (`format_tag == 1`, 8-bit or 16-bit,
     mono or stereo, 11025/22050/44100 Hz, 4,095.8s total).
  4. **`.mp3` files (1,106/1,106)**: 2 in `SOUND.dat` + 111 in `MUSIC/` +
     993 in `SOUND/` (18,720.1s total), all decoding cleanly via pure-Rust
     `symphonia` (`features = ["mp3"]`, zero C dependencies).
  5. **Live output & spectrum calibration**: `AudioOutput` streams 44.1 kHz
     stereo s16le PCM to `pw-cat` (with `pacat`/`aplay`/silent fallback) so no
     C audio library or `flake.nix` change is needed on NixOS. Broadband MP3
     music distributes energy across 16 Goertzel bands, so `AudioMixer`
     calibrates band magnitudes with `power.sqrt() / (n * 0.045)` to give
     responsive spectrum bars without saturating.
- **anox-apd (`PARTICLES.dat` `APD1` particles) full-corpus findings
  (855/855 files, 1,475 generators)**:
  1. All 854 `.apd` files plus extensionless `lee\untitled1` begin with
     `APD1`, are pure ASCII (0 non-ASCII bytes), use exactly 23 keys, and
     have `0x00000000` flags on every track keyframe.
  2. All 259 custom `genblend` entries are `0x0302 : 0x0303` (`GL_SRC_ALPHA,
     GL_ONE_MINUS_SRC_ALPHA`); omitting `genblend` (1,216 generators)
     defaults to additive `GL_SRC_ALPHA, GL_ONE` glow.
  3. 1,282/1,291 `gentexture` refs resolve directly to `.png` files inside
     `PARTICLES.dat` (the remaining 9 are 8 artist scratch paths + 1 `.atd`
     in `MODELS.dat`); omitting `gentexture` uses a radial soft-glow sprite.
  4. BSP `spew` (193) and `func_particle` (18) entities use an older
     64-digit packed `"message"` format, whereas `.apd` emitters are spawned
     from Cinemachronox `.s` scripts via `np=`/`npsimple=` (626 ambient hits).
- **anox-script (`SCRIPTS.dat` Cinemachronox `.s` scripts) full-corpus
  findings (1,617/1,617 files, 566,558 paths, 211,722 nodes)**:
  1. **1,616 / 1,617 files** are pure-ASCII Cinemachronox Version 3 scripts
     (`v15`: 1 file / 203 paths, `v16`: 24 files / 203 paths, `v17`: 2 files /
     283 paths, `v18`: 1,589 files / 353 paths adding `Scale3D` tracks); the
     single outlier `battle\codebattlesounds.s` (197 lines) is a plain
     `soundonce=<wav>` precache list (`ScriptFile::CommandList`).
  2. **Velocity-scaled Hermite tangents**: arithmetic cross-checks on
     consecutive `Cubic3D` keyframes in `ambi_baltown.s` confirmed that
     stored tangent vectors are velocities in units/sec (`dP/dt`), so cubic
     Hermite evaluation multiplies `m0`/`m1` by segment `dt`.
  3. **69 retail paths have mismatched `declared_count` headers** (e.g.
     `ambi_commiteon.s` path 18 declares 1 with 0 nodes; `limbus_scene86a_*.s`
     paths 300/303/304 declare 0 with 1–3 nodes); the parser stores
     `declared_count` verbatim and reads all actual `node:` lines until the
     next `path:`/`block:`/EOF.
  4. **Flag fields & node `param` — now decoded** (full distributions in
     `anox-script`'s module docs; gated in `examples/validate.rs`):
     `block.flags` is always `0` (1,616/1,616) and `node.flags` always `0`
     (211,722/211,722). `path.flags` takes only 10 distinct values:
     bit 2 (`PATH_FLAG_GLOBAL`) is an exact biconditional for the trailing
     global tracks (4,848/4,848, no actor path); bit 6
     (`PATH_FLAG_ACTIVE`) marks active/enabled paths — 42,826/42,842
     carrying it have nodes, while 9,882 non-empty paths lack it
     (disabled tracks with stale keyframes; ambient scripts agree at
     98.5%, Roll/battle paths least). Neither the crate evaluator nor the
     `anox-game` director consults `path.flags`, so whether retail skipped
     inactive paths is unestablished. Bits 3/4/5 are mutually exclusive
     one-hot editor flags (227/149/364 paths; `0x20` concentrates on
     `F`/`CAM n` focus paths with large `max_len`, `0x10` on `Cam1 Focus`,
     `0x08` on ambient `Roll control`/`Entity commander`) with unpinned
     semantics. Cubic3D `param` is a small-integer enum {0..7} stored as
     `f32` (mostly constant along a path; no tangent-formula correlation —
     zero/segment/Catmull-Rom/neighbor tangents all match at baseline
     rates for every value; Scale3D `param` is always `0`).
- **anox-gdb (`OBJECTS.dat` `.gdb` RPG database) full-corpus quirks
  (107/107 files, 904 objects, 5,745 fields)**:
  1. **Windows-1252 bytes (11 occurrences)**: `0xF1` (`ñ`, `"El Puño"`) in
     `item.gdb` / `playerparty.gdb` and `0x92` (`’`, right single quotation
     mark — Windows-1252, NOT ISO-8859-1!) in `quest.gdb`.
  2. **7 strings with unescaped inner `"` quotes** (`item.gdb:221` and 6
     entries in `quest.gdb`), plus inline trailing `//` comments with zero
     whitespace after the closing `"` (`quest.gdb:1123`). Zero retail
     `string`/`file` values contain backslashes or `//`, so stripping any
     trailing `//` with no `"` after it and slicing from first `"` to last
     `"` handles all 3,960 string/file fields cleanly.
  3. **Single stray-apostrophe float typo**: `monsters\snow_snake.gdb:7`
     has `wisdom float 10.0'` (accepted as `10.0` by C `atof`).
  4. **4 files use multi-line `/* ... */` block comments** (`battleskills.gdb`,
     `levels.gdb`, `shieldcell.gdb`, `weapon.gdb`), and **4 objects repeat a
     field name** (`LaserArray.attack_type`, `Beat Does Not Work.quest_parent`,
     `Head Detta Goon.level_adjust`, `Rictus.color`); `GdbObject::fields`
     preserves duplicates in source order while `get()` returns the last
     override. All 904 object names are globally unique even
     case-insensitively.
- **Milestone 18 (`anox-mda` `headtri` + `$ANIP`/`$BONE`/`$MRPH` + `.atd` eye compositing) — SOLVED**:
  1. **`headtri` holds 3 `.md2` triangle indices (not vertex indices, and not a separate head mesh)**: verified `< num_tris` on 52/52 retail `.mda` files (e.g. `newface\boots\boots.mda` `[677, 623, 624]` = nose tip + left crown + right crown triangles on `boots.md2`). `stiletto\stiletto.mda` (which had 598 `$BONE` frames against 455-frame `stiletto_dance.md2`) is simply an older copy of `newface\stiletto\stiletto.mda` (`stiletto.md2` has 598 frames).
  2. **100% of production armored blobs decoded (`53/53 $ANIP`, `50/50 $BONE`, `49/49 $MRPH`)**: `field_a` is the exact unpadded payload length. `$ANIP` stores `count` × 20-byte animation sequence entries (`[name;8][variant;4][start;u32][count;u32]`) + one trailing 20-byte MSVC `0xCD` slack record; `$BONE` stores `head_tris[3]`, `"HEAD"`, and `num_frames` × 64-byte row-vector 4×4 matrices (`row 0 = (c1 - c0) * 0.5`, `row 3 = (c0 + c1 + c2) / 3`); `$MRPH` stores `"HEAD"`, `count` (19: `-000`, `mp01`–`mp09`, `ex01`–`ex08`), 12-byte directory entries, and 16-byte `(vertex_index: u32, delta_local: [f32; 3])` deltas transformed by row-vector multiplication (`dx * row0 + dy * row1 + dz * row2`) onto any `.md2` animation frame.
  3. **`.atd` `wait < 0` sub-patch overlay compositing**: `newface\boots\skin\boots1.atd` stores `boots_body.png` with blank black eye sockets on frame 0 (`wait = -1`), then blits open-eye patches `boots_1a.png` at `(76, 191)` (`wait = -1`) and `boots_1b.png` at `(14, 155)` (`wait = 4`). Compositing consecutive `wait < 0` overlay patches in `evaluate_atd_texture` immediately restored Boots's real eyes (visually verified in `screenshots/18-mda-head-morphs.png`).
- **Milestone 17 (`--cine` / `--cine-demo`) Cinemachronox director & lip-sync findings**:
  1. **`The Director` and `Focus` target integers are 0-based actor group indices** (`block.group(target)`): confirmed in `bricksd_intro.s` where `The Director` = `2` selects `path:10:Camera 1` (`groups[2]`) and `Focus control 3` = `3` selects `path:15:Cam 1 Focus` (`groups[3]`), while `Boots Path` (`groups[0]`) focuses on `1` (`path:5:F`, `groups[1]`).
  2. **Cinemachronox `FOV` is horizontal FOV** (e.g. `90.0°` -> `69.72°` zoom), so converting to vertical FOV (`2 * atan(tan(hfov/2) / aspect)`) matches wgpu's vertical-FOV `Mat4::perspective_rh`.
  3. **Dynamic `.mda` cutscene actors need `!PROFILE` skin lookup**: `npc_hma` (`hma.mda!HMAA`), `npc_hmc` (`hma.mda!HMCC`), and `ob_automap` (`automap.mda`) rely on `.mda` `profile -> skin -> pass -> map` textures rather than embedded `.md2` skin strings (caught visually as white silhouettes before adding `.mda` profile resolution).
- **Milestone 16 (`--battle` / `--battle-demo`) tactical combat facing finding**:
  skinned `.ctc` character models (`grumpos\boots.ctc`, `stiletto\stiletto.ctc`,
  `grumpos\grumpos.ctc`) face local `+Y` (unlike Quake II / `.md2` models
  like `models/monsters/drugpusher.md2` which face local `+X`), so aiming a
  `.ctc` combatant toward a world-space yaw `yaw_deg` requires a `-90°` yaw
  offset (`yaw_deg - 90.0`). Visually caught and verified on `bricksd.bsp`
  (`bricksd\bricksd1\bricksd1.bed`).
- **Milestone 15 (`--dialogue-demo`) live NPC interaction & HUD layout findings**:
  1. **BSP NPC identity uses `"targetname"`, not just `classname`**: generic NPC models in `zordos.bsp` (`npc_hmi`, `npc_bmc`, `npc_hmm`, `npc_hki`) carry character names in `"targetname"` (`herman`, `jeje`, `shasta`, `ziricon`) and facing yaw in `"angle"`. Matching `GAMEFLOW.dat :: <map>.ape` speakers against both `targetname` and `classname` suffix and approaching from `angle` frames each NPC face-on with their real lines.
  2. **Shop counter LOS**: testing line-of-sight to `npc_zordo` with the full player collision box (`PLAYER_MINS..PLAYER_MAXS`) got blocked by his waist-high gun-shop counter; tracing a thin eye-level box (`[-2,-2,-2]..[2,2,2]`) sees cleanly over the counter while still rejecting walls/pillars.
  3. **Wayland live window resize vs. fixed-size screenshot**: on a tiling Wayland compositor the live `winit` window may resize from `1280×720`, so `--dialogue-demo` builds the saved screenshot's `UiBatch`es and projection matrix at `WIDTH×HEIGHT` (`1280×720`) rather than reusing the live window's resized `(w, h)`.
- **Milestone 12 door traversal (`--door-demo`) failed `crossed_doorway` on
  both `ballotine.bsp` and `onegatestn.bsp` even at `open_fraction == 1.0`
  — two distinct real physics/geometry causes**:
  1. **Paired `"team"` double doors (`ballotine.bsp` `*53` + `*54`,
     `team="billy"`)**: `find_demo_door` originally aimed at one individual
     door half's AABB center rather than the union AABB of all doors sharing
     that `"team"`, steering the player straight into that half's `lip=8`
     overhang in the doorframe jamb. Fixed by computing the union
     `(closed_mins, closed_maxs)` across all `team` members in
     `find_demo_door`.
  2. **Downward-sliding door `lip=8` sill (`onegatestn.bsp` `*6`,
     `angle=-2`)**: a door sliding down by `extent - 8` leaves an 8-unit
     solid sill protruding above the doorway floor. Without Quake II
     step-up, `slide_move` stopped dead against that 8-unit lip. Fixed by
     adding standard Quake II `PM_StepSlideMove` (`STEP_HEIGHT = 18.0`,
     `MIN_STEP_NORMAL = 0.7`) to `step_physics` in `examples/interactive.rs`,
     which cleanly steps over door sills, curbs, and stairs on both
     `onegatestn.bsp` and `ballotine.bsp` (`crossed_doorway=true` on both).
- **Milestone 27 (`anox-md2` 96-byte extended header, multi-skin surface groups & tagged-surface attachments) — SOLVED**:
  1. **Extended 96-byte header (`ofs_skins == 96` on all 1,953/1,953 retail `.md2` files across v12, v14, and v15)**: `[68..72)` `num_surfaces` (always `== num_skins`, 1,953/1,953), `[72..76)` `ofs_surfaces` (always `== ofs_glcmds + num_glcmds * 4`, 1,953/1,953), `[76..88)` `resolution: [f32; 3]` (finite positive export/quantization scale on 1,953/1,953 files, e.g. `[1.3; 3]` on 1,595 files, `[0.01, 3.0, 3.0]` on flat card `npcs\gor_dancer.md2`), `[88..92)` `num_tags` (`0..=28`), `[92..96)` `ofs_tags`.
  2. **Per-skin `glcmds` strip counts (`skin_strip_counts`, 349 multi-skin models, 2,812 surface groups)**: `num_surfaces` × `u16` LE at `ofs_surfaces`, whose sum equals the exact total number of strips/fans in `glcmds` (0 mismatches, 0 zero-count skins). Partitioning `glcmds` by `skin_strip_counts` via `Md2Model::surface_groups()` gives each skin's triangles with exact winding (`same=100%`) AND full-precision float UVs — which also fixes severe 32×32 `i16` `texcoords` quantization on models with small `skinwidth`/`skinheight` like `newface\stiletto\model\stiletto.md2` (`32×32`, where `skin[0]` = hair and `skin[1]` = face/body). Cross-checking all 138 retail `.mda` files confirmed 259/260 `profile` blocks have `mda_skins.len() == md2.skins.len()` (sole exception: `newface\rictus\rictus.mda` provides 1 shared skin for `kraptonguy.md2`'s two identical `"kraptonguy.bmp"` slots).
  3. **Tagged surfaces & weapon attachment (`tags`, 3,656 tags across 1,923 files; 0 OOB, 0 duplicate names/file)**: `num_tags` × 12-byte `{ name: [u8; 8], tri_index: u32 }` (no NUL when name is 8 bytes, e.g. `"Auto_1_1"`, `"muzzle_1"`). The exact 30 files previously noted as `data.len() == ofs_end + 1` are precisely the 30 `num_tags == 0, ofs_tags == 0` files where the exporter wrote `ofs_end` 1 byte before the end of the `u16` strip-count array (30/30 explained). Confirmed `Weap_A` on `newface\boots\model\boots_com.md2` (combat frames like frame 222 `atak5_b_066`, edges `3.22/5.78/4.25`) is the exact congruent scalene right triangle of `glue_a` on `boots\gun_a.md2` (edges `3.32/5.93/4.37`, identical vertex order `0,1,2`), so `TagFrame::from_triangle` (`x = normalize(p1-p0)`, `z = normalize(x × (p2-p0))`, `y = z × x`) + `TagFrame::attach_transform` locks the pistol cleanly into Boots's right hand (visually verified in `screenshots/27-md2-multiskin-and-tags.png`). Note: on exploration `newface\boots\model\boots.md2` and unarmed frames of `boots_com.md2` (e.g. `a2wait_a_001`), the unused `Weap_A` triangle is collapsed to a point or parked off-body at `(35, -62, -19)`.
- **Milestone 21 `--save-demo` hit a Wayland `wp_linux_drm_syncobj_manager_v1`
  protocol error ("the surface already has a syncobj_surface object
  associated") the first time a map switch was actually exercised live on
  this machine** — every prior `trigger_changelevel` map-switch code path
  (`run_walking`, `run_flythrough`, both since Milestone 11/12) rebuilds a
  whole new `LiveRenderer` for the same `winit` window
  (`renderer = pollster::block_on(LiveRenderer::new(window.clone(), ...))`),
  but `x = pollster::block_on(...)` evaluates the RHS (constructing a brand
  new `wgpu::Instance`/`wgpu::Surface` on the same `wl_surface`) *before*
  dropping the LHS's old value, so for one instant two `LiveRenderer`s (and
  two Vulkan/Wayland surfaces) existed on the same window at once. A Wayland
  compositor with explicit-sync support refuses a second `syncobj_surface`
  role on one `wl_surface` while the first is still registered, so this had
  silently never actually worked on this machine's compositor until
  `--save-demo` became the first live-window script to cross a real map
  switch and hit it (`trigger_changelevel` was "wired up and working" per
  Milestone 11's notes but explicitly never exercised in a live window
  before). A quick plain-`fn main` test confirmed `x = { drop(x); build() };`
  does work for an ordinary owned local variable (moving `x` out, then
  reassigning, is fine when `x` isn't borrowed) - but `renderer` here is a
  variable captured by value inside a `move |event, elwt| ...` `FnMut`
  closure, and closures only expose captured fields through `&mut self`,
  so moving one out directly is `E0507` regardless of reassigning it
  afterward. Fixed by wrapping `renderer` in `Option<LiveRenderer>` in each
  of the three affected functions (`run_walking`, `run_flythrough`,
  `run_save_demo`) and using `drop(renderer.take())` (legal through `&mut`,
  no full-variable move) to force the old surface to drop before
  `LiveRenderer::new` constructs the next one. Confirmed fixed by the
  `--save-demo` live-window run actually completing a real map switch and
  back on this machine (previously it panicked with `ExitFailure(1)` from
  the Wayland protocol error on the very first switch).
- **Milestone 22: no retail data links a specific `monster_*` walking-map
  entity to a specific numbered `BATTLE.dat` `.bed` encounter file** -
  checked thoroughly before assuming otherwise: real `monster_noxgad`/
  `monster_agoon`/etc. BSP entities in e.g. `bricksd.bsp` carry only
  `origin`/`angle`/`classname` (no `target`/`targetname`/`message` field
  pointing at an encounter), and `.bed` files (`BattleEncounter`) have no
  back-reference to a walking map or a specific trigger entity either -
  only the top-level directory name groups a `.bed` under its map (e.g.
  `bricksd\bricksd0\bricksd0.bed` .. `bricksd\bricksd3\bricksd3.bed` for
  `bricksd.bsp`). That specific entity-to-encounter mapping lived in the
  original game's executable, not in any asset format reverse-engineered
  in this repo. `battle_encounters_for_map` + `run_walking`'s proximity
  check therefore assign one of a map's `.bed` files per trigger by
  `trigger_index % available_beds.len()` - a documented reimplementation
  choice, not a reverse-engineered fact. `MONSTER_TRIGGER_RADIUS` (160
  units) and `BATTLE_END_DELAY` (2.5s banner-then-resume) are the same
  kind of choice - no retail data gives either value.
- **`run_battle`'s per-tick simulation+rendering was extracted into shared
  `battle_advance`/`battle_render`/`battle_handle_key` functions for
  Milestone 22** so `run_walking`'s new auto-triggered battle mode reuses
  the exact validated combat logic instead of a second parallel
  implementation. The one wrinkle: `--battle-demo`'s scripted auto-cast
  needs to act on a just-readied hero *between* ATB turn resolution and
  rendering (so the resulting hit lands in the same frame it's cast) -
  this is why the extraction split into two functions (`battle_advance`
  then `battle_render`) rather than one, with the demo's auto-cast call
  sandwiched between them, instead of a single opaque `battle_tick`.
- **Milestone 23: surveyed all 98 retail maps for walkable item pickups
  before assuming they exist** - a BSP-entity classname scan across every
  `MAPS.dat` map for anything starting with `item`/`weapon_`/`ammo` or
  containing `pickup` found almost nothing (one single
  `weapon_vistin_threebeam` entity total, evidently a cutscene prop, not a
  gameplay pickup). This confirms Anachronox's actual design: unlike an
  action game, items/credits are never picked up directly off the floor in
  the explore map - they come from dialogue/quests/shops/combat rewards.
  Ruling this out *before* designing "persistent inventory" redirected the
  milestone toward the real mechanism retail data actually supports:
  `#monster battle_drop` reward tables (money + items, rolled on battle
  victory), not fabricated world pickups.
- **`anox-gdb::parse_battle_drop`'s first implementation mishandled the
  `[...]` bracket group** seen in 2/84 retail `battle_drop` strings (e.g.
  `Snow Snake`'s `[30%HealGrease Plus;70%HealGrease Complete];money=225~250`):
  it assumed the bracket always wraps the *entire* string
  (`trim_start_matches('[').trim_end_matches(']')`), which is true for
  `Grumpy Bunny` but not `Snow Snake`, where the bracket only wraps the
  first two entries and the string continues past the `]` with
  `;money=225~250`. Because `trim_end_matches` only strips from the very
  end, the stray `]` survived embedded inside the next field, producing a
  parsed item named `"HealGrease Complete]"` - caught immediately by a unit
  test asserting the exact expected `DropEntry` list against the real
  `snow_snake.gdb` fixture (not by `examples/validate.rs`'s corpus run
  alone, which only checked for 0 empty parses and would have let a
  malformed-but-nonempty result through silently). Fixed by filtering `[`/
  `]` out of the raw string wherever they occur before splitting on `;`,
  rather than only at the string's start/end. What a bracket group's
  *semantics* actually are (pick-one? independent rolls same as unbracketed
  entries?) is still not determined from this data alone - the documented,
  deliberately conservative choice is to treat bracketed and unbracketed
  entries identically; see `parse_battle_drop`'s doc comment.
- **`anox-viewer`'s first `--loot-demo` screenshot came out solid black
  behind the Fatima menu overlay** - the camera used `pick_waypoints(&scene.bsp,
  1)` looking in a blind fixed `+X` direction (same anti-pattern flagged
  elsewhere in this file: a vantage without any open-space/line-of-sight
  check can easily face a wall, a void, or unlit geometry). Retrying with
  `run_menu_demo`'s two-waypoint "look toward a second real point" technique
  still came out black. Fixed by reusing `bstate.cam_base_eye`/
  `bstate.cam_target` - the exact same validated arena vantage
  `find_battle_camera` already picks for live battle rendering (proven to
  frame the scene well since Milestone 16) - instead of inventing a new one
  for a menu-overlay screenshot that doesn't actually need a fresh camera.
- **Milestone 24: `#mystech`'s `"Function1a"`/`"HexNode*"` fields are
  Anachronox's real in-game "Hex Core" MysTech-crafting mini-game** - all 56
  `#mystech` `OBJECTS.dat` objects were dumped and inspected by hand before
  writing any classification code. 40 of them are genuine attack devices
  forming a clean 8×5 grid: 8 elemental families (Fire/Poison/Insanity/
  Erratic/Slow/Freeze/Bane/PsySlave, named by `"Function1a"`'s leading
  `*Beetle` token - `RedBeetle`, `GreenBeetle`, `YellowBeetle`,
  `PurpleBeetle`, `BlueBeetle`, `CyanBeetle`, `WhiteBeetle`,
  `ObsidianBeetle`) × 5 power tiers, where `"buy_value"` takes exactly one
  of 5 values (`500`/`1000`/`2000`/`4000`/`8000`) that line up with each
  device's own `"desc"` tier word (`"fair"`/`"good"`/`"great"`/
  `"excellent"`/`"most excellent"` - e.g. `Firestorm Harmonic`'s desc ends
  "most excellent" at `buy_value=8000`). The other 16 `#mystech` objects
  (13 `"Elementor Host"`/`"Two-Function Host"`/etc. Hex Core device-slot
  configs with `classname="get_host"`, plus 3 `"*Balance"`/`"*Levels"`
  global tuning config objects referencing map-progression names like
  `"routubes1_second"`/`"onegate"`) are a *different*, deeper crafting
  system (assembling a device by filling hex-shaped slots with colored
  "beetle" items). Its **data** is decoded in `anox-gdb`, and a canonical
  recipe-based crafting slice is now playable in `anox-game` (Milestone 31):
  hosts via
  `GdbObject::mystech_host` (desc `(a-b-c)` tuple = `Function{g}{a,b,c}`
  group sizes for all 13, every slot `"open"`, all buy 500/sell 240);
  device requirements via `hex_nodes()` (128 `HexNode<Color> =
  "<Beetle>, <count>"` fields, all parse; required beetle per node color
  varies by tier, e.g. `HexNodeRed` takes GreenBeetle in tiers 1–4 but
  YellowBeetle in Harmonic tier 5 — decode per-field, never derive);
  balance objects via `weapon_damage_ranges()` (7 chained map ranges),
  `mystech_damage_keys()` (8 keys) and `mystech_energy_levels()`
  (`2, 32, 512, 1296, 1872, 2656, 10000, 100000`). Also note every attack
  device carries `hardcoded int 1` (40/40; hosts/balance objects lack
  the field), and tier 1–2 devices' `Function1a` color tokens include a
  `white` socket with no corresponding `HexNodeWhite` requirement field.
  `mystech_tier`'s `buy_value`-based
  classification alone would misfire on these 16 (`"Elementor Host"`'s
  `buy_value=500` collides with tier-1 attack devices) - always check
  `mystech_element` is also `Some` before trusting a `buy_value` match,
  documented directly on `mystech_tier`.
- **Milestone 31 Hex Core crafting**: the Fatima MysTech tab now loads all
  13 retail `get_host` definitions and 40 one-function attack-device recipes
  directly from `OBJECTS.dat`. A recipe uses one `Function1a` leading beetle
  plus every explicit `HexNode<Color>` beetle/count requirement; crafting is
  gated on the live `ELEMENTOR_ACTIVE` APE gamevar and one owned host with an
  open function slot, consumes ingredients atomically, leaves the reusable
  host in inventory, and adds the named retail `#mystech` device so the
  existing equip/battle path can use it. Press `[ENTER]` on an owned host to
  select it, `[C]` on a recipe to craft, and `[ENTER]` on an owned device to
  equip. The selected host and all beetle/device counts persist through the
  existing save format. APE `getbug <name> <count>` now awards inventory
  beetles and immediately syncs `ApeState`; the retail Hephaestus tutorial
  sets the unlock flag and grants the starter host/Cyan/White beetles.
  `examples/validate_mystech_crafting.rs` checks the full retail data
  (13 hosts, 40 recipes, 128 node requirements, all required beetles resolve
  to `#object type=bug`, and 7 real APE `getbug` call sites). `--hexcore-demo`
  crafts `FreezeCubist` from its real CyanBeetle ×1, GreenBeetle ×7,
  WhiteBeetle ×1 recipe, equips it, and verifies its existing Freeze/tier-3
  battle stats with screenshots 31. This is intentionally a *named-recipe*
  first slice: freeform combinations, simultaneous multi-function host
  loadouts, CobaltCrawler area targeting/Hecatomb, and Lifeflower petal
  leveling are not simulated yet.
- **Milestone 32 free-form Hex Core crafting**: the two middle items of
  that list are now implemented. Retail tier totals surveyed across all
  40 devices are exactly 2/3/9/22/34 beetles (function + nodes) for
  tiers 1-5, giving the custom tier derivation (`custom_tier_for_total`
  bands by midpoints: ≤2, 3-5, 6-15, 16-27, 28+). `CustomDevicePlan`
  edits one beetle per host function group (Function 1 required;
  Function 2/3 optional) plus per-color node beetle+count (0-7);
  `craft_custom_mystech` consumes ingredients atomically on the active
  owned host (host preserved) and records a structured
  `CustomMystech` in `PartyInventory::custom_mystech` (persisted as
  `custom_mystech=` save lines; retail slags stay plain items).
  `CobaltCrawler` (the `get_cobaltbeetle` bug item granted ×7 by
  `getbug` in hephpoor/redlight/tenements/whitendon) now substitutes
  any missing recipe/custom ingredient 1:1 in both craft paths
  (`missing_with_cobalt`/`consume_ingredients_cobalt`) — note this is
  the cobalt *beetle* as wildcard ingredient, not CobaltCrawler-area-
  targeting/Hecatomb device effects, which remain unimplemented, as
  does Lifeflower petal leveling. Multi-function battle profile is a
  documented formula extension: damage = tier base (`buy/10`) + 25%
  of base per extra filled function, energy = `10*tier + 5` per extra
  function (`EquippedMystech::extra_functions`/`bonus_damage`, retail
  slags always 0). Fatima MysTech tab gained a CUSTOM DEVICE plan row
  (F/Q/E/Z/X editing, C craft, ENTER equip) plus appended rows for
  owned customs; verified live via extended `--hexcore-demo` phases
  2-3 (screenshots/32-hexcore-custom-{ready,crafted}.png - the first
  capture caught the plan detail overflowing the pane into the
  footer, fixed by compact filled-fields-only rendering) and
  `tests/hexcore_custom_test.rs` (tier bands, plan helpers, cobalt
  wildcard crafts for both paths, error paths, save round-trip).
  `examples/validate_mystech_crafting.rs` now also gates the
  CobaltCrawler item and the retail tier totals.
- **No retail field gives a mystech device's energy cost or in-battle
  damage number directly** - `EquippedMystech::energy_cost`/`damage` are
  reimplementation formulas (`10 * tier`, `buy_value / 10`) chosen only to
  (a) scale monotonically with the real tier/`buy_value` progression and
  (b) land in roughly the same numeric range as the pre-existing hardcoded
  Blue MysTech values (cost 20, `range_dmg`-based damage) they replace -
  not reverse-engineered facts.
- **The old hardcoded "always cast Blue MysTech" behavior was kept as an
  explicit fallback, not deleted** - `execute_hero_action`'s `[2] MYSTECH`
  branches on `state.equipped_mystech.is_some()`, and standalone
  `--battle`/`--battle-demo`/`--encounter-demo`/`--loot-demo` never set
  that field (no player inventory in those scripted contexts), so they
  keep hitting the exact original code path. Confirmed byte-identical by
  re-running `--battle-demo` after this milestone's changes and diffing
  its printed combat-log line against the pre-change run - unchanged.
- **Milestone 30 `--minigame-demo`'s original 55/90-frame screenshot window
  (1.8s/3s of virtual game time) was too short to ever reach real gameplay**:
  every one of the four real retail arcade files (`pooper`/`bugaboo`/`ox`/
  `zong2`) spends its first couple of seconds on a static intro/title splash
  (`"THE BUGABOOS ARE COMING"`, `"WELCOME TO OX"`) before its own switch
  logic creates `CreateAPE2DControl` buttons or starts moving sprites - at
  the original cutoff, every screenshot silently captured only that splash,
  never actual gameplay or real 2D controls, even though the pipeline was
  working correctly underneath (confirmed by rerunning with an ad hoc 600-
  frame/20s cutoff before settling on a permanent fix). Bumped to 200/220
  frames (~6.7s/7.3s), which is enough for `ox`'s title screen to show its
  own real `START`/`QUIT` `CreateAPE2DControl` buttons and for `bugaboo`/
  `pooper` to reach live moving gameplay (ship+shot+HUD; player+pickup+
  ghost). A good general lesson for scripted verification harnesses in this
  codebase: a screenshot that "doesn't crash and shows *something*" can
  still be capturing the wrong moment - the frame budget itself needs
  checking, not just whether the renderer errored.
- **`zong2`'s stuck "[ESC] To Exit" screen was never an `assign`-verb gap -
  it was a real `anox-ape` `Gosub` interpreter bug, and reaching actual live
  Zong gameplay needed a second, deeper fix plus a window call/return stack
  in `anox-game` - all now SOLVED**. The "leading hypothesis" written here
  right after Milestone 30 (that `zong2`'s visuals were gated behind the
  still-unimplemented `assign` verb) was checked directly and was wrong -
  `assign`/`deassign` never appear anywhere in `zong2.ape` at all (confirmed
  by walking every `Extern` node's command text across all its compiled
  switches); `assign` only showed up in `pooper`'s/`ox`'s `ignored_counts`
  logs, which are unrelated files. Dumping window `500000001`'s real
  `think_switch` (`500000003`) by hand found the actual cause: its very
  first check (`If ZZ_READ_HELP == 0`) runs `Gosub "50000:28"` (a
  help/instructions screen) then sets `ZZ_READ_HELP = 1` and
  `ZZ_Pause = 1` as its own sibling statements, and the switch's draw path
  is gated behind `ZZ_Pause <= 0` - so drawing stops as designed, *pending
  the help screen's own dismissal setting `ZZ_Pause` back to 0* (`switch
  500000029`, the window's `finish_switch`, does exactly that). `50000:28`
  (`500000028`) is a `#window` id, not a `#switch` id. Surveyed the **full
  retail corpus** before fixing anything (not just zong2): `Gosub` targets
  that resolve to a window id with **no** same-id switch occur **170 times
  across 41 real `.ape` files** (zong2 is 2 of them, `whacks.ape` alone has
  33) - confirming this is a broadly-applicable interpreter gap, not a
  zong2-specific one.

  **First fix attempt (incomplete)**: made `SwitchCmdType::Gosub` return
  `ControlFlow::Goto(id)` immediately for a window-only target instead of
  calling `exec_switch_inner` (which silently no-ops on a non-switch id).
  This made the full corpus validator and all existing tests pass, and did
  get the live demo to reach window `500000028` for the first time ever -
  but live-rendering it still showed the *same* static `"[ESC] To
  Exit"`/`"[ESC] To Quit"` text forever, and `ZZ_READ_HELP` never actually
  became `1` no matter how many ticks ran. Root cause, found by hand-tracing
  per-frame gamevar state rather than assumed: `Gosub` must be a genuine
  **non-blocking subroutine call** - the calling switch's remaining sibling
  statements (`Set ZZ_READ_HELP = 1`, `Set ZZ_Pause = 1`) are meant to keep
  running in the *same tick*, not be skipped. `return ControlFlow::Goto(id)`
  aborts the rest of the switch exactly like a real `Goto` would, which is
  wrong for `Gosub` - every tick re-entered the same unconditional branch
  forever, with the two `Set`s never reached.

  **Second fix**: changed the window-only `Gosub` arm to record the pending
  transition directly on `out` (`out.next_window`/`out.goto_target` +
  `out.via_gosub = true`) and evaluate to `ControlFlow::Continue` so the
  node-tree walk advances to the sibling `Set`s, finalizing the transition
  only once the switch naturally finishes (last-write-wins against any
  later real `Goto`, which explicitly resets `via_gosub = false` so a
  genuine abort-style transition can never inherit a stale pending-gosub
  flag). This introduced one more real bug worth recording: the first
  attempt at this literally wrote `return ControlFlow::Continue;` inside
  the match arm - a plain Rust `return` exits the **whole `exec_node`
  function**, not just "evaluate this arm to `Continue`", so it still
  silently skipped the sibling statements exactly like the original bug,
  just via a different mechanism. Fixed by making it a tail expression
  (`ControlFlow::Continue`, no `return`) so the surrounding `exec_node`
  loop's own dispatcher actually advances to `n.next`. A reminder that
  `return` inside a `match` arm that's being used as an expression is a
  real foot-gun in Rust - it does not mean "this is the arm's value."

  **Window call/return stack (`anox-game`)**: even with `Gosub` behaving
  correctly, dismissing the help window still ended the whole session
  instead of resuming the arcade window that called it - `ApeDialogueSession`
  held exactly one `active` window with no memory of "what called this."
  Added `ApeDialogueSession::return_stack: Vec<(source, window_id)>` plus
  `anox_ape::ApeExecResult::via_gosub` / `ActiveWindow::next_window_via_gosub`
  (mirroring the interpreter's own flag) so `anox-game`'s `enter_window_multi`/
  `tick_ape_dialogue_multi`/`advance_ape_dialogue_multi` push a frame
  whenever a transition is gosub-originated, and a new `resume_return_window`
  helper pops it and calls `refresh_window` (not `enter_window` - deliberately
  skips re-running `start_switch`/`set_vars`, so resuming doesn't re-trigger
  one-time setup) whenever a window closes with nowhere else to go.

  **Generic click/confirm-to-continue**: separately, neither
  `run_minigame_demo` nor the interactive `run_walking_minigame` launcher had
  any way to dismiss a plain window with 0 choices and no registered
  `CreateAPE2DControl` (`run_walking_minigame`'s only click handling was
  hit-testing a 2D control, which the help window has none of) - added an
  edge-triggered confirm-key handler (interactive) and an equivalent
  per-tick check (scripted demo) that calls `advance_ape_dialogue_multi`
  whenever the active window is non-empty-choices-free and NOT an arcade
  `is_ape_game_window` (so it never fires on a live 2D-control game screen
  by accident).

  **Verification**: the full `anox-ape` corpus validator (175 files) and the
  deeper `validate_ape_dialogue` Tours-to-Bricksd retail quest flow (a
  completely different, non-arcade dialogue path) both still pass
  byte-identical, confirming none of this broke ordinary NPC dialogue. All
  18 `anox-ape` + 17 `anox-game` tests pass. Live-rendering
  `--minigame-demo zong2` now plays a genuine real round: it passes the
  help screen, returns to window `500000001`, scores points
  (`"ZZBX = 233 for 0"`, `"ZZ Wintimer is set!"` echoes), and ends the round
  on a real win condition at frame 41 - caught via a new `last_live`
  fallback in the scripted demo (screenshotting the most recent live frame
  when the session closes earlier than the usual fixed frame count, since
  some real rounds finish well before that). Final screenshot shows real
  live score tracking, `"Boots: [2]"` vs `"Wibble: [0]"` - a real win, not a
  placeholder.
- **Follow-up: `zong2`'s ball/paddle sprites traced and fixed too - they do
  render, the demo just never caught them on screen**. Added a per-frame
  debug trace of `runtime.drawn_pics.len()` plus `@ZZwintimer`/`@PScore`/
  `@CScore` and found: `DrawPic` for the ball (`@ZZ_PIC_GREEN$`/
  `@ZZ_PIC_BLUE$`) and background (`@ZZ_PIC_BLACK$`/`@ZZ_PIC_BACKGRND$`) genuinely
  fires for exactly frames 2-11 of the scripted run (`drawn_pics=32` each of
  those ticks) - then `@PScore` reaches `2`, `@ZZwintimer` gets set, and
  drawing stops entirely (gated behind `If (@ZZwintimer > 0)`'s `[false]`
  branch in `think_switch 500000003`, confirmed by a full-corpus `DrawPic`
  call-site scan across every switch in the file) until the round closes at
  frame 41. The `last_live` fallback added for the window call/return stack
  work (above) captures the *last* live frame before close - which, for
  this specific round, is well inside the post-score "nothing draws"
  window, explaining why the earlier screenshot showed real score text but
  no ball/paddles. The scripted demo's screenshot trigger was keyed on a
  window's own `images` field (always-present static fragments - fires too
  early on `bugaboo`/`pooper`'s static intro splash, which also has
  non-empty `images`) or a fixed 200-frame count (lands after `zong2`'s
  10-frame drawing window has already closed) - neither signal fits
  `zong2`. Fixed by keying the early-trigger on the *dynamic* per-tick
  `runtime.drawn_pics`/`ape2d_controls` fields instead of `images` - these
  only populate during actual gameplay rendering (`ox`'s `CreateAPE2DControl`
  buttons, `zong2`'s `DrawPic`ed ball/paddles), never on a static intro
  screen, so `bugaboo`/`pooper` are unaffected (confirmed via re-screenshotting
  all four games side by side, zero regressions) while `zong2` now captures
  its real Pong-style court: both paddles, the ball in play, and the live
  `0-0` score (`screenshots/30-minigame-zong2.png`, replacing the earlier
  score-only shot).
- **Train player-carrying implemented**: `func_train`s (Milestone 29)
  always collided at their live animated offset, but a player standing on
  a moving platform just stayed put and fell off - the same documented
  limitation as sliding doors, now fixed for trains. `anox-game` gained
  `standing_on_train(bsp, train, eye)` - a short downward probe scoped to
  one specific train's `head_node` at its *current* `collision_offset`
  (mirrors `trace_combined`'s per-solid loop, which doesn't report *which*
  solid was hit, so a dedicated single-solid probe was needed). The real
  walking loop now checks which train (if any) the player is standing on
  *before* `update_trains` moves it, then adds that train's exact
  per-tick `current_offset` delta straight onto `eye` once it has moved -
  the same `new_offset - old_offset` pattern a Quake-style `func_plat`
  rider would get. Verified two ways: a new `anox-game` unit test
  (`standing_on_train_carries_the_player_with_its_live_offset`, using the
  real `zordos.bsp` fixture) confirms the probe correctly distinguishes a
  real floor point from one 1000 units above the map's own world bounds,
  and that a simulated rider ends up carried the train's exact travel
  delta; `--train-demo` was extended to track a simulated rider standing
  on `bricksb.bsp`'s real `dockelevator` platform through its full
  `PathTarget corner4` ride and assert it arrives carried the exact
  `+1792` delta (`train-demo: rider carried Vec3(0.0, 0.0, 1792.0)`,
  confirmed against the live retail geometry, not just a synthetic test).
  Doors still don't carry a standing player (a sliding `func_door` could in
  principle push/carry someone the same way) - this fix is scoped to
  `func_train` only, since that's the only mover with a standing player
  riding it in real retail usage (`dockelevator` and similar).

## Environment quirks

- **No `python3`, `xxd`, or `strings` on this machine's default `PATH`**
  (NixOS, sparse base PATH). Available: `od`, `perl`, `grep -a`, `cmp`,
  `awk`, `nix-shell`. The `perl -ne 'print "$1\n" while
  /([\x20-\x7e]{4,})/g' file` one-liner stood in for `strings`
  throughout this project's reverse-engineering work. `nix-shell -p
  <pkg> --run '...'` is available for anything genuinely missing, but
  it's slower - prefer the above first for quick byte-level checks.
- **Rust (cargo/rustc) also isn't on default `PATH`** - use `nix develop`
  or `nix-shell -p cargo rustc --run '...'`. See `AGENTS.md` for
  the exact commands.
- **`nix develop` requires tracked flake files**:
  flakes require `git+file://`-style tracked sources (untracked files aren't
  seen by Nix). `flake.nix` is now tracked in git, so `nix develop` works out
  of the box; if working in a tree without a tracked `flake.nix`, fall back to
  plain `nix-shell -p cargo rustc vulkan-loader --run '...'` and manually
  export `LD_LIBRARY_PATH`/`VK_ICD_FILENAMES` (see `AGENTS.md`'s build section
  and the comment above `flake.nix`'s `shellHook` for the exact values).
- **NVIDIA 535.288.01 + `wgpu 0.19` headless Vulkan driver bugs**:
  on this machine's GeForce 930MX (`nvidia_icd.json`, Maxwell):
  1. `render_headless_textured_async` silently rasterized 0 fragments
     when allocating only 3 GPU buffers (vertex, index, uniform) alongside
     the lightmap atlas; adding a 4th dummy uniform buffer avoids that
     3-buffer bug deterministically.
  2. When rendering populated scenes with many models (e.g. 71 entities in
     `zordos.bsp`), `nvidia_icd.json` non-deterministically drops or zeroes
     random GPU buffers/textures between runs (sometimes dropping the map
     mesh, sometimes turning random armor props pure black). Both Mesa
     Intel ANV (`VK_ICD_FILENAMES=/run/opengl-driver/share/vulkan/icd.d/intel_icd.x86_64.json`)
      and Mesa Lavapipe (`lvp_icd.x86_64.json`) render the exact same scene
      identically and 100% deterministically. Use `intel_icd.x86_64.json`
      (or `lvp_icd.x86_64.json`) when rendering multi-entity screenshots on
      this host.
  - **`nix develop`'s shellHook overwrites an inherited `VK_ICD_FILENAMES`**:
    exporting `VK_ICD_FILENAMES=...intel_icd...` *before* `nix develop`
    has no effect (the devShell hook re-exports the NVIDIA ICD), which
    silently reproduces the NVIDIA texture-drop flake above even though
    the command looks correct - bit twice during Milestone 28 cine
    verification (`--cine-demo` actors rendered as black silhouettes on
    both "attempts"). Export *inside* the shell instead:
    `nix develop --command bash -c 'export VK_ICD_FILENAMES=/run/opengl-driver/share/vulkan/icd.d/intel_icd.x86_64.json; cargo run ...'`.
- **Hit an account-level session usage limit mid-subagent-run once**
  (the first "models in scene" attempt) - the background worker was cut off
  mid-debugging with a real, not-yet-understood discrepancy between a
  passing test and a visually-blank deliverable screenshot. Lesson: a
  subagent's "all tests pass" self-report is not sufficient proof a
  rendering change actually works - the screenshot has to actually be
  looked at (see "Workflow conventions" below). If a background worker never
  reports back, check for a stuck/cut-off state like this one before
  assuming it's still running. Happened a second time on the interactive-
  viewer task - same pattern, same fix (pick up the interrupted work
  directly rather than re-spawning a fresh background task with no
  memory of the in-progress state).
- **A real live `winit` window needs more than `vulkan-loader` in
  `LD_LIBRARY_PATH`**: a plain `nix-shell -p cargo rustc vulkan-loader`
  (the pattern used for every headless `render_headless*`/offscreen
  example) fails live window creation outright: `winit` dynamically loads
  `libwayland-client.so` + `libxkbcommon.so` on Wayland, and `libX11.so`,
  `libxcb.so`, `libXcursor.so`, `libXi.so`, `libXrandr.so`, and
  `libxkbcommon.so` on X11. `flake.nix`'s `devShell` now wires all of these
  (`vulkan-loader`, `wayland`, `libxkbcommon`, `libx11`, `libxcb`,
  `libxcursor`, `libxi`, `libxrandr`) into `LD_LIBRARY_PATH` via
  `pkgs.lib.makeLibraryPath`, so `nix develop` covers both Wayland and X11
  out of the box. If falling back to a manual `nix-shell -p`, include the
  matching windowing libs in both `-p` and `LD_LIBRARY_PATH`.
- **`get_physical_device_surface_support: Initialization of an object has
  failed`** (a `wgpu_hal::vulkan::adapter` error-level log line) appears
  once at live-window startup on this machine's NVIDIA driver/ICD but
  does not appear to be fatal - live rendering and presentation still
  worked in practice once a timing bug (see "Known bugs fixed") stopped
  masking the symptom. Plausibly related to the already-documented
  NVIDIA `nvidia_icd.json` non-determinism below; not chased further
  since output was ultimately correct.
- **`anox-render`'s `skybox_paints_background_behind_map_geometry` test is
  flaky in the full `cargo test --workspace` batch run, but passes
  reliably in isolation** (`cargo test -p anox-render --test render_test
  skybox_paints_background_behind_map_geometry`) - confirmed independently
  on two separate occasions by two different sessions, neither of which
  had touched anything related to skyboxes. Not yet root-caused, but
  likely the same class of issue as the NVIDIA ICD non-determinism
  documented above (multiple tests in one binary contending for GPU
  resources) rather than a real bug - re-run the specific test in
  isolation before trusting a failure here.

## Open / unverified

- **`anox-ape` (`.ape` dialogue/script format) former unknowns —
  resolved by the compiled-format parser**: the three items once listed
  here all dissolved once `dparse.exe`'s compiled layout was decoded
  (re-confirmed corpus-wide: 175/175 files parse byte-0-to-exact-EOF
  with zero skipped bytes; the parser has no skip/seek and rejects
  unknown fragment tags): (1) header values are dparse constants —
  `magic=317` (dparse v3.17), dialogue header `-1`, switch header `-2`
  (section sentinels), all enforced on parse and gated in
  `examples/validate.rs`; (2) the "~48-byte binary sub-records between
  tag strings with embedded `f32`-looking values" are the `'M'` cam and
  `'Y'` talk fragments between a window's title/body strings — `'M'`
  encodes to a modal/minimum **46 bytes** (5,348/6,766 records; 4 short
  strings + 12 `u16` params) and `'Y'` to 46–62 bytes (modal 52);
  (3) player choices need no count field: each `'C'` fragment carries
  its own `flow_id`, and `ApeFile::dialogue_lines` projects
  strictly-parsed compiled windows (1,355 choices / 363 lines
  corpus-wide) instead of the old string-triple heuristic. Also:
  `BATTLE.dat`'s 38 `.ape` files share the identical format
  (`anox-ape`'s `validate` passes 38/38). Checked against the
  still-open `.mda` head-attachment mystery (see below) on the chance
  dialogue data referenced a separate head model somewhere: it doesn't -
  `.ape`'s `picture` field is a flat 2D UI portrait texture (`.pcx`), not
  a 3D head mesh reference, so this didn't advance that question.
- **anox-ctc (`SMDL`/`.ctc`) remaining minor unknowns**: all rendering-critical
  sections (`vertex_block_a/b`, `section_c` 4-byte-padded triangles,
  `tri_block` UVs, `block_164` skeleton hierarchy + `inv_bind_matrix`,
  `stgw_chunk` weights indexing `block_164`, `block_g` animation names,
  `section_h_i` LightWave HPB keyframe tracks, `names_and_data` facial
  morph targets, `per_skin_extra` skin triangle counts + groups, and
  `frame_tail` per-corner vertex colors) are now decoded and validated
  140/140, and - as of the animation-playback work - `block_g.flags` is
  now also resolved (see "Known bugs fixed": it's a 1-based start keyframe
  index). The rest-pose floats in `block_164[16..100]` are now also
  resolved (full layout in `anox-ctc`'s module docs, "`block_164` record
  fields", re-checked by `examples/validate.rs`): bytes `8..12` duplicate
  `child_count` (always equal, 2,622/2,622; stored counts match derived
  children except `rho\rho.ctc` bones 4/8); bytes `12..24` are
  `rest_offset` — the bone's origin in parent-local space (2,470/2,470
  edges; roots: `(-x, +y, -z)` of bind world position, 152/152), which
  explains the earlier byte-20 "rest length" lead (it is `rest_offset[2]`,
  equal to the Euclidean distance only for z-aligned chain offsets);
  bytes `24..32` are rest pitch/bank (degrees) of the relative bind
  rotation — heading is not stored, and forward reconstruction from the
  matrices matches for 2,468/2,470 edges (the 2 misses store pitch exactly
  `90.0°`, the gimbal singularity); bytes `32..36` are an authored
  LightWave bone-length property (equals the first child's
  `rest_offset[2]` for 1,271/1,691 bones with children, but leaf bones
  carry nonzero tip lengths — not derivable from joints); bytes `36..100`
  are the forward `bind_matrix` = `inverse(inv_bind_matrix)` (2,063
  bones / 125 files, max diff `3.1e-5`), stored all-zero in 16 whole
  files (incl. `rho`, `paco`, `stiletto`). The always-zero offsets
  48/64/80 were that matrix's homogeneous column. The secondary
  vertex-pair `bones` records (`raw[15] * 28`, 12,517 records in 52
  files) are now also resolved: `vertex_a`/`vertex_b` are mesh-local
  vertex indices (19 out-of-bounds records, all `fatima_holo`'s LOD
  carryover); `uv_b` (bytes 20..28) is `vertex_b`'s UV — deterministic
  per `vertex_b`, matching some `tri_block` corner occurrence for
  12,137/12,517 records (all exceptions: `fatima_holo` 302 + 13 in each
  of six `grumpos` variants); `reserved` (bytes 8..16) is exporter
  stack residue (mostly zero, `0xCDCDCDCD` in 628 records); and the
  byte-16 float is an opaque exporter-internal accumulation/sort key
  (always finite, median ≈500 in character files, heavy-tailed spikes
  to 39M in `mys_tornado_3` — every geometric/UV/weight/cumulative
  formula tested corpus-wide failed, so it is preserved verbatim and
  documented as uninterpretable in `anox-ctc`'s module docs). Their
  runtime role remains inferred from structure only. The
  `.mda` `$BONE`/`$ANIP`/`$MRPH` cross-reference
  remains separate (targets `.md2` head-attachment rigs, not `.ctc`) - see
  the `.mda` head-attachment entry below for what was found there.
- **`boots.mda`'s one `$TEST` blob doesn't decode**: the general armor
  encoding (digit-first base64-style alphabet) was fully cracked and
  validated on 152/153 real blobs across 54 files - this one specific
  instance has a byte outside the 64-symbol alphabet at a fixed offset.
  All 64 possible substitutions were brute-forced with no decisive
  signal; no independent cross-check exists for this one file (unlike
  the `newface/boots/boots.mda` `$BONE` blob, which was confirmed
  correct by reproducing that file's own plaintext `headtri` values).
  Likely genuine leftover dev/test garbage given the literal name, but
  unconfirmed.
- **Backface culling is still intentionally off for opaque passes in the
  `render_headless*` offscreen paths** (`anox-viewer`'s original
  establishing-shot cameras, which sit outside BSP levels looking in -
  Quake-style BSP winding is CW for interior viewpoints, so opaque culling
  there would risk an empty frame on exterior shots). The live interior
  camera (`LiveRenderer`/`examples/interactive.rs`, Milestones 10-11)
  *does* enable backface culling for its opaque pass with no winding/hole
  issues found, since it's always inside the level looking out. The
  translucent glass pass enables `FrontFace::Cw` + `Face::Back` culling
  everywhere (headless and live) to avoid double-blending both sides of
  display glass.
- **`func_door_rotating` exact collision — wired**:
  `BspFile::trace_box_oriented` (corner-offset boxes; the
  axis-aligned `trace_box` delegates to it and is bit-identical —
  4,900/4,900 randomized world traces match exactly in `anox-bsp`'s
  validator) plus `DoorState::local_trace` in `anox-render` (rotates
  segment + box corners into door-local space at the live angle;
  door-local identity at 0° matches plain traces on all 147 retail
  rotating doors × 3 axes, 441/441). `anox-game`'s `trace_combined`
  now uses it: rotating doors trace exactly in their live rotated
  frame at every angle via `local_trace` + `trace_box_oriented`
  (hit normals rotated back with `DoorLocalTrace::to_world_dir`),
  replacing the Milestone 12 `< 0.45` passability hack; sliding doors
  unchanged. Verified live by `--door-demo` on `ballotine.bsp`
  (paired sliding doors still block closed at fraction 0.562 and
  cross cleanly once open). Corpus notes from the survey: 14/147 rotating doors do
  not block a closed center trace along their thinnest axis — 8 have
  brush `contents` without the solid bit (small rotating props,
  pass-through at every angle, consistent with trace semantics
  everywhere) and 6 are frame/chunky doors whose AABB center lies
  outside the panel (they block along their panel axes instead);
  fully-open ≥90° doors pass the center trace for 76/94 (the rest
  legitimately still cross it at full swing).
- Sliding doors (`func_door`) collide at their exact live translated
  submodel offset (`DoorState::current_collision_offset`); both door
  kinds animate smoothly via per-door `Mat4` transforms in
  `LiveRenderer::render_with_doors` and
  `render_headless_models_with_sky_and_doors`.
- **`trigger_changelevel` exact containment — wired**: `BspFile::point_in_model(model_index, point)` provides
  exact point-in-brush testing against a trigger submodel's own
  `head_node` tree (with `leaf_at_in` as the generalized walk;
  `leaf_at` delegates to it with the worldspawn head). Corpus facts
  behind it, all 104 triggers in 58 maps: none carries an `"origin"`
  entity key, every trigger model's `Model::origin` is `0`, and the
  AABB center is exact-inside for 104/104 — including 6 single-leaf
  triggers (`head_node < 0`, one 6-sided brush with
  `contents = 0x08010000`, solid bit clear) where leaf classification
  alone cannot discriminate and the brush side-plane test decides.
  Interior-grid AABB-vs-exact disagreement is 300/13,000 (2.3%, angled
  brushes); points just outside the AABB are never exact-inside.
  `anox-game`'s `ChangeLevel` now carries `model_idx` and both
  crossing checks (walking + flythrough) use `point_in_model`
  instead of the old world-space AABB test (`mins`/`maxs` retained
  for diagnostics).
- **`trigger_changelevel`'s real fields, confirmed by hand against
  several real maps' `ENTITIES` text** (not assumed from vanilla Quake
  II): `"map"` (destination `MAPS.dat` base name, no extension) and
  `"target"` (a string matched against a `"targetname"` on an
  `info_player_start` in the *destination* map - e.g. `bricksd.bsp`'s
  trigger to `zordos.bsp` has `target="frombricksd"`, and `zordos.bsp`
  has an `info_player_start` with `targetname="frombricksd"` at a
  specific `origin`/`angle`). Wired up and working in
  `examples/interactive.rs` (`find_spawn_point`,
  `ChangeLevel`/`changelevel_volumes`), confirmed by resolving this exact
  real pair by hand before implementing, though not exercised end-to-end
  in the Milestone 11 screenshots (the scripted verification path's
  waypoints didn't happen to cross `zordos.bsp`'s own trigger volume).
- **Auto-triggered intro cutscenes (Milestone 25) replay on every map
  entry, not just the first**: `run_walking` has no persistent "already
  seen this cutscene" flag (matching Milestone 22's `monster_defeated`,
  which is likewise cleared on every `trigger_changelevel` crossing
  rather than tracked across the whole game) - a reimplementation choice
  for simplicity, not reverse-engineered retail behavior, since there's
  no save-state concept for "story cutscenes already watched" anywhere
  else in this codebase either. (Resolved by seen-once gating — see
  "Intro cutscene seen-once gating" entry below.)
- **PAL and Democratus have no dedicated battle `.ctc` model** (Milestone
  26): searched all 140 real `.ctc` files in `MODELS.dat` - Boots,
  Stiletto, Grumpos, Rho, and Paco each have one (`grumpos\boots.ctc`,
  `stiletto\stiletto.ctc`, `grumpos\grumpos.ctc`, `rho\rho.ctc`,
  `paco\paco.ctc`), confirmed absent for the other two. `PARTY_ROSTER`
  falls back to their `entity.dat`-resolved `.md2` (via
  `append_entity_combatant`, the same path `#monster` enemies already
  use) when either is fielded in battle, rendering as a static pose
  rather than a fabricated skeletal one.
- **APE parser/interpreter progress**:
  controlled compilation with retail `dparse.exe` confirmed that choice
  strings carry a bank-entry flow ID after the `0xFFFF` format-parameter
  terminator. `anox-ape` now strictly parses the complete compiled window
  section, `-2` switch section, all 22 switch opcodes, logic-expression
  trees, and formatted parameters. Its `ApeState` / `ApeFile` interpreter
  evaluates conditions and `While` loops, applies numeric/string gamevar
  operations and quest commands, routes choice/goto/gosub/switch flows,
  runs window entry/think/finish hooks, and returns engine-facing effects
  without executing engine actions itself. `SetString` retail syntax is
  `name$="value"` (not whitespace-delimited); variable lookup normalizes
  the optional `@` and trailing `$` markers.

  Validation now parses and executes all **9,131** retail switch trees,
  enters all **9,440** `GAMEFLOW.dat` windows, and follows all **1,177**
  available dialogue choices across `GAMEFLOW.dat` + `BATTLE.dat`. The
  175 files parse with zero problems; all **882** static quest-command
  occurrences are indexed under their owning switch, 817 names match a
  shipped `quest.gdb` object and 65 are cut-content quest references.
  A real path was verified in `bricksd.ape`: window `93235`'s `goto` enters
  switch `93240`, which sets `INV_SOCK`, `know_cuisine`, and
  `BREBS_EXPLAIN_SOCK`, completes `Know About Sock`, and adds
  `Have Sock For Eddie`.

  **Game integration:** `anox-game` now loads the map's compiled `.ape`,
  uses a BSP entity's `sequence` bank/entry as the APE flow entry when it
  resolves to a window/switch, and falls back to speaker-matched windows only
  for entities without such a link. NPC dialogue shows conditional choices and
  routes continue/choice input through `advance_window` / `select_choice`; it
  runs `think_switch`, refreshes conditional text, and synchronizes quest state
  into Fatima. Literal APE inventory/money commands are synchronized with the
  party inventory too. APE numeric/string gamevars plus active/completed quests
  and item/money state persist through save/load.

  `crates/anox-game/examples/validate_ape_dialogue.rs` drives a retail flow:
  it executes Tours switch `182001` with the handoff preconditions, carries
  `MET_CHARLIE` across maps, resolves `bricksd.bsp` `npc_limp`'s sequence
  `9:3201` to switch `93201`, follows its conditioned route to window `93235`,
  advances into switch `93240`, and verifies `Know About Sock` completion,
  `Have Sock For Eddie` activation, Stinky Sock inventory, `INV_SOCK`, and a
  save/load round trip. A retail Zordo window/choice-flow unit test and a live
  `--dialogue-demo` screenshot verify the dialogue HUD.

  **Engine-effect execution (Milestone 28):** the walking runtime no longer
  discards dialogue-step effects. `classify_ape_effects` (quoted-arg
  tokenizing, `;`-segmented console commands) + `process_ape_effects` in
  `anox-game` execute: retail shops (`shop_create`/`shop_set_active`/
  `shop_add_object <name> <qty>`/`shop_picture`/`shop_slogan`/`shop_start
  <flow|sell>` - surveyed across all 175 retail `.ape` files; buy/sell at
  real `OBJECTS.dat` `buy_value`/`sell_value`, half-buy fallback when a
  retail object omits `sell_value` (documented choice); `shop_start`'s flow
  e.g. Zordo's `6:0110` is a switch routing to post-shop dialogue windows,
  resumed on shop close); Console `map <name> [spawn]` via the shared
  `walking_load_map` (same path as `trigger_changelevel`); `battlestart <n>`
  (numbering verified NOT a clean bed index - 0-based on some maps,
  `basement` reaches 15 against 10 beds, `kraptonmaze` 36 against 12 - so
  filename-suffix match first, then modulo, a documented reimplementation
  choice like Milestone 22's); Extern `playscene`/`chainscripts` queued as
  Cinemachronox cutscenes after dialogue closes; `playambient`/
  `loopambient`/`stopambient` as background ambient scripts (actors posed
  via the extracted `cine_sample_actors` under the player's camera;
  looping wraps at script duration, one-shot stops zero-scaled);
  `playsound`/`loopsound`/`stopsound`/`playlevelmusic`/`pauselevelmusic`/
  `resumelevelmusic` (new named looping voices + music pause in
  `anox-sound`'s mixer); party verbs `add_npc_to_party`/
  `remove_npc_from_party`/`set_party_leader` (fixed 3-slot party backfills
  on remove - documented) and `equip_item` for owned MysTech;
  `Target` door firing (`DoorState.targetname` + `fire_door_target` toggle
  latch in `anox-render`, OR-ed with proximity in `update_doors`); anchored
  `np`/`npsimple` particle emitters at BSP entity origins until `npkill`.
  Map-entry switches keep their existing quest-only semantics (full
  effect execution is dialogue/tick-originated only), avoiding battles/
  shops firing from the wholesale entry scan.

  **Milestone 29 (deferred effects executed):** a full-corpus survey
  (175 `.ape` files) pinned the real shapes: `PathTarget` (144 nodes, 102
  distinct names) is NOT NPC pathing - it names the `path_corner` the next
  fired `func_train` travels to, always paired with a following `Target`
  firing a `trigger_elevator` (e.g. `bricksb.ape`: `PathTarget corner4` +
  `Target docktrigger` -> `dockelevator` train). Train stop deltas are
  `corner.origin - (model.mins + base_offset)` (confirmed: `dockelevator`
  model mins == `corner1` origin exactly). `SetFocus` opcode has **0**
  retail call sites; the real dialogue-camera verbs are the
  `cam_from`/`cam_to`/`cam_zip`/`cam_restore`/`cam_set`/`cam_lift`
  externs (235 executions) plus each window's `'M'` cam fragment
  (`[side, from, to, ...]`, from/to being world points, entity names, or
  flow ids). `LoadApe` (29 sites, 11 basenames: sendernet, bugaboo,
  countdownClock, ox, pooper, levpanel, biggun, zong2, ac, rndgame)
  is always followed by a `Goto` into the loaded file (e.g. global98:
  `loadape pooper` + `goto 50000:1` = window 500000001), which motivated
  `ApeExecResult::goto_target` + multi-file session routing keyed by
  owning window id (arcade files reuse 500000001, so most-recently-loaded
  wins). Map-entry switches are named by the **worldspawn `"sequence"`**
  key (e.g. `40:0001`), now executed at map load through a whitelist
  (trains/`LoadApe`/ambient/music/cam only). Multi-party verbs follow
  `pcreate.ape`/`global09.ape` switch 259965 (`create_party 1 pal`,
  `create_party 2 stiletto @Party2_Char1$ @Party2_Char2$`,
  `set_party_members 0 boots ...`, `move_party_to_point`,
  `operate_on_party 0`).

  **Remaining limitations:** entities with no resolvable BSP `sequence` still
  use speaker-name fallback because no exact entity-to-window mapping is
  present in their fields. Gamevar-indirect inventory commands don't work
  (literal `addnew_to_inventory`/`remove_from_inventory`/`add_money`/
  `remove_money` do - survey confirmed 0 of 207 executed
  `addnew_to_inventory` commands use `@var` indirection, so this is
   theoretical only). Legacy Miles/DirectMusic `playmusicseg`/
   `loadmusicseg`/`stopmusicseg`/`setmusicdir` calls now resolve natively
   first: `anox_sound::dmusic` parses real `.sgt`/`.sty`/`.dls` files
   (Microsoft `dmusicf.h` layouts, cross-checked against Wine's
   `dmime`/`dmusic` loaders) and `dmusic_render` expands sequence tracks
   and style patterns (groove/embellishment selection, chord/scale music-
   value transposition, tempo map at 768 PPQ with Wine's 120 BPM default)
   into an `AudioClip` with the segment's loop region, synthesized from
   DLS regions (pitch, wsmp loops, constant-connection ADSR) with a GM
   oscillator fallback. `anox-game`'s `resolve_music_segment` tries that
   native render first (pooling sibling `.sty`/`.dls` from the segment
   dir and `setmusicdir` tree) and falls back to the MP3 bridge below.
   Full retail inspection found exactly **10 `.sgt` mentions** across the
   175 APE files (byte-surveyed): 4 `playmusicseg` sites (always repeat
   arg `999`), 2 `loadmusicseg`, 2 `stopmusicseg` (which take a segment
   argument retail-side), 2 `setmusicdir` (`music/SenderStation` in
   `scommons.ape`, `"Music/Bricks"` in `routubes10.ape`). Six distinct
   segment names occur (the 4 played/loaded plus `SEG Bricks Scary 3.0`
   and `SEG SS NormalUG 1.0`, which are only ever stopped), but no `.sgt`,
   `.sty`, `.dls`, `.mid`, `.xmi`, or `.mss` payloads exist in any `.dat`
   archive or loose `anoxdata/` file, so the native path is validated
   against synthetic spec-built fixtures (`anox-sound` `dmusic_test.rs`,
   `anox-game` `dmusic_game_test.rs`), not retail files — there is no
   milestone screenshot for the same reason. The MP3 bridge maps segment
   stems/directories to GOG pre-rendered tracks (`Bricks Jazzy 1.0` ->
   `BricksJazzyFinal`, `Bricks Combat 2.0` -> `bricks_combat_2_0`,
   `SS Normal 2.0` -> `SSNormal3NOVoices`, `SS NormalUG 2.0` ->
   `SSUnderGroundNormal`); these filename matches are compatibility
   choices, not verified audio-equivalent replacements. Not rendered by
   the native path (parsed and retained in the model): segment-trigger
   motif expansion, style markers/resolutions/anticipations, SysEx,
   lyrics/scripts/wave tracks, chordmap-file transposition (chord tracks
   inside the segment are used), velocity/key-scaled and LFO/filter DLS
   articulations, and reference file-name matching for DLS pools (bank/
   patch pool search is used). The APE corpus uses `999` as
   the second `playmusicseg` argument at every observed call site; both
   playback paths interpret it as a finite total-play count (loop-region
   passes natively), a reimplementation choice because the parameter's
   retail semantics are undocumented here. Console cvar/bind execution is now implemented
   (851 Console strings surveyed: `bind` 85, `gl_fog` 71,
   `forcecursormode` 40, `pushbind`/`popbind` 35, `gamevar` 30,
   `invoke` 14, `fov` 9, plus ~30 stored cvars): binds/unbinds maintain
   a key-bind table with a push/pop snapshot stack, aliases expand
   (`+name` on press / `-name` on release), and the walking loop
   dispatches bound commands on key/mouse press-release through the
   normal effect pipeline; `gamevar` sets `ApeState` directly;
   `invoke <flow>` executes the switch in its owning file against the
   live dialogue session (dropped with a log when no session/switch
   resolves); `loadgame`/`savegame <slot>` queue slot saves
   (`savegame-<slot>.txt` — retail slot naming is not in the shipped
   assets, `SAVE/` holds only the `GLOBAL` directory) drained via the
   F5/F7 machinery; `quit`/`ui_closeallwindows` queue quit/close;
   `ui_playscene`/`ui_chainscripts`/`a3_playambient` alias the existing
   verbs. Surveyed cvars store into `console_vars`, with walking-loop
   receivers for `fov` (projection), `cl_forwardspeed` (wish speed),
   `sensitivity`/`m_yaw`/`m_pitch` (mouse look), and `noclip` (free-fly
  branch), plus `gl_fog` since Milestone 33, `bbox` (player box
  threaded through the physics chain — see "`bbox` player-box
  receiver" entry below), battle verbs `battlewin`/`resetbattle` and
  render toggles `r_drawentities`/`gl_cleartoblack` (see "Battle-verb
  + render-toggle receivers" entry below), and the Mario orbit
  follow-cam (see "Mario orbit follow-cam" entry below).
  Stored-but-not-applied:
  `r_mapsizewarning` (no warning is emitted). Bind dispatch and the
   invoke/save-load drains live in `run_walking` only (not the
   flythrough/minigame loops). Mini-game 2D control rendering and
   per-member weapon `equip_item` were resolved in Milestone 30 (see that entry
  below); train player-carrying was resolved in a later follow-up (see
  "Known bugs fixed" below). The Tours validation seeds the
  `briefcase_follow_mode`/`handoff` game-engine preconditions for switch
  `182001`; implementing every non-APE engine event that sets such
  inputs is still separate work.
  No-dialogue map-transition handling evaluates switch trees against the
  live `ApeState` and only applies quest changes from a switch branch that
  emits an actual `Console("map ...")` effect. The map-entry switch is still
  identified by scanning that map's no-dialogue `.ape` switches because the
  retail data does not encode a separate entrypoint. Continue to avoid quest
  changes from arbitrary map/file order or battle outcomes.
  "`bbox` player-box receiver": all 7 retail sites surveyed via the
  `anox-ape` switch trees (ballotine `-10 -10 0 10 10 24` x5,
  museumnight `-12 -12 0 12 12 24`, `-16 -16 0 16 16 64`;
  `gamex86.dll` registers a `bbox` console command among its cvars).
  Values are feet-relative (`minz` always 0, `maxz` = character
  height), while `PlayerBox` is eye-relative (eye = feet + 40), so
  `console_player_box` translates z by `PLAYER_EYE_HEIGHT` - literal
  eye-relative application would drop the camera to floor level in
  ballotine. All retail values translate to `mins_z` -40, so the
  feet plane is invariant when a map-entry switch shrinks the box
  mid-walk. `PlayerBox` is threaded through `trace_combined` ->
  `ground_probe`/`slide_move`/`step_physics`, `standing_on_train`,
  door `player_near`/`update_doors` proximity, and the walking-loop
  drops/`walking_load_map`; `bbox` joins the map-entry whitelist.
  Demo/flythrough loops keep `PlayerBox::DEFAULT` (like the other
  receivers, walking-loop only). Verified by
  `console_bbox_parses_retail_values_feet_relative` (console_test)
  and `player_box_shifts_drop_landing_by_its_mins_z` (game_test,
  real zordos fixture: translated retail box lands at the default
   eye height; a `mins_z` -16 box lands exactly 24 lower).
  "Battle-verb + render-toggle receivers": survey of the remaining
  stored verbs across all 175 APE switch trees (temporary probe over
  `anox-ape`): Console `battlewin` x12 (tutorial whacks.ape),
  `resetbattle <bed>` Console levant111-113/221-225 plus Extern
  re-arms (warshipbay0-4 etc.), `showbattlegrid 0/1` x12,
  `r_drawentities 0/1`, `gl_cleartoblack 0/1` (hive18 cinematic
  switches), `gl_cursortrail`, `r_mapsizewarning 0`. Implemented:
  `battlewin` -> `pending_battlewin`, drained in the `run_walking`
  battle branch via `battle_force_victory` (living enemies hp=0, so
  the normal Victory banner/rewards path runs; dropped with a log
  when no battle is active and none is pending — APE effects cannot
  see `BattleState`, same documented approximation class as
  `battlestart` numbering). `resetbattle` (Console AND Extern)
  -> `pending_battle_resets`, drained in exploration through
  `rearm_monster_triggers`: trigger i's assigned bed is
  `encounters[i % len]` (the walking loop's documented choice), and
  defeated indices matching the normalized bed name (basename,
  .bed stripped, case-insensitive) are re-armed. Render toggles:
  `console_draw_entities`/`console_clear_to_black` feed
  `LiveRenderer::set_draw_entities`/`set_clear_to_black` per frame
  (exploration + battle branches); the headless core gained
  `draw_entities`/`clear_to_black` params exposed via
  `render_headless_models_with_sky_doors_particles_and_ui_with_options`
  and `render_headless --no-entities`/`--clear-black` (the bare-map
  example path routes through the options variant too). Verified by
  console_test/game_test units (classification incl. Extern,
  queueing, map-scope clear, force-victory, re-arm matching) and
  inspected renders (populated zordos gunshop: all entity models
  absent under --no-entities; skybox-less basement.bsp void:
  BACKGROUND (63,63,124) -> black (0,0,0) under --clear-black).
  Still stored-only: `showbattlegrid` (battle_render draws no grid
  overlay to toggle), `gl_cursortrail` (paired with the
  `anox_cursortrailstate` gamevar around the APE 2D cursor; no trail
  rendering in our menu UI), `r_mapsizewarning` (nothing emits the
  warning it suppresses), camera-mode cvars.
  "Camera-mode receivers": survey across all 175 APE switch trees
  (165 switches): Extern `cam_anoxmariomode 1` x83 / `0` x75 (paired
  with AI_GrabEntity/dialogue ends), Console `caminit firstperson`
  (biggun switch 6660050: camkill, noclip on, fov 90, +mlook,
  firstperson_yawbounds 40 200, firstperson_pitchbounds -55 55,
  forcecursormode 1; exit switch 6660003: noclip off + bare
  `caminit`), Extern `caminit mario` (sewagic1a, with cam_from +
  cam_set cam_fwddist), Extern `camkill` at hivebay map entry,
  `cylcam_yawbounds` 60 70 (crevice99 battle), 160 240, 270 180
  (wrapping arc), Console `cam_anoxmariomode` x2, `photo_toggle` x1
  (global02, gated on owning the Cordicam). No camera strings exist
  in anox.exe/gamex86.dll/anoxaux.dll (strings checked), so
  semantics are from APE contexts only. Implemented `CameraMode`
  in `ApeEffectRuntime` (default Mario; persists across maps like
  cvars): CamInit firstperson->FirstPerson else Mario, CamKill ->
  Killed + dialogue_camera.clear(), CamMarioMode 1->Mario /
  0->Killed-if-Mario. Applied receivers: walking mouse-look clamps
  yaw (wrap-aware `clamp_yaw_degrees`) and pitch in FirstPerson
  mode when the bounds cvars are set; walking-loop battle starts
  copy `cylcam_yawbounds` into `BattleState::cam_yaw_bounds` and
  `battle_render` clamps the sway orbit azimuth (standalone
  --battle keeps None: no APE console state there; in-battle APE
  sets like crevice99's are not seen — documented approximation).
  Not reproduced: the Mario orbit follow-cam itself (walking loop
  stays a first-person eye — recorded mode state only, same scope
  class as the dialogue-camera solver note) and `photo_toggle`
  (still stored). Verified by
  camera_mode_verbs_classify_and_transition (console_test) and
  clamp_yaw_degrees_handles_plain_and_wrapping_arcs (game_test);
  live mouse/battle paths are compile-verified only (no scripted
  demo reaches them).
  "showbattlegrid tactical-grid overlay": survey found `showbattlegrid
  1/0` x6/6 in tutorial `whacks.ape` switches (+ biggun). Implemented
  as flat `Up`-mode additive soft-disc particles at every
  `BattlePosition` origin (`battle_grid_particles`): warm amber while
  a living combatant occupies the node (matched via `pos_uid`), cool
  cyan when free, alpha pulse 0.55+0.2*sin(2t), radius 24, z = origin
  +2. `console_show_battle_grid` (default off) is captured into
  `BattleState::show_grid` at walking-loop battle starts (both
  auto-trigger and battlestart sites); standalone `--battle` keeps
  it off (no APE console state) and `--encounter-demo` honors an
  `ANOX_SHOW_BATTLE_GRID=1` env aid for screenshots. Adjacency
  edges (`alisttext`) are not drawn — there is no line pass in
  `anox-render`, and the soft-disc default glow texture is what
  retail grid markers are approximated with here (documented scope
  limit). Verified by battle_grid_particles_mark_occupied_nodes_
  warm (game_test), extended render_toggle_cvars_read_back
  (console_test), and inspected encounter-demo renders: amber
  pools under occupied nodes + cyan free-node pool in bricksd0
  (pixel-diff vs grid-off: changes confined to the node cluster,
  max channel delta 190). Note the green streak artifacts in
  those captures are a pre-existing APD cast-particle artifact
  (identical with grid off), not grid markers.
  "gl_cursortrail ghost-cursor trail": survey found `gl_cursortrail 1`
  in global15 (paired with `gamevar anox_cursortrailstate 1`, which
  the normal gamevar verb already sets) and hephaestus switches
  toggling 1/0 around custom-cursor UI; `Set2DCursor` itself is at
  82 switches (minigame cursors: ox/ct tiles/elevator/onegate,
  mostly animated multi-frame sets + hotspot/size args — we draw
  frame 0 at texture size, pre-existing simplification). Implemented
  in `build_ape_window_ui` (signature now `&mut ApeEffectRuntime`):
  while `console_cursor_trail` is on, each UI build samples the
  virtual mouse via `push_cursor_trail` (min 3 virtual-unit spacing,
  `CURSOR_TRAIL_MAX` 16 samples, cleared map-scoped and whenever
  the cvar is off) and emits fading ghost quads of the cursor pic
  (alpha ramp up to 0.45, oldest first) under the full-alpha
  current cursor. Default/no-pic cursors draw nothing (existing
  simplification), so the trail only appears under a real
  `Set2DCursor` picture. Verified by cursor_trail_toggle_and_
  sampling (console_test) and an inspected `--minigame-demo ox`
  screenshot with `ANOX_CURSOR_TRAIL=1` (row of fading yellow
  arrow ghosts along the scripted mouse sweep).
  "Cordicam photo mode": survey found Console `photo_toggle` x1
  (global02 switch 1010001, gated on owning the Cordicam Digital
  Camera `special` item via is_in_inventory branches) and Extern
  `photo_findentity <var> sequence|targetname <spec>` x48: bricksc
  `@poo` over 12 sequence specs (evidence hunt), bricksd/tours
  singletons, whitendon CLUE1-3 treeclue/fenceclue/roofclue and
  redcount1-8 redbipidri1-8 by targetname. `anox.exe` strings show
  captures save as `%s/save/%s/photos/anoxsaveshot%d.tga` (%N
  sequential); `gamex86.dll` has a `PHOTO` string. Semantics
  inferred from APE contexts: spec identifies the entity to
  photograph (BSP `sequence` key or `targetname`), var is the
  success flag the owning switch later checks. Implemented:
  `photo_toggle` -> pending toggle drained in run_walking
  (`photo_mode` freezes wish movement, mouse-look stays live,
  center crosshair via `photo_crosshair`); mouse1 shutter calls
  `capture_photo` (headless render of the live scene, next free
  `photos/anoxsaveshot<N>.tga` via `save_tga_rgb24` uncompressed
  24-bit bottom-up TGA, cwd-relative `photos/` instead of the
  retail save-slot dir — documented approximation), then frames
  each pending target (`photo_target_origin` + `photo_in_frame`,
  12-degree cone) setting its var to 1.0 and completing it.
  Targets/photo_mode are map-scoped. Verified by
  photo_verbs_classify_process_and_map_scope_clear (console_test),
  photo_target_resolution_framing_and_tga (game_test: resolution,
  framing, crosshair, byte-exact TGA), and a temporary-example
  end-to-end probe on real populated zordos (npc_zordo framed,
  var set, TGA visually inspected — correct frame/orientation).
  "Mario orbit follow-cam": the camera-mode receivers' last scope
  limit is now implemented (supersedes the 'Not reproduced' note in
  the Camera-mode receivers entry above). `mario_orbit_frame(eye,
  yaw, pitch)` places the render camera at MARIO_CAM_DIST 150
  behind the head point, elevation (-pitch).clamp(-0.15, 1.1), +24
  base height, looking at head+6. The walking loop applies it only
  in CameraMode::Mario with no dialogue camera active, no photo
  mode, no noclip, and no game window; a trace_combined segment
  (4-unit box) from head to the ideal spot pulls the camera in
  (minimum MARIO_CAM_MIN_DIST 24) — verified necessary at the
  zordos info_player_start heading, where the ideal spot is inside
  a wall panel (headless render there shows wall/void; the
  pulled-in framing through the gunshop doorway is sane).
  `cam_anoxmariomode 0`/`camkill` (Killed) and `caminit firstperson`
  keep the head eye. Party-follow rendering was resolved in the
  next entry below. Verified by
  mario_orbit_frame_orbits_behind_and_above (game_test) + inspected
  populated orbit-framing renders at ideal and pulled-in spots.
  "Intro cutscene seen-once gating": the Open/unverified entry above
  ("replay on every map entry") is resolved. `SaveGame.seen_intros`
  (BTreeSet of script names) persists as `seen_intro=` lines (old
  saves load empty; unknown keys ignored both ways). `run_walking`
  seeds `seen_intros` from the initial load, gates all three
  auto-trigger sites (initial entry, changelevel, APE map) with
  `.filter(|s| !seen_intros.contains(s))` and inserts at trigger
  time; F5 + console savegame stamp the live set, F7 + console
  loadgame restore it. Retail's exact gating (likely APE gamevars
  in the map-entry switches) is not reproduced — seen-once per
  playthrough is the behavior contract. Verified by save
  round-trip + old-format load tests (game_test).
  "Party-follow rendering": appends static-pose party models
  (`append_party_followers`: .ctc frame-0 with the battle path's
  -90° yaw offset, else static .md2 via entity.dat) at run_walking
  entry (renderer rebuilt to include them), in walking_load_map,
  and at both cross-map load sites (F7/console loadgame manual
  reloads bypass walking_load_map — caught by review, not by
  compiler). Per frame: leader at the player ground point facing
  heading yaw; slots 1/2 at sampled trail points (16u spacing,
  newest-first, alternating ±14 lateral, facing along the trail)
  via follower_pose/sync_party_followers (renderer + scene.models
  transform sync, the battle pattern). Party swaps (and same-map
  loads changing the party) are caught by a per-frame composition
  check -> truncate to pre_follower_model_count, re-append,
  rebuild renderer. Battle start/end truncation already brackets
  followers correctly. Limits: static poses (no walk cycle — same
  as populated NPCs), no follower collision (sharp corners can
  clip). Verified by follower_pose_leader_and_trail_slots
  (game_test) + a temporary-example render (deleted after use):
  populated zordos from the Mario orbit framing — Boots leading,
  Stiletto/Grumpos trailing behind toward camera.

## Workflow conventions

- **Renderer/visual changes are not "done" until a screenshot is
  actually looked at** - this bit twice: a session-limited subagent reported
  "all tests pass" with a deliverable screenshot that was byte-identical
  to the map-only render (model invisible), and a later fix's debug
  print output alone didn't reveal that a model was rendering but at
  the wrong scale/position until the actual PNG was opened. `cargo test`
  passing proves the *mechanism* runs without erroring, not that the
  *picture* is right.
- **Always save a milestone screenshot in `screenshots/`** - whenever a new
  milestone is reached, render and visually inspect a representative PNG,
  save it in `screenshots/` numbered in milestone order (`01-`, `02-`, ...),
  and reference it in `screenshots/README.md` (moved out of the top-level
  README, which now only links there).
- **Keep every crate README current** - all 16 crates gained a
  `crates/<crate>/README.md` on 2026-12-12 (mirroring `anox-adat`'s
  template; `src/lib.rs` module docs stay authoritative). Per the
  `AGENTS.md` working convention, any API/coverage/count/dependency
  change to a crate must update its README in the same commit - treat
  a missing README update like a missing test. The READMEs were
  created from the then-current docs, so no backfill was needed.
- **Format reverse-engineering always validates against the full real
  corpus, never a handful of samples** - every "(confirmed)" claim in a
  module doc traces back to an `examples/validate.rs` run against a live
  `anoxdata/` directory. Several real bugs in this codebase were
  single-file exceptions a small sample would have missed (anox-md2's
  one base-version-12 file, anox-ctc's one version-8 outlier).
- **Keep shared knowledge in repo files, not tool-private memory** - record
  durable architecture/conventions in `AGENTS.md` (not agent shim files like
  `CLAUDE.md`/`GEMINI.md`) and volatile working notes in `MEMORY.md`, so any
  agent harness picks up where the last one left off.
- **Large independent format/feature tasks can be delegated to subagents /
  background workers** (when the active agent harness supports them);
  tightly-coupled debugging (tracing one specific visible bug across
  several files) is done inline instead, since it needs an iterative
  look-at-the-actual-output loop that's awkward to hand off blind. Never run
  two concurrent agents or workers touching the same crate in the same
  working tree - serialize them or isolate each in its own git worktree.
- **Never commit or stage anything without being asked; when committing, split into small logical commits with a `Co-Authored-By:` trailer** - every crate/
  format/renderer milestone in this repo has been built and verified
  while leaving `git status` showing only untracked files, by design. When
  asked to commit, keep commits small, focused, and logically separated
  rather than bundling unrelated changes into a single commit, and add a
  `Co-Authored-By:` trailer crediting the AI agent at the bottom of each
  commit message.
- **Copyrighted retail game assets never get committed** - every
  crate's `tests/fixtures/` holds a small, real, gitignored subset
  copied from an actual install for offline testing; `.gitignore` is
  extended every time a new crate's fixture pattern is added.
- **Never hardcode a discovered live-game-data path into committed
  source** - the NixOS `mkWindowsApp` cache path changes hash on
  rebuild/GC. Only use a discovered path to run a `validate` example or
  copy a new fixture.

## Design decisions worth remembering

- One crate per file format (`anox-adat`, `anox-bsp`, `anox-md2`,
  `anox-mda`, `anox-entity`, `anox-gdb`, `anox-script`, `anox-apd`, `anox-sound`, `anox-battle`, `anox-gfx`, `anox-atd`, `anox-ape`, `anox-ctc`), each taking raw `&[u8]`/`&str`
  rather than depending on `anox-adat` in the library itself - keeps
  every format crate testable/usable independently of the container
  format, and callers (`anox-render`, `anox-game`) decide how to
  get bytes out of an archive.
- `anox-viewer` was split into `anox-render` (wgpu headless & live renderer, mesh/texture/skybox/particle/UI builders, and `examples/render_headless.rs`) and `anox-game` (the playable runtime and library: walking physics, doors, NPC dialogue, tactical battle, Cinemachronox director, Fatima menu, inventory/MysTech/party/quest state, save/load, and audio integration).
- Each crate's `examples/validate.rs` is both the proof a format is
  understood *and* the regression check if an assumption is ever
  revisited - treat it as load-bearing documentation, not a throwaway
  script.
- `anox-viewer`'s scope has been deliberately narrow at each step (flat-
  shaded untextured geometry first, then textures, then one static
  model) rather than building toward a "full renderer" in one pass -
  each milestone got its own real verification (a screenshot actually
  looked at) before moving on.
- `screenshots/` at the repo root holds representative renderer output,
  numbered in milestone order (`01-` flat-shaded, `02-` textured, `03-`
  isolated model, `04-` model placed in a map scene, `05-` baked RGB BSP
  lightmaps + surface/submodel filtering, `06-` populated map scene with
  `entity.dat`/`.mda` entities + alpha cutout & translucent glass, `07-`
  skeletally skinned `.ctc` party characters inside populated Zordo's Gun
  Shop, `08-` OneGate Shuttle Station with 6-face skybox, visible brush
  submodels, and `.atd` animated/procedural textures, `09-` `.ctc`
  animation sequence playback + bind-space morph blending, `10-` live
  interactive windowed viewer with PVS + backface culling, `11-` real
  Quake-style walking physics with `trace_box` collision, `12-` paired
  solid `func_door` closed/open animation and walk-through in `ballotine.bsp`,
  `13-` additive & alpha-blended `APD1` billboard particle emitters inside
  populated Zordo's Gun Shop, `14-` 2D HUD plaques, `.pcx` icons/font,
  floating toolbar, and live `zordos.ape` dialogue overlay over the 3D scene,
  `15-` live interactive windowed viewer HUD + Zordo proximity APE dialogue
  verified via `--dialogue-demo`, `16-` live playable tactical turn-based
  battle arena in `bricksd.bsp` with `BATTLE.dat` `bricksd1.bed`, `OBJECTS.dat`
  Gorian Drug Runners, skinned `.ctc` party, and live `PARTICLES.dat` MysTech VFX,
  `17-` live Cinemachronox cutscene director playing `SCRIPTS.dat :: bricksd_intro.s`
  with flying spline-driven actors and real-time `SOUND.dat` `.lip` → `.ctc` 3D lip-sync,
  `18-` `.mda` `headtri`/`$BONE`/`$MRPH` facial morphs and `.atd` composited eyes on
  `newface\boots\boots.mda` across neutral and rotated-head frames in Zordo's Gun Shop,
  `19-` live 5-tab Fatima Life Cursor pause menu over populated `zordos.bsp` browsing
  `OBJECTS.dat` Party/Quests/MysTech/Items and `GAMEFLOW.dat` Fatima Glossary,
  `20-` live 44.1 kHz stereo `anox-sound` audio mixer & spectrum jukebox console
  (`--audio-demo`) simultaneously mixing `SomthinNew.mp3` BGM and `boots_scene4_l1.mp3`
  voiced dialogue over populated `zordos.bsp`, `21-` save/load game state
  (`--save-demo`) round-tripping player position across a real map switch,
  `22-` auto-triggered battle encounters (`--encounter-demo`) walking into a
  real `monster_agoon` entity in `bricksd.bsp`, fighting, and resuming
  exploration, `23-` persistent party inventory (`--loot-demo`) showing real
  `OBJECTS.dat battle_drop` loot in the Fatima Items tab after a win, `24-`
  MysTech as a real gameplay mechanic (`--mystech-demo`) equipping a real
  owned device and casting it in live battle for its real element/tier-
  derived damage, `25-` auto-triggered Cinemachronox intro cutscenes
  (`--intro-demo`) playing `SCRIPTS.dat :: bricksd_intro.s` automatically on
  entering `bricksd.bsp` with zero explicit `--cine` script name, then
  resuming exploration with the real party HUD back once it ends, `26-`
  active-party swapping and live quest tracking (`--progress-demo`): the
  Fatima Party tab swapping Dr. Rho Bowman into real battle with his own
  `rho\rho.ctc` model, and the Fatima Quests tab showing `QuestLog`'s live
  `[DONE]`/`[ACTIVE]` state over the real 73-entry root quest catalog, `27-`
  v15 `.md2` multi-skin surface groups & tagged-surface weapon attachment
  (`newface\grumpos\grumpos.mda`, `newface\stiletto\stiletto.mda`, and combat
  `newface\boots\model\boots_com.md2` holding `boots\gun_a.md2` via
  `Weap_A` <-> `glue_a` inside populated `zordos.bsp`, `28-` retail shop
  overlay (Zordo's Gun Palace built by executing real switch `6:0105`
  effects, real `shop_picture` portrait/prices, buy/sell round-trip via
  `--shop-demo`), `29-` animated `func_train` dock elevator riding a real
  `PathTarget corner4` + `Target docktrigger` pair in `bricksb.bsp` via
  `--train-demo`, `30-` live APE mini-game 2D control rendering
  (`--minigame-demo`): `ox`'s title screen showing its own real
  `CreateAPE2DControl` `START`/`QUIT` buttons, and `bugaboo`/`pooper`
  reaching live moving gameplay (ship+shot+HUD; player+pickup+ghost))
  - swap a numbered file in place when a better/more-representative example
  replaces an earlier one (e.g. `03`/`04` were both swapped from
  `health_box.md2` to `barrel1.md2`) rather than accumulating every
  intermediate attempt.
