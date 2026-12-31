@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins_r: array<atomic<u32>, 256>;
@group(0) @binding(2) var<storage, read_write> bins_g: array<atomic<u32>, 256>;
@group(0) @binding(3) var<storage, read_write> bins_b: array<atomic<u32>, 256>;
@group(0) @binding(4) var<storage, read_write> bins_l: array<atomic<u32>, 256>;

@compute @workgroup_size(16, 16, 1)
fn cs_histogram(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(src_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let px = textureLoad(src_tex, vec2<i32>(gid.xy), 0);
    let r = u32(clamp(round(px.r * 255.0), 0.0, 255.0));
    let g = u32(clamp(round(px.g * 255.0), 0.0, 255.0));
    let b = u32(clamp(round(px.b * 255.0), 0.0, 255.0));
    let l = u32(clamp(round(dot(px.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)) * 255.0), 0.0, 255.0));
    atomicAdd(&bins_r[r], 1u);
    atomicAdd(&bins_g[g], 1u);
    atomicAdd(&bins_b[b], 1u);
    atomicAdd(&bins_l[l], 1u);
}
