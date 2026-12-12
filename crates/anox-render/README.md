# anox-render — wgpu headless and live renderer for Anachronox

Renderer for **Anachronox** (2001, Ion Storm) maps, models, particles,
and 2D overlays, built on `wgpu`. It turns parsed `anox-bsp` maps,
`anox-md2` / `anox-mda` / `anox-ctc` models, `anox-apd` particles, and
`anox-gfx` / `anox-ape` UI data into GPU meshes and frames — both
off-screen (headless, read back as RGBA8) and live (a `winit` window
via `wgpu::Surface`). This crate is not a file-format crate: it holds
no format layout of its own. The format crates stay authoritative for
their bytes; this crate is authoritative for how they are drawn.

Part of the [MysTech](../../README.md) workspace. `anox-game` drives
`LiveRenderer`; the headless entry points verify rendering windowless.

## Status

Rendering is verified by screenshots, not only by tests: a visual
change is not done until a rendered PNG is inspected. Screenshots
live under `screenshots/` numbered in milestone order, indexed in
`../../screenshots/README.md`. What renders, per `src/lib.rs`:

- Textured, lightmapped BSP maps: static worldspawn plus visible
  brush submodels, baked RGB lightmaps shelf-packed into a shared
  atlas; unlit faces fall back to directional per-vertex lighting,
  unresolved texture names to flat lighting rather than holes.
- Animated brush submodels split out of the static mesh: sliding and
  rotating doors (`func_door` / `func_door_rotating`) and elevators
  (`func_train`), each with a per-frame delta transform.
- `.md2` models (per-skin surface groups), `.mda`-morphed `.md2`
  models, and skinned `.ctc` models at a keyframe, named animation
  pose, or morph blend; map entities resolved through `anox-entity`.
- Six-face cubemap skyboxes from `GRAPHICS.dat`
  (`sky\<name>{rt,lf,bk,ft,up,dn}.*`, via the `worldspawn` `"sky"` key).
- Billboarded `.apd` particle batches (alpha-blended and additive),
  screen-space 2D HUD / dialogue overlays (`.pcx` fonts/icons), and
  exponential-squared fog on the textured passes (`FogParams`,
  `LiveRenderer::set_fog`, `render_headless --fog` — skybox/particles/UI
  stay unfogged; driven live by retail `gl_fog` console commands), and
  the `r_drawentities`/`gl_cleartoblack` receivers
  (`LiveRenderer::set_draw_entities`/`set_clear_to_black`, headless
  `_with_options` variant, `render_headless --no-entities`/`--clear-black`).

No `examples/validate.rs` exists here (unlike the format crates):
real-data correctness is shown by rendering maps/models to PNG.

Produce a screenshot with `render_headless` (header in
`examples/render_headless.rs`):

```sh
# Bare .bsp fixture, untextured flat-lit (original v1 behaviour)
cargo run --example render_headless -- --bsp <path> --out <path>
# Textured against a live anoxdata directory (default map zordos.bsp)
cargo run --example render_headless -- --data-dir <path-to-anoxdata> --map zordos.bsp --out <path>
# Populated scene; also --place <model@x,y,z,yaw[,morph[,frame]]>,
# --particle <apd@x,y,z[,t]>, --hud-demo, --frame N, --eye / --look-at
cargo run --example render_headless -- --data-dir <path-to-anoxdata> --map zordos.bsp --populate --out <path>
```

## How it works

Mesh building happens on the CPU before any GPU upload:
`build_textured_mesh` fan-triangulates each face's edge loop, groups
faces by texture and alpha bucket (`SURF_TRANS33` / `SURF_TRANS66`
vs. opaque), packs lightmaps into one atlas, and records per-face
index ranges so the live renderer can cull by BSP PVS. Doors and
trains stay in separate `DoorMesh` entries so their per-frame
transforms never require rebuilding buffers. Model builders do the
same for `.md2` surface groups and `.ctc` skinned frames.

Texture/skin loading resolves loose names into archive entries:
`/` becomes `\`, lookup is case-insensitive, `.tga` / `.png` / `.bmp`
tried in order, falling back to `.atd` evaluation for map textures
(and to the shortest matching basename for `.ctc` skins).

One shared pipeline draws a frame in passes:

```text
Pass 0    skybox cubemap (optional, no depth write, behind everything)
Pass 1    opaque / alpha-cutout world geometry (a < 0.5 discards)
Pass 1b   opaque animated door/train submodels (per-door transforms)
Pass 2    opaque entity models
Pass 3    translucent SURF_TRANS33 / SURF_TRANS66 faces, blended
Pass 4    billboarded particles (depth-tested, alpha or additive)
Pass 5    2D screen-space HUD / dialogue overlays (no depth test)
```

Headless calls render off-screen and read back RGBA8; `LiveRenderer`
uploads the same meshes, textures, skybox, doors, models, particles,
and UI once, then presents per frame, splitting static-world draws
per face when a PVS visible set is supplied. Backface culling is on
for the live (interior) camera, off for headless establishing shots.
`find_vantage` picks cameras in open space with a clear sightline —
a fixed-offset camera can land inside solid geometry. `src/lib.rs`
module docs are the authoritative spec; this is only the summary.

## Usage

Headless (panicking wrapper; use the `try_` form for a `Result`):

```rust
use anox_bsp::BspFile;
use anox_render::{bounding_box, build_mesh, camera_view_proj, render_headless};

let bsp = BspFile::parse(&std::fs::read("zordos.bsp")?)?;
let (min, max) = bounding_box(&bsp);
let image = render_headless(&build_mesh(&bsp), camera_view_proj(min, max, 16.0 / 9.0), 1280, 720);
# Ok::<(), Box<dyn std::error::Error>>(())
```

Live (async constructor, windowed surface):

```rust
let mut renderer = anox_render::LiveRenderer::new(
    window, &map_mesh, &map_textures, &models, skybox.as_ref(),
).await?;
renderer.set_particles(&particle_batches);
renderer.set_ui(&ui_batches);
let drawn = renderer.render_with_doors(view_proj, eye, visible_faces.as_ref(), &door_transforms)?;
```

## API

| Item | Description |
| --- | --- |
| `build_mesh` / `build_textured_mesh` | Flat-lit fallback mesh, or textured/lightmapped mesh with doors/trains split out. |
| `parse_doors` / `update_doors` / `fire_door_target` | `DoorState` parsing (slide + rotate), proximity/`team` animation, APE target toggling. |
| `parse_trains` / `update_trains` / `fire_train` | `TrainState` parsing over `path_corner` chains, ping-pong travel, arrival reporting. |
| `visible_brush_submodels` | Static brush submodels to draw (excludes doors, trains, triggers, fog). |
| `build_model_mesh*` | `.md2` frames (`build_model_mesh`, `build_model_meshes`, `build_model_meshes_with_mda_morphs`). |
| `build_ctc_*` | Skinned `.ctc` meshes: `build_ctc_meshes`, `build_ctc_meshes_at_frame`, `build_ctc_meshes_animated`, `build_ctc_textured_mesh`. |
| `load_map_entities` / `entity_transform` / `SceneModel` | Resolve BSP entities to placed, tinted model instances. |
| `load_textures_for_bsp` / `load_md2_skin(s)` / `load_mda_skin(s)` / `load_ctc_skins` / `load_skybox_for_bsp` | Resolve and decode map textures, model skins, skyboxes. |
| `evaluate_atd_texture` / `resolve_texture_name` / `decode_texture` / `decode_pcx_texture` | `.atd` evaluation, texture-name resolution, image decoding. |
| `build_particle_batches` / `load_particle_texture` / `build_text_quads` / `UiQuad` / `UiBatch` | `.apd` billboard batches; 2D HUD / `.pcx` / dialogue overlays. |
| `place_on_floor` / `find_vantage` / `camera_view_proj` / `bounding_box` | Model grounding, open-space cameras, projection helpers. |
| `render_headless*` / `try_render_headless*` | Off-screen RGBA8 renders, bare mesh up to map + sky + models + doors + particles + UI. `try_` forms return `Result<RenderedImage, String>` instead of panicking without an adapter. |
| `LiveRenderer` | Live surface renderer: `new` (async), `render`, `render_with_doors`, `set_particles`, `set_ui`, `set_model_transform`, `set_model_tint`, `update_model_vertices`, `size`. |

## Tests

```sh
cargo test -p anox-render
```

Tests live in `tests/render_test.rs`, using `anox-bsp`'s `zordos.bsp`
fixture and gitignored retail assets under `tests/fixtures/`
(`textures/`, `models/`). Unpopulated fixtures, and environments
with no usable wgpu adapter, skip quietly rather than failing.

## Dependencies

From `Cargo.toml`: `wgpu` 0.19 and `winit` 0.29 (live window),
`glam` 0.25 and `bytemuck` 1 (math and GPU buffers), `pollster` 0.3
(headless blocking), `image` 0.24 restricted to `png`/`tga`/`bmp`,
plus workspace crates `anox-adat`, `anox-apd`, `anox-atd`, `anox-bsp`,
`anox-ctc`, `anox-entity`, `anox-gfx`, `anox-md2`, `anox-mda`.
Dev-dependencies: `anox-ape`, `env_logger`.

## See also

- `src/lib.rs` — authoritative module docs (builders, resolution, doors/trains, particles, UI).
- `examples/render_headless.rs` — screenshot entry point; header documents every flag.
- Top-level [README.md](../../README.md) — workspace overview and the full crate map.
- `../../screenshots/README.md` — numbered screenshot gallery.
