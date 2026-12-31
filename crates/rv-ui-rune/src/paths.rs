use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub config_file: PathBuf,
    pub data_dir: PathBuf,
    pub library_db: PathBuf,
    pub log_dir: PathBuf,
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl AppPaths {
    pub fn resolve() -> Self {
        let home = non_empty_env_path("HOME");

        let config_root = non_empty_env_path("APPDATA")
            .or_else(|| non_empty_env_path("XDG_CONFIG_HOME"))
            .or_else(|| home.as_ref().map(|h| h.join(".config")))
            .unwrap_or_else(|| std::env::temp_dir().join("RocketViewerConfig"));

        let data_root = non_empty_env_path("LOCALAPPDATA")
            .or_else(|| non_empty_env_path("XDG_DATA_HOME"))
            .or_else(|| home.as_ref().map(|h| h.join(".local").join("share")))
            .unwrap_or_else(|| std::env::temp_dir().join("RocketViewerData"));

        let data_dir = data_root.join("RocketViewer");
        Self {
            config_file: config_root.join("RocketViewer").join("config.toml"),
            library_db: data_dir.join("library.db"),
            log_dir: data_dir.join("logs"),
            data_dir,
        }
    }
}
