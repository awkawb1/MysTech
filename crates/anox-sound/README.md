# anox-sound — Anachronox audio decoders, DirectMusic renderer, and live mixer

Decoders and a live software mixer for Anachronox (2001, Ion Storm) audio: Magpie `.lip` lip-sync
tracks, `.scn` voiced-dialogue descriptors, PCM `.wav`, MPEG `.mp3`, and native Microsoft
DirectMusic `.sgt`/`.sty`/`.dls` parsing plus offline rendering. Coverage spans retail `SOUND.dat`
plus the loose `MUSIC/` and `SOUND/` trees beside it: 682 `.lip`, 943 `.scn`, 1,935 `.wav` (1,932
in `SOUND.dat` + 3 loose), and 1,106 `.mp3` (2 in `SOUND.dat` + 111 in `MUSIC/` + 993 in `SOUND/`).
DirectMusic is the exception: the GOG retail install ships zero `.sgt`/`.sty`/`.dls` payloads
(music was pre-rendered to MP3), so those parsers are validated against spec-built synthetic fixtures.

Part of the [MysTech](../../README.md) workspace. This crate takes raw bytes (`&[u8]`) rather than
depending on `anox-adat` directly — callers extract entries from `SOUND.dat` themselves and pass
them to the `parse` functions below.

## Status

Validated against the full retail corpus: all 682 `.lip` files (71,658 keyframes), all 943 `.scn`
files, all 1,932 `.wav` files in `SOUND.dat` (the `.lip`/`.scn`/`.wav` parsers together cover
3,557 / 3,570 `SOUND.dat` entries), and all 1,106 `.mp3` files across `SOUND.dat`, `MUSIC/`, and
`SOUND/`. Re-run the full-corpus check any time with:

```sh
cargo run --release --example validate -p anox-sound -- /path/to/anoxdata/SOUND.dat
```

The example also accepts an `anoxdata/` directory and scans sibling loose `MUSIC/`/`SOUND/` files (incl. smoke-rendering DirectMusic segments) in the same run.

## Formats

Authoritative layouts are the module docs in `src/lib.rs`, plus `dmusic`/`dmusic_render` in
`src/dmusic.rs` and `src/dmusic_render.rs`. Summary:

### `.lip` — Magpie Pro lip-sync tracks (`LipTrack`)

Pure-ASCII CSV at a fixed 30 FPS (`DEFAULT_LIP_FPS`), mapping frames to mouth visemes (`<none>`,
`closed`, `A`–`I`) by step-hold lookup. Handles all three retail headers — `Frame#,Mouth` (608
files), `Frame#,mouth` (72), and 3-column `Frame#,eyes,Mouth` (2, including sparse `sockg.lip`).
Visemes map 1-to-1 onto `.ctc` morph targets (`1_Mouth_A`..`1_Mouth_I`, `1_MouthClosed`) via
`Viseme::ctc_morph_name`.

### `.scn` — voiced-dialogue descriptors (`SoundScene`)

Pure-ASCII `key=value` files pairing a clip with its lip-sync tracks: `soundfile=` in all 943
files, `actor1=` in 691, `actor2=` in exactly one (`dialog\boots\sock.scn`, referencing both
`sockb` and `sockg`). Dialogue descriptors, not soundscapes.

### `.wav` — PCM sound effects and voices (`WavAudio`)

Standard uncompressed RIFF/WAVE (`format_tag == 1`): 8-bit or 16-bit, mono or stereo, at
11025/22050/44100 Hz in `SOUND.dat` (1,790 of the 1,932 there are mono 22050 Hz 16-bit). Decodes
to interleaved `samples_i16()`, or normalized `samples_f32()` in `-1.0..=1.0` (8-bit is unsigned,
centered at 128).

### `.mp3` — pre-rendered music and voices (`Mp3Audio`)

MPEG Layer III decoded with pure-Rust `symphonia` into interleaved normalized `f32` samples.
`WavAudio` and `Mp3Audio` both convert into the unified `AudioClip` (`AudioClip::from_wav` /
`AudioClip::from_mp3`) the mixer plays, regardless of source sample rate or channel count.

### DirectMusic — `.sgt` / `.sty` / `.dls` (`dmusic`, `dmusic_render`)

Native parsers for segment files (`SegmentFile`, RIFF `DMSG` with `segh` headers and `DMTK`
tracks: sequence, tempo, command, chord, style-ref, segment-trigger, band, marker/mute/SysEx/
time-signature/wave), style files (`StyleFile`, parts/patterns/bands), and downloadable-sounds
banks (`DlsFile`, key/velocity regions, articulations, `wsmp` loops, wave pool decoded to mono
`f32` incl. MS-ADPCM). Layouts come from Microsoft's `dmusicf.h`, cross-checked against Wine's
`dmime`/`dmusic` loaders.

`dmusic_render::render_segment` expands a segment plus pooled styles/banks into a mixer-ready
`AudioClip`: 768-PPQ ticks at the tempo map (120 BPM default), sequence MIDI and stepped curve
automation, a style conductor (groove/embellishment pattern selection, variation filtering,
chord/scale transposition), and DLS sample voices — or a GM oscillator fallback when no bank
matches. The result carries the segment's loop region in clip frames. Not rendered (parsed and
retained): motif expansion, SysEx, lyric/script and wave tracks, audio-path effects, chordmaps.

## Usage

```rust
use std::sync::Arc;
use anox_sound::{AudioClip, AudioMixer, LipTrack, Mp3Audio, WavAudio};

# fn example(lip_bytes: &[u8], wav_bytes: &[u8], mp3_bytes: &[u8])
#     -> Result<(), anox_sound::SoundError> {
let track = LipTrack::parse(lip_bytes)?;
let viseme = track.viseme_at_time(0.5);
println!("{:?} -> {:?}", viseme, viseme.ctc_morph_name());
let wav_clip = AudioClip::from_wav(&WavAudio::parse(wav_bytes)?);
let mp3_clip = AudioClip::from_mp3(Mp3Audio::parse(mp3_bytes)?);
let mut mixer = AudioMixer::new(anox_sound::MIXER_SAMPLE_RATE);
mixer.play_music(Arc::new(mp3_clip), 0.85, true);
mixer.play_sfx(Arc::new(wav_clip), 1.0, 0.0);
let mut out = vec![0.0f32; 1024 * 2]; // interleaved stereo
let meters = mixer.mix_into(&mut out);
println!("peak L/R: {} {}", meters.peak_l, meters.peak_r);
# Ok(())
# }
```

Rendered DirectMusic segments play through the same mixer, looping their header loop region:

```rust
use std::sync::Arc;
use anox_sound::{render_segment, AudioMixer, RenderOptions, SegmentSources};

# fn example(segment: &anox_sound::SegmentFile, style: &anox_sound::StyleFile,
#            bank: &anox_sound::DlsFile) -> Result<(), anox_sound::SoundError> {
let sources = SegmentSources { styles: vec![style], dls: vec![bank] };
let rendered = render_segment(segment, &sources, &RenderOptions::default())?;
let mut mixer = AudioMixer::default();
mixer.play_music_with_loop(Arc::new(rendered.clip), 0.85, None,
    rendered.loop_start_frame, rendered.loop_end_frame);
# Ok(())
# }
```

`AudioOutput::start(enable_device)` runs a background thread streaming 44.1 kHz stereo s16 PCM to
`pw-cat`, `pacat`, or `aplay` when reachable (silent software mixing otherwise); use
`output.mixer()` and `output.meters()` for the shared mixer and live meters.

## API

| Item | Description |
| --- | --- |
| `LipTrack::parse(bytes)` / `parse_str(text)` | Parse a Magpie `.lip` CSV (both header variants, sparse frames OK). |
| `LipTrack::viseme_at_frame(frame)` / `viseme_at_time(sec)` | Step-hold viseme lookup by frame or by second at the track's fps. |
| `Viseme::parse(s)` / `ctc_morph_name()` | Parse a viseme token; map to the `.ctc` morph name (`None` for `<none>`). |
| `SoundScene::parse(bytes)` / `parse_str(text)` | Parse a `.scn` descriptor (`soundfile` required). |
| `SoundScene::actor_lip_archive_paths()` | Actor `(number, stem)` pairs as backslash `SOUND.dat` `.lip` paths. |
| `WavAudio::parse(bytes)` | Parse PCM RIFF/WAVE; `samples_i16()` / `samples_f32()`, `frame_count()`, `duration_sec()`. |
| `Mp3Audio::parse(bytes)` | Decode MP3 to interleaved `f32` via `symphonia`; `frame_count()`, `duration_sec()`. |
| `AudioClip::from_wav(&wav)` / `from_mp3(mp3)` | Unified `f32` clip; `sample_stereo_at(pos)` linearly interpolates a stereo pair. |
| `AudioMixer::new(sample_rate)` / `default()` | 44.1 kHz stereo mixer (`MIXER_SAMPLE_RATE`) with one music voice plus concurrent SFX, pan, soft limiting. |
| `AudioMixer::play_music(clip, volume, looping)` / `play_music_n_times(clip, volume, count)` | Start/replace the music voice: whole-clip loop, one play, or a finite play count. |
| `AudioMixer::play_music_with_loop(clip, volume, plays, loop_start, loop_end)` | Loop a `[loop_start_frame, loop_end_frame)` region (DirectMusic semantics) for `plays` passes (`None` = forever). |
| `AudioMixer::play_sfx(clip, volume, pan)` / `play_named_sfx(...)` / `stop_sfx_named(name)` | One-shot or named looping SFX voices, stoppable by name. |
| `AudioMixer::mix_into(out_stereo)` | Mix interleaved stereo frames in place; returns `MixMeters` (peak/RMS, 16 Goertzel bands, 64-point waveform). |
| `AudioOutput::start(enable_device)` | Background streaming thread; `mixer()`, `meters()`, `backend_name()`. |
| `dmusic::SegmentFile::parse(bytes)` / `StyleFile::parse` / `DlsFile::parse` | Parse DirectMusic `.sgt` / `.sty` / `.dls` (also re-exported at the crate root). |
| `render_segment(&segment, &sources, &options)` | Render a segment (+ `SegmentSources` styles/banks) to `RenderedSegment { clip, loop_start_frame, loop_end_frame, .. }`. |
| `SoundError` | `InvalidUtf8`, `MalformedLine`, `MissingField`, `InvalidWav`, `UnsupportedWavFormat`, `InvalidMp3`, `InvalidDmusic`. |

## Tests

```sh
cargo test -p anox-sound
```

`tests/sound_test.rs` covers `.lip`/`.scn`/`.wav` parsing and mixer behavior using small real retail
fixtures under `tests/fixtures/` (gitignored — never committed). `tests/dmusic_test.rs` hand-builds
synthetic RIFF fixtures mirroring `dmusicf.h` record sizes exactly, since GOG ships no DirectMusic payloads.

## Dependencies

- `symphonia` (0.5, `default-features = false`, feature `mp3`) — pure-Rust MP3 decoding for
  `Mp3Audio`. Nothing else at runtime. `anox-adat` is a dev-dependency only (the validate
  example opens `SOUND.dat` through it).

## See also

- `src/lib.rs` — authoritative module docs for the `.lip`/`.scn`/`.wav`/`.mp3` layouts, mixer,
  and output thread; `src/dmusic.rs` / `src/dmusic_render.rs` for DirectMusic layouts/rendering.
- Top-level [README.md](../../README.md) — workspace overview and the full crate map.
