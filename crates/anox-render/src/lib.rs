//! wgpu-based headless renderer for Anachronox BSP maps and `.md2` models.
//!
//! Renders static worldspawn level geometry (`models[0]`, skipping
//! `SURF_NODRAW`/`SURF_SKY` and trigger/entity brush submodels) with real
//! diffuse textures sampled from `TEXTURES.dat`, real baked RGB BSP lightmaps
//! packed into a GPU lightmap atlas (falling back to flat directional lighting
//! on unlit faces), and optional `.md2` models placed at entity origins. The
//! original untextured path ([`build_mesh`] / [`render_headless`]) is kept
//! working as a comparison/fallback mode.
//!
//! # Texture name resolution
//!
//! A BSP `texinfo` entry's `texture` field (e.g. `"bricks2/zordoslite"`,
//! `"BRICKS/RAIL"` — forward slashes, mixed case, no extension) is mapped
//! to a real `TEXTURES.dat` entry by [`resolve_texture_name`]: replace `/`
//! with `\`, lowercase, then try appending `.tga`, `.png`, `.bmp` in that
//! order (matching the real corpus's extension distribution: 3653/3972
//! `TEXTURES.dat` entries are `.tga`, 249 `.png`, 16 `.bmp`). Verified
//! against all 98 real maps: 4933 of 4987 unique `(texture, flags)` pairs
//! (98.9%) resolve this way, including special non-visual marker names
//! like `zordos\clip`/`zordos\trigger` (every map has a `<mapname>/clip`
//! and/or `<mapname>/trigger` texture file — no special-casing needed,
//! the general resolution rule already covers them). `texinfo.flags` does
//! **not** reliably distinguish resolvable from unresolvable names (both
//! groups contain `flags == 0` and `flags == 1` members in the real data)
//! so it's not used as a skip signal. The ~1% that don't resolve (e.g.
//! `BASEANOX/iform1`, `levant/proc_lava`, `NAUDE/proc1`) are legitimately
//! absent as static images — `TEXTURES.dat` instead holds loose
//! component files for these under extra path segments (e.g.
//! `levant\proc_lava\iform1.png`, `levant\proc_lava\iform2.png`,
//! `levant\proc_lava\testpalette.png`), consistent with Anachronox's
//! `.atd` procedural/animated-texture system (see `anox-atd`'s `type =
//! interform` definitions) generating these at runtime rather than
//! shipping one static image — out of scope here. Faces referencing an
//! unresolved name fall back to flat lighting with no texture rather than
//! being dropped, so there are no visible holes in the geometry.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anox_adat::AdatArchive;
use anox_apd::{NormalMode, ParticleInstance};
use anox_atd::AtdFile;
use anox_bsp::{parse_entities, BspFile};
use anox_ctc::CtcModel;
use anox_entity::EntityTable;
use anox_gfx::{FontGrid, PcxImage};
use anox_md2::{Md2Model, TagFrame};
use anox_mda::{MdaFile, Statement};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
}

impl Vertex {
    const ATTRIBS: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

const LIGHT_DIR: Vec3 = Vec3::new(0.4, -0.6, 0.7);
const BASE_COLOR: Vec3 = Vec3::new(0.75, 0.75, 0.72);
const AMBIENT: f32 = 0.25;

/// Returns `(model_index, origin_offset)` for every visible brush submodel
/// (`models[1..]`) referenced by `"model" "*N"` in `bsp.entities`, excluding
/// animated doors (`func_door` / `func_door_rotating`, handled separately via
/// [`parse_doors`]) and animated trains (`func_train`, via [`parse_trains`]),
/// which can move independently of the static world mesh.
///
/// Also skips invisible volume entities (`trigger_*`, `func_fog`,
/// `func_particle`) and `func_wall` brushes with `spawnflags & 1`
/// (`TRIGGER_SPAWN`, hidden until triggered). Submodels without an `"origin"`
/// key (most `func_wall` brushes) are already baked at their world coordinates,
/// so their offset is `Vec3::ZERO`.
pub fn visible_brush_submodels(bsp: &BspFile) -> Vec<(usize, Vec3)> {
    let mut out = Vec::new();
    for ent in parse_entities(&bsp.entities) {
        let Some(model_str) = ent.get("model") else {
            continue;
        };
        let Some(rest) = model_str.strip_prefix('*') else {
            continue;
        };
        let Ok(model_idx) = rest.parse::<usize>() else {
            continue;
        };
        if model_idx == 0 || model_idx >= bsp.models.len() {
            continue;
        }
        let classname = ent
            .get("classname")
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if classname.starts_with("trigger_")
            || classname == "func_fog"
            || classname == "func_particle"
            || classname == "func_door"
            || classname == "func_door_rotating"
            || classname == "func_train"
        {
            continue;
        }
        if classname == "func_wall" {
            let spawnflags = ent
                .get("spawnflags")
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(0);
            if (spawnflags & 1) != 0 {
                continue;
            }
        }
        let offset = ent
            .get("origin")
            .and_then(|s| parse_vec3_field(s))
            .unwrap_or(Vec3::ZERO);
        out.push((model_idx, offset));
    }
    out
}

/// Motion profile for an animated BSP brush door (`func_door` or
/// `func_door_rotating`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DoorKind {
    /// Linear sliding door (`func_door`): translates along `dir` by up to
    /// `travel` world units.
    Slide { dir: Vec3, travel: f32 },
    /// Hinged rotating door (`func_door_rotating`): rotates around `pivot`
    /// about `axis` by up to `angle_deg` degrees.
    Rotate {
        pivot: Vec3,
        axis: Vec3,
        angle_deg: f32,
    },
}

/// Lifecycle phase of an animated BSP door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorPhase {
    Closed,
    Opening,
    Open,
    Closing,
}

/// Door-local trace setup returned by
/// [`DoorState::local_trace`] for exact oriented collision against a
/// rotating door: feed `start`/`end`/`corners` to
/// `BspFile::trace_box_oriented` (all in door-local space).
#[derive(Debug, Clone, Copy)]
pub struct DoorLocalTrace {
    pub start: Vec3,
    pub end: Vec3,
    pub corners: [Vec3; 8],
    /// Live door rotation (local → world), for mapping hit normals back.
    pub rotation: Mat4,
}

impl DoorLocalTrace {
    /// Maps a door-local direction (e.g. a trace hit normal) back to
    /// world space.
    pub fn to_world_dir(&self, local: Vec3) -> Vec3 {
        self.rotation.transform_vector3(local)
    }
}

/// Runtime state and collision/render metadata for one `func_door` or
/// `func_door_rotating` entity parsed from a BSP's `ENTITIES` lump.
#[derive(Debug, Clone)]
pub struct DoorState {
    /// Index into `bsp.models` (`1..bsp.models.len()`).
    pub model_idx: usize,
    /// Root BSP node of this door's collision hull (`bsp.models[model_idx].head_node`).
    pub head_node: i32,
    /// Optional Quake II `"team"` name linking paired double doors so
    /// approaching either half opens all team members together.
    pub team: Option<String>,
    /// Optional entity `"targetname"` - the name APE `Target` commands (and
    /// Quake-style `use` targets) fire to toggle this door remotely, via
    /// [`fire_door_target`]. `None` for the many retail doors with no
    /// `targetname` key (those only open on player proximity).
    pub targetname: Option<String>,
    /// Latched by [`fire_door_target`] while this door is remotely triggered
    /// open; cleared only by firing the target again (toggle). OR-ed with
    /// player proximity in [`update_doors`], so a remotely-opened door stays
    /// open until toggled (or toggled by proximity cycles - see
    /// `fire_door_target` docs) regardless of player position.
    pub extern_open: bool,
    /// Entity `"origin"` offset baked into this door's closed world position.
    pub base_offset: Vec3,
    /// Closed world-space axis-aligned bounding box.
    pub closed_mins: Vec3,
    pub closed_maxs: Vec3,
    pub kind: DoorKind,
    /// Motion speed in units/sec (`Slide`) or degrees/sec (`Rotate`).
    pub speed: f32,
    /// Seconds to stay open before closing (`< 0.0` stays open permanently).
    pub wait: f32,
    /// Current open progress in `0.0..=1.0` (`0.0` = closed, `1.0` = open).
    pub open_fraction: f32,
    pub phase: DoorPhase,
    pub wait_timer: f32,
}

impl DoorState {
    /// World-space delta transform to apply to this door's closed-pose mesh
    /// vertices (`Mat4::IDENTITY` when `open_fraction == 0.0`).
    pub fn transform(&self) -> Mat4 {
        if self.open_fraction <= 0.0 {
            return Mat4::IDENTITY;
        }
        match self.kind {
            DoorKind::Slide { dir, travel } => {
                Mat4::from_translation(dir * (travel * self.open_fraction))
            }
            DoorKind::Rotate {
                pivot,
                axis,
                angle_deg,
            } => {
                Mat4::from_translation(pivot)
                    * Mat4::from_axis_angle(axis, (angle_deg * self.open_fraction).to_radians())
                    * Mat4::from_translation(-pivot)
            }
        }
    }

    /// World-space submodel offset to use for BSP box-trace collision against
    /// this door's `head_node`, or `None` when the door is open enough to walk
    /// through.
    ///
    /// Sliding doors (`func_door`) remain solid at their real live sliding
    /// position so their collision box moves seamlessly with the visible brush.
    /// Rotating doors (`func_door_rotating`) block while mostly shut
    /// (`open_fraction < 0.45`) and become passable once swung open (since
    /// `BspFile::trace_box` operates in axis-aligned space). Prefer
    /// [`local_trace`](Self::local_trace) for rotating doors — it traces
    /// exactly in the door's rotated frame at every angle; this offset
    /// approximation is retained for sliding doors and compatibility.
    pub fn current_collision_offset(&self) -> Option<Vec3> {
        match self.kind {
            DoorKind::Slide { dir, travel } => {
                Some(self.base_offset + dir * (travel * self.open_fraction))
            }
            DoorKind::Rotate { .. } => {
                if self.open_fraction < 0.45 {
                    Some(self.base_offset)
                } else {
                    None
                }
            }
        }
    }

    /// Sets up an exact oriented trace against a rotating door's local
    /// frame: rotates the world-space trace segment (`start`/`end`, box
    /// center path) and the player's AABB corner offsets into door-local
    /// space (submodel geometry is stored unrotated, offset by
    /// `base_offset` from closed world pose; live world pose is
    /// `base_offset + R * v_local`). Feed the result to
    /// `BspFile::trace_box_oriented(head_node, …)`; fractions are
    /// rotation-invariant, and hit normals map back to world space via
    /// [`DoorLocalTrace::to_world_dir`]. Returns `None` for sliding doors
    /// (use [`current_collision_offset`](Self::current_collision_offset)
    /// translation traces there). Confirmed against all 147 retail
    /// rotating doors in `anox-bsp`'s validator: at 0° the oriented trace
    /// exactly matches the plain local trace on all three axes
    /// (441/441); brushes whose `contents` lack the solid bit (small
    /// rotating props) remain pass-through at every angle, matching
    /// trace semantics everywhere else.
    pub fn local_trace(
        &self,
        start: Vec3,
        end: Vec3,
        mins: Vec3,
        maxs: Vec3,
    ) -> Option<DoorLocalTrace> {
        let DoorKind::Rotate {
            axis, angle_deg, ..
        } = self.kind
        else {
            return None;
        };
        let angle = (angle_deg * self.open_fraction).to_radians();
        let rotation = Mat4::from_axis_angle(axis, angle);
        let inv_rotation = Mat4::from_axis_angle(axis, -angle);
        let to_local_point = |w: Vec3| inv_rotation.transform_vector3(w - self.base_offset);
        let corner_offsets = [
            Vec3::new(mins.x, mins.y, mins.z),
            Vec3::new(maxs.x, mins.y, mins.z),
            Vec3::new(mins.x, maxs.y, mins.z),
            Vec3::new(maxs.x, maxs.y, mins.z),
            Vec3::new(mins.x, mins.y, maxs.z),
            Vec3::new(maxs.x, mins.y, maxs.z),
            Vec3::new(mins.x, maxs.y, maxs.z),
            Vec3::new(maxs.x, maxs.y, maxs.z),
        ];
        Some(DoorLocalTrace {
            start: to_local_point(start),
            end: to_local_point(end),
            corners: corner_offsets.map(|c| inv_rotation.transform_vector3(c)),
            rotation,
        })
    }

    /// Returns `true` if the player's world AABB (`[eye + mins, eye + maxs]`)
    /// overlaps this door's closed AABB expanded by `xy_margin` horizontally
    /// and `z_margin` vertically.
    pub fn player_near(
        &self,
        eye: Vec3,
        player_mins: Vec3,
        player_maxs: Vec3,
        xy_margin: f32,
        z_margin: f32,
    ) -> bool {
        let pmin = eye + player_mins;
        let pmax = eye + player_maxs;
        pmax.x >= self.closed_mins.x - xy_margin
            && pmin.x <= self.closed_maxs.x + xy_margin
            && pmax.y >= self.closed_mins.y - xy_margin
            && pmin.y <= self.closed_maxs.y + xy_margin
            && pmax.z >= self.closed_mins.z - z_margin
            && pmin.z <= self.closed_maxs.z + z_margin
    }

    /// Rate of change of `open_fraction` per second.
    fn fraction_rate(&self) -> f32 {
        let span = match self.kind {
            DoorKind::Slide { travel, .. } => travel.abs(),
            DoorKind::Rotate { angle_deg, .. } => angle_deg.abs(),
        };
        if span <= 1e-3 {
            10.0
        } else {
            (self.speed / span).max(0.1)
        }
    }
}

/// Parses every `func_door` and `func_door_rotating` entity in `bsp.entities`
/// into a [`DoorState`] following Quake II / Anachronox conventions (`angle`,
/// `lip`, `speed`, `wait`, `distance`, `spawnflags`, `team`, `origin`).
pub fn parse_doors(bsp: &BspFile) -> Vec<DoorState> {
    let mut out = Vec::new();
    for ent in parse_entities(&bsp.entities) {
        let Some(model_str) = ent.get("model") else {
            continue;
        };
        let Some(rest) = model_str.strip_prefix('*') else {
            continue;
        };
        let Ok(model_idx) = rest.parse::<usize>() else {
            continue;
        };
        if model_idx == 0 || model_idx >= bsp.models.len() {
            continue;
        }
        let classname = ent
            .get("classname")
            .map(|s| s.to_lowercase())
            .unwrap_or_default();
        if classname != "func_door" && classname != "func_door_rotating" {
            continue;
        }

        let m = &bsp.models[model_idx];
        let base_offset = ent
            .get("origin")
            .and_then(|s| parse_vec3_field(s))
            .unwrap_or(Vec3::ZERO);
        let closed_mins = Vec3::new(m.mins.x, m.mins.y, m.mins.z) + base_offset;
        let closed_maxs = Vec3::new(m.maxs.x, m.maxs.y, m.maxs.z) + base_offset;
        let spawnflags = ent
            .get("spawnflags")
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let speed = ent
            .get("speed")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|&v| v > 1.0)
            .unwrap_or(100.0);
        let wait = ent
            .get("wait")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .unwrap_or(3.0);
        let team = ent.get("team").filter(|s| !s.is_empty()).cloned();
        let targetname = ent.get("targetname").filter(|s| !s.is_empty()).cloned();

        let kind = if classname == "func_door" {
            let angle = ent
                .get("angle")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .unwrap_or(0.0);
            let dir = if (angle - (-1.0)).abs() < 0.01 {
                Vec3::Z
            } else if (angle - (-2.0)).abs() < 0.01 {
                -Vec3::Z
            } else {
                let rad = angle.to_radians();
                Vec3::new(rad.cos(), rad.sin(), 0.0)
            };
            let lip = ent
                .get("lip")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .unwrap_or(8.0);
            let size = closed_maxs - closed_mins;
            let extent = dir.x.abs() * size.x + dir.y.abs() * size.y + dir.z.abs() * size.z;
            let travel = (extent - lip).max(0.0);
            DoorKind::Slide { dir, travel }
        } else {
            let axis = if (spawnflags & 64) != 0 {
                Vec3::X
            } else if (spawnflags & 128) != 0 {
                Vec3::Y
            } else {
                Vec3::Z
            };
            let mut distance = ent
                .get("distance")
                .and_then(|s| s.trim().parse::<f32>().ok())
                .unwrap_or(90.0);
            if (spawnflags & 2) != 0 {
                distance = -distance;
            }
            DoorKind::Rotate {
                pivot: base_offset,
                axis,
                angle_deg: distance,
            }
        };

        let start_open = (spawnflags & 1) != 0;
        out.push(DoorState {
            model_idx,
            head_node: m.head_node,
            team,
            targetname,
            extern_open: false,
            base_offset,
            closed_mins,
            closed_maxs,
            kind,
            speed,
            wait,
            open_fraction: if start_open { 1.0 } else { 0.0 },
            phase: if start_open {
                DoorPhase::Open
            } else {
                DoorPhase::Closed
            },
            wait_timer: if start_open { wait.max(0.0) } else { 0.0 },
        });
    }
    out
}

/// Fires every door whose entity `"targetname"` matches `name`
/// (case-insensitive), toggling its [`DoorState::extern_open`] latch - the
/// APE `Target` switch command / Quake `use`-target behavior (e.g. a
/// dialogue choice opening a named security door somewhere in the map).
/// Toggling is a reimplementation choice: retail APE `Target` ran the
/// original engine's entity-activation path, whose exact door toggling
/// semantics are not observable from asset data alone, but open/close
/// toggling matches Quake II `func_door`'s `use` behavior. Returns how many
/// doors were toggled.
pub fn fire_door_target(doors: &mut [DoorState], name: &str) -> usize {
    let mut fired = 0;
    for door in doors.iter_mut() {
        if door
            .targetname
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case(name.trim()))
        {
            door.extern_open = !door.extern_open;
            fired += 1;
        }
    }
    fired
}

/// Advances all doors in `doors` by `dt` seconds given the player's current
/// eye position and collision hull. Approaching within `64` units of a door
/// opens it and any partner doors sharing the same Quake II `"team"` name;
/// doors wait `wait` seconds before closing and immediately reopen if the
/// player approaches again while closing.
pub fn update_doors(
    doors: &mut [DoorState],
    eye: Vec3,
    player_mins: Vec3,
    player_maxs: Vec3,
    dt: f32,
) {
    const PROXIMITY_XY: f32 = 64.0;
    const PROXIMITY_Z: f32 = 16.0;

    let mut triggered = vec![false; doors.len()];
    let mut active_teams: HashSet<String> = HashSet::new();
    for (i, d) in doors.iter().enumerate() {
        if d.extern_open || d.player_near(eye, player_mins, player_maxs, PROXIMITY_XY, PROXIMITY_Z)
        {
            triggered[i] = true;
            if let Some(team) = &d.team {
                active_teams.insert(team.clone());
            }
        }
    }
    for (i, d) in doors.iter().enumerate() {
        if let Some(team) = &d.team {
            if active_teams.contains(team) {
                triggered[i] = true;
            }
        }
    }

    for (i, d) in doors.iter_mut().enumerate() {
        let rate = d.fraction_rate();
        let trig = triggered[i];
        match d.phase {
            DoorPhase::Closed => {
                if trig {
                    d.phase = DoorPhase::Opening;
                }
            }
            DoorPhase::Opening => {
                d.open_fraction = (d.open_fraction + rate * dt).min(1.0);
                if d.open_fraction >= 1.0 {
                    d.phase = DoorPhase::Open;
                    d.wait_timer = d.wait.max(0.0);
                }
            }
            DoorPhase::Open => {
                if trig || d.wait < 0.0 {
                    d.wait_timer = d.wait.max(0.0);
                } else {
                    d.wait_timer -= dt;
                    if d.wait_timer <= 0.0 {
                        d.phase = DoorPhase::Closing;
                    }
                }
            }
            DoorPhase::Closing => {
                if trig {
                    d.phase = DoorPhase::Opening;
                } else {
                    d.open_fraction = (d.open_fraction - rate * dt).max(0.0);
                    if d.open_fraction <= 0.0 {
                        d.phase = DoorPhase::Closed;
                    }
                }
            }
        }
    }
}

/// One destination a [`TrainState`] (`func_train`) can occupy: a named
/// `path_corner` (or the train's rest/home pose, `name == None`) plus the
/// world-space offset delta from the train's rest pose that puts it there.
#[derive(Debug, Clone, PartialEq)]
pub struct TrainStop {
    pub name: Option<String>,
    pub delta: Vec3,
}

/// Runtime state for one animated BSP brush train (`func_train`, Milestone
/// 29: 125 retail entities across the 98 maps - dock elevators, slime-pit
/// platforms, cine1's 25 bobbing plates, temple's button movers).
///
/// Geometry convention, confirmed against real maps by hand: a train's
/// submodel `mins` (plus its entity `"origin"` offset, when present) is its
/// rest pose, and each `path_corner`'s `"origin"` is the desired rest-`mins`
/// position when the train sits at that corner - e.g. `bricksb.bsp`'s
/// `dockelevator` model `mins` is `(-1264, 192, 0)`, exactly `corner1`'s
/// origin, with `corner2`/`corner3`/`corner4` stacked 512 units apart in Z.
/// So a stop's render/collision delta is simply
/// `corner.origin - (model.mins + base_offset)`.
///
/// Retail trains have no `target` link on most corners (single-destination
/// elevators toggle between home and their one corner), so stops ping-pong:
/// firing advances to the next stop in the current direction, reversing at
/// the ends of the chain. APE `PathTarget` overrides this - it names an
/// alternate corner (e.g. `slimepit2c2`, not the train's static `c1`
/// target) that the *next* fired train travels to instead; that pending
/// corner is resolved by the caller and passed to [`fire_train`].
#[derive(Debug, Clone)]
pub struct TrainState {
    pub model_idx: usize,
    pub head_node: i32,
    pub targetname: Option<String>,
    /// Raw entity `"sequence"` flow id (`"90:1200"`), fired on arrival at a
    /// stop (temple's hand/eye/... button trains). Executed by the game
    /// layer, which owns the APE interpreter.
    pub sequence: Option<String>,
    pub base_offset: Vec3,
    /// World-space rest-pose bounding box (`model.mins/maxs + base_offset`).
    pub closed_mins: Vec3,
    pub closed_maxs: Vec3,
    /// Rest-pose world `mins` - the anchor corner origins are measured from.
    pub rest_mins: Vec3,
    pub speed: f32,
    pub stops: Vec<TrainStop>,
    /// Index into `stops` the train currently occupies.
    pub current_stop: usize,
    /// Index into `stops` the train is travelling toward (== `current_stop`
    /// when idle).
    pub dest_stop: usize,
    /// Ping-pong travel direction (`+1` toward higher stop indices).
    pub direction: i32,
    /// Current animated delta from the rest pose (render transform).
    pub current_offset: Vec3,
    pub moving: bool,
}

impl TrainState {
    /// World-space delta transform for this train's mesh/collision at its
    /// current animated position.
    pub fn transform(&self) -> Mat4 {
        Mat4::from_translation(self.current_offset)
    }

    /// World-space submodel offset for BSP box-trace collision (entity
    /// `"origin"` plus the live animated delta, mirroring
    /// [`DoorState::current_collision_offset`]).
    pub fn collision_offset(&self) -> Vec3 {
        self.base_offset + self.current_offset
    }

    /// Finds (or appends) the stop for a named `path_corner` at world
    /// `corner_origin`, returning its index into `stops`. Used for APE
    /// `PathTarget` alternate destinations that are not part of the train's
    /// static corner chain.
    pub fn stop_for_corner(&mut self, name: &str, corner_origin: Vec3) -> usize {
        if let Some(i) = self.stops.iter().position(|s| {
            s.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        }) {
            return i;
        }
        let delta = corner_origin - self.rest_mins;
        self.stops.push(TrainStop {
            name: Some(name.to_string()),
            delta,
        });
        self.stops.len() - 1
    }

    fn begin_travel(&mut self, dest: usize) {
        self.dest_stop = dest;
        self.moving = dest != self.current_stop
            || self.current_offset.distance_squared(self.stops[dest].delta) > 1e-6;
    }
}

/// Parses every `func_train` entity in `bsp.entities` into a [`TrainState`],
/// resolving each train's static `path_corner` chain by following corner
/// `"target"` links (most retail corners have none - the chain is then just
/// `[home, static target]` and firing ping-pongs between the two).
pub fn parse_trains(bsp: &BspFile) -> Vec<TrainState> {
    use std::collections::HashMap;
    // targetname (lowercase) -> (origin, next corner targetname)
    let mut corners: HashMap<String, (Vec3, Option<String>)> = HashMap::new();
    for ent in parse_entities(&bsp.entities) {
        if ent.get("classname").map(|s| s.to_lowercase()).as_deref() != Some("path_corner") {
            continue;
        }
        let Some(name) = ent.get("targetname") else {
            continue;
        };
        let Some(origin) = ent.get("origin").and_then(|s| parse_vec3_field(s)) else {
            continue;
        };
        corners.insert(
            name.to_ascii_lowercase(),
            (origin, ent.get("target").filter(|s| !s.is_empty()).cloned()),
        );
    }

    let mut out = Vec::new();
    for ent in parse_entities(&bsp.entities) {
        let Some(model_str) = ent.get("model") else {
            continue;
        };
        let Some(rest) = model_str.strip_prefix('*') else {
            continue;
        };
        let Ok(model_idx) = rest.parse::<usize>() else {
            continue;
        };
        if model_idx == 0 || model_idx >= bsp.models.len() {
            continue;
        }
        if ent.get("classname").map(|s| s.to_lowercase()).as_deref() != Some("func_train") {
            continue;
        }
        let m = &bsp.models[model_idx];
        let base_offset = ent
            .get("origin")
            .and_then(|s| parse_vec3_field(s))
            .unwrap_or(Vec3::ZERO);
        let rest_mins = Vec3::new(m.mins.x, m.mins.y, m.mins.z) + base_offset;
        let closed_maxs = Vec3::new(m.maxs.x, m.maxs.y, m.maxs.z) + base_offset;
        let speed = ent
            .get("speed")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|&v| v > 1.0)
            .unwrap_or(100.0);

        let mut stops = vec![TrainStop {
            name: None,
            delta: Vec3::ZERO,
        }];
        let mut current = ent.get("target").filter(|s| !s.is_empty()).cloned();
        let mut guard = 0;
        while let Some(name) = current {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some((origin, next)) = corners.get(&name.to_ascii_lowercase()).cloned() else {
                break;
            };
            if stops
                .iter()
                .any(|s| s.name.as_deref() == Some(name.as_str()))
            {
                break;
            }
            stops.push(TrainStop {
                name: Some(name.clone()),
                delta: origin - rest_mins,
            });
            current = next;
        }

        out.push(TrainState {
            model_idx,
            head_node: m.head_node,
            targetname: ent.get("targetname").filter(|s| !s.is_empty()).cloned(),
            sequence: ent.get("sequence").filter(|s| !s.is_empty()).cloned(),
            base_offset,
            closed_mins: rest_mins,
            closed_maxs,
            rest_mins,
            speed,
            stops,
            current_stop: 0,
            dest_stop: 0,
            direction: 1,
            current_offset: Vec3::ZERO,
            moving: false,
        });
    }
    out
}

/// Fires the train whose entity `"targetname"` matches `name`
/// (case-insensitive - the name a `trigger_elevator`'s `"target"` or an APE
/// `Target` command carries), sending it to its next stop. When
/// `pending_corner` is `Some((name, origin))` (an APE `PathTarget` awaiting
/// consumption), the train travels to that corner instead and ping-pong
/// direction resumes from there. Returns `true` when a train was fired.
pub fn fire_train(
    trains: &mut [TrainState],
    name: &str,
    pending_corner: Option<(String, Vec3)>,
) -> bool {
    let Some(train) = trains.iter_mut().find(|t| {
        t.targetname
            .as_deref()
            .is_some_and(|tn| tn.eq_ignore_ascii_case(name.trim()))
    }) else {
        return false;
    };
    if let Some((corner_name, corner_origin)) = pending_corner {
        let dest = train.stop_for_corner(&corner_name, corner_origin);
        train.direction = if dest > train.current_stop { 1 } else { -1 };
        train.begin_travel(dest);
        return true;
    }
    if train.stops.len() < 2 {
        return false;
    }
    let from = if train.moving {
        train.dest_stop
    } else {
        train.current_stop
    };
    let mut next = from as i32 + train.direction;
    if next < 0 || next as usize >= train.stops.len() {
        train.direction = -train.direction;
        next = from as i32 + train.direction;
    }
    if next < 0 || next as usize >= train.stops.len() {
        return false;
    }
    train.begin_travel(next as usize);
    true
}

/// Advances every moving train by `dt` seconds, returning the indices of
/// trains that arrived at their destination stop this tick (their
/// `"sequence"` flow, if any, is for the caller to fire).
pub fn update_trains(trains: &mut [TrainState], dt: f32) -> Vec<usize> {
    let mut arrived = Vec::new();
    for (i, t) in trains.iter_mut().enumerate() {
        if !t.moving {
            continue;
        }
        let dest = t.stops[t.dest_stop].delta;
        let to_dest = dest - t.current_offset;
        let dist = to_dest.length();
        let step = t.speed * dt;
        if dist <= step.max(1e-4) {
            t.current_offset = dest;
            t.current_stop = t.dest_stop;
            t.moving = false;
            arrived.push(i);
        } else {
            t.current_offset += to_dest / dist * step;
        }
    }
    arrived
}

/// Triangulates every visible static worldspawn face (`models[0]`) and visible
/// brush submodel face (`models[1..]`) into a flat, per-vertex-lit mesh. Each
/// face's vertex loop is walked via its `SURFEDGES` run (signed edge indices -
/// positive means `edges[i].v[0]`, negative means `edges[-i].v[1]`, the
/// standard Quake-family convention), then fan-triangulated.
pub fn build_mesh(bsp: &BspFile) -> Mesh {
    let light_dir = LIGHT_DIR.normalize();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    let mut face_entries: Vec<(usize, Vec3)> =
        bsp.world_face_range().map(|fi| (fi, Vec3::ZERO)).collect();
    for (model_idx, offset) in visible_brush_submodels(bsp) {
        let m = &bsp.models[model_idx];
        let start = m.first_face as usize;
        let end = (start + m.num_faces as usize).min(bsp.faces.len());
        for fi in start..end {
            face_entries.push((fi, offset));
        }
    }
    for door in parse_doors(bsp) {
        let m = &bsp.models[door.model_idx];
        let start = m.first_face as usize;
        let end = (start + m.num_faces as usize).min(bsp.faces.len());
        for fi in start..end {
            face_entries.push((fi, door.base_offset));
        }
    }
    for train in parse_trains(bsp) {
        let m = &bsp.models[train.model_idx];
        let start = m.first_face as usize;
        let end = (start + m.num_faces as usize).min(bsp.faces.len());
        for fi in start..end {
            face_entries.push((fi, train.base_offset));
        }
    }

    for (face_index, offset) in face_entries {
        let face = &bsp.faces[face_index];
        if face.texinfo >= 0
            && (bsp.texinfo[face.texinfo as usize].flags
                & (anox_bsp::SURF_NODRAW | anox_bsp::SURF_SKY))
                != 0
        {
            continue;
        }
        let plane = &bsp.planes[face.plane_num as usize];
        let mut normal = Vec3::new(plane.normal.x, plane.normal.y, plane.normal.z);
        if face.side != 0 {
            normal = -normal;
        }

        let n = face.num_edges as usize;
        if n < 3 {
            continue;
        }

        let mut loop_positions = Vec::with_capacity(n);
        for i in 0..n {
            let se = bsp.surf_edges[face.first_edge as usize + i];
            let vi = if se >= 0 {
                bsp.edges[se as usize].v[0]
            } else {
                bsp.edges[(-se) as usize].v[1]
            };
            let v = bsp.vertices[vi as usize];
            loop_positions.push(Vec3::new(v.x, v.y, v.z) + offset);
        }

        let intensity = (AMBIENT + (1.0 - AMBIENT) * normal.dot(light_dir).max(0.0)).min(1.0);
        let color = (BASE_COLOR * intensity).to_array();

        let base_index = vertices.len() as u32;
        for p in &loop_positions {
            vertices.push(Vertex {
                position: p.to_array(),
                color,
            });
        }
        for i in 1..n - 1 {
            indices.push(base_index);
            indices.push(base_index + i as u32);
            indices.push(base_index + i as u32 + 1);
        }
    }

    Mesh { vertices, indices }
}

/// A decoded RGBA8 texture image, ready for GPU upload.
#[derive(Debug, Clone)]
pub struct LoadedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl LoadedTexture {
    /// A 1x1 opaque white texture, used as a neutral placeholder for untextured
    /// draw groups or un-lightmapped draws (e.g. `.md2` models).
    pub fn white_1x1() -> Self {
        Self {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
        }
    }
}

/// Decodes raw image bytes (as extracted verbatim from `TEXTURES.dat`)
/// into RGBA8. `format` must be given explicitly rather than sniffed from
/// content: classic TGA (the dominant format in this corpus, 3653/3972
/// real `TEXTURES.dat` entries) has no header magic number at all, only
/// an optional footer signature, so `image`'s format auto-detection
/// cannot identify it from a byte prefix the way it can PNG/BMP.
pub fn decode_texture(bytes: &[u8], format: image::ImageFormat) -> Result<LoadedTexture, String> {
    let img = image::load_from_memory_with_format(bytes, format)
        .map_err(|e| e.to_string())?
        .to_rgba8();
    let (width, height) = img.dimensions();
    Ok(LoadedTexture {
        width,
        height,
        rgba: img.into_raw(),
    })
}

/// Maps a resolved `TEXTURES.dat` entry name's extension to the
/// `image::ImageFormat` needed to decode it (see [`decode_texture`]).
fn image_format_for(resolved_name: &str) -> Option<image::ImageFormat> {
    match resolved_name.rsplit('.').next()?.to_lowercase().as_str() {
        "tga" => Some(image::ImageFormat::Tga),
        "png" => Some(image::ImageFormat::Png),
        "bmp" => Some(image::ImageFormat::Bmp),
        _ => None,
    }
}

/// A 1x1 opaque white texture, used as a placeholder for untextured draw
/// groups so they show their baked lighting unmodulated.
fn white_placeholder() -> LoadedTexture {
    LoadedTexture::white_1x1()
}

fn upload_gpu_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &LoadedTexture,
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let (w, h) = (tex.width, tex.height);
    let gpu_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &gpu_texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &tex.rgba,
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(4 * w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    let view = gpu_texture.create_view(&wgpu::TextureViewDescriptor::default());
    (gpu_texture, view)
}

/// Uploads a decoded [`LoadedTexture`] to the GPU and builds its bind
/// group, matching `texture_bgl`'s layout (binding 0: texture view,
/// binding 1: sampler). Shared by every diffuse texture upload in this crate -
/// map wall textures and model skins alike (authored in sRGB).
fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &LoadedTexture,
    texture_bgl: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let (_gpu_texture, view) =
        upload_gpu_texture(device, queue, tex, wgpu::TextureFormat::Rgba8UnormSrgb);
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("texture bg"),
        layout: texture_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// Builds a case-insensitive `TEXTURES.dat` entry-name lookup: lowercased
/// name -> canonical (on-disk) name.
pub fn texture_lookup<'a>(entry_names: impl Iterator<Item = &'a str>) -> HashMap<String, String> {
    entry_names
        .map(|n| (n.to_lowercase(), n.to_string()))
        .collect()
}

/// Resolves a BSP `texinfo.texture` name to the real `TEXTURES.dat` entry
/// name, if one exists. See the module docs for the confirmed rule.
pub fn resolve_texture_name(
    texinfo_name: &str,
    lookup: &HashMap<String, String>,
) -> Option<String> {
    let key = texinfo_name.replace('/', "\\").to_lowercase();
    ["tga", "png", "bmp"]
        .iter()
        .find_map(|ext| lookup.get(&format!("{key}.{ext}")).cloned())
}

/// Decodes an image referenced inside an `.atd` definition (stripping a
/// leading `"textures\\"` / `"models\\"` / `"graphics\\"` prefix if present)
/// from `archive`.
fn decode_atd_image(
    path: &str,
    lookup: &HashMap<String, String>,
    archive: &mut AdatArchive,
) -> Option<LoadedTexture> {
    let norm = path.replace('/', "\\");
    let trimmed = norm.trim_start_matches('\\');
    let mut candidates = vec![trimmed.to_lowercase()];
    for prefix in ["textures\\", "models\\", "graphics\\"] {
        if trimmed.len() >= prefix.len() && trimmed[..prefix.len()].eq_ignore_ascii_case(prefix) {
            candidates.push(trimmed[prefix.len()..].to_lowercase());
        }
    }
    let resolved = candidates.iter().find_map(|c| {
        lookup.get(c).cloned().or_else(|| {
            let stem = c.rsplit_once('.').map(|(b, _)| b).unwrap_or(c);
            ["tga", "png", "bmp"]
                .iter()
                .find_map(|ext| lookup.get(&format!("{stem}.{ext}")).cloned())
        })
    })?;
    let format = image_format_for(&resolved)?;
    let bytes = archive.extract(&resolved).ok()?;
    decode_texture(&bytes, format).ok()
}

/// Evaluates an `.atd` procedural/animated texture (`animation`, `interform`,
/// or `whitenoise`) into a static frame-0 [`LoadedTexture`].
pub fn evaluate_atd_texture(
    atd: &AtdFile,
    lookup: &HashMap<String, String>,
    archive: &mut AdatArchive,
) -> Option<LoadedTexture> {
    let kind = atd.get("type")?.to_lowercase();
    let target_w = atd.get("width").and_then(|s| s.parse::<u32>().ok());
    let target_h = atd.get("height").and_then(|s| s.parse::<u32>().ok());

    match kind.as_str() {
        "animation" => {
            let bitmaps: Vec<_> = atd.sections_named("bitmap").collect();
            if bitmaps.is_empty() {
                return None;
            }
            let frames: Vec<_> = atd.sections_named("frame").collect();
            let first_frame = frames.first().copied();
            let bm_idx = first_frame
                .and_then(|f| f.get("bitmap"))
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0)
                .min(bitmaps.len() - 1);
            let file = bitmaps[bm_idx].get("file")?;
            let mut img = decode_atd_image(file, lookup, archive)?;

            // If frame 0 has `wait < 0`, Anachronox chains consecutive overlay
            // sub-patch frames (`x`, `y`) onto the base canvas until the first
            // frame with `wait >= 0` (e.g. `boots1.atd` blits open eye patches
            // `boots_1a.png`/`boots_1b.png` onto `boots_body.png`).
            let first_wait = first_frame
                .and_then(|f| f.get("wait"))
                .and_then(|s| s.parse::<f32>().ok())
                .unwrap_or(0.0);
            if first_wait < 0.0 && frames.len() > 1 {
                for f in frames.iter().skip(1) {
                    let f_bm = f
                        .get("bitmap")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0)
                        .min(bitmaps.len() - 1);
                    let px = f.get("x").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
                    let py = f.get("y").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
                    if let Some(pfile) = bitmaps[f_bm].get("file") {
                        if let Some(patch) = decode_atd_image(pfile, lookup, archive) {
                            for row in 0..patch.height {
                                let dy = py + row;
                                if dy >= img.height {
                                    break;
                                }
                                for col in 0..patch.width {
                                    let dx = px + col;
                                    if dx >= img.width {
                                        break;
                                    }
                                    let src = ((row * patch.width + col) * 4) as usize;
                                    let dst = ((dy * img.width + dx) * 4) as usize;
                                    img.rgba[dst..dst + 4]
                                        .copy_from_slice(&patch.rgba[src..src + 4]);
                                }
                            }
                        }
                    }
                    let w = f
                        .get("wait")
                        .and_then(|s| s.parse::<f32>().ok())
                        .unwrap_or(0.0);
                    if w >= 0.0 {
                        break;
                    }
                }
                return Some(img);
            }

            // If frame 0 specifies an (x, y) sub-rectangle crop with target dimensions, apply it.
            let crop_x = first_frame
                .and_then(|f| f.get("x"))
                .and_then(|s| s.parse::<u32>().ok());
            let crop_y = first_frame
                .and_then(|f| f.get("y"))
                .and_then(|s| s.parse::<u32>().ok());
            if let (Some(cx), Some(cy), Some(tw), Some(th)) = (crop_x, crop_y, target_w, target_h) {
                if tw > 0 && th > 0 && cx + tw <= img.width && cy + th <= img.height {
                    let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
                    for row in 0..th {
                        let start = (((cy + row) * img.width + cx) * 4) as usize;
                        rgba.extend_from_slice(&img.rgba[start..start + (tw * 4) as usize]);
                    }
                    return Some(LoadedTexture {
                        width: tw,
                        height: th,
                        rgba,
                    });
                }
            }
            Some(img)
        }
        "interform" => {
            let mother = decode_atd_image(atd.get("mother")?, lookup, archive)?;
            let father = decode_atd_image(atd.get("father")?, lookup, archive)?;
            let palette = decode_atd_image(atd.get("palette")?, lookup, archive)?;
            let w = target_w.unwrap_or(mother.width).max(1);
            let h = target_h.unwrap_or(mother.height).max(1);
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                let my = (y * mother.height / h).min(mother.height - 1);
                let fy = (y * father.height / h).min(father.height - 1);
                for x in 0..w {
                    let mx = (x * mother.width / w).min(mother.width - 1);
                    let fx = (x * father.width / w).min(father.width - 1);
                    let m_off = ((my * mother.width + mx) * 4) as usize;
                    let f_off = ((fy * father.width + fx) * 4) as usize;
                    let m_lum = mother.rgba[m_off] as u32;
                    let f_lum = father.rgba[f_off] as u32;
                    let idx = ((m_lum + f_lum) / 2).min(255);
                    let px = (idx * palette.width / 256).min(palette.width - 1);
                    let p_off = (px * 4) as usize;
                    let dst = ((y * w + x) * 4) as usize;
                    rgba[dst..dst + 4].copy_from_slice(&palette.rgba[p_off..p_off + 4]);
                }
            }
            Some(LoadedTexture {
                width: w,
                height: h,
                rgba,
            })
        }
        "whitenoise" => {
            let w = target_w.unwrap_or(64).max(1);
            let h = target_h.unwrap_or(64).max(1);
            let mut state = 0x1234_5678u32;
            let mut rgba = vec![255u8; (w * h * 4) as usize];
            for px in rgba.as_chunks_mut::<4>().0 {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = (state >> 24) as u8;
                px[0] = v;
                px[1] = v;
                px[2] = v;
                px[3] = 255;
            }
            Some(LoadedTexture {
                width: w,
                height: h,
                rgba,
            })
        }
        _ => None,
    }
}

/// A 6-face Quake II / Anachronox cubemap skybox loaded from `GRAPHICS.dat`
/// (`sky\<name>{rt,lf,bk,ft,up,dn}.{tga,png,bmp}`).
#[derive(Debug, Clone)]
pub struct Skybox {
    /// Ordered `[rt (+X), lf (-X), bk (+Y), ft (-Y), up (+Z), dn (-Z)]`
    /// matching Quake II `gl_warp.c`'s `st_to_vec` face order.
    pub faces: [LoadedTexture; 6],
    pub name: String,
}

/// Loads the map's 6-face cubemap skybox from `GRAPHICS.dat` using the
/// `worldspawn` entity's `"sky"` key (e.g. `"blue4"` ->
/// `sky\blue4{rt,lf,bk,ft,up,dn}.tga`). Returns `None` if the map has no
/// `"sky"` key or any of the 6 faces cannot be resolved/decoded.
pub fn load_skybox_for_bsp(bsp: &BspFile, graphics_archive: &mut AdatArchive) -> Option<Skybox> {
    let sky_name = parse_entities(&bsp.entities)
        .into_iter()
        .find(|e| {
            e.get("classname")
                .is_some_and(|c| c.eq_ignore_ascii_case("worldspawn"))
        })
        .and_then(|e| e.get("sky").cloned())?;
    if sky_name.is_empty() {
        return None;
    }

    let lookup = texture_lookup(graphics_archive.entries().iter().map(|e| e.name.as_str()));
    let suffixes = ["rt", "lf", "bk", "ft", "up", "dn"];
    let mut loaded = Vec::with_capacity(6);
    for suf in suffixes {
        let key_prefix = format!("sky\\{}{suf}", sky_name.to_lowercase());
        let resolved = ["tga", "png", "bmp"]
            .iter()
            .find_map(|ext| lookup.get(&format!("{key_prefix}.{ext}")).cloned())?;
        let fmt = image_format_for(&resolved)?;
        let bytes = graphics_archive.extract(&resolved).ok()?;
        let tex = decode_texture(&bytes, fmt).ok()?;
        loaded.push(tex);
    }
    let faces: [LoadedTexture; 6] = loaded.try_into().ok()?;
    Some(Skybox {
        faces,
        name: sky_name,
    })
}

/// Loads and decodes every real texture referenced by `bsp`'s `texinfo`
/// lump out of a live `TEXTURES.dat` archive, keyed by the exact
/// `texinfo.texture` string (not the resolved file name) so
/// [`build_textured_mesh`] can look textures up directly. Tries static
/// `.tga`/`.png`/`.bmp` first, then falls back to evaluating `.atd`
/// animated/procedural texture definitions (`anox-atd`). Names that still
/// don't resolve or fail to decode are silently omitted; callers treat an
/// absent key as "no texture, fall back to flat lighting only".
pub fn load_textures_for_bsp(
    bsp: &BspFile,
    archive: &mut AdatArchive,
) -> HashMap<String, LoadedTexture> {
    let lookup = texture_lookup(archive.entries().iter().map(|e| e.name.as_str()));

    let mut unique_names: Vec<&str> = bsp.texinfo.iter().map(|t| t.texture.as_str()).collect();
    unique_names.sort_unstable();
    unique_names.dedup();

    let mut out = HashMap::new();
    for name in unique_names {
        if let Some(resolved) = resolve_texture_name(name, &lookup) {
            if let Some(format) = image_format_for(&resolved) {
                if let Ok(bytes) = archive.extract(&resolved) {
                    if let Ok(tex) = decode_texture(&bytes, format) {
                        out.insert(name.to_string(), tex);
                        continue;
                    }
                }
            }
        }
        // Fallback: check for a procedural/animated `.atd` texture definition.
        let atd_key = format!("{}.atd", name.replace('/', "\\").to_lowercase());
        if let Some(atd_entry) = lookup.get(&atd_key).cloned() {
            if let Ok(bytes) = archive.extract(&atd_entry) {
                let text = String::from_utf8_lossy(&bytes);
                if let Ok(atd) = AtdFile::parse(&text) {
                    if let Some(tex) = evaluate_atd_texture(&atd, &lookup, archive) {
                        out.insert(name.to_string(), tex);
                    }
                }
            }
        }
    }
    out
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct TexturedVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub lm_uv: [f32; 2],
    pub lighting: f32,
}

impl TexturedVertex {
    const ATTRIBS: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x2, 3 => Float32];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TexturedVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

/// One contiguous run of `indices` sharing a single texture (or no
/// texture - `None` - for faces whose name didn't resolve/decode) and
/// surface opacity (`1.0` for opaque/alpha-cutout, `0.33` for `SURF_TRANS33`,
/// `0.66` for `SURF_TRANS66`).
#[derive(Clone)]
pub struct DrawGroup {
    pub texture: Option<String>,
    pub alpha: f32,
    pub index_start: u32,
    pub index_count: u32,
}

/// Draw batches for one dynamic door submodel (`func_door` or
/// `func_door_rotating`), sharing [`TexturedMesh::vertices`],
/// [`TexturedMesh::indices`], and [`TexturedMesh::lightmap`] with the map so
/// it can be drawn with its own live per-frame `Mat4` transform without
/// rebuilding buffers or lightmap atlases.
#[derive(Clone)]
pub struct DoorMesh {
    pub model_idx: usize,
    pub groups: Vec<DrawGroup>,
}

pub struct TexturedMesh {
    pub vertices: Vec<TexturedVertex>,
    pub indices: Vec<u32>,
    pub groups: Vec<DrawGroup>,
    /// Shelf-packed RGBA8 lightmap atlas sampled via [`TexturedVertex::lm_uv`].
    /// Contains a reserved 2x2 opaque white block at `(0, 0)` for unlit faces.
    pub lightmap: LoadedTexture,
    /// `(face_index, index_start, index_count)` for every static BSP face
    /// contributing triangles to `indices` - empty for meshes that aren't
    /// built from a `BspFile` (e.g. `.md2`/`.ctc` model meshes), since
    /// there's no per-face PVS culling to do for those. Used by the live
    /// interactive viewer (`examples/interactive.rs`) to filter which
    /// index ranges to draw each frame based on [`anox_bsp::Pvs`].
    pub face_ranges: Vec<(usize, u32, u32)>,
    /// Dynamic door submodels (`func_door` / `func_door_rotating`), separated
    /// from `groups`/`face_ranges` so each door can slide or rotate with its
    /// own transform while sharing the map's baked lightmap atlas.
    pub doors: Vec<DoorMesh>,
    /// Dynamic train submodels (`func_train`, Milestone 29), separated the
    /// same way as `doors` so each train can travel between `path_corner`
    /// stops with its own transform. Callers pass combined
    /// `(model_idx, Mat4)` transforms (doors + trains) to the
    /// `render_with_doors` family.
    pub trains: Vec<DoorMesh>,
}

/// Packs all lightmapped faces in `face_indices` into a single shelf-packed
/// RGBA8 atlas with a 1-texel replicated border around every face lightmap
/// (preventing bilinear bleed across neighboring blocks) and a 2x2 white
/// fallback block at `(0, 0)` for unlit faces.
///
/// Returns `(atlas_texture, placements)` where `placements[face_index]` gives
/// the interior `(x, y)` origin of that face's lightmap inside the atlas.
fn pack_lightmap_atlas(
    bsp: &BspFile,
    face_indices: &[usize],
) -> (LoadedTexture, HashMap<usize, (u32, u32)>) {
    let mut entries: Vec<(usize, u32, u32, Vec<u8>)> = Vec::new();
    let mut total_padded_area: u64 = 4; // 2x2 white fallback block at (0, 0)
    let mut max_pw: u32 = 2;

    for &fi in face_indices {
        if let Some(lm) = bsp.face_lightmap(fi) {
            let pw = lm.width + 2;
            let ph = lm.height + 2;
            total_padded_area += (pw as u64) * (ph as u64);
            max_pw = max_pw.max(pw);
            entries.push((fi, lm.width, lm.height, lm.composite_rgb()));
        }
    }

    if entries.is_empty() {
        return (
            LoadedTexture {
                width: 2,
                height: 2,
                rgba: vec![255u8; 2 * 2 * 4],
            },
            HashMap::new(),
        );
    }

    // Taller blocks first for tight shelf packing.
    entries.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.cmp(&b.0))
    });

    let target_side = ((total_padded_area as f64 * 1.35).sqrt().ceil() as u32).max(max_pw + 2);
    let atlas_w = target_side.next_power_of_two().clamp(256, 4096);

    let mut placements: HashMap<usize, (u32, u32)> = HashMap::with_capacity(entries.len());
    let mut packed_boxes: Vec<(u32, u32, u32, u32, &[u8])> = Vec::with_capacity(entries.len());

    // Reserve (0..2, 0..2) for the opaque white fallback block.
    let mut cursor_x = 2u32;
    let mut cursor_y = 0u32;
    let mut shelf_h = 2u32;

    for &(fi, w, h, ref rgb) in &entries {
        let pw = w + 2;
        let ph = h + 2;
        if cursor_x + pw > atlas_w {
            cursor_y += shelf_h;
            cursor_x = 0;
            shelf_h = 0;
        }
        placements.insert(fi, (cursor_x + 1, cursor_y + 1));
        packed_boxes.push((cursor_x, cursor_y, w, h, rgb.as_slice()));
        cursor_x += pw;
        shelf_h = shelf_h.max(ph);
    }

    let atlas_h = (cursor_y + shelf_h).next_power_of_two().max(4);
    let mut rgba = vec![0u8; (atlas_w as usize) * (atlas_h as usize) * 4];

    let mut set_px = |x: u32, y: u32, r: u8, g: u8, b: u8| {
        let off = ((y * atlas_w + x) * 4) as usize;
        rgba[off] = r;
        rgba[off + 1] = g;
        rgba[off + 2] = b;
        rgba[off + 3] = 255;
    };

    // Populate the 2x2 white fallback block at (0..2, 0..2).
    for y in 0..2 {
        for x in 0..2 {
            set_px(x, y, 255, 255, 255);
        }
    }

    // Blit each face lightmap + 1-texel clamped border ring.
    for (ox, oy, w, h, rgb) in packed_boxes {
        for py in 0..(h + 2) {
            let sy = py.saturating_sub(1).min(h - 1);
            for px in 0..(w + 2) {
                let sx = px.saturating_sub(1).min(w - 1);
                let src = ((sy * w + sx) * 3) as usize;
                set_px(ox + px, oy + py, rgb[src], rgb[src + 1], rgb[src + 2]);
            }
        }
    }

    (
        LoadedTexture {
            width: atlas_w,
            height: atlas_h,
            rgba,
        },
        placements,
    )
}

/// Builds a textured, lightmapped mesh from the BSP's static worldspawn faces
/// (`bsp.world_face_range()`), skipping non-visual `SURF_NODRAW`/`SURF_SKY`
/// surfaces and entity brush submodels (like `trigger_changelevel`), and
/// grouping into per-texture draw batches.
///
/// Diffuse UVs follow the standard Quake-family formula: `s = dot(pos,
/// vecs[0].xyz) + vecs[0].w`, `t = dot(pos, vecs[1].xyz) + vecs[1].w`, divided
/// by the decoded texture's width/height. Lightmapped faces sample their real
/// baked RGB lightmap from [`TexturedMesh::lightmap`] with `lighting = 1.0`;
/// unlit faces sample the atlas's reserved white block at `(0, 0)` and fall
/// back to directional per-vertex lighting.
pub fn build_textured_mesh(
    bsp: &BspFile,
    textures: &HashMap<String, LoadedTexture>,
) -> TexturedMesh {
    let light_dir = LIGHT_DIR.normalize();
    let mut vertices = Vec::new();
    // Group by `(texture_name, alpha_bucket)` where alpha_bucket is 100 (opaque),
    // 66 (`SURF_TRANS66`), or 33 (`SURF_TRANS33`).
    let mut group_order: Vec<(Option<String>, u8)> = Vec::new();
    let mut group_indices: HashMap<(Option<String>, u8), Vec<u32>> = HashMap::new();
    // Per-group-local (face_index, local_index_start, local_index_count),
    // converted to global offsets into the final flattened `indices` once
    // every group's start position is known (see the final flattening loop
    // below). This is what lets the live interactive viewer filter draw
    // calls down to one BSP face's worth of indices for PVS culling.
    type GroupKey = (Option<String>, u8);
    let mut group_face_ranges: HashMap<GroupKey, Vec<(usize, u32, u32)>> = HashMap::new();

    // `(face_index, offset, slot)` where `slot == None` means static world /
    // `func_wall`, `Some(Door(di))` belongs to `door_defs[di]`, and
    // `Some(Train(ti))` belongs to `train_defs[ti]`.
    #[derive(Clone, Copy)]
    enum AnimatedSlot {
        Door(usize),
        Train(usize),
    }
    let door_defs = parse_doors(bsp);
    let train_defs = parse_trains(bsp);
    let mut visible_face_entries: Vec<(usize, Vec3, Option<AnimatedSlot>)> = Vec::new();
    let mut push_model_faces =
        |range: std::ops::Range<usize>, offset: Vec3, door_slot: Option<AnimatedSlot>| {
            for fi in range {
                let face = &bsp.faces[fi];
                if face.num_edges < 3 || face.texinfo < 0 {
                    continue;
                }
                let ti = &bsp.texinfo[face.texinfo as usize];
                if (ti.flags & (anox_bsp::SURF_NODRAW | anox_bsp::SURF_SKY)) != 0 {
                    continue;
                }
                visible_face_entries.push((fi, offset, door_slot));
            }
        };
    push_model_faces(bsp.world_face_range(), Vec3::ZERO, None);
    for (model_idx, offset) in visible_brush_submodels(bsp) {
        let m = &bsp.models[model_idx];
        let start = m.first_face as usize;
        let end = (start + m.num_faces as usize).min(bsp.faces.len());
        push_model_faces(start..end, offset, None);
    }
    for (di, door) in door_defs.iter().enumerate() {
        let m = &bsp.models[door.model_idx];
        let start = m.first_face as usize;
        let end = (start + m.num_faces as usize).min(bsp.faces.len());
        push_model_faces(start..end, door.base_offset, Some(AnimatedSlot::Door(di)));
    }
    for (ti, train) in train_defs.iter().enumerate() {
        let m = &bsp.models[train.model_idx];
        let start = m.first_face as usize;
        let end = (start + m.num_faces as usize).min(bsp.faces.len());
        push_model_faces(start..end, train.base_offset, Some(AnimatedSlot::Train(ti)));
    }

    let visible_faces: Vec<usize> = visible_face_entries.iter().map(|&(fi, _, _)| fi).collect();
    let (lightmap, lm_placements) = pack_lightmap_atlas(bsp, &visible_faces);
    let atlas_w = lightmap.width as f32;
    let atlas_h = lightmap.height as f32;
    let white_lm_uv = [1.0 / atlas_w, 1.0 / atlas_h];

    let mut door_group_orders: Vec<Vec<GroupKey>> = vec![Vec::new(); door_defs.len()];
    let mut door_group_indices: Vec<HashMap<GroupKey, Vec<u32>>> =
        vec![HashMap::new(); door_defs.len()];
    let mut train_group_orders: Vec<Vec<GroupKey>> = vec![Vec::new(); train_defs.len()];
    let mut train_group_indices: Vec<HashMap<GroupKey, Vec<u32>>> =
        vec![HashMap::new(); train_defs.len()];

    for (face_index, offset, door_slot) in visible_face_entries {
        let face = &bsp.faces[face_index];
        let plane = &bsp.planes[face.plane_num as usize];
        let mut normal = Vec3::new(plane.normal.x, plane.normal.y, plane.normal.z);
        if face.side != 0 {
            normal = -normal;
        }

        let n = face.num_edges as usize;
        let texinfo = &bsp.texinfo[face.texinfo as usize];
        let resolved_tex = textures.get(&texinfo.texture);
        let alpha_bucket: u8 = if (texinfo.flags & anox_bsp::SURF_TRANS33) != 0 {
            33
        } else if (texinfo.flags & anox_bsp::SURF_TRANS66) != 0 {
            66
        } else {
            100
        };
        let key: (Option<String>, u8) =
            (resolved_tex.map(|_| texinfo.texture.clone()), alpha_bucket);
        let (tex_w, tex_h) = resolved_tex
            .map(|t| (t.width as f32, t.height as f32))
            .unwrap_or((1.0, 1.0));

        let mut loop_positions = Vec::with_capacity(n);
        for i in 0..n {
            let se = bsp.surf_edges[face.first_edge as usize + i];
            let vi = if se >= 0 {
                bsp.edges[se as usize].v[0]
            } else {
                bsp.edges[(-se) as usize].v[1]
            };
            let v = bsp.vertices[vi as usize];
            loop_positions.push(Vec3::new(v.x, v.y, v.z));
        }

        let face_lm = lm_placements
            .get(&face_index)
            .and_then(|&origin| bsp.face_lightmap(face_index).map(|lm| (origin, lm)));
        let fallback_intensity =
            (AMBIENT + (1.0 - AMBIENT) * normal.dot(light_dir).max(0.0)).min(1.0);
        let lighting = if face_lm.is_some() {
            1.0
        } else {
            fallback_intensity
        };

        let base_index = vertices.len() as u32;
        for p in &loop_positions {
            // Compute diffuse UVs and lightmap texel coords from the brush's
            // untranslated BSP coordinates (matching qrad/qbsp), then translate
            // the emitted vertex into world space by `offset`.
            let vecs = texinfo.vecs;
            let raw_s = p.x * vecs[0][0] + p.y * vecs[0][1] + p.z * vecs[0][2] + vecs[0][3];
            let raw_t = p.x * vecs[1][0] + p.y * vecs[1][1] + p.z * vecs[1][2] + vecs[1][3];
            let uv = if resolved_tex.is_some() {
                [raw_s / tex_w, raw_t / tex_h]
            } else {
                [0.0, 0.0]
            };
            let lm_uv = match face_lm {
                Some(((ox, oy), lm)) => {
                    let [lu, lv] = lm.texel_coords(raw_s, raw_t);
                    [(ox as f32 + lu) / atlas_w, (oy as f32 + lv) / atlas_h]
                }
                None => white_lm_uv,
            };
            vertices.push(TexturedVertex {
                position: (*p + offset).to_array(),
                uv,
                lm_uv,
                lighting,
            });
        }

        match door_slot {
            Some(AnimatedSlot::Door(di)) => {
                let idx_vec = door_group_indices[di]
                    .entry(key.clone())
                    .or_insert_with(|| {
                        door_group_orders[di].push(key.clone());
                        Vec::new()
                    });
                for i in 1..n - 1 {
                    idx_vec.push(base_index);
                    idx_vec.push(base_index + i as u32);
                    idx_vec.push(base_index + i as u32 + 1);
                }
            }
            Some(AnimatedSlot::Train(ti)) => {
                let idx_vec = train_group_indices[ti]
                    .entry(key.clone())
                    .or_insert_with(|| {
                        train_group_orders[ti].push(key.clone());
                        Vec::new()
                    });
                for i in 1..n - 1 {
                    idx_vec.push(base_index);
                    idx_vec.push(base_index + i as u32);
                    idx_vec.push(base_index + i as u32 + 1);
                }
            }
            None => {
                let idx_vec = group_indices.entry(key.clone()).or_insert_with(|| {
                    group_order.push(key.clone());
                    Vec::new()
                });
                let local_start = idx_vec.len() as u32;
                for i in 1..n - 1 {
                    idx_vec.push(base_index);
                    idx_vec.push(base_index + i as u32);
                    idx_vec.push(base_index + i as u32 + 1);
                }
                let local_count = idx_vec.len() as u32 - local_start;
                if local_count > 0 {
                    group_face_ranges.entry(key).or_default().push((
                        face_index,
                        local_start,
                        local_count,
                    ));
                }
            }
        }
    }

    let mut indices = Vec::new();
    let mut groups = Vec::new();
    let mut face_ranges = Vec::new();
    for key in group_order {
        let idxs = &group_indices[&key];
        let start = indices.len() as u32;
        indices.extend_from_slice(idxs);
        let alpha = match key.1 {
            33 => 0.33,
            66 => 0.66,
            _ => 1.0,
        };
        groups.push(DrawGroup {
            texture: key.0.clone(),
            alpha,
            index_start: start,
            index_count: idxs.len() as u32,
        });
        for &(face_index, local_start, local_count) in
            group_face_ranges.get(&key).into_iter().flatten()
        {
            face_ranges.push((face_index, start + local_start, local_count));
        }
    }

    let mut doors = Vec::with_capacity(door_defs.len());
    for (di, door) in door_defs.iter().enumerate() {
        let mut dgroups = Vec::new();
        for key in &door_group_orders[di] {
            let idxs = &door_group_indices[di][key];
            if idxs.is_empty() {
                continue;
            }
            let start = indices.len() as u32;
            indices.extend_from_slice(idxs);
            let alpha = match key.1 {
                33 => 0.33,
                66 => 0.66,
                _ => 1.0,
            };
            dgroups.push(DrawGroup {
                texture: key.0.clone(),
                alpha,
                index_start: start,
                index_count: idxs.len() as u32,
            });
        }
        if !dgroups.is_empty() {
            doors.push(DoorMesh {
                model_idx: door.model_idx,
                groups: dgroups,
            });
        }
    }

    let mut trains = Vec::with_capacity(train_defs.len());
    for (ti, train) in train_defs.iter().enumerate() {
        let mut tgroups = Vec::new();
        for key in &train_group_orders[ti] {
            let idxs = &train_group_indices[ti][key];
            if idxs.is_empty() {
                continue;
            }
            let start = indices.len() as u32;
            indices.extend_from_slice(idxs);
            let alpha = match key.1 {
                33 => 0.33,
                66 => 0.66,
                _ => 1.0,
            };
            tgroups.push(DrawGroup {
                texture: key.0.clone(),
                alpha,
                index_start: start,
                index_count: idxs.len() as u32,
            });
        }
        if !tgroups.is_empty() {
            trains.push(DoorMesh {
                model_idx: train.model_idx,
                groups: tgroups,
            });
        }
    }

    TexturedMesh {
        vertices,
        indices,
        groups,
        lightmap,
        face_ranges,
        doors,
        trains,
    }
}

/// Resolves a `.md2` model's skin reference (e.g. `"healthbox.bmp"`,
/// `"Generator.bmp"`) to the real sibling file sitting next to the model
/// inside the SAME `MODELS.dat` archive entry directory (NOT the
/// `TEXTURES.dat` lookup used for map wall textures - confirmed different
/// by hand: `objects\health_box.md2`'s stored skin name is
/// `"healthbox.bmp"`, but the only matching file on disk is
/// `objects\healthbox.tga` - different extension, and the directory isn't
/// part of the stored skin string at all). The real rule, verified
/// against `health_box`/`generator`/`avalanche`/`biggun_gun.md2` (the
/// latter has two skins, both confirmed): take the model entry's own
/// directory, the skin string's base filename with its extension
/// stripped, and try real extensions in the same priority order as the
/// map-texture rule (`.tga`/`.png`/`.bmp`), case-insensitively.
pub fn resolve_md2_skin_name(
    model_entry_name: &str,
    skin: &str,
    lookup: &HashMap<String, String>,
) -> Option<String> {
    let dir = &model_entry_name[..model_entry_name.rfind('\\').unwrap_or(0)];
    let base = skin.rsplit(['/', '\\']).next().unwrap_or(skin);
    let base_noext = base.rsplit_once('.').map(|(b, _)| b).unwrap_or(base);
    let key_prefix = format!("{dir}\\{base_noext}").to_lowercase();
    ["tga", "png", "bmp"]
        .iter()
        .find_map(|ext| lookup.get(&format!("{key_prefix}.{ext}")).cloned())
}

/// Loads and decodes a `.md2` model's first skin out of a live
/// `MODELS.dat` archive, using [`resolve_md2_skin_name`]. Returns `None`
/// if there's no skin, it doesn't resolve, or it fails to decode.
pub fn load_md2_skin(
    model_entry_name: &str,
    model: &Md2Model,
    archive: &mut AdatArchive,
) -> Option<LoadedTexture> {
    let skin = model.skins.first()?;
    let lookup = texture_lookup(archive.entries().iter().map(|e| e.name.as_str()));
    let resolved = resolve_md2_skin_name(model_entry_name, skin, &lookup)?;
    let format = image_format_for(&resolved)?;
    let bytes = archive.extract(&resolved).ok()?;
    decode_texture(&bytes, format).ok()
}

/// Loads and decodes all resolvable skins referenced by an `.md2` model out of
/// `MODELS.dat`, keyed by skin index (`0..model.skins.len()`). Tries the
/// model's sibling directory first ([`resolve_md2_skin_name`]), then falls back
/// to the shortest matching basename in `MODELS.dat` ([`resolve_ctc_skin_name`]).
pub fn load_md2_skins(
    model_entry_name: &str,
    model: &Md2Model,
    archive: &mut AdatArchive,
) -> HashMap<usize, LoadedTexture> {
    let lookup = texture_lookup(archive.entries().iter().map(|e| e.name.as_str()));
    let mut out = HashMap::new();
    let mut decoded_cache: HashMap<String, LoadedTexture> = HashMap::new();
    for (i, skin) in model.skins.iter().enumerate() {
        let Some(resolved) = resolve_ctc_skin_name(model_entry_name, skin, &lookup) else {
            continue;
        };
        if let Some(cached) = decoded_cache.get(&resolved) {
            out.insert(i, cached.clone());
            continue;
        }
        let Some(format) = image_format_for(&resolved) else {
            continue;
        };
        let Ok(bytes) = archive.extract(&resolved) else {
            continue;
        };
        let Ok(tex) = decode_texture(&bytes, format) else {
            continue;
        };
        decoded_cache.insert(resolved, tex.clone());
        out.insert(i, tex);
    }
    out
}

/// Resolves a `.ctc` model's skin filename (e.g. `"stiletto3.bmp"`,
/// `"Boots1.tga"`) to a real `MODELS.dat` entry. Tries the `.ctc`'s own
/// sibling directory first (same rule as [`resolve_md2_skin_name`]), then
/// falls back to the shortest matching basename anywhere in `MODELS.dat`
/// (needed for models like `grumpos\boots.ctc` whose skins live under
/// `boots\boots1.png` / `boots\boots2.tga`).
pub fn resolve_ctc_skin_name(
    model_entry_name: &str,
    skin: &str,
    lookup: &HashMap<String, String>,
) -> Option<String> {
    if skin.is_empty() {
        return None;
    }
    if let Some(hit) = resolve_md2_skin_name(model_entry_name, skin, lookup) {
        return Some(hit);
    }
    let base = skin.rsplit(['/', '\\']).next().unwrap_or(skin);
    let base_noext = base
        .rsplit_once('.')
        .map(|(b, _)| b)
        .unwrap_or(base)
        .to_lowercase();
    for ext in ["tga", "png", "bmp"] {
        let exact = format!("{base_noext}.{ext}");
        if let Some(hit) = lookup.get(&exact) {
            return Some(hit.clone());
        }
        let suffix = format!("\\{exact}");
        if let Some((_, best)) = lookup
            .iter()
            .filter(|(k, _)| k.ends_with(&suffix))
            .min_by_key(|(k, _)| (k.len(), k.as_str()))
        {
            return Some(best.clone());
        }
    }
    None
}

/// Loads and decodes all resolvable skins referenced by a `.ctc` model out of
/// `MODELS.dat`, keyed by skin index (`0..model.skins.len()`).
pub fn load_ctc_skins(
    model_entry_name: &str,
    model: &CtcModel,
    archive: &mut AdatArchive,
) -> HashMap<usize, LoadedTexture> {
    let lookup = texture_lookup(archive.entries().iter().map(|e| e.name.as_str()));
    let mut out = HashMap::new();
    let mut decoded_cache: HashMap<String, LoadedTexture> = HashMap::new();
    for (i, skin) in model.skins.iter().enumerate() {
        let Some(resolved) = resolve_ctc_skin_name(model_entry_name, skin, &lookup) else {
            continue;
        };
        if let Some(cached) = decoded_cache.get(&resolved) {
            out.insert(i, cached.clone());
            continue;
        }
        let Some(format) = image_format_for(&resolved) else {
            continue;
        };
        let Ok(bytes) = archive.extract(&resolved) else {
            continue;
        };
        let Ok(tex) = decode_texture(&bytes, format) else {
            continue;
        };
        decoded_cache.insert(resolved, tex.clone());
        out.insert(i, tex);
    }
    out
}

/// Builds per-skin-group meshes from a `.ctc` (`SMDL`) model at `frame_index`
/// using linear blend skinning ([`CtcModel::skin_frame`]), falling back to
/// upright bind-pose vertices (`(-x, y, -z)`) if the model has no keyframes or
/// skinning weights.
///
/// Evaluating a real keyframe (e.g. frame `0`) is essential for characters
/// authored with LightWave "exploded" bind poses (such as `grumpos\boots.ctc`,
/// `grumpos\grumpos.ctc`, and `rho\rho.ctc`), where parts like the head or
/// beard are pulled apart in `vertex_block_a` for weight painting and only
/// snap together once skinned. Smooth vertex normals drive directional
/// lighting, falling back to triangle face normals if any normal is zero or
/// non-finite (e.g. `objects\commbaseflare1.ctc`).
pub fn build_ctc_meshes_at_frame(model: &CtcModel, frame_index: usize) -> Vec<(usize, ModelMesh)> {
    let verts = model
        .skin_frame(frame_index)
        .unwrap_or_else(|| ctc_bind_pose_fallback(model));
    build_ctc_meshes_from_verts(model, verts)
}

/// Like [`build_ctc_meshes_at_frame`], but evaluates a pose at normalized
/// time `t` within a named [`anox_ctc::AnimationSeq`], instead of a single
/// absolute keyframe, and optionally blends one facial/lip-sync
/// [`anox_ctc::MorphTarget`] in at `morph_weight`.
///
/// When `morph` is given, this uses
/// [`CtcModel::skin_at_sequence_time_morphed`] (blends the morph onto
/// bind-pose vertices *before* skinning) rather than skinning first and
/// blending the morph onto the result - the latter mixes a bind/rest-space
/// morph target position with already-skinned (differently-transformed
/// per-vertex) world-space output, which is wrong (confirmed in practice:
/// it visibly shot one vertex off into a long spike far from the
/// character's body - see `anox-ctc`'s `skin_at_sequence_time_morphed`
/// docs for the full explanation).
///
/// Falls back to the same upright bind-pose vertices as
/// [`build_ctc_meshes_at_frame`] if the sequence's keyframe range doesn't
/// evaluate (e.g. one of the few known-residual effect-prop sequences - see
/// `anox-ctc`'s module docs).
pub fn build_ctc_meshes_animated(
    model: &CtcModel,
    seq: &anox_ctc::AnimationSeq,
    t: f32,
    morph: Option<(&anox_ctc::MorphTarget, f32)>,
) -> Vec<(usize, ModelMesh)> {
    let verts = match morph {
        Some((morph_target, weight)) => {
            model.skin_at_sequence_time_morphed(seq, t, &[(morph_target, weight)])
        }
        None => model.skin_at_sequence_time(seq, t),
    }
    .unwrap_or_else(|| ctc_bind_pose_fallback(model));
    build_ctc_meshes_from_verts(model, verts)
}

fn ctc_bind_pose_fallback(model: &CtcModel) -> Vec<anox_ctc::CtcVertex> {
    model
        .vertices()
        .into_iter()
        .map(|v| anox_ctc::CtcVertex {
            position: [-v.position[0], v.position[1], -v.position[2]],
            normal: [-v.normal[0], v.normal[1], -v.normal[2]],
        })
        .collect()
}

fn build_ctc_meshes_from_verts(
    model: &CtcModel,
    verts: Vec<anox_ctc::CtcVertex>,
) -> Vec<(usize, ModelMesh)> {
    let light_dir = LIGHT_DIR.normalize();
    let tris = model.triangles();

    let mut per_skin: Vec<(Vec<TexturedVertex>, Vec<u32>)> = (0..model.skins.len().max(1))
        .map(|_| (Vec::new(), Vec::new()))
        .collect();

    for tri in &tris {
        let skin_idx = tri.skin_index.min(per_skin.len() - 1);
        let (out_verts, out_indices) = &mut per_skin[skin_idx];

        let positions: [Vec3; 3] =
            std::array::from_fn(|i| Vec3::from(verts[tri.vertex_indices[i] as usize].position));
        let face_normal = (positions[1] - positions[0])
            .cross(positions[2] - positions[0])
            .normalize_or_zero();

        for (i, position) in positions.iter().enumerate() {
            let raw_n = Vec3::from(verts[tri.vertex_indices[i] as usize].normal);
            let normal = if raw_n.is_finite() && raw_n.length_squared() > 1e-6 {
                raw_n.normalize()
            } else if face_normal.length_squared() > 1e-6 {
                face_normal
            } else {
                Vec3::Z
            };
            let intensity = (AMBIENT + (1.0 - AMBIENT) * normal.dot(light_dir).max(0.0)).min(1.0);
            let uv = tri.uvs[i];
            out_indices.push(out_verts.len() as u32);
            out_verts.push(TexturedVertex {
                position: position.to_array(),
                uv,
                lm_uv: [0.5, 0.5],
                lighting: intensity,
            });
        }
    }

    per_skin
        .into_iter()
        .enumerate()
        .filter(|(_, (_, idx))| !idx.is_empty())
        .map(|(skin_idx, (vertices, indices))| (skin_idx, ModelMesh { vertices, indices }))
        .collect()
}

/// Convenience wrapper for [`build_ctc_meshes_at_frame`] at frame `0`.
pub fn build_ctc_meshes(model: &CtcModel) -> Vec<(usize, ModelMesh)> {
    build_ctc_meshes_at_frame(model, 0)
}

/// Combines a `.ctc` model's per-skin parts into a single [`TexturedMesh`]
/// (with draw groups keyed `"skin_0"`, `"skin_1"`, ...) and a matching
/// texture map, suitable for isolated rendering via
/// [`render_headless_textured`].
pub fn build_ctc_textured_mesh(
    model: &CtcModel,
    skins: &HashMap<usize, LoadedTexture>,
) -> (TexturedMesh, HashMap<String, LoadedTexture>) {
    let parts = build_ctc_meshes(model);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut groups = Vec::new();
    let mut textures = HashMap::new();

    for (skin_idx, part) in parts {
        let base_v = vertices.len() as u32;
        let index_start = indices.len() as u32;
        vertices.extend(part.vertices);
        indices.extend(part.indices.into_iter().map(|i| base_v + i));
        let index_count = indices.len() as u32 - index_start;
        let key = format!("skin_{skin_idx}");
        let texture = if let Some(tex) = skins.get(&skin_idx) {
            textures.insert(key.clone(), tex.clone());
            Some(key)
        } else {
            None
        };
        groups.push(DrawGroup {
            texture,
            alpha: 1.0,
            index_start,
            index_count,
        });
    }

    (
        TexturedMesh {
            vertices,
            indices,
            groups,
            lightmap: LoadedTexture::white_1x1(),
            face_ranges: Vec::new(),
            doors: Vec::new(),
            trains: Vec::new(),
        },
        textures,
    )
}

/// Computes the combined axis-aligned bounding box of a slice of [`ModelMesh`] parts.
pub fn model_parts_bounds(parts: &[(usize, ModelMesh)]) -> (Vec3, Vec3) {
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for (_, mesh) in parts {
        for v in &mesh.vertices {
            let p = Vec3::from(v.position);
            min = min.min(p);
            max = max.max(p);
        }
    }
    (min, max)
}

/// A `.md2` model's single-frame mesh, ready to render with the same
/// Unlike the BSP mesh, there's only ever one texture, so no [`DrawGroup`]
/// subdivision is needed - just one vertex/index buffer pair.
#[derive(Clone)]
pub struct ModelMesh {
    pub vertices: Vec<TexturedVertex>,
    pub indices: Vec<u32>,
}

/// One placed model instance in a BSP scene (e.g. a prop or NPC loaded from
/// `entity.dat` + `MODELS.dat`), ready for [`render_headless_models`].
#[derive(Clone)]
pub struct SceneModel {
    pub mesh: ModelMesh,
    pub texture: LoadedTexture,
    pub transform: Mat4,
    /// Per-instance linear RGBA color multiplier (default `[1.0, 1.0, 1.0, 1.0]`).
    pub tint: [f32; 4],
    /// Per-instance additive lighting bias from the BSP entity `"rgb"` key
    /// (default `[0.0, 0.0, 0.0]`). In Anachronox, entity `"rgb"` adds to
    /// (or with negative values, subtracts from) sampled entity lighting —
    /// e.g. `"0.4 0.4 0.4"` brightens dark props over unlit sky voids,
    /// `"1 1 1"` makes windows/signs fullbright, and `"0 0.7 0.9"` adds cyan
    /// skylight glow.
    pub light_bias: [f32; 3],
}

/// Builds a world-space transform matrix for a Quake II / Anachronox entity
/// placed at `origin`, rotated by `angles_deg = (pitch, yaw, roll)` in degrees,
/// and scaled by `scale`.
///
/// Rotation order matches Quake II's `AngleVectors` (`R_z(yaw) * R_y(pitch) *
/// R_x(roll)`, where yaw rotates around +Z, positive pitch tilts +X toward -Z
/// around +Y, and roll rotates around +X).
pub fn entity_transform(origin: Vec3, angles_deg: Vec3, scale: Vec3) -> Mat4 {
    let rot = Quat::from_rotation_z(angles_deg.y.to_radians())
        * Quat::from_rotation_y(angles_deg.x.to_radians())
        * Quat::from_rotation_x(angles_deg.z.to_radians());
    Mat4::from_scale_rotation_translation(scale, rot, origin)
}

fn parse_vec3_field(s: &str) -> Option<Vec3> {
    let mut parts = s.split_whitespace().map(str::parse::<f32>);
    let x = parts.next()?.ok()?;
    let y = parts.next()?.ok()?;
    let z = parts.next()?.ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(Vec3::new(x, y, z))
}

fn parse_scale_field(s: &str) -> Option<Vec3> {
    let nums: Result<Vec<f32>, _> = s.split_whitespace().map(str::parse::<f32>).collect();
    let nums = nums.ok()?;
    match nums.as_slice() {
        [u] => Some(Vec3::splat(*u)),
        [x, y, z] => Some(Vec3::new(*x, *y, *z)),
        _ => None,
    }
}

fn strip_archive_prefix(path: &str, prefix: &str) -> String {
    let norm = path.replace('/', "\\");
    let trimmed = norm.trim_start_matches('\\');
    if trimmed.len() >= prefix.len() && trimmed[..prefix.len()].eq_ignore_ascii_case(prefix) {
        trimmed[prefix.len()..].to_string()
    } else {
        trimmed.to_string()
    }
}

/// Returns the primary `map`/`clampmap` path for each `skin { ... }` block in
/// the matching `.mda` profile (matching optional `profile_name`, falling back
/// to the first `profile` block). Multi-skin `.md2` characters such as
/// `newface\stiletto\stiletto.mda` (skin 0 = hair, skin 1 = body/face) and
/// `newface\boots\boots.mda` (skin 0 = head/coat, skin 1 = inner shirt) map
/// 1-to-1 by index to `Md2Model::surface_groups()`.
fn find_mda_profile_maps(mda: &MdaFile, profile_name: Option<&str>) -> Vec<Option<String>> {
    let extract_maps = |stmt: &Statement| -> Vec<Option<String>> {
        stmt.body
            .iter()
            .filter(|s| s.name.eq_ignore_ascii_case("skin"))
            .map(|skin| {
                for pass in &skin.body {
                    if !pass.name.eq_ignore_ascii_case("pass") {
                        continue;
                    }
                    for dir in &pass.body {
                        if dir.name.eq_ignore_ascii_case("map")
                            || dir.name.eq_ignore_ascii_case("clampmap")
                        {
                            if let Some(path) = dir.args.first() {
                                return Some(path.clone());
                            }
                        }
                    }
                }
                None
            })
            .collect()
    };

    if let Some(wanted) = profile_name {
        for stmt in &mda.statements {
            if stmt.name.eq_ignore_ascii_case("profile")
                && stmt
                    .args
                    .first()
                    .is_some_and(|a| a.eq_ignore_ascii_case(wanted))
            {
                let maps = extract_maps(stmt);
                if maps.iter().any(Option::is_some) {
                    return maps;
                }
            }
        }
    }
    for stmt in &mda.statements {
        if stmt.name.eq_ignore_ascii_case("profile") {
            let maps = extract_maps(stmt);
            if maps.iter().any(Option::is_some) {
                return maps;
            }
        }
    }
    Vec::new()
}

fn find_mda_profile_map(mda: &MdaFile, profile_name: Option<&str>) -> Option<String> {
    find_mda_profile_maps(mda, profile_name)
        .into_iter()
        .flatten()
        .next()
}

fn resolve_mda_map_texture(
    map_path: &str,
    models_lookup: &HashMap<String, String>,
    models_archive: &mut AdatArchive,
    textures_lookup: &HashMap<String, String>,
    textures_archive: &mut AdatArchive,
) -> Option<LoadedTexture> {
    let try_archive = |rel: &str,
                       lookup: &HashMap<String, String>,
                       archive: &mut AdatArchive|
     -> Option<LoadedTexture> {
        let lower = rel.to_lowercase();
        let resolved = lookup.get(&lower).cloned().or_else(|| {
            let stem = lower.rsplit_once('.').map(|(b, _)| b).unwrap_or(&lower);
            ["tga", "png", "bmp"]
                .iter()
                .find_map(|ext| lookup.get(&format!("{stem}.{ext}")).cloned())
        });
        if let Some(res) = resolved {
            if let Some(fmt) = image_format_for(&res) {
                if let Ok(bytes) = archive.extract(&res) {
                    if let Ok(tex) = decode_texture(&bytes, fmt) {
                        return Some(tex);
                    }
                }
            }
        }
        // Fallback: evaluate `.atd` animated/procedural face/character skins (e.g. `boots1.atd`).
        let stem = lower.rsplit_once('.').map(|(b, _)| b).unwrap_or(&lower);
        let atd_entry = lookup.get(&format!("{stem}.atd")).cloned()?;
        let bytes = archive.extract(&atd_entry).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let atd = AtdFile::parse(&text).ok()?;
        evaluate_atd_texture(&atd, lookup, archive)
    };

    let rel_model = strip_archive_prefix(map_path, "models\\");
    if let Some(tex) = try_archive(&rel_model, models_lookup, models_archive) {
        return Some(tex);
    }
    let rel_tex = strip_archive_prefix(map_path, "textures\\");
    try_archive(&rel_tex, textures_lookup, textures_archive)
}

/// Resolves and decodes all per-skin textures for an `.mda` profile (matching
/// optional `profile`, falling back to the first `profile`), indexed by skin
/// slot (`0..num_skins`). Supports static `.tga`/`.png`/`.bmp` as well as `.atd`
/// animated face skins (e.g. `boots1.atd`, `stiletto_skin.atd`).
pub fn load_mda_skins(
    mda: &MdaFile,
    profile: Option<&str>,
    models_archive: &mut AdatArchive,
    mut textures_archive: Option<&mut AdatArchive>,
) -> Vec<Option<LoadedTexture>> {
    let map_paths = find_mda_profile_maps(mda, profile);
    if map_paths.is_empty() {
        return Vec::new();
    }
    let models_lookup = texture_lookup(models_archive.entries().iter().map(|e| e.name.as_str()));
    let tex_lookup = textures_archive
        .as_deref()
        .map(|ta| texture_lookup(ta.entries().iter().map(|e| e.name.as_str())));

    let try_one = |rel: &str,
                   lookup: &HashMap<String, String>,
                   archive: &mut AdatArchive|
     -> Option<LoadedTexture> {
        let lower = rel.to_lowercase();
        let resolved = lookup.get(&lower).cloned().or_else(|| {
            let stem = lower.rsplit_once('.').map(|(b, _)| b).unwrap_or(&lower);
            ["tga", "png", "bmp"]
                .iter()
                .find_map(|ext| lookup.get(&format!("{stem}.{ext}")).cloned())
        });
        if let Some(res) = resolved {
            if let Some(fmt) = image_format_for(&res) {
                if let Ok(bytes) = archive.extract(&res) {
                    if let Ok(tex) = decode_texture(&bytes, fmt) {
                        return Some(tex);
                    }
                }
            }
        }
        let stem = lower.rsplit_once('.').map(|(b, _)| b).unwrap_or(&lower);
        let atd_entry = lookup.get(&format!("{stem}.atd")).cloned()?;
        let bytes = archive.extract(&atd_entry).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let atd = AtdFile::parse(&text).ok()?;
        evaluate_atd_texture(&atd, lookup, archive)
    };

    map_paths
        .into_iter()
        .map(|opt_path| {
            let map_path = opt_path?;
            let rel_model = strip_archive_prefix(&map_path, "models\\");
            if let Some(tex) = try_one(&rel_model, &models_lookup, models_archive) {
                return Some(tex);
            }
            if let (Some(ta), Some(tl)) = (textures_archive.as_deref_mut(), tex_lookup.as_ref()) {
                let rel_tex = strip_archive_prefix(&map_path, "textures\\");
                return try_one(&rel_tex, tl, ta);
            }
            None
        })
        .collect()
}

/// Resolves and decodes the primary skin texture for an `.mda` file (matching
/// optional `profile`, falling back to the first `profile`, supporting static
/// `.tga`/`.png`/`.bmp` as well as `.atd` animated face skins like `boots1.atd`).
pub fn load_mda_skin(
    mda: &MdaFile,
    profile: Option<&str>,
    models_archive: &mut AdatArchive,
    textures_archive: Option<&mut AdatArchive>,
) -> Option<LoadedTexture> {
    let _ = find_mda_profile_map;
    load_mda_skins(mda, profile, models_archive, textures_archive)
        .into_iter()
        .flatten()
        .next()
}

/// Resolves and loads every renderable `.md2` and `.mda`-backed entity listed
/// in `bsp.entities` using `table` (`MODELS.dat :: entity.dat`), respecting
/// each entity's `origin`, `angle`/`angles`, `scale`, and `rgb` tint.
///
/// Entities whose classname isn't in `table` (e.g. `light`, `target_speaker`,
/// `path_corner`), lack a parseable `origin`, or reference `.ctc`/`.sp2`
/// models not yet supported by the renderer are skipped. Decoded meshes and
/// textures are cached per asset so repeated props decode only once.
pub fn load_map_entities(
    bsp: &BspFile,
    table: &EntityTable,
    models_archive: &mut AdatArchive,
    textures_archive: &mut AdatArchive,
) -> Vec<SceneModel> {
    let models_lookup = texture_lookup(models_archive.entries().iter().map(|e| e.name.as_str()));
    let textures_lookup =
        texture_lookup(textures_archive.entries().iter().map(|e| e.name.as_str()));

    // Per-skin cached meshes and default `.md2` skins.
    type CachedMd2Parts = Vec<(usize, ModelMesh, LoadedTexture)>;
    let mut mesh_cache: HashMap<String, Option<CachedMd2Parts>> = HashMap::new();
    let mut ctc_cache: HashMap<String, Option<Vec<(ModelMesh, LoadedTexture)>>> = HashMap::new();
    let mut profile_tex_cache: HashMap<String, Option<LoadedTexture>> = HashMap::new();

    let entities = parse_entities(&bsp.entities);
    let mut out = Vec::new();

    for ent in &entities {
        let Some(classname) = ent.get("classname") else {
            continue;
        };
        let Some(def) = table.get(classname) else {
            continue;
        };
        let Some(origin) = ent.get("origin").and_then(|s| parse_vec3_field(s)) else {
            continue;
        };

        let angles = if let Some(s) = ent.get("angles") {
            parse_vec3_field(s).unwrap_or(Vec3::ZERO)
        } else if let Some(s) = ent.get("angle") {
            Vec3::new(0.0, s.trim().parse::<f32>().unwrap_or(0.0), 0.0)
        } else {
            Vec3::ZERO
        };

        let def_scale = Vec3::from(def.scale);
        let ent_scale = ent
            .get("scale")
            .and_then(|s| parse_scale_field(s))
            .unwrap_or(Vec3::ONE);
        let scale = def_scale * ent_scale;

        let light_bias = if let Some(rgb) = ent.get("rgb").and_then(|s| parse_vec3_field(s)) {
            [rgb.x, rgb.y, rgb.z]
        } else {
            [0.0, 0.0, 0.0]
        };
        let tint = [1.0, 1.0, 1.0, 1.0];

        let (_, profile) = def.model_and_profile();
        let archive_rel = def.archive_model_path();
        let ext = archive_rel.rsplit('.').next().unwrap_or("").to_lowercase();

        let (md2_rel, mda_profile_maps) = if ext == "md2" {
            (archive_rel, Vec::new())
        } else if ext == "ctc" {
            let ctc_key = archive_rel.to_lowercase();
            let cached_parts = ctc_cache.entry(ctc_key.clone()).or_insert_with(|| {
                let entry_name = models_lookup.get(&ctc_key)?.clone();
                let bytes = models_archive.extract(&entry_name).ok()?;
                let model = CtcModel::parse(&bytes).ok()?;
                let parts = build_ctc_meshes(&model);
                if parts.is_empty() {
                    return None;
                }
                let mut skins = HashMap::new();
                for (i, skin_name) in model.skins.iter().enumerate() {
                    if let Some(resolved) =
                        resolve_ctc_skin_name(&entry_name, skin_name, &models_lookup)
                    {
                        if let Some(fmt) = image_format_for(&resolved) {
                            if let Ok(tex_bytes) = models_archive.extract(&resolved) {
                                if let Ok(tex) = decode_texture(&tex_bytes, fmt) {
                                    skins.insert(i, tex);
                                }
                            }
                        }
                    }
                }
                let out_parts = parts
                    .into_iter()
                    .map(|(skin_idx, mesh)| {
                        let tex = skins
                            .get(&skin_idx)
                            .cloned()
                            .unwrap_or_else(LoadedTexture::white_1x1);
                        (mesh, tex)
                    })
                    .collect();
                Some(out_parts)
            });
            if let Some(parts) = cached_parts.clone() {
                let transform = entity_transform(origin, angles, scale);
                for (mesh, texture) in parts {
                    out.push(SceneModel {
                        mesh,
                        texture,
                        transform,
                        tint,
                        light_bias,
                    });
                }
            }
            continue;
        } else if ext == "mda" {
            let Some(mda_entry) = models_lookup.get(&archive_rel.to_lowercase()).cloned() else {
                continue;
            };
            let Ok(mda_bytes) = models_archive.extract(&mda_entry) else {
                continue;
            };
            let Ok(mda_text) = std::str::from_utf8(&mda_bytes) else {
                continue;
            };
            let Ok(mda) = MdaFile::parse(mda_text) else {
                continue;
            };
            let Some(base) = mda.basemodel.as_deref() else {
                continue;
            };
            let base_rel = strip_archive_prefix(base, "models\\");
            let profile_maps = find_mda_profile_maps(&mda, profile);
            (base_rel, profile_maps)
        } else {
            continue;
        };

        let md2_key = md2_rel.to_lowercase();
        let cached = mesh_cache.entry(md2_key.clone()).or_insert_with(|| {
            let entry_name = models_lookup.get(&md2_key)?.clone();
            let bytes = models_archive.extract(&entry_name).ok()?;
            let model = Md2Model::parse(&bytes).ok()?;
            if model.frames.is_empty() || model.triangles.is_empty() {
                return None;
            }
            let parts = build_model_meshes(&model, 0);
            if parts.is_empty() {
                return None;
            }
            let mut decoded_skins: HashMap<String, LoadedTexture> = HashMap::new();
            let out_parts = parts
                .into_iter()
                .map(|(skin_idx, mesh)| {
                    let skin = model
                        .skins
                        .get(skin_idx)
                        .or_else(|| model.skins.first())
                        .and_then(|s| resolve_ctc_skin_name(&entry_name, s, &models_lookup))
                        .and_then(|resolved| {
                            if let Some(c) = decoded_skins.get(&resolved) {
                                return Some(c.clone());
                            }
                            let fmt = image_format_for(&resolved)?;
                            let tex_bytes = models_archive.extract(&resolved).ok()?;
                            let tex = decode_texture(&tex_bytes, fmt).ok()?;
                            decoded_skins.insert(resolved, tex.clone());
                            Some(tex)
                        })
                        .unwrap_or_else(LoadedTexture::white_1x1);
                    (skin_idx, mesh, skin)
                })
                .collect();
            Some(out_parts)
        });

        let Some(parts) = cached.clone() else {
            continue;
        };
        let transform = entity_transform(origin, angles, scale);

        for (skin_idx, mesh, default_skin) in parts {
            // If an `.mda` profile specifies per-skin maps, match by `skin_idx`
            // (falling back to slot 0 if the `.mda` provides a single shared skin,
            // e.g. `newface\rictus\rictus.mda`).
            let mda_map = mda_profile_maps
                .get(skin_idx)
                .and_then(|m| m.as_deref())
                .or_else(|| {
                    if mda_profile_maps.len() == 1 {
                        mda_profile_maps[0].as_deref()
                    } else {
                        None
                    }
                });
            let texture = if let Some(map_path) = mda_map {
                let pkey = map_path.to_lowercase();
                let ptex = profile_tex_cache.entry(pkey).or_insert_with(|| {
                    resolve_mda_map_texture(
                        map_path,
                        &models_lookup,
                        models_archive,
                        &textures_lookup,
                        textures_archive,
                    )
                });
                ptex.clone().unwrap_or(default_skin)
            } else {
                default_skin
            };
            out.push(SceneModel {
                mesh,
                texture,
                transform,
                tint,
                light_bias,
            });
        }
    }

    out
}

/// Builds one [`ModelMesh`] per v15 skin [`anox_md2::SurfaceGroup`] from
/// caller-supplied frame vertex positions, using exact floating-point `glcmds`
/// UVs (avoiding coarse `i16` `texcoords` quantization on small `skinwidth`/
/// `skinheight` models such as `stiletto.md2`).
fn build_model_meshes_from_positions(
    model: &Md2Model,
    positions: &[[f32; 3]],
    light_dir: Vec3,
    ambient: f32,
) -> Vec<(usize, ModelMesh)> {
    let groups = model.surface_groups();
    let mut out = Vec::with_capacity(groups.len());
    for group in groups {
        if group.triangles.is_empty() {
            continue;
        }
        let mut vertices = Vec::with_capacity(group.triangles.len() * 3);
        let mut indices = Vec::with_capacity(group.triangles.len() * 3);
        for tri in &group.triangles {
            let tri_pos: [Vec3; 3] = std::array::from_fn(|i| {
                Vec3::from(positions[tri.corners[i].vertex_index as usize])
            });
            let normal = (tri_pos[1] - tri_pos[0])
                .cross(tri_pos[2] - tri_pos[0])
                .normalize_or_zero();
            let intensity = (ambient + (1.0 - ambient) * normal.dot(light_dir).max(0.0)).min(1.0);
            for (i, position) in tri_pos.iter().enumerate() {
                indices.push(vertices.len() as u32);
                vertices.push(TexturedVertex {
                    position: position.to_array(),
                    uv: tri.corners[i].uv,
                    lm_uv: [0.5, 0.5],
                    lighting: intensity,
                });
            }
        }
        out.push((group.skin_index, ModelMesh { vertices, indices }));
    }
    out
}

/// Builds per-skin-group meshes (`Vec<(skin_index, ModelMesh)>`) from one frame
/// of an `.md2` model using [`Md2Model::surface_groups`].
pub fn build_model_meshes(model: &Md2Model, frame_index: usize) -> Vec<(usize, ModelMesh)> {
    let frame = &model.frames[frame_index.min(model.frames.len().saturating_sub(1))];
    let positions: Vec<[f32; 3]> = frame.vertices.iter().map(|v| v.position).collect();
    build_model_meshes_from_positions(model, &positions, LIGHT_DIR.normalize(), AMBIENT)
}

/// Builds per-skin-group meshes (`Vec<(skin_index, ModelMesh)>`) from frame
/// `frame_index` of an `.md2` model after applying `.mda` `$MRPH` facial/lip-sync
/// morphs transformed through `$BONE`'s per-frame `HEAD` coordinate frame.
pub fn build_model_meshes_with_mda_morphs(
    model: &Md2Model,
    mda: &MdaFile,
    frame_index: usize,
    morphs: &[(&str, f32)],
) -> Vec<(usize, ModelMesh)> {
    let frame = &model.frames[frame_index.min(model.frames.len().saturating_sub(1))];
    let mut positions: Vec<[f32; 3]> = frame.vertices.iter().map(|v| v.position).collect();
    for &(tag, weight) in morphs {
        let _ = mda.apply_morph(frame_index, tag, weight, &mut positions);
    }
    build_model_meshes_from_positions(
        model,
        &positions,
        Vec3::new(0.4, 0.7, 0.9).normalize(),
        0.35,
    )
}

/// Computes the local-to-parent rigid transform [`Mat4`] aligning `child`'s
/// `child_tag` (e.g. `"glue_a"`) onto `parent`'s `parent_tag` (e.g. `"Weap_A"`).
/// Multiply by the parent's world transform (`parent_world * attach_local`) to
/// place the child model in world space. Returns `None` if either tag is missing
/// or degenerate on its respective frame.
pub fn tag_attach_mat4(
    parent: &Md2Model,
    parent_frame: usize,
    parent_tag: &str,
    child: &Md2Model,
    child_frame: usize,
    child_tag: &str,
) -> Option<Mat4> {
    let p_frame = parent.tag_frame(parent_frame, parent_tag)?;
    let c_frame = child.tag_frame(child_frame, child_tag)?;
    Some(Mat4::from_cols_array_2d(&TagFrame::attach_transform(
        p_frame, c_frame,
    )))
}

/// Builds a flat-shaded mesh from one frame of a `.md2` model. Each
/// triangle gets its own 3 vertices (not shared across triangles) so a
/// per-triangle face normal (from the cross product of its two edges,
/// since `.md2` - unlike the BSP's `PLANES` lump - has no separate plane
/// data to read a normal from) can be baked per-vertex the same way
/// [`build_mesh`]/[`build_textured_mesh`] bake lighting from the BSP's
/// plane normals. UVs come from `texcoords`, stored in texel units in the
/// real format - divided by `skinwidth`/`skinheight` to normalize.
pub fn build_model_mesh(model: &Md2Model, frame_index: usize) -> ModelMesh {
    let light_dir = LIGHT_DIR.normalize();
    let frame = &model.frames[frame_index];
    let (skinw, skinh) = (
        model.header.skinwidth as f32,
        model.header.skinheight as f32,
    );

    let mut vertices = Vec::with_capacity(model.triangles.len() * 3);
    let mut indices = Vec::with_capacity(model.triangles.len() * 3);

    for tri in &model.triangles {
        let positions: [Vec3; 3] = std::array::from_fn(|i| {
            Vec3::from(frame.vertices[tri.vertex_indices[i] as usize].position)
        });
        let normal = (positions[1] - positions[0])
            .cross(positions[2] - positions[0])
            .normalize_or_zero();
        let intensity = (AMBIENT + (1.0 - AMBIENT) * normal.dot(light_dir).max(0.0)).min(1.0);

        for (i, position) in positions.iter().enumerate() {
            let tc = model.texcoords[tri.st_indices[i] as usize];
            let uv = [tc.s as f32 / skinw, tc.t as f32 / skinh];
            indices.push(vertices.len() as u32);
            vertices.push(TexturedVertex {
                position: position.to_array(),
                uv,
                lm_uv: [0.5, 0.5],
                lighting: intensity,
            });
        }
    }

    ModelMesh { vertices, indices }
}

/// Builds a [`ModelMesh`] from frame `frame_index` of an `.md2` model after
/// applying one or more `.mda` `$MRPH` facial/lip-sync morphs (`(tag, weight)`)
/// transformed through `$BONE`'s per-frame `HEAD` coordinate frame.
pub fn build_model_mesh_with_mda_morphs(
    model: &Md2Model,
    mda: &MdaFile,
    frame_index: usize,
    morphs: &[(&str, f32)],
) -> ModelMesh {
    let frame = &model.frames[frame_index.min(model.frames.len().saturating_sub(1))];
    let mut positions: Vec<[f32; 3]> = frame.vertices.iter().map(|v| v.position).collect();
    for &(tag, weight) in morphs {
        let _ = mda.apply_morph(frame_index, tag, weight, &mut positions);
    }

    let light_dir = Vec3::new(0.4, 0.7, 0.9).normalize();
    const AMBIENT: f32 = 0.35;
    let (skinw, skinh) = (
        model.header.skinwidth as f32,
        model.header.skinheight as f32,
    );

    let mut vertices = Vec::with_capacity(model.triangles.len() * 3);
    let mut indices = Vec::with_capacity(model.triangles.len() * 3);

    for tri in &model.triangles {
        let tri_pos: [Vec3; 3] =
            std::array::from_fn(|i| Vec3::from(positions[tri.vertex_indices[i] as usize]));
        let normal = (tri_pos[1] - tri_pos[0])
            .cross(tri_pos[2] - tri_pos[0])
            .normalize_or_zero();
        let intensity = (AMBIENT + (1.0 - AMBIENT) * normal.dot(light_dir).max(0.0)).min(1.0);

        for (i, position) in tri_pos.iter().enumerate() {
            let tc = model.texcoords[tri.st_indices[i] as usize];
            let uv = [tc.s as f32 / skinw, tc.t as f32 / skinh];
            indices.push(vertices.len() as u32);
            vertices.push(TexturedVertex {
                position: position.to_array(),
                uv,
                lm_uv: [0.5, 0.5],
                lighting: intensity,
            });
        }
    }

    ModelMesh { vertices, indices }
}

/// The world-space bounding box of the BSP's worldspawn model
/// (`models[0]`, per the `IBSP` convention - the first model always covers
/// the whole static level geometry).
pub fn bounding_box(bsp: &BspFile) -> (Vec3, Vec3) {
    let model = &bsp.models[0];
    (
        Vec3::new(model.mins.x, model.mins.y, model.mins.z),
        Vec3::new(model.maxs.x, model.maxs.y, model.maxs.z),
    )
}

/// Builds a view-projection matrix for a camera placed outside the given
/// bounding box, looking at its center along a fixed diagonal. Quake-family
/// coordinates are Z-up.
pub fn camera_view_proj(min: Vec3, max: Vec3, aspect: f32) -> Mat4 {
    let center = (min + max) * 0.5;
    let size = (max - min).length().max(1.0);
    let dir = Vec3::new(1.0, 1.0, 0.6).normalize();
    let eye = center + dir * size * 1.5;
    let view = Mat4::look_at_rh(eye, center, Vec3::Z);
    let znear = (size * 0.01).max(0.1);
    let zfar = size * 4.0;
    let proj = Mat4::perspective_rh(60f32.to_radians(), aspect, znear, zfar);
    proj * view
}

/// Translates a model so its own lowest point (minimum local Z across its
/// mesh) sits exactly at `origin`'s height, rather than placing its raw
/// mesh pivot there directly.
///
/// This matters because an entity's `"origin"` in the ENTITIES lump is a
/// floor-contact point (confirmed on `zordos.bsp`'s `info_player_start`),
/// but an `.md2`'s own local vertex coordinates are **not** guaranteed to
/// treat local `(0,0,0)` as "resting on the floor" — e.g. `objects\
/// health_box.md2`'s first frame has local Z entirely in `-33.5..-25.3`,
/// i.e. its mesh pivot sits *above* the box, not at its base. Placing it
/// with a bare `Mat4::from_translation(origin)` puts the entire box
/// underground, invisible behind the floor's depth buffer - confirmed by
/// rendering both ways and comparing (the un-adjusted placement produced a
/// scene pixel-identical to one with no model at all; this adjustment is
/// what first made it visible).
pub fn place_on_floor(model_mesh: &ModelMesh, origin: Vec3) -> Mat4 {
    let mut min_z = f32::MAX;
    for v in &model_mesh.vertices {
        min_z = min_z.min(v.position[2]);
    }
    Mat4::from_translation(origin - Vec3::new(0.0, 0.0, min_z))
}

/// Searches for a point near `target` that's genuinely open space (not
/// embedded in solid BSP geometry), suitable as a camera eye position for
/// viewing something placed at `target` from a short distance away.
///
/// A naive fixed offset (e.g. `target + Vec3::new(60.0, 60.0, 150.0)`) can
/// easily land *inside* nearby wall/ceiling brushes depending on the local
/// room shape - confirmed in practice: that exact offset, tried first,
/// produced a camera embedded in a wall (a screen-filling blurry close-up
/// of a single texture, not a room view). This instead walks the BSP tree
/// via [`anox_bsp::BspFile::leaf_at`] to check both the candidate eye
/// point and a few points sampled along the line back to `target` are in
/// non-solid leaves, trying several directions/distances and returning the
/// first one that clears both checks. Returns `None` if nothing in the
/// tried candidate set works (e.g. `target` is in a very cramped space) -
/// callers should fall back to a less reliable fixed offset in that case.
///
/// `min_distance` biases the search toward candidates at least that far
/// from `target` before falling back to closer ones - callers framing a
/// larger object should pass a larger minimum (e.g. proportional to the
/// object's own bounding-box diagonal), or the nearest open spot found
/// may end up uncomfortably close to (or inside) a big object. Confirmed
/// in practice: the same vantage point that nicely frames a small prop
/// put the camera almost inside a much larger one.
pub fn find_vantage(bsp: &BspFile, target: Vec3, min_distance: f32) -> Option<Vec3> {
    let to_bspvec = |v: Vec3| anox_bsp::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    };
    let is_open = |p: Vec3| bsp.leaf_at(to_bspvec(p)).contents & anox_bsp::CONTENTS_SOLID == 0;

    if !is_open(target) {
        return None;
    }

    const DIRS: [(f32, f32, f32); 10] = [
        (1.0, 0.0, 0.3),
        (-1.0, 0.0, 0.3),
        (0.0, 1.0, 0.3),
        (0.0, -1.0, 0.3),
        (1.0, 1.0, 0.3),
        (1.0, -1.0, 0.3),
        (-1.0, 1.0, 0.3),
        (-1.0, -1.0, 0.3),
        (0.0, 0.0, 1.0),
        (0.0, 0.0, -1.0),
    ];
    const DISTANCES: [f32; 6] = [24.0, 32.0, 48.0, 64.0, 96.0, 128.0];

    let try_candidates = |dists: &[f32]| -> Option<Vec3> {
        for (dx, dy, dz) in DIRS {
            let dir = Vec3::new(dx, dy, dz).normalize();
            for &dist in dists {
                let eye = target + dir * dist;
                if !is_open(eye) {
                    continue;
                }
                let path_clear = [0.25, 0.5, 0.75]
                    .iter()
                    .all(|&t| is_open(eye.lerp(target, t)));
                if path_clear {
                    return Some(eye);
                }
            }
        }
        None
    };

    // Exhaust every direction at acceptable (>= min_distance) distances
    // first, and only fall back to closer ones if nothing anywhere clears
    // both checks - distance preference must win over direction order, or
    // the closest open spot in the *first* direction tried wins regardless
    // of how close it is (confirmed in practice: an earlier per-direction
    // version did exactly that, undermining the whole size-based bias).
    let (far_enough, too_close): (Vec<f32>, Vec<f32>) =
        DISTANCES.iter().partition(|&&d| d >= min_distance);
    try_candidates(&far_enough).or_else(|| try_candidates(&too_close))
}

/// An RGBA8 frame read back from the GPU.
pub struct RenderedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RenderedImage {
    /// The actual stored byte value of the clear color, read back from the
    /// top-left corner pixel. Not hardcoded: `wgpu::Color`'s clear value is
    /// specified in linear space, and `Rgba8UnormSrgb`'s store path applies
    /// an sRGB gamma encode before the bytes land in the texture, so the
    /// on-disk byte value isn't a naive `×255` of the `wgpu::Color` fields.
    /// Sampling the actual background pixel sidesteps needing to replicate
    /// that curve by hand. Assumes the top-left corner is never covered by
    /// geometry, true for this crate's outside-looking-in camera framing.
    pub fn background_sample(&self) -> [u8; 4] {
        self.rgba[0..4].try_into().unwrap()
    }

    /// Fraction of pixels whose RGBA value differs from `bg` - a cheap
    /// "did anything actually get rasterized" check.
    pub fn non_background_fraction(&self, bg: [u8; 4]) -> f32 {
        let total = self.rgba.len() / 4;
        if total == 0 {
            return 0.0;
        }
        let diff = self
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| **px != bg)
            .count();
        diff as f32 / total as f32
    }
}

const SHADER_SRC: &str = include_str!("shader.wgsl");
pub const BACKGROUND: wgpu::Color = wgpu::Color {
    r: 0.05,
    g: 0.05,
    b: 0.2,
    a: 1.0,
};

/// Renders `mesh` with `view_proj` into an off-screen `width`x`height`
/// RGBA8 target using a headless (windowless) wgpu device, and reads the
/// result back to the CPU. Panics if no usable wgpu adapter/device can be
/// created - use [`try_render_headless`] to handle that case instead (e.g.
/// in a test that should skip rather than fail on a GPU-less/misconfigured
/// machine).
pub fn render_headless(mesh: &Mesh, view_proj: Mat4, width: u32, height: u32) -> RenderedImage {
    try_render_headless(mesh, view_proj, width, height).expect("headless wgpu render failed")
}

/// Same as [`render_headless`], but returns an error message instead of
/// panicking if no usable wgpu adapter/device is found.
pub fn try_render_headless(
    mesh: &Mesh,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_async(mesh, view_proj, width, height))
}

/// Requests a headless (windowless) high-performance wgpu adapter +
/// device, shared by both the flat and textured render paths.
async fn create_headless_device() -> Result<(wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::default();
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .await
        .ok_or("no suitable wgpu adapter found")?;

    adapter
        .request_device(&wgpu::DeviceDescriptor::default(), None)
        .await
        .map_err(|e| format!("failed to create wgpu device: {e}"))
}

/// Allocates the off-screen color (`Rgba8UnormSrgb`) + depth
/// (`Depth32Float`) render targets shared by both render paths.
fn create_offscreen_targets(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureView) {
    let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let color_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("color target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: color_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());

    let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

    (color_texture, color_view, depth_view)
}

/// Copies `color_texture` back to the CPU as tightly-packed RGBA8 rows,
/// stripping wgpu's required `COPY_BYTES_PER_ROW_ALIGNMENT` (256-byte)
/// row padding. Submits `encoder`'s recorded commands as part of this call.
async fn read_back_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: wgpu::CommandEncoder,
    color_texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    let mut encoder = encoder;
    let bytes_per_pixel = 4u32;
    let unpadded_bytes_per_row = width * bytes_per_pixel;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;

    let output_buffer_size = (padded_bytes_per_row * height) as wgpu::BufferAddress;
    let output_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("output"),
        size: output_buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    encoder.copy_texture_to_buffer(
        wgpu::ImageCopyTexture {
            texture: color_texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::ImageCopyBuffer {
            buffer: &output_buffer,
            layout: wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(padded_bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );

    queue.submit(Some(encoder.finish()));

    let buffer_slice = output_buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
        tx.send(result).unwrap();
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|e| format!("map_async callback channel closed: {e}"))?
        .map_err(|e| format!("failed to map output buffer: {e}"))?;

    let data = buffer_slice.get_mapped_range();
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height {
        let start = (row * padded_bytes_per_row) as usize;
        let end = start + unpadded_bytes_per_row as usize;
        rgba.extend_from_slice(&data[start..end]);
    }
    drop(data);
    output_buffer.unmap();

    Ok(RenderedImage {
        width,
        height,
        rgba,
    })
}

async fn render_headless_async(
    mesh: &Mesh,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    let (device, queue) = create_headless_device().await?;
    let (color_texture, color_view, depth_view) = create_offscreen_targets(&device, width, height);
    let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;

    use wgpu::util::DeviceExt;
    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("vertices"),
        contents: bytemuck::cast_slice(&mesh.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("indices"),
        contents: bytemuck::cast_slice(&mesh.indices),
        usage: wgpu::BufferUsages::INDEX,
    });

    let uniform_data = view_proj.to_cols_array_2d();
    let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("uniforms"),
        contents: bytemuck::cast_slice(&[uniform_data]),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bgl"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bg"),
        layout: &bind_group_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform_buffer.as_entire_binding(),
        }],
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER_SRC.into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("pipeline layout"),
        bind_group_layouts: &[&bind_group_layout],
        push_constant_ranges: &[],
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[Vertex::layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            // No culling for v1: many BSP faces only have a correctly
            // oriented front side relative to interior viewpoints, and
            // this milestone's camera sits outside the level looking in -
            // culling would risk an empty-looking frame for reasons
            // unrelated to whether the geometry itself is correct.
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(BACKGROUND),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.set_vertex_buffer(0, vertex_buffer.slice(..));
        pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
    }

    read_back_rgba(&device, &queue, encoder, &color_texture, width, height).await
}

/// Same as [`render_headless_textured`], but returns an error message
/// instead of panicking if no usable wgpu adapter/device is found.
pub fn try_render_headless_textured(
    mesh: &TexturedMesh,
    textures: &HashMap<String, LoadedTexture>,
    view_proj: Mat4,
    width: u32,
    height: u32,
    fog: Option<FogParams>,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_textured_async(
        mesh, textures, view_proj, width, height, fog,
    ))
}

/// Renders a [`TexturedMesh`] (see [`build_textured_mesh`]) into an
/// off-screen RGBA8 target, sampling each [`DrawGroup`]'s real texture
/// (or an implicit 1x1 white placeholder for untextured groups) and
/// modulating by the mesh's baked per-vertex lighting. Panics if no
/// usable wgpu adapter/device can be created - use
/// [`try_render_headless_textured`] to handle that case instead.
pub fn render_headless_textured(
    mesh: &TexturedMesh,
    textures: &HashMap<String, LoadedTexture>,
    view_proj: Mat4,
    width: u32,
    height: u32,
    fog: Option<FogParams>,
) -> RenderedImage {
    try_render_headless_textured(mesh, textures, view_proj, width, height, fog)
        .expect("headless textured wgpu render failed")
}

const TEXTURED_SHADER_SRC: &str = include_str!("textured_shader.wgsl");

/// The bind group layouts, sampler, and pipeline shared by every textured
/// draw in this crate (map geometry and `.md2` models alike - both use
/// [`TexturedVertex`] and the same shader). Building this once and
/// issuing multiple draw calls (each with its own uniform/texture bind
/// groups) is what lets [`render_headless_scene_async`] draw a map and a
/// model into the same pass.
struct TexturedPipeline {
    uniform_bgl: wgpu::BindGroupLayout,
    texture_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    lm_sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
    translucent_pipeline: wgpu::RenderPipeline,
    skybox_pipeline: wgpu::RenderPipeline,
}

/// `cull_opaque`: whether the main opaque/alpha-cutout pipeline culls back
/// faces. `false` (every `render_headless*` call site) for the
/// outside-looking-in establishing-shot camera used there, where many BSP
/// faces only have a correctly-oriented front side relative to interior
/// viewpoints and culling risks an empty-looking frame for reasons
/// unrelated to whether the geometry itself is correct. `true`
/// ([`LiveRenderer`], an actual interior fly-through camera) - confirmed
/// safe by enabling it and visually checking several real interior
/// viewpoints for holes (none found; see `screenshots/10-*`), using the
/// same `front_face: Cw` convention already confirmed correct for
/// `translucent_pipeline` below (Quake II BSP `surf_edges` wind clockwise
/// when viewed from the front/`+normal` side).
fn build_textured_pipeline(
    device: &wgpu::Device,
    color_format: wgpu::TextureFormat,
    cull_opaque: bool,
) -> TexturedPipeline {
    let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("uniform + lightmap bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let texture_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("texture bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("texture sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let lm_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("lightmap sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("textured shader"),
        source: wgpu::ShaderSource::Wgsl(TEXTURED_SHADER_SRC.into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("textured pipeline layout"),
        bind_group_layouts: &[&uniform_bgl, &texture_bgl],
        push_constant_ranges: &[],
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("textured pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[TexturedVertex::layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Cw,
            cull_mode: cull_opaque.then_some(wgpu::Face::Back),
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    let translucent_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("translucent pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[TexturedVertex::layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_translucent",
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            // Quake II BSP surf_edges wind clockwise when viewed from the front
            // (+normal) side; culling back faces on translucent brushes avoids
            // double-blending both sides of a glass pane.
            front_face: wgpu::FrontFace::Cw,
            cull_mode: Some(wgpu::Face::Back),
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    let skybox_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("skybox pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: "vs_main",
            buffers: &[TexturedVertex::layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::Always,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    TexturedPipeline {
        uniform_bgl,
        texture_bgl,
        sampler,
        lm_sampler,
        pipeline,
        translucent_pipeline,
        skybox_pipeline,
    }
}

/// Builds 6 quads (36 vertices, 6 per face) for a unit skybox cube matching
/// Quake II's `gl_warp.c` `st_to_vec` face order (`[rt, lf, bk, ft, up, dn]`).
fn build_skybox_vertices(half_extent: f32) -> Vec<TexturedVertex> {
    // Quake II st_to_vec[axis] maps (s, t, 1) -> (x, y, z):
    //   0 rt: (+1, -s, +t)
    //   1 lf: (-1, +s, +t)
    //   2 bk: (+s, +1, +t)
    //   3 ft: (-s, -1, +t)
    //   4 up: (-t, -s, +1)
    //   5 dn: (+t, -s, -1)
    let make_pt = |face: usize, s: f32, t: f32| -> [f32; 3] {
        let p = match face {
            0 => [1.0, -s, t],
            1 => [-1.0, s, t],
            2 => [s, 1.0, t],
            3 => [-s, -1.0, t],
            4 => [-t, -s, 1.0],
            _ => [t, -s, -1.0],
        };
        [p[0] * half_extent, p[1] * half_extent, p[2] * half_extent]
    };

    let mut verts = Vec::with_capacity(36);
    for face in 0..6 {
        let corners = [
            (-1.0f32, 1.0f32, [0.0f32, 0.0f32]),
            (1.0, 1.0, [1.0, 0.0]),
            (1.0, -1.0, [1.0, 1.0]),
            (-1.0, -1.0, [0.0, 1.0]),
        ];
        for idx in [0usize, 1, 2, 0, 2, 3] {
            let (s, t, uv) = corners[idx];
            verts.push(TexturedVertex {
                position: make_pt(face, s, t),
                uv,
                lm_uv: [0.5, 0.5],
                lighting: 1.0,
            });
        }
    }
    verts
}

fn upload_buffer<T: Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    data: &[T],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let bytes = bytemuck::cast_slice(data);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len().max(4) as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if !bytes.is_empty() {
        queue.write_buffer(&buffer, 0, bytes);
    }
    buffer
}

/// Exponential-squared fog parameters (retail `gl_fog <intensity> <r> <g> <b>`;
/// see `anox-game`'s console cvar wiring). `density <= 0` disables fog.
/// Applied by the textured pipeline only (skybox, flat-shaded, particle,
/// and UI passes stay unfogged, matching the retail GL fog toggles).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogParams {
    pub density: f32,
    pub color: [f32; 3],
}

impl FogParams {
    /// Uniform packing: `[density, r, g, b]` (all-zero when disabled).
    pub fn uniform(&self) -> [f32; 4] {
        if self.density <= 0.0 || !self.density.is_finite() {
            [0.0; 4]
        } else {
            [self.density, self.color[0], self.color[1], self.color[2]]
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ObjectUniforms {
    view_proj: [[f32; 4]; 4],
    tint: [f32; 4],
    light_bias: [f32; 4],
    fog: [f32; 4],
}

#[allow(clippy::too_many_arguments)]
fn make_object_bind_group_with_lm(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tp: &TexturedPipeline,
    mvp: Mat4,
    tint: [f32; 4],
    light_bias: [f32; 3],
    lm_view: &wgpu::TextureView,
    fog: [f32; 4],
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let uniforms = ObjectUniforms {
        view_proj: mvp.to_cols_array_2d(),
        tint,
        light_bias: [light_bias[0], light_bias[1], light_bias[2], 0.0],
        fog,
    };
    let buffer = upload_buffer(
        device,
        queue,
        "uniforms",
        &[uniforms],
        wgpu::BufferUsages::UNIFORM,
    );
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("object bg"),
        layout: &tp.uniform_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(lm_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&tp.lm_sampler),
            },
        ],
    });
    (buffer, bind_group)
}

async fn render_headless_textured_async(
    mesh: &TexturedMesh,
    textures: &HashMap<String, LoadedTexture>,
    view_proj: Mat4,
    width: u32,
    height: u32,
    fog: Option<FogParams>,
) -> Result<RenderedImage, String> {
    render_headless_models_async(
        mesh,
        textures,
        &[],
        None,
        &[],
        &[],
        &[],
        view_proj,
        width,
        height,
        fog,
        true,
        false,
    )
    .await
}

/// Same as [`render_headless_models`], but returns an error message instead of
/// panicking if no usable wgpu adapter/device is found.
pub fn try_render_headless_models(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_models_async(
        map_mesh,
        map_textures,
        models,
        None,
        &[],
        &[],
        &[],
        view_proj,
        width,
        height,
        None,
        true,
        false,
    ))
}

/// Renders the lightmapped BSP map together with any number of [`SceneModel`]
/// instances (props, NPCs, pickups) into a single off-screen RGBA8 frame.
pub fn render_headless_models(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> RenderedImage {
    try_render_headless_models(map_mesh, map_textures, models, view_proj, width, height)
        .expect("headless multi-model scene wgpu render failed")
}

/// Same as [`render_headless_models_with_sky`], returning an error instead of
/// panicking if no usable wgpu adapter/device is found.
#[allow(clippy::too_many_arguments)]
pub fn try_render_headless_models_with_sky(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_models_async(
        map_mesh,
        map_textures,
        models,
        skybox,
        &[],
        &[],
        &[],
        view_proj,
        width,
        height,
        None,
        true,
        false,
    ))
}

/// Renders the lightmapped BSP map, optional 6-face cubemap [`Skybox`]
/// centered at the camera `eye`, and any number of [`SceneModel`] instances
/// into a single off-screen RGBA8 frame.
#[allow(clippy::too_many_arguments)]
pub fn render_headless_models_with_sky(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> RenderedImage {
    try_render_headless_models_with_sky(
        map_mesh,
        map_textures,
        models,
        skybox,
        view_proj,
        width,
        height,
    )
    .expect("headless multi-model skybox scene wgpu render failed")
}

/// Same as [`render_headless_models_with_sky_and_doors`], returning an error
/// instead of panicking if no usable wgpu adapter/device is found.
#[allow(clippy::too_many_arguments)]
pub fn try_render_headless_models_with_sky_and_doors(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_models_async(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        &[],
        &[],
        view_proj,
        width,
        height,
        None,
        true,
        false,
    ))
}

/// Renders the lightmapped BSP map, optional [`Skybox`], [`SceneModel`]
/// instances, and dynamic door submodels (`map_mesh.doors`) transformed by
/// `door_transforms` (`(model_idx, delta_transform)` — any door omitted from
/// `door_transforms` renders closed at `Mat4::IDENTITY`).
#[allow(clippy::too_many_arguments)]
pub fn render_headless_models_with_sky_and_doors(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> RenderedImage {
    try_render_headless_models_with_sky_and_doors(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        view_proj,
        width,
        height,
    )
    .expect("headless multi-model skybox+doors scene wgpu render failed")
}

/// One billboarded particle quad vertex (`position`, `uv`, linear RGBA `color`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ParticleVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

impl ParticleVertex {
    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 20,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

/// One GPU-ready batch of particle billboards sharing a sprite texture and
/// blend mode (additive `GL_SRC_ALPHA, GL_ONE` vs. alpha `GL_SRC_ALPHA,
/// GL_ONE_MINUS_SRC_ALPHA`).
#[derive(Debug, Clone)]
pub struct ParticleBatch {
    pub vertices: Vec<ParticleVertex>,
    pub texture: LoadedTexture,
    pub additive: bool,
}

/// Generates a 64×64 radial soft-glow RGBA8 sprite used when an `.apd`
/// generator omits `gentexture` (matching Anachronox's default soft glow).
pub fn default_particle_texture() -> LoadedTexture {
    const SIZE: u32 = 64;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let half = (SIZE as f32 - 1.0) * 0.5;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = (x as f32 - half) / half;
            let dy = (y as f32 - half) / half;
            let r = (dx * dx + dy * dy).sqrt().min(1.0);
            let glow = (1.0 - r).powf(2.2);
            let v = (glow * 255.0).round().clamp(0.0, 255.0) as u8;
            let off = ((y * SIZE + x) * 4) as usize;
            rgba[off] = 255;
            rgba[off + 1] = 255;
            rgba[off + 2] = 255;
            rgba[off + 3] = v;
        }
    }
    LoadedTexture {
        width: SIZE,
        height: SIZE,
        rgba,
    }
}

/// Resolves an `.apd` sprite texture name (e.g. `"burst_03.png"`) inside
/// `PARTICLES.dat` (case-insensitive exact match, falling back to shortest
/// matching basename, then [`default_particle_texture`]).
pub fn load_particle_texture(
    particles_archive: Option<&mut AdatArchive>,
    texture_name: Option<&str>,
) -> LoadedTexture {
    let (Some(archive), Some(raw_name)) = (particles_archive, texture_name) else {
        return default_particle_texture();
    };
    let wanted = raw_name.replace('/', "\\").to_ascii_lowercase();
    let wanted_base = wanted.rsplit('\\').next().unwrap_or(&wanted);

    let entry_name = archive
        .entries()
        .iter()
        .find(|e| e.name.to_ascii_lowercase() == wanted)
        .or_else(|| {
            archive
                .entries()
                .iter()
                .filter(|e| {
                    let lc = e.name.to_ascii_lowercase();
                    lc.rsplit('\\').next().unwrap_or(&lc) == wanted_base
                })
                .min_by_key(|e| e.name.len())
        })
        .map(|e| e.name.clone());

    let Some(entry_name) = entry_name else {
        return default_particle_texture();
    };
    let Ok(bytes) = archive.extract(&entry_name) else {
        return default_particle_texture();
    };
    let fmt = if entry_name.to_ascii_lowercase().ends_with(".tga") {
        image::ImageFormat::Tga
    } else if entry_name.to_ascii_lowercase().ends_with(".bmp") {
        image::ImageFormat::Bmp
    } else {
        image::ImageFormat::Png
    };
    decode_texture(&bytes, fmt).unwrap_or_else(|_| default_particle_texture())
}

/// Converts simulated [`ParticleInstance`]s into textured billboard
/// [`ParticleBatch`]es oriented to the camera basis `(cam_eye, cam_right,
/// cam_up)` (with alpha-blended particles sorted back-to-front).
pub fn build_particle_batches(
    particles: &[ParticleInstance],
    mut particles_archive: Option<&mut AdatArchive>,
    cam_eye: Vec3,
    cam_right: Vec3,
    cam_up: Vec3,
) -> Vec<ParticleBatch> {
    if particles.is_empty() {
        return Vec::new();
    }

    // Group indices by `(additive, texture_name_key)` so alpha-blended batches
    // draw first (sorted back-to-front) followed by additive glow batches.
    let mut grouped: HashMap<(bool, Option<String>), Vec<usize>> = HashMap::new();
    for (i, p) in particles.iter().enumerate() {
        grouped
            .entry((p.additive, p.texture.clone()))
            .or_default()
            .push(i);
    }

    let mut keys: Vec<(bool, Option<String>)> = grouped.keys().cloned().collect();
    keys.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut tex_cache: HashMap<Option<String>, LoadedTexture> = HashMap::new();
    let mut batches = Vec::with_capacity(keys.len());

    for key in keys {
        let mut indices = grouped.remove(&key).unwrap_or_default();
        if !key.0 {
            // Sort alpha-blended particles back-to-front relative to camera eye.
            indices.sort_by(|&a, &b| {
                let da = (Vec3::from(particles[a].position) - cam_eye).length_squared();
                let db = (Vec3::from(particles[b].position) - cam_eye).length_squared();
                db.total_cmp(&da)
            });
        }

        let texture = tex_cache
            .entry(key.1.clone())
            .or_insert_with(|| {
                load_particle_texture(particles_archive.as_deref_mut(), key.1.as_deref())
            })
            .clone();

        let mut vertices = Vec::with_capacity(indices.len() * 6);
        for idx in indices {
            let p = &particles[idx];
            let pos = Vec3::from(p.position);
            let (base_r, base_u) = match p.normal_mode {
                NormalMode::Up => (Vec3::X, Vec3::Y),
                NormalMode::Dir => {
                    let vel = Vec3::from(p.velocity);
                    if vel.length_squared() > 1e-4 {
                        let axis = vel.normalize();
                        let to_cam = (cam_eye - pos).normalize_or_zero();
                        let side = axis.cross(to_cam).normalize_or_zero();
                        if side.length_squared() > 1e-4 {
                            (side, axis)
                        } else {
                            (cam_right, cam_up)
                        }
                    } else {
                        (cam_right, cam_up)
                    }
                }
                NormalMode::Screen | NormalMode::Other(_) => (cam_right, cam_up),
            };

            let (s, c) = p.rotation_rad.sin_cos();
            let right = (base_r * c + base_u * s) * p.radius;
            let up = (-base_r * s + base_u * c) * p.radius;

            let [s1, t1, s2, t2] = p.uv_rect;
            let c0 = (pos - right - up).to_array();
            let c1 = (pos + right - up).to_array();
            let c2 = (pos + right + up).to_array();
            let c3 = (pos - right + up).to_array();

            // Convert sRGB color channels to linear so blending into our
            // `Rgba8UnormSrgb` render target reproduces vibrant Anachronox hues.
            let lin = [
                p.color[0].powf(2.2),
                p.color[1].powf(2.2),
                p.color[2].powf(2.2),
                p.color[3],
            ];
            let v0 = ParticleVertex {
                position: c0,
                uv: [s1, t2],
                color: lin,
            };
            let v1 = ParticleVertex {
                position: c1,
                uv: [s2, t2],
                color: lin,
            };
            let v2 = ParticleVertex {
                position: c2,
                uv: [s2, t1],
                color: lin,
            };
            let v3 = ParticleVertex {
                position: c3,
                uv: [s1, t1],
                color: lin,
            };
            vertices.extend_from_slice(&[v0, v1, v2, v0, v2, v3]);
        }

        batches.push(ParticleBatch {
            vertices,
            texture,
            additive: key.0,
        });
    }

    batches
}

/// Same as [`render_headless_models_with_sky_doors_and_particles`], returning
/// an error instead of panicking if no usable wgpu adapter/device is found.
#[allow(clippy::too_many_arguments)]
pub fn try_render_headless_models_with_sky_doors_and_particles(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_models_async(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        particles,
        &[],
        view_proj,
        width,
        height,
        None,
        true,
        false,
    ))
}

/// Decodes a ZSoft `.pcx` image (via `anox-gfx`) into a [`LoadedTexture`],
/// optionally making one 8-bit palette index transparent (e.g. `Some(255)` for
/// Quake II / Anachronox bitmap font sheets and HUD icons).
pub fn decode_pcx_texture(
    bytes: &[u8],
    transparent_key: Option<u8>,
) -> Result<LoadedTexture, String> {
    let img = PcxImage::parse(bytes).map_err(|e| format!("PCX decode failed: {e}"))?;
    let rgba = match transparent_key {
        Some(idx) => img.to_rgba8_color_key(idx),
        None => img.to_rgba8(),
    };
    Ok(LoadedTexture {
        width: img.width,
        height: img.height,
        rgba,
    })
}

/// One screen-space 2D UI quad in pixel coordinates from top-left `(0, 0)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiQuad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// `[u0, v0, u1, v1]` normalized texture coordinates.
    pub uv: [f32; 4],
    /// sRGB-space `[r, g, b, a]` tint (converted to linear when uploaded).
    pub color: [f32; 4],
}

/// A batch of screen-space 2D UI quads sharing one [`LoadedTexture`], drawn in
/// order on top of the 3D scene without depth testing.
#[derive(Debug, Clone)]
pub struct UiBatch {
    pub texture: LoadedTexture,
    pub quads: Vec<UiQuad>,
}

/// Lays out bitmap-font text (wrapping on `\n` or when exceeding `max_width`)
/// into [`UiQuad`]s using a Quake II / Anachronox [`FontGrid`] (such as
/// `GRAPHICS.dat :: fonts\anox12new.pcx`).
#[allow(clippy::too_many_arguments)]
pub fn build_text_quads(
    text: &str,
    x: f32,
    y: f32,
    char_w: f32,
    char_h: f32,
    step_x: f32,
    line_height: f32,
    max_width: f32,
    color: [f32; 4],
    grid: FontGrid,
) -> Vec<UiQuad> {
    let mut quads = Vec::new();
    let mut cx = x;
    let mut cy = y;
    let inset = 0.5 / 256.0;

    for raw_line in text.split('\n') {
        for word in raw_line.split_inclusive(' ') {
            let word_w = word.chars().count() as f32 * step_x;
            if max_width > 0.0 && cx > x && (cx - x) + word_w > max_width {
                cx = x;
                cy += line_height;
            }
            for ch in word.chars() {
                if ch == ' ' {
                    cx += step_x * 0.65;
                    continue;
                }
                let uv = grid.glyph_uv(ch, inset);
                quads.push(UiQuad {
                    x: cx,
                    y: cy,
                    w: char_w,
                    h: char_h,
                    uv,
                    color,
                });
                let advance = match ch {
                    'i' | 'l' | 'I' | '\'' | '.' | ',' | '!' | ':' | ';' => step_x * 0.58,
                    'f' | 'j' | 'r' | 't' => step_x * 0.78,
                    'm' | 'w' | 'M' | 'W' => step_x * 1.15,
                    _ => step_x,
                };
                cx += advance;
            }
        }
        cx = x;
        cy += line_height;
    }
    quads
}

/// Same as [`render_headless_models_with_sky_doors_particles_and_ui`],
/// returning an error instead of panicking if no usable wgpu adapter is found.
#[allow(clippy::too_many_arguments)]
pub fn try_render_headless_models_with_sky_doors_particles_and_ui(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    ui_batches: &[UiBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    try_render_headless_models_with_sky_doors_particles_and_ui_with_fog(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        particles,
        ui_batches,
        view_proj,
        width,
        height,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn try_render_headless_models_with_sky_doors_particles_and_ui_with_fog(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    ui_batches: &[UiBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
    fog: Option<FogParams>,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_models_async(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        particles,
        ui_batches,
        view_proj,
        width,
        height,
        fog,
        true,
        false,
    ))
}

/// [`try_render_headless_models_with_sky_doors_particles_and_ui_with_fog`]
/// plus the retail `r_drawentities` / `gl_cleartoblack` receivers:
/// `draw_entities=false` skips the entity-model pass, and
/// `clear_to_black=true` clears the frame to opaque black instead of
/// [`BACKGROUND`].
#[allow(clippy::too_many_arguments)]
pub fn try_render_headless_models_with_sky_doors_particles_and_ui_with_options(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    ui_batches: &[UiBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
    fog: Option<FogParams>,
    draw_entities: bool,
    clear_to_black: bool,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_models_async(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        particles,
        ui_batches,
        view_proj,
        width,
        height,
        fog,
        draw_entities,
        clear_to_black,
    ))
}

/// Panicking [`try_render_headless_models_with_sky_doors_particles_and_ui_with_options`]
/// variant (see its docs for the `draw_entities` / `clear_to_black` semantics).
#[allow(clippy::too_many_arguments)]
pub fn render_headless_models_with_sky_doors_particles_and_ui_with_options(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    ui_batches: &[UiBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
    fog: Option<FogParams>,
    draw_entities: bool,
    clear_to_black: bool,
) -> RenderedImage {
    try_render_headless_models_with_sky_doors_particles_and_ui_with_options(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        particles,
        ui_batches,
        view_proj,
        width,
        height,
        fog,
        draw_entities,
        clear_to_black,
    )
    .expect("headless full scene+UI wgpu render failed")
}

/// Renders the full 3D scene (map, skybox, entity models, animated doors,
/// particles) followed by screen-space 2D HUD/dialogue [`UiBatch`] overlays.
#[allow(clippy::too_many_arguments)]
pub fn render_headless_models_with_sky_doors_particles_and_ui(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    ui_batches: &[UiBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> RenderedImage {
    try_render_headless_models_with_sky_doors_particles_and_ui_with_fog(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        particles,
        ui_batches,
        view_proj,
        width,
        height,
        None,
    )
    .expect("headless full scene+UI wgpu render failed")
}

/// Same as [`render_headless_models_with_sky_doors_particles_and_ui`],
/// with exponential-squared fog applied to the textured passes
/// (skybox, particles, and UI stay unfogged).
#[allow(clippy::too_many_arguments)]
pub fn render_headless_models_with_sky_doors_particles_and_ui_with_fog(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    ui_batches: &[UiBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
    fog: Option<FogParams>,
) -> RenderedImage {
    try_render_headless_models_with_sky_doors_particles_and_ui_with_fog(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        particles,
        ui_batches,
        view_proj,
        width,
        height,
        fog,
    )
    .expect("headless full scene+UI wgpu render failed")
}

/// Renders the lightmapped BSP map, optional [`Skybox`], [`SceneModel`]
/// instances, dynamic door submodels, and billboarded [`ParticleBatch`]es
/// (both alpha-blended and additive glow passes) into a single off-screen
/// RGBA8 frame.
#[allow(clippy::too_many_arguments)]
pub fn render_headless_models_with_sky_doors_and_particles(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> RenderedImage {
    try_render_headless_models_with_sky_doors_and_particles(
        map_mesh,
        map_textures,
        models,
        skybox,
        door_transforms,
        particles,
        view_proj,
        width,
        height,
    )
    .expect("headless multi-model skybox+doors+particles scene wgpu render failed")
}

/// Same as [`render_headless_scene`], but returns an error message
/// instead of panicking if no usable wgpu adapter/device is found.
#[allow(clippy::too_many_arguments)]
pub fn try_render_headless_scene(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    model_mesh: &ModelMesh,
    model_texture: &LoadedTexture,
    model_transform: Mat4,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    let scene_model = SceneModel {
        mesh: model_mesh.clone(),
        texture: model_texture.clone(),
        transform: model_transform,
        tint: [1.0, 1.0, 1.0, 1.0],
        light_bias: [0.0, 0.0, 0.0],
    };
    try_render_headless_models(
        map_mesh,
        map_textures,
        &[scene_model],
        view_proj,
        width,
        height,
    )
}

/// Renders the BSP map (see [`build_textured_mesh`]) and one `.md2` model
/// instance (see [`build_model_mesh`]) into the SAME off-screen frame:
/// the map uses `view_proj` directly (it's already in world space), the
/// model uses `view_proj * model_transform` (so e.g. a translation to an
/// entity's `origin` places it correctly) - both drawn with the same
/// [`TexturedPipeline`], just different uniform/texture bind groups, in
/// one render pass. Panics if no usable wgpu adapter/device can be
/// created - use [`try_render_headless_scene`] to handle that case
/// instead.
#[allow(clippy::too_many_arguments)]
pub fn render_headless_scene(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    model_mesh: &ModelMesh,
    model_texture: &LoadedTexture,
    model_transform: Mat4,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> RenderedImage {
    try_render_headless_scene(
        map_mesh,
        map_textures,
        model_mesh,
        model_texture,
        model_transform,
        view_proj,
        width,
        height,
    )
    .expect("headless scene wgpu render failed")
}

const PARTICLE_SHADER_SRC: &str = r#"
struct ParticleUniforms {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u: ParticleUniforms;
@group(1) @binding(0) var sprite_tex: texture_2d<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> VsOut {
    var out: VsOut;
    out.clip = u.view_proj * vec4<f32>(position, 1.0);
    out.uv = uv;
    out.color = color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(sprite_tex, sprite_sampler, in.uv);
    return vec4<f32>(t.rgb * in.color.rgb, t.a * in.color.a);
}
"#;

struct ParticlePipelines {
    uniform_bgl: wgpu::BindGroupLayout,
    additive: wgpu::RenderPipeline,
    alpha: wgpu::RenderPipeline,
    ui: wgpu::RenderPipeline,
}

fn build_particle_pipelines(
    device: &wgpu::Device,
    color_format: wgpu::TextureFormat,
    texture_bgl: &wgpu::BindGroupLayout,
) -> ParticlePipelines {
    let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("particle uniform bgl"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("particle shader"),
        source: wgpu::ShaderSource::Wgsl(PARTICLE_SHADER_SRC.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("particle pipeline layout"),
        bind_group_layouts: &[&uniform_bgl, texture_bgl],
        push_constant_ranges: &[],
    });

    let make = |label: &str, blend: wgpu::BlendState, depth_compare: wgpu::CompareFunction| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[ParticleVertex::layout()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        })
    };

    let additive_blend = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    };
    ParticlePipelines {
        uniform_bgl,
        additive: make(
            "particle additive pipeline",
            additive_blend,
            wgpu::CompareFunction::Less,
        ),
        alpha: make(
            "particle alpha pipeline",
            wgpu::BlendState::ALPHA_BLENDING,
            wgpu::CompareFunction::Less,
        ),
        ui: make(
            "ui overlay pipeline",
            wgpu::BlendState::ALPHA_BLENDING,
            wgpu::CompareFunction::Always,
        ),
    }
}

fn ui_quads_to_ndc_vertices(quads: &[UiQuad], width: u32, height: u32) -> Vec<ParticleVertex> {
    let w = width as f32;
    let h = height as f32;
    let mut verts = Vec::with_capacity(quads.len() * 6);
    for q in quads {
        let x0 = (q.x / w) * 2.0 - 1.0;
        let x1 = ((q.x + q.w) / w) * 2.0 - 1.0;
        let y0 = 1.0 - (q.y / h) * 2.0;
        let y1 = 1.0 - ((q.y + q.h) / h) * 2.0;
        let [u0, v0, u1, v1] = q.uv;
        let col = [
            q.color[0].powf(2.2),
            q.color[1].powf(2.2),
            q.color[2].powf(2.2),
            q.color[3],
        ];
        let tl = ParticleVertex {
            position: [x0, y0, 0.0],
            uv: [u0, v0],
            color: col,
        };
        let tr = ParticleVertex {
            position: [x1, y0, 0.0],
            uv: [u1, v0],
            color: col,
        };
        let br = ParticleVertex {
            position: [x1, y1, 0.0],
            uv: [u1, v1],
            color: col,
        };
        let bl = ParticleVertex {
            position: [x0, y1, 0.0],
            uv: [u0, v1],
            color: col,
        };
        verts.extend_from_slice(&[tl, bl, br, tl, br, tr]);
    }
    verts
}

#[allow(clippy::too_many_arguments)]
async fn render_headless_models_async(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    models: &[SceneModel],
    skybox: Option<(&Skybox, Vec3)>,
    door_transforms: &[(usize, Mat4)],
    particles: &[ParticleBatch],
    ui_batches: &[UiBatch],
    view_proj: Mat4,
    width: u32,
    height: u32,
    fog: Option<FogParams>,
    draw_entities: bool,
    clear_to_black: bool,
) -> Result<RenderedImage, String> {
    let fog_uniform = fog.map(|f| f.uniform()).unwrap_or([0.0; 4]);
    let clear_color = if clear_to_black {
        wgpu::Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        }
    } else {
        BACKGROUND
    };
    let (device, queue) = create_headless_device().await?;
    let (color_texture, color_view, depth_view) = create_offscreen_targets(&device, width, height);
    let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;

    let map_vertex_buffer = upload_buffer(
        &device,
        &queue,
        "map vertices",
        &map_mesh.vertices,
        wgpu::BufferUsages::VERTEX,
    );
    let map_index_buffer = upload_buffer(
        &device,
        &queue,
        "map indices",
        &map_mesh.indices,
        wgpu::BufferUsages::INDEX,
    );
    // Workaround for an observed NVIDIA 535.288.01 + wgpu 0.19 headless Vulkan
    // driver quirk: when a textured pass allocates only 3 GPU buffers (vertex,
    // index, uniform) alongside the lightmap atlas, the draw pass silently
    // produces 0 fragments (Lavapipe and Intel ANV render identically with or
    // without this). A tiny 4th buffer avoids the driver bug deterministically.
    let _nv_driver_workaround = models.is_empty().then(|| {
        upload_buffer(
            &device,
            &queue,
            "nv workaround",
            &[0u32; 4],
            wgpu::BufferUsages::UNIFORM,
        )
    });

    let tp = build_textured_pipeline(&device, color_format, false);
    // Quake II / Anachronox `qrad` lightmaps store linear radiosity values,
    // so upload as `Rgba8Unorm` (linear) rather than `Rgba8UnormSrgb` — the
    // `Rgba8UnormSrgb` render target then applies display gamma once to the
    // `diffuse_linear * lightmap_linear` product instead of double-darkening
    // shadows.
    let (_map_lm_tex, map_lm_view) = upload_gpu_texture(
        &device,
        &queue,
        &map_mesh.lightmap,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let (_map_ub_opaque, map_bg_opaque) = make_object_bind_group_with_lm(
        &device,
        &queue,
        &tp,
        view_proj,
        [1.0, 1.0, 1.0, 1.0],
        [0.0; 3],
        &map_lm_view,
        fog_uniform,
    );
    // Linear-space alpha values tuned so blending into an `Rgba8UnormSrgb`
    // target matches Quake II's gamma-space `SURF_TRANS33` / `SURF_TRANS66`
    // glass translucency without washing out darker interiors behind it.
    let (_map_ub_t33, map_bg_t33) = make_object_bind_group_with_lm(
        &device,
        &queue,
        &tp,
        view_proj,
        [1.0, 1.0, 1.0, 0.14],
        [0.0; 3],
        &map_lm_view,
        fog_uniform,
    );
    let (_map_ub_t66, map_bg_t66) = make_object_bind_group_with_lm(
        &device,
        &queue,
        &tp,
        view_proj,
        [1.0, 1.0, 1.0, 0.42],
        [0.0; 3],
        &map_lm_view,
        fog_uniform,
    );

    let mut map_bind_groups: HashMap<Option<String>, wgpu::BindGroup> = HashMap::new();
    let all_map_groups = map_mesh.groups.iter().chain(
        map_mesh
            .doors
            .iter()
            .chain(map_mesh.trains.iter())
            .flat_map(|d| d.groups.iter()),
    );
    for group in all_map_groups {
        if map_bind_groups.contains_key(&group.texture) {
            continue;
        }
        let bind_group = match &group.texture {
            Some(name) => upload_texture(
                &device,
                &queue,
                &map_textures[name],
                &tp.texture_bgl,
                &tp.sampler,
            ),
            None => upload_texture(
                &device,
                &queue,
                &white_placeholder(),
                &tp.texture_bgl,
                &tp.sampler,
            ),
        };
        map_bind_groups.insert(group.texture.clone(), bind_group);
    }

    let door_xform_map: HashMap<usize, Mat4> = door_transforms.iter().copied().collect();
    let mut gpu_doors = Vec::with_capacity(map_mesh.doors.len() + map_mesh.trains.len());
    for d in map_mesh.doors.iter().chain(map_mesh.trains.iter()) {
        let mvp = view_proj
            * door_xform_map
                .get(&d.model_idx)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
        let (ub_op, bg_op) = make_object_bind_group_with_lm(
            &device,
            &queue,
            &tp,
            mvp,
            [1.0, 1.0, 1.0, 1.0],
            [0.0; 3],
            &map_lm_view,
            fog_uniform,
        );
        let (ub_t33, bg_t33) = make_object_bind_group_with_lm(
            &device,
            &queue,
            &tp,
            mvp,
            [1.0, 1.0, 1.0, 0.14],
            [0.0; 3],
            &map_lm_view,
            fog_uniform,
        );
        let (ub_t66, bg_t66) = make_object_bind_group_with_lm(
            &device,
            &queue,
            &tp,
            mvp,
            [1.0, 1.0, 1.0, 0.42],
            [0.0; 3],
            &map_lm_view,
            fog_uniform,
        );
        gpu_doors.push((&d.groups, ub_op, bg_op, ub_t33, bg_t33, ub_t66, bg_t66));
    }

    let (_white_lm_tex, white_lm_view) = upload_gpu_texture(
        &device,
        &queue,
        &white_placeholder(),
        wgpu::TextureFormat::Rgba8Unorm,
    );

    // Optional Pass 0 resources: 6-face cubemap skybox centered at camera eye.
    let gpu_skybox = skybox.map(|(sky, eye)| {
        let sky_verts = build_skybox_vertices(128.0);
        let sky_vb = upload_buffer(
            &device,
            &queue,
            "skybox vertices",
            &sky_verts,
            wgpu::BufferUsages::VERTEX,
        );
        let (sky_ub, sky_obj_bg) = make_object_bind_group_with_lm(
            &device,
            &queue,
            &tp,
            view_proj * Mat4::from_translation(eye),
            [1.0, 1.0, 1.0, 1.0],
            [0.0; 3],
            &white_lm_view,
            [0.0; 4],
        );
        let face_bgs: Vec<wgpu::BindGroup> = sky
            .faces
            .iter()
            .map(|face| upload_texture(&device, &queue, face, &tp.texture_bgl, &tp.lm_sampler))
            .collect();
        (sky_vb, sky_ub, sky_obj_bg, face_bgs)
    });

    let mut gpu_models = Vec::with_capacity(models.len());
    for m in models {
        if m.mesh.indices.is_empty() {
            continue;
        }
        let vb = upload_buffer(
            &device,
            &queue,
            "model vertices",
            &m.mesh.vertices,
            wgpu::BufferUsages::VERTEX,
        );
        let ib = upload_buffer(
            &device,
            &queue,
            "model indices",
            &m.mesh.indices,
            wgpu::BufferUsages::INDEX,
        );
        let (ub, obj_bg) = make_object_bind_group_with_lm(
            &device,
            &queue,
            &tp,
            view_proj * m.transform,
            m.tint,
            m.light_bias,
            &white_lm_view,
            fog_uniform,
        );
        let tex_bg = upload_texture(&device, &queue, &m.texture, &tp.texture_bgl, &tp.sampler);
        gpu_models.push((vb, ib, ub, obj_bg, tex_bg, m.mesh.indices.len() as u32));
    }

    // Optional Pass 4 & 5 resources: billboarded particles and 2D screen-space UI overlays.
    let need_overlay = particles.iter().any(|b| !b.vertices.is_empty())
        || ui_batches.iter().any(|b| !b.quads.is_empty());
    let gpu_overlay = if need_overlay {
        let pp = build_particle_pipelines(&device, color_format, &tp.texture_bgl);
        let vp_arr = view_proj.to_cols_array_2d();
        let ub = upload_buffer(
            &device,
            &queue,
            "particle uniforms",
            &[vp_arr],
            wgpu::BufferUsages::UNIFORM,
        );
        let u_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("particle uniform bg"),
            layout: &pp.uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ub.as_entire_binding(),
            }],
        });
        let id_arr = Mat4::IDENTITY.to_cols_array_2d();
        let ui_ub = upload_buffer(
            &device,
            &queue,
            "ui uniforms",
            &[id_arr],
            wgpu::BufferUsages::UNIFORM,
        );
        let ui_u_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui uniform bg"),
            layout: &pp.uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ui_ub.as_entire_binding(),
            }],
        });

        let mut p_batches = Vec::with_capacity(particles.len());
        for b in particles {
            if b.vertices.is_empty() {
                continue;
            }
            let vb = upload_buffer(
                &device,
                &queue,
                "particle vertices",
                &b.vertices,
                wgpu::BufferUsages::VERTEX,
            );
            let tex_bg =
                upload_texture(&device, &queue, &b.texture, &tp.texture_bgl, &tp.lm_sampler);
            p_batches.push((vb, tex_bg, b.vertices.len() as u32, b.additive));
        }

        let mut u_batches = Vec::with_capacity(ui_batches.len());
        for b in ui_batches {
            if b.quads.is_empty() {
                continue;
            }
            let verts = ui_quads_to_ndc_vertices(&b.quads, width, height);
            let vb = upload_buffer(
                &device,
                &queue,
                "ui vertices",
                &verts,
                wgpu::BufferUsages::VERTEX,
            );
            let tex_bg =
                upload_texture(&device, &queue, &b.texture, &tp.texture_bgl, &tp.lm_sampler);
            u_batches.push((vb, tex_bg, verts.len() as u32));
        }
        Some((pp, ub, u_bg, ui_ub, ui_u_bg, p_batches, u_batches))
    } else {
        None
    };

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear_color),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        // Pass 0: optional skybox cubemap (no depth write, behind everything).
        if let Some((sky_vb, _sky_ub, sky_obj_bg, face_bgs)) = &gpu_skybox {
            pass.set_pipeline(&tp.skybox_pipeline);
            pass.set_bind_group(0, sky_obj_bg, &[]);
            pass.set_vertex_buffer(0, sky_vb.slice(..));
            for (face_idx, face_bg) in face_bgs.iter().enumerate() {
                pass.set_bind_group(1, face_bg, &[]);
                let start = (face_idx * 6) as u32;
                pass.draw(start..start + 6, 0..1);
            }
        }

        pass.set_pipeline(&tp.pipeline);

        // Pass 1: opaque and alpha-cutout worldspawn + visible brush submodel faces.
        pass.set_bind_group(0, &map_bg_opaque, &[]);
        pass.set_vertex_buffer(0, map_vertex_buffer.slice(..));
        pass.set_index_buffer(map_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        for group in &map_mesh.groups {
            if group.alpha < 1.0 {
                continue;
            }
            pass.set_bind_group(1, &map_bind_groups[&group.texture], &[]);
            pass.draw_indexed(
                group.index_start..group.index_start + group.index_count,
                0,
                0..1,
            );
        }
        // Pass 1b: opaque animated door submodels (sharing map vertex/index/lightmap buffers).
        for (dgroups, _ub_op, bg_op, _, _, _, _) in &gpu_doors {
            pass.set_bind_group(0, bg_op, &[]);
            for group in *dgroups {
                if group.alpha < 1.0 {
                    continue;
                }
                pass.set_bind_group(1, &map_bind_groups[&group.texture], &[]);
                pass.draw_indexed(
                    group.index_start..group.index_start + group.index_count,
                    0,
                    0..1,
                );
            }
        }

        // Pass 2: opaque entity models (skipped under `r_drawentities 0`).
        if draw_entities {
            for (vb, ib, _ub, obj_bg, tex_bg, idx_count) in &gpu_models {
                pass.set_bind_group(0, obj_bg, &[]);
                pass.set_bind_group(1, tex_bg, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..*idx_count, 0, 0..1);
            }
        }

        // Pass 3: translucent world & door faces (SURF_TRANS33 / SURF_TRANS66) blended
        // over opaque world + models without writing depth.
        let any_translucent = map_mesh.groups.iter().any(|g| g.alpha < 1.0)
            || map_mesh
                .doors
                .iter()
                .chain(map_mesh.trains.iter())
                .any(|d| d.groups.iter().any(|g| g.alpha < 1.0));
        if any_translucent {
            pass.set_pipeline(&tp.translucent_pipeline);
            pass.set_vertex_buffer(0, map_vertex_buffer.slice(..));
            pass.set_index_buffer(map_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            for group in &map_mesh.groups {
                if group.alpha >= 1.0 {
                    continue;
                }
                let bg = if group.alpha < 0.5 {
                    &map_bg_t33
                } else {
                    &map_bg_t66
                };
                pass.set_bind_group(0, bg, &[]);
                pass.set_bind_group(1, &map_bind_groups[&group.texture], &[]);
                pass.draw_indexed(
                    group.index_start..group.index_start + group.index_count,
                    0,
                    0..1,
                );
            }
            for (dgroups, _, _, _ub_t33, bg_t33, _ub_t66, bg_t66) in &gpu_doors {
                for group in *dgroups {
                    if group.alpha >= 1.0 {
                        continue;
                    }
                    let bg = if group.alpha < 0.5 { bg_t33 } else { bg_t66 };
                    pass.set_bind_group(0, bg, &[]);
                    pass.set_bind_group(1, &map_bind_groups[&group.texture], &[]);
                    pass.draw_indexed(
                        group.index_start..group.index_start + group.index_count,
                        0,
                        0..1,
                    );
                }
            }
        }

        // Pass 4: billboarded particle emitters (alpha-blended & additive glow,
        // depth-tested against world + models without writing depth).
        // Pass 5: 2D screen-space HUD / dialogue overlays (no depth test).
        if let Some((pp, _ub, u_bg, _ui_ub, ui_u_bg, p_batches, u_batches)) = &gpu_overlay {
            for (vb, tex_bg, vert_count, additive) in p_batches {
                pass.set_pipeline(if *additive { &pp.additive } else { &pp.alpha });
                pass.set_bind_group(0, u_bg, &[]);
                pass.set_bind_group(1, tex_bg, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.draw(0..*vert_count, 0..1);
            }
            if !u_batches.is_empty() {
                pass.set_pipeline(&pp.ui);
                pass.set_bind_group(0, ui_u_bg, &[]);
                for (vb, tex_bg, vert_count) in u_batches {
                    pass.set_bind_group(1, tex_bg, &[]);
                    pass.set_vertex_buffer(0, vb.slice(..));
                    pass.draw(0..*vert_count, 0..1);
                }
            }
        }
    }

    read_back_rgba(&device, &queue, encoder, &color_texture, width, height).await
}

// ---------------------------------------------------------------------
// Live (windowed, real-time) rendering.
//
// Unlike the `render_headless*`/`try_render_headless*` family above (which
// rebuilds every GPU resource from scratch on each call - fine for a
// one-shot screenshot, wasteful for a real-time loop), `LiveRenderer`
// builds the device/pipeline/buffers/textures ONCE in `LiveRenderer::new`
// and reuses them across frames: `render` only rewrites small per-frame
// uniform buffers (view-projection matrices) via `queue.write_buffer`,
// never recreating bind groups or re-uploading mesh/texture data.
// ---------------------------------------------------------------------

struct LiveSkybox {
    vertex_buffer: wgpu::Buffer,
    uniform_buffer: wgpu::Buffer,
    obj_bind_group: wgpu::BindGroup,
    face_bind_groups: Vec<wgpu::BindGroup>,
}

struct LiveDoor {
    model_idx: usize,
    groups: Vec<DrawGroup>,
    uniform_opaque: wgpu::Buffer,
    bg_opaque: wgpu::BindGroup,
    uniform_t33: wgpu::Buffer,
    bg_t33: wgpu::BindGroup,
    uniform_t66: wgpu::Buffer,
    bg_t66: wgpu::BindGroup,
}

struct LiveModel {
    source_index: usize,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    uniform_buffer: wgpu::Buffer,
    obj_bind_group: wgpu::BindGroup,
    texture_bind_group: wgpu::BindGroup,
    transform: Mat4,
    tint: [f32; 4],
    light_bias: [f32; 3],
}

fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("live depth"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    depth_texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn write_object_uniforms(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    view_proj: Mat4,
    tint: [f32; 4],
    light_bias: [f32; 3],
    fog: [f32; 4],
) {
    let uniforms = ObjectUniforms {
        view_proj: view_proj.to_cols_array_2d(),
        tint,
        light_bias: [light_bias[0], light_bias[1], light_bias[2], 0.0],
        fog,
    };
    queue.write_buffer(buffer, 0, bytemuck::cast_slice(&[uniforms]));
}

/// Persistent GPU state for a live, windowed, real-time view of a BSP
/// scene (map + skybox + entity models), with BSP-face-granular PVS
/// culling and backface culling enabled - unlike every `render_headless*`
/// path above, which deliberately disables backface culling (`cull_mode:
/// None`) because their outside-looking-in establishing-shot camera can't
/// rely on interior-oriented BSP winding. An actual interior fly-through
/// camera can, and does here: no winding bugs were found when enabling it
/// (confirmed visually - see `screenshots/10-*`).
pub struct LiveRenderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,
    tp: TexturedPipeline,

    map_vertex_buffer: wgpu::Buffer,
    map_index_buffer: wgpu::Buffer,
    map_bind_groups: HashMap<Option<String>, wgpu::BindGroup>,
    map_groups: Vec<DrawGroup>,
    /// `(face_index, index_start, index_count)`, copied from
    /// [`TexturedMesh::face_ranges`] - used to filter draw calls down to
    /// PVS-visible faces each frame.
    face_ranges: Vec<(usize, u32, u32)>,

    map_uniform_buffer: wgpu::Buffer,
    map_bg_opaque: wgpu::BindGroup,
    map_uniform_t33: wgpu::Buffer,
    map_bg_t33: wgpu::BindGroup,
    map_uniform_t66: wgpu::Buffer,
    map_bg_t66: wgpu::BindGroup,

    skybox_gpu: Option<LiveSkybox>,
    doors_gpu: Vec<LiveDoor>,
    models_gpu: Vec<LiveModel>,
    overlay_pipelines: ParticlePipelines,
    particle_uniform_buffer: wgpu::Buffer,
    /// Current fog uniform `[density, r, g, b]` (zeros = off); set via
    /// [`LiveRenderer::set_fog`], consumed by `write_object_uniforms`.
    fog: [f32; 4],
    /// Retail `r_drawentities` receiver state (default `true`): when
    /// `false`, the entity-model pass is skipped entirely (map, doors,
    /// particles, and UI still draw).
    draw_entities: bool,
    /// Retail `gl_cleartoblack` receiver state (default `false`): when
    /// `true`, the frame clears to opaque black instead of
    /// [`BACKGROUND`].
    clear_to_black: bool,
    particle_uniform_bg: wgpu::BindGroup,
    particles_gpu: Vec<(wgpu::Buffer, wgpu::BindGroup, u32, bool)>,
    _ui_uniform_buffer: wgpu::Buffer,
    ui_uniform_bg: wgpu::BindGroup,
    ui_gpu: Vec<(wgpu::Buffer, wgpu::BindGroup, u32)>,
}

impl LiveRenderer {
    /// Creates a live renderer targeting `window`'s surface, uploading
    /// `map_mesh`/`map_textures`/`models`/`skybox` to the GPU once.
    /// `window` is kept alive internally by wgpu (an owned `Arc` rather
    /// than a borrow, so the returned [`wgpu::Surface`] can be `'static`
    /// and live in this struct without a lifetime parameter).
    pub async fn new(
        window: Arc<winit::window::Window>,
        map_mesh: &TexturedMesh,
        map_textures: &HashMap<String, LoadedTexture>,
        models: &[SceneModel],
        skybox: Option<&Skybox>,
    ) -> Result<Self, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window).map_err(|e| e.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .ok_or("no suitable wgpu adapter found")?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default(), None)
            .await
            .map_err(|e| format!("failed to create wgpu device: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let color_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: color_format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let depth_view = create_depth_view(&device, config.width, config.height);
        let tp = build_textured_pipeline(&device, color_format, true);

        let map_vertex_buffer = upload_buffer(
            &device,
            &queue,
            "map vertices",
            &map_mesh.vertices,
            wgpu::BufferUsages::VERTEX,
        );
        let map_index_buffer = upload_buffer(
            &device,
            &queue,
            "map indices",
            &map_mesh.indices,
            wgpu::BufferUsages::INDEX,
        );
        let (_map_lm_tex, map_lm_view) = upload_gpu_texture(
            &device,
            &queue,
            &map_mesh.lightmap,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let (_white_lm_tex, white_lm_view) = upload_gpu_texture(
            &device,
            &queue,
            &white_placeholder(),
            wgpu::TextureFormat::Rgba8Unorm,
        );

        let mut map_bind_groups: HashMap<Option<String>, wgpu::BindGroup> = HashMap::new();
        let all_map_groups = map_mesh.groups.iter().chain(
            map_mesh
                .doors
                .iter()
                .chain(map_mesh.trains.iter())
                .flat_map(|d| d.groups.iter()),
        );
        for group in all_map_groups {
            if map_bind_groups.contains_key(&group.texture) {
                continue;
            }
            let bg = match &group.texture {
                Some(name) => upload_texture(
                    &device,
                    &queue,
                    &map_textures[name],
                    &tp.texture_bgl,
                    &tp.sampler,
                ),
                None => upload_texture(
                    &device,
                    &queue,
                    &white_placeholder(),
                    &tp.texture_bgl,
                    &tp.sampler,
                ),
            };
            map_bind_groups.insert(group.texture.clone(), bg);
        }

        let identity = Mat4::IDENTITY; // overwritten with the real view-proj on the first `render` call
        let (map_uniform_buffer, map_bg_opaque) = make_object_bind_group_with_lm(
            &device,
            &queue,
            &tp,
            identity,
            [1.0, 1.0, 1.0, 1.0],
            [0.0; 3],
            &map_lm_view,
            [0.0; 4],
        );
        let (map_uniform_t33, map_bg_t33) = make_object_bind_group_with_lm(
            &device,
            &queue,
            &tp,
            identity,
            [1.0, 1.0, 1.0, 0.14],
            [0.0; 3],
            &map_lm_view,
            [0.0; 4],
        );
        let (map_uniform_t66, map_bg_t66) = make_object_bind_group_with_lm(
            &device,
            &queue,
            &tp,
            identity,
            [1.0, 1.0, 1.0, 0.42],
            [0.0; 3],
            &map_lm_view,
            [0.0; 4],
        );

        let mut doors_gpu = Vec::with_capacity(map_mesh.doors.len() + map_mesh.trains.len());
        for d in map_mesh.doors.iter().chain(map_mesh.trains.iter()) {
            let (uniform_opaque, bg_opaque) = make_object_bind_group_with_lm(
                &device,
                &queue,
                &tp,
                identity,
                [1.0, 1.0, 1.0, 1.0],
                [0.0; 3],
                &map_lm_view,
                [0.0; 4],
            );
            let (uniform_t33, bg_t33) = make_object_bind_group_with_lm(
                &device,
                &queue,
                &tp,
                identity,
                [1.0, 1.0, 1.0, 0.14],
                [0.0; 3],
                &map_lm_view,
                [0.0; 4],
            );
            let (uniform_t66, bg_t66) = make_object_bind_group_with_lm(
                &device,
                &queue,
                &tp,
                identity,
                [1.0, 1.0, 1.0, 0.42],
                [0.0; 3],
                &map_lm_view,
                [0.0; 4],
            );
            doors_gpu.push(LiveDoor {
                model_idx: d.model_idx,
                groups: d.groups.clone(),
                uniform_opaque,
                bg_opaque,
                uniform_t33,
                bg_t33,
                uniform_t66,
                bg_t66,
            });
        }

        let skybox_gpu = skybox.map(|sky| {
            let sky_verts = build_skybox_vertices(128.0);
            let vertex_buffer = upload_buffer(
                &device,
                &queue,
                "skybox vertices",
                &sky_verts,
                wgpu::BufferUsages::VERTEX,
            );
            let (uniform_buffer, obj_bind_group) = make_object_bind_group_with_lm(
                &device,
                &queue,
                &tp,
                identity,
                [1.0, 1.0, 1.0, 1.0],
                [0.0; 3],
                &white_lm_view,
                [0.0; 4],
            );
            let face_bind_groups = sky
                .faces
                .iter()
                .map(|f| upload_texture(&device, &queue, f, &tp.texture_bgl, &tp.lm_sampler))
                .collect();
            LiveSkybox {
                vertex_buffer,
                uniform_buffer,
                obj_bind_group,
                face_bind_groups,
            }
        });

        let mut models_gpu = Vec::with_capacity(models.len());
        for (source_index, m) in models.iter().enumerate() {
            if m.mesh.indices.is_empty() {
                continue;
            }
            let vertex_buffer = upload_buffer(
                &device,
                &queue,
                "model vertices",
                &m.mesh.vertices,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            );
            let index_buffer = upload_buffer(
                &device,
                &queue,
                "model indices",
                &m.mesh.indices,
                wgpu::BufferUsages::INDEX,
            );
            let (uniform_buffer, obj_bind_group) = make_object_bind_group_with_lm(
                &device,
                &queue,
                &tp,
                identity,
                m.tint,
                m.light_bias,
                &white_lm_view,
                [0.0; 4],
            );
            let texture_bind_group =
                upload_texture(&device, &queue, &m.texture, &tp.texture_bgl, &tp.sampler);
            models_gpu.push(LiveModel {
                source_index,
                vertex_buffer,
                index_buffer,
                index_count: m.mesh.indices.len() as u32,
                uniform_buffer,
                obj_bind_group,
                texture_bind_group,
                transform: m.transform,
                tint: m.tint,
                light_bias: m.light_bias,
            });
        }

        let overlay_pipelines = build_particle_pipelines(&device, color_format, &tp.texture_bgl);
        let id_arr = Mat4::IDENTITY.to_cols_array_2d();
        let particle_uniform_buffer = upload_buffer(
            &device,
            &queue,
            "live particle uniforms",
            &[id_arr],
            wgpu::BufferUsages::UNIFORM,
        );
        let particle_uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("live particle uniform bg"),
            layout: &overlay_pipelines.uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: particle_uniform_buffer.as_entire_binding(),
            }],
        });
        let ui_uniform_buffer = upload_buffer(
            &device,
            &queue,
            "live ui uniforms",
            &[id_arr],
            wgpu::BufferUsages::UNIFORM,
        );
        let ui_uniform_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("live ui uniform bg"),
            layout: &overlay_pipelines.uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ui_uniform_buffer.as_entire_binding(),
            }],
        });

        Ok(Self {
            surface,
            device,
            queue,
            config,
            depth_view,
            tp,
            map_vertex_buffer,
            map_index_buffer,
            map_bind_groups,
            map_groups: map_mesh
                .groups
                .iter()
                .map(|g| DrawGroup {
                    texture: g.texture.clone(),
                    alpha: g.alpha,
                    index_start: g.index_start,
                    index_count: g.index_count,
                })
                .collect(),
            face_ranges: map_mesh.face_ranges.clone(),
            map_uniform_buffer,
            map_bg_opaque,
            map_uniform_t33,
            map_bg_t33,
            map_uniform_t66,
            map_bg_t66,
            skybox_gpu,
            doors_gpu,
            models_gpu,
            overlay_pipelines,
            particle_uniform_buffer,
            fog: [0.0; 4],
            draw_entities: true,
            clear_to_black: false,
            particle_uniform_bg,
            particles_gpu: Vec::new(),
            _ui_uniform_buffer: ui_uniform_buffer,
            ui_uniform_bg,
            ui_gpu: Vec::new(),
        })
    }

    /// Reconfigures the swapchain and depth buffer after a window resize.
    /// A no-op for a zero-sized window (minimized), which would otherwise
    /// crash `surface.configure`.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth_view = create_depth_view(&self.device, width, height);
    }

    pub fn aspect(&self) -> f32 {
        self.config.width as f32 / (self.config.height.max(1) as f32)
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Uploads a new set of screen-space 2D HUD / dialogue [`UiBatch`]es to be
    /// drawn on top of every subsequent live frame until replaced. Call only
    /// when HUD/dialogue state or window size changes.
    /// Sets exponential-squared fog for the textured passes (skybox,
    /// particles, and UI stay unfogged). `None` or density <= 0 disables.
    pub fn set_fog(&mut self, fog: Option<FogParams>) {
        self.fog = fog.map(|f| f.uniform()).unwrap_or([0.0; 4]);
    }

    /// Retail `r_drawentities` receiver: `false` skips the entity-model
    /// pass (map geometry, doors, particles, and UI still draw).
    pub fn set_draw_entities(&mut self, draw: bool) {
        self.draw_entities = draw;
    }

    /// Retail `gl_cleartoblack` receiver: `true` clears frames to opaque
    /// black instead of [`BACKGROUND`].
    pub fn set_clear_to_black(&mut self, clear_to_black: bool) {
        self.clear_to_black = clear_to_black;
    }

    pub fn set_ui(&mut self, batches: &[UiBatch]) {
        self.ui_gpu.clear();
        for b in batches {
            if b.quads.is_empty() {
                continue;
            }
            let verts = ui_quads_to_ndc_vertices(&b.quads, self.config.width, self.config.height);
            let vb = upload_buffer(
                &self.device,
                &self.queue,
                "live ui vertices",
                &verts,
                wgpu::BufferUsages::VERTEX,
            );
            let tex_bg = upload_texture(
                &self.device,
                &self.queue,
                &b.texture,
                &self.tp.texture_bgl,
                &self.tp.lm_sampler,
            );
            self.ui_gpu.push((vb, tex_bg, verts.len() as u32));
        }
    }

    /// Uploads world-space billboard [`ParticleBatch`]es (from [`build_particle_batches`])
    /// to be drawn in Pass 4 (depth-tested additive/alpha blending, after
    /// translucent map geometry and before the 2D HUD). Pass `&[]` to clear.
    pub fn set_particles(&mut self, batches: &[ParticleBatch]) {
        self.particles_gpu.clear();
        for b in batches {
            if b.vertices.is_empty() {
                continue;
            }
            let vb = upload_buffer(
                &self.device,
                &self.queue,
                "live particle vertices",
                &b.vertices,
                wgpu::BufferUsages::VERTEX,
            );
            let tex_bg = upload_texture(
                &self.device,
                &self.queue,
                &b.texture,
                &self.tp.texture_bgl,
                &self.tp.lm_sampler,
            );
            self.particles_gpu
                .push((vb, tex_bg, b.vertices.len() as u32, b.additive));
        }
    }

    /// Updates the world transform of the entity model originally passed at
    /// `source_index` in `models` without rebuilding GPU buffers.
    pub fn set_model_transform(&mut self, source_index: usize, transform: Mat4) {
        for m in &mut self.models_gpu {
            if m.source_index == source_index {
                m.transform = transform;
            }
        }
    }

    /// Updates the multiplicative RGBA tint of the entity model originally
    /// passed at `source_index` in `models` (e.g. hit flash / defeat fade).
    pub fn set_model_tint(&mut self, source_index: usize, tint: [f32; 4]) {
        for m in &mut self.models_gpu {
            if m.source_index == source_index {
                m.tint = tint;
            }
        }
    }

    /// Overwrites the GPU vertex buffer of the entity model originally passed
    /// at `source_index` in `models` (for live `.ctc` skeletal animation /
    /// `.lip` lip-sync morph playback without recreating pipelines or bind
    /// groups). The slice length must match the original vertex buffer size.
    pub fn update_model_vertices(&self, source_index: usize, vertices: &[TexturedVertex]) {
        for m in &self.models_gpu {
            if m.source_index == source_index {
                self.queue
                    .write_buffer(&m.vertex_buffer, 0, bytemuck::cast_slice(vertices));
            }
        }
    }

    /// Renders one frame and presents it to the live window.
    ///
    /// `visible_faces`: if `Some`, a static-world draw call is split into
    /// one `draw_indexed` per BSP face and only issued for faces present
    /// in the set (PVS culling) - pass `None` to draw every face
    /// unconditionally (e.g. a map whose `VISIBILITY` lump failed to
    /// decode, or a mesh with no `face_ranges` at all). Returns the
    /// number of static-world draw calls actually issued, for an on-screen
    /// or logged visible/total-faces counter.
    pub fn render(
        &mut self,
        view_proj: Mat4,
        eye: Vec3,
        visible_faces: Option<&HashSet<usize>>,
    ) -> Result<usize, wgpu::SurfaceError> {
        self.render_with_doors(view_proj, eye, visible_faces, &[])
    }

    /// Renders one frame with per-door animated transforms
    /// (`(model_idx, delta_transform)`) and presents it to the live window.
    /// Any door omitted from `door_transforms` renders closed at `Mat4::IDENTITY`.
    pub fn render_with_doors(
        &mut self,
        view_proj: Mat4,
        eye: Vec3,
        visible_faces: Option<&HashSet<usize>>,
        door_transforms: &[(usize, Mat4)],
    ) -> Result<usize, wgpu::SurfaceError> {
        let frame = self.surface.get_current_texture()?;
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        write_object_uniforms(
            &self.queue,
            &self.map_uniform_buffer,
            view_proj,
            [1.0, 1.0, 1.0, 1.0],
            [0.0; 3],
            self.fog,
        );
        write_object_uniforms(
            &self.queue,
            &self.map_uniform_t33,
            view_proj,
            [1.0, 1.0, 1.0, 0.14],
            [0.0; 3],
            self.fog,
        );
        write_object_uniforms(
            &self.queue,
            &self.map_uniform_t66,
            view_proj,
            [1.0, 1.0, 1.0, 0.42],
            [0.0; 3],
            self.fog,
        );
        if let Some(sky) = &self.skybox_gpu {
            write_object_uniforms(
                &self.queue,
                &sky.uniform_buffer,
                view_proj * Mat4::from_translation(eye),
                [1.0, 1.0, 1.0, 1.0],
                [0.0; 3],
                [0.0; 4],
            );
        }
        let door_xform_map: HashMap<usize, Mat4> = door_transforms.iter().copied().collect();
        for d in &self.doors_gpu {
            let mvp = view_proj
                * door_xform_map
                    .get(&d.model_idx)
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
            write_object_uniforms(
                &self.queue,
                &d.uniform_opaque,
                mvp,
                [1.0, 1.0, 1.0, 1.0],
                [0.0; 3],
                self.fog,
            );
            write_object_uniforms(
                &self.queue,
                &d.uniform_t33,
                mvp,
                [1.0, 1.0, 1.0, 0.14],
                [0.0; 3],
                self.fog,
            );
            write_object_uniforms(
                &self.queue,
                &d.uniform_t66,
                mvp,
                [1.0, 1.0, 1.0, 0.42],
                [0.0; 3],
                self.fog,
            );
        }
        for m in &self.models_gpu {
            write_object_uniforms(
                &self.queue,
                &m.uniform_buffer,
                view_proj * m.transform,
                m.tint,
                m.light_bias,
                self.fog,
            );
        }
        if !self.particles_gpu.is_empty() {
            self.queue.write_buffer(
                &self.particle_uniform_buffer,
                0,
                bytemuck::cast_slice(&[view_proj.to_cols_array_2d()]),
            );
        }

        let mut drawn = 0usize;
        let draw_group_faces = |pass: &mut wgpu::RenderPass,
                                group: &DrawGroup,
                                face_ranges: &[(usize, u32, u32)],
                                visible: Option<&HashSet<usize>>,
                                drawn: &mut usize| {
            let group_range = group.index_start..group.index_start + group.index_count;
            match visible {
                None => {
                    pass.draw_indexed(group_range, 0, 0..1);
                    *drawn += 1;
                }
                Some(visible) => {
                    for &(face_index, start, count) in face_ranges {
                        if start < group_range.start
                            || start >= group_range.end
                            || !visible.contains(&face_index)
                        {
                            continue;
                        }
                        pass.draw_indexed(start..start + count, 0, 0..1);
                        *drawn += 1;
                    }
                }
            }
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("live frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(if self.clear_to_black {
                            wgpu::Color {
                                r: 0.0,
                                g: 0.0,
                                b: 0.0,
                                a: 1.0,
                            }
                        } else {
                            BACKGROUND
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            if let Some(sky) = &self.skybox_gpu {
                pass.set_pipeline(&self.tp.skybox_pipeline);
                pass.set_bind_group(0, &sky.obj_bind_group, &[]);
                pass.set_vertex_buffer(0, sky.vertex_buffer.slice(..));
                for (i, fbg) in sky.face_bind_groups.iter().enumerate() {
                    pass.set_bind_group(1, fbg, &[]);
                    let start = (i * 6) as u32;
                    pass.draw(start..start + 6, 0..1);
                }
            }

            pass.set_pipeline(&self.tp.pipeline);
            pass.set_bind_group(0, &self.map_bg_opaque, &[]);
            pass.set_vertex_buffer(0, self.map_vertex_buffer.slice(..));
            pass.set_index_buffer(self.map_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            for group in &self.map_groups {
                if group.alpha < 1.0 {
                    continue;
                }
                pass.set_bind_group(1, &self.map_bind_groups[&group.texture], &[]);
                draw_group_faces(
                    &mut pass,
                    group,
                    &self.face_ranges,
                    visible_faces,
                    &mut drawn,
                );
            }
            for d in &self.doors_gpu {
                pass.set_bind_group(0, &d.bg_opaque, &[]);
                for group in &d.groups {
                    if group.alpha < 1.0 {
                        continue;
                    }
                    pass.set_bind_group(1, &self.map_bind_groups[&group.texture], &[]);
                    pass.draw_indexed(
                        group.index_start..group.index_start + group.index_count,
                        0,
                        0..1,
                    );
                    drawn += 1;
                }
            }

            if self.draw_entities {
                for m in &self.models_gpu {
                    pass.set_bind_group(0, &m.obj_bind_group, &[]);
                    pass.set_bind_group(1, &m.texture_bind_group, &[]);
                    pass.set_vertex_buffer(0, m.vertex_buffer.slice(..));
                    pass.set_index_buffer(m.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..m.index_count, 0, 0..1);
                }
            }

            let any_translucent = self.map_groups.iter().any(|g| g.alpha < 1.0)
                || self
                    .doors_gpu
                    .iter()
                    .any(|d| d.groups.iter().any(|g| g.alpha < 1.0));
            if any_translucent {
                pass.set_pipeline(&self.tp.translucent_pipeline);
                pass.set_vertex_buffer(0, self.map_vertex_buffer.slice(..));
                pass.set_index_buffer(self.map_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                for group in &self.map_groups {
                    if group.alpha >= 1.0 {
                        continue;
                    }
                    let bg = if group.alpha < 0.5 {
                        &self.map_bg_t33
                    } else {
                        &self.map_bg_t66
                    };
                    pass.set_bind_group(0, bg, &[]);
                    pass.set_bind_group(1, &self.map_bind_groups[&group.texture], &[]);
                    draw_group_faces(
                        &mut pass,
                        group,
                        &self.face_ranges,
                        visible_faces,
                        &mut drawn,
                    );
                }
                for d in &self.doors_gpu {
                    for group in &d.groups {
                        if group.alpha >= 1.0 {
                            continue;
                        }
                        let bg = if group.alpha < 0.5 {
                            &d.bg_t33
                        } else {
                            &d.bg_t66
                        };
                        pass.set_bind_group(0, bg, &[]);
                        pass.set_bind_group(1, &self.map_bind_groups[&group.texture], &[]);
                        pass.draw_indexed(
                            group.index_start..group.index_start + group.index_count,
                            0,
                            0..1,
                        );
                        drawn += 1;
                    }
                }
            }

            if !self.particles_gpu.is_empty() {
                pass.set_bind_group(0, &self.particle_uniform_bg, &[]);
                for (vb, tex_bg, vert_count, is_additive) in &self.particles_gpu {
                    pass.set_pipeline(if *is_additive {
                        &self.overlay_pipelines.additive
                    } else {
                        &self.overlay_pipelines.alpha
                    });
                    pass.set_bind_group(1, tex_bg, &[]);
                    pass.set_vertex_buffer(0, vb.slice(..));
                    pass.draw(0..*vert_count, 0..1);
                }
            }

            if !self.ui_gpu.is_empty() {
                pass.set_pipeline(&self.overlay_pipelines.ui);
                pass.set_bind_group(0, &self.ui_uniform_bg, &[]);
                for (vb, tex_bg, vert_count) in &self.ui_gpu {
                    pass.set_bind_group(1, tex_bg, &[]);
                    pass.set_vertex_buffer(0, vb.slice(..));
                    pass.draw(0..*vert_count, 0..1);
                }
            }
        }

        self.queue.submit(Some(encoder.finish()));
        frame.present();
        Ok(drawn)
    }
}
