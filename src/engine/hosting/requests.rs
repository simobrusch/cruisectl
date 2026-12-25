//! What the user wants from the works.

use super::Host;
use crate::clean::clean;
use crate::config::{Config, RepoConfig};
use crate::domain::Story;
use crate::domain::work::{HandOver, UserWish, Wish, WorkId, WorkRequest};
use crate::engine::Engine;
use crate::engine::text::missing;
use crate::engine::works::NewWork;
use crate::git::branch_name;
use crate::protocol::ActionOutcome;
use crate::store::Beside;

const ONLY_A_DEMO: &str = "In the demo, no agent builds a story for real. Nothing was changed.";
const OTHER_ACCOUNT: &str =
    "The account changed, so no agent has begun. Look at the story again first.";
const NO_REASON: &str = "Write why this is fine.";

impl Engine {
    /// Counts once this returns, also after a crash. The user sees it by then.
    pub async fn work(&self, request: WorkRequest) -> ActionOutcome {
        let Some(host) = self.host() else {
            return ActionOutcome::Failed(ONLY_A_DEMO.into());
        };
        let nothing_to_say = |()| String::new();
        let result = match request {
            WorkRequest::Start(order) => self.hand_over(&host, order).await,
            WorkRequest::Move { work, place } => {
                host.works.move_to(work, place).await.map(nothing_to_say)
            }
            WorkRequest::Tell { work, what } => host.pass_on(work, what).await.map(nothing_to_say),
        };
        self.show_works(&host);
        result.map_or_else(ActionOutcome::Failed, ActionOutcome::Done)
    }

    async fn hand_over(&self, host: &Host, order: HandOver) -> Result<String, String> {
        if let Some(why) = host.closed {
            return Err(why.into());
        }
        let config = self.loop_settings(host).await?;
        let repo = repo_of(&config, &order.repo)?;
        let agent = agent_of(repo, order.agent.as_deref())?;
        let story = self.story_for(&order)?;
        let branch = branch_name(&repo.branch, &story.key, &story.title, &story.kind);
        let new = NewWork {
            story: story.key,
            repo: repo.github.clone().unwrap_or(order.repo),
            branch: branch.map_err(|error| error.to_string())?,
            beside: Beside {
                account: order.account,
                agent: Some(agent.clone()),
                me: order.me,
                ..Beside::default()
            },
        };
        let text = format!("{} is handed to {agent}.", new.story);
        host.works.add(new).await?;
        Ok(text)
    }

    /// The story, if the user still has the accounts that they saw.
    fn story_for(&self, order: &HandOver) -> Result<Story, String> {
        let state = self.lock();
        state.may_act(order.me.as_deref())?;
        let snapshot = self.updates().borrow();
        if snapshot.account != order.account {
            return Err(OTHER_ACCOUNT.into());
        }
        let mut stories = snapshot.stories.iter();
        let story = stories.find(|story| story.key == order.story);
        story.cloned().ok_or_else(|| missing(&order.story))
    }
}

impl Host {
    async fn pass_on(&self, work: WorkId, wish: UserWish) -> Result<(), String> {
        let wish = match wish {
            UserWish::Pause => Wish::Pause,
            UserWish::Go => Wish::Go,
            UserWish::TakeOver => Wish::TakeOver,
            UserWish::HandBack => return self.works.hand_back(work).await,
            UserWish::Accept { checks, reason } => {
                let reason = clean(&reason);
                let reason = reason.trim();
                if reason.is_empty() {
                    return Err(NO_REASON.into());
                }
                return self.works.accept(work, checks, reason).await;
            }
            UserWish::Undo => Wish::Undo,
            UserWish::SendBack(text) => Wish::SendBack(text),
            UserWish::Drop => Wish::Drop,
        };
        self.works.wish(work, wish).await
    }
}

fn repo_of<'a>(config: &'a Config, name: &str) -> Result<&'a RepoConfig, String> {
    let is_it = |repo: &&RepoConfig| {
        let github = repo.github.as_ref();
        github.is_some_and(|github| github.eq_ignore_ascii_case(name))
    };
    config.repos.iter().find(is_it).ok_or_else(|| {
        let name = clean(name);
        format!("Your settings have no repo {name}. Add it with the agents that may see its code.")
    })
}

/// The program for the work, which may see the code only if the user has said so.
fn agent_of(repo: &RepoConfig, wanted: Option<&str>) -> Result<String, String> {
    let github = repo.github.as_deref().unwrap_or_default();
    let names: Vec<&str> = repo.agents.iter().map(|agent| &*agent.name).collect();
    let name = match (wanted.or(repo.agent.as_deref()), &names[..]) {
        (Some(name), _) => name,
        (None, [only]) => only,
        (None, []) => {
            return Err(format!(
                "Your settings allow no agent in {github}. Add one to \"agents\" there."
            ));
        }
        (None, [.., last]) => {
            return Err(format!(
                "Your settings allow several agents in {github}. Name one there, like \
                 agent = \"{last}\"."
            ));
        }
    };
    if names.contains(&name) {
        return Ok(name.to_string());
    }
    let name = clean(name);
    Err(format!(
        "Your settings don't allow {name} in {github}. Add it to \"agents\" there."
    ))
}
