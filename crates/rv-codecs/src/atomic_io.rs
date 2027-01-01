use rv_domain::{AppError, DomainResult, ImageFormatKind};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn non_empty_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

pub fn validate_overwrite_target(path: &Path, format: ImageFormatKind) -> DomainResult<()> {
    if !format.is_encodable_in_place() {
        return Err(AppError::FormatNotEncodable(
            format.display_name().to_string(),
        ));
    }
    if fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(AppError::ReadOnlyTarget(path.to_path_buf()));
    }
    Ok(())
}

pub fn write_atomic(target_path: &Path, bytes: &[u8]) -> DomainResult<()> {
    publish(target_path, bytes, true, || Ok(()))
}

pub fn publish(
    path: &Path,
    bytes: &[u8],
    replace: bool,
    verify: impl FnOnce() -> DomainResult<()>,
) -> DomainResult<()> {
    let parent = non_empty_parent(path);
    let fail = |e: std::io::Error| AppError::Io {
        path: path.into(),
        reason: e.to_string(),
    };
    fs::create_dir_all(parent).map_err(fail)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(fail)?;
    tmp.write_all(bytes).map_err(fail)?;
    if replace {
        if let Ok(meta) = fs::symlink_metadata(path) {
            if !meta.is_file() || meta.permissions().readonly() {
                return Err(AppError::ReadOnlyTarget(path.into()));
            }
            tmp.as_file()
                .set_permissions(meta.permissions())
                .map_err(fail)?;
        }
    }
    tmp.as_file().sync_all().map_err(fail)?;
    verify()?;
    if replace {
        tmp.persist(path)
    } else {
        tmp.persist_noclobber(path)
    }
    .map_err(|e| fail(e.error))?;
    Ok(())
}

pub fn suggest_copy_path(original: &Path) -> PathBuf {
    let parent = non_empty_parent(original);
    let stem = original
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let ext = original
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| ImageFormatKind::from_extension(e).is_encodable_in_place())
        .unwrap_or("png");

    let first = parent.join(format!("{stem}_edited.{ext}"));
    if !first.exists() {
        return first;
    }
    for idx in 2..=9999 {
        let candidate = parent.join(format!("{stem}_edited_{idx}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}_edited_copy.{ext}"))
}
