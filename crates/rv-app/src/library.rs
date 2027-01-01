use rv_codecs::{generate_thumbnail, CodecRegistry};
use rv_domain::{
    natural_cmp, CachedThumbnail, DomainResult, EncodeOptions, FavoritesRepository,
    ImageFormatKind, LibrarySortBy, ThumbnailCache,
};
use rv_store::normalize_path_key;
use std::collections::HashSet;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderNode {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryEntry {
    pub path: PathBuf,
    pub file_name: String,
    pub file_size: u64,
    pub modified_epoch_nanos: i64,
    pub format: ImageFormatKind,
    pub is_favorite: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LibraryState {
    pub current_folder: Option<PathBuf>,
    pub subfolders: Vec<FolderNode>,
    pub entries: Vec<LibraryEntry>,
    pub sort_by: LibrarySortBy,
    pub favorites_only: bool,
    pub search_query: String,
    pub thumb_max_side: u32,
    pub indices: Vec<usize>,
    pub revision: u64,
}

impl LibraryState {
    pub fn new(thumb_max_side: u32) -> Self {
        Self {
            thumb_max_side: thumb_max_side.max(64),
            ..Self::default()
        }
    }

    pub fn scan_folder(
        &mut self,
        folder: &Path,
        favorites: &dyn FavoritesRepository,
    ) -> DomainResult<()> {
        let favorite_keys: HashSet<String> = favorites
            .list_favorites()
            .unwrap_or_default()
            .into_iter()
            .map(|p| normalize_path_key(&p))
            .collect();

        let mut dirs = Vec::new();
        let mut items = Vec::new();

        for entry in fs::read_dir(folder).map_err(|e| rv_domain::AppError::Io {
            path: folder.to_path_buf(),
            reason: e.to_string(),
        })? {
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let ft = entry.file_type().ok();
            let is_dir = ft.map_or_else(|| path.is_dir(), |t| t.is_dir());
            let is_file = ft.map_or_else(
                || path.is_file(),
                |t| t.is_file() || (t.is_symlink() && path.is_file()),
            );

            if is_dir {
                dirs.push(FolderNode { name, path });
            } else if is_file {
                let fmt = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(ImageFormatKind::from_extension)
                    .unwrap_or(ImageFormatKind::Unknown);
                if fmt == ImageFormatKind::Unknown {
                    continue;
                }
                let meta = entry.metadata().ok().or_else(|| fs::metadata(&path).ok());
                let file_size = meta.as_ref().map_or(0, fs::Metadata::len);
                let modified_epoch_nanos = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX));
                let is_favorite =
                    !favorite_keys.is_empty() && favorite_keys.contains(&normalize_path_key(&path));
                items.push(LibraryEntry {
                    path,
                    file_name: name,
                    file_size,
                    modified_epoch_nanos,
                    format: fmt,
                    is_favorite,
                });
            }
        }

        dirs.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        let clean_folder = fs::canonicalize(folder)
            .map(|p| {
                let s = p.to_string_lossy();
                PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
            })
            .unwrap_or_else(|_| folder.to_path_buf());
        self.current_folder = Some(clean_folder);
        self.subfolders = dirs;
        self.entries = items;
        self.revision = self.revision.wrapping_add(1);
        self.apply_sort();
        Ok(())
    }

    pub fn apply_sort(&mut self) {
        match self.sort_by {
            LibrarySortBy::NameNatural => {
                self.entries
                    .sort_by(|a, b| natural_cmp(&a.file_name, &b.file_name));
            }
            LibrarySortBy::FileSizeDesc => {
                self.entries.sort_by(|a, b| {
                    b.file_size
                        .cmp(&a.file_size)
                        .then_with(|| natural_cmp(&a.file_name, &b.file_name))
                });
            }
            LibrarySortBy::ModifiedDesc => {
                self.entries.sort_by(|a, b| {
                    b.modified_epoch_nanos
                        .cmp(&a.modified_epoch_nanos)
                        .then_with(|| natural_cmp(&a.file_name, &b.file_name))
                });
            }
        }
        self.reindex();
    }

    pub fn reindex(&mut self) {
        let query = self.search_query.trim().to_lowercase();
        self.indices = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                (!self.favorites_only || e.is_favorite)
                    && (query.is_empty() || e.file_name.to_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect();
    }

    pub fn filtered_entries(&self) -> Vec<&LibraryEntry> {
        let q = self.search_query.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|e| !self.favorites_only || e.is_favorite)
            .filter(|e| q.is_empty() || e.file_name.to_ascii_lowercase().contains(&q))
            .collect()
    }

    pub fn visible_grid_range(
        total_items: usize,
        scroll_y: f32,
        viewport_height: f32,
        columns: usize,
        row_height: f32,
        overscan_rows: usize,
    ) -> Range<usize> {
        if total_items == 0
            || columns == 0
            || !row_height.is_finite()
            || row_height <= 0.0
            || !scroll_y.is_finite()
            || !viewport_height.is_finite()
        {
            return 0..0;
        }
        let first_row = (scroll_y.max(0.0) / row_height).floor() as usize;
        let visible_rows = (viewport_height.max(1.0) / row_height).ceil() as usize + 1;
        let start_row = first_row.saturating_sub(overscan_rows);
        let end_row = first_row
            .saturating_add(visible_rows)
            .saturating_add(overscan_rows);
        let start_idx = start_row.saturating_mul(columns).min(total_items);
        let end_idx = end_row.saturating_mul(columns).min(total_items);
        start_idx..end_idx
    }

    pub fn load_or_build_thumbnail(
        entry: &LibraryEntry,
        max_side: u32,
        codecs: &CodecRegistry,
        cache: &dyn ThumbnailCache,
    ) -> DomainResult<CachedThumbnail> {
        Self::thumbnail(entry, max_side, codecs, cache).map(|(cached, _)| cached)
    }

    pub fn thumbnail(
        entry: &LibraryEntry,
        max_side: u32,
        codecs: &CodecRegistry,
        cache: &dyn ThumbnailCache,
    ) -> DomainResult<(CachedThumbnail, rv_domain::DecodedImage)> {
        Self::thumbnail_with(entry, max_side, codecs, cache, |_| None)
    }

    pub fn thumbnail_with(
        entry: &LibraryEntry,
        max_side: u32,
        codecs: &CodecRegistry,
        cache: &dyn ThumbnailCache,
        poster: impl FnOnce(&rv_domain::MediaContent) -> Option<rv_domain::DecodedImage>,
    ) -> DomainResult<(CachedThumbnail, rv_domain::DecodedImage)> {
        if let Ok(Some(hit)) = cache.get_thumbnail(
            &entry.path,
            entry.modified_epoch_nanos,
            entry.file_size,
            max_side,
        ) {
            if let Some(image) = codecs
                .decode_bytes(Path::new("thumb.png"), &hit.png_bytes)
                .ok()
                .and_then(|c| c.primary_image())
                .filter(|img| img.width.max(img.height) <= max_side)
            {
                return Ok((hit, image));
            }
        }
        let media = codecs.thumbnail_source(&entry.path, max_side.min(4096) as u16)?;
        let primary = media
            .primary_image()
            .or_else(|| poster(&media))
            .ok_or_else(|| rv_domain::AppError::DecodeFailed {
                path: entry.path.clone(),
                reason: "no visual frame for thumbnail".into(),
            })?;
        drop(media);
        let thumb_img = generate_thumbnail(&primary, max_side)?;
        let png_bytes = codecs.encode(
            &thumb_img,
            EncodeOptions {
                format: ImageFormatKind::Png,
                quality: 90,
            },
        )?;
        let cached = CachedThumbnail {
            width: thumb_img.width,
            height: thumb_img.height,
            png_bytes,
        };
        let _ = cache.put_thumbnail(
            &entry.path,
            entry.modified_epoch_nanos,
            entry.file_size,
            max_side,
            &cached,
        );
        Ok((cached, thumb_img))
    }
}
