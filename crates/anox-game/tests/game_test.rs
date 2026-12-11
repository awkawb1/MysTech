use std::path::PathBuf;

use anox_ape::{
    ApeFile, ApeState, ApeSwitch, ApeWindow, InventoryCommand, QuestCommand, SwitchCmdType,
    SwitchNode, WindowChoice,
};
use anox_bsp::BspFile;
use anox_game::{
    advance_ape_dialogue, apply_battle_rewards, apply_party_ape_action, changelevel_volumes,
    classify_ape_effects, drop_to_floor, load_game, load_map_npcs, parse_doors, party_member_spec,
    pick_waypoints, process_ape_effects, resolve_battlestart_bed, save_game, shop_buy_selected,
    shop_rows, shop_sell_selected, solid_submodels, split_ape_command, start_ape_dialogue,
    step_physics, swap_in_party_member, sync_ape_inventory_state, sync_ape_quest_state,
    sync_ape_state_from_inventory, sync_ape_state_from_quest_log, update_doors, ApeEffectRuntime,
    ApeEngineAction, BattleCombatant, LootRng, PartyInventory, QuestLog, SaveGame, ShopCatalogItem,
    ShopMode, PLAYER_MAXS, PLAYER_MINS, WALK_SPEED,
};
use anox_sound::AudioOutput;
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
fn ape_command_splitting_honors_quoted_arguments() {
    let (verb, args) = split_ape_command("shop_add_object \"Vistin ThreeBeam\" 100");
    assert_eq!(verb, "shop_add_object");
    assert_eq!(args, vec!["Vistin ThreeBeam".to_string(), "100".to_string()]);

    let (verb, args) = split_ape_command("set_party_leader boots");
    assert_eq!(verb, "set_party_leader");
    assert_eq!(args, vec!["boots".to_string()]);

    let (verb, args) = split_ape_command("playlevelmusic \"mp3/bricks/bricksjazzyfinal.mp3\"");
    assert_eq!(verb, "playlevelmusic");
    assert_eq!(args, vec!["mp3/bricks/bricksjazzyfinal.mp3".to_string()]);
}

#[test]
fn ape_effects_classify_into_engine_actions() {
    use anox_ape::ApeEffect;

    let actions = classify_ape_effects(&[
        ApeEffect::Extern("shop_create \"Zordo's Gun Palace\"".to_string()),
        ApeEffect::Extern("shop_add_object \"HealGrease\" 100".to_string()),
        ApeEffect::Extern("shop_start 6:0110".to_string()),
        ApeEffect::Extern("shop_start sell".to_string()),
        ApeEffect::Extern("playsound player/pal_hurt.wav".to_string()),
        ApeEffect::Extern("chainscripts bricksb_elev_4a bricksb_elev_3b_down".to_string()),
        ApeEffect::Extern("add_npc_to_party pal".to_string()),
        ApeEffect::Extern("some_future_verb with args".to_string()),
        ApeEffect::Console("map whitecaves-a fromwhitendon".to_string()),
        ApeEffect::Console("battlestart 0 ambush;invoke 12:3020".to_string()),
        ApeEffect::Target("backdoor".to_string()),
        ApeEffect::PlayScene("ballotine_factoryintro".to_string()),
        ApeEffect::LoopAmbient("ambi_bricksb".to_string()),
        // Already applied to ApeState by the interpreter: no engine action.
        ApeEffect::Quest(QuestCommand::AddQuest("Have Sock For Eddie".to_string())),
        ApeEffect::CloseWindow,
    ]);
    assert!(actions.contains(&ApeEngineAction::ShopCreate { name: "Zordo's Gun Palace".to_string() }));
    assert!(actions.contains(&ApeEngineAction::ShopAddObject { name: "HealGrease".to_string(), quantity: 100 }));
    assert!(actions.contains(&ApeEngineAction::OpenShop { return_flow: Some(60_110), sell_only: false }));
    assert!(actions.contains(&ApeEngineAction::OpenShop { return_flow: None, sell_only: true }));
    assert!(actions.contains(&ApeEngineAction::PlaySound { path: "player/pal_hurt.wav".to_string() }));
    assert!(actions.contains(&ApeEngineAction::ChainScripts {
        scripts: vec!["bricksb_elev_4a".to_string(), "bricksb_elev_3b_down".to_string()],
    }));
    assert!(actions.contains(&ApeEngineAction::AddNpcToParty { name: "pal".to_string() }));
    assert!(actions.contains(&ApeEngineAction::Ignored { verb: "some_future_verb".to_string() }));
    assert!(actions.contains(&ApeEngineAction::ChangeMap {
        map: "whitecaves-a".to_string(),
        spawn_target: Some("fromwhitendon".to_string()),
    }));
    assert!(actions.contains(&ApeEngineAction::StartBattle { number: 0 }));
    assert!(actions.contains(&ApeEngineAction::Ignored { verb: "invoke".to_string() }));
    assert!(actions.contains(&ApeEngineAction::FireTarget { name: "backdoor".to_string() }));
    assert!(actions.contains(&ApeEngineAction::PlayCine { script: "ballotine_factoryintro".to_string() }));
    assert!(actions.contains(&ApeEngineAction::LoopAmbient { script: "ambi_bricksb".to_string() }));
}

#[test]
fn retail_zordos_shop_switch_builds_shop_and_trades() {
    let ape_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-ape/tests/fixtures/zordos.ape");
    let Ok(bytes) = std::fs::read(&ape_path) else {
        eprintln!("skipping: fixture {} not present", ape_path.display());
        return;
    };
    let ape = ApeFile::parse(&bytes).expect("parse retail zordos.ape fixture");
    let bsp = BspFile::parse(&std::fs::read(zordos_fixture()).expect("read zordos.bsp fixture"))
        .expect("parse zordos.bsp fixture");
    let mut doors = parse_doors(&bsp);

    // Synthetic catalog with HealGrease's real prices (buy 12, no sell_value).
    let mut catalog = std::collections::HashMap::new();
    catalog.insert(
        "healgrease".to_string(),
        ShopCatalogItem {
            name: "HealGrease".to_string(),
            object_type: "item".to_string(),
            buy_value: 12,
            sell_value: None,
            desc: "Heals user 100 HP.".to_string(),
            is_mystech_attack: false,
        },
    );

    let mut state = ApeState::new();
    let result = ape.execute_switch(60_105, &mut state);
    let mut runtime = ApeEffectRuntime::default();
    let mut inventory = PartyInventory { credits: 500, ..Default::default() };
    let audio = AudioOutput::start(false);
    process_ape_effects(
        &result.effects,
        &mut runtime,
        &bsp,
        &mut doors,
        &mut inventory,
        &catalog,
        &audio,
        ".",
        None,
    );

    let shop = runtime.shops.active_shop().expect("switch 60105 activates Zordo's Gun Palace");
    assert_eq!(shop.name, "Zordo's Gun Palace");
    assert!(shop.stock.iter().any(|e| e.name.eq_ignore_ascii_case("HealGrease") && e.quantity == 100));
    assert_eq!(shop.picture.as_deref(), Some("zordo.png"));
    assert_eq!(shop.slogan, "Fine fares at fair prices");
    let session = runtime.shop_session.as_ref().expect("shop_start opens the session");
    assert_eq!(session.return_flow, Some(60_110));
    assert_eq!(session.mode, ShopMode::Buy);

    let heal_idx = shop_rows(session, &runtime.shops, &catalog, &inventory)
        .iter()
        .position(|r| r.name.eq_ignore_ascii_case("HealGrease"))
        .expect("HealGrease in stock rows");

    let session = runtime.shop_session.as_mut().unwrap();
    session.selected = heal_idx;
    let message = shop_buy_selected(session, &mut runtime.shops, &catalog, &mut inventory);
    assert!(message.contains("Bought HealGrease for 12 credits"), "{message}");
    assert_eq!(inventory.credits, 488);
    assert_eq!(inventory.items.get("HealGrease"), Some(&1));

    let session = runtime.shop_session.as_mut().unwrap();
    session.mode = ShopMode::Sell;
    session.selected = 0;
    let message = shop_sell_selected(session, &catalog, &mut inventory);
    assert!(message.contains("Sold HealGrease for 6 credits"), "{message}");
    assert_eq!(inventory.credits, 494, "half-buy sell fallback (no retail sell_value)");
    assert!(!inventory.items.contains_key("HealGrease"));
}

#[test]
fn battlestart_number_resolves_by_bed_suffix_then_modulo() {
    let encounters: Vec<String> = [
        "basement\\basement1\\basement1.bed",
        "basement\\basement10\\basement10.bed",
        "basement\\basement2\\basement2.bed",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(
        resolve_battlestart_bed(&encounters, 10).as_deref(),
        Some("basement\\basement10\\basement10.bed"),
        "filename suffix wins over list position"
    );
    assert_eq!(
        resolve_battlestart_bed(&encounters, 2).as_deref(),
        Some("basement\\basement2\\basement2.bed")
    );
    assert_eq!(
        resolve_battlestart_bed(&encounters, 7).as_deref(),
        Some(encounters[7 % 3].as_str()),
        "unmatched numbers fall back to modulo index (documented choice)"
    );
    assert_eq!(resolve_battlestart_bed(&[], 1), None);
}

#[test]
fn ape_party_verbs_mutate_active_party() {
    let mut inv = PartyInventory::default();
    assert!(apply_party_ape_action(
        &mut inv,
        &ApeEngineAction::AddNpcToParty { name: "pal".to_string() },
    ));
    assert_eq!(inv.active_party, ["PAL", "BOOTS", "STILETTO"]);

    assert!(apply_party_ape_action(
        &mut inv,
        &ApeEngineAction::SetPartyLeader { name: "stiletto".to_string() },
    ));
    assert_eq!(inv.active_party, ["STILETTO", "PAL", "BOOTS"]);

    assert!(apply_party_ape_action(
        &mut inv,
        &ApeEngineAction::RemoveNpcFromParty { name: "Pal".to_string() },
    ));
    assert!(!inv.active_party.iter().any(|p| p.eq_ignore_ascii_case("pal")));
    assert_eq!(inv.active_party.len(), 3, "fixed 3-slot party backfills (documented)");

    assert!(!apply_party_ape_action(
        &mut inv,
        &ApeEngineAction::AddNpcToParty { name: "zordo".to_string() },
    ));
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
