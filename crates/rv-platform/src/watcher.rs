use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rv_domain::{AppError, DomainResult, FsChangeEvent};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};

pub struct DirectoryWatcher {
    _watcher: RecommendedWatcher,
    rx: Receiver<FsChangeEvent>,
}

impl std::fmt::Debug for DirectoryWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectoryWatcher").finish()
    }
}

impl DirectoryWatcher {
    pub fn watch(dir: &Path) -> DomainResult<Self> {
        Self::watch_with_notify(dir, || {})
    }

    pub fn watch_with_notify(
        dir: &Path,
        on_event: impl Fn() + Send + Sync + 'static,
    ) -> DomainResult<Self> {
        let (tx, rx) = mpsc::channel();
        let mut watcher = RecommendedWatcher::new(
            move |res: notify::Result<Event>| match res {
                Ok(event) => {
                    let translated = translate_notify_event(event);
                    if !translated.is_empty() {
                        for domain_event in translated {
                            let _ = tx.send(domain_event);
                        }
                        on_event();
                    }
                }
                Err(err) => {
                    tracing::warn!(error = %err, "directory watcher received notify error");
                }
            },
            Config::default(),
        )
        .map_err(|e| AppError::Io {
            path: dir.to_path_buf(),
            reason: e.to_string(),
        })?;

        watcher
            .watch(dir, RecursiveMode::NonRecursive)
            .map_err(|e| AppError::Io {
                path: dir.to_path_buf(),
                reason: e.to_string(),
            })?;

        Ok(Self {
            _watcher: watcher,
            rx,
        })
    }

    pub fn drain_events(&self) -> Vec<FsChangeEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            events.push(ev);
        }
        events
    }
}

pub fn translate_notify_event(event: Event) -> Vec<FsChangeEvent> {
    match event.kind {
        EventKind::Create(_) => event
            .paths
            .into_iter()
            .map(FsChangeEvent::Created)
            .collect(),
        EventKind::Remove(_) => event
            .paths
            .into_iter()
            .map(FsChangeEvent::Deleted)
            .collect(),
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => event
            .paths
            .into_iter()
            .map(FsChangeEvent::Deleted)
            .collect(),
        EventKind::Modify(ModifyKind::Name(RenameMode::To)) => event
            .paths
            .into_iter()
            .map(FsChangeEvent::Created)
            .collect(),
        EventKind::Modify(ModifyKind::Name(_)) => {
            if event.paths.len() >= 2 {
                vec![FsChangeEvent::Renamed {
                    from: event.paths[0].clone(),
                    to: event.paths[1].clone(),
                }]
            } else {
                event
                    .paths
                    .into_iter()
                    .map(|p| {
                        if p.exists() {
                            FsChangeEvent::Created(p)
                        } else {
                            FsChangeEvent::Deleted(p)
                        }
                    })
                    .collect()
            }
        }
        EventKind::Modify(_) => event
            .paths
            .into_iter()
            .map(FsChangeEvent::Modified)
            .collect(),
        _ => Vec::new(),
    }
}
