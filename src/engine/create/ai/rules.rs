//! What the user's settings say about AI, read anew for each request.

use crate::ai::Program;
use crate::config::{AiStories, Config};
use crate::engine::create::desk::{Desk, on_disk};

pub(super) struct Rules {
    /// The first choice first, with its model.
    pub programs: Vec<(Program, Option<String>)>,
    pub variables: Vec<String>,
    /// Whether a finished story goes to Jira without a question.
    pub creates: bool,
}

impl Rules {
    fn of(config: &Config, project: &str) -> Self {
        let usual = Program::ALL.map(Program::command);
        let allowed = config.ai.allowed(project, &usual).into_iter();
        let programs = allowed.filter_map(|entry| {
            let mut known = Program::ALL.into_iter();
            let program = known.find(|program| program.command() == entry.name)?;
            Some((program, entry.model))
        });
        Self {
            programs: programs.collect(),
            variables: config.ai.variables.clone(),
            creates: config.ai.stories(project) == AiStories::Create,
        }
    }
}

impl Desk {
    /// With a mistake in the settings, nobody knows who may read a story.
    pub(super) async fn rules(&self, project: &str) -> Result<Rules, String> {
        let (settings, project) = (self.settings.clone(), project.to_string());
        on_disk(move || {
            let config = settings.as_deref().map_or_else(
                || Ok(Config::default()),
                |file| Config::load(file).map_err(|problems| first(&problems)),
            )?;
            Ok(Rules::of(&config, &project))
        })
        .await?
    }
}

fn first(problems: &[crate::config::ConfigProblem]) -> String {
    let first = problems.first().map(ToString::to_string);
    format!(
        "Your settings have a mistake, so nothing was sent to an AI: {}",
        first.unwrap_or_default()
    )
}
