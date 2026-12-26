//! Turns the text of a settings file into [`Config`], collecting every mistake.

mod ai;
mod github;
mod network;
mod repo;
mod templates;
pub(super) mod tools;
mod work_loop;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toml::Spanned;
use toml::de::{DeTable, DeValue};

use super::{AiProject, Config, ConfigProblem, JiraConfig, MissingRepo, cloud_site, is_email};

const JIRA_LOGIN: &str = "cruisectl login jira";
const GITHUB_LOGIN: &str = "cruisectl login github";
const SITE_MESSAGE: &str = "Write the address of your site in Jira Cloud, like \
    example.atlassian.net. It's what your browser shows after https:// when Jira is open.";

const EMAIL_MESSAGE: &str = "Write the email of your Jira account, like alex@example.com.";
const BOARD_MESSAGE: &str = "\"board\" must be the number of a board, like 42. To pick one from \
    a list, remove this line and run: cruisectl setup";

type Value<'a> = Spanned<DeValue<'a>>;

struct Checker<'a> {
    text: &'a str,
    home: Option<&'a Path>,
    problems: Vec<ConfigProblem>,
    warnings: Vec<String>,
    /// The repos seen so far and the line of each, to find one listed twice.
    seen: Vec<(PathBuf, usize)>,
    missing_repos: Vec<MissingRepo>,
    /// What each repo says about AI, also if its folder is missing.
    ai_projects: Vec<AiProject>,
}

pub(super) fn parse(text: &str, home: Option<&Path>) -> Result<Config, Vec<ConfigProblem>> {
    let mut checker = Checker {
        text,
        home,
        problems: Vec::new(),
        warnings: Vec::new(),
        seen: Vec::new(),
        missing_repos: Vec::new(),
        ai_projects: Vec::new(),
    };
    let document = match DeTable::parse(text) {
        Ok(document) => document,
        Err(error) => {
            // Only the message: the full error would quote the line, token and all.
            let start = error.span().map_or(0, |span| span.start);
            checker.report(
                start,
                format!("This is not valid TOML: {}.", error.message()),
            );
            return Err(checker.problems);
        }
    };
    checker.find_tokens(document.get_ref(), JIRA_LOGIN);
    let config = checker.config(document.get_ref());
    if checker.problems.is_empty() {
        return Ok(Config {
            warnings: checker.warnings,
            ..config
        });
    }
    checker.problems.sort_by_key(|problem| problem.line);
    Err(checker.problems)
}

fn is_token(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key.ends_with("token") || key.ends_with("password")
}

fn suggestion<'k>(word: &str, known: &[&'k str]) -> Option<&'k str> {
    let scored = known.iter().map(|k| (strsim::jaro_winkler(word, k), *k));
    let best = scored.max_by(|a, b| a.0.total_cmp(&b.0));
    best.filter(|(score, _)| *score >= 0.8).map(|(_, k)| k)
}

impl Checker<'_> {
    fn line_of(&self, at: usize) -> usize {
        let before = &self.text.as_bytes()[..at.min(self.text.len())];
        before.split(|byte| *byte == b'\n').count()
    }

    fn report(&mut self, at: usize, message: impl Into<String>) {
        self.problems.push(ConfigProblem {
            line: self.line_of(at),
            message: message.into(),
        });
    }

    /// `login` is the command that takes the token instead.
    fn find_tokens(&mut self, table: &DeTable<'_>, login: &str) {
        for (key, value) in table {
            if is_token(key.get_ref()) {
                let message = format!("Tokens don't belong in this file. Run: {login}");
                self.report(key.span().start, message);
            }
            let is_github = key.get_ref() == "github";
            self.find_tokens_in(value, if is_github { GITHUB_LOGIN } else { login });
        }
    }

    fn find_tokens_in(&mut self, value: &Value<'_>, login: &str) {
        match value.get_ref() {
            DeValue::Table(table) => self.find_tokens(table, login),
            DeValue::Array(items) => {
                for item in items {
                    self.find_tokens_in(item, login);
                }
            }
            _ => {}
        }
    }

    fn unknown_fields(&mut self, table: &DeTable<'_>, known: &[&str]) {
        for key in table.keys() {
            let name: &str = key.get_ref();
            // Tokens have their own message already.
            if known.contains(&name) || is_token(name) {
                continue;
            }
            let advice = match suggestion(name, known) {
                Some(meant) => format!("Did you mean \"{meant}\"?"),
                None => "Remove it.".to_string(),
            };
            let message = format!("\"{name}\" is not a setting. {advice}");
            self.report(key.span().start, message);
        }
    }

    fn config(&mut self, document: &DeTable<'_>) -> Config {
        self.unknown_fields(
            document,
            &[
                "jira",
                "github",
                "repos",
                "ai",
                "loop",
                "mouse",
                "leave_terminal",
                "keys",
            ],
        );
        let keys = document.get("keys");
        let repos = document
            .get("repos")
            .map_or_else(Vec::new, |value| self.repos(value));
        Config {
            jira: document.get("jira").and_then(|value| self.jira(value)),
            github: self.github(document),
            repos,
            missing_repos: std::mem::take(&mut self.missing_repos),
            // After the repos, which add to it.
            ai: self.ai(document),
            of_loop: self.of_loop(document),
            mouse: self.flag(document, "mouse", true),
            leave_terminal: self.as_written(document, "leave_terminal"),
            keys: keys.map_or_else(BTreeMap::new, |value| self.keys(value)),
            key_lines: keys.map_or_else(BTreeMap::new, |value| self.key_lines(value)),
            warnings: Vec::new(),
        }
    }

    fn jira(&mut self, value: &Value<'_>) -> Option<JiraConfig> {
        let DeValue::Table(table) = value.get_ref() else {
            self.report(value.span().start, "\"jira\" must be a table, like [jira].");
            return None;
        };
        self.unknown_fields(table, &["site", "email", "board"]);
        let at = value.span().start;
        let site = self.required(table, "site", at);
        let site = site.map(|(site, at)| {
            cloud_site(&site).unwrap_or_else(|| {
                self.report(at, SITE_MESSAGE);
                site
            })
        });
        let email = self.required(table, "email", at);
        if let Some((email, at)) = &email
            && !is_email(email)
        {
            self.report(*at, EMAIL_MESSAGE);
        }
        let board = self.board(table);
        Some(JiraConfig {
            site: site?,
            email: email?.0,
            board,
        })
    }

    fn board(&mut self, table: &DeTable<'_>) -> Option<u64> {
        let value = table.get("board")?;
        let number = value.get_ref().as_integer();
        let number = number.and_then(|x| u64::from_str_radix(x.as_str(), x.radix()).ok());
        let board = number.filter(|board| *board > 0);
        if board.is_none() {
            self.report(value.span().start, BOARD_MESSAGE);
        }
        board
    }

    fn keys(&mut self, value: &Value<'_>) -> BTreeMap<String, Vec<String>> {
        let DeValue::Table(table) = value.get_ref() else {
            self.report(value.span().start, "\"keys\" must be a table, like [keys].");
            return BTreeMap::new();
        };
        let mut keys = BTreeMap::new();
        for name in table.keys() {
            let name: &str = name.get_ref();
            let texts = self.texts(table, name);
            let texts = texts.into_iter().map(|(text, _)| text).collect();
            keys.insert(name.to_string(), texts);
        }
        keys
    }

    fn key_lines(&self, keys: &Value<'_>) -> BTreeMap<String, usize> {
        let DeValue::Table(table) = keys.get_ref() else {
            return BTreeMap::new();
        };
        let line = |name: &Spanned<_>| self.line_of(name.span().start);
        let names = table.keys();
        names
            .map(|name| (name.get_ref().to_string(), line(name)))
            .collect()
    }

    /// A text setting and where it is.
    fn text(&mut self, table: &DeTable<'_>, key: &str) -> Option<(String, usize)> {
        let value = table.get(key)?;
        let at = value.span().start;
        match value.get_ref().as_str() {
            Some(text) => Some((text.to_string(), at)),
            None => {
                self.report(at, format!("\"{key}\" must be text in quotes."));
                None
            }
        }
    }

    /// Any value, so that a wrong one can be explained instead of keeping the
    /// program from starting.
    fn as_written(&self, table: &DeTable<'_>, key: &str) -> Option<String> {
        let value = table.get(key)?;
        let text = value.get_ref().as_str();
        Some(text.or(self.text.get(value.span()))?.to_string())
    }

    fn required(&mut self, table: &DeTable<'_>, key: &str, at: usize) -> Option<(String, usize)> {
        if table.get(key).is_none() {
            self.report(at, format!("\"{key}\" is missing. Add it."));
        }
        self.text(table, key)
    }

    /// A list of texts, each with where it is. A missing list is empty.
    fn texts(&mut self, table: &DeTable<'_>, key: &str) -> Vec<(String, usize)> {
        let Some(value) = table.get(key) else {
            return Vec::new();
        };
        let message = format!("\"{key}\" must be a list of texts, like [\"a\", \"b\"].");
        let DeValue::Array(items) = value.get_ref() else {
            self.report(value.span().start, message);
            return Vec::new();
        };
        let mut texts = Vec::new();
        for item in items {
            match item.get_ref().as_str() {
                Some(text) => texts.push((text.to_string(), item.span().start)),
                None => self.report(item.span().start, message.clone()),
            }
        }
        texts
    }
}
