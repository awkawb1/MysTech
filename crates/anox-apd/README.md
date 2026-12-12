# anox-apd — Anachronox `APD1` particle definition parser and simulator

Parser and deterministic simulator for the `.apd` multi-layer particle
effects stored in `PARTICLES.dat` in **Anachronox** (2001, Ion Storm).
Each file defines one or more generator layers (e.g. core glow, sparks,
smoke), each with physics/render properties and millisecond-keyframed
curves for particle appearance and emission.

This crate takes raw bytes (`&[u8]`) rather than depending on
`anox-adat` directly — callers extract `.apd` entries from
`PARTICLES.dat` and pass them to `ApdFile::parse`.

Part of the [MysTech](../../README.md) workspace, which reimplements
the Anachronox engine in Rust.

## Status

Validated against **all 855/855 retail `APD1` files** in
`PARTICLES.dat` (854 `.apd` files plus 1 extensionless `APD1` file,
`lee\untitled1`, alongside 141 `.png` particle sprite textures):
1,475 generators total, exactly 23 distinct keys, 0 unrecognized
lines, and 0 non-zero track flags. Re-run the full-corpus check with:

```sh
cargo run --release --example validate -p anox-apd -- /path/to/anoxdata/PARTICLES.dat
```

## Format

Pure ASCII CRLF text beginning with the magic line `APD1`. Comments
begin with `#` and blank lines are ignored. Every non-comment line
after `APD1` has the colon-delimited form
`<key> : <arg1> [: <arg2> ...]`, and lines appearing before any
`generator` header are rejected. Integers follow C literal rules
(`0x`/`0X` hexadecimal, leading `0` octal, otherwise decimal), as
documented in the file header itself.

Generator properties (`generator : <name>` starts a new layer):

- `genaccel : <ax> : <ay> : <az>` — constant world-space acceleration
- `genblend : <src_gl> : <dst_gl>` — OpenGL `glBlendFunc` pair; all
  259 retail occurrences are `0x0302 : 0x0303`
  (`GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA`), while an omitted
  `genblend` defaults to additive `GL_SRC_ALPHA, GL_ONE`
- `gendepth : <zwrite> : <zfunc_gl>` — Z-write flag and depth test
- `genflicker`, `genflowmod`, `genfollow`, `genloop`,
  `genrandloop`, `genresist`, `genrotate`, `genvartime`,
  `genvol` — flicker, flow modifier, entity following, loop/rand-loop
  control, drag, rotation, lifetime variation, and spawn volume
- `gennorm : <mode>` — billboard orientation (`0` screen-facing,
  `1` Z-up, `2` velocity-aligned)
- `gentexture : <path>` — sprite path, e.g. `particles\burst_03`
  (128/136 distinct retail values resolve directly to `.png` entries)

Per-particle and emission keyframe tracks
(`<key> : <time_ms> : <flags> : ...`):

- Appearance over particle lifetime: `alpha` (`0..255`), `color`
  (`0xRRGGBB`), `radius` (world units), `texture`
  (`<s1> : <t1> : <s2> : <t2>` sprite UV sub-rect)
- Emission over emitter time: `flow` (particles/sec), `burst`
  (instantaneous count), `initvel` (`<min> : <max>` speed), and
  `angle` (`<min_deg> : <max_deg>` degrees from `+Z`, `0..=180`)

See [`src/lib.rs`](src/lib.rs) for the authoritative module
documentation, including every key's exact argument form.

## Usage

```rust
use anox_apd::ApdFile;

let apd = ApdFile::parse(&bytes)?;

for gen in &apd.generators {
    println!("{} (additive: {})", gen.name, gen.is_additive());
}

// Deterministically simulate every generator at `origin`
// from t = 0 up to `time_sec`, given a seed.
let particles = apd.sample_particles([0.0, 0.0, 0.0], 0.5, 42);
for p in &particles {
    println!("{:?} r={}", p.position, p.radius);
}
# Ok::<(), anox_apd::ApdError>(())
```

## API

| Item | Description |
| --- | --- |
| `ApdFile::parse(bytes)` | Parse an `APD1` file from raw ASCII/UTF-8 bytes. |
| `ApdFile::parse_str(text)` | Parse an `APD1` file from a `&str`. |
| `ApdFile { generators }` | The parsed `Vec<Generator>` layers. |
| `ApdFile::sample_particles(origin, time_sec, seed)` | Simulate all generators and return live `ParticleInstance`s. |
| `Generator::is_additive()` | `true` when `genblend` is absent or its dst is `GL_ONE`. |
| `Generator::texture_archive_path()` | Normalize `gentexture` to a `PARTICLES.dat` entry path (e.g. `burst_03.png`). |
| `Generator::particle_lifetime_sec()` / `emitter_duration_sec()` | Lifetime / emitter cycle derived from the curve tracks. |
| `Generator::sample_alpha(age_ms)` / `sample_color` / `sample_radius` / `sample_uv_rect` | Interpolated (UV step-held) appearance curves. |
| `Generator::sample_flow(t_ms)` / `sample_init_vel` / `sample_angle` | Emission rate, initial speed range, and cone angles. |
| `Keyframe<T> { time_ms, flags, value }` | One millisecond-timestamped curve keyframe. |
| `ParticleInstance` | One simulated particle: position, velocity, radius, RGBA color, UV rect, rotation, normal mode, additive flag, texture. |
| `NormalMode` | `Screen` / `Up` / `Dir` / `Other(i32)` for `gennorm`; `NormalMode::from_i32(v)`. |
| `parse_c_int(s)` | Parse a C-style integer literal (hex, octal, or decimal). |
| `GL_SRC_ALPHA`, `GL_ONE_MINUS_SRC_ALPHA`, `GL_ONE` | OpenGL blend constants (`0x0302`, `0x0303`, `0x0001`). |
| `ApdError` | `InvalidUtf8`, `MissingMagic`, `MalformedLine`, `InvalidNumber`, `UnknownKey`. |

## Tests

```sh
cargo test -p anox-apd
```

Tests live in `tests/apd_test.rs`: C-style integer parsing, a
synthetic file exercising all keys plus simulation, rejection of a
missing `APD1` magic and unknown keys, and optional retail fixtures
(`agoon_blast.apd`, `bob_spawn_explosion_purple.apd`,
`fatima_appear.apd`) under `tests/fixtures/`. The full-corpus
regression check is `examples/validate.rs` (usage above).

## Dependencies

None at runtime — the deterministic simulator uses only an internal
SplitMix64 PRNG. `anox-adat` is a dev-dependency, used by the
`validate` example to extract entries from `PARTICLES.dat`.

## See also

- [`src/lib.rs`](src/lib.rs) — the authoritative module documentation
  for this format, including every key and curve form.
- Top-level [`README.md`](../../README.md) — workspace overview and
  the full crate map.
