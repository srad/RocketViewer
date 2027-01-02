pub mod edit;
pub mod error;
pub mod media;
pub mod natural_sort;
pub mod navigation;
pub mod ports;
pub mod viewport;

pub use edit::{CropAspectPreset, EditOp, EditStack, NormalizedRect, ResizeDraft};
pub use error::{AppError, DomainResult};
pub use media::{
    AnimationFrame, ColorSpaceKind, DecodedImage, ExifInfo, ExifOrientation, HistogramData,
    ImageFormatKind, MediaContent, MediaMetadata, VideoFrameYuv, VideoTrackInfo,
    SUPPORTED_IMAGE_EXTENSIONS,
};
pub use natural_sort::natural_cmp;
pub use navigation::{
    GuardOutcome, GuardResolution, NavigationGuard, PendingAction, UnsavedDecision,
};
pub use ports::{
    CachedThumbnail, DirectoryNavigator, EncodeOptions, FavoritesRepository, FsChangeEvent,
    ImageEncoder, Localizer, MediaDecoder, PlatformShell, PlaybackPositions, ThumbnailCache,
    VideoDecoder, ViewportRenderParams, ViewportRenderer, WallpaperStyle,
};
pub use viewport::{
    AppMode, BackdropMode, LibrarySortBy, PlaybackSpeed, ThemeMode, ZoomMode, ZoomState, ZoomView,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn edit_stack_crop_presets_and_resize_draft() {
        let mut stack = EditStack::new();
        stack.push(EditOp::RotateCw).unwrap();
        stack.push(EditOp::FlipHorizontal).unwrap();
        assert_eq!(stack.undo(), Some(EditOp::FlipHorizontal));
        assert!(stack.can_redo());
        assert_eq!(stack.redo(), Some(EditOp::FlipHorizontal));
        stack.clear();
        assert!(stack.is_empty());

        for preset in [
            CropAspectPreset::Free,
            CropAspectPreset::Square1x1,
            CropAspectPreset::Ratio4x3,
            CropAspectPreset::Ratio16x9,
            CropAspectPreset::Original,
        ] {
            let r = preset.centered_rect(1920, 1080);
            assert!(NormalizedRect::new(r.x, r.y, r.width, r.height).is_ok());
        }

        let mut draft = ResizeDraft::from_dimensions(2000, 1000);
        draft.set_width(1000, 2000, 1000);
        assert_eq!((draft.width, draft.height), (1000, 500));
        draft.set_height(250, 2000, 1000);
        assert_eq!((draft.width, draft.height), (500, 250));
        draft.set_percent(200.0, 2000, 1000);
        assert_eq!((draft.width, draft.height), (4000, 2000));
    }

    #[test]
    fn histogram_guard_zoom_exif_and_errors() {
        let mut h = HistogramData::default();
        h.luma[100] = 2;
        h.luma[200] = 2;
        h.total_pixels = 4;
        assert!((h.mean_luma() - 150.0).abs() < 1e-4);
        assert!(h.peak_bin() == 100 || h.peak_bin() == 200);

        assert_eq!(
            PlaybackSpeed::Half.cycle().cycle().cycle().cycle(),
            PlaybackSpeed::Half
        );
        assert_eq!(ThemeMode::System.cycle().cycle().cycle(), ThemeMode::System);
        assert!(ImageFormatKind::from_extension("mp4").is_video());

        let mut guard = NavigationGuard::new();
        assert_eq!(
            guard.intercept(PendingAction::LastImage, true),
            GuardOutcome::PromptUser(PendingAction::LastImage)
        );
        assert_eq!(
            guard.resolve(UnsavedDecision::DiscardChanges),
            Some(GuardResolution::DiscardThenExecute(
                PendingAction::LastImage
            ))
        );

        let mut z = ZoomState::default();
        let before = z.view(1000, 1000, 1000.0, 1000.0, 1.0);
        z.zoom_at(3.0, 0.75, 0.25, 1000, 1000, 1000.0, 1000.0, 1.0);
        let after = z.view(1000, 1000, 1000.0, 1000.0, 1.0);
        assert!(z.use_nearest_neighbor(after.scale));
        assert!(!z.use_nearest_neighbor(before.scale));

        // On the way, the pixel under the cursor stays there and the scale grows evenly.
        let pixel_at_cursor = |view: ZoomView| {
            let pixel = |cursor: f32, pan: f32| 0.5 + (cursor - 0.5 - pan) / view.scale;
            (pixel(0.75, view.pan_x), pixel(0.25, view.pan_y))
        };
        for (k, scale) in [(0.0, 1.0), (0.5, 3f32.sqrt()), (1.0, 3.0)] {
            let view = before.approach(after, k);
            let (x, y) = pixel_at_cursor(view);
            assert!((view.scale - scale).abs() < 1e-5, "{view:?}");
            assert!((x - 0.75).abs() < 1e-5 && (y - 0.25).abs() < 1e-5);
        }
        assert_eq!(before.approach(after, 1.0), after);
        let moved = ZoomView {
            pan_x: 0.5,
            ..before
        };
        assert_eq!(moved.approach(before, 0.5).pan_x, 0.25);

        // Only videos grow to fit the window, up to the largest zoom, and they stay smooth.
        let picture = ZoomState::default();
        let video = ZoomState {
            is_video: true,
            ..picture
        };
        assert_eq!(picture.effective_scale(320, 240, 1280., 720., 1.), 1.);
        assert_eq!(video.effective_scale(320, 240, 1280., 720., 1.), 3.);
        assert!(picture.use_nearest_neighbor(3.) && !video.use_nearest_neighbor(3.));
        assert_eq!(video.effective_scale(2560, 1440, 1280., 720., 1.), 0.5);
        assert_eq!(video.effective_scale(2, 2, 1280., 720., 1.), 32.);

        for tag in 1..=8 {
            let o = ExifOrientation::from_exif_tag(tag);
            let (nx, ny) = o.map_pixel(1, 2, 10, 8);
            if o.swaps_dimensions() {
                assert!(nx < 8 && ny < 10);
            } else {
                assert!(nx < 10 && ny < 8);
            }
        }
        let iso =
            MediaMetadata::format_system_time_utc(UNIX_EPOCH + Duration::from_secs(1_767_225_600));
        assert_eq!(iso.as_deref(), Some("2026-01-01 00:00:00"));
        assert!(AppError::FileNotFound(PathBuf::from("a"))
            .i18n_key()
            .starts_with("err-"));
    }

    #[test]
    fn compose_uv_transform_negative_crop_nan_guards_pan_and_natural_cmp() {
        // Negative origin clips left/top edge instead of shifting the rect
        let clipped = NormalizedRect::new(-0.2, -0.1, 0.5, 0.4).unwrap();
        assert!((clipped.x - 0.0).abs() < 1e-6);
        assert!((clipped.y - 0.0).abs() < 1e-6);
        assert!((clipped.width - 0.3).abs() < 1e-6);
        assert!((clipped.height - 0.3).abs() < 1e-6);
        assert!(NormalizedRect::new(-0.5, 0.0, 0.2, 0.5).is_err());

        // ResizeDraft NaN guard
        let mut draft = ResizeDraft::from_dimensions(800, 600);
        draft.set_percent(f32::NAN, 800, 600);
        assert_eq!((draft.width, draft.height), (800, 600));
        assert!(draft.percent.is_finite());

        // EditStack::map_pixel_dihedral & ExifOrientation zero/oob guards
        let mut dihedral_stack = EditStack::new();
        dihedral_stack.push(EditOp::RotateCw).unwrap();
        assert_eq!(dihedral_stack.map_pixel_dihedral(0, 0, 0, 0), None);
        assert_eq!(dihedral_stack.map_pixel_dihedral(4, 0, 4, 4), None);
        assert_eq!(ExifOrientation::Rotate90Cw.map_pixel(0, 0, 0, 0), (0, 0));

        // compose_uv_transform preserves dihedral orientation across crops & resizes
        let mut stack = EditStack::new();
        stack.push(EditOp::RotateCw).unwrap();
        stack
            .push(EditOp::Crop(
                NormalizedRect::new(0.25, 0.0, 0.5, 0.5).unwrap(),
            ))
            .unwrap();
        stack
            .push(EditOp::Resize {
                width: 100,
                height: 100,
                preserve_aspect: false,
            })
            .unwrap();
        let (rect, rot, flip_h) = stack.compose_uv_transform(8, 4);
        assert_eq!((rot, flip_h), (1, false));
        assert!(rect[2] > 0.0 && rect[3] > 0.0);

        // ZoomState high-zoom pan bounds and NaN guards
        let mut z = ZoomState::default();
        z.pan_by(20.0, -30.0);
        assert!((z.pan_x - 20.0).abs() < 1e-6);
        assert!((z.pan_y + 30.0).abs() < 1e-6);
        z.pan_by(f32::NAN, f32::INFINITY);
        assert!(z.pan_x.is_finite() && z.pan_y.is_finite());
        z.zoom_at(2.0, f32::NAN, 0.5, 100, 100, 800.0, 600.0, 1.0);
        assert!(z.pan_x.is_finite());

        // NavigationGuard::reopen and PendingAction::PasteClipboard
        let mut guard = NavigationGuard::new();
        assert_eq!(
            guard.intercept(PendingAction::PasteClipboard, true),
            GuardOutcome::PromptUser(PendingAction::PasteClipboard)
        );
        let _ = guard.resolve(UnsavedDecision::OverwriteOriginal);
        assert!(!guard.is_prompt_open());
        guard.reopen(PendingAction::PasteClipboard);
        assert_eq!(guard.pending_action(), Some(&PendingAction::PasteClipboard));

        // MediaContent::frame_image selects requested frame
        let meta = MediaMetadata {
            path: PathBuf::from("anim.gif"),
            file_size_bytes: 16,
            width: 1,
            height: 1,
            format: ImageFormatKind::Gif,
            bit_depth: 8,
            color_space: ColorSpaceKind::Srgb,
            exif: ExifInfo::default(),
            modified_timestamp_iso: None,
            is_animated: true,
            frame_count: 2,
            is_read_only: false,
        };
        let anim = MediaContent::Animated {
            frames: vec![
                AnimationFrame {
                    width: 1,
                    height: 1,
                    rgba: [10, 0, 0, 255].into(),
                    delay_ms: 50,
                },
                AnimationFrame {
                    width: 1,
                    height: 1,
                    rgba: [200, 0, 0, 255].into(),
                    delay_ms: 50,
                },
            ],
            metadata: meta,
        };
        assert_eq!(anim.frame_image(1).unwrap().rgba[0], 200);
        assert_eq!(anim.primary_image().unwrap().rgba[0], 10);

        // natural_cmp: Windows-style numeric + leading-zero + huge numbers
        let mut names = [
            "photo10.jpg",
            "photo2.jpg",
            "Photo1.jpg",
            "photo01.jpg",
            "img_1000000000000000000000000000000.png",
            "img_999999999999999999999999999999.png",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            [
                "img_999999999999999999999999999999.png",
                "img_1000000000000000000000000000000.png",
                "photo01.jpg",
                "Photo1.jpg",
                "photo2.jpg",
                "photo10.jpg",
            ]
        );
    }

    #[test]
    fn supported_image_extensions_are_unique_lowercase_and_non_video() {
        use std::collections::HashSet;

        let exts = ImageFormatKind::supported_image_extensions();
        assert!(!exts.is_empty());
        let mut seen = HashSet::new();
        for &ext in exts {
            assert!(!ext.is_empty());
            assert!(!ext.starts_with('.'), "extension should omit dot: {ext}");
            assert_eq!(ext, ext.to_ascii_lowercase(), "must be lowercase: {ext}");
            assert!(seen.insert(ext), "duplicate image extension: {ext}");
            let kind = ImageFormatKind::from_extension(ext);
            assert_ne!(kind, ImageFormatKind::Unknown, "unknown ext: {ext}");
            assert!(!kind.is_video(), "video ext must not be listed: {ext}");
        }
        for video_ext in ["mp4", "mkv", "webm", "mov", "avi"] {
            assert!(!exts.contains(&video_ext));
        }
    }
}
