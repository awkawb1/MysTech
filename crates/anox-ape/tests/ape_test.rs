use std::path::PathBuf;

use anox_ape::{ApeFile, ApeState, FormatParam, LogicExpr, LogicOp, SwitchCmdType, SwitchNode};

fn fixture(name: &str) -> Option<Vec<u8>> {
    // Fixtures are gitignored retail samples: absent on a fresh clone,
    // in which case callers skip (full-corpus check: examples/validate.rs).
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).ok()
}

#[test]
fn header_confirmed_across_fixtures() {
    for name in [
        "global00.ape",
        "global01.ape",
        "casinox.ape",
        "greattree.ape",
        "braintrain-b.ape",
        "zordos.ape",
    ] {
        let Some(data) = fixture(name) else { continue };
        let ape = ApeFile::parse(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(ape.magic, 317, "{name}: unexpected magic");
        assert_eq!(ape.field1, -1, "{name}: unexpected field1");
    }
}

#[test]
fn smallest_fixture_round_trips() {
    let Some(data) = fixture("global00.ape") else {
        return;
    };
    let ape = ApeFile::parse(&data).unwrap();
    // 92-byte file: a handful of short strings expected, not zero.
    assert!(!ape.strings.is_empty());
    assert!(ape.strings.len() < 10);
}

#[test]
fn casinox_test_string_decodes_exactly() {
    let Some(data) = fixture("casinox.ape") else {
        return;
    };
    let ape = ApeFile::parse(&data).unwrap();
    let full_alphabet =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 1234567890 !@#$%^&*()_+";
    assert!(
        ape.strings.iter().any(|s| s.text == full_alphabet),
        "expected the known test-alphabet string, got: {:?}",
        ape.strings.iter().map(|s| &s.text).collect::<Vec<_>>()
    );
    // CURRENT_PLANET / CURRENT_BANK state-variable tokens, plus a
    // light_setambientdir script command with arguments.
    assert!(ape.strings.iter().any(|s| s.text == "CURRENT_PLANET"));
    assert!(ape.strings.iter().any(|s| s.text == "CURRENT_BANK"));
    assert!(ape
        .strings
        .iter()
        .any(|s| s.text.starts_with("light_setambientdir")));
}

#[test]
fn rowdys_dialogue_lines_extracted() {
    let Some(data) = fixture("rowdys.ape") else {
        return;
    };
    let ape = ApeFile::parse(&data).unwrap();

    // Confirmed real speaker name with an embedded Windows-1252 byte
    // (0xE9 = 'é') - must decode lossily, not strict ASCII/UTF-8. Checked
    // by char count (8), not UTF-8 byte length (9, since 'é' takes 2
    // UTF-8 bytes once decoded into a Rust `String`).
    assert!(ape
        .strings
        .iter()
        .any(|s| s.text.starts_with("Dim Jos") && s.text.chars().count() == 8));

    let lines = ape.dialogue_lines();
    assert!(
        !lines.is_empty(),
        "expected at least one dialogue line in rowdys.ape"
    );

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

fn push_token(data: &mut Vec<u8>, text: &str) {
    data.extend_from_slice(&((text.len() + 1) as u32).to_le_bytes());
    data.extend_from_slice(text.as_bytes());
    data.push(0);
}

fn push_null_logic(data: &mut Vec<u8>) {
    data.extend_from_slice(&0u64.to_le_bytes());
}

fn push_empty_params(data: &mut Vec<u8>) {
    data.extend_from_slice(&u16::MAX.to_le_bytes());
}

fn push_switch_node(data: &mut Vec<u8>, loc: u64, opcode: u8, command: &str) {
    data.extend_from_slice(&loc.to_le_bytes());
    data.push(opcode);
    push_token(data, command);
    push_empty_params(data);
    push_null_logic(data);
}

fn push_single_switch(data: &mut Vec<u8>, id: u32, command: &str) {
    data.extend_from_slice(&id.to_le_bytes());
    push_switch_node(data, 1, 0x0A, command);
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(b'E');
}

#[test]
fn quest_command_is_associated_with_its_compiled_switch_and_choice_flow() {
    let mut data = Vec::new();
    data.extend_from_slice(&317u32.to_le_bytes());
    data.extend_from_slice(&(-1i32).to_le_bytes());
    data.extend_from_slice(&10_001u32.to_le_bytes());
    data.push(b'C');
    push_null_logic(&mut data);
    push_token(&mut data, "Take the map");
    push_empty_params(&mut data);
    data.extend_from_slice(&10_002u32.to_le_bytes());
    data.push(b'E');
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&(-2i32).to_le_bytes());
    data.extend_from_slice(&10_002u32.to_le_bytes());
    push_switch_node(&mut data, 1, 0x0A, "add_quest \"Doren Report Back\"");
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(b'E');
    data.extend_from_slice(&0u32.to_le_bytes());

    let ape = ApeFile::parse(&data).unwrap();
    assert!(ape.has_dialogue_section);
    assert_eq!(
        ape.strings
            .iter()
            .find(|s| s.text == "Take the map")
            .unwrap()
            .flow_id,
        Some(10_002)
    );
    assert_eq!(
        ape.switches,
        vec![anox_ape::ApeSwitch {
            id: 10_002,
            root: Some(SwitchNode {
                cmd_type: SwitchCmdType::Extern,
                command: "add_quest \"Doren Report Back\"".to_string(),
                params: Vec::<FormatParam>::new(),
                logic: None,
                on_true: None,
                on_false: None,
                next: None,
            }),
            quest_commands: vec![anox_ape::QuestCommand::AddQuest(
                "Doren Report Back".to_string()
            )],
        }]
    );

    let mut state = ApeState::new();
    let active = ape
        .enter_window(10_001, &mut state)
        .expect("enter dialogue window");
    assert_eq!(active.choices[0].flow_id, 10_002);
    let result = ape.select_choice(&active, 0, &mut state);
    assert!(result.closed);
    assert!(state.is_quest_active("Doren Report Back"));
    assert_eq!(
        result.effects,
        vec![anox_ape::ApeEffect::Quest(
            anox_ape::QuestCommand::AddQuest("Doren Report Back".to_string())
        )]
    );
}

fn switch_file(root: SwitchNode) -> ApeFile {
    let mut quest_commands = Vec::new();
    fn collect(node: &SwitchNode, out: &mut Vec<anox_ape::QuestCommand>) {
        if node.cmd_type == SwitchCmdType::Extern {
            if let Some(command) = anox_ape::QuestCommand::parse(&node.command) {
                out.push(command);
            }
        }
        if let Some(child) = &node.on_true {
            collect(child, out);
        }
        if let Some(child) = &node.on_false {
            collect(child, out);
        }
        if let Some(child) = &node.next {
            collect(child, out);
        }
    }
    collect(&root, &mut quest_commands);
    ApeFile {
        magic: 317,
        field1: -1,
        strings: Vec::new(),
        windows: Vec::new(),
        switches: vec![anox_ape::ApeSwitch {
            id: 20_001,
            root: Some(root),
            quest_commands,
        }],
        has_dialogue_section: false,
    }
}

#[test]
fn switch_interpreter_evaluates_conditions_and_string_assignments() {
    let add_quest = SwitchNode {
        cmd_type: SwitchCmdType::Extern,
        command: "add_quest \"Have Sock For Eddie\"".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: None,
    };
    let set_string = SwitchNode {
        cmd_type: SwitchCmdType::SetString,
        command: "sock_desc$=\"Stinky Sock\"".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: Some(Box::new(add_quest)),
    };
    let root = SwitchNode {
        cmd_type: SwitchCmdType::If,
        command: String::new(),
        params: Vec::new(),
        logic: Some(LogicExpr::Binary {
            op: LogicOp::Gt,
            left: Box::new(LogicExpr::FloatVar("INV_SOCK".to_string())),
            right: Box::new(LogicExpr::FloatConst(0.0)),
        }),
        on_true: Some(Box::new(set_string)),
        on_false: None,
        next: None,
    };
    let ape = switch_file(root);

    let mut state = ApeState::new();
    let skipped = ape.execute_switch(20_001, &mut state);
    assert!(skipped.effects.is_empty());
    assert!(!state.is_quest_active("Have Sock For Eddie"));

    state.set_float("@INV_SOCK", 1.0);
    let executed = ape.execute_switch(20_001, &mut state);
    assert_eq!(state.get_string("sock_desc$"), "Stinky Sock");
    assert!(state.is_quest_active("Have Sock For Eddie"));
    assert_eq!(executed.effects.len(), 1);
}

#[test]
fn is_quest_done_updates_the_named_gamevar() {
    let mut state = ApeState::new();
    state.apply_quest_command(&anox_ape::QuestCommand::AddQuest(
        "Doren Report Back".to_string(),
    ));
    state.apply_quest_command(&anox_ape::QuestCommand::CompleteQuest(
        "Doren Report Back".to_string(),
    ));
    state.apply_quest_command(&anox_ape::QuestCommand::IsQuestDone {
        quest: "Doren Report Back".to_string(),
        gamevar: "@quest".to_string(),
    });
    assert_eq!(state.get_float("quest"), 1.0);
    assert!(!state.is_quest_active("Doren Report Back"));
}

#[test]
fn close_window_emits_effect_but_does_not_skip_following_switch_nodes() {
    let add_quest = SwitchNode {
        cmd_type: SwitchCmdType::Extern,
        command: "add_quest \"Know Where Eddie Is\"".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: None,
    };
    let set_var = SwitchNode {
        cmd_type: SwitchCmdType::Set,
        command: "MET_CHARLIE".to_string(),
        params: Vec::new(),
        logic: Some(LogicExpr::FloatConst(1.0)),
        on_true: None,
        on_false: None,
        next: Some(Box::new(add_quest)),
    };
    let root = SwitchNode {
        cmd_type: SwitchCmdType::CloseWindow,
        command: String::new(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: Some(Box::new(set_var)),
    };
    let ape = switch_file(root);
    let mut state = ApeState::new();
    let result = ape.execute_switch(20_001, &mut state);
    assert!(result.closed);
    assert!(result.effects.contains(&anox_ape::ApeEffect::CloseWindow));
    assert_eq!(state.get_float("MET_CHARLIE"), 1.0);
    assert!(state.is_quest_active("Know Where Eddie Is"));
}

#[test]
fn map_transition_commands_follow_the_conditioned_compiled_branch() {
    let map_command = SwitchNode {
        cmd_type: SwitchCmdType::Console,
        command: "map doren".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: None,
    };
    let quest_command = SwitchNode {
        cmd_type: SwitchCmdType::Extern,
        command: "complete_quest \"Kill the Waugees\"".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: Some(Box::new(map_command)),
    };
    let root = SwitchNode {
        cmd_type: SwitchCmdType::If,
        command: String::new(),
        params: Vec::new(),
        logic: Some(LogicExpr::FloatVar("ALLOW_MAP".to_string())),
        on_true: Some(Box::new(quest_command)),
        on_false: None,
        next: None,
    };
    let ape = switch_file(root);
    let mut state = ApeState::new();
    assert!(ape
        .map_transition_quest_commands_with_state(&mut state)
        .is_empty());

    state.set_float("ALLOW_MAP", 1.0);
    assert_eq!(
        ape.map_transition_quest_commands_with_state(&mut state),
        vec![anox_ape::QuestCommand::CompleteQuest(
            "Kill the Waugees".to_string()
        )]
    );
    assert!(state.is_quest_done("Kill the Waugees"));
}

#[test]
fn only_linear_map_transition_scripts_are_map_entry_quest_events() {
    let mut data = Vec::new();
    data.extend_from_slice(&317u32.to_le_bytes());
    data.extend_from_slice(&(-1i32).to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&(-2i32).to_le_bytes());
    data.extend_from_slice(&10_001u32.to_le_bytes());
    push_switch_node(&mut data, 1, 0x0A, "complete_quest \"Kill the Waugees\"");
    push_switch_node(&mut data, 7, 0x0A, "add_quest \"Doren Report Back\"");
    push_switch_node(&mut data, 31, 0x06, "map doren");
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(b'E');
    data.extend_from_slice(&0u32.to_le_bytes());

    let ape = ApeFile::parse(&data).unwrap();
    assert!(!ape.has_dialogue_section);
    assert_eq!(
        ape.map_transition_quest_commands(),
        vec![
            anox_ape::QuestCommand::CompleteQuest("Kill the Waugees".to_string()),
            anox_ape::QuestCommand::AddQuest("Doren Report Back".to_string()),
        ]
    );

    let mut global = Vec::new();
    global.extend_from_slice(&317u32.to_le_bytes());
    global.extend_from_slice(&(-1i32).to_le_bytes());
    global.extend_from_slice(&0u32.to_le_bytes());
    global.extend_from_slice(&(-2i32).to_le_bytes());
    push_single_switch(&mut global, 10_001, "add_quest \"Fatima Stop\"");
    global.extend_from_slice(&0u32.to_le_bytes());
    assert!(ApeFile::parse(&global)
        .unwrap()
        .map_transition_quest_commands()
        .is_empty());
}

#[test]
fn retail_greattree_transition_quest_commands_are_explicit() {
    let Some(data) = fixture("greattree.ape") else {
        return;
    };
    let ape = ApeFile::parse(&data).unwrap();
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
    let Some(data) = fixture("zordos.ape") else {
        return;
    };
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
        let Some(data) = fixture(name) else { continue };
        let ape = ApeFile::parse(&data).unwrap();
        let covered: usize = ape.strings.iter().map(|s| 4 + s.text.len() + 1).sum();
        let frac = covered as f64 / data.len() as f64;
        assert!(
            frac > 0.2,
            "{name}: string coverage too low: {:.1}%",
            frac * 100.0
        );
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
    assert_eq!(
        entries[1].body,
        "Me. Digitized secretary. Still sarcastic in the afterlife."
    );

    // Windows-1252 accented characters from anox_credits.txt (0xE1='á', 0xF1='ñ')
    let credits = anox_ape::decode_gameflow_text(b"El Pu\xf1o / Jos\xe1\r\n");
    assert_eq!(credits, "El Puño / Josá\n");
}

#[test]
fn inventory_command_parses_real_retail_extern_syntax() {
    use anox_ape::InventoryCommand;

    assert_eq!(
        InventoryCommand::parse("addnew_to_inventory \"Baneslaught\""),
        Some(InventoryCommand::AddItem("Baneslaught".to_string()))
    );
    assert_eq!(
        InventoryCommand::parse("remove_from_inventory \"Art Piece 1\""),
        Some(InventoryCommand::RemoveItem("Art Piece 1".to_string()))
    );
    assert_eq!(
        InventoryCommand::parse("addnew_to_inventory MysDevice"),
        Some(InventoryCommand::AddItem("MysDevice".to_string())),
        "a handful of retail commands pass a bare (unquoted) item name"
    );
    assert_eq!(
        InventoryCommand::parse("is_in_inventory \"Atomic Debinder\" @weapon"),
        Some(InventoryCommand::IsInInventory {
            item: "Atomic Debinder".to_string(),
            gamevar: "@weapon".to_string()
        })
    );
    assert_eq!(
        InventoryCommand::parse("add_money 200"),
        Some(InventoryCommand::AddMoney(200))
    );
    assert_eq!(
        InventoryCommand::parse("remove_money 175"),
        Some(InventoryCommand::RemoveMoney(175))
    );
    assert_eq!(
        InventoryCommand::parse("check_money @funds"),
        Some(InventoryCommand::CheckMoney("@funds".to_string()))
    );

    // A few retail occurrences route the item name/amount through an
    // indirect gamevar token (`@dbgdb_name$`) rather than a literal - these
    // intentionally don't parse (see `InventoryCommand`'s docs).
    assert_eq!(
        InventoryCommand::parse("addnew_to_inventory @dbgdb_name$"),
        None
    );
    assert_eq!(InventoryCommand::parse("shop_add_object \"Bane\" 5"), None);
}

#[test]
fn switch_interpreter_applies_inventory_and_money_commands() {
    let check_money = SwitchNode {
        cmd_type: SwitchCmdType::Extern,
        command: "check_money @funds".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: None,
    };
    let remove_money = SwitchNode {
        cmd_type: SwitchCmdType::Extern,
        command: "remove_money 50".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: Some(Box::new(check_money)),
    };
    let add_item = SwitchNode {
        cmd_type: SwitchCmdType::Extern,
        command: "addnew_to_inventory \"Baneslaught\"".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: Some(Box::new(remove_money)),
    };
    let add_money = SwitchNode {
        cmd_type: SwitchCmdType::Extern,
        command: "add_money 200".to_string(),
        params: Vec::new(),
        logic: None,
        on_true: None,
        on_false: None,
        next: Some(Box::new(add_item)),
    };
    let ape = switch_file(add_money);
    let mut state = ApeState::new();
    let result = ape.execute_switch(20_001, &mut state);

    assert_eq!(state.money(), 150);
    assert_eq!(
        state.item_count("baneslaught"),
        1,
        "item lookup is case-insensitive"
    );
    assert_eq!(state.get_float("funds"), 150.0);
    assert_eq!(
        result.effects,
        vec![
            anox_ape::ApeEffect::Inventory(anox_ape::InventoryCommand::AddMoney(200)),
            anox_ape::ApeEffect::Inventory(anox_ape::InventoryCommand::AddItem(
                "Baneslaught".to_string()
            )),
            anox_ape::ApeEffect::Inventory(anox_ape::InventoryCommand::RemoveMoney(50)),
            anox_ape::ApeEffect::Inventory(anox_ape::InventoryCommand::CheckMoney(
                "@funds".to_string()
            )),
        ]
    );
}

#[test]
fn func_builtins_evaluate_math_and_engine_state() {
    let mut state = ApeState::new();
    state.set_float("tryX", 37.0);
    state.set_float("dx", -4.0);
    assert_eq!(state.get_float("func_div[$tryX$,16]"), 37.0 / 16.0);
    assert_eq!(state.get_float("func_mod[$tryX$,16]"), 5.0);
    assert_eq!(state.get_float("func_abs[@dx]"), 4.0);
    assert_eq!(state.get_float("func_trunc[$tryX$]"), 37.0);
    assert_eq!(state.get_float("func_ceil[37.2]"), 38.0);
    assert_eq!(state.get_float("func_sqrt[16]"), 4.0);
    assert_eq!(state.get_float("func_pow[2,10]"), 1024.0);
    assert!((state.get_float("func_dsin[90]") - 1.0).abs() < 1e-5);
    assert!((state.get_float("func_dcos[180]") + 1.0).abs() < 1e-5);

    state.engine.gametime_ms = 12_345.0;
    assert_eq!(state.get_float("func_mod[ func_gametime, 1000 ]"), 345.0);
    state.engine.mousex = 320.0;
    assert_eq!(state.get_float("func_mouseX"), 320.0);
    state.engine.party = vec!["boots".into(), "stiletto".into()];
    assert_eq!(state.get_float("func_charinparty[boots]"), 1.0);
    assert_eq!(state.get_float("func_charinparty[paco]"), 0.0);
    assert_eq!(state.get_float("func_charindexinparty[stiletto]"), 1.0);
    assert_eq!(state.get_float("func_charindexinparty[paco]"), -1.0);
    state.engine.cvars.insert("sensitivity".into(), 3.0);
    assert_eq!(state.get_float("func_cvar[sensitivity]"), 3.0);
    assert_eq!(state.get_float("func_cvar[missing_cvar]"), 0.0);

    state.set_string("numstr", "42.5");
    assert_eq!(state.get_float("func_atof[@numstr$]"), 42.5);

    // drand stays inside its inclusive range; frand inside [0,1).
    for _ in 0..64 {
        let v = state.get_float("func_drand[0,230]");
        assert!((0.0..=230.0).contains(&v), "drand out of range: {v}");
        let f = state.get_float("func_frand");
        assert!((0.0..1.0).contains(&f), "frand out of range: {f}");
    }
    // Unknown func_ names fall through to plain var lookup (0).
    assert_eq!(state.get_float("func_nosuchthing"), 0.0);
}

#[test]
fn substitute_vars_formats_image_path_counters() {
    let mut state = ApeState::new();
    state.set_float("tenThousands", 3.0);
    state.set_float("shipCounter", 7.0);
    state.set_string("mazeType", "2");
    assert_eq!(
        state.substitute_vars("pooper/num$tenThousands$.PCX"),
        "pooper/num3.PCX"
    );
    assert_eq!(
        state.substitute_vars("Bugaboo\\ship$shipCounter$.PCX"),
        "Bugaboo\\ship7.PCX"
    );
    assert_eq!(
        state.substitute_vars("pooper/maze$mazeType$.PCX"),
        "pooper/maze2.PCX"
    );
    assert_eq!(state.substitute_vars("plain/path.pcx"), "plain/path.pcx");
}
