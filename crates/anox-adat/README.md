# anox-adat — Anachronox `ADAT` archive reader

Reader for the proprietary `.dat` archive container used by
**Anachronox** (2001, Ion Storm) — the container every other format in
this project lives inside (`MAPS.dat`, `MODELS.dat`, `SOUND.dat`, …).
These are *not* id Tech 2 `.pak` files. No public specification exists;
the layout below was reverse-engineered from the retail files and
round-tripped against the complete retail dataset.

Part of the [MysTech](../../README.md) workspace, which reimplements
the Anachronox engine in Rust. This crate is the foundation of the
dependency chain: every format crate downstream receives raw bytes
extracted through `AdatArchive::extract`.

## Status

Validated against **all 18,645 entries across all 10 retail archives**
(BATTLE, GAMEFLOW, GRAPHICS, MAPS, MODELS, OBJECTS, PARTICLES,
SCRIPTS, SOUND, TEXTURES) with zero extraction failures. The
directory `checksum` field is decoded as a filename hash and matches
18,645 / 18,645 entries. Re-run the full-corpus check any time with:

```sh
cargo run --release --example validate -p anox-adat -- /path/to/anoxdata
```

## Format layout

```text
[0..16)   Header
            0..4   magic: b"ADAT"
            4..8   u32 LE  dir_offset    - absolute offset of the directory table
            8..12  u32 LE  dir_size      - byte length of the directory table
            12..16 u32 LE  version       - always observed as 9

[16..dir_offset)                  Data region
            Each entry's bytes back-to-back, in directory-offset order.
            No padding, no per-entry header.

[dir_offset..dir_offset+dir_size) Directory table (last thing in the file)
            dir_size / 144 fixed-size 144-byte records.
```

Each 144-byte directory record:

```text
0..128    name: NUL-terminated ASCII, NUL-padded. Backslash-separated
          relative path, e.g. `hive\hive1\hive1.bed`.
128..132  u32 LE  offset             - absolute file offset of the entry
132..136  u32 LE  decompressed_size  - size after inflation
136..140  u32 LE  compressed_size    - size of the zlib stream in the file
140..144  u32 LE  checksum           - filename hash (see below)
```

Entry data is raw zlib (RFC 1950) — **except** when `compressed_size`
is `0`, which means the entry is stored uncompressed (observed on
already-compressed payloads such as `.png` textures): read
`decompressed_size` bytes directly with no inflation. This case
accounts for 1,252 retail entries and is easy to miss.

### The `checksum` field is a filename hash

Record bytes `140..144` are not a payload checksum. They hold a 32-bit
case-insensitive, path-separator-ignoring filename hash
(`anox_adat::name_hash`): uppercase ASCII, skip `\`/`/`, then
wrapping-add each byte left-shifted by `(4·k) mod 32` bits (plain
shift, not rotate). Because high shifts truncate, the retail corpus
contains 14 natural within-archive collisions (e.g.
`bugaboo\balien0.pcx` and `bugaboo\ralien0.pcx` both hash to
`0xa5890056`). Retail v1.02's `anoxaux.dll` ignores the stored field
on mount and re-hashes internally.

## Usage

```rust
use anox_adat::AdatArchive;

let mut archive = AdatArchive::open("anoxdata/MODELS.dat")?;

for entry in archive.entries() {
    println!(
        "{} ({} -> {} bytes)",
        entry.name, entry.compressed_size, entry.decompressed_size
    );
}

// Extract by the stored (backslash-separated) entry name.
let bytes = archive.extract("entity.dat")?;
let model_bytes = archive.extract("objects\\health_box.md2")?;
# Ok::<(), anox_adat::AdatError>(())
```

## API

| Item | Description |
| --- | --- |
| `AdatArchive::open(path)` | Parse the header + directory table up front. |
| `AdatArchive::entries()` | All `AdatEntry { name, offset, decompressed_size, compressed_size, checksum }` in directory order. |
| `AdatArchive::extract(name)` | Seek, inflate (or raw-read when stored), and size-check one entry. Exact-name lookup. |
| `name_hash(name)` | The 32-bit filename hash stored in each record's `checksum` field. |
| `AdatError` | `BadMagic`, `TruncatedDirectory`, `EntryNotFound`, `SizeMismatch`, `Io`. |

Note `extract` takes `&mut self` (it seeks the shared file handle) and
matches names exactly as stored — callers typically normalize
separator/case themselves when resolving loose references.

## Tests

```sh
cargo test -p anox-adat
```

Unit/integration tests live in `tests/adat_test.rs` with a handful of
small real retail files under `tests/fixtures/` (gitignored — retail
assets are never committed). The full-corpus regression check is
`examples/validate.rs` (usage above).

## Dependencies

- `flate2` (pure-Rust backend) for zlib inflation. Nothing else.

## See also

- [`src/lib.rs`](src/lib.rs) — the authoritative module documentation
  for this format, including the full binary layout and the hash
  derivation.
- Top-level [`README.md`](../../README.md) — workspace overview and
  the full crate map.
