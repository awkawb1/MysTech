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
use anox_sound::dmusic::{DlsFile, SegmentFile, StyleFile};
use anox_sound::{
    render_segment, LipTrack, Mp3Audio, RenderOptions, SegmentSources, SoundScene, WavAudio,
};

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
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
    let sound_dat = if arg_path.is_dir() {
        arg_path.join("SOUND.dat")
    } else {
        arg_path.to_path_buf()
    };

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

    let (mut lip_ok, mut lip_fail, mut lip_keyframes, mut eyes_lips) =
        (0usize, 0usize, 0usize, 0usize);
    let (mut scn_ok, mut scn_fail, mut scn_actor_refs, mut scn_lips_resolved) =
        (0usize, 0usize, 0usize, 0usize);
    let (mut wav_ok, mut wav_fail, mut wav_total_sec) = (0usize, 0usize, 0.0f64);
    let (mut mp3_ok, mut mp3_fail, mut mp3_total_sec) = (0usize, 0usize, 0.0f64);

    for name in &entries {
        let lc = name.to_ascii_lowercase();
        if lc.ends_with(".lip") {
            let bytes = archive
                .extract(name)
                .unwrap_or_else(|e| panic!("extract {name}: {e}"));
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
            let bytes = archive
                .extract(name)
                .unwrap_or_else(|e| panic!("extract {name}: {e}"));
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
            let bytes = archive
                .extract(name)
                .unwrap_or_else(|e| panic!("extract {name}: {e}"));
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
            let bytes = archive
                .extract(name)
                .unwrap_or_else(|e| panic!("extract {name}: {e}"));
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

    // DirectMusic census: the GOG install ships no .sgt/.sty/.dls payloads
    // (music was pre-rendered to MP3), but an original-CD install would.
    // Parse every loose DirectMusic file found and smoke-render every
    // segment against the full loose style/bank pool.
    let (mut sgt_ok, mut sgt_fail, mut sgt_rendered_sec) = (0usize, 0usize, 0.0f64);
    let (mut sty_ok, mut sty_fail) = (0usize, 0usize);
    let (mut dls_ok, mut dls_fail, mut dls_waves) = (0usize, 0usize, 0usize);

    let mut dmusic_files: Vec<PathBuf> = Vec::new();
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
            for f in &files {
                let ext = f
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "sgt" || ext == "sty" || ext == "dls" {
                    dmusic_files.push(f.clone());
                }
            }
            for f in files {
                let ext = f
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "mp3" {
                    let bytes =
                        std::fs::read(&f).unwrap_or_else(|e| panic!("read {}: {e}", f.display()));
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
                    let bytes =
                        std::fs::read(&f).unwrap_or_else(|e| panic!("read {}: {e}", f.display()));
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

    // Parse the DirectMusic pool, then smoke-render each segment (duration
    // capped; expansion still walks the whole segment tick range).
    {
        let mut styles: Vec<StyleFile> = Vec::new();
        let mut banks: Vec<DlsFile> = Vec::new();
        let mut segments: Vec<(PathBuf, SegmentFile)> = Vec::new();
        for f in &dmusic_files {
            let ext = f
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let bytes = std::fs::read(f).unwrap_or_else(|e| panic!("read {}: {e}", f.display()));
            match ext.as_str() {
                "sty" => match StyleFile::parse(&bytes) {
                    Ok(sty) => {
                        sty_ok += 1;
                        styles.push(sty);
                    }
                    Err(e) => {
                        eprintln!("FAIL STY {}: {e}", f.display());
                        sty_fail += 1;
                    }
                },
                "dls" => match DlsFile::parse(&bytes) {
                    Ok(dls) => {
                        dls_ok += 1;
                        dls_waves += dls.waves.len();
                        banks.push(dls);
                    }
                    Err(e) => {
                        eprintln!("FAIL DLS {}: {e}", f.display());
                        dls_fail += 1;
                    }
                },
                "sgt" => match SegmentFile::parse(&bytes) {
                    Ok(seg) => {
                        sgt_ok += 1;
                        segments.push((f.clone(), seg));
                    }
                    Err(e) => {
                        eprintln!("FAIL SGT {}: {e}", f.display());
                        sgt_fail += 1;
                    }
                },
                _ => {}
            }
        }
        let sources = SegmentSources {
            styles: styles.iter().collect(),
            dls: banks.iter().collect(),
        };
        let opts = RenderOptions {
            max_duration_sec: 60.0,
            ..RenderOptions::default()
        };
        for (path, seg) in &segments {
            match render_segment(seg, &sources, &opts) {
                Ok(rendered) => {
                    sgt_rendered_sec += rendered.duration_sec();
                }
                Err(e) => {
                    eprintln!("FAIL SGT RENDER {}: {e}", path.display());
                    sgt_fail += 1;
                }
            }
        }
        if segments.is_empty() && dmusic_files.is_empty() {
            println!("DIRECTMUSIC: no .sgt/.sty/.dls files found under MUSIC/ or SOUND/ (expected on the GOG MP3 install)");
        }
    }

    println!(
        "STY: {}/{} ok ({} failures)",
        sty_ok,
        sty_ok + sty_fail,
        sty_fail
    );
    println!(
        "DLS: {}/{} ok ({} waves decoded, {} failures)",
        dls_ok,
        dls_ok + dls_fail,
        dls_waves,
        dls_fail
    );
    println!(
        "SGT: {}/{} ok ({:.1} rendered seconds capped at 60s each, {} failures)",
        sgt_ok,
        sgt_ok + sgt_fail,
        sgt_rendered_sec,
        sgt_fail
    );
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

    if lip_fail > 0
        || scn_fail > 0
        || wav_fail > 0
        || mp3_fail > 0
        || sgt_fail > 0
        || sty_fail > 0
        || dls_fail > 0
    {
        process::exit(1);
    }
}
