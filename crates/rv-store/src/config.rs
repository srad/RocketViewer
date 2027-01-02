use rv_domain::{AppError, BackdropMode, DomainResult, ThemeMode};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub locale: Option<String>,
    pub wrap_navigation: bool,
    pub log_level: String,
    pub prefetch_budget_mb: usize,
    pub vram_tile_budget_mb: usize,
    pub default_backdrop: BackdropMode,
    pub confirm_delete: bool,
    pub jpeg_save_quality: u8,
    pub auto_hide_chrome_ms: u32,
    pub library_thumb_size: u32,
    pub video_default_volume_pct: u8,
    pub video_muted: bool,
    pub video_loop: bool,
    pub single_instance: bool,
    pub animate_zoom: bool,
}

impl AppConfig {
    pub fn sanitized(mut self) -> Self {
        self.prefetch_budget_mb = self.prefetch_budget_mb.clamp(16, 16_384);
        self.vram_tile_budget_mb = self.vram_tile_budget_mb.clamp(16, 16_384);
        self.jpeg_save_quality = self.jpeg_save_quality.clamp(1, 100);
        self.auto_hide_chrome_ms = self.auto_hide_chrome_ms.clamp(250, 60_000);
        self.library_thumb_size = self.library_thumb_size.clamp(64, 1024);
        self.video_default_volume_pct = self.video_default_volume_pct.min(100);
        if self.log_level.trim().is_empty() {
            self.log_level = "info".to_string();
        }
        self
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            locale: None,
            wrap_navigation: true,
            log_level: "info".to_string(),
            prefetch_budget_mb: 512,
            vram_tile_budget_mb: 512,
            default_backdrop: BackdropMode::Checkerboard,
            confirm_delete: false,
            jpeg_save_quality: 92,
            auto_hide_chrome_ms: 2500,
            library_thumb_size: 256,
            video_default_volume_pct: 80,
            video_muted: true,
            video_loop: false,
            single_instance: true,
            animate_zoom: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TomlConfigStore {
    path: PathBuf,
}

impl TomlConfigStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load_or_default(&self) -> AppConfig {
        if !self.path.exists() {
            return AppConfig::default();
        }
        match fs::read_to_string(&self.path) {
            Ok(raw) => match toml::from_str::<AppConfig>(&raw) {
                Ok(cfg) => cfg.sanitized(),
                Err(e) => {
                    tracing::warn!(
                        path = %self.path.display(),
                        error = %e,
                        "corrupt config.toml detected; falling back to defaults"
                    );
                    AppConfig::default()
                }
            },
            Err(e) => {
                tracing::warn!(
                    path = %self.path.display(),
                    error = %e,
                    "unable to read config.toml; falling back to defaults"
                );
                AppConfig::default()
            }
        }
    }

    pub fn save(&self, config: &AppConfig) -> DomainResult<()> {
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if parent != Path::new(".") {
            fs::create_dir_all(parent).map_err(|e| AppError::Io {
                path: parent.to_path_buf(),
                reason: e.to_string(),
            })?;
        }
        let serialized = toml::to_string_pretty(config)
            .map_err(|e| AppError::Storage(format!("failed to serialize config: {e}")))?;

        let fail = |e: std::io::Error| AppError::Io {
            path: self.path.clone(),
            reason: e.to_string(),
        };
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(fail)?;
        tmp.write_all(serialized.as_bytes()).map_err(fail)?;
        tmp.as_file().sync_all().map_err(fail)?;
        tmp.persist(&self.path).map_err(|e| fail(e.error))?;
        Ok(())
    }
}
