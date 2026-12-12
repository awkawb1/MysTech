use anox_entity::EntityTable;

#[test]
fn parses_standard_short_and_quirky_rows() {
    let sample = concat!(
        "// Header comment\r\n",
        "\r\n",
        "npc_zordo|models/npcs/zordo.md2|1.0|1.0|1.0|char|-45|-45|0|45|45|64|shadow|1|72.0|8.0|8|1|0|0:0|0|0|none|Zordo\r\n",
        "npc_hmi|models/newface/hma/hma.mda!HMII|1.0|1.0|1.0|char|-16|-16|0|16|16|64|shadow|1|68.0|160|8|1|0|0:0|0|0|none|Male I\r\n",
        "dettagoon_flash|models/newface/dettagoon2/dettag2.mda!FLSH|1.0|1.0|1.0|char|-16|-16|0|16|16|48|shadow||42.10|8.0|8|1|0|0:0|0|0|none|Flash Detta Goon2\r\n",
        "ob_billkawa|models/objects/billkawa.md2|1.0|1.0|1.0|noclip|-64|-16|0|64|16|128F|noshadow|1|72.0|8.0|8|0|0|0:0|0|0|none|TantasolBillboard\r\n",
        "ob_wed_ring|models/objects/wed_ring.md2|1.0|1.0|1.0|pickup|-3|-3|0|3|3|4|noshadow|1|0.0|0.0|8|0|none|wedding ring\r\n",
        "ob_bindel|models/objects/bindel.md2|1.0|1.0|1.0|general|-16|-16|0|16|16|64|noshadow|0|54|72.0|none|bindel\r\n",
        "; End of File.\r\n",
    );

    let table = EntityTable::parse(sample.as_bytes()).expect("parse sample entity.dat");
    assert_eq!(table.len(), 6);

    let zordo = table.get("NPC_ZORDO").expect("case-insensitive lookup");
    assert_eq!(zordo.archive_model_path(), r"npcs\zordo.md2");
    assert_eq!(zordo.model_and_profile(), ("models/npcs/zordo.md2", None));
    assert_eq!(zordo.scale, [1.0, 1.0, 1.0]);
    assert_eq!(zordo.solid_flag, Some(1));

    let hmi = table.get("npc_hmi").expect("npc_hmi");
    assert_eq!(
        hmi.model_and_profile(),
        ("models/newface/hma/hma.mda", Some("HMII"))
    );
    assert_eq!(hmi.archive_model_path(), r"newface\hma\hma.mda");

    let flash = table.get("dettagoon_flash").expect("dettagoon_flash");
    assert_eq!(flash.solid_flag, None);

    let bill = table.get("ob_billkawa").expect("ob_billkawa");
    assert_eq!(bill.bbox_maxs[2], 128.0);

    let ring = table.get("ob_wed_ring").expect("ob_wed_ring");
    assert_eq!(ring.description, "wedding ring");
    assert_eq!(ring.spawn_sequence.as_deref(), Some("none"));

    let bindel = table.get("ob_bindel").expect("ob_bindel");
    assert_eq!(bindel.description, "bindel");
    assert_eq!(bindel.spawn_sequence.as_deref(), Some("none"));
}

#[test]
fn parses_non_utf8_latin1_description() {
    let mut raw = b"ob_heph_lead|models/objects/heph_lead.md2|1.0|1.0|1.0|general|-4|-4|0|4|4|10|noshadow|1|0.0|0.0|8|0|none|Lead Heph".to_vec();
    raw.push(0xE6); // Windows-1252 'æ'
    raw.extend_from_slice(b"stus cart\r\n");

    let table = EntityTable::parse(&raw).expect("parse non-utf8 description");
    assert_eq!(table.len(), 1);
    assert!(table
        .get("ob_heph_lead")
        .unwrap()
        .description
        .contains("Lead Heph"));
}

#[test]
fn optional_retail_entity_dat_fixture() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/entity.dat");
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let table = EntityTable::parse(&bytes).expect("parse retail entity.dat fixture");
    assert_eq!(table.len(), 2089);
    assert_eq!(
        table.get("ob_zgun1").unwrap().archive_model_path(),
        r"objects\zgun1.md2"
    );
    assert_eq!(
        table.get("npc_zordo").unwrap().archive_model_path(),
        r"npcs\zordo.md2"
    );
}
