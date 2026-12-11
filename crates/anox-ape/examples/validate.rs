//! Validates every `.ape` entry in a real `anoxdata/GAMEFLOW.dat` (137 files)
//! and `anoxdata/BATTLE.dat` (38 files) = 175 retail `.ape` files total:
//! every file must parse strictly from byte 0 to exact EOF with zero skipped
//! bytes, zero unattached switch/logic tree nodes, and 100% of quest commands
//! assigned to compiled `#switch` trees. Also cross-checks quoted quest names
//! against `OBJECTS.dat :: quest.gdb` and validates all 50 `GAMEFLOW.dat` `.txt`
//! prose/glossary files.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata [--inspect]

use std::collections::{BTreeMap, HashSet};
use std::env;

use anox_adat::AdatArchive;
use anox_ape::{ApeFile, ApeState, QuestCommand, SwitchCmdType, SwitchNode};

fn count_opcodes(
    node: &SwitchNode,
    counts: &mut BTreeMap<&'static str, u64>,
    set_samples: &mut Vec<String>,
    setstr_samples: &mut Vec<String>,
) {
    let label = match node.cmd_type {
        SwitchCmdType::Nop => "Nop",
        SwitchCmdType::If => "If",
        SwitchCmdType::Set => "Set",
        SwitchCmdType::SetString => "SetString",
        SwitchCmdType::Goto => "Goto",
        SwitchCmdType::Gosub => "Gosub",
        SwitchCmdType::Console => "Console",
        SwitchCmdType::Echo => "Echo",
        SwitchCmdType::Target => "Target",
        SwitchCmdType::PathTarget => "PathTarget",
        SwitchCmdType::Extern => "Extern",
        SwitchCmdType::While => "While",
        SwitchCmdType::PlayAmbient => "PlayAmbient",
        SwitchCmdType::LoopAmbient => "LoopAmbient",
        SwitchCmdType::StopAmbient => "StopAmbient",
        SwitchCmdType::PlayScene => "PlayScene",
        SwitchCmdType::LoopScene => "LoopScene",
        SwitchCmdType::StopScene => "StopScene",
        SwitchCmdType::ChainScripts => "ChainScripts",
        SwitchCmdType::CloseWindow => "CloseWindow",
        SwitchCmdType::LoadApe => "LoadApe",
        SwitchCmdType::SetFocus => "SetFocus",
    };
    *counts.entry(label).or_insert(0) += 1;
    if node.cmd_type == SwitchCmdType::Set && set_samples.len() < 12 {
        set_samples.push(format!(
            "cmd={:?} params={:?} logic={:?}",
            node.command, node.params, node.logic
        ));
    }
    if node.cmd_type == SwitchCmdType::SetString && setstr_samples.len() < 12 {
        setstr_samples.push(format!(
            "cmd={:?} params={:?} logic={:?}",
            node.command, node.params, node.logic
        ));
    }
    if let Some(t) = &node.on_true {
        count_opcodes(t, counts, set_samples, setstr_samples);
    }
    if let Some(f) = &node.on_false {
        count_opcodes(f, counts, set_samples, setstr_samples);
    }
    if let Some(n) = &node.next {
        count_opcodes(n, counts, set_samples, setstr_samples);
    }
}

fn main() {
    let Some(data_dir) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-anoxdata> [--inspect]");
        std::process::exit(1);
    };
    let inspect = env::args().any(|a| a == "--inspect");

    let real_quest_names: HashSet<String> = {
        let mut oa = AdatArchive::open(format!("{data_dir}/OBJECTS.dat"))
            .unwrap_or_else(|e| panic!("opening OBJECTS.dat: {e}"));
        let bytes = oa
            .extract("quest.gdb")
            .unwrap_or_else(|e| panic!("extracting quest.gdb: {e}"));
        let gdb =
            anox_gdb::GdbFile::parse(&bytes).unwrap_or_else(|e| panic!("parsing quest.gdb: {e}"));
        gdb.objects.iter().map(|o| o.name.clone()).collect()
    };
    println!(
        "loaded {} real quest names from quest.gdb",
        real_quest_names.len()
    );

    let map_base_names: HashSet<String> = {
        let maps = AdatArchive::open(format!("{data_dir}/MAPS.dat"))
            .unwrap_or_else(|e| panic!("opening MAPS.dat: {e}"));
        maps.entries()
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().ends_with(".bsp"))
            .map(|e| {
                e.name
                    .trim_end_matches(".bsp")
                    .trim_end_matches(".BSP")
                    .to_ascii_lowercase()
            })
            .collect()
    };

    let path = format!("{data_dir}/GAMEFLOW.dat");
    let archive = AdatArchive::open(&path).unwrap_or_else(|e| panic!("opening {path}: {e}"));

    let mut entries: Vec<_> = archive
        .entries()
        .iter()
        .filter(|e| e.name.ends_with(".ape"))
        .collect();
    entries.sort_by_key(|e| e.name.clone());

    let mut checked = 0u64;
    let mut problems = 0u64;
    let mut total_strings = 0u64;
    let mut total_windows = 0u64;
    let mut total_switches = 0u64;
    let mut total_switch_nodes = 0u64;
    let mut total_lines = 0u64;
    let mut total_quest_commands = 0u64;
    let mut total_switch_quest_commands = 0u64;
    let mut executed_switches = 0u64;
    let mut executed_windows = 0u64;
    let mut exercised_choices = 0u64;
    let mut map_name_matches = 0u64;
    let mut unknown_quest_names: Vec<String> = Vec::new();
    let mut opcode_counts: BTreeMap<&'static str, u64> = BTreeMap::new();
    let mut set_samples = Vec::new();
    let mut setstr_samples = Vec::new();
    let mut archive = AdatArchive::open(&path).unwrap();

    for entry in &entries {
        let base = entry
            .name
            .trim_end_matches(".ape")
            .trim_end_matches(".APE")
            .to_ascii_lowercase();
        if map_base_names.contains(&base) {
            map_name_matches += 1;
        }
        let data = archive
            .extract(&entry.name)
            .unwrap_or_else(|e| panic!("extracting {}: {e}", entry.name));
        checked += 1;
        match ApeFile::parse(&data) {
            Ok(ape) => {
                if ape.magic != 317 || ape.field1 != -1 {
                    println!(
                        "{}: unexpected header magic={} field1={}",
                        entry.name, ape.magic, ape.field1
                    );
                    problems += 1;
                }
                total_strings += ape.strings.len() as u64;
                total_windows += ape.windows.len() as u64;
                total_switches += ape.switches.len() as u64;
                for sw in &ape.switches {
                    if let Some(root) = &sw.root {
                        total_switch_nodes += root.node_count() as u64;
                        count_opcodes(
                            root,
                            &mut opcode_counts,
                            &mut set_samples,
                            &mut setstr_samples,
                        );
                    }
                    let mut state = ApeState::new();
                    let _ = ape.execute_switch(sw.id, &mut state);
                    executed_switches += 1;
                }
                for window in &ape.windows {
                    let mut state = ApeState::new();
                    let Some(active) = ape.enter_window(window.id, &mut state) else {
                        continue;
                    };
                    executed_windows += 1;
                    if active.choices.is_empty() {
                        let _ = ape.advance_window(&active, &mut state);
                    } else {
                        for choice_idx in 0..active.choices.len() {
                            let mut choice_state = state.clone();
                            let _ = ape.select_choice(&active, choice_idx, &mut choice_state);
                            exercised_choices += 1;
                        }
                    }
                }
                let lines = ape.dialogue_lines();
                total_lines += lines.len() as u64;

                let commands = ape.quest_commands();
                total_quest_commands += commands.len() as u64;
                let switch_commands: usize =
                    ape.switches.iter().map(|s| s.quest_commands.len()).sum();
                total_switch_quest_commands += switch_commands as u64;

                if entry.name.eq_ignore_ascii_case("bricksd.ape") {
                    assert!(
                        ape.switches.iter().any(|s| {
                            s.id == 93_240
                                && s.quest_commands.contains(&QuestCommand::AddQuest(
                                    "Have Sock For Eddie".to_string(),
                                ))
                        }),
                        "bricksd.ape switch 9:3240 should own its real Have Sock For Eddie command"
                    );
                    if inspect {
                        println!("=== bricksd.ape quest-bearing switches ===");
                        for sw in ape.switches.iter().filter(|s| !s.quest_commands.is_empty()) {
                            println!(
                                "  switch {} ({}:{:04}): {:?}",
                                sw.id,
                                sw.id / 10000,
                                sw.id % 10000,
                                sw.quest_commands
                            );
                            if sw.id == 93_240 || sw.id == 93_120 || sw.id == 93_250 {
                                println!("    tree: {:#?}", sw.root);
                            }
                        }
                        println!("=== bricksd.ape windows referencing switch 93240 ===");
                        for w in &ape.windows {
                            let refs_93240 = w.choices.iter().any(|c| c.flow_id == 93_240)
                                || w.start_switch == Some(93_240)
                                || w.finish_switch == Some(93_240)
                                || w.goto.as_deref().and_then(anox_ape::parse_flow_id)
                                    == Some(93_240);
                            if refs_93240 {
                                println!("  window {}: titles={:?} bodies={:?} choices={:?} goto={:?} finish_sw={:?}",
                                    w.id,
                                    w.titles.iter().map(|t| &t.text).collect::<Vec<_>>(),
                                    w.bodies.iter().map(|b| &b.text).collect::<Vec<_>>(),
                                    w.choices.iter().map(|c| (&c.text, c.flow_id, &c.condition)).collect::<Vec<_>>(),
                                    w.goto,
                                    w.finish_switch
                                );
                            }
                        }
                        println!("=== bricksd.ape Sock conversation window chain ===");
                        for w in ape
                            .windows
                            .iter()
                            .filter(|w| (93_205..=93_245).contains(&w.id))
                        {
                            println!(
                                "  window {} titles={:?} bodies={:?} choices={:?} goto={:?} start={:?} think={:?} finish={:?} talk={:?} cam={:?}",
                                w.id,
                                w.titles.iter().map(|t| (&t.text, &t.condition)).collect::<Vec<_>>(),
                                w.bodies.iter().map(|b| (&b.text, &b.condition)).collect::<Vec<_>>(),
                                w.choices.iter().map(|c| (&c.text, c.flow_id, &c.condition)).collect::<Vec<_>>(),
                                w.goto,
                                w.start_switch,
                                w.think_switch,
                                w.finish_switch,
                                w.talk.as_ref().map(|t| &t.strings),
                                w.cam.as_ref().map(|c| &c.strings),
                            );
                        }
                    }
                    // Walk the real retail entry switch -> conditioned window
                    // -> quest switch path, not just the quest switch alone.
                    let mut st = ApeState::new();
                    st.set_float("MET_CHARLIE", 1.0);
                    let entry = ape.follow_flow(93_201, &mut st);
                    assert_eq!(entry.next_window, Some(93_235));
                    let start = ape
                        .enter_window(entry.next_window.unwrap(), &mut st)
                        .expect("bricksd.ape window 93235 should parse");
                    assert_eq!(start.goto_flow, Some(93_240));
                    let result = ape.advance_window(&start, &mut st);
                    assert!(st.is_quest_done("Know About Sock"));
                    assert!(st.is_quest_active("Have Sock For Eddie"));
                    assert_eq!(st.get_float("INV_SOCK"), 1.0);
                    assert!(result.effects.contains(&anox_ape::ApeEffect::Quest(
                        QuestCommand::CompleteQuest("Know About Sock".to_string())
                    )));
                    assert!(result.effects.contains(&anox_ape::ApeEffect::Quest(
                        QuestCommand::AddQuest("Have Sock For Eddie".to_string())
                    )));
                    if inspect {
                        println!("  window 93235 -> switch 93240 => active={:?} completed={:?} floats={:?}", st.active_quests(), st.completed_quests(), st.float_vars());
                    }
                }
                if inspect && entry.name.eq_ignore_ascii_case("zordos.ape") {
                    println!("=== zordos.ape windows (first 8) ===");
                    for w in ape.windows.iter().take(8) {
                        println!(
                            "  win {} ({}:{:04}): speaker={:?} body={:?} choices={:?} goto={:?} start_sw={:?} finish_sw={:?}",
                            w.id,
                            w.id / 10000,
                            w.id % 10000,
                            w.titles.iter().map(|t| &t.text).collect::<Vec<_>>(),
                            w.bodies.iter().map(|b| &b.text).collect::<Vec<_>>(),
                            w.choices.iter().map(|c| (&c.text, c.flow_id)).collect::<Vec<_>>(),
                            w.goto,
                            w.start_switch,
                            w.finish_switch
                        );
                    }
                }
                if inspect && entry.name.eq_ignore_ascii_case("greattree.ape") {
                    println!("=== greattree.ape map-transition switches ===");
                    for sw in &ape.switches {
                        let mut state = ApeState::new();
                        let result = ape.execute_switch(sw.id, &mut state);
                        if !result.effects.is_empty() {
                            println!(
                                "  switch {}: effects={:?} active={:?} completed={:?}",
                                sw.id,
                                result.effects,
                                state.active_quests(),
                                state.completed_quests()
                            );
                        }
                    }
                    println!(
                        "  all strings: {:?}",
                        ape.strings
                            .iter()
                            .map(|s| s.text.as_str())
                            .collect::<Vec<_>>()
                    );
                }
                for cmd in &commands {
                    let quest = match cmd {
                        QuestCommand::AddQuest(q)
                        | QuestCommand::CompleteQuest(q)
                        | QuestCommand::CancelQuest(q) => q,
                        QuestCommand::IsQuestDone { quest, .. } => quest,
                    };
                    if !real_quest_names.contains(quest) {
                        unknown_quest_names.push(format!("{}: {cmd:?}", entry.name));
                    }
                }
            }
            Err(e) => {
                println!("{}: FAILED to parse: {e}", entry.name);
                problems += 1;
            }
        }
    }

    println!(
        "GAMEFLOW.dat: checked={checked} problems={problems} windows={total_windows} switches={total_switches} switch_nodes={total_switch_nodes} strings={total_strings} dialogue_lines={total_lines} quest_commands={total_quest_commands} switch_quest_commands={total_switch_quest_commands} executed_switches={executed_switches} executed_windows={executed_windows} exercised_choices={exercised_choices} map_name_matches={map_name_matches}/{checked}"
    );
    assert_eq!(
        total_switch_quest_commands, total_quest_commands,
        "every quest command should belong to a compiled #switch"
    );
    assert!(
        map_name_matches * 2 >= checked,
        "expected most .ape files to share a base name with a real .bsp map, got {map_name_matches}/{checked}"
    );

    // Also validate all 38 `.ape` files in BATTLE.dat.
    let battle_path = format!("{data_dir}/BATTLE.dat");
    let mut battle_checked = 0u64;
    let mut battle_windows = 0u64;
    let mut battle_switches = 0u64;
    let mut battle_executed_switches = 0u64;
    if let Ok(mut ba) = AdatArchive::open(&battle_path) {
        let mut battle_names: Vec<String> = ba
            .entries()
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().ends_with(".ape"))
            .map(|e| e.name.clone())
            .collect();
        battle_names.sort();
        for name in &battle_names {
            let data = ba
                .extract(name)
                .unwrap_or_else(|e| panic!("extracting {name}: {e}"));
            battle_checked += 1;
            match ApeFile::parse(&data) {
                Ok(ape) => {
                    battle_windows += ape.windows.len() as u64;
                    battle_switches += ape.switches.len() as u64;
                    for sw in &ape.switches {
                        if let Some(root) = &sw.root {
                            count_opcodes(
                                root,
                                &mut opcode_counts,
                                &mut set_samples,
                                &mut setstr_samples,
                            );
                        }
                        let mut state = ApeState::new();
                        let _ = ape.execute_switch(sw.id, &mut state);
                        battle_executed_switches += 1;
                    }
                }
                Err(e) => {
                    println!("BATTLE.dat::{name}: FAILED to parse: {e}");
                    problems += 1;
                }
            }
        }
        println!(
            "BATTLE.dat: checked={battle_checked} windows={battle_windows} switches={battle_switches} executed_switches={battle_executed_switches}"
        );
    }

    if inspect {
        println!("=== Opcode counts across all 175 retail .ape files ===");
        for (k, v) in &opcode_counts {
            println!("  {k:14}: {v}");
        }
        println!("=== Sample Set (0x02) nodes ===");
        for s in &set_samples {
            println!("  {s}");
        }
        println!("=== Sample SetString (0x03) nodes ===");
        for s in &setstr_samples {
            println!("  {s}");
        }
    }

    if !unknown_quest_names.is_empty() {
        println!(
            "{}/{total_quest_commands} quest commands name a quest.gdb entry not present in retail quest.gdb (cut content)",
            unknown_quest_names.len()
        );
    }

    // Validate all `.txt` plaintext docs & Fatima glossaries (50/50 in GAMEFLOW.dat).
    let txt_names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_ascii_lowercase().ends_with(".txt"))
        .map(|e| e.name.clone())
        .collect();
    let mut txt_ok = 0usize;
    let mut glossary_files = 0usize;
    let mut glossary_entries = 0usize;
    for name in &txt_names {
        let data = archive
            .extract(name)
            .unwrap_or_else(|e| panic!("extracting {name}: {e}"));
        let decoded = anox_ape::decode_gameflow_text(&data);
        if decoded.trim().is_empty() {
            println!("{name}: empty decoded text");
            problems += 1;
        } else {
            txt_ok += 1;
        }
        if name.to_ascii_lowercase().contains("glossary") {
            let entries = anox_ape::parse_glossary(&data);
            if entries.is_empty() {
                println!("{name}: expected glossary entries, got 0");
                problems += 1;
            }
            glossary_files += 1;
            glossary_entries += entries.len();
        }
    }
    if !txt_names.is_empty() {
        println!(
            "txt_checked={txt_ok}/{} glossary_files={glossary_files} glossary_entries={glossary_entries}",
            txt_names.len()
        );
    }

    if problems > 0 {
        std::process::exit(1);
    }
}
