# anox-game — Playable Anachronox engine runtime

Playable, windowed runtime for **Anachronox** (2001, Ion Storm): real
Quake-style walking physics, doors and trains, NPC `APE` dialogue with
live engine effects, tactical battles, a Cinemachronox cutscene
director, the Fatima Life Cursor menu, Hex Core crafting,
inventory/quests/save-load, and live audio — all driven from a real
`anoxdata/` install through `anox-render`'s `LiveRenderer` and the
format crates below it.

Part of the [MysTech](../../README.md) workspace, which reimplements
the Anachronox engine in Rust. Unlike the format crates (which take raw
bytes), this crate is the integration point: `src/main.rs` and
`examples/interactive.rs` are both thin calls to `run_from_args()`.

## Status

Milestone coverage, per the module docs in `src/lib.rs` (authoritative)
and the `anox-game` section of `AGENTS.md`: walking/jumping in real
retail BSPs with per-face PVS and backface culling; doors/trains and
`trigger_changelevel` loading; NPC proximity dialogue over live
`GAMEFLOW.dat` `.ape` scripts including retail shops; playable
turn-based tactical battles (`--battle`, `--battle-demo`, auto-triggered
`monster_*` encounters) with rewards/loot; live Cinemachronox director
(`--cine`, `--cine-demo`, auto-triggered `<map>_intro.s`) with lip-sync
and voiced dialogue; five-tab Fatima menu, persistent party inventory
and quest log, retail and free-form custom Hex Core crafting, and
plain-text save/load; live audio mixer/jukebox including native
DirectMusic `.sgt` rendering with a GOG-MP3 fallback. Live demos need a
working Vulkan adapter (`wgpu`), as with `anox-render` (see `AGENTS.md`).

## Running it

`--data-dir <path-to-anoxdata>` is required; unknown arguments panic.

```sh
cargo run -p anox-game -- --data-dir /path/to/anoxdata
cargo run -p anox-game --example interactive -- --data-dir /path/to/anoxdata --map zordos.bsp --populate
```

Useful flags (all parsed in `run_from_args`):

| Flag | Effect |
| --- | --- |
| `--map <name>` | `MAPS.dat` entry; default `zordos.bsp` (battle/cine and several demos default to `bricksd.bsp`, `--train-demo` to `bricksb.bsp`). |
| `--populate` | Spawn BSP entity models; implicitly on for battle, cine, menu, audio, encounter, loot, mystech, hexcore, intro, progress, shop, train, and minigame modes. |
| `--battle <encounter.bed>` / `--battle-demo` | Tactical battle (demo: `bricksd\bricksd1\bricksd1.bed`). |
| `--cine <script.s>` / `--cine-demo` | Cinemachronox script (demo: `bricksd_intro.s`). |
| `--dialogue-demo` / `--shop-demo` | Walk to live `.ape` dialogue / retail shop buy-sell. |
| `--menu-demo` / `--hexcore-demo` | Fatima menu / real `FreezeCubist` recipe craft, over populated `zordos.bsp`. |
| `--door-demo` / `--train-demo` / `--flythrough` | Scripted door, train, or waypoint walk; screenshots to `--out-dir`. |
| `--audio-demo` | Live Audio Engine / Jukebox visualizer. |
| `--save-demo`, `--encounter-demo`, `--loot-demo`, `--mystech-demo`, `--intro-demo`, `--progress-demo` | Demos for save/load, monster encounters, `battle_drop` loot, Mystech, intro cutscene, and progression. |
| `--minigame-demo [name]` / `--minigame [name]` | Retail arcade `.ape` mini-game (default name `pooper`). |
| `--noclip` | Free-fly camera, no collision. |
| `--party Name1,Name2,Name3` | Override the default party with `PARTY_ROSTER` names. |
| `--load <path>` | Load a `SaveGame` in walking mode (overrides map/populate). |
| `--out-dir <path>` | Screenshot output directory for demos (default `.`). |

### Controls

Walking: `WASD`/arrows move, mouse looks (click to grab cursor), `Space`
jumps, `Escape` quits (in `--noclip`, `Space`/`Shift` rise/fall). Near an
NPC, `E`/`Enter` talks and advances dialogue; `Escape` closes it. `Tab`/`M`
opens Fatima (`1`–`5`/`Left`/`Right` switch tabs, `Up`/`Down` scroll,
`Escape`/`Tab` resume, `Enter` selects/equips, `C` crafts). `F5` quicksave,
`F7` quickload, `F9` mute. Battle: `1` Attack, `2` MysTech, `3` Move,
`4` Heal, `Tab` cycle target, `Escape` quit. Cine: `Space` pause/resume,
`Left`/`Right` scrub ±2s, `R` restart, `Escape` quit.

## Systems

Authoritative detail is in the `//!` module docs in `src/lib.rs` and the
`anox-game` section of `AGENTS.md`; in brief:

- **Physics / doors / trains** — `BspFile::trace_box` slide-move with
  gravity, jump, and Quake II step-up; solid brush submodels block movement.
  Within 64 units a `func_door`/`func_door_rotating` (and linked `"team"`
  partner) slides/swings open, collision synced to its animated position,
  auto-closing after `wait`. `func_train` collision follows the live offset
  and standing on a train carries the player. `trigger_changelevel` loads
  the target map at the matching `info_player_start`.
- **APE dialogue + engine effects** — `.ape` windows/choices drive
  `ApeState`, synced into `PartyInventory`/`QuestLog`. `classify_ape_effects`
  makes `ApeEngineAction`s; `process_ape_effects` executes retail shops
  (buy/sell at real `OBJECTS.dat` prices), `map`/`battlestart` console
  commands, console `cvar`/`bind`/alias/`gamevar`/`invoke`/`loadgame`/
  `savegame` (walking-loop receivers for `fov`, speed, mouse sens, noclip,
  `gl_fog` renderer fog, the `bbox` player collision box threaded through
  walking physics, battle verbs `battlewin`/`resetbattle`, render
  toggles `r_drawentities`/`gl_cleartoblack`, and camera modes
  (`caminit`/`camkill`/`cam_anoxmariomode` with firstperson/cylcam
  bounds and the Mario orbit follow-cam with party-follow trail
  rendering), the `showbattlegrid` tactical-grid overlay, the
  `gl_cursortrail` ghost-cursor trail, and Cordicam photo mode
  (`photo_toggle`/`photo_findentity` evidence captures)),
  party/camera queries, door targets, queued `playscene`/`chainscripts`,
  ambient scripts, `np=` particles, and audio verbs.
- **Battle** — `.bed` tactical node graph (`alisttext` edges) plus
  `ai\*.txt` AI, `#monster`/party stats from `anox-gdb`, skinned `.ctc`
  party and `.md2` monsters, `.apd` MysTech VFX, live tactical HUD.
  Monster triggers and `battlestart` launch the same mode from exploration.
- **Cinemachronox director** — `Director` camera spline, `Focus` look-at,
  `FOV` track, spawned `newent=`/`linkent=` actors on cubic Hermite splines,
  `np=`/`npsimple=` particles, and `playdialogue=` `.scn`/`.lip` metadata
  with live 30-FPS lip-sync onto `.ctc` morphs and voiced `.mp3` dialogue.
- **Fatima menu / inventory / quests / Hex Core** — Five tabs (Party,
  Quests, MysTech, Items from `OBJECTS.dat`; Glossary from
  `GAMEFLOW.dat :: fatima\glossary*.txt`). `PartyInventory` holds credits,
  items, party rosters, equipped gear/MysTech, and structured customs;
  `QuestLog` tracks current/active/completed quests. `craft_mystech` makes
  retail one-function devices from exact ingredients against an owned
  Elementor Host; `craft_custom_mystech` assembles free-form devices (one
  beetle per host function group plus node fills, `CobaltCrawler` wildcards).
- **Audio / music** — `F9` mutes the 44.1 kHz `anox-sound` mixer streaming
  `MUSIC/` `.mp3` and `SOUND.dat` `.wav` (PipeWire/Pulse/ALSA). For APE
  `playmusicseg`/`loadmusicseg`, `resolve_music_segment` prefers a native
  `.sgt` render (pooling companion `.sty`/`.dls`, with loop region) and falls
  back to the closest GOG MP3/WAV track name.
- **Save format** — `SaveGame` is plain `key=value` lines (no serialization
  crate): map, eye/yaw/pitch/vz, populate, credits, party rosters/positions,
  items, equipped gear/MysTech, custom devices, quest state, seen-intro
  cutscenes (`seen_intro=` lines; intros play once per playthrough), and
  hex-encoded APE float/string vars. `F5`/`F7` and `--load` round-trip it.

## API

| Item | Description |
| --- | --- |
| `run_from_args()` | Parse args, load scene, open `winit` window, dispatch to walking/battle/cine/demo loops. Entry point of both binaries and the `interactive` example. |
| `load_scene(data_dir, map_name, populate)` | Extract `MAPS.dat` BSP, build textured mesh/textures/skybox and (if populated) entity models; derives solids, doors, trains, triggers, NPCs, and intro script. |
| `classify_ape_effects(effects)` | Classify raw `anox_ape::ApeEffect`s into executable `ApeEngineAction`s. |
| `process_ape_effects(...)` | Execute classified actions against runtime, doors/trains, inventory, shop catalog, audio, and `ApeState`. |
| `craft_mystech(data, inventory, device_name, elementor_active)` | Craft one retail recipe device; errors on locked Elementor, no owned host/open slot, or missing ingredients. |
| `craft_custom_mystech(data, inventory, plan, elementor_active)` | Assemble a `CustomDevicePlan` into a persisted `CustomMystech` (CobaltCrawler wildcards included). |
| `resolve_music_segment(data_dir, music_dir, segment)` | Native `.sgt` first (`resolve_music_segment_native`), GOG MP3/WAV bridge second (`resolve_music_segment_clip`); returns clip plus loop region. |
| `save_game(path, &SaveGame)` / `load_game(path)` | Write/read the plain `key=value` save; `load_game` returns `Option<SaveGame>`. |
| `parse_doors`, `update_doors`, `parse_trains`, `update_trains` | Re-exported from `anox-render` (with `fire_door_target`, `fire_train`, `DoorState`, `TrainState`). |
| `SaveGame`, `PartyInventory`, `QuestLog` | Persistent structs serialized by `save_game`/`load_game`, mutated by APE sync helpers. |

## Tests

```sh
cargo test -p anox-game
```

- `tests/game_test.rs` — party swapping, battle rewards, save/load, APE
  dialogue/shop classification and execution, walking physics/doors, trains
  carrying the player, mini-game windows, Hex Core recipe crafting.
- `tests/console_test.rs` — APE console `bind`/`gamevar`/`invoke`/`cvar`
  classification and execution through the real pipeline.
- `tests/dmusic_game_test.rs` — native `.sgt` load/play/loop/stop built
  byte-by-byte (GOG ships no `.sgt` files), plus resolver fallback.
- `tests/hexcore_custom_test.rs` — custom tier bands from retail beetle
  totals, plan editing, multi-function crafts, error paths, save round-trip.

Fixtures are small real retail files, gitignored: tests locate `zordos.bsp`
under `../anox-bsp/tests/fixtures/` via `CARGO_MANIFEST_DIR`. There is no
local `tests/fixtures/` directory.

## Dependencies

From `Cargo.toml`: every `anox-*` workspace crate as path dependencies
(`anox-adat`, `anox-apd`, `anox-atd`, `anox-ape`, `anox-battle`, `anox-bsp`,
`anox-ctc`, `anox-entity`, `anox-gdb`, `anox-gfx`, `anox-md2`, `anox-mda`,
`anox-render`, `anox-script`, `anox-sound`), plus `env_logger` 0.11,
`glam` 0.25 (bytemuck), `image` 0.24 (png/tga/bmp, no default features),
`pollster` 0.3, `wgpu` 0.19, and `winit` 0.29.

Other examples in `examples/`: `survey_minigame.rs`,
`validate_ape_dialogue.rs`, and `validate_mystech_crafting.rs`
(`interactive.rs` is the entry point described above).

## See also

- [`src/lib.rs`](src/lib.rs) — authoritative module documentation for every
  system above, plus the full flag/control reference.
- Top-level [`README.md`](../../README.md) — workspace overview and crate map.
- [`screenshots/README.md`](../../screenshots/README.md) — numbered
  milestone screenshot gallery.
