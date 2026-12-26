//! The story of a work and what its agent may use, both as they are now.

use std::time::Duration;

use async_trait::async_trait;
use tokio::time::sleep;

use super::ReadSettings;
use super::folders::repo_in;
use super::requests::{agent_of, model_of, program_of};
use super::reviewer::reviewer_of;
use super::settings::Reader;
use crate::ai::Choice;
use crate::clean::clean;
use crate::domain::StoryDetails;
use crate::domain::work::Step;
use crate::engine::Engine;
use crate::engine::core::WeakEngine;
use crate::engine::details::NoStory;
use crate::engine::works::{Failure, Means, Sources};
use crate::store::SavedWork;

/// Between two tries to read a story, each twice as long as the one before. That gives
/// Jira about five minutes, so that a short outage costs no try of the step.
const FIRST_PAUSE: Duration = Duration::from_secs(5);
const PAUSES: u32 = 6;

pub(in crate::engine) struct Now {
    engine: WeakEngine,
    settings: Reader,
}

impl Now {
    pub fn new(engine: &Engine, settings: ReadSettings) -> Self {
        Self {
            engine: engine.weak(),
            settings: Reader::new(settings),
        }
    }

    async fn ask(&self, saved: &SavedWork) -> Result<Result<Box<StoryDetails>, NoStory>, Failure> {
        // Only for this call, so that a wait keeps no engine alive.
        let engine = self.engine.upgrade().ok_or_else(|| Failure {
            why: "cruisectl is stopping".into(),
            again: true,
        })?;
        let account = saved.beside.account.as_ref();
        Ok(engine.story_of(saved.work.story.clone(), account).await)
    }
}

#[async_trait]
impl Sources for Now {
    async fn story(&self, saved: &SavedWork) -> Result<Box<StoryDetails>, Failure> {
        let key = &saved.work.story;
        let mut pauses = (0..PAUSES).map(|time| FIRST_PAUSE * 2_u32.pow(time));
        loop {
            let unread = match self.ask(saved).await? {
                Ok(story) => return Ok(story),
                Err(NoStory::Unread(unread)) => unread,
                Err(NoStory::Elsewhere(now)) => {
                    let why = match &saved.beside.account {
                        Some(account) => format!(
                            "{key} is a story on {site}, but you are logged in to {}. Log in to \
                             {site} again, then go on",
                            now.site,
                            site = account.site
                        ),
                        None => {
                            format!("Nobody knows on which Jira site {key} is. Drop this work")
                        }
                    };
                    return Err(question(&why));
                }
            };
            let pause = pauses.next().filter(|_| !unread.is_final);
            let Some(pause) = pause else {
                return Err(Failure {
                    again: !unread.is_final,
                    ..question(&format!(
                        "The story can't be read from Jira: {}",
                        unread.why
                    ))
                });
            };
            sleep(pause).await;
        }
    }

    async fn means(&self, saved: &SavedWork, step: Step) -> Result<Means, Failure> {
        let read = self.settings.read(true).await;
        let (config, settings) = read.map_err(|why| Failure {
            again: true,
            ..question(&why)
        })?;
        let name = &saved.work.repo;
        let repo = repo_in(&config, name)?;
        let Some(agent) = &saved.beside.agent else {
            return Err(question(
                "Nobody knows which agent has this work. Drop it, and hand the story over again",
            ));
        };
        let agent = match step {
            Step::Review => reviewer_of(&config, repo, agent),
            _ => agent_of(&config, repo, Some(agent)),
        };
        let agent = agent.map_err(|why| question(&why))?;
        let program = program_of(&agent).map_err(|why| question(&why))?;
        let model = model_of(&config, repo, &agent).map_err(|why| question(&why))?;
        Ok(Means {
            choice: Choice {
                program,
                model,
                allowed: vec![program],
                services: Vec::new(),
                variables: Vec::new(),
            },
            rules: settings.rules_of(name),
            turns: config.of_loop.turns,
            test: repo.test.clone(),
        })
    }
}

/// Nothing goes on before the user has done something.
fn question(why: &str) -> Failure {
    Failure {
        why: clean(why).trim_end_matches('.').into(),
        again: false,
    }
}
