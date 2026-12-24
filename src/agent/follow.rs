//! Goes along with a program in the sandbox until nothing of it is left.

use tokio_util::sync::CancellationToken;

use super::watch::{Limit, Watch};
use crate::pty::{Ended, Piped, Stopped};

/// Why we ended a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cut {
    /// Somebody wanted it.
    Stopped,
    Limit(Limit),
}

pub(super) struct Followed {
    pub cut: Option<Cut>,
    /// `None` if a signal ended it.
    pub code: Option<i32>,
    /// Whether something of it still runs, in spite of all.
    pub is_left: bool,
}

enum Next {
    Piece(Option<Vec<u8>>),
    Cut(Cut),
    Over,
}

/// `take` gets all that the program writes, and says whether it may go on. If
/// not, it is ended at once.
pub(super) async fn follow(
    piped: &Piped,
    watch: &mut Watch,
    stop: &CancellationToken,
    mut take: impl FnMut(&[u8], &mut Watch) -> bool,
) -> Followed {
    let mut is_silent = false;
    let cut = loop {
        let next = tokio::select! {
            biased;
            () = stop.cancelled() => Next::Cut(Cut::Stopped),
            limit = watch.over() => Next::Cut(Cut::Limit(limit)),
            piece = piped.read(), if !is_silent => Next::Piece(piece),
            // It can go on for long without its output.
            _ = piped.wait(), if is_silent => Next::Over,
        };
        match next {
            Next::Piece(Some(piece)) => {
                if !take(&piece, watch) {
                    piped.end_now();
                }
            }
            Next::Piece(None) => is_silent = true,
            Next::Cut(cut) => break Some(cut),
            Next::Over => break None,
        }
    };
    if cut == Some(Cut::Limit(Limit::Room)) {
        // It could go on writing while it takes its time.
        piped.end_now();
    }
    // Its last words can still say what it has cost. And if nobody read them, it
    // could wait for that instead of ending.
    let rest = async {
        while let Some(piece) = piped.read().await {
            if !take(&piece, watch) {
                piped.end_now();
            }
        }
    };
    let (stopped, ()) = tokio::join!(piped.stop(), rest);
    let code = match piped.wait().await {
        Ended::Code(code) => Some(code),
        Ended::Signal(_) => None,
    };
    Followed {
        cut,
        code,
        is_left: stopped != Stopped::Gone,
    }
}
