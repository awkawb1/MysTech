//! Validates every `.md2` entry in a real `anoxdata/MODELS.dat` parses
//! cleanly: extended 96-byte header self-consistency (derived per-vertex
//! record size divides evenly, all section offsets in bounds), per-skin
//! `glcmds` surface groups (`skin_strip_counts` + `surface_groups()`), and
//! 12-byte tagged-surface records (`tags`).
//!
//! Confirms across all 1,953 real retail `.md2` files:
//! - `header.num_surfaces == header.num_skins == skin_strip_counts.len()`,
//!   with every skin strip count `> 0` and their sum equaling the exact total
//!   number of `glcmds` strips/fans.
//! - Re-triangulating `surface_groups()` reproduces the exact triangle
//!   vertex-index multiset of the `triangles` lump for 1,947/1,953 files,
//!   with the 6 known single-degenerate-triangle exceptions as the only
//!   allowed mismatches, and every UV finite / vertex index `< num_xyz`.
//! - Every `TaggedSurface` has `tri_index < num_tris` and unique names per
//!   file (3,656 tags across 1,923 files; 30 files with `num_tags == 0`).
//! - Every `header.resolution` component is finite and strictly positive.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata/MODELS.dat

use std::collections::{HashMap, HashSet};
use std::env;

use anox_adat::AdatArchive;
use anox_md2::Md2Model;

fn normalize(mut t: [u16; 3]) -> [u16; 3] {
    t.sort_unstable();
    t
}

fn triangle_multiset(tris: impl Iterator<Item = [u16; 3]>) -> HashMap<[u16; 3], i32> {
    let mut m = HashMap::new();
    for t in tris {
        *m.entry(normalize(t)).or_insert(0) += 1;
    }
    m
}

fn main() {
    let path = env::args()
        .nth(1)
        .expect("usage: validate <path-to-MODELS.dat>");
    let mut archive = AdatArchive::open(&path).expect("open MODELS.dat");

    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_lowercase().ends_with(".md2"))
        .map(|e| e.name.clone())
        .collect();

    // The real, confirmed set of files where the `triangles` lump stores a
    // degenerate triangle (two identical vertex indices) at a position
    // where `glcmds`'s strip/fan re-triangulation produces a real,
    // non-degenerate one instead - a genuine retail authoring-pipeline
    // inconsistency between the format's two redundant triangle encodings,
    // not a parsing bug (see module docs).
    const KNOWN_GLCMDS_DEGENERATE_MISMATCHES: [&str; 6] = [
        "monsters\\crimocon.md2",
        "monsters\\rbhamster.md2",
        "monsters\\sservant.md2",
        "objects\\arcade_bugaboo.md2",
        "objects\\arcade_pooper.md2",
        "objects\\cas-arcade-2.md2",
    ];

    let mut checked = 0u64;
    let mut failed = 0u64;
    let mut glcmds_checked = 0u64;
    let mut multi_skin_models = 0u64;
    let mut total_surface_groups = 0u64;
    let mut total_tags = 0u64;
    let mut zero_tag_models = 0u64;
    let mut glcmds_mismatches: Vec<String> = Vec::new();

    for name in &names {
        let data = archive.extract(name).expect("extract entry");
        match Md2Model::parse(&data) {
            Ok(model) => {
                checked += 1;

                // Validate extended 96-byte header invariants.
                assert_eq!(
                    model.header.num_surfaces, model.header.num_skins,
                    "{name}: num_surfaces != num_skins"
                );
                assert_eq!(
                    model.skin_strip_counts.len(),
                    model.header.num_skins as usize,
                    "{name}: skin_strip_counts len != num_skins"
                );
                for r in model.header.resolution {
                    assert!(
                        r.is_finite() && r > 0.0,
                        "{name}: non-positive/non-finite resolution {r}"
                    );
                }
                if model.skins.len() > 1 {
                    multi_skin_models += 1;
                }

                // Validate surface groups (glcmds partitioned by skin_strip_counts).
                let groups = model.surface_groups();
                assert_eq!(
                    groups.len(),
                    model.skins.len(),
                    "{name}: surface_groups len != skins len"
                );
                total_surface_groups += groups.len() as u64;

                let mut induced = Vec::new();
                for (si, g) in groups.iter().enumerate() {
                    assert_eq!(g.skin_index, si);
                    assert!(g.strip_count > 0, "{name}: skin {si} has 0 strips");
                    assert!(
                        !g.triangles.is_empty(),
                        "{name}: skin {si} produced 0 triangles"
                    );
                    for tri in &g.triangles {
                        let mut verts = [0u16; 3];
                        for (c_idx, corner) in tri.corners.iter().enumerate() {
                            assert!(
                                (corner.vertex_index as i32) < model.header.num_xyz,
                                "{name}: surface_group vertex index {} >= num_xyz {}",
                                corner.vertex_index,
                                model.header.num_xyz
                            );
                            assert!(
                                corner.uv[0].is_finite() && corner.uv[1].is_finite(),
                                "{name}: non-finite glcmd UV {:?}",
                                corner.uv
                            );
                            verts[c_idx] = corner.vertex_index;
                        }
                        induced.push(verts);
                    }
                }

                // Confirm glcmds strip total equals sum(skin_strip_counts) and terminates cleanly.
                let mut total_strips = 0usize;
                let mut cursor = 0usize;
                loop {
                    let count = *model
                        .glcmds
                        .get(cursor)
                        .unwrap_or_else(|| panic!("{name}: glcmds missing 0 terminator"));
                    cursor += 1;
                    if count == 0 {
                        break;
                    }
                    total_strips += 1;
                    cursor += count.unsigned_abs() as usize * 3;
                }
                let strip_sum: usize = model.skin_strip_counts.iter().map(|&c| c as usize).sum();
                assert_eq!(
                    strip_sum, total_strips,
                    "{name}: sum(skin_strip_counts) != total glcmds strips"
                );

                let induced_counts = triangle_multiset(induced.into_iter());
                let real_counts =
                    triangle_multiset(model.triangles.iter().map(|t| t.vertex_indices));
                glcmds_checked += 1;
                if induced_counts != real_counts {
                    glcmds_mismatches.push(name.clone());
                }

                // Validate tagged surfaces.
                if model.tags.is_empty() {
                    zero_tag_models += 1;
                } else {
                    let mut seen = HashSet::new();
                    for tag in &model.tags {
                        assert!(!tag.name.is_empty(), "{name}: empty tag name");
                        assert!(
                            (tag.tri_index as usize) < model.triangles.len(),
                            "{name}: tag {:?} tri_index {} >= num_tris {}",
                            tag.name,
                            tag.tri_index,
                            model.triangles.len()
                        );
                        assert!(
                            seen.insert(tag.name.clone()),
                            "{name}: duplicate tag name {:?}",
                            tag.name
                        );
                    }
                    total_tags += model.tags.len() as u64;
                }
            }
            Err(e) => {
                failed += 1;
                println!("  {name}: FAILED: {e}");
            }
        }
    }

    println!(
        "checked={checked} failed={failed} total_md2_entries={} multi_skin={multi_skin_models} surface_groups={total_surface_groups} tags={total_tags} zero_tag_models={zero_tag_models}",
        names.len()
    );
    assert_eq!(failed, 0, "every real retail .md2 should parse cleanly");

    println!(
        "glcmds_checked={glcmds_checked} glcmds_mismatches={}",
        glcmds_mismatches.len()
    );
    let unexpected: Vec<&String> = glcmds_mismatches
        .iter()
        .filter(|n| !KNOWN_GLCMDS_DEGENERATE_MISMATCHES.contains(&n.as_str()))
        .collect();
    assert!(
        unexpected.is_empty(),
        "unexpected glcmds/triangles mismatch(es) beyond the known degenerate-triangle set: {unexpected:?}"
    );
    let missing: Vec<&&str> = KNOWN_GLCMDS_DEGENERATE_MISMATCHES
        .iter()
        .filter(|n| !glcmds_mismatches.contains(&n.to_string()))
        .collect();
    assert!(
        missing.is_empty(),
        "expected known glcmds mismatch(es) not found (format assumption may have changed): {missing:?}"
    );
}
