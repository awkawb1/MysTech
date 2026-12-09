# GOALS.md

Roadmap and milestone tracker for **MysTech** (a from-scratch Rust reimplementation of the Anachronox engine).

Every format milestone is only considered complete once validated against the **entire** retail corpus (`examples/validate.rs`), and every visual/renderer milestone once verified by inspecting a rendered PNG and saving a numbered screenshot under `screenshots/` (linked in `README.md`).

See `AGENTS.md` for architecture/conventions and `MEMORY.md` for detailed working notes, known bugs, and open reverse-engineering leads.

---

## Completed Milestones

### Archive & Core Format Readers
- [x] **`anox-adat`** — `ADAT` container format reverse-engineered and validated against all 10 retail archives (18,645 entries; zlib + stored-raw passthrough).
- [x] **`anox-bsp` (geometry & entities)** — `IBSP` v38 confirmed byte-identical to vanilla Quake II across all 98 retail maps (`MAPS.dat`); BSP tree point solidity (`leaf_at`), worldspawn vs. submodel separation (`world_face_range`), and `ENTITIES` parsing.
- [x] **`anox-bsp` (lightmaps & surface flags)** — `LIGHTING` lump (16-luxel RGB8) and `SURF_*` flags (`SURF_SKY`/`SURF_WARP`/`SURF_NODRAW`) decoded and validated across all 98/98 retail maps.
- [x] **`anox-md2`** — Non-vanilla packed version/flags + vertex precision formats (`flags == 0`: `u8×3`, `flags == 1`: 11-10-11 bitpacked `u32`, `flags == 2`: `u16×3`) + arithmetic per-vertex record sizing decoded and validated against all 1,953 retail `.md2` models (`MODELS.dat`).
- [x] **`anox-entity`** — `MODELS.dat :: entity.dat` entity classname-to-model/defaults definitions parsed and validated against all 2,089 retail entries.
- [x] **`anox-mda`** — Attachment/skin-profile scripts + custom armor blob encoding decoded and validated against all 138 retail `.mda` files (`MODELS.dat`).
- [x] **`anox-atd`** — Procedural/animated texture definitions (`animation`, `whitenoise`, `interform`; both `#` and `//` comments) parsed and validated against all **195/195** retail `.atd` files across `MODELS.dat` (88), `TEXTURES.dat` (53), `GAMEFLOW.dat` (44), and `GRAPHICS.dat` (10).
- [x] **`anox-ape`** — `.ape` dialogue/script format reverse-engineered from scratch (no public spec, unlike `anox-bsp`/`anox-md2`'s Quake II lineage): confirmed 8-byte header (`magic=317`, constant `-1`) and a universal length-prefixed string encoding (`u32` byte count including a trailing NUL, Windows-1252 body) that accounts for 6-69% of every real file's bytes with zero exceptions across all **137/137** retail `.ape` files in `GAMEFLOW.dat` (259,360 strings total). Exposes a best-effort `dialogue_lines()` grouping (speaker, text, `"left"`/`"right"` portrait side, gesture/style tags, picture reference, player choices — 6,489 extracted across the corpus); the ~48-byte repeating binary sub-records between tag strings (likely camera/timing data) were not decoded. `.pcx` images and `.txt` files in the same archive, and `.ape` files in `BATTLE.dat`, are out of scope for this pass — see "Remaining Retail Asset Formats".
- [x] **`anox-ctc` (`SMDL` geometry, skinning & morphs)** — `SMDL` v11 fully decoded for rendering across all 140/140 retail `.ctc` files (`MODELS.dat`): bind-pose vertices/normals, 4-byte-padded triangle indices, per-corner UVs, per-skin triangle groups (`skin_tri_counts` + `skin_groups`), primary skeleton hierarchy + inverse bind matrices (`block_164`), `STGW` per-vertex blend-skinning weights, animation headers, LightWave HPB keyframe tracks + linear blend skinning (`skin_frame`), facial/lip-sync morph targets, and optional per-corner vertex colors.

### Renderer (`anox-viewer`)
- [x] **Milestone 01 (`screenshots/01-zordos-flat-shaded.png`)** — Headless wgpu flat-shaded BSP geometry render.
- [x] **Milestone 02 (`screenshots/02-zordos-textured.png`)** — Real decoded `TEXTURES.dat` wall/floor textures applied to BSP geometry.
- [x] **Milestone 03 (`screenshots/03-barrel-model-isolated.png`)** — Isolated `.md2` prop model + skin rendering.
- [x] **Milestone 04 (`screenshots/04-zordos-with-model-in-scene.png`)** — `.md2` model placed inside a BSP room at a real entity origin (`place_on_floor` + BSP-verified `find_vantage` camera).
- [x] **Milestone 05 (`screenshots/05-zordos-lightmapped.png`)** — Shelf-packed linear RGB BSP lightmap atlas + worldspawn/surface filtering (removes invisible `trigger`/`clip`/`SURF_NODRAW` walls).
- [x] **Milestone 06 (`screenshots/06-zordos-populated.png`)** — Full populated map scene: resolves all map entities via `anox-entity` + `anox-mda` skin profiles (respecting `origin`, `angle`/`angles`, `scale`, `rgb` tinting) plus alpha cutout (`c.a < 0.5`) and `SURF_TRANS33`/`SURF_TRANS66` translucent glass rendering (71 entities rendered in Zordo's Gun Shop).
- [x] **Milestone 07 (`screenshots/07-ctc-characters-in-scene.png`)** — Decoded `SMDL` (`.ctc`) geometry, multi-skin groups, skeleton hierarchy, and LightWave HPB linear blend skinning; rendered Anachronox's main party (Sly Boots, Stiletto Anyway, Grumpos Matavastros) in-pose inside populated Zordo's Gun Shop (and verified Dr. Rho Bowman, Boots, Grumpos, and Stiletto in isolation).
- [x] **Milestone 08 (`screenshots/08-onegate-skybox-submodels-atd.png`)** — Visible brush submodels (`func_wall`, `func_door`, `func_door_rotating`, etc. with real lightmaps and entity origins), 6-face cubemap skyboxes (`GRAPHICS.dat :: sky\<name>{rt,lf,bk,ft,up,dn}.*`, 68/68 maps resolved), and `.atd` procedural/animated map textures (`animation`, `interform`, `whitenoise`) rendered together in OneGate Shuttle Station (`onegatestn.bsp`).
- [x] **Milestone 09 (`screenshots/09-ctc-animation-playback-and-morph.png`)** — `.ctc` multi-frame animation sequence playback and facial morph blending: `block_g.flags` confirmed as each sequence's 1-based absolute start keyframe index (`AnimationSeq::keyframe_range`, 1369/1374 real sequences across all 140 retail files), adjacent-keyframe interpolation (`skin_frame_interpolated`/`skin_at_sequence_time`, wrap-safe HPB angle lerp), and morph-target blending performed correctly in bind/rest space *before* skinning (`skin_at_sequence_time_morphed` - blending post-skin, the first implementation, mixes incompatible coordinate spaces and visibly breaks geometry). Rendered Sly Boots (`grumpos\boots.ctc`) mid-`talk_a` animation with the `1_Mouth_A` morph blended in, both in isolation and placed in Zordo's Gun Shop.
- [x] **Milestone 10 (`screenshots/10-interactive-viewer-overview.png`, `screenshots/10-interactive-viewer-gunshop.png`)** — Interactive windowed viewer: `BspFile::pvs()` decodes the `VISIBILITY` lump as the standard id Tech 2 `dvis_t` + RLE cluster bitmask (validated against all 98 retail maps - every cluster sees itself, every leaf's cluster is in range). A real `winit` + live `wgpu::Surface` window (`examples/interactive.rs`, `anox_viewer::LiveRenderer`) renders a populated map in real time with WASD + mouse-look free-fly/noclip controls, PVS-culled per-face draw calls (`BspFile::leaf_at` finds the camera's cluster each frame; faces outside its PVS set are skipped - confirmed varying 1107-1570 of 1753 `zordos.bsp` faces drawn depending on room), and backface culling enabled for interior viewpoints with no winding/hole issues found. A `--flythrough` mode scripts the camera between real entity origins (farthest-point-sampled so they land in different rooms) and saves a screenshot per waypoint for verification without a human at the keyboard - this is how the milestone screenshots were produced, confirming the real window/surface path (not just the existing headless path) actually renders correctly on this machine.

---

## Near-Term Goals (Next Up)

### Character Models & Animation
- [ ] **`.mda` head attachment** — `headtri`'s purpose is still unconfirmed. One real lead (a `"HEAD"`-tagged coordinate-frame-shaped record table inside `stiletto.mda`'s decoded `$BONE` blob) was investigated further but not resolved - see `anox-mda`'s module docs for exactly what was tried and ruled out (`headtri`'s own indices exceed `stiletto_dance.md2`'s vertex count, so they aren't even valid indices into the currently-resolved basemodel file). `.ctc` animation playback/morphs (the other half of the old combined goal) is now done - see Milestone 09.

---

## Medium-Term Goals

### Interactive Real-Time Viewer & Engine Foundations
- [ ] **BSP collision & world navigation** — Trace rays/boxes against BSP brushes/nodes (`anox-bsp`), handle `func_door` / `trigger_changelevel` volumes, and support walking/map transitions. The interactive viewer (Milestone 10) is currently noclip (free-fly with no collision) - this is what would make it walkable.

### Remaining Retail Asset Formats
Inventory from full `anoxdata/` corpus (18,645 entries across 10 archives):
- [ ] **RPG / Game Database (`OBJECTS.dat` — 107 `.gdb` files)** — Reverse-engineer and parse Anachronox's RPG object database (items, quests, MyStech, battle skills, chests, and stats — distinct from `MODELS.dat :: entity.dat`).
- [ ] **Scripts (`SCRIPTS.dat` — 1,617 `.s` files)** — Reverse-engineer and parse Anachronox's scene/cinematic script format (`sequence` references from BSP entities).
- [ ] **Gameflow text/images (`GAMEFLOW.dat` — 50 `.txt`, `.pcx`/`.tga`/`.png`)** — `.ape` scripting/dialogue is done (`anox-ape`, see above); `.pcx` image decoding for UI/menus and the plain `.txt` files remain. Also unexplored: whether the 38 `.ape` files in `BATTLE.dat` share the same format.
- [ ] **Particles (`PARTICLES.dat` — 854 `.apd`, 141 `.png`)** — Parse `.apd` particle definitions and render particle emitters.
- [ ] **Sound & Lip-Sync (`SOUND.dat` — 1,932 `.wav`, 943 `.scn`, 682 `.lip`, 2 `.mp3`)** — Audio playback, `.scn` soundscapes, and `.lip` lip-sync tracks (paired with `.ctc` mouth morphs).
- [ ] **Battle data (`BATTLE.dat` — 185 `.bed`, 93 `.txt`, 38 `.ape`, 3 `.scc`)** — Parse battle encounter definitions and combat scripts.
- [ ] **UI / HUD / Sprites (`GRAPHICS.dat` — 1,391 entries incl. `.sp2`/`.pcx`, `SPRITES.dat` — 13 `.tga`)** — Decode HUD, fonts, and 2D overlays.

---

## Long-Term Goal

- [ ] **Playable Anachronox engine runtime** — Bring together map exploration, NPC interaction, APE dialogue/UI, cutscenes/cinematics, party management, inventory/MyStech, audio, save/load, and turn-based combat running directly against a user's retail `anoxdata/` install.
