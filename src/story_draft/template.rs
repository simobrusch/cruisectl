//! The text that a new story starts with.

use super::file::{TemplateFile, TemplateProblem, tidy};
use super::head::split;
use super::hints::{TextProblem, plain};
use super::sections::{Section, sections};
use crate::domain::StoryKey;

/// Safe to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Template {
    /// What every title starts with. May be empty.
    pub title_prefix: String,
    pub labels: Vec<String>,
    pub epic: Option<StoryKey>,
    pub sections: Vec<Section>,
    /// Markdown with hints.
    pub text: String,
}

/// Where a template can come from besides the included ones.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sources<'a> {
    pub file: Option<&'a TemplateFile>,
    /// Jira's default description of the work type, as Markdown.
    pub jira: Option<&'a str>,
}

impl Template {
    pub fn with_prefix(&self, title: &str) -> String {
        let prefix = &self.title_prefix;
        if title.starts_with(prefix.trim()) {
            return title.into();
        }
        format!("{prefix}{title}")
    }

    /// The template for a work type: the file, else Jira's text, else the
    /// included one. The problems with the file are returned beside it; if they have
    /// a line, the file is used all the same. Blocks while it reads the file.
    pub fn load(kind: &str, sources: &Sources) -> (Self, Vec<TemplateProblem>) {
        let Some(file) = sources.file else {
            return (Self::without_file(kind, sources.jira), Vec::new());
        };
        let path = file.full_path();
        match file.read() {
            Ok(text) => {
                let (template, mistakes) = Self::from_file(&text);
                let problems = mistakes.into_iter().map(|mistake| TemplateProblem {
                    path: path.clone(),
                    line: Some(mistake.line),
                    reason: mistake.message,
                    serious: mistake.serious,
                });
                (template, problems.collect())
            }
            Err(error) => {
                let problem = TemplateProblem {
                    path,
                    line: None,
                    reason: error.to_string(),
                    serious: false,
                };
                (Self::without_file(kind, sources.jira), vec![problem])
            }
        }
    }

    fn without_file(kind: &str, jira: Option<&str>) -> Self {
        let jira = jira.map(tidy).filter(|text| !text.trim().is_empty());
        Self::from_text(jira.as_deref().unwrap_or_else(|| included(kind)))
    }

    fn from_text(text: &str) -> Self {
        Self {
            sections: sections(text),
            text: text.to_string(),
            ..Self::default()
        }
    }

    fn from_file(text: &str) -> (Self, Vec<TextProblem>) {
        let head = split(text);
        let in_text = plain(head.text).problems.into_iter();
        let in_text = in_text.map(|problem| TextProblem {
            line: head.first_line - 1 + problem.line,
            ..problem
        });
        let mistakes = head.mistakes.iter().cloned().chain(in_text).collect();
        let template = Self {
            title_prefix: plain(&head.title).text,
            labels: head.labels,
            epic: head.epic,
            ..Self::from_text(head.text)
        };
        (template, mistakes)
    }
}

/// The names of work types differ between teams, so single words decide.
fn included(kind: &str) -> &'static str {
    let kind = kind.to_lowercase();
    let has = |words: &[&str]| {
        let mut parts = kind.split(|c: char| !c.is_alphanumeric());
        parts.any(|part| words.contains(&part))
    };
    if has(&["bug", "defect", "incident"]) {
        include_str!("included/bug.md")
    } else if has(&["story", "feature"]) {
        include_str!("included/story.md")
    } else {
        include_str!("included/task.md")
    }
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod tests;
