use crossbeam_channel::{bounded, Receiver, Sender};
use hashlink::LinkedHashMap;
use rv_codecs::CodecRegistry;
use rv_domain::{AppError, MediaContent};
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFingerprint {
    pub created: Option<std::time::SystemTime>,
    #[cfg(unix)]
    pub inode: u64,
    pub modified_secs: i64,
    pub modified_nanos: u32,
    pub file_size: u64,
}

impl FileFingerprint {
    pub fn from_path(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        let (modified_secs, modified_nanos) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or((0, 0), |d| (d.as_secs() as i64, d.subsec_nanos()));
        Some(Self {
            created: meta.created().ok(),
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&meta),
            modified_secs,
            modified_nanos,
            file_size: meta.len(),
        })
    }
}

#[derive(Debug)]
struct CacheEntry {
    content: Arc<MediaContent>,
    fingerprint: Option<FileFingerprint>,
}

#[derive(Debug)]
pub struct LruImageCache {
    budget_bytes: usize,
    used_bytes: usize,
    entries: LinkedHashMap<PathBuf, CacheEntry>,
}

impl LruImageCache {
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            budget_bytes: budget_bytes.max(1),
            used_bytes: 0,
            entries: LinkedHashMap::new(),
        }
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&mut self, path: &Path) -> Option<Arc<MediaContent>> {
        let is_stale = {
            let entry = self.entries.get(path)?;
            match (entry.fingerprint, FileFingerprint::from_path(path)) {
                (Some(cached_fp), Some(current_fp)) => cached_fp != current_fp,
                (Some(_), None) => true,
                _ => false,
            }
        };
        if is_stale {
            self.invalidate(path);
            return None;
        }
        let content = self.entries.get(path)?.content.clone();
        self.entries.to_back(path);
        Some(content)
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.entries.contains_key(path)
    }

    pub fn insert(&mut self, path: PathBuf, content: Arc<MediaContent>) {
        let fingerprint = FileFingerprint::from_path(&path);
        self.insert_with_fingerprint(path, content, fingerprint);
    }

    pub fn insert_with_fingerprint(
        &mut self,
        path: PathBuf,
        content: Arc<MediaContent>,
        fingerprint: Option<FileFingerprint>,
    ) {
        if let Some(old) = self.entries.remove(&path) {
            self.used_bytes = self.used_bytes.saturating_sub(old.content.byte_len());
        }

        let item_bytes = content.byte_len();
        if item_bytes == 0 || item_bytes > self.budget_bytes {
            return;
        }
        self.entries.insert(
            path.clone(),
            CacheEntry {
                content,
                fingerprint,
            },
        );
        self.used_bytes += item_bytes;

        while self.used_bytes > self.budget_bytes || self.entries.len() > 1024 {
            if let Some((_, evicted)) = self.entries.pop_front() {
                self.used_bytes = self.used_bytes.saturating_sub(evicted.content.byte_len());
            }
        }
    }

    pub fn invalidate(&mut self, path: &Path) {
        if let Some(removed) = self.entries.remove(path) {
            self.used_bytes = self.used_bytes.saturating_sub(removed.content.byte_len());
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
    }
}

#[derive(Debug)]
pub struct DecodeCompletion {
    pub generation: u64,
    pub path: PathBuf,
    pub is_prefetch: bool,
    pub fingerprint: Option<FileFingerprint>,
    pub result: Result<Arc<MediaContent>, AppError>,
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;
pub struct PrefetchCoordinator {
    codecs: Arc<CodecRegistry>,
    generation: u64,
    wanted: Option<PathBuf>,
    running: HashSet<PathBuf>,
    invalidated: HashSet<PathBuf>,
    neighbors: VecDeque<PathBuf>,
    tx: Sender<DecodeCompletion>,
    rx: Receiver<DecodeCompletion>,
    preview_tx: Sender<(u64, rv_domain::DecodedImage)>,
    pub(crate) previews: Receiver<(u64, rv_domain::DecodedImage)>,
    pub(crate) wake: Option<Wake>,
    cache: LruImageCache,
}

impl PrefetchCoordinator {
    pub fn new(codecs: Arc<CodecRegistry>, budget_bytes: usize) -> Self {
        let (tx, rx) = bounded(2);
        let (preview_tx, previews) = bounded(1);
        Self {
            codecs,
            generation: 0,
            wanted: None,
            running: HashSet::new(),
            invalidated: HashSet::new(),
            neighbors: VecDeque::new(),
            tx,
            rx,
            preview_tx,
            previews,
            wake: None,
            cache: LruImageCache::new(budget_bytes),
        }
    }
    pub fn current_generation(&self) -> u64 {
        self.generation
    }
    pub fn advance_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.wanted = None;
        self.neighbors.clear();
        self.generation
    }
    pub fn cache(&self) -> &LruImageCache {
        &self.cache
    }
    pub fn cache_mut(&mut self) -> &mut LruImageCache {
        &mut self.cache
    }
    pub fn invalidate(&mut self, path: &Path) {
        self.cache.invalidate(path);
        if self.running.contains(path) {
            self.invalidated.insert(path.into());
        }
    }
    pub fn request_active(&mut self, path: PathBuf) -> Option<Arc<MediaContent>> {
        self.advance_generation();
        if self.wake.is_none() {
            if let Some(hit) = self.cache.get(&path) {
                return Some(hit);
            }
        }
        self.wanted = Some(path);
        self.pump();
        None
    }
    pub fn schedule_prefetch(&mut self, paths: Vec<PathBuf>) {
        self.neighbors = paths.into_iter().take(5).collect();
        self.pump();
    }
    // One speculative slot. A foreground request may use either slot or
    // adopt an existing job without restarting its file read.
    fn pump(&mut self) {
        if self.running.len() >= 2 {
            return;
        }
        let active = self.wanted.is_some();
        let path = if let Some(path) = &self.wanted {
            if self.running.contains(path) {
                return;
            }
            path.clone()
        } else {
            if !self.running.is_empty() {
                return;
            }
            loop {
                let Some(path) = self.neighbors.pop_front() else {
                    return;
                };
                if !self.cache.contains(&path) {
                    break path;
                }
            }
        };
        self.running.insert(path.clone());
        let generation = self.generation;
        let cached = self
            .cache
            .entries
            .to_back(&path)
            .map(|e| (e.fingerprint, e.content.clone()));
        let codecs = self.codecs.clone();
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let preview = self.preview_tx.clone();
        let budget = self.cache.budget_bytes();
        rayon::spawn(move || {
            let fingerprint = FileFingerprint::from_path(&path);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if let Some((fp, content)) = cached {
                    if fp.is_some() && fp == fingerprint {
                        return Ok(content);
                    }
                }
                if !active && fingerprint.is_some_and(|f| f.file_size > budget as u64 / 2) {
                    return Err(AppError::InvalidEdit("Prefetch budget exceeded".into()));
                }
                let side = if active
                    && wake.is_some()
                    && fingerprint.is_some_and(|f| f.file_size >= 2_000_000)
                {
                    1024
                } else {
                    0
                };
                let media = codecs.decode_with_preview(&path, side, |image| {
                    if preview.try_send((generation, image)).is_ok() {
                        if let Some(w) = &wake {
                            w();
                        }
                    }
                })?;
                if fingerprint != FileFingerprint::from_path(&path) {
                    return Err(AppError::Io {
                        path: path.clone(),
                        reason: "File changed during decode".into(),
                    });
                }
                Ok(Arc::new(media))
            }))
            .unwrap_or_else(|_| {
                Err(AppError::DecodeFailed {
                    path: path.clone(),
                    reason: "Decoder failed".into(),
                })
            });
            let _ = tx.send(DecodeCompletion {
                generation,
                path,
                is_prefetch: !active,
                fingerprint,
                result,
            });
            if let Some(w) = wake {
                w();
            }
        });
    }
    fn finish(&mut self, mut msg: DecodeCompletion) -> Option<DecodeCompletion> {
        self.running.remove(&msg.path);
        if self.invalidated.remove(&msg.path) {
            self.pump();
            return None;
        }
        if let Ok(ref content) = msg.result {
            self.cache
                .insert_with_fingerprint(msg.path.clone(), content.clone(), msg.fingerprint);
        }
        let current = self.wanted.as_ref() == Some(&msg.path);
        if current {
            self.wanted = None;
            msg.generation = self.generation;
            msg.is_prefetch = false;
        }
        self.pump();
        current.then_some(msg)
    }
    pub fn drain_completions(&mut self) -> Vec<DecodeCompletion> {
        let mut out = Vec::new();
        while let Ok(msg) = self.rx.try_recv() {
            if let Some(m) = self.finish(msg) {
                out.push(m);
            }
        }
        out
    }
    pub fn recv_blocking(&mut self) -> Option<DecodeCompletion> {
        while self.wanted.is_some() {
            let msg = self.rx.recv().ok()?;
            if let Some(m) = self.finish(msg) {
                return Some(m);
            }
        }
        None
    }
}

impl std::fmt::Debug for PrefetchCoordinator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrefetchCoordinator")
            .field("generation", &self.generation)
            .field("running", &self.running.len())
            .finish()
    }
}
