//! Validates the SMDL (.ctc) format assumptions against every real `.ctc`
//! (and `.ctc_new`) entry in a live `MODELS.dat`.
//!
//! Usage: cargo run --release --example validate -- /path/to/MODELS.dat

use std::collections::HashMap;
use std::env;
use std::process::ExitCode;

use anox_adat::AdatArchive;
use anox_ctc::{CtcError, CtcModel};

type Mat4 = [[f32; 4]; 4];

fn to_mat(raw: &[f32; 16]) -> Mat4 {
    let mut m = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            m[r][c] = raw[r * 4 + c];
        }
    }
    m
}

#[allow(clippy::needless_range_loop)] // Gauss-Jordan over a fixed [4][8] tableau
fn mat4_inverse(m: &Mat4) -> Option<Mat4> {
    let mut a = [[0.0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = m[r][c] as f64;
        }
        a[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let mut pivot = col;
        for r in col + 1..4 {
            if a[r][col].abs() > a[pivot][col].abs() {
                pivot = r;
            }
        }
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        let pv = a[col][col];
        for c in 0..8 {
            a[col][c] /= pv;
        }
        for r in 0..4 {
            if r == col {
                continue;
            }
            let f = a[r][col];
            if f != 0.0 {
                for c in 0..8 {
                    a[r][c] -= f * a[col][c];
                }
            }
        }
    }
    let mut out = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = a[r][4 + c] as f32;
        }
    }
    Some(out)
}

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0f32; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] =
                a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + a[i][3] * b[3][j];
        }
    }
    out
}

fn xform_point(v: [f32; 3], m: &Mat4) -> [f32; 3] {
    [
        v[0] * m[0][0] + v[1] * m[1][0] + v[2] * m[2][0] + m[3][0],
        v[0] * m[0][1] + v[1] * m[1][1] + v[2] * m[2][1] + m[3][1],
        v[0] * m[0][2] + v[1] * m[1][2] + v[2] * m[2][2] + m[3][2],
    ]
}

/// HPB extraction matching the crate's row-vector
/// `R_bank * R_pitch * R_heading`: pitch = asin(-R[2][1]),
/// heading = atan2(R[2][0], R[2][2]), bank = atan2(R[0][1], R[1][1]).
fn hpb_euler(m: &Mat4) -> [f32; 3] {
    let pitch = (-m[2][1]).clamp(-1.0, 1.0).asin().to_degrees();
    let heading = m[2][0].atan2(m[2][2]).to_degrees();
    let bank = m[0][1].atan2(m[1][1]).to_degrees();
    [heading, pitch, bank]
}

fn hpb_matrix(rot_deg: [f32; 3]) -> Mat4 {
    let (sh, ch) = rot_deg[0].to_radians().sin_cos();
    let (sp, cp) = rot_deg[1].to_radians().sin_cos();
    let (sb, cb) = rot_deg[2].to_radians().sin_cos();
    let rh = [
        [ch, 0.0, -sh, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [sh, 0.0, ch, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let rp = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, cp, sp, 0.0],
        [0.0, -sp, cp, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let rb = [
        [cb, sb, 0.0, 0.0],
        [-sb, cb, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    mat_mul(&mat_mul(&rb, &rp), &rh)
}

fn rot_maxdiff(a: &Mat4, b: &Mat4) -> f32 {
    let mut d = 0.0f32;
    for i in 0..3 {
        for j in 0..3 {
            d = d.max((a[i][j] - b[i][j]).abs());
        }
    }
    d
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.01 + 0.001 * b.abs()
}

fn close3(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| close(a[k], b[k]))
}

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
    // block_164 rest-pose field checks
    let mut b164_bones = 0u64;
    let mut b164_dup_eq = 0u64;
    let mut b164_cc_mismatches: Vec<String> = Vec::new();
    let mut b164_offset_edge_ok = 0u64;
    let mut b164_offset_edge_fail = 0u64;
    let mut b164_offset_root_ok = 0u64;
    let mut b164_offset_root_fail = 0u64;
    let mut b164_bind_match = 0u64;
    let mut b164_bind_zero = 0u64;
    let mut b164_bind_other = 0u64;
    let mut b164_bind_maxdiff = 0.0f32;
    let mut b164_bind_zero_files: Vec<String> = Vec::new();
    let mut b164_bind_mixed_files: Vec<String> = Vec::new();
    let mut b164_euler_ok = 0u64;
    let mut b164_euler_fail = 0u64;
    let mut b164_euler_fail_examples: Vec<String> = Vec::new();
    let mut b164_length_firstchild_eq = 0u64;
    let mut b164_with_children = 0u64;
    // secondary `bones` record checks
    let mut bones_records_total = 0u64;
    let mut bones_uv_match = 0u64;
    let mut bones_uv_mismatch_files: Vec<String> = Vec::new();
    let mut bones_unknown_nonfinite = 0u64;

    for name in &names {
        let data = archive.extract(name).expect("extract entry");
        match CtcModel::parse(&data) {
            Ok(model) => {
                ok += 1;
                if !model.sections.stgw_chunk.is_empty()
                    && !model.sections.stgw_chunk.starts_with(b"STGW")
                {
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
                        t.vertex_indices
                            .iter()
                            .all(|&vi| (vi as usize) < verts.len())
                            && t.uvs
                                .iter()
                                .all(|uv| uv[0].is_finite() && uv[1].is_finite())
                            && t.skin_index < model.skins.len()
                    });
                if tris_valid
                    && verts
                        .iter()
                        .all(|v| v.position.iter().all(|c| c.is_finite()))
                {
                    geometry_ok += 1;
                } else {
                    println!("{name}: GEOMETRY CHECK FAILED");
                }

                // Skeleton + STGW bone_index bounds
                let skel = model.skeleton_bones();
                let parents_valid = skel.iter().all(|b| b.parent.is_none_or(|p| p < skel.len()));
                let stgw_in_skel = model.vertex_weights.as_ref().is_some_and(|ws| {
                    ws.iter()
                        .flatten()
                        .all(|bw| (bw.bone_index as usize) < skel.len())
                });
                if parents_valid && stgw_in_skel {
                    skeleton_ok += 1;
                } else {
                    println!("{name}: SKELETON CHECK FAILED (parents_valid={parents_valid} stgw_in_skel={stgw_in_skel})");
                }

                // block_164 rest-pose fields (see module docs):
                // child_count duplicate, rest_offset, bind_matrix class,
                // rest pitch/bank forward reconstruction, bone_length.
                {
                    let binds: Vec<Option<Mat4>> = skel
                        .iter()
                        .map(|b| mat4_inverse(&to_mat(&b.inv_bind_matrix)))
                        .collect();
                    let world: Vec<Option<[f32; 3]>> = binds
                        .iter()
                        .map(|b| b.map(|m| [m[3][0], m[3][1], m[3][2]]))
                        .collect();
                    let mut children: Vec<Vec<usize>> = vec![Vec::new(); skel.len()];
                    for (i, b) in skel.iter().enumerate() {
                        if let Some(p) = b.parent {
                            if p < skel.len() {
                                children[p].push(i);
                            }
                        }
                    }
                    let mut file_zero = 0u64;
                    let mut file_match = 0u64;
                    let mut file_other = 0u64;
                    for (i, b) in skel.iter().enumerate() {
                        b164_bones += 1;
                        if b.child_count == b.child_count_duplicate {
                            b164_dup_eq += 1;
                        }
                        if b.child_count != children[i].len() as u32 {
                            b164_cc_mismatches.push(format!(
                                "{name} bone{i} stored={} derived={}",
                                b.child_count,
                                children[i].len()
                            ));
                        }
                        if b.bind_matrix.iter().all(|&v| v == 0.0) {
                            b164_bind_zero += 1;
                            file_zero += 1;
                        } else if let Some(bind) = binds[i] {
                            let flat: Vec<f32> =
                                (0..4).flat_map(|r| bind[r].iter().copied()).collect();
                            let d = b
                                .bind_matrix
                                .iter()
                                .zip(&flat)
                                .map(|(x, y)| (x - y).abs())
                                .fold(0.0f32, f32::max);
                            if d < 1e-3 {
                                b164_bind_match += 1;
                                file_match += 1;
                                b164_bind_maxdiff = b164_bind_maxdiff.max(d);
                            } else {
                                b164_bind_other += 1;
                                file_other += 1;
                            }
                        } else {
                            b164_bind_other += 1;
                            file_other += 1;
                        }

                        match b.parent.filter(|&p| p < skel.len()) {
                            Some(p) if binds[i].is_some() && binds[p].is_some() => {
                                let inv_p = to_mat(&skel[p].inv_bind_matrix);
                                let pl = xform_point(world[i].unwrap(), &inv_p);
                                if close3(b.rest_offset, pl) {
                                    b164_offset_edge_ok += 1;
                                } else {
                                    b164_offset_edge_fail += 1;
                                }
                                let l = mat_mul(&binds[i].unwrap(), &inv_p);
                                let e = hpb_euler(&l);
                                let d = rot_maxdiff(
                                    &hpb_matrix([e[0], b.rest_pitch_deg, b.rest_bank_deg]),
                                    &l,
                                )
                                .min(rot_maxdiff(
                                    &hpb_matrix([e[0] + 180.0, b.rest_pitch_deg, b.rest_bank_deg]),
                                    &l,
                                ));
                                if d < 6e-3 {
                                    b164_euler_ok += 1;
                                } else {
                                    b164_euler_fail += 1;
                                    if b164_euler_fail_examples.len() < 10 {
                                        b164_euler_fail_examples
                                            .push(format!("{name} bone{i} d={d:.4}"));
                                    }
                                }
                            }
                            _ => {
                                if let Some(w) = world[i] {
                                    if close3(b.rest_offset, [-w[0], w[1], -w[2]]) {
                                        b164_offset_root_ok += 1;
                                    } else {
                                        b164_offset_root_fail += 1;
                                    }
                                }
                            }
                        }

                        if !children[i].is_empty() && binds[i].is_some() {
                            b164_with_children += 1;
                            let fc = children[i][0];
                            if binds[fc].is_some() {
                                let inv_i = to_mat(&b.inv_bind_matrix);
                                let pl = xform_point(world[fc].unwrap(), &inv_i);
                                if close(b.bone_length, pl[2]) {
                                    b164_length_firstchild_eq += 1;
                                }
                            }
                        }
                    }
                    if !skel.is_empty() && file_zero == skel.len() as u64 {
                        b164_bind_zero_files.push(name.clone());
                    } else if file_other > 0 || (file_zero > 0 && file_match > 0) {
                        b164_bind_mixed_files.push(name.clone());
                    }
                }

                // Secondary `bones` records: uv_b must equal some
                // tri_block corner UV of vertex_b (expected exceptions:
                // fatima_holo 302/305, six grumpos variants 13 each);
                // the byte-16 `unknown` float must always be finite.
                if !model.sections.bones.is_empty() {
                    let mut uv_all: HashMap<u32, Vec<[f32; 2]>> = HashMap::new();
                    for t in model.triangles() {
                        for c in 0..3 {
                            uv_all
                                .entry(t.vertex_indices[c] as u32)
                                .or_default()
                                .push(t.uvs[c]);
                        }
                    }
                    let mut file_nonmatch = 0u64;
                    for rec in &model.sections.bones {
                        bones_records_total += 1;
                        if !rec.unknown.is_finite() {
                            bones_unknown_nonfinite += 1;
                        }
                        let matched = uv_all.get(&rec.vertex_b).is_some_and(|uvs| {
                            uvs.iter()
                                .any(|uv| close(rec.uv_b[0], uv[0]) && close(rec.uv_b[1], uv[1]))
                        });
                        if matched {
                            bones_uv_match += 1;
                        } else {
                            file_nonmatch += 1;
                        }
                    }
                    let expected = match name.as_str() {
                        "fatima\\fatima_holo.ctc" => 302,
                        "grumpos\\grumpos.ctc"
                        | "grumpos\\grumpos_com.ctc"
                        | "grumpos\\grumposcs_2.ctc"
                        | "grumpos\\grumpos_jeff.ctc"
                        | "grumpos\\grumpos_lab.ctc"
                        | "grumpos\\grumpos_oldbutgood.ctc" => 13,
                        _ => 0,
                    };
                    if file_nonmatch != expected {
                        bones_uv_mismatch_files.push(format!(
                            "{name} uv_b nonmatches={file_nonmatch} expected={expected}"
                        ));
                    }
                }

                // Keyframe track stride
                let tracks = model.keyframe_tracks_per_frame();
                let kf = model.num_keyframes();
                let kf_ok = (tracks == skel.len() || tracks == skel.len() + 1)
                    && model.sections.section_h_i.len() == kf * tracks * 24;
                if kf_ok {
                    keyframes_ok += 1;
                } else {
                    println!(
                        "{name}: KEYFRAME CHECK FAILED (tracks={tracks} bones={} kf={kf})",
                        skel.len()
                    );
                }

                // Facial/lip-sync morphs
                let morphs = model.morph_targets();
                let morph_expected = model.header.raw[12] as usize;
                let morph_indices_ok = morphs.iter().all(|mt| {
                    mt.vertex_indices.len() == mt.positions.len()
                        && mt
                            .vertex_indices
                            .iter()
                            .all(|&vi| (vi as usize) < verts.len())
                });
                if morphs.len() == morph_expected && morph_indices_ok {
                    morphs_ok += 1;
                } else {
                    println!(
                        "{name}: MORPH CHECK FAILED (got={} expected={morph_expected})",
                        morphs.len()
                    );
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
                            if skinned.len() == verts.len()
                                && skinned
                                    .iter()
                                    .all(|v| v.position.iter().all(|c| c.is_finite()))
                            {
                                anim_interp_ok += 1;
                            } else {
                                println!(
                                    "{name}: seq {:?} interpolated skin non-finite/length mismatch",
                                    seq.name
                                );
                            }
                        } else {
                            println!(
                                "{name}: seq {:?} skin_at_sequence_time(0.5) returned None",
                                seq.name
                            );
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
                    let finite = blended
                        .iter()
                        .all(|v| v.position.iter().all(|c| c.is_finite()));
                    let changed = morph.vertex_indices.iter().enumerate().all(|(k, &vi)| {
                        let Some(bv) = verts.get(vi as usize) else {
                            return false;
                        };
                        let Some(mv) = blended.get(vi as usize) else {
                            return false;
                        };
                        let base = bv.position;
                        let target = morph.positions[k];
                        let expected: [f32; 3] =
                            std::array::from_fn(|c| base[c] + (target[c] - base[c]) * 0.5);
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
                    if skinned.len() == verts.len()
                        && skinned
                            .iter()
                            .all(|v| v.position.iter().all(|c| c.is_finite()))
                    {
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
        "block_164 child_count duplicate equal: {b164_dup_eq}/{b164_bones}; stored-vs-derived mismatches ({}): {:?}",
        b164_cc_mismatches.len(),
        b164_cc_mismatches
    );
    println!(
        "block_164 rest_offset: edges {b164_offset_edge_ok} ok / {b164_offset_edge_fail} fail; roots {b164_offset_root_ok} ok / {b164_offset_root_fail} fail"
    );
    println!(
        "block_164 bind_matrix: match_inverse={b164_bind_match} (maxdiff {b164_bind_maxdiff:e}) zero={b164_bind_zero} other={b164_bind_other}; zero-files ({}): {:?}; mixed/other files: {:?}",
        b164_bind_zero_files.len(),
        b164_bind_zero_files,
        b164_bind_mixed_files
    );
    println!(
        "block_164 rest pitch/bank forward reconstruction: {b164_euler_ok} ok / {b164_euler_fail} fail (examples: {:?})",
        b164_euler_fail_examples
    );
    println!(
        "block_164 bone_length == first-child rest_offset.z: {b164_length_firstchild_eq}/{b164_with_children} bones with children (authored property, informational)"
    );
    println!(
        "secondary bones records: {bones_records_total} total, uv_b matches some vertex_b corner UV for {bones_uv_match}; nonfinite unknown={bones_unknown_nonfinite}; unexpected-nonmatch files: {:?}",
        bones_uv_mismatch_files
    );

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
        && b164_dup_eq == b164_bones
        && b164_cc_mismatches.len() <= 2
        && b164_offset_edge_fail == 0
        && b164_offset_root_fail == 0
        && b164_bind_other == 0
        && b164_bind_mixed_files.is_empty()
        && b164_euler_fail <= 2
        && bones_uv_mismatch_files.is_empty()
        && bones_unknown_nonfinite == 0
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
