//! Parser for Anachronox's `.ape` format (137 real files, all inside
//! `GAMEFLOW.dat`): a binary dialogue/script format driving NPC conversations,
//! ambient scripted events, and scene triggers.
//!
//! No public specification exists for `.ape`. The layout below was
//! reverse-engineered from scratch by hex-inspecting real files (via
//! `anox-adat`) and cross-referencing embedded dialogue strings, following
//! this repo's established discipline: validated against all 137 real
//! files in `GAMEFLOW.dat` (see `examples/validate.rs`), not just samples.
//!
//! # What's confirmed
//!
//! **File header** (8 bytes, constant across all 137 real files):
//! `u32 LE` magic `= 317`, then `i32 LE = -1`. Meaning of these two values
//! beyond "constant" is not determined (no second file format uses `317`
//! as a magic anywhere else in this project).
//!
//! **String encoding** (the actual confirmed, load-bearing discovery): the
//! rest of the file is a dense binary stream in which **every piece of
//! text is framed identically**:
//!
//! ```text
//! u32 LE length   - byte count of the string body INCLUDING its trailing NUL
//! [u8; length]    - the string's bytes, Windows-1252 (not strict ASCII or
//!                   UTF-8 - e.g. a real speaker name "Dim Jos\xE9" uses
//!                   0xE9 ('é'), the same situation `anox-entity` already
//!                   hit decoding `entity.dat`), last byte always 0x00
//! ```
//!
//! This framing was confirmed two ways: (1) arithmetically, by scanning
//! every real file for 4-byte-aligned-nowhere-in-particular runs where
//! `length` bytes later the last byte is exactly `0x00` and every
//! preceding byte is `>= 0x20` (no raw control bytes mid-string) - this
//! matched with zero exceptions across dozens of real speaker names,
//! dialogue lines, player choice text, animation/gesture tag keywords, and
//! texture paths; (2) by cross-checking against *all* 137 real files at
//! once (see `examples/validate.rs`): this scan alone (skipping forward
//! byte-by-byte whenever it *doesn't* match, i.e. with zero prior
//! knowledge of the surrounding binary structure) consistently accounts
//! for 35-69% of every file's bytes as valid strings, file after file,
//! with no crashes or pathological mismatches - a coincidental false
//! match rate anywhere near that consistent would be essentially
//! impossible if the framing rule were wrong.
//!
//! Empty strings (`length == 1`, i.e. just the NUL) are common and
//! meaningful - they mark unset/optional fields in the surrounding binary
//! records (confirmed by their frequent appearance in otherwise-regular
//! positions between known tag strings).
//!
//! # What's recognized but not fully decoded: the dialogue-line template
//!
//! The dialogue content in these files follows a clear repeating shape,
//! confirmed by eye across many real occurrences (e.g. `rowdys.ape`'s
//! "Dim Jos" conversations, `zordos.ape`'s "Zordo" conversations):
//!
//! ```text
//! <speaker name>          e.g. "Dim Jos", "Zordo"
//! <dialogue line text>
//! "left" | "right"        confirmed as the only two values seen (6581 vs
//!                         68 occurrences across the full corpus) - almost
//!                         certainly which side of the screen the
//!                         speaker's portrait appears on
//! <gesture tag>           e.g. "amb_i", "gest_g" - varies per line
//! "_click_"
//! <target>                e.g. "playerchar0" - always this value in every
//!                         sample checked, not confirmed universal
//! <style tag>             e.g. "style_embrace"
//! <extra tag>             e.g. "_anox10"
//! ... zero or more empty strings ...
//! <picture>               e.g. "sendernet/underline.pcx" - a UI texture
//! ... zero or more empty strings ...
//! <id>                    e.g. "6:0102", "5:0116" - a recurring
//!                         "N:NNNN"-shaped token, likely a cross-reference
//!                         or jump target, not decoded
//! ... zero or more player dialogue-choice strings ...
//! ```
//!
//! This is exposed as a best-effort [`DialogueLine`] via
//! [`ApeFile::dialogue_lines`] - "best-effort" because the *boundary*
//! between one block's trailing choice strings and the next block's
//! speaker name is a heuristic (anchored on the `"left"`/`"right"` marker
//! three strings after a candidate speaker), not a separately confirmed
//! explicit "choice count" field. No such count field was found: the
//! binary data between tag strings and between a block's end and the
//! next block's start contains a repeating ~48-byte sub-record (observed
//! 3x identically = 144 bytes in some gaps, suspected to hold embedded
//! `f32` values - plausibly camera or timing data) whose field-level
//! layout was **not** decoded - this is explicitly out of scope for this
//! pass, flagged here rather than guessed at.
//!
//! # What's confirmed: most `.ape` files are per-map scripts
//!
//! 96/137 (70%) of real `.ape` files share their base name with a real
//! `.bsp` map in `MAPS.dat` exactly, case-insensitively (e.g.
//! `zordos.bsp` <-> `zordos.ape`, `bricksd.bsp` <-> `bricksd.ape`,
//! `greattree.bsp` <-> `greattree.ape`) - not a coincidence, confirmed by
//! hand-inspecting several matched files. The remaining 41 are either
//! numbered cross-map "global" state scripts (`global00.ape` .. `global99.ape`,
//! not all numbers present) or standalone UI/kiosk scripts unrelated to
//! any single map (`casinox.ape`, `sendernet.ape`, `palview.ape`, ...).
//!
//! Not every per-map `.ape` is NPC dialogue, either: the smallest one,
//! `greattree.ape` (563 bytes), is a **linear level-enter event script**
//! with no dialogue shape at all - its strings decode straight through as
//! `applylevelconfiguration greattree`, `playlevelmusic
//! mp3/democratus/democdungeonfinal.mp3`, `complete_quest "Kill the
//! Waugees"`, `add_quest "Doren Report Back"`, `ANOX_WAUGEES_DEAD`, `map
//! doren` - configure the level, play its music, resolve quest state, and
//! transition to the next map, all unconditionally in file order. Larger
//! per-map files (e.g. `bricksd.ape`, 187KB) mix this kind of straight-
//! line scripting with real multi-NPC dialogue content.
//!
//! # What's confirmed: real quest-state script commands
//!
//! Real `add_quest`/`complete_quest`/`cancel_quest`/`is_quest_done` calls
//! (`quest.gdb`'s own documented `QUEST COMMANDS`, e.g. `extern add_quest
//! "The Name of The Quest"`) are embedded directly as **complete, plain
//! string tokens** - no separate binary command encoding, and nothing to
//! do with the undecoded ~48-byte sub-records above. A string like
//! `"add_quest \"Go See the Burgomaster\""` is found by the exact same
//! confirmed string-scan that produces every other [`ApeFile::strings`]
//! entry; [`ApeFile::quest_commands`] just recognizes the shape. Confirmed
//! across all 137 real files: 891 occurrences (304 `add_quest`, 237
//! `complete_quest`, 2 `cancel_quest`, 348 `is_quest_done`), of which
//! 816/882 quoted-name occurrences (92.5%) name a real `OBJECTS.dat ::
//! quest.gdb` `#quest` entry exactly (cross-checked in
//! `examples/validate.rs` against that independent corpus) - strong
//! confirmation this isn't a string-shape coincidence. The remaining
//! ~7.5% (e.g. `global98.ape`'s large `"quest1"`.."quest32"`
//! gamevar-numbered sequence) consistently name quests that don't exist in
//! the shipped `quest.gdb` - real evidence of content cut from the final
//! retail game, not a parsing gap.
//!
//! The compiled stream also carries direct flow links: some string tokens
//! are followed by `0xFFFF` and a bank-entry ID, and the control section
//! after the dialogue terminator stores switch IDs and their command
//! strings. [`ApeFile::switches`] associates quest commands with those
//! switch IDs; validated against all **867/867** quest-command occurrences
//! in switch sections across the 137 retail `GAMEFLOW.dat` scripts. This
//! recovers direct links, but does not execute nested switches or evaluate
//! their compiled boolean conditions. A linked command is not necessarily
//! unconditionally executable.
//!
//! # What's NOT confirmed / explicitly out of scope
//!
//! - The two header fields' meaning beyond their constant values.
//! - The exact binary layout of the ~48-byte repeating sub-records that
//!   fill the gaps between tag strings (possibly camera/timing data).
//! - Whether an explicit "number of choices" field exists (none found;
//!   [`ApeFile::dialogue_lines`]'s choice-boundary detection is heuristic).
//! - The `.pcx` image format referenced by `picture` fields, and the
//!   `.txt` files also present in `GAMEFLOW.dat` - out of scope for this
//!   pass (see `GOALS.md`).
//! - Whether `.ape` files elsewhere (`BATTLE.dat` has 38 more) use the
//!   identical format - not checked, only `GAMEFLOW.dat`'s 137 were
//!   validated.

use std::fmt;

const MAGIC: u32 = 317;

fn read_u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn read_i32_le(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

/// Decodes bytes as Windows-1252 (not strict ASCII/UTF-8 - every byte
/// value maps to exactly one `char`, so this never fails, matching the
/// lossy decode `anox-entity` already needed for the same kind of data).
fn decode_windows1252(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// One confirmed length-prefixed string token, in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApeString {
    /// Absolute byte offset of this token's `u32` length prefix.
    pub offset: usize,
    /// Decoded text, with the trailing NUL already stripped. May be empty.
    pub text: String,
    /// Bank-entry flow target stored after this token, when present.
    pub flow_id: Option<u32>,
}

/// A best-effort grouping of consecutive [`ApeString`]s into one dialogue
/// line - see the module docs' "What's recognized but not fully decoded"
/// section for exactly how confident each field is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogueLine {
    pub speaker: String,
    pub text: String,
    /// Always `"left"` or `"right"` in the real corpus.
    pub side: String,
    /// Non-empty tag strings between `side` and `picture` (gesture,
    /// `_click_`, target, style, extra tag, in file order) - not split
    /// into named fields since which tags are always present isn't
    /// separately confirmed.
    pub tags: Vec<String>,
    /// The first subsequent string that looks like an image reference
    /// (contains `.pcx`, `.tga`, or `.png`), if any.
    pub picture: Option<String>,
    /// Non-empty strings following `picture` (or `tags` if no picture was
    /// found) up to the next detected dialogue-line boundary or EOF -
    /// typically player dialogue-choice text.
    pub choices: Vec<String>,
    /// Flow IDs aligned with `choices`; `None` means no direct target was
    /// decoded for that string.
    pub choice_flows: Vec<Option<u32>>,
}

#[derive(Debug)]
pub enum ApeError {
    TooShort,
    BadMagic(u32),
}

impl fmt::Display for ApeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApeError::TooShort => write!(f, "file too short to contain an .ape header"),
            ApeError::BadMagic(m) => write!(f, "not a recognized .ape file (magic {m}, expected {MAGIC})"),
        }
    }
}

impl std::error::Error for ApeError {}

/// A parsed `.ape` file.
#[derive(Debug, Clone)]
pub struct ApeFile {
    /// Header `u32` at offset 0. Always `317` in the real corpus.
    pub magic: u32,
    /// Header `i32` at offset 4. Always `-1` in the real corpus.
    pub field1: i32,
    /// Every confirmed length-prefixed string token found in the file,
    /// in file order (including empty strings - see module docs).
    pub strings: Vec<ApeString>,
    /// Compiled switch records and any quest commands they contain.
    pub switches: Vec<ApeSwitch>,
    /// Whether a dialogue section precedes the switch table.
    pub has_dialogue_section: bool,
}

impl ApeFile {
    /// Parses a `.ape` file's raw bytes (already extracted from
    /// `GAMEFLOW.dat` via `anox-adat`).
    ///
    /// Scans the whole file for the confirmed string-token framing
    /// (`u32` length, including trailing NUL, followed by that many
    /// Windows-1252 bytes ending in `0x00`), skipping forward one byte at
    /// a time through any binary data that doesn't match. This never
    /// fails on real retail data (validated against all 137 files) - it
    /// simply finds fewer/more strings depending on content.
    pub fn parse(data: &[u8]) -> Result<Self, ApeError> {
        if data.len() < 8 {
            return Err(ApeError::TooShort);
        }
        let magic = read_u32_le(data, 0);
        if magic != MAGIC {
            return Err(ApeError::BadMagic(magic));
        }
        let field1 = read_i32_le(data, 4);

        let mut strings = Vec::new();
        let mut i = 0usize;
        while i + 4 <= data.len() {
            if let Some(len) = valid_string_len_at(data, i) {
                let body = &data[i + 4..i + 4 + len - 1];
                let after = i + 4 + len;
                let flow_id = (after + 6 <= data.len() && data[after..after + 2] == [0xff, 0xff])
                    .then(|| read_u32_le(data, after + 2))
                    .filter(|&id| id >= 10_000);
                strings.push(ApeString { offset: i, text: decode_windows1252(body), flow_id });
                i += 4 + len;
            } else {
                i += 1;
            }
        }

        let dialogue_end = data
            .get(16..)
            .and_then(|tail| tail.windows(4).position(|w| w == [0xfe, 0xff, 0xff, 0xff]))
            .map(|p| p + 16);
        let has_dialogue_section = dialogue_end.is_some();
        let switches = dialogue_end.map(|end| parse_switches(data, &strings, end + 4)).unwrap_or_default();

        Ok(Self { magic, field1, strings, switches, has_dialogue_section })
    }

    /// Groups [`ApeFile::strings`] into best-effort [`DialogueLine`]s - see
    /// the module docs for exactly what's heuristic about this. Returns
    /// entries in file order; non-dialogue strings (anything not captured
    /// by a line's `tags`/`picture`/`choices`) are silently skipped.
    pub fn dialogue_lines(&self) -> Vec<DialogueLine> {
        let s = &self.strings;
        let mut lines = Vec::new();
        let mut i = 0usize;
        while i + 2 < s.len() {
            let is_side = |t: &str| t == "left" || t == "right";
            if !s[i].text.is_empty() && !s[i + 1].text.is_empty() && is_side(&s[i + 2].text) {
                let speaker = s[i].text.clone();
                let text = s[i + 1].text.clone();
                let side = s[i + 2].text.clone();
                let mut j = i + 3;

                let mut tags = Vec::new();
                let mut picture = None;
                // Tags: consume non-empty strings up to (and including) a
                // picture-shaped one, stopping early if we hit the start
                // of the NEXT block first.
                while j < s.len() && !starts_next_block(s, j) {
                    if s[j].text.is_empty() {
                        j += 1;
                        continue;
                    }
                    let is_picture =
                        s[j].text.contains(".pcx") || s[j].text.contains(".tga") || s[j].text.contains(".png");
                    if is_picture {
                        picture = Some(s[j].text.clone());
                        j += 1;
                        break;
                    }
                    tags.push(s[j].text.clone());
                    j += 1;
                    // Safety valve only (every real block sampled had a
                    // picture within a handful of tags) - a pathological
                    // run of non-empty, non-picture strings shouldn't be
                    // consumed as "tags" forever.
                    if tags.len() >= 20 {
                        break;
                    }
                }
                // Skip any empty strings and the "N:NNNN"-shaped id token
                // between the picture and the choices.
                while j < s.len() && !starts_next_block(s, j) {
                    if s[j].text.is_empty() || looks_like_id_token(&s[j].text) {
                        j += 1;
                    } else {
                        break;
                    }
                }
                let mut choices = Vec::new();
                let mut choice_flows = Vec::new();
                while j < s.len() && !starts_next_block(s, j) {
                    if !s[j].text.is_empty() {
                        choices.push(s[j].text.clone());
                        choice_flows.push(s[j].flow_id);
                    }
                    j += 1;
                }

                lines.push(DialogueLine { speaker, text, side, tags, picture, choices, choice_flows });
                i = j.max(i + 1);
            } else {
                i += 1;
            }
        }
        lines
    }

    /// Extracts real quest-state script commands from [`ApeFile::strings`]
    /// (see [`QuestCommand`] docs for how these were found). No binary
    /// decoding is needed: each command is already one complete, plain
    /// Windows-1252 string token (e.g. `"add_quest \"Go See the
    /// Burgomaster\""`), found by the exact same confirmed string-scan
    /// that already produces [`ApeFile::strings`]. Skips the 2/891 real
    /// `cancel_quest` occurrences that reference a gamevar instead of a
    /// literal quoted quest name (e.g. `cancel_quest @dbgdb_name$`, a
    /// developer/debug-console variant - see module docs).
    pub fn quest_commands(&self) -> Vec<QuestCommand> {
        self.strings.iter().filter_map(|s| QuestCommand::parse(&s.text)).collect()
    }

    /// Returns quest commands from simple level-transition scripts only.
    /// No-dialogue global scripts are intentionally excluded: their commands
    /// may be called by unrelated story events rather than map entry.
    pub fn map_transition_quest_commands(&self) -> Vec<QuestCommand> {
        let ends_in_map_transition = self.strings.iter().rev().find(|s| !s.text.is_empty()).is_some_and(|s| s.text.starts_with("map "));
        if self.has_dialogue_section || !ends_in_map_transition {
            return Vec::new();
        }
        self.quest_commands()
    }
}

/// A real quest-state script command, confirmed embedded as a complete,
/// plain string inside `.ape` dialogue data (891 occurrences across the
/// 137 real `GAMEFLOW.dat` files: 304 `add_quest`, 237 `complete_quest`, 2
/// `cancel_quest`, 348 `is_quest_done`) - not inside the undecoded ~48-byte
/// binary sub-record mentioned in the module docs (that record's contents
/// remain unrelated and unknown; these commands needed no new binary
/// decoding at all, just recognizing an existing string's shape). Matches
/// `quest.gdb`'s own documented `QUEST COMMANDS` comment
/// (`extern add_quest "..."`, `extern complete_quest "..."`, `extern
/// cancel_quest "..."`, `extern is_quest_done "..." GAMEVAR`) and every
/// quoted quest name observed matches a real `quest.gdb` `#quest` entry
/// name exactly (spot-checked by hand: `"Go See the Burgomaster"`, `"Find
/// Emergency Shutoff"`, `"Decipher The Codes"`, `"Go To Whackmaster"` are
/// all real `quest.gdb` entries).
///
/// Containing switch IDs are available through [`ApeFile::switches`], and
/// choice tokens expose their direct flow IDs through [`ApeString::flow_id`].
/// Nested switch/goto execution and compiled boolean conditions remain
/// undecoded, so these records describe links without claiming the linked
/// command is unconditionally executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestCommand {
    AddQuest(String),
    CompleteQuest(String),
    CancelQuest(String),
    IsQuestDone { quest: String, gamevar: String },
}

impl QuestCommand {
    /// Parses one [`ApeString`]'s text as a quest command, if it looks like
    /// one. `None` for ordinary dialogue/tag/choice strings, and for the
    /// 2 real `cancel_quest @gamevar` debug-console occurrences that don't
    /// quote a literal quest name.
    fn parse(text: &str) -> Option<Self> {
        fn quoted_arg(rest: &str) -> Option<&str> {
            rest.strip_prefix('"')?.strip_suffix('"')
        }
        if let Some(rest) = text.strip_prefix("add_quest ") {
            return Some(QuestCommand::AddQuest(quoted_arg(rest)?.to_string()));
        }
        if let Some(rest) = text.strip_prefix("complete_quest ") {
            return Some(QuestCommand::CompleteQuest(quoted_arg(rest)?.to_string()));
        }
        if let Some(rest) = text.strip_prefix("cancel_quest ") {
            return Some(QuestCommand::CancelQuest(quoted_arg(rest)?.to_string()));
        }
        if let Some(rest) = text.strip_prefix("is_quest_done ") {
            let (quoted, gamevar) = rest.rsplit_once(' ')?;
            return Some(QuestCommand::IsQuestDone { quest: quoted_arg(quoted)?.to_string(), gamevar: gamevar.to_string() });
        }
        None
    }
}

/// A compiled `.ape` switch record with its bank-entry identifier and
/// quest-state commands. Other script commands remain available in
/// `ApeFile::strings` but are not interpreted here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApeSwitch {
    pub id: u32,
    pub quest_commands: Vec<QuestCommand>,
}

fn parse_switches(data: &[u8], strings: &[ApeString], start: usize) -> Vec<ApeSwitch> {
    if start + 8 > data.len() {
        return Vec::new();
    }

    let mut referenced_ids: std::collections::HashSet<u32> = strings.iter().filter_map(|s| s.flow_id).collect();
    for string in strings {
        if let Some((bank, entry)) = string.text.trim().split_once(':') {
            if let (Ok(bank), Ok(entry)) = (bank.parse::<u32>(), entry.trim().parse::<u32>()) {
                if entry < 10_000 {
                    if let Some(id) = bank.checked_mul(10_000).and_then(|id| id.checked_add(entry)) {
                        referenced_ids.insert(id);
                    }
                }
            }
        }
    }

    let boundaries: Vec<usize> = data[start..]
        .windows(9)
        .enumerate()
        .filter_map(|(i, bytes)| {
            if bytes[0] != b'E' {
                return None;
            }
            let id = read_u32_le(bytes, 1);
            let command_count = read_u32_le(bytes, 5);
            (id >= 10_000 && command_count <= 16 && referenced_ids.contains(&id)).then_some(start + i)
        })
        .collect();

    let first_id = read_u32_le(data, start);
    if first_id < 10_000 {
        return Vec::new();
    }
    let mut records = vec![(start, first_id)];
    for &boundary in &boundaries {
        let id = read_u32_le(data, boundary + 1);
        if boundary + 5 < data.len() && id >= 10_000 && records.last().is_some_and(|(previous, _)| boundary > previous + 8) {
            records.push((boundary + 1, id));
        }
    }

    records
        .iter()
        .enumerate()
        .map(|(i, &(record_start, id))| {
            let end = boundaries.get(i).copied().unwrap_or(data.len());
            let quest_commands = strings
                .iter()
                .filter(|s| s.offset >= record_start + 8 && s.offset < end)
                .filter_map(|s| QuestCommand::parse(&s.text))
                .collect();
            ApeSwitch { id, quest_commands }
        })
        .collect()
}

fn starts_next_block(s: &[ApeString], j: usize) -> bool {
    j + 2 < s.len()
        && !s[j].text.is_empty()
        && !s[j + 1].text.is_empty()
        && (s[j + 2].text == "left" || s[j + 2].text == "right")
}

/// `"N:NNNN"`-shaped tokens like `"6:0102"`/`"5:0116"` seen between a
/// line's picture and its choices - not decoded, just recognized well
/// enough to skip over when grouping dialogue lines.
fn looks_like_id_token(s: &str) -> bool {
    let Some((a, b)) = s.split_once(':') else { return false };
    !a.is_empty() && !b.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit())
}

/// Returns the full token byte length (`4 + len`, including the length
/// prefix itself) if a valid string token starts at `p`, per the
/// confirmed framing: `u32 LE length` (body byte count including a
/// trailing NUL), then `length` bytes with no control characters
/// (`< 0x20`) except the mandatory final `0x00`.
fn valid_string_len_at(data: &[u8], p: usize) -> Option<usize> {
    let len = read_u32_le(data, p) as usize;
    if len == 0 || len > 65536 {
        return None;
    }
    if p + 4 + len > data.len() {
        return None;
    }
    let body = &data[p + 4..p + 4 + len];
    if body[len - 1] != 0x00 {
        return None;
    }
    if body[..len - 1].iter().any(|&b| b < 0x20) {
        return None;
    }
    Some(len)
}

/// One lore entry parsed from a `GAMEFLOW.dat :: fatima\glossary*.txt` file
/// (`@ <Term>. <Body>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlossaryEntry {
    pub term: String,
    pub body: String,
}

/// Decodes a `GAMEFLOW.dat` `.txt` prose/terminal/credits/glossary file from
/// Windows-1252 bytes (`0xE1` = `á`, `0xF1` = `ñ`, etc.) into a normalized
/// LF-delimited UTF-8 `String`.
pub fn decode_gameflow_text(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b == b'\r' {
            continue;
        }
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

/// Parses `@ <Term>. <Body>` entries from a `GAMEFLOW.dat :: fatima\glossary*.txt`
/// file (handling multi-line paragraphs and optional non-`@` title headers like
/// `GLOSSARY OF INFORMATION`).
pub fn parse_glossary(bytes: &[u8]) -> Vec<GlossaryEntry> {
    let text = decode_gameflow_text(bytes);
    let mut entries: Vec<GlossaryEntry> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix('@') {
            let rest = rest.trim();
            let (term, body) = if let Some((t, b)) = rest.split_once('.') {
                (t.trim().to_string(), b.trim().to_string())
            } else {
                (rest.to_string(), String::new())
            };
            if !term.is_empty() {
                entries.push(GlossaryEntry { term, body });
            }
        } else if let Some(last) = entries.last_mut() {
            if !last.body.is_empty() {
                last.body.push(' ');
            }
            last.body.push_str(line);
        }
    }
    entries
}
