//! The talk with one client.

use std::future::{pending, poll_fn};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;
use uuid::Uuid;

use super::Server;
use super::details::{Asking, write_details};
use super::fit::write_snapshot;
use super::looking::Looking;
use crate::cli::Service;
use crate::domain::work::WorkRequest;
use crate::domain::{
    Action, Consent, Errand, JiraAccount, PostRequest, Snapshot, SprintRequest, StoryRequest,
};
use crate::engine::sessions::Desk;
use crate::engine::sync::Feed;
use crate::protocol::{FrameError, PROTOCOL, ToEngine, ToUi, read_frame, write_frame};

const HELLO_LIMIT: Duration = Duration::from_secs(5);
/// How many actions of one client may run or wait for their outcome to be read.
pub(super) const OPEN_ACTIONS: usize = 256;

/// Why a connection was closed. Never says what a message was about.
#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    #[error("{0}")]
    Frame(#[from] FrameError),
    #[error("it did not say hello")]
    NoHello,
    #[error("it does not read the outcomes of its actions")]
    TooSlow,
    #[error("it sent a message that does not fit here")]
    Unexpected,
}

/// Counts a client while it is connected, and forgets its undo steps after.
struct Presence<'a> {
    server: &'a Server,
    client: Uuid,
}

impl<'a> Presence<'a> {
    fn new(server: &'a Server) -> Self {
        server.clients.send_modify(|clients| *clients += 1);
        let client = Uuid::new_v4();
        server.engine.show_client(client, None);
        Self { server, client }
    }
}

impl Drop for Presence<'_> {
    fn drop(&mut self) {
        self.server.engine.forget_client(self.client);
        self.server.clients.send_modify(|clients| *clients -= 1);
    }
}

impl Server {
    /// Talks with a client until it leaves, breaks the rules or the engine stops.
    pub(super) async fn serve(
        &self,
        mut reader: impl AsyncRead + Unpin,
        mut writer: impl AsyncWrite + Unpin,
    ) -> Result<(), ConnectionError> {
        let hello = tokio::select! {
            hello = timeout(HELLO_LIMIT, read_frame(&mut reader)) => hello,
            () = self.stop.cancelled() => return Ok(()),
        };
        let protocol = match hello.map_err(|_| ConnectionError::NoHello)?? {
            Some(ToEngine::Hello { protocol }) => protocol,
            Some(_) => return Err(ConnectionError::NoHello),
            None => return Ok(()),
        };
        let welcome = ToUi::Welcome {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").to_string(),
            busy: self.engine.busy_sessions(),
        };
        write_frame(&mut writer, &welcome).await?;
        if protocol != PROTOCOL {
            return self.only_stop(reader, writer).await;
        }
        let presence = Presence::new(self);
        let engine = self.engine.clone();
        // The window before this one may have been closed with an open editor.
        self.begin(async move {
            engine.gather_texts().await;
            engine.gather_posts().await;
        })
        .await;
        let (outcomes, mut queue) = mpsc::channel(OPEN_ACTIONS);
        // A place for one answer is enough: only the last one counts.
        let (answers, mut told) = mpsc::channel(1);
        let asking = Asking::new(self.engine.clone(), answers);
        let desk = Desk::default();
        let looking = Looking::new(self.engine.clone(), presence.client, desk.clone());
        let mut listening = pin!(self.listen(reader, presence.client, outcomes, asking, looking));
        let reported = tokio::select! {
            result = &mut listening => return result,
            result = self.report(writer, presence.client, &mut queue, &mut told, &desk) => result,
        };
        if reported.is_err() {
            // A client that takes nothing may still ask to stop.
            tokio::select! {
                _ = listening => {}
                () = self.stop.cancelled() => {}
            }
        }
        reported
    }

    /// A client of another version understands nothing but `Bye`.
    async fn only_stop(
        &self,
        mut reader: impl AsyncRead + Unpin,
        mut writer: impl AsyncWrite + Unpin,
    ) -> Result<(), ConnectionError> {
        tokio::select! {
            message = read_frame(&mut reader) => match message? {
                Some(ToEngine::Shutdown) => self.stop.cancel(),
                Some(_) => return Err(ConnectionError::Unexpected),
                None => return Ok(()),
            },
            () = self.farewell.cancelled() => {}
        }
        self.farewell.cancelled().await;
        Ok(write_frame(&mut writer, &ToUi::Bye).await?)
    }

    /// Takes messages until the client leaves. When the engine stops, it takes
    /// no more, lets go of the queues and never returns: the other half still
    /// has to say goodbye.
    async fn listen(
        &self,
        mut reader: impl AsyncRead + Unpin,
        client: Uuid,
        outcomes: mpsc::Sender<ToUi>,
        mut asking: Asking,
        mut looking: Looking,
    ) -> Result<(), ConnectionError> {
        loop {
            let message = tokio::select! {
                // First, so that nothing is taken after a request to stop.
                biased;
                () = self.stop.cancelled() => break,
                message = read_frame(&mut reader) => message?,
            };
            match message {
                Some(ToEngine::Act {
                    id,
                    account,
                    action,
                    confirmed,
                }) => {
                    let place = place_in(&outcomes)?;
                    self.act((client, id, account), action, confirmed, place)
                        .await;
                }
                Some(ToEngine::NewStory {
                    ask,
                    account,
                    request,
                }) => {
                    let place = place_in(&outcomes)?;
                    self.write_story((client, ask, account), *request, place)
                        .await;
                }
                Some(ToEngine::Post {
                    ask,
                    account,
                    request,
                }) => {
                    let place = place_in(&outcomes)?;
                    self.write_post(ask, account, *request, place).await;
                }
                Some(ToEngine::Sprint {
                    ask,
                    account,
                    request,
                }) => {
                    let place = place_in(&outcomes)?;
                    self.change_sprint(ask, account, *request, place).await;
                }
                Some(ToEngine::Details {
                    ask,
                    key,
                    known_comments,
                }) => asking.ask(ask, key, known_comments),
                Some(ToEngine::Look { ask, at }) => asking.look(ask, at),
                Some(ToEngine::Do {
                    id,
                    me,
                    errand,
                    consent,
                }) => {
                    let place = place_in(&outcomes)?;
                    self.do_deed((client, id, me), *errand, consent, place)
                        .await;
                }
                Some(ToEngine::Work { id, request }) => {
                    let place = place_in(&outcomes)?;
                    self.ask_of_works(id, *request, place).await;
                }
                Some(ToEngine::Settle { id, at, is_there }) => {
                    let engine = self.engine.clone();
                    self.begin(async move { engine.settle(&id, at, is_there).await })
                        .await;
                }
                Some(ToEngine::Draft { ask, request }) => {
                    let place = place_in(&outcomes)?;
                    let engine = self.engine.clone();
                    self.begin(async move {
                        let answer = engine.draft(request).await;
                        place.send(ToUi::Draft { ask, answer });
                    })
                    .await;
                }
                Some(ToEngine::OnScreen(item)) => self.engine.show_client(client, item),
                Some(ToEngine::Sync) => {
                    self.engine.try_login_again();
                    self.asked.for_all();
                }
                Some(ToEngine::LoginChanged(service)) => {
                    self.engine.login_changed(service);
                    self.logged_in(feed_of(service));
                }
                Some(ToEngine::LoggedOut(service)) => {
                    self.engine.logged_out(service);
                    self.logged_in(feed_of(service));
                }
                Some(ToEngine::Shutdown) => self.stop.cancel(),
                Some(message) => looking.take(message, &outcomes, &self.actions).await?,
                None => return Ok(()),
            }
        }
        drop((outcomes, asking));
        pending().await
    }

    async fn do_deed(
        &self,
        (client, id, me): (Uuid, u64, Option<String>),
        errand: Errand,
        consent: Consent,
        place: mpsc::OwnedPermit<ToUi>,
    ) {
        let engine = self.engine.clone();
        self.begin(async move {
            let doing = engine.do_deed(client, id, me.as_deref(), errand, &consent);
            // It has many steps, so it's large.
            let outcome = Box::pin(doing).await;
            place.send(ToUi::Outcome { id, outcome });
        })
        .await;
    }

    async fn ask_of_works(&self, id: u64, request: WorkRequest, place: mpsc::OwnedPermit<ToUi>) {
        let engine = self.engine.clone();
        self.begin(async move {
            let outcome = Box::pin(engine.work(request)).await;
            place.send(ToUi::Outcome { id, outcome });
        })
        .await;
    }

    /// Begins the action before it returns, so that actions keep their order.
    /// The rest goes on even if the client leaves.
    async fn act(
        &self,
        (client, id, account): (Uuid, u64, Option<JiraAccount>),
        action: Action,
        confirmed: bool,
        place: mpsc::OwnedPermit<ToUi>,
    ) {
        let engine = self.engine.clone();
        self.begin(async move {
            let act = engine.act_for(account.as_ref(), client, id, action, confirmed);
            let outcome = act.await;
            place.send(ToUi::Outcome { id, outcome });
        })
        .await;
    }

    async fn write_story(
        &self,
        (client, ask, account): (Uuid, u64, Option<JiraAccount>),
        request: StoryRequest,
        place: mpsc::OwnedPermit<ToUi>,
    ) {
        let engine = self.engine.clone();
        self.begin(async move {
            let answer = engine.story(client, account, request).await;
            place.send(ToUi::NewStory { ask, answer });
        })
        .await;
    }

    async fn write_post(
        &self,
        ask: u64,
        account: Option<JiraAccount>,
        request: PostRequest,
        place: mpsc::OwnedPermit<ToUi>,
    ) {
        let engine = self.engine.clone();
        self.begin(async move {
            let answer = Box::pin(engine.post(account, request)).await;
            place.send(ToUi::Post { ask, answer });
        })
        .await;
    }

    async fn change_sprint(
        &self,
        ask: u64,
        account: Option<JiraAccount>,
        request: SprintRequest,
        place: mpsc::OwnedPermit<ToUi>,
    ) {
        let engine = self.engine.clone();
        self.begin(async move {
            // It has many steps, so it's large.
            let answer = Box::pin(engine.sprint(account, request)).await;
            let answer = Box::new(answer);
            place.send(ToUi::Sprint { ask, answer });
        })
        .await;
    }

    /// Goes as far as it can at once, and with the rest on its own.
    async fn begin(&self, work: impl Future<Output = ()> + Send + 'static) {
        let mut acting = Box::pin(work);
        let begun = poll_fn(|context| Poll::Ready(acting.as_mut().poll(context))).await;
        if begun.is_pending() {
            self.actions.spawn(acting);
        }
    }

    /// Sends snapshots, ages and outcomes, and when there are none, what happens in
    /// the terminals. A slow client gets every outcome but only the newest snapshot
    /// and view. After a stop it goes on until all outcomes are sent and no more
    /// changes come, and ends with `Bye`.
    async fn report(
        &self,
        mut writer: impl AsyncWrite + Unpin,
        client: Uuid,
        queue: &mut mpsc::Receiver<ToUi>,
        told: &mut mpsc::Receiver<ToUi>,
        desk: &Desk,
    ) -> Result<(), ConnectionError> {
        let mut updates = self.engine.subscribe();
        let mut ages = self.engine.subscribe_ages();
        write_snapshot(&mut writer, newest(&mut updates)).await?;
        let mut offered = None;
        let mut more_outcomes = true;
        loop {
            let outcome = tokio::select! {
                biased;
                outcome = queue.recv(), if more_outcomes => {
                    more_outcomes = outcome.is_some();
                    outcome
                }
                // The sender is part of the engine, so this cannot fail. The
                // change is still there to be seen below.
                _ = updates.changed() => {
                    updates.mark_changed();
                    None
                }
                // The same goes for this one.
                _ = ages.changed() => {
                    ages.mark_changed();
                    None
                }
                Some(details) = told.recv() => {
                    write_details(&mut writer, details).await?;
                    None
                }
                () = self.farewell.cancelled(), if !more_outcomes => break,
                news = desk.next() => Some(news),
            };
            // Nobody should hear of an outcome before seeing it.
            let is_new = updates.has_changed().unwrap_or(false);
            let snapshot = is_new.then(|| {
                // The snapshot is read after the age, so it is at least as new.
                ages.mark_unchanged();
                newest(&mut updates)
            });
            if is_new || matches!(outcome, Some(ToUi::Outcome { .. })) {
                // It is read after the snapshot, so that nothing is missed. A user
                // who sees the change can undo it, so it goes first.
                let offer = self.engine.undo_offer(client);
                if offer != offered {
                    write_frame(&mut writer, &ToUi::CanUndo(offer.clone())).await?;
                    offered = offer;
                }
            }
            if let Some(snapshot) = snapshot {
                write_snapshot(&mut writer, snapshot).await?;
            } else if ages.has_changed().unwrap_or(false) {
                let ages = ages.borrow_and_update().clone();
                write_frame(&mut writer, &ToUi::Synced(ages)).await?;
            }
            if let Some(outcome) = outcome {
                write_frame(&mut writer, &outcome).await?;
            }
        }
        // All programs have ended by now, so this is not much.
        while let Some(news) = desk.take() {
            write_frame(&mut writer, &news).await?;
        }
        Ok(write_frame(&mut writer, &ToUi::Bye).await?)
    }
}

/// For one answer. Without a place, the client is too slow.
fn place_in(outcomes: &mpsc::Sender<ToUi>) -> Result<mpsc::OwnedPermit<ToUi>, ConnectionError> {
    let place = outcomes.clone().try_reserve_owned();
    place.map_err(|_| ConnectionError::TooSlow)
}

fn feed_of(service: Service) -> Feed {
    match service {
        Service::Jira => Feed::Jira,
        Service::Github => Feed::GitHub,
    }
}

fn newest(updates: &mut watch::Receiver<Arc<Snapshot>>) -> Snapshot {
    let snapshot = Arc::clone(&updates.borrow_and_update());
    Arc::unwrap_or_clone(snapshot)
}
