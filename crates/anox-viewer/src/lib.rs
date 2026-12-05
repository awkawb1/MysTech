//! wgpu-based renderer for Anachronox BSP map geometry.
//!
//! Scope for this milestone: static level geometry with real textures
//! sampled from `TEXTURES.dat`, flat per-vertex lighting baked from a
//! fixed directional light. No entities, `.md2`/`.ctc` models, animation,
//! or lightmaps yet. The original untextured path ([`build_mesh`] /
//! [`render_headless`]) is kept working unchanged as a fallback/comparison
//! mode; the textured path is new, separate types/functions
//! ([`build_textured_mesh`] / [`render_headless_textured`]).
//!
//! # Texture name resolution
//!
//! A BSP `texinfo` entry's `texture` field (e.g. `"bricks2/zordoslite"`,
//! `"BRICKS/RAIL"` — forward slashes, mixed case, no extension) is mapped
//! to a real `TEXTURES.dat` entry by [`resolve_texture_name`]: replace `/`
//! with `\`, lowercase, then try appending `.tga`, `.png`, `.bmp` in that
//! order (matching the real corpus's extension distribution: 3653/3972
//! `TEXTURES.dat` entries are `.tga`, 249 `.png`, 16 `.bmp`). Verified
//! against all 98 real maps: 4933 of 4987 unique `(texture, flags)` pairs
//! (98.9%) resolve this way, including special non-visual marker names
//! like `zordos\clip`/`zordos\trigger` (every map has a `<mapname>/clip`
//! and/or `<mapname>/trigger` texture file — no special-casing needed,
//! the general resolution rule already covers them). `texinfo.flags` does
//! **not** reliably distinguish resolvable from unresolvable names (both
//! groups contain `flags == 0` and `flags == 1` members in the real data)
//! so it's not used as a skip signal. The ~1% that don't resolve (e.g.
//! `BASEANOX/iform1`, `levant/proc_lava`, `NAUDE/proc1`) are legitimately
//! absent as static images — `TEXTURES.dat` instead holds loose
//! component files for these under extra path segments (e.g.
//! `levant\proc_lava\iform1.png`, `levant\proc_lava\iform2.png`,
//! `levant\proc_lava\testpalette.png`), consistent with Anachronox's
//! `.atd` procedural/animated-texture system (see `anox-atd`'s `type =
//! interform` definitions) generating these at runtime rather than
//! shipping one static image — out of scope here. Faces referencing an
//! unresolved name fall back to flat lighting with no texture rather than
//! being dropped, so there are no visible holes in the geometry.

use std::collections::HashMap;

use anox_adat::AdatArchive;
use anox_bsp::BspFile;
use anox_md2::Md2Model;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
}

impl Vertex {
    const ATTRIBS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

const LIGHT_DIR: Vec3 = Vec3::new(0.4, -0.6, 0.7);
const BASE_COLOR: Vec3 = Vec3::new(0.75, 0.75, 0.72);
const AMBIENT: f32 = 0.25;

/// Triangulates every face in the BSP's `FACES` lump into a flat,
/// per-vertex-lit mesh. Each face's vertex loop is walked via its
/// `SURFEDGES` run (signed edge indices - positive means
/// `edges[i].v[0]`, negative means `edges[-i].v[1]`, the standard
/// Quake-family convention), then fan-triangulated.
pub fn build_mesh(bsp: &BspFile) -> Mesh {
    let light_dir = LIGHT_DIR.normalize();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    for face in &bsp.faces {
        let plane = &bsp.planes[face.plane_num as usize];
        let mut normal = Vec3::new(plane.normal.x, plane.normal.y, plane.normal.z);
        if face.side != 0 {
            normal = -normal;
        }

        let n = face.num_edges as usize;
        if n < 3 {
            continue;
        }

        let mut loop_positions = Vec::with_capacity(n);
        for i in 0..n {
            let se = bsp.surf_edges[face.first_edge as usize + i];
            let vi = if se >= 0 { bsp.edges[se as usize].v[0] } else { bsp.edges[(-se) as usize].v[1] };
            let v = bsp.vertices[vi as usize];
            loop_positions.push(Vec3::new(v.x, v.y, v.z));
        }

        let intensity = (AMBIENT + (1.0 - AMBIENT) * normal.dot(light_dir).max(0.0)).min(1.0);
        let color = (BASE_COLOR * intensity).to_array();

        let base_index = vertices.len() as u32;
        for p in &loop_positions {
            vertices.push(Vertex { position: p.to_array(), color });
        }
        for i in 1..n - 1 {
            indices.push(base_index);
            indices.push(base_index + i as u32);
            indices.push(base_index + i as u32 + 1);
        }
    }

    Mesh { vertices, indices }
}

/// A decoded RGBA8 texture image, ready for GPU upload.
#[derive(Debug, Clone)]
pub struct LoadedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes raw image bytes (as extracted verbatim from `TEXTURES.dat`)
/// into RGBA8. `format` must be given explicitly rather than sniffed from
/// content: classic TGA (the dominant format in this corpus, 3653/3972
/// real `TEXTURES.dat` entries) has no header magic number at all, only
/// an optional footer signature, so `image`'s format auto-detection
/// cannot identify it from a byte prefix the way it can PNG/BMP.
pub fn decode_texture(bytes: &[u8], format: image::ImageFormat) -> Result<LoadedTexture, String> {
    let img = image::load_from_memory_with_format(bytes, format).map_err(|e| e.to_string())?.to_rgba8();
    let (width, height) = img.dimensions();
    Ok(LoadedTexture { width, height, rgba: img.into_raw() })
}

/// Maps a resolved `TEXTURES.dat` entry name's extension to the
/// `image::ImageFormat` needed to decode it (see [`decode_texture`]).
fn image_format_for(resolved_name: &str) -> Option<image::ImageFormat> {
    match resolved_name.rsplit('.').next()?.to_lowercase().as_str() {
        "tga" => Some(image::ImageFormat::Tga),
        "png" => Some(image::ImageFormat::Png),
        "bmp" => Some(image::ImageFormat::Bmp),
        _ => None,
    }
}

/// A 1x1 opaque white texture, used as a placeholder for untextured draw
/// groups so they show their baked lighting unmodulated.
fn white_placeholder() -> LoadedTexture {
    LoadedTexture { width: 1, height: 1, rgba: vec![255, 255, 255, 255] }
}

/// Uploads a decoded [`LoadedTexture`] to the GPU and builds its bind
/// group, matching `texture_bgl`'s layout (binding 0: texture view,
/// binding 1: sampler). Shared by every texture upload in this crate -
/// map wall textures and model skins alike.
fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &LoadedTexture,
    texture_bgl: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let (w, h) = (tex.width, tex.height);
    let gpu_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture { texture: &gpu_texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &tex.rgba,
        wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    let view = gpu_texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("texture bg"),
        layout: texture_bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

/// Builds a case-insensitive `TEXTURES.dat` entry-name lookup: lowercased
/// name -> canonical (on-disk) name.
pub fn texture_lookup<'a>(entry_names: impl Iterator<Item = &'a str>) -> HashMap<String, String> {
    entry_names.map(|n| (n.to_lowercase(), n.to_string())).collect()
}

/// Resolves a BSP `texinfo.texture` name to the real `TEXTURES.dat` entry
/// name, if one exists. See the module docs for the confirmed rule.
pub fn resolve_texture_name(texinfo_name: &str, lookup: &HashMap<String, String>) -> Option<String> {
    let key = texinfo_name.replace('/', "\\").to_lowercase();
    ["tga", "png", "bmp"].iter().find_map(|ext| lookup.get(&format!("{key}.{ext}")).cloned())
}

/// Loads and decodes every real texture referenced by `bsp`'s `texinfo`
/// lump out of a live `TEXTURES.dat` archive, keyed by the exact
/// `texinfo.texture` string (not the resolved file name) so
/// [`build_textured_mesh`] can look textures up directly. Names that
/// don't resolve (see module docs - procedural/animated textures, out of
/// scope) or fail to decode are silently omitted; callers should treat an
/// absent key as "no texture, fall back to flat lighting only".
pub fn load_textures_for_bsp(bsp: &BspFile, archive: &mut AdatArchive) -> HashMap<String, LoadedTexture> {
    let lookup = texture_lookup(archive.entries().iter().map(|e| e.name.as_str()));

    let mut unique_names: Vec<&str> = bsp.texinfo.iter().map(|t| t.texture.as_str()).collect();
    unique_names.sort_unstable();
    unique_names.dedup();

    let mut out = HashMap::new();
    for name in unique_names {
        let Some(resolved) = resolve_texture_name(name, &lookup) else { continue };
        let Some(format) = image_format_for(&resolved) else { continue };
        let Ok(bytes) = archive.extract(&resolved) else { continue };
        let Ok(tex) = decode_texture(&bytes, format) else { continue };
        out.insert(name.to_string(), tex);
    }
    out
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct TexturedVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub lighting: f32,
}

impl TexturedVertex {
    const ATTRIBS: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TexturedVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

/// One contiguous run of `indices` sharing a single texture (or no
/// texture - `None` - for faces whose name didn't resolve/decode).
pub struct DrawGroup {
    pub texture: Option<String>,
    pub index_start: u32,
    pub index_count: u32,
}

pub struct TexturedMesh {
    pub vertices: Vec<TexturedVertex>,
    pub indices: Vec<u32>,
    pub groups: Vec<DrawGroup>,
}

/// Builds a textured, per-vertex-lit mesh from the BSP's `FACES` lump,
/// grouped into per-texture draw batches. UVs follow the standard
/// Quake-family formula: `s = dot(pos, vecs[0].xyz) + vecs[0].w`, `t =
/// dot(pos, vecs[1].xyz) + vecs[1].w`, each then divided by the actual
/// decoded texture's pixel width/height to normalize into `[0,1]`-ish
/// space (values legitimately exceed that range for tiled textures - the
/// sampler must use repeat addressing, not clamping). Faces whose texture
/// isn't present in `textures` get `uv = [0, 0]` against an implicit 1x1
/// white placeholder (see [`render_headless_textured`]) so only the
/// baked lighting shows.
pub fn build_textured_mesh(bsp: &BspFile, textures: &HashMap<String, LoadedTexture>) -> TexturedMesh {
    let light_dir = LIGHT_DIR.normalize();
    let mut vertices = Vec::new();
    let mut group_order: Vec<Option<String>> = Vec::new();
    let mut group_indices: HashMap<Option<String>, Vec<u32>> = HashMap::new();

    for face in &bsp.faces {
        let plane = &bsp.planes[face.plane_num as usize];
        let mut normal = Vec3::new(plane.normal.x, plane.normal.y, plane.normal.z);
        if face.side != 0 {
            normal = -normal;
        }

        let n = face.num_edges as usize;
        if n < 3 {
            continue;
        }

        let texinfo = &bsp.texinfo[face.texinfo as usize];
        let resolved_tex = textures.get(&texinfo.texture);
        let key: Option<String> = resolved_tex.map(|_| texinfo.texture.clone());
        let (tex_w, tex_h) = resolved_tex.map(|t| (t.width as f32, t.height as f32)).unwrap_or((1.0, 1.0));

        let mut loop_positions = Vec::with_capacity(n);
        for i in 0..n {
            let se = bsp.surf_edges[face.first_edge as usize + i];
            let vi = if se >= 0 { bsp.edges[se as usize].v[0] } else { bsp.edges[(-se) as usize].v[1] };
            let v = bsp.vertices[vi as usize];
            loop_positions.push(Vec3::new(v.x, v.y, v.z));
        }

        let intensity = (AMBIENT + (1.0 - AMBIENT) * normal.dot(light_dir).max(0.0)).min(1.0);

        let base_index = vertices.len() as u32;
        for p in &loop_positions {
            let (s, t) = if resolved_tex.is_some() {
                let vecs = texinfo.vecs;
                let s = p.x * vecs[0][0] + p.y * vecs[0][1] + p.z * vecs[0][2] + vecs[0][3];
                let t = p.x * vecs[1][0] + p.y * vecs[1][1] + p.z * vecs[1][2] + vecs[1][3];
                (s / tex_w, t / tex_h)
            } else {
                (0.0, 0.0)
            };
            vertices.push(TexturedVertex { position: p.to_array(), uv: [s, t], lighting: intensity });
        }

        let idx_vec = group_indices.entry(key.clone()).or_insert_with(|| {
            group_order.push(key.clone());
            Vec::new()
        });
        for i in 1..n - 1 {
            idx_vec.push(base_index);
            idx_vec.push(base_index + i as u32);
            idx_vec.push(base_index + i as u32 + 1);
        }
    }

    let mut indices = Vec::new();
    let mut groups = Vec::new();
    for key in group_order {
        let idxs = &group_indices[&key];
        let start = indices.len() as u32;
        indices.extend_from_slice(idxs);
        groups.push(DrawGroup { texture: key, index_start: start, index_count: idxs.len() as u32 });
    }

    TexturedMesh { vertices, indices, groups }
}

/// Resolves a `.md2` model's skin reference (e.g. `"healthbox.bmp"`,
/// `"Generator.bmp"`) to the real sibling file sitting next to the model
/// inside the SAME `MODELS.dat` archive entry directory (NOT the
/// `TEXTURES.dat` lookup used for map wall textures - confirmed different
/// by hand: `objects\health_box.md2`'s stored skin name is
/// `"healthbox.bmp"`, but the only matching file on disk is
/// `objects\healthbox.tga` - different extension, and the directory isn't
/// part of the stored skin string at all). The real rule, verified
/// against `health_box`/`generator`/`avalanche`/`biggun_gun.md2` (the
/// latter has two skins, both confirmed): take the model entry's own
/// directory, the skin string's base filename with its extension
/// stripped, and try real extensions in the same priority order as the
/// map-texture rule (`.tga`/`.png`/`.bmp`), case-insensitively.
pub fn resolve_md2_skin_name(model_entry_name: &str, skin: &str, lookup: &HashMap<String, String>) -> Option<String> {
    let dir = &model_entry_name[..model_entry_name.rfind('\\').unwrap_or(0)];
    let base = skin.rsplit(['/', '\\']).next().unwrap_or(skin);
    let base_noext = base.rsplit_once('.').map(|(b, _)| b).unwrap_or(base);
    let key_prefix = format!("{dir}\\{base_noext}").to_lowercase();
    ["tga", "png", "bmp"].iter().find_map(|ext| lookup.get(&format!("{key_prefix}.{ext}")).cloned())
}

/// Loads and decodes a `.md2` model's first skin out of a live
/// `MODELS.dat` archive, using [`resolve_md2_skin_name`]. Returns `None`
/// if there's no skin, it doesn't resolve, or it fails to decode.
pub fn load_md2_skin(model_entry_name: &str, model: &Md2Model, archive: &mut AdatArchive) -> Option<LoadedTexture> {
    let skin = model.skins.first()?;
    let lookup = texture_lookup(archive.entries().iter().map(|e| e.name.as_str()));
    let resolved = resolve_md2_skin_name(model_entry_name, skin, &lookup)?;
    let format = image_format_for(&resolved)?;
    let bytes = archive.extract(&resolved).ok()?;
    decode_texture(&bytes, format).ok()
}

/// A `.md2` model's single-frame mesh, ready to render with the same
/// pipeline/vertex layout as [`TexturedMesh`] (reuses [`TexturedVertex`]).
/// Unlike the BSP mesh, there's only ever one texture, so no [`DrawGroup`]
/// subdivision is needed - just one vertex/index buffer pair.
pub struct ModelMesh {
    pub vertices: Vec<TexturedVertex>,
    pub indices: Vec<u32>,
}

/// Builds a flat-shaded mesh from one frame of a `.md2` model. Each
/// triangle gets its own 3 vertices (not shared across triangles) so a
/// per-triangle face normal (from the cross product of its two edges,
/// since `.md2` - unlike the BSP's `PLANES` lump - has no separate plane
/// data to read a normal from) can be baked per-vertex the same way
/// [`build_mesh`]/[`build_textured_mesh`] bake lighting from the BSP's
/// plane normals. UVs come from `texcoords`, stored in texel units in the
/// real format - divided by `skinwidth`/`skinheight` to normalize.
pub fn build_model_mesh(model: &Md2Model, frame_index: usize) -> ModelMesh {
    let light_dir = LIGHT_DIR.normalize();
    let frame = &model.frames[frame_index];
    let (skinw, skinh) = (model.header.skinwidth as f32, model.header.skinheight as f32);

    let mut vertices = Vec::with_capacity(model.triangles.len() * 3);
    let mut indices = Vec::with_capacity(model.triangles.len() * 3);

    for tri in &model.triangles {
        let positions: [Vec3; 3] =
            std::array::from_fn(|i| Vec3::from(frame.vertices[tri.vertex_indices[i] as usize].position));
        let normal = (positions[1] - positions[0]).cross(positions[2] - positions[0]).normalize_or_zero();
        let intensity = (AMBIENT + (1.0 - AMBIENT) * normal.dot(light_dir).max(0.0)).min(1.0);

        for (i, position) in positions.iter().enumerate() {
            let tc = model.texcoords[tri.st_indices[i] as usize];
            let uv = [tc.s as f32 / skinw, tc.t as f32 / skinh];
            indices.push(vertices.len() as u32);
            vertices.push(TexturedVertex { position: position.to_array(), uv, lighting: intensity });
        }
    }

    ModelMesh { vertices, indices }
}

/// The world-space bounding box of the BSP's worldspawn model
/// (`models[0]`, per the `IBSP` convention - the first model always covers
/// the whole static level geometry).
pub fn bounding_box(bsp: &BspFile) -> (Vec3, Vec3) {
    let model = &bsp.models[0];
    (Vec3::new(model.mins.x, model.mins.y, model.mins.z), Vec3::new(model.maxs.x, model.maxs.y, model.maxs.z))
}

/// Builds a view-projection matrix for a camera placed outside the given
/// bounding box, looking at its center along a fixed diagonal. Quake-family
/// coordinates are Z-up.
pub fn camera_view_proj(min: Vec3, max: Vec3, aspect: f32) -> Mat4 {
    let center = (min + max) * 0.5;
    let size = (max - min).length().max(1.0);
    let dir = Vec3::new(1.0, 1.0, 0.6).normalize();
    let eye = center + dir * size * 1.5;
    let view = Mat4::look_at_rh(eye, center, Vec3::Z);
    let znear = (size * 0.01).max(0.1);
    let zfar = size * 4.0;
    let proj = Mat4::perspective_rh(60f32.to_radians(), aspect, znear, zfar);
    proj * view
}

/// Translates a model so its own lowest point (minimum local Z across its
/// mesh) sits exactly at `origin`'s height, rather than placing its raw
/// mesh pivot there directly.
///
/// This matters because an entity's `"origin"` in the ENTITIES lump is a
/// floor-contact point (confirmed on `zordos.bsp`'s `info_player_start`),
/// but an `.md2`'s own local vertex coordinates are **not** guaranteed to
/// treat local `(0,0,0)` as "resting on the floor" — e.g. `objects\
/// health_box.md2`'s first frame has local Z entirely in `-33.5..-25.3`,
/// i.e. its mesh pivot sits *above* the box, not at its base. Placing it
/// with a bare `Mat4::from_translation(origin)` puts the entire box
/// underground, invisible behind the floor's depth buffer - confirmed by
/// rendering both ways and comparing (the un-adjusted placement produced a
/// scene pixel-identical to one with no model at all; this adjustment is
/// what first made it visible).
pub fn place_on_floor(model_mesh: &ModelMesh, origin: Vec3) -> Mat4 {
    let mut min_z = f32::MAX;
    for v in &model_mesh.vertices {
        min_z = min_z.min(v.position[2]);
    }
    Mat4::from_translation(origin - Vec3::new(0.0, 0.0, min_z))
}

/// Searches for a point near `target` that's genuinely open space (not
/// embedded in solid BSP geometry), suitable as a camera eye position for
/// viewing something placed at `target` from a short distance away.
///
/// A naive fixed offset (e.g. `target + Vec3::new(60.0, 60.0, 150.0)`) can
/// easily land *inside* nearby wall/ceiling brushes depending on the local
/// room shape - confirmed in practice: that exact offset, tried first,
/// produced a camera embedded in a wall (a screen-filling blurry close-up
/// of a single texture, not a room view). This instead walks the BSP tree
/// via [`anox_bsp::BspFile::leaf_at`] to check both the candidate eye
/// point and a few points sampled along the line back to `target` are in
/// non-solid leaves, trying several directions/distances and returning the
/// first one that clears both checks. Returns `None` if nothing in the
/// tried candidate set works (e.g. `target` is in a very cramped space) -
/// callers should fall back to a less reliable fixed offset in that case.
///
/// `min_distance` biases the search toward candidates at least that far
/// from `target` before falling back to closer ones - callers framing a
/// larger object should pass a larger minimum (e.g. proportional to the
/// object's own bounding-box diagonal), or the nearest open spot found
/// may end up uncomfortably close to (or inside) a big object. Confirmed
/// in practice: the same vantage point that nicely frames a small prop
/// put the camera almost inside a much larger one.
pub fn find_vantage(bsp: &BspFile, target: Vec3, min_distance: f32) -> Option<Vec3> {
    let to_bspvec = |v: Vec3| anox_bsp::Vec3 { x: v.x, y: v.y, z: v.z };
    let is_open = |p: Vec3| bsp.leaf_at(to_bspvec(p)).contents & anox_bsp::CONTENTS_SOLID == 0;

    if !is_open(target) {
        return None;
    }

    const DIRS: [(f32, f32, f32); 10] = [
        (1.0, 0.0, 0.3),
        (-1.0, 0.0, 0.3),
        (0.0, 1.0, 0.3),
        (0.0, -1.0, 0.3),
        (1.0, 1.0, 0.3),
        (1.0, -1.0, 0.3),
        (-1.0, 1.0, 0.3),
        (-1.0, -1.0, 0.3),
        (0.0, 0.0, 1.0),
        (0.0, 0.0, -1.0),
    ];
    const DISTANCES: [f32; 6] = [24.0, 32.0, 48.0, 64.0, 96.0, 128.0];

    let try_candidates = |dists: &[f32]| -> Option<Vec3> {
        for (dx, dy, dz) in DIRS {
            let dir = Vec3::new(dx, dy, dz).normalize();
            for &dist in dists {
                let eye = target + dir * dist;
                if !is_open(eye) {
                    continue;
                }
                let path_clear = [0.25, 0.5, 0.75].iter().all(|&t| is_open(eye.lerp(target, t)));
                if path_clear {
                    return Some(eye);
                }
            }
        }
        None
    };

    // Exhaust every direction at acceptable (>= min_distance) distances
    // first, and only fall back to closer ones if nothing anywhere clears
    // both checks - distance preference must win over direction order, or
    // the closest open spot in the *first* direction tried wins regardless
    // of how close it is (confirmed in practice: an earlier per-direction
    // version did exactly that, undermining the whole size-based bias).
    let (far_enough, too_close): (Vec<f32>, Vec<f32>) = DISTANCES.iter().partition(|&&d| d >= min_distance);
    try_candidates(&far_enough).or_else(|| try_candidates(&too_close))
}

/// An RGBA8 frame read back from the GPU.
pub struct RenderedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl RenderedImage {
    /// The actual stored byte value of the clear color, read back from the
    /// top-left corner pixel. Not hardcoded: `wgpu::Color`'s clear value is
    /// specified in linear space, and `Rgba8UnormSrgb`'s store path applies
    /// an sRGB gamma encode before the bytes land in the texture, so the
    /// on-disk byte value isn't a naive `×255` of the `wgpu::Color` fields.
    /// Sampling the actual background pixel sidesteps needing to replicate
    /// that curve by hand. Assumes the top-left corner is never covered by
    /// geometry, true for this crate's outside-looking-in camera framing.
    pub fn background_sample(&self) -> [u8; 4] {
        self.rgba[0..4].try_into().unwrap()
    }

    /// Fraction of pixels whose RGBA value differs from `bg` - a cheap
    /// "did anything actually get rasterized" check.
    pub fn non_background_fraction(&self, bg: [u8; 4]) -> f32 {
        let total = self.rgba.len() / 4;
        if total == 0 {
            return 0.0;
        }
        let diff = self.rgba.chunks_exact(4).filter(|px| *px != bg).count();
        diff as f32 / total as f32
    }
}

const SHADER_SRC: &str = include_str!("shader.wgsl");
pub const BACKGROUND: wgpu::Color = wgpu::Color { r: 0.05, g: 0.05, b: 0.2, a: 1.0 };

/// Renders `mesh` with `view_proj` into an off-screen `width`x`height`
/// RGBA8 target using a headless (windowless) wgpu device, and reads the
/// result back to the CPU. Panics if no usable wgpu adapter/device can be
/// created - use [`try_render_headless`] to handle that case instead (e.g.
/// in a test that should skip rather than fail on a GPU-less/misconfigured
/// machine).
pub fn render_headless(mesh: &Mesh, view_proj: Mat4, width: u32, height: u32) -> RenderedImage {
    try_render_headless(mesh, view_proj, width, height).expect("headless wgpu render failed")
}

/// Same as [`render_headless`], but returns an error message instead of
/// panicking if no usable wgpu adapter/device is found.
pub fn try_render_headless(mesh: &Mesh, view_proj: Mat4, width: u32, height: u32) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_async(mesh, view_proj, width, height))
}

/// Requests a headless (windowless) high-performance wgpu adapter +
/// device, shared by both the flat and textured render paths.
async fn create_headless_device() -> Result<(wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::default();
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .await
        .ok_or("no suitable wgpu adapter found")?;

    adapter.request_device(&wgpu::DeviceDescriptor::default(), None).await.map_err(|e| format!("failed to create wgpu device: {e}"))
}

/// Allocates the off-screen color (`Rgba8UnormSrgb`) + depth
/// (`Depth32Float`) render targets shared by both render paths.
fn create_offscreen_targets(device: &wgpu::Device, width: u32, height: u32) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureView) {
    let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let color_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("color target"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: color_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());

    let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

    (color_texture, color_view, depth_view)
}

/// Copies `color_texture` back to the CPU as tightly-packed RGBA8 rows,
/// stripping wgpu's required `COPY_BYTES_PER_ROW_ALIGNMENT` (256-byte)
/// row padding. Submits `encoder`'s recorded commands as part of this call.
async fn read_back_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: wgpu::CommandEncoder,
    color_texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    let mut encoder = encoder;
    let bytes_per_pixel = 4u32;
    let unpadded_bytes_per_row = width * bytes_per_pixel;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;

    let output_buffer_size = (padded_bytes_per_row * height) as wgpu::BufferAddress;
    let output_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("output"),
        size: output_buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    encoder.copy_texture_to_buffer(
        wgpu::ImageCopyTexture { texture: color_texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::ImageCopyBuffer {
            buffer: &output_buffer,
            layout: wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(padded_bytes_per_row), rows_per_image: Some(height) },
        },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );

    queue.submit(Some(encoder.finish()));

    let buffer_slice = output_buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
        tx.send(result).unwrap();
    });
    device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|e| format!("map_async callback channel closed: {e}"))?
        .map_err(|e| format!("failed to map output buffer: {e}"))?;

    let data = buffer_slice.get_mapped_range();
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height {
        let start = (row * padded_bytes_per_row) as usize;
        let end = start + unpadded_bytes_per_row as usize;
        rgba.extend_from_slice(&data[start..end]);
    }
    drop(data);
    output_buffer.unmap();

    Ok(RenderedImage { width, height, rgba })
}

async fn render_headless_async(mesh: &Mesh, view_proj: Mat4, width: u32, height: u32) -> Result<RenderedImage, String> {
    let (device, queue) = create_headless_device().await?;
    let (color_texture, color_view, depth_view) = create_offscreen_targets(&device, width, height);
    let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;

    use wgpu::util::DeviceExt;
    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("vertices"),
        contents: bytemuck::cast_slice(&mesh.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("indices"),
        contents: bytemuck::cast_slice(&mesh.indices),
        usage: wgpu::BufferUsages::INDEX,
    });

    let uniform_data = view_proj.to_cols_array_2d();
    let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("uniforms"),
        contents: bytemuck::cast_slice(&[uniform_data]),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bgl"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        }],
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bg"),
        layout: &bind_group_layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform_buffer.as_entire_binding() }],
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("shader"),
        source: wgpu::ShaderSource::Wgsl(SHADER_SRC.into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("pipeline layout"),
        bind_group_layouts: &[&bind_group_layout],
        push_constant_ranges: &[],
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &shader, entry_point: "vs_main", buffers: &[Vertex::layout()] },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState { format: color_format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            // No culling for v1: many BSP faces only have a correctly
            // oriented front side relative to interior viewpoints, and
            // this milestone's camera sits outside the level looking in -
            // culling would risk an empty-looking frame for reasons
            // unrelated to whether the geometry itself is correct.
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(BACKGROUND), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.set_vertex_buffer(0, vertex_buffer.slice(..));
        pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
    }

    read_back_rgba(&device, &queue, encoder, &color_texture, width, height).await
}

/// Same as [`render_headless_textured`], but returns an error message
/// instead of panicking if no usable wgpu adapter/device is found.
pub fn try_render_headless_textured(
    mesh: &TexturedMesh,
    textures: &HashMap<String, LoadedTexture>,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_textured_async(mesh, textures, view_proj, width, height))
}

/// Renders a [`TexturedMesh`] (see [`build_textured_mesh`]) into an
/// off-screen RGBA8 target, sampling each [`DrawGroup`]'s real texture
/// (or an implicit 1x1 white placeholder for untextured groups) and
/// modulating by the mesh's baked per-vertex lighting. Panics if no
/// usable wgpu adapter/device can be created - use
/// [`try_render_headless_textured`] to handle that case instead.
pub fn render_headless_textured(
    mesh: &TexturedMesh,
    textures: &HashMap<String, LoadedTexture>,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> RenderedImage {
    try_render_headless_textured(mesh, textures, view_proj, width, height).expect("headless textured wgpu render failed")
}

const TEXTURED_SHADER_SRC: &str = include_str!("textured_shader.wgsl");

/// The bind group layouts, sampler, and pipeline shared by every textured
/// draw in this crate (map geometry and `.md2` models alike - both use
/// [`TexturedVertex`] and the same shader). Building this once and
/// issuing multiple draw calls (each with its own uniform/texture bind
/// groups) is what lets [`render_headless_scene_async`] draw a map and a
/// model into the same pass.
struct TexturedPipeline {
    uniform_bgl: wgpu::BindGroupLayout,
    texture_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
}

fn build_textured_pipeline(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> TexturedPipeline {
    let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("uniform bgl"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        }],
    });

    let texture_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("texture bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("texture sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("textured shader"),
        source: wgpu::ShaderSource::Wgsl(TEXTURED_SHADER_SRC.into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("textured pipeline layout"),
        bind_group_layouts: &[&uniform_bgl, &texture_bgl],
        push_constant_ranges: &[],
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("textured pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &shader, entry_point: "vs_main", buffers: &[TexturedVertex::layout()] },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState { format: color_format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    TexturedPipeline { uniform_bgl, texture_bgl, sampler, pipeline }
}

fn make_uniform_bind_group(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, mvp: Mat4) -> (wgpu::Buffer, wgpu::BindGroup) {
    use wgpu::util::DeviceExt;
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("uniforms"),
        contents: bytemuck::cast_slice(&[mvp.to_cols_array_2d()]),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("uniform bg"),
        layout: bgl,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
    });
    (buffer, bind_group)
}

async fn render_headless_textured_async(
    mesh: &TexturedMesh,
    textures: &HashMap<String, LoadedTexture>,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    let (device, queue) = create_headless_device().await?;
    let (color_texture, color_view, depth_view) = create_offscreen_targets(&device, width, height);
    let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;

    use wgpu::util::DeviceExt;
    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("textured vertices"),
        contents: bytemuck::cast_slice(&mesh.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("textured indices"),
        contents: bytemuck::cast_slice(&mesh.indices),
        usage: wgpu::BufferUsages::INDEX,
    });

    let tp = build_textured_pipeline(&device, color_format);
    let (_uniform_buffer, uniform_bind_group) = make_uniform_bind_group(&device, &tp.uniform_bgl, view_proj);

    // Upload each uniquely-referenced texture once (keyed the same way as
    // `DrawGroup::texture`: `None` maps to a shared 1x1 white placeholder,
    // so untextured groups just show their baked lighting unmodulated).
    let mut bind_groups: HashMap<Option<String>, wgpu::BindGroup> = HashMap::new();
    for group in &mesh.groups {
        if bind_groups.contains_key(&group.texture) {
            continue;
        }
        let bind_group = match &group.texture {
            Some(name) => upload_texture(&device, &queue, &textures[name], &tp.texture_bgl, &tp.sampler),
            None => upload_texture(&device, &queue, &white_placeholder(), &tp.texture_bgl, &tp.sampler),
        };
        bind_groups.insert(group.texture.clone(), bind_group);
    }
    eprintln!("DEBUG: mesh.groups.len()={} bind_groups.len()={} mesh.vertices.len()={} mesh.indices.len()={}", mesh.groups.len(), bind_groups.len(), mesh.vertices.len(), mesh.indices.len());

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("textured main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(BACKGROUND), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&tp.pipeline);
        pass.set_bind_group(0, &uniform_bind_group, &[]);
        pass.set_vertex_buffer(0, vertex_buffer.slice(..));
        pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        for group in &mesh.groups {
            pass.set_bind_group(1, &bind_groups[&group.texture], &[]);
            pass.draw_indexed(group.index_start..group.index_start + group.index_count, 0, 0..1);
        }
    }

    read_back_rgba(&device, &queue, encoder, &color_texture, width, height).await
}

/// Same as [`render_headless_scene`], but returns an error message
/// instead of panicking if no usable wgpu adapter/device is found.
#[allow(clippy::too_many_arguments)]
pub fn try_render_headless_scene(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    model_mesh: &ModelMesh,
    model_texture: &LoadedTexture,
    model_transform: Mat4,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    pollster::block_on(render_headless_scene_async(
        map_mesh,
        map_textures,
        model_mesh,
        model_texture,
        model_transform,
        view_proj,
        width,
        height,
    ))
}

/// Renders the BSP map (see [`build_textured_mesh`]) and one `.md2` model
/// instance (see [`build_model_mesh`]) into the SAME off-screen frame:
/// the map uses `view_proj` directly (it's already in world space), the
/// model uses `view_proj * model_transform` (so e.g. a translation to an
/// entity's `origin` places it correctly) - both drawn with the same
/// [`TexturedPipeline`], just different uniform/texture bind groups, in
/// one render pass. Panics if no usable wgpu adapter/device can be
/// created - use [`try_render_headless_scene`] to handle that case
/// instead.
#[allow(clippy::too_many_arguments)]
pub fn render_headless_scene(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    model_mesh: &ModelMesh,
    model_texture: &LoadedTexture,
    model_transform: Mat4,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> RenderedImage {
    try_render_headless_scene(map_mesh, map_textures, model_mesh, model_texture, model_transform, view_proj, width, height)
        .expect("headless scene wgpu render failed")
}

#[allow(clippy::too_many_arguments)]
async fn render_headless_scene_async(
    map_mesh: &TexturedMesh,
    map_textures: &HashMap<String, LoadedTexture>,
    model_mesh: &ModelMesh,
    model_texture: &LoadedTexture,
    model_transform: Mat4,
    view_proj: Mat4,
    width: u32,
    height: u32,
) -> Result<RenderedImage, String> {
    let (device, queue) = create_headless_device().await?;
    let (color_texture, color_view, depth_view) = create_offscreen_targets(&device, width, height);
    let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;

    use wgpu::util::DeviceExt;
    let map_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("map vertices"),
        contents: bytemuck::cast_slice(&map_mesh.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let map_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("map indices"),
        contents: bytemuck::cast_slice(&map_mesh.indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    let model_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("model vertices"),
        contents: bytemuck::cast_slice(&model_mesh.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let model_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("model indices"),
        contents: bytemuck::cast_slice(&model_mesh.indices),
        usage: wgpu::BufferUsages::INDEX,
    });

    let tp = build_textured_pipeline(&device, color_format);
    let (_map_uniform_buffer, map_uniform_bind_group) = make_uniform_bind_group(&device, &tp.uniform_bgl, view_proj);
    let (_model_uniform_buffer, model_uniform_bind_group) =
        make_uniform_bind_group(&device, &tp.uniform_bgl, view_proj * model_transform);

    let mut map_bind_groups: HashMap<Option<String>, wgpu::BindGroup> = HashMap::new();
    for group in &map_mesh.groups {
        if map_bind_groups.contains_key(&group.texture) {
            continue;
        }
        let bind_group = match &group.texture {
            Some(name) => upload_texture(&device, &queue, &map_textures[name], &tp.texture_bgl, &tp.sampler),
            None => upload_texture(&device, &queue, &white_placeholder(), &tp.texture_bgl, &tp.sampler),
        };
        map_bind_groups.insert(group.texture.clone(), bind_group);
    }
    let model_bind_group = upload_texture(&device, &queue, model_texture, &tp.texture_bgl, &tp.sampler);

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(BACKGROUND), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&tp.pipeline);

        pass.set_bind_group(0, &map_uniform_bind_group, &[]);
        pass.set_vertex_buffer(0, map_vertex_buffer.slice(..));
        pass.set_index_buffer(map_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        for group in &map_mesh.groups {
            pass.set_bind_group(1, &map_bind_groups[&group.texture], &[]);
            pass.draw_indexed(group.index_start..group.index_start + group.index_count, 0, 0..1);
        }

        pass.set_bind_group(0, &model_uniform_bind_group, &[]);
        pass.set_bind_group(1, &model_bind_group, &[]);
        pass.set_vertex_buffer(0, model_vertex_buffer.slice(..));
        pass.set_index_buffer(model_index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..model_mesh.indices.len() as u32, 0, 0..1);
    }

    read_back_rgba(&device, &queue, encoder, &color_texture, width, height).await
}
