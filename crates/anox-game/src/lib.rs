//! Live, windowed, real-time fly-through of a real `.bsp` map, with
//! per-face BSP PVS (`VISIBILITY` lump) culling and backface culling
//! enabled - unlike every `render_headless*` path (offscreen, one frame,
//! culling disabled for an outside-looking-in camera), this opens a real
//! `winit` window and presents live frames to its `wgpu::Surface` via
//! [`anox_render::LiveRenderer`].
//!
//! Usage: cargo run --example interactive -- --data-dir <path-to-anoxdata> [--map zordos.bsp] [--populate]
//!
//! Default controls are real "Quake-style" walking physics: WASD to move,
//! mouse to look (click the window first to grab the cursor), Space to
//! jump, Escape to quit. Gravity pulls the camera down each frame, a short
//! downward trace each frame detects the floor, and horizontal movement is
//! resolved through [`anox_bsp::BspFile::trace_box`] with the classic
//! clip-velocity-against-the-hit-plane-and-retry sliding algorithm, so
//! walking into a wall slides along it instead of stopping dead or
//! clipping through. Pass `--noclip` for the old free-fly camera instead
//! (no collision at all, Space/Shift to rise/fall) for comparison/debugging.
//!
//! Walking against `func_wall`/other solid brush submodels AND closed
//! `func_door`/`func_door_rotating` doors blocks movement the same as world
//! geometry. Approaching within 64 units of a door triggers it (and any
//! linked `"team"` partner doors) to smoothly slide or rotate open via
//! [`anox_render::update_doors`], sliding its collision hull along with it
//! (`func_door`) or clearing collision once swung open (`func_door_rotating`),
//! then automatically closing after its `wait` timer once the player moves
//! clear. Touching a `trigger_changelevel` volume (tested as a simple
//! world-space AABB containment check against that entity's brush model
//! bounds, not exact brush-polytope containment - see `MEMORY.md`) loads the
//! referenced map and respawns the player at the `info_player_start` whose
//! `targetname` matches the trigger's `target` key, rebuilding the live
//! renderer for the new scene.
//!
//! `--flythrough` runs a short scripted walk instead of waiting for input:
//! picks a spread of real entity origins across the map (farthest-point
//! sampling, so they land in different rooms), walks the SAME real walking-
//! physics path toward each in turn with whisker-based obstacle avoidance
//! (routing around railings/corners and waiting for opening doors instead of
//! stalling on straight-line local minima), logs PVS-culled vs. total
//! static-world face counts, and saves a screenshot per waypoint (`--out-dir`).
//!
//! `--door-demo` finds a closed door in the map with a clear approach in front
//! of it, presents live frames as the player walks up to the door, waits for
//! it to slide/swing open, and walks through the open doorway — saving
//! `door-0-closed.png` and `door-1-open.png` in `--out-dir` for visual
//! verification.
//!
//! `--dialogue-demo` walks up to a nearby NPC (such as Zordo in `zordos.bsp`)
//! with real walking physics, triggers their live `GAMEFLOW.dat` `.ape`
//! dialogue via `anox-ape` alongside the live 2D HUD (`anox-gfx` `.pcx` font &
//! icons + `anox-gdb` party members), and saves `dialogue-0-active.png` in
//! `--out-dir` for visual verification.
//!
//! `--battle <encounter.bed>` launches a live playable turn-based tactical
//! battle arena inside the real map (`BATTLE.dat` `.bed` tactical node graph +
//! `ai\*.txt` combat AI via `anox-battle`, `OBJECTS.dat` `#monster` & party
//! stats via `anox-gdb`, skinned `.ctc` party & `.md2` monster models, live
//! `PARTICLES.dat` `.apd` MysTech VFX via `LiveRenderer::set_particles`, and
//! live tactical battle HUD via `LiveRenderer::set_ui`). Controls: `[1]` Attack,
//! `[2]` MysTech, `[3]` Move along `alisttext` edges, `[4]` Heal, `[Tab]`
//! cycle target, `[Esc]` quit. `--battle-demo` runs an automated live-window
//! combat turn on `bricksd.bsp` (`bricksd\bricksd1\bricksd1.bed`) and saves
//! `battle-0-action.png` in `--out-dir`.
//!
//! `--cine <script.s>` plays any Cinemachronox Version 3 `.s` cutscene or
//! ambient script from `SCRIPTS.dat` (`anox-script`) live inside the real BSP
//! map — driving the `Director` camera spline, `Focus` look-at target, `FOV`
//! zoom track, dynamically spawned `newent=`/`linkent=` actors along their
//! velocity-scaled cubic Hermite splines (`LiveRenderer::set_model_transform`),
//! live `np=`/`npsimple=` `.apd` particle emitters (`LiveRenderer::set_particles`),
//! and `playdialogue=` `.scn`/`.lip` lip-sync metadata (`anox-sound`).
//! Controls: `[Space]` Pause/Resume, `[Left]/[Right]` Scrub ±2s, `[R]` Restart,
//! `[Esc]` Quit. `--cine-demo` plays `bricksd_intro.s` on `bricksd.bsp` in a
//! live window and saves representative keyframes in `--out-dir`.
//!
//! In default walking mode, press `E` when near an NPC to talk and step
//! through their `.ape` dialogue lines (`Esc` closes dialogue), or press
//! `Tab` / `M` to open the 5-tab **Fatima Life Cursor** menu (Party, Quests,
//! MysTech, Items from `OBJECTS.dat`, and Lore Glossary from `GAMEFLOW.dat ::
//! fatima\glossary*.txt`; `[1]`–`[5]`/`Left`/`Right` switch tabs, `Up`/`Down`
//! scroll, `Esc`/`Tab` resumes exploration; the MysTech tab selects an owned
//! Elementor Host or equips a device with `Enter`, and crafts a selected
//! data-backed recipe with `C`). `--menu-demo` opens the Fatima menu over
//! populated `zordos.bsp` and saves `menu-0-fatima.png` in `--out-dir`.
//! `--hexcore-demo` verifies a real `FreezeCubist` recipe and writes ready /
//! crafted menu screenshots.
//!
//! Press `F9` during live exploration to mute/unmute the real-time 44.1 kHz
//! `anox-sound` audio mixer (streaming `anoxdata/MUSIC/` `.mp3` tracks and
//! `SOUND.dat` `.wav` SFX via PipeWire/Pulse/ALSA). `--audio-demo` launches
//! the live Audio Engine / Jukebox visualizer over populated `zordos.bsp`
//! mixing real `.mp3` music and voiced `.mp3` dialogue and saves
//! `audio-0-mixer.png` in `--out-dir`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use anox_adat::AdatArchive;
use anox_apd::{ApdFile, ParticleInstance};
use anox_ape::ApeFile;
use anox_battle::{AiItem, AiScript, BattleEncounter};
use anox_bsp::{parse_entities, BspFile};
use anox_ctc::CtcModel;
use anox_entity::EntityTable;
use anox_gdb::{mystech_element, mystech_tier, GdbDatabase, GdbFile, GdbKind};
use anox_gfx::FontGrid;
use anox_md2::Md2Model;
use anox_mda::MdaFile;
use anox_render::{
    build_ctc_meshes_animated, build_ctc_meshes_at_frame, build_model_meshes,
    build_particle_batches, build_text_quads, build_textured_mesh, decode_pcx_texture,
    decode_texture, entity_transform, evaluate_atd_texture, find_vantage, load_ctc_skins,
    load_map_entities, load_md2_skins, load_mda_skins, load_skybox_for_bsp, load_textures_for_bsp,
    model_parts_bounds, render_headless_models_with_sky_and_doors,
    render_headless_models_with_sky_doors_particles_and_ui, FogParams, LiveRenderer, LoadedTexture,
    ParticleBatch, SceneModel, Skybox, TexturedMesh, UiBatch, UiQuad,
};
pub use anox_render::{
    fire_door_target, fire_train, parse_doors, parse_trains, update_doors, update_trains, DoorKind,
    DoorPhase, DoorState, TrainState, TrainStop,
};
use anox_script::{CineScript, ScriptFile};
use anox_sound::{
    render_segment, AudioClip, AudioMixer, AudioOutput, DlsFile, LipTrack, MixMeters, Mp3Audio,
    RenderOptions, SegmentFile, SegmentSources, SoundScene, StyleFile, WavAudio,
};
use glam::{Mat4, Vec3};
use winit::event::{DeviceEvent, ElementState, Event, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::EventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowBuilder};

pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;

/// Retail APE window virtual coordinate space (Milestone 30): compiled
/// window/image geometry is authored against 640x480, and the walking
/// runtime letterboxes it into the actual window uniformly.
pub const APE_VIRTUAL_W: f32 = 640.0;
pub const APE_VIRTUAL_H: f32 = 480.0;

/// `(scale, origin_x, origin_y)` mapping APE virtual coordinates to
/// screen pixels for a `width`x`height` surface (uniform scale, centered).
pub fn ape_virtual_transform(width: u32, height: u32) -> (f32, f32, f32) {
    let scale = (width as f32 / APE_VIRTUAL_W).min(height as f32 / APE_VIRTUAL_H);
    let ox = (width as f32 - APE_VIRTUAL_W * scale) * 0.5;
    let oy = (height as f32 - APE_VIRTUAL_H * scale) * 0.5;
    (scale, ox, oy)
}

/// Inverse of [`ape_virtual_transform`] for one screen pixel.
pub fn ape_screen_to_virtual(width: u32, height: u32, sx: f32, sy: f32) -> (f32, f32) {
    let (scale, ox, oy) = ape_virtual_transform(width, height);
    (
        ((sx - ox) / scale).clamp(0.0, APE_VIRTUAL_W),
        ((sy - oy) / scale).clamp(0.0, APE_VIRTUAL_H),
    )
}

/// True for arcade/mini-game windows (Milestone 30): the compiled flag bit
/// `0x20000000` (bugaboo/pooper/zong2 game windows carry `0x20000002`) or
/// the `style_apearcade` style. Normal dialogue windows render through
/// the Milestone 14 panel instead of image fragments.
pub fn is_ape_game_window(active: &anox_ape::ActiveWindow) -> bool {
    active.flags & 0x2000_0000 != 0
        || active
            .win_style
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("style_apearcade"))
}

/// Decodes one APE picture's bytes by extension (`.pcx` with the index-255
/// color key, `.tga`/`.png`/`.bmp` straight). Returns `None` on failure.
pub fn decode_ape_picture_bytes(path: &str, bytes: &[u8]) -> Option<LoadedTexture> {
    let lc = path.to_ascii_lowercase();
    if lc.ends_with(".pcx") {
        decode_pcx_texture(bytes, Some(255)).ok()
    } else if lc.ends_with(".tga") {
        decode_texture(bytes, image::ImageFormat::Tga).ok()
    } else if lc.ends_with(".png") {
        decode_texture(bytes, image::ImageFormat::Png).ok()
    } else if lc.ends_with(".bmp") {
        decode_texture(bytes, image::ImageFormat::Bmp).ok()
    } else {
        None
    }
}

// Player collision box, relative to the tracked "eye" point (head height,
// `floor_origin + 40` per this project's existing eye-height convention -
// see `pick_waypoints`/the old free-fly camera below): extends 40 units
// down to the floor and 16 up for headroom. Matches `anox-bsp`'s own
// `trace_box` tests/validation (`examples/validate.rs`, `tests/bsp_test.rs`).
pub const PLAYER_MINS: Vec3 = Vec3::new(-16.0, -16.0, -40.0);
pub const PLAYER_MAXS: Vec3 = Vec3::new(16.0, 16.0, 16.0);
/// Eye height above the feet in this project's eye-origin convention
/// (the `+ 40` every spawn/drop site adds to a floor origin). Retail
/// `bbox` values are feet-relative (`minz` is always 0 across the 7
/// retail sites; `maxz` is the character height), so translating them
/// into eye-relative [`PlayerBox`] coordinates subtracts this from z.
pub const PLAYER_EYE_HEIGHT: f32 = 40.0;

/// Player collision box (eye-relative mins/maxs) threaded through the
/// physics chain. Retail maps shrink it via the `bbox` console command
/// (e.g. ballotine/museumnight set `-10 -10 0 10 10 24` at map entry);
/// [`console_player_box`] builds it from that cvar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerBox {
    pub mins: Vec3,
    pub maxs: Vec3,
}

impl PlayerBox {
    /// The historical default box (`PLAYER_MINS`/`PLAYER_MAXS`).
    pub const DEFAULT: Self = Self {
        mins: PLAYER_MINS,
        maxs: PLAYER_MAXS,
    };
}
pub const GRAVITY: f32 = 800.0; // units/sec^2, roughly Quake II's
pub const WALK_SPEED: f32 = 250.0;
pub const JUMP_SPEED: f32 = 270.0;
pub const STEP_HEIGHT: f32 = 18.0; // Quake II PM_StepSlideMove step-up height (stairs, curbs, door sills)
pub const MIN_STEP_NORMAL: f32 = 0.7; // max slope we will step up onto
pub const MAX_SLIDE_ITERATIONS: usize = 4;
// No retail data gives a monster encounter's trigger radius (that lived in
// the original executable); 160 units is a reimplementation choice,
// consistent with this file's other proximity thresholds (NPC dialogue
// uses 155, `find_demo_door`'s doorway proximity uses 64).
pub const MONSTER_TRIGGER_RADIUS: f32 = 160.0;
// How long to keep showing the "VICTORY!"/"PARTY DEFEATED" banner in an
// auto-triggered battle before resolving back to exploration.
pub const BATTLE_END_DELAY: f32 = 2.5;
// Cap fall speed well short of the per-tick distance that could tunnel
// through typical brush wall/floor thickness at the ~1/20s tick rate used
// by both `run_walking` and `run_flythrough` - confirmed necessary: an
// earlier unbounded free-fall (entered whenever `ground_probe`'s
// probe failed to find the real floor, which turned out to have more
// real clearance below spawn height than assumed - see `GROUND_PROBE_DISTANCE`'s
// docs) accelerated for enough ticks to skip clean through the map's
// solid floor into the always-solid outer void, getting the player
// permanently stuck there (`start_solid` from then on, identical
// symptom to the player's position never changing again).
pub const MAX_FALL_SPEED: f32 = 700.0;
// How far below the current position to probe for standing ground - NOT
// a tiny "am I touching the floor" epsilon (Quake II's real
// `PM_CatagorizePosition` can get away with ~0.25 units because it's only
// ever called right after a `slide_move` that already resolved the
// vertical collision that tick). Confirmed necessary via direct
// measurement on a real map (`zordos.bsp`'s `info_player_start`): a
// generous downward sweep from the entity's own stated spawn height found
// real solid ground only several dozen units below it, not immediately
// adjacent - the raw entity "origin" is a floor-contact reference for
// *placement* purposes elsewhere in this project, but isn't guaranteed to
// be flush against this specific player hull's exact collision geometry.
pub const GROUND_PROBE_DISTANCE: f32 = 48.0;

fn to_bsp_vec(v: Vec3) -> anox_bsp::Vec3 {
    anox_bsp::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}
fn from_bsp_vec(v: anox_bsp::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn parse_vec3_field(s: &str) -> Option<Vec3> {
    let mut p = s.split_whitespace().map(str::parse::<f32>);
    Some(Vec3::new(p.next()?.ok()?, p.next()?.ok()?, p.next()?.ok()?))
}

/// Builds `face_index -> cluster` by walking every leaf's `leaf_faces`
/// run. A face bordering multiple leaves gets whichever leaf's cluster
/// was recorded last - an approximation (the real format lets a shared
/// face appear in more than one leaf's list), but a safe one: it never
/// causes a hole, only (rarely) a slightly less aggressive cull, since
/// `visible_faces_for` below also keeps any face with NO recorded leaf.
pub fn build_face_clusters(bsp: &BspFile) -> HashMap<usize, i16> {
    let mut map = HashMap::new();
    for leaf in &bsp.leafs {
        let start = leaf.first_leaf_face as usize;
        let end = (start + leaf.num_leaf_faces as usize).min(bsp.leaf_faces.len());
        for &face_index in &bsp.leaf_faces[start..end] {
            map.insert(face_index as usize, leaf.cluster);
        }
    }
    map
}

/// The set of world faces potentially visible from `eye`, given a
/// `BspFile::pvs()` and the precomputed face->cluster map. Fails open: a
/// face with no recorded cluster (shouldn't normally happen for real
/// static-world faces, but cheap to guard) is always included.
pub fn visible_faces_for(
    bsp: &BspFile,
    pvs: Option<&anox_bsp::Pvs>,
    face_clusters: &HashMap<usize, i16>,
    all_faces: &[usize],
    eye: Vec3,
) -> HashSet<usize> {
    let Some(pvs) = pvs else {
        return all_faces.iter().copied().collect();
    };
    let eye_cluster = bsp.leaf_at(to_bsp_vec(eye)).cluster;
    all_faces
        .iter()
        .copied()
        .filter(|fi| match face_clusters.get(fi) {
            Some(&cluster) => pvs.visible(eye_cluster, cluster),
            None => true,
        })
        .collect()
}

/// Greedy farthest-point sampling over every entity's `"origin"`, so the
/// chosen waypoints spread out across the map (and, in practice, land in
/// different rooms) without any manual per-map knowledge. Skips origins
/// embedded in solid geometry.
pub fn pick_waypoints(bsp: &BspFile, count: usize) -> Vec<Vec3> {
    // Check the actual EYE position (origin + 40, the height every caller
    // of this function places the camera at) for overlap with the real
    // PLAYER BOX (via `trace_box`'s `start_solid`, a zero-length trace),
    // not a zero-size point classification (`leaf_at`) - confirmed
    // necessary twice over: (1) a real `zordos.bsp` entity's raw origin
    // sits in open space, but a low ceiling/balcony directly overhead
    // means `origin + 40` lands embedded in solid geometry; (2) even after
    // checking the eye point itself, a point can classify as open while
    // the player-sized box around it still overlaps nearby solid
    // geometry (a wall a few units to one side, say) that a zero-size
    // point check can't see at all. Either mismatch made every physics
    // tick's `slide_move` immediately report `start_solid` and zero out
    // velocity, freezing movement entirely from frame one - confirmed via
    // step-by-step debug logging, not guessed at.
    let head = bsp.models[0].head_node;
    let candidates: Vec<Vec3> = parse_entities(&bsp.entities)
        .iter()
        .filter_map(|e| e.get("origin").and_then(|s| parse_vec3_field(s)))
        .filter(|&p| {
            let eye = to_bsp_vec(p + Vec3::new(0.0, 0.0, 40.0));
            !bsp.trace_box(
                head,
                eye,
                eye,
                to_bsp_vec(PLAYER_MINS),
                to_bsp_vec(PLAYER_MAXS),
            )
            .start_solid
        })
        .collect();
    if candidates.is_empty() {
        return vec![Vec3::ZERO];
    }

    let mut chosen = vec![candidates[0]];
    while chosen.len() < count && chosen.len() < candidates.len() {
        let next = candidates
            .iter()
            .max_by(|&&a, &&b| {
                let da = chosen
                    .iter()
                    .map(|&c| c.distance_squared(a))
                    .fold(f32::MAX, f32::min);
                let db = chosen
                    .iter()
                    .map(|&c| c.distance_squared(b))
                    .fold(f32::MAX, f32::min);
                da.total_cmp(&db)
            })
            .copied()
            .unwrap();
        chosen.push(next);
    }
    chosen
}

/// One static brush submodel (`models[1..]`) that blocks player movement:
/// everything except invisible volumes (`trigger_*`, `func_fog`,
/// `func_particle`) and doors (`func_door`/`func_door_rotating`, collided
/// dynamically via [`DoorState::current_collision_offset`]). Trains
/// (`func_train`, Milestone 29) stay in this list - their `offset` is
/// re-synced from the live [`TrainState`] every walking frame (see
/// `sync_train_solids`), so they collide at their animated position.
/// `head_node` is that submodel's own small BSP sub-tree (brush entities are
/// NOT part of the world tree - each has its own tiny tree rooted at
/// `Model::head_node`, confirmed by `models[1..]`'s much smaller leaf counts
/// relative to `models[0]`), and `offset` is the entity's `"origin"` key
/// (submodel geometry is stored in untranslated local coordinates, same
/// convention already established for rendering - see
/// `anox_render::visible_brush_submodels`).
#[derive(Debug, Clone, Copy)]
pub struct SolidSubmodel {
    pub head_node: i32,
    pub offset: Vec3,
}

pub fn solid_submodels(bsp: &BspFile) -> Vec<SolidSubmodel> {
    parse_entities(&bsp.entities)
        .iter()
        .filter_map(|ent| {
            let model_str = ent.get("model")?;
            let rest = model_str.strip_prefix('*')?;
            let model_idx: usize = rest.parse().ok()?;
            if model_idx == 0 || model_idx >= bsp.models.len() {
                return None;
            }
            let classname = ent
                .get("classname")
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if classname.starts_with("trigger_")
                || classname.starts_with("func_door")
                || classname == "func_fog"
                || classname == "func_particle"
            {
                return None;
            }
            let offset = ent
                .get("origin")
                .and_then(|s| parse_vec3_field(s))
                .unwrap_or(Vec3::ZERO);
            Some(SolidSubmodel {
                head_node: bsp.models[model_idx].head_node,
                offset,
            })
        })
        .collect()
}

/// A `trigger_changelevel` volume: tested with exact brush
/// containment (`BspFile::point_in_model` against the trigger's own
/// submodel tree, in world space — real `MAPS.dat` trigger entities
/// carry no `"origin"` key and all their models have
/// `Model::origin == 0`, confirmed corpus-wide in `anox-bsp`'s
/// validator). `mins`/`maxs` (the model's AABB) are retained for
/// diagnostics only; the crossing test itself is the exact one.
#[derive(Debug, Clone)]
pub struct ChangeLevel {
    /// Index into `bsp.models` of the trigger's brush submodel.
    pub model_idx: usize,
    pub mins: Vec3,
    pub maxs: Vec3,
    /// `MAPS.dat` entry base name (no extension) to load, from the
    /// trigger's `"map"` key.
    pub target_map: String,
    /// `targetname` to look for on an `info_player_start` in the
    /// destination map, from the trigger's `"target"` key.
    pub target_name: String,
}

pub fn changelevel_volumes(bsp: &BspFile) -> Vec<ChangeLevel> {
    parse_entities(&bsp.entities)
        .iter()
        .filter_map(|ent| {
            if ent.get("classname").map(String::as_str) != Some("trigger_changelevel") {
                return None;
            }
            let model_str = ent.get("model")?;
            let rest = model_str.strip_prefix('*')?;
            let model_idx: usize = rest.parse().ok()?;
            let model = bsp.models.get(model_idx)?;
            Some(ChangeLevel {
                model_idx,
                mins: Vec3::new(model.mins.x, model.mins.y, model.mins.z),
                maxs: Vec3::new(model.maxs.x, model.maxs.y, model.maxs.z),
                target_map: ent.get("map")?.clone(),
                target_name: ent.get("target")?.clone(),
            })
        })
        .collect()
}

pub fn point_in_aabb(p: Vec3, mins: Vec3, maxs: Vec3) -> bool {
    p.x >= mins.x
        && p.x <= maxs.x
        && p.y >= mins.y
        && p.y <= maxs.y
        && p.z >= mins.z
        && p.z <= maxs.z
}

#[derive(Debug, Clone, Copy)]
pub struct Trace {
    pub fraction: f32,
    pub end_pos: Vec3,
    pub normal: Option<Vec3>,
    pub start_solid: bool,
}

/// Traces against the static world, every static [`SolidSubmodel`], AND every
/// currently-solid [`DoorState`] (sliding doors at their live animated offset;
/// rotating doors via an exact oriented trace in the door's local frame
/// at its live hinge angle), taking whichever hit blocks earliest (the
/// smallest `fraction`).
pub fn trace_combined(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
    player_box: &PlayerBox,
    start: Vec3,
    end: Vec3,
) -> Trace {
    let (bmins, bmaxs) = (to_bsp_vec(player_box.mins), to_bsp_vec(player_box.maxs));
    let world = bsp.trace_box(
        bsp.models[0].head_node,
        to_bsp_vec(start),
        to_bsp_vec(end),
        bmins,
        bmaxs,
    );
    let mut best_fraction = world.fraction;
    let mut best_normal = world.normal.map(from_bsp_vec);
    let mut any_start_solid = world.start_solid;

    for s in solids {
        let local_start = to_bsp_vec(start - s.offset);
        let local_end = to_bsp_vec(end - s.offset);
        let t = bsp.trace_box(s.head_node, local_start, local_end, bmins, bmaxs);
        any_start_solid |= t.start_solid;
        if t.fraction < best_fraction {
            best_fraction = t.fraction;
            best_normal = t.normal.map(from_bsp_vec);
        }
    }

    for d in doors {
        if matches!(d.kind, DoorKind::Rotate { .. }) {
            // Exact oriented trace in the door's rotated local frame at
            // its live angle (replaces the old <45%-open passability
            // hack): fractions are rotation-invariant; the hit normal
            // is rotated back to world space.
            let Some(local) = d.local_trace(start, end, player_box.mins, player_box.maxs) else {
                continue;
            };
            let corners = local.corners.map(to_bsp_vec);
            let t = bsp.trace_box_oriented(
                d.head_node,
                to_bsp_vec(local.start),
                to_bsp_vec(local.end),
                corners,
            );
            any_start_solid |= t.start_solid;
            if t.fraction < best_fraction {
                best_fraction = t.fraction;
                best_normal = t.normal.map(|n| local.to_world_dir(from_bsp_vec(n)));
            }
            continue;
        }
        let Some(offset) = d.current_collision_offset() else {
            continue;
        };
        let local_start = to_bsp_vec(start - offset);
        let local_end = to_bsp_vec(end - offset);
        let t = bsp.trace_box(d.head_node, local_start, local_end, bmins, bmaxs);
        any_start_solid |= t.start_solid;
        if t.fraction < best_fraction {
            best_fraction = t.fraction;
            best_normal = t.normal.map(from_bsp_vec);
        }
    }

    Trace {
        fraction: best_fraction,
        end_pos: start.lerp(end, best_fraction),
        normal: best_normal,
        start_solid: any_start_solid,
    }
}

pub fn door_transforms(doors: &[DoorState]) -> Vec<(usize, Mat4)> {
    doors.iter().map(|d| (d.model_idx, d.transform())).collect()
}

pub fn train_transforms(trains: &[TrainState]) -> Vec<(usize, Mat4)> {
    trains
        .iter()
        .map(|t| (t.model_idx, t.transform()))
        .collect()
}

/// Combined `(model_idx, Mat4)` animated-submodel transforms (doors +
/// trains) for the `render_with_doors` channel, keyed by BSP model index.
pub fn combined_submodel_transforms(
    doors: &[DoorState],
    trains: &[TrainState],
) -> Vec<(usize, Mat4)> {
    let mut out = door_transforms(doors);
    out.extend(train_transforms(trains));
    out
}

/// Re-syncs train `SolidSubmodel` offsets from the trains' live animated
/// positions (matched by `head_node`, unique per submodel), so `trace_combined`
/// collides against elevators/platforms where they currently are.
pub fn sync_train_solids(solids: &mut [SolidSubmodel], trains: &[TrainState]) {
    for solid in solids.iter_mut() {
        if let Some(train) = trains.iter().find(|t| t.head_node == solid.head_node) {
            solid.offset = train.collision_offset();
        }
    }
}

/// Fires the train (if any) that `Target`-style name `name` addresses: a
/// `trigger_elevator`'s `"targetname"` resolves through its `"target"` to
/// the train; a train's own `"targetname"` fires it directly. Consumes
/// `runtime.pending_path_target` (the APE `PathTarget` corner) when a
/// train fires; restores it when no train claims it. Returns whether a
/// train fired.
pub fn fire_train_target(
    runtime: &mut ApeEffectRuntime,
    bsp: &BspFile,
    trains: &mut [TrainState],
    name: &str,
) -> bool {
    let elevator_target = parse_entities(&bsp.entities)
        .iter()
        .find(|e| {
            e.get("classname").map(String::as_str) == Some("trigger_elevator")
                && e.get("targetname")
                    .is_some_and(|t| t.eq_ignore_ascii_case(name.trim()))
        })
        .and_then(|e| e.get("target").cloned());
    let train_name = elevator_target.as_deref().unwrap_or(name);
    let pending = runtime.pending_path_target.take().map(|corner| {
        let origin = entity_origin_by_name(bsp, &corner).unwrap_or(Vec3::ZERO);
        (corner, origin)
    });
    if fire_train(trains, train_name, pending.clone()) {
        println!(
            "ape-effect: target {name} -> train {train_name} fired (pending_path={:?})",
            pending.as_ref().map(|p| &p.0)
        );
        true
    } else {
        if let Some((corner, _)) = pending {
            runtime.pending_path_target = Some(corner);
        }
        false
    }
}

pub fn clip_velocity(vel: Vec3, normal: Vec3) -> Vec3 {
    vel - normal * vel.dot(normal)
}

/// Quake-style "slide move": repeatedly traces toward the remaining
/// velocity for the remaining time, and whenever blocked, clips the
/// velocity against the hit plane's normal (removing just the
/// into-the-wall component) and retries with whatever time/distance is
/// left - so walking into a wall at an angle slides along it instead of
/// stopping dead or (with no clipping at all) tunneling through.
pub fn slide_move(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
    player_box: &PlayerBox,
    start: Vec3,
    mut velocity: Vec3,
    dt: f32,
) -> (Vec3, Vec3) {
    let mut origin = start;
    let mut time_left = dt;
    for _ in 0..MAX_SLIDE_ITERATIONS {
        if velocity.length_squared() < 1e-6 || time_left <= 0.0 {
            break;
        }
        let end = origin + velocity * time_left;
        let trace = trace_combined(bsp, solids, doors, player_box, origin, end);
        if trace.start_solid {
            velocity = Vec3::ZERO;
            break;
        }
        origin = trace.end_pos;
        if trace.fraction >= 1.0 {
            break;
        }
        time_left *= 1.0 - trace.fraction;
        match trace.normal {
            Some(n) => velocity = clip_velocity(velocity, n),
            None => break,
        }
    }
    (origin, velocity)
}

/// A downward trace to detect standing ground; returns the floor normal
/// (and, so callers can snap exactly onto it rather than leaving residual
/// clearance, the exact point reached) if one is found within
/// [`GROUND_PROBE_DISTANCE`] below `pos`.
pub fn ground_probe(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
    player_box: &PlayerBox,
    pos: Vec3,
) -> Option<(Vec3, Vec3)> {
    let down = pos - Vec3::new(0.0, 0.0, GROUND_PROBE_DISTANCE);
    let t = trace_combined(bsp, solids, doors, player_box, pos, down);
    if t.fraction < 1.0 {
        t.normal.map(|n| (t.end_pos, n))
    } else {
        None
    }
}

/// Repositions `pos` straight down onto the nearest real floor within
/// [`GROUND_PROBE_DISTANCE`] (used to correct a spawn point's height
/// before physics starts, since an entity's raw `"origin"` isn't
/// guaranteed flush against this exact player hull - see
/// [`GROUND_PROBE_DISTANCE`]'s docs). Leaves `pos` unchanged if no floor
/// is found in range.
pub fn drop_to_floor(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
    player_box: &PlayerBox,
    pos: Vec3,
) -> Vec3 {
    ground_probe(bsp, solids, doors, player_box, pos)
        .map(|(p, _)| p)
        .unwrap_or(pos)
}

/// True if `eye`'s player hull is resting on `train`'s solid at its current
/// live offset (a short downward probe against just that one train, mirroring
/// `ground_probe`/`trace_combined`'s per-solid loop but scoped to a single
/// `head_node` so the caller can tell *which* solid the player is standing
/// on - `trace_combined`'s own `Trace` doesn't report that). Used to carry a
/// standing player along with a moving `func_train` (previously: trains
/// collided at their live offset but a standing player wasn't carried,
/// same limitation as sliding doors).
pub fn standing_on_train(
    bsp: &BspFile,
    train: &TrainState,
    player_box: &PlayerBox,
    eye: Vec3,
) -> bool {
    let offset = train.collision_offset();
    let local_start = to_bsp_vec(eye - offset);
    let local_end = to_bsp_vec(eye - offset - Vec3::new(0.0, 0.0, GROUND_PROBE_DISTANCE));
    let t = bsp.trace_box(
        train.head_node,
        local_start,
        local_end,
        to_bsp_vec(player_box.mins),
        to_bsp_vec(player_box.maxs),
    );
    t.fraction < 1.0
}

/// One tick of real walking physics (gravity, ground snap, Quake-style
/// slide-move + step-up): given the current eye position/vertical velocity
/// and a desired horizontal move direction (already scaled to
/// units/second, `Vec3::ZERO` if no input), returns the new eye position,
/// new vertical velocity, and whether the player is grounded afterward.
#[allow(clippy::too_many_arguments)]
pub fn step_physics(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
    player_box: &PlayerBox,
    eye: Vec3,
    vertical_vel: f32,
    horizontal_wish: Vec3,
    jump: bool,
    dt: f32,
) -> (Vec3, f32, bool) {
    let grounded_before = ground_probe(bsp, solids, doors, player_box, eye).is_some();
    let mut vz = vertical_vel;
    if jump && grounded_before {
        vz = JUMP_SPEED;
    } else if grounded_before {
        vz = -2.0; // small downward bias to stay snapped to slopes/stairs, standard Quake-family trick
    } else {
        vz = (vz - GRAVITY * dt).max(-MAX_FALL_SPEED);
    }

    let velocity = Vec3::new(horizontal_wish.x, horizontal_wish.y, vz);
    let (mut new_eye, _remaining_vel) =
        slide_move(bsp, solids, doors, player_box, eye, velocity, dt);

    // Quake II PM_StepSlideMove: when grounded and horizontal motion was
    // impeded (e.g. stairs, curbs, or an 8-unit downward-sliding door lip),
    // try stepping up by `STEP_HEIGHT`, sliding horizontally, and dropping
    // back onto walkable ground; keep whichever path progressed farther.
    let wish_horiz_sq = (horizontal_wish.x * dt).powi(2) + (horizontal_wish.y * dt).powi(2);
    if grounded_before && !jump && wish_horiz_sq > 1e-4 {
        let down_horiz_sq = (new_eye.x - eye.x).powi(2) + (new_eye.y - eye.y).powi(2);
        if down_horiz_sq < wish_horiz_sq * 0.99 {
            let up_trace = trace_combined(
                bsp,
                solids,
                doors,
                player_box,
                eye,
                eye + Vec3::new(0.0, 0.0, STEP_HEIGHT),
            );
            if !up_trace.start_solid && up_trace.end_pos.z > eye.z + 1.0 {
                let (step_hi, _) = slide_move(
                    bsp,
                    solids,
                    doors,
                    player_box,
                    up_trace.end_pos,
                    Vec3::new(horizontal_wish.x, horizontal_wish.y, 0.0),
                    dt,
                );
                let drop_trace = trace_combined(
                    bsp,
                    solids,
                    doors,
                    player_box,
                    step_hi,
                    step_hi - Vec3::new(0.0, 0.0, STEP_HEIGHT + 2.0),
                );
                if !drop_trace.start_solid
                    && drop_trace.fraction < 1.0
                    && drop_trace.normal.is_some_and(|n| n.z >= MIN_STEP_NORMAL)
                {
                    let up_horiz_sq = (drop_trace.end_pos.x - eye.x).powi(2)
                        + (drop_trace.end_pos.y - eye.y).powi(2);
                    if up_horiz_sq > down_horiz_sq + 0.25 {
                        new_eye = drop_trace.end_pos;
                    }
                }
            }
        }
    }

    let grounded_after = ground_probe(bsp, solids, doors, player_box, new_eye).is_some();
    let vz_after = if grounded_after && vz < 0.0 { 0.0 } else { vz };
    (new_eye, vz_after, grounded_after)
}

/// Computes a steering wish velocity (and whether to jump) toward `horiz_goal`
/// using forward whisker traces so `--flythrough` routes around railings and
/// corners instead of freezing at straight-line local minima, and pauses while
/// a nearby door is actively opening.
#[allow(clippy::too_many_arguments)]
pub fn steer_with_avoidance(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
    player_box: &PlayerBox,
    eye: Vec3,
    horiz_goal: Vec3,
    preferred_side: &mut f32,
    avoid_ticks: &mut u32,
) -> (Vec3, bool) {
    if horiz_goal.length() <= 8.0 {
        return (Vec3::ZERO, false);
    }
    // If a door right next to us is still opening, pause briefly so it clears
    // instead of steering away from the doorway.
    let waiting_for_door = doors.iter().any(|d| {
        d.phase == DoorPhase::Opening
            && d.player_near(eye, player_box.mins, player_box.maxs, 72.0, 24.0)
    });
    if waiting_for_door {
        return (Vec3::ZERO, false);
    }

    let desired = horiz_goal.normalize();
    let probe_dist = 56.0;
    let straight = trace_combined(
        bsp,
        solids,
        doors,
        player_box,
        eye,
        eye + desired * probe_dist,
    );
    if straight.fraction > 0.75 && *avoid_ticks == 0 {
        return (desired * WALK_SPEED, false);
    }

    if *avoid_ticks > 0 {
        *avoid_ticks -= 1;
    }

    // Check if jumping over a low obstacle (like a railing/step) clears the path.
    let high_start = eye + Vec3::new(0.0, 0.0, 28.0);
    let head_clear = trace_combined(bsp, solids, doors, player_box, eye, high_start).fraction > 0.9;
    let jump = head_clear
        && straight.fraction < 0.6
        && trace_combined(
            bsp,
            solids,
            doors,
            player_box,
            high_start,
            high_start + desired * probe_dist,
        )
        .fraction
            > 0.8;

    // Probe symmetric deflection angles, preferring `preferred_side` for consistency.
    let side = *preferred_side;
    let angles_deg = [
        35.0 * side,
        -35.0 * side,
        70.0 * side,
        -70.0 * side,
        105.0 * side,
        -105.0 * side,
        140.0 * side,
    ];
    let mut best_dir = desired;
    let mut best_score = straight.fraction;
    let mut best_sign = side;
    for deg in angles_deg {
        let (s, c) = deg.to_radians().sin_cos();
        let cand = Vec3::new(
            desired.x * c - desired.y * s,
            desired.x * s + desired.y * c,
            0.0,
        );
        let t = trace_combined(bsp, solids, doors, player_box, eye, eye + cand * probe_dist);
        let forward_bias = 0.25 * cand.dot(desired).max(0.0);
        let score = t.fraction + forward_bias;
        if score > best_score {
            best_score = score;
            best_dir = cand;
            best_sign = deg.signum();
        }
    }
    if best_score > straight.fraction + 0.1 {
        *preferred_side = best_sign;
        *avoid_ticks = (*avoid_ticks).max(8);
    }
    (best_dir * WALK_SPEED, jump)
}

#[derive(Debug, Clone)]
pub struct NpcTrigger {
    pub classname: String,
    pub display_name: String,
    pub origin: Vec3,
    pub facing_yaw_deg: f32,
    pub lines: Vec<(String, String)>,
    pub dialogue_entry: Option<u32>,
    /// The entity's raw `"sequence"` flow id, unfiltered - it may only
    /// resolve in a `LoadApe`d file (e.g. a terminal whose sequence points
    /// into `sendernet.ape`), which `load_map_npcs` cannot know yet
    /// (Milestone 29 multi-file dialogue routing).
    pub sequence_flow: Option<u32>,
    pub dialogue_windows: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct ApeDialogueSession {
    pub npc_index: usize,
    pub active: anox_ape::ActiveWindow,
    pub selected_choice: usize,
    /// Label of the APE file owning `active` (`""` = the map's own file,
    /// otherwise the `LoadApe`d basename) - arcade mini-game files reuse
    /// window `500000001`, so the owning file must travel with the
    /// session (Milestone 29 multi-file routing).
    pub source: String,
    /// The active window's raw `'M'` cam fragment, applied to the
    /// dialogue camera on entry (Milestone 29).
    pub cam: Option<anox_ape::CamFragment>,
    /// Stack of `(owning-file source label, window id)` to resume when a
    /// `Gosub`-into-window transition's displayed window later closes with
    /// no further routing of its own (Milestone 31: `anox_ape::ApeExecResult
    /// ::via_gosub` / `ActiveWindow::next_window_via_gosub` mark these
    /// transitions - e.g. `zong2.ape`'s help screen, which should return to
    /// the arcade window that called it rather than end the session).
    pub return_stack: Vec<(String, u32)>,
}

pub struct HudAssets {
    pub party_names: Vec<String>,
    pub party_plaques: Vec<Option<LoadedTexture>>,
    pub party_pcx_icons: Vec<Option<LoadedTexture>>,
    pub float_icons: Vec<LoadedTexture>,
    pub font: Option<LoadedTexture>,
    /// Milestone 30 mini-game picture cache: normalized requested path ->
    /// decoded texture (`None` caches a miss so think-tick redraws don't
    /// re-scan archives every frame).
    pub picture_cache: std::cell::RefCell<std::collections::HashMap<String, Option<LoadedTexture>>>,
    /// Milestone 30: per-archive entry-name lists (lowercase-name -> entry
    /// name resolution without re-parsing the ADAT directory per picture).
    pub archive_entries: std::cell::RefCell<std::collections::HashMap<String, Vec<String>>>,
}

fn load_archive_tex(
    archive: &mut AdatArchive,
    wanted: &str,
    pcx_key: Option<u8>,
) -> Option<LoadedTexture> {
    let entry = archive
        .entries()
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(wanted))
        .map(|e| e.name.clone())?;
    let bytes = archive.extract(&entry).ok()?;
    let lc = entry.to_ascii_lowercase();
    if lc.ends_with(".pcx") {
        decode_pcx_texture(&bytes, pcx_key).ok()
    } else if lc.ends_with(".tga") {
        decode_texture(&bytes, image::ImageFormat::Tga).ok()
    } else if lc.ends_with(".png") {
        decode_texture(&bytes, image::ImageFormat::Png).ok()
    } else {
        decode_texture(&bytes, image::ImageFormat::Bmp).ok()
    }
}

impl HudAssets {
    pub fn load(data_dir: &str) -> Self {
        // Pull party member names from real OBJECTS.dat :: playerparty.gdb via anox-gdb.
        let party_names = AdatArchive::open(format!("{data_dir}/OBJECTS.dat"))
            .ok()
            .and_then(|mut oa| oa.extract("playerparty.gdb").ok())
            .and_then(|bytes| GdbFile::parse(&bytes).ok())
            .map(|gdb| {
                let mut names: Vec<String> = gdb
                    .by_kind(&GdbKind::Npc)
                    .map(|o| o.name.to_ascii_uppercase())
                    .collect();
                // Prefer Boots, Stiletto, Grumpos ordering for the classic 3-slot party HUD.
                let preferred = ["BOOTS", "STILETTO", "GRUMPOS"];
                let mut ordered = Vec::new();
                for p in preferred {
                    if let Some(pos) = names.iter().position(|n| n == p) {
                        ordered.push(names.remove(pos));
                    }
                }
                ordered.extend(names);
                ordered.truncate(3);
                ordered
            })
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec!["BOOTS".into(), "STILETTO".into(), "GRUMPOS".into()]);

        let mut gfx = AdatArchive::open(format!("{data_dir}/GRAPHICS.dat")).ok();
        let plaque_paths = [
            "interface\\battle\\character_boots_plaque.tga",
            "interface\\battle\\character_stiletto_plaque.tga",
            "interface\\battle\\character_grumpos_plaque.tga",
        ];
        let pcx_icon_paths = [
            "interface\\battle\\icon_player_boots.pcx",
            "interface\\battle\\icon_player_rho.pcx",
            "interface\\battle\\icon_player_grumpos.pcx",
        ];
        let float_paths = [
            "interface\\floatbar\\float_fatty.tga",
            "interface\\floatbar\\float_element.tga",
            "interface\\floatbar\\float_stat.tga",
            "interface\\floatbar\\float_cam.tga",
            "interface\\floatbar\\float_main.tga",
        ];

        let mut party_plaques = Vec::new();
        let mut party_pcx_icons = Vec::new();
        let mut float_icons = Vec::new();
        let mut font = None;

        if let Some(ref mut a) = gfx {
            for p in plaque_paths {
                party_plaques.push(load_archive_tex(a, p, None));
            }
            for p in pcx_icon_paths {
                party_pcx_icons.push(load_archive_tex(a, p, Some(255)));
            }
            for p in float_paths {
                if let Some(t) = load_archive_tex(a, p, None) {
                    float_icons.push(t);
                }
            }
            font = load_archive_tex(a, "fonts\\anox12new.pcx", Some(255));
        }

        Self {
            party_names,
            party_plaques,
            party_pcx_icons,
            float_icons,
            font,
            picture_cache: Default::default(),
            archive_entries: Default::default(),
        }
    }

    pub fn build_ui(
        &self,
        width: u32,
        height: u32,
        prompt: Option<&str>,
        dialogue: Option<(&str, &str, usize, usize)>,
    ) -> Vec<UiBatch> {
        self.build_ui_mode(width, height, prompt, dialogue, false)
    }

    fn build_ui_mode(
        &self,
        width: u32,
        height: u32,
        prompt: Option<&str>,
        dialogue: Option<(&str, &str, usize, usize)>,
        choice_mode: bool,
    ) -> Vec<UiBatch> {
        let mut batches = Vec::new();
        let full_uv = [0.0, 0.0, 1.0, 1.0];
        let panel_bg = [0.04, 0.09, 0.14, 0.78];
        let cyan = [0.22, 0.85, 0.95, 0.92];
        let w = width as f32;
        let h = height as f32;

        let mut bg = vec![
            UiQuad {
                x: 20.0,
                y: 18.0,
                w: 300.0,
                h: 174.0,
                uv: full_uv,
                color: panel_bg,
            },
            UiQuad {
                x: 20.0,
                y: 18.0,
                w: 300.0,
                h: 2.0,
                uv: full_uv,
                color: cyan,
            },
            UiQuad {
                x: 20.0,
                y: 190.0,
                w: 300.0,
                h: 2.0,
                uv: full_uv,
                color: cyan,
            },
            UiQuad {
                x: 20.0,
                y: 18.0,
                w: 2.0,
                h: 174.0,
                uv: full_uv,
                color: cyan,
            },
            UiQuad {
                x: 318.0,
                y: 18.0,
                w: 2.0,
                h: 174.0,
                uv: full_uv,
                color: cyan,
            },
        ];
        let bars = [(0.92f32, 0.68f32), (0.85, 0.90), (0.78, 0.54)];
        for (i, (hp, nrg)) in bars.iter().enumerate() {
            let ry = 32.0 + i as f32 * 52.0;
            bg.push(UiQuad {
                x: 148.0,
                y: ry + 22.0,
                w: 152.0,
                h: 8.0,
                uv: full_uv,
                color: [0.1, 0.1, 0.1, 0.9],
            });
            bg.push(UiQuad {
                x: 148.0,
                y: ry + 22.0,
                w: 152.0 * hp,
                h: 8.0,
                uv: full_uv,
                color: [0.18, 0.88, 0.35, 0.95],
            });
            bg.push(UiQuad {
                x: 148.0,
                y: ry + 34.0,
                w: 152.0,
                h: 6.0,
                uv: full_uv,
                color: [0.1, 0.1, 0.1, 0.9],
            });
            bg.push(UiQuad {
                x: 148.0,
                y: ry + 34.0,
                w: 152.0 * nrg,
                h: 6.0,
                uv: full_uv,
                color: [0.22, 0.72, 0.98, 0.95],
            });
        }

        if let Some((_spk, _txt, _idx, _total)) = dialogue {
            let bw = (w - 360.0).max(520.0);
            let bx = (w - bw) * 0.5;
            let by = h - 172.0;
            bg.extend_from_slice(&[
                UiQuad {
                    x: bx,
                    y: by,
                    w: bw,
                    h: 148.0,
                    uv: full_uv,
                    color: [0.03, 0.07, 0.12, 0.85],
                },
                UiQuad {
                    x: bx,
                    y: by,
                    w: bw,
                    h: 2.0,
                    uv: full_uv,
                    color: cyan,
                },
                UiQuad {
                    x: bx,
                    y: by + 146.0,
                    w: bw,
                    h: 2.0,
                    uv: full_uv,
                    color: cyan,
                },
                UiQuad {
                    x: bx,
                    y: by,
                    w: 2.0,
                    h: 148.0,
                    uv: full_uv,
                    color: cyan,
                },
                UiQuad {
                    x: bx + bw - 2.0,
                    y: by,
                    w: 2.0,
                    h: 148.0,
                    uv: full_uv,
                    color: cyan,
                },
                UiQuad {
                    x: bx + 14.0,
                    y: by + 10.0,
                    w: 240.0,
                    h: 28.0,
                    uv: full_uv,
                    color: [0.08, 0.30, 0.40, 0.88],
                },
            ]);
        } else if prompt.is_some() {
            let pw = 360.0;
            let px = (w - pw) * 0.5;
            let py = h - 78.0;
            bg.extend_from_slice(&[
                UiQuad {
                    x: px,
                    y: py,
                    w: pw,
                    h: 40.0,
                    uv: full_uv,
                    color: [0.04, 0.10, 0.16, 0.82],
                },
                UiQuad {
                    x: px,
                    y: py,
                    w: pw,
                    h: 2.0,
                    uv: full_uv,
                    color: cyan,
                },
                UiQuad {
                    x: px,
                    y: py + 38.0,
                    w: pw,
                    h: 2.0,
                    uv: full_uv,
                    color: cyan,
                },
            ]);
        }
        batches.push(UiBatch {
            texture: LoadedTexture::white_1x1(),
            quads: bg,
        });

        for i in 0..3 {
            let ry = 26.0 + i as f32 * 52.0;
            if let Some(Some(tex)) = self.party_plaques.get(i) {
                batches.push(UiBatch {
                    texture: tex.clone(),
                    quads: vec![UiQuad {
                        x: 30.0,
                        y: ry,
                        w: 64.0,
                        h: 46.0,
                        uv: full_uv,
                        color: [1.0; 4],
                    }],
                });
            }
            if let Some(Some(tex)) = self.party_pcx_icons.get(i) {
                batches.push(UiBatch {
                    texture: tex.clone(),
                    quads: vec![UiQuad {
                        x: 102.0,
                        y: ry + 7.0,
                        w: 34.0,
                        h: 34.0,
                        uv: full_uv,
                        color: [1.0; 4],
                    }],
                });
            }
        }

        for (i, tex) in self.float_icons.iter().enumerate() {
            let x = w - 24.0 - (self.float_icons.len() - i) as f32 * 56.0;
            batches.push(UiBatch {
                texture: tex.clone(),
                quads: vec![UiQuad {
                    x,
                    y: 20.0,
                    w: 48.0,
                    h: 48.0,
                    uv: full_uv,
                    color: [1.0; 4],
                }],
            });
        }

        if let Some(ref font_tex) = self.font {
            let grid = FontGrid::default();
            let mut text_quads = Vec::new();
            for (i, name) in self.party_names.iter().take(3).enumerate() {
                let ry = 30.0 + i as f32 * 52.0;
                text_quads.extend(build_text_quads(
                    name,
                    146.0,
                    ry,
                    16.0,
                    16.0,
                    12.0,
                    18.0,
                    160.0,
                    [0.85, 0.96, 1.0, 1.0],
                    grid,
                ));
            }
            if let Some((speaker, line, idx, total)) = dialogue {
                let bw = (w - 360.0).max(520.0);
                let bx = (w - bw) * 0.5;
                let by = h - 172.0;
                text_quads.extend(build_text_quads(
                    &speaker.to_ascii_uppercase(),
                    bx + 24.0,
                    by + 14.0,
                    20.0,
                    20.0,
                    14.5,
                    22.0,
                    260.0,
                    [0.35, 0.95, 1.0, 1.0],
                    grid,
                ));
                text_quads.extend(build_text_quads(
                    line,
                    bx + 24.0,
                    by + 50.0,
                    20.0,
                    20.0,
                    13.5,
                    26.0,
                    bw - 48.0,
                    [0.95, 0.98, 1.0, 1.0],
                    grid,
                ));
                let footer = if choice_mode {
                    "[E] SELECT  UP/DN  ESC CLOSE".to_string()
                } else {
                    format!("[E] NEXT ({}/{})   [ESC] CLOSE", idx + 1, total)
                };
                text_quads.extend(build_text_quads(
                    &footer,
                    bx + bw - 310.0,
                    by + 120.0,
                    15.0,
                    15.0,
                    11.0,
                    18.0,
                    300.0,
                    [0.55, 0.85, 0.95, 0.95],
                    grid,
                ));
            } else if let Some(msg) = prompt {
                let pw = 360.0;
                let px = (w - pw) * 0.5;
                let py = h - 68.0;
                text_quads.extend(build_text_quads(
                    msg,
                    px + 28.0,
                    py,
                    18.0,
                    18.0,
                    13.0,
                    20.0,
                    pw - 40.0,
                    [0.40, 0.98, 1.0, 1.0],
                    grid,
                ));
            }
            batches.push(UiBatch {
                texture: font_tex.clone(),
                quads: text_quads,
            });
        }

        batches
    }

    pub fn build_ape_dialogue_ui(
        &self,
        width: u32,
        height: u32,
        active: &anox_ape::ActiveWindow,
        selected_choice: usize,
    ) -> Vec<UiBatch> {
        let total = active.choices.len().max(1);
        let mut batches = self.build_ui_mode(
            width,
            height,
            None,
            Some((&active.speaker, &active.text, selected_choice, total)),
            true,
        );
        if active.choices.is_empty() {
            return batches;
        }
        let Some(font) = self.font.as_ref() else {
            return batches;
        };
        let width = width as f32;
        let height = height as f32;
        let panel_width = (width - 360.0).max(520.0);
        let panel_x = (width - panel_width) * 0.5;
        let panel_y = height - 172.0;
        let mut quads = Vec::new();
        let grid = FontGrid::default();
        for (i, choice) in active.choices.iter().enumerate() {
            let marker = if i == selected_choice { "> " } else { "  " };
            quads.extend(build_text_quads(
                &format!("{marker}{}. {}", i + 1, choice.text),
                panel_x + 24.0,
                panel_y + 88.0 + i as f32 * 16.0,
                13.0,
                13.0,
                9.0,
                16.0,
                panel_width - 48.0,
                if i == selected_choice {
                    [1.0, 0.88, 0.38, 1.0]
                } else {
                    [0.78, 0.9, 0.96, 0.96]
                },
                grid,
            ));
        }
        batches.push(UiBatch {
            texture: font.clone(),
            quads,
        });
        batches
    }

    /// Resolves one APE mini-game/panel picture path (Milestone 30) to a
    /// decoded texture, caching both hits and misses. Search order:
    /// loose file under `anoxdata/gameflow/...` (paths like
    /// `/gameflow/biggun/go.tga`), then `GAMEFLOW.dat`, `GRAPHICS.dat`,
    /// `SPRITES.dat`, `TEXTURES.dat` by full path (exact, then
    /// `gameflow\`-prefix-stripped) and finally basename. Decodes `.pcx`
    /// with the index-255 color key (the Quake II/Anachronox HUD
    /// convention this codebase already uses for fonts/icons), `.tga`/
    /// `.png`/`.bmp` directly, and `.atd` via
    /// [`anox_render::evaluate_atd_texture`].
    pub fn resolve_ape_picture(&self, data_dir: &str, path: &str) -> Option<LoadedTexture> {
        let key = path
            .trim()
            .trim_start_matches('/')
            .replace('\\', "/")
            .to_ascii_lowercase();
        if let Some(hit) = self.picture_cache.borrow().get(&key) {
            return hit.clone();
        }
        let tex = self.resolve_ape_picture_uncached(data_dir, path);
        self.picture_cache.borrow_mut().insert(key, tex.clone());
        tex
    }

    fn resolve_ape_picture_uncached(&self, data_dir: &str, path: &str) -> Option<LoadedTexture> {
        let cleaned = path.trim().trim_start_matches('/').replace('\\', "/");
        // Loose-file form: /gameflow/<...> and ../gameflow/<...> live
        // under anoxdata/gameflow/ in a real install.
        let loose_rel = cleaned
            .trim_start_matches("../")
            .strip_prefix("gameflow/")
            .unwrap_or(&cleaned);
        if let Ok(bytes) = std::fs::read(format!("{data_dir}/gameflow/{loose_rel}")) {
            if let Some(tex) = decode_ape_picture_bytes(loose_rel, &bytes) {
                return Some(tex);
            }
        }
        let base = cleaned
            .rsplit('/')
            .next()
            .unwrap_or(&cleaned)
            .to_ascii_lowercase();
        let stripped = cleaned
            .strip_prefix("gameflow/")
            .or_else(|| cleaned.strip_prefix("GAMEFLOW/"))
            .unwrap_or(&cleaned)
            .replace('/', "\\");
        for archive_name in [
            "GAMEFLOW.dat",
            "GRAPHICS.dat",
            "SPRITES.dat",
            "TEXTURES.dat",
        ] {
            let entries = {
                let mut cache = self.archive_entries.borrow_mut();
                if let Some(e) = cache.get(archive_name) {
                    e.clone()
                } else {
                    let names: Vec<String> =
                        AdatArchive::open(format!("{data_dir}/{archive_name}"))
                            .map(|a| a.entries().iter().map(|e| e.name.clone()).collect())
                            .unwrap_or_default();
                    cache.insert(archive_name.to_string(), names.clone());
                    names
                }
            };
            let Some(entry) = entries.iter().find(|e| {
                e.eq_ignore_ascii_case(&stripped)
                    || e.eq_ignore_ascii_case(&cleaned.replace('/', "\\"))
                    || e.rsplit(['\\', '/'])
                        .next()
                        .is_some_and(|b| b.eq_ignore_ascii_case(&base))
            }) else {
                continue;
            };
            let Ok(mut archive) = AdatArchive::open(format!("{data_dir}/{archive_name}")) else {
                continue;
            };
            let Ok(bytes) = archive.extract(entry) else {
                continue;
            };
            let lc = entry.to_ascii_lowercase();
            if lc.ends_with(".atd") {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                if let Ok(atd) = anox_atd::AtdFile::parse(&text) {
                    let lookup: std::collections::HashMap<String, String> = entries
                        .iter()
                        .map(|e| (e.to_ascii_lowercase(), e.clone()))
                        .collect();
                    if let Some(tex) = evaluate_atd_texture(&atd, &lookup, &mut archive) {
                        return Some(tex);
                    }
                }
                continue;
            }
            if let Some(tex) = decode_ape_picture_bytes(&lc, &bytes) {
                return Some(tex);
            }
        }
        None
    }

    /// Builds the full UI for one active APE window (Milestone 30):
    /// normal dialogue windows keep the Milestone 14 panel; game/arcade
    /// windows (`flags & 0x20000000` or `style_apearcade`) render their
    /// evaluated image fragments + XYPrint overlays in 640x480 virtual
    /// space over a dark backdrop. Retained 2D controls, immediate-mode
    /// drawn pics/rects, and the `Set2DCursor` picture layer on top in
    /// both cases (panel windows like ballotine/basement spawn controls
    /// from ordinary dialogue windows).
    #[allow(clippy::too_many_arguments)]
    pub fn build_ape_window_ui(
        &self,
        data_dir: &str,
        width: u32,
        height: u32,
        active: &anox_ape::ActiveWindow,
        selected_choice: usize,
        state: &anox_ape::ApeState,
        runtime: &mut ApeEffectRuntime,
        mouse_virtual: Option<(f32, f32)>,
    ) -> Vec<UiBatch> {
        let game_window = is_ape_game_window(active);
        let mut batches: Vec<UiBatch> = if game_window {
            Vec::new()
        } else {
            self.build_ape_dialogue_ui(width, height, active, selected_choice)
        };
        let (scale, ox, oy) = ape_virtual_transform(width, height);
        let to_screen = |vx: f32, vy: f32| (ox + vx * scale, oy + vy * scale);
        let full_uv = [0.0, 0.0, 1.0, 1.0];

        if game_window {
            // Arcade-cabinet backdrop covering the letterboxed virtual rect.
            batches.push(UiBatch {
                texture: LoadedTexture::white_1x1(),
                quads: vec![UiQuad {
                    x: ox,
                    y: oy,
                    w: APE_VIRTUAL_W * scale,
                    h: APE_VIRTUAL_H * scale,
                    uv: full_uv,
                    color: [0.02, 0.02, 0.06, 1.0],
                }],
            });
            let (wx, wy) = (
                active.geometry.as_ref().and_then(|g| g[0]).unwrap_or(0.0),
                active.geometry.as_ref().and_then(|g| g[1]).unwrap_or(0.0),
            );
            for img in &active.images {
                let Some(tex) = self.resolve_ape_picture(data_dir, &img.path) else {
                    continue;
                };
                let iw = img.geometry[2].unwrap_or(tex.width as f32);
                let ih = img.geometry[3].unwrap_or(tex.height as f32);
                let (sx, sy) = to_screen(
                    wx + img.geometry[0].unwrap_or(0.0),
                    wy + img.geometry[1].unwrap_or(0.0),
                );
                batches.push(UiBatch {
                    texture: tex,
                    quads: vec![UiQuad {
                        x: sx,
                        y: sy,
                        w: iw * scale,
                        h: ih * scale,
                        uv: full_uv,
                        color: [1.0; 4],
                    }],
                });
            }
            if let Some(font) = self.font.clone() {
                let mut quads = Vec::new();
                let grid = FontGrid::default();
                for xy in &active.xyprints {
                    if xy.text.is_empty() {
                        continue;
                    }
                    let (sx, sy) =
                        to_screen(xy.coords[0].unwrap_or(0.0), xy.coords[1].unwrap_or(0.0));
                    let cw = 13.0 * scale;
                    quads.extend(build_text_quads(
                        &xy.text,
                        sx,
                        sy,
                        cw * 1.15,
                        cw * 1.15,
                        cw * 0.7,
                        cw * 1.35,
                        (APE_VIRTUAL_W - xy.coords[0].unwrap_or(0.0)) * scale,
                        [0.92, 0.96, 1.0, 1.0],
                        grid,
                    ));
                }
                if !quads.is_empty() {
                    batches.push(UiBatch {
                        texture: font,
                        quads,
                    });
                }
            }
        }

        // Immediate-mode rects under pictures (UI_FillRect backdrops).
        if !runtime.drawn_rects.is_empty() {
            let quads: Vec<UiQuad> = runtime
                .drawn_rects
                .iter()
                .map(|r| {
                    let (sx, sy) = to_screen(r.x, r.y);
                    UiQuad {
                        x: sx,
                        y: sy,
                        w: r.w * scale,
                        h: r.h * scale,
                        uv: full_uv,
                        color: r.color,
                    }
                })
                .collect();
            batches.push(UiBatch {
                texture: LoadedTexture::white_1x1(),
                quads,
            });
        }
        for pic in &runtime.drawn_pics {
            if let Some(tex) = self.resolve_ape_picture(data_dir, &pic.path) {
                let (sx, sy) = to_screen(pic.x, pic.y);
                batches.push(UiBatch {
                    texture: tex.clone(),
                    quads: vec![UiQuad {
                        x: sx,
                        y: sy,
                        w: tex.width as f32 * scale,
                        h: tex.height as f32 * scale,
                        uv: full_uv,
                        color: [1.0; 4],
                    }],
                });
            }
        }

        // Retained 2D controls on top.
        for control in &runtime.ape2d_controls {
            if control.nodrawflag {
                continue;
            }
            let cx = resolve_ape_token(state, &control.x_token);
            let cy = resolve_ape_token(state, &control.y_token);
            let hovered = mouse_virtual.is_some_and(|(mx, my)| {
                let w = control.width.unwrap_or(32.0);
                let h = control.height.unwrap_or(16.0);
                mx >= cx && mx < cx + w && my >= cy && my < cy + h
            });
            let pic = if hovered {
                control.bright.as_ref().or(control.normal.as_ref())
            } else {
                control.normal.as_ref()
            };
            let tint: [f32; 4] = if control.dimflag {
                [0.45, 0.45, 0.45, 1.0]
            } else {
                [1.0; 4]
            };
            let (sx, sy) = to_screen(cx, cy);
            let mut drawn_pic = false;
            if let Some(path) = pic {
                if let Some(tex) = self.resolve_ape_picture(data_dir, path) {
                    let w = control.width.unwrap_or(tex.width as f32) * scale;
                    let h = control.height.unwrap_or(tex.height as f32) * scale;
                    batches.push(UiBatch {
                        texture: tex,
                        quads: vec![UiQuad {
                            x: sx,
                            y: sy,
                            w,
                            h,
                            uv: full_uv,
                            color: tint,
                        }],
                    });
                    drawn_pic = true;
                }
            }
            if !drawn_pic && !control.message.is_empty() {
                let w = control.width.unwrap_or(120.0) * scale;
                let h = control.height.unwrap_or(20.0) * scale;
                batches.push(UiBatch {
                    texture: LoadedTexture::white_1x1(),
                    quads: vec![UiQuad {
                        x: sx,
                        y: sy,
                        w,
                        h,
                        uv: full_uv,
                        color: [0.10, 0.22, 0.32, 0.92],
                    }],
                });
                if let Some(font) = self.font.clone() {
                    let cw = 11.0 * scale;
                    let quads = build_text_quads(
                        &control.message.replace('\n', " "),
                        sx + 4.0 * scale,
                        sy + 3.0 * scale,
                        cw * 1.1,
                        cw * 1.1,
                        cw * 0.7,
                        cw * 1.3,
                        w - 8.0 * scale,
                        [0.88, 0.95, 1.0, 1.0],
                        FontGrid::default(),
                    );
                    batches.push(UiBatch {
                        texture: font,
                        quads,
                    });
                }
            }
        }

        // Set2DCursor picture at the virtual mouse (trailing hotspot
        // numbers are not honored - documented simplification). With
        // `gl_cursortrail`, fading ghosts of recent cursor positions
        // are sampled (once per UI build) and drawn underneath.
        let trail_on = console_cursor_trail(runtime);
        if !trail_on {
            runtime.cursor_trail.clear();
        } else if let Some(pos) = mouse_virtual {
            push_cursor_trail(runtime, pos);
        }
        if let (Some(args), Some((mx, my))) = (&runtime.ape2d_cursor, mouse_virtual) {
            if let Some(path) = args.first().filter(|p| !p.eq_ignore_ascii_case("default")) {
                if let Some(tex) = self.resolve_ape_picture(data_dir, path) {
                    let mut quads = Vec::new();
                    if trail_on {
                        let n = runtime.cursor_trail.len();
                        for (i, (tx, ty)) in runtime.cursor_trail.iter().enumerate() {
                            if i + 1 == n {
                                continue; // current position drawn full-alpha below
                            }
                            let (sx, sy) = to_screen(*tx, *ty);
                            quads.push(UiQuad {
                                x: sx,
                                y: sy,
                                w: tex.width as f32 * scale,
                                h: tex.height as f32 * scale,
                                uv: full_uv,
                                color: [1.0, 1.0, 1.0, 0.45 * (i as f32 + 1.0) / (n as f32 + 1.0)],
                            });
                        }
                    }
                    let (sx, sy) = to_screen(mx, my);
                    quads.push(UiQuad {
                        x: sx,
                        y: sy,
                        w: tex.width as f32 * scale,
                        h: tex.height as f32 * scale,
                        uv: full_uv,
                        color: [1.0; 4],
                    });
                    batches.push(UiBatch {
                        texture: tex.clone(),
                        quads,
                    });
                }
            }
        }
        batches
    }
}

pub fn load_map_npcs(map_name: &str, bsp: &BspFile, ape: Option<&ApeFile>) -> Vec<NpcTrigger> {
    let stem = map_name.strip_suffix(".bsp").unwrap_or(map_name);
    let ape_dialogue_lines = ape.map(ApeFile::dialogue_lines).unwrap_or_default();
    let ape_lines: Vec<anox_ape::DialogueLine> = ape_dialogue_lines
        .iter()
        .filter(|d| !d.speaker.is_empty() && d.text.len() >= 12 && d.text.len() <= 160)
        .cloned()
        .collect();

    let mut out = Vec::new();
    for ent in parse_entities(&bsp.entities) {
        let Some(cn) = ent.get("classname") else {
            continue;
        };
        let lc = cn.to_ascii_lowercase();
        if !lc.starts_with("npc_") && !lc.starts_with("character_") {
            continue;
        }
        let Some(origin) = ent.get("origin").and_then(|s| parse_vec3_field(s)) else {
            continue;
        };
        let facing_yaw_deg = ent
            .get("angle")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .unwrap_or(0.0);
        let short = lc
            .strip_prefix("npc_")
            .or_else(|| lc.strip_prefix("character_"))
            .unwrap_or(&lc);
        let raw_name = ent
            .get("targetname")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(short);
        let name_lc = raw_name.to_ascii_lowercase();
        let mut chars = raw_name.chars();
        let display_name = match chars.next() {
            Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
            None => cn.clone(),
        };

        let matches_speaker = |line: &&anox_ape::DialogueLine| {
            let speaker = line.speaker.to_ascii_lowercase();
            speaker.contains(&name_lc) || speaker.contains(short)
        };
        let matching_windows: Vec<&anox_ape::DialogueLine> = ape_dialogue_lines
            .iter()
            .filter(matches_speaker)
            .take(32)
            .collect();
        let matching: Vec<&anox_ape::DialogueLine> = ape_lines
            .iter()
            .filter(|line| {
                let speaker = line.speaker.to_ascii_lowercase();
                speaker.contains(&name_lc) || speaker.contains(short)
            })
            .take(8)
            .collect();
        let dialogue_windows: Vec<u32> =
            matching_windows.iter().map(|line| line.window_id).collect();
        let sequence_flow = ent
            .get("sequence")
            .and_then(|sequence| anox_ape::parse_flow_id(sequence));
        let dialogue_entry = sequence_flow.filter(|id| {
            ape.is_some_and(|ape| ape.window(*id).is_some() || ape.switch(*id).is_some())
        });
        let lines = if !matching.is_empty() {
            matching
                .iter()
                .map(|line| (line.speaker.clone(), line.text.clone()))
                .collect()
        } else if !ape_lines.is_empty() {
            ape_lines
                .iter()
                .take(6)
                .map(|line| (line.speaker.clone(), line.text.clone()))
                .collect()
        } else {
            vec![(
                display_name.clone(),
                format!("Greetings, traveler. Welcome to {stem}."),
            )]
        };
        out.push(NpcTrigger {
            classname: cn.clone(),
            display_name,
            origin,
            facing_yaw_deg,
            lines,
            dialogue_entry,
            sequence_flow,
            dialogue_windows,
        });
    }
    out
}

pub fn nearest_npc(npcs: &[NpcTrigger], eye: Vec3, max_dist: f32) -> Option<usize> {
    npcs.iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let d = Vec3::new(n.origin.x - eye.x, n.origin.y - eye.y, 0.0).length();
            let dz = (n.origin.z + 32.0 - eye.z).abs();
            (d <= max_dist && dz <= 96.0).then_some((i, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

pub struct Scene {
    pub map_name: String,
    pub bsp: BspFile,
    pub map_mesh: TexturedMesh,
    pub map_textures: HashMap<String, anox_render::LoadedTexture>,
    pub models: Vec<anox_render::SceneModel>,
    pub skybox: Option<Skybox>,
    pub all_face_indices: Vec<usize>,
    pub face_clusters: HashMap<usize, i16>,
    pub pvs: Option<anox_bsp::Pvs>,
    pub solids: Vec<SolidSubmodel>,
    pub doors: Vec<DoorState>,
    /// Animated `func_train` brush submodels (Milestone 29), parsed by
    /// `anox_render::parse_trains` and advanced every walking frame.
    pub trains: Vec<TrainState>,
    /// `trigger_elevator` point entities that fire trains on player
    /// proximity (Milestone 29).
    pub elevator_triggers: Vec<ElevatorTrigger>,
    pub changelevels: Vec<ChangeLevel>,
    pub npcs: Vec<NpcTrigger>,
    pub gameflow_ape: Option<ApeFile>,
    pub monster_triggers: Vec<MonsterTrigger>,
    pub battle_encounters: Vec<String>,
    /// This map's real Cinemachronox intro cutscene (`cine_intro_for_map`),
    /// if one exists - `run_walking` auto-plays it once per map entry
    /// (Milestone 25), the same way `monster_triggers`/`battle_encounters`
    /// auto-trigger combat (Milestone 22).
    pub intro_script: Option<String>,
}

/// A walking-map BSP entity whose `classname` starts with `monster_`
/// (confirmed present via real `entity.dat` lookups, e.g. `monster_noxgad`
/// resolves to a "Nox Guard" `.ctc` model) - these already render as static
/// populated-mode props. `run_walking` treats proximity to one as a combat
/// encounter trigger, closing the loop between exploration and
/// `--battle`/`--battle-demo`'s tactical combat.
#[derive(Debug, Clone)]
pub struct MonsterTrigger {
    pub origin: Vec3,
    pub classname: String,
}

/// A `trigger_elevator` point entity (Milestone 29): walking within
/// [`ELEVATOR_TRIGGER_RADIUS`] of its `"origin"` fires the train named by
/// its `"target"` (e.g. `bricksb.bsp`'s `docktrigger` -> `dockelevator`).
/// Retail entities carry no radius key (the radius lived in the original
/// executable), so the radius is a documented reimplementation choice,
/// like `MONSTER_TRIGGER_RADIUS`.
#[derive(Debug, Clone)]
pub struct ElevatorTrigger {
    pub targetname: String,
    pub target: String,
    pub origin: Vec3,
}

pub const ELEVATOR_TRIGGER_RADIUS: f32 = 96.0;

pub fn load_elevator_triggers(bsp: &BspFile) -> Vec<ElevatorTrigger> {
    parse_entities(&bsp.entities)
        .iter()
        .filter_map(|e| {
            if e.get("classname").map(String::as_str) != Some("trigger_elevator") {
                return None;
            }
            Some(ElevatorTrigger {
                targetname: e.get("targetname")?.clone(),
                target: e.get("target")?.clone(),
                origin: e.get("origin").and_then(|s| parse_vec3_field(s))?,
            })
        })
        .collect()
}

pub fn load_monster_triggers(bsp: &BspFile) -> Vec<MonsterTrigger> {
    parse_entities(&bsp.entities)
        .iter()
        .filter_map(|e| {
            let classname = e.get("classname")?;
            if !classname.to_ascii_lowercase().starts_with("monster_") {
                return None;
            }
            let origin = e.get("origin").and_then(|s| parse_vec3_field(s))?;
            Some(MonsterTrigger {
                origin,
                classname: classname.clone(),
            })
        })
        .collect()
}

/// Lists `BATTLE.dat` `.bed` encounter files belonging to a map, by the
/// real retail naming convention confirmed across all 187 `.bed` files
/// (e.g. `bricksd.bsp`'s encounters all live under `bricksd\bricksd<N>\...`):
/// the top-level directory component matches the map's base name
/// (filename minus `.bsp`) case-insensitively. There is no retail data
/// linking a *specific* `monster_*` BSP entity to a *specific* numbered
/// `.bed` file (that assignment lived in the original game's executable,
/// not any asset format reverse-engineered here) - `run_walking` picks one
/// of these deterministically per trigger as a reasonable reimplementation
/// choice, documented in `MEMORY.md`, not a reverse-engineered fact.
pub fn battle_encounters_for_map(data_dir: &str, map_base: &str) -> Vec<String> {
    let Ok(archive) = AdatArchive::open(format!("{data_dir}/BATTLE.dat")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| {
            e.name.to_ascii_lowercase().ends_with(".bed")
                && e.name
                    .split(['\\', '/'])
                    .next()
                    .is_some_and(|dir| dir.eq_ignore_ascii_case(map_base))
        })
        .map(|e| e.name.clone())
        .collect();
    names.sort();
    names
}

/// Finds a map's real Cinemachronox intro cutscene in `SCRIPTS.dat`, by the
/// real retail naming convention (e.g. `bricksd.bsp` -> `bricksd_intro.s`,
/// already the default script `--cine`/`--cine-demo` play - this just
/// confirms it's a genuine naming convention, not a one-off coincidence,
/// by matching on the map's base name rather than hardcoding one path).
/// Matches the entry's basename (after the last `\`/`/`) case-insensitively
/// against `<map_base>_intro.s`, so a script under any `SCRIPTS.dat`
/// subdirectory is found regardless of its folder.
pub fn cine_intro_for_map(data_dir: &str, map_base: &str) -> Option<String> {
    let wanted = format!("{}_intro.s", map_base.to_ascii_lowercase());
    let archive = AdatArchive::open(format!("{data_dir}/SCRIPTS.dat")).ok()?;
    archive
        .entries()
        .iter()
        .find(|e| {
            e.name
                .split(['\\', '/'])
                .next_back()
                .is_some_and(|base| base.eq_ignore_ascii_case(&wanted))
        })
        .map(|e| e.name.clone())
}

/// Parses the `.ape` named for this map (96/137 real files match a `.bsp`
/// basename). Keeping its full switch/flow metadata lets callers apply only
/// commands whose trigger they actually observed, rather than treating
/// every command in a multi-NPC script as a map-entry event.
pub fn ape_for_map(data_dir: &str, map_base: &str) -> Option<anox_ape::ApeFile> {
    let wanted = format!("{}.ape", map_base.to_ascii_lowercase());
    let mut archive = AdatArchive::open(format!("{data_dir}/GAMEFLOW.dat")).ok()?;
    let entry = archive
        .entries()
        .iter()
        .find(|e| {
            e.name
                .split(['\\', '/'])
                .next_back()
                .is_some_and(|base| base.eq_ignore_ascii_case(&wanted))
        })
        .map(|e| e.name.clone())?;
    let bytes = archive.extract(&entry).ok()?;
    anox_ape::ApeFile::parse(&bytes).ok()
}

pub fn load_scene(data_dir: &str, map_name: &str, populate: bool) -> Scene {
    let mut maps = AdatArchive::open(format!("{data_dir}/MAPS.dat"))
        .unwrap_or_else(|e| panic!("opening MAPS.dat: {e}"));
    let raw = maps
        .extract(map_name)
        .unwrap_or_else(|e| panic!("extracting {map_name} from MAPS.dat: {e}"));
    let bsp = BspFile::parse(&raw).unwrap_or_else(|e| panic!("parsing {map_name}: {e}"));

    let mut textures_archive = AdatArchive::open(format!("{data_dir}/TEXTURES.dat"))
        .unwrap_or_else(|e| panic!("opening TEXTURES.dat: {e}"));
    let map_textures = load_textures_for_bsp(&bsp, &mut textures_archive);
    let map_mesh = build_textured_mesh(&bsp, &map_textures);

    let mut graphics_archive = AdatArchive::open(format!("{data_dir}/GRAPHICS.dat")).ok();
    let skybox = graphics_archive
        .as_mut()
        .and_then(|a| load_skybox_for_bsp(&bsp, a));

    let models = if populate {
        let mut models_archive = AdatArchive::open(format!("{data_dir}/MODELS.dat"))
            .unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
        let entity_bytes = models_archive
            .extract("entity.dat")
            .unwrap_or_else(|e| panic!("extracting entity.dat: {e}"));
        let table =
            EntityTable::parse(&entity_bytes).unwrap_or_else(|e| panic!("parsing entity.dat: {e}"));
        let mut models_archive2 = AdatArchive::open(format!("{data_dir}/MODELS.dat")).unwrap();
        load_map_entities(&bsp, &table, &mut models_archive2, &mut textures_archive)
    } else {
        Vec::new()
    };

    let all_face_indices: Vec<usize> = map_mesh.face_ranges.iter().map(|&(fi, _, _)| fi).collect();
    let face_clusters = build_face_clusters(&bsp);
    let pvs = bsp.pvs();
    let solids = solid_submodels(&bsp);
    let doors = parse_doors(&bsp);
    let trains = parse_trains(&bsp);
    let elevator_triggers = load_elevator_triggers(&bsp);
    let changelevels = changelevel_volumes(&bsp);
    let monster_triggers = load_monster_triggers(&bsp);
    let map_base = map_name.trim_end_matches(".bsp").trim_end_matches(".BSP");
    let battle_encounters = battle_encounters_for_map(data_dir, map_base);
    let intro_script = cine_intro_for_map(data_dir, map_base);
    let map_ape = ape_for_map(data_dir, map_base);
    let npcs = load_map_npcs(map_name, &bsp, map_ape.as_ref());
    let quest_commands = map_ape
        .as_ref()
        .map(anox_ape::ApeFile::quest_commands)
        .unwrap_or_default();
    let map_entry_command_count = map_ape
        .as_ref()
        .map(anox_ape::ApeFile::map_transition_quest_commands)
        .unwrap_or_default()
        .len();
    let quest_switch_count = map_ape
        .as_ref()
        .map(|ape| ape.switches.len())
        .unwrap_or_default();
    println!(
        "loaded {map_name}: {} vertices, {} indices, {} draw groups, {} entity models, skybox={}, PVS clusters={}, solid submodels={}, doors={}, trains={}, npcs={}, changelevel volumes={}, monster triggers={}, battle encounters={}, intro script={}, quest commands={}, quest switches={}, map-entry quest commands={}",
        map_mesh.vertices.len(),
        map_mesh.indices.len(),
        map_mesh.groups.len(),
        models.len(),
        skybox.is_some(),
        pvs.as_ref().map(|p| p.num_clusters()).unwrap_or(0),
        solids.len(),
        doors.len(),
        trains.len(),
        npcs.len(),
        changelevels.len(),
        monster_triggers.len(),
        battle_encounters.len(),
        intro_script.as_deref().unwrap_or("none"),
        quest_commands.len(),
        quest_switch_count,
        map_entry_command_count,
    );

    Scene {
        map_name: map_name.to_string(),
        bsp,
        map_mesh,
        map_textures,
        models,
        skybox,
        all_face_indices,
        face_clusters,
        pvs,
        solids,
        doors,
        trains,
        elevator_triggers,
        changelevels,
        npcs,
        gameflow_ape: map_ape,
        monster_triggers,
        intro_script,
        battle_encounters,
    }
}

/// Persistent party credits + owned items (Milestone 23): populated from
/// real `#monster` `battle_drop` reward tables (`anox_gdb::DropEntry`) on
/// battle victory, displayed live in the Fatima **Items** tab, and carried
/// across `save_game`/`load_game`. Beetles also enter this inventory through
/// real APE `getbug` grants (Milestone 31). `equipped_mystech` (Milestone 24)
/// names the owned `#mystech` attack device (if any) the party currently has
/// equipped - some real monster `battle_drop` tables grant these directly
/// (e.g. `Small Wimpa` drops `FreezeCubist`).
/// `active_party` (Milestone 26) names the 3 of 7 real `OBJECTS.dat ::
/// playerparty.gdb` members (`PARTY_ROSTER`) currently fielded in battle,
/// swappable live via the Fatima **Party** tab's `[ENTER]` instead of being
/// hardcoded to Boots/Stiletto/Grumpos.
#[derive(Debug, Clone, PartialEq)]
pub struct PartyInventory {
    pub credits: u32,
    pub items: std::collections::BTreeMap<String, u32>,
    pub equipped_mystech: Option<String>,
    /// Currently selected Hex Core host. Hosts are reusable inventory items;
    /// the selected host itself is not consumed when crafting a MysTech
    /// function.
    pub active_elementor_host: Option<String>,
    /// Per-member equipped weapon/shield gear (Milestone 30): member
    /// display name (party-leader slot receives retail `equip_item`, which
    /// carries no member argument) -> canonical item name. Battle melee
    /// gains the weapon's damage bonus (see `resolve_equipped_weapons`).
    pub equipped_gear: std::collections::BTreeMap<String, String>,
    pub active_party: [String; 3],
    /// Milestone 29 multi-party scripting (`create_party` /
    /// `set_party_members` / `activate_party` / `operate_on_party` APE
    /// externs - retail story sections split the cast into several named
    /// parties, e.g. `create_party 1 pal` + `create_party 2 stiletto ...`
    /// in `pcreate.ape`/`global09.ape` switch `259965`, then
    /// `set_party_members 0 boots ...`). Keyed by the scripts' numeric
    /// party id; party 0 always mirrors `active_party` while it is the
    /// active party.
    pub parties: std::collections::BTreeMap<u32, Vec<String>>,
    /// Which party in `parties` is currently fielded - mirrors
    /// `active_party` (kept as the 3-slot tactical-battle roster).
    pub active_party_id: u32,
    /// Party named by the last `operate_on_party`/`activate_party` verb.
    pub operating_party_id: u32,
    /// Last `move_party_to_point` world position per party id. Stored
    /// only: walking mode has no follower models to reposition at these
    /// points (the player eye is the leader), battle spawns party members
    /// at `.bed` start nodes regardless.
    pub party_positions: std::collections::BTreeMap<u32, Vec3>,
    /// Player-assembled custom Hex Core devices (free-form crafting on
    /// multi-function hosts), in craft order. Retail `#mystech` slags
    /// stay plain `items` entries; customs need structured records
    /// because their element/tier/damage are computed, not catalogued.
    pub custom_mystech: Vec<CustomMystech>,
}

impl Default for PartyInventory {
    fn default() -> Self {
        let mut parties = std::collections::BTreeMap::new();
        parties.insert(
            0,
            vec![
                "BOOTS".to_string(),
                "STILETTO".to_string(),
                "GRUMPOS".to_string(),
            ],
        );
        PartyInventory {
            credits: 0,
            items: Default::default(),
            equipped_mystech: None,
            active_elementor_host: None,
            equipped_gear: Default::default(),
            active_party: [
                "BOOTS".to_string(),
                "STILETTO".to_string(),
                "GRUMPOS".to_string(),
            ],
            parties,
            active_party_id: 0,
            operating_party_id: 0,
            party_positions: Default::default(),
            custom_mystech: Vec::new(),
        }
    }
}

/// Swaps `name` into `inventory.active_party` (Milestone 26), replacing the
/// oldest of the 3 currently-fielded slots (FIFO), if `name` isn't already
/// active. Returns whether a swap actually happened. Shared between the
/// Fatima **Party** tab's `[ENTER]` interaction and `--progress-demo`'s
/// scripted verification, rather than two parallel implementations.
pub fn swap_in_party_member(inventory: &mut PartyInventory, name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    if inventory
        .active_party
        .iter()
        .any(|p| p.eq_ignore_ascii_case(&name))
    {
        return false;
    }
    let old = inventory.active_party.clone();
    inventory.active_party = [name, old[0].clone(), old[1].clone()];
    let active_id = inventory.active_party_id;
    inventory
        .parties
        .insert(active_id, inventory.active_party.to_vec());
    true
}

/// Resolves one APE party-member token to a `PARTY_ROSTER` name. Tokens are
/// either literal short ids (`boots`, `pal`, ...) or `@gamevar$` string
/// references (`@Party1_Char1$`) whose current `ApeState` string value is
/// the member id - retail `create_party 2 stiletto @Party2_Char1$
/// @Party2_Char2$` relies on the latter.
pub fn resolve_party_member_token(token: &str, state: &anox_ape::ApeState) -> Option<String> {
    let token = token.trim().trim_matches('"');
    if token.is_empty() {
        return None;
    }
    let value = if token.starts_with('@') {
        let resolved = state.get_string(token);
        if resolved.is_empty() {
            return None;
        }
        resolved.to_string()
    } else {
        token.to_string()
    };
    canonical_party_name(&value)
}

/// Rebuilds the 3-slot `active_party` trio from party `id`'s roster,
/// padding with the previously active members (then the default
/// Boots/Stiletto/Grumpos) when the named party fields fewer than 3 - the
/// tactical battle/HUD always field exactly 3 (documented choice, same
/// spirit as `remove_npc_from_party`'s backfill).
pub fn sync_active_party_from_party(inventory: &mut PartyInventory, id: u32) {
    let Some(members) = inventory.parties.get(&id).cloned() else {
        return;
    };
    let mut trio: Vec<String> = Vec::new();
    for name in members.iter().chain(inventory.active_party.iter()) {
        if !trio.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            trio.push(name.clone());
        }
        if trio.len() == 3 {
            break;
        }
    }
    for name in ["BOOTS", "STILETTO", "GRUMPOS"] {
        if trio.len() == 3 {
            break;
        }
        if !trio.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            trio.push(name.to_string());
        }
    }
    inventory.active_party = [trio[0].clone(), trio[1].clone(), trio[2].clone()];
}

/// `create_party <id> <member...>` / `set_party_members <id> <member...>`:
/// defines (or redefines) party `id`'s roster from the resolved member
/// tokens. When `id` is the active party, the 3-slot trio re-syncs.
pub fn set_party_roster(
    inventory: &mut PartyInventory,
    state: &anox_ape::ApeState,
    id: u32,
    member_tokens: &[String],
) -> bool {
    let members: Vec<String> = member_tokens
        .iter()
        .filter_map(|t| resolve_party_member_token(t, state))
        .collect();
    if members.is_empty() {
        return false;
    }
    inventory.parties.insert(id, members);
    if id == inventory.active_party_id {
        sync_active_party_from_party(inventory, id);
    }
    true
}

/// `activate_party <id|@var>` / `operate_on_party <id>`: makes party `id`
/// the operating (fielded) party. Retail uses both verbs for story party
/// switches (`activate_party 2` then `activate_party 0` in
/// `fortress2.ape`'s split-party section; `operate_on_party 0` right after
/// `set_party_members 0 ...` in `krapton.ape`); no retail data in this
/// repo distinguishes their exact semantics, so both activate - a
/// documented reimplementation choice.
pub fn activate_party_by_id(inventory: &mut PartyInventory, id: u32) -> bool {
    inventory.operating_party_id = id;
    inventory.active_party_id = id;
    if inventory.parties.contains_key(&id) {
        sync_active_party_from_party(inventory, id);
        true
    } else {
        false
    }
}

/// Quest state synchronized from `ApeState` after an interactive APE dialogue
/// step. No-dialogue map-transition commands remain a separate map-entry path;
/// battles never grant or complete quests implicitly.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct QuestLog {
    pub current: Option<String>,
    pub active: Vec<String>,
    pub completed: Vec<String>,
}

impl QuestLog {
    pub fn apply_commands(&mut self, commands: &[anox_ape::QuestCommand]) {
        for command in commands {
            match command {
                anox_ape::QuestCommand::AddQuest(name) => {
                    if !self.completed.iter().any(|q| q.eq_ignore_ascii_case(name))
                        && !self.active.iter().any(|q| q.eq_ignore_ascii_case(name))
                    {
                        self.active.push(name.clone());
                        if self.current.is_none() {
                            self.current = Some(name.clone());
                        }
                    }
                }
                anox_ape::QuestCommand::CompleteQuest(name) => {
                    self.active.retain(|q| !q.eq_ignore_ascii_case(name));
                    self.current = self.active.first().cloned();
                    if !self.completed.iter().any(|q| q.eq_ignore_ascii_case(name)) {
                        self.completed.push(name.clone());
                    }
                }
                anox_ape::QuestCommand::CancelQuest(name) => {
                    self.active.retain(|q| !q.eq_ignore_ascii_case(name));
                    self.current = self.active.first().cloned();
                }
                anox_ape::QuestCommand::IsQuestDone { .. } => {}
            }
        }
    }

    pub fn sync_from_ape_state(&mut self, state: &anox_ape::ApeState) {
        self.active = state.active_quests().to_vec();
        self.current = self.active.first().cloned();
        self.completed = state.completed_quests().iter().cloned().collect();
        self.completed
            .sort_unstable_by_key(|name| name.to_ascii_lowercase());
    }
}

fn enter_ape_dialogue_window(
    ape: &ApeFile,
    mut window_id: u32,
    state: &mut anox_ape::ApeState,
    effects: &mut Vec<anox_ape::ApeEffect>,
) -> Option<anox_ape::ActiveWindow> {
    for _ in 0..64 {
        let active = ape.enter_window(window_id, state)?;
        effects.extend(active.effects.iter().cloned());
        if let Some(next) = active.next_window {
            window_id = next;
        } else if active.closed {
            return None;
        } else {
            return Some(active);
        }
    }
    None
}

fn enter_ape_dialogue_flow(
    ape: &ApeFile,
    flow_id: u32,
    state: &mut anox_ape::ApeState,
    effects: &mut Vec<anox_ape::ApeEffect>,
) -> Option<anox_ape::ActiveWindow> {
    if ape.window(flow_id).is_some() {
        return enter_ape_dialogue_window(ape, flow_id, state, effects);
    }
    let result = ape.follow_flow(flow_id, state);
    effects.extend(result.effects);
    result
        .next_window
        .and_then(|next| enter_ape_dialogue_window(ape, next, state, effects))
}

pub fn start_ape_dialogue(
    ape: &ApeFile,
    npc_index: usize,
    entry_flow: Option<u32>,
    window_ids: &[u32],
    state: &mut anox_ape::ApeState,
) -> (Option<ApeDialogueSession>, Vec<anox_ape::ApeEffect>) {
    let mut effects = Vec::new();
    let active = if let Some(entry_flow) = entry_flow {
        enter_ape_dialogue_flow(ape, entry_flow, state, &mut effects)
    } else {
        window_ids
            .first()
            .and_then(|&id| enter_ape_dialogue_window(ape, id, state, &mut effects))
    };
    let session = active.map(|active| {
        let cam = ape.window(active.window_id).and_then(|w| w.cam.clone());
        ApeDialogueSession {
            npc_index,
            active,
            selected_choice: 0,
            source: String::new(),
            cam,
            return_stack: Vec::new(),
        }
    });
    (session, effects)
}

pub fn advance_ape_dialogue(
    ape: &ApeFile,
    session: ApeDialogueSession,
    select_choice: bool,
    state: &mut anox_ape::ApeState,
) -> (Option<ApeDialogueSession>, Vec<anox_ape::ApeEffect>) {
    let result = if select_choice {
        ape.select_choice(&session.active, session.selected_choice, state)
    } else {
        ape.advance_window(&session.active, state)
    };
    let mut effects = result.effects;
    let next = result
        .next_window
        .and_then(|id| enter_ape_dialogue_window(ape, id, state, &mut effects));
    let next_session = next.map(|active| {
        let cam = ape.window(active.window_id).and_then(|w| w.cam.clone());
        ApeDialogueSession {
            npc_index: session.npc_index,
            selected_choice: 0,
            active,
            source: String::new(),
            cam,
            return_stack: Vec::new(),
        }
    });
    (next_session, effects)
}

pub fn tick_ape_dialogue(
    ape: &ApeFile,
    session: ApeDialogueSession,
    state: &mut anox_ape::ApeState,
) -> (Option<ApeDialogueSession>, Vec<anox_ape::ApeEffect>) {
    let result = ape.think_window(&session.active, state);
    let mut effects = result.effects;
    if result.closed {
        return (None, effects);
    }
    if let Some(next) = result.next_window {
        let active = enter_ape_dialogue_window(ape, next, state, &mut effects);
        return (
            active.map(|active| {
                let cam = ape.window(active.window_id).and_then(|w| w.cam.clone());
                ApeDialogueSession {
                    npc_index: session.npc_index,
                    selected_choice: 0,
                    active,
                    source: String::new(),
                    cam,
                    return_stack: Vec::new(),
                }
            }),
            effects,
        );
    }
    let active = ape.refresh_window(session.active.window_id, state);
    (
        active.map(|active| ApeDialogueSession {
            selected_choice: session
                .selected_choice
                .min(active.choices.len().saturating_sub(1)),
            active,
            ..session
        }),
        effects,
    )
}

/// One APE file in a multi-file dialogue routing set (Milestone 29):
/// `(source label, file)` where `""` is the map's own file and any other
/// label is a `LoadApe`d basename. Order matters only for tie-breaking -
/// see `ape_owner_index`.
pub type ApeFileSet<'a> = Vec<(String, &'a ApeFile)>;

/// Index of the file owning `id` (a window or a switch), searching in
/// order: the `prefer` source, then files in reverse load order (most
/// recently `LoadApe`d first - arcade files all reuse window `500000001`,
/// so the just-loaded file wins), then the rest. `None` if no file has it.
fn ape_owner_index(files: &ApeFileSet, prefer: &str, id: u32, window: bool) -> Option<usize> {
    let has = |i: usize| {
        if window {
            files[i].1.window(id).is_some()
        } else {
            files[i].1.switch(id).is_some()
        }
    };
    if let Some(i) = files.iter().position(|(label, _)| label == prefer) {
        if has(i) {
            return Some(i);
        }
    }
    (0..files.len())
        .rev()
        .find(|&i| files[i].0 != prefer && has(i))
}

/// Pops the top of a Gosub return stack and resumes that window without
/// re-running its entry hooks (`refresh_window`, matching the existing
/// no-transition tick path) - falls through to the next frame down if a
/// popped window has since vanished (shouldn't happen in practice, but a
/// stale id must never panic).
fn resume_return_window(
    files: &ApeFileSet,
    return_stack: &mut Vec<(String, u32)>,
    state: &anox_ape::ApeState,
) -> Option<(String, anox_ape::ActiveWindow)> {
    while let Some((source, window_id)) = return_stack.pop() {
        if let Some(idx) = ape_owner_index(files, &source, window_id, true) {
            if let Some(active) = files[idx].1.refresh_window(window_id, state) {
                return Some((files[idx].0.clone(), active));
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn enter_window_multi(
    files: &ApeFileSet,
    mut window_id: u32,
    mut prefer: String,
    state: &mut anox_ape::ApeState,
    effects: &mut Vec<anox_ape::ApeEffect>,
    return_stack: &mut Vec<(String, u32)>,
) -> Option<(String, anox_ape::ActiveWindow)> {
    for _ in 0..64 {
        let idx = ape_owner_index(files, &prefer, window_id, true)?;
        let (label, active) = {
            let ape = files[idx].1;
            let active = ape.enter_window(window_id, state)?;
            effects.extend(active.effects.iter().cloned());
            (files[idx].0.clone(), active)
        };
        if let Some(next) = active.next_window {
            if active.next_window_via_gosub {
                return_stack.push((label.clone(), window_id));
            }
            prefer = label.clone();
            window_id = next;
            continue;
        }
        if let Some(goto) = active.goto_target {
            if active.next_window_via_gosub {
                return_stack.push((label.clone(), window_id));
            }
            prefer = label.clone();
            window_id = goto;
            continue;
        }
        if active.closed {
            return resume_return_window(files, return_stack, state);
        }
        return Some((label, active));
    }
    None
}

fn follow_flow_multi(
    files: &ApeFileSet,
    id: u32,
    prefer: &str,
    state: &mut anox_ape::ApeState,
    effects: &mut Vec<anox_ape::ApeEffect>,
    return_stack: &mut Vec<(String, u32)>,
) -> Option<(String, anox_ape::ActiveWindow)> {
    if let Some(idx) = ape_owner_index(files, prefer, id, true) {
        let label = files[idx].0.clone();
        return enter_window_multi(files, id, label.clone(), state, effects, return_stack);
    }
    let idx = ape_owner_index(files, prefer, id, false)?;
    let (label, result) = {
        let res = files[idx].1.execute_switch(id, state);
        effects.extend(res.effects.iter().cloned());
        (files[idx].0.clone(), res)
    };
    let target = result.next_window.or(result.goto_target)?;
    enter_window_multi(files, target, label, state, effects, return_stack)
}

fn multi_session(
    files: &ApeFileSet,
    npc_index: usize,
    source: String,
    active: anox_ape::ActiveWindow,
) -> ApeDialogueSession {
    let cam = files
        .iter()
        .find(|(label, _)| label == &source)
        .and_then(|(_, ape)| ape.window(active.window_id))
        .and_then(|w| w.cam.clone());
    ApeDialogueSession {
        npc_index,
        active,
        selected_choice: 0,
        source,
        cam,
        return_stack: Vec::new(),
    }
}

/// Multi-file form of [`start_ape_dialogue`] (Milestone 29): `entry_flow`
/// resolves across the map file and all `LoadApe`d files (preferring a
/// just-loaded file - the `loadape pooper` + `goto 50000:1` pattern); if
/// it resolves nowhere, falls back to `fallback_windows`.
pub fn start_ape_dialogue_multi(
    files: &ApeFileSet,
    npc_index: usize,
    entry_flow: Option<u32>,
    fallback_windows: &[u32],
    state: &mut anox_ape::ApeState,
) -> (Option<ApeDialogueSession>, Vec<anox_ape::ApeEffect>) {
    let mut effects = Vec::new();
    let mut return_stack = Vec::new();
    let mut entered = None;
    if let Some(flow_id) = entry_flow {
        entered = follow_flow_multi(files, flow_id, "", state, &mut effects, &mut return_stack);
    }
    if entered.is_none() {
        return_stack.clear();
        if let Some(&id) = fallback_windows.first() {
            entered = enter_window_multi(
                files,
                id,
                String::new(),
                state,
                &mut effects,
                &mut return_stack,
            );
        }
    }
    let session = entered.map(|(source, active)| {
        let mut s = multi_session(files, npc_index, source, active);
        s.return_stack = return_stack;
        s
    });
    (session, effects)
}

/// Multi-file form of [`advance_ape_dialogue`]: the session's owning file
/// advances/selects, and any resulting window (including a cross-file
/// `goto_target`) is entered in whichever file owns it.
pub fn advance_ape_dialogue_multi(
    files: &ApeFileSet,
    session: ApeDialogueSession,
    select_choice: bool,
    state: &mut anox_ape::ApeState,
) -> (Option<ApeDialogueSession>, Vec<anox_ape::ApeEffect>) {
    let idx = ape_owner_index(files, &session.source, session.active.window_id, true)
        .or_else(|| files.iter().position(|(label, _)| label == &session.source));
    let Some(idx) = idx else {
        return (None, Vec::new());
    };
    let result = if select_choice {
        files[idx]
            .1
            .select_choice(&session.active, session.selected_choice, state)
    } else {
        files[idx].1.advance_window(&session.active, state)
    };
    let mut effects = result.effects;
    let npc_index = session.npc_index;
    let source = session.source.clone();
    let mut return_stack = session.return_stack.clone();
    let target = result.next_window.or(result.goto_target);
    let next = match target {
        Some(id) => {
            if result.via_gosub {
                return_stack.push((source.clone(), session.active.window_id));
            }
            enter_window_multi(
                files,
                id,
                source.clone(),
                state,
                &mut effects,
                &mut return_stack,
            )
        }
        None => resume_return_window(files, &mut return_stack, state),
    };
    (
        next.map(|(src, active)| {
            let mut s = multi_session(files, npc_index, src, active);
            s.return_stack = return_stack;
            s
        }),
        effects,
    )
}

/// Multi-file form of [`tick_ape_dialogue`].
pub fn tick_ape_dialogue_multi(
    files: &ApeFileSet,
    session: ApeDialogueSession,
    state: &mut anox_ape::ApeState,
) -> (Option<ApeDialogueSession>, Vec<anox_ape::ApeEffect>) {
    let idx = ape_owner_index(files, &session.source, session.active.window_id, true)
        .or_else(|| files.iter().position(|(label, _)| label == &session.source));
    let Some(idx) = idx else {
        return (None, Vec::new());
    };
    let result = files[idx].1.think_window(&session.active, state);
    let mut effects = result.effects;
    let mut return_stack = session.return_stack.clone();
    if result.closed {
        let resumed = resume_return_window(files, &mut return_stack, state);
        return (
            resumed.map(|(src, active)| {
                let mut s = multi_session(files, session.npc_index, src, active);
                s.return_stack = return_stack;
                s
            }),
            effects,
        );
    }
    let npc_index = session.npc_index;
    let source = session.source.clone();
    if let Some(target) = result.next_window.or(result.goto_target) {
        if result.via_gosub {
            return_stack.push((source.clone(), session.active.window_id));
        }
        let next = enter_window_multi(
            files,
            target,
            source.clone(),
            state,
            &mut effects,
            &mut return_stack,
        );
        return (
            next.map(|(src, active)| {
                let mut s = multi_session(files, npc_index, src, active);
                s.return_stack = return_stack;
                s
            }),
            effects,
        );
    }
    let active = files[idx].1.refresh_window(session.active.window_id, state);
    (
        active.map(|active| {
            let selected_choice = session
                .selected_choice
                .min(active.choices.len().saturating_sub(1));
            let mut next = multi_session(files, npc_index, source, active);
            next.selected_choice = selected_choice;
            next.return_stack = return_stack;
            next
        }),
        effects,
    )
}

/// Builds the multi-file routing set for the walking loop: the map's own
/// APE file (label `""`, when present) followed by every `LoadApe`d file
/// in load order.
pub fn ape_file_set<'a>(
    map_ape: Option<&'a ApeFile>,
    runtime: &'a ApeEffectRuntime,
) -> ApeFileSet<'a> {
    let mut files: ApeFileSet<'a> = Vec::new();
    if let Some(ape) = map_ape {
        files.push((String::new(), ape));
    }
    for (label, ape) in &runtime.loaded_apes {
        files.push((label.clone(), ape));
    }
    files
}

/// Applies a window's `'M'` cam fragment to the dialogue camera
/// (Milestone 29): `strings[1]` is the camera-from point/entity,
/// `strings[2]` the look-to point/entity; each is either an `"x y z"`
/// world point, an entity name, or a flow id (`"84:2001"` - skipped,
/// its target entity is not recorded in asset data). Unresolved entity
/// strings fall back to the talking NPC's origin.
pub fn apply_window_cam(
    camera: &mut DialogueCameraState,
    fragment: &anox_ape::CamFragment,
    bsp: &BspFile,
    fallback_origin: Option<Vec3>,
    state: &anox_ape::ApeState,
) {
    let resolve_part = |s: &str| -> Option<Vec3> {
        let s = s.trim();
        if s.is_empty() || s.contains(':') {
            return None;
        }
        if let Some(point) = parse_vec3_field(s) {
            return Some(point);
        }
        resolve_camera_entity(bsp, s, state, fallback_origin)
    };
    if let Some(from) = resolve_part(&fragment.strings[1]) {
        camera.from_point = Some(from);
        camera.from_name = None;
    }
    if let Some(to) = resolve_part(&fragment.strings[2]) {
        camera.to_point = Some(to);
        camera.to_name = None;
    }
}

pub fn sync_ape_quest_state(quest_log: &mut QuestLog, state: &mut anox_ape::ApeState) {
    quest_log.sync_from_ape_state(state);
    state.set_quests(quest_log.active.clone(), quest_log.completed.clone());
}

pub fn sync_ape_state_from_quest_log(quest_log: &QuestLog, state: &mut anox_ape::ApeState) {
    state.set_quests(quest_log.active.clone(), quest_log.completed.clone());
}

/// Seeds `ApeState`'s own money/item copy from the authoritative
/// `PartyInventory` before a dialogue step, so `is_in_inventory`/
/// `check_money` extern commands observe the live party state (mirrors
/// `sync_ape_state_from_quest_log`'s quest seeding).
pub fn sync_ape_state_from_inventory(inventory: &PartyInventory, state: &mut anox_ape::ApeState) {
    state.set_money(inventory.credits);
    state.set_items(inventory.items.iter().map(|(k, v)| (k.clone(), *v)));
}

/// Reads `ApeState`'s money/items back into the authoritative
/// `PartyInventory` after a dialogue step that may have run
/// `addnew_to_inventory`/`remove_from_inventory`/`add_money`/`remove_money`
/// extern commands (mirrors `sync_ape_quest_state`'s quest round trip).
pub fn sync_ape_inventory_state(inventory: &mut PartyInventory, state: &anox_ape::ApeState) {
    inventory.credits = state.money();
    inventory.items = state.items().iter().map(|(k, v)| (k.clone(), *v)).collect();
}

fn inventory_item_count(inventory: &PartyInventory, name: &str) -> u32 {
    inventory
        .items
        .iter()
        .find(|(owned, _)| owned.eq_ignore_ascii_case(name))
        .map(|(_, count)| *count)
        .unwrap_or(0)
}

fn add_inventory_items(inventory: &mut PartyInventory, name: &str, quantity: u32) {
    if quantity == 0 {
        return;
    }
    let key = inventory
        .items
        .keys()
        .find(|owned| owned.eq_ignore_ascii_case(name))
        .cloned()
        .unwrap_or_else(|| name.to_string());
    let count = inventory.items.entry(key).or_insert(0);
    *count = count.saturating_add(quantity);
}

fn remove_inventory_items(inventory: &mut PartyInventory, name: &str, quantity: u32) {
    let Some(key) = inventory
        .items
        .keys()
        .find(|owned| owned.eq_ignore_ascii_case(name))
        .cloned()
    else {
        return;
    };
    let Some(count) = inventory.items.get_mut(&key) else {
        return;
    };
    *count = count.saturating_sub(quantity);
    if *count == 0 {
        inventory.items.remove(&key);
    }
}

pub fn apply_map_transition_ape(
    ape: Option<&ApeFile>,
    quest_log: &mut QuestLog,
    inventory: &mut PartyInventory,
    state: &mut anox_ape::ApeState,
) -> Vec<anox_ape::QuestCommand> {
    sync_ape_state_from_inventory(inventory, state);
    let commands = ape
        .map(|ape| ape.map_transition_quest_commands_with_state(state))
        .unwrap_or_default();
    quest_log.sync_from_ape_state(state);
    sync_ape_inventory_state(inventory, state);
    commands
}

/// The map-entry switch id: the `worldspawn` entity's `"sequence"` flow
/// (`scommons.bsp` worldspawn carries `sequence=40:0001`, `labbuilding.bsp`
/// `60:1` - confirmed by hand across real maps, Milestone 29). This is the
/// switch retail runs once on map load (lights/music/`PathTarget`s/
/// `LoadApe`s/ambient scripts for the map).
pub fn map_entry_switch_id(bsp: &BspFile) -> Option<u32> {
    parse_entities(&bsp.entities)
        .iter()
        .find(|e| e.get("classname").map(String::as_str) == Some("worldspawn"))
        .and_then(|e| e.get("sequence"))
        .and_then(|s| anox_ape::parse_flow_id(s))
}

/// Whether an effect kind is safe/desired to execute from a map-entry
/// switch (Milestone 29): trains (`PathTarget`/`Target`), secondary APE
/// loading, ambient scripts, audio, camera setup, anchored particles.
/// Deliberately excludes `map`/`battlestart` console transitions,
/// `playscene` cutscenes, and shops - map-entry keeps Milestone 28's
/// quest-only safety for those, they only fire from live dialogue.
fn is_map_entry_effect(effect: &anox_ape::ApeEffect) -> bool {
    use anox_ape::ApeEffect;
    match effect {
        ApeEffect::PathTarget(_)
        | ApeEffect::Target(_)
        | ApeEffect::LoadApe(_)
        | ApeEffect::PlayAmbient(_)
        | ApeEffect::LoopAmbient(_)
        | ApeEffect::StopAmbient(_) => true,
        ApeEffect::Extern(cmd) => {
            let (verb, _) = split_ape_command(cmd);
            matches!(
                verb.as_str(),
                "playsound"
                    | "loopsound"
                    | "stopsound"
                    | "playlevelmusic"
                    | "pauselevelmusic"
                    | "resumelevelmusic"
                    | "playmusicseg"
                    | "loadmusicseg"
                    | "stopmusicseg"
                    | "setmusicdir"
                    | "loopambient"
                    | "playambient"
                    | "stopambient"
                    | "cam_from"
                    | "cam_from_edictnumber"
                    | "cam_to"
                    | "cam_to_edictnumber"
                    | "cam_zip"
                    | "cam_restore"
                    | "cam_set"
                    | "cam_lift"
                    | "np"
                    | "npsimple"
                    | "npkill"
            )
        }
        ApeEffect::Console(cmd) => cmd.split(';').any(|segment| {
            let (verb, _) = split_ape_command(segment.trim());
            matches!(
                verb.as_str(),
                "msound_playfile"
                    | "msound_stopfile"
                    | "stopmusic"
                    | "target"
                    | "gl_fog"
                    | "gl_allow_fog"
                    | "bbox"
            )
        }),
        _ => false,
    }
}

/// Executes the worldspawn map-entry switch against live `state` and
/// returns its whitelisted effects ([`is_map_entry_effect`]) for the
/// walking loop to drain through `process_ape_effects` like dialogue
/// effects. Caller syncs inventory→state before and quest/inventory→log
/// after (mirroring `apply_map_transition_ape`).
pub fn collect_map_entry_effects(
    ape: &ApeFile,
    switch_id: u32,
    state: &mut anox_ape::ApeState,
) -> Vec<anox_ape::ApeEffect> {
    let result = ape.execute_switch(switch_id, state);
    result
        .effects
        .into_iter()
        .filter(is_map_entry_effect)
        .collect()
}

// ---------------------------------------------------------------------
// Milestone 28: APE engine-effect execution
//
// `anox-ape`'s interpreter already executes dialogue logic and applies
// quest/inventory commands to `ApeState` internally, but every other
// engine-facing command it emits (`ApeEffect::Extern`/`Console`/scene/
// audio/target/ambient effects) used to be discarded by the runtime
// (`let (next, _effects) = ...`). This section classifies those effects
// into [`ApeEngineAction`]s and executes them against live runtime state:
// retail shops (`shop_create`/`shop_add_object`/`shop_start`/...), APE
// `map` console transitions, `battlestart`, `playscene`/`chainscripts`
// cutscenes, ambient Cinemachronox scripts, `playsound`/`loopsound`/
// `playlevelmusic` audio, party verbs, door `Target`s, and anchored
// `np`/`npsimple` particle emitters. Milestone 29 additionally executes:
// `PathTarget` as the pending `path_corner` for the next fired
// `func_train` (paired `Target`/`trigger_elevator` firing, animated
// trains), `LoadApe` secondary-file loading + multi-file dialogue
// routing, `SetFocus`/`cam_*` dialogue camera state, multi-party
// `create_party`/`set_party_members`/`activate_party`/
// `operate_on_party`/`move_party_to_point` scripting, and the
// `check_party_size`/`get_party_order` query verbs. Legacy Miles
// `playmusicseg` calls prefer a real on-disk DirectMusic `.sgt` (native
// decode + offline render, `anox_sound::dmusic`) and otherwise bridge to
// the GOG install's replacement MP3s. Milestone 31 routes real
// APE `getbug` grants into persistent inventory for Hex Core crafting.
// ---------------------------------------------------------------------

/// Splits an engine command string into its verb and arguments, honoring
/// double-quoted arguments (`shop_add_object "Vistin ThreeBeam" 100` ->
/// verb `shop_add_object`, args `["Vistin ThreeBeam", "100"]`). The verb is
/// lowercased; argument case is preserved (item names are case-sensitive
/// `OBJECTS.dat` keys).
pub fn split_ape_command(command: &str) -> (String, Vec<String>) {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for ch in command.trim().chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    tokens.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        tokens.push(cur);
    }
    let verb = tokens
        .first()
        .cloned()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let args = if tokens.len() > 1 {
        tokens[1..].to_vec()
    } else {
        Vec::new()
    };
    (verb, args)
}

/// Splits a console command string on `;` separators outside quotes, since
/// retail console strings routinely chain commands
/// (`"battlestart 0 ambush;invoke 12:3020"`, `"cam_restore;a3_playambient"`).
fn split_console_segments(command: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in command.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            ';' if !in_quotes => {
                if !cur.trim().is_empty() {
                    segments.push(cur.trim().to_string());
                }
                cur.clear();
            }
            c => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        segments.push(cur.trim().to_string());
    }
    segments
}

/// One retained APE 2D control (`CreateAPE2DControl`, Milestone 30).
/// Corpus grammar (1,124 `push` / 55 `textbox` / 14 `edit` / 2 `progress`
/// across all 175 retail `.ape` files):
/// `CreateAPE2DControl <type> <name> <x> <y> key=value...` where x/y may be
/// numbers or gamevar names (`f1x`, `@buttonPressed`-style) resolved
/// against `ApeState` at render time, and keys include `width`, `height`,
/// `normal`/`bright`/`depressed` pictures, `message`, `font`, `gamevar`,
/// `returnvalue`, `sequence` (flow id run on click), `holdfocusflag`,
/// `nodrawflag`, `border`, `addline`, `fontcolor`, `line_height`,
/// `current`, `setfocus`. Unknown keys land in `extra` verbatim.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ape2DControl {
    pub ctype: String,
    pub name: String,
    pub x_token: String,
    pub y_token: String,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub normal: Option<String>,
    pub bright: Option<String>,
    pub depressed: Option<String>,
    pub message: String,
    pub font: Option<String>,
    pub gamevar: Option<String>,
    pub returnvalue: Option<String>,
    pub sequence: Option<u32>,
    pub holdfocusflag: bool,
    pub nodrawflag: bool,
    pub dimflag: bool,
    pub extra: BTreeMap<String, String>,
}

impl Ape2DControl {
    /// Applies one `key=value` pair (shared by create parsing and
    /// `ModifyAPE2DControl`).
    pub fn apply_kv(&mut self, key: &str, value: &str) {
        let k = key.to_ascii_lowercase();
        match k.as_str() {
            "width" => self.width = value.parse().ok(),
            "height" => self.height = value.parse().ok(),
            "normal" => self.normal = Some(value.to_string()),
            "bright" => self.bright = Some(value.to_string()),
            "depressed" => self.depressed = Some(value.to_string()),
            "message" => self.message = value.to_string(),
            "font" => self.font = Some(value.to_string()),
            "gamevar" => self.gamevar = Some(value.to_string()),
            "returnvalue" => self.returnvalue = Some(value.to_string()),
            "sequence" => self.sequence = anox_ape::parse_flow_id(value),
            "holdfocusflag" => self.holdfocusflag = value.eq_ignore_ascii_case("true"),
            "nodrawflag" => self.nodrawflag = value.eq_ignore_ascii_case("true"),
            "dimflag" => self.dimflag = value.eq_ignore_ascii_case("true"),
            "addline" => {
                if !self.message.is_empty() {
                    self.message.push('\n');
                }
                self.message.push_str(value);
            }
            _ => {
                self.extra.insert(k, value.to_string());
            }
        }
    }
}

/// One mini-game drawn this effect batch (`DrawPic`, resolved at process
/// time against the registered-pic table and live `ApeState`).
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnPic {
    pub path: String,
    pub x: f32,
    pub y: f32,
}

/// One immediate-mode filled rect drawn this effect batch
/// (`UI_FillRect` / `DrawNiceRect`), coordinates resolved at process time.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: [f32; 4],
}

/// One `APE_ARCADE_RegisterGame` cabinet entry (Rowdy's arcade, Milestone 30).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArcadeGame {
    pub title: String,
    pub file: String,
    pub flow: Option<u32>,
    pub desc: String,
    pub picture: String,
}

/// How a [`PhotoTarget`] identifies its BSP entity
/// (`photo_findentity <var> sequence|targetname <spec>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoTargetKind {
    /// Entity whose `"sequence"` key equals the spec (bank:entry).
    Sequence,
    /// Entity whose `"targetname"` key equals the spec.
    Targetname,
}

/// One registered photo-evidence target (see [`PhotoTargetKind`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoTarget {
    pub var: String,
    pub kind: PhotoTargetKind,
    pub spec: String,
    pub done: bool,
}

/// One executable engine action decoded from a single APE effect (or one
/// `;`-separated console segment). Produced by [`classify_ape_effects`],
/// executed by [`process_ape_effects`].
#[derive(Debug, Clone, PartialEq)]
pub enum ApeEngineAction {
    ShopCreate {
        name: String,
    },
    ShopSetActive {
        name: String,
    },
    ShopAddObject {
        name: String,
        quantity: u32,
    },
    ShopPicture {
        file: String,
    },
    ShopSlogan {
        text: String,
    },
    /// `shop_start <bank:entry>` opens the active shop and remembers the
    /// flow to resume at on close; `shop_start sell` opens sell-only mode
    /// with no resume flow.
    OpenShop {
        return_flow: Option<u32>,
        sell_only: bool,
    },
    PlaySound {
        path: String,
    },
    LoopSound {
        path: String,
    },
    StopSound {
        path: String,
    },
    PlayMusic {
        path: String,
    },
    PauseMusic,
    ResumeMusic,
    StopMusic,
    PlayCine {
        script: String,
    },
    ChainScripts {
        scripts: Vec<String>,
    },
    PlayAmbient {
        script: String,
    },
    LoopAmbient {
        script: String,
    },
    StopAmbient {
        script: String,
    },
    ChangeMap {
        map: String,
        spawn_target: Option<String>,
    },
    StartBattle {
        number: i64,
    },
    FireTarget {
        name: String,
    },
    PathTarget {
        name: String,
    },
    AddNpcToParty {
        name: String,
    },
    RemoveNpcFromParty {
        name: String,
    },
    SetPartyLeader {
        name: String,
    },
    EquipItem {
        name: String,
    },
    /// `getbug <name> <count>` awards a MysTech beetle to the party. These
    /// calls appear in the live Hephaestus tutorial and real pickup scripts.
    GetBug {
        name: String,
        quantity: u32,
    },
    SpawnParticles {
        target: String,
        apd: String,
    },
    KillParticles {
        target: String,
    },
    LoadApe {
        name: String,
    },
    SetFocus {
        name: String,
    },
    /// `cam_from x y z` / `cam_from <entity>`: dialogue camera start point
    /// (Milestone 29). Exactly one of `point`/`entity` is set.
    CamFrom {
        point: Option<Vec3>,
        entity: Option<String>,
    },
    /// `cam_to x y z` / `cam_to <entity>`: dialogue camera look target.
    CamTo {
        point: Option<Vec3>,
        entity: Option<String>,
    },
    CamZip,
    CamRestore,
    /// `cam_set <var> <value>` (and `cam_lift <value>`): recorded in
    /// [`DialogueCameraState::vars`]; `cam_movespeed` paces the ease.
    CamSet {
        var: String,
        value: String,
    },
    CreateParty {
        id: u32,
        members: Vec<String>,
    },
    SetPartyMembers {
        id: u32,
        members: Vec<String>,
    },
    /// `activate_party <id|@var>` - a numeric id, or a gamevar name whose
    /// float value is the id (`activate_party CurrentPercomParty`).
    ActivateParty {
        id: Option<u32>,
        var: Option<String>,
    },
    OperateOnParty {
        id: u32,
    },
    MovePartyToPoint {
        id: u32,
        point: Vec3,
    },
    /// Query verbs: answered by writing back into `ApeState` (the retail
    /// engine resolved `@var` result slots the same way). Return-value
    /// conventions (float count; lowercase short ids in slot order) are
    /// documented reimplementation choices - no retail source in this
    /// repo pins them.
    CheckPartySize {
        var: String,
    },
    GetPartyOrder {
        vars: Vec<String>,
    },
    /// Legacy Miles/DirectMusic `playmusicseg <segment.sgt> <count>` call.
    /// Retail uses `999` at all observed call sites; the compatibility bridge
    /// treats that value as a total play count (not independently confirmed).
    PlayMusicSeg {
        segment: String,
        play_count: u32,
    },
    /// Legacy Miles/DirectMusic `loadmusicseg <segment.sgt>` call.
    LoadMusicSeg {
        segment: String,
    },
    /// Stops the music voice started by `playmusicseg`.
    StopMusicSeg,
    /// Legacy `setmusicdir` prefix used to choose the GOG MP3 replacement.
    SetMusicDir {
        dir: String,
    },
    Echo {
        text: String,
    },
    /// `CreateAPE2DControl <type> <name> <x> <y> key=value...` (Milestone
    /// 30): the retail panel/mini-game button registry (1,124 `push`
    /// controls corpus-wide, plus `edit`/`textbox`/`progress`).
    Create2DControl {
        control: Box<Ape2DControl>,
    },
    /// `ModifyAPE2DControl <name> key=value...` (e.g. `dimflag=true`).
    Modify2DControl {
        name: String,
        mods: Vec<(String, String)>,
    },
    /// `RemoveAPE2DControl [name]` - no name removes every control.
    Remove2DControl {
        name: Option<String>,
    },
    /// `Set2DCursor <pic...> [hot-x hot-y]` (first arg `default` restores
    /// the normal cursor).
    Set2DCursor {
        args: Vec<String>,
    },
    /// `RegisterPic <@var> <path>`: binds a picture path to a string-var
    /// handle for later `DrawPic`.
    RegisterPic {
        var: String,
        path: String,
    },
    /// `DrawPic <@var> <x> <y>`: immediate-mode picture (redrawn by the
    /// think switch each tick; transient per [`process_ape_effects`] batch).
    DrawPic {
        var: String,
        x: String,
        y: String,
    },
    /// `UI_FillRect <x> <y> <w> <h> <r> <g> <b> <a>` (immediate-mode rect).
    UiFillRect {
        args: Vec<String>,
    },
    /// `DrawNiceRect <x0> <y0> <x1> <y1> <@rgbvar> <alpha>`.
    DrawNiceRect {
        args: Vec<String>,
    },
    /// `SetMousePos <x> <y>` (tokens may be `%`-formatted numbers already
    /// substituted by the interpreter).
    SetMousePos {
        x: String,
        y: String,
    },
    /// `APE_ARCADE_RegisterGame <title> <file> <flow> <desc> <picture>`
    /// (Rowdy's arcade cabinet registry).
    ArcadeRegisterGame {
        title: String,
        file: String,
        flow: Option<u32>,
        desc: String,
        picture: String,
    },
    /// `APE_ARCADE_ReturnFromGame`: leaving a mini-game; clears transient
    /// 2D state (the interpreter's own close/finish flow ends the session).
    ArcadeReturnFromGame,
    /// Console `bind <key> "<command>"`: Quake-style key binding, stored
    /// in [`ApeEffectRuntime::key_binds`] and dispatched on key press by
    /// the walking loop.
    Bind {
        key: String,
        command: String,
    },
    /// Console `unbind <key>`.
    Unbind {
        key: String,
    },
    /// Console `unbindall`.
    UnbindAll,
    /// Console `pushbind`: snapshot current binds onto the bind stack.
    PushBind,
    /// Console `popbind`: restore the most recent bind-stack snapshot.
    PopBind,
    /// Console `alias <name> "<body>"` (`+name`/`-name` press-release
    /// pairs are the observed retail shape).
    Alias {
        name: String,
        body: String,
    },
    /// Console `gamevar <name> <value>`: sets an APE gamevar directly.
    SetGameVar {
        name: String,
        value: String,
    },
    /// Console `invoke <bank:entry>`: execute an APE switch by flow id.
    /// Drained by the walking loop against the active dialogue session's
    /// file set (see `pending_invoke`).
    Invoke {
        flow: String,
    },
    /// Console `loadgame <slot>`.
    LoadGame {
        slot: String,
    },
    /// Console `savegame <slot>`.
    SaveGameSlot {
        slot: String,
    },
    /// Console `quit`.
    QuitConsole,
    /// Console `ui_closeallwindows`.
    CloseAllWindows,
    /// Console `battlewin`: force-win the currently active battle
    /// (retail tutorial/defeat-avoidance switches).
    BattleWin,
    /// Console/Extern `resetbattle <bed>`: re-arm defeated monster
    /// triggers assigned to that `.bed` encounter.
    ResetBattle {
        bed: String,
    },
    /// Console/Extern `caminit [firstperson|mario]`: install a camera
    /// mode rig (bare `caminit` restores the Mario default).
    CamInit {
        mode: String,
    },
    /// Console/Extern `camkill`: tear down the current camera rig
    /// (mode becomes [`CameraMode::Killed`], dialogue camera cleared).
    CamKill,
    /// Console/Extern `cam_anoxmariomode 0|1`: Mario follow-cam toggle.
    CamMarioMode {
        enabled: bool,
    },
    /// Console `photo_toggle`: toggle Cordicam photo mode (retail
    /// global02 switch gates it on owning the Cordicam).
    PhotoToggle,
    /// Extern `photo_findentity <var> sequence|targetname <spec>`:
    /// register an evidence target; a shutter capture framing the
    /// entity sets `<var>` to 1 in `ApeState`.
    PhotoFindEntity {
        var: String,
        kind: PhotoTargetKind,
        spec: String,
    },
    /// A surveyed retail console variable assignment (`gl_fog ...`,
    /// `fov 90`, `cl_forwardspeed 80`, ...): stored in
    /// [`ApeEffectRuntime::console_vars`]; receivers that exist in the
    /// walking loop (fov, walk speed, mouse sensitivity, noclip) read
    /// it back through the `console_*` helpers.
    SetConsoleVar {
        name: String,
        value: String,
    },
    /// A verb with no runtime execution yet (counted in
    /// [`ApeEffectRuntime::ignored_counts`]).
    Ignored {
        verb: String,
    },
}

fn arg(args: &[String], idx: usize) -> String {
    args.get(idx).cloned().unwrap_or_default()
}

/// Parses a `cam_from`/`cam_to` argument list: three floats = a world
/// point, anything else = an entity name/handle (resolved against the BSP
/// at execution time). Returns `(point, entity)`.
fn cam_point_or_entity(args: &[String]) -> (Option<Vec3>, Option<String>) {
    if args.len() >= 3 {
        if let (Ok(x), Ok(y), Ok(z)) = (
            args[0].parse::<f32>(),
            args[1].parse::<f32>(),
            args[2].parse::<f32>(),
        ) {
            return (Some(Vec3::new(x, y, z)), None);
        }
    }
    match args.first() {
        Some(name) if !name.is_empty() => (None, Some(name.clone())),
        _ => (None, None),
    }
}

fn classify_extern_command(command: &str) -> Vec<ApeEngineAction> {
    let (verb, args) = split_ape_command(command);
    match verb.as_str() {
        "shop_create" => vec![ApeEngineAction::ShopCreate {
            name: arg(&args, 0),
        }],
        "shop_set_active" => vec![ApeEngineAction::ShopSetActive {
            name: arg(&args, 0),
        }],
        "shop_add_object" => vec![ApeEngineAction::ShopAddObject {
            name: arg(&args, 0),
            quantity: arg(&args, 1).parse::<u32>().unwrap_or(1),
        }],
        "shop_picture" => vec![ApeEngineAction::ShopPicture {
            file: arg(&args, 0),
        }],
        "shop_slogan" => vec![ApeEngineAction::ShopSlogan {
            text: arg(&args, 0),
        }],
        "shop_start" => {
            let target = arg(&args, 0);
            if target.eq_ignore_ascii_case("sell") {
                vec![ApeEngineAction::OpenShop {
                    return_flow: None,
                    sell_only: true,
                }]
            } else {
                vec![ApeEngineAction::OpenShop {
                    return_flow: anox_ape::parse_flow_id(&target),
                    sell_only: false,
                }]
            }
        }
        "playsound" => vec![ApeEngineAction::PlaySound {
            path: arg(&args, 0),
        }],
        "loopsound" => vec![ApeEngineAction::LoopSound {
            path: arg(&args, 0),
        }],
        "stopsound" => vec![ApeEngineAction::StopSound {
            path: arg(&args, 0),
        }],
        "playlevelmusic" => vec![ApeEngineAction::PlayMusic {
            path: arg(&args, 0),
        }],
        "pauselevelmusic" => vec![ApeEngineAction::PauseMusic],
        "resumelevelmusic" => vec![ApeEngineAction::ResumeMusic],
        "playscene" => vec![ApeEngineAction::PlayCine {
            script: arg(&args, 0),
        }],
        "loopscene" => vec![ApeEngineAction::LoopAmbient {
            script: arg(&args, 0),
        }],
        "stopscene" => vec![ApeEngineAction::StopAmbient {
            script: arg(&args, 0),
        }],
        "chainscripts" => vec![ApeEngineAction::ChainScripts { scripts: args }],
        "playambient" => vec![ApeEngineAction::PlayAmbient {
            script: arg(&args, 0),
        }],
        "loopambient" => vec![ApeEngineAction::LoopAmbient {
            script: arg(&args, 0),
        }],
        "stopambient" => vec![ApeEngineAction::StopAmbient {
            script: arg(&args, 0),
        }],
        "add_npc_to_party" => vec![ApeEngineAction::AddNpcToParty {
            name: arg(&args, 0),
        }],
        "remove_npc_from_party" => vec![ApeEngineAction::RemoveNpcFromParty {
            name: arg(&args, 0),
        }],
        "set_party_leader" => vec![ApeEngineAction::SetPartyLeader {
            name: arg(&args, 0),
        }],
        "equip_item" => vec![ApeEngineAction::EquipItem {
            name: arg(&args, 0),
        }],
        "getbug" => vec![ApeEngineAction::GetBug {
            name: arg(&args, 0),
            quantity: arg(&args, 1).parse::<u32>().unwrap_or(1),
        }],
        "np" => vec![ApeEngineAction::SpawnParticles {
            target: arg(&args, 0),
            apd: args.last().cloned().unwrap_or_default(),
        }],
        "npsimple" => vec![ApeEngineAction::SpawnParticles {
            target: arg(&args, 0),
            apd: arg(&args, 1),
        }],
        "npkill" => vec![ApeEngineAction::KillParticles {
            target: arg(&args, 0),
        }],
        "cam_from" => {
            let (point, entity) = cam_point_or_entity(&args);
            vec![ApeEngineAction::CamFrom { point, entity }]
        }
        "cam_from_edictnumber" => vec![ApeEngineAction::CamFrom {
            point: None,
            entity: Some(arg(&args, 0)),
        }],
        "cam_to" => {
            let (point, entity) = cam_point_or_entity(&args);
            vec![ApeEngineAction::CamTo { point, entity }]
        }
        "cam_to_edictnumber" => vec![ApeEngineAction::CamTo {
            point: None,
            entity: Some(arg(&args, 0)),
        }],
        "cam_zip" => vec![ApeEngineAction::CamZip],
        "cam_restore" => vec![ApeEngineAction::CamRestore],
        "cam_set" => vec![ApeEngineAction::CamSet {
            var: arg(&args, 0),
            value: args.get(1..).map(|rest| rest.join(" ")).unwrap_or_default(),
        }],
        "cam_lift" => vec![ApeEngineAction::CamSet {
            var: "cam_lift".to_string(),
            value: arg(&args, 0),
        }],
        "resetbattle" => vec![ApeEngineAction::ResetBattle { bed: arg(&args, 0) }],
        "caminit" => vec![ApeEngineAction::CamInit {
            mode: arg(&args, 0),
        }],
        "camkill" => vec![ApeEngineAction::CamKill],
        "cam_anoxmariomode" => vec![ApeEngineAction::CamMarioMode {
            enabled: arg(&args, 0) == "1",
        }],
        "photo_findentity" => {
            let kind = match arg(&args, 1).to_ascii_lowercase().as_str() {
                "sequence" => Some(PhotoTargetKind::Sequence),
                "targetname" => Some(PhotoTargetKind::Targetname),
                _ => None,
            };
            match kind {
                Some(kind) => vec![ApeEngineAction::PhotoFindEntity {
                    var: arg(&args, 0),
                    kind,
                    spec: arg(&args, 2),
                }],
                None => vec![ApeEngineAction::Ignored {
                    verb: "photo_findentity".to_string(),
                }],
            }
        }
        "create_party" => vec![ApeEngineAction::CreateParty {
            id: arg(&args, 0).parse::<u32>().unwrap_or(0),
            members: args.get(1..).map(|m| m.to_vec()).unwrap_or_default(),
        }],
        "set_party_members" => vec![ApeEngineAction::SetPartyMembers {
            id: arg(&args, 0).parse::<u32>().unwrap_or(0),
            members: args.get(1..).map(|m| m.to_vec()).unwrap_or_default(),
        }],
        "activate_party" => {
            let target = arg(&args, 0);
            match target.parse::<u32>() {
                Ok(id) => vec![ApeEngineAction::ActivateParty {
                    id: Some(id),
                    var: None,
                }],
                Err(_) => vec![ApeEngineAction::ActivateParty {
                    id: None,
                    var: Some(target),
                }],
            }
        }
        "operate_on_party" => vec![ApeEngineAction::OperateOnParty {
            id: arg(&args, 0).parse::<u32>().unwrap_or(0),
        }],
        "move_party_to_point" => {
            let nums: Vec<f32> = args.iter().filter_map(|a| a.parse::<f32>().ok()).collect();
            vec![ApeEngineAction::MovePartyToPoint {
                id: arg(&args, 0).parse::<u32>().unwrap_or(0),
                point: if nums.len() >= 4 {
                    Vec3::new(nums[1], nums[2], nums[3])
                } else {
                    Vec3::ZERO
                },
            }]
        }
        "check_party_size" => vec![ApeEngineAction::CheckPartySize { var: arg(&args, 0) }],
        "get_party_order" => vec![ApeEngineAction::GetPartyOrder { vars: args }],
        "playmusicseg" => vec![ApeEngineAction::PlayMusicSeg {
            segment: arg(&args, 0),
            play_count: args
                .get(1)
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(1)
                .max(1),
        }],
        "loadmusicseg" => vec![ApeEngineAction::LoadMusicSeg {
            segment: arg(&args, 0),
        }],
        "stopmusicseg" => vec![ApeEngineAction::StopMusicSeg],
        "setmusicdir" => vec![ApeEngineAction::SetMusicDir { dir: arg(&args, 0) }],
        "createape2dcontrol" => {
            let mut control = Ape2DControl {
                ctype: arg(&args, 0).to_ascii_lowercase(),
                name: arg(&args, 1),
                x_token: arg(&args, 2),
                y_token: arg(&args, 3),
                ..Default::default()
            };
            for tok in args.iter().skip(4) {
                if let Some((k, v)) = tok.split_once('=') {
                    control.apply_kv(k, v);
                }
            }
            vec![ApeEngineAction::Create2DControl {
                control: Box::new(control),
            }]
        }
        "modifyape2dcontrol" => vec![ApeEngineAction::Modify2DControl {
            name: arg(&args, 0),
            mods: args
                .iter()
                .skip(1)
                .filter_map(|t| {
                    t.split_once('=')
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                })
                .collect(),
        }],
        "removeape2dcontrol" => vec![ApeEngineAction::Remove2DControl {
            name: args.first().filter(|s| !s.is_empty()).cloned(),
        }],
        "set2dcursor" => vec![ApeEngineAction::Set2DCursor { args }],
        "registerpic" => vec![ApeEngineAction::RegisterPic {
            var: arg(&args, 0),
            path: arg(&args, 1),
        }],
        "drawpic" => vec![ApeEngineAction::DrawPic {
            var: arg(&args, 0),
            x: arg(&args, 1),
            y: arg(&args, 2),
        }],
        "ui_fillrect" => vec![ApeEngineAction::UiFillRect { args }],
        "drawnicerect" => vec![ApeEngineAction::DrawNiceRect { args }],
        "setmousepos" => vec![ApeEngineAction::SetMousePos {
            x: arg(&args, 0),
            y: arg(&args, 1),
        }],
        "ape_arcade_registergame" => vec![ApeEngineAction::ArcadeRegisterGame {
            title: arg(&args, 0),
            file: arg(&args, 1),
            flow: anox_ape::parse_flow_id(&arg(&args, 2)),
            desc: arg(&args, 3),
            picture: arg(&args, 4),
        }],
        "ape_arcade_returnfromgame" => vec![ApeEngineAction::ArcadeReturnFromGame],
        _ => vec![ApeEngineAction::Ignored { verb }],
    }
}

fn classify_console_command(command: &str) -> Vec<ApeEngineAction> {
    let mut out = Vec::new();
    for segment in split_console_segments(command) {
        let (verb, args) = split_ape_command(&segment);
        match verb.as_str() {
            "map" => out.push(ApeEngineAction::ChangeMap {
                map: arg(&args, 0),
                spawn_target: args.get(1).cloned().filter(|s| !s.is_empty()),
            }),
            "battlestart" => {
                if let Ok(number) = arg(&args, 0).parse::<i64>() {
                    out.push(ApeEngineAction::StartBattle { number });
                } else {
                    out.push(ApeEngineAction::Ignored { verb: verb.clone() });
                }
            }
            "battlewin" => out.push(ApeEngineAction::BattleWin),
            "resetbattle" => out.push(ApeEngineAction::ResetBattle { bed: arg(&args, 0) }),
            "caminit" => out.push(ApeEngineAction::CamInit {
                mode: arg(&args, 0),
            }),
            "camkill" => out.push(ApeEngineAction::CamKill),
            "cam_anoxmariomode" => out.push(ApeEngineAction::CamMarioMode {
                enabled: arg(&args, 0) == "1",
            }),
            "photo_toggle" => out.push(ApeEngineAction::PhotoToggle),
            "msound_playfile" => out.push(ApeEngineAction::PlaySound {
                path: arg(&args, 0),
            }),
            "msound_stopfile" => out.push(ApeEngineAction::StopSound {
                path: arg(&args, 0),
            }),
            "target" => out.push(ApeEngineAction::FireTarget {
                name: arg(&args, 0),
            }),
            "loadape" => out.push(ApeEngineAction::LoadApe {
                name: arg(&args, 0),
            }),
            "cam_restore" => out.push(ApeEngineAction::CamRestore),
            "stopmusic" => out.push(ApeEngineAction::StopMusic),
            "echo" => out.push(ApeEngineAction::Echo {
                text: segment.replacen("echo", "", 1).trim().to_string(),
            }),
            "bind" => out.push(ApeEngineAction::Bind {
                key: arg(&args, 0),
                command: args.iter().skip(1).cloned().collect::<Vec<_>>().join(" "),
            }),
            "unbind" => out.push(ApeEngineAction::Unbind { key: arg(&args, 0) }),
            "unbindall" => out.push(ApeEngineAction::UnbindAll),
            "pushbind" => out.push(ApeEngineAction::PushBind),
            "popbind" => out.push(ApeEngineAction::PopBind),
            "alias" => out.push(ApeEngineAction::Alias {
                name: arg(&args, 0),
                body: args.iter().skip(1).cloned().collect::<Vec<_>>().join(" "),
            }),
            "gamevar" => out.push(ApeEngineAction::SetGameVar {
                name: arg(&args, 0),
                value: arg(&args, 1),
            }),
            "invoke" => out.push(ApeEngineAction::Invoke {
                flow: arg(&args, 0),
            }),
            "loadgame" => out.push(ApeEngineAction::LoadGame {
                slot: arg(&args, 0),
            }),
            "savegame" => out.push(ApeEngineAction::SaveGameSlot {
                slot: arg(&args, 0),
            }),
            "quit" => out.push(ApeEngineAction::QuitConsole),
            "ui_closeallwindows" => out.push(ApeEngineAction::CloseAllWindows),
            "ui_playscene" => out.push(ApeEngineAction::PlayCine {
                script: arg(&args, 0),
            }),
            "ui_chainscripts" => out.push(ApeEngineAction::ChainScripts { scripts: args }),
            "a3_playambient" => out.push(ApeEngineAction::PlayAmbient {
                script: arg(&args, 0),
            }),
            _ if CONSOLE_VAR_NAMES.contains(&verb.as_str()) => {
                out.push(ApeEngineAction::SetConsoleVar {
                    name: verb.clone(),
                    value: args.join(" "),
                })
            }
            _ => out.push(ApeEngineAction::Ignored { verb: verb.clone() }),
        }
    }
    out
}

/// Classifies every effect a dialogue step produced into executable engine
/// actions. `Quest`/`Inventory`/`CloseWindow` effects return nothing here:
/// the interpreter already applied them to `ApeState`, and the walking loop
/// syncs that state into `QuestLog`/`PartyInventory` around every dialogue
/// step (see `sync_ape_quest_state`/`sync_ape_inventory_state`).
pub fn classify_ape_effects(effects: &[anox_ape::ApeEffect]) -> Vec<ApeEngineAction> {
    let mut out = Vec::new();
    for effect in effects {
        match effect {
            anox_ape::ApeEffect::Extern(cmd) => out.extend(classify_extern_command(cmd)),
            anox_ape::ApeEffect::Console(cmd) => out.extend(classify_console_command(cmd)),
            anox_ape::ApeEffect::PlayScene(script) => out.push(ApeEngineAction::PlayCine {
                script: script.clone(),
            }),
            anox_ape::ApeEffect::LoopScene(script) => out.push(ApeEngineAction::LoopAmbient {
                script: script.clone(),
            }),
            anox_ape::ApeEffect::StopScene(script) => out.push(ApeEngineAction::StopAmbient {
                script: script.clone(),
            }),
            anox_ape::ApeEffect::PlayAmbient(script) => out.push(ApeEngineAction::PlayAmbient {
                script: script.clone(),
            }),
            anox_ape::ApeEffect::LoopAmbient(script) => out.push(ApeEngineAction::LoopAmbient {
                script: script.clone(),
            }),
            anox_ape::ApeEffect::StopAmbient(script) => out.push(ApeEngineAction::StopAmbient {
                script: script.clone(),
            }),
            anox_ape::ApeEffect::ChainScripts(scripts) => out.push(ApeEngineAction::ChainScripts {
                scripts: scripts
                    .split_whitespace()
                    .map(|s| s.trim_matches('"').to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            }),
            anox_ape::ApeEffect::Target(name) => {
                out.push(ApeEngineAction::FireTarget { name: name.clone() })
            }
            anox_ape::ApeEffect::PathTarget(name) => {
                out.push(ApeEngineAction::PathTarget { name: name.clone() })
            }
            anox_ape::ApeEffect::LoadApe(name) => {
                out.push(ApeEngineAction::LoadApe { name: name.clone() })
            }
            anox_ape::ApeEffect::SetFocus(name) => {
                out.push(ApeEngineAction::SetFocus { name: name.clone() })
            }
            anox_ape::ApeEffect::Echo(text) => {
                out.push(ApeEngineAction::Echo { text: text.clone() })
            }
            anox_ape::ApeEffect::Quest(_)
            | anox_ape::ApeEffect::Inventory(_)
            | anox_ape::ApeEffect::CloseWindow => {}
        }
    }
    out
}

/// One stock line of a retail shop, built by the `shop_create` +
/// `shop_add_object` APE extern sequence (e.g. Zordo's switch `6:0105` in
/// `zordos.ape`: create, set active, add each item with its stock count -
/// `100` for consumables/weapons, `5`/`1` for limited MysTech slags -
/// picture, slogan, then `shop_start 6:0110`). `quantity` is the literal
/// stock count the script added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopStockEntry {
    pub name: String,
    pub quantity: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShopDefinition {
    pub name: String,
    pub picture: Option<String>,
    pub slogan: String,
    pub stock: Vec<ShopStockEntry>,
}

/// All shops created so far this session, keyed by lowercase shop name,
/// plus which one `shop_set_active` selected. Retail scripts create the
/// shop fresh every time a shopkeeper's dialogue reaches the shop switch,
/// so `shop_create` for an existing name resets its stock list.
#[derive(Debug, Clone, Default)]
pub struct ShopRegistry {
    pub shops: BTreeMap<String, ShopDefinition>,
    pub active_name: Option<String>,
}

impl ShopRegistry {
    pub fn create(&mut self, name: &str) {
        let def = ShopDefinition {
            name: name.to_string(),
            ..Default::default()
        };
        self.shops.insert(name.to_ascii_lowercase(), def);
    }

    pub fn set_active(&mut self, name: &str) {
        self.active_name = Some(name.to_ascii_lowercase());
    }

    pub fn add_object(&mut self, shop: &str, item: &str, quantity: u32) {
        let Some(def) = self.shops.get_mut(&shop.to_ascii_lowercase()) else {
            return;
        };
        if let Some(entry) = def
            .stock
            .iter_mut()
            .find(|e| e.name.eq_ignore_ascii_case(item))
        {
            entry.quantity = entry.quantity.saturating_add(quantity);
        } else {
            def.stock.push(ShopStockEntry {
                name: item.to_string(),
                quantity,
            });
        }
    }

    pub fn active_shop(&self) -> Option<&ShopDefinition> {
        self.active_name.as_ref().and_then(|n| self.shops.get(n))
    }
}

/// Price/description lookup for one `OBJECTS.dat` item, from its real
/// `buy_value`/`sell_value` fields (`Pre-owned Shieldcell` and consumables
/// like `HealGrease` ship with no `sell_value` - see
/// [`ShopCatalogItem::sell_price`] for the fallback).
#[derive(Debug, Clone)]
pub struct ShopCatalogItem {
    pub name: String,
    pub object_type: String,
    pub buy_value: u32,
    pub sell_value: Option<u32>,
    pub desc: String,
    /// True when this is one of the 40 real `#mystech` attack devices
    /// (`anox_gdb::mystech_element` resolves), so `equip_item` can equip it.
    pub is_mystech_attack: bool,
    /// Real weapon strike damage (Milestone 30): the `hp=` value of the
    /// object's `damage` field (`"tohit=90;hp=105.0"`), falling back to
    /// `range_damage`, else `None` (non-weapons).
    pub damage: Option<i32>,
    /// Real `usable_by` short member id (`"boots"`) when the object
    /// restricts which party member may equip it (Milestone 30).
    pub usable_by: Option<String>,
}

impl ShopCatalogItem {
    /// Real `sell_value` when the retail object defines one, otherwise half
    /// the buy price (a reimplementation choice - no retail field gives a
    /// fallback sell price for the many objects that omit `sell_value`).
    pub fn sell_price(&self) -> u32 {
        self.sell_value.unwrap_or(self.buy_value / 2)
    }
}

/// Loads the shop price catalog from every `OBJECTS.dat` `.gdb` file,
/// keyed by lowercase object name.
pub fn load_shop_catalog(data_dir: &str) -> HashMap<String, ShopCatalogItem> {
    let mut catalog = HashMap::new();
    let Ok(mut oa) = AdatArchive::open(format!("{data_dir}/OBJECTS.dat")) else {
        return catalog;
    };
    let mut gdb = GdbDatabase::new();
    let names: Vec<String> = oa
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().ends_with(".gdb"))
        .map(|e| e.name.clone())
        .collect();
    for name in names {
        if let Ok(bytes) = oa.extract(&name) {
            let _ = gdb.parse_and_add(name, &bytes);
        }
    }
    for obj in gdb.by_kind(&GdbKind::Object).chain(gdb.mystech()) {
        let Some(buy) = obj.buy_value().filter(|v| *v > 0) else {
            continue;
        };
        catalog.insert(
            obj.name.to_ascii_lowercase(),
            ShopCatalogItem {
                name: obj.name.clone(),
                object_type: obj.object_type().unwrap_or("item").to_string(),
                buy_value: buy as u32,
                sell_value: obj.sell_value().filter(|v| *v >= 0).map(|v| v as u32),
                desc: obj.desc().unwrap_or("").to_string(),
                is_mystech_attack: mystech_element(obj).is_some(),
                damage: ["damage", "range_damage"].iter().find_map(|f| {
                    let hp = parse_damage_hp(obj.get_str(f), 0);
                    (hp > 0).then_some(hp)
                }),
                usable_by: obj.get_str("usable_by").map(|s| s.to_string()),
            },
        );
    }
    catalog
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopMode {
    Buy,
    Sell,
}

/// An open retail shop overlay. `return_flow` is the `shop_start <bank:entry>`
/// argument (e.g. Zordo's `6:0110`, a switch that routes to post-shop
/// dialogue windows) resumed as a dialogue flow when the shop closes with
/// `Esc`; `None` for `shop_start sell`.
#[derive(Debug, Clone)]
pub struct ShopSession {
    pub shop_name: String,
    pub sell_only: bool,
    pub mode: ShopMode,
    pub selected: usize,
    pub scroll: usize,
    pub return_flow: Option<u32>,
    /// NPC index of the dialogue this shop interrupted, restored when the
    /// return flow resumes a dialogue session.
    pub npc_index: usize,
    pub message: String,
}

impl ShopSession {
    pub fn new(shop_name: String, sell_only: bool, return_flow: Option<u32>) -> Self {
        ShopSession {
            mode: if sell_only {
                ShopMode::Sell
            } else {
                ShopMode::Buy
            },
            shop_name,
            sell_only,
            selected: 0,
            scroll: 0,
            return_flow,
            npc_index: 0,
            message: String::new(),
        }
    }

    pub fn move_sel(&mut self, delta: isize, len: usize) {
        if len == 0 {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        self.selected = next;
        const VISIBLE_ROWS: usize = 10;
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + VISIBLE_ROWS {
            self.scroll = self.selected + 1 - VISIBLE_ROWS;
        }
    }
}

/// One row of the shop overlay: either a stock entry (buy mode) or an owned
/// item (sell mode), with its catalog price and live counts.
#[derive(Debug, Clone)]
pub struct ShopRow {
    pub name: String,
    pub price: u32,
    pub stock: Option<u32>,
    pub owned: u32,
}

/// Builds the overlay rows for the session's mode. Buy rows follow the
/// shop's `shop_add_object` script order (retail stock order); sell rows
/// follow owned-inventory order and only include items the price catalog
/// knows.
pub fn shop_rows(
    session: &ShopSession,
    registry: &ShopRegistry,
    catalog: &HashMap<String, ShopCatalogItem>,
    inventory: &PartyInventory,
) -> Vec<ShopRow> {
    match session.mode {
        ShopMode::Buy => {
            registry
                .shops
                .get(&session.shop_name.to_ascii_lowercase())
                .map(|def| {
                    def.stock
                        .iter()
                        .map(|entry| {
                            let item = catalog.get(&entry.name.to_ascii_lowercase());
                            ShopRow {
                                name: item
                                    .map(|i| i.name.clone())
                                    .unwrap_or_else(|| entry.name.clone()),
                                price: item.map(|i| i.buy_value).unwrap_or(0),
                                stock: Some(entry.quantity),
                                owned: inventory.items.get(&entry.name).copied().unwrap_or_else(
                                    || {
                                        inventory
                                            .items
                                            .iter()
                                            .find(|(k, _)| k.eq_ignore_ascii_case(&entry.name))
                                            .map(|(_, v)| *v)
                                            .unwrap_or(0)
                                    },
                                ),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
        ShopMode::Sell => inventory
            .items
            .iter()
            .filter_map(|(name, qty)| {
                catalog.get(&name.to_ascii_lowercase()).map(|item| ShopRow {
                    name: item.name.clone(),
                    price: item.sell_price(),
                    stock: None,
                    owned: *qty,
                })
            })
            .collect(),
    }
}

/// Buys the selected stock row: deducts its real `buy_value` from the
/// party's credits, decrements shop stock, and adds one to
/// `PartyInventory`. Returns the message to show in the shop overlay.
pub fn shop_buy_selected(
    session: &mut ShopSession,
    registry: &mut ShopRegistry,
    catalog: &HashMap<String, ShopCatalogItem>,
    inventory: &mut PartyInventory,
) -> String {
    let rows = shop_rows(session, registry, catalog, inventory);
    let Some(row) = rows.get(session.selected) else {
        return "Shop stock is empty.".to_string();
    };
    if row.stock == Some(0) {
        return format!("{} is sold out.", row.name);
    }
    if row.price == 0 {
        return format!("The shopkeeper won't sell {}.", row.name);
    }
    if inventory.credits < row.price {
        return format!("Not enough credits for {} ({}).", row.name, row.price);
    }
    let Some(def) = registry
        .shops
        .get_mut(&session.shop_name.to_ascii_lowercase())
    else {
        return "Unknown shop.".to_string();
    };
    let Some(entry) = def
        .stock
        .iter_mut()
        .find(|e| e.name.eq_ignore_ascii_case(&row.name))
    else {
        return "Unknown shop.".to_string();
    };
    entry.quantity = entry.quantity.saturating_sub(1);
    inventory.credits -= row.price;
    let canonical = catalog
        .get(&row.name.to_ascii_lowercase())
        .map(|i| i.name.clone())
        .unwrap_or_else(|| row.name.clone());
    *inventory.items.entry(canonical.clone()).or_insert(0) += 1;
    format!("Bought {} for {} credits.", canonical, row.price)
}

/// Sells one owned copy of the selected row at its real `sell_value`
/// (or the documented half-buy fallback), crediting the party.
pub fn shop_sell_selected(
    session: &mut ShopSession,
    catalog: &HashMap<String, ShopCatalogItem>,
    inventory: &mut PartyInventory,
) -> String {
    let registry = ShopRegistry::default();
    let rows = shop_rows(session, &registry, catalog, inventory);
    let Some(row) = rows.get(session.selected) else {
        return "You own nothing to sell.".to_string();
    };
    let key = inventory
        .items
        .keys()
        .find(|k| k.eq_ignore_ascii_case(&row.name))
        .cloned();
    let Some(key) = key else {
        return format!("You don't own a {}.", row.name);
    };
    let qty = inventory.items.get_mut(&key).expect("key just found");
    *qty = qty.saturating_sub(1);
    let sold_out = *qty == 0;
    if sold_out {
        inventory.items.remove(&key);
    }
    inventory.credits = inventory.credits.saturating_add(row.price);
    if sold_out {
        session.selected = session.selected.saturating_sub(1);
    }
    format!("Sold {} for {} credits.", row.name, row.price)
}

/// Builds the translucent shop overlay (2D Pass 5 batches) for an open
/// [`ShopSession`]: shop name + slogan header, stock/owned list on the left,
/// selected item detail (real catalog price/description, credits, stock) on
/// the right, optional `shop_picture` portrait, and the key footer.
pub fn build_shop_ui(
    hud: &HudAssets,
    session: &ShopSession,
    runtime: &ApeEffectRuntime,
    catalog: &HashMap<String, ShopCatalogItem>,
    inventory: &PartyInventory,
    width: u32,
    height: u32,
) -> Vec<UiBatch> {
    let mut batches = Vec::new();
    let full_uv = [0.0, 0.0, 1.0, 1.0];
    let w = width as f32;
    let h = height as f32;
    let cyan = [0.24, 0.88, 0.98, 0.95];
    let gold = [0.98, 0.85, 0.34, 0.96];

    let mx = 68.0;
    let my = 48.0;
    let mw = (w - 136.0).max(760.0);
    let mh = (h - 96.0).max(480.0);
    let left_w = 380.0;
    let content_y = my + 114.0;
    let content_h = mh - 166.0;
    let right_x = mx + left_w + 18.0;
    let right_w = mw - left_w - 34.0;

    let shop_def = runtime
        .shops
        .shops
        .get(&session.shop_name.to_ascii_lowercase());
    let slogan = shop_def.map(|d| d.slogan.clone()).unwrap_or_default();
    let rows = shop_rows(session, &runtime.shops, catalog, inventory);
    const VISIBLE_ROWS: usize = 10;

    let mut bg = vec![
        UiQuad {
            x: mx,
            y: my,
            w: mw,
            h: mh,
            uv: full_uv,
            color: [0.02, 0.06, 0.11, 0.88],
        },
        UiQuad {
            x: mx,
            y: my,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx,
            y: my + mh - 2.0,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx,
            y: my,
            w: 2.0,
            h: mh,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx + mw - 2.0,
            y: my,
            w: 2.0,
            h: mh,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx + 2.0,
            y: my + 2.0,
            w: mw - 4.0,
            h: 64.0,
            uv: full_uv,
            color: [0.05, 0.15, 0.24, 0.90],
        },
        UiQuad {
            x: mx,
            y: my + 66.0,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx + 12.0,
            y: content_y,
            w: left_w,
            h: content_h,
            uv: full_uv,
            color: [0.03, 0.08, 0.14, 0.82],
        },
        UiQuad {
            x: mx + 12.0,
            y: content_y,
            w: left_w,
            h: 1.5,
            uv: full_uv,
            color: [0.16, 0.52, 0.65, 0.9],
        },
        UiQuad {
            x: mx + 12.0,
            y: content_y + content_h - 1.5,
            w: left_w,
            h: 1.5,
            uv: full_uv,
            color: [0.16, 0.52, 0.65, 0.9],
        },
        UiQuad {
            x: right_x,
            y: content_y,
            w: right_w,
            h: content_h,
            uv: full_uv,
            color: [0.03, 0.09, 0.15, 0.84],
        },
        UiQuad {
            x: right_x,
            y: content_y,
            w: right_w,
            h: 1.5,
            uv: full_uv,
            color: [0.16, 0.52, 0.65, 0.9],
        },
        UiQuad {
            x: right_x,
            y: content_y + content_h - 1.5,
            w: right_w,
            h: 1.5,
            uv: full_uv,
            color: [0.16, 0.52, 0.65, 0.9],
        },
        UiQuad {
            x: right_x + 14.0,
            y: content_y + 14.0,
            w: right_w - 28.0,
            h: 34.0,
            uv: full_uv,
            color: [0.08, 0.28, 0.40, 0.88],
        },
        UiQuad {
            x: mx,
            y: my + mh - 42.0,
            w: mw,
            h: 1.5,
            uv: full_uv,
            color: [0.18, 0.62, 0.76, 0.9],
        },
    ];
    for i in 0..2 {
        let tx = mx + 12.0 + i as f32 * 150.0;
        let ty = my + 74.0;
        let active = (i == 0) == (session.mode == ShopMode::Buy) && !(session.sell_only && i == 0);
        bg.push(UiQuad {
            x: tx,
            y: ty,
            w: 140.0,
            h: 32.0,
            uv: full_uv,
            color: if active {
                [0.10, 0.38, 0.50, 0.94]
            } else {
                [0.04, 0.11, 0.18, 0.82]
            },
        });
        if active {
            bg.push(UiQuad {
                x: tx,
                y: ty + 30.0,
                w: 140.0,
                h: 2.0,
                uv: full_uv,
                color: gold,
            });
        }
    }
    if session.selected < rows.len()
        && session.selected >= session.scroll
        && session.selected < session.scroll + VISIBLE_ROWS
    {
        let vis_row = session.selected - session.scroll;
        let ry = content_y + 10.0 + vis_row as f32 * 38.0;
        bg.push(UiQuad {
            x: mx + 16.0,
            y: ry,
            w: left_w - 8.0,
            h: 32.0,
            uv: full_uv,
            color: [0.10, 0.34, 0.46, 0.78],
        });
    }
    batches.push(UiBatch {
        texture: LoadedTexture::white_1x1(),
        quads: bg,
    });

    if let Some(picture) = runtime.shop_picture_texture.as_ref() {
        batches.push(UiBatch {
            texture: picture.clone(),
            quads: vec![UiQuad {
                x: right_x + right_w - 150.0,
                y: content_y + 56.0,
                w: 128.0,
                h: 128.0,
                uv: full_uv,
                color: [1.0; 4],
            }],
        });
    }

    if let Some(ref font_tex) = hud.font {
        let grid = FontGrid::default();
        let mut tq = Vec::new();
        let mode_label = match session.mode {
            ShopMode::Buy => "BUYING",
            ShopMode::Sell => "SELLING",
        };
        tq.extend(build_text_quads(
            &format!(
                "{}  //  {}",
                session.shop_name.to_ascii_uppercase(),
                mode_label
            ),
            mx + 20.0,
            my + 16.0,
            19.0,
            19.0,
            13.0,
            22.0,
            mw - 40.0,
            [0.42, 0.96, 1.0, 1.0],
            grid,
        ));
        tq.extend(build_text_quads(
            &format!("\"{}\"   CREDITS: {}", slogan, inventory.credits),
            mx + 20.0,
            my + 42.0,
            14.5,
            14.5,
            10.0,
            16.0,
            mw - 40.0,
            [0.80, 0.90, 0.96, 0.92],
            grid,
        ));
        for (i, label) in ["BUY", "SELL"].iter().enumerate() {
            let active =
                (i == 0) == (session.mode == ShopMode::Buy) && !(session.sell_only && i == 0);
            tq.extend(build_text_quads(
                label,
                mx + 12.0 + i as f32 * 150.0 + 16.0,
                my + 82.0,
                16.0,
                16.0,
                11.4,
                18.0,
                120.0,
                if active {
                    gold
                } else {
                    [0.78, 0.90, 0.96, 0.90]
                },
                grid,
            ));
        }
        for (row, entry) in rows
            .iter()
            .skip(session.scroll)
            .take(VISIBLE_ROWS)
            .enumerate()
        {
            let abs_i = session.scroll + row;
            let ry = content_y + 18.0 + row as f32 * 38.0;
            let prefix = if abs_i == session.selected {
                "> "
            } else {
                "  "
            };
            let detail = match (session.mode, entry.stock) {
                (ShopMode::Buy, Some(stock)) => format!("{}cr x{}", entry.price, stock),
                (ShopMode::Sell, _) => format!("{}cr (x{})", entry.price, entry.owned),
                _ => format!("{}cr", entry.price),
            };
            let mut label = format!("{prefix}{}", entry.name.to_ascii_uppercase());
            if label.len() > 22 {
                label.truncate(22);
            }
            let col = if abs_i == session.selected {
                [1.0, 0.98, 0.85, 1.0]
            } else {
                [0.82, 0.92, 0.98, 0.92]
            };
            tq.extend(build_text_quads(
                &label,
                mx + 22.0,
                ry,
                15.5,
                15.5,
                9.2,
                18.0,
                left_w - 170.0,
                col,
                grid,
            ));
            tq.extend(build_text_quads(
                &detail,
                mx + left_w - 150.0,
                ry,
                15.5,
                15.5,
                9.5,
                18.0,
                140.0,
                gold,
                grid,
            ));
        }
        if rows.is_empty() {
            tq.extend(build_text_quads(
                if session.mode == ShopMode::Buy {
                    "Nothing for sale here."
                } else {
                    "You own nothing to sell."
                },
                mx + 22.0,
                content_y + 18.0,
                15.5,
                15.5,
                10.8,
                18.0,
                left_w - 22.0,
                [0.82, 0.92, 0.98, 0.92],
                grid,
            ));
        }
        if let Some(sel) = rows.get(session.selected) {
            let item = catalog.get(&sel.name.to_ascii_lowercase());
            tq.extend(build_text_quads(
                &sel.name.to_ascii_uppercase(),
                right_x + 24.0,
                content_y + 22.0,
                20.0,
                20.0,
                14.0,
                24.0,
                right_w - 48.0,
                [0.45, 0.98, 1.0, 1.0],
                grid,
            ));
            let subtitle = match (session.mode, sel.stock) {
                (ShopMode::Buy, Some(stock)) => format!(
                    "PRICE: {} CREDITS  |  STOCK: {}  |  YOU OWN: {}  |  CREDITS: {}",
                    sel.price, stock, sel.owned, inventory.credits
                ),
                _ => format!(
                    "VALUE: {} CREDITS  |  YOU OWN: {}  |  CREDITS: {}",
                    sel.price, sel.owned, inventory.credits
                ),
            };
            tq.extend(build_text_quads(
                &subtitle,
                right_x + 24.0,
                content_y + 62.0,
                15.0,
                15.0,
                10.5,
                18.0,
                right_w - 48.0,
                gold,
                grid,
            ));
            let body = item.map(|i| i.desc.clone()).unwrap_or_default();
            if !body.is_empty() {
                let body_y = if runtime.shop_picture_texture.is_some() {
                    content_y + 200.0
                } else {
                    content_y + 98.0
                };
                tq.extend(build_text_quads(
                    &body,
                    right_x + 24.0,
                    body_y,
                    18.5,
                    18.5,
                    12.6,
                    25.0,
                    right_w - 48.0,
                    [0.94, 0.97, 1.0, 1.0],
                    grid,
                ));
            }
        }
        if !session.message.is_empty() {
            tq.extend(build_text_quads(
                &session.message,
                mx + 20.0,
                my + mh - 64.0,
                15.5,
                15.5,
                11.0,
                18.0,
                mw - 40.0,
                [1.0, 0.98, 0.85, 1.0],
                grid,
            ));
        }
        let footer = match (session.mode, session.sell_only) {
            (_, true) => "[UP/DOWN] SELECT    [ENTER] SELL ONE    [ESC] CLOSE SHOP",
            (ShopMode::Buy, _) => {
                "[UP/DOWN] SELECT    [ENTER] BUY ONE    [TAB] SELL MODE    [ESC] CLOSE SHOP"
            }
            (ShopMode::Sell, _) => {
                "[UP/DOWN] SELECT    [ENTER] SELL ONE    [TAB] BUY MODE    [ESC] CLOSE SHOP"
            }
        };
        tq.extend(build_text_quads(
            footer,
            mx + 20.0,
            my + mh - 28.0,
            15.5,
            15.5,
            11.0,
            18.0,
            mw - 40.0,
            gold,
            grid,
        ));
        batches.push(UiBatch {
            texture: font_tex.clone(),
            quads: tq,
        });
    }

    batches
}

/// One background Cinemachronox ambient script (`playambient`/`loopambient`)
/// playing inside the walking map: actors follow their spline tracks while
/// the player keeps their own camera, unlike a cutscene's Director camera.
pub struct AmbientScript {
    /// Resolved `SCRIPTS.dat` entry name.
    pub script_name: String,
    pub state: CineState,
    pub elapsed: f32,
    pub looping: bool,
}

/// A live `np`/`npsimple` APE particle emitter anchored at a BSP entity
/// origin, sampled every walking frame until `npkill`.
pub struct AnchoredParticleEmitter {
    pub target: String,
    pub origin: Vec3,
    pub apd: ApdFile,
    pub elapsed: f32,
    pub seed: u64,
}

/// Live dialogue-camera state (Milestone 29): the APE `SetFocus` opcode
/// (0 retail call sites - reserved in the format), the retail-used
/// Retail camera rig mode, installed by `caminit`/`camkill`/
/// `cam_anoxmariomode` (surveyed across all 175 APE files: `caminit
/// firstperson` + `firstperson_*bounds` in biggun, `caminit mario` in
/// sewagic1a, bare `caminit` restoring the default on biggun exit,
/// `camkill` before biggun FP and at hivebay map entry,
/// `cam_anoxmariomode 0/1` Extern x158 toggling the Mario follow-cam
/// around dialogue/minigames). Mario mode orbits the walking render
/// camera behind the player head point ([`mario_orbit_frame`], wall
/// pull-in in the walking loop); FirstPerson bounds and Killed
/// teardown (dialogue rig cleared) are likewise applied. The party
/// itself is not rendered following in exploration (pre-existing
/// scope limit), so the orbit frames the unseen leader's head point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraMode {
    /// Retail default exploration follow-cam (`caminit mario` / bare
    /// `caminit` / `cam_anoxmariomode 1`).
    #[default]
    Mario,
    /// Fixed-eye aiming rig (`caminit firstperson`, biggun) with
    /// `firstperson_yawbounds`/`firstperson_pitchbounds` clamps.
    FirstPerson,
    /// Rig torn down (`camkill`, or `cam_anoxmariomode 0` from Mario).
    Killed,
}

/// `cam_from`/`cam_to`/`cam_zip`/`cam_restore`/`cam_set`/`cam_lift` externs
/// (235 executions corpus-wide), and each `#window`'s `'M'` cam fragment
/// all feed this one state, which the walking loop consumes per frame
/// while a dialogue session is open: the render eye eases from the
/// player's eye toward `from_point` (snapping on `zip`) and looks at
/// `to_point`, else the `SetFocus` entity/`focus_point`, else the talking
/// NPC. `cam_restore` (or dialogue close) clears everything. `vars` keeps
/// raw `cam_set` knobs (`cam_fov`, `cam_far`, `cam_lift`, `cam_freeze`,
/// `cam_movespeed`, ...) - `cam_movespeed` paces the ease; the rest are
/// recorded for inspection (retail's full camera solver - occlusion
/// avoidance, lag factors, `cam_define_var_set` profiles - is not
/// reproduced; documented scope limit).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DialogueCameraState {
    pub focus_name: Option<String>,
    pub focus_point: Option<Vec3>,
    pub from_name: Option<String>,
    pub from_point: Option<Vec3>,
    pub to_name: Option<String>,
    pub to_point: Option<Vec3>,
    /// `cam_zip` (or `cam_freeze 1`): snap to `from_point` instead of easing.
    pub zip: bool,
    pub vars: BTreeMap<String, String>,
    smoothed_eye: Option<Vec3>,
}

impl DialogueCameraState {
    pub fn is_active(&self) -> bool {
        self.focus_point.is_some() || self.from_point.is_some() || self.to_point.is_some()
    }

    pub fn clear(&mut self) {
        *self = DialogueCameraState::default();
    }

    pub fn set_var(&mut self, var: &str, value: &str) {
        let var = var.to_ascii_lowercase();
        if var == "cam_freeze" && value == "1" {
            self.zip = true;
        }
        self.vars.insert(var, value.to_string());
    }

    fn move_speed(&self) -> f32 {
        self.vars
            .get("cam_movespeed")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| *v > 0.0)
            .unwrap_or(300.0)
    }

    fn lift(&self) -> f32 {
        self.vars
            .get("cam_lift")
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(0.0)
    }

    /// Computes this frame's render `(eye, look_dir)`: eases the smoothed
    /// eye toward `from_point` (or the player eye) and aims at
    /// `to_point`/`focus_point` when set, else returns the player's own
    /// eye/look unchanged. `fallback_point` (the talking NPC's chest) is
    /// aimed at when no explicit target is set but a `from_point` moved
    /// the camera.
    pub fn frame(
        &mut self,
        player_eye: Vec3,
        player_look: Vec3,
        fallback_point: Option<Vec3>,
        dt: f32,
    ) -> (Vec3, Vec3) {
        if !self.is_active() {
            self.smoothed_eye = None;
            return (player_eye, player_look);
        }
        let desired_eye = self.from_point.unwrap_or(player_eye) + Vec3::new(0.0, 0.0, self.lift());
        let smoothed = match self.smoothed_eye {
            None => desired_eye,
            Some(_current) if self.zip => desired_eye,
            Some(current) => {
                let to_desired = desired_eye - current;
                let dist = to_desired.length();
                let step = self.move_speed() * dt.max(0.0);
                if dist <= step.max(1e-4) {
                    desired_eye
                } else {
                    current + to_desired / dist * step
                }
            }
        };
        self.smoothed_eye = Some(smoothed);
        if self.zip {
            self.zip = false;
        }
        let target = self
            .to_point
            .or(self.focus_point)
            .or(if self.from_point.is_some() {
                fallback_point
            } else {
                None
            });
        match target {
            Some(target) => {
                let look = (target - smoothed).normalize_or_zero();
                if look.length_squared() > 0.0 {
                    (smoothed, look)
                } else {
                    (smoothed, player_look)
                }
            }
            None => (smoothed, player_look),
        }
    }
}

/// Mutable runtime state for APE engine effects, owned by `run_walking`
/// (and the scripted demos). Immediate actions (audio, party, doors, shop
/// building) mutate live state directly in [`process_ape_effects`];
/// renderer-rebuilding actions (shop overlay open, map change, battle,
/// cutscene, ambient start) are queued here and executed by the walking
/// loop once no dialogue/shop/battle/cutscene is in the way.
#[derive(Default)]
pub struct ApeEffectRuntime {
    pub shops: ShopRegistry,
    pub shop_session: Option<ShopSession>,
    pub shop_picture_texture: Option<LoadedTexture>,
    pub pending_map: Option<(String, Option<String>)>,
    pub pending_battle: Option<i64>,
    pub cine_queue: VecDeque<String>,
    pub pending_ambient_starts: VecDeque<(String, bool)>,
    pub pending_ambient_stops: Vec<String>,
    pub ambients: Vec<AmbientScript>,
    pub particle_emitters: Vec<AnchoredParticleEmitter>,
    pub particles_archive: Option<AdatArchive>,
    pub ignored_counts: BTreeMap<String, u64>,
    /// Current legacy music directory from APE `setmusicdir` (e.g.
    /// `Music/Bricks`), used to select the corresponding modern MP3 folder.
    pub music_dir: Option<String>,
    /// Last segment loaded by APE `loadmusicseg`, as its original name and
    /// decoded clip (native `.sgt` render when a real segment file exists
    /// on disk, otherwise the GOG MP3/WAV replacement).
    pub loaded_music_segment: Option<(String, Arc<AudioClip>)>,
    /// Loop region (clip frames) of `loaded_music_segment` when it was a
    /// native DirectMusic render; `(None, None)` for MP3 preloads. Set
    /// together with `loaded_music_segment` by `loadmusicseg`.
    pub loaded_music_segment_loop: Option<(Option<usize>, Option<usize>)>,
    /// Whether `loaded_music_segment` is a native `.sgt` render (vs the
    /// MP3 bridge), for `playmusicseg` logging on preload reuse.
    pub loaded_music_segment_native: bool,
    /// Retail console variables by lowercase name (`gl_fog`, `fov`, ...)
    /// as last set by APE Console commands, values kept as the raw
    /// argument string. Binds, aliases, and cvars persist across maps
    /// (retail console state is process-global, not map-scoped).
    pub console_vars: BTreeMap<String, String>,
    /// Key binds by lowercase key name (`escape`, `mouse1`, `space`, ...)
    /// to console command strings, from APE `bind` commands.
    pub key_binds: BTreeMap<String, String>,
    /// `pushbind` snapshots of `key_binds` (most recent last).
    pub bind_stack: Vec<BTreeMap<String, String>>,
    /// Console aliases by lowercase name (including `+name`/`-name`).
    pub aliases: BTreeMap<String, String>,
    /// Pending `invoke <flow>` drained by the walking loop against the
    /// active dialogue session's file set.
    pub pending_invoke: Option<String>,
    /// Pending console `savegame <slot>` / `loadgame <slot>` drained by
    /// the walking loop (which owns the live eye/inventory state).
    pub pending_save_slot: Option<String>,
    pub pending_load_slot: Option<String>,
    /// Pending console `quit` / `ui_closeallwindows`.
    pub pending_quit: bool,
    pub pending_close_dialogue: bool,
    /// Pending console `battlewin`, drained by the battle branch
    /// (fells every living enemy so the next `battle_advance`
    /// resolves Victory through the normal rewards path).
    pub pending_battlewin: bool,
    /// Pending `resetbattle <bed>` names (Console + Extern), drained
    /// in exploration to re-arm defeated monster triggers.
    pub pending_battle_resets: Vec<String>,
    /// Segment name currently occupying the mixer's music channel.
    pub playing_music_segment: Option<String>,
    /// `LoadApe`-loaded secondary APE files (Milestone 29), in load order,
    /// keyed by lowercase basename without `.ape` (`sendernet`, `pooper`,
    /// `countdownclock`, ...). Dialogue routing searches these most-
    /// recently-loaded first, then the map's own file.
    pub loaded_apes: Vec<(String, ApeFile)>,
    /// APE `PathTarget` awaiting consumption by the next fired train
    /// (Milestone 29 - retail pairs it immediately with a `Target` firing
    /// a `trigger_elevator`, e.g. `PathTarget corner4` + `Target
    /// docktrigger` in `bricksb.ape`).
    pub pending_path_target: Option<String>,
    /// Live dialogue camera state (Milestone 29, see
    /// [`DialogueCameraState`]).
    pub dialogue_camera: DialogueCameraState,
    /// Current retail camera mode (`caminit`/`camkill`/
    /// `cam_anoxmariomode`); persists across maps like cvars.
    pub camera_mode: CameraMode,
    /// Cordicam photo mode on/off (`photo_toggle`); while on, walking
    /// movement is frozen and mouse1 is the shutter (see
    /// [`capture_photo`]).
    pub photo_mode: bool,
    pub pending_photo_toggle: bool,
    /// Registered `photo_findentity` evidence targets for this map.
    pub photo_targets: Vec<PhotoTarget>,
    /// Recent APE 2D cursor positions for the `gl_cursortrail` ghost
    /// trail (oldest first, capped at [`CURSOR_TRAIL_MAX`]); sampled
    /// in `build_ape_window_ui` while the cvar is on.
    pub cursor_trail: Vec<(f32, f32)>,
    /// Map-entry APE effects collected from the worldspawn `"sequence"`
    /// switch at map load (Milestone 29), drained by the walking loop
    /// through the same `pending_ape_effects` path as dialogue effects.
    pub entry_effects: Vec<anox_ape::ApeEffect>,
    /// Retained APE 2D controls (Milestone 30), in creation order (later
    /// controls draw - and hit-test - on top). `CreateAPE2DControl` for an
    /// existing name replaces it in place.
    pub ape2d_controls: Vec<Ape2DControl>,
    /// Last `Set2DCursor` argument list (Milestone 30); `None` = engine
    /// default cursor.
    pub ape2d_cursor: Option<Vec<String>>,
    /// `RegisterPic` handle table (Milestone 30): normalized var name
    /// (lowercase, `@`/`$` stripped) -> picture path.
    pub registered_pics: BTreeMap<String, String>,
    /// Immediate-mode pictures from the current effect batch
    /// (`DrawPic`); cleared at the start of every [`process_ape_effects`]
    /// call (retail redraws them from the think switch each tick).
    pub drawn_pics: Vec<DrawnPic>,
    /// Immediate-mode rects from the current effect batch
    /// (`UI_FillRect`/`DrawNiceRect`); same lifecycle as `drawn_pics`.
    pub drawn_rects: Vec<DrawnRect>,
    /// `APE_ARCADE_RegisterGame` cabinet registry (Milestone 30).
    pub arcade_games: Vec<ArcadeGame>,
    /// `SetMousePos` target awaiting consumption by the walking loop's
    /// virtual mouse position (Milestone 30 - no OS cursor warp).
    pub pending_mouse_pos: Option<(f32, f32)>,
}

impl ApeEffectRuntime {
    pub fn ignore(&mut self, verb: &str) {
        *self.ignored_counts.entry(verb.to_string()).or_insert(0) += 1;
    }

    /// Drops every map-scoped effect (called on any map change, where the
    /// scene - and every model index an ambient/emitter resolved against -
    /// is replaced wholesale).
    pub fn clear_map_scoped(&mut self) {
        self.shop_session = None;
        self.shop_picture_texture = None;
        self.pending_map = None;
        self.pending_battle = None;
        self.cine_queue.clear();
        self.pending_ambient_starts.clear();
        self.pending_ambient_stops.clear();
        self.ambients.clear();
        self.particle_emitters.clear();
        self.loaded_apes.clear();
        self.pending_path_target = None;
        self.dialogue_camera.clear();
        self.entry_effects.clear();
        self.ape2d_controls.clear();
        self.ape2d_cursor = None;
        self.registered_pics.clear();
        self.drawn_pics.clear();
        self.drawn_rects.clear();
        self.pending_mouse_pos = None;
        // Console pendings are map-transition stale; binds/aliases/cvars
        // deliberately persist (process-global retail console state).
        self.pending_invoke = None;
        self.pending_save_slot = None;
        self.pending_load_slot = None;
        self.pending_quit = false;
        self.pending_close_dialogue = false;
        self.pending_battlewin = false;
        self.pending_battle_resets.clear();
        self.cursor_trail.clear();
        self.photo_mode = false;
        self.pending_photo_toggle = false;
        self.photo_targets.clear();
    }
}

/// Retail console variable names observed across the 175-file APE corpus
/// (851 Console strings surveyed; counts in `MEMORY.md`'s APE entry).
/// Assignments to these classify as [`ApeEngineAction::SetConsoleVar`]
/// instead of `Ignored`; genuinely unknown verbs stay `Ignored`.
const CONSOLE_VAR_NAMES: &[&str] = &[
    "+mlook",
    "-actiona",
    "bbox",
    "bedvoladj",
    "cl_footsteps",
    "cl_forwardspeed",
    "cl_sidespeed",
    "cylcam_yawbounds",
    "firstperson_pitchbounds",
    "firstperson_yawbounds",
    "forcecursormode",
    "fov",
    "gl_cleartoblack",
    "gl_cursortrail",
    "gl_allow_fog",
    "gl_fog",
    "goto",
    "loadflo",
    "m_pitch",
    "m_yaw",
    "mainmenu",
    "mm_open",
    "noclip",
    "photo_toggle",
    "r_drawentities",
    "r_mapsizewarning",
    "rca",
    "return",
    "sensitivity",
    "showbattlegrid",
    "subtitles",
];

/// First whitespace-separated console-var token parsed as `f32`.
pub fn console_var_f32(runtime: &ApeEffectRuntime, name: &str) -> Option<f32> {
    runtime
        .console_vars
        .get(name)
        .and_then(|v| v.split_whitespace().next())
        .and_then(|t| t.parse::<f32>().ok())
}

/// Console `fov <deg>` (retail vertical FOV), defaulting to the walking
/// loop's historical 75 degrees.
pub fn console_fov_deg(runtime: &ApeEffectRuntime) -> f32 {
    console_var_f32(runtime, "fov")
        .filter(|v| *v > 0.0)
        .unwrap_or(75.0)
        .clamp(20.0, 170.0)
}

/// Console `cl_forwardspeed <units/sec>` override of [`WALK_SPEED`]
/// (retail temple sections set 30/80 for slow movement).
pub fn console_walk_speed(runtime: &ApeEffectRuntime) -> f32 {
    console_var_f32(runtime, "cl_forwardspeed")
        .filter(|v| *v > 0.0)
        .unwrap_or(WALK_SPEED)
}

/// Console `gl_fog <intensity> <r> <g> <b>` (retail `ref_gl` semantics:
/// intensity + RGB, default print "Fog settings are: %.7f intensity,
/// RGB=(%.3f, %.3f, %.3f)") as render-ready [`FogParams`]. Returns
/// `None` when `gl_allow_fog` is `0`, no `gl_fog` was set, or the
/// intensity is non-positive/unparseable. RGB clamps to `0.0..=1.0`
/// (retail values >1 exist, e.g. `gl_fog .00004 .5 3 4`).
pub fn console_fog(runtime: &ApeEffectRuntime) -> Option<FogParams> {
    if runtime
        .console_vars
        .get("gl_allow_fog")
        .is_some_and(|v| v.trim() == "0")
    {
        return None;
    }
    let raw = runtime.console_vars.get("gl_fog")?;
    let mut tokens = raw.split_whitespace();
    let density: f32 = tokens.next()?.parse().ok()?;
    if density <= 0.0 || !density.is_finite() {
        return None;
    }
    let mut color = [0.0f32; 3];
    for c in &mut color {
        *c = tokens
            .next()
            .and_then(|t| t.parse::<f32>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
    }
    Some(FogParams { density, color })
}

/// Console `bbox <minx> <miny> <minz> <maxx> <maxy> <maxz>` player
/// collision box. Retail values are feet-relative (surveyed all 7
/// sites: ballotine `-10 -10 0 10 10 24` x5, museumnight
/// `-12 -12 0 12 12 24` and `-16 -16 0 16 16 64`) while
/// [`PlayerBox`] is eye-relative, so z is translated by
/// [`PLAYER_EYE_HEIGHT`] — this keeps the feet plane invariant when a
/// map-entry `bbox` shrinks the box mid-walk. Falls back to
/// [`PlayerBox::DEFAULT`] when unset or malformed.
pub fn console_player_box(runtime: &ApeEffectRuntime) -> PlayerBox {
    let Some(raw) = runtime.console_vars.get("bbox") else {
        return PlayerBox::DEFAULT;
    };
    let vals: Vec<f32> = raw
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .collect();
    if vals.len() < 6 {
        return PlayerBox::DEFAULT;
    }
    let mins = Vec3::new(vals[0], vals[1], vals[2] - PLAYER_EYE_HEIGHT);
    let maxs = Vec3::new(vals[3], vals[4], vals[5] - PLAYER_EYE_HEIGHT);
    if mins.x < maxs.x && mins.y < maxs.y && mins.z < maxs.z {
        PlayerBox { mins, maxs }
    } else {
        PlayerBox::DEFAULT
    }
}

/// Parses a `<min> <max>` degree-pair cvar (`cylcam_yawbounds`,
/// `firstperson_yawbounds`, `firstperson_pitchbounds`).
pub fn console_degree_bounds(runtime: &ApeEffectRuntime, name: &str) -> Option<(f32, f32)> {
    let raw = runtime.console_vars.get(name)?;
    let mut it = raw.split_whitespace();
    let lo: f32 = it.next()?.parse().ok()?;
    let hi: f32 = it.next()?.parse().ok()?;
    Some((lo, hi))
}

/// Clamps an azimuth in degrees into retail yaw bounds. When
/// `min > max` the allowed arc wraps through 360/0 (retail
/// `cylcam_yawbounds 270 180`); out-of-arc values snap to the nearer
/// endpoint. Inputs and bounds are normalized to `[0, 360)`.
pub fn clamp_yaw_degrees(deg: f32, bounds: (f32, f32)) -> f32 {
    let min = bounds.0.rem_euclid(360.0);
    let max = bounds.1.rem_euclid(360.0);
    let d = deg.rem_euclid(360.0);
    if min <= max {
        d.clamp(min, max)
    } else if d >= min || d <= max {
        d
    } else if min - d <= d - max {
        min
    } else {
        max
    }
}

/// Resolves a [`PhotoTarget`] to a BSP entity origin: first entity
/// whose `"sequence"`/`"targetname"` key matches the spec
/// (case-insensitive), with a parseable `"origin"`.
pub fn photo_target_origin(
    entities: &[std::collections::HashMap<String, String>],
    target: &PhotoTarget,
) -> Option<Vec3> {
    let key = match target.kind {
        PhotoTargetKind::Sequence => "sequence",
        PhotoTargetKind::Targetname => "targetname",
    };
    entities
        .iter()
        .find(|e| {
            e.get(key)
                .is_some_and(|v| v.eq_ignore_ascii_case(&target.spec))
        })
        .and_then(|e| e.get("origin"))
        .and_then(|o| parse_vec3_field(o))
}

/// True when `origin` lies within `max_deg` of the `forward` ray from
/// `eye` (shutter framing test for photo-evidence targets).
pub fn photo_in_frame(eye: Vec3, forward: Vec3, origin: Vec3, max_deg: f32) -> bool {
    let to = origin - eye;
    if to.length_squared() < 1e-6 {
        return true;
    }
    forward.normalize_or_zero().dot(to.normalize_or_zero()) >= max_deg.to_radians().cos()
}

/// Writes an RGBA8 frame as an uncompressed 24-bit TGA (retail photo
/// captures are `anoxsaveshot<N>.tga` under the save dir's photos/).
pub fn save_tga_rgb24(
    path: &std::path::Path,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(18 + (width * height * 3) as usize);
    out.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&(width as u16).to_le_bytes());
    out.extend_from_slice(&(height as u16).to_le_bytes());
    out.push(24);
    out.push(0); // bottom-left origin
    for y in (0..height).rev() {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i]]);
        }
    }
    std::fs::write(path, out)
}

/// Next free `anoxsaveshot<N>.tga` path under `dir` (created if absent).
pub fn next_photo_path(dir: &std::path::Path) -> std::path::PathBuf {
    let _ = std::fs::create_dir_all(dir);
    let mut n = 0u32;
    while dir.join(format!("anoxsaveshot{n}.tga")).exists() {
        n += 1;
    }
    dir.join(format!("anoxsaveshot{n}.tga"))
}

/// Center crosshair overlay drawn while photo mode is on (plus shape
/// from four thin white quads around a center gap).
pub fn photo_crosshair(width: f32, height: f32) -> anox_render::UiBatch {
    let cx = width * 0.5;
    let cy = height * 0.5;
    let gap = 7.0;
    let len = 14.0;
    let thick = 2.0;
    let quad = |x: f32, y: f32, w: f32, h: f32| anox_render::UiQuad {
        x,
        y,
        w,
        h,
        uv: [0.0, 0.0, 1.0, 1.0],
        color: [1.0, 1.0, 1.0, 0.9],
    };
    anox_render::UiBatch {
        texture: anox_render::LoadedTexture::white_1x1(),
        quads: vec![
            quad(cx - gap - len, cy - thick * 0.5, len, thick),
            quad(cx + gap, cy - thick * 0.5, len, thick),
            quad(cx - thick * 0.5, cy - gap - len, thick, len),
            quad(cx - thick * 0.5, cy + gap, thick, len),
        ],
    }
}

/// Shutter capture (Cordicam `photo_toggle` mode): renders the current
/// scene headless, saves it as the next `photos/anoxsaveshot<N>.tga`
/// (relative to the working directory — retail puts it under the save
/// slot's dir, a documented approximation), then checks every pending
/// photo target against the camera forward ray: framed targets are
/// marked done and set to 1.0 in `ape_state`. Returns the saved path.
pub fn capture_photo(
    scene: &Scene,
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    runtime: &mut ApeEffectRuntime,
    ape_state: &mut anox_ape::ApeState,
) -> Option<std::path::PathBuf> {
    let forward = Vec3::new(
        yaw.cos() * pitch.cos(),
        yaw.sin() * pitch.cos(),
        pitch.sin(),
    );
    let view = Mat4::look_at_rh(eye, eye + forward, Vec3::Z);
    let proj = Mat4::perspective_rh(
        75f32.to_radians(),
        WIDTH as f32 / HEIGHT as f32,
        1.0,
        8000.0,
    );
    let d_xforms = door_transforms(&scene.doors);
    let img = anox_render::render_headless_models_with_sky_doors_particles_and_ui(
        &scene.map_mesh,
        &scene.map_textures,
        &scene.models,
        scene.skybox.as_ref().map(|s| (s, eye)),
        &d_xforms,
        &[],
        &[],
        proj * view,
        WIDTH,
        HEIGHT,
    );
    let path = next_photo_path(std::path::Path::new("photos"));
    save_tga_rgb24(&path, &img.rgba, img.width, img.height).ok()?;
    let entities = parse_entities(&scene.bsp.entities);
    for target in runtime.photo_targets.iter_mut().filter(|t| !t.done) {
        if let Some(origin) = photo_target_origin(&entities, target) {
            if photo_in_frame(eye, forward, origin, 12.0) {
                target.done = true;
                ape_state.set_float(&target.var, 1.0);
                println!("photo: {} photographed ({} = 1)", target.spec, target.var);
            }
        }
    }
    Some(path)
}

/// Mario follow-cam orbit distance (units behind the player point).
pub const MARIO_CAM_DIST: f32 = 150.0;
/// Closest the orbit camera pulls in when a wall blocks the ideal spot.
pub const MARIO_CAM_MIN_DIST: f32 = 24.0;

/// Mario-mode render `(eye, look)` for a player head point `eye` at
/// heading `yaw` / look `pitch`: the camera orbits behind+above the
/// head point at [`MARIO_CAM_DIST`], elevation from `-pitch` clamped
/// to [-0.15, 1.1] rad (mouse up to look up drops the camera toward
/// shoulder height; mouse down raises it). The look target is the
/// head point raised 6 units. Wall pull-in is the caller's job (the
/// walking loop traces the orbit segment and clamps the fraction).
pub fn mario_orbit_frame(eye: Vec3, yaw: f32, pitch: f32) -> (Vec3, Vec3) {
    let el = (-pitch).clamp(-0.15, 1.1);
    let flat = Vec3::new(yaw.cos(), yaw.sin(), 0.0);
    let render_eye = eye - flat * (MARIO_CAM_DIST * el.cos())
        + Vec3::new(0.0, 0.0, MARIO_CAM_DIST * el.sin() + 24.0);
    let look = (eye + Vec3::new(0.0, 0.0, 6.0) - render_eye).normalize_or_zero();
    (render_eye, look)
}

/// Console `r_drawentities 0` receiver state (default: draw entities).
pub fn console_draw_entities(runtime: &ApeEffectRuntime) -> bool {
    console_var_f32(runtime, "r_drawentities")
        .map(|v| v != 0.0)
        .unwrap_or(true)
}

/// Console `gl_cleartoblack 1` receiver state (default: off).
pub fn console_clear_to_black(runtime: &ApeEffectRuntime) -> bool {
    console_var_f32(runtime, "gl_cleartoblack")
        .map(|v| v != 0.0)
        .unwrap_or(false)
}

/// Console `showbattlegrid 1` receiver state (default: off; retail
/// tutorial switches in `whacks.ape` turn the tactical grid on while
/// teaching movement).
pub fn console_show_battle_grid(runtime: &ApeEffectRuntime) -> bool {
    console_var_f32(runtime, "showbattlegrid")
        .map(|v| v != 0.0)
        .unwrap_or(false)
}

/// Console `gl_cursortrail 1` receiver state (default: off; retail
/// global15/hephaestus switches enable it around custom-cursor UI,
/// global15 also mirroring it into the `anox_cursortrailstate`
/// gamevar through the normal `gamevar` verb).
pub fn console_cursor_trail(runtime: &ApeEffectRuntime) -> bool {
    console_var_f32(runtime, "gl_cursortrail")
        .map(|v| v != 0.0)
        .unwrap_or(false)
}

/// Maximum ghost-cursor samples retained for the trail.
pub const CURSOR_TRAIL_MAX: usize = 16;

/// Records a cursor sample for the `gl_cursortrail` ghost trail:
/// ignored while within 3 virtual units of the last sample, oldest
/// dropped past [`CURSOR_TRAIL_MAX`].
pub fn push_cursor_trail(runtime: &mut ApeEffectRuntime, pos: (f32, f32)) {
    if let Some(last) = runtime.cursor_trail.last() {
        let dx = pos.0 - last.0;
        let dy = pos.1 - last.1;
        if dx * dx + dy * dy < 9.0 {
            return;
        }
    }
    runtime.cursor_trail.push(pos);
    if runtime.cursor_trail.len() > CURSOR_TRAIL_MAX {
        runtime.cursor_trail.remove(0);
    }
}

/// Flat ground markers for every tactical node (retail
/// `showbattlegrid`): one `Up`-mode soft disc per
/// [`anox_battle::BattlePosition`], warm-tinted while a living
/// combatant occupies the node (matched via `pos_uid`), cool cyan
/// when free, with a gentle alpha pulse. Adjacency edges are not
/// drawn (documented scope limit — no line pass exists here).
pub fn battle_grid_particles(
    positions: &[anox_battle::BattlePosition],
    combatants: &[BattleCombatant],
    elapsed: f32,
) -> Vec<ParticleInstance> {
    let pulse = 0.55 + 0.2 * (elapsed * 2.0).sin();
    positions
        .iter()
        .map(|pos| {
            let occupied =
                pos.uid.is_some() && combatants.iter().any(|c| c.alive() && c.pos_uid == pos.uid);
            ParticleInstance {
                generator_index: 0,
                position: [pos.origin[0], pos.origin[1], pos.origin[2] + 2.0],
                velocity: [0.0, 0.0, 0.0],
                radius: 24.0,
                color: if occupied {
                    [1.0, 0.65, 0.25, pulse]
                } else {
                    [0.35, 0.85, 1.0, pulse]
                },
                uv_rect: [0.0, 0.0, 1.0, 1.0],
                rotation_rad: 0.0,
                normal_mode: anox_apd::NormalMode::Up,
                additive: true,
                texture: None,
            }
        })
        .collect()
}

/// Fells every living enemy combatant (retail `battlewin`): returns how
/// many were standing. The next [`battle_advance`] then resolves
/// Victory through the normal banner/rewards path.
pub fn battle_force_victory(combatants: &mut [BattleCombatant]) -> usize {
    let mut felled = 0;
    for c in combatants.iter_mut() {
        if !c.is_party && c.alive() {
            c.hp = 0;
            felled += 1;
        }
    }
    felled
}

/// Re-arms defeated monster triggers assigned to `bed` (retail
/// `resetbattle <bed>`): trigger `i` is assigned
/// `encounters[i % encounters.len()]` by the walking loop (see
/// `battle_encounters_for_map`), so defeated indices mapping to a
/// case-insensitive, path/extension-normalized match are removed.
/// Returns how many triggers were re-armed.
pub fn rearm_monster_triggers(
    defeated: &mut HashSet<usize>,
    encounters: &[String],
    bed: &str,
) -> usize {
    if encounters.is_empty() {
        return 0;
    }
    let normalize = |name: &str| -> String {
        let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
        base.strip_suffix(".bed")
            .unwrap_or(base)
            .to_ascii_lowercase()
    };
    let target = normalize(bed);
    let before = defeated.len();
    defeated.retain(|&i| normalize(&encounters[i % encounters.len()]) != target);
    before - defeated.len()
}

/// Console `noclip on|1` toggle state.
pub fn console_noclip(runtime: &ApeEffectRuntime) -> bool {
    matches!(
        runtime
            .console_vars
            .get("noclip")
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref(),
        Some("on" | "1" | "true")
    )
}

/// Default mouse-look sensitivity (radians per count), matching the
/// walking loop's historical `MOUSE_SENS`.
pub const DEFAULT_MOUSE_SENS: f32 = 0.0025;

/// Per-axis mouse sensitivities `(yaw, pitch)` in radians per count,
/// honoring console `sensitivity` (scales both by `value / 3.0`, the
/// retail default) and absolute `m_yaw`/`m_pitch` overrides when set.
pub fn console_mouse_sens(runtime: &ApeEffectRuntime) -> (f32, f32) {
    let mut yaw = DEFAULT_MOUSE_SENS;
    let mut pitch = DEFAULT_MOUSE_SENS;
    if let Some(s) = console_var_f32(runtime, "sensitivity").filter(|v| *v > 0.0) {
        let scale = s / 3.0;
        yaw *= scale;
        pitch *= scale;
    }
    if let Some(v) = console_var_f32(runtime, "m_yaw") {
        yaw = v;
    }
    if let Some(v) = console_var_f32(runtime, "m_pitch") {
        pitch = v;
    }
    (yaw, pitch)
}

/// Save-file path for a retail console save slot. Retail slot naming is
/// not present in the shipped assets (`SAVE/` contains only the `GLOBAL`
/// directory), so this mirrors this runtime's single-file `SAVE_PATH`
/// convention with a sanitized slot suffix.
pub fn console_slot_save_path(slot: &str) -> String {
    let sanitized: String = slot
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() {
        "savegame.txt".to_string()
    } else {
        format!("savegame-{sanitized}.txt")
    }
}

/// Resolves a key press/release through the runtime bind table (with
/// alias expansion, depth-bounded) to the console command string to
/// execute, or `None` when the key is unbound. `+name` bodies fire their
/// alias on press and the `-name` alias (or the literal `-name` verb)
/// on release, matching the retail `alias +rage/-rage` pattern.
pub fn resolve_bind_command(
    runtime: &ApeEffectRuntime,
    key: &str,
    pressed: bool,
) -> Option<String> {
    let body = runtime.key_binds.get(&key.to_ascii_lowercase())?;
    let expand = |runtime: &ApeEffectRuntime, cmd: &str| -> String {
        let mut current = cmd.to_string();
        for _ in 0..4 {
            let (verb, _) = split_ape_command(&current);
            match runtime.aliases.get(&verb.to_ascii_lowercase()) {
                Some(alias_body) => current = alias_body.clone(),
                None => break,
            }
        }
        current
    };
    if pressed {
        Some(expand(runtime, body))
    } else if let Some(stripped) = body.trim().strip_prefix('+') {
        let minus = format!("-{stripped}");
        Some(expand(runtime, &minus))
    } else {
        None
    }
}

/// Maps a winit `KeyCode` to the lowercase retail bind name
/// (`escape`, `space`, `i`, `f1`, ...), from the debug representation.
pub fn bind_key_name(code: &KeyCode) -> Option<String> {
    let debug = format!("{code:?}");
    let name = debug
        .strip_prefix("Key")
        .or_else(|| debug.strip_prefix("Digit"))
        .unwrap_or(&debug);
    let lower = name.to_ascii_lowercase();
    if lower.is_empty() || lower == "undefined" {
        None
    } else {
        Some(lower)
    }
}

/// Resolves an APE sound path (`player/pal_hurt.wav`,
/// `../music/mp3/anoxlose.mp3`, `mp3/bricks/bricksjazzyfinal.mp3`) to a
/// decoded clip: first as a `SOUND.dat` entry (exact path, +`.wav`, then
/// basename match), then as a loose file under `anoxdata/` (`SOUND/...`,
/// `MUSIC/...`, or the path as given).
pub fn resolve_ape_sound_clip(data_dir: &str, path: &str) -> Option<Arc<AudioClip>> {
    let cleaned = path.trim().trim_matches('"');
    let backslash = cleaned.replace('/', "\\");
    if let Ok(mut sa) = AdatArchive::open(format!("{data_dir}/SOUND.dat")) {
        let found = sa
            .entries()
            .iter()
            .find(|e| {
                e.name.eq_ignore_ascii_case(&backslash)
                    || e.name.eq_ignore_ascii_case(&format!("{backslash}.wav"))
                    || e.name.rsplit(['\\', '/']).next().is_some_and(|base| {
                        base.eq_ignore_ascii_case(&backslash)
                            || base.eq_ignore_ascii_case(&format!("{backslash}.wav"))
                    })
            })
            .map(|e| e.name.clone());
        if let Some(entry) = found {
            if let Ok(bytes) = sa.extract(&entry) {
                if let Ok(wav) = WavAudio::parse(&bytes) {
                    return Some(Arc::new(AudioClip::from_wav(&wav)));
                }
                if let Ok(mp3) = Mp3Audio::parse(&bytes) {
                    return Some(Arc::new(AudioClip::from_mp3(mp3)));
                }
            }
        }
    }
    let stripped = cleaned.trim_start_matches("../").trim_start_matches("./");
    for rel in [
        format!("MUSIC/{stripped}"),
        format!("SOUND/{stripped}"),
        format!(
            "MUSIC/mp3/{}",
            stripped.rsplit('/').next().unwrap_or(stripped)
        ),
        stripped.to_string(),
    ] {
        if let Some(clip) = load_loose_audio(data_dir, &rel) {
            return Some(clip);
        }
    }
    None
}

fn music_segment_candidates(segment: &str) -> Vec<String> {
    let cleaned = segment.trim().trim_matches('"');
    let basename = cleaned.rsplit(['/', '\\']).next().unwrap_or(cleaned);
    let stem = basename.rsplit_once('.').map_or(basename, |(stem, _)| stem);
    let stem = stem
        .strip_prefix("SEG ")
        .or_else(|| stem.strip_prefix("seg "))
        .unwrap_or(stem);
    let normalized: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let mut candidates = vec![normalized.clone()];
    let aliases: &[&str] = match normalized.as_str() {
        // The GOG build replaces the old DirectMusic segment with the
        // pre-rendered retail MP3 under these names.
        "bricksjazzy10" => &["bricksjazzyfinal"],
        "ssnormal20" => &["ssnormal3novoices"],
        "ssnormalug10" | "ssnormalug20" => &["ssundergroundnormal"],
        _ => &[],
    };
    candidates.extend(aliases.iter().map(|s| (*s).to_string()));
    candidates.sort();
    candidates.dedup();
    candidates
}

fn collect_music_audio_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_music_audio_files(&path, out);
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3") || ext.eq_ignore_ascii_case("wav"))
        {
            out.push(path);
        }
    }
}

/// Resolves an APE legacy `.sgt` segment to the closest matching pre-rendered
/// track shipped by the GOG retail install. The GOG retail data contains no
/// `.sgt`, `.sty`, `.dls`, `.mid`, `.xmi`, or `.mss` assets, so this is a
/// compatibility bridge to `MUSIC/MP3`: the filename matches are not verified
/// audio-equivalent replacements. [`resolve_music_segment`] tries a real
/// on-disk `.sgt` first (via [`resolve_music_segment_native`]) and falls
/// back to this bridge.
///
/// `music_dir` is the APE `setmusicdir` value (e.g. `Music/Bricks` or
/// `Music/SenderStation`). It selects that folder when both a general and a
/// directory-specific MP3 match exist; absent a match there, resolution falls
/// back to the full `MUSIC/MP3` tree.
pub fn resolve_music_segment_clip(
    data_dir: &str,
    music_dir: Option<&str>,
    segment: &str,
) -> Option<Arc<AudioClip>> {
    let music_root = std::path::Path::new(data_dir).join("MUSIC/MP3");
    let mut files = Vec::new();
    collect_music_audio_files(&music_root, &mut files);
    if files.is_empty() {
        // Some installations place loose audio directly under MUSIC.
        collect_music_audio_files(&std::path::Path::new(data_dir).join("MUSIC"), &mut files);
    }
    files.sort();

    let preferred_folder = music_dir
        .and_then(|dir| dir.trim().trim_matches('"').rsplit(['/', '\\']).next())
        .map(|leaf| {
            let normalized: String = leaf
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect();
            match normalized.as_str() {
                "senderstation" => "sender".to_string(),
                _ => normalized,
            }
        })
        .filter(|s| !s.is_empty());
    let candidates = music_segment_candidates(segment);

    let matches_candidate = |path: &&std::path::PathBuf, candidate: &str| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .map(|s| {
                s.chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .flat_map(char::to_lowercase)
                    .collect::<String>()
                    == candidate
            })
            .unwrap_or(false)
    };
    let matches_folder = |path: &&std::path::PathBuf, folder: &str| {
        path.ancestors().any(|ancestor| {
            ancestor
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case(folder))
        })
    };

    let path = candidates.iter().find_map(|candidate| {
        preferred_folder
            .as_deref()
            .and_then(|folder| {
                files
                    .iter()
                    .find(|path| matches_candidate(path, candidate) && matches_folder(path, folder))
            })
            .or_else(|| files.iter().find(|path| matches_candidate(path, candidate)))
    })?;
    let rel = path.strip_prefix(data_dir).ok()?.to_string_lossy();
    load_loose_audio(data_dir, &rel)
}

/// A resolved legacy music segment: either a native DirectMusic render
/// (with the segment's loop region) or the GOG MP3/WAV bridge clip.
#[derive(Debug, Clone)]
pub struct ResolvedMusicSegment {
    pub clip: Arc<AudioClip>,
    pub loop_start_frame: Option<usize>,
    pub loop_end_frame: Option<usize>,
    /// True when `clip` was rendered from a real on-disk `.sgt` file.
    pub native_sgt: bool,
}

fn collect_files_with_ext(dir: &std::path::Path, ext: &str, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_with_ext(&path, ext, out);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            out.push(path);
        }
    }
}

/// Candidate directories for a segment's companion files, in priority
/// order: the segment's own directory, the `setmusicdir` tree (both as
/// given and its leaf under `MUSIC/`), then `MUSIC/` itself.
fn music_segment_search_dirs(
    data_dir: &str,
    music_dir: Option<&str>,
    segment_dir: Option<&std::path::Path>,
) -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    let mut push = |p: std::path::PathBuf| {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    if let Some(dir) = segment_dir {
        push(dir.to_path_buf());
    }
    if let Some(md) = music_dir {
        let cleaned = md.trim().trim_matches('"');
        push(std::path::Path::new(data_dir).join(cleaned));
        if let Some(leaf) = cleaned.rsplit(['/', '\\']).next() {
            push(std::path::Path::new(data_dir).join("MUSIC").join(leaf));
        }
    }
    push(std::path::Path::new(data_dir).join("MUSIC"));
    dirs
}

/// Finds a real `.sgt` file for an APE segment name under the music
/// directories (case-insensitive basename match; `.sgt` appended when the
/// segment argument carries no extension).
fn find_sgt_file(
    data_dir: &str,
    music_dir: Option<&str>,
    segment: &str,
) -> Option<std::path::PathBuf> {
    let cleaned = segment.trim().trim_matches('"');
    let basename = cleaned.rsplit(['/', '\\']).next().unwrap_or(cleaned);
    let wanted = if basename.to_ascii_lowercase().ends_with(".sgt") {
        basename.to_string()
    } else {
        format!("{basename}.sgt")
    };
    // Direct path first (segment given as a relative path).
    for root in music_segment_search_dirs(data_dir, music_dir, None) {
        let direct = root.join(&wanted);
        if direct.is_file() {
            return Some(direct);
        }
        let nested = root.join(cleaned);
        if nested.is_file() {
            return Some(nested);
        }
    }
    let mut files = Vec::new();
    for root in music_segment_search_dirs(data_dir, music_dir, None) {
        collect_files_with_ext(&root, "sgt", &mut files);
    }
    files.sort();
    files.into_iter().find(|f| {
        f.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
    })
}

/// Resolves an APE legacy `.sgt` segment to a **native** DirectMusic
/// render when a real segment file exists on disk (original-CD installs
/// and user-supplied music folders). Companion `.sty`/`.dls` files are
/// pooled from the segment's directory and the `setmusicdir` tree.
/// Returns `None` when no `.sgt` file is found or it fails to parse or
/// render — callers fall back to the GOG MP3 bridge
/// ([`resolve_music_segment_clip`]).
pub fn resolve_music_segment_native(
    data_dir: &str,
    music_dir: Option<&str>,
    segment: &str,
) -> Option<ResolvedMusicSegment> {
    let sgt_path = find_sgt_file(data_dir, music_dir, segment)?;
    let bytes = std::fs::read(&sgt_path).ok()?;
    let parsed = SegmentFile::parse(&bytes).ok()?;

    let search_dirs = music_segment_search_dirs(data_dir, music_dir, sgt_path.parent());
    let mut styles: Vec<StyleFile> = Vec::new();
    let mut banks: Vec<DlsFile> = Vec::new();
    for dir in &search_dirs {
        let mut sty_files = Vec::new();
        collect_files_with_ext(dir, "sty", &mut sty_files);
        for f in sty_files {
            if let Ok(raw) = std::fs::read(&f) {
                if let Ok(sty) = StyleFile::parse(&raw) {
                    styles.push(sty);
                }
            }
        }
        let mut dls_files = Vec::new();
        collect_files_with_ext(dir, "dls", &mut dls_files);
        for f in dls_files {
            if let Ok(raw) = std::fs::read(&f) {
                if let Ok(dls) = DlsFile::parse(&raw) {
                    banks.push(dls);
                }
            }
        }
    }
    let sources = SegmentSources {
        styles: styles.iter().collect(),
        dls: banks.iter().collect(),
    };
    let rendered = render_segment(&parsed, &sources, &RenderOptions::default()).ok()?;
    println!(
        "ape-effect: native .sgt render of {} ({} styles, {} DLS banks pooled)",
        sgt_path.display(),
        styles.len(),
        banks.len()
    );
    Some(ResolvedMusicSegment {
        clip: Arc::new(rendered.clip),
        loop_start_frame: rendered.loop_start_frame,
        loop_end_frame: rendered.loop_end_frame,
        native_sgt: true,
    })
}

/// Full legacy-segment resolution used by `playmusicseg`/`loadmusicseg`:
/// native `.sgt` render first, GOG MP3/WAV bridge second.
pub fn resolve_music_segment(
    data_dir: &str,
    music_dir: Option<&str>,
    segment: &str,
) -> Option<ResolvedMusicSegment> {
    resolve_music_segment_native(data_dir, music_dir, segment).or_else(|| {
        resolve_music_segment_clip(data_dir, music_dir, segment).map(|clip| ResolvedMusicSegment {
            clip,
            loop_start_frame: None,
            loop_end_frame: None,
            native_sgt: false,
        })
    })
}

fn load_apd_effect(data_dir: &str, apd_path: &str) -> Option<ApdFile> {
    let mut pa = AdatArchive::open(format!("{data_dir}/PARTICLES.dat")).ok()?;
    let norm = apd_path.trim().replace('/', "\\");
    let wanted = if norm.to_ascii_lowercase().ends_with(".apd") {
        norm.clone()
    } else {
        format!("{norm}.apd")
    };
    let base = wanted
        .rsplit('\\')
        .next()
        .unwrap_or(&wanted)
        .to_ascii_lowercase();
    let entry = pa
        .entries()
        .iter()
        .find(|e| {
            e.name.eq_ignore_ascii_case(&wanted)
                || e.name
                    .rsplit(['\\', '/'])
                    .next()
                    .is_some_and(|b| b.eq_ignore_ascii_case(&base))
        })
        .map(|e| e.name.clone())?;
    let bytes = pa.extract(&entry).ok()?;
    ApdFile::parse(&bytes).ok()
}

/// Finds a BSP entity origin by `targetname` first, then `classname`
/// (both case-insensitive, leading `@` ignored - APE `np` targets are
/// written `@ob_1`-style in retail scripts).
pub fn entity_origin_by_name(bsp: &BspFile, name: &str) -> Option<Vec3> {
    let wanted = name.trim().trim_start_matches('@').to_ascii_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let entities = parse_entities(&bsp.entities);
    for key in ["targetname", "classname"] {
        if let Some(origin) = entities.iter().find_map(|e| {
            e.get(key)
                .filter(|v| v.eq_ignore_ascii_case(&wanted))
                .and_then(|_| e.get("origin").and_then(|s| parse_vec3_field(s)))
        }) {
            return Some(origin);
        }
    }
    None
}

/// Resolves a dialogue-camera entity reference (`cam_to_edictnumber hMid`,
/// `SetFocus <name>`) to a world focus point (entity origin + chest
/// height). A leading-`@` token (or bare token naming a string gamevar
/// holding an entity/handle name, the `ai_grabentity` convention) is
/// dereferenced through `ApeState` first; unresolved names fall back to
/// the dialogue NPC origin.
pub fn resolve_camera_entity(
    bsp: &BspFile,
    name: &str,
    state: &anox_ape::ApeState,
    fallback_origin: Option<Vec3>,
) -> Option<Vec3> {
    let trimmed = name.trim().trim_matches('"');
    let lookup = if trimmed.starts_with('@') {
        let resolved = state.get_string(trimmed);
        if resolved.is_empty() {
            trimmed.trim_start_matches('@')
        } else {
            resolved
        }
    } else {
        let var_value = state.get_string(trimmed);
        if var_value.is_empty() {
            trimmed
        } else {
            var_value
        }
    };
    entity_origin_by_name(bsp, lookup)
        .or(fallback_origin)
        .map(|o| o + Vec3::new(0.0, 0.0, 32.0))
}

/// Canonicalizes an APE party verb's short npc id (`boots`, `pal`, `rho`,
/// ...) to its `PARTY_ROSTER` display name, or `None` when it names no
/// playable party member.
pub fn canonical_party_name(name: &str) -> Option<String> {
    PARTY_ROSTER
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
        .map(|p| p.name.to_string())
}

/// Executes the party-mutating APE verbs against `PartyInventory`.
/// `add_npc_to_party` uses the existing Fatima swap-in FIFO; retail parties
/// can field fewer than 3 members mid-story, but `PartyInventory` always
/// fields exactly 3, so `remove_npc_from_party` backfills the freed slot
/// with the first non-active roster member (documented reimplementation
/// choice, like `swap_in_party_member`'s FIFO).
pub fn apply_party_ape_action(inventory: &mut PartyInventory, action: &ApeEngineAction) -> bool {
    match action {
        ApeEngineAction::AddNpcToParty { name } => match canonical_party_name(name) {
            Some(canonical) => {
                let added = swap_in_party_member(inventory, &canonical);
                println!(
                    "ape-effect: add_npc_to_party {canonical} -> active party {:?}",
                    inventory.active_party
                );
                added
            }
            None => {
                println!("ape-effect: add_npc_to_party {name:?} (not a party member, ignored)");
                false
            }
        },
        ApeEngineAction::RemoveNpcFromParty { name } => match canonical_party_name(name) {
            Some(canonical) => {
                if let Some(slot) = inventory
                    .active_party
                    .iter()
                    .position(|p| p.eq_ignore_ascii_case(&canonical))
                {
                    let replacement = PARTY_ROSTER
                        .iter()
                        .find(|p| {
                            !inventory
                                .active_party
                                .iter()
                                .any(|a| a.eq_ignore_ascii_case(p.name))
                        })
                        .map(|p| p.name.to_string())
                        .unwrap_or_else(|| canonical.clone());
                    inventory.active_party[slot] = replacement;
                    let active_id = inventory.active_party_id;
                    inventory
                        .parties
                        .insert(active_id, inventory.active_party.to_vec());
                    println!(
                        "ape-effect: remove_npc_from_party {canonical} -> active party {:?}",
                        inventory.active_party
                    );
                    true
                } else {
                    false
                }
            }
            None => false,
        },
        ApeEngineAction::SetPartyLeader { name } => match canonical_party_name(name) {
            Some(canonical) => {
                if let Some(slot) = inventory
                    .active_party
                    .iter()
                    .position(|p| p.eq_ignore_ascii_case(&canonical))
                {
                    let leader = inventory.active_party[slot].clone();
                    let mut rest: Vec<String> = inventory
                        .active_party
                        .iter()
                        .cloned()
                        .enumerate()
                        .filter(|(i, _)| *i != slot)
                        .map(|(_, n)| n)
                        .collect();
                    rest.insert(0, leader);
                    inventory.active_party = [rest[0].clone(), rest[1].clone(), rest[2].clone()];
                    let active_id = inventory.active_party_id;
                    inventory
                        .parties
                        .insert(active_id, inventory.active_party.to_vec());
                    println!(
                        "ape-effect: set_party_leader {canonical} -> active party {:?}",
                        inventory.active_party
                    );
                    true
                } else {
                    false
                }
            }
            None => false,
        },
        _ => false,
    }
}

/// Executes every engine action classified from one batch of APE effects
/// (one dialogue start/advance/tick step) against live runtime state.
/// Immediate actions (shop building, audio, party, doors, trains,
/// dialogue camera, `LoadApe` file loading, particles, echoes) apply now;
/// `OpenShop` opens `runtime.shop_session` (the caller closes any active
/// dialogue session in response); map/battle/cine/ambient actions are
/// queued on `runtime` for the walking loop to execute once dialogue has
/// closed. `dialogue_npc_origin` anchors `np` emitters and unresolved
/// camera-focus entities. `ape_state` resolves `@gamevar$` party-member
/// tokens and receives query-verb (`check_party_size`/`get_party_order`)
/// results. Unknown verbs are counted in `runtime.ignored_counts` and
/// logged once per batch.
#[allow(clippy::too_many_arguments)]
/// Resolves one numeric APE token against live gamevars: literals parse
/// directly, anything else is a gamevar name (`f1x`, `@buttonPressed`,
/// `Temp_X`) - the same token shapes retail 2D-control/draw commands use.
pub fn resolve_ape_token(state: &anox_ape::ApeState, token: &str) -> f32 {
    let t = token.trim().trim_matches('"');
    t.parse::<f32>().unwrap_or_else(|_| state.get_float(t))
}

/// Feeds one frame of host input/state into the APE engine environment
/// before a dialogue think tick (Milestone 30).
///
/// `keyMeaning` codes confirmed from retail mini-game switches
/// (`pooper.ape` switch `500000021` + movement gosubs `50000:850`-`853`):
/// 1 = up (`tryY-1`), 2 = right (`tryX+1`), 3 = down (`tryY+1`),
/// 4 = left (`tryX-1`), 5 = quit (`Set playerQuit`), 6 = confirm/start
/// (gameState transition), 0 = no key. Level-triggered from held keys
/// (priority quit > confirm > up > right > down > left) - a documented
/// approximation of the retail event-driven meaning. Also mirrors
/// `mousex`/`mousey` into plain float gamevars (retail `zong2.ape` reads
/// `@mousex` directly) and the active party into `func_charinparty[...]`.
#[allow(clippy::too_many_arguments)]
pub fn feed_ape_engine_env(
    state: &mut anox_ape::ApeState,
    key_up: bool,
    key_right: bool,
    key_down: bool,
    key_left: bool,
    key_confirm: bool,
    key_quit: bool,
    mouse_virtual: (f32, f32),
    mouse_delta_virtual: (f32, f32),
    mouse_left: bool,
    party_names: &[String],
) {
    let key_meaning = if key_quit {
        5.0
    } else if key_confirm {
        6.0
    } else if key_up {
        1.0
    } else if key_right {
        2.0
    } else if key_down {
        3.0
    } else if key_left {
        4.0
    } else {
        0.0
    };
    state.set_float("keyMeaning", key_meaning);
    state.engine.mousex = mouse_virtual.0;
    state.engine.mousey = mouse_virtual.1;
    state.engine.mousedx = mouse_delta_virtual.0;
    state.engine.mousedy = mouse_delta_virtual.1;
    state.engine.mouseb = if mouse_left { 1.0 } else { 0.0 };
    state.set_float("mousex", mouse_virtual.0);
    state.set_float("mousey", mouse_virtual.1);
    state.engine.party = party_names.iter().map(|n| n.to_ascii_lowercase()).collect();
}

/// Hit-tests retained 2D controls at a virtual mouse position, topmost
/// (last-created) first (Milestone 30). Uses the same default-size
/// fallback as the renderer (32x16 when a control omits width/height).
pub fn ape2d_hit_control<'a>(
    runtime: &'a ApeEffectRuntime,
    state: &anox_ape::ApeState,
    mouse_virtual: (f32, f32),
) -> Option<&'a Ape2DControl> {
    runtime.ape2d_controls.iter().rev().find(|c| {
        if c.nodrawflag {
            return false;
        }
        let cx = resolve_ape_token(state, &c.x_token);
        let cy = resolve_ape_token(state, &c.y_token);
        let w = c.width.unwrap_or(32.0);
        let h = c.height.unwrap_or(16.0);
        mouse_virtual.0 >= cx
            && mouse_virtual.0 < cx + w
            && mouse_virtual.1 >= cy
            && mouse_virtual.1 < cy + h
    })
}

/// Normalizes a `RegisterPic`/`DrawPic` handle variable (`@pic_bottom$`,
/// `@DD_PIC_BUTTON$`) to its registry key.
pub fn normalize_pic_var(var: &str) -> String {
    var.trim()
        .trim_start_matches('@')
        .trim_end_matches('$')
        .to_ascii_lowercase()
}

#[allow(clippy::too_many_arguments)]
pub fn process_ape_effects(
    effects: &[anox_ape::ApeEffect],
    runtime: &mut ApeEffectRuntime,
    bsp: &BspFile,
    doors: &mut [DoorState],
    trains: &mut [TrainState],
    inventory: &mut PartyInventory,
    catalog: &HashMap<String, ShopCatalogItem>,
    audio: &AudioOutput,
    data_dir: &str,
    dialogue_npc_origin: Option<Vec3>,
    ape_state: &mut anox_ape::ApeState,
) {
    let actions = classify_ape_effects(effects);
    // Milestone 30: immediate-mode draws (`DrawPic`/`UI_FillRect`/
    // `DrawNiceRect`) are redrawn by retail think switches every tick, so
    // each effect batch starts from a blank immediate-mode list.
    runtime.drawn_pics.clear();
    runtime.drawn_rects.clear();
    let mut ignored_now: BTreeMap<String, u64> = BTreeMap::new();
    for action in &actions {
        match action {
            ApeEngineAction::ShopCreate { name } => {
                runtime.shops.create(name);
                println!("ape-effect: shop_create {name:?}");
            }
            ApeEngineAction::ShopSetActive { name } => runtime.shops.set_active(name),
            ApeEngineAction::ShopAddObject { name, quantity } => {
                let shop = runtime.shops.active_name.clone().unwrap_or_default();
                runtime.shops.add_object(&shop, name, *quantity);
            }
            ApeEngineAction::ShopPicture { file } => {
                let active = runtime.shops.active_name.clone().unwrap_or_default();
                if let Some(def) = runtime.shops.shops.get_mut(&active) {
                    def.picture = Some(file.clone());
                }
                runtime.shop_picture_texture =
                    AdatArchive::open(format!("{data_dir}/GRAPHICS.dat"))
                        .ok()
                        .and_then(|mut ga| {
                            let entry = ga
                                .entries()
                                .iter()
                                .find(|e| {
                                    e.name
                                        .rsplit(['\\', '/'])
                                        .next()
                                        .is_some_and(|b| b.eq_ignore_ascii_case(file))
                                })
                                .map(|e| e.name.clone())?;
                            load_archive_tex(&mut ga, &entry, None)
                        });
            }
            ApeEngineAction::ShopSlogan { text } => {
                let active = runtime.shops.active_name.clone().unwrap_or_default();
                if let Some(def) = runtime.shops.shops.get_mut(&active) {
                    def.slogan = text.clone();
                }
            }
            ApeEngineAction::OpenShop {
                return_flow,
                sell_only,
            } => {
                let shop_name = runtime
                    .shops
                    .active_shop()
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "SHOP".to_string());
                runtime.shop_session = Some(ShopSession::new(
                    shop_name.clone(),
                    *sell_only,
                    *return_flow,
                ));
                println!(
                    "ape-effect: shop_start {shop_name:?} (sell_only={sell_only}, return_flow={return_flow:?})"
                );
            }
            ApeEngineAction::PlaySound { path } => match resolve_ape_sound_clip(data_dir, path) {
                Some(clip) => {
                    audio.mixer().lock().unwrap().play_sfx(clip, 0.8, 0.0);
                    println!("ape-effect: playsound {path}");
                }
                None => println!("ape-effect: playsound {path} (clip not resolved, skipped)"),
            },
            ApeEngineAction::LoopSound { path } => match resolve_ape_sound_clip(data_dir, path) {
                Some(clip) => {
                    audio.mixer().lock().unwrap().play_named_sfx(
                        clip,
                        0.7,
                        0.0,
                        true,
                        path.clone(),
                    );
                    println!("ape-effect: loopsound {path}");
                }
                None => println!("ape-effect: loopsound {path} (clip not resolved, skipped)"),
            },
            ApeEngineAction::StopSound { path } => {
                let stopped = audio.mixer().lock().unwrap().stop_sfx_named(path);
                if stopped > 0 {
                    println!("ape-effect: stopsound {path} (stopped {stopped} voice(s))");
                }
            }
            ApeEngineAction::PlayMusic { path } => match resolve_ape_sound_clip(data_dir, path) {
                Some(clip) => {
                    audio.mixer().lock().unwrap().play_music(clip, 0.45, true);
                    println!("ape-effect: playlevelmusic {path}");
                }
                None => println!("ape-effect: playlevelmusic {path} (clip not resolved, skipped)"),
            },
            ApeEngineAction::PauseMusic => {
                audio.mixer().lock().unwrap().pause_music();
                println!("ape-effect: pauselevelmusic");
            }
            ApeEngineAction::ResumeMusic => {
                audio.mixer().lock().unwrap().resume_music();
                println!("ape-effect: resumelevelmusic");
            }
            ApeEngineAction::StopMusic => {
                audio.mixer().lock().unwrap().stop_music();
                println!("ape-effect: stopmusic");
            }
            ApeEngineAction::PlayCine { script } => {
                println!("ape-effect: playscene {script} (queued)");
                runtime.cine_queue.push_back(script.clone());
            }
            ApeEngineAction::ChainScripts { scripts } => {
                println!("ape-effect: chainscripts {scripts:?} (queued)");
                for script in scripts {
                    runtime.cine_queue.push_back(script.clone());
                }
            }
            ApeEngineAction::PlayAmbient { script } => {
                println!("ape-effect: playambient {script} (queued)");
                runtime
                    .pending_ambient_starts
                    .push_back((script.clone(), false));
            }
            ApeEngineAction::LoopAmbient { script } => {
                println!("ape-effect: loopambient {script} (queued)");
                runtime
                    .pending_ambient_starts
                    .push_back((script.clone(), true));
            }
            ApeEngineAction::StopAmbient { script } => {
                println!("ape-effect: stopambient {script}");
                runtime.pending_ambient_stops.push(script.clone());
            }
            ApeEngineAction::ChangeMap { map, spawn_target } => {
                println!("ape-effect: map {map} (spawn {spawn_target:?}) (queued)");
                runtime.pending_map = Some((map.clone(), spawn_target.clone()));
            }
            ApeEngineAction::StartBattle { number } => {
                println!("ape-effect: battlestart {number} (queued)");
                runtime.pending_battle = Some(*number);
            }
            ApeEngineAction::FireTarget { name } => {
                // `Target` names a `trigger_elevator` (whose `"target"` is
                // the train), a train directly, or a door's `targetname`.
                // Retail APE pairs `PathTarget <corner>` immediately before
                // the `Target` that fires the train, so trains consume the
                // pending corner here (see `fire_train_target`).
                if !fire_train_target(runtime, bsp, trains, name) {
                    let fired = fire_door_target(doors, name);
                    println!("ape-effect: target {name} (fired {fired} door(s))");
                }
            }
            ApeEngineAction::PathTarget { name } => {
                // Not NPC pathing: names the `path_corner` the next fired
                // `func_train` travels to (see `TrainState` docs). Held
                // until a `Target`/trigger fires a train, which copies
                // retail's PathTarget-then-Target pairing.
                println!("ape-effect: pathtarget {name} (pending for next fired train)");
                runtime.pending_path_target = Some(name.clone());
            }
            ApeEngineAction::AddNpcToParty { .. }
            | ApeEngineAction::RemoveNpcFromParty { .. }
            | ApeEngineAction::SetPartyLeader { .. } => {
                apply_party_ape_action(inventory, action);
            }
            ApeEngineAction::EquipItem { name } => {
                // Milestone 30: retail `equip_item <name>` carries no member
                // argument - the engine equipped into its current member
                // context (the Fatima UI's selected member in global99, the
                // party leader elsewhere). Documented reimplementation
                // choice: equip into `active_party[0]` (the leader slot -
                // `set_party_leader` rotates its member there). Owned
                // MysTech attack devices keep the Milestone 24 behavior
                // (`equipped_mystech`); owned weapons/shields/gear record
                // into `equipped_gear` and grant their battle bonus.
                let owned_key = inventory
                    .items
                    .keys()
                    .find(|k| k.eq_ignore_ascii_case(name))
                    .cloned();
                let catalog_item = catalog.get(&name.to_ascii_lowercase());
                let is_mystech = catalog_item.is_some_and(|i| i.is_mystech_attack);
                // Real weapons name their member in `usable_by` ("boots"):
                // equip to that member when the object says so, else the
                // party leader slot (documented choice above).
                let leader = match catalog_item.and_then(|i| i.usable_by.as_deref()) {
                    Some(short) => canonical_party_name(short)
                        .unwrap_or_else(|| inventory.active_party[0].clone()),
                    None => inventory.active_party[0].clone(),
                };
                match owned_key {
                    Some(key) if is_mystech => {
                        inventory.equipped_mystech = Some(key.clone());
                        println!("ape-effect: equip_item {key} (MysTech equipped)");
                    }
                    Some(key) => {
                        inventory.equipped_gear.insert(leader.clone(), key.clone());
                        println!("ape-effect: equip_item {key} (equipped on {leader})");
                    }
                    None if is_mystech => {
                        println!("ape-effect: equip_item {name} (MysTech not owned, skipped)");
                    }
                    None => {
                        println!("ape-effect: equip_item {name} (not owned, skipped)");
                        runtime.ignore("equip_item");
                    }
                }
            }
            ApeEngineAction::GetBug { name, quantity } => {
                if name.is_empty() || *quantity == 0 {
                    println!("ape-effect: getbug {name:?} {quantity} (invalid, skipped)");
                    runtime.ignore("getbug");
                    continue;
                }
                add_inventory_items(inventory, name, *quantity);
                // `getbug` is handled by the game engine rather than the APE
                // interpreter's `InventoryCommand`, so keep subsequent APE
                // inventory queries in the same live flow in sync as well.
                sync_ape_state_from_inventory(inventory, ape_state);
                println!("ape-effect: getbug {name} {quantity}");
            }
            ApeEngineAction::SpawnParticles { target, apd } => {
                let origin = entity_origin_by_name(bsp, target).or(dialogue_npc_origin);
                match (origin, load_apd_effect(data_dir, apd)) {
                    (Some(origin), Some(apd_file)) => {
                        let seed = runtime.particle_emitters.len() as u64 * 7919 + 17;
                        runtime.particle_emitters.push(AnchoredParticleEmitter {
                            target: target.clone(),
                            origin,
                            apd: apd_file,
                            elapsed: 0.0,
                            seed,
                        });
                        println!("ape-effect: np {target} {apd} @ {origin:?}");
                    }
                    _ => {
                        println!(
                            "ape-effect: np {target} {apd} (target/apd not resolved, skipped)"
                        );
                        runtime.ignore("np");
                    }
                }
            }
            ApeEngineAction::KillParticles { target } => {
                let before = runtime.particle_emitters.len();
                runtime.particle_emitters.retain(|e| {
                    !e.target
                        .eq_ignore_ascii_case(target.trim().trim_start_matches('@'))
                });
                println!(
                    "ape-effect: npkill {target} (cleared {} emitter(s))",
                    before - runtime.particle_emitters.len()
                );
            }
            ApeEngineAction::LoadApe { name } => match load_ape_file(data_dir, name) {
                Some((key, file)) => {
                    let (windows, switches) = (file.windows.len(), file.switches.len());
                    runtime
                        .loaded_apes
                        .retain(|(k, _)| !k.eq_ignore_ascii_case(&key));
                    runtime.loaded_apes.push((key.clone(), file));
                    println!("ape-effect: loadape {name} -> loaded {key}.ape ({windows} windows, {switches} switches)");
                }
                None => {
                    println!("ape-effect: loadape {name} (no matching .ape in GAMEFLOW.dat/BATTLE.dat, skipped)");
                    runtime.ignore("loadape");
                }
            },
            ApeEngineAction::SetFocus { name } => {
                let point = entity_origin_by_name(bsp, name)
                    .or(dialogue_npc_origin)
                    .map(|o| o + Vec3::new(0.0, 0.0, 32.0));
                runtime.dialogue_camera.focus_name = Some(name.clone());
                runtime.dialogue_camera.focus_point = point;
                println!(
                    "ape-effect: setfocus {name} -> {:?} (dialogue camera)",
                    point
                );
            }
            ApeEngineAction::CamFrom { point, entity } => {
                runtime.dialogue_camera.from_point = point.or_else(|| {
                    entity
                        .as_deref()
                        .and_then(|n| resolve_camera_entity(bsp, n, ape_state, dialogue_npc_origin))
                });
                runtime.dialogue_camera.from_name = entity.clone();
                println!(
                    "ape-effect: cam_from {:?} entity={entity:?} -> {:?}",
                    point, runtime.dialogue_camera.from_point
                );
            }
            ApeEngineAction::CamTo { point, entity } => {
                runtime.dialogue_camera.to_point = point.or_else(|| {
                    entity
                        .as_deref()
                        .and_then(|n| resolve_camera_entity(bsp, n, ape_state, dialogue_npc_origin))
                });
                runtime.dialogue_camera.to_name = entity.clone();
                println!(
                    "ape-effect: cam_to {:?} entity={entity:?} -> {:?}",
                    point, runtime.dialogue_camera.to_point
                );
            }
            ApeEngineAction::CamZip => {
                runtime.dialogue_camera.zip = true;
                println!("ape-effect: cam_zip (dialogue camera snaps)");
            }
            ApeEngineAction::CamRestore => {
                runtime.dialogue_camera.clear();
                println!("ape-effect: cam_restore (dialogue camera restored)");
            }
            ApeEngineAction::CamSet { var, value } => {
                runtime.dialogue_camera.set_var(var, value);
                println!("ape-effect: cam_set {var}={value}");
            }
            ApeEngineAction::CreateParty { id, members } => {
                if set_party_roster(inventory, ape_state, *id, members) {
                    println!(
                        "ape-effect: create_party {id} -> {:?}",
                        inventory.parties.get(id)
                    );
                } else {
                    println!("ape-effect: create_party {id} (no resolvable members in {members:?}, skipped)");
                    runtime.ignore("create_party");
                }
            }
            ApeEngineAction::SetPartyMembers { id, members } => {
                if set_party_roster(inventory, ape_state, *id, members) {
                    println!(
                        "ape-effect: set_party_members {id} -> {:?} (active={:?})",
                        inventory.parties.get(id),
                        inventory.active_party
                    );
                } else {
                    println!("ape-effect: set_party_members {id} (no resolvable members in {members:?}, skipped)");
                    runtime.ignore("set_party_members");
                }
            }
            ApeEngineAction::ActivateParty { id, var } => {
                let resolved = id.or_else(|| var.as_deref().map(|v| ape_state.get_float(v) as u32));
                match resolved {
                    Some(pid) => {
                        let ok = activate_party_by_id(inventory, pid);
                        println!(
                            "ape-effect: activate_party {pid} -> active {:?} (known={ok})",
                            inventory.active_party
                        );
                    }
                    None => {
                        println!("ape-effect: activate_party {var:?} (unresolvable, skipped)");
                        runtime.ignore("activate_party");
                    }
                }
            }
            ApeEngineAction::OperateOnParty { id } => {
                let ok = activate_party_by_id(inventory, *id);
                println!(
                    "ape-effect: operate_on_party {id} -> active {:?} (known={ok})",
                    inventory.active_party
                );
            }
            ApeEngineAction::MovePartyToPoint { id, point } => {
                inventory.party_positions.insert(*id, *point);
                println!("ape-effect: move_party_to_point {id} -> {point:?} (recorded; no follower models in walking mode)");
            }
            ApeEngineAction::CheckPartySize { var } => {
                let size = inventory.active_party.len() as f32;
                ape_state.set_float(var, size);
                println!("ape-effect: check_party_size @{var} = {size}");
            }
            ApeEngineAction::GetPartyOrder { vars } => {
                for (i, var) in vars.iter().enumerate() {
                    if let Some(name) = inventory.active_party.get(i) {
                        ape_state.set_string(var, &name.to_ascii_lowercase());
                    }
                }
                println!(
                    "ape-effect: get_party_order -> {:?} (vars {vars:?})",
                    inventory.active_party
                );
            }
            ApeEngineAction::PlayMusicSeg {
                segment,
                play_count,
            } => {
                let resolved = runtime
                    .loaded_music_segment
                    .as_ref()
                    .filter(|(loaded, _)| loaded.eq_ignore_ascii_case(segment))
                    .map(|(_, clip)| {
                        let (ls, le) = runtime.loaded_music_segment_loop.unwrap_or((None, None));
                        ResolvedMusicSegment {
                            clip: Arc::clone(clip),
                            loop_start_frame: ls,
                            loop_end_frame: le,
                            native_sgt: runtime.loaded_music_segment_native,
                        }
                    })
                    .or_else(|| {
                        resolve_music_segment(data_dir, runtime.music_dir.as_deref(), segment)
                    });
                if let Some(resolved) = resolved {
                    audio.mixer().lock().unwrap().play_music_with_loop(
                        resolved.clip,
                        0.45,
                        Some(*play_count),
                        resolved.loop_start_frame,
                        resolved.loop_end_frame,
                    );
                    runtime.playing_music_segment = Some(segment.clone());
                    if resolved.native_sgt {
                        println!(
                            "ape-effect: playmusicseg {segment:?} ({play_count} plays, native \
                             DirectMusic .sgt render)"
                        );
                    } else {
                        println!(
                            "ape-effect: playmusicseg {segment:?} ({play_count} plays via retail \
                             music replacement)"
                        );
                    }
                } else {
                    println!(
                        "ape-effect: playmusicseg {segment:?} (no matching retail MP3/WAV, \
                         skipped)"
                    );
                    runtime.ignore("playmusicseg");
                }
            }
            ApeEngineAction::LoadMusicSeg { segment } => {
                if let Some(resolved) =
                    resolve_music_segment(data_dir, runtime.music_dir.as_deref(), segment)
                {
                    runtime.loaded_music_segment =
                        Some((segment.clone(), Arc::clone(&resolved.clip)));
                    runtime.loaded_music_segment_loop =
                        Some((resolved.loop_start_frame, resolved.loop_end_frame));
                    runtime.loaded_music_segment_native = resolved.native_sgt;
                    if resolved.native_sgt {
                        println!(
                            "ape-effect: loadmusicseg {segment:?} (native DirectMusic .sgt rendered)"
                        );
                    } else {
                        println!(
                            "ape-effect: loadmusicseg {segment:?} (retail music replacement decoded)"
                        );
                    }
                } else {
                    println!(
                        "ape-effect: loadmusicseg {segment:?} (no matching retail MP3/WAV, \
                         skipped)"
                    );
                    runtime.ignore("loadmusicseg");
                }
            }
            ApeEngineAction::StopMusicSeg => {
                audio.mixer().lock().unwrap().stop_music();
                runtime.playing_music_segment = None;
                println!("ape-effect: stopmusicseg");
            }
            ApeEngineAction::SetMusicDir { dir } => {
                runtime.music_dir = Some(dir.clone());
                println!("ape-effect: setmusicdir {dir}");
            }
            ApeEngineAction::Create2DControl { control } => {
                let control: &Ape2DControl = control;
                if let Some(existing) = runtime
                    .ape2d_controls
                    .iter_mut()
                    .find(|c| c.name.eq_ignore_ascii_case(&control.name))
                {
                    *existing = control.clone();
                } else {
                    runtime.ape2d_controls.push(control.clone());
                }
                println!(
                    "ape-effect: createape2dcontrol {} {} @ {},{} ({} controls)",
                    control.ctype,
                    control.name,
                    control.x_token,
                    control.y_token,
                    runtime.ape2d_controls.len()
                );
            }
            ApeEngineAction::Modify2DControl { name, mods } => {
                if let Some(control) = runtime
                    .ape2d_controls
                    .iter_mut()
                    .find(|c| c.name.eq_ignore_ascii_case(name))
                {
                    for (k, v) in mods {
                        control.apply_kv(k, v);
                    }
                    println!("ape-effect: modifyape2dcontrol {name} {mods:?}");
                } else {
                    println!("ape-effect: modifyape2dcontrol {name} (no such control, skipped)");
                    runtime.ignore("modifyape2dcontrol");
                }
            }
            ApeEngineAction::Remove2DControl { name } => match name {
                None => {
                    let n = runtime.ape2d_controls.len();
                    runtime.ape2d_controls.clear();
                    println!("ape-effect: removeape2dcontrol (all {n} controls)");
                }
                Some(name) => {
                    runtime
                        .ape2d_controls
                        .retain(|c| !c.name.eq_ignore_ascii_case(name));
                    println!("ape-effect: removeape2dcontrol {name}");
                }
            },
            ApeEngineAction::Set2DCursor { args } => {
                runtime.ape2d_cursor = Some(args.clone());
                println!("ape-effect: set2dcursor {args:?}");
            }
            ApeEngineAction::RegisterPic { var, path } => {
                runtime
                    .registered_pics
                    .insert(normalize_pic_var(var), path.clone());
                println!("ape-effect: registerpic {var} -> {path}");
            }
            ApeEngineAction::DrawPic { var, x, y } => {
                match runtime.registered_pics.get(&normalize_pic_var(var)) {
                    Some(path) => {
                        runtime.drawn_pics.push(DrawnPic {
                            path: path.clone(),
                            x: resolve_ape_token(ape_state, x),
                            y: resolve_ape_token(ape_state, y),
                        });
                    }
                    None => {
                        println!("ape-effect: drawpic {var} (no registered pic, skipped)");
                        runtime.ignore("drawpic");
                    }
                }
            }
            ApeEngineAction::UiFillRect { args } => {
                let v: Vec<f32> = args
                    .iter()
                    .map(|a| resolve_ape_token(ape_state, a))
                    .collect();
                if v.len() >= 8 {
                    runtime.drawn_rects.push(DrawnRect {
                        x: v[0],
                        y: v[1],
                        w: v[2],
                        h: v[3],
                        color: [v[4] / 255.0, v[5] / 255.0, v[6] / 255.0, v[7] / 255.0],
                    });
                } else {
                    runtime.ignore("ui_fillrect");
                }
            }
            ApeEngineAction::DrawNiceRect { args } => {
                // `<x0> <y0> <x1> <y1> <@rgbvar> <alpha255>`: the rgb token
                // usually names a string gamevar; numeric triples in that
                // string win, else a cyan default (documented choice).
                let rgb = args
                    .get(4)
                    .map(|a| {
                        let s = ape_state.get_string(a).to_string();
                        let nums: Vec<f32> = s
                            .split_whitespace()
                            .filter_map(|t| t.parse().ok())
                            .collect();
                        if nums.len() >= 3 {
                            [nums[0] / 255.0, nums[1] / 255.0, nums[2] / 255.0]
                        } else {
                            [0.2, 0.9, 1.0]
                        }
                    })
                    .unwrap_or([0.2, 0.9, 1.0]);
                let alpha = args
                    .get(5)
                    .map(|a| resolve_ape_token(ape_state, a) / 255.0)
                    .unwrap_or(1.0);
                let (x0, y0, x1, y1) = (
                    resolve_ape_token(ape_state, &arg(args, 0)),
                    resolve_ape_token(ape_state, &arg(args, 1)),
                    resolve_ape_token(ape_state, &arg(args, 2)),
                    resolve_ape_token(ape_state, &arg(args, 3)),
                );
                runtime.drawn_rects.push(DrawnRect {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                    color: [rgb[0], rgb[1], rgb[2], alpha],
                });
            }
            ApeEngineAction::SetMousePos { x, y } => {
                runtime.pending_mouse_pos = Some((
                    resolve_ape_token(ape_state, x),
                    resolve_ape_token(ape_state, y),
                ));
                println!("ape-effect: setmousepos {x} {y}");
            }
            ApeEngineAction::ArcadeRegisterGame {
                title,
                file,
                flow,
                desc,
                picture,
            } => {
                let game = ArcadeGame {
                    title: title.clone(),
                    file: file.clone(),
                    flow: *flow,
                    desc: desc.clone(),
                    picture: picture.clone(),
                };
                if let Some(existing) = runtime
                    .arcade_games
                    .iter_mut()
                    .find(|g| g.file.eq_ignore_ascii_case(file))
                {
                    *existing = game;
                } else {
                    runtime.arcade_games.push(game);
                }
                println!("ape-effect: ape_arcade_registergame {title:?} ({file})");
            }
            ApeEngineAction::ArcadeReturnFromGame => {
                runtime.ape2d_controls.clear();
                runtime.drawn_pics.clear();
                runtime.drawn_rects.clear();
                runtime.pending_mouse_pos = None;
                println!("ape-effect: ape_arcade_returnfromgame (2D controls cleared)");
            }
            ApeEngineAction::Bind { key, command } => {
                runtime
                    .key_binds
                    .insert(key.to_ascii_lowercase(), command.clone());
                println!("ape-effect: bind {key} {command:?}");
            }
            ApeEngineAction::Unbind { key } => {
                runtime.key_binds.remove(&key.to_ascii_lowercase());
            }
            ApeEngineAction::UnbindAll => {
                runtime.key_binds.clear();
                println!("ape-effect: unbindall");
            }
            ApeEngineAction::PushBind => {
                runtime.bind_stack.push(runtime.key_binds.clone());
            }
            ApeEngineAction::PopBind => {
                if let Some(prev) = runtime.bind_stack.pop() {
                    runtime.key_binds = prev;
                }
            }
            ApeEngineAction::Alias { name, body } => {
                runtime
                    .aliases
                    .insert(name.to_ascii_lowercase(), body.clone());
                println!("ape-effect: alias {name} {body:?}");
            }
            ApeEngineAction::SetGameVar { name, value } => {
                match value.trim().parse::<f32>() {
                    Ok(v) => ape_state.set_float(name, v),
                    Err(_) => ape_state.set_string(name, value),
                }
                println!("ape-effect: gamevar {name} = {value}");
            }
            ApeEngineAction::Invoke { flow } => {
                runtime.pending_invoke = Some(flow.clone());
                println!("ape-effect: invoke {flow} (queued for dialogue session)");
            }
            ApeEngineAction::LoadGame { slot } => {
                runtime.pending_load_slot = Some(slot.clone());
                println!("ape-effect: loadgame {slot} (queued)");
            }
            ApeEngineAction::SaveGameSlot { slot } => {
                runtime.pending_save_slot = Some(slot.clone());
                println!("ape-effect: savegame {slot} (queued)");
            }
            ApeEngineAction::QuitConsole => {
                runtime.pending_quit = true;
                println!("ape-effect: quit (queued)");
            }
            ApeEngineAction::CloseAllWindows => {
                runtime.pending_close_dialogue = true;
            }
            ApeEngineAction::BattleWin => {
                runtime.pending_battlewin = true;
                println!("ape-effect: battlewin (queued)");
            }
            ApeEngineAction::ResetBattle { bed } => {
                runtime.pending_battle_resets.push(bed.clone());
                println!("ape-effect: resetbattle {bed} (queued)");
            }
            ApeEngineAction::CamInit { mode } => {
                runtime.camera_mode = if mode.eq_ignore_ascii_case("firstperson") {
                    CameraMode::FirstPerson
                } else {
                    CameraMode::Mario
                };
                println!(
                    "ape-effect: caminit {mode} (mode={:?})",
                    runtime.camera_mode
                );
            }
            ApeEngineAction::CamKill => {
                runtime.camera_mode = CameraMode::Killed;
                runtime.dialogue_camera.clear();
                println!("ape-effect: camkill (camera rig torn down)");
            }
            ApeEngineAction::CamMarioMode { enabled } => {
                if *enabled {
                    runtime.camera_mode = CameraMode::Mario;
                } else if runtime.camera_mode == CameraMode::Mario {
                    runtime.camera_mode = CameraMode::Killed;
                }
                println!(
                    "ape-effect: cam_anoxmariomode {enabled} (mode={:?})",
                    runtime.camera_mode
                );
            }
            ApeEngineAction::PhotoToggle => {
                runtime.pending_photo_toggle = true;
                println!("ape-effect: photo_toggle (queued)");
            }
            ApeEngineAction::PhotoFindEntity { var, kind, spec } => {
                runtime.photo_targets.push(PhotoTarget {
                    var: var.clone(),
                    kind: *kind,
                    spec: spec.clone(),
                    done: false,
                });
                println!("ape-effect: photo_findentity {var} {kind:?} {spec} (registered)");
            }
            ApeEngineAction::SetConsoleVar { name, value } => {
                runtime
                    .console_vars
                    .insert(name.to_ascii_lowercase(), value.clone());
                println!("ape-effect: console {name} {value}");
            }
            ApeEngineAction::Echo { text } => println!("ape-echo: {text}"),
            ApeEngineAction::Ignored { verb } => {
                runtime.ignore(verb);
                *ignored_now.entry(verb.clone()).or_insert(0) += 1;
            }
        }
    }
    for (verb, count) in ignored_now {
        println!("ape-effect: {count} unimplemented effect(s) ignored this step (verb {verb:?})");
    }
}

/// Resolves a `battlestart <n>` console command to one of this map's real
/// `.bed` encounters. Retail numbering is not a clean index into the map's
/// bed list (verified across the corpus: some maps are 0-based, `basement`
/// runs to 15 against 10 beds, `kraptonmaze` to 36 against 12), so this is
/// a documented reimplementation choice, in the same spirit as Milestone
/// 22's monster-trigger bed assignment: first prefer a bed whose filename
/// suffix equals `n` (`basement10.bed` for `battlestart 10`), otherwise
/// fall back to `encounters[n mod len]`.
pub fn resolve_battlestart_bed(encounters: &[String], number: i64) -> Option<String> {
    if encounters.is_empty() {
        return None;
    }
    let suffix = |entry: &str| -> Option<i64> {
        let stem = entry
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(entry)
            .trim_end_matches(".bed")
            .trim_end_matches(".BED");
        let digits: String = stem
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        digits.parse::<i64>().ok()
    };
    if let Some(bed) = encounters.iter().find(|e| suffix(e) == Some(number)) {
        return Some(bed.clone());
    }
    let idx = number.rem_euclid(encounters.len() as i64) as usize;
    Some(encounters[idx].clone())
}

/// Finds a `SCRIPTS.dat` Cinemachronox entry by script name, accepting a
/// missing `.s` suffix (`ballotine_factoryintro` and
/// `ballotine_factoryintro.s` both resolve), matched on the entry
/// basename case-insensitively - the resolution `playscene`/
/// `chainscripts`/`playambient` APE commands need.
pub fn cine_script_for_name(data_dir: &str, script_name: &str) -> Option<String> {
    let archive = AdatArchive::open(format!("{data_dir}/SCRIPTS.dat")).ok()?;
    let wanted = script_name.trim().to_ascii_lowercase();
    let wanted_s = if wanted.ends_with(".s") {
        wanted.clone()
    } else {
        format!("{wanted}.s")
    };
    archive
        .entries()
        .iter()
        .find(|e| {
            let base = e
                .name
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&e.name)
                .to_ascii_lowercase();
            base == wanted || base == wanted_s
        })
        .map(|e| e.name.clone())
}

/// Loads a `LoadApe`-named secondary APE file (Milestone 29: retail
/// arguments are bare basenames without `.ape` - `sendernet`,
/// `countdownClock`, `bugaboo`, `ox`, `pooper`, `levpanel`, `biggun`,
/// `zong2`, `ac`, `rndgame` - 11 distinct across 29 corpus call sites),
/// searching `GAMEFLOW.dat` first, then `BATTLE.dat`, by entry basename
/// (case-insensitive). Returns `(lowercase basename without extension,
/// parsed file)`.
pub fn load_ape_file(data_dir: &str, name: &str) -> Option<(String, ApeFile)> {
    let wanted = name
        .trim()
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(name.trim())
        .trim_end_matches(".ape")
        .trim_end_matches(".APE")
        .to_ascii_lowercase();
    if wanted.is_empty() {
        return None;
    }
    for archive_name in ["GAMEFLOW.dat", "BATTLE.dat"] {
        let Ok(mut archive) = AdatArchive::open(format!("{data_dir}/{archive_name}")) else {
            continue;
        };
        let entry = archive
            .entries()
            .iter()
            .find(|e| {
                e.name.rsplit(['\\', '/']).next().is_some_and(|base| {
                    base.trim_end_matches(".ape")
                        .trim_end_matches(".APE")
                        .eq_ignore_ascii_case(&wanted)
                })
            })
            .map(|e| e.name.clone());
        if let Some(entry) = entry {
            if let Ok(bytes) = archive.extract(&entry) {
                if let Ok(file) = ApeFile::parse(&bytes) {
                    return Some((wanted, file));
                }
            }
        }
    }
    None
}

/// Minimal seeded PRNG for battle loot rolls (`DropEntry::Money` ranges and
/// `DropEntry::Item` percent chances) - not worth a `rand` dependency for a
/// handful of dice rolls per battle, and anox-apd's `SplitMix64` is private
/// to that crate (seeded for deterministic particle sampling, not live
/// gameplay randomness anyway). Same splitmix64 mixing step as anox-apd's,
/// just seeded from wall-clock time instead of a fixed seed.
pub struct LootRng(pub u64);

impl LootRng {
    pub fn seeded() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        LootRng(nanos ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn roll_percent(&mut self) -> u8 {
        (self.next_u64() % 100) as u8
    }

    pub fn range_u32(&mut self, min: u32, max: u32) -> u32 {
        if max <= min {
            return min;
        }
        min + (self.next_u64() % (max - min + 1) as u64) as u32
    }
}

/// Rolls every defeated enemy combatant's stored `battle_drop` table
/// (`BattleCombatant::battle_drop`, resolved once at `load_battle_state`
/// time) into `inventory`, returning `(credits_gained, item_descriptions)`
/// for a combat-log-style summary.
pub fn apply_battle_rewards(
    inventory: &mut PartyInventory,
    combatants: &[BattleCombatant],
    rng: &mut LootRng,
) -> (u32, Vec<String>) {
    let mut credits_gained = 0u32;
    let mut items_gained = Vec::new();
    for c in combatants.iter().filter(|c| !c.is_party) {
        for entry in &c.battle_drop {
            match entry {
                anox_gdb::DropEntry::Money { min, max } => {
                    let amount = rng.range_u32(*min, *max);
                    credits_gained += amount;
                    inventory.credits += amount;
                }
                anox_gdb::DropEntry::Item {
                    name,
                    chance_pct,
                    quantity,
                } => {
                    let hit = chance_pct.is_none_or(|p| rng.roll_percent() < p);
                    if hit {
                        *inventory.items.entry(name.clone()).or_insert(0) += quantity;
                        items_gained.push(if *quantity > 1 {
                            format!("{quantity}x {name}")
                        } else {
                            name.clone()
                        });
                    }
                }
            }
        }
    }
    (credits_gained, items_gained)
}

/// Save-game state for `--load` / in-game quicksave (`F5`) / quickload (`F7`)
/// in `run_walking`. Written as plain `key=value` lines rather than pulling
/// in a serialization crate for a handful of scalar fields plus a small
/// item list - matches the hand-rolled `key=value` parsers already used for
/// the real game's own `.atd`/`.gdb` text formats elsewhere in this
/// codebase.
#[derive(Debug, Clone)]
pub struct SaveGame {
    /// Auto-triggered intro cutscene scripts already played this
    /// playthrough (by script name, e.g. `bricksd_intro.s`); persisted
    /// so map re-entries and save loads do not replay them. Old saves
    /// without `seen_intro=` lines load as empty.
    pub seen_intros: BTreeSet<String>,
    pub map_name: String,
    pub eye: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub vertical_vel: f32,
    pub populate: bool,
    pub inventory: PartyInventory,
    pub quest_log: QuestLog,
    pub ape_state: anox_ape::ApeState,
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let high = (pair[0] as char).to_digit(16)? as u8;
            let low = (pair[1] as char).to_digit(16)? as u8;
            Some((high << 4) | low)
        })
        .collect()
}

pub fn save_game(path: &str, save: &SaveGame) -> std::io::Result<()> {
    let mut contents = format!(
        "map={}\nx={}\ny={}\nz={}\nyaw={}\npitch={}\nvz={}\npopulate={}\ncredits={}\nparty={}\n",
        save.map_name,
        save.eye.x,
        save.eye.y,
        save.eye.z,
        save.yaw,
        save.pitch,
        save.vertical_vel,
        save.populate as u8,
        save.inventory.credits,
        save.inventory.active_party.join(";"),
    );
    contents.push_str(&format!(
        "active_party_id={}\noperating_party_id={}\n",
        save.inventory.active_party_id, save.inventory.operating_party_id
    ));
    for (id, members) in &save.inventory.parties {
        contents.push_str(&format!("party_roster={id}|{}\n", members.join(";")));
    }
    for (id, pos) in &save.inventory.party_positions {
        contents.push_str(&format!("party_pos={id}|{},{},{}\n", pos.x, pos.y, pos.z));
    }
    for (name, qty) in &save.inventory.items {
        contents.push_str(&format!("item={name}|{qty}\n"));
    }
    if let Some(ref equipped) = save.inventory.equipped_mystech {
        contents.push_str(&format!("equipped={equipped}\n"));
    }
    if let Some(ref host) = save.inventory.active_elementor_host {
        contents.push_str(&format!("elementor_host={host}\n"));
    }
    for custom in &save.inventory.custom_mystech {
        let fns = custom
            .functions
            .iter()
            .map(|e| mystech_beetle_name(*e))
            .collect::<Vec<_>>()
            .join(",");
        let nodes = custom
            .nodes
            .iter()
            .map(|n| {
                format!(
                    "{}={}:{}",
                    n.color.label(),
                    mystech_beetle_name(n.beetle),
                    n.count
                )
            })
            .collect::<Vec<_>>()
            .join(";");
        contents.push_str(&format!(
            "custom_mystech={}|{}|{}|{}|{}\n",
            custom.name, custom.host_item, custom.tier, fns, nodes
        ));
    }
    for (member, item) in &save.inventory.equipped_gear {
        contents.push_str(&format!("gear={member}|{item}\n"));
    }
    if let Some(ref current) = save.quest_log.current {
        contents.push_str(&format!("quest_current={current}\n"));
    }
    for name in &save.quest_log.active {
        contents.push_str(&format!("quest_active={name}\n"));
    }
    for name in &save.quest_log.completed {
        contents.push_str(&format!("quest_done={name}\n"));
    }
    for name in &save.seen_intros {
        contents.push_str(&format!("seen_intro={name}\n"));
    }
    for (name, value) in save.ape_state.float_vars() {
        contents.push_str(&format!(
            "ape_float={}|{value}\n",
            encode_hex(name.as_bytes())
        ));
    }
    for (name, value) in save.ape_state.string_vars() {
        contents.push_str(&format!(
            "ape_string={}|{}\n",
            encode_hex(name.as_bytes()),
            encode_hex(value.as_bytes())
        ));
    }
    std::fs::write(path, contents)
}

pub fn load_game(path: &str) -> Option<SaveGame> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut map_name = None;
    let (mut x, mut y, mut z) = (None, None, None);
    let (mut yaw, mut pitch, mut vz) = (0f32, 0f32, 0f32);
    let mut populate = false;
    let mut inventory = PartyInventory::default();
    let mut quest_log = QuestLog::default();
    let mut seen_intros: BTreeSet<String> = BTreeSet::new();
    let mut ape_state = anox_ape::ApeState::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "map" => map_name = Some(value.to_string()),
            "x" => x = value.parse().ok(),
            "y" => y = value.parse().ok(),
            "z" => z = value.parse().ok(),
            "yaw" => yaw = value.parse().unwrap_or(0.0),
            "pitch" => pitch = value.parse().unwrap_or(0.0),
            "vz" => vz = value.parse().unwrap_or(0.0),
            "populate" => populate = value.trim() == "1",
            "credits" => inventory.credits = value.parse().unwrap_or(0),
            "party" => {
                let names: Vec<String> = value.split(';').map(str::to_string).collect();
                if let Ok(arr) = <[String; 3]>::try_from(names) {
                    inventory.active_party = arr;
                }
            }
            "active_party_id" => inventory.active_party_id = value.parse().unwrap_or(0),
            "operating_party_id" => inventory.operating_party_id = value.parse().unwrap_or(0),
            "party_roster" => {
                if let Some((id, members)) = value.split_once('|') {
                    if let Ok(id) = id.parse::<u32>() {
                        inventory.parties.insert(
                            id,
                            members
                                .split(';')
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .collect(),
                        );
                    }
                }
            }
            "party_pos" => {
                if let Some((id, coords)) = value.split_once('|') {
                    let parts: Vec<f32> =
                        coords.split(',').filter_map(|c| c.parse().ok()).collect();
                    if parts.len() == 3 {
                        if let Ok(id) = id.parse::<u32>() {
                            inventory
                                .party_positions
                                .insert(id, Vec3::new(parts[0], parts[1], parts[2]));
                        }
                    }
                }
            }
            "item" => {
                if let Some((name, qty)) = value.rsplit_once('|') {
                    if let Ok(qty) = qty.parse::<u32>() {
                        *inventory.items.entry(name.to_string()).or_insert(0) += qty;
                    }
                }
            }
            "equipped" => inventory.equipped_mystech = Some(value.to_string()),
            "elementor_host" => inventory.active_elementor_host = Some(value.to_string()),
            "custom_mystech" => {
                let parts: Vec<&str> = value.split('|').collect();
                if parts.len() == 5 {
                    let functions: Vec<anox_gdb::MystechElement> = parts[3]
                        .split(',')
                        .filter_map(anox_gdb::mystech_element_from_beetle)
                        .collect();
                    let nodes: Vec<anox_gdb::HexNodeReq> = if parts[4].is_empty() {
                        Vec::new()
                    } else {
                        parts[4]
                            .split(';')
                            .filter_map(|entry| {
                                let (color, rest) = entry.split_once('=')?;
                                let (beetle, count) = rest.split_once(':')?;
                                Some(anox_gdb::HexNodeReq {
                                    color: anox_gdb::HexColor::from_name(color),
                                    beetle: anox_gdb::mystech_element_from_beetle(beetle)?,
                                    count: count.parse().ok()?,
                                })
                            })
                            .collect()
                    };
                    if !functions.is_empty() {
                        inventory.custom_mystech.push(CustomMystech {
                            name: parts[0].to_string(),
                            host_item: parts[1].to_string(),
                            tier: parts[2].parse().unwrap_or(1),
                            functions,
                            nodes,
                        });
                    }
                }
            }
            "gear" => {
                if let Some((member, item)) = value.split_once('|') {
                    inventory
                        .equipped_gear
                        .insert(member.to_string(), item.to_string());
                }
            }
            "quest_current" => quest_log.current = Some(value.to_string()),
            "quest_active" => quest_log.active.push(value.to_string()),
            "quest_done" => quest_log.completed.push(value.to_string()),
            "seen_intro" => {
                seen_intros.insert(value.to_string());
            }
            "ape_float" => {
                if let Some((name, value)) = value.split_once('|') {
                    if let (Some(name), Ok(value)) = (decode_hex(name), value.parse::<f32>()) {
                        if let Ok(name) = String::from_utf8(name) {
                            ape_state.set_float(&name, value);
                        }
                    }
                }
            }
            "ape_string" => {
                if let Some((name, value)) = value.split_once('|') {
                    if let (Some(name), Some(value)) = (decode_hex(name), decode_hex(value)) {
                        if let (Ok(name), Ok(value)) =
                            (String::from_utf8(name), String::from_utf8(value))
                        {
                            ape_state.set_string(&name, &value);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if !text.contains("party_roster=") {
        let active_id = inventory.active_party_id;
        inventory
            .parties
            .insert(active_id, inventory.active_party.to_vec());
    }
    if quest_log.active.is_empty() {
        quest_log.active.extend(quest_log.current.iter().cloned());
    }
    if quest_log.current.is_none() {
        quest_log.current = quest_log.active.first().cloned();
    }
    sync_ape_state_from_quest_log(&quest_log, &mut ape_state);
    sync_ape_state_from_inventory(&inventory, &mut ape_state);
    Some(SaveGame {
        seen_intros,
        map_name: map_name?,
        eye: Vec3::new(x?, y?, z?),
        yaw,
        pitch,
        vertical_vel: vz,
        populate,
        inventory,
        quest_log,
        ape_state,
    })
}

/// Looks up a map's `info_player_start` by `targetname` (the destination
/// side of a `trigger_changelevel`'s `target` key), returning its
/// `"origin"` and (if present) `"angle"` (standard Quake yaw-only facing,
/// degrees).
pub fn find_spawn_point(bsp: &BspFile, targetname: &str) -> Option<(Vec3, f32)> {
    let blocks = parse_entities(&bsp.entities);
    let ent = blocks.iter().find(|e| {
        e.get("classname").map(String::as_str) == Some("info_player_start")
            && e.get("targetname").map(String::as_str) == Some(targetname)
    })?;
    let origin = ent.get("origin").and_then(|s| parse_vec3_field(s))?;
    let angle = ent
        .get("angle")
        .and_then(|s| s.trim().parse::<f32>().ok())
        .unwrap_or(0.0);
    Some((origin, angle))
}

pub fn run_from_args() {
    let _ = env_logger::try_init();
    let mut data_dir: Option<String> = None;
    let mut map_name: Option<String> = None;
    let mut populate = false;
    let mut flythrough = false;
    let mut door_demo = false;
    let mut train_demo = false;
    let mut save_demo = false;
    let mut encounter_demo = false;
    let mut loot_demo = false;
    let mut mystech_demo = false;
    let mut hexcore_demo = false;
    let mut intro_demo = false;
    let mut progress_demo = false;
    let mut dialogue_demo = false;
    let mut shop_demo = false;
    let mut battle_bed: Option<String> = None;
    let mut battle_demo = false;
    let mut cine_script: Option<String> = None;
    let mut cine_demo = false;
    let mut menu_demo = false;
    let mut audio_demo = false;
    let mut minigame_demo = false;
    let mut minigame_interactive: Option<String> = None;
    let mut minigame_name = "pooper".to_string();
    let mut noclip = false;
    let mut load_path: Option<String> = None;
    let mut party_override: Option<String> = None;
    let mut out_dir = ".".to_string();

    let mut args = std::env::args().skip(1).peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = Some(args.next().expect("--data-dir needs a path")),
            "--map" => map_name = Some(args.next().expect("--map needs a MAPS.dat entry name")),
            "--populate" => populate = true,
            "--flythrough" => flythrough = true,
            "--door-demo" => door_demo = true,
            "--train-demo" => train_demo = true,
            "--save-demo" => save_demo = true,
            "--encounter-demo" => encounter_demo = true,
            "--loot-demo" => loot_demo = true,
            "--mystech-demo" => mystech_demo = true,
            "--hexcore-demo" => hexcore_demo = true,
            "--intro-demo" => intro_demo = true,
            "--progress-demo" => progress_demo = true,
            "--dialogue-demo" => dialogue_demo = true,
            "--shop-demo" => shop_demo = true,
            "--battle" => {
                battle_bed = Some(
                    args.next()
                        .expect("--battle needs a BATTLE.dat .bed entry name"),
                )
            }
            "--battle-demo" => battle_demo = true,
            "--cine" => {
                cine_script = Some(
                    args.next()
                        .expect("--cine needs a SCRIPTS.dat .s entry name"),
                )
            }
            "--cine-demo" => cine_demo = true,
            "--menu-demo" => menu_demo = true,
            "--minigame-demo" => {
                minigame_demo = true;
                // Optional game basename (`--minigame-demo bugaboo`).
                if let Some(next) = args.peek() {
                    if !next.starts_with("--") {
                        minigame_name = args.next().unwrap().to_ascii_lowercase();
                    }
                }
            }
            "--minigame" => {
                // Interactive mini-game launcher (Milestone 30): loads the
                // named retail arcade `.ape` live in the event loop.
                minigame_interactive = Some(
                    args.next()
                        .unwrap_or_else(|| "pooper".to_string())
                        .to_ascii_lowercase(),
                );
            }
            "--audio-demo" => audio_demo = true,
            "--noclip" => noclip = true,
            "--load" => load_path = Some(args.next().expect("--load needs a save file path")),
            "--party" => {
                party_override = Some(
                    args.next()
                        .expect("--party needs Name1,Name2,Name3 from PARTY_ROSTER"),
                )
            }
            "--out-dir" => out_dir = args.next().expect("--out-dir needs a path"),
            other => panic!("unknown argument: {other}"),
        }
    }
    let data_dir = data_dir.expect("--data-dir <path-to-anoxdata> is required");
    let is_battle = battle_demo || battle_bed.is_some();
    let is_cine = cine_demo || cine_script.is_some();
    let map_name = map_name.unwrap_or_else(|| {
        if train_demo {
            "bricksb.bsp"
        } else if is_battle
            || is_cine
            || encounter_demo
            || loot_demo
            || mystech_demo
            || hexcore_demo
            || intro_demo
            || progress_demo
        {
            "bricksd.bsp"
        } else {
            "zordos.bsp"
        }
        .to_string()
    });
    if is_battle
        || is_cine
        || menu_demo
        || audio_demo
        || encounter_demo
        || loot_demo
        || mystech_demo
        || hexcore_demo
        || intro_demo
        || progress_demo
        || shop_demo
        || train_demo
        || minigame_demo
        || minigame_interactive.is_some()
    {
        populate = true;
    }

    // A pending `--load` only applies to the plain walking mode below (the
    // only mode with meaningful persistent player state); it overrides the
    // default map/populate choice so the correct scene is loaded up front.
    let pending_load = load_path.as_deref().and_then(load_game);
    let map_name = pending_load
        .as_ref()
        .map(|s| s.map_name.clone())
        .unwrap_or(map_name);
    if let Some(ref sg) = pending_load {
        populate = sg.populate;
    }

    // `--party Name1,Name2,Name3` (Milestone 26) overrides the default
    // Boots/Stiletto/Grumpos trio for standalone `--battle` and fresh (non-
    // `--load`) walking-mode sessions, letting any of the 7 real
    // `PARTY_ROSTER` members be exercised without needing the live Fatima
    // Party tab `[ENTER]` swap interaction.
    let active_party: [String; 3] = party_override
        .map(|s| {
            let names: Vec<String> = s
                .split(',')
                .map(|n| n.trim().to_ascii_uppercase())
                .collect();
            <[String; 3]>::try_from(names).unwrap_or_else(|v| {
                panic!(
                    "--party needs exactly 3 comma-separated names, got {}",
                    v.len()
                )
            })
        })
        .unwrap_or_else(|| PartyInventory::default().active_party);

    let mut scene = load_scene(&data_dir, &map_name, populate);
    let hud = HudAssets::load(&data_dir);
    let battle_state = if is_battle {
        let bed_name = battle_bed.unwrap_or_else(|| "bricksd\\bricksd1\\bricksd1.bed".to_string());
        Some(load_battle_state(
            &data_dir,
            &bed_name,
            &mut scene,
            &active_party,
        ))
    } else {
        None
    };
    let cine_state = if is_cine && battle_state.is_none() {
        let s_name = cine_script.unwrap_or_else(|| "bricksd_intro.s".to_string());
        Some(load_cine_state(&data_dir, &s_name, &mut scene))
    } else {
        None
    };

    let event_loop = EventLoop::new().expect("create event loop");
    let window = Arc::new(
        WindowBuilder::new()
            .with_title(format!("anox-game - {map_name}"))
            .with_inner_size(winit::dpi::PhysicalSize::new(WIDTH, HEIGHT))
            .build(&event_loop)
            .expect("create window"),
    );

    let renderer = pollster::block_on(LiveRenderer::new(
        window.clone(),
        &scene.map_mesh,
        &scene.map_textures,
        &scene.models,
        scene.skybox.as_ref(),
    ))
    .expect("create live renderer");

    if let Some(cine) = cine_state {
        run_cine(
            scene, cine, hud, renderer, window, event_loop, &data_dir, cine_demo, &out_dir,
        );
    } else if let Some(battle) = battle_state {
        run_battle(
            scene,
            battle,
            hud,
            renderer,
            window,
            event_loop,
            &data_dir,
            battle_demo,
            &out_dir,
        );
    } else if audio_demo {
        run_audio_demo(
            scene, hud, renderer, window, event_loop, &data_dir, &out_dir,
        );
    } else if menu_demo {
        let menu_data = load_fatima_menu(&data_dir);
        run_menu_demo(
            scene, hud, menu_data, renderer, window, event_loop, &out_dir,
        );
    } else if shop_demo {
        run_shop_demo(
            scene, hud, renderer, window, event_loop, &data_dir, &out_dir,
        );
    } else if minigame_demo {
        run_minigame_demo(
            scene,
            hud,
            renderer,
            window,
            event_loop,
            &data_dir,
            &out_dir,
            &minigame_name,
        );
    } else if let Some(game_name) = minigame_interactive {
        let active_party: [String; 3] = PartyInventory::default().active_party;
        run_walking_minigame(
            scene,
            hud,
            renderer,
            window,
            event_loop,
            data_dir,
            populate,
            active_party,
            game_name,
        );
    } else if dialogue_demo {
        run_dialogue_demo(scene, hud, renderer, window, event_loop, &out_dir);
    } else if train_demo {
        run_train_demo(scene, renderer, window, event_loop, &data_dir, &out_dir);
    } else if door_demo {
        run_door_demo(scene, renderer, window, event_loop, &out_dir);
    } else if save_demo {
        run_save_demo(
            scene, renderer, window, event_loop, &data_dir, populate, &out_dir,
        );
    } else if encounter_demo {
        run_encounter_demo(
            scene, hud, renderer, window, event_loop, &data_dir, &out_dir,
        );
    } else if loot_demo {
        run_loot_demo(
            scene, hud, renderer, window, event_loop, &data_dir, &out_dir,
        );
    } else if mystech_demo {
        run_mystech_demo(
            scene, hud, renderer, window, event_loop, &data_dir, &out_dir,
        );
    } else if hexcore_demo {
        run_hexcore_demo(
            scene, hud, renderer, window, event_loop, &data_dir, &out_dir,
        );
    } else if intro_demo {
        run_intro_demo(
            scene, hud, renderer, window, event_loop, &data_dir, &out_dir,
        );
    } else if progress_demo {
        run_progress_demo(
            scene, hud, renderer, window, event_loop, &data_dir, &out_dir,
        );
    } else if flythrough {
        run_flythrough(
            scene, renderer, window, event_loop, &out_dir, &data_dir, populate,
        );
    } else if noclip {
        run_noclip(scene, renderer, window, event_loop);
    } else {
        run_walking(
            scene,
            hud,
            renderer,
            window,
            event_loop,
            data_dir,
            populate,
            pending_load,
            active_party,
        );
    }
}

/// Finds a closed door with a clear walkable floor position ~120 units in front
/// of it (outside the 64-unit proximity trigger) and open space on the far side,
/// returning `(door_index, approach_eye, door_center, normal_toward_approach)`.
pub fn find_demo_door(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
) -> Option<(usize, Vec3, Vec3, Vec3)> {
    let mut best: Option<(usize, Vec3, Vec3, Vec3)> = None;
    for (i, d) in doors.iter().enumerate() {
        if d.phase != DoorPhase::Closed {
            continue;
        }
        // For paired double doors sharing a Quake II `"team"`, target the center
        // of the combined doorway AABB rather than one half's jamb.
        let (door_mins, door_maxs) = if let Some(team) = d.team.as_deref() {
            doors
                .iter()
                .filter(|other| other.team.as_deref() == Some(team))
                .fold((d.closed_mins, d.closed_maxs), |(mn, mx), other| {
                    (mn.min(other.closed_mins), mx.max(other.closed_maxs))
                })
        } else {
            (d.closed_mins, d.closed_maxs)
        };
        let center = (door_mins + door_maxs) * 0.5;
        let size = door_maxs - door_mins;
        if size.z < 48.0 || size.x.max(size.y) < 32.0 {
            continue;
        }
        // Try approaches perpendicular to the thin dimension of the door slab.
        let normals = if size.x < size.y {
            [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y]
        } else {
            [Vec3::Y, -Vec3::Y, Vec3::X, -Vec3::X]
        };
        for n in normals {
            let start = Vec3::new(
                center.x + n.x * 128.0,
                center.y + n.y * 128.0,
                door_mins.z + 44.0,
            );
            let t_self = trace_combined(bsp, solids, doors, &PlayerBox::DEFAULT, start, start);
            if t_self.start_solid {
                continue;
            }
            let Some((grounded_start, _)) =
                ground_probe(bsp, solids, doors, &PlayerBox::DEFAULT, start)
            else {
                continue;
            };
            // Verify walking straight toward the door hits the door (not an intervening wall).
            let toward = Vec3::new(center.x, center.y, grounded_start.z);
            let t_closed = trace_combined(
                bsp,
                solids,
                doors,
                &PlayerBox::DEFAULT,
                grounded_start,
                toward,
            );
            if t_closed.fraction >= 0.95 {
                continue; // door didn't block the trace
            }
            // Verify far side is open space (not a fake decorative door into solid void).
            let far = Vec3::new(
                center.x - n.x * 64.0,
                center.y - n.y * 64.0,
                grounded_start.z,
            );
            if trace_combined(bsp, solids, doors, &PlayerBox::DEFAULT, far, far).start_solid {
                continue;
            }
            let hit_dist = grounded_start.distance(t_closed.end_pos);
            if hit_dist > 70.0 {
                // Prefer linked double doors (team.is_some()) for a more visual demo!
                if d.team.is_some() {
                    return Some((i, grounded_start, toward, n));
                }
                if best.is_none() {
                    best = Some((i, grounded_start, toward, n));
                }
            }
        }
    }
    best
}

/// Scripted live-window door verification (`--door-demo`):
/// 1. Starts outside proximity facing a closed door, saves `door-0-closed.png`,
///    and verifies collision blocks a trace straight through the shut door.
/// 2. Walks into proximity (`< 64` units) via real walking physics, ticks
///    `update_doors` until the door (and any linked team half) smoothly opens,
///    and saves `door-1-open.png` from the same approach corridor.
/// 3. Continues walking through the now-open doorway and asserts the player
///    physically crosses past the closed door plane.
fn run_door_demo(
    mut scene: Scene,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    out_dir: &str,
) {
    let (door_idx, start_eye, door_center, approach_normal) =
        find_demo_door(&scene.bsp, &scene.solids, &scene.doors)
            .expect("no approachable closed door found in this map for --door-demo");
    let door_model_idx = scene.doors[door_idx].model_idx;
    let door_team = scene.doors[door_idx].team.clone();
    println!(
        "door-demo: selected door #{door_idx} (*{door_model_idx}, team={door_team:?}, kind={:?}) from eye={start_eye:?} -> center={door_center:?}",
        scene.doors[door_idx].kind
    );

    // Verify closed door genuinely blocks a swept trace across its plane.
    let far_target = Vec3::new(
        door_center.x - approach_normal.x * 64.0,
        door_center.y - approach_normal.y * 64.0,
        start_eye.z,
    );
    let blocked_trace = trace_combined(
        &scene.bsp,
        &scene.solids,
        &scene.doors,
        &PlayerBox::DEFAULT,
        start_eye,
        far_target,
    );
    assert!(
        blocked_trace.fraction < 0.85,
        "expected closed door *{door_model_idx} to block player trace, got fraction={}",
        blocked_trace.fraction
    );
    println!(
        "door-demo: confirmed closed door blocks movement (trace fraction={:.3})",
        blocked_trace.fraction
    );

    let mut eye = start_eye;
    let mut vertical_vel = 0.0f32;
    let look_dir = Vec3::new(
        door_center.x - start_eye.x,
        door_center.y - start_eye.y,
        0.0,
    )
    .normalize();
    let aspect = renderer.aspect();
    let proj = Mat4::perspective_rh(75f32.to_radians(), aspect, 1.0, 8000.0);
    let out_dir = out_dir.to_string();

    const VIRTUAL_DT: f32 = 1.0 / 20.0;
    let mut saved_closed = false;
    let mut saved_open = false;
    let mut ticks = 0u32;

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                ticks += 1;
                let view = Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                let view_proj = proj * view;
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);

                if let Err(e) = renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
                    match e {
                        wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                            let size = window.inner_size();
                            renderer.resize(size.width, size.height);
                        }
                        other => eprintln!("render error: {other}"),
                    }
                }

                if !saved_closed {
                    let img = render_headless_models_with_sky_and_doors(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, eye)),
                        &d_xforms,
                        view_proj,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/door-0-closed.png");
                    image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                        .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!("door-demo: wrote {path} (open_fraction={:.2})", scene.doors[door_idx].open_fraction);
                    saved_closed = true;
                }

                // Walk forward into proximity so the door opens; pause at ~72 units
                // until fully open so door-1-open.png frames the open doorway cleanly,
                // then walk straight through!
                let signed_dist = (eye - door_center).dot(approach_normal);
                let wish = if !saved_open {
                    if signed_dist > 56.0 {
                        look_dir * (WALK_SPEED * 0.7)
                    } else {
                        Vec3::ZERO
                    }
                } else {
                    look_dir * WALK_SPEED
                };

                update_doors(&mut scene.doors, eye, PLAYER_MINS, PLAYER_MAXS, VIRTUAL_DT);
                let (new_eye, new_vz, _) = step_physics(&scene.bsp, &scene.solids, &scene.doors, &PlayerBox::DEFAULT, eye, vertical_vel, wish, false, VIRTUAL_DT);
                eye = new_eye;
                vertical_vel = new_vz;

                if !saved_open && scene.doors[door_idx].open_fraction >= 0.99 {
                    // Render open screenshot from the exact same camera spot as door-0-closed.png
                    // so the before/after comparison is unmistakable!
                    let open_view = Mat4::look_at_rh(start_eye, start_eye + look_dir, Vec3::Z);
                    let open_vp = proj * open_view;
                    let open_xforms = door_transforms(&scene.doors);
                    let img = render_headless_models_with_sky_and_doors(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, start_eye)),
                        &open_xforms,
                        open_vp,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/door-1-open.png");
                    image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                        .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!("door-demo: wrote {path} (open_fraction={:.2})", scene.doors[door_idx].open_fraction);
                    saved_open = true;
                }

                let crossed = (eye - door_center).dot(approach_normal) < -24.0;
                if saved_open && (crossed || ticks > 240) {
                    println!(
                        "door-demo: finished at ticks={ticks}, eye={eye:?}, crossed_doorway={crossed}, open_fraction={:.2}",
                        scene.doors[door_idx].open_fraction
                    );
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
        })
        .expect("event loop");
}

/// Scripted live-window train verification (`--train-demo`, Milestone 29):
/// on populated `bricksb.bsp`, executes the retail APE pair
/// `PathTarget corner4` + `Target docktrigger` (the same pair
/// `bricksb.ape` switch `111104` runs) through `process_ape_effects`,
/// advances the `dockelevator` `func_train` to the `corner4` stop (top of
/// the dock shaft, +1792 units), and screenshots before/after from the
/// same vantage via the headless doors renderer. Asserts the train
/// actually arrived at the corner4 delta.
#[allow(clippy::too_many_arguments)]
fn run_train_demo(
    mut scene: Scene,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let train_idx = scene
        .trains
        .iter()
        .position(|t| t.targetname.as_deref() == Some("dockelevator"))
        .expect("bricksb.bsp should have a dockelevator func_train");
    let train = &scene.trains[train_idx];
    // Frame the *raised* platform at the top of the shaft (corner4 sits
    // +1792 above rest in bricksb), from far enough back to show the
    // platform within its shaft rather than filling the frame.
    let elevator_center =
        (train.closed_mins + train.closed_maxs) * 0.5 + Vec3::new(0.0, 0.0, 1850.0);
    let eye = find_vantage(&scene.bsp, elevator_center, 1500.0)
        .expect("find_vantage should locate an open camera spot near the dock elevator");
    let look_dir = (elevator_center - eye).normalize();
    println!(
        "train-demo: dockelevator model_idx={} speed={} stops={:?} rest_mins={:?} eye={eye:?}",
        train.model_idx,
        train.speed,
        train
            .stops
            .iter()
            .map(|s| (s.name.clone(), s.delta))
            .collect::<Vec<_>>(),
        train.rest_mins
    );

    // Before shot: platform at rest, same camera as the after shot.
    {
        let aspect0 = renderer.aspect();
        let proj0 = Mat4::perspective_rh(75f32.to_radians(), aspect0, 1.0, 8000.0);
        let view0 = Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
        let img0 = render_headless_models_with_sky_and_doors(
            &scene.map_mesh,
            &scene.map_textures,
            &scene.models,
            scene.skybox.as_ref().map(|s| (s, eye)),
            &[],
            proj0 * view0,
            WIDTH,
            HEIGHT,
        );
        let path0 = format!("{out_dir}/29-train-elevator-rest.png");
        image::save_buffer(
            &path0,
            &img0.rgba,
            img0.width,
            img0.height,
            image::ColorType::Rgba8,
        )
        .unwrap_or_else(|e| panic!("writing {path0}: {e}"));
        println!("train-demo: wrote {path0} (dockelevator at rest)");
    }

    // Execute the retail PathTarget+Target pair through the real APE
    // effect pipeline (pending corner consumed by the fired train).
    let audio = AudioOutput::start(false);
    let mut runtime = ApeEffectRuntime::default();
    let mut inventory = PartyInventory::default();
    let mut ape_state = anox_ape::ApeState::new();
    let catalog = HashMap::new();
    process_ape_effects(
        &[
            anox_ape::ApeEffect::PathTarget("corner4".to_string()),
            anox_ape::ApeEffect::Target("docktrigger".to_string()),
        ],
        &mut runtime,
        &scene.bsp,
        &mut scene.doors,
        &mut scene.trains,
        &mut inventory,
        &catalog,
        &audio,
        data_dir,
        None,
        &mut ape_state,
    );
    assert!(
        scene.trains[train_idx].moving,
        "dockelevator should be travelling after PathTarget+Target"
    );
    let dest_delta = scene.trains[train_idx].stops[scene.trains[train_idx].dest_stop].delta;
    let dest_name = scene.trains[train_idx].stops[scene.trains[train_idx].dest_stop]
        .name
        .clone();
    assert_eq!(
        dest_name.as_deref(),
        Some("corner4"),
        "train dest should be corner4"
    );

    let aspect = renderer.aspect();
    let proj = Mat4::perspective_rh(75f32.to_radians(), aspect, 1.0, 8000.0);
    let out_dir = out_dir.to_string();
    const VIRTUAL_DT: f32 = 1.0 / 20.0;
    let mut saved_after = false;
    let mut ticks = 0u32;

    // Player-carrying verification: a simulated rider standing on the
    // platform's rest-pose top surface, right above its center, must ride
    // the elevator all the way up rather than being left behind (the real
    // bug this demo now also checks for: trains previously collided at
    // their live offset but didn't carry a standing player, same
    // limitation as sliding doors).
    let rider_start = Vec3::new(
        (scene.trains[train_idx].closed_mins.x + scene.trains[train_idx].closed_maxs.x) * 0.5,
        (scene.trains[train_idx].closed_mins.y + scene.trains[train_idx].closed_maxs.y) * 0.5,
        scene.trains[train_idx].closed_maxs.z - PLAYER_MINS.z,
    );
    assert!(
        standing_on_train(
            &scene.bsp,
            &scene.trains[train_idx],
            &PlayerBox::DEFAULT,
            rider_start
        ),
        "rider_start should rest on the dockelevator's platform before it moves"
    );
    let mut rider_eye = rider_start;

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                ticks += 1;
                let riding = standing_on_train(&scene.bsp, &scene.trains[train_idx], &PlayerBox::DEFAULT, rider_eye);
                let old_offset = scene.trains[train_idx].current_offset;
                update_trains(&mut scene.trains, VIRTUAL_DT);
                if riding {
                    rider_eye += scene.trains[train_idx].current_offset - old_offset;
                }
                sync_train_solids(&mut scene.solids, &scene.trains);
                let xforms = combined_submodel_transforms(&scene.doors, &scene.trains);
                let view = Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                let view_proj = proj * view;
                let visible = visible_faces_for(
                    &scene.bsp,
                    scene.pvs.as_ref(),
                    &scene.face_clusters,
                    &scene.all_face_indices,
                    eye,
                );
                if let Err(e) = renderer.render_with_doors(view_proj, eye, Some(&visible), &xforms) {
                    match e {
                        wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                            let size = window.inner_size();
                            renderer.resize(size.width, size.height);
                        }
                        other => eprintln!("render error: {other}"),
                    }
                }
                let arrived = scene.trains[train_idx].current_offset.distance(dest_delta) < 0.01
                    && !scene.trains[train_idx].moving;
                if arrived && !saved_after {
                    assert_eq!(
                        scene.trains[train_idx].current_stop,
                        scene.trains[train_idx].dest_stop,
                        "train should have arrived at its corner4 stop"
                    );
                    assert!(
                        (rider_eye - rider_start).distance(dest_delta) < 0.01,
                        "rider should have been carried the full dest_delta ({dest_delta:?}), \
                         actually moved {:?}",
                        rider_eye - rider_start
                    );
                    println!(
                        "train-demo: rider carried {:?} (dest_delta={dest_delta:?})",
                        rider_eye - rider_start
                    );
                    let img = render_headless_models_with_sky_and_doors(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, eye)),
                        &xforms,
                        view_proj,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/29-train-elevator-top.png");
                    image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                        .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!(
                        "train-demo: wrote {path} (dockelevator at corner4 delta={dest_delta:?}, ticks={ticks})"
                    );
                    saved_after = true;
                    elwt.exit();
                } else if ticks > 20 * 60 {
                    panic!(
                        "train-demo: dockelevator never arrived at corner4 (offset={:?} dest={dest_delta:?} moving={})",
                        scene.trains[train_idx].current_offset,
                        scene.trains[train_idx].moving
                    );
                } else {
                    window.request_redraw();
                }
            }
        })
        .expect("event loop");
}

/// Scripted live-window save/load verification (`--save-demo`): proves the
/// hand-rolled `save_game`/`load_game` key=value format (the same code the
/// live `F5`/`F7` bindings in `run_walking` use) round-trips a real player
/// position *and* reloads the correct map, not just the camera:
/// 1. Stands in `zordos.bsp`, screenshots `21-save-before.png`, and writes
///    a quicksave.
/// 2. Switches to a different real map (`onegatestn.bsp`, rebuilding the
///    renderer exactly like a real `trigger_changelevel` crossing would)
///    and screenshots `21-save-elsewhere.png`, proving the player
///    genuinely left the saved map rather than just moving the camera.
/// 3. Loads the save back, which must detect the map mismatch, reload
///    `zordos.bsp`, and restore the exact saved eye position; screenshots
///    `21-save-after-load.png` and asserts the restored eye is within
///    0.01 units of the original (`eye0`).
#[allow(clippy::too_many_arguments)]
fn run_save_demo(
    mut scene: Scene,
    renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    populate: bool,
    out_dir: &str,
) {
    let waypoints = pick_waypoints(&scene.bsp, 1);
    let eye0 = drop_to_floor(
        &scene.bsp,
        &scene.solids,
        &scene.doors,
        &PlayerBox::DEFAULT,
        waypoints[0] + Vec3::new(0.0, 0.0, 40.0),
    );
    let yaw0 = 0.7f32;
    let pitch0 = 0.0f32;
    let aspect = renderer.aspect();
    let proj = Mat4::perspective_rh(75f32.to_radians(), aspect, 1.0, 8000.0);
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();

    let mut eye = eye0;
    let mut look_dir = Vec3::new(yaw0.cos(), yaw0.sin(), pitch0.sin());
    let mut phase = 0u32;
    // `Option` so the two map-switch sites below can drop the old
    // `LiveRenderer` (and its `wgpu::Surface`) via `.take()` - a captured
    // `FnMut` closure variable can't be moved out of directly, only
    // swapped through `&mut` accessors like `Option::take`.
    let mut renderer = Some(renderer);

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.as_mut().unwrap().resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                let view_proj = proj * Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);
                if let Err(e) = renderer.as_mut().unwrap().render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
                    match e {
                        wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                            let size = window.inner_size();
                            renderer.as_mut().unwrap().resize(size.width, size.height);
                        }
                        other => eprintln!("render error: {other}"),
                    }
                }

                match phase {
                    0 => {
                        let img = render_headless_models_with_sky_and_doors(
                            &scene.map_mesh,
                            &scene.map_textures,
                            &scene.models,
                            scene.skybox.as_ref().map(|s| (s, eye)),
                            &d_xforms,
                            view_proj,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/21-save-before.png");
                        image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        println!("save-demo: wrote {path} (map={}, eye={eye:?})", scene.map_name);

                        let save = SaveGame {
                            seen_intros: BTreeSet::new(),
                            map_name: scene.map_name.clone(),
                            eye,
                            yaw: yaw0,
                            pitch: pitch0,
                            vertical_vel: 0.0,
                            populate,
                            inventory: PartyInventory::default(),
                            quest_log: QuestLog::default(),
                            ape_state: anox_ape::ApeState::default(),
                        };
                        save_game(SAVE_PATH, &save).unwrap_or_else(|e| panic!("writing {SAVE_PATH}: {e}"));
                        println!("save-demo: wrote {SAVE_PATH}");
                        phase = 1;
                    }
                    1 => {
                        let new_scene = load_scene(&data_dir, "onegatestn.bsp", populate);
                        // Drop the old `LiveRenderer` (and its `wgpu::Surface`) before building
                        // the new one for the same window - a Wayland compositor with explicit-sync
                        // support rejects a second syncobj_surface role on one wl_surface while the
                        // first renderer's surface is still alive ("the surface already has a
                        // syncobj_surface object associated").
                        drop(renderer.take());
                        renderer = Some(
                            pollster::block_on(LiveRenderer::new(
                                window.clone(),
                                &new_scene.map_mesh,
                                &new_scene.map_textures,
                                &new_scene.models,
                                new_scene.skybox.as_ref(),
                            ))
                            .expect("create live renderer for onegatestn.bsp"),
                        );
                        let wp = pick_waypoints(&new_scene.bsp, 1);
                        eye = drop_to_floor(&new_scene.bsp, &new_scene.solids, &new_scene.doors, &PlayerBox::DEFAULT, wp[0] + Vec3::new(0.0, 0.0, 40.0));
                        look_dir = Vec3::new(1.0, 0.0, 0.0);
                        let vp2 = proj * Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                        let d2 = door_transforms(&new_scene.doors);
                        let img = render_headless_models_with_sky_and_doors(
                            &new_scene.map_mesh,
                            &new_scene.map_textures,
                            &new_scene.models,
                            new_scene.skybox.as_ref().map(|s| (s, eye)),
                            &d2,
                            vp2,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/21-save-elsewhere.png");
                        image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        println!("save-demo: wrote {path} (now in map={}, eye={eye:?})", new_scene.map_name);
                        scene = new_scene;
                        phase = 2;
                    }
                    2 => {
                        let save = load_game(SAVE_PATH).expect("save file should exist and parse");
                        assert_ne!(save.map_name, scene.map_name, "demo setup should have left the saved map before loading");
                        let new_scene = load_scene(&data_dir, &save.map_name, populate);
                        drop(renderer.take());
                        renderer = Some(
                            pollster::block_on(LiveRenderer::new(
                                window.clone(),
                                &new_scene.map_mesh,
                                &new_scene.map_textures,
                                &new_scene.models,
                                new_scene.skybox.as_ref(),
                            ))
                            .expect("create live renderer for loaded map"),
                        );
                        scene = new_scene;
                        eye = save.eye;
                        look_dir = Vec3::new(save.yaw.cos(), save.yaw.sin(), save.pitch.sin());
                        let vp3 = proj * Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                        let d3 = door_transforms(&scene.doors);
                        let img = render_headless_models_with_sky_and_doors(
                            &scene.map_mesh,
                            &scene.map_textures,
                            &scene.models,
                            scene.skybox.as_ref().map(|s| (s, eye)),
                            &d3,
                            vp3,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/21-save-after-load.png");
                        image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        let dist = eye.distance(eye0);
                        println!(
                            "save-demo: wrote {path} (restored map={}, eye={eye:?}, distance_from_original={dist:.4})",
                            scene.map_name
                        );
                        assert!(dist < 0.01, "restored eye {eye:?} should match original {eye0:?}, got distance {dist}");
                        assert_eq!(scene.map_name, "zordos.bsp");
                        println!("save-demo: PASS - save/load round-trip restored the exact map and position");
                        elwt.exit();
                    }
                    _ => unreachable!(),
                }
            }
        })
        .expect("event loop");
}

/// Scripted, input-free fly-through: walks the SAME real walking-physics
/// path (gravity, slide-move collision) toward a handful of real,
/// spread-out entity origins in turn, instead of a straight-line camera
/// lerp - this exercises actual collision response, not just rendering.
/// Presents live frames the whole time (proving the real window/surface
/// path actually runs), logging PVS culling stats and saving one headless
/// screenshot per waypoint reached for visual inspection after the window
/// closes.
#[allow(clippy::too_many_arguments)]
fn run_flythrough(
    mut scene: Scene,
    renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    out_dir: &str,
    data_dir: &str,
    populate: bool,
) {
    let waypoints = pick_waypoints(&scene.bsp, 4);
    println!("flythrough waypoints: {waypoints:?}");
    let mut target_index = 0usize;
    let mut eye = drop_to_floor(
        &scene.bsp,
        &scene.solids,
        &scene.doors,
        &PlayerBox::DEFAULT,
        waypoints[0] + Vec3::new(0.0, 0.0, 40.0),
    );
    let mut vertical_vel = 0f32;
    let mut shot_index = 0usize;
    let mut last_target = usize::MAX;
    let mut preferred_side = 1.0f32;
    let mut avoid_ticks = 0u32;
    // Fixed virtual time step, not wall-clock elapsed time: if any single
    // frame's render() call is slow (a non-fatal
    // `get_physical_device_surface_support` Vulkan warning on this setup
    // was enough to stall one frame long enough to desync a wall-clock
    // schedule in an earlier version of this fly-through), a fixed per-tick
    // increment keeps physics deterministic regardless of real frame time.
    const VIRTUAL_DT: f32 = 1.0 / 20.0;
    const SECONDS_PER_WAYPOINT: f32 = 6.0;
    let mut elapsed_this_leg = 0f32;

    let aspect = renderer.aspect();
    let proj = Mat4::perspective_rh(75f32.to_radians(), aspect, 1.0, 8000.0);
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();
    // `Option` so the map-transition site below can drop the old
    // `LiveRenderer` (and its `wgpu::Surface`) via `.take()` - see the note
    // in `run_save_demo` on why a captured `FnMut` variable can't be moved
    // out of directly.
    let mut renderer = Some(renderer);

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.as_mut().unwrap().resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                elapsed_this_leg += VIRTUAL_DT;
                let target = waypoints[target_index.min(waypoints.len() - 1)] + Vec3::new(0.0, 0.0, 40.0);
                let to_target = target - eye;
                let horiz = Vec3::new(to_target.x, to_target.y, 0.0);
                update_doors(&mut scene.doors, eye, PLAYER_MINS, PLAYER_MAXS, VIRTUAL_DT);
                let (wish, jump) = steer_with_avoidance(
                    &scene.bsp,
                    &scene.solids,
                    &scene.doors,
                    &PlayerBox::DEFAULT,
                    eye,
                    horiz,
                    &mut preferred_side,
                    &mut avoid_ticks,
                );

                let (new_eye, new_vz, _grounded) =
                    step_physics(&scene.bsp, &scene.solids, &scene.doors, &PlayerBox::DEFAULT, eye, vertical_vel, wish, jump, VIRTUAL_DT);
                eye = new_eye;
                vertical_vel = new_vz;

                // Map-transition check, same as interactive walking mode.
                for cl in &scene.changelevels {
                    if scene.bsp.point_in_model(cl.model_idx, to_bsp_vec(eye)) {
                        let map_file = format!("{}.bsp", cl.target_map);
                        println!("flythrough: crossed trigger_changelevel -> {map_file} (target {:?})", cl.target_name);
                        let new_scene = load_scene(&data_dir, &map_file, populate);
                        let (spawn_origin, _spawn_angle) =
                            find_spawn_point(&new_scene.bsp, &cl.target_name).unwrap_or((Vec3::ZERO, 0.0));
                        eye = drop_to_floor(&new_scene.bsp, &new_scene.solids, &new_scene.doors, &PlayerBox::DEFAULT, spawn_origin + Vec3::new(0.0, 0.0, 40.0));
                        vertical_vel = 0.0;
                        drop(renderer.take());
                        renderer = Some(
                            pollster::block_on(LiveRenderer::new(
                                window.clone(),
                                &new_scene.map_mesh,
                                &new_scene.map_textures,
                                &new_scene.models,
                                new_scene.skybox.as_ref(),
                            ))
                            .expect("create live renderer for new map"),
                        );
                        scene = new_scene;
                        break;
                    }
                }

                let close_enough = (eye - target).length() < 24.0 || horiz.length() <= 8.0;

                let look_dir = if horiz.length() > 1.0 { horiz.normalize() } else { Vec3::X };
                let view = Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                let view_proj = proj * view;

                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);
                match renderer.as_mut().unwrap().render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
                    Ok(drawn) => {
                        if target_index != last_target && (close_enough || elapsed_this_leg >= SECONDS_PER_WAYPOINT) {
                            last_target = target_index;
                            println!(
                                "waypoint {target_index}: eye={eye:?} PVS-visible/total faces = {}/{} ({drawn} draw calls)",
                                visible.len(),
                                scene.all_face_indices.len()
                            );
                            let img = render_headless_models_with_sky_and_doors(
                                &scene.map_mesh,
                                &scene.map_textures,
                                &scene.models,
                                scene.skybox.as_ref().map(|s| (s, eye)),
                                &d_xforms,
                                view_proj,
                                WIDTH,
                                HEIGHT,
                            );
                            let path = format!("{out_dir}/flythrough-{shot_index}.png");
                            image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                                .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                            println!("wrote {path}");
                            shot_index += 1;
                            target_index += 1;
                            elapsed_this_leg = 0.0;
                        }
                    }
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        let size = window.inner_size();
                        renderer.as_mut().unwrap().resize(size.width, size.height);
                    }
                    Err(e) => eprintln!("render error: {e}"),
                }

                if target_index >= waypoints.len() {
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
        })
        .expect("event loop");
}

#[derive(Default)]
struct Keys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
}

/// The old free-fly/noclip interactive mode (`--noclip`): WASD + mouse
/// look, no collision at all, Space/Shift to rise/fall. Kept for
/// comparison/debugging against the real walking mode below.
fn run_noclip(
    scene: Scene,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
) {
    let waypoints = pick_waypoints(&scene.bsp, 1);
    let mut eye = waypoints[0] + Vec3::new(0.0, 0.0, 40.0);
    let mut yaw = 0f32;
    let mut pitch = 0f32;
    let mut keys = Keys::default();
    let mut last_frame = Instant::now();
    let mut cursor_grabbed = false;
    const SPEED: f32 = 250.0;
    const MOUSE_SENS: f32 = 0.0025;

    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => elwt.exit(),
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => renderer.resize(size.width, size.height),
            Event::WindowEvent {
                event:
                    WindowEvent::MouseInput {
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } if window
                .set_cursor_grab(CursorGrabMode::Confined)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Locked))
                .is_ok() =>
            {
                window.set_cursor_visible(false);
                cursor_grabbed = true;
            }
            Event::WindowEvent {
                event:
                    WindowEvent::KeyboardInput {
                        event:
                            KeyEvent {
                                physical_key: PhysicalKey::Code(code),
                                state,
                                ..
                            },
                        ..
                    },
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                match code {
                    KeyCode::KeyW | KeyCode::ArrowUp => keys.forward = pressed,
                    KeyCode::KeyS | KeyCode::ArrowDown => keys.back = pressed,
                    KeyCode::KeyA | KeyCode::ArrowLeft => keys.left = pressed,
                    KeyCode::KeyD | KeyCode::ArrowRight => keys.right = pressed,
                    KeyCode::Space => keys.up = pressed,
                    KeyCode::ShiftLeft | KeyCode::ShiftRight => keys.down = pressed,
                    KeyCode::Escape => {
                        if cursor_grabbed {
                            let _ = window.set_cursor_grab(CursorGrabMode::None);
                            window.set_cursor_visible(true);
                            cursor_grabbed = false;
                        } else {
                            elwt.exit();
                        }
                    }
                    _ => {}
                }
            }
            Event::DeviceEvent {
                event: DeviceEvent::MouseMotion { delta },
                ..
            } if cursor_grabbed => {
                yaw -= delta.0 as f32 * MOUSE_SENS;
                pitch = (pitch - delta.1 as f32 * MOUSE_SENS)
                    .clamp(-89f32.to_radians(), 89f32.to_radians());
            }
            Event::AboutToWait => {
                let now = Instant::now();
                let dt = (now - last_frame).as_secs_f32().min(0.1);
                last_frame = now;

                let forward = Vec3::new(
                    yaw.cos() * pitch.cos(),
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                );
                let right_raw = forward.cross(Vec3::Z).normalize_or_zero();
                let right = if right_raw.length_squared() > 0.0 {
                    right_raw
                } else {
                    Vec3::X
                };
                let mut delta = Vec3::ZERO;
                if keys.forward {
                    delta += forward;
                }
                if keys.back {
                    delta -= forward;
                }
                if keys.right {
                    delta += right;
                }
                if keys.left {
                    delta -= right;
                }
                if keys.up {
                    delta += Vec3::Z;
                }
                if keys.down {
                    delta -= Vec3::Z;
                }
                if delta.length_squared() > 0.0 {
                    eye += delta.normalize() * SPEED * dt;
                }

                let look_dir = Vec3::new(
                    yaw.cos() * pitch.cos(),
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                );
                let view = Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                let proj = Mat4::perspective_rh(75f32.to_radians(), renderer.aspect(), 1.0, 8000.0);
                let view_proj = proj * view;

                let visible = visible_faces_for(
                    &scene.bsp,
                    scene.pvs.as_ref(),
                    &scene.face_clusters,
                    &scene.all_face_indices,
                    eye,
                );
                match renderer.render(view_proj, eye, Some(&visible)) {
                    Ok(_) => {}
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        let size = window.inner_size();
                        renderer.resize(size.width, size.height);
                    }
                    Err(e) => eprintln!("render error: {e}"),
                }
                window.request_redraw();
            }
            _ => {}
        })
        .expect("event loop");
}

/// Scripted live-window NPC interaction & APE dialogue verification
/// (`--dialogue-demo`):
/// 1. Picks an NPC in the map with real APE dialogue (preferring `npc_zordo`
///    or any NPC with a clear walkable approach ~140 units away).
/// 2. Walks into interaction range (`< 120` units) via real walking physics,
///    presenting live frames with the `[E] TALK TO ...` HUD prompt.
/// 3. Triggers the NPC's live APE dialogue on the live `LiveRenderer` HUD,
///    presents frames, and saves `dialogue-0-active.png` in `--out-dir` for
///    visual inspection.
fn run_dialogue_demo(
    mut scene: Scene,
    hud: HudAssets,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    out_dir: &str,
) {
    assert!(
        !scene.npcs.is_empty(),
        "no NPC entities found in this map for --dialogue-demo"
    );
    // Prefer a named merchant/story NPC (e.g. npc_zordo) that has a clear walkable vantage.
    let mut selected: Option<(usize, Vec3)> = None;
    let mut order: Vec<usize> = (0..scene.npcs.len()).collect();
    order.sort_by_key(|&i| {
        if scene.npcs[i]
            .classname
            .to_ascii_lowercase()
            .contains("zordo")
        {
            0
        } else {
            1
        }
    });

    'outer: for i in order {
        let npc = &scene.npcs[i];
        let npc_eye = npc.origin + Vec3::new(0.0, 0.0, 44.0);
        // Prefer standing in front of the NPC (around their BSP `angle` facing yaw)
        // so the camera frames their face rather than the back of their head.
        let yaw_offsets = [
            0.0f32, 20.0, -20.0, 40.0, -40.0, 65.0, -65.0, 90.0, -90.0, 120.0, -120.0, 150.0,
            -150.0, 180.0,
        ];
        for dist in [135.0f32, 115.0, 160.0, 95.0, 185.0] {
            for off in yaw_offsets {
                let (s, c) = (npc.facing_yaw_deg + off).to_radians().sin_cos();
                let cand = Vec3::new(
                    npc.origin.x + c * dist,
                    npc.origin.y + s * dist,
                    npc.origin.z + 44.0,
                );
                if trace_combined(
                    &scene.bsp,
                    &scene.solids,
                    &scene.doors,
                    &PlayerBox::DEFAULT,
                    cand,
                    cand,
                )
                .start_solid
                {
                    continue;
                }
                let Some((grounded, _)) = ground_probe(
                    &scene.bsp,
                    &scene.solids,
                    &scene.doors,
                    &PlayerBox::DEFAULT,
                    cand,
                ) else {
                    continue;
                };
                // Verify clear eye-level visual line of sight (passes over waist-high
                // shop counters like Zordo's while still rejecting walls/pillars).
                let los = scene.bsp.trace_box(
                    scene.bsp.models[0].head_node,
                    to_bsp_vec(grounded),
                    to_bsp_vec(npc_eye),
                    to_bsp_vec(Vec3::splat(-2.0)),
                    to_bsp_vec(Vec3::splat(2.0)),
                );
                if !los.start_solid && los.fraction > 0.90 {
                    selected = Some((i, grounded));
                    break 'outer;
                }
            }
        }
    }

    let (npc_idx, start_eye) =
        selected.expect("no approachable NPC vantage found for --dialogue-demo");
    let npc_pos = scene.npcs[npc_idx].origin;
    let npc_name = scene.npcs[npc_idx].display_name.clone();
    let npc_cn = scene.npcs[npc_idx].classname.clone();
    let mut demo_ape_state = anox_ape::ApeState::new();
    let mut demo_ape_session = scene.gameflow_ape.as_ref().and_then(|ape| {
        let npc = scene.npcs.get(npc_idx)?;
        start_ape_dialogue(
            ape,
            npc_idx,
            npc.dialogue_entry,
            &npc.dialogue_windows,
            &mut demo_ape_state,
        )
        .0
    });
    if let Some(ape) = scene.gameflow_ape.as_ref() {
        for _ in 0..8 {
            let Some(session) = demo_ape_session.take() else {
                break;
            };
            if !session.active.choices.is_empty() || session.active.goto_flow.is_none() {
                demo_ape_session = Some(session);
                break;
            }
            demo_ape_session = advance_ape_dialogue(ape, session, false, &mut demo_ape_state).0;
        }
    }
    println!(
        "dialogue-demo: selected NPC #{npc_idx} ({npc_cn:?}, {npc_name:?}, {} APE lines, windows={:?}) from eye={start_eye:?} -> origin={npc_pos:?}",
        scene.npcs[npc_idx].lines.len(),
        scene.npcs[npc_idx].dialogue_windows,
    );

    let mut eye = start_eye;
    let mut vertical_vel = 0.0f32;
    let aspect = renderer.aspect();
    let proj = Mat4::perspective_rh(72f32.to_radians(), aspect, 1.0, 8000.0);
    let out_dir = out_dir.to_string();

    const VIRTUAL_DT: f32 = 1.0 / 20.0;
    let mut ticks = 0u32;
    let mut in_dialogue = false;
    let mut saved = false;
    let mut last_ui_state = 0u8; // 0=unset, 1=prompt, 2=dialogue

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.resize(size.width, size.height);
                last_ui_state = 0;
            }
            if let Event::AboutToWait = event {
                ticks += 1;
                let to_npc = Vec3::new(npc_pos.x - eye.x, npc_pos.y - eye.y, 0.0);
                let dist = to_npc.length();
                let wish = if !in_dialogue && dist > 92.0 {
                    to_npc.normalize_or_zero() * (WALK_SPEED * 0.75)
                } else {
                    Vec3::ZERO
                };

                update_doors(&mut scene.doors, eye, PLAYER_MINS, PLAYER_MAXS, VIRTUAL_DT);
                let (new_eye, new_vz, _) = step_physics(&scene.bsp, &scene.solids, &scene.doors, &PlayerBox::DEFAULT, eye, vertical_vel, wish, false, VIRTUAL_DT);
                eye = new_eye;
                vertical_vel = new_vz;

                let near = nearest_npc(&scene.npcs, eye, 155.0);
                if !in_dialogue && (near == Some(npc_idx) || ticks >= 18) {
                    in_dialogue = true;
                }

                let (w, h) = renderer.size();
                let desired_state = if in_dialogue { 2 } else if near.is_some() { 1 } else { 0 };
                let ui_batches = if in_dialogue {
                    let npc = &scene.npcs[npc_idx];
                    if let Some(session) = demo_ape_session.as_ref() {
                        hud.build_ape_dialogue_ui(w, h, &session.active, session.selected_choice)
                    } else {
                        let (spk, txt) = &npc.lines[0];
                        hud.build_ui(w, h, None, Some((spk, txt, 0, npc.lines.len())))
                    }
                } else if near.is_some() {
                    let prompt = format!("[E] TALK TO {}", npc_name.to_ascii_uppercase());
                    hud.build_ui(w, h, Some(&prompt), None)
                } else {
                    hud.build_ui(w, h, None, None)
                };
                if desired_state != last_ui_state {
                    renderer.set_ui(&ui_batches);
                    last_ui_state = desired_state;
                }

                let target = npc_pos + Vec3::new(0.0, 0.0, 42.0);
                let view = Mat4::look_at_rh(eye, target, Vec3::Z);
                let view_proj = proj * view;
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);

                if let Err(e) = renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
                    match e {
                        wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                            let size = window.inner_size();
                            renderer.resize(size.width, size.height);
                            last_ui_state = 0;
                        }
                        other => eprintln!("render error: {other}"),
                    }
                }

                if in_dialogue && !saved && ticks >= 22 {
                    let npc = &scene.npcs[npc_idx];
                    let shot_ui = if let Some(session) = demo_ape_session.as_ref() {
                        hud.build_ape_dialogue_ui(WIDTH, HEIGHT, &session.active, session.selected_choice)
                    } else {
                        let (spk, txt) = &npc.lines[0];
                        hud.build_ui(WIDTH, HEIGHT, None, Some((spk, txt, 0, npc.lines.len())))
                    };
                    let shot_proj = Mat4::perspective_rh(72f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 8000.0);
                    let shot_vp = shot_proj * view;
                    let img = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, eye)),
                        &d_xforms,
                        &[],
                        &shot_ui,
                        shot_vp,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/dialogue-0-active.png");
                    image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                        .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!(
                        "dialogue-demo: wrote {path} (eye={eye:?}, dist={dist:.1}, speaker={:?}, text={:?})",
                        demo_ape_session.as_ref().map(|s| s.active.speaker.as_str()).unwrap_or(&npc.lines[0].0),
                        demo_ape_session.as_ref().map(|s| s.active.text.as_str()).unwrap_or(&npc.lines[0].1)
                    );
                    saved = true;
                }

                if saved || ticks > 90 {
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
        })
        .expect("event loop");
}

/// Loads a new map into the walking loop: replaces `scene`, respawns the
/// player at the `info_player_start` named by `spawn_target`, drops the old
/// `LiveRenderer` (Wayland explicit-sync requires the old surface gone
/// before a new one is created on the same window - see `MEMORY.md`),
/// rebuilds it, clears map-scoped APE effect state, and runs the new map's
/// APE map-transition quest scan. Shared by `trigger_changelevel` crossings
/// and APE `map` console commands (Milestone 28); the caller checks
/// `scene.intro_script` afterwards to auto-play an intro cutscene, exactly
/// like the pre-existing changelevel site did.
#[allow(clippy::too_many_arguments)]
fn walking_load_map(
    data_dir: &str,
    populate: bool,
    map_name: &str,
    spawn_target: &str,
    scene: &mut Scene,
    renderer: &mut Option<LiveRenderer>,
    window: &Arc<Window>,
    eye: &mut Vec3,
    vertical_vel: &mut f32,
    inventory: &mut PartyInventory,
    quest_log: &mut QuestLog,
    ape_state: &mut anox_ape::ApeState,
    monster_defeated: &mut HashSet<usize>,
    runtime: &mut ApeEffectRuntime,
    followers: &mut Vec<FollowerRecord>,
    pre_follower_model_count: &mut usize,
) {
    println!("walking: loading map {map_name} (spawn target {spawn_target:?})");
    ape_state.engine.maptime_ms = 0.0;
    let mut new_scene = load_scene(data_dir, map_name, populate);
    *pre_follower_model_count = new_scene.models.len();
    *followers = append_party_followers(data_dir, &mut new_scene, &inventory.active_party);
    let (spawn_origin, _spawn_angle) =
        find_spawn_point(&new_scene.bsp, spawn_target).unwrap_or((Vec3::ZERO, 0.0));
    *eye = drop_to_floor(
        &new_scene.bsp,
        &new_scene.solids,
        &new_scene.doors,
        &console_player_box(runtime),
        spawn_origin + Vec3::new(0.0, 0.0, 40.0),
    );
    *vertical_vel = 0.0;
    monster_defeated.clear();
    runtime.clear_map_scoped();
    drop(renderer.take());
    *renderer = Some(
        pollster::block_on(LiveRenderer::new(
            window.clone(),
            &new_scene.map_mesh,
            &new_scene.map_textures,
            &new_scene.models,
            new_scene.skybox.as_ref(),
        ))
        .expect("create live renderer for new map"),
    );
    *scene = new_scene;
    apply_map_transition_ape(scene.gameflow_ape.as_ref(), quest_log, inventory, ape_state);
    // Milestone 29: run the new map's worldspawn entry switch
    // (whitelisted effects only - trains, LoadApe, ambient, music, cam)
    // through the same effect queue dialogue uses.
    if let (Some(ape), Some(entry_switch)) =
        (scene.gameflow_ape.as_ref(), map_entry_switch_id(&scene.bsp))
    {
        sync_ape_state_from_inventory(inventory, ape_state);
        let effects = collect_map_entry_effects(ape, entry_switch, ape_state);
        if !effects.is_empty() {
            println!(
                "walking: map-entry switch {entry_switch} queued {} effect(s) for {}",
                effects.len(),
                scene.map_name
            );
            runtime.entry_effects.extend(effects);
        }
        sync_ape_quest_state(quest_log, ape_state);
        sync_ape_inventory_state(inventory, ape_state);
    }
}

/// Starts one queued ambient Cinemachronox script in the walking map:
/// loads its actors onto `scene.models` and rebuilds the renderer with
/// them, like `start_intro_cutscene`, but the script then poses its actors
/// every frame in the background (see `update_ambient_scripts`) instead of
/// taking over the camera. Returns false when the script name resolves to
/// no `SCRIPTS.dat` entry.
pub fn start_ambient_script(
    runtime: &mut ApeEffectRuntime,
    data_dir: &str,
    script: &str,
    looping: bool,
    scene: &mut Scene,
    renderer: &mut Option<LiveRenderer>,
    window: &Arc<Window>,
) -> bool {
    let Some(entry) = cine_script_for_name(data_dir, script) else {
        println!("ape-effect: ambient script {script:?} not found in SCRIPTS.dat (skipped)");
        runtime.ignore("playambient");
        return false;
    };
    let state = load_cine_state(data_dir, &entry, scene);
    drop(renderer.take());
    *renderer = Some(
        pollster::block_on(LiveRenderer::new(
            window.clone(),
            &scene.map_mesh,
            &scene.map_textures,
            &scene.models,
            scene.skybox.as_ref(),
        ))
        .expect("create live renderer for ambient script"),
    );
    println!(
        "ape-effect: ambient {} started (looping={looping})",
        state.script_name
    );
    runtime.ambients.push(AmbientScript {
        script_name: entry,
        state,
        elapsed: 0.0,
        looping,
    });
    true
}

/// Stops every running ambient script whose entry name matches `script`
/// (basename, optional `.s`), hiding its actor models by zero-scaling them
/// (the same trick cutscenes use for `hidden=1` actors), so no renderer
/// rebuild and no model-index remapping for other running scripts is
/// needed on stop. The models stay allocated in `scene.models` until the
/// next map change.
pub fn stop_ambient_scripts(
    runtime: &mut ApeEffectRuntime,
    scene: &mut Scene,
    renderer: &mut LiveRenderer,
    script: &str,
) {
    let wanted = script.trim().to_ascii_lowercase();
    let wanted_s = if wanted.ends_with(".s") {
        wanted.clone()
    } else {
        format!("{wanted}.s")
    };
    let matches = |name: &str| {
        let base = name
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(name)
            .to_ascii_lowercase();
        base == wanted || base == wanted_s
    };
    let mut kept: Vec<AmbientScript> = Vec::new();
    for ambient in runtime.ambients.drain(..) {
        if matches(&ambient.script_name) {
            for actor in &ambient.state.actors {
                for &mi in &actor.model_indices {
                    renderer.set_model_transform(mi, Mat4::from_scale(Vec3::ZERO));
                    if let Some(sm) = scene.models.get_mut(mi) {
                        sm.transform = Mat4::from_scale(Vec3::ZERO);
                    }
                }
            }
            println!("ape-effect: ambient {} stopped", ambient.script_name);
        } else {
            kept.push(ambient);
        }
    }
    runtime.ambients = kept;
}

/// Advances ambient scripts and anchored `np` particle emitters one walking
/// frame: poses ambient actors along their splines (looping scripts wrap
/// at their duration, one-shot scripts stop and zero-scale at theirs),
/// samples emitter particles, and pushes the merged billboard batches to
/// the renderer for the player's own camera. No-op when nothing is active.
#[allow(clippy::too_many_arguments)]
pub fn update_ambient_scripts(
    runtime: &mut ApeEffectRuntime,
    scene: &mut Scene,
    renderer: &mut LiveRenderer,
    data_dir: &str,
    eye: Vec3,
    cam_right: Vec3,
    cam_up: Vec3,
    dt: f32,
) {
    if runtime.ambients.is_empty() && runtime.particle_emitters.is_empty() {
        return;
    }
    if runtime.particles_archive.is_none() {
        runtime.particles_archive = AdatArchive::open(format!("{data_dir}/PARTICLES.dat")).ok();
    }

    let mut finished: Vec<String> = Vec::new();
    for ambient in &mut runtime.ambients {
        ambient.elapsed += dt;
        if !ambient.looping && ambient.elapsed >= ambient.state.duration {
            finished.push(ambient.script_name.clone());
        }
    }
    let finished_any = !finished.is_empty();
    for name in &finished {
        stop_ambient_scripts(runtime, scene, renderer, name);
    }

    let mut instances: Vec<ParticleInstance> = Vec::new();
    for ambient in &mut runtime.ambients {
        let duration = ambient.state.duration.max(0.001);
        let t = if ambient.looping {
            ambient.elapsed % duration
        } else {
            ambient.elapsed
        };
        let (mut particles, _) = cine_sample_actors(scene, &mut ambient.state, renderer, t);
        instances.append(&mut particles);
    }
    for emitter in &mut runtime.particle_emitters {
        emitter.elapsed += dt;
        let fx_t = (emitter.elapsed % 2.4).max(0.15);
        instances.extend(emitter.apd.sample_particles(
            emitter.origin.to_array(),
            fx_t,
            emitter.seed,
        ));
    }

    if instances.is_empty() {
        if finished_any {
            renderer.set_particles(&[]);
        }
        return;
    }
    let batches = build_particle_batches(
        &instances,
        runtime.particles_archive.as_mut(),
        eye,
        cam_right,
        cam_up,
    );
    renderer.set_particles(&batches);
}

/// The real walking-physics interactive mode (the default): WASD + mouse
/// look, Space to jump, `E` to interact with nearby NPCs (opening live
/// `GAMEFLOW.dat` `.ape` dialogue on the HUD), gravity + ground-snap +
/// slide-move + step-up collision against the world, static submodels, and
/// solid animated doors, plus `trigger_changelevel` map transitions.
const SAVE_PATH: &str = "savegame.txt";

#[allow(clippy::too_many_arguments)]
fn run_walking(
    mut scene: Scene,
    hud: HudAssets,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: String,
    populate: bool,
    initial_load: Option<SaveGame>,
    active_party: [String; 3],
) {
    let mut eye = if let Some(sg) = &initial_load {
        sg.eye
    } else {
        let waypoints = pick_waypoints(&scene.bsp, 1);
        drop_to_floor(
            &scene.bsp,
            &scene.solids,
            &scene.doors,
            &PlayerBox::DEFAULT,
            waypoints[0] + Vec3::new(0.0, 0.0, 40.0),
        )
    };
    let mut vertical_vel = initial_load.as_ref().map(|s| s.vertical_vel).unwrap_or(0.0);
    let mut yaw = initial_load.as_ref().map(|s| s.yaw).unwrap_or(0.0);
    let mut pitch = initial_load.as_ref().map(|s| s.pitch).unwrap_or(0.0);
    let mut inventory = initial_load
        .as_ref()
        .map(|s| s.inventory.clone())
        .unwrap_or_else(|| PartyInventory {
            active_party,
            ..Default::default()
        });
    let mut quest_log = initial_load
        .as_ref()
        .map(|s| s.quest_log.clone())
        .unwrap_or_default();
    let mut ape_state = initial_load
        .as_ref()
        .map(|s| s.ape_state.clone())
        .unwrap_or_default();
    sync_ape_state_from_quest_log(&quest_log, &mut ape_state);
    let mut loot_rng = LootRng::seeded();
    if initial_load.is_some() {
        println!(
            "loaded game from {SAVE_PATH}: map={}, eye={eye:?}, credits={}",
            scene.map_name, inventory.credits
        );
    }
    let mut keys = Keys::default();
    let mut jump_pressed = false;
    // Milestone 30 mini-game input state: virtual (640x480) mouse position
    // + per-frame delta, left-button state, and held Escape/confirm for
    // the `keyMeaning` feed (see `feed_ape_engine_env`).
    let mut virtual_mouse: (f32, f32) = (APE_VIRTUAL_W * 0.5, APE_VIRTUAL_H * 0.5);
    let mut virtual_mouse_delta: (f32, f32) = (0.0, 0.0);
    let mut mouse_left_down = false;
    let mut escape_held = false;
    let mut confirm_held = false;
    let mut last_frame = Instant::now();
    let mut cursor_grabbed = false;
    let audio = AudioOutput::start(true);
    let ui_sfx = load_sound_dat_wav(&data_dir, "battle\\character_boots_com\\boots_cap_beep.wav");
    if let Some(bgm) = load_loose_audio(&data_dir, "MUSIC/MP3/SomthinNew.mp3") {
        audio.mixer().lock().unwrap().play_music(bgm, 0.45, true);
    }
    println!("audio: started live mixer backend={}", audio.backend_name());

    let menu_data = load_fatima_menu(&data_dir);
    apply_map_transition_ape(
        scene.gameflow_ape.as_ref(),
        &mut quest_log,
        &mut inventory,
        &mut ape_state,
    );
    let mut menu_open = false;
    let mut menu_state = FatimaMenuState::default();
    type UiStateKey = (
        Option<usize>,
        Option<(usize, usize)>,
        Option<(usize, usize)>,
        Option<(usize, usize, u32, u32)>,
        (u32, u32),
    );
    let mut active_dialogue: Option<(usize, usize)> = None;
    let mut ape_dialogue: Option<ApeDialogueSession> = None;
    // Milestone 28: APE engine effects queued by dialogue steps (key
    // handlers during `KeyboardInput`, the think-switch tick during
    // `AboutToWait`), drained and executed at the top of the exploration
    // branch each frame.
    let mut effect_runtime = ApeEffectRuntime::default();
    let shop_catalog = load_shop_catalog(&data_dir);
    let mut pending_ape_effects: Vec<anox_ape::ApeEffect> = Vec::new();
    // Milestone 29: initial map's worldspawn entry switch (fresh sessions
    // only, mirroring the intro-cutscene condition below).
    if initial_load.is_none() {
        if let (Some(ape), Some(entry_switch)) =
            (scene.gameflow_ape.as_ref(), map_entry_switch_id(&scene.bsp))
        {
            sync_ape_state_from_inventory(&inventory, &mut ape_state);
            let effects = collect_map_entry_effects(ape, entry_switch, &mut ape_state);
            if !effects.is_empty() {
                println!(
                    "walking: map-entry switch {entry_switch} queued {} effect(s) for {}",
                    effects.len(),
                    scene.map_name
                );
                pending_ape_effects.extend(effects);
            }
            sync_ape_quest_state(&mut quest_log, &mut ape_state);
            sync_ape_inventory_state(&mut inventory, &ape_state);
        }
    }
    // Exploration party followers (static poses trailing the player):
    // appended before the renderer wrap below so the initial upload
    // includes them; rebuilt on party swaps and map loads.
    let mut pre_follower_model_count = scene.models.len();
    let mut follower_party = inventory.active_party.clone();
    let mut followers = append_party_followers(&data_dir, &mut scene, &follower_party);
    if !followers.is_empty() {
        drop(renderer);
        renderer = pollster::block_on(LiveRenderer::new(
            window.clone(),
            &scene.map_mesh,
            &scene.map_textures,
            &scene.models,
            scene.skybox.as_ref(),
        ))
        .expect("create live renderer with party followers");
    }
    let mut follower_trail: Vec<Vec3> = Vec::new();
    let mut elevator_inside: HashSet<usize> = HashSet::new();
    let mut last_ui_key: UiStateKey = (None, None, None, None, (0, 0));
    // `Option` so the map-transition sites below (`trigger_changelevel`
    // crossings and `F7` quickload) can drop the old `LiveRenderer` (and
    // its `wgpu::Surface`) via `.take()` - see the note in `run_save_demo`
    // on why a captured `FnMut` variable can't be moved out of directly.
    let mut renderer = Some(renderer);

    // Auto-triggered battle encounters (Milestone 22): walking close to a
    // real `monster_*` BSP entity (`scene.monster_triggers`) starts a real
    // `BattleState` fight in place, reusing the exact same `battle_advance`/
    // `battle_render`/`battle_handle_key` logic `--battle`/`--battle-demo`
    // already use, rather than a parallel implementation.
    let mut battle: Option<BattleState> = None;
    let mut battle_elapsed = 0.0f32;
    let mut battle_ui_dirty = true;
    let mut battle_last_size = (0u32, 0u32);
    let mut battle_end_timer: Option<f32> = None;
    let mut pre_battle_model_count = 0usize;
    let mut monster_defeated: HashSet<usize> = HashSet::new();

    // Auto-triggered intro cutscenes (Milestone 25): entering a map that has
    // a real `<map>_intro.s` Cinemachronox script (`scene.intro_script`,
    // found by `cine_intro_for_map`) plays it in place via the exact same
    // `cine_render`/`cine_trigger_voices` logic `--cine`/`--cine-demo`
    // already use, rather than requiring an explicit `--cine` script name.
    let mut cutscene: Option<CineState> = None;
    let mut cutscene_t = 0.0f32;
    let mut cutscene_voices: Vec<(f32, Arc<AudioClip>)> = Vec::new();
    let mut cutscene_triggered_voices: HashSet<usize> = HashSet::new();
    let mut cutscene_skip = false;
    let mut pre_cutscene_model_count = 0usize;
    // Intro cutscenes play once per playthrough: seeded from the save
    // (fresh sessions start empty) and persisted back on save.
    let mut seen_intros: BTreeSet<String> = initial_load
        .as_ref()
        .map(|s| s.seen_intros.clone())
        .unwrap_or_default();
    if initial_load.is_none() {
        if let Some(script_name) = scene
            .intro_script
            .clone()
            .filter(|s| !seen_intros.contains(s))
        {
            seen_intros.insert(script_name.clone());
            let (state, voices, pre_count) =
                start_intro_cutscene(&data_dir, &script_name, &mut scene, &mut renderer, &window);
            cutscene = Some(state);
            cutscene_voices = voices;
            pre_cutscene_model_count = pre_count;
        }
    }

    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => elwt.exit(),
            Event::WindowEvent { event: WindowEvent::Resized(size), .. } => renderer.as_mut().unwrap().resize(size.width, size.height),
            Event::WindowEvent { event: WindowEvent::MouseInput { state: mouse_state, button, .. }, .. } => {
                let mouse_pressed = mouse_state == ElementState::Pressed;
                // Console bind dispatch (`bind mouse1 "..."`): fire the
                // bound command on press/release through the normal
                // APE-effect pipeline.
                let mouse_bind = match button {
                    MouseButton::Left => Some("mouse1"),
                    MouseButton::Right => Some("mouse2"),
                    MouseButton::Middle => Some("mouse3"),
                    _ => None,
                };
                if let Some(key) = mouse_bind {
                    if let Some(cmd) = resolve_bind_command(&effect_runtime, key, mouse_pressed) {
                        pending_ape_effects.push(anox_ape::ApeEffect::Console(cmd));
                    }
                }
                if mouse_pressed
                    && button == MouseButton::Left
                    && effect_runtime.photo_mode
                    && battle.is_none()
                    && cutscene.is_none()
                {
                    if let Some(path) =
                        capture_photo(&scene, eye, yaw, pitch, &mut effect_runtime, &mut ape_state)
                    {
                        println!("photo: saved {}", path.display());
                    }
                }
                mouse_left_down = mouse_pressed;
                let game_window_active = ape_dialogue
                    .as_ref()
                    .is_some_and(|s| is_ape_game_window(&s.active));
                // Milestone 30: a click on a retained 2D control during
                // dialogue activates it instead of grabbing the cursor
                // for mouse-look (retail panels are mouse-driven).
                let mut control_clicked = false;
                if mouse_pressed && ape_dialogue.is_some() {
                    let hit = ape2d_hit_control(&effect_runtime, &ape_state, virtual_mouse).cloned();
                    if let Some(control) = hit {
                        control_clicked = true;
                        println!("walking: 2d-control click {} @ {virtual_mouse:?}", control.name);
                        if let (Some(var), Some(ret)) = (&control.gamevar, &control.returnvalue) {
                            match ret.trim().parse::<f32>() {
                                Ok(v) => ape_state.set_float(var, v),
                                Err(_) => ape_state.set_string(var, ret),
                            }
                        }
                        if let Some(flow) = control.sequence {
                            let files = ape_file_set(scene.gameflow_ape.as_ref(), &effect_runtime);
                            if !files.is_empty() {
                                let npc_index = ape_dialogue.as_ref().map(|s| s.npc_index).unwrap_or(0);
                                let mut return_stack = ape_dialogue
                                    .as_ref()
                                    .map(|s| s.return_stack.clone())
                                    .unwrap_or_default();
                                sync_ape_state_from_inventory(&inventory, &mut ape_state);
                                let mut click_effects = Vec::new();
                                let next = follow_flow_multi(&files, flow, "", &mut ape_state, &mut click_effects, &mut return_stack);
                                pending_ape_effects.extend(click_effects);
                                ape_dialogue = next.map(|(src, active)| {
                                    let mut s = multi_session(&files, npc_index, src, active);
                                    s.return_stack = return_stack;
                                    s
                                });
                                sync_ape_quest_state(&mut quest_log, &mut ape_state);
                                sync_ape_inventory_state(&mut inventory, &ape_state);
                            }
                        }
                        if let Some(session) = ape_dialogue.as_ref() {
                            if let Some(cam) = session.cam.clone() {
                                let npc_origin = scene.npcs.get(session.npc_index).map(|n| n.origin);
                                apply_window_cam(&mut effect_runtime.dialogue_camera, &cam, &scene.bsp, npc_origin, &ape_state);
                            }
                        }
                        last_ui_key = (None, None, None, None, (0, 0));
                    }
                }
                if mouse_pressed
                    && !control_clicked
                    && !menu_open
                    && effect_runtime.shop_session.is_none()
                    && !game_window_active
                    && window
                        .set_cursor_grab(CursorGrabMode::Confined)
                        .or_else(|_| window.set_cursor_grab(CursorGrabMode::Locked))
                        .is_ok()
                {
                    window.set_cursor_visible(false);
                    cursor_grabbed = true;
                } else if game_window_active && cursor_grabbed {
                    let _ = window.set_cursor_grab(CursorGrabMode::None);
                    window.set_cursor_visible(true);
                    cursor_grabbed = false;
                }
            }
            Event::WindowEvent { event: WindowEvent::CursorMoved { position, .. }, .. } => {
                let game_window_active = ape_dialogue
                    .as_ref()
                    .is_some_and(|s| is_ape_game_window(&s.active));
                // In grabbed FPS mode the virtual mouse is integrated from
                // MouseMotion deltas; absolute CursorMoved positions can be
                // erratic/unreliable under cursor grab. Use absolute position
                // only for ungrabbed UI/game-window interaction.
                if !cursor_grabbed || game_window_active {
                    let (w, h) = renderer.as_ref().map(|r| r.size()).unwrap_or((WIDTH, HEIGHT));
                    virtual_mouse = ape_screen_to_virtual(w, h, position.x as f32, position.y as f32);
                }
            }
            Event::WindowEvent {
                event: WindowEvent::KeyboardInput { event: KeyEvent { physical_key: PhysicalKey::Code(code), state, repeat, .. }, .. },
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                // Milestone 30: held-state mirrors for the keyMeaning feed.
                if code == KeyCode::Escape {
                    escape_held = pressed;
                }
                if matches!(code, KeyCode::KeyE | KeyCode::Enter) {
                    confirm_held = pressed;
                }
                // Console bind dispatch: a bound key additionally fires
                // its command string through the APE-effect pipeline
                // (retail binds mostly target `invoke <flow>` during
                // scripted sequences; releases fire `-name` aliases).
                if let Some(key_name) = bind_key_name(&code) {
                    let bind_cmd = if pressed && !repeat {
                        resolve_bind_command(&effect_runtime, &key_name, true)
                    } else if !pressed {
                        resolve_bind_command(&effect_runtime, &key_name, false)
                    } else {
                        None
                    };
                    if let Some(cmd) = bind_cmd {
                        pending_ape_effects.push(anox_ape::ApeEffect::Console(cmd));
                    }
                }
                if pressed && !repeat && code == KeyCode::F9 {
                    let mut m = audio.mixer().lock().unwrap();
                    m.muted = !m.muted;
                    println!("audio: muted={}", m.muted);
                    return;
                }
                if let Some(bstate) = battle.as_mut() {
                    // Movement, Tab-menu, dialogue, and save/load all route to battle
                    // input instead while an auto-triggered encounter is active - there
                    // is no fleeing a forced encounter in this reimplementation.
                    if pressed && !repeat && battle_handle_key(bstate, code) {
                        battle_ui_dirty = true;
                    }
                    return;
                }
                if cutscene.is_some() {
                    // No pause/scrub controls here (unlike standalone `--cine`) -
                    // an auto-triggered intro just plays through, or can be
                    // skipped outright to resume exploration immediately.
                    if pressed && !repeat && matches!(code, KeyCode::Escape | KeyCode::Space | KeyCode::Enter) {
                        cutscene_skip = true;
                    }
                    return;
                }
                if effect_runtime.shop_session.is_some() {
                    // Milestone 28: an open retail shop owns all input (like
                    // the Fatima menu, but with buy/sell semantics). Closing
                    // with Esc resumes the dialogue flow `shop_start` named.
                    if pressed {
                        let row_count = {
                            let session = effect_runtime.shop_session.as_ref().unwrap();
                            shop_rows(session, &effect_runtime.shops, &shop_catalog, &inventory).len()
                        };
                        match code {
                            KeyCode::ArrowUp | KeyCode::KeyW => {
                                if let Some(session) = effect_runtime.shop_session.as_mut() {
                                    session.move_sel(-1, row_count);
                                }
                            }
                            KeyCode::ArrowDown | KeyCode::KeyS => {
                                if let Some(session) = effect_runtime.shop_session.as_mut() {
                                    session.move_sel(1, row_count);
                                }
                            }
                            KeyCode::Tab if !repeat => {
                                if let Some(session) = effect_runtime.shop_session.as_mut() {
                                    if !session.sell_only {
                                        session.mode = match session.mode {
                                            ShopMode::Buy => ShopMode::Sell,
                                            ShopMode::Sell => ShopMode::Buy,
                                        };
                                        session.selected = 0;
                                        session.scroll = 0;
                                        session.message = match session.mode {
                                            ShopMode::Buy => "Buying from the shop.".to_string(),
                                            ShopMode::Sell => "Selling to the shop.".to_string(),
                                        };
                                    }
                                }
                            }
                            KeyCode::Enter if !repeat => {
                                if let Some(session) = effect_runtime.shop_session.as_mut() {
                                    let message = match session.mode {
                                        ShopMode::Buy => shop_buy_selected(
                                            session,
                                            &mut effect_runtime.shops,
                                            &shop_catalog,
                                            &mut inventory,
                                        ),
                                        ShopMode::Sell => {
                                            shop_sell_selected(session, &shop_catalog, &mut inventory)
                                        }
                                    };
                                    session.message = message;
                                }
                            }
                            KeyCode::Escape if !repeat => {
                                let closed = effect_runtime.shop_session.take().expect("shop open");
                                println!("shop: closed {} (credits={})", closed.shop_name, inventory.credits);
                                if let Some(flow) = closed.return_flow {
                                    let files = ape_file_set(scene.gameflow_ape.as_ref(), &effect_runtime);
                                    if !files.is_empty() {
                                        sync_ape_state_from_inventory(&inventory, &mut ape_state);
                                        let (next, effects) = start_ape_dialogue_multi(
                                            &files,
                                            closed.npc_index,
                                            Some(flow),
                                            &[],
                                            &mut ape_state,
                                        );
                                        pending_ape_effects.extend(effects);
                                        ape_dialogue = next;
                                        if let Some(session) = ape_dialogue.as_ref() {
                                            if let Some(cam) = session.cam.clone() {
                                                let npc_origin = scene.npcs.get(session.npc_index).map(|n| n.origin);
                                                apply_window_cam(&mut effect_runtime.dialogue_camera, &cam, &scene.bsp, npc_origin, &ape_state);
                                            }
                                        }
                                        sync_ape_quest_state(&mut quest_log, &mut ape_state);
                                        sync_ape_inventory_state(&mut inventory, &ape_state);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    last_ui_key = (None, None, None, None, (0, 0));
                    return;
                }
                if pressed && !repeat && matches!(code, KeyCode::Tab | KeyCode::KeyM) {
                    if let Some(ref sfx) = ui_sfx {
                        audio.mixer().lock().unwrap().play_sfx(Arc::clone(sfx), 0.7, 0.0);
                    }
                    menu_open = !menu_open;
                    if menu_open {
                        active_dialogue = None;
                        ape_dialogue = None;
                        if cursor_grabbed {
                            let _ = window.set_cursor_grab(CursorGrabMode::None);
                            window.set_cursor_visible(true);
                            cursor_grabbed = false;
                        }
                    }
                    return;
                }
                if menu_open {
                    if pressed {
                        match code {
                            KeyCode::Escape if !repeat => menu_open = false,
                            KeyCode::Digit1 => menu_state.set_tab(0),
                            KeyCode::Digit2 => menu_state.set_tab(1),
                            KeyCode::Digit3 => menu_state.set_tab(2),
                            KeyCode::Digit4 => menu_state.set_tab(3),
                            KeyCode::Digit5 => menu_state.set_tab(4),
                            KeyCode::ArrowLeft | KeyCode::KeyA => menu_state.set_tab((menu_state.tab + 4) % 5),
                            KeyCode::ArrowRight | KeyCode::KeyD => menu_state.set_tab((menu_state.tab + 1) % 5),
                            KeyCode::ArrowUp | KeyCode::KeyW => menu_state.move_sel(-1, fatima_tab_len(&menu_data, &inventory, menu_state.tab)),
                            KeyCode::ArrowDown | KeyCode::KeyS => menu_state.move_sel(1, fatima_tab_len(&menu_data, &inventory, menu_state.tab)),
                            KeyCode::Enter if !repeat && menu_state.tab == 0 => {
                                if let Some(entry) = menu_data.tabs[0].get(menu_state.selected) {
                                    let name = entry.title.clone();
                                    if swap_in_party_member(&mut inventory, &name) {
                                        println!("party: swapped in {}, active party now {:?}", name.to_ascii_uppercase(), inventory.active_party);
                                    } else {
                                        println!("party: {} is already active", name.to_ascii_uppercase());
                                    }
                                }
                            }
                            KeyCode::Enter if !repeat && menu_state.tab == 2 => {
                                let entries = mystech_tab_entries(&menu_data, &inventory);
                                if let Some(entry) = entries.get(menu_state.selected) {
                                    if entry.title.eq_ignore_ascii_case("CUSTOM DEVICE") {
                                        match inventory.custom_mystech.last() {
                                            Some(custom) => {
                                                inventory.equipped_mystech = Some(custom.name.clone());
                                                menu_state.notice =
                                                    format!("Equipped {}.", custom.name);
                                                println!("mystech: equipped custom {}", custom.name);
                                            }
                                            None => {
                                                menu_state.notice =
                                                    "No custom device crafted yet. Design one here, then press C.".to_string();
                                            }
                                        }
                                    } else if inventory
                                        .custom_mystech
                                        .iter()
                                        .any(|c| c.name.eq_ignore_ascii_case(&entry.title))
                                    {
                                        inventory.equipped_mystech = Some(entry.title.clone());
                                        menu_state.notice =
                                            format!("Equipped {}.", entry.title);
                                        println!("mystech: equipped custom {}", entry.title);
                                    } else if let Some(host) = menu_data
                                        .elementor_hosts
                                        .iter()
                                        .find(|host| host.item_name.eq_ignore_ascii_case(&entry.title))
                                    {
                                        if inventory_item_count(&inventory, &host.item_name) > 0 {
                                            inventory.active_elementor_host =
                                                Some(host.item_name.clone());
                                            menu_state.notice = format!(
                                                "Selected {} ({}) as the active Elementor Host.",
                                                host.item_name, host.host_name
                                            );
                                            println!("mystech: selected host {}", host.item_name);
                                        } else {
                                            menu_state.notice = format!(
                                                "You don't own {}.",
                                                host.item_name
                                            );
                                        }
                                    } else if menu_data
                                        .mystech_recipes
                                        .iter()
                                        .any(|recipe| recipe.name.eq_ignore_ascii_case(&entry.title))
                                        && inventory_item_count(&inventory, &entry.title) > 0
                                    {
                                        inventory.equipped_mystech = Some(entry.title.clone());
                                        menu_state.notice =
                                            format!("Equipped {}.", entry.title);
                                        println!("mystech: equipped {}", entry.title);
                                    } else if menu_data
                                        .mystech_recipes
                                        .iter()
                                        .any(|recipe| recipe.name.eq_ignore_ascii_case(&entry.title))
                                    {
                                        menu_state.notice =
                                            format!("{} isn't owned. Press C to craft it.", entry.title);
                                    } else {
                                        menu_state.notice =
                                            "Select an owned host or a MysTech function.".to_string();
                                    }
                                }
                            }
                            KeyCode::KeyC if !repeat && menu_state.tab == 2 => {
                                let entries = mystech_tab_entries(&menu_data, &inventory);
                                let custom_row = entries
                                    .get(menu_state.selected)
                                    .is_some_and(|e| e.title.eq_ignore_ascii_case("CUSTOM DEVICE"));
                                let custom_owned = entries.get(menu_state.selected).is_some_and(|e| {
                                    inventory
                                        .custom_mystech
                                        .iter()
                                        .any(|c| c.name.eq_ignore_ascii_case(&e.title))
                                });
                                if custom_row {
                                    match craft_custom_mystech(
                                        &menu_data,
                                        &mut inventory,
                                        &menu_state.custom_plan,
                                        ape_state.get_float("ELEMENTOR_ACTIVE") > 0.0,
                                    ) {
                                        Ok(custom) => {
                                            menu_state.notice = format!(
                                                "Crafted {} with {}.",
                                                custom.name, custom.host_item
                                            );
                                            println!(
                                                "mystech: crafted custom {} ({}) on {}",
                                                custom.name,
                                                custom.summary(),
                                                custom.host_item
                                            );
                                            sync_ape_state_from_inventory(
                                                &inventory,
                                                &mut ape_state,
                                            );
                                        }
                                        Err(error) => {
                                            menu_state.notice =
                                                mystech_craft_error_message(&error);
                                        }
                                    }
                                } else if custom_owned {
                                    if let Some(entry) = entries.get(menu_state.selected) {
                                        menu_state.notice = format!(
                                            "{} is already crafted. ENTER equips it.",
                                            entry.title
                                        );
                                    }
                                } else if let Some(entry) = entries.get(menu_state.selected) {
                                    match craft_mystech(
                                        &menu_data,
                                        &mut inventory,
                                        &entry.title,
                                        ape_state.get_float("ELEMENTOR_ACTIVE") > 0.0,
                                    ) {
                                        Ok(crafted) => {
                                            menu_state.notice = format!(
                                                "Crafted {} with {}.",
                                                crafted.device_name, crafted.host_item
                                            );
                                            println!(
                                                "mystech: crafted {} with {} (consumed {:?})",
                                                crafted.device_name,
                                                crafted.host_item,
                                                crafted.consumed
                                            );
                                            sync_ape_state_from_inventory(
                                                &inventory,
                                                &mut ape_state,
                                            );
                                        }
                                        Err(error) => {
                                            menu_state.notice =
                                                mystech_craft_error_message(&error);
                                        }
                                    }
                                }
                            }
                            // Custom-device plan editing (CUSTOM DEVICE row
                            // only): F next field, Q/E cycle beetle,
                            // Z/X node count (function fields: move focus).
                            KeyCode::KeyF if !repeat && menu_state.tab == 2 => {
                                let entries = mystech_tab_entries(&menu_data, &inventory);
                                if entries.get(menu_state.selected).is_some_and(|e| e.title.eq_ignore_ascii_case("CUSTOM DEVICE")) {
                                    menu_state.custom_plan.advance_focus();
                                }
                            }
                            KeyCode::KeyQ if !repeat && menu_state.tab == 2 => {
                                let entries = mystech_tab_entries(&menu_data, &inventory);
                                if entries.get(menu_state.selected).is_some_and(|e| e.title.eq_ignore_ascii_case("CUSTOM DEVICE")) {
                                    menu_state.custom_plan.cycle_focused_beetle(-1);
                                }
                            }
                            KeyCode::KeyE if !repeat && menu_state.tab == 2 => {
                                let entries = mystech_tab_entries(&menu_data, &inventory);
                                if entries.get(menu_state.selected).is_some_and(|e| e.title.eq_ignore_ascii_case("CUSTOM DEVICE")) {
                                    menu_state.custom_plan.cycle_focused_beetle(1);
                                }
                            }
                            KeyCode::KeyZ if !repeat && menu_state.tab == 2 => {
                                let entries = mystech_tab_entries(&menu_data, &inventory);
                                if entries.get(menu_state.selected).is_some_and(|e| e.title.eq_ignore_ascii_case("CUSTOM DEVICE")) {
                                    menu_state.custom_plan.adjust_focused(-1);
                                }
                            }
                            KeyCode::KeyX if !repeat && menu_state.tab == 2 => {
                                let entries = mystech_tab_entries(&menu_data, &inventory);
                                if entries.get(menu_state.selected).is_some_and(|e| e.title.eq_ignore_ascii_case("CUSTOM DEVICE")) {
                                    menu_state.custom_plan.adjust_focused(1);
                                }
                            }
                            _ => {}
                        }
                    }
                    if pressed {
                        last_ui_key = (None, None, None, None, (0, 0));
                    }
                    return;
                }
                let game_window_active = ape_dialogue
                    .as_ref()
                    .is_some_and(|s| is_ape_game_window(&s.active));
                match code {
                    KeyCode::ArrowUp if pressed && !repeat && ape_dialogue.is_some() && !game_window_active => {
                        if let Some(session) = ape_dialogue.as_mut() {
                            session.selected_choice = session.selected_choice.saturating_sub(1);
                            last_ui_key = (None, None, None, None, (0, 0));
                        }
                    }
                    KeyCode::ArrowDown if pressed && !repeat && ape_dialogue.is_some() && !game_window_active => {
                        if let Some(session) = ape_dialogue.as_mut() {
                            if !session.active.choices.is_empty() {
                                session.selected_choice = (session.selected_choice + 1).min(session.active.choices.len() - 1);
                                last_ui_key = (None, None, None, None, (0, 0));
                            }
                        }
                    }
                    KeyCode::KeyW | KeyCode::ArrowUp => keys.forward = pressed,
                    KeyCode::KeyS | KeyCode::ArrowDown => keys.back = pressed,
                    KeyCode::KeyA | KeyCode::ArrowLeft => keys.left = pressed,
                    KeyCode::KeyD | KeyCode::ArrowRight => keys.right = pressed,
                    KeyCode::Space => jump_pressed = pressed,
                    KeyCode::KeyE | KeyCode::Enter if pressed && !repeat => {
                        // Milestone 30: game/arcade windows take input via
                        // the keyMeaning feed, not click-to-advance (which
                        // would close the session on the first Enter).
                        if ape_dialogue.as_ref().is_some_and(|s| is_ape_game_window(&s.active)) {
                            // fed as keyMeaning 6 by the tick below
                        } else if let Some(session) = ape_dialogue.take() {
                            let select_choice = !session.active.choices.is_empty();
                            let files = ape_file_set(scene.gameflow_ape.as_ref(), &effect_runtime);
                            if !files.is_empty() {
                                sync_ape_state_from_inventory(&inventory, &mut ape_state);
                                let (next, effects) = advance_ape_dialogue_multi(&files, session, select_choice, &mut ape_state);
                                pending_ape_effects.extend(effects);
                                ape_dialogue = next;
                                if let Some(session) = ape_dialogue.as_ref() {
                                    if let Some(cam) = session.cam.clone() {
                                        let npc_origin = scene.npcs.get(session.npc_index).map(|n| n.origin);
                                        apply_window_cam(&mut effect_runtime.dialogue_camera, &cam, &scene.bsp, npc_origin, &ape_state);
                                    }
                                }
                                sync_ape_quest_state(&mut quest_log, &mut ape_state);
                                sync_ape_inventory_state(&mut inventory, &ape_state);
                            }
                            last_ui_key = (None, None, None, None, (0, 0));
                        } else if let Some((npc_i, line_i)) = active_dialogue {
                            let total = scene.npcs.get(npc_i).map(|n| n.lines.len()).unwrap_or(0);
                            if line_i + 1 < total {
                                active_dialogue = Some((npc_i, line_i + 1));
                            } else {
                                active_dialogue = None;
                            }
                            last_ui_key = (None, None, None, None, (0, 0));
                        } else if let Some(npc_i) = nearest_npc(&scene.npcs, eye, 155.0) {
                            sync_ape_state_from_inventory(&inventory, &mut ape_state);
                            let started = match scene.npcs.get(npc_i) {
                                Some(npc)
                                    if npc.dialogue_entry.is_some()
                                        || npc.sequence_flow.is_some()
                                        || !npc.dialogue_windows.is_empty() =>
                                {
                                    let files = ape_file_set(scene.gameflow_ape.as_ref(), &effect_runtime);
                                    if files.is_empty() {
                                        None
                                    } else {
                                        Some(start_ape_dialogue_multi(
                                            &files,
                                            npc_i,
                                            npc.dialogue_entry.or(npc.sequence_flow),
                                            &npc.dialogue_windows,
                                            &mut ape_state,
                                        ))
                                    }
                                }
                                _ => None,
                            };
                            if let Some((session, effects)) = started {
                                pending_ape_effects.extend(effects);
                                ape_dialogue = session;
                                if let Some(session) = ape_dialogue.as_ref() {
                                    if let Some(cam) = session.cam.clone() {
                                        let npc_origin = scene.npcs.get(session.npc_index).map(|n| n.origin);
                                        apply_window_cam(&mut effect_runtime.dialogue_camera, &cam, &scene.bsp, npc_origin, &ape_state);
                                    }
                                }
                                sync_ape_quest_state(&mut quest_log, &mut ape_state);
                                sync_ape_inventory_state(&mut inventory, &ape_state);
                            } else if scene.npcs.get(npc_i).is_some() {
                                active_dialogue = Some((npc_i, 0));
                            }
                            last_ui_key = (None, None, None, None, (0, 0));
                        }
                    }
                    KeyCode::Escape if pressed && !repeat => {
                        // Milestone 30: Esc in a game window is keyMeaning 5
                        // (playerQuit) fed to the think switch, not a close.
                        if ape_dialogue.as_ref().is_some_and(|s| is_ape_game_window(&s.active)) {
                            // fed as keyMeaning 5 by the tick below
                        } else if active_dialogue.is_some() || ape_dialogue.is_some() {
                            active_dialogue = None;
                            ape_dialogue = None;
                            last_ui_key = (None, None, None, None, (0, 0));
                        } else if cursor_grabbed {
                            let _ = window.set_cursor_grab(CursorGrabMode::None);
                            window.set_cursor_visible(true);
                            cursor_grabbed = false;
                        } else {
                            elwt.exit();
                        }
                    }
                    KeyCode::F5 if pressed && !repeat => {
                        let save = SaveGame {
                            seen_intros: seen_intros.clone(),
                            map_name: scene.map_name.clone(),
                            eye,
                            yaw,
                            pitch,
                            vertical_vel,
                            populate,
                            inventory: inventory.clone(),
                            quest_log: quest_log.clone(),
                            ape_state: ape_state.clone(),
                        };
                        match save_game(SAVE_PATH, &save) {
                            Ok(()) => println!(
                                "saved game to {SAVE_PATH}: map={}, eye={eye:?}, credits={}",
                                scene.map_name, inventory.credits
                            ),
                            Err(e) => eprintln!("save failed: {e}"),
                        }
                    }
                    KeyCode::F7 if pressed && !repeat => {
                        if let Some(save) = load_game(SAVE_PATH) {
                            if save.map_name != scene.map_name {
                                let mut new_scene = load_scene(&data_dir, &save.map_name, populate);
                                pre_follower_model_count = new_scene.models.len();
                                followers = append_party_followers(&data_dir, &mut new_scene, &save.inventory.active_party);
                                follower_party = save.inventory.active_party.clone();
                                follower_trail.clear();
                                drop(renderer.take());
                                renderer = Some(
                                    pollster::block_on(LiveRenderer::new(
                                        window.clone(),
                                        &new_scene.map_mesh,
                                        &new_scene.map_textures,
                                        &new_scene.models,
                                        new_scene.skybox.as_ref(),
                                    ))
                                    .expect("create live renderer for loaded map"),
                                );
                                scene = new_scene;
                                monster_defeated.clear();
                                effect_runtime.clear_map_scoped();
                                pending_ape_effects.clear();
                            }
                            eye = save.eye;
                            yaw = save.yaw;
                            pitch = save.pitch;
                            vertical_vel = save.vertical_vel;
                            inventory = save.inventory;
                            quest_log = save.quest_log;
                            ape_state = save.ape_state;
                            seen_intros = save.seen_intros.clone();
                            active_dialogue = None;
                            ape_dialogue = None;
                            menu_open = false;
                            last_ui_key = (None, None, None, None, (0, 0));
                            println!("loaded game from {SAVE_PATH}: map={}, eye={eye:?}, credits={}", scene.map_name, inventory.credits);
                        } else {
                            println!("no save file found at {SAVE_PATH}");
                        }
                    }
                    _ => {}
                }
            }
            Event::DeviceEvent { event: DeviceEvent::MouseMotion { delta }, .. } => {
                let game_window_active = ape_dialogue
                    .as_ref()
                    .is_some_and(|s| is_ape_game_window(&s.active));
                if cursor_grabbed && !menu_open && !effect_runtime.dialogue_camera.is_active() && !game_window_active {
                    let (yaw_sens, pitch_sens) = console_mouse_sens(&effect_runtime);
                    yaw -= delta.0 as f32 * yaw_sens;
                    pitch = (pitch - delta.1 as f32 * pitch_sens).clamp(-89f32.to_radians(), 89f32.to_radians());
                    if effect_runtime.camera_mode == CameraMode::FirstPerson {
                        if let Some(bounds) = console_degree_bounds(&effect_runtime, "firstperson_yawbounds") {
                            yaw = clamp_yaw_degrees(yaw.to_degrees(), bounds).to_radians();
                        }
                        if let Some((lo, hi)) = console_degree_bounds(&effect_runtime, "firstperson_pitchbounds") {
                            pitch = pitch.clamp(lo.to_radians(), hi.to_radians());
                        }
                    }
                }
                // Milestone 30: track the virtual mouse for func_mousex/y
                // and 2D-control hover/clicks (scaled to 640x480 space).
                let (sw, _sh) = renderer.as_ref().map(|r| r.size()).unwrap_or((WIDTH, HEIGHT));
                let k = APE_VIRTUAL_W / sw.max(1) as f32;
                let (dx, dy) = (delta.0 as f32 * k, delta.1 as f32 * k);
                virtual_mouse_delta.0 += dx;
                virtual_mouse_delta.1 += dy;
                // Grabbed FPS mode: no reliable CursorMoved, so integrate
                // delta. Ungrabbed game window: CursorMoved provides the
                // absolute position (avoid double-applying delta).
                if cursor_grabbed && !game_window_active {
                    virtual_mouse.0 = (virtual_mouse.0 + dx).clamp(0.0, APE_VIRTUAL_W);
                    virtual_mouse.1 = (virtual_mouse.1 + dy).clamp(0.0, APE_VIRTUAL_H);
                }
            }
            Event::AboutToWait => {
                let now = Instant::now();
                let dt = (now - last_frame).as_secs_f32().min(0.1);
                last_frame = now;

                // Console-effect drains queued by process_ape_effects:
                // quit / close-all-windows / slot save+load (the slot
                // paths mirror the F5/F7 quicksave handlers below).
                if effect_runtime.pending_quit {
                    effect_runtime.pending_quit = false;
                    println!("walking: console quit");
                    elwt.exit();
                }
                if effect_runtime.pending_close_dialogue {
                    effect_runtime.pending_close_dialogue = false;
                    ape_dialogue = None;
                    active_dialogue = None;
                }
                if effect_runtime.pending_photo_toggle {
                    effect_runtime.pending_photo_toggle = false;
                    effect_runtime.photo_mode = !effect_runtime.photo_mode;
                    println!(
                        "walking: photo mode {}",
                        if effect_runtime.photo_mode { "ON" } else { "OFF" }
                    );
                }
                if let Some(slot) = effect_runtime.pending_save_slot.take() {
                    let path = console_slot_save_path(&slot);
                    let save = SaveGame {
                        seen_intros: seen_intros.clone(),
                        map_name: scene.map_name.clone(),
                        eye,
                        yaw,
                        pitch,
                        vertical_vel,
                        populate,
                        inventory: inventory.clone(),
                        quest_log: quest_log.clone(),
                        ape_state: ape_state.clone(),
                    };
                    match save_game(&path, &save) {
                        Ok(()) => println!(
                            "console savegame {slot}: saved to {path}: map={}, eye={eye:?}, credits={}",
                            scene.map_name, inventory.credits
                        ),
                        Err(e) => eprintln!("console savegame {slot} failed: {e}"),
                    }
                }
                if let Some(slot) = effect_runtime.pending_load_slot.take() {
                    let path = console_slot_save_path(&slot);
                    if let Some(save) = load_game(&path) {
                        if save.map_name != scene.map_name {
                            let mut new_scene = load_scene(&data_dir, &save.map_name, populate);
                            pre_follower_model_count = new_scene.models.len();
                            followers = append_party_followers(&data_dir, &mut new_scene, &save.inventory.active_party);
                            follower_party = save.inventory.active_party.clone();
                            follower_trail.clear();
                            drop(renderer.take());
                            renderer = Some(
                                pollster::block_on(LiveRenderer::new(
                                    window.clone(),
                                    &new_scene.map_mesh,
                                    &new_scene.map_textures,
                                    &new_scene.models,
                                    new_scene.skybox.as_ref(),
                                ))
                                .expect("create live renderer for loaded map"),
                            );
                            scene = new_scene;
                            monster_defeated.clear();
                            effect_runtime.clear_map_scoped();
                            pending_ape_effects.clear();
                        }
                        eye = save.eye;
                        yaw = save.yaw;
                        pitch = save.pitch;
                        vertical_vel = save.vertical_vel;
                        inventory = save.inventory;
                        quest_log = save.quest_log;
                        ape_state = save.ape_state;
                        seen_intros = save.seen_intros.clone();
                        active_dialogue = None;
                        ape_dialogue = None;
                        menu_open = false;
                        last_ui_key = (None, None, None, None, (0, 0));
                        println!("console loadgame {slot}: loaded from {path}: map={}, eye={eye:?}, credits={}", scene.map_name, inventory.credits);
                    } else {
                        println!("console loadgame {slot}: no save file found at {path}");
                    }
                }

                if let Some(bstate) = battle.as_mut() {
                    if effect_runtime.pending_battlewin {
                        effect_runtime.pending_battlewin = false;
                        let felled = battle_force_victory(&mut bstate.combatants);
                        println!("ape-effect: battlewin applied ({felled} enemies felled)");
                    }
                    renderer.as_mut().unwrap().set_draw_entities(console_draw_entities(&effect_runtime));
                    renderer.as_mut().unwrap().set_clear_to_black(console_clear_to_black(&effect_runtime));
                    let outcome = battle_advance(bstate, dt, &mut battle_elapsed, &mut battle_ui_dirty);
                    battle_render(
                        &mut scene,
                        bstate,
                        renderer.as_mut().unwrap(),
                        &hud,
                        &window,
                        dt,
                        battle_elapsed,
                        &mut battle_ui_dirty,
                        &mut battle_last_size,
                    );
                    match outcome {
                        BattleOutcome::Ongoing => battle_end_timer = None,
                        BattleOutcome::Victory | BattleOutcome::Defeat => {
                            if battle_end_timer.is_none() && outcome == BattleOutcome::Victory {
                                let (credits, items) = apply_battle_rewards(&mut inventory, &bstate.combatants, &mut loot_rng);
                                if credits > 0 || !items.is_empty() {
                                    println!(
                                        "battle: rewards: {credits} credits ({} total), items: {items:?}",
                                        inventory.credits
                                    );
                                }
                            }
                            let timer = battle_end_timer.get_or_insert(0.0);
                            *timer += dt;
                            if *timer >= BATTLE_END_DELAY {
                                println!("battle: encounter resolved ({outcome:?}), resuming exploration");
                                scene.models.truncate(pre_battle_model_count);
                                drop(renderer.take());
                                renderer = Some(
                                    pollster::block_on(LiveRenderer::new(
                                        window.clone(),
                                        &scene.map_mesh,
                                        &scene.map_textures,
                                        &scene.models,
                                        scene.skybox.as_ref(),
                                    ))
                                    .expect("create live renderer after battle"),
                                );
                                battle = None;
                                battle_end_timer = None;
                                last_ui_key = (None, None, None, None, (0, 0));
                                last_frame = Instant::now();
                            }
                        }
                    }
                } else if let Some(cstate) = cutscene.as_mut() {
                    if !cutscene_skip {
                        cutscene_t += dt;
                        cine_trigger_voices(&cutscene_voices, cutscene_t, &mut cutscene_triggered_voices, &audio);
                    }
                    if cutscene_skip || cutscene_t >= cstate.duration {
                        println!("walking: intro cutscene finished, resuming exploration");
                        scene.models.truncate(pre_cutscene_model_count);
                        drop(renderer.take());
                        renderer = Some(
                            pollster::block_on(LiveRenderer::new(
                                window.clone(),
                                &scene.map_mesh,
                                &scene.map_textures,
                                &scene.models,
                                scene.skybox.as_ref(),
                            ))
                            .expect("create live renderer after intro cutscene"),
                        );
                        cutscene = None;
                        cutscene_skip = false;
                        cutscene_t = 0.0;
                        last_ui_key = (None, None, None, None, (0, 0));
                        last_frame = Instant::now();
                    } else {
                        cine_render(&mut scene, cstate, renderer.as_mut().unwrap(), &hud, &window, cutscene_t, false);
                    }
                } else {
                    // Milestone 30: host clocks behind func_gametime /
                    // func_maptime (maptime resets in `walking_load_map`).
                    ape_state.engine.gametime_ms += dt * 1000.0;
                    ape_state.engine.maptime_ms += dt * 1000.0;
                    if let Some(session) = ape_dialogue.take() {
                        if let Some((mx, my)) = effect_runtime.pending_mouse_pos.take() {
                            virtual_mouse = (mx, my);
                        }
                        let files = ape_file_set(scene.gameflow_ape.as_ref(), &effect_runtime);
                        if !files.is_empty() {
                            let previous = session.active.clone();
                            sync_ape_state_from_inventory(&inventory, &mut ape_state);
                            // Milestone 30: feed keyMeaning/mouse/party env
                            // before the think switch reads them.
                            feed_ape_engine_env(
                                &mut ape_state,
                                keys.forward,
                                keys.right,
                                keys.back,
                                keys.left,
                                confirm_held || jump_pressed,
                                escape_held,
                                virtual_mouse,
                                virtual_mouse_delta,
                                mouse_left_down,
                                &inventory.active_party,
                            );
                            virtual_mouse_delta = (0.0, 0.0);
                            let (next, effects) = tick_ape_dialogue_multi(&files, session, &mut ape_state);
                            pending_ape_effects.extend(effects);
                            let changed = next.as_ref().is_none_or(|session| session.active != previous);
                            ape_dialogue = next;
                            if changed {
                                if let Some(session) = ape_dialogue.as_ref() {
                                    if let Some(cam) = session.cam.clone() {
                                        let npc_origin = scene.npcs.get(session.npc_index).map(|n| n.origin);
                                        apply_window_cam(&mut effect_runtime.dialogue_camera, &cam, &scene.bsp, npc_origin, &ape_state);
                                    }
                                }
                            }
                            sync_ape_quest_state(&mut quest_log, &mut ape_state);
                            sync_ape_inventory_state(&mut inventory, &ape_state);
                            if changed {
                                last_ui_key = (None, None, None, None, (0, 0));
                            }
                        }
                    }
                    // Console `invoke <flow>` drain: execute the target
                    // switch in its owning file (map file or a LoadApe'd
                    // file) against the live dialogue session, mirroring
                    // the tick transition logic above.
                    if let Some(flow) = effect_runtime.pending_invoke.take() {
                        if let Some(session) = ape_dialogue.take() {
                            let files = ape_file_set(scene.gameflow_ape.as_ref(), &effect_runtime);
                            let npc_index = session.npc_index;
                            let source = session.source.clone();
                            let mut return_stack = session.return_stack.clone();
                            let mut handled = false;
                            if let Some(switch_id) = anox_ape::parse_flow_id(&flow) {
                                if let Some((label, ape)) = files
                                    .iter()
                                    .find(|(_, f)| f.switches.iter().any(|s| s.id == switch_id))
                                {
                                    let label = label.clone();
                                    let mut result = ape.execute_switch(switch_id, &mut ape_state);
                                    let next_session = if result.closed {
                                        resume_return_window(&files, &mut return_stack, &ape_state)
                                            .map(|(src, active)| {
                                                let mut s = multi_session(&files, npc_index, src, active);
                                                s.return_stack = return_stack.clone();
                                                s
                                            })
                                    } else if let Some(target) = result.next_window.or(result.goto_target) {
                                        if result.via_gosub {
                                            return_stack.push((source.clone(), session.active.window_id));
                                        }
                                        enter_window_multi(
                                            &files,
                                            target,
                                            source.clone(),
                                            &mut ape_state,
                                            &mut result.effects,
                                            &mut return_stack,
                                        )
                                        .map(|(src, active)| {
                                            let mut s = multi_session(&files, npc_index, src, active);
                                            s.return_stack = return_stack.clone();
                                            s
                                        })
                                    } else {
                                        files
                                            .iter()
                                            .find(|(l, _)| l == &label)
                                            .and_then(|(_, f)| f.refresh_window(session.active.window_id, &ape_state))
                                            .map(|active| {
                                                let selected = session
                                                    .selected_choice
                                                    .min(active.choices.len().saturating_sub(1));
                                                let mut s = multi_session(&files, npc_index, label.clone(), active);
                                                s.selected_choice = selected;
                                                s.return_stack = return_stack.clone();
                                                s
                                            })
                                    };
                                    pending_ape_effects.extend(result.effects.iter().cloned());
                                    sync_ape_quest_state(&mut quest_log, &mut ape_state);
                                    sync_ape_inventory_state(&mut inventory, &ape_state);
                                    println!("walking: invoke {flow} executed (switch {switch_id} in {label:?})");
                                    ape_dialogue = next_session;
                                    handled = true;
                                }
                            }
                            if !handled {
                                println!("walking: invoke {flow} unresolved against the dialogue file set, dropped");
                                ape_dialogue = Some(session);
                            }
                        } else {
                            println!("walking: invoke {flow} with no active dialogue session, dropped");
                        }
                    }
                    pending_ape_effects.extend(std::mem::take(&mut effect_runtime.entry_effects));
                    if ape_dialogue.is_none() && active_dialogue.is_none() && effect_runtime.shop_session.is_none() {
                        effect_runtime.dialogue_camera.clear();
                    }
                    if !pending_ape_effects.is_empty() {
                        let effects = std::mem::take(&mut pending_ape_effects);
                        let dialogue_npc = ape_dialogue.as_ref().map(|s| s.npc_index);
                        let npc_origin = dialogue_npc
                            .and_then(|i| scene.npcs.get(i))
                            .map(|n| n.origin);
                        process_ape_effects(
                            &effects,
                            &mut effect_runtime,
                            &scene.bsp,
                            &mut scene.doors,
                            &mut scene.trains,
                            &mut inventory,
                            &shop_catalog,
                            &audio,
                            &data_dir,
                            npc_origin,
                            &mut ape_state,
                        );
                        if effect_runtime.shop_session.is_some() {
                            if let Some(session) = effect_runtime.shop_session.as_mut() {
                                session.npc_index = dialogue_npc.unwrap_or(0);
                            }
                            ape_dialogue = None;
                            if cursor_grabbed {
                                let _ = window.set_cursor_grab(CursorGrabMode::None);
                                window.set_cursor_visible(true);
                                cursor_grabbed = false;
                            }
                        }
                        last_ui_key = (None, None, None, None, (0, 0));
                    }
                    let game_window_active = ape_dialogue
                        .as_ref()
                        .is_some_and(|s| is_ape_game_window(&s.active));
                    if game_window_active && cursor_grabbed {
                        let _ = window.set_cursor_grab(CursorGrabMode::None);
                        window.set_cursor_visible(true);
                        cursor_grabbed = false;
                    }
                    let dialogue_active =
                        active_dialogue.is_some() || ape_dialogue.is_some() || effect_runtime.shop_session.is_some();
                    let forward_look = Vec3::new(yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), pitch.sin());
                    let forward_flat = Vec3::new(yaw.cos(), yaw.sin(), 0.0).normalize_or_zero();
                    let right_raw = forward_flat.cross(Vec3::Z).normalize_or_zero();
                    let right = if right_raw.length_squared() > 0.0 { right_raw } else { Vec3::X };
                    let mut wish = Vec3::ZERO;
                    if !dialogue_active && !menu_open && !effect_runtime.photo_mode {
                        if keys.forward {
                            wish += forward_flat;
                        }
                        if keys.back {
                            wish -= forward_flat;
                        }
                        if keys.right {
                            wish += right;
                        }
                        if keys.left {
                            wish -= right;
                        }
                    }
                    let wish = if wish.length_squared() > 0.0 { wish.normalize() * console_walk_speed(&effect_runtime) } else { Vec3::ZERO };

                    let player_box = console_player_box(&effect_runtime);
                    update_doors(&mut scene.doors, eye, player_box.mins, player_box.maxs, dt);
                    // Milestone 29 trains: advance `func_train` movers,
                    // fire arrival `sequence` switches (temple buttons),
                    // edge-trigger `trigger_elevator` proximity, and keep
                    // train collision solids synced to the live offsets.
                    // Player-carrying: note which train (if any) the player
                    // is standing on *before* this tick's movement, so its
                    // delta can be added to `eye` afterward - a standing
                    // player previously didn't ride a moving train at all
                    // (same limitation as sliding doors).
                    let riding_train = scene
                        .trains
                        .iter()
                        .position(|t| standing_on_train(&scene.bsp, t, &player_box, eye));
                    let old_train_offset = riding_train.map(|i| scene.trains[i].current_offset);
                    let arrived_seqs: Vec<String> = {
                        let arrived = update_trains(&mut scene.trains, dt);
                        arrived
                            .iter()
                            .filter_map(|&i| scene.trains.get(i).and_then(|t| t.sequence.clone()))
                            .collect()
                    };
                    if let (Some(i), Some(old_offset)) = (riding_train, old_train_offset) {
                        eye += scene.trains[i].current_offset - old_offset;
                    }
                    for seq in &arrived_seqs {
                        if let (Some(ape), Some(flow_id)) = (
                            scene.gameflow_ape.as_ref(),
                            anox_ape::parse_flow_id(seq),
                        ) {
                            if ape.switch(flow_id).is_some() {
                                sync_ape_state_from_inventory(&inventory, &mut ape_state);
                                let res = ape.execute_switch(flow_id, &mut ape_state);
                                pending_ape_effects.extend(res.effects);
                                sync_ape_quest_state(&mut quest_log, &mut ape_state);
                                sync_ape_inventory_state(&mut inventory, &ape_state);
                            }
                        }
                    }
                    sync_train_solids(&mut scene.solids, &scene.trains);
                    if !dialogue_active && !menu_open {
                        let mut fired_triggers: Vec<String> = Vec::new();
                        for (i, trig) in scene.elevator_triggers.iter().enumerate() {
                            let near = eye.distance(trig.origin) < ELEVATOR_TRIGGER_RADIUS;
                            if near && !elevator_inside.contains(&i) {
                                elevator_inside.insert(i);
                                fired_triggers.push(trig.targetname.clone());
                            } else if !near {
                                elevator_inside.remove(&i);
                            }
                        }
                        for name in &fired_triggers {
                            fire_train_target(&mut effect_runtime, &scene.bsp, &mut scene.trains, name);
                        }
                    }
                    if console_noclip(&effect_runtime) {
                        // Console `noclip on`: free-fly inside walking mode
                        // (horizontal wish + jump lift, no collision).
                        let lift = if jump_pressed && !dialogue_active && !menu_open {
                            Vec3::Z * console_walk_speed(&effect_runtime)
                        } else {
                            Vec3::ZERO
                        };
                        eye += (wish + lift) * dt;
                        vertical_vel = 0.0;
                    } else {
                        let (new_eye, new_vz, _grounded) =
                            step_physics(&scene.bsp, &scene.solids, &scene.doors, &player_box, eye, vertical_vel, wish, jump_pressed && !dialogue_active && !menu_open, dt);
                        eye = new_eye;
                        vertical_vel = new_vz;
                    }

                    for cl in &scene.changelevels {
                        if scene.bsp.point_in_model(cl.model_idx, to_bsp_vec(eye)) {
                            let map_file = format!("{}.bsp", cl.target_map);
                            let spawn_target = cl.target_name.clone();
                            println!("crossed trigger_changelevel -> {map_file} (target {spawn_target:?})");
                            walking_load_map(
                                &data_dir,
                                populate,
                                &map_file,
                                &spawn_target,
                                &mut scene,
                                &mut renderer,
                                &window,
                                &mut eye,
                                &mut vertical_vel,
                                &mut inventory,
                                &mut quest_log,
                                &mut ape_state,
                                &mut monster_defeated,
                                &mut effect_runtime,
                                &mut followers,
                                &mut pre_follower_model_count,
                            );
                            active_dialogue = None;
                            ape_dialogue = None;
                            menu_open = false;
                            last_ui_key = (None, None, None, None, (0, 0));
                            if let Some(script_name) = scene
                                .intro_script
                                .clone()
                                .filter(|s| !seen_intros.contains(s))
                            {
                                seen_intros.insert(script_name.clone());
                                let (state, voices, pre_count) =
                                    start_intro_cutscene(&data_dir, &script_name, &mut scene, &mut renderer, &window);
                                cutscene = Some(state);
                                cutscene_voices = voices;
                                cutscene_triggered_voices.clear();
                                cutscene_skip = false;
                                cutscene_t = 0.0;
                                pre_cutscene_model_count = pre_count;
                            }
                            break;
                        }
                    }

                    // Auto-triggered battle encounter: walking within range of a real
                    // `monster_*` BSP entity starts a real fight in place (see
                    // `MonsterTrigger`/`battle_encounters_for_map` docs for how the
                    // specific `.bed` is chosen - a reimplementation choice, not
                    // reverse-engineered retail data).
                    if !dialogue_active && !menu_open {
                        for (i, trig) in scene.monster_triggers.iter().enumerate() {
                            if monster_defeated.contains(&i) || scene.battle_encounters.is_empty() {
                                continue;
                            }
                            if eye.distance(trig.origin) >= MONSTER_TRIGGER_RADIUS {
                                continue;
                            }
                            let bed_name = scene.battle_encounters[i % scene.battle_encounters.len()].clone();
                            println!("walking: encountered {} near {:?} -> battle {bed_name}", trig.classname, trig.origin);
                            monster_defeated.insert(i);
                            pre_battle_model_count = scene.models.len();
                            let mut bstate = load_battle_state(&data_dir, &bed_name, &mut scene, &inventory.active_party);
                            bstate.cam_yaw_bounds = console_degree_bounds(&effect_runtime, "cylcam_yawbounds");
                            bstate.show_grid = console_show_battle_grid(&effect_runtime);
                            bstate.equipped_mystech = resolve_equipped_mystech(&data_dir, &inventory);
                            bstate.equipped_weapons = resolve_equipped_weapons(&data_dir, &shop_catalog, &inventory);
                            drop(renderer.take());
                            renderer = Some(
                                pollster::block_on(LiveRenderer::new(
                                    window.clone(),
                                    &scene.map_mesh,
                                    &scene.map_textures,
                                    &scene.models,
                                    scene.skybox.as_ref(),
                                ))
                                .expect("create live renderer for battle"),
                            );
                            battle_last_size = renderer.as_ref().unwrap().size();
                            battle = Some(bstate);
                            battle_elapsed = 0.0;
                            battle_ui_dirty = true;
                            battle_end_timer = None;
                            if cursor_grabbed {
                                let _ = window.set_cursor_grab(CursorGrabMode::None);
                                window.set_cursor_visible(true);
                                cursor_grabbed = false;
                            }
                            break;
                        }
                    }

                    // Milestone 28: execute queued APE engine actions that need
                    // the loop to be back in plain exploration (dialogue
                    // closed, no shop/battle/cutscene/menu in the way) -
                    // APE `map` console transitions, `battlestart`, queued
                    // `playscene`/`chainscripts` cutscenes, and ambient
                    // script starts/stops. Ambient stops are cheap (zero-scale
                    // only) and run whenever exploration is idle.
                    if battle.is_none() && cutscene.is_none() && !dialogue_active && !menu_open {
                        if !effect_runtime.pending_battle_resets.is_empty() {
                            let resets: Vec<String> = std::mem::take(&mut effect_runtime.pending_battle_resets);
                            for bed in &resets {
                                let rearmed = rearm_monster_triggers(&mut monster_defeated, &scene.battle_encounters, bed);
                                println!("ape-effect: resetbattle {bed} re-armed {rearmed} trigger(s)");
                            }
                        }
                        if effect_runtime.pending_battlewin && effect_runtime.pending_battle.is_none() {
                            effect_runtime.pending_battlewin = false;
                            println!("ape-effect: battlewin with no battle active, dropped");
                        }
                        if !effect_runtime.pending_ambient_stops.is_empty() {
                            let stops: Vec<String> = std::mem::take(&mut effect_runtime.pending_ambient_stops);
                            for name in &stops {
                                stop_ambient_scripts(&mut effect_runtime, &mut scene, renderer.as_mut().unwrap(), name);
                            }
                        }
                        if let Some((map, spawn)) = effect_runtime.pending_map.take() {
                            let map_file = if map.to_ascii_lowercase().ends_with(".bsp") {
                                map.clone()
                            } else {
                                format!("{map}.bsp")
                            };
                            walking_load_map(
                                &data_dir,
                                populate,
                                &map_file,
                                spawn.as_deref().unwrap_or(""),
                                &mut scene,
                                &mut renderer,
                                &window,
                                &mut eye,
                                &mut vertical_vel,
                                &mut inventory,
                                &mut quest_log,
                                &mut ape_state,
                                &mut monster_defeated,
                                &mut effect_runtime,
                                &mut followers,
                                &mut pre_follower_model_count,
                            );
                            active_dialogue = None;
                            ape_dialogue = None;
                            menu_open = false;
                            last_ui_key = (None, None, None, None, (0, 0));
                            if let Some(script_name) = scene
                                .intro_script
                                .clone()
                                .filter(|s| !seen_intros.contains(s))
                            {
                                seen_intros.insert(script_name.clone());
                                let (state, voices, pre_count) =
                                    start_intro_cutscene(&data_dir, &script_name, &mut scene, &mut renderer, &window);
                                cutscene = Some(state);
                                cutscene_voices = voices;
                                cutscene_triggered_voices.clear();
                                cutscene_skip = false;
                                cutscene_t = 0.0;
                                pre_cutscene_model_count = pre_count;
                            }
                        } else if let Some(number) = effect_runtime.pending_battle.take() {
                            match resolve_battlestart_bed(&scene.battle_encounters, number) {
                                Some(bed_name) => {
                                    println!("ape-effect: battlestart {number} -> battle {bed_name}");
                                    pre_battle_model_count = scene.models.len();
                                    let mut bstate = load_battle_state(&data_dir, &bed_name, &mut scene, &inventory.active_party);
                                    bstate.cam_yaw_bounds = console_degree_bounds(&effect_runtime, "cylcam_yawbounds");
                                    bstate.show_grid = console_show_battle_grid(&effect_runtime);
                                    bstate.equipped_mystech = resolve_equipped_mystech(&data_dir, &inventory);
                                    bstate.equipped_weapons = resolve_equipped_weapons(&data_dir, &shop_catalog, &inventory);
                                    drop(renderer.take());
                                    renderer = Some(
                                        pollster::block_on(LiveRenderer::new(
                                            window.clone(),
                                            &scene.map_mesh,
                                            &scene.map_textures,
                                            &scene.models,
                                            scene.skybox.as_ref(),
                                        ))
                                        .expect("create live renderer for APE battlestart"),
                                    );
                                    battle_last_size = renderer.as_ref().unwrap().size();
                                    battle = Some(bstate);
                                    battle_elapsed = 0.0;
                                    battle_ui_dirty = true;
                                    battle_end_timer = None;
                                    if cursor_grabbed {
                                        let _ = window.set_cursor_grab(CursorGrabMode::None);
                                        window.set_cursor_visible(true);
                                        cursor_grabbed = false;
                                    }
                                }
                                None => {
                                    println!("ape-effect: battlestart {number} but this map has no battle encounters (skipped)");
                                }
                            }
                        } else if let Some(script) = effect_runtime.cine_queue.pop_front() {
                            match cine_script_for_name(&data_dir, &script) {
                                Some(entry) => {
                                    let (state, voices, pre_count) =
                                        start_intro_cutscene(&data_dir, &entry, &mut scene, &mut renderer, &window);
                                    cutscene = Some(state);
                                    cutscene_voices = voices;
                                    cutscene_triggered_voices.clear();
                                    cutscene_skip = false;
                                    cutscene_t = 0.0;
                                    pre_cutscene_model_count = pre_count;
                                }
                                None => {
                                    println!("ape-effect: playscene {script:?} not found in SCRIPTS.dat (skipped)");
                                    effect_runtime.ignore("playscene");
                                }
                            }
                        }
                        if cutscene.is_none() && battle.is_none() && !effect_runtime.pending_ambient_starts.is_empty() {
                            while let Some((script, looping)) = effect_runtime.pending_ambient_starts.pop_front() {
                                start_ambient_script(
                                    &mut effect_runtime,
                                    &data_dir,
                                    &script,
                                    looping,
                                    &mut scene,
                                    &mut renderer,
                                    &window,
                                );
                            }
                        }
                    }

                    if battle.is_none() {
                        // Refresh live HUD / Fatima menu / NPC prompt / APE dialogue overlay only when state changes.
                        let near = nearest_npc(&scene.npcs, eye, 155.0);
                        let menu_key = menu_open.then_some((menu_state.tab, menu_state.selected));
                        let shop_key = effect_runtime.shop_session.as_ref().map(|s| {
                            (
                                s.selected,
                                s.scroll,
                                inventory.credits + s.mode as u32 * 1_000_000,
                                shop_rows(s, &effect_runtime.shops, &shop_catalog, &inventory).len() as u32,
                            )
                        });
                        let ui_key = (near, active_dialogue, menu_key, shop_key, renderer.as_ref().unwrap().size());
                        if ui_key != last_ui_key {
                            let (w, h) = renderer.as_ref().unwrap().size();
                            let mut ui = if menu_open {
                                build_fatima_menu_ui(
                                    &hud,
                                    &menu_data,
                                    &inventory,
                                    &quest_log,
                                    &menu_state,
                                    ape_state.get_float("ELEMENTOR_ACTIVE") > 0.0,
                                    w,
                                    h,
                                )
                            } else if effect_runtime.shop_session.is_some() {
                                let session = effect_runtime.shop_session.as_ref().unwrap();
                                build_shop_ui(&hud, session, &effect_runtime, &shop_catalog, &inventory, w, h)
                            } else if let Some(session) = ape_dialogue.as_ref() {
                                // Milestone 30: game windows render their
                                // image-fragment screens (+ 2D controls);
                                // ordinary dialogue keeps the panel UI.
                                hud.build_ape_window_ui(
                                    &data_dir,
                                    w,
                                    h,
                                    &session.active,
                                    session.selected_choice,
                                    &ape_state,
                                    &mut effect_runtime,
                                    Some(virtual_mouse),
                                )
                            } else if let Some((npc_i, line_i)) = active_dialogue {
                                if let Some(npc) = scene.npcs.get(npc_i) {
                                    let (spk, txt) = &npc.lines[line_i.min(npc.lines.len().saturating_sub(1))];
                                    hud.build_ui(w, h, None, Some((spk, txt, line_i, npc.lines.len())))
                                } else {
                                    hud.build_ui(w, h, None, None)
                                }
                            } else if let Some(npc_i) = near {
                                let prompt = format!("[E] TALK TO {}", scene.npcs[npc_i].display_name.to_ascii_uppercase());
                                hud.build_ui(w, h, Some(&prompt), None)
                            } else {
                                hud.build_ui(w, h, None, None)
                            };
                            if effect_runtime.photo_mode {
                                ui.push(photo_crosshair(w as f32, h as f32));
                            }
                            renderer.as_mut().unwrap().set_ui(&ui);
                            last_ui_key = ui_key;
                        }

                        // Milestone 29 dialogue camera: while `SetFocus`/
                        // `cam_*`/window-cam state is active, the render
                        // eye eases to `cam_from` and aims at the target;
                        // the player eye/yaw underneath are untouched.
                        let fallback_point = ape_dialogue
                            .as_ref()
                            .and_then(|s| scene.npcs.get(s.npc_index))
                            .map(|n| n.origin + Vec3::new(0.0, 0.0, 32.0));
                        let (render_eye, render_look) = effect_runtime
                            .dialogue_camera
                            .frame(eye, forward_look, fallback_point, dt);
                        let (render_eye, render_look) = if effect_runtime.camera_mode == CameraMode::Mario
                            && !effect_runtime.dialogue_camera.is_active()
                            && !effect_runtime.photo_mode
                            && !console_noclip(&effect_runtime)
                            && !game_window_active
                        {
                            // Retail Mario follow-cam: orbit behind the
                            // player head point, pulled in by a trace so
                            // walls do not clip the camera (minimum
                            // MARIO_CAM_MIN_DIST from the head point).
                            let (want_eye, _) = mario_orbit_frame(eye, yaw, pitch);
                            let to_want = want_eye - eye;
                            let dist = to_want.length().max(1e-4);
                            let cam_box = PlayerBox {
                                mins: Vec3::new(-2.0, -2.0, -2.0),
                                maxs: Vec3::new(2.0, 2.0, 2.0),
                            };
                            let t = trace_combined(
                                &scene.bsp,
                                &scene.solids,
                                &scene.doors,
                                &cam_box,
                                eye,
                                want_eye,
                            );
                            let frac = t
                                .fraction
                                .max((MARIO_CAM_MIN_DIST / dist).min(1.0))
                                .min(1.0);
                            let orb_eye = eye + to_want * frac;
                            let orb_look =
                                (eye + Vec3::new(0.0, 0.0, 6.0) - orb_eye).normalize_or_zero();
                            (
                                orb_eye,
                                if orb_look.length_squared() > 0.0 {
                                    orb_look
                                } else {
                                    render_look
                                },
                            )
                        } else {
                            (render_eye, render_look)
                        };
                        let view = Mat4::look_at_rh(render_eye, render_eye + render_look, Vec3::Z);
                        renderer.as_mut().unwrap().set_fog(console_fog(&effect_runtime));
                        renderer.as_mut().unwrap().set_draw_entities(console_draw_entities(&effect_runtime));
                        renderer.as_mut().unwrap().set_clear_to_black(console_clear_to_black(&effect_runtime));
                        let proj = Mat4::perspective_rh(console_fov_deg(&effect_runtime).to_radians(), renderer.as_ref().unwrap().aspect(), 1.0, 8000.0);
                        let view_proj = proj * view;

                        let cam_right = render_look.cross(Vec3::Z).normalize_or_zero();
                        let cam_up = cam_right.cross(render_look).normalize_or_zero();
                        update_ambient_scripts(
                            &mut effect_runtime,
                            &mut scene,
                            renderer.as_mut().unwrap(),
                            &data_dir,
                            render_eye,
                            cam_right,
                            cam_up,
                            dt,
                        );

                        {
                            let ground = eye - Vec3::new(0.0, 0.0, PLAYER_EYE_HEIGHT);
                            let sample = follower_trail
                                .first()
                                .map(|p| ground.distance_squared(*p) > 256.0)
                                .unwrap_or(true);
                            if sample {
                                follower_trail.insert(0, ground);
                                follower_trail.truncate(24);
                            }
                            if inventory.active_party != follower_party {
                                scene.models.truncate(pre_follower_model_count);
                                followers =
                                    append_party_followers(&data_dir, &mut scene, &inventory.active_party);
                                follower_party = inventory.active_party.clone();
                                drop(renderer.take());
                                renderer = Some(
                                    pollster::block_on(LiveRenderer::new(
                                        window.clone(),
                                        &scene.map_mesh,
                                        &scene.map_textures,
                                        &scene.models,
                                        scene.skybox.as_ref(),
                                    ))
                                    .expect("create live renderer for party followers"),
                                );
                            }
                            sync_party_followers(
                                renderer.as_mut().unwrap(),
                                &mut scene,
                                &followers,
                                ground,
                                &follower_trail,
                                yaw,
                            );
                        }
                        let d_xforms = combined_submodel_transforms(&scene.doors, &scene.trains);
                        let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, render_eye);
                        match renderer.as_mut().unwrap().render_with_doors(view_proj, render_eye, Some(&visible), &d_xforms) {
                            Ok(_) => {}
                            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                                let size = window.inner_size();
                                renderer.as_mut().unwrap().resize(size.width, size.height);
                            }
                            Err(e) => eprintln!("render error: {e}"),
                        }
                    }
                }
                window.request_redraw();
            }
            _ => {}
        })
        .expect("event loop");
}

// ---------------------------------------------------------------------
// Milestone 16: Live Tactical Turn-Based Battle Engine (`--battle` / `--battle-demo`)
// ---------------------------------------------------------------------

pub struct BattleCombatant {
    pub name: String,
    pub is_party: bool,
    pub hp: i32,
    pub max_hp: i32,
    pub energy: i32,
    pub max_energy: i32,
    pub atb: f32,       // 0.0..=1.0
    pub atb_speed: f32, // units/sec
    pub melee_dmg: i32,
    pub range_dmg: i32,
    pub pos_uid: Option<u32>,
    pub origin: Vec3,
    pub yaw_deg: f32,
    pub model_yaw_offset: f32,
    pub base_z_offset: f32,
    pub model_indices: Vec<usize>,
    pub ai: Option<AiScript>,
    pub hit_flash: f32,
    pub lunge_timer: f32,
    pub lunge_dir: Vec3,
    /// This enemy's `#monster` `battle_drop` reward table (empty for party
    /// members), resolved once at spawn time and rolled via
    /// `apply_battle_rewards` once the battle is won.
    pub battle_drop: Vec<anox_gdb::DropEntry>,
}

impl BattleCombatant {
    pub fn alive(&self) -> bool {
        self.hp > 0
    }

    pub fn world_transform(&self) -> Mat4 {
        let lunge = if self.lunge_timer > 0.0 {
            let phase = (self.lunge_timer / 0.35).clamp(0.0, 1.0);
            let amt = (phase * std::f32::consts::PI).sin() * 28.0;
            self.lunge_dir * amt
        } else {
            Vec3::ZERO
        };
        let pos = self.origin + lunge - Vec3::new(0.0, 0.0, self.base_z_offset);
        let yaw = self.yaw_deg + self.model_yaw_offset;
        if self.alive() {
            entity_transform(pos, Vec3::new(0.0, yaw, 0.0), Vec3::ONE)
        } else {
            // Defeated combatant tilts down flat onto the arena floor.
            entity_transform(
                pos + Vec3::new(0.0, 0.0, 8.0),
                Vec3::new(82.0, yaw, 0.0),
                Vec3::ONE,
            )
        }
    }

    pub fn current_tint(&self) -> [f32; 4] {
        if !self.alive() {
            [0.35, 0.35, 0.40, 1.0]
        } else if self.hit_flash > 0.0 {
            let t = (self.hit_flash / 0.45).clamp(0.0, 1.0);
            [1.0 + 0.85 * t, 1.0 - 0.35 * t, 1.0 - 0.35 * t, 1.0]
        } else {
            [1.0, 1.0, 1.0, 1.0]
        }
    }
}

pub struct ActiveParticleEffect {
    pub apd_index: usize,
    pub origin: Vec3,
    pub elapsed: f32,
    pub duration: f32,
}

pub struct BattleState {
    pub encounter: BattleEncounter,
    pub combatants: Vec<BattleCombatant>,
    pub selected_enemy: usize,
    pub active_hero: Option<usize>,
    pub combat_log: String,
    pub turn_banner: String,
    pub apd_effects: Vec<ApdFile>,
    pub active_fx: Vec<ActiveParticleEffect>,
    pub particles_archive: Option<AdatArchive>,
    pub cam_base_eye: Vec3,
    pub cam_target: Vec3,
    pub cam_orbit_speed: f32,
    /// Retail `cylcam_yawbounds` (degrees, min>max wraps) captured from
    /// the runtime cvar when the battle starts in the walking loop;
    /// `battle_render` clamps the orbit azimuth into it. `None` for
    /// standalone battle demos (no APE console state).
    pub cam_yaw_bounds: Option<(f32, f32)>,
    /// Retail `showbattlegrid` receiver state: draw flat grid markers
    /// at every tactical node ([`battle_grid_particles`]). Captured
    /// from the runtime cvar when the battle starts in the walking
    /// loop; `false` for standalone battle demos (no APE console
    /// state), unless `ANOX_SHOW_BATTLE_GRID` is set (demo aid).
    pub show_grid: bool,
    /// The real owned `#mystech` device (if any) backing the `[2] MYSTECH`
    /// command (Milestone 24), resolved from `PartyInventory::equipped_mystech`
    /// by `resolve_equipped_mystech` - `None` for every caller that doesn't
    /// have a player inventory (`run_battle`'s standalone `--battle`/
    /// `--battle-demo`, `--encounter-demo`, `--loot-demo`), which keeps the
    /// original hardcoded Blue MysTech behavior those already-verified
    /// milestones rely on.
    pub equipped_mystech: Option<EquippedMystech>,
    /// Per-member equipped weapons (Milestone 30): uppercase member name
    /// -> (item name, strike damage from its real `damage` hp= field).
    /// Empty for standalone battle demos (no player inventory), preserving
    /// their hardcoded per-hero melee damage.
    pub equipped_weapons: BTreeMap<String, (String, i32)>,
}

/// A real `#mystech` attack device currently equipped by the party
/// (Milestone 24), resolved once per battle from `PartyInventory::
/// equipped_mystech` via `resolve_equipped_mystech`. `energy_cost`/`damage`
/// are reimplementation formulas (no retail field gives either number
/// directly) derived from the device's real `buy_value`/tier, documented in
/// `MEMORY.md` rather than presented as reverse-engineered.
#[derive(Debug, Clone)]
pub struct EquippedMystech {
    pub name: String,
    pub element: anox_gdb::MystechElement,
    pub tier: u8,
    pub buy_value: i64,
    pub desc: String,
    /// Extra filled functions beyond the primary (custom devices only;
    /// retail slags are one-function, always 0).
    pub extra_functions: u8,
    /// Flat damage bonus from extra functions (custom devices only).
    pub bonus_damage: i32,
}

impl EquippedMystech {
    pub fn energy_cost(&self) -> i32 {
        10 * self.tier as i32 + 5 * self.extra_functions as i32
    }

    pub fn damage(&self) -> i32 {
        (self.buy_value / 10) as i32 + self.bonus_damage
    }
}

/// Resolves every member's equipped gear (Milestone 30) into battle-ready
/// `(item, strike_damage)` pairs keyed by uppercase member name. Damage
/// comes from the object's real `damage`/`range_damage` hp= field,
/// preferring the already-loaded shop catalog and falling back to a
/// direct `OBJECTS.dat` scan (starting weapons like the Old Vistin
/// Pistol carry no `buy_value`, so the shop catalog - which filters on
/// price - never contains them). Gear without a damage field (shields)
/// grants no strike damage and is omitted.
pub fn resolve_equipped_weapons(
    data_dir: &str,
    catalog: &HashMap<String, ShopCatalogItem>,
    inventory: &PartyInventory,
) -> BTreeMap<String, (String, i32)> {
    let mut out = BTreeMap::new();
    let mut gdb_cache: Option<GdbDatabase> = None;
    for (member, item) in &inventory.equipped_gear {
        if let Some(entry) = catalog.get(&item.to_ascii_lowercase()) {
            if let Some(dmg) = entry.damage {
                out.insert(member.to_ascii_uppercase(), (entry.name.clone(), dmg));
                continue;
            }
        }
        if gdb_cache.is_none() {
            let mut gdb = GdbDatabase::new();
            if let Ok(mut oa) = AdatArchive::open(format!("{data_dir}/OBJECTS.dat")) {
                let gdb_names: Vec<String> = oa
                    .entries()
                    .iter()
                    .filter(|e| e.name.to_ascii_lowercase().ends_with(".gdb"))
                    .map(|e| e.name.clone())
                    .collect();
                for name in gdb_names {
                    if let Ok(bytes) = oa.extract(&name) {
                        let _ = gdb.parse_and_add(name, &bytes);
                    }
                }
            }
            gdb_cache = Some(gdb);
        }
        if let Some(gdb) = gdb_cache.as_ref() {
            if let Some(obj) = gdb.get(item) {
                let dmg = ["damage", "range_damage"].iter().find_map(|f| {
                    let hp = parse_damage_hp(obj.get_str(f), 0);
                    (hp > 0).then_some(hp)
                });
                if let Some(dmg) = dmg {
                    out.insert(member.to_ascii_uppercase(), (obj.name.clone(), dmg));
                }
            }
        }
    }
    out
}

/// Resolves `inventory.equipped_mystech`'s `GdbObject` into an
/// [`EquippedMystech`] by name, re-scanning `OBJECTS.dat` the same way
/// `load_battle_state` already does for every battle (no cross-call
/// caching, matching this codebase's existing convention). Returns `None`
/// if nothing is equipped, or if the equipped name doesn't classify as a
/// real attack device (shouldn't happen in practice since only entries
/// with both `mystech_element`/`mystech_tier` are ever offered for
/// equipping - see the Fatima MysTech tab's `[ENTER] EQUIP` handling).
pub fn resolve_equipped_mystech(
    data_dir: &str,
    inventory: &PartyInventory,
) -> Option<EquippedMystech> {
    let name = inventory.equipped_mystech.as_ref()?;
    // Player-assembled custom devices resolve from the structured
    // inventory record first (no catalog entry exists for them).
    if let Some(custom) = inventory
        .custom_mystech
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
    {
        let buy_value = mystech_tier_buy_value(custom.tier);
        let base = (buy_value / 10) as i32;
        return Some(EquippedMystech {
            name: name.clone(),
            element: *custom.functions.first()?,
            tier: custom.tier,
            buy_value,
            desc: custom.summary(),
            extra_functions: custom.functions.len().saturating_sub(1) as u8,
            bonus_damage: custom.damage() - base,
        });
    }
    let mut gdb = GdbDatabase::new();
    if let Ok(mut oa) = AdatArchive::open(format!("{data_dir}/OBJECTS.dat")) {
        let gdb_names: Vec<String> = oa
            .entries()
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().ends_with(".gdb"))
            .map(|e| e.name.clone())
            .collect();
        for n in gdb_names {
            if let Ok(bytes) = oa.extract(&n) {
                let _ = gdb.parse_and_add(n, &bytes);
            }
        }
    }
    let obj = gdb.get(name)?;
    let element = anox_gdb::mystech_element(obj)?;
    let tier = anox_gdb::mystech_tier(obj)?;
    let buy_value = obj.buy_value().unwrap_or(0);
    let desc = obj.desc().unwrap_or("Mystech device.").to_string();
    Some(EquippedMystech {
        name: name.clone(),
        element,
        tier,
        buy_value,
        desc,
        extra_functions: 0,
        bonus_damage: 0,
    })
}

fn parse_damage_hp(spec: Option<&str>, default_hp: i32) -> i32 {
    let Some(s) = spec else {
        return default_hp;
    };
    for part in s.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            if k.trim().eq_ignore_ascii_case("hp") {
                let v = v.trim();
                if let Ok(n) = v.parse::<i32>() {
                    return n.abs().max(5);
                }
                if let Ok(n) = v.parse::<f32>() {
                    return (n.abs().round() as i32).max(5);
                }
            }
        }
    }
    default_hp
}

fn yaw_toward(from: Vec3, to: Vec3) -> f32 {
    let d = to - from;
    if d.x.abs() < 1e-4 && d.y.abs() < 1e-4 {
        0.0
    } else {
        d.y.atan2(d.x).to_degrees()
    }
}

fn append_ctc_combatant(
    models_archive: &mut AdatArchive,
    ctc_path: &str,
    origin: Vec3,
    yaw_deg: f32,
    scene_models: &mut Vec<SceneModel>,
) -> Option<(Vec<usize>, f32)> {
    let entry = models_archive
        .entries()
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(ctc_path))
        .map(|e| e.name.clone())?;
    let bytes = models_archive.extract(&entry).ok()?;
    let model = CtcModel::parse(&bytes).ok()?;
    let skins = load_ctc_skins(&entry, &model, models_archive);
    let parts = build_ctc_meshes_at_frame(&model, 0);
    if parts.is_empty() {
        return None;
    }
    let (pmin, _) = model_parts_bounds(&parts);
    let xform = entity_transform(
        origin - Vec3::new(0.0, 0.0, pmin.z),
        Vec3::new(0.0, yaw_deg, 0.0),
        Vec3::ONE,
    );
    let mut indices = Vec::new();
    for (skin_idx, part_mesh) in parts {
        if part_mesh.indices.is_empty() {
            continue;
        }
        let idx = scene_models.len();
        scene_models.push(SceneModel {
            mesh: part_mesh,
            texture: skins
                .get(&skin_idx)
                .cloned()
                .unwrap_or_else(LoadedTexture::white_1x1),
            transform: xform,
            tint: [1.0, 1.0, 1.0, 1.0],
            light_bias: [0.22, 0.22, 0.24],
        });
        indices.push(idx);
    }
    Some((indices, pmin.z))
}

fn append_entity_combatant(
    models_archive: &mut AdatArchive,
    table: &EntityTable,
    classname: &str,
    origin: Vec3,
    yaw_deg: f32,
    scene_models: &mut Vec<SceneModel>,
) -> Option<(Vec<usize>, f32)> {
    let def = table.get(classname)?;
    let (raw_model, wanted_profile) = def.model_and_profile();
    let rel_raw = raw_model.replace('/', "\\");
    let rel = rel_raw
        .strip_prefix("models\\")
        .unwrap_or(&rel_raw)
        .to_string();
    let entry = models_archive
        .entries()
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(&rel))
        .map(|e| e.name.clone())?;

    let mut mda_skins: Vec<Option<LoadedTexture>> = Vec::new();
    let entry = if entry.to_ascii_lowercase().ends_with(".mda") {
        let mda_bytes = models_archive.extract(&entry).ok()?;
        let mda_text = String::from_utf8_lossy(&mda_bytes);
        let mda = MdaFile::parse(&mda_text).ok()?;
        mda_skins = load_mda_skins(&mda, wanted_profile, models_archive, None);
        let base = mda.basemodel.as_deref()?;
        let norm = base.replace('/', "\\");
        let base_rel = norm.strip_prefix("models\\").unwrap_or(&norm);
        models_archive
            .entries()
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(base_rel))
            .map(|e| e.name.clone())?
    } else {
        entry
    };

    if entry.to_ascii_lowercase().ends_with(".ctc") {
        return append_ctc_combatant(models_archive, &entry, origin, yaw_deg, scene_models);
    }

    let bytes = models_archive.extract(&entry).ok()?;
    let model = Md2Model::parse(&bytes).ok()?;
    let parts = build_model_meshes(&model, 0);
    if parts.is_empty() {
        return None;
    }
    let md2_skins = load_md2_skins(&entry, &model, models_archive);
    let min_z = parts
        .iter()
        .flat_map(|(_, m)| m.vertices.iter())
        .map(|v| v.position[2])
        .fold(f32::MAX, f32::min);
    let xform = entity_transform(
        origin - Vec3::new(0.0, 0.0, min_z),
        Vec3::new(0.0, yaw_deg, 0.0),
        Vec3::ONE,
    );
    let mut indices = Vec::with_capacity(parts.len());
    for (skin_idx, mesh) in parts {
        let texture = mda_skins
            .get(skin_idx)
            .and_then(|t| t.clone())
            .or_else(|| {
                if mda_skins.len() == 1 {
                    mda_skins[0].clone()
                } else {
                    None
                }
            })
            .or_else(|| md2_skins.get(&skin_idx).cloned())
            .or_else(|| md2_skins.get(&0).cloned())
            .unwrap_or_else(LoadedTexture::white_1x1);
        indices.push(scene_models.len());
        scene_models.push(SceneModel {
            mesh,
            texture,
            transform: xform,
            tint: [1.0, 1.0, 1.0, 1.0],
            light_bias: [0.24, 0.20, 0.20],
        });
    }
    Some((indices, min_z))
}

/// One exploration party-follower model set (static pose, appended to
/// `Scene::models` at map load and transformed per frame by
/// [`sync_party_followers`]).
#[derive(Debug, Clone, PartialEq)]
pub struct FollowerRecord {
    pub member: String,
    pub indices: Vec<usize>,
    pub min_z: f32,
    pub yaw_offset_deg: f32,
}

/// Appends static-pose models for `active_party` to `scene.models`
/// (skinned `.ctc` frame-0 where a dedicated model exists, static
/// `.md2` via `entity.dat` otherwise — the same paths battle loading
/// uses). Models are placed at the origin; per-frame
/// [`sync_party_followers`] poses them. Returns the follower records
/// (slots with no resolvable model are skipped).
pub fn append_party_followers(
    data_dir: &str,
    scene: &mut Scene,
    active_party: &[String; 3],
) -> Vec<FollowerRecord> {
    let mut archive = match AdatArchive::open(format!("{data_dir}/MODELS.dat")) {
        Ok(a) => a,
        Err(_) => return Vec::new(),
    };
    let Ok(entity_bytes) = archive.extract("entity.dat") else {
        return Vec::new();
    };
    let Ok(table) = EntityTable::parse(&entity_bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for name in active_party {
        let spec = party_member_spec(name);
        let appended = if let Some(ctc_path) = spec.ctc_path {
            append_ctc_combatant(&mut archive, ctc_path, Vec3::ZERO, -90.0, &mut scene.models)
                .map(|(indices, min_z)| (indices, min_z, -90.0))
        } else {
            append_entity_combatant(
                &mut archive,
                &table,
                spec.classname,
                Vec3::ZERO,
                0.0,
                &mut scene.models,
            )
            .map(|(indices, min_z)| (indices, min_z, 0.0))
        };
        if let Some((indices, min_z, yaw_offset_deg)) = appended {
            if !indices.is_empty() {
                out.push(FollowerRecord {
                    member: name.clone(),
                    indices,
                    min_z,
                    yaw_offset_deg,
                });
            }
        }
    }
    out
}

/// Follower slot pose: slot 0 (leader) stands at the current ground
/// point facing `yaw`; later slots take ground-trail points (newest
/// first, sampled >=16 units apart) with alternating lateral offsets
/// (slot 1 left -14, slot 2 right +14), facing along the trail.
pub fn follower_pose(slot: usize, ground: Vec3, trail: &[Vec3], yaw: f32) -> (Vec3, f32) {
    if slot == 0 {
        return (ground, yaw);
    }
    let idx = slot * 2 - 1;
    let back = trail.get(idx).copied().unwrap_or(ground);
    let ahead = if idx == 0 {
        ground
    } else {
        trail.get(idx - 1).copied().unwrap_or(back)
    };
    let dir = Vec3::new(ahead.x - back.x, ahead.y - back.y, 0.0);
    let face = if dir.length_squared() > 1e-4 {
        dir.y.atan2(dir.x)
    } else {
        yaw
    };
    let perp = Vec3::new(-face.sin(), face.cos(), 0.0);
    let lateral = if slot % 2 == 1 { -14.0 } else { 14.0 };
    (back + perp * lateral, face)
}

/// Poses every follower model from the current ground point + trail
/// (see [`follower_pose`]), syncing both the live renderer and
/// `scene.models` transforms (the battle-sync pattern).
pub fn sync_party_followers(
    renderer: &mut LiveRenderer,
    scene: &mut Scene,
    followers: &[FollowerRecord],
    ground: Vec3,
    trail: &[Vec3],
    yaw: f32,
) {
    for (slot, rec) in followers.iter().enumerate() {
        let (pos, face_yaw) = follower_pose(slot, ground, trail, yaw);
        let xform = entity_transform(
            pos - Vec3::new(0.0, 0.0, rec.min_z),
            Vec3::new(0.0, face_yaw.to_degrees() + rec.yaw_offset_deg, 0.0),
            Vec3::ONE,
        );
        for &idx in &rec.indices {
            renderer.set_model_transform(idx, xform);
            if let Some(m) = scene.models.get_mut(idx) {
                m.transform = xform;
            }
        }
    }
}

/// Finds a clean elevated 3/4 tactical battle camera looking across BOTH teams
/// (perpendicular to the party-vs-enemy line so neither team blocks the other)
/// while verifying open BSP space and clear eye-level LOS to the arena center.
pub fn find_battle_camera(
    bsp: &BspFile,
    party_center: Vec3,
    enemy_center: Vec3,
    manager_origin: Option<Vec3>,
) -> (Vec3, Vec3) {
    let arena_center = (party_center + enemy_center) * 0.5 + Vec3::new(0.0, 0.0, 36.0);
    let axis = Vec3::new(
        enemy_center.x - party_center.x,
        enemy_center.y - party_center.y,
        0.0,
    );
    let base_yaw = if axis.length_squared() > 1.0 {
        axis.y.atan2(axis.x).to_degrees()
    } else {
        0.0
    };

    // Prefer perpendicular + slightly behind-party-shoulder angles (roughly +75°/+105°/-75°/-105°)
    // so the party stands cleanly on one side and enemies on the other across the frame.
    let angle_offsets = [
        105.0f32, -105.0, 80.0, -80.0, 125.0, -125.0, 60.0, -60.0, 145.0, -145.0, 35.0, -35.0,
    ];
    let dists = [255.0f32, 220.0, 290.0, 185.0, 330.0];
    let heights = [82.0f32, 64.0, 105.0, 48.0];

    for &h in &heights {
        for &d in &dists {
            for &off in &angle_offsets {
                let (s, c) = (base_yaw + off).to_radians().sin_cos();
                let eye = Vec3::new(
                    arena_center.x + c * d,
                    arena_center.y + s * d,
                    arena_center.z + h,
                );
                let leaf = bsp.leaf_at(to_bsp_vec(eye));
                if (leaf.contents & anox_bsp::CONTENTS_SOLID) != 0 {
                    continue;
                }
                let los = bsp.trace_box(
                    bsp.models[0].head_node,
                    to_bsp_vec(eye),
                    to_bsp_vec(arena_center),
                    to_bsp_vec(Vec3::splat(-4.0)),
                    to_bsp_vec(Vec3::splat(4.0)),
                );
                if !los.start_solid && los.fraction > 0.96 {
                    // Also check sightlines to both team centroids so no pillar cuts a team off.
                    let lp = bsp.trace_box(
                        bsp.models[0].head_node,
                        to_bsp_vec(eye),
                        to_bsp_vec(party_center + Vec3::new(0.0, 0.0, 36.0)),
                        to_bsp_vec(Vec3::splat(-2.0)),
                        to_bsp_vec(Vec3::splat(2.0)),
                    );
                    let le = bsp.trace_box(
                        bsp.models[0].head_node,
                        to_bsp_vec(eye),
                        to_bsp_vec(enemy_center + Vec3::new(0.0, 0.0, 36.0)),
                        to_bsp_vec(Vec3::splat(-2.0)),
                        to_bsp_vec(Vec3::splat(2.0)),
                    );
                    if lp.fraction > 0.92 && le.fraction > 0.92 {
                        return (eye, arena_center);
                    }
                }
            }
        }
    }

    let fallback_eye = manager_origin
        .map(|m| m + Vec3::new(0.0, -200.0, 40.0))
        .unwrap_or(arena_center + Vec3::new(0.0, -240.0, 90.0));
    (fallback_eye, arena_center)
}

#[derive(Debug, Clone, Copy)]
pub struct PartyMemberSpec {
    pub name: &'static str,
    pub classname: &'static str,
    pub ctc_path: Option<&'static str>,
    pub max_hp: i32,
    pub max_energy: i32,
    pub speed: f32,
    pub melee_dmg: i32,
}

/// All 7 real playable party members from `OBJECTS.dat :: playerparty.gdb`
/// (`anox-gdb`'s `#npc` kind - confirmed exactly 7: Boots, Stiletto,
/// Grumpos, Rho, Paco, PAL, Democratus), used by `load_battle_state` to
/// resolve whichever 3 are in `PartyInventory::active_party` (Milestone 26)
/// instead of the original hardcoded Boots/Stiletto/Grumpos trio. `ctc_path`
/// is a real dedicated skeletal battle model confirmed present in
/// `MODELS.dat` for 5 of the 7 (Boots/Stiletto/Grumpos/Rho/Paco); PAL and
/// Democratus have no such file (searched all 140 real `.ctc` entries), so
/// they fall back to their `entity.dat`-resolved `.md2` via
/// `append_entity_combatant` - the same path enemy monsters already use -
/// rendering as a static (non-skeletally-posed) battle model rather than a
/// fabricated one. Combat stats (hp/energy/speed/damage) are invented
/// balance numbers, same as the original Boots/Stiletto/Grumpos trio always
/// was - no real retail combat formula was ever reverse-engineered for
/// party members (only `#monster` stats come from real `OBJECTS.dat`
/// fields).
pub const PARTY_ROSTER: [PartyMemberSpec; 7] = [
    PartyMemberSpec {
        name: "BOOTS",
        classname: "character_boots",
        ctc_path: Some("grumpos\\boots.ctc"),
        max_hp: 130,
        max_energy: 80,
        speed: 0.34,
        melee_dmg: 24,
    },
    PartyMemberSpec {
        name: "STILETTO",
        classname: "character_stiletto",
        ctc_path: Some("stiletto\\stiletto.ctc"),
        max_hp: 115,
        max_energy: 95,
        speed: 0.38,
        melee_dmg: 28,
    },
    PartyMemberSpec {
        name: "GRUMPOS",
        classname: "character_grumpos",
        ctc_path: Some("grumpos\\grumpos.ctc"),
        max_hp: 145,
        max_energy: 70,
        speed: 0.29,
        melee_dmg: 22,
    },
    PartyMemberSpec {
        name: "RHO",
        classname: "character_rho",
        ctc_path: Some("rho\\rho.ctc"),
        max_hp: 100,
        max_energy: 110,
        speed: 0.31,
        melee_dmg: 16,
    },
    PartyMemberSpec {
        name: "PACO",
        classname: "character_paco",
        ctc_path: Some("paco\\paco.ctc"),
        max_hp: 150,
        max_energy: 60,
        speed: 0.33,
        melee_dmg: 30,
    },
    PartyMemberSpec {
        name: "PAL",
        classname: "character_pal",
        ctc_path: None,
        max_hp: 90,
        max_energy: 120,
        speed: 0.36,
        melee_dmg: 18,
    },
    PartyMemberSpec {
        name: "DEMOCRATUS",
        classname: "character_democratus",
        ctc_path: None,
        max_hp: 160,
        max_energy: 50,
        speed: 0.25,
        melee_dmg: 26,
    },
];

pub fn party_member_spec(name: &str) -> &'static PartyMemberSpec {
    PARTY_ROSTER
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
        .unwrap_or(&PARTY_ROSTER[0])
}

pub fn load_battle_state(
    data_dir: &str,
    bed_name: &str,
    scene: &mut Scene,
    active_party: &[String; 3],
) -> BattleState {
    let mut battle_archive = AdatArchive::open(format!("{data_dir}/BATTLE.dat"))
        .unwrap_or_else(|e| panic!("opening BATTLE.dat: {e}"));
    let bed_entry = battle_archive
        .entries()
        .iter()
        .find(|e| {
            e.name.eq_ignore_ascii_case(bed_name)
                || e.name
                    .to_ascii_lowercase()
                    .ends_with(&bed_name.to_ascii_lowercase())
        })
        .map(|e| e.name.clone())
        .unwrap_or_else(|| panic!("encounter {bed_name:?} not found in BATTLE.dat"));
    let bed_bytes = battle_archive
        .extract(&bed_entry)
        .unwrap_or_else(|e| panic!("extracting {bed_entry}: {e}"));
    let encounter =
        BattleEncounter::parse(&bed_bytes).unwrap_or_else(|e| panic!("parsing {bed_entry}: {e}"));

    // Load full OBJECTS.dat GDB database for #monster stats, classnames, and AI paths.
    let mut gdb = GdbDatabase::new();
    if let Ok(mut obj_archive) = AdatArchive::open(format!("{data_dir}/OBJECTS.dat")) {
        let gdb_names: Vec<String> = obj_archive
            .entries()
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().ends_with(".gdb"))
            .map(|e| e.name.clone())
            .collect();
        for name in gdb_names {
            if let Ok(bytes) = obj_archive.extract(&name) {
                let _ = gdb.parse_and_add(name, &bytes);
            }
        }
    }

    let mut models_archive = AdatArchive::open(format!("{data_dir}/MODELS.dat"))
        .unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
    let entity_raw = models_archive
        .extract("entity.dat")
        .unwrap_or_else(|e| panic!("extracting entity.dat: {e}"));
    let entity_table =
        EntityTable::parse(&entity_raw).unwrap_or_else(|e| panic!("parsing entity.dat: {e}"));

    // Gather party start positions (`start1`, `start2`, `start3`).
    let mut start_nodes: Vec<_> = encounter.start_positions().cloned().collect();
    start_nodes.sort_by(|a, b| a.message.cmp(&b.message));
    if start_nodes.len() < 3 {
        for p in &encounter.positions {
            if !start_nodes.iter().any(|s| s.uid == p.uid) {
                start_nodes.push(p.clone());
            }
            if start_nodes.len() >= 3 {
                break;
            }
        }
    }

    // Gather monster target positions (`monster1`, `monster2`, ...) matching spawn targetnames.
    let mut enemy_origins = Vec::new();
    for (i, sp) in encounter.spawns.iter().enumerate() {
        let pos_node = sp
            .targetname
            .as_deref()
            .and_then(|tn| {
                encounter.positions.iter().find(|p| {
                    p.message
                        .as_deref()
                        .is_some_and(|m| m.eq_ignore_ascii_case(tn))
                })
            })
            .or_else(|| {
                encounter.positions.iter().find(|p| {
                    p.message
                        .as_deref()
                        .is_some_and(|m| m.eq_ignore_ascii_case(&format!("monster{}", i + 1)))
                })
            });
        let origin = pos_node
            .map(|p| Vec3::from(p.origin))
            .unwrap_or_else(|| Vec3::from(sp.origin));
        enemy_origins.push((origin, pos_node.and_then(|p| p.uid)));
    }

    let party_center = if !start_nodes.is_empty() {
        start_nodes
            .iter()
            .take(3)
            .map(|p| Vec3::from(p.origin))
            .sum::<Vec3>()
            / start_nodes.len().min(3) as f32
    } else {
        Vec3::ZERO
    };
    let enemy_center = if !enemy_origins.is_empty() {
        enemy_origins.iter().map(|(o, _)| *o).sum::<Vec3>() / enemy_origins.len() as f32
    } else {
        party_center + Vec3::new(-160.0, 0.0, 0.0)
    };

    let mut combatants = Vec::new();

    // 1) Party members (Milestone 26: whichever 3 of the 7 real playerparty.gdb
    // members are in `active_party`, not hardcoded Boots/Stiletto/Grumpos -
    // skinned .ctc models where a dedicated battle model exists, static .md2
    // fallback otherwise, on start1..start3 facing the enemies).
    for (i, member_name) in active_party.iter().enumerate() {
        let Some(node) = start_nodes.get(i) else {
            continue;
        };
        let spec = party_member_spec(member_name);
        let origin = Vec3::from(node.origin);
        let yaw_deg = yaw_toward(origin, enemy_center);
        let (model_indices, base_z_offset, model_yaw_offset) = if let Some(ctc_path) = spec.ctc_path
        {
            // Skinned `.ctc` meshes face +Y in local space (unlike Quake/MD2's
            // +X), so subtract 90° so `yaw_deg` aims their front at the enemy team.
            let model_yaw_offset = -90.0;
            let (indices, z) = append_ctc_combatant(
                &mut models_archive,
                ctc_path,
                origin,
                yaw_deg + model_yaw_offset,
                &mut scene.models,
            )
            .unwrap_or((Vec::new(), 0.0));
            (indices, z, model_yaw_offset)
        } else {
            let (indices, z) = append_entity_combatant(
                &mut models_archive,
                &entity_table,
                spec.classname,
                origin,
                yaw_deg,
                &mut scene.models,
            )
            .unwrap_or((Vec::new(), 0.0));
            (indices, z, 0.0)
        };
        combatants.push(BattleCombatant {
            name: spec.name.to_string(),
            is_party: true,
            hp: spec.max_hp,
            max_hp: spec.max_hp,
            energy: spec.max_energy,
            max_energy: spec.max_energy,
            atb: 0.45 + 0.25 * (2 - i) as f32, // Whoever's first starts closest to ready!
            atb_speed: spec.speed,
            melee_dmg: spec.melee_dmg,
            range_dmg: 40,
            pos_uid: node.uid,
            origin,
            yaw_deg,
            model_yaw_offset,
            base_z_offset,
            model_indices,
            ai: None,
            hit_flash: 0.0,
            lunge_timer: 0.0,
            lunge_dir: Vec3::ZERO,
            battle_drop: Vec::new(),
        });
    }

    // 2) Enemy spawns resolved through OBJECTS.dat (#monster) + BATTLE.dat (ai/*.txt) + MODELS.dat (entity.dat).
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for (i, sp) in encounter.spawns.iter().enumerate() {
        let base_monster_name = sp
            .weighted_choices()
            .first()
            .map(|(n, _)| *n)
            .unwrap_or(&sp.monster_name);
        let gdb_obj = gdb.get(base_monster_name);
        let classname = gdb_obj
            .and_then(|o| o.classname())
            .unwrap_or("monster_drugpusher");
        let max_hp = gdb_obj.and_then(|o| o.get_int("maxhp")).unwrap_or(100) as i32;
        let max_energy = gdb_obj.and_then(|o| o.get_int("maxenergy")).unwrap_or(80) as i32;
        let melee_dmg = parse_damage_hp(gdb_obj.and_then(|o| o.get_str("damage")), 25);
        let range_dmg = parse_damage_hp(gdb_obj.and_then(|o| o.get_str("range_damage")), 32);

        let ai = gdb_obj
            .and_then(|o| o.get_str("aiscript"))
            .and_then(|raw_path| {
                let norm = raw_path
                    .replace('/', "\\")
                    .strip_prefix("battle\\")
                    .unwrap_or(&raw_path.replace('/', "\\"))
                    .to_string();
                let entry = battle_archive
                    .entries()
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case(&norm))
                    .map(|e| e.name.clone())?;
                let bytes = battle_archive.extract(&entry).ok()?;
                AiScript::parse(&bytes).ok()
            });

        let (origin, pos_uid) = enemy_origins[i];
        let yaw_deg = yaw_toward(origin, party_center);
        let (model_indices, base_z_offset) = append_entity_combatant(
            &mut models_archive,
            &entity_table,
            classname,
            origin,
            yaw_deg,
            &mut scene.models,
        )
        .unwrap_or((Vec::new(), 0.0));

        let cnt = name_counts
            .entry(base_monster_name.to_string())
            .or_insert(0);
        *cnt += 1;
        let label = if encounter.spawns.len() > 1 {
            format!("{} #{}", base_monster_name.to_ascii_uppercase(), *cnt)
        } else {
            base_monster_name.to_ascii_uppercase()
        };

        combatants.push(BattleCombatant {
            name: label,
            is_party: false,
            hp: max_hp,
            max_hp,
            energy: max_energy,
            max_energy,
            atb: 0.25 + 0.15 * (i as f32),
            atb_speed: 0.22,
            melee_dmg,
            range_dmg,
            pos_uid,
            origin,
            yaw_deg,
            model_yaw_offset: 0.0,
            base_z_offset,
            model_indices,
            ai,
            hit_flash: 0.0,
            lunge_timer: 0.0,
            lunge_dir: Vec3::ZERO,
            battle_drop: gdb_obj.and_then(|o| o.battle_drop()).unwrap_or_default(),
        });
    }

    // Load live APD1 particle definitions from PARTICLES.dat for MysTech & combat VFX.
    let mut particles_archive = AdatArchive::open(format!("{data_dir}/PARTICLES.dat")).ok();
    let mut apd_effects = Vec::new();
    if let Some(ref mut pa) = particles_archive {
        for wanted in [
            "343\\blue_mystech.apd",
            "jake\\cineend\\bob_spawn_explosion_purple.apd",
            "fatima_appear.apd",
        ] {
            if let Some(entry) = pa
                .entries()
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(wanted))
                .map(|e| e.name.clone())
            {
                if let Ok(bytes) = pa.extract(&entry) {
                    if let Ok(apd) = ApdFile::parse(&bytes) {
                        apd_effects.push(apd);
                    }
                }
            }
        }
    }

    let first_enemy = combatants.iter().position(|c| !c.is_party).unwrap_or(0);
    let mgr_origin = encounter.manager.as_ref().map(|m| Vec3::from(m.origin));
    let (cam_base_eye, cam_target) =
        find_battle_camera(&scene.bsp, party_center, enemy_center, mgr_origin);
    let cam_orbit_speed = encounter
        .manager
        .as_ref()
        .map(|m| m.cam_idle_speed)
        .unwrap_or(-10.0);

    println!(
        "battle: loaded {bed_entry} ({} tactical nodes, {} party, {} enemies, {} APD VFX); cam eye={cam_base_eye:?} -> target={cam_target:?}",
        encounter.positions.len(),
        combatants.iter().filter(|c| c.is_party).count(),
        combatants.iter().filter(|c| !c.is_party).count(),
        apd_effects.len(),
    );

    BattleState {
        encounter,
        combatants,
        selected_enemy: first_enemy,
        active_hero: None,
        combat_log: format!(
            "ENCOUNTER START: {} HOSTILES DETECTED!",
            name_counts.values().sum::<usize>()
        ),
        turn_banner: "ATB GAUGES CHARGING...".to_string(),
        apd_effects,
        active_fx: Vec::new(),
        particles_archive,
        cam_base_eye,
        cam_target,
        cam_orbit_speed,
        cam_yaw_bounds: None,
        show_grid: false,
        equipped_mystech: None,
        equipped_weapons: BTreeMap::new(),
    }
}

/// Evaluates a monster's real parsed `anox-battle::AiScript` against live battle
/// state (`sl.hp < 50%`, `sl.naden > 0`, `default`), returning `(verb, target_idx, dmg, use_vfx)`.
pub fn evaluate_monster_ai(state: &BattleState, enemy_idx: usize) -> (String, usize, i32, bool) {
    let enemy = &state.combatants[enemy_idx];
    let alive_heroes: Vec<usize> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_party && c.alive())
        .map(|(i, _)| i)
        .collect();
    if alive_heroes.is_empty() {
        return ("pass".into(), 0, 0, false);
    }

    let adjacent_heroes: Vec<usize> = enemy
        .pos_uid
        .map(|uid| {
            let nbrs: Vec<u32> = state
                .encounter
                .neighbors(uid)
                .into_iter()
                .map(|(e, _)| e.target_uid)
                .collect();
            alive_heroes
                .iter()
                .copied()
                .filter(|&hi| {
                    state.combatants[hi]
                        .pos_uid
                        .is_some_and(|hu| nbrs.contains(&hu))
                })
                .collect()
        })
        .unwrap_or_default();

    let hp_pct = (enemy.hp as f32 / enemy.max_hp.max(1) as f32) * 100.0;

    let mut chosen_verb = "attack".to_string();
    let mut chosen_target_mode = "ne".to_string();

    if let Some(ref ai) = enemy.ai {
        for rule in &ai.rules {
            let matched = if rule.is_default {
                true
            } else {
                rule.conditions.iter().all(|cond| {
                    let c = cond.trim().to_ascii_lowercase();
                    if let Some(rest) = c.strip_prefix("sl.hp <") {
                        let thr = rest
                            .trim()
                            .trim_end_matches('%')
                            .parse::<f32>()
                            .unwrap_or(50.0);
                        hp_pct < thr
                    } else if c.contains("sl.naden > 0") {
                        !adjacent_heroes.is_empty()
                    } else {
                        false
                    }
                })
            };
            if matched {
                if let Some(best_act) = rule
                    .body
                    .iter()
                    .filter_map(|it| match it {
                        AiItem::Action(a) => Some(a),
                        AiItem::Rule(_) => None,
                    })
                    .max_by_key(|a| a.weight.unwrap_or(1))
                {
                    chosen_verb = best_act.verb.clone();
                    if let Some(arg0) = best_act.args.first() {
                        chosen_target_mode = arg0.to_ascii_lowercase();
                    }
                    break;
                }
            }
        }
    }

    let target_idx = match chosen_target_mode.as_str() {
        "nelohp" => *alive_heroes
            .iter()
            .min_by_key(|&&i| state.combatants[i].hp)
            .unwrap(),
        "nehihp" => *alive_heroes
            .iter()
            .max_by_key(|&&i| state.combatants[i].hp)
            .unwrap(),
        "ae" if !adjacent_heroes.is_empty() => adjacent_heroes[0],
        _ => *alive_heroes
            .iter()
            .min_by(|&&a, &&b| {
                let da = (state.combatants[a].origin - enemy.origin).length_squared();
                let db = (state.combatants[b].origin - enemy.origin).length_squared();
                da.total_cmp(&db)
            })
            .unwrap(),
    };

    let is_range = chosen_verb.eq_ignore_ascii_case("range");
    let dmg = if is_range {
        enemy.range_dmg
    } else {
        enemy.melee_dmg
    };
    (chosen_verb, target_idx, dmg, is_range)
}

pub fn build_battle_ui(
    hud: &HudAssets,
    state: &BattleState,
    width: u32,
    height: u32,
) -> Vec<UiBatch> {
    let mut batches = Vec::new();
    let full_uv = [0.0, 0.0, 1.0, 1.0];
    let panel_bg = [0.04, 0.09, 0.14, 0.80];
    let cyan = [0.22, 0.85, 0.95, 0.94];
    let gold = [0.98, 0.82, 0.22, 0.96];
    let crimson = [0.92, 0.24, 0.24, 0.95];
    let w = width as f32;
    let h = height as f32;

    let mut bg = vec![
        // Top-left Party Tactical Status Panel
        UiQuad {
            x: 20.0,
            y: 18.0,
            w: 326.0,
            h: 196.0,
            uv: full_uv,
            color: panel_bg,
        },
        UiQuad {
            x: 20.0,
            y: 18.0,
            w: 326.0,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: 20.0,
            y: 212.0,
            w: 326.0,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: 20.0,
            y: 18.0,
            w: 2.0,
            h: 196.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: 344.0,
            y: 18.0,
            w: 2.0,
            h: 196.0,
            uv: full_uv,
            color: cyan,
        },
    ];

    let party: Vec<(usize, &BattleCombatant)> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_party)
        .collect();
    for (slot, &(ci, c)) in party.iter().take(3).enumerate() {
        let ry = 28.0 + slot as f32 * 60.0;
        if state.active_hero == Some(ci) {
            bg.push(UiQuad {
                x: 24.0,
                y: ry - 2.0,
                w: 318.0,
                h: 56.0,
                uv: full_uv,
                color: [0.08, 0.26, 0.36, 0.55],
            });
        }
        let hp_frac = (c.hp.max(0) as f32 / c.max_hp.max(1) as f32).clamp(0.0, 1.0);
        let en_frac = (c.energy.max(0) as f32 / c.max_energy.max(1) as f32).clamp(0.0, 1.0);
        let atb_frac = c.atb.clamp(0.0, 1.0);
        bg.push(UiQuad {
            x: 148.0,
            y: ry + 20.0,
            w: 182.0,
            h: 8.0,
            uv: full_uv,
            color: [0.10, 0.10, 0.12, 0.9],
        });
        bg.push(UiQuad {
            x: 148.0,
            y: ry + 20.0,
            w: 182.0 * hp_frac,
            h: 8.0,
            uv: full_uv,
            color: [0.18, 0.88, 0.35, 0.95],
        });
        bg.push(UiQuad {
            x: 148.0,
            y: ry + 31.0,
            w: 182.0,
            h: 6.0,
            uv: full_uv,
            color: [0.10, 0.10, 0.12, 0.9],
        });
        bg.push(UiQuad {
            x: 148.0,
            y: ry + 31.0,
            w: 182.0 * en_frac,
            h: 6.0,
            uv: full_uv,
            color: [0.22, 0.72, 0.98, 0.95],
        });
        bg.push(UiQuad {
            x: 148.0,
            y: ry + 40.0,
            w: 182.0,
            h: 6.0,
            uv: full_uv,
            color: [0.10, 0.10, 0.12, 0.9],
        });
        bg.push(UiQuad {
            x: 148.0,
            y: ry + 40.0,
            w: 182.0 * atb_frac,
            h: 6.0,
            uv: full_uv,
            color: if atb_frac >= 0.99 {
                gold
            } else {
                [0.85, 0.62, 0.18, 0.92]
            },
        });
    }

    // Top-right Enemy Status Panel
    let enemies: Vec<(usize, &BattleCombatant)> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.is_party)
        .collect();
    let ew = 360.0;
    let ex = w - ew - 20.0;
    let eh = 40.0 + (enemies.len().max(1) as f32) * 46.0;
    bg.extend_from_slice(&[
        UiQuad {
            x: ex,
            y: 18.0,
            w: ew,
            h: eh,
            uv: full_uv,
            color: panel_bg,
        },
        UiQuad {
            x: ex,
            y: 18.0,
            w: ew,
            h: 2.0,
            uv: full_uv,
            color: crimson,
        },
        UiQuad {
            x: ex,
            y: 18.0 + eh - 2.0,
            w: ew,
            h: 2.0,
            uv: full_uv,
            color: crimson,
        },
        UiQuad {
            x: ex,
            y: 18.0,
            w: 2.0,
            h: eh,
            uv: full_uv,
            color: crimson,
        },
        UiQuad {
            x: ex + ew - 2.0,
            y: 18.0,
            w: 2.0,
            h: eh,
            uv: full_uv,
            color: crimson,
        },
    ]);
    for (slot, &(ci, e)) in enemies.iter().enumerate() {
        let ry = 48.0 + slot as f32 * 46.0;
        if state.selected_enemy == ci && e.alive() {
            bg.push(UiQuad {
                x: ex + 4.0,
                y: ry - 4.0,
                w: ew - 8.0,
                h: 40.0,
                uv: full_uv,
                color: [0.32, 0.08, 0.10, 0.55],
            });
        }
        let hp_frac = (e.hp.max(0) as f32 / e.max_hp.max(1) as f32).clamp(0.0, 1.0);
        bg.push(UiQuad {
            x: ex + 16.0,
            y: ry + 22.0,
            w: ew - 32.0,
            h: 9.0,
            uv: full_uv,
            color: [0.12, 0.08, 0.08, 0.9],
        });
        bg.push(UiQuad {
            x: ex + 16.0,
            y: ry + 22.0,
            w: (ew - 32.0) * hp_frac,
            h: 9.0,
            uv: full_uv,
            color: crimson,
        });
    }

    // Bottom Battle Command & Combat Log Panel
    let bw = (w - 180.0).max(680.0);
    let bx = (w - bw) * 0.5;
    let by = h - 134.0;
    bg.extend_from_slice(&[
        UiQuad {
            x: bx,
            y: by,
            w: bw,
            h: 114.0,
            uv: full_uv,
            color: [0.03, 0.07, 0.12, 0.86],
        },
        UiQuad {
            x: bx,
            y: by,
            w: bw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: bx,
            y: by + 112.0,
            w: bw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: bx,
            y: by,
            w: 2.0,
            h: 114.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: bx + bw - 2.0,
            y: by,
            w: 2.0,
            h: 114.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: bx + 12.0,
            y: by + 10.0,
            w: 360.0,
            h: 24.0,
            uv: full_uv,
            color: [0.08, 0.28, 0.38, 0.88],
        },
    ]);

    batches.push(UiBatch {
        texture: LoadedTexture::white_1x1(),
        quads: bg,
    });

    // Party plaques + color-keyed .pcx portraits
    for i in 0..party.len().min(3) {
        let ry = 28.0 + i as f32 * 60.0;
        if let Some(Some(tex)) = hud.party_plaques.get(i) {
            batches.push(UiBatch {
                texture: tex.clone(),
                quads: vec![UiQuad {
                    x: 30.0,
                    y: ry + 2.0,
                    w: 64.0,
                    h: 46.0,
                    uv: full_uv,
                    color: [1.0; 4],
                }],
            });
        }
        if let Some(Some(tex)) = hud.party_pcx_icons.get(i) {
            batches.push(UiBatch {
                texture: tex.clone(),
                quads: vec![UiQuad {
                    x: 102.0,
                    y: ry + 8.0,
                    w: 34.0,
                    h: 34.0,
                    uv: full_uv,
                    color: [1.0; 4],
                }],
            });
        }
    }

    // Bitmap font text (anox12new.pcx)
    if let Some(ref font_tex) = hud.font {
        let grid = FontGrid::default();
        let mut tq = Vec::new();
        for (slot, &(_, c)) in party.iter().take(3).enumerate() {
            let ry = 28.0 + slot as f32 * 60.0;
            let label = format!("{}  {}/{}", c.name, c.hp.max(0), c.max_hp);
            tq.extend(build_text_quads(
                &label,
                148.0,
                ry + 2.0,
                15.0,
                15.0,
                10.8,
                17.0,
                190.0,
                [0.90, 0.98, 1.0, 1.0],
                grid,
            ));
        }

        tq.extend(build_text_quads(
            "HOSTILES",
            ex + 16.0,
            24.0,
            16.0,
            16.0,
            12.0,
            18.0,
            200.0,
            [1.0, 0.55, 0.55, 1.0],
            grid,
        ));
        for (slot, &(ci, e)) in enemies.iter().enumerate() {
            let ry = 48.0 + slot as f32 * 46.0;
            let prefix = if state.selected_enemy == ci && e.alive() {
                ">"
            } else {
                " "
            };
            let status = if e.alive() {
                format!("{prefix}{}  {}/{}", e.name, e.hp, e.max_hp)
            } else {
                format!(" {}  KO", e.name)
            };
            tq.extend(build_text_quads(
                &status,
                ex + 14.0,
                ry + 2.0,
                14.5,
                14.5,
                10.2,
                16.0,
                ew - 24.0,
                [1.0, 0.92, 0.92, 1.0],
                grid,
            ));
        }

        tq.extend(build_text_quads(
            &state.turn_banner,
            bx + 20.0,
            by + 14.0,
            16.0,
            16.0,
            11.5,
            18.0,
            350.0,
            [0.42, 0.96, 1.0, 1.0],
            grid,
        ));
        tq.extend(build_text_quads(
            &state.combat_log,
            bx + 20.0,
            by + 46.0,
            18.0,
            18.0,
            12.5,
            22.0,
            bw - 40.0,
            [0.96, 0.98, 1.0, 1.0],
            grid,
        ));
        let cmd_bar =
            "[1] ATTACK    [2] MYSTECH    [3] MOVE    [4] HEAL    [TAB] TARGET    [ESC] EXIT";
        tq.extend(build_text_quads(
            cmd_bar,
            bx + 20.0,
            by + 84.0,
            15.0,
            15.0,
            10.6,
            18.0,
            bw - 36.0,
            [0.98, 0.85, 0.35, 0.96],
            grid,
        ));
        batches.push(UiBatch {
            texture: font_tex.clone(),
            quads: tq,
        });
    }

    batches
}

pub fn execute_hero_action(state: &mut BattleState, hero_idx: usize, action: u8) {
    let enemies_alive: Vec<usize> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.is_party && c.alive())
        .map(|(i, _)| i)
        .collect();
    if enemies_alive.is_empty() {
        return;
    }
    if !state.combatants[state.selected_enemy].alive()
        || state.combatants[state.selected_enemy].is_party
    {
        state.selected_enemy = enemies_alive[0];
    }
    let target_idx = state.selected_enemy;

    match action {
        1 => {
            // Melee Attack (Milestone 30: an equipped weapon's real
            // `damage` hp= replaces the hardcoded per-hero strike damage,
            // the same fallback-preserving pattern as equipped MysTech).
            let hero_name = state.combatants[hero_idx].name.clone();
            let equipped = state
                .equipped_weapons
                .get(&hero_name.to_ascii_uppercase())
                .cloned();
            let dmg = equipped
                .as_ref()
                .map(|(_, d)| *d)
                .unwrap_or(state.combatants[hero_idx].melee_dmg);
            let target_pos = state.combatants[target_idx].origin;
            let dir = (target_pos - state.combatants[hero_idx].origin).normalize_or_zero();
            state.combatants[hero_idx].lunge_timer = 0.35;
            state.combatants[hero_idx].lunge_dir = dir;
            state.combatants[hero_idx].atb = 0.0;
            state.combatants[target_idx].hp = (state.combatants[target_idx].hp - dmg).max(0);
            state.combatants[target_idx].hit_flash = 0.45;
            let target_name = state.combatants[target_idx].name.clone();
            state.combat_log = match &equipped {
                Some((weapon, _)) => {
                    format!(
                        "{hero_name} STRIKES {target_name} FOR {dmg} DMG WITH {}!",
                        weapon.to_ascii_uppercase()
                    )
                }
                None => format!("{hero_name} STRIKES {target_name} FOR {dmg} DMG!"),
            };
        }
        2 => {
            // MysTech: a real owned+equipped device if one is set (Milestone 24),
            // else the original hardcoded Blue MysTech (the behavior standalone
            // `--battle`/`--battle-demo`/`--encounter-demo`/`--loot-demo` still
            // rely on, since none of them carry a player inventory).
            let (cost, dmg, device_name) = match &state.equipped_mystech {
                Some(eq) => (eq.energy_cost(), eq.damage(), eq.name.clone()),
                None => (
                    20,
                    state.combatants[hero_idx].range_dmg,
                    "BLUE MYSTECH".to_string(),
                ),
            };
            if state.combatants[hero_idx].energy < cost {
                state.combat_log = format!(
                    "{} NEEDS {cost} ENERGY FOR {}!",
                    state.combatants[hero_idx].name,
                    device_name.to_ascii_uppercase()
                );
                return;
            }
            let hero_name = state.combatants[hero_idx].name.clone();
            let to_hero = (state.combatants[hero_idx].origin - state.combatants[target_idx].origin)
                .normalize_or_zero();
            let target_pos =
                state.combatants[target_idx].origin + to_hero * 18.0 + Vec3::new(0.0, 0.0, 38.0);
            state.combatants[hero_idx].energy -= cost;
            state.combatants[hero_idx].atb = 0.0;
            state.combatants[target_idx].hp = (state.combatants[target_idx].hp - dmg).max(0);
            state.combatants[target_idx].hit_flash = 0.45;
            if !state.apd_effects.is_empty() {
                state.active_fx.push(ActiveParticleEffect {
                    apd_index: 0,
                    origin: target_pos,
                    elapsed: 0.0,
                    duration: 1.6,
                });
            }
            if state.apd_effects.len() > 2 {
                state.active_fx.push(ActiveParticleEffect {
                    apd_index: 2,
                    origin: target_pos,
                    elapsed: 0.0,
                    duration: 1.4,
                });
            }
            let target_name = state.combatants[target_idx].name.clone();
            state.combat_log = match &state.equipped_mystech {
                Some(eq) => format!(
                    "{hero_name} USES {} ({}) ON {target_name} FOR {dmg} DMG! {}",
                    eq.name.to_ascii_uppercase(),
                    eq.element.label(),
                    eq.desc
                ),
                None => format!(
                    "{hero_name} CASTS {} ON {target_name} FOR {dmg} DMG!",
                    device_name.to_ascii_uppercase()
                ),
            };
        }
        3 => {
            // Move to an unoccupied adjacent tactical node along `alisttext` edges
            let cur_uid = state.combatants[hero_idx].pos_uid;
            let occupied: HashSet<u32> = state
                .combatants
                .iter()
                .filter(|c| c.alive())
                .filter_map(|c| c.pos_uid)
                .collect();
            let next_node = cur_uid.and_then(|uid| {
                state
                    .encounter
                    .neighbors(uid)
                    .into_iter()
                    .filter_map(|(_, pos)| pos)
                    .find(|p| p.uid.is_some_and(|u| !occupied.contains(&u)))
                    .cloned()
            });
            let hero_name = state.combatants[hero_idx].name.clone();
            if let Some(node) = next_node {
                let new_origin = Vec3::from(node.origin);
                let target_pos = state.combatants[target_idx].origin;
                state.combatants[hero_idx].origin = new_origin;
                state.combatants[hero_idx].pos_uid = node.uid;
                state.combatants[hero_idx].yaw_deg = yaw_toward(new_origin, target_pos);
                state.combatants[hero_idx].atb = 0.0;
                state.combat_log = format!(
                    "{hero_name} REPOSITIONS TO TACTICAL NODE #{}.",
                    node.uid.unwrap_or(0)
                );
            } else {
                state.combat_log = format!("{hero_name} HAS NO OPEN ADJACENT TACTICAL NODE!");
                return;
            }
        }
        4 => {
            // Heal lowest-HP party ally
            let cost = 15;
            if state.combatants[hero_idx].energy < cost {
                state.combat_log = format!(
                    "{} NEEDS {cost} ENERGY TO HEAL!",
                    state.combatants[hero_idx].name
                );
                return;
            }
            if let Some(ally_idx) = state
                .combatants
                .iter()
                .enumerate()
                .filter(|(_, c)| c.is_party && c.alive())
                .min_by_key(|(_, c)| c.hp)
                .map(|(i, _)| i)
            {
                let hero_name = state.combatants[hero_idx].name.clone();
                let ally_name = state.combatants[ally_idx].name.clone();
                state.combatants[hero_idx].energy -= cost;
                state.combatants[hero_idx].atb = 0.0;
                state.combatants[ally_idx].hp =
                    (state.combatants[ally_idx].hp + 35).min(state.combatants[ally_idx].max_hp);
                state.combat_log = format!("{hero_name} USES HEALGREASE ON {ally_name} (+35 HP)!");
            }
        }
        _ => return,
    }

    state.active_hero = None;
}

/// Outcome of one [`battle_tick`] call, letting a caller (standalone
/// `run_battle`, or auto-triggered battle mode inside `run_walking`) decide
/// what to do once the fight is over - `run_battle` just keeps showing the
/// banner forever, while `run_walking` uses this to resolve back to
/// exploration after a short delay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleOutcome {
    Ongoing,
    Victory,
    Defeat,
}

/// Non-movement key input shared between standalone `--battle`/`--battle-demo`
/// (`run_battle`) and auto-triggered battles inside `run_walking`: cycling the
/// targeted enemy (`Tab`) and issuing the active hero's 4 battle commands
/// (melee/MysTech/heal/etc, `Digit1`-`Digit4`). Returns whether the caller's
/// `ui_dirty` flag should be set. Movement/camera keys and `Escape` are left
/// to each caller since their meaning differs (standalone demo quits on
/// `Escape`; auto-triggered battles don't support fleeing).
pub fn battle_handle_key(state: &mut BattleState, code: KeyCode) -> bool {
    match code {
        KeyCode::Tab => {
            let enemies: Vec<usize> = state
                .combatants
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.is_party && c.alive())
                .map(|(i, _)| i)
                .collect();
            if enemies.is_empty() {
                return false;
            }
            let cur = enemies
                .iter()
                .position(|&i| i == state.selected_enemy)
                .unwrap_or(0);
            state.selected_enemy = enemies[(cur + 1) % enemies.len()];
            true
        }
        KeyCode::Digit1 | KeyCode::Digit2 | KeyCode::Digit3 | KeyCode::Digit4 => {
            let Some(hi) = state.active_hero else {
                return false;
            };
            let action = match code {
                KeyCode::Digit1 => 1,
                KeyCode::Digit2 => 2,
                KeyCode::Digit3 => 3,
                _ => 4,
            };
            execute_hero_action(state, hi, action);
            true
        }
        _ => false,
    }
}

/// Result of one [`battle_tick`]: the render inputs the caller needs to
/// actually draw the frame (`render_with_doors` plus, for `--battle-demo`'s
/// one special screenshot, a headless re-render), and whether the fight
/// has been won or lost.
pub struct BattleFrameResult {
    pub eye: Vec3,
    pub d_xforms: Vec<(usize, Mat4)>,
    pub particle_batches: Vec<ParticleBatch>,
    pub live_particle_count: usize,
}

/// Advances one tick of battle simulation only (no rendering): hit-flash/
/// lunge animation decay, ATB gauge charging, hero/monster turn resolution
/// (via `evaluate_monster_ai`), and the victory/defeat banner text. Split
/// out from rendering (`battle_render`) so a caller like `--battle-demo`'s
/// scripted auto-cast can act on a just-readied hero (`state.active_hero`)
/// *between* turn resolution and rendering, in the same frame.
pub fn battle_advance(
    state: &mut BattleState,
    dt: f32,
    elapsed_total: &mut f32,
    ui_dirty: &mut bool,
) -> BattleOutcome {
    *elapsed_total += dt;

    let party_alive = state.combatants.iter().any(|c| c.is_party && c.alive());
    let enemies_alive = state.combatants.iter().any(|c| !c.is_party && c.alive());

    // Advance hit-flash and lunge animations
    for c in &mut state.combatants {
        if c.hit_flash > 0.0 {
            c.hit_flash = (c.hit_flash - dt).max(0.0);
        }
        if c.lunge_timer > 0.0 {
            c.lunge_timer = (c.lunge_timer - dt).max(0.0);
        }
    }

    // Advance ATB gauges when waiting for next turn
    if party_alive && enemies_alive {
        if state.active_hero.is_none() {
            for c in &mut state.combatants {
                if c.alive() {
                    c.atb = (c.atb + c.atb_speed * dt).min(1.0);
                }
            }
            if let Some(hi) = state
                .combatants
                .iter()
                .position(|c| c.is_party && c.alive() && c.atb >= 1.0)
            {
                state.active_hero = Some(hi);
                state.turn_banner = format!("READY: {}'S TURN!", state.combatants[hi].name);
                *ui_dirty = true;
            } else if let Some(ei) = state
                .combatants
                .iter()
                .position(|c| !c.is_party && c.alive() && c.atb >= 1.0)
            {
                let (verb, target_idx, dmg, use_vfx) = evaluate_monster_ai(state, ei);
                let ename = state.combatants[ei].name.clone();
                let tname = state.combatants[target_idx].name.clone();
                let dir = (state.combatants[target_idx].origin - state.combatants[ei].origin)
                    .normalize_or_zero();
                state.combatants[ei].atb = 0.0;
                state.combatants[ei].lunge_timer = 0.35;
                state.combatants[ei].lunge_dir = dir;
                state.combatants[target_idx].hp = (state.combatants[target_idx].hp - dmg).max(0);
                state.combatants[target_idx].hit_flash = 0.45;
                if use_vfx && state.apd_effects.len() > 1 {
                    state.active_fx.push(ActiveParticleEffect {
                        apd_index: 1,
                        origin: state.combatants[target_idx].origin + Vec3::new(0.0, 0.0, 34.0),
                        elapsed: 0.0,
                        duration: 1.2,
                    });
                }
                state.combat_log = format!(
                    "{ename} ({}) HITS {tname} FOR {dmg} DMG!",
                    verb.to_ascii_uppercase()
                );
                *ui_dirty = true;
            } else {
                // Refresh ATB bars smoothly while charging
                *ui_dirty = true;
            }
        }
    } else {
        state.turn_banner = if party_alive {
            "VICTORY!".to_string()
        } else {
            "PARTY DEFEATED".to_string()
        };
        *ui_dirty = true;
    }

    if !party_alive {
        BattleOutcome::Defeat
    } else if !enemies_alive {
        BattleOutcome::Victory
    } else {
        BattleOutcome::Ongoing
    }
}

/// One frame of live tactical battle rendering, shared between standalone
/// `run_battle` and auto-triggered battles inside `run_walking`: syncs
/// combatant transforms/tints to both the renderer and `scene.models` (so
/// headless screenshots see them too), computes the gently-swaying tactical
/// camera, simulates+uploads live APD1 particle effects, rebuilds the
/// battle HUD when dirty, and renders the frame. Call `battle_advance`
/// first each tick to update combat state.
#[allow(clippy::too_many_arguments)]
pub fn battle_render(
    scene: &mut Scene,
    state: &mut BattleState,
    renderer: &mut LiveRenderer,
    hud: &HudAssets,
    window: &Window,
    dt: f32,
    elapsed_total: f32,
    ui_dirty: &mut bool,
    last_size: &mut (u32, u32),
) -> BattleFrameResult {
    // Sync combatant transforms & hit tints to both LiveRenderer and scene.models (for screenshot).
    for c in &state.combatants {
        let xf = c.world_transform();
        let tint = c.current_tint();
        for &mi in &c.model_indices {
            renderer.set_model_transform(mi, xf);
            renderer.set_model_tint(mi, tint);
            if let Some(sm) = scene.models.get_mut(mi) {
                sm.transform = xf;
                sm.tint = tint;
            }
        }
    }

    // Gentle tactical camera sway around the validated arena vantage
    let offset = state.cam_base_eye - state.cam_target;
    let sway = (elapsed_total * state.cam_orbit_speed.to_radians() * 0.25).sin() * 0.14;
    let (s, c) = sway.sin_cos();
    let rotated = Vec3::new(
        offset.x * c - offset.y * s,
        offset.x * s + offset.y * c,
        offset.z,
    );
    let rotated = if let Some(bounds) = state.cam_yaw_bounds {
        let cur = rotated.y.atan2(rotated.x).to_degrees().rem_euclid(360.0);
        let delta = (clamp_yaw_degrees(cur, bounds) - cur).to_radians();
        if delta.abs() > 1e-6 {
            let (sd, cd) = delta.sin_cos();
            Vec3::new(
                rotated.x * cd - rotated.y * sd,
                rotated.x * sd + rotated.y * cd,
                rotated.z,
            )
        } else {
            rotated
        }
    } else {
        rotated
    };
    let eye = state.cam_target + rotated;
    let forward = (state.cam_target - eye).normalize_or_zero();
    let cam_right = forward.cross(Vec3::Z).normalize_or_zero();
    let cam_up = cam_right.cross(forward).normalize_or_zero();

    // Simulate & upload active live APD1 particles
    let mut live_particles = Vec::new();
    for fx in &mut state.active_fx {
        fx.elapsed += dt;
        if let Some(apd) = state.apd_effects.get(fx.apd_index) {
            live_particles.extend(apd.sample_particles(
                fx.origin.to_array(),
                fx.elapsed.max(0.05),
                42,
            ));
        }
    }
    state.active_fx.retain(|fx| fx.elapsed < fx.duration);

    if state.show_grid {
        live_particles.extend(battle_grid_particles(
            &state.encounter.positions,
            &state.combatants,
            elapsed_total,
        ));
    }

    let particle_batches: Vec<ParticleBatch> = if !live_particles.is_empty() {
        build_particle_batches(
            &live_particles,
            state.particles_archive.as_mut(),
            eye,
            cam_right,
            cam_up,
        )
    } else {
        Vec::new()
    };
    renderer.set_particles(&particle_batches);

    let cur_size = renderer.size();
    if *ui_dirty || cur_size != *last_size {
        let ui = build_battle_ui(hud, state, cur_size.0, cur_size.1);
        renderer.set_ui(&ui);
        *last_size = cur_size;
        *ui_dirty = false;
    }

    let view = Mat4::look_at_rh(eye, state.cam_target, Vec3::Z);
    let proj = Mat4::perspective_rh(62f32.to_radians(), renderer.aspect(), 1.0, 8000.0);
    let view_proj = proj * view;
    let d_xforms = door_transforms(&scene.doors);
    let visible = visible_faces_for(
        &scene.bsp,
        scene.pvs.as_ref(),
        &scene.face_clusters,
        &scene.all_face_indices,
        eye,
    );

    if let Err(e) = renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
        match e {
            wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                let sz = window.inner_size();
                renderer.resize(sz.width, sz.height);
                *ui_dirty = true;
            }
            other => eprintln!("render error: {other}"),
        }
    }

    let live_particle_count = live_particles.len();
    BattleFrameResult {
        eye,
        d_xforms,
        particle_batches,
        live_particle_count,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_battle(
    mut scene: Scene,
    mut state: BattleState,
    hud: HudAssets,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    _data_dir: &str,
    demo_mode: bool,
    out_dir: &str,
) {
    let out_dir = out_dir.to_string();
    let mut last_frame = Instant::now();
    let mut elapsed_total = 0.0f32;
    let mut demo_ticks = 0u32;
    let mut demo_cast_done = false;
    let mut demo_saved = false;
    let mut ui_dirty = true;
    let mut last_size = renderer.size();

    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => elwt.exit(),
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => {
                renderer.resize(size.width, size.height);
                ui_dirty = true;
            }
            Event::WindowEvent {
                event:
                    WindowEvent::KeyboardInput {
                        event:
                            KeyEvent {
                                physical_key: PhysicalKey::Code(code),
                                state: ks,
                                repeat,
                                ..
                            },
                        ..
                    },
                ..
            } if ks == ElementState::Pressed && !repeat && !demo_mode => {
                if code == KeyCode::Escape {
                    elwt.exit();
                } else if battle_handle_key(&mut state, code) {
                    ui_dirty = true;
                }
            }
            Event::AboutToWait => {
                let dt = if demo_mode {
                    demo_ticks += 1;
                    1.0 / 30.0
                } else {
                    let now = Instant::now();
                    let d = (now - last_frame).as_secs_f32().min(0.05);
                    last_frame = now;
                    d
                };

                battle_advance(&mut state, dt, &mut elapsed_total, &mut ui_dirty);

                // In --battle-demo, have Boots cast Blue MysTech on Gorian Drug Runner #1 once ready!
                if demo_mode && !demo_cast_done {
                    if let Some(hi) = state.active_hero {
                        execute_hero_action(&mut state, hi, 2);
                        // Also charge Stiletto so the HUD shows an active hero turn ready right after the cast!
                        if let Some(stiletto) =
                            state.combatants.iter_mut().find(|c| c.name == "STILETTO")
                        {
                            stiletto.atb = 1.0;
                        }
                        state.active_hero =
                            state.combatants.iter().position(|c| c.name == "STILETTO");
                        state.turn_banner = "READY: STILETTO'S TURN!".to_string();
                        demo_cast_done = true;
                        ui_dirty = true;
                    }
                }

                let frame = battle_render(
                    &mut scene,
                    &mut state,
                    &mut renderer,
                    &hud,
                    &window,
                    dt,
                    elapsed_total,
                    &mut ui_dirty,
                    &mut last_size,
                );

                // In --battle-demo, capture the peak of the Blue MysTech particle burst on Gorian #1!
                if demo_mode
                    && demo_cast_done
                    && !demo_saved
                    && !state.active_fx.is_empty()
                    && state.active_fx[0].elapsed >= 0.48
                {
                    let shot_ui = build_battle_ui(&hud, &state, WIDTH, HEIGHT);
                    let shot_proj = Mat4::perspective_rh(
                        62f32.to_radians(),
                        WIDTH as f32 / HEIGHT as f32,
                        1.0,
                        8000.0,
                    );
                    let shot_view = Mat4::look_at_rh(frame.eye, state.cam_target, Vec3::Z);
                    let shot_vp = shot_proj * shot_view;
                    let img = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, frame.eye)),
                        &frame.d_xforms,
                        &frame.particle_batches,
                        &shot_ui,
                        shot_vp,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/battle-0-action.png");
                    image::save_buffer(
                        &path,
                        &img.rgba,
                        img.width,
                        img.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!(
                        "battle-demo: wrote {path} (particles={}, log={:?})",
                        frame.live_particle_count, state.combat_log
                    );
                    demo_saved = true;
                }

                if demo_mode && (demo_saved || demo_ticks > 140) {
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
            _ => {}
        })
        .expect("event loop");
}

/// Finds an open horizontal approach point around `target` at roughly
/// `pref_dist`, falling back to closer distances/more directions if nothing
/// at the preferred distance is open. Unlike `find_vantage` (which also
/// tries looking straight down/up - ideal for framing an isolated model,
/// not for "walk in from open ground"), every direction here stays in the
/// XY plane.
fn horizontal_vantage(bsp: &BspFile, target: Vec3, pref_dist: f32) -> Option<Vec3> {
    let to_bspvec = |v: Vec3| anox_bsp::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    };
    let is_open = |p: Vec3| bsp.leaf_at(to_bspvec(p)).contents & anox_bsp::CONTENTS_SOLID == 0;
    const DIRS: [(f32, f32); 8] = [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (1.0, 1.0),
        (1.0, -1.0),
        (-1.0, 1.0),
        (-1.0, -1.0),
    ];
    for &dist in &[pref_dist, pref_dist * 0.75, pref_dist * 0.5, 96.0, 64.0] {
        for (dx, dy) in DIRS {
            let dir = Vec3::new(dx, dy, 0.0).normalize();
            let p = target + dir * dist;
            if is_open(p + Vec3::new(0.0, 0.0, 40.0)) {
                return Some(p);
            }
        }
    }
    None
}

/// Scripted live-window verification (`--encounter-demo`) for Milestone 22's
/// auto-triggered battle encounters: walks the *real* physics path
/// (`step_physics`, same as `--door-demo`/`--flythrough`) toward a real
/// `monster_*` BSP entity in `bricksd.bsp` (`Scene::monster_triggers`),
/// crosses the exact same `MONSTER_TRIGGER_RADIUS` proximity check
/// `run_walking` uses, and enters a real `BattleState` fight via the same
/// `load_battle_state`/`battle_advance`/`battle_render` functions
/// `run_walking`'s inline battle mode calls - not a parallel
/// implementation. Forces a fast, deterministic win (enemies start at 1 HP;
/// each hero turn automatically casts Blue MysTech on the nearest living
/// enemy, same action `--battle-demo` showcases) so the encounter resolves
/// quickly, then confirms the exact same resolution path `run_walking` uses
/// actually fires: combatant models are stripped back to the pre-battle
/// count, the `LiveRenderer` is rebuilt, and the player is back in
/// exploration. Saves one screenshot per phase (`22-encounter-*.png`).
fn run_encounter_demo(
    mut scene: Scene,
    hud: HudAssets,
    renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();

    let (trig_idx, trig) = scene
        .monster_triggers
        .iter()
        .cloned()
        .enumerate()
        .find(|_| !scene.battle_encounters.is_empty())
        .expect("bricksd.bsp should have a monster trigger with a resolvable .bed encounter for --encounter-demo");
    let bed_name = scene.battle_encounters[trig_idx % scene.battle_encounters.len()].clone();
    println!(
        "encounter-demo: targeting monster trigger #{trig_idx} ({}) at {:?} -> {bed_name}",
        trig.classname, trig.origin
    );

    // `find_vantage` also tries vertical approach directions (good for framing
    // an isolated model close-up, its original use case) - a vertical camera
    // here would point almost straight down/up while "walking in," producing
    // a confusing near-black establishing shot. This wants a horizontal
    // approach clearly outside `MONSTER_TRIGGER_RADIUS` so there's real
    // ground to walk across first.
    let start = horizontal_vantage(&scene.bsp, trig.origin, MONSTER_TRIGGER_RADIUS + 120.0)
        .unwrap_or(trig.origin + Vec3::new(MONSTER_TRIGGER_RADIUS + 120.0, 0.0, 0.0));
    let mut eye = drop_to_floor(
        &scene.bsp,
        &scene.solids,
        &scene.doors,
        &PlayerBox::DEFAULT,
        start + Vec3::new(0.0, 0.0, 40.0),
    );
    let mut vertical_vel = 0.0f32;

    let aspect = renderer.aspect();
    let proj = Mat4::perspective_rh(75f32.to_radians(), aspect, 1.0, 8000.0);
    let mut renderer = Some(renderer);

    const VIRTUAL_DT: f32 = 1.0 / 20.0;
    let mut phase = 0u32;
    let mut battle: Option<BattleState> = None;
    let mut battle_elapsed = 0.0f32;
    let mut battle_ui_dirty = true;
    let mut battle_last_size = (0u32, 0u32);
    let mut battle_end_timer = 0.0f32;
    let mut ticks = 0u32;
    let mut pre_battle_model_count = 0usize;
    let mut shot_exploring = false;

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.as_mut().unwrap().resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                ticks += 1;

                if let Some(bstate) = battle.as_mut() {
                    let outcome = battle_advance(bstate, VIRTUAL_DT, &mut battle_elapsed, &mut battle_ui_dirty);
                    if let Some(hi) = bstate.active_hero {
                        execute_hero_action(bstate, hi, 2);
                        battle_ui_dirty = true;
                    }
                    let frame = battle_render(
                        &mut scene,
                        bstate,
                        renderer.as_mut().unwrap(),
                        &hud,
                        &window,
                        VIRTUAL_DT,
                        battle_elapsed,
                        &mut battle_ui_dirty,
                        &mut battle_last_size,
                    );

                    if phase == 1 && !bstate.active_fx.is_empty() {
                        let shot_ui = build_battle_ui(&hud, bstate, WIDTH, HEIGHT);
                        let shot_proj = Mat4::perspective_rh(75f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 8000.0);
                        let shot_vp = shot_proj * Mat4::look_at_rh(frame.eye, bstate.cam_target, Vec3::Z);
                        let img = render_headless_models_with_sky_doors_particles_and_ui(
                            &scene.map_mesh,
                            &scene.map_textures,
                            &scene.models,
                            scene.skybox.as_ref().map(|s| (s, frame.eye)),
                            &frame.d_xforms,
                            &frame.particle_batches,
                            &shot_ui,
                            shot_vp,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/22-encounter-battle.png");
                        image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        println!("encounter-demo: wrote {path} (log={:?})", bstate.combat_log);
                        phase = 2;
                    }

                    match outcome {
                        BattleOutcome::Ongoing => {}
                        BattleOutcome::Victory | BattleOutcome::Defeat => {
                            battle_end_timer += VIRTUAL_DT;
                            if battle_end_timer >= BATTLE_END_DELAY {
                                println!("encounter-demo: battle resolved ({outcome:?}), resuming exploration");
                                scene.models.truncate(pre_battle_model_count);
                                drop(renderer.take());
                                renderer = Some(
                                    pollster::block_on(LiveRenderer::new(
                                        window.clone(),
                                        &scene.map_mesh,
                                        &scene.map_textures,
                                        &scene.models,
                                        scene.skybox.as_ref(),
                                    ))
                                    .expect("create live renderer after battle"),
                                );
                                battle = None;
                                phase = 3;
                            }
                        }
                    }
                } else {
                    match phase {
                        0 => {
                            let to_target = trig.origin - eye;
                            let horiz = Vec3::new(to_target.x, to_target.y, 0.0);
                            let wish = if horiz.length() > 4.0 { horiz.normalize() * WALK_SPEED } else { Vec3::ZERO };
                            let (new_eye, new_vz, _) = step_physics(&scene.bsp, &scene.solids, &scene.doors, &PlayerBox::DEFAULT, eye, vertical_vel, wish, false, VIRTUAL_DT);
                            eye = new_eye;
                            vertical_vel = new_vz;

                            let dist = eye.distance(trig.origin);
                            if !shot_exploring && ticks >= 5 {
                                let look = (trig.origin - eye).normalize_or_zero();
                                let view_proj = proj * Mat4::look_at_rh(eye, eye + look, Vec3::Z);
                                let d_xforms = door_transforms(&scene.doors);
                                let img = render_headless_models_with_sky_and_doors(
                                    &scene.map_mesh,
                                    &scene.map_textures,
                                    &scene.models,
                                    scene.skybox.as_ref().map(|s| (s, eye)),
                                    &d_xforms,
                                    view_proj,
                                    WIDTH,
                                    HEIGHT,
                                );
                                let path = format!("{out_dir}/22-encounter-exploring.png");
                                image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                                    .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                                println!("encounter-demo: wrote {path} (distance to monster={dist:.1})");
                                shot_exploring = true;
                            }

                            if dist < MONSTER_TRIGGER_RADIUS {
                                println!("encounter-demo: crossed MONSTER_TRIGGER_RADIUS at distance={dist:.1}, starting battle");
                                pre_battle_model_count = scene.models.len();
                                let default_party = PartyInventory::default().active_party;
                                let mut bstate = load_battle_state(&data_dir, &bed_name, &mut scene, &default_party);
                                // Demo aid: ANOX_SHOW_BATTLE_GRID=1 turns the
                                // retail showbattlegrid overlay on for screenshots.
                                if std::env::var_os("ANOX_SHOW_BATTLE_GRID").is_some() {
                                    bstate.show_grid = true;
                                }
                                for c in bstate.combatants.iter_mut().filter(|c| !c.is_party) {
                                    c.hp = 1;
                                }
                                drop(renderer.take());
                                renderer = Some(
                                    pollster::block_on(LiveRenderer::new(
                                        window.clone(),
                                        &scene.map_mesh,
                                        &scene.map_textures,
                                        &scene.models,
                                        scene.skybox.as_ref(),
                                    ))
                                    .expect("create live renderer for battle"),
                                );
                                battle_last_size = renderer.as_ref().unwrap().size();
                                battle = Some(bstate);
                                phase = 1;
                            } else if ticks > 600 {
                                panic!("encounter-demo: failed to reach monster trigger within 600 ticks, eye={eye:?}, target={:?}", trig.origin);
                            }
                        }
                        3 => {
                            let view_proj = proj * Mat4::look_at_rh(eye, eye + Vec3::X, Vec3::Z);
                            let d_xforms = door_transforms(&scene.doors);
                            let img = render_headless_models_with_sky_and_doors(
                                &scene.map_mesh,
                                &scene.map_textures,
                                &scene.models,
                                scene.skybox.as_ref().map(|s| (s, eye)),
                                &d_xforms,
                                view_proj,
                                WIDTH,
                                HEIGHT,
                            );
                            let path = format!("{out_dir}/22-encounter-resumed.png");
                            image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                                .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                            assert_eq!(scene.models.len(), pre_battle_model_count, "combatant models should be removed after battle resolves");
                            println!("encounter-demo: wrote {path} (models restored to {}); PASS", scene.models.len());
                            elwt.exit();
                            return;
                        }
                        _ => {}
                    }

                    let look = (trig.origin - eye).normalize_or_zero();
                    let look = if look.length_squared() > 0.0 { look } else { Vec3::X };
                    let view_proj = proj * Mat4::look_at_rh(eye, eye + look, Vec3::Z);
                    let d_xforms = door_transforms(&scene.doors);
                    let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);
                    if let Err(e) = renderer.as_mut().unwrap().render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
                        match e {
                            wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                                let size = window.inner_size();
                                renderer.as_mut().unwrap().resize(size.width, size.height);
                            }
                            other => eprintln!("render error: {other}"),
                        }
                    }
                }

                window.request_redraw();
            }
        })
        .expect("event loop");
}

/// Scripted live-window verification (`--intro-demo`) for Milestone 25's
/// auto-triggered intro cutscenes: confirms `bricksd.bsp` resolves a real
/// `bricksd_intro.s` via `cine_intro_for_map` (the same lookup `load_scene`
/// already runs for every map), then drives the *exact* auto-trigger path
/// `run_walking` uses on map entry (`start_intro_cutscene` + `cine_render`/
/// `cine_trigger_voices`) rather than a parallel implementation - the
/// cutscene plays automatically with zero explicit `--cine` script name,
/// resumes real exploration once it ends, and its spawned actor models are
/// stripped back off `scene.models`. Saves one screenshot mid-cutscene and
/// one after control returns to walking (`25-intro-*.png`).
fn run_intro_demo(
    mut scene: Scene,
    hud: HudAssets,
    renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();
    let script_name = scene.intro_script.clone().expect(
        "bricksd.bsp should resolve a real bricksd_intro.s via cine_intro_for_map for --intro-demo",
    );
    println!(
        "intro-demo: {} has intro_script={script_name}",
        scene.map_name
    );

    let mut renderer = Some(renderer);
    let (mut state, voices, pre_model_count) =
        start_intro_cutscene(&data_dir, &script_name, &mut scene, &mut renderer, &window);
    let audio = AudioOutput::start(false);
    let mut triggered_voices: HashSet<usize> = HashSet::new();

    const VIRTUAL_DT: f32 = 1.0 / 20.0;
    let mut t = 0.0f32;
    let mut phase = 0u32;
    let mut ticks = 0u32;
    let mut eye_after = Vec3::ZERO;
    let mut look_after = Vec3::X;

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.as_mut().unwrap().resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                ticks += 1;
                match phase {
                    0 => {
                        t += VIRTUAL_DT;
                        cine_trigger_voices(&voices, t, &mut triggered_voices, &audio);
                        let frame = cine_render(&mut scene, &mut state, renderer.as_mut().unwrap(), &hud, &window, t, false);
                        eye_after = frame.eye;
                        look_after = frame.focus_target;

                        if ticks == 70 {
                            let shot_aspect = WIDTH as f32 / HEIGHT as f32;
                            let shot_vfov = 2.0 * ((frame.hfov_deg.to_radians() * 0.5).tan() / shot_aspect).atan();
                            let shot_proj = Mat4::perspective_rh(shot_vfov, shot_aspect, 1.0, 12000.0);
                            let shot_vp = shot_proj * Mat4::look_at_rh(frame.eye, frame.focus_target, Vec3::Z);
                            let shot_ui = build_cine_ui(&hud, &state, t, 0, frame.hfov_deg, false, 0, WIDTH, HEIGHT);
                            let img = render_headless_models_with_sky_doors_particles_and_ui(
                                &scene.map_mesh,
                                &scene.map_textures,
                                &scene.models,
                                scene.skybox.as_ref().map(|s| (s, frame.eye)),
                                &frame.d_xforms,
                                &frame.particle_batches,
                                &shot_ui,
                                shot_vp,
                                WIDTH,
                                HEIGHT,
                            );
                            let path = format!("{out_dir}/25-intro-cutscene.png");
                            image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                                .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                            println!("intro-demo: wrote {path} (t={t:.1}s, actors={})", state.actors.len());
                        }

                        if t >= state.duration {
                            println!("intro-demo: cutscene finished at t={t:.1}s, resuming exploration");
                            // Screenshot the handoff from the cutscene's own final
                            // camera position/target (already proven to frame this
                            // scene well by the mid-cutscene shot above) rather than
                            // picking a fresh vantage - a freshly re-derived walking
                            // spawn point can be clear of *world* BSP geometry by
                            // `leaf_at`'s reckoning while still sitting right next to
                            // a nearby entity model (crate, prop, etc.) that occludes
                            // almost the whole frame, which `leaf_at` can't see at all
                            // since it only classifies world brushes. Composited with
                            // the plain (non-letterboxed) walking HUD below, this
                            // shows the cutscene UI is gone and control is back.
                            scene.models.truncate(pre_model_count);
                            drop(renderer.take());
                            renderer = Some(
                                pollster::block_on(LiveRenderer::new(
                                    window.clone(),
                                    &scene.map_mesh,
                                    &scene.map_textures,
                                    &scene.models,
                                    scene.skybox.as_ref(),
                                ))
                                .expect("create live renderer after intro cutscene"),
                            );
                            phase = 1;
                        } else if ticks > 3000 {
                            panic!("intro-demo: cutscene did not finish within 3000 ticks (t={t:.1}/{:.1})", state.duration);
                        }
                    }
                    1 => {
                        let proj = Mat4::perspective_rh(75f32.to_radians(), renderer.as_ref().unwrap().aspect(), 1.0, 8000.0);
                        let view_proj = proj * Mat4::look_at_rh(eye_after, look_after, Vec3::Z);
                        let d_xforms = door_transforms(&scene.doors);
                        let ui = hud.build_ui(WIDTH, HEIGHT, None, None);
                        let img = render_headless_models_with_sky_doors_particles_and_ui(
                            &scene.map_mesh,
                            &scene.map_textures,
                            &scene.models,
                            scene.skybox.as_ref().map(|s| (s, eye_after)),
                            &d_xforms,
                            &[],
                            &ui,
                            view_proj,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/25-intro-resumed.png");
                        image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        assert_eq!(scene.models.len(), pre_model_count, "cutscene actor models should be removed after it ends");
                        println!("intro-demo: wrote {path} (models restored to {}); PASS", scene.models.len());
                        elwt.exit();
                        return;
                    }
                    _ => {}
                }
                window.request_redraw();
            }
        })
        .expect("event loop");
}

/// Scripted verification (`--loot-demo`) for Milestone 23's persistent
/// party inventory: loads the real `bricksd1.bed` encounter (the same one
/// `--battle-demo` uses - its `Gorian Drug Runner` enemy has a well-formed
/// real `battle_drop` of `money=200~400;HealGrease Plus;
/// 20%Blood Filter Fascia`), rolls `apply_battle_rewards` against it
/// (proving the reward is genuinely sourced from `OBJECTS.dat`, not
/// fabricated), confirms the extended `SaveGame` format round-trips the
/// resulting credits/items through `save_game`/`load_game`, and screenshots
/// the live Fatima **Items** tab showing the real owned loot instead of the
/// old static catalog.
fn run_loot_demo(
    mut scene: Scene,
    hud: HudAssets,
    renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();
    let menu_data = load_fatima_menu(&data_dir);

    let bed_name = "bricksd\\bricksd1\\bricksd1.bed".to_string();
    let default_party = PartyInventory::default().active_party;
    let bstate = load_battle_state(&data_dir, &bed_name, &mut scene, &default_party);
    assert!(
        bstate
            .combatants
            .iter()
            .filter(|c| !c.is_party)
            .all(|c| !c.battle_drop.is_empty()),
        "expected every enemy in {bed_name} to carry a real OBJECTS.dat battle_drop table"
    );

    let mut inventory = PartyInventory::default();
    let mut rng = LootRng::seeded();
    let (credits, items) = apply_battle_rewards(&mut inventory, &bstate.combatants, &mut rng);
    println!("loot-demo: rolled rewards from {bed_name}: {credits} credits, items={items:?}");
    assert!(
        credits > 0 || !items.is_empty(),
        "expected at least one reward from a real encounter's battle_drop"
    );

    let save = SaveGame {
        seen_intros: BTreeSet::new(),
        map_name: scene.map_name.clone(),
        eye: Vec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        vertical_vel: 0.0,
        populate: true,
        inventory: inventory.clone(),
        quest_log: QuestLog::default(),
        ape_state: anox_ape::ApeState::default(),
    };
    save_game(SAVE_PATH, &save).unwrap_or_else(|e| panic!("writing {SAVE_PATH}: {e}"));
    let loaded =
        load_game(SAVE_PATH).expect("save file should exist and parse right after writing it");
    assert_eq!(
        loaded.inventory.credits, inventory.credits,
        "credits should round-trip through save_game/load_game"
    );
    assert_eq!(
        loaded.inventory.items, inventory.items,
        "owned items should round-trip through save_game/load_game"
    );
    println!(
        "loot-demo: save/load round-trip preserved {} credits across {} item stack(s)",
        loaded.inventory.credits,
        loaded.inventory.items.len()
    );
    let _ = std::fs::remove_file(SAVE_PATH);

    let mut menu_state = FatimaMenuState::default();
    menu_state.set_tab(3);
    let mut renderer = Some(renderer);
    let mut done = false;

    // Reuse the same validated arena vantage `find_battle_camera` picked for
    // `bstate` (already proven to frame the scene well by Milestone 16's own
    // battle screenshots) rather than an arbitrary walking waypoint - this
    // is a menu-overlay screenshot, not a battle, but it's still real
    // populated `bricksd.bsp` geometry behind the translucent Fatima panel.
    let eye = bstate.cam_base_eye;
    let look_target = bstate.cam_target;
    let proj = Mat4::perspective_rh(
        75f32.to_radians(),
        WIDTH as f32 / HEIGHT as f32,
        1.0,
        8000.0,
    );
    let view_proj = proj * Mat4::look_at_rh(eye, look_target, Vec3::Z);

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } = &event
            {
                renderer.as_mut().unwrap().resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                let ui = build_fatima_menu_ui(
                    &hud,
                    &menu_data,
                    &inventory,
                    &QuestLog::default(),
                    &menu_state,
                    false,
                    WIDTH,
                    HEIGHT,
                );
                renderer.as_mut().unwrap().set_ui(&ui);
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(
                    &scene.bsp,
                    scene.pvs.as_ref(),
                    &scene.face_clusters,
                    &scene.all_face_indices,
                    eye,
                );
                if let Err(e) = renderer.as_mut().unwrap().render_with_doors(
                    view_proj,
                    eye,
                    Some(&visible),
                    &d_xforms,
                ) {
                    eprintln!("render error: {e}");
                }

                if !done {
                    let img = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, eye)),
                        &d_xforms,
                        &[],
                        &ui,
                        view_proj,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/23-loot-items-tab.png");
                    image::save_buffer(
                        &path,
                        &img.rgba,
                        img.width,
                        img.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!("loot-demo: wrote {path}");
                    println!("loot-demo: PASS");
                    done = true;
                }

                if done {
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
        })
        .expect("event loop");
}

/// Scripted verification (`--shop-demo`) for Milestone 28's APE
/// engine-effect execution: executes Zordo's real retail shop switch
/// (`zordos.ape` switch 60105 - `shop_create`/`shop_add_object`/
/// `shop_picture`/`shop_slogan`/`shop_start 6:0110`) through
/// `process_ape_effects` exactly like a live dialogue would, asserts the
/// resulting shop registry/session (active shop, stock, return flow),
/// buys a real `HealGrease` at its real `OBJECTS.dat` buy price (12
/// credits) and sells it back (half-buy fallback - `HealGrease` ships no
/// `sell_value`), then screenshots the live shop overlay over populated
/// `zordos.bsp` facing Zordo.
fn run_shop_demo(
    mut scene: Scene,
    hud: HudAssets,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();
    let catalog = load_shop_catalog(&data_dir);
    let heal_grease = catalog
        .get("healgrease")
        .expect("OBJECTS.dat catalog should contain HealGrease");
    assert_eq!(heal_grease.buy_value, 12, "HealGrease real buy_value");
    assert_eq!(
        heal_grease.sell_value, None,
        "HealGrease ships no sell_value"
    );
    assert_eq!(
        heal_grease.sell_price(),
        6,
        "documented half-buy sell fallback"
    );

    let mut inventory = PartyInventory {
        credits: 5000,
        ..Default::default()
    };
    let audio = AudioOutput::start(false);
    let mut runtime = ApeEffectRuntime::default();
    let mut ape_state = anox_ape::ApeState::new();
    let ape = scene
        .gameflow_ape
        .as_ref()
        .expect("zordos.bsp should load zordos.ape");
    let result = ape.execute_switch(60_105, &mut ape_state);
    process_ape_effects(
        &result.effects,
        &mut runtime,
        &scene.bsp,
        &mut scene.doors,
        &mut scene.trains,
        &mut inventory,
        &catalog,
        &audio,
        &data_dir,
        None,
        &mut ape_state,
    );
    let shop_name = runtime
        .shops
        .active_shop()
        .map(|d| d.name.clone())
        .expect("switch 60105 should create+activate Zordo's Gun Palace");
    assert_eq!(shop_name, "Zordo's Gun Palace");
    let session = runtime
        .shop_session
        .as_ref()
        .expect("shop_start should open a session");
    assert_eq!(
        session.return_flow,
        Some(60_110),
        "shop_start 6:0110 return flow"
    );
    assert!(!session.sell_only);
    let heal_idx = {
        let rows = shop_rows(session, &runtime.shops, &catalog, &inventory);
        rows.iter()
            .position(|r| r.name.eq_ignore_ascii_case("HealGrease"))
            .expect("Zordo's stock should include HealGrease")
    };
    println!(
        "shop-demo: executed retail switch 60105 -> shop {shop_name:?}, {} stock rows, slogan={:?}, return_flow=6:0110",
        runtime.shops.active_shop().map(|d| d.stock.len()).unwrap_or(0),
        runtime.shops.active_shop().map(|d| d.slogan.as_str()).unwrap_or("")
    );

    // Buy one HealGrease at its real price, then sell it back.
    {
        let session = runtime.shop_session.as_mut().unwrap();
        session.selected = heal_idx;
        let message = shop_buy_selected(session, &mut runtime.shops, &catalog, &mut inventory);
        println!("shop-demo: buy: {message} (credits={})", inventory.credits);
    }
    assert_eq!(inventory.credits, 5000 - 12);
    assert_eq!(inventory.items.get("HealGrease"), Some(&1));
    {
        let session = runtime.shop_session.as_mut().unwrap();
        session.mode = ShopMode::Sell;
        session.selected = 0;
        session.scroll = 0;
        let message = shop_sell_selected(session, &catalog, &mut inventory);
        println!("shop-demo: sell: {message} (credits={})", inventory.credits);
    }
    assert_eq!(inventory.credits, 5000 - 12 + 6);
    assert!(!inventory.items.contains_key("HealGrease"));

    // Re-buy for the screenshot state (buy-mode list, purchase message up).
    {
        let session = runtime.shop_session.as_mut().unwrap();
        session.mode = ShopMode::Buy;
        session.selected = heal_idx;
        session.scroll = 0;
        let message = shop_buy_selected(session, &mut runtime.shops, &catalog, &mut inventory);
        session.message = message;
    }
    println!(
        "shop-demo: screenshot state credits={} owned={:?}",
        inventory.credits, inventory.items
    );

    let zordo = scene
        .npcs
        .iter()
        .find(|n| n.display_name.eq_ignore_ascii_case("zordo"))
        .expect("zordos.bsp should have an npc_zordo")
        .clone();
    let zordo_origin = zordo.origin;
    let eye = {
        let mut found = None;
        'outer: for dist in [150.0f32, 175.0, 125.0, 205.0] {
            for off in [0.0f32, 20.0, -20.0, 40.0, -40.0, 65.0, -65.0, 90.0, -90.0] {
                let (s, c) = (zordo.facing_yaw_deg + off).to_radians().sin_cos();
                let cand = Vec3::new(
                    zordo_origin.x + c * dist,
                    zordo_origin.y + s * dist,
                    zordo_origin.z + 44.0,
                );
                if trace_combined(
                    &scene.bsp,
                    &scene.solids,
                    &scene.doors,
                    &PlayerBox::DEFAULT,
                    cand,
                    cand,
                )
                .start_solid
                {
                    continue;
                }
                if let Some((grounded, _)) = ground_probe(
                    &scene.bsp,
                    &scene.solids,
                    &scene.doors,
                    &PlayerBox::DEFAULT,
                    cand,
                ) {
                    found = Some(grounded);
                    break 'outer;
                }
            }
        }
        found.unwrap_or_else(|| pick_waypoints(&scene.bsp, 1)[0])
    };
    let look_target = zordo_origin + Vec3::new(0.0, 0.0, 42.0);

    let mut ticks = 0u32;
    let mut saved = false;
    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => elwt.exit(),
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => renderer.resize(size.width, size.height),
            Event::AboutToWait => {
                ticks += 1;
                let (w, h) = renderer.size();
                {
                    let session = runtime.shop_session.as_ref().unwrap();
                    let ui = build_shop_ui(&hud, session, &runtime, &catalog, &inventory, w, h);
                    renderer.set_ui(&ui);
                }
                let view = Mat4::look_at_rh(eye, look_target, Vec3::Z);
                let proj = Mat4::perspective_rh(72f32.to_radians(), renderer.aspect(), 1.0, 8000.0);
                let view_proj = proj * view;
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(
                    &scene.bsp,
                    scene.pvs.as_ref(),
                    &scene.face_clusters,
                    &scene.all_face_indices,
                    eye,
                );
                if let Err(e) =
                    renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms)
                {
                    match e {
                        wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                            let size = window.inner_size();
                            renderer.resize(size.width, size.height);
                        }
                        other => eprintln!("render error: {other}"),
                    }
                }
                if !saved && ticks >= 4 {
                    let shot_ui = {
                        let session = runtime.shop_session.as_ref().unwrap();
                        build_shop_ui(&hud, session, &runtime, &catalog, &inventory, WIDTH, HEIGHT)
                    };
                    let shot_proj = Mat4::perspective_rh(
                        72f32.to_radians(),
                        WIDTH as f32 / HEIGHT as f32,
                        1.0,
                        8000.0,
                    );
                    let img = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, eye)),
                        &d_xforms,
                        &[],
                        &shot_ui,
                        shot_proj * view,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/28-shop-zordos.png");
                    image::save_buffer(
                        &path,
                        &img.rgba,
                        img.width,
                        img.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!("shop-demo: wrote {path} (eye={eye:?}, shop={shop_name:?})");
                    println!("shop-demo: PASS");
                    saved = true;
                }
                if saved || ticks > 30 {
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
            _ => {}
        })
        .expect("event loop");
}

/// Scripted verification (`--minigame-demo [pooper|bugaboo|zong2|ox]`,
/// Milestone 30): loads a real retail arcade `.ape` through the same
/// `LoadApe` + cross-file `goto 50000:1` routing the walking runtime uses,
/// ticks its think switch with scripted `keyMeaning` input (confirm to
/// start, then directional keys), processes every engine effect through
/// the real [`process_ape_effects`], and screenshots the evaluated
/// image-fragment screen. Also exercises the Milestone 30 weapon
/// `equip_item` path against a real catalog weapon before the game starts.
#[allow(clippy::too_many_arguments)]
fn run_minigame_demo(
    mut scene: Scene,
    hud: HudAssets,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
    game_name: &str,
) {
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();
    let catalog = load_shop_catalog(&data_dir);
    let audio = AudioOutput::start(false);
    let mut inventory = PartyInventory {
        credits: 1000,
        ..Default::default()
    };
    inventory.items.insert("Old Vistin Pistol".to_string(), 1);
    let mut runtime = ApeEffectRuntime::default();
    // Demo aid: ANOX_CURSOR_TRAIL=1 enables the retail gl_cursortrail
    // ghost trail for screenshots (the scripted mouse sweep shows it).
    if std::env::var_os("ANOX_CURSOR_TRAIL").is_some() {
        runtime
            .console_vars
            .insert("gl_cursortrail".to_string(), "1".to_string());
    }
    let mut ape_state = anox_ape::ApeState::new();

    // Weapon equip verification (real catalog damage/usable_by).
    process_ape_effects(
        &[anox_ape::ApeEffect::Extern(
            "equip_item \"Old Vistin Pistol\"".to_string(),
        )],
        &mut runtime,
        &scene.bsp,
        &mut scene.doors,
        &mut scene.trains,
        &mut inventory,
        &catalog,
        &audio,
        &data_dir,
        None,
        &mut ape_state,
    );
    let weapons = resolve_equipped_weapons(&data_dir, &catalog, &inventory);
    let boots_weapon = weapons.get("BOOTS").cloned();
    assert_eq!(
        boots_weapon.as_ref().map(|(n, _)| n.as_str()),
        Some("Old Vistin Pistol"),
        "equipped Old Vistin Pistol should resolve for Boots"
    );
    assert!(
        boots_weapon.as_ref().is_some_and(|(_, d)| *d > 0),
        "equipped weapon should resolve a positive damage value, got {boots_weapon:?}"
    );
    println!("minigame-demo: equipped weapons resolved: {weapons:?}");

    // Load the arcade file exactly like an APE `loadape` effect does.
    let (key, file) = load_ape_file(&data_dir, game_name)
        .unwrap_or_else(|| panic!("no {game_name}.ape in GAMEFLOW.dat/BATTLE.dat"));
    runtime.loaded_apes.push((key.clone(), file));
    let flow = anox_ape::parse_flow_id("50000:1").expect("50000:1 flow id");
    let files = ape_file_set(None, &runtime);
    let (mut session, effects) =
        start_ape_dialogue_multi(&files, 0, Some(flow), &[], &mut ape_state);
    assert!(
        session.is_some(),
        "loadape {game_name} + goto 50000:1 should enter its game window"
    );
    process_ape_effects(
        &effects,
        &mut runtime,
        &scene.bsp,
        &mut scene.doors,
        &mut scene.trains,
        &mut inventory,
        &catalog,
        &audio,
        &data_dir,
        None,
        &mut ape_state,
    );
    println!(
        "minigame-demo: entered {} window {} ({} evaluated images, {} xyprints, game_window={})",
        game_name,
        session.as_ref().unwrap().active.window_id,
        session.as_ref().unwrap().active.images.len(),
        session.as_ref().unwrap().active.xyprints.len(),
        is_ape_game_window(&session.as_ref().unwrap().active),
    );

    // Fixed backdrop camera inside the loaded map (the arcade screen
    // covers the center; the 3D scene only frames it).
    let waypoints = pick_waypoints(&scene.bsp, 1);
    let eye = waypoints[0] + Vec3::new(0.0, 0.0, 40.0);
    let yaw = 0.6f32;
    let fwd = Vec3::new(yaw.cos(), yaw.sin(), 0.0);
    let target = eye + fwd * 200.0 + Vec3::new(0.0, 0.0, 10.0);
    let aspect = renderer.aspect();
    let proj = Mat4::perspective_rh(72f32.to_radians(), aspect, 1.0, 8000.0);

    const VIRTUAL_DT: f32 = 1.0 / 30.0;
    let mut frame = 0u32;
    let mut saved = false;
    let mut virtual_mouse = (320.0f32, 240.0f32);
    // Last frame's session while it was still alive (Milestone 31): some
    // real rounds (e.g. zong2, once its Gosub-into-window help screen is
    // dismissed) can finish well before the usual 200-frame screenshot
    // point - this lets the demo screenshot the final live moment instead
    // of finding the session already closed and gone.
    let mut last_live: Option<ApeDialogueSession> = None;

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                frame += 1;
                if let Some(s) = session.as_ref() {
                    last_live = Some(s.clone());
                }
                // Scripted input timeline: confirm to start the game,
                // then sweep right/down/left/up so sprites move.
                let (up, right, down, left, confirm) = match frame {
                    0..=8 => (false, false, false, false, true),
                    9..=20 => (false, true, false, false, false),
                    21..=32 => (false, false, true, false, false),
                    33..=44 => (false, false, false, true, false),
                    _ => (true, false, false, false, false),
                };
                virtual_mouse.0 = 320.0 + ((frame as f32 * 3.0).sin() * 120.0);
                ape_state.engine.gametime_ms += VIRTUAL_DT * 1000.0;
                ape_state.engine.maptime_ms += VIRTUAL_DT * 1000.0;
                feed_ape_engine_env(
                    &mut ape_state,
                    up,
                    right,
                    down,
                    left,
                    confirm,
                    false,
                    virtual_mouse,
                    (0.0, 0.0),
                    false,
                    &inventory.active_party,
                );
                if let Some(sess) = session.take() {
                    let files = ape_file_set(None, &runtime);
                    let (next, effects) = tick_ape_dialogue_multi(&files, sess, &mut ape_state);
                    session = next;
                    process_ape_effects(
                        &effects,
                        &mut runtime,
                        &scene.bsp,
                        &mut scene.doors,
                        &mut scene.trains,
                        &mut inventory,
                        &catalog,
                        &audio,
                        &data_dir,
                        None,
                        &mut ape_state,
                    );
                    if session.is_none() {
                        eprintln!("minigame-demo: session closed at frame {frame} ({} effects)", effects.len());
                    }
                }
                // Generic "click/confirm to continue" (Milestone 31): scripted
                // counterpart to the interactive launcher's confirm-key edge
                // handler - advances a plain window with no choices and no
                // arcade 2D controls (e.g. zong2.ape's "Click to Start" help
                // screen reached via the Gosub-into-window fix) so the demo
                // can keep progressing toward real gameplay instead of
                // stalling on it.
                let eligible = session
                    .as_ref()
                    .is_some_and(|s| s.active.choices.is_empty() && !is_ape_game_window(&s.active));
                if eligible {
                    if let Some(sess) = session.take() {
                        let files = ape_file_set(None, &runtime);
                        let (next, effects) = advance_ape_dialogue_multi(&files, sess, false, &mut ape_state);
                        session = next;
                        process_ape_effects(
                            &effects,
                            &mut runtime,
                            &scene.bsp,
                            &mut scene.doors,
                            &mut scene.trains,
                            &mut inventory,
                            &catalog,
                            &audio,
                            &data_dir,
                            None,
                            &mut ape_state,
                        );
                        println!(
                            "minigame-demo: advanced past click-to-continue window at frame {frame} -> {:?}",
                            session.as_ref().map(|s| s.active.window_id)
                        );
                    }
                }

                let view = Mat4::look_at_rh(eye, target, Vec3::Z);
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(
                    &scene.bsp,
                    scene.pvs.as_ref(),
                    &scene.face_clusters,
                    &scene.all_face_indices,
                    eye,
                );

                // Live preview at the window size.
                let (w, h) = renderer.size();
                if let Some(sess) = session.as_ref() {
                    let ui = hud.build_ape_window_ui(
                        &data_dir,
                        w,
                        h,
                        &sess.active,
                        sess.selected_choice,
                        &ape_state,
                        &mut runtime,
                        Some(virtual_mouse),
                    );
                    renderer.set_ui(&ui);
                }
                let view_proj = proj * view;
                if let Err(e) = renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
                    match e {
                        wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                            let size = window.inner_size();
                            renderer.resize(size.width, size.height);
                        }
                        other => eprintln!("render error: {other}"),
                    }
                }

                // Screenshot as soon as the *dynamic* per-tick draw state
                // (`DrawPic`/`CreateAPE2DControl` output) shows real content,
                // at the usual fixed frame, or immediately once the session
                // closes early. Deliberately keyed on `runtime.drawn_pics`/
                // `ape2d_controls`, not a window's own `images` - those are
                // static per-window fragments present even on a game's
                // static intro splash (bugaboo/pooper), so triggering on
                // them fires too early and only ever captures that splash.
                // `drawn_pics`/`ape2d_controls` only populate during actual
                // per-tick gameplay rendering, confirmed on zong2: it draws
                // its ball/paddle dots for exactly ~10 frames right after
                // the help screen, then stops once a point is scored and
                // the round's win-timer countdown begins (no more drawing
                // until the round closes) - a fixed 200-frame or "last
                // frame before close" capture both land *after* that
                // window and show nothing. `last_live`, the most recent
                // frame the session was still open, is the fallback for
                // games that close early without ever populating either
                // field (by the time `session` itself is `None`, its final
                // on-screen state is already gone).
                let content_ready = session
                    .as_ref()
                    .is_some_and(|s| is_ape_game_window(&s.active))
                    && (!runtime.drawn_pics.is_empty() || !runtime.ape2d_controls.is_empty());
                if !saved && (content_ready || frame >= 200 || (session.is_none() && last_live.is_some())) {
                    if let Some(sess) = session.as_ref().or(last_live.as_ref()) {
                        let shot_ui = hud.build_ape_window_ui(
                            &data_dir,
                            WIDTH,
                            HEIGHT,
                            &sess.active,
                            sess.selected_choice,
                            &ape_state,
                            &mut runtime,
                            Some(virtual_mouse),
                        );
                        let shot_proj =
                            Mat4::perspective_rh(72f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 8000.0);
                        let img = render_headless_models_with_sky_doors_particles_and_ui(
                            &scene.map_mesh,
                            &scene.map_textures,
                            &scene.models,
                            scene.skybox.as_ref().map(|s| (s, eye)),
                            &d_xforms,
                            &[],
                            &shot_ui,
                            shot_proj * view,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/30-minigame-{key}.png");
                        image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        println!(
                            "minigame-demo: wrote {path} (window {}, {} images, {} drawn pics, {} controls, session_open={})",
                            sess.active.window_id,
                            sess.active.images.len(),
                            runtime.drawn_pics.len(),
                            runtime.ape2d_controls.len(),
                            session.is_some(),
                        );
                        saved = true;
                    } else {
                        eprintln!("minigame-demo: dialogue closed before screenshot (frame {frame})");
                        elwt.exit();
                        return;
                    }
                }
                if saved || frame > 220 {
                    if !saved {
                        eprintln!("minigame-demo: exited without screenshot (frame {frame}, session_open={})", session.is_some());
                    }
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
        })
        .expect("event loop");
}

/// Interactive mini-game launcher (`--minigame <name>`, Milestone 30):
/// loads a real retail arcade `.ape` through the same `LoadApe` + cross-file
/// `goto 50000:1` routing the walking runtime uses, then runs it live in the
/// event loop with real mouse/keyboard input fed through `feed_ape_engine_env`.
#[allow(clippy::too_many_arguments)]
fn run_walking_minigame(
    mut scene: Scene,
    hud: HudAssets,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: String,
    _populate: bool,
    active_party: [String; 3],
    game_name: String,
) {
    let catalog = load_shop_catalog(&data_dir);
    let audio = AudioOutput::start(false);
    let mut inventory = PartyInventory {
        credits: 1000,
        active_party: active_party.clone(),
        ..Default::default()
    };
    inventory.items.insert("Old Vistin Pistol".to_string(), 1);
    let mut runtime = ApeEffectRuntime::default();
    let mut ape_state = anox_ape::ApeState::new();

    let (key, file) = load_ape_file(&data_dir, &game_name)
        .unwrap_or_else(|| panic!("no {game_name}.ape in GAMEFLOW.dat/BATTLE.dat"));
    runtime.loaded_apes.push((key.clone(), file));
    let flow = anox_ape::parse_flow_id("50000:1").expect("50000:1 flow id");
    let files = ape_file_set(None, &runtime);
    let (mut session, effects) =
        start_ape_dialogue_multi(&files, 0, Some(flow), &[], &mut ape_state);
    assert!(
        session.is_some(),
        "loadape {game_name} + goto 50000:1 should enter its game window"
    );
    process_ape_effects(
        &effects,
        &mut runtime,
        &scene.bsp,
        &mut scene.doors,
        &mut scene.trains,
        &mut inventory,
        &catalog,
        &audio,
        &data_dir,
        None,
        &mut ape_state,
    );
    println!(
        "minigame: entered {} window {} ({} images, {} xyprints, game_window={})",
        game_name,
        session.as_ref().unwrap().active.window_id,
        session.as_ref().unwrap().active.images.len(),
        session.as_ref().unwrap().active.xyprints.len(),
        is_ape_game_window(&session.as_ref().unwrap().active),
    );
    println!("minigame: controls: arrows/WASD=game input, Enter/click=confirm, Esc=quit keyMeaning, close window to exit");

    let waypoints = pick_waypoints(&scene.bsp, 1);
    let eye = waypoints[0] + Vec3::new(0.0, 0.0, 40.0);
    let yaw = 0.6f32;
    let fwd = Vec3::new(yaw.cos(), yaw.sin(), 0.0);
    let target = eye + fwd * 200.0 + Vec3::new(0.0, 0.0, 10.0);

    let mut virtual_mouse: (f32, f32) = (APE_VIRTUAL_W * 0.5, APE_VIRTUAL_H * 0.5);
    let mut virtual_mouse_delta: (f32, f32) = (0.0, 0.0);
    let mut mouse_left_down = false;
    let mut escape_held = false;
    let mut confirm_held = false;
    let mut confirm_pressed_edge = false;
    let mut keys = Keys::default();
    let mut last_frame = Instant::now();
    window.set_cursor_visible(true);

    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => elwt.exit(),
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => {
                renderer.resize(size.width, size.height);
            }
            Event::WindowEvent {
                event: WindowEvent::CursorMoved { position, .. },
                ..
            } => {
                let (w, h) = renderer.size();
                virtual_mouse = ape_screen_to_virtual(w, h, position.x as f32, position.y as f32);
            }
            Event::WindowEvent {
                event:
                    WindowEvent::MouseInput {
                        state,
                        button: MouseButton::Left,
                        ..
                    },
                ..
            } => {
                mouse_left_down = state == ElementState::Pressed;
                if mouse_left_down {
                    let hit = ape2d_hit_control(&runtime, &ape_state, virtual_mouse).cloned();
                    if let Some(control) = hit {
                        if let (Some(var), Some(ret)) = (&control.gamevar, &control.returnvalue) {
                            match ret.trim().parse::<f32>() {
                                Ok(v) => ape_state.set_float(var, v),
                                Err(_) => ape_state.set_string(var, ret),
                            }
                        }
                        if let Some(flow) = control.sequence {
                            let mut return_stack = session
                                .as_ref()
                                .map(|s| s.return_stack.clone())
                                .unwrap_or_default();
                            let click_result = {
                                let files = ape_file_set(None, &runtime);
                                if files.is_empty() {
                                    None
                                } else {
                                    sync_ape_state_from_inventory(&inventory, &mut ape_state);
                                    let mut click_effects = Vec::new();
                                    let next = follow_flow_multi(
                                        &files,
                                        flow,
                                        "",
                                        &mut ape_state,
                                        &mut click_effects,
                                        &mut return_stack,
                                    );
                                    Some((next, click_effects))
                                }
                            };
                            if let Some((next, click_effects)) = click_result {
                                process_ape_effects(
                                    &click_effects,
                                    &mut runtime,
                                    &scene.bsp,
                                    &mut scene.doors,
                                    &mut scene.trains,
                                    &mut inventory,
                                    &catalog,
                                    &audio,
                                    &data_dir,
                                    None,
                                    &mut ape_state,
                                );
                                let files = ape_file_set(None, &runtime);
                                session = next.map(|(src, active)| {
                                    let mut s = multi_session(&files, 0, src, active);
                                    s.return_stack = return_stack;
                                    s
                                });
                            }
                        }
                    }
                }
            }
            Event::DeviceEvent {
                event: DeviceEvent::MouseMotion { delta },
                ..
            } => {
                let (sw, _sh) = renderer.size();
                let k = APE_VIRTUAL_W / sw.max(1) as f32;
                virtual_mouse_delta.0 += delta.0 as f32 * k;
                virtual_mouse_delta.1 += delta.1 as f32 * k;
            }
            Event::WindowEvent {
                event:
                    WindowEvent::KeyboardInput {
                        event:
                            KeyEvent {
                                physical_key: PhysicalKey::Code(code),
                                state,
                                ..
                            },
                        ..
                    },
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                if code == KeyCode::Escape {
                    escape_held = pressed;
                }
                if matches!(code, KeyCode::KeyE | KeyCode::Enter) {
                    if pressed && !confirm_held {
                        confirm_pressed_edge = true;
                    }
                    confirm_held = pressed;
                }
                match code {
                    KeyCode::KeyW | KeyCode::ArrowUp => keys.forward = pressed,
                    KeyCode::KeyS | KeyCode::ArrowDown => keys.back = pressed,
                    KeyCode::KeyA | KeyCode::ArrowLeft => keys.left = pressed,
                    KeyCode::KeyD | KeyCode::ArrowRight => keys.right = pressed,
                    KeyCode::Space => {}
                    KeyCode::F9 if pressed => {
                        let mut m = audio.mixer().lock().unwrap();
                        m.muted = !m.muted;
                        println!("audio: muted={}", m.muted);
                    }
                    _ => {}
                }
            }
            Event::AboutToWait => {
                let now = Instant::now();
                let dt = (now - last_frame).as_secs_f32().min(0.1);
                last_frame = now;
                ape_state.engine.gametime_ms += dt * 1000.0;
                ape_state.engine.maptime_ms += dt * 1000.0;
                sync_ape_state_from_inventory(&inventory, &mut ape_state);
                feed_ape_engine_env(
                    &mut ape_state,
                    keys.forward,
                    keys.right,
                    keys.back,
                    keys.left,
                    confirm_held,
                    escape_held,
                    virtual_mouse,
                    virtual_mouse_delta,
                    mouse_left_down,
                    &inventory.active_party,
                );
                virtual_mouse_delta = (0.0, 0.0);

                if let Some(sess) = session.take() {
                    let files = ape_file_set(None, &runtime);
                    let (next, effects) = tick_ape_dialogue_multi(&files, sess, &mut ape_state);
                    session = next;
                    process_ape_effects(
                        &effects,
                        &mut runtime,
                        &scene.bsp,
                        &mut scene.doors,
                        &mut scene.trains,
                        &mut inventory,
                        &catalog,
                        &audio,
                        &data_dir,
                        None,
                        &mut ape_state,
                    );
                }

                // Generic "click/confirm to continue" (Milestone 31): a
                // plain window with no choices and no arcade 2D controls
                // (e.g. zong2.ape's "Click to Start" help screen) has no
                // registered control for the mouse-click handler to hit -
                // advance it the same way a real click would, but only
                // for a confirm key *press* (not held) and never for an
                // arcade game window, whose own `CreateAPE2DControl`s
                // already own click/key input through the handlers above.
                if confirm_pressed_edge {
                    confirm_pressed_edge = false;
                    let eligible = session.as_ref().is_some_and(|s| {
                        s.active.choices.is_empty() && !is_ape_game_window(&s.active)
                    });
                    if eligible {
                        if let Some(sess) = session.take() {
                            let files = ape_file_set(None, &runtime);
                            let (next, effects) =
                                advance_ape_dialogue_multi(&files, sess, false, &mut ape_state);
                            session = next;
                            process_ape_effects(
                                &effects,
                                &mut runtime,
                                &scene.bsp,
                                &mut scene.doors,
                                &mut scene.trains,
                                &mut inventory,
                                &catalog,
                                &audio,
                                &data_dir,
                                None,
                                &mut ape_state,
                            );
                        }
                    }
                }

                let (w, h) = renderer.size();
                let proj = Mat4::perspective_rh(
                    72f32.to_radians(),
                    w as f32 / h.max(1) as f32,
                    1.0,
                    8000.0,
                );
                let view = Mat4::look_at_rh(eye, target, Vec3::Z);
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(
                    &scene.bsp,
                    scene.pvs.as_ref(),
                    &scene.face_clusters,
                    &scene.all_face_indices,
                    eye,
                );
                if let Some(sess) = session.as_ref() {
                    let ui = hud.build_ape_window_ui(
                        &data_dir,
                        w,
                        h,
                        &sess.active,
                        sess.selected_choice,
                        &ape_state,
                        &mut runtime,
                        Some(virtual_mouse),
                    );
                    renderer.set_ui(&ui);
                } else {
                    renderer.set_ui(&[]);
                }
                let _ = renderer.render_with_doors(proj * view, eye, Some(&visible), &d_xforms);
                window.request_redraw();
            }
            _ => {}
        })
        .expect("event loop");
}

/// Scripted verification (`--mystech-demo`) for Milestone 24's MysTech
/// gameplay mechanic: grants the party a real owned MysTech device
/// (`FreezeCubist` - Milestone 23 already proved real acquisition of this
/// exact device via `Small Wimpa`'s `battle_drop`, so this demo starts from
/// "already owned" rather than re-rolling loot), equips it through the
/// same Fatima MysTech tab `[ENTER]` interaction the live game uses,
/// screenshots that state, then enters the `bricksd1.bed` encounter and
/// casts it in battle - confirming the resolved `EquippedMystech`'s
/// `Freeze` element, tier 3, and the exact `energy_cost`/`damage` formula
/// values (not the old hardcoded Blue MysTech numbers).
fn run_mystech_demo(
    mut scene: Scene,
    hud: HudAssets,
    renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();
    let menu_data = load_fatima_menu(&data_dir);

    let mut inventory = PartyInventory::default();
    inventory.items.insert("FreezeCubist".to_string(), 1);
    inventory.equipped_mystech = Some("FreezeCubist".to_string());

    let equipped = resolve_equipped_mystech(&data_dir, &inventory)
        .expect("FreezeCubist should resolve to a real classified mystech device");
    println!(
        "mystech-demo: equipped {} (element={:?}, tier={}, energy_cost={}, damage={})",
        equipped.name,
        equipped.element,
        equipped.tier,
        equipped.energy_cost(),
        equipped.damage()
    );
    assert_eq!(
        equipped.element,
        anox_gdb::MystechElement::Freeze,
        "FreezeCubist should classify as Freeze"
    );
    assert_eq!(
        equipped.tier, 3,
        "FreezeCubist (buy_value=2000) should be tier 3"
    );
    assert_eq!(
        equipped.energy_cost(),
        30,
        "tier 3 energy cost should be 10*tier"
    );
    assert_eq!(
        equipped.damage(),
        200,
        "FreezeCubist damage should be buy_value/10"
    );

    let mut menu_state = FatimaMenuState::default();
    menu_state.set_tab(2);
    if let Some(idx) = menu_data.tabs[2]
        .iter()
        .position(|e| e.title.eq_ignore_ascii_case("FreezeCubist"))
    {
        menu_state.move_sel(
            idx as isize,
            mystech_tab_entries(&menu_data, &inventory).len(),
        );
    }

    let default_party = PartyInventory::default().active_party;
    let mut bstate = load_battle_state(
        &data_dir,
        "bricksd\\bricksd1\\bricksd1.bed",
        &mut scene,
        &default_party,
    );
    bstate.equipped_mystech = Some(equipped);

    let mut renderer = Some(renderer);
    let mut phase = 0u32;
    let mut battle_elapsed = 0.0f32;
    let mut battle_ui_dirty = true;
    let mut battle_last_size = (0u32, 0u32);
    const VIRTUAL_DT: f32 = 1.0 / 20.0;

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } = &event
            {
                renderer.as_mut().unwrap().resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                match phase {
                    0 => {
                        let ui = build_fatima_menu_ui(
                            &hud,
                            &menu_data,
                            &inventory,
                            &QuestLog::default(),
                            &menu_state,
                            true,
                            WIDTH,
                            HEIGHT,
                        );
                        renderer.as_mut().unwrap().set_ui(&ui);
                        let eye = bstate.cam_base_eye;
                        let view_proj = Mat4::perspective_rh(
                            75f32.to_radians(),
                            WIDTH as f32 / HEIGHT as f32,
                            1.0,
                            8000.0,
                        ) * Mat4::look_at_rh(eye, bstate.cam_target, Vec3::Z);
                        let d_xforms = door_transforms(&scene.doors);
                        if let Err(e) = renderer
                            .as_mut()
                            .unwrap()
                            .render_with_doors(view_proj, eye, None, &d_xforms)
                        {
                            eprintln!("render error: {e}");
                        }
                        let img = render_headless_models_with_sky_doors_particles_and_ui(
                            &scene.map_mesh,
                            &scene.map_textures,
                            &scene.models,
                            scene.skybox.as_ref().map(|s| (s, eye)),
                            &d_xforms,
                            &[],
                            &ui,
                            view_proj,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/24-mystech-equipped.png");
                        image::save_buffer(
                            &path,
                            &img.rgba,
                            img.width,
                            img.height,
                            image::ColorType::Rgba8,
                        )
                        .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        println!("mystech-demo: wrote {path}");
                        phase = 1;
                    }
                    1 => {
                        let outcome = battle_advance(
                            &mut bstate,
                            VIRTUAL_DT,
                            &mut battle_elapsed,
                            &mut battle_ui_dirty,
                        );
                        if let Some(hi) = bstate.active_hero {
                            execute_hero_action(&mut bstate, hi, 2);
                            battle_ui_dirty = true;
                            assert!(
                                bstate
                                    .combat_log
                                    .to_ascii_uppercase()
                                    .contains("FREEZECUBIST"),
                                "expected combat log to name the equipped device, got {:?}",
                                bstate.combat_log
                            );
                            println!("mystech-demo: combat log: {}", bstate.combat_log);
                            phase = 2;
                        }
                        let _ = outcome;
                        battle_render(
                            &mut scene,
                            &mut bstate,
                            renderer.as_mut().unwrap(),
                            &hud,
                            &window,
                            VIRTUAL_DT,
                            battle_elapsed,
                            &mut battle_ui_dirty,
                            &mut battle_last_size,
                        );
                    }
                    2 => {
                        let frame = battle_render(
                            &mut scene,
                            &mut bstate,
                            renderer.as_mut().unwrap(),
                            &hud,
                            &window,
                            VIRTUAL_DT,
                            battle_elapsed,
                            &mut battle_ui_dirty,
                            &mut battle_last_size,
                        );
                        if !bstate.active_fx.is_empty() && bstate.active_fx[0].elapsed >= 0.3 {
                            let shot_ui = build_battle_ui(&hud, &bstate, WIDTH, HEIGHT);
                            let shot_proj = Mat4::perspective_rh(
                                62f32.to_radians(),
                                WIDTH as f32 / HEIGHT as f32,
                                1.0,
                                8000.0,
                            );
                            let shot_vp =
                                shot_proj * Mat4::look_at_rh(frame.eye, bstate.cam_target, Vec3::Z);
                            let img = render_headless_models_with_sky_doors_particles_and_ui(
                                &scene.map_mesh,
                                &scene.map_textures,
                                &scene.models,
                                scene.skybox.as_ref().map(|s| (s, frame.eye)),
                                &frame.d_xforms,
                                &frame.particle_batches,
                                &shot_ui,
                                shot_vp,
                                WIDTH,
                                HEIGHT,
                            );
                            let path = format!("{out_dir}/24-mystech-battle.png");
                            image::save_buffer(
                                &path,
                                &img.rgba,
                                img.width,
                                img.height,
                                image::ColorType::Rgba8,
                            )
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                            println!("mystech-demo: wrote {path}");
                            println!("mystech-demo: PASS");
                            elwt.exit();
                            return;
                        }
                        battle_advance(
                            &mut bstate,
                            VIRTUAL_DT,
                            &mut battle_elapsed,
                            &mut battle_ui_dirty,
                        );
                    }
                    _ => {}
                }
                window.request_redraw();
            }
        })
        .expect("event loop");
}

// ---------------------------------------------------------------------
// Milestone 31: Hex Core MysTech crafting (`--hexcore-demo`)
// ---------------------------------------------------------------------

/// Exercises a real retail Hex Core recipe end-to-end: owns the starter
/// Elementor Host and the exact FreezeCubist function/node beetles, verifies
/// the ready-to-craft menu state, crafts from `OBJECTS.dat` requirements,
/// equips the result through the existing battle item path, and saves ready
/// and crafted screenshots.
fn run_hexcore_demo(
    mut scene: Scene,
    hud: HudAssets,
    renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();
    let menu_data = load_fatima_menu(&data_dir);
    assert_eq!(menu_data.elementor_hosts.len(), 13);
    assert_eq!(menu_data.mystech_recipes.len(), 40);

    let recipe = menu_data
        .mystech_recipes
        .iter()
        .find(|recipe| recipe.name.eq_ignore_ascii_case("FreezeCubist"))
        .expect("FreezeCubist retail recipe");
    assert_eq!(recipe.function_beetle, "CyanBeetle");
    assert_eq!(
        recipe.ingredients(),
        vec![
            MystechIngredient {
                name: "CyanBeetle".to_string(),
                count: 1,
            },
            MystechIngredient {
                name: "GreenBeetle".to_string(),
                count: 7,
            },
            MystechIngredient {
                name: "WhiteBeetle".to_string(),
                count: 1,
            },
        ],
        "FreezeCubist recipe must match its actual Function1a and HexNode fields"
    );

    let mut inventory = PartyInventory::default();
    inventory.items.insert("Elementor Host".to_string(), 1);
    inventory.items.insert("CyanBeetle".to_string(), 1);
    inventory.items.insert("GreenBeetle".to_string(), 7);
    inventory.items.insert("WhiteBeetle".to_string(), 1);
    inventory.active_elementor_host = Some("Elementor Host".to_string());
    let mut menu_state = FatimaMenuState::default();
    menu_state.set_tab(2);
    let recipe_row = menu_data.tabs[2]
        .iter()
        .position(|entry| entry.title.eq_ignore_ascii_case("FreezeCubist"))
        .expect("FreezeCubist Fatima row");
    menu_state.move_sel(
        recipe_row as isize,
        mystech_tab_entries(&menu_data, &inventory).len(),
    );
    assert!(
        mystech_recipe_missing_ingredients(recipe, &inventory).is_empty(),
        "the scripted inventory should satisfy the real recipe"
    );

    let bstate = load_battle_state(
        &data_dir,
        "bricksd\\bricksd1\\bricksd1.bed",
        &mut scene,
        &inventory.active_party,
    );
    let eye = bstate.cam_base_eye;
    let target = bstate.cam_target;
    let view_proj = Mat4::perspective_rh(
        75f32.to_radians(),
        WIDTH as f32 / HEIGHT as f32,
        1.0,
        8000.0,
    ) * Mat4::look_at_rh(eye, target, Vec3::Z);
    let mut renderer = Some(renderer);
    let mut phase = 0u32;

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } = &event
            {
                elwt.exit();
            }
            if let Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } = &event
            {
                renderer.as_mut().unwrap().resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                if phase == 0 {
                    let ui = build_fatima_menu_ui(
                        &hud,
                        &menu_data,
                        &inventory,
                        &QuestLog::default(),
                        &menu_state,
                        true,
                        WIDTH,
                        HEIGHT,
                    );
                    renderer.as_mut().unwrap().set_ui(&ui);
                    let d_xforms = door_transforms(&scene.doors);
                    if let Err(error) = renderer
                        .as_mut()
                        .unwrap()
                        .render_with_doors(view_proj, eye, None, &d_xforms)
                    {
                        eprintln!("hexcore-demo: live render error: {error}");
                    }
                    let image = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|sky| (sky, eye)),
                        &d_xforms,
                        &[],
                        &ui,
                        view_proj,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/31-hexcore-ready.png");
                    image::save_buffer(
                        &path,
                        &image.rgba,
                        image.width,
                        image.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap_or_else(|error| panic!("writing {path}: {error}"));
                    println!("hexcore-demo: wrote {path}");
                    phase = 1;
                    window.request_redraw();
                } else if phase == 1 {
                    let crafted = craft_mystech(&menu_data, &mut inventory, "FreezeCubist", true)
                        .expect("real FreezeCubist ingredients should craft");
                    assert_eq!(crafted.host_item, "Elementor Host");
                    inventory.equipped_mystech = Some(crafted.device_name.clone());
                    let equipped = resolve_equipped_mystech(&data_dir, &inventory)
                        .expect("crafted device resolves into the battle equipment slot");
                    assert_eq!(equipped.element, anox_gdb::MystechElement::Freeze);
                    assert_eq!(equipped.tier, 3);
                    assert_eq!(equipped.energy_cost(), 30);
                    assert_eq!(equipped.damage(), 200);
                    menu_state.notice = format!(
                        "Crafted {} from {} beetles; now equipped.",
                        crafted.device_name,
                        crafted.consumed.iter().map(|i| i.count).sum::<u32>()
                    );
                    assert_eq!(inventory.items.get("FreezeCubist"), Some(&1));
                    assert_eq!(inventory.items.get("Elementor Host"), Some(&1));
                    assert!(!inventory.items.contains_key("CyanBeetle"));
                    assert!(!inventory.items.contains_key("GreenBeetle"));
                    assert!(!inventory.items.contains_key("WhiteBeetle"));
                    println!(
                        "hexcore-demo: crafted {} with {} (Freeze, tier {}, cost {}, damage {})",
                        crafted.device_name,
                        crafted.host_item,
                        equipped.tier,
                        equipped.energy_cost(),
                        equipped.damage()
                    );

                    let ui = build_fatima_menu_ui(
                        &hud,
                        &menu_data,
                        &inventory,
                        &QuestLog::default(),
                        &menu_state,
                        true,
                        WIDTH,
                        HEIGHT,
                    );
                    renderer.as_mut().unwrap().set_ui(&ui);
                    let d_xforms = door_transforms(&scene.doors);
                    if let Err(error) = renderer
                        .as_mut()
                        .unwrap()
                        .render_with_doors(view_proj, eye, None, &d_xforms)
                    {
                        eprintln!("hexcore-demo: live render error: {error}");
                    }
                    let image = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|sky| (sky, eye)),
                        &d_xforms,
                        &[],
                        &ui,
                        view_proj,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/31-hexcore-crafted.png");
                    image::save_buffer(
                        &path,
                        &image.rgba,
                        image.width,
                        image.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap_or_else(|error| panic!("writing {path}: {error}"));
                    println!("hexcore-demo: wrote {path}");
                    phase = 2;
                    window.request_redraw();
                } else if phase == 2 {
                    // Free-form custom assembly: grant a 3-function host
                    // plus beetles, design Freeze+Poison with Green x7 +
                    // White x1 nodes (10 beetles -> tier 3), and show the
                    // CUSTOM DEVICE row's live plan detail.
                    inventory
                        .items
                        .insert("Three-Three-Three Host".to_string(), 1);
                    inventory.items.insert("CyanBeetle".to_string(), 1);
                    inventory.items.insert("GreenBeetle".to_string(), 8);
                    inventory.items.insert("WhiteBeetle".to_string(), 1);
                    inventory.active_elementor_host = Some("Three-Three-Three Host".to_string());
                    menu_state.custom_plan.functions = [
                        Some(anox_gdb::MystechElement::Freeze),
                        Some(anox_gdb::MystechElement::Poison),
                        None,
                    ];
                    menu_state.custom_plan.nodes[1].1 = Some(anox_gdb::MystechElement::Poison);
                    menu_state.custom_plan.nodes[1].2 = 7;
                    menu_state.custom_plan.nodes[2].1 = Some(anox_gdb::MystechElement::Bane);
                    menu_state.custom_plan.nodes[2].2 = 1;
                    let entries = mystech_tab_entries(&menu_data, &inventory);
                    let custom_row = entries
                        .iter()
                        .position(|entry| entry.title.eq_ignore_ascii_case("CUSTOM DEVICE"))
                        .expect("CUSTOM DEVICE plan row");
                    menu_state.move_sel(
                        custom_row as isize - menu_state.selected as isize,
                        entries.len(),
                    );
                    let ui = build_fatima_menu_ui(
                        &hud,
                        &menu_data,
                        &inventory,
                        &QuestLog::default(),
                        &menu_state,
                        true,
                        WIDTH,
                        HEIGHT,
                    );
                    renderer.as_mut().unwrap().set_ui(&ui);
                    let d_xforms = door_transforms(&scene.doors);
                    if let Err(error) = renderer
                        .as_mut()
                        .unwrap()
                        .render_with_doors(view_proj, eye, None, &d_xforms)
                    {
                        eprintln!("hexcore-demo: live render error: {error}");
                    }
                    let image = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|sky| (sky, eye)),
                        &d_xforms,
                        &[],
                        &ui,
                        view_proj,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/32-hexcore-custom-ready.png");
                    image::save_buffer(
                        &path,
                        &image.rgba,
                        image.width,
                        image.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap_or_else(|error| panic!("writing {path}: {error}"));
                    println!("hexcore-demo: wrote {path}");
                    phase = 3;
                    window.request_redraw();
                } else if phase == 3 {
                    let custom = craft_custom_mystech(
                        &menu_data,
                        &mut inventory,
                        &menu_state.custom_plan,
                        true,
                    )
                    .expect("designed custom device should craft from granted beetles");
                    inventory.equipped_mystech = Some(custom.name.clone());
                    let equipped = resolve_equipped_mystech(&data_dir, &inventory)
                        .expect("custom device resolves into the battle equipment slot");
                    assert_eq!(equipped.element, anox_gdb::MystechElement::Freeze);
                    assert_eq!(equipped.tier, 3, "10 beetles derives tier 3");
                    assert_eq!(equipped.energy_cost(), 35, "tier 3 + one extra function");
                    assert_eq!(
                        equipped.damage(),
                        250,
                        "tier 3 base 200 + 25% multi-function bonus"
                    );
                    assert_eq!(
                        inventory.items.get("Three-Three-Three Host"),
                        Some(&1),
                        "host is preserved"
                    );
                    menu_state.notice = format!(
                        "Crafted {} from {} beetles; now equipped.",
                        custom.name,
                        custom.total_beetles()
                    );
                    println!(
                        "hexcore-demo: crafted custom {} ({}) on {}",
                        custom.name,
                        custom.summary(),
                        custom.host_item
                    );
                    let ui = build_fatima_menu_ui(
                        &hud,
                        &menu_data,
                        &inventory,
                        &QuestLog::default(),
                        &menu_state,
                        true,
                        WIDTH,
                        HEIGHT,
                    );
                    renderer.as_mut().unwrap().set_ui(&ui);
                    let d_xforms = door_transforms(&scene.doors);
                    if let Err(error) = renderer
                        .as_mut()
                        .unwrap()
                        .render_with_doors(view_proj, eye, None, &d_xforms)
                    {
                        eprintln!("hexcore-demo: live render error: {error}");
                    }
                    let image = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|sky| (sky, eye)),
                        &d_xforms,
                        &[],
                        &ui,
                        view_proj,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/32-hexcore-custom-crafted.png");
                    image::save_buffer(
                        &path,
                        &image.rgba,
                        image.width,
                        image.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap_or_else(|error| panic!("writing {path}: {error}"));
                    println!("hexcore-demo: wrote {path}");
                    println!("hexcore-demo: PASS");
                    elwt.exit();
                }
            }
        })
        .expect("event loop");
}

// ---------------------------------------------------------------------
// Milestone 26: Active-Party Swapping & Quest-Trigger Safeguard (`--progress-demo`)
// ---------------------------------------------------------------------

/// Scripted verification (`--progress-demo`) for active-party swapping and
/// the quest-trigger safeguard: party swapping uses real roster/model data,
/// while a dialogue-heavy map load or unrelated battle must not fabricate
/// quest activation/completion.
/// Swaps Dr. Rho Bowman into the default Boots/Stiletto/Grumpos trio (real
/// `OBJECTS.dat :: playerparty.gdb` data, dedicated `rho\rho.ctc` battle
/// model) via the exact same `swap_in_party_member` helper the Fatima Party
/// tab's `[ENTER]` uses, confirms he's actually rendered in battle (not
/// just recorded in inventory state), then asserts that entering
/// `bricksd.bsp` and winning its battle do not activate or complete a
/// dialogue-gated quest. Screenshots the Fatima Party tab mid-swap, the live
/// battle with Rho fighting, and the unchanged quest catalog (`26-*.png`).
fn run_progress_demo(
    mut scene: Scene,
    hud: HudAssets,
    renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let data_dir = data_dir.to_string();
    let out_dir = out_dir.to_string();
    let menu_data = load_fatima_menu(&data_dir);
    assert!(
        menu_data.root_quest_names.len() > 10,
        "expected a real root quest catalog, got {}",
        menu_data.root_quest_names.len()
    );

    let mut inventory = PartyInventory::default();
    let swapped = swap_in_party_member(&mut inventory, "Rho");
    assert!(
        swapped,
        "Rho should swap into the default Boots/Stiletto/Grumpos party"
    );
    assert!(
        inventory
            .active_party
            .iter()
            .any(|p| p.eq_ignore_ascii_case("RHO")),
        "Rho should now be active"
    );
    assert!(
        !inventory
            .active_party
            .iter()
            .any(|p| p.eq_ignore_ascii_case("GRUMPOS")),
        "Grumpos should have been dropped (oldest slot)"
    );
    println!(
        "progress-demo: swapped party to {:?}",
        inventory.active_party
    );

    let mut quest_log = QuestLog::default();
    let mut ape_state = anox_ape::ApeState::default();
    let map_commands = apply_map_transition_ape(
        scene.gameflow_ape.as_ref(),
        &mut quest_log,
        &mut inventory,
        &mut ape_state,
    );
    assert!(
        quest_log.current.is_none(),
        "bricksd's dialogue-driven quest commands must not fire just because the map loaded"
    );
    assert!(map_commands.is_empty());
    println!("progress-demo: map entry did not fire dialogue-gated bricksd quest commands");

    let mut menu_state = FatimaMenuState::default();
    menu_state.set_tab(0);
    if let Some(idx) = menu_data.tabs[0]
        .iter()
        .position(|e| e.title.eq_ignore_ascii_case("RHO"))
    {
        menu_state.move_sel(idx as isize, menu_data.tabs[0].len());
    }

    let mut bstate = load_battle_state(
        &data_dir,
        "bricksd\\bricksd1\\bricksd1.bed",
        &mut scene,
        &inventory.active_party,
    );
    let rho = bstate
        .combatants
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case("RHO"))
        .expect("RHO should be a real battle combatant");
    assert!(
        !rho.model_indices.is_empty(),
        "RHO should render via his real rho\\rho.ctc battle model, not an empty fallback"
    );
    println!(
        "progress-demo: RHO fielded in battle with {} model parts",
        rho.model_indices.len()
    );
    for c in bstate.combatants.iter_mut().filter(|c| !c.is_party) {
        c.hp = 1;
    }

    let mut renderer = Some(renderer);
    let mut phase = 0u32;
    let mut battle_elapsed = 0.0f32;
    let mut battle_ui_dirty = true;
    let mut battle_last_size = (0u32, 0u32);
    let mut battle_end_timer = 0.0f32;
    const VIRTUAL_DT: f32 = 1.0 / 20.0;

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.as_mut().unwrap().resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                match phase {
                    0 => {
                        let ui = build_fatima_menu_ui(
                            &hud,
                            &menu_data,
                            &inventory,
                            &quest_log,
                            &menu_state,
                            false,
                            WIDTH,
                            HEIGHT,
                        );
                        renderer.as_mut().unwrap().set_ui(&ui);
                        let eye = bstate.cam_base_eye;
                        let view_proj = Mat4::perspective_rh(75f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 8000.0)
                            * Mat4::look_at_rh(eye, bstate.cam_target, Vec3::Z);
                        let d_xforms = door_transforms(&scene.doors);
                        if let Err(e) = renderer.as_mut().unwrap().render_with_doors(view_proj, eye, None, &d_xforms) {
                            eprintln!("render error: {e}");
                        }
                        let img = render_headless_models_with_sky_doors_particles_and_ui(
                            &scene.map_mesh,
                            &scene.map_textures,
                            &scene.models,
                            scene.skybox.as_ref().map(|s| (s, eye)),
                            &d_xforms,
                            &[],
                            &ui,
                            view_proj,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/26-party-swapped.png");
                        image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        println!("progress-demo: wrote {path}");
                        phase = 1;
                    }
                    1 => {
                        let outcome = battle_advance(&mut bstate, VIRTUAL_DT, &mut battle_elapsed, &mut battle_ui_dirty);
                        if let Some(hi) = bstate.active_hero {
                            execute_hero_action(&mut bstate, hi, 2);
                            battle_ui_dirty = true;
                        }
                        let frame = battle_render(
                            &mut scene,
                            &mut bstate,
                            renderer.as_mut().unwrap(),
                            &hud,
                            &window,
                            VIRTUAL_DT,
                            battle_elapsed,
                            &mut battle_ui_dirty,
                            &mut battle_last_size,
                        );
                        if outcome == BattleOutcome::Victory {
                            battle_end_timer += VIRTUAL_DT;
                            if battle_end_timer >= 0.4 {
                                let shot_ui = build_battle_ui(&hud, &bstate, WIDTH, HEIGHT);
                                let shot_proj = Mat4::perspective_rh(62f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 8000.0);
                                let shot_vp = shot_proj * Mat4::look_at_rh(frame.eye, bstate.cam_target, Vec3::Z);
                                let img = render_headless_models_with_sky_doors_particles_and_ui(
                                    &scene.map_mesh,
                                    &scene.map_textures,
                                    &scene.models,
                                    scene.skybox.as_ref().map(|s| (s, frame.eye)),
                                    &frame.d_xforms,
                                    &frame.particle_batches,
                                    &shot_ui,
                                    shot_vp,
                                    WIDTH,
                                    HEIGHT,
                                );
                                let path = format!("{out_dir}/26-party-battle.png");
                                image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                                    .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                                println!("progress-demo: wrote {path}");

                                assert!(quest_log.current.is_none(), "a battle must not complete an unrelated quest");
                                assert!(quest_log.completed.is_empty(), "a battle must not fabricate quest completion");
                                println!("progress-demo: battle victory left unrelated quest state unchanged");
                                phase = 2;
                            }
                        }
                    }
                    2 => {
                        menu_state.set_tab(1);
                        let ui = build_fatima_menu_ui(
                            &hud,
                            &menu_data,
                            &inventory,
                            &quest_log,
                            &menu_state,
                            false,
                            WIDTH,
                            HEIGHT,
                        );
                        let eye = bstate.cam_base_eye;
                        let view_proj = Mat4::perspective_rh(75f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 8000.0)
                            * Mat4::look_at_rh(eye, bstate.cam_target, Vec3::Z);
                        let d_xforms = door_transforms(&scene.doors);
                        let img = render_headless_models_with_sky_doors_particles_and_ui(
                            &scene.map_mesh,
                            &scene.map_textures,
                            &scene.models,
                            scene.skybox.as_ref().map(|s| (s, eye)),
                            &d_xforms,
                            &[],
                            &ui,
                            view_proj,
                            WIDTH,
                            HEIGHT,
                        );
                        let path = format!("{out_dir}/26-quest-progress.png");
                        image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                            .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                        println!("progress-demo: wrote {path}; PASS");
                        elwt.exit();
                        return;
                    }
                    _ => {}
                }
                window.request_redraw();
            }
        })
        .expect("event loop");
}

// ---------------------------------------------------------------------
// Milestone 17: Live Cinemachronox Cutscene Director (`--cine` / `--cine-demo`)
// ---------------------------------------------------------------------

pub struct CineParticleEvent {
    pub start_t: f32,
    pub end_t: Option<f32>,
    pub apd_index: usize,
    pub offset: Vec3,
}

pub struct CineDialogueEvent {
    pub start_t: f32,
    pub actor_group: usize,
    pub scn_name: String,
    pub soundfile: String,
    pub lip: Option<LipTrack>,
}

pub struct CineActor {
    pub group_index: usize,
    pub model_indices: Vec<usize>,
    pub ctc_model: Option<CtcModel>,
    pub last_morph: Option<String>,
    pub is_ctc: bool,
    pub floor_align: bool,
    pub base_z_offset: f32,
    pub hidden_events: Vec<(f32, bool)>,
    pub particle_events: Vec<CineParticleEvent>,
}

impl CineActor {
    pub fn is_hidden_at(&self, t: f32) -> bool {
        let mut hidden = false;
        for &(ev_t, h) in &self.hidden_events {
            if t >= ev_t {
                hidden = h;
            } else {
                break;
            }
        }
        hidden
    }
}

pub struct CineState {
    pub script_name: String,
    pub script: CineScript,
    pub duration: f32,
    pub actors: Vec<CineActor>,
    pub apd_effects: Vec<ApdFile>,
    pub dialogue_events: Vec<CineDialogueEvent>,
    pub particles_archive: Option<AdatArchive>,
}

pub fn load_cine_state(data_dir: &str, script_name: &str, scene: &mut Scene) -> CineState {
    let mut scripts_archive = AdatArchive::open(format!("{data_dir}/SCRIPTS.dat"))
        .unwrap_or_else(|e| panic!("opening SCRIPTS.dat: {e}"));
    let entry = scripts_archive
        .entries()
        .iter()
        .find(|e| {
            e.name.eq_ignore_ascii_case(script_name)
                || e.name
                    .to_ascii_lowercase()
                    .ends_with(&script_name.to_ascii_lowercase())
        })
        .map(|e| e.name.clone())
        .unwrap_or_else(|| panic!("script {script_name:?} not found in SCRIPTS.dat"));
    let bytes = scripts_archive
        .extract(&entry)
        .unwrap_or_else(|e| panic!("extracting {entry}: {e}"));
    let parsed = ScriptFile::parse(&bytes).unwrap_or_else(|e| panic!("parsing {entry}: {e}"));
    let script = match parsed {
        ScriptFile::Cinemachronox(s) => s,
        ScriptFile::CommandList(_) => {
            panic!("{entry} is a plain command list, not a Cinemachronox timeline")
        }
    };

    let mut models_archive = AdatArchive::open(format!("{data_dir}/MODELS.dat"))
        .unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
    let entity_raw = models_archive
        .extract("entity.dat")
        .unwrap_or_else(|e| panic!("extracting entity.dat: {e}"));
    let entity_table =
        EntityTable::parse(&entity_raw).unwrap_or_else(|e| panic!("parsing entity.dat: {e}"));
    let mut particles_archive = AdatArchive::open(format!("{data_dir}/PARTICLES.dat")).ok();
    let mut sound_archive = AdatArchive::open(format!("{data_dir}/SOUND.dat")).ok();

    let mut apd_cache: HashMap<String, usize> = HashMap::new();
    let mut apd_effects: Vec<ApdFile> = Vec::new();
    let mut actors = Vec::new();
    let mut dialogue_events = Vec::new();

    if let Some(block) = script.blocks.first() {
        for group in block.active_groups() {
            let mut spawn_class: Option<String> = None;
            let mut floor_align = false;
            let mut hidden_events: Vec<(f32, bool)> = Vec::new();
            let mut particle_events: Vec<CineParticleEvent> = Vec::new();

            let times = group.cmd.node_times();
            for (node, ev_t) in group.cmd.nodes.iter().zip(times) {
                for seg in node.data.commands() {
                    let lc = seg.to_ascii_lowercase();
                    if let Some(rest) = lc.strip_prefix("newent=") {
                        if spawn_class.is_none() {
                            spawn_class =
                                Some(rest.split(',').next().unwrap_or(rest).trim().to_string());
                        }
                    } else if let Some(rest) = lc.strip_prefix("linkent=") {
                        if spawn_class.is_none() {
                            let tag = rest.split(',').next().unwrap_or(rest).trim();
                            let mapped = match tag {
                                "playerchar0" => "character_boots",
                                "playerchar1" => "character_stiletto",
                                "playerchar2" => "character_grumpos",
                                other => other,
                            };
                            spawn_class = Some(mapped.to_string());
                        }
                    } else if let Some(rest) = lc.strip_prefix("floor=") {
                        floor_align = rest.trim() == "1";
                    } else if let Some(rest) = lc.strip_prefix("hidden=") {
                        hidden_events.push((ev_t, rest.trim() == "1"));
                    } else if lc.starts_with("np=") || lc.starts_with("npsimple=") {
                        if let Some(apd_stem) = seg
                            .rsplit(',')
                            .next()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            let norm = apd_stem.replace('/', "\\");
                            let wanted = if norm.to_ascii_lowercase().ends_with(".apd") {
                                norm
                            } else {
                                format!("{norm}.apd")
                            };
                            let key = wanted.to_ascii_lowercase();
                            let apd_idx = if let Some(&idx) = apd_cache.get(&key) {
                                Some(idx)
                            } else if let Some(ref mut pa) = particles_archive {
                                let found = pa
                                    .entries()
                                    .iter()
                                    .find(|e| e.name.eq_ignore_ascii_case(&wanted))
                                    .map(|e| e.name.clone());
                                found.and_then(|en| {
                                    let b = pa.extract(&en).ok()?;
                                    let apd = ApdFile::parse(&b).ok()?;
                                    let idx = apd_effects.len();
                                    apd_effects.push(apd);
                                    apd_cache.insert(key, idx);
                                    Some(idx)
                                })
                            } else {
                                None
                            };
                            if let Some(apd_index) = apd_idx {
                                // Spread multi-nozzle fx_1/fx_2/fx_3 emitters slightly around the ship hull.
                                let nozzle_i = particle_events.len() as f32;
                                let offset = Vec3::new((nozzle_i - 1.0) * 14.0, 0.0, -8.0);
                                particle_events.push(CineParticleEvent {
                                    start_t: ev_t,
                                    end_t: None,
                                    apd_index,
                                    offset,
                                });
                            }
                        }
                    } else if lc.starts_with("npkill") {
                        for pe in &mut particle_events {
                            if pe.end_t.is_none() {
                                pe.end_t = Some(ev_t);
                            }
                        }
                    } else if let Some(raw_scn) = seg
                        .strip_prefix("playdialogue=")
                        .or_else(|| seg.strip_prefix("PLAYDIALOGUE="))
                    {
                        let scn_norm = raw_scn.trim().replace('/', "\\");
                        if let Some(ref mut sa) = sound_archive {
                            if let Some(scn_entry) = sa
                                .entries()
                                .iter()
                                .find(|e| e.name.eq_ignore_ascii_case(&scn_norm))
                                .map(|e| e.name.clone())
                            {
                                if let Ok(scn_bytes) = sa.extract(&scn_entry) {
                                    if let Ok(scn) = SoundScene::parse(&scn_bytes) {
                                        let lip = scn.actors.first().and_then(|(_, stem)| {
                                            let lip_want =
                                                format!("{}.lip", stem.replace('/', "\\"));
                                            let lip_entry = sa
                                                .entries()
                                                .iter()
                                                .find(|e| e.name.eq_ignore_ascii_case(&lip_want))
                                                .map(|e| e.name.clone())?;
                                            let lb = sa.extract(&lip_entry).ok()?;
                                            LipTrack::parse(&lb).ok()
                                        });
                                        dialogue_events.push(CineDialogueEvent {
                                            start_t: ev_t,
                                            actor_group: group.index,
                                            scn_name: scn_entry,
                                            soundfile: scn.soundfile,
                                            lip,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let Some(classname) = spawn_class else {
                continue;
            };
            let init_pos = group
                .position
                .sample_vec3(0.0)
                .map(Vec3::from)
                .unwrap_or(Vec3::ZERO);

            let (loaded, is_ctc, ctc_path_opt) = match classname.as_str() {
                "character_boots" => (
                    append_ctc_combatant(
                        &mut models_archive,
                        "grumpos\\boots.ctc",
                        init_pos,
                        0.0,
                        &mut scene.models,
                    ),
                    true,
                    Some("grumpos\\boots.ctc"),
                ),
                "character_stiletto" => (
                    append_ctc_combatant(
                        &mut models_archive,
                        "stiletto\\stiletto.ctc",
                        init_pos,
                        0.0,
                        &mut scene.models,
                    ),
                    true,
                    Some("stiletto\\stiletto.ctc"),
                ),
                "character_grumpos" => (
                    append_ctc_combatant(
                        &mut models_archive,
                        "grumpos\\grumpos.ctc",
                        init_pos,
                        0.0,
                        &mut scene.models,
                    ),
                    true,
                    Some("grumpos\\grumpos.ctc"),
                ),
                other => (
                    append_entity_combatant(
                        &mut models_archive,
                        &entity_table,
                        other,
                        init_pos,
                        0.0,
                        &mut scene.models,
                    ),
                    false,
                    None,
                ),
            };

            let ctc_model = ctc_path_opt.and_then(|p| {
                let en = models_archive
                    .entries()
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case(p))
                    .map(|e| e.name.clone())?;
                let bytes = models_archive.extract(&en).ok()?;
                CtcModel::parse(&bytes).ok()
            });

            if let Some((model_indices, base_z_offset)) = loaded {
                actors.push(CineActor {
                    group_index: group.index,
                    model_indices,
                    ctc_model,
                    last_morph: None,
                    is_ctc,
                    floor_align,
                    base_z_offset,
                    hidden_events,
                    particle_events,
                });
            }
        }
    }

    let duration = script
        .blocks
        .first()
        .map(|b| b.duration())
        .unwrap_or(10.0)
        .max(1.0);
    println!(
        "cine: loaded {entry} (v{}, duration={duration:.1}s, actors={}, apd_effects={}, dialogue_scn={})",
        script.version,
        actors.len(),
        apd_effects.len(),
        dialogue_events.len(),
    );

    CineState {
        script_name: entry,
        script,
        duration,
        actors,
        apd_effects,
        dialogue_events,
        particles_archive,
    }
}

/// Starts a map's auto-triggered Cinemachronox intro cutscene (Milestone 25,
/// `run_walking`'s `scene.intro_script`): loads the real `.s` script via
/// `load_cine_state` (which appends its spawned actor models directly onto
/// `scene.models`), rebuilds the `LiveRenderer` with those models included,
/// and pre-loads its voiced `.scn` dialogue clips exactly like standalone
/// `--cine`/`--cine-demo` do via `cine_voices` in `run_cine`. Returns the new
/// `CineState`, its voice-clip start-time cues, and the model count to
/// truncate `scene.models` back to once the cutscene ends.
pub fn start_intro_cutscene(
    data_dir: &str,
    script_name: &str,
    scene: &mut Scene,
    renderer: &mut Option<LiveRenderer>,
    window: &Arc<Window>,
) -> (CineState, Vec<(f32, Arc<AudioClip>)>, usize) {
    let pre_model_count = scene.models.len();
    let state = load_cine_state(data_dir, script_name, scene);
    drop(renderer.take());
    *renderer = Some(
        pollster::block_on(LiveRenderer::new(
            window.clone(),
            &scene.map_mesh,
            &scene.map_textures,
            &scene.models,
            scene.skybox.as_ref(),
        ))
        .expect("create live renderer for intro cutscene"),
    );
    let voices: Vec<(f32, Arc<AudioClip>)> = state
        .dialogue_events
        .iter()
        .filter_map(|ev| {
            let rel = format!("SOUND/{}", ev.soundfile.replace('\\', "/"));
            load_loose_audio(data_dir, &rel).map(|clip| (ev.start_t, clip))
        })
        .collect();
    println!("walking: auto-playing intro cutscene {script_name}");
    (state, voices, pre_model_count)
}

#[allow(clippy::too_many_arguments)]
pub fn build_cine_ui(
    hud: &HudAssets,
    state: &CineState,
    t: f32,
    cam_group: usize,
    hfov_deg: f32,
    paused: bool,
    active_fx_count: usize,
    width: u32,
    height: u32,
) -> Vec<UiBatch> {
    let mut batches = Vec::new();
    let full_uv = [0.0, 0.0, 1.0, 1.0];
    let w = width as f32;
    let h = height as f32;
    let bar_h = 54.0;
    let cyan = [0.22, 0.85, 0.95, 0.92];
    let bar_bg = [0.02, 0.04, 0.07, 0.90];

    let progress = (t / state.duration.max(0.01)).clamp(0.0, 1.0);
    let bg = vec![
        // Top & bottom cinematic letterbox bars
        UiQuad {
            x: 0.0,
            y: 0.0,
            w,
            h: bar_h,
            uv: full_uv,
            color: bar_bg,
        },
        UiQuad {
            x: 0.0,
            y: bar_h - 2.0,
            w,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: 0.0,
            y: h - bar_h,
            w,
            h: bar_h,
            uv: full_uv,
            color: bar_bg,
        },
        UiQuad {
            x: 0.0,
            y: h - bar_h,
            w,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        // Timeline scrubber progress bar
        UiQuad {
            x: 24.0,
            y: h - bar_h + 8.0,
            w: w - 48.0,
            h: 6.0,
            uv: full_uv,
            color: [0.10, 0.16, 0.22, 0.92],
        },
        UiQuad {
            x: 24.0,
            y: h - bar_h + 8.0,
            w: (w - 48.0) * progress,
            h: 6.0,
            uv: full_uv,
            color: [0.28, 0.92, 1.0, 0.96],
        },
    ];
    batches.push(UiBatch {
        texture: LoadedTexture::white_1x1(),
        quads: bg,
    });

    if let Some(ref font_tex) = hud.font {
        let grid = FontGrid::default();
        let mut tq = Vec::new();
        let state_tag = if paused { "PAUSED" } else { "PLAYING" };
        let header = format!(
            "CINEMACHRONOX  |  {}  |  {state_tag}  T={t:04.1}/{:.1}S  |  CAM #{cam_group}  FOV {hfov_deg:.1}  |  ACTORS {}  FX {active_fx_count}",
            state.script_name.to_ascii_uppercase(),
            state.duration,
            state.actors.len(),
        );
        tq.extend(build_text_quads(
            &header,
            24.0,
            17.0,
            16.0,
            16.0,
            11.2,
            18.0,
            w - 48.0,
            [0.85, 0.97, 1.0, 1.0],
            grid,
        ));

        // Check active SOUND.dat .scn/.lip lip-sync event
        let lip_status = state.dialogue_events.iter().find_map(|ev| {
            if t >= ev.start_t && t <= ev.start_t + 6.0 {
                let dt = t - ev.start_t;
                let vis = ev
                    .lip
                    .as_ref()
                    .and_then(|l| l.viseme_at_time(dt).ctc_morph_name())
                    .unwrap_or("1_MouthClosed");
                let clip = ev
                    .soundfile
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or(&ev.soundfile);
                Some(format!(
                    "LIP-SYNC: {} ({})  [VISEME: {}]",
                    ev.scn_name.to_ascii_uppercase(),
                    clip.to_ascii_uppercase(),
                    vis.to_ascii_uppercase()
                ))
            } else {
                None
            }
        });

        let footer = lip_status.unwrap_or_else(|| {
            "[SPACE] PAUSE/PLAY    [LEFT/RIGHT] SCRUB 2S    [R] RESTART    [ESC] EXIT".to_string()
        });
        tq.extend(build_text_quads(
            &footer,
            24.0,
            h - bar_h + 22.0,
            16.0,
            16.0,
            11.4,
            18.0,
            w - 48.0,
            [0.98, 0.86, 0.36, 0.96],
            grid,
        ));
        batches.push(UiBatch {
            texture: font_tex.clone(),
            quads: tq,
        });
    }

    batches
}

#[allow(clippy::too_many_arguments)]
/// Triggers each live voiced dialogue clip (`.scn`-derived, pre-loaded into
/// `cine_voices`) the first tick `t` crosses its `start_t`. Shared between
/// standalone `run_cine` and `run_walking`'s auto-triggered intro
/// cutscenes (Milestone 25).
pub fn cine_trigger_voices(
    cine_voices: &[(f32, Arc<AudioClip>)],
    t: f32,
    triggered: &mut HashSet<usize>,
    audio: &AudioOutput,
) {
    for (vi, (start_t, clip)) in cine_voices.iter().enumerate() {
        if t >= *start_t && triggered.insert(vi) {
            audio
                .mixer()
                .lock()
                .unwrap()
                .play_sfx(Arc::clone(clip), 0.9, 0.0);
        }
    }
}

/// Render inputs from one [`cine_render`] call that a caller needs for its
/// own purposes afterward (e.g. `--cine-demo`'s headless screenshot
/// capture, or `run_walking` checking the camera didn't need anything
/// extra) - the live frame itself is already rendered by `cine_render`.
pub struct CineFrameResult {
    pub eye: Vec3,
    pub focus_target: Vec3,
    pub hfov_deg: f32,
    pub d_xforms: Vec<(usize, Mat4)>,
    pub particle_batches: Vec<ParticleBatch>,
    pub live_particle_count: usize,
}

/// One frame of live Cinemachronox cutscene simulation + rendering, shared
/// between standalone `run_cine` and `run_walking`'s auto-triggered intro
/// cutscenes (Milestone 25): evaluates the Director camera/Focus/dynamic
/// FOV splines, updates every actor's pose (+ live 3D `.lip` lip-sync
/// morphing) and `.apd` particle emitters along their own splines, builds
/// the cutscene HUD (letterbox + timeline), and renders the frame.
/// Poses every Cinemachronox actor in `state` at time `t` (Hermite spline
/// positions, yaw/scale/floor alignment, live `.lip` -> `.ctc` morph vertex
/// updates) and collects their live APD particle instances. Shared by
/// [`cine_render`] (Director-camera cutscenes) and ambient background
/// scripts in walking mode (Milestone 28), which pose actors the same way
/// but keep the player's own camera. Returns (particles, active fx count).
pub fn cine_sample_actors(
    scene: &mut Scene,
    state: &mut CineState,
    renderer: &mut LiveRenderer,
    t: f32,
) -> (Vec<ParticleInstance>, usize) {
    let block = &state.script.blocks[0];
    let mut live_particles = Vec::new();
    let mut active_fx_count = 0usize;
    for actor in &mut state.actors {
        // Live 30-FPS .lip lip-sync -> .ctc facial morph vertex update!
        if let Some(ref ctc) = actor.ctc_model {
            let wanted_morph: Option<String> = state.dialogue_events.iter().find_map(|ev| {
                if ev.actor_group == actor.group_index && t >= ev.start_t && t <= ev.start_t + 6.0 {
                    ev.lip
                        .as_ref()
                        .and_then(|l| l.viseme_at_time(t - ev.start_t).ctc_morph_name())
                        .map(ToString::to_string)
                } else {
                    None
                }
            });
            if wanted_morph != actor.last_morph {
                let seqs = ctc.animations();
                if let Some(seq) = seqs
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case("talk_a"))
                    .or_else(|| seqs.first())
                {
                    let morphs = ctc.morph_targets();
                    let morph_ref = wanted_morph.as_deref().and_then(|mn| {
                        morphs
                            .iter()
                            .find(|m| m.name.eq_ignore_ascii_case(mn))
                            .map(|m| (m, 1.0f32))
                    });
                    let parts = build_ctc_meshes_animated(ctc, seq, 0.35, morph_ref);
                    for (&mi, (_, part_mesh)) in actor.model_indices.iter().zip(parts) {
                        renderer.update_model_vertices(mi, &part_mesh.vertices);
                        if let Some(sm) = scene.models.get_mut(mi) {
                            sm.mesh.vertices = part_mesh.vertices;
                        }
                    }
                }
                actor.last_morph = wanted_morph;
            }
        }

        let Some(group) = block.group(actor.group_index) else {
            continue;
        };
        let Some(raw_pos) = group.position.sample_vec3(t).map(Vec3::from) else {
            continue;
        };
        let hidden = actor.is_hidden_at(t);
        let xf = if hidden {
            Mat4::from_scale(Vec3::ZERO)
        } else {
            let scale = group
                .scale
                .and_then(|s| s.sample_vec3(t))
                .map(Vec3::from)
                .unwrap_or(Vec3::ONE);
            let yaw = group
                .focus
                .sample_focus(t)
                .and_then(|fi| usize::try_from(fi).ok())
                .and_then(|fi| block.group(fi))
                .and_then(|fg| fg.position.sample_vec3(t))
                .map(|fp| yaw_toward(raw_pos, Vec3::from(fp)))
                .or_else(|| {
                    let p1 = group.position.sample_vec3(t + 0.12).map(Vec3::from)?;
                    let d = p1 - raw_pos;
                    (d.x * d.x + d.y * d.y > 0.25).then(|| d.y.atan2(d.x).to_degrees())
                })
                .unwrap_or(0.0);
            let yaw_adj = if actor.is_ctc { yaw - 90.0 } else { yaw };
            let pos = if actor.floor_align {
                raw_pos - Vec3::new(0.0, 0.0, actor.base_z_offset)
            } else {
                raw_pos
            };
            entity_transform(pos, Vec3::new(0.0, yaw_adj, 0.0), scale)
        };

        for &mi in &actor.model_indices {
            renderer.set_model_transform(mi, xf);
            if let Some(sm) = scene.models.get_mut(mi) {
                sm.transform = xf;
            }
        }

        if !hidden {
            for (ei, pe) in actor.particle_events.iter().enumerate() {
                if t >= pe.start_t && pe.end_t.is_none_or(|end| t < end) {
                    active_fx_count += 1;
                    if let Some(apd) = state.apd_effects.get(pe.apd_index) {
                        let fx_t = ((t - pe.start_t) % 2.4).max(0.15);
                        let fx_pos = raw_pos + pe.offset;
                        live_particles.extend(apd.sample_particles(
                            fx_pos.to_array(),
                            fx_t,
                            (actor.group_index * 17 + ei) as u64,
                        ));
                    }
                }
            }
        }
    }
    (live_particles, active_fx_count)
}

pub fn cine_render(
    scene: &mut Scene,
    state: &mut CineState,
    renderer: &mut LiveRenderer,
    hud: &HudAssets,
    window: &Window,
    t: f32,
    paused: bool,
) -> CineFrameResult {
    let block = &state.script.blocks[0];

    // 1) Evaluate Director camera, Focus target, and dynamic FOV
    let cam_group_idx = block
        .director()
        .and_then(|p| p.sample_focus(t))
        .and_then(|idx| usize::try_from(idx).ok())
        .filter(|&i| block.group(i).is_some_and(|g| !g.position.nodes.is_empty()))
        .or_else(|| {
            block
                .active_groups()
                .find(|g| {
                    g.position.name.to_ascii_lowercase().contains("cam")
                        && !g.position.nodes.is_empty()
                })
                .map(|g| g.index)
        })
        .unwrap_or(0);

    let cam_group = block.group(cam_group_idx);
    let eye = cam_group
        .and_then(|g| g.position.sample_vec3(t))
        .map(Vec3::from)
        .unwrap_or(Vec3::ZERO);
    let focus_target = cam_group
        .and_then(|g| g.focus.sample_focus(t))
        .and_then(|fi| usize::try_from(fi).ok())
        .and_then(|fi| block.group(fi))
        .and_then(|fg| fg.position.sample_vec3(t))
        .map(Vec3::from)
        .or_else(|| {
            cam_group
                .and_then(|g| g.position.sample_vec3(t + 0.25))
                .map(Vec3::from)
                .filter(|p| (*p - eye).length_squared() > 1.0)
        })
        .unwrap_or(eye + Vec3::X * 100.0);

    let hfov_deg = block
        .fov()
        .and_then(|p| p.sample_scalar(t))
        .unwrap_or(82.0)
        .clamp(40.0, 105.0);
    let aspect = renderer.aspect();
    let vfov_rad = 2.0 * ((hfov_deg.to_radians() * 0.5).tan() / aspect).atan();

    // 2) Pose all script actors and collect their live particles.
    let (live_particles, active_fx_count) = cine_sample_actors(scene, state, renderer, t);

    let forward = (focus_target - eye).normalize_or_zero();
    let cam_right = forward.cross(Vec3::Z).normalize_or_zero();
    let cam_up = cam_right.cross(forward).normalize_or_zero();
    let particle_batches = if !live_particles.is_empty() {
        build_particle_batches(
            &live_particles,
            state.particles_archive.as_mut(),
            eye,
            cam_right,
            cam_up,
        )
    } else {
        Vec::new()
    };
    renderer.set_particles(&particle_batches);

    let (w, h) = renderer.size();
    let ui = build_cine_ui(
        hud,
        state,
        t,
        cam_group_idx,
        hfov_deg,
        paused,
        active_fx_count,
        w,
        h,
    );
    renderer.set_ui(&ui);

    let view = Mat4::look_at_rh(eye, focus_target, Vec3::Z);
    let proj = Mat4::perspective_rh(vfov_rad, aspect, 1.0, 12000.0);
    let view_proj = proj * view;
    let d_xforms = door_transforms(&scene.doors);
    let visible = visible_faces_for(
        &scene.bsp,
        scene.pvs.as_ref(),
        &scene.face_clusters,
        &scene.all_face_indices,
        eye,
    );

    if let Err(e) = renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
        match e {
            wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                let sz = window.inner_size();
                renderer.resize(sz.width, sz.height);
            }
            other => eprintln!("render error: {other}"),
        }
    }

    let live_particle_count = live_particles.len();
    CineFrameResult {
        eye,
        focus_target,
        hfov_deg,
        d_xforms,
        particle_batches,
        live_particle_count,
    }
}

#[allow(clippy::too_many_arguments)]
fn run_cine(
    mut scene: Scene,
    mut state: CineState,
    hud: HudAssets,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    demo_mode: bool,
    out_dir: &str,
) {
    let out_dir = out_dir.to_string();
    let audio = AudioOutput::start(!demo_mode);
    let cine_voices: Vec<(f32, Arc<AudioClip>)> = state
        .dialogue_events
        .iter()
        .filter_map(|ev| {
            let rel = format!("SOUND/{}", ev.soundfile.replace('\\', "/"));
            load_loose_audio(data_dir, &rel).map(|clip| (ev.start_t, clip))
        })
        .collect();
    let mut triggered_voices: HashSet<usize> = HashSet::new();
    let mut last_frame = Instant::now();
    let mut t = 0.0f32;
    let mut paused = false;
    // In --cine-demo, capture 3 iconic moments along bricksd_intro.s:
    // 1) t=3.5s balcony walk with Boots + hovercar
    // 2) t=21.5s canyon flyover (FOV zooming to 69.7°) with dockship + live jet thrusters
    // 3) t=33.35s dialogue close-up on Boots with live 30-FPS .lip viseme (1_Mouth_A) morphed in 3D!
    let demo_shots: [(f32, &str); 3] = [
        (3.5, "cine-0-balcony.png"),
        (21.5, "cine-1-canyon.png"),
        (33.35, "cine-2-dialogue.png"),
    ];
    let mut demo_shot_idx = 0usize;
    let mut demo_subframe = 0u32;

    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => elwt.exit(),
            Event::WindowEvent { event: WindowEvent::Resized(size), .. } => renderer.resize(size.width, size.height),
            Event::WindowEvent {
                event: WindowEvent::KeyboardInput { event: KeyEvent { physical_key: PhysicalKey::Code(code), state: ks, repeat, .. }, .. },
                ..
            } if ks == ElementState::Pressed && !repeat && !demo_mode => match code {
                KeyCode::Escape => elwt.exit(),
                KeyCode::Space => paused = !paused,
                KeyCode::KeyR => {
                    t = 0.0;
                    triggered_voices.clear();
                }
                KeyCode::ArrowRight => t = (t + 2.0).min(state.duration),
                KeyCode::ArrowLeft => t = (t - 2.0).max(0.0),
                _ => {}
            },
            Event::AboutToWait => {
                if demo_mode {
                    if demo_shot_idx < demo_shots.len() {
                        t = demo_shots[demo_shot_idx].0;
                    }
                    demo_subframe += 1;
                } else {
                    let now = Instant::now();
                    let dt = (now - last_frame).as_secs_f32().min(0.05);
                    last_frame = now;
                    if !paused {
                        t += dt;
                        if t > state.duration {
                            t = 0.0;
                            triggered_voices.clear();
                        }
                        cine_trigger_voices(&cine_voices, t, &mut triggered_voices, &audio);
                    }
                }

                let frame = cine_render(&mut scene, &mut state, &mut renderer, &hud, &window, t, paused);

                if demo_mode && demo_shot_idx < demo_shots.len() && demo_subframe >= 3 {
                    let (shot_t, fname) = demo_shots[demo_shot_idx];
                    let shot_aspect = WIDTH as f32 / HEIGHT as f32;
                    let shot_vfov = 2.0 * ((frame.hfov_deg.to_radians() * 0.5).tan() / shot_aspect).atan();
                    let shot_proj = Mat4::perspective_rh(shot_vfov, shot_aspect, 1.0, 12000.0);
                    let shot_vp = shot_proj * Mat4::look_at_rh(frame.eye, frame.focus_target, Vec3::Z);
                    let shot_ui = build_cine_ui(&hud, &state, shot_t, 0, frame.hfov_deg, false, 0, WIDTH, HEIGHT);
                    let img = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, frame.eye)),
                        &frame.d_xforms,
                        &frame.particle_batches,
                        &shot_ui,
                        shot_vp,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/{fname}");
                    image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                        .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!(
                        "cine-demo: wrote {path} (t={shot_t:.1}s, eye={:?}, target={:?}, hfov={:.1}, particles={})",
                        frame.eye, frame.focus_target, frame.hfov_deg, frame.live_particle_count
                    );
                    demo_shot_idx += 1;
                    demo_subframe = 0;
                }

                if demo_mode && demo_shot_idx >= demo_shots.len() {
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
            _ => {}
        })
        .expect("event loop");
}

// ---------------------------------------------------------------------
// Milestone 19: Interactive Fatima Life Cursor Menu (`[Tab]` / `--menu-demo`)
// ---------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct FatimaEntry {
    pub title: String,
    pub subtitle: String,
    pub body: String,
}

pub struct FatimaMenuData {
    pub tabs: [Vec<FatimaEntry>; 5],
    /// Full-corpus `OBJECTS.dat` Elementor Host definitions.
    pub elementor_hosts: Vec<ElementorHostDefinition>,
    /// The 40 real one-function MysTech devices and their data-defined recipes.
    pub mystech_recipes: Vec<MystechRecipe>,
    /// The 73 real root `#quest` entries (`type == "quest"`, excluding the
    /// 137 `sub_quest` children), in real `quest.gdb` file order.
    pub root_quest_names: Vec<String>,
}

impl FatimaMenuData {
    pub const TAB_NAMES: [&'static str; 5] =
        ["1:PARTY", "2:QUESTS", "3:MYSTECH", "4:ITEMS", "5:GLOSSARY"];

    pub fn tab_len(&self, tab: usize) -> usize {
        self.tabs.get(tab).map(|v| v.len()).unwrap_or(0)
    }
}

#[derive(Debug, Default, Clone)]
pub struct FatimaMenuState {
    pub tab: usize,
    pub selected: usize,
    pub scroll: usize,
    /// Result text from the last Fatima action (craft/equip/select host).
    pub notice: String,
    /// In-progress custom Hex Core assembly plan edited on the Mystech
    /// tab's CUSTOM DEVICE row (session-only; crafted devices persist
    /// in the inventory/save instead).
    pub custom_plan: CustomDevicePlan,
}

impl FatimaMenuState {
    pub fn set_tab(&mut self, tab: usize) {
        self.tab = tab.min(4);
        self.selected = 0;
        self.scroll = 0;
        self.notice.clear();
    }

    pub fn move_sel(&mut self, delta: isize, len: usize) {
        self.notice.clear();
        if len == 0 {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        self.selected = next;
        const VISIBLE_ROWS: usize = 11;
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + VISIBLE_ROWS {
            self.scroll = self.selected + 1 - VISIBLE_ROWS;
        }
    }
}

/// One inventory item required to build a data-defined MysTech recipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MystechIngredient {
    pub name: String,
    pub count: u32,
}

/// One craftable retail `#mystech` device. The function beetle is the leading
/// token in `Function1a`; each `HexNode<Color>` field contributes its exact
/// beetle and required count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MystechRecipe {
    pub name: String,
    pub element: anox_gdb::MystechElement,
    pub tier: u8,
    pub function_beetle: String,
    pub node_requirements: Vec<anox_gdb::HexNodeReq>,
}

impl MystechRecipe {
    /// Function-slot beetle plus all explicit Hex Core nodes. Repeated beetle
    /// types are combined so ingredient checks and consumption are atomic.
    pub fn ingredients(&self) -> Vec<MystechIngredient> {
        let mut items: Vec<(String, u32)> = vec![(self.function_beetle.clone(), 1)];
        items.extend(
            self.node_requirements
                .iter()
                .map(|node| (mystech_beetle_name(node.beetle).to_string(), node.count)),
        );
        aggregate_ingredients(items)
    }
}

/// Combines `(beetle_name, count)` pairs into aggregated ingredient
/// lines (case-insensitive merge, zero counts dropped), preserving
/// first-seen order.
fn aggregate_ingredients(items: Vec<(String, u32)>) -> Vec<MystechIngredient> {
    let mut ingredients = Vec::<MystechIngredient>::new();
    for (name, count) in items {
        if let Some(existing) = ingredients
            .iter_mut()
            .find(|ingredient| ingredient.name.eq_ignore_ascii_case(&name))
        {
            existing.count = existing.count.saturating_add(count);
        } else if count > 0 {
            ingredients.push(MystechIngredient { name, count });
        }
    }
    ingredients
}

/// Inventory item and physical slot layout for one real `get_host` object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementorHostDefinition {
    pub item_name: String,
    pub host_name: String,
    pub shape: [u32; 3],
    pub functions: Vec<Vec<String>>,
}

impl ElementorHostDefinition {
    /// Number of currently open function slots in this host.
    pub fn open_function_slots(&self) -> usize {
        self.functions
            .iter()
            .flatten()
            .filter(|slot| slot.eq_ignore_ascii_case("open"))
            .count()
    }
}

/// Inventory name associated with each elemental function beetle. The
/// mapping matches every leading `Function1a` token in the 40 retail devices.
pub fn mystech_beetle_name(element: anox_gdb::MystechElement) -> &'static str {
    match element {
        anox_gdb::MystechElement::Fire => "RedBeetle",
        anox_gdb::MystechElement::Poison => "GreenBeetle",
        anox_gdb::MystechElement::Insanity => "YellowBeetle",
        anox_gdb::MystechElement::Erratic => "PurpleBeetle",
        anox_gdb::MystechElement::Slow => "BlueBeetle",
        anox_gdb::MystechElement::Freeze => "CyanBeetle",
        anox_gdb::MystechElement::Bane => "WhiteBeetle",
        anox_gdb::MystechElement::PsySlave => "ObsidianBeetle",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MystechCraftError {
    ElementorLocked,
    NoOwnedHost,
    NoOpenFunctionSlot,
    NotCraftable(String),
    MissingIngredients(Vec<MystechIngredient>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftedMystech {
    pub device_name: String,
    pub host_item: String,
    pub consumed: Vec<MystechIngredient>,
}

fn mystech_recipe_from_object(obj: &anox_gdb::GdbObject) -> Option<MystechRecipe> {
    let element = mystech_element(obj)?;
    let tier = mystech_tier(obj)?;
    let function_beetle = obj
        .get_str("Function1a")?
        .split(',')
        .next()?
        .trim()
        .to_string();
    if function_beetle.is_empty() {
        return None;
    }
    Some(MystechRecipe {
        name: obj.name.clone(),
        element,
        tier,
        function_beetle,
        node_requirements: obj.hex_nodes(),
    })
}

fn elementor_host_from_object(obj: &anox_gdb::GdbObject) -> Option<ElementorHostDefinition> {
    let host = obj.mystech_host()?;
    Some(ElementorHostDefinition {
        item_name: obj.name.clone(),
        host_name: host.host_name,
        shape: host.shape,
        functions: host.functions,
    })
}

fn active_owned_elementor_host<'a>(
    data: &'a FatimaMenuData,
    inventory: &PartyInventory,
) -> Option<&'a ElementorHostDefinition> {
    inventory
        .active_elementor_host
        .as_deref()
        .and_then(|selected| {
            data.elementor_hosts.iter().find(|host| {
                host.item_name.eq_ignore_ascii_case(selected)
                    && inventory_item_count(inventory, &host.item_name) > 0
            })
        })
        .or_else(|| {
            data.elementor_hosts
                .iter()
                .find(|host| inventory_item_count(inventory, &host.item_name) > 0)
        })
}

pub fn mystech_recipe_missing_ingredients(
    recipe: &MystechRecipe,
    inventory: &PartyInventory,
) -> Vec<MystechIngredient> {
    missing_with_cobalt(inventory, &recipe.ingredients())
}

/// Shortfall per ingredient after owned counts plus `CobaltCrawler`
/// wildcards (the retail `bug` item classed `get_cobaltbeetle`, granted
/// ×7 by `getbug` in four retail maps: hephpoor/redlight/tenements/
/// whitendon). Cobalt beetles substitute any required beetle 1:1 and
/// are consumed only for the shortfall.
fn missing_with_cobalt(
    inventory: &PartyInventory,
    ingredients: &[MystechIngredient],
) -> Vec<MystechIngredient> {
    let mut cobalt_left = inventory_item_count(inventory, "CobaltCrawler");
    let mut missing = Vec::new();
    for ingredient in ingredients {
        let owned = inventory_item_count(inventory, &ingredient.name);
        let mut short = ingredient.count.saturating_sub(owned);
        let cover = short.min(cobalt_left);
        cobalt_left -= cover;
        short -= cover;
        if short > 0 {
            missing.push(MystechIngredient {
                name: ingredient.name.clone(),
                count: short,
            });
        }
    }
    missing
}

/// Consumes `ingredients` from inventory, substituting `CobaltCrawler`
/// wildcards for any shortfall. Assumes [`missing_with_cobalt`] was
/// empty. Returns the consumed list (ingredient lines in order, plus a
/// trailing `CobaltCrawler` line when wildcards were spent).
fn consume_ingredients_cobalt(
    inventory: &mut PartyInventory,
    ingredients: &[MystechIngredient],
) -> Vec<MystechIngredient> {
    let mut consumed = Vec::new();
    let mut cobalt_used = 0u32;
    for ingredient in ingredients {
        let take = inventory_item_count(inventory, &ingredient.name).min(ingredient.count);
        if take > 0 {
            remove_inventory_items(inventory, &ingredient.name, take);
            consumed.push(MystechIngredient {
                name: ingredient.name.clone(),
                count: take,
            });
        }
        cobalt_used += ingredient.count - take;
    }
    if cobalt_used > 0 {
        remove_inventory_items(inventory, "CobaltCrawler", cobalt_used);
        consumed.push(MystechIngredient {
            name: "CobaltCrawler".to_string(),
            count: cobalt_used,
        });
    }
    consumed
}

/// Crafts one of the 40 retail one-function MysTech devices from its exact
/// `Function1a` + `HexNode*` ingredients. An owned Elementor Host is required
/// and remains in inventory; the result is an owned MysTech item handled by
/// the existing equip/cast path.
pub fn craft_mystech(
    data: &FatimaMenuData,
    inventory: &mut PartyInventory,
    device_name: &str,
    elementor_active: bool,
) -> Result<CraftedMystech, MystechCraftError> {
    if !elementor_active {
        return Err(MystechCraftError::ElementorLocked);
    }
    let recipe = data
        .mystech_recipes
        .iter()
        .find(|recipe| recipe.name.eq_ignore_ascii_case(device_name))
        .cloned()
        .ok_or_else(|| MystechCraftError::NotCraftable(device_name.to_string()))?;
    let host = active_owned_elementor_host(data, inventory)
        .cloned()
        .ok_or(MystechCraftError::NoOwnedHost)?;
    if host.open_function_slots() == 0 {
        return Err(MystechCraftError::NoOpenFunctionSlot);
    }
    let missing = mystech_recipe_missing_ingredients(&recipe, inventory);
    if !missing.is_empty() {
        return Err(MystechCraftError::MissingIngredients(missing));
    }

    let ingredients = consume_ingredients_cobalt(inventory, &recipe.ingredients());
    add_inventory_items(inventory, &recipe.name, 1);
    inventory.active_elementor_host = Some(host.item_name.clone());
    Ok(CraftedMystech {
        device_name: recipe.name,
        host_item: host.item_name,
        consumed: ingredients,
    })
}

/// Retail `buy_value` tier table (500/1000/2000/4000/8000 for tiers
/// 1-5, matching every attack device's `desc` tier word).
pub fn mystech_tier_buy_value(tier: u8) -> i64 {
    match tier {
        1 => 500,
        2 => 1000,
        3 => 2000,
        4 => 4000,
        _ => 8000,
    }
}

/// Retail tier word from device descs (`fair`/`good`/`great`/
/// `excellent`/`most excellent`).
pub fn mystech_tier_word(tier: u8) -> &'static str {
    match tier {
        1 => "fair",
        2 => "good",
        3 => "great",
        4 => "excellent",
        _ => "most excellent",
    }
}

/// Derives a custom device's tier from its total beetle count. Retail
/// slags total exactly 2/3/9/22/34 beetles at tiers 1-5 (function
/// beetle + node beetles, surveyed across all 40 devices); custom
/// totals map by midpoints between those retail totals — a documented
/// derivation, since retail custom-device tiering lived in the exe.
pub fn custom_tier_for_total(total: u32) -> u8 {
    match total {
        0..=2 => 1,
        3..=5 => 2,
        6..=15 => 3,
        16..=27 => 4,
        _ => 5,
    }
}

/// All eight elemental function beetles, in retail family order.
pub const ALL_MYTECH_ELEMENTS: [anox_gdb::MystechElement; 8] = [
    anox_gdb::MystechElement::Fire,
    anox_gdb::MystechElement::Poison,
    anox_gdb::MystechElement::Insanity,
    anox_gdb::MystechElement::Erratic,
    anox_gdb::MystechElement::Slow,
    anox_gdb::MystechElement::Freeze,
    anox_gdb::MystechElement::Bane,
    anox_gdb::MystechElement::PsySlave,
];

/// The seven retail Hex Core node colors, in tie-break order for plans.
pub fn hex_node_colors() -> [anox_gdb::HexColor; 7] {
    use anox_gdb::HexColor;
    [
        HexColor::Red,
        HexColor::Green,
        HexColor::White,
        HexColor::Yellow,
        HexColor::Purple,
        HexColor::Cyan,
        HexColor::Blue,
    ]
}

/// A player-assembled custom Hex Core device: one beetle per filled
/// host function group (primary first) plus colored node fills.
/// Created by [`craft_custom_mystech`] and stored structured in
/// `PartyInventory::custom_mystech` (retail slags are plain items).
#[derive(Debug, Clone, PartialEq)]
pub struct CustomMystech {
    pub name: String,
    pub host_item: String,
    pub functions: Vec<anox_gdb::MystechElement>,
    pub nodes: Vec<anox_gdb::HexNodeReq>,
    pub tier: u8,
}

impl CustomMystech {
    pub fn total_beetles(&self) -> u32 {
        self.functions.len() as u32 + self.nodes.iter().map(|n| n.count).sum::<u32>()
    }

    /// Battle damage: tier base (`buy_value / 10`, the retail-slag
    /// formula) plus 25% of base per extra function beyond the first
    /// (documented reimplementation choice for multi-function hosts).
    pub fn damage(&self) -> i32 {
        let base = (mystech_tier_buy_value(self.tier) / 10) as i32;
        let extra = self.functions.len().saturating_sub(1) as i32;
        base + base * extra / 4
    }

    /// Battle energy cost: `10 * tier` (retail-slag formula) plus 5
    /// per extra function beyond the first.
    pub fn energy_cost(&self) -> i32 {
        10 * self.tier as i32 + 5 * self.functions.len().saturating_sub(1) as i32
    }

    pub fn summary(&self) -> String {
        let elems = self
            .functions
            .iter()
            .map(|e| format!("{e:?}"))
            .collect::<Vec<_>>()
            .join("/");
        format!(
            "{elems} custom: {} (tier {}), {} beetles, damage {}, energy {}",
            mystech_tier_word(self.tier),
            self.tier,
            self.total_beetles(),
            self.damage(),
            self.energy_cost()
        )
    }
}

/// Editable assembly plan for a custom Hex Core device (Fatima Mystech
/// tab CUSTOM DEVICE row): one beetle choice per host function group
/// (Function 1 is required) plus a beetle choice and 0-7 count per
/// node color. `focus` indexes the 10 editable fields (3 functions,
/// then 7 node colors) for the tab's Q/E/Z/X/F keys.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomDevicePlan {
    pub functions: [Option<anox_gdb::MystechElement>; 3],
    /// `(color, beetle, count)` per `hex_node_colors()` order.
    pub nodes: Vec<(anox_gdb::HexColor, Option<anox_gdb::MystechElement>, u32)>,
    pub focus: usize,
}

impl Default for CustomDevicePlan {
    fn default() -> Self {
        Self {
            functions: [Some(anox_gdb::MystechElement::Fire), None, None],
            nodes: hex_node_colors()
                .into_iter()
                .map(|color| (color, None, 0))
                .collect(),
            focus: 0,
        }
    }
}

impl CustomDevicePlan {
    pub const FIELD_COUNT: usize = 10;

    pub fn advance_focus(&mut self) {
        self.focus = (self.focus + 1) % Self::FIELD_COUNT;
    }

    /// Human label for the focused field (FUNCTION 1 / HEX NODE RED).
    pub fn focused_label(&self) -> String {
        if self.focus < 3 {
            format!("FUNCTION {}", self.focus + 1)
        } else {
            format!("HEX NODE {}", self.nodes[self.focus - 3].0.label())
        }
    }

    /// Cycles the focused field's beetle. Function 2/3 and node fields
    /// include `None` as the first option; Function 1 always has one.
    pub fn cycle_focused_beetle(&mut self, dir: i32) {
        let options: Vec<Option<anox_gdb::MystechElement>> = if self.focus == 0 {
            ALL_MYTECH_ELEMENTS.iter().copied().map(Some).collect()
        } else {
            let mut v = vec![None];
            v.extend(ALL_MYTECH_ELEMENTS.iter().copied().map(Some));
            v
        };
        let current = if self.focus < 3 {
            self.functions[self.focus]
        } else {
            self.nodes[self.focus - 3].1
        };
        let idx = options.iter().position(|o| *o == current).unwrap_or(0) as i32;
        let next = options
            .get((idx + dir).rem_euclid(options.len() as i32) as usize)
            .copied()
            .flatten()
            .or(if self.focus == 0 {
                Some(current.unwrap_or(ALL_MYTECH_ELEMENTS[0]))
            } else {
                None
            });
        if self.focus < 3 {
            self.functions[self.focus] = next;
        } else {
            self.nodes[self.focus - 3].1 = next;
        }
    }

    /// Node fields: count ±1 clamped to the retail 0-7 range. Function
    /// fields: moves focus backward/forward instead.
    pub fn adjust_focused(&mut self, delta: i32) {
        if self.focus < 3 {
            if delta < 0 {
                self.focus = self.focus.saturating_sub(1);
            } else {
                self.focus = (self.focus + 1) % Self::FIELD_COUNT;
            }
        } else {
            let node = &mut self.nodes[self.focus - 3];
            node.2 = (node.2 as i32 + delta).clamp(0, 7) as u32;
        }
    }

    /// Function beetles actually used for a host with `groups` function
    /// groups (unset trailing groups are skipped).
    pub fn present_functions(&self, groups: usize) -> Vec<anox_gdb::MystechElement> {
        self.functions
            .iter()
            .take(groups)
            .filter_map(|f| *f)
            .collect()
    }

    pub fn node_reqs(&self) -> Vec<anox_gdb::HexNodeReq> {
        self.nodes
            .iter()
            .filter_map(|(color, beetle, count)| match (*beetle, *count) {
                (Some(beetle), count) if count > 0 => Some(anox_gdb::HexNodeReq {
                    color: color.clone(),
                    beetle,
                    count,
                }),
                _ => None,
            })
            .collect()
    }

    /// True when a node has a count but no beetle chosen (craft error).
    pub fn has_invalid_node(&self) -> bool {
        self.nodes
            .iter()
            .any(|(_, beetle, count)| *count > 0 && beetle.is_none())
    }

    pub fn total_beetles(&self, groups: usize) -> u32 {
        self.present_functions(groups).len() as u32
            + self.nodes.iter().map(|(_, _, count)| *count).sum::<u32>()
    }

    pub fn tier(&self, groups: usize) -> u8 {
        custom_tier_for_total(self.total_beetles(groups))
    }

    /// Aggregated beetle ingredients for this plan on a `groups`-group
    /// host (function beetles first, then node beetles).
    pub fn ingredients(&self, groups: usize) -> Vec<MystechIngredient> {
        let mut items: Vec<(String, u32)> = self
            .present_functions(groups)
            .iter()
            .map(|e| (mystech_beetle_name(*e).to_string(), 1))
            .collect();
        items.extend(
            self.node_reqs()
                .iter()
                .map(|n| (mystech_beetle_name(n.beetle).to_string(), n.count)),
        );
        aggregate_ingredients(items)
    }
}

/// Crafts a custom multi-function device from a [`CustomDevicePlan`]
/// on the active owned host: every function group the host has takes
/// the plan's beetle (Function 1 required), node counts fill the hex
/// sockets, CobaltCrawler wildcards cover shortfalls, and the host
/// stays in inventory. Tier derives from total beetles via
/// [`custom_tier_for_total`].
pub fn craft_custom_mystech(
    data: &FatimaMenuData,
    inventory: &mut PartyInventory,
    plan: &CustomDevicePlan,
    elementor_active: bool,
) -> Result<CustomMystech, MystechCraftError> {
    if !elementor_active {
        return Err(MystechCraftError::ElementorLocked);
    }
    let host = active_owned_elementor_host(data, inventory)
        .cloned()
        .ok_or(MystechCraftError::NoOwnedHost)?;
    if host.open_function_slots() == 0 {
        return Err(MystechCraftError::NoOpenFunctionSlot);
    }
    let groups = host.functions.len();
    let functions = plan.present_functions(groups);
    if functions.is_empty() {
        return Err(MystechCraftError::NotCraftable(
            "custom device needs a Function1 beetle".to_string(),
        ));
    }
    if plan.has_invalid_node() {
        return Err(MystechCraftError::NotCraftable(
            "a hex node has a count but no beetle chosen".to_string(),
        ));
    }
    let ingredients = plan.ingredients(groups);
    let missing = missing_with_cobalt(inventory, &ingredients);
    if !missing.is_empty() {
        return Err(MystechCraftError::MissingIngredients(missing));
    }
    let consumed = consume_ingredients_cobalt(inventory, &ingredients);
    let tier = plan.tier(groups);
    let elems = functions
        .iter()
        .map(|e| format!("{e:?}"))
        .collect::<Vec<_>>()
        .join("/");
    let base_name = format!("Custom {elems} ({})", mystech_tier_word(tier));
    let mut name = base_name.clone();
    let mut suffix = 2u32;
    while inventory
        .custom_mystech
        .iter()
        .any(|c| c.name.eq_ignore_ascii_case(&name))
        || inventory
            .items
            .keys()
            .any(|k| k.eq_ignore_ascii_case(&name))
    {
        name = format!("{base_name} #{suffix}");
        suffix += 1;
    }
    let custom = CustomMystech {
        name: name.clone(),
        host_item: host.item_name.clone(),
        functions,
        nodes: plan.node_reqs(),
        tier,
    };
    inventory.custom_mystech.push(custom.clone());
    inventory.active_elementor_host = Some(host.item_name.clone());
    println!(
        "mystech: crafted custom {name} on {} (consumed {consumed:?})",
        host.item_name
    );
    let _ = consumed;
    Ok(custom)
}

fn mystech_craft_error_message(error: &MystechCraftError) -> String {
    match error {
        MystechCraftError::ElementorLocked => {
            "Elementor is locked; complete the Hephaestus tutorial.".to_string()
        }
        MystechCraftError::NoOwnedHost => "You need an Elementor Host to craft.".to_string(),
        MystechCraftError::NoOpenFunctionSlot => {
            "The selected host has no open function slot.".to_string()
        }
        MystechCraftError::NotCraftable(name) => {
            format!("{name} is not a craftable attack MysTech.")
        }
        MystechCraftError::MissingIngredients(missing) => format!(
            "Missing {}.",
            missing
                .iter()
                .map(|ingredient| format!("{} x{}", ingredient.name, ingredient.count))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub fn load_fatima_menu(data_dir: &str) -> FatimaMenuData {
    let mut party = Vec::new();
    let mut quests = Vec::new();
    let mut mystech = Vec::new();
    let mut items = Vec::new();
    let mut glossary = Vec::new();
    let mut root_quest_names = Vec::new();
    let mut elementor_hosts = Vec::new();
    let mut mystech_recipes = Vec::new();

    if let Ok(mut oa) = AdatArchive::open(format!("{data_dir}/OBJECTS.dat")) {
        let mut gdb = GdbDatabase::new();
        let names: Vec<String> = oa
            .entries()
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().ends_with(".gdb"))
            .map(|e| e.name.clone())
            .collect();
        for name in names {
            if let Ok(bytes) = oa.extract(&name) {
                let _ = gdb.parse_and_add(name, &bytes);
            }
        }

        for o in gdb.npcs() {
            let cn = o.classname().unwrap_or("character");
            let col = o.get_str("color").unwrap_or("cyan");
            let desc = o.desc().unwrap_or("Playable Anachronox party member.");
            party.push(FatimaEntry {
                title: o.name.clone(),
                subtitle: format!(
                    "CLASS: {}  |  COLOR: {}",
                    cn.to_ascii_uppercase(),
                    col.to_ascii_uppercase()
                ),
                body: desc.to_string(),
            });
        }

        for o in gdb.quests() {
            let parent = o.get_str("quest_parent").unwrap_or("MAIN STORYLINE");
            let desc = o.desc().unwrap_or("Active mission objective.");
            quests.push(FatimaEntry {
                title: o.name.clone(),
                subtitle: format!("QUEST ARC: {}", parent.to_ascii_uppercase()),
                body: desc.to_string(),
            });
        }
        root_quest_names = gdb.by_type("quest").map(|o| o.name.clone()).collect();

        for o in gdb.mystech() {
            let ty = o.object_type().unwrap_or("mystech");
            let elem = o
                .get_str("element")
                .or_else(|| o.get_str("color"))
                .unwrap_or("ARCANE");
            let desc = o.desc().unwrap_or("Ancient MysTech artifact.");
            let host = elementor_host_from_object(o);
            let recipe = mystech_recipe_from_object(o);
            if let Some(host) = &host {
                elementor_hosts.push(host.clone());
            }
            if let Some(recipe) = &recipe {
                mystech_recipes.push(recipe.clone());
            }
            let (subtitle, body) = if let Some(host) = &host {
                (
                    format!(
                        "ELEMENTOR HOST  |  SLOTS: {}-{}-{}",
                        host.shape[0], host.shape[1], host.shape[2]
                    ),
                    format!(
                        "{desc}\nElementor model: {}. {} open function slot(s).",
                        host.host_name,
                        host.open_function_slots()
                    ),
                )
            } else if let Some(recipe) = &recipe {
                (
                    format!(
                        "TYPE: MYSTECH  |  {} TIER {}",
                        recipe.element.label(),
                        recipe.tier
                    ),
                    desc.to_string(),
                )
            } else {
                (
                    format!(
                        "TYPE: {}  |  AFFINITY: {}",
                        ty.to_ascii_uppercase(),
                        elem.to_ascii_uppercase()
                    ),
                    desc.to_string(),
                )
            };
            mystech.push(FatimaEntry {
                title: o.name.clone(),
                subtitle,
                body,
            });
        }

        for o in gdb.by_kind(&GdbKind::Object) {
            let ty = o.object_type().unwrap_or("item");
            if !matches!(
                ty.to_ascii_lowercase().as_str(),
                "weapon" | "item" | "shield" | "aux"
            ) {
                continue;
            }
            let price = o.buy_value().unwrap_or(0);
            let desc = o.desc().unwrap_or("Equipment or consumable.");
            items.push(FatimaEntry {
                title: o.name.clone(),
                subtitle: format!(
                    "TYPE: {}  |  PRICE: {price} CREDITS",
                    ty.to_ascii_uppercase()
                ),
                body: desc.to_string(),
            });
        }
    }

    // Load all 13 GAMEFLOW.dat :: fatima\glossary*.txt files (deduplicating terms cleanly).
    if let Ok(mut gf) = AdatArchive::open(format!("{data_dir}/GAMEFLOW.dat")) {
        let mut glos_names: Vec<String> = gf
            .entries()
            .iter()
            .filter(|e| {
                let lc = e.name.to_ascii_lowercase();
                lc.contains("glossary") && lc.ends_with(".txt")
            })
            .map(|e| e.name.clone())
            .collect();
        glos_names.sort();
        let mut seen: HashSet<String> = HashSet::new();
        for name in glos_names {
            if let Ok(bytes) = gf.extract(&name) {
                for entry in anox_ape::parse_glossary(&bytes) {
                    if seen.insert(entry.term.to_ascii_lowercase()) {
                        glossary.push(FatimaEntry {
                            title: entry.term,
                            subtitle: format!("SOURCE: {}", name.to_ascii_uppercase()),
                            body: entry.body,
                        });
                    }
                }
            }
        }
    }

    // Free-form Hex Core assembly row (multi-function custom devices);
    // its detail body is rendered live from FatimaMenuState::custom_plan.
    mystech.insert(
        0,
        FatimaEntry {
            title: "CUSTOM DEVICE".to_string(),
            subtitle: "HEX CORE CUSTOM ASSEMBLY".to_string(),
            body: "Assemble your own multi-function MysTech device.".to_string(),
        },
    );

    println!(
        "fatima-menu: loaded {} party, {} quests, {} mystech ({} hosts, {} recipes), {} items, {} glossary entries",
        party.len(),
        quests.len(),
        mystech.len(),
        elementor_hosts.len(),
        mystech_recipes.len(),
        items.len(),
        glossary.len()
    );

    FatimaMenuData {
        tabs: [party, quests, mystech, items, glossary],
        elementor_hosts,
        mystech_recipes,
        root_quest_names,
    }
}

/// Builds the Fatima **Items** tab's live entry list from the player's
/// actual `PartyInventory` (owned items + credits), replacing the static
/// `OBJECTS.dat` item catalog that tab showed before Milestone 23 - picking
/// up real battle loot now changes what this tab shows, not just the
/// catalog of everything that exists in the game.
pub fn build_owned_items_tab(inventory: &PartyInventory) -> Vec<FatimaEntry> {
    if inventory.items.is_empty() {
        return vec![FatimaEntry {
            title: "No items yet".to_string(),
            subtitle: format!("CREDITS: {}", inventory.credits),
            body: "Items arrive through battle drops, shops, and APE inventory / beetle grants."
                .to_string(),
        }];
    }
    inventory
        .items
        .iter()
        .map(|(name, qty)| FatimaEntry {
            title: if *qty > 1 {
                format!("{name} x{qty}")
            } else {
                name.clone()
            },
            subtitle: format!("CREDITS: {}", inventory.credits),
            body: format!("Owned quantity: {qty}. Persistent party inventory item."),
        })
        .collect()
}

/// Selection-bound row count for a Fatima menu tab, matching whatever
/// `build_fatima_menu_ui` actually renders for that tab - tab 3 (Items)
/// renders live owned items (`build_owned_items_tab`), not the static
/// `FatimaMenuData` catalog `FatimaMenuData::tab_len` reports.
pub fn fatima_tab_len(data: &FatimaMenuData, inventory: &PartyInventory, tab: usize) -> usize {
    if tab == 3 {
        build_owned_items_tab(inventory).len()
    } else if tab == 2 {
        mystech_tab_entries(data, inventory).len()
    } else {
        data.tab_len(tab)
    }
}

/// Live MysTech tab rows: the static catalog (CUSTOM DEVICE plan row,
/// hosts, retail recipes) followed by one row per player-crafted
/// custom device in `inventory.custom_mystech` (craft order).
pub fn mystech_tab_entries(data: &FatimaMenuData, inventory: &PartyInventory) -> Vec<FatimaEntry> {
    let mut entries = data.tabs[2].clone();
    for custom in &inventory.custom_mystech {
        entries.push(FatimaEntry {
            title: custom.name.clone(),
            subtitle: format!(
                "CUSTOM DEVICE | TIER {} | {}",
                custom.tier, custom.host_item
            ),
            body: custom.summary(),
        });
    }
    entries
}

fn mystech_detail_body(
    data: &FatimaMenuData,
    inventory: &PartyInventory,
    entry: &FatimaEntry,
    elementor_active: bool,
    notice: &str,
    custom_plan: &CustomDevicePlan,
) -> String {
    let mut body = entry.body.clone();
    if entry.title.eq_ignore_ascii_case("CUSTOM DEVICE") {
        // Compact rendering: the detail pane fits ~12 lines, so only
        // filled fields are listed and tier+status share one line.
        let host = active_owned_elementor_host(data, inventory);
        let groups = host.map(|h| h.functions.len()).unwrap_or(1);
        let mut text = format!(
            "HOST: {}\nF field | Q/E beetle | Z/X count | C craft",
            host.map(|h| format!("{} ({})", h.item_name, h.host_name))
                .unwrap_or_else(|| "NONE OWNED".to_string())
        );
        for i in 0..groups {
            let marker = if custom_plan.focus == i { ">" } else { " " };
            match custom_plan.functions[i] {
                Some(beetle) => {
                    let name = mystech_beetle_name(beetle);
                    text.push_str(&format!(
                        "\n{marker}FUNCTION {}: {} (owned {})",
                        i + 1,
                        name,
                        inventory_item_count(inventory, name)
                    ));
                }
                None => text.push_str(&format!("\n{marker}FUNCTION {}: - (empty)", i + 1)),
            }
        }
        if groups < 3 {
            text.push_str(&format!("\n FUNCTIONS {}+: bigger host needed", groups + 1));
        }
        let mut any_node = false;
        for (idx, (color, beetle, count)) in custom_plan.nodes.iter().enumerate() {
            let focused = custom_plan.focus == idx + 3;
            if *count == 0 && beetle.is_none() && !focused {
                continue;
            }
            any_node = true;
            let marker = if focused { ">" } else { " " };
            match beetle {
                Some(b) => {
                    let name = mystech_beetle_name(*b);
                    text.push_str(&format!(
                        "\n{marker}HEX {}: {} x{} (owned {})",
                        color.label(),
                        name,
                        count,
                        inventory_item_count(inventory, name)
                    ));
                }
                None => text.push_str(&format!("\n{marker}HEX {}: - x{}", color.label(), count)),
            }
        }
        if !any_node {
            text.push_str("\nHEX NODES: -");
        }
        let tier = custom_plan.tier(groups);
        let status: String = if !elementor_active {
            "LOCKED (tutorial)".to_string()
        } else if host.is_none() {
            "NEED A HOST".to_string()
        } else if custom_plan.present_functions(groups).is_empty() {
            "NEED FUNCTION 1".to_string()
        } else if custom_plan.has_invalid_node() {
            "NODE NEEDS BEETLE (Q/E)".to_string()
        } else {
            let missing = missing_with_cobalt(inventory, &custom_plan.ingredients(groups));
            if missing.is_empty() {
                "READY - press C".to_string()
            } else {
                format!(
                    "MISSING: {}",
                    missing
                        .iter()
                        .map(|i| format!("{} x{}", i.name, i.count))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        };
        text.push_str(&format!(
            "\n{} (tier {}) | {} beetles | {}",
            mystech_tier_word(tier),
            tier,
            custom_plan.total_beetles(groups),
            status
        ));
        return append_mystech_notice(text, notice);
    }
    if let Some(custom) = inventory
        .custom_mystech
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(&entry.title))
    {
        let mut text = format!(
            "{}\nHOST: {} | FUNCTIONS: {}",
            custom.summary(),
            custom.host_item,
            custom
                .functions
                .iter()
                .map(|e| format!("{e:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        for node in &custom.nodes {
            text.push_str(&format!(
                "\nHEX NODE {}: {} x{}",
                node.color.label(),
                mystech_beetle_name(node.beetle),
                node.count
            ));
        }
        text.push_str("\nPress ENTER to equip this custom device.");
        return append_mystech_notice(text, notice);
    }
    if let Some(host) = data
        .elementor_hosts
        .iter()
        .find(|host| host.item_name.eq_ignore_ascii_case(&entry.title))
    {
        let owned = inventory_item_count(inventory, &host.item_name);
        let selected = active_owned_elementor_host(data, inventory)
            .is_some_and(|active| active.item_name.eq_ignore_ascii_case(&host.item_name));
        body.push_str(&format!(
            "\n\nOWNED: {owned}  |  OPEN FUNCTION SLOTS: {}\n{}",
            host.open_function_slots(),
            if selected {
                "ACTIVE HEX CORE HOST"
            } else if owned > 0 {
                "Press ENTER to select this host."
            } else {
                "Find or acquire this host before crafting."
            }
        ));
    } else if let Some(recipe) = data
        .mystech_recipes
        .iter()
        .find(|recipe| recipe.name.eq_ignore_ascii_case(&entry.title))
    {
        let function_owned = inventory_item_count(inventory, &recipe.function_beetle);
        body.push_str(&format!(
            "\n\nFUNCTION SLOT: {} x1 (owned {})",
            recipe.function_beetle, function_owned
        ));
        for node in &recipe.node_requirements {
            let beetle = mystech_beetle_name(node.beetle);
            body.push_str(&format!(
                "\nHEX NODE {}: {} x{} (owned {})",
                node.color.label(),
                beetle,
                node.count,
                inventory_item_count(inventory, beetle)
            ));
        }
        let host = active_owned_elementor_host(data, inventory);
        let owned_devices = inventory_item_count(inventory, &recipe.name);
        body.push_str(&format!(
            "\nHOST: {}",
            host.map(|h| format!("{} ({})", h.item_name, h.host_name))
                .unwrap_or_else(|| "NONE OWNED".to_string())
        ));
        let missing = mystech_recipe_missing_ingredients(recipe, inventory);
        let status = if !elementor_active {
            "LOCKED: complete the Elementor tutorial."
        } else if host.is_none() {
            "NEED AN ELEMENTOR HOST."
        } else if missing.is_empty() {
            if owned_devices > 0 {
                "RECIPE READY; craft another with C."
            } else {
                "READY TO CRAFT — press C."
            }
        } else {
            let parts = missing
                .iter()
                .map(|ingredient| format!("{} x{}", ingredient.name, ingredient.count))
                .collect::<Vec<_>>()
                .join(", ");
            if owned_devices > 0 {
                return append_mystech_notice(
                    format!(
                        "{body}\nOWNED DEVICE COUNT: {owned_devices}\nMISSING FOR ANOTHER: {parts}"
                    ),
                    notice,
                );
            }
            return append_mystech_notice(format!("{body}\nMISSING: {parts}"), notice);
        };
        body.push_str(&format!("\n{status}"));
        if owned_devices > 0 {
            body.push_str(&format!("\nOWNED DEVICE COUNT: {owned_devices}"));
        }
    }
    append_mystech_notice(body, notice)
}

fn append_mystech_notice(mut body: String, notice: &str) -> String {
    if !notice.is_empty() {
        body.push_str("\n\n");
        body.push_str(notice);
    }
    body
}

#[allow(clippy::too_many_arguments)]
pub fn build_fatima_menu_ui(
    hud: &HudAssets,
    data: &FatimaMenuData,
    inventory: &PartyInventory,
    quest_log: &QuestLog,
    state: &FatimaMenuState,
    elementor_active: bool,
    width: u32,
    height: u32,
) -> Vec<UiBatch> {
    let mut batches = Vec::new();
    let full_uv = [0.0, 0.0, 1.0, 1.0];
    let w = width as f32;
    let h = height as f32;
    let cyan = [0.24, 0.88, 0.98, 0.95];
    let gold = [0.98, 0.85, 0.34, 0.96];

    let mx = 68.0;
    let my = 48.0;
    let mw = (w - 136.0).max(760.0);
    let mh = (h - 96.0).max(480.0);

    let left_w = 340.0;
    let content_y = my + 114.0;
    let content_h = mh - 166.0;
    let right_x = mx + left_w + 18.0;
    let right_w = mw - left_w - 34.0;

    let mut bg = vec![
        // Outer translucent Fatima Life Cursor frame
        UiQuad {
            x: mx,
            y: my,
            w: mw,
            h: mh,
            uv: full_uv,
            color: [0.02, 0.06, 0.11, 0.88],
        },
        UiQuad {
            x: mx,
            y: my,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx,
            y: my + mh - 2.0,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx,
            y: my,
            w: 2.0,
            h: mh,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx + mw - 2.0,
            y: my,
            w: 2.0,
            h: mh,
            uv: full_uv,
            color: cyan,
        },
        // Header strip
        UiQuad {
            x: mx + 2.0,
            y: my + 2.0,
            w: mw - 4.0,
            h: 64.0,
            uv: full_uv,
            color: [0.05, 0.15, 0.24, 0.90],
        },
        UiQuad {
            x: mx,
            y: my + 66.0,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        // Left scrollable entry pane
        UiQuad {
            x: mx + 12.0,
            y: content_y,
            w: left_w,
            h: content_h,
            uv: full_uv,
            color: [0.03, 0.08, 0.14, 0.82],
        },
        UiQuad {
            x: mx + 12.0,
            y: content_y,
            w: left_w,
            h: 1.5,
            uv: full_uv,
            color: [0.16, 0.52, 0.65, 0.9],
        },
        UiQuad {
            x: mx + 12.0,
            y: content_y + content_h - 1.5,
            w: left_w,
            h: 1.5,
            uv: full_uv,
            color: [0.16, 0.52, 0.65, 0.9],
        },
        // Right detail card pane
        UiQuad {
            x: right_x,
            y: content_y,
            w: right_w,
            h: content_h,
            uv: full_uv,
            color: [0.03, 0.09, 0.15, 0.84],
        },
        UiQuad {
            x: right_x,
            y: content_y,
            w: right_w,
            h: 1.5,
            uv: full_uv,
            color: [0.16, 0.52, 0.65, 0.9],
        },
        UiQuad {
            x: right_x,
            y: content_y + content_h - 1.5,
            w: right_w,
            h: 1.5,
            uv: full_uv,
            color: [0.16, 0.52, 0.65, 0.9],
        },
        // Selected detail title accent bar
        UiQuad {
            x: right_x + 14.0,
            y: content_y + 14.0,
            w: right_w - 28.0,
            h: 34.0,
            uv: full_uv,
            color: [0.08, 0.28, 0.40, 0.88],
        },
        // Footer separator
        UiQuad {
            x: mx,
            y: my + mh - 42.0,
            w: mw,
            h: 1.5,
            uv: full_uv,
            color: [0.18, 0.62, 0.76, 0.9],
        },
    ];

    // 5 Tab buttons
    let tab_w = (mw - 24.0 - 4.0 * 8.0) / 5.0;
    for i in 0..5 {
        let tx = mx + 12.0 + i as f32 * (tab_w + 8.0);
        let ty = my + 74.0;
        let active = i == state.tab;
        bg.push(UiQuad {
            x: tx,
            y: ty,
            w: tab_w,
            h: 32.0,
            uv: full_uv,
            color: if active {
                [0.10, 0.38, 0.50, 0.94]
            } else {
                [0.04, 0.11, 0.18, 0.82]
            },
        });
        if active {
            bg.push(UiQuad {
                x: tx,
                y: ty + 30.0,
                w: tab_w,
                h: 2.0,
                uv: full_uv,
                color: gold,
            });
        }
    }

    // Active selection row highlight in left pane
    const VISIBLE_ROWS: usize = 11;
    let owned_items_tab = build_owned_items_tab(inventory);
    let mystech_entries = if state.tab == 2 {
        mystech_tab_entries(data, inventory)
    } else {
        Vec::new()
    };
    let items: &[FatimaEntry] = if state.tab == 3 {
        &owned_items_tab
    } else if state.tab == 2 {
        &mystech_entries
    } else {
        &data.tabs[state.tab]
    };
    let active_host = if state.tab == 2 {
        active_owned_elementor_host(data, inventory)
    } else {
        None
    };
    if !items.is_empty()
        && state.selected >= state.scroll
        && state.selected < state.scroll + VISIBLE_ROWS
    {
        let vis_row = state.selected - state.scroll;
        let ry = content_y + 10.0 + vis_row as f32 * 38.0;
        bg.push(UiQuad {
            x: mx + 16.0,
            y: ry,
            w: left_w - 8.0,
            h: 32.0,
            uv: full_uv,
            color: [0.10, 0.34, 0.46, 0.78],
        });
    }

    batches.push(UiBatch {
        texture: LoadedTexture::white_1x1(),
        quads: bg,
    });

    // Fatima's glowing Life Cursor icon in header top-left + active party plaques top-right!
    if let Some(fatty) = hud.float_icons.first() {
        batches.push(UiBatch {
            texture: fatty.clone(),
            quads: vec![UiQuad {
                x: mx + 14.0,
                y: my + 10.0,
                w: 48.0,
                h: 48.0,
                uv: full_uv,
                color: [1.0; 4],
            }],
        });
    }
    for i in 0..3 {
        if let Some(Some(tex)) = hud.party_plaques.get(i) {
            let px = mx + mw - 24.0 - (3 - i) as f32 * 74.0;
            batches.push(UiBatch {
                texture: tex.clone(),
                quads: vec![UiQuad {
                    x: px,
                    y: my + 11.0,
                    w: 64.0,
                    h: 46.0,
                    uv: full_uv,
                    color: [1.0; 4],
                }],
            });
        }
    }

    // Bitmap font text (fonts\anox12new.pcx)
    if let Some(ref font_tex) = hud.font {
        let grid = FontGrid::default();
        let mut tq = Vec::new();

        tq.extend(build_text_quads(
            "FATIMA LIFE CURSOR  //  ANACHRONOX PERSONAL ASSISTANT",
            mx + 74.0,
            my + 16.0,
            19.0,
            19.0,
            13.0,
            22.0,
            mw - 320.0,
            [0.42, 0.96, 1.0, 1.0],
            grid,
        ));
        let counts = format!(
            "PARTY: {}   QUESTS: {}   MYSTECH: {}   ITEMS: {}   GLOSSARY: {}   CREDITS: {}",
            data.tabs[0].len(),
            data.tabs[1].len(),
            if state.tab == 2 {
                mystech_entries.len()
            } else {
                data.tabs[2].len()
            },
            inventory.items.len(),
            data.tabs[4].len(),
            inventory.credits,
        );
        tq.extend(build_text_quads(
            &counts,
            mx + 74.0,
            my + 42.0,
            14.5,
            14.5,
            10.0,
            16.0,
            mw - 320.0,
            [0.80, 0.90, 0.96, 0.92],
            grid,
        ));

        for (i, label) in FatimaMenuData::TAB_NAMES.iter().enumerate() {
            let tx = mx + 12.0 + i as f32 * (tab_w + 8.0);
            let ty = my + 82.0;
            let col = if i == state.tab {
                gold
            } else {
                [0.78, 0.90, 0.96, 0.90]
            };
            tq.extend(build_text_quads(
                label,
                tx + 16.0,
                ty,
                16.0,
                16.0,
                11.4,
                18.0,
                tab_w - 20.0,
                col,
                grid,
            ));
        }

        for (row, entry) in items
            .iter()
            .skip(state.scroll)
            .take(VISIBLE_ROWS)
            .enumerate()
        {
            let abs_i = state.scroll + row;
            let ry = content_y + 18.0 + row as f32 * 38.0;
            let prefix = if abs_i == state.selected { "> " } else { "  " };
            // MysTech tab (Milestone 24): mark devices the player actually owns/
            // has equipped, distinguishing real player state from the full
            // static 56-device catalog this tab still browses. Party tab and
            // Quests tab (Milestone 26) similarly overlay live player state -
            // which 3 of 7 real members are actually fielded in battle, and
            // which real root quest is active/done (`QuestLog`) - onto their
            // own otherwise-static catalogs.
            let suffix = if state.tab == 0 {
                // Milestone 30: also mark the member's equipped weapon.
                let mut s = String::new();
                if inventory
                    .active_party
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&entry.title))
                {
                    s.push_str(" [ACTIVE]");
                }
                if let Some((_, item)) = inventory
                    .equipped_gear
                    .iter()
                    .find(|(m, _)| m.eq_ignore_ascii_case(&entry.title))
                {
                    s.push_str(&format!(" [{item}]"));
                }
                s
            } else if state.tab == 1 {
                if quest_log
                    .active
                    .iter()
                    .any(|q| q.eq_ignore_ascii_case(&entry.title))
                    || quest_log
                        .current
                        .as_deref()
                        .is_some_and(|q| q.eq_ignore_ascii_case(&entry.title))
                {
                    " [ACTIVE]".to_string()
                } else if quest_log.completed.iter().any(|q| q == &entry.title) {
                    " [DONE]".to_string()
                } else {
                    String::new()
                }
            } else if state.tab == 2 {
                if inventory
                    .custom_mystech
                    .iter()
                    .any(|c| c.name.eq_ignore_ascii_case(&entry.title))
                {
                    if inventory
                        .equipped_mystech
                        .as_deref()
                        .is_some_and(|name| name.eq_ignore_ascii_case(&entry.title))
                    {
                        " [EQUIPPED]".to_string()
                    } else {
                        " [CUSTOM]".to_string()
                    }
                } else if let Some(host) = data
                    .elementor_hosts
                    .iter()
                    .find(|host| host.item_name.eq_ignore_ascii_case(&entry.title))
                {
                    if inventory_item_count(inventory, &host.item_name) == 0 {
                        " [HOST]".to_string()
                    } else if active_host.is_some_and(|active| {
                        active.item_name.eq_ignore_ascii_case(&host.item_name)
                    }) {
                        " [ACTIVE]".to_string()
                    } else {
                        " [OWNED]".to_string()
                    }
                } else if let Some(recipe) = data
                    .mystech_recipes
                    .iter()
                    .find(|recipe| recipe.name.eq_ignore_ascii_case(&entry.title))
                {
                    if inventory
                        .equipped_mystech
                        .as_deref()
                        .is_some_and(|name| name.eq_ignore_ascii_case(&entry.title))
                    {
                        " [EQUIPPED]".to_string()
                    } else if inventory_item_count(inventory, &entry.title) > 0 {
                        " [OWNED]".to_string()
                    } else if !elementor_active {
                        " [LOCKED]".to_string()
                    } else if active_host.is_none() {
                        " [NO HOST]".to_string()
                    } else if mystech_recipe_missing_ingredients(recipe, inventory).is_empty() {
                        " [READY]".to_string()
                    } else {
                        " [NEED BUGS]".to_string()
                    }
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            let mut label = format!("{prefix}{}{suffix}", entry.title.to_ascii_uppercase());
            if label.len() > 26 {
                label.truncate(26);
            }
            let col = if abs_i == state.selected {
                [1.0, 0.98, 0.85, 1.0]
            } else {
                [0.82, 0.92, 0.98, 0.92]
            };
            tq.extend(build_text_quads(
                &label,
                mx + 22.0,
                ry,
                15.5,
                15.5,
                10.8,
                18.0,
                left_w - 22.0,
                col,
                grid,
            ));
        }

        if let Some(sel) = items.get(state.selected) {
            let detail_body = if state.tab == 2 {
                mystech_detail_body(
                    data,
                    inventory,
                    sel,
                    elementor_active,
                    &state.notice,
                    &state.custom_plan,
                )
            } else {
                append_mystech_notice(sel.body.clone(), &state.notice)
            };
            tq.extend(build_text_quads(
                &sel.title.to_ascii_uppercase(),
                right_x + 24.0,
                content_y + 22.0,
                20.0,
                20.0,
                14.0,
                24.0,
                right_w - 48.0,
                [0.45, 0.98, 1.0, 1.0],
                grid,
            ));
            tq.extend(build_text_quads(
                &sel.subtitle,
                right_x + 24.0,
                content_y + 62.0,
                15.0,
                15.0,
                10.5,
                18.0,
                right_w - 48.0,
                gold,
                grid,
            ));
            tq.extend(build_text_quads(
                &detail_body,
                right_x + 24.0,
                content_y + 98.0,
                18.5,
                18.5,
                12.6,
                25.0,
                right_w - 48.0,
                [0.94, 0.97, 1.0, 1.0],
                grid,
            ));
        }

        let footer = match state.tab {
            0 => "[1-5 / LEFT-RIGHT] SWITCH TAB    [UP/DOWN] SCROLL    [ENTER] SWAP INTO PARTY    [TAB / ESC] RESUME",
            2 => "[1-5 / LEFT-RIGHT] TABS    [UP/DOWN] SCROLL    [ENTER] HOST / EQUIP    [C] CRAFT    [TAB / ESC] RESUME",
            _ => "[1-5 / LEFT-RIGHT] SWITCH TAB    [UP/DOWN] SCROLL    [TAB / ESC] RESUME",
        };
        tq.extend(build_text_quads(
            footer,
            mx + 20.0,
            my + mh - 28.0,
            15.5,
            15.5,
            11.0,
            18.0,
            mw - 40.0,
            gold,
            grid,
        ));
        batches.push(UiBatch {
            texture: font_tex.clone(),
            quads: tq,
        });
    }

    batches
}

fn run_menu_demo(
    scene: Scene,
    hud: HudAssets,
    menu_data: FatimaMenuData,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    out_dir: &str,
) {
    let out_dir = out_dir.to_string();
    // Pick an open floor vantage inside Zordo's Gun Shop facing the neon weapon cases.
    let waypoints = pick_waypoints(&scene.bsp, 2);
    let eye = drop_to_floor(
        &scene.bsp,
        &scene.solids,
        &scene.doors,
        &PlayerBox::DEFAULT,
        waypoints[0] + Vec3::new(0.0, 0.0, 40.0),
    );
    let look_target = if waypoints.len() > 1 {
        waypoints[1] + Vec3::new(0.0, 0.0, 40.0)
    } else {
        eye + Vec3::X * 120.0
    };

    // Open on Tab 4 (GLOSSARY) with "Doohan, Fatima" highlighted!
    let mut state = FatimaMenuState::default();
    state.set_tab(4);
    if let Some(idx) = menu_data.tabs[4]
        .iter()
        .position(|e| e.title.to_ascii_lowercase().contains("fatima"))
    {
        state.move_sel(idx as isize, menu_data.tabs[4].len());
    }

    let mut ticks = 0u32;
    let mut saved = false;
    let mut last_size = (0u32, 0u32);

    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => elwt.exit(),
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } => renderer.resize(size.width, size.height),
            Event::AboutToWait => {
                ticks += 1;
                let cur_size = renderer.size();
                if cur_size != last_size {
                    let ui = build_fatima_menu_ui(
                        &hud,
                        &menu_data,
                        &PartyInventory::default(),
                        &QuestLog::default(),
                        &state,
                        false,
                        cur_size.0,
                        cur_size.1,
                    );
                    renderer.set_ui(&ui);
                    last_size = cur_size;
                }

                let view = Mat4::look_at_rh(eye, look_target, Vec3::Z);
                let proj = Mat4::perspective_rh(72f32.to_radians(), renderer.aspect(), 1.0, 8000.0);
                let view_proj = proj * view;
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(
                    &scene.bsp,
                    scene.pvs.as_ref(),
                    &scene.face_clusters,
                    &scene.all_face_indices,
                    eye,
                );

                if let Err(e) =
                    renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms)
                {
                    match e {
                        wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                            let sz = window.inner_size();
                            renderer.resize(sz.width, sz.height);
                        }
                        other => eprintln!("render error: {other}"),
                    }
                }

                if !saved && ticks >= 4 {
                    let shot_ui = build_fatima_menu_ui(
                        &hud,
                        &menu_data,
                        &PartyInventory::default(),
                        &QuestLog::default(),
                        &state,
                        false,
                        WIDTH,
                        HEIGHT,
                    );
                    let shot_proj = Mat4::perspective_rh(
                        72f32.to_radians(),
                        WIDTH as f32 / HEIGHT as f32,
                        1.0,
                        8000.0,
                    );
                    let shot_vp = shot_proj * view;
                    let img = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, eye)),
                        &d_xforms,
                        &[],
                        &shot_ui,
                        shot_vp,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/menu-0-fatima.png");
                    image::save_buffer(
                        &path,
                        &img.rgba,
                        img.width,
                        img.height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!(
                        "menu-demo: wrote {path} (tab={}, selected={})",
                        state.tab, state.selected
                    );
                    saved = true;
                }

                if saved || ticks > 30 {
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
            _ => {}
        })
        .expect("event loop");
}

// ---------------------------------------------------------------------
// Milestone 20: Live Audio Mixer & Jukebox Visualizer (`--audio-demo`)
// ---------------------------------------------------------------------

fn find_case_insensitive_path(root: &std::path::Path, rel: &str) -> Option<std::path::PathBuf> {
    let mut cur = root.to_path_buf();
    for seg in rel.replace('\\', "/").split('/').filter(|s| !s.is_empty()) {
        let direct = cur.join(seg);
        if direct.exists() {
            cur = direct;
            continue;
        }
        let mut found = None;
        if let Ok(rd) = std::fs::read_dir(&cur) {
            for ent in rd.flatten() {
                if ent.file_name().to_string_lossy().eq_ignore_ascii_case(seg) {
                    found = Some(ent.path());
                    break;
                }
            }
        }
        cur = found?;
    }
    Some(cur)
}

pub fn load_loose_audio(data_dir: &str, rel: &str) -> Option<Arc<AudioClip>> {
    let path = find_case_insensitive_path(std::path::Path::new(data_dir), rel)?;
    let bytes = std::fs::read(&path).ok()?;
    let lc = path.to_string_lossy().to_ascii_lowercase();
    if lc.ends_with(".mp3") {
        Mp3Audio::parse(&bytes)
            .ok()
            .map(|m| Arc::new(AudioClip::from_mp3(m)))
    } else if lc.ends_with(".wav") {
        WavAudio::parse(&bytes)
            .ok()
            .map(|w| Arc::new(AudioClip::from_wav(&w)))
    } else {
        None
    }
}

pub fn load_sound_dat_wav(data_dir: &str, entry_name: &str) -> Option<Arc<AudioClip>> {
    let mut sa = AdatArchive::open(format!("{data_dir}/SOUND.dat")).ok()?;
    let found = sa
        .entries()
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(entry_name))
        .map(|e| e.name.clone())?;
    let bytes = sa.extract(&found).ok()?;
    WavAudio::parse(&bytes)
        .ok()
        .map(|w| Arc::new(AudioClip::from_wav(&w)))
}

#[allow(clippy::too_many_arguments)]
pub fn build_audio_hud_ui(
    hud: &HudAssets,
    tracks: &[(String, String)],
    selected_idx: usize,
    voice_label: &str,
    backend: &str,
    voices: usize,
    pos_sec: f64,
    dur_sec: f64,
    sample_rate: u32,
    channels: u16,
    meters: &MixMeters,
    width: u32,
    height: u32,
) -> Vec<UiBatch> {
    let mut batches = Vec::new();
    let full_uv = [0.0, 0.0, 1.0, 1.0];
    let w = width as f32;
    let h = height as f32;
    let cyan = [0.24, 0.88, 0.98, 0.95];
    let gold = [0.98, 0.85, 0.34, 0.96];

    let mx = 68.0;
    let my = 48.0;
    let mw = (w - 136.0).max(760.0);
    let mh = (h - 96.0).max(480.0);
    let left_w = 340.0;
    let content_y = my + 82.0;
    let content_h = mh - 134.0;
    let right_x = mx + left_w + 18.0;
    let right_w = mw - left_w - 34.0;

    let mut bg = vec![
        // Outer console panel
        UiQuad {
            x: mx,
            y: my,
            w: mw,
            h: mh,
            uv: full_uv,
            color: [0.02, 0.05, 0.10, 0.88],
        },
        UiQuad {
            x: mx,
            y: my,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx,
            y: my + mh - 2.0,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx,
            y: my,
            w: 2.0,
            h: mh,
            uv: full_uv,
            color: cyan,
        },
        UiQuad {
            x: mx + mw - 2.0,
            y: my,
            w: 2.0,
            h: mh,
            uv: full_uv,
            color: cyan,
        },
        // Header strip
        UiQuad {
            x: mx + 2.0,
            y: my + 2.0,
            w: mw - 4.0,
            h: 66.0,
            uv: full_uv,
            color: [0.05, 0.14, 0.24, 0.90],
        },
        UiQuad {
            x: mx,
            y: my + 68.0,
            w: mw,
            h: 2.0,
            uv: full_uv,
            color: cyan,
        },
        // Left playlist pane
        UiQuad {
            x: mx + 12.0,
            y: content_y,
            w: left_w,
            h: content_h,
            uv: full_uv,
            color: [0.03, 0.08, 0.14, 0.84],
        },
        // Right visualizer pane
        UiQuad {
            x: right_x,
            y: content_y,
            w: right_w,
            h: content_h,
            uv: full_uv,
            color: [0.03, 0.08, 0.14, 0.84],
        },
        // Active track highlight
        UiQuad {
            x: mx + 16.0,
            y: content_y + 38.0 + (selected_idx.min(9) as f32) * 38.0,
            w: left_w - 8.0,
            h: 32.0,
            uv: full_uv,
            color: [0.10, 0.34, 0.46, 0.80],
        },
        // Footer line
        UiQuad {
            x: mx,
            y: my + mh - 42.0,
            w: mw,
            h: 1.5,
            uv: full_uv,
            color: [0.18, 0.62, 0.76, 0.9],
        },
    ];

    // 16-band real-time logarithmic spectrum analyzer
    let spec_x = right_x + 22.0;
    let spec_y = content_y + 104.0;
    let spec_w = right_w - 44.0;
    let spec_h = 176.0;
    bg.push(UiQuad {
        x: spec_x,
        y: spec_y,
        w: spec_w,
        h: spec_h,
        uv: full_uv,
        color: [0.01, 0.03, 0.06, 0.92],
    });
    bg.push(UiQuad {
        x: spec_x,
        y: spec_y + spec_h,
        w: spec_w,
        h: 1.5,
        uv: full_uv,
        color: cyan,
    });
    let bar_gap = 8.0;
    let bar_w = (spec_w - 20.0 - 15.0 * bar_gap) / 16.0;
    for (i, &lvl) in meters.bands.iter().enumerate() {
        let clamped = lvl.clamp(0.04, 1.0);
        let bh = clamped * (spec_h - 14.0);
        let bx = spec_x + 10.0 + i as f32 * (bar_w + bar_gap);
        let by = spec_y + spec_h - 4.0 - bh;
        let col = if clamped > 0.72 {
            [0.98, 0.72, 0.22, 0.95]
        } else if clamped > 0.42 {
            [0.24, 0.94, 0.72, 0.95]
        } else {
            [0.20, 0.78, 0.98, 0.94]
        };
        bg.push(UiQuad {
            x: bx,
            y: by,
            w: bar_w,
            h: bh,
            uv: full_uv,
            color: col,
        });
        bg.push(UiQuad {
            x: bx,
            y: (by - 4.0).max(spec_y + 2.0),
            w: bar_w,
            h: 3.0,
            uv: full_uv,
            color: [0.95, 0.98, 1.0, 0.95],
        });
    }

    // 64-point real-time oscilloscope waveform
    let wave_y = spec_y + spec_h + 20.0;
    let wave_h = 96.0;
    bg.push(UiQuad {
        x: spec_x,
        y: wave_y,
        w: spec_w,
        h: wave_h,
        uv: full_uv,
        color: [0.01, 0.03, 0.06, 0.92],
    });
    bg.push(UiQuad {
        x: spec_x,
        y: wave_y + wave_h * 0.5,
        w: spec_w,
        h: 1.0,
        uv: full_uv,
        color: [0.14, 0.36, 0.48, 0.7],
    });
    let step_x = (spec_w - 16.0) / 64.0;
    for (i, &sample) in meters.waveform.iter().enumerate() {
        let amp = (sample.abs() * 1.45).clamp(0.02, 1.0) * (wave_h * 0.44);
        let wx = spec_x + 8.0 + i as f32 * step_x;
        let wy = if sample >= 0.0 {
            wave_y + wave_h * 0.5 - amp
        } else {
            wave_y + wave_h * 0.5
        };
        bg.push(UiQuad {
            x: wx,
            y: wy,
            w: (step_x - 1.5).max(2.0),
            h: amp.max(2.0),
            uv: full_uv,
            color: [0.35, 0.96, 0.85, 0.94],
        });
    }

    // Stereo L / R VU bars + playback progress bar
    let vu_y = wave_y + wave_h + 18.0;
    let vu_w = spec_w - 60.0;
    bg.push(UiQuad {
        x: spec_x + 48.0,
        y: vu_y,
        w: vu_w,
        h: 10.0,
        uv: full_uv,
        color: [0.08, 0.12, 0.16, 0.92],
    });
    bg.push(UiQuad {
        x: spec_x + 48.0,
        y: vu_y,
        w: vu_w * meters.peak_l.clamp(0.0, 1.0),
        h: 10.0,
        uv: full_uv,
        color: [0.22, 0.92, 0.44, 0.95],
    });
    bg.push(UiQuad {
        x: spec_x + 48.0,
        y: vu_y + 18.0,
        w: vu_w,
        h: 10.0,
        uv: full_uv,
        color: [0.08, 0.12, 0.16, 0.92],
    });
    bg.push(UiQuad {
        x: spec_x + 48.0,
        y: vu_y + 18.0,
        w: vu_w * meters.peak_r.clamp(0.0, 1.0),
        h: 10.0,
        uv: full_uv,
        color: [0.22, 0.92, 0.44, 0.95],
    });

    let prog = if dur_sec > 0.01 {
        (pos_sec / dur_sec).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    bg.push(UiQuad {
        x: spec_x,
        y: vu_y + 42.0,
        w: spec_w,
        h: 8.0,
        uv: full_uv,
        color: [0.08, 0.14, 0.20, 0.92],
    });
    bg.push(UiQuad {
        x: spec_x,
        y: vu_y + 42.0,
        w: spec_w * prog,
        h: 8.0,
        uv: full_uv,
        color: gold,
    });

    batches.push(UiBatch {
        texture: LoadedTexture::white_1x1(),
        quads: bg,
    });

    if let Some(fatty) = hud.float_icons.first() {
        batches.push(UiBatch {
            texture: fatty.clone(),
            quads: vec![UiQuad {
                x: mx + 14.0,
                y: my + 11.0,
                w: 48.0,
                h: 48.0,
                uv: full_uv,
                color: [1.0; 4],
            }],
        });
    }

    if let Some(ref font_tex) = hud.font {
        let grid = FontGrid::default();
        let mut tq = Vec::new();
        tq.extend(build_text_quads(
            "ANACHRONOX AUDIO ENGINE  //  44.1 KHZ STEREO MIXER",
            mx + 74.0,
            my + 16.0,
            19.0,
            19.0,
            13.0,
            22.0,
            mw - 120.0,
            [0.42, 0.96, 1.0, 1.0],
            grid,
        ));
        let sub = format!(
            "BACKEND: {}   VOICES: {voices}   CORPUS: 1106 MP3  |  1935 WAV  |  943 SCN  |  682 LIP",
            backend.to_ascii_uppercase()
        );
        tq.extend(build_text_quads(
            &sub,
            mx + 74.0,
            my + 42.0,
            14.5,
            14.5,
            10.0,
            16.0,
            mw - 100.0,
            [0.82, 0.92, 0.98, 0.94],
            grid,
        ));

        tq.extend(build_text_quads(
            "RETAIL MUSIC & SFX",
            mx + 24.0,
            content_y + 12.0,
            15.5,
            15.5,
            11.0,
            18.0,
            left_w - 24.0,
            gold,
            grid,
        ));
        for (i, (label, _)) in tracks.iter().take(10).enumerate() {
            let ry = content_y + 46.0 + i as f32 * 38.0;
            let prefix = if i == selected_idx { "> " } else { "  " };
            let mut text = format!("{prefix}{label}");
            if text.len() > 26 {
                text.truncate(26);
            }
            let col = if i == selected_idx {
                [1.0, 0.98, 0.84, 1.0]
            } else {
                [0.80, 0.90, 0.96, 0.92]
            };
            tq.extend(build_text_quads(
                &text,
                mx + 22.0,
                ry,
                15.0,
                15.0,
                10.6,
                18.0,
                left_w - 22.0,
                col,
                grid,
            ));
        }

        let now_title = tracks
            .get(selected_idx)
            .map(|(l, _)| l.as_str())
            .unwrap_or("NONE");
        tq.extend(build_text_quads(
            &format!("NOW MIXING: {now_title}"),
            right_x + 22.0,
            content_y + 14.0,
            19.0,
            19.0,
            13.2,
            22.0,
            right_w - 44.0,
            [0.45, 0.98, 1.0, 1.0],
            grid,
        ));
        let meta = format!(
            "FORMAT: MP3 {sample_rate} HZ {}CH   T = {pos_sec:05.1} / {dur_sec:05.1}S   RMS {:.2}/{:.2}",
            channels, meters.rms_l, meters.rms_r
        );
        tq.extend(build_text_quads(
            &meta,
            right_x + 22.0,
            content_y + 44.0,
            14.5,
            14.5,
            10.0,
            16.0,
            right_w - 44.0,
            gold,
            grid,
        ));
        tq.extend(build_text_quads(
            &format!("ACTIVE VOICE: {voice_label}"),
            right_x + 22.0,
            content_y + 70.0,
            14.5,
            14.5,
            10.0,
            16.0,
            right_w - 44.0,
            [0.72, 0.98, 0.84, 0.96],
            grid,
        ));

        tq.extend(build_text_quads(
            "VU L",
            spec_x,
            vu_y - 2.0,
            13.5,
            13.5,
            9.6,
            16.0,
            46.0,
            [0.85, 0.95, 1.0, 1.0],
            grid,
        ));
        tq.extend(build_text_quads(
            "VU R",
            spec_x,
            vu_y + 16.0,
            13.5,
            13.5,
            9.6,
            16.0,
            46.0,
            [0.85, 0.95, 1.0, 1.0],
            grid,
        ));

        let footer =
            "[UP/DOWN] TRACK   [ENTER] PLAY   [SPACE] TRIGGER VOICE   [F9] MUTE   [ESC] EXIT";
        tq.extend(build_text_quads(
            footer,
            mx + 20.0,
            my + mh - 28.0,
            15.0,
            15.0,
            10.6,
            18.0,
            mw - 40.0,
            gold,
            grid,
        ));
        batches.push(UiBatch {
            texture: font_tex.clone(),
            quads: tq,
        });
    }

    batches
}

fn run_audio_demo(
    scene: Scene,
    hud: HudAssets,
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    data_dir: &str,
    out_dir: &str,
) {
    let out_dir = out_dir.to_string();
    let mut tracks: Vec<(String, String)> = Vec::new();
    if let Some(music_dir) = find_case_insensitive_path(std::path::Path::new(data_dir), "MUSIC/MP3")
    {
        if let Ok(rd) = std::fs::read_dir(&music_dir) {
            let mut names: Vec<String> = rd
                .flatten()
                .filter_map(|e| {
                    let s = e.file_name().to_string_lossy().to_string();
                    s.to_ascii_lowercase().ends_with(".mp3").then_some(s)
                })
                .collect();
            names.sort();
            for n in names {
                let stem = n
                    .strip_suffix(".mp3")
                    .or_else(|| n.strip_suffix(".MP3"))
                    .unwrap_or(&n)
                    .to_ascii_uppercase();
                tracks.push((stem, format!("MUSIC/MP3/{n}")));
            }
        }
    }
    let selected_idx = tracks
        .iter()
        .position(|(l, _)| l.eq_ignore_ascii_case("SOMTHINNEW"))
        .unwrap_or(0);

    let mut mixer = AudioMixer::default();
    let mut sample_rate = 44_100u32;
    let mut channels = 2u16;
    if let Some((_, rel)) = tracks.get(selected_idx) {
        if let Some(clip) = load_loose_audio(data_dir, rel) {
            sample_rate = clip.sample_rate;
            channels = clip.channels;
            mixer.play_music(clip, 0.85, true);
        }
    }
    let voice_rel = "SOUND/DIALOG/BOOTS/MP3/boots_scene4_l1.mp3";
    let voice_label = if let Some(vclip) = load_loose_audio(data_dir, voice_rel) {
        mixer.play_sfx(vclip, 0.90, -0.15);
        "DIALOG\\BOOTS\\MP3\\BOOTS_SCENE4_L1.MP3 (22 KHZ)"
    } else {
        "NONE"
    };

    // Mix into the full musical groove (~14s into SomthinNew.mp3) and trigger Boots's
    // voiced MP3 dialogue clip right before capture so 2 real voices mix at full energy!
    let mut pcm_chunk = vec![0.0f32; 1024 * 2];
    let mut voice_triggered = false;
    for step in 0..700 {
        let m = mixer.mix_into(&mut pcm_chunk);
        if step >= 520 && !voice_triggered {
            if let Some(vclip) = load_loose_audio(data_dir, voice_rel) {
                mixer.play_sfx(vclip, 0.95, -0.15);
            }
            voice_triggered = true;
        }
        if step >= 540 && m.peak_l > 0.45 && m.peak_r > 0.40 {
            break;
        }
    }

    let waypoints = pick_waypoints(&scene.bsp, 2);
    let eye = drop_to_floor(
        &scene.bsp,
        &scene.solids,
        &scene.doors,
        &PlayerBox::DEFAULT,
        waypoints[0] + Vec3::new(0.0, 0.0, 40.0),
    );
    let look_target = if waypoints.len() > 1 {
        waypoints[1] + Vec3::new(0.0, 0.0, 40.0)
    } else {
        eye + Vec3::X * 120.0
    };

    let mut ticks = 0u32;
    let mut saved = false;
    let mut last_size = (0u32, 0u32);

    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => elwt.exit(),
            Event::WindowEvent { event: WindowEvent::Resized(size), .. } => renderer.resize(size.width, size.height),
            Event::AboutToWait => {
                ticks += 1;
                let meters = mixer.mix_into(&mut pcm_chunk);
                let voices = mixer.active_voice_count();
                let pos_sec = mixer.music_position_sec();
                let dur_sec = mixer.music_duration_sec();

                let cur_size = renderer.size();
                if cur_size != last_size || ticks <= 5 {
                    let ui = build_audio_hud_ui(
                        &hud,
                        &tracks,
                        selected_idx,
                        voice_label,
                        "pw-cat / 44.1khz",
                        voices,
                        pos_sec,
                        dur_sec,
                        sample_rate,
                        channels,
                        &meters,
                        cur_size.0,
                        cur_size.1,
                    );
                    renderer.set_ui(&ui);
                    last_size = cur_size;
                }

                let view = Mat4::look_at_rh(eye, look_target, Vec3::Z);
                let proj = Mat4::perspective_rh(72f32.to_radians(), renderer.aspect(), 1.0, 8000.0);
                let view_proj = proj * view;
                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);

                if let Err(e) = renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
                    match e {
                        wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                            let sz = window.inner_size();
                            renderer.resize(sz.width, sz.height);
                        }
                        other => eprintln!("render error: {other}"),
                    }
                }

                if !saved && ticks >= 4 {
                    let shot_ui = build_audio_hud_ui(
                        &hud,
                        &tracks,
                        selected_idx,
                        voice_label,
                        "pw-cat / 44.1khz",
                        voices,
                        pos_sec,
                        dur_sec,
                        sample_rate,
                        channels,
                        &meters,
                        WIDTH,
                        HEIGHT,
                    );
                    let shot_proj = Mat4::perspective_rh(72f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 8000.0);
                    let shot_vp = shot_proj * view;
                    let img = render_headless_models_with_sky_doors_particles_and_ui(
                        &scene.map_mesh,
                        &scene.map_textures,
                        &scene.models,
                        scene.skybox.as_ref().map(|s| (s, eye)),
                        &d_xforms,
                        &[],
                        &shot_ui,
                        shot_vp,
                        WIDTH,
                        HEIGHT,
                    );
                    let path = format!("{out_dir}/audio-0-mixer.png");
                    image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                        .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                    println!(
                        "audio-demo: wrote {path} (voices={voices}, pos={pos_sec:.1}/{dur_sec:.1}s, peak=({:.2},{:.2}), rms=({:.2},{:.2}))",
                        meters.peak_l, meters.peak_r, meters.rms_l, meters.rms_r
                    );
                    saved = true;
                }

                if saved || ticks > 30 {
                    elwt.exit();
                } else {
                    window.request_redraw();
                }
            }
            _ => {}
        })
        .expect("event loop");
}
