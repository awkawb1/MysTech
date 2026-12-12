use std::path::PathBuf;

use anox_gfx::{FontGrid, GfxError, PcxImage, PcxPixels, Sp2Sprite};

fn fixture(name: &str) -> Option<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(path).ok()
}

#[test]
fn decodes_synthetic_8bit_and_24bit_pcx_and_color_key() {
    // 3x2 8-bit indexed PCX with bytes_per_line = 4 (odd width padding) and RLE run.
    let mut raw = vec![0u8; 128];
    raw[0] = 0x0A; // manufacturer
    raw[1] = 5; // version
    raw[2] = 1; // RLE
    raw[3] = 8; // bpp
    raw[8..10].copy_from_slice(&2u16.to_le_bytes()); // x_max = 2 -> width = 3
    raw[10..12].copy_from_slice(&1u16.to_le_bytes()); // y_max = 1 -> height = 2
    raw[65] = 1; // 1 plane
    raw[66..68].copy_from_slice(&4u16.to_le_bytes()); // bytes_per_line = 4
                                                      // Row 0: [1, 1, 255, pad=0] using RLE 0xC2 0x01, 0xC1 0xFF, 0x00
    raw.extend_from_slice(&[0xC2, 1, 0xC1, 255, 0]);
    // Row 1: [2, 2, 2, pad=0] using RLE 0xC3 0x02, 0x00
    raw.extend_from_slice(&[0xC3, 2, 0]);
    raw.push(0x0C);
    let mut pal = vec![0u8; 768];
    pal[3..6].copy_from_slice(&[10, 20, 30]); // idx 1
    pal[6..9].copy_from_slice(&[200, 100, 50]); // idx 2
    pal[255 * 3..255 * 3 + 3].copy_from_slice(&[255, 0, 255]); // idx 255
    raw.extend_from_slice(&pal);

    let img = PcxImage::parse(&raw).expect("parse 8-bit PCX");
    assert_eq!((img.width, img.height), (3, 2));
    assert!(matches!(img.pixels, PcxPixels::Indexed { .. }));

    let opaque = img.to_rgba8();
    assert_eq!(&opaque[0..4], &[10, 20, 30, 255]);
    assert_eq!(&opaque[8..12], &[255, 0, 255, 255]);

    let keyed = img.to_rgba8_color_key(255);
    assert_eq!(&keyed[8..12], &[0, 0, 0, 0]); // idx 255 transparent
    assert_eq!(&keyed[12..16], &[200, 100, 50, 255]);

    // 2x1 24-bit planar RGB PCX.
    let mut raw24 = vec![0u8; 128];
    raw24[0] = 0x0A;
    raw24[1] = 5;
    raw24[2] = 1;
    raw24[3] = 8;
    raw24[8..10].copy_from_slice(&1u16.to_le_bytes()); // width = 2
    raw24[10..12].copy_from_slice(&0u16.to_le_bytes()); // height = 1
    raw24[65] = 3; // 3 planes
    raw24[66..68].copy_from_slice(&2u16.to_le_bytes());
    raw24.extend_from_slice(&[10, 20, 30, 40, 50, 60]); // R=[10,20], G=[30,40], B=[50,60]

    let img24 = PcxImage::parse(&raw24).expect("parse 24-bit PCX");
    assert_eq!(img24.to_rgba8(), vec![10, 30, 50, 255, 20, 40, 60, 255]);
}

#[test]
fn parses_sp2_and_font_grid_uv() {
    let mut raw = Vec::new();
    raw.extend_from_slice(b"IDS2");
    raw.extend_from_slice(&2u32.to_le_bytes());
    raw.extend_from_slice(&1u32.to_le_bytes());
    let mut frame = [0u8; 80];
    frame[0..4].copy_from_slice(&64i32.to_le_bytes());
    frame[4..8].copy_from_slice(&64i32.to_le_bytes());
    frame[16..31].copy_from_slice(b"sprites/ex1.tga");
    raw.extend_from_slice(&frame);
    raw.extend_from_slice(&[0u8; 80]); // retail trailing zero padding

    let sp2 = Sp2Sprite::parse(&raw).expect("parse SP2");
    assert_eq!(sp2.version, 2);
    assert!(sp2.has_trailing_padding);
    assert_eq!(sp2.frames.len(), 1);
    assert_eq!(sp2.frames[0].sprites_archive_name(), "ex1.tga");

    let uv_a = FontGrid::default().glyph_uv('A', 0.0);
    // 'A' = 65 = row 4, col 1 in 16x16 grid
    assert!((uv_a[0] - 1.0 / 16.0).abs() < 1e-5);
    assert!((uv_a[1] - 4.0 / 16.0).abs() < 1e-5);

    assert!(matches!(
        Sp2Sprite::parse(b"NOPE"),
        Err(GfxError::Truncated(_))
    ));
}

#[test]
fn optional_retail_fixtures_parse_cleanly() {
    if let Some(bytes) = fixture("anox12new.pcx") {
        let img = PcxImage::parse(&bytes).expect("parse anox12new.pcx");
        assert_eq!((img.width, img.height), (256, 256));
        assert!(matches!(img.pixels, PcxPixels::Indexed { .. }));
    }
    if let Some(bytes) = fixture("bigfont1.pcx") {
        let img = PcxImage::parse(&bytes).expect("parse bigfont1.pcx (24-bit planar)");
        assert_eq!((img.width, img.height), (291, 206));
        assert!(matches!(img.pixels, PcxPixels::Rgb(_)));
    }
    if let Some(bytes) = fixture("ex1.sp2") {
        let sp2 = Sp2Sprite::parse(&bytes).expect("parse ex1.sp2");
        assert_eq!(sp2.frames.len(), 6);
        assert!(sp2.has_trailing_padding);
    }
}
