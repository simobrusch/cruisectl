//! Edits stories without writing over what others wrote.
//!
//! Jira replaces a field as a whole and never says that it changed meanwhile. So
//! each change starts with a look at what the story has now, sends only what the
//! user changed, and ends with a look at the history.

mod blocks;
mod gap;
pub(crate) mod local;
mod now;
mod open;
mod plan;

use std::slice;
use std::time::Duration;

use reqwest::Method;
use serde_json::Value;
use tokio::time::sleep;

use self::gap::Sent;
use self::now::{Now, is_gone, values};
use self::plan::{Plan, Planned, is_equal, landed, plan};
use super::client::Answer;
use super::details::path;
use super::writer::{Rounds, Writer};
use crate::domain::{
    Changed, ESTIMATE, HistoryMark, Landed, Replaced, SavedChange, StoryChange, StoryKey,
    StoryValues,
};
use crate::ports::PortError;

const NO_REMOVAL: &str =
    "The board can change this estimate, but not remove it. Do that in your browser.";

/// The history can lag behind the story. Then there is one more look after this.
const LAG: Duration = Duration::from_secs(1);

/// How the estimate goes to Jira.
struct Estimate {
    /// The ID of its field, if the board has one.
    field: Option<String>,
    is_on_screen: bool,
}

impl Estimate {
    /// The ID of the field if it can be sent with the others.
    fn with_others(&self) -> Option<&str> {
        self.field.as_deref().filter(|_| self.is_on_screen)
    }
}

impl Writer<'_> {
    pub async fn edit_story(&self, change: &StoryChange) -> Result<Changed, PortError> {
        let path = path(&change.key)?;
        let estimate = self.limit.prepare(self.way_of_estimate(change, &path));
        let estimate = estimate.await?;
        let mut rounds = Rounds::default();
        loop {
            let now = self.look(change, &path, estimate.field.as_deref());
            let now = self.limit.prepare(now).await?;
            let seen = self.now();
            let plan = match plan(change, &now)? {
                Planned::Go(plan) => plan,
                Planned::Not(answer) => return Ok(answer),
            };
            let is_removal = plan.values.get(ESTIMATE).is_some_and(Value::is_null);
            if is_removal && !estimate.is_on_screen {
                return Err(PortError::Refused(NO_REMOVAL.into()));
            }
            let mut answer = None;
            if let Some(body) = plan.body(&now, estimate.with_others()) {
                let turn = self.client.turn(self.limit).await?;
                // Others may have written while this waited.
                if !self.is_fresh(Some(seen)) {
                    rounds.again()?;
                    continue;
                }
                self.own.note(slice::from_ref(&change.id), self.now());
                let request = (Method::PUT, path.as_str(), [("returnIssue", "true")]);
                let request = (request.0, request.1, request.2.as_slice());
                let sent = self.client.change(turn, request, &body, self.limit).await;
                answer = Some(
                    sent.map_err(|failure| match (failure.status, failure.error) {
                        (Some(404), PortError::Refused(_)) => is_gone(&change.key),
                        (_, error) => error,
                    })?,
                );
            }
            let refused = self.estimate_alone(change, &plan, &estimate, answer.is_some());
            let refused = refused.await?;
            let saved = self.saved(change, (&path, &estimate), (&now, &plan), answer, refused);
            return Ok(Changed::Saved(Box::new(saved.await)));
        }
    }

    pub async fn find_change(&self, change: &StoryChange) -> Result<Landed, PortError> {
        let path = path(&change.key)?;
        let field = self.outline().await?.estimate;
        let now = self.look(change, &path, field.as_deref()).await?;
        let mut landed = landed(change, &now)?;
        let mut values = change.after.clone();
        values.retain(|id, _| landed.there.contains(id));
        let sent = Sent {
            values: &values,
            estimate: field.as_deref(),
            me: self.me,
        };
        let mark = change.mark.as_ref();
        let replaced = self.replaced(change, &path, &sent, mark, &now).await;
        landed.is_unchecked = replaced.is_none();
        landed.replaced = replaced.unwrap_or_default();
        Ok(landed)
    }

    /// How the history of the story is now.
    pub async fn history_mark(&self, key: &StoryKey) -> Result<Option<HistoryMark>, PortError> {
        Ok(self.now_of(key, &path(key)?, None).await?.history.mark())
    }

    /// What this change replaced, if the story is like this `now`. `None` if the history
    /// doesn't tell, also not a moment later.
    async fn replaced(
        &self,
        change: &StoryChange,
        path: &str,
        sent: &Sent<'_>,
        mark: Option<&HistoryMark>,
        now: &Now,
    ) -> Option<Vec<Replaced>> {
        let replaced = sent.replaced(mark, now);
        if replaced.is_some() || mark.is_none() {
            return replaced;
        }
        let again = async {
            sleep(LAG).await;
            self.look(change, path, sent.estimate).await
        };
        let later = self.limit.check(again).await?.ok()?;
        sent.replaced(mark, &later)
    }

    async fn look(
        &self,
        change: &StoryChange,
        path: &str,
        estimate: Option<&str>,
    ) -> Result<Now, PortError> {
        let now = self.now_of(&change.key, path, estimate).await?;
        if now.id == change.id {
            return Ok(now);
        }
        Err(PortError::Refused(format!(
            "{} is another story in Jira now, so nothing was sent.",
            change.key
        )))
    }

    async fn way_of_estimate(
        &self,
        change: &StoryChange,
        path: &str,
    ) -> Result<Estimate, PortError> {
        let field = self.outline().await?.estimate;
        let is_on_screen = match &field {
            Some(field) if change.after.contains_key(ESTIMATE) => {
                let screen = self.screen(&change.key, path).await?;
                screen.get(field).is_some()
            }
            _ => false,
        };
        Ok(Estimate {
            field,
            is_on_screen,
        })
    }

    /// Sends an estimate that the edit screen doesn't have. Returns why Jira
    /// refused it, if it took the other fields already.
    async fn estimate_alone(
        &self,
        change: &StoryChange,
        plan: &Plan,
        estimate: &Estimate,
        has_others: bool,
    ) -> Result<Option<String>, PortError> {
        let points = plan.values.get(ESTIMATE).and_then(Value::as_f64);
        let Some(points) = points.filter(|_| !estimate.is_on_screen) else {
            return Ok(None);
        };
        #[expect(clippy::cast_possible_truncation, reason = "it was an f32 before")]
        let sent = self.estimate(&change.id, points as f32).await;
        match sent {
            Ok(()) => Ok(None),
            Err(error @ (PortError::NoAnswer(_) | PortError::Other(_))) => Err(error),
            Err(error) if has_others => Ok(Some(error.to_string())),
            Err(PortError::NotYet(why)) => Err(PortError::Refused(why)),
            Err(error) => Err(error),
        }
    }

    /// What Jira has now, and what of others is gone.
    async fn saved(
        &self,
        change: &StoryChange,
        (path, estimate): (&str, &Estimate),
        (seen, plan): (&Now, &Plan),
        answer: Option<Answer>,
        refused: Option<String>,
    ) -> SavedChange {
        let field = estimate.field.as_deref();
        let refused = refused.map(|why| (ESTIMATE.to_string(), why));
        let is_taken = |id: &&String| refused.as_ref().is_none_or(|(field, _)| field != *id);
        let ids: Vec<&String> = change.after.keys().filter(is_taken).collect();
        let pick = |from: &StoryValues| {
            let values = ids
                .iter()
                .filter_map(|id| Some(((*id).clone(), from.get(*id)?.clone())));
            values.collect::<StoryValues>()
        };
        let before = pick(&seen.values);
        if plan.values.is_empty() {
            return SavedChange {
                now: before.clone(),
                before,
                ..SavedChange::default()
            };
        }
        let after = self.look(change, path, field);
        let after = self.limit.check(after).await.and_then(Result::ok);
        let now = pick(&after_change(
            (seen, plan),
            answer,
            after.as_ref(),
            estimate,
        ));
        let differs = now.iter().filter(|(id, value)| {
            let sent = plan.values.get(*id);
            sent.is_some_and(|sent| !is_equal(id, sent, value))
        });
        let differs = differs.map(|(id, _)| id.clone()).collect();
        let mut values = plan.values.clone();
        values.retain(|id, _| now.contains_key(id));
        let sent = Sent {
            values: &values,
            estimate: field,
            me: self.me,
        };
        let mark = seen.history.mark();
        let replaced = match after {
            Some(after) => {
                self.replaced(change, path, &sent, mark.as_ref(), &after)
                    .await
            }
            None => None,
        };
        SavedChange {
            differs,
            before,
            now,
            is_merged: plan.is_merged,
            is_unchecked: replaced.is_none(),
            replaced: replaced.unwrap_or_default(),
            refused: refused.into_iter().collect(),
        }
    }
}

/// What the story had right after the change.
fn after_change(
    (seen, plan): (&Now, &Plan),
    answer: Option<Answer>,
    after: Option<&Now>,
    estimate: &Estimate,
) -> StoryValues {
    let answered = answer.and_then(|answer| answer.body);
    let answered = answered.filter(|issue| issue["fields"].is_object());
    let answered = answered.map(|issue| values(&issue["fields"], estimate.field.as_deref()));
    // The answer to the change has nothing yet of what came later. An estimate
    // that went alone isn't in it.
    let known = answered.or_else(|| Some(after?.values.clone()));
    let Some(mut now) = known else {
        let sent = plan.values.clone().into_iter();
        return seen.values.clone().into_iter().chain(sent).collect();
    };
    if !estimate.is_on_screen
        && let Some(points) = plan.values.get(ESTIMATE)
    {
        now.insert(ESTIMATE.into(), points.clone());
    }
    now
}
