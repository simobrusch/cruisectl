//! What the user wants from the works.

use std::time::Duration;

use jiff::Timestamp;
use tokio::time::timeout;

use super::Host;
use super::reviewer::reviewer_of;
use super::sources::tells_everybody;
use crate::ai::Program;
use crate::clean::clean;
use crate::config::{AgentEntry, Config, DEFAULT_BRANCH, RepoConfig};
use crate::domain::Story;
use crate::domain::review::{Decision, Said};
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
const OTHER_QUESTION: &str =
    "This work has moved on since you looked, so nothing was changed. Look at it again.";
const NO_REASON: &str = "Write why this is fine.";
/// How long the user waits for GitHub when they hand a story over.
const ABOUT_LIMIT: Duration = Duration::from_secs(10);
/// The programs that can do a step of a work without anybody beside them.
const ABLE: [Program; 2] = [Program::Claude, Program::OpenCode];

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
            WorkRequest::Tell { work, seen, what } => {
                let is_new = what.is_answer() && host.since(work).is_some_and(|now| now != seen);
                if is_new {
                    Err(OTHER_QUESTION.into())
                } else {
                    host.pass_on(work, what).await.map(nothing_to_say)
                }
            }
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
        let agent = agent_of(&config, repo, order.agent.as_deref())?;
        model_of(&config, repo, &agent)?;
        // It comes only after the push, which is too late to hear that it can't work.
        let reviewer = reviewer_of(&config, repo, &agent)?;
        model_of(&config, repo, &reviewer)?;
        let hides = self.hides_stories(&config, repo).await;
        let story = self.story_for(&order)?;
        let branch = branch_of(&repo.branch, &story, hides)?;
        let new = NewWork {
            story: story.key,
            repo: repo.github.clone().unwrap_or(order.repo),
            branch,
            beside: Beside {
                account: order.account,
                agent: Some(agent.clone()),
                me: order.me,
                ..Beside::default()
            },
        };
        let text = format!("{} is handed to {agent}.", new.story);
        // Until the work is there. From then on, a start in a terminal finds the work itself.
        let _claim = host.claim(&new.repo, &new.branch, &new.story)?;
        host.works.add(new).await?;
        Ok(text)
    }

    /// Whether strangers could read the names of branches, and the user hasn't allowed them to
    /// read about stories. If GitHub doesn't tell, they could.
    async fn hides_stories(&self, config: &Config, repo: &RepoConfig) -> bool {
        let name = repo.github.as_deref().unwrap_or_default();
        if tells_everybody(config, name) {
            return false;
        }
        let github = self.ports().github.clone();
        let about = timeout(ABOUT_LIMIT, github.about_repo(name)).await;
        let is_public = about.ok().and_then(Result::ok).and_then(|it| it.is_public);
        is_public != Some(false)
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

/// The key is no secret, and without it nobody would find the story again.
fn branch_of(pattern: &str, story: &Story, hides_title: bool) -> Result<String, String> {
    let name = |pattern, title| branch_name(pattern, &story.key, title, &story.kind);
    let branch = if hides_title {
        // The pattern can have nothing but the title.
        name(pattern, "").or_else(|_| name(DEFAULT_BRANCH, ""))
    } else {
        name(pattern, &story.title)
    };
    branch.map_err(|error| error.to_string())
}

impl Host {
    fn since(&self, work: WorkId) -> Option<Timestamp> {
        let mut states = self.works.states().into_iter();
        let state = states.find(|state| state.saved.work.id == work);
        state.map(|state| state.saved.work.since)
    }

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
            UserWish::Decide { point, leave } => {
                let decision = match leave {
                    None => Decision::Wants,
                    Some(reason) => Decision::Rejects(Said::of(&reason).ok_or(NO_REASON)?),
                };
                return self.works.decide(work, point, decision).await;
            }
            UserWish::Undo => Wish::Undo,
            UserWish::SendBack(text) => Wish::SendBack(text),
            UserWish::Drop => Wish::Drop,
        };
        self.works.wish(work, wish).await
    }
}

fn repo_of<'a>(config: &'a Config, name: &str) -> Result<&'a RepoConfig, String> {
    repos_of(config, name).next().ok_or_else(|| {
        let name = clean(name);
        format!("Your settings have no repo {name}. Add it with the agents that may see its code.")
    })
}

/// A folder of a repo and the agents that may see the code there.
pub(super) type Folder<'a> = (String, &'a [AgentEntry]);

fn may_see((_, agents): &Folder<'_>, agent: &str) -> bool {
    agents.iter().any(|entry| entry.name == agent)
}

pub(super) fn repos_of<'a>(config: &'a Config, name: &str) -> impl Iterator<Item = &'a RepoConfig> {
    let is_it = |repo: &&RepoConfig| {
        let github = repo.github.as_ref();
        github.is_some_and(|github| github.eq_ignore_ascii_case(name))
    };
    config.repos.iter().filter(is_it)
}

/// All folders of a repo, also those that are missing right now.
pub(super) fn folders_of<'a>(config: &'a Config, name: &str) -> Vec<Folder<'a>> {
    let there = repos_of(config, name);
    let there = there.map(|repo| (repo.path.display().to_string(), &*repo.agents));
    let missing = config.missing_repos.iter();
    let missing = missing.filter(|other| other.github.eq_ignore_ascii_case(name));
    let missing = missing.map(|other| (other.folder.clone(), &*other.agents));
    there.chain(missing).collect()
}

/// The program for the work. It may see the code only if the user has said so for every
/// folder of the repo, also for one that is missing right now.
pub(super) fn agent_of(
    config: &Config,
    repo: &RepoConfig,
    wanted: Option<&str>,
) -> Result<String, String> {
    let name = repo.github.as_deref().unwrap_or_default();
    let repos = repos_of(config, name);
    let named: Vec<&str> = repos.filter_map(|x| x.agent.as_deref()).collect();
    let folders = folders_of(config, name);

    let github = clean(name);
    let agent = match (wanted, &named[..]) {
        (Some(agent), _) => agent,
        (None, []) => only_agent(&github, &folders)?,
        (None, [first, rest @ ..]) if rest.iter().all(|other| other == first) => first,
        (None, _) => {
            return Err(format!(
                "Your settings name several agents for {github}. Name the same \"agent\" in all \
                 folders of it."
            ));
        }
    };
    let Some((folder, _)) = folders.iter().find(|folder| !may_see(folder, agent)) else {
        return program_of(agent).map(|program| program.command().into());
    };
    let (agent, folder) = (clean(agent), clean(folder));
    let place = if folders.len() == 1 {
        github
    } else {
        format!("{folder}, which has {github} too")
    };
    Err(format!(
        "Your settings don't allow {agent} in {place}. Add it to \"agents\" there."
    ))
}

/// The program with this name in the settings, if it can work by itself.
pub(super) fn program_of(agent: &str) -> Result<Program, String> {
    let mut able = ABLE.into_iter();
    able.find(|program| program.command() == agent)
        .ok_or_else(|| {
            let able = ABLE.map(Program::command).join(" or ");
            let agent = clean(agent);
            format!("{agent} can't work on a story by itself yet, only {able} can.")
        })
}

/// The model for an agent that may work there, or `None` for the usual one of the
/// program, which `OpenCode` doesn't have. Every folder of the repo has to allow it.
pub(super) fn model_of(
    config: &Config,
    repo: &RepoConfig,
    agent: &str,
) -> Result<Option<String>, String> {
    let name = repo.github.as_deref().unwrap_or_default();
    let folders = folders_of(config, name);
    let allows = |model: Option<&str>| {
        let entry = AgentEntry {
            name: agent.into(),
            model: model.map(Into::into),
        };
        let mut folders = folders.iter();
        folders.all(|(_, agents)| agents.iter().any(|one| one.allows(&entry)))
    };
    let is_opencode = agent == Program::OpenCode.command();
    if !is_opencode && allows(None) {
        return Ok(None);
    }
    let named = folders.iter().flat_map(|(_, agents)| *agents);
    let named = named.filter(|entry| entry.name == agent);
    let mut named: Vec<&str> = named.filter_map(|entry| entry.model.as_deref()).collect();
    named.sort_unstable();
    named.dedup();
    named.retain(|model| !model.ends_with('*') && allows(Some(model)));
    match named[..] {
        [only] => Ok(Some(only.into())),
        _ => {
            let example = if is_opencode {
                "opencode: anthropic/claude-sonnet-5"
            } else {
                "claude: opus"
            };
            Err(format!(
                "Your settings name no single model of {} for {}. Name the same one in all \
                 folders of it, like agents = [\"{example}\"].",
                clean(agent),
                clean(name)
            ))
        }
    }
}

/// The one that every folder allows. If no agent is allowed everywhere, it is one that a
/// folder allows, so that the user hears which other one doesn't.
fn only_agent<'a>(github: &str, folders: &[Folder<'a>]) -> Result<&'a str, String> {
    let all = folders.iter().flat_map(|(_, agents)| *agents);
    let mut all: Vec<&str> = all.map(|entry| &*entry.name).collect();
    all.sort_unstable();
    all.dedup();
    let is_everywhere = |agent: &&&str| folders.iter().all(|folder| may_see(folder, agent));
    let allowed: Vec<&str> = all.iter().filter(is_everywhere).copied().collect();
    match (&allowed[..], &all[..]) {
        ([only], _) | ([], [only, ..]) => Ok(only),
        ([], []) => Err(format!(
            "Your settings allow no agent in {github}. Add one to \"agents\" there."
        )),
        ([first, ..], _) => Err(format!(
            "Your settings allow several agents in {github}. Name one there, like \
             agent = \"{first}\"."
        )),
    }
}

#[cfg(test)]
mod tests;
