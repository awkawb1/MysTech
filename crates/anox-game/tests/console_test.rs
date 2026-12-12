//! Console cvar/bind execution tests (the deferred APE `Console` verbs
//! surveyed across all 175 retail `.ape` files: bind 85, gl_fog 71,
//! forcecursormode 40, pushbind/popbind 35, gamevar 30, invoke 14,
//! fov/speed/mouse cvars, loadgame/savegame/quit/ui_* aliases).
//!
//! Drives `setmusicdir`-style sequences through the real
//! `classify_ape_effects` + `process_ape_effects` pipeline against the
//! zordos fixture, mirroring `dmusic_game_test.rs`'s harness.

use std::collections::HashMap;
use std::path::PathBuf;

use anox_ape::{ApeEffect, ApeState};
use anox_bsp::BspFile;
use anox_game::{
    classify_ape_effects, console_clear_to_black, console_cursor_trail, console_degree_bounds,
    console_draw_entities, console_fog, console_fov_deg, console_mouse_sens, console_noclip,
    console_player_box, console_show_battle_grid, console_slot_save_path, console_walk_speed,
    parse_doors, process_ape_effects, push_cursor_trail, resolve_bind_command, ApeEffectRuntime,
    ApeEngineAction, CameraMode, PartyInventory, PhotoTargetKind, PlayerBox, CURSOR_TRAIL_MAX,
    DEFAULT_MOUSE_SENS,
};
use anox_sound::AudioOutput;
use glam::Vec3;

fn zordos_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-bsp/tests/fixtures/zordos.bsp")
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("anox-{label}-{}-{nonce}", std::process::id()))
}

struct Harness {
    bsp: BspFile,
    doors: Vec<anox_render::DoorState>,
    trains: Vec<anox_game::TrainState>,
    inventory: PartyInventory,
    catalog: HashMap<String, anox_game::ShopCatalogItem>,
    runtime: ApeEffectRuntime,
    audio: AudioOutput,
    state: ApeState,
    data_dir: String,
}

impl Harness {
    fn new() -> Option<Self> {
        let raw = std::fs::read(zordos_fixture()).ok()?;
        let bsp = BspFile::parse(&raw).ok()?;
        let doors = parse_doors(&bsp);
        Some(Self {
            bsp,
            doors,
            trains: Vec::new(),
            inventory: PartyInventory::default(),
            catalog: HashMap::new(),
            runtime: ApeEffectRuntime::default(),
            audio: AudioOutput::start(false),
            state: ApeState::new(),
            data_dir: unique_temp_dir("console").to_string_lossy().to_string(),
        })
    }

    fn run(&mut self, effects: &[ApeEffect]) {
        process_ape_effects(
            effects,
            &mut self.runtime,
            &self.bsp,
            &mut self.doors,
            &mut self.trains,
            &mut self.inventory,
            &self.catalog,
            &self.audio,
            &self.data_dir,
            None,
            &mut self.state,
        );
    }

    fn console(&mut self, cmd: &str) {
        self.run(&[ApeEffect::Console(cmd.to_string())]);
    }
}

#[test]
fn classify_covers_bind_gamevar_invoke_and_cvar_verbs() {
    let actions = classify_ape_effects(&[
        ApeEffect::Console("bind ESCAPE \"invoke 83:1005\"".to_string()),
        ApeEffect::Console("gamevar CURRENT_PLANET 1".to_string()),
        ApeEffect::Console("invoke 83:1005".to_string()),
        ApeEffect::Console("fov 90".to_string()),
        ApeEffect::Console("gl_fog .0001 .3 1 .3".to_string()),
        ApeEffect::Console("ui_playscene grumpos_scene4".to_string()),
        ApeEffect::Console("a3_playambient automap_x".to_string()),
        ApeEffect::Console("nosuchverb_xyz 1".to_string()),
    ]);
    assert!(
        matches!(&actions[0], ApeEngineAction::Bind { key, command } if key == "ESCAPE" && command == "invoke 83:1005"),
        "{actions:?}"
    );
    assert!(
        matches!(&actions[1], ApeEngineAction::SetGameVar { name, value } if name == "CURRENT_PLANET" && value == "1")
    );
    assert!(matches!(&actions[2], ApeEngineAction::Invoke { flow } if flow == "83:1005"));
    assert!(
        matches!(&actions[3], ApeEngineAction::SetConsoleVar { name, value } if name == "fov" && value == "90")
    );
    assert!(matches!(&actions[4], ApeEngineAction::SetConsoleVar { name, .. } if name == "gl_fog"));
    assert!(
        matches!(&actions[5], ApeEngineAction::PlayCine { script } if script == "grumpos_scene4")
    );
    assert!(
        matches!(&actions[6], ApeEngineAction::PlayAmbient { script } if script == "automap_x")
    );
    assert!(matches!(&actions[7], ApeEngineAction::Ignored { verb } if verb == "nosuchverb_xyz"));
    // Aliases from the retail ±cmd pattern.
    let alias = classify_ape_effects(&[ApeEffect::Console(
        "alias +rage \"gamevar @ControlRage 1\"".to_string(),
    )]);
    assert!(
        matches!(&alias[0], ApeEngineAction::Alias { name, body } if name == "+rage" && body == "gamevar @ControlRage 1"),
        "{alias:?}"
    );
}

#[test]
fn bind_stack_alias_and_dispatch_execute() {
    let Some(mut h) = Harness::new() else { return };
    h.console("bind ESCAPE \"invoke 83:1005\"");
    h.console("bind i invoke 666:48");
    h.console("alias +rage \"gamevar @ControlRage 1\"");
    h.console("alias -rage \"gamevar @ControlRage 0\"");
    h.console("bind mouse1 +rage");
    assert_eq!(
        h.runtime.key_binds.get("escape").map(|s| s.as_str()),
        Some("invoke 83:1005")
    );
    assert_eq!(
        h.runtime.key_binds.get("i").map(|s| s.as_str()),
        Some("invoke 666:48")
    );

    // Press expands the +rage alias; release expands -rage.
    assert_eq!(
        resolve_bind_command(&h.runtime, "mouse1", true).as_deref(),
        Some("gamevar @ControlRage 1")
    );
    assert_eq!(
        resolve_bind_command(&h.runtime, "mouse1", false).as_deref(),
        Some("gamevar @ControlRage 0")
    );
    // Plain binds fire on press only.
    assert_eq!(
        resolve_bind_command(&h.runtime, "escape", true).as_deref(),
        Some("invoke 83:1005")
    );
    assert_eq!(resolve_bind_command(&h.runtime, "escape", false), None);
    assert_eq!(resolve_bind_command(&h.runtime, "f9", true), None);

    // pushbind/popbind snapshot + restore.
    h.console("pushbind");
    h.console("unbind i");
    assert!(!h.runtime.key_binds.contains_key("i"));
    h.console("popbind");
    assert_eq!(
        h.runtime.key_binds.get("i").map(|s| s.as_str()),
        Some("invoke 666:48")
    );

    // unbindall clears binds but not aliases.
    h.console("unbindall");
    assert!(h.runtime.key_binds.is_empty());
    assert!(h.runtime.aliases.contains_key("+rage"));
}

#[test]
fn gamevar_sets_ape_state_and_pending_flags_queue() {
    let Some(mut h) = Harness::new() else { return };
    h.console("gamevar CURRENT_PLANET 3");
    assert_eq!(h.state.get_float("CURRENT_PLANET"), 3.0);
    h.console("gamevar anox_cursortrailstate 1; fov 60");
    assert_eq!(h.state.get_float("anox_cursortrailstate"), 1.0);
    assert_eq!(console_fov_deg(&h.runtime), 60.0);

    h.console("invoke 83:1005");
    assert_eq!(h.runtime.pending_invoke.as_deref(), Some("83:1005"));
    h.console("savegame 8888");
    assert_eq!(h.runtime.pending_save_slot.as_deref(), Some("8888"));
    h.console("loadgame 903");
    assert_eq!(h.runtime.pending_load_slot.as_deref(), Some("903"));
    h.console("ui_closeallwindows");
    assert!(h.runtime.pending_close_dialogue);
    h.console("quit");
    assert!(h.runtime.pending_quit);
    // None of these were counted as ignored.
    assert_eq!(h.runtime.ignored_counts.get("gamevar"), None);
    assert_eq!(h.runtime.ignored_counts.get("invoke"), None);
    assert_eq!(h.runtime.ignored_counts.get("fov"), None);

    // Map-scoped clear drops pendings but keeps binds/cvars.
    h.console("bind space \"invoke 111:5\"");
    h.runtime.clear_map_scoped();
    assert_eq!(h.runtime.pending_invoke, None);
    assert!(!h.runtime.pending_quit);
    assert!(h.runtime.key_binds.contains_key("space"));
    assert_eq!(console_fov_deg(&h.runtime), 60.0);
}

#[test]
fn cvar_helpers_read_stored_values() {
    let Some(mut h) = Harness::new() else { return };
    // Defaults before any console command.
    assert_eq!(console_fov_deg(&h.runtime), 75.0);
    assert_eq!(console_walk_speed(&h.runtime), anox_game::WALK_SPEED);
    assert!(!console_noclip(&h.runtime));
    assert_eq!(
        console_mouse_sens(&h.runtime),
        (DEFAULT_MOUSE_SENS, DEFAULT_MOUSE_SENS)
    );

    h.console("cl_forwardspeed 80; cl_sidespeed 80; noclip on; fov 150");
    assert_eq!(console_walk_speed(&h.runtime), 80.0);
    assert!(console_noclip(&h.runtime));
    assert_eq!(console_fov_deg(&h.runtime), 150.0);

    h.console("sensitivity 6");
    let (yaw, pitch) = console_mouse_sens(&h.runtime);
    assert!(
        (yaw - DEFAULT_MOUSE_SENS * 2.0).abs() < 1e-9,
        "sensitivity 6 doubles: {yaw}"
    );
    assert!((pitch - DEFAULT_MOUSE_SENS * 2.0).abs() < 1e-9);

    h.console("m_yaw 0.022");
    let (yaw, pitch) = console_mouse_sens(&h.runtime);
    assert!(
        (yaw - 0.022).abs() < 1e-9,
        "m_yaw overrides yaw axis: {yaw}"
    );
    assert!(
        (pitch - DEFAULT_MOUSE_SENS * 2.0).abs() < 1e-9,
        "pitch keeps sensitivity scale: {pitch}"
    );

    // Stored-only cvars round-trip verbatim (gl_fog args preserved).
    h.console("gl_fog .0001 .3 1 .3");
    assert_eq!(
        h.runtime.console_vars.get("gl_fog").map(|s| s.as_str()),
        Some(".0001 .3 1 .3")
    );

    // Slot paths are sanitized single filenames.
    assert_eq!(console_slot_save_path("8888"), "savegame-8888.txt");
    assert_eq!(
        console_slot_save_path("../evil/x"),
        "savegame-___evil_x.txt"
    );
    assert_eq!(console_slot_save_path(""), "savegame.txt");
}

#[test]
fn console_fog_parses_retail_tuples_and_allow_toggle() {
    let Some(mut h) = Harness::new() else { return };
    assert_eq!(console_fog(&h.runtime), None, "no gl_fog set yet");

    // Retail slime-pit ramp value (ballotine): intensity + RGB.
    h.console("gl_fog .0003 .3 1 .3");
    let fog = console_fog(&h.runtime).expect("fog resolves after gl_fog");
    assert!((fog.density - 0.0003).abs() < 1e-9);
    assert_eq!(fog.color, [0.3, 1.0, 0.3]);

    // RGB above 1 clamps (retail global05 preset .00004 .5 3 4).
    h.console("gl_fog .00004 .5 3 4");
    let fog = console_fog(&h.runtime).expect("fog resolves");
    assert_eq!(fog.color, [0.5, 1.0, 1.0]);

    // Zero intensity disables; gl_allow_fog 0 is the master toggle.
    h.console("gl_fog 0 0 0 0");
    assert_eq!(console_fog(&h.runtime), None);
    h.console("gl_fog .001 0 0 1");
    assert!(console_fog(&h.runtime).is_some());
    h.console("gl_allow_fog 0");
    assert_eq!(console_fog(&h.runtime), None);
    h.console("gl_allow_fog 1");
    assert!(console_fog(&h.runtime).is_some());
}

#[test]
fn console_bbox_parses_retail_values_feet_relative() {
    let Some(mut h) = Harness::new() else { return };
    assert_eq!(console_player_box(&h.runtime), PlayerBox::DEFAULT, "unset");

    // Retail ballotine map-entry value: feet-relative (minz 0, height
    // 24), translated to eye-relative by the 40-unit eye height.
    h.console("bbox -10 -10 0 10 10 24");
    assert_eq!(
        console_player_box(&h.runtime),
        PlayerBox {
            mins: Vec3::new(-10.0, -10.0, -40.0),
            maxs: Vec3::new(10.0, 10.0, -16.0),
        }
    );

    // Retail museumnight full-size value (height 64).
    h.console("bbox -16 -16 0 16 16 64");
    assert_eq!(
        console_player_box(&h.runtime),
        PlayerBox {
            mins: Vec3::new(-16.0, -16.0, -40.0),
            maxs: Vec3::new(16.0, 16.0, 24.0),
        }
    );

    // Malformed (too few components) and inverted boxes fall back.
    h.console("bbox -10 -10 0");
    assert_eq!(console_player_box(&h.runtime), PlayerBox::DEFAULT);
    h.console("bbox 10 10 24 -10 -10 0");
    assert_eq!(console_player_box(&h.runtime), PlayerBox::DEFAULT);
}

#[test]
fn battle_verbs_classify_process_and_map_scope_clear() {
    // Classification: Console battlewin/resetbattle + Extern resetbattle.
    let actions = classify_ape_effects(&[
        ApeEffect::Console("battlewin".to_string()),
        ApeEffect::Console("resetbattle levant225".to_string()),
        ApeEffect::Extern("resetbattle warshipbay0".to_string()),
    ]);
    assert!(
        matches!(actions[0], ApeEngineAction::BattleWin),
        "{actions:?}"
    );
    assert!(
        matches!(&actions[1], ApeEngineAction::ResetBattle { bed } if bed == "levant225"),
        "{actions:?}"
    );
    assert!(
        matches!(&actions[2], ApeEngineAction::ResetBattle { bed } if bed == "warshipbay0"),
        "{actions:?}"
    );

    let Some(mut h) = Harness::new() else { return };
    h.console("battlewin");
    assert!(h.runtime.pending_battlewin);
    h.console("resetbattle levant225");
    h.console("resetbattle warshipbay0");
    assert_eq!(
        h.runtime.pending_battle_resets,
        ["levant225".to_string(), "warshipbay0".to_string()]
    );
    // Executed, not ignored and not merely stored as cvars.
    assert_eq!(h.runtime.ignored_counts.get("battlewin"), None);
    assert_eq!(h.runtime.ignored_counts.get("resetbattle"), None);
    assert!(!h.runtime.console_vars.contains_key("battlewin"));

    // Map-scoped clear drops both pendings.
    h.runtime.clear_map_scoped();
    assert!(!h.runtime.pending_battlewin);
    assert!(h.runtime.pending_battle_resets.is_empty());
}

#[test]
fn render_toggle_cvars_read_back() {
    let Some(mut h) = Harness::new() else { return };
    assert!(console_draw_entities(&h.runtime), "default draws entities");
    assert!(
        !console_clear_to_black(&h.runtime),
        "default keeps BACKGROUND clear"
    );

    h.console("r_drawentities 0; gl_cleartoblack 1");
    assert!(!console_draw_entities(&h.runtime));
    assert!(console_clear_to_black(&h.runtime));

    h.console("r_drawentities 1; gl_cleartoblack 0");
    assert!(console_draw_entities(&h.runtime));
    assert!(!console_clear_to_black(&h.runtime));

    // showbattlegrid defaults off; tutorial switches turn it on.
    assert!(!console_show_battle_grid(&h.runtime));
    h.console("showbattlegrid 1");
    assert!(console_show_battle_grid(&h.runtime));
    h.console("showbattlegrid 0");
    assert!(!console_show_battle_grid(&h.runtime));
}

#[test]
fn camera_mode_verbs_classify_and_transition() {
    let actions = classify_ape_effects(&[
        ApeEffect::Console("caminit firstperson".to_string()),
        ApeEffect::Console("caminit".to_string()),
        ApeEffect::Extern("caminit mario".to_string()),
        ApeEffect::Console("camkill".to_string()),
        ApeEffect::Extern("cam_anoxmariomode 0".to_string()),
        ApeEffect::Console("cam_anoxmariomode 1".to_string()),
    ]);
    assert!(
        matches!(&actions[0], ApeEngineAction::CamInit { mode } if mode == "firstperson"),
        "{actions:?}"
    );
    assert!(
        matches!(&actions[1], ApeEngineAction::CamInit { mode } if mode.is_empty()),
        "{actions:?}"
    );
    assert!(
        matches!(&actions[2], ApeEngineAction::CamInit { mode } if mode == "mario"),
        "{actions:?}"
    );
    assert!(
        matches!(actions[3], ApeEngineAction::CamKill),
        "{actions:?}"
    );
    assert!(
        matches!(actions[4], ApeEngineAction::CamMarioMode { enabled: false }),
        "{actions:?}"
    );
    assert!(
        matches!(actions[5], ApeEngineAction::CamMarioMode { enabled: true }),
        "{actions:?}"
    );

    let Some(mut h) = Harness::new() else { return };
    assert_eq!(h.runtime.camera_mode, CameraMode::Mario, "retail default");
    h.console("caminit firstperson");
    assert_eq!(h.runtime.camera_mode, CameraMode::FirstPerson);
    h.console("caminit");
    assert_eq!(
        h.runtime.camera_mode,
        CameraMode::Mario,
        "bare caminit restores default"
    );
    h.console("cam_anoxmariomode 0");
    assert_eq!(h.runtime.camera_mode, CameraMode::Killed);
    h.console("cam_anoxmariomode 1");
    assert_eq!(h.runtime.camera_mode, CameraMode::Mario);

    // camkill tears down the dialogue rig too.
    h.runtime.dialogue_camera.focus_point = Some(Vec3::new(1.0, 2.0, 3.0));
    assert!(h.runtime.dialogue_camera.is_active());
    h.console("camkill");
    assert_eq!(h.runtime.camera_mode, CameraMode::Killed);
    assert!(!h.runtime.dialogue_camera.is_active());

    // Bounds cvars parse as degree pairs (retail biggun/crevice99 values).
    assert_eq!(
        console_degree_bounds(&h.runtime, "firstperson_yawbounds"),
        None
    );
    h.console(
        "firstperson_yawbounds 40 200; firstperson_pitchbounds -55 55; cylcam_yawbounds 270 180",
    );
    assert_eq!(
        console_degree_bounds(&h.runtime, "firstperson_yawbounds"),
        Some((40.0, 200.0))
    );
    assert_eq!(
        console_degree_bounds(&h.runtime, "firstperson_pitchbounds"),
        Some((-55.0, 55.0))
    );
    assert_eq!(
        console_degree_bounds(&h.runtime, "cylcam_yawbounds"),
        Some((270.0, 180.0))
    );
}

#[test]
fn cursor_trail_toggle_and_sampling() {
    let Some(mut h) = Harness::new() else { return };
    assert!(!console_cursor_trail(&h.runtime), "default off");
    h.console("gl_cursortrail 1");
    assert!(console_cursor_trail(&h.runtime));
    h.console("gl_cursortrail 0");
    assert!(!console_cursor_trail(&h.runtime));
    h.console("gl_cursortrail 1");

    // Too-close samples are ignored; the cap drops the oldest.
    push_cursor_trail(&mut h.runtime, (100.0, 100.0));
    push_cursor_trail(&mut h.runtime, (101.0, 100.0));
    assert_eq!(
        h.runtime.cursor_trail.len(),
        1,
        "sub-3-unit move not sampled"
    );
    for i in 0..40 {
        push_cursor_trail(&mut h.runtime, (100.0 + i as f32 * 10.0, 100.0));
    }
    assert_eq!(h.runtime.cursor_trail.len(), CURSOR_TRAIL_MAX);
    assert_eq!(h.runtime.cursor_trail.last(), Some(&(490.0, 100.0)));

    h.runtime.clear_map_scoped();
    assert!(h.runtime.cursor_trail.is_empty(), "trail is map-scoped");
}

#[test]
fn photo_verbs_classify_process_and_map_scope_clear() {
    let actions = classify_ape_effects(&[
        ApeEffect::Console("photo_toggle".to_string()),
        ApeEffect::Extern("photo_findentity @poo sequence 10:0701".to_string()),
        ApeEffect::Extern("photo_findentity redcount1 targetname redbipidri1".to_string()),
        ApeEffect::Extern("PHOTO_FindEntity CLUE1 targetname treeclue".to_string()),
    ]);
    assert!(
        matches!(actions[0], ApeEngineAction::PhotoToggle),
        "{actions:?}"
    );
    assert!(
        matches!(&actions[1], ApeEngineAction::PhotoFindEntity { var, kind, spec }
            if var == "@poo" && *kind == PhotoTargetKind::Sequence && spec == "10:0701"),
        "{actions:?}"
    );
    assert!(
        matches!(&actions[2], ApeEngineAction::PhotoFindEntity { var, kind, spec }
            if var == "redcount1" && *kind == PhotoTargetKind::Targetname && spec == "redbipidri1"),
        "{actions:?}"
    );
    assert!(
        matches!(&actions[3], ApeEngineAction::PhotoFindEntity { var, kind, spec }
            if var == "CLUE1" && *kind == PhotoTargetKind::Targetname && spec == "treeclue"),
        "{actions:?}"
    );

    let Some(mut h) = Harness::new() else { return };
    h.console("photo_toggle");
    assert!(h.runtime.pending_photo_toggle);
    h.run(&[ApeEffect::Extern(
        "photo_findentity @poo sequence 10:0701".to_string(),
    )]);
    assert_eq!(h.runtime.photo_targets.len(), 1);
    assert_eq!(h.runtime.photo_targets[0].var, "@poo");
    assert!(!h.runtime.photo_targets[0].done);
    assert_eq!(h.runtime.ignored_counts.get("photo_findentity"), None);

    h.runtime.photo_mode = true;
    h.runtime.clear_map_scoped();
    assert!(!h.runtime.pending_photo_toggle);
    assert!(
        !h.runtime.photo_mode,
        "photo mode does not persist across maps"
    );
    assert!(h.runtime.photo_targets.is_empty());
}
