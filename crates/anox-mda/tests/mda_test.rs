use anox_mda::{ArmorError, MdaFile};

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn simple_basemodel_and_headtri() {
    let mda = MdaFile::parse(&fixture("stiletto_dance.mda")).unwrap();
    assert_eq!(mda.basemodel, Some("models/stiletto/stiletto_dance.md2".to_string()));
    assert_eq!(mda.headtri, Some([633, 462, 482]));
    assert!(mda.encoded_blobs.is_empty());
}

#[test]
fn profile_skin_pass_nesting() {
    let mda = MdaFile::parse(&fixture("deadbird2.mda")).unwrap();
    assert_eq!(mda.basemodel, Some("models/cine/deadbird2.md2".to_string()));
    assert!(mda.headtri.is_none());

    let profile = mda.statements.iter().find(|s| s.name == "profile").unwrap();
    let skins: Vec<_> = profile.body.iter().filter(|s| s.name == "skin").collect();
    assert_eq!(skins.len(), 2);

    let pass = skins[0].body.iter().find(|s| s.name == "pass").unwrap();
    let map = pass.body.iter().find(|s| s.name == "map").unwrap();
    assert_eq!(map.args, vec!["textures/commbase/mcdirt1a".to_string()]);
}

#[test]
fn test_marker_blob_header_parses_but_has_an_undecodable_byte() {
    let mda = MdaFile::parse(&fixture("boots.mda")).unwrap();
    assert_eq!(mda.basemodel, Some("models/boots/boots.md2".to_string()));
    // No plaintext profile block for this file - it's entirely inside the blob.
    assert!(!mda.statements.iter().any(|s| s.name == "profile"));

    assert_eq!(mda.encoded_blobs.len(), 1);
    let blob = &mda.encoded_blobs[0];
    assert_eq!(blob.marker, "TEST");
    assert_eq!(blob.field_a, 0x76);
    assert_eq!(blob.encoded_len, 0x78);
    assert_eq!(blob.checksum, 0xCECD3BC2);

    // This specific real file has one character outside the confirmed
    // 64-symbol alphabet (see module docs) - decode() must report that
    // honestly rather than silently producing wrong bytes.
    match blob.decode() {
        Err(ArmorError::InvalidChar { char: '[', .. }) => {}
        other => panic!("expected InvalidChar('['), got {other:?}"),
    }
}

/// The real scheme used by 54/138 files: one or more `$ANIP`/`$BONE`/
/// `$MRPH` blobs. Decoding the `$BONE` blob here and checking bytes
/// 8..16 against this same file's plaintext `headtri` is the key
/// evidence that both the alphabet and the "no compression" hypothesis
/// (see module docs) are correct, not just coincidentally
/// self-consistent.
#[test]
fn bone_blob_decodes_and_cross_checks_against_headtri() {
    let mda = MdaFile::parse(&fixture("newface_boots.mda")).unwrap();
    assert_eq!(mda.headtri, Some([677, 623, 624]));

    assert_eq!(mda.encoded_blobs.len(), 3);
    let markers: Vec<&str> = mda.encoded_blobs.iter().map(|b| b.marker.as_str()).collect();
    assert_eq!(markers, ["ANIP", "BONE", "MRPH"]);

    let bone = mda.encoded_blobs.iter().find(|b| b.marker == "BONE").unwrap();
    let bytes = bone.decode().expect("BONE blob should decode cleanly");
    assert_eq!(bytes.len(), bone.encoded_len as usize);

    let v0 = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let v1 = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    assert_eq!([v0, v1], [677, 623]);
}
