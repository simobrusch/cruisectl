//! The template of a repository for the text of a pull request.
//!
//! An agent only gives words for its headings. They are put below these headings here, and
//! all else stays as the repository has it. So nothing of the template can get lost, and no
//! agent can tick a box: that is for a person to do.

use std::fmt;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::part::without_marks;
use super::private::Private;
use super::quiet::{calls_nobody, quiet};
use super::said::{Said, said};
use crate::clean::{clean, clean_lines};

/// In characters. Together with our own part, all has to fit into what GitHub takes.
const MOST: usize = 20_000;
/// The same for all words of the agent, and for those below one heading.
const MOST_SAID: usize = 10_000;
const MOST_OF_ONE: usize = 4_000;
/// No words of an agent fit into less.
const LEAST: usize = 100;
/// Where GitHub looks, the best place first.
const FOLDERS: [&str; 3] = [".github/", "", "docs/"];
const NAME: &str = "pull_request_template";
const ENDINGS: [&str; 2] = [".md", ".txt"];

/// Where the template is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateAt<'a> {
    Path(&'a str),
    None,
    /// The repository has several, and only a person can choose.
    Several,
    /// The settings name one that isn't there.
    Lost,
}

/// Looks through all files of the default branch. `wanted` is the path in the settings.
pub fn find_template<'a>(paths: &[&'a str], wanted: Option<&str>) -> TemplateAt<'a> {
    if let Some(wanted) = wanted {
        let wanted = wanted.trim_start_matches("./");
        let found = paths.iter().find(|path| **path == wanted);
        return found.map_or(TemplateAt::Lost, |path| TemplateAt::Path(path));
    }
    let usual = FOLDERS.iter().find_map(|folder| {
        let of_folder = paths
            .iter()
            .filter(|path| folder_of(path).eq_ignore_ascii_case(folder));
        first_usual(&of_folder)
    });
    if let Some(path) = usual {
        return TemplateAt::Path(path);
    }
    let others = paths.iter().filter(|path| is_one_of_several(path));
    only_one(others)
}

/// The same for the names that GitHub gives for its templates, which don't always have the
/// folder.
pub fn choose_template<'a>(names: &[&'a str]) -> TemplateAt<'a> {
    first_usual(&names.iter()).map_or_else(|| only_one(names.iter()), |name| TemplateAt::Path(name))
}

/// The one that GitHub takes if nobody chooses. Of two, it doesn't tell which one that is,
/// so it is always the same here.
fn first_usual<'a, 'b>(paths: &(impl Iterator<Item = &'b &'a str> + Clone)) -> Option<&'b &'a str>
where
    'a: 'b,
{
    ENDINGS.iter().find_map(|ending| {
        let name = format!("{NAME}{ending}");
        let is_it = |path: &&&str| path[folder_of(path).len()..].eq_ignore_ascii_case(&name);
        paths.clone().filter(is_it).min()
    })
}

/// With the slash at its end.
fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |at| &path[..=at])
}

fn only_one<'a, 'b>(mut paths: impl Iterator<Item = &'b &'a str>) -> TemplateAt<'a>
where
    'a: 'b,
{
    match (paths.next(), paths.next()) {
        (None, _) => TemplateAt::None,
        (Some(path), None) => TemplateAt::Path(path),
        (Some(_), Some(_)) => TemplateAt::Several,
    }
}

/// Whether it is in a folder for templates.
fn is_one_of_several(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let name = FOLDERS.iter().find_map(|folder| {
        let rest = path.strip_prefix(folder)?;
        rest.strip_prefix(NAME)?.strip_prefix('/')
    });
    name.is_some_and(|name| {
        !name.contains('/') && ENDINGS.iter().any(|ending| name.ends_with(ending))
    })
}

#[derive(Clone, Copy)]
pub enum Template<'a> {
    None,
    Text(&'a str),
    Several,
    /// It is there, or may be there, but nobody could read it.
    Unread,
}

/// What an agent wrote below a heading.
#[derive(Clone)]
pub struct Section {
    pub heading: String,
    pub text: String,
}

/// The text above our own part.
#[derive(Clone, PartialEq, Eq)]
pub struct Filled {
    pub text: String,
    pub state: Filling,
}

/// Without the text, which has words of an agent.
impl fmt::Debug for Filled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = f.debug_struct("Filled");
        parts.field("state", &self.state).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filling {
    NoTemplate,
    Several,
    Unread,
    TooLong,
    /// The template as it is, without words of an agent.
    Empty {
        has_boxes: bool,
    },
    Filled {
        /// The headings without words.
        empty: Vec<String>,
        has_boxes: bool,
    },
}

/// The headings that an agent can write something below, in their order. Two can have the
/// same name. A template that is too long has none.
pub fn headings(template: &str) -> Vec<String> {
    let read = harmless(template).map(|text| Read::new(&text).headings);
    let headings = read.unwrap_or_default().into_iter();
    headings.map(|(name, _)| name).collect()
}

/// The template with the words of the agent. Of those for a heading that isn't there,
/// nothing is used.
pub fn fill(template: Template<'_>, sections: &[Section], private: &Private<'_>) -> Filled {
    let without = |state| Filled {
        text: String::new(),
        state,
    };
    let text = match template {
        Template::Text(text) => match harmless(text) {
            Some(text) => text,
            None => return without(Filling::TooLong),
        },
        Template::None => return without(Filling::NoTemplate),
        Template::Several => return without(Filling::Several),
        Template::Unread => return without(Filling::Unread),
    };
    if text.trim().is_empty() {
        return without(Filling::NoTemplate);
    }
    let Read {
        headings,
        has_boxes,
    } = Read::new(&text);
    let mut sections: Vec<Option<&Section>> = sections.iter().map(Some).collect();
    let mut left = MOST_SAID;
    let mut filled = String::new();
    let mut empty = Vec::new();
    let mut done = 0;
    let count = headings.len();
    for (name, end) in headings {
        let is_for_it = |section: &&mut Option<&Section>| {
            section.is_some_and(|section| comparable(&section.heading) == comparable(&name))
        };
        let section = sections.iter_mut().find(is_for_it).and_then(Option::take);
        let words = section
            .filter(|_| left >= LEAST)
            .map(|section| said(&section.text, left.min(MOST_OF_ONE), private));
        let Some(Said::Words(words)) = words else {
            empty.push(name);
            continue;
        };
        // The heading can be a closing word, such as "Fixes".
        let words = quiet(&format!("{name}\n{words}"));
        let words = words.split_once('\n').map_or("", |(_, words)| words);
        left = left.saturating_sub(words.chars().count());
        filled += &text[done..end];
        filled += &below(words, &filled, &text[end..]);
        done = end;
    }
    filled += &text[done..];
    let state = if empty.len() == count {
        Filling::Empty { has_boxes }
    } else {
        Filling::Filled { empty, has_boxes }
    };
    Filled {
        text: filled,
        state,
    }
}

/// The words with an empty line on both sides.
fn below(words: &str, before: &str, after: &str) -> String {
    let start = if before.ends_with('\n') { "" } else { "\n" };
    let end = if after.is_empty() || after.starts_with('\n') {
        ""
    } else {
        "\n"
    };
    // Otherwise it would go on with the last list of the agent.
    let next = after.trim_start_matches('\n');
    // The numbers of the agent have this sign too.
    let is_numbered = next
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .starts_with(')');
    let stop = if next.starts_with([' ', '*']) || is_numbered {
        "\n<!-- -->\n"
    } else {
        ""
    };
    format!("{start}\n{words}\n{stop}{end}")
}

/// The template, but it notifies nobody, closes nothing, and hides no signs and none of our
/// marks. `None` if it is too long, before or after that.
fn harmless(template: &str) -> Option<String> {
    let fits = |text: &str| text.chars().count() <= MOST;
    if !fits(template) {
        return None;
    }
    let text = template.replace("\r\n", "\n").replace('\r', "\n");
    let text = clean_lines(&text.replace('\t', "    "));
    let text = quiet(&without_marks(&text));
    let mut shown = Vec::new();
    let mut is_code = false;
    // Without them, the text of a footnote would count as an address that nobody sees, and code
    // could go on in the next cell.
    let options = Options::ENABLE_FOOTNOTES | Options::ENABLE_TABLES;
    for (event, range) in Parser::new_ext(&text, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => is_code = true,
            Event::End(TagEnd::CodeBlock) => is_code = false,
            Event::Text(_) if !is_code => shown.push(range),
            Event::Html(_) | Event::InlineHtml(_) => shown.push(range),
            _ => {}
        }
    }
    let is_shown = |at: usize| {
        let next = shown.partition_point(|range| range.end <= at);
        shown.get(next).is_some_and(|range| range.contains(&at))
    };
    Some(calls_nobody(&text, is_shown)).filter(|text| fits(text))
}

/// The same for all ways in which an agent may write a heading.
fn comparable(heading: &str) -> String {
    let heading = clean(heading).to_lowercase();
    let heading = heading.trim_start().trim_start_matches('#');
    heading.split_whitespace().collect()
}

struct Read {
    /// Each with the place after its line.
    headings: Vec<(String, usize)>,
    has_boxes: bool,
}

impl Read {
    fn new(text: &str) -> Self {
        let mut read = Self {
            headings: Vec::new(),
            has_boxes: false,
        };
        let mut depth = 0_usize;
        let mut name: Option<String> = None;
        for (event, range) in Parser::new_ext(text, Options::ENABLE_TASKLISTS).into_offset_iter() {
            match event {
                Event::Start(tag) => {
                    if matches!(tag, Tag::Heading { .. }) {
                        name = (depth == 0).then(String::new);
                    }
                    depth += 1;
                }
                Event::End(tag) => {
                    depth -= 1;
                    if matches!(tag, TagEnd::Heading(_))
                        && let Some(name) = name.take()
                    {
                        read.add(&name, text, range.end);
                    }
                }
                Event::Text(part) | Event::Code(part) => {
                    if let Some(name) = &mut name {
                        name.push_str(&part);
                    }
                }
                Event::SoftBreak | Event::HardBreak => {
                    if let Some(name) = &mut name {
                        name.push(' ');
                    }
                }
                Event::TaskListMarker(_) => read.has_boxes = true,
                _ => {}
            }
        }
        read
    }

    fn add(&mut self, name: &str, text: &str, end: usize) {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return;
        }
        let start = text[..end].trim_end_matches('\n').len();
        let line = text[start..]
            .find('\n')
            .map_or(text.len(), |at| start + at + 1);
        self.headings.push((name, line));
    }
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod tests;
