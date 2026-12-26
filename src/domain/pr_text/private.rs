//! Leaves out of the words of an agent what only this computer or this story knows: the
//! folders of the work, the logins, and where a repository is public, the texts of the story
//! and the address of Jira.
//!
//! The agent is told to leave them out, but it can be led by what it has read. Its words are
//! read as Markdown, so a private word can be hidden in the signs of Markdown and show up
//! again on GitHub. So the words are taken out of what a reader would see, and at the end the
//! whole text is looked through once more in all ways to read it.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::Range;

use icu_normalizer::ComposingNormalizerBorrowed;
use pulldown_cmark::{Event, Options, Parser, Tag};

use super::parts::{Which, is_phrase, parts};
use crate::clean::clean_lines;

/// Stands for the folder itself.
const WORK: &str = "(work folder)";

/// The folders of this computer, as an agent or the output of tests can name them. Each can
/// have several names, for example through a link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    /// The work folder.
    pub work: Vec<String>,
    /// Where the copies for tests and the temporary files are, each in a folder of its own.
    pub copies: Vec<String>,
    pub home: Vec<String>,
}

/// A path in the work folder or a copy starts at the folder, and one in the home folder
/// with `~`.
fn without_places(text: &str, places: &Places) -> String {
    // They can lie in the home folder, and nobody would find them without its name.
    let text = without(text, &places.work, false, WORK);
    let text = without(&text, &places.copies, true, WORK);
    without(&text, &places.home, false, "~")
}

/// `is_parent` if the folder below it belongs to the name. `whole` stands for the folder
/// itself.
fn without(text: &str, folders: &[String], is_parent: bool, whole: &str) -> String {
    let mut folders: Vec<&str> = folders
        .iter()
        .map(|name| name.trim_end_matches('/'))
        .collect();
    folders.retain(|name| !name.is_empty());
    // One can be the start of another.
    folders.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let mut safe = String::with_capacity(text.len());
    let mut rest = text;
    'text: while !rest.is_empty() {
        for name in &folders {
            let Some(after) = rest.strip_prefix(name) else {
                continue;
            };
            let after = if is_parent { below(after) } else { after };
            if goes_on(after) {
                continue;
            }
            let inside = after.strip_prefix('/').filter(|inside| is_path(inside));
            match inside {
                Some(inside) if whole == WORK => rest = inside,
                _ => {
                    safe += whole;
                    rest = after;
                }
            }
            continue 'text;
        }
        let next = rest.chars().next().map_or(rest.len(), char::len_utf8);
        safe += &rest[..next];
        rest = &rest[next..];
    }
    safe
}

/// Without the first folder of this path.
fn below(path: &str) -> &str {
    let Some(inside) = path.strip_prefix('/') else {
        return path;
    };
    let end = inside
        .find(|c: char| !is_of_name(c))
        .unwrap_or(inside.len());
    &inside[end..]
}

/// Whether the name of the folder isn't over, so that it is another one.
fn goes_on(after: &str) -> bool {
    let mut signs = after.chars();
    match signs.next() {
        // A full stop can also end the sentence.
        Some('.') => signs.next().is_some_and(char::is_alphanumeric),
        Some(sign) => is_of_name(sign),
        None => false,
    }
}

fn is_of_name(sign: char) -> bool {
    sign.is_alphanumeric() || "-_~".contains(sign)
}

fn is_path(text: &str) -> bool {
    text.starts_with(|c: char| is_of_name(c) || c == '.')
}

/// What a public repository must not get to know.
#[derive(Clone, Copy, Debug)]
pub struct StoryNames<'a> {
    /// All that the story had since the agent knows it.
    pub titles: &'a [String],
    /// The other texts that an agent has read of it: its criteria, the lines of its
    /// description, and the titles of the stories beside it.
    pub texts: &'a [String],
    /// The host of Jira, such as `shop.atlassian.net`.
    pub site: Option<&'a str>,
}

/// All that a text for others must not tell.
#[derive(Clone, Copy)]
pub struct Private<'a> {
    pub places: &'a Places,
    /// `None` where the story may be told.
    pub story: Option<StoryNames<'a>>,
    /// Takes the logins out of a text that only the engine knows.
    pub without_logins: &'a dyn Fn(&str) -> String,
}

impl fmt::Debug for Private<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Private").finish_non_exhaustive()
    }
}

/// How often a text that is read as Markdown is read again. Code can show signs of Markdown
/// or HTML that a reader easily sees through.
const READINGS: usize = 3;
/// So many words in a row are no chance any more: somebody has copied them from the story.
const ROW: usize = 6;
/// So many letters are in hardly any word that people write for another reason.
const LONG: usize = 12;
/// The signs of Markdown that can be inside of a word.
const SIGNS: [char; 5] = ['\\', '~', '*', '_', '`'];

impl Private<'_> {
    /// Only without the names of folders. Unlike the rest, a path can lose its start before
    /// Markdown is read.
    pub(super) fn without_folders(&self, text: &str) -> String {
        without_places(text, self.places)
    }

    /// The text without all that is private, as far as it is there in plain words.
    pub fn taken_out(&self, text: &str) -> String {
        let text = without_places(&clean_lines(text), self.places);
        let text = match &self.story {
            Some(story) => without_story(&text, story),
            None => text,
        };
        (self.without_logins)(&text)
    }

    /// Whether a title of the agent says nothing of its own, or what must stay here. Here a
    /// title with a single word counts too.
    pub fn is_title_of_story(&self, title: &str) -> bool {
        let Some(story) = &self.story else {
            return false;
        };
        let titles = story.titles.iter().map(String::as_str);
        let names: Vec<Name> = titles
            .chain(story.names(Which::ForTitles))
            .map(Name::of)
            .collect();
        ways_to_read(title).iter().any(|text| {
            let words = words(text);
            let mut names = names.iter().filter(|name| !name.letters.is_empty());
            names.any(|name| find(&words, name, 0).is_some())
        })
    }

    /// How often one can read something private in this Markdown.
    pub fn count_in(&self, markdown: &str) -> usize {
        let rows = self.story.map(Rows::of).unwrap_or_default();
        let names = self.story.iter().flat_map(|story| {
            let names = story.names(Which::Telling).into_iter().chain(story.site);
            names.map(Name::of).collect::<Vec<Name>>()
        });
        let names: Vec<Name> = names.collect();
        let texts = ways_to_read(markdown);
        let counts = texts
            .iter()
            .map(|text| self.count_as_it_is(text, &rows, &names));
        counts.sum()
    }

    fn count_as_it_is(&self, text: &str, rows: &Rows, names: &[Name]) -> usize {
        let is_changed = [
            without_places(text, self.places),
            (self.without_logins)(text),
        ];
        let mut count = is_changed.iter().filter(|other| *other != text).count();
        let words = words(text);
        let all: String = words.iter().map(|word| &*word.letters).collect();
        count += rows.count_in(&all);
        for private in names.iter().filter(|name| name.is_in(&all)) {
            let mut from = 0;
            while let Some(found) = find(&words, private, from) {
                count += 1;
                from = found.end;
            }
        }
        count
    }
}

impl<'a> StoryNames<'a> {
    /// All texts that are taken out as a whole, each once.
    fn names(&self, which: Which) -> HashSet<&'a str> {
        let all = self.titles.iter().chain(self.texts).map(String::as_str);
        let all = all.filter(|text| is_telling(text));
        all.flat_map(|text| parts(text, which).into_iter().chain([text]))
            .collect()
    }
}

/// The letters of all rows of words in the texts of the story, by their first ones. A path
/// or an address counts as one word, since the same place in the code can be in the words of
/// the agent too.
#[derive(Default)]
struct Rows(HashMap<String, Vec<String>>);

impl Rows {
    fn of(story: StoryNames<'_>) -> Self {
        let mut rows: HashMap<String, Vec<String>> = HashMap::new();
        for text in story.titles.iter().chain(story.texts) {
            let words = text.split_whitespace().map(joined);
            let words: Vec<String> = words.filter(|word| !word.is_empty()).collect();
            for row in words.windows(ROW).map(<[String]>::concat) {
                // Single letters or digits can be together by chance.
                if row.chars().count() >= LONG {
                    let start = row.chars().take(LONG).collect();
                    rows.entry(start).or_default().push(row);
                }
            }
        }
        Self(rows)
    }

    /// Both a story and a text can be long, so no search for each row.
    fn count_in(&self, letters: &str) -> usize {
        let places = letters.char_indices().map(|(at, _)| at);
        let places: Vec<usize> = places.chain([letters.len()]).collect();
        let starts = places.windows(LONG + 1).map(|ends| {
            let rows = self.0.get(&letters[ends[0]..ends[LONG]]);
            let is_there = |row: &&String| letters[ends[0]..].starts_with(&***row);
            rows.map_or(0, |rows| rows.iter().filter(is_there).count())
        });
        starts.sum()
    }
}

/// The text as it is, and as a reader of it sees it.
fn ways_to_read(markdown: &str) -> Vec<String> {
    let mut texts = vec![clean_lines(markdown)];
    for _ in 0..READINGS {
        let read = texts.last().map(|text| clean_lines(&read(text)));
        match read.filter(|read| texts.last() != Some(read)) {
            Some(read) => texts.push(read),
            None => break,
        }
    }
    let addresses = texts.iter().filter(|text| text.contains('%'));
    let addresses: Vec<String> = addresses.map(|text| without_percents(text)).collect();
    // They stay where they do nothing, and everybody reads on after them.
    let signed = texts.iter().filter(|text| text.contains(SIGNS));
    let unsigned: Vec<String> = signed.map(|text| text.replace(SIGNS, "")).collect();
    [texts, addresses, unsigned].concat()
}

/// Only the words, with the addresses of links at the end.
fn read(markdown: &str) -> String {
    let mut text = String::new();
    let mut addresses = String::new();
    for event in Parser::new_ext(markdown, Options::ENABLE_TABLES) {
        match event {
            Event::Text(part) | Event::Code(part) => text += &part,
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                addresses.push('\n');
                addresses += &dest_url;
            }
            // These are inside of a word.
            Event::Start(Tag::Emphasis | Tag::Strong) => {}
            Event::SoftBreak | Event::HardBreak | Event::Rule | Event::Start(_) => {
                text.push('\n');
            }
            _ => {}
        }
    }
    text + "\n" + &addresses
}

/// With the signs that an address names by their number, such as `%2E` for a full stop.
fn without_percents(text: &str) -> String {
    let mut parts = text.split('%');
    let mut plain = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let sign = part
            .get(..2)
            .and_then(|sign| u8::from_str_radix(sign, 16).ok());
        match sign.filter(u8::is_ascii) {
            Some(sign) => {
                plain.push(char::from(sign));
                plain += &part[2..];
            }
            None => {
                plain.push('%');
                plain += part;
            }
        }
    }
    plain
}

/// Letters and digits that belong together, each with its place in the text. Other ways to
/// write the same letters don't count, such as large ones.
pub(super) struct Word {
    pub at: Range<usize>,
    letters: String,
}

pub(super) fn words(text: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut start = None;
    let ends = text.char_indices().chain([(text.len(), ' ')]);
    for (at, sign) in ends {
        // Marks above a letter can stand behind it.
        let is_part = sign.is_alphanumeric() || matches!(sign, '\u{300}'..='\u{36f}');
        match (start, is_part) {
            (None, true) => start = Some(at),
            (Some(from), false) => {
                words.push(Word {
                    at: from..at,
                    letters: letters(&text[from..at]),
                });
                start = None;
            }
            _ => {}
        }
    }
    words
}

fn letters(word: &str) -> String {
    let word = ComposingNormalizerBorrowed::new_nfkc().normalize(word);
    word.to_lowercase()
}

/// All words of a text without what is between them.
pub(super) fn joined(text: &str) -> String {
    words(text).into_iter().map(|word| word.letters).collect()
}

/// Such as "Log in" or "Unit tests". Many people use the same ones.
pub fn is_two_short_words(text: &str) -> bool {
    words(text).len() == 2 && joined(text).chars().count() < LONG
}

/// Something private that is looked for as a whole.
struct Name {
    letters: String,
    /// Written together, it is a usual word that says nothing about the story, as "login" is
    /// for "Log in".
    is_usual_together: bool,
}

impl Name {
    fn of(text: impl AsRef<str>) -> Self {
        let text = text.as_ref();
        Self {
            is_usual_together: is_two_short_words(text),
            letters: joined(text),
        }
    }

    /// Whether it can be in a text with these letters. A story has many names, and most
    /// aren't there.
    fn is_in(&self, letters: &str) -> bool {
        !self.letters.is_empty() && letters.contains(&self.letters)
    }
}

/// Which words from this one on have these letters together. Whatever is between them and
/// wherever they are split, a reader sees the same.
fn find(words: &[Word], name: &Name, from: usize) -> Option<Range<usize>> {
    let starts_at = |start: usize| {
        let is_usual = name.is_usual_together && words[start].letters == name.letters;
        let mut rest = name.letters.as_str();
        if is_usual {
            return None;
        }
        for (at, word) in words.iter().enumerate().skip(start) {
            rest = rest.strip_prefix(&*word.letters)?;
            if rest.is_empty() {
                return Some(start..at + 1);
            }
        }
        None
    };
    (from..words.len()).find_map(starts_at)
}

/// A single word is too common to tell about the story.
fn is_telling(title: &str) -> bool {
    words(title).len() > 1 || is_phrase(title)
}

/// The text without the titles and whole lines of the story and without addresses of Jira.
fn without_story(text: &str, story: &StoryNames<'_>) -> String {
    let mut text = match story.site.map(str::trim).filter(|site| !site.is_empty()) {
        Some(site) => without_site(text, site),
        None => text.into(),
    };
    let names = story.names(Which::Telling).into_iter();
    let mut names: Vec<(&str, Name)> = names.map(|name| (name, Name::of(name))).collect();
    let letters = joined(&text);
    names.retain(|(_, name)| name.is_in(&letters));
    // One can be a part of another.
    names.sort_by_key(|(title, _)| (std::cmp::Reverse(title.len()), *title));
    for (title, name) in names {
        text = without_title(&text, title, &name);
    }
    text
}

fn without_title(text: &str, title: &str, name: &Name) -> String {
    let words = words(text);
    let title = title.trim();
    // Signs around the words of a title belong to it, such as a bracket at its end.
    let is_letter = |c: char| c.is_alphanumeric();
    let start = &title[..title.find(is_letter).unwrap_or_default()];
    let end = title.trim_end_matches(|c| !is_letter(c));
    let end = &title[end.len()..];
    let mut safe = String::with_capacity(text.len());
    let (mut done, mut from) = (0, 0);
    while let Some(found) = find(&words, name, from) {
        let before = &text[done..words[found.start].at.start];
        safe += before.strip_suffix(start).unwrap_or(before);
        safe += "the story";
        done = words[found.end - 1].at.end;
        if text[done..].starts_with(end) {
            done += end.len();
        }
        from = found.end;
    }
    safe + &text[done..]
}

/// Whole addresses, since the rest of one tells about the story too.
fn without_site(text: &str, site: &str) -> String {
    let small = text.to_ascii_lowercase();
    let site = site.to_ascii_lowercase();
    let is_edge = |c: char| c.is_whitespace() || "\"'`<>()[]{},;|".contains(c);
    let mut safe = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in small.match_indices(&site) {
        if at < done {
            continue;
        }
        let start = text[done..at].rfind(is_edge);
        let start = start.map_or(done, |found| {
            let edge = done + found;
            edge + text[edge..].chars().next().map_or(0, char::len_utf8)
        });
        let end = at + site.len();
        let end = text[end..]
            .find(is_edge)
            .map_or(text.len(), |more| end + more);
        safe += &text[done..start];
        safe += "(hidden)";
        done = end;
    }
    safe + &text[done..]
}

/// For tests that are about something else.
#[cfg(test)]
pub(super) fn nothing_private() -> Private<'static> {
    static NOWHERE: Places = Places {
        work: Vec::new(),
        copies: Vec::new(),
        home: Vec::new(),
    };
    Private {
        places: &NOWHERE,
        story: None,
        without_logins: &|text| text.into(),
    }
}

#[cfg(test)]
#[path = "private_tests.rs"]
mod tests;
