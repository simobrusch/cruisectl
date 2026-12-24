//! A thread that lives as long as this process and starts the programs.
//!
//! `bwrap --die-with-parent` ends a program with the *thread* that started it,
//! and the threads of tokio come and go.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;

type Work = Box<dyn FnOnce() + Send>;

static STARTER: Mutex<Option<Sender<Work>>> = Mutex::new(None);

/// Does this on the lasting thread and waits for it.
pub(super) fn on_lasting_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<T> {
    let (sender, receiver) = channel();
    let work = Box::new(move || {
        let _ = sender.send(work());
    });
    let is_gone = |_| io::Error::other("the starter is gone");
    starter()?.send(work).map_err(is_gone)?;
    receiver
        .recv()
        .map_err(|_| io::Error::other("the start failed"))
}

fn starter() -> io::Result<Sender<Work>> {
    let mut starter = STARTER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(sender) = &*starter {
        return Ok(sender.clone());
    }
    let (sender, receiver) = channel::<Work>();
    let name = "program starter".to_string();
    thread::Builder::new().name(name).spawn(move || {
        for work in receiver {
            // If the thread ended, all programs would.
            let _ = catch_unwind(AssertUnwindSafe(work));
        }
    })?;
    *starter = Some(sender.clone());
    Ok(sender)
}

/// Lets the thread end once it has nothing more to do. In a killed engine it can be
/// the first one that ends.
#[cfg(test)]
pub(super) fn end() {
    *STARTER.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_survives_a_panic() {
        let id = || on_lasting_thread(|| thread::current().id());
        let before = id().expect("should run");
        let panicked = on_lasting_thread(|| panic!("on purpose"));
        assert!(panicked.is_err());
        assert_eq!(id().expect("should run"), before);
    }
}
