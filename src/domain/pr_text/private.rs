//! Leaves out of the words of an agent what only this computer or this story knows: the
//! folders of the work, and where a repository is public, the title of the story and the
//! address of Jira.
//!
//! The agent is told to leave them out, but it can be led by what it has read.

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
pub fn without_places(text: &str, places: &Places) -> String {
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
    pub key: &'a str,
    pub title: &'a str,
    /// The host of Jira, such as `shop.atlassian.net`.
    pub site: Option<&'a str>,
}

/// The text without the title of the story and without addresses of Jira.
pub fn without_story(text: &str, story: &StoryNames<'_>) -> String {
    let text = match story.site.map(str::trim).filter(|site| !site.is_empty()) {
        Some(site) => without_site(text, site),
        None => text.into(),
    };
    // A single word is too common.
    let title: Vec<&str> = story.title.split_whitespace().collect();
    if title.len() < 2 {
        return text;
    }
    replaced(&text, &title, "the story")
}

/// Whether a title of the agent says nothing of its own, or what must stay here.
pub fn repeats_story(title: &str, story: &StoryNames<'_>) -> bool {
    let words = |text: &str| -> Vec<String> {
        let words = text.split(|c: char| !c.is_alphanumeric());
        let words = words.filter(|word| !word.is_empty());
        words.map(str::to_lowercase).collect()
    };
    let (own, theirs) = (words(title), words(story.title));
    if theirs.is_empty() {
        return false;
    }
    own.windows(theirs.len()).any(|part| part == theirs)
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

/// Replaces these words, however they are written and whatever space is between them.
fn replaced(text: &str, words: &[&str], with: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    let mut rest = text;
    let mut is_start = true;
    while let Some(sign) = rest.chars().next() {
        if let Some(size) = is_start.then(|| starts_with(rest, words)).flatten() {
            safe += with;
            rest = &rest[size..];
            is_start = false;
            continue;
        }
        safe.push(sign);
        is_start = !sign.is_alphanumeric();
        rest = &rest[sign.len_utf8()..];
    }
    safe
}

/// How long these words are at the start of the text.
fn starts_with(text: &str, words: &[&str]) -> Option<usize> {
    let mut rest = text;
    for (at, word) in words.iter().enumerate() {
        if at > 0 {
            let after = rest.trim_start();
            if after.len() == rest.len() {
                return None;
            }
            rest = after;
        }
        for wanted in word.chars() {
            let sign = rest.chars().next()?;
            if !sign.to_lowercase().eq(wanted.to_lowercase()) {
                return None;
            }
            rest = &rest[sign.len_utf8()..];
        }
    }
    let is_over = !rest.starts_with(char::is_alphanumeric);
    is_over.then(|| text.len() - rest.len())
}

#[cfg(test)]
#[path = "private_tests.rs"]
mod tests;
