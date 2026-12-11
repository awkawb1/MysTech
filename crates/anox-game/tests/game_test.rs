use std::path::PathBuf;

use anox_ape::{
    ApeFile, ApeState, ApeSwitch, ApeWindow, InventoryCommand, QuestCommand, SwitchCmdType,
    SwitchNode, WindowChoice,
};
use anox_bsp::BspFile;
use anox_game::{
    advance_ape_dialogue, apply_battle_rewards, changelevel_volumes, drop_to_floor, load_game,
    load_map_npcs, parse_doors, party_member_spec, pick_waypoints, save_game, solid_submodels,
    start_ape_dialogue, step_physics, swap_in_party_member, sync_ape_inventory_state,
    sync_ape_quest_state, sync_ape_state_from_inventory, sync_ape_state_from_quest_log,
    update_doors, BattleCombatant, LootRng, PartyInventory, QuestLog, SaveGame, PLAYER_MAXS,
    PLAYER_MINS, WALK_SPEED,
};
use anox_gdb::DropEntry;
use glam::Vec3;

fn zordos_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-bsp/tests/fixtures/zordos.bsp")
}

#[test]
fn party_inventory_swap_fifo_replaces_oldest_slot() {
    let mut inv = PartyInventory::default();
    assert_eq!(inv.active_party, ["BOOTS", "STILETTO", "GRUMPOS"]);

    // Already active -> no change
    assert!(!swap_in_party_member(&mut inv, "Stiletto"));
    assert_eq!(inv.active_party, ["BOOTS", "STILETTO", "GRUMPOS"]);

    // Swap in Rho -> Grumpos drops out, Rho takes front slot
    assert!(swap_in_party_member(&mut inv, "rho"));
    assert_eq!(inv.active_party, ["RHO", "BOOTS", "STILETTO"]);
    assert_eq!(party_member_spec("RHO").ctc_path, Some("rho\\rho.ctc"));
    assert_eq!(party_member_spec("PAL").ctc_path, None);
}

#[test]
fn battle_rewards_and_save_load_round_trip() {
    let mut inv = PartyInventory::default();
    swap_in_party_member(&mut inv, "RHO");
    inv.equipped_mystech = Some("FreezeCubist".to_string());

    let enemies = vec![BattleCombatant {
        name: "Gorian Drug Runner".to_string(),
        is_party: false,
        hp: 0,
        max_hp: 100,
        energy: 0,
        max_energy: 50,
        atb: 0.0,
        atb_speed: 0.25,
        melee_dmg: 15,
        range_dmg: 20,
        pos_uid: Some(4),
        origin: Vec3::ZERO,
        yaw_deg: 0.0,
        model_yaw_offset: 0.0,
        base_z_offset: 0.0,
        model_indices: Vec::new(),
        ai: None,
        hit_flash: 0.0,
        lunge_timer: 0.0,
        lunge_dir: Vec3::ZERO,
        battle_drop: vec![
            DropEntry::Money { min: 200, max: 400 },
            DropEntry::Item {
                name: "HealGrease Plus".to_string(),
                chance_pct: None,
                quantity: 2,
            },
        ],
    }];

    let mut rng = LootRng(0x1234_5678_9ABC_DEF0);
    let (credits, items) = apply_battle_rewards(&mut inv, &enemies, &mut rng);
    assert!((200..=400).contains(&credits));
    assert_eq!(inv.credits, credits);
    assert_eq!(inv.items.get("HealGrease Plus"), Some(&2));
    assert_eq!(items, vec!["2x HealGrease Plus"]);

    let mut quest_log = QuestLog::default();
    quest_log.apply_commands(&[
        QuestCommand::AddQuest("Kill the Waugees".to_string()),
        QuestCommand::CompleteQuest("Kill the Waugees".to_string()),
        QuestCommand::AddQuest("Doren Report Back".to_string()),
    ]);
    assert_eq!(quest_log.completed, vec!["Kill the Waugees"]);
    assert_eq!(quest_log.active, vec!["Doren Report Back"]);
    assert_eq!(quest_log.current.as_deref(), Some("Doren Report Back"));

    let mut ape_state = ApeState::new();
    sync_ape_state_from_inventory(&inv, &mut ape_state);
    sync_ape_state_from_quest_log(&quest_log, &mut ape_state);
    ape_state.set_float("INV_SOCK", 1.0);
    ape_state.set_string("sock_desc$", "Stinky Sock");
    ape_state.apply_inventory_command(&InventoryCommand::AddItem("Stinky Sock".to_string()));
    ape_state.apply_inventory_command(&InventoryCommand::AddMoney(125));
    sync_ape_inventory_state(&mut inv, &ape_state);
    assert_eq!(inv.items.get("Stinky Sock"), Some(&1));
    assert_eq!(inv.credits, credits + 125);

    let tmp_path = std::env::temp_dir().join("anox_game_test_save.txt");
    let tmp_str = tmp_path.to_string_lossy().to_string();
    let save = SaveGame {
        map_name: "zordos.bsp".to_string(),
        eye: Vec3::new(128.5, -64.25, 42.0),
        yaw: 1.25,
        pitch: -0.15,
        vertical_vel: 0.0,
        populate: true,
        inventory: inv.clone(),
        quest_log: quest_log.clone(),
        ape_state: ape_state.clone(),
    };
    save_game(&tmp_str, &save).expect("write test savegame");
    let loaded = load_game(&tmp_str).expect("load test savegame");
    let _ = std::fs::remove_file(&tmp_path);

    assert_eq!(loaded.map_name, "zordos.bsp");
    assert!((loaded.eye - save.eye).length() < 1e-4);
    assert!((loaded.yaw - save.yaw).abs() < 1e-4);
    assert!((loaded.pitch - save.pitch).abs() < 1e-4);
    assert!(loaded.populate);
    assert_eq!(loaded.inventory, inv);
    assert_eq!(loaded.quest_log, quest_log);
    assert_eq!(loaded.ape_state.get_float("inv_sock"), 1.0);
    assert_eq!(loaded.ape_state.get_string("sock_desc"), "Stinky Sock");
    assert!(loaded.ape_state.is_quest_done("Kill the Waugees"));
    assert!(loaded.ape_state.is_quest_active("Doren Report Back"));
    assert_eq!(loaded.ape_state.item_count("stinky sock"), 1);
    assert_eq!(loaded.ape_state.money(), credits + 125);
}

#[test]
fn interactive_ape_choice_updates_the_live_quest_log() {
    let add_quest = "add_quest \"Have Sock For Eddie\"".to_string();
    let ape = ApeFile {
        magic: 317,
        field1: -1,
        strings: Vec::new(),
        windows: vec![ApeWindow {
            id: 93_235,
            titles: Vec::new(),
            bodies: Vec::new(),
            xyprints: Vec::new(),
            cam: None,
            talk: None,
            start_console: None,
            finish_console: None,
            start_switch: None,
            think_switch: None,
            finish_switch: None,
            win_style: None,
            font_name: None,
            sound_name: None,
            flags: 0,
            rgbas: None,
            geometry: None,
            set_vars: Vec::new(),
            subwindows: Vec::new(),
            images: Vec::new(),
            choices: vec![WindowChoice {
                condition: None,
                text: "Ask about the sock".to_string(),
                params: Vec::new(),
                flow_id: 93_240,
            }],
            goto: None,
        }],
        switches: vec![ApeSwitch {
            id: 93_240,
            root: Some(SwitchNode {
                cmd_type: SwitchCmdType::Extern,
                command: add_quest.clone(),
                params: Vec::new(),
                logic: None,
                on_true: None,
                on_false: None,
                next: None,
            }),
            quest_commands: vec![QuestCommand::AddQuest("Have Sock For Eddie".to_string())],
        }],
        has_dialogue_section: true,
    };
    let mut ape_state = ApeState::new();
    let (session, _) = start_ape_dialogue(&ape, 0, None, &[93_235], &mut ape_state);
    let session = session.expect("APE dialogue should enter its matched window");
    assert_eq!(session.active.choices[0].text, "Ask about the sock");

    let (session, effects) = advance_ape_dialogue(&ape, session, true, &mut ape_state);
    assert!(
        session.is_none(),
        "the terminal switch should close the dialogue"
    );
    assert!(
        effects.contains(&anox_ape::ApeEffect::Quest(QuestCommand::AddQuest(
            "Have Sock For Eddie".to_string()
        )))
    );
    let mut quest_log = QuestLog::default();
    sync_ape_quest_state(&mut quest_log, &mut ape_state);
    assert_eq!(quest_log.current.as_deref(), Some("Have Sock For Eddie"));
    assert_eq!(quest_log.active, vec!["Have Sock For Eddie"]);
}

#[test]
fn retail_zordos_dialogue_follows_window_and_choice_flows() {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-ape/tests/fixtures/zordos.ape");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("skipping: fixture {} not present", path.display());
        return;
    };
    let ape = ApeFile::parse(&bytes).expect("parse retail zordos.ape fixture");
    let bsp_bytes = std::fs::read(zordos_fixture()).expect("read zordos.bsp fixture");
    let bsp = BspFile::parse(&bsp_bytes).expect("parse zordos.bsp fixture");
    let npcs = load_map_npcs("zordos.bsp", &bsp, Some(&ape));
    let zordo = npcs
        .iter()
        .find(|npc| npc.display_name.eq_ignore_ascii_case("zordo"))
        .expect("match zordos BSP entity to its APE dialogue windows");
    assert_eq!(zordo.dialogue_entry, Some(60_101));
    assert_eq!(zordo.dialogue_windows.first(), Some(&60_101));

    let mut state = ApeState::new();
    let (session, _) = start_ape_dialogue(
        &ape,
        0,
        zordo.dialogue_entry,
        &zordo.dialogue_windows,
        &mut state,
    );
    let session = session.expect("enter Zordo's opening window");
    assert!(session.active.text.contains("Gun Palace"));

    let (session, _) = advance_ape_dialogue(&ape, session, false, &mut state);
    let session = session.expect("opening window should route to the shop question");
    assert_eq!(session.active.window_id, 60_102);
    assert_eq!(session.active.choices.len(), 2);

    let (session, effects) = advance_ape_dialogue(&ape, session, true, &mut state);
    assert!(
        session.is_none(),
        "the shop switch should close the dialogue window"
    );
    assert!(effects.contains(&anox_ape::ApeEffect::Extern(
        "shop_start 6:0110".to_string()
    )));
}

#[test]
fn walking_physics_and_doors_on_zordos_fixture() {
    let Ok(raw) = std::fs::read(zordos_fixture()) else {
        eprintln!("skipping: zordos.bsp fixture not present");
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");
    let solids = solid_submodels(&bsp);
    let mut doors = parse_doors(&bsp);
    let changelevels = changelevel_volumes(&bsp);
    assert!(
        !changelevels.is_empty(),
        "zordos.bsp should have a trigger_changelevel"
    );

    let waypoints = pick_waypoints(&bsp, 2);
    assert!(!waypoints.is_empty());
    let start_eye = drop_to_floor(
        &bsp,
        &solids,
        &doors,
        waypoints[0] + Vec3::new(0.0, 0.0, 40.0),
    );
    update_doors(&mut doors, start_eye, PLAYER_MINS, PLAYER_MAXS, 0.05);

    let (next_eye, _vz, grounded) = step_physics(
        &bsp,
        &solids,
        &doors,
        start_eye,
        0.0,
        Vec3::new(WALK_SPEED, 0.0, 0.0),
        false,
        0.05,
    );
    assert!(next_eye.is_finite());
    assert!(
        grounded,
        "player dropped onto floor should remain grounded on step"
    );
}
