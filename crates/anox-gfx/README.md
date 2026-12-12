# anox-gfx — Anachronox 2D UI, font, and sprite decoders

Decoders for Anachronox's 2D formats across `GRAPHICS.dat`, `GAMEFLOW.dat`, and `SPRITES.dat`: ZSoft `.pcx` images for bitmap
fonts, icons, menus, minigame graphics, keynotes, and portraits, plus id Tech 2 `IDS2` `.sp2` animated
sprite sheets and a UV helper for Quake II-style 16x16 bitmap font sheets.

This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat` directly, and has zero
external dependencies. Callers extract entry bytes from an archive first, then hand them to
`PcxImage::parse` or `Sp2Sprite::parse`.

Part of the [MysTech](../../README.md) workspace, which reimplements the Anachronox engine in Rust.

## Status

Validated against **all 828 retail `.pcx` files** (291 in `GRAPHICS.dat`, 537 in `GAMEFLOW.dat`) and
**all 5 retail `.sp2` files** in `GRAPHICS.dat`: 807 palettized `.pcx` and 21 planar RGB `.pcx`.
Re-run the full-corpus check (which also checks each `.sp2` frame reference against `SPRITES.dat`)
with:

```sh
cargo run --release --example validate -p anox-gfx -- /path/to/anoxdata
```

## Format

The module documentation in `src/lib.rs` is authoritative; this section is a summary.

### `.pcx` (ZSoft PCX v5, RLE)

Standard 128-byte header (`manufacturer = 0x0A`, `version = 5`, `encoding = 1` RLE,
`bits_per_pixel = 8`) in two exact pixel layouts:

- **807 files**: 8-bit palettized (`num_planes == 1`) with a trailing 769-byte VGA palette
  (`0x0C` sentinel byte, then 256 x `[R, G, B]`).
- **21 files**: 24-bit planar truecolor (`num_planes == 3`, no trailing palette); each row
  stores `bytes_per_line` bytes of R, then G, then B, including even-aligned padding when
  `width` is odd (e.g. `width = 291`, `bytes_per_line = 292` in `fonts\bigfont1.pcx`).

Font/icon sheets commonly use palette index `255` as a transparent color key (the Quake II
`conchars.pcx` convention): use `to_rgba8_color_key(255)`. 24-bit RGB images stay opaque.

### `.sp2` (id Tech 2 `IDS2` v2)

```text
0..4   magic: b"IDS2"
4..8   u32 LE  version     (always 2)
8..12  u32 LE  num_frames
12..   num_frames x 80-byte frame records:
         0..4   i32 LE width
         4..8   i32 LE height
         8..12  i32 LE origin_x
         12..16 i32 LE origin_y
         16..80 name: NUL-terminated ASCII path (64 bytes, e.g. "sprites/ex1.tga")
```

The 5 retail files (`+3ex1.sp2`, `ass.sp2`, `bb1.sp2`, `ex1.sp2`, `smiley.sp2` in
`GRAPHICS.dat :: sprites\*.sp2`) reference `.tga` frames in `SPRITES.dat` and `GRAPHICS.dat`.
Every retail `.sp2` has one extra all-zero 80-byte trailing padding record (length
`12 + (num_frames + 1) * 80`) from the classic C `dsprframe_t frames[1]` off-by-one;
`Sp2Sprite::has_trailing_padding` reports its presence.

### `FontGrid`

UV helper for 16x16 ASCII bitmap font sheets (e.g. `fonts\anox12new.pcx`):
`FontGrid::default()` is 16x16 and `glyph_uv(ch, inset_uv)` returns `[u0, v0, u1, v1]`
for one character, inset to prevent linear-filtering bleed from neighbouring cells.

## Usage

Bytes are extracted from an archive by the caller first:

```rust
use anox_gfx::{FontGrid, PcxImage, Sp2Sprite};

let image = PcxImage::parse(&pcx_bytes)?;
let rgba = image.to_rgba8_color_key(255);
println!("{}x{} -> {} RGBA bytes", image.width, image.height, rgba.len());

let sprite = Sp2Sprite::parse(&sp2_bytes)?;
println!("{} frames, trailing padding: {}", sprite.frames.len(), sprite.has_trailing_padding);
for frame in &sprite.frames {
    println!("{} {}x{} at ({}, {})", frame.sprites_archive_name(), frame.width, frame.height, frame.origin_x, frame.origin_y);
}

let [u0, v0, u1, v1] = FontGrid::default().glyph_uv('A', 0.0);
```

## API

| Item | Description |
| --- | --- |
| `PcxImage::parse(bytes)` | Decode a ZSoft PCX v5 RLE image (8-bit palettized or 24-bit planar RGB). |
| `PcxImage::to_rgba8()` | Convert to opaque RGBA8 (`width * height * 4` bytes). |
| `PcxImage::to_rgba8_color_key(transparent_index)` | RGBA8 with one palette index fully transparent; 24-bit RGB stays opaque. |
| `PcxPixels` | Decoded storage: `Indexed { indices, palette }` or `Rgb(Vec<u8>)`. |
| `Sp2Sprite::parse(bytes)` | Parse an `IDS2` v2 `.sp2` sheet into `version`, `frames`, `has_trailing_padding`. |
| `Sp2Frame::sprites_archive_name()` | Strip a leading `sprites/` (or `sprites\`, either case) prefix from the frame path. |
| `FontGrid::default()` / `glyph_uv(ch, inset_uv)` | 16x16 font grid; `[u0, v0, u1, v1]` UVs for one character. |
| `GfxError` | `Truncated`, `InvalidHeader`, `UnsupportedFormat { encoding, bits_per_pixel, num_planes }`, `MissingPalette`. |

## Tests

```sh
cargo test -p anox-gfx
```

Tests live in `tests/gfx_test.rs`: synthetic 8-bit palettized (with `bytes_per_line` padding
and an RLE run) and 24-bit planar PCX decoding, color-key conversion, `.sp2` parsing with
trailing padding, and `FontGrid` UVs. A retail-fixture test also parses `anox12new.pcx`,
`bigfont1.pcx`, and `ex1.sp2` when present under `tests/fixtures/` (gitignored — retail
assets are never committed). Full-corpus check: `examples/validate.rs` (above).

## Dependencies

None at runtime — zero external dependencies. `Cargo.toml` lists only the dev-dependency
`anox-adat` (local path `../anox-adat`), used by `examples/validate.rs` to open the
retail archives.

## See also

- `src/lib.rs` — authoritative module documentation for the `.pcx` and `.sp2` layouts.
- Top-level [README.md](../../README.md) — workspace overview and the full crate map.
