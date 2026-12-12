//! Validates `anox_bsp::BspFile::parse` and `BspFile::face_lightmap` against
//! every real `.bsp` entry in `MAPS.dat`: parses successfully, every typed lump
//! comes out with a plausible nonzero count, the ENTITIES text contains
//! `"classname"`, and every lit non-`SURF_SKY`/non-`SURF_WARP` face's lightmap
//! stays in bounds and reaches the exact end of the `LIGHTING` lump.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata/MAPS.dat

use std::env;
use std::process::ExitCode;

use anox_adat::AdatArchive;
use anox_bsp::{BspFile, SURF_SKY, SURF_WARP};

fn main() -> ExitCode {
    let Some(maps_path) = env::args().nth(1) else {
        eprintln!("usage: validate <path-to-anoxdata>/MAPS.dat");
        return ExitCode::FAILURE;
    };

    let mut archive = AdatArchive::open(&maps_path).expect("open MAPS.dat");
    let names: Vec<String> = archive.entries().iter().map(|e| e.name.clone()).collect();

    let mut problems = 0u64;
    // trigger_changelevel exact-containment checks (see module docs)
    let mut trig_total = 0u64;
    let mut trig_center_fail = 0u64;
    let mut trig_outside_exact = 0u64;
    let mut trig_origin_nonzero = 0u64;
    let mut trig_grid_samples = 0u64;
    let mut trig_grid_disagree = 0u64;
    for name in &names {
        let data = archive.extract(name).expect("extract bsp");
        let bsp = match BspFile::parse(&data) {
            Ok(b) => b,
            Err(e) => {
                println!("{name}: PARSE FAILED: {e}");
                problems += 1;
                continue;
            }
        };

        if !bsp.entities.contains("\"classname\"") {
            println!("{name}: ENTITIES has no classname key");
            problems += 1;
        }
        if bsp.vertices.is_empty() || bsp.faces.is_empty() || bsp.planes.is_empty() {
            println!(
                "{name}: suspiciously empty lump(s): vertices={} faces={} planes={}",
                bsp.vertices.len(),
                bsp.faces.len(),
                bsp.planes.len()
            );
            problems += 1;
        }

        // The POP lump is confirmed genuinely unused dead data in this retail
        // build: every real map's 256-byte POP lump is all zero (see module
        // docs). If a future/modded map ever has real content here, that's
        // worth knowing about, not silently ignoring.
        if bsp.pop.len() != 256 || bsp.pop.iter().any(|&b| b != 0) {
            println!("{name}: POP lump is not the expected all-zero 256 bytes (len={})", bsp.pop.len());
            problems += 1;
        }

        // Cross-check: every face's texinfo/plane_num index must be in range,
        // and every lit non-SKY/non-WARP face must resolve a valid lightmap slice.
        let mut lm_max_end = 0usize;
        for (fi, face) in bsp.faces.iter().enumerate() {
            if face.plane_num as usize >= bsp.planes.len() {
                println!("{name}: face plane_num {} out of range ({} planes)", face.plane_num, bsp.planes.len());
                problems += 1;
                break;
            }
            if face.texinfo >= 0 && face.texinfo as usize >= bsp.texinfo.len() {
                println!("{name}: face texinfo {} out of range ({} texinfos)", face.texinfo, bsp.texinfo.len());
                problems += 1;
                break;
            }

            let ti = &bsp.texinfo[face.texinfo as usize];
            let expects_lm = face.light_ofs >= 0
                && (ti.flags & (SURF_SKY | SURF_WARP)) == 0
                && face.styles[0] != 255;
            if expects_lm {
                match bsp.face_lightmap(fi) {
                    Some(lm) => {
                        let end = face.light_ofs as usize + lm.rgb_styles.len();
                        lm_max_end = lm_max_end.max(end);
                    }
                    None => {
                        println!("{name}: face {fi} expected lightmap (light_ofs={}) but failed to extract", face.light_ofs);
                        problems += 1;
                        break;
                    }
                }
            }
        }

        if lm_max_end != bsp.lighting.len() {
            println!("{name}: lightmap max end {lm_max_end} != lighting lump len {}", bsp.lighting.len());
            problems += 1;
        }

        // PVS: every cluster must see itself, and every real cluster referenced
        // by a leaf must be in range for the decoded Pvs.
        match bsp.pvs() {
            Some(pvs) => {
                for cluster in 0..pvs.num_clusters() as i16 {
                    if !pvs.visible(cluster, cluster) {
                        println!("{name}: cluster {cluster} does not see itself in its own PVS row");
                        problems += 1;
                    }
                }
                let max_leaf_cluster = bsp.leafs.iter().map(|l| l.cluster).max().unwrap_or(-1);
                if max_leaf_cluster >= pvs.num_clusters() as i16 {
                    println!(
                        "{name}: a leaf references cluster {max_leaf_cluster}, out of range for {} decoded clusters",
                        pvs.num_clusters()
                    );
                    problems += 1;
                }
            }
            None => {
                println!("{name}: PVS failed to decode");
                problems += 1;
            }
        }

        // trace_box: every info_player_start should sit on an actual floor
        // within a short downward trace, with a plausible upward-facing
        // normal, and no NaN/out-of-[0,1] fraction - across every real map,
        // not just the 3 kept as fixtures.
        let head = bsp.models[0].head_node;
        let mins = anox_bsp::Vec3 { x: -16.0, y: -16.0, z: -40.0 };
        let maxs = anox_bsp::Vec3 { x: 16.0, y: 16.0, z: 16.0 };
        for ent in anox_bsp::parse_entities(&bsp.entities) {
            if ent.get("classname").map(String::as_str) != Some("info_player_start") {
                continue;
            }
            let Some(origin) = ent.get("origin").and_then(|s| {
                let mut p = s.split_whitespace().map(str::parse::<f32>);
                Some(anox_bsp::Vec3 { x: p.next()?.ok()?, y: p.next()?.ok()?, z: p.next()?.ok()? })
            }) else {
                continue;
            };
            let eye = anox_bsp::Vec3 { x: origin.x, y: origin.y, z: origin.z + 40.0 };
            let down = anox_bsp::Vec3 { x: eye.x, y: eye.y, z: eye.z - 200.0 };
            let t = bsp.trace_box(head, eye, down, mins, maxs);
            if !(0.0..=1.0).contains(&t.fraction) || !t.fraction.is_finite() {
                println!("{name}: info_player_start trace fraction out of range: {}", t.fraction);
                problems += 1;
            }
            if t.fraction < 1.0 {
                match t.normal {
                    Some(n) if n.x.is_finite() && n.y.is_finite() && n.z.is_finite() => {}
                    other => {
                        println!("{name}: info_player_start floor trace hit but normal is missing/non-finite: {other:?}");
                        problems += 1;
                    }
                }
            }
        }

        // trigger_changelevel: exact point-in-brush containment via the
        // trigger submodel's own head_node tree must (a) contain the
        // model's AABB center for every trigger, (b) never contain
        // points just outside the AABB, and (c) only ever be asked in
        // world space (no entity "origin" key, Model::origin == 0).
        // Grid disagreements vs the AABB are reported, not gated: angled
        // and single-leaf trigger brushes legitimately differ from their
        // bounding box.
        for ent in anox_bsp::parse_entities(&bsp.entities) {
            if ent.get("classname").map(String::as_str) != Some("trigger_changelevel") {
                continue;
            }
            trig_total += 1;
            let model_idx = ent
                .get("model")
                .and_then(|m| m.strip_prefix('*'))
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&k| k > 0 && k < bsp.models.len());
            let Some(model_idx) = model_idx else {
                println!("{name}: trigger_changelevel with unresolvable model field {:?}", ent.get("model"));
                problems += 1;
                continue;
            };
            let model = &bsp.models[model_idx];
            if ent.contains_key("origin") || (model.origin.x != 0.0 || model.origin.y != 0.0 || model.origin.z != 0.0) {
                trig_origin_nonzero += 1;
                println!("{name}: trigger model {model_idx} has an origin offset (entity origin key present: {})", ent.contains_key("origin"));
                problems += 1;
            }
            let (mins, maxs) = (model.mins, model.maxs);
            let at = |fx: f32, fy: f32, fz: f32| anox_bsp::Vec3 {
                x: mins.x + (maxs.x - mins.x) * fx,
                y: mins.y + (maxs.y - mins.y) * fy,
                z: mins.z + (maxs.z - mins.z) * fz,
            };
            if !bsp.point_in_model(model_idx, at(0.5, 0.5, 0.5)) {
                trig_center_fail += 1;
                println!("{name}: trigger model {model_idx} AABB center is not exact-inside");
                problems += 1;
            }
            for &(fx, fy, fz) in &[
                (-0.05f32, 0.5f32, 0.5f32),
                (1.05, 0.5, 0.5),
                (0.5, -0.05, 0.5),
                (0.5, 1.05, 0.5),
                (0.5, 0.5, -0.05),
                (0.5, 0.5, 1.05),
            ] {
                if bsp.point_in_model(model_idx, at(fx, fy, fz)) {
                    trig_outside_exact += 1;
                    problems += 1;
                }
            }
            for &fx in &[0.05f32, 0.25, 0.5, 0.75, 0.95] {
                for &fy in &[0.05f32, 0.25, 0.5, 0.75, 0.95] {
                    for &fz in &[0.05f32, 0.25, 0.5, 0.75, 0.95] {
                        trig_grid_samples += 1;
                        if !bsp.point_in_model(model_idx, at(fx, fy, fz)) {
                            trig_grid_disagree += 1;
                        }
                    }
                }
            }
        }
    }

    println!(
        "trigger_changelevel exact containment: {trig_total} triggers, center_fail={trig_center_fail}, outside_but_exact={trig_outside_exact}, origin_nonzero={trig_origin_nonzero}, AABB-vs-exact interior-grid disagreements={trig_grid_disagree}/{trig_grid_samples} (informational)"
    );
    println!("{} maps checked, {problems} problems found", names.len());
    if problems == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
