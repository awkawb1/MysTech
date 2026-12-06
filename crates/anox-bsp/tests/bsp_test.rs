use anox_bsp::{find_entity_origin, parse_entities, BspFile, Vec3, SURF_SKY, SURF_WARP};

fn load(name: &str) -> BspFile {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let data = std::fs::read(&path).expect("read fixture");
    BspFile::parse(&data).expect("parse bsp")
}

#[test]
fn zordos_header_and_lumps() {
    let bsp = load("zordos.bsp");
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
        let bsp = load(name);
        assert!(!bsp.vertices.is_empty(), "{name}: no vertices");
        assert!(!bsp.faces.is_empty(), "{name}: no faces");
        assert!(!bsp.planes.is_empty(), "{name}: no planes");
        assert!(!bsp.texinfo.is_empty(), "{name}: no texinfo");
        assert!(bsp.entities.contains("\"classname\""), "{name}: no classname");

        for face in &bsp.faces {
            assert!((face.plane_num as usize) < bsp.planes.len(), "{name}: face plane_num out of range");
        }
        for ti in &bsp.texinfo {
            assert!(!ti.texture.is_empty(), "{name}: empty texinfo texture name");
        }
    }
}

#[test]
fn zordos_player_start_origin() {
    let bsp = load("zordos.bsp");
    let blocks = parse_entities(&bsp.entities);
    assert!(blocks.iter().any(|b| b.get("classname").map(String::as_str) == Some("worldspawn")));

    let origin = find_entity_origin(&blocks, "info_player_start").expect("info_player_start origin");
    assert_eq!(origin, Vec3 { x: 976.0, y: 1008.0, z: -2404.0 });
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
    assert_eq!(blocks[0].get("classname").map(String::as_str), Some("worldspawn"));
    assert_eq!(find_entity_origin(&blocks, "light"), Some(Vec3 { x: 1.0, y: 2.0, z: 3.0 }));
    assert_eq!(find_entity_origin(&blocks, "nonexistent"), None);
}

#[test]
fn zordos_world_faces_exclude_trigger_submodel() {
    let bsp = load("zordos.bsp");
    let world = bsp.world_face_range();
    assert!(world.len() < bsp.faces.len(), "zordos has a trigger submodel outside models[0]");
    assert_eq!(world.start, 0);
    assert_eq!(world.len(), bsp.models[0].num_faces as usize);

    for fi in world {
        let tex = bsp.texinfo[bsp.faces[fi].texinfo as usize].texture.to_lowercase();
        assert!(!tex.contains("trigger"), "worldspawn should not include trigger face: {tex}");
    }
}

#[test]
fn fixture_lightmaps_cover_lighting_lump_and_valid_texel_coords() {
    for name in ["zordos.bsp", "tubbys.bsp", "mburger.bsp"] {
        let bsp = load(name);
        let mut max_end = 0usize;
        let mut lit_count = 0usize;

        for (fi, face) in bsp.faces.iter().enumerate() {
            let ti = &bsp.texinfo[face.texinfo as usize];
            let expects_lm = face.light_ofs >= 0 && (ti.flags & (SURF_SKY | SURF_WARP)) == 0 && face.styles[0] != 255;
            let lm = bsp.face_lightmap(fi);
            if expects_lm {
                let lm = lm.unwrap_or_else(|| panic!("{name}: face {fi} missing expected lightmap"));
                assert!(lm.width >= 1 && lm.height >= 1);
                assert!(lm.num_styles >= 1 && lm.num_styles <= 4);
                assert_eq!(lm.style_rgb(0).unwrap().len(), (lm.width * lm.height * 3) as usize);
                assert_eq!(lm.composite_rgb().len(), (lm.width * lm.height * 3) as usize);

                // Every vertex on the face must land strictly inside [0.5, dim - 0.5].
                for i in 0..face.num_edges as usize {
                    let se = bsp.surf_edges[face.first_edge as usize + i];
                    let vi = if se >= 0 { bsp.edges[se as usize].v[0] } else { bsp.edges[(-se) as usize].v[1] };
                    let v = bsp.vertices[vi as usize];
                    let s = v.x * ti.vecs[0][0] + v.y * ti.vecs[0][1] + v.z * ti.vecs[0][2] + ti.vecs[0][3];
                    let t = v.x * ti.vecs[1][0] + v.y * ti.vecs[1][1] + v.z * ti.vecs[1][2] + ti.vecs[1][3];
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
        assert_eq!(max_end, bsp.lighting.len(), "{name}: lightmaps must reach exact end of LIGHTING lump");
    }
}
