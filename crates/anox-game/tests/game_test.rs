use std::path::PathBuf;

use anox_ape::QuestCommand;
use anox_bsp::BspFile;
use anox_game::{
    apply_battle_rewards, changelevel_volumes, drop_to_floor, load_game, parse_doors, party_member_spec,
    pick_waypoints, save_game, solid_submodels, step_physics, swap_in_party_member, update_doors, BattleCombatant,
    LootRng, PartyInventory, QuestLog, SaveGame, PLAYER_MAXS, PLAYER_MINS, WALK_SPEED,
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
            DropEntry::Item { name: "HealGrease Plus".to_string(), chance_pct: None, quantity: 2 },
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
    assert_eq!(quest_log.current.as_deref(), Some("Doren Report Back"));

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
    assert!(!changelevels.is_empty(), "zordos.bsp should have a trigger_changelevel");

    let waypoints = pick_waypoints(&bsp, 2);
    assert!(!waypoints.is_empty());
    let start_eye = drop_to_floor(&bsp, &solids, &doors, waypoints[0] + Vec3::new(0.0, 0.0, 40.0));
    update_doors(&mut doors, start_eye, PLAYER_MINS, PLAYER_MAXS, 0.05);

    let (next_eye, _vz, grounded) =
        step_physics(&bsp, &solids, &doors, start_eye, 0.0, Vec3::new(WALK_SPEED, 0.0, 0.0), false, 0.05);
    assert!(next_eye.is_finite());
    assert!(grounded, "player dropped onto floor should remain grounded on step");
}
