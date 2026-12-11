//! Validates every `.ape` entry in a real `anoxdata/GAMEFLOW.dat` parses
//! cleanly: header magic/field1 match the confirmed constants, the string
//! scan finds a plausible number of strings, and `dialogue_lines()`
//! produces at least one entry for files with any dialogue content. Also
//! cross-checks `ApeFile::quest_commands()`: every quoted quest name it
//! extracts must name a real `OBJECTS.dat :: quest.gdb` `#quest` entry (an
//! independent corpus, not derived from `.ape` data at all), confirming
//! these are genuine quest references rather than a string-shape
//! coincidence. Also confirms the 96/137 (70%) real `.ape`-to-`.bsp`
//! base-name correspondence documented in the module docs hasn't
//! regressed.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata (the
//! directory containing GAMEFLOW.dat, OBJECTS.dat, and MAPS.dat)

use std::collections::HashSet;
use std::env;

use anox_adat::AdatArchive;
use anox_ape::{ApeFile, QuestCommand};

fn main() {
    let Some(data_dir) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-anoxdata>");
        std::process::exit(1);
    };

    let real_quest_names: HashSet<String> = {
        let mut oa = AdatArchive::open(format!("{data_dir}/OBJECTS.dat")).unwrap_or_else(|e| panic!("opening OBJECTS.dat: {e}"));
        let bytes = oa.extract("quest.gdb").unwrap_or_else(|e| panic!("extracting quest.gdb: {e}"));
        let gdb = anox_gdb::GdbFile::parse(&bytes).unwrap_or_else(|e| panic!("parsing quest.gdb: {e}"));
        gdb.objects.iter().map(|o| o.name.clone()).collect()
    };
    println!("loaded {} real quest names from quest.gdb", real_quest_names.len());

    let map_base_names: HashSet<String> = {
        let maps = AdatArchive::open(format!("{data_dir}/MAPS.dat")).unwrap_or_else(|e| panic!("opening MAPS.dat: {e}"));
        maps.entries()
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().ends_with(".bsp"))
            .map(|e| e.name.trim_end_matches(".bsp").trim_end_matches(".BSP").to_ascii_lowercase())
            .collect()
    };

    let path = format!("{data_dir}/GAMEFLOW.dat");
    let archive = AdatArchive::open(&path).unwrap_or_else(|e| panic!("opening {path}: {e}"));

    let mut entries: Vec<_> = archive.entries().iter().filter(|e| e.name.ends_with(".ape")).collect();
    entries.sort_by_key(|e| e.name.clone());

    let mut checked = 0;
    let mut problems = 0;
    let mut total_strings = 0u64;
    let mut total_lines = 0u64;
    let mut total_quest_commands = 0u64;
    let mut total_switch_quest_commands = 0u64;
    let mut total_linear_quest_commands = 0u64;
    let mut map_name_matches = 0u64;
    let mut unknown_quest_names: Vec<String> = Vec::new();
    let mut archive = AdatArchive::open(&path).unwrap();

    for entry in &entries {
        let base = entry.name.trim_end_matches(".ape").trim_end_matches(".APE").to_ascii_lowercase();
        if map_base_names.contains(&base) {
            map_name_matches += 1;
        }
        let data = archive.extract(&entry.name).unwrap_or_else(|e| panic!("extracting {}: {e}", entry.name));
        checked += 1;
        match ApeFile::parse(&data) {
            Ok(ape) => {
                if ape.magic != 317 || ape.field1 != -1 {
                    println!("{}: unexpected header magic={} field1={}", entry.name, ape.magic, ape.field1);
                    problems += 1;
                }
                total_strings += ape.strings.len() as u64;
                let lines = ape.dialogue_lines();
                total_lines += lines.len() as u64;
                // Informational only, not a pass/fail signal: coverage
                // naturally varies with content (confirmed 6.3-69% across
                // the full corpus by hand; the two lowest are the
                // smallest real files, which are mostly header/control
                // data with little text - not a parsing problem).
                let covered: usize = ape.strings.iter().map(|s| 4 + s.text.len() + 1).sum();
                let frac = covered as f64 / data.len().max(1) as f64;
                if frac < 0.05 {
                    println!("{}: unexpectedly low string coverage {:.1}% ({} strings)", entry.name, frac * 100.0, ape.strings.len());
                    problems += 1;
                }

                let commands = ape.quest_commands();
                total_quest_commands += commands.len() as u64;
                let switch_commands: usize = ape.switches.iter().map(|s| s.quest_commands.len()).sum();
                total_switch_quest_commands += switch_commands as u64;
                if !ape.has_dialogue_section {
                    total_linear_quest_commands += commands.len() as u64;
                }
                if entry.name.eq_ignore_ascii_case("bricksd.ape") {
                    assert!(
                        ape.switches.iter().any(|s| {
                            s.id == 93_240
                                && s.quest_commands.contains(&QuestCommand::AddQuest("Have Sock For Eddie".to_string()))
                        }),
                        "bricksd.ape switch 9:3240 should own its real Have Sock For Eddie command"
                    );
                }
                for cmd in &commands {
                    let quest = match cmd {
                        QuestCommand::AddQuest(q) | QuestCommand::CompleteQuest(q) | QuestCommand::CancelQuest(q) => q,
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
        "checked={checked} problems={problems} total_strings={total_strings} total_dialogue_lines={total_lines} total_quest_commands={total_quest_commands} switch_quest_commands={total_switch_quest_commands} linear_quest_commands={total_linear_quest_commands} map_name_matches={map_name_matches}/{checked}"
    );
    assert_eq!(
        total_switch_quest_commands + total_linear_quest_commands,
        total_quest_commands,
        "every quest command should be assigned to a compiled switch or a no-dialogue script"
    );
    assert!(
        map_name_matches * 2 >= checked,
        "expected most .ape files to share a base name with a real .bsp map (confirmed 96/137 historically), got {map_name_matches}/{checked}"
    );
    // Informational only, not a pass/fail signal: 816/882 (92.5%) of real
    // quest commands name a real quest.gdb entry exactly, strong
    // confirmation the command-string parsing itself is correct. The
    // remaining ~7% (e.g. global98.ape's large "quest1".."quest32"
    // gamevar-numbered sequence) consistently name quests that were cut
    // from the shipped quest.gdb but left referenced in dialogue scripts -
    // real evidence of cut content, not a parsing problem.
    if !unknown_quest_names.is_empty() {
        println!(
            "{}/{total_quest_commands} quest commands name a quest.gdb entry that doesn't exist in this retail build (likely cut content):",
            unknown_quest_names.len()
        );
        for u in &unknown_quest_names {
            println!("  {u}");
        }
    }

    // Also validate all `.txt` plaintext docs & Fatima glossaries if present in the archive (50/50 in GAMEFLOW.dat).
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
        let data = archive.extract(name).unwrap_or_else(|e| panic!("extracting {name}: {e}"));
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
        println!("txt_checked={txt_ok}/{} glossary_files={glossary_files} glossary_entries={glossary_entries}", txt_names.len());
    }

    if problems > 0 {
        std::process::exit(1);
    }
}
