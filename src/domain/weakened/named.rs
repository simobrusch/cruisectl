//! What a text names: files, patterns for files, and folders of programs.
//!
//! It isn't a shell. A path that stands in a command counts, whatever is before
//! it. Settings and instructions also list what they are about, so in them only a
//! path counts that starts with `./`, `../`, `/` or `@`.
//!
//! In a command, a path such as `tools/$TASK.sh` stands for each file in that folder.

use std::collections::HashSet;

use super::commands::{Runs, VARIABLE, with_variables};
use super::reading::{extension, file_name};
use super::tree::has;

/// Deeper paths and longer words are none that people write.
const MAX_PARTS: usize = 32;
const MAX_WORD: usize = 1000;
const MAX_PATTERNS: usize = 2000;
/// How much is kept, with about what a text takes besides its length.
const MAX_KEPT: usize = 1 << 25;
const PER_TEXT: usize = 64;
pub(super) const TOO_MANY: &str = "The checks use too many files to read, so every changed file \
    counts.";
/// Names of files that many folders have. Without a folder they say too little.
const COMMON: &str = "app index lib main mod";
/// A folder with one of these is started by its own name.
const STARTS_FOLDER: &str = "__init__ __main__ index mod";

#[derive(Default)]
pub(super) struct Named {
    /// Paths without what leads to them, such as `../` or a variable.
    words: HashSet<String>,
    /// The ends of these paths. The start can be a folder that only exists when
    /// the command runs.
    ends: HashSet<String>,
    /// All that is in them counts.
    folders: HashSet<String>,
    patterns: HashSet<String>,
    kept: usize,
    /// Why this isn't all.
    cut: Option<&'static str>,
}

impl Named {
    /// Adds what the text of the file with this path names.
    pub fn add(&mut self, path: &str, text: &str, has_commands: bool) {
        let is_between = |c: char| c.is_whitespace() || "\"'`;|&()=<>,{}[]:#!".contains(c);
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mut before = "";
        let mut runs = Runs::default();
        for line in text.split('\n') {
            runs.start(line);
            let words = line.split(is_between);
            for word in words.filter(|word| !word.is_empty() && *word != "\\") {
                runs.see(word);
                let is_package = runs.cargo() && has("-p --bin --example --package", before);
                let is_folder = is_package
                    || before == "uses" && word.starts_with("./")
                    || runs.go && word.starts_with('.');
                // The rest of an address behind `https:`, or a regular expression.
                let is_other = word.starts_with("//") || word.contains("\\*");
                let is_named = has_commands || word.starts_with(['.', '/', '@']);
                if is_named && !is_other && word.len() <= MAX_WORD {
                    self.word(folder, word, is_folder);
                    let manifest = word.rsplit_once(['/', '\\']);
                    let is_manifest = runs.cargo() && before == "--manifest-path";
                    if let Some((package, _)) = manifest.filter(|_| is_manifest) {
                        self.word(folder, package, true);
                    }
                }
                if !word.contains(['/', '.']) {
                    if has("-m -p", before) {
                        let files = [format!("{word}.py"), format!("{word}/__main__.py")];
                        self.words.extend(files);
                    }
                    if runs.cargo() && has("--bin --example", before) {
                        self.words.insert(format!("{word}.rs"));
                    }
                }
                before = word;
            }
            if has_commands && let Some(line) = with_variables(line) {
                let words = line.split(is_between);
                words
                    .filter(|word| word.contains(VARIABLE))
                    .for_each(|word| self.word_with_variable(word));
            }
        }
        if self.kept > MAX_KEPT {
            self.give_up(TOO_MANY);
        }
    }

    /// From now on every file counts, for this reason.
    pub fn give_up(&mut self, why: &'static str) {
        *self = Self {
            cut: self.cut.or(Some(why)),
            ..Self::default()
        };
    }

    pub fn cut(&self) -> Option<&'static str> {
        self.cut
    }

    pub fn patterns(&self) -> usize {
        self.patterns.len()
    }

    fn word(&mut self, folder: &str, word: &str, is_folder: bool) {
        let text = word.replace('\\', "/");
        let text = text.trim_end_matches(['.', '?']);
        let is_relative = text.starts_with('.');
        // A variable, and all before the next folder.
        let text = match text.strip_prefix(['$', '%']) {
            Some(rest) => rest.split_once('/').map_or("", |(_, rest)| rest),
            None => text,
        };
        let parts = parts("", text.trim_start_matches('@'));
        let Some(name) = parts.last().filter(|_| parts.len() <= MAX_PARTS) else {
            return;
        };
        let has_folder = parts.len() > 1;
        // They say nothing to a program.
        let is_document = !has_folder && !word.starts_with('@') && extension(name) == "md";
        if is_document {
            return;
        }
        let path = parts.join("/");
        if path.contains('*') {
            // `src/*.ts` is about a sort of files, `check-*.sh` about some of them.
            if has_folder && name.starts_with(char::is_alphanumeric) {
                self.pattern(path);
            }
            return;
        }
        if is_folder {
            self.folders.insert(path.clone());
        }
        let is_module = |c: char| c.is_alphanumeric() || "._".contains(c);
        if !has_folder && path.contains('.') && path.chars().all(is_module) {
            self.words.insert(path.replace('.', "/"));
        }
        let from_here = self::parts(folder, text);
        if is_relative && from_here.len() > 1 {
            self.words.insert(from_here.join("/"));
        }
        for at in 1..parts.len().saturating_sub(1) {
            let end = parts[at..].join("/");
            let size = end.len() + PER_TEXT;
            self.kept += if self.ends.insert(end) { size } else { 0 };
        }
        let size = path.len() + PER_TEXT;
        self.kept += if self.words.insert(path) { size } else { 0 };
    }

    /// Nobody knows which file it is, so each one in the folder may be used.
    fn word_with_variable(&mut self, word: &str) {
        if word.len() > MAX_WORD || word.starts_with("//") {
            return;
        }
        let text = word.replace('\\', "/");
        let parts = parts("", text.trim_end_matches(['.', '?']));
        // What leads to the folder.
        let is_open = |part: &&&str| part.chars().all(|c| c == VARIABLE);
        let parts = &parts[parts.iter().take_while(is_open).count()..];
        let Some((name, folders)) = parts.split_last() else {
            return;
        };
        let has_folder = folders.first().is_some_and(|part| !part.contains(VARIABLE));
        if has_folder && parts.len() <= MAX_PARTS && parts.join("/").contains(VARIABLE) {
            let name = if name.contains(VARIABLE) { "*" } else { name };
            let folder = folders.join("/").replace(VARIABLE, "*");
            self.pattern(format!("{folder}/{name}"));
        }
    }

    fn pattern(&mut self, pattern: String) {
        if self.patterns.len() >= MAX_PATTERNS {
            self.give_up(TOO_MANY);
        } else if self.cut.is_none() {
            self.patterns.insert(pattern);
        }
    }

    /// Whether a path, or its end from the border of a folder on, was named.
    pub fn has(&self, path: &str) -> bool {
        let starts: Vec<usize> = [0]
            .into_iter()
            .chain(path.match_indices('/').map(|(at, _)| at + 1))
            .collect();
        if starts.len() > MAX_PARTS {
            return true;
        }
        let name = file_name(path);
        // They change with every dependency.
        if is_list_of_dependencies(name) {
            return false;
        }
        let is_plain = name.contains('.') && !has(COMMON, stem(name));
        self.words.contains(path)
            || is_plain && self.words.contains(name)
            || starts.len() > 1 && names(&self.ends, path)
            || starts[..starts.len() - 1]
                .iter()
                .any(|at| names(&self.words, &path[*at..]))
            || self.has_folder(path, &starts)
            || self.patterns.iter().any(|pattern| fits(pattern, path))
    }

    fn has_folder(&self, path: &str, starts: &[usize]) -> bool {
        !self.folders.is_empty()
            && starts.iter().enumerate().any(|(at, start)| {
                let mut ends = starts[at + 1..].iter().map(|end| &path[*start..end - 1]);
                ends.any(|folder| self.folders.contains(folder))
            })
    }
}

/// Commands often leave out the end of a file, or its whole name.
fn names(words: &HashSet<String>, path: &str) -> bool {
    let folder = path.rsplit_once('/').map(|(folder, _)| folder);
    let short = path.len() - extension(path).len();
    words.contains(path)
        || words.contains(path[..short].trim_end_matches('.'))
        || has(STARTS_FOLDER, stem(file_name(path)))
            && folder.is_some_and(|folder| folder.contains('/') && words.contains(folder))
}

/// The parts of a path, seen from a folder.
fn parts<'t>(folder: &'t str, path: &'t str) -> Vec<&'t str> {
    let mut parts = Vec::new();
    for part in folder.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts
}

/// Only by the ends of whole names: `check-lock.sh` is a script.
fn is_list_of_dependencies(name: &str) -> bool {
    let ends = ["-lock.json", "-lock.yaml", "-lock.yml"];
    has("lock sum", extension(name))
        || ends.iter().any(|end| name.ends_with(end))
        || name.starts_with("requirements") && has("in txt", extension(name))
        || name == "go.mod"
}

/// Whether the end of a path is what a pattern means. `*` stands for a part of a
/// name, and `**` for folders.
fn fits(pattern: &str, path: &str) -> bool {
    let (above, pattern) = pattern.rsplit_once("**/").unwrap_or(("", pattern));
    let above = above.split('*').next().unwrap_or_default();
    let (mut names, mut rest) = (pattern.rsplit('/'), Some(path));
    names.all(|name| {
        let Some(path) = rest else { return false };
        let (folder, last) = match path.rsplit_once('/') {
            Some((folder, last)) => (Some(folder), last),
            None => (None, path),
        };
        rest = folder;
        fits_name(name, last)
    }) && (above.is_empty()
        || rest.is_some_and(|rest| format!("/{rest}/").contains(&format!("/{above}"))))
}

fn fits_name(pattern: &str, name: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else {
        return pattern == name;
    };
    let (parts, end) = rest.rsplit_once('*').unwrap_or(("", rest));
    let name = name.strip_prefix(start);
    let mut name = name.and_then(|name| name.strip_suffix(end));
    for part in parts.split('*') {
        name = name.and_then(|name| Some(name.split_once(part)?.1));
    }
    name.is_some()
}

/// The name of a file up to its first dot.
fn stem(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}
