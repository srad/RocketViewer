#![cfg_attr(
    all(windows, feature = "rune-ui", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod cli;
#[cfg(feature = "rune-ui")]
mod icons;
#[cfg(feature = "rune-ui")]
mod offer;
mod paths;
#[cfg(feature = "rune-ui")]
mod playback;
mod rune_compat;
mod self_test;
#[cfg(feature = "rune-ui")]
mod theme;

use clap::Parser;
use cli::CliArgs;
use paths::AppPaths;
use rv_app::{AppCommand, SessionController};
use rv_codecs::CodecRegistry;
use rv_domain::{FavoritesRepository, PlatformShell, ViewportRenderer};
use rv_i18n::FluentLocalizer;
use rv_logging::{init_logging, LoggingConfig};
use rv_platform::{FsDirectoryNavigator, SystemPlatformShell};
#[cfg(not(feature = "rune-ui"))]
use rv_render_wgpu::SoftwareReferenceRenderer;
use rv_store::TomlConfigStore;
use std::process::ExitCode;
use std::sync::Arc;

#[cfg(feature = "rune-ui")]
const APP_ICON: &[u8] = include_bytes!("../assets/rocketviewer-256.png");

fn main() -> ExitCode {
    let args = CliArgs::parse();

    if args.self_test {
        return match self_test::run_self_test() {
            Ok(lines) => {
                for line in lines {
                    println!("{line}");
                }
                println!(
                    "RocketViewer v{} 12-stage self-test PASSED.",
                    env!("CARGO_PKG_VERSION")
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("[FAIL] RocketViewer self-test failed: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let app_paths = AppPaths::resolve();
    // Windows starts the chosen app after its default app dialog. A window is already open.
    #[cfg(feature = "rune-ui")]
    if args
        .file
        .as_deref()
        .is_some_and(|file| offer::is_sample(file, &app_paths.data_dir))
    {
        return ExitCode::SUCCESS;
    }
    let cfg_store = TomlConfigStore::new(&app_paths.config_file);
    let mut config = cfg_store.load_or_default();
    #[cfg(feature = "rune-ui")]
    if config.single_instance
        && !args.needs_own_process()
        && rune_compat::native::running_window_takes_over(&app_paths.data_dir)
    {
        return ExitCode::SUCCESS;
    }

    if let Some(level) = &args.log_level {
        config.log_level = level.clone();
    }
    if let Some(theme) = args.parsed_theme() {
        config.theme = theme;
    }

    let mut log_cfg = LoggingConfig::new(&app_paths.log_dir);
    log_cfg.default_level = config.log_level.clone();
    let _log_guard = match init_logging(&log_cfg) {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("warning: logging initialization failed: {e}");
            None
        }
    };

    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting RocketViewer");

    let preferred_locale = args.locale.as_deref().or(config.locale.as_deref());
    let mut localizer = match preferred_locale {
        Some(l) => FluentLocalizer::new(Some(l)),
        None => FluentLocalizer::from_system_locale(),
    }
    .expect("embedded Fluent bundles are valid");
    localizer.set_pseudo_mode(args.pseudo_l10n);

    let codecs = CodecRegistry::with_defaults();
    #[cfg(feature = "rune-ui")]
    let codecs = {
        let mut registry = codecs;
        registry.register_video_decoder(Arc::new(playback::Probe));
        registry
    };
    let codecs = Arc::new(codecs);
    let favorites_repo = Arc::new(rv_store::favorites::DeferredLibrary::new(
        app_paths.library_db.clone(),
    ));

    #[cfg(feature = "rune-ui")]
    let (renderer_box, shared_frame): (
        Box<dyn ViewportRenderer>,
        rune_compat::native::SharedFrameHandle,
    ) = {
        let (renderer, shared) = rune_compat::native::RunePixelsRenderer::new();
        (Box::new(renderer), shared)
    };

    #[cfg(not(feature = "rune-ui"))]
    let renderer_box: Box<dyn ViewportRenderer> = Box::new(SoftwareReferenceRenderer::new());

    let mut controller = SessionController::new(
        config,
        Arc::clone(&codecs),
        Box::new(FsDirectoryNavigator::new()),
        Arc::clone(&favorites_repo) as Arc<dyn FavoritesRepository>,
        Arc::new(SystemPlatformShell) as Arc<dyn PlatformShell>,
        Box::new(localizer),
        renderer_box,
        Some(cfg_store),
    )
    .with_log_dir(app_paths.log_dir.clone())
    .with_data_dir(app_paths.data_dir.clone());

    #[cfg(feature = "rune-ui")]
    if !args.info {
        rune_compat::native::launch_rune_window(
            controller,
            shared_frame,
            codecs,
            favorites_repo.clone(),
            favorites_repo,
            args.file,
        );
        return ExitCode::SUCCESS;
    }

    if let Some(target) = args.file {
        if target.is_dir() {
            controller.dispatch(AppCommand::LibraryOpenFolder(target));
        } else {
            controller.dispatch(AppCommand::OpenPath(target));
        }
    }

    if args.info {
        println!("Title:  {}", controller.state.window_title());
        println!("Footer: {}", controller.format_footer_summary());
        if let Some(notice) = &controller.state.last_notice {
            eprintln!("Notice: {} ({:?})", notice.message_key, notice.detail);
            if notice.is_error {
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }

    #[cfg(not(feature = "rune-ui"))]
    {
        println!("RocketViewer v{}", env!("CARGO_PKG_VERSION"));
        println!("Title:  {}", controller.state.window_title());
        println!("Footer: {}", controller.format_footer_summary());
        rune_compat::print_rune_enable_hint();
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_all_flags_cleanly_and_rejects_invalid_theme() {
        let parsed = CliArgs::parse_from([
            "rocketviewer",
            "photo.jpg",
            "--info",
            "--log-level",
            "debug",
            "--locale",
            "fr-FR",
            "--theme",
            "dark",
            "--pseudo-l10n",
        ]);
        assert_eq!(parsed.file.as_ref().unwrap().to_str(), Some("photo.jpg"));
        assert!(parsed.info);
        assert_eq!(parsed.log_level.as_deref(), Some("debug"));
        assert_eq!(parsed.locale.as_deref(), Some("fr-FR"));
        assert_eq!(parsed.parsed_theme(), Some(rv_domain::ThemeMode::Dark));
        assert!(parsed.pseudo_l10n);

        assert!(CliArgs::try_parse_from(["rocketviewer", "--theme", "neon"]).is_err());
    }

    #[cfg(feature = "rune-ui")]
    #[test]
    fn only_plain_starts_can_be_handed_to_a_running_window() {
        let own = |args: &str| {
            let args = format!("rocketviewer {args}");
            CliArgs::parse_from(args.split_whitespace()).needs_own_process()
        };
        assert!(!own("") && !own("photo.jpg"));
        for option in [
            "--info",
            "--pseudo-l10n",
            "--theme dark",
            "--locale fr-FR",
            "--log-level debug",
        ] {
            assert!(own(&format!("photo.jpg {option}")), "{option}");
        }
    }

    #[test]
    fn app_paths_resolve_to_rocketviewer_subfolders() {
        let paths = AppPaths::resolve();
        assert!(paths.config_file.ends_with("config.toml"));
        assert!(paths.data_dir.ends_with("RocketViewer"));
        assert!(paths.library_db.ends_with("library.db"));
        assert!(paths.log_dir.ends_with("logs"));
    }

    #[test]
    fn built_in_12_stage_self_test_passes_end_to_end() {
        let report = self_test::run_self_test().expect("12-stage self-test should pass");
        assert_eq!(report.len(), 12);
        assert!(report.iter().all(|line| line.starts_with("[PASS ")));
    }
}
