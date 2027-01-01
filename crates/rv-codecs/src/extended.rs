use crate::color::{convert_rgba_to_srgb_in_place, detect_color_space};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use rv_domain::{
    AppError, ColorSpaceKind, DecodedImage, DomainResult, ExifInfo, ImageFormatKind, MediaContent,
    MediaDecoder, MediaMetadata,
};
use std::fs;
use std::io::Cursor;
use std::path::Path;

fn file_fs_details(path: &Path) -> (Option<String>, bool) {
    let fs_meta = fs::metadata(path).ok();
    let modified_timestamp_iso = fs_meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(MediaMetadata::format_system_time_utc);
    let is_read_only = fs_meta
        .as_ref()
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    (modified_timestamp_iso, is_read_only)
}

#[derive(Debug, Default)]
pub struct EmbeddedRawPreviewDecoder;

impl MediaDecoder for EmbeddedRawPreviewDecoder {
    fn name(&self) -> &'static str {
        "raw-embedded-jpeg-preview"
    }

    fn can_decode(&self, ext_hint: Option<&str>, _header_bytes: &[u8]) -> bool {
        ext_hint.is_some_and(|e| ImageFormatKind::from_extension(e) == ImageFormatKind::Raw)
    }

    fn decode(&self, path: &Path, bytes: &[u8]) -> DomainResult<MediaContent> {
        let jpeg_slice =
            extract_largest_embedded_jpeg(bytes).ok_or_else(|| AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: "no embedded JPEG preview found in RAW file".into(),
            })?;
        let mut decoder = ImageReader::with_format(Cursor::new(jpeg_slice), ImageFormat::Jpeg)
            .into_decoder()
            .map_err(|e| AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: format!("RAW preview decode failed: {e}"),
            })?;
        let icc_bytes = decoder.icc_profile().ok().flatten();
        let color_space = icc_bytes
            .as_deref()
            .map(detect_color_space)
            .unwrap_or(ColorSpaceKind::Srgb);
        let (w, h) = decoder.dimensions();
        crate::check_size(w, h)?;
        let dyn_img = DynamicImage::from_decoder(decoder).map_err(|e| AppError::DecodeFailed {
            path: path.to_path_buf(),
            reason: format!("RAW preview decode failed: {e}"),
        })?;
        let rgba_img = dyn_img.into_rgba8();
        let (width, height) = rgba_img.dimensions();
        let mut exif = crate::exif_meta::parse_exif(bytes);
        if exif == ExifInfo::default() {
            exif = crate::exif_meta::parse_exif(jpeg_slice);
        }
        let (width, height, mut rgba) = crate::exif_meta::apply_exif_orientation(
            width,
            height,
            rgba_img.as_raw(),
            exif.orientation,
        );
        convert_rgba_to_srgb_in_place(&mut rgba, color_space);
        let (modified_timestamp_iso, is_read_only) = file_fs_details(path);

        let metadata = MediaMetadata {
            path: path.to_path_buf(),
            file_size_bytes: bytes.len() as u64,
            width,
            height,
            format: ImageFormatKind::Raw,
            bit_depth: 8,
            color_space,
            exif,
            modified_timestamp_iso,
            is_animated: false,
            frame_count: 1,
            is_read_only,
        };
        Ok(MediaContent::Still(DecodedImage {
            width,
            height,
            rgba: rgba.into(),
            metadata,
        }))
    }
}

/// Parses JPEG marker segments from `start` (`FF D8`) to find the matching top-level `FF D9` EOI,
/// properly skipping APP/EXIF segments by their length so inner EXIF thumbnails do not truncate
/// the outer preview JPEG.
fn find_jpeg_eoi(bytes: &[u8], start: usize) -> Option<usize> {
    if start + 4 > bytes.len()
        || bytes[start] != 0xFF
        || bytes[start + 1] != 0xD8
        || bytes[start + 2] != 0xFF
    {
        return None;
    }

    let mut pos = start + 2;
    while pos < bytes.len() {
        // Expect marker prefix 0xFF; skip fill bytes
        if bytes[pos] != 0xFF {
            return None;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            return None;
        }
        let marker = bytes[pos];
        pos += 1;

        match marker {
            0xD9 => return Some(pos),
            0x00 | 0x01 | 0xD0..=0xD7 => continue,
            0xD8 => return None,
            0xDA => {
                // SOS header has 2-byte big-endian length including length bytes
                if pos + 2 > bytes.len() {
                    return None;
                }
                let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                if seg_len < 2 || pos.checked_add(seg_len).is_none_or(|end| end > bytes.len()) {
                    return None;
                }
                pos += seg_len;
                // Entropy-coded scan data: ignore FF 00 byte stuffing and FF D0..D7 restart markers
                while pos < bytes.len() {
                    if bytes[pos] == 0xFF {
                        let ff_start = pos;
                        while pos < bytes.len() && bytes[pos] == 0xFF {
                            pos += 1;
                        }
                        if pos >= bytes.len() {
                            return None;
                        }
                        let next = bytes[pos];
                        if next == 0x00 || (0xD0..=0xD7).contains(&next) {
                            pos += 1;
                            continue;
                        }
                        // Real marker encountered; hand back to outer marker loop
                        pos = ff_start;
                        break;
                    }
                    pos += 1;
                }
            }
            _ => {
                if pos + 2 > bytes.len() {
                    return None;
                }
                let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                if seg_len < 2 || pos.checked_add(seg_len).is_none_or(|end| end > bytes.len()) {
                    return None;
                }
                pos += seg_len;
            }
        }
    }
    None
}

pub fn extract_largest_embedded_jpeg(bytes: &[u8]) -> Option<&[u8]> {
    let mut best: Option<&[u8]> = None;
    let mut i = 0usize;
    while i + 3 < bytes.len() {
        if bytes[i] == 0xFF && bytes[i + 1] == 0xD8 && bytes[i + 2] == 0xFF {
            if let Some(end) = find_jpeg_eoi(bytes, i) {
                let candidate = &bytes[i..end];
                if best.is_none_or(|b| candidate.len() > b.len()) {
                    best = Some(candidate);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    best
}

#[derive(Debug, Default)]
pub struct SimpleSvgDecoder;

impl MediaDecoder for SimpleSvgDecoder {
    fn name(&self) -> &'static str {
        "simple-svg-decoder"
    }

    fn can_decode(&self, ext_hint: Option<&str>, header_bytes: &[u8]) -> bool {
        if ext_hint.is_some_and(|e| ImageFormatKind::from_extension(e) == ImageFormatKind::Svg) {
            return true;
        }
        std::str::from_utf8(header_bytes)
            .ok()
            .is_some_and(|s| s.contains("<svg"))
    }

    fn decode(&self, path: &Path, bytes: &[u8]) -> DomainResult<MediaContent> {
        use resvg::{tiny_skia, usvg};
        let fail = |reason: &str| AppError::DecodeFailed {
            path: path.into(),
            reason: reason.into(),
        };
        if bytes.len() > 16 * 1024 * 1024 {
            return Err(fail("SVG too large"));
        }
        let xml = std::str::from_utf8(bytes).map_err(|_| fail("Expected UTF-8 SVG"))?;
        let options = usvg::Options::default();
        let font = usvg::FontdbResolver::system();
        let mut resolvers = usvg::Resolvers {
            font: &font,
            ..Default::default()
        };
        resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
        resolvers.image_href.resolve_data = Box::new(|_, _, _, _| None);
        let xml = if !xml.contains("xmlns=") {
            std::borrow::Cow::Owned(xml.replacen(
                "<svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg""#,
                1,
            ))
        } else {
            std::borrow::Cow::Borrowed(xml)
        };
        let tree =
            usvg::Tree::from_str(&xml, &options, &resolvers).map_err(|e| fail(&e.to_string()))?;
        let size = tree.size();
        let k = (4096. / size.width().max(size.height())).min(1.);
        let width = (size.width() * k).round().max(1.) as u32;
        let height = (size.height() * k).round().max(1.) as u32;
        let mut canvas =
            tiny_skia::Pixmap::new(width, height).ok_or_else(|| fail("Invalid SVG size"))?;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(k, k),
            &mut canvas.as_mut(),
        );
        let mut pixels = canvas.take();
        for p in pixels.as_chunks_mut::<4>().0 {
            let a = u32::from(p[3]);
            if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        let (modified_timestamp_iso, is_read_only) = file_fs_details(path);
        Ok(MediaContent::Still(DecodedImage {
            width,
            height,
            rgba: pixels.into(),
            metadata: MediaMetadata {
                path: path.into(),
                width,
                height,
                file_size_bytes: bytes.len() as u64,
                format: ImageFormatKind::Svg,
                bit_depth: 8,
                color_space: ColorSpaceKind::Srgb,
                exif: ExifInfo::default(),
                modified_timestamp_iso,
                is_read_only,
                is_animated: false,
                frame_count: 1,
            },
        }))
    }
}
