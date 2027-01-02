pub mod atomic_io;
pub mod color;
pub mod editor;
pub mod exif_meta;
pub mod extended;
pub mod histogram;
pub mod thumbnail;
pub mod video;

use crate::color::{convert_rgba_to_srgb_in_place, detect_color_space};
use crate::exif_meta::{apply_exif_orientation, parse_exif, parse_exif_raw};
use image::codecs::bmp::BmpEncoder;
use image::codecs::gif::{GifDecoder, GifEncoder};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{PngDecoder, PngEncoder};
use image::codecs::pnm::PnmEncoder;
use image::codecs::qoi::QoiEncoder;
use image::codecs::tga::TgaEncoder;
use image::codecs::tiff::TiffEncoder;
use image::codecs::webp::{WebPDecoder, WebPEncoder};
use image::{
    AnimationDecoder, ColorType, DynamicImage, ExtendedColorType, ImageDecoder,
    ImageEncoder as ImageCrateEncoder, ImageFormat, ImageReader,
};
use rv_domain::{
    AnimationFrame, AppError, ColorSpaceKind, DecodedImage, DomainResult, EncodeOptions,
    ImageEncoder, ImageFormatKind, MediaContent, MediaDecoder, MediaMetadata, VideoDecoder,
};
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

pub use atomic_io::{suggest_copy_path, validate_overwrite_target, write_atomic};
pub use color::{
    convert_rgba_to_srgb_in_place as normalize_color_space,
    detect_color_space as detect_icc_color_space,
};
pub use editor::{
    bake_edits, crop_rgba, flip_horizontal, flip_vertical, resize_rgba_simd, rotate_ccw, rotate_cw,
};
pub use extended::{EmbeddedRawPreviewDecoder, SimpleSvgDecoder};
pub use histogram::compute_histogram_rgba;
pub use thumbnail::generate_thumbnail;
pub use video::{
    nv12_to_rgba8, parse_ffprobe_output, yuv420p_to_rgba8, FfmpegCliVideoDecoder,
    SyntheticTestVideoDecoder,
};

const MAX_ANIMATION_TOTAL_BYTES: usize = 256 * 1024 * 1024;
const MAX_ANIMATION_FRAMES: usize = 10_000;
const ANIMATION_LIMIT: &str = "Animation exceeds memory or frame limit";

pub fn check_size(w: u32, h: u32) -> DomainResult<()> {
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 134_217_728 {
        return Err(AppError::InvalidEdit(format!(
            "Image dimensions {w} × {h} exceed the RGBA memory limit"
        )));
    }
    Ok(())
}

fn collect_bounded_animation_frames(
    frames: image::Frames<'_>,
    profile: Option<&[u8]>,
    color_space: ColorSpaceKind,
) -> Result<Vec<AnimationFrame>, String> {
    let mut result = Vec::new();
    let mut total = 0usize;
    for next in frames {
        let frame = match next {
            Ok(frame) => frame,
            Err(e) if result.is_empty() => return Err(format!("Invalid animation: {e}")),
            Err(e) => {
                tracing::warn!(error = %e, frames = result.len(), "animation ends early");
                break;
            }
        };
        let (num, den) = frame.delay().numer_denom_ms();
        // Browsers show frames without a usable delay for 100 ms, and authors rely on it.
        let delay_ms = match num / den.max(1) {
            ..=10 => 100,
            ms => ms,
        };
        let buffer = frame.into_buffer();
        let (width, height) = buffer.dimensions();
        let mut rgba = buffer.into_raw();
        total = total.saturating_add(rgba.len());
        if total > MAX_ANIMATION_TOTAL_BYTES || result.len() >= MAX_ANIMATION_FRAMES {
            return Err(ANIMATION_LIMIT.into());
        }
        convert_profile(&mut rgba, profile, color_space);
        result.push(AnimationFrame {
            width,
            height,
            rgba: rgba.into(),
            delay_ms,
        });
    }
    Ok(result)
}

/// Whether the decoded frames would exceed the limits. Counts them without decoding any.
fn gif_exceeds_limits(bytes: &[u8]) -> bool {
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let Ok(mut reader) = options.read_info(bytes) else {
        return false;
    };
    let canvas = usize::from(reader.width()) * usize::from(reader.height()) * 4;
    let mut frames = 0usize;
    while let Ok(Some(_)) = reader.next_frame_info() {
        frames += 1;
        if frames > MAX_ANIMATION_FRAMES
            || frames.saturating_mul(canvas) > MAX_ANIMATION_TOTAL_BYTES
        {
            return true;
        }
    }
    false
}

/// The frames of an animation, `None` for a still picture, or the reason why it can't be decoded.
fn try_decode_animated(
    format: ImageFormatKind,
    bytes: &[u8],
) -> Result<Option<(Vec<AnimationFrame>, ColorSpaceKind)>, String> {
    let err = |e: image::ImageError| format!("Invalid animation: {e}");
    macro_rules! decode {
        ($d:ident,$frames:expr) => {{
            let (w, h) = $d.dimensions();
            check_size(w, h).map_err(|e| e.to_string())?;
            if u64::from(w) * u64::from(h) * 4 > MAX_ANIMATION_TOTAL_BYTES as u64 {
                return Err(ANIMATION_LIMIT.into());
            }
            let profile = $d.icc_profile().ok().flatten();
            let color_space = profile
                .as_deref()
                .map(detect_color_space)
                .unwrap_or(ColorSpaceKind::Srgb);
            let frames =
                collect_bounded_animation_frames($frames, profile.as_deref(), color_space)?;
            if frames.is_empty() {
                return Err("Empty animation".into());
            }
            Ok(Some((frames, color_space)))
        }};
    }
    match format {
        ImageFormatKind::Gif => {
            let mut d = GifDecoder::new(Cursor::new(bytes)).map_err(err)?;
            decode!(d, d.into_frames())
        }
        ImageFormatKind::WebP => {
            let mut d = WebPDecoder::new(Cursor::new(bytes)).map_err(err)?;
            if !d.has_animation() {
                return Ok(None);
            }
            decode!(d, d.into_frames())
        }
        ImageFormatKind::Png => {
            let mut d = PngDecoder::new(Cursor::new(bytes)).map_err(err)?;
            if !d.is_apng().map_err(err)? {
                return Ok(None);
            }
            decode!(d, d.apng().map_err(err)?.into_frames())
        }
        _ => Ok(None),
    }
}

fn channel_bit_depth(color_type: ColorType) -> u8 {
    let channels = u16::from(color_type.channel_count()).max(1);
    (color_type.bits_per_pixel() / channels).max(8) as u8
}

fn rgba_to_rgb_packed(rgba: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((rgba.len() / 4) * 3);
    for px in rgba.as_chunks::<4>().0 {
        rgb.extend_from_slice(&px[..3]);
    }
    rgb
}

#[derive(Debug, Default)]
pub struct StandardImageDecoder;

impl MediaDecoder for StandardImageDecoder {
    fn name(&self) -> &'static str {
        "standard-image-decoder"
    }

    fn can_decode(&self, ext_hint: Option<&str>, header_bytes: &[u8]) -> bool {
        if ext_hint
            .map(ImageFormatKind::from_extension)
            .is_some_and(|fmt| {
                matches!(
                    fmt,
                    ImageFormatKind::Svg | ImageFormatKind::Raw | ImageFormatKind::Video
                )
            })
        {
            return false;
        }
        if image::guess_format(header_bytes).is_ok() {
            return true;
        }
        ext_hint
            .map(ImageFormatKind::from_extension)
            .is_some_and(|fmt| {
                !matches!(
                    fmt,
                    ImageFormatKind::Unknown
                        | ImageFormatKind::Svg
                        | ImageFormatKind::Heic
                        | ImageFormatKind::Avif
                        | ImageFormatKind::Jxl
                        | ImageFormatKind::Raw
                        | ImageFormatKind::Video
                )
            })
    }

    fn decode(&self, path: &Path, bytes: &[u8]) -> DomainResult<MediaContent> {
        let _span =
            tracing::debug_span!("decode_image", path = %path.display(), bytes = bytes.len())
                .entered();
        let format = detect_format(path, bytes);
        let mut exif = parse_exif(bytes);
        let fs_meta = fs::metadata(path).ok();
        let modified_timestamp_iso = fs_meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(MediaMetadata::format_system_time_utc);
        let is_read_only = fs_meta
            .as_ref()
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);

        let animation =
            try_decode_animated(format, bytes).map_err(|reason| AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason,
            })?;
        if let Some((mut anim_frames, color_space)) = animation {
            if exif.orientation != rv_domain::ExifOrientation::Normal {
                for frame in &mut anim_frames {
                    let (width, height, pixels) = apply_exif_orientation(
                        frame.width,
                        frame.height,
                        &frame.rgba,
                        exif.orientation,
                    );
                    frame.width = width;
                    frame.height = height;
                    frame.rgba = pixels.into();
                }
            }
            let (w, h) = (anim_frames[0].width, anim_frames[0].height);
            let metadata = MediaMetadata {
                path: path.to_path_buf(),
                file_size_bytes: bytes.len() as u64,
                width: w,
                height: h,
                format,
                bit_depth: 8,
                color_space,
                exif,
                modified_timestamp_iso,
                is_animated: true,
                frame_count: anim_frames.len(),
                is_read_only,
            };
            return Ok(MediaContent::Animated {
                frames: anim_frames,
                metadata,
            });
        }

        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?;
        if let Some(ext_fmt) = reader
            .format()
            .is_none()
            .then(|| to_decode_image_format(format))
            .flatten()
        {
            reader.set_format(ext_fmt);
        }

        let mut decoder = reader.into_decoder().map_err(|e| AppError::DecodeFailed {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        let (w, h) = decoder.dimensions();
        check_size(w, h)?;
        if decoder.total_bytes() > 512 * 1024 * 1024 {
            return Err(AppError::DecodeFailed {
                path: path.into(),
                reason: "Decoded source exceeds memory limit".into(),
            });
        }
        let bit_depth = channel_bit_depth(decoder.color_type());
        let profile = decoder.icc_profile().ok().flatten();
        let color_space = profile
            .as_deref()
            .map(detect_color_space)
            .unwrap_or(ColorSpaceKind::Srgb);
        if exif == rv_domain::ExifInfo::default() {
            if let Ok(Some(raw_exif)) = decoder.exif_metadata() {
                exif = parse_exif_raw(&raw_exif);
            }
        }

        let dyn_img = DynamicImage::from_decoder(decoder).map_err(|e| AppError::DecodeFailed {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;

        let raw_rgba = dyn_img.into_rgba8();
        let (width, height, mut rgba) = if exif.orientation == rv_domain::ExifOrientation::Normal {
            (raw_rgba.width(), raw_rgba.height(), raw_rgba.into_raw())
        } else {
            apply_exif_orientation(
                raw_rgba.width(),
                raw_rgba.height(),
                raw_rgba.as_raw(),
                exif.orientation,
            )
        };
        convert_profile(&mut rgba, profile.as_deref(), color_space);

        let frame_count = if format == ImageFormatKind::Tiff {
            let mut d = tiff::decoder::Decoder::new(Cursor::new(bytes)).map_err(|e| {
                AppError::DecodeFailed {
                    path: path.into(),
                    reason: e.to_string(),
                }
            })?;
            let mut count = 1;
            while d.more_images() {
                if count >= 10000 || d.next_image().is_err() {
                    return Err(AppError::DecodeFailed {
                        path: path.into(),
                        reason: "Invalid or excessive TIFF pages".into(),
                    });
                }
                count += 1;
            }
            count
        } else if format == ImageFormatKind::Ico && bytes.len() >= 6 {
            usize::from(u16::from_le_bytes([bytes[4], bytes[5]])).max(1)
        } else {
            1
        };
        let metadata = MediaMetadata {
            path: path.to_path_buf(),
            file_size_bytes: bytes.len() as u64,
            width,
            height,
            format,
            bit_depth,
            color_space,
            exif,
            modified_timestamp_iso,
            is_animated: false,
            frame_count,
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

#[derive(Debug, Default)]
pub struct StandardImageEncoder;

impl ImageEncoder for StandardImageEncoder {
    fn can_encode(&self, format: ImageFormatKind) -> bool {
        format.is_encodable_in_place()
    }

    fn encode(&self, image: &DecodedImage, options: EncodeOptions) -> DomainResult<Vec<u8>> {
        let _span = tracing::debug_span!(
            "encode_image",
            format = options.format.display_name(),
            width = image.width,
            height = image.height
        )
        .entered();

        if !self.can_encode(options.format) {
            return Err(AppError::FormatNotEncodable(
                options.format.display_name().to_string(),
            ));
        }

        let expected = (image.width as usize)
            .checked_mul(image.height as usize)
            .and_then(|n| n.checked_mul(4));
        if image.width == 0 || image.height == 0 || expected.is_none_or(|n| image.rgba.len() != n) {
            return Err(AppError::EncodeFailed {
                format: options.format.display_name().to_string(),
                reason: "pixel buffer length does not match dimensions".to_string(),
            });
        }

        let mut out = Vec::new();
        let map_err = |fmt: &str, e: image::ImageError| AppError::EncodeFailed {
            format: fmt.to_string(),
            reason: e.to_string(),
        };

        match options.format {
            ImageFormatKind::Png => {
                PngEncoder::new(&mut out)
                    .write_image(
                        &image.rgba,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| map_err("PNG", e))?;
            }
            ImageFormatKind::Jpeg => {
                let rgb = rgba_to_rgb_packed(&image.rgba);
                JpegEncoder::new_with_quality(&mut out, options.quality.clamp(1, 100))
                    .write_image(&rgb, image.width, image.height, ExtendedColorType::Rgb8)
                    .map_err(|e| map_err("JPEG", e))?;
            }
            ImageFormatKind::WebP => {
                WebPEncoder::new_lossless(&mut out)
                    .write_image(
                        &image.rgba,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| map_err("WebP", e))?;
            }
            ImageFormatKind::Gif => {
                GifEncoder::new(&mut out)
                    .write_image(
                        &image.rgba,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| map_err("GIF", e))?;
            }
            ImageFormatKind::Bmp => {
                BmpEncoder::new(&mut out)
                    .write_image(
                        &image.rgba,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| map_err("BMP", e))?;
            }
            ImageFormatKind::Tiff => {
                TiffEncoder::new(Cursor::new(&mut out))
                    .write_image(
                        &image.rgba,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| map_err("TIFF", e))?;
            }
            ImageFormatKind::Tga => {
                TgaEncoder::new(&mut out)
                    .write_image(
                        &image.rgba,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| map_err("TGA", e))?;
            }
            ImageFormatKind::Qoi => {
                QoiEncoder::new(&mut out)
                    .write_image(
                        &image.rgba,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| map_err("QOI", e))?;
            }
            ImageFormatKind::Pnm => {
                let rgb = rgba_to_rgb_packed(&image.rgba);
                PnmEncoder::new(&mut out)
                    .write_image(&rgb, image.width, image.height, ExtendedColorType::Rgb8)
                    .map_err(|e| map_err("PNM", e))?;
            }
            other => {
                return Err(AppError::FormatNotEncodable(
                    other.display_name().to_string(),
                ));
            }
        }

        Ok(out)
    }
}

#[derive(Default)]
pub struct CodecRegistry {
    decoders: Vec<Arc<dyn MediaDecoder>>,
    encoders: Vec<Arc<dyn ImageEncoder>>,
    video_decoders: Vec<Arc<dyn VideoDecoder>>,
}

impl std::fmt::Debug for CodecRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodecRegistry")
            .field("decoder_count", &self.decoders.len())
            .field("encoder_count", &self.encoders.len())
            .field("video_decoder_count", &self.video_decoders.len())
            .finish()
    }
}

impl CodecRegistry {
    pub fn with_defaults() -> Self {
        let mut reg = Self::default();
        reg.register_decoder(Arc::new(SimpleSvgDecoder));
        reg.register_decoder(Arc::new(EmbeddedRawPreviewDecoder));
        reg.register_decoder(Arc::new(StandardImageDecoder));
        reg.register_encoder(Arc::new(StandardImageEncoder));
        reg.register_video_decoder(Arc::new(FfmpegCliVideoDecoder::new()));
        reg
    }

    pub fn register_decoder(&mut self, decoder: Arc<dyn MediaDecoder>) {
        self.decoders.push(decoder);
    }

    pub fn register_encoder(&mut self, encoder: Arc<dyn ImageEncoder>) {
        self.encoders.push(encoder);
    }

    pub fn register_video_decoder(&mut self, decoder: Arc<dyn VideoDecoder>) {
        self.video_decoders.insert(0, decoder);
    }

    pub fn decode_bytes(&self, path: &Path, bytes: &[u8]) -> DomainResult<MediaContent> {
        let ext = path.extension().and_then(|e| e.to_str());
        let header = &bytes[..bytes.len().min(64)];
        for dec in &self.decoders {
            if dec.can_decode(ext, header) {
                return dec.decode(path, bytes);
            }
        }
        Err(AppError::UnsupportedFormat(
            ext.unwrap_or("unknown").to_string(),
        ))
    }

    pub fn decode_file(&self, path: &Path) -> DomainResult<MediaContent> {
        self.decode_with_preview(path, 0, |_| {})
    }

    /// Decode from one bounded read so both views use the same snapshot.
    pub fn decode_with_preview(
        &self,
        path: &Path,
        side: u16,
        preview: impl FnOnce(DecodedImage),
    ) -> DomainResult<MediaContent> {
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| ImageFormatKind::from_extension(e).is_video())
        {
            if !path.exists() {
                return Err(AppError::FileNotFound(path.to_path_buf()));
            }
            return self.decode_video_file(path);
        }
        let bytes = read_bounded(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AppError::FileNotFound(path.to_path_buf())
            } else {
                AppError::Io {
                    path: path.to_path_buf(),
                    reason: e.to_string(),
                }
            }
        })?;
        if side > 0 {
            if let Some(image) = scaled_jpeg(path, &bytes, side) {
                preview(image);
            }
        }
        // By content, not by name: nothing but a GIF may reach the video player below.
        if !matches!(image::guess_format(&bytes), Ok(ImageFormat::Gif)) {
            return self.decode_bytes(path, &bytes);
        }
        let decoded = if gif_exceeds_limits(&bytes) {
            Err(AppError::DecodeFailed {
                path: path.to_path_buf(),
                reason: ANIMATION_LIMIT.into(),
            })
        } else {
            self.decode_bytes(path, &bytes)
        };
        drop(bytes);
        // The video player reads the frames from disk as it goes.
        decoded.or_else(|error| {
            self.decode_with_video_player(path, ImageFormatKind::Gif)
                .map_err(|_| error)
        })
    }

    pub fn thumbnail_source(&self, path: &Path, side: u16) -> DomainResult<MediaContent> {
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(ImageFormatKind::from_extension)
            != Some(ImageFormatKind::Jpeg)
        {
            return self.decode_file(path);
        }
        let bytes = read_bounded(path).map_err(|e| AppError::Io {
            path: path.into(),
            reason: e.to_string(),
        })?;
        if let Some(img) = scaled_jpeg(path, &bytes, side) {
            return Ok(MediaContent::Still(img));
        }
        self.decode_bytes(path, &bytes)
    }

    pub fn decode_video_file(&self, path: &Path) -> DomainResult<MediaContent> {
        self.decode_with_video_player(path, ImageFormatKind::Video)
    }

    fn decode_with_video_player(
        &self,
        path: &Path,
        format: ImageFormatKind,
    ) -> DomainResult<MediaContent> {
        let fs_meta = fs::metadata(path).ok();
        let file_size_bytes = fs_meta.as_ref().map_or(0, fs::Metadata::len);
        let modified_timestamp_iso = fs_meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(MediaMetadata::format_system_time_utc);

        for vdec in &self.video_decoders {
            if vdec.can_decode_video(path) {
                let track = vdec.probe(path)?;
                let poster_frame = vdec.decode_frame_at(path, 0).ok().map(|yuv| {
                    let rgba = yuv420p_to_rgba8(&yuv);
                    Box::new(DecodedImage {
                        width: yuv.width,
                        height: yuv.height,
                        rgba: rgba.into(),
                        metadata: MediaMetadata {
                            path: path.to_path_buf(),
                            file_size_bytes,
                            width: yuv.width,
                            height: yuv.height,
                            format,
                            bit_depth: 8,
                            color_space: ColorSpaceKind::Srgb,
                            exif: rv_domain::ExifInfo::default(),
                            modified_timestamp_iso: modified_timestamp_iso.clone(),
                            is_animated: true,
                            frame_count: track.frame_count as usize,
                            is_read_only: true,
                        },
                    })
                });
                let metadata = MediaMetadata {
                    path: path.to_path_buf(),
                    file_size_bytes,
                    width: track.width,
                    height: track.height,
                    format,
                    bit_depth: 8,
                    color_space: ColorSpaceKind::Srgb,
                    exif: rv_domain::ExifInfo::default(),
                    modified_timestamp_iso,
                    is_animated: true,
                    frame_count: track.frame_count as usize,
                    is_read_only: true,
                };
                return Ok(MediaContent::Video {
                    track,
                    poster_frame,
                    metadata,
                });
            }
        }
        Err(AppError::UnsupportedFormat("video".into()))
    }

    pub fn decode_video_frame_rgba(
        &self,
        path: &Path,
        timestamp_ms: u64,
    ) -> DomainResult<DecodedImage> {
        for vdec in &self.video_decoders {
            if vdec.can_decode_video(path) {
                let frame = vdec.decode_frame_at(path, timestamp_ms)?;
                let rgba = yuv420p_to_rgba8(&frame);
                return Ok(DecodedImage {
                    width: frame.width,
                    height: frame.height,
                    rgba: rgba.into(),
                    metadata: MediaMetadata {
                        path: path.to_path_buf(),
                        file_size_bytes: 0,
                        width: frame.width,
                        height: frame.height,
                        format: ImageFormatKind::Video,
                        bit_depth: 8,
                        color_space: ColorSpaceKind::Srgb,
                        exif: rv_domain::ExifInfo::default(),
                        modified_timestamp_iso: None,
                        is_animated: true,
                        frame_count: 1,
                        is_read_only: true,
                    },
                });
            }
        }
        Err(AppError::UnsupportedFormat("video".into()))
    }

    pub fn encode(&self, image: &DecodedImage, options: EncodeOptions) -> DomainResult<Vec<u8>> {
        for enc in &self.encoders {
            if enc.can_encode(options.format) {
                return enc.encode(image, options);
            }
        }
        Err(AppError::FormatNotEncodable(
            options.format.display_name().to_string(),
        ))
    }

    pub fn save_edited_image(
        &self,
        source: &DecodedImage,
        stack: &rv_domain::EditStack,
        target_path: &Path,
        overwrite_guard: bool,
        quality: u8,
    ) -> DomainResult<DecodedImage> {
        self.save_checked(source, stack, target_path, overwrite_guard, quality, || {
            Ok(())
        })
    }

    pub fn save_checked(
        &self,
        source: &DecodedImage,
        stack: &rv_domain::EditStack,
        target_path: &Path,
        overwrite_guard: bool,
        quality: u8,
        verify: impl FnOnce() -> DomainResult<()>,
    ) -> DomainResult<DecodedImage> {
        let format = target_path
            .extension()
            .and_then(|e| e.to_str())
            .map(ImageFormatKind::from_extension)
            .filter(|f| *f != ImageFormatKind::Unknown)
            .ok_or_else(|| AppError::FormatNotEncodable(target_path.display().to_string()))?;

        if overwrite_guard {
            if source.metadata.is_animated
                || source.metadata.frame_count > 1
                || source.metadata.bit_depth > 8
                || !source.metadata.format.is_encodable_in_place()
                || source.metadata.format != format
            {
                return Err(AppError::FormatNotEncodable(format!(
                    "Animated {}",
                    format.display_name()
                )));
            }
            validate_overwrite_target(target_path, format)?;
        }

        let effective_quality =
            if format == ImageFormatKind::Jpeg && stack.is_lossless_jpeg_eligible() {
                quality.max(95)
            } else {
                quality
            };

        let mut baked = bake_edits(source, stack)?;
        let encoded = self.encode(
            &baked,
            EncodeOptions {
                format,
                quality: effective_quality,
            },
        )?;
        atomic_io::publish(target_path, &encoded, overwrite_guard, verify)?;
        baked.metadata.path = target_path.to_path_buf();
        baked.metadata.format = format;
        baked.metadata.file_size_bytes = encoded.len() as u64;
        baked.metadata.is_animated = false;
        baked.metadata.frame_count = 1;
        baked.metadata.is_read_only = false;
        Ok(baked)
    }
}

fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    const LIMIT: u64 = 512 * 1024 * 1024;
    let f = fs::File::open(path)?;
    let size = f.metadata()?.len();
    let fail = || std::io::Error::other("Encoded input exceeds memory limit");
    if size > LIMIT {
        return Err(fail());
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size as usize).map_err(|_| fail())?;
    f.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(fail());
    }
    Ok(bytes)
}

fn convert_profile(pixels: &mut [u8], icc: Option<&[u8]>, fallback: ColorSpaceKind) {
    if let Some(transform) = icc
        .and_then(|data| moxcms::ColorProfile::new_from_slice(data).ok())
        .and_then(|p| {
            p.create_in_place_transform_8bit(
                moxcms::Layout::Rgba,
                &moxcms::ColorProfile::new_srgb(),
                Default::default(),
            )
            .ok()
        })
    {
        if transform.transform(pixels).is_ok() {
            return;
        }
    }
    convert_rgba_to_srgb_in_place(pixels, fallback);
}

fn scaled_jpeg(path: &Path, bytes: &[u8], side: u16) -> Option<DecodedImage> {
    if !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return None;
    }
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    if info.width.max(info.height) < side.saturating_mul(2)
        || info.pixel_format != jpeg_decoder::PixelFormat::RGB24
    {
        return None;
    }
    let factor = side as f32 / info.width.max(info.height) as f32;
    let (w, h) = decoder
        .scale(
            ((info.width as f32 * factor).ceil() as u16).max(1),
            ((info.height as f32 * factor).ceil() as u16).max(1),
        )
        .ok()?;
    if w.max(h) > side.saturating_mul(2) {
        return None;
    }
    let rgb = decoder.decode().ok()?;
    let mut rgba = Vec::with_capacity(rgb.len() / 3 * 4);
    for p in rgb.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    let exif = parse_exif(bytes);
    let profile = decoder.icc_profile();
    let color_space = profile
        .as_deref()
        .map(detect_color_space)
        .unwrap_or(ColorSpaceKind::Srgb);
    convert_profile(&mut rgba, profile.as_deref(), color_space);
    let (width, height, rgba) = apply_exif_orientation(w.into(), h.into(), &rgba, exif.orientation);
    let (ow, oh) = if exif.orientation.swaps_dimensions() {
        (info.height, info.width)
    } else {
        (info.width, info.height)
    };
    Some(DecodedImage {
        width,
        height,
        rgba: rgba.into(),
        metadata: MediaMetadata {
            width: ow.into(),
            height: oh.into(),
            exif,
            color_space,
            path: path.into(),
            format: ImageFormatKind::Jpeg,
            bit_depth: 8,
            is_animated: false,
            is_read_only: true,
            frame_count: 1,
            modified_timestamp_iso: None,
            file_size_bytes: bytes.len() as u64,
        },
    })
}

fn detect_format(path: &Path, bytes: &[u8]) -> ImageFormatKind {
    if let Ok(guessed) = image::guess_format(bytes) {
        return match guessed {
            ImageFormat::Png => ImageFormatKind::Png,
            ImageFormat::Jpeg => ImageFormatKind::Jpeg,
            ImageFormat::WebP => ImageFormatKind::WebP,
            ImageFormat::Gif => ImageFormatKind::Gif,
            ImageFormat::Bmp => ImageFormatKind::Bmp,
            ImageFormat::Tiff => ImageFormatKind::Tiff,
            ImageFormat::Tga => ImageFormatKind::Tga,
            ImageFormat::Qoi => ImageFormatKind::Qoi,
            ImageFormat::Ico => ImageFormatKind::Ico,
            ImageFormat::Hdr => ImageFormatKind::Hdr,
            ImageFormat::Pnm => ImageFormatKind::Pnm,
            _ => ImageFormatKind::Unknown,
        };
    }
    path.extension()
        .and_then(|e| e.to_str())
        .map(ImageFormatKind::from_extension)
        .unwrap_or(ImageFormatKind::Unknown)
}

fn to_image_crate_format(kind: ImageFormatKind) -> Option<ImageFormat> {
    match kind {
        ImageFormatKind::Png => Some(ImageFormat::Png),
        ImageFormatKind::Jpeg => Some(ImageFormat::Jpeg),
        ImageFormatKind::WebP => Some(ImageFormat::WebP),
        ImageFormatKind::Gif => Some(ImageFormat::Gif),
        ImageFormatKind::Bmp => Some(ImageFormat::Bmp),
        ImageFormatKind::Tiff => Some(ImageFormat::Tiff),
        ImageFormatKind::Tga => Some(ImageFormat::Tga),
        ImageFormatKind::Qoi => Some(ImageFormat::Qoi),
        ImageFormatKind::Pnm => Some(ImageFormat::Pnm),
        _ => None,
    }
}

fn to_decode_image_format(kind: ImageFormatKind) -> Option<ImageFormat> {
    match kind {
        ImageFormatKind::Ico => Some(ImageFormat::Ico),
        ImageFormatKind::Hdr => Some(ImageFormat::Hdr),
        other => to_image_crate_format(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Frame, RgbaImage};
    use rv_domain::{EditOp, EditStack, ExifInfo, ExifOrientation, NormalizedRect, VideoFrameYuv};
    use std::path::PathBuf;
    use tempfile::tempdir;

    fn sample_image(w: u32, h: u32) -> DecodedImage {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[
                    ((x * 37) % 255) as u8,
                    ((y * 53) % 255) as u8,
                    (((x + y) * 19) % 255) as u8,
                    255,
                ]);
            }
        }
        DecodedImage {
            width: w,
            height: h,
            rgba: rgba.into(),
            metadata: MediaMetadata {
                path: PathBuf::from("sample.png"),
                file_size_bytes: (w * h * 4) as u64,
                width: w,
                height: h,
                format: ImageFormatKind::Png,
                bit_depth: 8,
                color_space: ColorSpaceKind::Srgb,
                exif: ExifInfo::default(),
                modified_timestamp_iso: None,
                is_animated: false,
                frame_count: 1,
                is_read_only: false,
            },
        }
    }

    #[test]
    fn reject_lossy_overwrite_and_existing_copy_destination() {
        let reg = CodecRegistry::with_defaults();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("existing.png");
        let mut img = sample_image(4, 4);
        img.metadata.format = ImageFormatKind::Png;
        std::fs::write(&path, b"original").unwrap();
        for (depth, frames) in [(16, 1), (8, 2)] {
            img.metadata.bit_depth = depth;
            img.metadata.frame_count = frames;
            assert!(reg
                .save_edited_image(&img, &rv_domain::EditStack::new(), &path, true, 90)
                .is_err());
            assert!(reg
                .save_edited_image(&img, &rv_domain::EditStack::new(), &path, false, 90)
                .is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"original");
        }
    }

    #[test]
    fn scaled_jpeg_preview_preserves_source_dimensions_and_pixels() {
        let reg = CodecRegistry::with_defaults();
        let img = sample_image(2048, 1024);
        let encoded = reg
            .encode(
                &img,
                EncodeOptions {
                    format: ImageFormatKind::Jpeg,
                    quality: 90,
                },
            )
            .unwrap();
        let preview = scaled_jpeg(Path::new("source.jpg"), &encoded, 512).unwrap();
        assert_eq!(
            (preview.metadata.width, preview.metadata.height),
            (2048, 1024)
        );
        assert_eq!((preview.width, preview.height), (512, 256));
        assert_eq!(preview.rgba.len(), 512 * 256 * 4);
    }

    #[test]
    fn roundtrip_all_encodable_formats_and_animated_gif() {
        let reg = CodecRegistry::with_defaults();
        let img = sample_image(16, 12);
        let formats = [
            (ImageFormatKind::Png, "test.png"),
            (ImageFormatKind::Jpeg, "test.jpg"),
            (ImageFormatKind::WebP, "test.webp"),
            (ImageFormatKind::Gif, "test.gif"),
            (ImageFormatKind::Bmp, "test.bmp"),
            (ImageFormatKind::Tiff, "test.tiff"),
            (ImageFormatKind::Tga, "test.tga"),
            (ImageFormatKind::Qoi, "test.qoi"),
            (ImageFormatKind::Pnm, "test.ppm"),
        ];
        for (fmt, name) in formats {
            let encoded = reg
                .encode(
                    &img,
                    EncodeOptions {
                        format: fmt,
                        quality: 95,
                    },
                )
                .unwrap();
            let decoded = reg.decode_bytes(Path::new(name), &encoded).unwrap();
            let primary = decoded.primary_image().unwrap();
            assert_eq!((primary.width, primary.height), (16, 12));
        }

        let mut gif_bytes = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut gif_bytes);
            for idx in 0..3u8 {
                let buf = RgbaImage::from_pixel(8, 8, image::Rgba([idx * 80, 10, 20, 255]));
                enc.encode_frame(Frame::from_parts(
                    buf,
                    0,
                    0,
                    Delay::from_numer_denom_ms(100, 1),
                ))
                .unwrap();
            }
        }
        let anim = reg.decode_bytes(Path::new("anim.gif"), &gif_bytes).unwrap();
        assert!(matches!(anim, MediaContent::Animated { frames, .. } if frames.len() == 3));
    }

    #[test]
    fn icc_color_management_histogram_thumbnails_svg_raw_and_video() {
        assert_eq!(detect_color_space(b"Display P3"), ColorSpaceKind::DisplayP3);
        // UTF-16BE ICC v4 mluc description ("Display P3")
        let utf16be_p3: Vec<u8> = b"Display P3".iter().flat_map(|&b| [0u8, b]).collect();
        assert_eq!(detect_color_space(&utf16be_p3), ColorSpaceKind::DisplayP3);

        let mut lin = [128u8, 128, 128, 255];
        convert_rgba_to_srgb_in_place(&mut lin, ColorSpaceKind::LinearRgb);
        assert!(lin[0] > 180);

        let img = sample_image(64, 32);
        assert_eq!(compute_histogram_rgba(&img.rgba).total_pixels, 64 * 32);
        let thumb = generate_thumbnail(&img, 32).unwrap();
        assert_eq!((thumb.width, thumb.height), (32, 16));

        let reg = CodecRegistry::with_defaults();
        let svg = br##"<svg width="20" height="10"><rect x="0" y="0" width="20" height="10" fill="#ff0000"/><circle cx="10" cy="5" r="3" fill="#00ff00"/></svg>"##;
        let svg_img = reg
            .decode_bytes(Path::new("icon.svg"), svg)
            .unwrap()
            .primary_image()
            .unwrap();
        assert_eq!(svg_img.pixel_at(10, 5), Some([0, 255, 0, 255]));

        // SVG z-order, attribute boundaries (stroke-width != width), and viewBox scaling
        let svg2 = br##"<svg viewBox='0 0 10 10'><circle cx='5' cy='5' r='5' fill='#0f0'/><rect stroke-width='99' x='0' y='0' width='10' height='10' fill='#0000ff'/></svg>"##;
        let svg2_img = reg
            .decode_bytes(Path::new("layered.svg"), svg2)
            .unwrap()
            .primary_image()
            .unwrap();
        assert_eq!((svg2_img.width, svg2_img.height), (10, 10));
        assert_eq!(svg2_img.pixel_at(5, 5), Some([0, 0, 255, 255]));

        // RAW preview containing an APP1 EXIF segment with an inner JPEG thumbnail (FF D8..FF D9)
        let jpeg = reg
            .encode(
                &sample_image(12, 8),
                EncodeOptions {
                    format: ImageFormatKind::Jpeg,
                    quality: 90,
                },
            )
            .unwrap();
        let inner_thumb = reg
            .encode(
                &sample_image(2, 2),
                EncodeOptions {
                    format: ImageFormatKind::Jpeg,
                    quality: 80,
                },
            )
            .unwrap();
        let mut jpeg_with_app1_thumb = Vec::new();
        jpeg_with_app1_thumb.extend_from_slice(&jpeg[..2]); // FF D8
        let app1_len = (inner_thumb.len() + 2) as u16;
        jpeg_with_app1_thumb.extend_from_slice(&[0xFF, 0xE1]);
        jpeg_with_app1_thumb.extend_from_slice(&app1_len.to_be_bytes());
        jpeg_with_app1_thumb.extend_from_slice(&inner_thumb);
        jpeg_with_app1_thumb.extend_from_slice(&jpeg[2..]);

        let mut fake_raw = vec![0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00];
        fake_raw.extend_from_slice(&jpeg_with_app1_thumb);
        let raw_img = reg
            .decode_bytes(Path::new("shot.dng"), &fake_raw)
            .unwrap()
            .primary_image()
            .unwrap();
        assert_eq!((raw_img.width, raw_img.height), (12, 8));

        // FFprobe key=value parser with missing stream duration + format duration fallback + rational fps
        let ffprobe_out = "[STREAM]\ncodec_name=vp9\ncodec_type=video\nwidth=1280\nheight=720\navg_frame_rate=30000/1001\nduration=N/A\n[/STREAM]\n[STREAM]\ncodec_type=audio\n[/STREAM]\n[FORMAT]\nduration=12.500000\n[/FORMAT]\n";
        let track = parse_ffprobe_output(ffprobe_out, Path::new("clip.webm")).unwrap();
        assert_eq!((track.width, track.height), (1280, 720));
        assert!((track.fps - 29.97003).abs() < 0.01);
        assert_eq!(track.duration_ms, 12_500);
        assert!(track.has_audio);

        let frame = VideoFrameYuv {
            width: 4,
            height: 4,
            pts_ms: 100,
            y_plane: vec![235; 16],
            u_plane: vec![128; 4],
            v_plane: vec![128; 4],
        };
        assert!(yuv420p_to_rgba8(&frame)[0] >= 250);
        assert_eq!(
            nv12_to_rgba8(4, 4, &[16; 16], &[128; 8])[0..4],
            [0, 0, 0, 255]
        );

        let dir = tempdir().unwrap();
        let mp4 = dir.path().join("clip.mp4");
        fs::write(&mp4, b"synthetic").unwrap();
        let mut vreg = CodecRegistry::with_defaults();
        vreg.register_video_decoder(Arc::new(SyntheticTestVideoDecoder::default()));
        assert!(matches!(
            vreg.decode_file(&mp4).unwrap(),
            MediaContent::Video { .. }
        ));
        assert_eq!(vreg.decode_video_frame_rgba(&mp4, 250).unwrap().width, 16);

        let file_path = dir.path().join("photo.png");
        let mut stack = EditStack::new();
        stack.push(EditOp::RotateCw).unwrap();
        stack
            .push(EditOp::Crop(
                NormalizedRect::new(0.0, 0.0, 0.5, 0.5).unwrap(),
            ))
            .unwrap();
        let saved = reg
            .save_edited_image(&sample_image(12, 8), &stack, &file_path, true, 92)
            .unwrap();
        assert_eq!((saved.width, saved.height), (4, 6));
        assert_eq!(saved.metadata.path, file_path);
        assert!(saved.metadata.file_size_bytes > 0);
        assert!(suggest_copy_path(&file_path).ends_with("photo_edited.png"));
        assert!(validate_overwrite_target(Path::new("a.svg"), ImageFormatKind::Svg).is_err());

        // Animated overwrite guard rejects flattening animated media in place
        let mut anim_img = sample_image(4, 4);
        anim_img.metadata.is_animated = true;
        anim_img.metadata.format = ImageFormatKind::Gif;
        assert!(matches!(
            reg.save_edited_image(
                &anim_img,
                &EditStack::new(),
                &dir.path().join("a.gif"),
                true,
                92
            ),
            Err(AppError::FormatNotEncodable(_))
        ));

        // Malformed pixel buffer is rejected cleanly without panicking
        let mut bad_img = sample_image(4, 4);
        bad_img.rgba = bad_img.rgba[..8].into();
        assert!(bake_edits(&bad_img, &EditStack::new()).is_err());

        for tag in 1..=8 {
            let orient = ExifOrientation::from_exif_tag(tag);
            let (w, h, buf) = apply_exif_orientation(6, 4, &sample_image(6, 4).rgba, orient);
            assert_eq!(buf.len(), (w * h * 4) as usize);
        }
    }

    fn crc32_ieee(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                if (crc & 1) != 0 {
                    crc = (crc >> 1) ^ 0xEDB8_8320;
                } else {
                    crc >>= 1;
                }
            }
        }
        !crc
    }

    fn png_chunk(tag: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + payload.len());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&tag);
        out.extend_from_slice(payload);
        let crc = crc32_ieee(&out[4..]);
        out.extend_from_slice(&crc.to_be_bytes());
        out
    }

    fn zlib_stored(raw: &[u8]) -> Vec<u8> {
        assert!(raw.len() <= u16::MAX as usize);
        let len = raw.len() as u16;
        let mut out = Vec::with_capacity(raw.len() + 11);
        out.extend_from_slice(&[0x78, 0x01, 0x01]);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(raw);
        let mut s1 = 1u32;
        let mut s2 = 0u32;
        for &b in raw {
            s1 = (s1 + u32::from(b)) % 65_521;
            s2 = (s2 + s1) % 65_521;
        }
        out.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
        out
    }

    fn extract_png_idat(png: &[u8]) -> Vec<u8> {
        let mut pos = 8usize;
        let mut idat = Vec::new();
        while pos + 12 <= png.len() {
            let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
            let tag = &png[pos + 4..pos + 8];
            let data = &png[pos + 8..pos + 8 + len];
            if tag == b"IDAT" {
                idat.extend_from_slice(data);
            }
            pos += 12 + len;
        }
        idat
    }

    fn extract_webp_chunk(webp: &[u8], wanted: &[u8; 4]) -> Vec<u8> {
        let mut pos = 12usize;
        while pos + 8 <= webp.len() {
            let tag = &webp[pos..pos + 4];
            let len = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let padded = len + (len & 1);
            if tag == wanted {
                return webp[pos..pos + 8 + padded].to_vec();
            }
            pos += 8 + padded;
        }
        panic!("missing WebP chunk {:?}", wanted);
    }

    /// A GIF of one-pixel frames, one for each delay in hundredths of a second.
    fn tiny_gif(delays: impl IntoIterator<Item = u16>) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut enc = gif::Encoder::new(&mut bytes, 1, 1, &[0, 0, 0, 255, 255, 255]).unwrap();
        for (i, delay) in delays.into_iter().enumerate() {
            let mut frame = gif::Frame::from_indexed_pixels(1, 1, [(i % 2) as u8], None);
            frame.delay = delay;
            enc.write_frame(&frame).unwrap();
        }
        drop(enc);
        bytes
    }

    /// Accepts any file like libmpv, which plays GIFs too.
    #[derive(Debug)]
    struct AnyFileVideoDecoder {
        plays: bool,
    }

    impl VideoDecoder for AnyFileVideoDecoder {
        fn name(&self) -> &'static str {
            "any-file"
        }
        fn can_decode_video(&self, _: &Path) -> bool {
            true
        }
        fn probe(&self, _: &Path) -> DomainResult<rv_domain::VideoTrackInfo> {
            if self.plays {
                Ok(SyntheticTestVideoDecoder::default().track)
            } else {
                Err(AppError::UnsupportedFormat("video".into()))
            }
        }
        fn decode_frame_at(&self, _: &Path, _: u64) -> DomainResult<VideoFrameYuv> {
            Err(AppError::UnsupportedFormat("frames".into()))
        }
    }

    #[test]
    fn gifs_keep_browser_timing_and_play_up_to_a_damaged_end() {
        let reg = CodecRegistry::with_defaults();
        let delays = |bytes: &[u8]| match reg.decode_bytes(Path::new("a.gif"), bytes) {
            Ok(MediaContent::Animated { frames, .. }) => {
                frames.iter().map(|f| f.delay_ms).collect::<Vec<_>>()
            }
            other => panic!("{other:?}"),
        };
        let gif = tiny_gif([0, 1, 2, 50]);
        assert_eq!(delays(&gif), [100, 100, 20, 500]);

        assert_eq!(gif.last(), Some(&b';'));
        assert_eq!(delays(&gif[..gif.len() - 1]), [100, 100, 20, 500]);
        assert_eq!(delays(&gif[..gif.len() - 4]), [100, 100, 20]);

        let error = reg.decode_bytes(Path::new("a.gif"), &gif[..20]);
        assert!(
            matches!(error, Err(AppError::DecodeFailed { .. })),
            "{error:?}"
        );
    }

    #[test]
    fn gifs_over_the_limit_go_to_the_video_player() {
        let dir = tempdir().unwrap();
        let (small, large) = (dir.path().join("small.gif"), dir.path().join("large.gif"));
        fs::write(&small, tiny_gif([10, 10])).unwrap();
        fs::write(&large, tiny_gif((0..=MAX_ANIMATION_FRAMES).map(|_| 10))).unwrap();

        let mut reg = CodecRegistry::with_defaults();
        reg.register_video_decoder(Arc::new(AnyFileVideoDecoder { plays: true }));
        assert!(matches!(
            reg.decode_file(&small),
            Ok(MediaContent::Animated { .. })
        ));
        let content = reg.decode_file(&large).unwrap();
        assert!(matches!(content, MediaContent::Video { .. }) && !content.is_video());
        assert_eq!(content.metadata().unwrap().format, ImageFormatKind::Gif);
        let playlist = dir.path().join("playlist.gif");
        fs::write(&playlist, "#EXTM3U\nhttp://127.0.0.1/a.ts\n").unwrap();
        assert!(reg.decode_file(&playlist).is_err());

        reg.register_video_decoder(Arc::new(AnyFileVideoDecoder { plays: false }));
        let error = reg.decode_file(&large);
        assert!(
            matches!(&error, Err(AppError::DecodeFailed { reason, .. }) if reason == ANIMATION_LIMIT),
            "{error:?}"
        );
    }

    #[test]
    fn compressed_png_iccp_apng_and_animated_webp_decode() {
        let reg = CodecRegistry::with_defaults();
        let mut img1 = sample_image(4, 4);
        Arc::make_mut(&mut img1.rgba)
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|px| px.copy_from_slice(&[240, 20, 20, 255]));
        let mut img2 = sample_image(4, 4);
        Arc::make_mut(&mut img2.rgba)
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|px| px.copy_from_slice(&[20, 20, 240, 255]));

        let png1 = reg
            .encode(
                &img1,
                EncodeOptions {
                    format: ImageFormatKind::Png,
                    quality: 95,
                },
            )
            .unwrap();
        let png2 = reg
            .encode(
                &img2,
                EncodeOptions {
                    format: ImageFormatKind::Png,
                    quality: 95,
                },
            )
            .unwrap();

        // 1) Compressed PNG iCCP chunk with Display P3 profile
        let mut iccp_payload = Vec::new();
        iccp_payload.extend_from_slice(b"Display P3\0");
        iccp_payload.push(0); // zlib compression method
        iccp_payload.extend_from_slice(&zlib_stored(b"ICC Display P3 profile data"));
        let mut png_with_iccp = Vec::new();
        png_with_iccp.extend_from_slice(&png1[..33]); // signature (8) + IHDR chunk (25)
        png_with_iccp.extend_from_slice(&png_chunk(*b"iCCP", &iccp_payload));
        png_with_iccp.extend_from_slice(&png1[33..]);
        let decoded_p3 = reg
            .decode_bytes(Path::new("p3.png"), &png_with_iccp)
            .unwrap();
        assert_eq!(
            decoded_p3.metadata().unwrap().color_space,
            ColorSpaceKind::DisplayP3
        );

        // 2) Multi-frame APNG (2 frames)
        let idat1 = extract_png_idat(&png1);
        let idat2 = extract_png_idat(&png2);
        let mut actl = Vec::new();
        actl.extend_from_slice(&2u32.to_be_bytes());
        actl.extend_from_slice(&0u32.to_be_bytes());
        let make_fctl = |seq: u32| -> Vec<u8> {
            let mut b = Vec::with_capacity(26);
            b.extend_from_slice(&seq.to_be_bytes());
            b.extend_from_slice(&4u32.to_be_bytes());
            b.extend_from_slice(&4u32.to_be_bytes());
            b.extend_from_slice(&0u32.to_be_bytes());
            b.extend_from_slice(&0u32.to_be_bytes());
            b.extend_from_slice(&80u16.to_be_bytes());
            b.extend_from_slice(&1000u16.to_be_bytes());
            b.push(0);
            b.push(0);
            b
        };
        let mut fdat = Vec::with_capacity(4 + idat2.len());
        fdat.extend_from_slice(&2u32.to_be_bytes());
        fdat.extend_from_slice(&idat2);
        let mut apng = Vec::new();
        apng.extend_from_slice(&png1[..33]);
        apng.extend_from_slice(&png_chunk(*b"acTL", &actl));
        apng.extend_from_slice(&png_chunk(*b"fcTL", &make_fctl(0)));
        apng.extend_from_slice(&png_chunk(*b"IDAT", &idat1));
        apng.extend_from_slice(&png_chunk(*b"fcTL", &make_fctl(1)));
        apng.extend_from_slice(&png_chunk(*b"fdAT", &fdat));
        apng.extend_from_slice(&png_chunk(*b"IEND", &[]));
        let decoded_apng = reg.decode_bytes(Path::new("anim.apng"), &apng).unwrap();
        assert!(matches!(
            decoded_apng,
            MediaContent::Animated { ref frames, .. } if frames.len() == 2
        ));

        // 3) Multi-frame animated WebP (2 frames)
        let webp1 = reg
            .encode(
                &img1,
                EncodeOptions {
                    format: ImageFormatKind::WebP,
                    quality: 95,
                },
            )
            .unwrap();
        let webp2 = reg
            .encode(
                &img2,
                EncodeOptions {
                    format: ImageFormatKind::WebP,
                    quality: 95,
                },
            )
            .unwrap();
        let vp8l_1 = extract_webp_chunk(&webp1, b"VP8L");
        let vp8l_2 = extract_webp_chunk(&webp2, b"VP8L");
        let make_riff_chunk = |tag: &[u8; 4], payload: &[u8]| -> Vec<u8> {
            let mut c = Vec::with_capacity(8 + payload.len() + 1);
            c.extend_from_slice(tag);
            c.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            c.extend_from_slice(payload);
            if payload.len() % 2 == 1 {
                c.push(0);
            }
            c
        };
        let vp8x = make_riff_chunk(b"VP8X", &[0x12, 0, 0, 0, 3, 0, 0, 3, 0, 0]);
        let anim = make_riff_chunk(b"ANIM", &[0, 0, 0, 0, 0, 0]);
        let make_anmf = |sub: &[u8]| -> Vec<u8> {
            let mut p = Vec::with_capacity(16 + sub.len());
            p.extend_from_slice(&[0, 0, 0, 0, 0, 0, 3, 0, 0, 3, 0, 0, 100, 0, 0, 0x02]);
            p.extend_from_slice(sub);
            make_riff_chunk(b"ANMF", &p)
        };
        let anmf1 = make_anmf(&vp8l_1);
        let anmf2 = make_anmf(&vp8l_2);
        let riff_body_len = 4 + vp8x.len() + anim.len() + anmf1.len() + anmf2.len();
        let mut anim_webp = Vec::with_capacity(8 + riff_body_len);
        anim_webp.extend_from_slice(b"RIFF");
        anim_webp.extend_from_slice(&(riff_body_len as u32).to_le_bytes());
        anim_webp.extend_from_slice(b"WEBP");
        anim_webp.extend_from_slice(&vp8x);
        anim_webp.extend_from_slice(&anim);
        anim_webp.extend_from_slice(&anmf1);
        anim_webp.extend_from_slice(&anmf2);
        let decoded_webp = reg
            .decode_bytes(Path::new("anim.webp"), &anim_webp)
            .unwrap();
        assert!(matches!(
            decoded_webp,
            MediaContent::Animated { ref frames, .. } if frames.len() == 2
        ));
    }

    #[test]
    fn supported_image_extensions_are_accepted_by_default_decoders() {
        let reg = CodecRegistry::with_defaults();
        for &ext in ImageFormatKind::supported_image_extensions() {
            assert!(
                reg.decoders.iter().any(|d| d.can_decode(Some(ext), &[])),
                "supported image extension .{ext} has no matching decoder in CodecRegistry::with_defaults()"
            );
        }
    }
}
