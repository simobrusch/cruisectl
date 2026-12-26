//! What the user can start for a story, and all that the agent would be told.

use super::Live;
use crate::agent::live::{Brief, INSTRUCTIONS, LiveError, check_model};
use crate::ai::Program;
use crate::clean::clean;
use crate::config::{Config, RepoConfig};
use crate::domain::{
    AgentKind, AgentOffer, AgentRepo, Alone, ByItself, JiraAccount, Story, StoryDetails, StoryKey,
};
use crate::engine::Engine;
use crate::engine::hosting::Host;
use crate::engine::hosting::requests::{agent_of, folders_of, model_of};
use crate::engine::hosting::reviewer::review_after;
use crate::engine::text::missing;
use crate::git::branch_name;

const OTHER_ACCOUNT: &str =
    "The account changed, so no agent has started. Look at the story again first.";
const NO_REPOS: &str = "Your settings have no repo with a name on GitHub. Add one under [[repos]], \
     with the agents that may see its code.";

/// What the user sees, and what it is made of.
pub(super) struct Offer {
    pub shown: AgentOffer,
    /// As Jira has it now.
    pub story: Box<StoryDetails>,
}

impl Engine {
    /// Tells no agent anything.
    pub(super) async fn offer(
        &self,
        host: &Host,
        live: &Live,
        account: Option<&JiraAccount>,
        key: &StoryKey,
    ) -> Result<Offer, String> {
        let story = self.story_on_board(account, key)?;
        let (config, _) = host.settings.read(false).await?;
        let mut repos = repos(&config, &story);
        if repos.is_empty() {
            return Err(NO_REPOS.into());
        }
        for repo in &mut repos {
            if let Some(branch) = self.kept_branch(live, account, key, &repo.name).await {
                repo.branch = branch;
            }
        }
        let limits = config.of_loop;
        let by_itself = host.closed.is_none().then_some(ByItself {
            hours: limits.hours,
            dollars: limits.dollars,
        });
        self.offer_in(account, key, repos, by_itself).await
    }

    /// With the story as Jira has it now.
    pub(super) async fn offer_in(
        &self,
        account: Option<&JiraAccount>,
        key: &StoryKey,
        repos: Vec<AgentRepo>,
        by_itself: Option<ByItself>,
    ) -> Result<Offer, String> {
        let details = self.details(key.clone(), None).await;
        let details = details.map_err(|unread| unread.why)?;
        self.check_account(account)?;
        offer_of(details, repos, by_itself)
    }

    /// The branch of the last agent in a terminal, or why nobody can tell. The next one goes
    /// on there, although the title of the story can have changed, and the name of the
    /// branch with it. `None` if there is no such branch.
    pub(in crate::engine::hosting) async fn kept_branch(
        &self,
        live: &Live,
        account: Option<&JiraAccount>,
        key: &StoryKey,
        repo: &str,
    ) -> Option<Result<String, String>> {
        let last = {
            let state = self.lock();
            let last = state.own.last_folder_of(account, key, repo);
            last.map(std::path::Path::to_path_buf)
        }?;
        // Without one, it was deleted since, so a new one begins.
        let branch = live.folders.branch_at(repo, &last).await.transpose()?;
        Some(branch.map_err(|failure| {
            format!(
                "The work folder of the last agent can't be looked at: {}.",
                failure.why
            )
        }))
    }

    /// The story, if the user still has the account that they saw.
    pub(super) fn story_on_board(
        &self,
        account: Option<&JiraAccount>,
        key: &StoryKey,
    ) -> Result<Story, String> {
        self.check_account(account)?;
        let snapshot = self.updates().borrow();
        let mut stories = snapshot.stories.iter();
        let story = stories.find(|story| story.key == *key);
        story.cloned().ok_or_else(|| missing(key))
    }

    pub(super) fn check_account(&self, account: Option<&JiraAccount>) -> Result<(), String> {
        if self.lock().whose.account.as_ref() == account {
            Ok(())
        } else {
            Err(OTHER_ACCOUNT.into())
        }
    }
}

fn offer_of(
    story: Box<StoryDetails>,
    repos: Vec<AgentRepo>,
    by_itself: Option<ByItself>,
) -> Result<Offer, String> {
    let brief = Brief::new(INSTRUCTIONS, &story);
    // It can be too long for any agent.
    brief.text().map_err(|error| error.to_string())?;
    Ok(Offer {
        shown: AgentOffer {
            story: story.key.clone(),
            title: story.title.clone(),
            repos,
            instructions: INSTRUCTIONS.into(),
            task: brief.task(),
            by_itself,
        },
        story,
    })
}

/// Each repo once, those for the project of the story first.
fn repos(config: &Config, story: &Story) -> Vec<AgentRepo> {
    let is_for_it = |repo: &RepoConfig| {
        let mut projects = repo.jira_projects.iter();
        let of_story = story.key.project();
        projects.any(|one| of_story.is_some_and(|of_story| one.eq_ignore_ascii_case(of_story)))
    };
    let (first, rest): (Vec<_>, Vec<_>) = config.repos.iter().partition(|repo| is_for_it(repo));
    let mut found: Vec<AgentRepo> = Vec::new();
    for repo in first.into_iter().chain(rest) {
        let Some(name) = &repo.github else {
            continue;
        };
        if found
            .iter()
            .any(|known| known.name.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let branch = branch_name(&repo.branch, &story.key, &story.title, &story.kind);
        found.push(AgentRepo {
            name: name.clone(),
            branch: branch.map_err(|error| error.to_string()),
            agents: agents(config, repo, name),
            has_tests: repo.test.is_some(),
        });
    }
    found
}

/// What the settings say of this agent there now.
pub(super) fn agent_now(config: &Config, repo: &str, id: &str) -> Option<AgentKind> {
    let is_it = |of: &&RepoConfig| of.github.as_deref() == Some(repo);
    let of = config.repos.iter().find(is_it)?;
    let mut agents = agents(config, of, repo).into_iter();
    agents.find(|agent| agent.id == id)
}

/// All that a folder of the repo names, the ones that can start first.
fn agents(config: &Config, repo: &RepoConfig, name: &str) -> Vec<AgentKind> {
    let mut ids: Vec<&str> = Vec::new();
    for entry in folders_of(config, name).iter().flat_map(|(_, all)| *all) {
        if !ids.contains(&&*entry.name) {
            ids.push(&entry.name);
        }
    }
    let kind = |id: &str| {
        let program = program(id);
        let model = may_start(config, repo, id, program);
        let (model, why_not) = match model {
            Ok(model) => (model, None),
            Err(why) => (None, Some(why)),
        };
        AgentKind {
            id: id.into(),
            name: program.map_or_else(|| clean(id), |program| program.name().into()),
            model,
            why_not,
            by_itself: alone(config, repo, id),
        }
    };
    let mut kinds: Vec<_> = ids.into_iter().map(kind).collect();
    kinds.sort_by_key(|kind| kind.why_not.is_some());
    kinds
}

fn alone(config: &Config, repo: &RepoConfig, id: &str) -> Result<Alone, String> {
    agent_of(config, repo, Some(id))?;
    Ok(Alone {
        model: model_of(config, repo, id)?,
        reviewer: review_after(config, repo, id)?,
    })
}

pub(super) fn program(id: &str) -> Option<Program> {
    Program::ALL.into_iter().find(|one| one.command() == id)
}

/// The model that it has to use there, if the settings name one.
fn may_start(
    config: &Config,
    repo: &RepoConfig,
    id: &str,
    program: Option<Program>,
) -> Result<Option<String>, String> {
    let program = match program {
        Some(program @ (Program::Claude | Program::OpenCode)) => program,
        Some(Program::Copilot) => {
            return Err(LiveError::UnknownRights(Program::Copilot).to_string());
        }
        None => return Err(LiveError::NotYet(clean(id)).to_string()),
    };
    agent_of(config, repo, Some(id))?;
    let model = model_of(config, repo, id)?;
    check_model(program, model.as_deref()).map_err(|error| error.to_string())?;
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::offer_of;
    use crate::domain::samples::details;

    #[test]
    fn a_story_that_is_too_long_for_an_agent_is_not_offered() {
        let mut story = details();
        assert!(offer_of(Box::new(story.clone()), Vec::new(), None).is_ok());
        story.criteria = vec!["A line of it.".into(); 20_000];
        let why = offer_of(Box::new(story), Vec::new(), None)
            .err()
            .expect("it is too long");
        assert!(why.contains("too long for an agent"), "{why}");
    }
}
