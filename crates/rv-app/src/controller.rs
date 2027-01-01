use crate::cache::{FileFingerprint, PrefetchCoordinator, Wake};
use crate::latest::Latest;
use crate::library::LibraryState;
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
    fingerprint: Option<FileFingerprint>,
    new_nav: Option<fn() -> Box<dyn DirectoryNavigator>>,
    scan: Latest<DomainResult<Box<dyn DirectoryNavigator>>>,
    library_scan: Latest<DomainResult<LibraryState>>,
    histogram: Latest<DomainResult<rv_domain::HistogramData>>,
    saving: Latest<AppCommand>,
    direction: isize,
    favorite: Latest<(PathBuf, bool)>,
    clipboard_pending: bool,
    pub video_frame: Option<DecodedImage>,
    pub library_busy: bool,
    preferences: Latest<(bool, bool)>,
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
        let os_dark = false;
        let reduced_motion = false;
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
            library_busy: false,
            preferences: Latest::default(),
            prefetch,
            fingerprint: None,
            new_nav: None,
            scan: Latest::default(),
            library_scan: Latest::default(),
            histogram: Latest::default(),
            saving: Latest::default(),
            direction: 1,
            favorite: Latest::default(),
            clipboard_pending: false,
            video_frame: None,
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
        active
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
    }

    pub fn apply_fs_event(&mut self, event: FsChangeEvent) {
        match &event {
            FsChangeEvent::Modified(p) | FsChangeEvent::Deleted(p) => {
                self.prefetch.invalidate(p);
            }
            FsChangeEvent::Renamed { from, to } => {
                self.prefetch.invalidate(from);
                self.prefetch.invalidate(to);
            }
            FsChangeEvent::Created(p) => self.prefetch.invalidate(p),
        }
        self.navigator.apply_fs_event(&event);
        self.state.browse_index = self.navigator.current_index();
        self.state.browse_len = self.navigator.len();
        let Some(active) = self.state.active_path.clone() else {
            return;
        };
        self.state.directory_index = self.navigator.entries().iter().position(|p| p == &active);
        self.state.directory_len = self.navigator.len();
        let affected = match event {
            FsChangeEvent::Renamed { from, to } if from == active => Some(to),
            FsChangeEvent::Renamed { to, .. } if to == active => Some(active.clone()),
            FsChangeEvent::Modified(p) | FsChangeEvent::Deleted(p) | FsChangeEvent::Created(p)
                if p == active =>
            {
                Some(active.clone())
            }
            _ => None,
        };
        if let Some(path) = affected {
            if self.state.is_saving
                || (path == active && FileFingerprint::from_path(&path) == self.fingerprint)
            {
                return;
            }
            self.state.conflicted = true;
            if self.state.edit_stack.is_dirty()
                || self.state.is_loading
                || self.state.confirming_delete
                || !path.is_file()
            {
                self.state.last_notice = Some(crate::StatusNotice {
                    is_error: true,
                    message_key: "file-conflict".into(),
                    detail: None,
                });
            } else {
                let mode = self.state.mode;
                self.dispatch(AppCommand::OpenPath(path));
                self.state.mode = mode;
            }
        }
    }

    pub fn dispatch(&mut self, initial_cmd: AppCommand) {
        let mut queue = VecDeque::new();
        queue.push_back(initial_cmd);

        while let Some(cmd) = queue.pop_front() {
            if let AppCommand::SaveCompleted {
                saved_path,
                overwrote_original: true,
                ..
            } = &cmd
            {
                self.fingerprint = FileFingerprint::from_path(saved_path);
            }
            let pasted = self.clipboard_pending && matches!(cmd, AppCommand::MediaLoaded { .. });
            let effects = reduce(&mut self.state, cmd);
            if pasted {
                self.clipboard_pending = false;
                self.state.active_path = None;
                self.state.directory_index = None;
                self.state.directory_len = 0;
                self.state.browse_index = None;
                self.state.browse_len = 0;
            }
            for effect in effects {
                self.execute_effect(effect, &mut queue);
            }
        }
    }

    pub fn is_async(&self) -> bool {
        self.prefetch.wake.is_some()
    }
    pub fn pick_guard_copy(&self) -> DomainResult<Option<PathBuf>> {
        let path = self
            .state
            .active_path
            .as_deref()
            .unwrap_or(Path::new("clipboard.png"));
        self.shell
            .pick_save_path(&rv_codecs::suggest_copy_path(path))
    }
    pub fn enable_async(&mut self, wake: Wake, new_nav: fn() -> Box<dyn DirectoryNavigator>) {
        if self.prefetch.wake.is_some() {
            let shell = self.shell.clone();
            self.preferences.submit(wake.clone(), move || {
                (shell.system_theme_is_dark(), shell.reduced_motion_enabled())
            });
        }
        self.new_nav = Some(new_nav);
        self.prefetch.wake = Some(wake);
    }

    pub fn poll_background(&mut self) -> bool {
        let mut changed = false;
        if let Some((dark, motion)) = self.preferences.take() {
            self.state.os_is_dark = dark;
            self.state.reduced_motion = motion;
            changed = true;
        }
        if let Some(cmd) = self.saving.take() {
            if let AppCommand::SaveCompleted { saved_path, .. } = &cmd {
                self.prefetch.invalidate(saved_path);
            }
            self.dispatch(cmd);
            changed = true;
        }
        while let Ok((id, image)) = self.prefetch.previews.try_recv() {
            if self.state.is_loading && id == self.prefetch.current_generation() {
                self.state.zoom.reset_fit();
                self.state.preview = Some(image);
                changed = true;
            }
        }
        for msg in self.prefetch.drain_completions() {
            self.finish_load(msg.path, msg.result, msg.fingerprint);
            changed = true;
        }
        if !self.state.is_loading {
            if let Some(scan) = self.scan.take() {
                match scan {
                    Ok(nav) if nav.current_path() == self.state.active_path.as_deref() => {
                        self.navigator = nav;
                        self.state.browse_index = self.navigator.current_index();
                        self.state.browse_len = self.navigator.len();
                        self.state.directory_index = self.state.browse_index;
                        self.state.directory_len = self.state.browse_len;
                        self.prefetch_neighbors();
                    }
                    Err(e) => self.dispatch(AppCommand::ActionFailed(e)),
                    _ => {}
                }
                changed = true;
            }
        }
        if let Some(result) = self.library_scan.take() {
            self.library_busy = false;
            match result {
                Ok(mut lib) => {
                    lib.search_query = self.state.library.search_query.clone();
                    lib.favorites_only = self.state.library.favorites_only;
                    lib.revision = self.state.library.revision.wrapping_add(1);
                    if lib.sort_by != self.state.library.sort_by {
                        lib.sort_by = self.state.library.sort_by;
                        lib.apply_sort();
                    } else {
                        lib.reindex();
                    }
                    self.state.library = lib;
                }
                Err(e) => self.dispatch(AppCommand::ActionFailed(e)),
            }
            changed = true;
        }
        if let Some((path, fav)) = self.favorite.take() {
            if self.state.active_path.as_ref() == Some(&path) {
                self.state.is_favorite = fav;
                changed = true;
            }
        }
        if let Some(hist) = self.histogram.take() {
            if self.state.is_inspector_open {
                match hist {
                    Ok(h) => self.state.active_histogram = Some(h),
                    Err(e) => self.dispatch(AppCommand::ActionFailed(e)),
                }
                changed = true;
            }
        }
        changed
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
        if let Some(frame) = &self.video_frame {
            return Some(frame.clone());
        }
        self.state
            .active_media
            .as_ref()
            .and_then(|m| m.frame_image(self.state.animation_frame_index))
    }

    fn execute_effect(&mut self, effect: AppEffect, queue: &mut VecDeque<AppCommand>) {
        match effect {
            AppEffect::LoadPath(path) => self.load_path_now(&path, queue),
            AppEffect::NavigateNext { wrap } => {
                self.direction = 1;
                if let Some(next) = self.navigator.next_path(wrap) {
                    self.load_path_now(&next, queue);
                }
            }
            AppEffect::NavigatePrev { wrap } => {
                self.direction = -1;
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
                self.favorite.cancel();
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
                let codecs = self.codecs.clone();
                let source = self.current_frame_image();
                let original = self.state.active_path.clone();
                let fp = self.fingerprint;
                let stack = self.state.edit_stack.clone();
                let quality = self.state.config.jpeg_save_quality;
                let target = target_path.clone();
                let save = move || -> DomainResult<()> {
                    let img = source.ok_or_else(|| AppError::InvalidEdit("No image".into()))?;
                    if !overwrite_original
                        && original.as_ref().is_some_and(|p| {
                            p == &target || same_file::is_same_file(p, &target).unwrap_or(false)
                        })
                    {
                        return Err(AppError::InvalidEdit(
                            "Choose a different file for a copy".into(),
                        ));
                    }
                    codecs.save_checked(
                        &img,
                        &stack,
                        &target,
                        overwrite_original,
                        quality,
                        || {
                            if overwrite_original {
                                verify_source(&target, fp)?;
                            }
                            Ok(())
                        },
                    )?;
                    Ok(())
                };
                if let Some(w) = self.prefetch.wake.clone() {
                    self.state.is_saving = true;
                    self.saving.submit(w, move || {
                        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(save))
                            .unwrap_or_else(|_| Err(AppError::InvalidEdit("Encoder failed".into())))
                        {
                            Ok(()) => AppCommand::SaveCompleted {
                                saved_path: target_path,
                                overwrote_original: overwrite_original,
                                pending_next,
                            },
                            Err(error) => AppCommand::SaveFailed {
                                error,
                                pending_next,
                            },
                        }
                    });
                    return;
                }
                let res = save();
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
            AppEffect::TrashCurrentFile(path) => match verify_source(&path, self.fingerprint)
                .and_then(|_| self.shell.trash_file(&path))
            {
                Ok(()) => {
                    self.prefetch.cache_mut().invalidate(&path);
                    let in_directory = self.navigator.entries().contains(&path);
                    self.navigator.apply_fs_event(&FsChangeEvent::Deleted(path));
                    let next_path = self
                        .navigator
                        .current_path()
                        .filter(|_| in_directory)
                        .map(Path::to_owned);
                    self.renderer.clear_image();
                    self.video_frame = None;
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
                match verify_source(&from, self.fingerprint)
                    .and_then(|_| self.shell.rename_file(&from, &to))
                {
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
                        self.state.browse_index = self.state.directory_index;
                        self.state.browse_len = self.state.directory_len;
                        self.fingerprint = FileFingerprint::from_path(&to);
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
                    self.prefetch.advance_generation();
                    self.scan.cancel();
                    self.video_frame = None;
                    self.clipboard_pending = true;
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
                    if let Some(w) = self.prefetch.wake.clone() {
                        self.state.active_histogram = None;
                        let stack = self.state.edit_stack.clone();
                        self.histogram.submit(w, move || {
                            bake_edits(&primary, &stack).map(|i| compute_histogram_rgba(&i.rgba))
                        });
                        return;
                    }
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
                if self.is_async() {
                    return;
                }
                if let Some(path) = self.state.active_path.clone() {
                    if let Ok(frame_img) = self.codecs.decode_video_frame_rgba(&path, ts_ms) {
                        let _ = self.renderer.upload_image(&frame_img);
                        self.video_frame = Some(frame_img);
                    }
                }
            }
            AppEffect::ScanLibraryFolder(folder) => {
                if let Some(w) = self.prefetch.wake.clone() {
                    self.library_busy = true;
                    let favorites = self.favorites.clone();
                    let mut lib = LibraryState::new(self.state.library.thumb_max_side);
                    lib.sort_by = self.state.library.sort_by;
                    self.library_scan.submit(w, move || {
                        lib.scan_folder(&folder, favorites.as_ref())?;
                        Ok(lib)
                    });
                    return;
                }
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
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.into());
        let path = absolute.as_path();
        self.state.preview = None;
        self.state.is_loading = true;
        self.histogram.cancel();
        if self.navigator.current_path() != Some(path) {
            if let (Some(w), Some(make)) = (self.prefetch.wake.clone(), self.new_nav) {
                let target = path.to_owned();
                self.state.browse_index = None;
                self.state.browse_len = 0;
                self.scan.submit(w, move || {
                    let mut nav = make();
                    nav.open_file(&target)?;
                    Ok(nav)
                });
            } else {
                let _ = self.navigator.open_file(path);
            }
        } else {
            self.state.browse_index = self.navigator.current_index();
            self.state.browse_len = self.navigator.len();
        }
        if self.prefetch.wake.is_some() {
            self.prefetch.request_active(path.into());
            return;
        }
        self.prefetch.advance_generation();
        self.prefetch.drain_completions();
        let fp = FileFingerprint::from_path(path);
        let result = if let Some(hit) = self.prefetch.cache_mut().get(path) {
            Ok(hit)
        } else {
            self.codecs.decode_file(path).map(|media| {
                let media = Arc::new(media);
                self.prefetch
                    .cache_mut()
                    .insert_with_fingerprint(path.into(), media.clone(), fp);
                media
            })
        };
        let cmd = self.loaded_command(path.into(), result, fp);
        queue.push_back(cmd);
    }

    fn finish_load(
        &mut self,
        path: PathBuf,
        result: DomainResult<Arc<MediaContent>>,
        fp: Option<FileFingerprint>,
    ) {
        let cmd = self.loaded_command(path, result, fp);
        self.dispatch(cmd);
    }
    fn loaded_command(
        &mut self,
        path: PathBuf,
        result: DomainResult<Arc<MediaContent>>,
        fp: Option<FileFingerprint>,
    ) -> AppCommand {
        let result = result.and_then(|m| {
            if let Some(image) = m.primary_image() {
                self.renderer.upload_image(&image)?;
            } else {
                self.renderer.clear_image();
            }
            Ok(m)
        });
        let content = match result {
            Ok(m) => m,
            Err(error) => {
                if let Some(active) = self.state.active_path.as_deref() {
                    if self.navigator.current_path() != Some(active) {
                        self.state.browse_index = self.navigator.current_index();
                        self.state.browse_len = self.navigator.len();
                    }
                }
                return AppCommand::MediaLoadFailed { path, error };
            }
        };
        self.video_frame = None;
        self.fingerprint = fp;
        let is_favorite = if let Some(w) = self.prefetch.wake.clone() {
            let repo = self.favorites.clone();
            let p = path.clone();
            self.favorite.submit(w, move || {
                let value = repo.is_favorite(&p).unwrap_or(false);
                (p, value)
            });
            false
        } else {
            self.favorites.is_favorite(&path).unwrap_or(false)
        };
        let (directory_index, directory_len) = if self.navigator.current_path() == Some(&path) {
            self.prefetch_neighbors();
            (
                self.navigator.current_index().unwrap_or_default(),
                self.navigator.len(),
            )
        } else {
            (0, 1)
        };
        AppCommand::MediaLoaded {
            path,
            content,
            directory_index,
            directory_len,
            is_favorite,
        }
    }
    fn prefetch_neighbors(&mut self) {
        let wrap = self.state.config.wrap_navigation;
        let neighbors = [1, -1, 2, 3, -2]
            .into_iter()
            .filter_map(|n| self.navigator.path_at_offset(n * self.direction, wrap))
            .filter(|p| {
                Some(p.as_path()) != self.navigator.current_path()
                    && !p
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| ImageFormatKind::from_extension(e).is_video())
            })
            .collect();
        self.prefetch.schedule_prefetch(neighbors);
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

fn verify_source(path: &Path, fp: Option<FileFingerprint>) -> DomainResult<()> {
    if fp.is_none() || FileFingerprint::from_path(path) != fp {
        return Err(AppError::Io {
            path: path.into(),
            reason: "File changed. Use Save a Copy.".into(),
        });
    }
    Ok(())
}
