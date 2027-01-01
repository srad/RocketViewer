//! A single running task, a replaceable pending task and a single result.
use crate::cache::Wake;
use std::sync::{Arc, Mutex};
type Job<T> = Box<dyn FnOnce() -> T + Send>;
struct Slot<T> {
    running: bool,
    epoch: u64,
    next: Option<Job<T>>,
    result: Option<T>,
}
pub struct Latest<T>(Arc<Mutex<Slot<T>>>);
impl<T> std::fmt::Debug for Latest<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Latest")
    }
}
impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Slot {
            running: false,
            epoch: 0,
            next: None,
            result: None,
        })))
    }
}
impl<T: Send + 'static> Latest<T> {
    pub fn take(&self) -> Option<T> {
        self.0.lock().unwrap().result.take()
    }
    pub fn cancel(&self) {
        let mut slot = self.0.lock().unwrap();
        slot.epoch = slot.epoch.wrapping_add(1);
        slot.next = None;
        slot.result = None;
    }
    pub fn submit(&self, wake: Wake, job: impl FnOnce() -> T + Send + 'static) {
        self.cancel();
        let mut slot = self.0.lock().unwrap();
        slot.next = Some(Box::new(job));
        if slot.running {
            return;
        }
        slot.running = true;
        let shared = self.0.clone();
        drop(slot);
        rayon::spawn(move || loop {
            let (job, epoch) = {
                let mut s = shared.lock().unwrap();
                let Some(job) = s.next.take() else {
                    s.running = false;
                    return;
                };
                (job, s.epoch)
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            let mut s = shared.lock().unwrap();
            if epoch == s.epoch {
                match result {
                    Ok(value) => s.result = Some(value),
                    Err(_) => tracing::error!("Worker failed"),
                }
                drop(s);
                wake();
            }
        });
    }
}
