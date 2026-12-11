//! TEMP follow-up to survey_restpose: f[1] (block_164 byte offset 20) showed
//! an 79.6% exact-ish match against geometric parent->child bind-pose
//! distance. Dig into the residual 20.4% and print raw values for manual
//! inspection, plus check f[0]/f[2]/f[3] (neighbours) and the f[8]/f[12]/
//! f[16]/f[20] "100% match" cluster to see if those are just constant
//! sentinels (e.g. always 0.0) rather than real copies.
//!
//! Usage: cargo run -p anox-ctc --example survey_restpose2 -- /path/to/MODELS.dat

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
        .expect("usage: survey_restpose2 <path-to-MODELS.dat>");
    let mut ar = AdatArchive::open(&data_dir).expect("open MODELS.dat");
    let names: Vec<String> = ar
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().contains(".ctc"))
        .map(|e| e.name.clone())
        .collect();

    let mut const_zero = [0u32; 21];
    let mut const_total = [0u32; 21];
    let mut mismatches: Vec<(String, usize, usize, f32, f32, u32, [f32; 21])> = Vec::new();
    let mut match_count = 0u32;
    let mut total = 0u32;

    for name in &names {
        let Ok(data) = ar.extract(name) else { continue };
        let Ok(model) = CtcModel::parse(&data) else {
            continue;
        };
        let bones = model.skeleton_bones();
        if bones.is_empty() {
            continue;
        }

        let world_pos: Vec<Option<[f32; 3]>> = bones
            .iter()
            .map(|b| mat4_inverse(&to_mat(&b.inv_bind_matrix)).map(|w| translation_of(&w)))
            .collect();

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

        for i in 0..21 {
            for (ci, _) in bones.iter().enumerate() {
                const_total[i] += 1;
                if fields[ci][i] == 0.0 {
                    const_zero[i] += 1;
                }
            }
        }

        // children-per-parent count, to test if mismatches correlate with
        // a parent having >1 child (ambiguous "the" child length).
        let mut child_count_of = vec![0u32; bones.len()];
        for b in &bones {
            if let Some(p) = b.parent {
                if p < bones.len() {
                    child_count_of[p] += 1;
                }
            }
        }

        for (ci, b) in bones.iter().enumerate() {
            let Some(pi) = b.parent else { continue };
            if pi >= bones.len() {
                continue;
            }
            let (Some(pp), Some(cp)) = (world_pos[pi], world_pos[ci]) else {
                continue;
            };
            let d = [cp[0] - pp[0], cp[1] - pp[1], cp[2] - pp[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let f1 = fields[ci][1];
            total += 1;
            let close = (f1.abs() - len).abs() <= (len.max(f1.abs()) * 1e-3 + 1e-5);
            if close {
                match_count += 1;
            } else if mismatches.len() < 25 {
                mismatches.push((
                    name.clone(),
                    pi,
                    ci,
                    f1,
                    len,
                    child_count_of[pi],
                    fields[ci],
                ));
            }
        }
    }

    println!(
        "f[1] vs length: {match_count}/{total} ({:.1}%)",
        100.0 * match_count as f64 / total as f64
    );
    println!();
    println!("--- fraction of records where f[i] == 0.0 exactly ---");
    for i in 0..21 {
        println!(
            "  f[{i}]: {}/{} ({:.1}%)",
            const_zero[i],
            const_total[i],
            100.0 * const_zero[i] as f64 / const_total[i] as f64
        );
    }

    println!();
    println!("--- sample mismatches (file, parent_idx, child_idx, f[1], geom_len, parent_child_count) ---");
    for (name, pi, ci, f1, len, pcc, fields) in &mismatches {
        println!("  {name} p{pi}->c{ci}: f1={f1:.4} len={len:.4} parent_children={pcc}");
        println!("    fields={:?}", &fields[0..6]);
    }
}
