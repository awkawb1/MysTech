use std::path::PathBuf;

use anox_ape::ApeFile;

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn header_confirmed_across_fixtures() {
    for name in ["global00.ape", "global01.ape", "casinox.ape", "greattree.ape", "braintrain-b.ape", "zordos.ape"] {
        let data = fixture(name);
        let ape = ApeFile::parse(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(ape.magic, 317, "{name}: unexpected magic");
        assert_eq!(ape.field1, -1, "{name}: unexpected field1");
    }
}

#[test]
fn smallest_fixture_round_trips() {
    let data = fixture("global00.ape");
    let ape = ApeFile::parse(&data).unwrap();
    // 92-byte file: a handful of short strings expected, not zero.
    assert!(!ape.strings.is_empty());
    assert!(ape.strings.len() < 10);
}

#[test]
fn casinox_test_string_decodes_exactly() {
    let data = fixture("casinox.ape");
    let ape = ApeFile::parse(&data).unwrap();
    let full_alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 1234567890 !@#$%^&*()_+";
    assert!(
        ape.strings.iter().any(|s| s.text == full_alphabet),
        "expected the known test-alphabet string, got: {:?}",
        ape.strings.iter().map(|s| &s.text).collect::<Vec<_>>()
    );
    // CURRENT_PLANET / CURRENT_BANK state-variable tokens, plus a
    // light_setambientdir script command with arguments.
    assert!(ape.strings.iter().any(|s| s.text == "CURRENT_PLANET"));
    assert!(ape.strings.iter().any(|s| s.text == "CURRENT_BANK"));
    assert!(ape.strings.iter().any(|s| s.text.starts_with("light_setambientdir")));
}

#[test]
fn rowdys_dialogue_lines_extracted() {
    let data = fixture("rowdys.ape");
    let ape = ApeFile::parse(&data).unwrap();

    // Confirmed real speaker name with an embedded Windows-1252 byte
    // (0xE9 = 'é') - must decode lossily, not strict ASCII/UTF-8. Checked
    // by char count (8), not UTF-8 byte length (9, since 'é' takes 2
    // UTF-8 bytes once decoded into a Rust `String`).
    assert!(ape.strings.iter().any(|s| s.text.starts_with("Dim Jos") && s.text.chars().count() == 8));

    let lines = ape.dialogue_lines();
    assert!(!lines.is_empty(), "expected at least one dialogue line in rowdys.ape");

    let first = &lines[0];
    assert!(first.speaker.starts_with("Dim Jos"));
    assert!(first.text.contains("Casinox"));
    assert!(first.side == "left" || first.side == "right");
    assert!(!first.tags.is_empty());
    assert_eq!(first.picture.as_deref(), Some("sendernet/underline.pcx"));
    assert_eq!(
        first.choices,
        vec![
            "It's just a glorified paperweight. Sell it.".to_string(),
            "Hold on to it, man. It could be worth something one day.".to_string(),
        ]
    );
    assert_eq!(first.choice_flows, vec![Some(50_120), Some(50_125)]);
}

fn push_token(data: &mut Vec<u8>, text: &str, flow_id: Option<u32>) {
    data.extend_from_slice(&((text.len() + 1) as u32).to_le_bytes());
    data.extend_from_slice(text.as_bytes());
    data.push(0);
    if let Some(id) = flow_id {
        data.extend_from_slice(&[0xff, 0xff]);
        data.extend_from_slice(&id.to_le_bytes());
    }
}

#[test]
fn quest_command_is_associated_with_its_compiled_switch_and_choice_flow() {
    let mut data = Vec::new();
    data.extend_from_slice(&317u32.to_le_bytes());
    data.extend_from_slice(&(-1i32).to_le_bytes());
    data.extend_from_slice(&10_001u32.to_le_bytes());
    data.extend_from_slice(&84u32.to_le_bytes());
    push_token(&mut data, "Take the map", Some(10_002));
    data.extend_from_slice(&[0xfe, 0xff, 0xff, 0xff]);
    data.extend_from_slice(&10_002u32.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&[0, 0, 0, 0]);
    push_token(&mut data, "add_quest \"Doren Report Back\"", None);
    data.push(b'E');
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());

    let ape = ApeFile::parse(&data).unwrap();
    assert!(ape.has_dialogue_section);
    assert_eq!(ape.strings.iter().find(|s| s.text == "Take the map").unwrap().flow_id, Some(10_002));
    assert_eq!(ape.switches, vec![anox_ape::ApeSwitch {
        id: 10_002,
        quest_commands: vec![anox_ape::QuestCommand::AddQuest("Doren Report Back".to_string())],
    }]);
}

#[test]
fn only_linear_map_transition_scripts_are_map_entry_quest_events() {
    let mut data = Vec::new();
    data.extend_from_slice(&317u32.to_le_bytes());
    data.extend_from_slice(&(-1i32).to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&(-2i32).to_le_bytes());
    push_token(&mut data, "complete_quest \"Kill the Waugees\"", None);
    push_token(&mut data, "add_quest \"Doren Report Back\"", None);
    push_token(&mut data, "map doren", None);

    let ape = ApeFile::parse(&data).unwrap();
    assert!(!ape.has_dialogue_section);
    assert_eq!(ape.map_transition_quest_commands(), vec![
        anox_ape::QuestCommand::CompleteQuest("Kill the Waugees".to_string()),
        anox_ape::QuestCommand::AddQuest("Doren Report Back".to_string()),
    ]);

    let mut global = Vec::new();
    global.extend_from_slice(&317u32.to_le_bytes());
    global.extend_from_slice(&(-1i32).to_le_bytes());
    global.extend_from_slice(&0u32.to_le_bytes());
    global.extend_from_slice(&(-2i32).to_le_bytes());
    push_token(&mut global, "add_quest \"Fatima Stop\"", None);
    assert!(ApeFile::parse(&global).unwrap().map_transition_quest_commands().is_empty());
}

#[test]
fn retail_greattree_transition_quest_commands_are_explicit() {
    let ape = ApeFile::parse(&fixture("greattree.ape")).unwrap();
    assert_eq!(
        ape.map_transition_quest_commands(),
        vec![
            anox_ape::QuestCommand::CompleteQuest("Kill the Waugees".to_string()),
            anox_ape::QuestCommand::AddQuest("Doren Report Back".to_string()),
        ]
    );
}

#[test]
fn zordos_dialogue_lines_extracted() {
    let data = fixture("zordos.ape");
    let ape = ApeFile::parse(&data).unwrap();
    let lines = ape.dialogue_lines();
    assert!(!lines.is_empty());
    assert!(lines.iter().any(|l| l.speaker == "Zordo"));
    assert!(lines.iter().any(|l| l.text.contains("Gun Palace")));
}

#[test]
fn string_coverage_is_substantial() {
    // Confirmed across the full 137-file corpus: 35-69% of bytes are
    // accounted for by valid string tokens. A near-0% result on a real
    // file would indicate the framing rule broke.
    for name in ["casinox.ape", "zordos.ape", "rowdys.ape"] {
        let data = fixture(name);
        let ape = ApeFile::parse(&data).unwrap();
        let covered: usize = ape.strings.iter().map(|s| 4 + s.text.len() + 1).sum();
        let frac = covered as f64 / data.len() as f64;
        assert!(frac > 0.2, "{name}: string coverage too low: {:.1}%", frac * 100.0);
    }
}

#[test]
fn decodes_gameflow_text_and_fatima_glossary() {
    let sample = b"GLOSSARY OF INFORMATION\r\n\r\n@ Anachronox. A long-dead alien city-planet.\r\n\r\n@ Doohan, Fatima.  Me. Digitized secretary.\r\nStill sarcastic in the afterlife.\r\n";
    let entries = anox_ape::parse_glossary(sample);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].term, "Anachronox");
    assert_eq!(entries[0].body, "A long-dead alien city-planet.");
    assert_eq!(entries[1].term, "Doohan, Fatima");
    assert_eq!(entries[1].body, "Me. Digitized secretary. Still sarcastic in the afterlife.");

    // Windows-1252 accented characters from anox_credits.txt (0xE1='á', 0xF1='ñ')
    let credits = anox_ape::decode_gameflow_text(b"El Pu\xf1o / Jos\xe1\r\n");
    assert_eq!(credits, "El Puño / Josá\n");
}
