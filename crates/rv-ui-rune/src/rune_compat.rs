//! Isolation boundary (`rune_compat`) confining all `anomalyco/rune` API calls to one file.
//! Pinned and verified compiling cleanly against `anomalyco/rune` `#df5f7f73`.

#[cfg(feature = "rune-ui")]
pub mod native {
    use crate::icons;
    use rune::{
        col, el, icon, row, spacer, text, App, AppSpec, CloseResponse, Color, Cx, Drag, El, Icon,
        ImageFilter, Key, KeyEvent, Phase, Pixels, ScrollSpec, Shadow, Tx, Waker, WheelEvent,
    };
    use rune_kit::{
        root as kit_root, Button, ButtonVariant, ControlSize, Dialog, IconButton,
        IconButtonVariant, Kit, SegmentedControl, Switch,
    };
    use rv_app::{AppCommand, LibraryEntry, LibraryState, SessionController};
    use rv_codecs::{bake_edits, CodecRegistry};
    use rv_domain::{
        AppMode, BackdropMode, ColorSpaceKind, CropAspectPreset, DecodedImage, DomainResult,
        EditOp, LibrarySortBy, MediaContent, MediaMetadata, NormalizedRect, ThemeMode,
        ThumbnailCache, UnsavedDecision, ViewportRenderer, WallpaperStyle,
    };
    use rv_i18n::ALL_LOCALES;
    use rv_platform::DirectoryWatcher;
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread::JoinHandle;
    use std::time::Duration;

    const MAX_CACHED_THUMB_PIXELS: usize = 512;
    const MAX_QUEUED_THUMBS: usize = 256;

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
        rgba: Vec<u8>,
    }

    struct ThumbnailWorker {
        generation: Arc<AtomicU64>,
        job_tx: Option<Sender<ThumbJob>>,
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
            let (job_tx, job_rx) = mpsc::channel::<ThumbJob>();
            let (result_tx, result_rx) = mpsc::channel::<ThumbReady>();

            let handle = std::thread::Builder::new()
                .name("rv-thumb-worker".into())
                .spawn(move || {
                    while let Ok(job) = job_rx.recv() {
                        if gen_worker.load(Ordering::Acquire) != job.generation {
                            continue;
                        }
                        let Ok(cached) = LibraryState::load_or_build_thumbnail(
                            &job.entry,
                            job.max_side,
                            codecs.as_ref(),
                            cache.as_ref(),
                        ) else {
                            continue;
                        };
                        if gen_worker.load(Ordering::Acquire) != job.generation {
                            continue;
                        }
                        let Ok(decoded) = codecs
                            .decode_bytes(std::path::Path::new("thumb.png"), &cached.png_bytes)
                        else {
                            continue;
                        };
                        let Some(primary) = decoded.primary_image() else {
                            continue;
                        };
                        if gen_worker.load(Ordering::Acquire) != job.generation {
                            continue;
                        }
                        if result_tx
                            .send(ThumbReady {
                                generation: job.generation,
                                path: job.entry.path,
                                width: primary.width,
                                height: primary.height,
                                rgba: primary.rgba,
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

        fn enqueue(&self, job: ThumbJob) {
            if let Some(tx) = &self.job_tx {
                let _ = tx.send(job);
            }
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

    pub struct RuneShellState {
        pub controller: SessionController,
        shared_frame: SharedFrameHandle,
        display_pixels: Pixels,
        checker_pixels: Pixels,
        synced_frame_rev: u64,
        synced_edit_ops: Vec<EditOp>,
        pub display_dims: (u32, u32),
        waker_slot: Arc<OnceLock<Waker>>,
        watcher: Option<DirectoryWatcher>,
        watched_dir: Option<PathBuf>,
        thumb_worker: ThumbnailWorker,
        thumb_pixels: HashMap<PathBuf, Pixels>,
        thumb_requested: HashSet<PathBuf>,
        last_library_folder: Option<PathBuf>,
        last_title: String,
        last_fullscreen: bool,
        last_poll_secs: Option<f64>,
        drag_last_delta: [f32; 2],
        drag_start_pan: (f32, f32),
        pub is_settings_open: bool,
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
            let mut state = Self {
                controller,
                shared_frame,
                display_pixels: Pixels::new(),
                checker_pixels: build_checkerboard_pixels(),
                synced_frame_rev: 0,
                synced_edit_ops: Vec::new(),
                display_dims: (0, 0),
                waker_slot,
                watcher: None,
                watched_dir: None,
                thumb_worker,
                thumb_pixels: HashMap::new(),
                thumb_requested: HashSet::new(),
                last_library_folder: None,
                last_title,
                last_fullscreen,
                last_poll_secs: None,
                drag_last_delta: [0.0, 0.0],
                drag_start_pan: (0.0, 0.0),
                is_settings_open: false,
            };
            state.sync_pixels();
            state
        }

        fn sync_pixels(&mut self) -> bool {
            let rev = self
                .shared_frame
                .lock()
                .map_or(self.synced_frame_rev, |g| g.rev);
            let current_ops = self.controller.state.edit_stack.ops();
            if rev == self.synced_frame_rev && current_ops == self.synced_edit_ops.as_slice() {
                return false;
            }
            let latest = self
                .shared_frame
                .lock()
                .ok()
                .and_then(|g| g.latest_image.clone());
            match latest {
                Some(base) => {
                    let target = if self.controller.state.edit_stack.is_dirty() {
                        bake_edits(&base, &self.controller.state.edit_stack).unwrap_or(base)
                    } else {
                        base
                    };
                    self.display_dims = (target.width, target.height);
                    self.display_pixels
                        .set(target.width, target.height, target.rgba);
                }
                None => {
                    self.display_dims = (0, 0);
                    self.display_pixels.set(0, 0, Vec::new());
                }
            }
            self.synced_frame_rev = rev;
            self.synced_edit_ops = self.controller.state.edit_stack.ops().to_vec();
            true
        }

        fn sync_watcher(&mut self) {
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
            if self.controller.state.mode != AppMode::Library {
                return;
            }
            let current_folder = self.controller.state.library.current_folder.clone();
            if current_folder != self.last_library_folder {
                self.last_library_folder = current_folder;
                self.thumb_pixels.clear();
                self.thumb_requested.clear();
                let _ = self.thumb_worker.next_generation();
            }
            let gen = self.thumb_worker.current_generation();
            let max_side = self.controller.state.library.thumb_max_side;
            let entries: Vec<LibraryEntry> = self
                .controller
                .state
                .library
                .filtered_entries()
                .into_iter()
                .take(MAX_QUEUED_THUMBS)
                .cloned()
                .collect();
            for entry in entries {
                if self.thumb_pixels.contains_key(&entry.path)
                    || !self.thumb_requested.insert(entry.path.clone())
                {
                    continue;
                }
                self.thumb_worker.enqueue(ThumbJob {
                    generation: gen,
                    entry,
                    max_side,
                });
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
            if self.controller.state.should_exit {
                tx.close_window();
            }
            if let Some(delay) = self.next_timer_delay() {
                tx.wake_after(delay);
            }
        }

        fn next_timer_delay(&self) -> Option<Duration> {
            let st = &self.controller.state;
            let mut min_ms: Option<u64> = None;

            if st.animation_playing {
                if let Some(MediaContent::Animated { frames, .. }) = st.active_media.as_deref() {
                    if frames.len() > 1 {
                        let idx = st.animation_frame_index % frames.len();
                        let delay = frames[idx].delay_ms.max(16);
                        let rem = delay.saturating_sub(st.animation_accum_ms).clamp(16, 500);
                        min_ms = Some(min_ms.map_or(rem as u64, |m| m.min(rem as u64)));
                    }
                }
            }

            if let Some(vid) = &st.video_transport {
                if vid.playing {
                    let frame_ms = vid.frame_duration_ms().clamp(33, 200);
                    min_ms = Some(min_ms.map_or(frame_ms, |m| m.min(frame_ms)));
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

        fn dispatch_cmd(&mut self, cmd: AppCommand, tx: &mut Tx) {
            self.controller.dispatch(cmd);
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

    fn setup(s: &mut RuneShellState, waker: Waker) {
        let _ = s.waker_slot.set(waker);
        s.sync_pixels();
        s.sync_watcher();
        s.sync_library_thumbnails();
    }

    fn poll(s: &mut RuneShellState, now_secs: f64, tx: &mut Tx) -> bool {
        let mut changed = false;

        s.controller.poll_background();

        if let Some(watcher) = &s.watcher {
            let events = watcher.drain_events();
            if !events.is_empty() {
                for ev in events {
                    s.controller.apply_fs_event(ev);
                }
                changed = true;
            }
        }

        let ready_thumbs = s.thumb_worker.drain_ready();
        if !ready_thumbs.is_empty() {
            for item in ready_thumbs {
                if s.thumb_pixels.len() >= MAX_CACHED_THUMB_PIXELS {
                    if let Some(oldest_key) = s.thumb_pixels.keys().next().cloned() {
                        s.thumb_pixels.remove(&oldest_key);
                    }
                }
                s.thumb_pixels.insert(
                    item.path,
                    Pixels::from_rgba(item.width, item.height, item.rgba),
                );
            }
            changed = true;
        }

        let elapsed_ms = match s.last_poll_secs {
            Some(prev) if now_secs >= prev => {
                (((now_secs - prev) * 1000.0).round() as u32).min(250)
            }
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

            if s.controller
                .state
                .video_transport
                .as_ref()
                .is_some_and(|v| v.playing)
            {
                let prev_pos = s
                    .controller
                    .state
                    .video_transport
                    .as_ref()
                    .map_or(0, |v| v.position_ms);
                s.controller.dispatch(AppCommand::TickVideo { elapsed_ms });
                let next_pos = s
                    .controller
                    .state
                    .video_transport
                    .as_ref()
                    .map_or(0, |v| v.position_ms);
                if next_pos != prev_pos {
                    changed = true;
                }
            }

            if s.controller.state.is_fullscreen && s.controller.state.chrome_visible {
                let was_visible = s.controller.state.chrome_visible;
                s.controller
                    .dispatch(AppCommand::TickChromeAutoHide { elapsed_ms });
                if s.controller.state.chrome_visible != was_visible {
                    changed = true;
                }
            }
        }

        if s.sync_pixels() {
            changed = true;
        }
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
                            viewport_w: 1200.0,
                            viewport_h: 720.0,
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
                            viewport_w: 1200.0,
                            viewport_h: 720.0,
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

    pub fn build_app(
        controller: SessionController,
        shared_frame: SharedFrameHandle,
        codecs: Arc<CodecRegistry>,
        thumb_cache: Arc<dyn ThumbnailCache>,
    ) -> App<RuneShellState> {
        let initial_title = controller.state.window_title();
        let state = RuneShellState::new(controller, shared_frame, codecs, thumb_cache);
        let mut spec = AppSpec::without_init(initial_title, (1360.0, 840.0), view);
        spec.min_size = Some((760.0, 500.0));
        spec.setup = Some(setup);
        spec.poll = Some(poll);
        spec.on_key = Some(handle_key);
        spec.with_state(state)
            .args(std::iter::empty::<String>())
            .on_close_request(handle_close_request)
    }

    pub fn launch_rune_window(
        controller: SessionController,
        shared_frame: SharedFrameHandle,
        codecs: Arc<CodecRegistry>,
        thumb_cache: Arc<dyn ThumbnailCache>,
    ) {
        build_app(controller, shared_frame, codecs, thumb_cache).run();
    }

    fn apply_shadows(mut element: El, shadows: &[Shadow]) -> El {
        for &s in shadows {
            element = element.box_shadow(s);
        }
        element
    }

    fn toolbar_divider(k: &Kit) -> El {
        el().w(1.0).h(18.0).mx(4.0).fill(k.c.border_muted)
    }

    #[allow(clippy::too_many_arguments)]
    fn tool_icon_btn(
        k: &Kit,
        key: &'static str,
        glyph: &'static Icon,
        tooltip: String,
        shortcut: Option<&'static str>,
        variant: IconButtonVariant,
        pressed: bool,
        disabled: bool,
        cmd: AppCommand,
    ) -> El {
        let mut btn = IconButton::new(glyph)
            .control_size(ControlSize::Regular)
            .variant(variant)
            .help(tooltip)
            .disabled(disabled)
            .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                s.dispatch_cmd(cmd.clone(), tx);
            });
        if pressed {
            btn = btn.pressed(true);
        }
        if let Some(sc) = shortcut {
            btn = btn.shortcut(sc);
        }
        btn.build(k).key(key).keyboard_focus_only()
    }

    fn pill_btn(
        k: &Kit,
        key: &'static str,
        label: String,
        variant: ButtonVariant,
        pressed: bool,
        disabled: bool,
        cmd: AppCommand,
    ) -> El {
        let mut btn = Button::new(label)
            .control_size(ControlSize::Small)
            .variant(variant)
            .disabled(disabled)
            .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                s.dispatch_cmd(cmd.clone(), tx);
            });
        if pressed {
            btn = btn.pressed(true);
        }
        btn.build(k).key(key).keyboard_focus_only()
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

    fn compute_viewport_image_rect(
        state: &RuneShellState,
        vp_w: f32,
        vp_h: f32,
        dpi_scale: f32,
    ) -> Option<(f32, f32, f32, f32, bool)> {
        let (eff_w, eff_h) = if state.display_dims.0 > 0 && state.display_dims.1 > 0 {
            state.display_dims
        } else {
            let meta = state.controller.state.active_media.as_ref()?.metadata()?;
            state
                .controller
                .state
                .edit_stack
                .effective_dimensions(meta.width, meta.height)
        };
        let safe_dpi = dpi_scale.max(0.25);
        let zoom = &state.controller.state.zoom;
        let scale = zoom.effective_scale(eff_w, eff_h, vp_w, vp_h, safe_dpi);
        let draw_w = ((eff_w as f32 * scale) / safe_dpi).max(1.0);
        let draw_h = ((eff_h as f32 * scale) / safe_dpi).max(1.0);
        let left = (vp_w - draw_w) * 0.5 + zoom.pan_x * vp_w;
        let top = (vp_h - draw_h) * 0.5 + zoom.pan_y * vp_h;
        let nearest = zoom.use_nearest_neighbor(eff_w, eff_h, vp_w, vp_h, safe_dpi);
        Some((left, top, draw_w, draw_h, nearest))
    }

    fn view(state: &RuneShellState, cx: &mut Cx<RuneShellState>) -> El {
        cx.keyboard_focus_only();

        let ctrl = &state.controller;
        let is_dark = ctrl.state.config.theme.resolve_is_dark(cx.system_dark());
        let k = Kit::neutral(is_dark);
        let loc = ctrl.localizer();
        let show_chrome = !ctrl.state.is_fullscreen || ctrl.state.chrome_visible;
        let dpi_scale = cx.env().scale.max(0.25);
        let vp_size = cx.layout_size("rv-viewport").unwrap_or([1200.0, 720.0]);

        let mut root = col()
            .key("rv-root")
            .w_full()
            .h_full()
            .fill(k.c.bg_deep)
            .on_drop_files(|s: &mut RuneShellState, paths: &[PathBuf], tx: &mut Tx| {
                s.dispatch_cmd(AppCommand::HandleDroppedFiles(paths.to_vec()), tx);
            });

        if show_chrome {
            root = root.child(build_top_toolbar(state, &k, vp_size, dpi_scale));
        }

        if let Some(notice) = &ctrl.state.last_notice {
            root = root.child(build_notice_banner(&k, loc, notice));
        }

        if ctrl.state.guard.is_prompt_open() {
            root = root.child(build_unsaved_guard_bar(state, &k));
        }

        if ctrl.state.is_crop_mode {
            root = root.child(build_crop_bar(state, &k));
        }

        if ctrl.state.is_resize_dialog_open {
            root = root.child(build_resize_bar(state, &k));
        }

        let body = match ctrl.state.mode {
            AppMode::Viewer => build_viewer_body(state, &k, vp_size, dpi_scale),
            AppMode::Library => build_library_body(state, &k),
        };
        root = root.child(body);

        if ctrl.state.mode == AppMode::Viewer && ctrl.state.video_transport.is_some() {
            root = root.child(build_video_transport_bar(state, &k));
        }

        if show_chrome {
            root = root.child(build_status_bar(state, &k));
        }

        let mut overlays = Vec::new();
        build_settings_dialog(state, &k, &mut overlays);
        kit_root(root, overlays)
    }

    fn build_top_toolbar(state: &RuneShellState, k: &Kit, vp_size: [f32; 2], dpi_scale: f32) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let has_media = ctrl.state.active_media.is_some();
        let is_editable = matches!(
            ctrl.state.active_media.as_deref(),
            Some(MediaContent::Still(_) | MediaContent::Animated { .. })
        );
        let is_dirty = ctrl.state.edit_stack.is_dirty();

        let mode_pill = row()
            .p_container(k)
            .gap(2.0)
            .child(
                Button::new(loc.translate("mode-viewer", &[]))
                    .icon(&icons::IMAGE)
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Ghost)
                    .pressed(ctrl.state.mode == AppMode::Viewer)
                    .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                        s.dispatch_cmd(AppCommand::SwitchMode(AppMode::Viewer), tx);
                    })
                    .build(k)
                    .key("btn-mode-viewer")
                    .keyboard_focus_only(),
            )
            .child(
                Button::new(loc.translate("mode-library", &[]))
                    .icon(&icons::GRID)
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Ghost)
                    .pressed(ctrl.state.mode == AppMode::Library)
                    .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                        s.dispatch_cmd(AppCommand::SwitchMode(AppMode::Library), tx);
                    })
                    .build(k)
                    .key("btn-mode-library")
                    .keyboard_focus_only(),
            );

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

        // Left: Mode | File & Clipboard | Organize, OS & Delete
        let left_cluster = row()
            .items_center()
            .gap(2.0)
            .child(mode_pill)
            .child(toolbar_divider(k))
            .child(tool_icon_btn(
                k,
                "btn-save-as",
                &icons::SAVE,
                loc.translate("action-save-as", &[]),
                Some("cmd+s"),
                IconButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::RequestSaveAs,
            ))
            .child(tool_icon_btn(
                k,
                "btn-copy",
                &icons::COPY,
                loc.translate("action-copy", &[]),
                Some("cmd+c"),
                IconButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::CopyToClipboard,
            ))
            .child(tool_icon_btn(
                k,
                "btn-paste",
                &icons::CLIPBOARD,
                loc.translate("action-paste", &[]),
                Some("cmd+v"),
                IconButtonVariant::Ghost,
                false,
                false,
                AppCommand::PasteFromClipboard,
            ))
            .child(toolbar_divider(k))
            .child(tool_icon_btn(
                k,
                "btn-fav",
                fav_icon,
                fav_tip,
                None,
                IconButtonVariant::Ghost,
                ctrl.state.is_favorite,
                !has_media,
                AppCommand::ToggleFavorite,
            ))
            .child(tool_icon_btn(
                k,
                "btn-reveal",
                &icons::FOLDER_OPEN,
                loc.translate("action-reveal", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::RevealInFileManager,
            ))
            .child(tool_icon_btn(
                k,
                "btn-open-with",
                &icons::EXTERNAL_LINK,
                loc.translate("action-open-with", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::OpenWith,
            ))
            .child(tool_icon_btn(
                k,
                "btn-wall",
                &icons::WALLPAPER,
                loc.translate("action-set-wallpaper", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::SetWallpaper(WallpaperStyle::Fill),
            ))
            .child(tool_icon_btn(
                k,
                "btn-lock",
                &icons::LOCK_SCREEN,
                loc.translate("action-set-lockscreen", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::SetLockScreen,
            ))
            .child(tool_icon_btn(
                k,
                "btn-delete",
                &icons::TRASH,
                loc.translate("action-delete", &[]),
                Some("Delete"),
                IconButtonVariant::GhostDanger,
                false,
                !has_media,
                AppCommand::RequestDeleteCurrent,
            ));

        // Center: Transform & Edit | History
        let center_cluster = row()
            .items_center()
            .gap(2.0)
            .child(tool_icon_btn(
                k,
                "btn-rot-l",
                &icons::ROTATE_CCW,
                loc.translate("action-rotate-left", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                !is_editable,
                AppCommand::RotateLeft,
            ))
            .child(tool_icon_btn(
                k,
                "btn-rot-r",
                &icons::ROTATE_CW,
                loc.translate("action-rotate-right", &[]),
                Some("R"),
                IconButtonVariant::Ghost,
                false,
                !is_editable,
                AppCommand::RotateRight,
            ))
            .child(tool_icon_btn(
                k,
                "btn-flip-h",
                &icons::FLIP_H,
                loc.translate("action-flip-horizontal", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                !is_editable,
                AppCommand::FlipHorizontal,
            ))
            .child(tool_icon_btn(
                k,
                "btn-flip-v",
                &icons::FLIP_V,
                loc.translate("action-flip-vertical", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                !is_editable,
                AppCommand::FlipVertical,
            ))
            .child(tool_icon_btn(
                k,
                "btn-crop",
                &icons::CROP,
                loc.translate("action-crop", &[]),
                None,
                IconButtonVariant::Ghost,
                ctrl.state.is_crop_mode,
                !is_editable,
                AppCommand::ToggleCropMode,
            ))
            .child(tool_icon_btn(
                k,
                "btn-resize",
                &icons::RESIZE,
                loc.translate("action-resize", &[]),
                None,
                IconButtonVariant::Ghost,
                ctrl.state.is_resize_dialog_open,
                !is_editable,
                AppCommand::ToggleResizeDialog,
            ))
            .child(toolbar_divider(k))
            .child(tool_icon_btn(
                k,
                "btn-undo",
                &icons::UNDO,
                loc.translate("action-undo", &[]),
                Some("cmd+z"),
                IconButtonVariant::Ghost,
                false,
                !ctrl.state.edit_stack.can_undo(),
                AppCommand::Undo,
            ))
            .child(tool_icon_btn(
                k,
                "btn-redo",
                &icons::REDO,
                loc.translate("action-redo", &[]),
                Some("cmd+y"),
                IconButtonVariant::Ghost,
                false,
                !ctrl.state.edit_stack.can_redo(),
                AppCommand::Redo,
            ))
            .child(tool_icon_btn(
                k,
                "btn-reset",
                &icons::RESET,
                loc.translate("action-reset-edits", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                !is_dirty,
                AppCommand::ResetEdits,
            ));

        let fs_icon = if ctrl.state.is_fullscreen {
            &icons::MINIMIZE
        } else {
            &icons::MAXIMIZE
        };

        // Right: Zoom | View & Settings
        let right_cluster = row()
            .items_center()
            .gap(2.0)
            .child(tool_icon_btn(
                k,
                "btn-zoom-out",
                &icons::ZOOM_OUT,
                loc.translate("action-zoom-out", &[]),
                Some("-"),
                IconButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::ZoomAt {
                    factor: 0.8,
                    cursor_nx: 0.5,
                    cursor_ny: 0.5,
                    viewport_w: vp_size[0],
                    viewport_h: vp_size[1],
                    dpi_scale,
                },
            ))
            .child(pill_btn(
                k,
                "btn-zoom",
                ctrl.format_zoom_label(),
                ButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::ToggleZoomFitOrActual,
            ))
            .child(tool_icon_btn(
                k,
                "btn-zoom-in",
                &icons::ZOOM_IN,
                loc.translate("action-zoom-in", &[]),
                Some("+"),
                IconButtonVariant::Ghost,
                false,
                !has_media,
                AppCommand::ZoomAt {
                    factor: 1.25,
                    cursor_nx: 0.5,
                    cursor_ny: 0.5,
                    viewport_w: vp_size[0],
                    viewport_h: vp_size[1],
                    dpi_scale,
                },
            ))
            .child(toolbar_divider(k))
            .child(tool_icon_btn(
                k,
                "btn-inspector",
                &icons::SIDEBAR,
                loc.translate("action-inspector", &[]),
                Some("I"),
                IconButtonVariant::Ghost,
                ctrl.state.is_inspector_open,
                false,
                AppCommand::ToggleInspector,
            ))
            .child(tool_icon_btn(
                k,
                "btn-fullscreen",
                fs_icon,
                loc.translate("action-fullscreen", &[]),
                Some("F11"),
                IconButtonVariant::Ghost,
                ctrl.state.is_fullscreen,
                false,
                AppCommand::ToggleFullscreen,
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
            .h(44.0)
            .px(10.0)
            .gap(8.0)
            .items_center()
            .justify_between()
            .fill(k.c.layer_01)
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
            .child(left_cluster)
            .child(center_cluster)
            .child(right_cluster)
    }

    fn settings_section(k: &Kit, title: String, rows: Vec<El>) -> El {
        let mut card = col()
            .w_full()
            .radius(k.radius.md)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_muted);
        for (i, item) in rows.into_iter().enumerate() {
            if i > 0 {
                card = card.child(el().w_full().h(1.0).fill(k.c.border_muted));
            }
            card = card.child(item);
        }
        col()
            .w_full()
            .gap(6.0)
            .child(text(title).font(k.ty.small_medium).color(k.c.text_muted))
            .child(card)
    }

    fn settings_row(
        k: &Kit,
        leading_icon: Option<&'static Icon>,
        label: String,
        control: El,
    ) -> El {
        let mut label_cluster = row().items_center().gap(6.0).min_w(0.0).shrink();
        if let Some(glyph) = leading_icon {
            label_cluster = label_cluster.child(icon(glyph, 14.0).color(k.c.text_muted));
        }
        label_cluster = label_cluster.child(text(label).font(k.ty.ui).color(k.c.text_base));

        row()
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(12.0)
            .items_center()
            .justify_between()
            .child(label_cluster)
            .child(control)
    }

    fn build_settings_dialog(state: &RuneShellState, k: &Kit, overlays: &mut Vec<El>) {
        const JPEG_QUALITY_PRESETS: [u8; 4] = [80, 90, 92, 96];
        const LOCALE_LABELS: [&str; 4] = ["English", "Deutsch", "Français", "Español"];

        let ctrl = &state.controller;
        let loc = ctrl.localizer();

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
        let theme_control = SegmentedControl::new(&theme_labels, Some(theme_idx))
            .key("settings-theme")
            .icon(0, &icons::MONITOR)
            .icon(1, &icons::SUN)
            .icon(2, &icons::MOON)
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

        let wrap_label = loc.translate("settings-wrap-navigation", &[]);
        let wrap_control = Switch::new(ctrl.state.config.wrap_navigation)
            .key("settings-wrap")
            .label(wrap_label.clone())
            .hide_label()
            .on_toggle_tx(|s: &mut RuneShellState, tx: &mut Tx| {
                let next = !s.controller.state.config.wrap_navigation;
                s.dispatch_cmd(AppCommand::SetWrapNavigation(next), tx);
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

        let logs_button = Button::new(loc.translate("action-open-logs", &[]))
            .icon(&icons::TERMINAL)
            .control_size(ControlSize::Small)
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
                k,
                loc.translate("settings-appearance", &[]),
                vec![
                    settings_row(k, None, loc.translate("settings-theme", &[]), theme_control),
                    settings_row(
                        k,
                        Some(&icons::CHECKERBOARD),
                        loc.translate("settings-backdrop", &[]),
                        backdrop_control,
                    ),
                    settings_row(
                        k,
                        Some(&icons::GLOBE),
                        loc.translate("settings-language", &[]),
                        locale_control,
                    ),
                ],
            ))
            .child(settings_section(
                k,
                loc.translate("settings-behavior", &[]),
                vec![
                    settings_row(k, None, wrap_label, wrap_control),
                    settings_row(
                        k,
                        None,
                        loc.translate("settings-jpeg-quality", &[]),
                        quality_control,
                    ),
                ],
            ))
            .child(settings_section(
                k,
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
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut RuneShellState| {
                    s.is_settings_open = false;
                })
                .build(k)
                .key("btn-settings-close")
                .keyboard_focus_only(),
        );

        Dialog::new("settings", loc.translate("settings-title", &[]))
            .open(state.is_settings_open)
            .width(560.0)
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

    trait PillContainerExt {
        fn p_container(self, k: &Kit) -> Self;
    }

    impl PillContainerExt for El {
        fn p_container(self, k: &Kit) -> Self {
            self.padding(2.0)
                .radius(k.radius.md)
                .fill(k.c.layer_02)
                .border(1.0, k.c.border_muted)
        }
    }

    fn build_notice_banner(
        k: &Kit,
        loc: &dyn rv_domain::Localizer,
        notice: &rv_app::StatusNotice,
    ) -> El {
        let tone = if notice.is_error {
            &k.c.danger
        } else {
            &k.c.info
        };
        let detail = notice.detail.clone().unwrap_or_default();
        let message = loc.translate(&notice.message_key, &[("detail", detail)]);

        row()
            .key("rv-notice")
            .w_full()
            .px(12.0)
            .py(6.0)
            .gap(8.0)
            .items_center()
            .fill(tone.bg)
            .border_sides([0.0, 0.0, 1.0, 0.0], tone.border)
            .child(icon(&icons::ALERT, 16.0).color(tone.icon))
            .child(
                text(message)
                    .font(k.ty.ui)
                    .color(tone.fg)
                    .grow(1.0)
                    .truncate(),
            )
            .child(tool_icon_btn(
                k,
                "btn-notice-dismiss",
                &icons::CLOSE,
                loc.translate("action-dismiss", &[]),
                Some("Escape"),
                IconButtonVariant::Ghost,
                false,
                false,
                AppCommand::ClearNotice,
            ))
    }

    fn build_unsaved_guard_bar(state: &RuneShellState, k: &Kit) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let filename = ctrl
            .state
            .active_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "image".to_string());
        let body = loc.translate("guard-body", &[("filename", filename)]);

        row()
            .key("rv-unsaved-bar")
            .w_full()
            .px(12.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .fill(k.c.warning.bg)
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.warning.border)
            .child(icon(&icons::ALERT, 16.0).color(k.c.warning.icon))
            .child(
                text(body)
                    .font(k.ty.ui_medium)
                    .color(k.c.warning.fg)
                    .grow(1.0)
                    .truncate(),
            )
            .child(pill_btn(
                k,
                "guard-overwrite",
                loc.translate("guard-overwrite", &[]),
                ButtonVariant::Contrast,
                false,
                false,
                AppCommand::ResolveUnsavedGuard(UnsavedDecision::OverwriteOriginal),
            ))
            .child(
                Button::new(loc.translate("guard-save-copy", &[]))
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Neutral)
                    .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                        let copy_target = s
                            .controller
                            .state
                            .active_path
                            .as_ref()
                            .map(|p| rv_codecs::suggest_copy_path(p))
                            .unwrap_or_else(|| PathBuf::from("copy.png"));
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
                k,
                "guard-discard",
                loc.translate("guard-discard", &[]),
                ButtonVariant::Danger,
                false,
                false,
                AppCommand::ResolveUnsavedGuard(UnsavedDecision::DiscardChanges),
            ))
            .child(pill_btn(
                k,
                "guard-cancel",
                loc.translate("guard-cancel", &[]),
                ButtonVariant::Ghost,
                false,
                false,
                AppCommand::ResolveUnsavedGuard(UnsavedDecision::Cancel),
            ))
    }

    fn build_crop_bar(state: &RuneShellState, k: &Kit) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let active_preset = ctrl.state.crop_preset;

        let inner = row()
            .key("rv-crop-bar")
            .px(12.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(k.radius.md)
            .fill(k.c.layer_02)
            .border(1.0, k.c.border_base)
            .child(icon(&icons::CROP, 15.0).color(k.c.icon_muted))
            .child(pill_btn(
                k,
                "crop-free",
                loc.translate("crop-free", &[]),
                ButtonVariant::Ghost,
                active_preset == CropAspectPreset::Free,
                false,
                AppCommand::SetCropAspectPreset(CropAspectPreset::Free),
            ))
            .child(pill_btn(
                k,
                "crop-1x1",
                loc.translate("crop-square", &[]),
                ButtonVariant::Ghost,
                active_preset == CropAspectPreset::Square1x1,
                false,
                AppCommand::SetCropAspectPreset(CropAspectPreset::Square1x1),
            ))
            .child(pill_btn(
                k,
                "crop-4x3",
                loc.translate("crop-4x3", &[]),
                ButtonVariant::Ghost,
                active_preset == CropAspectPreset::Ratio4x3,
                false,
                AppCommand::SetCropAspectPreset(CropAspectPreset::Ratio4x3),
            ))
            .child(pill_btn(
                k,
                "crop-16x9",
                loc.translate("crop-16x9", &[]),
                ButtonVariant::Ghost,
                active_preset == CropAspectPreset::Ratio16x9,
                false,
                AppCommand::SetCropAspectPreset(CropAspectPreset::Ratio16x9),
            ))
            .child(pill_btn(
                k,
                "crop-orig",
                loc.translate("crop-original", &[]),
                ButtonVariant::Ghost,
                active_preset == CropAspectPreset::Original,
                false,
                AppCommand::SetCropAspectPreset(CropAspectPreset::Original),
            ))
            .child(toolbar_divider(k))
            .child(pill_btn(
                k,
                "crop-commit",
                loc.translate("action-crop-apply", &[]),
                ButtonVariant::Submit,
                false,
                false,
                AppCommand::CommitCropDraft,
            ))
            .child(tool_icon_btn(
                k,
                "crop-close",
                &icons::CLOSE,
                loc.translate("action-dismiss", &[]),
                Some("Escape"),
                IconButtonVariant::Ghost,
                false,
                false,
                AppCommand::ToggleCropMode,
            ));

        row()
            .w_full()
            .py(6.0)
            .justify_center()
            .child(apply_shadows(inner, &k.elevation.floating))
    }

    fn build_resize_bar(state: &RuneShellState, k: &Kit) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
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
            .radius(k.radius.md)
            .fill(k.c.layer_02)
            .border(1.0, k.c.border_base)
            .child(icon(&icons::RESIZE, 15.0).color(k.c.icon_muted))
            .child(
                row()
                    .px(8.0)
                    .py(3.0)
                    .radius(k.radius.sm)
                    .fill(k.c.bg_deep)
                    .border(1.0, k.c.border_muted)
                    .child(
                        text(format!("{} × {} ({:.0}%)", d.width, d.height, d.percent))
                            .font(k.ty.mono)
                            .color(k.c.text_base),
                    ),
            )
            .child(tool_icon_btn(
                k,
                "rs-lock",
                lock_icon,
                loc.translate("action-resize", &[]),
                None,
                IconButtonVariant::Ghost,
                d.aspect_locked,
                false,
                AppCommand::ToggleResizeAspectLock,
            ))
            .child(pill_btn(
                k,
                "rs-25",
                "25%".into(),
                ButtonVariant::Ghost,
                (d.percent - 25.0).abs() < 0.5,
                false,
                AppCommand::UpdateResizePercent(25.0),
            ))
            .child(pill_btn(
                k,
                "rs-50",
                "50%".into(),
                ButtonVariant::Ghost,
                (d.percent - 50.0).abs() < 0.5,
                false,
                AppCommand::UpdateResizePercent(50.0),
            ))
            .child(pill_btn(
                k,
                "rs-75",
                "75%".into(),
                ButtonVariant::Ghost,
                (d.percent - 75.0).abs() < 0.5,
                false,
                AppCommand::UpdateResizePercent(75.0),
            ))
            .child(pill_btn(
                k,
                "rs-150",
                "150%".into(),
                ButtonVariant::Ghost,
                (d.percent - 150.0).abs() < 0.5,
                false,
                AppCommand::UpdateResizePercent(150.0),
            ))
            .child(pill_btn(
                k,
                "rs-200",
                "200%".into(),
                ButtonVariant::Ghost,
                (d.percent - 200.0).abs() < 0.5,
                false,
                AppCommand::UpdateResizePercent(200.0),
            ))
            .child(toolbar_divider(k))
            .child(pill_btn(
                k,
                "rs-commit",
                loc.translate("action-resize-apply", &[]),
                ButtonVariant::Submit,
                false,
                false,
                AppCommand::CommitResizeDraft,
            ))
            .child(tool_icon_btn(
                k,
                "rs-close",
                &icons::CLOSE,
                loc.translate("action-dismiss", &[]),
                Some("Escape"),
                IconButtonVariant::Ghost,
                false,
                false,
                AppCommand::ToggleResizeDialog,
            ));

        row()
            .w_full()
            .py(6.0)
            .justify_center()
            .child(apply_shadows(inner, &k.elevation.floating))
    }

    fn build_viewer_body(state: &RuneShellState, k: &Kit, vp_size: [f32; 2], dpi_scale: f32) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let has_media = ctrl.state.active_media.is_some();

        let mut viewport = el()
            .key("rv-viewport")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .clip_rounded(0.0);

        viewport = match ctrl.state.backdrop {
            BackdropMode::Dark => viewport.fill(Color {
                r: 26.0 / 255.0,
                g: 26.0 / 255.0,
                b: 28.0 / 255.0,
                a: 1.0,
            }),
            BackdropMode::Light => viewport.fill(Color {
                r: 240.0 / 255.0,
                g: 240.0 / 255.0,
                b: 242.0 / 255.0,
                a: 1.0,
            }),
            BackdropMode::Checkerboard => viewport
                .fill(k.c.bg_deep)
                .pixels_tile(&state.checker_pixels, [24.0, 24.0]),
        };

        let vp_w = vp_size[0].max(1.0);
        let vp_h = vp_size[1].max(1.0);

        viewport = viewport
            .on_wheel(move |s: &mut RuneShellState, ev: WheelEvent, tx: &mut Tx| {
                if s.controller.state.active_media.is_none() {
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
                    if let Some((left, top, draw_w, draw_h, _)) =
                        compute_viewport_image_rect(s, d.w.max(1.0), d.h.max(1.0), tx.scale())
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
                        if d.cancelled() {
                            s.controller.state.zoom.pan_x = s.drag_start_pan.0;
                            s.controller.state.zoom.pan_y = s.drag_start_pan.1;
                        }
                        s.drag_last_delta = [0.0, 0.0];
                    }
                }
            })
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

        if has_media {
            if let Some((left, top, draw_w, draw_h, nearest)) =
                compute_viewport_image_rect(state, vp_w, vp_h, dpi_scale)
            {
                let filter = if nearest {
                    ImageFilter::Nearest
                } else {
                    ImageFilter::Linear
                };
                viewport = viewport.child(
                    el().key("rv-image")
                        .absolute(left, top)
                        .size(draw_w, draw_h)
                        .pixels(&state.display_pixels)
                        .image_filter(filter),
                );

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
                        viewport = viewport
                            .child(el().absolute(left, top).size(draw_w, top_h).fill(scrim));
                    }
                    if bot_h > 0.5 {
                        viewport = viewport
                            .child(el().absolute(left, cy + ch).size(draw_w, bot_h).fill(scrim));
                    }
                    if left_w > 0.5 {
                        viewport =
                            viewport.child(el().absolute(left, cy).size(left_w, ch).fill(scrim));
                    }
                    if right_w > 0.5 {
                        viewport = viewport
                            .child(el().absolute(cx + cw, cy).size(right_w, ch).fill(scrim));
                    }
                    viewport = viewport.child(
                        el().key("rv-crop-overlay")
                            .absolute(cx, cy)
                            .size(cw, ch)
                            .border(2.0, Color::WHITE),
                    );
                }
            }
        } else {
            let empty_card = col()
                .key("rv-empty-state")
                .padding(28.0)
                .gap(12.0)
                .center()
                .radius(k.radius.lg)
                .fill(k.c.layer_01)
                .border(1.0, k.c.border_muted)
                .child(icon(&icons::IMAGE, 36.0).color(k.c.icon_muted))
                .child(
                    text(loc.translate("footer-empty", &[]))
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                )
                .child(
                    text(loc.translate("empty-drop-hint", &[]))
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                );
            viewport = viewport.child(row().w_full().h_full().center().child(empty_card));
        }

        let mut main_row = row().w_full().grow(1.0).min_h(0.0).child(viewport);
        if ctrl.state.is_inspector_open {
            main_row = main_row.child(build_inspector_drawer(state, k));
        }
        main_row
    }

    fn build_inspector_drawer(state: &RuneShellState, k: &Kit) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();

        let header = row()
            .w_full()
            .items_center()
            .justify_between()
            .pb(8.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
            .child(
                text(loc.translate("inspector-title", &[]))
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base),
            )
            .child(tool_icon_btn(
                k,
                "inspector-close",
                &icons::CLOSE,
                loc.translate("action-dismiss", &[]),
                None,
                IconButtonVariant::Ghost,
                false,
                false,
                AppCommand::ToggleInspector,
            ));

        let mut drawer = col()
            .key("rv-inspector")
            .w(296.0)
            .h_full()
            .padding(12.0)
            .gap(12.0)
            .fill(k.c.layer_01)
            .border_sides([0.0, 0.0, 0.0, 1.0], k.c.border_muted)
            .child(header);

        let mut content = col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(12.0)
            .scroll(ScrollSpec::default());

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
                .h(92.0)
                .px(6.0)
                .pt(8.0)
                .pb(4.0)
                .gap(1.0)
                .items_end()
                .radius(k.radius.sm)
                .fill(k.c.bg_deep)
                .border(1.0, k.c.border_muted);

            for bucket in 0..64 {
                let h_l = ((luma_64[bucket] as f32 / peak_count as f32) * 78.0).clamp(1.0, 78.0);
                let r_dom = r_64[bucket] >= g_64[bucket] && r_64[bucket] >= b_64[bucket];
                let g_dom = g_64[bucket] > r_64[bucket] && g_64[bucket] >= b_64[bucket];
                let bar_color = if r_dom && r_64[bucket] > luma_64[bucket] {
                    Color {
                        r: 0.90,
                        g: 0.36,
                        b: 0.36,
                        a: 0.72,
                    }
                } else if g_dom && g_64[bucket] > luma_64[bucket] {
                    Color {
                        r: 0.34,
                        g: 0.78,
                        b: 0.45,
                        a: 0.72,
                    }
                } else if b_64[bucket] > luma_64[bucket] {
                    Color {
                        r: 0.38,
                        g: 0.58,
                        b: 0.95,
                        a: 0.72,
                    }
                } else {
                    k.c.text_muted.alpha(0.75)
                };
                bars = bars.child(el().grow(1.0).h(h_l).radius(1.0).fill(bar_color));
            }

            let hist_card = col()
                .w_full()
                .padding(10.0)
                .gap(6.0)
                .radius(k.radius.md)
                .fill(k.c.layer_02)
                .border(1.0, k.c.border_muted)
                .child(
                    text(loc.translate(
                        "inspector-histogram",
                        &[("luma", format!("{:.1}", hist.mean_luma()))],
                    ))
                    .font(k.ty.small_medium)
                    .color(k.c.text_base),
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
            content = content.child(hist_card);
        }

        if let Some(meta) = ctrl.state.active_media.as_ref().and_then(|m| m.metadata()) {
            let mut file_card = col()
                .w_full()
                .padding(10.0)
                .gap(6.0)
                .radius(k.radius.md)
                .fill(k.c.layer_02)
                .border(1.0, k.c.border_muted)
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
                file_card = file_card.child(kv_row(k, "Date", dt.to_string()));
            }
            content = content.child(file_card);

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
                let mut exif_card = col()
                    .w_full()
                    .padding(10.0)
                    .gap(6.0)
                    .radius(k.radius.md)
                    .fill(k.c.layer_02)
                    .border(1.0, k.c.border_muted);
                for (label, val) in present {
                    exif_card = exif_card.child(kv_row(k, label, val));
                }
                content = content.child(exif_card);
            }
        }

        drawer = drawer.child(content);
        drawer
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

    fn build_video_transport_bar(state: &RuneShellState, k: &Kit) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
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
            .h(14.0)
            .items_center()
            .on_drag(move |s: &mut RuneShellState, d: &mut Drag, tx: &mut Tx| {
                if !d.cancelled() {
                    let frac = (d.x / d.w.max(1.0)).clamp(0.0, 1.0);
                    let target = (frac as f64 * duration_ms as f64).round() as u64;
                    s.dispatch_cmd(AppCommand::VideoSeekMs(target), tx);
                }
            })
            .child(
                el().w_full().h(5.0).radius(2.5).fill(k.c.layer_03).child(
                    el().pin_frac(Some(0.0), Some(0.0), Some(1.0 - progress), Some(0.0))
                        .radius(2.5)
                        .fill(k.c.bg_accent),
                ),
            );

        let bar = row()
            .key("rv-video-bar")
            .w(680.0)
            .px(12.0)
            .py(6.0)
            .gap(8.0)
            .items_center()
            .radius(k.radius.lg)
            .fill(k.c.layer_02)
            .border(1.0, k.c.border_base)
            .child(tool_icon_btn(
                k,
                "vid-play",
                play_icon,
                play_tip,
                Some("Space"),
                IconButtonVariant::Ghost,
                false,
                false,
                AppCommand::VideoTogglePlay,
            ))
            .child(tool_icon_btn(
                k,
                "vid-back",
                &icons::SKIP_BACK,
                "-1f".into(),
                None,
                IconButtonVariant::Ghost,
                false,
                false,
                AppCommand::VideoStepBackward,
            ))
            .child(tool_icon_btn(
                k,
                "vid-fwd",
                &icons::SKIP_FORWARD,
                "+1f".into(),
                None,
                IconButtonVariant::Ghost,
                false,
                false,
                AppCommand::VideoStepForward,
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
                k,
                "vid-speed",
                format!("{:.1}×", vid.speed.multiplier()),
                ButtonVariant::Ghost,
                false,
                false,
                AppCommand::VideoSetSpeed(next_speed),
            ))
            .child(tool_icon_btn(
                k,
                "vid-mute",
                mute_icon,
                mute_tip,
                None,
                IconButtonVariant::Ghost,
                vid.muted,
                false,
                AppCommand::VideoToggleMute,
            ));

        row()
            .w_full()
            .py(8.0)
            .justify_center()
            .child(apply_shadows(bar, &k.elevation.floating))
    }

    fn build_library_body(state: &RuneShellState, k: &Kit) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();
        let lib = &ctrl.state.library;

        // Left folder sidebar
        let mut sidebar_list = col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(4.0)
            .scroll(ScrollSpec::default());

        if let Some(parent) = lib
            .current_folder
            .as_ref()
            .and_then(|f| f.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf)
        {
            sidebar_list = sidebar_list.child(
                Button::new(loc.translate("library-parent-folder", &[]))
                    .icon(&icons::FOLDER_UP)
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                        s.dispatch_cmd(AppCommand::LibraryOpenFolder(parent.clone()), tx);
                    })
                    .build(k)
                    .key("lib-parent")
                    .w_full()
                    .keyboard_focus_only(),
            );
        }

        for (idx, folder) in lib.subfolders.iter().enumerate() {
            let folder_path = folder.path.clone();
            sidebar_list = sidebar_list.child(
                Button::new(folder.name.clone())
                    .icon(&icons::FOLDER)
                    .control_size(ControlSize::Small)
                    .variant(ButtonVariant::Ghost)
                    .on_press(move |s: &mut RuneShellState, tx: &mut Tx| {
                        s.dispatch_cmd(AppCommand::LibraryOpenFolder(folder_path.clone()), tx);
                    })
                    .build(k)
                    .key(format!("lib-sub-{idx}"))
                    .w_full()
                    .keyboard_focus_only(),
            );
        }

        let current_folder_label = lib
            .current_folder
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| loc.translate("mode-library", &[]));

        let sidebar = col()
            .w(220.0)
            .h_full()
            .padding(10.0)
            .gap(8.0)
            .fill(k.c.layer_01)
            .border_sides([0.0, 1.0, 0.0, 0.0], k.c.border_muted)
            .child(
                text(current_folder_label)
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted)
                    .truncate(),
            )
            .child(sidebar_list);

        // Right filter bar + responsive thumbnail grid
        let filtered = lib.filtered_entries();
        let fav_icon = if lib.favorites_only {
            &icons::STAR_FILLED
        } else {
            &icons::STAR
        };

        let filter_bar = row()
            .w_full()
            .px(12.0)
            .py(8.0)
            .gap(6.0)
            .items_center()
            .justify_between()
            .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
            .child(
                row()
                    .items_center()
                    .gap(6.0)
                    .child(
                        Button::new(loc.translate("library-filter-favorites", &[]))
                            .icon(fav_icon)
                            .control_size(ControlSize::Small)
                            .variant(ButtonVariant::Ghost)
                            .pressed(lib.favorites_only)
                            .on_press(|s: &mut RuneShellState, tx: &mut Tx| {
                                s.dispatch_cmd(AppCommand::LibraryToggleFavoritesOnly, tx);
                            })
                            .build(k)
                            .key("lib-fav-only")
                            .keyboard_focus_only(),
                    )
                    .child(toolbar_divider(k))
                    .child(pill_btn(
                        k,
                        "lib-sort-name",
                        loc.translate("sort-name", &[]),
                        ButtonVariant::Ghost,
                        lib.sort_by == LibrarySortBy::NameNatural,
                        false,
                        AppCommand::LibrarySetSort(LibrarySortBy::NameNatural),
                    ))
                    .child(pill_btn(
                        k,
                        "lib-sort-size",
                        loc.translate("sort-size", &[]),
                        ButtonVariant::Ghost,
                        lib.sort_by == LibrarySortBy::FileSizeDesc,
                        false,
                        AppCommand::LibrarySetSort(LibrarySortBy::FileSizeDesc),
                    ))
                    .child(pill_btn(
                        k,
                        "lib-sort-mod",
                        loc.translate("sort-modified", &[]),
                        ButtonVariant::Ghost,
                        lib.sort_by == LibrarySortBy::ModifiedDesc,
                        false,
                        AppCommand::LibrarySetSort(LibrarySortBy::ModifiedDesc),
                    )),
            )
            .child(
                text(format!("{} items", filtered.len()))
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            );

        let grid_pane = if filtered.is_empty() {
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .gap(8.0)
                .child(icon(&icons::IMAGE, 32.0).color(k.c.icon_muted))
                .child(
                    text(loc.translate("library-empty", &[]))
                        .font(k.ty.ui)
                        .color(k.c.text_muted),
                )
        } else {
            let mut grid_box = el()
                .w_full()
                .padding(12.0)
                .auto_fill_columns(176.0)
                .gap(12.0);
            for (idx, entry) in filtered.into_iter().take(MAX_QUEUED_THUMBS).enumerate() {
                let open_path = entry.path.clone();
                let thumb_box = match state.thumb_pixels.get(&entry.path) {
                    Some(px) => el()
                        .w_full()
                        .h(124.0)
                        .radius(k.radius.sm)
                        .fill(k.c.bg_deep)
                        .pixels_fit(px, rune::SurfaceFit::Fit),
                    None => row()
                        .w_full()
                        .h(124.0)
                        .center()
                        .radius(k.radius.sm)
                        .fill(k.c.bg_deep)
                        .child(icon(&icons::IMAGE, 24.0).color(k.c.icon_faint)),
                };
                let mut meta_row = row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(4.0)
                    .child(
                        text(entry.file_name.clone())
                            .font(k.ty.small_medium)
                            .color(k.c.text_base)
                            .truncate()
                            .grow(1.0),
                    );
                if entry.is_favorite {
                    meta_row =
                        meta_row.child(icon(&icons::STAR_FILLED, 12.0).color(k.c.warning.icon));
                }
                let card = col()
                    .key(format!("lib-card-{idx}"))
                    .padding(8.0)
                    .gap(6.0)
                    .radius(k.radius.md)
                    .fill(k.c.layer_01)
                    .border(1.0, k.c.border_muted)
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
                grid_box = grid_box.child(card);
            }
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(grid_box)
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

    fn build_status_bar(state: &RuneShellState, k: &Kit) -> El {
        let ctrl = &state.controller;
        let loc = ctrl.localizer();

        let mut bar = row()
            .key("rv-status-bar")
            .w_full()
            .h(28.0)
            .px(12.0)
            .gap(12.0)
            .items_center()
            .fill(k.c.layer_01)
            .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted);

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
                        .px(6.0)
                        .py(1.0)
                        .radius(k.radius.xs)
                        .fill(k.c.layer_02)
                        .border(1.0, k.c.border_muted)
                        .child(
                            text(meta.format.display_name())
                                .font(k.ty.small_medium)
                                .color(k.c.text_base),
                        ),
                );
            if let Some((dt, is_exif)) = meta.display_date() {
                let key = if is_exif {
                    "footer-date-exif"
                } else {
                    "footer-date-modified"
                };
                bar = bar.child(status_chip(
                    k,
                    loc.translate(key, &[("date", dt.to_string())]),
                    false,
                ));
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
        use rv_store::{AppConfig, SqliteFavoritesRepo};
        use tempfile::tempdir;

        fn write_png(reg: &CodecRegistry, path: &std::path::Path, w: u32, h: u32, color: [u8; 4]) {
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for _ in 0..(w * h) {
                rgba.extend_from_slice(&color);
            }
            let img = DecodedImage {
                width: w,
                height: h,
                rgba,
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
                shell as Arc<dyn PlatformShell>,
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
    }
}

#[cfg(not(feature = "rune-ui"))]
pub fn print_rune_enable_hint() {
    println!(
        "Note: Built without the `rune-ui` feature. To launch the native Rune GPU window, run:"
    );
    println!("  cargo run -p rv-ui-rune --features rune-ui -- <path-to-image>");
}
