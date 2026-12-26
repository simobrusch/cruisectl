//! Whether an agent can start on a story: `:ready`. What costs nothing comes first, and
//! nobody pays twice for the same text.

use std::fmt::Write as _;

use uuid::Uuid;

use super::consent::{Chosen, Purpose};
use super::suggest::unless_stopped;
use super::{Account, AiDesk, Engine, STOPPED};
use crate::ai::{Answer, Choice};
use crate::domain::{
    AiTarget, Fingerprint, Readiness, ReadyBy, ReadyRecord, StoryAnswer, StoryDetails, StoryKey,
};
use crate::ready::{left_out, read_answer, ready_job, rules};
use crate::store::SavedReady;

const NO_AI: &str = "No AI can check stories here. You can say :ready yes yourself.";
const NOBODY_KNOWS: &str = "Jira hasn't said yet whose stories these are. Try again later.";
const BAD_ANSWER: &str = "The AI didn't answer as asked, so the story isn't checked. Try again.";

/// A story as it was just read.
struct Story {
    site: String,
    key: StoryKey,
    details: StoryDetails,
    print: Fingerprint,
    /// What was known about it before.
    known: Option<ReadyRecord>,
}

/// What can be told without an AI.
enum First {
    Known(StoryAnswer),
    Ask(Box<Story>),
}

impl Engine {
    /// The user can stop it from the first moment until there is an answer.
    pub(super) async fn check_story(
        &self,
        account: &Account,
        id: Uuid,
        key: &StoryKey,
        agreed: Option<&AiTarget>,
    ) -> Result<StoryAnswer, String> {
        let cancel = self.begin_look(id)?;
        let work = async {
            let first = unless_stopped(&cancel, self.look_first(account, key)).await?;
            if let First::Known(answer) = first {
                return Ok(answer);
            }
            let desk = self.desk().ok_or(NO_AI)?;
            let ai = desk.ai.as_ref().ok_or(NO_AI)?;
            let project = key.project().unwrap_or_default();
            let choose = async || {
                let rules = desk.rules(project).await?;
                ai.choose(account, (project, Purpose::Check), &rules, agreed)
                    .await
            };
            // Whoever has to say yes first doesn't wait for the checks before this one.
            if let Chosen::Ask(question, target) = unless_stopped(&cancel, choose()).await? {
                return Ok(needs_yes(question, target));
            }
            let turn = async { Ok(ai.turn.lock().await) };
            let _turn = unless_stopped(&cancel, turn).await?;
            // It can have waited for long, and somebody else may have asked the same.
            let story = match unless_stopped(&cancel, self.look_first(account, key)).await? {
                First::Known(answer) => return Ok(answer),
                First::Ask(story) => story,
            };
            // The settings can have changed meanwhile too.
            let choice = match unless_stopped(&cancel, choose()).await? {
                Chosen::Go(choice) => choice,
                Chosen::Ask(question, target) => return Ok(needs_yes(question, target)),
            };
            let record = self.judge(ai, &choice, &story, &cancel).await?;
            self.tell_judged(*story, record).await
        };
        let checked = work.await;
        self.lock().new_stories.looks.retain(|look| look.id != id);
        // What was paid for stays, also if the stop came a moment later.
        checked.map_err(|why| {
            if cancel.is_cancelled() {
                STOPPED.into()
            } else {
                why
            }
        })
    }

    /// The user's own word, which counts more than any other, or takes it back.
    pub(in crate::engine::create) async fn say_ready(
        &self,
        account: &Account,
        key: &StoryKey,
        is_ready: bool,
    ) -> Result<StoryAnswer, String> {
        let story = self.read_to_check(account, key).await?;
        let is_mine = |kept: &&ReadyRecord| {
            kept.by == ReadyBy::Me && kept.answer.readiness == Readiness::Ready
        };
        let key = story.key.clone();
        if !is_ready && !story.known.as_ref().is_some_and(|kept| is_mine(&kept)) {
            let text = format!("You haven't called {key} ready, so nothing has changed.");
            return Ok(StoryAnswer::Done(text));
        }
        let (readiness, text) = if is_ready {
            let text =
                format!("{key} counts as ready until its text changes. :ready no undoes it.");
            (Readiness::Ready, text)
        } else {
            let text = format!("{key} doesn't count as ready any more. :ready checks it.");
            (Readiness::Unknown, text)
        };
        let now = jiff::Timestamp::now();
        let record = ReadyRecord::by_me(story.print.clone(), readiness, now);
        let (_, is_saved) = self.keep_answer(&story, record).await;
        Ok(StoryAnswer::Done(with_warning(text, is_saved)))
    }

    async fn read_to_check(&self, account: &Account, key: &StoryKey) -> Result<Story, String> {
        let site = match account {
            Some(account) => account.site.clone(),
            None if self.lock().demo => String::new(),
            None => return Err(NOBODY_KNOWS.into()),
        };
        let asked = key.clone();
        let details = self.ask_jira(account, async move |jira| jira.details(&asked, None).await);
        let details = details.await.map_err(|error| error.to_string())?;
        let known = self.book().ready_of(&site, &details.key).await;
        Ok(Story {
            site,
            key: details.key.clone(),
            print: Fingerprint::of_details(&details),
            details,
            known: known.map_err(|error| error.to_string())?,
        })
    }

    async fn look_first(&self, account: &Account, key: &StoryKey) -> Result<First, String> {
        let story = self.read_to_check(account, key).await?;
        let kept = story.known.as_ref().filter(|kept| {
            kept.is_about(&story.print) && kept.answer.readiness != Readiness::Unknown
        });
        if let Some(mine) = kept.filter(|kept| kept.by == ReadyBy::Me) {
            return Ok(First::Known(self.tell_again(&story, mine.clone()).await));
        }
        match rules(&story.details) {
            Some(Readiness::Unknown) => {
                let why = story.details.comments_problem.unwrap_or_default();
                Err(format!(
                    "The comments of {} couldn't be read, so nobody can tell whether it's \
                     ready: {why}",
                    story.key
                ))
            }
            Some(readiness) => {
                let now = jiff::Timestamp::now();
                let found = ReadyRecord::by_rules(story.print.clone(), readiness, now);
                let (record, is_saved) = self.keep_answer(&story, found).await;
                let text = with_warning(told(&story.key, &record), is_saved);
                Ok(First::Known(StoryAnswer::Done(text)))
            }
            None => match kept.filter(|kept| kept.by != ReadyBy::Rules) {
                Some(kept) => Ok(First::Known(self.tell_again(&story, kept.clone()).await)),
                None => Ok(First::Ask(Box::new(story))),
            },
        }
    }

    /// Nothing has changed since this answer, so it holds again.
    async fn tell_again(&self, story: &Story, kept: ReadyRecord) -> StoryAnswer {
        let text = format!(
            "Nothing has changed since the last check: {}",
            told(&story.key, &kept)
        );
        let (_, is_saved) = self.keep_answer(story, kept).await;
        StoryAnswer::Done(with_warning(text, is_saved))
    }

    async fn judge(
        &self,
        ai: &AiDesk,
        choice: &Choice,
        story: &Story,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Result<ReadyRecord, String> {
        let job = ready_job(&story.details, None);
        let reply = ai.programs.run(choice, &job, cancel).await;
        let reply = reply.map_err(|error| error.to_string())?;
        let Answer::Checked(value) = reply.answer else {
            return Err(BAD_ANSWER.into());
        };
        let answer = read_answer(&value).map_err(|_| BAD_ANSWER)?;
        if answer.readiness == Readiness::Unknown {
            return Err(BAD_ANSWER.into());
        }
        Ok(ReadyRecord::by_agent(
            story.print.clone(),
            choice.program.name().into(),
            answer,
            left_out(&story.details, None),
            jiff::Timestamp::now(),
        ))
    }

    async fn tell_judged(&self, story: Story, found: ReadyRecord) -> Result<StoryAnswer, String> {
        let (record, is_saved) = self.keep_answer(&story, found).await;
        let mut text = told(&story.key, &record);
        // Whoever reads it also tells the board whether the answer still holds.
        let now = self.details(story.key.clone(), None).await;
        let is_other = |now: &StoryDetails| {
            now.comments_problem.is_none() && !record.is_about(&Fingerprint::of_details(now))
        };
        if now.is_ok_and(|now| is_other(&now)) {
            text.push_str(" But somebody has changed it meanwhile. Check it again.");
        }
        Ok(StoryAnswer::Done(with_warning(text, is_saved)))
    }

    /// Returns the answer that counts, since the user can have said something else
    /// meanwhile, and whether it is saved.
    async fn keep_answer(&self, story: &Story, found: ReadyRecord) -> (ReadyRecord, bool) {
        let saved = SavedReady {
            site: story.site.clone(),
            story: story.key.clone(),
            record: found.with_updated(story.details.updated),
        };
        match self
            .book()
            .keep_ready(saved.clone(), story.known.clone())
            .await
        {
            Ok(record) => (record, true),
            Err(error) => {
                tracing::warn!("whether a story is ready could not be saved: {error}");
                let record = saved.record.clone();
                self.learn_mark(saved);
                (record, false)
            }
        }
    }
}

fn needs_yes(question: String, target: AiTarget) -> StoryAnswer {
    StoryAnswer::NeedsAiConsent {
        question,
        target: Box::new(target),
        unsaved: Vec::new(),
    }
}

fn with_warning(text: String, is_saved: bool) -> String {
    if is_saved {
        return text;
    }
    format!("{text} This couldn't be saved, so it's lost when the engine ends.")
}

/// Such as `PAY-1 is unclear, says Codex: ...`.
fn told(key: &StoryKey, record: &ReadyRecord) -> String {
    let (what, why) = match &record.answer.readiness {
        Readiness::Unknown => ("isn't checked", ""),
        Readiness::Ready => ("is ready", ""),
        Readiness::Unclear(why) => ("is unclear", why.as_str()),
        Readiness::TooBig(why) => ("is too big", why.as_str()),
    };
    let who = match &record.by {
        ReadyBy::Rules => String::new(),
        ReadyBy::Agent(name) => format!(", says {name}"),
        ReadyBy::Me => ", as you said".into(),
    };
    let mut text = format!("{key} {what}{who}");
    if why.is_empty() {
        text.push('.');
    } else {
        let _ = write!(text, ": {why}");
    }
    if !record.answer.questions.is_empty() {
        text.push_str(" :ready ask puts its questions into a comment.");
    }
    text
}
