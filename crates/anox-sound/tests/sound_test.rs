use std::path::PathBuf;

use anox_sound::{LipTrack, SoundError, SoundScene, Viseme, WavAudio};

fn fixture(name: &str) -> Option<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(path).ok()
}

#[test]
fn parses_dense_and_sparse_lip_tracks_and_maps_ctc_morphs() {
    let dense = b"Frame#,Mouth\r\n0,A\r\n1,G\r\n2,<none>\r\n3,closed\r\n";
    let track = LipTrack::parse(dense).expect("parse dense .lip");
    assert!(!track.has_eyes_column);
    assert_eq!(track.keyframes.len(), 4);
    assert_eq!(track.viseme_at_frame(0), Viseme::A);
    assert_eq!(track.viseme_at_frame(1), Viseme::G);
    assert_eq!(track.viseme_at_frame(2), Viseme::None);
    assert_eq!(track.viseme_at_frame(3), Viseme::Closed);
    assert_eq!(Viseme::A.ctc_morph_name(), Some("1_Mouth_A"));
    assert_eq!(Viseme::I.ctc_morph_name(), Some("1_Mouth_I"));
    assert_eq!(Viseme::Closed.ctc_morph_name(), Some("1_MouthClosed"));
    assert_eq!(Viseme::None.ctc_morph_name(), None);

    // Sparse 3-column eyes+mouth track (matches dialog\boots\magpie\sockg.lip).
    let sparse = b"Frame#,eyes,Mouth\r\n0,<none>,closed\r\n135,<none>,a\r\n139,<none>,f\r\n";
    let st = LipTrack::parse(sparse).expect("parse sparse .lip");
    assert!(st.has_eyes_column);
    assert_eq!(st.viseme_at_frame(50), Viseme::Closed);
    assert_eq!(st.viseme_at_frame(135), Viseme::A);
    assert_eq!(st.viseme_at_frame(138), Viseme::A);
    assert_eq!(st.viseme_at_frame(139), Viseme::F);
    assert_eq!(st.viseme_at_time(136.0 / 30.0), Viseme::A);
}

#[test]
fn parses_scn_dialogue_descriptors() {
    let raw = b"soundfile=dialog/boots/mp3/sockb.mp3\r\nactor1=dialog/boots/magpie/sockb\r\nactor2=dialog/boots/magpie/sockg\r\n";
    let scn = SoundScene::parse(raw).expect("parse .scn");
    assert_eq!(scn.soundfile, "dialog/boots/mp3/sockb.mp3");
    assert_eq!(
        scn.actor_lip_archive_paths(),
        vec![
            (1, "dialog\\boots\\magpie\\sockb.lip".to_string()),
            (2, "dialog\\boots\\magpie\\sockg.lip".to_string()),
        ]
    );
    assert!(matches!(
        SoundScene::parse(b"actor1=foo\n"),
        Err(SoundError::MissingField("soundfile"))
    ));
}

#[test]
fn parses_synthetic_pcm_wav_16bit_and_8bit() {
    let make_wav = |bits: u16, pcm: &[u8]| {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36u32 + pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&22050u32.to_le_bytes());
        let byte_rate = 22050u32 * (bits as u32 / 8);
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&(bits / 8).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        out.extend_from_slice(pcm);
        out
    };

    let w16 = WavAudio::parse(&make_wav(16, &[0x00, 0x40, 0x00, 0xC0])).expect("parse 16-bit WAV");
    assert_eq!(w16.frame_count(), 2);
    assert_eq!(w16.samples_i16(), vec![16384, -16384]);
    assert!((w16.samples_f32()[0] - 0.5).abs() < 1e-4);

    let w8 = WavAudio::parse(&make_wav(8, &[128, 255, 0])).expect("parse 8-bit WAV");
    assert_eq!(w8.frame_count(), 3);
    assert_eq!(w8.samples_i16()[0], 0);
    assert!(w8.samples_i16()[1] > 30000);
    assert!(w8.samples_i16()[2] < -30000);
}

#[test]
fn optional_retail_fixtures_parse_cleanly() {
    if let Some(bytes) = fixture("abbot_scene61_l1.lip") {
        let track = LipTrack::parse(&bytes).expect("parse abbot_scene61_l1.lip");
        assert!(!track.keyframes.is_empty());
        assert_eq!(track.viseme_at_frame(0), Viseme::A);
    }
    if let Some(bytes) = fixture("sockg.lip") {
        let track = LipTrack::parse(&bytes).expect("parse sockg.lip");
        assert!(track.has_eyes_column);
        assert_eq!(track.keyframes.len(), 63);
        assert_eq!(track.viseme_at_frame(136), Viseme::A);
    }
    if let Some(bytes) = fixture("sock.scn") {
        let scn = SoundScene::parse(&bytes).expect("parse sock.scn");
        assert_eq!(scn.actors.len(), 2);
    }
    if let Some(bytes) = fixture("monster_agoon_pain.wav") {
        let wav = WavAudio::parse(&bytes).expect("parse monster_agoon_pain.wav");
        assert_eq!(wav.sample_rate, 22050);
        assert!(wav.duration_sec() > 0.1);
    }
}

#[test]
fn software_mixer_resamples_loops_and_meters_stereo_pcm() {
    use anox_sound::{AudioClip, AudioMixer, MIXER_SAMPLE_RATE};
    use std::sync::Arc;

    // Synthesize a 440 Hz sine wave at 22,050 Hz mono (half mixer rate) so
    // linear resampling, mono->stereo panning, looping, and spectrum metering
    // are all exercised deterministically.
    let sr = 22_050u32;
    let samples: Vec<f32> = (0..2205)
        .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin() * 0.6)
        .collect();
    let music = Arc::new(AudioClip {
        channels: 1,
        sample_rate: sr,
        samples,
    });

    let mut mixer = AudioMixer::new(MIXER_SAMPLE_RATE);
    mixer.play_music(Arc::clone(&music), 0.8, true);
    mixer.play_sfx(Arc::clone(&music), 0.5, -0.5);
    assert_eq!(mixer.active_voice_count(), 2);

    let mut buf = vec![0.0f32; 1024 * 2];
    let meters = mixer.mix_into(&mut buf);
    assert!(
        meters.peak_l > 0.3 && meters.peak_r > 0.2,
        "expected audible mixed stereo signal: {meters:?}"
    );
    assert!(
        meters.peak_l > meters.peak_r,
        "expected left-panned SFX to push peak_l > peak_r"
    );
    // 440 Hz maps right onto band 5 (450 Hz) -> should carry strong spectral energy.
    assert!(
        meters.bands[5] > 0.15,
        "expected 440 Hz energy in band 5, got {:?}",
        meters.bands
    );

    // After ~0.2s of mixing, one-shot 0.1s SFX finishes while looping music stays active.
    for _ in 0..10 {
        mixer.mix_into(&mut buf);
    }
    assert_eq!(mixer.active_voice_count(), 1);
    assert!(mixer.music_duration_sec() > 0.09);
}

#[test]
fn named_looping_sfx_stops_by_name_and_music_pauses() {
    use anox_sound::{AudioClip, AudioMixer, MIXER_SAMPLE_RATE};
    use std::sync::Arc;

    let samples: Vec<f32> = (0..4410).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
    let clip = Arc::new(AudioClip {
        channels: 1,
        sample_rate: 44_100,
        samples,
    });

    let mut mixer = AudioMixer::new(MIXER_SAMPLE_RATE);
    mixer.play_named_sfx(
        Arc::clone(&clip),
        0.7,
        0.0,
        true,
        "games/biggun/ambient.wav",
    );
    mixer.play_sfx(Arc::clone(&clip), 0.7, 0.0);
    assert_eq!(mixer.active_voice_count(), 2);

    // APE `stopsound <path> ...`: case-insensitive name match, loop survives mixing.
    let mut buf = vec![0.0f32; 512 * 2];
    let _ = mixer.mix_into(&mut buf);
    assert_eq!(mixer.stop_sfx_named("GAMES/BIGGUN/AMBIENT.WAV"), 1);
    assert_eq!(mixer.active_voice_count(), 1);
    assert_eq!(mixer.stop_sfx_named("games/biggun/ambient.wav"), 0);

    // APE `pauselevelmusic`/`resumelevelmusic`: paused music contributes
    // silence and holds position; resuming continues the same voice.
    mixer.play_music(Arc::clone(&clip), 0.8, true);
    // Drain the remaining one-shot SFX voice so only (paused) music remains.
    for _ in 0..12 {
        let _ = mixer.mix_into(&mut buf);
    }
    mixer.pause_music();
    assert!(mixer.music_paused());
    let meters = mixer.mix_into(&mut buf);
    assert!(
        meters.peak_l < 0.05 && meters.peak_r < 0.05,
        "paused music must be silent, got {meters:?}"
    );
    let held = mixer.music_position_sec();
    let _ = mixer.mix_into(&mut buf);
    assert_eq!(
        mixer.music_position_sec(),
        held,
        "paused music position must not advance"
    );
    mixer.resume_music();
    assert!(!mixer.music_paused());
    let _ = mixer.mix_into(&mut buf);
    assert!(
        mixer.music_position_sec() > held,
        "resumed music must advance again"
    );
}

#[test]
fn finite_music_play_count_repeats_exactly_the_requested_number_of_times() {
    use anox_sound::{AudioClip, AudioMixer};
    use std::sync::Arc;

    let clip = Arc::new(AudioClip {
        channels: 1,
        sample_rate: 44_100,
        samples: vec![0.25; 4],
    });
    let mut mixer = AudioMixer::default();
    mixer.play_music_n_times(Arc::clone(&clip), 1.0, 2);

    let mut one_pass = vec![0.0; 4 * 2];
    let _ = mixer.mix_into(&mut one_pass);
    assert_eq!(mixer.active_voice_count(), 1);
    assert!(one_pass.iter().any(|sample| *sample != 0.0));

    let _ = mixer.mix_into(&mut one_pass);
    assert_eq!(mixer.active_voice_count(), 0);
    assert!(one_pass.iter().any(|sample| *sample != 0.0));
}
