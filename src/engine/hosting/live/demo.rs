//! The same in the demo, where a small script plays the agent.

use std::time::Duration;

use tokio::time::sleep;

use super::NO_AGENTS;
use super::offer::Offer;
use crate::ai::Program;
use crate::config::DEFAULT_BRANCH;
use crate::domain::{
    AgentAnswer, AgentKind, AgentOffer, AgentRepo, AgentRequest, AgentStart, JiraAccount, StoryKey,
};
use crate::engine::Engine;
use crate::engine::sessions::NewSession;
use crate::git::branch_name;
use crate::store::Program as Runs;
use crate::terminal::{Colors, Size};

const ONLY_LIVE: &str = "In the demo, no agent works by itself.";
/// Long enough to see that it starts.
const TIME: Duration = Duration::from_millis(800);

impl Engine {
    pub(super) async fn agent_of_demo(
        &self,
        account: Option<&JiraAccount>,
        request: AgentRequest,
        screen: (Size, Colors),
    ) -> Result<AgentAnswer, String> {
        match request {
            AgentRequest::Look(story) => {
                let offer = self.offer_of_demo(account, &story).await?;
                Ok(AgentAnswer::Offer(Box::new(offer)))
            }
            AgentRequest::Start(start) => self.play(account, *start, screen).await,
        }
    }

    async fn offer_of_demo(
        &self,
        account: Option<&JiraAccount>,
        key: &StoryKey,
    ) -> Result<AgentOffer, String> {
        let story = self.story_on_board(account, key)?;
        let branch = branch_name(DEFAULT_BRANCH, key, &story.title, &story.kind);
        let branch = branch.map_err(|error| error.to_string());
        let claude = AgentKind {
            id: Program::Claude.command().into(),
            name: Program::Claude.name().into(),
            model: None,
            why_not: None,
            by_itself: Err(ONLY_LIVE.into()),
        };
        let repo = |name: String| AgentRepo {
            name,
            branch: branch.clone(),
            agents: vec![claude.clone()],
            has_tests: false,
        };
        let names: Vec<_> = {
            let snapshot = self.updates().borrow();
            snapshot.repos.iter().map(|repo| repo.id.clone()).collect()
        };
        let repos = names.into_iter().map(repo).collect();
        let Offer { shown, .. } = self.offer_in(account, key, repos, None).await?;
        Ok(shown)
    }

    async fn play(
        &self,
        account: Option<&JiraAccount>,
        start: AgentStart,
        screen: (Size, Colors),
    ) -> Result<AgentAnswer, String> {
        let shown = self.offer_of_demo(account, &start.story).await?;
        if !shown.is_as_seen(&start) {
            return Ok(AgentAnswer::Changed(Box::new(shown)));
        }
        let play = self.ports().agents.play(&start.instructions);
        let launch = play.ok_or(NO_AGENTS)?;
        sleep(TIME).await;
        let program = Runs::Agent {
            agent: start.agent,
            story: start.story,
            repo: start.repo,
        };
        let new = NewSession {
            colors: screen.1,
            ..NewSession::new(program, launch, screen.0)
        };
        let session = self.start_session(new).await?;
        Ok(AgentAnswer::Started(session))
    }
}
