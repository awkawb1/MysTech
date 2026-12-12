//! Parser for Anachronox's `.atd` format (195 real files across
//! `MODELS.dat` (88), `TEXTURES.dat` (53), `GAMEFLOW.dat` (44), and
//! `GRAPHICS.dat` (10)): plaintext descriptions of procedurally-generated
//! textures (animated sprite sheets, cross-fade "interform" blends, and
//! static noise).
//!
//! One real file, `boots\boots1.atd`, is itself the authors' own format
//! documentation (comments explaining every key), which this grammar is
//! transcribed from directly, then confirmed against all 195 real files.
//!
//! # Grammar
//!
//! - First non-empty line must be exactly `ATD1`.
//! - `#` or `//` starts a whole-line comment (`//` appears in
//!   `GAMEFLOW.dat :: hivegame\shot\hiveshot.atd`).
//! - Blank lines are ignored anywhere.
//! - Every other line is one of:
//!   - a **property**: `key = value` (whitespace around `=` is
//!     optional/variable in the real corpus - both `type = animation`
//!     and `type=interform` appear). Collected in file order into
//!     [`AtdFile::properties`] until the first section marker.
//!   - a **section marker**: a line starting with `!` (only `!bitmap`
//!     and `!frame` were observed in the real corpus), which starts a
//!     new [`AtdSection`]. Every `key = value` line after a section
//!     marker belongs to that section (not to top-level `properties`)
//!     until the next section marker or EOF.
//! - No value in the real corpus is ever quoted; values are plain
//!   non-whitespace-trimmed strings (a path may still contain `/`, `.`,
//!   `-`, etc. unquoted).
//!
//! # Confirmed `type` values and their properties (from the real corpus)
//!
//! - `whitenoise`: just `width`, `height` (both power-of-two output
//!   dimensions). No sections.
//! - `interform`: a cross-fade between two parent 8-bit images -
//!   `width`, `height`, `mother`/`father` (paths to 8-bit PNGs),
//!   `mother_move`/`father_move` (e.g. `scroll`), `mother_vx`/
//!   `mother_vy`/`father_vx`/`father_vy` (float velocities),
//!   `mother_strength`/`father_strength`/`mother_speed`/`father_speed`/
//!   `mother_rate`/`father_rate` (seen less often - exact semantics not
//!   pinned down, kept as opaque string values like everything else),
//!   `palette` (a truecolor PNG), `colortype`, `bilinear`. No sections.
//! - `animation`: a flipbook built from referenced bitmaps - top-level
//!   `colortype`, `width`, `height`, `bilinear`, then an ordered list of
//!   `!bitmap` sections (each with one `file = <path>` key; bitmaps are
//!   referenced by their 0-based position among `!bitmap` sections, not
//!   by an explicit index field) and `!frame` sections (`bitmap = <N>`,
//!   `next = <N>` (next frame index, can loop back to 0), `wait =
//!   <seconds>`, and optionally `x`/`y` (integer offsets)).
//!
//! This parser does not special-case `type`'s value or hardcode a
//! per-type key set: `properties` and each [`AtdSection`]'s `fields` are
//! plain ordered `(key, value)` lists, so any key/type combination not
//! yet seen in the corpus still parses instead of erroring.

use std::fmt;

/// One `!bitmap` or `!frame` block: its marker name (without the `!`)
/// and its `key = value` fields in file order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AtdSection {
    pub name: String,
    pub fields: Vec<(String, String)>,
}

impl AtdSection {
    /// Looks up a field's value by key (first match, case-sensitive).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// A parsed `.atd` file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AtdFile {
    /// Top-level `key = value` pairs, in file order, up to the first
    /// `!section` marker (or all of them, if there are no sections).
    pub properties: Vec<(String, String)>,
    /// `!bitmap`/`!frame` blocks, in file order.
    pub sections: Vec<AtdSection>,
}

impl AtdFile {
    /// Looks up a top-level property's value by key (first match).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// All sections named `name`, in file order (e.g. all `!bitmap`
    /// blocks, in the order that defines their implicit 0-based index).
    pub fn sections_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a AtdSection> {
        self.sections.iter().filter(move |s| s.name == name)
    }
}

/// Errors from parsing an [`AtdFile`].
#[derive(Debug)]
pub enum AtdError {
    BadMagic,
    /// A non-comment, non-blank, non-section-marker line had no `=`.
    MalformedLine(String),
}

impl fmt::Display for AtdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AtdError::BadMagic => write!(f, "not an ATD file (expected 'ATD1' on the first line)"),
            AtdError::MalformedLine(line) => {
                write!(f, "expected 'key = value' or '!section', got: {line:?}")
            }
        }
    }
}

impl std::error::Error for AtdError {}

impl AtdFile {
    /// Parses a `.atd` file's decompressed text content.
    pub fn parse(text: &str) -> Result<Self, AtdError> {
        let mut lines = text.lines().map(|l| l.trim_end_matches('\r').trim());
        let magic = lines.by_ref().find(|l| !l.is_empty());
        if magic != Some("ATD1") {
            return Err(AtdError::BadMagic);
        }

        let mut properties = Vec::new();
        let mut sections: Vec<AtdSection> = Vec::new();

        for line in lines {
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            if let Some(name) = line.strip_prefix('!') {
                sections.push(AtdSection {
                    name: name.trim().to_string(),
                    fields: Vec::new(),
                });
                continue;
            }
            let Some(eq) = line.find('=') else {
                return Err(AtdError::MalformedLine(line.to_string()));
            };
            let key = line[..eq].trim().to_string();
            let value = line[eq + 1..].trim().to_string();
            match sections.last_mut() {
                Some(section) => section.fields.push((key, value)),
                None => properties.push((key, value)),
            }
        }

        Ok(AtdFile {
            properties,
            sections,
        })
    }
}
