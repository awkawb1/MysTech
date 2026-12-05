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

    println!(
        "checked {} entries: ok={ok} unsupported_version={unsupported_version} other_failures={other_failures}",
        names.len()
    );

    if other_failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
