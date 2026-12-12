//! Native DirectMusic `.sgt` wiring tests for the APE music-segment
//! verbs. The GOG install ships no `.sgt` files, so these tests build a
//! minimal segment byte-by-byte (DX8 segh, tempo track, one sequence
//! track with a loop region) into a temp `MUSIC/Bricks/` tree and drive
//! `setmusicdir`/`loadmusicseg`/`playmusicseg`/`stopmusicseg` through
//! `process_ape_effects` — the exact call sequence retail `scommons.ape`
//! and `routubes10.ape` use. The MP3-bridge path is covered separately in
//! `game_test.rs` (`legacy_musicseg_commands_*`).

use std::collections::HashMap;
use std::path::PathBuf;

use anox_ape::{ApeEffect, ApeState};
use anox_bsp::BspFile;
use anox_game::{
    parse_doors, process_ape_effects, resolve_music_segment, resolve_music_segment_native,
    ApeEffectRuntime, PartyInventory,
};
use anox_sound::AudioOutput;

fn zordos_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../anox-bsp/tests/fixtures/zordos.bsp")
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("anox-{label}-{}-{nonce}", std::process::id()))
}

fn chunk(id: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(id.as_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn riff(form: &str, parts: &[Vec<u8>]) -> Vec<u8> {
    let body_len: usize = 4 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body_len as u32).to_le_bytes());
    out.extend_from_slice(form.as_bytes());
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}

fn list(typ: &str, parts: &[Vec<u8>]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(typ.as_bytes());
    for p in parts {
        payload.extend_from_slice(p);
    }
    chunk("LIST", &payload)
}

fn trkh(chunk_id: &str) -> Vec<u8> {
    let mut b = vec![0u8; 32];
    b[24..28].copy_from_slice(chunk_id.as_bytes());
    chunk("trkh", &b)
}

/// Minimal .sgt: length 3072 ticks (2 s @ 120 BPM), loop [768, 1536),
/// one held middle-C sequence note. DX8 segh (40 B), tetr tempo 120,
/// seqt/evtl with a single 20-byte note-on item.
fn synthetic_sgt() -> Vec<u8> {
    let mut segh = vec![0u8; 40];
    segh[4..8].copy_from_slice(&3072i32.to_le_bytes()); // length
    segh[12..16].copy_from_slice(&768i32.to_le_bytes()); // loop start
    segh[16..20].copy_from_slice(&1536i32.to_le_bytes()); // loop end
    segh[20..24].copy_from_slice(&768u32.to_le_bytes()); // resolution

    let mut tempo_rec = vec![0u8; 16];
    tempo_rec[8..16].copy_from_slice(&120.0f64.to_le_bytes());
    let mut tempo_payload = Vec::new();
    tempo_payload.extend_from_slice(&16u32.to_le_bytes());
    tempo_payload.extend_from_slice(&tempo_rec);
    let tempo_track = riff("DMTK", &[trkh("tetr"), chunk("tetr", &tempo_payload)]);

    let mut item = vec![0u8; 20];
    item[4..8].copy_from_slice(&3072i32.to_le_bytes()); // duration
    item[14] = 0x90;
    item[15] = 60;
    item[16] = 100;
    let mut evtl_payload = Vec::new();
    evtl_payload.extend_from_slice(&20u32.to_le_bytes());
    evtl_payload.extend_from_slice(&item);
    let seqt = list("seqt", &[list("evtl", &[evtl_payload])]);
    let seq_track = riff("DMTK", &[trkh("seqt"), seqt]);

    riff(
        "DMSG",
        &[
            chunk("segh", &segh),
            list("trkl", &[tempo_track, seq_track]),
        ],
    )
}

#[test]
fn native_sgt_loads_plays_with_loop_and_stops() {
    let data_dir = unique_temp_dir("sgt-native");
    let bricks = data_dir.join("MUSIC/Bricks");
    std::fs::create_dir_all(&bricks).unwrap();
    std::fs::write(bricks.join("SEG Bricks Jazzy 1.0.sgt"), synthetic_sgt()).unwrap();
    let root = data_dir.to_string_lossy().to_string();

    // Native resolver finds it (no MP3 exists in this tree at all).
    let resolved =
        resolve_music_segment_native(&root, Some("Music/Bricks"), "SEG Bricks Jazzy 1.0.sgt")
            .expect("native .sgt resolves");
    assert!(resolved.native_sgt);
    assert!(
        resolved.clip.duration_sec() > 1.9,
        "rendered length {}",
        resolved.clip.duration_sec()
    );
    assert_eq!(resolved.loop_start_frame, Some(22050)); // 768 ticks @120bpm = 0.5 s
    assert_eq!(resolved.loop_end_frame, Some(44100)); // 1536 ticks = 1.0 s
                                                      // Unified resolver picks native first.
    assert!(
        resolve_music_segment(&root, None, "SEG Bricks Jazzy 1.0.sgt")
            .unwrap()
            .native_sgt
    );

    let Ok(raw) = std::fs::read(zordos_fixture()) else {
        return;
    };
    let bsp = BspFile::parse(&raw).unwrap();
    let mut doors = parse_doors(&bsp);
    let mut trains = Vec::new();
    let mut inventory = PartyInventory::default();
    let mut runtime = ApeEffectRuntime::default();
    let audio = AudioOutput::start(false);
    let catalog: HashMap<String, anox_game::ShopCatalogItem> = HashMap::new();
    let effects = [
        ApeEffect::Extern("setmusicdir \"Music/Bricks\"".to_string()),
        ApeEffect::Extern("loadmusicseg \"SEG Bricks Jazzy 1.0.sgt\"".to_string()),
        ApeEffect::Extern("playmusicseg \"SEG Bricks Jazzy 1.0.sgt\" 999".to_string()),
    ];
    let mut ape_state = ApeState::new();
    process_ape_effects(
        &effects,
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        &root,
        None,
        &mut ape_state,
    );

    assert_eq!(runtime.music_dir.as_deref(), Some("Music/Bricks"));
    assert_eq!(
        runtime
            .loaded_music_segment
            .as_ref()
            .map(|(n, _)| n.as_str()),
        Some("SEG Bricks Jazzy 1.0.sgt")
    );
    assert_eq!(
        runtime.loaded_music_segment_loop,
        Some((Some(22050), Some(44100))),
        "native preload must retain the segment loop region"
    );
    assert_eq!(
        runtime.playing_music_segment.as_deref(),
        Some("SEG Bricks Jazzy 1.0.sgt")
    );
    assert_eq!(runtime.ignored_counts.get("playmusicseg"), None);
    assert_eq!(runtime.ignored_counts.get("loadmusicseg"), None);
    let mixer = audio.mixer().lock().unwrap();
    assert!(
        mixer.music_duration_sec() > 1.9,
        "mixer plays the native render, got {}",
        mixer.music_duration_sec()
    );

    drop(mixer);
    process_ape_effects(
        &[ApeEffect::Extern("stopmusicseg".to_string())],
        &mut runtime,
        &bsp,
        &mut doors,
        &mut trains,
        &mut inventory,
        &catalog,
        &audio,
        &root,
        None,
        &mut ape_state,
    );
    assert_eq!(runtime.playing_music_segment, None);
    assert_eq!(audio.mixer().lock().unwrap().music_duration_sec(), 0.0);
}

#[test]
fn native_resolver_returns_none_without_sgt_file() {
    let data_dir = unique_temp_dir("sgt-absent");
    std::fs::create_dir_all(data_dir.join("MUSIC/Bricks")).unwrap();
    let root = data_dir.to_string_lossy().to_string();
    assert!(
        resolve_music_segment_native(&root, Some("Music/Bricks"), "SEG Bricks Jazzy 1.0.sgt")
            .is_none()
    );
    // And the unified resolver falls through to the MP3 bridge (also absent here).
    assert!(
        resolve_music_segment(&root, Some("Music/Bricks"), "SEG Bricks Jazzy 1.0.sgt").is_none()
    );
}
