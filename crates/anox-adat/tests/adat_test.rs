use anox_adat::AdatArchive;

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn battle_dat_entry_count_and_text_content() {
    let mut archive = AdatArchive::open(fixture("BATTLE.dat")).expect("open BATTLE.dat");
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
    let mut archive = AdatArchive::open(fixture("OBJECTS.dat")).expect("open OBJECTS.dat");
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
    let archive = AdatArchive::open(fixture("SPRITES.dat")).expect("open SPRITES.dat");
    assert_eq!(archive.entries().len(), 13);
}

#[test]
fn every_entry_in_every_fixture_round_trips() {
    for fname in ["BATTLE.dat", "OBJECTS.dat", "SPRITES.dat"] {
        let mut archive = AdatArchive::open(fixture(fname)).expect("open fixture");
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
