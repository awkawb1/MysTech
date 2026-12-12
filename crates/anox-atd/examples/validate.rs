//! Validates every `.atd` entry in a single `.dat` archive OR across an
//! entire `anoxdata/` directory (`MODELS.dat`, `TEXTURES.dat`, `GAMEFLOW.dat`,
//! `GRAPHICS.dat`, and any other `.dat` present), reporting every distinct
//! `type` value and section-marker name seen.
//!
//! Usage:
//!   cargo run --release --example validate -- /path/to/anoxdata
//!   cargo run --release --example validate -- /path/to/anoxdata/MODELS.dat

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anox_adat::AdatArchive;
use anox_atd::AtdFile;

fn collect_dat_paths(arg: &Path) -> Vec<PathBuf> {
    if arg.is_file() {
        return vec![arg.to_path_buf()];
    }
    let mut paths: Vec<PathBuf> = fs::read_dir(arg)
        .expect("read anoxdata dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dat"))
        })
        .collect();
    paths.sort();
    paths
}

fn main() {
    let arg = env::args()
        .nth(1)
        .expect("usage: validate <path-to-anoxdata-or-.dat>");
    let dat_paths = collect_dat_paths(Path::new(&arg));
    assert!(!dat_paths.is_empty(), "no .dat archives found at {arg}");

    let mut checked = 0u64;
    let mut failed = 0u64;
    let mut total_atd = 0usize;
    let mut types = BTreeSet::new();
    let mut section_names = BTreeSet::new();

    for dat_path in &dat_paths {
        let mut archive = AdatArchive::open(dat_path).expect("open archive");
        let names: Vec<String> = archive
            .entries()
            .iter()
            .filter(|e| e.name.to_lowercase().ends_with(".atd"))
            .map(|e| e.name.clone())
            .collect();
        if names.is_empty() {
            continue;
        }
        total_atd += names.len();
        let mut arch_ok = 0u64;
        for name in &names {
            let data = archive.extract(name).expect("extract entry");
            let text = String::from_utf8_lossy(&data);
            match AtdFile::parse(&text) {
                Ok(atd) => {
                    checked += 1;
                    arch_ok += 1;
                    if let Some(t) = atd.get("type") {
                        types.insert(t.to_string());
                    }
                    for s in &atd.sections {
                        section_names.insert(s.name.clone());
                    }
                }
                Err(e) => {
                    failed += 1;
                    println!("  {} :: {name}: FAILED: {e}", dat_path.display());
                }
            }
        }
        println!(
            "{}: {arch_ok}/{} ok",
            dat_path.file_name().unwrap().to_string_lossy(),
            names.len()
        );
    }

    println!("checked={checked} failed={failed} total_atd_entries={total_atd}");
    println!("types seen: {types:?}");
    println!("section names seen: {section_names:?}");
    assert_eq!(failed, 0, "every real retail .atd should parse cleanly");
}
