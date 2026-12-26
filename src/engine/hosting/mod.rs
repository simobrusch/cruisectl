//! Runs the works of agents in the engine: it starts them, tells them the settings,
//! shows them and passes on what the user wants.

mod folders;
mod live;
mod logins;
mod real;
mod requests;
mod reviewer;
mod settings;
mod shown;
mod sources;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::{MissedTickBehavior, interval, sleep};
use tokio_util::sync::CancellationToken;

use self::live::Live;
pub use self::logins::AgentLogins;
pub use self::settings::ReadSettings;
use self::settings::Reader;
use self::shown::view;
#[cfg(test)]
pub(super) use self::sources::Now;
use super::Engine;
use super::state::State;
use super::trouble::Source;
use super::works::{Book, Folders, Outside, Settings, StoreBook, Works};
use crate::config::Config;
use crate::store::SavedWork;

/// How often the settings are read again, and the logins are looked at.
const PAUSE: Duration = Duration::from_secs(60);
/// The longest pause between two tries to check a login.
const LONGEST_PAUSE: Duration = Duration::from_secs(5 * 60);

/// The works and what the engine needs for them.
pub struct Host {
    works: Works,
    folders: Arc<dyn Folders>,
    logins: Arc<dyn AgentLogins>,
    settings: Reader,
    /// Whether works wait for the settings, or may do so.
    has_waiting: AtomicBool,
    /// Why no story can be handed over at all.
    closed: Option<&'static str>,
    /// For agents in terminals. Without it, there are none.
    live: Option<Live>,
    ending: CancellationToken,
    /// Whether the logins were looked at since the start.
    is_settled: watch::Sender<bool>,
}

impl Host {
    pub fn new(outside: Outside, logins: Arc<dyn AgentLogins>, settings: ReadSettings) -> Self {
        Self {
            folders: outside.folders.clone(),
            works: Works::new(outside, Settings::default()),
            logins,
            settings: Reader::new(settings),
            // Nobody has looked yet.
            has_waiting: AtomicBool::new(true),
            closed: None,
            live: None,
            ending: CancellationToken::new(),
            is_settled: watch::Sender::new(false),
        }
    }

    /// Takes no story, for this reason.
    #[must_use]
    pub fn closed(self, why: &'static str) -> Self {
        Self {
            closed: Some(why),
            ..self
        }
    }

    #[must_use]
    fn with_live(self, live: Live) -> Self {
        Self {
            live: Some(live),
            ..self
        }
    }
}

impl Engine {
    /// The place where works are saved.
    pub(super) fn book(&self) -> StoreBook {
        let engine = self.weak();
        StoreBook::new(self.lock().store.shared()).telling(move |ready| {
            if let Some(engine) = engine.upgrade() {
                engine.learn_mark(ready);
            }
        })
    }

    /// Whether an engine before has left works that aren't over, or may have.
    async fn has_open_works(&self) -> bool {
        let is_open = |saved: &SavedWork| !saved.work.phase.is_over();
        self.book().works().await.map_or(true, |works| {
            !works.problems.is_empty() || works.items.iter().any(is_open)
        })
    }

    /// Runs the works until the engine stops. Call it once, when surely no other
    /// engine of this profile runs.
    pub(super) async fn run_works(&self) {
        let Some(host) = self.host() else {
            return;
        };
        let running = async {
            let has_waiting = self.has_open_works().await;
            host.has_waiting.store(has_waiting, Ordering::Relaxed);
            tokio::join!(
                self.look_after_logins(&host),
                self.drive(&host),
                host.folders.clean_up(),
                self.take_over_left(&host),
            )
        };
        host.ending.run_until_cancelled(running).await;
    }

    /// Lets no step begin any more, and waits until those that run have ended and are
    /// saved.
    pub(super) async fn close_works(&self) {
        if let Some(host) = self.host() {
            host.ending.cancel();
            tokio::join!(host.works.close(), host.close_live());
            self.show_works(&host);
        }
    }

    /// Settles what an engine before has left, and also what steps leave from now on.
    async fn look_after_logins(&self, host: &Host) {
        let mut pause = PAUSE;
        loop {
            let logins = host.logins.settle().await;
            self.tell(Source::AgentLogins, logins.about.into_iter().collect());
            host.is_settled.send_replace(true);
            sleep(pause).await;
            pause = if logins.is_open {
                (pause * 2).min(LONGEST_PAUSE)
            } else {
                PAUSE
            };
        }
    }

    async fn drive(&self, host: &Host) {
        // A step could begin with a login that isn't good any more, though the good
        // one is still there.
        let mut settled = host.is_settled.subscribe();
        let _ = settled.wait_for(|is_settled| *is_settled).await;
        let mut changed = host.works.changed();
        let mut minutes = interval(PAUSE);
        minutes.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = minutes.tick() => {
                    // Without the settings, a work could do what the user doesn't want.
                    let is_known = self.loop_settings(host).await.is_ok();
                    if is_known && !host.works.is_loaded() {
                        self.start(host).await;
                    }
                }
                _ = changed.changed() => {}
            }
            changed.borrow_and_update();
            self.show_works(host);
        }
    }

    async fn start(&self, host: &Host) {
        let started = host.works.start().await;
        let problems = started.unwrap_or_else(|error| vec![error.to_string()]);
        let has_waiting = !host.works.is_loaded();
        host.has_waiting.store(has_waiting, Ordering::Relaxed);
        self.tell(Source::Works, problems);
    }

    /// Reads the settings, which count for the works from now on. If they can't be
    /// read, the last ones stay, and the user hears why.
    async fn loop_settings(&self, host: &Host) -> Result<Config, String> {
        let has_waiting = host.has_waiting.load(Ordering::Relaxed);
        let result = host.settings.read(has_waiting).await;
        let why = result.as_ref().err().map(|why| {
            if has_waiting {
                format!("No agent goes on before this is fixed: {why}")
            } else {
                why.clone()
            }
        });
        self.tell(Source::LoopSettings, why.into_iter().collect());
        let (config, settings) = result?;
        host.works.set_settings(settings);
        Ok(config)
    }

    fn show_works(&self, host: &Host) {
        if !host.works.is_loaded() {
            return;
        }
        let queue = host.works.queue();
        let works = host.works.states().into_iter();
        let works = Some(works.map(|state| view(state, &queue)).collect());
        self.change_if(|state| {
            let is_new = state.works != works;
            state.works = works;
            is_new
        });
    }

    /// These are all problems of this source now.
    fn tell(&self, source: Source, problems: Vec<String>) {
        self.change_if(|state| {
            let before = state.trouble.lines(false);
            state.trouble.clear(source);
            state.trouble.add(source, problems);
            state.trouble.lines(false) != before
        });
    }

    /// Shows the state only if something changed, since this is done all the time.
    fn change_if(&self, change: impl FnOnce(&mut State) -> bool) {
        let mut state = self.lock();
        if !state.stop.is_on && change(&mut state) {
            self.publish(&mut state);
        }
    }
}
