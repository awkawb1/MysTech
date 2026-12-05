//! Validates every `.atd` entry in a real `anoxdata/MODELS.dat` parses
//! cleanly, and reports every distinct `type` value and section-marker
//! name seen (so a drift in a future game patch would show up here).
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata/MODELS.dat

use std::collections::BTreeSet;
use std::env;

use anox_adat::AdatArchive;
use anox_atd::AtdFile;

fn main() {
    let path = env::args().nth(1).expect("usage: validate <path-to-MODELS.dat>");
    let mut archive = AdatArchive::open(&path).expect("open MODELS.dat");

    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_lowercase().ends_with(".atd"))
        .map(|e| e.name.clone())
        .collect();

    let mut checked = 0u64;
    let mut failed = 0u64;
    let mut types = BTreeSet::new();
    let mut section_names = BTreeSet::new();

    for name in &names {
        let data = archive.extract(name).expect("extract entry");
        let text = String::from_utf8_lossy(&data);
        match AtdFile::parse(&text) {
            Ok(atd) => {
                checked += 1;
                if let Some(t) = atd.get("type") {
                    types.insert(t.to_string());
                }
                for s in &atd.sections {
                    section_names.insert(s.name.clone());
                }
            }
            Err(e) => {
                failed += 1;
                println!("  {name}: FAILED: {e}");
            }
        }
    }

    println!("checked={checked} failed={failed} total_atd_entries={}", names.len());
    println!("types seen: {types:?}");
    println!("section names seen: {section_names:?}");
    assert_eq!(failed, 0, "every real retail .atd should parse cleanly");
}
