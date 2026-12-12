//! Validates `anox-apd` against EVERY `APD1` file in a retail `PARTICLES.dat`
//! archive (all 854 `.apd` files plus `lee\untitled1` = 855 files).
//!
//! Usage:
//!   cargo run --release --example validate -p anox-apd -- /path/to/anoxdata/PARTICLES.dat

use std::collections::HashSet;
use std::env;
use std::process;

use anox_adat::AdatArchive;
use anox_apd::ApdFile;

fn main() {
    let path = env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: validate <path-to-PARTICLES.dat>");
        process::exit(2);
    });

    let mut archive = AdatArchive::open(&path).unwrap_or_else(|e| {
        eprintln!("failed to open {path}: {e}");
        process::exit(1);
    });

    let png_set: HashSet<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().ends_with(".png"))
        .map(|e| e.name.to_ascii_lowercase())
        .collect();

    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| {
            e.name.to_ascii_lowercase().ends_with(".apd")
                || e.name.eq_ignore_ascii_case("lee\\untitled1")
        })
        .map(|e| e.name.clone())
        .collect();

    let mut failures = 0usize;
    let mut total_gens = 0usize;
    let mut additive_gens = 0usize;
    let mut alpha_gens = 0usize;
    let mut tex_resolved = 0usize;
    let mut tex_missing = 0usize;
    let mut total_sim_particles = 0usize;

    for name in &names {
        let bytes = archive.extract(name).unwrap_or_else(|e| {
            eprintln!("extract failed for {name}: {e}");
            process::exit(1);
        });
        match ApdFile::parse(&bytes) {
            Ok(apd) => {
                assert!(!apd.generators.is_empty(), "{name}: parsed 0 generators");
                for g in &apd.generators {
                    total_gens += 1;
                    if g.is_additive() {
                        additive_gens += 1;
                    } else {
                        alpha_gens += 1;
                    }
                    if let Some(tex) = g.texture_archive_path() {
                        if png_set.contains(&tex.to_ascii_lowercase()) {
                            tex_resolved += 1;
                        } else {
                            tex_missing += 1;
                        }
                    }
                }
                // Exercise deterministic particle simulation on every file.
                let particles = apd.sample_particles([0.0, 0.0, 0.0], 0.5, 42);
                for p in &particles {
                    assert!(
                        p.position.iter().all(|c| c.is_finite()),
                        "{name}: non-finite pos"
                    );
                    assert!(p.radius.is_finite() && p.radius > 0.0, "{name}: bad radius");
                    assert!(
                        p.color.iter().all(|c| c.is_finite()),
                        "{name}: non-finite color"
                    );
                }
                total_sim_particles += particles.len();
            }
            Err(e) => {
                eprintln!("FAIL {name}: {e}");
                failures += 1;
            }
        }
    }

    println!(
        "Validated {}/{} APD1 files ({} generators: {} additive, {} alpha-blended; {} texture refs resolved, {} missing; {} simulated particles @ t=0.5s; {} failures)",
        names.len() - failures,
        names.len(),
        total_gens,
        additive_gens,
        alpha_gens,
        tex_resolved,
        tex_missing,
        total_sim_particles,
        failures,
    );

    if failures > 0 {
        process::exit(1);
    }
}
