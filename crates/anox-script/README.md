# anox-script — Cinemachronox `.s` scene/cinematic script parser

Parser and timeline evaluator for Anachronox's **Cinemachronox** `.s` scripts, stored inside
`SCRIPTS.dat`. Cutscenes, ambient NPC/creature paths (`ambi_*.s`), battle intros/attacks, and
scripted camera sequences are authored in Ion Storm's in-engine Cinemachronox timeline editor
and exported as plaintext ASCII `.s` files.

Part of the [MysTech](../../README.md) workspace, which reimplements the Anachronox engine in
Rust. This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat` directly:
callers extract `.s` entries from `SCRIPTS.dat` and hand them to `ScriptFile::parse` (or
`CineScript::parse` for Cinemachronox scripts).

## Status

Validated against **all 1,617 retail `.s` files** (37,539,418 bytes decompressed): 1,616
Cinemachronox Version 3 scripts totalling 1,616 blocks, 566,558 paths, and 211,722 nodes, plus
1 plain command-list file. Re-run the full-corpus check any time with:

```sh
cargo run --release --example validate -p anox-script -- /path/to/anoxdata/SCRIPTS.dat
```

## Format

Lines starting with `#` are comments (the generator prints its own schema header at the top of
every file); blank lines are ignored. Non-comment records are:

```text
cineid:<u32>                             (optional; in 1,168/1,616 files)
interrupt                                (optional flag; in 523/1,616 files)
script:<name>:<version>:<blockcount>
block:<name>:<hex_flags_u32>
  path:<order>:<name>:<type>:<hex_flags>:<timeofs>:<maxlen>:<argb_hex>:<count>
    node:<type>:<hex_flags>:<timelen>:<payload...>
```

Script versions: `v15` (1 file, 50 actor groups × 4 paths + 3 globals = 203 paths), `v16`
(24 files, 203 paths), `v17` (2 files, 70 × 4 + 3 = 283 paths), and `v18` (1,589 files,
70 × 5 + 3 = 353 paths; the fifth track adds `Scale`). Every block's trailing global tracks
are `Global Cmd` (type 4), `FOV` (type 7), and `Director` (type 6).

| Type | Track / payload after `<flags>:<timelen>:` | Retail nodes |
| ---: | --- | ---: |
| `2` | `Cubic3D`: `<x y z>:<tx ty tz>:<param_f32>:<label>` | 92,636 |
| `3` | `Roll`: `<value_f32>:<tangent_f32>:<label>` | 16,546 |
| `4` | `Command`: `<raw command text>` (semicolon-separated verbs) | 72,747 |
| `6` | `Focus`: `<target_i32>:<label>` | 14,347 |
| `7` | `Fov`: `<fov_deg_f32>:<tangent_f32>:<label>` | 4,656 |
| `8` | `Scale3D`: `<sx sy sz>:<tx ty tz>:<param_f32>:<label>` | 10,790 |

Cubic Hermite tangents are **velocities (units/sec)**: `sample_vec3` and `sample_scalar`
evaluate standard cubic Hermite interpolation scaling `m0`/`m1` by segment duration `dt`,
clamped to the first/last keyframe outside the track span. `sample_focus` is step-held.

Known quirks (see `src/lib.rs` for the authoritative details):

- 69 retail paths have mismatched `declared_count` headers; the parser records it as written
  and collects every actual `node:` line until the next `path:`/`block:`/EOF.
- `block.flags` and `node.flags` are always `0` in the retail corpus.
- Node label `#` denotes an unnamed node (mapped to `None`); other labels such as
  `START`/`END` are preserved.
- `Cubic3D` `param` is a small-integer enum (`0`–`7` as `f32`) with unpinned editor semantics,
  ignored by the evaluator; `Scale3D` `param` is always `0`.
- The single non-Cinemachronox file, `battle\codebattlesounds.s` (197 lines), is a plain list
  of `soundonce=<wav_path>` precache commands, represented as `ScriptFile::CommandList`.

## Usage

```rust
use anox_script::{CineScript, ScriptFile};

let bytes: Vec<u8> = Vec::new(); // e.g. extracted from SCRIPTS.dat

let file = ScriptFile::parse(&bytes).expect("parse .s file");
let script: &CineScript = file.as_cinemachronox().expect("Cinemachronox script");
let block = script.primary_block().expect("primary block");

for group in block.active_groups() {
    println!("group {} position {:?} roll {:?} scale {:?}", group.index,
        group.position.sample_vec3(1.25), group.roll.sample_scalar(1.25),
        group.scale.and_then(|p| p.sample_vec3(1.25)));
}

let fov = block.fov().and_then(|p| p.sample_scalar(1.25));
let director = block.director().and_then(|p| p.sample_focus(1.25));
println!("fov {:?}, director target {:?}", fov, director);
```

## API

| Item | Description |
| --- | --- |
| `ScriptFile::parse(bytes)` / `parse_str(text)` | Parse any `.s` file; returns `Cinemachronox` or `CommandList`. |
| `ScriptFile::as_cinemachronox()` | `Some(&CineScript)` for Cinemachronox files, else `None`. |
| `CineScript::parse(bytes)` / `parse_str(text)` | Parse a Cinemachronox Version 3 script directly. |
| `CineScript::primary_block()` | First block (every retail Cinemachronox script has 1). |
| `CineBlock::group(idx)` / `active_groups()` | Actor/camera track groups (4 tracks in v15–v17, 5 in v18). |
| `CineBlock::global_cmd()` / `fov()` / `director()` | The 3 trailing global tracks. |
| `CineBlock::paths_per_group()` / `group_count()` / `duration()` | Grouping and timeline length. |
| `CinePath::sample_vec3(t)` | Cubic Hermite position/scale at time `t` (`Option<[f32; 3]>`). |
| `CinePath::sample_scalar(t)` | Cubic Hermite roll/FOV at time `t` (`Option<f32>`). |
| `CinePath::sample_focus(t)` | Step-held focus/director target at time `t` (`Option<i32>`). |
| `CinePath::duration()` / `node_times()` | Sum of `time_len`; cumulative node timestamps. |
| `CinePath::is_global()` / `is_active()` | `PATH_FLAG_GLOBAL` (`0x04`) / `PATH_FLAG_ACTIVE` (`0x40`) bits. |
| `NodeData::commands()` | Split a `Command` payload on `;`, skipping empty/comment segments. |
| `PathKind::from_u32(v)` / `as_u32()` | Track type tags `2`, `3`, `4`, `6`, `7`, `8` (and `Other`). |
| `ScriptError` | `InvalidUtf8`, `MalformedLine`, `InvalidNumber`, `MissingHeader`. |

## Tests

```sh
cargo test -p anox-script
```

Tests live in `tests/script_test.rs` with a handful of small real retail files under
`tests/fixtures/` (`ambi_baltown.s`, `ambi_onegate.s`, `codebattlesounds.s`,
`intro_battle1.s`; gitignored — retail assets are never committed). The full-corpus regression
check is `examples/validate.rs` (usage above).

## Dependencies

None for the library itself: it parses raw `&[u8]`/`&str` and does not depend on `anox-adat`.
`anox-adat` is a dev-dependency only, used by `examples/validate.rs` to open a retail
`SCRIPTS.dat`.

## See also

- `src/lib.rs` — the authoritative module documentation for this format: the full text layout,
  version/track breakdown, flag-field distributions, and confirmed Hermite-tangent semantics.
- Top-level [README.md](../../README.md) — workspace overview and the full crate map.
