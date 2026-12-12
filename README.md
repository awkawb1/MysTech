# MysTech

A from-scratch Rust reimplementation of the [Anachronox](https://en.wikipedia.org/wiki/Anachronox) (2001, Ion Storm) game engine.

Anachronox runs on a heavily modified id Tech 2 (Quake II) engine. Some of its file formats turned out to be byte-identical to vanilla Quake II; others are wholly proprietary and have no public documentation at all. Every format in this repo was reverse-engineered directly from the retail game data - hex-inspecting real files, cross-referencing embedded strings, and validating every hypothesis against the *entire* real asset corpus, not just a handful of samples - and is documented precisely (including what's still unknown) in each crate's `src/lib.rs`.

This does not include, require distributing, or redistribute any of Anachronox's copyrighted game data. You need your own legitimate copy of the game to run anything in this repo against real assets.

## Status

| Crate | What it reads | Status |
| --- | --- | --- |
| [`anox-adat`](crates/anox-adat/README.md) | `ADAT` archive container (`*.dat` files under `anoxdata/`) | Fully reverse-engineered, validated against all 10 real archives (18,645 entries) |
| [`anox-bsp`](crates/anox-bsp/README.md) | `.bsp` maps (`MAPS.dat`) | Confirmed byte-identical to vanilla id Tech 2 `IBSP` v38 (including RGB8 lightmaps and `SURF_*` flags), validated against all 98 real maps |
| [`anox-md2`](crates/anox-md2/README.md) | `.md2` models (`MODELS.dat`) | Fully decoded (96-byte extended header, packed version/flags, `u8×3` / `11-10-11` bitpacked `u32` / `u16×3` vertex precision, per-skin `glcmds` surface groups with exact float UVs across 349 multi-skin models / 2,812 groups, and 3,656 12-byte tagged-surface attachment records + `TagFrame` transforms), validated against all 1,953 real models |
| [`anox-mda`](crates/anox-mda/README.md) | `.mda` model-attachment/skin-profile scripts (`MODELS.dat`) | Fully parsed, including armor decoding and structured `$ANIP` (53/53), `$BONE` per-frame `HEAD` basis (50/50, from `headtri` triangle indices), and `$MRPH` facial/lip-sync morph targets (49/49), validated against all 138 real files |
| [`anox-entity`](crates/anox-entity/README.md) | `entity.dat` entity-to-model table (`MODELS.dat`) | Fully parsed (2,089 classname-to-model/defaults definitions), validated against retail `MODELS.dat` |
| [`anox-gdb`](crates/anox-gdb/README.md) | `.gdb` RPG object database (`OBJECTS.dat`) | Fully parsed (`#object`/`#quest`/`#monster`/`#level`/`#mystech`/`#npc`, typed `string`/`int`/`float`/`file` fields, Windows-1252, `//` + `/* */` comments, `GdbDatabase` indexing) plus structured `#monster` `battle_drop` money/item reward tables (`DropEntry`) and `#mystech` attack-device classification (`mystech_element`/`mystech_tier`, 40/40 real devices across 8 elemental families × 5 power tiers), validated against all 107/107 real files (904 objects, 5,745 fields, 84/84 `battle_drop` strings) |
| [`anox-script`](crates/anox-script/README.md) | Cinemachronox `.s` cutscene/ambient scripts (`SCRIPTS.dat`) | Fully parsed (`v15`–`v18` blocks, actor track groups, `Global Cmd`/`FOV`/`Director`, all 6 node types, velocity-scaled cubic Hermite spline evaluation, plus `battle\codebattlesounds.s` command list), validated against all 1,617/1,617 real files (566,558 paths, 211,722 nodes) |
| [`anox-apd`](crates/anox-apd/README.md) | `APD1` (`.apd`) particle definitions (`PARTICLES.dat`) | Fully parsed (all 23 keys, C-style octal/hex/dec ints, additive vs. alpha blend modes, `gennorm` orientations, millisecond keyframe curves) plus deterministic emitter simulation, validated against all 855/855 real `APD1` files (1,475 generators) |
| [`anox-sound`](crates/anox-sound/README.md) | `.lip` lip-sync tracks, `.scn` dialogue descriptors, `.wav`/`.mp3` audio & live mixer (`SOUND.dat`, `MUSIC/`, `SOUND/`) | Fully decoded + live 44.1 kHz stereo software `AudioMixer` & non-blocking `AudioOutput` (`pw-cat`/`pacat`/`aplay`/silent): validated against all 682 `.lip`, 943 `.scn`, 1,935 `.wav` (4,095.8s), and 1,106 `.mp3` (18,720.1s) real retail files (100%);plus native Microsoft DirectMusic support — `.sgt` segment / `.sty` style / `.dls` bank parsers with an offline renderer (sequence + groove/style expansion, DLS sample voices, segment loop regions) for original-CD music files, validated against spec-built synthetic fixtures (the GOG install ships no `.sgt` payloads, census re-verified by `validate.rs`: 0 files) |
| [`anox-battle`](crates/anox-battle/README.md) | `.bed` tactical battle encounters & `ai\*.txt` combat AI (`BATTLE.dat`) | Fully parsed (arena camera managers, `info_battle_posp` tactical node graphs & `alisttext` edges, monster spawns, recursive nested AI condition/action trees), validated against all 187 `.bed`/`.bed_old` and 93 AI `.txt` files (plus `anox-ape` validated against all 38/38 `BATTLE.dat` `.ape` scripts) |
| [`anox-gfx`](crates/anox-gfx/README.md) | ZSoft `.pcx` UI/font images & `IDS2` `.sp2` sprites (`GRAPHICS.dat`, `GAMEFLOW.dat`, `SPRITES.dat`) | Fully decoded (8-bit indexed with optional index-255 color-key transparency, 24-bit planar RGB, `IDS2` v2 `.sp2` sprites with trailing 80-byte padding, 16×16 `FontGrid` bitmap font UVs), validated against all 828/828 `.pcx` and 5/5 `.sp2` real files |
| [`anox-atd`](crates/anox-atd/README.md) | `.atd` procedural-texture definitions (`MODELS.dat`, `TEXTURES.dat`, `GAMEFLOW.dat`, `GRAPHICS.dat`) | Fully parsed (including `//` comments), validated against all 195 real files across all 4 archives |
| [`anox-ctc`](crates/anox-ctc/README.md) | `SMDL` (`.ctc`) character/effect models (`MODELS.dat`) | Geometry, multi-skin groups, primary skeleton + inverse bind matrices, `STGW` weights, LightWave HPB keyframe skinning, named animation sequences with adjacent-keyframe interpolation, and facial morph blending (in bind space, before skinning) decoded and validated against all 140 real `version == 11` files, plus the one `version == 8` outlier (`npcs\rowdy.ctc_new`) - full corpus coverage **141/141** |
| [`anox-ape`](crates/anox-ape/README.md) | `.ape` dialogue/scripts & `.txt` gameflow docs/glossaries (`GAMEFLOW.dat`, `BATTLE.dat`) | Strict compiled-window/switch parser plus stateful APE flow interpreter: choice/window routing, `If`/`While`, gamevar/string operations, formatted text, side-effect emission, and quest state; validates all 175 retail `.ape` files, 9,131 switches, 9,440 windows, and 1,177 choices, plus Windows-1252 `.txt` and Fatima glossary decoding (50/50 docs / 88 lore entries). `anox-game` uses the interpreter for interactive NPC windows/choices and persists APE variables and quest state. |
| [`anox-render`](crates/anox-render/README.md) | n/a - renders the above | Headless and live wgpu renderer (lightmapped static world + visible brush submodels + animated door transforms, 6-face cubemap skyboxes, `.atd` procedural/animated textures, alpha cutout & translucent glass, populated `.md2`/`.mda`/`.ctc` map scenes, skeletally skinned `.ctc` characters, additive & alpha-blended `.apd` billboard particle emitters, 2D screen-space HUD/font/dialogue overlays, and `LiveRenderer` with BSP PVS-culled draw calls, backface culling, live Pass 4 `.apd` particles, dynamic per-model transforms/tints/GPU vertex updates, and persistent Pass 5 2D HUD overlays) |
| [`anox-game`](crates/anox-game/README.md) | n/a - playable runtime | Playable Anachronox engine runtime (`winit` + `anox-render::LiveRenderer` + `anox-sound` MP3/WAV audio mixer) with real Quake-style walking physics by default (`BspFile::trace_box` swept-box collision, gravity, slide-move wall sliding, Quake II step-up for stairs/door sills, jumping, proximity-triggered solid `func_door`/`func_door_rotating` open/close animation with paired `"team"` double doors, `trigger_changelevel` map transitions, live `playerparty.gdb` party HUD, proximity `E`-to-talk NPC interaction using BSP `sequence` entrypoints and APE windows/conditions/choices/switches (speaker-match fallback), quest and literal inventory/money effects synchronized to the Fatima Quests/Items tabs, APE gamevars persisted in `[F5]`/`[F7]`/`--load` saves, live APE engine-effect execution (retail shops buy/sell at real `OBJECTS.dat` prices via `--shop-demo`, `map`/`battlestart` console commands, `playscene`/`chainscripts` cutscenes, ambient scripts, audio/party/door/particle verbs, and `getbug` beetle grants), `[Tab]`/`[M]` 5-tab Fatima Life Cursor pause menu, live BGM/SFX with `[F9]` mute, auto-triggered battle encounters and Cinemachronox intro cutscenes, active-party swapping, persistent battle loot and equipped MysTech, and data-driven Hex Core crafting from owned Elementor Hosts plus exact `Function1a`/`HexNode*` beetle requirements), `--battle` playable turn-based tactical combat (`BATTLE.dat` `.bed` + `ai\*.txt` + `OBJECTS.dat` `#monster` + live `.apd` MysTech VFX), `--cine` live Cinemachronox `.s` cutscene director (`SCRIPTS.dat` splines/camera/FOV + `SOUND.dat` 30-FPS `.lip` → `.ctc` 3D mouth morphing + live voiced `.mp3` dialogue), `--audio-demo` live MP3/WAV mixer & spectrum jukebox, or `--noclip` free-fly |

See `GOALS.md` for the roadmap and milestone tracker, `AGENTS.md` for architecture details, and `MEMORY.md` for known bugs, open questions, and design decisions.

## Screenshots

Milestone-ordered renders (one numbered PNG per milestone, inspected before commit) live in [`screenshots/README.md`](screenshots/README.md).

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

`--hexcore-demo` verifies a real `FreezeCubist` recipe against the retail `OBJECTS.dat` data and writes ready/crafted menu screenshots. `cargo run --release --example validate_mystech_crafting -p anox-game -- /path/to/anoxdata` checks all 13 hosts, 40 recipes, 128 node requirements, and APE beetle-grant calls against the full retail dataset.
