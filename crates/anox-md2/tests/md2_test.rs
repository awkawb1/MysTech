use anox_md2::Md2Model;
use std::fs;
use std::path::Path;

fn fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name))
        .unwrap_or_else(|e| panic!("reading fixture {name}: {e}"))
}

#[test]
fn tritest1_flags0_5byte_vertex() {
    let data = fixture("tritest1.md2");
    let model = Md2Model::parse(&data).unwrap();
    assert_eq!(model.header.base_version, 15);
    assert_eq!(model.header.flags, 0);
    assert_eq!(model.header.num_xyz, 3);
    assert_eq!(model.frames.len(), 1);
    assert_eq!(model.frames[0].vertices.len(), 3);
    assert_eq!(model.frames[0].name, "tritest1");
    for v in &model.frames[0].vertices {
        for c in v.position {
            assert!(c.is_finite());
        }
        assert_eq!(v.extra.len(), 2); // 5-byte record - 3 position bytes
    }
}

#[test]
fn psi_sphere_flags1_multiframe() {
    let data = fixture("psi-sphere.md2");
    let model = Md2Model::parse(&data).unwrap();
    assert_eq!(model.header.base_version, 15);
    assert_eq!(model.header.flags, 1);
    assert_eq!(model.frames.len(), 2);
    for frame in &model.frames {
        assert_eq!(frame.vertices.len(), model.header.num_xyz as usize);
        for v in &frame.vertices {
            assert_eq!(v.extra.len(), 3); // 6-byte record - 3 position bytes
            for c in v.position {
                assert!(c.is_finite());
            }
        }
    }
    assert!(!model.triangles.is_empty());
    assert!(!model.texcoords.is_empty());
}

#[test]
fn sixsphere_flags2_8byte_vertex() {
    let data = fixture("6sphere.md2");
    let model = Md2Model::parse(&data).unwrap();
    assert_eq!(model.header.flags, 2);
    assert_eq!(model.frames[0].vertices.len(), model.header.num_xyz as usize);
    for v in &model.frames[0].vertices {
        assert_eq!(v.extra.len(), 5); // 8-byte record - 3 position bytes
    }
}

#[test]
fn sphere_base_version_12_anomaly_still_parses() {
    // base_version=12, flags=1, but an 8-byte (not 6-byte) vertex record -
    // the one real file that breaks the flags->size correlation. Parsing
    // must still succeed because bytes_per_vertex is derived from
    // framesize/num_xyz directly, not from flags.
    let data = fixture("sphere.md2");
    let model = Md2Model::parse(&data).unwrap();
    assert_eq!(model.header.base_version, 12);
    assert_eq!(model.header.flags, 1);
    assert_eq!(model.frames[0].vertices.len(), model.header.num_xyz as usize);
    for v in &model.frames[0].vertices {
        assert_eq!(v.extra.len(), 5); // real record is 8 bytes, like flags=2
        for c in v.position {
            assert!(c.is_finite());
        }
    }
}

#[test]
fn every_fixture_has_sane_skins_and_triangles() {
    for name in ["tritest1.md2", "psi-sphere.md2", "6sphere.md2", "sphere.md2"] {
        let data = fixture(name);
        let model = Md2Model::parse(&data).unwrap();
        for skin in &model.skins {
            assert!(!skin.is_empty(), "{name}: empty skin name");
        }
        for tri in &model.triangles {
            for &idx in &tri.vertex_indices {
                assert!(
                    (idx as i32) < model.header.num_xyz,
                    "{name}: triangle vertex index {idx} out of range"
                );
            }
            for &idx in &tri.st_indices {
                assert!(
                    (idx as i32) < model.header.num_st,
                    "{name}: triangle st index {idx} out of range"
                );
            }
        }
    }
}
