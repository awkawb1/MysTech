use std::path::PathBuf;

use anox_battle::{AiItem, AiScript, BattleEncounter, BattleError};

fn fixture(name: &str) -> Option<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(path).ok()
}

#[test]
fn parses_bed_encounter_with_inline_brace_quirk_and_weighted_spawns() {
    let raw = br#"
// START OF BATTLE FILE{
"classname" "info_battle_manager"
"origin" "100 200 300"
"angles" "0 90 0"
"uid" "1"
"camidlespeed" "-11.00"
"camyaw" "15.00"
}

{
"classname" "info_battle_posp"
"origin" "10 20 30"
"angles" "0 0 0"
"uid" "2"
"message" "start1"
"areaname" "arena_a"
"alisttext" "|3*no|4*20000:101"
}

{
"classname" "info_battle_posp"
"origin" "40 20 30"
"angles" "0 0 0"
"uid" "3"
"alisttext" "|2*no"
}

{
"classname" "*Head Detta Goon,5;Detta Goon,3"
"origin" "80 20 30"
"angles" "0 180 0"
"uid" "4"
"targetname" "monster1"
}
"#;

    let enc = BattleEncounter::parse(raw).expect("parse synthetic .bed");
    let mgr = enc.manager.as_ref().expect("manager");
    assert_eq!(mgr.uid, Some(1));
    assert_eq!(mgr.origin, [100.0, 200.0, 300.0]);
    assert!((mgr.cam_idle_speed - (-11.0)).abs() < 1e-4);

    assert_eq!(enc.positions.len(), 2);
    assert_eq!(enc.start_positions().count(), 1);
    let p2 = enc.position_by_uid(2).expect("uid 2");
    assert_eq!(p2.adjacency.len(), 2);
    assert_eq!(p2.adjacency[0].target_uid, 3);
    assert_eq!(p2.adjacency[0].sequence, None);
    assert_eq!(p2.adjacency[1].target_uid, 4);
    assert_eq!(p2.adjacency[1].sequence.as_deref(), Some("20000:101"));
    assert_eq!(enc.neighbors(2).len(), 2);

    assert_eq!(enc.spawns.len(), 1);
    assert_eq!(
        enc.spawns[0].weighted_choices(),
        vec![("Head Detta Goon", 5), ("Detta Goon", 3)]
    );
}

#[test]
fn parses_nested_ai_rules_weighted_actions_and_windows_1252() {
    let mut raw = Vec::new();
    raw.extend_from_slice(b"# Boss AI ");
    raw.push(0x92); // Windows-1252 smart apostrophe in comment
    raw.extend_from_slice(
        b"s script\r\n\
gamevar:@stage = 2, sl.hp < 50%\r\n\
{\r\n\
  gamevar:@spawn = 1\r\n\
  {\r\n\
    (spawn \"Krapotron Brutalbot\" 160 summon_left)\r\n\
    (again)\r\n\
  }\r\n\
  default\r\n\
  {\r\n\
    4: (beat ae)\r\n\
    1: (range nelohp \"BossSpecial\")\r\n\
  }\r\n\
}\r\n\
default\r\n\
{\r\n\
  (attack ne)\r\n\
}\r\n",
    );

    let ai = AiScript::parse(&raw).expect("parse synthetic AI script");
    assert_eq!(ai.rules.len(), 2);
    assert_eq!(
        ai.rules[0].conditions,
        vec!["gamevar:@stage = 2", "sl.hp < 50%"]
    );
    assert!(!ai.rules[0].is_default);
    assert_eq!(ai.rules[0].body.len(), 2);
    assert!(matches!(ai.rules[0].body[0], AiItem::Rule(_)));
    assert!(ai.rules[1].is_default);

    let actions = ai.all_actions();
    assert_eq!(actions.len(), 5);
    assert_eq!(actions[0].verb, "spawn");
    assert_eq!(
        actions[0].args,
        vec!["Krapotron Brutalbot", "160", "summon_left"]
    );
    assert_eq!(actions[2].weight, Some(4));
    assert_eq!(actions[2].verb, "beat");
    assert_eq!(actions[3].weight, Some(1));
    assert_eq!(actions[3].args, vec!["nelohp", "BossSpecial"]);

    assert!(matches!(
        AiScript::parse(b"default\n{\n  (pass)\n"),
        Err(BattleError::UnclosedBlock { .. })
    ));
}

#[test]
fn optional_retail_fixtures_parse_cleanly() {
    if let Some(bytes) = fixture("basement1.bed") {
        let enc = BattleEncounter::parse(&bytes).expect("parse basement1.bed");
        assert!(!enc.positions.is_empty());
        assert!(enc.start_positions().count() >= 1);
    }
    if let Some(bytes) = fixture("bricksc0.bed") {
        let enc = BattleEncounter::parse(&bytes).expect("parse bricksc0.bed (inline brace quirk)");
        assert!(enc.manager.is_some());
    }
    if let Some(bytes) = fixture("rictus.txt") {
        let ai = AiScript::parse(&bytes).expect("parse rictus.txt");
        assert_eq!(ai.rules.len(), 5);
        assert!(ai.all_actions().len() >= 25);
    }
    if let Some(bytes) = fixture("hive_queen.txt") {
        let ai = AiScript::parse(&bytes).expect("parse hive_queen.txt (0x92 Windows-1252)");
        assert!(!ai.rules.is_empty());
    }
}
