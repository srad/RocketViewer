use exif::{In, Reader, Tag};
use rv_domain::{ExifInfo, ExifOrientation};
use std::io::Cursor;

pub fn parse_exif(bytes: &[u8]) -> ExifInfo {
    let mut cursor = Cursor::new(bytes);
    let Ok(exif_data) = Reader::new().read_from_container(&mut cursor) else {
        return ExifInfo::default();
    };
    extract_exif_fields(&exif_data)
}

pub fn parse_exif_raw(raw_exif_bytes: &[u8]) -> ExifInfo {
    let Ok(exif_data) = Reader::new().read_raw(raw_exif_bytes.to_vec()) else {
        return ExifInfo::default();
    };
    extract_exif_fields(&exif_data)
}

fn extract_exif_fields(exif_data: &exif::Exif) -> ExifInfo {
    let get_str = |tag: Tag| -> Option<String> {
        exif_data
            .get_field(tag, In::PRIMARY)
            .map(|f| f.display_value().with_unit(exif_data).to_string())
            .map(|s| s.trim_matches('"').trim().to_string())
            .filter(|s| !s.is_empty())
    };

    let orientation = exif_data
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .map(ExifOrientation::from_exif_tag)
        .unwrap_or_default();

    ExifInfo {
        date_time_original: get_str(Tag::DateTimeOriginal).or_else(|| get_str(Tag::DateTime)),
        camera_make: get_str(Tag::Make),
        camera_model: get_str(Tag::Model),
        lens_model: get_str(Tag::LensModel),
        exposure_time: get_str(Tag::ExposureTime),
        f_number: get_str(Tag::FNumber),
        iso: get_str(Tag::PhotographicSensitivity),
        focal_length: get_str(Tag::FocalLength),
        orientation,
    }
}

pub fn apply_exif_orientation(
    width: u32,
    height: u32,
    rgba: &[u8],
    orientation: ExifOrientation,
) -> (u32, u32, Vec<u8>) {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if orientation == ExifOrientation::Normal
        || width == 0
        || height == 0
        || expected.is_none_or(|n| rgba.len() < n)
    {
        return (width, height, rgba.to_vec());
    }
    let (dst_w, dst_h) = if orientation.swaps_dimensions() {
        (height, width)
    } else {
        (width, height)
    };
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    for sy in 0..height {
        for sx in 0..width {
            let (dx, dy) = orientation.map_pixel(sx, sy, width, height);
            let src_idx = ((sy as usize) * (width as usize) + (sx as usize)) * 4;
            let dst_idx = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
            out[dst_idx..dst_idx + 4].copy_from_slice(&rgba[src_idx..src_idx + 4]);
        }
    }
    (dst_w, dst_h, out)
}
