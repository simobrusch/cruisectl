//! The ports of the demo: the made-up sprint, kept in memory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use async_trait::async_trait;
use jiff::Timestamp;
use uuid::Uuid;

use super::agents::{agents, started};
use super::edit::Issues;
use super::posts::Posts;
use super::sprints::Sprints;
use super::{create, data, github};
use crate::domain::{
    Changed, Choice, Content, Created, Deed, FieldAsk, IssueId, Landed, Made, NewStory, OpenStory,
    PostKind, Pr, PrId, Session, Spot, SprintContents, SprintFacts, Status, Story, StoryChange,
    StoryDetails, StoryForm, StoryKey, Subject, ranked,
};
use crate::ports::{
    Agents, Ask, DemoAgent, Fetched, Found, GitHub, GitHubAsk, GitHubFetched, GitHubHands, Jira,
    JiraData, LostPost, Moving, NewPost, NewSprint, NotPosted, OpenPost, Place, PortError, Ports,
    Posted, PrTexts, RankMove, Refusal, Sent, SprintMove, SprintStart, StatusMove, Unplanned,
    other_login,
};
use crate::pty::Launch;

/// The story that the demo never lets into the last column, to show a refusal.
const NEEDS_APPROVAL: &str = "PAY-133";
/// The story that only gets there with a resolution.
const NEEDS_RESOLUTION: &str = "PAY-148";

/// The story with two ways to get there. One of them needs a reason.
const HAS_TWO_WAYS: &str = "PAY-139";
const SHORT_WAY: &str = "41";

/// Ports with a made-up sprint as it looks at `now`. Changes are kept in memory.
pub fn ports(now: Timestamp) -> Ports {
    let jira = data::jira(now);
    let demo = Arc::new(Demo {
        now,
        sprints: Mutex::new(Sprints::new(now, &jira)),
        jira: Mutex::new(jira),
        github: Mutex::new(github::site(now)),
        sessions: data::sessions(now),
        made: Mutex::default(),
        fresh: Mutex::default(),
        issues: Mutex::default(),
        posts: Mutex::default(),
        times: Mutex::default(),
        folder: OnceLock::new(),
    });
    Ports {
        jira: demo.clone(),
        github: demo.clone(),
        hands: demo.clone(),
        agents: demo,
    }
}

struct Demo {
    now: Timestamp,
    jira: Mutex<JiraData>,
    /// Locked only after `jira`.
    sprints: Mutex<Sprints>,
    github: Mutex<github::Site>,
    sessions: Vec<Session>,
    /// New stories by their marks.
    made: Mutex<Vec<(Uuid, Created)>>,
    /// The same as they were at first.
    fresh: Mutex<Vec<Story>>,
    /// The stories that somebody edits. Locked after `jira`.
    issues: Mutex<Issues>,
    /// Comments and logged time since the start.
    posts: Mutex<Posts>,
    /// What each story looked like last, and since when. Locked after all others.
    times: Mutex<HashMap<StoryKey, (String, Timestamp)>>,
    /// Where the programs that play agents run.
    folder: OnceLock<PathBuf>,
}

impl Demo {
    fn lock(&self) -> MutexGuard<'_, JiraData> {
        // Every change is checked before it is written, so the data stays whole.
        self.jira.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn issues(&self) -> MutexGuard<'_, Issues> {
        self.issues.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn posts(&self) -> MutexGuard<'_, Posts> {
        self.posts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// With all that somebody has changed since the start.
    fn story(&self, key: &StoryKey, posts: &Posts) -> Result<StoryDetails, PortError> {
        self.story_among(&self.lock().stories, key, posts)
    }

    fn story_among(
        &self,
        stories: &[Story],
        key: &StoryKey,
        posts: &Posts,
    ) -> Result<StoryDetails, PortError> {
        let details = data::details(key, stories, self.now).ok_or_else(|| missing(key))?;
        let edited = self.issues().text(key);
        let details = posts.over(StoryDetails {
            description: edited.unwrap_or(details.description),
            ..details
        });
        let short = stories.iter().find(|story| story.key == *key);
        let updated = Some(self.last_change(key, format!("{short:?} {details:?}")));
        Ok(StoryDetails { updated, ..details })
    }

    /// Like Jira, the demo tells since when a story looks as it does.
    fn last_change(&self, key: &StoryKey, looks: String) -> Timestamp {
        let mut times = self.times.lock().unwrap_or_else(PoisonError::into_inner);
        let first = (looks.clone(), self.now);
        let last = times.entry(key.clone()).or_insert(first);
        if last.0 != looks {
            *last = (looks, Timestamp::now());
        }
        last.1
    }

    /// The board with the time of the last change of each story.
    fn board(&self) -> JiraData {
        let posts = self.posts();
        let mut board = self.lock().clone();
        let mut updated = Vec::new();
        for story in &board.stories {
            let details = self.story_among(&board.stories, &story.key, &posts);
            updated.push(details.ok().and_then(|details| details.updated));
        }
        for (story, updated) in board.stories.iter_mut().zip(updated) {
            story.updated = updated;
        }
        board
    }

    fn sprints(&self) -> MutexGuard<'_, Sprints> {
        self.sprints.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn github(&self) -> MutexGuard<'_, github::Site> {
        self.github.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_logged_in(&self, me: &str) -> bool {
        let github = self.github();
        github.data.me.as_ref().is_some_and(|now| now.id == me)
    }
}

#[async_trait]
impl Jira for Demo {
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        Ok(Fetched {
            data: Some(self.board()),
            missing: Vec::new(),
            cut: Vec::new(),
            problems: Vec::new(),
        })
    }

    async fn details(&self, key: &StoryKey, _: Option<u64>) -> Result<StoryDetails, PortError> {
        self.story(key, &self.posts())
    }

    async fn open_post(&self, key: &StoryKey, kind: &PostKind) -> Result<OpenPost, PortError> {
        let posts = self.posts();
        posts.open(&self.story(key, &posts)?, kind)
    }

    async fn post(&self, post: &NewPost) -> Result<Posted, NotPosted> {
        let mut posts = self.posts();
        let story = self.story(post.key(), &posts)?;
        posts.post(&story, post)
    }

    async fn find_post(&self, lost: &LostPost) -> Result<Option<Posted>, PortError> {
        Ok(self.posts().has(lost).then_some(Posted::AsSaid))
    }

    async fn move_story(&self, change: &StatusMove) -> Result<Status, PortError> {
        move_story(&mut self.lock(), change)
    }

    async fn rank(&self, change: &RankMove) -> Result<(), PortError> {
        rank(&mut self.lock(), change)
    }

    async fn set_sprint(&self, change: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        Ok(set_sprint(&mut self.lock(), change)?)
    }

    async fn form(&self, _: Option<&str>, kind: Option<&str>) -> Result<StoryForm, PortError> {
        create::form(kind)
    }

    async fn create(&self, story: &NewStory) -> Result<Created, PortError> {
        let created = create::create(&mut self.lock(), story)?;
        let fresh = find(&self.lock(), &created.key)?.clone();
        let mut all = self.fresh.lock().unwrap_or_else(PoisonError::into_inner);
        all.push(fresh);
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        made.push((story.mark, created.clone()));
        Ok(created)
    }

    async fn estimate(&self, id: &IssueId, points: f32) -> Result<(), PortError> {
        create::estimate(&mut self.lock(), id, points)
    }

    async fn find_created(
        &self,
        _: &str,
        marks: &[Uuid],
        _: Timestamp,
    ) -> Result<Option<(Uuid, Created)>, PortError> {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(create::find(&made, marks))
    }

    async fn take_back(&self, key: &StoryKey, mark: Uuid, is_sure: bool) -> Result<(), PortError> {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let is_ours = create::find(&made, &[mark]).is_some_and(|(_, made)| made.key == *key);
        let fresh = self.fresh.lock().unwrap_or_else(PoisonError::into_inner);
        let mut data = self.lock();
        let now = find(&data, key)?;
        if !is_ours || !fresh.contains(now) {
            let why = format!("Somebody has changed {key} since it was created, so it stays.");
            return Err(PortError::Refused(why));
        }
        if is_sure {
            data.stories.retain(|story| story.key != *key);
        }
        Ok(())
    }

    async fn open_story(&self, key: &StoryKey) -> Result<OpenStory, PortError> {
        let data = self.lock();
        self.issues().open(&data, key)
    }

    async fn edit_story(&self, change: &StoryChange) -> Result<Changed, PortError> {
        let mut data = self.lock();
        self.issues().edit(&mut data, change)
    }

    async fn find_change(&self, change: &StoryChange) -> Result<Landed, PortError> {
        let data = self.lock();
        self.issues().find(&data, change)
    }

    async fn sprints(&self) -> Result<Vec<SprintFacts>, PortError> {
        let board = self.lock();
        Ok(self.sprints().all(&board))
    }

    async fn sprint(&self, id: u64) -> Result<SprintFacts, PortError> {
        let board = self.lock();
        self.sprints().find(&board, id)
    }

    async fn sprint_contents(&self, id: u64) -> Result<SprintContents, PortError> {
        let board = self.lock();
        self.sprints().contents(&board, id)
    }

    async fn create_sprint(&self, sprint: &NewSprint) -> Result<(), PortError> {
        let mut board = self.lock();
        self.sprints().create(&mut board, sprint);
        Ok(())
    }

    async fn start_sprint(&self, start: &SprintStart) -> Result<(), PortError> {
        let mut board = self.lock();
        self.sprints().start(&mut board, start)
    }

    async fn drop_from_sprint(
        &self,
        sprint: u64,
        stories: &[IssueId],
    ) -> Result<Vec<IssueId>, PortError> {
        Ok(self.sprints().let_go(sprint, stories))
    }

    async fn close_sprint(&self, sprint: &SprintFacts) -> Result<(), PortError> {
        let mut board = self.lock();
        self.sprints().close(&mut board, sprint)
    }
}

#[async_trait]
impl GitHub for Demo {
    async fn fetch(&self, _: &GitHubAsk) -> Result<GitHubFetched, PortError> {
        Ok(GitHubFetched {
            data: Some(self.github().data.clone()),
            missing: Vec::new(),
            cut: Vec::new(),
            gone: Vec::new(),
            problems: Vec::new(),
        })
    }

    async fn pr(&self, id: &PrId) -> Result<Option<Pr>, PortError> {
        Ok(github::find(&self.github().data, id).cloned())
    }

    async fn look(&self, at: &Subject) -> Result<Content, PortError> {
        github::look(at, &self.github())
    }

    async fn pr_texts(&self, _: &PrId) -> Result<PrTexts, PortError> {
        // Only the works read them, and the demo has none.
        Err(PortError::Refused("The demo doesn't have this.".into()))
    }
}

#[async_trait]
impl GitHubHands for Demo {
    async fn make(&self, me: &str, deed: &Deed) -> Result<Made, PortError> {
        if !self.is_logged_in(me) {
            let text = "Nothing was sent. The demo is logged in to GitHub as somebody else.";
            return Err(PortError::NotSent(text.into()));
        }
        github::deeds::make(deed, &mut self.github(), self.now)
    }

    async fn find_out(&self, me: &str, _: &Deed, _: &Sent) -> Result<Found, PortError> {
        if !self.is_logged_in(me) {
            return Err(other_login());
        }
        Ok(Found::NotMade(None))
    }

    async fn now(&self) -> Option<Timestamp> {
        Some(self.now)
    }
}

#[async_trait]
impl Agents for Demo {
    async fn sessions(&self) -> Result<Vec<Session>, PortError> {
        Ok(self.sessions.clone())
    }

    fn of_demo(&self, folder: &Path) -> Vec<DemoAgent> {
        let _ = self.folder.set(folder.into());
        agents(&self.sessions, folder)
    }

    fn play(&self, instructions: &str) -> Option<Launch> {
        Some(started(instructions, self.folder.get()?))
    }
}

pub(super) fn find<'a>(data: &'a JiraData, key: &StoryKey) -> Result<&'a Story, PortError> {
    data.stories
        .iter()
        .find(|story| story.key == *key)
        .ok_or_else(|| missing(key))
}

fn missing(key: &StoryKey) -> PortError {
    PortError::Refused(format!("{key} doesn't exist."))
}

fn move_story(data: &mut JiraData, change: &StatusMove) -> Result<Status, PortError> {
    let key = &change.key;
    let story = find(data, key)?;
    if story.status.id != change.expected {
        let now = story.status.name.clone();
        return Err(PortError::Changed { now });
    }
    if change.to.contains(&story.status.id) {
        return Ok(story.status.clone());
    }
    let Some(target) = change.to.iter().find_map(data::status_of) else {
        let names: Vec<&str> = change.to.iter().map(|id| id.0.as_str()).collect();
        let why = format!("There is no status {}.", names.join(" or "));
        return Err(PortError::Refused(why));
    };
    let done = data.columns.last();
    if done.is_some_and(|done| done.statuses.contains(&target.id)) {
        may_be_done(change)?;
    }
    for story in data.stories.iter_mut().filter(|story| story.key == *key) {
        story.status = target.clone();
    }
    Ok(target)
}

/// What some stories need before they can be done.
fn may_be_done(change: &StatusMove) -> Result<(), PortError> {
    let key = &change.key;
    if key.0 == NEEDS_APPROVAL {
        let why = format!("{key} needs one more approval first.");
        return Err(PortError::Refused(why));
    }
    match key.0.as_str() {
        NEEDS_RESOLUTION => needs(resolution(), change),
        HAS_TWO_WAYS => {
            let ways = ways();
            let chosen = ways
                .iter()
                .find(|way| Some(&way.via) == change.via.as_ref());
            match chosen.map(|way| way.via.as_str()) {
                None => Err(PortError::Choose(ways)),
                Some(SHORT_WAY) => needs(reason(), change),
                Some(_) => Ok(()),
            }
        }
        _ => Ok(()),
    }
}

/// Whether the change has a value for the field that Jira could take.
fn needs(field: FieldAsk, change: &StatusMove) -> Result<(), PortError> {
    let is_possible = |value: &str| match field.options.as_slice() {
        [] => !value.trim().is_empty(),
        options => options.iter().any(|option| option.via == value),
    };
    let mut answers = change.fields.iter();
    if answers.any(|answer| answer.id == field.id && is_possible(&answer.value)) {
        return Ok(());
    }
    Err(PortError::NeedsFields(vec![field]))
}

fn choice(via: &str, label: &str) -> Choice {
    Choice {
        via: via.into(),
        label: label.into(),
    }
}

fn ways() -> Vec<Choice> {
    vec![
        choice("31", "Approve"),
        choice(SHORT_WAY, "Approve without a second review"),
    ]
}

fn reason() -> FieldAsk {
    FieldAsk {
        id: "reason".into(),
        name: "Reason".into(),
        options: Vec::new(),
    }
}

fn resolution() -> FieldAsk {
    FieldAsk {
        id: "resolution".into(),
        name: "Resolution".into(),
        options: vec![choice("1", "Fixed"), choice("2", "Cannot reproduce")],
    }
}

fn rank(data: &mut JiraData, change: &RankMove) -> Result<(), PortError> {
    let RankMove { key, place, .. } = change;
    let sprint = find(data, key)?.sprint;
    let now = Spot::of(&data.stories, key);
    if !now.is_some_and(|now| change.expected.is_same_place(&now)) {
        let now = if sprint == change.expected.sprint {
            "another place".into()
        } else {
            sprint_name(data, sprint)
        };
        return Err(PortError::Changed { now });
    }
    let (Place::Before(other) | Place::After(other)) = place;
    if find(data, other)?.sprint != sprint {
        let why = format!("{other} is in another list.");
        return Err(PortError::Refused(why));
    }
    if other == key {
        return Ok(());
    }
    let mut order = ranked(&data.stories, sprint);
    order.retain(|story| story != key);
    let at = order.iter().position(|story| story == other);
    let at = at.unwrap_or(order.len());
    let is_after = matches!(place, Place::After(_));
    order.insert(at + usize::from(is_after), key.clone());
    for (number, ranked) in (1..).zip(&order) {
        for story in data.stories.iter_mut().filter(|s| s.key == *ranked) {
            story.rank = number;
        }
    }
    Ok(())
}

fn sprint_name(data: &JiraData, id: Option<u64>) -> String {
    let sprint = data.sprints.iter().find(|sprint| Some(sprint.id) == id);
    sprint.map_or_else(|| "the backlog".into(), |sprint| sprint.name.clone())
}

/// Puts the stories at the end of the sprint or the backlog, in the given order.
fn set_sprint(data: &mut JiraData, change: &SprintMove) -> Result<Vec<Refusal>, PortError> {
    let sprint = change.to;
    if let Some(id) = sprint.filter(|id| !data.sprints.iter().any(|x| x.id == *id)) {
        return Err(PortError::Refused(format!("There is no sprint {id}.")));
    }
    // All keys are checked first, so that a refusal changes nothing.
    let mut refused = Vec::new();
    for Moving { key, expected, .. } in &change.stories {
        let now = find(data, key)?.sprint;
        if now != *expected {
            let now = sprint_name(data, now);
            let (key, why) = (key.clone(), PortError::Changed { now }.to_string());
            refused.push(Refusal { key, why });
        }
    }
    let is_refused = |key: &StoryKey| refused.iter().any(|story| story.key == *key);
    for Moving { key, .. } in change.stories.iter().filter(|x| !is_refused(&x.key)) {
        let target = data.stories.iter().filter(|s| s.sprint == sprint);
        let last = target.map(|s| s.rank).max().unwrap_or(0);
        for story in &mut data.stories {
            if story.key == *key && story.sprint != sprint {
                story.sprint = sprint;
                story.rank = last + 1;
            }
        }
    }
    Ok(refused)
}
