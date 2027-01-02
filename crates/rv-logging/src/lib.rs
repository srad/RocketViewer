use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use thiserror::Error;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::reload;
use tracing_subscriber::Registry;

pub const DEFAULT_LOG_PREFIX: &str = "rocketviewer";
pub const DEFAULT_MAX_LOG_FILES: usize = 7;

type ReloadFn = Arc<dyn Fn(&str) -> Result<(), LoggingError> + Send + Sync>;

static LOGGING_INITIALIZED: AtomicBool = AtomicBool::new(false);
static GLOBAL_RELOADER: OnceLock<ReloadFn> = OnceLock::new();

#[derive(Debug, Error)]
pub enum LoggingError {
    #[error("invalid log filter directive '{directive}': {source}")]
    InvalidFilter {
        directive: String,
        #[source]
        source: tracing_subscriber::filter::ParseError,
    },
    #[error("failed to create log directory '{path}': {source}")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to open the log file: {0}")]
    OpenFile(#[from] tracing_appender::rolling::InitError),
    #[error("failed to reload log filter: {0}")]
    ReloadFailed(String),
}

#[derive(Debug, Clone)]
pub struct LoggingConfig {
    pub log_dir: PathBuf,
    pub file_prefix: String,
    pub default_level: String,
    pub max_retained_files: usize,
    pub log_to_stderr: bool,
    pub install_panic_hook: bool,
}

impl LoggingConfig {
    pub fn new(log_dir: impl Into<PathBuf>) -> Self {
        Self {
            log_dir: log_dir.into(),
            file_prefix: DEFAULT_LOG_PREFIX.to_string(),
            default_level: "info".to_string(),
            max_retained_files: DEFAULT_MAX_LOG_FILES,
            log_to_stderr: cfg!(debug_assertions),
            install_panic_hook: true,
        }
    }
}

pub struct LogGuard {
    _file_guard: Option<WorkerGuard>,
    log_dir: PathBuf,
    reloader: Option<ReloadFn>,
}

impl std::fmt::Debug for LogGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogGuard")
            .field("log_dir", &self.log_dir)
            .field("has_reloader", &self.reloader.is_some())
            .finish()
    }
}

impl LogGuard {
    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    pub fn reload_level(&self, directive: &str) -> Result<(), LoggingError> {
        let _ = build_env_filter(directive, None)?;
        if let Some(ref reloader) = self.reloader {
            reloader(directive)
        } else {
            Err(LoggingError::ReloadFailed(
                "no active rv-logging reloader available".into(),
            ))
        }
    }
}

pub fn build_env_filter(
    default_directive: &str,
    rust_log_override: Option<&str>,
) -> Result<EnvFilter, LoggingError> {
    let raw = match rust_log_override {
        Some(v) if !v.trim().is_empty() => v.trim(),
        _ => default_directive.trim(),
    };
    EnvFilter::try_new(raw).map_err(|source| LoggingError::InvalidFilter {
        directive: raw.to_string(),
        source,
    })
}

/// The date in `rocketviewer.2027-01-01.log` or in the older `rocketviewer.log.2027-01-01`.
fn log_date<'a>(name: &'a str, file_prefix: &str) -> Option<&'a str> {
    let rest = name.strip_prefix(file_prefix)?.strip_prefix('.')?;
    let date = rest
        .strip_suffix(".log")
        .or_else(|| rest.strip_prefix("log."))?;
    (date.len() == 10 && date.bytes().all(|b| b.is_ascii_digit() || b == b'-')).then_some(date)
}

/// Keep the newest `keep_count` daily logs. Other files in the folder stay untouched.
pub fn prune_old_logs(
    log_dir: &Path,
    file_prefix: &str,
    keep_count: usize,
) -> std::io::Result<usize> {
    if !log_dir.exists() {
        return Ok(0);
    }

    let mut matching: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(log_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Some(date) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| log_date(n, file_prefix))
        {
            matching.push((date.to_string(), path));
        }
    }

    matching.sort_by(|a, b| a.0.cmp(&b.0));

    if matching.len() <= keep_count {
        return Ok(0);
    }

    let to_remove = matching.len() - keep_count;
    let mut removed = 0;
    for (_, path) in matching.into_iter().take(to_remove) {
        if fs::remove_file(path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

pub fn init_logging(config: &LoggingConfig) -> Result<LogGuard, LoggingError> {
    fs::create_dir_all(&config.log_dir).map_err(|source| LoggingError::CreateDir {
        path: config.log_dir.clone(),
        source,
    })?;

    let _ = prune_old_logs(
        &config.log_dir,
        &config.file_prefix,
        config.max_retained_files,
    );

    let rust_log = std::env::var("RUST_LOG").ok();
    let filter = build_env_filter(&config.default_level, rust_log.as_deref())?;

    if LOGGING_INITIALIZED.load(Ordering::Acquire) {
        return Ok(LogGuard {
            _file_guard: None,
            log_dir: config.log_dir.clone(),
            reloader: GLOBAL_RELOADER.get().cloned(),
        });
    }

    let (filter_layer, reload_handle) = reload::Layer::new(filter);

    let file_appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(&config.file_prefix)
        .filename_suffix("log")
        .build(&config.log_dir)?;
    let (non_blocking, file_guard) = tracing_appender::non_blocking(file_appender);

    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(non_blocking)
        .with_ansi(false)
        .with_target(true)
        .with_thread_ids(true);

    let installed = if config.log_to_stderr {
        let stderr_layer = tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .with_target(true);
        let subscriber = Registry::default()
            .with(filter_layer)
            .with(file_layer)
            .with(stderr_layer);
        tracing::subscriber::set_global_default(subscriber).is_ok()
    } else {
        let subscriber = Registry::default().with(filter_layer).with(file_layer);
        tracing::subscriber::set_global_default(subscriber).is_ok()
    };

    if installed {
        let _ = tracing_log::LogTracer::init();
        LOGGING_INITIALIZED.store(true, Ordering::Release);
        if config.install_panic_hook {
            install_panic_hook();
        }
        let reloader: ReloadFn = Arc::new(move |directive: &str| {
            let next = build_env_filter(directive, None)?;
            reload_handle
                .reload(next)
                .map_err(|e| LoggingError::ReloadFailed(e.to_string()))
        });
        let _ = GLOBAL_RELOADER.set(Arc::clone(&reloader));
        Ok(LogGuard {
            _file_guard: Some(file_guard),
            log_dir: config.log_dir.clone(),
            reloader: Some(reloader),
        })
    } else {
        drop(file_guard);
        Ok(LogGuard {
            _file_guard: None,
            log_dir: config.log_dir.clone(),
            reloader: GLOBAL_RELOADER.get().cloned(),
        })
    }
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let location = panic_info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let payload = if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".to_string()
        };
        tracing::error!(panic_location = %location, panic_payload = %payload, "unhandled panic");
        default_hook(panic_info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn filter_and_pruning_and_init_reload_work() {
        assert!(build_env_filter("info", Some("debug"))
            .unwrap()
            .to_string()
            .contains("debug"));
        assert!(build_env_filter("not[valid===", None).is_err());

        let dir = tempdir().unwrap();
        // Older versions put the date behind the extension.
        let name = |day: u32| match day {
            ..=5 => format!("rocketviewer.log.2026-12-{day:02}"),
            _ => format!("rocketviewer.2026-12-{day:02}.log"),
        };
        for day in 1..=10 {
            fs::write(dir.path().join(name(day)), "x").unwrap();
        }
        for other in ["keep.txt", "rocketviewer.notes.log"] {
            fs::write(dir.path().join(other), "x").unwrap();
        }
        assert_eq!(
            prune_old_logs(dir.path(), DEFAULT_LOG_PREFIX, 7).unwrap(),
            3
        );
        for day in 1..=10 {
            assert_eq!(dir.path().join(name(day)).exists(), day > 3, "{day}");
        }
        assert!(dir.path().join("keep.txt").exists());
        assert!(dir.path().join("rocketviewer.notes.log").exists());

        let log_dir = dir.path().join("logs");
        let mut cfg = LoggingConfig::new(&log_dir);
        cfg.log_to_stderr = false;
        cfg.install_panic_hook = false;
        let guard = init_logging(&cfg).unwrap();
        assert_eq!(guard.log_dir(), log_dir.as_path());
        let files: Vec<_> = fs::read_dir(&log_dir).unwrap().flatten().collect();
        assert_eq!(files.len(), 1);
        let file_name = files[0].file_name();
        assert!(log_date(file_name.to_str().unwrap(), DEFAULT_LOG_PREFIX).is_some());
        assert_eq!(files[0].path().extension().unwrap(), "log");
        guard.reload_level("debug").unwrap();
        assert!(guard.reload_level("bad[[directive").is_err());

        // Second initialization in same process reuses shared reloader cleanly
        let second = init_logging(&cfg).unwrap();
        second.reload_level("info").unwrap();
    }
}
