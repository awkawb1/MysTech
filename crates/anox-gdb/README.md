# anox-gdb — Anachronox `.gdb` RPG object database parser

Parser for the `.gdb` files inside `OBJECTS.dat`, which define Anachronox's
gameplay/RPG database: weapons, items, quests, monsters, MysTech devices,
battle/level balance configs, and playable party members. Distinct from
`MODELS.dat :: entity.dat`, which maps BSP classnames to model paths.

Part of the [MysTech](../../README.md) workspace. This crate takes raw `&[u8]` rather
than depending on `anox-adat` directly — callers extract `.gdb` entries from `OBJECTS.dat`.

## Status

Confirmed against **all 107/107 retail `.gdb` files** in `OBJECTS.dat`
(283,018 bytes decompressed, **904 objects**, **5,745 typed fields**):

```sh
cargo run --release --example validate -p anox-gdb -- /path/to/anoxdata/OBJECTS.dat
```

## Format

Plaintext CRLF-terminated Windows-1252 text (11 non-ASCII bytes across 3 files:
`0xF1` = `ñ` in `item.gdb`/`playerparty.gdb`, `0x92` = `’` in `quest.gdb`).
Both `// ...` line comments and `/* ... */` block comments are supported:

```text
#<kind> <name>
{
    <field_name> <field_type> <value>
    ...
}
```

Whitespace between `#<kind>` and `<name>` may be spaces or tabs, and `<name>` may contain spaces
and punctuation. All 904 retail names are globally unique even case-insensitively.

Object kinds (6 observed):

| Kind | Count | Contents |
| --- | ---: | --- |
| `#object` | 448 | weapons, items, aux, shield cells, battle skills, chests, money, bugs, worldskill items, monster special attacks, `Global_Default_Values` |
| `#quest` | 210 | quests (`type = "quest"`) and sub-quests (`type = "sub_quest"`, linked via `quest_parent`) |
| `#monster` | 102 | enemies/bosses (`maxhp`, `damage`, `battle_drop`, `classname`, `xp_shares`, `level_adjust`, `boss`) |
| `#level` | 81 | battle encounter and weapon-balance level configs |
| `#mystech` | 56 | MysTech devices and Elementor hosts (below) |
| `#npc` | 7 | party members: `Boots`, `Grumpos`, `Stiletto`, `PAL`, `Rho`, `Democratus`, `Paco` |

Typed fields (4 types, 184 distinct names): `string` (3,851, double-quoted), `int` (1,100, signed
decimal), `float` (685, including leading-dot literals such as `.14`), and `file` (109, asset path).

### Retail quirks handled

1. **Unescaped embedded quotes in 7 strings** (`item.gdb:221`, 6 in `quest.gdb`):
   no retail `string`/`file` value contains backslashes or `//`, so after
   stripping a trailing `//` comment the parser slices first-to-last `"`.
2. **Stray-apostrophe float** (`monsters\snow_snake.gdb:7`: `wisdom float 10.0'`): a trailing `'` after a valid float is accepted; malformed floats still fail.
3. **Duplicate fields in 4 objects**: `fields` preserves source order,
   `get` returns the last value, `get_all` yields every value.

### `battle_drop` and Hex Core helpers

- `battle_drop` (84/102 `#monster` objects) via `GdbObject::battle_drop` /
  `parse_battle_drop`: semicolon-separated `money=<N>` / `money=<N>~<M>`,
  `<N>%<ItemName>`, bare `<ItemName>`, or `<ItemName>=<N>`. Two strings wrap
  entries in `[...]`; brackets are stripped and contents treated as ordinary
  entries — a bracketed sub-list's exact semantics are undetermined.
- 40/56 `#mystech` objects are attack devices (8 families × 5 tiers), classified
  by `mystech_element` (leading `*Beetle` token of `Function1a`) and
  `mystech_tier` (from `buy_value`; also require `mystech_element` to be `Some`).
  Their 128 `HexNode<Color> = "<Beetle>, <count>"` fields decode via `hex_nodes`.
- The other 16 are host/balance configs: 13 `get_host` hosts in `elementor.gdb`
  via `mystech_host`, plus 3 `levels.gdb` balance objects via
  `weapon_damage_ranges` (7 ranges), `mystech_damage_keys` (8), and
  `mystech_energy_levels` (8).

`src/lib.rs` is the authoritative specification, including full semantics.

## Usage

```rust
use anox_gdb::{DropEntry, GdbDatabase, GdbFile, GdbKind};

// `bytes` comes from AdatArchive::extract(...) on OBJECTS.dat.
let file = GdbFile::parse(bytes).expect("valid .gdb");
for npc in file.by_kind(&GdbKind::Npc) {
    println!("{} ({:?})", npc.name, npc.classname());
}

let mut db = GdbDatabase::new();
println!("added {} objects", db.parse_and_add("playerparty.gdb", bytes).expect("valid .gdb"));

if let Some(boots) = db.get("boots") { // case-insensitive
    println!("{}: {}", boots.name, boots.desc().unwrap_or_default());
}
if let Some(snake) = db.get("Snow Snake") {
    for entry in snake.battle_drop().unwrap_or_default() {
        match entry {
            DropEntry::Money { min, max } => println!("money {min}..{max}"),
            DropEntry::Item { name, chance_pct, quantity } =>
                println!("{name} x{quantity} (chance {chance_pct:?})"),
        }
    }
}
if let Some(f) = db.get("Fireslag") {
    println!("{:?} tier {:?} hex {:?}", anox_gdb::mystech_element(f), anox_gdb::mystech_tier(f), f.hex_nodes());
}
```

## API

| Item | Description |
| --- | --- |
| `GdbFile::parse(bytes)` / `parse_str(text)` | Parse one `.gdb` file (bytes decoded as Windows-1252). |
| `GdbFile::get(name)` / `by_kind(kind)` | Case-insensitive lookup / iterate one kind in a file. |
| `GdbObject { kind, name, fields }` | One `#<kind> <name> { ... }` block; fields in source order. |
| `get` / `get_all` / `get_str` / `get_file` / `get_int` / `get_float` | Case-insensitive field lookups; `get` returns the last duplicate. |
| `desc` / `object_type` / `classname` / `buy_value` / `sell_value` | Convenience lookups for common fields. |
| `GdbValue::{String, File, Int, Float}` | Typed value; `as_str`/`as_string`/`as_file`/`as_int`/`as_float`/`as_number`/`type_name`. |
| `GdbKind::{Object, Quest, Monster, Level, Mystech, Npc, Other}` | `#<kind>` tag, with `parse`, `as_str`, and `Display`. |
| `GdbDatabase::new` / `add_file` / `parse_and_add` | Aggregate files; `parse_and_add` returns the count added. |
| `GdbDatabase::get` / `len` / `is_empty` / `entries` | O(1) case-insensitive lookup; `GdbEntry { source, object }` tags the source file. |
| `by_kind` / `by_type` / `quests` / `monsters` / `npcs` / `mystech` / `levels` | Database iterators by kind or `"type"` string. |
| `battle_drop` / `parse_battle_drop` / `DropEntry::{Money, Item}` | Decode `#monster` reward tables. |
| `hex_nodes` / `HexNodeReq` / `HexColor` | Hex Core requirements from `HexNode<Color>` fields. |
| `mystech_host` / `MystechHost` | `get_host` hosts: `shape` from the `(a-b-c)` desc tuple, `Function{g}{a,b,c}` slot groups. |
| `weapon_damage_ranges` / `mystech_damage_keys` / `mystech_energy_levels` | The 3 `levels.gdb` balance-object series. |
| `mystech_element` / `mystech_element_from_beetle` / `MystechElement` / `mystech_tier` | Elemental family (with `label()`) and power tier 1..=5. |
| `decode_windows_1252(bytes)` | Decode Windows-1252 bytes into a `String`. |
| `GdbError` | `UnexpectedToken`, `UnclosedBlock`, `UnclosedComment`, `UnknownFieldType`, `InvalidInt`, `InvalidFloat`, `InvalidString`. |

## Tests

```sh
cargo test -p anox-gdb
```

Tests in `tests/gdb_test.rs` cover all kinds/types/comments/quirks synthetically, malformed-input
errors with line numbers, Windows-1252 mapping, and database aggregation. Retail fixtures under
`tests/fixtures/` (`global_defaults.gdb`, `playerparty.gdb`, `snow_snake.gdb`, `test.gdb`,
`worldskill.gdb`) are gitignored and fixture checks skip when none are populated. Full-corpus
check: `examples/validate.rs` (usage above).

## Dependencies

No runtime dependencies. Dev-dependency only: `anox-adat` (for `examples/validate.rs`).

## See also

- [`src/lib.rs`](src/lib.rs) — authoritative module documentation for this format.
- Top-level [`README.md`](../../README.md) — workspace overview and crate map.
