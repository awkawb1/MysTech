//! Parsers for Anachronox's `BATTLE.dat` combat asset formats:
//! - **`.bed`** ([`BattleEncounter`]): 185 tactical battle encounter
//!   definitions (plus 2 `.bed_old` backups; 1,870 entities total) defining
//!   each combat arena's camera manager (`info_battle_manager`), tactical
//!   movement node graph (`info_battle_posp` with `alisttext` adjacency edges),
//!   and enemy spawn placements referencing `anox-gdb` `#monster` names.
//! - **`ai\*.txt`** ([`AiScript`]): 93 combat AI decision-tree scripts
//!   (referenced by `anox-gdb` `aiscript` fields) defining nested condition
//!   rules and weighted random Lisp-like combat actions (`beat`, `range`,
//!   `attack`, `gamevar`, `invoke`, `spawn`, `effect`, `again`, `pass`, etc.).
//!
//! Together with `anox-ape` (which already validates all 38/38 `.ape` battle
//! scripts in `BATTLE.dat` with 0 problems), every game asset in `BATTLE.dat`
//! is decoded (the 3 remaining `vssver.scc` entries are Microsoft Visual
//! SourceSafe metadata files accidentally packed into the retail archive).
//!
//! This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat`
//! directly — callers extract entries from `BATTLE.dat` and pass them to
//! [`BattleEncounter::parse`] or [`AiScript::parse`].
//!
//! # Confirmed retail layouts (validated 100% across `BATTLE.dat`)
//!
//! ### `.bed` (185 / 185 files + 2 `.bed_old` backups, pure ASCII)
//! Quake-entity-style `{ "key" "value" }` blocks preceded by
//! `// START OF BATTLE FILE`:
//! - **Inline-brace quirk (2 `.bed` + 2 `.bed_old` files)**:
//!   `bricksc\bricksc0\bricksc0.bed`, `routubes2\routubes23\routubes23.bed`,
//!   and both `.bed_old` files glue the first opening `{` onto the comment
//!   line (`// START OF BATTLE FILE{`). The parser explicitly detects a
//!   trailing `{` on `// START OF BATTLE FILE{` while still ignoring normal
//!   `//` comment lines.
//! - **Entity roles**:
//!   - `info_battle_manager` (183): arena camera parameters (`camidlespeed`,
//!     `camidleoffset`, `camyaw`, `camfocusmult`, `cammovemult`, `camtopgap`,
//!     `camsidegap`), optional `music`, and `event_global*` APE callbacks.
//!   - `info_battle_posp` (1,189): tactical grid positions (`uid`, `origin`,
//!     `angles`, `message` such as `"start1"`/`"start2"`/`"start3"`,
//!     `areaname`, and `alisttext` pipe-delimited adjacency edges
//!     `|<target_uid>*<no|sequence>` — 3,746 `*no` + 12 `*20000:101`).
//!   - Monster spawns (498): `classname` names an `OBJECTS.dat` `#monster`
//!     entry directly (e.g. `"Alley Goon"`, `"Verilent"`, `"Hive Queen"`), or
//!     a `*`-prefixed weighted random table (1 occurrence:
//!     `"*Head Detta Goon,5;Detta Goon,5"`).
//!
//! ### `ai\*.txt` (93 / 93 files, Windows-1252 — 1 non-ASCII `0x92` in `ai\hive_queen.txt`)
//! Recursive condition-block DSL:
//! ```text
//! # comment (also // comments)
//! <cond1>, <cond2>
//! {
//!     [weight:] (<verb> [arg1] ["quoted arg"] ...)
//!     nested_condition
//!     {
//!         ...
//!     }
//! }
//! default
//! {
//!     (beat ne)
//! }
//! ```
//! All 13 observed action verbs across all 93 retail files: `beat` (128),
//! `range` (112), `gamevar` (89), `invoke` (49), `attack` (44), `effect` (17),
//! `spawn` (14), `again` (9), `pass` (6), `gamestring` (6), `moverandom` (2),
//! `hide` (2), `moveto` (1).

use std::fmt;

/// One directed tactical movement edge from a [`BattlePosition`]'s `alisttext`
/// field (`|<target_uid>*<no|sequence>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdjacencyEdge {
    pub target_uid: u32,
    /// `None` when the edge tag is `"no"`, or `Some("20000:101")` for a
    /// transition sequence triggered when moving along this edge.
    pub sequence: Option<String>,
}

/// Arena camera and global event configuration (`info_battle_manager`).
#[derive(Debug, Clone, PartialEq)]
pub struct BattleManager {
    pub uid: Option<u32>,
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    pub cam_idle_speed: f32,
    pub cam_idle_offset: f32,
    pub cam_yaw: f32,
    pub cam_focus_mult: f32,
    pub cam_move_mult: f32,
    pub cam_top_gap: f32,
    pub cam_side_gap: f32,
    pub music: Option<String>,
    /// All key/value pairs in source order (preserves `event_global*`,
    /// `bosses`, `gameover_sequence`, etc.).
    pub fields: Vec<(String, String)>,
}

/// One tactical player/combatant node (`info_battle_posp`) in a battle arena.
#[derive(Debug, Clone, PartialEq)]
pub struct BattlePosition {
    pub uid: Option<u32>,
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    /// Role tag such as `"start1"`, `"start2"`, `"start3"`.
    pub message: Option<String>,
    pub area_name: Option<String>,
    pub adjacency: Vec<AdjacencyEdge>,
    pub fields: Vec<(String, String)>,
}

/// One enemy/NPC spawn entity inside a `.bed` battle encounter.
#[derive(Debug, Clone, PartialEq)]
pub struct MonsterSpawn {
    /// Raw `classname` — either a direct `OBJECTS.dat` `#monster` name (e.g.
    /// `"Alley Goon"`) or a `*`-prefixed weighted choice list (e.g.
    /// `"*Head Detta Goon,5;Detta Goon,5"`).
    pub monster_name: String,
    pub uid: Option<u32>,
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    pub targetname: Option<String>,
    pub battle_group: Option<String>,
    pub message: Option<String>,
    pub fields: Vec<(String, String)>,
}

impl MonsterSpawn {
    /// Parses a `*`-prefixed weighted random spawn list (e.g.
    /// `"*Head Detta Goon,5;Detta Goon,5"` -> `[("Head Detta Goon", 5),
    /// ("Detta Goon", 5)]`), or returns `[(monster_name, 1)]` for a normal
    /// deterministic spawn.
    pub fn weighted_choices(&self) -> Vec<(&str, u32)> {
        if let Some(rest) = self.monster_name.strip_prefix('*') {
            rest.split(';')
                .filter_map(|part| {
                    let part = part.trim();
                    if part.is_empty() {
                        return None;
                    }
                    match part.rsplit_once(',') {
                        Some((name, w)) => {
                            Some((name.trim(), w.trim().parse::<u32>().unwrap_or(1)))
                        }
                        None => Some((part, 1)),
                    }
                })
                .collect()
        } else {
            vec![(self.monster_name.as_str(), 1)]
        }
    }
}

/// A parsed `.bed` tactical battle encounter definition.
#[derive(Debug, Clone, PartialEq)]
pub struct BattleEncounter {
    pub manager: Option<BattleManager>,
    pub positions: Vec<BattlePosition>,
    pub spawns: Vec<MonsterSpawn>,
}

impl BattleEncounter {
    /// Finds a tactical [`BattlePosition`] by its `uid`.
    pub fn position_by_uid(&self, uid: u32) -> Option<&BattlePosition> {
        self.positions.iter().find(|p| p.uid == Some(uid))
    }

    /// Iterates over party starting positions (`message` starting with `"start"`).
    pub fn start_positions(&self) -> impl Iterator<Item = &BattlePosition> {
        self.positions.iter().filter(|p| {
            p.message
                .as_deref()
                .is_some_and(|m| m.to_ascii_lowercase().starts_with("start"))
        })
    }

    /// Iterates over all outgoing tactical neighbors of `uid`.
    pub fn neighbors(&self, uid: u32) -> Vec<(&AdjacencyEdge, Option<&BattlePosition>)> {
        let Some(pos) = self.position_by_uid(uid) else {
            return Vec::new();
        };
        pos.adjacency
            .iter()
            .map(|e| (e, self.position_by_uid(e.target_uid)))
            .collect()
    }
}

/// One weighted Lisp-like combat action inside an [`AiRule`], e.g.
/// `4: (beat ae)` or `(spawn "Devil Slug" 160 krapton_rictus_summon_devilslug_left)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiAction {
    pub weight: Option<u32>,
    pub verb: String,
    pub args: Vec<String>,
}

/// One item inside an [`AiRule`] body: either a combat action or a nested
/// sub-rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiItem {
    Action(AiAction),
    Rule(AiRule),
}

/// One condition block inside an [`AiScript`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiRule {
    /// Comma-separated condition clauses (empty when `is_default == true`).
    pub conditions: Vec<String>,
    pub is_default: bool,
    pub body: Vec<AiItem>,
}

/// A parsed `ai\*.txt` battle AI decision-tree script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiScript {
    pub rules: Vec<AiRule>,
}

impl AiScript {
    /// Collects all actions recursively across all rules and nested sub-rules.
    pub fn all_actions(&self) -> Vec<&AiAction> {
        fn walk<'a>(rules: &'a [AiRule], out: &mut Vec<&'a AiAction>) {
            for r in rules {
                for item in &r.body {
                    match item {
                        AiItem::Action(a) => out.push(a),
                        AiItem::Rule(sub) => walk(std::slice::from_ref(sub), out),
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.rules, &mut out);
        out
    }
}

/// Errors returned while parsing `.bed` or `ai\*.txt` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BattleError {
    InvalidUtf8(String),
    MalformedLine { line: usize, detail: String },
    UnclosedBlock { line: usize },
}

impl fmt::Display for BattleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8(e) => write!(f, "invalid UTF-8: {e}"),
            Self::MalformedLine { line, detail } => write!(f, "line {line}: {detail}"),
            Self::UnclosedBlock { line } => write!(f, "line {line}: unclosed `{{ ... }}` block"),
        }
    }
}

impl std::error::Error for BattleError {}

fn decode_windows_1252(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let ch = match b {
            0x00..=0x7F | 0xA0..=0xFF => b as char,
            0x80 => '\u{20AC}',
            0x82 => '\u{201A}',
            0x83 => '\u{0192}',
            0x84 => '\u{201E}',
            0x85 => '\u{2026}',
            0x86 => '\u{2020}',
            0x87 => '\u{2021}',
            0x88 => '\u{02C6}',
            0x89 => '\u{2030}',
            0x8A => '\u{0160}',
            0x8B => '\u{2039}',
            0x8C => '\u{0152}',
            0x8E => '\u{017D}',
            0x91 => '\u{2018}',
            0x92 => '\u{2019}',
            0x93 => '\u{201C}',
            0x94 => '\u{201D}',
            0x95 => '\u{2022}',
            0x96 => '\u{2013}',
            0x97 => '\u{2014}',
            0x98 => '\u{02DC}',
            0x99 => '\u{2122}',
            0x9A => '\u{0161}',
            0x9B => '\u{203A}',
            0x9C => '\u{0153}',
            0x9E => '\u{017E}',
            0x9F => '\u{0178}',
            _ => '\u{FFFD}',
        };
        out.push(ch);
    }
    out
}

fn parse_vec3_opt(s: &str) -> [f32; 3] {
    let mut it = s.split_whitespace().filter_map(|p| p.parse::<f32>().ok());
    [
        it.next().unwrap_or(0.0),
        it.next().unwrap_or(0.0),
        it.next().unwrap_or(0.0),
    ]
}

fn parse_alisttext(line_no: usize, s: &str) -> Result<Vec<AdjacencyEdge>, BattleError> {
    let mut out = Vec::new();
    for seg in s.split('|') {
        let seg = seg.trim();
        if seg.is_empty() {
            continue;
        }
        let Some((uid_s, tag)) = seg.split_once('*') else {
            return Err(BattleError::MalformedLine {
                line: line_no,
                detail: format!("malformed alisttext edge `{seg}`"),
            });
        };
        let target_uid = uid_s
            .trim()
            .parse::<u32>()
            .map_err(|_| BattleError::MalformedLine {
                line: line_no,
                detail: format!("invalid alisttext uid `{uid_s}`"),
            })?;
        let tag = tag.trim();
        let sequence = if tag.is_empty() || tag.eq_ignore_ascii_case("no") {
            None
        } else {
            Some(tag.to_string())
        };
        out.push(AdjacencyEdge {
            target_uid,
            sequence,
        });
    }
    Ok(out)
}

fn parse_quoted_kv(line_no: usize, s: &str) -> Result<(String, String), BattleError> {
    let rest = s
        .strip_prefix('"')
        .ok_or_else(|| BattleError::MalformedLine {
            line: line_no,
            detail: format!("expected quoted key in `{s}`"),
        })?;
    let (key, after_key) = rest
        .split_once('"')
        .ok_or_else(|| BattleError::MalformedLine {
            line: line_no,
            detail: format!("unterminated key quote in `{s}`"),
        })?;
    let after_key = after_key.trim();
    let val_rest = after_key
        .strip_prefix('"')
        .ok_or_else(|| BattleError::MalformedLine {
            line: line_no,
            detail: format!("expected quoted value in `{s}`"),
        })?;
    let val = val_rest
        .strip_suffix('"')
        .ok_or_else(|| BattleError::MalformedLine {
            line: line_no,
            detail: format!("unterminated value quote in `{s}`"),
        })?;
    Ok((key.to_string(), val.to_string()))
}

impl BattleEncounter {
    /// Parses a `.bed` (or `.bed_old`) battle encounter file from raw bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, BattleError> {
        let text =
            std::str::from_utf8(bytes).map_err(|e| BattleError::InvalidUtf8(e.to_string()))?;
        Self::parse_str(text)
    }

    /// Parses a `.bed` battle encounter file from a `&str`.
    pub fn parse_str(text: &str) -> Result<Self, BattleError> {
        let mut manager: Option<BattleManager> = None;
        let mut positions: Vec<BattlePosition> = Vec::new();
        let mut spawns: Vec<MonsterSpawn> = Vec::new();

        let mut in_block = false;
        let mut block_start_line = 0usize;
        let mut cur_fields: Vec<(String, String)> = Vec::new();

        for (idx, raw) in text.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(after_cmt) = trimmed.strip_prefix("//") {
                // Retail quirk in bricksc0.bed, routubes23.bed, and .bed_old:
                // `// START OF BATTLE FILE{` glues the opening `{` onto the
                // comment line with no newline.
                if !in_block && after_cmt.trim_end().ends_with('{') {
                    in_block = true;
                    block_start_line = line_no;
                    cur_fields.clear();
                }
                continue;
            }

            if !in_block {
                if trimmed == "{" {
                    in_block = true;
                    block_start_line = line_no;
                    cur_fields.clear();
                } else {
                    return Err(BattleError::MalformedLine {
                        line: line_no,
                        detail: format!("expected `{{`, got `{trimmed}`"),
                    });
                }
            } else if trimmed == "}" {
                in_block = false;
                let find = |k: &str| -> Option<&str> {
                    cur_fields
                        .iter()
                        .rev()
                        .find(|(fk, _)| fk.eq_ignore_ascii_case(k))
                        .map(|(_, v)| v.as_str())
                };
                let classname = find("classname").unwrap_or("").to_string();
                let uid = find("uid").and_then(|s| s.trim().parse::<u32>().ok());
                let origin = find("origin").map(parse_vec3_opt).unwrap_or([0.0; 3]);
                let angles = find("angles").map(parse_vec3_opt).unwrap_or([0.0; 3]);

                if classname.eq_ignore_ascii_case("info_battle_manager") {
                    let f32_field = |k: &str| {
                        find(k)
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .unwrap_or(0.0)
                    };
                    manager = Some(BattleManager {
                        uid,
                        origin,
                        angles,
                        cam_idle_speed: f32_field("camidlespeed"),
                        cam_idle_offset: f32_field("camidleoffset"),
                        cam_yaw: f32_field("camyaw"),
                        cam_focus_mult: f32_field("camfocusmult"),
                        cam_move_mult: f32_field("cammovemult"),
                        cam_top_gap: f32_field("camtopgap"),
                        cam_side_gap: f32_field("camsidegap"),
                        music: find("music").map(ToString::to_string),
                        fields: std::mem::take(&mut cur_fields),
                    });
                } else if classname.eq_ignore_ascii_case("info_battle_posp") {
                    let adjacency = match find("alisttext") {
                        Some(s) => parse_alisttext(line_no, s)?,
                        None => Vec::new(),
                    };
                    positions.push(BattlePosition {
                        uid,
                        origin,
                        angles,
                        message: find("message").map(ToString::to_string),
                        area_name: find("areaname").map(ToString::to_string),
                        adjacency,
                        fields: std::mem::take(&mut cur_fields),
                    });
                } else {
                    spawns.push(MonsterSpawn {
                        monster_name: classname,
                        uid,
                        origin,
                        angles,
                        targetname: find("targetname").map(ToString::to_string),
                        battle_group: find("battlegroupname").map(ToString::to_string),
                        message: find("message").map(ToString::to_string),
                        fields: std::mem::take(&mut cur_fields),
                    });
                }
            } else {
                cur_fields.push(parse_quoted_kv(line_no, trimmed)?);
            }
        }

        if in_block {
            return Err(BattleError::UnclosedBlock {
                line: block_start_line,
            });
        }

        Ok(Self {
            manager,
            positions,
            spawns,
        })
    }
}

/// Strips trailing `# ...` or `// ...` comments outside quoted strings.
fn strip_ai_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_quotes = !in_quotes;
        } else if !in_quotes
            && (bytes[i] == b'#'
                || (i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/'))
        {
            return line[..i].trim();
        }
        i += 1;
    }
    line.trim()
}

/// Tokenizes the inside of an AI action `(verb arg1 "quoted arg" ...)`.
fn tokenize_ai_args(line_no: usize, inner: &str) -> Result<Vec<String>, BattleError> {
    let mut tokens = Vec::new();
    let mut chars = inner.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut s = String::new();
            let mut closed = false;
            for c in chars.by_ref() {
                if c == '"' {
                    closed = true;
                    break;
                }
                s.push(c);
            }
            if !closed {
                return Err(BattleError::MalformedLine {
                    line: line_no,
                    detail: format!("unterminated quoted argument in `({inner})`"),
                });
            }
            tokens.push(s);
        } else {
            let mut s = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                s.push(c);
                chars.next();
            }
            tokens.push(s);
        }
    }
    Ok(tokens)
}

fn parse_ai_action(line_no: usize, line: &str) -> Result<AiAction, BattleError> {
    let (weight, paren_part) = if let Some(open) = line.find('(') {
        let prefix = line[..open].trim();
        let weight = if prefix.is_empty() {
            None
        } else if let Some(num) = prefix.strip_suffix(':') {
            let w = num
                .trim()
                .parse::<u32>()
                .map_err(|_| BattleError::MalformedLine {
                    line: line_no,
                    detail: format!("invalid action weight `{prefix}`"),
                })?;
            Some(w)
        } else {
            return Err(BattleError::MalformedLine {
                line: line_no,
                detail: format!("unexpected prefix `{prefix}` before action"),
            });
        };
        (weight, &line[open..])
    } else {
        return Err(BattleError::MalformedLine {
            line: line_no,
            detail: format!("expected parenthesized action, got `{line}`"),
        });
    };

    let inner = paren_part
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| BattleError::MalformedLine {
            line: line_no,
            detail: format!("unmatched parentheses in `{line}`"),
        })?;
    let mut tokens = tokenize_ai_args(line_no, inner)?;
    if tokens.is_empty() {
        return Err(BattleError::MalformedLine {
            line: line_no,
            detail: "empty action `()`".to_string(),
        });
    }
    let verb = tokens.remove(0);
    Ok(AiAction {
        weight,
        verb,
        args: tokens,
    })
}

fn parse_condition_header(header: &str) -> (Vec<String>, bool) {
    let trimmed = header.trim();
    if trimmed.eq_ignore_ascii_case("default") {
        (Vec::new(), true)
    } else {
        let conds = trimmed
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        (conds, false)
    }
}

impl AiScript {
    /// Parses an `ai\*.txt` battle AI script from raw bytes (decoded as
    /// Windows-1252 to handle `ai\hive_queen.txt`'s `0x92`).
    pub fn parse(bytes: &[u8]) -> Result<Self, BattleError> {
        let decoded = decode_windows_1252(bytes);
        Self::parse_str(&decoded)
    }

    /// Parses an `ai\*.txt` battle AI script from a `&str`.
    pub fn parse_str(text: &str) -> Result<Self, BattleError> {
        let mut lines: Vec<(usize, String)> = Vec::new();
        for (idx, raw) in text.lines().enumerate() {
            let cleaned = strip_ai_comment(raw);
            if !cleaned.is_empty() {
                lines.push((idx + 1, cleaned.to_string()));
            }
        }

        let mut pos = 0usize;
        let mut rules = Vec::new();
        while pos < lines.len() {
            rules.push(parse_ai_rule(&lines, &mut pos)?);
        }
        Ok(Self { rules })
    }
}

fn parse_ai_rule(lines: &[(usize, String)], pos: &mut usize) -> Result<AiRule, BattleError> {
    let (hdr_line, hdr_text) = &lines[*pos];
    let (conditions, is_default) = parse_condition_header(hdr_text);
    *pos += 1;

    if *pos >= lines.len() || lines[*pos].1 != "{" {
        return Err(BattleError::MalformedLine {
            line: *hdr_line,
            detail: format!("expected `{{` after condition `{hdr_text}`"),
        });
    }
    let open_line = lines[*pos].0;
    *pos += 1;

    let mut body = Vec::new();
    while *pos < lines.len() {
        let (line_no, text) = &lines[*pos];
        if text == "}" {
            *pos += 1;
            return Ok(AiRule {
                conditions,
                is_default,
                body,
            });
        }
        // Look ahead: if the next line is `{`, this line starts a nested sub-rule!
        if *pos + 1 < lines.len() && lines[*pos + 1].1 == "{" {
            body.push(AiItem::Rule(parse_ai_rule(lines, pos)?));
        } else {
            body.push(AiItem::Action(parse_ai_action(*line_no, text)?));
            *pos += 1;
        }
    }

    Err(BattleError::UnclosedBlock { line: open_line })
}
