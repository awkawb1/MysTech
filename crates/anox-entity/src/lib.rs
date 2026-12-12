//! Parser for Anachronox's `entity.dat` entity-definition table (stored inside
//! `MODELS.dat` as `entity.dat`, 307,546 bytes, 2,089 unique entity entries).
//!
//! `entity.dat` maps every BSP entity `classname` (e.g. `ob_zgun1`, `ob_zcrate`,
//! `npc_zordo`, `character_boots`) to its model asset path (`.md2`, `.mda` with
//! optional `!<PROFILE>` suffix, `.ctc`, or `.sp2`), default 3D scale, bounding
//! box, shadow mode, movement speeds, and scripting metadata.
//!
//! This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat`
//! directly — callers extract `entity.dat` from `MODELS.dat` and hand the bytes
//! to [`EntityTable::parse`].
//!
//! # Format (confirmed against all 2,090 real rows in retail `MODELS.dat`)
//!
//! Plaintext CRLF-terminated lines with two non-UTF-8 Windows-1252 `0xE6` (`æ`)
//! bytes in descriptions (`Hephæstus` on lines 1168–1169), so input is decoded
//! lossily rather than requiring strict UTF-8:
//! - Blank lines, `//...` comments, and `;...` comments (the mandatory `; End of
//!   File.` sentinel line) are ignored.
//! - Each record is pipe-delimited (`|`). Standard records have **24** fields
//!   (2,047 / 2,090 rows):
//!   ```text
//!   0  classname        unique entity classname (case-insensitive lookup)
//!   1  model_path       relative path under anoxdata, e.g. `models/objects/zgun1.md2`
//!                       or `models/newface/hma/hma.mda!HMII`
//!   2  scale_x          f32 default X scale
//!   3  scale_y          f32 default Y scale
//!   4  scale_z          f32 default Z scale
//!   5  entity_type      e.g. `general`, `char`, `playerchar`, `pickup`, `noclip`
//!   6  box_xmin         f32 bounding box min X
//!   7  box_ymin         f32 bounding box min Y
//!   8  box_zmin         f32 bounding box min Z
//!   9  box_xmax         f32 bounding box max X
//!   10 box_ymax         f32 bounding box max Y
//!   11 box_zmax         f32 bounding box max Z (1 row uses trailing `F`, e.g. `128F`)
//!   12 shadow           `noshadow`, `shadow`, or `lightning`
//!   13 solid_flag       optional integer (1 row, `dettagoon_flash`, leaves this empty)
//!   14 walk_speed       f32
//!   15 run_speed        f32
//!   16 speed            optional string/number (absent in 18-field row)
//!   17 lighting         optional string/number (absent in 18-field row)
//!   18 blending         optional string/number (absent in 18/20-field rows)
//!   19 target_sequence  optional sequence ID, e.g. `5001:1` or `0:0`
//!   20 misc_value       optional string
//!   21 no_mip           optional string
//!   22 spawn_sequence   optional APE sequence or `none`
//!   23 description      human-readable description
//!   ```
//! - **42** real rows have 20 fields (omitting `blending`, `target_sequence`,
//!   `misc_value`, `no_mip`, keeping `speed`, `lighting`, `spawn_sequence`,
//!   `description` at indices 16..20).
//! - **1** real row (`ob_bindel`, line 1954) has 18 fields (omitting fields
//!   16..21, keeping `spawn_sequence` and `description` at indices 16..18).

use std::collections::HashMap;
use std::fmt;

/// One parsed row from `entity.dat`.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityDef {
    pub classname: String,
    /// Raw model path from column 1, possibly with a `!<PROFILE>` suffix
    /// (e.g. `"models/newface/hma/hma.mda!HMII"`).
    pub model_path: String,
    pub scale: [f32; 3],
    pub entity_type: String,
    pub bbox_mins: [f32; 3],
    pub bbox_maxs: [f32; 3],
    /// Shadow mode (`"noshadow"`, `"shadow"`, `"lightning"`, etc.).
    pub shadow: String,
    pub solid_flag: Option<i32>,
    pub walk_speed: f32,
    pub run_speed: f32,
    pub speed: Option<String>,
    pub lighting: Option<String>,
    pub blending: Option<String>,
    pub target_sequence: Option<String>,
    pub misc_value: Option<String>,
    pub no_mip: Option<String>,
    pub spawn_sequence: Option<String>,
    pub description: String,
}

impl EntityDef {
    /// Splits `model_path` on an optional `'!'` skin-profile separator.
    ///
    /// For `"models/newface/hma/hma.mda!HMII"`, returns
    /// `("models/newface/hma/hma.mda", Some("HMII"))`.
    pub fn model_and_profile(&self) -> (&str, Option<&str>) {
        match self.model_path.split_once('!') {
            Some((path, profile)) if !profile.is_empty() => (path, Some(profile)),
            Some((path, _)) => (path, None),
            None => (self.model_path.as_str(), None),
        }
    }

    /// Converts the model path (without any `!<PROFILE>` suffix) into the
    /// backslash-separated relative entry path used inside `MODELS.dat`
    /// (stripping a leading `"models/"` or `"models\\"` prefix if present).
    ///
    /// For `"models/objects/zgun1.md2"`, returns `"objects\\zgun1.md2"`.
    pub fn archive_model_path(&self) -> String {
        let (path, _) = self.model_and_profile();
        let normalized = path.replace('/', "\\");
        let trimmed = normalized.trim_start_matches('\\');
        if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("models\\") {
            trimmed[7..].to_string()
        } else {
            trimmed.to_string()
        }
    }
}

/// Errors returned by [`EntityTable::parse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityError {
    TooFewFields {
        line: usize,
        count: usize,
    },
    InvalidFloat {
        line: usize,
        field: &'static str,
        value: String,
    },
    InvalidInt {
        line: usize,
        field: &'static str,
        value: String,
    },
}

impl fmt::Display for EntityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EntityError::TooFewFields { line, count } => {
                write!(
                    f,
                    "line {line}: expected at least 18 pipe-separated fields, found {count}"
                )
            }
            EntityError::InvalidFloat { line, field, value } => {
                write!(f, "line {line}: invalid float for {field}: {value:?}")
            }
            EntityError::InvalidInt { line, field, value } => {
                write!(f, "line {line}: invalid integer for {field}: {value:?}")
            }
        }
    }
}

impl std::error::Error for EntityError {}

/// Parsed `entity.dat` table with case-insensitive lookup by `classname`.
#[derive(Debug, Clone, Default)]
pub struct EntityTable {
    entries: Vec<EntityDef>,
    by_classname: HashMap<String, usize>,
}

fn parse_f32_field(line: usize, field: &'static str, raw: &str) -> Result<f32, EntityError> {
    let trimmed = raw.trim();
    // Handle C-style float literal suffixes observed in retail data (e.g. `128F` on `ob_billkawa`).
    let stripped = trimmed.strip_suffix(['f', 'F']).unwrap_or(trimmed);
    stripped
        .parse::<f32>()
        .map_err(|_| EntityError::InvalidFloat {
            line,
            field,
            value: trimmed.to_string(),
        })
}

fn parse_opt_i32_field(
    line: usize,
    field: &'static str,
    raw: &str,
) -> Result<Option<i32>, EntityError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed
        .parse::<i32>()
        .map(Some)
        .map_err(|_| EntityError::InvalidInt {
            line,
            field,
            value: trimmed.to_string(),
        })
}

fn non_empty(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

impl EntityTable {
    /// Parses `entity.dat` from raw bytes (lossy UTF-8 for the two Windows-1252
    /// `0xE6` bytes present in retail descriptions).
    pub fn parse(data: &[u8]) -> Result<Self, EntityError> {
        let text = String::from_utf8_lossy(data);
        let mut entries = Vec::new();
        let mut by_classname = HashMap::new();

        for (idx, raw_line) in text.lines().enumerate() {
            let line_no = idx + 1;
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with("//") || line.starts_with(';') {
                continue;
            }

            let fields: Vec<&str> = line.split('|').collect();
            if fields.len() < 18 {
                return Err(EntityError::TooFewFields {
                    line: line_no,
                    count: fields.len(),
                });
            }

            let classname = fields[0].trim().to_string();
            let model_path = fields[1].trim().to_string();
            let scale = [
                parse_f32_field(line_no, "scale_x", fields[2])?,
                parse_f32_field(line_no, "scale_y", fields[3])?,
                parse_f32_field(line_no, "scale_z", fields[4])?,
            ];
            let entity_type = fields[5].trim().to_string();
            let bbox_mins = [
                parse_f32_field(line_no, "box_xmin", fields[6])?,
                parse_f32_field(line_no, "box_ymin", fields[7])?,
                parse_f32_field(line_no, "box_zmin", fields[8])?,
            ];
            let bbox_maxs = [
                parse_f32_field(line_no, "box_xmax", fields[9])?,
                parse_f32_field(line_no, "box_ymax", fields[10])?,
                parse_f32_field(line_no, "box_zmax", fields[11])?,
            ];
            let shadow = fields[12].trim().to_string();
            let solid_flag = parse_opt_i32_field(line_no, "solid_flag", fields[13])?;
            let walk_speed = parse_f32_field(line_no, "walk_speed", fields[14])?;
            let run_speed = parse_f32_field(line_no, "run_speed", fields[15])?;

            let (
                speed,
                lighting,
                blending,
                target_sequence,
                misc_value,
                no_mip,
                spawn_sequence,
                description,
            ) = match fields.len() {
                24 => (
                    non_empty(fields[16]),
                    non_empty(fields[17]),
                    non_empty(fields[18]),
                    non_empty(fields[19]),
                    non_empty(fields[20]),
                    non_empty(fields[21]),
                    non_empty(fields[22]),
                    fields[23].trim().to_string(),
                ),
                20 => (
                    non_empty(fields[16]),
                    non_empty(fields[17]),
                    None,
                    None,
                    None,
                    None,
                    non_empty(fields[18]),
                    fields[19].trim().to_string(),
                ),
                18 => (
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    non_empty(fields[16]),
                    fields[17].trim().to_string(),
                ),
                _ => {
                    let last = fields.len() - 1;
                    (
                        fields.get(16).and_then(|s| non_empty(s)),
                        fields.get(17).and_then(|s| non_empty(s)),
                        fields.get(18).and_then(|s| non_empty(s)),
                        fields.get(19).and_then(|s| non_empty(s)),
                        fields.get(20).and_then(|s| non_empty(s)),
                        fields.get(21).and_then(|s| non_empty(s)),
                        if last > 16 {
                            non_empty(fields[last - 1])
                        } else {
                            None
                        },
                        fields[last].trim().to_string(),
                    )
                }
            };

            let index = entries.len();
            by_classname.insert(classname.to_lowercase(), index);
            entries.push(EntityDef {
                classname,
                model_path,
                scale,
                entity_type,
                bbox_mins,
                bbox_maxs,
                shadow,
                solid_flag,
                walk_speed,
                run_speed,
                speed,
                lighting,
                blending,
                target_sequence,
                misc_value,
                no_mip,
                spawn_sequence,
                description,
            });
        }

        Ok(Self {
            entries,
            by_classname,
        })
    }

    pub fn entries(&self) -> &[EntityDef] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Case-insensitive lookup by entity `classname`.
    pub fn get(&self, classname: &str) -> Option<&EntityDef> {
        self.by_classname
            .get(&classname.to_lowercase())
            .map(|&i| &self.entries[i])
    }
}
