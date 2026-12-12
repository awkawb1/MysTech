use std::path::PathBuf;

use anox_gdb::{decode_windows_1252, GdbDatabase, GdbError, GdbFile, GdbKind, GdbValue};

fn fixture(name: &str) -> Option<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(path).ok()
}

#[test]
fn parses_all_kinds_types_comments_and_retail_quirks() {
    // Raw bytes containing Windows-1252 `0xF1` (ñ) and `0x92` (’),
    // multi-line /* ... */ comments, trailing // comments (with and without
    // whitespace), unescaped embedded quotes, leading-dot floats, the
    // snow_snake.gdb `10.0'` typo, tab-separated header, and duplicate fields.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"/* header block\n   comment */\r\n");
    bytes.extend_from_slice(b"#object\tEl Pu");
    bytes.push(0xF1);
    bytes.extend_from_slice(b"o Toy\r\n{\r\n");
    bytes.extend_from_slice(b"  type string \"item\" // inline comment\r\n");
    bytes.extend_from_slice(b"  desc string \"It");
    bytes.push(0x92);
    bytes.extend_from_slice(b"s a Paco \"El Pu");
    bytes.push(0xF1);
    bytes.extend_from_slice(b"o\" Estrella action figure.\"// tight comment\r\n");
    bytes.extend_from_slice(b"  buy_value int 100 // price\r\n");
    bytes.extend_from_slice(b"  weight float .25\r\n");
    bytes.extend_from_slice(b"  attack_type string \"point\"\r\n");
    bytes.extend_from_slice(b"  attack_type string \"ranged\"\r\n");
    bytes.extend_from_slice(b"}\r\n\r\n");
    bytes.extend_from_slice(b"#monster Snow Snake\r\n{\r\n");
    bytes.extend_from_slice(b"  wisdom float 10.0'\r\n");
    bytes.extend_from_slice(b"  aiscript file \"battle/ai/Snow_Snake.txt\"\r\n");
    bytes.extend_from_slice(b"  maxhp int 420\r\n");
    bytes.extend_from_slice(b"}\r\n");

    let file = GdbFile::parse(&bytes).expect("parse synthetic .gdb");
    assert_eq!(file.objects.len(), 2);

    let toy = file.get("el puño toy").expect("case-insensitive lookup");
    assert_eq!(toy.kind, GdbKind::Object);
    assert_eq!(toy.name, "El Puño Toy");
    assert_eq!(toy.object_type(), Some("item"));
    assert_eq!(
        toy.desc(),
        Some("It\u{2019}s a Paco \"El Puño\" Estrella action figure.")
    );
    assert_eq!(toy.buy_value(), Some(100));
    assert_eq!(toy.get_float("weight"), Some(0.25));
    // Duplicate field: get() returns last override; get_all() preserves both.
    assert_eq!(toy.get_str("attack_type"), Some("ranged"));
    let attacks: Vec<&str> = toy
        .get_all("attack_type")
        .filter_map(GdbValue::as_str)
        .collect();
    assert_eq!(attacks, vec!["point", "ranged"]);

    let snake = file.get("Snow Snake").expect("Snow Snake");
    assert_eq!(snake.kind, GdbKind::Monster);
    assert_eq!(snake.get_float("wisdom"), Some(10.0));
    assert_eq!(snake.get_file("aiscript"), Some("battle/ai/Snow_Snake.txt"));
    assert_eq!(snake.get_int("maxhp"), Some(420));
}

#[test]
fn rejects_malformed_inputs_with_line_numbers() {
    assert!(matches!(
        GdbFile::parse(b"#object Broken\n{\n  x int nope\n}\n"),
        Err(GdbError::InvalidInt { line: 3, .. })
    ));
    assert!(matches!(
        GdbFile::parse(b"#object Broken\n{\n  x float 12.3abc\n}\n"),
        Err(GdbError::InvalidFloat { line: 3, .. })
    ));
    assert!(matches!(
        GdbFile::parse(b"#object Broken\n{\n  x string unquoted\n}\n"),
        Err(GdbError::InvalidString { line: 3, .. })
    ));
    assert!(matches!(
        GdbFile::parse(b"#object Broken\n{\n  x vec3 1 2 3\n}\n"),
        Err(GdbError::UnknownFieldType { line: 3, .. })
    ));
    assert!(matches!(
        GdbFile::parse(b"#object Unclosed\n{\n  x int 1\n"),
        Err(GdbError::UnclosedBlock { line: 1, .. })
    ));
    assert!(matches!(
        GdbFile::parse(b"/* unterminated\n#object Foo\n{\n}\n"),
        Err(GdbError::UnclosedComment { line: 1 })
    ));
}

#[test]
fn windows_1252_maps_smart_quotes_and_latin1() {
    let decoded = decode_windows_1252(&[0x92, 0x93, 0x94, 0xF1]);
    assert_eq!(decoded, "\u{2019}\u{201C}\u{201D}ñ");
}

#[test]
fn database_aggregates_and_indexes_multiple_files() {
    let mut db = GdbDatabase::new();
    db.parse_and_add(
        "party.gdb",
        b"#npc Boots\n{\n  classname string \"character_boots\"\n}\n",
    )
    .expect("parse party");
    db.parse_and_add(
        "mystech.gdb",
        b"#mystech Fireslag\n{\n  type string \"mystech\"\n  buy_value int 500\n}\n",
    )
    .expect("parse mystech");

    assert_eq!(db.len(), 2);
    assert_eq!(db.npcs().count(), 1);
    assert_eq!(db.mystech().count(), 1);
    assert_eq!(db.by_type("mystech").count(), 1);
    assert_eq!(
        db.get("boots").and_then(|o| o.classname()),
        Some("character_boots")
    );
    assert_eq!(db.get("FIRESLAG").and_then(|o| o.buy_value()), Some(500));
}

#[test]
fn optional_retail_fixtures_parse_cleanly() {
    let mut db = GdbDatabase::new();
    let files = [
        "playerparty.gdb",
        "global_defaults.gdb",
        "worldskill.gdb",
        "test.gdb",
        "snow_snake.gdb",
    ];
    let mut loaded = 0usize;
    for name in files {
        let Some(bytes) = fixture(name) else {
            continue;
        };
        let n = db.parse_and_add(name, &bytes).unwrap_or_else(|e| {
            panic!("failed to parse fixture {name}: {e}");
        });
        assert!(n > 0, "expected at least one object in {name}");
        loaded += 1;
    }
    if loaded == 0 {
        eprintln!("skipping fixture checks: no retail .gdb fixtures populated in this checkout");
        return;
    }

    if let Some(boots) = db.get("Boots") {
        assert_eq!(boots.kind, GdbKind::Npc);
        assert_eq!(boots.classname(), Some("character_boots"));
        assert_eq!(boots.get_file("aiscript"), Some("battle/ai/players.txt"));
    }
    if let Some(paco) = db.get("Paco") {
        assert!(
            paco.desc().unwrap_or("").contains("El Puño"),
            "expected Windows-1252 decoded El Puño in Paco desc: {:?}",
            paco.desc()
        );
    }
    if let Some(snake) = db.get("Snow Snake") {
        assert_eq!(snake.kind, GdbKind::Monster);
        assert_eq!(snake.get_float("wisdom"), Some(10.0));
        assert_eq!(snake.get_float("hp_multiplier"), Some(0.71));
        // `battle_drop` for this monster is the one real retail string with a
        // `[...]` bracket group (see `parse_battle_drop`'s docs on why the
        // bracket is stripped rather than given special chance semantics).
        assert_eq!(
            snake.battle_drop(),
            Some(vec![
                anox_gdb::DropEntry::Item {
                    name: "HealGrease Plus".to_string(),
                    chance_pct: Some(30),
                    quantity: 1
                },
                anox_gdb::DropEntry::Item {
                    name: "HealGrease Complete".to_string(),
                    chance_pct: Some(70),
                    quantity: 1
                },
                anox_gdb::DropEntry::Money { min: 225, max: 250 },
            ])
        );
    }
    if let Some(globals) = db.get("Global_Default_Values") {
        assert_eq!(globals.get_int("timed_effect_period"), Some(5000));
        assert_eq!(globals.get_float("timer_full_defense_factor"), Some(1.0));
    }
}
