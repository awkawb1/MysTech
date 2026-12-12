//! Validates `anox-script` against EVERY `.s` file in a retail `SCRIPTS.dat`
//! archive (all 1,617 files in retail Anachronox).
//!
//! Usage:
//!   cargo run --release --example validate -p anox-script -- /path/to/anoxdata/SCRIPTS.dat

use std::collections::BTreeMap;
use std::env;
use std::process;

use anox_adat::AdatArchive;
use anox_script::{NodeData, PathKind, ScriptFile, PATH_FLAG_ACTIVE, PATH_FLAG_GLOBAL};

fn main() {
    let path = env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: validate <path-to-SCRIPTS.dat>");
        process::exit(2);
    });

    let mut archive = AdatArchive::open(&path).unwrap_or_else(|e| {
        eprintln!("failed to open {path}: {e}");
        process::exit(1);
    });

    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().ends_with(".s"))
        .map(|e| e.name.clone())
        .collect();

    let mut cine_files = 0usize;
    let mut cmd_list_files = 0usize;
    let mut failures = 0usize;
    let mut total_blocks = 0usize;
    let mut total_paths = 0usize;
    let mut total_nodes = 0usize;
    let mut count_mismatches = 0usize;
    let mut interrupt_count = 0usize;
    let mut cineid_count = 0usize;
    let mut versions: BTreeMap<u32, usize> = BTreeMap::new();
    let mut node_kinds: BTreeMap<u32, usize> = BTreeMap::new();
    // Flag-field checks (see anox-script module docs)
    let mut flag_block_nonzero = 0usize;
    let mut flag_node_nonzero = 0usize;
    let mut flag_bit2_violations = 0usize;
    let mut flag_param_violations = 0usize;
    let mut flag_bit6_empty = 0usize;

    for name in &names {
        let bytes = archive.extract(name).unwrap_or_else(|e| {
            eprintln!("extract failed for {name}: {e}");
            process::exit(1);
        });
        match ScriptFile::parse(&bytes) {
            Ok(ScriptFile::Cinemachronox(script)) => {
                cine_files += 1;
                *versions.entry(script.version).or_default() += 1;
                if script.interrupt {
                    interrupt_count += 1;
                }
                if script.cineid.is_some() {
                    cineid_count += 1;
                }
                assert_eq!(
                    script.blocks.len(),
                    script.declared_blocks,
                    "{name}: declared {} blocks, parsed {}",
                    script.declared_blocks,
                    script.blocks.len()
                );
                for block in &script.blocks {
                    total_blocks += 1;
                    if block.flags != 0 {
                        flag_block_nonzero += 1;
                    }
                    // Verify trailing 3 global tracks match expected kinds.
                    assert_eq!(
                        block.global_cmd().map(|p| p.kind),
                        Some(PathKind::Command),
                        "{name}: expected Global Cmd (type 4)"
                    );
                    assert_eq!(
                        block.fov().map(|p| p.kind),
                        Some(PathKind::Fov),
                        "{name}: expected FOV (type 7)"
                    );
                    assert_eq!(
                        block.director().map(|p| p.kind),
                        Some(PathKind::Focus),
                        "{name}: expected Director (type 6)"
                    );

                    for (pi, p) in block.paths.iter().enumerate() {
                        total_paths += 1;
                        if p.declared_count != p.nodes.len() {
                            count_mismatches += 1;
                        }
                        // PATH_FLAG_GLOBAL (bit 2) must be set exactly on
                        // the block's three trailing global paths.
                        let is_global = block.paths.len() - pi <= 3;
                        if (p.flags & PATH_FLAG_GLOBAL != 0) != is_global {
                            flag_bit2_violations += 1;
                        }
                        if p.flags & PATH_FLAG_ACTIVE != 0 && p.nodes.is_empty() {
                            flag_bit6_empty += 1;
                        }
                        for n in &p.nodes {
                            total_nodes += 1;
                            *node_kinds.entry(n.data.kind().as_u32()).or_default() += 1;
                            if n.flags != 0 {
                                flag_node_nonzero += 1;
                            }
                            match &n.data {
                                NodeData::Cubic3D { param, .. } => {
                                    if param.fract() != 0.0 || !(0.0..=7.0).contains(param) {
                                        flag_param_violations += 1;
                                    }
                                }
                                NodeData::Scale3D { param, .. } if *param != 0.0 => {
                                    flag_param_violations += 1;
                                }
                                _ => {}
                            }
                        }
                        // Exercise spline/focus sampling on every non-empty track.
                        if !p.nodes.is_empty() {
                            let mid = p.time_offset + p.duration() * 0.5;
                            match p.kind {
                                PathKind::Cubic3D | PathKind::Scale3D => {
                                    let v = p.sample_vec3(mid).expect("vec3 sample");
                                    assert!(
                                        v.iter().all(|c| c.is_finite()),
                                        "{name}: non-finite vec3 sample"
                                    );
                                }
                                PathKind::Roll | PathKind::Fov => {
                                    let v = p.sample_scalar(mid).expect("scalar sample");
                                    assert!(v.is_finite(), "{name}: non-finite scalar sample");
                                }
                                PathKind::Focus => {
                                    assert!(
                                        p.sample_focus(mid).is_some(),
                                        "{name}: missing focus sample"
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            Ok(ScriptFile::CommandList(lines)) => {
                cmd_list_files += 1;
                assert!(!lines.is_empty(), "{name}: empty command list");
            }
            Err(e) => {
                eprintln!("FAIL {name}: {e}");
                failures += 1;
            }
        }
    }

    println!(
        "Validated {}/{} .s files ({} Cinemachronox, {} command lists, {} failures)",
        names.len() - failures,
        names.len(),
        cine_files,
        cmd_list_files,
        failures,
    );
    println!(
        "Totals: {} blocks, {} paths ({} header-count mismatches), {} nodes, {} with cineid, {} interruptible",
        total_blocks, total_paths, count_mismatches, total_nodes, cineid_count, interrupt_count,
    );
    println!("Script versions:");
    for (v, c) in &versions {
        println!("  v{v:<3} {c}");
    }
    println!("Nodes by type:");
    for (k, c) in &node_kinds {
        println!("  type {k}: {c}");
    }
    println!(
        "Flag fields: block.flags nonzero={flag_block_nonzero} (expect 0), node.flags nonzero={flag_node_nonzero} (expect 0), \
         PATH_FLAG_GLOBAL biconditional violations={flag_bit2_violations} (expect 0), \
         Cubic3D param enum / Scale3D zero-param violations={flag_param_violations} (expect 0), \
         PATH_FLAG_ACTIVE on empty paths={flag_bit6_empty} (expect 16)"
    );
    if flag_block_nonzero > 0
        || flag_node_nonzero > 0
        || flag_bit2_violations > 0
        || flag_param_violations > 0
        || flag_bit6_empty != 16
    {
        eprintln!("FAIL: flag-field invariants violated (see counts above)");
        failures += 1;
    }

    if failures > 0 {
        process::exit(1);
    }
}
