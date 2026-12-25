//! How the engine starts and ends sessions.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep_until};
use uuid::Uuid;

use super::begin::{CRASHED, Start, left_note};
use super::own::OwnSession;
use super::{Told, pty_size};
use crate::clean::clean;
use crate::engine::Engine;
use crate::engine::state::State;
use crate::ports::DemoAgent;
use crate::pty::{Launch, Limits};
use crate::store::{Program, SavedSession};
use crate::terminal::{Colors, Size};

/// Between two snapshots because of what the sessions tell.
const PAUSE: Duration = Duration::from_millis(200);
const NO_SANDBOX: &str = "An agent only starts in a sandbox. Please report this.";
const BESIDE_AN_AGENT: &str = "An agent works in this folder. Don't switch branches or commit here \
     before it has ended, or cruisectl stops it.";
const USUAL_SHELL: &str = "/bin/sh";

/// A session to start. Its folder has to be a full path without links.
pub struct NewSession {
    pub id: Uuid,
    pub program: Program,
    pub launch: Launch,
    pub size: Size,
    pub colors: Colors,
    /// The agent's own name for the conversation. Without one, the session can't
    /// be resumed.
    pub conversation: Option<String>,
    /// The ended session whose conversation goes on.
    pub resumes: Option<Uuid>,
    /// A script that plays an agent, so it needs no sandbox.
    #[cfg(test)]
    pub is_fake: bool,
}

impl NewSession {
    /// The program gets the size of the screen, whatever `launch` says.
    pub fn new(program: Program, launch: Launch, size: Size) -> Self {
        Self {
            id: Uuid::new_v4(),
            program,
            launch,
            size,
            colors: Colors::default(),
            conversation: None,
            resumes: None,
            #[cfg(test)]
            is_fake: false,
        }
    }
}

impl Engine {
    /// Returns the ID of the session once its program runs, or a text for the
    /// user. Nothing but this and [`Engine::start_shell`] starts one.
    pub async fn start_session(&self, new: NewSession) -> Result<Uuid, String> {
        if self.lacks_sandbox(&new) {
            return Err(NO_SANDBOX.into());
        }
        let NewSession {
            id,
            program,
            launch,
            size,
            colors,
            conversation,
            resumes,
            ..
        } = new;
        let account = {
            let mut state = self.lock();
            if let Some(old) = resumes
                && !state.own.claim(old)
            {
                return Err("This session can't be resumed.".into());
            }
            // The conversation goes on about the story of its own account.
            match resumes {
                Some(old) => state.own.account_of(old),
                None => state.whose.account.clone(),
            }
        };
        let account = account.filter(|_| program != Program::Shell);
        let folder = launch.folder.clone();
        let start = Start {
            id,
            is_agent: program != Program::Shell,
            launch,
            size,
            colors,
        };
        let started = self.terminals().start(start).await;
        if let (Err(_), Some(old)) = (&started, resumes) {
            self.lock().own.unclaim(old);
        }
        let news = started?;
        let told = news.borrow().clone();
        let saved = SavedSession {
            id,
            account,
            program,
            folder,
            conversation,
            state: told.state,
            since: told.since,
            notes: told.notes,
        };
        let session = OwnSession::new(saved, news.clone());
        self.change(|state| state.add_session(session, resumes));
        let engine = self.clone();
        tokio::spawn(async move { engine.follow_session(id, news).await });
        Ok(id)
    }

    /// Whether it is a real agent that could reach everything that the user may.
    fn lacks_sandbox(&self, new: &NewSession) -> bool {
        let is_fake = self.lock().demo;
        #[cfg(test)]
        let is_fake = is_fake || new.is_fake;
        let is_safe = matches!(new.launch.limits, Limits::Agent { .. });
        new.program != Program::Shell && !is_safe && !is_fake
    }

    /// Starts the programs that play the agents of a demo. Without them, it only
    /// shows less.
    pub async fn start_demo(&self, folder: &Path) {
        let Ok(folder) = real_folder(folder) else {
            return;
        };
        for DemoAgent { session, launch } in self.ports().agents.of_demo(&folder) {
            let program = Program::Agent {
                agent: session.agent,
                story: session.story,
                repo: session.repo,
            };
            let size = Size {
                columns: 80,
                rows: 24,
            };
            let new = NewSession {
                id: session.id,
                ..NewSession::new(program, launch, size)
            };
            if let Err(error) = self.start_session(new).await {
                tracing::warn!("could not start an agent of the demo: {error}");
            }
        }
    }

    /// Starts the user's own shell.
    pub async fn start_shell(
        &self,
        folder: PathBuf,
        size: Size,
        colors: Colors,
    ) -> Result<Uuid, String> {
        self.start_shell_with(environment(), folder, size, colors)
            .await
    }

    /// With these variables of the user.
    pub(in crate::engine) async fn start_shell_with(
        &self,
        env: Vec<(String, String)>,
        folder: PathBuf,
        size: Size,
        colors: Colors,
    ) -> Result<Uuid, String> {
        let root = self.work_root();
        let real = spawn_blocking(move || {
            let folder = real_folder(&folder)?;
            let is_near = root.is_some_and(|root| is_near_work_folders(&folder, &root));
            Ok::<_, String>((folder, is_near))
        });
        let (folder, is_near) = real.await.map_err(|_| CRASHED.to_string())??;
        let (has_agent, had_agent) = {
            let own = &self.lock().own;
            (own.has_agent_at_work_in(&folder), own.has_agent_in(&folder))
        };
        let is_set = |(name, value): &&(String, String)| name == "SHELL" && !value.is_empty();
        let shell = env.iter().find(is_set).map(|(_, value)| value.as_str());
        let launch = Launch {
            program: shell.unwrap_or(USUAL_SHELL).into(),
            args: Vec::new(),
            size: pty_size(size),
            limits: Limits::CleanUpOnly {
                in_work_folder: is_near || had_agent,
            },
            folder,
            env,
        };
        let new = NewSession {
            colors,
            ..NewSession::new(Program::Shell, launch, size)
        };
        let id = self.start_session(new).await?;
        if has_agent {
            self.change(|state| {
                state.remark(id, vec![BESIDE_AN_AGENT.into()]);
            });
        }
        Ok(id)
    }

    /// As if it had started a program. Whoever has the sender plays it.
    #[cfg(test)]
    pub fn pretend(&self, saved: SavedSession) -> watch::Sender<Told> {
        let id = saved.id;
        let (told, news) = watch::channel(Told {
            state: saved.state.clone(),
            since: saved.since,
            notes: saved.notes.clone(),
            unwatched_since: None,
        });
        let session = OwnSession::new(saved, news.clone());
        self.change(|state| state.add_session(session, None));
        let engine = self.clone();
        tokio::spawn(async move { engine.follow_session(id, news).await });
        told
    }

    /// Takes over what the session tells, until its end.
    async fn follow_session(&self, id: Uuid, mut news: watch::Receiver<Told>) {
        // The session may have told something since it was added.
        news.mark_changed();
        while news.changed().await.is_ok() {
            tokio::select! {
                biased;
                _ = news.wait_for(|told| told.state.is_over()) => {
                    self.publish_if(|state| state.take_news(id));
                    return;
                }
                () = self.take_all_news() => {}
            }
        }
    }

    /// One snapshot has the news of all sessions, since a large one costs a lot.
    /// Giving up the wait loses nothing.
    async fn take_all_news(&self) {
        let mut next = self.next_news().lock().await;
        sleep_until(*next).await;
        if self.publish_if(State::take_all_news) {
            *next = Instant::now() + PAUSE;
        }
    }

    /// Returns whether there was anything to publish.
    fn publish_if(&self, take: impl FnOnce(&mut State) -> bool) -> bool {
        let mut state = self.lock();
        let is_new = !state.stop.is_on && take(&mut state);
        if is_new {
            self.publish(&mut state);
        }
        is_new
    }

    /// Ends all programs and waits for that, but no longer than this. From now on
    /// none starts any more.
    pub async fn end_sessions(&self, limit: Duration) {
        let left = self.terminals().end_all(limit).await;
        for (_, processes) in &left {
            for one in processes {
                tracing::warn!("could not end {} ({})", clean(&one.name), one.id);
            }
        }
        let notes = left
            .iter()
            .map(|(id, processes)| (*id, left_note(processes)));
        let notes: Vec<_> = notes.collect();
        self.change(|state| state.end_sessions(&notes));
    }
}

/// Those of the engine, which has them from the UI that started it.
fn environment() -> Vec<(String, String)> {
    let texts = |(name, value): (OsString, OsString)| {
        Some((name.into_string().ok()?, value.into_string().ok()?))
    };
    std::env::vars_os().filter_map(texts).collect()
}

/// Whether agents have work folders inside, around or at this folder. What an agent left
/// there stays, however long ago its session was. All are below `root`.
fn is_near_work_folders(folder: &Path, root: &Path) -> bool {
    // Without a look into it, there could be some.
    let has_some = || root.read_dir().map_or(true, |mut all| all.next().is_some());
    folder.starts_with(root) || root.starts_with(folder) && root.exists() && has_some()
}

/// The full path without links, or a text for the user.
fn real_folder(folder: &Path) -> Result<PathBuf, String> {
    let real = folder.canonicalize().ok().filter(|real| real.is_dir());
    real.ok_or_else(|| {
        let folder = folder.display();
        format!("The folder {folder} doesn't exist or can't be opened.")
    })
}
