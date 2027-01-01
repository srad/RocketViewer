use crate::editor::resize_rgba_simd;
use rv_domain::{DecodedImage, DomainResult};

pub fn generate_thumbnail(source: &DecodedImage, max_side: u32) -> DomainResult<DecodedImage> {
    let max_side = max_side.max(16);
    if source.width <= max_side && source.height <= max_side {
        return Ok(source.clone());
    }
    let scale = (max_side as f64 / source.width.max(1) as f64)
        .min(max_side as f64 / source.height.max(1) as f64);
    let dst_w = ((source.width as f64 * scale).round() as u32).max(1);
    let dst_h = ((source.height as f64 * scale).round() as u32).max(1);
    let rgba = resize_rgba_simd(source.width, source.height, &source.rgba, dst_w, dst_h)?;
    let mut metadata = source.metadata.clone();
    metadata.width = dst_w;
    metadata.height = dst_h;
    Ok(DecodedImage {
        width: dst_w,
        height: dst_h,
        rgba: rgba.into(),
        metadata,
    })
}
