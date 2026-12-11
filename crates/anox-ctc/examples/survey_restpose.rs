//! TEMP survey: probe block_164[16..100] (21 unconfirmed f32 "rest-pose"
//! fields per skeleton bone) for correlations with (a) each other across
//! parent/child pairs, and (b) the geometric parent->child offset implied by
//! the already-confirmed inv_bind_matrix at bytes [100..164).
//!
//! Usage: cargo run -p anox-ctc --example survey_restpose -- /path/to/MODELS.dat

use std::env;

use anox_adat::AdatArchive;
use anox_ctc::CtcModel;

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

// General 4x4 inverse via cofactor expansion (row-vector convention used
// throughout this crate: v' = v * M).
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

fn translation_of(m: &Mat4) -> [f32; 3] {
    [m[3][0], m[3][1], m[3][2]]
}

fn main() {
    let data_dir = env::args()
        .nth(1)
        .expect("usage: survey_restpose <path-to-MODELS.dat>");
    let mut ar = AdatArchive::open(&data_dir).expect("open MODELS.dat");
    let names: Vec<String> = ar
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().contains(".ctc"))
        .map(|e| e.name.clone())
        .collect();

    // index-pair match counts across parent->child edges: count[(i,j)] = how
    // often parent.f[i] == child.f[j] within epsilon.
    let mut pair_match = std::collections::HashMap::<(usize, usize), (u32, u32)>::new(); // (matches, total)
                                                                                         // correlation of each f[i] against the geometric bone length (euclidean
                                                                                         // distance between parent/child bind-pose world positions).
    let mut len_match = std::collections::HashMap::<usize, (u32, u32)>::new();
    let mut total_files = 0u32;
    let mut total_edges = 0u32;

    for name in &names {
        let Ok(data) = ar.extract(name) else { continue };
        let Ok(model) = CtcModel::parse(&data) else {
            continue;
        };
        let bones = model.skeleton_bones();
        if bones.is_empty() {
            continue;
        }
        total_files += 1;

        // world bind-pose position per bone = translation of inverse(inv_bind_matrix)
        let world_pos: Vec<Option<[f32; 3]>> = bones
            .iter()
            .map(|b| mat4_inverse(&to_mat(&b.inv_bind_matrix)).map(|w| translation_of(&w)))
            .collect();

        // extract the 21 f32 "unconfirmed" fields per bone, bytes [16..100)
        let fields: Vec<[f32; 21]> = bones
            .iter()
            .map(|b| {
                let mut f = [0.0f32; 21];
                for (i, slot) in f.iter_mut().enumerate() {
                    let off = 16 + i * 4;
                    *slot = f32::from_le_bytes([
                        b.raw[off],
                        b.raw[off + 1],
                        b.raw[off + 2],
                        b.raw[off + 3],
                    ]);
                }
                f
            })
            .collect();

        for (ci, b) in bones.iter().enumerate() {
            let Some(pi) = b.parent else { continue };
            if pi >= bones.len() {
                continue;
            }
            total_edges += 1;

            for i in 0..21 {
                for j in 0..21 {
                    let pf = fields[pi][i];
                    let cf = fields[ci][j];
                    let entry = pair_match.entry((i, j)).or_insert((0, 0));
                    entry.1 += 1;
                    let close = (pf - cf).abs() <= (pf.abs().max(cf.abs()) * 1e-4 + 1e-6);
                    if close {
                        entry.0 += 1;
                    }
                }
            }

            if let (Some(pp), Some(cp)) = (world_pos[pi], world_pos[ci]) {
                let d = [cp[0] - pp[0], cp[1] - pp[1], cp[2] - pp[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                for i in 0..21 {
                    let fv = fields[ci][i];
                    let entry = len_match.entry(i).or_insert((0, 0));
                    entry.1 += 1;
                    if (fv.abs() - len).abs() <= (len.max(fv.abs()) * 1e-3 + 1e-5) {
                        entry.0 += 1;
                    }
                }
            }
        }
    }

    println!("files with bones: {total_files}, parent->child edges: {total_edges}");
    println!("--- top (parent.f[i] == child.f[j]) pairs ---");
    let mut pairs: Vec<_> = pair_match
        .into_iter()
        .filter(|(_, (m, t))| *t > 0 && (*m as f64 / *t as f64) > 0.5)
        .collect();
    pairs.sort_by(|a, b| {
        (b.1 .0 as f64 / b.1 .1 as f64)
            .partial_cmp(&(a.1 .0 as f64 / a.1 .1 as f64))
            .unwrap()
    });
    for ((i, j), (m, t)) in pairs.iter().take(30) {
        println!(
            "  parent.f[{i}] == child.f[{j}]: {m}/{t} ({:.1}%)",
            100.0 * *m as f64 / *t as f64
        );
    }

    println!(
        "--- f[i] vs geometric bone length (|child_pos - parent_pos| from inv_bind_matrix) ---"
    );
    let mut lens: Vec<_> = len_match.into_iter().collect();
    lens.sort_by_key(|(i, _)| *i);
    for (i, (m, t)) in lens {
        if t > 0 {
            println!(
                "  f[{i}] == length: {m}/{t} ({:.1}%)",
                100.0 * m as f64 / t as f64
            );
        }
    }
}
