//! CPU release benchmark. Run with a local image, using an isolated folder.
use rv_app::{AppCommand, LibraryEntry, LibraryState, SessionController};
use rv_codecs::CodecRegistry;
use rv_i18n::FluentLocalizer;
use rv_platform::{FsDirectoryNavigator, MockPlatformShell};
use rv_render_wgpu::SoftwareReferenceRenderer;
use rv_store::{AppConfig, SqliteFavoritesRepo};
use std::{path::PathBuf, sync::Arc, time::Instant};

fn main() {
    let path = PathBuf::from(std::env::args_os().nth(1).expect("image path"));
    let codecs = Arc::new(CodecRegistry::with_defaults());
    let mut ctrl = SessionController::new(
        AppConfig::default(),
        codecs.clone(),
        Box::new(FsDirectoryNavigator::new()),
        Arc::new(SqliteFavoritesRepo::open_in_memory().unwrap()),
        Arc::new(MockPlatformShell::new(false)),
        Box::new(FluentLocalizer::new(Some("en-US")).unwrap()),
        Box::new(SoftwareReferenceRenderer::new()),
        None,
    );
    ctrl.dispatch(AppCommand::OpenPath(path.clone()));
    assert!(ctrl.state.active_media.is_some());
    let mut library = LibraryState::new(256);
    library.entries = (0..10_000)
        .map(|i| {
            let file_name = format!("Photo-{i:05}.jpg");
            LibraryEntry {
                path: PathBuf::from(&file_name),
                file_name,
                file_size: 0,
                modified_epoch_nanos: 0,
                format: rv_domain::ImageFormatKind::Jpeg,
                is_favorite: false,
            }
        })
        .collect();
    let (wake, ready) = std::sync::mpsc::channel();
    let wake = Arc::new(move || {
        let _ = wake.send(());
    });
    for case in [
        "decode",
        "cached_dispatch",
        "histogram",
        "zoom_1000_steps",
        "filter_10k",
        "async_cached_ready",
    ] {
        if case == "async_cached_ready" {
            ctrl.enable_async(wake.clone(), || Box::new(FsDirectoryNavigator::new()));
        }
        let mut times = Vec::new();
        for sample in 0..100 {
            let start = Instant::now();
            match case {
                "decode" => {
                    std::hint::black_box(codecs.decode_file(&path).unwrap());
                }
                "cached_dispatch" => ctrl.dispatch(AppCommand::OpenPath(path.clone())),
                "zoom_1000_steps" => {
                    for i in 0..1000 {
                        ctrl.dispatch(AppCommand::ZoomAt {
                            factor: if i % 2 == 0 { 1.15 } else { 1. / 1.15 },
                            cursor_nx: 0.35,
                            cursor_ny: 0.65,
                            viewport_w: 1360.,
                            viewport_h: 840.,
                            dpi_scale: 1.,
                        });
                        std::hint::black_box(ctrl.state.zoom);
                    }
                }
                "filter_10k" => {
                    library.search_query = format!("{sample:02}");
                    library.reindex();
                    std::hint::black_box(&library.indices);
                }
                "async_cached_ready" => {
                    ctrl.dispatch(AppCommand::OpenPath(path.clone()));
                    while ctrl.state.is_loading {
                        ready
                            .recv_timeout(std::time::Duration::from_secs(5))
                            .unwrap();
                        ctrl.poll_background();
                    }
                    assert!(ctrl.state.last_notice.is_none());
                }
                "histogram" => {
                    ctrl.dispatch(AppCommand::ToggleInspector);
                    assert!(ctrl.state.active_histogram.is_some());
                    ctrl.dispatch(AppCommand::ToggleInspector);
                }
                _ => unreachable!(),
            }
            times.push(start.elapsed().as_micros());
        }
        times.sort_unstable();
        println!(
            "{case} us P50={} P95={} P99={}",
            times[49], times[94], times[98]
        );
    }
}
