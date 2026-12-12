use std::collections::BTreeSet;
use std::env;
use std::process;

use anox_adat::AdatArchive;
use anox_ape::{ApeEffect, ApeFile, SwitchNode};
use anox_game::{
    classify_ape_effects, custom_tier_for_total, load_fatima_menu, mystech_beetle_name,
    ApeEngineAction,
};
use anox_gdb::{GdbDatabase, GdbKind};

fn walk_switch(node: &SwitchNode, visit: &mut dyn FnMut(&SwitchNode)) {
    visit(node);
    if let Some(child) = &node.on_true {
        walk_switch(child, visit);
    }
    if let Some(child) = &node.on_false {
        walk_switch(child, visit);
    }
    if let Some(child) = &node.next {
        walk_switch(child, visit);
    }
}

fn main() {
    let data_dir = env::args()
        .nth(1)
        .expect("usage: validate_mystech_crafting <path-to-anoxdata>");
    let menu = load_fatima_menu(&data_dir);
    assert_eq!(menu.elementor_hosts.len(), 13, "retail host count");
    assert_eq!(menu.mystech_recipes.len(), 40, "retail attack-device count");

    let mut objects =
        AdatArchive::open(format!("{data_dir}/OBJECTS.dat")).expect("open OBJECTS.dat");
    let mut gdb = GdbDatabase::new();
    let names: Vec<String> = objects
        .entries()
        .iter()
        .filter(|entry| entry.name.to_ascii_lowercase().ends_with(".gdb"))
        .map(|entry| entry.name.clone())
        .collect();
    for name in names {
        let bytes = objects.extract(&name).expect("extract .gdb");
        gdb.parse_and_add(name, &bytes).expect("parse .gdb");
    }
    let bug_names: BTreeSet<String> = gdb
        .by_kind(&GdbKind::Object)
        .filter(|object| object.object_type() == Some("bug"))
        .map(|object| object.name.to_ascii_lowercase())
        .collect();

    let mut node_count = 0usize;
    for host in &menu.elementor_hosts {
        let sizes: Vec<u32> = host
            .functions
            .iter()
            .map(|group| group.len() as u32)
            .collect();
        let mut padded = sizes;
        padded.resize(3, 0);
        assert_eq!(
            host.shape.as_slice(),
            padded.as_slice(),
            "{}",
            host.item_name
        );
        assert!(
            host.functions.iter().flatten().all(|slot| slot == "open"),
            "{} must expose only open slots in the retail template",
            host.item_name
        );
        assert!(
            host.open_function_slots() > 0,
            "{} has no open slot",
            host.item_name
        );
    }

    for recipe in &menu.mystech_recipes {
        assert!(
            bug_names.contains(&recipe.function_beetle.to_ascii_lowercase()),
            "{} references missing function beetle {}",
            recipe.name,
            recipe.function_beetle
        );
        for node in &recipe.node_requirements {
            node_count += 1;
            let bug = mystech_beetle_name(node.beetle);
            assert!(
                bug_names.contains(&bug.to_ascii_lowercase()),
                "{bug} is not a #object bug"
            );
            assert!(node.count > 0, "{} has a zero-count node", recipe.name);
        }
    }
    assert_eq!(node_count, 128, "retail HexNode requirement count");

    // CobaltCrawler wildcard bug item + retail tier beetle totals
    // (free-form custom tier derivation bands: 2/3/9/22/34).
    assert!(
        bug_names.contains("cobaltcrawler"),
        "CobaltCrawler wildcard bug item must exist in OBJECTS.dat"
    );
    let cobalt = gdb.get("CobaltCrawler").expect("CobaltCrawler object");
    assert_eq!(cobalt.classname(), Some("get_cobaltbeetle"));
    let expected_totals: [(u8, u32); 5] = [(1, 2), (2, 3), (3, 9), (4, 22), (5, 34)];
    for recipe in &menu.mystech_recipes {
        let total: u32 = 1 + recipe
            .node_requirements
            .iter()
            .map(|n| n.count)
            .sum::<u32>();
        let expected = expected_totals
            .iter()
            .find(|(tier, _)| *tier == recipe.tier)
            .map(|(_, total)| *total)
            .expect("tier 1..=5");
        assert_eq!(
            total, expected,
            "{} tier {} beetle total",
            recipe.name, recipe.tier
        );
        assert_eq!(
            custom_tier_for_total(total),
            recipe.tier,
            "{} derived tier",
            recipe.name
        );
    }

    let mut getbug_calls = 0usize;
    for dat in ["GAMEFLOW.dat", "BATTLE.dat"] {
        let mut archive = AdatArchive::open(format!("{data_dir}/{dat}")).expect(dat);
        let ape_names: Vec<String> = archive
            .entries()
            .iter()
            .filter(|entry| entry.name.to_ascii_lowercase().ends_with(".ape"))
            .map(|entry| entry.name.clone())
            .collect();
        for name in ape_names {
            let bytes = archive.extract(&name).expect("extract .ape");
            let ape = ApeFile::parse(&bytes).expect("parse .ape");
            for switch in &ape.switches {
                if let Some(root) = &switch.root {
                    walk_switch(root, &mut |node| {
                        if node.cmd_type == anox_ape::SwitchCmdType::Extern
                            && node.command.to_ascii_lowercase().starts_with("getbug ")
                        {
                            let actions =
                                classify_ape_effects(&[ApeEffect::Extern(node.command.clone())]);
                            assert!(
                                matches!(actions.as_slice(), [ApeEngineAction::GetBug { .. }]),
                                "{dat}::{name} switch {} did not classify {:?}",
                                switch.id,
                                node.command
                            );
                            getbug_calls += 1;
                        }
                    });
                }
            }
        }
    }
    assert!(getbug_calls > 0, "expected real APE getbug grants");

    println!(
        "Hex Core validation: {} hosts, {} device recipes, {node_count} explicit node requirements, {getbug_calls} real getbug calls; all ingredients resolve to OBJECTS.dat bug items.",
        menu.elementor_hosts.len(),
        menu.mystech_recipes.len()
    );
    if menu.elementor_hosts.is_empty() || menu.mystech_recipes.is_empty() {
        process::exit(1);
    }
}
