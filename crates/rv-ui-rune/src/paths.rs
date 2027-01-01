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
        Self::for_executable(std::env::current_exe().ok().as_deref())
    }

    fn for_executable(exe: Option<&std::path::Path>) -> Self {
        if let Some(dir) = exe.and_then(std::path::Path::parent) {
            if dir.join("RocketViewer.portable").is_file() {
                let data_dir = dir.join("data");
                return Self {
                    config_file: data_dir.join("config.toml"),
                    library_db: data_dir.join("library.db"),
                    log_dir: data_dir.join("logs"),
                    data_dir,
                };
            }
        }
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

#[test]
fn portable_storage_follows_the_executable_only_with_a_marker() {
    let root = tempfile::tempdir().unwrap();
    let exe = root.path().join("rocketviewer");
    let data = root.path().join("data");
    assert_ne!(AppPaths::for_executable(Some(&exe)).data_dir, data);
    std::fs::write(root.path().join("RocketViewer.portable"), b"").unwrap();
    let paths = AppPaths::for_executable(Some(&exe));
    assert_eq!(paths.config_file, data.join("config.toml"));
    assert_eq!(paths.library_db, data.join("library.db"));
    assert_eq!(paths.log_dir, data.join("logs"));
    assert_eq!(paths.data_dir, data);
}
