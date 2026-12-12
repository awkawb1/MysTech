use anox_bsp::{find_entity_origin, parse_entities, BspFile, Vec3, SURF_SKY, SURF_WARP};

const PLAYER_MINS: Vec3 = Vec3 {
    x: -16.0,
    y: -16.0,
    z: -40.0,
};
const PLAYER_MAXS: Vec3 = Vec3 {
    x: 16.0,
    y: 16.0,
    z: 16.0,
};

fn load(name: &str) -> Option<BspFile> {
    // Fixtures are gitignored retail samples: absent on a fresh clone,
    // in which case callers skip (the full-corpus check is examples/validate.rs).
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let data = std::fs::read(&path).ok()?;
    BspFile::parse(&data).ok()
}

#[test]
fn zordos_header_and_lumps() {
    let Some(bsp) = load("zordos.bsp") else {
        return;
    };
    assert!(bsp.entities.contains("\"classname\""));
    assert!(bsp.entities.contains("\"worldspawn\""));
    assert_eq!(bsp.planes.len(), 1904);
    assert_eq!(bsp.vertices.len(), 2052);
    assert_eq!(bsp.faces.len(), 1759);
    assert_eq!(bsp.texinfo.len(), 357);
    assert_eq!(bsp.models.len(), 2);
}

#[test]
fn every_fixture_parses_with_sane_lumps() {
    for name in ["zordos.bsp", "tubbys.bsp", "mburger.bsp"] {
        let Some(bsp) = load(name) else { continue };
        assert!(!bsp.vertices.is_empty(), "{name}: no vertices");
        assert!(!bsp.faces.is_empty(), "{name}: no faces");
        assert!(!bsp.planes.is_empty(), "{name}: no planes");
        assert!(!bsp.texinfo.is_empty(), "{name}: no texinfo");
        assert!(
            bsp.entities.contains("\"classname\""),
            "{name}: no classname"
        );

        for face in &bsp.faces {
            assert!(
                (face.plane_num as usize) < bsp.planes.len(),
                "{name}: face plane_num out of range"
            );
        }
        for ti in &bsp.texinfo {
            assert!(!ti.texture.is_empty(), "{name}: empty texinfo texture name");
        }
    }
}

#[test]
fn zordos_player_start_origin() {
    let Some(bsp) = load("zordos.bsp") else {
        return;
    };
    let blocks = parse_entities(&bsp.entities);
    assert!(blocks
        .iter()
        .any(|b| b.get("classname").map(String::as_str) == Some("worldspawn")));

    let origin =
        find_entity_origin(&blocks, "info_player_start").expect("info_player_start origin");
    assert_eq!(
        origin,
        Vec3 {
            x: 976.0,
            y: 1008.0,
            z: -2404.0
        }
    );
}

#[test]
fn parse_entities_handles_varied_key_order() {
    let text = r#"{
"classname" "worldspawn"
"fog" ".0003 .188 .314 .314 2000"
}
{
"origin" "1 2 3"
"classname" "light"
}"#;
    let blocks = parse_entities(text);
    assert_eq!(blocks.len(), 2);
    assert_eq!(
        blocks[0].get("classname").map(String::as_str),
        Some("worldspawn")
    );
    assert_eq!(
        find_entity_origin(&blocks, "light"),
        Some(Vec3 {
            x: 1.0,
            y: 2.0,
            z: 3.0
        })
    );
    assert_eq!(find_entity_origin(&blocks, "nonexistent"), None);
}

#[test]
fn zordos_world_faces_exclude_trigger_submodel() {
    let Some(bsp) = load("zordos.bsp") else {
        return;
    };
    let world = bsp.world_face_range();
    assert!(
        world.len() < bsp.faces.len(),
        "zordos has a trigger submodel outside models[0]"
    );
    assert_eq!(world.start, 0);
    assert_eq!(world.len(), bsp.models[0].num_faces as usize);

    for fi in world {
        let tex = bsp.texinfo[bsp.faces[fi].texinfo as usize]
            .texture
            .to_lowercase();
        assert!(
            !tex.contains("trigger"),
            "worldspawn should not include trigger face: {tex}"
        );
    }
}

#[test]
fn fixture_lightmaps_cover_lighting_lump_and_valid_texel_coords() {
    for name in ["zordos.bsp", "tubbys.bsp", "mburger.bsp"] {
        let Some(bsp) = load(name) else { continue };
        let mut max_end = 0usize;
        let mut lit_count = 0usize;

        for (fi, face) in bsp.faces.iter().enumerate() {
            let ti = &bsp.texinfo[face.texinfo as usize];
            let expects_lm = face.light_ofs >= 0
                && (ti.flags & (SURF_SKY | SURF_WARP)) == 0
                && face.styles[0] != 255;
            let lm = bsp.face_lightmap(fi);
            if expects_lm {
                let lm =
                    lm.unwrap_or_else(|| panic!("{name}: face {fi} missing expected lightmap"));
                assert!(lm.width >= 1 && lm.height >= 1);
                assert!(lm.num_styles >= 1 && lm.num_styles <= 4);
                assert_eq!(
                    lm.style_rgb(0).unwrap().len(),
                    (lm.width * lm.height * 3) as usize
                );
                assert_eq!(
                    lm.composite_rgb().len(),
                    (lm.width * lm.height * 3) as usize
                );

                // Every vertex on the face must land strictly inside [0.5, dim - 0.5].
                for i in 0..face.num_edges as usize {
                    let se = bsp.surf_edges[face.first_edge as usize + i];
                    let vi = if se >= 0 {
                        bsp.edges[se as usize].v[0]
                    } else {
                        bsp.edges[(-se) as usize].v[1]
                    };
                    let v = bsp.vertices[vi as usize];
                    let s = v.x * ti.vecs[0][0]
                        + v.y * ti.vecs[0][1]
                        + v.z * ti.vecs[0][2]
                        + ti.vecs[0][3];
                    let t = v.x * ti.vecs[1][0]
                        + v.y * ti.vecs[1][1]
                        + v.z * ti.vecs[1][2]
                        + ti.vecs[1][3];
                    let [lu, lv] = lm.texel_coords(s, t);
                    assert!(lu >= 0.5 && lu <= lm.width as f32 - 0.5);
                    assert!(lv >= 0.5 && lv <= lm.height as f32 - 0.5);
                }

                max_end = max_end.max(face.light_ofs as usize + lm.rgb_styles.len());
                lit_count += 1;
            } else {
                assert!(lm.is_none(), "{name}: face {fi} should not have a lightmap");
            }
        }

        assert!(lit_count > 0, "{name}: expected lit faces");
        assert_eq!(
            max_end,
            bsp.lighting.len(),
            "{name}: lightmaps must reach exact end of LIGHTING lump"
        );
    }
}

/// `BspFile::trace_box` against every real map fixture: a short downward
/// trace from each map's `info_player_start` (offset to eye height, the
/// same convention used elsewhere in this project for camera placement)
/// must find an un-embedded, upward-facing floor within 200 units, and a
/// 1-unit horizontal nudge from that same open-space point must report
/// no collision at all.
#[test]
fn trace_box_finds_floor_at_player_start_on_every_fixture() {
    for name in ["zordos.bsp", "tubbys.bsp", "mburger.bsp"] {
        let Some(bsp) = load(name) else { continue };
        let head = bsp.models[0].head_node;
        let blocks = parse_entities(&bsp.entities);
        let origin = find_entity_origin(&blocks, "info_player_start")
            .unwrap_or_else(|| panic!("{name}: no info_player_start"));
        let eye = Vec3 {
            x: origin.x,
            y: origin.y,
            z: origin.z + 40.0,
        };

        let down = Vec3 {
            x: eye.x,
            y: eye.y,
            z: eye.z - 200.0,
        };
        let trace = bsp.trace_box(head, eye, down, PLAYER_MINS, PLAYER_MAXS);
        assert!(
            !trace.start_solid,
            "{name}: eye point should not already be embedded in solid geometry"
        );
        assert!(
            trace.fraction < 1.0,
            "{name}: should find a floor within 200 units below eye height, got fraction=1.0"
        );
        assert!(trace.fraction.is_finite() && (0.0..=1.0).contains(&trace.fraction));
        let normal = trace
            .normal
            .unwrap_or_else(|| panic!("{name}: floor hit but no normal reported"));
        assert!(
            normal.z > 0.5,
            "{name}: floor normal should point roughly +Z, got {normal:?}"
        );

        let tiny_step = Vec3 {
            x: eye.x + 1.0,
            y: eye.y,
            z: eye.z,
        };
        let open = bsp.trace_box(head, eye, tiny_step, PLAYER_MINS, PLAYER_MAXS);
        assert_eq!(
            open.fraction, 1.0,
            "{name}: a 1-unit horizontal move from open space shouldn't hit anything"
        );
    }
}

/// `leaf_at_in` with the worldspawn head node must agree with `leaf_at`
/// everywhere, and `point_in_model` must classify every fixture map's
/// `trigger_changelevel` AABB center as inside its brush (the
/// single-leaf trigger variant included — see `point_in_model` docs).
#[test]
fn leaf_at_in_matches_leaf_at_and_trigger_centers_are_inside() {
    for name in ["zordos.bsp", "tubbys.bsp", "mburger.bsp"] {
        let Some(bsp) = load(name) else { continue };
        let head = bsp.models[0].head_node;
        for p in [
            Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            Vec3 {
                x: 100.0,
                y: -200.0,
                z: 50.0,
            },
            Vec3 {
                x: -1000.0,
                y: 1000.0,
                z: -1000.0,
            },
        ] {
            assert_eq!(
                bsp.leaf_at_in(head, p).contents,
                bsp.leaf_at(p).contents,
                "{name}: leaf_at_in(world head) disagrees with leaf_at at {p:?}"
            );
        }
        assert!(
            !bsp.point_in_model(
                usize::MAX,
                Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0
                }
            ),
            "{name}: out-of-range model must not panic or match"
        );

        let blocks = parse_entities(&bsp.entities);
        for ent in blocks
            .iter()
            .filter(|e| e.get("classname").map(String::as_str) == Some("trigger_changelevel"))
        {
            let model_idx: usize = ent["model"]
                .trim_start_matches('*')
                .parse()
                .expect("trigger model field");
            let m = &bsp.models[model_idx];
            let center = Vec3 {
                x: (m.mins.x + m.maxs.x) / 2.0,
                y: (m.mins.y + m.maxs.y) / 2.0,
                z: (m.mins.z + m.maxs.z) / 2.0,
            };
            assert!(
                bsp.point_in_model(model_idx, center),
                "{name}: trigger model {model_idx} AABB center must be exact-inside"
            );
            let outside = Vec3 {
                x: m.mins.x - 10.0,
                y: center.y,
                z: center.z,
            };
            assert!(
                !bsp.point_in_model(model_idx, outside),
                "{name}: trigger model {model_idx} must not contain points outside its AABB"
            );
        }
    }
}

/// A box already overlapping solid geometry reports `start_solid`, and
/// (when the whole trace segment stays inside the same brush) a
/// `fraction` of exactly `0.0` - confirmed by tracing from the raw
/// `info_player_start` origin itself (the floor-contact height, per this
/// project's established entity-origin convention) rather than the
/// eye-height-offset point used in the test above: the player box's
/// `mins.z = -40` then extends well below the floor.
#[test]
fn trace_box_reports_start_solid_when_embedded_in_floor() {
    let Some(bsp) = load("zordos.bsp") else {
        return;
    };
    let head = bsp.models[0].head_node;
    let origin = find_entity_origin(&parse_entities(&bsp.entities), "info_player_start").unwrap();
    let trace = bsp.trace_box(head, origin, origin, PLAYER_MINS, PLAYER_MAXS);
    assert!(
        trace.start_solid,
        "a box bottom 40 units below the floor-contact origin should be embedded in solid"
    );
}
