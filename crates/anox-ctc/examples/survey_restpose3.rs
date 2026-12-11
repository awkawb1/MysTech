//! TEMP follow-up: quantify f[1] (block_164 byte offset 20) vs geometric
//! parent->child bind-pose distance, split by whether the parent is a
//! simple single-child "chain" joint or a multi-child "fan-out" joint
//! (e.g. a palm bone with several finger roots), to see whether the
//! correlation found by survey_restpose/survey_restpose2 is a clean
//! "bone rest length" field that only degrades on fan-out joints.
//!
//! Usage: cargo run -p anox-ctc --example survey_restpose3 -- /path/to/MODELS.dat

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
        .expect("usage: survey_restpose3 <path-to-MODELS.dat>");
    let mut ar = AdatArchive::open(&data_dir).expect("open MODELS.dat");
    let names: Vec<String> = ar
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().contains(".ctc"))
        .map(|e| e.name.clone())
        .collect();

    let mut chain_rel_err: Vec<f64> = Vec::new();
    let mut fanout_rel_err: Vec<f64> = Vec::new();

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

        let fields1: Vec<f32> = bones
            .iter()
            .map(|b| f32::from_le_bytes([b.raw[20], b.raw[21], b.raw[22], b.raw[23]]))
            .collect();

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
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() as f64;
            let f1 = fields1[ci].abs() as f64;
            if len < 1e-4 {
                continue;
            }
            let rel = (f1 - len).abs() / len;
            if child_count_of[pi] == 1 {
                chain_rel_err.push(rel);
            } else {
                fanout_rel_err.push(rel);
            }
        }
    }

    fn report(name: &str, mut v: Vec<f64>) {
        if v.is_empty() {
            println!("{name}: no samples");
            return;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = v.len();
        let pct = |p: f64| v[((p * (n - 1) as f64).round() as usize).min(n - 1)];
        let under = |t: f64| v.iter().filter(|&&x| x < t).count();
        println!(
            "{name}: n={n} median_rel_err={:.5} p90={:.5} p99={:.5} max={:.5}; <0.1%: {}/{n} ({:.1}%); <1%: {}/{n} ({:.1}%)",
            pct(0.5),
            pct(0.9),
            pct(0.99),
            v[n - 1],
            under(0.001),
            100.0 * under(0.001) as f64 / n as f64,
            under(0.01),
            100.0 * under(0.01) as f64 / n as f64,
        );
    }

    report("chain (parent has exactly 1 child)", chain_rel_err);
    report("fan-out (parent has >1 child)", fanout_rel_err);
}
