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
//! and render every resolvable `.md2`/`.mda`/`.ctc` prop and NPC entity defined
//! in the map's `ENTITIES` lump. Optional `--eye x,y,z` and `--look-at x,y,z`
//! override the camera explicitly, `--frame N` selects a model animation frame,
//! and repeatable `--place <model@x,y,z,yaw>` places additional `.ctc`/`.md2`
//! models (floor-aligned to `z`) into a `--populate` scene.
//!
//! For `.ctc` models (in `--model-only`, `--model`, or `--place`), `--anim
//! <sequence name>` (e.g. `talk_a`) plus `--anim-t <0.0..=1.0>` selects a pose
//! within a named animation sequence instead of a single absolute `--frame`
//! index, and `--morph <name> --morph-weight <0.0..=1.0>` blends one facial
//! morph target onto the result.

use std::path::PathBuf;

use anox_adat::AdatArchive;
use anox_bsp::{find_entity_origin, parse_entities, BspFile};
use anox_ctc::CtcModel;
use anox_entity::EntityTable;
use anox_md2::Md2Model;
use anox_viewer::{
    bounding_box, build_ctc_meshes_animated, build_ctc_meshes_at_frame, build_ctc_textured_mesh, build_mesh,
    build_model_mesh, build_textured_mesh, camera_view_proj, entity_transform, find_vantage, load_ctc_skins,
    load_map_entities, load_md2_skin, load_skybox_for_bsp, load_textures_for_bsp, model_parts_bounds, place_on_floor,
    render_headless, render_headless_models_with_sky, render_headless_scene, render_headless_textured, DrawGroup,
    LoadedTexture, ModelMesh, SceneModel, TexturedMesh,
};
use glam::{Mat4, Vec3};

/// Resolves which pose to render a `.ctc` model in: if `--anim` was given,
/// looks up that named sequence (case-insensitive; panics with the
/// available names if not found) and evaluates it at normalized time
/// `anim_t` via [`build_ctc_meshes_animated`], optionally blending a named
/// `--morph` target at `morph_weight`; otherwise falls back to the plain
/// absolute `--frame` index via [`build_ctc_meshes_at_frame`] (the
/// pre-existing behavior, unchanged when `--anim` isn't passed).
#[allow(clippy::too_many_arguments)]
fn ctc_parts_for(
    model: &CtcModel,
    frame_index: usize,
    anim_name: Option<&str>,
    anim_t: f32,
    morph_name: Option<&str>,
    morph_weight: f32,
) -> Vec<(usize, ModelMesh)> {
    let Some(anim_name) = anim_name else {
        return build_ctc_meshes_at_frame(model, frame_index);
    };
    let seqs = model.animations();
    let seq = seqs.iter().find(|s| s.name.eq_ignore_ascii_case(anim_name)).unwrap_or_else(|| {
        panic!("--anim {anim_name:?} not found; available: {:?}", seqs.iter().map(|s| &s.name).collect::<Vec<_>>())
    });
    let morphs = model.morph_targets();
    let morph = morph_name.map(|name| {
        morphs.iter().find(|m| m.name.eq_ignore_ascii_case(name)).unwrap_or_else(|| {
            panic!("--morph {name:?} not found; available: {:?}", morphs.iter().map(|m| &m.name).collect::<Vec<_>>())
        })
    });
    build_ctc_meshes_animated(model, seq, anim_t, morph.map(|m| (m, morph_weight)))
}

fn parse_csv_vec3(s: &str) -> Vec3 {
    let parts: Vec<f32> = s
        .split(',')
        .map(|p| p.trim().parse::<f32>().unwrap_or_else(|e| panic!("invalid float {p:?} in {s:?}: {e}")))
        .collect();
    assert_eq!(parts.len(), 3, "expected x,y,z in {s:?}");
    Vec3::new(parts[0], parts[1], parts[2])
}

fn parse_place_spec(s: &str) -> (String, Vec3, f32) {
    let (model, coords) = s
        .rsplit_once('@')
        .unwrap_or_else(|| panic!("--place expects <model@x,y,z,yaw>, got {s:?}"));
    let parts: Vec<f32> = coords
        .split(',')
        .map(|p| p.trim().parse::<f32>().unwrap_or_else(|e| panic!("invalid float {p:?} in {s:?}: {e}")))
        .collect();
    assert!(parts.len() == 3 || parts.len() == 4, "expected x,y,z[,yaw] in {s:?}");
    let yaw = parts.get(3).copied().unwrap_or(0.0);
    (model.to_string(), Vec3::new(parts[0], parts[1], parts[2]), yaw)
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
    let mut frame_index: usize = 0;
    let mut custom_eye: Option<Vec3> = None;
    let mut custom_look_at: Option<Vec3> = None;
    let mut placements: Vec<(String, Vec3, f32)> = Vec::new();
    let mut anim_name: Option<String> = None;
    let mut anim_t: f32 = 0.0;
    let mut morph_name: Option<String> = None;
    let mut morph_weight: f32 = 1.0;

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
            "--frame" => frame_index = args.next().expect("--frame needs a number").parse().expect("valid usize for --frame"),
            "--eye" => custom_eye = Some(parse_csv_vec3(&args.next().expect("--eye needs x,y,z"))),
            "--look-at" => custom_look_at = Some(parse_csv_vec3(&args.next().expect("--look-at needs x,y,z"))),
            "--place" => placements.push(parse_place_spec(&args.next().expect("--place needs model@x,y,z[,yaw]"))),
            "--anim" => anim_name = Some(args.next().expect("--anim needs a sequence name")),
            "--anim-t" => anim_t = args.next().expect("--anim-t needs a float").parse().expect("valid f32 for --anim-t"),
            "--morph" => morph_name = Some(args.next().expect("--morph needs a morph target name")),
            "--morph-weight" => {
                morph_weight = args.next().expect("--morph-weight needs a float").parse().expect("valid f32 for --morph-weight")
            }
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

        let (mesh, textures) = if model_name.to_lowercase().ends_with(".ctc") {
            let model = CtcModel::parse(&model_bytes).unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
            let skins = load_ctc_skins(&model_name, &model, &mut models_archive);
            println!(
                "loaded CTC model {model_name}: {} verts, {} tris, {} skins ({} decoded), {} skeleton bones, {} keyframes",
                model.vertices().len(),
                model.num_triangles(),
                model.skins.len(),
                skins.len(),
                model.skeleton_bones().len(),
                model.num_keyframes(),
            );
            if frame_index == 0 && anim_name.is_none() {
                build_ctc_textured_mesh(&model, &skins)
            } else {
                let parts = ctc_parts_for(&model, frame_index, anim_name.as_deref(), anim_t, morph_name.as_deref(), morph_weight);
                let mut vertices = Vec::new();
                let mut indices = Vec::new();
                let mut groups = Vec::new();
                let mut tex_map = std::collections::HashMap::new();
                for (skin_idx, part) in parts {
                    let base_v = vertices.len() as u32;
                    let index_start = indices.len() as u32;
                    vertices.extend(part.vertices);
                    indices.extend(part.indices.into_iter().map(|i| base_v + i));
                    let index_count = indices.len() as u32 - index_start;
                    let key = format!("skin_{skin_idx}");
                    let texture = if let Some(t) = skins.get(&skin_idx) {
                        tex_map.insert(key.clone(), t.clone());
                        Some(key)
                    } else {
                        None
                    };
                    groups.push(DrawGroup { texture, alpha: 1.0, index_start, index_count });
                }
                (TexturedMesh { vertices, indices, groups, lightmap: LoadedTexture::white_1x1(), face_ranges: Vec::new(), doors: Vec::new() }, tex_map)
            }
        } else {
            let model = Md2Model::parse(&model_bytes).unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
            let skin = load_md2_skin(&model_name, &model, &mut models_archive)
                .unwrap_or_else(|| panic!("{model_name}: no resolvable/decodable skin"));
            let model_mesh = build_model_mesh(&model, frame_index.min(model.frames.len().saturating_sub(1)));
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
                face_ranges: Vec::new(),
                doors: Vec::new(),
            };
            let textures = [("model".to_string(), skin)].into_iter().collect();
            (mesh, textures)
        };

        println!(
            "built model mesh: {} vertices, {} indices ({} triangles), {} draw groups",
            mesh.vertices.len(),
            mesh.indices.len(),
            mesh.indices.len() / 3,
            mesh.groups.len(),
        );

        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for v in &mesh.vertices {
            let p = Vec3::from(v.position);
            min = min.min(p);
            max = max.max(p);
        }
        println!("model local bounds: {min:?} .. {max:?}");
        let view_proj = if let (Some(eye), Some(target)) = (custom_eye, custom_look_at) {
            let size = (max - min).length().max(1.0);
            let view = Mat4::look_at_rh(eye, target, Vec3::Z);
            let proj = Mat4::perspective_rh(45f32.to_radians(), WIDTH as f32 / HEIGHT as f32, (size * 0.01).max(0.1), size * 10.0);
            println!("custom camera eye {eye:?} looking at {target:?}");
            proj * view
        } else {
            camera_view_proj(min, max, WIDTH as f32 / HEIGHT as f32)
        };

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

        let skybox = AdatArchive::open(format!("{data_dir}/GRAPHICS.dat"))
            .ok()
            .and_then(|mut ga| load_skybox_for_bsp(&bsp, &mut ga));
        if let Some(ref sky) = skybox {
            println!("loaded skybox {:?}", sky.name);
        }

        let (min, max) = bounding_box(&bsp);
        println!("worldspawn bounds: {min:?} .. {max:?}");
        let default_eye = {
            let center = (min + max) * 0.5;
            let size = (max - min).length().max(1.0);
            center + Vec3::new(1.0, 1.0, 0.6).normalize() * size * 1.5
        };
        let (view_proj, base_eye) = if let (Some(eye), Some(target)) = (custom_eye, custom_look_at) {
            let view = Mat4::look_at_rh(eye, target, Vec3::Z);
            let proj = Mat4::perspective_rh(70f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 4000.0);
            println!("custom camera eye {eye:?} looking at {target:?}");
            (proj * view, eye)
        } else {
            (camera_view_proj(min, max, WIDTH as f32 / HEIGHT as f32), default_eye)
        };

        if populate {
            let mut models_archive =
                AdatArchive::open(format!("{data_dir}/MODELS.dat")).unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
            let entity_raw = models_archive.extract("entity.dat").unwrap_or_else(|e| panic!("extracting entity.dat: {e}"));
            let table = EntityTable::parse(&entity_raw).unwrap_or_else(|e| panic!("parsing entity.dat: {e}"));
            let mut scene_models = load_map_entities(&bsp, &table, &mut models_archive, &mut textures_archive);
            println!("populated {} entity models from entity.dat ({} defs)", scene_models.len(), table.len());

            for (pm_name, pm_pos, pm_yaw) in &placements {
                let bytes = models_archive
                    .extract(pm_name)
                    .unwrap_or_else(|e| panic!("extracting placed {pm_name}: {e}"));
                if pm_name.to_lowercase().ends_with(".ctc") {
                    let model = CtcModel::parse(&bytes).unwrap_or_else(|e| panic!("parsing {pm_name}: {e}"));
                    let skins = load_ctc_skins(pm_name, &model, &mut models_archive);
                    let parts = ctc_parts_for(&model, frame_index, anim_name.as_deref(), anim_t, morph_name.as_deref(), morph_weight);
                    let (pmin, _) = model_parts_bounds(&parts);
                    let xform = entity_transform(*pm_pos - Vec3::new(0.0, 0.0, pmin.z), Vec3::new(0.0, *pm_yaw, 0.0), Vec3::ONE);
                    for (skin_idx, part_mesh) in parts {
                        scene_models.push(SceneModel {
                            mesh: part_mesh,
                            texture: skins.get(&skin_idx).cloned().unwrap_or_else(LoadedTexture::white_1x1),
                            transform: xform,
                            tint: [1.0, 1.0, 1.0, 1.0],
                            light_bias: [0.0; 3],
                        });
                    }
                } else {
                    let model = Md2Model::parse(&bytes).unwrap_or_else(|e| panic!("parsing {pm_name}: {e}"));
                    let skin = load_md2_skin(pm_name, &model, &mut models_archive).unwrap_or_else(LoadedTexture::white_1x1);
                    let part_mesh = build_model_mesh(&model, frame_index.min(model.frames.len().saturating_sub(1)));
                    let mut min_z = f32::MAX;
                    for v in &part_mesh.vertices {
                        min_z = min_z.min(v.position[2]);
                    }
                    let xform = entity_transform(*pm_pos - Vec3::new(0.0, 0.0, min_z), Vec3::new(0.0, *pm_yaw, 0.0), Vec3::ONE);
                    scene_models.push(SceneModel {
                        mesh: part_mesh,
                        texture: skin,
                        transform: xform,
                        tint: [1.0, 1.0, 1.0, 1.0],
                        light_bias: [0.0; 3],
                    });
                }
                println!("placed {pm_name} at {pm_pos:?} yaw={pm_yaw}");
            }

            let (scene_view_proj, scene_eye) = if custom_eye.is_some() && custom_look_at.is_some() {
                (view_proj, base_eye)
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
                (proj * view, eye)
            } else {
                (view_proj, base_eye)
            };

            render_headless_models_with_sky(
                &mesh,
                &textures,
                &scene_models,
                skybox.as_ref().map(|s| (s, scene_eye)),
                scene_view_proj,
                WIDTH,
                HEIGHT,
            )
        } else if with_model {
            let entities = parse_entities(&bsp.entities);
            let origin = find_entity_origin(&entities, "info_player_start")
                .unwrap_or_else(|| panic!("no info_player_start entity with a parseable origin in {map_name}"));
            println!("placing model {model_name:?} at info_player_start origin {origin:?}");

            let mut models_archive =
                AdatArchive::open(format!("{data_dir}/MODELS.dat")).unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
            let model_bytes =
                models_archive.extract(&model_name).unwrap_or_else(|e| panic!("extracting {model_name} from MODELS.dat: {e}"));
            let origin = Vec3::new(origin.x, origin.y, origin.z);

            if model_name.to_lowercase().ends_with(".ctc") {
                let model = CtcModel::parse(&model_bytes).unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
                let skins = load_ctc_skins(&model_name, &model, &mut models_archive);
                let parts = ctc_parts_for(&model, frame_index, anim_name.as_deref(), anim_t, morph_name.as_deref(), morph_weight);
                let (model_min, model_max) = model_parts_bounds(&parts);
                let model_transform = Mat4::from_translation(origin - Vec3::new(0.0, 0.0, model_min.z));
                let scene_models: Vec<SceneModel> = parts
                    .into_iter()
                    .map(|(skin_idx, part_mesh)| SceneModel {
                        mesh: part_mesh,
                        texture: skins.get(&skin_idx).cloned().unwrap_or_else(LoadedTexture::white_1x1),
                        transform: model_transform,
                        tint: [1.0, 1.0, 1.0, 1.0],
                        light_bias: [0.0; 3],
                    })
                    .collect();

                let (scene_view_proj, scene_eye) = if custom_eye.is_some() && custom_look_at.is_some() {
                    (view_proj, base_eye)
                } else if closeup {
                    let center = origin + Vec3::new(0.0, 0.0, (model_max.z - model_min.z) * 0.5);
                    let min_distance = (model_max - model_min).length().max(24.0) * 1.8;
                    let eye = find_vantage(&bsp, center, min_distance).unwrap_or(center + Vec3::new(60.0, 60.0, 40.0));
                    let view = Mat4::look_at_rh(eye, center, Vec3::Z);
                    let proj = Mat4::perspective_rh(60f32.to_radians(), WIDTH as f32 / HEIGHT as f32, 1.0, 4000.0);
                    println!("closeup eye {eye:?} looking at {center:?}");
                    (proj * view, eye)
                } else {
                    (view_proj, base_eye)
                };

                render_headless_models_with_sky(
                    &mesh,
                    &textures,
                    &scene_models,
                    skybox.as_ref().map(|s| (s, scene_eye)),
                    scene_view_proj,
                    WIDTH,
                    HEIGHT,
                )
            } else {
                let model = Md2Model::parse(&model_bytes).unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
                let skin = load_md2_skin(&model_name, &model, &mut models_archive)
                    .unwrap_or_else(|| panic!("{model_name}: no resolvable/decodable skin"));

                let model_mesh = build_model_mesh(&model, 0);
                println!("built model mesh: {} vertices, {} indices ({} triangles)", model_mesh.vertices.len(), model_mesh.indices.len(), model_mesh.indices.len() / 3);

                // The entity origin is a floor-contact point, but an .md2's
                // local mesh pivot isn't guaranteed to be at its own base (see
                // `place_on_floor` docs) - placing it with a bare translation
                // can bury the whole model underground, invisible behind the
                // floor's depth buffer.
                let model_transform = place_on_floor(&model_mesh, origin);

                let scene_view_proj = if custom_eye.is_some() && custom_look_at.is_some() {
                    view_proj
                } else if closeup {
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
            }
        } else {
            render_headless_models_with_sky(
                &mesh,
                &textures,
                &[],
                skybox.as_ref().map(|s| (s, base_eye)),
                view_proj,
                WIDTH,
                HEIGHT,
            )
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
