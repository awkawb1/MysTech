//! Reader for Anachronox's `ADAT` archive format.
//!
//! Anachronox (2001, Ion Storm) ships its game data as a handful of
//! `.dat` files (`BATTLE.dat`, `OBJECTS.dat`, `SPRITES.dat`, `MAPS.dat`,
//! `MODELS.dat`, ...) under `anoxdata/`. These are *not* the standard id
//! Tech 2 `PACK`/`.pak` format — they use a proprietary container
//! identified here by its magic bytes as "ADAT". No public specification
//! exists for it; the layout below was reverse-engineered by hex-inspecting
//! the retail files and empirically round-tripping every entry in the
//! full retail dataset: 18,645 entries across all 10 archives
//! (BATTLE/GAMEFLOW/GRAPHICS/MAPS/MODELS/OBJECTS/PARTICLES/SCRIPTS/SOUND/
//! TEXTURES), zero extraction failures. See `examples/validate.rs`.
//!
//! # Binary layout
//!
//! ```text
//! [0..16)   Header
//!             0..4   magic: b"ADAT"
//!             4..8   u32 LE  dir_offset    - absolute byte offset of the directory table
//!             8..12  u32 LE  dir_size      - byte length of the directory table
//!             12..16 u32 LE  version       - always observed as 9
//!
//! [16..dir_offset)                  Data region
//!             Each entry's compressed bytes, back-to-back, in whatever
//!             order the directory table's `offset` fields point to (not
//!             necessarily directory order). No padding, no per-entry
//!             header - entry boundaries are only known from the
//!             directory table.
//!
//! [dir_offset..dir_offset+dir_size) Directory table
//!             `dir_size / 144` fixed-size 144-byte records, back to back.
//!             `dir_offset + dir_size == file size` always holds (the
//!             directory table is the last thing in the file).
//! ```
//!
//! Each directory record is 144 bytes:
//!
//! ```text
//! 0..128    name: NUL-terminated ASCII, NUL-padded to 128 bytes.
//!           Backslash-separated relative path, e.g.
//!           `hive\hive1\hive1.bed`.
//! 128..132  u32 LE  offset            - absolute file offset of this entry's data
//! 132..136  u32 LE  decompressed_size - size after zlib inflate
//! 136..140  u32 LE  compressed_size   - size of the zlib stream in the file
//! 140..144  u32 LE  checksum          - algorithm unknown. Ruled out
//!           against the full real dataset (18,645 entries across all
//!           10 archives, including every stored-raw entry): CRC-32
//!           (IEEE) of the decompressed bytes, CRC-32 of the on-disk
//!           (compressed) bytes, CRC-32 of the entry name, Adler-32 of
//!           the decompressed bytes, and the zlib stream's own trailing
//!           Adler-32 (both byte orders) - zero matches for all of
//!           these across every entry. Treated as opaque; not needed
//!           for correct extraction.
//! ```
//!
//! Entry data is normally raw zlib (RFC 1950, `0x78 0xda`/`0x78 0x9c`
//! header), the same format `flate2`'s `ZlibDecoder` expects. When
//! `compressed_size` is `0`, the entry is stored uncompressed instead:
//! read `decompressed_size` bytes directly from `offset` with no
//! inflation. Observed on already-compressed payloads (e.g. `.png`
//! textures) across every archive that has any such entries.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use flate2::read::ZlibDecoder;

const MAGIC: &[u8; 4] = b"ADAT";
const HEADER_LEN: u64 = 16;
const ENTRY_LEN: usize = 144;
const NAME_LEN: usize = 128;

/// One directory entry in an [`AdatArchive`].
#[derive(Debug, Clone)]
pub struct AdatEntry {
    pub name: String,
    pub offset: u32,
    pub decompressed_size: u32,
    pub compressed_size: u32,
    pub checksum: u32,
}

/// An open `ADAT` archive, with its directory table parsed up front.
pub struct AdatArchive {
    file: File,
    entries: Vec<AdatEntry>,
}

/// Errors from opening or reading an [`AdatArchive`].
#[derive(Debug)]
pub enum AdatError {
    Io(io::Error),
    BadMagic,
    TruncatedDirectory,
    EntryNotFound(String),
    /// Inflated bytes didn't match the entry's declared `decompressed_size`.
    SizeMismatch { name: String, expected: u32, actual: usize },
}

impl From<io::Error> for AdatError {
    fn from(e: io::Error) -> Self {
        AdatError::Io(e)
    }
}

impl std::fmt::Display for AdatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AdatError::Io(e) => write!(f, "I/O error: {e}"),
            AdatError::BadMagic => write!(f, "not an ADAT archive (bad magic)"),
            AdatError::TruncatedDirectory => write!(f, "directory table is truncated"),
            AdatError::EntryNotFound(name) => write!(f, "entry not found: {name}"),
            AdatError::SizeMismatch { name, expected, actual } => write!(
                f,
                "decompressed size mismatch for {name}: expected {expected}, got {actual}"
            ),
        }
    }
}

impl std::error::Error for AdatError {}

fn read_u32_le(buf: &[u8]) -> u32 {
    u32::from_le_bytes(buf.try_into().unwrap())
}

impl AdatArchive {
    /// Opens an `ADAT` file and parses its directory table.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AdatError> {
        let mut file = File::open(path)?;

        let mut header = [0u8; HEADER_LEN as usize];
        file.read_exact(&mut header)?;
        if &header[0..4] != MAGIC {
            return Err(AdatError::BadMagic);
        }
        let dir_offset = read_u32_le(&header[4..8]);
        let dir_size = read_u32_le(&header[8..12]);

        if !(dir_size as usize).is_multiple_of(ENTRY_LEN) {
            return Err(AdatError::TruncatedDirectory);
        }
        let entry_count = dir_size as usize / ENTRY_LEN;

        file.seek(SeekFrom::Start(dir_offset as u64))?;
        let mut table = vec![0u8; dir_size as usize];
        file.read_exact(&mut table)?;

        let mut entries = Vec::with_capacity(entry_count);
        for i in 0..entry_count {
            let rec = &table[i * ENTRY_LEN..(i + 1) * ENTRY_LEN];
            let name_bytes = &rec[0..NAME_LEN];
            let nul = name_bytes.iter().position(|&b| b == 0).unwrap_or(NAME_LEN);
            let name = String::from_utf8_lossy(&name_bytes[..nul]).into_owned();
            entries.push(AdatEntry {
                name,
                offset: read_u32_le(&rec[128..132]),
                decompressed_size: read_u32_le(&rec[132..136]),
                compressed_size: read_u32_le(&rec[136..140]),
                checksum: read_u32_le(&rec[140..144]),
            });
        }

        Ok(Self { file, entries })
    }

    /// All entries in directory-table order.
    pub fn entries(&self) -> &[AdatEntry] {
        &self.entries
    }

    /// Extracts and inflates one entry's data by its stored path (backslash
    /// separators, as found in the archive, e.g. `ai\alley_goon.txt`).
    pub fn extract(&mut self, name: &str) -> Result<Vec<u8>, AdatError> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.name == name)
            .ok_or_else(|| AdatError::EntryNotFound(name.to_string()))?
            .clone();

        self.file.seek(SeekFrom::Start(entry.offset as u64))?;

        let out = if entry.compressed_size == 0 {
            let mut out = vec![0u8; entry.decompressed_size as usize];
            self.file.read_exact(&mut out)?;
            out
        } else {
            let mut compressed = vec![0u8; entry.compressed_size as usize];
            self.file.read_exact(&mut compressed)?;
            let mut decoder = ZlibDecoder::new(&compressed[..]);
            let mut out = Vec::with_capacity(entry.decompressed_size as usize);
            decoder.read_to_end(&mut out)?;
            out
        };

        if out.len() != entry.decompressed_size as usize {
            return Err(AdatError::SizeMismatch {
                name: entry.name,
                expected: entry.decompressed_size,
                actual: out.len(),
            });
        }
        Ok(out)
    }
}
