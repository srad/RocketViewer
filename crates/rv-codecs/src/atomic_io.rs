use rv_domain::{AppError, DomainResult, ImageFormatKind};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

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
    let parent = non_empty_parent(target_path);
    if parent != Path::new(".") {
        fs::create_dir_all(parent).map_err(|e| AppError::Io {
            path: parent.to_path_buf(),
            reason: e.to_string(),
        })?;
    }
    let file_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image");

    let pid = std::process::id();
    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path: PathBuf = parent.join(format!(".{file_name}.{pid}.{seq}.rvtmp"));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io {
            path: target_path.to_path_buf(),
            reason: e.to_string(),
        });
    }

    if let Err(first_err) = fs::rename(&tmp_path, target_path) {
        if target_path.exists() {
            let bak_path = parent.join(format!(".{file_name}.{pid}.{seq}.rvbak"));
            if fs::rename(target_path, &bak_path).is_ok() {
                match fs::rename(&tmp_path, target_path) {
                    Ok(()) => {
                        let _ = fs::remove_file(&bak_path);
                        return Ok(());
                    }
                    Err(replace_err) => {
                        let _ = fs::rename(&bak_path, target_path);
                        let _ = fs::remove_file(&tmp_path);
                        return Err(AppError::Io {
                            path: target_path.to_path_buf(),
                            reason: replace_err.to_string(),
                        });
                    }
                }
            }
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(AppError::Io {
            path: target_path.to_path_buf(),
            reason: first_err.to_string(),
        });
    }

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
