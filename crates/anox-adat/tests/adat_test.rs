use anox_adat::{name_hash, AdatArchive};

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn battle_dat_entry_count_and_text_content() {
    // Fixtures are gitignored retail samples: absent on a fresh clone,
    // in which case these tests skip (full-corpus check: examples/validate.rs).
    let Ok(mut archive) = AdatArchive::open(fixture("BATTLE.dat")) else {
        return;
    };
    assert_eq!(archive.entries().len(), 321);

    let data = archive
        .extract(r"ai\alley_goon.txt")
        .expect("extract ai\\alley_goon.txt");
    let text = String::from_utf8(data).expect("entry should be valid utf8");
    assert!(text.starts_with("# Alley Goon"));
    assert!(!text.contains("info_battle_manager")); // sanity: not another entry's content
}

#[test]
fn objects_dat_entry_count_and_text_content() {
    let Ok(mut archive) = AdatArchive::open(fixture("OBJECTS.dat")) else {
        return;
    };
    assert_eq!(archive.entries().len(), 107);

    // OBJECTS.dat entries are named by their directory-table path; find the
    // first one and confirm it round-trips to readable object-definition text.
    let name = archive.entries()[0].name.clone();
    let data = archive.extract(&name).expect("extract first entry");
    let text = String::from_utf8(data).expect("entry should be valid utf8");
    assert!(text.contains("#object") || text.contains("classname"));
}

#[test]
fn sprites_dat_entry_count() {
    let Ok(archive) = AdatArchive::open(fixture("SPRITES.dat")) else {
        return;
    };
    assert_eq!(archive.entries().len(), 13);
}

#[test]
fn every_entry_in_every_fixture_round_trips() {
    for fname in ["BATTLE.dat", "OBJECTS.dat", "SPRITES.dat"] {
        let Ok(mut archive) = AdatArchive::open(fixture(fname)) else {
            continue;
        };
        let names: Vec<String> = archive.entries().iter().map(|e| e.name.clone()).collect();
        for name in names {
            let data = archive
                .extract(&name)
                .unwrap_or_else(|e| panic!("{fname}: failed to extract {name}: {e}"));
            // extract() already checks decompressed length against the
            // directory's declared size; just make sure it's non-trivial.
            assert!(!data.is_empty(), "{fname}: {name} decompressed to 0 bytes");
        }
    }
}

#[test]
fn every_entry_checksum_matches_name_hash() {
    for fname in ["BATTLE.dat", "OBJECTS.dat", "SPRITES.dat"] {
        let Ok(archive) = AdatArchive::open(fixture(fname)) else {
            continue;
        };
        for entry in archive.entries() {
            assert_eq!(
                name_hash(&entry.name),
                entry.checksum,
                "{fname}: hash mismatch for {}",
                entry.name
            );
        }
    }
}

#[test]
fn name_hash_known_values_and_properties() {
    // Exact values from retail SPRITES.dat, OBJECTS.dat, and BATTLE.dat.
    assert_eq!(name_hash("bb1.tga"), 0x45c7_1562);
    assert_eq!(name_hash("bugs.gdb"), 0x68a3_7c92);
    assert_eq!(name_hash(r"monsters\alley_goon.gdb"), 0xc85f_c76d);
    assert_eq!(name_hash(r"ai\detta_goon_1.txt"), 0xa80c_d2a0);
    assert_eq!(name_hash(r"ai\detta_goon_2.txt"), 0xa81c_d2a0);

    // Case-insensitive and separator-ignoring.
    assert_eq!(name_hash("BB1.TGA"), name_hash("bb1.tga"));
    assert_eq!(
        name_hash("monsters/alley_goon.gdb"),
        name_hash(r"monsters\alley_goon.gdb")
    );

    // Known real retail collision in GAMEFLOW.dat: ('R' - 'B') << 28 == 0 mod 2^32.
    assert_eq!(name_hash(r"bugaboo\balien0.pcx"), 0xa589_0056);
    assert_eq!(name_hash(r"bugaboo\ralien0.pcx"), 0xa589_0056);
}
