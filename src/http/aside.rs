//! Reads large answers where they hold up nobody.

use std::panic::resume_unwind;

use tokio::task::spawn_blocking;

/// In bytes. The engine has one thread, which larger answers would hold up.
const LARGE: usize = 1024 * 1024;

/// Does this work on an answer of this size, on another thread if it is large. A
/// panic goes on here. `None` if the program is stopping.
pub(crate) async fn aside<T: Send + 'static>(
    size: usize,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    if size <= LARGE {
        return Some(work());
    }
    match spawn_blocking(work).await {
        Ok(done) => Some(done),
        Err(lost) => match lost.try_into_panic() {
            Ok(panic) => resume_unwind(panic),
            Err(_) => None,
        },
    }
}
