//! Validates `anox-sound` against EVERY `.lip`, `.scn`, and `.wav` file in a
//! retail `SOUND.dat` archive (682 `.lip`, 943 `.scn`, 1,932 `.wav` = 3,557
//! files).
//!
//! Usage:
//!   cargo run --release --example validate -p anox-sound -- /path/to/anoxdata/SOUND.dat

use std::collections::HashSet;
use std::env;
use std::process;

use anox_adat::AdatArchive;
use anox_sound::{LipTrack, SoundScene, WavAudio};

fn main() {
    let path = env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: validate <path-to-SOUND.dat>");
        process::exit(2);
    });

    let mut archive = AdatArchive::open(&path).unwrap_or_else(|e| {
        eprintln!("failed to open {path}: {e}");
        process::exit(1);
    });

    let entries: Vec<String> = archive.entries().iter().map(|e| e.name.clone()).collect();
    let lip_set: HashSet<String> = entries
        .iter()
        .filter(|n| n.to_ascii_lowercase().ends_with(".lip"))
        .map(|n| n.to_ascii_lowercase())
        .collect();

    let (mut lip_ok, mut lip_fail, mut lip_keyframes, mut eyes_lips) = (0usize, 0usize, 0usize, 0usize);
    let (mut scn_ok, mut scn_fail, mut scn_actor_refs, mut scn_lips_resolved) = (0usize, 0usize, 0usize, 0usize);
    let (mut wav_ok, mut wav_fail, mut wav_total_sec) = (0usize, 0usize, 0.0f64);

    for name in &entries {
        let lc = name.to_ascii_lowercase();
        if lc.ends_with(".lip") {
            let bytes = archive.extract(name).unwrap_or_else(|e| panic!("extract {name}: {e}"));
            match LipTrack::parse(&bytes) {
                Ok(track) => {
                    lip_ok += 1;
                    lip_keyframes += track.keyframes.len();
                    if track.has_eyes_column {
                        eyes_lips += 1;
                    }
                    let _ = track.viseme_at_time(track.duration_sec() * 0.5);
                }
                Err(e) => {
                    eprintln!("FAIL LIP {name}: {e}");
                    lip_fail += 1;
                }
            }
        } else if lc.ends_with(".scn") {
            let bytes = archive.extract(name).unwrap_or_else(|e| panic!("extract {name}: {e}"));
            match SoundScene::parse(&bytes) {
                Ok(scene) => {
                    scn_ok += 1;
                    for (_, lip_path) in scene.actor_lip_archive_paths() {
                        scn_actor_refs += 1;
                        if lip_set.contains(&lip_path.to_ascii_lowercase()) {
                            scn_lips_resolved += 1;
                        }
                    }
                }
                Err(e) => {
                    eprintln!("FAIL SCN {name}: {e}");
                    scn_fail += 1;
                }
            }
        } else if lc.ends_with(".wav") {
            let bytes = archive.extract(name).unwrap_or_else(|e| panic!("extract {name}: {e}"));
            match WavAudio::parse(&bytes) {
                Ok(wav) => {
                    assert!(wav.frame_count() > 0, "{name}: 0 audio frames");
                    wav_ok += 1;
                    wav_total_sec += wav.duration_sec();
                }
                Err(e) => {
                    eprintln!("FAIL WAV {name}: {e}");
                    wav_fail += 1;
                }
            }
        }
    }

    println!(
        "LIP: {}/{} ok ({} keyframes, {} with eyes column, {} failures)",
        lip_ok,
        lip_ok + lip_fail,
        lip_keyframes,
        eyes_lips,
        lip_fail
    );
    println!(
        "SCN: {}/{} ok ({} actor lip refs, {} resolved in SOUND.dat, {} failures)",
        scn_ok,
        scn_ok + scn_fail,
        scn_actor_refs,
        scn_lips_resolved,
        scn_fail
    );
    println!(
        "WAV: {}/{} ok ({:.1} total audio seconds, {} failures)",
        wav_ok,
        wav_ok + wav_fail,
        wav_total_sec,
        wav_fail
    );

    if lip_fail > 0 || scn_fail > 0 || wav_fail > 0 {
        process::exit(1);
    }
}
