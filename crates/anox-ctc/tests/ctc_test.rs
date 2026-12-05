use anox_ctc::{CtcError, CtcModel};
use std::fs;

fn fixture(name: &str) -> Vec<u8> {
    fs::read(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn backdrop_a_three_skins() {
    let data = fixture("backdrop_a.ctc");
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
    let data = fixture("spiece3.ctc");
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.header.num_skins, 2);
    assert_eq!(model.skins.len(), 2);
    assert_eq!(model.section_table[0], 144 + 64 * 2);
}

#[test]
fn newsring_three_skins_with_blank_first_slot() {
    let data = fixture("newsring.ctc");
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.header.num_skins, 3);
    assert_eq!(model.skins.len(), 3);
    // The first skin slot is empty for this particular model (observed by
    // hand) - confirms empty slots are valid, not a parse error.
    assert_eq!(model.skins[0], "");
    assert_eq!(model.section_table[0], 144 + 64 * 3);
}

#[test]
fn rowdy_ctc_new_unsupported_version() {
    let data = fixture("rowdy.ctc_new");
    let err = CtcModel::parse(&data).unwrap_err();
    assert!(matches!(err, CtcError::UnsupportedVersion(8)));
}

#[test]
fn every_fixture_payload_reaches_eof() {
    for name in ["backdrop_a.ctc", "spiece3.ctc", "newsring.ctc", "sparks.ctc"] {
        let data = fixture(name);
        let model = CtcModel::parse(&data).unwrap();
        let skins_end = 144 + 64 * model.header.num_skins as usize;
        assert_eq!(skins_end + model.payload.len(), data.len(), "{name}");
    }
}

#[test]
fn sparks_has_bones_and_frames_and_stgw_magic() {
    let data = fixture("sparks.ctc");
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
    let data = fixture("backdrop_a.ctc");
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), 0);
    assert!(model.sections.stgw_chunk.starts_with(b"STGW"));
}

#[test]
fn newsring_bone_count_matches_header() {
    let data = fixture("newsring.ctc");
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), model.header.raw[15] as usize);
    assert_eq!(model.sections.bones.len(), 84);
}

#[test]
fn sparks_bone_vertex_indices_are_in_bounds() {
    // bones.vertex_a/vertex_b are indices into vertex_block_a - confirmed
    // across 139/140 real character files (see module docs).
    let data = fixture("sparks.ctc");
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), 26);
    let va_len = model.sections.vertex_block_a.len() as u32;
    for bone in &model.sections.bones {
        assert!(bone.vertex_a < va_len, "vertex_a {} >= {va_len}", bone.vertex_a);
        assert!(bone.vertex_b < va_len, "vertex_b {} >= {va_len}", bone.vertex_b);
    }
}

#[test]
fn stiletto_vertex_weights_sum_to_one() {
    let data = fixture("stiletto.ctc");
    let model = CtcModel::parse(&data).unwrap();
    let weights = model.vertex_weights.expect("stiletto.ctc's stgw_chunk should parse");
    assert_eq!(weights.len(), model.sections.vertex_block_a.len());
    assert_eq!(weights.len(), 364);
    for (i, w) in weights.iter().enumerate() {
        // Within f32 rounding error of 1.0, not exactly 1.0 - see module
        // docs (the real data's deviation is consistently ~1 f32 ULP).
        let sum: f64 = w.iter().map(|bw| bw.weight as f64).sum();
        assert!((sum - 1.0).abs() < 1e-5, "vertex {i} weight sum = {sum}, expected ~1.0");
        for bw in w {
            assert!((bw.bone_index as usize) < model.sections.vertex_block_a.len());
        }
    }
}

#[test]
fn stiletto_bone_vertex_indices_are_in_bounds() {
    let data = fixture("stiletto.ctc");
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
    let data = fixture("backdrop_a.ctc");
    let model = CtcModel::parse(&data).unwrap();
    assert_eq!(model.sections.bones.len(), 0);
    let weights = model.vertex_weights.expect("backdrop_a.ctc's stgw_chunk should parse");
    assert_eq!(weights.len(), model.sections.vertex_block_a.len());
}

#[test]
fn all_section_arrays_agree_with_their_header_counts() {
    for name in ["backdrop_a.ctc", "spiece3.ctc", "newsring.ctc", "sparks.ctc"] {
        let data = fixture(name);
        let model = CtcModel::parse(&data).unwrap();
        let raw = &model.header.raw;
        assert_eq!(model.sections.vertex_block_a.len(), raw[5] as usize, "{name}");
        assert_eq!(model.sections.vertex_block_b.len(), raw[5] as usize, "{name}");
        assert_eq!(model.sections.tri_block.len(), raw[6] as usize, "{name}");
        assert_eq!(model.sections.block_164.len(), raw[11] as usize, "{name}");
        assert_eq!(model.sections.block_g.len(), raw[10] as usize, "{name}");
        assert_eq!(model.sections.per_skin_extra.len(), raw[4] as usize, "{name}");
        assert_eq!(model.sections.bones.len(), raw[15] as usize, "{name}");
        assert_eq!(model.sections.frames.len(), raw[7] as usize, "{name}");
        assert_eq!(model.sections.frame_tail.len(), raw[17] as usize, "{name}");
    }
}
