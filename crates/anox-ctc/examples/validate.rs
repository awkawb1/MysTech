//! Validates the SMDL (.ctc) format assumptions against every real `.ctc`
//! (and `.ctc_new`) entry in a live `MODELS.dat`.
//!
//! Usage: cargo run --release --example validate -- /path/to/MODELS.dat

use std::env;
use std::process::ExitCode;

use anox_adat::AdatArchive;
use anox_ctc::{CtcError, CtcModel};

fn main() -> ExitCode {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-MODELS.dat>");
        return ExitCode::FAILURE;
    };

    let mut archive = AdatArchive::open(&path).expect("open MODELS.dat");
    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_lowercase().contains(".ctc"))
        .map(|e| e.name.clone())
        .collect();

    let mut ok = 0u64;
    let mut unsupported_version = 0u64;
    let mut other_failures = 0u64;

    let mut stgw_missing = 0u64;
    let mut files_with_bones = 0u64;
    let mut bone_index_in_bounds_files = 0u64;
    let mut bone_index_out_of_bounds_files = Vec::new();
    let mut vertex_weights_ok_files = 0u64;
    let mut vertex_weights_none_files = Vec::new();
    let mut section_c_exact_match = 0u64;
    let mut section_c_off_by_2 = 0u64;
    let mut section_c_other_mismatch = 0u64;
    let mut geometry_ok = 0u64;
    let mut skeleton_ok = 0u64;
    let mut keyframes_ok = 0u64;
    let mut morphs_ok = 0u64;
    let mut skinning_ok = 0u64;
    let mut anim_seqs_total = 0u64;
    let mut anim_seqs_in_bounds = 0u64;
    let mut anim_interp_ok = 0u64;
    let mut anim_interp_checked = 0u64;
    let mut morph_blend_ok = 0u64;
    let mut morph_blend_checked = 0u64;

    for name in &names {
        let data = archive.extract(name).expect("extract entry");
        match CtcModel::parse(&data) {
            Ok(model) => {
                ok += 1;
                if !model.sections.stgw_chunk.is_empty() && !model.sections.stgw_chunk.starts_with(b"STGW") {
                    stgw_missing += 1;
                    println!("{name}: stgw_chunk is nonempty but doesn't start with b\"STGW\"");
                }

                if !model.sections.bones.is_empty() {
                    files_with_bones += 1;
                    let va_len = model.sections.vertex_block_a.len() as u32;
                    let in_bounds = model
                        .sections
                        .bones
                        .iter()
                        .all(|b| b.vertex_a < va_len && b.vertex_b < va_len);
                    if in_bounds {
                        bone_index_in_bounds_files += 1;
                    } else {
                        bone_index_out_of_bounds_files.push(name.clone());
                    }
                }

                match &model.vertex_weights {
                    Some(weights) => {
                        vertex_weights_ok_files += 1;
                        let mut zero_count = 0u64;
                        let mut bad_nonzero = 0u64;
                        for w in weights {
                            if w.is_empty() {
                                zero_count += 1;
                                continue;
                            }
                            let sum: f64 = w.iter().map(|bw| bw.weight as f64).sum();
                            if (sum - 1.0).abs() >= 1e-5 {
                                bad_nonzero += 1;
                                println!("{name}: vertex weight sum {sum} != 1.0 (unexpected)");
                            }
                        }
                        if zero_count > 0 || bad_nonzero > 0 {
                            println!(
                                "{name}: {zero_count} vertices with zero weight entries, {bad_nonzero} with bad nonzero sums, out of {}",
                                weights.len()
                            );
                        }
                    }
                    None if !model.sections.stgw_chunk.is_empty() => {
                        vertex_weights_none_files.push(name.clone());
                    }
                    None => {}
                }

                let expected_section_c = model.sections.tri_block.len() * 2;
                match model.sections.section_c.len() {
                    n if n == expected_section_c => section_c_exact_match += 1,
                    n if n == expected_section_c + 2 => section_c_off_by_2 += 1,
                    _ => section_c_other_mismatch += 1,
                }

                // Geometry: vertices, triangles, UVs, skin groups
                let verts = model.vertices();
                let tris = model.triangles();
                let groups = model.skin_groups();
                let skin_sum: usize = groups.iter().map(|g| g.triangle_count).sum();
                let tris_valid = tris.len() == model.num_triangles()
                    && skin_sum == tris.len()
                    && tris.iter().all(|t| {
                        t.vertex_indices.iter().all(|&vi| (vi as usize) < verts.len())
                            && t.uvs.iter().all(|uv| uv[0].is_finite() && uv[1].is_finite())
                            && t.skin_index < model.skins.len()
                    });
                if tris_valid && verts.iter().all(|v| v.position.iter().all(|c| c.is_finite())) {
                    geometry_ok += 1;
                } else {
                    println!("{name}: GEOMETRY CHECK FAILED");
                }

                // Skeleton + STGW bone_index bounds
                let skel = model.skeleton_bones();
                let parents_valid = skel.iter().all(|b| b.parent.is_none_or(|p| p < skel.len()));
                let stgw_in_skel = model
                    .vertex_weights
                    .as_ref()
                    .is_some_and(|ws| ws.iter().flatten().all(|bw| (bw.bone_index as usize) < skel.len()));
                if parents_valid && stgw_in_skel {
                    skeleton_ok += 1;
                } else {
                    println!("{name}: SKELETON CHECK FAILED (parents_valid={parents_valid} stgw_in_skel={stgw_in_skel})");
                }

                // Keyframe track stride
                let tracks = model.keyframe_tracks_per_frame();
                let kf = model.num_keyframes();
                let kf_ok = (tracks == skel.len() || tracks == skel.len() + 1)
                    && model.sections.section_h_i.len() == kf * tracks * 24;
                if kf_ok {
                    keyframes_ok += 1;
                } else {
                    println!("{name}: KEYFRAME CHECK FAILED (tracks={tracks} bones={} kf={kf})", skel.len());
                }

                // Facial/lip-sync morphs
                let morphs = model.morph_targets();
                let morph_expected = model.header.raw[12] as usize;
                let morph_indices_ok = morphs.iter().all(|mt| {
                    mt.vertex_indices.len() == mt.positions.len()
                        && mt.vertex_indices.iter().all(|&vi| (vi as usize) < verts.len())
                });
                if morphs.len() == morph_expected && morph_indices_ok {
                    morphs_ok += 1;
                } else {
                    println!("{name}: MORPH CHECK FAILED (got={} expected={morph_expected})", morphs.len());
                }

                // Animation sequence keyframe-range bounds (flags = 1-based start index)
                let anims = model.animations();
                let kf_count = model.num_keyframes();
                for seq in &anims {
                    anim_seqs_total += 1;
                    let range = seq.keyframe_range();
                    if range.end <= kf_count && !range.is_empty() {
                        anim_seqs_in_bounds += 1;

                        // Mid-sequence interpolation produces finite positions
                        anim_interp_checked += 1;
                        if let Some(skinned) = model.skin_at_sequence_time(seq, 0.5) {
                            if skinned.len() == verts.len() && skinned.iter().all(|v| v.position.iter().all(|c| c.is_finite())) {
                                anim_interp_ok += 1;
                            } else {
                                println!("{name}: seq {:?} interpolated skin non-finite/length mismatch", seq.name);
                            }
                        } else {
                            println!("{name}: seq {:?} skin_at_sequence_time(0.5) returned None", seq.name);
                        }
                    } else {
                        println!(
                            "{name}: seq {:?} keyframe_range {:?} out of bounds (num_keyframes={kf_count})",
                            seq.name, range
                        );
                    }
                }

                // Morph blending at weight 0.5 stays finite and actually moves vertices
                for morph in &morphs {
                    morph_blend_checked += 1;
                    let mut blended = verts.clone();
                    CtcModel::apply_morph(&mut blended, morph, 0.5);
                    let finite = blended.iter().all(|v| v.position.iter().all(|c| c.is_finite()));
                    let changed = morph.vertex_indices.iter().enumerate().all(|(k, &vi)| {
                        let Some(bv) = verts.get(vi as usize) else { return false };
                        let Some(mv) = blended.get(vi as usize) else { return false };
                        let base = bv.position;
                        let target = morph.positions[k];
                        let expected: [f32; 3] = std::array::from_fn(|c| base[c] + (target[c] - base[c]) * 0.5);
                        (0..3).all(|c| (mv.position[c] - expected[c]).abs() < 1e-3)
                    });
                    if finite && changed {
                        morph_blend_ok += 1;
                    } else {
                        println!("{name}: morph {:?} blend check failed (finite={finite} changed={changed})", morph.name);
                    }
                }

                // Frame-0 skeletal skinning produces finite positions for every vertex
                if let Some(skinned) = model.skin_frame(0) {
                    if skinned.len() == verts.len() && skinned.iter().all(|v| v.position.iter().all(|c| c.is_finite())) {
                        skinning_ok += 1;
                    } else {
                        println!("{name}: SKINNING CHECK FAILED (non-finite or length mismatch)");
                    }
                } else {
                    println!("{name}: SKINNING CHECK FAILED (returned None)");
                }
            }
            Err(CtcError::UnsupportedVersion(v)) => {
                unsupported_version += 1;
                println!("{name}: unsupported version {v} (expected)");
            }
            Err(e) => {
                other_failures += 1;
                println!("{name}: UNEXPECTED FAILURE: {e}");
            }
        }
    }
    println!("stgw_chunk magic mismatches: {stgw_missing}");
    println!(
        "bones vertex-index bounds: {bone_index_in_bounds_files}/{files_with_bones} files fully in-bounds; out-of-bounds: {bone_index_out_of_bounds_files:?}"
    );
    println!(
        "vertex_weights parsed: {vertex_weights_ok_files}; failed-to-parse (nonempty stgw_chunk): {vertex_weights_none_files:?}"
    );
    println!(
        "section_c vs 2*tri_block.len(): exact={section_c_exact_match} off_by_2={section_c_off_by_2} other_mismatch={section_c_other_mismatch}"
    );
    println!("geometry valid: {geometry_ok}/{ok}");
    println!("skeleton + STGW bone_index valid: {skeleton_ok}/{ok}");
    println!("keyframe tracks valid: {keyframes_ok}/{ok}");
    println!("morph targets valid: {morphs_ok}/{ok}");
    println!("frame-0 skeletal skinning valid: {skinning_ok}/{ok}");
    println!("animation seq keyframe_range in-bounds: {anim_seqs_in_bounds}/{anim_seqs_total}");
    println!("animation mid-sequence interpolation valid: {anim_interp_ok}/{anim_interp_checked}");
    println!("morph blend-at-0.5 valid: {morph_blend_ok}/{morph_blend_checked}");

    println!(
        "checked {} entries: ok={ok} unsupported_version={unsupported_version} other_failures={other_failures}",
        names.len()
    );

    if other_failures == 0
        && geometry_ok == ok
        && skeleton_ok == ok
        && keyframes_ok == ok
        && morphs_ok == ok
        && skinning_ok == ok
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
