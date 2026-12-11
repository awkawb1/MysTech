//! Validates every `.md2` entry in a real `anoxdata/MODELS.dat` parses
//! cleanly: header self-consistency (derived per-vertex record size
//! divides evenly, all section offsets in bounds) and that `Md2Model::parse`
//! succeeds end to end. Also confirms the vanilla Quake II `glcmds` GL
//! render-hint encoding (see the module docs): decoding every file's
//! `glcmds` under that rule and re-triangulating its strips/fans must
//! reproduce the same triangle vertex-index multiset as the independently-
//! decoded `triangles` lump, with the 6 known single-degenerate-triangle
//! exceptions (see module docs) as the only allowed mismatches.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata/MODELS.dat

use std::collections::HashMap;
use std::env;

use anox_adat::AdatArchive;
use anox_md2::Md2Model;

/// Decodes `glcmds` per the vanilla Quake II encoding (repeated `i32 count`
/// then `|count|` groups of `[f32 s, f32 t, i32 vertex_index]`, terminated
/// by `count == 0`; `count > 0` = `GL_TRIANGLE_STRIP`, `count < 0` =
/// `GL_TRIANGLE_FAN`), returning the induced triangle vertex-index triples.
/// `None` if the bytes don't fit the encoding at all (out of bounds, no
/// terminator, or a negative vertex index) - a real hypothesis failure, not
/// expected on any real file.
fn decode_glcmds_triangles(glcmds: &[i32]) -> Option<Vec<[u16; 3]>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    loop {
        let count = *glcmds.get(i)?;
        i += 1;
        if count == 0 {
            return Some(out);
        }
        let n = count.unsigned_abs() as usize;
        let is_fan = count < 0;
        if i + n * 3 > glcmds.len() {
            return None;
        }
        let verts: Vec<u16> = (0..n).map(|k| glcmds[i + k * 3 + 2]).collect::<Vec<_>>().into_iter().map(|v| u16::try_from(v).ok()).collect::<Option<_>>()?;
        i += n * 3;
        if is_fan {
            for k in 1..n.saturating_sub(1) {
                out.push([verts[0], verts[k], verts[k + 1]]);
            }
        } else {
            for k in 0..n.saturating_sub(2) {
                out.push([verts[k], verts[k + 1], verts[k + 2]]);
            }
        }
    }
}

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
    let path = env::args().nth(1).expect("usage: validate <path-to-MODELS.dat>");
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
    let mut glcmds_mismatches: Vec<String> = Vec::new();
    for name in &names {
        let data = archive.extract(name).expect("extract entry");
        match Md2Model::parse(&data) {
            Ok(model) => {
                checked += 1;

                if !model.glcmds.is_empty() {
                    let induced = decode_glcmds_triangles(&model.glcmds)
                        .unwrap_or_else(|| panic!("{name}: glcmds did not decode under the vanilla Quake II encoding"));
                    let induced_counts = triangle_multiset(induced.into_iter());
                    let real_counts = triangle_multiset(model.triangles.iter().map(|t| t.vertex_indices));
                    glcmds_checked += 1;
                    if induced_counts != real_counts {
                        glcmds_mismatches.push(name.clone());
                    }
                }
            }
            Err(e) => {
                failed += 1;
                println!("  {name}: FAILED: {e}");
            }
        }
    }

    println!("checked={checked} failed={failed} total_md2_entries={}", names.len());
    assert_eq!(failed, 0, "every real retail .md2 should parse cleanly");

    println!("glcmds_checked={glcmds_checked} glcmds_mismatches={}", glcmds_mismatches.len());
    let unexpected: Vec<&String> = glcmds_mismatches.iter().filter(|n| !KNOWN_GLCMDS_DEGENERATE_MISMATCHES.contains(&n.as_str())).collect();
    assert!(unexpected.is_empty(), "unexpected glcmds/triangles mismatch(es) beyond the known degenerate-triangle set: {unexpected:?}");
    let missing: Vec<&&str> = KNOWN_GLCMDS_DEGENERATE_MISMATCHES.iter().filter(|n| !glcmds_mismatches.contains(&n.to_string())).collect();
    assert!(missing.is_empty(), "expected known glcmds mismatch(es) not found (format assumption may have changed): {missing:?}");
}
