use anox_md2::{Md2Model, TagFrame};
use std::fs;
use std::path::Path;

fn fixture(name: &str) -> Option<Vec<u8>> {
    // Fixtures are gitignored retail samples: absent on a fresh clone,
    // in which case callers skip (full-corpus check: examples/validate.rs).
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .ok()
}

#[test]
fn tritest1_flags0_5byte_vertex() {
    let Some(data) = fixture("tritest1.md2") else {
        return;
    };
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
    let Some(data) = fixture("psi-sphere.md2") else {
        return;
    };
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
    let Some(data) = fixture("6sphere.md2") else {
        return;
    };
    let model = Md2Model::parse(&data).unwrap();
    assert_eq!(model.header.flags, 2);
    assert_eq!(
        model.frames[0].vertices.len(),
        model.header.num_xyz as usize
    );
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
    let Some(data) = fixture("sphere.md2") else {
        return;
    };
    let model = Md2Model::parse(&data).unwrap();
    assert_eq!(model.header.base_version, 12);
    assert_eq!(model.header.flags, 1);
    assert_eq!(
        model.frames[0].vertices.len(),
        model.header.num_xyz as usize
    );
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
    for name in [
        "tritest1.md2",
        "psi-sphere.md2",
        "6sphere.md2",
        "sphere.md2",
    ] {
        let Some(data) = fixture(name) else { continue };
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
        // Extended 96-byte v15 header invariants on every real fixture.
        assert_eq!(
            model.header.num_surfaces, model.header.num_skins,
            "{name}: num_surfaces != num_skins"
        );
        assert_eq!(
            model.skin_strip_counts.len(),
            model.skins.len(),
            "{name}: strip count len"
        );
        let groups = model.surface_groups();
        assert_eq!(
            groups.len(),
            model.skins.len(),
            "{name}: surface_groups len"
        );
        let total_group_tris: usize = groups.iter().map(|g| g.triangles.len()).sum();
        assert_eq!(
            total_group_tris,
            model.triangles.len(),
            "{name}: surface_groups tri total"
        );
        for tag in &model.tags {
            assert!(!tag.name.is_empty());
            assert!((tag.tri_index as usize) < model.triangles.len());
            assert!(model.tag(&tag.name.to_uppercase()).is_some());
        }
    }
}

#[test]
fn surface_groups_split_multi_skin_glcmds_and_preserve_uvs() {
    // Build a minimal valid 96-byte extended v15 MD2 with 2 skins, 2 strips
    // (1 strip per skin), and 2 tagged surfaces (including an 8-char non-NUL name).
    let mut data = vec![0u8; 96];
    data[0..4].copy_from_slice(b"IDP2");
    let write_i32 =
        |buf: &mut [u8], off: usize, v: i32| buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    let write_f32 =
        |buf: &mut [u8], off: usize, v: f32| buf[off..off + 4].copy_from_slice(&v.to_le_bytes());

    let ofs_skins = 96usize;
    let ofs_st = ofs_skins + 2 * 64;
    let ofs_tris = ofs_st + 4 * 4;
    let ofs_frames = ofs_tris + 2 * 12;
    let framesize = 40 + 4 * 5; // flags=0 => 5 bytes/vert
    let ofs_glcmds = ofs_frames + framesize;
    // 2 strips of 3 verts each + 0 terminator = (1 + 9) * 2 + 1 = 21 i32s
    let num_glcmds = 21usize;
    let ofs_surfaces = ofs_glcmds + num_glcmds * 4;
    let ofs_tags = ofs_surfaces + 2 * 2;
    let ofs_end = ofs_tags + 2 * 12;

    write_i32(&mut data, 4, 15);
    write_i32(&mut data, 8, 32);
    write_i32(&mut data, 12, 32);
    write_i32(&mut data, 16, framesize as i32);
    write_i32(&mut data, 20, 2); // num_skins
    write_i32(&mut data, 24, 4); // num_xyz
    write_i32(&mut data, 28, 4); // num_st
    write_i32(&mut data, 32, 2); // num_tris
    write_i32(&mut data, 36, num_glcmds as i32);
    write_i32(&mut data, 40, 1); // num_frames
    write_i32(&mut data, 44, ofs_skins as i32);
    write_i32(&mut data, 48, ofs_st as i32);
    write_i32(&mut data, 52, ofs_tris as i32);
    write_i32(&mut data, 56, ofs_frames as i32);
    write_i32(&mut data, 60, ofs_glcmds as i32);
    write_i32(&mut data, 64, ofs_end as i32);
    write_i32(&mut data, 68, 2); // num_surfaces
    write_i32(&mut data, 72, ofs_surfaces as i32);
    write_f32(&mut data, 76, 1.3);
    write_f32(&mut data, 80, 1.3);
    write_f32(&mut data, 84, 1.3);
    write_i32(&mut data, 88, 2); // num_tags
    write_i32(&mut data, 92, ofs_tags as i32);

    data.resize(ofs_end, 0);
    data[ofs_skins..ofs_skins + 9].copy_from_slice(b"skin0.bmp");
    data[ofs_skins + 64..ofs_skins + 73].copy_from_slice(b"skin1.bmp");

    // Two triangles: (0, 1, 2) and (0, 2, 3)
    let tris: [[u16; 3]; 2] = [[0, 1, 2], [0, 2, 3]];
    for (ti, t) in tris.iter().enumerate() {
        let o = ofs_tris + ti * 12;
        for c in 0..3 {
            data[o + c * 2..o + c * 2 + 2].copy_from_slice(&t[c].to_le_bytes());
            data[o + 6 + c * 2..o + 8 + c * 2].copy_from_slice(&t[c].to_le_bytes());
        }
    }

    // Frame 0: scale = (1, 1, 1), translate = (0, 0, 0), 4 non-collinear verts
    write_f32(&mut data, ofs_frames, 1.0);
    write_f32(&mut data, ofs_frames + 4, 1.0);
    write_f32(&mut data, ofs_frames + 8, 1.0);
    data[ofs_frames + 24..ofs_frames + 28].copy_from_slice(b"idle");
    let pts: [[u8; 3]; 4] = [[0, 0, 0], [10, 0, 0], [0, 10, 0], [0, 0, 10]];
    for (vi, p) in pts.iter().enumerate() {
        let o = ofs_frames + 40 + vi * 5;
        data[o..o + 3].copy_from_slice(p);
    }

    // glcmds: strip 0 (skin 0) -> verts 0,1,2 with high-precision float UVs;
    //         strip 1 (skin 1) -> verts 0,2,3; terminator 0.
    let mut gl = Vec::<i32>::new();
    let push_v = |gl: &mut Vec<i32>, s: f32, t: f32, v: i32| {
        gl.push(s.to_bits() as i32);
        gl.push(t.to_bits() as i32);
        gl.push(v);
    };
    gl.push(3);
    push_v(&mut gl, 0.125, 0.25, 0);
    push_v(&mut gl, 0.995, 0.005, 1);
    push_v(&mut gl, 0.5, 0.75, 2);
    gl.push(3);
    push_v(&mut gl, 0.0, 0.0, 0);
    push_v(&mut gl, 1.0, 0.0, 2);
    push_v(&mut gl, 0.5, 1.0, 3);
    gl.push(0);
    for (i, &w) in gl.iter().enumerate() {
        write_i32(&mut data, ofs_glcmds + i * 4, w);
    }

    // Per-skin strip counts: [1, 1]
    data[ofs_surfaces..ofs_surfaces + 2].copy_from_slice(&1u16.to_le_bytes());
    data[ofs_surfaces + 2..ofs_surfaces + 4].copy_from_slice(&1u16.to_le_bytes());

    // Tags: "Weap_A" -> tri 0, "muzzle_1" (full 8 bytes, no NUL) -> tri 1
    data[ofs_tags..ofs_tags + 6].copy_from_slice(b"Weap_A");
    data[ofs_tags + 8..ofs_tags + 12].copy_from_slice(&0u32.to_le_bytes());
    data[ofs_tags + 12..ofs_tags + 20].copy_from_slice(b"muzzle_1");
    data[ofs_tags + 20..ofs_tags + 24].copy_from_slice(&1u32.to_le_bytes());

    let model = Md2Model::parse(&data).unwrap();
    assert_eq!(model.skin_strip_counts, vec![1, 1]);
    let groups = model.surface_groups();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].skin_index, 0);
    assert_eq!(groups[0].triangles.len(), 1);
    assert!((groups[0].triangles[0].corners[1].uv[0] - 0.995).abs() < 1e-6);
    assert_eq!(groups[1].skin_index, 1);
    assert_eq!(groups[1].triangles[0].corners[2].vertex_index, 3);

    assert_eq!(model.tags.len(), 2);
    assert_eq!(model.tag("weap_a").unwrap().tri_index, 0);
    assert_eq!(model.tag("MUZZLE_1").unwrap().tri_index, 1);
    let tf = model
        .tag_frame(0, "weap_a")
        .expect("non-degenerate tag frame");
    assert!((tf.z_axis[2] - 1.0).abs() < 1e-5);
}

#[test]
fn tag_frame_attach_transform_maps_child_onto_parent() {
    let parent =
        TagFrame::from_triangle([10.0, 20.0, 30.0], [10.0, 25.0, 30.0], [10.0, 20.0, 35.0])
            .unwrap();
    let child = TagFrame::from_triangle([1.0, 2.0, 3.0], [4.0, 2.0, 3.0], [1.0, 5.0, 3.0]).unwrap();
    let m = TagFrame::attach_transform(parent, child);
    let mul_pt = |p: [f32; 3]| -> [f32; 3] {
        [
            m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
            m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
            m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
        ]
    };
    let mapped_origin = mul_pt(child.origin);
    for (got, want) in mapped_origin.iter().zip(parent.origin.iter()) {
        assert!((got - want).abs() < 1e-4);
    }
    let child_tip = [
        child.origin[0] + child.x_axis[0],
        child.origin[1] + child.x_axis[1],
        child.origin[2] + child.x_axis[2],
    ];
    let mapped_tip = mul_pt(child_tip);
    let parent_tip = [
        parent.origin[0] + parent.x_axis[0],
        parent.origin[1] + parent.x_axis[1],
        parent.origin[2] + parent.x_axis[2],
    ];
    for (got, want) in mapped_tip.iter().zip(parent_tip.iter()) {
        assert!((got - want).abs() < 1e-4);
    }

    // Degenerate triangle (collapsed attachment tag) returns None.
    assert!(TagFrame::from_triangle([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], [1.0, 2.0, 3.0]).is_none());
}
