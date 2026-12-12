//! Validates `anox-battle` against EVERY `.bed`, `.bed_old`, and `ai\*.txt`
//! file in a retail `BATTLE.dat` archive (185 `.bed` + 2 `.bed_old` + 93
//! `.txt` = 280 files; the remaining 38 `.ape` files are validated by
//! `anox-ape` and 3 `vssver.scc` entries are Visual SourceSafe metadata).
//!
//! Usage:
//!   cargo run --release --example validate -p anox-battle -- /path/to/anoxdata/BATTLE.dat

use std::collections::BTreeMap;
use std::env;
use std::process;

use anox_adat::AdatArchive;
use anox_battle::{AiScript, BattleEncounter};

fn main() {
    let path = env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: validate <path-to-BATTLE.dat>");
        process::exit(2);
    });

    let mut archive = AdatArchive::open(&path).unwrap_or_else(|e| {
        eprintln!("failed to open {path}: {e}");
        process::exit(1);
    });

    let entries: Vec<String> = archive.entries().iter().map(|e| e.name.clone()).collect();

    let (mut bed_ok, mut bed_fail, mut managers, mut positions, mut edges, mut spawns) =
        (0, 0, 0, 0, 0, 0);
    let (mut ai_ok, mut ai_fail, mut total_rules, mut total_actions) = (0, 0, 0, 0);
    let mut verbs: BTreeMap<String, usize> = BTreeMap::new();

    for name in &entries {
        let lc = name.to_ascii_lowercase();
        if lc.ends_with(".bed") || lc.ends_with(".bed_old") {
            let bytes = archive
                .extract(name)
                .unwrap_or_else(|e| panic!("extract {name}: {e}"));
            match BattleEncounter::parse(&bytes) {
                Ok(enc) => {
                    bed_ok += 1;
                    if enc.manager.is_some() {
                        managers += 1;
                    }
                    positions += enc.positions.len();
                    edges += enc
                        .positions
                        .iter()
                        .map(|p| p.adjacency.len())
                        .sum::<usize>();
                    spawns += enc.spawns.len();
                }
                Err(e) => {
                    eprintln!("FAIL BED {name}: {e}");
                    bed_fail += 1;
                }
            }
        } else if lc.ends_with(".txt") {
            let bytes = archive
                .extract(name)
                .unwrap_or_else(|e| panic!("extract {name}: {e}"));
            match AiScript::parse(&bytes) {
                Ok(ai) => {
                    ai_ok += 1;
                    total_rules += ai.rules.len();
                    for act in ai.all_actions() {
                        total_actions += 1;
                        *verbs.entry(act.verb.to_ascii_lowercase()).or_default() += 1;
                    }
                }
                Err(e) => {
                    eprintln!("FAIL AI {name}: {e}");
                    ai_fail += 1;
                }
            }
        }
    }

    println!(
        "BED (.bed + .bed_old): {}/{} ok ({} managers, {} positions, {} adjacency edges, {} monster spawns, {} failures)",
        bed_ok,
        bed_ok + bed_fail,
        managers,
        positions,
        edges,
        spawns,
        bed_fail
    );
    println!(
        "AI (.txt): {}/{} ok ({} top-level rules, {} actions across {} verbs, {} failures)",
        ai_ok,
        ai_ok + ai_fail,
        total_rules,
        total_actions,
        verbs.len(),
        ai_fail
    );
    for (v, c) in &verbs {
        println!("  {v:<12} {c}");
    }

    if bed_fail > 0 || ai_fail > 0 {
        process::exit(1);
    }
}
