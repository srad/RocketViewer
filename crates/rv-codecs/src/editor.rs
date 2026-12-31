use fast_image_resize::images::{Image as FirImage, ImageRef as FirImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use rv_domain::{AppError, DecodedImage, DomainResult, EditOp, EditStack, NormalizedRect};

fn expected_rgba_len(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

pub fn bake_edits(source: &DecodedImage, stack: &EditStack) -> DomainResult<DecodedImage> {
    if source.width == 0 || source.height == 0 {
        return Err(AppError::InvalidEdit(
            "cannot edit image with zero dimensions".into(),
        ));
    }
    let expected = expected_rgba_len(source.width, source.height)
        .ok_or_else(|| AppError::InvalidEdit("image dimensions overflow buffer size".into()))?;
    if source.rgba.len() != expected {
        return Err(AppError::InvalidEdit(format!(
            "pixel buffer length {} does not match {}x{} RGBA8 ({expected} bytes)",
            source.rgba.len(),
            source.width,
            source.height
        )));
    }

    let mut width = source.width;
    let mut height = source.height;
    let mut rgba = source.rgba.clone();

    for op in stack.ops() {
        op.validate()?;
        match *op {
            EditOp::RotateCw => {
                (width, height, rgba) = rotate_cw(width, height, &rgba);
            }
            EditOp::RotateCcw => {
                (width, height, rgba) = rotate_ccw(width, height, &rgba);
            }
            EditOp::FlipHorizontal => {
                rgba = flip_horizontal(width, height, &rgba);
            }
            EditOp::FlipVertical => {
                rgba = flip_vertical(width, height, &rgba);
            }
            EditOp::Crop(rect) => {
                (width, height, rgba) = crop_rgba(width, height, &rgba, rect)?;
            }
            EditOp::Resize {
                width: dst_w,
                height: dst_h,
                ..
            } => {
                rgba = resize_rgba_simd(width, height, &rgba, dst_w, dst_h)?;
                width = dst_w;
                height = dst_h;
            }
        }
    }

    let mut metadata = source.metadata.clone();
    metadata.width = width;
    metadata.height = height;
    metadata.exif.orientation = rv_domain::ExifOrientation::Normal;

    Ok(DecodedImage {
        width,
        height,
        rgba,
        metadata,
    })
}

pub fn rotate_cw(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let Some(expected) = expected_rgba_len(width, height) else {
        return (0, 0, Vec::new());
    };
    if width == 0 || height == 0 || rgba.len() < expected {
        return (width, height, rgba.to_vec());
    }
    let dst_w = height;
    let dst_h = width;
    let mut out = vec![0u8; expected];
    for sy in 0..height {
        for sx in 0..width {
            let dx = height - 1 - sy;
            let dy = sx;
            let s = ((sy as usize) * (width as usize) + (sx as usize)) * 4;
            let d = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    (dst_w, dst_h, out)
}

pub fn rotate_ccw(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let Some(expected) = expected_rgba_len(width, height) else {
        return (0, 0, Vec::new());
    };
    if width == 0 || height == 0 || rgba.len() < expected {
        return (width, height, rgba.to_vec());
    }
    let dst_w = height;
    let dst_h = width;
    let mut out = vec![0u8; expected];
    for sy in 0..height {
        for sx in 0..width {
            let dx = sy;
            let dy = width - 1 - sx;
            let s = ((sy as usize) * (width as usize) + (sx as usize)) * 4;
            let d = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    (dst_w, dst_h, out)
}

pub fn flip_horizontal(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let Some(expected) = expected_rgba_len(width, height) else {
        return Vec::new();
    };
    if width == 0 || height == 0 || rgba.len() < expected {
        return rgba.to_vec();
    }
    let mut out = vec![0u8; expected];
    let row_stride = (width as usize) * 4;
    for y in 0..height as usize {
        for x in 0..width as usize {
            let s = y * row_stride + x * 4;
            let d = y * row_stride + (width as usize - 1 - x) * 4;
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    out
}

pub fn flip_vertical(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let Some(expected) = expected_rgba_len(width, height) else {
        return Vec::new();
    };
    if width == 0 || height == 0 || rgba.len() < expected {
        return rgba.to_vec();
    }
    let mut out = vec![0u8; expected];
    let row_stride = (width as usize) * 4;
    for y in 0..height as usize {
        let src_start = y * row_stride;
        let dst_start = (height as usize - 1 - y) * row_stride;
        out[dst_start..dst_start + row_stride]
            .copy_from_slice(&rgba[src_start..src_start + row_stride]);
    }
    out
}

pub fn crop_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    rect: NormalizedRect,
) -> DomainResult<(u32, u32, Vec<u8>)> {
    if width == 0 || height == 0 {
        return Err(AppError::InvalidEdit("cannot crop empty image".into()));
    }
    let expected = expected_rgba_len(width, height)
        .ok_or_else(|| AppError::InvalidEdit("image dimensions overflow buffer size".into()))?;
    if rgba.len() < expected {
        return Err(AppError::InvalidEdit(
            "source pixel buffer shorter than image dimensions".into(),
        ));
    }
    let (x0, y0, cw, ch) = rect.to_pixel_bounds(width, height);
    let mut out = vec![0u8; (cw as usize) * (ch as usize) * 4];
    let src_stride = (width as usize) * 4;
    let dst_stride = (cw as usize) * 4;
    for row in 0..ch as usize {
        let src_start = (y0 as usize + row) * src_stride + (x0 as usize) * 4;
        let dst_start = row * dst_stride;
        out[dst_start..dst_start + dst_stride]
            .copy_from_slice(&rgba[src_start..src_start + dst_stride]);
    }
    Ok((cw, ch, out))
}

pub fn resize_rgba_simd(
    src_w: u32,
    src_h: u32,
    src_rgba: &[u8],
    dst_w: u32,
    dst_h: u32,
) -> DomainResult<Vec<u8>> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return Err(AppError::InvalidEdit(
            "resize source and destination dimensions must be positive".into(),
        ));
    }
    let expected = expected_rgba_len(src_w, src_h)
        .ok_or_else(|| AppError::InvalidEdit("source resize dimensions overflow".into()))?;
    if src_rgba.len() != expected {
        return Err(AppError::InvalidEdit(
            "source resize buffer length mismatch".into(),
        ));
    }
    if src_w == dst_w && src_h == dst_h {
        return Ok(src_rgba.to_vec());
    }

    let src = FirImageRef::new(src_w, src_h, src_rgba, PixelType::U8x4)
        .map_err(|e| AppError::InvalidEdit(format!("source resize buffer error: {e}")))?;
    let mut dst = FirImage::new(dst_w, dst_h, PixelType::U8x4);

    let filter = if dst_w <= src_w && dst_h <= src_h {
        FilterType::Lanczos3
    } else {
        FilterType::CatmullRom
    };

    let mut resizer = Resizer::new();
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(filter));
    resizer
        .resize(&src, &mut dst, &options)
        .map_err(|e| AppError::InvalidEdit(format!("SIMD resize failed: {e}")))?;
    Ok(dst.into_vec())
}
