//! Validates the ADAT format assumptions against a real `anoxdata/` directory,
//! including the full-size archives (TEXTURES.dat, MODELS.dat, SOUND.dat, ...)
//! that are too large to keep as checked-in test fixtures. Also tries several
//! hypotheses for the still-unverified directory `checksum` field.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata

use std::env;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::ExitCode;

use anox_adat::AdatArchive;

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn main() -> ExitCode {
    let Some(dir) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-anoxdata>");
        return ExitCode::FAILURE;
    };

    let mut dat_files: Vec<_> = fs::read_dir(&dir)
        .expect("read anoxdata dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dat")))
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
    let mut raw_file = File::open(path).expect("reopen for raw reads");

    let entries: Vec<_> = archive.entries().to_vec();
    let entry_count = entries.len();
    let mut total_decompressed = 0u64;
    let mut extract_failures = 0u64;
    let mut stored_count = 0u64;
    let mut zlib_count = 0u64;

    let mut crc_decompressed = 0u64;
    let mut crc_ondisk = 0u64;
    let mut adler_decompressed = 0u64;
    let mut zlib_trailer_matches = 0u64;
    let mut zlib_trailer_le_matches = 0u64;
    let mut crc_name = 0u64;

    for entry in &entries {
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

        if crc32fast::hash(&data) == entry.checksum {
            crc_decompressed += 1;
        }
        if adler32(&data) == entry.checksum {
            adler_decompressed += 1;
        }

        // On-disk bytes as stored in the file (== compressed stream for
        // zlib entries, == decompressed bytes for compressed_size == 0).
        let ondisk_len = if entry.compressed_size == 0 {
            entry.decompressed_size
        } else {
            entry.compressed_size
        } as usize;
        let mut ondisk = vec![0u8; ondisk_len];
        raw_file.seek(SeekFrom::Start(entry.offset as u64)).unwrap();
        raw_file.read_exact(&mut ondisk).unwrap();
        if crc32fast::hash(&ondisk) == entry.checksum {
            crc_ondisk += 1;
        }
        if entry.compressed_size != 0 && ondisk.len() >= 4 {
            let trailer = u32::from_be_bytes(ondisk[ondisk.len() - 4..].try_into().unwrap());
            if trailer == entry.checksum {
                zlib_trailer_matches += 1;
            }
            let trailer_le = u32::from_le_bytes(ondisk[ondisk.len() - 4..].try_into().unwrap());
            if trailer_le == entry.checksum {
                zlib_trailer_le_matches += 1;
            }
        }
        if crc32fast::hash(entry.name.as_bytes()) == entry.checksum {
            crc_name += 1;
        }
    }

    println!(
        "{name}: {entry_count} entries ({stored_count} stored, {zlib_count} zlib), \
         {total_decompressed} bytes decompressed, {extract_failures} extract failures | \
         checksum matches -> crc32(decompressed)={crc_decompressed} crc32(on-disk)={crc_ondisk} \
         adler32(decompressed)={adler_decompressed} zlib-trailer-be={zlib_trailer_matches} \
         zlib-trailer-le={zlib_trailer_le_matches} crc32(name)={crc_name}"
    );

    extract_failures == 0
}
