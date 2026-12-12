# AGENTS.md

This file provides canonical guidance for AI coding agents (Claude Code, Codex, Gemini CLI, Antigravity, Cursor, GitHub Copilot, OpenCode, etc.) working in this repository.

See `GOALS.md` for the project roadmap and milestone checklist, and `MEMORY.md`
for shared working notes — known bugs, open/unverified items, and design
decisions that are more volatile than this file. Check `MEMORY.md` before
re-investigating something that's already been traced down once, and update
`GOALS.md` and `MEMORY.md` as milestones are completed or things are learned.

## Working conventions & multi-agent coordination

- **Single source of truth**: Keep stable architecture and workflow guidance in `AGENTS.md` — do not duplicate it into agent-specific shims (`CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md`).
- **Shared memory**: Record discoveries, solved bugs, open leads, and environment quirks in `MEMORY.md` in the repo root rather than in tool-private memory stores (such as `~/.claude/` or agent-local state), so the next agent has the same context regardless of harness.
- **Git hygiene**: Never commit or stage anything unless explicitly asked; when committing, always break changes into smaller, logical, focused commits rather than one large monolithic commit, and include a `Co-Authored-By:` trailer crediting the AI agent/model at the bottom of each commit message. Never commit copyrighted retail game assets (fixtures live under gitignored `tests/fixtures/`; extend `.gitignore` whenever adding a new fixture pattern) and never hardcode discovered machine-local `anoxdata/` paths in committed source.
- **Visual verification & milestone screenshots**: Renderer or visual changes are not done until a rendered PNG screenshot is actually inspected — passing tests alone only proves the pipeline ran without erroring. Whenever a new milestone is reached, always render a representative screenshot, inspect it, save it under `screenshots/` numbered in milestone order (`01-`, `02-`, ...), and add it to `screenshots/README.md` (the gallery that used to be the top-level `README.md` Screenshots section).
- **Crate READMEs stay current**: Every crate has a `crates/<crate>/README.md` (all 16 created 2026-12-12, mirroring `anox-adat`'s: intro, Status/validation counts, Format summary, Usage, API, Tests, Dependencies, See also — with `src/lib.rs` module docs remaining the authoritative spec). Any change to a crate's public API, format coverage, validation counts, dependencies, examples, or behavior must update that crate's README in the same commit; a crate change without its README update is incomplete, exactly like a missing test. When a format crate's `//!` docs gain a new decoder/system, the README's Format/API sections gain it too — do not let the READMEs drift into a stale pre-milestone snapshot.
- **Parallel work**: Never run concurrent agents or subagents editing the same crate in the same working tree; serialize edits per crate or isolate them in separate git worktrees/branches.

## What this is

A from-scratch Rust reimplementation of the Anachronox (2001, Ion Storm) game engine, built format-by-format from the real retail game data rather than from any existing documentation (none exists for most of these formats). Anachronox is a heavily modified id Tech 2 (Quake II) engine; some formats turned out byte-identical to vanilla Quake II, others are wholly proprietary and had to be reverse-engineered from raw bytes.

Every format crate's confirmed layout is documented as `//!` module docs in its `src/lib.rs` — that file is the authoritative spec for the format, there is no other documentation to cross-reference. When extending a crate, read its module docs in full first.

## Build, test, lint

Rust is not on the default `PATH` on the NixOS machine this project is developed on. Either enter the dev shell (`flake.nix` is tracked in git) or prefix commands with `nix-shell`:

```
nix develop                                                      # preferred when flake.nix is tracked in git
nix-shell -p cargo rustc rust-analyzer clippy --run '<command>'  # fallback outside a flake-tracked tree
```

```
cargo build --workspace
cargo test --workspace
cargo clippy --workspace -- -D warnings
cargo test -p anox-ctc                      # single crate
cargo test -p anox-render --test render_test some_test_name   # single test
just validate anox-bsp               # one crate's examples/validate.rs against ANOXDATA_PATH (.env) or an explicit path as 2nd arg
```

`anox-render` and `anox-game` additionally need a working Vulkan adapter at runtime (wgpu rendering). `flake.nix`'s devShell wires up `LD_LIBRARY_PATH`/`VK_ICD_FILENAMES` for this on NixOS. If using a plain `nix-shell -p` instead of `nix develop`/the devShell (e.g. if a modified/new `flake.nix` isn't tracked yet, since flakes require `git`-tracked sources), export the same two variables by hand — see the comment above `shellHook` in `flake.nix` for exactly what it does and why both are needed (NixOS doesn't search the Nix store for runtime `dlopen`, and ICD discovery isn't a Nix concept).

## Getting real game data

None of this repo's test fixtures are enough on their own to explore the full game — they're small, deliberately-minimal, gitignored copies for offline testing (see "Fixtures" below). To validate against the complete retail dataset or try new assets, you need a real Anachronox install's `anoxdata/` directory. On the machine this was developed on, Anachronox is installed via a NixOS flake (a separate `gog-games-nixos` repo) using `erosanix`'s `mkWindowsAppNoCC`, which caches the Wine prefix under `~/.cache/mkWindowsApp/<hash>/wineprefix/...`. Find it with:

```
find ~/.cache/mkWindowsApp -maxdepth 6 -iname anox.exe
```

...then look at the sibling `anoxdata/` directory. This hash changes on rebuild/GC, so **never hardcode a discovered path into committed source** — only use it to run a `validate` example or copy a new fixture.

## Architecture

A Cargo workspace, one crate per file format, each independently reverse-engineered and validated against the *entire* real retail corpus (not just sample files) before being considered done. The dependency chain mirrors how the formats nest inside each other:

```
anox-adat   (ADAT archive container — everything else lives inside one of these)
  ├─ anox-bsp    (.bsp maps, inside MAPS.dat)
  ├─ anox-md2    (.md2 models, inside MODELS.dat)
  ├─ anox-mda    (.mda model-attachment/skin-profile scripts, inside MODELS.dat)
  ├─ anox-entity (entity.dat classname-to-model table, inside MODELS.dat)
  ├─ anox-gdb    (.gdb RPG object database, inside OBJECTS.dat)
  ├─ anox-script (Cinemachronox .s scene/cinematic scripts, inside SCRIPTS.dat)
  ├─ anox-apd    (APD1 .apd particle definitions & simulation, inside PARTICLES.dat)
  ├─ anox-sound  (.lip lip-sync, .scn dialogue descriptors, .wav PCM audio, inside SOUND.dat)
  ├─ anox-battle (.bed tactical battle encounters & ai\*.txt combat AI, inside BATTLE.dat)
  ├─ anox-gfx    (.pcx UI/font images & IDS2 .sp2 sprites, across GRAPHICS/GAMEFLOW/SPRITES.dat)
  ├─ anox-atd    (.atd procedural-texture defs, across MODELS/TEXTURES/GAMEFLOW/GRAPHICS.dat)
  ├─ anox-ape    (.ape dialogue/script files, inside GAMEFLOW.dat and BATTLE.dat)
  └─ anox-ctc    (.ctc / SMDL models, inside MODELS.dat)
anox-render   (wgpu headless & live renderer; depends on anox-adat + anox-apd + anox-atd + anox-bsp + anox-ctc + anox-entity + anox-gfx + anox-md2 + anox-mda)
  └─ anox-game   (playable runtime: walking physics, doors, NPC dialogue + APE engine effects/shops, tactical combat, Cinemachronox director, Fatima menu, inventory/quests/save-load, audio mixer)
```

Format crates below `anox-adat` take raw `&[u8]`/`&str` directly — they don't depend on `anox-adat` in the library itself (only as a `dev-dependency`, to pull real bytes for fixtures/tests). Callers are expected to extract bytes via `AdatArchive::extract` themselves and hand them to `parse`. This keeps each crate testable/usable independently of the container format.

### anox-adat — the container everything else lives inside

`ADAT` is Anachronox's own proprietary archive format (not id's `.pak`), reverse-engineered from scratch. `AdatArchive::open(path)` parses the directory table up front; `.entries()` lists `AdatEntry { name, offset, decompressed_size, compressed_size, checksum }`; `.extract(name)` returns decompressed bytes (zlib, or raw passthrough when `compressed_size == 0` — used for already-compressed payloads like `.png` textures). The per-entry `checksum` field is a 32-bit case-insensitive, path-separator-ignoring filename hash (`name_hash`: uppercase ASCII, skip `\`/`/`, wrapping-add `byte << ((4 * k) % 32)` with plain shift, not rotate), confirmed against all 18,645/18,645 retail entries across all 10 archives.

### anox-bsp — maps

`.bsp` entries inside `MAPS.dat` are byte-identical to vanilla id Tech 2 `IBSP` v38 — confirmed, not assumed, across all 98 real maps. `BspFile::parse(&[u8])` gives every typed lump (`planes`, `vertices`, `nodes`, `texinfo`, `faces`, `leafs`, `edges`, `surf_edges`, `models`, `brushes`, `brush_sides`, `areas`, `area_portals`), plus raw bytes for `visibility`, `lighting`, and `pop`. Also owns:
- `BspFile::face_lightmap(face_index) -> Option<FaceLightmap>` — extracts standard 16-luxel-step RGB8 lightmaps and lightmap texel coordinates from `lighting`, confirmed across all 98 retail maps (`SURF_SKY`/`SURF_WARP` faces are unlit).
- `BspFile::world_face_range()` and `SURF_*` constants (`SURF_NODRAW`, `SURF_SKY`, `SURF_WARP`, etc.) — separates static worldspawn geometry (`models[0]`) from entity brush submodels (`models[1..]`, e.g. triggers).
- `BspFile::leaf_at(point) -> &Leaf` — walks the node tree to classify a world-space point (for camera/collision use; check `leaf.contents & CONTENTS_SOLID` to tell open space from solid geometry). `leaf_at_in(head_node, point)` generalizes the walk to any submodel tree, and `point_in_model(model_index, point) -> bool` is the exact point-in-brush test over one submodel (tree-subdivided leaves via `CONTENTS_SOLID`, single-leaf models via their brush side planes) — e.g. exact `trigger_changelevel` containment for all 104 retail triggers (none carry an entity `"origin"` key and all their models have `Model::origin == 0`; `anox-game`'s `ChangeLevel` crossing checks use it directly).
- `parse_entities(&bsp.entities) -> Vec<HashMap<String,String>>` and `find_entity_origin(&entities, classname)` — minimal parsing of the plaintext `{ "key" "value" }` ENTITIES lump.

### anox-md2 — the common model format

`.md2` entries inside `MODELS.dat` (the vast majority of models, 1,953 files) share id's `IDP2` magic but are **not** vanilla MD2: the header is extended from 68 to **96 bytes** (`ofs_skins == 96` on all 1,953 files), the `version` field packs a base version (low 16 bits) + flags (high 16 bits) selecting vertex coordinate encoding (`flags == 0`: `[u8; 3]`, 1,341 files; `flags == 1`: 11-10-11 bitpacked `u32`, 539 files + v12 `objects\sphere.md2`; `flags == 2`: `[u16; 3]`, 73 files), and two extra tables follow `glcmds`: per-skin `u16` `glcmds` strip counts (`skin_strip_counts`, `num_surfaces == num_skins` across 1,953/1,953 files; 349 multi-skin models, 2,812 surface groups) and 12-byte tagged-surface records (`tags`: `[name: [u8; 8], tri_index: u32]`, 3,656 tags across 1,923 files, plus 30 zero-tag files explaining the `+1` `ofs_end` quirk). `Md2Model::parse(&[u8])` decodes all of these, `Md2Model::surface_groups()` partitions `glcmds` into per-skin triangle groups with full-precision float UVs (avoiding coarse `i16` quantization on small `skinwidth`/`skinheight` models like `stiletto.md2`), and `Md2Model::tag_frame()` + `TagFrame::attach_transform()` compute rigid attachment transforms (e.g. `Weap_A` <-> `glue_a`).

### anox-entity — entity classname-to-model table

`entity.dat` inside `MODELS.dat` is Anachronox's master entity definition table (2,089 entries; distinct from `OBJECTS.dat`'s `.gdb` RPG database). `EntityTable::parse(&[u8])` handles Windows-1252 bytes, `;` comments, standard 24-field and shorter 20-/18-field records, and resolves BSP entity `classname`s (case-insensitively) to model paths (`.md2`, `.mda`, `.mda!<PROFILE>`, `.ctc`), default `scale`, bounding boxes, and flags.

### anox-gdb — RPG object database (`OBJECTS.dat`)

`.gdb` entries inside `OBJECTS.dat` (107 files, 904 globally unique objects, 5,745 typed fields) define Anachronox's RPG gameplay data: `#object` (weapons, items, aux, shield cells, battle skills, chests, money, bugs, worldskill items, `Global_Default_Values`), `#quest` (quests & `quest_parent`-linked sub-quests), `#monster` (enemies/bosses), `#level` (encounter/balance configs), `#mystech` (MysTech devices & Elementor hosts), and `#npc` (the 7 playable party members). `GdbFile::parse(&[u8])` decodes Windows-1252 (`0xF1` = `ñ`, `0x92` = `’`), strips `//` and `/* ... */` comments, parses typed `string`/`int`/`float`/`file` fields while handling retail quirks (7 strings with unescaped inner `"` quotes, `monsters\snow_snake.gdb:7`'s `10.0'` float typo, and 4 duplicate-field objects), and `GdbDatabase` indexes all files with O(1) case-insensitive lookup.

### anox-script — Cinemachronox scene/cinematic scripts (`SCRIPTS.dat`)

`.s` entries inside `SCRIPTS.dat` (1,617 files: 1,616 pure-ASCII Cinemachronox Version 3 scripts across `v15`–`v18` plus 1 plain command list `battle\codebattlesounds.s`) drive Anachronox's cutscenes, ambient NPC/creature paths (`ambi_*.s`), and battle choreography. `ScriptFile::parse(&[u8])` / `CineScript::parse(&[u8])` decode `cineid`, `interrupt`, `block`s, actor track groups (`v15`–`v17`: 4 tracks; `v18`: 5 tracks adding `Scale3D`), the 3 trailing global tracks (`Global Cmd`, `FOV`, `Director`), and all 6 typed node payloads (`Cubic3D`, `Roll`, `Command`, `Focus`, `Fov`, `Scale3D`), handling the 69 retail `declared_count` header mismatches. `CinePath::sample_vec3` / `sample_scalar` / `sample_focus` evaluate velocity-scaled cubic Hermite splines and step-held target tracks directly.

### anox-apd — `APD1` particle definitions & simulation (`PARTICLES.dat`)

`.apd` entries inside `PARTICLES.dat` (854 `.apd` files + 1 extensionless `APD1` file `lee\untitled1`, alongside 141 `.png` sprites; 1,475 generators total) define Anachronox's multi-layer particle effects (triggered from Cinemachronox scripts via `np=`/`npsimple=`). `ApdFile::parse(&[u8])` parses all 23 retail keys and C-style octal/hex/decimal integers (`genaccel`, `genblend` OpenGL blend pairs, `gendepth`, `gennorm`, `genresist`, `gentexture`, `genvol`, and millisecond keyframe curves `alpha`/`color`/`radius`/`texture`/`flow`/`burst`/`initvel`/`angle`), and `ApdFile::sample_particles` deterministically simulates live `ParticleInstance`s with zero external dependencies.

### anox-sound — lip-sync, dialogue descriptors, WAV/MP3 audio, DirectMusic `.sgt`/`.sty`/`.dls`, & live mixer (`SOUND.dat`, `MUSIC/`, `SOUND/`)

Covers 100% of retail audio across `SOUND.dat`, `anoxdata/MUSIC/`, and `anoxdata/SOUND/`:
- `LipTrack::parse(&[u8])` decodes all 682 Magpie Pro 30-FPS `.lip` CSV tracks (71,658 keyframes; handles `Frame#,Mouth`, `Frame#,mouth`, and 3-column `Frame#,eyes,Mouth` including sparse frame tables like `sockg.lip`) with step-hold `viseme_at_frame`/`viseme_at_time` and 1-to-1 `Viseme::ctc_morph_name()` mapping (`1_Mouth_A`..`1_Mouth_I`, `1_MouthClosed`).
- `SoundScene::parse(&[u8])` decodes all 943 `.scn` voiced-dialogue descriptors (`soundfile=` + `actor1`/`actor2` `.lip` stems — NOT soundscapes).
- `WavAudio::parse(&[u8])` decodes all 1,935 uncompressed RIFF/WAVE PCM `.wav` files (1,932 in `SOUND.dat` + 3 loose; 8-bit/16-bit, mono/stereo, 4,095.8 total audio seconds) into `samples_i16()`/`samples_f32()`.
- `Mp3Audio::parse(&[u8])` decodes all 1,106 retail `.mp3` files via pure-Rust `symphonia` (2 in `SOUND.dat` + 111 in `MUSIC/` + 993 in `SOUND/`; 18,720.1 total audio seconds) into unified `AudioClip` buffers.
- `AudioMixer` (44.1 kHz stereo multi-voice linear-resampling mixer with stereo panning, soft limiting, and live 16-band Goertzel spectrum + 64-point waveform + stereo peak/RMS `MixMeters`) and `AudioOutput` (non-blocking background thread piping s16le PCM to `pw-cat`/`pacat`/`aplay` or silent fallback).
- `dmusic` module: native Microsoft DirectMusic decoders — `SegmentFile::parse` (RIFF/DMSG: DX7/8/9 `segh`, UNFO, `trkl`/`DMTK` tracks decoded by payload: `seqt` evtl+curl sequence/curve items, `tetr` tempo, `cmnd` groove commands, `cord` chords+subchords, `sttr` style refs, `segt` triggers, band tracks embedding `DMBD` bands, `tims`/`MARK`/`mute`/`syex`), `StyleFile::parse` (RIFF/DMST: `styh`, parts with notes/curves/markers/resolutions/anticipations, groove `pttn` patterns with rhythms + DX7/DX8 partrefs, bands, chordmap refs), and `DlsFile::parse` (RIFF `DLS `: collection, instruments with key/velocity regions + `art1`/`art2` articulations + `wsmp`/`wlnk`, wave pool decoded to mono f32 incl. MS-ADPCM). The GOG install ships **zero** such payloads (music pre-rendered to MP3; census in `examples/validate.rs`), so layouts come from Microsoft's `dmusicf.h` cross-checked against Wine's `dmime`/`dmusic` loaders, validated by synthetic fixtures. `dmusic_render::render_segment` expands a segment (+ pooled styles/banks) into a mixer-ready `AudioClip` with loop-region frames: 768-PPQ tempo map (120 BPM default per Wine), sequence MIDI + stepped curve automation, style conductor (groove/embellishment pattern selection, variation bitfields, music-value→MIDI chord/scale transposition), DLS sample voices (unity-note/fine-tune pitch, wsmp loops, constant-connection ADSR) with a GM oscillator fallback when no bank matches. `AudioMixer::play_music_with_loop` repeats a clip's loop region; `anox-game`'s `resolve_music_segment` prefers this native render for APE `playmusicseg`/`loadmusicseg` and falls back to the GOG MP3 bridge.

### anox-battle — battle encounters & combat AI (`BATTLE.dat`)

Covers all combat data in `BATTLE.dat` (paired with `anox-ape` for the 38 `.ape` battle scripts; the 3 `vssver.scc` entries are Visual SourceSafe metadata):
- `BattleEncounter::parse(&[u8])` decodes all 185 `.bed` + 2 `.bed_old` encounter files (187 `info_battle_manager` arena cameras, 1,197 `info_battle_posp` tactical grid nodes with `alisttext` adjacency edges, and 499 monster spawns referencing `anox-gdb` `#monster` names; handles the `// START OF BATTLE FILE{` inline-brace quirk in `bricksc0.bed`/`routubes23.bed`/`.bed_old`).
- `AiScript::parse(&[u8])` decodes all 93 `ai\*.txt` Windows-1252 combat AI decision-tree scripts (270 top-level rules, nested boss condition blocks, 479 weighted actions across 13 verbs).

### anox-gfx — 2D UI, fonts & sprites (`GRAPHICS.dat`, `GAMEFLOW.dat`, `SPRITES.dat`)

Zero-dependency decoders for Anachronox's 2D graphics formats:
- `PcxImage::parse(&[u8])` decodes all 828/828 retail ZSoft `.pcx` v5 RLE files across `GRAPHICS.dat` (291) and `GAMEFLOW.dat` (537) — both 8-bit palettized (807 files, with `to_rgba8_color_key(255)` for Quake II/Anachronox font/icon transparency) and 24-bit planar RGB (21 files, handling odd-width `bytes_per_line` padding).
- `Sp2Sprite::parse(&[u8])` decodes all 5/5 `IDS2` v2 `.sp2` sprite sheets in `GRAPHICS.dat` (handling the trailing 80-byte all-zero padding struct present on all 5 files) and `FontGrid` computes 16×16 ASCII glyph UVs for sheets like `fonts\anox12new.pcx`.

### anox-mda / anox-atd — small text formats, also in MODELS.dat

`.mda` (138 files) is a nested-block scripting language (`basemodel`/`headtri` plus Quake III-`.shader`-style `profile { skin { pass { ... } } }` blocks) that defines skin profiles and per-frame facial morph rigs for `.md2` characters. It decodes the custom base64-like armor encoding (`EncodedBlob::decode` / `decode_payload`, 152/153 blobs across 54 files) AND all three production binary payloads: `$ANIP` (`AnipBlob`, 53/53 named `.md2` animation sequence tables), `$BONE` (`BoneBlob`, 50/50 per-frame 4×4 row-vector `HEAD` coordinate frames derived from `headtri`'s 3 `.md2` triangle indices), and `$MRPH` (`MorphBlob`, 49/49 `HEAD`-local facial/lip-sync morph targets `mp01`–`mp09`/`ex01`–`ex08`, applied via `MdaFile::apply_morph`).

`.atd` (195 files across `MODELS.dat`, `TEXTURES.dat`, `GAMEFLOW.dat`, and `GRAPHICS.dat`) describes procedurally-generated textures: flat `key = value` properties (`#` and `//` comments), with `!bitmap`/`!frame` section blocks for the `animation` type (including `wait < 0` sub-patch overlay chaining such as blinking eye patches on `boots1.atd`; the other two `type`s, `whitenoise`/`interform`, use properties only).

### anox-ctc — the other model format (SMDL)

`.ctc` entries inside `MODELS.dat` (140 `version == 11` files, used for main characters/NPCs and "mystech" effects) are a **wholly proprietary** format with no Quake II lineage at all, unlike `.bsp`/`.md2` — magic `SMDL`, reverse-engineered from scratch and validated across all 140/140 real files. `CtcModel::parse(&[u8])` exposes both the raw payload sections (`CtcModel::sections`) and decoded accessors:
- `vertices()` (`vertex_block_a`: `[pos: [f32; 3], normal: [f32; 3]]`), `triangles()` (`section_c` 4-byte-padded `u16` vertex indices + `tri_block` per-corner UVs + `skin_groups()` skin index), and optional `corner_colors()` (`frame_tail`).
- `skeleton_bones()` (`block_164`: parent index, child count, 4×4 row-vector `inv_bind_matrix`), `vertex_weights` (`stgw_chunk`: `STGW` linear blend-skinning weights indexing into `skeleton_bones()`), `animations()` (`block_g`), `keyframe(i)` (`section_h_i`: LightWave HPB bone transforms), `skin_frame(i)` (evaluates upright Z-up linear blend skinning, collapsing LightWave "exploded" bind poses cleanly), and `morph_targets()` (`names_and_data` facial/lip-sync presets).
- Remaining opaque pieces (rest-pose fields inside `block_164[16..100]`, exact `block_g.flags` / shared keyframe spans, secondary vertex-pair `bones` records, and the single `version == 8` outlier `npcs\rowdy.ctc_new`) are documented explicitly in `src/lib.rs`.

### anox-render — the wgpu renderer

Both a headless (no window) wgpu renderer and a live windowed (`winit` + `wgpu::Surface`) renderer, used to visually verify the format parsers and engine mechanics — several real bugs (MD2 vertex decoding, model Z-pivot placement, entity-lump parsing, a naive camera landing inside wall geometry, morph coordinate spaces, door-sill step-up) were only caught by actually rendering output and inspecting it, not by structural/unit tests alone. Key pieces:
- `build_mesh`/`build_textured_mesh` turn a `BspFile`'s static worldspawn geometry (`world_face_range()`) plus visible static brush submodels (`visible_brush_submodels()`, e.g. `func_wall`, skipping `trigger_*`/`func_fog`/`func_particle`/`func_door*` and `SURF_NODRAW`/`SURF_SKY`) into a GPU vertex/index buffer, triangulating each face's edge loop as a fan. `build_textured_mesh` shelf-packs all baked RGB BSP lightmaps (world, static submodels, and doors) into a shared linear `Rgba8Unorm` lightmap atlas (falling back to directional per-vertex lighting on unlit faces), splits `func_door`/`func_door_rotating` submodels into `TexturedMesh::doors` (`DoorMesh`) for per-frame `Mat4` animation without rebuilding buffers, and tags `SURF_TRANS33`/`SURF_TRANS66` draw batches for a separate backface-culled translucent pass (while opaque faces discard 32-bit alpha cutouts at `a < 0.5`).
- `parse_doors`/`update_doors`/`DoorState` drive Quake II `func_door` (sliding via `angle`/`lip`/`speed`/`wait`) and `func_door_rotating` (hinged via `origin`/`distance`/`spawnflags`) open/close state machines with paired `"team"` double-door linking, producing both render delta transforms (`DoorState::transform`) and live collision hull offsets (`DoorState::current_collision_offset` for sliding doors; rotating doors collide via exact oriented traces (`DoorState::local_trace` + `BspFile::trace_box_oriented` in `trace_combined`)).
- `build_model_mesh` / `build_model_meshes` / `build_model_meshes_with_mda_morphs` build `.md2` (and `.mda`-morphed) frames across per-skin surface groups; `build_ctc_meshes` / `build_ctc_meshes_at_frame` / `build_ctc_textured_mesh` skin a `CtcModel` at a given keyframe via `CtcModel::skin_frame` and split it into per-skin-group meshes.
- `load_textures_for_bsp`/`evaluate_atd_texture`/`load_skybox_for_bsp`/`load_md2_skin`/`load_md2_skins`/`load_mda_skins`/`load_ctc_skins` resolve texture/skin/skybox references into real files inside `TEXTURES.dat`/`GRAPHICS.dat`/`MODELS.dat` (forward-slash → backslash, case-insensitive, try `.tga`/`.png`/`.bmp`, falling back to `.atd` procedural/animated evaluation for map textures; 6-face cubemap skyboxes live at `GRAPHICS.dat :: sky\<name>{rt,lf,bk,ft,up,dn}.*`; `.ctc` skins fall back to shortest matching basename across `MODELS.dat` for cross-directory references like `grumpos\boots.ctc` -> `boots\boots1.png`) and decode them.
- `load_map_entities` + `entity_transform` resolve all `.md2`, `.mda`, and `.ctc` entities in a BSP via `anox-entity` and `anox-mda` skin profiles into `SceneModel` instances (respecting `origin`, Quake II `angle`/`angles`, `scale`, and additive `rgb` lighting bias), caching shared meshes and textures.
- `place_on_floor` — an `.md2`'s local mesh pivot is not guaranteed to be at its own base; this aligns a model's lowest vertex to a target origin instead of translating its raw pivot there (confirmed necessary: a bare translation buried a real model underground, invisible behind the floor's depth buffer).
- `find_vantage(bsp, target, min_distance)` — finds a camera eye position near `target` that's genuinely open space (via `BspFile::leaf_at`) with a clear sightline back to it, biased toward at least `min_distance` away so the object being framed isn't bigger than the gap to the nearest wall. A blind fixed-offset camera is not reliable — it has landed inside solid geometry in practice.
- `render_headless`/`render_headless_textured`/`render_headless_scene`/`render_headless_models`/`render_headless_models_with_sky`/`render_headless_models_with_sky_and_doors`/`render_headless_models_with_sky_doors_and_particles`/`render_headless_models_with_sky_doors_particles_and_ui` (and `try_`-prefixed non-panicking variants) render to an off-screen texture and read back RGBA8 — no window/surface/`winit` involved. `build_particle_batches` + `load_particle_texture` / `default_particle_texture` turn `anox-apd` `ParticleInstance`s into depth-tested additive (`GL_SRC_ALPHA, GL_ONE`) and alpha-blended billboard batches; `UiQuad`/`UiBatch`/`decode_pcx_texture`/`build_text_quads` composite 2D HUD, `.pcx` fonts/icons, and APE dialogue overlays in Pass 5. `LiveRenderer` (`render` / `render_with_doors` / `set_particles` / `set_ui` / `set_model_transform` / `set_model_tint` / `update_model_vertices` / `size`) drives a live `wgpu::Surface` with per-face PVS culling, backface culling, live Pass 4 `.apd` particles, dynamic per-model transforms/tints/vertex streaming, and persistent Pass 5 2D HUD overlays.

`crates/anox-render/examples/render_headless.rs` is the off-screen screenshot entry point (bare `.bsp`, textured/populated map, isolated `.md2`/`.ctc`/`.mda` via `--model-only`, `--place <model@x,y,z,yaw[,morph[,frame]]>`, `--attach <model@parent_tag:child_tag[,frame]>`, `--particle <apd@x,y,z[,t]>`, `--hud-demo`, `--frame N`, `--closeup`, `--eye`, `--look-at`).

### anox-game — playable engine runtime

`anox-game` (`cargo run -p anox-game -- ...` or `cargo run -p anox-game --example interactive -- ...`) integrates `anox-render::LiveRenderer` with all gameplay systems: real Quake-style walking physics (`BspFile::trace_box`, `step_physics`, gravity, slide-move, Quake II step-up, solid animated doors, `trigger_changelevel` map loading), live `anox-sound` BGM/SFX audio (`F9` mute), live `playerparty.gdb` HUD + proximity `E`-to-talk NPC interaction (`GAMEFLOW.dat` `.ape` dialogue) + `Tab`/`M` 5-tab Fatima Life Cursor pause menu (Party/Quests/MysTech/Items from `OBJECTS.dat`, Glossary from `GAMEFLOW.dat :: fatima\glossary*.txt`), persistent `PartyInventory` (`PARTY_ROSTER` party swapping, `battle_drop` loot, `EquippedMystech`), `QuestLog`, live APE engine-effect execution (`process_ape_effects`: retail shops buy/sell at real `OBJECTS.dat` prices, `map`/`battlestart` console commands, console cvar/bind/alias/gamevar/invoke/loadgame/savegame execution with walking-loop receivers for `fov`/speed/mouse-sens/noclip/`gl_fog` fog/`bbox` player box/battle verbs (`battlewin`/`resetbattle`)/render toggles (`r_drawentities`/`gl_cleartoblack`)/camera modes (`caminit`/`camkill`/`cam_anoxmariomode` with firstperson/cylcam bounds + Mario orbit follow-cam with party-follow trail rendering)/`showbattlegrid` tactical grid overlay/`gl_cursortrail` ghost-cursor trail, Cordicam photo mode (`photo_toggle`/`photo_findentity` evidence captures to `photos/anoxsaveshot<N>.tga`), free-form Hex Core custom-device assembly (multi-function hosts, node fills, CobaltCrawler wildcards, persisted structured customs), queued `playscene`/`chainscripts` cutscenes, background ambient scripts, audio/party/door-target/`np` particle verbs), `SaveGame` (`[F5]`/`[F7]`/`--load`; intro cutscenes play once per playthrough via the persisted seen-set), playable turn-based tactical battle mode (`--battle <bed>` / `--battle-demo` and auto-triggered `monster_*` encounters), live Cinemachronox cutscene director (`--cine <script.s>` / `--cine-demo` and auto-triggered `<map>_intro.s` cutscenes, including live 30-FPS `.lip` → `.ctc` 3D lip-sync and voiced `.mp3` dialogue), live audio engine & spectrum jukebox (`--audio-demo`), `--noclip` free-fly, `--flythrough`, `--door-demo`, `--dialogue-demo`, `--menu-demo`, `--save-demo`, `--encounter-demo`, `--loot-demo`, `--mystech-demo`, `--intro-demo`, `--progress-demo`, and `--shop-demo`.

## Fixtures

Every crate below `anox-render` keeps a handful of real small files copied from the retail game under `tests/fixtures/`, gitignored (see `.gitignore` — copyrighted retail game assets are never committed). Each crate also has an `examples/validate.rs` that re-runs its confirmed invariants against a *live* full `anoxdata/` directory (or specific `.dat` file) — this is how every "confirmed against all N real files" claim in the module docs was actually established, and it's the first thing to re-run if a format assumption is ever in doubt.

## Format-reverse-engineering method

When tackling a new/undocumented format in this codebase, the established discipline (don't deviate from it) is:
1. Hex-inspect real files by hand first; don't trust a guessed byte layout until it's checked arithmetically (offsets + lengths summing to the file size or staying in-bounds, counts × struct-size matching a gap between two known offsets).
2. Search for embedded ASCII strings (filenames, bone names, texture paths) as a cross-reference anchor — this is what cracked `ADAT`'s directory table and found bone-name data inside `.ctc`.
3. Validate any confirmed hypothesis against the *entire* real corpus for that format, not one sample file — several real bugs in this codebase were single-file exceptions that a one-sample check would have missed (e.g. `anox-md2`'s one base-version-12 file with an 8-byte vertex record, `anox-ctc`'s one version-8 outlier).
4. Document what's confirmed and how, and equally document what's still unknown, in the crate's module doc. A precise "this field is opaque, here's what was ruled out" is the expected outcome for some fields — don't paper over gaps with a guess.
