//! Looks for stories that the backlog lacks. Only their titles and a few words
//! come from here; the user picks, and then they are written like any note.

use std::collections::HashSet;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::compare::{Beside, Other};
use super::consent::{Chosen, Purpose};
use super::verdict::capital;
use super::{Account, AiDesk, Engine, NO_AI, STOPPED, in_background};
use crate::ai::{Answer, Backlog, Choice, Known, Whole, ideas_job, read_ideas};
use crate::domain::{AiIdea, AiIdeas, AiTarget, Likeness, Story, StoryAnswer, StoryKey, plain};
use crate::engine::text::STOPPING;

/// With fewer stories and no epic, an AI could only guess.
const FEWEST: usize = 5;
const EXAMPLES: usize = 2;
const TOO_LITTLE: &str = "There is too little here to suggest a story: no epic, and fewer than \
                          five stories. Say in a few words what you need, such as :ai pay by card.";
const EMPTY_EPIC: &str = "This epic has neither a title nor a text that an AI could go by. Say in a \
                          few words what you need, such as :ai pay by card.";
const NOTHING: &str = "The AI found nothing useful that is missing here.";
const NO_FORM: &str = "The AI didn't answer as asked. Try again.";

/// An AI that looks for stories now, or that checks one.
pub(in crate::engine) struct Look {
    pub id: Uuid,
    pub cancel: CancellationToken,
}

/// What a search needs before the AI gets anything.
struct Prepared {
    project: String,
    choice: Choice,
    creates: bool,
    rejected: Vec<String>,
}

enum Start {
    Go(Prepared),
    /// The user has to say yes first.
    Ask(StoryAnswer),
}

impl Engine {
    /// The user can stop it from the first moment.
    pub(super) async fn suggest(
        &self,
        account: &Account,
        id: Uuid,
        epic: Option<StoryKey>,
        agreed: Option<&AiTarget>,
    ) -> Result<StoryAnswer, String> {
        let cancel = self.begin_look(id)?;
        let found = self.look_for(account, epic, agreed, &cancel).await;
        self.lock().new_stories.looks.retain(|look| look.id != id);
        if cancel.is_cancelled() {
            return Err(STOPPED.into());
        }
        found
    }

    pub(super) fn begin_look(&self, id: Uuid) -> Result<CancellationToken, String> {
        let mut state = self.lock();
        if state.new_stories.is_closing || state.stop.is_on {
            return Err(STOPPING.into());
        }
        let cancel = CancellationToken::new();
        let look = Look {
            id,
            cancel: cancel.clone(),
        };
        state.new_stories.looks.push(look);
        Ok(cancel)
    }

    async fn look_for(
        &self,
        account: &Account,
        epic: Option<StoryKey>,
        agreed: Option<&AiTarget>,
        cancel: &CancellationToken,
    ) -> Result<StoryAnswer, String> {
        let desk = self.desk().ok_or(NO_AI)?;
        let ai = desk.ai.as_ref().ok_or(NO_AI)?;
        let preparing = self.prepare(account, ai, epic.is_some(), agreed);
        let prepared = match unless_stopped(cancel, preparing).await? {
            Start::Go(prepared) => prepared,
            Start::Ask(question) => return Ok(question),
        };
        let looking = self.find_ideas(account, ai, epic.as_ref(), &prepared, cancel);
        let ideas = looking.await?;
        if ideas.is_empty() {
            return Ok(StoryAnswer::Done(NOTHING.into()));
        }
        let unread = self.lock().unread_lists();
        let remark = unread.map(|lists| {
            let lists = capital(&lists);
            format!("{lists}, so one of these may exist already.")
        });
        Ok(StoryAnswer::Ideas(AiIdeas {
            epic,
            ideas,
            creates: prepared.creates,
            remark,
        }))
    }

    async fn prepare(
        &self,
        account: &Account,
        ai: &AiDesk,
        has_epic: bool,
        agreed: Option<&AiTarget>,
    ) -> Result<Start, String> {
        if !has_epic && self.lock().board.stories.len() < FEWEST {
            return Err(TOO_LITTLE.into());
        }
        let desk = self.desk().ok_or(NO_AI)?;
        let form = self.form(account, None, None).await;
        let project = form.map_err(|error| error.to_string())?.project;
        let rules = desk.rules(&project).await?;
        let choice = match ai
            .choose(account, (&project, Purpose::Write), &rules, agreed)
            .await?
        {
            Chosen::Go(choice) => choice,
            Chosen::Ask(question, target) => {
                return Ok(Start::Ask(StoryAnswer::NeedsAiConsent {
                    question,
                    target: Box::new(target),
                    unsaved: Vec::new(),
                }));
            }
        };
        Ok(Start::Go(Prepared {
            rejected: ai.rejected(account, &project).await,
            creates: rules.creates,
            project,
            choice,
        }))
    }

    async fn find_ideas(
        &self,
        account: &Account,
        ai: &AiDesk,
        epic: Option<&StoryKey>,
        prepared: &Prepared,
        cancel: &CancellationToken,
    ) -> Result<Vec<AiIdea>, String> {
        let turn = async { Ok(ai.turn.lock().await) };
        let _turn = unless_stopped(cancel, turn).await?;
        let rejected = prepared.rejected.clone();
        let reading = self.backlog(account, epic, rejected.clone());
        let backlog = unless_stopped(cancel, reading).await?;
        let job = ideas_job(&backlog);
        let reply = ai.programs.run(&prepared.choice, &job, cancel).await;
        let reply = reply.map_err(|error| error.to_string())?;
        let Answer::Checked(value) = reply.answer else {
            return Err(NO_FORM.into());
        };
        let (others, mut keys) = {
            let state = self.lock();
            let keys = state.board.stories.iter().map(|story| story.key.0.clone());
            let keys: HashSet<String> = keys.collect();
            (state.others(Uuid::nil(), account), keys)
        };
        keys.extend(epic.map(|epic| epic.0.clone()));
        let project = prepared.project.clone();
        in_background(move || {
            let ideas = read_ideas(&value, &project, |key| keys.contains(key));
            let ideas = ideas.map_err(|error| error.to_string())?.into_iter();
            let ideas = ideas.filter(|idea| is_wanted(idea, &rejected));
            Ok(ideas.map(|idea| compared(idea, &others)).collect())
        })
        .await?
    }

    /// What the AI sees. Names of people are no part of it.
    async fn backlog(
        &self,
        account: &Account,
        epic: Option<&StoryKey>,
        rejected: Vec<String>,
    ) -> Result<Backlog, String> {
        let (stories, others, examples) = {
            let state = self.lock();
            let all = &state.board.stories;
            let is_in = |story: &&Story| epic.is_some() && story.epic.as_ref() == epic;
            let (stories, others): (Vec<&Story>, Vec<&Story>) = all.iter().partition(is_in);
            let list = if stories.is_empty() {
                &others
            } else {
                &stories
            };
            let whole = list.iter().filter(|story| story.sub_task_of.is_none());
            let examples = whole.take(EXAMPLES).map(|story| story.key.clone());
            let examples: Vec<_> = examples.collect();
            let known = |list: &[&Story]| list.iter().map(|story| known(story)).collect::<Vec<_>>();
            (known(&stories), known(&others), examples)
        };
        // The board has no epics, so also its title comes from Jira itself.
        let epic = match epic {
            Some(key) => Some(self.whole(account, key).await?),
            None => None,
        };
        let is_blank = |text: &str| text.trim().is_empty();
        if epic
            .as_ref()
            .is_some_and(|epic| is_blank(&epic.title) && is_blank(&epic.text))
        {
            return Err(EMPTY_EPIC.into());
        }
        let mut read = Vec::new();
        for key in examples {
            // They only show the style, so it works without them.
            if let Ok(example) = self.whole(account, &key).await {
                read.push(example);
            }
        }
        Ok(Backlog {
            epic,
            stories,
            others,
            examples: read,
            rejected,
        })
    }

    async fn whole(&self, account: &Account, key: &StoryKey) -> Result<Whole, String> {
        let asked = key.clone();
        let details = self.ask_jira(account, async move |jira| jira.details(&asked, None).await);
        let details = details.await.map_err(|error| error.to_string())?;
        Ok(Whole {
            text: plain(&details.description),
            title: details.title,
        })
    }
}

/// Only for work that can be left at any point.
pub(super) async fn unless_stopped<T>(
    cancel: &CancellationToken,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(STOPPED.into()),
        done = work => done,
    }
}

fn known(story: &Story) -> Known {
    Known {
        key: story.key.clone(),
        title: story.title.clone(),
        status: story.status.name.clone(),
    }
}

fn is_wanted(idea: &AiIdea, rejected: &[String]) -> bool {
    let mut rejected = rejected.iter();
    !rejected.any(|title| Likeness::of(title, &idea.title).is_same())
}

/// We compare the titles, since an AI may miss a story or hide it.
fn compared(idea: AiIdea, others: &[Other]) -> AiIdea {
    let Beside { same, close } = Beside::of(&idea.title, others);
    let similar = same.or(close).map(|other| other.plain());
    AiIdea { similar, ..idea }
}
