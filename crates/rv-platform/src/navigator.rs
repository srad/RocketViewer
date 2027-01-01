use crate::natural_sort::natural_cmp;
use rv_domain::{AppError, DirectoryNavigator, DomainResult, FsChangeEvent, ImageFormatKind};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone)]
pub struct FsDirectoryNavigator {
    directory: Option<PathBuf>,
    entries: Vec<PathBuf>,
    current: Option<usize>,
}

impl FsDirectoryNavigator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    fn sort_entries(&mut self) {
        self.entries.sort_by(|a, b| {
            let na = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let nb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
            natural_cmp(na, nb)
        });
    }

    fn is_supported_file(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(ImageFormatKind::is_supported_extension)
    }

    fn find_index(&self, target: &Path) -> Option<usize> {
        let target_norm = normalize_compare(target);
        self.entries
            .iter()
            .position(|p| normalize_compare(p) == target_norm)
    }
}

fn normalize_compare(p: &Path) -> String {
    let s = p.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    if cfg!(windows) {
        let mut norm = stripped.replace('/', "\\");
        while let Some(rest) = norm.strip_prefix(r".\") {
            norm = rest.to_string();
        }
        norm.to_ascii_lowercase()
    } else {
        let mut norm = stripped.to_string();
        while let Some(rest) = norm.strip_prefix("./") {
            norm = rest.to_string();
        }
        norm
    }
}

impl DirectoryNavigator for FsDirectoryNavigator {
    fn open_file(&mut self, path: &Path) -> DomainResult<usize> {
        if !path.exists() {
            return Err(AppError::FileNotFound(path.to_path_buf()));
        }
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));

        let mut files = Vec::new();
        for entry in fs::read_dir(parent).map_err(|e| AppError::Io {
            path: parent.to_path_buf(),
            reason: e.to_string(),
        })? {
            let entry = entry.map_err(|e| AppError::Io {
                path: parent.to_path_buf(),
                reason: e.to_string(),
            })?;
            let p = entry.path();
            if Self::is_supported_file(&p)
                && entry.file_type().map_or_else(
                    |_| p.is_file(),
                    |t| t.is_file() || (t.is_symlink() && p.is_file()),
                )
            {
                files.push(p);
            }
        }

        if !files.iter().any(|p| p == path) {
            let key = normalize_compare(path);
            if let Some(entry) = files
                .iter_mut()
                .find(|p| cfg!(windows) && normalize_compare(p) == key)
            {
                *entry = path.to_path_buf();
            } else {
                files.push(path.to_path_buf());
            }
        }

        self.directory = Some(parent.to_path_buf());
        self.entries = files;
        self.sort_entries();

        let idx = self.entries.iter().position(|p| p == path).unwrap_or(0);
        self.current = Some(idx);
        Ok(idx)
    }

    fn current_path(&self) -> Option<&Path> {
        self.current
            .and_then(|idx| self.entries.get(idx))
            .map(PathBuf::as_path)
    }

    fn current_index(&self) -> Option<usize> {
        self.current
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn entries(&self) -> &[PathBuf] {
        &self.entries
    }

    fn next_path(&mut self, wrap: bool) -> Option<PathBuf> {
        let len = self.entries.len();
        let idx = self.current?;
        if len == 0 {
            return None;
        }
        let next = if idx + 1 < len {
            idx + 1
        } else if wrap {
            0
        } else {
            return None;
        };
        self.current = Some(next);
        self.entries.get(next).cloned()
    }

    fn prev_path(&mut self, wrap: bool) -> Option<PathBuf> {
        let len = self.entries.len();
        let idx = self.current?;
        if len == 0 {
            return None;
        }
        let prev = if idx > 0 {
            idx - 1
        } else if wrap {
            len - 1
        } else {
            return None;
        };
        self.current = Some(prev);
        self.entries.get(prev).cloned()
    }

    fn first_path(&mut self) -> Option<PathBuf> {
        if self.entries.is_empty() {
            return None;
        }
        self.current = Some(0);
        self.entries.first().cloned()
    }

    fn last_path(&mut self) -> Option<PathBuf> {
        if self.entries.is_empty() {
            return None;
        }
        let idx = self.entries.len() - 1;
        self.current = Some(idx);
        self.entries.get(idx).cloned()
    }

    fn path_at_offset(&self, offset: isize, wrap: bool) -> Option<PathBuf> {
        let len = self.entries.len() as isize;
        let idx = self.current? as isize;
        if len == 0 {
            return None;
        }
        let target = idx + offset;
        let resolved = if (0..len).contains(&target) {
            target as usize
        } else if wrap {
            target.rem_euclid(len) as usize
        } else {
            return None;
        };
        self.entries.get(resolved).cloned()
    }

    fn apply_fs_event(&mut self, event: &FsChangeEvent) {
        let mut active_path = self.current_path().map(Path::to_path_buf);

        match event {
            FsChangeEvent::Created(p) => {
                if Self::is_supported_file(p) && self.find_index(p).is_none() {
                    self.entries.push(p.clone());
                    self.sort_entries();
                }
            }
            FsChangeEvent::Deleted(p) => {
                if let Some(pos) = self.find_index(p) {
                    self.entries.remove(pos);
                }
            }
            FsChangeEvent::Renamed { from, to } => {
                let renamed_active = active_path
                    .as_deref()
                    .is_some_and(|cur| normalize_compare(cur) == normalize_compare(from));
                if let Some(pos) = self.find_index(from) {
                    self.entries.remove(pos);
                }
                if Self::is_supported_file(to) {
                    if self.find_index(to).is_none() {
                        self.entries.push(to.clone());
                        self.sort_entries();
                    }
                    if renamed_active {
                        active_path = Some(to.clone());
                    }
                }
            }
            FsChangeEvent::Modified(_) => {}
        }

        if self.entries.is_empty() {
            self.current = None;
            return;
        }

        if let Some(new_idx) = active_path.as_deref().and_then(|p| self.find_index(p)) {
            self.current = Some(new_idx);
            return;
        }
        if let Some(old_idx) = self.current {
            self.current = Some(old_idx.min(self.entries.len() - 1));
        }
    }

    fn remove_current_and_advance(&mut self) -> Option<PathBuf> {
        let idx = self.current?;
        if idx >= self.entries.len() {
            self.current = None;
            return None;
        }
        self.entries.remove(idx);
        if self.entries.is_empty() {
            self.current = None;
            return None;
        }
        let next_idx = idx.min(self.entries.len() - 1);
        self.current = Some(next_idx);
        self.entries.get(next_idx).cloned()
    }
}
