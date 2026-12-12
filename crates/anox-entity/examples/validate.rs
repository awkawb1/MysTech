//! Validates `anox_entity::EntityTable::parse` against the live retail
//! `MODELS.dat :: entity.dat` and reports how many entity model paths resolve
//! inside `MODELS.dat`.
//!
//! Usage: cargo run --release --example validate -p anox-entity -- /path/to/anoxdata/MODELS.dat

use std::collections::HashSet;
use std::env;
use std::process::ExitCode;

use anox_adat::AdatArchive;
use anox_entity::EntityTable;

fn main() -> ExitCode {
    let Some(models_path) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-anoxdata>/MODELS.dat");
        return ExitCode::FAILURE;
    };

    let mut archive = AdatArchive::open(&models_path).expect("open MODELS.dat");
    let raw = archive.extract("entity.dat").expect("extract entity.dat");
    let table = match EntityTable::parse(&raw) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("entity.dat PARSE FAILED: {e}");
            return ExitCode::FAILURE;
        }
    };

    let archive_names: HashSet<String> = archive
        .entries()
        .iter()
        .map(|e| e.name.to_lowercase())
        .collect();
    let mut resolved = 0usize;
    let mut missing = 0usize;
    for def in table.entries() {
        let rel = def.archive_model_path().to_lowercase();
        if archive_names.contains(&rel) {
            resolved += 1;
        } else {
            missing += 1;
        }
    }

    println!(
        "{} entity definitions parsed cleanly ({resolved} model paths present in MODELS.dat, {missing} absent/external)",
        table.len()
    );
    ExitCode::SUCCESS
}
