//! The closed list of what is certainly harmless in a file that controls the
//! checks:
//!
//! - comments and empty lines, or another way to write the same values,
//! - the same keys in another order,
//! - a known limit that rises,
//! - a pinned version that rises,
//! - in manifests, a new dependency or one with a newer version, and what only
//!   describes the package, such as its authors.

use std::collections::{HashMap, HashSet};

use super::code_lines::{Code, code, orders};
use super::dependencies;
use super::numbers::Numbers;
use super::reading::{extension, file_name};
use super::tree::{Format, Node, has, read};

const NOTHING: &[(String, Node)] = &[];

const MEASURES: &str = "branches functions lines statements";
/// Parts of a manifest that only describe the package.
const ABOUT: &str = "author authors bugs categories classifiers contributors description \
    documentation funding homepage keywords license maintainers readme repository urls version";
/// How many limits that fall are said.
const MAX_FALLS: usize = 5;

pub(super) struct Verdict {
    pub is_harmless: bool,
    /// A sentence for each known limit that is lower now.
    pub falls: Vec<String>,
}

/// Compares two texts of the same file.
pub(super) fn judge(path: &str, was: &str, now: &str) -> Verdict {
    let name = file_name(path).to_ascii_lowercase();
    let mut judge = Judge {
        name: &name,
        known: HashSet::new(),
        verdict: Verdict {
            is_harmless: was != now
                && !has_odd_line_end(was)
                && !has_odd_line_end(now)
                && orders(was) == orders(now),
            falls: Vec::new(),
        },
    };
    let format = match extension(&name) {
        "toml" => Some(Format::Toml),
        "yaml" | "yml" => Some(Format::Yaml),
        "json" | "jsonc" => Some(Format::Json),
        "ini" | "cfg" | "coveragerc" => Some(Format::Ini),
        _ => None,
    };
    match format.map(|format| [was, now].map(|text| read(text, format))) {
        Some([Some(was), Some(now)]) => {
            judge.learn(&mut Vec::new(), &was);
            judge.nodes(&mut Vec::new(), Some(&was), Some(&now));
        }
        Some(_) => judge.verdict.is_harmless = false,
        None => judge.lines(was, now),
    }
    judge.verdict
}

/// Some tools end a line, and so a comment, where others don't.
fn has_odd_line_end(text: &str) -> bool {
    let is_odd = |c| {
        matches!(
            c,
            '\r' | '\u{b}' | '\u{c}' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    text.replace("\r\n", "\n").contains(is_odd)
}

enum Part {
    /// It only describes the package.
    About,
    Dependencies,
    Other,
}

struct Judge<'a> {
    name: &'a str,
    /// The names of all dependencies that the file had.
    known: HashSet<String>,
    verdict: Verdict,
}

impl Judge<'_> {
    fn learn<'n>(&mut self, path: &mut Vec<&'n str>, node: &'n Node) {
        match (self.part(path), node) {
            (Part::Dependencies, _) => self.known.extend(dependencies::names(node)),
            (Part::Other, Node::Map(entries)) => {
                for (key, node) in entries {
                    path.push(key);
                    self.learn(path, node);
                    path.pop();
                }
            }
            _ => {}
        }
    }

    fn nodes<'n>(&mut self, path: &mut Vec<&'n str>, was: Option<&'n Node>, now: Option<&'n Node>) {
        if was == now {
            return;
        }
        let is_plain = match self.part(path) {
            Part::About => true,
            Part::Dependencies => dependencies::are_fine(was, now, &self.known),
            Part::Other => match (was, now) {
                // A table that is new or gone is judged by its parts, if it has any.
                (Some(Node::Map(old)), None) if !old.is_empty() => {
                    return self.entries(path, old, NOTHING);
                }
                (None, Some(Node::Map(new))) if !new.is_empty() => {
                    return self.entries(path, NOTHING, new);
                }
                (Some(Node::Map(old)), Some(Node::Map(new))) if may_reorder(path, old, new) => {
                    return self.entries(path, old, new);
                }
                (Some(Node::List(old)), Some(Node::List(new))) if old.len() == new.len() => {
                    path.push("");
                    for (old, new) in old.iter().zip(new) {
                        self.nodes(path, Some(old), Some(new));
                    }
                    path.pop();
                    return;
                }
                _ => self.rises(path, was, now),
            },
        };
        self.verdict.is_harmless &= is_plain;
    }

    fn entries<'n>(
        &mut self,
        path: &mut Vec<&'n str>,
        old: &'n [(String, Node)],
        new: &'n [(String, Node)],
    ) {
        let mut rest: HashMap<&str, &Node> =
            new.iter().map(|(key, node)| (key.as_str(), node)).collect();
        for (key, node) in old {
            path.push(key);
            self.nodes(path, Some(node), rest.remove(key.as_str()));
            path.pop();
        }
        for (key, node) in new {
            if rest.contains_key(key.as_str()) {
                path.push(key);
                self.nodes(path, None, Some(node));
                path.pop();
            }
        }
    }

    fn part(&self, path: &[&str]) -> Part {
        let part = match (self.name, path) {
            ("package.json", _) => path,
            ("cargo.toml", _) => match path {
                ["workspace", "package", part @ ..]
                | ["target", _, part @ ..]
                | ["package" | "workspace", part @ ..] => part,
                _ => path,
            },
            ("pyproject.toml", _) => match path {
                ["project", "optional-dependencies", _] | ["dependency-groups", _] => {
                    return Part::Dependencies;
                }
                ["tool", "poetry", "group", _, part @ ..]
                | ["project", part @ ..]
                | ["tool", "poetry", part @ ..] => part,
                _ => return Part::Other,
            },
            ("setup.cfg", ["metadata", part @ ..]) => part,
            _ => return Part::Other,
        };
        match part {
            [part] if has(dependencies::PARTS, part) => Part::Dependencies,
            [part, ..] if has(ABOUT, part) => Part::About,
            _ => Part::Other,
        }
    }

    /// Whether only a known number differs, and got better.
    fn rises(&mut self, path: &[&str], was: Option<&Node>, now: Option<&Node>) -> bool {
        let last = path.last().copied().unwrap_or_default();
        let Some((Node::Text(old), Node::Text(new)) | (Node::Plain(old), Node::Plain(new))) =
            was.zip(now)
        else {
            return false;
        };
        let is_codecov = self.name.trim_start_matches('.').starts_with("codecov.");
        let is_share = last == "fail_under"
            || has(MEASURES, last) && path.contains(&"coverageThreshold")
            || last == "target" && is_codecov && path.contains(&"status");
        let Some(numbers) = Numbers::between(old, new) else {
            return false;
        };
        let is_whole = numbers.before.is_empty() && matches!(numbers.after, "" | "%");
        match last {
            _ if is_share && is_whole => self.limit(&numbers),
            "uses" => {
                // Without a `v` or a dot it could be the hash of a commit.
                let is_version = numbers.before.ends_with("@v")
                    || numbers.before.ends_with('@') && numbers.old.contains('.');
                is_version && numbers.after.is_empty() && numbers.is_newer()
            }
            "rev" if path.first() == Some(&"repos") => {
                matches!(numbers.before, "" | "v") && numbers.after.is_empty() && numbers.is_newer()
            }
            _ => numbers.is_limit() && self.limit(&numbers),
        }
    }

    fn limit(&mut self, numbers: &Numbers) -> bool {
        let share = |text: &str| text.parse().ok().filter(|share: &f64| *share <= 100.0);
        let (Some(was), Some(now)) = (share(numbers.old), share(numbers.new)) else {
            return false;
        };
        if now < was && self.verdict.falls.len() < MAX_FALLS {
            let words = format!("A limit falls from {} to {}.", numbers.old, numbers.new);
            self.verdict.falls.push(words);
        }
        now > was
    }

    fn lines(&mut self, was: &str, now: &str) {
        let (Some(was), Some(now)) = (code(self.name, was), code(self.name, now)) else {
            self.verdict.is_harmless = false;
            return;
        };
        let (
            Code {
                lines: was,
                packages: old,
            },
            Code {
                lines: now,
                packages: new,
            },
        ) = (was, now);
        self.known.extend(dependencies::names(&old));
        self.verdict.is_harmless &=
            was.len() == now.len() && dependencies::are_fine(Some(&old), Some(&new), &self.known);
        if was.len() != now.len() {
            return;
        }
        for (old, new) in was.iter().zip(&now).filter(|(old, new)| old != new) {
            let is_harmless = Numbers::between(old, new).is_some_and(|numbers| {
                // Also a property such as `<junit.version>`.
                let is_version = self.name == "pom.xml" && numbers.before.ends_with("version>");
                is_version && numbers.is_newer() || numbers.is_limit() && self.limit(&numbers)
            });
            self.verdict.is_harmless &= is_harmless;
        }
    }
}

/// The order of keys means nothing, unless one of them is a pattern: then the
/// first or the last that fits can win. In `exports` of `package.json` it is the
/// first condition.
fn may_reorder(path: &[&str], old: &[(String, Node)], new: &[(String, Node)]) -> bool {
    let is_name = |c: char| c.is_alphanumeric() || " .-_@/:".contains(c);
    let is_plain = |(key, _): &(String, Node)| key.chars().all(is_name);
    let is_same = |((one, _), (other, _)): (&(String, Node), &(String, Node))| one == other;
    let has_conditions = path.first().is_some_and(|key| has("exports imports", key));
    !has_conditions && old.iter().chain(new).all(is_plain)
        || old.len() == new.len() && old.iter().zip(new).all(is_same)
}
