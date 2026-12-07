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
            assert_eq!(v.extra.len(), 2); // 6-byte record - 4 packed 11-10-11 position bytes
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
        assert_eq!(v.extra.len(), 2); // 8-byte record - 6 u16 position bytes
    }
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &model.frames[0].vertices {
        for i in 0..3 {
            min[i] = min[i].min(v.position[i]);
            max[i] = max[i].max(v.position[i]);
        }
    }
    // 6sphere.md2 is Ion Storm's 16-bit precision test sphere (~148.3 x 148.3 x 136.0).
    assert!((max[0] - min[0] - 148.3).abs() < 0.5);
    assert!((max[1] - min[1] - 148.3).abs() < 0.5);
    assert!((max[2] - min[2] - 136.0).abs() < 0.5);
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
        assert_eq!(v.extra.len(), 4); // v12: 4-byte 11-10-11 position + 4-byte normal/extra
        for c in v.position {
            assert!(c.is_finite());
        }
    }
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in &model.frames[0].vertices {
        for i in 0..3 {
            min[i] = min[i].min(v.position[i]);
            max[i] = max[i].max(v.position[i]);
        }
    }
    // Decodes to the exact same ~148.3 x 148.3 x 136.0 sphere as 6sphere.md2.
    assert!((max[0] - min[0] - 148.3).abs() < 0.5);
    assert!((max[1] - min[1] - 148.3).abs() < 0.5);
    assert!((max[2] - min[2] - 136.0).abs() < 0.5);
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
