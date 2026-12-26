//! Sprints that are created, started and completed.
//!
//! The end of a sprint is the only change here that nothing takes back, and what
//! is still open in it would be lost from sight. So this looks into the sprint
//! before and after the stories move, and closes it only if nothing is left.

mod complete;
mod wording;

use jiff::{SignedDuration, Timestamp};

use self::wording::{active_already, may_not, question, unclear};
use super::Engine;
use super::text::{Label, NOT_SENT, not_logged, one_line};
use crate::domain::sprint_name::called_among;
use crate::domain::{
    JiraAccount, Right, SprintAnswer, SprintFacts, SprintRequest, SprintState, is_same_name,
};
use crate::engine::failure::Failure;
use crate::ports::{NewSprint, PortError, SprintStart};

type Account = Option<JiraAccount>;

const BUSY: &str = "Another change of a sprint is still on its way. Try again in a moment.";
const NO_NAME: &str = "The sprint needs a name.";
const NO_TIME: &str = "The sprint has to end after it starts.";
const OVER: &str = "The last day of the sprint is already over.";
const GONE: &str = "This sprint isn't on the board any more. Look at the board again.";

/// A change of a sprint whose entry in the log has no result yet.
struct Logged {
    id: u64,
    label: Label,
}

impl Engine {
    /// Does what the user wants with a sprint. `account` is whose data they saw.
    pub async fn sprint(&self, account: Account, request: SprintRequest) -> SprintAnswer {
        let result = match request {
            SprintRequest::Create { name, goal } => {
                self.create_sprint(&account, &name, &goal).await
            }
            SprintRequest::BeforeStart { sprint } => self.before_start(&account, sprint).await,
            SprintRequest::Start {
                seen,
                goal,
                starts,
                ends,
                agreed,
            } => {
                let start = SprintStart {
                    expected: seen,
                    goal: goal.trim().into(),
                    starts,
                    ends,
                };
                self.start_sprint(&account, start, agreed).await
            }
            SprintRequest::BeforeEnd { sprint } => self.before_end(&account, sprint).await,
            SprintRequest::Complete { seen, to, typed } => {
                self.complete_sprint(&account, seen, to, &typed).await
            }
        };
        result.unwrap_or_else(SprintAnswer::Failed)
    }

    async fn create_sprint(
        &self,
        account: &Account,
        name: &str,
        goal: &str,
    ) -> Result<SprintAnswer, String> {
        let _turn = self.sprint_turn().try_lock().map_err(|_| BUSY)?;
        self.may_change_sprints()?;
        // Jira does the same with the spaces.
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(NO_NAME.into());
        }
        // This is also what makes another try after a lost answer safe.
        let is_there = |sprints: &[SprintFacts]| {
            sprints
                .iter()
                .any(|sprint| is_same_name(&sprint.name, &name))
        };
        if is_there(&self.open_sprints(account).await?) {
            return Err(format!("There is a {name} already. Pick another name."));
        }
        let logged = self.log_sprint("create a sprint", &name).await?;
        let new = NewSprint {
            name: name.clone(),
            goal: goal.trim().into(),
        };
        let call = self.ask_jira(account, async move |jira| jira.create_sprint(&new).await);
        let mut result = call.await;
        if result.as_ref().is_err_and(is_unknown)
            && let Ok(sprints) = self.open_sprints(account).await
            && is_there(&sprints)
        {
            result = Ok(());
        }
        self.end_log(&logged, &result);
        self.check_jira().await;
        match result {
            Ok(()) => Ok(SprintAnswer::Done(format!("Created {name}."))),
            Err(error) if is_unknown(&error) => Err(unclear(&name, "was created", &error)),
            Err(error) => Err(error.to_string()),
        }
    }

    async fn before_start(&self, account: &Account, sprint: u64) -> Result<SprintAnswer, String> {
        let sprints = self.open_sprints(account).await?;
        let active = active(&sprints);
        let found = sprints.iter().find(|x| x.id == sprint).ok_or(GONE)?;
        if found.state == SprintState::Active {
            return Err(active_already(&name_among(&sprints, found)));
        }
        Ok(SprintAnswer::Start {
            sprint: found.clone(),
            active: active.into_iter().map(|(_, name)| name).collect(),
        })
    }

    async fn start_sprint(
        &self,
        account: &Account,
        start: SprintStart,
        agreed: Option<Vec<u64>>,
    ) -> Result<SprintAnswer, String> {
        let _turn = self.sprint_turn().try_lock().map_err(|_| BUSY)?;
        self.may_change_sprints()?;
        if start.starts >= start.ends {
            return Err(NO_TIME.into());
        }
        // Only the user knows when a day ends for them.
        if Timestamp::now().duration_since(start.ends) > SignedDuration::from_hours(24) {
            return Err(OVER.into());
        }
        let sprints = self.open_sprints(account).await?;
        let name = name_among(&sprints, &start.expected);
        let now = sprints.iter().find(|x| x.id == start.expected.id);
        let now = now.ok_or(GONE)?;
        if now.state == SprintState::Active {
            return Err(active_already(&name));
        }
        if *now != start.expected {
            return Err(wording::changed(&name));
        }
        let (ids, names): (Vec<u64>, Vec<String>) = active(&sprints).into_iter().unzip();
        // A yes counts only for what the question said.
        if agreed.as_ref() != Some(&ids) {
            return Ok(SprintAnswer::NeedsConfirmation {
                question: question(&name, &names),
                active: ids,
            });
        }
        let logged = self.log_sprint("start a sprint", &name).await?;
        let id = start.expected.id;
        let call = self.ask_jira(account, async move |jira| jira.start_sprint(&start).await);
        let result = call.await;
        let result = self.settled(account, id, SprintState::Active, result).await;
        self.end_log(&logged, &result);
        self.check_jira().await;
        match result {
            Ok(()) => Ok(SprintAnswer::Done(format!("Started {name}."))),
            Err(error) if is_unknown(&error) => Err(unclear(&name, "was started", &error)),
            Err(error) => Err(error.to_string()),
        }
    }

    /// After a lost answer, the sprint itself tells whether it changed. If it still
    /// looks as before, the change may only be late, so that stays unknown.
    async fn settled(
        &self,
        account: &Account,
        id: u64,
        wanted: SprintState,
        result: Result<(), PortError>,
    ) -> Result<(), PortError> {
        if !result.as_ref().is_err_and(is_unknown) {
            return result;
        }
        let look = self.ask_jira(account, async move |jira| jira.sprint(id).await);
        match look.await {
            Ok(now) if now.state == wanted => Ok(()),
            _ => result,
        }
    }

    async fn open_sprints(&self, account: &Account) -> Result<Vec<SprintFacts>, String> {
        let sprints = self.ask_jira(account, async |jira| jira.sprints().await);
        sprints.await.map_err(|error| error.to_string())
    }

    /// Jira would say so too, but only after the stories have moved.
    fn may_change_sprints(&self) -> Result<(), String> {
        let state = self.lock();
        let mut denied = state.board.denied.iter();
        let denied = denied.find(|denied| denied.right == Right::Sprints);
        denied.map_or(Ok(()), |x| Err(may_not(x.right, &x.project)))
    }

    /// Returns once it is on disk that Jira gets this change.
    async fn log_sprint(&self, what: &str, name: &str) -> Result<Logged, String> {
        let label = Label {
            what: what.into(),
            target: Some(one_line(name)),
            done: String::new(),
        };
        let id = {
            let mut state = self.lock();
            let id = state.next_id();
            state.log_start(id, &label);
            self.publish(&mut state);
            id
        };
        let logged = Logged { id, label };
        match self.note(id).await {
            Ok(()) => Ok(logged),
            Err(failure) => {
                let why = match failure {
                    Failure::NotLogged(why) => not_logged(&why),
                    _ => NOT_SENT.into(),
                };
                self.change(|state| state.log_end(id, &logged.label, &why));
                Err(why)
            }
        }
    }

    fn end_log(&self, logged: &Logged, result: &Result<(), PortError>) {
        let result = match result {
            Ok(()) => "ok".into(),
            Err(error) => one_line(&error.to_string()),
        };
        self.change(|state| state.log_end(logged.id, &logged.label, &result));
    }
}

/// How to call a sprint, also if another one has the same name.
fn name_among(sprints: &[SprintFacts], sprint: &SprintFacts) -> String {
    let all = sprints.iter().map(|x| (x.id, &*x.name));
    called_among(all, sprint.id, &sprint.name)
}

/// The IDs and names of the active ones.
fn active(sprints: &[SprintFacts]) -> Vec<(u64, String)> {
    let active = sprints.iter().filter(|x| x.state == SprintState::Active);
    active.map(|x| (x.id, name_among(sprints, x))).collect()
}

/// Whether Jira may have made the change nevertheless.
fn is_unknown(error: &PortError) -> bool {
    matches!(error, PortError::NoAnswer(_) | PortError::Other(_))
}
