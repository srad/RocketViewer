use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ExifOrientation {
    #[default]
    Normal = 1,
    FlipHorizontal = 2,
    Rotate180 = 3,
    FlipVertical = 4,
    Transpose = 5,
    Rotate90Cw = 6,
    Transverse = 7,
    Rotate270Cw = 8,
}

impl ExifOrientation {
    pub fn from_exif_tag(value: u32) -> Self {
        match value {
            2 => Self::FlipHorizontal,
            3 => Self::Rotate180,
            4 => Self::FlipVertical,
            5 => Self::Transpose,
            6 => Self::Rotate90Cw,
            7 => Self::Transverse,
            8 => Self::Rotate270Cw,
            _ => Self::Normal,
        }
    }

    pub fn swaps_dimensions(self) -> bool {
        matches!(
            self,
            Self::Transpose | Self::Rotate90Cw | Self::Transverse | Self::Rotate270Cw
        )
    }

    pub fn map_pixel(self, sx: u32, sy: u32, w: u32, h: u32) -> (u32, u32) {
        if w == 0 || h == 0 {
            return (0, 0);
        }
        let sx = sx.min(w - 1);
        let sy = sy.min(h - 1);
        match self {
            Self::Normal => (sx, sy),
            Self::FlipHorizontal => (w - 1 - sx, sy),
            Self::Rotate180 => (w - 1 - sx, h - 1 - sy),
            Self::FlipVertical => (sx, h - 1 - sy),
            Self::Transpose => (sy, sx),
            Self::Rotate90Cw => (h - 1 - sy, sx),
            Self::Transverse => (h - 1 - sy, w - 1 - sx),
            Self::Rotate270Cw => (sy, w - 1 - sx),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ColorSpaceKind {
    #[default]
    Srgb,
    DisplayP3,
    AdobeRgb,
    LinearRgb,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImageFormatKind {
    Png,
    Jpeg,
    WebP,
    Gif,
    Bmp,
    Tiff,
    Tga,
    Qoi,
    Ico,
    Hdr,
    Pnm,
    Svg,
    Jxl,
    Heic,
    Avif,
    Raw,
    Video,
    Unknown,
}

pub const SUPPORTED_VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "mov", "avi"];

pub const SUPPORTED_IMAGE_EXTENSIONS: &[&str] = &[
    "png", "apng", "jpg", "jpeg", "jpe", "jfif", "webp", "gif", "bmp", "dib", "tif", "tiff", "tga",
    "qoi", "ico", "cur", "hdr", "ppm", "pgm", "pbm", "pnm", "svg", "dng", "cr2", "cr3", "nef",
    "arw", "raf", "orf", "rw2",
];

impl ImageFormatKind {
    pub fn supported_image_extensions() -> &'static [&'static str] {
        SUPPORTED_IMAGE_EXTENSIONS
    }

    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "png" | "apng" => Self::Png,
            "jpg" | "jpeg" | "jpe" | "jfif" => Self::Jpeg,
            "webp" => Self::WebP,
            "gif" => Self::Gif,
            "bmp" | "dib" => Self::Bmp,
            "tif" | "tiff" => Self::Tiff,
            "tga" => Self::Tga,
            "qoi" => Self::Qoi,
            "ico" | "cur" => Self::Ico,
            "hdr" => Self::Hdr,
            "ppm" | "pgm" | "pbm" | "pnm" => Self::Pnm,
            "svg" | "svgz" => Self::Svg,
            "jxl" => Self::Jxl,
            "heic" | "heif" => Self::Heic,
            "avif" => Self::Avif,
            "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf" | "orf" | "rw2" => Self::Raw,
            video if SUPPORTED_VIDEO_EXTENSIONS.contains(&video) => Self::Video,
            _ => Self::Unknown,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
            Self::Gif => "GIF",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Tga => "TGA",
            Self::Qoi => "QOI",
            Self::Ico => "ICO",
            Self::Hdr => "HDR",
            Self::Pnm => "PNM",
            Self::Svg => "SVG",
            Self::Jxl => "JPEG XL",
            Self::Heic => "HEIC",
            Self::Avif => "AVIF",
            Self::Raw => "RAW",
            Self::Video => "Video",
            Self::Unknown => "Unknown",
        }
    }

    pub fn is_encodable_in_place(self) -> bool {
        matches!(
            self,
            Self::Png
                | Self::Jpeg
                | Self::WebP
                | Self::Gif
                | Self::Bmp
                | Self::Tiff
                | Self::Tga
                | Self::Qoi
                | Self::Pnm
        )
    }

    pub fn is_native_windows_wallpaper(self) -> bool {
        matches!(self, Self::Bmp | Self::Jpeg | Self::Png)
    }

    pub fn is_video(self) -> bool {
        matches!(self, Self::Video)
    }

    pub fn is_supported_extension(ext: &str) -> bool {
        !matches!(Self::from_extension(ext), Self::Unknown)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExifInfo {
    pub date_time_original: Option<String>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub exposure_time: Option<String>,
    pub f_number: Option<String>,
    pub iso: Option<String>,
    pub focal_length: Option<String>,
    pub orientation: ExifOrientation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaMetadata {
    pub path: PathBuf,
    pub file_size_bytes: u64,
    pub width: u32,
    pub height: u32,
    pub format: ImageFormatKind,
    pub bit_depth: u8,
    pub color_space: ColorSpaceKind,
    pub exif: ExifInfo,
    pub modified_timestamp_iso: Option<String>,
    pub is_animated: bool,
    pub frame_count: usize,
    pub is_read_only: bool,
}

impl MediaMetadata {
    pub fn display_date(&self) -> Option<(&str, bool)> {
        if let Some(exif_dt) = self
            .exif
            .date_time_original
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            return Some((exif_dt, true));
        }
        self.modified_timestamp_iso.as_deref().map(|ts| (ts, false))
    }

    pub fn format_system_time_utc(time: SystemTime) -> Option<String> {
        let dur = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        let secs = dur.as_secs();
        let days = secs / 86_400;
        let rem = secs % 86_400;
        let hour = rem / 3600;
        let minute = (rem % 3600) / 60;
        let second = rem % 60;
        let (year, month, day) = civil_from_days(days as i64);
        Some(format!(
            "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
        ))
    }
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: std::sync::Arc<[u8]>,
    pub metadata: MediaMetadata,
}

impl DecodedImage {
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }

    pub fn pixel_at(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = (y as usize)
            .checked_mul(self.width as usize)?
            .checked_add(x as usize)?
            .checked_mul(4)?;
        let end = idx.checked_add(4)?;
        self.rgba.get(idx..end).map(|s| [s[0], s[1], s[2], s[3]])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: std::sync::Arc<[u8]>,
    pub delay_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistogramData {
    pub red: [u32; 256],
    pub green: [u32; 256],
    pub blue: [u32; 256],
    pub luma: [u32; 256],
    pub total_pixels: u64,
}

impl Default for HistogramData {
    fn default() -> Self {
        Self {
            red: [0; 256],
            green: [0; 256],
            blue: [0; 256],
            luma: [0; 256],
            total_pixels: 0,
        }
    }
}

impl HistogramData {
    pub fn mean_luma(&self) -> f32 {
        if self.total_pixels == 0 {
            return 0.0;
        }
        let weighted: u64 = self
            .luma
            .iter()
            .enumerate()
            .map(|(bin, &count)| (bin as u64) * (count as u64))
            .sum();
        weighted as f32 / self.total_pixels as f32
    }

    pub fn peak_bin(&self) -> u8 {
        self.luma
            .iter()
            .enumerate()
            .max_by_key(|(_, &c)| c)
            .map(|(i, _)| i as u8)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoTrackInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub duration_ms: u64,
    pub frame_count: u64,
    pub codec_name: String,
    pub has_audio: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrameYuv {
    pub width: u32,
    pub height: u32,
    pub pts_ms: u64,
    pub y_plane: Vec<u8>,
    pub u_plane: Vec<u8>,
    pub v_plane: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MediaContent {
    Still(DecodedImage),
    Animated {
        frames: Vec<AnimationFrame>,
        metadata: MediaMetadata,
    },
    Video {
        track: VideoTrackInfo,
        poster_frame: Option<Box<DecodedImage>>,
        metadata: MediaMetadata,
    },
}

impl MediaContent {
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Still(img) => img.byte_len(),
            Self::Animated { frames, .. } => frames.iter().map(|f| f.rgba.len()).sum(),
            Self::Video { poster_frame, .. } => {
                poster_frame.as_deref().map_or(0, DecodedImage::byte_len)
            }
        }
    }

    pub fn frame_image(&self, frame_index: usize) -> Option<DecodedImage> {
        match self {
            Self::Still(img) => Some(img.clone()),
            Self::Animated { frames, metadata } => {
                let f = frames.get(frame_index).or_else(|| frames.first())?;
                let mut meta = metadata.clone();
                meta.width = f.width;
                meta.height = f.height;
                Some(DecodedImage {
                    width: f.width,
                    height: f.height,
                    rgba: f.rgba.clone(),
                    metadata: meta,
                })
            }
            Self::Video { poster_frame, .. } => poster_frame.as_deref().cloned(),
        }
    }

    pub fn primary_image(&self) -> Option<DecodedImage> {
        self.frame_image(0)
    }

    pub fn metadata(&self) -> Option<&MediaMetadata> {
        match self {
            Self::Still(img) => Some(&img.metadata),
            Self::Animated { metadata, .. } | Self::Video { metadata, .. } => Some(metadata),
        }
    }

    /// Whether the file is a video. A GIF too large to decode is `Self::Video` too, but keeps its
    /// own format.
    pub fn is_video(&self) -> bool {
        self.metadata().is_some_and(|m| m.format.is_video())
    }
}
