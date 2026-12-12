//! Validates every `.mda` entry in a real `anoxdata/MODELS.dat` parses
//! cleanly.
//!
//! Usage: cargo run --release --example validate -- /path/to/anoxdata/MODELS.dat

use std::env;

use anox_adat::AdatArchive;
use anox_mda::MdaFile;

fn main() {
    let path = env::args()
        .nth(1)
        .expect("usage: validate <path-to-MODELS.dat>");
    let mut archive = AdatArchive::open(&path).expect("open MODELS.dat");

    let names: Vec<String> = archive
        .entries()
        .iter()
        .filter(|e| e.name.to_lowercase().ends_with(".mda"))
        .map(|e| e.name.clone())
        .collect();

    let mut checked = 0u64;
    let mut failed = 0u64;
    let mut blobs = 0u64;
    let mut blob_decode_ok = 0u64;
    let mut blob_decode_failed = 0u64;
    let mut anip_ok = 0u64;
    let mut bone_ok = 0u64;
    let mut mrph_ok = 0u64;
    let mut payload_failed = 0u64;
    for name in &names {
        let data = archive.extract(name).expect("extract entry");
        let text = String::from_utf8_lossy(&data);
        match MdaFile::parse(&text) {
            Ok(mda) => {
                checked += 1;
                for blob in &mda.encoded_blobs {
                    blobs += 1;
                    match blob.decode() {
                        Ok(_) => blob_decode_ok += 1,
                        Err(e) => {
                            blob_decode_failed += 1;
                            println!("  {name}: blob {} FAILED to decode: {e}", blob.marker);
                        }
                    }
                }
                match mda.decode_anip() {
                    Ok(Some(_)) => anip_ok += 1,
                    Ok(None) => {}
                    Err(e) => {
                        payload_failed += 1;
                        println!("  {name}: $ANIP parse FAILED: {e}");
                    }
                }
                match mda.decode_bone() {
                    Ok(Some(b)) => {
                        assert_eq!(b.tag, "HEAD", "{name}: unexpected $BONE tag");
                        bone_ok += 1;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        payload_failed += 1;
                        println!("  {name}: $BONE parse FAILED: {e}");
                    }
                }
                match mda.decode_morph() {
                    Ok(Some(m)) => {
                        assert_eq!(m.tag, "HEAD", "{name}: unexpected $MRPH tag");
                        mrph_ok += 1;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        payload_failed += 1;
                        println!("  {name}: $MRPH parse FAILED: {e}");
                    }
                }
            }
            Err(e) => {
                failed += 1;
                println!("  {name}: FAILED: {e}");
            }
        }
    }

    println!(
        "checked={checked} failed={failed} total_mda_entries={} | \
         encoded_blobs={blobs} decode_ok={blob_decode_ok} decode_failed={blob_decode_failed} | \
         $ANIP={anip_ok} $BONE={bone_ok} $MRPH={mrph_ok} payload_failed={payload_failed}",
        names.len()
    );
    assert_eq!(failed, 0, "every real retail .mda should parse cleanly");
    assert_eq!(
        payload_failed, 0,
        "every production $ANIP/$BONE/$MRPH blob should decode cleanly"
    );
}
