//! Parser and timeline evaluator for Anachronox's **Cinemachronox** `.s`
//! scene/cinematic script format (stored inside `SCRIPTS.dat`, 1,617 files
//! totaling 37,539,418 bytes decompressed).
//!
//! Anachronox's cutscenes, ambient NPC/creature paths (`ambi_*.s`), battle
//! intros/attacks, and scripted camera sequences are authored in Ion Storm's
//! in-engine **Cinemachronox** timeline editor and exported as plaintext ASCII
//! `.s` files.
//!
//! This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat`
//! directly — callers extract `.s` entries from `SCRIPTS.dat` and hand them to
//! [`ScriptFile::parse`] (or [`CineScript::parse`] for Cinemachronox scripts).
//!
//! # Corpus structure (confirmed across all 1,617/1,617 retail `.s` files)
//!
//! - **1,616 / 1,617 files** are **Cinemachronox Version 3** scripts (pure
//!   ASCII, 0 non-ASCII bytes across all 37.5 MB, 1,616 blocks, 566,558 paths,
//!   211,722 nodes):
//!   - `v15` (1 file, `battle\intro\intro_battle1.s`): 50 actor groups × 4
//!     paths + 3 global paths = **203 paths**
//!   - `v16` (24 files): 50 actor groups × 4 paths + 3 global paths = **203
//!     paths**
//!   - `v17` (2 files, `audition.s`, `battle\monster_0_death.s`): 70 actor
//!     groups × 4 paths + 3 global paths = **283 paths**
//!   - `v18` (1,589 files): 70 actor groups × 5 paths (adding `Scale`) + 3
//!     global paths = **353 paths**
//! - **1 / 1,617 file** (`battle\codebattlesounds.s`, 197 lines) is a plain
//!   newline-delimited list of `soundonce=<wav_path>` precache commands rather
//!   than a Cinemachronox timeline file — represented as
//!   [`ScriptFile::CommandList`].
//!
//! # Cinemachronox Version 3 text layout
//!
//! Lines starting with `#` are comments (the generator prints its own schema
//! header at the top of every file). Blank lines are ignored. Non-comment
//! records are:
//!
//! ```text
//! cineid:<u32>                             (optional; present in 1,168/1,616 files)
//! interrupt                                (optional top-level flag; present in 523/1,616 files)
//! script:<name>:<version>:<blockcount>
//! block:<name>:<hex_flags_u32>
//!   path:<order>:<name>:<type>:<hex_flags>:<timeofs>:<maxlen>:<argb_hex>:<count>
//!     node:<type>:<hex_flags>:<timelen>:<payload...>
//! ```
//!
//! Every actor/camera group in a block consists of 4 (`v15`–`v17`) or 5 (`v18`)
//! consecutive parallel paths, followed by 3 unique global paths at the end of
//! the block (`Global Cmd` [type 4], `FOV` [type 7], `Director` [type 6]):
//!
//! | Type | Track role | `node:<type>:...` payload after `<flags>:<timelen>:` | Retail nodes |
//! | ---: | --- | --- | ---: |
//! | `2` | `Cubic3D` position spline | `<x y z>:<tx ty tz>:<param_f32>:<label>` | 92,636 |
//! | `3` | `Roll` 1D angle spline | `<value_f32>:<tangent_f32>:<label>` | 16,546 |
//! | `4` | `Cmd` command string | `<raw command text>` (semicolon-separated verbs) | 72,747 |
//! | `6` | `Focus` / `Director` target | `<target_i32>:<label>` | 14,347 |
//! | `7` | `FOV` 1D camera FOV spline | `<fov_deg_f32>:<tangent_f32>:<label>` | 4,656 |
//! | `8` | `Scale3D` 3D scale spline | `<sx sy sz>:<tx ty tz>:<param_f32>:<label>` | 10,790 |
//!
//! # Confirmed details & quirks
//!
//! - **Cubic Hermite tangents are velocities (units/sec)**: confirmed
//!   arithmetically across consecutive position keyframes in `ambi_baltown.s`
//!   (e.g. `Δy = +76.42` over `Δt = 0.5s` gives `~153 u/s` and stored tangent
//!   `ty = 185.4`; `Δy = +233.7` over `Δt = 1.6s` gives `~146 u/s` and stored
//!   tangent `ty = 151.2`). [`CinePath::sample_vec3`] and
//!   [`CinePath::sample_scalar`] therefore evaluate standard cubic Hermite
//!   interpolation scaling `m0`/`m1` by segment duration `dt`.
//! - **69 retail paths have mismatched `declared_count` headers** (e.g.
//!   `ambi_commiteon.s` path 18 declares `count = 1` with 0 following nodes;
//!   `limbus_scene86a_*.s` paths 300/303/304 declare `count = 0` with 1–3
//!   following nodes). The parser records [`CinePath::declared_count`] as
//!   written and collects every actual `node:` line until the next
//!   `path:`/`block:`/EOF.
//! - **Node labels**: `"#"` denotes an unnamed node (mapped to `None`); any
//!   other non-empty trailing string (such as `"START"`, `"END"`,
//!   `"spikehere"`, or `"0"` on `Scale3D` nodes) is preserved in `Some(...)`.
//! - **Flag fields & node `param` (decoded across all 1,617 files)**:
//!   - **`block.flags` is always `0`** (1,616/1,616 blocks) and
//!     **`node.flags` is always `0`** (211,722/211,722 nodes) — both
//!     reserved/unused in the retail corpus.
//! - **`path.flags`** takes only 10 distinct values corpus-wide
//!   (`0x00`, `0x04`, `0x08`, `0x10`, `0x20`, `0x40`, `0x44`, `0x48`,
//!   `0x50`, `0x60`):
//!   - bit 2 (`0x04`, [`PATH_FLAG_GLOBAL`]) is an exact global-track
//!     marker: set on all 4,848 trailing global paths, on no actor path.
//!   - bit 6 (`0x40`, [`PATH_FLAG_ACTIVE`]) marks active/enabled paths:
//!     42,826/42,842 paths carrying it have nodes; 9,882 non-empty paths
//!     lack it (disabled tracks retaining stale keyframes — Roll tracks
//!     in battle/other scripts most often, while ambient scripts agree
//!     at 98.5%). It is per-path, not group-uniform (18,271 mixed
//!     groups). The evaluator does not consult it (see
//!     [`CinePath::is_active`]).
//!   - bits 3/4/5 (`0x08`/`0x10`/`0x20`) are mutually exclusive one-hot
//!     editor flags on 227/149/364 paths, never combined with each
//!     other. They concentrate on specific authored paths (`0x20`:
//!     `F` focus and `CAM n` paths, `max_len > 0` on 351/352 non-empty
//!     paths with median 61.9 vs 57.8% for normal non-empty paths;
//!     `0x10`: `Cam1 Focus` ×128; `0x08`: ambient `Roll control` /
//!     `Entity commander` paths). Exact semantics unpinned — preserved
//!     verbatim in `flags`.
//! - **Cubic3D `param`** is a small-integer enum stored as `f32`: values
//!   are exactly `{0,1,2,3,4,5,6,7}` (60,521 / 3,822 / 6,185 / 788 / 56 /
//!   11,967 / 8,464 / 833 nodes), mostly constant along a path
//!   (same-as-previous rate 76–100% by value). No tangent formula
//!   correlates with it (zero / segment-velocity / Catmull-Rom /
//!   neighbor tangents all match at baseline rates for every value),
//!   and next-value equality ("hold" keyframes) is only weakly elevated
//!   (24–30% vs 16.6% for `param=0`). **Scale3D `param` is always `0`**
//!   (10,790/10,790). The enum's editor meaning is unpinned; the
//!   evaluator ignores it and uses stored tangents as written.

use std::fmt;

/// Any `.s` entry parsed from `SCRIPTS.dat`.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptFile {
    /// A Cinemachronox Version 3 timeline script (1,616 / 1,617 retail files).
    Cinemachronox(CineScript),
    /// A plain newline-delimited command list (1 / 1,617 retail files:
    /// `battle\codebattlesounds.s`, 197 `soundonce=...` lines).
    CommandList(Vec<String>),
}

impl ScriptFile {
    /// Parses raw bytes of any `.s` file from `SCRIPTS.dat`.
    pub fn parse(bytes: &[u8]) -> Result<Self, ScriptError> {
        let text =
            std::str::from_utf8(bytes).map_err(|e| ScriptError::InvalidUtf8(e.to_string()))?;
        Self::parse_str(text)
    }

    /// Parses an already-decoded UTF-8 `.s` script.
    pub fn parse_str(text: &str) -> Result<Self, ScriptError> {
        let first_non_empty = text.lines().map(str::trim).find(|l| !l.is_empty());
        let is_cinemachronox = first_non_empty.is_some_and(|l| {
            l.starts_with("# Script file for Cinemachronox")
                || l.starts_with("cineid:")
                || l.starts_with("script:")
                || l == "interrupt"
        });
        if is_cinemachronox {
            Ok(Self::Cinemachronox(CineScript::parse_str(text)?))
        } else {
            let lines: Vec<String> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(ToString::to_string)
                .collect();
            Ok(Self::CommandList(lines))
        }
    }

    /// Returns the inner [`CineScript`] if this file is a Cinemachronox script.
    pub fn as_cinemachronox(&self) -> Option<&CineScript> {
        match self {
            Self::Cinemachronox(s) => Some(s),
            Self::CommandList(_) => None,
        }
    }
}

/// A parsed Cinemachronox Version 3 script.
#[derive(Debug, Clone, PartialEq)]
pub struct CineScript {
    /// Optional numeric ID (`cineid:<u32>`), present in 1,168 / 1,616 retail files.
    pub cineid: Option<u32>,
    /// Whether the top-level `interrupt` flag is present (523 / 1,616 retail files).
    pub interrupt: bool,
    pub name: String,
    /// Script schema version (`15`, `16`, `17`, or `18` across retail files).
    pub version: u32,
    pub declared_blocks: usize,
    pub blocks: Vec<CineBlock>,
}

/// One `block:<name>:<flags>` section inside a [`CineScript`].
#[derive(Debug, Clone, PartialEq)]
pub struct CineBlock {
    pub name: String,
    /// Always `0` across all 1,616 retail blocks (reserved/unused).
    pub flags: u32,
    pub paths: Vec<CinePath>,
}

/// Track/node type tag in Cinemachronox (`2`, `3`, `4`, `6`, `7`, `8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathKind {
    /// Type `2`: 3D position cubic Hermite spline.
    Cubic3D,
    /// Type `3`: 1D roll angle cubic Hermite spline.
    Roll,
    /// Type `4`: Semicolon-separated command string track.
    Command,
    /// Type `6`: Integer target / director track.
    Focus,
    /// Type `7`: 1D camera field-of-view cubic Hermite spline.
    Fov,
    /// Type `8`: 3D scale cubic Hermite spline (added in script version 18).
    Scale3D,
    /// Any other numeric type tag (none observed across the 1,616 retail files).
    Other(u32),
}

impl PathKind {
    pub fn from_u32(v: u32) -> Self {
        match v {
            2 => Self::Cubic3D,
            3 => Self::Roll,
            4 => Self::Command,
            6 => Self::Focus,
            7 => Self::Fov,
            8 => Self::Scale3D,
            other => Self::Other(other),
        }
    }

    pub fn as_u32(self) -> u32 {
        match self {
            Self::Cubic3D => 2,
            Self::Roll => 3,
            Self::Command => 4,
            Self::Focus => 6,
            Self::Fov => 7,
            Self::Scale3D => 8,
            Self::Other(v) => v,
        }
    }
}

/// `path.flags` bit 2: this path is one of the block's three trailing
/// global tracks (`Global Cmd` / `FOV` / `Director`). Confirmed as an
/// exact biconditional across all 566,558 retail paths: set on all
/// 4,848 global paths, on no actor path.
pub const PATH_FLAG_GLOBAL: u32 = 0x04;

/// `path.flags` bit 6: path is active/enabled (editor toggle). 42,826
/// of the 42,842 paths carrying it have nodes (99.96%), while 9,882
/// non-empty paths lack it (stale content on disabled tracks; Roll
/// tracks and battle scripts show the highest rates, ambient scripts
/// agree at 98.5%). See [`CinePath::is_active`].
pub const PATH_FLAG_ACTIVE: u32 = 0x40;

/// One `path:...` track inside a [`CineBlock`].
#[derive(Debug, Clone, PartialEq)]
pub struct CinePath {
    pub order: u32,
    pub name: String,
    pub kind: PathKind,
    /// Track flags: bit 2 = global track ([`PATH_FLAG_GLOBAL`]), bit 6 =
    /// active/enabled ([`PATH_FLAG_ACTIVE`]); bits 3/4/5 are rare
    /// mutually-exclusive editor flags with unpinned semantics. See the
    /// module docs for the full distribution.
    pub flags: u32,
    pub time_offset: f32,
    pub max_len: f32,
    /// ARGB hex editor display color (e.g. `0xffff00ff`).
    pub color: u32,
    /// Node count declared in the `path:` header (may differ from
    /// `nodes.len()` in 69 retail paths).
    pub declared_count: usize,
    pub nodes: Vec<CineNode>,
}

/// One `node:...` keyframe on a [`CinePath`].
#[derive(Debug, Clone, PartialEq)]
pub struct CineNode {
    /// Always `0` across all 211,722 retail nodes (reserved/unused).
    pub flags: u32,
    /// Delta time in seconds from the preceding node on this path.
    pub time_len: f32,
    pub data: NodeData,
}

/// Typed keyframe payload for a [`CineNode`].
#[derive(Debug, Clone, PartialEq)]
pub enum NodeData {
    /// Type `2`: 3D world-space position + velocity tangent (units/sec).
    Cubic3D {
        value: [f32; 3],
        tangent: [f32; 3],
        /// Small-integer editor enum stored as `f32` (exactly
        /// `0.0..=7.0` across the corpus); semantics unpinned and
        /// ignored by the evaluator. See module docs.
        param: f32,
        label: Option<String>,
    },
    /// Type `3`: 1D roll angle (degrees) + velocity tangent (deg/sec).
    Roll {
        value: f32,
        tangent: f32,
        label: Option<String>,
    },
    /// Type `4`: raw semicolon-separated Cinemachronox command string.
    Command(String),
    /// Type `6`: integer target/director group index.
    Focus { target: i32, label: Option<String> },
    /// Type `7`: 1D camera FOV (degrees) + velocity tangent (deg/sec).
    Fov {
        value: f32,
        tangent: f32,
        label: Option<String>,
    },
    /// Type `8`: 3D scale vector + velocity tangent (units/sec).
    Scale3D {
        value: [f32; 3],
        tangent: [f32; 3],
        /// Always `0.0` across all 10,790 retail Scale3D nodes (the
        /// field position Cubic3D uses for its enum; unused here).
        param: f32,
        label: Option<String>,
    },
}

impl NodeData {
    /// Returns the [`PathKind`] corresponding to this node payload.
    pub fn kind(&self) -> PathKind {
        match self {
            Self::Cubic3D { .. } => PathKind::Cubic3D,
            Self::Roll { .. } => PathKind::Roll,
            Self::Command(_) => PathKind::Command,
            Self::Focus { .. } => PathKind::Focus,
            Self::Fov { .. } => PathKind::Fov,
            Self::Scale3D { .. } => PathKind::Scale3D,
        }
    }

    /// For [`NodeData::Command`], splits the raw string on `;`, trimming
    /// whitespace and skipping empty/comment (`#...`) segments.
    pub fn commands(&self) -> impl Iterator<Item = &str> {
        let raw = match self {
            Self::Command(s) => s.as_str(),
            _ => "",
        };
        raw.split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with('#'))
    }
}

/// Borrowed view of one actor/camera track group inside a [`CineBlock`]
/// (4 tracks in `v15`–`v17`, 5 tracks including `scale` in `v18`).
#[derive(Debug, Clone, Copy)]
pub struct ActorGroup<'a> {
    pub index: usize,
    pub position: &'a CinePath,
    pub roll: &'a CinePath,
    pub focus: &'a CinePath,
    pub cmd: &'a CinePath,
    pub scale: Option<&'a CinePath>,
}

impl<'a> ActorGroup<'a> {
    /// Returns `true` if any track in this group contains at least one node.
    pub fn is_active(&self) -> bool {
        !self.position.nodes.is_empty()
            || !self.roll.nodes.is_empty()
            || !self.focus.nodes.is_empty()
            || !self.cmd.nodes.is_empty()
            || self.scale.is_some_and(|s| !s.nodes.is_empty())
    }
}

/// Errors returned while parsing a `.s` script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    InvalidUtf8(String),
    MalformedLine {
        line: usize,
        detail: String,
    },
    InvalidNumber {
        line: usize,
        field: &'static str,
        value: String,
    },
    MissingHeader,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8(e) => write!(f, "invalid UTF-8: {e}"),
            Self::MalformedLine { line, detail } => write!(f, "line {line}: {detail}"),
            Self::InvalidNumber { line, field, value } => {
                write!(f, "line {line}: invalid {field} value `{value}`")
            }
            Self::MissingHeader => write!(f, "missing `script:` header"),
        }
    }
}

impl std::error::Error for ScriptError {}

fn parse_u32(line: usize, field: &'static str, s: &str) -> Result<u32, ScriptError> {
    s.trim()
        .parse::<u32>()
        .map_err(|_| ScriptError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        })
}

fn parse_i32(line: usize, field: &'static str, s: &str) -> Result<i32, ScriptError> {
    s.trim()
        .parse::<i32>()
        .map_err(|_| ScriptError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        })
}

fn parse_hex_u32(line: usize, field: &'static str, s: &str) -> Result<u32, ScriptError> {
    u32::from_str_radix(s.trim(), 16).map_err(|_| ScriptError::InvalidNumber {
        line,
        field,
        value: s.to_string(),
    })
}

fn parse_f32(line: usize, field: &'static str, s: &str) -> Result<f32, ScriptError> {
    let v = s
        .trim()
        .parse::<f32>()
        .map_err(|_| ScriptError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        })?;
    if !v.is_finite() {
        return Err(ScriptError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        });
    }
    Ok(v)
}

fn parse_vec3(line: usize, field: &'static str, s: &str) -> Result<[f32; 3], ScriptError> {
    let mut parts = s.split_whitespace();
    let x = parts.next().ok_or_else(|| ScriptError::InvalidNumber {
        line,
        field,
        value: s.to_string(),
    })?;
    let y = parts.next().ok_or_else(|| ScriptError::InvalidNumber {
        line,
        field,
        value: s.to_string(),
    })?;
    let z = parts.next().ok_or_else(|| ScriptError::InvalidNumber {
        line,
        field,
        value: s.to_string(),
    })?;
    if parts.next().is_some() {
        return Err(ScriptError::InvalidNumber {
            line,
            field,
            value: s.to_string(),
        });
    }
    Ok([
        parse_f32(line, field, x)?,
        parse_f32(line, field, y)?,
        parse_f32(line, field, z)?,
    ])
}

fn parse_label(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed == "#" {
        None
    } else {
        Some(trimmed.to_string())
    }
}

impl CineScript {
    /// Parses a Cinemachronox Version 3 script from raw ASCII/UTF-8 bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, ScriptError> {
        let text =
            std::str::from_utf8(bytes).map_err(|e| ScriptError::InvalidUtf8(e.to_string()))?;
        Self::parse_str(text)
    }

    /// Parses a Cinemachronox Version 3 script from a `&str`.
    pub fn parse_str(text: &str) -> Result<Self, ScriptError> {
        let mut cineid: Option<u32> = None;
        let mut interrupt = false;
        let mut script_header: Option<(String, u32, usize)> = None;
        let mut blocks: Vec<CineBlock> = Vec::new();

        for (idx, raw_line) in text.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if trimmed == "interrupt" {
                interrupt = true;
                continue;
            }

            let Some((kw, rest)) = trimmed.split_once(':') else {
                return Err(ScriptError::MalformedLine {
                    line: line_no,
                    detail: format!("unexpected line `{trimmed}`"),
                });
            };

            match kw {
                "cineid" => {
                    cineid = Some(parse_u32(line_no, "cineid", rest)?);
                }
                "script" => {
                    // Format: script:<name>:<version>:<blockcount>
                    // Parse from the right so colons inside <name> would remain intact.
                    let (before_blocks, blocks_str) =
                        rest.rsplit_once(':')
                            .ok_or_else(|| ScriptError::MalformedLine {
                                line: line_no,
                                detail: format!("malformed script header `{trimmed}`"),
                            })?;
                    let (name, ver_str) = before_blocks.rsplit_once(':').ok_or_else(|| {
                        ScriptError::MalformedLine {
                            line: line_no,
                            detail: format!("malformed script header `{trimmed}`"),
                        }
                    })?;
                    let version = parse_u32(line_no, "script.version", ver_str)?;
                    let declared_blocks =
                        parse_u32(line_no, "script.blockcount", blocks_str)? as usize;
                    script_header = Some((name.to_string(), version, declared_blocks));
                }
                "block" => {
                    let (name, flags_str) =
                        rest.rsplit_once(':')
                            .ok_or_else(|| ScriptError::MalformedLine {
                                line: line_no,
                                detail: format!("malformed block header `{trimmed}`"),
                            })?;
                    let flags = parse_hex_u32(line_no, "block.flags", flags_str)?;
                    blocks.push(CineBlock {
                        name: name.to_string(),
                        flags,
                        paths: Vec::new(),
                    });
                }
                "path" => {
                    let block = blocks
                        .last_mut()
                        .ok_or_else(|| ScriptError::MalformedLine {
                            line: line_no,
                            detail: "path encountered before any block header".to_string(),
                        })?;
                    // order : name : type : flags : timeofs : maxlen : color : count
                    let parts: Vec<&str> = rest.split(':').collect();
                    if parts.len() != 8 {
                        return Err(ScriptError::MalformedLine {
                            line: line_no,
                            detail: format!(
                                "expected 8 colon-separated path fields, got {}",
                                parts.len()
                            ),
                        });
                    }
                    let order = parse_u32(line_no, "path.order", parts[0])?;
                    let name = parts[1].to_string();
                    let kind = PathKind::from_u32(parse_u32(line_no, "path.type", parts[2])?);
                    let flags = parse_hex_u32(line_no, "path.flags", parts[3])?;
                    let time_offset = parse_f32(line_no, "path.timeofs", parts[4])?;
                    let max_len = parse_f32(line_no, "path.maxlen", parts[5])?;
                    let color = parse_hex_u32(line_no, "path.color", parts[6])?;
                    let declared_count = parse_u32(line_no, "path.count", parts[7])? as usize;
                    block.paths.push(CinePath {
                        order,
                        name,
                        kind,
                        flags,
                        time_offset,
                        max_len,
                        color,
                        declared_count,
                        nodes: Vec::new(),
                    });
                }
                "node" => {
                    let path = blocks
                        .last_mut()
                        .and_then(|b| b.paths.last_mut())
                        .ok_or_else(|| ScriptError::MalformedLine {
                            line: line_no,
                            detail: "node encountered before any path header".to_string(),
                        })?;
                    let node = parse_node(line_no, rest)?;
                    path.nodes.push(node);
                }
                other => {
                    return Err(ScriptError::MalformedLine {
                        line: line_no,
                        detail: format!("unknown record keyword `{other}`"),
                    });
                }
            }
        }

        let (name, version, declared_blocks) = script_header.ok_or(ScriptError::MissingHeader)?;
        Ok(Self {
            cineid,
            interrupt,
            name,
            version,
            declared_blocks,
            blocks,
        })
    }

    /// Convenience accessor for the first block (every retail Cinemachronox
    /// script contains 1 block).
    pub fn primary_block(&self) -> Option<&CineBlock> {
        self.blocks.first()
    }
}

fn parse_node(line_no: usize, rest: &str) -> Result<CineNode, ScriptError> {
    let (ty_str, after_ty) = rest
        .split_once(':')
        .ok_or_else(|| ScriptError::MalformedLine {
            line: line_no,
            detail: format!("malformed node `{rest}`"),
        })?;
    let ty = parse_u32(line_no, "node.type", ty_str)?;
    let (flags_str, after_flags) =
        after_ty
            .split_once(':')
            .ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: format!("malformed node flags `{rest}`"),
            })?;
    let flags = parse_hex_u32(line_no, "node.flags", flags_str)?;
    let (time_str, payload) =
        after_flags
            .split_once(':')
            .ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: format!("malformed node timelen `{rest}`"),
            })?;
    let time_len = parse_f32(line_no, "node.timelen", time_str)?;

    let data = match ty {
        4 => NodeData::Command(payload.to_string()),
        2 | 8 => {
            let mut parts = payload.splitn(4, ':');
            let v_str = parts.next().ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: "missing vec3 value".to_string(),
            })?;
            let t_str = parts.next().ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: "missing vec3 tangent".to_string(),
            })?;
            let p_str = parts.next().ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: "missing spline param".to_string(),
            })?;
            let lbl_str = parts.next().ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: "missing node label".to_string(),
            })?;
            let value = parse_vec3(line_no, "node.value", v_str)?;
            let tangent = parse_vec3(line_no, "node.tangent", t_str)?;
            let param = parse_f32(line_no, "node.param", p_str)?;
            let label = parse_label(lbl_str);
            if ty == 2 {
                NodeData::Cubic3D {
                    value,
                    tangent,
                    param,
                    label,
                }
            } else {
                NodeData::Scale3D {
                    value,
                    tangent,
                    param,
                    label,
                }
            }
        }
        3 | 7 => {
            let mut parts = payload.splitn(3, ':');
            let v_str = parts.next().ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: "missing scalar value".to_string(),
            })?;
            let t_str = parts.next().ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: "missing scalar tangent".to_string(),
            })?;
            let lbl_str = parts.next().ok_or_else(|| ScriptError::MalformedLine {
                line: line_no,
                detail: "missing node label".to_string(),
            })?;
            let value = parse_f32(line_no, "node.value", v_str)?;
            let tangent = parse_f32(line_no, "node.tangent", t_str)?;
            let label = parse_label(lbl_str);
            if ty == 3 {
                NodeData::Roll {
                    value,
                    tangent,
                    label,
                }
            } else {
                NodeData::Fov {
                    value,
                    tangent,
                    label,
                }
            }
        }
        6 => {
            let (target_str, lbl_str) =
                payload
                    .split_once(':')
                    .ok_or_else(|| ScriptError::MalformedLine {
                        line: line_no,
                        detail: "missing focus target/label".to_string(),
                    })?;
            let target = parse_i32(line_no, "node.focus", target_str)?;
            let label = parse_label(lbl_str);
            NodeData::Focus { target, label }
        }
        other => {
            return Err(ScriptError::MalformedLine {
                line: line_no,
                detail: format!("unsupported node type `{other}`"),
            });
        }
    };

    Ok(CineNode {
        flags,
        time_len,
        data,
    })
}

impl CineBlock {
    /// Iterates over all non-empty paths in this block.
    pub fn active_paths(&self) -> impl Iterator<Item = &CinePath> {
        self.paths.iter().filter(|p| !p.nodes.is_empty())
    }

    /// Number of parallel paths per actor/camera group: `5` in v18 (with
    /// `Scale3D`), or `4` in v15–v17.
    pub fn paths_per_group(&self) -> usize {
        if self.paths.len() >= 5 && self.paths[4].kind == PathKind::Scale3D {
            5
        } else {
            4
        }
    }

    /// Number of actor/camera groups in this block (excludes the 3 trailing
    /// unique global paths: Global Cmd, FOV, Director).
    pub fn group_count(&self) -> usize {
        let ppg = self.paths_per_group();
        self.paths.len().saturating_sub(3) / ppg
    }

    /// Returns the `group_idx`-th actor/camera group (`0..group_count()`).
    pub fn group(&self, group_idx: usize) -> Option<ActorGroup<'_>> {
        let ppg = self.paths_per_group();
        if group_idx >= self.group_count() {
            return None;
        }
        let base = group_idx * ppg;
        Some(ActorGroup {
            index: group_idx,
            position: &self.paths[base],
            roll: &self.paths[base + 1],
            focus: &self.paths[base + 2],
            cmd: &self.paths[base + 3],
            scale: if ppg == 5 {
                Some(&self.paths[base + 4])
            } else {
                None
            },
        })
    }

    /// Iterates over all actor/camera groups that have at least one node.
    pub fn active_groups(&self) -> impl Iterator<Item = ActorGroup<'_>> {
        (0..self.group_count())
            .filter_map(|i| self.group(i))
            .filter(ActorGroup::is_active)
    }

    /// The block's trailing global command track (`Global Cmd`, type 4).
    pub fn global_cmd(&self) -> Option<&CinePath> {
        let idx = self.paths.len().checked_sub(3)?;
        Some(&self.paths[idx])
    }

    /// The block's trailing camera FOV track (`FOV`, type 7).
    pub fn fov(&self) -> Option<&CinePath> {
        let idx = self.paths.len().checked_sub(2)?;
        Some(&self.paths[idx])
    }

    /// The block's trailing active-camera selector track (`Director`, type 6).
    pub fn director(&self) -> Option<&CinePath> {
        let idx = self.paths.len().checked_sub(1)?;
        Some(&self.paths[idx])
    }

    /// Maximum cumulative timeline end time across all paths in this block.
    pub fn duration(&self) -> f32 {
        self.paths
            .iter()
            .filter(|p| !p.nodes.is_empty())
            .map(|p| p.time_offset + p.duration())
            .fold(0.0f32, f32::max)
    }
}

/// Evaluates scalar cubic Hermite interpolation on `u in 0..=1` with velocity
/// tangents `m0`, `m1` scaled by segment duration `dt`.
fn hermite_f32(p0: f32, m0: f32, p1: f32, m1: f32, dt: f32, u: f32) -> f32 {
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = u3 - u2;
    h00 * p0 + h10 * (m0 * dt) + h01 * p1 + h11 * (m1 * dt)
}

impl CinePath {
    /// True if this is one of the block's trailing global tracks
    /// (`PATH_FLAG_GLOBAL`, `path.flags` bit 2) — confirmed exact
    /// across all 566,558 retail paths.
    pub fn is_global(&self) -> bool {
        self.flags & PATH_FLAG_GLOBAL != 0
    }

    /// True if this path is marked active/enabled (`PATH_FLAG_ACTIVE`,
    /// `path.flags` bit 6). Correlation with having nodes is strong but
    /// not exact: 42,826/42,842 active paths have nodes, while 9,882
    /// non-empty paths are inactive (disabled tracks retaining stale
    /// keyframes; highest rates on Roll tracks in battle/other scripts,
    /// 98.5% agreement in ambient scripts). Note the evaluator in this
    /// crate (and the `anox-game` director) does not consult this flag —
    /// it samples every path with nodes; whether the retail runtime
    /// skipped inactive paths is not established by the data alone.
    pub fn is_active(&self) -> bool {
        self.flags & PATH_FLAG_ACTIVE != 0
    }

    /// Total duration of all nodes on this path (sum of `node.time_len`).
    pub fn duration(&self) -> f32 {
        self.nodes.iter().map(|n| n.time_len).sum()
    }

    /// Cumulative timestamp of every node in `self.nodes`, starting from
    /// `self.time_offset`.
    pub fn node_times(&self) -> Vec<f32> {
        let mut t = self.time_offset;
        let mut out = Vec::with_capacity(self.nodes.len());
        for n in &self.nodes {
            t += n.time_len;
            out.push(t);
        }
        out
    }

    /// Evaluates a 3D spline track ([`PathKind::Cubic3D`] or
    /// [`PathKind::Scale3D`]) at timeline time `t` using cubic Hermite
    /// interpolation, clamped to the first/last keyframe outside the track
    /// span. Returns `None` if the path has no 3D spline nodes.
    pub fn sample_vec3(&self, t: f32) -> Option<[f32; 3]> {
        let mut prev: Option<(f32, [f32; 3], [f32; 3])> = None;
        let mut cur_t = self.time_offset;

        for node in &self.nodes {
            cur_t += node.time_len;
            let (val, tan) = match node.data {
                NodeData::Cubic3D { value, tangent, .. }
                | NodeData::Scale3D { value, tangent, .. } => (value, tangent),
                _ => continue,
            };
            match prev {
                None => {
                    if t <= cur_t {
                        return Some(val);
                    }
                    prev = Some((cur_t, val, tan));
                }
                Some((t0, p0, m0)) => {
                    if t <= cur_t {
                        let dt = cur_t - t0;
                        if dt <= 1e-6 {
                            return Some(val);
                        }
                        let u = ((t - t0) / dt).clamp(0.0, 1.0);
                        return Some([
                            hermite_f32(p0[0], m0[0], val[0], tan[0], dt, u),
                            hermite_f32(p0[1], m0[1], val[1], tan[1], dt, u),
                            hermite_f32(p0[2], m0[2], val[2], tan[2], dt, u),
                        ]);
                    }
                    prev = Some((cur_t, val, tan));
                }
            }
        }

        prev.map(|(_, p, _)| p)
    }

    /// Evaluates a 1D spline track ([`PathKind::Roll`] or [`PathKind::Fov`])
    /// at timeline time `t` using cubic Hermite interpolation, clamped at the
    /// ends. Returns `None` if the path has no scalar spline nodes.
    pub fn sample_scalar(&self, t: f32) -> Option<f32> {
        let mut prev: Option<(f32, f32, f32)> = None;
        let mut cur_t = self.time_offset;

        for node in &self.nodes {
            cur_t += node.time_len;
            let (val, tan) = match node.data {
                NodeData::Roll { value, tangent, .. } | NodeData::Fov { value, tangent, .. } => {
                    (value, tangent)
                }
                _ => continue,
            };
            match prev {
                None => {
                    if t <= cur_t {
                        return Some(val);
                    }
                    prev = Some((cur_t, val, tan));
                }
                Some((t0, p0, m0)) => {
                    if t <= cur_t {
                        let dt = cur_t - t0;
                        if dt <= 1e-6 {
                            return Some(val);
                        }
                        let u = ((t - t0) / dt).clamp(0.0, 1.0);
                        return Some(hermite_f32(p0, m0, val, tan, dt, u));
                    }
                    prev = Some((cur_t, val, tan));
                }
            }
        }

        prev.map(|(_, p, _)| p)
    }

    /// Evaluates a step-held integer track ([`PathKind::Focus`], including the
    /// block's `Director` camera selector) at timeline time `t`.
    pub fn sample_focus(&self, t: f32) -> Option<i32> {
        let mut active: Option<i32> = None;
        let mut cur_t = self.time_offset;

        for node in &self.nodes {
            cur_t += node.time_len;
            if let NodeData::Focus { target, .. } = node.data {
                if active.is_none() || t >= cur_t {
                    active = Some(target);
                } else {
                    break;
                }
            }
        }
        active
    }
}
