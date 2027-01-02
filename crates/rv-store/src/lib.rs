pub mod config;
pub mod favorites;

pub use config::{AppConfig, TomlConfigStore};
pub use favorites::{normalize_path_key, SqliteFavoritesRepo};

#[cfg(test)]
mod tests {
    use super::*;
    use rv_domain::{
        BackdropMode, CachedThumbnail, FavoritesRepository, PlaybackPositions, ThemeMode,
        ThumbnailCache,
    };
    use std::path::Path;
    use std::sync::Arc;
    use tempfile::tempdir;

    #[test]
    fn deferred_library_opens_only_on_first_use() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("lazy.db");
        let repo = favorites::DeferredLibrary::new(path.clone());
        assert!(!path.exists());
        assert!(repo.list_favorites().unwrap().is_empty());
        assert!(path.is_file());
    }

    #[test]
    fn playback_positions_are_added_to_existing_libraries() {
        let dir = tempdir().unwrap();
        let (db, video) = (dir.path().join("library.db"), dir.path().join("a.mp4"));
        let repo = SqliteFavoritesRepo::open(&db).unwrap();
        repo.toggle_favorite(&video, None).unwrap();
        drop(repo);
        // Schema version 2 had everything except the positions.
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch(
                "DROP TABLE playback_positions; DELETE FROM schema_migrations WHERE version = 3;",
            )
            .unwrap();

        let repo = SqliteFavoritesRepo::open(&db).unwrap();
        assert_eq!(repo.schema_version().unwrap(), 3);
        assert!(repo.is_favorite(&video).unwrap());
        for position in [None, Some(61_500), Some(9_000), None] {
            repo.set_playback_position(&video, position).unwrap();
            assert_eq!(repo.playback_position(&video).unwrap(), position);
        }
    }

    #[test]
    fn sqlite_wal_favorites_and_thumbnail_cache_lru() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("library.db");
        let repo = Arc::new(SqliteFavoritesRepo::open(&db_path).unwrap());
        assert_eq!(repo.journal_mode().unwrap().to_ascii_lowercase(), "wal");
        assert_eq!(repo.schema_version().unwrap(), 3);

        let p1 = dir.path().join("a.jpg");
        assert!(repo.toggle_favorite(&p1, Some("h1")).unwrap());
        assert!(repo.is_favorite(&p1).unwrap());

        let thumb = CachedThumbnail {
            width: 128,
            height: 96,
            png_bytes: vec![1, 2, 3, 4],
        };
        for i in 0..5 {
            let p = dir.path().join(format!("thumb_{i}.png"));
            repo.put_thumbnail(&p, 1000, 500, 256, &thumb).unwrap();
        }
        assert_eq!(
            repo.get_thumbnail(&dir.path().join("thumb_2.png"), 1000, 500, 256)
                .unwrap()
                .unwrap(),
            thumb
        );
        assert!(repo
            .get_thumbnail(&dir.path().join("thumb_2.png"), 9999, 500, 256)
            .unwrap()
            .is_none());
        // Refresh thumb_0 in the same second so it survives LRU eviction over thumb_1 and thumb_3
        assert!(repo
            .get_thumbnail(&dir.path().join("thumb_0.png"), 1000, 500, 256)
            .unwrap()
            .is_some());
        assert_eq!(repo.prune_to_max_entries(3).unwrap(), 2);
        assert!(repo
            .get_thumbnail(&dir.path().join("thumb_0.png"), 1000, 500, 256)
            .unwrap()
            .is_some());
        assert!(repo
            .get_thumbnail(&dir.path().join("thumb_1.png"), 1000, 500, 256)
            .unwrap()
            .is_none());
    }

    #[test]
    fn toml_config_roundtrip_and_corrupt_recovery() {
        let dir = tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let store = TomlConfigStore::new(&cfg_path);
        assert_eq!(store.load_or_default(), AppConfig::default());

        let custom = AppConfig {
            theme: ThemeMode::Dark,
            locale: Some("fr-FR".into()),
            wrap_navigation: false,
            log_level: "debug".into(),
            prefetch_budget_mb: 1024,
            vram_tile_budget_mb: 768,
            default_backdrop: BackdropMode::Light,
            confirm_delete: true,
            jpeg_save_quality: 96,
            auto_hide_chrome_ms: 4000,
            library_thumb_size: 192,
            video_default_volume_pct: 65,
            video_muted: true,
            video_loop: true,
            single_instance: false,
            animate_zoom: false,
        };
        store.save(&custom).unwrap();
        assert_eq!(store.load_or_default(), custom);

        std::fs::write(
            &cfg_path,
            "jpeg_save_quality = 0\nvideo_default_volume_pct = 200\nlibrary_thumb_size = 4\n",
        )
        .unwrap();
        let clamped = store.load_or_default();
        assert_eq!(clamped.jpeg_save_quality, 1);
        assert_eq!(clamped.video_default_volume_pct, 100);
        assert_eq!(clamped.library_thumb_size, 64);
        // Files from older versions lack these settings.
        assert!(clamped.single_instance && clamped.animate_zoom && !clamped.video_loop);

        std::fs::write(&cfg_path, "invalid = [toml").unwrap();
        assert_eq!(store.load_or_default(), AppConfig::default());
        assert_eq!(store.path(), Path::new(&cfg_path));
    }

    #[test]
    fn concurrent_toggle_favorite_is_atomic_and_relative_config_save_works() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("concurrent.db");
        let repo = Arc::new(SqliteFavoritesRepo::open(&db_path).unwrap());
        let target = dir.path().join("shared.png");
        std::fs::write(&target, b"img").unwrap();

        // Even number of concurrent toggles (4 threads x 20 = 80 toggles) ends at false
        let mut handles = Vec::new();
        for _ in 0..4 {
            let repo_c = Arc::clone(&repo);
            let target_c = target.clone();
            handles.push(std::thread::spawn(move || {
                for _ in 0..20 {
                    let _ = repo_c.toggle_favorite(&target_c, None).unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert!(!repo.is_favorite(&target).unwrap());

        // Relative-path save with empty parent directory works safely
        let rel_name = format!("rv_rel_cfg_test_{}.toml", std::process::id());
        let rel_path = std::path::PathBuf::from(&rel_name);
        let store = TomlConfigStore::new(&rel_path);
        let save_res = store.save(&AppConfig::default());
        let _ = std::fs::remove_file(&rel_path);
        save_res.unwrap();
    }
}
