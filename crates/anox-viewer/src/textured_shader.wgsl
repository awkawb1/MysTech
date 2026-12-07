struct Uniforms {
    view_proj: mat4x4<f32>,
    tint: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: Uniforms;
@group(0) @binding(1)
var lm_tex: texture_2d<f32>;
@group(0) @binding(2)
var lm_samp: sampler;

@group(1) @binding(0)
var tex: texture_2d<f32>;
@group(1) @binding(1)
var samp: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lm_uv: vec2<f32>,
    @location(3) lighting: f32,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) lm_uv: vec2<f32>,
    @location(2) lighting: f32,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = u.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.uv;
    out.lm_uv = in.lm_uv;
    out.lighting = in.lighting;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    if (c.a < 0.5) {
        discard;
    }
    let lm = textureSample(lm_tex, lm_samp, in.lm_uv);
    return vec4<f32>(c.rgb * lm.rgb * u.tint.rgb * in.lighting, 1.0);
}

@fragment
fn fs_translucent(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    let lm = textureSample(lm_tex, lm_samp, in.lm_uv);
    let alpha = c.a * u.tint.a;
    if (alpha <= 0.01) {
        discard;
    }
    return vec4<f32>(c.rgb * lm.rgb * u.tint.rgb * in.lighting, alpha);
}
