//! Renders a BSP map's static geometry to a PNG via a headless wgpu device.
//!
//! Usage: cargo run --example render_headless -- --bsp <path> --out <path>
//! `--bsp` defaults to anox-bsp's smallest real-map fixture. Untextured,
//! flat-lit output in this mode (the original v1 behavior, unchanged).
//!
//! With a live `anoxdata` directory, real textures are sampled instead:
//! cargo run --example render_headless -- --data-dir <path-to-anoxdata> --map zordos.bsp --out <path>
//! `--map` (a `MAPS.dat` entry name) defaults to `zordos.bsp`; `--bsp` is
//! ignored when `--data-dir` is given.
//!
//! With `--data-dir`, a `.md2` model is also placed into the scene by
//! default (disable with `--no-model`), at the map's `info_player_start`
//! entity origin: `--model <MODELS.dat entry>` overrides which model
//! (default `objects\health_box.md2`).
//!
//! Pass `--populate` with `--data-dir` to instead load `MODELS.dat :: entity.dat`
//! and render every resolvable `.md2`/`.mda` prop and NPC entity defined in the
//! map's `ENTITIES` lump. Optional `--eye x,y,z` and `--look-at x,y,z` override
//! the camera explicitly.

use std::path::PathBuf;

use anox_adat::AdatArchive;
use anox_bsp::{find_entity_origin, parse_entities, BspFile};
use anox_entity::EntityTable;
use anox_md2::Md2Model;
use anox_viewer::{
    bounding_box, build_mesh, build_model_mesh, build_textured_mesh, camera_view_proj, find_vantage, load_map_entities,
    load_md2_skin, load_textures_for_bsp, place_on_floor, render_headless, render_headless_models,
    render_headless_scene, render_headless_textured, DrawGroup, LoadedTexture, TexturedMesh,
};
use glam::{Mat4, Vec3};

fn parse_csv_vec3(s: &str) -> Vec3 {
    let parts: Vec<f32> = s
        .split(',')
        .map(|p| p.trim().parse::<f32>().unwrap_or_else(|e| panic!("invalid float {p:?} in {s:?}: {e}")))
        .collect();
    assert_eq!(parts.len(), 3, "expected x,y,z in {s:?}");
    Vec3::new(parts[0], parts[1], parts[2])
}

fn default_bsp_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-bsp/tests/fixtures/zordos.bsp")
}

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;

fn main() {
    env_logger::init();
    let mut bsp_path = default_bsp_path();
    let mut out_path: Option<PathBuf> = None;
    let mut data_dir: Option<String> = None;
    let mut map_name = "zordos.bsp".to_string();
    let mut model_name = "objects\\health_box.md2".to_string();
    let mut with_model = true;
    let mut populate = false;
    let mut closeup = false;
    let mut model_only = false;
    let mut custom_eye: Option<Vec3> = None;
    let mut custom_look_at: Option<Vec3> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bsp" => bsp_path = PathBuf::from(args.next().expect("--bsp needs a path")),
            "--out" => out_path = Some(PathBuf::from(args.next().expect("--out needs a path"))),
            "--data-dir" => data_dir = Some(args.next().expect("--data-dir needs a path")),
            "--map" => map_name = args.next().expect("--map needs a MAPS.dat entry name"),
            "--model" => model_name = args.next().expect("--model needs a MODELS.dat entry name"),
            "--no-model" => with_model = false,
            "--populate" => populate = true,
            "--closeup" => closeup = true,
            "--model-only" => model_only = true,
            "--eye" => custom_eye = Some(parse_csv_vec3(&args.next().expect("--eye needs x,y,z"))),
            "--look-at" => custom_look_at = Some(parse_csv_vec3(&args.next().expect("--look-at needs x,y,z"))),
            other => panic!("unknown argument: {other}"),
        }
    }
    let out_path = out_path.expect("--out <path> is required");

    let image = if model_only {
        // Isolates just the model (no map geometry at all), auto-framed
        // on its own local bounding box - a clean, unambiguous visual
        // check of the model-rendering pipeline on its own, independent
        // of whether a given in-map placement happens to have a clear
        // sightline (it may not: `info_player_start` entities are
        // sometimes in tight nooks with nearby map geometry occluding
        // most viewing angles).
        let data_dir = data_dir.expect("--model-only requires --data-dir (to load MODELS.dat)");
        let mut models_archive =
            AdatArchive::open(format!("{data_dir}/MODELS.dat")).unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
        let model_bytes =
            models_archive.extract(&model_name).unwrap_or_else(|e| panic!("extracting {model_name} from MODELS.dat: {e}"));
        let model = Md2Model::parse(&model_bytes).unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
        let skin = load_md2_skin(&model_name, &model, &mut models_archive)
            .unwrap_or_else(|| panic!("{model_name}: no resolvable/decodable skin"));

        let model_mesh = build_model_mesh(&model, 0);
        println!(
            "built model mesh: {} vertices, {} indices ({} triangles)",
            model_mesh.vertices.len(),
            model_mesh.indices.len(),
            model_mesh.indices.len() / 3
        );

        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for v in &model_mesh.vertices {
            let p = Vec3::from(v.position);
            min = min.min(p);
            max = max.max(p);
        }
        println!("model local bounds: {min:?} .. {max:?}");
        let view_proj = camera_view_proj(min, max, WIDTH as f32 / HEIGHT as f32);

        let mesh = TexturedMesh {
            vertices: model_mesh.vertices,
            indices: model_mesh.indices.clone(),
            groups: vec![DrawGroup {
                texture: Some("model".to_string()),
                alpha: 1.0,
                index_start: 0,
                index_count: model_mesh.indices.len() as u32,
            }],
            lightmap: LoadedTexture::white_1x1(),
        };
        let textures = [("model".to_string(), skin)].into_iter().collect();
        render_headless_textured(&mesh, &textures, view_proj, WIDTH, HEIGHT)
    } else if let Some(data_dir) = data_dir {
        let mut maps = AdatArchive::open(format!("{data_dir}/MAPS.dat")).unwrap_or_else(|e| panic!("opening MAPS.dat: {e}"));
        let raw = maps.extract(&map_name).unwrap_or_else(|e| panic!("extracting {map_name} from MAPS.dat: {e}"));
        let bsp = BspFile::parse(&raw).unwrap_or_else(|e| panic!("parsing {map_name}: {e}"));

        let mut textures_archive =
            AdatArchive::open(format!("{data_dir}/TEXTURES.dat")).unwrap_or_else(|e| panic!("opening TEXTURES.dat: {e}"));
        let textures = load_textures_for_bsp(&bsp, &mut textures_archive);
        println!("loaded {} textures ({} unique names referenced)", textures.len(), {
            let mut names: Vec<_> = bsp.texinfo.iter().map(|t| t.texture.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            names.len()
        });

        let mesh = build_textured_mesh(&bsp, &textures);
        println!(
            "built textured mesh: {} vertices, {} indices ({} triangles), {} draw groups",
            mesh.vertices.len(),
            mesh.indices.len(),
            mesh.indices.len() / 3,
            mesh.groups.len()
        );

        let (min, max) = bounding_box(&bsp);
        println!("worldspawn bounds: {min:?} .. {max:?}");
        let view_proj = if let (Some(eye), Some(target)) = (custom_eye, custom_look_at) {
            let view = Mat4::look_at_rh(eye, target, Vec3::Z);
            let proj = Mat4::perspective_rh(70f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 4000.0);
            println!("custom camera eye {eye:?} looking at {target:?}");
            proj * view
        } else {
            camera_view_proj(min, max, WIDTH as f32 / HEIGHT as f32)
        };

        if populate {
            let mut models_archive =
                AdatArchive::open(format!("{data_dir}/MODELS.dat")).unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
            let entity_raw = models_archive.extract("entity.dat").unwrap_or_else(|e| panic!("extracting entity.dat: {e}"));
            let table = EntityTable::parse(&entity_raw).unwrap_or_else(|e| panic!("parsing entity.dat: {e}"));
            let scene_models = load_map_entities(&bsp, &table, &mut models_archive, &mut textures_archive);
            println!("populated {} entity models from entity.dat ({} defs)", scene_models.len(), table.len());

            let scene_view_proj = if custom_eye.is_some() && custom_look_at.is_some() {
                view_proj
            } else if closeup {
                let entities = parse_entities(&bsp.entities);
                let start = find_entity_origin(&entities, "info_player_start")
                    .map(|o| Vec3::new(o.x, o.y, o.z))
                    .unwrap_or((min + max) * 0.5);
                let eye = start + Vec3::new(0.0, 0.0, 48.0);
                // Look toward the average position of populated models (or map center).
                let target = if !scene_models.is_empty() {
                    let sum: Vec3 = scene_models.iter().map(|m| m.transform.w_axis.truncate()).sum();
                    sum / scene_models.len() as f32
                } else {
                    (min + max) * 0.5
                };
                println!("populated closeup eye {eye:?} looking at {target:?}");
                let view = Mat4::look_at_rh(eye, target, Vec3::Z);
                let proj = Mat4::perspective_rh(70f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 4000.0);
                proj * view
            } else {
                view_proj
            };

            render_headless_models(&mesh, &textures, &scene_models, scene_view_proj, WIDTH, HEIGHT)
        } else if with_model {
            let entities = parse_entities(&bsp.entities);
            let origin = find_entity_origin(&entities, "info_player_start")
                .unwrap_or_else(|| panic!("no info_player_start entity with a parseable origin in {map_name}"));
            println!("placing model {model_name:?} at info_player_start origin {origin:?}");

            let mut models_archive =
                AdatArchive::open(format!("{data_dir}/MODELS.dat")).unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
            let model_bytes =
                models_archive.extract(&model_name).unwrap_or_else(|e| panic!("extracting {model_name} from MODELS.dat: {e}"));
            let model = Md2Model::parse(&model_bytes).unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
            let skin = load_md2_skin(&model_name, &model, &mut models_archive)
                .unwrap_or_else(|| panic!("{model_name}: no resolvable/decodable skin"));

            let model_mesh = build_model_mesh(&model, 0);
            println!("built model mesh: {} vertices, {} indices ({} triangles)", model_mesh.vertices.len(), model_mesh.indices.len(), model_mesh.indices.len() / 3);

            let origin = Vec3::new(origin.x, origin.y, origin.z);
            // The entity origin is a floor-contact point, but an .md2's
            // local mesh pivot isn't guaranteed to be at its own base (see
            // `place_on_floor` docs) - placing it with a bare translation
            // can bury the whole model underground, invisible behind the
            // floor's depth buffer.
            let model_transform = place_on_floor(&model_mesh, origin);

            let scene_view_proj = if closeup {
                // A generic bbox auto-framer (as used for the whole-map
                // shot) doesn't work for a small in-room object, and a
                // blind fixed offset risks landing the eye inside nearby
                // wall/floor geometry (confirmed in practice - an earlier
                // fixed-offset attempt did exactly that, producing a
                // screen-filling blurry close-up of a single wall texture
                // instead of a room view). Use the BSP's own solidity data
                // to find a nearby point that's genuinely open space with
                // a clear sightline back to the origin instead. Bias the
                // distance by the model's own size so e.g. a barrel-sized
                // prop doesn't end up with the camera almost inside it.
                let mut model_min = Vec3::splat(f32::MAX);
                let mut model_max = Vec3::splat(f32::MIN);
                for v in &model_mesh.vertices {
                    let p = Vec3::from(v.position);
                    model_min = model_min.min(p);
                    model_max = model_max.max(p);
                }
                let min_distance = (model_max - model_min).length().max(24.0) * 3.0;
                let eye =
                    find_vantage(&bsp, origin, min_distance).unwrap_or(origin + Vec3::new(60.0, 60.0, 150.0));
                let view = Mat4::look_at_rh(eye, origin, Vec3::Z);
                let proj = Mat4::perspective_rh(70f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 4000.0);
                println!("closeup eye {eye:?} looking at origin {origin:?}");
                proj * view
            } else {
                view_proj
            };

            render_headless_scene(&mesh, &textures, &model_mesh, &skin, model_transform, scene_view_proj, WIDTH, HEIGHT)
        } else {
            render_headless_textured(&mesh, &textures, view_proj, WIDTH, HEIGHT)
        }
    } else {
        let raw = std::fs::read(&bsp_path).unwrap_or_else(|e| panic!("reading {}: {e}", bsp_path.display()));
        let bsp = BspFile::parse(&raw).unwrap_or_else(|e| panic!("parsing {}: {e}", bsp_path.display()));

        let mesh = build_mesh(&bsp);
        println!("built mesh: {} vertices, {} indices ({} triangles)", mesh.vertices.len(), mesh.indices.len(), mesh.indices.len() / 3);

        let (min, max) = bounding_box(&bsp);
        println!("worldspawn bounds: {min:?} .. {max:?}");
        let view_proj = camera_view_proj(min, max, WIDTH as f32 / HEIGHT as f32);

        render_headless(&mesh, view_proj, WIDTH, HEIGHT)
    };

    let frac = image.non_background_fraction(image.background_sample());
    println!("non-background pixel fraction: {:.4}", frac);

    image::save_buffer(&out_path, &image.rgba, image.width, image.height, image::ColorType::Rgba8)
        .unwrap_or_else(|e| panic!("writing {}: {e}", out_path.display()));
    println!("wrote {}", out_path.display());
}
