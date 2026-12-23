//! Background work that the interface polls once per frame.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use uyuflow_core::cancel::Job;

/// A running computation. Dropping it cancels the work.
pub struct Task<T> {
    pub title: String,
    job: Arc<Job>,
    result: Receiver<Result<T, String>>,
}

impl<T: Send + 'static> Task<T> {
    /// Runs `work` on its own thread and wakes the interface when it ends.
    pub fn spawn(ctx: &egui::Context, title: impl Into<String>, work: impl FnOnce(&Job) -> T + Send + 'static) -> Self {
        let (title, job, ctx) = (title.into(), Arc::new(Job::default()), ctx.clone());
        let (tx, result) = channel();
        let shared = Arc::clone(&job);
        let name = title.clone();
        std::thread::spawn(move || {
            let out = catch_unwind(AssertUnwindSafe(|| work(&shared)));
            // The receiver is gone when the task was dropped; nobody wants the result then.
            let _ = tx.send(out.map_err(|_| format!("{name} stopped because of an internal error")));
            ctx.request_repaint();
        });
        Self { title, job, result }
    }

    /// The result once it is there; `Err` when the work failed unexpectedly.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        match self.result.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(format!("{} ended without a result", self.title))),
        }
    }

    /// Progress 0..=1, or `None` when the work has not reported any.
    pub fn progress(&self) -> Option<f32> {
        Some(self.job.progress()).filter(|p| *p > 0.0)
    }

    pub fn cancel(&self) {
        self.job.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.job.is_cancelled()
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.job.cancel();
    }
}
