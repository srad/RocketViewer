use crossbeam_channel::{unbounded, Receiver, Sender};
use rv_codecs::CodecRegistry;
use rv_domain::{AppError, MediaContent};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFingerprint {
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
    entries: HashMap<PathBuf, CacheEntry>,
    order: VecDeque<PathBuf>,
}

impl LruImageCache {
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            budget_bytes: budget_bytes.max(1),
            used_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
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
        self.order.retain(|p| p != path);
        self.order.push_back(path.to_path_buf());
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
            self.order.retain(|p| p != &path);
        }

        let item_bytes = content.byte_len();
        self.entries.insert(
            path.clone(),
            CacheEntry {
                content,
                fingerprint,
            },
        );
        self.order.push_back(path);
        self.used_bytes += item_bytes;

        while self.used_bytes > self.budget_bytes && self.order.len() > 1 {
            if let Some(evicted) = self.order.pop_front().and_then(|o| self.entries.remove(&o)) {
                self.used_bytes = self.used_bytes.saturating_sub(evicted.content.byte_len());
            }
        }
    }

    pub fn invalidate(&mut self, path: &Path) {
        if let Some(removed) = self.entries.remove(path) {
            self.used_bytes = self.used_bytes.saturating_sub(removed.content.byte_len());
            self.order.retain(|p| p != path);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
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

pub struct PrefetchCoordinator {
    codecs: Arc<CodecRegistry>,
    generation: Arc<AtomicU64>,
    in_flight: Arc<Mutex<HashSet<PathBuf>>>,
    tx: Sender<DecodeCompletion>,
    rx: Receiver<DecodeCompletion>,
    cache: LruImageCache,
}

impl std::fmt::Debug for PrefetchCoordinator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrefetchCoordinator")
            .field("generation", &self.current_generation())
            .field("cached_items", &self.cache.len())
            .field("cache_bytes", &self.cache.used_bytes())
            .finish()
    }
}

impl PrefetchCoordinator {
    pub fn new(codecs: Arc<CodecRegistry>, budget_bytes: usize) -> Self {
        let (tx, rx) = unbounded();
        Self {
            codecs,
            generation: Arc::new(AtomicU64::new(0)),
            in_flight: Arc::new(Mutex::new(HashSet::new())),
            tx,
            rx,
            cache: LruImageCache::new(budget_bytes),
        }
    }

    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn advance_generation(&mut self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn cache(&self) -> &LruImageCache {
        &self.cache
    }

    pub fn cache_mut(&mut self) -> &mut LruImageCache {
        &mut self.cache
    }

    pub fn request_active(&mut self, path: PathBuf) -> Option<Arc<MediaContent>> {
        let next_gen = self.advance_generation();
        if let Some(hit) = self.cache.get(&path) {
            return Some(hit);
        }
        self.spawn_decode(path, next_gen, false);
        None
    }

    pub fn schedule_prefetch(&self, paths: Vec<PathBuf>) {
        let target_gen = self.current_generation();
        for path in paths {
            if self.cache.contains(&path) {
                continue;
            }
            if let Ok(mut guard) = self.in_flight.lock() {
                if !guard.insert(path.clone()) {
                    continue;
                }
            }
            self.spawn_decode_tracked(path, target_gen, true);
        }
    }

    fn spawn_decode(&self, path: PathBuf, target_gen: u64, is_prefetch: bool) {
        if let Ok(mut guard) = self.in_flight.lock() {
            guard.insert(path.clone());
        }
        self.spawn_decode_tracked(path, target_gen, is_prefetch);
    }

    fn spawn_decode_tracked(&self, path: PathBuf, target_gen: u64, is_prefetch: bool) {
        let codecs = Arc::clone(&self.codecs);
        let gen_counter = Arc::clone(&self.generation);
        let in_flight = Arc::clone(&self.in_flight);
        let tx = self.tx.clone();

        rayon::spawn(move || {
            struct ClearInFlight {
                set: Arc<Mutex<HashSet<PathBuf>>>,
                path: PathBuf,
            }
            impl Drop for ClearInFlight {
                fn drop(&mut self) {
                    if let Ok(mut g) = self.set.lock() {
                        g.remove(&self.path);
                    }
                }
            }
            let _guard = ClearInFlight {
                set: in_flight,
                path: path.clone(),
            };

            if gen_counter.load(Ordering::Acquire) != target_gen {
                return;
            }
            let fingerprint = FileFingerprint::from_path(&path);
            let result = codecs.decode_file(&path).map(Arc::new);
            if gen_counter.load(Ordering::Acquire) != target_gen {
                return;
            }
            let _ = tx.send(DecodeCompletion {
                generation: target_gen,
                path,
                is_prefetch,
                fingerprint,
                result,
            });
        });
    }

    pub fn drain_completions(&mut self) -> Vec<DecodeCompletion> {
        let mut active_events = Vec::new();
        let current = self.current_generation();
        while let Ok(msg) = self.rx.try_recv() {
            if let Ok(ref content) = msg.result {
                self.cache.insert_with_fingerprint(
                    msg.path.clone(),
                    Arc::clone(content),
                    msg.fingerprint,
                );
            }
            if !msg.is_prefetch && msg.generation == current {
                active_events.push(msg);
            }
        }
        active_events
    }

    pub fn recv_blocking(&mut self) -> Option<DecodeCompletion> {
        let msg = self.rx.recv().ok()?;
        if let Ok(ref content) = msg.result {
            self.cache.insert_with_fingerprint(
                msg.path.clone(),
                Arc::clone(content),
                msg.fingerprint,
            );
        }
        Some(msg)
    }
}
