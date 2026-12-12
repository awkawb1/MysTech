//! Free-form Hex Core custom-device crafting tests: tier derivation
//! from retail beetle totals (2/3/9/22/34), plan editing helpers,
//! multi-function custom crafts with CobaltCrawler wildcards, battle
//! resolution of customs, and save/load persistence. Mirrors the
//! hand-built FatimaMenuData fixture pattern in game_test.rs.

use anox_game::{
    craft_custom_mystech, craft_mystech, custom_tier_for_total, load_game, mystech_tab_entries,
    resolve_equipped_mystech, save_game, CustomDevicePlan, ElementorHostDefinition, FatimaMenuData,
    MystechCraftError, MystechIngredient, PartyInventory, QuestLog, SaveGame,
};
use anox_gdb::{HexColor, MystechElement};
use glam::Vec3;

fn test_data() -> FatimaMenuData {
    let host1 = ElementorHostDefinition {
        item_name: "Elementor Host".to_string(),
        host_name: "Elementor Host".to_string(),
        shape: [1, 0, 0],
        functions: vec![vec!["open".to_string()]],
    };
    let host3 = ElementorHostDefinition {
        item_name: "Three-Three-Three Host".to_string(),
        host_name: "Three-Three-Three Host".to_string(),
        shape: [3, 3, 3],
        functions: vec![
            vec!["open".to_string(); 3],
            vec!["open".to_string(); 3],
            vec!["open".to_string(); 3],
        ],
    };
    FatimaMenuData {
        tabs: [
            Vec::new(),
            Vec::new(),
            vec![anox_game::FatimaEntry {
                title: "CUSTOM DEVICE".to_string(),
                subtitle: "HEX CORE CUSTOM ASSEMBLY".to_string(),
                body: "Assemble".to_string(),
            }],
            Vec::new(),
            Vec::new(),
        ],
        elementor_hosts: vec![host1, host3],
        mystech_recipes: vec![anox_game::MystechRecipe {
            name: "Fireslag".to_string(),
            element: MystechElement::Fire,
            tier: 1,
            function_beetle: "RedBeetle".to_string(),
            node_requirements: vec![
                anox_gdb::HexNodeReq {
                    color: HexColor::Red,
                    beetle: MystechElement::Poison,
                    count: 2,
                },
                anox_gdb::HexNodeReq {
                    color: HexColor::Blue,
                    beetle: MystechElement::Fire,
                    count: 1,
                },
            ],
        }],
        root_quest_names: Vec::new(),
    }
}

fn grant(inventory: &mut PartyInventory, items: &[(&str, u32)]) {
    for (name, count) in items {
        *inventory.items.entry(name.to_string()).or_insert(0) += count;
    }
}

fn freeze_poison_plan() -> CustomDevicePlan {
    // nodes order: Red, Green, White, Yellow, Purple, Cyan, Blue
    let mut nodes: Vec<(HexColor, Option<MystechElement>, u32)> = anox_game::hex_node_colors()
        .into_iter()
        .map(|c| (c, None, 0))
        .collect();
    nodes[1].1 = Some(MystechElement::Poison);
    nodes[1].2 = 7;
    nodes[2].1 = Some(MystechElement::Bane);
    nodes[2].2 = 1;
    CustomDevicePlan {
        functions: [
            Some(MystechElement::Freeze),
            Some(MystechElement::Poison),
            None,
        ],
        nodes,
        focus: 0,
    }
}

#[test]
fn tier_bands_match_retail_beetle_totals() {
    // Retail tier totals surveyed: 2 / 3 / 9 / 22 / 34 beetles.
    assert_eq!(custom_tier_for_total(1), 1);
    assert_eq!(custom_tier_for_total(2), 1);
    assert_eq!(custom_tier_for_total(3), 2);
    assert_eq!(custom_tier_for_total(5), 2);
    assert_eq!(custom_tier_for_total(6), 3);
    assert_eq!(custom_tier_for_total(9), 3);
    assert_eq!(custom_tier_for_total(15), 3);
    assert_eq!(custom_tier_for_total(16), 4);
    assert_eq!(custom_tier_for_total(22), 4);
    assert_eq!(custom_tier_for_total(27), 4);
    assert_eq!(custom_tier_for_total(28), 5);
    assert_eq!(custom_tier_for_total(34), 5);
    assert_eq!(custom_tier_for_total(60), 5);
}

#[test]
fn plan_editing_helpers_cycle_clamp_and_focus() {
    let mut plan = CustomDevicePlan::default();
    assert_eq!(plan.focused_label(), "FUNCTION 1");
    plan.cycle_focused_beetle(1);
    assert_eq!(plan.functions[0], Some(MystechElement::Poison));
    plan.cycle_focused_beetle(-1);
    assert_eq!(plan.functions[0], Some(MystechElement::Fire));
    // Function 2 cycles through None first.
    plan.focus = 1;
    assert_eq!(plan.functions[1], None);
    plan.cycle_focused_beetle(1);
    assert_eq!(plan.functions[1], Some(MystechElement::Fire));
    plan.cycle_focused_beetle(-1);
    assert_eq!(plan.functions[1], None);
    // Node count clamps 0..=7; function adjust moves focus.
    plan.focus = 4; // GREEN node (index 1)
    assert_eq!(plan.focused_label(), "HEX NODE GREEN");
    plan.adjust_focused(1);
    plan.adjust_focused(1);
    assert_eq!(plan.nodes[1].2, 2);
    for _ in 0..10 {
        plan.adjust_focused(1);
    }
    assert_eq!(plan.nodes[1].2, 7, "node counts clamp at the retail max 7");
    plan.focus = 0;
    plan.adjust_focused(1);
    assert_eq!(plan.focus, 1, "Z/X on a function field moves focus");
    plan.advance_focus();
    assert_eq!(plan.focus, 2);
    plan.focus = 9;
    plan.advance_focus();
    assert_eq!(plan.focus, 0, "focus wraps over the 10 fields");
}

#[test]
fn craft_custom_multi_function_with_cobalt_wildcards() {
    let data = test_data();
    let mut inventory = PartyInventory::default();
    grant(
        &mut inventory,
        &[
            ("Three-Three-Three Host", 1),
            ("CyanBeetle", 1),
            ("GreenBeetle", 6), // plan needs 8 (1 function + 7 node): 2 short
            ("WhiteBeetle", 1),
            ("CobaltCrawler", 2),
        ],
    );
    inventory.active_elementor_host = Some("Three-Three-Three Host".to_string());
    let plan = freeze_poison_plan();
    assert_eq!(plan.total_beetles(3), 10);
    assert_eq!(plan.tier(3), 3);

    let custom =
        craft_custom_mystech(&data, &mut inventory, &plan, true).expect("craft with cobalt cover");
    assert_eq!(
        custom.functions,
        vec![MystechElement::Freeze, MystechElement::Poison]
    );
    assert_eq!(custom.tier, 3);
    assert_eq!(custom.total_beetles(), 10);
    assert_eq!(
        custom.damage(),
        250,
        "tier3 base 200 + 25% for the second function"
    );
    assert_eq!(custom.energy_cost(), 35, "10*tier3 + 5 per extra function");
    assert_eq!(inventory.custom_mystech.len(), 1);
    assert_eq!(inventory.custom_mystech[0].name, custom.name);
    // Host preserved; beetles consumed (GreenBeetle drained, cobalt spent).
    assert_eq!(inventory.items.get("Three-Three-Three Host"), Some(&1));
    assert_eq!(inventory.items.get("CyanBeetle"), None);
    assert_eq!(inventory.items.get("GreenBeetle"), None);
    assert_eq!(inventory.items.get("WhiteBeetle"), None);
    assert_eq!(inventory.items.get("CobaltCrawler"), None);
    assert!(
        custom.name.starts_with("Custom Freeze/Poison"),
        "generated name: {}",
        custom.name
    );

    // Battle resolution: custom record wins, no OBJECTS.dat needed.
    inventory.equipped_mystech = Some(custom.name.clone());
    let equipped = resolve_equipped_mystech("/nonexistent-anoxdata", &inventory)
        .expect("custom device resolves from inventory record");
    assert_eq!(equipped.element, MystechElement::Freeze);
    assert_eq!(equipped.tier, 3);
    assert_eq!(equipped.damage(), 250);
    assert_eq!(equipped.energy_cost(), 35);
    assert_eq!(equipped.extra_functions, 1);

    // Tab entries: static CUSTOM row first, crafted device appended.
    let entries = mystech_tab_entries(&data, &inventory);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].title, custom.name);
}

#[test]
fn craft_custom_error_paths() {
    let data = test_data();
    let mut inventory = PartyInventory::default();
    grant(
        &mut inventory,
        &[("Three-Three-Three Host", 1), ("CyanBeetle", 1)],
    );
    inventory.active_elementor_host = Some("Three-Three-Three Host".to_string());
    let plan = freeze_poison_plan();

    assert_eq!(
        craft_custom_mystech(&data, &mut inventory, &plan, false),
        Err(MystechCraftError::ElementorLocked)
    );

    let mut no_host = PartyInventory::default();
    assert_eq!(
        craft_custom_mystech(&data, &mut no_host, &plan, true),
        Err(MystechCraftError::NoOwnedHost)
    );

    let mut no_fn = freeze_poison_plan();
    no_fn.functions = [None, None, None];
    assert!(matches!(
        craft_custom_mystech(&data, &mut inventory, &no_fn, true),
        Err(MystechCraftError::NotCraftable(_))
    ));

    let mut invalid = freeze_poison_plan();
    invalid.nodes[0].2 = 3; // RED count with no beetle
    assert!(matches!(
        craft_custom_mystech(&data, &mut inventory, &invalid, true),
        Err(MystechCraftError::NotCraftable(_))
    ));

    // Missing shortfall after cobalt coverage is reported exactly.
    let err =
        craft_custom_mystech(&data, &mut inventory, &plan, true).expect_err("missing beetles");
    assert_eq!(
        err,
        MystechCraftError::MissingIngredients(vec![
            MystechIngredient {
                name: "GreenBeetle".to_string(),
                count: 8
            },
            MystechIngredient {
                name: "WhiteBeetle".to_string(),
                count: 1
            },
        ])
    );
    // Failed craft consumed nothing.
    assert_eq!(inventory.items.get("CyanBeetle"), Some(&1));
    assert!(inventory.custom_mystech.is_empty());
}

#[test]
fn recipe_crafting_accepts_cobalt_substitutes() {
    let data = test_data();
    let mut inventory = PartyInventory::default();
    grant(
        &mut inventory,
        &[
            ("Elementor Host", 1),
            ("RedBeetle", 2),
            ("CobaltCrawler", 2),
        ],
    );
    inventory.active_elementor_host = Some("Elementor Host".to_string());
    // Fireslag needs RedBeetle x2 + GreenBeetle x2; cobalt covers Green.
    let crafted = craft_mystech(&data, &mut inventory, "Fireslag", true)
        .expect("cobalt covers the GreenBeetle shortfall");
    assert!(
        crafted.consumed.contains(&MystechIngredient {
            name: "CobaltCrawler".to_string(),
            count: 2
        }),
        "{crafted:?}"
    );
    assert_eq!(inventory.items.get("CobaltCrawler"), None);
    assert_eq!(inventory.items.get("Fireslag"), Some(&1));
}

#[test]
fn custom_devices_survive_save_round_trip() {
    let data = test_data();
    let mut inventory = PartyInventory::default();
    grant(
        &mut inventory,
        &[
            ("Three-Three-Three Host", 1),
            ("CyanBeetle", 1),
            ("GreenBeetle", 8),
            ("WhiteBeetle", 1),
        ],
    );
    inventory.active_elementor_host = Some("Three-Three-Three Host".to_string());
    let custom =
        craft_custom_mystech(&data, &mut inventory, &freeze_poison_plan(), true).expect("craft");
    inventory.equipped_mystech = Some(custom.name.clone());

    let dir = std::env::temp_dir().join(format!("anox-custom-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("slot.txt").to_string_lossy().to_string();
    let save = SaveGame {
        seen_intros: Default::default(),
        map_name: "zordos".to_string(),
        eye: Vec3::new(1.0, 2.0, 3.0),
        yaw: 0.5,
        pitch: 0.1,
        vertical_vel: 0.0,
        populate: true,
        inventory,
        quest_log: QuestLog::default(),
        ape_state: anox_ape::ApeState::default(),
    };
    save_game(&path, &save).expect("write save");
    let loaded = load_game(&path).expect("load save");
    assert_eq!(loaded.inventory.custom_mystech.len(), 1);
    let restored = &loaded.inventory.custom_mystech[0];
    assert_eq!(restored.name, custom.name);
    assert_eq!(restored.host_item, "Three-Three-Three Host");
    assert_eq!(restored.tier, 3);
    assert_eq!(
        restored.functions,
        vec![MystechElement::Freeze, MystechElement::Poison]
    );
    assert_eq!(restored.nodes.len(), 2);
    assert_eq!(restored.damage(), 250);
    let equipped = resolve_equipped_mystech("/nonexistent-anoxdata", &loaded.inventory)
        .expect("restored custom resolves after load");
    assert_eq!(equipped.name, custom.name);
    let _ = std::fs::remove_dir_all(&dir);
}
