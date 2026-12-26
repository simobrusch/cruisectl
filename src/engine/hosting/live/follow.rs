//! Looks after an agent in a terminal until its work is put away.

use std::future::pending;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::sleep;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Live;
use super::start::Started;
use crate::domain::Sha;
use crate::domain::work::WorkPlace;
use crate::engine::Engine;
use crate::engine::hosting::folders::{LiveFolders, Look};

const PUTTING_AWAY: &str = "cruisectl puts its work away now.";
const OTHER_COMMIT: &str = "Another branch or commit was checked out in its folder, so cruisectl \
     stopped it: its files would have got mixed up. Start it again for the story.";

/// What is always said about a session, and what is only said now.
struct Remarks {
    session: Uuid,
    lasting: Vec<String>,
}

impl Engine {
    /// From now on until the work of the agent is put away.
    pub(super) fn look_after(&self, live: &Live, started: Started) {
        let (engine, folders, pause) = (self.clone(), Arc::clone(&live.folders), live.pause);
        live.tasks
            .spawn(async move { engine.follow_agent(folders, started, pause).await });
    }

    async fn follow_agent(&self, folders: Arc<dyn LiveFolders>, started: Started, pause: Duration) {
        let Started {
            session,
            work,
            opening,
            mut login,
            claim,
        } = started;
        let mut about = Remarks {
            session,
            lasting: opening.notes,
        };
        self.say(&about, Vec::new());
        let over = CancellationToken::new();
        let ended = async {
            let has_ended = self.until_ended(session).await;
            over.cancel();
            has_ended
        };
        let watch_login = async {
            if let Some(why) = login.watch(&over).await {
                self.stop_agent(session, why);
            }
        };
        let watch_folder = async {
            while over.run_until_cancelled(sleep(pause)).await.is_some() {
                // It isn't cut off, since it can change marks in the folder.
                self.look_at_folder(&*folders, &work, &opening.commit, &about)
                    .await;
            }
        };
        let (has_ended, (), ()) = tokio::join!(ended, watch_login, watch_folder);
        if !has_ended {
            // It can still renew its login and commit something. The next engine puts
            // its work away, as after a crash of this one.
            return;
        }

        self.say(&about, vec![PUTTING_AWAY.into()]);
        // Before anything else: other agents need a login that was renewed.
        about.lasting.extend(login.finish().await);
        // Also marks what the agent has put there in the last moments.
        match folders.look(&work).await {
            Ok(look) => about.lasting.extend(look.remarks),
            Err(failure) => about.lasting.push(unknown(&failure.why)),
        }
        match folders.take_over(&work).await {
            Ok(what) => about.lasting.extend(what),
            Err(failure) => about.lasting.push(not_taken(&failure.why)),
        }
        folders.leave(&opening.place).await;
        about.lasting.push(put_away(&opening.place.folder));
        self.change(|state| state.note(session, about.lasting));
        drop(claim);
    }

    async fn look_at_folder(
        &self,
        folders: &dyn LiveFolders,
        work: &WorkPlace,
        commit: &Sha,
        about: &Remarks,
    ) {
        match folders.look(work).await {
            Ok(Look {
                commit: now,
                remarks,
            }) => {
                if now.as_ref() != Some(commit) {
                    self.stop_agent(about.session, OTHER_COMMIT.into());
                }
                self.say(about, remarks);
            }
            Err(failure) => self.say(about, vec![unknown(&failure.why)]),
        }
    }

    fn stop_agent(&self, session: Uuid, why: String) {
        self.lock().stops(session, &why);
        // An error means that it has ended by now.
        let _ = self.terminals().stop_because(session, why);
    }

    fn say(&self, about: &Remarks, now: Vec<String>) {
        let all = about.lasting.iter().cloned().chain(now).collect();
        self.change_if(|state| state.remark(about.session, all));
    }

    /// Says whether it has ended. If not, the engine ends and nobody waits for it any
    /// more.
    pub(super) async fn until_ended(&self, session: Uuid) -> bool {
        let news = self.lock().own.news_of(session);
        let given_up = self.terminals().given_up();
        let Some(mut news) = news else {
            // It has told its end already, or was given up.
            return !given_up.is_cancelled();
        };
        let told = async {
            // An error is no end: whoever would have told it is gone.
            if news.wait_for(|told| told.state.is_over()).await.is_err() {
                pending::<()>().await;
            }
        };
        tokio::select! {
            biased;
            () = told => true,
            () = given_up.cancelled() => false,
        }
    }
}

/// The last note of every agent whose work was put away, also if that failed.
pub(super) fn put_away(folder: &Path) -> String {
    format!("Its files are in {}.", folder.display())
}

/// Never as if there was nothing to say.
pub(super) fn unknown(why: &str) -> String {
    format!("Nobody knows whether Git is safe to use in its folder: {why}.")
}

const NOT_TAKEN: &str = "Its commits could not be taken over: ";

/// Whether this note is from [`not_taken`].
pub(super) fn is_not_taken(note: &str) -> bool {
    note.starts_with(NOT_TAKEN)
}

pub(super) fn not_taken(why: &str) -> String {
    format!(
        "{NOT_TAKEN}{why}. They are kept. Start an agent for the story \
         again, and cruisectl tries it first."
    )
}
