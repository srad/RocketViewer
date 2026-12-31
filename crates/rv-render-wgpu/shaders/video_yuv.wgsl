@group(0) @binding(0) var y_tex: texture_2d<f32>;
@group(0) @binding(1) var uv_tex: texture_2d<f32>;
@group(0) @binding(2) var vid_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_video(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32(vid >> 1u) * 4 - 1);
    var out: VsOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_video(in: VsOut) -> @location(0) vec4<f32> {
    let y_sample = textureSample(y_tex, vid_sampler, in.uv).r;
    let uv_sample = textureSample(uv_tex, vid_sampler, in.uv).rg - vec2<f32>(128.0 / 255.0, 128.0 / 255.0);

    let y_norm = max(y_sample - (16.0 / 255.0), 0.0) * 1.164383;
    let r = y_norm + 1.792741 * uv_sample.y;
    let g = y_norm - 0.213249 * uv_sample.x - 0.532909 * uv_sample.y;
    let b = y_norm + 2.112402 * uv_sample.x;
    return vec4<f32>(clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
