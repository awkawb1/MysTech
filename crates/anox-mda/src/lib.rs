//! Parser for Anachronox's `.mda` format (138 real files, all inside
//! `MODELS.dat`).
//!
//! This is a small nested-block scripting language layered on top of an
//! `.md2` base model, used for two purposes observed in the real corpus:
//! attaching a separate head mesh at fixed vertex indices for close-up
//! dialogue rendering (`basemodel`/`headtri`), and defining alternate
//! skin "profiles" - e.g. a damaged/hurt look, or a seasonal palette
//! swap - as a tree of `profile { skin { pass { ... } } }` blocks, very
//! much in the spirit of Quake III's `.shader` scripts.
//!
//! The grammar below was confirmed by reading every one of the 138 real
//! `.mda` files (not just the single sample originally spotted), via
//! `examples/validate.rs` against a live `MODELS.dat`.
//!
//! # Lexical structure
//!
//! - First non-empty line must be exactly `MDA1` (the `\r\n` line ending
//!   is not part of the magic).
//! - `#` starts a line comment (observed only as whole-line comments in
//!   the corpus).
//! - Blank lines are ignored anywhere.
//! - A line's first whitespace-separated token is a *keyword*. If that
//!   token itself contains a literal `=` (the single exception,
//!   `basemodel=models/boots/boots.md2`, vs. every other file's
//!   space-separated `basemodel models/...`), the keyword is the part
//!   before `=` and the part after becomes the first argument - i.e.
//!   `key=value` and `key value` are accepted interchangeably.
//! - Remaining tokens on the line are *arguments*, tokenized with
//!   `"..."`-aware whitespace splitting: a double-quoted span (which may
//!   contain spaces, slashes, or backslashes - backslash is a literal
//!   path separator here, not an escape character) is one argument with
//!   the quotes stripped; everything else splits on whitespace runs.
//! - If a keyword's own line is immediately followed (skipping blank/
//!   comment lines) by a line that is exactly `{`, that keyword opens a
//!   block: all statements up to the matching `}` become its `body`.
//!   Braces are always on their own line in the real corpus - `name {`
//!   on one line was never observed.
//!
//! # Grammar (every keyword found across all 138 real files)
//!
//! - `basemodel <path>` - top-level, present in 137/138 files (missing
//!   only in the one `$TEST`-blob outlier, see below). Path to the base
//!   `.md2` this attachment data applies to.
//! - `headtri <v0> <v1> <v2>` - top-level, present in 52/138 files.
//!   Three decimal vertex indices on the base model's first frame,
//!   presumably the attachment triangle for a separate head mesh.
//! - `profile [NAME]` `{ ... }` - a named (bare identifier, e.g. `HURT`,
//!   `LABC`) or anonymous skin-profile block. Body statements seen:
//!   `evaluate "<expr>"` (a game-state condition string gating this
//!   profile/skin, e.g. `"mystech_active==1"`) and one or more `skin`
//!   blocks.
//! - `skin` `{ ... }` - a set of texture passes; body is one or more
//!   `pass` blocks.
//! - `pass` `{ ... }` - body is a flat list of directives, every one of
//!   which was observed with exactly these keyword/argument shapes:
//!   - `map <path>` / `clampmap <path>` (path bare or quoted)
//!   - `blendmode <add|multiply|none|normal>`
//!   - `cull <back|front|disable>`
//!   - `alphafunc <ge128|gt0|lt128>`
//!   - `rgbgen <ambient|diffusezero|identity|...>`
//!   - `depthfunc <equal|less>`
//!   - `depthwrite <0|1>`
//!   - `uvgen <sphere|...>`
//!   - `uvmod scroll <dx> <dy>` (floats, e.g. `-.008`, `0.25`)
//!   - `sort <blend|opaque>`
//!
//!   This parser does not hardcode that directive vocabulary: every
//!   statement (block or leaf) is captured generically as a
//!   [`Statement`] with a `name` and raw string `args`, so an
//!   unrecognized future directive still parses instead of erroring.
//!
//! # Encoded/"armored" binary blobs
//!
//! 54 of the 138 real files (not just the one originally spotted) embed
//! one or more binary blobs instead of, or alongside, plaintext
//! `profile` blocks - preceded by a comment reading "ABSOLUTELY do not
//! modify the following! It is binary data used by Anachronox." Each
//! blob is a line shaped like `$MARKER:AAAAAAAA:BBBBBBBB:CCCCCCCC`
//! (three 8-hex-digit fields) followed by one or more `&`-prefixed
//! lines of armored text. Four markers occur in the real corpus:
//! `$ANIP` (53 files), `$BONE` (50), `$MRPH` (49), and `$TEST` (1 - the
//! original sample, `boots\boots.mda`). These are plausibly per-bone
//! animation-pose, skeleton, and morph-target data for the (much more
//! common, 54/138 files) skeletal character rig used for close-up
//! dialogue rendering - as opposed to the plaintext-`profile`-only
//! files, which use the simpler flat `.md2` vertex-animation rig.
//!
//! ## The armor encoding (confirmed)
//!
//! Stripping the leading `&` and line breaks from every armor line and
//! concatenating them gives a text string using a **64-symbol
//! alphabet**: `0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz./`
//! (digits, then uppercase, then lowercase, then `.` and `/` - i.e.
//! plain base64 with the digits moved to the front of the alphabet
//! instead of standard base64's `A...Za...z0...9+/` ordering). Each
//! group of 4 characters decodes to 3 bytes exactly like standard
//! base64 (6 bits/char, MSB-first). This was confirmed two ways:
//!
//! 1. **Arithmetic**: the `BBBBBBBB` field is *always* exactly
//!    `3 * (armor character count / 4)` - i.e. it is precisely the
//!    decoded byte length, and in every real instance checked it is a
//!    multiple of 3, so the armor text is always an exact multiple of 4
//!    characters with no padding character needed. (`AAAAAAAA` is a
//!    second, smaller size whose exact meaning was not pinned down -
//!    its relationship to `BBBBBBBB` varies per instance, e.g. two real
//!    `$BONE` blobs differ by 0 bytes and 16 bytes respectively, ruling
//!    out both "fixed per-marker header size" and "simple round-up
//!    padding" as explanations. Not needed to recover the raw bytes.)
//! 2. **Content cross-check**: decoding the `$BONE` blob in
//!    `newface\boots\boots.mda` with this alphabet gives bytes 8..12
//!    and 12..16 as little-endian `u32`s `677` and `623` - which are
//!    exactly the file's own plaintext `headtri 677 623 624` values
//!    (first two of three). This is essentially impossible by chance
//!    and confirms both the alphabet and that this data is raw
//!    (uncompressed), not a zlib/deflate stream - deflated bytes
//!    wouldn't reproduce an unrelated plaintext value verbatim at a
//!    fixed offset.
//!
//! [`MdaFile::encoded_blobs`] exposes every blob as a structured
//! [`EncodedBlob`] (marker name, the two size fields, checksum, and the
//! raw armor text), with [`EncodedBlob::decode`] performing the above
//! and returning the raw bytes. The bytes' *internal* structure (the
//! actual bone/pose/morph record layout) is not decoded - that is a
//! separate, substantially larger reverse-engineering effort than
//! cracking the armor, and out of scope here.
//!
//! ## The one file that still doesn't decode: `boots\boots.mda`
//!
//! The original `$TEST` sample contains one character (`[`, at a fixed
//! position) that is not in the confirmed 64-symbol alphabet. This was
//! checked against real extraction (not a bug in this project's
//! `ADAT` reader, which round-trips 100% of the real corpus
//! byte-for-byte) and against all 64 possible substitutions for that
//! position (none produce recognizably-structured output - the
//! decoded bytes are genuinely binary with no independent value to
//! cross-check against, unlike the `$BONE` example above). Given the
//! marker is literally named `TEST` (vs. the four-digit-consistent
//! production markers) and is the *only* one of 153 real blobs with an
//! out-of-alphabet character, the most likely explanation is that this
//! one asset is placeholder/scratch data from development that was
//! never cleaned up, rather than a gap in the decoder. `decode()`
//! reports this case as [`ArmorError::InvalidChar`] rather than
//! guessing at a byte value.
//!
//! ## `headtri`/head-attachment investigation (inconclusive - a lead, not a resolution)
//!
//! `headtri`'s purpose (what separate head mesh it attaches, and how that
//! mesh is referenced) is still unconfirmed. One real lead was followed
//! further without reaching a conclusion: `stiletto\stiletto.mda`'s
//! decoded `$BONE` blob (`basemodel = models/stiletto/stiletto_dance.md2`,
//! `headtri = [633, 462, 482]`) contains, after a 20-byte opaque header, a
//! `"HEAD"`-tagged 64-byte record followed by ~594 further 64-byte records.
//! Each of those records decodes cleanly as four `[w: f32, x: f32, y: f32,
//! z: f32]` quads - the first quad always `w = 1.0` (a homogeneous point)
//! and the next three always `w = 0.0` (homogeneous vectors) - i.e. the
//! shape of a rigid coordinate frame (one origin + three basis axes).
//! Values change smoothly from one record to the next (e.g. record 0's
//! `y ≈ 0.981` vs. record 4's `y ≈ 1.185`), consistent with one frame per
//! some per-index animation table - a plausible fit for "the `headtri`
//! triangle's rigid attachment frame, precomputed per animation frame so
//! the engine doesn't need to re-derive it from the (bone-less) `.md2` at
//! runtime."
//!
//! This could **not** be confirmed against `stiletto_dance.md2` itself:
//! that file (as currently resolved from a live retail install) has 455
//! frames, 364 vertices, and 674 triangles - none of which is ~594/595.
//! More tellingly, `headtri`'s own indices (`633`, `462`, `482`) **exceed**
//! `stiletto_dance.md2`'s vertex count (`364`) - they aren't even valid
//! indices into this file. Either `headtri` indexes into a different/
//! larger mesh than the one currently resolved by this crate's basemodel
//! lookup (a version mismatch, a different file this name happens to also
//! match, or a vertex space the `$BONE` blob's own data defines
//! internally rather than referencing `.md2` at all), or there's a
//! resolution bug in how `basemodel` paths get mapped to real `MODELS.dat`
//! entries. Recorded here, unresolved, so a future attempt starts from
//! this point rather than re-discovering the coordinate-frame pattern
//! from scratch.

use std::fmt;

/// One parsed statement: a keyword, its raw string arguments, and - if
/// the keyword opened a `{ ... }` block - its nested body statements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub name: String,
    pub args: Vec<String>,
    pub body: Vec<Statement>,
}

/// A parsed `.mda` file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MdaFile {
    /// From the top-level `basemodel <path>` statement, if present.
    pub basemodel: Option<String>,
    /// From the top-level `headtri <a> <b> <c>` statement, if present.
    pub headtri: Option<[u32; 3]>,
    /// All top-level statements in file order, including `basemodel`,
    /// `headtri`, and any `profile { ... }` blocks. Provided alongside
    /// the convenience fields above so nothing in the plaintext grammar
    /// is lost.
    pub statements: Vec<Statement>,
    /// Every `$MARKER:...` armored binary blob found in the file, in
    /// file order. See the module docs for the armor encoding.
    pub encoded_blobs: Vec<EncodedBlob>,
}

/// One `$MARKER:AAAAAAAA:BBBBBBBB:CCCCCCCC` armored binary blob. See
/// the module docs for what's confirmed about these fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedBlob {
    /// The marker name, e.g. `"BONE"`, `"ANIP"`, `"MRPH"`, `"TEST"`.
    pub marker: String,
    /// The `AAAAAAAA` header field. Meaning unconfirmed - see module
    /// docs.
    pub field_a: u32,
    /// The `BBBBBBBB` header field: confirmed to equal exactly the
    /// number of raw bytes the armor text decodes to.
    pub encoded_len: u32,
    /// The `CCCCCCCC` header field. Likely a checksum; algorithm
    /// unconfirmed (not needed to decode the blob).
    pub checksum: u32,
    /// The raw armor text: every `&`-prefixed line's content, with the
    /// leading `&` and line breaks stripped, concatenated in order.
    pub armor: String,
}

/// 64-symbol alphabet used by the armor encoding: digits, then
/// uppercase, then lowercase, then `.` and `/`. See module docs.
const ARMOR_ALPHABET: &[u8; 64] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz./";

/// Errors from [`EncodedBlob::decode`].
#[derive(Debug)]
pub enum ArmorError {
    /// The armor text's length isn't a multiple of 4 characters.
    BadLength(usize),
    /// A character at the given byte offset (into the armor text) is
    /// not in [`ARMOR_ALPHABET`].
    InvalidChar { offset: usize, char: char },
    /// Decoded successfully, but the byte count didn't match
    /// [`EncodedBlob::encoded_len`].
    LengthMismatch { expected: u32, actual: usize },
}

impl fmt::Display for ArmorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArmorError::BadLength(len) => {
                write!(f, "armor text length {len} is not a multiple of 4")
            }
            ArmorError::InvalidChar { offset, char } => {
                write!(f, "invalid armor character '{char}' at offset {offset}")
            }
            ArmorError::LengthMismatch { expected, actual } => write!(
                f,
                "decoded {actual} bytes but encoded_len declares {expected}"
            ),
        }
    }
}

impl std::error::Error for ArmorError {}

fn armor_value(c: char) -> Option<u8> {
    ARMOR_ALPHABET.iter().position(|&a| a as char == c).map(|p| p as u8)
}

impl EncodedBlob {
    /// Decodes [`Self::armor`] to raw bytes.
    pub fn decode(&self) -> Result<Vec<u8>, ArmorError> {
        let chars: Vec<char> = self.armor.chars().collect();
        if !chars.len().is_multiple_of(4) {
            return Err(ArmorError::BadLength(chars.len()));
        }

        let mut out = Vec::with_capacity(chars.len() / 4 * 3);
        for (group_idx, group) in chars.chunks(4).enumerate() {
            let mut vals = [0u8; 4];
            for (i, &c) in group.iter().enumerate() {
                vals[i] = armor_value(c).ok_or(ArmorError::InvalidChar {
                    offset: group_idx * 4 + i,
                    char: c,
                })?;
            }
            let n = (vals[0] as u32) << 18
                | (vals[1] as u32) << 12
                | (vals[2] as u32) << 6
                | (vals[3] as u32);
            out.push((n >> 16) as u8);
            out.push((n >> 8) as u8);
            out.push(n as u8);
        }

        if out.len() != self.encoded_len as usize {
            return Err(ArmorError::LengthMismatch {
                expected: self.encoded_len,
                actual: out.len(),
            });
        }
        Ok(out)
    }
}

/// Errors from parsing an [`MdaFile`].
#[derive(Debug)]
pub enum MdaError {
    BadMagic,
    /// A `headtri` statement didn't have exactly 3 integer arguments.
    BadHeadtri(Vec<String>),
    /// A `{` block was opened but never closed before EOF.
    UnterminatedBlock(String),
    /// A `}` appeared with no matching open block.
    UnmatchedClose,
}

impl fmt::Display for MdaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MdaError::BadMagic => write!(f, "not an MDA file (expected 'MDA1' on the first line)"),
            MdaError::BadHeadtri(args) => {
                write!(f, "headtri expects 3 integer arguments, got {args:?}")
            }
            MdaError::UnterminatedBlock(name) => {
                write!(f, "block '{name}' opened with '{{' but never closed")
            }
            MdaError::UnmatchedClose => write!(f, "'}}' with no matching open block"),
        }
    }
}

impl std::error::Error for MdaError {}

/// Splits a line into whitespace-separated tokens, treating a
/// `"..."`-quoted span as one token with the quotes stripped.
fn tokenize(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        if chars.peek() == Some(&'"') {
            chars.next();
            let mut tok = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                tok.push(c);
            }
            tokens.push(tok);
        } else {
            let mut tok = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                tok.push(c);
                chars.next();
            }
            tokens.push(tok);
        }
    }
    tokens
}

/// Tokenizes one statement line into `(keyword, args)`, handling the
/// `key=value` form (only ever seen on `basemodel=...`) by splitting
/// the first token on `=` if it contains one.
fn tokenize_statement(line: &str) -> (String, Vec<String>) {
    let mut tokens = tokenize(line);
    if tokens.is_empty() {
        return (String::new(), Vec::new());
    }
    let first = tokens.remove(0);
    if let Some(eq) = first.find('=') {
        let name = first[..eq].to_string();
        let rest = &first[eq + 1..];
        let mut args = Vec::new();
        if !rest.is_empty() {
            args.push(rest.to_string());
        }
        args.extend(tokens);
        (name, args)
    } else {
        (first, tokens)
    }
}

struct Lines<'a> {
    iter: std::iter::Peekable<std::vec::IntoIter<&'a str>>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let lines: Vec<&str> = text
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        Lines { iter: lines.into_iter().peekable() }
    }

    fn next(&mut self) -> Option<&'a str> {
        self.iter.next()
    }

    fn peek(&mut self) -> Option<&&'a str> {
        self.iter.peek()
    }
}

fn parse_block(lines: &mut Lines) -> Result<Vec<Statement>, MdaError> {
    let mut statements = Vec::new();
    while let Some(&line) = lines.peek() {
        if line == "}" {
            return Ok(statements);
        }
        lines.next();
        let (name, args) = tokenize_statement(line);
        let body = if lines.peek() == Some(&"{") {
            lines.next();
            let body = parse_block(lines)?;
            match lines.next() {
                Some("}") => {}
                _ => return Err(MdaError::UnterminatedBlock(name.clone())),
            }
            body
        } else {
            Vec::new()
        };
        statements.push(Statement { name, args, body });
    }
    Ok(statements)
}

impl MdaFile {
    /// Parses a `.mda` file's decompressed text content.
    pub fn parse(text: &str) -> Result<Self, MdaError> {
        let mut raw_lines = text.lines().map(|l| l.trim_end_matches('\r'));
        let magic = raw_lines.find(|l| !l.trim().is_empty());
        if magic.map(|l| l.trim()) != Some("MDA1") {
            return Err(MdaError::BadMagic);
        }

        // Split off every raw $MARKER:/& armor block before handing the
        // rest to the normal statement tokenizer, since their content
        // isn't valid statement grammar. A file may contain several
        // (e.g. $ANIP, $BONE, $MRPH back to back) - see module docs.
        let rest_start = text.find("MDA1").map(|i| i + 4).unwrap_or(0);
        let rest = &text[rest_start..];

        let mut plain_lines = Vec::new();
        let mut encoded_blobs = Vec::new();
        let mut current: Option<(String, u32, u32, u32, String)> = None;
        for line in rest.lines() {
            let trimmed = line.trim_end_matches('\r');
            if let Some((_, _, _, _, armor)) = current.as_mut() {
                if let Some(rest) = trimmed.trim_start().strip_prefix('&') {
                    armor.push_str(rest);
                    continue;
                }
                let (marker, field_a, encoded_len, checksum, armor) = current.take().unwrap();
                encoded_blobs.push(EncodedBlob { marker, field_a, encoded_len, checksum, armor });
            }
            if let Some(header) = parse_blob_header(trimmed.trim_start()) {
                current = Some((header.0, header.1, header.2, header.3, String::new()));
                continue;
            }
            plain_lines.push(trimmed);
        }
        if let Some((marker, field_a, encoded_len, checksum, armor)) = current {
            encoded_blobs.push(EncodedBlob { marker, field_a, encoded_len, checksum, armor });
        }

        let plain_text = plain_lines.join("\n");
        let mut lines = Lines::new(&plain_text);
        let statements = parse_block(&mut lines)?;
        if lines.next().is_some() {
            return Err(MdaError::UnmatchedClose);
        }

        let mut basemodel = None;
        let mut headtri = None;
        for stmt in &statements {
            match stmt.name.as_str() {
                "basemodel" if !stmt.args.is_empty() => {
                    basemodel = Some(stmt.args[0].clone());
                }
                "headtri" => {
                    if stmt.args.len() != 3 {
                        return Err(MdaError::BadHeadtri(stmt.args.clone()));
                    }
                    let parsed: Result<Vec<u32>, _> =
                        stmt.args.iter().map(|a| a.parse::<u32>()).collect();
                    match parsed {
                        Ok(v) => headtri = Some([v[0], v[1], v[2]]),
                        Err(_) => return Err(MdaError::BadHeadtri(stmt.args.clone())),
                    }
                }
                _ => {}
            }
        }

        Ok(MdaFile { basemodel, headtri, statements, encoded_blobs })
    }
}

/// Parses a `$MARKER:AAAAAAAA:BBBBBBBB:CCCCCCCC` header line into
/// `(marker, field_a, encoded_len, checksum)`. Returns `None` if `line`
/// doesn't match that shape.
fn parse_blob_header(line: &str) -> Option<(String, u32, u32, u32)> {
    let rest = line.strip_prefix('$')?;
    let mut parts = rest.split(':');
    let marker = parts.next()?;
    if marker.is_empty() || !marker.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let field_a = u32::from_str_radix(parts.next()?, 16).ok()?;
    let encoded_len = u32::from_str_radix(parts.next()?, 16).ok()?;
    let checksum = u32::from_str_radix(parts.next()?, 16).ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((marker.to_string(), field_a, encoded_len, checksum))
}
