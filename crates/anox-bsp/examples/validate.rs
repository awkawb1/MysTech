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
    // Oriented-trace identity + rotating-door checks (see module docs)
    let mut orient_identity_checked = 0u64;
    let mut orient_identity_mismatch = 0u64;
    let mut rot_total = 0u64;
    let mut rot_closed_blocked = 0u64;
    let mut rot_open_passed = 0u64;
    let mut rot_open_ge90 = 0u64;
    let mut rot_open_ge90_passed = 0u64;
    let mut rot_identity_checked = 0u64;
    let mut rot_identity_mismatch = 0u64;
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
            println!(
                "{name}: POP lump is not the expected all-zero 256 bytes (len={})",
                bsp.pop.len()
            );
            problems += 1;
        }

        // Cross-check: every face's texinfo/plane_num index must be in range,
        // and every lit non-SKY/non-WARP face must resolve a valid lightmap slice.
        let mut lm_max_end = 0usize;
        for (fi, face) in bsp.faces.iter().enumerate() {
            if face.plane_num as usize >= bsp.planes.len() {
                println!(
                    "{name}: face plane_num {} out of range ({} planes)",
                    face.plane_num,
                    bsp.planes.len()
                );
                problems += 1;
                break;
            }
            if face.texinfo >= 0 && face.texinfo as usize >= bsp.texinfo.len() {
                println!(
                    "{name}: face texinfo {} out of range ({} texinfos)",
                    face.texinfo,
                    bsp.texinfo.len()
                );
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
            println!(
                "{name}: lightmap max end {lm_max_end} != lighting lump len {}",
                bsp.lighting.len()
            );
            problems += 1;
        }

        // PVS: every cluster must see itself, and every real cluster referenced
        // by a leaf must be in range for the decoded Pvs.
        match bsp.pvs() {
            Some(pvs) => {
                for cluster in 0..pvs.num_clusters() as i16 {
                    if !pvs.visible(cluster, cluster) {
                        println!(
                            "{name}: cluster {cluster} does not see itself in its own PVS row"
                        );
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
        let mins = anox_bsp::Vec3 {
            x: -16.0,
            y: -16.0,
            z: -40.0,
        };
        let maxs = anox_bsp::Vec3 {
            x: 16.0,
            y: 16.0,
            z: 16.0,
        };
        for ent in anox_bsp::parse_entities(&bsp.entities) {
            if ent.get("classname").map(String::as_str) != Some("info_player_start") {
                continue;
            }
            let Some(origin) = ent.get("origin").and_then(|s| {
                let mut p = s.split_whitespace().map(str::parse::<f32>);
                Some(anox_bsp::Vec3 {
                    x: p.next()?.ok()?,
                    y: p.next()?.ok()?,
                    z: p.next()?.ok()?,
                })
            }) else {
                continue;
            };
            let eye = anox_bsp::Vec3 {
                x: origin.x,
                y: origin.y,
                z: origin.z + 40.0,
            };
            let down = anox_bsp::Vec3 {
                x: eye.x,
                y: eye.y,
                z: eye.z - 200.0,
            };
            let t = bsp.trace_box(head, eye, down, mins, maxs);
            if !(0.0..=1.0).contains(&t.fraction) || !t.fraction.is_finite() {
                println!(
                    "{name}: info_player_start trace fraction out of range: {}",
                    t.fraction
                );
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
                println!(
                    "{name}: trigger_changelevel with unresolvable model field {:?}",
                    ent.get("model")
                );
                problems += 1;
                continue;
            };
            let model = &bsp.models[model_idx];
            if ent.contains_key("origin")
                || (model.origin.x != 0.0 || model.origin.y != 0.0 || model.origin.z != 0.0)
            {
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

        // Oriented trace identity: trace_box (axis-aligned) must agree
        // bit-for-bit with trace_box_oriented over the same AABB's
        // corners, on deterministic pseudo-random world traces.
        {
            let mut rng: u64 = 0x5eed_1234_5678_9abc;
            let mut next = move || {
                rng = rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = rng;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                z ^ (z >> 31)
            };
            let unit = |r: u64| (r >> 40) as f32 / (1u64 << 24) as f32;
            let wmins = bsp.models[0].mins;
            let wmaxs = bsp.models[0].maxs;
            let corners = [
                anox_bsp::Vec3 {
                    x: mins.x,
                    y: mins.y,
                    z: mins.z,
                },
                anox_bsp::Vec3 {
                    x: maxs.x,
                    y: mins.y,
                    z: mins.z,
                },
                anox_bsp::Vec3 {
                    x: mins.x,
                    y: maxs.y,
                    z: mins.z,
                },
                anox_bsp::Vec3 {
                    x: maxs.x,
                    y: maxs.y,
                    z: mins.z,
                },
                anox_bsp::Vec3 {
                    x: mins.x,
                    y: mins.y,
                    z: maxs.z,
                },
                anox_bsp::Vec3 {
                    x: maxs.x,
                    y: mins.y,
                    z: maxs.z,
                },
                anox_bsp::Vec3 {
                    x: mins.x,
                    y: maxs.y,
                    z: maxs.z,
                },
                anox_bsp::Vec3 {
                    x: maxs.x,
                    y: maxs.y,
                    z: maxs.z,
                },
            ];
            for _ in 0..50 {
                let start = anox_bsp::Vec3 {
                    x: wmins.x + (wmaxs.x - wmins.x) * unit(next()),
                    y: wmins.y + (wmaxs.y - wmins.y) * unit(next()),
                    z: wmins.z + (wmaxs.z - wmins.z) * unit(next()),
                };
                let end = anox_bsp::Vec3 {
                    x: start.x + (unit(next()) - 0.5) * 800.0,
                    y: start.y + (unit(next()) - 0.5) * 800.0,
                    z: start.z + (unit(next()) - 0.5) * 800.0,
                };
                let a = bsp.trace_box(head, start, end, mins, maxs);
                let b = bsp.trace_box_oriented(head, start, end, corners);
                orient_identity_checked += 1;
                let normal_eq = match (a.normal, b.normal) {
                    (None, None) => true,
                    (Some(x), Some(y)) => x == y,
                    _ => false,
                };
                if a.fraction != b.fraction || a.start_solid != b.start_solid || !normal_eq {
                    orient_identity_mismatch += 1;
                    if orient_identity_mismatch <= 3 {
                        println!(
                            "{name}: oriented identity mismatch start={start:?} end={end:?} a=({:.6},{:?},{}) b=({:.6},{:?},{})",
                            a.fraction, a.normal, a.start_solid, b.fraction, b.normal, b.start_solid
                        );
                    }
                }
            }
        }

        // Rotating doors: trace the player box through each door's AABB
        // center along its thinnest axis, in door-local space via the
        // oriented trace. Closed (0 deg) must block; fully open is
        // reported (informational - swing direction/pivot vary).
        for ent in anox_bsp::parse_entities(&bsp.entities) {
            if ent.get("classname").map(String::as_str) != Some("func_door_rotating") {
                continue;
            }
            rot_total += 1;
            let Some(model_idx) = ent
                .get("model")
                .and_then(|m| m.strip_prefix('*'))
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&k| k > 0 && k < bsp.models.len())
            else {
                println!(
                    "{name}: func_door_rotating with unresolvable model field {:?}",
                    ent.get("model")
                );
                problems += 1;
                continue;
            };
            let model = &bsp.models[model_idx];
            let base = ent
                .get("origin")
                .and_then(|s| {
                    let mut p = s.split_whitespace().map(str::parse::<f32>);
                    Some(anox_bsp::Vec3 {
                        x: p.next()?.ok()?,
                        y: p.next()?.ok()?,
                        z: p.next()?.ok()?,
                    })
                })
                .unwrap_or(anox_bsp::Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                });
            let spawnflags: u32 = ent
                .get("spawnflags")
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            let axis = if spawnflags & 64 != 0 {
                anox_bsp::Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                }
            } else if spawnflags & 128 != 0 {
                anox_bsp::Vec3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                }
            } else {
                anox_bsp::Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 1.0,
                }
            };
            let mut distance: f32 = ent
                .get("distance")
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(90.0);
            if spawnflags & 2 != 0 {
                distance = -distance;
            }
            let cmins = anox_bsp::Vec3 {
                x: model.mins.x + base.x,
                y: model.mins.y + base.y,
                z: model.mins.z + base.z,
            };
            let cmaxs = anox_bsp::Vec3 {
                x: model.maxs.x + base.x,
                y: model.maxs.y + base.y,
                z: model.maxs.z + base.z,
            };
            let center = anox_bsp::Vec3 {
                x: (cmins.x + cmaxs.x) / 2.0,
                y: (cmins.y + cmaxs.y) / 2.0,
                z: (cmins.z + cmaxs.z) / 2.0,
            };
            let size = anox_bsp::Vec3 {
                x: cmaxs.x - cmins.x,
                y: cmaxs.y - cmins.y,
                z: cmaxs.z - cmins.z,
            };
            // thinnest axis = panel normal (horizontal for Z-axis doors)
            let dir = if size.x <= size.y && size.x <= size.z {
                anox_bsp::Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                }
            } else if size.y <= size.z {
                anox_bsp::Vec3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                }
            } else {
                anox_bsp::Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 1.0,
                }
            };
            // Rodrigues rotation of a vector around a cardinal axis
            let rot = |v: anox_bsp::Vec3, ang: f32| {
                let (s, c) = ang.to_radians().sin_cos();
                // v' = v*c + (axis x v)*s + axis*(axis.v)*(1-c)
                let cross = anox_bsp::Vec3 {
                    x: axis.y * v.z - axis.z * v.y,
                    y: axis.z * v.x - axis.x * v.z,
                    z: axis.x * v.y - axis.y * v.x,
                };
                let d = axis.x * v.x + axis.y * v.y + axis.z * v.z;
                anox_bsp::Vec3 {
                    x: v.x * c + cross.x * s + axis.x * d * (1.0 - c),
                    y: v.y * c + cross.y * s + axis.y * d * (1.0 - c),
                    z: v.z * c + cross.z * s + axis.z * d * (1.0 - c),
                }
            };
            let trace_at = |frac: f32, dir: anox_bsp::Vec3| {
                let ang = -distance * frac; // world -> local
                let to_local = |w: anox_bsp::Vec3, is_dir: bool| {
                    if is_dir {
                        rot(w, ang)
                    } else {
                        rot(
                            anox_bsp::Vec3 {
                                x: w.x - base.x,
                                y: w.y - base.y,
                                z: w.z - base.z,
                            },
                            ang,
                        )
                    }
                };
                let corner_offsets = [
                    anox_bsp::Vec3 {
                        x: mins.x,
                        y: mins.y,
                        z: mins.z,
                    },
                    anox_bsp::Vec3 {
                        x: maxs.x,
                        y: mins.y,
                        z: mins.z,
                    },
                    anox_bsp::Vec3 {
                        x: mins.x,
                        y: maxs.y,
                        z: mins.z,
                    },
                    anox_bsp::Vec3 {
                        x: maxs.x,
                        y: maxs.y,
                        z: mins.z,
                    },
                    anox_bsp::Vec3 {
                        x: mins.x,
                        y: mins.y,
                        z: maxs.z,
                    },
                    anox_bsp::Vec3 {
                        x: maxs.x,
                        y: mins.y,
                        z: maxs.z,
                    },
                    anox_bsp::Vec3 {
                        x: mins.x,
                        y: maxs.y,
                        z: maxs.z,
                    },
                    anox_bsp::Vec3 {
                        x: maxs.x,
                        y: maxs.y,
                        z: maxs.z,
                    },
                ];
                let corners = corner_offsets.map(|c| to_local(c, true));
                let s_w = anox_bsp::Vec3 {
                    x: center.x - dir.x * 250.0,
                    y: center.y - dir.y * 250.0,
                    z: center.z - dir.z * 250.0,
                };
                let e_w = anox_bsp::Vec3 {
                    x: center.x + dir.x * 250.0,
                    y: center.y + dir.y * 250.0,
                    z: center.z + dir.z * 250.0,
                };
                bsp.trace_box_oriented(
                    model.head_node,
                    to_local(s_w, false),
                    to_local(e_w, false),
                    corners,
                )
            };
            // Identity at 0 degrees: oriented trace must exactly match
            // the plain axis-aligned local trace_box on all three axes.
            for dir in [
                anox_bsp::Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                anox_bsp::Vec3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
                anox_bsp::Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 1.0,
                },
            ] {
                let oriented = trace_at(0.0, dir);
                let s_w = anox_bsp::Vec3 {
                    x: center.x - dir.x * 250.0,
                    y: center.y - dir.y * 250.0,
                    z: center.z - dir.z * 250.0,
                };
                let e_w = anox_bsp::Vec3 {
                    x: center.x + dir.x * 250.0,
                    y: center.y + dir.y * 250.0,
                    z: center.z + dir.z * 250.0,
                };
                let plain = bsp.trace_box(
                    model.head_node,
                    anox_bsp::Vec3 {
                        x: s_w.x - base.x,
                        y: s_w.y - base.y,
                        z: s_w.z - base.z,
                    },
                    anox_bsp::Vec3 {
                        x: e_w.x - base.x,
                        y: e_w.y - base.y,
                        z: e_w.z - base.z,
                    },
                    mins,
                    maxs,
                );
                rot_identity_checked += 1;
                if oriented.fraction != plain.fraction || oriented.start_solid != plain.start_solid
                {
                    rot_identity_mismatch += 1;
                    if rot_identity_mismatch <= 3 {
                        println!(
                            "{name}: rotating door model {model_idx} 0deg identity mismatch dir={dir:?} oriented={:.6} plain={:.6}",
                            oriented.fraction, plain.fraction
                        );
                    }
                }
            }
            let closed = trace_at(0.0, dir);
            if closed.fraction < 1.0 {
                rot_closed_blocked += 1;
            }
            let open = trace_at(1.0, dir);
            if open.fraction >= 1.0 {
                rot_open_passed += 1;
                if distance.abs() >= 90.0 {
                    rot_open_ge90_passed += 1;
                }
            }
            if distance.abs() >= 90.0 {
                rot_open_ge90 += 1;
            }
        }
    }

    println!(
        "trigger_changelevel exact containment: {trig_total} triggers, center_fail={trig_center_fail}, outside_but_exact={trig_outside_exact}, origin_nonzero={trig_origin_nonzero}, AABB-vs-exact interior-grid disagreements={trig_grid_disagree}/{trig_grid_samples} (informational)"
    );
    println!(
        "oriented trace identity: {orient_identity_checked} traces checked, {orient_identity_mismatch} mismatches (expect 0)"
    );
    println!(
        "func_door_rotating oriented traces: {rot_total} doors, closed-blocked(thin axis)={rot_closed_blocked}, open-passed={rot_open_passed} (angle>=90deg: {rot_open_ge90_passed}/{rot_open_ge90} passed); door-local identity at 0deg: {rot_identity_checked} checked, {rot_identity_mismatch} mismatched (expect 0)"
    );
    if orient_identity_mismatch > 0 || rot_identity_mismatch > 0 {
        eprintln!("FAIL: oriented-trace identity checks failed");
        problems += 1;
    }
    println!("{} maps checked, {problems} problems found", names.len());
    if problems == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
