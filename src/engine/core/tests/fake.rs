//! The demo ports with delays and errors that a test chooses.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use jiff::Timestamp;
use tokio::time::{Instant, sleep};
use uuid::Uuid;

use crate::demo;
use crate::domain::samples::status;
use crate::domain::{
    Changed, Content, Created, Denied, FormField, FormKind, HistoryMark, IssueId, Landed, NewStory,
    OpenStory, Person, PostKind, Pr, PrId, SavedChange, Session, SprintContents, SprintFacts,
    SprintItem, Status, StatusId, Story, StoryChange, StoryDetails, StoryForm, StoryKey, Subject,
};
use crate::engine::call::Call;
use crate::ports::{
    AboutRepo, Agents, Ask, Fetched, GitHub, GitHubAsk, GitHubFetched, Jira, JiraData, LostPost,
    Moving, NewPost, NewSprint, NotPosted, OpenPost, Part, Place, PortError, Ports, Posted,
    PrTexts, RankMove, Refusal, SprintMove, SprintStart, StatusMove, Unplanned,
};

/// The statuses of the demo.
const STATUSES: [&str; 5] = ["To Do", "In Progress", "In Review", "Done", "Released"];

/// How a port answers. The default answers correctly and at once.
#[derive(Clone, Default)]
pub struct Reply {
    /// How long Jira takes until it reads or changes its data.
    pub wait: Duration,
    /// How long its answer takes after that.
    pub delay: Duration,
    pub error: Option<PortError>,
    pub panics: bool,
    /// How many stories of the change Jira takes in spite of the error.
    pub takes: usize,
    /// The stories of a sprint change that Jira refuses.
    pub refuses: &'static [&'static str],
    /// The status that Jira picks for a move, instead of the first possible one.
    pub lands_in: Option<&'static str>,
    /// The lists whose stories a fetch could not read.
    pub missing: &'static [Option<u64>],
    /// Whether the client sends its old copies of these stories.
    pub has_copies: bool,
}

pub fn after(seconds: u64) -> Reply {
    Reply {
        delay: Duration::from_secs(seconds),
        ..Reply::default()
    }
}

/// Jira reads or changes its data only at the end.
pub fn reading_after(seconds: u64) -> Reply {
    Reply {
        wait: Duration::from_secs(seconds),
        ..Reply::default()
    }
}

pub fn failing(error: PortError) -> Reply {
    Reply {
        error: Some(error),
        ..Reply::default()
    }
}

pub fn missing(lists: &'static [Option<u64>]) -> Reply {
    Reply {
        missing: lists,
        ..Reply::default()
    }
}

pub fn panicking() -> Reply {
    Reply {
        panics: true,
        ..Reply::default()
    }
}

/// With the stories that were refused.
pub type Answer = Option<Result<Vec<String>, PortError>>;

/// A change that Jira got.
#[derive(Clone, Debug)]
pub struct Got {
    pub call: Call,
    pub sent_at: Instant,
    pub answer: Answer,
    pub answered_at: Option<Instant>,
}

impl Got {
    pub fn text(&self) -> String {
        describe(&self.call)
    }
}

/// A story that should be last, but went behind `last` with others after it.
#[derive(Clone, Debug)]
pub struct Misplaced {
    pub key: String,
    pub last: String,
    /// The list without the story, as Jira had it.
    pub list: Vec<String>,
    /// The number of the last read that the engine had when it sent this.
    pub answered: usize,
    pub sent_at: Instant,
    /// The last read of Jira before the story got its wrong place.
    pub read: usize,
}

pub struct Fake {
    /// The real services, which other people can change as well.
    pub world: Ports,
    calls: Mutex<Vec<String>>,
    sent: Mutex<Vec<Call>>,
    /// What each fetch asked for.
    asked: Mutex<Vec<Ask>>,
    /// The last answer to a fetch, also if it got lost.
    last: Mutex<(Option<JiraData>, Vec<Part>)>,
    /// The ID of the user, if it is not the one of the demo.
    person: Mutex<Option<&'static str>>,
    /// Stories that should be last, but went behind another one.
    misplaced: Mutex<Vec<Misplaced>>,
    /// Every change that Jira got, and its answer once it is on its way back.
    got: Mutex<Vec<Got>>,
    changes: Mutex<Reply>,
    fetches: Mutex<Reply>,
    stories: Mutex<Reply>,
    github: Mutex<Reply>,
    /// How long a look takes.
    look: Mutex<Duration>,
    /// Told instead of what the demo has.
    github_news: Mutex<Option<GitHubFetched>>,
    /// The last question about all that GitHub has.
    github_ask: Mutex<GitHubAsk>,
    /// The environments of every repo for which a yes is enough.
    pub quick: Mutex<Vec<String>>,
    /// Whether everybody can see the repos, if GitHub tells.
    pub is_public: Mutex<Option<bool>>,
    /// How long it takes to say something about a repo.
    pub about_takes: Mutex<Duration>,
    agents: Mutex<Reply>,
    creations: Mutex<Reply>,
    searches: Mutex<Reply>,
    estimates: Mutex<Reply>,
    deletions: Mutex<Reply>,
    edits: Mutex<Reply>,
    /// What else Jira tells of a saved change.
    news: Mutex<Option<fn(&mut SavedChange)>>,
    opened: Mutex<Option<fn(&mut OpenStory)>>,
    /// For comments and logged time, and for the search for them.
    posts: Mutex<Reply>,
    post_searches: Mutex<Reply>,
    /// What the next one gets instead of an answer.
    refusal: Mutex<Option<NotPosted>>,
    /// What Jira has done with the next one, instead of what the demo says.
    outcome: Mutex<Option<Posted>>,
    found_as: Mutex<Option<Posted>>,
    /// The last one that a look was for.
    sought: Mutex<Option<LostPost>>,
    /// Changes what Jira says about a comment that somebody wants to write.
    openings: Mutex<fn(&mut OpenPost)>,
    /// For sprints that are created, started and closed.
    sprint_changes: Mutex<Reply>,
    /// For stories of other boards that leave a sprint.
    drops: Mutex<Reply>,
    /// What goes wrong at each of the next looks into a sprint.
    looks: Mutex<VecDeque<Option<PortError>>>,
    /// What someone else changed about the sprint itself.
    sprint_edit: Mutex<Option<fn(&mut SprintFacts)>>,
    /// What the user may not do, or why Jira doesn't tell.
    rights: Mutex<Result<Vec<Denied>, PortError>>,
    /// What else is in every sprint, although the board doesn't show it.
    beside: Mutex<Vec<SprintItem>>,
    /// How often the contents of a sprint still have what has left it.
    lags: AtomicUsize,
    /// How often sub-tasks are still there although their story has left.
    strays: AtomicUsize,
    /// What was in the sprint the last time.
    contents: Mutex<Vec<SprintItem>>,
    /// The name of a field that every new story needs.
    required: Mutex<Option<String>>,
    /// The kind of field that no new story has.
    lacking: Mutex<Option<FormKind>>,
    /// Whether stories have neither a title nor a text.
    no_details: AtomicBool,
    /// Whether Jira says nothing about what a story needs.
    no_forms: AtomicBool,
    /// The text of the last new story.
    text: Mutex<String>,
    /// Whether Jira takes no estimate with a new story.
    no_estimate: AtomicBool,
    /// Whether the search doesn't show new stories yet.
    hides_new: AtomicBool,
    /// How often Jira's data was read, and the last read that was answered.
    reads: AtomicUsize,
    answered: AtomicUsize,
}

impl Fake {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            world: demo::ports(Timestamp::UNIX_EPOCH),
            calls: Mutex::default(),
            sent: Mutex::default(),
            asked: Mutex::default(),
            last: Mutex::default(),
            person: Mutex::default(),
            misplaced: Mutex::default(),
            got: Mutex::default(),
            changes: Mutex::default(),
            fetches: Mutex::default(),
            stories: Mutex::default(),
            github: Mutex::default(),
            look: Mutex::default(),
            github_news: Mutex::default(),
            github_ask: Mutex::default(),
            quick: Mutex::default(),
            is_public: Mutex::default(),
            about_takes: Mutex::default(),
            agents: Mutex::default(),
            creations: Mutex::default(),
            searches: Mutex::default(),
            estimates: Mutex::default(),
            deletions: Mutex::default(),
            edits: Mutex::default(),
            news: Mutex::default(),
            opened: Mutex::default(),
            posts: Mutex::default(),
            post_searches: Mutex::default(),
            refusal: Mutex::default(),
            outcome: Mutex::default(),
            found_as: Mutex::default(),
            sought: Mutex::default(),
            openings: Mutex::new(|_| ()),
            sprint_changes: Mutex::default(),
            drops: Mutex::default(),
            looks: Mutex::default(),
            sprint_edit: Mutex::default(),
            rights: Mutex::new(Ok(Vec::new())),
            beside: Mutex::default(),
            lags: AtomicUsize::default(),
            strays: AtomicUsize::default(),
            contents: Mutex::default(),
            required: Mutex::default(),
            lacking: Mutex::default(),
            no_forms: AtomicBool::default(),
            no_details: AtomicBool::default(),
            text: Mutex::default(),
            no_estimate: AtomicBool::default(),
            hides_new: AtomicBool::default(),
            reads: AtomicUsize::default(),
            answered: AtomicUsize::default(),
        })
    }

    pub fn ports(self: &Arc<Self>) -> Ports {
        Ports {
            jira: self.clone(),
            github: self.clone(),
            hands: self.world.hands.clone(),
            agents: self.clone(),
        }
    }

    pub fn become_someone_else(&self, id: &'static str) {
        *self.person.lock().expect("lock") = Some(id);
    }

    pub fn on_change(&self, reply: Reply) {
        *self.changes.lock().expect("lock") = reply;
    }

    /// For new stories.
    pub fn on_create(&self, reply: Reply) {
        *self.creations.lock().expect("lock") = reply;
    }

    /// For the search for a story of an earlier try.
    pub fn on_find(&self, reply: Reply) {
        *self.searches.lock().expect("lock") = reply;
    }

    /// Jira takes estimates only once a story is there, and answers like this.
    pub fn on_estimate(&self, reply: Reply) {
        self.no_estimate.store(true, SeqCst);
        *self.estimates.lock().expect("lock") = reply;
    }

    /// For stories that go again.
    pub fn on_take_back(&self, reply: Reply) {
        *self.deletions.lock().expect("lock") = reply;
    }

    /// For changes of the fields of a story.
    pub fn on_edit(&self, reply: Reply) {
        *self.edits.lock().expect("lock") = reply;
    }

    pub fn on_saved(&self, news: fn(&mut SavedChange)) {
        *self.news.lock().expect("lock") = Some(news);
    }

    /// How a story looks from now on when it is opened.
    pub fn on_opened(&self, news: fn(&mut OpenStory)) {
        *self.opened.lock().expect("lock") = Some(news);
    }

    /// For comments and logged time.
    pub fn on_post(&self, reply: Reply) {
        *self.posts.lock().expect("lock") = reply;
    }

    /// For the next comment only.
    pub fn refuse_post(&self, why: NotPosted) {
        *self.refusal.lock().expect("lock") = Some(why);
    }

    /// For the next comment only.
    pub fn post_as(&self, outcome: Posted) {
        *self.outcome.lock().expect("lock") = Some(outcome);
    }

    /// Who sees those that a look finds.
    pub fn find_as(&self, seen: Posted) {
        *self.found_as.lock().expect("lock") = Some(seen);
    }

    pub fn sought(&self) -> Option<LostPost> {
        self.sought.lock().expect("lock").clone()
    }

    pub fn on_open_post(&self, change: fn(&mut OpenPost)) {
        *self.openings.lock().expect("lock") = change;
    }

    /// For the search for one of an earlier try.
    pub fn on_find_post(&self, reply: Reply) {
        *self.post_searches.lock().expect("lock") = reply;
    }

    pub fn on_sprint(&self, reply: Reply) {
        *self.sprint_changes.lock().expect("lock") = reply;
    }

    pub fn on_drop(&self, reply: Reply) {
        *self.drops.lock().expect("lock") = reply;
    }

    pub fn on_looks(&self, errors: impl Into<VecDeque<Option<PortError>>>) {
        *self.looks.lock().expect("lock") = errors.into();
    }

    /// From now on, a look into a sprint shows it like this.
    pub fn edit_sprint(&self, edit: fn(&mut SprintFacts)) {
        *self.sprint_edit.lock().expect("lock") = Some(edit);
    }

    pub fn on_rights(&self, rights: Result<Vec<Denied>, PortError>) {
        *self.rights.lock().expect("lock") = rights;
    }

    /// From now on, this is in every sprint too. A sub-task leaves with its story.
    pub fn put_beside(&self, item: SprintItem) {
        self.beside.lock().expect("lock").push(item);
    }

    /// The contents of a sprint stay as they are for so many looks.
    pub fn lag(&self, looks: usize) {
        self.lags.store(looks, SeqCst);
    }

    /// Sub-tasks stay for so many looks after their story has left.
    pub fn stray(&self, looks: usize) {
        self.strays.store(looks, SeqCst);
    }

    pub fn sent_text(&self) -> String {
        self.text.lock().expect("lock").clone()
    }

    pub fn require(&self, field: &str) {
        *self.required.lock().expect("lock") = Some(field.into());
    }

    pub fn lack(&self, kind: FormKind) {
        *self.lacking.lock().expect("lock") = Some(kind);
    }

    pub fn blank_details(&self, blank: bool) {
        self.no_details.store(blank, SeqCst);
    }

    pub fn fail_forms(&self, fails: bool) {
        self.no_forms.store(fails, SeqCst);
    }

    pub fn hide_new(&self, hides: bool) {
        self.hides_new.store(hides, SeqCst);
    }

    pub fn on_fetch(&self, reply: Reply) {
        *self.fetches.lock().expect("lock") = reply;
    }

    /// For whole stories.
    pub fn on_story(&self, reply: Reply) {
        *self.stories.lock().expect("lock") = reply;
    }

    pub fn on_github(&self, reply: Reply) {
        *self.github.lock().expect("lock") = reply;
    }

    pub fn look_takes(&self, takes: Duration) {
        *self.look.lock().expect("lock") = takes;
    }

    pub fn tell_github(&self, news: GitHubFetched) {
        *self.github_news.lock().expect("lock") = Some(news);
    }

    pub fn github_asked(&self) -> GitHubAsk {
        self.github_ask.lock().expect("lock").clone()
    }

    pub fn on_agents(&self, reply: Reply) {
        *self.agents.lock().expect("lock") = reply;
    }

    /// All calls to Jira so far.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("lock").clone()
    }

    /// The calls to Jira that change something.
    pub fn changes(&self) -> Vec<String> {
        let mut calls = self.calls();
        calls.retain(|call| call != "fetch");
        calls
    }

    /// The same in full.
    pub fn sent(&self) -> Vec<Call> {
        self.sent.lock().expect("lock").clone()
    }

    pub fn asked(&self) -> Vec<Ask> {
        self.asked.lock().expect("lock").clone()
    }

    /// The stories that the last fetch was told to look at closely.
    pub fn asked_for(&self) -> Vec<IssueId> {
        self.asked().pop().expect("a fetch").changed
    }

    pub fn misplaced(&self) -> Vec<Misplaced> {
        self.misplaced.lock().expect("lock").clone()
    }

    async fn note_wrong_end(&self, change: &RankMove, sent: (usize, Instant)) {
        let Place::After(last) = &change.place else {
            return;
        };
        let mut list = super::ranked(self.stories().await, change.expected.sprint);
        list.retain(|name| *name != change.key.0);
        if list.last() != Some(&last.0) {
            let misplaced = Misplaced {
                key: change.key.0.clone(),
                last: last.0.clone(),
                list,
                answered: sent.0,
                read: self.last_read(),
                sent_at: sent.1,
            };
            self.misplaced.lock().expect("lock").push(misplaced);
        }
    }

    /// Leaves out data that it already sent, if that is allowed.
    fn only_news(&self, ask: &Ask, fetched: Fetched) -> Fetched {
        let mut last = self.last.lock().expect("lock");
        let now = (fetched.data.clone(), fetched.missing.clone());
        let is_known = *last == now;
        *last = now;
        Fetched {
            data: fetched.data.filter(|_| ask.whole || !is_known),
            ..fetched
        }
    }

    fn last_stories(&self) -> Vec<Story> {
        let last = self.last.lock().expect("lock");
        last.0.iter().flat_map(|x| x.stories.clone()).collect()
    }

    /// What Jira really has.
    pub async fn stories(&self) -> Vec<Story> {
        let fetched = self
            .world
            .jira
            .fetch(&Ask::everything())
            .await
            .expect("fetch");
        fetched.data.expect("data").stories
    }

    /// The changes that Jira got, with its answers so far.
    pub fn got(&self) -> Vec<Got> {
        self.got.lock().expect("lock").clone()
    }

    pub fn got_count(&self) -> usize {
        self.got.lock().expect("lock").len()
    }

    /// The number of the last read of Jira's data.
    pub fn last_read(&self) -> usize {
        self.reads.load(SeqCst)
    }

    /// The number of the last read that the engine got in full.
    pub fn last_answered(&self) -> usize {
        self.answered.load(SeqCst)
    }

    fn note(&self, call: String) {
        self.calls.lock().expect("lock").push(call);
    }

    /// Notes the call and later its answer.
    async fn answered<T>(
        &self,
        call: Call,
        change: impl Future<Output = Result<T, PortError>>,
        refused: impl Fn(&T) -> Vec<String>,
    ) -> Result<T, PortError> {
        self.note(describe(&call));
        self.sent.lock().expect("lock").push(call.clone());
        let at = {
            let mut got = self.got.lock().expect("lock");
            got.push(Got {
                call,
                sent_at: Instant::now(),
                answer: None,
                answered_at: None,
            });
            got.len() - 1
        };
        let answer = change.await;
        let known = answer.as_ref().map(refused).map_err(Clone::clone);
        let got = &mut self.got.lock().expect("lock")[at];
        (got.answer, got.answered_at) = (Some(known), Some(Instant::now()));
        answer
    }

    /// Waits until Jira changes its data.
    async fn begin(&self) -> Reply {
        let reply = self.changes.lock().expect("lock").clone();
        sleep(reply.wait).await;
        reply
    }
}

pub fn name_of(id: &StatusId) -> &'static str {
    let mut names = STATUSES.into_iter();
    names.find(|name| status(name).id == *id).expect("status")
}

/// Such as `move PAY-1: To Do > Done`, with the first status that is possible.
fn describe(call: &Call) -> String {
    match call {
        Call::Move(StatusMove {
            key, expected, to, ..
        }) => format!("move {key}: {} > {}", name_of(expected), name_of(&to[0])),
        Call::Rank(RankMove { key, place, .. }) => match place {
            Place::Before(before) => format!("rank {key}: {before}"),
            Place::After(_) => format!("rank {key}: the end"),
        },
        Call::Sprint(SprintMove { stories, to }) => {
            let names: Vec<_> = stories.iter().map(|story| story.key.to_string()).collect();
            format!("sprint {}: {to:?}", names.join(" "))
        }
        Call::Nothing => panic!("this needs no call"),
    }
}

impl Reply {
    /// Whether Jira makes a change of a single story. Only after an unknown
    /// error, it may have made it nevertheless.
    fn takes_all(&self) -> bool {
        match self.error {
            None => !self.panics,
            Some(_) => self.is_unknown() && self.takes > 0,
        }
    }

    fn leave_out(&self, mut fetched: Fetched, last: &[Story]) -> Fetched {
        if let Some(data) = &mut fetched.data {
            let is_read = |story: &Story| !self.missing.contains(&story.sprint);
            data.stories.retain(is_read);
            if self.has_copies {
                let is_new = |old: &Story| data.stories.iter().all(|story| story.id != old.id);
                let copies = last.iter().filter(|old| !is_read(old) && is_new(old));
                let copies: Vec<Story> = copies.cloned().collect();
                data.stories.extend(copies);
            }
        }
        let missing = self.missing.iter().copied().map(Part::Stories).collect();
        Fetched { missing, ..fetched }
    }

    /// After any other error, nothing was changed.
    fn is_unknown(&self) -> bool {
        matches!(
            self.error,
            Some(PortError::Other(_) | PortError::NoAnswer(_))
        )
    }

    async fn end<T>(self, done: T) -> Result<T, PortError> {
        sleep(self.delay).await;
        assert!(!self.panics, "the port panics on purpose");
        self.error.map_or(Ok(done), Err)
    }

    /// The change as Jira makes it.
    fn pick(&self, change: &StatusMove) -> StatusMove {
        let picked = self.lands_in.map(|name| status(name).id);
        let picked = picked.filter(|id| change.to.contains(id));
        StatusMove {
            to: picked.map_or(change.to.clone(), |id| vec![id]),
            ..change.clone()
        }
    }

    /// The stories that Jira moves, and those that it refuses.
    fn split(&self, change: &SprintMove) -> (SprintMove, Vec<Refusal>) {
        let count = match self.error {
            None => change.stories.len(),
            Some(_) if self.is_unknown() => self.takes,
            Some(_) => 0,
        };
        let is_refused = |story: &Moving| self.refuses.contains(&story.key.0.as_str());
        let taken = change.stories.iter().take(count).cloned();
        let (refused, stories): (Vec<_>, Vec<_>) = taken.partition(is_refused);
        let refusal = |story: Moving| Refusal {
            key: story.key,
            why: "It is locked.".into(),
        };
        let to = change.to;
        let refused = refused.into_iter().map(refusal).collect();
        (SprintMove { stories, to }, refused)
    }
}

/// Answers late with the data from when it was asked.
async fn answer<T>(reply: &Mutex<Reply>, data: T) -> Result<T, PortError> {
    let reply = reply.lock().expect("lock").clone();
    assert!(!reply.panics, "the port panics on purpose");
    sleep(reply.delay).await;
    reply.error.map_or(Ok(data), Err)
}

#[async_trait]
impl Jira for Fake {
    async fn fetch(&self, ask: &Ask) -> Result<Fetched, PortError> {
        self.note("fetch".into());
        self.asked.lock().expect("lock").push(ask.clone());
        let reply = self.fetches.lock().expect("lock").clone();
        sleep(reply.wait).await;
        let mut data = self.world.jira.fetch(ask).await?;
        if let (Some(id), Some(data)) = (*self.person.lock().expect("lock"), &mut data.data) {
            data.me.id = id.into();
        }
        let data = self.only_news(ask, reply.leave_out(data, &self.last_stories()));
        let read = self.reads.fetch_add(1, SeqCst) + 1;
        let data = answer(&self.fetches, data).await?;
        if data.missing.is_empty() {
            self.answered.store(read, SeqCst);
        }
        Ok(data)
    }

    async fn details(&self, key: &StoryKey, known: Option<u64>) -> Result<StoryDetails, PortError> {
        let mut details = self.world.jira.details(key, known).await?;
        if self.no_details.load(SeqCst) {
            details.title.clear();
            details.description.clear();
        }
        answer(&self.stories, details).await
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        let moving = async {
            let reply = self.begin().await;
            let mut now = status(name_of(&change.expected));
            if reply.takes_all() {
                now = self.world.jira.move_story(&reply.pick(change)).await?;
            }
            reply.end(now).await
        };
        self.answered(Call::Move(change.clone()), moving, |_| Vec::new())
            .await
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        let sent = (self.last_answered(), Instant::now());
        let ranking = async {
            let reply = self.begin().await;
            if reply.takes_all() {
                self.note_wrong_end(change, sent).await;
                self.world.jira.rank(change).await?;
            }
            reply.end(()).await
        };
        self.answered(Call::Rank(change.clone()), ranking, |()| Vec::new())
            .await
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        let planning = async {
            let reply = self.begin().await;
            let (taken, mut refused) = reply.split(change);
            let planned = self.world.jira.set_sprint(&taken).await;
            refused.extend(planned.map_err(|failed| failed.error)?);
            reply.end(refused).await
        };
        let names = |refused: &Vec<Refusal>| {
            let names = refused.iter().map(|story| story.key.0.clone());
            names.collect()
        };
        let call = Call::Sprint(change.clone());
        Ok(self.answered(call, planning, names).await?)
    }

    async fn form(
        &self,
        project: Option<&str>,
        kind: Option<&str>,
    ) -> Result<StoryForm, PortError> {
        if self.no_forms.load(SeqCst) {
            return Err(PortError::Offline);
        }
        let mut form = self.world.jira.form(project, kind).await?;
        let required = self.required.lock().expect("lock").clone();
        form.fields.extend(required.map(|name| FormField {
            id: "customfield_1".into(),
            name,
            kind: FormKind::Text,
            is_required: true,
        }));
        let lacking = self.lacking.lock().expect("lock").clone();
        form.fields
            .retain(|field| Some(&field.kind) != lacking.as_ref());
        Ok(form)
    }

    async fn create(&self, story: &NewStory) -> Result<Created, PortError> {
        self.note(format!("create {}", story.title));
        self.text.lock().expect("lock").clone_from(&story.text);
        let reply = self.creations.lock().expect("lock").clone();
        sleep(reply.wait).await;
        let mut story = story.clone();
        story.estimate = story.estimate.filter(|_| !self.no_estimate.load(SeqCst));
        let created = if reply.takes_all() {
            self.world.jira.create(&story).await
        } else {
            Err(PortError::Other("Jira didn't create it.".into()))
        };
        reply.end(created).await?
    }

    async fn estimate(&self, id: &IssueId, points: f32) -> Result<(), PortError> {
        self.note(format!("estimate {id}: {points}"));
        answer(&self.estimates, ()).await?;
        self.world.jira.estimate(id, points).await
    }

    async fn find_created(
        &self,
        project: &str,
        marks: &[Uuid],
        since: Timestamp,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
        self.note("find".into());
        let found = if self.hides_new.load(SeqCst) {
            None
        } else {
            self.world.jira.find_created(project, marks, since).await?
        };
        answer(&self.searches, found).await
    }

    async fn open_post(&self, key: &StoryKey, kind: &PostKind) -> Result<OpenPost, PortError> {
        let mut open = self.world.jira.open_post(key, kind).await?;
        self.openings.lock().expect("lock")(&mut open);
        Ok(open)
    }

    async fn post(&self, post: &NewPost) -> Result<Posted, NotPosted> {
        self.note(format!("post {}", post.key()));
        if let Some(why) = self.refusal.lock().expect("lock").take() {
            return Err(why);
        }
        let reply = self.posts.lock().expect("lock").clone();
        sleep(reply.wait).await;
        if reply.takes_all() {
            self.world.jira.post(post).await?;
        }
        let outcome = self.outcome.lock().expect("lock").take();
        Ok(reply.end(outcome.unwrap_or(Posted::AsSaid)).await?)
    }

    async fn find_post(&self, lost: &LostPost) -> Result<Option<Posted>, PortError> {
        self.note("look".into());
        *self.sought.lock().expect("lock") = Some(lost.clone());
        let hides = self.hides_new.load(SeqCst);
        let found = self.world.jira.find_post(lost).await?.filter(|_| !hides);
        let seen = self.found_as.lock().expect("lock").clone();
        answer(
            &self.post_searches,
            found.map(|as_said| seen.unwrap_or(as_said)),
        )
        .await
    }

    async fn take_back(&self, key: &StoryKey, mark: Uuid, is_sure: bool) -> Result<(), PortError> {
        let what = if is_sure { "delete" } else { "check" };
        self.note(format!("{what} {key}"));
        let reply = self.deletions.lock().expect("lock").clone();
        let is_taken = is_sure && reply.takes_all();
        self.world.jira.take_back(key, mark, is_taken).await?;
        if is_sure { reply.end(()).await } else { Ok(()) }
    }

    async fn open_story(&self, key: &StoryKey) -> Result<OpenStory, PortError> {
        self.note(format!("read {key}"));
        let mut story = self.world.jira.open_story(key).await?;
        if let Some(news) = *self.opened.lock().expect("lock") {
            news(&mut story);
        }
        answer(&self.stories, story).await
    }

    async fn edit_story(&self, change: &StoryChange) -> Result<Changed, PortError> {
        let fields: Vec<&str> = change.after.keys().map(String::as_str).collect();
        self.note(format!("edit {}: {}", change.key, fields.join(" ")));
        let reply = self.edits.lock().expect("lock").clone();
        sleep(reply.wait).await;
        let mut changed = if reply.takes_all() {
            self.world.jira.edit_story(change).await?
        } else {
            Changed::Conflict(Vec::new())
        };
        let news = self.news.lock().expect("lock").take();
        if let (Changed::Saved(saved), Some(news)) = (&mut changed, news) {
            news(saved);
        }
        reply.end(changed).await
    }

    async fn history_mark(&self, key: &StoryKey) -> Result<Option<HistoryMark>, PortError> {
        self.world.jira.history_mark(key).await
    }

    async fn find_change(&self, change: &StoryChange) -> Result<Landed, PortError> {
        self.note(format!("look {}", change.key));
        answer(&self.searches, self.world.jira.find_change(change).await?).await
    }

    async fn sprints(&self) -> Result<Vec<SprintFacts>, PortError> {
        self.world.jira.sprints().await
    }

    async fn sprint(&self, id: u64) -> Result<SprintFacts, PortError> {
        self.world.jira.sprint(id).await
    }

    async fn sprint_contents(&self, id: u64) -> Result<SprintContents, PortError> {
        self.note(format!("look into {id}"));
        let error = self.looks.lock().expect("lock").pop_front();
        if let Some(error) = error.flatten() {
            return Err(error);
        }
        let mut contents = self.world.jira.sprint_contents(id).await?;
        if let Some(edit) = *self.sprint_edit.lock().expect("lock") {
            edit(&mut contents.sprint);
        }
        let mut beside = self.beside.lock().expect("lock").clone();
        let is_here = |story: &StoryKey| contents.items.iter().any(|x| x.key == *story);
        let has_left = |x: &SprintItem| x.sub_task_of.as_ref().is_some_and(|x| !is_here(x));
        if beside.iter().any(has_left) {
            let looks = self.strays.load(SeqCst);
            self.strays.store(looks.saturating_sub(1), SeqCst);
            beside.retain(|item| looks > 0 || !has_left(item));
        }
        contents.items.extend(beside);
        let mut last = self.contents.lock().expect("lock");
        let is_new = self.lags.load(SeqCst) == 0 || last.is_empty();
        if is_new {
            last.clone_from(&contents.items);
        } else {
            self.lags.fetch_sub(1, SeqCst);
            contents.items.clone_from(&last);
        }
        Ok(contents)
    }

    async fn create_sprint(&self, sprint: &NewSprint) -> Result<(), PortError> {
        self.note(format!("create {}", sprint.name));
        let reply = self.sprint_changes.lock().expect("lock").clone();
        if reply.takes_all() {
            self.world.jira.create_sprint(sprint).await?;
        }
        reply.end(()).await
    }

    async fn start_sprint(&self, start: &SprintStart) -> Result<(), PortError> {
        self.note(format!("start {}", start.expected.name));
        let reply = self.sprint_changes.lock().expect("lock").clone();
        if reply.takes_all() {
            self.world.jira.start_sprint(start).await?;
        }
        reply.end(()).await
    }

    async fn drop_from_sprint(
        &self,
        sprint: u64,
        stories: &[IssueId],
    ) -> Result<Vec<IssueId>, PortError> {
        self.note(format!("drop {} from {sprint}", stories.len()));
        let reply = self.drops.lock().expect("lock").clone();
        let is_refused = |id: &IssueId| reply.refuses.contains(&id.0.as_str());
        let (mut left, taken): (Vec<_>, Vec<_>) = stories.iter().cloned().partition(is_refused);
        if reply.takes_all() {
            let of_the_demo = {
                let mut beside = self.beside.lock().expect("lock");
                let is_known = |id: &IssueId| beside.iter().all(|x| x.id != *id);
                let of_the_demo: Vec<_> = taken.iter().filter(|x| is_known(x)).cloned().collect();
                beside.retain(|item| !taken.contains(&item.id));
                of_the_demo
            };
            left.extend(
                self.world
                    .jira
                    .drop_from_sprint(sprint, &of_the_demo)
                    .await?,
            );
        }
        reply.end(left).await
    }

    async fn denied(&self, projects: &[String]) -> Result<Vec<Denied>, PortError> {
        let mut denied = self.rights.lock().expect("lock").clone()?;
        denied.retain(|denied| projects.contains(&denied.project));
        Ok(denied)
    }

    async fn close_sprint(&self, sprint: &SprintFacts) -> Result<(), PortError> {
        self.note(format!("close {}", sprint.name));
        let reply = self.sprint_changes.lock().expect("lock").clone();
        if reply.takes_all() {
            self.world.jira.close_sprint(sprint).await?;
        }
        reply.end(()).await
    }
}

#[async_trait]
impl GitHub for Fake {
    async fn fetch(&self, ask: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        self.github_ask.lock().expect("lock").clone_from(ask);
        let news = self.github_news.lock().expect("lock").clone();
        let fetched = match news {
            Some(news) => news,
            None => self.world.github.fetch(ask).await?,
        };
        answer(&self.github, fetched).await
    }

    async fn pr(&self, id: &PrId) -> Result<Option<Pr>, PortError> {
        self.world.github.pr(id).await
    }

    async fn look(&self, at: &Subject) -> Result<Content, PortError> {
        let takes = *self.look.lock().expect("lock");
        sleep(takes).await;
        self.world.github.look(at).await
    }

    async fn about_repo(&self, _: &str) -> Result<AboutRepo, PortError> {
        let takes = *self.about_takes.lock().expect("lock");
        sleep(takes).await;
        let is_public = *self.is_public.lock().expect("lock");
        Ok(AboutRepo {
            me: Person {
                id: "101".into(),
                name: "alex".into(),
            },
            is_public,
            base: "main".into(),
            titles: Vec::new(),
            templates: Vec::new(),
        })
    }

    async fn pr_texts(&self, pr: &PrId) -> Result<PrTexts, PortError> {
        self.world.github.pr_texts(pr).await
    }

    fn quick_environments(&self, _: &str) -> Vec<String> {
        self.quick.lock().expect("lock").clone()
    }
}

#[async_trait]
impl Agents for Fake {
    async fn sessions(&self) -> Result<Vec<Session>, PortError> {
        let sessions = self.world.agents.sessions().await?;
        answer(&self.agents, sessions).await
    }
}
