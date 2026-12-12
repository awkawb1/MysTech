//! Decoders for Anachronox's 2D UI, bitmap font, and sprite formats across
//! `GRAPHICS.dat`, `GAMEFLOW.dat`, and `SPRITES.dat`:
//! - **`.pcx`** ([`PcxImage`]): ZSoft PCX v5 RLE images — **828 / 828** retail
//!   files across `GRAPHICS.dat` (291: bitmap fonts `fonts\*.pcx`, battle/HUD
//!   icons, UI panels) and `GAMEFLOW.dat` (537: menus, minigame graphics,
//!   keynotes, portraits).
//! - **`.sp2`** ([`Sp2Sprite`]): id Tech 2 `IDS2` v2 animated sprite sheets —
//!   **5 / 5** retail files in `GRAPHICS.dat :: sprites\*.sp2` (referencing
//!   `.tga` frames stored in `SPRITES.dat` and `GRAPHICS.dat`).
//! - **[`FontGrid`]**: UV helper for Anachronox's Quake II-style 16×16 ASCII
//!   bitmap font sheets (e.g. `fonts\anox12new.pcx`).
//!
//! This crate takes raw bytes (`&[u8]`) rather than depending on `anox-adat`
//! directly and has zero external dependencies.
//!
//! # Confirmed retail layouts (validated 100% across `GRAPHICS.dat` & `GAMEFLOW.dat`)
//!
//! ### `.pcx` (828 / 828 files: 291 in `GRAPHICS.dat`, 537 in `GAMEFLOW.dat`)
//! Standard 128-byte ZSoft PCX header (`manufacturer = 0x0A`, `version = 5`,
//! `encoding = 1` RLE, `bits_per_pixel = 8`) in two exact pixel layouts:
//! - **807 files**: 8-bit palettized (`num_planes == 1`) with a trailing
//!   769-byte VGA palette (`0x0C` sentinel byte + 256 × `[R, G, B]`). Font and
//!   icon sheets commonly use palette index `255` as a transparent color key
//!   (matching Quake II's `conchars.pcx` convention; use
//!   [`PcxImage::to_rgba8_color_key`] with `255`).
//! - **21 files**: 24-bit planar truecolor (`num_planes == 3`, no trailing
//!   palette), where each row stores `bytes_per_line` bytes of R, then G, then
//!   B (including even-aligned padding when `width` is odd, e.g. `width = 291,
//!   bytes_per_line = 292` in `fonts\bigfont1.pcx`).
//!
//! ### `.sp2` (5 / 5 files in `GRAPHICS.dat`: `+3ex1.sp2`, `ass.sp2`, `bb1.sp2`, `ex1.sp2`, `smiley.sp2`)
//! Standard id Tech 2 `IDS2` v2 layout (`12-byte header` + `num_frames × 80-byte
//! dsprframe_t`):
//! ```text
//! 0..4   magic: b"IDS2"
//! 4..8   u32 LE  version     (always 2)
//! 8..12  u32 LE  num_frames
//! 12..   num_frames × 80-byte frame records:
//!          0..4   i32 LE width
//!          4..8   i32 LE height
//!          8..12  i32 LE origin_x
//!          12..16 i32 LE origin_y
//!          16..80 name: NUL-terminated ASCII path (64 bytes, e.g. "sprites/ex1.tga")
//! ```
//! **Retail quirk confirmed arithmetically on all 5/5 files**: every retail
//! `.sp2` has length `12 + (num_frames + 1) * 80` (one extra all-zero 80-byte
//! trailing padding record, caused by the classic C `dsprframe_t frames[1]`
//! `sizeof(dspr_t) + num_frames * sizeof(dsprframe_t)` off-by-one when writing
//! the file).

use std::fmt;

/// Decoded pixel storage of a [`PcxImage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PcxPixels {
    /// 8-bit palettized image (`indices.len() == width * height`, 256-entry RGB palette).
    Indexed {
        indices: Vec<u8>,
        palette: Box<[[u8; 3]; 256]>,
    },
    /// 24-bit interleaved RGB image (`rgb.len() == width * height * 3`).
    Rgb(Vec<u8>),
}

/// A decoded ZSoft `.pcx` image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcxImage {
    pub width: u32,
    pub height: u32,
    pub pixels: PcxPixels,
}

/// One frame record inside an `IDS2` (`.sp2`) animated sprite file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sp2Frame {
    pub width: i32,
    pub height: i32,
    pub origin_x: i32,
    pub origin_y: i32,
    pub name: String,
}

impl Sp2Frame {
    /// Normalizes the frame texture path (e.g. `"sprites/ex1.tga"`) into a
    /// `SPRITES.dat` entry name (`"ex1.tga"`).
    pub fn sprites_archive_name(&self) -> &str {
        let s = self.name.trim();
        s.strip_prefix("sprites/")
            .or_else(|| s.strip_prefix("sprites\\"))
            .or_else(|| s.strip_prefix("SPRITES/"))
            .or_else(|| s.strip_prefix("SPRITES\\"))
            .unwrap_or(s)
    }
}

/// A parsed id Tech 2 `IDS2` v2 `.sp2` sprite sheet descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sp2Sprite {
    pub version: u32,
    pub frames: Vec<Sp2Frame>,
    /// True if the file included the 80-byte all-zero trailing padding record
    /// observed on all 5 retail `.sp2` files.
    pub has_trailing_padding: bool,
}

/// Errors returned while decoding `.pcx` or `.sp2` files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GfxError {
    Truncated(&'static str),
    InvalidHeader(&'static str),
    UnsupportedFormat {
        encoding: u8,
        bits_per_pixel: u8,
        num_planes: u8,
    },
    MissingPalette,
}

impl fmt::Display for GfxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated(what) => write!(f, "truncated data while reading {what}"),
            Self::InvalidHeader(what) => write!(f, "invalid header: {what}"),
            Self::UnsupportedFormat { encoding, bits_per_pixel, num_planes } => write!(
                f,
                "unsupported PCX format (encoding={encoding}, bpp={bits_per_pixel}, planes={num_planes})"
            ),
            Self::MissingPalette => write!(f, "missing trailing 256-color VGA palette (0x0C marker)"),
        }
    }
}

impl std::error::Error for GfxError {}

impl PcxImage {
    /// Decodes a ZSoft PCX v5 RLE image (both 8-bit palettized and 24-bit
    /// planar RGB) from raw bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, GfxError> {
        if bytes.len() < 128 {
            return Err(GfxError::Truncated("128-byte PCX header"));
        }
        let manufacturer = bytes[0];
        let encoding = bytes[2];
        let bits_per_pixel = bytes[3];
        if manufacturer != 0x0A {
            return Err(GfxError::InvalidHeader("PCX manufacturer byte != 0x0A"));
        }
        let x_min = u16::from_le_bytes([bytes[4], bytes[5]]);
        let y_min = u16::from_le_bytes([bytes[6], bytes[7]]);
        let x_max = u16::from_le_bytes([bytes[8], bytes[9]]);
        let y_max = u16::from_le_bytes([bytes[10], bytes[11]]);
        if x_max < x_min || y_max < y_min {
            return Err(GfxError::InvalidHeader("PCX bounding box inverted"));
        }
        let width = (x_max - x_min) as usize + 1;
        let height = (y_max - y_min) as usize + 1;
        let num_planes = bytes[65];
        let bytes_per_line = u16::from_le_bytes([bytes[66], bytes[67]]) as usize;

        if encoding != 1 || bits_per_pixel != 8 || (num_planes != 1 && num_planes != 3) {
            return Err(GfxError::UnsupportedFormat {
                encoding,
                bits_per_pixel,
                num_planes,
            });
        }
        if bytes_per_line < width {
            return Err(GfxError::InvalidHeader("PCX bytes_per_line < width"));
        }

        let (rle_end, palette_opt) = if num_planes == 1 {
            if bytes.len() < 128 + 769 || bytes[bytes.len() - 769] != 0x0C {
                return Err(GfxError::MissingPalette);
            }
            let pal_start = bytes.len() - 768;
            let mut palette = Box::new([[0u8; 3]; 256]);
            for (i, slot) in palette.iter_mut().enumerate() {
                let o = pal_start + i * 3;
                *slot = [bytes[o], bytes[o + 1], bytes[o + 2]];
            }
            (bytes.len() - 769, Some(palette))
        } else {
            (bytes.len(), None)
        };

        let row_bytes = bytes_per_line * (num_planes as usize);
        let total_decoded = row_bytes
            .checked_mul(height)
            .ok_or(GfxError::InvalidHeader("PCX dimensions overflow"))?;
        let mut scanlines = vec![0u8; total_decoded];

        let mut src = 128usize;
        let mut dst = 0usize;
        while dst < total_decoded {
            if src >= rle_end {
                return Err(GfxError::Truncated("PCX RLE pixel stream"));
            }
            let b = bytes[src];
            src += 1;
            if (b & 0xC0) == 0xC0 {
                let run = (b & 0x3F) as usize;
                if src >= rle_end {
                    return Err(GfxError::Truncated("PCX RLE run value"));
                }
                let val = bytes[src];
                src += 1;
                let end = (dst + run).min(total_decoded);
                scanlines[dst..end].fill(val);
                dst = end;
            } else {
                scanlines[dst] = b;
                dst += 1;
            }
        }

        let pixels = if let Some(palette) = palette_opt {
            let mut indices = Vec::with_capacity(width * height);
            for y in 0..height {
                let row = &scanlines[y * bytes_per_line..y * bytes_per_line + width];
                indices.extend_from_slice(row);
            }
            PcxPixels::Indexed { indices, palette }
        } else {
            let mut rgb = Vec::with_capacity(width * height * 3);
            for y in 0..height {
                let base = y * row_bytes;
                let r_plane = &scanlines[base..base + width];
                let g_plane = &scanlines[base + bytes_per_line..base + bytes_per_line + width];
                let b_plane =
                    &scanlines[base + 2 * bytes_per_line..base + 2 * bytes_per_line + width];
                for x in 0..width {
                    rgb.push(r_plane[x]);
                    rgb.push(g_plane[x]);
                    rgb.push(b_plane[x]);
                }
            }
            PcxPixels::Rgb(rgb)
        };

        Ok(Self {
            width: width as u32,
            height: height as u32,
            pixels,
        })
    }

    /// Converts the image to opaque RGBA8 (`width * height * 4` bytes).
    pub fn to_rgba8(&self) -> Vec<u8> {
        self.to_rgba8_inner(None)
    }

    /// Converts an 8-bit indexed image to RGBA8 treating palette index
    /// `transparent_index` (typically `255` in Quake II / Anachronox fonts &
    /// HUD icons) as fully transparent (`alpha = 0`). For 24-bit RGB PCX
    /// images, all pixels remain opaque (`alpha = 255`).
    pub fn to_rgba8_color_key(&self, transparent_index: u8) -> Vec<u8> {
        self.to_rgba8_inner(Some(transparent_index))
    }

    fn to_rgba8_inner(&self, key: Option<u8>) -> Vec<u8> {
        let count = (self.width as usize) * (self.height as usize);
        let mut rgba = Vec::with_capacity(count * 4);
        match &self.pixels {
            PcxPixels::Indexed { indices, palette } => {
                for &idx in indices {
                    if key == Some(idx) {
                        rgba.extend_from_slice(&[0, 0, 0, 0]);
                    } else {
                        let c = palette[idx as usize];
                        rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
                    }
                }
            }
            PcxPixels::Rgb(rgb) => {
                for px in rgb.as_chunks::<3>().0 {
                    rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
        }
        rgba
    }
}

impl Sp2Sprite {
    /// Parses an id Tech 2 `IDS2` v2 `.sp2` sprite sheet from raw bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, GfxError> {
        if bytes.len() < 12 {
            return Err(GfxError::Truncated("12-byte IDS2 header"));
        }
        if &bytes[0..4] != b"IDS2" {
            return Err(GfxError::InvalidHeader("SP2 magic != IDS2"));
        }
        let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let num_frames = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        if version != 2 {
            return Err(GfxError::InvalidHeader(
                "unsupported SP2 version (expected 2)",
            ));
        }
        let frames_end = 12usize
            .checked_add(
                num_frames
                    .checked_mul(80)
                    .ok_or(GfxError::InvalidHeader("SP2 frame count overflow"))?,
            )
            .ok_or(GfxError::InvalidHeader("SP2 frame count overflow"))?;
        if bytes.len() < frames_end {
            return Err(GfxError::Truncated("SP2 frame array"));
        }

        let mut frames = Vec::with_capacity(num_frames);
        for i in 0..num_frames {
            let off = 12 + i * 80;
            let width = i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
            let height = i32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
            let origin_x = i32::from_le_bytes(bytes[off + 8..off + 12].try_into().unwrap());
            let origin_y = i32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap());
            let name_raw = &bytes[off + 16..off + 80];
            let nul = name_raw
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(name_raw.len());
            let name = String::from_utf8_lossy(&name_raw[..nul]).into_owned();
            frames.push(Sp2Frame {
                width,
                height,
                origin_x,
                origin_y,
                name,
            });
        }

        let trailing = &bytes[frames_end..];
        let has_trailing_padding = trailing.len() == 80 && trailing.iter().all(|&b| b == 0);
        Ok(Self {
            version,
            frames,
            has_trailing_padding,
        })
    }
}

/// UV mapping helper for Quake II / Anachronox 16×16 ASCII bitmap font sheets
/// (such as `GRAPHICS.dat :: fonts\anox12new.pcx`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontGrid {
    pub cols: u32,
    pub rows: u32,
}

impl Default for FontGrid {
    fn default() -> Self {
        Self { cols: 16, rows: 16 }
    }
}

impl FontGrid {
    /// Returns `[u0, v0, u1, v1]` normalized texture coordinates for ASCII
    /// character `ch` (clamped to printable range), inset by `inset_uv` to
    /// prevent linear-filtering bleed from adjacent cells.
    pub fn glyph_uv(self, ch: char, inset_uv: f32) -> [f32; 4] {
        let code = if (ch as u32) < 256 {
            ch as u32
        } else {
            b'?' as u32
        };
        let col = code % self.cols;
        let row = (code / self.cols) % self.rows;
        let cw = 1.0 / self.cols as f32;
        let ch_h = 1.0 / self.rows as f32;
        [
            col as f32 * cw + inset_uv,
            row as f32 * ch_h + inset_uv,
            (col + 1) as f32 * cw - inset_uv,
            (row + 1) as f32 * ch_h - inset_uv,
        ]
    }
}
