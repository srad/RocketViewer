struct ViewportUniforms {
    transform: vec4<f32>,
    crop_rect: vec4<f32>,
    flags: vec4<f32>,
    adjust: vec4<f32>,
    sizes: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: ViewportUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32(vid >> 1u) * 4 - 1);
    var out: VsOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

fn sample_backdrop(screen_px: vec2<f32>, mode: f32) -> vec3<f32> {
    if (mode > 1.5) {
        return vec3<f32>(0.94, 0.94, 0.95);
    }
    if (mode > 0.5) {
        return vec3<f32>(0.10, 0.10, 0.11);
    }
    let tile = vec2<i32>(floor(screen_px / 12.0));
    let even = ((tile.x + tile.y) & 1) == 0;
    return select(vec3<f32>(0.24, 0.24, 0.26), vec3<f32>(0.34, 0.34, 0.36), even);
}

fn inverse_dihedral_uv(uv: vec2<f32>, rot_cw: u32, flip_h: bool) -> vec2<f32> {
    var p = uv;
    if (rot_cw == 1u) {
        p = vec2<f32>(p.y, 1.0 - p.x);
    } else if (rot_cw == 2u) {
        p = vec2<f32>(1.0 - p.x, 1.0 - p.y);
    } else if (rot_cw == 3u) {
        p = vec2<f32>(1.0 - p.y, p.x);
    }
    if (flip_h) {
        p.x = 1.0 - p.x;
    }
    return p;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let img_span = max(u.sizes.zw * max(u.transform.z, 0.0001), vec2<f32>(0.0001));
    let uv = (in.uv - vec2<f32>(0.5) - u.transform.xy) * (u.sizes.xy / img_span) + vec2<f32>(0.5);

    let cropped_uv = u.crop_rect.xy + uv * u.crop_rect.zw;
    let rot_cw = u32(round(u.flags.x)) & 3u;
    let flip_h = u.flags.y > 0.5;
    let sample_uv = inverse_dihedral_uv(cropped_uv, rot_cw, flip_h);
    let texel = textureSample(src_tex, src_sampler, clamp(sample_uv, vec2<f32>(0.0), vec2<f32>(1.0)));

    let bg = sample_backdrop(in.pos.xy, u.flags.z);

    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return vec4<f32>(bg, 1.0);
    }

    var rgb = texel.rgb * exp2(u.adjust.x);
    rgb = (rgb - 0.5) * u.adjust.y + 0.5;
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3<f32>(luma), rgb, u.adjust.z);
    rgb = pow(max(rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / max(u.adjust.w, 0.01)));
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));

    let composite = mix(bg, rgb, texel.a);
    return vec4<f32>(composite, 1.0);
}
