# MysTech

A from-scratch Rust reimplementation of the [Anachronox](https://en.wikipedia.org/wiki/Anachronox) (2001, Ion Storm) game engine.

Anachronox runs on a heavily modified id Tech 2 (Quake II) engine. Some of its file formats turned out to be byte-identical to vanilla Quake II; others are wholly proprietary and have no public documentation at all. Every format in this repo was reverse-engineered directly from the retail game data - hex-inspecting real files, cross-referencing embedded strings, and validating every hypothesis against the *entire* real asset corpus, not just a handful of samples - and is documented precisely (including what's still unknown) in each crate's `src/lib.rs`.

This does not include, require distributing, or redistribute any of Anachronox's copyrighted game data. You need your own legitimate copy of the game to run anything in this repo against real assets.

## Status

| Crate | What it reads | Status |
| --- | --- | --- |
| `anox-adat` | `ADAT` archive container (`*.dat` files under `anoxdata/`) | Fully reverse-engineered, validated against all 10 real archives (18,645 entries) |
| `anox-bsp` | `.bsp` maps (`MAPS.dat`) | Confirmed byte-identical to vanilla id Tech 2 `IBSP` v38 (including RGB8 lightmaps and `SURF_*` flags), validated against all 98 real maps |
| `anox-md2` | `.md2` models (`MODELS.dat`) | Fully decoded (including non-vanilla packed version/flags, `u8×3` / `11-10-11` bitpacked `u32` / `u16×3` vertex precision formats, and variable vertex size), validated against all 1,953 real models |
| `anox-mda` | `.mda` model-attachment/skin-profile scripts (`MODELS.dat`) | Fully parsed, including a custom base64-like armor encoding, validated against all 138 real files |
| `anox-entity` | `entity.dat` entity-to-model table (`MODELS.dat`) | Fully parsed (2,089 classname-to-model/defaults definitions), validated against retail `MODELS.dat` |
| `anox-atd` | `.atd` procedural-texture definitions (`MODELS.dat`, `TEXTURES.dat`, `GAMEFLOW.dat`, `GRAPHICS.dat`) | Fully parsed (including `//` comments), validated against all 195 real files across all 4 archives |
| `anox-ctc` | `SMDL` (`.ctc`) character/effect models (`MODELS.dat`) | Geometry, multi-skin groups, primary skeleton + inverse bind matrices, `STGW` weights, LightWave HPB keyframe skinning, named animation sequences with adjacent-keyframe interpolation, and facial morph blending (in bind space, before skinning) decoded and validated against all 140 real `version == 11` files |
| `anox-ape` | `.ape` dialogue/script format (`GAMEFLOW.dat`) | Reverse-engineered from scratch (no public spec): universal length-prefixed string encoding + best-effort dialogue-line grouping (speaker, text, portrait side, tags, picture, player choices), validated against all 137 real files (259,360 strings, 6,489 dialogue lines) |
| `anox-viewer` | n/a - renders the above | Headless wgpu renderer (lightmapped static world + visible brush submodels + animated door transforms, 6-face cubemap skyboxes, `.atd` procedural/animated textures, alpha cutout & translucent glass, populated `.md2`/`.mda`/`.ctc` map scenes, skeletally skinned `.ctc` characters) plus a real-time interactive windowed viewer (`winit` + live `wgpu::Surface`, BSP PVS-culled draw calls, backface culling for interior viewpoints) with real Quake-style walking physics by default (`BspFile::trace_box` swept-box collision, gravity, slide-move wall sliding, Quake II step-up for stairs/door sills, jumping, proximity-triggered solid `func_door`/`func_door_rotating` open/close animation with paired `"team"` double doors, `trigger_changelevel` map transitions) or `--noclip` free-fly |

See `GOALS.md` for the roadmap and milestone tracker, `AGENTS.md` for architecture details, and `MEMORY.md` for known bugs, open questions, and design decisions.

## Screenshots

Renders produced by `anox-viewer` from real retail game data (`zordos.bsp`), in milestone order:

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

## Building

Rust isn't required to be preinstalled - a Nix flake provides the toolchain and the runtime bits `anox-viewer` needs for GPU rendering:

```sh
nix develop
cargo build --workspace
cargo test --workspace
```

Without Nix, any recent stable Rust toolchain works for the format-reading crates (`anox-adat`, `anox-bsp`, `anox-md2`, `anox-mda`, `anox-entity`, `anox-atd`, `anox-ape`, `anox-ctc`); `anox-viewer` additionally needs a working Vulkan installation.

## Trying it against real game data

Every crate's tests run offline against small fixture files, but each one also has an `examples/validate.rs` that re-checks its format assumptions against your own full `anoxdata/` directory:

```sh
cargo run --release --example validate -p anox-adat -- /path/to/anoxdata
cargo run --release --example validate -p anox-bsp -- /path/to/anoxdata/MAPS.dat
```

`anox-viewer`'s example can render a real map with a single model or populate every entity in the map from `MODELS.dat :: entity.dat`:

```sh
cargo run --release --example render_headless -p anox-viewer -- \
  --data-dir /path/to/anoxdata --map zordos.bsp --populate --closeup --out render.png
```

Or walk around a real map in a live window with real Quake-style physics by default (WASD + mouse-look, Space to jump, Escape to quit; pass `--noclip` for the old collision-free free-fly camera instead; `--flythrough` walks the same real physics path toward spread-out entity origins with whisker obstacle avoidance; `--door-demo` approaches a closed door, waits for it to slide/swing open, walks through, and saves before/after screenshots):

```sh
cargo run --release --example interactive -p anox-viewer -- \
  --data-dir /path/to/anoxdata --map zordos.bsp --populate
```
