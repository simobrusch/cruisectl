//! Starts an agent for a story, after the user has seen all that it is told.

use uuid::Uuid;

use super::offer::{agent_now, program};
use super::{Claim, Live};
use crate::agent::live::{Brief, LiveJob, LiveLogin, NotOpened};
use crate::ai::Choice;
use crate::domain::work::{Conversation, WorkId, WorkPlace};
use crate::domain::{AgentAnswer, AgentKind, AgentStart, JiraAccount};
use crate::engine::Engine;
use crate::engine::hosting::Host;
use crate::engine::hosting::folders::Opening;
use crate::engine::sessions::NewSession;
use crate::store::Program as Runs;
use crate::terminal::{Colors, Size};

const OTHER_SETTINGS: &str =
    "Your settings changed, so no agent has started. Look at the story again first.";

/// An agent that runs, and what the engine needs to look after it.
pub(super) struct Started {
    pub session: Uuid,
    pub work: WorkPlace,
    pub opening: Opening,
    pub login: Box<dyn LiveLogin>,
    /// Is held as long as anybody works in the folder.
    pub claim: Claim,
}

impl Engine {
    pub(super) async fn start_live(
        &self,
        host: &Host,
        live: &Live,
        account: Option<&JiraAccount>,
        start: AgentStart,
        screen: (Size, Colors),
    ) -> Result<AgentAnswer, String> {
        // The engine waits for it when it stops.
        let token = live.tasks.token();
        let offer = self.offer(host, live, account, &start.story).await?;
        let shown = offer.shown;
        let repo = shown.repo(&start.repo);
        let agent = repo.and_then(|repo| repo.agent(&start.agent)).cloned();
        if let Some(why) = agent.as_ref().and_then(|agent| agent.why_not.clone()) {
            return Err(why);
        }
        let known = agent.zip(program(&start.agent));
        let Some((agent, program)) = known.filter(|_| shown.is_as_seen(&start)) else {
            return Ok(AgentAnswer::Changed(Box::new(shown)));
        };
        let claim = live.taken.claim(&start.repo, &start.branch);
        let claim = claim.filter(|_| !host.has_work_on(&start.repo, &start.branch));
        let claim = claim.ok_or_else(|| {
            format!(
                "Another agent still works on the branch {}, or its work is being put away. Look \
                 at :agents, or try again in a moment.",
                start.branch
            )
        })?;
        let conversation = Conversation {
            id: Uuid::new_v4(),
            is_started: false,
        };
        let work = WorkPlace {
            id: WorkId(conversation.id),
            story: start.story,
            repo: start.repo,
            branch: start.branch,
        };
        let job = LiveJob {
            choice: Choice {
                program,
                model: start.model,
                allowed: vec![program],
                services: Vec::new(),
                variables: Vec::new(),
            },
            conversation,
            brief: Some(Brief::new(start.instructions, &offer.story)),
        };
        // Before anything is made for it.
        if let Some(brief) = &job.brief {
            brief.text().map_err(|why| why.to_string())?;
        }
        let opening = live.folders.open(&work).await;
        let opening = opening.map_err(|failure| format!("{}.", failure.why))?;
        let runs = Runs::Agent {
            agent: program.command().into(),
            story: work.story.clone(),
            repo: work.repo.clone(),
        };
        let started = async {
            let opened = live.agents.open(&opening.place, job).await?;
            let new = NewSession {
                colors: screen.1,
                conversation: Some(conversation.id.to_string()),
                ..NewSession::new(runs, opened.launch, screen.0)
            };
            // All this took a while.
            let started = match self.still_wants(host, account, &work.repo, &agent).await {
                Ok(()) => self.start_session(new).await,
                Err(why) => Err(why),
            };
            match started {
                Ok(session) => Ok((session, opened.login)),
                // It may run all the same, and could still renew its login. The next
                // engine takes that back.
                Err(why) if self.terminals().given_up().is_cancelled() => {
                    Err(NotOpened::Failed(why))
                }
                Err(why) => {
                    let about = opened.login.finish().await;
                    Err(NotOpened::Failed(with(why, about)))
                }
            }
        };
        let (session, login) = match started.await {
            Ok(started) => started,
            Err(why) => {
                live.folders.leave(&opening.place).await;
                return Ok(not_started(why, opening.notes));
            }
        };
        let started = Started {
            session,
            work,
            opening,
            login,
            claim,
        };
        self.look_after(live, started);
        drop(token);
        Ok(AgentAnswer::Started(session))
    }

    /// Whether the user still wants this agent to see the code of the repo.
    async fn still_wants(
        &self,
        host: &Host,
        account: Option<&JiraAccount>,
        repo: &str,
        agent: &AgentKind,
    ) -> Result<(), String> {
        let (config, _) = host.settings.read(false).await?;
        if agent_now(&config, repo, &agent.id).as_ref() != Some(agent) {
            return Err(OTHER_SETTINGS.into());
        }
        self.check_account(account)
    }
}

fn with(first: String, more: impl IntoIterator<Item = String>) -> String {
    let all: Vec<_> = std::iter::once(first).chain(more).collect();
    all.join(" ")
}

/// Its folder stays, and the next start finds nothing new about it. So `notes` are said now.
fn not_started(why: NotOpened, notes: Vec<String>) -> AgentAnswer {
    match why {
        NotOpened::NeedsLogin { why, command } => AgentAnswer::NeedsLogin {
            why,
            command,
            notes,
        },
        NotOpened::Failed(why) => AgentAnswer::Failed(with(why, notes)),
    }
}

impl Host {
    /// Whether an agent that works by itself has this branch.
    fn has_work_on(&self, repo: &str, branch: &str) -> bool {
        let works = self.works.states();
        let mut works = works.iter().map(|state| &state.saved.work);
        works.any(|work| {
            !work.phase.is_over() && work.repo.eq_ignore_ascii_case(repo) && work.branch == branch
        })
    }
}
