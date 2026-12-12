use std::collections::HashMap;
use std::path::PathBuf;

use anox_ape::{
    ApeFile, ApeState, ApeSwitch, ApeWindow, InventoryCommand, QuestCommand, SwitchCmdType,
    SwitchNode, WindowChoice,
};
use anox_bsp::BspFile;
use anox_game::{
    advance_ape_dialogue, advance_ape_dialogue_multi, apply_battle_rewards, apply_party_ape_action,
    battle_force_victory, battle_grid_particles, changelevel_volumes, clamp_yaw_degrees,
    classify_ape_effects, craft_mystech, drop_to_floor, fire_train, follower_pose, load_game,
    load_map_npcs, mario_orbit_frame, parse_doors, party_member_spec, photo_crosshair,
    photo_in_frame, photo_target_origin, pick_waypoints, process_ape_effects,
    rearm_monster_triggers, resolve_battlestart_bed, resolve_equipped_weapons,
    resolve_music_segment_clip, save_game, save_tga_rgb24, shop_buy_selected, shop_rows,
    shop_sell_selected, solid_submodels, split_ape_command, standing_on_train, start_ape_dialogue,
    start_ape_dialogue_multi, step_physics, swap_in_party_member, sync_ape_inventory_state,
    sync_ape_quest_state, sync_ape_state_from_inventory, sync_ape_state_from_quest_log,
    update_doors, update_trains, ApeEffectRuntime, ApeEngineAction, BattleCombatant,
    CraftedMystech, DrawnPic, ElementorHostDefinition, FatimaEntry, FatimaMenuData, LootRng,
    MystechCraftError, MystechIngredient, MystechRecipe, PartyInventory, PhotoTarget,
    PhotoTargetKind, PlayerBox, QuestLog, SaveGame, ShopCatalogItem, ShopMode, TrainState,
    TrainStop, PLAYER_MAXS, PLAYER_MINS, WALK_SPEED,
};
use anox_gdb::{DropEntry, HexColor, HexNodeReq, MystechElement};
use anox_sound::AudioOutput;
use glam::Vec3;

fn zordos_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-bsp/tests/fixtures/zordos.bsp")
}

fn synthetic_wav_16bit(frames: usize) -> Vec<u8> {
    let pcm = vec![0x20u8; frames * 2];
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + pcm.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&44_100u32.to_le_bytes());
    wav.extend_from_slice(&88_200u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    wav.extend_from_slice(&pcm);
    wav
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("anox-{label}-{}-{nonce}", std::process::id()))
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
    inv.items.insert("Elementor Host".to_string(), 1);
    inv.active_elementor_host = Some("Elementor Host".to_string());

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
        seen_intros: ["bricksd_intro.s".to_string(), "zordos_intro.s".to_string()]
            .into_iter()
            .collect(),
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
    assert_eq!(
        loaded.seen_intros, save.seen_intros,
        "seen intros round-trip"
    );
    assert!((loaded.eye - save.eye).length() < 1e-4);
    assert!((loaded.yaw - save.yaw).abs() < 1e-4);
    assert!((loaded.pitch - save.pitch).abs() < 1e-4);
    assert!(loaded.populate);
    assert_eq!(loaded.inventory, inv);
    assert_eq!(
        loaded.inventory.active_elementor_host.as_deref(),
        Some("Elementor Host")
    );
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
    let Ok(bsp_bytes) = std::fs::read(zordos_fixture()) else {
        return;
    };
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
    assert_eq!(
        args,
        vec!["Vistin ThreeBeam".to_string(), "100".to_string()]
    );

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
    assert!(actions.contains(&ApeEngineAction::ShopCreate {
        name: "Zordo's Gun Palace".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::ShopAddObject {
        name: "HealGrease".to_string(),
        quantity: 100
    }));
    assert!(actions.contains(&ApeEngineAction::OpenShop {
        return_flow: Some(60_110),
        sell_only: false
    }));
    assert!(actions.contains(&ApeEngineAction::OpenShop {
        return_flow: None,
        sell_only: true
    }));
    assert!(actions.contains(&ApeEngineAction::PlaySound {
        path: "player/pal_hurt.wav".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::ChainScripts {
        scripts: vec![
            "bricksb_elev_4a".to_string(),
            "bricksb_elev_3b_down".to_string()
        ],
    }));
    assert!(actions.contains(&ApeEngineAction::AddNpcToParty {
        name: "pal".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::Ignored {
        verb: "some_future_verb".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::ChangeMap {
        map: "whitecaves-a".to_string(),
        spawn_target: Some("fromwhitendon".to_string()),
    }));
    assert!(actions.contains(&ApeEngineAction::StartBattle { number: 0 }));
    // `invoke` executes natively now (queued for the dialogue session);
    // see tests/console_test.rs for the full console-verb coverage.
    assert!(actions.contains(&ApeEngineAction::Invoke {
        flow: "12:3020".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::FireTarget {
        name: "backdoor".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::PlayCine {
        script: "ballotine_factoryintro".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::LoopAmbient {
        script: "ambi_bricksb".to_string()
    }));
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
    let Ok(raw) = std::fs::read(zordos_fixture()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp fixture");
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
            damage: None,
            usable_by: None,
        },
    );

    let mut state = ApeState::new();
    let result = ape.execute_switch(60_105, &mut state);
    let mut runtime = ApeEffectRuntime::default();
    let mut inventory = PartyInventory {
        credits: 500,
        ..Default::default()
    };
    let audio = AudioOutput::start(false);
    let mut trains: Vec<anox_game::TrainState> = Vec::new();
    process_ape_effects(
        &result.effects,
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        ".",
        None,
        &mut state,
    );

    let shop = runtime
        .shops
        .active_shop()
        .expect("switch 60105 activates Zordo's Gun Palace");
    assert_eq!(shop.name, "Zordo's Gun Palace");
    assert!(shop
        .stock
        .iter()
        .any(|e| e.name.eq_ignore_ascii_case("HealGrease") && e.quantity == 100));
    assert_eq!(shop.picture.as_deref(), Some("zordo.png"));
    assert_eq!(shop.slogan, "Fine fares at fair prices");
    let session = runtime
        .shop_session
        .as_ref()
        .expect("shop_start opens the session");
    assert_eq!(session.return_flow, Some(60_110));
    assert_eq!(session.mode, ShopMode::Buy);

    let heal_idx = shop_rows(session, &runtime.shops, &catalog, &inventory)
        .iter()
        .position(|r| r.name.eq_ignore_ascii_case("HealGrease"))
        .expect("HealGrease in stock rows");

    let session = runtime.shop_session.as_mut().unwrap();
    session.selected = heal_idx;
    let message = shop_buy_selected(session, &mut runtime.shops, &catalog, &mut inventory);
    assert!(
        message.contains("Bought HealGrease for 12 credits"),
        "{message}"
    );
    assert_eq!(inventory.credits, 488);
    assert_eq!(inventory.items.get("HealGrease"), Some(&1));

    let session = runtime.shop_session.as_mut().unwrap();
    session.mode = ShopMode::Sell;
    session.selected = 0;
    let message = shop_sell_selected(session, &catalog, &mut inventory);
    assert!(
        message.contains("Sold HealGrease for 6 credits"),
        "{message}"
    );
    assert_eq!(
        inventory.credits, 494,
        "half-buy sell fallback (no retail sell_value)"
    );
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
        &ApeEngineAction::AddNpcToParty {
            name: "pal".to_string()
        },
    ));
    assert_eq!(inv.active_party, ["PAL", "BOOTS", "STILETTO"]);

    assert!(apply_party_ape_action(
        &mut inv,
        &ApeEngineAction::SetPartyLeader {
            name: "stiletto".to_string()
        },
    ));
    assert_eq!(inv.active_party, ["STILETTO", "PAL", "BOOTS"]);

    assert!(apply_party_ape_action(
        &mut inv,
        &ApeEngineAction::RemoveNpcFromParty {
            name: "Pal".to_string()
        },
    ));
    assert!(!inv
        .active_party
        .iter()
        .any(|p| p.eq_ignore_ascii_case("pal")));
    assert_eq!(
        inv.active_party.len(),
        3,
        "fixed 3-slot party backfills (documented)"
    );

    assert!(!apply_party_ape_action(
        &mut inv,
        &ApeEngineAction::AddNpcToParty {
            name: "zordo".to_string()
        },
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
        &PlayerBox::DEFAULT,
        waypoints[0] + Vec3::new(0.0, 0.0, 40.0),
    );
    update_doors(&mut doors, start_eye, PLAYER_MINS, PLAYER_MAXS, 0.05);

    let (next_eye, _vz, grounded) = step_physics(
        &bsp,
        &solids,
        &doors,
        &PlayerBox::DEFAULT,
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

#[test]
fn player_box_shifts_drop_landing_by_its_mins_z() {
    // The retail `bbox` receiver's feet-plane invariant: translated
    // retail boxes (ballotine `-10 -10 0 10 10 24` -> eye-relative
    // mins_z -40) land the eye at exactly the default height, while a
    // box with a higher mins_z (shorter legs) lands proportionally
    // lower - the eye rests at `floor_z - mins_z`.
    let Ok(raw) = std::fs::read(zordos_fixture()) else {
        eprintln!("skipping: zordos.bsp fixture not present");
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");
    let solids = solid_submodels(&bsp);
    let doors = parse_doors(&bsp);
    let waypoints = pick_waypoints(&bsp, 8);
    assert!(!waypoints.is_empty());

    // Find a sampled waypoint whose default drop lands on a clean
    // floor (re-dropping from 20 units above that landing returns to
    // it): some sampled origins sit under platform brushes, where a
    // downward hull trace legitimately behaves differently.
    let ballotine_box = PlayerBox {
        mins: Vec3::new(-10.0, -10.0, -40.0),
        maxs: Vec3::new(10.0, 10.0, -16.0),
    };
    let short_legs = PlayerBox {
        mins: Vec3::new(-10.0, -10.0, -16.0),
        maxs: Vec3::new(10.0, 10.0, 8.0),
    };
    let mut start: Option<Vec3> = None;
    for wp in &waypoints {
        let base = drop_to_floor(
            &bsp,
            &solids,
            &doors,
            &PlayerBox::DEFAULT,
            *wp + Vec3::new(0.0, 0.0, 40.0),
        );
        let candidate = base + Vec3::new(0.0, 0.0, 20.0);
        let relanded = drop_to_floor(&bsp, &solids, &doors, &PlayerBox::DEFAULT, candidate);
        if (relanded.z - base.z).abs() < 1e-3 {
            start = Some(candidate);
            break;
        }
    }
    let start = start.expect("a clean floor among sampled waypoints");

    let default_eye = drop_to_floor(&bsp, &solids, &doors, &PlayerBox::DEFAULT, start);
    let ballotine_eye = drop_to_floor(&bsp, &solids, &doors, &ballotine_box, start);
    assert!(
        (ballotine_eye.z - default_eye.z).abs() < 1e-3,
        "feet-relative retail box must land at the default eye height: {} vs {}",
        ballotine_eye.z,
        default_eye.z
    );

    let short_eye = drop_to_floor(&bsp, &solids, &doors, &short_legs, start);
    assert!(
        (default_eye.z - short_eye.z - 24.0).abs() < 1e-3,
        "mins_z -16 vs -40 must land exactly 24 lower: {} vs {}",
        short_eye.z,
        default_eye.z
    );
}

#[test]
fn standing_on_train_carries_the_player_with_its_live_offset() {
    let Ok(raw) = std::fs::read(zordos_fixture()) else {
        eprintln!("skipping: zordos.bsp fixture not present");
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");

    // A real floor point (from the world's own head_node, standing in for
    // a "train" here - the geometry source doesn't matter for this test,
    // only that `standing_on_train`'s local-offset trace against a real
    // head_node behaves correctly) must register as "standing on" it, and
    // a point high in open air must not.
    let waypoints = pick_waypoints(&bsp, 1);
    let solids = solid_submodels(&bsp);
    let doors = parse_doors(&bsp);
    let grounded_eye = drop_to_floor(
        &bsp,
        &solids,
        &doors,
        &PlayerBox::DEFAULT,
        waypoints[0] + Vec3::new(0.0, 0.0, 40.0),
    );
    // Above the map's own world bounds (not just "500 units up", which can
    // still land inside a room on a floor above in a multi-story map like
    // zordos.bsp) - guaranteed clear of all real geometry.
    let airborne_eye = Vec3::new(
        grounded_eye.x,
        grounded_eye.y,
        bsp.models[0].maxs.z + 1000.0,
    );

    let mut train = TrainState {
        model_idx: 0,
        head_node: bsp.models[0].head_node,
        targetname: Some("test".to_string()),
        sequence: None,
        base_offset: Vec3::ZERO,
        closed_mins: Vec3::ZERO,
        closed_maxs: Vec3::ZERO,
        rest_mins: Vec3::ZERO,
        speed: 100.0,
        stops: vec![
            TrainStop {
                name: None,
                delta: Vec3::ZERO,
            },
            TrainStop {
                name: Some("up".to_string()),
                delta: Vec3::new(0.0, 0.0, 50.0),
            },
        ],
        current_stop: 0,
        dest_stop: 0,
        direction: 1,
        current_offset: Vec3::ZERO,
        moving: false,
    };
    assert!(
        standing_on_train(&bsp, &train, &PlayerBox::DEFAULT, grounded_eye),
        "a real floor point should register as standing on the world's own head_node"
    );
    assert!(
        !standing_on_train(&bsp, &train, &PlayerBox::DEFAULT, airborne_eye),
        "a point 500 units in open air should not register as standing on anything"
    );

    // Carrying math: a rider standing on the train before it moves gets
    // the train's exact per-tick delta added to their position, matching
    // the real walking loop's `eye += new_offset - old_offset`.
    assert!(fire_train(std::slice::from_mut(&mut train), "test", None));
    let mut rider = grounded_eye;
    let mut ticks = 0;
    while train.moving && ticks < 1000 {
        let riding = standing_on_train(&bsp, &train, &PlayerBox::DEFAULT, rider);
        let old_offset = train.current_offset;
        update_trains(std::slice::from_mut(&mut train), 0.05);
        if riding {
            rider += train.current_offset - old_offset;
        }
        ticks += 1;
    }
    assert!(!train.moving, "train should have finished travelling");
    assert!(
        rider.distance(grounded_eye + Vec3::new(0.0, 0.0, 50.0)) < 0.01,
        "rider should have been carried the train's full travel delta, got {rider:?}"
    );
}

#[test]
fn milestone29_classifies_camera_party_and_musicseg_verbs() {
    use anox_ape::ApeEffect;

    let actions = classify_ape_effects(&[
        ApeEffect::Extern("cam_from -3249 -1031 -620".to_string()),
        ApeEffect::Extern("cam_to_edictnumber hMid".to_string()),
        ApeEffect::Extern("cam_zip".to_string()),
        ApeEffect::Extern("cam_restore".to_string()),
        ApeEffect::Extern("cam_set cam_movespeed 200".to_string()),
        ApeEffect::Extern("cam_lift 16".to_string()),
        ApeEffect::Extern("create_party 2 stiletto @Party2_Char1$ @Party2_Char2$".to_string()),
        ApeEffect::Extern("set_party_members 0 boots @Party1_Char1$ @Party1_Char2$".to_string()),
        ApeEffect::Extern("activate_party 2".to_string()),
        ApeEffect::Extern("activate_party CurrentPercomParty".to_string()),
        ApeEffect::Extern("operate_on_party 0".to_string()),
        ApeEffect::Extern("move_party_to_point 1 2584 196 -47".to_string()),
        ApeEffect::Extern("check_party_size @partysize".to_string()),
        ApeEffect::Extern("get_party_order @one$ @two$ @three$".to_string()),
        ApeEffect::Extern("playmusicseg \"SEG Bricks Jazzy 1.0.sgt\" 999".to_string()),
        ApeEffect::Console("loadape sendernet".to_string()),
        ApeEffect::SetFocus("ob_1".to_string()),
    ]);
    assert!(actions.contains(&ApeEngineAction::CamFrom {
        point: Some(Vec3::new(-3249.0, -1031.0, -620.0)),
        entity: None
    }));
    assert!(actions.contains(&ApeEngineAction::CamTo {
        point: None,
        entity: Some("hMid".to_string())
    }));
    assert!(actions.contains(&ApeEngineAction::CamZip));
    assert!(actions.contains(&ApeEngineAction::CamRestore));
    assert!(actions.contains(&ApeEngineAction::CamSet {
        var: "cam_movespeed".to_string(),
        value: "200".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::CamSet {
        var: "cam_lift".to_string(),
        value: "16".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::CreateParty {
        id: 2,
        members: vec![
            "stiletto".to_string(),
            "@Party2_Char1$".to_string(),
            "@Party2_Char2$".to_string()
        ]
    }));
    assert!(actions.contains(&ApeEngineAction::SetPartyMembers {
        id: 0,
        members: vec![
            "boots".to_string(),
            "@Party1_Char1$".to_string(),
            "@Party1_Char2$".to_string()
        ]
    }));
    assert!(actions.contains(&ApeEngineAction::ActivateParty {
        id: Some(2),
        var: None
    }));
    assert!(actions.contains(&ApeEngineAction::ActivateParty {
        id: None,
        var: Some("CurrentPercomParty".to_string())
    }));
    assert!(actions.contains(&ApeEngineAction::OperateOnParty { id: 0 }));
    assert!(actions.contains(&ApeEngineAction::MovePartyToPoint {
        id: 1,
        point: Vec3::new(2584.0, 196.0, -47.0)
    }));
    assert!(actions.contains(&ApeEngineAction::CheckPartySize {
        var: "@partysize".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::GetPartyOrder {
        vars: vec![
            "@one$".to_string(),
            "@two$".to_string(),
            "@three$".to_string()
        ]
    }));
    assert!(actions.contains(&ApeEngineAction::PlayMusicSeg {
        segment: "SEG Bricks Jazzy 1.0.sgt".to_string(),
        play_count: 999,
    }));
    assert!(actions.contains(&ApeEngineAction::LoadApe {
        name: "sendernet".to_string()
    }));
    assert!(actions.contains(&ApeEngineAction::SetFocus {
        name: "ob_1".to_string()
    }));
}

#[test]
fn milestone29_process_executes_party_camera_and_queries() {
    use anox_ape::ApeEffect;

    let Ok(bsp_bytes) = std::fs::read(zordos_fixture()) else {
        return;
    };
    let bsp = BspFile::parse(&bsp_bytes).expect("parse zordos.bsp fixture");
    let mut doors = parse_doors(&bsp);
    let mut trains: Vec<TrainState> = Vec::new();
    let mut inventory = PartyInventory::default();
    let mut runtime = ApeEffectRuntime::default();
    let mut state = ApeState::new();
    state.set_string("Party1_Char1", "pal");
    state.set_string("Party2_Char1", "rho");
    state.set_string("Party2_Char2", "paco");
    let audio = AudioOutput::start(false);
    let catalog = HashMap::new();

    process_ape_effects(
        &[
            ApeEffect::Extern("create_party 1 pal".to_string()),
            ApeEffect::Extern("create_party 2 stiletto @Party2_Char1$ @Party2_Char2$".to_string()),
            ApeEffect::Extern("set_party_members 0 boots @Party1_Char1$".to_string()),
            ApeEffect::Extern("check_party_size @partysize".to_string()),
            ApeEffect::Extern("get_party_order @one$ @two$ @three$".to_string()),
            ApeEffect::Extern("activate_party 1".to_string()),
            ApeEffect::Extern("move_party_to_point 1 100 200 300".to_string()),
            ApeEffect::Extern("cam_from 1 2 3".to_string()),
            ApeEffect::Extern("cam_to 4 5 6".to_string()),
            ApeEffect::Extern("cam_set cam_movespeed 200".to_string()),
            ApeEffect::Extern("playmusicseg \"SEG X.sgt\" 999".to_string()),
        ],
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        ".",
        None,
        &mut state,
    );

    assert_eq!(
        inventory.parties.get(&1).cloned(),
        Some(vec!["PAL".to_string()])
    );
    assert_eq!(
        inventory.parties.get(&2).cloned(),
        Some(vec![
            "STILETTO".to_string(),
            "RHO".to_string(),
            "PACO".to_string()
        ])
    );
    assert_eq!(
        inventory.parties.get(&0).cloned(),
        Some(vec!["BOOTS".to_string(), "PAL".to_string()])
    );
    // activate_party 1 fielded the PAL solo party (padded trio).
    assert_eq!(inventory.active_party_id, 1);
    assert_eq!(inventory.operating_party_id, 1);
    assert_eq!(inventory.active_party[0], "PAL");
    assert_eq!(inventory.active_party.len(), 3);
    // Query writebacks landed in ApeState.
    assert_eq!(state.get_float("partysize"), 3.0);
    assert_eq!(state.get_string("one"), "boots");
    assert_eq!(
        inventory.party_positions.get(&1),
        Some(&Vec3::new(100.0, 200.0, 300.0))
    );
    // Dialogue camera state.
    assert_eq!(
        runtime.dialogue_camera.from_point,
        Some(Vec3::new(1.0, 2.0, 3.0))
    );
    assert_eq!(
        runtime.dialogue_camera.to_point,
        Some(Vec3::new(4.0, 5.0, 6.0))
    );
    assert_eq!(
        runtime
            .dialogue_camera
            .vars
            .get("cam_movespeed")
            .map(|s| s.as_str()),
        Some("200")
    );
    let (eye, look) = runtime
        .dialogue_camera
        .frame(Vec3::ZERO, Vec3::X, None, 0.016);
    assert_eq!(eye, Vec3::new(1.0, 2.0, 3.0));
    assert!(look.dot(Vec3::new(3.0, 3.0, 3.0).normalize()) > 0.99);
    // Missing segment media is counted instead of silently dropped.
    assert_eq!(runtime.ignored_counts.get("playmusicseg"), Some(&1));
}

#[test]
fn legacy_musicseg_commands_load_play_and_stop_gog_music_replacements() {
    use anox_ape::ApeEffect;

    let data_dir = unique_temp_dir("musicseg");
    let bricks = data_dir.join("MUSIC/MP3/BRICKS");
    let sender = data_dir.join("MUSIC/MP3/SENDER");
    std::fs::create_dir_all(&bricks).unwrap();
    std::fs::create_dir_all(&sender).unwrap();
    std::fs::write(
        bricks.join("bricks_combat_2_0.wav"),
        synthetic_wav_16bit(44_100),
    )
    .unwrap();
    std::fs::write(
        bricks.join("BricksJazzyFinal.wav"),
        synthetic_wav_16bit(22_050),
    )
    .unwrap();
    std::fs::write(
        sender.join("SSNormal3NOVoices.wav"),
        synthetic_wav_16bit(33_075),
    )
    .unwrap();
    std::fs::write(
        sender.join("SSUnderGroundNormal.wav"),
        synthetic_wav_16bit(55_125),
    )
    .unwrap();

    let root = data_dir.to_string_lossy().to_string();
    assert!(
        (resolve_music_segment_clip(&root, Some("Music/Bricks"), "SEG Bricks Jazzy 1.0.sgt")
            .unwrap()
            .duration_sec()
            - 0.5)
            .abs()
            < 0.01
    );
    assert!(
        (resolve_music_segment_clip(&root, Some("Music/SenderStation"), "SEG SS Normal 2.0.sgt")
            .unwrap()
            .duration_sec()
            - 0.75)
            .abs()
            < 0.01
    );
    assert!(
        (resolve_music_segment_clip(&root, None, "SEG SS NormalUG 2.0.sgt")
            .unwrap()
            .duration_sec()
            - 1.25)
            .abs()
            < 0.01
    );

    let Ok(raw) = std::fs::read(zordos_fixture()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).unwrap();
    let mut doors = parse_doors(&bsp);
    let mut trains = Vec::new();
    let mut inventory = PartyInventory::default();
    let mut runtime = ApeEffectRuntime::default();
    let audio = AudioOutput::start(false);
    let state = HashMap::new();
    let effects = [
        ApeEffect::Extern("setmusicdir \"Music/Bricks\"".to_string()),
        ApeEffect::Extern("loadmusicseg \"SEG Bricks Combat 2.0.sgt\"".to_string()),
        ApeEffect::Extern("playmusicseg \"SEG Bricks Combat 2.0.sgt\" 999".to_string()),
    ];
    let mut ape_state = ApeState::new();
    process_ape_effects(
        &effects,
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &state,
        &audio,
        &root,
        None,
        &mut ape_state,
    );

    assert_eq!(runtime.music_dir.as_deref(), Some("Music/Bricks"));
    assert_eq!(
        runtime
            .loaded_music_segment
            .as_ref()
            .map(|(name, _)| name.as_str()),
        Some("SEG Bricks Combat 2.0.sgt")
    );
    assert_eq!(
        runtime.playing_music_segment.as_deref(),
        Some("SEG Bricks Combat 2.0.sgt")
    );
    assert_eq!(runtime.ignored_counts.get("loadmusicseg"), None);
    assert_eq!(runtime.ignored_counts.get("playmusicseg"), None);
    assert_eq!(audio.mixer().lock().unwrap().active_voice_count(), 1);
    assert!((audio.mixer().lock().unwrap().music_duration_sec() - 1.0).abs() < 0.01);

    process_ape_effects(
        &[ApeEffect::Extern("stopmusicseg".to_string())],
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &state,
        &audio,
        &root,
        None,
        &mut ape_state,
    );
    assert_eq!(runtime.playing_music_segment, None);
    assert_eq!(audio.mixer().lock().unwrap().active_voice_count(), 0);

    std::fs::remove_dir_all(data_dir).unwrap();
}

#[test]
fn milestone29_train_logic_pingpong_and_pending_corner() {
    let rest = Vec3::new(-1264.0, 192.0, 0.0);
    let mut trains = vec![TrainState {
        model_idx: 26,
        head_node: 7,
        targetname: Some("dockelevator".to_string()),
        sequence: None,
        base_offset: Vec3::ZERO,
        closed_mins: rest,
        closed_maxs: rest + Vec3::new(304.0, 256.0, 76.0),
        rest_mins: rest,
        speed: 500.0,
        stops: vec![
            TrainStop {
                name: None,
                delta: Vec3::ZERO,
            },
            TrainStop {
                name: Some("corner3".to_string()),
                delta: Vec3::new(0.0, 0.0, 1024.0),
            },
        ],
        current_stop: 0,
        dest_stop: 0,
        direction: 1,
        current_offset: Vec3::ZERO,
        moving: false,
    }];

    // Static fire: home -> corner3, arrive after enough simulated time.
    assert!(fire_train(&mut trains, "dockelevator", None));
    assert_eq!(trains[0].dest_stop, 1);
    assert!(trains[0].moving);
    for _ in 0..100 {
        update_trains(&mut trains, 0.05);
    }
    assert!(!trains[0].moving);
    assert_eq!(trains[0].current_stop, 1);
    assert_eq!(trains[0].current_offset, Vec3::new(0.0, 0.0, 1024.0));

    // Second fire ping-pongs back home.
    assert!(fire_train(&mut trains, "dockelevator", None));
    assert_eq!(trains[0].dest_stop, 0);

    // APE PathTarget pending corner (corner4, not in the static chain)
    // becomes a new stop and the train travels there instead.
    assert!(fire_train(
        &mut trains,
        "dockelevator",
        Some(("corner4".to_string(), Vec3::new(-1264.0, 192.0, 1792.0)))
    ));
    assert_eq!(trains[0].stops.len(), 3);
    assert_eq!(trains[0].dest_stop, 2);
    for _ in 0..200 {
        update_trains(&mut trains, 0.05);
    }
    assert_eq!(trains[0].current_stop, 2);
    assert_eq!(trains[0].current_offset, Vec3::new(0.0, 0.0, 1792.0));
    assert_eq!(
        trains[0].collision_offset(),
        trains[0].base_offset + Vec3::new(0.0, 0.0, 1792.0)
    );

    // Unknown train name does not fire.
    assert!(!fire_train(&mut trains, "nosuch", None));
}

fn synthetic_window(id: u32, body: &str, goto: Option<&str>) -> ApeWindow {
    ApeWindow {
        id,
        titles: Vec::new(),
        bodies: vec![anox_ape::TextFragment {
            text: body.to_string(),
            condition: None,
            params: Vec::new(),
        }],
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
        choices: Vec::new(),
        goto: goto.map(str::to_string),
    }
}

#[test]
fn milestone29_multi_file_routing_enters_loaded_window() {
    let map_ape = ApeFile {
        magic: 317,
        field1: -1,
        strings: Vec::new(),
        windows: vec![synthetic_window(100, "map window", Some("50000:1"))],
        switches: Vec::new(),
        has_dialogue_section: true,
    };
    let loaded_ape = ApeFile {
        magic: 317,
        field1: -1,
        strings: Vec::new(),
        windows: vec![synthetic_window(500_000_001, "Pooper!", None)],
        switches: Vec::new(),
        has_dialogue_section: true,
    };
    let files = vec![
        (String::new(), &map_ape),
        ("pooper".to_string(), &loaded_ape),
    ];
    let mut state = ApeState::new();

    // Map window's goto flows cross-file into the loaded window.
    let (session, _) = start_ape_dialogue_multi(&files, 0, Some(100), &[], &mut state);
    let session = session.expect("enter map window 100");
    assert_eq!(session.source, "");
    assert_eq!(session.active.window_id, 100);

    let (session, _) = advance_ape_dialogue_multi(&files, session, false, &mut state);
    let session = session.expect("cross-file goto should enter the loaded window");
    assert_eq!(session.source, "pooper");
    assert_eq!(session.active.window_id, 500_000_001);
    assert!(
        session.active.text.contains("Pooper!"),
        "text={:?}",
        session.active.text
    );

    // Direct entry into the loaded window also resolves.
    let (session, _) = start_ape_dialogue_multi(&files, 0, Some(500_000_001), &[], &mut state);
    let session = session.expect("direct loaded-window entry");
    assert_eq!(session.source, "pooper");
}

#[test]
fn milestone29_save_round_trips_multi_party_state() {
    let mut inv = PartyInventory::default();
    inv.parties.insert(1, vec!["PAL".to_string()]);
    inv.parties
        .insert(0, vec!["BOOTS".to_string(), "PAL".to_string()]);
    inv.active_party_id = 1;
    inv.operating_party_id = 1;
    inv.active_party = [
        "PAL".to_string(),
        "BOOTS".to_string(),
        "STILETTO".to_string(),
    ];
    inv.party_positions
        .insert(1, Vec3::new(100.0, 200.0, 300.0));

    let save = SaveGame {
        seen_intros: Default::default(),
        map_name: "bricksb.bsp".to_string(),
        eye: Vec3::new(1.0, 2.0, 3.0),
        yaw: 0.5,
        pitch: 0.25,
        vertical_vel: 0.0,
        populate: true,
        inventory: inv.clone(),
        quest_log: QuestLog::default(),
        ape_state: ApeState::new(),
    };
    let path = std::env::temp_dir().join("anox_m29_save_test.txt");
    save_game(path.to_str().unwrap(), &save).expect("write save");
    let loaded = load_game(path.to_str().unwrap()).expect("load save");
    let _ = std::fs::remove_file(&path);
    assert_eq!(loaded.inventory, inv);
}

#[test]
fn milestone30_classifies_and_processes_2d_controls_and_pics() {
    use anox_ape::ApeEffect;

    let Ok(bsp_bytes) = std::fs::read(zordos_fixture()) else {
        return;
    };
    let bsp = BspFile::parse(&bsp_bytes).expect("parse zordos.bsp fixture");
    let mut doors = parse_doors(&bsp);
    let mut trains: Vec<TrainState> = Vec::new();
    let mut inventory = PartyInventory::default();
    let mut runtime = ApeEffectRuntime::default();
    let mut state = ApeState::new();
    state.set_float("f1x", 111.0);
    state.set_float("f1y", 222.0);
    let audio = AudioOutput::start(false);
    let catalog = HashMap::new();

    let effects = vec![
        ApeEffect::Extern("CreateAPE2DControl push fuse1 f1x f1y nodrawflag=TRUE width=30 height=26 sequence=83:1006 gamevar=fuseNum returnvalue=1 holdfocusflag=false".to_string()),
        ApeEffect::Extern("CreateAPE2DControl push exitbutt 424 5 width=16 height=16 normal=/gameflow/levant/levant_quitbutton.tga bright=/gameflow/levant/levant_quitbutton_h.tga sequence=75:7506 gamevar=lev_button returnvalue=99".to_string()),
        ApeEffect::Extern("ModifyAPE2DControl exitbutt dimflag=true".to_string()),
        ApeEffect::Extern("RegisterPic @pic_go$ /gameflow/biggun/go.tga".to_string()),
        ApeEffect::Extern("DrawPic @pic_go$ 272 450".to_string()),
        ApeEffect::Extern("UI_FillRect 10 20 30 40 255 0 0 128".to_string()),
        ApeEffect::Extern("Set2DCursor invisiblecursor.pcx".to_string()),
        ApeEffect::Extern("APE_ARCADE_RegisterGame \"Pooper\" pooper 50000:1 \"Collect the jewels\" \"graphics/apegames/apegame_default.tga\"".to_string()),
    ];
    process_ape_effects(
        &effects,
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        ".",
        None,
        &mut state,
    );

    assert_eq!(runtime.ape2d_controls.len(), 2);
    let fuse = &runtime.ape2d_controls[0];
    assert_eq!(fuse.name, "fuse1");
    assert_eq!(fuse.x_token, "f1x");
    assert!(fuse.nodrawflag);
    assert_eq!(fuse.width, Some(30.0));
    assert_eq!(fuse.gamevar.as_deref(), Some("fuseNum"));
    assert_eq!(fuse.returnvalue.as_deref(), Some("1"));
    assert!(fuse.sequence.is_some());
    let exitbutt = &runtime.ape2d_controls[1];
    assert!(exitbutt.dimflag, "ModifyAPE2DControl dimflag applied");
    assert_eq!(
        exitbutt.normal.as_deref(),
        Some("/gameflow/levant/levant_quitbutton.tga")
    );

    assert_eq!(
        runtime.drawn_pics,
        vec![DrawnPic {
            path: "/gameflow/biggun/go.tga".to_string(),
            x: 272.0,
            y: 450.0
        }]
    );
    assert_eq!(runtime.drawn_rects.len(), 1);
    assert_eq!(runtime.drawn_rects[0].w, 30.0);
    assert_eq!(
        runtime.ape2d_cursor,
        Some(vec!["invisiblecursor.pcx".to_string()])
    );
    assert_eq!(runtime.arcade_games.len(), 1);
    assert_eq!(runtime.arcade_games[0].file, "pooper");
    assert_eq!(runtime.arcade_games[0].title, "Pooper");

    // Removal and transient-draw clearing on the next batch.
    process_ape_effects(
        &[ApeEffect::Extern("RemoveAPE2DControl fuse1".to_string())],
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        ".",
        None,
        &mut state,
    );
    assert_eq!(runtime.ape2d_controls.len(), 1);
    assert!(
        runtime.drawn_pics.is_empty(),
        "immediate draws cleared per batch"
    );
    assert!(runtime.drawn_rects.is_empty());

    process_ape_effects(
        &[ApeEffect::Extern("RemoveAPE2DControl".to_string())],
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        ".",
        None,
        &mut state,
    );
    assert!(
        runtime.ape2d_controls.is_empty(),
        "bare RemoveAPE2DControl clears all"
    );
}

#[test]
fn milestone30_equip_item_records_per_member_weapon_and_persists() {
    use anox_ape::ApeEffect;

    let Ok(bsp_bytes) = std::fs::read(zordos_fixture()) else {
        return;
    };
    let bsp = BspFile::parse(&bsp_bytes).expect("parse zordos.bsp fixture");
    let mut doors = parse_doors(&bsp);
    let mut trains: Vec<TrainState> = Vec::new();
    let mut runtime = ApeEffectRuntime::default();
    let mut state = ApeState::new();
    let audio = AudioOutput::start(false);

    // Synthetic catalog entry mirroring the real Old Vistin Pistol
    // (damage hp=105, usable_by boots).
    let mut catalog = HashMap::new();
    catalog.insert(
        "old vistin pistol".to_string(),
        ShopCatalogItem {
            name: "Old Vistin Pistol".to_string(),
            object_type: "weapon".to_string(),
            buy_value: 100,
            sell_value: Some(50),
            desc: "Barely working bad energy pistol.".to_string(),
            is_mystech_attack: false,
            damage: Some(105),
            usable_by: Some("boots".to_string()),
        },
    );

    let mut inventory = PartyInventory::default();
    inventory.items.insert("Old Vistin Pistol".to_string(), 1);
    process_ape_effects(
        &[ApeEffect::Extern(
            "equip_item \"Old Vistin Pistol\"".to_string(),
        )],
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        ".",
        None,
        &mut state,
    );
    assert_eq!(
        inventory.equipped_gear.get("BOOTS"),
        Some(&"Old Vistin Pistol".to_string()),
        "usable_by boots routes the equip to Boots"
    );
    let weapons = resolve_equipped_weapons(".", &catalog, &inventory);
    assert_eq!(
        weapons.get("BOOTS"),
        Some(&("Old Vistin Pistol".to_string(), 105))
    );

    // Not-owned equip is skipped and counted; owned mystech still equips
    // the device slot.
    process_ape_effects(
        &[ApeEffect::Extern(
            "equip_item \"Broken Vistin Pistol\"".to_string(),
        )],
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        ".",
        None,
        &mut state,
    );
    assert_eq!(runtime.ignored_counts.get("equip_item"), Some(&1));
    assert_eq!(inventory.equipped_gear.len(), 1);

    // Save/load round-trips the gear table.
    let save = SaveGame {
        seen_intros: Default::default(),
        map_name: "zordos.bsp".to_string(),
        eye: Vec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        vertical_vel: 0.0,
        populate: true,
        inventory: inventory.clone(),
        quest_log: QuestLog::default(),
        ape_state: ApeState::new(),
    };
    let path = std::env::temp_dir().join("anox-milestone30-save.txt");
    save_game(path.to_str().unwrap(), &save).expect("save");
    let loaded = load_game(path.to_str().unwrap()).expect("load");
    assert_eq!(loaded.inventory.equipped_gear, inventory.equipped_gear);
}

/// The `anox-game` swaps: `trace_combined` must trace rotating doors
/// through `DoorState::local_trace` + `trace_box_oriented` (matching a
/// direct oriented computation, normals rotated back to world), and
/// `trigger_changelevel` centers must classify exact-inside via the new
/// `ChangeLevel::model_idx` + `point_in_model` wiring.
#[test]
fn rotating_door_and_changelevel_swaps_are_wired() {
    let Ok(raw) = std::fs::read(zordos_fixture()) else {
        eprintln!("skipping: zordos.bsp fixture not present");
        return;
    };
    let bsp = BspFile::parse(&raw).expect("parse zordos.bsp");
    let conv = |v: Vec3| anox_bsp::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    };

    // ChangeLevel centers: exact-inside through the new model_idx.
    let changelevels = changelevel_volumes(&bsp);
    assert!(
        !changelevels.is_empty(),
        "zordos.bsp should have trigger_changelevel volumes"
    );
    for cl in &changelevels {
        let center = (cl.mins + cl.maxs) / 2.0;
        assert!(
            bsp.point_in_model(cl.model_idx, conv(center)),
            "changelevel model {} center must be exact-inside",
            cl.model_idx
        );
    }

    // Rotating door: combined trace must match the direct oriented
    // trace at closed / mid-swing / open angles. Try the remaining
    // fixtures too (zordos ships only sliding doors).
    let fixture_dir = zordos_fixture()
        .parent()
        .expect("fixture dir")
        .to_path_buf();
    let mut bsp = bsp;
    let mut doors = parse_doors(&bsp);
    let mut door_idx = doors
        .iter()
        .position(|d| matches!(d.kind, anox_game::DoorKind::Rotate { .. }));
    if door_idx.is_none() {
        for extra in ["tubbys.bsp", "mburger.bsp"] {
            let Ok(raw) = std::fs::read(fixture_dir.join(extra)) else {
                continue;
            };
            let Ok(candidate) = BspFile::parse(&raw) else {
                continue;
            };
            let candidate_doors = parse_doors(&candidate);
            if let Some(idx) = candidate_doors
                .iter()
                .position(|d| matches!(d.kind, anox_game::DoorKind::Rotate { .. }))
            {
                bsp = candidate;
                doors = candidate_doors;
                door_idx = Some(idx);
                break;
            }
        }
    }
    let Some(door_idx) = door_idx else {
        eprintln!("skipping rotating-door check: no func_door_rotating in any fixture map");
        return;
    };
    let solids = solid_submodels(&bsp);
    let center = (doors[door_idx].closed_mins + doors[door_idx].closed_maxs) / 2.0;
    let size = doors[door_idx].closed_maxs - doors[door_idx].closed_mins;
    let dir = if size.x <= size.y && size.x <= size.z {
        Vec3::X
    } else if size.y <= size.z {
        Vec3::Y
    } else {
        Vec3::Z
    };
    let start = center - dir * 250.0;
    let end = center + dir * 250.0;
    for frac in [0.0f32, 0.5, 1.0] {
        doors[door_idx].open_fraction = frac;
        let door = doors[door_idx].clone();
        let local = door
            .local_trace(start, end, PLAYER_MINS, PLAYER_MAXS)
            .expect("rotating door local trace");
        let corners = local.corners.map(conv);
        let direct =
            bsp.trace_box_oriented(door.head_node, conv(local.start), conv(local.end), corners);
        let combined =
            anox_game::trace_combined(&bsp, &solids, &doors, &PlayerBox::DEFAULT, start, end);
        assert!(
            combined.fraction <= direct.fraction + 1e-6,
            "frac={frac}: combined {} must not pass the door's direct oriented hit {}",
            combined.fraction,
            direct.fraction
        );
        if direct.fraction < 1.0 && (combined.fraction - direct.fraction).abs() < 1e-6 {
            let expected_normal = direct
                .normal
                .map(|n| local.to_world_dir(Vec3::new(n.x, n.y, n.z)));
            assert_eq!(
                combined.normal, expected_normal,
                "frac={frac}: combined normal must be the door normal rotated back to world"
            );
        }
    }
}

fn test_mystech_crafting_data() -> FatimaMenuData {
    let host = ElementorHostDefinition {
        item_name: "Elementor Host".to_string(),
        host_name: "Elementor Host".to_string(),
        shape: [1, 0, 0],
        functions: vec![vec!["open".to_string()]],
    };
    let recipe = MystechRecipe {
        name: "Fireslag".to_string(),
        element: MystechElement::Fire,
        tier: 1,
        function_beetle: "RedBeetle".to_string(),
        node_requirements: vec![
            HexNodeReq {
                color: HexColor::Red,
                beetle: MystechElement::Poison,
                count: 2,
            },
            HexNodeReq {
                color: HexColor::Blue,
                beetle: MystechElement::Fire,
                count: 1,
            },
        ],
    };
    FatimaMenuData {
        tabs: [
            Vec::new(),
            Vec::new(),
            vec![FatimaEntry {
                title: "Fireslag".to_string(),
                subtitle: "FIRE TIER 1".to_string(),
                body: "Test recipe".to_string(),
            }],
            Vec::new(),
            Vec::new(),
        ],
        elementor_hosts: vec![host],
        mystech_recipes: vec![recipe],
        root_quest_names: Vec::new(),
    }
}

#[test]
fn hex_core_crafting_uses_exact_recipe_and_consumes_atomically() {
    let data = test_mystech_crafting_data();
    let mut inventory = PartyInventory::default();
    inventory.items.insert("RedBeetle".to_string(), 1);
    inventory.items.insert("GreenBeetle".to_string(), 1);

    assert_eq!(
        craft_mystech(&data, &mut inventory, "Fireslag", false),
        Err(MystechCraftError::ElementorLocked),
        "the live APE tutorial flag gates crafting"
    );
    assert_eq!(
        craft_mystech(&data, &mut inventory, "Fireslag", true),
        Err(MystechCraftError::NoOwnedHost),
        "an owned host is required"
    );

    inventory.items.insert("Elementor Host".to_string(), 1);
    let missing = craft_mystech(&data, &mut inventory, "Fireslag", true)
        .expect_err("the recipe needs two of each beetle");
    assert_eq!(
        missing,
        MystechCraftError::MissingIngredients(vec![
            MystechIngredient {
                name: "RedBeetle".to_string(),
                count: 1,
            },
            MystechIngredient {
                name: "GreenBeetle".to_string(),
                count: 1,
            },
        ])
    );
    assert_eq!(inventory.items.get("RedBeetle"), Some(&1));
    assert_eq!(inventory.items.get("GreenBeetle"), Some(&1));

    inventory.items.insert("RedBeetle".to_string(), 3);
    inventory.items.insert("GreenBeetle".to_string(), 4);
    let crafted = craft_mystech(&data, &mut inventory, "fireslag", true)
        .expect("case-insensitive recipe lookup should craft");
    assert_eq!(
        crafted,
        CraftedMystech {
            device_name: "Fireslag".to_string(),
            host_item: "Elementor Host".to_string(),
            consumed: vec![
                MystechIngredient {
                    name: "RedBeetle".to_string(),
                    count: 2,
                },
                MystechIngredient {
                    name: "GreenBeetle".to_string(),
                    count: 2,
                },
            ],
        }
    );
    assert_eq!(inventory.items.get("Fireslag"), Some(&1));
    assert_eq!(inventory.items.get("Elementor Host"), Some(&1));
    assert_eq!(inventory.items.get("RedBeetle"), Some(&1));
    assert_eq!(inventory.items.get("GreenBeetle"), Some(&2));
    assert_eq!(
        inventory.active_elementor_host.as_deref(),
        Some("Elementor Host")
    );
}

#[test]
fn getbug_awards_persistent_inventory_and_updates_ape_queries() {
    use anox_ape::ApeEffect;

    assert_eq!(
        classify_ape_effects(&[ApeEffect::Extern("getbug PurpleBeetle 3".to_string())]),
        vec![ApeEngineAction::GetBug {
            name: "PurpleBeetle".to_string(),
            quantity: 3,
        }]
    );

    let Ok(bytes) = std::fs::read(zordos_fixture()) else {
        eprintln!("skipping getbug runtime check: zordos.bsp fixture not present");
        return;
    };
    let bsp = BspFile::parse(&bytes).expect("parse zordos.bsp fixture");
    let mut doors = parse_doors(&bsp);
    let mut trains = Vec::new();
    let mut runtime = ApeEffectRuntime::default();
    let mut inventory = PartyInventory::default();
    let mut state = ApeState::new();
    let audio = AudioOutput::start(false);

    process_ape_effects(
        &[ApeEffect::Extern("getbug PurpleBeetle 3".to_string())],
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &HashMap::new(),
        &audio,
        ".",
        None,
        &mut state,
    );
    assert_eq!(inventory.items.get("PurpleBeetle"), Some(&3));
    assert_eq!(state.item_count("purplebeetle"), 3);
    assert!(!runtime.ignored_counts.contains_key("getbug"));
}

#[test]
fn battle_force_victory_fells_only_living_enemies() {
    fn combatant(name: &str, is_party: bool, hp: i32) -> BattleCombatant {
        BattleCombatant {
            name: name.to_string(),
            is_party,
            hp,
            max_hp: 100,
            energy: 0,
            max_energy: 50,
            atb: 0.0,
            atb_speed: 0.25,
            melee_dmg: 1,
            range_dmg: 1,
            pos_uid: None,
            origin: Vec3::ZERO,
            yaw_deg: 0.0,
            model_yaw_offset: 0.0,
            base_z_offset: 0.0,
            model_indices: Vec::new(),
            ai: None,
            hit_flash: 0.0,
            lunge_timer: 0.0,
            lunge_dir: Vec3::ZERO,
            battle_drop: Vec::new(),
        }
    }
    let mut combatants = vec![
        combatant("Boots", true, 50),
        combatant("Gorian Drug Runner", false, 30),
        combatant("Rat", false, 0),
    ];
    assert_eq!(
        battle_force_victory(&mut combatants),
        1,
        "only the living enemy falls"
    );
    assert_eq!(combatants[0].hp, 50, "party untouched");
    assert_eq!(combatants[1].hp, 0);
    assert_eq!(battle_force_victory(&mut combatants), 0, "already felled");
}

#[test]
fn rearm_monster_triggers_matches_by_assigned_bed() {
    let encounters = vec![
        "bricksd\\bricksd1.bed".to_string(),
        "bricksd\\bricksd2.bed".to_string(),
        "bricksd\\bricksd3.bed".to_string(),
    ];
    // Trigger i is assigned encounters[i % 3]: 0,3 -> bed1; 1,4 -> bed2; 5 -> bed3.
    let mut defeated: std::collections::HashSet<usize> = [0, 1, 3, 4, 5].into_iter().collect();
    assert_eq!(
        rearm_monster_triggers(&mut defeated, &encounters, "BRICKSD1"),
        2
    );
    assert_eq!(defeated, std::collections::HashSet::from([1, 4, 5]));
    assert_eq!(
        rearm_monster_triggers(&mut defeated, &encounters, "bricksd/bricksd2.bed"),
        2
    );
    assert_eq!(defeated, std::collections::HashSet::from([5]));
    assert_eq!(
        rearm_monster_triggers(&mut defeated, &encounters, "nope"),
        0
    );
    assert_eq!(rearm_monster_triggers(&mut defeated, &[], "bricksd3"), 0);
}

#[test]
fn clamp_yaw_degrees_handles_plain_and_wrapping_arcs() {
    // Plain arc (biggun firstperson yawbounds 40..200).
    assert_eq!(clamp_yaw_degrees(90.0, (40.0, 200.0)), 90.0);
    assert_eq!(clamp_yaw_degrees(10.0, (40.0, 200.0)), 40.0);
    assert_eq!(clamp_yaw_degrees(300.0, (40.0, 200.0)), 200.0);
    assert_eq!(
        clamp_yaw_degrees(-30.0, (40.0, 200.0)),
        200.0,
        "330 normalized, clamped to max"
    );

    // Wrapping arc through 360/0 (cylcam_yawbounds 270 180).
    assert_eq!(clamp_yaw_degrees(0.0, (270.0, 180.0)), 0.0);
    assert_eq!(clamp_yaw_degrees(350.0, (270.0, 180.0)), 350.0);
    assert_eq!(
        clamp_yaw_degrees(200.0, (270.0, 180.0)),
        180.0,
        "nearer the 180 endpoint"
    );
    assert_eq!(
        clamp_yaw_degrees(260.0, (270.0, 180.0)),
        270.0,
        "nearer the 270 endpoint"
    );

    // Inputs normalize into [0, 360).
    assert_eq!(clamp_yaw_degrees(450.0, (40.0, 200.0)), 90.0);
}

#[test]
fn battle_grid_particles_mark_occupied_nodes_warm() {
    fn pos(uid: u32, x: f32) -> anox_battle::BattlePosition {
        anox_battle::BattlePosition {
            uid: Some(uid),
            origin: [x, 0.0, -100.0],
            angles: [0.0, 0.0, 0.0],
            message: None,
            area_name: None,
            adjacency: Vec::new(),
            fields: Vec::new(),
        }
    }
    fn combatant(is_party: bool, hp: i32, pos_uid: Option<u32>) -> BattleCombatant {
        BattleCombatant {
            name: "X".to_string(),
            is_party,
            hp,
            max_hp: 100,
            energy: 0,
            max_energy: 50,
            atb: 0.0,
            atb_speed: 0.25,
            melee_dmg: 1,
            range_dmg: 1,
            pos_uid,
            origin: Vec3::ZERO,
            yaw_deg: 0.0,
            model_yaw_offset: 0.0,
            base_z_offset: 0.0,
            model_indices: Vec::new(),
            ai: None,
            hit_flash: 0.0,
            lunge_timer: 0.0,
            lunge_dir: Vec3::ZERO,
            battle_drop: Vec::new(),
        }
    }
    let positions = vec![pos(1, 0.0), pos(2, 32.0), pos(3, 64.0)];
    let combatants = vec![combatant(false, 10, Some(2)), combatant(true, 10, Some(1))];
    let parts = battle_grid_particles(&positions, &combatants, 0.0);
    assert_eq!(parts.len(), 3, "one marker per tactical node");
    assert_eq!(
        parts[0].position,
        [0.0, 0.0, -98.0],
        "origin raised 2 units"
    );
    assert_eq!(parts[0].normal_mode, anox_apd::NormalMode::Up);
    assert_eq!(parts[0].color[0], 1.0, "occupied node 1 warm");
    assert_eq!(parts[1].color[0], 1.0, "occupied node 2 warm");
    assert!(
        parts[2].color[0] < 0.5,
        "free node cool cyan: {:?}",
        parts[2].color
    );
    assert!(parts
        .iter()
        .all(|p| p.radius == 24.0 && p.additive && p.texture.is_none()));
}

#[test]
fn photo_target_resolution_framing_and_tga() {
    let entities: Vec<std::collections::HashMap<String, String>> = vec![
        [
            ("classname".to_string(), "npc_zordo".to_string()),
            ("targetname".to_string(), "zordo".to_string()),
            ("sequence".to_string(), "6:0110".to_string()),
            ("origin".to_string(), "375 933 -2303".to_string()),
        ]
        .into_iter()
        .collect(),
        [
            ("classname".to_string(), "info_player_start".to_string()),
            ("origin".to_string(), "0 0 0".to_string()),
        ]
        .into_iter()
        .collect(),
    ];
    let by_seq = PhotoTarget {
        var: "@poo".to_string(),
        kind: PhotoTargetKind::Sequence,
        spec: "6:0110".to_string(),
        done: false,
    };
    let by_name = PhotoTarget {
        var: "CLUE1".to_string(),
        kind: PhotoTargetKind::Targetname,
        spec: "ZORDO".to_string(),
        done: false,
    };
    let miss = PhotoTarget {
        var: "x".to_string(),
        kind: PhotoTargetKind::Targetname,
        spec: "nobody".to_string(),
        done: false,
    };
    assert_eq!(
        photo_target_origin(&entities, &by_seq),
        Some(Vec3::new(375.0, 933.0, -2303.0))
    );
    assert_eq!(
        photo_target_origin(&entities, &by_name),
        Some(Vec3::new(375.0, 933.0, -2303.0)),
        "targetname match is case-insensitive"
    );
    assert_eq!(photo_target_origin(&entities, &miss), None);

    let eye = Vec3::ZERO;
    let fwd = Vec3::X;
    assert!(photo_in_frame(eye, fwd, Vec3::new(100.0, 5.0, 0.0), 12.0));
    assert!(!photo_in_frame(eye, fwd, Vec3::new(100.0, 60.0, 0.0), 12.0));
    assert!(
        !photo_in_frame(eye, fwd, Vec3::new(-50.0, 0.0, 0.0), 12.0),
        "behind camera"
    );

    // Crosshair: four arms around the center gap.
    let cross = photo_crosshair(1280.0, 720.0);
    assert_eq!(cross.quads.len(), 4);
    assert!(cross.quads.iter().all(|q| q.color == [1.0, 1.0, 1.0, 0.9]));

    // TGA: 18-byte header + bottom-up BGR rows.
    let dir = unique_temp_dir("photo");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("shot.tga");
    let rgba: Vec<u8> = vec![
        255, 0, 0, 255, 0, 255, 0, 255, // top row: red, green
        0, 0, 255, 255, 255, 255, 255, 255, // bottom row: blue, white
    ];
    save_tga_rgb24(&path, &rgba, 2, 2).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 18 + 12);
    assert_eq!(bytes[2], 2, "uncompressed true-color");
    assert_eq!(u16::from_le_bytes([bytes[12], bytes[13]]), 2, "width");
    assert_eq!(bytes[16], 24, "24bpp");
    // Bottom-left origin: first stored pixel is bottom-left (blue -> BGR 255,0,0).
    assert_eq!(&bytes[18..21], &[255, 0, 0]);
    assert_eq!(&bytes[21..24], &[255, 255, 255], "bottom-right white");
    assert_eq!(&bytes[24..27], &[0, 0, 255], "top-left red as BGR");
}

#[test]
fn mario_orbit_frame_orbits_behind_and_above() {
    let eye = Vec3::new(100.0, 200.0, -2264.0);
    // yaw 0 (+X heading), level pitch: camera 150 behind (-X), 24 above head.
    let (ce, look) = mario_orbit_frame(eye, 0.0, 0.0);
    assert!((ce.x - (eye.x - 150.0)).abs() < 1e-3, "{ce}");
    assert!((ce.y - eye.y).abs() < 1e-3);
    assert!((ce.z - (eye.z + 24.0)).abs() < 1e-3);
    assert!(look.dot(Vec3::X) > 0.98, "looks forward: {look}");
    // Pitch down (-0.8) raises the camera (elevation 0.8 rad) and pulls in.
    let (hi, _) = mario_orbit_frame(eye, 0.0, -0.8);
    assert!(hi.z > ce.z + 50.0, "camera rises: {} vs {}", hi.z, ce.z);
    assert!(hi.x > ce.x, "higher orbit pulls in horizontally");
    // Pitch up (+0.8) clamps elevation at -0.15: camera drops lowest.
    let (lo, _) = mario_orbit_frame(eye, 0.0, 0.8);
    assert!(lo.z < ce.z, "look-up drops camera: {} vs {}", lo.z, ce.z);
    // Yaw pi flips the behind direction.
    let (back, _) = mario_orbit_frame(eye, std::f32::consts::PI, 0.0);
    assert!((back.x - (eye.x + 150.0)).abs() < 1e-3, "{back}");
}

#[test]
fn old_save_without_seen_intro_lines_loads_empty() {
    let tmp_path = std::env::temp_dir().join("anox_game_test_old_save.txt");
    std::fs::write(
        &tmp_path,
        "map=zordos.bsp\nx=1.0\ny=2.0\nz=3.0\ncredits=50\n",
    )
    .unwrap();
    let loaded = load_game(&tmp_path.to_string_lossy()).expect("old-format save should load");
    let _ = std::fs::remove_file(&tmp_path);
    assert_eq!(loaded.map_name, "zordos.bsp");
    assert!(
        loaded.seen_intros.is_empty(),
        "pre-seen-intro saves start empty"
    );
}

#[test]
fn follower_pose_leader_and_trail_slots() {
    let ground = Vec3::new(100.0, 0.0, -200.0);
    let trail: Vec<Vec3> = (0..8)
        .map(|i| Vec3::new(100.0 - 20.0 * (i as f32 + 1.0), 0.0, -200.0))
        .collect();
    // Leader at the current ground point facing heading yaw.
    let (pos, face) = follower_pose(0, ground, &trail, 0.5);
    assert_eq!(pos, ground);
    assert_eq!(face, 0.5);
    // Slot 1: trail[1] (40 units back along -X), lateral -14 on Y, facing +X.
    let (pos, face) = follower_pose(1, ground, &trail, 0.0);
    assert_eq!(pos, Vec3::new(60.0, -14.0, -200.0));
    assert!((face - 0.0).abs() < 1e-6, "faces along trail: {face}");
    // Slot 2: trail[3] (80 back), lateral +14.
    let (pos, _) = follower_pose(2, ground, &trail, 0.0);
    assert_eq!(pos, Vec3::new(20.0, 14.0, -200.0));
    // Short trail falls back to the ground point.
    let (pos, _) = follower_pose(2, ground, &[], 0.0);
    assert_eq!(pos, Vec3::new(100.0, 14.0, -200.0));
}
