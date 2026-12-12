use anox_bsp::BspFile;
use anox_render::{
    bounding_box, build_textured_mesh, camera_view_proj, decode_texture,
    try_render_headless_textured, LoadedTexture,
};
use std::collections::HashMap;

fn zordos_texture_fixtures() -> HashMap<String, LoadedTexture> {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/textures");
    let names = [
        ("BRICKS/RAIL", "bricks_rail.tga"),
        ("bricks/brdgerail3", "bricks_brdgerail3.tga"),
        ("bricks/color14", "bricks_color14.tga"),
        ("bricks/color9", "bricks_color9.tga"),
        ("bricks/empty", "bricks_empty.tga"),
        ("bricks/pipes", "bricks_pipes.tga"),
        ("bricks/windoor", "bricks_windoor.tga"),
        ("bricks/windowplain", "bricks_windowplain.tga"),
        ("bricks/windowshit", "bricks_windowshit.tga"),
        ("bricks/windowshit2", "bricks_windowshit2.tga"),
        ("bricks2/gh-bootyass1a", "bricks2_gh-bootyass1a.tga"),
        ("bricks2/gh-bootycabinet3", "bricks2_gh-bootycabinet3.tga"),
        ("bricks2/gh-bootyceiling", "bricks2_gh-bootyceiling.tga"),
        ("bricks2/gh-bootylite", "bricks2_gh-bootylite.tga"),
        ("bricks2/gh-bootyplain", "bricks2_gh-bootyplain.tga"),
        ("bricks2/oshit6d", "bricks2_oshit6d.tga"),
        ("bricks2/railtex", "bricks2_railtex.tga"),
        ("bricks2/zordofloor", "bricks2_zordofloor.tga"),
        ("bricks2/zordosass", "bricks2_zordosass.tga"),
        ("bricks2/zordosass2", "bricks2_zordosass2.tga"),
        ("bricks2/zordoscompute2", "bricks2_zordoscompute2.tga"),
        ("bricks2/zordoscompute3", "bricks2_zordoscompute3.tga"),
        ("bricks2/zordoscomputer", "bricks2_zordoscomputer.tga"),
        ("bricks2/zordoslite", "bricks2_zordoslite.tga"),
        ("bricks2/zordoslite2", "bricks2_zordoslite2.tga"),
        ("bricks2/zordosplain1", "bricks2_zordosplain1.tga"),
        ("bricks2/zordosplain2", "bricks2_zordosplain2.tga"),
        ("bricks2/zordostrip", "bricks2_zordostrip.tga"),
        ("zordos\\clip", "zordos_clip.tga"),
        ("zordos\\trigger", "zordos_trigger.tga"),
    ];
    let mut out = HashMap::new();
    for (texinfo_name, fixture_file) in names {
        let path = dir.join(fixture_file);
        let bytes = std::fs::read(&path).unwrap();
        let tex = decode_texture(&bytes, image::ImageFormat::Tga).unwrap();
        out.insert(texinfo_name.to_string(), tex);
    }
    out
}

fn main() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../anox-bsp/tests/fixtures/zordos.bsp");
    let raw = std::fs::read(&path).unwrap();
    let bsp = BspFile::parse(&raw).unwrap();
    let (min, max) = bounding_box(&bsp);
    let view_proj = camera_view_proj(min, max, 16.0 / 9.0);

    let textures = zordos_texture_fixtures();
    println!("textures loaded: {}", textures.len());
    let textured_mesh = build_textured_mesh(&bsp, &textures);
    println!(
        "groups: {}, real_tex_groups: {}",
        textured_mesh.groups.len(),
        textured_mesh
            .groups
            .iter()
            .filter(|g| g.texture.is_some())
            .count()
    );
    let img =
        try_render_headless_textured(&textured_mesh, &textures, view_proj, 224, 126, None).unwrap();
    image::save_buffer(
        "/tmp/debug_textured.png",
        &img.rgba,
        img.width,
        img.height,
        image::ColorType::Rgba8,
    )
    .unwrap();
    println!("bg sample: {:?}", img.background_sample());
    println!(
        "non-bg frac: {}",
        img.non_background_fraction(img.background_sample())
    );
}
