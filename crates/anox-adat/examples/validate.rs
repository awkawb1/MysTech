//! Validates the ADAT format assumptions against a real `anoxdata/` directory,
//! including the full-size archives (TEXTURES.dat, MODELS.dat, SOUND.dat, ...)
//! that are too large to keep as checked-in test fixtures. Verifies both
//! entry extraction/size checks and the directory `checksum` filename hash
//! (`anox_adat::name_hash`) on every entry.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata

use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use anox_adat::{name_hash, AdatArchive};

fn main() -> ExitCode {
    let Some(dir) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-anoxdata>");
        return ExitCode::FAILURE;
    };

    let mut dat_files: Vec<_> = fs::read_dir(&dir)
        .expect("read anoxdata dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dat"))
        })
        .collect();
    dat_files.sort();

    let mut any_failure = false;
    for path in dat_files {
        if !validate_archive(&path) {
            any_failure = true;
        }
    }

    if any_failure {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn validate_archive(path: &Path) -> bool {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let mut archive = match AdatArchive::open(path) {
        Ok(a) => a,
        Err(e) => {
            println!("{name}: FAILED TO OPEN: {e}");
            return false;
        }
    };

    let entries: Vec<_> = archive.entries().to_vec();
    let entry_count = entries.len();
    let mut total_decompressed = 0u64;
    let mut extract_failures = 0u64;
    let mut hash_mismatches = 0u64;
    let mut stored_count = 0u64;
    let mut zlib_count = 0u64;

    for entry in &entries {
        let computed = name_hash(&entry.name);
        if computed != entry.checksum {
            hash_mismatches += 1;
            if hash_mismatches <= 10 {
                println!(
                    "  {name}: entry '{}' HASH MISMATCH: stored=0x{:08x} computed=0x{:08x}",
                    entry.name, entry.checksum, computed
                );
            }
        }

        let data = match archive.extract(&entry.name) {
            Ok(d) => d,
            Err(e) => {
                extract_failures += 1;
                println!("  {name}: entry '{}' FAILED: {e}", entry.name);
                continue;
            }
        };
        total_decompressed += data.len() as u64;
        if entry.compressed_size == 0 {
            stored_count += 1;
        } else {
            zlib_count += 1;
        }
    }

    println!(
        "{name}: {entry_count} entries ({stored_count} stored, {zlib_count} zlib), \
         {total_decompressed} bytes decompressed, {extract_failures} extract failures, \
         {hash_mismatches} hash mismatches"
    );

    extract_failures == 0 && hash_mismatches == 0
}
