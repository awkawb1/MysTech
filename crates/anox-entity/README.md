# anox-entity — Anachronox `entity.dat` classname-to-model table

Parser for Anachronox's master entity-definition table: `entity.dat`
inside `MODELS.dat`. It maps every BSP entity `classname` (e.g.
`ob_zgun1`, `npc_zordo`, `character_boots`) to its model asset path
(`.md2`, `.mda` with an optional `!<PROFILE>` suffix, `.ctc`, or
`.sp2`), default 3D scale, bounding box, shadow mode, movement
speeds, and scripting metadata. This is distinct from the RPG object
database in `OBJECTS.dat` (`.gdb` files, handled by `anox-gdb`).

Part of the [MysTech](../../README.md) workspace, which reimplements
the Anachronox engine in Rust. This crate takes raw bytes (`&[u8]`)
rather than depending on `anox-adat` — callers extract `entity.dat`
from `MODELS.dat` and hand the bytes to `EntityTable::parse`.

## Status

The module docs describe retail `entity.dat` as 307,546 bytes with
2,089 unique entity entries, and the format as confirmed against all
2,090 real rows in retail `MODELS.dat`. Re-run the check with:

```sh
cargo run --release --example validate -p anox-entity -- /path/to/anoxdata/MODELS.dat
```

The validate example extracts `entity.dat`, parses it, and reports
how many `archive_model_path()` values are present in `MODELS.dat`
versus absent/external.

## Format

Plaintext, CRLF-terminated, pipe-delimited (`|`) lines. Blank lines,
`//...` comments, and `;...` comments (including the mandatory
`; End of File.` sentinel) are ignored. Input is decoded lossily
(`String::from_utf8_lossy`): retail data contains two non-UTF-8
Windows-1252 `0xE6` (`æ`) bytes in descriptions (`Hephæstus`, lines
1168–1169), so strict UTF-8 is not required.

Standard 24-field records, in order: `0 classname`, `1 model_path`
(e.g. `models/objects/zgun1.md2` or `models/newface/hma/hma.mda!HMII`),
`2..4 scale_x/y/z` (f32), `5 entity_type` (e.g. `general`, `char`,
`playerchar`, `pickup`, `noclip`), `6..8 box_xmin/y/z` and
`9..11 box_xmax/y/z` (f32 bounding box), `12 shadow` (`noshadow`,
`shadow`, or `lightning`), `13 solid_flag` (optional integer),
`14 walk_speed` / `15 run_speed` (f32), then the optional fields
`16 speed`, `17 lighting`, `18 blending`, `19 target_sequence`
(e.g. `5001:1`), `20 misc_value`, `21 no_mip`, `22 spawn_sequence`
(APE sequence or `none`), and `23 description`.

Record variants in retail data:

- 2,047 / 2,090 rows: standard 24 fields.
- 42 rows: 20 fields, omitting `blending`, `target_sequence`,
  `misc_value`, and `no_mip`; `speed`, `lighting`, `spawn_sequence`,
  and `description` are at indices 16..20.
- 1 row (`ob_bindel`, line 1954): 18 fields, omitting fields 16..21;
  `spawn_sequence` and `description` are at indices 16..18.

Other quirks: one row (`dettagoon_flash`) leaves `solid_flag` empty
(parsed as `None`), one row uses a trailing `F` on `box_zmax` (e.g.
`128F`; a trailing `f`/`F` is stripped before float parsing), and
empty optional fields become `None`. Records with fewer than 18
fields are rejected (`EntityError::TooFewFields`).

[`src/lib.rs`](src/lib.rs) is the authoritative module documentation
for this format, including the full field list above.

## Usage

```rust
use anox_entity::EntityTable;

// `bytes` is `entity.dat` extracted from `MODELS.dat` by the caller.
let table = EntityTable::parse(&bytes).expect("parse entity.dat");

let def = table.get("npc_zordo").expect("case-insensitive lookup");
println!("{}", def.description);
println!("{}", def.archive_model_path()); // `npcs\zordo.md2`

let (path, profile) = def.model_and_profile();
assert_eq!(path, "models/npcs/zordo.md2");
assert_eq!(profile, None);
```

For `models/newface/hma/hma.mda!HMII`, `model_and_profile()` returns
`("models/newface/hma/hma.mda", Some("HMII"))` and
`archive_model_path()` returns `newface\hma\hma.mda`.

## API

| Item | Description |
| --- | --- |
| `EntityTable::parse(data)` | Parse raw `entity.dat` bytes (lossy UTF-8). Returns `Result<Self, EntityError>`. |
| `EntityTable::get(classname)` | Case-insensitive classname lookup. Returns `Option<&EntityDef>`. |
| `EntityTable::entries()` / `len()` / `is_empty()` | All parsed `EntityDef` rows, in file order. |
| `EntityDef` | One row: `classname`, `model_path`, `scale`, `entity_type`, `bbox_mins`, `bbox_maxs`, `shadow`, `solid_flag`, `walk_speed`, `run_speed`, optional `speed`/`lighting`/`blending`/`target_sequence`/`misc_value`/`no_mip`/`spawn_sequence`, `description`. |
| `EntityDef::model_and_profile()` | Split `model_path` on `!`. Returns `(&str, Option<&str>)`. |
| `EntityDef::archive_model_path()` | Backslash-separated `MODELS.dat` entry path, stripping a leading `models/`/`models\` prefix. |
| `EntityError` | `TooFewFields { line, count }`, `InvalidFloat { line, field, value }`, `InvalidInt { line, field, value }`. |

## Tests

```sh
cargo test -p anox-entity
```

Tests live in `tests/entity_test.rs`: a synthetic sample covering
the 24/20/18-field rows and retail quirks (`128F`, empty
`solid_flag`, `; End of File.`), a non-UTF-8 Windows-1252 case, and
an optional retail fixture test. That test reads
`tests/fixtures/entity.dat` if present (expecting 2,089 entries) and
returns early if absent; retail `tests/fixtures/` assets are
gitignored and never committed. The full-corpus check is
`examples/validate.rs`.

## Dependencies

No runtime dependencies (standard library only). The sole
dev-dependency is `anox-adat` (path `../anox-adat`), used by the
validate example to extract `entity.dat` from `MODELS.dat`.

## See also

- [`src/lib.rs`](src/lib.rs) — authoritative module documentation.
- Top-level [`README.md`](../../README.md) — workspace overview and
  the full crate map.
