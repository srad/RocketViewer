use rusqlite::{params, Connection, OptionalExtension};
use rv_domain::{
    AppError, CachedThumbnail, DomainResult, FavoritesRepository, PlaybackPositions, ThumbnailCache,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA_V3: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS favorites (
    canonical_path TEXT PRIMARY KEY,
    display_path TEXT NOT NULL,
    quick_hash TEXT,
    favorited_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE INDEX IF NOT EXISTS idx_favorites_hash ON favorites(quick_hash);

CREATE TABLE IF NOT EXISTS thumbnails (
    canonical_path TEXT NOT NULL,
    max_side INTEGER NOT NULL,
    mtime_secs INTEGER NOT NULL,
    file_size INTEGER NOT NULL,
    width INTEGER NOT NULL,
    height INTEGER NOT NULL,
    png_bytes BLOB NOT NULL,
    last_used_epoch INTEGER NOT NULL DEFAULT (strftime('%s','now')),
    PRIMARY KEY (canonical_path, max_side)
);

CREATE INDEX IF NOT EXISTS idx_thumbnails_lru ON thumbnails(last_used_epoch ASC);

CREATE TABLE IF NOT EXISTS playback_positions (
    canonical_path TEXT PRIMARY KEY,
    position_ms INTEGER NOT NULL
);
"#;

pub struct SqliteFavoritesRepo {
    conn: Mutex<Connection>,
    db_path: Option<PathBuf>,
    lru_clock: AtomicI64,
    writes: AtomicUsize,
}

/// Keep database creation and WAL recovery off the desktop launch path.
#[derive(Debug)]
pub struct DeferredLibrary {
    path: PathBuf,
    repo: std::sync::OnceLock<Result<SqliteFavoritesRepo, String>>,
}
impl DeferredLibrary {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            repo: Default::default(),
        }
    }
    fn get(&self) -> DomainResult<&SqliteFavoritesRepo> {
        self.repo
            .get_or_init(|| SqliteFavoritesRepo::open(&self.path).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|e| AppError::Storage(e.clone()))
    }
}
impl FavoritesRepository for DeferredLibrary {
    fn is_favorite(&self, path: &Path) -> DomainResult<bool> {
        self.get()?.is_favorite(path)
    }
    fn toggle_favorite(&self, path: &Path, hash: Option<&str>) -> DomainResult<bool> {
        self.get()?.toggle_favorite(path, hash)
    }
    fn set_favorite(&self, path: &Path, value: bool, hash: Option<&str>) -> DomainResult<()> {
        self.get()?.set_favorite(path, value, hash)
    }
    fn list_favorites(&self) -> DomainResult<Vec<PathBuf>> {
        self.get()?.list_favorites()
    }
}
impl ThumbnailCache for DeferredLibrary {
    fn get_thumbnail(
        &self,
        path: &Path,
        stamp: i64,
        size: u64,
        side: u32,
    ) -> DomainResult<Option<CachedThumbnail>> {
        self.get()?.get_thumbnail(path, stamp, size, side)
    }
    fn put_thumbnail(
        &self,
        path: &Path,
        stamp: i64,
        size: u64,
        side: u32,
        thumb: &CachedThumbnail,
    ) -> DomainResult<()> {
        self.get()?.put_thumbnail(path, stamp, size, side, thumb)
    }
    fn prune_to_max_entries(&self, max: usize) -> DomainResult<usize> {
        self.get()?.prune_to_max_entries(max)
    }
}
impl PlaybackPositions for DeferredLibrary {
    fn playback_position(&self, path: &Path) -> DomainResult<Option<u64>> {
        self.get()?.playback_position(path)
    }
    fn set_playback_position(&self, path: &Path, position_ms: Option<u64>) -> DomainResult<()> {
        self.get()?.set_playback_position(path, position_ms)
    }
}

impl std::fmt::Debug for SqliteFavoritesRepo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteFavoritesRepo")
            .field("db_path", &self.db_path)
            .finish()
    }
}

fn current_epoch_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64)
}

impl SqliteFavoritesRepo {
    pub fn open(path: impl AsRef<Path>) -> DomainResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| AppError::Io {
                path: parent.to_path_buf(),
                reason: e.to_string(),
            })?;
        }
        let conn = Connection::open(path).map_err(|e| AppError::Storage(e.to_string()))?;
        let repo = Self {
            conn: Mutex::new(conn),
            db_path: Some(path.to_path_buf()),
            writes: AtomicUsize::new(0),
            lru_clock: AtomicI64::new(current_epoch_millis()),
        };
        repo.initialize(true)?;
        Ok(repo)
    }

    pub fn open_in_memory() -> DomainResult<Self> {
        let conn = Connection::open_in_memory().map_err(|e| AppError::Storage(e.to_string()))?;
        let repo = Self {
            conn: Mutex::new(conn),
            db_path: None,
            writes: AtomicUsize::new(0),
            lru_clock: AtomicI64::new(current_epoch_millis()),
        };
        repo.initialize(false)?;
        Ok(repo)
    }

    fn next_lru_stamp(&self) -> i64 {
        self.lru_clock.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn initialize(&self, enable_wal: bool) -> DomainResult<()> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .map_err(|e| AppError::Storage(e.to_string()))?;
        if enable_wal {
            conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
                .map_err(|e| AppError::Storage(e.to_string()))?;
        }
        conn.execute_batch(SCHEMA_V3)
            .map_err(|e| AppError::Storage(e.to_string()))?;
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version) VALUES (1), (2), (3)",
            [],
        )
        .map_err(|e| AppError::Storage(e.to_string()))?;

        let db_max: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(last_used_epoch), 0) FROM thumbnails;",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);
        let seed = db_max.max(current_epoch_millis());
        self.lru_clock.store(seed, Ordering::Release);
        Ok(())
    }

    pub fn journal_mode(&self) -> DomainResult<String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))
            .map_err(|e| AppError::Storage(e.to_string()))
    }

    pub fn schema_version(&self) -> DomainResult<i64> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        conn.query_row("SELECT MAX(version) FROM schema_migrations;", [], |row| {
            row.get(0)
        })
        .map_err(|e| AppError::Storage(e.to_string()))
    }
}

pub fn normalize_path_key(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    if cfg!(windows) {
        stripped.replace('/', "\\").to_ascii_lowercase()
    } else {
        stripped.to_string()
    }
}

fn set_favorite_with_conn(
    conn: &Connection,
    key: &str,
    display: &str,
    favorite: bool,
    quick_hash: Option<&str>,
) -> DomainResult<()> {
    if favorite {
        conn.execute(
            "INSERT INTO favorites (canonical_path, display_path, quick_hash)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(canonical_path) DO UPDATE SET
               display_path = excluded.display_path,
               quick_hash = COALESCE(excluded.quick_hash, favorites.quick_hash)",
            params![key, display, quick_hash],
        )
        .map_err(|e| AppError::Storage(e.to_string()))?;
    } else {
        conn.execute(
            "DELETE FROM favorites WHERE canonical_path = ?1",
            params![key],
        )
        .map_err(|e| AppError::Storage(e.to_string()))?;
    }
    Ok(())
}

impl FavoritesRepository for SqliteFavoritesRepo {
    fn is_favorite(&self, path: &Path) -> DomainResult<bool> {
        let key = normalize_path_key(path);
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM favorites WHERE canonical_path = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| AppError::Storage(e.to_string()))?;
        Ok(exists.is_some())
    }

    fn toggle_favorite(&self, path: &Path, quick_hash: Option<&str>) -> DomainResult<bool> {
        let key = normalize_path_key(path);
        let display = path.to_string_lossy().to_string();
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM favorites WHERE canonical_path = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| AppError::Storage(e.to_string()))?;
        let next = exists.is_none();
        set_favorite_with_conn(&conn, &key, &display, next, quick_hash)?;
        Ok(next)
    }

    fn set_favorite(
        &self,
        path: &Path,
        favorite: bool,
        quick_hash: Option<&str>,
    ) -> DomainResult<()> {
        let key = normalize_path_key(path);
        let display = path.to_string_lossy().to_string();
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        set_favorite_with_conn(&conn, &key, &display, favorite, quick_hash)
    }

    fn list_favorites(&self) -> DomainResult<Vec<PathBuf>> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        let mut stmt = conn
            .prepare(
                "SELECT display_path FROM favorites ORDER BY favorited_at DESC, display_path ASC",
            )
            .map_err(|e| AppError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| AppError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(PathBuf::from(
                r.map_err(|e| AppError::Storage(e.to_string()))?,
            ));
        }
        Ok(out)
    }
}

impl PlaybackPositions for SqliteFavoritesRepo {
    fn playback_position(&self, path: &Path) -> DomainResult<Option<u64>> {
        let key = normalize_path_key(path);
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        let position_ms: Option<i64> = conn
            .query_row(
                "SELECT position_ms FROM playback_positions WHERE canonical_path = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| AppError::Storage(e.to_string()))?;
        Ok(position_ms.map(|ms| ms.max(0) as u64))
    }

    fn set_playback_position(&self, path: &Path, position_ms: Option<u64>) -> DomainResult<()> {
        let key = normalize_path_key(path);
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        match position_ms {
            Some(ms) => conn.execute(
                "INSERT INTO playback_positions (canonical_path, position_ms) VALUES (?1, ?2)
                 ON CONFLICT(canonical_path) DO UPDATE SET position_ms = excluded.position_ms",
                params![key, ms as i64],
            ),
            None => conn.execute(
                "DELETE FROM playback_positions WHERE canonical_path = ?1",
                params![key],
            ),
        }
        .map_err(|e| AppError::Storage(e.to_string()))?;
        Ok(())
    }
}

impl ThumbnailCache for SqliteFavoritesRepo {
    fn get_thumbnail(
        &self,
        path: &Path,
        mtime_secs: i64,
        file_size: u64,
        max_side: u32,
    ) -> DomainResult<Option<CachedThumbnail>> {
        let key = normalize_path_key(path);
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        let row: Option<(u32, u32, Vec<u8>)> = conn
            .query_row(
                "SELECT width, height, png_bytes FROM thumbnails
                 WHERE canonical_path = ?1 AND max_side = ?2 AND mtime_secs = ?3 AND file_size = ?4",
                params![key, max_side, mtime_secs, file_size as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| AppError::Storage(e.to_string()))?;

        if let Some((width, height, png_bytes)) = row {
            let stamp = self.next_lru_stamp();
            let _ = conn.execute(
                "UPDATE thumbnails SET last_used_epoch = ?3
                 WHERE canonical_path = ?1 AND max_side = ?2",
                params![key, max_side, stamp],
            );
            Ok(Some(CachedThumbnail {
                width,
                height,
                png_bytes,
            }))
        } else {
            Ok(None)
        }
    }

    fn put_thumbnail(
        &self,
        path: &Path,
        mtime_secs: i64,
        file_size: u64,
        max_side: u32,
        thumb: &CachedThumbnail,
    ) -> DomainResult<()> {
        let key = normalize_path_key(path);
        let stamp = self.next_lru_stamp();
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        conn.execute(
            "INSERT INTO thumbnails (canonical_path, max_side, mtime_secs, file_size, width, height, png_bytes, last_used_epoch)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(canonical_path, max_side) DO UPDATE SET
               mtime_secs = excluded.mtime_secs,
               file_size = excluded.file_size,
               width = excluded.width,
               height = excluded.height,
               png_bytes = excluded.png_bytes,
               last_used_epoch = excluded.last_used_epoch",
            params![
                key,
                max_side,
                mtime_secs,
                file_size as i64,
                thumb.width,
                thumb.height,
                thumb.png_bytes,
                stamp
            ],
        )
        .map_err(|e| AppError::Storage(e.to_string()))?;
        // The legacy mtime_secs column stores an opaque nanosecond stamp.
        // Old second-resolution entries miss once and are replaced on demand.
        if self
            .writes
            .fetch_add(1, Ordering::Relaxed)
            .is_multiple_of(64)
        {
            conn.execute(
                "DELETE FROM thumbnails WHERE rowid IN (
                SELECT id FROM (
                    SELECT rowid AS id, SUM(length(png_bytes)) OVER recent AS bytes,
                    ROW_NUMBER() OVER recent AS n FROM thumbnails
                    WINDOW recent AS (ORDER BY last_used_epoch DESC, rowid DESC)
                ) WHERE bytes > 268435456 OR n > 10000
            )",
                [],
            )
            .map_err(|e| AppError::Storage(e.to_string()))?;
        }
        Ok(())
    }

    fn prune_to_max_entries(&self, max_entries: usize) -> DomainResult<usize> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Storage("sqlite mutex poisoned".into()))?;
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM thumbnails;", [], |r| r.get(0))
            .map_err(|e| AppError::Storage(e.to_string()))?;
        if (total as usize) <= max_entries {
            return Ok(0);
        }
        let excess = total - max_entries as i64;
        let deleted = conn
            .execute(
                "DELETE FROM thumbnails WHERE rowid IN (
                    SELECT rowid FROM thumbnails ORDER BY last_used_epoch ASC, rowid ASC LIMIT ?1
                 )",
                params![excess],
            )
            .map_err(|e| AppError::Storage(e.to_string()))?;
        Ok(deleted)
    }
}
