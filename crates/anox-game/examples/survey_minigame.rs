use std::collections::{BTreeMap, BTreeSet};
use std::env;

use anox_adat::AdatArchive;
use anox_ape::{ApeFile, LogicExpr, SwitchCmdType, SwitchNode};

fn walk(node: &SwitchNode, out: &mut Vec<String>) {
    if matches!(
        node.cmd_type,
        SwitchCmdType::Extern | SwitchCmdType::Console
    ) && !node.command.is_empty()
    {
        out.push(node.command.clone());
    }
    if let Some(t) = &node.on_true {
        walk(t, out);
    }
    if let Some(f) = &node.on_false {
        walk(f, out);
    }
    if let Some(n) = &node.next {
        walk(n, out);
    }
}

fn fmt_expr(e: &Option<LogicExpr>) -> String {
    match e {
        None => "-".into(),
        Some(LogicExpr::FloatConst(n)) => format!("{n}"),
        Some(LogicExpr::FloatVar(v)) => format!("@{v}"),
        Some(LogicExpr::StringVar(v)) => format!("@{v}$"),
        Some(LogicExpr::StringConst(s)) => format!("{s:?}"),
        Some(other) => format!("{other:?}"),
    }
}

fn main() {
    let data_dir = env::args().nth(1).expect("usage: survey <anoxdata>");
    let mut all_verbs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut equip: Vec<String> = Vec::new();
    let mut mini_info: Vec<String> = Vec::new();

    for dat in ["GAMEFLOW.dat", "BATTLE.dat"] {
        let mut arc = AdatArchive::open(format!("{data_dir}/{dat}")).expect(dat);
        let names: Vec<String> = arc
            .entries()
            .iter()
            .filter(|e| e.name.to_ascii_lowercase().ends_with(".ape"))
            .map(|e| e.name.clone())
            .collect();
        for name in names {
            let bytes = arc.extract(&name).expect("extract");
            let file = ApeFile::parse(&bytes).expect("parse");
            let mut cmds: Vec<String> = Vec::new();
            for sw in &file.switches {
                if let Some(root) = &sw.root {
                    walk(root, &mut cmds);
                }
            }
            for w in &file.windows {
                if let Some(s) = &w.start_console {
                    cmds.push(s.clone());
                }
                if let Some(s) = &w.finish_console {
                    cmds.push(s.clone());
                }
            }
            for c in &cmds {
                for seg in c.split(';') {
                    let seg = seg.trim();
                    let verb = seg
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .trim_matches('"')
                        .to_ascii_lowercase();
                    if verb.contains("pic")
                        || verb.contains("2d")
                        || verb.contains("control")
                        || verb.contains("draw")
                        || verb.contains("ape2d")
                        || verb.contains("register")
                        || verb.contains("mouse")
                        || verb.contains("key")
                    {
                        all_verbs
                            .entry(verb.clone())
                            .or_default()
                            .insert(format!("{name}: {seg}"));
                    }
                    if verb == "equip_item" {
                        equip.push(format!("{name}: {seg}"));
                    }
                }
            }
            let base = name
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&name)
                .to_ascii_lowercase();
            if [
                "bugaboo.ape",
                "pooper.ape",
                "ox.ape",
                "zong2.ape",
                "ac.ape",
                "rndgame.ape",
                "biggun.ape",
                "levpanel.ape",
                "countdownclock.ape",
                "sendernet.ape",
                "casinox.ape",
            ]
            .contains(&base.as_str())
            {
                let mut imgs = 0usize;
                let mut xys = 0usize;
                for w in &file.windows {
                    imgs += w.images.len();
                    xys += w.xyprints.len();
                }
                mini_info.push(format!(
                    "{name}: {} windows, {} switches, {imgs} image frags, {xys} xyprints",
                    file.windows.len(),
                    file.switches.len()
                ));
            }
        }
    }
    // Verb histogram for mini-game files only
    {
        let mut hist: BTreeMap<String, u64> = BTreeMap::new();
        let mut samples: BTreeMap<String, String> = BTreeMap::new();
        for dat in ["GAMEFLOW.dat"] {
            let mut arc = AdatArchive::open(format!("{data_dir}/{dat}")).unwrap();
            for name in arc
                .entries()
                .iter()
                .filter(|e| e.name.to_ascii_lowercase().ends_with(".ape"))
                .map(|e| e.name.clone())
                .collect::<Vec<_>>()
            {
                let base = name
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(&name)
                    .to_ascii_lowercase();
                if ![
                    "bugaboo.ape",
                    "pooper.ape",
                    "ox.ape",
                    "zong2.ape",
                    "levpanel.ape",
                    "biggun.ape",
                    "casinox.ape",
                ]
                .contains(&base.as_str())
                {
                    continue;
                }
                let bytes = arc.extract(&name).unwrap();
                let file = ApeFile::parse(&bytes).unwrap();
                let mut cmds: Vec<String> = Vec::new();
                for sw in &file.switches {
                    if let Some(r) = &sw.root {
                        walk(r, &mut cmds);
                    }
                }
                for c in &cmds {
                    for seg in c.split(';') {
                        let seg = seg.trim();
                        let verb = seg
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .trim_matches('"')
                            .to_ascii_lowercase();
                        *hist.entry(verb.clone()).or_insert(0) += 1;
                        samples
                            .entry(verb)
                            .or_insert_with(|| format!("{base}: {seg}"));
                    }
                }
            }
        }
        println!("=== mini-game verb histogram ===");
        for (v, n) in &hist {
            println!("{v}: {n}  e.g. {}", samples[v]);
        }
    }
    // Input-ish gamevar names referenced in mini-game logic trees
    {
        fn vars_in(e: &LogicExpr, out: &mut BTreeSet<String>) {
            match e {
                LogicExpr::FloatVar(v) | LogicExpr::StringVar(v) => {
                    out.insert(v.clone());
                }
                LogicExpr::Binary { left, right, .. } => {
                    vars_in(left, out);
                    vars_in(right, out);
                }
                _ => {}
            }
        }
        fn walk_vars(n: &SwitchNode, out: &mut BTreeSet<String>) {
            if let Some(l) = &n.logic {
                vars_in(l, out);
            }
            for p in &n.params {
                if let anox_ape::FormatParam::Expr(Some(e)) = p {
                    vars_in(e, out);
                }
            }
            if let Some(t) = &n.on_true {
                walk_vars(t, out);
            }
            if let Some(f) = &n.on_false {
                walk_vars(f, out);
            }
            if let Some(nx) = &n.next {
                walk_vars(nx, out);
            }
        }
        let mut arc = AdatArchive::open(format!("{data_dir}/GAMEFLOW.dat")).unwrap();
        for target in ["bugaboo.ape", "pooper.ape", "ox.ape", "zong2.ape"] {
            let entry = arc
                .entries()
                .iter()
                .find(|e| e.name.to_ascii_lowercase().ends_with(target))
                .map(|e| e.name.clone())
                .unwrap();
            let bytes = arc.extract(&entry).unwrap();
            let file = ApeFile::parse(&bytes).unwrap();
            let mut vars = BTreeSet::new();
            for sw in &file.switches {
                if let Some(r) = &sw.root {
                    walk_vars(r, &mut vars);
                }
            }
            for w in &file.windows {
                for sv in &w.set_vars {
                    vars.insert(sv.name.clone());
                }
            }
            // all var names containing "mouse" or "key" or "event" anywhere
            let allmouse: Vec<&String> = vars
                .iter()
                .filter(|v| {
                    let l = v.to_ascii_lowercase();
                    l.contains("mouse") || l.contains("key") || l.contains("event")
                })
                .collect();
            println!("{target} all mouse/key/event vars: {allmouse:?}");
            fn find_keymeaning(e: &LogicExpr, out: &mut BTreeSet<String>) {
                match e {
                    LogicExpr::Binary { op, left, right } => {
                        let (a, b) = (&**left, &**right);
                        let is_km = |x: &LogicExpr| matches!(x, LogicExpr::StringVar(v)|LogicExpr::FloatVar(v) if v.to_ascii_lowercase().contains("keymeaning"));
                        let lit = |x: &LogicExpr| match x {
                            LogicExpr::StringConst(s) => Some(s.clone()),
                            LogicExpr::FloatConst(f) => Some(format!("{f}")),
                            _ => None,
                        };
                        if is_km(a) {
                            if let Some(s) = lit(b) {
                                out.insert(format!("{op:?} {s:?}"));
                            }
                        }
                        if is_km(b) {
                            if let Some(s) = lit(a) {
                                out.insert(format!("{op:?} (rev) {s:?}"));
                            }
                        }
                        find_keymeaning(left, out);
                        find_keymeaning(right, out);
                    }
                    _ => {}
                }
            }
            fn walk_km(n: &SwitchNode, out: &mut BTreeSet<String>) {
                if let Some(l) = &n.logic {
                    find_keymeaning(l, out);
                }
                if let Some(t) = &n.on_true {
                    walk_km(t, out);
                }
                if let Some(f) = &n.on_false {
                    walk_km(f, out);
                }
                if let Some(nx) = &n.next {
                    walk_km(nx, out);
                }
            }
            let mut km = BTreeSet::new();
            for sw in &file.switches {
                if let Some(r) = &sw.root {
                    walk_km(r, &mut km);
                }
            }
            println!("{target} keyMeaning comparisons: {km:?}");
            fn mentions_km(e: &LogicExpr) -> bool {
                match e {
                    LogicExpr::StringVar(v) | LogicExpr::FloatVar(v) => {
                        v.to_ascii_lowercase().contains("keymeaning")
                    }
                    LogicExpr::Binary { left, right, .. } => {
                        mentions_km(left) || mentions_km(right)
                    }
                    _ => false,
                }
            }
            fn branch_cmds(n: &SwitchNode, out: &mut Vec<String>, depth: usize) {
                if depth > 3 {
                    return;
                }
                if !n.command.is_empty() {
                    out.push(format!("{:?} {}", n.cmd_type, n.command));
                }
                if let Some(t) = &n.on_true {
                    branch_cmds(t, out, depth + 1);
                }
                if let Some(f) = &n.on_false {
                    branch_cmds(f, out, depth + 1);
                }
                if let Some(nx) = &n.next {
                    branch_cmds(nx, out, depth + 1);
                }
            }
            fn walk_km2(n: &SwitchNode, label: &str, out: &mut Vec<String>) {
                if let Some(l) = &n.logic {
                    if mentions_km(l) {
                        out.push(format!("{label} COND {l:?}"));
                        let mut bc = Vec::new();
                        if let Some(t) = &n.on_true {
                            let mut v = Vec::new();
                            branch_cmds(t, &mut v, 0);
                            bc.push(format!("TRUE: {}", v.join(" | ")));
                        }
                        if let Some(f) = &n.on_false {
                            let mut v = Vec::new();
                            branch_cmds(f, &mut v, 0);
                            bc.push(format!("FALSE: {}", v.join(" | ")));
                        }
                        out.extend(bc);
                    }
                }
                if let Some(t) = &n.on_true {
                    walk_km2(t, label, out);
                }
                if let Some(f) = &n.on_false {
                    walk_km2(f, label, out);
                }
                if let Some(nx) = &n.next {
                    walk_km2(nx, label, out);
                }
            }
            fn dump_switch(n: &SwitchNode, out: &mut Vec<String>) {
                out.push(format!(
                    "{:?} cmd={:?} params={:?} logic={:?}",
                    n.cmd_type, n.command, n.params, n.logic
                ));
                if let Some(t) = &n.on_true {
                    dump_switch(t, out);
                }
                if let Some(f) = &n.on_false {
                    dump_switch(f, out);
                }
                if let Some(nx) = &n.next {
                    dump_switch(nx, out);
                }
            }
            for want in [500000850u32, 500000851, 500000852, 500000853] {
                if let Some(sw) = file.switches.iter().find(|s| s.id == want) {
                    if let Some(r) = &sw.root {
                        let mut v = Vec::new();
                        dump_switch(r, &mut v);
                        for l in v.iter().take(8) {
                            println!("  SUB {target} {want}: {l}");
                        }
                    }
                }
            }
            let mut km2 = Vec::new();
            for sw in &file.switches {
                if let Some(r) = &sw.root {
                    walk_km2(r, &sw.id.to_string(), &mut km2);
                }
            }
            for l in km2.iter().take(24) {
                println!("  KM {target}: {l}");
            }
            let hits: Vec<&String> = vars
                .iter()
                .filter(|v| {
                    let l = v.to_ascii_lowercase();
                    [
                        "key", "event", "mouse", "click", "input", "button", "joy", "cursor",
                        "press",
                    ]
                    .iter()
                    .any(|k| l.contains(k))
                })
                .collect();
            println!("{target} input-ish vars: {hits:?}");
        }
    }
    // createape2dcontrol grammar histogram across all files
    {
        let mut types: BTreeMap<String, u64> = BTreeMap::new();
        let mut keys: BTreeMap<String, u64> = BTreeMap::new();
        let mut modify_keys: BTreeMap<String, u64> = BTreeMap::new();
        for dat in ["GAMEFLOW.dat", "BATTLE.dat"] {
            let mut arc = AdatArchive::open(format!("{data_dir}/{dat}")).unwrap();
            for name in arc
                .entries()
                .iter()
                .filter(|e| e.name.to_ascii_lowercase().ends_with(".ape"))
                .map(|e| e.name.clone())
                .collect::<Vec<_>>()
            {
                let bytes = arc.extract(&name).unwrap();
                let file = ApeFile::parse(&bytes).unwrap();
                let mut cmds: Vec<String> = Vec::new();
                for sw in &file.switches {
                    if let Some(r) = &sw.root {
                        walk(r, &mut cmds);
                    }
                }
                for c in &cmds {
                    for seg in c.split(';') {
                        let toks: Vec<&str> = seg.split_whitespace().collect();
                        if toks.len() > 2 && toks[0].eq_ignore_ascii_case("CreateAPE2DControl") {
                            *types.entry(toks[1].to_ascii_lowercase()).or_insert(0) += 1;
                            for t in &toks[4..] {
                                if let Some((k, _)) = t.split_once('=') {
                                    *keys.entry(k.to_ascii_lowercase()).or_insert(0) += 1;
                                }
                            }
                        } else if toks.len() > 2
                            && toks[0].eq_ignore_ascii_case("ModifyAPE2DControl")
                        {
                            for t in &toks[2..] {
                                if let Some((k, _)) = t.split_once('=') {
                                    *modify_keys.entry(k.to_ascii_lowercase()).or_insert(0) += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        println!("createape2dcontrol types: {types:?}");
        println!("createape2dcontrol keys: {keys:?}");
        println!("modifyape2dcontrol keys: {modify_keys:?}");
    }
    // func_* builtin variable names corpus-wide
    {
        fn collect(e: &LogicExpr, out: &mut BTreeMap<String, BTreeSet<String>>) {
            match e {
                LogicExpr::FloatVar(v) | LogicExpr::StringVar(v) => {
                    if let Some(rest) = v
                        .to_ascii_lowercase()
                        .strip_prefix("func_")
                        .map(|_| v.clone())
                    {
                        let key = rest.split('[').next().unwrap_or(&rest).to_ascii_lowercase();
                        out.entry(key).or_default().insert(v.clone());
                    }
                }
                LogicExpr::Binary { left, right, .. } => {
                    collect(left, out);
                    collect(right, out);
                }
                _ => {}
            }
        }
        fn walk_all(n: &SwitchNode, out: &mut BTreeMap<String, BTreeSet<String>>) {
            if let Some(l) = &n.logic {
                collect(l, out);
            }
            for p in &n.params {
                if let anox_ape::FormatParam::Expr(Some(e)) = p {
                    collect(e, out);
                }
            }
            if let Some(t) = &n.on_true {
                walk_all(t, out);
            }
            if let Some(f) = &n.on_false {
                walk_all(f, out);
            }
            if let Some(nx) = &n.next {
                walk_all(nx, out);
            }
        }
        let mut funcs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for dat in ["GAMEFLOW.dat", "BATTLE.dat"] {
            let mut arc = AdatArchive::open(format!("{data_dir}/{dat}")).unwrap();
            for name in arc
                .entries()
                .iter()
                .filter(|e| e.name.to_ascii_lowercase().ends_with(".ape"))
                .map(|e| e.name.clone())
                .collect::<Vec<_>>()
            {
                let bytes = arc.extract(&name).unwrap();
                let file = ApeFile::parse(&bytes).unwrap();
                for sw in &file.switches {
                    if let Some(r) = &sw.root {
                        walk_all(r, &mut funcs);
                    }
                }
                for w in &file.windows {
                    for img in &w.images {
                        for g in &img.geometry {
                            if let Some(e) = g {
                                collect(e, &mut funcs);
                            }
                        }
                        if let Some(e) = &img.condition {
                            collect(e, &mut funcs);
                        }
                    }
                    for xy in &w.xyprints {
                        for c in &xy.coords {
                            if let Some(e) = c {
                                collect(e, &mut funcs);
                            }
                        }
                    }
                }
            }
        }
        println!("=== func_* builtins ===");
        for (k, exs) in &funcs {
            println!(
                "{k}: {} forms, e.g. {:?}",
                exs.len(),
                exs.iter().take(4).collect::<Vec<_>>()
            );
        }
    }
    // Weapon gdb fields (equip_item bonus design)
    {
        let mut oa = AdatArchive::open(format!("{data_dir}/OBJECTS.dat")).unwrap();
        let bytes = oa.extract("weapon.gdb").unwrap();
        let f = anox_gdb::GdbFile::parse(&bytes).unwrap();
        for o in f.objects.iter().take(4) {
            let fields: Vec<String> = o
                .fields
                .iter()
                .map(|fld| format!("{}={:?}", fld.name, fld.value))
                .collect();
            println!("weapon {}: {}", o.name, fields.join(" | "));
        }
        let mut ia = AdatArchive::open(format!("{data_dir}/OBJECTS.dat")).unwrap();
        let bytes = ia.extract("shieldcell.gdb").unwrap();
        let f = anox_gdb::GdbFile::parse(&bytes).unwrap();
        for o in f.objects.iter().take(2) {
            let fields: Vec<String> = o
                .fields
                .iter()
                .map(|fld| format!("{}={:?}", fld.name, fld.value))
                .collect();
            println!("shield {}: {}", o.name, fields.join(" | "));
        }
    }
    println!("=== mini-game files ===");
    for l in &mini_info {
        println!("{l}");
    }
    println!("\n=== 2d/pic/control/draw verbs (unique examples per verb) ===");
    for (verb, exs) in &all_verbs {
        println!("\n-- {verb} ({} unique)", exs.len());
        for (i, e) in exs.iter().take(12).enumerate() {
            println!("  {}. {e}", i + 1);
        }
    }
    println!("\n=== equip_item call sites ({} unique) ===", {
        let s: BTreeSet<_> = equip.iter().cloned().collect();
        s.len()
    });
    let uniq: BTreeSet<_> = equip.iter().cloned().collect();
    for e in uniq.iter().take(40) {
        println!("  {e}");
    }
    // Dump first windows of pooper + bugaboo in detail
    for target in ["pooper.ape", "bugaboo.ape", "ox.ape", "zong2.ape"] {
        let mut arc = AdatArchive::open(format!("{data_dir}/GAMEFLOW.dat")).unwrap();
        let entry = arc
            .entries()
            .iter()
            .find(|e| e.name.to_ascii_lowercase().ends_with(target))
            .map(|e| e.name.clone());
        let Some(entry) = entry else { continue };
        let bytes = arc.extract(&entry).unwrap();
        let file = ApeFile::parse(&bytes).unwrap();
        println!("\n=== {target} first 3 windows ===");
        for w in file.windows.iter().take(3) {
            println!(
                "win {} style={:?} font={:?} sound={:?} flags={:#x} geom={:?} start_console={:?} finish={:?} start_sw={:?} think={:?} finish_sw={:?} goto={:?}",
                w.id, w.win_style, w.font_name, w.sound_name, w.flags,
                w.geometry.as_ref().map(|g| g.iter().map(|e| fmt_expr(e)).collect::<Vec<_>>()),
                w.start_console, w.finish_console, w.start_switch, w.think_switch, w.finish_switch, w.goto
            );
            for img in &w.images {
                println!(
                    "  image path={:?} flags={:#x} geom={:?} cond={:?}",
                    img.path,
                    img.flags,
                    img.geometry.iter().map(fmt_expr).collect::<Vec<_>>(),
                    img.condition
                );
            }
            for xy in &w.xyprints {
                println!(
                    "  xyprint style={:?} text={:?} coords={:?}",
                    xy.style,
                    xy.text,
                    xy.coords.iter().map(fmt_expr).collect::<Vec<_>>()
                );
            }
            for (i, b) in w.bodies.iter().enumerate() {
                println!("  body[{i}] text={:?}", b.text);
            }
            for c in &w.choices {
                println!("  choice text={:?} flow={}", c.text, c.flow_id);
            }
        }
    }
}
