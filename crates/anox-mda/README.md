# anox-mda — Anachronox `.mda` model-attachment/skin-profile parser

Parser for Anachronox's `.mda` format: a small nested-block scripting
language layered on top of an `.md2` base model, found inside
`MODELS.dat`. Files define a base model and head-attachment data
(`basemodel`/`headtri`), alternate skin profiles as a tree of
`profile { skin { pass { ... } } }` blocks (in the spirit of Quake
III `.shader` scripts), and — in just over a third of files — armored
binary blobs carrying animation, skeleton, and facial-morph data for
close-up dialogue rendering.

Part of the [MysTech](../../README.md) workspace, which
reimplements the Anachronox engine in Rust. Callers extract raw bytes
from `MODELS.dat` (e.g. via `anox-adat`) and hand the text to
`MdaFile::parse`.

## Status

Grammar confirmed by reading every one of the **138 real `.mda`
files** in the retail `MODELS.dat`. All three production binary
payloads decode cleanly across the full corpus: **53/53 `$ANIP`**,
**50/50 `$BONE`**, and **49/49 `$MRPH`** blobs (152 of 153 blobs; the
one `$TEST` dev/test blob in `boots\boots.mda` contains a single
out-of-alphabet character and is reported as an error, not silently
mis-decoded). Re-run the full-corpus check any time with:

```sh
cargo run --release --example validate -p anox-mda -- /path/to/anoxdata/MODELS.dat
```

## Format

The full specification is the module documentation in
`src/lib.rs` — this section is only a summary.

Plaintext grammar highlights:

- First non-empty line must be exactly `MDA1`; `#` starts a line
  comment; blank lines are ignored. Arguments are tokenized with
  `"..."`-aware whitespace splitting (quotes stripped, backslash is
  a literal path separator, not an escape).
- `key value` and `key=value` are both accepted (the `=` form is
  observed only on `basemodel=models/boots/boots.md2`). A keyword
  followed by a `{` line opens a block closed by a matching `}` line.
- `basemodel <path>` is present in 137/138 files and names the base
  `.md2`; `headtri <a> <b> <c>` is present in 52/138 files. As
  confirmed by the `$BONE` payload below, `headtri` holds three
  **triangle indices** into the `.md2` mesh (not vertex indices),
  whose centers define the per-frame `HEAD` coordinate frame.
- `profile [NAME] { ... }` holds optional `evaluate "<expr>"`
  conditions and one or more `skin { ... }` blocks, each holding
  `pass { ... }` blocks of flat directives (`map`, `blendmode`,
  `cull`, `alphafunc`, `rgbgen`, `depthfunc`, `depthwrite`, `uvgen`,
  `uvmod scroll`, `sort`, …). The parser captures every statement
  generically, so unrecognized directives still parse.

Binary blobs appear as a `$MARKER:AAAAAAAA:BBBBBBBB:CCCCCCCC` header
line followed by `&`-prefixed armor lines, in 54/138 files. The
armor uses a 64-symbol alphabet — digits, then uppercase, then
lowercase, then `.` and `/` (plain base64 with digits moved to the
front) — decoding 4 characters to 3 bytes, uncompressed.
`BBBBBBBB` (`encoded_len`) is the exact decoded length, and
`AAAAAAAA` (`field_a`) is the exact unpadded payload length to trim
the armor buffer to; `CCCCCCCC` is likely a checksum whose algorithm
is unconfirmed. All decoded payloads share an 8-byte
`[checksum: u32, md2_stamp: u32]` prefix:

- `$ANIP` (`AnipBlob`, 53/53): named animation-sequence table into
  the `.md2` frame array — a count followed by 20-byte records
  `[name: [u8; 8], variant: [u8; 4], start_frame: u32, frame_count: u32]`.
- `$BONE` (`BoneBlob`, 50/50): per-`.md2`-frame 4×4 row-vector
  `HEAD` coordinate frame (64 bytes/frame) derived from the three
  `headtri` triangle centers; row 3 is their centroid.
- `$MRPH` (`MorphBlob`, 49/49): per-vertex facial/lip-sync morph
  deltas in `HEAD`-bone local space (typically 19 targets: rest,
  `mp01`–`mp09` mouth shapes, `ex01`–`ex08` expressions), each a
  list of 16-byte `[vertex_index: u32, delta_local: [f32; 3]]` records.

## Usage

```rust
use anox_mda::MdaFile;

let text = String::from_utf8_lossy(&bytes);
let mda = MdaFile::parse(&text).unwrap();

println!("base model: {:?}", mda.basemodel);
println!("head triangles: {:?}", mda.headtri);
println!("{} statements, {} encoded blobs", mda.statements.len(), mda.encoded_blobs.len());

if let Some(anip) = mda.decode_anip().unwrap() {
    for seq in &anip.sequences {
        println!("{} (variant {}): frames {}..{}", seq.name, seq.variant, seq.start_frame, seq.start_frame + seq.frame_count);
    }
}

// Apply a named $MRPH morph to one .md2 frame's vertex positions,
// using $BONE's HEAD frame for that frame. Returns vertices displaced.
let displaced = mda.apply_morph(0, "mp08", 1.0, &mut vertices).unwrap();
```

`bytes` and `vertices` come from the caller: the extracted `.mda`
entry, and one `.md2` frame's positions (`&mut [[f32; 3]]`).

## API

| Item | Description |
| --- | --- |
| `MdaFile::parse(text)` | Parse `.mda` text into `basemodel`, `headtri`, generic `statements`, and `encoded_blobs`. |
| `MdaFile::decode_anip()` / `decode_bone()` / `decode_morph()` | Decode the `$ANIP` / `$BONE` / `$MRPH` blob, if present. |
| `MdaFile::apply_morph(frame, tag, weight, vertices)` | Displace `.md2` vertices by a named morph via `$BONE`; returns the count displaced. |
| `Statement` | One generic statement: `name`, raw string `args`, nested `body`. |
| `EncodedBlob::decode()` / `decode_payload()` | Armor-decode a blob, untrimmed or trimmed to `field_a`. |
| `AnipBlob` / `AnipSequence` | Decoded `$ANIP` payload and its 20-byte sequence records. |
| `BoneBlob` / `BoneFrame` | Decoded `$BONE` payload; per-frame `HEAD` frames with `origin()` and `transform_delta()`. |
| `MorphBlob` / `MorphTarget` / `MorphDelta` | Decoded `$MRPH` payload; `MorphBlob::target(tag)` finds a target case-insensitively. |
| `MdaError`, `ArmorError`, `BlobParseError` | Parse, armor-decode, and structured-blob error types. |

## Tests

```sh
cargo test -p anox-mda
```

Tests live in `tests/mda_test.rs` with a handful of small real retail
files under `tests/fixtures/` (gitignored — retail assets are never
committed). The full-corpus regression check is
`examples/validate.rs` (usage above).

## Dependencies

None at runtime. `anox-adat` is a dev-dependency only (used by the
`validate` example to read a live `MODELS.dat`).

## See also

- `src/lib.rs` — the authoritative module documentation for this
  format: the full grammar, the armor encoding, and the decoded
  `$ANIP`/`$BONE`/`$MRPH` layouts.
- Top-level [README.md](../../README.md) — workspace overview and the full crate map.
