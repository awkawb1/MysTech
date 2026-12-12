use std::path::PathBuf;

use anox_apd::{parse_c_int, ApdError, ApdFile, NormalMode, GL_ONE_MINUS_SRC_ALPHA, GL_SRC_ALPHA};

fn fixture(name: &str) -> Option<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(path).ok()
}

#[test]
fn parses_c_style_octal_hex_decimal_integers() {
    assert_eq!(parse_c_int("0x100"), Some(256));
    assert_eq!(parse_c_int("0XFF"), Some(255));
    assert_eq!(parse_c_int("0443"), Some(291));
    assert_eq!(parse_c_int("291"), Some(291));
    assert_eq!(parse_c_int("0"), Some(0));
    assert_eq!(parse_c_int("-42"), Some(-42));
    assert_eq!(parse_c_int("08"), None); // invalid octal digit
}

#[test]
fn parses_all_keys_and_simulates_particles() {
    let src = "\
APD1
# Synthetic test
  generator  : BurstLayer
  genaccel   : 0 : 0 : -20
  genblend   : 0x0302 : 0x0303
  gendepth   : 0 : 0x0203
  genflicker : 10 : 1
  genflowmod : 1
  genfollow  : 1
  genloop    : 1 : 0
  gennorm    : 2
  genrandloop: 100 : 500
  genresist  : 1.5
  genrotate  : 0 : 0 : 90
  gentexture : particles\\burst_03
  genvartime : 0.5
  genvol     : 10 : 10 : 4 : 0
    alpha    : 0    : 0x00000000 : 255
    alpha    : 1000 : 0x00000000 : 0
    color    : 0    : 0x00000000 : 0x00FFFF
    color    : 1000 : 0x00000000 : 0xFF0000
    radius   : 0    : 0x00000000 : 20.0
    radius   : 1000 : 0x00000000 : 4.0
    texture  : 0    : 0x00000000 : 0 : 0 : 1 : 1
    flow     : 0    : 0x00000000 : 20.0
    burst    : 0    : 0x00000000 : 8
    initvel  : 0    : 0x00000000 : 10.0 : 30.0
    angle    : 0    : 0x00000000 : 0.0 : 45.0
";

    let apd = ApdFile::parse(src.as_bytes()).expect("parse synthetic APD1");
    assert_eq!(apd.generators.len(), 1);
    let g = &apd.generators[0];
    assert_eq!(g.name, "BurstLayer");
    assert_eq!(g.blend, Some((GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA)));
    assert!(!g.is_additive());
    assert_eq!(g.normal_mode, NormalMode::Dir);
    assert_eq!(g.texture_archive_path().as_deref(), Some("burst_03.png"));
    assert!((g.sample_alpha(500.0) - 0.5).abs() < 0.01);
    assert!((g.sample_radius(500.0) - 12.0).abs() < 0.01);
    let mid_col = g.sample_color(500.0);
    assert!((mid_col[0] - 0.5).abs() < 0.01 && (mid_col[1] - 0.5).abs() < 0.01);

    let particles = apd.sample_particles([100.0, 200.0, 300.0], 0.5, 12345);
    assert!(
        particles.len() >= 10,
        "expected burst + flow particles, got {}",
        particles.len()
    );
    for p in &particles {
        assert!(!p.additive);
        assert_eq!(p.texture.as_deref(), Some("burst_03.png"));
        assert!(p.position.iter().all(|c| c.is_finite()));
        assert!(p.radius > 0.0);
    }
}

#[test]
fn rejects_missing_magic_and_unknown_keys() {
    assert!(matches!(
        ApdFile::parse(b"NOT_APD\n"),
        Err(ApdError::MissingMagic)
    ));
    assert!(matches!(
        ApdFile::parse(b"APD1\ngenerator : G\nboguskey : 1\n"),
        Err(ApdError::UnknownKey { line: 3, .. })
    ));
}

#[test]
fn optional_retail_fixtures_parse_and_simulate() {
    for name in [
        "fatima_appear.apd",
        "bob_spawn_explosion_purple.apd",
        "agoon_blast.apd",
    ] {
        let Some(bytes) = fixture(name) else {
            continue;
        };
        let apd = ApdFile::parse(&bytes).unwrap_or_else(|e| panic!("failed {name}: {e}"));
        assert!(!apd.generators.is_empty());
        let ps = apd.sample_particles([0.0, 0.0, 0.0], 0.5, 7);
        assert!(
            !ps.is_empty(),
            "{name} should emit live particles at t=0.5s"
        );
    }
}
