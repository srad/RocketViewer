use crate::library::LibraryState;
use crate::video::VideoTransportState;
use rv_domain::{
    AppError, AppMode, BackdropMode, CropAspectPreset, EditStack, HistogramData, LibrarySortBy,
    MediaContent, NavigationGuard, NormalizedRect, PendingAction, PlaybackSpeed, ResizeDraft,
    ThemeMode, UnsavedDecision, WallpaperStyle, ZoomState,
};
use rv_store::AppConfig;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusNotice {
    pub is_error: bool,
    pub message_key: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub mode: AppMode,
    pub config: AppConfig,
    pub active_path: Option<PathBuf>,
    pub active_media: Option<Arc<MediaContent>>,
    pub directory_index: Option<usize>,
    pub directory_len: usize,
    pub is_favorite: bool,
    pub edit_stack: EditStack,
    pub guard: NavigationGuard,
    pub zoom: ZoomState,
    pub backdrop: BackdropMode,
    pub is_fullscreen: bool,
    pub chrome_visible: bool,
    pub chrome_idle_ms: u32,
    pub is_crop_mode: bool,
    pub crop_preset: CropAspectPreset,
    pub crop_draft: NormalizedRect,
    pub is_resize_dialog_open: bool,
    pub resize_draft: ResizeDraft,
    pub is_inspector_open: bool,
    pub active_histogram: Option<HistogramData>,
    pub is_loading: bool,
    pub is_saving: bool,
    pub conflicted: bool,
    pub confirming_delete: bool,
    pub preview: Option<rv_domain::DecodedImage>,
    pub browse_index: Option<usize>,
    pub browse_len: usize,
    pub should_exit: bool,
    pub active_locale: String,
    pub os_is_dark: bool,
    pub reduced_motion: bool,
    pub animation_playing: bool,
    pub animation_frame_index: usize,
    pub animation_accum_ms: u32,
    pub animation_cycle_ms: u64,
    pub video_transport: Option<VideoTransportState>,
    pub library: LibraryState,
    pub last_notice: Option<StatusNotice>,
}

impl AppState {
    pub fn new(
        config: AppConfig,
        active_locale: String,
        os_is_dark: bool,
        reduced_motion: bool,
    ) -> Self {
        let backdrop = config.default_backdrop;
        let thumb_size = config.library_thumb_size;
        Self {
            mode: AppMode::Viewer,
            config,
            active_path: None,
            active_media: None,
            directory_index: None,
            directory_len: 0,
            is_favorite: false,
            edit_stack: EditStack::new(),
            guard: NavigationGuard::new(),
            zoom: ZoomState::default(),
            backdrop,
            is_fullscreen: false,
            chrome_visible: true,
            chrome_idle_ms: 0,
            is_crop_mode: false,
            crop_preset: CropAspectPreset::Free,
            crop_draft: NormalizedRect::full(),
            is_resize_dialog_open: false,
            resize_draft: ResizeDraft::from_dimensions(1920, 1080),
            is_inspector_open: false,
            active_histogram: None,
            is_loading: false,
            is_saving: false,
            conflicted: false,
            confirming_delete: false,
            preview: None,
            browse_index: None,
            browse_len: 0,
            should_exit: false,
            active_locale,
            os_is_dark,
            reduced_motion,
            animation_playing: true,
            animation_frame_index: 0,
            animation_accum_ms: 0,
            animation_cycle_ms: 0,
            video_transport: None,
            library: LibraryState::new(thumb_size),
            last_notice: None,
        }
    }

    /// Whether a file can be opened now. Otherwise `reduce` drops the command without a trace.
    pub fn can_open(&self) -> bool {
        !self.is_saving
            && !self.confirming_delete
            && !self.guard.is_prompt_open()
            && !(self.is_loading && self.edit_stack.is_dirty())
    }

    /// The zoom of what is on screen, which is a picture as long as a preview shows.
    pub fn display_zoom(&self) -> ZoomState {
        ZoomState {
            is_video: self.preview.is_none()
                && self.active_media.as_ref().is_some_and(|m| m.is_video()),
            ..self.zoom
        }
    }

    pub fn window_title(&self) -> String {
        match &self.active_path {
            Some(path) => {
                let prefix = if self.edit_stack.is_dirty() {
                    "• "
                } else {
                    ""
                };
                format!("{prefix}{}", path.display())
            }
            None => "RocketViewer".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AppCommand {
    OpenPath(PathBuf),
    HandleDroppedFiles(Vec<PathBuf>),
    NextImage,
    PrevImage,
    FirstImage,
    LastImage,
    RequestCloseWindow,
    ResolveUnsavedGuard(UnsavedDecision),
    MediaLoaded {
        path: PathBuf,
        content: Arc<MediaContent>,
        directory_index: usize,
        directory_len: usize,
        is_favorite: bool,
    },
    MediaLoadFailed {
        path: PathBuf,
        error: AppError,
    },
    SaveCompleted {
        saved_path: PathBuf,
        overwrote_original: bool,
        pending_next: Option<PendingAction>,
    },
    SaveFailed {
        error: AppError,
        pending_next: Option<PendingAction>,
    },
    ToggleFavorite,
    FavoriteUpdated(bool),
    OpenWith,
    RevealInFileManager,
    OpenLogFolder,
    RegisterImageAssociations,
    ImageAssociationsRegistered {
        count: usize,
    },
    RequestDeleteCurrent,
    ConfirmDelete(bool),
    DeleteCompleted {
        next_path: Option<PathBuf>,
        directory_index: Option<usize>,
        directory_len: usize,
    },
    RenameCurrentFile(String),
    CopyToClipboard,
    CopyFullPathToClipboard,
    PasteFromClipboard,
    RequestSaveAs,
    SaveAsConfirmed(PathBuf),
    SetWallpaper(WallpaperStyle),
    SetLockScreen,
    RotateLeft,
    RotateRight,
    FlipHorizontal,
    FlipVertical,
    ToggleCropMode,
    SetCropAspectPreset(CropAspectPreset),
    UpdateCropDraft(NormalizedRect),
    CommitCropDraft,
    ApplyCrop(NormalizedRect),
    ToggleResizeDialog,
    UpdateResizeWidth(u32),
    UpdateResizeHeight(u32),
    UpdateResizePercent(f32),
    ToggleResizeAspectLock,
    CommitResizeDraft,
    ApplyResize {
        width: u32,
        height: u32,
        preserve_aspect: bool,
    },
    Undo,
    Redo,
    ResetEdits,
    ZoomAt {
        factor: f32,
        cursor_nx: f32,
        cursor_ny: f32,
        viewport_w: f32,
        viewport_h: f32,
        dpi_scale: f32,
    },
    PanBy {
        dx: f32,
        dy: f32,
    },
    ToggleZoomFitOrActual,
    ResetZoomFit,
    CycleBackdrop,
    SetBackdrop(BackdropMode),
    SetWrapNavigation(bool),
    SetSingleInstance(bool),
    SetAnimateZoom(bool),
    SetJpegSaveQuality(u8),
    ToggleFullscreen,
    PointerMoved,
    TickChromeAutoHide {
        elapsed_ms: u32,
    },
    ToggleInspector,
    HistogramComputed(Box<HistogramData>),
    ToggleAnimationPlayback,
    StepAnimationFrame,
    TickAnimation {
        elapsed_ms: u32,
    },
    VideoTogglePlay,
    VideoSeekMs(u64),
    VideoStepForward,
    VideoStepBackward,
    VideoToggleMute,
    VideoToggleLoop,
    VideoSetVolume(u8),
    VideoSetSpeed(PlaybackSpeed),
    TickVideo {
        elapsed_ms: u32,
    },
    SwitchMode(AppMode),
    LibraryOpenFolder(PathBuf),
    LibrarySetSort(LibrarySortBy),
    LibraryToggleFavoritesOnly,
    LibrarySetSearch(String),
    SetTheme(ThemeMode),
    CycleTheme,
    OsThemeChanged(bool),
    SetLocale(String),
    LocaleApplied(String),
    ActionFailed(AppError),
    ClearNotice,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AppEffect {
    LoadPath(PathBuf),
    NavigateNext {
        wrap: bool,
    },
    NavigatePrev {
        wrap: bool,
    },
    NavigateFirst,
    NavigateLast,
    PersistFavoriteToggle(PathBuf),
    SaveEdited {
        target_path: PathBuf,
        overwrite_original: bool,
        pending_next: Option<PendingAction>,
    },
    PromptSaveAs {
        suggested_path: PathBuf,
    },
    OpenWith(PathBuf),
    RevealInFileManager(PathBuf),
    OpenLogFolder,
    RegisterImageAssociations,
    TrashCurrentFile(PathBuf),
    RenameFile {
        from: PathBuf,
        to: PathBuf,
    },
    CopyImageToClipboard,
    CopyTextToClipboard(String),
    PasteImageFromClipboard,
    SetWallpaper {
        path: PathBuf,
        style: WallpaperStyle,
        needs_transcode: bool,
    },
    SetLockScreen {
        path: PathBuf,
        needs_transcode: bool,
    },
    ComputeHistogram,
    UploadAnimationFrame {
        frame_index: usize,
    },
    RefreshVideoFrame(u64),
    ScanLibraryFolder(PathBuf),
    ApplyLocale(String),
    PersistConfig(AppConfig),
    ExitApplication,
}
