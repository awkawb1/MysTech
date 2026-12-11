# MysTech

A from-scratch Rust reimplementation of the [Anachronox](https://en.wikipedia.org/wiki/Anachronox) (2001, Ion Storm) game engine.

Anachronox runs on a heavily modified id Tech 2 (Quake II) engine. Some of its file formats turned out to be byte-identical to vanilla Quake II; others are wholly proprietary and have no public documentation at all. Every format in this repo was reverse-engineered directly from the retail game data - hex-inspecting real files, cross-referencing embedded strings, and validating every hypothesis against the *entire* real asset corpus, not just a handful of samples - and is documented precisely (including what's still unknown) in each crate's `src/lib.rs`.

This does not include, require distributing, or redistribute any of Anachronox's copyrighted game data. You need your own legitimate copy of the game to run anything in this repo against real assets.

## Status

| Crate | What it reads | Status |
| --- | --- | --- |
| `anox-adat` | `ADAT` archive container (`*.dat` files under `anoxdata/`) | Fully reverse-engineered, validated against all 10 real archives (18,645 entries) |
| `anox-bsp` | `.bsp` maps (`MAPS.dat`) | Confirmed byte-identical to vanilla id Tech 2 `IBSP` v38 (including RGB8 lightmaps and `SURF_*` flags), validated against all 98 real maps |
| `anox-md2` | `.md2` models (`MODELS.dat`) | Fully decoded (96-byte extended header, packed version/flags, `u8×3` / `11-10-11` bitpacked `u32` / `u16×3` vertex precision, per-skin `glcmds` surface groups with exact float UVs across 349 multi-skin models / 2,812 groups, and 3,656 12-byte tagged-surface attachment records + `TagFrame` transforms), validated against all 1,953 real models |
| `anox-mda` | `.mda` model-attachment/skin-profile scripts (`MODELS.dat`) | Fully parsed, including armor decoding and structured `$ANIP` (53/53), `$BONE` per-frame `HEAD` basis (50/50, from `headtri` triangle indices), and `$MRPH` facial/lip-sync morph targets (49/49), validated against all 138 real files |
| `anox-entity` | `entity.dat` entity-to-model table (`MODELS.dat`) | Fully parsed (2,089 classname-to-model/defaults definitions), validated against retail `MODELS.dat` |
| `anox-gdb` | `.gdb` RPG object database (`OBJECTS.dat`) | Fully parsed (`#object`/`#quest`/`#monster`/`#level`/`#mystech`/`#npc`, typed `string`/`int`/`float`/`file` fields, Windows-1252, `//` + `/* */` comments, `GdbDatabase` indexing) plus structured `#monster` `battle_drop` money/item reward tables (`DropEntry`) and `#mystech` attack-device classification (`mystech_element`/`mystech_tier`, 40/40 real devices across 8 elemental families × 5 power tiers), validated against all 107/107 real files (904 objects, 5,745 fields, 84/84 `battle_drop` strings) |
| `anox-script` | Cinemachronox `.s` cutscene/ambient scripts (`SCRIPTS.dat`) | Fully parsed (`v15`–`v18` blocks, actor track groups, `Global Cmd`/`FOV`/`Director`, all 6 node types, velocity-scaled cubic Hermite spline evaluation, plus `battle\codebattlesounds.s` command list), validated against all 1,617/1,617 real files (566,558 paths, 211,722 nodes) |
| `anox-apd` | `APD1` (`.apd`) particle definitions (`PARTICLES.dat`) | Fully parsed (all 23 keys, C-style octal/hex/dec ints, additive vs. alpha blend modes, `gennorm` orientations, millisecond keyframe curves) plus deterministic emitter simulation, validated against all 855/855 real `APD1` files (1,475 generators) |
| `anox-sound` | `.lip` lip-sync tracks, `.scn` dialogue descriptors, `.wav`/`.mp3` audio & live mixer (`SOUND.dat`, `MUSIC/`, `SOUND/`) | Fully decoded + live 44.1 kHz stereo software `AudioMixer` & non-blocking `AudioOutput` (`pw-cat`/`pacat`/`aplay`/silent): validated against all 682 `.lip`, 943 `.scn`, 1,935 `.wav` (4,095.8s), and 1,106 `.mp3` (18,720.1s) real retail files (100%) |
| `anox-battle` | `.bed` tactical battle encounters & `ai\*.txt` combat AI (`BATTLE.dat`) | Fully parsed (arena camera managers, `info_battle_posp` tactical node graphs & `alisttext` edges, monster spawns, recursive nested AI condition/action trees), validated against all 187 `.bed`/`.bed_old` and 93 AI `.txt` files (plus `anox-ape` validated against all 38/38 `BATTLE.dat` `.ape` scripts) |
| `anox-gfx` | ZSoft `.pcx` UI/font images & `IDS2` `.sp2` sprites (`GRAPHICS.dat`, `GAMEFLOW.dat`, `SPRITES.dat`) | Fully decoded (8-bit indexed with optional index-255 color-key transparency, 24-bit planar RGB, `IDS2` v2 `.sp2` sprites with trailing 80-byte padding, 16×16 `FontGrid` bitmap font UVs), validated against all 828/828 `.pcx` and 5/5 `.sp2` real files |
| `anox-atd` | `.atd` procedural-texture definitions (`MODELS.dat`, `TEXTURES.dat`, `GAMEFLOW.dat`, `GRAPHICS.dat`) | Fully parsed (including `//` comments), validated against all 195 real files across all 4 archives |
| `anox-ctc` | `SMDL` (`.ctc`) character/effect models (`MODELS.dat`) | Geometry, multi-skin groups, primary skeleton + inverse bind matrices, `STGW` weights, LightWave HPB keyframe skinning, named animation sequences with adjacent-keyframe interpolation, and facial morph blending (in bind space, before skinning) decoded and validated against all 140 real `version == 11` files |
| `anox-ape` | `.ape` dialogue/scripts & `.txt` gameflow docs/glossaries (`GAMEFLOW.dat`, `BATTLE.dat`) | Reverse-engineered from scratch (no public spec): universal length-prefixed string encoding + dialogue-line grouping (validated 137 `GAMEFLOW.dat` + 38 `BATTLE.dat` = 175/175 `.ape`) plus Windows-1252 `.txt` and Fatima `@ Term.` glossary decoding (validated 50/50 `GAMEFLOW.dat` `.txt` / 88 lore entries); also decodes real `add_quest`/`complete_quest`/`cancel_quest`/`is_quest_done` quest-script commands (891 occurrences, 92.5% naming a real `quest.gdb` entry) and confirms 96/137 (70%) real `.ape` files are per-map scripts sharing their base name with a real `.bsp` map |
| `anox-render` | n/a - renders the above | Headless and live wgpu renderer (lightmapped static world + visible brush submodels + animated door transforms, 6-face cubemap skyboxes, `.atd` procedural/animated textures, alpha cutout & translucent glass, populated `.md2`/`.mda`/`.ctc` map scenes, skeletally skinned `.ctc` characters, additive & alpha-blended `.apd` billboard particle emitters, 2D screen-space HUD/font/dialogue overlays, and `LiveRenderer` with BSP PVS-culled draw calls, backface culling, live Pass 4 `.apd` particles, dynamic per-model transforms/tints/GPU vertex updates, and persistent Pass 5 2D HUD overlays) |
| `anox-game` | n/a - playable runtime | Playable Anachronox engine runtime (`winit` + `anox-render::LiveRenderer` + `anox-sound` MP3/WAV audio mixer) with real Quake-style walking physics by default (`BspFile::trace_box` swept-box collision, gravity, slide-move wall sliding, Quake II step-up for stairs/door sills, jumping, proximity-triggered solid `func_door`/`func_door_rotating` open/close animation with paired `"team"` double doors, `trigger_changelevel` map transitions, live `playerparty.gdb` party HUD, proximity `E`-to-talk NPC interaction stepping through live `GAMEFLOW.dat` `.ape` dialogue, `[Tab]`/`[M]` 5-tab Fatima Life Cursor pause menu, live BGM/SFX with `[F9]` mute, auto-triggered battle encounters and auto-triggered Cinemachronox intro cutscenes on map entry via `cine_intro_for_map`'s real `<map>_intro.s` naming convention, a Fatima Party tab swapping any of all 7 real `playerparty.gdb` members into battle, persistent `battle_drop` inventory & equipped `#mystech` devices, `[F5]`/`[F7]`/`--load` save/load, and a live `QuestLog` tracker), `--battle` playable turn-based tactical combat (`BATTLE.dat` `.bed` + `ai\*.txt` + `OBJECTS.dat` `#monster` + live `.apd` MysTech VFX), `--cine` live Cinemachronox `.s` cutscene director (`SCRIPTS.dat` splines/camera/FOV + `SOUND.dat` 30-FPS `.lip` → `.ctc` 3D mouth morphing + live voiced `.mp3` dialogue), `--audio-demo` live MP3/WAV mixer & spectrum jukebox, or `--noclip` free-fly |

See `GOALS.md` for the roadmap and milestone tracker, `AGENTS.md` for architecture details, and `MEMORY.md` for known bugs, open questions, and design decisions.

## Screenshots

Renders produced by `anox-render` and `anox-game` from real retail game data (`zordos.bsp`), in milestone order:

| | |
| --- | --- |
| ![Untextured map geometry](screenshots/01-zordos-flat-shaded.png) | ![Textured map geometry](screenshots/02-zordos-textured.png) |
| Untextured, flat-shaded map geometry | Real decoded textures applied |
| ![Isolated model render](screenshots/03-barrel-model-isolated.png) | ![Model placed in scene](screenshots/04-zordos-with-model-in-scene.png) |
| A `.md2` prop model rendered on its own | The same model placed in the map at a real `info_player_start` entity origin (flat-lit, before filtering trigger submodels) |
| ![Lightmapped interior scene](screenshots/05-zordos-lightmapped.png) | ![Populated interior scene](screenshots/06-zordos-populated.png) |
| Baked RGB BSP lightmaps + worldspawn/surface filtering (real neon lighting, trigger wall removed) | Full populated map scene: 71 entities resolved via `entity.dat`/`.mda` + `11-10-11` MD2 vertex precision + alpha cutout & translucent display glass |
| ![Skinned CTC characters in scene](screenshots/07-ctc-characters-in-scene.png) | ![OneGate skybox, submodels, and ATD textures](screenshots/08-onegate-skybox-submodels-atd.png) |
| Skeletally skinned `.ctc` (`SMDL`) party characters (Stiletto, Sly Boots, Grumpos) rendered inside populated Zordo's Gun Shop | OneGate Shuttle Station (`onegatestn.bsp`): 6-face cubemap skybox (`GRAPHICS.dat`), 78 visible brush submodels, and `.atd` animated/procedural textures (`ANACHRONOX TOURS`, `POOPER`, `myst_proc1`) |
| ![CTC animation playback and morph blending](screenshots/09-ctc-animation-playback-and-morph.png) | ![Interactive viewer overview](screenshots/10-interactive-viewer-overview.png) |
| Sly Boots mid-`talk_a` animation (adjacent-keyframe interpolation) with the `1_Mouth_A` facial morph blended in | Live interactive viewer, free-fly camera, real `winit` window + PVS-culled draw calls |
| ![Interactive viewer in Zordo's Gun Shop](screenshots/10-interactive-viewer-gunshop.png) | |
| Same live session, different room (fewer PVS-visible faces drawn here) - both frames captured via `--flythrough`'s scripted waypoints, not a static camera | |
| ![Real walking physics, dark corridor](screenshots/11-walking-physics-corridor.png) | ![Real walking physics, Zordo's Gun Shop](screenshots/11-walking-physics-gunshop.png) |
| Real Quake-style walking physics (gravity + `trace_box` swept-box collision), not a scripted camera - reached by walking toward real entity origins | Same walking-physics session, a different room reached by actually navigating there |
| ![Paired double blast door closed](screenshots/12-door-closed.png) | ![Paired double blast door open](screenshots/12-door-open.png) |
| Proximity-triggered solid doors (`ballotine.bsp` `POOL 2` paired `"team"` double blast doors): sealed shut and blocking swept player collision | Exact same viewpoint after walking into proximity: both halves smoothly slide apart into the walls, allowing the player to walk straight through into the vaulted tunnel beyond |
| ![APD1 particle emitters in populated scene](screenshots/13-particles-in-scene.png) | ![2D HUD, PCX font, and APE dialogue overlay](screenshots/14-hud-dialogue-overlay.png) |
| Real `PARTICLES.dat` `.apd` emitters (`fatima_appear.apd`, `343\blue_mystech.apd`, `343\intro_jet_yellowbig.apd`, `jake\cineend\bob_spawn_explosion_purple.apd`) rendered with additive & alpha billboard pipelines and depth occlusion alongside Sly Boots and Stiletto inside populated Zordo's Gun Shop | 2D HUD & live dialogue overlay: real `GRAPHICS.dat` party plaques (`.tga`), `.pcx` icons & 16×16 bitmap font (`fonts\anox12new.pcx` via `anox-gfx`), floating Fatima/MysTech HUD bar, and live dialogue parsed from `GAMEFLOW.dat :: zordos.ape` (`anox-ape`) composited over the 3D scene |
| ![Interactive live window HUD and NPC dialogue](screenshots/15-interactive-npc-dialogue.png) | ![Playable tactical turn-based battle arena](screenshots/16-tactical-battle-arena.png) |
| Live interactive windowed viewer (`examples/interactive.rs` `--dialogue-demo`): walking up to Zordo's counter triggers live `GAMEFLOW.dat :: zordos.ape` dialogue (`[E] NEXT (1/7)` / `[ESC] CLOSE`) alongside the persistent `OBJECTS.dat :: playerparty.gdb` party HUD and `GRAPHICS.dat` plaques/icons/toolbar rendered by `LiveRenderer` | Live tactical turn-based battle (`examples/interactive.rs` `--battle` / `--battle-demo` on `bricksd.bsp` + `BATTLE.dat :: bricksd1.bed`): skinned `.ctc` party (`BOOTS`, `STILETTO`, `GRUMPOS`) facing two `OBJECTS.dat` Gorian Drug Runners (`ai\Gorian_Drug_Runner.txt`) with live ATB gauges, tactical `alisttext` node movement, and real-time `PARTICLES.dat` Blue MysTech VFX (`LiveRenderer::set_particles`) |
| ![Cinemachronox cutscene director balcony flyby](screenshots/17-cinemachronox-balcony.png) | ![Cinemachronox cutscene close-up with live 3D lip-sync](screenshots/17-cinemachronox-lipsync.png) |
| Live Cinemachronox cutscene director (`examples/interactive.rs` `--cine` / `--cine-demo` playing `SCRIPTS.dat :: bricksd_intro.s` on `bricksd.bsp` at `t=3.5s`): `The Director` camera & `Focus` Hermite splines framing the flying hovercar (`ob_car2a`), armored guard, and 12 dynamically spawned `.ctc`/`.mda`/`.md2` actors with live `.apd` particle emitters | Same live `bricksd_intro.s` cutscene at `t=33.35s`: `Camera 1` closes in on Sly Boots as `playdialogue=dialog/boots/boots_scene4_l1.scn` drives Boots's actual 3D `.ctc` mouth vertices (`1_Mouth_A`) in real time from `SOUND.dat :: boots_scene4_l1.lip` via `LiveRenderer::update_model_vertices` |
| ![MDA HEAD bone facial morphs and ATD eye compositing](screenshots/18-mda-head-morphs.png) | ![Interactive Fatima Life Cursor 5-tab pause menu](screenshots/19-fatima-pause-menu.png) |
| `.mda` `headtri` + `$BONE` + `$MRPH` facial morphs and `.atd` `wait < 0` animated-eye compositing (`newface\boots\boots.mda` in populated Zordo's Gun Shop): neutral frame 0 (left), `mp08+ex04` speaking mouth + angry brow on frame 0 (center), and `mp09+ex02` tracking Boots's rotated head cleanly on gesture frame 81 (right) | Interactive 5-tab **Fatima Life Cursor** pause menu (`[Tab]` / `[M]` or `--menu-demo` over populated `zordos.bsp`): live browser for retail `OBJECTS.dat` Party (7), Quests (210), MysTech (56), Items (389), and `GAMEFLOW.dat` Fatima Glossary (57 lore entries) with `GRAPHICS.dat` Fatima icon, party plaques, and `fonts\anox12new.pcx` |
| ![Live 44.1 kHz stereo audio mixer and jukebox visualizer](screenshots/20-audio-mixer-jukebox.png) | |
| Live **Anachronox Audio Engine** (`anox-sound` + `examples/interactive.rs --audio-demo` over populated `zordos.bsp`): pure-Rust `symphonia` MP3 + RIFF/WAVE decoding (1,106 MP3 + 1,935 WAV validated), 44.1 kHz stereo multi-voice `AudioMixer` simultaneously mixing retail `MUSIC/MP3/SomthinNew.mp3` BGM and `SOUND/dialog/boots/mp3/boots_scene4_l1.mp3` (22 kHz resampled) with live 16-band spectrum analyzer, oscilloscope waveform, stereo L/R VU meters, and non-blocking `pw-cat` output | |
| ![Save-game before](screenshots/21-save-before.png) | ![Save-game elsewhere](screenshots/21-save-elsewhere.png) |
| Save/load (`examples/interactive.rs` `[F5]`/`[F7]`/`--load`, verified via `--save-demo`): player stands in `zordos.bsp` and quicksaves | Player has since switched to a different real map (`onegatestn.bsp`, exactly like a live `trigger_changelevel` crossing would) |
| ![Save-game restored](screenshots/21-save-after-load.png) | |
| Quickload reads the save back, detects the map no longer matches, reloads `zordos.bsp`, and restores the exact saved eye position - pixel-identical to the first frame above (distance from original: `0.0000` units) | |
| ![Approaching a monster encounter trigger](screenshots/22-encounter-exploring.png) | ![Live tactical battle mid-fight](screenshots/22-encounter-battle.png) |
| Auto-triggered battle encounters (`examples/interactive.rs`, verified via `--encounter-demo`): walking real physics toward a real `monster_agoon` BSP entity in `bricksd.bsp` | Crossing the proximity trigger starts a real `BattleState` fight in place - Boots casts Blue MysTech on Ppaki, who goes down ("PPAKI KO") |
| ![Resumed exploration after the fight](screenshots/22-encounter-resumed.png) | |
| The fight resolves back to walking mode: combatant models are stripped from the scene, the `LiveRenderer` is rebuilt, and the player keeps exploring `bricksd.bsp` | |
| ![Fatima Items tab showing real battle loot](screenshots/23-loot-items-tab.png) | |
| Persistent party inventory (verified via `--loot-demo`): winning the `bricksd1.bed` encounter rolls its real `OBJECTS.dat` `battle_drop` reward table (`anox-gdb`'s new `DropEntry` parser) into actual owned state, shown live in the Fatima **Items** tab - `HEALGREASE PLUS x2` and `680 CREDITS` here, not the old static item catalog - and carried through `save_game`/`load_game` | |
| ![Fatima MysTech tab with a real owned device equipped](screenshots/24-mystech-equipped.png) | ![Live battle casting the equipped MysTech device](screenshots/24-mystech-battle.png) |
| MysTech as a real gameplay mechanic (verified via `--mystech-demo`): the Fatima **MysTech** tab now marks owned/equipped real `OBJECTS.dat` `#mystech` devices (`anox-gdb`'s new `mystech_element`/`mystech_tier` classifiers) - `FREEZECUBIST [EQUIPPED]` here, pressed via `[ENTER] EQUIP OWNED` | The `[2] MYSTECH` battle command now reads the real equipped device instead of a hardcoded always-Blue-MysTech cast - Boots uses `FREEZECUBIST (FREEZE)` for `200 DMG` (its real `buy_value`-derived damage), instantly downing Gorian Drug Runner #1 |
| ![Auto-triggered intro cutscene playing](screenshots/25-intro-cutscene.png) | ![Resumed exploration after the cutscene ends](screenshots/25-intro-resumed.png) |
| Auto-triggered intro cutscenes (verified via `--intro-demo`): entering `bricksd.bsp` now auto-plays its real `SCRIPTS.dat :: bricksd_intro.s` Cinemachronox script (found by `cine_intro_for_map`'s real `<map>_intro.s` naming convention) with zero explicit `--cine` script name, reusing the exact same `cine_render`/`cine_trigger_voices` logic `--cine`/`--cine-demo` already use | Once the 36.3s cutscene ends, its 12 spawned actor models are stripped back off the scene, the `LiveRenderer` is rebuilt, and control returns to normal walking - the cinematic letterbox/HUD is gone and the real party HUD (Boots/Stiletto/Grumpos) is back |
| ![Fatima Party tab with Dr. Rho Bowman swapped in](screenshots/26-party-swapped.png) | ![Live battle fielding the swapped-in party](screenshots/26-party-battle.png) |
| Active-party swapping (verified via `--progress-demo`): the Fatima **Party** tab now browses all 7 real `OBJECTS.dat :: playerparty.gdb` members (not just Boots/Stiletto/Grumpos) and swaps any of them into battle via `[ENTER] SWAP INTO PARTY` - Dr. Rho Bowman `[ACTIVE]` here, Grumpos dropped | The swap is real, not just inventory state: Rho is actually fielded in the live `bricksd1.bed` battle with his own dedicated `rho\rho.ctc` skeletal model and stats, fighting alongside Boots and Stiletto to a `VICTORY` |
| ![Fatima Quests tab without fabricated quest advancement](screenshots/26-quest-progress.png) | ![v15 MD2 multi-skin surface groups and tag-attached weapon](screenshots/27-md2-multiskin-and-tags.png) |
| Quest-trigger safeguard (`--progress-demo`): the Fatima **Quests** tab still shows the real `quest.gdb` catalog, but loading dialogue-heavy `bricksd.bsp` and winning an unrelated battle no longer fabricate `HAVE SOCK FOR EDDIE [DONE]` / `GO TO WHACKMASTER [ACTIVE]`. `anox-ape` now decodes choice flow IDs and switch ownership; exact nested switch and boolean-condition execution remains open, so those dialogue-driven commands wait rather than firing by map/file order (see `MEMORY.md`) | v15 `.md2` multi-skin surface groups & tagged-surface weapon attachment (`anox-md2` + `anox-viewer`): decoded the 96-byte extended MD2 header, per-skin `glcmds` strip counts with full-precision float UVs (349 multi-skin models, 2,812 surface groups), and 3,656 12-byte tagged-surface records across all 1,953/1,953 retail `.md2` models. Rendered in populated Zordo's Gun Shop: 2-skin Grumpos (`newface\grumpos\grumpos.mda`), 2-skin Stiletto (`newface\stiletto\stiletto.mda`, fixing both hair-on-body single-skin rendering and 32×32 coarse `texcoords` quantization), and 2-skin combat Sly Boots (`newface\boots\model\boots_com.md2`, frame 222 `atak5_b_066`) aiming his 2-skin `boots\gun_a.md2` pistol locked cleanly into his right hand via `Weap_A` <-> `glue_a` (`TagFrame::attach_transform`) |

## Building

Rust isn't required to be preinstalled - a Nix flake provides the toolchain and the runtime bits `anox-render` and `anox-game` need for GPU rendering:

```sh
nix develop
cargo build --workspace
cargo test --workspace
```

Without Nix, any recent stable Rust toolchain works for the format-reading crates (`anox-adat`, `anox-bsp`, `anox-md2`, `anox-mda`, `anox-entity`, `anox-gdb`, `anox-script`, `anox-apd`, `anox-sound`, `anox-battle`, `anox-gfx`, `anox-atd`, `anox-ape`, `anox-ctc`); `anox-render` and `anox-game` additionally need a working Vulkan installation.

## Trying it against real game data

Every crate's tests run offline against small fixture files, but each one also has an `examples/validate.rs` that re-checks its format assumptions against your own full `anoxdata/` directory:

```sh
cargo run --release --example validate -p anox-adat -- /path/to/anoxdata
cargo run --release --example validate -p anox-bsp -- /path/to/anoxdata/MAPS.dat
```

`anox-render`'s headless example can render a real map with a single model or populate every entity in the map from `MODELS.dat :: entity.dat`:

```sh
cargo run --release --example render_headless -p anox-render -- \
  --data-dir /path/to/anoxdata --map zordos.bsp --populate --closeup --out render.png
```

Or launch `anox-game` to walk around a real map in a live window with real Quake-style physics, live BGM/SFX audio (`F9` to mute), and live HUD/NPC dialogue by default (WASD + mouse-look, Space to jump, `E` to talk to nearby NPCs & advance live `.ape` dialogue, `Tab`/`M` to open the 5-tab Fatima Life Cursor pause menu for Party/Quests/MysTech/Items/Glossary, Escape to close overlays / quit; pass `--battle <encounter.bed>` or `--battle-demo` for live turn-based tactical combat `[1]` Attack / `[2]` MysTech / `[3]` Move / `[4]` Heal / `[Tab]` Target; `--cine <script.s>` or `--cine-demo` for live Cinemachronox cutscene playback `[Space]` Pause / `[Left]/[Right]` Scrub / `[R]` Restart with live 3D `.lip` lip-sync and voiced `.mp3` dialogue; `--audio-demo` for the live MP3/WAV mixer & spectrum jukebox; `--noclip` for the old collision-free free-fly camera; `--flythrough` for real walking-physics waypoints with whisker obstacle avoidance; `--door-demo` / `--dialogue-demo` / `--menu-demo` for automated verification):

```sh
cargo run --release -p anox-game -- \
  --data-dir /path/to/anoxdata --map zordos.bsp --populate
```
