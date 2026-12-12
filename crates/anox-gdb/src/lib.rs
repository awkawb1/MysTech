//! Parser for Anachronox's `.gdb` RPG object database format (stored inside
//! `OBJECTS.dat`, 107 files totaling 283,018 bytes decompressed, 904 objects,
//! 5,745 typed fields).
//!
//! Unlike `MODELS.dat :: entity.dat` (which maps BSP entity classnames to 3D
//! model paths and bounding boxes — see `anox-entity`), `OBJECTS.dat`'s `.gdb`
//! files define Anachronox's gameplay/RPG database: weapons, consumables, aux
//! items, shield cells, MysTech devices & Elementor hosts, battle skills,
//! quests & sub-quests, chests, currency, worldskill items, playable party
//! members (`#npc`), enemy/boss stats (`#monster`), encounter/balance level
//! configs (`#level`), and global combat constants (`Global_Default_Values`).
//!
//! This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat`
//! directly — callers extract `.gdb` entries from `OBJECTS.dat` and hand the
//! bytes to [`GdbFile::parse`] or aggregate all files into a [`GdbDatabase`].
//!
//! # Format (confirmed against all 107/107 retail `.gdb` files in `OBJECTS.dat`)
//!
//! Plaintext CRLF-terminated Windows-1252 text files (11 non-ASCII bytes
//! across 3 files: `0xF1` = `ñ` in `item.gdb` / `playerparty.gdb` for
//! `"El Puño"`, and `0x92` = `’` right single quotation mark in `quest.gdb`):
//!
//! - **Comments**: both C++ single-line `// ...` comments (standalone or
//!   trailing after field values, including with zero separating whitespace as
//!   in `quest.gdb:1123`) and multi-line C-style `/* ... */` block comments
//!   (confirmed in `battleskills.gdb`, `levels.gdb`, `shieldcell.gdb`, and
//!   `weapon.gdb`).
//! - **Object blocks**: each top-level entry has the form:
//!   ```text
//!   #<kind> <name>
//!   {
//!       <field_name> <field_type> <value>
//!       ...
//!   }
//!   ```
//!   The whitespace between `#<kind>` and `<name>` may be spaces or tabs (e.g.
//!   `test.gdb` uses `#object\tCyclic Sensor Array`), and `<name>` may contain
//!   spaces, punctuation, and Windows-1252 characters. Across all 107 retail
//!   files, all **904** object names are globally unique even
//!   case-insensitively.
//! - **Object kinds** (6 observed across all 904 retail objects):
//!   - `#object` (448) — weapons, items, aux items, shield cells, battle
//!     skills, chests, money, bugs, worldskill items, monster special attacks,
//!     and `Global_Default_Values`
//!   - `#quest` (210) — top-level quests (`type = "quest"`) and sub-quests
//!     (`type = "sub_quest"`, linked via `quest_parent`)
//!   - `#monster` (102) — enemies and bosses (`maxhp`, `damage`,
//!     `range_damage`, `battle_drop`, `aiscript`, `classname`, `xp_shares`,
//!     `level_adjust`, `boss`, etc.); `battle_drop` (money/item reward
//!     tables, present on 84/102) is further decoded by
//!     [`GdbObject::battle_drop`]/[`parse_battle_drop`]
//!   - `#level` (81) — battle encounter and weapon-balance level configs
//!     (`masterlevel`, `xp_levels`, `xp_battles`, `monster_1..`)
//!   - `#mystech` (56) — MysTech devices and Elementor hosts (`Function1a..`,
//!     `HexNode*`, `buy_value`, `sell_value`); 40/56 are real attack devices
//!     (8 elemental families × 5 power tiers) further classified by
//!     [`mystech_element`]/[`mystech_tier`] and carrying Hex Core crafting
//!     requirements decoded by [`GdbObject::hex_nodes`] (128
//!     `HexNode<Color> = "<Beetle>, <count>"` fields). The remaining 16 are
//!     Hex Core host/balance configs: 13 `get_host` slot-shape hosts in
//!     `elementor.gdb` decoded by [`GdbObject::mystech_host`] (`(a-b-c)`
//!     desc tuple = `Function{g}{a,b,c}` group sizes, all slots `"open"`),
//!     plus 3 `levels.gdb` balance objects decoded by
//!     [`GdbObject::weapon_damage_ranges`], [`GdbObject::mystech_damage_keys`]
//!     and [`GdbObject::mystech_energy_levels`]
//!   - `#npc` (7) — playable party members (`Boots`, `Grumpos`, `Stiletto`,
//!     `PAL`, `Rho`, `Democratus`, `Paco`)
//! - **Field types** (4 observed across all 5,745 retail fields, 184 distinct
//!   field names):
//!   - `string` (3,851) — double-quoted string literal
//!   - `int` (1,100) — signed decimal integer
//!   - `float` (685) — decimal floating-point number (including leading-dot
//!     literals such as `.14` and `.5`)
//!   - `file` (109) — double-quoted relative asset path (e.g.
//!     `"battle/ai/players.txt"`)
//!
//! # Retail quirks handled explicitly
//!
//! 1. **Unescaped embedded double quotes in 7 strings** (`item.gdb:221` and 6
//!    descriptions in `quest.gdb`, e.g. `desc string "It's a Paco "El Puño"
//!    Estrella action figure."`). No retail `string` or `file` value contains
//!    backslashes or `//`, so after stripping any trailing `// ...` comment
//!    that follows the final closing `"`, the parser slices between the first
//!    and last `"` on the line.
//! 2. **Single stray-apostrophe float typo** (`monsters\snow_snake.gdb:7`:
//!    `wisdom float 10.0'`). Ion Storm's C `atof`/`strtod` stopped at the `'`,
//!    so the parser accepts a trailing `'` after an otherwise valid float
//!    token while still rejecting genuinely malformed floats.
//! 3. **Duplicate fields in 4 retail objects** (`battleskills.gdb`
//!    `LaserArray.attack_type`, `quest.gdb` `Beat Does Not Work.quest_parent`,
//!    `monsters\head_detta_goon.gdb` `Head Detta Goon.level_adjust`, and
//!    `monsters\_rictus.gdb` `Rictus.color`). [`GdbObject::fields`] preserves
//!    every field in source order losslessly; [`GdbObject::get`] returns the
//!    last (effective) value, while [`GdbObject::get_all`] yields all values.

use std::collections::HashMap;
use std::fmt;

/// The `#<kind>` header tag of a `.gdb` object block.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GdbKind {
    Object,
    Quest,
    Monster,
    Level,
    Mystech,
    Npc,
    /// Any unrecognized `#<kind>` tag (none observed across the 107 retail
    /// files, kept for forward compatibility).
    Other(String),
}

impl GdbKind {
    /// Parses a `#<kind>` tag (without the leading `'#'`, case-insensitive).
    pub fn parse(tag: &str) -> Self {
        match tag.to_ascii_lowercase().as_str() {
            "object" => Self::Object,
            "quest" => Self::Quest,
            "monster" => Self::Monster,
            "level" => Self::Level,
            "mystech" => Self::Mystech,
            "npc" => Self::Npc,
            _ => Self::Other(tag.to_string()),
        }
    }

    /// Returns the canonical lowercase tag name (without the leading `'#'`).
    pub fn as_str(&self) -> &str {
        match self {
            Self::Object => "object",
            Self::Quest => "quest",
            Self::Monster => "monster",
            Self::Level => "level",
            Self::Mystech => "mystech",
            Self::Npc => "npc",
            Self::Other(s) => s.as_str(),
        }
    }
}

impl fmt::Display for GdbKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.as_str())
    }
}

/// Typed value of a single `.gdb` object field.
#[derive(Debug, Clone, PartialEq)]
pub enum GdbValue {
    String(String),
    File(String),
    Int(i64),
    Float(f64),
}

impl GdbValue {
    /// Returns the string contents for either [`GdbValue::String`] or
    /// [`GdbValue::File`].
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) | Self::File(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns the string contents only if this value has type `string`.
    pub fn as_string(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns the path string only if this value has type `file`.
    pub fn as_file(&self) -> Option<&str> {
        match self {
            Self::File(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns the integer value if this field has type `int`.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the floating-point value if this field has type `float`.
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the numeric value as `f64` for either `int` or `float`.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Int(v) => Some(*v as f64),
            Self::Float(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the `.gdb` type keyword (`"string"`, `"file"`, `"int"`, or
    /// `"float"`).
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::String(_) => "string",
            Self::File(_) => "file",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
        }
    }
}

/// One `<name> <type> <value>` field inside a [`GdbObject`].
#[derive(Debug, Clone, PartialEq)]
pub struct GdbField {
    pub name: String,
    pub value: GdbValue,
}

/// One `#<kind> <name> { ... }` object definition parsed from a `.gdb` file.
#[derive(Debug, Clone, PartialEq)]
pub struct GdbObject {
    pub kind: GdbKind,
    pub name: String,
    /// Fields in exact source order (preserving any duplicate field names).
    pub fields: Vec<GdbField>,
}

impl GdbObject {
    /// Looks up a field by name (case-insensitive), returning the **last**
    /// definition when a field appears more than once (matching map-override
    /// semantics).
    pub fn get(&self, name: &str) -> Option<&GdbValue> {
        self.fields
            .iter()
            .rev()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .map(|f| &f.value)
    }

    /// Yields all values for a field name (case-insensitive) in source order.
    pub fn get_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a GdbValue> + 'a {
        self.fields
            .iter()
            .filter(move |f| f.name.eq_ignore_ascii_case(name))
            .map(|f| &f.value)
    }

    /// Convenience lookup for a `string` or `file` field.
    pub fn get_str(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(GdbValue::as_str)
    }

    /// Convenience lookup for a `file` field.
    pub fn get_file(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(GdbValue::as_file)
    }

    /// Convenience lookup for an `int` field.
    pub fn get_int(&self, name: &str) -> Option<i64> {
        self.get(name).and_then(GdbValue::as_int)
    }

    /// Convenience lookup for a `float` field.
    pub fn get_float(&self, name: &str) -> Option<f64> {
        self.get(name).and_then(GdbValue::as_float)
    }

    /// Convenience lookup for the common `"desc"` description string.
    pub fn desc(&self) -> Option<&str> {
        self.get_str("desc")
    }

    /// Convenience lookup for the common `"type"` string (e.g. `"weapon"`,
    /// `"item"`, `"quest"`, `"sub_quest"`, `"battleskill"`, `"mystech"`,
    /// `"shield"`, `"aux"`, `"money"`, `"bug"`, `"special"`, `"credit"`).
    pub fn object_type(&self) -> Option<&str> {
        self.get_str("type")
    }

    /// Convenience lookup for the common `"classname"` string (linking to
    /// `entity.dat` / BSP classnames, e.g. `"character_boots"` or
    /// `"monster_agoon"`).
    pub fn classname(&self) -> Option<&str> {
        self.get_str("classname")
    }

    /// Convenience lookup for `"buy_value"`.
    pub fn buy_value(&self) -> Option<i64> {
        self.get_int("buy_value")
    }

    /// Convenience lookup for `"sell_value"`.
    pub fn sell_value(&self) -> Option<i64> {
        self.get_int("sell_value")
    }

    /// Parses a `#monster` object's `"battle_drop"` reward table (see
    /// [`parse_battle_drop`]). Returns `None` if this object has no
    /// `battle_drop` field.
    pub fn battle_drop(&self) -> Option<Vec<DropEntry>> {
        self.get_str("battle_drop").map(parse_battle_drop)
    }

    /// Decodes this `#mystech` device's Hex Core node requirements from
    /// its `HexNode<Color> = "<Beetle>, <count>"` fields, in source
    /// order (128 fields across the 40 retail attack devices; every one
    /// parses — see [`HexNodeReq`]). Empty for non-device objects.
    pub fn hex_nodes(&self) -> Vec<HexNodeReq> {
        self.fields
            .iter()
            .filter_map(|f| {
                let color_name = f.name.strip_prefix("HexNode")?;
                let raw = f.value.as_str()?;
                let (beetle, count) = raw.split_once(',')?;
                Some(HexNodeReq {
                    color: HexColor::from_name(color_name),
                    beetle: mystech_element_from_beetle(beetle)?,
                    count: count.trim().parse().ok()?,
                })
            })
            .collect()
    }

    /// Decodes a Hex Core host (`classname = "get_host"`, 13 retail
    /// objects in `elementor.gdb`) into its slot shape and function
    /// groups. Returns `None` for non-host objects. See [`MystechHost`].
    pub fn mystech_host(&self) -> Option<MystechHost> {
        if self.get_str("classname") != Some("get_host") {
            return None;
        }
        let host_name = self.get_str("host_name")?.to_string();
        let desc = self.get_str("desc")?;
        let inner = desc.split('(').nth(1)?.split(')').next()?;
        let mut shape = [0u32; 3];
        for (i, part) in inner.split('-').take(3).enumerate() {
            shape[i] = part.trim().parse().ok()?;
        }
        let functions: Vec<Vec<String>> = (1..=3u32)
            .map(|g| {
                ['a', 'b', 'c']
                    .iter()
                    .filter_map(|s| self.get_str(&format!("Function{g}{s}")))
                    .map(str::to_string)
                    .collect::<Vec<String>>()
            })
            .filter(|group| !group.is_empty())
            .collect();
        Some(MystechHost {
            host_name,
            shape,
            functions,
        })
    }

    /// Decodes a Weapon Damage Balance object's `begin_N`/`end_N`
    /// map-name ranges, in numeric order (7 ranges in the one retail
    /// object). Empty for objects without the series.
    pub fn weapon_damage_ranges(&self) -> Vec<WeaponDamageRange> {
        let mut out = Vec::new();
        let mut n = 1u32;
        while let (Some(begin), Some(end)) = (
            self.get_str(&format!("begin_{n}")),
            self.get_str(&format!("end_{n}")),
        ) {
            out.push(WeaponDamageRange {
                begin: begin.to_string(),
                end: end.to_string(),
            });
            n += 1;
        }
        out
    }

    /// Decodes a Mystech Damage Balance object's `damage_N` string
    /// series, in numeric order (8 entries in the one retail object).
    pub fn mystech_damage_keys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut n = 1u32;
        while let Some(v) = self.get_str(&format!("damage_{n}")) {
            out.push(v.to_string());
            n += 1;
        }
        out
    }

    /// Decodes a Mystech Effect Energy Levels object's `output_N` int
    /// series, in numeric order (8 entries in the one retail object:
    /// `2, 32, 512, 1296, 1872, 2656, 10000, 100000`).
    pub fn mystech_energy_levels(&self) -> Vec<i64> {
        let mut out = Vec::new();
        let mut n = 1u32;
        while let Some(v) = self.get_int(&format!("output_{n}")) {
            out.push(v);
            n += 1;
        }
        out
    }
}

/// One Hex Core node color, from a device's `HexNode<Color>` field name
/// suffix. The seven retail colors are `Red`, `Green`, `White`,
/// `Yellow`, `Purple`, `Cyan`, `Blue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HexColor {
    Red,
    Green,
    White,
    Yellow,
    Purple,
    Cyan,
    Blue,
    Other(String),
}

impl HexColor {
    /// Parses a `HexNode*` field-name suffix (case-insensitive).
    pub fn from_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "red" => Self::Red,
            "green" => Self::Green,
            "white" => Self::White,
            "yellow" => Self::Yellow,
            "purple" => Self::Purple,
            "cyan" => Self::Cyan,
            "blue" => Self::Blue,
            other => Self::Other(other.to_string()),
        }
    }

    /// Short uppercase label for UI/log text (e.g. `"RED"`).
    pub fn label(&self) -> String {
        match self {
            Self::Red => "RED".to_string(),
            Self::Green => "GREEN".to_string(),
            Self::White => "WHITE".to_string(),
            Self::Yellow => "YELLOW".to_string(),
            Self::Purple => "PURPLE".to_string(),
            Self::Cyan => "CYAN".to_string(),
            Self::Blue => "BLUE".to_string(),
            Self::Other(s) => s.to_ascii_uppercase(),
        }
    }
}

/// One Hex Core crafting requirement from a `#mystech` attack device:
/// a colored node socket filled with `<count>` of one beetle type
/// (raw field form `HexNodeRed = "GreenBeetle,1"`). All 128 retail
/// fields parse under this grammar; observed beetle tokens are
/// Cyan/Green/White/Yellow Beetle — the required beetle does not
/// follow mechanically from the node color (e.g. `HexNodeRed` takes
/// GreenBeetle in tiers 1–4 but YellowBeetle in tier 5 "Harmonic"
/// devices), so it is decoded per-field, never derived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexNodeReq {
    pub color: HexColor,
    pub beetle: MystechElement,
    pub count: u32,
}

/// A decoded Hex Core host device (`classname = "get_host"`; 13 retail
/// objects in `elementor.gdb`, all with `buy_value 500` /
/// `sell_value 240`). A host is 1–3 "function" groups of 1–3 slots
/// each; `shape` is the `(a-b-c)` tuple in its `desc` (slots per
/// function, confirmed equal to the `Function{g}{a,b,c}` field group
/// sizes for all 13), and `functions` holds the slot values in order
/// (every retail slot is the string `"open"` — an unfilled socket).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MystechHost {
    pub host_name: String,
    pub shape: [u32; 3],
    pub functions: Vec<Vec<String>>,
}

/// One map-name range from a Weapon Damage Balance object
/// (`begin_N`/`end_N` string pair): weapon damage scaling bands over
/// the game's progression regions, chained end-to-start in retail
/// data (`whacks`→`chamber`, `votowne`→`routubes1_second`, … →
/// `ultimate`→`supergod`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeaponDamageRange {
    pub begin: String,
    pub end: String,
}

/// One entry in a `#monster` object's `"battle_drop"` reward table.
#[derive(Debug, Clone, PartialEq)]
pub enum DropEntry {
    /// `money=1000` (flat) or `money=200~400` (uniform random range).
    Money { min: u32, max: u32 },
    /// A named item drop: `ItemName` (guaranteed), `70%ItemName` (percent
    /// chance), or `ItemName=3` (guaranteed with an explicit quantity, the
    /// one observed case being the debug/test monster `TestJosh`'s
    /// `healgrease=1`). `chance_pct` is `None` for a guaranteed drop.
    Item {
        name: String,
        chance_pct: Option<u8>,
        quantity: u32,
    },
}

/// Parses a `#monster`'s raw `"battle_drop"` string (84/84 retail `#monster`
/// objects that define one parse successfully) into a flat list of
/// [`DropEntry`] rewards. Retail format, confirmed across all 84 strings:
/// semicolon-separated entries, each either `money=<N>` / `money=<N>~<M>`,
/// `<N>%<ItemName>` (percent chance), or a bare `<ItemName>` (guaranteed,
/// optionally suffixed `=<N>` for an explicit quantity).
///
/// Two of the 84 strings (`Grumpy Bunny`, `Snow Snake`) wrap part of their
/// entries in a single `[...]` bracket group (e.g.
/// `[35%HealGrease Plus;75%HealGrease Complete]`). What distinguishes a
/// bracketed sub-list from an ordinary flat one is **not** determined from
/// this data alone (no decompiled executable to cross-reference) - the
/// percentages inside don't sum to 100%, so "pick exactly one" isn't a safe
/// assumption either. This parser strips the brackets and treats the
/// contents as ordinary independent entries, same as the rest of the list;
/// if a real behavioral difference is ever confirmed, this is the one
/// documented gap to revisit.
pub fn parse_battle_drop(raw: &str) -> Vec<DropEntry> {
    // The bracket wraps only *part* of the string (e.g. `Snow Snake`'s
    // `[30%HealGrease Plus;70%HealGrease Complete];money=225~250`), not
    // necessarily the whole thing, so strip `[`/`]` wherever they occur
    // rather than only at the start/end.
    let inner: String = raw
        .trim()
        .chars()
        .filter(|&c| c != '[' && c != ']')
        .collect();
    inner
        .split(';')
        .filter_map(|part| {
            let part = part.trim();
            if part.is_empty() {
                return None;
            }
            if let Some(rest) = part
                .strip_prefix("money=")
                .or_else(|| part.strip_prefix("Money="))
            {
                return if let Some((lo, hi)) = rest.split_once('~') {
                    Some(DropEntry::Money {
                        min: lo.trim().parse().ok()?,
                        max: hi.trim().parse().ok()?,
                    })
                } else {
                    let v: u32 = rest.trim().parse().ok()?;
                    Some(DropEntry::Money { min: v, max: v })
                };
            }
            if let Some(pct_idx) = part.find('%') {
                let pct: u8 = part[..pct_idx].trim().parse().ok()?;
                let (name, quantity) = split_drop_name_quantity(part[pct_idx + 1..].trim());
                return Some(DropEntry::Item {
                    name,
                    chance_pct: Some(pct),
                    quantity,
                });
            }
            let (name, quantity) = split_drop_name_quantity(part);
            Some(DropEntry::Item {
                name,
                chance_pct: None,
                quantity,
            })
        })
        .collect()
}

fn split_drop_name_quantity(s: &str) -> (String, u32) {
    if let Some((name, qty)) = s.rsplit_once('=') {
        if let Ok(q) = qty.trim().parse::<u32>() {
            return (name.trim().to_string(), q);
        }
    }
    (s.to_string(), 1)
}

/// A `#mystech` attack device's elemental family, derived from the first
/// comma-separated token of its `"Function1a"` field (e.g. `Firestorm`'s
/// `"RedBeetle,green,white,yellow,red"` -> `Fire`). Confirmed across all 40
/// real attack devices (8 families × 5 power tiers); the remaining 16
/// `#mystech` objects are Hex Core host/balance config entries whose
/// `Function1a` (when present at all) doesn't start with a recognized
/// `*Beetle` token, so [`mystech_element`] returns `None` for those.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MystechElement {
    Fire,
    Poison,
    Insanity,
    Erratic,
    Slow,
    Freeze,
    Bane,
    PsySlave,
}

impl MystechElement {
    /// Short uppercase label for combat-log/UI text (e.g. `"FIRE"`).
    pub fn label(&self) -> &'static str {
        match self {
            Self::Fire => "FIRE",
            Self::Poison => "POISON",
            Self::Insanity => "INSANITY",
            Self::Erratic => "ERRATIC",
            Self::Slow => "SLOW",
            Self::Freeze => "FREEZE",
            Self::Bane => "BANE",
            Self::PsySlave => "PSYSLAVE",
        }
    }
}

/// Classifies a `#mystech` object's elemental family from `"Function1a"`'s
/// leading `*Beetle` token. Returns `None` for non-attack `#mystech`
/// entries (Hex Core hosts like `"Elementor Host"`, and the 3 global
/// `*Balance`/`*Levels` config objects).
pub fn mystech_element(obj: &GdbObject) -> Option<MystechElement> {
    let first = obj.get_str("Function1a")?.split(',').next()?.trim();
    mystech_element_from_beetle(first)
}

/// Maps a `"*Beetle"` token (e.g. `"RedBeetle"` in a device's
/// `"Function1a"` or a `HexNode*` requirement) to its elemental family.
pub fn mystech_element_from_beetle(token: &str) -> Option<MystechElement> {
    match token.trim() {
        "RedBeetle" => Some(MystechElement::Fire),
        "GreenBeetle" => Some(MystechElement::Poison),
        "YellowBeetle" => Some(MystechElement::Insanity),
        "PurpleBeetle" => Some(MystechElement::Erratic),
        "BlueBeetle" => Some(MystechElement::Slow),
        "CyanBeetle" => Some(MystechElement::Freeze),
        "WhiteBeetle" => Some(MystechElement::Bane),
        "ObsidianBeetle" => Some(MystechElement::PsySlave),
        _ => None,
    }
}

/// Classifies a `#mystech` attack device's power tier (1..=5) from its
/// `"buy_value"`, which takes exactly one of 5 real retail values across
/// all 40 attack devices - `500`/`1000`/`2000`/`4000`/`8000` - matching the
/// tier word in that device's own `"desc"` (`"fair"`/`"good"`/`"great"`/
/// `"excellent"`/`"most excellent"`). Returns `None` for any other
/// `buy_value` (the 13 Hex Core host objects use unrelated values like
/// `500`/`240`, which collide with tier 1 by `buy_value` alone - always
/// check [`mystech_element`] is also `Some` before trusting this as "a real
/// attack device").
pub fn mystech_tier(obj: &GdbObject) -> Option<u8> {
    match obj.get_int("buy_value")? {
        500 => Some(1),
        1000 => Some(2),
        2000 => Some(3),
        4000 => Some(4),
        8000 => Some(5),
        _ => None,
    }
}

/// All object definitions parsed from a single `.gdb` file.
#[derive(Debug, Clone, PartialEq)]
pub struct GdbFile {
    pub objects: Vec<GdbObject>,
}

/// Errors returned while parsing a `.gdb` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GdbError {
    UnexpectedToken {
        line: usize,
        detail: String,
    },
    UnclosedBlock {
        line: usize,
        name: String,
    },
    UnclosedComment {
        line: usize,
    },
    UnknownFieldType {
        line: usize,
        field: String,
        ty: String,
    },
    InvalidInt {
        line: usize,
        field: String,
        value: String,
    },
    InvalidFloat {
        line: usize,
        field: String,
        value: String,
    },
    InvalidString {
        line: usize,
        field: String,
        value: String,
    },
}

impl fmt::Display for GdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedToken { line, detail } => {
                write!(f, "line {line}: unexpected token: {detail}")
            }
            Self::UnclosedBlock { line, name } => {
                write!(f, "line {line}: unclosed object block `{name}`")
            }
            Self::UnclosedComment { line } => {
                write!(f, "line {line}: unclosed /* ... */ block comment")
            }
            Self::UnknownFieldType { line, field, ty } => {
                write!(
                    f,
                    "line {line}: unknown field type `{ty}` on field `{field}`"
                )
            }
            Self::InvalidInt { line, field, value } => {
                write!(
                    f,
                    "line {line}: invalid int value `{value}` on field `{field}`"
                )
            }
            Self::InvalidFloat { line, field, value } => {
                write!(
                    f,
                    "line {line}: invalid float value `{value}` on field `{field}`"
                )
            }
            Self::InvalidString { line, field, value } => {
                write!(
                    f,
                    "line {line}: invalid quoted string `{value}` on field `{field}`"
                )
            }
        }
    }
}

impl std::error::Error for GdbError {}

/// Decodes raw Windows-1252 bytes into a Rust `String`.
///
/// Necessary because retail `item.gdb`, `playerparty.gdb`, and `quest.gdb`
/// contain Windows-1252 characters (`0xF1` = `ñ`, `0x92` = `’`).
pub fn decode_windows_1252(bytes: &[u8]) -> String {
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

/// Strips `/* ... */` block comments across the entire input while preserving
/// newline count so error line numbers remain exact.
fn strip_block_comments(text: &str) -> Result<String, GdbError> {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;

    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let start_line = line;
            i += 2;
            let mut closed = false;
            while i < bytes.len() {
                if bytes[i] == b'\n' {
                    line += 1;
                    out.push('\n');
                    i += 1;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    i += 2;
                    closed = true;
                    break;
                } else {
                    i += 1;
                }
            }
            if !closed {
                return Err(GdbError::UnclosedComment { line: start_line });
            }
            out.push(' ');
        } else {
            let ch = text[i..].chars().next().unwrap();
            if ch == '\n' {
                line += 1;
            }
            out.push(ch);
            i += ch.len_utf8();
        }
    }

    Ok(out)
}

/// Splits a line into its first whitespace-delimited token and the remaining
/// trimmed tail.
fn split_first_token(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    match s.find(char::is_whitespace) {
        Some(idx) => Some((&s[..idx], s[idx..].trim_start())),
        None => Some((s, "")),
    }
}

/// Strips a `// ...` comment from a non-quoted region (header or numeric
/// value).
fn strip_line_comment(s: &str) -> &str {
    match s.find("//") {
        Some(idx) => s[..idx].trim_end(),
        None => s.trim_end(),
    }
}

/// Parses a `.gdb` quoted `string` or `file` value from the remainder of a
/// field line.
///
/// Handles both:
/// - trailing `// ...` comments (including with zero separating whitespace, as
///   in `quest.gdb:1123`), and
/// - unescaped embedded `"` quotes (7 retail strings in `item.gdb` and
///   `quest.gdb`), by slicing between the first `"` and the final `"` prior to
///   any trailing `//` comment.
fn parse_quoted_value(line: usize, field: &str, raw_rest: &str) -> Result<String, GdbError> {
    let trimmed = raw_rest.trim();
    if !trimmed.starts_with('"') {
        return Err(GdbError::InvalidString {
            line,
            field: field.to_string(),
            value: trimmed.to_string(),
        });
    }

    // If there is a `//` with no `"` anywhere after it, treat it as a trailing
    // line comment (even with no whitespace before `//`, e.g. `"..."// xp`).
    let without_comment = match trimmed.rfind("//") {
        Some(pos) if !trimmed[pos + 2..].contains('"') => trimmed[..pos].trim_end(),
        _ => trimmed,
    };

    if without_comment.len() < 2 || !without_comment.ends_with('"') {
        return Err(GdbError::InvalidString {
            line,
            field: field.to_string(),
            value: trimmed.to_string(),
        });
    }

    Ok(without_comment[1..without_comment.len() - 1].to_string())
}

/// Parses a `.gdb` float value, allowing the single retail stray-apostrophe
/// typo (`monsters\snow_snake.gdb:7`: `wisdom float 10.0'`, which Ion Storm's
/// C `atof` accepted as `10.0`).
fn parse_float_value(line: usize, field: &str, raw_val: &str) -> Result<f64, GdbError> {
    let clean = strip_line_comment(raw_val).trim();
    if let Ok(v) = clean.parse::<f64>() {
        if v.is_finite() {
            return Ok(v);
        }
    }
    if let Some(stripped) = clean.strip_suffix('\'') {
        if let Ok(v) = stripped.parse::<f64>() {
            if v.is_finite() {
                return Ok(v);
            }
        }
    }
    Err(GdbError::InvalidFloat {
        line,
        field: field.to_string(),
        value: clean.to_string(),
    })
}

impl GdbFile {
    /// Parses a `.gdb` file from raw bytes (decoded as Windows-1252).
    pub fn parse(bytes: &[u8]) -> Result<Self, GdbError> {
        let decoded = decode_windows_1252(bytes);
        Self::parse_str(&decoded)
    }

    /// Parses a `.gdb` file from an already-decoded UTF-8 `&str`.
    pub fn parse_str(text: &str) -> Result<Self, GdbError> {
        let cleaned = strip_block_comments(text)?;

        enum State {
            TopLevel,
            ExpectOpenBrace {
                kind: GdbKind,
                name: String,
                header_line: usize,
            },
            InBlock {
                obj: GdbObject,
                open_line: usize,
            },
        }

        let mut state = State::TopLevel;
        let mut objects = Vec::new();

        for (idx, raw_line) in cleaned.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                continue;
            }

            match state {
                State::TopLevel => {
                    let effective = strip_line_comment(trimmed).trim();
                    if effective.is_empty() {
                        continue;
                    }
                    let Some(after_hash) = effective.strip_prefix('#') else {
                        return Err(GdbError::UnexpectedToken {
                            line: line_no,
                            detail: format!("expected `#<kind> <name>`, found `{effective}`"),
                        });
                    };
                    let Some((kind_tok, rest)) = split_first_token(after_hash) else {
                        return Err(GdbError::UnexpectedToken {
                            line: line_no,
                            detail: "empty `#` object header".to_string(),
                        });
                    };
                    let kind = GdbKind::parse(kind_tok);
                    let (name_part, inline_open) = match rest.strip_suffix('{') {
                        Some(prefix) => (prefix.trim(), true),
                        None => (rest.trim(), false),
                    };
                    if name_part.is_empty() {
                        return Err(GdbError::UnexpectedToken {
                            line: line_no,
                            detail: format!("missing object name after `#{kind_tok}`"),
                        });
                    }
                    if inline_open {
                        state = State::InBlock {
                            obj: GdbObject {
                                kind,
                                name: name_part.to_string(),
                                fields: Vec::new(),
                            },
                            open_line: line_no,
                        };
                    } else {
                        state = State::ExpectOpenBrace {
                            kind,
                            name: name_part.to_string(),
                            header_line: line_no,
                        };
                    }
                }
                State::ExpectOpenBrace {
                    kind,
                    name,
                    header_line,
                } => {
                    let effective = strip_line_comment(trimmed).trim();
                    if effective == "{" {
                        state = State::InBlock {
                            obj: GdbObject {
                                kind,
                                name,
                                fields: Vec::new(),
                            },
                            open_line: header_line,
                        };
                    } else {
                        return Err(GdbError::UnexpectedToken {
                            line: line_no,
                            detail: format!("expected `{{` to start `{name}`, found `{effective}`"),
                        });
                    }
                }
                State::InBlock { mut obj, open_line } => {
                    let non_comment = strip_line_comment(trimmed).trim();
                    if non_comment == "}" {
                        objects.push(obj);
                        state = State::TopLevel;
                        continue;
                    }

                    let Some((field_name, rest1)) = split_first_token(trimmed) else {
                        return Err(GdbError::UnexpectedToken {
                            line: line_no,
                            detail: format!("malformed field line `{trimmed}`"),
                        });
                    };
                    let Some((field_type, raw_val)) = split_first_token(rest1) else {
                        return Err(GdbError::UnexpectedToken {
                            line: line_no,
                            detail: format!("missing type/value on field `{field_name}`"),
                        });
                    };

                    let value = match field_type.to_ascii_lowercase().as_str() {
                        "string" => {
                            GdbValue::String(parse_quoted_value(line_no, field_name, raw_val)?)
                        }
                        "file" => GdbValue::File(parse_quoted_value(line_no, field_name, raw_val)?),
                        "int" => {
                            let clean = strip_line_comment(raw_val).trim();
                            let v = clean.parse::<i64>().map_err(|_| GdbError::InvalidInt {
                                line: line_no,
                                field: field_name.to_string(),
                                value: clean.to_string(),
                            })?;
                            GdbValue::Int(v)
                        }
                        "float" => {
                            GdbValue::Float(parse_float_value(line_no, field_name, raw_val)?)
                        }
                        other => {
                            return Err(GdbError::UnknownFieldType {
                                line: line_no,
                                field: field_name.to_string(),
                                ty: other.to_string(),
                            });
                        }
                    };

                    obj.fields.push(GdbField {
                        name: field_name.to_string(),
                        value,
                    });
                    state = State::InBlock { obj, open_line };
                }
            }
        }

        match state {
            State::TopLevel => Ok(Self { objects }),
            State::ExpectOpenBrace {
                name, header_line, ..
            }
            | State::InBlock {
                obj: GdbObject { name, .. },
                open_line: header_line,
            } => Err(GdbError::UnclosedBlock {
                line: header_line,
                name,
            }),
        }
    }

    /// Finds an object by name (case-insensitive) within this file.
    pub fn get(&self, name: &str) -> Option<&GdbObject> {
        self.objects
            .iter()
            .find(|o| o.name.eq_ignore_ascii_case(name))
    }

    /// Iterates over all objects of a specific [`GdbKind`] in this file.
    pub fn by_kind<'a>(&'a self, kind: &'a GdbKind) -> impl Iterator<Item = &'a GdbObject> + 'a {
        self.objects.iter().filter(move |o| &o.kind == kind)
    }
}

/// One object entry stored inside a [`GdbDatabase`], tagged with its source
/// `.gdb` filename.
#[derive(Debug, Clone, PartialEq)]
pub struct GdbEntry {
    pub source: String,
    pub object: GdbObject,
}

/// Aggregated RPG database across multiple `.gdb` files (e.g. all 107 files in
/// `OBJECTS.dat`), with O(1) case-insensitive lookup by object name.
#[derive(Debug, Default, Clone)]
pub struct GdbDatabase {
    entries: Vec<GdbEntry>,
    by_name: HashMap<String, usize>,
}

impl GdbDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds all objects from an already-parsed [`GdbFile`], recording `source`
    /// (e.g. `"weapon.gdb"` or `"monsters\\alley_goon.gdb"`).
    pub fn add_file(&mut self, source: impl Into<String>, file: GdbFile) {
        let source = source.into();
        for object in file.objects {
            let idx = self.entries.len();
            self.by_name.insert(object.name.to_ascii_lowercase(), idx);
            self.entries.push(GdbEntry {
                source: source.clone(),
                object,
            });
        }
    }

    /// Parses raw `.gdb` bytes and adds all parsed objects into the database,
    /// returning the number of objects added.
    pub fn parse_and_add(
        &mut self,
        source: impl Into<String>,
        bytes: &[u8],
    ) -> Result<usize, GdbError> {
        let file = GdbFile::parse(bytes)?;
        let count = file.objects.len();
        self.add_file(source, file);
        Ok(count)
    }

    /// Total number of objects across all loaded `.gdb` files.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// All loaded entries (with source filename) in insertion order.
    pub fn entries(&self) -> &[GdbEntry] {
        &self.entries
    }

    /// Looks up an object by name (case-insensitive) in O(1) time.
    pub fn get(&self, name: &str) -> Option<&GdbObject> {
        self.by_name
            .get(&name.to_ascii_lowercase())
            .map(|&idx| &self.entries[idx].object)
    }

    /// Iterates over all objects matching `kind`.
    pub fn by_kind<'a>(&'a self, kind: &'a GdbKind) -> impl Iterator<Item = &'a GdbObject> + 'a {
        self.entries
            .iter()
            .map(|e| &e.object)
            .filter(move |o| &o.kind == kind)
    }

    /// Iterates over all objects whose `"type"` string field matches `ty`
    /// (case-insensitive), e.g. `"weapon"`, `"item"`, `"quest"`, `"sub_quest"`,
    /// `"battleskill"`, `"mystech"`, `"shield"`, `"aux"`, `"money"`, `"bug"`.
    pub fn by_type<'a>(&'a self, ty: &'a str) -> impl Iterator<Item = &'a GdbObject> + 'a {
        self.entries
            .iter()
            .map(|e| &e.object)
            .filter(move |o| o.object_type().is_some_and(|t| t.eq_ignore_ascii_case(ty)))
    }

    /// Iterates over all `#quest` objects.
    pub fn quests(&self) -> impl Iterator<Item = &GdbObject> {
        self.by_kind(&GdbKind::Quest)
    }

    /// Iterates over all `#monster` objects.
    pub fn monsters(&self) -> impl Iterator<Item = &GdbObject> {
        self.by_kind(&GdbKind::Monster)
    }

    /// Iterates over all `#npc` (party member) objects.
    pub fn npcs(&self) -> impl Iterator<Item = &GdbObject> {
        self.by_kind(&GdbKind::Npc)
    }

    /// Iterates over all `#mystech` objects.
    pub fn mystech(&self) -> impl Iterator<Item = &GdbObject> {
        self.by_kind(&GdbKind::Mystech)
    }

    /// Iterates over all `#level` objects.
    pub fn levels(&self) -> impl Iterator<Item = &GdbObject> {
        self.by_kind(&GdbKind::Level)
    }
}
