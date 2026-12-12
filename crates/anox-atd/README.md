# anox-atd — Anachronox `.atd` procedural-texture parser

Parser for the plaintext `.atd` format used by **Anachronox** (2001,
Ion Storm) to describe procedurally-generated textures: animated sprite
sheets, cross-fade blends, and static noise. Files live across four
retail archives — `MODELS.dat`, `TEXTURES.dat`, `GAMEFLOW.dat`, and
`GRAPHICS.dat` — extracted as bytes through `anox-adat` before parsing.

Part of the [MysTech](../../README.md) workspace, which reimplements
the Anachronox engine in Rust. This crate only parses the text
definitions; downstream crates (such as `anox-render`) evaluate them
into images.

## Status

Validated against **all 195 retail `.atd` files**: 88 in `MODELS.dat`,
53 in `TEXTURES.dat`, 44 in `GAMEFLOW.dat`, and 10 in `GRAPHICS.dat`,
with every file parsing cleanly. The grammar was transcribed from
`boots\boots1.atd`, a real file that is itself the authors' own format
documentation, then confirmed against the full corpus, with all three
observed `type` values present: `animation`, `whitenoise`, `interform`.
Re-run the full-corpus check with:

```sh
cargo run --release --example validate -p anox-atd -- /path/to/anoxdata
cargo run --release --example validate -p anox-atd -- /path/to/anoxdata/MODELS.dat
```

The second form validates a single `.dat`; the first scans every `.dat`
in a directory and reports distinct `type` values and section names.

## Format

The full grammar is documented in [`src/lib.rs`](src/lib.rs), which is
the authoritative specification. In brief:

- The first non-empty line must be exactly `ATD1`.
- Blank lines are ignored anywhere. Whole-line comments start with `#`
  or `//` (`//` appears in `GAMEFLOW.dat :: hivegame\shot\hiveshot.atd`).
- Every other line is a property, `key = value`, or a section marker
  starting with `!`. Whitespace around `=` is optional/variable. No
  value is ever quoted; values are plain trimmed strings (paths may
  contain `/`, `.`, `-`, etc.).
- Properties before the first section marker collect, in file order,
  into top-level `properties`. A marker (only `!bitmap` and `!frame`
  were observed) starts a new section; following `key = value` lines
  belong to it until the next marker or end of file.

The three confirmed `type` values use properties as follows:

- `whitenoise`: just `width` and `height` (both power-of-two output
  dimensions). No sections.
- `interform`: cross-fade between two parent 8-bit images — `width`,
  `height`, `mother`/`father` (paths to 8-bit PNGs),
  `mother_move`/`father_move` (e.g. `scroll`), `mother_vx`/`mother_vy`/
  `father_vx`/`father_vy` (float velocities), less often
  `mother_strength`/`father_strength`/`mother_speed`/`father_speed`/
  `mother_rate`/`father_rate`, plus `palette` (a truecolor PNG),
  `colortype`, and `bilinear`. No sections.
- `animation`: a flipbook — top-level `colortype`, `width`, `height`,
  and `bilinear`, then `!bitmap` sections (each one `file = <path>`,
  referenced by 0-based position among `!bitmap` sections, not by an
  index field) and `!frame` sections with `bitmap = <N>`, `next = <N>`
  (can loop back to 0), `wait = <seconds>`, optionally integer `x`/`y`.

The parser does not special-case `type` or hardcode per-type key sets:
properties and section fields are plain ordered `(key, value)` string
lists, so unseen keys still parse instead of erroring.

One `animation` convention is not visible from the grammar alone: when
frame 0 has `wait < 0`, downstream texture evaluation (e.g.
`anox-render`'s `evaluate_atd_texture`) chains the consecutive following
overlay sub-patch frames — blitting each at its `x`/`y` offset onto the
base canvas — until the first frame with `wait >= 0`. This crate itself
performs no compositing; it preserves the string values for its caller.

## Usage

```rust
use anox_atd::AtdFile;

let text = std::fs::read_to_string("boots1.atd")?;
let atd = AtdFile::parse(&text).unwrap();

match atd.get("type") {
    Some("animation") => {
        let bitmaps: Vec<_> = atd.sections_named("bitmap").collect();
        println!("first bitmap: {:?}", bitmaps[0].get("file"));
    }
    Some(kind) => println!("static type: {kind}"),
    None => println!("no type property"),
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

## API

| Item | Description |
| --- | --- |
| `AtdFile::parse(text)` | Parse `.atd` text; `BadMagic` if the first non-empty line is not `ATD1`. |
| `AtdFile { properties, sections }` | Top-level `(key, value)` pairs in file order, plus all `!section` blocks. |
| `AtdFile::get(key)` | First matching top-level property value. |
| `AtdFile::sections_named(name)` | Iterator over sections with that marker name, in file order. |
| `AtdSection { name, fields }` | One `!bitmap`/`!frame` block (marker name without `!`) and its fields. |
| `AtdSection::get(key)` | First matching field value (case-sensitive). |
| `AtdError` | `BadMagic`, `MalformedLine(String)` for a line without `=`. |

## Tests

```sh
cargo test -p anox-atd
```

Tests live in `tests/atd_test.rs`, one per `type` plus a `//`-comment
case, reading small real retail files from `tests/fixtures/`
(`boots1.atd`, `camsheet.atd`, `anoxlogo_not.atd`). Those fixtures are
gitignored — retail assets are never committed. The full-corpus
regression check is `examples/validate.rs` (usage above).

## Dependencies

None at runtime. Only dev-dependency: `anox-adat` (`../anox-adat`), used
by the `validate` example to extract entries.

## See also

- [`src/lib.rs`](src/lib.rs) — the authoritative module documentation
  for this format, including the confirmed per-type property surface.
- Top-level [`README.md`](../../README.md) — workspace overview and
  the full crate map.
