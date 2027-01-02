use crate::edit::EditStack;
use crate::error::DomainResult;
use crate::media::{
    DecodedImage, ImageFormatKind, MediaContent, MediaMetadata, VideoFrameYuv, VideoTrackInfo,
};
use crate::viewport::{BackdropMode, ThemeMode};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WallpaperStyle {
    #[default]
    Fill,
    Fit,
    Stretch,
    Tile,
    Center,
    Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsChangeEvent {
    Created(PathBuf),
    Deleted(PathBuf),
    Renamed { from: PathBuf, to: PathBuf },
    Modified(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodeOptions {
    pub format: ImageFormatKind,
    pub quality: u8,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        Self {
            format: ImageFormatKind::Png,
            quality: 92,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedThumbnail {
    pub width: u32,
    pub height: u32,
    pub png_bytes: Vec<u8>,
}

pub trait MediaDecoder: Send + Sync {
    fn name(&self) -> &'static str;
    fn can_decode(&self, ext_hint: Option<&str>, header_bytes: &[u8]) -> bool;
    fn decode(&self, path: &Path, bytes: &[u8]) -> DomainResult<MediaContent>;
}

pub trait ImageEncoder: Send + Sync {
    fn can_encode(&self, format: ImageFormatKind) -> bool;
    fn encode(&self, image: &DecodedImage, options: EncodeOptions) -> DomainResult<Vec<u8>>;
}

pub trait VideoDecoder: Send + Sync {
    fn name(&self) -> &'static str;
    fn can_decode_video(&self, path: &Path) -> bool;
    fn probe(&self, path: &Path) -> DomainResult<VideoTrackInfo>;
    fn decode_frame_at(&self, path: &Path, timestamp_ms: u64) -> DomainResult<VideoFrameYuv>;
}

pub trait DirectoryNavigator: Send + Sync {
    fn open_file(&mut self, path: &Path) -> DomainResult<usize>;
    fn current_path(&self) -> Option<&Path>;
    fn current_index(&self) -> Option<usize>;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn entries(&self) -> &[PathBuf];
    fn next_path(&mut self, wrap: bool) -> Option<PathBuf>;
    fn prev_path(&mut self, wrap: bool) -> Option<PathBuf>;
    fn first_path(&mut self) -> Option<PathBuf>;
    fn last_path(&mut self) -> Option<PathBuf>;
    fn path_at_offset(&self, offset: isize, wrap: bool) -> Option<PathBuf>;
    fn apply_fs_event(&mut self, event: &FsChangeEvent);
    fn remove_current_and_advance(&mut self) -> Option<PathBuf>;
}

pub trait PlatformShell: Send + Sync {
    fn open_with(&self, path: &Path) -> DomainResult<()>;
    fn reveal_in_file_manager(&self, path: &Path) -> DomainResult<()>;
    fn open_directory(&self, dir: &Path) -> DomainResult<()>;
    fn trash_file(&self, path: &Path) -> DomainResult<()>;
    fn rename_file(&self, from: &Path, to: &Path) -> DomainResult<()>;
    fn set_wallpaper(&self, path: &Path, style: WallpaperStyle) -> DomainResult<()>;
    fn set_lockscreen(&self, path: &Path) -> DomainResult<()>;
    fn copy_image_to_clipboard(&self, image: &DecodedImage) -> DomainResult<()>;
    fn copy_text_to_clipboard(&self, text: &str) -> DomainResult<()>;
    fn read_image_from_clipboard(&self) -> DomainResult<Option<DecodedImage>>;
    fn pick_save_path(&self, suggested_path: &Path) -> DomainResult<Option<PathBuf>>;
    fn register_image_file_associations(&self, extensions: &[&str]) -> DomainResult<()>;
    fn system_theme_is_dark(&self) -> bool;
    fn reduced_motion_enabled(&self) -> bool;
}

pub trait FavoritesRepository: Send + Sync {
    fn is_favorite(&self, path: &Path) -> DomainResult<bool>;
    fn toggle_favorite(&self, path: &Path, quick_hash: Option<&str>) -> DomainResult<bool>;
    fn set_favorite(
        &self,
        path: &Path,
        favorite: bool,
        quick_hash: Option<&str>,
    ) -> DomainResult<()>;
    fn list_favorites(&self) -> DomainResult<Vec<PathBuf>>;
}

pub trait ThumbnailCache: Send + Sync {
    fn get_thumbnail(
        &self,
        path: &Path,
        mtime_secs: i64,
        file_size: u64,
        max_side: u32,
    ) -> DomainResult<Option<CachedThumbnail>>;

    fn put_thumbnail(
        &self,
        path: &Path,
        mtime_secs: i64,
        file_size: u64,
        max_side: u32,
        thumb: &CachedThumbnail,
    ) -> DomainResult<()>;

    fn prune_to_max_entries(&self, max_entries: usize) -> DomainResult<usize>;
}

/// Where videos continue the next time they are opened.
pub trait PlaybackPositions: Send + Sync {
    fn playback_position(&self, path: &Path) -> DomainResult<Option<u64>>;
    /// `None` forgets the position.
    fn set_playback_position(&self, path: &Path, position_ms: Option<u64>) -> DomainResult<()>;
}

pub trait Localizer: Send + Sync {
    fn active_locale(&self) -> &str;
    fn set_locale(&mut self, locale: &str) -> DomainResult<()>;
    fn available_locales(&self) -> Vec<&'static str>;
    fn translate(&self, key: &str, args: &[(&str, String)]) -> String;
    fn format_file_size(&self, bytes: u64) -> String;
    fn format_dimensions(&self, width: u32, height: u32) -> String;
    fn format_zoom_percent(&self, scale: f32) -> String;
}

#[derive(Debug, Clone, PartialEq)]
pub struct ViewportRenderParams {
    pub viewport_width: u32,
    pub viewport_height: u32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub zoom_scale: f32,
    pub nearest_neighbor: bool,
    pub backdrop: BackdropMode,
    pub theme: ThemeMode,
    pub edit_stack: EditStack,
}

pub trait ViewportRenderer: Send + Sync {
    fn upload_image(&mut self, image: &DecodedImage) -> DomainResult<()>;
    fn clear_image(&mut self);
    fn has_image(&self) -> bool;
    fn active_metadata(&self) -> Option<&MediaMetadata>;
}
