use anox_mda::{ArmorError, MdaFile};

fn fixture(name: &str) -> Option<String> {
    // Fixtures are gitignored retail samples: absent on a fresh clone,
    // in which case callers skip (full-corpus check: examples/validate.rs).
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).ok()
}

#[test]
fn simple_basemodel_and_headtri() {
    let Some(text) = fixture("stiletto_dance.mda") else {
        return;
    };
    let mda = MdaFile::parse(&text).unwrap();
    assert_eq!(
        mda.basemodel,
        Some("models/stiletto/stiletto_dance.md2".to_string())
    );
    assert_eq!(mda.headtri, Some([633, 462, 482]));
    assert!(mda.encoded_blobs.is_empty());
}

#[test]
fn profile_skin_pass_nesting() {
    let Some(text) = fixture("deadbird2.mda") else {
        return;
    };
    let mda = MdaFile::parse(&text).unwrap();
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
    let Some(text) = fixture("boots.mda") else {
        return;
    };
    let mda = MdaFile::parse(&text).unwrap();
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
    let Some(text) = fixture("newface_boots.mda") else {
        return;
    };
    let mda = MdaFile::parse(&text).unwrap();
    assert_eq!(mda.headtri, Some([677, 623, 624]));

    assert_eq!(mda.encoded_blobs.len(), 3);
    let markers: Vec<&str> = mda
        .encoded_blobs
        .iter()
        .map(|b| b.marker.as_str())
        .collect();
    assert_eq!(markers, ["ANIP", "BONE", "MRPH"]);

    let bone = mda
        .encoded_blobs
        .iter()
        .find(|b| b.marker == "BONE")
        .unwrap();
    let bytes = bone.decode().expect("BONE blob should decode cleanly");
    assert_eq!(bytes.len(), bone.encoded_len as usize);

    let v0 = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let v1 = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    assert_eq!([v0, v1], [677, 623]);
}

#[test]
fn decodes_anip_bone_mrph_and_applies_facial_morph() {
    let Some(text) = fixture("newface_boots.mda") else {
        return;
    };
    let mda = MdaFile::parse(&text).unwrap();

    let anip = mda.decode_anip().unwrap().expect("expected $ANIP");
    assert_eq!(anip.sequences.len(), 67);
    assert_eq!(anip.sequences[0].name, "amb");
    assert_eq!(anip.sequences[0].variant, "a");
    assert_eq!(anip.sequences[0].start_frame, 0);
    assert_eq!(anip.sequences[0].frame_count, 30);

    let bone = mda.decode_bone().unwrap().expect("expected $BONE");
    assert_eq!(bone.head_tris, [677, 623, 624]);
    assert_eq!(bone.tag, "HEAD");
    assert_eq!(bone.frames.len(), 935);
    assert_eq!(bone.md2_stamp, anip.md2_stamp);
    let orig = bone.frames[0].origin();
    assert!(
        (orig[2] - 68.5555).abs() < 0.01,
        "expected head origin Z ~68.56, got {orig:?}"
    );

    let morph = mda.decode_morph().unwrap().expect("expected $MRPH");
    assert_eq!(morph.tag, "HEAD");
    assert_eq!(morph.targets.len(), 19);
    assert_eq!(morph.md2_stamp, bone.md2_stamp);
    let mp08 = morph
        .target("mp08")
        .expect("expected mp08 wide-mouth morph");
    assert_eq!(mp08.deltas.len(), 41);

    // Applying mp08 onto frame 0 should displace 41 facial vertices cleanly downward (jaw drop).
    let mut verts = vec![[0.0f32; 3]; 366];
    let touched = mda.apply_morph(0, "mp08", 1.0, &mut verts).unwrap();
    assert_eq!(touched, 41);
    let min_dz = verts.iter().map(|v| v[2]).fold(f32::MAX, f32::min);
    assert!(
        min_dz < -1.0,
        "expected mp08 jaw drop dz < -1.0, got {min_dz}"
    );
}
