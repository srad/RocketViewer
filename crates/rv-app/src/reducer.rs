use crate::state::{AppCommand, AppEffect, AppState, StatusNotice};
use crate::video::VideoTransportState;
use rv_domain::{
    AppError, AppMode, EditOp, GuardOutcome, GuardResolution, MediaContent, NormalizedRect,
    PendingAction, ResizeDraft,
};

pub fn reduce(state: &mut AppState, cmd: AppCommand) -> Vec<AppEffect> {
    let mut effects = Vec::new();
    use AppCommand::*;
    if state.is_loading
        && state.edit_stack.is_dirty()
        && !matches!(
            cmd,
            MediaLoaded { .. } | MediaLoadFailed { .. } | ActionFailed(_)
        )
    {
        return effects;
    }
    if state.is_saving && !matches!(cmd, SaveCompleted { .. } | SaveFailed { .. } | ClearNotice) {
        return effects;
    }
    if state.guard.is_prompt_open()
        && !matches!(cmd, ResolveUnsavedGuard(_) | ClearNotice | ActionFailed(_))
    {
        return effects;
    }
    if state.confirming_delete && !matches!(cmd, ConfirmDelete(_)) {
        return effects;
    }
    if (state.is_loading || state.mode == AppMode::Library)
        && matches!(
            cmd,
            RequestDeleteCurrent
                | RenameCurrentFile(_)
                | ToggleFavorite
                | OpenWith
                | RevealInFileManager
                | CopyToClipboard
                | CopyFullPathToClipboard
                | RequestSaveAs
                | SaveAsConfirmed(_)
                | SetWallpaper(_)
                | SetLockScreen
                | RotateLeft
                | RotateRight
                | FlipHorizontal
                | FlipVertical
                | ToggleCropMode
                | CommitCropDraft
                | ApplyCrop(_)
                | ToggleResizeDialog
                | CommitResizeDraft
                | ApplyResize { .. }
                | Undo
                | Redo
                | ResetEdits
                | VideoTogglePlay
                | TickVideo { .. }
                | TickAnimation { .. }
        )
    {
        return effects;
    }
    if state.mode == AppMode::Library
        && matches!(cmd, NextImage | PrevImage | FirstImage | LastImage)
    {
        return effects;
    }

    match cmd {
        AppCommand::OpenPath(path) => {
            intercept_or_run(state, PendingAction::OpenPath(path), &mut effects);
        }
        AppCommand::HandleDroppedFiles(paths) => {
            if let Some(first) = paths.into_iter().next() {
                intercept_or_run(state, PendingAction::OpenPath(first), &mut effects);
            }
        }
        AppCommand::NextImage => {
            if can_navigate_step(state, true) {
                intercept_or_run(state, PendingAction::NextImage, &mut effects);
            }
        }
        AppCommand::PrevImage => {
            if can_navigate_step(state, false) {
                intercept_or_run(state, PendingAction::PrevImage, &mut effects);
            }
        }
        AppCommand::FirstImage => {
            if state.browse_len > 1 && state.browse_index != Some(0) {
                intercept_or_run(state, PendingAction::FirstImage, &mut effects);
            }
        }
        AppCommand::LastImage => {
            if state.browse_len > 1 && state.browse_index != Some(state.browse_len - 1) {
                intercept_or_run(state, PendingAction::LastImage, &mut effects);
            }
        }
        AppCommand::RequestCloseWindow => {
            intercept_or_run(state, PendingAction::CloseWindow, &mut effects);
        }
        AppCommand::RequestDeleteCurrent => {
            if state.active_path.is_some() && !state.conflicted {
                if state.config.confirm_delete {
                    state.confirming_delete = true;
                    return effects;
                }
                intercept_or_run(state, PendingAction::DeleteCurrent, &mut effects);
            }
        }
        AppCommand::ConfirmDelete(yes) => {
            if std::mem::take(&mut state.confirming_delete) && yes && !state.conflicted {
                intercept_or_run(state, PendingAction::DeleteCurrent, &mut effects);
            }
        }
        AppCommand::ResolveUnsavedGuard(decision) => {
            if let Some(resolution) = state.guard.resolve(decision) {
                match resolution {
                    GuardResolution::OverwriteThenExecute(next) => {
                        if state.conflicted
                            || state.active_path.is_none()
                            || matches!(next, PendingAction::DeleteCurrent)
                        {
                            state.guard.reopen(next);
                            state.last_notice = Some(StatusNotice {
                                is_error: true,
                                message_key: "err-format-not-encodable".into(),
                                detail: None,
                            });
                            return effects;
                        }
                        if let Some(path) = state.active_path.clone() {
                            effects.push(AppEffect::SaveEdited {
                                target_path: path,
                                overwrite_original: true,
                                pending_next: Some(next),
                            });
                        }
                    }
                    GuardResolution::SaveCopyThenExecute { target_path, next } => {
                        effects.push(AppEffect::SaveEdited {
                            target_path,
                            overwrite_original: false,
                            pending_next: Some(next),
                        });
                    }
                    GuardResolution::DiscardThenExecute(next) => {
                        // Keep the source intact until its replacement actually succeeds.
                        execute_pending_action(state, next, &mut effects);
                    }
                    GuardResolution::Cancelled => {}
                }
            }
        }
        AppCommand::MediaLoaded {
            path,
            content,
            directory_index,
            directory_len,
            is_favorite,
        } => {
            let (w, h) = content
                .metadata()
                .map_or((1920, 1080), |m| (m.width, m.height));
            state.video_transport = match content.as_ref() {
                MediaContent::Video { track, .. } => {
                    // The same video plays on. Its player may still be saving the position.
                    let position_ms = state
                        .video_transport
                        .as_ref()
                        .filter(|_| state.active_path.as_ref() == Some(&path))
                        .map_or(0, |v| v.position_ms);
                    let mut v = VideoTransportState::new(
                        track.clone(),
                        state.config.video_default_volume_pct,
                        state.config.video_muted,
                    );
                    v.looping = state.config.video_loop || !content.is_video();
                    if position_ms < track.duration_ms {
                        v.position_ms = position_ms;
                    }
                    Some(v)
                }
                _ => None,
            };
            let sharpen = state.preview.as_ref().is_some_and(|p| {
                p.metadata.path == path && p.metadata.width == w && p.metadata.height == h
            });
            state.animation_cycle_ms = match content.as_ref() {
                MediaContent::Animated { frames, .. } => {
                    frames.iter().map(|f| u64::from(f.delay_ms.max(10))).sum()
                }
                _ => 0,
            };
            state.active_path = Some(path);
            state.conflicted = false;
            state.preview = None;
            state.browse_index = Some(directory_index);
            state.browse_len = directory_len;
            state.active_media = Some(content);
            state.directory_index = Some(directory_index);
            state.directory_len = directory_len;
            state.is_favorite = is_favorite;
            state.edit_stack.clear();
            if !sharpen {
                state.zoom.reset_fit();
            }
            state.is_crop_mode = false;
            state.is_resize_dialog_open = false;
            state.resize_draft = ResizeDraft::from_dimensions(w, h);
            state.crop_draft = state.crop_preset.centered_rect(w, h);
            state.is_loading = false;
            state.animation_frame_index = 0;
            state.animation_accum_ms = 0;
            state.animation_playing = true;
            state.active_histogram = None;
            state.last_notice = None;
            if state.is_inspector_open {
                effects.push(AppEffect::ComputeHistogram);
            }
        }
        AppCommand::MediaLoadFailed { path, error } => {
            state.preview = None;
            state.is_loading = false;
            state.last_notice = Some(StatusNotice {
                is_error: true,
                message_key: error.i18n_key().to_string(),
                detail: Some(format!("{}: {error}", path.display())),
            });
        }
        AppCommand::SaveCompleted {
            saved_path,
            overwrote_original: _,
            pending_next,
        } => {
            state.is_saving = false;
            state.edit_stack.clear();
            state.is_crop_mode = false;
            state.is_resize_dialog_open = false;
            state.last_notice = None;
            if let Some(next) = pending_next {
                execute_pending_action(state, next, &mut effects);
            } else {
                effects.push(AppEffect::LoadPath(saved_path));
            }
        }
        AppCommand::SaveFailed {
            error,
            pending_next,
        } => {
            state.is_saving = false;
            if let Some(next) = pending_next {
                state.guard.reopen(next);
            }
            state.last_notice = Some(StatusNotice {
                is_error: true,
                message_key: error.i18n_key().to_string(),
                detail: Some(error.to_string()),
            });
        }
        AppCommand::ActionFailed(error) => {
            state.last_notice = Some(StatusNotice {
                is_error: true,
                message_key: error.i18n_key().to_string(),
                detail: Some(error.to_string()),
            });
        }
        AppCommand::ToggleFavorite => {
            if let Some(path) = state.active_path.clone() {
                effects.push(AppEffect::PersistFavoriteToggle(path));
            }
        }
        AppCommand::FavoriteUpdated(fav) => {
            state.is_favorite = fav;
        }
        AppCommand::OpenWith => {
            if let Some(path) = state.active_path.clone() {
                effects.push(AppEffect::OpenWith(path));
            }
        }
        AppCommand::RevealInFileManager => {
            if let Some(path) = state.active_path.clone() {
                effects.push(AppEffect::RevealInFileManager(path));
            }
        }
        AppCommand::OpenLogFolder => {
            effects.push(AppEffect::OpenLogFolder);
        }
        AppCommand::RegisterImageAssociations => {
            effects.push(AppEffect::RegisterImageAssociations);
        }
        AppCommand::ImageAssociationsRegistered { count } => {
            state.last_notice = Some(StatusNotice {
                is_error: false,
                message_key: "notice-associations-registered".to_string(),
                detail: Some(count.to_string()),
            });
        }
        AppCommand::DeleteCompleted {
            next_path,
            directory_index,
            directory_len,
        } => {
            state.active_path = None;
            state.active_media = None;
            state.video_transport = None;
            state.active_histogram = None;
            state.is_favorite = false;
            state.browse_index = directory_index;
            state.browse_len = directory_len;
            state.edit_stack.clear();
            state.directory_index = directory_index;
            state.directory_len = directory_len;
            if let Some(next) = next_path {
                state.is_loading = true;
                effects.push(AppEffect::LoadPath(next));
            } else {
                state.active_path = None;
                state.active_media = None;
                state.video_transport = None;
                state.active_histogram = None;
                state.is_crop_mode = false;
                state.is_resize_dialog_open = false;
                state.is_favorite = false;
                state.is_loading = false;
            }
        }
        AppCommand::RenameCurrentFile(new_name) => {
            let trimmed = new_name.trim();
            if trimmed.is_empty()
                || trimmed == "."
                || trimmed == ".."
                || trimmed.contains(['/', '\\', '\0'])
                || (cfg!(windows) && trimmed.contains(':'))
            {
                let err = AppError::InvalidEdit(
                    "new filename must be a valid single path component".into(),
                );
                state.last_notice = Some(StatusNotice {
                    is_error: true,
                    message_key: err.i18n_key().to_string(),
                    detail: Some(err.to_string()),
                });
            } else if let Some(from) = state.active_path.clone() {
                let to = from
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map_or_else(|| std::path::PathBuf::from(trimmed), |p| p.join(trimmed));
                if to != from {
                    effects.push(AppEffect::RenameFile { from, to });
                }
            }
        }
        AppCommand::CopyToClipboard => {
            if state.active_media.is_some() {
                effects.push(AppEffect::CopyImageToClipboard);
            }
        }
        AppCommand::CopyFullPathToClipboard => {
            if let Some(path) = &state.active_path {
                effects.push(AppEffect::CopyTextToClipboard(path.display().to_string()));
            }
        }
        AppCommand::PasteFromClipboard => {
            intercept_or_run(state, PendingAction::PasteClipboard, &mut effects);
        }
        AppCommand::RequestSaveAs => {
            if state.active_media.is_some() {
                let path = state
                    .active_path
                    .clone()
                    .unwrap_or_else(|| "clipboard.png".into());
                effects.push(AppEffect::PromptSaveAs {
                    suggested_path: rv_codecs::suggest_copy_path(&path),
                });
            }
        }
        AppCommand::SaveAsConfirmed(target_path) => {
            effects.push(AppEffect::SaveEdited {
                target_path,
                overwrite_original: false,
                pending_next: None,
            });
        }
        AppCommand::SetWallpaper(style) => {
            if let Some(path) = state.active_path.clone() {
                effects.push(AppEffect::SetWallpaper {
                    path,
                    style,
                    needs_transcode: needs_os_background_transcode(state),
                });
            }
        }
        AppCommand::SetLockScreen => {
            if let Some(path) = state.active_path.clone() {
                effects.push(AppEffect::SetLockScreen {
                    path,
                    needs_transcode: needs_os_background_transcode(state),
                });
            }
        }
        AppCommand::RotateLeft => push_edit_and_sync(state, EditOp::RotateCcw, &mut effects),
        AppCommand::RotateRight => push_edit_and_sync(state, EditOp::RotateCw, &mut effects),
        AppCommand::FlipHorizontal => {
            push_edit_and_sync(state, EditOp::FlipHorizontal, &mut effects)
        }
        AppCommand::FlipVertical => push_edit_and_sync(state, EditOp::FlipVertical, &mut effects),
        AppCommand::ToggleCropMode => {
            if !is_active_media_editable(state) {
                return effects;
            }
            if let Some((w, h)) = current_effective_dims(state) {
                state.is_crop_mode = !state.is_crop_mode;
                if state.is_crop_mode {
                    state.is_resize_dialog_open = false;
                    state.crop_draft = state.crop_preset.centered_rect(w, h);
                }
            }
        }
        AppCommand::SetCropAspectPreset(preset) => {
            state.crop_preset = preset;
            if let Some((w, h)) = current_effective_dims(state) {
                state.crop_draft = preset.centered_rect(w, h);
            }
        }
        AppCommand::UpdateCropDraft(rect) => {
            let mut rect = rect;
            if let Some((w, h)) = current_effective_dims(state) {
                if let Some(aspect) = state.crop_preset.ratio(w, h) {
                    let ratio = aspect * h as f32 / w.max(1) as f32;
                    rect.width = rect.width.min(rect.height * ratio);
                    rect.height = rect.width / ratio;
                }
            }
            if let Ok(valid) = NormalizedRect::new(rect.x, rect.y, rect.width, rect.height) {
                state.crop_draft = valid;
            }
        }
        AppCommand::CommitCropDraft => {
            let rect = state.crop_draft;
            push_edit_and_sync(state, EditOp::Crop(rect), &mut effects);
            state.is_crop_mode = false;
        }
        AppCommand::ApplyCrop(rect) => {
            push_edit_and_sync(state, EditOp::Crop(rect), &mut effects);
            state.is_crop_mode = false;
        }
        AppCommand::ToggleResizeDialog => {
            if !is_active_media_editable(state) {
                return effects;
            }
            if let Some((w, h)) = current_effective_dims(state) {
                state.is_resize_dialog_open = !state.is_resize_dialog_open;
                if state.is_resize_dialog_open {
                    state.is_crop_mode = false;
                    state.resize_draft = ResizeDraft::from_dimensions(w, h);
                }
            }
        }
        AppCommand::UpdateResizeWidth(new_w) => {
            if let Some((orig_w, orig_h)) = current_effective_dims(state) {
                state.resize_draft.set_width(new_w, orig_w, orig_h);
            }
        }
        AppCommand::UpdateResizeHeight(new_h) => {
            if let Some((orig_w, orig_h)) = current_effective_dims(state) {
                state.resize_draft.set_height(new_h, orig_w, orig_h);
            }
        }
        AppCommand::UpdateResizePercent(pct) => {
            if let Some((orig_w, orig_h)) = current_effective_dims(state) {
                state.resize_draft.set_percent(pct, orig_w, orig_h);
            }
        }
        AppCommand::ToggleResizeAspectLock => {
            state.resize_draft.aspect_locked = !state.resize_draft.aspect_locked;
        }
        AppCommand::CommitResizeDraft => {
            let d = state.resize_draft;
            push_edit_and_sync(
                state,
                EditOp::Resize {
                    width: d.width,
                    height: d.height,
                    preserve_aspect: d.aspect_locked,
                },
                &mut effects,
            );
            state.is_resize_dialog_open = false;
        }
        AppCommand::ApplyResize {
            width,
            height,
            preserve_aspect,
        } => {
            push_edit_and_sync(
                state,
                EditOp::Resize {
                    width,
                    height,
                    preserve_aspect,
                },
                &mut effects,
            );
            state.is_resize_dialog_open = false;
        }
        AppCommand::Undo => {
            state.is_crop_mode = false;
            state.is_resize_dialog_open = false;
            if state.edit_stack.undo().is_some() && state.is_inspector_open {
                effects.push(AppEffect::ComputeHistogram);
            }
        }
        AppCommand::Redo => {
            state.is_crop_mode = false;
            state.is_resize_dialog_open = false;
            if state.edit_stack.redo().is_some() && state.is_inspector_open {
                effects.push(AppEffect::ComputeHistogram);
            }
        }
        AppCommand::ResetEdits => {
            let was_dirty = state.edit_stack.is_dirty();
            state.edit_stack.clear();
            state.is_crop_mode = false;
            state.is_resize_dialog_open = false;
            if was_dirty && state.is_inspector_open {
                effects.push(AppEffect::ComputeHistogram);
            }
        }
        AppCommand::ZoomAt {
            factor,
            cursor_nx,
            cursor_ny,
            viewport_w,
            viewport_h,
            dpi_scale,
        } => {
            if let Some((w, h)) = current_effective_dims(state) {
                state.zoom = state.display_zoom();
                state.zoom.zoom_at(
                    factor, cursor_nx, cursor_ny, w, h, viewport_w, viewport_h, dpi_scale,
                );
            }
        }
        AppCommand::PanBy { dx, dy } => {
            state.zoom.pan_by(dx, dy);
        }
        AppCommand::ToggleZoomFitOrActual => {
            state.zoom.toggle_fit_or_actual();
        }
        AppCommand::ResetZoomFit => {
            state.zoom.reset_fit();
        }
        AppCommand::CycleBackdrop => {
            state.backdrop = state.backdrop.cycle();
            state.config.default_backdrop = state.backdrop;
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::SetBackdrop(backdrop) => {
            state.backdrop = backdrop;
            state.config.default_backdrop = backdrop;
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::SetWrapNavigation(wrap) => {
            state.config.wrap_navigation = wrap;
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::SetSingleInstance(single) => {
            state.config.single_instance = single;
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::SetAnimateZoom(animate) => {
            state.config.animate_zoom = animate;
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::SetJpegSaveQuality(quality) => {
            state.config.jpeg_save_quality = quality.clamp(1, 100);
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::ToggleFullscreen => {
            state.is_fullscreen = !state.is_fullscreen;
            state.chrome_visible = true;
            state.chrome_idle_ms = 0;
        }
        AppCommand::PointerMoved => {
            state.chrome_visible = true;
            state.chrome_idle_ms = 0;
        }
        AppCommand::TickChromeAutoHide { elapsed_ms } => {
            if state.is_fullscreen && state.chrome_visible {
                state.chrome_idle_ms = state.chrome_idle_ms.saturating_add(elapsed_ms);
                if state.chrome_idle_ms >= state.config.auto_hide_chrome_ms {
                    state.chrome_visible = false;
                }
            }
        }
        AppCommand::ToggleInspector => {
            state.is_inspector_open = !state.is_inspector_open;
            if state.is_inspector_open && state.active_media.is_some() {
                effects.push(AppEffect::ComputeHistogram);
            }
        }
        AppCommand::HistogramComputed(hist) => {
            state.active_histogram = Some(*hist);
        }
        AppCommand::ToggleAnimationPlayback => {
            state.animation_playing = !state.animation_playing;
        }
        AppCommand::StepAnimationFrame => {
            let frame_count = match state.active_media.as_deref() {
                Some(MediaContent::Animated { frames, .. }) => frames.len(),
                _ => 0,
            };
            if frame_count > 0 {
                state.animation_playing = false;
                state.animation_frame_index = (state.animation_frame_index + 1) % frame_count;
                state.animation_accum_ms = 0;
                effects.push(AppEffect::UploadAnimationFrame {
                    frame_index: state.animation_frame_index,
                });
            }
        }
        AppCommand::TickAnimation { elapsed_ms } => {
            if state.animation_playing {
                if let Some(MediaContent::Animated { frames, .. }) = state.active_media.as_deref() {
                    if !frames.is_empty() {
                        let start_idx = state.animation_frame_index % frames.len();
                        state.animation_frame_index = start_idx;
                        let elapsed = u64::from(state.animation_accum_ms) + u64::from(elapsed_ms);
                        let cycle = state.animation_cycle_ms.max(1);
                        state.animation_accum_ms =
                            (elapsed % cycle).min(u64::from(u32::MAX)) as u32;
                        let mut steps = 0usize;
                        while steps < frames.len() {
                            let delay = frames[state.animation_frame_index].delay_ms.max(10);
                            if state.animation_accum_ms < delay {
                                break;
                            }
                            state.animation_accum_ms -= delay;
                            state.animation_frame_index =
                                (state.animation_frame_index + 1) % frames.len();
                            steps += 1;
                        }
                        if state.animation_frame_index != start_idx {
                            effects.push(AppEffect::UploadAnimationFrame {
                                frame_index: state.animation_frame_index,
                            });
                        }
                    }
                }
            }
        }
        AppCommand::VideoTogglePlay => {
            if let Some(ref mut v) = state.video_transport {
                v.toggle_play();
            }
        }
        AppCommand::VideoSeekMs(ms) => {
            if let Some(ref mut v) = state.video_transport {
                v.seek_ms(ms);
                effects.push(AppEffect::RefreshVideoFrame(v.position_ms));
            }
        }
        AppCommand::VideoStepForward => {
            if let Some(ref mut v) = state.video_transport {
                v.step_forward();
                effects.push(AppEffect::RefreshVideoFrame(v.position_ms));
            }
        }
        AppCommand::VideoStepBackward => {
            if let Some(ref mut v) = state.video_transport {
                v.step_backward();
                effects.push(AppEffect::RefreshVideoFrame(v.position_ms));
            }
        }
        AppCommand::VideoToggleMute => {
            if let Some(ref mut v) = state.video_transport {
                v.toggle_mute();
                state.config.video_muted = v.muted;
                effects.push(AppEffect::PersistConfig(state.config.clone()));
            }
        }
        AppCommand::VideoToggleLoop => {
            if let Some(ref mut v) = state.video_transport {
                v.toggle_loop();
                // GIFs repeat on their own. Stopping one must not change the setting for videos.
                if state.active_media.as_ref().is_some_and(|m| m.is_video()) {
                    state.config.video_loop = v.looping;
                    effects.push(AppEffect::PersistConfig(state.config.clone()));
                }
            }
        }
        AppCommand::VideoSetVolume(vol) => {
            if let Some(ref mut v) = state.video_transport {
                v.set_volume(vol);
                state.config.video_default_volume_pct = v.volume_pct;
                state.config.video_muted = v.muted;
                effects.push(AppEffect::PersistConfig(state.config.clone()));
            }
        }
        AppCommand::VideoSetSpeed(speed) => {
            if let Some(ref mut v) = state.video_transport {
                v.speed = speed;
            }
        }
        AppCommand::TickVideo { elapsed_ms } => {
            if let Some(ref mut v) = state.video_transport {
                if v.tick(elapsed_ms) {
                    effects.push(AppEffect::RefreshVideoFrame(v.position_ms));
                }
            }
        }
        AppCommand::SwitchMode(mode) => {
            state.mode = mode;
            if mode == AppMode::Library {
                if let Some(folder) = state
                    .library
                    .current_folder
                    .clone()
                    .or_else(|| {
                        state.active_path.as_ref().and_then(|p| {
                            p.parent()
                                .filter(|parent| !parent.as_os_str().is_empty())
                                .map(std::path::Path::to_path_buf)
                        })
                    })
                    .or_else(|| std::env::current_dir().ok())
                {
                    effects.push(AppEffect::ScanLibraryFolder(folder));
                }
            }
        }
        AppCommand::LibraryOpenFolder(folder) => {
            state.mode = AppMode::Library;
            effects.push(AppEffect::ScanLibraryFolder(folder));
        }
        AppCommand::LibrarySetSort(sort) => {
            state.library.sort_by = sort;
            state.library.apply_sort();
        }
        AppCommand::LibraryToggleFavoritesOnly => {
            state.library.favorites_only = !state.library.favorites_only;
            state.library.reindex();
        }
        AppCommand::LibrarySetSearch(query) => {
            state.library.search_query = query;
            state.library.reindex();
        }
        AppCommand::SetTheme(theme) => {
            state.config.theme = theme;
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::CycleTheme => {
            state.config.theme = state.config.theme.cycle();
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::OsThemeChanged(is_dark) => {
            state.os_is_dark = is_dark;
        }
        AppCommand::SetLocale(locale) => {
            effects.push(AppEffect::ApplyLocale(locale));
        }
        AppCommand::LocaleApplied(canonical) => {
            state.active_locale = canonical.clone();
            state.config.locale = Some(canonical);
            effects.push(AppEffect::PersistConfig(state.config.clone()));
        }
        AppCommand::ClearNotice => {
            state.last_notice = None;
        }
    }

    effects
}

fn is_active_media_editable(state: &AppState) -> bool {
    matches!(
        state.active_media.as_deref(),
        Some(MediaContent::Still(_) | MediaContent::Animated { .. })
    )
}

fn can_navigate_step(state: &AppState, forward: bool) -> bool {
    if state.browse_len <= 1 {
        return false;
    }
    if state.config.wrap_navigation {
        return true;
    }
    match state.browse_index {
        Some(idx) if forward => idx + 1 < state.browse_len,
        Some(idx) => idx > 0,
        None => false,
    }
}

fn current_effective_dims(state: &AppState) -> Option<(u32, u32)> {
    if let Some(preview) = &state.preview {
        return Some((preview.metadata.width, preview.metadata.height));
    }
    let meta = state.active_media.as_ref()?.metadata()?;
    Some(
        state
            .edit_stack
            .effective_dimensions(meta.width, meta.height),
    )
}

fn push_edit_and_sync(state: &mut AppState, op: EditOp, effects: &mut Vec<AppEffect>) {
    if !is_active_media_editable(state) {
        return;
    }
    if let Err(err) = state.edit_stack.push(op) {
        state.last_notice = Some(StatusNotice {
            is_error: true,
            message_key: err.i18n_key().to_string(),
            detail: Some(err.to_string()),
        });
    } else if state.is_inspector_open {
        effects.push(AppEffect::ComputeHistogram);
    }
}

fn needs_os_background_transcode(state: &AppState) -> bool {
    if state.edit_stack.is_dirty() {
        return true;
    }
    state
        .active_media
        .as_ref()
        .and_then(|m| m.metadata())
        .is_some_and(|meta| !meta.format.is_native_windows_wallpaper())
}

fn intercept_or_run(state: &mut AppState, action: PendingAction, effects: &mut Vec<AppEffect>) {
    match state.guard.intercept(action, state.edit_stack.is_dirty()) {
        GuardOutcome::ProceedImmediately(act) => execute_pending_action(state, act, effects),
        GuardOutcome::PromptUser(_) => {}
    }
}

fn execute_pending_action(
    state: &mut AppState,
    action: PendingAction,
    effects: &mut Vec<AppEffect>,
) {
    match action {
        PendingAction::NextImage => {
            effects.push(AppEffect::NavigateNext {
                wrap: state.config.wrap_navigation,
            });
        }
        PendingAction::PrevImage => {
            effects.push(AppEffect::NavigatePrev {
                wrap: state.config.wrap_navigation,
            });
        }
        PendingAction::FirstImage => effects.push(AppEffect::NavigateFirst),
        PendingAction::LastImage => effects.push(AppEffect::NavigateLast),
        PendingAction::OpenPath(path) => {
            state.mode = AppMode::Viewer;
            state.is_loading = true;
            effects.push(AppEffect::LoadPath(path));
        }
        PendingAction::PasteClipboard => {
            state.mode = AppMode::Viewer;
            effects.push(AppEffect::PasteImageFromClipboard);
        }
        PendingAction::DeleteCurrent => {
            if let Some(path) = state.active_path.clone() {
                effects.push(AppEffect::TrashCurrentFile(path));
            }
        }
        PendingAction::CloseWindow => {
            state.should_exit = true;
            effects.push(AppEffect::ExitApplication);
        }
    }
}
