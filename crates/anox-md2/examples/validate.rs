//! Validates every `.md2` entry in a real `anoxdata/MODELS.dat` parses
//! cleanly: header self-consistency (derived per-vertex record size
//! divides evenly, all section offsets in bounds) and that `Md2Model::parse`
//! succeeds end to end.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata/MODELS.dat

use std::env;

use anox_adat::AdatArchive;
use anox_md2::Md2Model;

fn main() {
    let path = env::args().nth(1).expect("usage: validate <path-to-MODELS.dat>");
    let mut archive = AdatArchive::open(&path).expect("open MODELS.dat");

    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_lowercase().ends_with(".md2"))
        .map(|e| e.name.clone())
        .collect();

    let mut checked = 0u64;
    let mut failed = 0u64;
    for name in &names {
        let data = archive.extract(name).expect("extract entry");
        match Md2Model::parse(&data) {
            Ok(_model) => {
                checked += 1;
            }
            Err(e) => {
                failed += 1;
                println!("  {name}: FAILED: {e}");
            }
        }
    }

    println!("checked={checked} failed={failed} total_md2_entries={}", names.len());
    assert_eq!(failed, 0, "every real retail .md2 should parse cleanly");
}
