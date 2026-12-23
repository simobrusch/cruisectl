//! What the engine does when the user wants something on GitHub.

use tokio::time::timeout;

use super::Engine;
use super::action_log::NOTE_LIMIT;
use super::disk::Disk;
use super::text::STOPPING;
use super::trouble::Source;
use crate::domain::Deed;
use crate::protocol::ActionOutcome;

const OTHER_LOGIN: &str = "Nothing was changed. You are logged in to GitHub as somebody else now. \
    Look at it again first.";
const UNKNOWN_LOGIN: &str = "Nothing was changed. cruisectl doesn't know yet who is logged in to \
    GitHub. Try again after the next sync.";
/// Said to every deed that would have to be sent.
const NO_DEEDS: &str = "Nothing was changed. cruisectl can't do this on GitHub yet.";
const OF_PERSON: &str = "Nothing was changed. A person wrote this, so answer it on GitHub.";
const NOT_SAVED: &str = "Your answer counts for now, but it isn't saved yet. If the engine stops \
    before that, it is lost.";

impl Engine {
    /// Does it only for the GitHub login that the user saw, which is `me`. Returns
    /// once the result can't get lost.
    pub(super) async fn act_on_github(&self, me: Option<&str>, deed: Deed) -> ActionOutcome {
        match self.begin_deed(me, deed) {
            Ok(disk) => until_saved(&disk).await,
            Err(why) => ActionOutcome::Failed(why.into()),
        }
    }

    /// Returns the disk that saves it now.
    fn begin_deed(&self, me: Option<&str>, deed: Deed) -> Result<Disk, &'static str> {
        let mut state = self.lock();
        if state.stop.is_on {
            return Err(STOPPING);
        }
        match (state.github.me_now.as_deref(), me) {
            (None, _) => return Err(UNKNOWN_LOGIN),
            (now, me) if now != me => return Err(OTHER_LOGIN),
            _ => {}
        }
        let Deed::Answer { pr, remark, answer } = deed else {
            return Err(NO_DEEDS);
        };
        if state.github.is_of_person(&pr, &remark) {
            return Err(OF_PERSON);
        }
        state.keep_answer(pr, remark, answer);
        self.publish(&mut state);
        Ok(state.store.clone())
    }
}

async fn until_saved(disk: &Disk) -> ActionOutcome {
    // What the disk still lacks then says enough.
    let _ = timeout(NOTE_LIMIT, disk.until_idle()).await;
    if disk.lacks(Source::SavedAnswers) {
        ActionOutcome::Failed(NOT_SAVED.into())
    } else {
        ActionOutcome::Done(String::new())
    }
}
