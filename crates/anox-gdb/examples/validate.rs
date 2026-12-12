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
                        eprintln!(
                            "WARN: unknown kind {} on `{}` in {name}",
                            obj.kind, obj.name
                        );
                        unknown_kinds += 1;
                    }
                    *kind_counts
                        .entry(obj.kind.as_str().to_string())
                        .or_default() += 1;
                    if let Some(ty) = obj.object_type() {
                        *type_counts.entry(ty.to_string()).or_default() += 1;
                    }
                    if !seen_names.insert(obj.name.to_ascii_lowercase()) {
                        eprintln!("WARN: duplicate object name `{}` in {name}", obj.name);
                        name_collisions += 1;
                    }
                    for field in &obj.fields {
                        total_fields += 1;
                        *field_type_counts
                            .entry(field.value.type_name())
                            .or_default() += 1;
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
    assert!(
        db.get("Global_Default_Values").is_some(),
        "expected Global_Default_Values"
    );
    assert!(db.get("Fireslag").is_some(), "expected MysTech Fireslag");
    assert!(
        db.get("El Puño Toy").is_some(),
        "expected Windows-1252 `El Puño Toy`"
    );
    assert_eq!(
        db.get("Snow Snake").and_then(|o| o.get_float("wisdom")),
        Some(10.0),
        "expected Snow Snake wisdom=10.0 despite stray apostrophe typo"
    );

    // `battle_drop` money/item reward tables on every real #monster.
    let mut drop_monsters = 0usize;
    let mut drop_entries = 0usize;
    let mut drop_money_entries = 0usize;
    let mut drop_parse_empty = 0usize;
    for m in db.monsters() {
        if let Some(entries) = m.battle_drop() {
            drop_monsters += 1;
            if entries.is_empty() {
                eprintln!(
                    "WARN: `{}` battle_drop parsed to 0 entries from {:?}",
                    m.name,
                    m.get_str("battle_drop")
                );
                drop_parse_empty += 1;
            }
            drop_entries += entries.len();
            drop_money_entries += entries
                .iter()
                .filter(|e| matches!(e, anox_gdb::DropEntry::Money { .. }))
                .count();
        }
    }
    println!(
        "battle_drop: {drop_monsters} monsters with a drop table, {drop_entries} total entries ({drop_money_entries} money entries), {drop_parse_empty} empty parses"
    );
    assert_eq!(
        db.get("Gorian Drug Runner").and_then(|o| o.battle_drop()),
        Some(vec![
            anox_gdb::DropEntry::Money { min: 200, max: 400 },
            anox_gdb::DropEntry::Item { name: "HealGrease Plus".to_string(), chance_pct: None, quantity: 1 },
            anox_gdb::DropEntry::Item { name: "Blood Filter Fascia".to_string(), chance_pct: Some(20), quantity: 1 },
        ]),
        "expected Gorian Drug Runner's battle_drop to decode money + guaranteed + chance item entries"
    );

    // `#mystech` attack devices: 8 elemental families x 5 power tiers = 40 real devices.
    let mut mystech_classified = 0usize;
    let mut element_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut tier_counts: BTreeMap<u8, usize> = BTreeMap::new();
    for o in db.mystech() {
        if let (Some(elem), Some(tier)) = (anox_gdb::mystech_element(o), anox_gdb::mystech_tier(o))
        {
            mystech_classified += 1;
            *element_counts.entry(elem.label()).or_default() += 1;
            *tier_counts.entry(tier).or_default() += 1;
        }
    }
    println!(
        "mystech: {mystech_classified}/{} #mystech objects classified as real attack devices",
        db.mystech().count()
    );
    println!("  elements: {element_counts:?}");
    println!("  tiers: {tier_counts:?}");
    assert_eq!(
        mystech_classified, 40,
        "expected exactly 40 real mystech attack devices (8 elements x 5 tiers)"
    );
    for count in element_counts.values() {
        assert_eq!(
            *count, 5,
            "expected every elemental family to have exactly 5 power tiers"
        );
    }
    assert_eq!(
        db.get("FreezeCubist")
            .and_then(|o| Some((anox_gdb::mystech_element(o)?, anox_gdb::mystech_tier(o)?))),
        Some((anox_gdb::MystechElement::Freeze, 3)),
        "expected FreezeCubist to classify as Freeze tier 3 (great, buy_value=2000)"
    );

    // Hex Core: 13 get_host hosts (shape == Function group sizes, all
    // slots "open"), 128 device HexNode requirements, 3 balance objects.
    let mut host_count = 0usize;
    let mut hex_total = 0usize;
    for o in db.mystech() {
        hex_total += o.hex_nodes().len();
        let Some(host) = o.mystech_host() else {
            continue;
        };
        host_count += 1;
        let group_sizes: Vec<u32> = host.functions.iter().map(|g| g.len() as u32).collect();
        let mut padded = group_sizes.clone();
        padded.resize(3, 0);
        assert_eq!(
            host.shape.as_slice(),
            padded.as_slice(),
            "{}: desc shape {:?} != Function group sizes {:?}",
            o.name,
            host.shape,
            group_sizes
        );
        assert!(
            host.functions.iter().flatten().all(|v| v == "open"),
            "{}: expected all host slots to be \"open\"",
            o.name
        );
    }
    println!("hex core: {host_count} hosts, {hex_total} device HexNode requirements");
    assert_eq!(
        host_count, 13,
        "expected exactly 13 get_host Hex Core hosts"
    );
    assert_eq!(
        hex_total, 128,
        "expected exactly 128 HexNode requirement fields across devices"
    );
    assert_eq!(
        db.get("Fireslag").map(|o| o.hex_nodes()),
        Some(vec![anox_gdb::HexNodeReq {
            color: anox_gdb::HexColor::Red,
            beetle: anox_gdb::MystechElement::Poison,
            count: 1,
        }]),
        "expected Fireslag hex_nodes == [Red=GreenBeetle x1]"
    );
    assert_eq!(
        db.get("Elementor Host").and_then(|o| o.mystech_host()),
        Some(anox_gdb::MystechHost {
            host_name: "Elementor Host".to_string(),
            shape: [1, 0, 0],
            functions: vec![vec!["open".to_string()]],
        }),
        "expected Elementor Host to decode as shape [1,0,0] with one open slot"
    );
    let wranges = db
        .get("Weapon Damage Balance")
        .map(|o| o.weapon_damage_ranges())
        .unwrap_or_default();
    assert_eq!(wranges.len(), 7, "expected 7 weapon damage ranges");
    assert_eq!(wranges.first().map(|r| r.begin.as_str()), Some("whacks"));
    assert_eq!(wranges.last().map(|r| r.end.as_str()), Some("supergod"));
    assert_eq!(
        db.get("Mystech Effect Energy Levels")
            .map(|o| o.mystech_energy_levels()),
        Some(vec![2, 32, 512, 1296, 1872, 2656, 10000, 100000]),
        "expected the 8 retail mystech energy output levels"
    );
    assert_eq!(
        db.get("Mystech Damage Balance")
            .map(|o| o.mystech_damage_keys()),
        Some(vec![
            "fireslag_level".to_string(),
            "routubes1_second".to_string(),
            "krapton".to_string(),
            "firestorm_level".to_string(),
            "harmonic_level".to_string(),
            "ultimate".to_string(),
            "supergod".to_string(),
            "BOB".to_string(),
        ]),
        "expected the 8 retail mystech damage-balance keys"
    );

    if failures > 0
        || unknown_kinds > 0
        || name_collisions > 0
        || drop_parse_empty > 0
        || mystech_classified != 40
    {
        process::exit(1);
    }
}
