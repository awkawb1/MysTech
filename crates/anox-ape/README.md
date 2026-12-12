# anox-ape — Anachronox compiled `.ape` dialogue/script parser and interpreter

Parser and flow/condition interpreter for Anachronox's compiled `.ape`
dialogue/script files: 137 in `GAMEFLOW.dat` + 38 in `BATTLE.dat` = 175
retail files, every one compiled by Ion Storm's `dparse.exe` v3.17 and
parsing deterministically from byte 0 to exact EOF with zero skipped
bytes. Also decodes `GAMEFLOW.dat` `.txt` prose and Fatima glossaries.

Part of the [MysTech](../../README.md) workspace. Callers extract raw
bytes through `anox-adat` and hand them to `ApeFile::parse`; no runtime deps.

## Status

Validated against **all 175 retail `.ape` files** (137 in `GAMEFLOW.dat`, 38 in
`BATTLE.dat`): 175/175 parse to exact EOF with zero skipped bytes, zero unattached
switch/logic tree nodes, and 100% of quest commands assigned to compiled `#switch`
trees. Documented corpus-wide total: 1,355 choices across 363 choice-bearing dialogue
lines. The validator cross-checks quoted quest names against `OBJECTS.dat ::
quest.gdb`, validates all 50 `GAMEFLOW.dat` `.txt` prose/glossary files, and prints
per-archive `windows`/`switches`/`strings` (etc.) totals at run time — no static
windows/switches/strings totals are published in the module docs, so none are
hard-coded here. Re-run any time with:

```sh
cargo run --release --example validate -p anox-ape -- /path/to/anoxdata [--inspect]
```

## Format

```text
u32 LE   magic = 317 (0x013D, dparse v3.17)
i32 LE   dialogue_header = -1 (0xFFFFFFFF)
Window*  0 or more `#window` records (each begins with `u32 id != 0`)
u32 LE   end_of_dialogues = 0
i32 LE   switch_header = -2 (0xFFFFFFFE)
Switch*  0 or more `#switch` records (each begins with `u32 id != 0`)
u32 LE   end_of_file = 0
```

Primitives: a string (`ape_str`) is a `u32 LE` length plus that many
Windows-1252 bytes ending in `0x00` (length `0` = absent/empty); a logic
expression (`LogicExpr`) is a pre-order `(treeloc: u64 LE, payload)` tree
rooted at `treeloc = 1` (left `loc * 4 + 1`, right `loc * 4 + 2`), terminated
by `treeloc = 0`; a format parameter list is `u16 LE` kinds terminated by
`0xFFFF`, encoding printf-style arguments on title/body/xyprint/choice/switch strings.

A `#window` record starts with `id: u32 LE` (`bank * 10000 + entry`), then
single-byte tagged fragments until `'E'`: `'T'` title / `'B'` body (`cond`,
`text`, `params`), `'P'` xyprint, `'M'` cam, `'Y'` talk, `'A'`/`'N'` start/
finish console, `'1'`/`'2'`/`'3'` start/think/finish switch ids, `'W'`/`'F'`/
`'S'` win-style/font/sound, `'L'` flags, `'D'` RGBA, `'G'` geometry, `'V'`
set-var, `'H'` subwindow, `'I'` image, `'C'` choice (`cond`, `text`, `params`,
`flow_id: u32`), `'O'` goto/next-window. Unknown tags are errors.

A `#switch` record is a pre-order `SwitchNode` tree rooted at `treeloc = 1`
(`on_true = loc * 4 + 1`, `on_false = loc * 4 + 2`, `next = loc * 4 + 3`),
terminated by `treeloc = 0` and `'E'`. Each node stores `cmd_type: u8`
(`0x00..=0x15`), `command: ape_str`, `params`, and an optional `logic`.

The interpreter runs windows/switches against a persistent `ApeState`:
`enter_window` applies `set_vars`, the start-console string, and start-switch,
then evaluates conditional titles/bodies/choices into an `ActiveWindow`;
`execute_switch` evaluates `If`/`While`, `Set`/`SetString`, and `Goto`/`Gosub`
chains, turning `Extern` quest/inventory commands into state changes plus
emitted `ApeEffect`s (`Quest`, `Inventory`, `Console`, `Extern`, scene/ambient,
`LoadApe`, `Target`, `ChainScripts`, `SetFocus`, `CloseWindow`, …) in an
`ApeExecResult` (`next_window`, cross-file `goto_target`, `closed`, `effects`,
`via_gosub`). `src/lib.rs` module docs are the authoritative layout.

## Usage

```rust
use anox_ape::{ApeFile, ApeState};

let bytes = std::fs::read("dialogue.ape")?;
let ape = ApeFile::parse(&bytes)?;

let mut state = ApeState::new();
state.set_float("MET_CHARLIE", 1.0);

// Static projection: windows with speaker + body + side.
for line in ape.dialogue_lines() {
    println!("{}: {} [{}] choices={:?}", line.speaker, line.text, line.side, line.choices);
}

// Live session: enter a window, then advance or pick a choice.
if let Some(active) = ape.enter_window(ape.windows[0].id, &mut state) {
    println!("{}: {}", active.speaker, active.text);
    let result = if active.choices.is_empty() {
        ape.advance_window(&active, &mut state)
    } else {
        ape.select_choice(&active, 0, &mut state)
    };
    for effect in result.effects {
        println!("{effect:?}");
    }
}

// Or execute a `#switch` directly against the same state.
if !ape.switches.is_empty() {
    let result = ape.execute_switch(ape.switches[0].id, &mut state);
    println!("closed={} next_window={:?}", result.closed, result.next_window);
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

## API

| Item | Description |
| --- | --- |
| `ApeFile::parse(&[u8])` | Strict parse from byte 0 to exact EOF; header sentinels enforced. |
| `ApeFile { magic, field1, strings, windows, switches, has_dialogue_section }` | Parsed file; `window(id)` / `switch(id)` look up `bank * 10000 + entry` ids. |
| `ApeFile::dialogue_lines()` | `DialogueLine` summaries (speaker/text/side/tags/picture/choices/choice_flows/goto_flow). |
| `ApeFile::enter_window(id, &mut ApeState)` | Runs entry hooks; returns evaluated `ActiveWindow`. |
| `ApeFile::execute_switch(id, &mut ApeState)` | Runs a `#switch` tree; returns `ApeExecResult`. |
| `select_choice` / `advance_window` / `think_window` / `refresh_window` / `follow_flow` | Choice picking, click-to-continue, think-switch ticks, re-evaluation, flow-id routing. |
| `quest_commands()` / `map_transition_quest_commands[_with_state]` | Flat quest commands, and map-transition-filtered ones. |
| `ApeState` | Case-insensitive float/string gamevars, active/completed quests, items/money sync (`set_quests`, `set_items`, `set_money`), `eval_*`, `format_text`, `substitute_vars`, `func_*` builtins via `engine: ApeEngineEnv`. |
| `QuestCommand::parse` / `InventoryCommand::parse` | Parse `extern` strings (`add_quest` …, `addnew_to_inventory`/`add_money` …). |
| `parse_flow_id(text)` | `"bank:entry"` or plain numeric flow id to `u32`. |
| `decode_gameflow_text(bytes)` / `parse_glossary(bytes)` | Windows-1252 `.txt` decoding; `@ <Term>. <Body>` entries as `GlossaryEntry { term, body }`. |
| `ApeError` | `TooShort`, `BadMagic`, `BadSectionHeader`, `Truncated`, `InvalidWindowTag`, `InvalidSwitchEnd`, `InvalidSwitchOpcode`, `InvalidLogicOp`, `InvalidTree`, `TrailingBytes`. |

## Tests

```sh
cargo test -p anox-ape
```

Tests live in `tests/ape_test.rs` with seven small real retail
`.ape` files under `tests/fixtures/` (`global00`, `global01`,
`casinox`, `greattree`, `braintrain-b`, `zordos`, `rowdys`;
gitignored — retail assets are never committed). The
full-corpus regression check is `examples/validate.rs`
(usage above).

## Dependencies

None at runtime. Dev-dependencies only: `anox-adat` and
`anox-gdb` (used by `examples/validate.rs`).

## See also

- [`src/lib.rs`](src/lib.rs) — the authoritative module
  documentation for this format, including the full compiled
  layout, fragment tags, and interpreter semantics.
- Top-level [`README.md`](../../README.md) — workspace
  overview and the full crate map.
