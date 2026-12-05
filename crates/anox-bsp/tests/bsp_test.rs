use anox_bsp::{find_entity_origin, parse_entities, BspFile, Vec3};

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
