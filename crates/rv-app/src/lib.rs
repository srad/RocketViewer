pub mod cache;
pub mod controller;
pub mod latest;
pub mod library;
pub mod reducer;
pub mod state;
pub mod video;

pub use cache::{DecodeCompletion, LruImageCache, PrefetchCoordinator};
pub use controller::SessionController;
pub use library::{FolderNode, LibraryEntry, LibraryState};
pub use reducer::reduce;
pub use state::{AppCommand, AppEffect, AppState, StatusNotice};
pub use video::{resume_point, VideoTransportState};

#[cfg(test)]
mod tests {
    use super::*;
    use rv_codecs::{CodecRegistry, SyntheticTestVideoDecoder};
    use rv_domain::{
        AppMode, BackdropMode, ColorSpaceKind, CropAspectPreset, DecodedImage, EncodeOptions,
        ExifInfo, FavoritesRepository, ImageFormatKind, LibrarySortBy, MediaMetadata,
        NormalizedRect, PlaybackSpeed, ThemeMode, UnsavedDecision, ViewportRenderer,
        WallpaperStyle,
    };
    use rv_i18n::FluentLocalizer;
    use rv_platform::{FsDirectoryNavigator, MockPlatformShell};
    use rv_store::{AppConfig, SqliteFavoritesRepo, TomlConfigStore};
    use std::path::Path;
    use std::sync::Arc;
    use tempfile::tempdir;

    #[derive(Debug, Default)]
    struct DummyRenderer {
        meta: Option<MediaMetadata>,
    }
    impl ViewportRenderer for DummyRenderer {
        fn upload_image(&mut self, image: &DecodedImage) -> rv_domain::DomainResult<()> {
            self.meta = Some(image.metadata.clone());
            Ok(())
        }
        fn clear_image(&mut self) {
            self.meta = None;
        }
        fn has_image(&self) -> bool {
            self.meta.is_some()
        }
        fn active_metadata(&self) -> Option<&MediaMetadata> {
            self.meta.as_ref()
        }
    }

    fn write_test_png(reg: &CodecRegistry, path: &Path, w: u32, h: u32, color: [u8; 4]) {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            rgba.extend_from_slice(&color);
        }
        let img = DecodedImage {
            width: w,
            height: h,
            rgba: rgba.into(),
            metadata: MediaMetadata {
                path: path.to_path_buf(),
                file_size_bytes: 0,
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
        };
        let bytes = reg
            .encode(
                &img,
                EncodeOptions {
                    format: ImageFormatKind::Png,
                    quality: 95,
                },
            )
            .unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    /// Loads a five-second clip. GIFs too large to decode arrive the same way with their own format.
    fn load_clip(state: &mut AppState, path: &str, format: ImageFormatKind) {
        let track = SyntheticTestVideoDecoder::default().track;
        let metadata = MediaMetadata {
            path: path.into(),
            file_size_bytes: 0,
            width: track.width,
            height: track.height,
            format,
            bit_depth: 8,
            color_space: ColorSpaceKind::Srgb,
            exif: ExifInfo::default(),
            modified_timestamp_iso: None,
            is_animated: true,
            frame_count: track.frame_count as usize,
            is_read_only: true,
        };
        reduce(
            state,
            AppCommand::MediaLoaded {
                path: path.into(),
                content: Arc::new(rv_domain::MediaContent::Video {
                    track,
                    poster_frame: None,
                    metadata,
                }),
                directory_index: 0,
                directory_len: 1,
                is_favorite: false,
            },
        );
    }

    #[test]
    fn repeat_is_remembered_for_videos_and_gifs_repeat_on_their_own() {
        let mut state = AppState::new(AppConfig::default(), "en-US".into(), false, false);
        load_clip(&mut state, "a.mp4", ImageFormatKind::Video);
        assert!(!state.video_transport.as_ref().unwrap().looping);
        let effects = reduce(&mut state, AppCommand::VideoToggleLoop);
        assert!(matches!(&effects[..], [AppEffect::PersistConfig(c)] if c.video_loop));
        reduce(&mut state, AppCommand::TickVideo { elapsed_ms: 5500 });
        let v = state.video_transport.as_ref().unwrap();
        assert!(v.playing && v.position_ms == 500);

        load_clip(&mut state, "b.mp4", ImageFormatKind::Video);
        assert!(state.video_transport.as_ref().unwrap().looping);
        reduce(&mut state, AppCommand::VideoToggleLoop);
        assert!(!state.config.video_loop);
        reduce(&mut state, AppCommand::TickVideo { elapsed_ms: 5500 });
        let v = state.video_transport.as_ref().unwrap();
        assert!(!v.playing && v.position_ms == 5000);

        load_clip(&mut state, "c.gif", ImageFormatKind::Gif);
        assert!(state.video_transport.as_ref().unwrap().looping && !state.config.video_loop);
        reduce(&mut state, AppCommand::VideoToggleLoop);
        assert!(reduce(&mut state, AppCommand::VideoToggleLoop).is_empty());
        assert!(state.video_transport.as_ref().unwrap().looping && !state.config.video_loop);
    }

    #[test]
    fn videos_resume_in_the_middle_and_play_on_when_opened_again() {
        for (position, duration, resumed) in [
            (4_999, 60_000, None),
            (5_000, 60_000, Some(5_000)),
            (55_000, 60_000, Some(55_000)),
            (55_001, 60_000, None),
            (5_000, 9_999, None),
            (5_000, 0, None),
        ] {
            assert_eq!(resume_point(position, duration), resumed);
        }

        let position = |state: &AppState| state.video_transport.as_ref().unwrap().position_ms;
        let mut state = AppState::new(AppConfig::default(), "en-US".into(), false, false);
        load_clip(&mut state, "a.mp4", ImageFormatKind::Video);
        reduce(&mut state, AppCommand::VideoSeekMs(3_000));
        load_clip(&mut state, "a.mp4", ImageFormatKind::Video);
        assert_eq!(position(&state), 3_000);
        load_clip(&mut state, "b.mp4", ImageFormatKind::Video);
        assert_eq!(position(&state), 0);
        reduce(&mut state, AppCommand::VideoSeekMs(5_000));
        load_clip(&mut state, "b.mp4", ImageFormatKind::Video);
        assert_eq!(position(&state), 0, "a video that had ended starts over");
    }

    #[test]
    fn zooming_a_small_video_starts_from_its_size_on_screen() {
        // The clip has 16 × 12 pixels and fits into 160 × 120 at 1000 %.
        let halve = AppCommand::ZoomAt {
            factor: 0.5,
            cursor_nx: 0.5,
            cursor_ny: 0.5,
            viewport_w: 160.,
            viewport_h: 120.,
            dpi_scale: 1.,
        };
        let mut state = AppState::new(AppConfig::default(), "en-US".into(), false, false);
        for (path, format, zoom) in [
            ("a.mp4", ImageFormatKind::Video, 5.),
            ("b.gif", ImageFormatKind::Gif, 0.5),
        ] {
            load_clip(&mut state, path, format);
            reduce(&mut state, halve.clone());
            assert_eq!(state.zoom.mode, rv_domain::ZoomMode::Custom(zoom), "{path}");
        }
    }

    #[test]
    fn async_latest_selection_reload_conflict_and_save_copy() {
        fn wait(ctrl: &mut SessionController, ready: impl Fn(&AppState) -> bool) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
            while !ready(&ctrl.state) {
                ctrl.poll_background();
                assert!(
                    std::time::Instant::now() < deadline,
                    "{:?}",
                    ctrl.state.last_notice
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        let dir = tempdir().unwrap();
        let reg = Arc::new(CodecRegistry::with_defaults());
        let paths: Vec<_> = (0..4)
            .map(|i| {
                let path = dir.path().join(format!("{i}.png"));
                write_test_png(&reg, &path, 64 + i, 32, [i as u8, 0, 50, 255]);
                path
            })
            .collect();
        let mut ctrl = SessionController::new(
            AppConfig::default(),
            reg.clone(),
            Box::new(FsDirectoryNavigator::new()),
            Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap()),
            Arc::new(MockPlatformShell::new(false)),
            Box::new(FluentLocalizer::new(Some("en-US")).unwrap()),
            Box::new(DummyRenderer::default()),
            None,
        );
        ctrl.enable_async(Arc::new(|| {}), || Box::new(FsDirectoryNavigator::new()));
        for path in &paths {
            ctrl.dispatch(AppCommand::OpenPath(path.clone()));
        }
        wait(&mut ctrl, |s| !s.is_loading && s.directory_len == 4);
        assert_eq!(ctrl.state.active_path.as_ref(), Some(&paths[3]));
        ctrl.dispatch(AppCommand::PrevImage);
        ctrl.dispatch(AppCommand::PrevImage);
        ctrl.dispatch(AppCommand::RotateRight);
        assert!(!ctrl.state.edit_stack.is_dirty());
        wait(&mut ctrl, |s| !s.is_loading);
        let path = &paths[1];
        assert_eq!(ctrl.state.active_path.as_ref(), Some(path));
        write_test_png(&reg, path, 100, 23, [8, 40, 0, 255]);
        ctrl.apply_fs_event(rv_domain::FsChangeEvent::Modified(path.clone()));
        wait(&mut ctrl, |s| !s.is_loading);
        assert_eq!(
            ctrl.state
                .active_media
                .as_ref()
                .unwrap()
                .metadata()
                .unwrap()
                .width,
            100
        );
        ctrl.dispatch(AppCommand::RotateRight);
        write_test_png(&reg, path, 2, 2, [0, 40, 0, 255]);
        let replacement = std::fs::read(path).unwrap();
        ctrl.apply_fs_event(rv_domain::FsChangeEvent::Modified(path.clone()));
        assert!(ctrl.state.conflicted && ctrl.state.edit_stack.is_dirty());
        ctrl.dispatch(AppCommand::NextImage);
        ctrl.dispatch(AppCommand::ResolveUnsavedGuard(
            UnsavedDecision::OverwriteOriginal,
        ));
        assert!(ctrl.state.guard.is_prompt_open());
        let copy = dir.path().join("export.png");
        ctrl.dispatch(AppCommand::ResolveUnsavedGuard(UnsavedDecision::SaveCopy(
            copy.clone(),
        )));
        wait(&mut ctrl, |s| !s.is_saving && !s.is_loading);
        assert_eq!(std::fs::read(path).unwrap(), replacement);
        let image = reg.decode_file(&copy).unwrap().primary_image().unwrap();
        assert_eq!((image.width, image.height), (23, 100));
        assert_eq!(ctrl.state.active_path.as_ref(), Some(&paths[2]));
        ctrl.dispatch(AppCommand::SwitchMode(AppMode::Library));
        write_test_png(&reg, &paths[2], 43, 15, [2, 34, 65, 255]);
        ctrl.apply_fs_event(rv_domain::FsChangeEvent::Modified(paths[2].clone()));
        wait(&mut ctrl, |s| {
            !s.is_loading && !s.library.entries.is_empty()
        });
        assert_eq!(ctrl.state.mode, AppMode::Library);
        assert_eq!(
            ctrl.state
                .active_media
                .as_ref()
                .unwrap()
                .metadata()
                .unwrap()
                .width,
            43
        );
        assert!(!ctrl.state.conflicted);
    }

    #[test]
    fn browsing_editing_library_and_video_work_together() {
        let dir = tempdir().unwrap();
        let sub = dir.path().join("albums");
        std::fs::create_dir_all(&sub).unwrap();

        let mut reg = CodecRegistry::with_defaults();
        reg.register_video_decoder(Arc::new(SyntheticTestVideoDecoder::default()));
        let codecs = Arc::new(reg);

        let p1 = dir.path().join("photo1.png");
        let p2 = dir.path().join("photo2.png");
        let p10 = dir.path().join("photo10.png");
        let vid = dir.path().join("clip.mp4");
        write_test_png(&codecs, &p1, 24, 16, [255, 0, 0, 255]);
        write_test_png(&codecs, &p2, 20, 20, [0, 255, 0, 255]);
        write_test_png(&codecs, &p10, 12, 8, [0, 0, 255, 255]);
        std::fs::write(&vid, b"synthetic-mp4").unwrap();

        let shell = Arc::new(MockPlatformShell::new(true));
        let favorites = Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap());
        let localizer = Box::new(FluentLocalizer::new(Some("en-US")).unwrap());
        let cfg_store = TomlConfigStore::new(dir.path().join("config.toml"));

        let mut ctrl = SessionController::new(
            AppConfig::default(),
            Arc::clone(&codecs),
            Box::new(FsDirectoryNavigator::new()),
            Arc::clone(&favorites) as Arc<dyn FavoritesRepository>,
            Arc::clone(&shell) as Arc<dyn rv_domain::PlatformShell>,
            localizer,
            Box::new(DummyRenderer::default()),
            Some(cfg_store),
        )
        .with_log_dir(dir.path().join("logs"));

        ctrl.dispatch(AppCommand::OpenPath(p1.clone()));
        assert_eq!(ctrl.state.directory_len, 4);
        ctrl.dispatch(AppCommand::ToggleFavorite);
        assert!(ctrl.state.is_favorite);

        ctrl.dispatch(AppCommand::ToggleInspector);
        assert!(ctrl.state.active_histogram.is_some());
        assert_eq!(
            ctrl.state.active_histogram.as_ref().unwrap().total_pixels,
            24 * 16
        );

        ctrl.dispatch(AppCommand::ToggleCropMode);
        ctrl.dispatch(AppCommand::SetCropAspectPreset(CropAspectPreset::Square1x1));
        ctrl.dispatch(AppCommand::CommitCropDraft);
        ctrl.dispatch(AppCommand::ToggleResizeDialog);
        ctrl.dispatch(AppCommand::UpdateResizePercent(50.0));
        ctrl.dispatch(AppCommand::CommitResizeDraft);
        assert!(ctrl.state.edit_stack.is_dirty());

        ctrl.dispatch(AppCommand::NextImage);
        assert!(ctrl.state.guard.is_prompt_open());
        ctrl.dispatch(AppCommand::ResolveUnsavedGuard(
            UnsavedDecision::OverwriteOriginal,
        ));
        assert_eq!(ctrl.state.active_path.as_deref(), Some(p2.as_path()));

        ctrl.dispatch(AppCommand::ToggleFullscreen);
        assert!(ctrl.state.chrome_visible);
        ctrl.dispatch(AppCommand::TickChromeAutoHide { elapsed_ms: 3000 });
        assert!(!ctrl.state.chrome_visible);
        ctrl.dispatch(AppCommand::PointerMoved);
        assert!(ctrl.state.chrome_visible);

        ctrl.dispatch(AppCommand::CopyToClipboard);
        ctrl.dispatch(AppCommand::CopyFullPathToClipboard);
        ctrl.dispatch(AppCommand::OpenLogFolder);
        ctrl.dispatch(AppCommand::SetWallpaper(WallpaperStyle::Fill));
        ctrl.dispatch(AppCommand::SetLockScreen);
        ctrl.dispatch(AppCommand::OpenWith);
        ctrl.dispatch(AppCommand::RevealInFileManager);
        ctrl.dispatch(AppCommand::RenameCurrentFile("photo2_renamed.png".into()));
        assert!(ctrl
            .state
            .active_path
            .as_ref()
            .unwrap()
            .ends_with("photo2_renamed.png"));

        ctrl.dispatch(AppCommand::RequestDeleteCurrent);
        assert_eq!(ctrl.state.directory_len, 3);

        ctrl.dispatch(AppCommand::PasteFromClipboard);
        assert_eq!(ctrl.state.active_path.as_deref(), None);

        ctrl.dispatch(AppCommand::LibraryOpenFolder(dir.path().to_path_buf()));
        assert_eq!(ctrl.state.mode, AppMode::Library);
        assert_eq!(ctrl.state.library.subfolders.len(), 1);
        ctrl.dispatch(AppCommand::LibrarySetSort(LibrarySortBy::FileSizeDesc));
        ctrl.dispatch(AppCommand::LibraryToggleFavoritesOnly);
        assert_eq!(ctrl.state.library.filtered_entries().len(), 1);
        let first_entry = ctrl.state.library.filtered_entries()[0].clone();
        let thumb = LibraryState::load_or_build_thumbnail(
            &first_entry,
            64,
            ctrl.codecs(),
            favorites.as_ref(),
        )
        .unwrap();
        assert!(thumb.width <= 64 && !thumb.png_bytes.is_empty());
        assert_eq!(
            LibraryState::visible_grid_range(500, 400.0, 600.0, 4, 200.0, 1),
            4..28
        );

        ctrl.dispatch(AppCommand::SetLocale("fr-FR".into()));
        assert_eq!(ctrl.localizer().active_locale(), "fr-FR");
        ctrl.dispatch(AppCommand::SetLocale("es-ES".into()));
        assert_eq!(ctrl.localizer().active_locale(), "es-ES");
        ctrl.dispatch(AppCommand::CycleTheme);
        ctrl.dispatch(AppCommand::SetTheme(ThemeMode::Light));
        ctrl.dispatch(AppCommand::CycleBackdrop);
        assert_eq!(ctrl.state.backdrop, BackdropMode::Dark);

        ctrl.dispatch(AppCommand::OpenPath(vid.clone()));
        assert!(ctrl.state.video_transport.is_some());
        ctrl.dispatch(AppCommand::VideoSetSpeed(PlaybackSpeed::Double));
        ctrl.dispatch(AppCommand::TickVideo { elapsed_ms: 500 });
        assert_eq!(
            ctrl.state.video_transport.as_ref().unwrap().position_ms,
            1000
        );
        ctrl.dispatch(AppCommand::VideoStepForward);
        assert!(!ctrl.state.video_transport.as_ref().unwrap().playing);
        ctrl.dispatch(AppCommand::VideoStepBackward);
        ctrl.dispatch(AppCommand::VideoSeekMs(2500));
        assert_eq!(
            ctrl.state.video_transport.as_ref().unwrap().position_ms,
            2500
        );
        ctrl.dispatch(AppCommand::VideoToggleMute);
        ctrl.dispatch(AppCommand::VideoSetVolume(55));
        assert_eq!(ctrl.state.video_transport.as_ref().unwrap().volume_pct, 55);

        ctrl.dispatch(AppCommand::OpenPath(p1.clone()));
        ctrl.dispatch(AppCommand::FirstImage);
        ctrl.dispatch(AppCommand::LastImage);
        ctrl.dispatch(AppCommand::ApplyCrop(
            NormalizedRect::new(0.0, 0.0, 0.5, 0.5).unwrap(),
        ));
        ctrl.dispatch(AppCommand::RequestCloseWindow);
        ctrl.dispatch(AppCommand::ResolveUnsavedGuard(UnsavedDecision::Cancel));
        assert!(!ctrl.state.should_exit);
    }

    #[test]
    fn prefetch_coordinator_and_lru_cache_work() {
        let dir = tempdir().unwrap();
        let codecs = Arc::new(CodecRegistry::with_defaults());
        let p = dir.path().join("async.png");
        let p2 = dir.path().join("stale.png");
        write_test_png(&codecs, &p, 8, 8, [10, 20, 30, 255]);
        write_test_png(&codecs, &p2, 8, 8, [40, 50, 60, 255]);

        let mut coord = PrefetchCoordinator::new(codecs, 16 * 1024 * 1024);
        assert!(coord.request_active(p.clone()).is_none());
        let completion = coord.recv_blocking().unwrap();
        assert_eq!(completion.path, p);
        assert!(completion.result.is_ok());
        assert!(coord.request_active(p.clone()).is_some());

        // Generation advancement cancels stale active completions
        assert!(coord.request_active(p2.clone()).is_none());
        let _ = coord.advance_generation();
        let active = coord.drain_completions();
        assert!(active.is_empty());

        // Modifying the file on disk invalidates stale cached entry automatically
        let reg = CodecRegistry::with_defaults();
        write_test_png(&reg, &p, 16, 16, [200, 100, 50, 255]);
        assert!(coord.cache_mut().get(&p).is_none());
    }

    #[test]
    fn library_natural_sort_animation_upload_rename_guards_and_locale_rollback() {
        use rv_domain::{AnimationFrame, MediaContent, PendingAction};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let dir = tempdir().unwrap();
        let mut reg = CodecRegistry::with_defaults();
        reg.register_video_decoder(Arc::new(SyntheticTestVideoDecoder::default()));
        let codecs = Arc::new(reg);

        let p1 = dir.path().join("img1.png");
        let p2 = dir.path().join("img2.png");
        let p10 = dir.path().join("img10.png");
        let vid = dir.path().join("clip.mp4");
        write_test_png(&codecs, &p1, 8, 8, [255, 0, 0, 255]);
        write_test_png(&codecs, &p2, 8, 8, [0, 255, 0, 255]);
        write_test_png(&codecs, &p10, 8, 8, [0, 0, 255, 255]);
        std::fs::write(&vid, b"synthetic-mp4").unwrap();

        #[derive(Debug)]
        struct CountingRenderer {
            uploads: Arc<AtomicUsize>,
            meta: Option<MediaMetadata>,
        }
        impl ViewportRenderer for CountingRenderer {
            fn upload_image(&mut self, image: &DecodedImage) -> rv_domain::DomainResult<()> {
                self.uploads.fetch_add(1, Ordering::Relaxed);
                self.meta = Some(image.metadata.clone());
                Ok(())
            }
            fn clear_image(&mut self) {
                self.meta = None;
            }
            fn has_image(&self) -> bool {
                self.meta.is_some()
            }
            fn active_metadata(&self) -> Option<&MediaMetadata> {
                self.meta.as_ref()
            }
        }

        let upload_count = Arc::new(AtomicUsize::new(0));
        let shell = Arc::new(MockPlatformShell::new(false));
        let favorites = Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap());
        let localizer = Box::new(FluentLocalizer::new(Some("en-US")).unwrap());
        let cfg_store = TomlConfigStore::new(dir.path().join("config.toml"));
        let mut ctrl = SessionController::new(
            AppConfig::default(),
            Arc::clone(&codecs),
            Box::new(FsDirectoryNavigator::new()),
            Arc::clone(&favorites) as Arc<dyn FavoritesRepository>,
            Arc::clone(&shell) as Arc<dyn rv_domain::PlatformShell>,
            localizer,
            Box::new(CountingRenderer {
                uploads: Arc::clone(&upload_count),
                meta: None,
            }),
            Some(cfg_store),
        )
        .with_data_dir(dir.path().join("data"));

        // LibrarySortBy::NameNatural orders img1 < img2 < img10
        ctrl.dispatch(AppCommand::LibraryOpenFolder(dir.path().to_path_buf()));
        let names: Vec<&str> = ctrl
            .state
            .library
            .entries
            .iter()
            .map(|e| e.file_name.as_str())
            .collect();
        let pos2 = names.iter().position(|&n| n == "img2.png").unwrap();
        let pos10 = names.iter().position(|&n| n == "img10.png").unwrap();
        assert!(pos2 < pos10);

        // Footer includes zoom indicator
        ctrl.dispatch(AppCommand::OpenPath(p1.clone()));
        assert!(ctrl.format_footer_summary().contains("Fit"));

        // Invalid rename (path traversal) is rejected with an error notice
        ctrl.dispatch(AppCommand::RenameCurrentFile("../escape.png".into()));
        assert!(ctrl.state.last_notice.as_ref().is_some_and(|n| n.is_error));
        assert_eq!(ctrl.state.active_path.as_deref(), Some(p1.as_path()));

        // Favorite preserved across valid rename and directory_index stays in sync
        ctrl.dispatch(AppCommand::ToggleFavorite);
        assert!(ctrl.state.is_favorite);
        ctrl.dispatch(AppCommand::RenameCurrentFile("z_renamed.png".into()));
        let renamed_path = dir.path().join("z_renamed.png");
        assert_eq!(
            ctrl.state.active_path.as_deref(),
            Some(renamed_path.as_path())
        );
        assert!(favorites.is_favorite(&renamed_path).unwrap());
        assert!(!favorites.is_favorite(&p1).unwrap());
        assert_eq!(
            ctrl.state
                .active_media
                .as_ref()
                .unwrap()
                .metadata()
                .unwrap()
                .path,
            renamed_path
        );

        // An empty clipboard cannot replace the original or clear its edits.
        ctrl.dispatch(AppCommand::RotateRight);
        assert!(ctrl.state.edit_stack.is_dirty());
        ctrl.dispatch(AppCommand::PasteFromClipboard);
        assert!(ctrl.state.guard.is_prompt_open());
        ctrl.dispatch(AppCommand::ResolveUnsavedGuard(
            UnsavedDecision::DiscardChanges,
        ));
        assert!(ctrl.state.edit_stack.is_dirty());
        ctrl.dispatch(AppCommand::CopyToClipboard);
        ctrl.dispatch(AppCommand::PasteFromClipboard);
        ctrl.dispatch(AppCommand::ResolveUnsavedGuard(
            UnsavedDecision::DiscardChanges,
        ));
        assert!(ctrl.state.active_path.is_none());
        assert!(!ctrl.state.edit_stack.is_dirty());

        // TickAnimation emits UploadAnimationFrame and uploads new frame to renderer;
        // animated in-place OverwriteOriginal fails and re-arms NavigationGuard via SaveFailed
        let anim_meta = MediaMetadata {
            path: dir.path().join("anim.gif"),
            file_size_bytes: 32,
            width: 2,
            height: 2,
            format: ImageFormatKind::Gif,
            bit_depth: 8,
            color_space: ColorSpaceKind::Srgb,
            exif: ExifInfo::default(),
            modified_timestamp_iso: None,
            is_animated: true,
            frame_count: 2,
            is_read_only: false,
        };
        let anim_content = Arc::new(MediaContent::Animated {
            frames: vec![
                AnimationFrame {
                    width: 2,
                    height: 2,
                    rgba: [255; 16].into(),
                    delay_ms: 40,
                },
                AnimationFrame {
                    width: 2,
                    height: 2,
                    rgba: [128; 16].into(),
                    delay_ms: 40,
                },
            ],
            metadata: anim_meta,
        });
        ctrl.dispatch(AppCommand::MediaLoaded {
            path: dir.path().join("anim.gif"),
            content: anim_content,
            directory_index: 0,
            directory_len: 2,
            is_favorite: false,
        });
        let uploads_before = upload_count.load(Ordering::Relaxed);
        ctrl.dispatch(AppCommand::TickAnimation { elapsed_ms: 50 });
        assert_eq!(ctrl.state.animation_frame_index, 1);
        assert_eq!(upload_count.load(Ordering::Relaxed), uploads_before + 1);

        ctrl.dispatch(AppCommand::RotateRight);
        ctrl.dispatch(AppCommand::NextImage);
        assert_eq!(
            ctrl.state.guard.pending_action(),
            Some(&PendingAction::NextImage)
        );
        ctrl.dispatch(AppCommand::ResolveUnsavedGuard(
            UnsavedDecision::OverwriteOriginal,
        ));
        // Overwriting animated GIF in place fails -> SaveFailed re-arms guard with NextImage
        assert!(ctrl.state.last_notice.as_ref().is_some_and(|n| n.is_error));
        assert_eq!(
            ctrl.state.guard.pending_action(),
            Some(&PendingAction::NextImage)
        );
        ctrl.dispatch(AppCommand::ResolveUnsavedGuard(UnsavedDecision::Cancel));
        ctrl.dispatch(AppCommand::ResetEdits);

        // Invalid locale does not corrupt active_locale or config
        ctrl.dispatch(AppCommand::SetLocale("invalid-xx".into()));
        assert_eq!(ctrl.state.active_locale, "en-US");
        assert!(ctrl.state.last_notice.as_ref().is_some_and(|n| n.is_error));

        // Canonical locale normalization ("de_AT" -> "de-DE")
        ctrl.dispatch(AppCommand::SetLocale("de_AT".into()));
        assert_eq!(ctrl.state.active_locale, "de-DE");
        assert_eq!(ctrl.state.config.locale.as_deref(), Some("de-DE"));

        // Direct settings commands update state and config cleanly
        ctrl.dispatch(AppCommand::SetBackdrop(BackdropMode::Dark));
        assert_eq!(ctrl.state.backdrop, BackdropMode::Dark);
        assert_eq!(ctrl.state.config.default_backdrop, BackdropMode::Dark);
        ctrl.dispatch(AppCommand::SetWrapNavigation(false));
        assert!(!ctrl.state.config.wrap_navigation);
        ctrl.dispatch(AppCommand::SetJpegSaveQuality(200));
        assert_eq!(ctrl.state.config.jpeg_save_quality, 100);
        ctrl.dispatch(AppCommand::SetJpegSaveQuality(0));
        assert_eq!(ctrl.state.config.jpeg_save_quality, 1);

        // Video rejects editing commands
        ctrl.dispatch(AppCommand::OpenPath(vid));
        ctrl.dispatch(AppCommand::RotateRight);
        assert!(!ctrl.state.edit_stack.is_dirty());

        // Image file associations command registers all supported image extensions (no video)
        let expected_exts = ImageFormatKind::supported_image_extensions();
        ctrl.dispatch(AppCommand::RegisterImageAssociations);
        let calls = shell.recorded_calls();
        let expected_call = format!("register_image_associations:{}", expected_exts.join(","));
        assert!(
            calls.contains(&expected_call),
            "expected {expected_call} in {calls:?}"
        );
        let notice = ctrl
            .state
            .last_notice
            .as_ref()
            .expect("confirmation notice");
        assert!(!notice.is_error);
        assert_eq!(notice.message_key, "notice-associations-registered");
        assert_eq!(
            notice.detail.as_deref(),
            Some(expected_exts.len().to_string().as_str())
        );

        // Failure from platform shell surfaces as an error notice
        *shell.fail_next_action.lock().unwrap() = Some("registry denied".into());
        ctrl.dispatch(AppCommand::RegisterImageAssociations);
        let err_notice = ctrl.state.last_notice.as_ref().expect("error notice");
        assert!(err_notice.is_error);
        assert_eq!(err_notice.message_key, "err-os-action-failed");
    }
}
