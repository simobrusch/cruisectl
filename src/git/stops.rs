//! Lets a test stop the program before any Git command and any step on the disk,
//! as if it had been killed there.

use std::cell::{Cell, RefCell};
use std::future::{Future, pending, poll_fn};
use std::pin::pin;
use std::task::Poll;

thread_local! {
    static LEFT: Cell<Option<usize>> = const { Cell::new(None) };
    static IS_REACHED: Cell<bool> = const { Cell::new(false) };
    static EACH: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
}

/// Goes on, unless a test wants to stop here.
pub(super) async fn here() {
    EACH.with_borrow_mut(|each| {
        if let Some(each) = each {
            each();
        }
    });
    let left = LEFT.get();
    LEFT.set(left.map(|left| left.saturating_sub(1)));
    if left == Some(0) {
        IS_REACHED.set(true);
        pending::<()>().await;
    }
}

/// Calls `each` before every step of this, so that a test can do something in
/// between, as another program would.
pub(super) async fn watch<T>(each: impl FnMut() + 'static, work: impl Future<Output = T>) -> T {
    EACH.set(Some(Box::new(each)));
    let done = work.await;
    EACH.set(None);
    done
}

/// Runs this up to its step number `after`. `None` if it was stopped there.
pub(super) async fn run_until<T>(after: usize, work: impl Future<Output = T>) -> Option<T> {
    LEFT.set(Some(after));
    IS_REACHED.set(false);
    let mut work = pin!(work);
    let done = poll_fn(|context| match work.as_mut().poll(context) {
        Poll::Ready(done) => Poll::Ready(Some(done)),
        Poll::Pending if IS_REACHED.get() => Poll::Ready(None),
        Poll::Pending => Poll::Pending,
    })
    .await;
    LEFT.set(None);
    done
}
