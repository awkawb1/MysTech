use anox_atd::AtdFile;

fn fixture(name: &str) -> Option<String> {
    // Fixtures are gitignored retail samples: absent on a fresh clone,
    // in which case callers skip (full-corpus check: examples/validate.rs).
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).ok()
}

#[test]
fn whitenoise_minimal_properties() {
    let Some(text) = fixture("camsheet.atd") else {
        return;
    };
    let atd = AtdFile::parse(&text).unwrap();
    assert_eq!(atd.get("type"), Some("whitenoise"));
    assert_eq!(atd.get("width"), Some("64"));
    assert_eq!(atd.get("height"), Some("64"));
    assert!(atd.sections.is_empty());
}

#[test]
fn interform_mother_father_properties() {
    let Some(text) = fixture("anoxlogo_not.atd") else {
        return;
    };
    let atd = AtdFile::parse(&text).unwrap();
    assert_eq!(atd.get("type"), Some("interform"));
    assert_eq!(
        atd.get("mother"),
        Some("graphics/procedural/AnoxLogoProc1.png")
    );
    assert_eq!(atd.get("father_vx"), Some("0.80"));
    assert!(atd.sections.is_empty());
}

#[test]
fn animation_bitmap_and_frame_sections() {
    let Some(text) = fixture("boots1.atd") else {
        return;
    };
    let atd = AtdFile::parse(&text).unwrap();
    assert_eq!(atd.get("type"), Some("animation"));

    let bitmaps: Vec<_> = atd.sections_named("bitmap").collect();
    assert_eq!(bitmaps.len(), 3);
    assert_eq!(bitmaps[0].get("file"), Some("models/boots/boots1.png"));

    let frames: Vec<_> = atd.sections_named("frame").collect();
    assert_eq!(frames.len(), 6);
    assert_eq!(frames[1].get("bitmap"), Some("1"));
    assert_eq!(frames[1].get("x"), Some("68"));
    assert_eq!(frames[5].get("next"), Some("0"));
}

#[test]
fn accepts_slash_slash_comments() {
    let text =
        "ATD1\n# hash comment\n// frame index 16\ntype = whitenoise\nwidth = 32\nheight = 32\n";
    let atd = AtdFile::parse(text).unwrap();
    assert_eq!(atd.get("type"), Some("whitenoise"));
    assert_eq!(atd.get("width"), Some("32"));
    assert_eq!(atd.get("height"), Some("32"));
}
