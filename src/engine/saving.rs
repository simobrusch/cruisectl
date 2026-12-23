//! Lets a thread of its own save what waits, and tells the user if it fails.

use std::time::Duration;

use tokio::task::spawn_blocking;
use tokio::time::timeout;

use super::core::Engine;
use super::disk::{Disk, Report, Saving};
use super::text;

impl Engine {
    /// Call this after something was added to the queue of the disk. It does not
    /// wait for the disk.
    pub(super) fn save(&self, disk: &Disk) {
        if let Some(mut saving) = disk.begin() {
            let (engine, disk) = (self.clone(), disk.clone());
            tokio::spawn(async move { engine.save_all(&disk, &mut saving).await });
        }
    }

    async fn save_all(&self, disk: &Disk, saving: &mut Saving) {
        loop {
            #[cfg(test)]
            disk.wait_for_slow_disk().await;
            let saver = disk.clone();
            match spawn_blocking(move || saver.save_waiting()).await {
                Ok(reports) => self.take_reports(reports),
                Err(_) => disk.give_up_log(text::REPORT),
            }
            if saving.end() {
                return;
            }
        }
    }

    fn take_reports(&self, reports: Vec<Report>) {
        let mut state = self.lock();
        if state.stop.is_on {
            return;
        }
        let before = state.trouble.lines(state.offline);
        for report in reports {
            state.note_saved(report.source, report.name, report.saved);
        }
        if state.trouble.lines(state.offline) != before {
            self.publish(&mut state);
        }
    }

    /// Returns once all that waits is saved or could not be saved.
    pub(crate) async fn saved(&self) {
        let disk = self.lock().store.clone();
        disk.retry_log();
        self.save(&disk);
        disk.until_idle().await;
    }

    /// The last save. Names in the log file what is not saved in time, or not for
    /// sure: a save that hangs may still work.
    pub(super) async fn save_rest(&self, limit: Duration) {
        // The rest is named below.
        let _ = timeout(limit, self.saved()).await;
        let disk = self.lock().store.clone();
        let lost = disk.close();
        if !lost.is_empty() {
            tracing::error!("these may not be saved: {}", lost.join(", "));
        }
    }
}
