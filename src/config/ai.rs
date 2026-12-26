//! Which AI programs may read stories, and what happens to what they write.

use super::AgentEntry;

/// The settings about AI. Text of a story goes to no other program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AiConfig {
    /// Those of the user in their order, the first one is asked. `None` for all
    /// that cruisectl knows.
    pub programs: Option<Vec<AgentEntry>>,
    /// Names of variables that they get, for a login with a key.
    pub variables: Vec<String>,
    /// What the entries of the repos say, also of those whose folder is missing.
    pub projects: Vec<AiProject>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiProject {
    pub jira_projects: Vec<String>,
    /// The agents that may see the code. If there are any, no other one gets a
    /// story.
    pub agents: Vec<AgentEntry>,
    pub stories: Option<AiStories>,
}

/// What `:ai` does with a finished story.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AiStories {
    #[default]
    Create,
    Draft,
}

impl AiConfig {
    /// The programs that may read stories of this project, the first choice
    /// first, with the model of each. `usual` are those that cruisectl knows.
    pub fn allowed(&self, project: &str, usual: &[&str]) -> Vec<AgentEntry> {
        let all = || {
            let entry = |name: &&str| AgentEntry {
                name: (*name).to_string(),
                model: None,
            };
            usual.iter().map(entry).collect()
        };
        let programs = self.programs.clone().unwrap_or_else(all);
        let lists = self.about(project).map(|entry| &entry.agents);
        let lists: Vec<_> = lists.filter(|agents| !agents.is_empty()).collect();
        let is_allowed = |program: &AgentEntry| {
            let mut lists = lists.iter();
            lists.all(|agents| agents.iter().any(|agent| agent.allows(program)))
        };
        programs.into_iter().filter(is_allowed).collect()
    }

    /// If two repos say different things, the careful one counts.
    pub fn stories(&self, project: &str) -> AiStories {
        let mut said = self.about(project).filter_map(|entry| entry.stories);
        let is_draft = said.any(|stories| stories == AiStories::Draft);
        if is_draft {
            AiStories::Draft
        } else {
            AiStories::Create
        }
    }

    fn about<'a>(&'a self, project: &'a str) -> impl Iterator<Item = &'a AiProject> {
        self.projects.iter().filter(move |entry| {
            let mut keys = entry.jira_projects.iter();
            keys.any(|key| key.eq_ignore_ascii_case(project))
        })
    }
}

impl AgentEntry {
    /// Whether this agent, perhaps with a pattern such as `ollama/*` for its models,
    /// stands for this program and its model.
    pub fn allows(&self, program: &Self) -> bool {
        let is_model = |pattern: &String| {
            program.model.as_ref().is_some_and(|model| {
                let start = pattern.strip_suffix('*');
                start.map_or(model == pattern, |start| model.starts_with(start))
            })
        };
        self.name == program.name && self.model.as_ref().is_none_or(is_model)
    }
}
