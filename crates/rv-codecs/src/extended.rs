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
        let dyn_img = DynamicImage::from_decoder(decoder).map_err(|e| AppError::DecodeFailed {
            path: path.to_path_buf(),
            reason: format!("RAW preview decode failed: {e}"),
        })?;
        let rgba_img = dyn_img.to_rgba8();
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
            rgba,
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
        if bytes.starts_with(&[0x1F, 0x8B]) {
            return Err(AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: "compressed SVGZ files are not supported by simple-svg-decoder".into(),
            });
        }
        let xml = std::str::from_utf8(bytes).map_err(|e| AppError::DecodeFailed {
            path: path.to_path_buf(),
            reason: format!("invalid UTF-8 SVG: {e}"),
        })?;

        let svg_tag = find_element_tag(xml, "svg").unwrap_or("");
        let view_box = find_xml_attr(svg_tag, "viewBox").and_then(parse_view_box);
        let width_attr = find_xml_attr(svg_tag, "width").and_then(parse_svg_number);
        let height_attr = find_xml_attr(svg_tag, "height").and_then(parse_svg_number);

        let raw_w = width_attr
            .or_else(|| view_box.map(|vb| vb[2]))
            .unwrap_or(256.0);
        let raw_h = height_attr
            .or_else(|| view_box.map(|vb| vb[3]))
            .unwrap_or(256.0);
        let width = (raw_w.round() as i64).clamp(1, 4096) as u32;
        let height = (raw_h.round() as i64).clamp(1, 4096) as u32;

        let (vb_x, vb_y, scale_x, scale_y) = match view_box {
            Some([vx, vy, vw, vh]) if vw > 0.0 && vh > 0.0 => {
                (vx, vy, width as f32 / vw, height as f32 / vh)
            }
            _ => (0.0, 0.0, 1.0, 1.0),
        };

        let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
        let mut rest = xml;
        while let Some(open_idx) = rest.find('<') {
            let after_lt = &rest[open_idx + 1..];
            let Some(close_idx) = after_lt.find('>') else {
                break;
            };
            let tag_content = &after_lt[..close_idx];
            rest = &after_lt[close_idx + 1..];

            let trimmed = tag_content.trim_start();
            if trimmed.starts_with('/') || trimmed.starts_with('!') || trimmed.starts_with('?') {
                continue;
            }
            let name_end = trimmed
                .find(|c: char| c.is_ascii_whitespace() || c == '/')
                .unwrap_or(trimmed.len());
            let elem_name = &trimmed[..name_end];
            let attrs = &trimmed[name_end..];

            match elem_name {
                "rect" => {
                    let Some(color) = parse_fill_attr(attrs, [200, 200, 200, 255]) else {
                        continue;
                    };
                    let rx = (find_xml_attr(attrs, "x")
                        .and_then(parse_svg_number)
                        .unwrap_or(0.0)
                        - vb_x)
                        * scale_x;
                    let ry = (find_xml_attr(attrs, "y")
                        .and_then(parse_svg_number)
                        .unwrap_or(0.0)
                        - vb_y)
                        * scale_y;
                    let rw = find_xml_attr(attrs, "width")
                        .and_then(parse_svg_number)
                        .map(|v| v * scale_x)
                        .unwrap_or(width as f32);
                    let rh = find_xml_attr(attrs, "height")
                        .and_then(parse_svg_number)
                        .map(|v| v * scale_y)
                        .unwrap_or(height as f32);
                    if !rx.is_finite()
                        || !ry.is_finite()
                        || !rw.is_finite()
                        || !rh.is_finite()
                        || rw <= 0.0
                        || rh <= 0.0
                    {
                        continue;
                    }
                    let x0 = (rx.floor() as i64).clamp(0, width as i64) as u32;
                    let y0 = (ry.floor() as i64).clamp(0, height as i64) as u32;
                    let x1 = ((rx + rw).ceil() as i64).clamp(0, width as i64) as u32;
                    let y1 = ((ry + rh).ceil() as i64).clamp(0, height as i64) as u32;
                    for y in y0..y1 {
                        for x in x0..x1 {
                            blend_pixel(&mut rgba, width, x, y, color);
                        }
                    }
                }
                "circle" => {
                    let Some(color) = parse_fill_attr(attrs, [64, 156, 255, 255]) else {
                        continue;
                    };
                    let cx = (find_xml_attr(attrs, "cx")
                        .and_then(parse_svg_number)
                        .unwrap_or(vb_x + width as f32 * 0.5 / scale_x)
                        - vb_x)
                        * scale_x;
                    let cy = (find_xml_attr(attrs, "cy")
                        .and_then(parse_svg_number)
                        .unwrap_or(vb_y + height as f32 * 0.5 / scale_y)
                        - vb_y)
                        * scale_y;
                    let r = find_xml_attr(attrs, "r")
                        .and_then(parse_svg_number)
                        .unwrap_or(16.0)
                        .max(0.0);
                    let rx = r * scale_x;
                    let ry = r * scale_y;
                    if !cx.is_finite()
                        || !cy.is_finite()
                        || !rx.is_finite()
                        || !ry.is_finite()
                        || rx <= 0.0
                        || ry <= 0.0
                    {
                        continue;
                    }
                    let x0 = ((cx - rx).floor() as i64).clamp(0, width as i64) as u32;
                    let x1 = ((cx + rx).ceil() as i64).clamp(0, width as i64) as u32;
                    let y0 = ((cy - ry).floor() as i64).clamp(0, height as i64) as u32;
                    let y1 = ((cy + ry).ceil() as i64).clamp(0, height as i64) as u32;
                    for y in y0..y1 {
                        let dy = (y as f32 + 0.5 - cy) / ry;
                        for x in x0..x1 {
                            let dx = (x as f32 + 0.5 - cx) / rx;
                            if dx * dx + dy * dy <= 1.0 {
                                blend_pixel(&mut rgba, width, x, y, color);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let (modified_timestamp_iso, is_read_only) = file_fs_details(path);
        let metadata = MediaMetadata {
            path: path.to_path_buf(),
            file_size_bytes: bytes.len() as u64,
            width,
            height,
            format: ImageFormatKind::Svg,
            bit_depth: 8,
            color_space: ColorSpaceKind::Srgb,
            exif: ExifInfo::default(),
            modified_timestamp_iso,
            is_animated: false,
            frame_count: 1,
            is_read_only,
        };
        Ok(MediaContent::Still(DecodedImage {
            width,
            height,
            rgba,
            metadata,
        }))
    }
}

fn blend_pixel(rgba: &mut [u8], width: u32, x: u32, y: u32, src: [u8; 4]) {
    let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
    if src[3] == 255 {
        rgba[idx..idx + 4].copy_from_slice(&src);
        return;
    }
    if src[3] == 0 {
        return;
    }
    let sa = src[3] as f32 / 255.0;
    let da = rgba[idx + 3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let sc = src[c] as f32 / 255.0;
        let dc = rgba[idx + c] as f32 / 255.0;
        let out_c = (sc * sa + dc * da * (1.0 - sa)) / out_a;
        rgba[idx + c] = (out_c * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    rgba[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn find_element_tag<'a>(xml: &'a str, elem: &str) -> Option<&'a str> {
    let mut rest = xml;
    while let Some(pos) = rest.find('<') {
        let after = &rest[pos + 1..];
        let close = after.find('>')?;
        let tag = after[..close].trim_start();
        if let Some(after_name) = tag.strip_prefix(elem) {
            if after_name.is_empty()
                || after_name.starts_with(|c: char| c.is_ascii_whitespace() || c == '/')
            {
                return Some(after_name);
            }
        }
        rest = &after[close + 1..];
    }
    None
}

fn find_xml_attr<'a>(attrs: &'a str, attr: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let value = &attrs[val_start..i];
        i += 1;
        if name == attr {
            return Some(value);
        }
    }
    None
}

fn parse_svg_number(raw: &str) -> Option<f32> {
    raw.trim()
        .trim_end_matches("px")
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
}

fn parse_view_box(raw: &str) -> Option<[f32; 4]> {
    let nums: Vec<f32> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f32>().ok().filter(|v| v.is_finite()))
        .collect();
    if nums.len() == 4 {
        Some([nums[0], nums[1], nums[2], nums[3]])
    } else {
        None
    }
}

fn parse_fill_attr(attrs: &str, default_color: [u8; 4]) -> Option<[u8; 4]> {
    let Some(raw) = find_xml_attr(attrs, "fill") else {
        return Some(default_color);
    };
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                return Some([r, g, b, 255]);
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                return Some([r, g, b, 255]);
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                return Some([r, g, b, a]);
            }
            _ => return Some(default_color),
        }
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "black" => Some([0, 0, 0, 255]),
        "white" => Some([255, 255, 255, 255]),
        "red" => Some([255, 0, 0, 255]),
        "green" => Some([0, 128, 0, 255]),
        "blue" => Some([0, 0, 255, 255]),
        _ => Some(default_color),
    }
}
