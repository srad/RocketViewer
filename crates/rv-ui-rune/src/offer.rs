//! Offers RocketViewer as the default app for the format on screen. Windows makes
//! the change in its own dialog, so the offer stays until the default is ours.
use rv_domain::media::{SUPPORTED_IMAGE_EXTENSIONS, SUPPORTED_VIDEO_EXTENSIONS};
use rv_platform::defaults::DefaultApps;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const DECLINED: &str = "default-offer-declined";
const SAMPLES: &str = "default-app";
// Windows saves the choice at some point after its dialog closes and sends no event.
const WATCH_INTERVAL: Duration = Duration::from_millis(500);
const WATCH_ATTEMPTS: u32 = 240;

type Wake = Arc<dyn Fn() + Send + Sync>;

fn worker<T: Send + 'static>(
    wake: Wake,
    task: impl FnOnce() -> T + Send + 'static,
) -> mpsc::Receiver<T> {
    let (send, receive) = mpsc::channel();
    if let Err(e) = std::thread::Builder::new()
        .name("default-apps".into())
        .spawn(move || {
            if send.send(task()).is_ok() {
                wake();
            }
        })
    {
        tracing::warn!(%e, "Cannot start default apps worker");
    }
    receive
}

/// The supported image or video extension of this file, in lower case.
pub fn format(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    SUPPORTED_IMAGE_EXTENSIONS
        .iter()
        .chain(SUPPORTED_VIDEO_EXTENSIONS)
        .copied()
        .find(|e| e.eq_ignore_ascii_case(ext))
}

/// Windows opens the file from its dialog with the chosen app. It gets a sample
/// instead of the photo or video, so the viewer can ignore that start.
pub fn is_sample(file: &Path, data_dir: &Path) -> bool {
    file.parent()
        .and_then(|dir| dir.canonicalize().ok())
        .is_some_and(|dir| {
            data_dir
                .join(SAMPLES)
                .canonicalize()
                .is_ok_and(|d| d == dir)
        })
}

fn write_sample(data_dir: &Path, extension: &str) -> std::io::Result<PathBuf> {
    let dir = data_dir.join(SAMPLES);
    fs::create_dir_all(&dir)?;
    let file = dir.join(format!("RocketViewer.{extension}"));
    fs::write(&file, crate::APP_ICON)?;
    Ok(file)
}

pub struct Offers {
    api: Arc<dyn DefaultApps>,
    dir: PathBuf,
    wake: Wake,
    checked: HashSet<&'static str>,
    offered: HashSet<&'static str>,
    check: Option<(&'static str, mpsc::Receiver<bool>)>,
    opening: Option<mpsc::Receiver<bool>>,
    // Dropping the token ends the watch.
    watch: Option<(&'static str, Arc<()>, mpsc::Receiver<bool>)>,
    declined: bool,
    failed: bool,
}

impl Offers {
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn new(api: Arc<dyn DefaultApps>, dir: PathBuf, wake: Wake) -> Self {
        Self {
            api,
            dir,
            wake,
            checked: HashSet::new(),
            offered: HashSet::new(),
            check: None,
            opening: None,
            watch: None,
            declined: false,
            failed: false,
        }
    }

    pub fn offers(&self, extension: &str) -> bool {
        self.offered.contains(extension)
    }

    /// The default may have changed while another window was active.
    pub fn refocused(&mut self) {
        for ext in &self.offered {
            self.checked.remove(ext);
        }
        if !self.offered.is_empty() {
            (self.wake)();
        }
    }

    pub fn accept(&mut self, extension: &'static str) {
        if self.opening.is_some() {
            return;
        }
        let (api, dir) = (self.api.clone(), self.dir.clone());
        self.opening = Some(worker(self.wake.clone(), move || {
            if api.is_default(extension) == Some(true) {
                return true;
            }
            match write_sample(&dir, extension) {
                Ok(sample) if api.choose(&sample) => return true,
                Ok(_) => {}
                Err(e) => tracing::warn!(%e, "Could not write the default app sample"),
            }
            api.open_settings()
        }));
        let (api, token) = (self.api.clone(), Arc::new(()));
        let active = Arc::downgrade(&token);
        let watch = worker(self.wake.clone(), move || {
            (0..WATCH_ATTEMPTS)
                .map(|_| std::thread::sleep(WATCH_INTERVAL))
                .take_while(|()| active.strong_count() > 0)
                .any(|()| api.is_default(extension) == Some(true))
        });
        self.watch = Some((extension, token, watch));
    }

    pub fn decline(&mut self) {
        self.declined = true;
        self.watch = None;
        self.offered.clear();
        if let Err(e) =
            fs::create_dir_all(&self.dir).and_then(|()| fs::write(self.dir.join(DECLINED), b"1"))
        {
            tracing::warn!(%e, "Could not save the declined default app offer");
        }
    }

    pub fn open_settings(&mut self) {
        if self.opening.is_none() {
            let api = self.api.clone();
            self.opening = Some(worker(self.wake.clone(), move || api.open_settings()));
        }
    }

    /// Whether Windows could open neither its dialog nor Settings since the last call.
    pub fn take_failure(&mut self) -> bool {
        std::mem::take(&mut self.failed)
    }

    /// `visible` is the format whose offer can be shown now, `loading` holds back new
    /// checks so they never compete with decoding.
    pub fn poll(&mut self, visible: Option<&'static str>, loading: bool) -> bool {
        let mut changed = false;
        if let Some((ext, pending)) = self.check.take() {
            match pending.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.check = Some((ext, pending)),
                result => {
                    changed = if result == Ok(true) && !self.declined {
                        self.offered.insert(ext)
                    } else {
                        self.offered.remove(ext)
                    };
                }
            }
        }
        if let Some(pending) = self.opening.take() {
            match pending.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.opening = Some(pending),
                result => {
                    self.failed = result != Ok(true);
                    self.refocused();
                    changed = true;
                }
            }
        }
        if let Some((ext, token, pending)) = self.watch.take() {
            match pending.try_recv() {
                Err(mpsc::TryRecvError::Empty) => self.watch = Some((ext, token, pending)),
                Ok(true) => changed |= self.offered.remove(ext),
                _ => {}
            }
        }
        let Some(ext) = visible else {
            return changed;
        };
        if !loading && !self.declined && self.check.is_none() && self.checked.insert(ext) {
            let (api, dir) = (self.api.clone(), self.dir.clone());
            self.check = Some((
                ext,
                worker(self.wake.clone(), move || {
                    matches!(dir.join(DECLINED).try_exists(), Ok(false))
                        && api.installed()
                        && api.is_default(ext) == Some(false)
                }),
            ));
        }
        changed
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use tempfile::tempdir;

    pub(crate) struct Mock {
        pub installed: bool,
        pub default: Mutex<Option<bool>>,
        pub dialog: bool,
        pub settings: bool,
        pub calls: Mutex<Vec<String>>,
    }
    impl Default for Mock {
        fn default() -> Self {
            Self {
                installed: true,
                default: Mutex::new(Some(false)),
                dialog: true,
                settings: true,
                calls: Mutex::default(),
            }
        }
    }
    impl Mock {
        fn log(&self, call: impl Into<String>) {
            self.calls.lock().unwrap().push(call.into());
        }
        pub fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }
    }
    impl DefaultApps for Mock {
        fn installed(&self) -> bool {
            self.installed
        }
        fn is_default(&self, extension: &str) -> Option<bool> {
            self.log(format!("check {extension}"));
            *self.default.lock().unwrap()
        }
        fn choose(&self, sample: &Path) -> bool {
            assert!(fs::metadata(sample).unwrap().len() > 0);
            let name = sample.file_name().unwrap().to_str().unwrap();
            self.log(format!("choose {name}"));
            self.dialog
        }
        fn open_settings(&self) -> bool {
            self.log("settings");
            self.settings
        }
    }

    pub(crate) fn settle(o: &mut Offers, visible: Option<&'static str>) {
        let start = Instant::now();
        loop {
            o.poll(visible, false);
            if o.check.is_none() && o.opening.is_none() {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::yield_now();
        }
    }

    fn offers(api: &Arc<Mock>, dir: &Path) -> Offers {
        Offers::new(api.clone(), dir.into(), Arc::new(|| {}))
    }

    #[test]
    fn only_formats_of_other_apps_are_offered_by_an_installed_viewer() {
        for (installed, default, expected) in [
            (true, Some(false), true),
            (true, Some(true), false),
            (true, None, false),
            (false, Some(false), false),
        ] {
            let dir = tempdir().unwrap();
            let api = Arc::new(Mock {
                installed,
                default: Mutex::new(default),
                ..Mock::default()
            });
            let mut o = offers(&api, dir.path());
            settle(&mut o, Some("jpg"));
            assert_eq!(o.offers("jpg"), expected, "{installed} {default:?}");
            assert!(!o.offers("png"));
        }
    }

    #[test]
    fn every_supported_image_and_video_format_can_be_offered() {
        let dir = tempdir().unwrap();
        let api = Arc::new(Mock::default());
        let mut o = offers(&api, dir.path());
        for ext in SUPPORTED_IMAGE_EXTENSIONS
            .iter()
            .chain(SUPPORTED_VIDEO_EXTENSIONS)
        {
            let file = PathBuf::from(format!("a/File.{}", ext.to_uppercase()));
            let found = format(&file);
            assert_eq!(found, Some(*ext));
            settle(&mut o, found);
            assert!(o.offers(ext), "{ext}");
            o.accept(ext);
            settle(&mut o, found);
            assert!(api.take().contains(&format!("choose RocketViewer.{ext}")));
        }
        assert_eq!(format(Path::new("a/notes.txt")), None);
        assert_eq!(format(Path::new("a/mp4")), None);
    }

    #[test]
    fn formats_are_checked_once_after_loading() {
        let dir = tempdir().unwrap();
        let api = Arc::new(Mock::default());
        let mut o = offers(&api, dir.path());
        assert!(!o.poll(Some("jpg"), true));
        assert!(o.check.is_none());
        settle(&mut o, None);
        assert!(api.take().is_empty());
        for ext in ["jpg", "png", "jpg"] {
            settle(&mut o, Some(ext));
        }
        assert_eq!(api.take(), ["check jpg", "check png"]);
    }

    #[test]
    fn ignored_offers_return_in_new_windows() {
        let dir = tempdir().unwrap();
        let api = Arc::new(Mock::default());
        for _ in 0..3 {
            let mut o = offers(&api, dir.path());
            settle(&mut o, Some("jpg"));
            assert!(o.offers("jpg"));
            o.refocused();
            settle(&mut o, Some("jpg"));
            assert!(o.offers("jpg"));
        }
    }

    #[test]
    fn declining_ends_all_offers_permanently() {
        let dir = tempdir().unwrap();
        let api = Arc::new(Mock::default());
        let mut o = offers(&api, dir.path());
        settle(&mut o, Some("jpg"));
        o.refocused();
        o.poll(Some("jpg"), false);
        o.decline();
        settle(&mut o, Some("jpg"));
        settle(&mut o, Some("png"));
        assert!(!o.offers("jpg") && !o.offers("png"));
        let mut o = offers(&api, dir.path());
        settle(&mut o, Some("webp"));
        assert!(!o.offers("webp"));
    }

    #[test]
    fn the_offer_stays_until_the_default_changes() {
        let dir = tempdir().unwrap();
        let api = Arc::new(Mock::default());
        let mut o = offers(&api, dir.path());
        settle(&mut o, Some("jpg"));
        api.take();
        o.accept("jpg");
        o.accept("jpg");
        settle(&mut o, Some("jpg"));
        assert_eq!(
            api.take(),
            ["check jpg", "choose RocketViewer.jpg", "check jpg"]
        );
        assert!(!o.take_failure());

        // Dismissed dialog, then a second attempt that succeeds.
        o.refocused();
        settle(&mut o, Some("jpg"));
        assert!(o.offers("jpg"));
        *api.default.lock().unwrap() = Some(true);
        o.refocused();
        settle(&mut o, Some("jpg"));
        assert!(!o.offers("jpg"));
    }

    #[test]
    fn a_late_default_change_ends_the_offer_without_a_focus_change() {
        let dir = tempdir().unwrap();
        let api = Arc::new(Mock::default());
        let mut o = offers(&api, dir.path());
        settle(&mut o, Some("mp4"));
        o.accept("mp4");
        settle(&mut o, Some("mp4"));
        assert!(o.offers("mp4"));
        *api.default.lock().unwrap() = Some(true);
        let start = Instant::now();
        while o.offers("mp4") {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
            o.poll(Some("mp4"), false);
        }
        assert!(o.watch.is_none());
    }

    #[test]
    fn accepting_skips_the_dialog_if_the_default_is_already_ours() {
        let dir = tempdir().unwrap();
        let api = Arc::new(Mock::default());
        let mut o = offers(&api, dir.path());
        settle(&mut o, Some("jpg"));
        *api.default.lock().unwrap() = Some(true);
        api.take();
        o.accept("jpg");
        settle(&mut o, Some("jpg"));
        assert_eq!(api.take(), ["check jpg", "check jpg"]);
        assert!(!o.offers("jpg"));
    }

    #[test]
    fn settings_replace_a_missing_dialog_and_failures_are_reported_once() {
        for settings in [true, false] {
            let dir = tempdir().unwrap();
            let api = Arc::new(Mock {
                dialog: false,
                settings,
                ..Mock::default()
            });
            let mut o = offers(&api, dir.path());
            o.accept("png");
            settle(&mut o, None);
            assert_eq!(
                api.take(),
                ["check png", "choose RocketViewer.png", "settings"]
            );
            assert_eq!(o.take_failure(), !settings);
            assert!(!o.take_failure());
            o.open_settings();
            settle(&mut o, None);
            assert_eq!(api.take(), ["settings"]);
            assert_eq!(o.take_failure(), !settings);
        }
    }

    #[test]
    fn only_files_in_the_sample_folder_are_samples() {
        let dir = tempdir().unwrap();
        let photo = dir.path().join("RocketViewer.jpg");
        assert!(!is_sample(&photo, dir.path()));
        let sample = write_sample(dir.path(), "jpg").unwrap();
        assert!(is_sample(&sample, dir.path()));
        assert!(!is_sample(&photo, dir.path()));
        assert!(!is_sample(Path::new("RocketViewer.jpg"), dir.path()));
    }
}
