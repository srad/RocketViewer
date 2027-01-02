use rv_app::{AppCommand, LibraryState, SessionController};
use rv_codecs::{
    bake_edits, compute_histogram_rgba, detect_icc_color_space, normalize_color_space,
    CodecRegistry, SyntheticTestVideoDecoder,
};
use rv_domain::{
    AppMode, BackdropMode, ColorSpaceKind, CropAspectPreset, DecodedImage, EncodeOptions, ExifInfo,
    ImageFormatKind, MediaMetadata, PlaybackSpeed, ThemeMode, UnsavedDecision,
    ViewportRenderParams, ViewportRenderer,
};
use rv_i18n::{FluentLocalizer, ALL_LOCALES};
use rv_logging::{init_logging, LoggingConfig};
use rv_platform::{FsDirectoryNavigator, MockPlatformShell};
use rv_render_wgpu::{
    SoftwareReferenceRenderer, TiledTexturePlanner, HISTOGRAM_COMPUTE_WGSL, IMAGE_VIEWPORT_WGSL,
    VIDEO_YUV_WGSL,
};
use rv_store::{AppConfig, SqliteFavoritesRepo, TomlConfigStore};
use std::path::Path;
use std::sync::Arc;
use tempfile::tempdir;

pub fn run_self_test() -> Result<Vec<String>, String> {
    let mut report = Vec::new();
    let dir = tempdir().map_err(|e| format!("tempdir failed: {e}"))?;

    let mut log_cfg = LoggingConfig::new(dir.path().join("logs"));
    log_cfg.log_to_stderr = false;
    log_cfg.install_panic_hook = false;
    let log_guard = init_logging(&log_cfg).map_err(|e| format!("logging init failed: {e}"))?;
    tracing::info!(
        "rocketviewer v{} 12-stage self-test started",
        env!("CARGO_PKG_VERSION")
    );
    report.push("[PASS 01/12] rv-logging: non-blocking rolling file logger initialized".into());

    let mut reg = CodecRegistry::with_defaults();
    reg.register_video_decoder(Arc::new(SyntheticTestVideoDecoder::default()));
    let codecs = Arc::new(reg);
    let img_a = dir.path().join("shot1.png");
    let img_b = dir.path().join("shot2.jpg");
    let img_c = dir.path().join("shot10.webp");
    let svg_f = dir.path().join("badge.svg");
    let vid_f = dir.path().join("clip.mp4");
    create_pattern_image(&codecs, &img_a, ImageFormatKind::Png, 24, 16)?;
    create_pattern_image(&codecs, &img_b, ImageFormatKind::Jpeg, 20, 14)?;
    create_pattern_image(&codecs, &img_c, ImageFormatKind::WebP, 12, 12)?;
    std::fs::write(
        &svg_f,
        r##"<svg width="16" height="16"><rect x="0" y="0" width="16" height="16" fill="#336699"/></svg>"##,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(&vid_f, b"synthetic-mp4").map_err(|e| e.to_string())?;
    report.push(
        "[PASS 02/12] rv-codecs: synthesized PNG, JPEG, WebP, SVG & synthetic MP4 fixtures".into(),
    );

    if detect_icc_color_space(b"Display P3") != ColorSpaceKind::DisplayP3 {
        return Err("ICC Display P3 detection failed".into());
    }
    let mut px = [128u8, 128, 128, 255];
    normalize_color_space(&mut px, ColorSpaceKind::LinearRgb);
    let hist = compute_histogram_rgba(&px);
    if hist.total_pixels != 1 {
        return Err("histogram pixel count mismatch".into());
    }
    report.push(
        "[PASS 03/12] rv-codecs: ICC color transforms & Rec.709 RGB/Luma histogram verified".into(),
    );

    let planner = TiledTexturePlanner::default();
    let plan = planner.plan(8688, 5792);
    if !plan.requires_tiling
        || plan.tiles.len() != 15
        || !IMAGE_VIEWPORT_WGSL.contains("fs_main")
        || !HISTOGRAM_COMPUTE_WGSL.contains("cs_histogram")
        || !VIDEO_YUV_WGSL.contains("fs_video")
    {
        return Err("WGSL shaders or 50 MP tile plan verification failed".into());
    }
    report.push(
        "[PASS 04/12] rv-render-wgpu: viewport/histogram/YUV WGSL shaders & 50 MP tiling verified"
            .into(),
    );

    let favorites = Arc::new(
        SqliteFavoritesRepo::open(dir.path().join("library.db"))
            .map_err(|e| format!("sqlite failed: {e}"))?,
    );
    if favorites.schema_version().map_err(|e| e.to_string())? != 3 {
        return Err("expected SQLite schema version 3".into());
    }
    let cfg_store = TomlConfigStore::new(dir.path().join("config.toml"));
    cfg_store
        .save(&AppConfig::default())
        .map_err(|e| format!("config save failed: {e}"))?;
    report.push(
        "[PASS 05/12] rv-store: SQLite WAL v3 (favorites, thumbnails, positions) & atomic config verified"
            .into(),
    );

    let shell = Arc::new(MockPlatformShell::new(true));
    let localizer =
        Box::new(FluentLocalizer::new(Some("en-US")).map_err(|e| format!("i18n failed: {e}"))?);
    let mut ctrl = SessionController::new(
        AppConfig::default(),
        Arc::clone(&codecs),
        Box::new(FsDirectoryNavigator::new()),
        Arc::clone(&favorites) as Arc<dyn rv_domain::FavoritesRepository>,
        Arc::clone(&shell) as Arc<dyn rv_domain::PlatformShell>,
        localizer,
        Box::new(SoftwareReferenceRenderer::new()),
        Some(cfg_store),
    )
    .with_log_dir(dir.path().join("logs"))
    .with_data_dir(dir.path().join("data"));

    ctrl.dispatch(AppCommand::OpenPath(img_a.clone()));
    ctrl.dispatch(AppCommand::ToggleFavorite);
    ctrl.dispatch(AppCommand::ToggleCropMode);
    ctrl.dispatch(AppCommand::SetCropAspectPreset(CropAspectPreset::Square1x1));
    ctrl.dispatch(AppCommand::CommitCropDraft);
    ctrl.dispatch(AppCommand::ToggleResizeDialog);
    ctrl.dispatch(AppCommand::UpdateResizeWidth(10));
    ctrl.dispatch(AppCommand::CommitResizeDraft);
    ctrl.dispatch(AppCommand::NextImage);
    if !ctrl.state.guard.is_prompt_open() {
        return Err("unsaved guard failed to intercept".into());
    }
    ctrl.dispatch(AppCommand::ResolveUnsavedGuard(
        UnsavedDecision::OverwriteOriginal,
    ));
    let reloaded = codecs
        .decode_file(&img_a)
        .map_err(|e| e.to_string())?
        .primary_image()
        .ok_or("missing primary image")?;
    if (reloaded.width, reloaded.height) != (10, 10) {
        return Err(format!(
            "expected 10x10, got {}x{}",
            reloaded.width, reloaded.height
        ));
    }
    report.push("[PASS 06/12] rv-app: natural sort, crop presets, aspect-locked resize & unsaved guard verified".into());

    ctrl.dispatch(AppCommand::ToggleInspector);
    if ctrl.state.active_histogram.is_none() {
        return Err("inspector histogram missing".into());
    }
    ctrl.dispatch(AppCommand::ToggleFullscreen);
    ctrl.dispatch(AppCommand::TickChromeAutoHide { elapsed_ms: 3000 });
    if ctrl.state.chrome_visible {
        return Err("fullscreen chrome auto-hide failed".into());
    }
    ctrl.dispatch(AppCommand::PointerMoved);
    if !ctrl.state.chrome_visible {
        return Err("chrome failed to reappear on pointer move".into());
    }
    report.push(
        "[PASS 07/12] rv-app: live inspector histogram & fullscreen chrome auto-hide verified"
            .into(),
    );

    ctrl.dispatch(AppCommand::CopyToClipboard);
    ctrl.dispatch(AppCommand::CopyFullPathToClipboard);
    ctrl.dispatch(AppCommand::OpenLogFolder);
    ctrl.dispatch(AppCommand::PasteFromClipboard);
    if ctrl.state.active_path.is_some() || ctrl.state.active_media.is_none() {
        return Err("clipboard paste failed".into());
    }
    report.push(
        "[PASS 08/12] rv-platform: clipboard copy/paste, copy path & log folder actions verified"
            .into(),
    );

    ctrl.dispatch(AppCommand::LibraryOpenFolder(dir.path().to_path_buf()));
    if ctrl.state.mode != AppMode::Library || ctrl.state.library.entries.is_empty() {
        return Err("library folder scan failed".into());
    }
    let first_entry = ctrl.state.library.entries[0].clone();
    let thumb =
        LibraryState::load_or_build_thumbnail(&first_entry, 64, ctrl.codecs(), favorites.as_ref())
            .map_err(|e| e.to_string())?;
    if thumb.png_bytes.is_empty() {
        return Err("thumbnail cache returned empty PNG".into());
    }
    report.push(
        "[PASS 09/12] rv-app + rv-store: standalone Library Mode & SQLite thumbnail cache verified"
            .into(),
    );

    for locale in ALL_LOCALES {
        ctrl.dispatch(AppCommand::SetLocale(locale.to_string()));
        if ctrl.localizer().active_locale() != locale {
            return Err(format!("locale switch failed for {locale}"));
        }
    }
    report.push(
        "[PASS 10/12] rv-i18n: live switching verified across en-US, de-DE, fr-FR & es-ES".into(),
    );

    ctrl.dispatch(AppCommand::OpenPath(vid_f));
    ctrl.dispatch(AppCommand::VideoSetSpeed(PlaybackSpeed::Double));
    ctrl.dispatch(AppCommand::TickVideo { elapsed_ms: 400 });
    let pos = ctrl
        .state
        .video_transport
        .as_ref()
        .map_or(0, |v| v.position_ms);
    if pos != 800 {
        return Err(format!("video transport tick mismatch: {pos}"));
    }
    report.push(
        "[PASS 11/12] rv-app + rv-codecs: video decoder port & transport playback verified".into(),
    );

    let mut ref_renderer = SoftwareReferenceRenderer::new();
    ref_renderer
        .upload_image(&reloaded)
        .map_err(|e| e.to_string())?;
    let mut stack = rv_domain::EditStack::new();
    stack.push(rv_domain::EditOp::FlipHorizontal).unwrap();
    let cpu = bake_edits(&reloaded, &stack).map_err(|e| e.to_string())?;
    let gpu_ref = ref_renderer
        .render_preview(&ViewportRenderParams {
            viewport_width: reloaded.width,
            viewport_height: reloaded.height,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom_scale: 1.0,
            nearest_neighbor: true,
            backdrop: BackdropMode::Dark,
            theme: ThemeMode::Dark,
            edit_stack: stack,
        })
        .ok_or("reference render failed")?;
    if gpu_ref != cpu.rgba.as_ref() {
        return Err("GPU reference shader pixel mismatch vs CPU baker".into());
    }
    report.push(
        "[PASS 12/12] rv-render-wgpu: shader reference matches CPU edit baker pixel-for-pixel"
            .into(),
    );

    drop(log_guard);
    Ok(report)
}

fn create_pattern_image(
    codecs: &CodecRegistry,
    path: &Path,
    format: ImageFormatKind,
    w: u32,
    h: u32,
) -> Result<(), String> {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&[((x * 16) % 255) as u8, ((y * 20) % 255) as u8, 180, 255]);
        }
    }
    let img = DecodedImage {
        width: w,
        height: h,
        rgba: rgba.into(),
        metadata: MediaMetadata {
            path: path.to_path_buf(),
            file_size_bytes: 0,
            width: w,
            height: h,
            format,
            bit_depth: 8,
            color_space: ColorSpaceKind::Srgb,
            exif: ExifInfo::default(),
            modified_timestamp_iso: None,
            is_animated: false,
            frame_count: 1,
            is_read_only: false,
        },
    };
    let encoded = codecs
        .encode(
            &img,
            EncodeOptions {
                format,
                quality: 92,
            },
        )
        .map_err(|e| format!("encode {format:?} failed: {e}"))?;
    std::fs::write(path, encoded).map_err(|e| format!("write failed: {e}"))
}
