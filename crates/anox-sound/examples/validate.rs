//! Validates `anox-sound` against EVERY `.lip`, `.scn`, `.wav`, and `.mp3`
//! file in a retail `SOUND.dat` archive — plus optional sibling loose
//! `MUSIC/` and `SOUND/` `.mp3`/`.wav` directories when given `anoxdata/` or
//! `anoxdata/SOUND.dat`.
//!
//! Usage:
//!   cargo run --release --example validate -p anox-sound -- /path/to/anoxdata/SOUND.dat

use std::collections::HashSet;
use std::env;
use std::path::{Path, PathBuf};
use std::process;

use anox_adat::AdatArchive;
use anox_sound::{LipTrack, Mp3Audio, SoundScene, WavAudio};

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk_files(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn main() {
    let arg = env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: validate <path-to-SOUND.dat-or-anoxdata>");
        process::exit(2);
    });
    let arg_path = Path::new(&arg);
    let sound_dat = if arg_path.is_dir() { arg_path.join("SOUND.dat") } else { arg_path.to_path_buf() };

    let mut archive = AdatArchive::open(&sound_dat).unwrap_or_else(|e| {
        eprintln!("failed to open {}: {e}", sound_dat.display());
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
    let (mut mp3_ok, mut mp3_fail, mut mp3_total_sec) = (0usize, 0usize, 0.0f64);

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
        } else if lc.ends_with(".mp3") {
            let bytes = archive.extract(name).unwrap_or_else(|e| panic!("extract {name}: {e}"));
            match Mp3Audio::parse(&bytes) {
                Ok(mp3) => {
                    mp3_ok += 1;
                    mp3_total_sec += mp3.duration_sec();
                }
                Err(e) => {
                    eprintln!("FAIL ARCHIVE MP3 {name}: {e}");
                    mp3_fail += 1;
                }
            }
        }
    }

    // Also validate loose retail MUSIC/ and SOUND/ directories alongside SOUND.dat if present.
    if let Some(root) = sound_dat.parent() {
        for sub in ["MUSIC", "SOUND"] {
            let dir = root.join(sub);
            if !dir.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            walk_files(&dir, &mut files);
            files.sort();
            for f in files {
                let ext = f.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                if ext == "mp3" {
                    let bytes = std::fs::read(&f).unwrap_or_else(|e| panic!("read {}: {e}", f.display()));
                    match Mp3Audio::parse(&bytes) {
                        Ok(mp3) => {
                            mp3_ok += 1;
                            mp3_total_sec += mp3.duration_sec();
                        }
                        Err(e) => {
                            eprintln!("FAIL MP3 {}: {e}", f.display());
                            mp3_fail += 1;
                        }
                    }
                } else if ext == "wav" {
                    let bytes = std::fs::read(&f).unwrap_or_else(|e| panic!("read {}: {e}", f.display()));
                    match WavAudio::parse(&bytes) {
                        Ok(wav) => {
                            wav_ok += 1;
                            wav_total_sec += wav.duration_sec();
                        }
                        Err(e) => {
                            eprintln!("FAIL LOOSE WAV {}: {e}", f.display());
                            wav_fail += 1;
                        }
                    }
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
    println!(
        "MP3: {}/{} ok ({:.1} total audio seconds, {} failures)",
        mp3_ok,
        mp3_ok + mp3_fail,
        mp3_total_sec,
        mp3_fail
    );

    if lip_fail > 0 || scn_fail > 0 || wav_fail > 0 || mp3_fail > 0 {
        process::exit(1);
    }
}
