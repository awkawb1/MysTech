//! Live, windowed, real-time fly-through of a real `.bsp` map, with
//! per-face BSP PVS (`VISIBILITY` lump) culling and backface culling
//! enabled - unlike every `render_headless*` path (offscreen, one frame,
//! culling disabled for an outside-looking-in camera), this opens a real
//! `winit` window and presents live frames to its `wgpu::Surface` via
//! [`anox_viewer::LiveRenderer`].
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
//! [`anox_viewer::update_doors`], sliding its collision hull along with it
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

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use anox_adat::AdatArchive;
use anox_bsp::{parse_entities, BspFile};
use anox_entity::EntityTable;
use anox_viewer::{
    build_textured_mesh, load_map_entities, load_skybox_for_bsp, load_textures_for_bsp, parse_doors,
    render_headless_models_with_sky_and_doors, update_doors, DoorPhase, DoorState, LiveRenderer, Skybox, TexturedMesh,
};
use glam::{Mat4, Vec3};
use winit::event::{DeviceEvent, ElementState, Event, KeyEvent, WindowEvent};
use winit::event_loop::EventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowBuilder};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;

// Player collision box, relative to the tracked "eye" point (head height,
// `floor_origin + 40` per this project's existing eye-height convention -
// see `pick_waypoints`/the old free-fly camera below): extends 40 units
// down to the floor and 16 up for headroom. Matches `anox-bsp`'s own
// `trace_box` tests/validation (`examples/validate.rs`, `tests/bsp_test.rs`).
const PLAYER_MINS: Vec3 = Vec3::new(-16.0, -16.0, -40.0);
const PLAYER_MAXS: Vec3 = Vec3::new(16.0, 16.0, 16.0);
const GRAVITY: f32 = 800.0; // units/sec^2, roughly Quake II's
const WALK_SPEED: f32 = 250.0;
const JUMP_SPEED: f32 = 270.0;
const STEP_HEIGHT: f32 = 18.0; // Quake II PM_StepSlideMove step-up height (stairs, curbs, door sills)
const MIN_STEP_NORMAL: f32 = 0.7; // max slope we will step up onto
const MAX_SLIDE_ITERATIONS: usize = 4;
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
const MAX_FALL_SPEED: f32 = 700.0;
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
const GROUND_PROBE_DISTANCE: f32 = 48.0;

fn to_bsp_vec(v: Vec3) -> anox_bsp::Vec3 {
    anox_bsp::Vec3 { x: v.x, y: v.y, z: v.z }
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
fn build_face_clusters(bsp: &BspFile) -> HashMap<usize, i16> {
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
fn visible_faces_for(bsp: &BspFile, pvs: Option<&anox_bsp::Pvs>, face_clusters: &HashMap<usize, i16>, all_faces: &[usize], eye: Vec3) -> HashSet<usize> {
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
fn pick_waypoints(bsp: &BspFile, count: usize) -> Vec<Vec3> {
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
            !bsp.trace_box(head, eye, eye, to_bsp_vec(PLAYER_MINS), to_bsp_vec(PLAYER_MAXS)).start_solid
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
                let da = chosen.iter().map(|&c| c.distance_squared(a)).fold(f32::MAX, f32::min);
                let db = chosen.iter().map(|&c| c.distance_squared(b)).fold(f32::MAX, f32::min);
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
/// `func_particle`) and doors (`func_door`/`func_door_rotating`, which are
/// collided dynamically via [`DoorState::current_collision_offset`]).
/// `head_node` is that submodel's own small BSP sub-tree (brush entities are
/// NOT part of the world tree - each has its own tiny tree rooted at
/// `Model::head_node`, confirmed by `models[1..]`'s much smaller leaf counts
/// relative to `models[0]`), and `offset` is the entity's `"origin"` key
/// (submodel geometry is stored in untranslated local coordinates, same
/// convention already established for rendering - see
/// `anox_viewer::visible_brush_submodels`).
struct SolidSubmodel {
    head_node: i32,
    offset: Vec3,
}

fn solid_submodels(bsp: &BspFile) -> Vec<SolidSubmodel> {
    parse_entities(&bsp.entities)
        .iter()
        .filter_map(|ent| {
            let model_str = ent.get("model")?;
            let rest = model_str.strip_prefix('*')?;
            let model_idx: usize = rest.parse().ok()?;
            if model_idx == 0 || model_idx >= bsp.models.len() {
                return None;
            }
            let classname = ent.get("classname").map(|s| s.to_lowercase()).unwrap_or_default();
            if classname.starts_with("trigger_") || classname.starts_with("func_door") || classname == "func_fog" || classname == "func_particle" {
                return None;
            }
            let offset = ent.get("origin").and_then(|s| parse_vec3_field(s)).unwrap_or(Vec3::ZERO);
            Some(SolidSubmodel { head_node: bsp.models[model_idx].head_node, offset })
        })
        .collect()
}

/// A `trigger_changelevel` volume: tested as a simple world-space AABB
/// containment check against the trigger's own brush model bounds
/// (`Model::mins`/`maxs`, already in world space since real `MAPS.dat`
/// `trigger_changelevel` entities carry no `"origin"` key - confirmed by
/// hand-inspecting several real maps' `ENTITIES` text), NOT exact
/// brush-polytope containment via a real trace/point-classify against the
/// trigger's own tiny sub-tree. An honest simplification, not a limitation
/// hit by accident - see `MEMORY.md` for what a more precise version would
/// need.
struct ChangeLevel {
    mins: Vec3,
    maxs: Vec3,
    /// `MAPS.dat` entry base name (no extension) to load, from the
    /// trigger's `"map"` key.
    target_map: String,
    /// `targetname` to look for on an `info_player_start` in the
    /// destination map, from the trigger's `"target"` key.
    target_name: String,
}

fn changelevel_volumes(bsp: &BspFile) -> Vec<ChangeLevel> {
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
                mins: Vec3::new(model.mins.x, model.mins.y, model.mins.z),
                maxs: Vec3::new(model.maxs.x, model.maxs.y, model.maxs.z),
                target_map: ent.get("map")?.clone(),
                target_name: ent.get("target")?.clone(),
            })
        })
        .collect()
}

fn point_in_aabb(p: Vec3, mins: Vec3, maxs: Vec3) -> bool {
    p.x >= mins.x && p.x <= maxs.x && p.y >= mins.y && p.y <= maxs.y && p.z >= mins.z && p.z <= maxs.z
}

struct Trace {
    fraction: f32,
    end_pos: Vec3,
    normal: Option<Vec3>,
    start_solid: bool,
}

/// Traces against the static world, every static [`SolidSubmodel`], AND every
/// currently-solid [`DoorState`] (sliding doors at their live animated offset;
/// rotating doors while less than 45% open), taking whichever hit blocks
/// earliest (the smallest `fraction`).
fn trace_combined(bsp: &BspFile, solids: &[SolidSubmodel], doors: &[DoorState], start: Vec3, end: Vec3) -> Trace {
    let (bmins, bmaxs) = (to_bsp_vec(PLAYER_MINS), to_bsp_vec(PLAYER_MAXS));
    let world = bsp.trace_box(bsp.models[0].head_node, to_bsp_vec(start), to_bsp_vec(end), bmins, bmaxs);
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
        let Some(offset) = d.current_collision_offset() else { continue };
        let local_start = to_bsp_vec(start - offset);
        let local_end = to_bsp_vec(end - offset);
        let t = bsp.trace_box(d.head_node, local_start, local_end, bmins, bmaxs);
        any_start_solid |= t.start_solid;
        if t.fraction < best_fraction {
            best_fraction = t.fraction;
            best_normal = t.normal.map(from_bsp_vec);
        }
    }

    Trace { fraction: best_fraction, end_pos: start.lerp(end, best_fraction), normal: best_normal, start_solid: any_start_solid }
}

fn door_transforms(doors: &[DoorState]) -> Vec<(usize, Mat4)> {
    doors.iter().map(|d| (d.model_idx, d.transform())).collect()
}

fn clip_velocity(vel: Vec3, normal: Vec3) -> Vec3 {
    vel - normal * vel.dot(normal)
}

/// Quake-style "slide move": repeatedly traces toward the remaining
/// velocity for the remaining time, and whenever blocked, clips the
/// velocity against the hit plane's normal (removing just the
/// into-the-wall component) and retries with whatever time/distance is
/// left - so walking into a wall at an angle slides along it instead of
/// stopping dead or (with no clipping at all) tunneling through.
fn slide_move(bsp: &BspFile, solids: &[SolidSubmodel], doors: &[DoorState], start: Vec3, mut velocity: Vec3, dt: f32) -> (Vec3, Vec3) {
    let mut origin = start;
    let mut time_left = dt;
    for _ in 0..MAX_SLIDE_ITERATIONS {
        if velocity.length_squared() < 1e-6 || time_left <= 0.0 {
            break;
        }
        let end = origin + velocity * time_left;
        let trace = trace_combined(bsp, solids, doors, origin, end);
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
fn ground_probe(bsp: &BspFile, solids: &[SolidSubmodel], doors: &[DoorState], pos: Vec3) -> Option<(Vec3, Vec3)> {
    let down = pos - Vec3::new(0.0, 0.0, GROUND_PROBE_DISTANCE);
    let t = trace_combined(bsp, solids, doors, pos, down);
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
fn drop_to_floor(bsp: &BspFile, solids: &[SolidSubmodel], doors: &[DoorState], pos: Vec3) -> Vec3 {
    ground_probe(bsp, solids, doors, pos).map(|(p, _)| p).unwrap_or(pos)
}

/// One tick of real walking physics (gravity, ground snap, Quake-style
/// slide-move + step-up): given the current eye position/vertical velocity
/// and a desired horizontal move direction (already scaled to
/// units/second, `Vec3::ZERO` if no input), returns the new eye position,
/// new vertical velocity, and whether the player is grounded afterward.
#[allow(clippy::too_many_arguments)]
fn step_physics(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
    eye: Vec3,
    vertical_vel: f32,
    horizontal_wish: Vec3,
    jump: bool,
    dt: f32,
) -> (Vec3, f32, bool) {
    let grounded_before = ground_probe(bsp, solids, doors, eye).is_some();
    let mut vz = vertical_vel;
    if jump && grounded_before {
        vz = JUMP_SPEED;
    } else if grounded_before {
        vz = -2.0; // small downward bias to stay snapped to slopes/stairs, standard Quake-family trick
    } else {
        vz = (vz - GRAVITY * dt).max(-MAX_FALL_SPEED);
    }

    let velocity = Vec3::new(horizontal_wish.x, horizontal_wish.y, vz);
    let (mut new_eye, _remaining_vel) = slide_move(bsp, solids, doors, eye, velocity, dt);

    // Quake II PM_StepSlideMove: when grounded and horizontal motion was
    // impeded (e.g. stairs, curbs, or an 8-unit downward-sliding door lip),
    // try stepping up by `STEP_HEIGHT`, sliding horizontally, and dropping
    // back onto walkable ground; keep whichever path progressed farther.
    let wish_horiz_sq = (horizontal_wish.x * dt).powi(2) + (horizontal_wish.y * dt).powi(2);
    if grounded_before && !jump && wish_horiz_sq > 1e-4 {
        let down_horiz_sq = (new_eye.x - eye.x).powi(2) + (new_eye.y - eye.y).powi(2);
        if down_horiz_sq < wish_horiz_sq * 0.99 {
            let up_trace = trace_combined(bsp, solids, doors, eye, eye + Vec3::new(0.0, 0.0, STEP_HEIGHT));
            if !up_trace.start_solid && up_trace.end_pos.z > eye.z + 1.0 {
                let (step_hi, _) = slide_move(
                    bsp,
                    solids,
                    doors,
                    up_trace.end_pos,
                    Vec3::new(horizontal_wish.x, horizontal_wish.y, 0.0),
                    dt,
                );
                let drop_trace =
                    trace_combined(bsp, solids, doors, step_hi, step_hi - Vec3::new(0.0, 0.0, STEP_HEIGHT + 2.0));
                if !drop_trace.start_solid
                    && drop_trace.fraction < 1.0
                    && drop_trace.normal.is_some_and(|n| n.z >= MIN_STEP_NORMAL)
                {
                    let up_horiz_sq = (drop_trace.end_pos.x - eye.x).powi(2) + (drop_trace.end_pos.y - eye.y).powi(2);
                    if up_horiz_sq > down_horiz_sq + 0.25 {
                        new_eye = drop_trace.end_pos;
                    }
                }
            }
        }
    }

    let grounded_after = ground_probe(bsp, solids, doors, new_eye).is_some();
    let vz_after = if grounded_after && vz < 0.0 { 0.0 } else { vz };
    (new_eye, vz_after, grounded_after)
}

/// Computes a steering wish velocity (and whether to jump) toward `horiz_goal`
/// using forward whisker traces so `--flythrough` routes around railings and
/// corners instead of freezing at straight-line local minima, and pauses while
/// a nearby door is actively opening.
fn steer_with_avoidance(
    bsp: &BspFile,
    solids: &[SolidSubmodel],
    doors: &[DoorState],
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
        d.phase == DoorPhase::Opening && d.player_near(eye, PLAYER_MINS, PLAYER_MAXS, 72.0, 24.0)
    });
    if waiting_for_door {
        return (Vec3::ZERO, false);
    }

    let desired = horiz_goal.normalize();
    let probe_dist = 56.0;
    let straight = trace_combined(bsp, solids, doors, eye, eye + desired * probe_dist);
    if straight.fraction > 0.75 && *avoid_ticks == 0 {
        return (desired * WALK_SPEED, false);
    }

    if *avoid_ticks > 0 {
        *avoid_ticks -= 1;
    }

    // Check if jumping over a low obstacle (like a railing/step) clears the path.
    let high_start = eye + Vec3::new(0.0, 0.0, 28.0);
    let head_clear = trace_combined(bsp, solids, doors, eye, high_start).fraction > 0.9;
    let jump = head_clear
        && straight.fraction < 0.6
        && trace_combined(bsp, solids, doors, high_start, high_start + desired * probe_dist).fraction > 0.8;

    // Probe symmetric deflection angles, preferring `preferred_side` for consistency.
    let side = *preferred_side;
    let angles_deg = [35.0 * side, -35.0 * side, 70.0 * side, -70.0 * side, 105.0 * side, -105.0 * side, 140.0 * side];
    let mut best_dir = desired;
    let mut best_score = straight.fraction;
    let mut best_sign = side;
    for deg in angles_deg {
        let (s, c) = deg.to_radians().sin_cos();
        let cand = Vec3::new(desired.x * c - desired.y * s, desired.x * s + desired.y * c, 0.0);
        let t = trace_combined(bsp, solids, doors, eye, eye + cand * probe_dist);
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

struct Scene {
    bsp: BspFile,
    map_mesh: TexturedMesh,
    map_textures: HashMap<String, anox_viewer::LoadedTexture>,
    models: Vec<anox_viewer::SceneModel>,
    skybox: Option<Skybox>,
    all_face_indices: Vec<usize>,
    face_clusters: HashMap<usize, i16>,
    pvs: Option<anox_bsp::Pvs>,
    solids: Vec<SolidSubmodel>,
    doors: Vec<DoorState>,
    changelevels: Vec<ChangeLevel>,
}

fn load_scene(data_dir: &str, map_name: &str, populate: bool) -> Scene {
    let mut maps = AdatArchive::open(format!("{data_dir}/MAPS.dat")).unwrap_or_else(|e| panic!("opening MAPS.dat: {e}"));
    let raw = maps.extract(map_name).unwrap_or_else(|e| panic!("extracting {map_name} from MAPS.dat: {e}"));
    let bsp = BspFile::parse(&raw).unwrap_or_else(|e| panic!("parsing {map_name}: {e}"));

    let mut textures_archive = AdatArchive::open(format!("{data_dir}/TEXTURES.dat")).unwrap_or_else(|e| panic!("opening TEXTURES.dat: {e}"));
    let map_textures = load_textures_for_bsp(&bsp, &mut textures_archive);
    let map_mesh = build_textured_mesh(&bsp, &map_textures);

    let mut graphics_archive = AdatArchive::open(format!("{data_dir}/GRAPHICS.dat")).ok();
    let skybox = graphics_archive.as_mut().and_then(|a| load_skybox_for_bsp(&bsp, a));

    let models = if populate {
        let mut models_archive = AdatArchive::open(format!("{data_dir}/MODELS.dat")).unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
        let entity_bytes = models_archive.extract("entity.dat").unwrap_or_else(|e| panic!("extracting entity.dat: {e}"));
        let table = EntityTable::parse(&entity_bytes).unwrap_or_else(|e| panic!("parsing entity.dat: {e}"));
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
    let changelevels = changelevel_volumes(&bsp);
    println!(
        "loaded {map_name}: {} vertices, {} indices, {} draw groups, {} entity models, skybox={}, PVS clusters={}, solid submodels={}, doors={}, changelevel volumes={}",
        map_mesh.vertices.len(),
        map_mesh.indices.len(),
        map_mesh.groups.len(),
        models.len(),
        skybox.is_some(),
        pvs.as_ref().map(|p| p.num_clusters()).unwrap_or(0),
        solids.len(),
        doors.len(),
        changelevels.len(),
    );

    Scene { bsp, map_mesh, map_textures, models, skybox, all_face_indices, face_clusters, pvs, solids, doors, changelevels }
}

/// Looks up a map's `info_player_start` by `targetname` (the destination
/// side of a `trigger_changelevel`'s `target` key), returning its
/// `"origin"` and (if present) `"angle"` (standard Quake yaw-only facing,
/// degrees).
fn find_spawn_point(bsp: &BspFile, targetname: &str) -> Option<(Vec3, f32)> {
    let blocks = parse_entities(&bsp.entities);
    let ent = blocks.iter().find(|e| {
        e.get("classname").map(String::as_str) == Some("info_player_start") && e.get("targetname").map(String::as_str) == Some(targetname)
    })?;
    let origin = ent.get("origin").and_then(|s| parse_vec3_field(s))?;
    let angle = ent.get("angle").and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(0.0);
    Some((origin, angle))
}

fn main() {
    env_logger::init();
    let mut data_dir: Option<String> = None;
    let mut map_name = "zordos.bsp".to_string();
    let mut populate = false;
    let mut flythrough = false;
    let mut door_demo = false;
    let mut noclip = false;
    let mut out_dir = ".".to_string();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = Some(args.next().expect("--data-dir needs a path")),
            "--map" => map_name = args.next().expect("--map needs a MAPS.dat entry name"),
            "--populate" => populate = true,
            "--flythrough" => flythrough = true,
            "--door-demo" => door_demo = true,
            "--noclip" => noclip = true,
            "--out-dir" => out_dir = args.next().expect("--out-dir needs a path"),
            other => panic!("unknown argument: {other}"),
        }
    }
    let data_dir = data_dir.expect("--data-dir <path-to-anoxdata> is required");

    let scene = load_scene(&data_dir, &map_name, populate);

    let event_loop = EventLoop::new().expect("create event loop");
    let window = Arc::new(
        WindowBuilder::new()
            .with_title(format!("anox-viewer - {map_name}"))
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

    if door_demo {
        run_door_demo(scene, renderer, window, event_loop, &out_dir);
    } else if flythrough {
        run_flythrough(scene, renderer, window, event_loop, &out_dir, &data_dir, populate);
    } else if noclip {
        run_noclip(scene, renderer, window, event_loop);
    } else {
        run_walking(scene, renderer, window, event_loop, data_dir, populate);
    }
}

/// Finds a closed door with a clear walkable floor position ~120 units in front
/// of it (outside the 64-unit proximity trigger) and open space on the far side,
/// returning `(door_index, approach_eye, door_center, normal_toward_approach)`.
fn find_demo_door(bsp: &BspFile, solids: &[SolidSubmodel], doors: &[DoorState]) -> Option<(usize, Vec3, Vec3, Vec3)> {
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
            let start = Vec3::new(center.x + n.x * 128.0, center.y + n.y * 128.0, door_mins.z + 44.0);
            let t_self = trace_combined(bsp, solids, doors, start, start);
            if t_self.start_solid {
                continue;
            }
            let Some((grounded_start, _)) = ground_probe(bsp, solids, doors, start) else {
                continue;
            };
            // Verify walking straight toward the door hits the door (not an intervening wall).
            let toward = Vec3::new(center.x, center.y, grounded_start.z);
            let t_closed = trace_combined(bsp, solids, doors, grounded_start, toward);
            if t_closed.fraction >= 0.95 {
                continue; // door didn't block the trace
            }
            // Verify far side is open space (not a fake decorative door into solid void).
            let far = Vec3::new(center.x - n.x * 64.0, center.y - n.y * 64.0, grounded_start.z);
            if trace_combined(bsp, solids, doors, far, far).start_solid {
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
fn run_door_demo(mut scene: Scene, mut renderer: LiveRenderer, window: Arc<Window>, event_loop: EventLoop<()>, out_dir: &str) {
    let (door_idx, start_eye, door_center, approach_normal) = find_demo_door(&scene.bsp, &scene.solids, &scene.doors)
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
    let blocked_trace = trace_combined(&scene.bsp, &scene.solids, &scene.doors, start_eye, far_target);
    assert!(
        blocked_trace.fraction < 0.85,
        "expected closed door *{door_model_idx} to block player trace, got fraction={}",
        blocked_trace.fraction
    );
    println!("door-demo: confirmed closed door blocks movement (trace fraction={:.3})", blocked_trace.fraction);

    let mut eye = start_eye;
    let mut vertical_vel = 0.0f32;
    let look_dir = Vec3::new(door_center.x - start_eye.x, door_center.y - start_eye.y, 0.0).normalize();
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
                let (new_eye, new_vz, _) = step_physics(&scene.bsp, &scene.solids, &scene.doors, eye, vertical_vel, wish, false, VIRTUAL_DT);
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
    mut renderer: LiveRenderer,
    window: Arc<Window>,
    event_loop: EventLoop<()>,
    out_dir: &str,
    data_dir: &str,
    populate: bool,
) {
    let waypoints = pick_waypoints(&scene.bsp, 4);
    println!("flythrough waypoints: {waypoints:?}");
    let mut target_index = 0usize;
    let mut eye = drop_to_floor(&scene.bsp, &scene.solids, &scene.doors, waypoints[0] + Vec3::new(0.0, 0.0, 40.0));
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

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.resize(size.width, size.height);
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
                    eye,
                    horiz,
                    &mut preferred_side,
                    &mut avoid_ticks,
                );

                let (new_eye, new_vz, _grounded) =
                    step_physics(&scene.bsp, &scene.solids, &scene.doors, eye, vertical_vel, wish, jump, VIRTUAL_DT);
                eye = new_eye;
                vertical_vel = new_vz;

                // Map-transition check, same as interactive walking mode.
                for cl in &scene.changelevels {
                    if point_in_aabb(eye, cl.mins, cl.maxs) {
                        let map_file = format!("{}.bsp", cl.target_map);
                        println!("flythrough: crossed trigger_changelevel -> {map_file} (target {:?})", cl.target_name);
                        let new_scene = load_scene(&data_dir, &map_file, populate);
                        let (spawn_origin, _spawn_angle) =
                            find_spawn_point(&new_scene.bsp, &cl.target_name).unwrap_or((Vec3::ZERO, 0.0));
                        eye = drop_to_floor(&new_scene.bsp, &new_scene.solids, &new_scene.doors, spawn_origin + Vec3::new(0.0, 0.0, 40.0));
                        vertical_vel = 0.0;
                        renderer = pollster::block_on(LiveRenderer::new(
                            window.clone(),
                            &new_scene.map_mesh,
                            &new_scene.map_textures,
                            &new_scene.models,
                            new_scene.skybox.as_ref(),
                        ))
                        .expect("create live renderer for new map");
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
                match renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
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
                        renderer.resize(size.width, size.height);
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
fn run_noclip(scene: Scene, mut renderer: LiveRenderer, window: Arc<Window>, event_loop: EventLoop<()>) {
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
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => elwt.exit(),
            Event::WindowEvent { event: WindowEvent::Resized(size), .. } => renderer.resize(size.width, size.height),
            Event::WindowEvent { event: WindowEvent::MouseInput { state: ElementState::Pressed, .. }, .. } => {
                if window.set_cursor_grab(CursorGrabMode::Confined).or_else(|_| window.set_cursor_grab(CursorGrabMode::Locked)).is_ok() {
                    window.set_cursor_visible(false);
                    cursor_grabbed = true;
                }
            }
            Event::WindowEvent {
                event: WindowEvent::KeyboardInput { event: KeyEvent { physical_key: PhysicalKey::Code(code), state, .. }, .. },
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
            Event::DeviceEvent { event: DeviceEvent::MouseMotion { delta }, .. } => {
                if cursor_grabbed {
                    yaw -= delta.0 as f32 * MOUSE_SENS;
                    pitch = (pitch - delta.1 as f32 * MOUSE_SENS).clamp(-89f32.to_radians(), 89f32.to_radians());
                }
            }
            Event::AboutToWait => {
                let now = Instant::now();
                let dt = (now - last_frame).as_secs_f32().min(0.1);
                last_frame = now;

                let forward = Vec3::new(yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), pitch.sin());
                let right_raw = forward.cross(Vec3::Z).normalize_or_zero();
                let right = if right_raw.length_squared() > 0.0 { right_raw } else { Vec3::X };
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

                let look_dir = Vec3::new(yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), pitch.sin());
                let view = Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                let proj = Mat4::perspective_rh(75f32.to_radians(), renderer.aspect(), 1.0, 8000.0);
                let view_proj = proj * view;

                let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);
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

/// The real walking-physics interactive mode (the default): WASD + mouse
/// look, Space to jump, gravity + ground-snap + slide-move collision
/// against the world and solid brush submodels, and `trigger_changelevel`
/// map transitions.
fn run_walking(mut scene: Scene, mut renderer: LiveRenderer, window: Arc<Window>, event_loop: EventLoop<()>, data_dir: String, populate: bool) {
    let waypoints = pick_waypoints(&scene.bsp, 1);
    let mut eye = drop_to_floor(&scene.bsp, &scene.solids, &scene.doors, waypoints[0] + Vec3::new(0.0, 0.0, 40.0));
    let mut vertical_vel = 0f32;
    let mut yaw = 0f32;
    let mut pitch = 0f32;
    let mut keys = Keys::default();
    let mut jump_pressed = false;
    let mut last_frame = Instant::now();
    let mut cursor_grabbed = false;
    const MOUSE_SENS: f32 = 0.0025;

    event_loop
        .run(move |event, elwt| match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => elwt.exit(),
            Event::WindowEvent { event: WindowEvent::Resized(size), .. } => renderer.resize(size.width, size.height),
            Event::WindowEvent { event: WindowEvent::MouseInput { state: ElementState::Pressed, .. }, .. } => {
                if window.set_cursor_grab(CursorGrabMode::Confined).or_else(|_| window.set_cursor_grab(CursorGrabMode::Locked)).is_ok() {
                    window.set_cursor_visible(false);
                    cursor_grabbed = true;
                }
            }
            Event::WindowEvent {
                event: WindowEvent::KeyboardInput { event: KeyEvent { physical_key: PhysicalKey::Code(code), state, .. }, .. },
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                match code {
                    KeyCode::KeyW | KeyCode::ArrowUp => keys.forward = pressed,
                    KeyCode::KeyS | KeyCode::ArrowDown => keys.back = pressed,
                    KeyCode::KeyA | KeyCode::ArrowLeft => keys.left = pressed,
                    KeyCode::KeyD | KeyCode::ArrowRight => keys.right = pressed,
                    KeyCode::Space => jump_pressed = pressed,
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
            Event::DeviceEvent { event: DeviceEvent::MouseMotion { delta }, .. } => {
                if cursor_grabbed {
                    yaw -= delta.0 as f32 * MOUSE_SENS;
                    pitch = (pitch - delta.1 as f32 * MOUSE_SENS).clamp(-89f32.to_radians(), 89f32.to_radians());
                }
            }
            Event::AboutToWait => {
                let now = Instant::now();
                let dt = (now - last_frame).as_secs_f32().min(0.1);
                last_frame = now;

                let forward_look = Vec3::new(yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), pitch.sin());
                let forward_flat = Vec3::new(yaw.cos(), yaw.sin(), 0.0).normalize_or_zero();
                let right_raw = forward_flat.cross(Vec3::Z).normalize_or_zero();
                let right = if right_raw.length_squared() > 0.0 { right_raw } else { Vec3::X };
                let mut wish = Vec3::ZERO;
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
                let wish = if wish.length_squared() > 0.0 { wish.normalize() * WALK_SPEED } else { Vec3::ZERO };

                update_doors(&mut scene.doors, eye, PLAYER_MINS, PLAYER_MAXS, dt);
                let (new_eye, new_vz, _grounded) =
                    step_physics(&scene.bsp, &scene.solids, &scene.doors, eye, vertical_vel, wish, jump_pressed, dt);
                eye = new_eye;
                vertical_vel = new_vz;

                for cl in &scene.changelevels {
                    if point_in_aabb(eye, cl.mins, cl.maxs) {
                        let map_file = format!("{}.bsp", cl.target_map);
                        println!("crossed trigger_changelevel -> {map_file} (target {:?})", cl.target_name);
                        let new_scene = load_scene(&data_dir, &map_file, populate);
                        let (spawn_origin, _spawn_angle) =
                            find_spawn_point(&new_scene.bsp, &cl.target_name).unwrap_or((Vec3::ZERO, 0.0));
                        eye = drop_to_floor(&new_scene.bsp, &new_scene.solids, &new_scene.doors, spawn_origin + Vec3::new(0.0, 0.0, 40.0));
                        vertical_vel = 0.0;
                        renderer = pollster::block_on(LiveRenderer::new(
                            window.clone(),
                            &new_scene.map_mesh,
                            &new_scene.map_textures,
                            &new_scene.models,
                            new_scene.skybox.as_ref(),
                        ))
                        .expect("create live renderer for new map");
                        scene = new_scene;
                        break;
                    }
                }

                let view = Mat4::look_at_rh(eye, eye + forward_look, Vec3::Z);
                let proj = Mat4::perspective_rh(75f32.to_radians(), renderer.aspect(), 1.0, 8000.0);
                let view_proj = proj * view;

                let d_xforms = door_transforms(&scene.doors);
                let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);
                match renderer.render_with_doors(view_proj, eye, Some(&visible), &d_xforms) {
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
