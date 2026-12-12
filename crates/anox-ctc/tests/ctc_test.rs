use anox_ctc::{CtcError, CtcModel};
use std::fs;

fn fixture(name: &str) -> Option<Vec<u8>> {
    // Fixtures are gitignored retail samples: absent on a fresh clone,
    // in which case callers skip (full-corpus check: examples/validate.rs).
    fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .ok()
}

#[test]
fn backdrop_a_three_skins() {
    let Some(data) = fixture("backdrop_a.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.header.version, 11);
    assert_eq!(model.header.num_skins, 3);
    assert_eq!(model.skins, vec!["backdrop_a.bmp".to_string(); 3]);
    assert_eq!(model.section_table[0], 144 + 64 * 3);
    assert_eq!(model.section_table[15] as usize, data.len());
    assert_eq!(model.payload.len(), data.len() - (144 + 64 * 3));
}

#[test]
fn spiece3_two_skins() {
    let Some(data) = fixture("spiece3.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.header.num_skins, 2);
    assert_eq!(model.skins.len(), 2);
    assert_eq!(model.section_table[0], 144 + 64 * 2);
}

#[test]
fn newsring_three_skins_with_blank_first_slot() {
    let Some(data) = fixture("newsring.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.header.num_skins, 3);
    assert_eq!(model.skins.len(), 3);
    // The first skin slot is empty for this particular model (observed by
    // hand) - confirms empty slots are valid, not a parse error.
    assert_eq!(model.skins[0], "");
    assert_eq!(model.section_table[0], 144 + 64 * 3);
}

#[test]
fn rowdy_ctc_new_version_8_parses_byte_exact() {
    let Some(data) = fixture("rowdy.ctc_new") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();

    assert_eq!(model.header.version, 8);
    assert_eq!(model.header.num_skins, 4);
    assert_eq!(model.skins, vec!["newrowdy.bmp".to_string(); 4]);
    // The skins table does NOT start at the fixed byte 144 that every real
    // `version == 11` file uses - this is the one confirmed structural
    // difference that makes v8 need its own header parse.
    assert_ne!(model.section_table[0], 144 + 64 * 4);
    assert_eq!(
        model.section_table[0], 388,
        "skins table ends at byte 388, not 144+64*4"
    );
    assert_eq!(model.section_table[15] as usize, data.len());

    assert_eq!(model.num_triangles(), 608);
    assert_eq!(model.num_keyframes(), 263);
    assert_eq!(model.sections.vertex_block_a.len(), 316);
    assert_eq!(model.sections.vertex_block_b, model.sections.vertex_block_a);
    assert_eq!(model.vertices().len(), 316);
    assert_eq!(model.triangles().len(), 608);
    assert_eq!(model.sections.block_164.len(), 30, "30 skeleton bones");
    assert!(model.sections.stgw_chunk.starts_with(b"STGW"));
    let weights = model
        .vertex_weights
        .as_ref()
        .expect("v8 STGW chunk should decode");
    assert_eq!(weights.len(), 316);
    assert_eq!(
        model.sections.block_g.len(),
        14,
        "14 named animation sequences"
    );
    assert_eq!(
        model.sections.bones.len(),
        291,
        "291 secondary vertex-pair bone records"
    );
    assert_eq!(model.sections.frames.len(), 608);
    assert!(
        model.sections.frame_tail.is_empty(),
        "the one real v8 file has no trailing corner-color data"
    );

    // Facial morph targets, named exactly like v11's (`1_Mouth_A`, ...) -
    // confirms the payload section *semantics* are shared across versions,
    // only the header differs.
    assert!(!model.sections.names_and_data.is_empty());
    assert!(model
        .sections
        .names_and_data
        .windows(9)
        .any(|w| w == b"1_Mouth_A"));

    // v8 has no per-skin name/end-index descriptors on disk (unlike v11) -
    // `skin_groups()` still resolves real triangle-count ranges from the
    // `num_skins * 4`-byte prefix that *does* exist, summing to the total
    // triangle count, with an empty (not fabricated) name per group.
    let groups = model.skin_groups();
    assert_eq!(groups.len(), 4);
    assert_eq!(groups.iter().map(|g| g.triangle_count).sum::<usize>(), 608);
    assert!(groups.iter().all(|g| g.name.is_empty()));

    // Every byte of the file is accounted for by the confirmed sections -
    // no gap and no leftover past the last one.
    let skins_end = model.section_table[0] as usize;
    assert_eq!(skins_end + model.payload.len(), data.len());
}

#[test]
fn version_9_and_10_remain_unsupported() {
    for bad_version in [9u16, 10] {
        let Some(mut data) = fixture("backdrop_a.ctc") else {
            continue;
        };
        data[4..8].copy_from_slice(&(bad_version as u32).to_le_bytes());
        let err = CtcModel::parse(&data).unwrap_err();
        assert!(matches!(err, CtcError::UnsupportedVersion(v) if v == bad_version));
    }
}

#[test]
fn every_fixture_payload_reaches_eof() {
    for name in [
        "backdrop_a.ctc",
        "spiece3.ctc",
        "newsring.ctc",
        "sparks.ctc",
    ] {
        let Some(data) = fixture(name) else { continue };
        let model = CtcModel::parse(&data).unwrap();
        let skins_end = 144 + 64 * model.header.num_skins as usize;
        assert_eq!(skins_end + model.payload.len(), data.len(), "{name}");
    }
}

#[test]
fn sparks_has_bones_and_frames_and_stgw_magic() {
    let Some(data) = fixture("sparks.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), 26);
    assert!(!model.sections.frames.is_empty());
    assert!(model.sections.stgw_chunk.starts_with(b"STGW"));
}

#[test]
fn backdrop_a_has_no_bones_but_still_has_stgw_chunk() {
    // backdrop_a is a static prop, not a character - raw[15] (bone count)
    // is 0 for it, but the STGW sub-chunk is present regardless of
    // whether the model has a skeleton.
    let Some(data) = fixture("backdrop_a.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), 0);
    assert!(model.sections.stgw_chunk.starts_with(b"STGW"));
}

#[test]
fn newsring_bone_count_matches_header() {
    let Some(data) = fixture("newsring.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), model.header.raw[15] as usize);
    assert_eq!(model.sections.bones.len(), 84);
}

#[test]
fn sparks_bone_vertex_indices_are_in_bounds() {
    // bones.vertex_a/vertex_b are indices into vertex_block_a - confirmed
    // across 139/140 real character files (see module docs).
    let Some(data) = fixture("sparks.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), 26);
    let va_len = model.sections.vertex_block_a.len() as u32;
    for bone in &model.sections.bones {
        assert!(
            bone.vertex_a < va_len,
            "vertex_a {} >= {va_len}",
            bone.vertex_a
        );
        assert!(
            bone.vertex_b < va_len,
            "vertex_b {} >= {va_len}",
            bone.vertex_b
        );
    }
}

#[test]
fn stiletto_vertex_weights_sum_to_one() {
    let Some(data) = fixture("stiletto.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    let weights = model
        .vertex_weights
        .expect("stiletto.ctc's stgw_chunk should parse");
    assert_eq!(weights.len(), model.sections.vertex_block_a.len());
    assert_eq!(weights.len(), 364);
    for (i, w) in weights.iter().enumerate() {
        // Within f32 rounding error of 1.0, not exactly 1.0 - see module
        // docs (the real data's deviation is consistently ~1 f32 ULP).
        let sum: f64 = w.iter().map(|bw| bw.weight as f64).sum();
        assert!(
            (sum - 1.0).abs() < 1e-5,
            "vertex {i} weight sum = {sum}, expected ~1.0"
        );
        for bw in w {
            assert!((bw.bone_index as usize) < model.sections.vertex_block_a.len());
        }
    }
}

#[test]
fn stiletto_bone_vertex_indices_are_in_bounds() {
    let Some(data) = fixture("stiletto.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), 324);
    let va_len = model.sections.vertex_block_a.len() as u32;
    for bone in &model.sections.bones {
        assert!(bone.vertex_a < va_len);
        assert!(bone.vertex_b < va_len);
    }
}

#[test]
fn backdrop_a_vertex_weights_parse_despite_zero_bones() {
    // backdrop_a is a static prop with zero bones; its stgw_chunk still
    // parses (every vertex gets a trivial 1-entry, weight-1.0 list) since
    // the per-vertex weight table exists independent of whether a
    // skeleton does - confirmed across all 140/140 real version-11 files.
    let Some(data) = fixture("backdrop_a.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), 0);
    let weights = model
        .vertex_weights
        .expect("backdrop_a.ctc's stgw_chunk should parse");
    assert_eq!(weights.len(), model.sections.vertex_block_a.len());
}

#[test]
fn all_section_arrays_agree_with_their_header_counts() {
    for name in [
        "backdrop_a.ctc",
        "spiece3.ctc",
        "newsring.ctc",
        "sparks.ctc",
    ] {
        let Some(data) = fixture(name) else { continue };
        let model = CtcModel::parse(&data).unwrap();
        let raw = &model.header.raw;
        assert_eq!(
            model.sections.vertex_block_a.len(),
            raw[5] as usize,
            "{name}"
        );
        assert_eq!(
            model.sections.vertex_block_b.len(),
            raw[5] as usize,
            "{name}"
        );
        assert_eq!(model.sections.tri_block.len(), raw[6] as usize, "{name}");
        assert_eq!(model.sections.block_164.len(), raw[11] as usize, "{name}");
        assert_eq!(model.sections.block_g.len(), raw[10] as usize, "{name}");
        assert_eq!(
            model.sections.per_skin_extra.len(),
            raw[4] as usize,
            "{name}"
        );
        assert_eq!(model.sections.bones.len(), raw[15] as usize, "{name}");
        assert_eq!(model.sections.frames.len(), raw[7] as usize, "{name}");
        assert_eq!(model.sections.frame_tail.len(), raw[17] as usize, "{name}");
    }
}

#[test]
fn stiletto_decoded_geometry_skeleton_animations_and_morphs() {
    let Some(data) = fixture("stiletto.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();

    let verts = model.vertices();
    assert_eq!(verts.len(), 364);
    for v in &verts {
        assert!(v.position.iter().all(|c| c.is_finite()));
        let nl = (v.normal[0].powi(2) + v.normal[1].powi(2) + v.normal[2].powi(2)).sqrt();
        assert!(
            (nl - 1.0).abs() < 1e-3,
            "expected unit normal, got len={nl}"
        );
    }

    let groups = model.skin_groups();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].name, "Hair");
    assert_eq!(groups[0].first_triangle, 0);
    assert_eq!(groups[0].triangle_count, 31);
    assert_eq!(groups[1].name, "Auto_2");
    assert_eq!(groups[1].first_triangle, 31);
    assert_eq!(groups[1].triangle_count, 643);

    let tris = model.triangles();
    assert_eq!(tris.len(), 674);
    assert_eq!(tris[0].skin_index, 0);
    assert_eq!(tris[30].skin_index, 0);
    assert_eq!(tris[31].skin_index, 1);
    assert_eq!(tris[673].skin_index, 1);
    for t in &tris {
        assert!(t
            .vertex_indices
            .iter()
            .all(|&vi| (vi as usize) < verts.len()));
        assert!(t
            .uvs
            .iter()
            .all(|uv| uv[0].is_finite() && uv[1].is_finite()));
    }

    let skel = model.skeleton_bones();
    assert_eq!(skel.len(), 39);
    assert_eq!(skel[0].parent, None);
    assert_eq!(skel[1].parent, Some(0));
    let weights = model.vertex_weights.as_ref().unwrap();
    assert!(weights
        .iter()
        .flatten()
        .all(|bw| (bw.bone_index as usize) < skel.len()));

    let anims = model.animations();
    assert_eq!(anims.len(), 36);
    assert_eq!(anims[0].name, "amb_a");
    assert_eq!(anims[0].frame_count, 27);
    assert_eq!(model.num_keyframes(), 602);
    assert_eq!(model.keyframe_tracks_per_frame(), 40);
    let kf0 = model.keyframe(0).unwrap();
    assert_eq!(kf0.len(), 40);

    let morphs = model.morph_targets();
    assert_eq!(morphs.len(), 18);
    assert_eq!(morphs[0].name, "1_Mouth_A");
    assert_eq!(morphs[0].vertex_indices.len(), 45);
    assert_eq!(morphs[0].positions.len(), 45);
    assert!(morphs[0]
        .vertex_indices
        .iter()
        .all(|&vi| (vi as usize) < verts.len()));
    assert!(model.corner_colors().is_none());
}

#[test]
fn backdrop_a_decoded_triangles_and_corner_colors() {
    let Some(data) = fixture("backdrop_a.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.vertices().len(), 24);
    assert_eq!(model.triangles().len(), 18);
    let groups = model.skin_groups();
    assert_eq!(groups.len(), 3);
    assert_eq!(groups.iter().map(|g| g.triangle_count).sum::<usize>(), 18);
    let colors = model
        .corner_colors()
        .expect("backdrop_a has per-corner colors");
    assert_eq!(colors.len(), 54);
    assert!(model.morph_targets().is_empty());
}

#[test]
fn stiletto_skin_frame_produces_upright_finite_character_pose() {
    let Some(data) = fixture("stiletto.ctc") else {
        return;
    };
    let model = CtcModel::parse(&data).unwrap();

    for frame in [0usize, 10, model.num_keyframes() - 1] {
        let skinned = model.skin_frame(frame).expect("skin_frame should succeed");
        assert_eq!(skinned.len(), 364);
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;
        for v in &skinned {
            assert!(
                v.position.iter().all(|c| c.is_finite()),
                "frame {frame} non-finite pos"
            );
            assert!(
                v.normal.iter().all(|c| c.is_finite()),
                "frame {frame} non-finite normal"
            );
            min_z = min_z.min(v.position[2]);
            max_z = max_z.max(v.position[2]);
        }
        let height = max_z - min_z;
        assert!(
            (40.0..=90.0).contains(&height),
            "frame {frame} expected plausible upright character height, got {height:.2} (Z={min_z:.2}..{max_z:.2})"
        );
    }
    assert!(model.skin_frame(model.num_keyframes()).is_none());
}
