//! Validates `anox_bsp::BspFile::parse` against every real `.bsp` entry in
//! `MAPS.dat`: parses successfully, every typed lump comes out with a
//! plausible nonzero count, and the ENTITIES text contains "classname".
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata/MAPS.dat

use std::env;
use std::process::ExitCode;

use anox_adat::AdatArchive;
use anox_bsp::BspFile;

fn main() -> ExitCode {
    let Some(maps_path) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-anoxdata>/MAPS.dat");
        return ExitCode::FAILURE;
    };

    let mut archive = AdatArchive::open(&maps_path).expect("open MAPS.dat");
    let names: Vec<String> = archive.entries().iter().map(|e| e.name.clone()).collect();

    let mut problems = 0u64;
    for name in &names {
        let data = archive.extract(name).expect("extract bsp");
        let bsp = match BspFile::parse(&data) {
            Ok(b) => b,
            Err(e) => {
                println!("{name}: PARSE FAILED: {e}");
                problems += 1;
                continue;
            }
        };

        if !bsp.entities.contains("\"classname\"") {
            println!("{name}: ENTITIES has no classname key");
            problems += 1;
        }
        if bsp.vertices.is_empty() || bsp.faces.is_empty() || bsp.planes.is_empty() {
            println!(
                "{name}: suspiciously empty lump(s): vertices={} faces={} planes={}",
                bsp.vertices.len(),
                bsp.faces.len(),
                bsp.planes.len()
            );
            problems += 1;
        }

        // Cross-check: every face's texinfo/plane_num index must be in range.
        for face in &bsp.faces {
            if face.plane_num as usize >= bsp.planes.len() {
                println!("{name}: face plane_num {} out of range ({} planes)", face.plane_num, bsp.planes.len());
                problems += 1;
                break;
            }
            if face.texinfo >= 0 && face.texinfo as usize >= bsp.texinfo.len() {
                println!("{name}: face texinfo {} out of range ({} texinfos)", face.texinfo, bsp.texinfo.len());
                problems += 1;
                break;
            }
        }
    }

    println!("{} maps checked, {problems} problems found", names.len());
    if problems == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
