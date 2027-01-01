use rayon::prelude::*;
use rv_domain::ColorSpaceKind;

const PARALLEL_COLOR_THRESHOLD_BYTES: usize = 262_144;

pub fn detect_color_space(icc_bytes: &[u8]) -> ColorSpaceKind {
    let scan_len = icc_bytes.len().min(65_536);
    let head = &icc_bytes[..scan_len];
    if contains_profile_tag(head, b"display p3") || contains_profile_tag(head, b"apple wide color")
    {
        ColorSpaceKind::DisplayP3
    } else if contains_profile_tag(head, b"adobe rgb") || contains_profile_tag(head, b"adobergb") {
        ColorSpaceKind::AdobeRgb
    } else {
        ColorSpaceKind::Srgb
    }
}

fn contains_profile_tag(haystack: &[u8], needle_lower: &[u8]) -> bool {
    contains_ascii_ci(haystack, needle_lower) || contains_utf16be_ascii_ci(haystack, needle_lower)
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() || haystack.len() < needle_lower.len() {
        return false;
    }
    haystack.windows(needle_lower.len()).any(|w| {
        w.iter()
            .zip(needle_lower)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    })
}

fn contains_utf16be_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    let win_len = needle_lower.len().saturating_mul(2);
    if needle_lower.is_empty() || haystack.len() < win_len {
        return false;
    }
    haystack.windows(win_len).any(|w| {
        w.as_chunks::<2>()
            .0
            .iter()
            .zip(needle_lower)
            .all(|(pair, b)| pair[0] == 0 && pair[1].to_ascii_lowercase() == *b)
    })
}

pub fn convert_rgba_to_srgb_in_place(rgba: &mut [u8], source: ColorSpaceKind) {
    if matches!(source, ColorSpaceKind::Srgb | ColorSpaceKind::Unknown) {
        return;
    }

    let matrix: [[f32; 3]; 3] = match source {
        ColorSpaceKind::DisplayP3 => [
            [1.224_940_1, -0.224_940_2, 0.0],
            [-0.042_056_9, 1.042_057_1, 0.0],
            [-0.019_637_6, -0.078_636_1, 1.098_273_6],
        ],
        ColorSpaceKind::AdobeRgb => [
            [1.398_357_6, -0.398_357_6, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -0.042_929, 1.042_929],
        ],
        ColorSpaceKind::LinearRgb => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        ColorSpaceKind::Srgb | ColorSpaceKind::Unknown => return,
    };

    let mut lut = [0.0f32; 256];
    for (idx, slot) in lut.iter_mut().enumerate() {
        let c = idx as f32 / 255.0;
        *slot = match source {
            ColorSpaceKind::DisplayP3 => srgb_to_linear(c),
            ColorSpaceKind::AdobeRgb => c.powf(2.199_218_8),
            ColorSpaceKind::LinearRgb => c,
            ColorSpaceKind::Srgb | ColorSpaceKind::Unknown => c,
        };
    }

    let convert_pixel = |px: &mut [u8]| {
        let lr = lut[px[0] as usize];
        let lg = lut[px[1] as usize];
        let lb = lut[px[2] as usize];

        let sr = (matrix[0][0] * lr + matrix[0][1] * lg + matrix[0][2] * lb).clamp(0.0, 1.0);
        let sg = (matrix[1][0] * lr + matrix[1][1] * lg + matrix[1][2] * lb).clamp(0.0, 1.0);
        let sb = (matrix[2][0] * lr + matrix[2][1] * lg + matrix[2][2] * lb).clamp(0.0, 1.0);

        px[0] = (linear_to_srgb(sr) * 255.0).round().clamp(0.0, 255.0) as u8;
        px[1] = (linear_to_srgb(sg) * 255.0).round().clamp(0.0, 255.0) as u8;
        px[2] = (linear_to_srgb(sb) * 255.0).round().clamp(0.0, 255.0) as u8;
    };

    if rgba.len() >= PARALLEL_COLOR_THRESHOLD_BYTES {
        rgba.par_chunks_mut(16_384).for_each(|chunk| {
            for px in chunk.as_chunks_mut::<4>().0 {
                convert_pixel(px);
            }
        });
    } else {
        for px in rgba.as_chunks_mut::<4>().0 {
            convert_pixel(px);
        }
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}
