//! Complete binary parser and flow/condition interpreter for Anachronox's
//! `.ape` format (137 files in `GAMEFLOW.dat` + 38 files in `BATTLE.dat` =
//! 175 retail files total), plus `GAMEFLOW.dat` `.txt`/glossary decoders.
//!
//! # Confirmed `.ape` binary format (`dparse` v3.17)
//!
//! Every `.ape` file is compiled by Ion Storm's `dparse.exe` v3.17 and parses
//! deterministically from byte 0 to exact EOF with zero skipped bytes:
//!
//! ```text
//! u32 LE       magic = 317 (0x013D, dparse v3.17)
//! i32 LE       dialogue_header = -1 (0xFFFFFFFF)
//! Window*      0 or more `#window` records (each begins with `u32 id != 0`)
//! u32 LE       end_of_dialogues = 0
//! i32 LE       switch_header = -2 (0xFFFFFFFE)
//! Switch*      0 or more `#switch` records (each begins with `u32 id != 0`)
//! u32 LE       end_of_file = 0
//! ```
//!
//! ## Primitives
//!
//! - **String (`ape_str`)**: `u32 LE len` followed by `len` Windows-1252 bytes
//!   ending in `0x00` (when `len == 0`, no bytes follow and the string is
//!   absent/empty).
//! - **Logic expression tree (`LogicExpr`)**: pre-order stream of
//!   `(treeloc: u64 LE, payload)` nodes rooted at `treeloc = 1` (left child =
//!   `loc * 4 + 1`, right child = `loc * 4 + 2`) terminated by `treeloc = 0`.
//!   Each internal node writes `info: u16 LE`:
//!   - low byte `info & 0xFF`: operator (`1=||`, `2=&&`, `3=^^`, `4=>`, `5=<`,
//!     `6=>=`, `7=<=`, `8===`, `9=+`, `10=-`, `11=*`, `12=/`, `13=!=`).
//!   - high byte `info & 0xFF00`: leaf-kind flags for left (`0x0500` FloatVar,
//!     `0x1100` StringVar, `0x0400` FloatConst, `0x1000` StringConst, else
//!     sub-expression) and right (`0x0A00` FloatVar, `0x2200` StringVar,
//!     `0x0800` FloatConst, `0x2000` StringConst, else sub-expression).
//! - **Format parameter list (`FormatParam`)**: sequence of `u16 LE kind`
//!   entries terminated by `0xFFFF`, encoding printf-style arguments attached
//!   to title/body/xyprint/choice/switch strings.
//!
//! ## `#window` record
//!
//! Starts with `id: u32 LE` (`bank * 10000 + entry`), followed by single-byte
//! tagged chunks until `'E'` (`0x45`):
//! - `'T'` Title fragment: `cond`, `text`, `params`
//! - `'B'` Body fragment: `cond`, `text`, `params`
//! - `'P'` XYPrint fragment: 6 `logic` exprs, `style`, `text`, `cond`, `params`
//! - `'M'` Cam fragment: 4 optional strings + 12 `u16` values
//! - `'Y'` Talk fragment: 4 optional strings + 2 `u32` values
//! - `'A'` StartConsole string, `'N'` FinishConsole string
//! - `'1'` StartSwitch `u32`, `'2'` ThinkSwitch `u32`, `'3'` FinishSwitch `u32`
//! - `'W'` WinStyle string, `'F'` FontName string, `'S'` SoundName string
//! - `'L'` Flags `u32`, `'D'` 4 RGBA `u32`s, `'G'` 4 Geometry `logic` exprs
//! - `'V'` SetVar: `name`, `value_expr`
//! - `'H'` Child/Subwindow: `cond`, `window_id: u32`
//! - `'I'` Image: `cond`, `path`, 4 geometry `logic` exprs, `flags: u32`
//! - `'C'` Choice: `cond`, `text`, `params`, `flow_id: u32`
//! - `'O'` Goto/NextWindow string (e.g. `"6:0102"`)
//! - `'E'` End of window
//!
//! Historical note: an earlier pass over the pre-compiled string layout
//! left three things "unpinned" that the compiled format above resolves
//! completely (all re-confirmed corpus-wide: 175/175 files parse to
//! exact EOF with zero skipped bytes — the parser contains no
//! skip/seek at all, and unknown fragment tags are errors):
//! - The header values are dparse constants, enforced on parse:
//!   `magic = 317` (dparse v3.17), dialogue header `-1`, switch header
//!   `-2` (the latter two are section sentinels, not fields).
//! - The "~48-byte binary sub-records between tag strings, plausibly
//!   camera/timing data with embedded `f32`-looking values" are the
//!   `'M'` cam and `'Y'` talk fragments sitting between the title/body
//!   strings of a dialogue window: `'M'` encodes to a modal/minimum 46
//!   bytes (5,348/6,766 records; 4 short strings + 12 `u16` params —
//!   the "embedded floats" in old hex dumps) and `'Y'` to 46–62 bytes
//!   (modal 52; 4 strings + 2 `u32`).
//! - Player choices need no count field or heuristic: each `'C'`
//!   fragment carries its own `flow_id`, and
//!   [`ApeFile::dialogue_lines`] projects strictly-parsed compiled
//!   windows (speaker/body/side-filtered) with those exact choices —
//!   1,355 choices across 363 choice-bearing lines corpus-wide.
//!
//! ## `#switch` record
//!
//! Starts with `id: u32 LE`, followed by a pre-order tree of `SwitchNode`
//! records rooted at `treeloc = 1` (`on_true = loc * 4 + 1`,
//! `on_false = loc * 4 + 2`, `next = loc * 4 + 3`), terminated by
//! `treeloc = 0` (`u64 LE`) and `'E'` (`0x45`). Each node stores:
//! `treeloc: u64`, `cmd_type: u8` (`0x00..=0x15`), `command: ape_str`,
//! `params: Vec<FormatParam>`, `logic: Option<LogicExpr>`.

use std::collections::{HashMap, HashSet};
use std::fmt;

const MAGIC: u32 = 317;
const DIALOGUE_HEADER: i32 = -1;
const SWITCH_HEADER: i32 = -2;

/// Decodes a Windows-1252 byte slice into a UTF-8 `String` (preserving
/// `0x80..=0x9F` punctuation and `0xA0..=0xFF` accented Latin-1 characters).
fn decode_windows1252(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        out.push(win1252_char(b));
    }
    out
}

fn win1252_char(b: u8) -> char {
    match b {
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
        _ => b as char,
    }
}

/// Errors returned while parsing a compiled `.ape` binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApeError {
    TooShort,
    BadMagic(u32),
    BadSectionHeader {
        offset: usize,
        expected: i32,
        got: i32,
    },
    Truncated {
        offset: usize,
        needed: usize,
    },
    InvalidWindowTag {
        offset: usize,
        tag: u8,
    },
    InvalidSwitchEnd {
        offset: usize,
        got: u8,
    },
    InvalidSwitchOpcode {
        offset: usize,
        opcode: u8,
    },
    InvalidLogicOp {
        offset: usize,
        op: u8,
    },
    InvalidTree {
        offset: usize,
        detail: String,
    },
    TrailingBytes {
        remaining: usize,
    },
}

impl fmt::Display for ApeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApeError::TooShort => write!(f, "file too short to contain an .ape header"),
            ApeError::BadMagic(m) => write!(
                f,
                "not a recognized .ape file (magic {m}, expected {MAGIC})"
            ),
            ApeError::BadSectionHeader {
                offset,
                expected,
                got,
            } => {
                write!(
                    f,
                    "unexpected section header at {offset:#x}: got {got}, expected {expected}"
                )
            }
            ApeError::Truncated { offset, needed } => {
                write!(f, "unexpected EOF at {offset:#x} (needed {needed} bytes)")
            }
            ApeError::InvalidWindowTag { offset, tag } => {
                write!(
                    f,
                    "unknown #window tag 0x{tag:02x} ('{}') at {offset:#x}",
                    *tag as char
                )
            }
            ApeError::InvalidSwitchEnd { offset, got } => {
                write!(
                    f,
                    "expected 'E' at end of #switch at {offset:#x}, got 0x{got:02x}"
                )
            }
            ApeError::InvalidSwitchOpcode { offset, opcode } => {
                write!(f, "unknown #switch opcode 0x{opcode:02x} at {offset:#x}")
            }
            ApeError::InvalidLogicOp { offset, op } => {
                write!(f, "unknown logic operator 0x{op:02x} at {offset:#x}")
            }
            ApeError::InvalidTree { offset, detail } => {
                write!(f, "invalid APE tree at {offset:#x}: {detail}")
            }
            ApeError::TrailingBytes { remaining } => {
                write!(
                    f,
                    "{remaining} unexpected trailing bytes after APE EOF marker"
                )
            }
        }
    }
}

impl std::error::Error for ApeError {}

/// Binary reader cursor that also records every length-prefixed string token
/// in file order for [`ApeFile::strings`].
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    strings: Vec<ApeString>,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            strings: Vec::new(),
        }
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], ApeError> {
        if self.pos + n > self.data.len() {
            return Err(ApeError::Truncated {
                offset: self.pos,
                needed: n,
            });
        }
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, ApeError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, ApeError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, ApeError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, ApeError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_u64(&mut self) -> Result<u64, ApeError> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_f32(&mut self) -> Result<f32, ApeError> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Reads an `ape_str`: `u32 len` (0 = absent/empty with 0 bytes; otherwise
    /// `len` Windows-1252 bytes ending in NUL). Records non-zero-length tokens
    /// in `self.strings` and returns `(text, Some(string_index))` when recorded.
    fn read_ape_str_tracked(&mut self) -> Result<(String, Option<usize>), ApeError> {
        let offset = self.pos;
        let len = self.read_u32()? as usize;
        if len == 0 {
            return Ok((String::new(), None));
        }
        let raw = self.read_bytes(len)?;
        let body = if raw.last() == Some(&0) {
            &raw[..len - 1]
        } else {
            raw
        };
        let text = decode_windows1252(body);
        let idx = self.strings.len();
        self.strings.push(ApeString {
            offset,
            text: text.clone(),
            flow_id: None,
        });
        Ok((text, Some(idx)))
    }

    fn read_ape_str(&mut self) -> Result<String, ApeError> {
        Ok(self.read_ape_str_tracked()?.0)
    }
}

/// One length-prefixed string token decoded from the file, in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApeString {
    /// Absolute byte offset of this token's `u32` length prefix.
    pub offset: usize,
    /// Decoded text, with the trailing NUL already stripped. May be empty.
    pub text: String,
    /// Bank-entry flow target stored on a `#window` choice token, when present.
    pub flow_id: Option<u32>,
}

/// Binary operator stored in the low byte of a `LogicExpr` node's `u16` info.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicOp {
    Or,  // 0x01: ||
    And, // 0x02: &&
    Xor, // 0x03: ^^
    Gt,  // 0x04: >
    Lt,  // 0x05: <
    Ge,  // 0x06: >=
    Le,  // 0x07: <=
    Eq,  // 0x08: ==
    Add, // 0x09: +
    Sub, // 0x0A: -
    Mul, // 0x0B: *
    Div, // 0x0C: /
    Ne,  // 0x0D: !=
}

impl LogicOp {
    fn from_u8(v: u8, offset: usize) -> Result<Self, ApeError> {
        match v {
            0x01 => Ok(LogicOp::Or),
            0x02 => Ok(LogicOp::And),
            0x03 => Ok(LogicOp::Xor),
            0x04 => Ok(LogicOp::Gt),
            0x05 => Ok(LogicOp::Lt),
            0x06 => Ok(LogicOp::Ge),
            0x07 => Ok(LogicOp::Le),
            0x08 => Ok(LogicOp::Eq),
            0x09 => Ok(LogicOp::Add),
            0x0A => Ok(LogicOp::Sub),
            0x0B => Ok(LogicOp::Mul),
            0x0C => Ok(LogicOp::Div),
            0x0D => Ok(LogicOp::Ne),
            other => Err(ApeError::InvalidLogicOp { offset, op: other }),
        }
    }
}

/// A compiled APE boolean/arithmetic/string expression tree.
#[derive(Debug, Clone, PartialEq)]
pub enum LogicExpr {
    FloatConst(f32),
    StringConst(String),
    FloatVar(String),
    StringVar(String),
    Binary {
        op: LogicOp,
        left: Box<LogicExpr>,
        right: Box<LogicExpr>,
    },
}

/// One printf-style format parameter attached to a window/switch string.
#[derive(Debug, Clone, PartialEq)]
pub enum FormatParam {
    FloatVar(String),
    StringVar(String),
    FloatConst(f32),
    StringConst(String),
    Expr(Option<LogicExpr>),
}

/// A conditional formatted text fragment (`'T'` title or `'B'` body).
#[derive(Debug, Clone, PartialEq)]
pub struct TextFragment {
    pub condition: Option<LogicExpr>,
    pub text: String,
    pub params: Vec<FormatParam>,
}

/// An `'P'` XYPrint formatted text overlay in a `#window`.
#[derive(Debug, Clone, PartialEq)]
pub struct XyPrintFragment {
    pub coords: [Option<LogicExpr>; 6],
    pub style: String,
    pub text: String,
    pub condition: Option<LogicExpr>,
    pub params: Vec<FormatParam>,
}

/// An `'M'` camera directive in a `#window`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CamFragment {
    pub strings: [String; 4],
    pub params: [u16; 12],
}

/// A `'Y'` talk/speaker directive in a `#window`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalkFragment {
    pub strings: [String; 4],
    pub params: [u32; 2],
}

/// A `'V'` variable assignment in a `#window`.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowSetVar {
    pub name: String,
    pub value: Option<LogicExpr>,
}

/// An `'H'` conditional subwindow reference in a `#window`.
#[derive(Debug, Clone, PartialEq)]
pub struct SubwindowRef {
    pub condition: Option<LogicExpr>,
    pub window_id: u32,
}

/// An `'I'` image fragment in a `#window`.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageFragment {
    pub condition: Option<LogicExpr>,
    pub path: String,
    pub geometry: [Option<LogicExpr>; 4],
    pub flags: u32,
}

/// A `'C'` player dialogue choice in a `#window`.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowChoice {
    pub condition: Option<LogicExpr>,
    pub text: String,
    pub params: Vec<FormatParam>,
    pub flow_id: u32,
}

/// A compiled `#window` record from the dialogue section.
#[derive(Debug, Clone, PartialEq)]
pub struct ApeWindow {
    pub id: u32,
    pub titles: Vec<TextFragment>,
    pub bodies: Vec<TextFragment>,
    pub xyprints: Vec<XyPrintFragment>,
    pub cam: Option<CamFragment>,
    pub talk: Option<TalkFragment>,
    pub start_console: Option<String>,
    pub finish_console: Option<String>,
    pub start_switch: Option<u32>,
    pub think_switch: Option<u32>,
    pub finish_switch: Option<u32>,
    pub win_style: Option<String>,
    pub font_name: Option<String>,
    pub sound_name: Option<String>,
    pub flags: u32,
    pub rgbas: Option<[u32; 4]>,
    pub geometry: Option<[Option<LogicExpr>; 4]>,
    pub set_vars: Vec<WindowSetVar>,
    pub subwindows: Vec<SubwindowRef>,
    pub images: Vec<ImageFragment>,
    pub choices: Vec<WindowChoice>,
    pub goto: Option<String>,
}

/// Compiled opcode byte for a `#switch` command node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchCmdType {
    Nop,          // 0x00
    If,           // 0x01
    Set,          // 0x02: (un)set float gamevar
    SetString,    // 0x03: (un)setstring string gamevar
    Goto,         // 0x04
    Gosub,        // 0x05
    Console,      // 0x06
    Echo,         // 0x07
    Target,       // 0x08
    PathTarget,   // 0x09
    Extern,       // 0x0A
    While,        // 0x0B
    PlayAmbient,  // 0x0C
    LoopAmbient,  // 0x0D
    StopAmbient,  // 0x0E
    PlayScene,    // 0x0F
    LoopScene,    // 0x10
    StopScene,    // 0x11
    ChainScripts, // 0x12
    CloseWindow,  // 0x13
    LoadApe,      // 0x14
    SetFocus,     // 0x15
}

impl SwitchCmdType {
    fn from_u8(v: u8, offset: usize) -> Result<Self, ApeError> {
        match v {
            0x00 => Ok(SwitchCmdType::Nop),
            0x01 => Ok(SwitchCmdType::If),
            0x02 => Ok(SwitchCmdType::Set),
            0x03 => Ok(SwitchCmdType::SetString),
            0x04 => Ok(SwitchCmdType::Goto),
            0x05 => Ok(SwitchCmdType::Gosub),
            0x06 => Ok(SwitchCmdType::Console),
            0x07 => Ok(SwitchCmdType::Echo),
            0x08 => Ok(SwitchCmdType::Target),
            0x09 => Ok(SwitchCmdType::PathTarget),
            0x0A => Ok(SwitchCmdType::Extern),
            0x0B => Ok(SwitchCmdType::While),
            0x0C => Ok(SwitchCmdType::PlayAmbient),
            0x0D => Ok(SwitchCmdType::LoopAmbient),
            0x0E => Ok(SwitchCmdType::StopAmbient),
            0x0F => Ok(SwitchCmdType::PlayScene),
            0x10 => Ok(SwitchCmdType::LoopScene),
            0x11 => Ok(SwitchCmdType::StopScene),
            0x12 => Ok(SwitchCmdType::ChainScripts),
            0x13 => Ok(SwitchCmdType::CloseWindow),
            0x14 => Ok(SwitchCmdType::LoadApe),
            0x15 => Ok(SwitchCmdType::SetFocus),
            other => Err(ApeError::InvalidSwitchOpcode {
                offset,
                opcode: other,
            }),
        }
    }
}

/// One node in a `#switch`'s compiled control-flow tree.
#[derive(Debug, Clone, PartialEq)]
pub struct SwitchNode {
    pub cmd_type: SwitchCmdType,
    pub command: String,
    pub params: Vec<FormatParam>,
    pub logic: Option<LogicExpr>,
    pub on_true: Option<Box<SwitchNode>>,
    pub on_false: Option<Box<SwitchNode>>,
    pub next: Option<Box<SwitchNode>>,
}

impl SwitchNode {
    fn collect_quest_commands(&self, out: &mut Vec<QuestCommand>) {
        if self.cmd_type == SwitchCmdType::Extern {
            if let Some(qc) = QuestCommand::parse(&self.command) {
                out.push(qc);
            }
        }
        if let Some(t) = &self.on_true {
            t.collect_quest_commands(out);
        }
        if let Some(f) = &self.on_false {
            f.collect_quest_commands(out);
        }
        if let Some(n) = &self.next {
            n.collect_quest_commands(out);
        }
    }

    /// Counts total command nodes in this subtree.
    pub fn node_count(&self) -> usize {
        1 + self.on_true.as_ref().map_or(0, |n| n.node_count())
            + self.on_false.as_ref().map_or(0, |n| n.node_count())
            + self.next.as_ref().map_or(0, |n| n.node_count())
    }
}

/// A compiled `#switch` record with its bank-entry identifier, full executable
/// command tree, and flat summary of contained quest commands.
#[derive(Debug, Clone, PartialEq)]
pub struct ApeSwitch {
    pub id: u32,
    pub root: Option<SwitchNode>,
    pub quest_commands: Vec<QuestCommand>,
}

/// Summary view of a dialogue `#window`, preserving compatibility with callers
/// that inspect dialogue lines without running an interactive session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogueLine {
    pub window_id: u32,
    pub speaker: String,
    pub text: String,
    /// `"left"` or `"right"` (from the window's `'Y'` talk fragment).
    pub side: String,
    /// Non-empty metadata strings (`talk` gesture/click/target, `win_style`,
    /// `font_name`).
    pub tags: Vec<String>,
    /// First image reference (`.pcx`/`.tga`/`.png`) on this window, if any.
    pub picture: Option<String>,
    /// Player dialogue-choice strings on this window (in exact binary order).
    pub choices: Vec<String>,
    /// Exact flow IDs aligned with `choices`.
    pub choice_flows: Vec<Option<u32>>,
    /// Parsed `goto` / `nextwindow` flow target when present.
    pub goto_flow: Option<u32>,
}

/// A real quest-state script command embedded as an `extern` string inside `.ape`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestCommand {
    AddQuest(String),
    CompleteQuest(String),
    CancelQuest(String),
    IsQuestDone { quest: String, gamevar: String },
}

impl QuestCommand {
    /// Parses one command string as a quest command, if it matches
    /// `add_quest`/`complete_quest`/`cancel_quest`/`is_quest_done`.
    pub fn parse(text: &str) -> Option<Self> {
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
            return Some(QuestCommand::IsQuestDone {
                quest: quoted_arg(quoted)?.to_string(),
                gamevar: gamevar.to_string(),
            });
        }
        None
    }
}

/// A real party-inventory/money script command embedded as an `extern`
/// string inside `.ape` (`addnew_to_inventory`/`remove_from_inventory`/
/// `is_in_inventory`/`add_money`/`remove_money`/`check_money`, confirmed
/// against the retail `GAMEFLOW.dat` + `BATTLE.dat` corpus - see
/// `examples/validate.rs`'s inventory-command coverage report). A handful of
/// retail occurrences pass the item name or amount through an indirect
/// gamevar token (e.g. `addnew_to_inventory @dbgdb_name$`) rather than a
/// literal; those intentionally don't parse here (left as an opaque
/// `ApeEffect::Extern`) since resolving them needs the live `ApeState`, not
/// just the command text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InventoryCommand {
    AddItem(String),
    RemoveItem(String),
    IsInInventory { item: String, gamevar: String },
    AddMoney(u32),
    RemoveMoney(u32),
    CheckMoney(String),
}

impl InventoryCommand {
    /// Parses one command string as an inventory/money command, if it
    /// matches `addnew_to_inventory`/`remove_from_inventory`/
    /// `is_in_inventory`/`add_money`/`remove_money`/`check_money` with a
    /// literal (quoted or bare) argument.
    pub fn parse(text: &str) -> Option<Self> {
        fn literal_arg(rest: &str) -> Option<&str> {
            let rest = rest.trim();
            if let Some(stripped) = rest.strip_prefix('"') {
                stripped.strip_suffix('"')
            } else if !rest.is_empty() && !rest.starts_with('@') {
                Some(rest)
            } else {
                None
            }
        }
        if let Some(rest) = text.strip_prefix("addnew_to_inventory ") {
            return Some(InventoryCommand::AddItem(literal_arg(rest)?.to_string()));
        }
        if let Some(rest) = text.strip_prefix("remove_from_inventory ") {
            return Some(InventoryCommand::RemoveItem(literal_arg(rest)?.to_string()));
        }
        if let Some(rest) = text.strip_prefix("is_in_inventory ") {
            let (item, gamevar) = rest.trim().rsplit_once(' ')?;
            return Some(InventoryCommand::IsInInventory {
                item: literal_arg(item)?.to_string(),
                gamevar: gamevar.trim().to_string(),
            });
        }
        if let Some(rest) = text.strip_prefix("add_money ") {
            return Some(InventoryCommand::AddMoney(rest.trim().parse().ok()?));
        }
        if let Some(rest) = text.strip_prefix("remove_money ") {
            return Some(InventoryCommand::RemoveMoney(rest.trim().parse().ok()?));
        }
        if let Some(rest) = text.strip_prefix("check_money ") {
            let gamevar = rest.trim();
            if !gamevar.is_empty() {
                return Some(InventoryCommand::CheckMoney(gamevar.to_string()));
            }
        }
        None
    }
}

/// A fully parsed `.ape` file.
#[derive(Debug, Clone)]
pub struct ApeFile {
    /// Header `u32` at offset 0. Always `317` (`dparse` v3.17).
    pub magic: u32,
    /// Dialogue section header `i32` at offset 4. Always `-1`.
    pub field1: i32,
    /// Every length-prefixed string token decoded during parsing, in file order.
    pub strings: Vec<ApeString>,
    /// Every compiled `#window` record in the dialogue section.
    pub windows: Vec<ApeWindow>,
    /// Every compiled `#switch` record in the switch section.
    pub switches: Vec<ApeSwitch>,
    /// True when the file contains at least one `#window` record.
    pub has_dialogue_section: bool,
}

impl ApeFile {
    /// Parses a compiled `.ape` binary from byte 0 to exact EOF.
    pub fn parse(data: &[u8]) -> Result<Self, ApeError> {
        if data.len() < 8 {
            return Err(ApeError::TooShort);
        }
        let mut cur = Cursor::new(data);
        let magic = cur.read_u32()?;
        if magic != MAGIC {
            return Err(ApeError::BadMagic(magic));
        }
        let field1 = cur.read_i32()?;
        if field1 != DIALOGUE_HEADER {
            return Err(ApeError::BadSectionHeader {
                offset: 4,
                expected: DIALOGUE_HEADER,
                got: field1,
            });
        }

        // Parse `#window` section until `id == 0`.
        let mut windows = Vec::new();
        loop {
            let id = cur.read_u32()?;
            if id == 0 {
                break;
            }
            windows.push(parse_window(&mut cur, id)?);
        }

        // Switch section header `-2`.
        let sw_hdr_off = cur.pos;
        let sw_hdr = cur.read_i32()?;
        if sw_hdr != SWITCH_HEADER {
            return Err(ApeError::BadSectionHeader {
                offset: sw_hdr_off,
                expected: SWITCH_HEADER,
                got: sw_hdr,
            });
        }

        // Parse `#switch` section until `id == 0` (EOF key).
        let mut switches = Vec::new();
        loop {
            let id = cur.read_u32()?;
            if id == 0 {
                break;
            }
            switches.push(parse_switch(&mut cur, id)?);
        }

        if cur.pos != data.len() {
            return Err(ApeError::TrailingBytes {
                remaining: data.len() - cur.pos,
            });
        }

        let has_dialogue_section = !windows.is_empty();
        Ok(Self {
            magic,
            field1,
            strings: cur.strings,
            windows,
            switches,
            has_dialogue_section,
        })
    }

    /// Finds a `#window` by its numeric ID (`bank * 10000 + entry`).
    pub fn window(&self, id: u32) -> Option<&ApeWindow> {
        self.windows.iter().find(|w| w.id == id)
    }

    /// Finds a `#switch` by its numeric ID (`bank * 10000 + entry`).
    pub fn switch(&self, id: u32) -> Option<&ApeSwitch> {
        self.switches.iter().find(|s| s.id == id)
    }

    /// Returns structured dialogue-line summaries from compiled `#window`s
    /// that carry both a speaker (`titles`) and dialogue body (`bodies`),
    /// along with exact binary choices and flow IDs.
    pub fn dialogue_lines(&self) -> Vec<DialogueLine> {
        let mut lines = Vec::new();
        for w in &self.windows {
            let speaker = w
                .titles
                .iter()
                .find(|t| !t.text.is_empty())
                .map(|t| t.text.as_str())
                .unwrap_or("");
            let text = w
                .bodies
                .iter()
                .find(|b| !b.text.is_empty())
                .map(|b| b.text.as_str())
                .unwrap_or("");
            let side = w
                .cam
                .as_ref()
                .and_then(|c| {
                    c.strings
                        .iter()
                        .find(|s| s.as_str() == "left" || s.as_str() == "right")
                })
                .or_else(|| {
                    w.talk.as_ref().and_then(|t| {
                        t.strings
                            .iter()
                            .find(|s| s.as_str() == "left" || s.as_str() == "right")
                    })
                })
                .map(|s| s.as_str())
                .unwrap_or("");
            if speaker.is_empty() || text.is_empty() || side.is_empty() {
                continue;
            }
            let mut tags = Vec::new();
            if let Some(talk) = &w.talk {
                for s in &talk.strings {
                    if !s.is_empty() && s != "left" && s != "right" {
                        tags.push(s.clone());
                    }
                }
            }
            if let Some(ws) = &w.win_style {
                if !ws.is_empty() {
                    tags.push(ws.clone());
                }
            }
            if let Some(fnm) = &w.font_name {
                if !fnm.is_empty() {
                    tags.push(fnm.clone());
                }
            }
            let picture = w
                .images
                .iter()
                .find(|img| {
                    img.path.contains(".pcx")
                        || img.path.contains(".tga")
                        || img.path.contains(".png")
                })
                .map(|img| img.path.clone());
            let choices: Vec<String> = w.choices.iter().map(|c| c.text.clone()).collect();
            let choice_flows: Vec<Option<u32>> =
                w.choices.iter().map(|c| Some(c.flow_id)).collect();
            let goto_flow = w.goto.as_deref().and_then(parse_flow_id);
            lines.push(DialogueLine {
                window_id: w.id,
                speaker: speaker.to_string(),
                text: text.to_string(),
                side: side.to_string(),
                tags,
                picture,
                choices,
                choice_flows,
                goto_flow,
            });
        }
        lines
    }

    /// Extracts all quest-state script commands across the file's switches.
    pub fn quest_commands(&self) -> Vec<QuestCommand> {
        let mut out = Vec::new();
        for sw in &self.switches {
            out.extend(sw.quest_commands.iter().cloned());
        }
        out
    }

    /// Executes no-dialogue switch trees against fresh state and applies only
    /// commands from switches whose executed branch contains a `map <name>`
    /// console effect. Global no-dialogue scripts without an executed map
    /// transition are excluded.
    pub fn map_transition_quest_commands(&self) -> Vec<QuestCommand> {
        self.map_transition_quest_commands_with_state(&mut ApeState::new())
    }

    /// State-aware form of [`ApeFile::map_transition_quest_commands`]. It
    /// evaluates conditions using `state` and applies selected switch effects
    /// to that state, so map-entry `is_quest_done` conditions observe the
    /// existing quest log.
    pub fn map_transition_quest_commands_with_state(
        &self,
        state: &mut ApeState,
    ) -> Vec<QuestCommand> {
        if self.has_dialogue_section {
            return Vec::new();
        }

        let mut commands = Vec::new();
        for switch in &self.switches {
            let mut probe_state = state.clone();
            let probe = self.execute_switch(switch.id, &mut probe_state);
            let has_map_transition = probe.effects.iter().any(|effect| {
                matches!(effect, ApeEffect::Console(command) if command.trim_start().to_ascii_lowercase().starts_with("map "))
            });
            if has_map_transition {
                let result = self.execute_switch(switch.id, state);
                commands.extend(
                    result
                        .effects
                        .into_iter()
                        .filter_map(|effect| match effect {
                            ApeEffect::Quest(command) => Some(command),
                            _ => None,
                        }),
                );
            }
        }
        commands
    }

    /// Enters a `#window` by ID, running its `set_vars`, `start_console`, and
    /// `start_switch`, and evaluating all conditional titles/bodies/choices
    /// against `state`.
    pub fn enter_window(&self, window_id: u32, state: &mut ApeState) -> Option<ActiveWindow> {
        let w = self.window(window_id)?;
        let mut effects = Vec::new();

        for sv in &w.set_vars {
            if let Some(value) = sv.value.as_ref().map(|e| state.eval_expr(e)) {
                state.set_value(&sv.name, value);
            } else {
                state.set_float(&sv.name, 0.0);
            }
        }
        if let Some(cmd) = &w.start_console {
            if !cmd.is_empty() {
                effects.push(ApeEffect::Console(cmd.clone()));
            }
        }
        if let Some(sw_id) = w.start_switch {
            let res = self.execute_switch(sw_id, state);
            effects.extend(res.effects);
            let next_window = res.next_window;
            let goto_target = res.goto_target;
            let closed = res.closed;
            let via_gosub = res.via_gosub;
            return Some(self.build_active_window(
                w,
                state,
                effects,
                next_window,
                goto_target,
                closed,
                via_gosub,
            ));
        }

        Some(self.build_active_window(w, state, effects, None, None, false, false))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_active_window(
        &self,
        w: &ApeWindow,
        state: &ApeState,
        effects: Vec<ApeEffect>,
        next_window: Option<u32>,
        goto_target: Option<u32>,
        closed: bool,
        next_window_via_gosub: bool,
    ) -> ActiveWindow {
        let speaker = w
            .titles
            .iter()
            .filter(|t| state.eval_bool(t.condition.as_ref()))
            .map(|t| state.format_text(&t.text, &t.params))
            .collect::<Vec<_>>()
            .join("");

        let text = w
            .bodies
            .iter()
            .filter(|b| state.eval_bool(b.condition.as_ref()))
            .map(|b| state.format_text(&b.text, &b.params))
            .collect::<Vec<_>>()
            .join("");

        let side = w
            .cam
            .as_ref()
            .and_then(|c| {
                c.strings
                    .iter()
                    .find(|s| s.as_str() == "left" || s.as_str() == "right")
            })
            .or_else(|| {
                w.talk.as_ref().and_then(|t| {
                    t.strings
                        .iter()
                        .find(|s| s.as_str() == "left" || s.as_str() == "right")
                })
            })
            .cloned()
            .unwrap_or_else(|| "left".to_string());

        let images: Vec<ActiveImage> = w
            .images
            .iter()
            .filter(|img| state.eval_bool(img.condition.as_ref()))
            .map(|img| ActiveImage {
                path: state.substitute_vars(&img.path),
                geometry: img
                    .geometry
                    .iter()
                    .map(|g| g.as_ref().map(|e| state.eval_float(e)))
                    .collect::<Vec<_>>()
                    .try_into()
                    .expect("image geometry has 4 slots"),
                flags: img.flags,
            })
            .collect();

        let picture = images
            .iter()
            .find(|img| {
                let p = img.path.to_ascii_lowercase();
                p.contains(".pcx") || p.contains(".tga") || p.contains(".png")
            })
            .map(|img| img.path.clone());

        let xyprints: Vec<ActiveXyPrint> = w
            .xyprints
            .iter()
            .filter(|xy| state.eval_bool(xy.condition.as_ref()))
            .map(|xy| ActiveXyPrint {
                text: state.format_text(&xy.text, &xy.params),
                style: xy.style.clone(),
                coords: xy
                    .coords
                    .iter()
                    .map(|c| c.as_ref().map(|e| state.eval_float(e)))
                    .collect::<Vec<_>>()
                    .try_into()
                    .expect("xyprint coords have 6 slots"),
            })
            .collect();

        let geometry = w.geometry.as_ref().map(|g| {
            g.iter()
                .map(|e| e.as_ref().map(|expr| state.eval_float(expr)))
                .collect::<Vec<_>>()
                .try_into()
                .expect("window geometry has 4 slots")
        });

        let choices = w
            .choices
            .iter()
            .filter(|c| state.eval_bool(c.condition.as_ref()))
            .map(|c| ActiveChoice {
                text: state.format_text(&c.text, &c.params),
                flow_id: c.flow_id,
            })
            .collect();

        let goto_flow = w.goto.as_deref().and_then(parse_flow_id);

        ActiveWindow {
            window_id: w.id,
            speaker,
            text,
            side,
            picture,
            images,
            xyprints,
            geometry,
            flags: w.flags,
            win_style: w.win_style.clone(),
            choices,
            goto_flow,
            finish_console: w.finish_console.clone(),
            think_switch: w.think_switch,
            finish_switch: w.finish_switch,
            effects,
            next_window,
            goto_target,
            closed,
            next_window_via_gosub,
        }
    }

    /// Executes a player's choice on `active`, running any window finish hooks
    /// and following the choice's `flow_id` (to another `#window` or through a
    /// `#switch` chain).
    pub fn select_choice(
        &self,
        active: &ActiveWindow,
        choice_idx: usize,
        state: &mut ApeState,
    ) -> ApeExecResult {
        let mut out = self.run_window_finish(active, state);
        let Some(choice) = active.choices.get(choice_idx) else {
            out.closed = true;
            return out;
        };
        self.follow_flow_into(choice.flow_id, state, &mut out);
        out
    }

    /// Advances a window with no player choices (click-to-continue), running
    /// any window finish hooks and following its `goto` / `nextwindow` target.
    pub fn advance_window(&self, active: &ActiveWindow, state: &mut ApeState) -> ApeExecResult {
        let mut out = self.run_window_finish(active, state);
        if let Some(target) = active.goto_flow {
            self.follow_flow_into(target, state, &mut out);
        } else {
            out.closed = true;
        }
        out
    }

    /// Runs a window's `think_switch`, intended for periodic dialogue updates.
    pub fn think_window(&self, active: &ActiveWindow, state: &mut ApeState) -> ApeExecResult {
        active
            .think_switch
            .map(|switch_id| self.execute_switch(switch_id, state))
            .unwrap_or_default()
    }

    /// Re-evaluates the visible window fragments after gamevars change without
    /// re-running its entry hooks.
    pub fn refresh_window(&self, window_id: u32, state: &ApeState) -> Option<ActiveWindow> {
        self.window(window_id).map(|window| {
            self.build_active_window(window, state, Vec::new(), None, None, false, false)
        })
    }

    fn run_window_finish(&self, active: &ActiveWindow, state: &mut ApeState) -> ApeExecResult {
        let mut out = ApeExecResult::default();
        if let Some(cmd) = &active.finish_console {
            if !cmd.is_empty() {
                out.effects.push(ApeEffect::Console(cmd.clone()));
            }
        }
        if let Some(sw_id) = active.finish_switch {
            let res = self.execute_switch(sw_id, state);
            out.effects.extend(res.effects);
            if res.next_window.is_some() {
                out.next_window = res.next_window;
                out.via_gosub = res.via_gosub;
            }
            if res.goto_target.is_some() {
                out.goto_target = res.goto_target;
                out.via_gosub = res.via_gosub;
            }
            if res.closed {
                out.closed = true;
            }
        }
        out
    }

    /// Follows a flow ID: if it refers to a `#window`, sets `next_window`; if
    /// it refers to a `#switch`, executes the switch chain.
    pub fn follow_flow(&self, target_id: u32, state: &mut ApeState) -> ApeExecResult {
        let mut out = ApeExecResult::default();
        self.follow_flow_into(target_id, state, &mut out);
        out
    }

    fn follow_flow_into(&self, target_id: u32, state: &mut ApeState, out: &mut ApeExecResult) {
        if target_id == 0 {
            // `0:0` return sentinel (see `exec_switch_inner`): no routing.
            return;
        }
        if self.window(target_id).is_some() {
            // A direct choice/goto_flow target, never a Gosub.
            out.next_window = Some(target_id);
            out.closed = false;
            out.via_gosub = false;
        } else if self.switch(target_id).is_some() {
            let res = self.execute_switch(target_id, state);
            out.effects.extend(res.effects);
            out.next_window = res.next_window;
            out.goto_target = res.goto_target;
            out.closed = res.next_window.is_none() && res.goto_target.is_none();
            // Propagate: the switch's own execution may itself have reached
            // a window via a nested Gosub (a real subroutine call), which
            // this flow resolution should preserve, not override.
            out.via_gosub = res.via_gosub;
        } else {
            out.goto_target = Some(target_id);
            out.closed = false;
            out.via_gosub = false;
        }
    }

    /// Executes a `#switch` by ID against `state`, evaluating `If`/`While`
    /// conditions, `Set`/`SetString` assignments, `Gosub`/`Goto` chains, and
    /// `Extern` quest commands (`add_quest`, `complete_quest`, `cancel_quest`,
    /// `is_quest_done`).
    pub fn execute_switch(&self, switch_id: u32, state: &mut ApeState) -> ApeExecResult {
        let mut out = ApeExecResult::default();
        let mut budget = 256usize;
        self.exec_switch_inner(switch_id, state, &mut out, &mut budget);
        out
    }

    fn exec_switch_inner(
        &self,
        switch_id: u32,
        state: &mut ApeState,
        out: &mut ApeExecResult,
        budget: &mut usize,
    ) {
        let mut current_switch = switch_id;
        loop {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let Some(sw) = self.switch(current_switch) else {
                return;
            };
            let Some(root) = sw.root.as_ref() else {
                return;
            };
            match self.exec_node(root, state, out, budget) {
                ControlFlow::Continue => return,
                ControlFlow::Goto(target_id) => {
                    // Flow id 0 (`Goto 0:0`) is the retail switch-return
                    // sentinel - abort this switch with no routing (every
                    // mini-game sub-switch and think abort ends this way;
                    // confirmed in pooper.ape/bugaboo.ape, Milestone 30).
                    if target_id == 0 {
                        return;
                    }
                    if self.window(target_id).is_some() {
                        out.next_window = Some(target_id);
                        out.closed = false;
                        return;
                    } else if self.switch(target_id).is_some() {
                        current_switch = target_id;
                        continue;
                    } else {
                        out.goto_target = Some(target_id);
                        out.closed = false;
                        return;
                    }
                }
            }
        }
    }

    fn exec_node(
        &self,
        node: &SwitchNode,
        state: &mut ApeState,
        out: &mut ApeExecResult,
        budget: &mut usize,
    ) -> ControlFlow {
        let mut cur = Some(node);
        while let Some(n) = cur {
            let flow = match n.cmd_type {
                SwitchCmdType::Nop => ControlFlow::Continue,
                SwitchCmdType::If => {
                    let cond = state.eval_bool(n.logic.as_ref());
                    let branch = if cond {
                        n.on_true.as_deref()
                    } else {
                        n.on_false.as_deref()
                    };
                    if let Some(b) = branch {
                        self.exec_node(b, state, out, budget)
                    } else {
                        ControlFlow::Continue
                    }
                }
                SwitchCmdType::While => {
                    let mut iters = 0usize;
                    let mut flow = ControlFlow::Continue;
                    while iters < 256 && state.eval_bool(n.logic.as_ref()) {
                        iters += 1;
                        if let Some(b) = n.on_true.as_deref() {
                            flow = self.exec_node(b, state, out, budget);
                            if !matches!(flow, ControlFlow::Continue) {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    flow
                }
                SwitchCmdType::Set => {
                    let name = n.command.trim();
                    if !name.is_empty() {
                        if let Some(expr) = &n.logic {
                            let val = state.eval_float(expr);
                            state.set_float(name, val);
                        } else {
                            state.unset_float(name);
                        }
                    }
                    ControlFlow::Continue
                }
                SwitchCmdType::SetString => {
                    let formatted = state.format_text(&n.command, &n.params);
                    apply_set_string(&formatted, n.logic.as_ref(), state);
                    ControlFlow::Continue
                }
                SwitchCmdType::Goto => {
                    let target = state.format_text(&n.command, &n.params);
                    if let Some(id) = parse_flow_id(&target) {
                        // A real `Goto` always means a permanent transition,
                        // never a non-blocking subroutine call - clears any
                        // earlier pending `via_gosub` so a later genuine Goto
                        // in the same switch can't inherit a stale flag from
                        // an earlier window-id `Gosub` (see below).
                        out.via_gosub = false;
                        ControlFlow::Goto(id)
                    } else {
                        ControlFlow::Continue
                    }
                }
                SwitchCmdType::Gosub => {
                    let target = state.format_text(&n.command, &n.params);
                    if let Some(id) = parse_flow_id(&target) {
                        if self.switch(id).is_none() {
                            // A pure window-id (or cross-file) Gosub target
                            // (no switch at the same id - confirmed across
                            // the full retail corpus: 170 occurrences in 41
                            // files, 0 collisions with a same-id switch) is a
                            // genuine non-blocking "subroutine call": it
                            // records the window to show but does NOT abort
                            // the rest of this switch's own statements,
                            // unlike a plain `Goto`. Confirmed necessary:
                            // zong2.ape's think_switch sets
                            // ZZ_READ_HELP/ZZ_Pause as siblings immediately
                            // after `Gosub "50000:28"`, and those must still
                            // run this same tick.
                            //
                            // This evaluates to `Continue` as this `match`
                            // arm's own value - it must NOT `return` early,
                            // since an early `return` here would exit
                            // `exec_node` (not just this arm) and silently
                            // skip those sibling statements, which is
                            // exactly the bug the first version of this fix
                            // had (`ZZ_READ_HELP` never got set, re-firing
                            // the same Gosub every subsequent tick forever).
                            if self.window(id).is_some() {
                                out.next_window = Some(id);
                            } else {
                                out.goto_target = Some(id);
                            }
                            out.via_gosub = true;
                            ControlFlow::Continue
                        } else {
                            self.exec_switch_inner(id, state, out, budget);
                            if let Some(next_window) = out.next_window {
                                ControlFlow::Goto(next_window)
                            } else {
                                ControlFlow::Continue
                            }
                        }
                    } else {
                        ControlFlow::Continue
                    }
                }
                SwitchCmdType::Extern => {
                    let formatted = state.format_text(&n.command, &n.params);
                    if let Some(qc) = QuestCommand::parse(&formatted) {
                        state.apply_quest_command(&qc);
                        out.effects.push(ApeEffect::Quest(qc));
                    } else if let Some(ic) = InventoryCommand::parse(&formatted) {
                        state.apply_inventory_command(&ic);
                        out.effects.push(ApeEffect::Inventory(ic));
                    } else if !formatted.is_empty() {
                        out.effects.push(ApeEffect::Extern(formatted));
                    }
                    ControlFlow::Continue
                }
                SwitchCmdType::Console => {
                    let formatted = state.format_text(&n.command, &n.params);
                    if !formatted.is_empty() {
                        out.effects.push(ApeEffect::Console(formatted));
                    }
                    ControlFlow::Continue
                }
                SwitchCmdType::Echo => {
                    let formatted = state.format_text(&n.command, &n.params);
                    out.effects.push(ApeEffect::Echo(formatted));
                    ControlFlow::Continue
                }
                SwitchCmdType::PlayScene => {
                    out.effects.push(ApeEffect::PlayScene(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
                SwitchCmdType::LoopScene => {
                    out.effects.push(ApeEffect::LoopScene(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
                SwitchCmdType::StopScene => {
                    out.effects.push(ApeEffect::StopScene(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
                SwitchCmdType::PlayAmbient => {
                    out.effects.push(ApeEffect::PlayAmbient(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
                SwitchCmdType::LoopAmbient => {
                    out.effects.push(ApeEffect::LoopAmbient(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
                SwitchCmdType::StopAmbient => {
                    out.effects.push(ApeEffect::StopAmbient(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
                SwitchCmdType::CloseWindow => {
                    out.effects.push(ApeEffect::CloseWindow);
                    out.closed = true;
                    ControlFlow::Continue
                }
                SwitchCmdType::LoadApe => {
                    out.effects
                        .push(ApeEffect::LoadApe(state.format_text(&n.command, &n.params)));
                    ControlFlow::Continue
                }
                SwitchCmdType::Target => {
                    out.effects
                        .push(ApeEffect::Target(state.format_text(&n.command, &n.params)));
                    ControlFlow::Continue
                }
                SwitchCmdType::PathTarget => {
                    out.effects.push(ApeEffect::PathTarget(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
                SwitchCmdType::ChainScripts => {
                    out.effects.push(ApeEffect::ChainScripts(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
                SwitchCmdType::SetFocus => {
                    out.effects.push(ApeEffect::SetFocus(
                        state.format_text(&n.command, &n.params),
                    ));
                    ControlFlow::Continue
                }
            };
            match flow {
                ControlFlow::Continue => cur = n.next.as_deref(),
                other => return other,
            }
        }
        ControlFlow::Continue
    }
}

enum ControlFlow {
    Continue,
    Goto(u32),
}

/// Parses a `"bank:entry"` reference (e.g. `"9:3240"` -> `93240`) or a plain
/// numeric flow ID into its `u32` APE identifier.
pub fn parse_flow_id(text: &str) -> Option<u32> {
    let s = text.trim();
    if let Some((bank, entry)) = s.split_once(':') {
        let b: u32 = bank.trim().parse().ok()?;
        let e: u32 = entry.trim().parse().ok()?;
        if e < 10_000 {
            return b.checked_mul(10_000)?.checked_add(e);
        }
        return None;
    }
    s.parse::<u32>().ok().filter(|&id| id > 0)
}

/// Evaluates `SetString` (`0x03`) commands. Retail assignments use
/// `VARNAME$="value"`; a bare variable name unsets it unless a logic value is
/// attached to the node.
fn apply_set_string(command: &str, logic: Option<&LogicExpr>, state: &mut ApeState) {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some((name, val)) = trimmed.split_once('=') {
        let val = val.trim();
        let val = val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(val);
        state.set_string(name.trim(), val);
    } else if let Some((name, val)) = trimmed.split_once(' ') {
        let val = val.trim();
        let val = val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(val);
        state.set_string(name.trim(), val);
    } else if let Some(expr) = logic {
        let val = state.eval_string(expr);
        state.set_string(trimmed, &val);
    } else {
        state.unset_string(trimmed);
    }
}

/// Runtime value produced by evaluating a [`LogicExpr`].
#[derive(Debug, Clone, PartialEq)]
pub enum ApeValue {
    Float(f32),
    Str(String),
}

impl ApeValue {
    pub fn as_float(&self) -> f32 {
        match self {
            ApeValue::Float(v) => *v,
            ApeValue::Str(s) => s.trim().parse::<f32>().unwrap_or(0.0),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            ApeValue::Float(v) => *v != 0.0,
            ApeValue::Str(s) => !s.is_empty(),
        }
    }

    pub fn as_string(&self) -> String {
        match self {
            ApeValue::Str(s) => s.clone(),
            ApeValue::Float(v) => {
                if v.fract() == 0.0 {
                    format!("{}", *v as i64)
                } else {
                    format!("{v}")
                }
            }
        }
    }
}

/// Evaluated player choice on an [`ActiveWindow`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveChoice {
    pub text: String,
    pub flow_id: u32,
}

/// One evaluated `'I'` image fragment of an active window (Milestone 30):
/// the condition held, `$var$` placeholders in the path were substituted
/// from current gamevars, and the geometry expressions were evaluated.
/// `geometry` is `[x, y, w, h]` in the window's virtual coordinate space;
/// `None` entries mean "unspecified" (renderers fall back to the texture's
/// natural size / origin).
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveImage {
    pub path: String,
    pub geometry: [Option<f32>; 4],
    pub flags: u32,
}

/// One evaluated `'P'` XYPrint text fragment of an active window
/// (Milestone 30): condition held, printf params formatted, coordinates
/// evaluated. `coords` layout follows the compiled fragment (`[x, y, ...]`
/// plus style scalars this renderer ignores).
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveXyPrint {
    pub text: String,
    pub style: String,
    pub coords: [Option<f32>; 6],
}

/// An active `#window` after evaluating conditional titles/bodies/choices and
/// running its entry hooks.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveWindow {
    pub window_id: u32,
    pub speaker: String,
    pub text: String,
    pub side: String,
    pub picture: Option<String>,
    /// Evaluated image fragments (Milestone 30) - the arcade/mini-game
    /// screens are built entirely from these (`bugaboo.ape` window
    /// `500000001` has 89 of them, each positioned/sized/shown per-frame
    /// from gamevars by its think switch).
    pub images: Vec<ActiveImage>,
    /// Evaluated XYPrint text overlays (Milestone 30).
    pub xyprints: Vec<ActiveXyPrint>,
    /// Evaluated window geometry `[x, y, w, h]` in virtual coordinates when
    /// the compiled window carries one (arcade windows do: bugaboo/pooper
    /// use `[184, 88, 240, 272]`).
    pub geometry: Option<[Option<f32>; 4]>,
    /// Raw compiled window flags (arcade/game windows carry `0x20000002`).
    pub flags: u32,
    /// Compiled window style name (`style_apearcade` for the arcade games).
    pub win_style: Option<String>,
    pub choices: Vec<ActiveChoice>,
    pub goto_flow: Option<u32>,
    pub finish_console: Option<String>,
    pub think_switch: Option<u32>,
    pub finish_switch: Option<u32>,
    pub effects: Vec<ApeEffect>,
    /// Window/switch routing produced by this window's entry hooks.
    pub next_window: Option<u32>,
    /// A `Goto`/`follow_flow` target this file does not contain (no such
    /// window or switch here) - the Milestone 29 cross-file routing case:
    /// `LoadApe`d mini-game files own windows like `500000001` that the
    /// loading file's switches `Goto` into (`global98.ape` switch `16708`:
    /// `loadape pooper`, then `goto 50000:1`). `None` whenever routing
    /// resolved inside this file.
    pub goto_target: Option<u32>,
    pub closed: bool,
    /// True when `next_window`/`goto_target` came from this window's
    /// `start_switch` reaching a window-only `Gosub` target (mirrors
    /// [`ApeExecResult::via_gosub`]).
    pub next_window_via_gosub: bool,
}

/// Side effect emitted while executing a `#window` or `#switch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApeEffect {
    Quest(QuestCommand),
    Inventory(InventoryCommand),
    Console(String),
    Extern(String),
    Echo(String),
    PlayScene(String),
    LoopScene(String),
    StopScene(String),
    PlayAmbient(String),
    LoopAmbient(String),
    StopAmbient(String),
    LoadApe(String),
    Target(String),
    PathTarget(String),
    ChainScripts(String),
    SetFocus(String),
    CloseWindow,
}

/// Result of executing a switch or advancing a dialogue window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApeExecResult {
    pub next_window: Option<u32>,
    /// Cross-file `Goto` target not present in the executing file (see
    /// [`ActiveWindow::goto_target`]).
    pub goto_target: Option<u32>,
    pub closed: bool,
    pub effects: Vec<ApeEffect>,
    /// True when `next_window`/`goto_target` was produced by a `Gosub` onto
    /// a window-only flow id (a real retail "subroutine call" pattern - 170
    /// occurrences across 41 real files, e.g. `zong2.ape`'s help screen).
    /// Callers may use this to remember the calling window/switch context
    /// and resume it once the displayed window closes, instead of ending
    /// the whole dialogue. Always `false` for ordinary `Goto`/choice/
    /// `goto_flow` routing - see `follow_flow_into`, which explicitly
    /// resets it, since that path is never a subroutine call.
    pub via_gosub: bool,
}

/// Host-fed engine values behind the `func_*` builtin variables
/// (Milestone 30): the retail APE engine computed these itself
/// (`func_mousex`, `func_gametime`, `func_charinparty[...]`, `func_cvar[...]`,
/// ...), so a host interpreter must supply them per frame. All default to
/// zero/empty, which reproduces the pre-Milestone-30 behavior for callers
/// that never feed the environment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApeEngineEnv {
    /// Milliseconds since the host session started (`func_gametime`).
    pub gametime_ms: f32,
    /// Milliseconds since the current map loaded (`func_maptime`).
    pub maptime_ms: f32,
    /// Milliseconds of battle time (`func_battletime`).
    pub battle_time_ms: f32,
    /// Free-running millisecond timer (`func_timer`).
    pub timer_ms: f32,
    /// Mouse position in the window's virtual coordinate space
    /// (`func_mousex`/`func_mousey`, also mirrored into the plain
    /// `mousex`/`mousey` gamevars by the walking runtime).
    pub mousex: f32,
    pub mousey: f32,
    /// Mouse motion since the last tick (`func_mousedx`/`func_mousedy`).
    pub mousedx: f32,
    pub mousedy: f32,
    /// Mouse-button bitmask (`func_mouseb`); bit 0 is left (documented
    /// reimplementation choice - no retail source in this repo pins the
    /// bit assignment).
    pub mouseb: f32,
    /// Entity under the cursor (`func_cursorentity`), 0 when none.
    pub cursor_entity: f32,
    /// Damage of the last battle hit (`func_lastbattledamage`).
    pub last_battle_damage: f32,
    /// Console variables by lowercase name (`func_cvar[...]`).
    pub cvars: HashMap<String, f32>,
    /// Lowercase short party-member ids (`func_charinparty[boots]` etc.).
    pub party: Vec<String>,
}

/// Splits a `func_*` argument list on top-level commas (commas inside a
/// nested `[...]` group belong to the inner call).
fn split_func_args(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for ch in src.chars() {
        match ch {
            '[' => {
                depth += 1;
                cur.push(ch);
            }
            ']' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    if !cur.trim().is_empty() || !out.is_empty() {
        out.push(cur);
    }
    out
}

/// Persistent APE gamevar and quest execution state (case-insensitive variable
/// names, matching `dparse`'s lowercase variable hashing).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApeState {
    float_vars: HashMap<String, f32>,
    string_vars: HashMap<String, String>,
    active_quests: Vec<String>,
    completed_quests: HashSet<String>,
    items: HashMap<String, u32>,
    money: u32,
    /// Host-fed values for `func_*` builtins (Milestone 30).
    pub engine: ApeEngineEnv,
    /// LCG state for `func_drand`/`func_frand` (interior mutability: builtin
    /// evaluation happens through `&self` reads).
    rng: std::cell::Cell<u64>,
}

impl ApeState {
    pub fn new() -> Self {
        Self::default()
    }

    fn norm_key(name: &str) -> String {
        name.trim()
            .trim_start_matches('@')
            .trim_end_matches('$')
            .to_ascii_lowercase()
    }

    pub fn get_float(&self, name: &str) -> f32 {
        let key = Self::norm_key(name);
        if let Some(v) = self.eval_func_builtin(&key) {
            return v;
        }
        self.float_vars.get(&key).copied().unwrap_or(0.0)
    }

    /// Next pseudo-random `u64` (splitmix64 - deterministic per `ApeState`,
    /// matching this interpreter's no-external-entropy design).
    fn next_rand(&self) -> u64 {
        let mut x = self.rng.get();
        if x == 0 {
            x = 0x2545_F491_4F6C_DD1D;
        }
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.rng.set(x);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Evaluates one `func_*` builtin variable (Milestone 30), or `None`
    /// when `key` is not a builtin name. The retail engine computed these
    /// itself - corpus survey found 29 builtin names across all 175 files:
    /// pure math (`abs`, `ceil`, `trunc`, `div`, `mod`, `pow`, `sqrt`,
    /// degree trig `dsin`/`dcos`), random (`drand`, `frand`), string
    /// conversion (`atof`), and host state (`gametime`, `maptime`,
    /// `battletime`, `timer`, `mousex/y/dx/dy`, `mouseb`, `cursorentity`,
    /// `cvar`, `charinparty`, `charindexinparty`, `lastbattledamage`).
    /// Argument forms seen in retail logic: `$var$`, `@var`, `@var$`,
    /// bare literals, bare names (string arguments such as
    /// `func_charinparty[boots]`), and nested `func_*` names
    /// (`func_mod[ func_gametime, 1000 ]`). Range/bit conventions for
    /// `drand` (inclusive integer), `frand` (`[0,1)`), `mouseb` bit 0,
    /// and `charindexinparty` missing-member (`-1`) are documented
    /// reimplementation choices - no retail source here pins them.
    fn eval_func_builtin(&self, key: &str) -> Option<f32> {
        let rest = key.strip_prefix("func_")?;
        let (name, arg_src) = match rest.split_once('[') {
            Some((n, a)) => (n, Some(a.trim_end_matches(']'))),
            None => (rest, None),
        };
        let args: Vec<String> = arg_src
            .map(|a| {
                split_func_args(a)
                    .into_iter()
                    .map(|s| s.trim().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let num = |i: usize| -> f32 { args.get(i).map(|a| self.func_arg_float(a)).unwrap_or(0.0) };
        let sarg = |i: usize| -> String {
            args.get(i)
                .map(|a| self.func_arg_string(a))
                .unwrap_or_default()
        };
        Some(match name {
            "abs" => num(0).abs(),
            "ceil" => num(0).ceil(),
            "trunc" => num(0).trunc(),
            "div" => {
                let d = num(1);
                if d == 0.0 {
                    0.0
                } else {
                    num(0) / d
                }
            }
            "mod" => {
                let d = num(1);
                if d == 0.0 {
                    0.0
                } else {
                    num(0) % d
                }
            }
            "pow" => num(0).powf(num(1)),
            "sqrt" => num(0).max(0.0).sqrt(),
            "dsin" => num(0).to_radians().sin(),
            "dcos" => num(0).to_radians().cos(),
            "drand" => {
                let (lo, hi) = (num(0), num(1));
                let span = (hi - lo).trunc() as i64;
                if span <= 0 {
                    lo
                } else {
                    lo + (self.next_rand() % (span as u64 + 1)) as f32
                }
            }
            "frand" => (self.next_rand() % 1_000_000) as f32 / 1_000_000.0,
            "atof" => sarg(0).trim().parse::<f32>().unwrap_or(0.0),
            "gametime" => self.engine.gametime_ms,
            "maptime" => self.engine.maptime_ms,
            "battletime" => self.engine.battle_time_ms,
            "timer" => self.engine.timer_ms,
            "mousex" => self.engine.mousex,
            "mousey" => self.engine.mousey,
            "mousedx" => self.engine.mousedx,
            "mousedy" => self.engine.mousedy,
            "mouseb" => self.engine.mouseb,
            "cursorentity" => self.engine.cursor_entity,
            "lastbattledamage" => self.engine.last_battle_damage,
            "cvar" => self
                .engine
                .cvars
                .get(&Self::norm_key(&sarg(0)))
                .copied()
                .unwrap_or(0.0),
            "charinparty" => {
                let want = Self::norm_key(&sarg(0));
                if self.engine.party.iter().any(|p| Self::norm_key(p) == want) {
                    1.0
                } else {
                    0.0
                }
            }
            "charindexinparty" => {
                let want = Self::norm_key(&sarg(0));
                self.engine
                    .party
                    .iter()
                    .position(|p| Self::norm_key(p) == want)
                    .map(|i| i as f32)
                    .unwrap_or(-1.0)
            }
            _ => return None,
        })
    }

    /// Resolves one `func_*` argument to a float: `$var$`/`@var` variable
    /// references, nested `func_*` names, numeric literals, and bare names
    /// (variable lookup, defaulting to 0).
    fn func_arg_float(&self, arg: &str) -> f32 {
        let a = arg.trim();
        if let Ok(n) = a.parse::<f32>() {
            return n;
        }
        if a.starts_with('$') && a.ends_with('$') && a.len() > 2 {
            let inner = &a[1..a.len() - 1];
            // `$@name$`/`$name$`: float var when set, else numeric text of
            // a string var of the same name.
            if self.float_vars.contains_key(&Self::norm_key(inner)) {
                return self.get_float(inner);
            }
            return self.get_string(inner).trim().parse::<f32>().unwrap_or(0.0);
        }
        if a.to_ascii_lowercase().starts_with("func_") {
            return self.get_float(a);
        }
        self.get_float(a)
    }

    /// Resolves one `func_*` argument to a string: `$var$`/`@var$` string
    /// references, bare names as literal text (party ids), numeric literals.
    fn func_arg_string(&self, arg: &str) -> String {
        let a = arg.trim();
        if a.starts_with('$') && a.ends_with('$') && a.len() > 2 {
            let inner = &a[1..a.len() - 1];
            let s = self.get_string(inner);
            if !s.is_empty() {
                return s.to_string();
            }
            let v = self.get_float(inner);
            return if v.fract() == 0.0 {
                format!("{}", v as i64)
            } else {
                format!("{v}")
            };
        }
        if a.starts_with('@') {
            let s = self.get_string(a);
            if !s.is_empty() {
                return s.to_string();
            }
        }
        a.trim_start_matches('@').to_string()
    }

    /// Substitutes `$name$` placeholders from current gamevars (Milestone
    /// 30): used for image-fragment paths such as `pooper/num$tenThousands$.PCX`
    /// and `Bugaboo\ship$shipCounter$.PCX`. Float values format as integers
    /// when integral (sprite-frame counters are), otherwise trimmed;
    /// string vars substitute their text; anything else formats the float
    /// var (0 when unset - retail counters always hold a value by the time
    /// their sprites can show, gated by the fragment condition).
    pub fn substitute_vars(&self, template: &str) -> String {
        if !template.contains('$') {
            return template.to_string();
        }
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(start) = rest.find('$') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('$') else {
                out.push('$');
                out.push_str(after);
                return out;
            };
            let name = &after[..end];
            let s = self.get_string(name);
            if !s.is_empty() {
                out.push_str(s);
            } else {
                let v = self.get_float(name);
                if v.fract() == 0.0 {
                    out.push_str(&format!("{}", v as i64));
                } else {
                    out.push_str(&format!("{v}"));
                }
            }
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out
    }

    pub fn set_float(&mut self, name: &str, value: f32) {
        self.float_vars.insert(Self::norm_key(name), value);
    }

    pub fn set_value(&mut self, name: &str, value: ApeValue) {
        match value {
            ApeValue::Float(value) => self.set_float(name, value),
            ApeValue::Str(value) => self.set_string(name, &value),
        }
    }

    pub fn unset_float(&mut self, name: &str) {
        self.float_vars.remove(&Self::norm_key(name));
    }

    pub fn float_vars(&self) -> &HashMap<String, f32> {
        &self.float_vars
    }

    pub fn get_string(&self, name: &str) -> &str {
        self.string_vars
            .get(&Self::norm_key(name))
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn set_string(&mut self, name: &str, value: &str) {
        self.string_vars
            .insert(Self::norm_key(name), value.to_string());
    }

    pub fn unset_string(&mut self, name: &str) {
        self.string_vars.remove(&Self::norm_key(name));
    }

    pub fn string_vars(&self) -> &HashMap<String, String> {
        &self.string_vars
    }

    pub fn active_quests(&self) -> &[String] {
        &self.active_quests
    }

    pub fn completed_quests(&self) -> &HashSet<String> {
        &self.completed_quests
    }

    pub fn is_quest_done(&self, name: &str) -> bool {
        self.completed_quests
            .iter()
            .any(|q| q.eq_ignore_ascii_case(name))
    }

    pub fn is_quest_active(&self, name: &str) -> bool {
        self.active_quests
            .iter()
            .any(|q| q.eq_ignore_ascii_case(name))
    }

    /// Synchronizes quest state from an external quest log (e.g. after loading
    /// a save file).
    pub fn set_quests<I1, I2>(&mut self, active: I1, completed: I2)
    where
        I1: IntoIterator<Item = String>,
        I2: IntoIterator<Item = String>,
    {
        self.active_quests = active.into_iter().collect();
        self.completed_quests = completed.into_iter().collect();
    }

    /// Current party credits, synchronized by the host game before/after a
    /// dialogue step (mirrors `set_quests`/`active_quests` for quests).
    pub fn money(&self) -> u32 {
        self.money
    }

    pub fn set_money(&mut self, money: u32) {
        self.money = money;
    }

    /// Current party item counts (keyed by the item's own display name, as
    /// quoted in the retail `.ape` command text / `OBJECTS.dat`).
    pub fn items(&self) -> &HashMap<String, u32> {
        &self.items
    }

    /// Synchronizes inventory state from an external authoritative source
    /// (e.g. the host game's party inventory before entering a dialogue
    /// window).
    pub fn set_items<I>(&mut self, items: I)
    where
        I: IntoIterator<Item = (String, u32)>,
    {
        self.items = items.into_iter().collect();
    }

    pub fn item_count(&self, name: &str) -> u32 {
        self.items
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| *v)
            .unwrap_or(0)
    }

    /// Applies one [`InventoryCommand`] directly to this state (including
    /// writing the query result into `gamevar` for `IsInInventory`/
    /// `CheckMoney`).
    pub fn apply_inventory_command(&mut self, cmd: &InventoryCommand) {
        fn existing_key(items: &HashMap<String, u32>, name: &str) -> Option<String> {
            items.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned()
        }
        match cmd {
            InventoryCommand::AddItem(name) => {
                let key = existing_key(&self.items, name).unwrap_or_else(|| name.clone());
                *self.items.entry(key).or_insert(0) += 1;
            }
            InventoryCommand::RemoveItem(name) => {
                if let Some(key) = existing_key(&self.items, name) {
                    if let Some(count) = self.items.get_mut(&key) {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            self.items.remove(&key);
                        }
                    }
                }
            }
            InventoryCommand::IsInInventory { item, gamevar } => {
                let has = if self.item_count(item) > 0 { 1.0 } else { 0.0 };
                self.set_float(gamevar, has);
            }
            InventoryCommand::AddMoney(amount) => {
                self.money = self.money.saturating_add(*amount);
            }
            InventoryCommand::RemoveMoney(amount) => {
                self.money = self.money.saturating_sub(*amount);
            }
            InventoryCommand::CheckMoney(gamevar) => {
                self.set_float(gamevar, self.money as f32);
            }
        }
    }

    /// Applies one [`QuestCommand`] directly to this state (including writing
    /// `1.0` or `0.0` into `gamevar` for `IsQuestDone`).
    pub fn apply_quest_command(&mut self, cmd: &QuestCommand) {
        match cmd {
            QuestCommand::AddQuest(name) => {
                if !self.is_quest_done(name) && !self.is_quest_active(name) {
                    self.active_quests.push(name.clone());
                }
            }
            QuestCommand::CompleteQuest(name) => {
                self.active_quests.retain(|q| !q.eq_ignore_ascii_case(name));
                if !self.is_quest_done(name) {
                    self.completed_quests.insert(name.clone());
                }
            }
            QuestCommand::CancelQuest(name) => {
                self.active_quests.retain(|q| !q.eq_ignore_ascii_case(name));
            }
            QuestCommand::IsQuestDone { quest, gamevar } => {
                let done = if self.is_quest_done(quest) { 1.0 } else { 0.0 };
                self.set_float(gamevar, done);
            }
        }
    }

    /// Evaluates a compiled [`LogicExpr`] against the current gamevars.
    pub fn eval_expr(&self, expr: &LogicExpr) -> ApeValue {
        match expr {
            LogicExpr::FloatConst(v) => ApeValue::Float(*v),
            LogicExpr::StringConst(s) => ApeValue::Str(s.clone()),
            LogicExpr::FloatVar(name) => ApeValue::Float(self.get_float(name)),
            LogicExpr::StringVar(name) => ApeValue::Str(self.get_string(name).to_string()),
            LogicExpr::Binary { op, left, right } => {
                let lv = self.eval_expr(left);
                let rv = self.eval_expr(right);
                match op {
                    LogicOp::Or => ApeValue::Float(if lv.as_bool() || rv.as_bool() {
                        1.0
                    } else {
                        0.0
                    }),
                    LogicOp::And => ApeValue::Float(if lv.as_bool() && rv.as_bool() {
                        1.0
                    } else {
                        0.0
                    }),
                    LogicOp::Xor => ApeValue::Float(if lv.as_bool() ^ rv.as_bool() {
                        1.0
                    } else {
                        0.0
                    }),
                    LogicOp::Eq => {
                        let eq = match (&lv, &rv) {
                            (ApeValue::Str(a), ApeValue::Str(b)) => a.eq_ignore_ascii_case(b),
                            _ => (lv.as_float() - rv.as_float()).abs() < 1e-5,
                        };
                        ApeValue::Float(if eq { 1.0 } else { 0.0 })
                    }
                    LogicOp::Ne => {
                        let ne = match (&lv, &rv) {
                            (ApeValue::Str(a), ApeValue::Str(b)) => !a.eq_ignore_ascii_case(b),
                            _ => (lv.as_float() - rv.as_float()).abs() >= 1e-5,
                        };
                        ApeValue::Float(if ne { 1.0 } else { 0.0 })
                    }
                    LogicOp::Gt => ApeValue::Float(if lv.as_float() > rv.as_float() {
                        1.0
                    } else {
                        0.0
                    }),
                    LogicOp::Lt => ApeValue::Float(if lv.as_float() < rv.as_float() {
                        1.0
                    } else {
                        0.0
                    }),
                    LogicOp::Ge => ApeValue::Float(if lv.as_float() >= rv.as_float() {
                        1.0
                    } else {
                        0.0
                    }),
                    LogicOp::Le => ApeValue::Float(if lv.as_float() <= rv.as_float() {
                        1.0
                    } else {
                        0.0
                    }),
                    LogicOp::Add => ApeValue::Float(lv.as_float() + rv.as_float()),
                    LogicOp::Sub => ApeValue::Float(lv.as_float() - rv.as_float()),
                    LogicOp::Mul => ApeValue::Float(lv.as_float() * rv.as_float()),
                    LogicOp::Div => {
                        let d = rv.as_float();
                        ApeValue::Float(if d.abs() < 1e-12 {
                            0.0
                        } else {
                            lv.as_float() / d
                        })
                    }
                }
            }
        }
    }

    pub fn eval_float(&self, expr: &LogicExpr) -> f32 {
        self.eval_expr(expr).as_float()
    }

    pub fn eval_string(&self, expr: &LogicExpr) -> String {
        self.eval_expr(expr).as_string()
    }

    /// Evaluates an optional condition (`None` is unconditional => `true`).
    pub fn eval_bool(&self, expr: Option<&LogicExpr>) -> bool {
        match expr {
            None => true,
            Some(e) => self.eval_expr(e).as_bool(),
        }
    }

    /// Evaluates one [`FormatParam`] into an [`ApeValue`].
    pub fn eval_param(&self, param: &FormatParam) -> ApeValue {
        match param {
            FormatParam::FloatVar(name) => ApeValue::Float(self.get_float(name)),
            FormatParam::StringVar(name) => ApeValue::Str(self.get_string(name).to_string()),
            FormatParam::FloatConst(v) => ApeValue::Float(*v),
            FormatParam::StringConst(s) => ApeValue::Str(s.clone()),
            FormatParam::Expr(Some(e)) => self.eval_expr(e),
            FormatParam::Expr(None) => ApeValue::Float(0.0),
        }
    }

    /// Formats a printf-style APE template string using its compiled `params`.
    pub fn format_text(&self, template: &str, params: &[FormatParam]) -> String {
        if params.is_empty() || !template.contains('%') {
            return template.to_string();
        }
        let mut out = String::with_capacity(template.len() + 16);
        let bytes = template.as_bytes();
        let mut i = 0usize;
        let mut p_idx = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 1 < bytes.len() {
                if bytes[i + 1] == b'%' {
                    out.push('%');
                    i += 2;
                    continue;
                }
                // Scan optional flags/width/precision until specifier letter.
                let mut j = i + 1;
                while j < bytes.len()
                    && (bytes[j].is_ascii_digit() || matches!(bytes[j], b'.' | b'-' | b'+' | b' '))
                {
                    j += 1;
                }
                if j < bytes.len() && p_idx < params.len() {
                    let val = self.eval_param(&params[p_idx]);
                    p_idx += 1;
                    match bytes[j] {
                        b's' => out.push_str(&val.as_string()),
                        b'd' | b'i' | b'u' => out.push_str(&format!("{}", val.as_float() as i64)),
                        b'f' | b'g' => out.push_str(&format!("{:.2}", val.as_float())),
                        other => {
                            out.push('%');
                            out.push(other as char);
                        }
                    }
                    i = j + 1;
                    continue;
                }
            }
            let ch = template[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Exact binary parsers
// ---------------------------------------------------------------------------

fn parse_logic_tree(cur: &mut Cursor<'_>) -> Result<Option<LogicExpr>, ApeError> {
    let root_loc = cur.read_u64()?;
    if root_loc == 0 {
        return Ok(None);
    }
    if root_loc != 1 {
        return Err(ApeError::InvalidTree {
            offset: cur.pos - 8,
            detail: format!("expected root treeloc 1, got {root_loc}"),
        });
    }
    let expr = parse_logic_node(cur, root_loc)?;
    let end_off = cur.pos;
    let end_loc = cur.read_u64()?;
    if end_loc != 0 {
        return Err(ApeError::InvalidTree {
            offset: end_off,
            detail: format!("expected LogicEnd 0, got {end_loc}"),
        });
    }
    Ok(Some(expr))
}

fn parse_logic_node(cur: &mut Cursor<'_>, loc: u64) -> Result<LogicExpr, ApeError> {
    let info_off = cur.pos;
    let info = cur.read_u16()?;
    let op = LogicOp::from_u8((info & 0xFF) as u8, info_off)?;
    let flags = info & 0xFF00;

    // Left child (treeloc = loc * 4 + 1)
    let left_off = cur.pos;
    let left_loc = cur.read_u64()?;
    let expected_left = loc.wrapping_mul(4).wrapping_add(1);
    if left_loc != expected_left {
        return Err(ApeError::InvalidTree {
            offset: left_off,
            detail: format!("expected left treeloc {expected_left}, got {left_loc}"),
        });
    }
    let left = if (flags & 0x0500) == 0x0500 {
        LogicExpr::FloatVar(cur.read_ape_str()?)
    } else if (flags & 0x1100) == 0x1100 {
        LogicExpr::StringVar(cur.read_ape_str()?)
    } else if (flags & 0x0400) != 0 {
        LogicExpr::FloatConst(cur.read_f32()?)
    } else if (flags & 0x1000) != 0 {
        LogicExpr::StringConst(cur.read_ape_str()?)
    } else {
        parse_logic_node(cur, left_loc)?
    };

    // Right child (treeloc = loc * 4 + 2)
    let right_off = cur.pos;
    let right_loc = cur.read_u64()?;
    let expected_right = loc.wrapping_mul(4).wrapping_add(2);
    if right_loc != expected_right {
        return Err(ApeError::InvalidTree {
            offset: right_off,
            detail: format!("expected right treeloc {expected_right}, got {right_loc}"),
        });
    }
    let right = if (flags & 0x0A00) == 0x0A00 {
        LogicExpr::FloatVar(cur.read_ape_str()?)
    } else if (flags & 0x2200) == 0x2200 {
        LogicExpr::StringVar(cur.read_ape_str()?)
    } else if (flags & 0x0800) != 0 {
        LogicExpr::FloatConst(cur.read_f32()?)
    } else if (flags & 0x2000) != 0 {
        LogicExpr::StringConst(cur.read_ape_str()?)
    } else {
        parse_logic_node(cur, right_loc)?
    };

    Ok(LogicExpr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
    })
}

fn parse_format_params(cur: &mut Cursor<'_>) -> Result<Vec<FormatParam>, ApeError> {
    let mut params = Vec::new();
    loop {
        let kind = cur.read_u16()?;
        if kind == 0xFFFF {
            break;
        }
        let param = if (kind & 0x0500) == 0x0500 {
            FormatParam::FloatVar(cur.read_ape_str()?)
        } else if (kind & 0x1100) == 0x1100 {
            FormatParam::StringVar(cur.read_ape_str()?)
        } else if (kind & 0x0400) != 0 {
            FormatParam::FloatConst(cur.read_f32()?)
        } else if (kind & 0x1000) != 0 {
            FormatParam::StringConst(cur.read_ape_str()?)
        } else {
            FormatParam::Expr(parse_logic_tree(cur)?)
        };
        params.push(param);
    }
    Ok(params)
}

fn parse_window(cur: &mut Cursor<'_>, id: u32) -> Result<ApeWindow, ApeError> {
    let mut w = ApeWindow {
        id,
        titles: Vec::new(),
        bodies: Vec::new(),
        xyprints: Vec::new(),
        cam: None,
        talk: None,
        start_console: None,
        finish_console: None,
        start_switch: None,
        think_switch: None,
        finish_switch: None,
        win_style: None,
        font_name: None,
        sound_name: None,
        flags: 0,
        rgbas: None,
        geometry: None,
        set_vars: Vec::new(),
        subwindows: Vec::new(),
        images: Vec::new(),
        choices: Vec::new(),
        goto: None,
    };

    loop {
        let tag_off = cur.pos;
        let tag = cur.read_u8()?;
        match tag {
            b'E' => break,
            b'T' => {
                let condition = parse_logic_tree(cur)?;
                let text = cur.read_ape_str()?;
                let params = parse_format_params(cur)?;
                w.titles.push(TextFragment {
                    condition,
                    text,
                    params,
                });
            }
            b'B' => {
                let condition = parse_logic_tree(cur)?;
                let text = cur.read_ape_str()?;
                let params = parse_format_params(cur)?;
                w.bodies.push(TextFragment {
                    condition,
                    text,
                    params,
                });
            }
            b'P' => {
                let c0 = parse_logic_tree(cur)?;
                let c1 = parse_logic_tree(cur)?;
                let c2 = parse_logic_tree(cur)?;
                let c3 = parse_logic_tree(cur)?;
                let c4 = parse_logic_tree(cur)?;
                let c5 = parse_logic_tree(cur)?;
                let style = cur.read_ape_str()?;
                let text = cur.read_ape_str()?;
                let condition = parse_logic_tree(cur)?;
                let params = parse_format_params(cur)?;
                w.xyprints.push(XyPrintFragment {
                    coords: [c0, c1, c2, c3, c4, c5],
                    style,
                    text,
                    condition,
                    params,
                });
            }
            b'M' => {
                let s0 = cur.read_ape_str()?;
                let s1 = cur.read_ape_str()?;
                let s2 = cur.read_ape_str()?;
                let s3 = cur.read_ape_str()?;
                let mut params = [0u16; 12];
                for p in &mut params {
                    *p = cur.read_u16()?;
                }
                w.cam = Some(CamFragment {
                    strings: [s0, s1, s2, s3],
                    params,
                });
            }
            b'Y' => {
                let s0 = cur.read_ape_str()?;
                let s1 = cur.read_ape_str()?;
                let s2 = cur.read_ape_str()?;
                let s3 = cur.read_ape_str()?;
                let p0 = cur.read_u32()?;
                let p1 = cur.read_u32()?;
                w.talk = Some(TalkFragment {
                    strings: [s0, s1, s2, s3],
                    params: [p0, p1],
                });
            }
            b'A' => w.start_console = Some(cur.read_ape_str()?),
            b'N' => w.finish_console = Some(cur.read_ape_str()?),
            b'1' => w.start_switch = Some(cur.read_u32()?),
            b'2' => w.think_switch = Some(cur.read_u32()?),
            b'3' => w.finish_switch = Some(cur.read_u32()?),
            b'W' => w.win_style = Some(cur.read_ape_str()?),
            b'F' => w.font_name = Some(cur.read_ape_str()?),
            b'S' => w.sound_name = Some(cur.read_ape_str()?),
            b'L' => w.flags = cur.read_u32()?,
            b'D' => {
                w.rgbas = Some([
                    cur.read_u32()?,
                    cur.read_u32()?,
                    cur.read_u32()?,
                    cur.read_u32()?,
                ]);
            }
            b'G' => {
                let g0 = parse_logic_tree(cur)?;
                let g1 = parse_logic_tree(cur)?;
                let g2 = parse_logic_tree(cur)?;
                let g3 = parse_logic_tree(cur)?;
                w.geometry = Some([g0, g1, g2, g3]);
            }
            b'V' => {
                let name = cur.read_ape_str()?;
                let value = parse_logic_tree(cur)?;
                w.set_vars.push(WindowSetVar { name, value });
            }
            b'H' => {
                let condition = parse_logic_tree(cur)?;
                let window_id = cur.read_u32()?;
                w.subwindows.push(SubwindowRef {
                    condition,
                    window_id,
                });
            }
            b'I' => {
                let condition = parse_logic_tree(cur)?;
                let path = cur.read_ape_str()?;
                let g0 = parse_logic_tree(cur)?;
                let g1 = parse_logic_tree(cur)?;
                let g2 = parse_logic_tree(cur)?;
                let g3 = parse_logic_tree(cur)?;
                let flags = cur.read_u32()?;
                w.images.push(ImageFragment {
                    condition,
                    path,
                    geometry: [g0, g1, g2, g3],
                    flags,
                });
            }
            b'C' => {
                let condition = parse_logic_tree(cur)?;
                let (text, str_idx) = cur.read_ape_str_tracked()?;
                let params = parse_format_params(cur)?;
                let flow_id = cur.read_u32()?;
                if let Some(idx) = str_idx {
                    cur.strings[idx].flow_id = Some(flow_id);
                }
                w.choices.push(WindowChoice {
                    condition,
                    text,
                    params,
                    flow_id,
                });
            }
            b'O' => w.goto = Some(cur.read_ape_str()?),
            other => {
                return Err(ApeError::InvalidWindowTag {
                    offset: tag_off,
                    tag: other,
                })
            }
        }
    }

    Ok(w)
}

struct RawSwitchNode {
    cmd_type: SwitchCmdType,
    command: String,
    params: Vec<FormatParam>,
    logic: Option<LogicExpr>,
}

fn parse_switch(cur: &mut Cursor<'_>, id: u32) -> Result<ApeSwitch, ApeError> {
    let mut nodes: HashMap<u64, RawSwitchNode> = HashMap::new();
    let switch_start = cur.pos;
    loop {
        let loc = cur.read_u64()?;
        if loc == 0 {
            break;
        }
        let op_off = cur.pos;
        let cmd_type = SwitchCmdType::from_u8(cur.read_u8()?, op_off)?;
        let command = cur.read_ape_str()?;
        let params = parse_format_params(cur)?;
        let logic = parse_logic_tree(cur)?;
        if nodes
            .insert(
                loc,
                RawSwitchNode {
                    cmd_type,
                    command,
                    params,
                    logic,
                },
            )
            .is_some()
        {
            return Err(ApeError::InvalidTree {
                offset: op_off - 8,
                detail: format!("duplicate switch treeloc {loc} in switch {id}"),
            });
        }
    }

    let end_off = cur.pos;
    let end_tag = cur.read_u8()?;
    if end_tag != b'E' {
        return Err(ApeError::InvalidSwitchEnd {
            offset: end_off,
            got: end_tag,
        });
    }

    let root = build_switch_tree(1, &mut nodes);
    if !nodes.is_empty() {
        return Err(ApeError::InvalidTree {
            offset: switch_start,
            detail: format!("{} unattached switch nodes in switch {id}", nodes.len()),
        });
    }

    let mut quest_commands = Vec::new();
    if let Some(r) = &root {
        r.collect_quest_commands(&mut quest_commands);
    }

    Ok(ApeSwitch {
        id,
        root,
        quest_commands,
    })
}

fn build_switch_tree(loc: u64, map: &mut HashMap<u64, RawSwitchNode>) -> Option<SwitchNode> {
    let raw = map.remove(&loc)?;
    let on_true = loc
        .checked_mul(4)
        .and_then(|v| v.checked_add(1))
        .and_then(|c| build_switch_tree(c, map))
        .map(Box::new);
    let on_false = loc
        .checked_mul(4)
        .and_then(|v| v.checked_add(2))
        .and_then(|c| build_switch_tree(c, map))
        .map(Box::new);
    let next = loc
        .checked_mul(4)
        .and_then(|v| v.checked_add(3))
        .and_then(|c| build_switch_tree(c, map))
        .map(Box::new);
    Some(SwitchNode {
        cmd_type: raw.cmd_type,
        command: raw.command,
        params: raw.params,
        logic: raw.logic,
        on_true,
        on_false,
        next,
    })
}

// ---------------------------------------------------------------------------
// `GAMEFLOW.dat` `.txt` prose / glossary helpers
// ---------------------------------------------------------------------------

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
        out.push(win1252_char(b));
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
