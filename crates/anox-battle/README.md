# anox-battle — `BATTLE.dat` tactical encounters and combat AI parsers

Parsers for Anachronox's (2001, Ion Storm) tactical battle data in `BATTLE.dat`:
`.bed` battle encounter definitions and `ai\*.txt` combat AI decision-tree
scripts. The 38 `.ape` battle scripts in the same archive are handled by
`anox-ape`.

Part of the [MysTech](../../README.md) workspace, which reimplements the
Anachronox engine in Rust. The crate takes raw `&[u8]` bytes, so callers extract
entries from `BATTLE.dat` themselves (e.g. via `anox-adat`) and pass them to
`BattleEncounter::parse` or `AiScript::parse`.

## Status

Validated against the complete retail `BATTLE.dat` corpus: **185 `.bed` files
plus 2 `.bed_old` backups (187 encounter files; 1,870 entities — 183
`info_battle_manager`, 1,189 `info_battle_posp`, 498 monster spawns)** and
**93/93 `ai\*.txt` scripts**. Re-run the full-corpus check with:

```sh
cargo run --release --example validate -p anox-battle -- /path/to/anoxdata/BATTLE.dat
```

The validator checks all 280 files (185 `.bed` + 2 `.bed_old` + 93 `.txt`).
Together with `anox-ape`'s validation of all 38/38 `.ape` battle scripts, every
game asset in `BATTLE.dat` is decoded; the 3 remaining `vssver.scc` entries are
Microsoft Visual SourceSafe metadata accidentally packed into the retail archive.

## Format

### `.bed` encounters

Pure-ASCII Quake-entity-style `{ "key" "value" }` blocks preceded by
`// START OF BATTLE FILE`:

- `info_battle_manager` — arena camera parameters (`camidlespeed`, `camidleoffset`,
  `camyaw`, `camfocusmult`, `cammovemult`, `camtopgap`, `camsidegap`), optional
  `music`, and `event_global*` APE callbacks.
- `info_battle_posp` — tactical grid positions (`uid`, `origin`, `angles`, `message`
  such as `start1`/`start2`/`start3`, `areaname`, and `alisttext` pipe-delimited
  adjacency edges `|<target_uid>*<no|sequence>` — 3,746 `*no` edges and 12
  `*20000:101` edges retail-wide).
- Monster spawns — any other entity block; its `classname` names an `OBJECTS.dat`
  `#monster` entry directly (e.g. `Alley Goon`, `Verilent`, `Hive Queen`), or a
  `*`-prefixed weighted table (one retail occurrence: `*Head Detta Goon,5;Detta Goon,5`).

**Inline-brace quirk:** `bricksc\bricksc0\bricksc0.bed`, `routubes2\routubes23\routubes23.bed`,
and both `.bed_old` files glue the first opening `{` onto the comment line
(`// START OF BATTLE FILE{`). The parser detects a trailing `{` on that comment
while still ignoring normal `//` comment lines.

### `ai\*.txt` combat AI

Windows-1252 text (one non-ASCII `0x92` byte in `ai\hive_queen.txt`) in a recursive
condition-block DSL, with `#` and `//` comments:

```text
<cond1>, <cond2>
{
    [weight:] (<verb> [arg1] ["quoted arg"] ...)
    nested_condition
    {
        ...
    }
}
default
{
    (beat ne)
}
```

All 13 observed verbs across the 93 retail files: `beat`, `range`, `gamevar`,
`invoke`, `attack`, `effect`, `spawn`, `again`, `pass`, `gamestring`, `moverandom`,
`hide`, `moveto`. [`src/lib.rs`](src/lib.rs) is authoritative for both formats.

## Usage

```rust
use anox_battle::{AiScript, BattleEncounter};

let encounter = BattleEncounter::parse(&bed_bytes)?;
if let Some(manager) = &encounter.manager {
    println!("camera idle speed: {}", manager.cam_idle_speed);
}
println!("start positions: {}", encounter.start_positions().count());
for (edge, target) in encounter.neighbors(2) {
    println!("edge -> uid {:?} via {:?}", target.map(|p| p.uid), edge.sequence);
}
if let Some(spawn) = encounter.spawns.first() {
    println!("spawn choices: {:?}", spawn.weighted_choices());
}

let ai = AiScript::parse(&ai_bytes)?;
for action in ai.all_actions() {
    println!("{:?} {}", action.weight, action.verb);
}
# Ok::<(), anox_battle::BattleError>(())
```

Both parsers also have `parse_str(&str)` forms: `BattleEncounter::parse_str` and `AiScript::parse_str`.

## API

| Item | Description |
| --- | --- |
| `BattleEncounter::parse(bytes)` / `parse_str(text)` | Parse a `.bed` / `.bed_old` file into `manager`, `positions`, and `spawns`. |
| `BattleEncounter::position_by_uid(uid)` | Find a `BattlePosition` by `uid`. |
| `BattleEncounter::start_positions()` | Positions whose `message` starts with `start`. |
| `BattleEncounter::neighbors(uid)` | Outgoing adjacency edges of `uid`, each with its resolved target position. |
| `BattleManager` | Arena camera fields, optional `music`; `fields` preserves all source key/value pairs (e.g. `event_global*`). |
| `BattlePosition` / `AdjacencyEdge { target_uid, sequence }` | One tactical node and one `alisttext` edge (`sequence` is `None` for `*no`). |
| `MonsterSpawn::weighted_choices()` | `*`-prefixed weighted spawn list, or a single `(name, 1)` choice. |
| `AiScript::parse(bytes)` / `parse_str(text)` | Parse an `ai\*.txt` script (bytes decoded as Windows-1252). |
| `AiScript::all_actions()` | All actions recursively, across rules and nested sub-rules. |
| `AiRule` / `AiItem` / `AiAction` | Condition clauses (or `is_default`), body items (`Action` or nested `Rule`), and weighted `(verb, args)` actions. |
| `BattleError` | `InvalidUtf8`, `MalformedLine { line, detail }`, `UnclosedBlock { line }`. |

## Tests

```sh
cargo test -p anox-battle
```

Tests live in `tests/battle_test.rs`: synthetic inline cases for the `.bed`
inline-brace quirk, weighted spawns, nested AI rules, weighted actions, and
Windows-1252 decoding, plus optional retail fixtures (`basement1.bed`,
`bricksc0.bed`, `rictus.txt`, `hive_queen.txt`) under `tests/fixtures/`
(gitignored — retail assets are never committed). The full-corpus regression
check is `examples/validate.rs` (usage above).

## Dependencies

No runtime dependencies. `anox-adat` is a dev-dependency (path `../anox-adat`),
used by the `validate` example to open `BATTLE.dat`.

## See also

- [`src/lib.rs`](src/lib.rs) — the authoritative module documentation for both formats.
- Top-level [`README.md`](../../README.md) — workspace overview and the full crate map.
