//! Drives the real `bricksd.bsp` Balls/Boots dialogue path through the APE
//! interpreter and verifies its quest/gamevar save round-trip.
//!
//! Usage: cargo run -p anox-game --release --example validate_ape_dialogue -- /path/to/anoxdata

use std::env;

use anox_adat::AdatArchive;
use anox_bsp::BspFile;
use anox_game::{
    advance_ape_dialogue, ape_for_map, load_game, load_map_npcs, save_game, start_ape_dialogue,
    sync_ape_inventory_state, sync_ape_quest_state, sync_ape_state_from_inventory, PartyInventory,
    QuestLog, SaveGame,
};
use glam::Vec3;

fn main() {
    let data_dir = env::args()
        .nth(1)
        .expect("usage: validate_ape_dialogue <anoxdata>");
    let mut maps = AdatArchive::open(format!("{data_dir}/MAPS.dat")).expect("open MAPS.dat");

    // The retail Tours handoff switch writes MET_CHARLIE after its game-owned
    // briefcase/handoff preconditions are met. Seed those input flags, execute
    // the real switch, then carry its state into the later bricksd conversation.
    let tours_ape = ape_for_map(&data_dir, "tours").expect("load tours.ape");
    let mut state = anox_ape::ApeState::new();
    let mut inventory = PartyInventory::default();
    let mut quest_log = QuestLog::default();
    sync_ape_state_from_inventory(&inventory, &mut state);
    state.set_float("briefcase_follow_mode", 1.0);
    state.set_float("handoff", 1.0);
    let tours_result = tours_ape.execute_switch(182_001, &mut state);
    assert_eq!(state.get_float("MET_CHARLIE"), 1.0);
    assert!(tours_result.effects.iter().any(|effect| matches!(
        effect,
        anox_ape::ApeEffect::Quest(anox_ape::QuestCommand::AddQuest(name))
            if name == "Know Where Eddie Is"
    )));
    sync_ape_quest_state(&mut quest_log, &mut state);
    sync_ape_inventory_state(&mut inventory, &state);

    let bytes = maps.extract("bricksd.bsp").expect("extract bricksd.bsp");
    let bsp = BspFile::parse(&bytes).expect("parse bricksd.bsp");
    let ape = ape_for_map(&data_dir, "bricksd").expect("load bricksd.ape");
    let npcs = load_map_npcs("bricksd.bsp", &bsp, Some(&ape));
    let (npc_index, npc) = npcs
        .iter()
        .enumerate()
        .find(|(_, npc)| npc.classname.eq_ignore_ascii_case("npc_limp"))
        .expect("find retail npc_limp / Balls entity");
    assert_eq!(npc.dialogue_entry, Some(93_201));

    let (mut session, _) = start_ape_dialogue(
        &ape,
        npc_index,
        npc.dialogue_entry,
        &npc.dialogue_windows,
        &mut state,
    );
    assert_eq!(session.as_ref().map(|s| s.active.window_id), Some(93_235));
    println!("tours switch 182001 set MET_CHARLIE; npc_limp sequence starts Boots window 93235");
    for step in 0..16 {
        if state.is_quest_active("Have Sock For Eddie") {
            break;
        }
        let mut active = session.take().expect("dialogue flow should remain active");
        println!(
            "step {step}: entering window {} choices={:?} goto={:?}",
            active.active.window_id,
            active
                .active
                .choices
                .iter()
                .map(|c| (&c.text, c.flow_id))
                .collect::<Vec<_>>(),
            active.active.goto_flow
        );
        if !active.active.choices.is_empty() {
            active.selected_choice = 0;
        }
        let select = !active.active.choices.is_empty();
        let (next, effects) = advance_ape_dialogue(&ape, active, select, &mut state);
        sync_ape_quest_state(&mut quest_log, &mut state);
        sync_ape_inventory_state(&mut inventory, &state);
        println!(
            "step {step}: effects={effects:?}, next={:?}, active={:?}, completed={:?}",
            next.as_ref().map(|s| s.active.window_id),
            quest_log.active,
            quest_log.completed
        );
        session = next;
    }

    assert!(state.is_quest_done("Know About Sock"));
    assert!(state.is_quest_active("Have Sock For Eddie"));
    assert_eq!(state.get_float("INV_SOCK"), 1.0);
    assert!(quest_log.active.iter().any(|q| q == "Have Sock For Eddie"));
    assert_eq!(inventory.items.get("Stinky Sock"), Some(&1));

    let path = env::temp_dir().join("anox_ape_dialogue_validation_save.txt");
    let path = path.to_string_lossy().to_string();
    let save = SaveGame {
        seen_intros: Default::default(),
        map_name: "bricksd.bsp".to_string(),
        eye: Vec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        vertical_vel: 0.0,
        populate: true,
        inventory,
        quest_log,
        ape_state: state,
    };
    save_game(&path, &save).expect("save APE quest state");
    let loaded = load_game(&path).expect("reload APE quest state");
    let _ = std::fs::remove_file(&path);

    assert!(loaded.ape_state.is_quest_done("Know About Sock"));
    assert!(loaded.ape_state.is_quest_active("Have Sock For Eddie"));
    assert_eq!(loaded.ape_state.get_float("INV_SOCK"), 1.0);
    assert_eq!(loaded.ape_state.item_count("Stinky Sock"), 1);
    assert_eq!(loaded.inventory.items.get("Stinky Sock"), Some(&1));
    assert!(loaded
        .quest_log
        .active
        .iter()
        .any(|q| q == "Have Sock For Eddie"));
    println!("validated Tours -> npc_limp sequence -> bricksd.ape quest flow and save/load");
}
