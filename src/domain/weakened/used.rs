//! The files that control the checks in the base branch, and what they use.

use std::collections::{BTreeSet, HashSet};

use super::Text;
use super::controls::{controls_checks, has_commands, is_like_settings, is_manifest};
use super::named::{Named, TOO_MANY};
use super::question::MAX_BYTES;
use super::reading::file_name;
use super::tree::{Format, Node, has, read};

const MAX_FILES: usize = 5000;
/// Larger texts aren't read, and those of more than [`MAX_BYTES`] only as they are,
/// not by their parts.
const MAX_TEXT: usize = 1 << 20;
const MAX_ALL_BYTES: usize = 1 << 24;
const NOT_READABLE: &str = "A file with commands of the checks is no text or too large to read, \
    so every changed file counts.";

/// Parts of `package.json` that name the program itself, and not what checks it.
const OF_PACKAGE: &str = "bin browser exports files imports main module name types typings \
    typesVersions";
/// Files with one part for commands. The others are like settings.
const WITH_ONE_PART: &str = "composer.json deno.json deno.jsonc";
/// Python tools that run commands from `pyproject.toml`.
const RUNNERS: &str = "hatch invoke pdm poe pixi rye taskipy tox";

/// What the checks of the base branch use. It comes from [`WantedTexts`], so nobody
/// can take a base that wasn't read for one that uses nothing.
pub struct UsedByChecks {
    /// Folders with a manifest. `""` is the root.
    projects: HashSet<String>,
    named: Named,
}

/// The texts of the base branch that say what the checks use. Give each path that is
/// [`Self::wanted`] to [`Self::read`], and then take what is [`Self::done`].
///
/// All of it comes from the base branch. Taken from the branch of the change, an
/// agent could hide a script by no longer naming it.
pub struct WantedTexts {
    used: UsedByChecks,
    /// Not given yet.
    missing: BTreeSet<String>,
    size: usize,
}

/// How many texts of the base branch nobody could read. The changed files can't be
/// judged then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} files of the base branch that control the checks were not read")]
pub struct NotRead(pub usize);

impl WantedTexts {
    /// `paths` are all files of the base branch, and `command` is what the user
    /// set for the tests.
    pub fn new(paths: Vec<String>, command: &str) -> Self {
        let folder = |path: &String| match path.rsplit_once('/') {
            Some((folder, _)) => folder.to_string(),
            None => String::new(),
        };
        let manifests = paths.iter().filter(|path| is_manifest(path));
        let mut used = UsedByChecks {
            projects: manifests.map(folder).chain([String::new()]).collect(),
            named: Named::default(),
        };
        used.named.add("", command, true);
        let wanted = paths.into_iter().filter(|path| used.controls(path));
        let mut missing: BTreeSet<_> = wanted.collect();
        if missing.len() > MAX_FILES {
            used.named.give_up(TOO_MANY);
            missing.clear();
        }
        Self {
            used,
            missing,
            size: 0,
        }
    }

    /// The paths of the texts that are still needed.
    pub fn wanted(&self) -> Vec<String> {
        self.missing.iter().cloned().collect()
    }

    /// Takes the text of a file that was wanted. For a link, take the text of the file
    /// that it leads to.
    pub fn read(&mut self, path: &str, text: &Text) {
        let named = &mut self.used.named;
        if !self.missing.remove(path) || named.cut().is_some() {
            return;
        }
        let has_commands = has_commands(path);
        let text = match text {
            Text::Whole(text) if text.len() <= MAX_TEXT => text,
            // A shell runs a script in any character set, and it could name any file.
            Text::Whole(_) | Text::TooLarge(_) | Text::NotText(_) => {
                if has_commands {
                    named.give_up(NOT_READABLE);
                }
                return;
            }
        };
        self.size += text.len();
        if self.size > MAX_ALL_BYTES {
            named.give_up(TOO_MANY);
            return;
        }
        if has(WITH_ONE_PART, file_name(path)) {
            named.add(path, text, false);
        }
        let parts = (text.len() <= MAX_BYTES).then(|| parts(path, text));
        match parts.flatten() {
            Some(parts) => parts
                .iter()
                .for_each(|part| named.add(path, part, has_commands)),
            None => named.add(path, text, has_commands),
        }
    }

    /// An error if a text that was wanted was never given.
    pub fn done(self) -> Result<UsedByChecks, NotRead> {
        match self.missing.len() {
            _ if self.used.cut().is_some() => Ok(self.used),
            0 => Ok(self.used),
            missing => Err(NotRead(missing)),
        }
    }
}

impl UsedByChecks {
    pub(super) fn controls(&self, path: &str) -> bool {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        controls_checks(path)
            || self.projects.contains(folder) && is_like_settings(path)
            || self.named.has(path)
    }

    /// Why any file could control the checks, if there was too much to read.
    pub(super) fn cut(&self) -> Option<&'static str> {
        self.named.cut()
    }

    pub(super) fn patterns(&self) -> usize {
        self.named.patterns()
    }
}

/// The texts in those parts of a file that can name what the checks use. `None`
/// if that is the whole file.
fn parts(path: &str, text: &str) -> Option<Vec<String>> {
    let format = match file_name(path) {
        "composer.json" | "deno.json" | "deno.jsonc" | "package.json" => Format::Json,
        "pyproject.toml" => return Some(tasks(text)),
        _ if path.contains(".github/workflows/") => Format::Yaml,
        _ => return None,
    };
    let Some(Node::Map(entries)) = read(text, format) else {
        return None;
    };
    let is_used = |key: &str| match file_name(path) {
        "composer.json" => key == "scripts",
        "deno.json" | "deno.jsonc" => key == "tasks",
        "package.json" => !has(OF_PACKAGE, key),
        _ => key != "on",
    };
    let used = entries.iter().filter(|(key, _)| is_used(key));
    Some(texts(
        used.map(|(key, node)| (key.as_str(), node)).collect(),
    ))
}

/// The commands in the settings of Python tools that run some.
fn tasks(text: &str) -> Vec<String> {
    let find = |node: Node, name: &str| match node {
        Node::Map(entries) => entries.into_iter().find(|(key, _)| key == name),
        _ => None,
    };
    let tool = read(text, Format::Toml).and_then(|node| find(node, "tool"));
    let Some((_, Node::Map(tools))) = tool else {
        return Vec::new();
    };
    let tools = tools.iter().filter(|(name, _)| has(RUNNERS, name));
    texts(tools.map(|(name, node)| (name.as_str(), node)).collect())
}

/// Each text with its key, as `uses` says that it is a folder.
fn texts<'n>(mut nodes: Vec<(&'n str, &'n Node)>) -> Vec<String> {
    let mut texts = Vec::new();
    while let Some((key, node)) = nodes.pop() {
        match node {
            Node::Text(text) | Node::Plain(text) => texts.push(format!("{key}: {text}")),
            Node::List(list) => nodes.extend(list.iter().map(|node| (key, node))),
            Node::Map(entries) => {
                nodes.extend(entries.iter().map(|(key, node)| (key.as_str(), node)));
            }
        }
    }
    texts
}
