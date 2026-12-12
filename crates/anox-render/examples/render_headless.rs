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
//! models (floor-aligned to `z`) into a `--populate` scene. Repeatable
//! `--particle <apd@x,y,z[,t]>` spawns `.apd` particle emitters from
//! `PARTICLES.dat` simulated to time `t` seconds (default `0.5`). Pass
//! `--hud-demo` with `--populate` to composite Anachronox's 2D HUD plaques,
//! floating toolbar, `.pcx` icons/fonts (`anox-gfx`), and live `zordos.ape`
//! dialogue text (`anox-ape`) over the 3D scene.
//!
//! For `.ctc` models (in `--model-only`, `--model`, or `--place`), `--anim
//! <sequence name>` (e.g. `talk_a`) plus `--anim-t <0.0..=1.0>` selects a pose
//! within a named animation sequence instead of a single absolute `--frame`
//! index, and `--morph <name> --morph-weight <0.0..=1.0>` blends one facial
//! morph target onto the result.

use std::path::PathBuf;

use anox_adat::AdatArchive;
use anox_apd::ApdFile;
use anox_ape::ApeFile;
use anox_bsp::{find_entity_origin, parse_entities, BspFile};
use anox_ctc::CtcModel;
use anox_entity::EntityTable;
use anox_gfx::FontGrid;
use anox_md2::Md2Model;
use anox_mda::MdaFile;
use anox_render::{
    bounding_box, build_ctc_meshes_animated, build_ctc_meshes_at_frame, build_ctc_textured_mesh,
    build_mesh, build_model_mesh, build_model_meshes, build_model_meshes_with_mda_morphs,
    build_particle_batches, build_text_quads, build_textured_mesh, camera_view_proj,
    decode_pcx_texture, decode_texture, entity_transform, find_vantage, load_ctc_skins,
    load_map_entities, load_md2_skin, load_md2_skins, load_mda_skins, load_skybox_for_bsp,
    load_textures_for_bsp, model_parts_bounds, place_on_floor, render_headless,
    render_headless_models_with_sky,
    render_headless_models_with_sky_doors_particles_and_ui_with_options, render_headless_scene,
    render_headless_textured, tag_attach_mat4, DrawGroup, FogParams, LoadedTexture, ModelMesh,
    SceneModel, TexturedMesh, UiBatch, UiQuad,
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
    let seq = seqs
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(anim_name))
        .unwrap_or_else(|| {
            panic!(
                "--anim {anim_name:?} not found; available: {:?}",
                seqs.iter().map(|s| &s.name).collect::<Vec<_>>()
            )
        });
    let morphs = model.morph_targets();
    let morph = morph_name.map(|name| {
        morphs
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name))
            .unwrap_or_else(|| {
                panic!(
                    "--morph {name:?} not found; available: {:?}",
                    morphs.iter().map(|m| &m.name).collect::<Vec<_>>()
                )
            })
    });
    build_ctc_meshes_animated(model, seq, anim_t, morph.map(|m| (m, morph_weight)))
}

fn parse_csv_vec3(s: &str) -> Vec3 {
    let parts: Vec<f32> = s
        .split(',')
        .map(|p| {
            p.trim()
                .parse::<f32>()
                .unwrap_or_else(|e| panic!("invalid float {p:?} in {s:?}: {e}"))
        })
        .collect();
    assert_eq!(parts.len(), 3, "expected x,y,z in {s:?}");
    Vec3::new(parts[0], parts[1], parts[2])
}

fn parse_place_spec(s: &str) -> (String, Vec3, f32, Option<String>, Option<usize>) {
    let (model, coords) = s
        .rsplit_once('@')
        .unwrap_or_else(|| panic!("--place expects <model@x,y,z,yaw[,morph[,frame]]>, got {s:?}"));
    let raw: Vec<&str> = coords.split(',').map(str::trim).collect();
    assert!(
        raw.len() >= 3 && raw.len() <= 6,
        "expected x,y,z[,yaw[,morph[,frame]]] in {s:?}"
    );
    let x: f32 = raw[0]
        .parse()
        .unwrap_or_else(|e| panic!("invalid x in {s:?}: {e}"));
    let y: f32 = raw[1]
        .parse()
        .unwrap_or_else(|e| panic!("invalid y in {s:?}: {e}"));
    let z: f32 = raw[2]
        .parse()
        .unwrap_or_else(|e| panic!("invalid z in {s:?}: {e}"));
    let yaw: f32 = raw.get(3).map(|v| v.parse().unwrap_or(0.0)).unwrap_or(0.0);
    let morph = raw
        .get(4)
        .filter(|v| !v.is_empty())
        .map(|v| (*v).to_string());
    let frame = raw
        .get(5)
        .filter(|v| !v.is_empty())
        .map(|v| v.parse().unwrap_or(0));
    (model.to_string(), Vec3::new(x, y, z), yaw, morph, frame)
}

#[allow(clippy::too_many_arguments)]
fn load_mda_parts(
    mda_name: &str,
    models_archive: &mut AdatArchive,
    textures_archive: Option<&mut AdatArchive>,
    frame_index: usize,
    anim_name: Option<&str>,
    anim_t: f32,
    morph_name: Option<&str>,
    morph_weight: f32,
) -> (Vec<(ModelMesh, LoadedTexture)>, Md2Model, usize) {
    let mda_bytes = models_archive
        .extract(mda_name)
        .unwrap_or_else(|e| panic!("extracting {mda_name} from MODELS.dat: {e}"));
    let mda_text = String::from_utf8_lossy(&mda_bytes);
    let mda = MdaFile::parse(&mda_text).unwrap_or_else(|e| panic!("parsing {mda_name}: {e}"));
    let base = mda
        .basemodel
        .as_deref()
        .unwrap_or_else(|| panic!("{mda_name} has no basemodel"));
    let norm = base.replace('/', "\\");
    let rel = norm.strip_prefix("models\\").unwrap_or(&norm);
    let md2_entry = models_archive
        .entries()
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(rel))
        .map(|e| e.name.clone())
        .unwrap_or_else(|| panic!("basemodel {rel:?} for {mda_name} not found in MODELS.dat"));
    let md2_bytes = models_archive
        .extract(&md2_entry)
        .unwrap_or_else(|e| panic!("extracting {md2_entry}: {e}"));
    let md2 = Md2Model::parse(&md2_bytes).unwrap_or_else(|e| panic!("parsing {md2_entry}: {e}"));

    let resolved_frame = if let Some(aname) = anim_name {
        if let Ok(Some(anip)) = mda.decode_anip() {
            anip.sequences
                .iter()
                .find(|s| {
                    let full = format!("{}_{}", s.name, s.variant);
                    full.eq_ignore_ascii_case(aname) || s.name.eq_ignore_ascii_case(aname)
                })
                .map(|s| {
                    let span = s.frame_count.saturating_sub(1) as f32;
                    s.start_frame as usize + (anim_t.clamp(0.0, 1.0) * span).round() as usize
                })
                .unwrap_or(frame_index)
        } else {
            frame_index
        }
    } else {
        frame_index
    }
    .min(md2.frames.len().saturating_sub(1));

    let morph_list: Vec<(&str, f32)> = morph_name
        .map(|spec| {
            spec.split('+')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|tag| (tag, morph_weight))
                .collect()
        })
        .unwrap_or_default();

    let meshes = build_model_meshes_with_mda_morphs(&md2, &mda, resolved_frame, &morph_list);
    let mda_skins = load_mda_skins(&mda, None, models_archive, textures_archive);
    let md2_skins = load_md2_skins(&md2_entry, &md2, models_archive);
    let parts: Vec<(ModelMesh, LoadedTexture)> = meshes
        .into_iter()
        .map(|(skin_idx, mesh)| {
            let tex = mda_skins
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
            (mesh, tex)
        })
        .collect();
    println!(
        "loaded MDA {mda_name} -> {md2_entry} (frame={resolved_frame}/{}, {} skin groups, {} tags, headtri={:?}, morphs={morph_list:?})",
        md2.frames.len(),
        parts.len(),
        md2.tags.len(),
        mda.headtri
    );
    (parts, md2, resolved_frame)
}

fn parse_attach_spec(s: &str) -> (String, usize, String, String) {
    let (child, rest) = s.rsplit_once('@').unwrap_or_else(|| {
        panic!("--attach expects <child.md2>@<parent_idx>:<parent_tag>:<child_tag>, got {s:?}")
    });
    let parts: Vec<&str> = rest.split(':').map(str::trim).collect();
    assert_eq!(
        parts.len(),
        3,
        "--attach expects <child.md2>@<parent_idx>:<parent_tag>:<child_tag>, got {s:?}"
    );
    let parent_idx: usize = parts[0]
        .parse()
        .unwrap_or_else(|e| panic!("invalid parent_idx in {s:?}: {e}"));
    (
        child.to_string(),
        parent_idx,
        parts[1].to_string(),
        parts[2].to_string(),
    )
}

fn parse_particle_spec(s: &str) -> (String, Vec3, f32) {
    let (apd, coords) = s
        .rsplit_once('@')
        .unwrap_or_else(|| panic!("--particle expects <apd@x,y,z[,time_sec]>, got {s:?}"));
    let parts: Vec<f32> = coords
        .split(',')
        .map(|p| {
            p.trim()
                .parse::<f32>()
                .unwrap_or_else(|e| panic!("invalid float {p:?} in {s:?}: {e}"))
        })
        .collect();
    assert!(
        parts.len() == 3 || parts.len() == 4,
        "expected x,y,z[,time_sec] in {s:?}"
    );
    let time_sec = parts.get(3).copied().unwrap_or(0.5);
    (
        apd.to_string(),
        Vec3::new(parts[0], parts[1], parts[2]),
        time_sec,
    )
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
    type PlaceSpec = (String, Vec3, f32, Option<String>, Option<usize>);
    let mut placements: Vec<PlaceSpec> = Vec::new();
    let mut attach_specs: Vec<(String, usize, String, String)> = Vec::new();
    let mut particle_specs: Vec<(String, Vec3, f32)> = Vec::new();
    let mut hud_demo = false;
    let mut fog: Option<FogParams> = None;
    let mut draw_entities = true;
    let mut clear_to_black = false;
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
            "--frame" => {
                frame_index = args
                    .next()
                    .expect("--frame needs a number")
                    .parse()
                    .expect("valid usize for --frame")
            }
            "--eye" => custom_eye = Some(parse_csv_vec3(&args.next().expect("--eye needs x,y,z"))),
            "--look-at" => {
                custom_look_at = Some(parse_csv_vec3(&args.next().expect("--look-at needs x,y,z")))
            }
            "--place" => placements.push(parse_place_spec(
                &args.next().expect("--place needs model@x,y,z[,yaw]"),
            )),
            "--attach" => attach_specs.push(parse_attach_spec(
                &args
                    .next()
                    .expect("--attach needs child@parent_idx:parent_tag:child_tag"),
            )),
            "--particle" => particle_specs.push(parse_particle_spec(
                &args.next().expect("--particle needs apd@x,y,z[,t]"),
            )),
            "--hud-demo" => hud_demo = true,
            "--no-entities" => draw_entities = false,
            "--clear-black" => clear_to_black = true,
            "--fog" => {
                let spec = args.next().expect("--fog needs intensity,r,g,b");
                let vals: Vec<f32> = spec
                    .split(',')
                    .map(|s| {
                        s.trim()
                            .parse()
                            .expect("--fog expects intensity,r,g,b floats")
                    })
                    .collect();
                assert_eq!(vals.len(), 4, "--fog expects intensity,r,g,b");
                fog = Some(FogParams {
                    density: vals[0],
                    color: [vals[1], vals[2], vals[3]],
                });
            }
            "--anim" => anim_name = Some(args.next().expect("--anim needs a sequence name")),
            "--anim-t" => {
                anim_t = args
                    .next()
                    .expect("--anim-t needs a float")
                    .parse()
                    .expect("valid f32 for --anim-t")
            }
            "--morph" => morph_name = Some(args.next().expect("--morph needs a morph target name")),
            "--morph-weight" => {
                morph_weight = args
                    .next()
                    .expect("--morph-weight needs a float")
                    .parse()
                    .expect("valid f32 for --morph-weight")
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
        let mut models_archive = AdatArchive::open(format!("{data_dir}/MODELS.dat"))
            .unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
        let model_bytes = models_archive
            .extract(&model_name)
            .unwrap_or_else(|e| panic!("extracting {model_name} from MODELS.dat: {e}"));

        let (mesh, textures) = if model_name.to_lowercase().ends_with(".ctc") {
            let model = CtcModel::parse(&model_bytes)
                .unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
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
                let parts = ctc_parts_for(
                    &model,
                    frame_index,
                    anim_name.as_deref(),
                    anim_t,
                    morph_name.as_deref(),
                    morph_weight,
                );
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
                    tex_map,
                )
            }
        } else if model_name.to_lowercase().ends_with(".mda") {
            let mut textures_archive = AdatArchive::open(format!("{data_dir}/TEXTURES.dat")).ok();
            let (parts, _, _) = load_mda_parts(
                &model_name,
                &mut models_archive,
                textures_archive.as_mut(),
                frame_index,
                anim_name.as_deref(),
                anim_t,
                morph_name.as_deref(),
                morph_weight,
            );
            let mut vertices = Vec::new();
            let mut indices = Vec::new();
            let mut groups = Vec::new();
            let mut textures = std::collections::HashMap::new();
            for (si, (part, skin)) in parts.into_iter().enumerate() {
                let base_v = vertices.len() as u32;
                let index_start = indices.len() as u32;
                vertices.extend(part.vertices);
                indices.extend(part.indices.into_iter().map(|i| base_v + i));
                let index_count = indices.len() as u32 - index_start;
                let key = format!("skin_{si}");
                textures.insert(key.clone(), skin);
                groups.push(DrawGroup {
                    texture: Some(key),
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
        } else {
            let model = Md2Model::parse(&model_bytes)
                .unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
            let skins = load_md2_skins(&model_name, &model, &mut models_archive);
            let parts = build_model_meshes(
                &model,
                frame_index.min(model.frames.len().saturating_sub(1)),
            );
            let mut vertices = Vec::new();
            let mut indices = Vec::new();
            let mut groups = Vec::new();
            let mut textures = std::collections::HashMap::new();
            for (skin_idx, part) in parts {
                let base_v = vertices.len() as u32;
                let index_start = indices.len() as u32;
                vertices.extend(part.vertices);
                indices.extend(part.indices.into_iter().map(|i| base_v + i));
                let index_count = indices.len() as u32 - index_start;
                let key = format!("skin_{skin_idx}");
                let tex = skins
                    .get(&skin_idx)
                    .cloned()
                    .unwrap_or_else(LoadedTexture::white_1x1);
                textures.insert(key.clone(), tex);
                groups.push(DrawGroup {
                    texture: Some(key),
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
            let proj = Mat4::perspective_rh(
                45f32.to_radians(),
                WIDTH as f32 / HEIGHT as f32,
                (size * 0.01).max(0.1),
                size * 10.0,
            );
            println!("custom camera eye {eye:?} looking at {target:?}");
            proj * view
        } else {
            camera_view_proj(min, max, WIDTH as f32 / HEIGHT as f32)
        };

        render_headless_textured(&mesh, &textures, view_proj, WIDTH, HEIGHT, fog)
    } else if let Some(data_dir) = data_dir {
        let mut maps = AdatArchive::open(format!("{data_dir}/MAPS.dat"))
            .unwrap_or_else(|e| panic!("opening MAPS.dat: {e}"));
        let raw = maps
            .extract(&map_name)
            .unwrap_or_else(|e| panic!("extracting {map_name} from MAPS.dat: {e}"));
        let bsp = BspFile::parse(&raw).unwrap_or_else(|e| panic!("parsing {map_name}: {e}"));

        let mut textures_archive = AdatArchive::open(format!("{data_dir}/TEXTURES.dat"))
            .unwrap_or_else(|e| panic!("opening TEXTURES.dat: {e}"));
        let textures = load_textures_for_bsp(&bsp, &mut textures_archive);
        println!(
            "loaded {} textures ({} unique names referenced)",
            textures.len(),
            {
                let mut names: Vec<_> = bsp.texinfo.iter().map(|t| t.texture.as_str()).collect();
                names.sort_unstable();
                names.dedup();
                names.len()
            }
        );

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
        let (view_proj, base_eye) = if let (Some(eye), Some(target)) = (custom_eye, custom_look_at)
        {
            let view = Mat4::look_at_rh(eye, target, Vec3::Z);
            let proj = Mat4::perspective_rh(
                70f32.to_radians(),
                WIDTH as f32 / HEIGHT as f32,
                1.0,
                4000.0,
            );
            println!("custom camera eye {eye:?} looking at {target:?}");
            (proj * view, eye)
        } else {
            (
                camera_view_proj(min, max, WIDTH as f32 / HEIGHT as f32),
                default_eye,
            )
        };

        if populate {
            let mut models_archive = AdatArchive::open(format!("{data_dir}/MODELS.dat"))
                .unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
            let entity_raw = models_archive
                .extract("entity.dat")
                .unwrap_or_else(|e| panic!("extracting entity.dat: {e}"));
            let table = EntityTable::parse(&entity_raw)
                .unwrap_or_else(|e| panic!("parsing entity.dat: {e}"));
            let mut scene_models =
                load_map_entities(&bsp, &table, &mut models_archive, &mut textures_archive);
            println!(
                "populated {} entity models from entity.dat ({} defs)",
                scene_models.len(),
                table.len()
            );

            // Track placed MD2/MDA models by placement index so `--attach` can glue weapons/props onto tags.
            let mut placed_md2s: Vec<Option<(Md2Model, usize, Mat4)>> = Vec::new();
            for (pm_name, pm_pos, pm_yaw, pm_morph, pm_frame) in &placements {
                if pm_name.to_lowercase().ends_with(".mda") {
                    let eff_morph = pm_morph.as_deref().or(morph_name.as_deref());
                    let eff_frame = pm_frame.unwrap_or(frame_index);
                    let (parts, md2, resolved_frame) = load_mda_parts(
                        pm_name,
                        &mut models_archive,
                        Some(&mut textures_archive),
                        eff_frame,
                        anim_name.as_deref(),
                        anim_t,
                        eff_morph,
                        morph_weight,
                    );
                    let mut min_z = f32::MAX;
                    for (part_mesh, _) in &parts {
                        for v in &part_mesh.vertices {
                            min_z = min_z.min(v.position[2]);
                        }
                    }
                    let xform = entity_transform(
                        *pm_pos - Vec3::new(0.0, 0.0, min_z),
                        Vec3::new(0.0, *pm_yaw, 0.0),
                        Vec3::ONE,
                    );
                    for (part_mesh, skin) in parts {
                        scene_models.push(SceneModel {
                            mesh: part_mesh,
                            texture: skin,
                            transform: xform,
                            tint: [1.0, 1.0, 1.0, 1.0],
                            light_bias: [0.22, 0.22, 0.22],
                        });
                    }
                    placed_md2s.push(Some((md2, resolved_frame, xform)));
                    println!("placed {pm_name} at {pm_pos:?} yaw={pm_yaw} morph={eff_morph:?}");
                    continue;
                }
                let bytes = models_archive
                    .extract(pm_name)
                    .unwrap_or_else(|e| panic!("extracting placed {pm_name}: {e}"));
                if pm_name.to_lowercase().ends_with(".ctc") {
                    let model = CtcModel::parse(&bytes)
                        .unwrap_or_else(|e| panic!("parsing {pm_name}: {e}"));
                    let skins = load_ctc_skins(pm_name, &model, &mut models_archive);
                    let parts = ctc_parts_for(
                        &model,
                        frame_index,
                        anim_name.as_deref(),
                        anim_t,
                        morph_name.as_deref(),
                        morph_weight,
                    );
                    let (pmin, _) = model_parts_bounds(&parts);
                    let xform = entity_transform(
                        *pm_pos - Vec3::new(0.0, 0.0, pmin.z),
                        Vec3::new(0.0, *pm_yaw, 0.0),
                        Vec3::ONE,
                    );
                    for (skin_idx, part_mesh) in parts {
                        scene_models.push(SceneModel {
                            mesh: part_mesh,
                            texture: skins
                                .get(&skin_idx)
                                .cloned()
                                .unwrap_or_else(LoadedTexture::white_1x1),
                            transform: xform,
                            tint: [1.0, 1.0, 1.0, 1.0],
                            light_bias: [0.0; 3],
                        });
                    }
                    placed_md2s.push(None);
                } else {
                    let model = Md2Model::parse(&bytes)
                        .unwrap_or_else(|e| panic!("parsing {pm_name}: {e}"));
                    let skins = load_md2_skins(pm_name, &model, &mut models_archive);
                    let eff_frame = pm_frame
                        .unwrap_or(frame_index)
                        .min(model.frames.len().saturating_sub(1));
                    let parts = build_model_meshes(&model, eff_frame);
                    let mut min_z = f32::MAX;
                    for (_, part_mesh) in &parts {
                        for v in &part_mesh.vertices {
                            min_z = min_z.min(v.position[2]);
                        }
                    }
                    let xform = entity_transform(
                        *pm_pos - Vec3::new(0.0, 0.0, min_z),
                        Vec3::new(0.0, *pm_yaw, 0.0),
                        Vec3::ONE,
                    );
                    for (skin_idx, part_mesh) in parts {
                        scene_models.push(SceneModel {
                            mesh: part_mesh,
                            texture: skins
                                .get(&skin_idx)
                                .cloned()
                                .unwrap_or_else(LoadedTexture::white_1x1),
                            transform: xform,
                            tint: [1.0, 1.0, 1.0, 1.0],
                            light_bias: [0.22, 0.22, 0.22],
                        });
                    }
                    placed_md2s.push(Some((model, eff_frame, xform)));
                }
                println!("placed {pm_name} at {pm_pos:?} yaw={pm_yaw}");
            }

            for (child_name, parent_idx, parent_tag, child_tag) in &attach_specs {
                let (parent_md2, parent_frame, parent_xform) = placed_md2s
                    .get(*parent_idx)
                    .and_then(|o| o.as_ref())
                    .unwrap_or_else(|| {
                        panic!("--attach parent_idx {parent_idx} is not a placed .md2/.mda model")
                    });
                let child_bytes = models_archive
                    .extract(child_name)
                    .unwrap_or_else(|e| panic!("extracting attached {child_name}: {e}"));
                let child_md2 = Md2Model::parse(&child_bytes)
                    .unwrap_or_else(|e| panic!("parsing {child_name}: {e}"));
                let local_attach = tag_attach_mat4(parent_md2, *parent_frame, parent_tag, &child_md2, 0, child_tag)
                    .unwrap_or_else(|| panic!("cannot attach {child_name}:{child_tag} onto parent#{parent_idx}:{parent_tag} (missing or degenerate tag on frame {parent_frame})"));
                let child_xform = *parent_xform * local_attach;
                let child_skins = load_md2_skins(child_name, &child_md2, &mut models_archive);
                let child_parts = build_model_meshes(&child_md2, 0);
                for (skin_idx, part_mesh) in child_parts {
                    scene_models.push(SceneModel {
                        mesh: part_mesh,
                        texture: child_skins
                            .get(&skin_idx)
                            .cloned()
                            .unwrap_or_else(LoadedTexture::white_1x1),
                        transform: child_xform,
                        tint: [1.0, 1.0, 1.0, 1.0],
                        light_bias: [0.25, 0.25, 0.25],
                    });
                }
                println!(
                    "attached {child_name} ({child_tag}) -> parent#{parent_idx} ({parent_tag})"
                );
            }

            let (scene_view_proj, scene_eye, scene_target) =
                if let (Some(eye), Some(target)) = (custom_eye, custom_look_at) {
                    (view_proj, eye, target)
                } else if closeup {
                    let entities = parse_entities(&bsp.entities);
                    let start = find_entity_origin(&entities, "info_player_start")
                        .map(|o| Vec3::new(o.x, o.y, o.z))
                        .unwrap_or((min + max) * 0.5);
                    let eye = start + Vec3::new(0.0, 0.0, 48.0);
                    // Look toward the average position of populated models (or map center).
                    let target = if !scene_models.is_empty() {
                        let sum: Vec3 = scene_models
                            .iter()
                            .map(|m| m.transform.w_axis.truncate())
                            .sum();
                        sum / scene_models.len() as f32
                    } else {
                        (min + max) * 0.5
                    };
                    println!("populated closeup eye {eye:?} looking at {target:?}");
                    let view = Mat4::look_at_rh(eye, target, Vec3::Z);
                    let proj = Mat4::perspective_rh(
                        70f32.to_radians(),
                        WIDTH as f32 / HEIGHT as f32,
                        1.0,
                        4000.0,
                    );
                    (proj * view, eye, target)
                } else {
                    (view_proj, base_eye, (min + max) * 0.5)
                };

            let particle_batches = if !particle_specs.is_empty() {
                let mut particles_archive = AdatArchive::open(format!("{data_dir}/PARTICLES.dat"))
                    .unwrap_or_else(|e| panic!("opening PARTICLES.dat: {e}"));
                let forward = (scene_target - scene_eye).normalize_or_zero();
                let cam_right = forward.cross(Vec3::Z).normalize_or_zero();
                let cam_up = cam_right.cross(forward).normalize_or_zero();
                let mut all_particles = Vec::new();
                for (idx, (apd_name, origin, time_sec)) in particle_specs.iter().enumerate() {
                    let entry = particles_archive
                        .entries()
                        .iter()
                        .find(|e| e.name.eq_ignore_ascii_case(apd_name))
                        .map(|e| e.name.clone())
                        .unwrap_or_else(|| {
                            panic!("particle {apd_name:?} not found in PARTICLES.dat")
                        });
                    let bytes = particles_archive
                        .extract(&entry)
                        .unwrap_or_else(|e| panic!("extracting {entry}: {e}"));
                    let apd =
                        ApdFile::parse(&bytes).unwrap_or_else(|e| panic!("parsing {entry}: {e}"));
                    let emitted =
                        apd.sample_particles(origin.to_array(), *time_sec, 1000 + idx as u64);
                    println!(
                        "spawned {entry} at {origin:?} t={time_sec}s -> {} generators, {} live particles",
                        apd.generators.len(),
                        emitted.len()
                    );
                    all_particles.extend(emitted);
                }
                build_particle_batches(
                    &all_particles,
                    Some(&mut particles_archive),
                    scene_eye,
                    cam_right,
                    cam_up,
                )
            } else {
                Vec::new()
            };

            let ui_batches = if hud_demo {
                build_hud_demo_overlay(&data_dir, &map_name)
            } else {
                Vec::new()
            };

            render_headless_models_with_sky_doors_particles_and_ui_with_options(
                &mesh,
                &textures,
                &scene_models,
                skybox.as_ref().map(|s| (s, scene_eye)),
                &[],
                &particle_batches,
                &ui_batches,
                scene_view_proj,
                WIDTH,
                HEIGHT,
                fog,
                draw_entities,
                clear_to_black,
            )
        } else if with_model {
            let entities = parse_entities(&bsp.entities);
            let origin = find_entity_origin(&entities, "info_player_start").unwrap_or_else(|| {
                panic!("no info_player_start entity with a parseable origin in {map_name}")
            });
            println!("placing model {model_name:?} at info_player_start origin {origin:?}");

            let mut models_archive = AdatArchive::open(format!("{data_dir}/MODELS.dat"))
                .unwrap_or_else(|e| panic!("opening MODELS.dat: {e}"));
            let model_bytes = models_archive
                .extract(&model_name)
                .unwrap_or_else(|e| panic!("extracting {model_name} from MODELS.dat: {e}"));
            let origin = Vec3::new(origin.x, origin.y, origin.z);

            if model_name.to_lowercase().ends_with(".ctc") {
                let model = CtcModel::parse(&model_bytes)
                    .unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
                let skins = load_ctc_skins(&model_name, &model, &mut models_archive);
                let parts = ctc_parts_for(
                    &model,
                    frame_index,
                    anim_name.as_deref(),
                    anim_t,
                    morph_name.as_deref(),
                    morph_weight,
                );
                let (model_min, model_max) = model_parts_bounds(&parts);
                let model_transform =
                    Mat4::from_translation(origin - Vec3::new(0.0, 0.0, model_min.z));
                let scene_models: Vec<SceneModel> = parts
                    .into_iter()
                    .map(|(skin_idx, part_mesh)| SceneModel {
                        mesh: part_mesh,
                        texture: skins
                            .get(&skin_idx)
                            .cloned()
                            .unwrap_or_else(LoadedTexture::white_1x1),
                        transform: model_transform,
                        tint: [1.0, 1.0, 1.0, 1.0],
                        light_bias: [0.0; 3],
                    })
                    .collect();

                let (scene_view_proj, scene_eye) = if custom_eye.is_some()
                    && custom_look_at.is_some()
                {
                    (view_proj, base_eye)
                } else if closeup {
                    let center = origin + Vec3::new(0.0, 0.0, (model_max.z - model_min.z) * 0.5);
                    let min_distance = (model_max - model_min).length().max(24.0) * 1.8;
                    let eye = find_vantage(&bsp, center, min_distance)
                        .unwrap_or(center + Vec3::new(60.0, 60.0, 40.0));
                    let view = Mat4::look_at_rh(eye, center, Vec3::Z);
                    let proj = Mat4::perspective_rh(
                        60f32.to_radians(),
                        WIDTH as f32 / HEIGHT as f32,
                        1.0,
                        4000.0,
                    );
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
                let model = Md2Model::parse(&model_bytes)
                    .unwrap_or_else(|e| panic!("parsing {model_name}: {e}"));
                let skin = load_md2_skin(&model_name, &model, &mut models_archive)
                    .unwrap_or_else(|| panic!("{model_name}: no resolvable/decodable skin"));

                let model_mesh = build_model_mesh(&model, 0);
                println!(
                    "built model mesh: {} vertices, {} indices ({} triangles)",
                    model_mesh.vertices.len(),
                    model_mesh.indices.len(),
                    model_mesh.indices.len() / 3
                );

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
                    let eye = find_vantage(&bsp, origin, min_distance)
                        .unwrap_or(origin + Vec3::new(60.0, 60.0, 150.0));
                    let view = Mat4::look_at_rh(eye, origin, Vec3::Z);
                    let proj = Mat4::perspective_rh(
                        70f32.to_radians(),
                        WIDTH as f32 / HEIGHT as f32,
                        1.0,
                        4000.0,
                    );
                    println!("closeup eye {eye:?} looking at origin {origin:?}");
                    proj * view
                } else {
                    view_proj
                };

                render_headless_scene(
                    &mesh,
                    &textures,
                    &model_mesh,
                    &skin,
                    model_transform,
                    scene_view_proj,
                    WIDTH,
                    HEIGHT,
                )
            }
        } else {
            render_headless_models_with_sky_doors_particles_and_ui_with_options(
                &mesh,
                &textures,
                &[],
                skybox.as_ref().map(|s| (s, base_eye)),
                &[],
                &[],
                &[],
                view_proj,
                WIDTH,
                HEIGHT,
                fog,
                draw_entities,
                clear_to_black,
            )
        }
    } else {
        let raw = std::fs::read(&bsp_path)
            .unwrap_or_else(|e| panic!("reading {}: {e}", bsp_path.display()));
        let bsp =
            BspFile::parse(&raw).unwrap_or_else(|e| panic!("parsing {}: {e}", bsp_path.display()));

        let mesh = build_mesh(&bsp);
        println!(
            "built mesh: {} vertices, {} indices ({} triangles)",
            mesh.vertices.len(),
            mesh.indices.len(),
            mesh.indices.len() / 3
        );

        let (min, max) = bounding_box(&bsp);
        println!("worldspawn bounds: {min:?} .. {max:?}");
        let view_proj = camera_view_proj(min, max, WIDTH as f32 / HEIGHT as f32);

        render_headless(&mesh, view_proj, WIDTH, HEIGHT)
    };

    let frac = image.non_background_fraction(image.background_sample());
    println!("non-background pixel fraction: {:.4}", frac);

    image::save_buffer(
        &out_path,
        &image.rgba,
        image.width,
        image.height,
        image::ColorType::Rgba8,
    )
    .unwrap_or_else(|e| panic!("writing {}: {e}", out_path.display()));
    println!("wrote {}", out_path.display());
}

fn load_gfx_texture(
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

/// Builds a Milestone 14 2D HUD + APE dialogue overlay using real retail
/// `GRAPHICS.dat` `.pcx`/`.tga` assets (character plaques, `.pcx` party icon,
/// floating toolbar, 16×16 `.pcx` bitmap font) and a real dialogue line parsed
/// live from `GAMEFLOW.dat` via `anox-ape`.
fn build_hud_demo_overlay(data_dir: &str, map_name: &str) -> Vec<UiBatch> {
    let mut gfx = AdatArchive::open(format!("{data_dir}/GRAPHICS.dat"))
        .unwrap_or_else(|e| panic!("opening GRAPHICS.dat: {e}"));
    let mut batches = Vec::new();
    let white = LoadedTexture::white_1x1();

    // Pull a real dialogue line from GAMEFLOW.dat matching the map (e.g. zordos.ape).
    let stem = map_name.strip_suffix(".bsp").unwrap_or(map_name);
    let (speaker, line_text) = AdatArchive::open(format!("{data_dir}/GAMEFLOW.dat"))
        .ok()
        .and_then(|mut gf| {
            let ape_entry = gf
                .entries()
                .iter()
                .find(|e| {
                    let lc = e.name.to_ascii_lowercase();
                    lc.ends_with(&format!("{stem}.ape")) || lc.ends_with(&format!("\\{stem}.ape"))
                })
                .map(|e| e.name.clone())?;
            let bytes = gf.extract(&ape_entry).ok()?;
            let ape = ApeFile::parse(&bytes).ok()?;
            let lines = ape.dialogue_lines();
            let dl = lines
                .iter()
                .find(|d| {
                    d.speaker.eq_ignore_ascii_case("Boots")
                        && d.text.len() >= 25
                        && d.text.len() <= 140
                })
                .or_else(|| {
                    lines.iter().find(|d| {
                        d.text.len() >= 30 && d.text.len() <= 140 && !d.speaker.is_empty()
                    })
                })?;
            println!(
                "hud-demo: loaded dialogue from {ape_entry} -> {:?}: {:?}",
                dl.speaker, dl.text
            );
            Some((dl.speaker.clone(), dl.text.clone()))
        })
        .unwrap_or_else(|| {
            (
                "Zordo".to_string(),
                "Welcome to Zordo's! Looking for something with a little extra punch?".to_string(),
            )
        });

    let full_uv = [0.0, 0.0, 1.0, 1.0];

    // 1. Top-left party HUD panel (translucent dark backing + cyan trim).
    let panel_bg = [0.04, 0.09, 0.14, 0.78];
    let cyan_border = [0.22, 0.85, 0.95, 0.92];
    let mut bg_quads = vec![
        // Party panel backing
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
            color: cyan_border,
        },
        UiQuad {
            x: 20.0,
            y: 190.0,
            w: 300.0,
            h: 2.0,
            uv: full_uv,
            color: cyan_border,
        },
        UiQuad {
            x: 20.0,
            y: 18.0,
            w: 2.0,
            h: 174.0,
            uv: full_uv,
            color: cyan_border,
        },
        UiQuad {
            x: 318.0,
            y: 18.0,
            w: 2.0,
            h: 174.0,
            uv: full_uv,
            color: cyan_border,
        },
        // Bottom dialogue window backing
        UiQuad {
            x: 180.0,
            y: 548.0,
            w: 920.0,
            h: 146.0,
            uv: full_uv,
            color: [0.03, 0.07, 0.12, 0.84],
        },
        UiQuad {
            x: 180.0,
            y: 548.0,
            w: 920.0,
            h: 2.0,
            uv: full_uv,
            color: cyan_border,
        },
        UiQuad {
            x: 180.0,
            y: 692.0,
            w: 920.0,
            h: 2.0,
            uv: full_uv,
            color: cyan_border,
        },
        UiQuad {
            x: 180.0,
            y: 548.0,
            w: 2.0,
            h: 146.0,
            uv: full_uv,
            color: cyan_border,
        },
        UiQuad {
            x: 1098.0,
            y: 548.0,
            w: 2.0,
            h: 146.0,
            uv: full_uv,
            color: cyan_border,
        },
        // Speaker nameplate accent bar
        UiQuad {
            x: 194.0,
            y: 558.0,
            w: 210.0,
            h: 28.0,
            uv: full_uv,
            color: [0.08, 0.30, 0.40, 0.85],
        },
    ];
    // HP / NRG fill bars for 3 party members.
    let bar_fills = [(0.92f32, 0.65f32), (0.84, 0.88), (0.76, 0.52)];
    for (idx, (hp_f, nrg_f)) in bar_fills.iter().enumerate() {
        let row_y = 32.0 + idx as f32 * 52.0;
        bg_quads.push(UiQuad {
            x: 148.0,
            y: row_y + 22.0,
            w: 152.0,
            h: 8.0,
            uv: full_uv,
            color: [0.1, 0.1, 0.1, 0.9],
        });
        bg_quads.push(UiQuad {
            x: 148.0,
            y: row_y + 22.0,
            w: 152.0 * hp_f,
            h: 8.0,
            uv: full_uv,
            color: [0.18, 0.88, 0.35, 0.95],
        });
        bg_quads.push(UiQuad {
            x: 148.0,
            y: row_y + 34.0,
            w: 152.0,
            h: 6.0,
            uv: full_uv,
            color: [0.1, 0.1, 0.1, 0.9],
        });
        bg_quads.push(UiQuad {
            x: 148.0,
            y: row_y + 34.0,
            w: 152.0 * nrg_f,
            h: 6.0,
            uv: full_uv,
            color: [0.22, 0.72, 0.98, 0.95],
        });
    }
    batches.push(UiBatch {
        texture: white,
        quads: bg_quads,
    });

    // 2. Party character plaques (.tga) + PCX icons (.pcx with index-255 color key).
    let party_assets = [
        (
            "interface\\battle\\character_boots_plaque.tga",
            "interface\\battle\\icon_player_boots.pcx",
        ),
        (
            "interface\\battle\\character_stiletto_plaque.tga",
            "interface\\battle\\icon_player_rho.pcx",
        ),
        (
            "interface\\battle\\character_grumpos_plaque.tga",
            "interface\\battle\\icon_player_grumpos.pcx",
        ),
    ];
    for (idx, (plaque_path, pcx_icon_path)) in party_assets.iter().enumerate() {
        let row_y = 26.0 + idx as f32 * 52.0;
        if let Some(tex) = load_gfx_texture(&mut gfx, plaque_path, None) {
            batches.push(UiBatch {
                texture: tex,
                quads: vec![UiQuad {
                    x: 30.0,
                    y: row_y,
                    w: 64.0,
                    h: 46.0,
                    uv: full_uv,
                    color: [1.0; 4],
                }],
            });
        }
        if let Some(tex) = load_gfx_texture(&mut gfx, pcx_icon_path, Some(255)) {
            batches.push(UiBatch {
                texture: tex,
                quads: vec![UiQuad {
                    x: 102.0,
                    y: row_y + 7.0,
                    w: 34.0,
                    h: 34.0,
                    uv: full_uv,
                    color: [1.0; 4],
                }],
            });
        }
    }

    // 3. Top-right Anachronox floating HUD toolbar icons.
    let float_icons = [
        "interface\\floatbar\\float_fatty.tga",
        "interface\\floatbar\\float_element.tga",
        "interface\\floatbar\\float_stat.tga",
        "interface\\floatbar\\float_cam.tga",
        "interface\\floatbar\\float_main.tga",
    ];
    for (idx, icon_path) in float_icons.iter().enumerate() {
        if let Some(tex) = load_gfx_texture(&mut gfx, icon_path, None) {
            let x = WIDTH as f32 - 24.0 - (float_icons.len() - idx) as f32 * 56.0;
            batches.push(UiBatch {
                texture: tex,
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
    }

    // 4. Dialogue speaker portrait (left side of dialogue box) + real .pcx bitmap font text!
    if let Some(tex) = load_gfx_texture(
        &mut gfx,
        "interface\\battle\\character_boots_plaque.tga",
        None,
    ) {
        batches.push(UiBatch {
            texture: tex,
            quads: vec![UiQuad {
                x: 196.0,
                y: 594.0,
                w: 108.0,
                h: 86.0,
                uv: full_uv,
                color: [1.0; 4],
            }],
        });
    }

    if let Some(font_tex) = load_gfx_texture(&mut gfx, "fonts\\anox12new.pcx", Some(255)) {
        let grid = FontGrid::default();
        let mut text_quads = Vec::new();
        for (idx, label) in ["BOOTS", "STILETTO", "GRUMPOS"].iter().enumerate() {
            let row_y = 30.0 + idx as f32 * 52.0;
            text_quads.extend(build_text_quads(
                label,
                146.0,
                row_y,
                16.0,
                16.0,
                12.0,
                18.0,
                160.0,
                [0.85, 0.96, 1.0, 1.0],
                grid,
            ));
        }
        // Speaker name + real APE dialogue text wrapped cleanly inside the box.
        text_quads.extend(build_text_quads(
            &speaker.to_ascii_uppercase(),
            204.0,
            562.0,
            20.0,
            20.0,
            14.5,
            22.0,
            300.0,
            [0.35, 0.95, 1.0, 1.0],
            grid,
        ));
        text_quads.extend(build_text_quads(
            &line_text,
            322.0,
            598.0,
            20.0,
            20.0,
            13.5,
            26.0,
            750.0,
            [0.95, 0.98, 1.0, 1.0],
            grid,
        ));
        batches.push(UiBatch {
            texture: font_tex,
            quads: text_quads,
        });
    }

    batches
}
