//! Synthetic-fixture tests for the native DirectMusic parsers/renderer.
//!
//! The GOG retail install contains no `.sgt`/`.sty`/`.dls` payloads (music
//! was pre-rendered to MP3), so these tests hand-build RIFF files byte by
//! byte following the Microsoft `dmusicf.h` layouts. Builders local to
//! this file mirror the on-disk record sizes exactly (segment header DX8
//! 40 B, seq items 20 B, tempo items 16 B, style notes 24 B, partrefs
//! DX8 28 B, wsmp 20 B, …).

use anox_sound::dmusic::{DlsFile, SegmentFile, StyleFile};
use anox_sound::{
    render_segment, AudioClip, AudioMixer, RenderOptions, SegmentSources, SoundError,
};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// RIFF builders
// ---------------------------------------------------------------------------

fn chunk(id: &str, payload: &[u8]) -> Vec<u8> {
    assert_eq!(id.len(), 4, "chunk id must be 4 bytes: {id}");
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
    assert_eq!(form.len(), 4);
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
    assert_eq!(typ.len(), 4);
    let mut payload = Vec::new();
    payload.extend_from_slice(typ.as_bytes());
    for p in parts {
        payload.extend_from_slice(p);
    }
    chunk("LIST", &payload)
}

fn array_chunk(id: &str, elem_size: u32, records: &[Vec<u8>]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&elem_size.to_le_bytes());
    for r in records {
        assert_eq!(r.len(), elem_size as usize, "{id} record size");
        payload.extend_from_slice(r);
    }
    chunk(id, &payload)
}

fn rec(size: usize) -> Vec<u8> {
    vec![0u8; size]
}

fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_i32(buf: &mut [u8], off: usize, v: i32) {
    put_u32(buf, off, v as u32);
}
fn put_u16(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn put_i16(buf: &mut [u8], off: usize, v: i16) {
    put_u16(buf, off, v as u16);
}

fn segh(length: i32, repeats: u32, loop_start: i32, loop_end: i32) -> Vec<u8> {
    // DX8 DMUS_IO_SEGMENT_HEADER: 40 bytes.
    let mut b = rec(40);
    put_u32(&mut b, 0, repeats);
    put_i32(&mut b, 4, length);
    put_i32(&mut b, 8, 0); // play_start
    put_i32(&mut b, 12, loop_start);
    put_i32(&mut b, 16, loop_end);
    put_u32(&mut b, 20, 768); // resolution
    b
}

fn trkh(chunk_id: &str, chunk_type: &str) -> Vec<u8> {
    let mut b = rec(32);
    // guidClassID zeros, dwPosition 0, dwGroup 0
    b[24..28].copy_from_slice(chunk_id.as_bytes());
    b[28..32].copy_from_slice(chunk_type.as_bytes());
    chunk("trkh", &b)
}

fn track_form(parts: Vec<Vec<u8>>) -> Vec<u8> {
    riff("DMTK", &parts)
}

fn tempo_track(items: &[(i32, f64)]) -> Vec<u8> {
    let records: Vec<Vec<u8>> = items
        .iter()
        .map(|&(time, tempo)| {
            let mut r = rec(16);
            put_i32(&mut r, 0, time);
            r[8..16].copy_from_slice(&tempo.to_le_bytes());
            r
        })
        .collect();
    track_form(vec![
        trkh("tetr", "\0\0\0\0"),
        array_chunk("tetr", 16, &records),
    ])
}

fn seq_item(time: i32, duration: i32, pchannel: u32, status: u8, byte1: u8, byte2: u8) -> Vec<u8> {
    let mut r = rec(20);
    put_i32(&mut r, 0, time);
    put_i32(&mut r, 4, duration);
    put_u32(&mut r, 8, pchannel);
    r[14] = status;
    r[15] = byte1;
    r[16] = byte2;
    r
}

fn array_payload(elem_size: u32, records: &[Vec<u8>]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&elem_size.to_le_bytes());
    for r in records {
        payload.extend_from_slice(r);
    }
    payload
}

fn seq_track(items: Vec<Vec<u8>>, curves: Vec<Vec<u8>>) -> Vec<u8> {
    // evtl/curl are LISTs whose payload is the raw array (elem-size prefix
    // + records), not nested chunks (Wine DMUS_FOURCC_SEQ_LIST).
    let evtl = list("evtl", &[array_payload(20, &items)]);
    let mut parts = vec![evtl];
    if !curves.is_empty() {
        parts.push(list("curl", &[array_payload(32, &curves)]));
    }
    let seqt = list("seqt", &parts);
    track_form(vec![trkh("seqt", "\0\0\0\0"), seqt])
}

fn segment_bytes(length: i32, tracks: Vec<Vec<u8>>) -> Vec<u8> {
    segment_bytes_loop(length, 0, 0, 0, tracks)
}

fn segment_bytes_loop(
    length: i32,
    repeats: u32,
    loop_start: i32,
    loop_end: i32,
    tracks: Vec<Vec<u8>>,
) -> Vec<u8> {
    let mut top: Vec<Vec<u8>> = vec![chunk("segh", &segh(length, repeats, loop_start, loop_end))];
    top.push(list("trkl", &tracks));
    riff("DMSG", &top)
}

// ---------------------------------------------------------------------------
// DLS builder (one PCM wave, one instrument)
// ---------------------------------------------------------------------------

fn sine_wave(freq: f64, rate: u32, seconds: f64) -> Vec<u8> {
    let frames = (rate as f64 * seconds) as usize;
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let s = (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin();
        out.extend_from_slice(&((s * 12000.0) as i16).to_le_bytes());
    }
    out
}

fn wsmp_chunk(unity: u16, fine: i16, attenuation: i32, loops: &[(u32, u32, u32)]) -> Vec<u8> {
    let mut payload = rec(20 + loops.len() * 16);
    put_u32(&mut payload, 0, (20 + loops.len() * 16) as u32);
    put_u16(&mut payload, 4, unity);
    put_i16(&mut payload, 6, fine);
    put_i32(&mut payload, 8, attenuation);
    put_u32(&mut payload, 16, loops.len() as u32);
    for (i, &(ty, start, len)) in loops.iter().enumerate() {
        let base = 20 + i * 16;
        put_u32(&mut payload, base, 16);
        put_u32(&mut payload, base + 4, ty);
        put_u32(&mut payload, base + 8, start);
        put_u32(&mut payload, base + 12, len);
    }
    chunk("wsmp", &payload)
}

fn rgnh_chunk() -> Vec<u8> {
    let mut b = rec(12);
    put_u16(&mut b, 0, 0); // key low
    put_u16(&mut b, 2, 127); // key high
    put_u16(&mut b, 4, 0); // vel low
    put_u16(&mut b, 6, 127); // vel high
    chunk("rgnh", &b)
}

fn wlnk_chunk(table_index: u32) -> Vec<u8> {
    let mut b = rec(12);
    put_u32(&mut b, 8, table_index);
    chunk("wlnk", &b)
}

fn make_dls(
    wave_pcm: &[u8],
    wave_rate: u32,
    unity: u16,
    format: u16,
    block_align: u16,
    fmt_extra: &[u8],
) -> Vec<u8> {
    let mut fmt_payload = Vec::new();
    fmt_payload.extend_from_slice(&format.to_le_bytes());
    fmt_payload.extend_from_slice(&1u16.to_le_bytes()); // channels
    fmt_payload.extend_from_slice(&wave_rate.to_le_bytes());
    fmt_payload.extend_from_slice(&(wave_rate * 2).to_le_bytes()); // avg bytes/sec
    fmt_payload.extend_from_slice(&block_align.to_le_bytes());
    fmt_payload.extend_from_slice(&16u16.to_le_bytes()); // bits
    fmt_payload.extend_from_slice(fmt_extra);
    let fmt = chunk("fmt ", &fmt_payload);

    let wave_list = list(
        "wave",
        &[fmt, wsmp_chunk(unity, 0, 0, &[]), chunk("data", wave_pcm)],
    );
    let region = list(
        "rgn ",
        &[rgnh_chunk(), wsmp_chunk(unity, 0, 0, &[]), wlnk_chunk(0)],
    );
    let lrgn = list("lrgn", &[region]);
    let mut insh = rec(12);
    put_u32(&mut insh, 0, 1); // region count
    put_u32(&mut insh, 4, 0); // bank
    put_u32(&mut insh, 8, 0); // patch
    let ins = list("ins ", &[chunk("insh", &insh), lrgn]);
    let lins = list("lins", &[ins]);
    let wvpl = list("wvpl", &[wave_list]);
    let mut colh = rec(4);
    put_u32(&mut colh, 0, 1);
    riff(
        "DLS ",
        &[chunk("vers", &rec(8)), chunk("colh", &colh), lins, wvpl],
    )
}

fn band_instrument_chunk(patch: u32, bank: u32, pan: u8, volume: u8, flags: u32) -> Vec<u8> {
    // DMUS_IO_INSTRUMENT DX8: 44 bytes on disk with the historical layout
    // our parser reads sequentially.
    let mut b = rec(44);
    put_u32(&mut b, 0, patch | (bank << 8));
    put_u32(&mut b, 8, 0); // note range low.. (zeros accepted)
    put_u32(&mut b, 16, 127);
    put_u32(&mut b, 24, 0); // dwPChannel
    put_u32(&mut b, 28, flags);
    b[32] = pan;
    b[33] = volume;
    b
}

fn band_form(instruments: Vec<Vec<u8>>) -> Vec<u8> {
    let lbil_parts: Vec<Vec<u8>> = instruments
        .iter()
        .map(|inst| list("lbin", &[chunk("bins", inst)]))
        .collect();
    riff("DMBD", &[list("lbil", &lbil_parts)])
}

fn band_track(items: Vec<(i32, Vec<u8>)>) -> Vec<u8> {
    let lbnd_parts: Vec<Vec<u8>> = items
        .iter()
        .map(|(time, band)| {
            let mut bdih = rec(4);
            put_i32(&mut bdih, 0, *time);
            list("lbnd", &[chunk("bdih", &bdih), band.clone()])
        })
        .collect();
    let lbdl = list("lbdl", &lbnd_parts);
    let dmbt = riff("DMBT", &[lbdl]);
    track_form(vec![trkh("DMBT", "\0\0\0\0"), dmbt])
}

// ---------------------------------------------------------------------------
// Style builder
// ---------------------------------------------------------------------------

const PART_GUID: [u8; 16] = [7; 16];

fn make_style() -> Vec<u8> {
    // styh: timesig (4/4, grids 2) + tempo 120
    let mut styh = rec(12);
    styh[0] = 4;
    styh[1] = 4;
    put_u16(&mut styh, 2, 2);
    styh[4..12].copy_from_slice(&120.0f64.to_le_bytes());

    // prth: timesig + variation_choices[32] (first = 1) + guid + measures
    // + playmode/invert bytes + pad + flags
    let mut prth = rec(4 + 128 + 16 + 2 + 3 + 4);
    prth[0] = 4;
    prth[1] = 4;
    put_u16(&mut prth, 2, 2);
    put_u32(&mut prth, 4, 1); // variation_choices[0]
    prth[132..148].copy_from_slice(&PART_GUID);
    put_u16(&mut prth, 148, 1); // length_measures
    prth[150] = 0; // play_mode_flags (FIXED)
    prth[151] = 110; // invert upper (unused at FIXED)
    prth[152] = 10;

    // note record (24 B): grid 0, variation 1, duration 768, offset 0,
    // music value 69 (FIXED), velocity 100, ranges 0, inversion 0, flags 0
    let mut note = rec(24);
    put_i32(&mut note, 0, 0);
    put_u32(&mut note, 4, 1);
    put_i32(&mut note, 8, 768);
    put_u16(&mut note, 14, 69);
    note[16] = 100;
    let note_chunk = array_chunk("note", 24, &[note]);

    let part = list("part", &[chunk("prth", &prth), note_chunk]);

    // ptnh: timesig, groove 0..100, embellishment 0, measures 1, dest 0,0, flags
    let mut ptnh = rec(16);
    ptnh[0] = 4;
    ptnh[1] = 4;
    put_u16(&mut ptnh, 2, 2);
    ptnh[4] = 0;
    ptnh[5] = 100;
    put_u16(&mut ptnh, 8, 1); // length_measures
    let rhtm = chunk("rhtm", &0u32.to_le_bytes());

    // prfc DX8 (28 B): guid, logical 0, lock 0, level 0, priority 0,
    // random 0, pad, pchannel 0
    let mut prfc = rec(28);
    prfc[0..16].copy_from_slice(&PART_GUID);
    let pref = list("pref", &[chunk("prfc", &prfc)]);
    let pattern = list("pttn", &[chunk("ptnh", &ptnh), rhtm, pref]);

    riff("DMST", &[chunk("styh", &styh), part, pattern])
}

fn style_track_and_command_track() -> Vec<Vec<u8>> {
    // DMRF reference to "test.sty"
    let mut refh = rec(20);
    refh[16..20].copy_from_slice(&0x08u32.to_le_bytes()); // valid: file name
    let mut file_utf16 = Vec::new();
    for u in "test.sty".encode_utf16().chain(std::iter::once(0)) {
        file_utf16.extend_from_slice(&u.to_le_bytes());
    }
    let dmrf = list("DMRF", &[chunk("refh", &refh), chunk("file", &file_utf16)]);
    let mut stmp = rec(4);
    put_i32(&mut stmp, 0, 0);
    let strf = list("strf", &[chunk("stmp", &stmp), dmrf]);
    let sttr = list("sttr", &[strf]);
    let style_track = track_form(vec![trkh("sttr", "\0\0\0\0"), sttr]);

    // cmnd: groove command at 0, level 50
    let mut cmd = rec(12);
    cmd[7] = 0; // command = GROOVE
    cmd[8] = 50; // groove level
    cmd[9] = 0; // groove range
    let command_track = track_form(vec![
        trkh("cmnd", "\0\0\0\0"),
        array_chunk("cmnd", 12, &[cmd]),
    ]);
    vec![style_track, command_track]
}

// ---------------------------------------------------------------------------
// Measurement helpers
// ---------------------------------------------------------------------------

fn rms(samples: &[f32], sr: u32, from_sec: f64, to_sec: f64) -> f32 {
    let from = (from_sec * sr as f64) as usize * 2;
    let to = ((to_sec * sr as f64) as usize * 2).min(samples.len());
    if to <= from {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for &s in &samples[from..to] {
        sum += (s as f64) * (s as f64);
        n += 1;
    }
    (sum / n.max(1) as f64).sqrt() as f32
}

fn dominant_freq(samples: &[f32], sr: u32, from_sec: f64, to_sec: f64) -> f64 {
    // Zero-crossing estimate on the left channel.
    let from = (from_sec * sr as f64) as usize;
    let to = ((to_sec * sr as f64) as usize).min(samples.len() / 2);
    let mut crossings = 0usize;
    let mut prev = 0.0f32;
    for frame in from..to {
        let s = samples[frame * 2];
        if (prev < 0.0 && s >= 0.0) || (prev >= 0.0 && s < 0.0) {
            crossings += 1;
        }
        prev = s;
    }
    let dur = (to - from) as f64 / sr as f64;
    if dur <= 0.0 {
        return 0.0;
    }
    crossings as f64 / 2.0 / dur
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn parses_segment_tempo_and_sequence_tracks() {
    let bytes = segment_bytes(
        1536,
        vec![
            tempo_track(&[(0, 120.0), (768, 90.0)]),
            seq_track(
                vec![
                    seq_item(0, 768, 0, 0x90, 69, 100),
                    seq_item(768, 0, 0, 0xC0, 5, 0),
                ],
                vec![],
            ),
        ],
    );
    let seg = SegmentFile::parse(&bytes).expect("parse .sgt");
    assert_eq!(seg.header.length, 1536);
    assert_eq!(seg.header.disk_size, 40);
    assert_eq!(seg.header.resolution, 768);
    let tempos = seg.tempo_items();
    assert_eq!(tempos.len(), 2);
    assert_eq!(tempos[0].time, 0);
    assert!((tempos[1].tempo - 90.0).abs() < 1e-9);
    let items = seg.seq_items();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].status, 0x90);
    assert_eq!(items[0].byte1, 69);
    assert_eq!(items[0].duration, 768);
    assert_eq!(items[1].status, 0xC0);
    assert_eq!(items[1].byte1, 5);
}

#[test]
fn renders_sequence_note_with_fallback_synth() {
    let bytes = segment_bytes(
        768,
        vec![
            tempo_track(&[(0, 120.0)]),
            seq_track(vec![seq_item(0, 768, 0, 0x90, 69, 100)], vec![]),
        ],
    );
    let seg = SegmentFile::parse(&bytes).expect("parse .sgt");
    let sources = SegmentSources::default();
    let rendered = render_segment(&seg, &sources, &RenderOptions::default()).expect("render");
    // 768 ticks at 120 BPM = 0.5 s, plus the 1.5 s release tail.
    assert!(
        (rendered.duration_sec() - 2.0).abs() < 0.02,
        "dur {}",
        rendered.duration_sec()
    );
    assert!(
        rms(&rendered.clip.samples, 44100, 0.05, 0.4) > 0.02,
        "note should sound"
    );
    let f = dominant_freq(&rendered.clip.samples, 44100, 0.05, 0.45);
    assert!((f - 440.0).abs() < 25.0, "expected ~440 Hz, got {f}");
    assert_eq!(rendered.loop_start_frame, None);
    assert_eq!(rendered.loop_end_frame, None);
}

#[test]
fn tempo_track_stretches_rendered_time() {
    let mk = |tempo: f64| {
        let bytes = segment_bytes(
            768,
            vec![
                tempo_track(&[(0, tempo)]),
                seq_track(vec![seq_item(0, 768, 0, 0x90, 69, 100)], vec![]),
            ],
        );
        let seg = SegmentFile::parse(&bytes).unwrap();
        render_segment(&seg, &SegmentSources::default(), &RenderOptions::default()).unwrap()
    };
    let fast = mk(120.0);
    let slow = mk(60.0);
    assert!(
        slow.duration_sec() > fast.duration_sec() + 0.4,
        "60bpm must render longer: {} vs {}",
        slow.duration_sec(),
        fast.duration_sec()
    );
}

#[test]
fn renders_dls_samples_at_pitched_rates() {
    // Wave recorded at A4 (440 Hz @ 22050). Unity note 69. One second
    // long so the octave-up voice still has signal at 0.55-0.85 s.
    let pcm = sine_wave(440.0, 22050, 1.0);
    let dls_bytes = make_dls(&pcm, 22050, 69, 1, 2, &[]);
    let dls = DlsFile::parse(&dls_bytes).expect("parse .dls");
    assert_eq!(dls.instruments.len(), 1);
    assert_eq!(dls.waves.len(), 1);
    assert_eq!(dls.waves[0].sample_rate, 22050);
    assert!(dls.waves[0].samples.len() > 10000);

    // Band assigns patch 0 / bank 0 to PChannel 0; notes A4 then A5.
    let flags = 0x0001 | 0x0020 | 0x0040; // valid patch + pan + volume
    let segments = segment_bytes(
        1536,
        vec![
            tempo_track(&[(0, 120.0)]),
            band_track(vec![(
                0,
                band_form(vec![band_instrument_chunk(0, 0, 64, 127, flags)]),
            )]),
            seq_track(
                vec![
                    seq_item(0, 768, 0, 0x90, 69, 127),
                    seq_item(768, 768, 0, 0x90, 81, 127),
                ],
                vec![],
            ),
        ],
    );
    let seg = SegmentFile::parse(&segments).expect("parse .sgt");
    let sources = SegmentSources {
        styles: vec![],
        dls: vec![&dls],
    };
    let rendered = render_segment(&seg, &sources, &RenderOptions::default()).expect("render");
    let f1 = dominant_freq(&rendered.clip.samples, 44100, 0.05, 0.4);
    let f2 = dominant_freq(&rendered.clip.samples, 44100, 0.55, 0.85);
    assert!((f1 - 440.0).abs() < 20.0, "A4 from DLS wave: got {f1}");
    assert!((f2 - 880.0).abs() < 30.0, "A5 pitched up octave: got {f2}");
}

#[test]
fn decodes_ms_adpcm_dls_wave() {
    // Mono block, predictor class 0 (coeffs 256,0): pred = previous sample.
    // Header s1=0, s2=0, delta=1000; nibble codes 1,2,3,0,0,0 ->
    // samples: 0,0, +1000, +2000 more (3000), +3000 more (6000), then flat.
    let mut data = Vec::new();
    data.push(0u8); // predictor class
    data.extend_from_slice(&1000i16.to_le_bytes()); // delta
    data.extend_from_slice(&0i16.to_le_bytes()); // s1
    data.extend_from_slice(&0i16.to_le_bytes()); // s2
    data.extend_from_slice(&[0x12, 0x30, 0x00]); // nibbles 1,2,3,0,0,0
                                                 // fmt extra: bits u16, coef count u16 (7), samples/block u16, 7 pairs.
    let mut extra = Vec::new();
    extra.extend_from_slice(&7u16.to_le_bytes());
    extra.extend_from_slice(&8u16.to_le_bytes());
    let std_coeffs: [(i16, i16); 7] = [
        (256, 0),
        (512, -256),
        (0, 0),
        (192, 64),
        (240, 0),
        (460, -208),
        (392, -232),
    ];
    for &(a, b) in &std_coeffs {
        extra.extend_from_slice(&a.to_le_bytes());
        extra.extend_from_slice(&b.to_le_bytes());
    }
    let dls_bytes = make_dls(&data, 22050, 69, 2, 10, &extra);
    // make_dls always writes bits=16 before extra; the ADPCM reader expects
    // bits, coef_count, samples_per_block, pairs. Our extra starts with the
    // coef count, matching that layout.
    let dls = DlsFile::parse(&dls_bytes).expect("parse .dls");
    let samples = &dls.waves[0].samples;
    assert_eq!(
        samples.len(),
        8,
        "2 header + 6 coded samples, got {}",
        samples.len()
    );
    let expect = [0.0, 0.0, 1000.0, 3000.0, 6000.0, 6000.0, 6000.0, 6000.0];
    for (got, want) in samples.iter().zip(expect.iter()) {
        assert!(
            (got * 32768.0 - want).abs() < 1.0,
            "adpcm sample {got} want {want}"
        );
    }
}

#[test]
fn parses_and_renders_style_segment() {
    let sty = StyleFile::parse(&make_style()).expect("parse .sty");
    assert_eq!(sty.parts.len(), 1);
    assert_eq!(sty.patterns.len(), 1);
    assert_eq!(sty.parts[0].notes.len(), 1);
    assert_eq!(sty.parts[0].notes[0].music_value, 69);
    assert_eq!(sty.parts[0].valid_variation_count(), 1);
    assert_eq!(sty.patterns[0].parts.len(), 1);
    assert_eq!(sty.patterns[0].parts[0].channel(), 0);

    // Two measures of segment; the one-measure pattern must repeat.
    let mut tracks = style_track_and_command_track();
    tracks.push(tempo_track(&[(0, 120.0)]));
    let seg_bytes = segment_bytes(6144, tracks);
    let seg = SegmentFile::parse(&seg_bytes).expect("parse .sgt");
    assert_eq!(seg.style_refs().len(), 1);
    let sources = SegmentSources {
        styles: vec![&sty],
        dls: vec![],
    };
    let rendered = render_segment(&seg, &sources, &RenderOptions::default()).expect("render");
    // 6144 ticks @120bpm 4/4 = 4.0 s + tail.
    assert!(
        (rendered.duration_sec() - 5.5).abs() < 0.05,
        "dur {}",
        rendered.duration_sec()
    );
    let m1 = rms(&rendered.clip.samples, 44100, 0.1, 0.4);
    let m2 = rms(&rendered.clip.samples, 44100, 2.1, 2.4);
    assert!(m1 > 0.02, "measure 1 should sound (rms {m1})");
    assert!(
        m2 > 0.02,
        "measure 2 (pattern repeat) should sound (rms {m2})"
    );
    let f = dominant_freq(&rendered.clip.samples, 44100, 0.05, 0.45);
    assert!(
        (f - 440.0).abs() < 30.0,
        "style FIXED note 69 -> 440 Hz, got {f}"
    );
}

#[test]
fn segment_loop_region_maps_to_clip_frames() {
    // length 3072 (2 s @120), loop [768, 1536) = [0.5s, 1.0s).
    let bytes = segment_bytes_loop(
        3072,
        0,
        768,
        1536,
        vec![
            tempo_track(&[(0, 120.0)]),
            seq_track(vec![seq_item(0, 3072, 0, 0x90, 60, 100)], vec![]),
        ],
    );
    let seg = SegmentFile::parse(&bytes).unwrap();
    let rendered =
        render_segment(&seg, &SegmentSources::default(), &RenderOptions::default()).unwrap();
    assert_eq!(rendered.loop_start_frame, Some(22050));
    assert_eq!(rendered.loop_end_frame, Some(44100));
}

#[test]
fn mixer_loops_region_and_counts_passes() {
    // 8-frame clip, distinct ramp values, loop region [2,4), 2 passes.
    let clip = Arc::new(AudioClip {
        channels: 1,
        sample_rate: 8000,
        samples: (0..8).map(|i| i as f32 * 0.1).collect(),
    });
    let mut mixer = AudioMixer::new(8000);
    mixer.master_volume = 1.0;
    mixer.play_music_with_loop(clip, 1.0, Some(2), Some(2), Some(4));
    let mut out = vec![0.0f32; 3 * 2];
    // Frames: 0,1,2 | 3, wrap->2, 3 => voice ends during second buffer.
    let _ = mixer.mix_into(&mut out);
    assert!(mixer.music_position_sec() > 0.0);
    let mut out2 = vec![0.0f32; 3 * 2];
    let _ = mixer.mix_into(&mut out2);
    // After 6 audible frames (0,1,2,3,2,3) plays are exhausted.
    assert_eq!(
        mixer.active_voice_count(),
        0,
        "loop voice should be finished after 2 passes"
    );
    let mut out3 = vec![0.0f32; 4];
    let _ = mixer.mix_into(&mut out3);
    assert!(
        out3.iter().all(|s| *s == 0.0),
        "silence after loop exhaustion"
    );
}

#[test]
fn rejects_non_dmusic_and_truncated_inputs() {
    let wave = riff("WAVE", &[chunk("fmt ", &rec(16))]);
    assert!(matches!(
        SegmentFile::parse(&wave),
        Err(SoundError::InvalidDmusic(_))
    ));
    assert!(SegmentFile::parse(b"RIFF").is_err());
    assert!(StyleFile::parse(b"not a riff file at all").is_err());
    assert!(DlsFile::parse(&riff("DMSG", &[])).is_err());
    // A minimal DMSG with only a DX7-size segh still parses.
    let mut segh = rec(24);
    put_i32(&mut segh, 4, 768);
    put_u32(&mut segh, 20, 768);
    let bytes = riff("DMSG", &[chunk("segh", &segh)]);
    let seg = SegmentFile::parse(&bytes).expect("DX7 segh parses");
    assert_eq!(seg.header.disk_size, 24);
    assert_eq!(seg.header.length, 768);
    assert_eq!(seg.effective_length(), 768);
}

#[test]
fn curve_items_parse_and_render() {
    // Pitch-bend curve over a held note.
    let mut curve = rec(32);
    put_i32(&mut curve, 0, 0); // start
    put_i32(&mut curve, 4, 768); // duration
    put_u32(&mut curve, 12, 0); // pchannel
    put_i16(&mut curve, 18, -8192); // start value
    put_i16(&mut curve, 20, 8192); // end value
    put_i16(&mut curve, 22, 0); // reset value
    curve[24] = 3; // pitch bend
    curve[25] = 0; // linear
    curve[27] = 1; // reset flag
    let bytes = segment_bytes(
        1536,
        vec![
            tempo_track(&[(0, 120.0)]),
            seq_track(vec![seq_item(0, 1536, 0, 0x90, 69, 100)], vec![curve]),
        ],
    );
    let seg = SegmentFile::parse(&bytes).expect("parse .sgt");
    let curves = seg.curve_items();
    assert_eq!(curves.len(), 1);
    assert_eq!(curves[0].event_type, 3);
    assert_eq!(curves[0].start_value, -8192);
    let rendered = render_segment(&seg, &SegmentSources::default(), &RenderOptions::default())
        .expect("render");
    assert!(rms(&rendered.clip.samples, 44100, 0.1, 0.9) > 0.01);
}
