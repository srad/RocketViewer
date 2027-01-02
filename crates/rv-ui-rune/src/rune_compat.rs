//! Isolation boundary (`rune_compat`) confining all `anomalyco/rune` API calls to one file.
//! Pinned and verified compiling cleanly against `anomalyco/rune` `#df5f7f73`.

#[cfg(feature = "rune-ui")]
pub mod native {
    use crate::cli::CliArgs;
    use crate::icons;
    use crate::offer::{self, Offers};
    use crate::theme::{self, StudioTheme, StudioThemeCache, ThemeRequest};
    use clap::Parser;
    use rune::{
        col, el, icon, row, spacer, text, App, AppSpec, ChromeInsets, CloseResponse, Color,
        ColorScheme, Cursor, Cx, Drag, El, Icon, ImageFilter, Key, KeyEvent, LaunchArgs, Phase,
        Pixels, ScrollSpec, Shadow, TextStyle, Titlebar, Tx, Waker, WheelEvent,
    };
    use rune_kit::{
        root as kit_root, Button, ButtonVariant, ControlSize, Dialog, IconButton,
        IconButtonVariant, Kit, ScrollBar, SegmentedControl, Switch,
    };
    use rv_app::latest::Latest;
    use rv_app::{AppCommand, LibraryEntry, LibraryState, SessionController};
    use rv_codecs::{bake_edits, CodecRegistry};
    use rv_domain::{
        AppMode, BackdropMode, ColorSpaceKind, CropAspectPreset, DecodedImage, DomainResult,
        EditOp, LibrarySortBy, MediaContent, MediaMetadata, NormalizedRect, PlaybackPositions,
        ThemeMode, ThumbnailCache, UnsavedDecision, ViewportRenderer, WallpaperStyle, ZoomView,
    };
    use rv_i18n::ALL_LOCALES;
    use rv_platform::DirectoryWatcher;
    use rv_render_wgpu::{TileCoord, TileRect, TiledImagePlan, TiledTexturePlanner};
    use rv_store::AppConfig;
    use std::collections::{HashMap, HashSet};
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver, SyncSender};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread::JoinHandle;
    use std::time::Duration;

    #[derive(Debug, Default)]
    pub struct SharedFrameState {
        latest_image: Option<DecodedImage>,
        rev: u64,
    }

    pub type SharedFrameHandle = Arc<Mutex<SharedFrameState>>;

    #[derive(Debug)]
    pub struct RunePixelsRenderer {
        active_meta: Option<MediaMetadata>,
        shared: SharedFrameHandle,
    }

    impl RunePixelsRenderer {
        pub fn new() -> (Self, SharedFrameHandle) {
            let shared = Arc::new(Mutex::new(SharedFrameState::default()));
            (
                Self {
                    active_meta: None,
                    shared: Arc::clone(&shared),
                },
                shared,
            )
        }
    }

    impl ViewportRenderer for RunePixelsRenderer {
        fn upload_image(&mut self, image: &DecodedImage) -> DomainResult<()> {
            self.active_meta = Some(image.metadata.clone());
            if let Ok(mut guard) = self.shared.lock() {
                guard.latest_image = Some(image.clone());
                guard.rev = guard.rev.wrapping_add(1);
            }
            Ok(())
        }

        fn clear_image(&mut self) {
            self.active_meta = None;
            if let Ok(mut guard) = self.shared.lock() {
                guard.latest_image = None;
                guard.rev = guard.rev.wrapping_add(1);
            }
        }

        fn has_image(&self) -> bool {
            self.active_meta.is_some()
        }

        fn active_metadata(&self) -> Option<&MediaMetadata> {
            self.active_meta.as_ref()
        }
    }

    struct ThumbJob {
        generation: u64,
        entry: LibraryEntry,
        max_side: u32,
    }

    struct ThumbReady {
        generation: u64,
        path: PathBuf,
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
    }

    struct ThumbnailWorker {
        generation: Arc<AtomicU64>,
        job_tx: Option<SyncSender<ThumbJob>>,
        result_rx: Receiver<ThumbReady>,
        handle: Option<JoinHandle<()>>,
    }

    impl std::fmt::Debug for ThumbnailWorker {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("ThumbnailWorker")
                .field("generation", &self.generation.load(Ordering::Relaxed))
                .finish()
        }
    }

    impl ThumbnailWorker {
        fn spawn(
            codecs: Arc<CodecRegistry>,
            cache: Arc<dyn ThumbnailCache>,
            waker_slot: Arc<OnceLock<Waker>>,
        ) -> Self {
            let generation = Arc::new(AtomicU64::new(1));
            let gen_worker = Arc::clone(&generation);
            let (job_tx, job_rx) = mpsc::sync_channel::<ThumbJob>(12);
            let (result_tx, result_rx) = mpsc::channel::<ThumbReady>();

            let handle = std::thread::Builder::new()
                .name("rv-thumb-worker".into())
                .spawn(move || {
                    while let Ok(job) = job_rx.recv() {
                        if gen_worker.load(Ordering::Acquire) != job.generation {
                            if let Some(w) = waker_slot.get() {
                                w();
                            }
                            continue;
                        }
                        let decoded =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                LibraryState::thumbnail_with(
                                    &job.entry,
                                    job.max_side,
                                    codecs.as_ref(),
                                    cache.as_ref(),
                                    |media| crate::playback::poster(media, job.max_side),
                                )
                                .ok()
                                .map(|(_, image)| image)
                            }))
                            .ok()
                            .flatten();
                        let (width, height, rgba) = decoded
                            .map(|i| (i.width, i.height, i.rgba))
                            .unwrap_or_default();
                        if result_tx
                            .send(ThumbReady {
                                generation: job.generation,
                                path: job.entry.path,
                                width,
                                height,
                                rgba,
                            })
                            .is_ok()
                        {
                            if let Some(waker) = waker_slot.get() {
                                waker();
                            }
                        }
                    }
                })
                .ok();

            Self {
                generation,
                job_tx: Some(job_tx),
                result_rx,
                handle,
            }
        }

        fn next_generation(&self) -> u64 {
            self.generation.fetch_add(1, Ordering::AcqRel) + 1
        }

        fn current_generation(&self) -> u64 {
            self.generation.load(Ordering::Acquire)
        }

        fn enqueue(&self, job: ThumbJob) -> bool {
            self.job_tx
                .as_ref()
                .is_some_and(|tx| tx.try_send(job).is_ok())
        }

        fn drain_ready(&self) -> Vec<ThumbReady> {
            let current = self.current_generation();
            let mut out = Vec::new();
            while let Ok(item) = self.result_rx.try_recv() {
                if item.generation == current {
                    out.push(item);
                }
            }
            out
        }
    }

    impl Drop for ThumbnailWorker {
        fn drop(&mut self) {
            self.generation.fetch_add(1, Ordering::AcqRel);
            self.job_tx.take();
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    struct Tiles {
        source: DecodedImage,
        plan: TiledImagePlan,
        visible: Vec<TileRect>,
        resident: HashMap<TileCoord, Pixels>,
        pending: Latest<Vec<(TileCoord, Pixels)>>,
    }

    impl Tiles {
        fn new(source: DecodedImage) -> Self {
            let plan = TiledTexturePlanner {
                tile_size: 1024,
                gutter: 2,
                ..Default::default()
            }
            .plan(source.width, source.height);
            Self {
                source,
                plan,
                visible: Vec::new(),
                resident: HashMap::new(),
                pending: Latest::default(),
            }
        }
        /// The tiles in the window when the picture lies at `rect`, or none where the overview is
        /// sharp enough.
        fn needed(&self, rect: [f32; 4], window: [f32; 2], dpi: f32) -> Vec<TileRect> {
            let [x, y, w, h] = rect;
            if w.max(h) * dpi <= 2048. {
                return Vec::new();
            }
            TiledTexturePlanner::default().visible_tiles(
                &self.plan,
                -x / w,
                -y / h,
                (window[0] - x) / w,
                (window[1] - y) / h,
                0,
            )
        }
        /// Loads the tiles for a picture that lies at `rect`, or is on its way there.
        fn update(
            &mut self,
            rect: [f32; 4],
            window: [f32; 2],
            dpi: f32,
            budget: usize,
            wake: rv_app::cache::Wake,
        ) -> bool {
            let mut changed = false;
            if let Some(done) = self.pending.take() {
                self.resident.extend(done);
                changed = true;
            }
            let visible = self.needed(rect, window, dpi);
            if visible == self.visible {
                return changed;
            }
            self.visible = visible;
            self.pending.cancel();
            let missing: Vec<_> = self
                .visible
                .iter()
                .filter(|t| !self.resident.contains_key(&t.coord))
                .copied()
                .collect();
            let needed: usize = self.visible.iter().map(TileRect::byte_size_rgba8).sum();
            if needed > budget {
                self.visible.clear();
                self.resident.clear();
                return changed;
            }
            if (self.resident.len() + missing.len()) * 1028 * 1028 * 4 > budget {
                self.resident
                    .retain(|coord, _| self.visible.iter().any(|t| t.coord == *coord));
            }
            if !missing.is_empty() {
                let img = self.source.clone();
                self.pending.submit(wake, move || {
                    missing
                        .into_iter()
                        .map(|t| {
                            let mut pixels = Vec::with_capacity(t.byte_size_rgba8());
                            for y in t.padded_y..t.padded_y + t.padded_h {
                                let start =
                                    (y as usize * img.width as usize + t.padded_x as usize) * 4;
                                pixels.extend_from_slice(
                                    &img.rgba[start..start + t.padded_w as usize * 4],
                                );
                            }
                            (t.coord, Pixels::from_rgba(t.padded_w, t.padded_h, pixels))
                        })
                        .collect()
                });
            }
            true
        }
        /// The tiles in the window, or none if the overview has to do because some are missing.
        fn draw(&self, rect: [f32; 4], window: [f32; 2], dpi: f32, filter: ImageFilter) -> Vec<El> {
            let [x, y, w, h] = rect;
            let sx = w / self.source.width as f32;
            let sy = h / self.source.height as f32;
            let tiles = self.needed(rect, window, dpi).into_iter().map(|t| {
                let pixels = self.resident.get(&t.coord)?;
                let tile = el()
                    .key(format!("tile-{}-{}", t.coord.col, t.coord.row))
                    .absolute(x + t.valid_x as f32 * sx, y + t.valid_y as f32 * sy)
                    .size(t.valid_w as f32 * sx, t.valid_h as f32 * sy)
                    .clip_rounded(0.)
                    .child(
                        el().absolute(
                            -((t.valid_x - t.padded_x) as f32) * sx,
                            -((t.valid_y - t.padded_y) as f32) * sy,
                        )
                        .size(t.padded_w as f32 * sx, t.padded_h as f32 * sy)
                        .pixels(pixels)
                        .image_filter(filter),
                    );
                Some(tile)
            });
            tiles.collect::<Option<_>>().unwrap_or_default()
        }
    }

    /// How long a zoom takes on screen.
    const ZOOM_SECONDS: f64 = 0.15;

    /// A zoom on its way from one view of a picture to the one that the app state asks for.
    struct ZoomMotion {
        picture: (Option<PathBuf>, Option<(u32, u32)>),
        from: ZoomView,
        shown: ZoomView,
        started: f64,
    }

    pub struct RuneShellState {
        /// A file or folder from the command line, of this start or of a later one.
        open_request: Option<PathBuf>,
        viewport: [f32; 2],
        dpi: f32,
        player: Option<crate::playback::Player>,
        positions: Option<Arc<dyn PlaybackPositions>>,
        preview_id: Option<Arc<[u8]>>,
        prepared: Latest<DomainResult<(DecodedImage, Option<DecodedImage>)>>,
        tiles: Option<Tiles>,
        zoom_motion: Option<ZoomMotion>,
        pub controller: SessionController,
        shared_frame: SharedFrameHandle,
        display_pixels: Pixels,
        checker_pixels: Pixels,
        synced_frame_rev: u64,
        synced_edit_ops: Vec<EditOp>,
        pub display_dims: (u32, u32),
        waker_slot: Arc<OnceLock<Waker>>,
        watcher: Option<DirectoryWatcher>,
        library_watcher: Option<(PathBuf, DirectoryWatcher)>,
        watched_dir: Option<PathBuf>,
        thumb_worker: ThumbnailWorker,
        thumb_pixels: HashMap<PathBuf, Pixels>,
        thumb_requested: HashSet<PathBuf>,
        visible: std::ops::Range<usize>,
        thumb_revision: u64,
        last_title: String,
        last_fullscreen: bool,
        last_theme_mode: ThemeMode,
        last_poll_secs: Option<f64>,
        drag_last_delta: [f32; 2],
        drag_start_pan: (f32, f32),
        is_panning: bool,
        theme_cache: StudioThemeCache,
        pub is_settings_open: bool,
        offers: Option<Offers>,
    }

    impl std::fmt::Debug for RuneShellState {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("RuneShellState")
                .field("controller", &self.controller)
                .field("display_dims", &self.display_dims)
                .field("watched_dir", &self.watched_dir)
                .field("cached_thumbs", &self.thumb_pixels.len())
                .field("is_settings_open", &self.is_settings_open)
                .finish()
        }
    }

    impl RuneShellState {
        pub fn new(
            controller: SessionController,
            shared_frame: SharedFrameHandle,
            codecs: Arc<CodecRegistry>,
            thumb_cache: Arc<dyn ThumbnailCache>,
        ) -> Self {
            let waker_slot = Arc::new(OnceLock::new());
            let thumb_worker = ThumbnailWorker::spawn(codecs, thumb_cache, Arc::clone(&waker_slot));
            let last_title = controller.state.window_title();
            let last_fullscreen = controller.state.is_fullscreen;
            let last_theme_mode = controller.state.config.theme;
            let mut state = Self {
                player: None,
                positions: None,
                open_request: None,
                viewport: [1200., 720.],
                dpi: 1.,
                preview_id: None,
                prepared: Latest::default(),
                tiles: None,
                zoom_motion: None,
                controller,
                shared_frame,
                display_pixels: Pixels::new(),
                checker_pixels: build_checkerboard_pixels(),
                synced_frame_rev: 0,
                synced_edit_ops: Vec::new(),
                display_dims: (0, 0),
                waker_slot,
                watcher: None,
                library_watcher: None,
                watched_dir: None,
                thumb_worker,
                thumb_pixels: HashMap::new(),
                thumb_requested: HashSet::new(),
                visible: 0..24,
                thumb_revision: 0,
                last_title,
                last_fullscreen,
                last_theme_mode,
                last_poll_secs: None,
                drag_last_delta: [0.0, 0.0],
                drag_start_pan: (0.0, 0.0),
                is_panning: false,
                theme_cache: StudioThemeCache::default(),
                is_settings_open: false,
                offers: None,
            };
            state.sync_pixels();
            state
        }

        fn sync_pixels(&mut self) -> bool {
            if let Some(preview) = &self.controller.state.preview {
                if self
                    .preview_id
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(p, &preview.rgba))
                {
                    return false;
                }
                self.preview_id = Some(preview.rgba.clone());
                self.display_dims = (preview.metadata.width, preview.metadata.height);
                self.display_pixels
                    .set_shared(preview.width, preview.height, preview.rgba.clone());
                self.tiles = None;
                self.prepared.cancel();
                return true;
            }
            let had_preview = self.preview_id.take().is_some();
            if had_preview {
                self.synced_frame_rev = u64::MAX;
            }
            let rev = self
                .shared_frame
                .lock()
                .map_or(self.synced_frame_rev, |g| g.rev);
            let current_ops = self.controller.state.edit_stack.ops();
            if rev == self.synced_frame_rev && current_ops == self.synced_edit_ops.as_slice() {
                if let Some(result) = self.prepared.take() {
                    match result {
                        Ok((full, overview)) => self.present(full, overview),
                        Err(e) => self.controller.dispatch(AppCommand::ActionFailed(e)),
                    }
                    return true;
                }
                return self.update_tiles();
            }
            self.prepared.cancel();
            self.synced_frame_rev = rev;
            self.synced_edit_ops = current_ops.to_vec();
            let latest = self
                .shared_frame
                .lock()
                .ok()
                .and_then(|g| g.latest_image.clone());
            match latest {
                Some(base) => {
                    let stack = self.controller.state.edit_stack.clone();
                    let large = base.width.max(base.height) > 4096;
                    let prepare = move || {
                        let img = bake_edits(&base, &stack)?;
                        let overview = if img.width.max(img.height) > 4096 {
                            Some(rv_codecs::generate_thumbnail(&img, 2048)?)
                        } else {
                            None
                        };
                        Ok((img, overview))
                    };
                    if self.controller.is_async() && (large || !current_ops.is_empty()) {
                        if !had_preview
                            && self.display_dims != (0, 0)
                            && self.synced_edit_ops.is_empty()
                        {
                            self.tiles = None;
                            self.display_pixels.set(0, 0, Vec::new());
                            self.display_dims = (0, 0);
                        }
                        let slot = self.waker_slot.clone();
                        self.prepared.submit(
                            Arc::new(move || {
                                if let Some(w) = slot.get() {
                                    w();
                                }
                            }),
                            prepare,
                        );
                    } else {
                        match prepare() {
                            Ok((img, overview)) => self.present(img, overview),
                            Err(e) => self.controller.dispatch(AppCommand::ActionFailed(e)),
                        }
                    }
                }
                None => {
                    self.tiles = None;
                    self.display_dims = (0, 0);
                    self.display_pixels.set(0, 0, Vec::new());
                }
            }
            true
        }

        fn present(&mut self, full: DecodedImage, overview: Option<DecodedImage>) {
            self.display_dims = (full.width, full.height);
            let view = overview.as_ref().unwrap_or(&full);
            self.display_pixels
                .set_shared(view.width, view.height, view.rgba.clone());
            self.tiles = overview.map(|_| Tiles::new(full));
            self.update_tiles();
        }

        fn update_tiles(&mut self) -> bool {
            if self.tiles.is_none() {
                return false;
            }
            let (window, dpi) = (self.viewport, self.dpi);
            let Some((x, y, dw, dh, _)) = self
                .zoom_target(window, dpi)
                .and_then(|view| compute_viewport_image_rect(self, view, window, dpi))
            else {
                return false;
            };
            let slot = self.waker_slot.clone();
            let budget = self
                .controller
                .state
                .config
                .vram_tile_budget_mb
                .saturating_mul(1024 * 1024);
            self.tiles.as_mut().unwrap().update(
                [x, y, dw, dh],
                window,
                dpi,
                budget,
                Arc::new(move || {
                    if let Some(w) = slot.get() {
                        w();
                    }
                }),
            )
        }

        /// The size of the picture with its edits.
        fn picture_size(&self) -> Option<(u32, u32)> {
            if self.display_dims.0 > 0 && self.display_dims.1 > 0 {
                return Some(self.display_dims);
            }
            let st = &self.controller.state;
            let meta = st.active_media.as_ref()?.metadata()?;
            Some(st.edit_stack.effective_dimensions(meta.width, meta.height))
        }

        /// The view that the app state asks for.
        fn zoom_target(&self, [w, h]: [f32; 2], dpi: f32) -> Option<ZoomView> {
            let (img_w, img_h) = self.picture_size()?;
            let zoom = self.controller.state.display_zoom();
            Some(zoom.view(img_w, img_h, w, h, dpi.max(0.25)))
        }

        /// The view on screen, which may still be on its way to the target.
        fn zoom_on_screen(&self, window: [f32; 2], dpi: f32) -> Option<ZoomView> {
            match &self.zoom_motion {
                Some(motion) => Some(motion.shown),
                None => self.zoom_target(window, dpi),
            }
        }

        /// Lets the next change of the zoom start from what is on screen now.
        fn start_zoom(&mut self, now: f64) {
            self.step_zoom(now);
            if let Some(from) = self.zoom_on_screen(self.viewport, self.dpi) {
                self.zoom_motion = Some(ZoomMotion {
                    picture: self.picture(),
                    from,
                    shown: from,
                    started: now,
                });
            }
        }

        /// Moves a running zoom on to `now`. It ends at the target, or when the picture changes.
        fn step_zoom(&mut self, now: f64) -> bool {
            let Some(mut motion) = self.zoom_motion.take() else {
                return false;
            };
            let target = self.zoom_target(self.viewport, self.dpi);
            if let Some(target) = target.filter(|_| motion.picture == self.picture()) {
                let t = ((now - motion.started) / ZOOM_SECONDS).clamp(0., 1.) as f32;
                motion.shown = motion.from.approach(target, 1. - (1. - t).powi(3));
                if motion.shown != target {
                    self.zoom_motion = Some(motion);
                }
            }
            true
        }

        /// Tells pictures apart while one of them zooms.
        fn picture(&self) -> (Option<PathBuf>, Option<(u32, u32)>) {
            let st = &self.controller.state;
            let path = match &st.preview {
                Some(preview) => Some(preview.metadata.path.clone()),
                None => st.active_path.clone(),
            };
            (path, self.picture_size())
        }

        fn sync_watcher(&mut self) {
            let lib = &self.controller.state.library;
            let path = lib
                .current_folder
                .as_ref()
                .filter(|_| self.controller.state.mode == AppMode::Library);
            if self.library_watcher.as_ref().map(|(path, _)| path) != path {
                let slot = self.waker_slot.clone();
                self.library_watcher = path.and_then(|path| {
                    DirectoryWatcher::watch_with_notify(path, move || {
                        if let Some(w) = slot.get() {
                            w()
                        }
                    })
                    .ok()
                    .map(|w| (path.clone(), w))
                });
            }
            let desired = self.controller.current_directory();
            if desired == self.watched_dir {
                return;
            }
            self.watcher = None;
            self.watched_dir = desired.clone();
            if let Some(dir) = desired {
                let waker_slot = Arc::clone(&self.waker_slot);
                match DirectoryWatcher::watch_with_notify(&dir, move || {
                    if let Some(waker) = waker_slot.get() {
                        waker();
                    }
                }) {
                    Ok(w) => self.watcher = Some(w),
                    Err(e) => {
                        tracing::warn!(dir = %dir.display(), error = %e, "failed to watch directory");
                    }
                }
            }
        }

        fn sync_library_thumbnails(&mut self) {
            let lib = &self.controller.state.library;
            if self.controller.state.mode != AppMode::Library && self.thumb_requested.is_empty() {
                return;
            }
            if self.controller.state.mode != AppMode::Library || self.thumb_revision != lib.revision
            {
                self.thumb_revision = lib.revision;
                self.thumb_pixels.clear();
                self.thumb_requested.clear();
                self.thumb_worker.next_generation();
                if self.controller.state.mode != AppMode::Library {
                    return;
                }
            }
            let max_side = lib.thumb_max_side.clamp(64, 512);
            let end = self.visible.end.saturating_add(12).min(lib.indices.len());
            let start = self.visible.start.saturating_sub(12).min(end);
            let wanted: HashSet<_> = lib.indices[start..end]
                .iter()
                .map(|&i| &lib.entries[i].path)
                .collect();
            self.thumb_pixels.retain(|p, _| wanted.contains(p));
            self.thumb_requested.retain(|p| wanted.contains(p));
            for pos in self.visible.start.min(end)..end {
                let entry = &lib.entries[lib.indices[pos]];
                if self.thumb_requested.contains(&entry.path) {
                    continue;
                }
                if !self.thumb_worker.enqueue(ThumbJob {
                    generation: self.thumb_worker.current_generation(),
                    entry: entry.clone(),
                    max_side,
                }) {
                    break;
                }
                self.thumb_requested.insert(entry.path.clone());
            }
        }

        fn sync_window_tx(&mut self, tx: &mut Tx) {
            let next_title = self.controller.state.window_title();
            if next_title != self.last_title {
                self.last_title = next_title.clone();
                tx.set_title(next_title);
            }
            let next_fs = self.controller.state.is_fullscreen;
            if next_fs != self.last_fullscreen {
                self.last_fullscreen = next_fs;
                tx.set_full_screen(next_fs);
            }
            let next_theme = self.controller.state.config.theme;
            if next_theme != self.last_theme_mode {
                self.last_theme_mode = next_theme;
                tx.set_color_scheme(theme_mode_to_color_scheme(next_theme));
            }
            if self.controller.state.should_exit {
                tx.close_window();
            }
            if let Some(delay) = self.next_timer_delay() {
                tx.wake_after(delay);
            }
        }

        fn next_timer_delay(&self) -> Option<Duration> {
            if self.zoom_motion.is_some() {
                // Rune turns this into the next frame of the display.
                return Some(Duration::ZERO);
            }
            let st = &self.controller.state;
            let mut min_ms: Option<u64> = None;

            if st.animation_playing && st.mode == AppMode::Viewer && !st.is_loading {
                if let Some(MediaContent::Animated { frames, .. }) = st.active_media.as_deref() {
                    if frames.len() > 1 {
                        let idx = st.animation_frame_index % frames.len();
                        let delay = frames[idx].delay_ms.max(10);
                        let rem = delay.saturating_sub(st.animation_accum_ms).max(1);
                        min_ms = Some(min_ms.map_or(rem as u64, |m| m.min(rem as u64)));
                    }
                }
            }

            if st.is_fullscreen && st.chrome_visible {
                let rem = st
                    .config
                    .auto_hide_chrome_ms
                    .saturating_sub(st.chrome_idle_ms)
                    .max(50) as u64;
                min_ms = Some(min_ms.map_or(rem, |m| m.min(rem)));
            }

            min_ms.map(Duration::from_millis)
        }

        fn sync_playback(&mut self, seek: bool) -> bool {
            if !self.controller.is_async() {
                return false;
            }
            let state = &mut self.controller.state;
            let (Some(media), Some(transport)) = (&state.active_media, &mut state.video_transport)
            else {
                self.player = None;
                return false;
            };
            if state.is_loading || state.mode != AppMode::Viewer {
                self.player = None;
                return false;
            }
            if self
                .player
                .as_ref()
                .is_none_or(|p| !Arc::ptr_eq(&p.media, media))
            {
                let slot = self.waker_slot.clone();
                self.player = Some(crate::playback::Player::start(
                    media.clone(),
                    transport,
                    self.positions.clone(),
                    Arc::new(move || {
                        if let Some(w) = slot.get() {
                            w()
                        }
                    }),
                ));
            }
            let player = self.player.as_ref().unwrap();
            let result = player.take();
            if let Some(reason) = result.error {
                transport.playing = false;
                state.last_notice = Some(rv_app::StatusNotice {
                    is_error: true,
                    message_key: "err-decode-failed".into(),
                    detail: Some(reason),
                });
                return true;
            }
            if !seek {
                if let Some(ms) = result.position {
                    transport.position_ms = ms;
                }
                if result.ended {
                    transport.playing = false;
                    transport.position_ms = transport.track.duration_ms;
                }
            }
            player.sync(transport, seek);
            if let Some(rgba) = result.frame {
                let (width, height) = (transport.track.width, transport.track.height);
                self.display_dims = (width, height);
                self.display_pixels.set_shared(width, height, rgba.clone());
                self.controller.video_frame = Some(DecodedImage {
                    width,
                    height,
                    rgba,
                    metadata: media.metadata().unwrap().clone(),
                });
                return true;
            }
            result.ended
        }

        fn dispatch_cmd(&mut self, cmd: AppCommand, tx: &mut Tx) {
            let seek = matches!(
                cmd,
                AppCommand::VideoStepForward
                    | AppCommand::VideoStepBackward
                    | AppCommand::VideoSeekMs(_)
            ) || matches!(cmd, AppCommand::VideoTogglePlay)
                && self
                    .controller
                    .state
                    .video_transport
                    .as_ref()
                    .is_some_and(|v| !v.playing && v.position_ms >= v.track.duration_ms);
            let zooms = matches!(
                cmd,
                AppCommand::ZoomAt { .. }
                    | AppCommand::ToggleZoomFitOrActual
                    | AppCommand::ResetZoomFit
            );
            if zooms && self.controller.state.config.animate_zoom {
                self.start_zoom(tx.clock());
            }
            self.controller.dispatch(cmd);
            self.sync_playback(seek);
            self.sync_pixels();
            self.sync_watcher();
            self.sync_library_thumbnails();
            self.sync_window_tx(tx);
        }
    }

    fn build_checkerboard_pixels() -> Pixels {
        // 24x24 RGBA8 tile with 12x12 squares matching image_viewport.wgsl
        let mut rgba = vec![0u8; 24 * 24 * 4];
        for y in 0..24 {
            for x in 0..24 {
                let even = ((x / 12) + (y / 12)) % 2 == 0;
                let color = if even {
                    [87, 87, 92, 255]
                } else {
                    [61, 61, 66, 255]
                };
                let idx = (y * 24 + x) * 4;
                rgba[idx..idx + 4].copy_from_slice(&color);
            }
        }
        Pixels::from_rgba(24, 24, rgba)
    }

    /// Hands this start to the running window of the same edition, if there is one.
    pub fn running_window_takes_over(data_dir: &Path) -> bool {
        !rune::single_instance(&instance_id(data_dir))
    }

    /// The installed app, each portable copy and development builds have their own window.
    fn instance_id(data_dir: &Path) -> String {
        let mut hasher = DefaultHasher::new();
        rv_store::normalize_path_key(data_dir).hash(&mut hasher);
        let build = if cfg!(debug_assertions) { ".dev" } else { "" };
        // The hash follows a letter because Linux also uses the id as a D-Bus name.
        format!("rocketviewer.i{:016x}{build}", hasher.finish())
    }

    impl RuneShellState {
        /// Takes over a later start of the app. `launch` holds its command line and folder.
        fn receive(&mut self, launch: LaunchArgs) {
            let args = std::iter::once("rocketviewer".into()).chain(launch.args);
            let file = CliArgs::try_parse_from(args).ok().and_then(|a| a.file);
            if let Some(file) = file {
                self.open_request = Some(launch.cwd.unwrap_or_default().join(file));
                self.is_settings_open = false;
            }
        }

        /// Opens what the command line asked for, once no question, save or reload is in the way.
        fn open_requested(&mut self) -> bool {
            if !self.controller.state.can_open() {
                return false;
            }
            let Some(target) = self.open_request.take() else {
                return false;
            };
            let command = if self.shows_picture(&target) {
                AppCommand::SwitchMode(AppMode::Viewer)
            } else if target.is_dir() {
                AppCommand::LibraryOpenFolder(target)
            } else {
                AppCommand::OpenPath(target)
            };
            self.controller.dispatch(command);
            true
        }

        /// Whether `file` is open as it is on disk. Loading it again would only lose the zoom and
        /// unsaved edits. Videos don't count, because opening one again should play it.
        fn shows_picture(&self, file: &Path) -> bool {
            let st = &self.controller.state;
            let absolute = |path: &Path| std::path::absolute(path).ok();
            !st.is_loading
                && !st.conflicted
                && st.video_transport.is_none()
                && st.active_path.as_deref().and_then(absolute) == absolute(file)
        }

        /// The format on screen, unless the offer has to make room for something else.
        fn offer_format(&self) -> Option<&'static str> {
            let st = &self.controller.state;
            let free = st.mode == AppMode::Viewer
                && !st.is_fullscreen
                && !st.confirming_delete
                && !st.guard.is_prompt_open()
                && st.last_notice.is_none();
            st.active_path
                .as_deref()
                .filter(|_| free)
                .and_then(offer::format)
        }
    }

    fn setup(s: &mut RuneShellState, waker: Waker) {
        #[cfg(windows)]
        if s.controller.is_async() && !rv_platform::shell::is_portable() {
            s.offers = Some(Offers::new(
                Arc::new(rv_platform::defaults::WindowsDefaults),
                crate::paths::AppPaths::resolve().data_dir,
                waker.clone(),
            ));
        }
        let _ = s.waker_slot.set(waker);
        if s.controller.is_async() {
            let slot = s.waker_slot.clone();
            s.controller.enable_async(
                Arc::new(move || {
                    if let Some(w) = slot.get() {
                        w();
                    }
                }),
                || Box::new(rv_platform::FsDirectoryNavigator::new()),
            );
        }
        s.open_requested();
        s.sync_pixels();
        s.sync_watcher();
        s.sync_library_thumbnails();
    }

    fn poll(s: &mut RuneShellState, now_secs: f64, tx: &mut Tx) -> bool {
        let previous_media = s.controller.state.active_media.clone();
        let mut changed = s.controller.poll_background();
        changed |= s.open_requested();
        let (visible, loading) = (s.offer_format(), s.controller.state.is_loading);
        if let Some(o) = &mut s.offers {
            changed |= o.poll(visible, loading);
            if o.take_failure() {
                s.controller.state.last_notice = Some(rv_app::StatusNotice {
                    is_error: true,
                    message_key: "err-os-action-failed".into(),
                    detail: Some("ms-settings:defaultapps".into()),
                });
            }
        }
        if s.controller.state.active_media.as_ref().is_some_and(|m| {
            previous_media
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, m))
        }) {
            s.last_poll_secs = None;
        }

        if let Some(watcher) = &s.watcher {
            let events = watcher.drain_events();
            if !events.is_empty() {
                for ev in events {
                    s.controller.apply_fs_event(ev);
                }
                changed = true;
            }
        }

        if let Some((folder, watcher)) = &s.library_watcher {
            if s.controller.state.mode == AppMode::Library
                && !s.controller.library_busy
                && !watcher.drain_events().is_empty()
            {
                s.controller
                    .dispatch(AppCommand::LibraryOpenFolder(folder.clone()));
            }
        }
        let ready_thumbs = s.thumb_worker.drain_ready();
        if !ready_thumbs.is_empty() {
            for item in ready_thumbs {
                if item.width == 0 || !s.thumb_requested.contains(&item.path) {
                    continue;
                }
                s.thumb_pixels.insert(
                    item.path,
                    Pixels::from_shared(item.width, item.height, item.rgba),
                );
                changed = true;
            }
        }

        let elapsed_ms = match s.last_poll_secs {
            Some(prev) if now_secs >= prev => ((now_secs - prev) * 1000.0).round() as u32,
            _ => 0,
        };
        s.last_poll_secs = Some(now_secs);

        if elapsed_ms > 0 {
            let anim_playing = s.controller.state.animation_playing
                && matches!(
                    s.controller.state.active_media.as_deref(),
                    Some(MediaContent::Animated { frames, .. }) if frames.len() > 1
                );
            if anim_playing {
                let prev_idx = s.controller.state.animation_frame_index;
                s.controller
                    .dispatch(AppCommand::TickAnimation { elapsed_ms });
                if s.controller.state.animation_frame_index != prev_idx {
                    changed = true;
                }
            }

            if s.controller.state.is_fullscreen && s.controller.state.chrome_visible {
                // The video bar must not vanish under a resting pointer or in mid-drag.
                s.controller
                    .dispatch(if tx.is_hovered("rv-video-bar-wrap") {
                        AppCommand::PointerMoved
                    } else {
                        AppCommand::TickChromeAutoHide { elapsed_ms }
                    });
                changed |= !s.controller.state.chrome_visible;
            }
        }

        if s.sync_pixels() {
            changed = true;
        }
        changed |= s.sync_playback(false);
        changed |= s.step_zoom(now_secs);
        s.sync_watcher();
        s.sync_library_thumbnails();
        s.sync_window_tx(tx);
        changed
    }

    fn handle_close_request(s: &mut RuneShellState, tx: &mut Tx) -> CloseResponse {
        if s.controller.state.should_exit {
            return CloseResponse::Close;
        }
        s.dispatch_cmd(AppCommand::RequestCloseWindow, tx);
        if s.controller.state.should_exit {
            CloseResponse::Close
        } else {
            CloseResponse::Defer
        }
    }

    fn handle_key(s: &mut RuneShellState, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if s.controller.state.confirming_delete {
            if matches!(ev.key, Key::Escape) {
                s.dispatch_cmd(AppCommand::ConfirmDelete(false), tx);
            }
            return true;
        }
        if ev.is_command(',') {
            s.is_settings_open = !s.is_settings_open;
            return true;
        }
        if s.is_settings_open {
            if matches!(ev.key, Key::Escape) {
                s.is_settings_open = false;
                return true;
            }
            return false;
        }
        if ev.is_command('z') {
            if ev.mods.shift {
                s.dispatch_cmd(AppCommand::Redo, tx);
            } else {
                s.dispatch_cmd(AppCommand::Undo, tx);
            }
            return true;
        }
        if ev.is_command('y') {
            s.dispatch_cmd(AppCommand::Redo, tx);
            return true;
        }
        if ev.is_command('c') {
            s.dispatch_cmd(AppCommand::CopyToClipboard, tx);
            return true;
        }
        if ev.is_command('v') {
            s.dispatch_cmd(AppCommand::PasteFromClipboard, tx);
            return true;
        }
        if ev.is_command('s') {
            s.dispatch_cmd(AppCommand::RequestSaveAs, tx);
            return true;
        }

        match &ev.key {
            Key::Right => {
                s.dispatch_cmd(AppCommand::NextImage, tx);
                true
            }
            Key::Left => {
                s.dispatch_cmd(AppCommand::PrevImage, tx);
                true
            }
            Key::Home => {
                s.dispatch_cmd(AppCommand::FirstImage, tx);
                true
            }
            Key::End => {
                s.dispatch_cmd(AppCommand::LastImage, tx);
                true
            }
            Key::Delete => {
                s.dispatch_cmd(AppCommand::RequestDeleteCurrent, tx);
                true
            }
            Key::Function(11) => {
                s.dispatch_cmd(AppCommand::ToggleFullscreen, tx);
                true
            }
            Key::Escape => {
                if s.controller.state.guard.is_prompt_open() {
                    s.dispatch_cmd(AppCommand::ResolveUnsavedGuard(UnsavedDecision::Cancel), tx);
                } else if s.controller.state.is_crop_mode {
                    s.dispatch_cmd(AppCommand::ToggleCropMode, tx);
                } else if s.controller.state.is_resize_dialog_open {
                    s.dispatch_cmd(AppCommand::ToggleResizeDialog, tx);
                } else if s.controller.state.is_fullscreen {
                    s.dispatch_cmd(AppCommand::ToggleFullscreen, tx);
                } else if s.controller.state.last_notice.is_some() {
                    s.dispatch_cmd(AppCommand::ClearNotice, tx);
                } else {
                    return false;
                }
                true
            }
            Key::Text(ch) if !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt => match ch.as_str() {
                " " => {
                    if s.controller.state.video_transport.is_some() {
                        s.dispatch_cmd(AppCommand::VideoTogglePlay, tx);
                    } else if matches!(
                        s.controller.state.active_media.as_deref(),
                        Some(MediaContent::Animated { frames, .. }) if frames.len() > 1
                    ) {
                        s.dispatch_cmd(AppCommand::ToggleAnimationPlayback, tx);
                    } else {
                        s.dispatch_cmd(AppCommand::NextImage, tx);
                    }
                    true
                }
                "f" | "F" => {
                    s.dispatch_cmd(AppCommand::ToggleFullscreen, tx);
                    true
                }
                "i" | "I" => {
                    s.dispatch_cmd(AppCommand::ToggleInspector, tx);
                    true
                }
                "r" | "R" => {
                    s.dispatch_cmd(AppCommand::RotateRight, tx);
                    true
                }
                "0" => {
                    s.dispatch_cmd(AppCommand::ResetZoomFit, tx);
                    true
                }
                "1" => {
                    s.dispatch_cmd(AppCommand::ToggleZoomFitOrActual, tx);
                    true
                }
                "+" | "=" => {
                    let dpi = tx.scale();
                    s.dispatch_cmd(
                        AppCommand::ZoomAt {
                            factor: 1.25,
                            cursor_nx: 0.5,
                            cursor_ny: 0.5,
                            viewport_w: s.viewport[0],
                            viewport_h: s.viewport[1],
                            dpi_scale: dpi,
                        },
                        tx,
                    );
                    true
                }
                "-" | "_" => {
                    let dpi = tx.scale();
                    s.dispatch_cmd(
                        AppCommand::ZoomAt {
                            factor: 0.8,
                            cursor_nx: 0.5,
                            cursor_ny: 0.5,
                            viewport_w: s.viewport[0],
                            viewport_h: s.viewport[1],
                            dpi_scale: dpi,
                        },
                        tx,
                    );
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn theme_mode_to_color_scheme(mode: ThemeMode) -> ColorScheme {
        match mode {
            ThemeMode::System => ColorScheme::System,
            ThemeMode::Light => ColorScheme::Light,
            ThemeMode::Dark => ColorScheme::Dark,
        }
    }

    #[cfg(test)]
    pub fn build_app(
        controller: SessionController,
        shared_frame: SharedFrameHandle,
        codecs: Arc<CodecRegistry>,
        thumb_cache: Arc<dyn ThumbnailCache>,
    ) -> App<RuneShellState> {
        app_with_target(controller, shared_frame, codecs, thumb_cache, None, None)
    }
    fn app_with_target(
        controller: SessionController,
        shared_frame: SharedFrameHandle,
        codecs: Arc<CodecRegistry>,
        thumb_cache: Arc<dyn ThumbnailCache>,
        positions: Option<Arc<dyn PlaybackPositions>>,
        target: Option<PathBuf>,
    ) -> App<RuneShellState> {
        let initial_title = controller.state.window_title();
        let initial_scheme = theme_mode_to_color_scheme(controller.state.config.theme);
        let mut state = RuneShellState::new(controller, shared_frame, codecs, thumb_cache);
        state.positions = positions;
        state.open_request = target;
        let mut spec = AppSpec::without_init(initial_title, (1360.0, 840.0), view);
        spec.min_size = Some((1020.0, 620.0));
        spec.setup = Some(setup);
        spec.poll = Some(poll);
        spec.on_key = Some(handle_key);
        spec.with_state(state)
            .on_window_event(|s, event, _| {
                if let (Some(o), rune::WindowEvent::Focused(true)) = (&mut s.offers, event) {
                    o.refocused();
                }
                false
            })
            .args(std::iter::empty::<String>())
            .titlebar(Titlebar::new(40.0).own_frame(true))
            .color_scheme(initial_scheme)
            .on_close_request(handle_close_request)
            .on_quit(|s, _| {
                if let Some(player) = s.player.take() {
                    player.finish();
                }
            })
    }

    pub fn launch_rune_window(
        mut controller: SessionController,
        shared_frame: SharedFrameHandle,
        codecs: Arc<CodecRegistry>,
        thumb_cache: Arc<dyn ThumbnailCache>,
        positions: Arc<dyn PlaybackPositions>,
        target: Option<PathBuf>,
    ) {
        controller.enable_async(Arc::new(|| {}), || {
            Box::new(rv_platform::FsDirectoryNavigator::new())
        });
        #[cfg(windows)]
        rune::set_app_icon_resource(1);
        #[cfg(target_os = "linux")]
        {
            rune::set_app_id("rocketviewer");
            if let Err(error) = rune::set_app_icon(crate::APP_ICON.to_vec()) {
                tracing::warn!(%error, "Could not set window icon");
            }
        }
        let app = app_with_target(
            controller,
            shared_frame,
            codecs,
            thumb_cache,
            Some(positions),
            target,
        );
        let window = app.handle();
        app.on_open_args(move |s, launch, _| {
            s.receive(launch);
            window.open();
        })
        .run();
    }

    fn apply_shadows(mut element: El, shadows: &[Shadow]) -> El {
        for &s in shadows {
            element = element.box_shadow(s);
        }
        element
    }

    fn toolbar_divider(t: &StudioTheme) -> El {
        el().w(1.0).h(20.0).mx(4.0).fill(t.border)
    }

    fn rail_divider(t: &StudioTheme) -> El {
        el().w(24.0).h(1.0).my(4.0).fill(t.border)
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum IconTone {
        Save,
        Favorite,
        Folder,
        Scenic,
        Caution,
        Danger,
        MutedToggle,
    }

    struct ToolIconSpec {
        key: &'static str,
        glyph: &'static Icon,
        tooltip: String,
        shortcut: Option<&'static str>,
        size: ControlSize,
        variant: IconButtonVariant,
        active: bool,
        disabled: bool,
        cmd: AppCommand,
    }

    fn build_tool_icon_btn(spec: ToolIconSpec) -> (&'static str, IconButton) {
        let cmd = spec.cmd;
        let mut btn = IconButton::new(spec.glyph)
            .control_size(spec.size)
            .variant(spec.variant)
            .help(spec.tooltip)
            .disabled(spec.disabled)
            .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                s.dispatch_cmd(cmd.clone(), tx);
            });
        if spec.active {
            btn = btn.pressed(true);
        }
        if let Some(sc) = spec.shortcut {
            btn = btn.shortcut(sc);
        }
        (spec.key, btn)
    }

    fn tool_icon_btn(k: &Kit, spec: ToolIconSpec) -> El {
        let (key, btn) = build_tool_icon_btn(spec);
        btn.build(k).key(key).keyboard_focus_only()
    }

    fn tinted_tool_icon_btn(t: &StudioTheme, tone: IconTone, spec: ToolIconSpec) -> El {
        let active = spec.active;
        let disabled = spec.disabled;
        let (key, mut btn) = build_tool_icon_btn(spec);
        if !disabled {
            btn = match tone {
                IconTone::Save => {
                    let skin = t.tinted_icon_skin(t.icons.save);
                    btn.skin_with(move |_| skin)
                }
                IconTone::Folder => {
                    let skin = t.tinted_icon_skin(t.icons.folder);
                    btn.skin_with(move |_| skin)
                }
                IconTone::Scenic => {
                    let skin = t.tinted_icon_skin(t.icons.scenic);
                    btn.skin_with(move |_| skin)
                }
                IconTone::Caution => {
                    let skin = t.tinted_icon_skin(t.icons.caution);
                    btn.skin_with(move |_| skin)
                }
                IconTone::Favorite => {
                    let skin = if active {
                        t.favorite_active_pill_skin()
                    } else {
                        t.favorite_hover_icon_skin()
                    };
                    btn.skin_with(move |_| skin)
                }
                IconTone::Danger => btn.skin_with(t.danger_rest_skin()),
                IconTone::MutedToggle if active => {
                    let skin = t.muted_active_icon_skin();
                    btn.skin_with(move |_| skin)
                }
                IconTone::MutedToggle => btn,
            };
        }
        btn.build(&t.kit).key(key).keyboard_focus_only()
    }

    struct PillButtonSpec {
        key: &'static str,
        label: String,
        size: ControlSize,
        variant: ButtonVariant,
        active: bool,
        disabled: bool,
        cmd: AppCommand,
    }

    fn pill_btn(t: &StudioTheme, spec: PillButtonSpec) -> El {
        let cmd = spec.cmd;
        let mut btn = Button::new(spec.label)
            .control_size(spec.size)
            .variant(spec.variant)
            .disabled(spec.disabled)
            .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                s.dispatch_cmd(cmd.clone(), tx);
            });
        if spec.active {
            btn = btn.pressed(true);
            if matches!(
                spec.variant,
                ButtonVariant::Ghost | ButtonVariant::GhostMuted | ButtonVariant::Neutral
            ) {
                let skin = t.active_pill_skin();
                btn = btn.skin_with(move |_| skin);
            }
        }
        btn.build(&t.kit).key(spec.key).keyboard_focus_only()
    }

    fn format_timecode(ms: u64) -> String {
        let total_secs = ms / 1000;
        let mins = total_secs / 60;
        let secs = total_secs % 60;
        format!("{mins:02}:{secs:02}")
    }

    fn color_space_label(cs: ColorSpaceKind) -> &'static str {
        match cs {
            ColorSpaceKind::Srgb => "sRGB",
            ColorSpaceKind::DisplayP3 => "Display P3",
            ColorSpaceKind::AdobeRgb => "Adobe RGB",
            ColorSpaceKind::LinearRgb => "Linear RGB",
            ColorSpaceKind::Unknown => "Unknown",
        }
    }

    /// Where `view` puts the picture in the viewport, and whether it shows hard pixels.
    fn compute_viewport_image_rect(
        state: &RuneShellState,
        view: ZoomView,
        [vp_w, vp_h]: [f32; 2],
        dpi_scale: f32,
    ) -> Option<(f32, f32, f32, f32, bool)> {
        let (eff_w, eff_h) = state.picture_size()?;
        let safe_dpi = dpi_scale.max(0.25);
        let draw_w = ((eff_w as f32 * view.scale) / safe_dpi).max(1.0);
        let draw_h = ((eff_h as f32 * view.scale) / safe_dpi).max(1.0);
        let left = (vp_w - draw_w) * 0.5 + view.pan_x * vp_w;
        let top = (vp_h - draw_h) * 0.5 + view.pan_y * vp_h;
        let zoom = state.controller.state.display_zoom();
        let nearest = zoom.use_nearest_neighbor(view.scale);
        Some((left, top, draw_w, draw_h, nearest))
    }

    fn view(state: &RuneShellState, cx: &mut Cx<RuneShellState>) -> El {
        cx.keyboard_focus_only();
        cx.press_cursor(Cursor::Pointer);

        let ctrl = &state.controller;
        let is_dark = ctrl.state.config.theme.resolve_is_dark(cx.system_dark());
        let t = state.theme_cache.get(ThemeRequest {
            is_dark,
            raw_accent: cx.accent(),
            increased_contrast: cx.system_increased_contrast(),
            text_scale: cx.system_text_scale(),
        });
        let k = &t.kit;
        cx.caption_color(k.c.text_base);
        cx.help_look(t.help_look());

        let loc = ctrl.localizer();
        let show_chrome = !ctrl.state.is_fullscreen || ctrl.state.chrome_visible;
        let inset = cx.chrome_insets();
        let titlebar_h = (40.0 * k.text_scale()).round();
        if !ctrl.state.is_fullscreen {
            cx.titlebar_height(titlebar_h);
        }

        let dpi_scale = cx.env().scale.max(0.25);
        let vp_size = cx.layout_size("rv-viewport").unwrap_or([1200.0, 720.0]);

        let mut root = col()
            .key("rv-root")
            .w_full()
            .h_full()
            .fill(t.panel)
            .on_drop_files(|s: &mut RuneShellState, paths: &[PathBuf], tx: &mut Tx| {
                s.dispatch_cmd(AppCommand::HandleDroppedFiles(paths.to_vec()), tx);
            })
            // Covers the controls too, so using them in fullscreen keeps them visible.
            .on_pointer_move_local(|s: &mut RuneShellState, _p, tx: &mut Tx| {
                if !s.controller.state.is_fullscreen {
                    tx.live_only();
                    return;
                }
                if s.controller.state.chrome_visible && s.controller.state.chrome_idle_ms < 250 {
                    s.controller.state.chrome_idle_ms = 0;
                    tx.live_only();
                    return;
                }
                s.dispatch_cmd(AppCommand::PointerMoved, tx);
            });

        if show_chrome && !ctrl.state.is_fullscreen {
            root = root.child(build_titlebar(state, &t, inset, titlebar_h));
        }

        if show_chrome {
            if ctrl.state.is_fullscreen && inset.top > 0.0 {
                root = root.child(
                    el().key("rv-fs-top-inset")
                        .w_full()
                        .h(inset.top)
                        .fill(t.raised),
                );
            }
            root = root.child(build_top_toolbar(state, &t, vp_size, dpi_scale));
        }

        if let Some(notice) = &ctrl.state.last_notice {
            root = root.child(build_notice_banner(&t, loc, notice));
        }
        if let Some(format) = state
            .offer_format()
            .filter(|f| state.offers.as_ref().is_some_and(|o| o.offers(f)))
        {
            root = root.child(build_default_offer(state, &t, format));
        }

        if ctrl.state.guard.is_prompt_open() {
            root = root.child(build_unsaved_guard_bar(state, &t));
        }
        if ctrl.state.confirming_delete {
            root = root.child(
                row()
                    .w_full()
                    .items_center()
                    .padding(8.)
                    .gap(10.)
                    .fill(t.raised)
                    .child(
                        text(
                            loc.translate("confirm-delete", &[("name", ctrl.state.window_title())]),
                        )
                        .color(k.c.text_base)
                        .grow(1.)
                        .truncate(),
                    )
                    .child(pill_btn(
                        &t,
                        PillButtonSpec {
                            key: "confirm-delete",
                            label: loc.translate("action-delete", &[]),
                            size: ControlSize::Small,
                            variant: ButtonVariant::Danger,
                            active: false,
                            disabled: false,
                            cmd: AppCommand::ConfirmDelete(true),
                        },
                    ))
                    .child(pill_btn(
                        &t,
                        PillButtonSpec {
                            key: "cancel-delete",
                            label: loc.translate("guard-cancel", &[]),
                            size: ControlSize::Small,
                            variant: ButtonVariant::Ghost,
                            active: false,
                            disabled: false,
                            cmd: AppCommand::ConfirmDelete(false),
                        },
                    )),
            );
        }

        let body = match ctrl.state.mode {
            AppMode::Viewer => build_viewer_body(state, &t, show_chrome, vp_size, dpi_scale),
            AppMode::Library => build_library_body(state, &t),
        };
        root = root.child(body);

        if show_chrome {
            root = root.child(build_status_bar(state, &t));
        }

        let mut overlays = Vec::new();
        build_settings_dialog(state, &t, &mut overlays);
        kit_root(root, overlays)
    }

    fn build_titlebar(
        state: &RuneShellState,
        t: &StudioTheme,
        inset: ChromeInsets,
        titlebar_h: f32,
    ) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let scale = k.text_scale();

        let (subtitle, subtitle_tooltip, is_tracked_label) = match ctrl.state.mode {
            AppMode::Library => (
                loc.translate("mode-library", &[]).to_uppercase(),
                ctrl.state
                    .library
                    .current_folder
                    .as_ref()
                    .map(|p| p.display().to_string()),
                true,
            ),
            AppMode::Viewer => match &ctrl.state.active_path {
                Some(path) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    (name, Some(path.display().to_string()), false)
                }
                None => (
                    loc.translate("titlebar-studio", &[]).to_uppercase(),
                    None,
                    true,
                ),
            },
        };

        let mut subtitle_el = if is_tracked_label {
            text(subtitle)
                .font(t.section_heading_style())
                .color(k.c.text_muted)
                .min_w(0.0)
                .shrink()
                .truncate()
        } else {
            text(subtitle)
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .min_w(0.0)
                .shrink()
                .truncate()
        };
        if let Some(tip) = subtitle_tooltip {
            subtitle_el = subtitle_el.help(tip);
        }

        let mut bar = row()
            .key("rv-titlebar")
            .w_full()
            .h(titlebar_h)
            .pl(14.0 + inset.leading)
            .pr(12.0 + inset.trailing)
            .gap(10.0)
            .items_center()
            .window_drag()
            .fill(t.panel)
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
            .child(icon(&icons::BRAND_MARK, (22.0 * scale).round()).color(t.accent_text))
            .child(
                text(loc.translate("app-name", &[]))
                    .font(TextStyle::new(14.5 * scale, 600.0))
                    .color(k.c.text_base),
            )
            .child(
                text(concat!("v", env!("CARGO_PKG_VERSION")))
                    .key("titlebar-version")
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            )
            .child(text("/").font(k.ty.small).color(k.c.text_faint))
            .child(subtitle_el);

        if ctrl.state.edit_stack.is_dirty() {
            bar = bar.child(
                row()
                    .key("rv-unsaved-badge")
                    .px(8.0)
                    .py(2.0)
                    .gap(5.0)
                    .items_center()
                    .radius(999.0)
                    .fill(t.accent.alpha(if t.is_dark { 0.18 } else { 0.14 }))
                    .border(1.0, t.accent.alpha(0.40))
                    .child(el().size(6.0, 6.0).radius(3.0).fill(t.accent_text))
                    .child(
                        text(loc.translate("titlebar-unsaved", &[]))
                            .font(k.ty.small_medium)
                            .color(t.accent_text),
                    ),
            );
        }

        bar.child(spacer())
    }

    fn build_top_toolbar(
        state: &RuneShellState,
        t: &StudioTheme,
        vp_size: [f32; 2],
        dpi_scale: f32,
    ) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let has_media = ctrl.state.mode == AppMode::Viewer
            && ctrl.state.active_media.is_some()
            && !ctrl.state.is_loading
            && !ctrl.state.is_saving;
        let file_actions = has_media && ctrl.state.active_path.is_some() && !ctrl.state.conflicted;

        let make_mode_btn =
            |key: &'static str, label: String, glyph: &'static Icon, mode: AppMode| {
                let active = ctrl.state.mode == mode;
                let mut btn = Button::new(label)
                    .icon(glyph)
                    .control_size(ControlSize::Regular)
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                        s.dispatch_cmd(AppCommand::SwitchMode(mode), tx);
                    });
                if active {
                    let skin = t.active_pill_skin();
                    btn = btn.pressed(true).skin_with(move |_| skin);
                }
                btn.build(k).key(key).keyboard_focus_only()
            };

        let mode_pill = row()
            .key("rv-mode-pill")
            .padding(3.0)
            .gap(2.0)
            .items_center()
            .radius(10.0)
            .fill(t.canvas)
            .border(1.0, t.border)
            .child(make_mode_btn(
                "btn-mode-viewer",
                loc.translate("mode-viewer", &[]),
                &icons::IMAGE,
                AppMode::Viewer,
            ))
            .child(make_mode_btn(
                "btn-mode-library",
                loc.translate("mode-library", &[]),
                &icons::GRID,
                AppMode::Library,
            ));

        let fav_icon = if ctrl.state.is_favorite {
            &icons::STAR_FILLED
        } else {
            &icons::STAR
        };
        let fav_tip = if ctrl.state.is_favorite {
            loc.translate("action-unfavorite", &[])
        } else {
            loc.translate("action-favorite", &[])
        };

        // Center: File & Clipboard | Organize, OS & Delete (36×36 pt / 20 pt duotone icons)
        let center_cluster = row()
            .key("rv-toolbar-center")
            .items_center()
            .gap(2.0)
            .child(tinted_tool_icon_btn(
                t,
                IconTone::Save,
                ToolIconSpec {
                    key: "btn-save-as",
                    glyph: &icons::SAVE,
                    tooltip: loc.translate("action-save-as", &[]),
                    shortcut: Some("cmd+s"),
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !has_media,
                    cmd: AppCommand::RequestSaveAs,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-copy",
                    glyph: &icons::COPY,
                    tooltip: loc.translate("action-copy", &[]),
                    shortcut: Some("cmd+c"),
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !has_media,
                    cmd: AppCommand::CopyToClipboard,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-paste",
                    glyph: &icons::CLIPBOARD,
                    tooltip: loc.translate("action-paste", &[]),
                    shortcut: Some("cmd+v"),
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::PasteFromClipboard,
                },
            ))
            .child(toolbar_divider(t))
            .child(tinted_tool_icon_btn(
                t,
                IconTone::Favorite,
                ToolIconSpec {
                    key: "btn-fav",
                    glyph: fav_icon,
                    tooltip: fav_tip,
                    shortcut: None,
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: ctrl.state.is_favorite,
                    disabled: !file_actions,
                    cmd: AppCommand::ToggleFavorite,
                },
            ))
            .child(tinted_tool_icon_btn(
                t,
                IconTone::Folder,
                ToolIconSpec {
                    key: "btn-reveal",
                    glyph: &icons::FOLDER_OPEN,
                    tooltip: loc.translate("action-reveal", &[]),
                    shortcut: None,
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !file_actions,
                    cmd: AppCommand::RevealInFileManager,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-open-with",
                    glyph: &icons::EXTERNAL_LINK,
                    tooltip: loc.translate("action-open-with", &[]),
                    shortcut: None,
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !file_actions,
                    cmd: AppCommand::OpenWith,
                },
            ))
            .child(tinted_tool_icon_btn(
                t,
                IconTone::Scenic,
                ToolIconSpec {
                    key: "btn-wall",
                    glyph: &icons::WALLPAPER,
                    tooltip: loc.translate("action-set-wallpaper", &[]),
                    shortcut: None,
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !has_media,
                    cmd: AppCommand::SetWallpaper(WallpaperStyle::Fill),
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-lock",
                    glyph: &icons::LOCK_SCREEN,
                    tooltip: loc.translate("action-set-lockscreen", &[]),
                    shortcut: None,
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !has_media,
                    cmd: AppCommand::SetLockScreen,
                },
            ))
            .child(tinted_tool_icon_btn(
                t,
                IconTone::Danger,
                ToolIconSpec {
                    key: "btn-delete",
                    glyph: &icons::TRASH,
                    tooltip: loc.translate("action-delete", &[]),
                    shortcut: Some("Delete"),
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::GhostDanger,
                    active: false,
                    disabled: !file_actions,
                    cmd: AppCommand::RequestDeleteCurrent,
                },
            ));

        let fs_icon = if ctrl.state.is_fullscreen {
            &icons::MINIMIZE
        } else {
            &icons::MAXIMIZE
        };

        let zoom_capsule = row()
            .padding(2.0)
            .gap(2.0)
            .items_center()
            .radius(9.0)
            .fill(t.canvas)
            .border(1.0, t.border)
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-zoom-out",
                    glyph: &icons::ZOOM_OUT,
                    tooltip: loc.translate("action-zoom-out", &[]),
                    shortcut: Some("-"),
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !has_media,
                    cmd: AppCommand::ZoomAt {
                        factor: 0.8,
                        cursor_nx: 0.5,
                        cursor_ny: 0.5,
                        viewport_w: vp_size[0],
                        viewport_h: vp_size[1],
                        dpi_scale,
                    },
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "btn-zoom",
                    label: ctrl.format_zoom_label(),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: false,
                    disabled: !has_media,
                    cmd: AppCommand::ToggleZoomFitOrActual,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-zoom-in",
                    glyph: &icons::ZOOM_IN,
                    tooltip: loc.translate("action-zoom-in", &[]),
                    shortcut: Some("+"),
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !has_media,
                    cmd: AppCommand::ZoomAt {
                        factor: 1.25,
                        cursor_nx: 0.5,
                        cursor_ny: 0.5,
                        viewport_w: vp_size[0],
                        viewport_h: vp_size[1],
                        dpi_scale,
                    },
                },
            ));

        // Right: Zoom capsule | Inspector, Fullscreen, Settings
        let right_cluster = row()
            .key("rv-toolbar-right")
            .items_center()
            .gap(2.0)
            .child(zoom_capsule)
            .child(toolbar_divider(t))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-inspector",
                    glyph: &icons::SIDEBAR,
                    tooltip: loc.translate("action-inspector", &[]),
                    shortcut: Some("I"),
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: ctrl.state.is_inspector_open,
                    disabled: false,
                    cmd: AppCommand::ToggleInspector,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-fullscreen",
                    glyph: fs_icon,
                    tooltip: loc.translate("action-fullscreen", &[]),
                    shortcut: Some("F11"),
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Ghost,
                    active: ctrl.state.is_fullscreen,
                    disabled: false,
                    cmd: AppCommand::ToggleFullscreen,
                },
            ))
            .child(
                IconButton::new(&icons::SETTINGS)
                    .control_size(ControlSize::Regular)
                    .variant(IconButtonVariant::Ghost)
                    .help(loc.translate("action-settings", &[]))
                    .shortcut("cmd+,")
                    .pressed(state.is_settings_open)
                    .on_press(|s: &mut RuneShellState| {
                        s.is_settings_open = !s.is_settings_open;
                    })
                    .build(k)
                    .key("btn-settings")
                    .keyboard_focus_only(),
            );

        row()
            .key("rv-toolbar")
            .w_full()
            .min_h(62.0)
            .px(14.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .justify_between()
            .fill(t.raised)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
            .child(mode_pill)
            .child(center_cluster)
            .child(right_cluster)
    }

    fn build_edit_rail(state: &RuneShellState, t: &StudioTheme) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let is_editable = matches!(
            ctrl.state.active_media.as_deref(),
            Some(MediaContent::Still(_) | MediaContent::Animated { .. })
        );
        let is_dirty = ctrl.state.edit_stack.is_dirty();

        let items = col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .py(10.0)
            .gap(4.0)
            .items_center()
            .scroll(ScrollSpec::default())
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-rot-l",
                    glyph: &icons::ROTATE_CCW,
                    tooltip: loc.translate("action-rotate-left", &[]),
                    shortcut: None,
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !is_editable,
                    cmd: AppCommand::RotateLeft,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-rot-r",
                    glyph: &icons::ROTATE_CW,
                    tooltip: loc.translate("action-rotate-right", &[]),
                    shortcut: Some("R"),
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !is_editable,
                    cmd: AppCommand::RotateRight,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-flip-h",
                    glyph: &icons::FLIP_H,
                    tooltip: loc.translate("action-flip-horizontal", &[]),
                    shortcut: None,
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !is_editable,
                    cmd: AppCommand::FlipHorizontal,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-flip-v",
                    glyph: &icons::FLIP_V,
                    tooltip: loc.translate("action-flip-vertical", &[]),
                    shortcut: None,
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !is_editable,
                    cmd: AppCommand::FlipVertical,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-crop",
                    glyph: &icons::CROP,
                    tooltip: loc.translate("action-crop", &[]),
                    shortcut: None,
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: ctrl.state.is_crop_mode,
                    disabled: !is_editable,
                    cmd: AppCommand::ToggleCropMode,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-resize",
                    glyph: &icons::RESIZE,
                    tooltip: loc.translate("action-resize", &[]),
                    shortcut: None,
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: ctrl.state.is_resize_dialog_open,
                    disabled: !is_editable,
                    cmd: AppCommand::ToggleResizeDialog,
                },
            ))
            .child(rail_divider(t))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-undo",
                    glyph: &icons::UNDO,
                    tooltip: loc.translate("action-undo", &[]),
                    shortcut: Some("cmd+z"),
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !ctrl.state.edit_stack.can_undo(),
                    cmd: AppCommand::Undo,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-redo",
                    glyph: &icons::REDO,
                    tooltip: loc.translate("action-redo", &[]),
                    shortcut: Some("cmd+y"),
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !ctrl.state.edit_stack.can_redo(),
                    cmd: AppCommand::Redo,
                },
            ))
            .child(tinted_tool_icon_btn(
                t,
                IconTone::Caution,
                ToolIconSpec {
                    key: "btn-reset",
                    glyph: &icons::RESET,
                    tooltip: loc.translate("action-reset-edits", &[]),
                    shortcut: None,
                    size: ControlSize::Large,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: !is_dirty,
                    cmd: AppCommand::ResetEdits,
                },
            ));

        col()
            .key("rv-edit-rail")
            .w(62.0)
            .h_full()
            .fill(t.panel)
            .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
            .child(items)
    }

    fn settings_section(t: &StudioTheme, title: String, rows: Vec<El>) -> El {
        let k = &t.kit;
        let mut card = col()
            .w_full()
            .radius(k.radius.lg)
            .fill(t.panel)
            .border(1.0, t.border);
        for (i, item) in rows.into_iter().enumerate() {
            if i > 0 {
                card = card.child(el().w_full().h(1.0).fill(k.c.border_muted));
            }
            card = card.child(item);
        }
        col()
            .w_full()
            .gap(8.0)
            .child(
                text(title.to_uppercase())
                    .font(t.section_heading_style())
                    .color(k.c.text_muted),
            )
            .child(card)
    }

    struct LeadingIcon {
        glyph: &'static Icon,
        color: Color,
    }

    fn settings_row(k: &Kit, leading_icon: Option<LeadingIcon>, label: String, control: El) -> El {
        let mut label_cluster = row().items_center().gap(9.0).min_w(0.0).shrink();
        if let Some(lead) = leading_icon {
            label_cluster = label_cluster.child(icon(lead.glyph, 20.0).color(lead.color));
        }
        label_cluster = label_cluster.child(text(label).font(k.ty.ui).color(k.c.text_base));

        row()
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(12.0)
            .items_center()
            .justify_between()
            .child(label_cluster)
            .child(control)
    }

    /// A row with a switch for one on/off setting: `read` shows it and `set` changes it.
    fn settings_switch_row(
        k: &Kit,
        config: &AppConfig,
        key: &'static str,
        label: String,
        read: fn(&AppConfig) -> bool,
        set: fn(bool) -> AppCommand,
    ) -> El {
        let control = Switch::new(read(config))
            .key(key)
            .control_size(ControlSize::Small)
            .label(label.clone())
            .hide_label()
            .on_toggle_tx(move |s: &mut RuneShellState, tx: &mut Tx| {
                let next = !read(&s.controller.state.config);
                s.dispatch_cmd(set(next), tx);
            })
            .build(k);
        settings_row(k, None, label, control)
    }

    fn settings_described_row(
        k: &Kit,
        leading_icon: Option<LeadingIcon>,
        label: String,
        description: String,
        control: El,
    ) -> El {
        let label_col = col()
            .gap(3.0)
            .min_w(0.0)
            .grow(1.0)
            .child(text(label).font(k.ty.ui).color(k.c.text_base))
            .child(text(description).font(k.ty.small).color(k.c.text_muted));
        let mut left = row().items_center().gap(10.0).min_w(0.0).grow(1.0);
        if let Some(lead) = leading_icon {
            left = left.child(icon(lead.glyph, 20.0).color(lead.color));
        }
        left = left.child(label_col);

        row()
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(14.0)
            .items_center()
            .justify_between()
            .child(left)
            .child(control)
    }

    fn build_default_offer(state: &RuneShellState, t: &StudioTheme, format: &'static str) -> El {
        let k = &t.kit;
        let loc = state.controller.localizer();
        let message = loc.translate("offer-default", &[("format", format!(".{format}"))]);
        row()
            .key("rv-default-offer")
            .w_full()
            .px(14.0)
            .py(7.0)
            .gap(10.0)
            .items_center()
            .fill(t.raised)
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.info.border)
            .child(icon(&icons::BRAND_MARK, 20.0).color(k.c.info.icon))
            .child(
                text(message)
                    .font(k.ty.ui)
                    .color(k.c.text_base)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                Button::new(loc.translate("offer-decline", &[]))
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Ghost)
                    .on_press(|s: &mut RuneShellState| {
                        if let Some(o) = &mut s.offers {
                            o.decline();
                        }
                    })
                    .build(k)
                    .key("offer-decline")
                    .keyboard_focus_only(),
            )
            .child(
                Button::new(loc.translate("offer-accept", &[]))
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Submit)
                    .on_press(move |s: &mut RuneShellState| {
                        if let Some(o) = &mut s.offers {
                            o.accept(format);
                        }
                    })
                    .build(k)
                    .key("offer-accept")
                    .keyboard_focus_only(),
            )
    }

    fn build_settings_dialog(state: &RuneShellState, t: &StudioTheme, overlays: &mut Vec<El>) {
        const JPEG_QUALITY_PRESETS: [u8; 4] = [80, 90, 92, 96];
        const LOCALE_LABELS: [&str; 4] = ["English", "Deutsch", "Français", "Español"];

        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;

        let theme_idx = match ctrl.state.config.theme {
            ThemeMode::System => 0,
            ThemeMode::Light => 1,
            ThemeMode::Dark => 2,
        };
        let theme_labels = [
            loc.translate("theme-system", &[]),
            loc.translate("theme-light", &[]),
            loc.translate("theme-dark", &[]),
        ];
        let theme_icon_px = k.text_size(14.0);
        let sun_color = if theme_idx == 1 {
            t.icons.favorite
        } else {
            t.icons.favorite.alpha(0.78)
        };
        let moon_color = if theme_idx == 2 {
            t.icons.moon
        } else {
            t.icons.moon.alpha(0.78)
        };
        let theme_control = SegmentedControl::new(&theme_labels, Some(theme_idx))
            .key("settings-theme")
            .icon(0, &icons::MONITOR)
            .icon_el(1, icon(&icons::SUN, theme_icon_px).color(sun_color))
            .icon_el(2, icon(&icons::MOON, theme_icon_px).color(moon_color))
            .fit()
            .on_pick(|s: &mut RuneShellState, idx: usize, tx: &mut Tx| {
                let mode = match idx {
                    1 => ThemeMode::Light,
                    2 => ThemeMode::Dark,
                    _ => ThemeMode::System,
                };
                s.dispatch_cmd(AppCommand::SetTheme(mode), tx);
            })
            .build(k);

        let backdrop_idx = match ctrl.state.backdrop {
            BackdropMode::Checkerboard => 0,
            BackdropMode::Dark => 1,
            BackdropMode::Light => 2,
        };
        let backdrop_labels = [
            loc.translate("backdrop-checkerboard", &[]),
            loc.translate("backdrop-dark", &[]),
            loc.translate("backdrop-light", &[]),
        ];
        let backdrop_control = SegmentedControl::new(&backdrop_labels, Some(backdrop_idx))
            .key("settings-backdrop")
            .fit()
            .on_pick(|s: &mut RuneShellState, idx: usize, tx: &mut Tx| {
                let mode = match idx {
                    1 => BackdropMode::Dark,
                    2 => BackdropMode::Light,
                    _ => BackdropMode::Checkerboard,
                };
                s.dispatch_cmd(AppCommand::SetBackdrop(mode), tx);
            })
            .build(k);

        let active_locale = loc.active_locale();
        let locale_idx = ALL_LOCALES
            .iter()
            .position(|l| *l == active_locale)
            .unwrap_or(0);
        let locale_control = SegmentedControl::new(&LOCALE_LABELS, Some(locale_idx))
            .key("settings-locale")
            .fit()
            .on_pick(|s: &mut RuneShellState, idx: usize, tx: &mut Tx| {
                if let Some(&code) = ALL_LOCALES.get(idx) {
                    s.dispatch_cmd(AppCommand::SetLocale(code.to_string()), tx);
                }
            })
            .build(k);

        let current_quality = ctrl.state.config.jpeg_save_quality;
        let quality_idx = JPEG_QUALITY_PRESETS
            .iter()
            .enumerate()
            .min_by_key(|(_, &q)| q.abs_diff(current_quality))
            .map(|(idx, _)| idx);
        let quality_labels = ["80%", "90%", "92%", "96%"];
        let quality_control = SegmentedControl::new(&quality_labels, quality_idx)
            .key("settings-jpeg-quality")
            .fit()
            .on_pick(|s: &mut RuneShellState, idx: usize, tx: &mut Tx| {
                if let Some(&q) = JPEG_QUALITY_PRESETS.get(idx) {
                    s.dispatch_cmd(AppCommand::SetJpegSaveQuality(q), tx);
                }
            })
            .build(k);

        let portable = rv_platform::shell::is_portable();
        let key = |normal, windows| if cfg!(windows) { windows } else { normal };
        let assign_images_button = Button::new(
            loc.translate(key("action-assign-image-files", "action-default-apps"), &[]),
        )
        .disabled(portable)
        .icon(&icons::EXTERNAL_LINK)
        .control_size(ControlSize::Regular)
        .variant(ButtonVariant::Submit)
        .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
            if let Some(o) = &mut s.offers {
                o.open_settings();
            } else {
                s.dispatch_cmd(AppCommand::RegisterImageAssociations, tx);
            }
        })
        .build(k)
        .key("btn-settings-associations")
        .keyboard_focus_only();

        let mut associations_card_body = col().w_full().child(
            settings_described_row(
                k,
                Some(LeadingIcon {
                    glyph: &icons::IMAGE,
                    color: t.icons.scenic,
                }),
                loc.translate(
                    key("settings-default-image-viewer", "settings-media-files"),
                    &[],
                ),
                loc.translate(
                    if portable {
                        "settings-portable-associations"
                    } else {
                        key(
                            "settings-default-image-viewer-hint",
                            "settings-windows-associations",
                        )
                    },
                    &[(
                        "count",
                        rv_domain::ImageFormatKind::supported_image_extensions()
                            .len()
                            .to_string(),
                    )],
                ),
                assign_images_button,
            )
            .key("settings-associations-row"),
        );

        if let Some(notice) = ctrl.state.last_notice.as_ref().filter(|n| {
            n.message_key == "notice-associations-registered"
                || (n.is_error && n.message_key == "err-os-action-failed")
        }) {
            let tone = if notice.is_error {
                &k.c.danger
            } else {
                &k.c.info
            };
            let status_icon = if notice.is_error {
                &icons::ALERT
            } else {
                &icons::CHECK_CIRCLE
            };
            let detail = notice.detail.clone().unwrap_or_default();
            let message = loc.translate(&notice.message_key, &[("detail", detail)]);
            associations_card_body = associations_card_body.child(
                row()
                    .key("settings-associations-status")
                    .mx(12.0)
                    .mb(12.0)
                    .px(12.0)
                    .py(9.0)
                    .gap(9.0)
                    .items_center()
                    .radius(k.radius.md)
                    .fill(tone.bg)
                    .border(1.0, tone.border)
                    .child(icon(status_icon, 18.0).color(tone.icon))
                    .child(
                        text(message)
                            .font(k.ty.small)
                            .color(tone.fg)
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            );
        }

        let logs_button = Button::new(loc.translate("action-open-logs", &[]))
            .icon(&icons::TERMINAL)
            .control_size(ControlSize::Regular)
            .variant(ButtonVariant::Neutral)
            .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                s.dispatch_cmd(AppCommand::OpenLogFolder, tx);
            })
            .build(k)
            .key("btn-settings-logs")
            .keyboard_focus_only();

        let body = col()
            .w_full()
            .gap(16.0)
            .child(settings_section(
                t,
                loc.translate("settings-appearance", &[]),
                vec![
                    settings_row(k, None, loc.translate("settings-theme", &[]), theme_control),
                    settings_row(
                        k,
                        Some(LeadingIcon {
                            glyph: &icons::CHECKERBOARD,
                            color: k.c.icon_muted,
                        }),
                        loc.translate("settings-backdrop", &[]),
                        backdrop_control,
                    ),
                    settings_row(
                        k,
                        Some(LeadingIcon {
                            glyph: &icons::GLOBE,
                            color: t.icons.save,
                        }),
                        loc.translate("settings-language", &[]),
                        locale_control,
                    ),
                ],
            ))
            .child(settings_section(
                t,
                loc.translate("settings-behavior", &[]),
                vec![
                    settings_switch_row(
                        k,
                        &ctrl.state.config,
                        "settings-single-instance",
                        loc.translate("settings-single-instance", &[]),
                        |c| c.single_instance,
                        AppCommand::SetSingleInstance,
                    ),
                    settings_switch_row(
                        k,
                        &ctrl.state.config,
                        "settings-wrap",
                        loc.translate("settings-wrap-navigation", &[]),
                        |c| c.wrap_navigation,
                        AppCommand::SetWrapNavigation,
                    ),
                    settings_switch_row(
                        k,
                        &ctrl.state.config,
                        "settings-animate-zoom",
                        loc.translate("settings-animate-zoom", &[]),
                        |c| c.animate_zoom,
                        AppCommand::SetAnimateZoom,
                    ),
                    settings_row(
                        k,
                        None,
                        loc.translate("settings-jpeg-quality", &[]),
                        quality_control,
                    ),
                ],
            ))
            .child(settings_section(
                t,
                loc.translate("settings-file-associations", &[]),
                vec![associations_card_body],
            ))
            .child(settings_section(
                t,
                loc.translate("settings-diagnostics", &[]),
                vec![settings_row(
                    k,
                    None,
                    loc.translate("action-open-logs", &[]),
                    logs_button,
                )],
            ));

        let footer = row().child(
            Button::new(loc.translate("action-close", &[]))
                .control_size(ControlSize::Regular)
                .variant(ButtonVariant::Submit)
                .on_press(|s: &mut RuneShellState| {
                    s.is_settings_open = false;
                })
                .build(k)
                .key("btn-settings-close")
                .keyboard_focus_only(),
        );

        Dialog::new("settings", loc.translate("settings-title", &[]))
            .open(state.is_settings_open)
            .width(640.0)
            .fit()
            .body_padded(true)
            .body_scrollable(true)
            .focus_return("btn-settings")
            .close_label(loc.translate("action-close", &[]))
            .on_close(|s: &mut RuneShellState| {
                s.is_settings_open = false;
            })
            .child(body)
            .footer(footer)
            .build(k, overlays);
    }

    fn build_notice_banner(
        t: &StudioTheme,
        loc: &dyn rv_domain::Localizer,
        notice: &rv_app::StatusNotice,
    ) -> El {
        let k = &t.kit;
        let tone = if notice.is_error {
            &k.c.danger
        } else {
            &k.c.info
        };
        let notice_icon = if notice.is_error {
            &icons::ALERT
        } else {
            &icons::CHECK_CIRCLE
        };
        let detail = notice.detail.clone().unwrap_or_default();
        let message = loc.translate(&notice.message_key, &[("detail", detail)]);

        row()
            .key("rv-notice")
            .w_full()
            .px(14.0)
            .py(7.0)
            .gap(10.0)
            .items_center()
            .fill(tone.bg)
            .border_sides([0.0, 0.0, 1.0, 0.0], tone.border)
            .child(icon(notice_icon, 20.0).color(tone.icon))
            .child(
                text(message)
                    .font(k.ty.ui)
                    .color(tone.fg)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "btn-notice-dismiss",
                    glyph: &icons::CLOSE,
                    tooltip: loc.translate("action-dismiss", &[]),
                    shortcut: Some("Escape"),
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::ClearNotice,
                },
            ))
    }

    fn build_unsaved_guard_bar(state: &RuneShellState, t: &StudioTheme) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let filename = ctrl
            .state
            .active_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "image".to_string());
        let body = loc.translate("guard-body", &[("filename", filename)]);
        let can_overwrite = ctrl.state.active_path.is_some()
            && !ctrl.state.conflicted
            && ctrl
                .state
                .active_media
                .as_ref()
                .and_then(|m| m.metadata())
                .is_some_and(|m| {
                    m.bit_depth <= 8
                        && m.frame_count == 1
                        && !m.is_animated
                        && !m.is_read_only
                        && m.format.is_encodable_in_place()
                });
        let can_overwrite = can_overwrite
            && !matches!(
                ctrl.state.guard.pending_action(),
                Some(rv_domain::PendingAction::DeleteCurrent)
            );
        let body = if can_overwrite {
            format!("{} {}", loc.translate("overwrite-loss", &[]), body)
        } else {
            body
        };

        row()
            .key("rv-unsaved-bar")
            .w_full()
            .px(14.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .fill(k.c.warning.bg)
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.warning.border)
            .child(icon(&icons::ALERT, 20.0).color(k.c.warning.icon))
            .child(
                text(body)
                    .font(k.ty.ui_medium)
                    .color(k.c.warning.fg)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "guard-overwrite",
                    label: loc.translate("guard-overwrite", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Submit,
                    active: false,
                    disabled: !can_overwrite,
                    cmd: AppCommand::ResolveUnsavedGuard(UnsavedDecision::OverwriteOriginal),
                },
            ))
            .child(
                Button::new(loc.translate("guard-save-copy", &[]))
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Neutral)
                    .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                        let copy_target = match s.controller.pick_guard_copy() {
                            Ok(Some(target)) => target,
                            Ok(None) => return,
                            Err(e) => {
                                s.dispatch_cmd(AppCommand::ActionFailed(e), tx);
                                return;
                            }
                        };
                        s.dispatch_cmd(
                            AppCommand::ResolveUnsavedGuard(UnsavedDecision::SaveCopy(copy_target)),
                            tx,
                        );
                    })
                    .build(k)
                    .key("guard-copy")
                    .keyboard_focus_only(),
            )
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "guard-discard",
                    label: loc.translate("guard-discard", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Danger,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::ResolveUnsavedGuard(UnsavedDecision::DiscardChanges),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "guard-cancel",
                    label: loc.translate("guard-cancel", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::ResolveUnsavedGuard(UnsavedDecision::Cancel),
                },
            ))
    }

    fn build_crop_bar(state: &RuneShellState, t: &StudioTheme) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let active_preset = ctrl.state.crop_preset;

        let inner = row()
            .key("rv-crop-bar")
            .px(12.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(k.radius.lg)
            .fill(t.raised)
            .border(1.0, t.border)
            .child(icon(&icons::CROP, 20.0).color(t.accent_text))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "crop-free",
                    label: loc.translate("crop-free", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: active_preset == CropAspectPreset::Free,
                    disabled: false,
                    cmd: AppCommand::SetCropAspectPreset(CropAspectPreset::Free),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "crop-1x1",
                    label: loc.translate("crop-square", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: active_preset == CropAspectPreset::Square1x1,
                    disabled: false,
                    cmd: AppCommand::SetCropAspectPreset(CropAspectPreset::Square1x1),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "crop-4x3",
                    label: loc.translate("crop-4x3", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: active_preset == CropAspectPreset::Ratio4x3,
                    disabled: false,
                    cmd: AppCommand::SetCropAspectPreset(CropAspectPreset::Ratio4x3),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "crop-16x9",
                    label: loc.translate("crop-16x9", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: active_preset == CropAspectPreset::Ratio16x9,
                    disabled: false,
                    cmd: AppCommand::SetCropAspectPreset(CropAspectPreset::Ratio16x9),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "crop-orig",
                    label: loc.translate("crop-original", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: active_preset == CropAspectPreset::Original,
                    disabled: false,
                    cmd: AppCommand::SetCropAspectPreset(CropAspectPreset::Original),
                },
            ))
            .child(toolbar_divider(t))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "crop-commit",
                    label: loc.translate("action-crop-apply", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Submit,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::CommitCropDraft,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "crop-close",
                    glyph: &icons::CLOSE,
                    tooltip: loc.translate("action-dismiss", &[]),
                    shortcut: Some("Escape"),
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::ToggleCropMode,
                },
            ));

        row()
            .key("rv-crop-bar-wrap")
            .w_full()
            .px(12.0)
            .py(8.0)
            .justify_center()
            .fill(t.panel)
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
            .child(apply_shadows(inner, &k.elevation.floating))
    }

    fn build_resize_bar(state: &RuneShellState, t: &StudioTheme) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let d = ctrl.state.resize_draft;
        let lock_icon = if d.aspect_locked {
            &icons::LOCK
        } else {
            &icons::UNLOCK
        };

        let inner = row()
            .key("rv-resize-bar")
            .px(12.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(k.radius.lg)
            .fill(t.raised)
            .border(1.0, t.border)
            .child(icon(&icons::RESIZE, 20.0).color(t.accent_text))
            .child(
                row()
                    .px(10.0)
                    .py(5.0)
                    .radius(k.radius.sm)
                    .fill(t.canvas)
                    .border(1.0, k.c.border_muted)
                    .child(
                        text(format!("{} × {} ({:.0}%)", d.width, d.height, d.percent))
                            .font(k.ty.mono)
                            .color(k.c.text_base),
                    ),
            )
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "rs-lock",
                    glyph: lock_icon,
                    tooltip: loc.translate("action-resize", &[]),
                    shortcut: None,
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: d.aspect_locked,
                    disabled: false,
                    cmd: AppCommand::ToggleResizeAspectLock,
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "rs-25",
                    label: "25%".into(),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: (d.percent - 25.0).abs() < 0.5,
                    disabled: false,
                    cmd: AppCommand::UpdateResizePercent(25.0),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "rs-50",
                    label: "50%".into(),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: (d.percent - 50.0).abs() < 0.5,
                    disabled: false,
                    cmd: AppCommand::UpdateResizePercent(50.0),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "rs-75",
                    label: "75%".into(),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: (d.percent - 75.0).abs() < 0.5,
                    disabled: false,
                    cmd: AppCommand::UpdateResizePercent(75.0),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "rs-150",
                    label: "150%".into(),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: (d.percent - 150.0).abs() < 0.5,
                    disabled: false,
                    cmd: AppCommand::UpdateResizePercent(150.0),
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "rs-200",
                    label: "200%".into(),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: (d.percent - 200.0).abs() < 0.5,
                    disabled: false,
                    cmd: AppCommand::UpdateResizePercent(200.0),
                },
            ))
            .child(toolbar_divider(t))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "rs-commit",
                    label: loc.translate("action-resize-apply", &[]),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Submit,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::CommitResizeDraft,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "rs-close",
                    glyph: &icons::CLOSE,
                    tooltip: loc.translate("action-dismiss", &[]),
                    shortcut: Some("Escape"),
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::ToggleResizeDialog,
                },
            ));

        row()
            .key("rv-resize-bar-wrap")
            .w_full()
            .px(12.0)
            .py(8.0)
            .justify_center()
            .fill(t.panel)
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
            .child(apply_shadows(inner, &k.elevation.floating))
    }

    fn build_viewer_body(
        state: &RuneShellState,
        t: &StudioTheme,
        show_chrome: bool,
        vp_size: [f32; 2],
        dpi_scale: f32,
    ) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let has_media = ctrl.state.active_media.is_some();

        let vp_cursor = if ctrl.state.is_crop_mode {
            Cursor::Crosshair
        } else if state.is_panning {
            Cursor::Grabbing
        } else if has_media {
            Cursor::Grab
        } else {
            Cursor::Default
        };

        let mut viewport = el()
            .key("rv-viewport")
            .on_layout_tx(|s: &mut RuneShellState, rect, tx| {
                s.viewport = [rect[2].max(1.), rect[3].max(1.)];
                s.dpi = tx.scale();
                s.update_tiles();
            })
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .clip_rounded(0.0)
            .cursor(vp_cursor);

        // Strictly neutral photo viewport backdrops (linear-accurate sRGB decoding).
        viewport = match ctrl.state.backdrop {
            BackdropMode::Dark => viewport.fill(theme::viewport_dark()),
            BackdropMode::Light => viewport.fill(theme::viewport_light()),
            BackdropMode::Checkerboard => viewport
                .fill(theme::viewport_dark())
                .pixels_tile(&state.checker_pixels, [24.0, 24.0]),
        };

        let vp_w = vp_size[0].max(1.0);
        let vp_h = vp_size[1].max(1.0);

        viewport = viewport
            .on_double_press(|s: &mut RuneShellState, tx: &mut Tx| {
                if !s.controller.state.is_crop_mode
                    && (s.controller.state.active_media.is_some()
                        || s.controller.state.preview.is_some())
                {
                    s.dispatch_cmd(AppCommand::ToggleZoomFitOrActual, tx);
                }
            })
            .on_wheel(move |s: &mut RuneShellState, ev: WheelEvent, tx: &mut Tx| {
                if s.controller.state.active_media.is_none() && s.controller.state.preview.is_none()
                {
                    return false;
                }
                let raw = ev.ticks.map_or(-ev.dy / 60.0, |t| -t);
                if !raw.is_finite() || raw.abs() < 1e-4 {
                    return false;
                }
                let factor = 1.15_f32.powf(raw.clamp(-6.0, 6.0));
                let cursor_nx = (ev.x / vp_w).clamp(0.0, 1.0);
                let cursor_ny = (ev.y / vp_h).clamp(0.0, 1.0);
                let scale = tx.scale();
                s.dispatch_cmd(
                    AppCommand::ZoomAt {
                        factor,
                        cursor_nx,
                        cursor_ny,
                        viewport_w: vp_w,
                        viewport_h: vp_h,
                        dpi_scale: scale,
                    },
                    tx,
                );
                true
            })
            .on_drag(|s: &mut RuneShellState, d: &mut Drag, tx: &mut Tx| {
                if s.controller.state.active_media.is_none() {
                    return;
                }
                if s.controller.state.is_crop_mode {
                    let (window, dpi) = ([d.w.max(1.0), d.h.max(1.0)], tx.scale());
                    if let Some((left, top, draw_w, draw_h, _)) = s
                        .zoom_on_screen(window, dpi)
                        .and_then(|view| compute_viewport_image_rect(s, view, window, dpi))
                    {
                        let x0 = ((d.start_x.min(d.x) - left) / draw_w).clamp(0.0, 1.0);
                        let y0 = ((d.start_y.min(d.y) - top) / draw_h).clamp(0.0, 1.0);
                        let x1 = ((d.start_x.max(d.x) - left) / draw_w).clamp(0.0, 1.0);
                        let y1 = ((d.start_y.max(d.y) - top) / draw_h).clamp(0.0, 1.0);
                        if x1 - x0 > 0.01 && y1 - y0 > 0.01 {
                            if let Ok(rect) = NormalizedRect::new(x0, y0, x1 - x0, y1 - y0) {
                                s.dispatch_cmd(AppCommand::UpdateCropDraft(rect), tx);
                            }
                        }
                    }
                    return;
                }
                match d.phase {
                    Phase::Down => {
                        s.is_panning = true;
                        s.drag_last_delta = [0.0, 0.0];
                        s.drag_start_pan =
                            (s.controller.state.zoom.pan_x, s.controller.state.zoom.pan_y);
                    }
                    Phase::Move => {
                        let inc_dx = d.dx - s.drag_last_delta[0];
                        let inc_dy = d.dy - s.drag_last_delta[1];
                        s.drag_last_delta = [d.dx, d.dy];
                        s.dispatch_cmd(
                            AppCommand::PanBy {
                                dx: inc_dx / d.w.max(1.0),
                                dy: inc_dy / d.h.max(1.0),
                            },
                            tx,
                        );
                    }
                    Phase::Up => {
                        s.is_panning = false;
                        if d.cancelled() {
                            s.controller.state.zoom.pan_x = s.drag_start_pan.0;
                            s.controller.state.zoom.pan_y = s.drag_start_pan.1;
                        }
                        s.drag_last_delta = [0.0, 0.0];
                    }
                }
            });

        if has_media || ctrl.state.preview.is_some() {
            let window = [vp_w, vp_h];
            if let Some((left, top, draw_w, draw_h, nearest)) = state
                .zoom_on_screen(window, dpi_scale)
                .and_then(|view| compute_viewport_image_rect(state, view, window, dpi_scale))
            {
                let filter = if nearest {
                    ImageFilter::Nearest
                } else {
                    ImageFilter::Linear
                };
                // `step_zoom` moves the picture, so Rune's own transitions must not run on top.
                let mut picture = el()
                    .key("rv-picture")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .instant_changes();
                let rect = [left, top, draw_w, draw_h];
                let tiles = state
                    .tiles
                    .as_ref()
                    .map_or_else(Vec::new, |t| t.draw(rect, window, dpi_scale, filter));
                if tiles.is_empty() {
                    picture = picture.child(
                        el().key("rv-image")
                            .absolute(left, top)
                            .size(draw_w, draw_h)
                            .pixels(&state.display_pixels)
                            .image_filter(filter),
                    );
                }
                for tile in tiles {
                    picture = picture.child(tile);
                }

                if ctrl.state.is_crop_mode {
                    let r = ctrl.state.crop_draft;
                    let cx = left + r.x * draw_w;
                    let cy = top + r.y * draw_h;
                    let cw = (r.width * draw_w).max(2.0);
                    let ch = (r.height * draw_h).max(2.0);
                    let scrim = Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.55,
                    };
                    // Four-side scrim over the uncropped regions of the image
                    let top_h = (cy - top).max(0.0);
                    let bot_h = ((top + draw_h) - (cy + ch)).max(0.0);
                    let left_w = (cx - left).max(0.0);
                    let right_w = ((left + draw_w) - (cx + cw)).max(0.0);
                    if top_h > 0.5 {
                        picture =
                            picture.child(el().absolute(left, top).size(draw_w, top_h).fill(scrim));
                    }
                    if bot_h > 0.5 {
                        picture = picture
                            .child(el().absolute(left, cy + ch).size(draw_w, bot_h).fill(scrim));
                    }
                    if left_w > 0.5 {
                        picture =
                            picture.child(el().absolute(left, cy).size(left_w, ch).fill(scrim));
                    }
                    if right_w > 0.5 {
                        picture =
                            picture.child(el().absolute(cx + cw, cy).size(right_w, ch).fill(scrim));
                    }
                    picture = picture.child(
                        el().key("rv-crop-overlay")
                            .absolute(cx, cy)
                            .size(cw, ch)
                            .border(2.0, t.accent),
                    );
                }
                viewport = viewport.child(picture);
            }
        } else {
            let emblem = row()
                .size(72.0, 72.0)
                .center()
                .radius(18.0)
                .fill(t.accent.alpha(if t.is_dark { 0.16 } else { 0.12 }))
                .border(1.0, t.accent.alpha(0.36))
                .child(icon(&icons::BRAND_MARK, 38.0).color(t.accent_text));

            let empty_actions = row()
                .gap(12.0)
                .pt(8.0)
                .items_center()
                .child(
                    Button::new(loc.translate("action-paste", &[]))
                        .icon(&icons::CLIPBOARD)
                        .control_size(ControlSize::Large)
                        .variant(ButtonVariant::Submit)
                        .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                            s.dispatch_cmd(AppCommand::PasteFromClipboard, tx);
                        })
                        .build(k)
                        .key("empty-paste")
                        .keyboard_focus_only(),
                )
                .child(
                    Button::new(loc.translate("mode-library", &[]))
                        .icon(&icons::GRID)
                        .control_size(ControlSize::Large)
                        .variant(ButtonVariant::Neutral)
                        .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                            s.dispatch_cmd(AppCommand::SwitchMode(AppMode::Library), tx);
                        })
                        .build(k)
                        .key("empty-library")
                        .keyboard_focus_only(),
                );

            let empty_card = apply_shadows(
                col()
                    .key("rv-empty-state")
                    .padding(40.0)
                    .gap(14.0)
                    .center()
                    .radius(16.0)
                    .fill(t.raised)
                    .border(1.0, t.border)
                    .child(emblem)
                    .child(
                        text(loc.translate("footer-empty", &[]))
                            .font(TextStyle::new(20.0 * k.text_scale(), 600.0))
                            .color(k.c.text_base),
                    )
                    .child(
                        text(loc.translate("empty-drop-hint", &[]))
                            .font(k.ty.ui)
                            .color(k.c.text_muted),
                    )
                    .child(empty_actions),
                &k.elevation.raised,
            );
            viewport = viewport.child(row().w_full().h_full().center().child(empty_card));
        }

        let mut viewport_col = col()
            .key("rv-viewport-col")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .child(viewport);
        if show_chrome && ctrl.state.video_transport.is_some() {
            viewport_col = viewport_col.child(build_video_transport_bar(state, t));
        }

        let mut split_row = row()
            .key("rv-viewer-split")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .child(viewport_col);
        if ctrl.state.is_inspector_open {
            split_row = split_row.child(build_inspector_drawer(state, t));
        }

        let mut right_workspace = col()
            .key("rv-viewer-workspace")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0);
        if ctrl.state.is_crop_mode {
            right_workspace = right_workspace.child(build_crop_bar(state, t));
        }
        if ctrl.state.is_resize_dialog_open {
            right_workspace = right_workspace.child(build_resize_bar(state, t));
        }
        right_workspace = right_workspace.child(split_row);

        let mut main_row = row().key("rv-viewer-body").w_full().grow(1.0).min_h(0.0);
        if show_chrome {
            main_row = main_row.child(build_edit_rail(state, t));
        }
        main_row.child(right_workspace)
    }

    fn build_inspector_drawer(state: &RuneShellState, t: &StudioTheme) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;

        let header = row()
            .w_full()
            .items_center()
            .justify_between()
            .pb(10.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
            .child(
                text(loc.translate("inspector-title", &[]))
                    .font(TextStyle::new(16.0 * k.text_scale(), 600.0))
                    .color(k.c.text_base),
            )
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "inspector-close",
                    glyph: &icons::CLOSE,
                    tooltip: loc.translate("action-dismiss", &[]),
                    shortcut: None,
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::ToggleInspector,
                },
            ));

        let mut content = col().w_full().gap(14.0);

        if let Some(hist) = &ctrl.state.active_histogram {
            let mut luma_64 = [0u64; 64];
            let mut r_64 = [0u64; 64];
            let mut g_64 = [0u64; 64];
            let mut b_64 = [0u64; 64];
            let mut peak_count = 1u64;
            for bucket in 0..64 {
                for offset in 0..4 {
                    let bin = bucket * 4 + offset;
                    luma_64[bucket] += u64::from(hist.luma[bin]);
                    r_64[bucket] += u64::from(hist.red[bin]);
                    g_64[bucket] += u64::from(hist.green[bin]);
                    b_64[bucket] += u64::from(hist.blue[bin]);
                }
                peak_count = peak_count
                    .max(luma_64[bucket])
                    .max(r_64[bucket])
                    .max(g_64[bucket])
                    .max(b_64[bucket]);
            }

            let mut bars = row()
                .w_full()
                .h(96.0)
                .px(6.0)
                .pt(8.0)
                .pb(4.0)
                .gap(1.0)
                .items_end()
                .radius(k.radius.sm)
                .fill(t.canvas)
                .border(1.0, k.c.border_muted);

            let c_red = theme::hist_red();
            let c_green = theme::hist_green();
            let c_blue = theme::hist_blue();
            let c_luma = k.c.text_muted.alpha(0.75);

            for bucket in 0..64 {
                let h_l = ((luma_64[bucket] as f32 / peak_count as f32) * 80.0).clamp(1.0, 80.0);
                let r_dom = r_64[bucket] >= g_64[bucket] && r_64[bucket] >= b_64[bucket];
                let g_dom = g_64[bucket] > r_64[bucket] && g_64[bucket] >= b_64[bucket];
                let bar_color = if r_dom && r_64[bucket] > luma_64[bucket] {
                    c_red
                } else if g_dom && g_64[bucket] > luma_64[bucket] {
                    c_green
                } else if b_64[bucket] > luma_64[bucket] {
                    c_blue
                } else {
                    c_luma
                };
                bars = bars.child(el().grow(1.0).h(h_l).radius(1.0).fill(bar_color));
            }

            let hist_body = col()
                .w_full()
                .gap(8.0)
                .child(
                    text(loc.translate(
                        "inspector-histogram",
                        &[("luma", format!("{:.1}", hist.mean_luma()))],
                    ))
                    .font(k.ty.small)
                    .color(k.c.text_muted),
                )
                .child(bars)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(
                            text(format!("Peak bin: {}", hist.peak_bin()))
                                .font(k.ty.mono)
                                .color(k.c.text_muted),
                        )
                        .child(
                            text(format!("{} px", hist.total_pixels))
                                .font(k.ty.mono)
                                .color(k.c.text_muted),
                        ),
                );
            content = content.child(t.section_card(
                &loc.translate("inspector-section-histogram", &[]),
                hist_body,
            ));
        }

        if let Some(meta) = ctrl.state.active_media.as_ref().and_then(|m| m.metadata()) {
            let mut file_body = col()
                .w_full()
                .gap(8.0)
                .child(kv_row(k, "Format", meta.format.display_name().to_string()))
                .child(kv_row(
                    k,
                    "Dimensions",
                    loc.format_dimensions(meta.width, meta.height),
                ))
                .child(kv_row(
                    k,
                    "Size",
                    loc.format_file_size(meta.file_size_bytes),
                ))
                .child(kv_row(k, "Bit Depth", format!("{}-bit", meta.bit_depth)))
                .child(kv_row(
                    k,
                    "Color Space",
                    color_space_label(meta.color_space).to_string(),
                ));
            if let Some((dt, _)) = meta.display_date() {
                file_body = file_body.child(kv_row(k, "Date", dt.to_string()));
            }
            content = content
                .child(t.section_card(&loc.translate("inspector-section-file", &[]), file_body));

            let exif = &meta.exif;
            let exif_fields: [(&str, Option<&String>); 7] = [
                ("Make", exif.camera_make.as_ref()),
                ("Model", exif.camera_model.as_ref()),
                ("Lens", exif.lens_model.as_ref()),
                ("Exposure", exif.exposure_time.as_ref()),
                ("Aperture", exif.f_number.as_ref()),
                ("ISO", exif.iso.as_ref()),
                ("Focal Length", exif.focal_length.as_ref()),
            ];
            let present: Vec<(&str, String)> = exif_fields
                .into_iter()
                .filter_map(|(label, v)| v.map(|s| (label, s.clone())))
                .collect();
            if !present.is_empty() {
                let mut exif_body = col().w_full().gap(8.0);
                for (label, val) in present {
                    exif_body = exif_body.child(kv_row(k, label, val));
                }
                content = content.child(
                    t.section_card(&loc.translate("inspector-section-exif", &[]), exif_body),
                );
            }
        }

        let scroll_pane = col()
            .key("rv-inspector-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(content)
            .scroll_bar_styled(t.scrollbar_style());

        col()
            .key("rv-inspector")
            .w(332.0)
            .h_full()
            .padding(14.0)
            .gap(12.0)
            .fill(t.panel)
            .border_sides([0.0, 0.0, 0.0, 1.0], t.border)
            .child(header)
            .child(scroll_pane)
    }

    fn kv_row(k: &Kit, label: &str, value: String) -> El {
        row()
            .w_full()
            .justify_between()
            .gap(8.0)
            .items_center()
            .child(text(label).font(k.ty.small).color(k.c.text_muted))
            .child(text(value).font(k.ty.mono).color(k.c.text_base).truncate())
    }

    fn build_video_transport_bar(state: &RuneShellState, t: &StudioTheme) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let Some(vid) = &ctrl.state.video_transport else {
            return el();
        };

        let play_icon = if vid.playing {
            &icons::PAUSE
        } else {
            &icons::PLAY
        };
        let play_tip = if vid.playing {
            loc.translate("action-pause", &[])
        } else {
            loc.translate("action-play", &[])
        };
        let mute_icon = if vid.muted {
            &icons::VOLUME_MUTE
        } else {
            &icons::VOLUME
        };
        let mute_tip = if vid.muted {
            loc.translate("action-unmute", &[])
        } else {
            loc.translate("action-mute", &[])
        };
        let duration_ms = vid.track.duration_ms.max(1);
        let progress = (vid.position_ms as f32 / duration_ms as f32).clamp(0.0, 1.0);
        let next_speed = vid.speed.cycle();

        let scrub_bar = el()
            .key("vid-scrub")
            .grow(1.0)
            .min_w(60.0)
            .h(18.0)
            .items_center()
            .cursor(Cursor::Pointer)
            .on_drag(move |s: &mut RuneShellState, d: &mut Drag, tx: &mut Tx| {
                if !d.cancelled() {
                    let frac = (d.x / d.w.max(1.0)).clamp(0.0, 1.0);
                    let target = (frac as f64 * duration_ms as f64).round() as u64;
                    s.dispatch_cmd(AppCommand::VideoSeekMs(target), tx);
                }
            })
            .child(
                el().w_full()
                    .h(6.0)
                    .radius(3.0)
                    .fill(t.canvas)
                    .border(1.0, k.c.border_muted)
                    .child(
                        el().pin_frac(Some(0.0), Some(0.0), Some(1.0 - progress), Some(0.0))
                            .radius(3.0)
                            .fill(t.accent),
                    ),
            );

        let bar = row()
            .key("rv-video-bar")
            .w_full()
            .max_w(680.0)
            .px(12.0)
            .py(7.0)
            .gap(6.0)
            .items_center()
            .radius(k.radius.lg)
            .fill(t.raised)
            .border(1.0, t.border)
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "vid-play",
                    glyph: play_icon,
                    tooltip: play_tip,
                    shortcut: Some("Space"),
                    size: ControlSize::Regular,
                    variant: IconButtonVariant::Submit,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::VideoTogglePlay,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "vid-back",
                    glyph: &icons::SKIP_BACK,
                    tooltip: "-1f".into(),
                    shortcut: None,
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::VideoStepBackward,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "vid-fwd",
                    glyph: &icons::SKIP_FORWARD,
                    tooltip: "+1f".into(),
                    shortcut: None,
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::VideoStepForward,
                },
            ))
            .child(scrub_bar)
            .child(
                text(format!(
                    "{} / {}",
                    format_timecode(vid.position_ms),
                    format_timecode(vid.track.duration_ms)
                ))
                .font(k.ty.mono)
                .color(k.c.text_muted),
            )
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "vid-speed",
                    label: format!("{:.1}×", vid.speed.multiplier()),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: false,
                    disabled: false,
                    cmd: AppCommand::VideoSetSpeed(next_speed),
                },
            ))
            .child(tinted_tool_icon_btn(
                t,
                IconTone::MutedToggle,
                ToolIconSpec {
                    key: "vid-mute",
                    glyph: mute_icon,
                    tooltip: mute_tip,
                    shortcut: None,
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: vid.muted,
                    disabled: false,
                    cmd: AppCommand::VideoToggleMute,
                },
            ))
            .child(tool_icon_btn(
                k,
                ToolIconSpec {
                    key: "vid-loop",
                    glyph: &icons::REPEAT,
                    tooltip: loc.translate("action-loop", &[]),
                    shortcut: None,
                    size: ControlSize::Small,
                    variant: IconButtonVariant::Ghost,
                    active: vid.looping,
                    disabled: false,
                    cmd: AppCommand::VideoToggleLoop,
                },
            ))
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "vid-down",
                    label: "−".into(),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: false,
                    disabled: vid.volume_pct == 0,
                    cmd: AppCommand::VideoSetVolume(vid.volume_pct.saturating_sub(5)),
                },
            ))
            .child(
                text(format!("{}%", vid.volume_pct))
                    .font(k.ty.mono)
                    .color(k.c.text_muted),
            )
            .child(pill_btn(
                t,
                PillButtonSpec {
                    key: "vid-up",
                    label: "+".into(),
                    size: ControlSize::Small,
                    variant: ButtonVariant::Ghost,
                    active: false,
                    disabled: vid.volume_pct == 100,
                    cmd: AppCommand::VideoSetVolume(vid.volume_pct.saturating_add(5)),
                },
            ));

        row()
            .key("rv-video-bar-wrap")
            .w_full()
            .px(16.0)
            .py(8.0)
            .justify_center()
            .fill(t.panel)
            .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
            .child(apply_shadows(bar, &k.elevation.floating))
    }

    fn folder_row(
        t: &StudioTheme,
        key: String,
        glyph: &'static Icon,
        label: String,
        target: PathBuf,
    ) -> El {
        let k = &t.kit;
        row()
            .key(key)
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(8.0)
            .items_center()
            .radius(k.radius.sm)
            .hover(k.c.hover)
            .press_fill(k.c.pressed)
            .role("button")
            .label(label.clone())
            .focusable(true)
            .focus_ring(2.0, -2.0, k.c.border_focus)
            .keyboard_focus_only()
            .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                s.dispatch_cmd(AppCommand::LibraryOpenFolder(target.clone()), tx);
            })
            .child(icon(glyph, 20.0).color(t.icons.folder))
            .child(
                text(label)
                    .font(k.ty.ui)
                    .color(k.c.text_base)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate(),
            )
    }

    fn build_library_body(state: &RuneShellState, t: &std::rc::Rc<StudioTheme>) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;
        let lib = &ctrl.state.library;

        // Left folder sidebar
        let mut folder_items = col().w_full().gap(2.0);

        if let Some(parent) = lib
            .current_folder
            .as_ref()
            .and_then(|f| f.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf)
        {
            folder_items = folder_items.child(folder_row(
                t,
                "lib-parent".into(),
                &icons::FOLDER_UP,
                loc.translate("library-parent-folder", &[]),
                parent,
            ));
        }

        for (idx, folder) in lib.subfolders.iter().enumerate() {
            folder_items = folder_items.child(folder_row(
                t,
                format!("lib-sub-{idx}"),
                &icons::FOLDER,
                folder.name.clone(),
                folder.path.clone(),
            ));
        }

        let sidebar_scroll = col()
            .key("rv-lib-sidebar-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(folder_items)
            .scroll_bar_styled(t.scrollbar_style());

        let current_folder_label = lib
            .current_folder
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| loc.translate("mode-library", &[]));

        let sidebar = col()
            .key("rv-lib-sidebar")
            .w(260.0)
            .h_full()
            .padding(14.0)
            .gap(10.0)
            .fill(t.panel)
            .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
            .child(
                text(loc.translate("library-folders", &[]).to_uppercase())
                    .font(t.section_heading_style())
                    .color(k.c.text_muted),
            )
            .child(
                text(current_folder_label.clone())
                    .font(k.ty.small)
                    .color(k.c.text_faint)
                    .truncate()
                    .help(current_folder_label),
            )
            .child(sidebar_scroll);

        // Right filter bar + responsive thumbnail grid
        let filtered = &lib.indices;
        let fav_icon = if lib.favorites_only {
            &icons::STAR_FILLED
        } else {
            &icons::STAR
        };

        let mut fav_filter_btn = Button::new(loc.translate("library-filter-favorites", &[]))
            .icon(fav_icon)
            .control_size(ControlSize::Small)
            .variant(ButtonVariant::Ghost)
            .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                s.dispatch_cmd(AppCommand::LibraryToggleFavoritesOnly, tx);
            });
        if lib.favorites_only {
            let skin = t.favorite_active_pill_skin();
            fav_filter_btn = fav_filter_btn.pressed(true).skin_with(move |_| skin);
        } else {
            let skin = t.favorite_hover_icon_skin();
            fav_filter_btn = fav_filter_btn.skin_with(move |_| skin);
        }

        let item_count = loc.translate(
            "library-item-count",
            &[("count", filtered.len().to_string())],
        );

        let filter_bar = row()
            .key("rv-filter-bar")
            .w_full()
            .min_h(52.0)
            .px(16.0)
            .py(8.0)
            .gap(6.0)
            .items_center()
            .justify_between()
            .fill(t.raised)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
            .child(
                row()
                    .items_center()
                    .gap(6.0)
                    .child(
                        fav_filter_btn
                            .build(k)
                            .key("lib-fav-only")
                            .keyboard_focus_only(),
                    )
                    .child(toolbar_divider(t))
                    .child(pill_btn(
                        t,
                        PillButtonSpec {
                            key: "lib-sort-name",
                            label: loc.translate("sort-name", &[]),
                            size: ControlSize::Small,
                            variant: ButtonVariant::Ghost,
                            active: lib.sort_by == LibrarySortBy::NameNatural,
                            disabled: false,
                            cmd: AppCommand::LibrarySetSort(LibrarySortBy::NameNatural),
                        },
                    ))
                    .child(pill_btn(
                        t,
                        PillButtonSpec {
                            key: "lib-sort-size",
                            label: loc.translate("sort-size", &[]),
                            size: ControlSize::Small,
                            variant: ButtonVariant::Ghost,
                            active: lib.sort_by == LibrarySortBy::FileSizeDesc,
                            disabled: false,
                            cmd: AppCommand::LibrarySetSort(LibrarySortBy::FileSizeDesc),
                        },
                    ))
                    .child(pill_btn(
                        t,
                        PillButtonSpec {
                            key: "lib-sort-mod",
                            label: loc.translate("sort-modified", &[]),
                            size: ControlSize::Small,
                            variant: ButtonVariant::Ghost,
                            active: lib.sort_by == LibrarySortBy::ModifiedDesc,
                            disabled: false,
                            cmd: AppCommand::LibrarySetSort(LibrarySortBy::ModifiedDesc),
                        },
                    )),
            )
            .child(
                row()
                    .px(10.0)
                    .py(3.0)
                    .radius(999.0)
                    .fill(t.canvas)
                    .border(1.0, k.c.border_muted)
                    .child(
                        text(item_count)
                            .font(k.ty.small_medium)
                            .color(k.c.text_muted),
                    ),
            );

        let grid_pane = if filtered.is_empty() {
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .gap(10.0)
                .fill(t.canvas)
                .child(icon(&icons::IMAGE, 40.0).color(k.c.icon_muted))
                .child(
                    text(loc.translate("library-empty", &[]))
                        .font(k.ty.ui)
                        .color(k.c.text_muted),
                )
        } else {
            let theme = t.clone();
            let grid_box = col()
                .key("rv-lib-grid")
                .w_full()
                .padding(16.)
                .gap(14.)
                .virtual_grid(
                    filtered.len(),
                    (200., 224.),
                    |s: &RuneShellState, i| {
                        let lib = &s.controller.state.library;
                        format!("{}-{}", lib.revision, lib.indices[i]).into()
                    },
                    move |state: &RuneShellState, idx| {
                        let lib = &state.controller.state.library;
                        let entry = &lib.entries[lib.indices[idx]];
                        let t = &theme;
                        let k = &t.kit;
                        let loc = state.controller.localizer();
                        let open_path = entry.path.clone();
                        let thumb_box = match state.thumb_pixels.get(&entry.path) {
                            Some(px) => el()
                                .w_full()
                                .h(144.0)
                                .radius(k.radius.sm)
                                .fill(t.canvas)
                                .pixels_fit(px, rune::SurfaceFit::Fit),
                            None => row()
                                .w_full()
                                .h(144.0)
                                .center()
                                .radius(k.radius.sm)
                                .fill(t.canvas)
                                .child(icon(&icons::IMAGE, 32.0).color(k.c.icon_faint)),
                        };
                        let mut meta_row = row()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(6.0)
                            .child(
                                text(entry.file_name.clone())
                                    .font(k.ty.small_medium)
                                    .color(k.c.text_base)
                                    .truncate()
                                    .grow(1.0),
                            );
                        if entry.is_favorite {
                            meta_row = meta_row
                                .child(icon(&icons::STAR_FILLED, 15.0).color(t.icons.favorite));
                        }
                        let card = col()
                            .key(format!("lib-card-{idx}"))
                            .padding(10.0)
                            .gap(8.0)
                            .radius(k.radius.lg)
                            .fill(t.raised)
                            .border(1.0, t.border)
                            .hover(k.c.hover)
                            .hover_border(t.accent.alpha(0.65))
                            .press_fill(k.c.pressed)
                            .role("button")
                            .label(entry.file_name.clone())
                            .focusable(true)
                            .focus_ring(2.0, -2.0, k.c.border_focus)
                            .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                                s.dispatch_cmd(AppCommand::OpenPath(open_path.clone()), tx);
                            })
                            .keyboard_focus_only()
                            .child(thumb_box)
                            .child(meta_row)
                            .child(
                                text(format!(
                                    "{}  ·  {}",
                                    entry.format.display_name(),
                                    loc.format_file_size(entry.file_size)
                                ))
                                .font(k.ty.small)
                                .color(k.c.text_muted),
                            );
                        card
                    },
                )
                .on_visible_rows_detail(|s: &mut RuneShellState, range| {
                    s.visible = range.overlapping;
                    s.sync_library_thumbnails();
                    false
                });
            col()
                .key("rv-lib-grid-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .fill(t.canvas)
                .scroll(ScrollSpec::default())
                .child(grid_box)
                .scroll_bar_styled(t.scrollbar_style())
        };

        let right_pane = col()
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .child(filter_bar)
            .child(grid_pane);

        row()
            .key("rv-library")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(sidebar)
            .child(right_pane)
    }

    fn status_chip(k: &Kit, label: String, mono: bool) -> El {
        text(label)
            .font(if mono { k.ty.mono } else { k.ty.small })
            .color(k.c.text_muted)
    }

    fn build_status_bar(state: &RuneShellState, t: &StudioTheme) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let k = &t.kit;

        let mut bar = row()
            .key("rv-status-bar")
            .w_full()
            .min_h(36.0)
            .px(16.0)
            .py(7.0)
            .gap(14.0)
            .items_center()
            .fill(t.raised)
            .border_sides([1.0, 0.0, 0.0, 0.0], t.border);

        if let Some(meta) = ctrl.state.active_media.as_ref().and_then(|m| m.metadata()) {
            let orig_dims = loc.format_dimensions(meta.width, meta.height);
            let dims_str = if ctrl.state.edit_stack.is_dirty() {
                let (ew, eh) = ctrl
                    .state
                    .edit_stack
                    .effective_dimensions(meta.width, meta.height);
                loc.translate(
                    "footer-dimensions-edited",
                    &[
                        ("original", orig_dims),
                        ("edited", loc.format_dimensions(ew, eh)),
                    ],
                )
            } else {
                orig_dims
            };

            bar = bar
                .child(status_chip(
                    k,
                    loc.format_file_size(meta.file_size_bytes),
                    true,
                ))
                .child(status_chip(k, dims_str, true))
                .child(
                    row()
                        .px(7.0)
                        .py(2.0)
                        .radius(k.radius.xs)
                        .fill(t.accent.alpha(if t.is_dark { 0.16 } else { 0.12 }))
                        .border(1.0, t.accent.alpha(0.36))
                        .child(
                            text(meta.format.display_name())
                                .font(k.ty.small_medium)
                                .color(t.accent_text),
                        ),
                );
            if let Some((dt, is_exif)) = meta.display_date() {
                let key = if is_exif {
                    "footer-date-exif"
                } else {
                    "footer-date-modified"
                };
                bar = bar.child(
                    status_chip(k, loc.translate(key, &[("date", dt.to_string())]), false)
                        .min_w(0.0)
                        .shrink()
                        .truncate(),
                );
            }
            bar = bar.child(spacer());
            if let Some(idx) = ctrl.state.directory_index {
                if ctrl.state.directory_len > 0 {
                    bar = bar.child(status_chip(
                        k,
                        loc.translate(
                            "footer-position",
                            &[
                                ("current", (idx + 1).to_string()),
                                ("total", ctrl.state.directory_len.to_string()),
                            ],
                        ),
                        true,
                    ));
                }
            }
            bar = bar
                .child(status_chip(k, ctrl.format_zoom_label(), true))
                .child(status_chip(
                    k,
                    color_space_label(meta.color_space).to_string(),
                    false,
                ));
        } else {
            bar = bar.child(status_chip(k, loc.translate("footer-empty", &[]), false));
        }

        bar
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use rune::{Env, Mods};
        use rv_domain::{
            ColorSpaceKind, EncodeOptions, ExifInfo, FavoritesRepository, ImageFormatKind,
            PlatformShell,
        };
        use rv_i18n::FluentLocalizer;
        use rv_platform::{FsDirectoryNavigator, MockPlatformShell};
        use rv_store::SqliteFavoritesRepo;
        use tempfile::tempdir;

        fn write_png(reg: &CodecRegistry, path: &std::path::Path, w: u32, h: u32, color: [u8; 4]) {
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

        /// Opens any file as the same silent clip, so no test needs a video file or libmpv.
        fn clip_codecs() -> Arc<CodecRegistry> {
            let mut reg = CodecRegistry::with_defaults();
            reg.register_video_decoder(Arc::new(rv_codecs::SyntheticTestVideoDecoder::default()));
            Arc::new(reg)
        }

        /// A window on screen that shows `file`.
        fn open_window(
            config: AppConfig,
            codecs: Arc<CodecRegistry>,
            file: &Path,
        ) -> rune::Runtime<RuneShellState> {
            let repo = Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap());
            let (renderer, frame) = RunePixelsRenderer::new();
            let mut ctrl = SessionController::new(
                config,
                codecs.clone(),
                Box::new(FsDirectoryNavigator::new()),
                repo.clone(),
                Arc::new(MockPlatformShell::new(false)),
                Box::new(FluentLocalizer::new(Some("en-US")).unwrap()),
                Box::new(renderer),
                None,
            );
            ctrl.dispatch(AppCommand::OpenPath(file.into()));
            let mut rt = build_app(ctrl, frame, codecs, repo)
                .headless_runtime((1360., 840.), Env::new(true, 1.));
            rt.frame(0.);
            rt
        }

        #[test]
        fn repeat_button_and_new_switches_work() {
            let dir = tempdir().unwrap();
            let video = dir.path().join("clip.mp4");
            std::fs::write(&video, b"synthetic").unwrap();
            let mut rt = open_window(AppConfig::default(), clip_codecs(), &video);

            let looping = |rt: &rune::Runtime<RuneShellState>| {
                let st = &rt.state.controller.state;
                let v = st.video_transport.as_ref().unwrap();
                (v.looping, st.config.video_loop)
            };
            assert_eq!(looping(&rt), (false, false));
            rt.click("vid-loop");
            rt.frame(0.1);
            assert_eq!(looping(&rt), (true, true));
            rt.click("vid-loop");
            rt.frame(0.1);
            assert_eq!(looping(&rt), (false, false));

            rt.click("btn-settings");
            rt.frame(0.1);
            rt.frame(0.5);
            let mut turn_off = |key: &str, read: fn(&AppConfig) -> bool| {
                assert!(read(&rt.state.controller.state.config), "{key}");
                rt.click(key);
                rt.frame(0.1);
                assert!(!read(&rt.state.controller.state.config), "{key}");
            };
            turn_off("settings-single-instance", |c| c.single_instance);
            turn_off("settings-animate-zoom", |c| c.animate_zoom);
        }

        #[test]
        fn later_starts_open_their_file_in_this_window() {
            let dir = tempdir().unwrap();
            let codecs = clip_codecs();
            let first = dir.path().join("first.png");
            let second = dir.path().join("second.png");
            for file in [&first, &second] {
                write_png(&codecs, file, 640, 480, [9, 9, 9, 255]);
            }
            std::fs::write(dir.path().join("clip.mp4"), b"synthetic").unwrap();
            let config = AppConfig {
                confirm_delete: true,
                ..Default::default()
            };
            let mut rt = open_window(config, codecs, &first);
            let start = |rt: &mut rune::Runtime<RuneShellState>, args: &[&str]| {
                let args = args.iter().map(Into::into).collect();
                rt.update(|s, _| s.receive(LaunchArgs::new(args, Some(dir.path().into()))));
                rt.frame(0.1);
            };
            let shown = |rt: &rune::Runtime<RuneShellState>| {
                rt.state.controller.state.active_path.clone().unwrap()
            };

            start(&mut rt, &[]);
            assert_eq!(shown(&rt), first);
            rt.state.is_settings_open = true;
            start(&mut rt, &["second.png"]);
            assert_eq!(shown(&rt), second);
            assert!(!rt.state.is_settings_open);

            // The open picture comes back from the library with its edits and zoom.
            let c = &mut rt.state.controller;
            c.dispatch(AppCommand::RotateRight);
            c.dispatch(AppCommand::ToggleZoomFitOrActual);
            let zoom = c.state.zoom;
            c.dispatch(AppCommand::SwitchMode(AppMode::Library));
            start(&mut rt, &[second.to_str().unwrap()]);
            let st = &rt.state.controller.state;
            assert!(st.mode == AppMode::Viewer && st.edit_stack.is_dirty() && st.zoom == zoom);
            assert!(!st.guard.is_prompt_open());

            // Another file waits for the open question, then asks about the edits.
            rt.state
                .controller
                .dispatch(AppCommand::RequestDeleteCurrent);
            start(&mut rt, &["first.png"]);
            assert!(rt.state.controller.state.confirming_delete);
            assert!(!rt.state.controller.state.guard.is_prompt_open());
            rt.frame(0.5);
            rt.click("cancel-delete");
            rt.frame(0.1);
            assert!(rt.state.controller.state.guard.is_prompt_open());
            assert_eq!(shown(&rt), second);
            rt.state
                .controller
                .dispatch(AppCommand::ResolveUnsavedGuard(
                    UnsavedDecision::DiscardChanges,
                ));
            assert_eq!(shown(&rt), first);

            // A video that is already open plays on.
            start(&mut rt, &["clip.mp4"]);
            let c = &mut rt.state.controller;
            c.dispatch(AppCommand::VideoSeekMs(3_000));
            c.dispatch(AppCommand::VideoTogglePlay);
            start(&mut rt, &["clip.mp4"]);
            let v = rt.state.controller.state.video_transport.as_ref().unwrap();
            assert!(v.playing && v.position_ms == 3_000);

            start(&mut rt, &["."]);
            assert_eq!(rt.state.controller.state.mode, AppMode::Library);
            start(&mut rt, &["second.png"]);
            assert_eq!(rt.state.controller.state.mode, AppMode::Viewer);
            assert_eq!(shown(&rt), second);
        }

        /// Two real processes, but no window.
        #[cfg(windows)]
        #[test]
        fn a_second_process_hands_its_start_to_the_first() {
            const FOLDER: &str = "RV_TEST_INSTANCE";
            const THIS_TEST: &str =
                "rune_compat::native::tests::a_second_process_hands_its_start_to_the_first";
            if let Some(folder) = std::env::var_os(FOLDER) {
                assert!(running_window_takes_over(Path::new(&folder)));
                return;
            }
            let dir = tempdir().unwrap();
            assert!(!running_window_takes_over(dir.path()));
            let start = |folder: &Path| {
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", THIS_TEST])
                    .env(FOLDER, folder)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .unwrap()
            };
            let mut second = start(dir.path());
            let mut other_edition = start(&dir.path().join("portable"));
            assert!(second.wait().unwrap().success());
            assert!(!other_edition.wait().unwrap().success());
        }

        fn press(rt: &mut rune::Runtime<RuneShellState>, key: &str) {
            rt.key(KeyEvent {
                key: Key::Text(key.into()),
                mods: Mods::NONE,
            });
            rt.frame(0.);
        }

        #[test]
        fn zooming_glides_around_the_cursor_unless_switched_off() {
            let dir = tempdir().unwrap();
            let codecs = clip_codecs();
            let (photo, next) = (dir.path().join("a.png"), dir.path().join("b.png"));
            for file in [&photo, &next] {
                write_png(&codecs, file, 400, 300, [9, 9, 9, 255]);
            }
            let mut rt = open_window(AppConfig::default(), codecs.clone(), &photo);
            rt.frame(0.5);
            let rect = |rt: &rune::Runtime<RuneShellState>| rt.presented("rv-image").unwrap().0;
            let start = rect(&rt);
            assert_eq!(start[2..], [400., 300.]);

            // The pixel under the cursor stays there while the picture grows.
            let cursor = [start[0] + 100., start[1] + 75.];
            let wheel = |dy: f32| WheelEvent::new(0., dy).at(cursor[0], cursor[1]);
            rt.wheel_event(wheel(-60.));
            rt.frame(0.);
            let mut width = 400.;
            for _ in 0..2 {
                rt.frame(0.05);
                let [x, y, w, h] = rect(&rt);
                assert!(w > width && w < 460., "{w}");
                assert!(((cursor[0] - x) / w - 0.25).abs() < 2e-3);
                assert!(((cursor[1] - y) / h - 0.25).abs() < 2e-3);
                width = w;
            }
            rt.frame(0.05);
            assert!((rect(&rt)[2] - 460.).abs() < 0.1);
            assert!(rt.state.zoom_motion.is_none());

            // A touchpad sends a little in every frame, which must not hold the picture back.
            for _ in 0..10 {
                rt.wheel_event(wheel(-6.));
                rt.frame(0.016);
            }
            let w = rect(&rt)[2];
            assert!(w > 495. && w < 529., "{w}");

            // Panning on the way counts.
            rt.frame(0.2);
            let before = rect(&rt);
            press(&mut rt, "0");
            rt.frame(0.05);
            rt.update(|s, tx| s.dispatch_cmd(AppCommand::PanBy { dx: 0.1, dy: 0. }, tx));
            assert!(rt.state.zoom_motion.is_some());
            rt.frame(0.1);
            let area = rt.presented("rv-viewport").unwrap().0;
            assert!((rect(&rt)[0] - start[0] - 0.1 * area[2]).abs() < 1.);
            assert!(before[2] > 528. && rect(&rt)[2] == 400.);

            // Neither the next picture nor its preview inherits the zoom.
            let zoom_in = |rt: &mut rune::Runtime<RuneShellState>| {
                press(rt, "1");
                press(rt, "+");
                assert!(rt.state.zoom_motion.is_some());
            };
            zoom_in(&mut rt);
            let Ok(MediaContent::Still(preview)) = codecs.decode_file(&next) else {
                panic!("b.png is a still picture");
            };
            rt.update(|s, _| {
                s.controller.state.zoom.reset_fit();
                s.controller.state.preview = Some(preview);
            });
            rt.frame(0.);
            assert_eq!(rect(&rt), start);
            rt.update(|s, _| s.controller.state.preview = None);
            zoom_in(&mut rt);
            rt.update(|s, tx| s.dispatch_cmd(AppCommand::NextImage, tx));
            rt.frame(0.);
            assert_eq!(rect(&rt), start);

            rt.state.controller.state.config.animate_zoom = false;
            press(&mut rt, "+");
            assert_eq!(rect(&rt)[2], 500.);
        }

        #[test]
        fn large_pictures_zoom_without_gaps_between_overview_and_tiles() {
            let dir = tempdir().unwrap();
            let codecs = clip_codecs();
            let photo = dir.path().join("wide.png");
            write_png(&codecs, &photo, 5000, 40, [9, 9, 9, 255]);
            let mut rt = open_window(AppConfig::default(), codecs, &photo);
            rt.frame(0.5);
            let area = rt.presented("rv-viewport").unwrap().0;
            // Returns the width of the picture if only the overview shows, or checks the tiles.
            let overview = |rt: &rune::Runtime<RuneShellState>| {
                if let Some(([x, _, w, _], _)) = rt.presented("rv-image") {
                    assert!(x <= area[0] + 0.5 && x + w >= area[0] + area[2] - 0.5);
                    return Some(w);
                }
                let tiles: Vec<_> = (0..5)
                    .filter_map(|col| rt.presented(&format!("tile-{col}-0")))
                    .map(|([x, _, w, _], _)| (x, x + w))
                    .collect();
                assert!(tiles[0].0 <= area[0] + 0.5);
                assert!(tiles[tiles.len() - 1].1 >= area[0] + area[2] - 0.5);
                None
            };
            assert!(overview(&rt).unwrap() <= area[2] + 0.5);

            // Time stands still until the tiles for the whole zoom are loaded.
            press(&mut rt, "1");
            let waited = std::time::Instant::now();
            while rt.state.tiles.as_ref().unwrap().resident.len() < 3 {
                assert!(waited.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(1));
                rt.update(|s, _| {
                    s.update_tiles();
                });
            }
            for key in ["1", "0"] {
                if key == "0" {
                    press(&mut rt, key);
                }
                let (mut with_tiles, mut wide_overview) = (false, false);
                while rt.state.zoom_motion.is_some() {
                    rt.frame(0.002);
                    match overview(&rt) {
                        Some(w) => wide_overview |= w > 2048.,
                        None => with_tiles = true,
                    }
                }
                assert!(with_tiles && wide_overview, "{key}");
            }
            assert!(overview(&rt).unwrap() <= area[2] + 0.5);
        }

        #[test]
        fn videos_fill_the_window_and_their_bar_hides_in_fullscreen() {
            let dir = tempdir().unwrap();
            let video = dir.path().join("clip.mp4");
            std::fs::write(&video, b"synthetic").unwrap();
            let codecs = clip_codecs();
            let mut rt = open_window(AppConfig::default(), codecs.clone(), &video);
            let rect = |rt: &rune::Runtime<RuneShellState>, key: &str| rt.presented(key).unwrap().0;
            let center = |r: [f32; 4]| (r[0] + r[2] / 2., r[1] + r[3] / 2.);

            // 16 × 12 pixels grow until one side fills the window, up to 3200 %.
            let (image, area) = (rect(&rt, "rv-image"), rect(&rt, "rv-viewport"));
            let fit = (area[2] / 16.).min(area[3] / 12.).min(32.);
            assert!((image[2] - 16. * fit).abs() < 1., "{image:?} in {area:?}");

            rt.key(KeyEvent {
                key: Key::Function(11),
                mods: Mods::NONE,
            });
            rt.frame(0.1);
            rt.frame(0.5);
            let with_bar = rect(&rt, "rv-viewport");
            assert!(rt.presented("rv-video-bar-wrap").is_some());
            rt.frame(3.);
            rt.frame(0.5);
            assert!(rt.presented("rv-video-bar-wrap").is_none());
            assert_eq!(rect(&rt, "rv-viewport"), [0., 0., 1360., 840.]);

            rt.pointer_move(600., 300.);
            rt.frame(0.1);
            rt.frame(0.5);
            assert_eq!(rect(&rt, "rv-viewport"), with_bar);

            // Moving over the bar, resting on it and holding the timeline all keep it.
            let (x, y) = center(rect(&rt, "vid-scrub"));
            rt.pointer_move(x, y);
            for _ in 0..4 {
                rt.frame(1.);
                rt.pointer_move(x, y);
            }
            for _ in 0..4 {
                rt.frame(1.);
            }
            rt.pointer_down(x, y);
            for _ in 0..4 {
                rt.frame(1.);
            }
            assert!(rt.presented("rv-video-bar-wrap").is_some());
            rt.pointer_up(x, y);
            rt.pointer_move(x, 300.);
            rt.frame(1.);
            rt.frame(3.);
            rt.frame(0.5);
            assert!(rt.presented("rv-video-bar-wrap").is_none());

            let picture = dir.path().join("small.png");
            write_png(&codecs, &picture, 16, 12, [9, 9, 9, 255]);
            let mut rt = open_window(AppConfig::default(), codecs, &picture);
            rt.frame(0.1);
            assert_eq!(rect(&rt, "rv-image")[2], 16.);
        }

        #[test]
        fn headless_rune_shell_mounts_image_handles_buttons_keys_and_close_deferral() {
            let dir = tempdir().unwrap();
            let codecs = Arc::new(CodecRegistry::with_defaults());
            let p1 = dir.path().join("a.png");
            let p2 = dir.path().join("b.png");
            write_png(&codecs, &p1, 32, 20, [220, 40, 40, 255]);
            write_png(&codecs, &p2, 16, 16, [40, 200, 60, 255]);

            let repo = Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap());
            let shell = Arc::new(MockPlatformShell::new(true));
            let localizer = Box::new(FluentLocalizer::new(Some("en-US")).unwrap());
            let (renderer, shared_frame) = RunePixelsRenderer::new();

            let mut ctrl = SessionController::new(
                AppConfig::default(),
                Arc::clone(&codecs),
                Box::new(FsDirectoryNavigator::new()),
                Arc::clone(&repo) as Arc<dyn FavoritesRepository>,
                Arc::clone(&shell) as Arc<dyn PlatformShell>,
                localizer,
                Box::new(renderer),
                None,
            );
            ctrl.dispatch(AppCommand::OpenPath(p1.clone()));

            let app = build_app(ctrl, shared_frame, codecs, repo as Arc<dyn ThumbnailCache>);
            let mut rt = app.headless_runtime((1360.0, 840.0), Env::new(true, 1.0));
            rt.frame(0.0);

            // Initial image mounts with real uploaded pixels
            assert_eq!(rt.state.display_dims, (32, 20));
            let img_rect = rt
                .presented("rv-image")
                .expect("rv-image should be mounted");
            assert!(img_rect.0[2] > 0.0 && img_rect.0[3] > 0.0);

            // Navigation arrows and settings controls are no longer in the toolbar
            assert!(rt.presented("btn-prev").is_none());
            assert!(rt.presented("btn-next").is_none());
            assert!(rt.presented("btn-theme").is_none());
            assert!(rt.presented("btn-backdrop").is_none());
            assert!(rt.presented("btn-locale").is_none());
            assert!(rt.presented("btn-logs").is_none());
            assert!(rt.presented("btn-settings").is_some());
            assert!(rt.presented("settings-dialog").is_none());

            // Settings button opens the settings modal; controls mutate config; Escape closes it
            rt.click("btn-settings");
            rt.frame(0.1);
            assert!(rt.state.is_settings_open);
            assert!(rt.presented("settings-dialog").is_some());
            assert!(rt.state.controller.state.config.wrap_navigation);

            // Viewport navigation keys do not leak behind the open settings modal
            rt.key(KeyEvent {
                key: Key::Right,
                mods: Mods::NONE,
            });
            rt.frame(0.2);
            assert_eq!(
                rt.state.controller.state.active_path.as_deref(),
                Some(p1.as_path())
            );

            // Toggling wrap navigation switch inside settings updates config
            rt.click("settings-wrap");
            rt.frame(0.3);
            assert!(!rt.state.controller.state.config.wrap_navigation);

            // File associations button registers all supported image extensions via PlatformShell
            assert!(rt.presented("btn-settings-associations").is_some());
            assert!(rt.presented("settings-associations-status").is_none());
            rt.click("btn-settings-associations");
            rt.frame(0.35);
            let expected_exts = rv_domain::ImageFormatKind::supported_image_extensions();
            let expected_call = format!("register_image_associations:{}", expected_exts.join(","));
            assert!(
                shell.recorded_calls().contains(&expected_call),
                "expected {expected_call} in {:?}",
                shell.recorded_calls()
            );
            assert!(rt
                .state
                .controller
                .state
                .last_notice
                .as_ref()
                .is_some_and(|n| !n.is_error && n.message_key == "notice-associations-registered"));
            assert!(rt.presented("settings-associations-status").is_some());

            // Escape dismisses the settings modal and exit transition unmounts it
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
            rt.frame(0.4);
            rt.frame(1.5);
            assert!(!rt.state.is_settings_open);
            assert!(rt.presented("settings-dialog").is_none());

            // Cmd+, toggles the settings modal open and closed
            rt.key(KeyEvent {
                key: Key::Command(','),
                mods: Mods::CMD,
            });
            rt.frame(1.6);
            assert!(rt.state.is_settings_open);
            assert!(rt.presented("settings-dialog").is_some());
            rt.key(KeyEvent {
                key: Key::Command(','),
                mods: Mods::CMD,
            });
            rt.frame(1.7);
            rt.frame(2.8);
            assert!(!rt.state.is_settings_open);
            assert!(rt.presented("settings-dialog").is_none());

            // Clicking rotate-right toolbar icon rotates pixels (32x20 -> 20x32)
            rt.click("btn-rot-r");
            rt.frame(2.9);
            assert!(rt.state.controller.state.edit_stack.is_dirty());
            assert_eq!(rt.state.display_dims, (20, 32));

            // Dirty window defers close request and opens unsaved guard banner
            assert_eq!(rt.request_close(), CloseResponse::Defer);
            rt.frame(3.0);
            assert!(rt.state.controller.state.guard.is_prompt_open());
            assert!(rt.presented("rv-unsaved-bar").is_some());

            // Escape cancels the unsaved prompt
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Mods::NONE,
            });
            rt.frame(3.1);
            assert!(!rt.state.controller.state.guard.is_prompt_open());

            // Ctrl+Z undoes the rotation and restores original 32x20 dims
            rt.key(KeyEvent {
                key: Key::Command('z'),
                mods: Mods::CMD,
            });
            rt.frame(3.2);
            assert!(!rt.state.controller.state.edit_stack.is_dirty());
            assert_eq!(rt.state.display_dims, (32, 20));

            // Space advances to the second still image
            rt.key(KeyEvent {
                key: Key::Text(" ".to_string()),
                mods: Mods::NONE,
            });
            rt.frame(3.3);
            assert_eq!(
                rt.state.controller.state.active_path.as_deref(),
                Some(p2.as_path())
            );
            assert_eq!(rt.state.display_dims, (16, 16));

            // Clean window accepts close request immediately
            assert_eq!(rt.request_close(), CloseResponse::Close);
        }

        #[test]
        fn library_scroll_requests_thumbnails_past_the_first_256_items() {
            let dir = tempdir().unwrap();
            let reg = Arc::new(CodecRegistry::with_defaults());
            let repo = Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap());
            let (renderer, shared) = RunePixelsRenderer::new();
            let mut ctrl = SessionController::new(
                AppConfig::default(),
                reg.clone(),
                Box::new(FsDirectoryNavigator::new()),
                repo.clone(),
                Arc::new(MockPlatformShell::new(false)),
                Box::new(FluentLocalizer::new(Some("en-US")).unwrap()),
                Box::new(renderer),
                None,
            );
            ctrl.state.mode = AppMode::Library;
            let lib = &mut ctrl.state.library;
            lib.current_folder = Some(dir.path().into());
            for i in 0..320 {
                let file_name = format!("photo{i}.png");
                lib.entries.push(LibraryEntry {
                    path: dir.path().join(&file_name),
                    file_name,
                    file_size: 0,
                    modified_epoch_nanos: 0,
                    format: rv_domain::ImageFormatKind::Png,
                    is_favorite: false,
                });
            }
            lib.reindex();
            let app = build_app(ctrl, shared, reg, repo);
            let mut rt = app.headless_runtime((1020., 620.), Env::new(true, 1.));
            rt.frame(0.);
            let rect = rt.presented("rv-lib-grid-scroll").unwrap().0;
            assert!(rt.state.thumb_requested.len() < 64);
            for _ in 0..10 {
                rt.wheel(rect[0] + 90., rect[1] + 40., -5000.);
                rt.frame(0.1);
            }
            for _ in 0..12 {
                rt.frame(0.1);
            }
            assert!(rt.state.visible.end > 256, "{:?}", rt.state.visible);
            assert!(rt.state.thumb_requested.len() < 64);
            assert!(
                rt.state
                    .thumb_requested
                    .iter()
                    .any(|p| p == &rt.state.controller.state.library.entries[319].path),
                "{:?}",
                rt.state.visible
            );
        }

        #[test]
        fn default_offer_fits_minimum_window_and_yields_to_other_bars() {
            use crate::offer::tests::{settle, Mock};
            for locale in ["en-US", "fr-FR", "de-DE", "es-ES"] {
                let dir = tempdir().unwrap();
                let codecs = Arc::new(CodecRegistry::with_defaults());
                let photo = dir.path().join("offer.png");
                write_png(&codecs, &photo, 64, 48, [120, 180, 240, 255]);
                let repo = Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap());
                let (renderer, frame) = RunePixelsRenderer::new();
                let ctrl = SessionController::new(
                    AppConfig::default(),
                    codecs.clone(),
                    Box::new(FsDirectoryNavigator::new()),
                    repo.clone(),
                    Arc::new(MockPlatformShell::new(false)),
                    Box::new(FluentLocalizer::new(Some(locale)).unwrap()),
                    Box::new(renderer),
                    None,
                );
                let mut rt = build_app(ctrl, frame, codecs, repo)
                    .headless_runtime((1020., 620.), Env::new(locale != "de-DE", 1.0));
                let api = Arc::new(Mock::default());
                rt.state.offers = Some(Offers::new(
                    api.clone(),
                    dir.path().join("data"),
                    Arc::new(|| {}),
                ));
                // Drop the file into an empty window that is already on screen.
                assert_eq!(rt.state.offer_format(), None);
                rt.frame(0.);
                assert!(rt.presented("rv-default-offer").is_none());
                rt.state
                    .controller
                    .dispatch(AppCommand::HandleDroppedFiles(vec![photo.clone()]));
                assert_eq!(rt.state.offer_format(), Some("png"));
                settle(rt.state.offers.as_mut().unwrap(), Some("png"));
                rt.invalidate();
                rt.frame(0.);
                rt.frame(0.5);
                for key in ["rv-default-offer", "offer-decline", "offer-accept"] {
                    let r = rt
                        .presented(key)
                        .unwrap_or_else(|| panic!("{locale} {key}"))
                        .0;
                    assert!(
                        r[0] >= 0. && r[1] >= 0. && r[0] + r[2] <= 1021. && r[1] + r[3] <= 621.,
                        "{locale} {key} {r:?}"
                    );
                    assert!(r[2] > 40. && r[3] > 20., "{locale} {key} {r:?}");
                }

                // Nothing else may compete with the offer, and it never covers the Library.
                let state = &mut rt.state.controller.state;
                state.confirming_delete = true;
                assert_eq!(rt.state.offer_format(), None);
                let state = &mut rt.state.controller.state;
                state.confirming_delete = false;
                state.is_fullscreen = true;
                assert_eq!(rt.state.offer_format(), None);
                let state = &mut rt.state.controller.state;
                state.is_fullscreen = false;
                state.mode = AppMode::Library;
                assert_eq!(rt.state.offer_format(), None);
                let state = &mut rt.state.controller.state;
                state.mode = AppMode::Viewer;
                state.last_notice = Some(rv_app::StatusNotice {
                    is_error: false,
                    message_key: "notice-associations-registered".into(),
                    detail: None,
                });
                rt.invalidate();
                rt.frame(1.);
                rt.frame(1.5);
                assert!(rt.presented("rv-notice").is_some());
                assert!(rt.presented("rv-default-offer").is_none());
                let state = &mut rt.state.controller.state;
                state.last_notice = None;
                let path = state.active_path.take();
                assert_eq!(rt.state.offer_format(), None);
                rt.state.controller.state.active_path = path;
                rt.invalidate();
                rt.frame(2.);
                rt.frame(2.5);

                // The offer stays after opening the dialog because the default is unchanged.
                api.take();
                rt.click("offer-accept");
                settle(rt.state.offers.as_mut().unwrap(), Some("png"));
                rt.frame(3.);
                assert!(api.take().contains(&"choose RocketViewer.png".to_string()));
                assert!(rt.presented("rv-default-offer").is_some());
                rt.click("offer-decline");
                rt.frame(3.5);
                rt.frame(4.);
                assert!(rt.presented("rv-default-offer").is_none());

                rt.click("btn-settings");
                rt.frame(4.5);
                rt.frame(5.);
                // The smallest window shows the associations after scrolling down.
                let dialog = rt.presented("settings-dialog").unwrap().0;
                rt.wheel(
                    dialog[0] + dialog[2] / 2.,
                    dialog[1] + dialog[3] / 2.,
                    -400.,
                );
                rt.frame(0.1);
                rt.frame(1.);
                rt.click("btn-settings-associations");
                settle(rt.state.offers.as_mut().unwrap(), None);
                assert!(api.take().contains(&"settings".to_string()));
            }
        }

        #[test]
        fn headless_studio_layout_fits_min_size_across_locales_and_reacts_to_os_accent() {
            let dir = tempdir().unwrap();
            let codecs = Arc::new(CodecRegistry::with_defaults());
            let p1 = dir.path().join(format!("{}.png", "long name ".repeat(12)));
            write_png(&codecs, &p1, 64, 48, [120, 180, 240, 255]);

            for locale in ["en-US", "fr-FR", "de-DE"] {
                let repo = Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap());
                let shell = Arc::new(MockPlatformShell::new(true));
                let localizer = Box::new(FluentLocalizer::new(Some(locale)).unwrap());
                let (renderer, shared_frame) = RunePixelsRenderer::new();

                let mut ctrl = SessionController::new(
                    AppConfig::default(),
                    Arc::clone(&codecs),
                    Box::new(FsDirectoryNavigator::new()),
                    Arc::clone(&repo) as Arc<dyn FavoritesRepository>,
                    shell as Arc<dyn PlatformShell>,
                    localizer,
                    Box::new(renderer),
                    None,
                );
                ctrl.dispatch(AppCommand::OpenPath(p1.clone()));

                let app = build_app(
                    ctrl,
                    shared_frame,
                    Arc::clone(&codecs),
                    repo as Arc<dyn ThumbnailCache>,
                );
                let mut rt = app.headless_runtime((1020.0, 620.0), Env::new(true, 1.0));
                rt.frame(0.0);

                // Integrated titlebar & Studio Split layout mounted cleanly at minimum size
                let titlebar = rt
                    .presented("rv-titlebar")
                    .expect("rv-titlebar should be mounted")
                    .0;
                assert!((titlebar[3] - 40.0).abs() <= 1.0);
                // The long file name gives way, not the version: one line, about six digits wide.
                let version = rt.presented("titlebar-version").unwrap().0;
                assert!(version[2] > 28. && version[3] < 24., "{version:?}");
                assert!(version[0] + version[2] < 250., "{version:?}");

                let mode_pill = rt.presented("rv-mode-pill").unwrap().0;
                let center = rt.presented("rv-toolbar-center").unwrap().0;
                let right = rt.presented("rv-toolbar-right").unwrap().0;
                assert!(
                    mode_pill[0] + mode_pill[2] <= center[0] + 0.5,
                    "locale {locale}: mode pill overlaps center cluster: {mode_pill:?} vs {center:?}"
                );
                assert!(
                    center[0] + center[2] <= right[0] + 0.5,
                    "locale {locale}: center cluster overlaps right cluster: {center:?} vs {right:?}"
                );
                assert!(
                    right[0] + right[2] <= 1020.5,
                    "locale {locale}: right cluster clips min width: {right:?}"
                );

                // Larger icon hit targets verified on toolbar (>= 40 pt) and Edit Rail (>= 42 pt)
                let save_btn = rt.presented("btn-save-as").unwrap().0;
                assert!(save_btn[2] >= 39.5 && save_btn[3] >= 39.5);

                let rail = rt
                    .presented("rv-edit-rail")
                    .expect("rv-edit-rail should be mounted in Viewer mode")
                    .0;
                for key in [
                    "btn-rot-l",
                    "btn-rot-r",
                    "btn-flip-h",
                    "btn-flip-v",
                    "btn-crop",
                    "btn-resize",
                    "btn-undo",
                    "btn-redo",
                    "btn-reset",
                ] {
                    let r = rt
                        .presented(key)
                        .unwrap_or_else(|| panic!("missing rail button {key} in {locale}"))
                        .0;
                    assert!(r[2] >= 41.5 && r[3] >= 41.5, "{key} too small: {r:?}");
                    assert!(
                        r[1] >= rail[1] - 0.5 && r[1] + r[3] <= rail[1] + rail[3] + 0.5,
                        "locale {locale}: {key} ({r:?}) clipped outside rv-edit-rail ({rail:?})"
                    );
                }

                // Simultaneous Inspector + Resize bar at 1020×620 must not clip or overlap Edit Rail
                rt.click("btn-inspector");
                rt.click("btn-resize");
                rt.frame(0.1);
                assert!(rt.presented("rv-inspector").is_some());
                let resize_bar = rt
                    .presented("rv-resize-bar")
                    .expect("rv-resize-bar should mount")
                    .0;
                assert!(
                    resize_bar[0] >= rail[0] + rail[2] - 0.5
                        && resize_bar[0] + resize_bar[2] <= 1020.5,
                    "locale {locale}: rv-resize-bar ({resize_bar:?}) overflows min width beside rail ({rail:?})"
                );
                rt.click("rs-close");
                rt.frame(0.15);

                // Switching to Library unmounts Edit Rail; returning to Viewer remounts it
                rt.click("btn-mode-library");
                rt.frame(0.2);
                rt.frame(1.0);
                assert!(rt.presented("rv-library").is_some());
                assert!(rt.presented("rv-edit-rail").is_none());

                rt.click("btn-mode-viewer");
                rt.frame(1.1);
                rt.frame(1.6);
                assert!(rt.presented("rv-edit-rail").is_some());

                // Fullscreen hides integrated titlebar immediately; poll auto-hide hides remaining chrome
                rt.click("btn-fullscreen");
                // Rune takes elapsed seconds per frame, not absolute timestamps.
                rt.frame(0.1);
                rt.frame(0.5);
                assert!(rt.presented("rv-titlebar").is_none());
                assert!(rt.presented("rv-toolbar").is_some());
                for _ in 0..7 {
                    rt.frame(0.25);
                }
                assert!(rt.presented("rv-toolbar").is_some());
                rt.frame(0.25);
                assert!(rt.presented("rv-toolbar").is_none());
                assert!(rt.presented("rv-edit-rail").is_none());
                assert!(rt.presented("rv-status-bar").is_none());
                rt.key(KeyEvent {
                    key: Key::Escape,
                    mods: Mods::NONE,
                });
                rt.frame(0.1);
                assert!(rt.presented("rv-titlebar").is_some());

                // Live OS accent color changes re-render cleanly across Dark and Light themes
                let violet = Color::srgb(0xAC8CFF);
                let amber = Color::srgb(0xFFB900);
                rt.set_system_accent(rune::SystemAccent::new(amber, violet));
                rt.frame(0.1);
                assert!(rt.presented("rv-toolbar").is_some());

                rt.state
                    .controller
                    .dispatch(AppCommand::SetTheme(ThemeMode::Light));
                rt.set_system_accent(rune::SystemAccent::new(
                    Color::srgb(0x0078D4),
                    Color::srgb(0x60CDFF),
                ));
                rt.frame(0.1);
                assert!(rt.presented("rv-toolbar").is_some());
            }
        }

        #[test]
        fn studio_icons_rasterize_cleanly_in_rune_including_multicolor_brand_mark() {
            let dir = tempdir().unwrap();
            let codecs = Arc::new(CodecRegistry::with_defaults());
            let photo = dir.path().join("sample.png");
            write_png(&codecs, &photo, 64, 48, [80, 120, 180, 255]);
            let mut rt = open_window(AppConfig::default(), codecs, &photo);

            // Verify ColorAndCurrent BRAND_MARK paints currentColor hull + cyan porthole + warm flame.
            let brand = rt
                .capture_el_pixels(
                    icon(&icons::BRAND_MARK, 48.0).color(Color::WHITE),
                    (48.0, 48.0),
                    1.0,
                )
                .expect("BRAND_MARK should rasterize via rune-svg");
            let (_, _, rgba) = brand.to_rgba().expect("BRAND_MARK RGBA pixels");
            let mut has_cyan = false;
            let mut has_flame = false;
            let mut has_hull = false;
            for px in rgba.as_chunks::<4>().0 {
                if px[3] < 200 {
                    continue;
                }
                if px[2] > 190 && px[1] > 140 && px[0] < 110 {
                    has_cyan = true;
                }
                if px[0] > 190 && px[2] < 70 {
                    has_flame = true;
                }
                if px[0] > 210 && px[1] > 210 && px[2] > 210 {
                    has_hull = true;
                }
            }
            assert!(
                has_cyan && has_flame && has_hull,
                "BRAND_MARK should paint cyan porthole ({has_cyan}), warm flame ({has_flame}), and currentColor hull ({has_hull})"
            );

            // Verify every updated monochrome icon rasterizes non-empty pixels in Rune.
            let updated: [&Icon; 15] = [
                &icons::SETTINGS,
                &icons::RESET,
                &icons::LOCK_SCREEN,
                &icons::WALLPAPER,
                &icons::CLIPBOARD,
                &icons::RESIZE,
                &icons::FLIP_H,
                &icons::FLIP_V,
                &icons::ROTATE_CCW,
                &icons::ROTATE_CW,
                &icons::SAVE,
                &icons::FOLDER_OPEN,
                &icons::CHECKERBOARD,
                &icons::SIDEBAR,
                &icons::SUN,
            ];
            for glyph in updated {
                let px = rt
                    .capture_el_pixels(icon(glyph, 24.0).color(Color::WHITE), (24.0, 24.0), 1.0)
                    .unwrap_or_else(|e| panic!("icon {} failed to rasterize: {e}", glyph.name));
                let (_, _, bytes) = px.to_rgba().expect("icon RGBA pixels");
                let lit = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[3] > 32)
                    .count();
                assert!(
                    lit > 16,
                    "icon {} rendered too few lit pixels ({lit})",
                    glyph.name
                );
            }

            // Verify semantic tinted toolbar/rail states (favorite gold, enabled reset, settings dialog)
            // render end-to-end in both Dark and Light themes.
            rt.click("btn-fav");
            rt.click("btn-rot-r");
            rt.frame(0.1);
            assert!(rt.state.controller.state.is_favorite);
            assert!(rt.state.controller.state.edit_stack.is_dirty());
            let dark_snap = rt
                .capture_subtree_pixels("rv-root")
                .expect("dark root capture should succeed");
            assert!(dark_snap.size().0 > 0 && dark_snap.size().1 > 0);

            rt.state
                .controller
                .dispatch(AppCommand::SetTheme(ThemeMode::Light));
            rt.click("btn-settings");
            rt.frame(0.15);
            let light_snap = rt
                .capture_subtree_pixels("rv-root")
                .expect("light root capture should succeed");
            assert!(light_snap.size().0 > 0 && light_snap.size().1 > 0);
        }
    }
}

#[cfg(not(feature = "rune-ui"))]
pub fn print_rune_enable_hint() {
    println!(
        "Note: Built without the `rune-ui` feature. To launch the native Rune GPU window, run:"
    );
    println!("  cargo run -p rv-ui-rune --features rune-ui -- <path-to-image>");
}
