use crate::tiling::{TiledImagePlan, TiledTexturePlanner};
use crate::uniforms::ViewportUniforms;
use rv_domain::{
    BackdropMode, DecodedImage, DomainResult, MediaMetadata, ViewportRenderParams, ViewportRenderer,
};

#[derive(Debug, Default)]
pub struct SoftwareReferenceRenderer {
    active_image: Option<DecodedImage>,
    active_plan: Option<TiledImagePlan>,
    planner: TiledTexturePlanner,
}

impl SoftwareReferenceRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active_plan(&self) -> Option<&TiledImagePlan> {
        self.active_plan.as_ref()
    }

    pub fn compute_uniforms(&self, params: &ViewportRenderParams) -> Option<ViewportUniforms> {
        let img = self.active_image.as_ref()?;
        Some(ViewportUniforms::from_params(params, img.width, img.height))
    }

    pub fn render_preview(&self, params: &ViewportRenderParams) -> Option<Vec<u8>> {
        let img = self.active_image.as_ref()?;
        if img.width == 0 || img.height == 0 {
            return None;
        }
        let vw = params.viewport_width.max(1);
        let vh = params.viewport_height.max(1);
        let out_len = (vw as usize).checked_mul(vh as usize)?.checked_mul(4)?;
        let uniforms = ViewportUniforms::from_params(params, img.width, img.height);
        let mut out = vec![0u8; out_len];

        let rot_cw = (uniforms.flags[0].round() as u32) & 3;
        let flip_h = uniforms.flags[1] > 0.5;
        let zoom = uniforms.transform[2].max(1e-4);
        let img_span_x = (uniforms.sizes[2] * zoom).max(1e-4);
        let img_span_y = (uniforms.sizes[3] * zoom).max(1e-4);
        let scale_x = uniforms.sizes[0] / img_span_x;
        let scale_y = uniforms.sizes[1] / img_span_y;

        for y in 0..vh {
            for x in 0..vw {
                let u_screen = (x as f32 + 0.5) / vw as f32;
                let v_screen = (y as f32 + 0.5) / vh as f32;

                let uv_x = (u_screen - 0.5 - uniforms.transform[0]) * scale_x + 0.5;
                let uv_y = (v_screen - 0.5 - uniforms.transform[1]) * scale_y + 0.5;

                let bg = backdrop_rgb(x, y, params.backdrop);
                let dst_idx = ((y as usize) * (vw as usize) + (x as usize)) * 4;

                if !(0.0..=1.0).contains(&uv_x) || !(0.0..=1.0).contains(&uv_y) {
                    out[dst_idx..dst_idx + 4].copy_from_slice(&[bg[0], bg[1], bg[2], 255]);
                    continue;
                }

                let cx = uniforms.crop_rect[0] + uv_x * uniforms.crop_rect[2];
                let cy = uniforms.crop_rect[1] + uv_y * uniforms.crop_rect[3];
                let (su, sv) = inverse_dihedral_uv(cx, cy, rot_cw, flip_h);

                let sx =
                    ((su.clamp(0.0, 1.0) * img.width as f32).floor() as u32).min(img.width - 1);
                let sy =
                    ((sv.clamp(0.0, 1.0) * img.height as f32).floor() as u32).min(img.height - 1);
                let px = img.pixel_at(sx, sy).unwrap_or([0, 0, 0, 255]);
                let alpha = px[3] as f32 / 255.0;

                let blend = |f: u8, b: u8| -> u8 {
                    (f as f32 * alpha + b as f32 * (1.0 - alpha))
                        .round()
                        .clamp(0.0, 255.0) as u8
                };
                out[dst_idx] = blend(px[0], bg[0]);
                out[dst_idx + 1] = blend(px[1], bg[1]);
                out[dst_idx + 2] = blend(px[2], bg[2]);
                out[dst_idx + 3] = 255;
            }
        }
        Some(out)
    }
}

fn backdrop_rgb(x: u32, y: u32, mode: BackdropMode) -> [u8; 3] {
    match mode {
        BackdropMode::Light => [240, 240, 242],
        BackdropMode::Dark => [26, 26, 28],
        BackdropMode::Checkerboard => {
            let even = ((x / 12) + (y / 12)) % 2 == 0;
            if even {
                [87, 87, 92]
            } else {
                [61, 61, 66]
            }
        }
    }
}

fn inverse_dihedral_uv(u: f32, v: f32, rot_cw: u32, flip_h: bool) -> (f32, f32) {
    let (mut pu, pv) = match rot_cw {
        1 => (v, 1.0 - u),
        2 => (1.0 - u, 1.0 - v),
        3 => (1.0 - v, u),
        _ => (u, v),
    };
    if flip_h {
        pu = 1.0 - pu;
    }
    (pu, pv)
}

impl ViewportRenderer for SoftwareReferenceRenderer {
    fn upload_image(&mut self, image: &DecodedImage) -> DomainResult<()> {
        let plan = self.planner.plan(image.width, image.height);
        self.active_plan = Some(plan);
        self.active_image = Some(image.clone());
        Ok(())
    }

    fn clear_image(&mut self) {
        self.active_image = None;
        self.active_plan = None;
    }

    fn has_image(&self) -> bool {
        self.active_image.is_some()
    }

    fn active_metadata(&self) -> Option<&MediaMetadata> {
        self.active_image.as_ref().map(|i| &i.metadata)
    }
}
