//! Validates `anox-gdb` against EVERY `.gdb` file in a retail `OBJECTS.dat`
//! archive (all 107 files in retail Anachronox).
//!
//! Usage:
//!   cargo run --release --example validate -p anox-gdb -- /path/to/anoxdata/OBJECTS.dat

use std::collections::{BTreeMap, HashSet};
use std::env;
use std::process;

use anox_adat::AdatArchive;
use anox_gdb::{GdbDatabase, GdbFile, GdbKind};

fn main() {
    let path = env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: validate <path-to-OBJECTS.dat>");
        process::exit(2);
    });

    let mut archive = AdatArchive::open(&path).unwrap_or_else(|e| {
        eprintln!("failed to open {path}: {e}");
        process::exit(1);
    });

    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().ends_with(".gdb"))
        .map(|e| e.name.clone())
        .collect();

    let mut db = GdbDatabase::new();
    let mut failures = 0usize;
    let mut total_fields = 0usize;
    let mut kind_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut type_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut field_type_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut name_collisions = 0usize;
    let mut unknown_kinds = 0usize;

    for name in &names {
        let bytes = archive.extract(name).unwrap_or_else(|e| {
            eprintln!("extract failed for {name}: {e}");
            process::exit(1);
        });
        match GdbFile::parse(&bytes) {
            Ok(file) => {
                assert!(!file.objects.is_empty(), "{name}: parsed 0 objects");
                for obj in &file.objects {
                    if matches!(obj.kind, GdbKind::Other(_)) {
                        eprintln!("WARN: unknown kind {} on `{}` in {name}", obj.kind, obj.name);
                        unknown_kinds += 1;
                    }
                    *kind_counts.entry(obj.kind.as_str().to_string()).or_default() += 1;
                    if let Some(ty) = obj.object_type() {
                        *type_counts.entry(ty.to_string()).or_default() += 1;
                    }
                    if !seen_names.insert(obj.name.to_ascii_lowercase()) {
                        eprintln!("WARN: duplicate object name `{}` in {name}", obj.name);
                        name_collisions += 1;
                    }
                    for field in &obj.fields {
                        total_fields += 1;
                        *field_type_counts.entry(field.value.type_name()).or_default() += 1;
                    }
                }
                db.add_file(name.clone(), file);
            }
            Err(e) => {
                eprintln!("FAIL {name}: {e}");
                failures += 1;
            }
        }
    }

    println!(
        "Validated {}/{} .gdb files ({} objects, {} fields, {} failures, {} unknown kinds, {} name collisions)",
        names.len() - failures,
        names.len(),
        db.len(),
        total_fields,
        failures,
        unknown_kinds,
        name_collisions,
    );
    println!("Kinds:");
    for (k, c) in &kind_counts {
        println!("  #{k:<12} {c}");
    }
    println!("Field value types:");
    for (t, c) in &field_type_counts {
        println!("  {t:<12} {c}");
    }
    println!("Object `type` categories:");
    for (t, c) in &type_counts {
        println!("  {t:<14} {c}");
    }

    // Spot-check key RPG entries expected across retail OBJECTS.dat.
    let party: Vec<&str> = db.npcs().map(|o| o.name.as_str()).collect();
    println!("Party NPCs ({}): {:?}", party.len(), party);
    assert!(db.get("Boots").is_some(), "expected party NPC Boots");
    assert!(db.get("Global_Default_Values").is_some(), "expected Global_Default_Values");
    assert!(db.get("Fireslag").is_some(), "expected MysTech Fireslag");
    assert!(db.get("El Puño Toy").is_some(), "expected Windows-1252 `El Puño Toy`");
    assert_eq!(
        db.get("Snow Snake").and_then(|o| o.get_float("wisdom")),
        Some(10.0),
        "expected Snow Snake wisdom=10.0 despite stray apostrophe typo"
    );

    if failures > 0 || unknown_kinds > 0 || name_collisions > 0 {
        process::exit(1);
    }
}
