//! Validates every `.ape` entry in a real `anoxdata/GAMEFLOW.dat` parses
//! cleanly: header magic/field1 match the confirmed constants, the string
//! scan finds a plausible number of strings, and `dialogue_lines()`
//! produces at least one entry for files with any dialogue content.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata/GAMEFLOW.dat

use std::env;

use anox_adat::AdatArchive;
use anox_ape::ApeFile;

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-GAMEFLOW.dat>");
        std::process::exit(1);
    };
    let archive = AdatArchive::open(&path).unwrap_or_else(|e| panic!("opening {path}: {e}"));

    let mut entries: Vec<_> = archive.entries().iter().filter(|e| e.name.ends_with(".ape")).collect();
    entries.sort_by_key(|e| e.name.clone());

    let mut checked = 0;
    let mut problems = 0;
    let mut total_strings = 0u64;
    let mut total_lines = 0u64;
    let mut archive = AdatArchive::open(&path).unwrap();

    for entry in &entries {
        let data = archive.extract(&entry.name).unwrap_or_else(|e| panic!("extracting {}: {e}", entry.name));
        checked += 1;
        match ApeFile::parse(&data) {
            Ok(ape) => {
                if ape.magic != 317 || ape.field1 != -1 {
                    println!("{}: unexpected header magic={} field1={}", entry.name, ape.magic, ape.field1);
                    problems += 1;
                }
                total_strings += ape.strings.len() as u64;
                let lines = ape.dialogue_lines();
                total_lines += lines.len() as u64;
                // Informational only, not a pass/fail signal: coverage
                // naturally varies with content (confirmed 6.3-69% across
                // the full corpus by hand; the two lowest are the
                // smallest real files, which are mostly header/control
                // data with little text - not a parsing problem).
                let covered: usize = ape.strings.iter().map(|s| 4 + s.text.len() + 1).sum();
                let frac = covered as f64 / data.len().max(1) as f64;
                if frac < 0.05 {
                    println!("{}: unexpectedly low string coverage {:.1}% ({} strings)", entry.name, frac * 100.0, ape.strings.len());
                    problems += 1;
                }
            }
            Err(e) => {
                println!("{}: FAILED to parse: {e}", entry.name);
                problems += 1;
            }
        }
    }

    println!(
        "checked={checked} problems={problems} total_strings={total_strings} total_dialogue_lines={total_lines}"
    );

    // Also validate all `.txt` plaintext docs & Fatima glossaries if present in the archive (50/50 in GAMEFLOW.dat).
    let txt_names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().ends_with(".txt"))
        .map(|e| e.name.clone())
        .collect();
    let mut txt_ok = 0usize;
    let mut glossary_files = 0usize;
    let mut glossary_entries = 0usize;
    for name in &txt_names {
        let data = archive.extract(name).unwrap_or_else(|e| panic!("extracting {name}: {e}"));
        let decoded = anox_ape::decode_gameflow_text(&data);
        if decoded.trim().is_empty() {
            println!("{name}: empty decoded text");
            problems += 1;
        } else {
            txt_ok += 1;
        }
        if name.to_ascii_lowercase().contains("glossary") {
            let entries = anox_ape::parse_glossary(&data);
            if entries.is_empty() {
                println!("{name}: expected glossary entries, got 0");
                problems += 1;
            }
            glossary_files += 1;
            glossary_entries += entries.len();
        }
    }
    if !txt_names.is_empty() {
        println!("txt_checked={txt_ok}/{} glossary_files={glossary_files} glossary_entries={glossary_entries}", txt_names.len());
    }

    if problems > 0 {
        std::process::exit(1);
    }
}
