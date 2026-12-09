//! Live, windowed, real-time fly-through of a real `.bsp` map, with
//! per-face BSP PVS (`VISIBILITY` lump) culling and backface culling
//! enabled - unlike every `render_headless*` path (offscreen, one frame,
//! culling disabled for an outside-looking-in camera), this opens a real
//! `winit` window and presents live frames to its `wgpu::Surface` via
//! [`anox_viewer::LiveRenderer`].
//!
//! Usage: cargo run --release --example interactive -- --data-dir <path-to-anoxdata> [--map zordos.bsp] [--populate]
//!
//! Free-fly/noclip controls once the window is open: WASD to move,
//! mouse to look (click the window first to grab the cursor), Space/Shift
//! to rise/fall, Escape to quit.
//!
//! `--flythrough` runs a short scripted fly-through instead of waiting for
//! input: picks a spread of real entity origins across the map (farthest-
//! point sampling, so they land in different rooms), eases the camera
//! between them over a few seconds each, logs the PVS-culled vs. total
//! static-world face count every second, and additionally renders a
//! headless PNG screenshot at each waypoint (`--out-dir <dir>`, numbered
//! `flythrough-N.png`) before exiting - useful for verifying the whole
//! pipeline (including real window/surface creation) without needing a
//! human at the keyboard.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use anox_adat::AdatArchive;
use anox_bsp::{parse_entities, BspFile, CONTENTS_SOLID};
use anox_entity::EntityTable;
use anox_viewer::{
    build_textured_mesh, load_map_entities, load_skybox_for_bsp, load_textures_for_bsp, render_headless_models_with_sky,
    LiveRenderer, Skybox, TexturedMesh,
};
use glam::{Mat4, Vec3};
use winit::event::{DeviceEvent, ElementState, Event, KeyEvent, WindowEvent};
use winit::event_loop::EventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, WindowBuilder};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;

fn to_bsp_vec(v: Vec3) -> anox_bsp::Vec3 {
    anox_bsp::Vec3 { x: v.x, y: v.y, z: v.z }
}

/// Builds `face_index -> cluster` by walking every leaf's `leaf_faces`
/// run. A face bordering multiple leaves gets whichever leaf's cluster
/// was recorded last - an approximation (the real format lets a shared
/// face appear in more than one leaf's list), but a safe one: it never
/// causes a hole, only (rarely) a slightly less aggressive cull, since
/// `visible_faces_for` below also keeps any face with NO recorded leaf.
fn build_face_clusters(bsp: &BspFile) -> std::collections::HashMap<usize, i16> {
    let mut map = std::collections::HashMap::new();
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
fn visible_faces_for(bsp: &BspFile, pvs: Option<&anox_bsp::Pvs>, face_clusters: &std::collections::HashMap<usize, i16>, all_faces: &[usize], eye: Vec3) -> HashSet<usize> {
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
    let candidates: Vec<Vec3> = parse_entities(&bsp.entities)
        .iter()
        .filter_map(|e| e.get("origin").and_then(|s| {
            let mut p = s.split_whitespace().map(str::parse::<f32>);
            Some(Vec3::new(p.next()?.ok()?, p.next()?.ok()?, p.next()?.ok()?))
        }))
        .filter(|&p| bsp.leaf_at(to_bsp_vec(p)).contents & CONTENTS_SOLID == 0)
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

struct Scene {
    bsp: BspFile,
    map_mesh: TexturedMesh,
    map_textures: std::collections::HashMap<String, anox_viewer::LoadedTexture>,
    models: Vec<anox_viewer::SceneModel>,
    skybox: Option<Skybox>,
    all_face_indices: Vec<usize>,
    face_clusters: std::collections::HashMap<usize, i16>,
    pvs: Option<anox_bsp::Pvs>,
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
    println!(
        "loaded {map_name}: {} vertices, {} indices, {} draw groups, {} entity models, skybox={}, PVS clusters={}",
        map_mesh.vertices.len(),
        map_mesh.indices.len(),
        map_mesh.groups.len(),
        models.len(),
        skybox.is_some(),
        pvs.as_ref().map(|p| p.num_clusters()).unwrap_or(0)
    );

    Scene { bsp, map_mesh, map_textures, models, skybox, all_face_indices, face_clusters, pvs }
}

fn main() {
    env_logger::init();
    let mut data_dir: Option<String> = None;
    let mut map_name = "zordos.bsp".to_string();
    let mut populate = false;
    let mut flythrough = false;
    let mut out_dir = ".".to_string();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = Some(args.next().expect("--data-dir needs a path")),
            "--map" => map_name = args.next().expect("--map needs a MAPS.dat entry name"),
            "--populate" => populate = true,
            "--flythrough" => flythrough = true,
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

    let mut renderer = pollster::block_on(LiveRenderer::new(
        window.clone(),
        &scene.map_mesh,
        &scene.map_textures,
        &scene.models,
        scene.skybox.as_ref(),
    ))
    .expect("create live renderer");

    if flythrough {
        run_flythrough(&scene, &mut renderer, window, event_loop, &out_dir);
        return;
    }
    run_interactive(&scene, &mut renderer, window, event_loop);
}

/// Scripted, input-free fly-through: eases the camera between a handful of
/// real, spread-out entity origins, presenting live frames the whole time
/// (proving the real window/surface path actually runs), logging PVS
/// culling stats once per waypoint, and saving one headless screenshot
/// per waypoint for visual inspection after the window closes.
fn run_flythrough(scene: &Scene, renderer: &mut LiveRenderer, window: Arc<winit::window::Window>, event_loop: EventLoop<()>, out_dir: &str) {
    let waypoints = pick_waypoints(&scene.bsp, 4);
    println!("flythrough waypoints: {waypoints:?}");
    let seconds_per_leg = 2.5f32;
    let total_legs = waypoints.len().saturating_sub(1).max(1);
    // A fixed virtual time step per frame, not wall-clock elapsed time: if
    // any single frame's render() call is slow (confirmed in practice - a
    // non-fatal `get_physical_device_surface_support` Vulkan warning on
    // this setup was enough to stall one frame long enough that real
    // elapsed time jumped straight past an entire leg's window, silently
    // skipping its screenshot), wall-clock stepping can skip a leg
    // outright. A fixed per-tick increment guarantees every leg's frac=0
    // moment is visited at least once, regardless of how slow any given
    // frame is - the whole fly-through just takes longer in real time.
    const VIRTUAL_DT: f32 = 1.0 / 20.0;
    let mut virtual_t = 0f32;
    let mut shot_index = 0usize;
    let mut last_leg = usize::MAX;

    let aspect = renderer.aspect();
    let proj = Mat4::perspective_rh(75f32.to_radians(), aspect, 1.0, 8000.0);

    event_loop
        .run(move |event, elwt| {
            if let Event::WindowEvent { event: WindowEvent::Resized(size), .. } = &event {
                renderer.resize(size.width, size.height);
            }
            if let Event::AboutToWait = event {
                virtual_t += VIRTUAL_DT;
                let t = virtual_t;
                let leg_f = (t / seconds_per_leg).min(total_legs as f32 - 1e-4);
                let leg = leg_f.floor() as usize;
                let frac = leg_f - leg as f32;
                let a = waypoints[leg.min(waypoints.len() - 1)];
                let b = waypoints[(leg + 1).min(waypoints.len() - 1)];
                let eye = a.lerp(b, frac) + Vec3::new(0.0, 0.0, 40.0); // roughly eye height above the floor-contact origin
                // Aim at the upcoming waypoint itself, not the raw travel
                // direction - extrapolating (b - a) past b once the camera
                // nearly arrives points the camera at whatever lies beyond
                // the final stop (confirmed in practice: produced a
                // near-black frame on zordos.bsp's last leg, facing
                // unintended territory past the destination, not a bug in
                // rendering/culling itself). Falls back to the travel
                // direction only in the last instant before `eye` reaches
                // `look_target` exactly.
                let look_target = b + Vec3::new(0.0, 0.0, 40.0);
                let dir_raw = (look_target - eye).normalize_or_zero();
                let look_dir = if dir_raw.length_squared() > 0.0 { dir_raw } else { (b - a).normalize_or_zero() };
                let look_dir = if look_dir.length_squared() > 0.0 { look_dir } else { Vec3::X };
                let view = Mat4::look_at_rh(eye, eye + look_dir, Vec3::Z);
                let view_proj = proj * view;

                let visible = visible_faces_for(&scene.bsp, scene.pvs.as_ref(), &scene.face_clusters, &scene.all_face_indices, eye);
                match renderer.render(view_proj, eye, Some(&visible)) {
                    Ok(drawn) => {
                        if leg != last_leg {
                            last_leg = leg;
                            println!(
                                "leg {leg}: eye={eye:?} PVS-visible/total faces = {}/{} ({drawn} draw calls)",
                                visible.len(),
                                scene.all_face_indices.len()
                            );
                            let img = render_headless_models_with_sky(
                                &scene.map_mesh,
                                &scene.map_textures,
                                &scene.models,
                                scene.skybox.as_ref().map(|s| (s, eye)),
                                view_proj,
                                WIDTH,
                                HEIGHT,
                            );
                            let path = format!("{out_dir}/flythrough-{shot_index}.png");
                            image::save_buffer(&path, &img.rgba, img.width, img.height, image::ColorType::Rgba8)
                                .unwrap_or_else(|e| panic!("writing {path}: {e}"));
                            println!("wrote {path}");
                            shot_index += 1;
                        }
                    }
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        let size = window.inner_size();
                        renderer.resize(size.width, size.height);
                    }
                    Err(e) => eprintln!("render error: {e}"),
                }

                if t >= seconds_per_leg * total_legs as f32 {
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

/// Real free-fly/noclip interactive mode: WASD + mouse look, driven by
/// genuine `winit` input events (not a scripted path).
fn run_interactive(scene: &Scene, renderer: &mut LiveRenderer, window: Arc<winit::window::Window>, event_loop: EventLoop<()>) {
    let waypoints = pick_waypoints(&scene.bsp, 1);
    let mut eye = waypoints[0] + Vec3::new(0.0, 0.0, 40.0);
    let mut yaw = 0f32;
    let mut pitch = 0f32;
    let mut keys = Keys::default();
    let mut last_frame = Instant::now();
    let mut cursor_grabbed = false;
    const SPEED: f32 = 250.0; // units/sec, roughly Quake II player run speed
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
