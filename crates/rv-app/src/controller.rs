use crate::cache::PrefetchCoordinator;
use crate::reducer::reduce;
use crate::state::{AppCommand, AppEffect, AppState};
use rv_codecs::{bake_edits, compute_histogram_rgba, CodecRegistry};
use rv_domain::{
    AppError, DecodedImage, DirectoryNavigator, DomainResult, EncodeOptions, FavoritesRepository,
    FsChangeEvent, ImageFormatKind, Localizer, MediaContent, PlatformShell, ViewportRenderer,
    ZoomMode,
};
use rv_store::{AppConfig, TomlConfigStore};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct SessionController {
    pub state: AppState,
    codecs: Arc<CodecRegistry>,
    navigator: Box<dyn DirectoryNavigator>,
    favorites: Arc<dyn FavoritesRepository>,
    shell: Arc<dyn PlatformShell>,
    localizer: Box<dyn Localizer>,
    renderer: Box<dyn ViewportRenderer>,
    config_store: Option<TomlConfigStore>,
    log_dir: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    prefetch: PrefetchCoordinator,
}

impl std::fmt::Debug for SessionController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionController")
            .field("active_path", &self.state.active_path)
            .field("directory_len", &self.state.directory_len)
            .field("dirty", &self.state.edit_stack.is_dirty())
            .finish()
    }
}

impl SessionController {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: AppConfig,
        codecs: Arc<CodecRegistry>,
        navigator: Box<dyn DirectoryNavigator>,
        favorites: Arc<dyn FavoritesRepository>,
        shell: Arc<dyn PlatformShell>,
        localizer: Box<dyn Localizer>,
        renderer: Box<dyn ViewportRenderer>,
        config_store: Option<TomlConfigStore>,
    ) -> Self {
        let budget_bytes = config.prefetch_budget_mb.saturating_mul(1024 * 1024);
        let os_dark = shell.system_theme_is_dark();
        let reduced_motion = shell.reduced_motion_enabled();
        let active_locale = localizer.active_locale().to_string();
        let state = AppState::new(config, active_locale, os_dark, reduced_motion);
        let prefetch = PrefetchCoordinator::new(Arc::clone(&codecs), budget_bytes);
        Self {
            state,
            codecs,
            navigator,
            favorites,
            shell,
            localizer,
            renderer,
            config_store,
            log_dir: None,
            data_dir: None,
            prefetch,
        }
    }

    pub fn with_log_dir(mut self, dir: PathBuf) -> Self {
        self.log_dir = Some(dir);
        self
    }

    pub fn with_data_dir(mut self, dir: PathBuf) -> Self {
        self.data_dir = Some(dir);
        self
    }

    pub fn localizer(&self) -> &dyn Localizer {
        self.localizer.as_ref()
    }

    pub fn renderer(&self) -> &dyn ViewportRenderer {
        self.renderer.as_ref()
    }

    pub fn codecs(&self) -> &CodecRegistry {
        self.codecs.as_ref()
    }

    pub fn current_directory(&self) -> Option<PathBuf> {
        let active = self.state.active_path.as_deref()?;
        if active == Path::new("clipboard.png") {
            return None;
        }
        active
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
    }

    pub fn apply_fs_event(&mut self, event: FsChangeEvent) {
        match &event {
            FsChangeEvent::Modified(p) | FsChangeEvent::Deleted(p) => {
                self.prefetch.cache_mut().invalidate(p);
            }
            FsChangeEvent::Renamed { from, to } => {
                self.prefetch.cache_mut().invalidate(from);
                self.prefetch.cache_mut().invalidate(to);
            }
            FsChangeEvent::Created(_) => {}
        }
        self.navigator.apply_fs_event(&event);
        self.state.directory_index = self.navigator.current_index();
        self.state.directory_len = self.navigator.len();
    }

    pub fn dispatch(&mut self, initial_cmd: AppCommand) {
        let mut queue = VecDeque::new();
        queue.push_back(initial_cmd);

        while let Some(cmd) = queue.pop_front() {
            let effects = reduce(&mut self.state, cmd);
            for effect in effects {
                self.execute_effect(effect, &mut queue);
            }
        }
    }

    pub fn poll_background(&mut self) {
        let _ = self.prefetch.drain_completions();
    }

    pub fn format_zoom_label(&self) -> String {
        match self.state.zoom.mode {
            ZoomMode::FitToWindow => self.localizer.translate("footer-zoom-fit", &[]),
            ZoomMode::ActualPixels => self.localizer.format_zoom_percent(1.0),
            ZoomMode::Custom(scale) => self.localizer.format_zoom_percent(scale),
        }
    }

    pub fn format_footer_summary(&self) -> String {
        let Some(meta) = self.state.active_media.as_ref().and_then(|m| m.metadata()) else {
            return self.localizer.translate("footer-empty", &[]);
        };
        let size_str = self.localizer.format_file_size(meta.file_size_bytes);
        let orig_dims = self.localizer.format_dimensions(meta.width, meta.height);
        let dims_str = if self.state.edit_stack.is_dirty() {
            let (ew, eh) = self
                .state
                .edit_stack
                .effective_dimensions(meta.width, meta.height);
            let edited_dims = self.localizer.format_dimensions(ew, eh);
            self.localizer.translate(
                "footer-dimensions-edited",
                &[("original", orig_dims), ("edited", edited_dims)],
            )
        } else {
            orig_dims
        };

        let date_str = match meta.display_date() {
            Some((dt, true)) => self
                .localizer
                .translate("footer-date-exif", &[("date", dt.to_string())]),
            Some((dt, false)) => self
                .localizer
                .translate("footer-date-modified", &[("date", dt.to_string())]),
            None => String::new(),
        };

        let pos_str = match self.state.directory_index {
            Some(idx) if self.state.directory_len > 0 => self.localizer.translate(
                "footer-position",
                &[
                    ("current", (idx + 1).to_string()),
                    ("total", self.state.directory_len.to_string()),
                ],
            ),
            _ => String::new(),
        };

        let zoom_str = self.format_zoom_label();

        let mut parts = vec![size_str, dims_str, meta.format.display_name().to_string()];
        if !date_str.is_empty() {
            parts.push(date_str);
        }
        if !pos_str.is_empty() {
            parts.push(pos_str);
        }
        parts.push(zoom_str);
        parts.join("  |  ")
    }

    fn current_frame_image(&self) -> Option<DecodedImage> {
        self.state
            .active_media
            .as_ref()
            .and_then(|m| m.frame_image(self.state.animation_frame_index))
    }

    fn execute_effect(&mut self, effect: AppEffect, queue: &mut VecDeque<AppCommand>) {
        match effect {
            AppEffect::LoadPath(path) => self.load_path_now(&path, queue),
            AppEffect::NavigateNext { wrap } => {
                if let Some(next) = self.navigator.next_path(wrap) {
                    self.load_path_now(&next, queue);
                }
            }
            AppEffect::NavigatePrev { wrap } => {
                if let Some(prev) = self.navigator.prev_path(wrap) {
                    self.load_path_now(&prev, queue);
                }
            }
            AppEffect::NavigateFirst => {
                if let Some(first) = self.navigator.first_path() {
                    self.load_path_now(&first, queue);
                }
            }
            AppEffect::NavigateLast => {
                if let Some(last) = self.navigator.last_path() {
                    self.load_path_now(&last, queue);
                }
            }
            AppEffect::PersistFavoriteToggle(path) => {
                match self.favorites.toggle_favorite(&path, None) {
                    Ok(val) => queue.push_back(AppCommand::FavoriteUpdated(val)),
                    Err(e) => queue.push_back(AppCommand::ActionFailed(e)),
                }
            }
            AppEffect::SaveEdited {
                target_path,
                overwrite_original,
                pending_next,
            } => {
                let res = self.perform_save(&target_path, overwrite_original);
                match res {
                    Ok(()) => {
                        self.prefetch.cache_mut().invalidate(&target_path);
                        queue.push_back(AppCommand::SaveCompleted {
                            saved_path: target_path,
                            overwrote_original: overwrite_original,
                            pending_next,
                        });
                    }
                    Err(error) => queue.push_back(AppCommand::SaveFailed {
                        error,
                        pending_next,
                    }),
                }
            }
            AppEffect::PromptSaveAs { suggested_path } => {
                match self.shell.pick_save_path(&suggested_path) {
                    Ok(Some(chosen)) => queue.push_back(AppCommand::SaveAsConfirmed(chosen)),
                    Ok(None) => {}
                    Err(e) => queue.push_back(AppCommand::ActionFailed(e)),
                }
            }
            AppEffect::OpenWith(path) => {
                if let Err(e) = self.shell.open_with(&path) {
                    queue.push_back(AppCommand::ActionFailed(e));
                }
            }
            AppEffect::RevealInFileManager(path) => {
                if let Err(e) = self.shell.reveal_in_file_manager(&path) {
                    queue.push_back(AppCommand::ActionFailed(e));
                }
            }
            AppEffect::OpenLogFolder => {
                if let Some(ref dir) = self.log_dir {
                    if let Err(e) = self.shell.open_directory(dir) {
                        queue.push_back(AppCommand::ActionFailed(e));
                    }
                }
            }
            AppEffect::RegisterImageAssociations => {
                let extensions = ImageFormatKind::supported_image_extensions();
                match self.shell.register_image_file_associations(extensions) {
                    Ok(()) => queue.push_back(AppCommand::ImageAssociationsRegistered {
                        count: extensions.len(),
                    }),
                    Err(e) => queue.push_back(AppCommand::ActionFailed(e)),
                }
            }
            AppEffect::TrashCurrentFile(path) => match self.shell.trash_file(&path) {
                Ok(()) => {
                    self.prefetch.cache_mut().invalidate(&path);
                    let next_path = self.navigator.remove_current_and_advance();
                    if next_path.is_none() {
                        self.renderer.clear_image();
                    }
                    queue.push_back(AppCommand::DeleteCompleted {
                        next_path,
                        directory_index: self.navigator.current_index(),
                        directory_len: self.navigator.len(),
                    });
                }
                Err(e) => queue.push_back(AppCommand::ActionFailed(e)),
            },
            AppEffect::RenameFile { from, to } => {
                let from_canonical = fs::canonicalize(&from).unwrap_or_else(|_| from.clone());
                let was_fav = self.favorites.is_favorite(&from).unwrap_or(false);
                match self.shell.rename_file(&from, &to) {
                    Ok(()) => {
                        self.prefetch.cache_mut().invalidate(&from);
                        self.prefetch.cache_mut().invalidate(&to);
                        if was_fav {
                            let _ = self.favorites.set_favorite(&from_canonical, false, None);
                            let _ = self.favorites.set_favorite(&to, true, None);
                        }
                        self.navigator.apply_fs_event(&FsChangeEvent::Renamed {
                            from,
                            to: to.clone(),
                        });
                        self.state.active_path = Some(to.clone());
                        self.state.directory_index = self.navigator.current_index();
                        self.state.directory_len = self.navigator.len();
                        if let Some(active) = self.state.active_media.take() {
                            let mut updated = (*active).clone();
                            match &mut updated {
                                MediaContent::Still(img) => img.metadata.path = to,
                                MediaContent::Animated { metadata, .. } => metadata.path = to,
                                MediaContent::Video {
                                    poster_frame,
                                    metadata,
                                    ..
                                } => {
                                    metadata.path = to.clone();
                                    if let Some(poster) = poster_frame {
                                        poster.metadata.path = to;
                                    }
                                }
                            }
                            self.state.active_media = Some(Arc::new(updated));
                        }
                    }
                    Err(e) => queue.push_back(AppCommand::ActionFailed(e)),
                }
            }
            AppEffect::CopyImageToClipboard => {
                if let Some(primary) = self.current_frame_image() {
                    let to_copy = if self.state.edit_stack.is_dirty() {
                        bake_edits(&primary, &self.state.edit_stack)
                    } else {
                        Ok(primary)
                    };
                    if let Err(e) = to_copy.and_then(|img| self.shell.copy_image_to_clipboard(&img))
                    {
                        queue.push_back(AppCommand::ActionFailed(e));
                    }
                }
            }
            AppEffect::CopyTextToClipboard(text) => {
                if let Err(e) = self.shell.copy_text_to_clipboard(&text) {
                    queue.push_back(AppCommand::ActionFailed(e));
                }
            }
            AppEffect::PasteImageFromClipboard => match self.shell.read_image_from_clipboard() {
                Ok(Some(mut img)) => {
                    let path = PathBuf::from("clipboard.png");
                    img.metadata.path = path.clone();
                    let _ = self.renderer.upload_image(&img);
                    queue.push_back(AppCommand::MediaLoaded {
                        path,
                        content: Arc::new(MediaContent::Still(img)),
                        directory_index: 0,
                        directory_len: 1,
                        is_favorite: false,
                    });
                }
                Ok(None) => {}
                Err(e) => queue.push_back(AppCommand::ActionFailed(e)),
            },
            AppEffect::SetWallpaper {
                path,
                style,
                needs_transcode,
            } => {
                let target = if needs_transcode {
                    self.export_persistent_png("rocketviewer_wallpaper.png")
                } else {
                    Ok(path)
                };
                if let Err(e) = target.and_then(|p| self.shell.set_wallpaper(&p, style)) {
                    queue.push_back(AppCommand::ActionFailed(e));
                }
            }
            AppEffect::SetLockScreen {
                path,
                needs_transcode,
            } => {
                let target = if needs_transcode {
                    self.export_persistent_png("rocketviewer_lockscreen.png")
                } else {
                    Ok(path)
                };
                if let Err(e) = target.and_then(|p| self.shell.set_lockscreen(&p)) {
                    queue.push_back(AppCommand::ActionFailed(e));
                }
            }
            AppEffect::ComputeHistogram => {
                if let Some(primary) = self.current_frame_image() {
                    let target = if self.state.edit_stack.is_dirty() {
                        bake_edits(&primary, &self.state.edit_stack).unwrap_or(primary)
                    } else {
                        primary
                    };
                    let hist = compute_histogram_rgba(&target.rgba);
                    queue.push_back(AppCommand::HistogramComputed(Box::new(hist)));
                }
            }
            AppEffect::UploadAnimationFrame { frame_index } => {
                if let Some(frame_img) = self
                    .state
                    .active_media
                    .as_ref()
                    .and_then(|m| m.frame_image(frame_index))
                {
                    let _ = self.renderer.upload_image(&frame_img);
                }
            }
            AppEffect::RefreshVideoFrame(ts_ms) => {
                if let Some(path) = self.state.active_path.clone() {
                    if let Ok(frame_img) = self.codecs.decode_video_frame_rgba(&path, ts_ms) {
                        let _ = self.renderer.upload_image(&frame_img);
                    }
                }
            }
            AppEffect::ScanLibraryFolder(folder) => {
                if let Err(e) = self
                    .state
                    .library
                    .scan_folder(&folder, self.favorites.as_ref())
                {
                    queue.push_back(AppCommand::ActionFailed(e));
                }
            }
            AppEffect::ApplyLocale(locale) => match self.localizer.set_locale(&locale) {
                Ok(()) => {
                    let canonical = self.localizer.active_locale().to_string();
                    queue.push_back(AppCommand::LocaleApplied(canonical));
                }
                Err(e) => queue.push_back(AppCommand::ActionFailed(e)),
            },
            AppEffect::PersistConfig(cfg) => {
                if let Err(e) = self
                    .config_store
                    .as_ref()
                    .map_or(Ok(()), |store| store.save(&cfg))
                {
                    queue.push_back(AppCommand::ActionFailed(e));
                }
            }
            AppEffect::ExitApplication => {}
        }
    }

    fn load_path_now(&mut self, path: &Path, queue: &mut VecDeque<AppCommand>) {
        let _ = self.prefetch.drain_completions();
        let _ = self.prefetch.advance_generation();

        let decoded_res = if let Some(cached) = self.prefetch.cache_mut().get(path) {
            Ok(cached)
        } else {
            self.codecs.decode_file(path).map(|content| {
                let arc = Arc::new(content);
                self.prefetch
                    .cache_mut()
                    .insert(path.to_path_buf(), Arc::clone(&arc));
                arc
            })
        };

        let (nav_idx, nav_len) = if self.navigator.current_path() == Some(path) {
            (
                self.navigator.current_index().unwrap_or(0),
                self.navigator.len(),
            )
        } else {
            let idx = self.navigator.open_file(path).unwrap_or(0);
            (idx, self.navigator.len())
        };

        match decoded_res {
            Ok(content) => {
                if let Some(primary) = content.primary_image() {
                    let _ = self.renderer.upload_image(&primary);
                }
                let is_fav = self.favorites.is_favorite(path).unwrap_or(false);
                queue.push_back(AppCommand::MediaLoaded {
                    path: path.to_path_buf(),
                    content,
                    directory_index: nav_idx,
                    directory_len: nav_len,
                    is_favorite: is_fav,
                });

                let wrap = self.state.config.wrap_navigation;
                let neighbors: Vec<PathBuf> = [1, -1, 2, -2, 3]
                    .into_iter()
                    .filter_map(|offset| self.navigator.path_at_offset(offset, wrap))
                    .filter(|p| p != path)
                    .collect();
                self.prefetch.schedule_prefetch(neighbors);
            }
            Err(error) => {
                queue.push_back(AppCommand::MediaLoadFailed {
                    path: path.to_path_buf(),
                    error,
                });
            }
        }
    }

    fn perform_save(&self, target_path: &Path, overwrite_original: bool) -> DomainResult<()> {
        let primary = self
            .current_frame_image()
            .ok_or_else(|| AppError::InvalidEdit("no active image to save".into()))?;
        let _ = self.codecs.save_edited_image(
            &primary,
            &self.state.edit_stack,
            target_path,
            overwrite_original,
            self.state.config.jpeg_save_quality,
        )?;
        Ok(())
    }

    fn export_persistent_png(&self, filename: &str) -> DomainResult<PathBuf> {
        let primary = self
            .current_frame_image()
            .ok_or_else(|| AppError::InvalidEdit("no active image".into()))?;
        let baked = if self.state.edit_stack.is_dirty() {
            bake_edits(&primary, &self.state.edit_stack)?
        } else {
            primary
        };
        let bytes = self.codecs.encode(
            &baked,
            EncodeOptions {
                format: ImageFormatKind::Png,
                quality: 95,
            },
        )?;
        let out_dir = self.data_dir.clone().unwrap_or_else(std::env::temp_dir);
        if !out_dir.exists() {
            fs::create_dir_all(&out_dir).map_err(|e| AppError::Io {
                path: out_dir.clone(),
                reason: e.to_string(),
            })?;
        }
        let out_path = out_dir.join(filename);
        rv_codecs::write_atomic(&out_path, &bytes)?;
        Ok(out_path)
    }
}
