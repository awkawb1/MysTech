//! Parser and deterministic simulator for Anachronox's **`APD1`** (`.apd`)
//! particle definition format (stored inside `PARTICLES.dat`, 854 `.apd` files
//! plus 1 extensionless `APD1` file `lee\untitled1`, alongside 141 `.png`
//! particle sprite textures).
//!
//! Each `.apd` file defines one or more particle [`Generator`] layers (e.g.
//! core glow + sparks + smoke) with generator-level physics/render properties
//! and millisecond-keyframed curves for particle appearance (`alpha`, `color`,
//! `radius`, `texture`) and emission (`flow`, `burst`, `initvel`, `angle`).
//!
//! This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat`
//! directly — callers extract `.apd` entries from `PARTICLES.dat` and pass
//! them to [`ApdFile::parse`].
//!
//! # Format (confirmed against all 855/855 retail `APD1` files in `PARTICLES.dat`)
//!
//! Pure ASCII CRLF text beginning with the magic line `APD1`. Comments begin
//! with `#` and blank lines are ignored. Every non-comment line after `APD1`
//! has the colon-delimited form `<key> : <arg1> [: <arg2> ...]`. Integers
//! follow C literal rules (`0x`/`0X` hexadecimal, leading `0` octal, otherwise
//! decimal), as documented in the file header itself.
//!
//! Exactly **23 keys** appear across the entire 855-file retail corpus (1,475
//! generators total, 0 unrecognized lines, 0 non-zero track flags):
//!
//! ### Generator properties
//! - `generator : <name>` — starts a new [`Generator`] layer
//! - `genaccel : <ax> : <ay> : <az>` — constant world-space acceleration vector
//! - `genblend : <src_gl> : <dst_gl>` — OpenGL `glBlendFunc` pair (all 259
//!   retail occurrences are `0x0302 : 0x0303` = `GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA`;
//!   omitted defaults to additive `GL_SRC_ALPHA, GL_ONE`)
//! - `gendepth : <zwrite> : <zfunc_gl>` — Z-write flag (`0`/`1`) and OpenGL
//!   depth test (`0x0203` `GL_LEQUAL`, `0x0204` `GL_GREATER`, `0x0207` `GL_ALWAYS`)
//! - `genflicker : <amount> : <flag>` — alpha/brightness flicker parameters
//! - `genflowmod : <flag>` — external flow modifier enable
//! - `genfollow : <flag>` — particles follow parent entity transform
//! - `genloop : <loop_flag> [: <delay_ms>]` — emitter loop enable + optional delay
//! - `gennorm : <mode>` — billboard orientation (`0` = screen-facing, `1` = Z-up,
//!   `2` = velocity-aligned)
//! - `genrandloop : <min_ms> : <max_ms>` — randomized loop interval
//! - `genresist : <drag>` — air resistance damping factor
//! - `genrotate : <rx> : <ry> : <rz>` — constant particle rotation vector
//! - `gentexture : <path>` — sprite path (e.g. `particles\burst_03`, mapping
//!   to `burst_03.png` inside `PARTICLES.dat`; 128/136 distinct retail values
//!   resolve directly to `.png` entries in `PARTICLES.dat`)
//! - `genvartime : <scale>` — particle lifetime variation factor
//! - `genvol : <vx> : <vy> : <vz> [: <flags>]` — spawn volume extents & flags
//!
//! ### Per-particle & emission keyframe tracks (`<time_ms> : <flags> : ...`)
//! - `alpha   : <ms> : <flags> : <0..255>` — opacity over particle lifetime
//! - `color   : <ms> : <flags> : <0xRRGGBB>` — RGB tint over particle lifetime
//! - `radius  : <ms> : <flags> : <f32>` — billboard radius in world units
//! - `texture : <ms> : <flags> : <s1> : <t1> : <s2> : <t2>` — sprite UV sub-rect
//! - `flow    : <ms> : <flags> : <particles_per_sec>` — continuous emission rate
//! - `burst   : <ms> : <flags> : <count>` — instantaneous burst emission count
//! - `initvel : <ms> : <flags> : <min_vel> : <max_vel>` — initial speed range
//! - `angle   : <ms> : <flags> : <min_deg> : <max_deg>` — emission cone angles
//!   (degrees from `+Z`, `0..=180`)

use std::fmt;

/// OpenGL `GL_SRC_ALPHA` blend constant (`0x0302`).
pub const GL_SRC_ALPHA: u32 = 0x0302;
/// OpenGL `GL_ONE_MINUS_SRC_ALPHA` blend constant (`0x0303`).
pub const GL_ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
/// OpenGL `GL_ONE` additive blend constant (`0x0001`).
pub const GL_ONE: u32 = 0x0001;

/// Billboard normal / orientation mode (`gennorm`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NormalMode {
    /// `0`: camera-facing screen billboard (default).
    #[default]
    Screen,
    /// `1`: horizontal quad facing `+Z` (up).
    Up,
    /// `2`: quad aligned along particle velocity direction.
    Dir,
    /// Any other numeric value (none observed in retail files).
    Other(i32),
}

impl NormalMode {
    pub fn from_i32(v: i32) -> Self {
        match v {
            0 => Self::Screen,
            1 => Self::Up,
            2 => Self::Dir,
            other => Self::Other(other),
        }
    }
}

/// One millisecond-timestamped keyframe in a particle or emission curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keyframe<T> {
    pub time_ms: i32,
    pub flags: u32,
    pub value: T,
}

/// One particle emitter layer (`generator : <name>`) inside an [`ApdFile`].
#[derive(Debug, Clone, PartialEq)]
pub struct Generator {
    pub name: String,
    pub accel: [f32; 3],
    /// Optional custom OpenGL `(src, dst)` blend factors (`genblend`).
    /// When `None`, Anachronox defaults to additive blending (`GL_SRC_ALPHA, GL_ONE`).
    pub blend: Option<(u32, u32)>,
    /// Optional `(zwrite, zfunc_gl)` depth-buffer override (`gendepth`).
    pub depth: Option<(i32, u32)>,
    pub flicker: Option<(i32, i32)>,
    pub flow_mod: Option<i32>,
    pub follow: Option<i32>,
    /// Optional `(loop_enabled, loop_delay_ms)` (`genloop`).
    pub loop_ctrl: Option<(i32, i32)>,
    pub normal_mode: NormalMode,
    pub rand_loop: Option<(i32, i32)>,
    pub resist: f32,
    pub rotate: [f32; 3],
    pub texture_name: Option<String>,
    pub var_time: Option<f32>,
    /// Optional `(x, y, z, flags)` spawn volume (`genvol`).
    pub volume: Option<([f32; 3], i32)>,

    // Particle lifetime curves (time_ms is particle age).
    pub alpha: Vec<Keyframe<u32>>,
    pub color: Vec<Keyframe<[u8; 3]>>,
    pub radius: Vec<Keyframe<f32>>,
    pub texture_uv: Vec<Keyframe<[f32; 4]>>,

    // Emitter timeline tracks (time_ms is emitter elapsed time).
    pub flow: Vec<Keyframe<f32>>,
    pub burst: Vec<Keyframe<u32>>,
    pub init_vel: Vec<Keyframe<(f32, f32)>>,
    pub angle: Vec<Keyframe<(f32, f32)>>,
}

impl Generator {
    fn new(name: String) -> Self {
        Self {
            name,
            accel: [0.0; 3],
            blend: None,
            depth: None,
            flicker: None,
            flow_mod: None,
            follow: None,
            loop_ctrl: None,
            normal_mode: NormalMode::Screen,
            rand_loop: None,
            resist: 0.0,
            rotate: [0.0; 3],
            texture_name: None,
            var_time: None,
            volume: None,
            alpha: Vec::new(),
            color: Vec::new(),
            radius: Vec::new(),
            texture_uv: Vec::new(),
            flow: Vec::new(),
            burst: Vec::new(),
            init_vel: Vec::new(),
            angle: Vec::new(),
        }
    }

    /// Returns `true` if this generator uses additive blending (the default
    /// when `genblend` is absent, or when `dst == GL_ONE`).
    pub fn is_additive(&self) -> bool {
        match self.blend {
            None => true,
            Some((_, dst)) => dst == GL_ONE,
        }
    }

    /// Normalizes `gentexture` (e.g. `"particles\\burst_03"`) into the
    /// relative entry path inside `PARTICLES.dat` (e.g. `"burst_03.png"`).
    /// Returns `None` if no custom texture is set.
    pub fn texture_archive_path(&self) -> Option<String> {
        let raw = self.texture_name.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        let normalized = raw.replace('/', "\\");
        let stripped = normalized
            .strip_prefix("particles\\")
            .or_else(|| normalized.strip_prefix("PARTICLES\\"))
            .unwrap_or(&normalized);
        if stripped.contains('.') {
            Some(stripped.to_string())
        } else {
            Some(format!("{stripped}.png"))
        }
    }

    /// Particle lifetime in seconds (maximum keyframe time across `alpha`,
    /// `color`, `radius`, and `texture_uv`, defaulting to `1.0`s if all tracks
    /// have only `t = 0` keyframes).
    pub fn particle_lifetime_sec(&self) -> f32 {
        let max_ms = self
            .alpha
            .iter()
            .map(|k| k.time_ms)
            .chain(self.color.iter().map(|k| k.time_ms))
            .chain(self.radius.iter().map(|k| k.time_ms))
            .chain(self.texture_uv.iter().map(|k| k.time_ms))
            .max()
            .unwrap_or(1000);
        if max_ms <= 0 {
            1.0
        } else {
            max_ms as f32 * 0.001
        }
    }

    /// Emitter script cycle duration in seconds (maximum keyframe time across
    /// `flow`, `burst`, `init_vel`, and `angle`, falling back to particle
    /// lifetime).
    pub fn emitter_duration_sec(&self) -> f32 {
        let max_ms = self
            .flow
            .iter()
            .map(|k| k.time_ms)
            .chain(self.burst.iter().map(|k| k.time_ms))
            .chain(self.init_vel.iter().map(|k| k.time_ms))
            .chain(self.angle.iter().map(|k| k.time_ms))
            .max()
            .unwrap_or(0);
        if max_ms <= 0 {
            self.particle_lifetime_sec()
        } else {
            max_ms as f32 * 0.001
        }
    }

    /// Evaluates interpolated particle opacity (`0.0..=1.0`) at age `age_ms`.
    pub fn sample_alpha(&self, age_ms: f32) -> f32 {
        let raw = sample_curve_f32(&self.alpha, age_ms, |v| *v as f32).unwrap_or(255.0);
        (raw / 255.0).clamp(0.0, 1.0)
    }

    /// Evaluates interpolated particle RGB color (`0.0..=1.0` per channel) at
    /// age `age_ms`.
    pub fn sample_color(&self, age_ms: f32) -> [f32; 3] {
        if self.color.is_empty() {
            return [1.0, 1.0, 1.0];
        }
        if age_ms <= self.color[0].time_ms as f32 || self.color.len() == 1 {
            let c = self.color[0].value;
            return [
                c[0] as f32 / 255.0,
                c[1] as f32 / 255.0,
                c[2] as f32 / 255.0,
            ];
        }
        for pair in self.color.windows(2) {
            let t0 = pair[0].time_ms as f32;
            let t1 = pair[1].time_ms as f32;
            if age_ms <= t1 {
                let f = if (t1 - t0).abs() < 1e-4 {
                    1.0
                } else {
                    (age_ms - t0) / (t1 - t0)
                };
                let a = pair[0].value;
                let b = pair[1].value;
                return [
                    (a[0] as f32 + (b[0] as f32 - a[0] as f32) * f) / 255.0,
                    (a[1] as f32 + (b[1] as f32 - a[1] as f32) * f) / 255.0,
                    (a[2] as f32 + (b[2] as f32 - a[2] as f32) * f) / 255.0,
                ];
            }
        }
        let c = self.color.last().unwrap().value;
        [
            c[0] as f32 / 255.0,
            c[1] as f32 / 255.0,
            c[2] as f32 / 255.0,
        ]
    }

    /// Evaluates interpolated particle radius (world units) at age `age_ms`.
    pub fn sample_radius(&self, age_ms: f32) -> f32 {
        sample_curve_f32(&self.radius, age_ms, |v| *v)
            .unwrap_or(8.0)
            .max(0.0)
    }

    /// Evaluates step-held UV sub-rectangle `[s1, t1, s2, t2]` at age `age_ms`.
    pub fn sample_uv_rect(&self, age_ms: f32) -> [f32; 4] {
        let mut rect = [0.0, 0.0, 1.0, 1.0];
        for k in &self.texture_uv {
            if age_ms >= k.time_ms as f32 || rect == [0.0, 0.0, 1.0, 1.0] {
                rect = k.value;
            } else {
                break;
            }
        }
        rect
    }

    /// Evaluates continuous emission rate (particles/sec) at emitter time `t_ms`.
    pub fn sample_flow(&self, t_ms: f32) -> f32 {
        sample_curve_f32(&self.flow, t_ms, |v| *v)
            .unwrap_or(0.0)
            .max(0.0)
    }

    /// Evaluates `(min_vel, max_vel)` at emitter time `t_ms`.
    pub fn sample_init_vel(&self, t_ms: f32) -> (f32, f32) {
        let min_v = sample_curve_f32(&self.init_vel, t_ms, |v| v.0).unwrap_or(0.0);
        let max_v = sample_curve_f32(&self.init_vel, t_ms, |v| v.1).unwrap_or(min_v);
        (min_v.min(max_v), min_v.max(max_v))
    }

    /// Evaluates emission cone `(min_deg, max_deg)` at emitter time `t_ms`.
    pub fn sample_angle(&self, t_ms: f32) -> (f32, f32) {
        let min_a = sample_curve_f32(&self.angle, t_ms, |v| v.0).unwrap_or(0.0);
        let max_a = sample_curve_f32(&self.angle, t_ms, |v| v.1).unwrap_or(180.0);
        (min_a.min(max_a), min_a.max(max_a))
    }
}

fn sample_curve_f32<T, F>(keys: &[Keyframe<T>], t_ms: f32, extract: F) -> Option<f32>
where
    F: Fn(&T) -> f32,
{
    let first = keys.first()?;
    if t_ms <= first.time_ms as f32 || keys.len() == 1 {
        return Some(extract(&first.value));
    }
    for pair in keys.windows(2) {
        let t0 = pair[0].time_ms as f32;
        let t1 = pair[1].time_ms as f32;
        if t_ms <= t1 {
            let v0 = extract(&pair[0].value);
            let v1 = extract(&pair[1].value);
            if (t1 - t0).abs() < 1e-4 {
                return Some(v1);
            }
            let f = (t_ms - t0) / (t1 - t0);
            return Some(v0 + (v1 - v0) * f);
        }
    }
    Some(extract(&keys.last().unwrap().value))
}

/// One live simulated particle ready for billboard rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleInstance {
    pub generator_index: usize,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub radius: f32,
    pub color: [f32; 4],
    pub uv_rect: [f32; 4],
    pub rotation_rad: f32,
    pub normal_mode: NormalMode,
    pub additive: bool,
    /// Normalized `PARTICLES.dat` texture path (e.g. `Some("burst_03.png")`),
    /// or `None` for the engine's default soft circular glow sprite.
    pub texture: Option<String>,
}

/// A parsed `APD1` (`.apd`) particle definition file.
#[derive(Debug, Clone, PartialEq)]
pub struct ApdFile {
    pub generators: Vec<Generator>,
}

/// Errors returned while parsing an `.apd` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApdError {
    InvalidUtf8(String),
    MissingMagic,
    MalformedLine {
        line: usize,
        detail: String,
    },
    InvalidNumber {
        line: usize,
        field: &'static str,
        value: String,
    },
    UnknownKey {
        line: usize,
        key: String,
    },
}

impl fmt::Display for ApdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8(e) => write!(f, "invalid UTF-8: {e}"),
            Self::MissingMagic => write!(f, "missing `APD1` header magic"),
            Self::MalformedLine { line, detail } => write!(f, "line {line}: {detail}"),
            Self::InvalidNumber { line, field, value } => {
                write!(f, "line {line}: invalid {field} value `{value}`")
            }
            Self::UnknownKey { line, key } => write!(f, "line {line}: unknown APD key `{key}`"),
        }
    }
}

impl std::error::Error for ApdError {}

/// Parses a C-style integer literal (`0x`/`0X` hex, leading `0` octal, or
/// decimal) as documented in every `APD1` header.
pub fn parse_c_int(s: &str) -> Option<i64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (neg, rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix('+') {
        (false, r)
    } else {
        (false, trimmed)
    };
    let mag = if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else if rest.len() > 1 && rest.starts_with('0') {
        i64::from_str_radix(&rest[1..], 8).ok()?
    } else {
        rest.parse::<i64>().ok()?
    };
    Some(if neg { -mag } else { mag })
}

fn parse_i32_field(line: usize, field: &'static str, s: &str) -> Result<i32, ApdError> {
    parse_c_int(s)
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| ApdError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        })
}

fn parse_u32_field(line: usize, field: &'static str, s: &str) -> Result<u32, ApdError> {
    parse_c_int(s)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| ApdError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        })
}

fn parse_f32_field(line: usize, field: &'static str, s: &str) -> Result<f32, ApdError> {
    let v = s
        .trim()
        .parse::<f32>()
        .map_err(|_| ApdError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        })?;
    if !v.is_finite() {
        return Err(ApdError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        });
    }
    Ok(v)
}

impl ApdFile {
    /// Parses an `APD1` file from raw ASCII/UTF-8 bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, ApdError> {
        let text = std::str::from_utf8(bytes).map_err(|e| ApdError::InvalidUtf8(e.to_string()))?;
        Self::parse_str(text)
    }

    /// Parses an `APD1` file from a `&str`.
    pub fn parse_str(text: &str) -> Result<Self, ApdError> {
        let mut lines = text.lines().enumerate();
        let mut saw_magic = false;
        for (_, raw) in lines.by_ref() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed == "APD1" {
                saw_magic = true;
                break;
            } else {
                return Err(ApdError::MissingMagic);
            }
        }
        if !saw_magic {
            return Err(ApdError::MissingMagic);
        }

        let mut generators: Vec<Generator> = Vec::new();

        for (idx, raw_line) in lines {
            let line_no = idx + 1;
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }

            let Some((raw_key, raw_rest)) = trimmed.split_once(':') else {
                return Err(ApdError::MalformedLine {
                    line: line_no,
                    detail: format!("expected `key : value`, got `{trimmed}`"),
                });
            };
            let key = raw_key.trim();

            if key == "generator" {
                generators.push(Generator::new(raw_rest.trim().to_string()));
                continue;
            }

            let gen = generators
                .last_mut()
                .ok_or_else(|| ApdError::MalformedLine {
                    line: line_no,
                    detail: format!("`{key}` appeared before any `generator` header"),
                })?;

            if key == "gentexture" {
                let tex = raw_rest.trim();
                gen.texture_name = if tex.is_empty() {
                    None
                } else {
                    Some(tex.to_string())
                };
                continue;
            }

            let args: Vec<&str> = raw_rest.split(':').map(str::trim).collect();
            let expect_len = |n: usize| -> Result<(), ApdError> {
                if args.len() != n {
                    Err(ApdError::MalformedLine {
                        line: line_no,
                        detail: format!("`{key}` expected {n} args, got {}", args.len()),
                    })
                } else {
                    Ok(())
                }
            };

            match key {
                "genaccel" => {
                    expect_len(3)?;
                    gen.accel = [
                        parse_f32_field(line_no, "genaccel.x", args[0])?,
                        parse_f32_field(line_no, "genaccel.y", args[1])?,
                        parse_f32_field(line_no, "genaccel.z", args[2])?,
                    ];
                }
                "genblend" => {
                    expect_len(2)?;
                    gen.blend = Some((
                        parse_u32_field(line_no, "genblend.src", args[0])?,
                        parse_u32_field(line_no, "genblend.dst", args[1])?,
                    ));
                }
                "gendepth" => {
                    expect_len(2)?;
                    gen.depth = Some((
                        parse_i32_field(line_no, "gendepth.zwrite", args[0])?,
                        parse_u32_field(line_no, "gendepth.zfunc", args[1])?,
                    ));
                }
                "genflicker" => {
                    expect_len(2)?;
                    gen.flicker = Some((
                        parse_i32_field(line_no, "genflicker.amount", args[0])?,
                        parse_i32_field(line_no, "genflicker.flag", args[1])?,
                    ));
                }
                "genflowmod" => {
                    expect_len(1)?;
                    gen.flow_mod = Some(parse_i32_field(line_no, "genflowmod", args[0])?);
                }
                "genfollow" => {
                    expect_len(1)?;
                    gen.follow = Some(parse_i32_field(line_no, "genfollow", args[0])?);
                }
                "genloop" => {
                    if args.len() != 1 && args.len() != 2 {
                        return Err(ApdError::MalformedLine {
                            line: line_no,
                            detail: format!("`genloop` expected 1 or 2 args, got {}", args.len()),
                        });
                    }
                    let enabled = parse_i32_field(line_no, "genloop.enabled", args[0])?;
                    let delay = if args.len() == 2 {
                        parse_i32_field(line_no, "genloop.delay", args[1])?
                    } else {
                        0
                    };
                    gen.loop_ctrl = Some((enabled, delay));
                }
                "gennorm" => {
                    expect_len(1)?;
                    gen.normal_mode =
                        NormalMode::from_i32(parse_i32_field(line_no, "gennorm", args[0])?);
                }
                "genrandloop" => {
                    expect_len(2)?;
                    gen.rand_loop = Some((
                        parse_i32_field(line_no, "genrandloop.min", args[0])?,
                        parse_i32_field(line_no, "genrandloop.max", args[1])?,
                    ));
                }
                "genresist" => {
                    expect_len(1)?;
                    gen.resist = parse_f32_field(line_no, "genresist", args[0])?;
                }
                "genrotate" => {
                    expect_len(3)?;
                    gen.rotate = [
                        parse_f32_field(line_no, "genrotate.x", args[0])?,
                        parse_f32_field(line_no, "genrotate.y", args[1])?,
                        parse_f32_field(line_no, "genrotate.z", args[2])?,
                    ];
                }
                "genvartime" => {
                    expect_len(1)?;
                    gen.var_time = Some(parse_f32_field(line_no, "genvartime", args[0])?);
                }
                "genvol" => {
                    if args.len() != 3 && args.len() != 4 {
                        return Err(ApdError::MalformedLine {
                            line: line_no,
                            detail: format!("`genvol` expected 3 or 4 args, got {}", args.len()),
                        });
                    }
                    let v = [
                        parse_f32_field(line_no, "genvol.x", args[0])?,
                        parse_f32_field(line_no, "genvol.y", args[1])?,
                        parse_f32_field(line_no, "genvol.z", args[2])?,
                    ];
                    let flags = if args.len() == 4 {
                        parse_i32_field(line_no, "genvol.flags", args[3])?
                    } else {
                        0
                    };
                    gen.volume = Some((v, flags));
                }
                "alpha" => {
                    expect_len(3)?;
                    gen.alpha.push(Keyframe {
                        time_ms: parse_i32_field(line_no, "alpha.time", args[0])?,
                        flags: parse_u32_field(line_no, "alpha.flags", args[1])?,
                        value: parse_u32_field(line_no, "alpha.value", args[2])?,
                    });
                }
                "color" => {
                    expect_len(3)?;
                    let rgb = parse_u32_field(line_no, "color.rgb", args[2])?;
                    gen.color.push(Keyframe {
                        time_ms: parse_i32_field(line_no, "color.time", args[0])?,
                        flags: parse_u32_field(line_no, "color.flags", args[1])?,
                        value: [
                            ((rgb >> 16) & 0xFF) as u8,
                            ((rgb >> 8) & 0xFF) as u8,
                            (rgb & 0xFF) as u8,
                        ],
                    });
                }
                "radius" => {
                    expect_len(3)?;
                    gen.radius.push(Keyframe {
                        time_ms: parse_i32_field(line_no, "radius.time", args[0])?,
                        flags: parse_u32_field(line_no, "radius.flags", args[1])?,
                        value: parse_f32_field(line_no, "radius.value", args[2])?,
                    });
                }
                "texture" => {
                    expect_len(6)?;
                    gen.texture_uv.push(Keyframe {
                        time_ms: parse_i32_field(line_no, "texture.time", args[0])?,
                        flags: parse_u32_field(line_no, "texture.flags", args[1])?,
                        value: [
                            parse_f32_field(line_no, "texture.s1", args[2])?,
                            parse_f32_field(line_no, "texture.t1", args[3])?,
                            parse_f32_field(line_no, "texture.s2", args[4])?,
                            parse_f32_field(line_no, "texture.t2", args[5])?,
                        ],
                    });
                }
                "flow" => {
                    expect_len(3)?;
                    gen.flow.push(Keyframe {
                        time_ms: parse_i32_field(line_no, "flow.time", args[0])?,
                        flags: parse_u32_field(line_no, "flow.flags", args[1])?,
                        value: parse_f32_field(line_no, "flow.rate", args[2])?,
                    });
                }
                "burst" => {
                    expect_len(3)?;
                    gen.burst.push(Keyframe {
                        time_ms: parse_i32_field(line_no, "burst.time", args[0])?,
                        flags: parse_u32_field(line_no, "burst.flags", args[1])?,
                        value: parse_u32_field(line_no, "burst.count", args[2])?,
                    });
                }
                "initvel" => {
                    expect_len(4)?;
                    gen.init_vel.push(Keyframe {
                        time_ms: parse_i32_field(line_no, "initvel.time", args[0])?,
                        flags: parse_u32_field(line_no, "initvel.flags", args[1])?,
                        value: (
                            parse_f32_field(line_no, "initvel.min", args[2])?,
                            parse_f32_field(line_no, "initvel.max", args[3])?,
                        ),
                    });
                }
                "angle" => {
                    expect_len(4)?;
                    gen.angle.push(Keyframe {
                        time_ms: parse_i32_field(line_no, "angle.time", args[0])?,
                        flags: parse_u32_field(line_no, "angle.flags", args[1])?,
                        value: (
                            parse_f32_field(line_no, "angle.min", args[2])?,
                            parse_f32_field(line_no, "angle.max", args[3])?,
                        ),
                    });
                }
                other => {
                    return Err(ApdError::UnknownKey {
                        line: line_no,
                        key: other.to_string(),
                    });
                }
            }
        }

        Ok(Self { generators })
    }

    /// Deterministically simulates every generator in this `.apd` at `origin`
    /// from `t = 0` up to `time_sec`, returning all currently-alive particles
    /// ready to be rendered as billboards.
    pub fn sample_particles(
        &self,
        origin: [f32; 3],
        time_sec: f32,
        seed: u64,
    ) -> Vec<ParticleInstance> {
        let mut out = Vec::new();
        if time_sec < 0.0 || !time_sec.is_finite() {
            return out;
        }

        const SIM_DT: f32 = 1.0 / 60.0;
        const MAX_PARTICLES_PER_GEN: usize = 512;

        for (gen_idx, gen) in self.generators.iter().enumerate() {
            let base_life = gen.particle_lifetime_sec().max(0.05);
            let cycle_dur = gen.emitter_duration_sec().max(0.05);
            let loops = gen.loop_ctrl.is_some_and(|(e, _)| e != 0) || gen.rand_loop.is_some();
            let tex = gen.texture_archive_path();
            let additive = gen.is_additive();

            let mut rng = SplitMix64(
                seed ^ ((gen_idx as u64)
                    .wrapping_add(1)
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            );

            // Collect spawn timestamps `(spawn_time_sec, emitter_local_ms)` up to `time_sec`.
            let mut spawns: Vec<(f32, f32)> = Vec::new();

            // 1. Discrete bursts (repeated per cycle if looping).
            let max_cycles = if loops {
                ((time_sec / cycle_dur).floor() as usize + 1).min(32)
            } else {
                1
            };
            for cycle in 0..max_cycles {
                let cycle_start = cycle as f32 * cycle_dur;
                for bk in &gen.burst {
                    let t_spawn = cycle_start + bk.time_ms.max(0) as f32 * 0.001;
                    if t_spawn <= time_sec && time_sec - t_spawn <= base_life * 2.5 {
                        for _ in 0..bk.value.min(256) {
                            spawns.push((t_spawn, bk.time_ms.max(0) as f32));
                            if spawns.len() >= MAX_PARTICLES_PER_GEN {
                                break;
                            }
                        }
                    }
                }
            }

            // 2. Continuous flow integration across [0, time_sec].
            let mut flow_accum = 0.0f32;
            let steps = ((time_sec / SIM_DT).ceil() as usize).min(60 * 30);
            for step in 0..steps {
                let t = step as f32 * SIM_DT;
                if !loops && t > cycle_dur {
                    break;
                }
                let local_t = if loops { t % cycle_dur } else { t };
                let local_ms = local_t * 1000.0;
                let rate = gen.sample_flow(local_ms).min(400.0);
                flow_accum += rate * SIM_DT;
                while flow_accum >= 1.0 {
                    flow_accum -= 1.0;
                    if time_sec - t <= base_life * 2.5 {
                        spawns.push((t, local_ms));
                    }
                    if spawns.len() >= MAX_PARTICLES_PER_GEN * 2 {
                        break;
                    }
                }
            }

            // Evaluate each spawned particle at `time_sec`.
            let mut emitted_alive = 0usize;
            for (t_spawn, local_ms) in spawns {
                let var_scale = match gen.var_time {
                    Some(v) if v > 0.0 => 1.0 + (rng.next_f32() - 0.5) * v.min(1.5) * 0.5,
                    _ => 1.0,
                };
                let life = (base_life * var_scale).max(0.05);
                let age = time_sec - t_spawn;
                if age < 0.0 || age > life {
                    // Still consume deterministic RNG draws per spawn for stability.
                    let _ = (
                        rng.next_f32(),
                        rng.next_f32(),
                        rng.next_f32(),
                        rng.next_f32(),
                        rng.next_f32(),
                        rng.next_f32(),
                    );
                    continue;
                }

                // Sample emission direction within cone [min_deg, max_deg] from +Z.
                let (min_deg, max_deg) = gen.sample_angle(local_ms);
                let cos_max = max_deg.clamp(0.0, 180.0).to_radians().cos();
                let cos_min = min_deg.clamp(0.0, 180.0).to_radians().cos();
                let cos_theta = cos_max + (cos_min - cos_max) * rng.next_f32();
                let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
                let phi = rng.next_f32() * std::f32::consts::TAU;
                let dir = [sin_theta * phi.cos(), sin_theta * phi.sin(), cos_theta];

                let (v_min, v_max) = gen.sample_init_vel(local_ms);
                let speed = v_min + (v_max - v_min) * rng.next_f32();
                let v0 = [dir[0] * speed, dir[1] * speed, dir[2] * speed];

                // Spawn volume offset.
                let offset = match gen.volume {
                    Some((vol, _)) => [
                        (rng.next_f32() * 2.0 - 1.0) * vol[0] * 0.5,
                        (rng.next_f32() * 2.0 - 1.0) * vol[1] * 0.5,
                        (rng.next_f32() * 2.0 - 1.0) * vol[2] * 0.5,
                    ],
                    None => {
                        let _ = (rng.next_f32(), rng.next_f32(), rng.next_f32());
                        [0.0; 3]
                    }
                };

                // Integrate position and velocity under constant acceleration + drag.
                let drag = gen.resist.max(0.0);
                let (pos, vel) = if drag > 1e-4 {
                    let e = (-drag * age).exp();
                    let inv_d = 1.0 / drag;
                    let k = (1.0 - e) * inv_d;
                    let p = [
                        origin[0] + offset[0] + v0[0] * k + gen.accel[0] * (age - k) * inv_d,
                        origin[1] + offset[1] + v0[1] * k + gen.accel[1] * (age - k) * inv_d,
                        origin[2] + offset[2] + v0[2] * k + gen.accel[2] * (age - k) * inv_d,
                    ];
                    let v = [
                        v0[0] * e + gen.accel[0] * k,
                        v0[1] * e + gen.accel[1] * k,
                        v0[2] * e + gen.accel[2] * k,
                    ];
                    (p, v)
                } else {
                    let half_t2 = 0.5 * age * age;
                    let p = [
                        origin[0] + offset[0] + v0[0] * age + gen.accel[0] * half_t2,
                        origin[1] + offset[1] + v0[1] * age + gen.accel[1] * half_t2,
                        origin[2] + offset[2] + v0[2] * age + gen.accel[2] * half_t2,
                    ];
                    let v = [
                        v0[0] + gen.accel[0] * age,
                        v0[1] + gen.accel[1] * age,
                        v0[2] + gen.accel[2] * age,
                    ];
                    (p, v)
                };

                // Map particle age into the generator's curve timeline.
                let curve_ms = (age / life) * base_life * 1000.0;
                let alpha = gen.sample_alpha(curve_ms);
                let radius = gen.sample_radius(curve_ms);
                if alpha <= 0.004 || radius <= 0.01 {
                    continue;
                }
                let rgb = gen.sample_color(curve_ms);
                let uv_rect = gen.sample_uv_rect(curve_ms);
                let rot_speed = gen.rotate[2];
                let rotation_rad = (rot_speed * age).to_radians();

                out.push(ParticleInstance {
                    generator_index: gen_idx,
                    position: pos,
                    velocity: vel,
                    radius,
                    color: [rgb[0], rgb[1], rgb[2], alpha],
                    uv_rect,
                    rotation_rad,
                    normal_mode: gen.normal_mode,
                    additive,
                    texture: tex.clone(),
                });
                emitted_alive += 1;
                if emitted_alive >= MAX_PARTICLES_PER_GEN {
                    break;
                }
            }
        }

        out
    }
}

/// Tiny deterministic SplitMix64 PRNG so particle simulation has zero external
/// dependencies and reproduces identically across runs/platforms.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }
}
