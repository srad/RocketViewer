use bytemuck::{Pod, Zeroable};
use rv_domain::{BackdropMode, ViewportRenderParams};

#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Pod, Zeroable)]
pub struct ViewportUniforms {
    pub transform: [f32; 4],
    pub crop_rect: [f32; 4],
    pub flags: [f32; 4],
    pub adjust: [f32; 4],
    pub sizes: [f32; 4],
}

impl ViewportUniforms {
    pub fn from_params(params: &ViewportRenderParams, img_w: u32, img_h: u32) -> Self {
        let (eff_w, eff_h) = params.edit_stack.effective_dimensions(img_w, img_h);
        let vw = params.viewport_width.max(1) as f32;
        let vh = params.viewport_height.max(1) as f32;
        let iw = eff_w.max(1) as f32;
        let ih = eff_h.max(1) as f32;

        let aspect_ratio = (vw / vh) / (iw / ih);
        let (crop, rot_cw, flip_h) = params.edit_stack.compose_uv_transform(img_w, img_h);

        let backdrop_code = match params.backdrop {
            BackdropMode::Checkerboard => 0.0,
            BackdropMode::Dark => 1.0,
            BackdropMode::Light => 2.0,
        };

        Self {
            transform: [params.pan_x, params.pan_y, params.zoom_scale, aspect_ratio],
            crop_rect: crop,
            flags: [
                rot_cw as f32,
                if flip_h { 1.0 } else { 0.0 },
                backdrop_code,
                vw,
            ],
            adjust: [0.0, 1.0, 1.0, 1.0],
            sizes: [vw, vh, iw, ih],
        }
    }
}
