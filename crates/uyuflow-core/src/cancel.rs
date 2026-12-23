//! Cooperative cancellation and progress reporting for background work.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Cheap clonable handle shared between the UI and a worker thread.
#[derive(Debug, Clone)]
pub struct Job {
    inner: Arc<Inner>,
    /// Start and width of the share of the whole work that this handle reports on.
    share: (f64, f64),
}

impl Default for Job {
    fn default() -> Self {
        Self { inner: Arc::default(), share: (0.0, 1.0) }
    }
}

#[derive(Debug, Default)]
struct Inner {
    cancelled: AtomicBool,
    /// Progress in 1/10000.
    progress: AtomicU32,
}

impl Job {
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Relaxed)
    }

    /// Handle for one step of a longer job: it is cancelled with the job, and its own progress from
    /// 0 to 1 moves the job from `from` to `to`.
    pub fn part(&self, from: f64, to: f64) -> Self {
        let (start, width) = self.share;
        Self { inner: Arc::clone(&self.inner), share: (start + from * width, (to - from) * width) }
    }

    /// Records progress as a fraction in `0..=1`.
    pub fn set_progress(&self, fraction: f64) {
        let v = ((self.share.0 + fraction.clamp(0.0, 1.0) * self.share.1) * 10_000.0) as u32;
        self.inner.progress.store(v, Ordering::Relaxed);
    }

    pub fn progress(&self) -> f32 {
        self.inner.progress.load(Ordering::Relaxed) as f32 / 10_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_share_the_flag_and_map_the_progress() {
        let job = Job::default();
        let half = job.part(0.5, 1.0);
        half.set_progress(0.5);
        assert_eq!(job.progress(), 0.75);
        half.part(0.0, 0.2).set_progress(1.0);
        assert_eq!(job.progress(), 0.6);
        half.cancel();
        assert!(job.is_cancelled());
    }
}
