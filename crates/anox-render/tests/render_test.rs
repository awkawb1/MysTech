use std::collections::HashMap;
use std::path::PathBuf;

use anox_apd::ApdFile;
use anox_bsp::BspFile;
use anox_ctc::CtcModel;
use anox_gfx::FontGrid;
use anox_md2::Md2Model;
use anox_render::{
    bounding_box, build_ctc_textured_mesh, build_mesh, build_model_mesh, build_particle_batches,
    build_text_quads, build_textured_mesh, camera_view_proj, decode_texture, entity_transform,
    fire_door_target, try_render_headless, try_render_headless_models,
    try_render_headless_models_with_sky, try_render_headless_models_with_sky_and_doors,
    try_render_headless_models_with_sky_doors_and_particles,
    try_render_headless_models_with_sky_doors_particles_and_ui, try_render_headless_scene,
    try_render_headless_textured, update_doors, DoorKind, DoorMesh, DoorPhase, DoorState,
    DrawGroup, LoadedTexture, SceneModel, Skybox, TexturedMesh, TexturedVertex, UiBatch, UiQuad,
};
use glam::{Mat4, Vec3};

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-bsp/tests/fixtures/zordos.bsp")
}

/// Maps each of `zordos.bsp`'s 30 unique `texinfo.texture` names to the
/// flattened fixture filename it was dumped to under
/// `tests/fixtures/textures/` (original backslash path with `\` -> `_`).
/// Mirrors what [`anox_render::resolve_texture_name`] + `TEXTURES.dat`
/// would resolve live, without needing a live game data directory.
fn zordos_texture_fixtures() -> HashMap<String, LoadedTexture> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/textures");
    let names = [
        ("BRICKS/RAIL", "bricks_rail.tga"),
        ("bricks/brdgerail3", "bricks_brdgerail3.tga"),
        ("bricks/color14", "bricks_color14.tga"),
        ("bricks/color9", "bricks_color9.tga"),
        ("bricks/empty", "bricks_empty.tga"),
        ("bricks/pipes", "bricks_pipes.tga"),
        ("bricks/windoor", "bricks_windoor.tga"),
        ("bricks/windowplain", "bricks_windowplain.tga"),
        ("bricks/windowshit", "bricks_windowshit.tga"),
        ("bricks/windowshit2", "bricks_windowshit2.tga"),
        ("bricks2/gh-bootyass1a", "bricks2_gh-bootyass1a.tga"),
        ("bricks2/gh-bootycabinet3", "bricks2_gh-bootycabinet3.tga"),
        ("bricks2/gh-bootyceiling", "bricks2_gh-bootyceiling.tga"),
        ("bricks2/gh-bootylite", "bricks2_gh-bootylite.tga"),
        ("bricks2/gh-bootyplain", "bricks2_gh-bootyplain.tga"),
        ("bricks2/oshit6d", "bricks2_oshit6d.tga"),
        ("bricks2/railtex", "bricks2_railtex.tga"),
        ("bricks2/zordofloor", "bricks2_zordofloor.tga"),
        ("bricks2/zordosass", "bricks2_zordosass.tga"),
        ("bricks2/zordosass2", "bricks2_zordosass2.tga"),
        ("bricks2/zordoscompute2", "bricks2_zordoscompute2.tga"),
        ("bricks2/zordoscompute3", "bricks2_zordoscompute3.tga"),
        ("bricks2/zordoscomputer", "bricks2_zordoscomputer.tga"),
        ("bricks2/zordoslite", "bricks2_zordoslite.tga"),
        ("bricks2/zordoslite2", "bricks2_zordoslite2.tga"),
        ("bricks2/zordosplain1", "bricks2_zordosplain1.tga"),
        ("bricks2/zordosplain2", "bricks2_zordosplain2.tga"),
        ("bricks2/zordostrip", "bricks2_zordostrip.tga"),
        ("zordos\\clip", "zordos_clip.tga"),
        ("zordos\\trigger", "zordos_trigger.tga"),
    ];

    let mut out = HashMap::new();
    for (texinfo_name, fixture_file) in names {
        let path = dir.join(fixture_file);
        let Ok(bytes) = std::fs::read(&path) else {
            // Fixtures are gitignored (real game textures); skip quietly
            // if they haven't been populated in this checkout rather than
            // failing the whole test suite.
            continue;
        };
        if let Ok(tex) = decode_texture(&bytes, image::ImageFormat::Tga) {
            out.insert(texinfo_name.to_string(), tex);
        }
    }
    out
}

#[test]
fn zordos_renders_non_background_pixels() {
    let Ok(raw) = std::fs::read(fixture_path()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");

    let mesh = build_mesh(&bsp);
    assert!(!mesh.vertices.is_empty(), "mesh has no vertices");
    assert!(!mesh.indices.is_empty(), "mesh has no indices");
    assert_eq!(
        mesh.indices.len() % 3,
        0,
        "index count isn't a whole number of triangles"
    );

    let (min, max) = bounding_box(&bsp);
    assert!(
        min.x < max.x && min.y < max.y && min.z < max.z,
        "degenerate bounding box: {min:?} .. {max:?}"
    );

    let view_proj = camera_view_proj(min, max, 16.0 / 9.0);
    let image = match try_render_headless(&mesh, view_proj, 320, 180) {
        Ok(image) => image,
        Err(e) => {
            eprintln!("skipping: no usable wgpu adapter/device in this environment ({e})");
            return;
        }
    };

    let bg = image.background_sample();
    let frac = image.non_background_fraction(bg);
    assert!(
        frac > 0.02,
        "expected a meaningful fraction of non-background pixels, got {frac:.4}"
    );
    assert!(
        frac < 0.95,
        "expected most of the frame to still be background, got {frac:.4}"
    );
}

/// Counts distinct quantized (4-bits-per-channel) non-background colors -
/// a cheap proxy for "is real texture variety showing up", without
/// needing a pixel-perfect golden image.
fn distinct_quantized_colors(rgba: &[u8], bg: [u8; 4]) -> usize {
    use std::collections::HashSet;
    let mut set = HashSet::new();
    for px in rgba.as_chunks::<4>().0 {
        if *px == bg {
            continue;
        }
        set.insert([px[0] >> 4, px[1] >> 4, px[2] >> 4]);
    }
    set.len()
}

#[test]
fn zordos_textured_has_more_color_variety_than_flat_shaded() {
    let Ok(raw) = std::fs::read(fixture_path()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");
    let (min, max) = bounding_box(&bsp);
    let view_proj = camera_view_proj(min, max, 16.0 / 9.0);

    let flat_mesh = build_mesh(&bsp);
    let flat_image = match try_render_headless(&flat_mesh, view_proj, 320, 180) {
        Ok(image) => image,
        Err(e) => {
            eprintln!("skipping: no usable wgpu adapter/device in this environment ({e})");
            return;
        }
    };
    let flat_variety = distinct_quantized_colors(&flat_image.rgba, flat_image.background_sample());

    let textures = zordos_texture_fixtures();
    if textures.is_empty() {
        eprintln!("skipping: zordos texture fixtures absent (gitignored retail samples)");
        return;
    }
    assert_eq!(
        textures.len(),
        30,
        "expected all 30 zordos.bsp texture fixtures to be present and decodable"
    );

    let textured_mesh = build_textured_mesh(&bsp, &textures);
    assert!(
        !textured_mesh.groups.is_empty(),
        "expected at least one draw group"
    );
    let real_tex_groups = textured_mesh
        .groups
        .iter()
        .filter(|g| g.texture.is_some())
        .count();
    assert!(
        real_tex_groups > 0,
        "expected at least one face to use a real resolved texture"
    );

    let textured_image =
        try_render_headless_textured(&textured_mesh, &textures, view_proj, 320, 180, None)
            .expect("textured render should succeed if the flat one just did, same GPU/device");
    let textured_variety =
        distinct_quantized_colors(&textured_image.rgba, textured_image.background_sample());

    assert!(
        textured_variety > flat_variety * 2,
        "expected textured render to show substantially more color variety than flat shading \
         (flat: {flat_variety} distinct colors, textured: {textured_variety})"
    );
}

/// Counts pixels that differ between two equal-sized RGBA buffers - the
/// cheap "did placing the model actually change anything on screen"
/// signal used below, without needing a pixel-perfect golden image.
fn differing_pixel_count(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
fn model_placed_in_scene_changes_the_rendered_frame() {
    let models_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/models");
    let Ok(model_bytes) = std::fs::read(models_dir.join("health_box.md2")) else {
        eprintln!(
            "skipping: model fixtures not populated in this checkout (gitignored, real game data)"
        );
        return;
    };
    let skin_bytes =
        std::fs::read(models_dir.join("healthbox.tga")).expect("read healthbox.tga fixture");
    let skin = decode_texture(&skin_bytes, image::ImageFormat::Tga).expect("decode healthbox.tga");

    let Ok(raw) = std::fs::read(fixture_path()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");
    let (min, max) = bounding_box(&bsp);
    let view_proj = camera_view_proj(min, max, 16.0 / 9.0);

    let textures = zordos_texture_fixtures();
    if textures.is_empty() {
        eprintln!("skipping: zordos texture fixtures absent (gitignored retail samples)");
        return;
    }
    assert_eq!(
        textures.len(),
        30,
        "expected all 30 zordos.bsp texture fixtures to be present and decodable"
    );
    let map_mesh = build_textured_mesh(&bsp, &textures);

    let map_only_image =
        match try_render_headless_textured(&map_mesh, &textures, view_proj, 320, 180, None) {
            Ok(image) => image,
            Err(e) => {
                eprintln!("skipping: no usable wgpu adapter/device in this environment ({e})");
                return;
            }
        };

    let model = Md2Model::parse(&model_bytes).expect("parse health_box.md2");
    let model_mesh = build_model_mesh(&model, 0);
    assert!(
        !model_mesh.vertices.is_empty(),
        "model mesh has no vertices"
    );

    // Deliberately NOT the real `info_player_start` origin here (unlike
    // the demo example): that real spawn point turns out to sit in a
    // tight nook of zordos.bsp, fully occluded by nearby walls from this
    // camera's outside-looking-in angle - confirmed by hand, not a
    // rendering bug (see the crate's module docs / the example's
    // `--model-only` isolated-render mode for an unoccluded visual
    // check). This test only needs to prove the render mechanism works,
    // so place the model at a synthetic point guaranteed to be in open
    // air along the camera's own view axis, between the look-at center
    // and the eye (see `camera_view_proj`'s `dir`/`size` - same formula,
    // scaled to land outside the building's solid mass but still inside
    // the view frustum).
    let center = (min + max) * 0.5;
    let dir = glam::Vec3::new(1.0, 1.0, 0.6).normalize();
    let size = (max - min).length().max(1.0);
    let synthetic_position = center + dir * size * 0.8;
    let model_transform = Mat4::from_translation(synthetic_position);

    let scene_image = try_render_headless_scene(
        &map_mesh,
        &textures,
        &model_mesh,
        &skin,
        model_transform,
        view_proj,
        320,
        180,
    )
    .expect("scene render should succeed if the map-only one just did, same GPU/device");

    let changed = differing_pixel_count(&map_only_image.rgba, &scene_image.rgba);
    assert!(
        changed > 0,
        "expected placing the model to change at least one pixel versus the map-only render, got 0 differing pixels"
    );
}

#[test]
fn zordos_lightmap_atlas_is_packed_and_excludes_trigger_faces() {
    let Ok(raw) = std::fs::read(fixture_path()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");
    let textures = zordos_texture_fixtures();

    let mesh = build_textured_mesh(&bsp, &textures);
    assert!(
        mesh.lightmap.width >= 256 && mesh.lightmap.height >= 4,
        "expected a packed lightmap atlas, got {}x{}",
        mesh.lightmap.width,
        mesh.lightmap.height
    );
    assert_eq!(
        mesh.lightmap.rgba.len(),
        (mesh.lightmap.width * mesh.lightmap.height * 4) as usize
    );

    // Trigger brush submodel (models[1]) must not appear in static world draw groups.
    for group in &mesh.groups {
        if let Some(name) = &group.texture {
            assert!(
                !name.to_lowercase().contains("trigger"),
                "trigger submodel texture leaked into worldspawn mesh: {name}"
            );
        }
    }

    // Lightmap atlas must contain real colored lighting, not just black/white.
    let has_colored_luxel = mesh
        .lightmap
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[0] != px[1] || px[1] != px[2]);
    assert!(
        has_colored_luxel,
        "expected colored RGB luxels in zordos lightmap atlas"
    );
}

#[test]
fn multi_model_scene_renders_multiple_instances_with_tint() {
    let models_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/models");
    let Ok(model_bytes) = std::fs::read(models_dir.join("health_box.md2")) else {
        eprintln!("skipping: model fixtures not populated in this checkout");
        return;
    };
    let skin_bytes =
        std::fs::read(models_dir.join("healthbox.tga")).expect("read healthbox.tga fixture");
    let skin = decode_texture(&skin_bytes, image::ImageFormat::Tga).expect("decode healthbox.tga");

    let Ok(raw) = std::fs::read(fixture_path()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");
    let (min, max) = bounding_box(&bsp);
    let view_proj = camera_view_proj(min, max, 16.0 / 9.0);
    let textures = zordos_texture_fixtures();
    let map_mesh = build_textured_mesh(&bsp, &textures);

    let model = Md2Model::parse(&model_bytes).expect("parse health_box.md2");
    let model_mesh = build_model_mesh(&model, 0);

    let center = (min + max) * 0.5;
    let dir = Vec3::new(1.0, 1.0, 0.6).normalize();
    let size = (max - min).length().max(1.0);
    let p1 = center + dir * size * 0.8;
    let p2 = center + dir * size * 0.95 + Vec3::new(120.0, -80.0, 40.0);

    let one = vec![SceneModel {
        mesh: model_mesh.clone(),
        texture: skin.clone(),
        transform: entity_transform(p1, Vec3::new(0.0, 45.0, 0.0), Vec3::splat(3.0)),
        tint: [1.0, 1.0, 1.0, 1.0],
        light_bias: [0.0; 3],
    }];
    let two = vec![
        one[0].clone(),
        SceneModel {
            mesh: model_mesh,
            texture: skin,
            transform: entity_transform(p2, Vec3::new(0.0, 180.0, 0.0), Vec3::splat(3.0)),
            tint: [0.0, 0.7, 0.9, 1.0],
            light_bias: [0.2, 0.2, 0.2],
        },
    ];

    let img1 = match try_render_headless_models(&map_mesh, &textures, &one, view_proj, 320, 180) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("skipping: no usable wgpu adapter/device ({e})");
            return;
        }
    };
    let img2 = try_render_headless_models(&map_mesh, &textures, &two, view_proj, 320, 180)
        .expect("two-model render should succeed");
    assert!(
        differing_pixel_count(&img1.rgba, &img2.rgba) > 0,
        "adding a second tinted SceneModel should change rendered pixels"
    );
}

#[test]
fn ctc_character_renders_non_background_pixels() {
    let ctc_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-ctc/tests/fixtures/stiletto.ctc");
    let Ok(bytes) = std::fs::read(&ctc_path) else {
        eprintln!("skipping: stiletto.ctc fixture not present in this checkout");
        return;
    };
    let model = CtcModel::parse(&bytes).expect("parse stiletto.ctc");
    let skins = HashMap::from([
        (0usize, LoadedTexture::white_1x1()),
        (1usize, LoadedTexture::white_1x1()),
    ]);
    let (mesh, textures) = build_ctc_textured_mesh(&model, &skins);
    assert_eq!(
        mesh.groups.len(),
        2,
        "expected 2 skin draw groups for stiletto.ctc"
    );
    assert_eq!(mesh.indices.len(), 674 * 3);

    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for v in &mesh.vertices {
        let p = Vec3::from(v.position);
        min = min.min(p);
        max = max.max(p);
    }
    let view_proj = camera_view_proj(min, max, 16.0 / 9.0);
    let image = match try_render_headless_textured(&mesh, &textures, view_proj, 320, 180, None) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("skipping: no usable wgpu adapter/device ({e})");
            return;
        }
    };
    let frac = image.non_background_fraction(image.background_sample());
    assert!(
        frac > 0.01 && frac < 0.8,
        "expected visible Stiletto character silhouette, got {frac:.4}"
    );
}

#[test]
fn skybox_paints_background_behind_map_geometry() {
    let Ok(raw) = std::fs::read(fixture_path()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");
    let (min, max) = bounding_box(&bsp);
    let center = (min + max) * 0.5;
    let size = (max - min).length().max(1.0);
    let eye = center + Vec3::new(1.0, 1.0, 0.6).normalize() * size * 1.5;
    let view_proj = camera_view_proj(min, max, 16.0 / 9.0);

    let textures = zordos_texture_fixtures();
    let map_mesh = build_textured_mesh(&bsp, &textures);

    let no_sky = match try_render_headless_models(&map_mesh, &textures, &[], view_proj, 320, 180) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("skipping: no usable wgpu adapter/device ({e})");
            return;
        }
    };

    // Synthetic bright orange 1x1 6-face skybox: every background pixel (including
    // top-left corner) should switch from dark-blue BACKGROUND to bright orange.
    let orange = LoadedTexture {
        width: 1,
        height: 1,
        rgba: vec![255, 128, 0, 255],
    };
    let sky = Skybox {
        faces: std::array::from_fn(|_| orange.clone()),
        name: "synthetic".to_string(),
    };
    let with_sky = try_render_headless_models_with_sky(
        &map_mesh,
        &textures,
        &[],
        Some((&sky, eye)),
        view_proj,
        320,
        180,
    )
    .expect("skybox render should succeed");

    let corner_no_sky = no_sky.background_sample();
    let corner_with_sky = with_sky.background_sample();
    assert_ne!(
        corner_no_sky, corner_with_sky,
        "skybox should replace default background clear color"
    );
    assert!(
        corner_with_sky[0] > 200 && corner_with_sky[2] < 30,
        "expected orange skybox corner pixel, got {corner_with_sky:?}"
    );
}

#[test]
fn door_state_machine_opens_links_team_waits_and_recloses() {
    let p_mins = Vec3::new(-16.0, -16.0, -40.0);
    let p_maxs = Vec3::new(16.0, 16.0, 16.0);

    let mut doors = vec![
        DoorState {
            model_idx: 1,
            head_node: 10,
            team: Some("airlock".to_string()),
            targetname: None,
            extern_open: false,
            base_offset: Vec3::ZERO,
            closed_mins: Vec3::new(0.0, 0.0, 0.0),
            closed_maxs: Vec3::new(16.0, 64.0, 96.0),
            kind: DoorKind::Slide {
                dir: -Vec3::Y,
                travel: 56.0,
            },
            speed: 112.0, // 0.5s full travel
            wait: 1.0,
            open_fraction: 0.0,
            phase: DoorPhase::Closed,
            wait_timer: 0.0,
        },
        DoorState {
            model_idx: 2,
            head_node: 20,
            team: Some("airlock".to_string()),
            targetname: None,
            extern_open: false,
            base_offset: Vec3::ZERO,
            closed_mins: Vec3::new(0.0, 64.0, 0.0),
            closed_maxs: Vec3::new(16.0, 128.0, 96.0),
            kind: DoorKind::Slide {
                dir: Vec3::Y,
                travel: 56.0,
            },
            speed: 112.0,
            wait: 1.0,
            open_fraction: 0.0,
            phase: DoorPhase::Closed,
            wait_timer: 0.0,
        },
        DoorState {
            model_idx: 3,
            head_node: 30,
            team: None,
            targetname: None,
            extern_open: false,
            base_offset: Vec3::new(500.0, 0.0, 0.0),
            closed_mins: Vec3::new(500.0, 0.0, 0.0),
            closed_maxs: Vec3::new(516.0, 64.0, 96.0),
            kind: DoorKind::Rotate {
                pivot: Vec3::new(500.0, 0.0, 0.0),
                axis: Vec3::Z,
                angle_deg: 90.0,
            },
            speed: 180.0, // 0.5s full swing
            wait: 1.0,
            open_fraction: 0.0,
            phase: DoorPhase::Closed,
            wait_timer: 0.0,
        },
    ];

    // Closed state: identity render transform, solid at base_offset.
    assert_eq!(doors[0].transform(), Mat4::IDENTITY);
    assert_eq!(doors[0].current_collision_offset(), Some(Vec3::ZERO));
    assert_eq!(
        doors[2].current_collision_offset(),
        Some(Vec3::new(500.0, 0.0, 0.0))
    );

    // Approach near door 0 only (far from door 1's center and door 2).
    let near_door_0 = Vec3::new(-40.0, 8.0, 40.0);
    for _ in 0..10 {
        update_doors(&mut doors, near_door_0, p_mins, p_maxs, 0.1);
    }
    // Both teamed doors must be fully open; unlinked door 2 must stay closed.
    assert_eq!(doors[0].phase, DoorPhase::Open);
    assert_eq!(doors[1].phase, DoorPhase::Open);
    assert!((doors[0].open_fraction - 1.0).abs() < 1e-4);
    assert!((doors[1].open_fraction - 1.0).abs() < 1e-4);
    assert_eq!(doors[2].phase, DoorPhase::Closed);

    // Sliding door collision offset tracks live animated position.
    let offset0 = doors[0]
        .current_collision_offset()
        .expect("sliding door stays solid while open");
    assert!((offset0 - Vec3::new(0.0, -56.0, 0.0)).length() < 1e-3);
    let xform1_pos = doors[1].transform().transform_point3(Vec3::ZERO);
    assert!((xform1_pos - Vec3::new(0.0, 56.0, 0.0)).length() < 1e-3);

    // Move far away: after wait (1.0s) + closing (0.5s), both teamed doors reclose.
    let far_away = Vec3::new(-500.0, -500.0, 40.0);
    for _ in 0..12 {
        update_doors(&mut doors, far_away, p_mins, p_maxs, 0.1);
    }
    assert_eq!(doors[0].phase, DoorPhase::Closing);
    // Re-approaching mid-close immediately reverses back to Opening.
    update_doors(&mut doors, near_door_0, p_mins, p_maxs, 0.1);
    assert_eq!(doors[0].phase, DoorPhase::Opening);
    assert_eq!(doors[1].phase, DoorPhase::Opening);

    // Let them open, then walk away long enough to close completely.
    for _ in 0..25 {
        update_doors(&mut doors, far_away, p_mins, p_maxs, 0.1);
    }
    assert_eq!(doors[0].phase, DoorPhase::Closed);
    assert_eq!(doors[1].phase, DoorPhase::Closed);
    assert_eq!(doors[0].open_fraction, 0.0);

    // Approach rotating door 2: collision clears once swung past 45%.
    let near_door_2 = Vec3::new(470.0, 32.0, 40.0);
    update_doors(&mut doors, near_door_2, p_mins, p_maxs, 0.1); // open_fraction = 0.2
    assert!(doors[2].current_collision_offset().is_some());
    for _ in 0..5 {
        update_doors(&mut doors, near_door_2, p_mins, p_maxs, 0.1);
    }
    assert_eq!(doors[2].phase, DoorPhase::Open);
    assert!(
        doors[2].current_collision_offset().is_none(),
        "open rotating door should allow passage"
    );
}

#[test]
fn fire_door_target_toggles_named_door_open_from_any_distance() {
    let p_mins = Vec3::new(-16.0, -16.0, -40.0);
    let p_maxs = Vec3::new(16.0, 16.0, 16.0);
    let mut doors = vec![DoorState {
        model_idx: 1,
        head_node: 10,
        team: None,
        targetname: Some("securitydoor".to_string()),
        extern_open: false,
        base_offset: Vec3::ZERO,
        closed_mins: Vec3::new(0.0, 0.0, 0.0),
        closed_maxs: Vec3::new(16.0, 64.0, 96.0),
        kind: DoorKind::Slide {
            dir: -Vec3::Y,
            travel: 56.0,
        },
        speed: 112.0,
        wait: 1.0,
        open_fraction: 0.0,
        phase: DoorPhase::Closed,
        wait_timer: 0.0,
    }];
    let far_away = Vec3::new(-5000.0, -5000.0, 40.0);

    assert_eq!(fire_door_target(&mut doors, "SECURITYDOOR"), 1);
    assert!(doors[0].extern_open);
    for _ in 0..10 {
        update_doors(&mut doors, far_away, p_mins, p_maxs, 0.1);
    }
    assert_eq!(
        doors[0].phase,
        DoorPhase::Open,
        "remotely fired door opens without proximity"
    );
    assert_eq!(doors[0].open_fraction, 1.0);

    // Firing again toggles it shut; with the player far away it recloses.
    assert_eq!(fire_door_target(&mut doors, "securitydoor"), 1);
    assert!(!doors[0].extern_open);
    for _ in 0..30 {
        update_doors(&mut doors, far_away, p_mins, p_maxs, 0.1);
    }
    assert_eq!(doors[0].phase, DoorPhase::Closed);
    assert_eq!(fire_door_target(&mut doors, "nosuchdoor"), 0);
}

#[test]
fn door_transform_moves_rendered_door_pixels() {
    // Minimal synthetic TexturedMesh containing a single bright door quad in front of the camera.
    let verts = vec![
        TexturedVertex {
            position: [0.0, -32.0, -32.0],
            uv: [0.0, 0.0],
            lm_uv: [0.5, 0.5],
            lighting: 1.0,
        },
        TexturedVertex {
            position: [0.0, 32.0, -32.0],
            uv: [1.0, 0.0],
            lm_uv: [0.5, 0.5],
            lighting: 1.0,
        },
        TexturedVertex {
            position: [0.0, 32.0, 32.0],
            uv: [1.0, 1.0],
            lm_uv: [0.5, 0.5],
            lighting: 1.0,
        },
        TexturedVertex {
            position: [0.0, -32.0, 32.0],
            uv: [0.0, 1.0],
            lm_uv: [0.5, 0.5],
            lighting: 1.0,
        },
    ];
    let mesh = TexturedMesh {
        vertices: verts,
        indices: vec![0, 1, 2, 0, 2, 3],
        groups: Vec::new(),
        face_ranges: Vec::new(),
        doors: vec![DoorMesh {
            model_idx: 7,
            groups: vec![DrawGroup {
                texture: None,
                index_start: 0,
                index_count: 6,
                alpha: 1.0,
            }],
        }],
        trains: Vec::new(),
        lightmap: LoadedTexture::white_1x1(),
    };
    let textures = HashMap::new();
    let view = Mat4::look_at_rh(Vec3::new(100.0, 0.0, 0.0), Vec3::ZERO, Vec3::Z);
    let proj = Mat4::perspective_rh(60f32.to_radians(), 16.0 / 9.0, 1.0, 1000.0);
    let vp = proj * view;

    let closed_img = match try_render_headless_models_with_sky_and_doors(
        &mesh,
        &textures,
        &[],
        None,
        &[(7, Mat4::IDENTITY)],
        vp,
        160,
        90,
    ) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("skipping: no usable wgpu adapter/device ({e})");
            return;
        }
    };
    let open_img = try_render_headless_models_with_sky_and_doors(
        &mesh,
        &textures,
        &[],
        None,
        &[(7, Mat4::from_translation(Vec3::new(0.0, 200.0, 0.0)))],
        vp,
        160,
        90,
    )
    .expect("open door render should succeed");

    assert!(
        closed_img.non_background_fraction(closed_img.background_sample()) > 0.05,
        "closed door quad should be visible"
    );
    assert!(
        differing_pixel_count(&closed_img.rgba, &open_img.rgba) > 100,
        "translating door transform should visibly move the rendered door"
    );
}

#[test]
fn apd_particles_render_visible_glow_pixels() {
    let apd_src = "\
APD1
  generator : Glow
    alpha   : 0 : 0x00000000 : 255
    color   : 0 : 0x00000000 : 0xFF00FF
    radius  : 0 : 0x00000000 : 28.0
    burst   : 0 : 0x00000000 : 12
    initvel : 0 : 0x00000000 : 5.0 : 15.0
";
    let apd = ApdFile::parse(apd_src.as_bytes()).expect("parse synthetic APD1");
    let instances = apd.sample_particles([0.0, 0.0, 0.0], 0.25, 42);
    assert_eq!(instances.len(), 12);

    let eye = Vec3::new(100.0, 0.0, 0.0);
    let forward = (Vec3::ZERO - eye).normalize();
    let right = forward.cross(Vec3::Z).normalize();
    let up = right.cross(forward).normalize();
    let batches = build_particle_batches(&instances, None, eye, right, up);
    assert_eq!(batches.len(), 1);
    assert!(batches[0].additive);
    assert_eq!(batches[0].vertices.len(), 12 * 6);

    let empty_mesh = TexturedMesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        groups: Vec::new(),
        face_ranges: Vec::new(),
        doors: Vec::new(),
        trains: Vec::new(),
        lightmap: LoadedTexture::white_1x1(),
    };
    let textures = HashMap::new();
    let view = Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Z);
    let proj = Mat4::perspective_rh(60f32.to_radians(), 16.0 / 9.0, 1.0, 1000.0);
    let vp = proj * view;

    let img = match try_render_headless_models_with_sky_doors_and_particles(
        &empty_mesh,
        &textures,
        &[],
        None,
        &[],
        &batches,
        vp,
        160,
        90,
    ) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("skipping: no usable wgpu adapter/device ({e})");
            return;
        }
    };
    let frac = img.non_background_fraction(img.background_sample());
    assert!(
        frac > 0.05,
        "expected visible additive particle glow, got fraction={frac:.4}"
    );
}

#[test]
fn ui_overlay_batches_draw_screen_space_hud_and_text_quads() {
    let empty_mesh = TexturedMesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        groups: Vec::new(),
        face_ranges: Vec::new(),
        doors: Vec::new(),
        trains: Vec::new(),
        lightmap: LoadedTexture::white_1x1(),
    };
    let textures = HashMap::new();
    let vp = Mat4::IDENTITY;

    let text_quads = build_text_quads(
        "BOOTS",
        16.0,
        16.0,
        16.0,
        16.0,
        12.0,
        20.0,
        200.0,
        [1.0, 1.0, 1.0, 1.0],
        FontGrid::default(),
    );
    assert_eq!(text_quads.len(), 5);

    let ui = vec![UiBatch {
        texture: LoadedTexture::white_1x1(),
        quads: vec![UiQuad {
            x: 10.0,
            y: 10.0,
            w: 140.0,
            h: 40.0,
            uv: [0.0, 0.0, 1.0, 1.0],
            color: [0.2, 0.9, 1.0, 0.9],
        }],
    }];

    let img = match try_render_headless_models_with_sky_doors_particles_and_ui(
        &empty_mesh,
        &textures,
        &[],
        None,
        &[],
        &[],
        &ui,
        vp,
        160,
        90,
    ) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("skipping: no usable wgpu adapter/device ({e})");
            return;
        }
    };
    let frac = img.non_background_fraction(img.background_sample());
    assert!(
        frac > 0.25,
        "expected visible screen-space UI panel, got fraction={frac:.4}"
    );
}

#[test]
fn mda_head_bone_morph_displaces_md2_mesh_vertices() {
    let mda_path = format!(
        "{}/../anox-mda/tests/fixtures/newface_boots.mda",
        env!("CARGO_MANIFEST_DIR")
    );
    let Ok(mda_text) = std::fs::read_to_string(&mda_path) else {
        eprintln!("skipping: fixture {mda_path} not present");
        return;
    };
    let mda = anox_mda::MdaFile::parse(&mda_text).unwrap();
    let morph = mda.decode_morph().unwrap().expect("expected $MRPH");
    let mp08 = morph.target("mp08").expect("expected mp08");
    let v0 = mp08.deltas[0].vertex_index as u16;
    let v1 = mp08.deltas[1].vertex_index as u16;
    let v2 = mp08.deltas[2].vertex_index as u16;

    let md2 = anox_md2::Md2Model {
        header: anox_md2::Md2Header {
            version: 0x2000f,
            base_version: 15,
            flags: 2,
            skinwidth: 256,
            skinheight: 256,
            framesize: 2968,
            num_skins: 0,
            num_xyz: 366,
            num_st: 3,
            num_tris: 1,
            num_glcmds: 0,
            num_frames: 1,
            num_surfaces: 0,
            resolution: [1.0, 1.0, 1.0],
            num_tags: 0,
        },
        skins: Vec::new(),
        texcoords: vec![
            anox_md2::TexCoord { s: 0, t: 0 },
            anox_md2::TexCoord { s: 256, t: 0 },
            anox_md2::TexCoord { s: 0, t: 256 },
        ],
        triangles: vec![anox_md2::Triangle {
            vertex_indices: [v0, v1, v2],
            st_indices: [0, 1, 2],
        }],
        frames: vec![anox_md2::Frame {
            name: "amb_a_007".to_string(),
            vertices: vec![
                anox_md2::Vertex {
                    position: [0.0; 3],
                    extra: vec![0, 0]
                };
                366
            ],
        }],
        glcmds: Vec::new(),
        skin_strip_counts: Vec::new(),
        tags: Vec::new(),
    };

    let neutral = anox_render::build_model_mesh(&md2, 0);
    let morphed = anox_render::build_model_mesh_with_mda_morphs(&md2, &mda, 0, &[("mp08", 1.0)]);
    assert_eq!(neutral.vertices.len(), morphed.vertices.len());
    let max_delta = neutral
        .vertices
        .iter()
        .zip(morphed.vertices.iter())
        .map(|(a, b)| (Vec3::from(b.position) - Vec3::from(a.position)).length())
        .fold(0.0f32, f32::max);
    assert!(
        max_delta > 0.05,
        "expected $BONE+$MRPH morph to move face vertices, max_delta={max_delta}"
    );
}

#[test]
fn md2_multi_skin_surface_groups_and_tag_attach() {
    let make_glcmd_v = |s: f32, t: f32, v: i32| [s.to_bits() as i32, t.to_bits() as i32, v];
    let mut glcmds = Vec::new();
    glcmds.push(3);
    glcmds.extend(make_glcmd_v(0.1, 0.2, 0));
    glcmds.extend(make_glcmd_v(0.9, 0.2, 1));
    glcmds.extend(make_glcmd_v(0.5, 0.8, 2));
    glcmds.push(3);
    glcmds.extend(make_glcmd_v(0.0, 0.0, 0));
    glcmds.extend(make_glcmd_v(1.0, 0.0, 2));
    glcmds.extend(make_glcmd_v(0.5, 1.0, 3));
    glcmds.push(0);

    let parent = anox_md2::Md2Model {
        header: anox_md2::Md2Header {
            version: 15,
            base_version: 15,
            flags: 0,
            skinwidth: 32,
            skinheight: 32,
            framesize: 60,
            num_skins: 2,
            num_xyz: 4,
            num_st: 4,
            num_tris: 2,
            num_glcmds: glcmds.len() as i32,
            num_frames: 1,
            num_surfaces: 2,
            resolution: [1.3, 1.3, 1.3],
            num_tags: 1,
        },
        skins: vec!["hair.bmp".into(), "body.bmp".into()],
        texcoords: vec![anox_md2::TexCoord { s: 0, t: 0 }; 4],
        triangles: vec![
            anox_md2::Triangle {
                vertex_indices: [0, 1, 2],
                st_indices: [0, 1, 2],
            },
            anox_md2::Triangle {
                vertex_indices: [0, 2, 3],
                st_indices: [0, 2, 3],
            },
        ],
        frames: vec![anox_md2::Frame {
            name: "idle".into(),
            vertices: vec![
                anox_md2::Vertex {
                    position: [10.0, 0.0, 20.0],
                    extra: vec![0, 0],
                },
                anox_md2::Vertex {
                    position: [14.0, 0.0, 20.0],
                    extra: vec![0, 0],
                },
                anox_md2::Vertex {
                    position: [10.0, 4.0, 20.0],
                    extra: vec![0, 0],
                },
                anox_md2::Vertex {
                    position: [10.0, 0.0, 24.0],
                    extra: vec![0, 0],
                },
            ],
        }],
        glcmds,
        skin_strip_counts: vec![1, 1],
        tags: vec![anox_md2::TaggedSurface {
            name: "Weap_A".into(),
            tri_index: 0,
        }],
    };

    let parts = anox_render::build_model_meshes(&parent, 0);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].0, 0);
    assert_eq!(parts[1].0, 1);
    assert!((parts[0].1.vertices[1].uv[0] - 0.9).abs() < 1e-6);

    let child = anox_md2::Md2Model {
        header: anox_md2::Md2Header {
            version: 15,
            base_version: 15,
            flags: 0,
            skinwidth: 32,
            skinheight: 32,
            framesize: 55,
            num_skins: 1,
            num_xyz: 3,
            num_st: 3,
            num_tris: 1,
            num_glcmds: 0,
            num_frames: 1,
            num_surfaces: 0,
            resolution: [1.0, 1.0, 1.0],
            num_tags: 1,
        },
        skins: vec!["gun.bmp".into()],
        texcoords: vec![anox_md2::TexCoord { s: 0, t: 0 }; 3],
        triangles: vec![anox_md2::Triangle {
            vertex_indices: [0, 1, 2],
            st_indices: [0, 1, 2],
        }],
        frames: vec![anox_md2::Frame {
            name: "gun".into(),
            vertices: vec![
                anox_md2::Vertex {
                    position: [0.0, 0.0, 0.0],
                    extra: vec![0, 0],
                },
                anox_md2::Vertex {
                    position: [0.0, 2.0, 0.0],
                    extra: vec![0, 0],
                },
                anox_md2::Vertex {
                    position: [0.0, 0.0, 2.0],
                    extra: vec![0, 0],
                },
            ],
        }],
        glcmds: Vec::new(),
        skin_strip_counts: Vec::new(),
        tags: vec![anox_md2::TaggedSurface {
            name: "glue_a".into(),
            tri_index: 0,
        }],
    };

    let mat = anox_render::tag_attach_mat4(&parent, 0, "weap_a", &child, 0, "glue_a")
        .expect("expected valid tag attach matrix");
    let c_origin = Vec3::from(child.tag_frame(0, "glue_a").unwrap().origin);
    let p_origin = Vec3::from(parent.tag_frame(0, "weap_a").unwrap().origin);
    assert!((mat.transform_point3(c_origin) - p_origin).length() < 1e-4);
}
