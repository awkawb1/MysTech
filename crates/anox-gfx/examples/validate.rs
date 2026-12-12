//! Validates `anox-gfx` against EVERY `.pcx` and `.sp2` file across retail
//! `GRAPHICS.dat` and `GAMEFLOW.dat` (828 `.pcx` + 5 `.sp2`), and checks `.sp2`
//! frame references against `SPRITES.dat`.
//!
//! Usage:
//!   cargo run --release --example validate -p anox-gfx -- /path/to/anoxdata

use std::collections::HashSet;
use std::env;
use std::path::Path;
use std::process;

use anox_adat::AdatArchive;
use anox_gfx::{PcxImage, PcxPixels, Sp2Sprite};

fn main() {
    let data_dir = env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: validate <path-to-anoxdata>");
        process::exit(2);
    });

    let mut pcx_ok = 0usize;
    let mut pcx_indexed = 0usize;
    let mut pcx_rgb = 0usize;
    let mut pcx_fail = 0usize;
    let mut sp2_ok = 0usize;
    let mut sp2_fail = 0usize;
    let mut sp2_frames = 0usize;
    let mut sp2_resolved_in_sprites = 0usize;

    let sprite_names: HashSet<String> = AdatArchive::open(Path::new(&data_dir).join("SPRITES.dat"))
        .map(|a| {
            a.entries()
                .iter()
                .map(|e| e.name.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();

    for archive_name in ["GRAPHICS.dat", "GAMEFLOW.dat"] {
        let arc_path = Path::new(&data_dir).join(archive_name);
        let mut archive = AdatArchive::open(&arc_path).unwrap_or_else(|e| {
            eprintln!("failed to open {}: {e}", arc_path.display());
            process::exit(1);
        });
        let entries: Vec<String> = archive.entries().iter().map(|e| e.name.clone()).collect();
        for name in &entries {
            let lc = name.to_ascii_lowercase();
            if lc.ends_with(".pcx") {
                let bytes = archive
                    .extract(name)
                    .unwrap_or_else(|e| panic!("extract {name}: {e}"));
                match PcxImage::parse(&bytes) {
                    Ok(img) => {
                        pcx_ok += 1;
                        match &img.pixels {
                            PcxPixels::Indexed { .. } => pcx_indexed += 1,
                            PcxPixels::Rgb(_) => pcx_rgb += 1,
                        }
                        let rgba = img.to_rgba8();
                        assert_eq!(rgba.len(), (img.width * img.height * 4) as usize);
                    }
                    Err(e) => {
                        eprintln!("FAIL PCX {archive_name}::{name}: {e}");
                        pcx_fail += 1;
                    }
                }
            } else if lc.ends_with(".sp2") {
                let bytes = archive
                    .extract(name)
                    .unwrap_or_else(|e| panic!("extract {name}: {e}"));
                match Sp2Sprite::parse(&bytes) {
                    Ok(sp2) => {
                        sp2_ok += 1;
                        for f in &sp2.frames {
                            sp2_frames += 1;
                            if sprite_names.contains(&f.sprites_archive_name().to_ascii_lowercase())
                            {
                                sp2_resolved_in_sprites += 1;
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("FAIL SP2 {archive_name}::{name}: {e}");
                        sp2_fail += 1;
                    }
                }
            }
        }
    }

    println!(
        "PCX: {}/{} ok ({} 8-bit indexed, {} 24-bit planar RGB, {} failures)",
        pcx_ok,
        pcx_ok + pcx_fail,
        pcx_indexed,
        pcx_rgb,
        pcx_fail
    );
    println!(
        "SP2: {}/{} ok ({} frames total, {} resolved in SPRITES.dat, {} failures)",
        sp2_ok,
        sp2_ok + sp2_fail,
        sp2_frames,
        sp2_resolved_in_sprites,
        sp2_fail
    );

    if pcx_fail > 0 || sp2_fail > 0 {
        process::exit(1);
    }
}
