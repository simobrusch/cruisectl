//! Finds the file and the line that an error message names.

use super::weight::{Weight, weight, without_frame};
use crate::domain::{FilePlace, LogLine};

const SOURCES: &[&str] = &[
    "astro", "bash", "c", "cc", "cjs", "cpp", "cs", "css", "cts", "cxx", "dart", "ex", "exs", "go",
    "gradle", "h", "hpp", "hs", "html", "java", "js", "json", "jsx", "kt", "kts", "lua", "md",
    "mjs", "ml", "mts", "nix", "php", "pl", "proto", "py", "pyi", "rb", "rs", "scala", "scss",
    "sh", "sql", "svelte", "swift", "tf", "toml", "ts", "tsx", "vue", "xml", "yaml", "yml", "zig",
];

/// The place named by the message at `at` or by the lines below that belong to
/// it. Above, only Python names it.
pub(super) fn find(lines: &[LogLine], at: usize) -> Option<FilePlace> {
    let below = lines[at + 1..].iter().scan(false, |after_gap, line| {
        *after_gap |= line.text.trim().is_empty();
        let is_next_error = matches!(
            weight(line),
            Some(Weight::Exact | Weight::Likely | Weight::Possible)
        );
        (!(*after_gap && is_next_error)).then_some(line)
    });
    let mut own = lines[at..=at].iter().chain(below);
    let mut above = lines[..at].iter().rev();
    own.find_map(|line| in_line(&line.text))
        .or_else(|| above.find_map(|line| in_python(without_frame(&line.text))))
}

fn in_line(text: &str) -> Option<FilePlace> {
    let text = without_frame(text);
    let is_border = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '(' | '[' | '<');
    in_python(text).or_else(|| in_brackets(text)).or_else(|| {
        let mut words = text.split(is_border);
        words.find_map(with_colons)
    })
}

/// `File "tools/sync.py", line 21`
fn in_python(text: &str) -> Option<FilePlace> {
    let (path, rest) = text.strip_prefix("File \"")?.split_once("\", line ")?;
    place(path, rest)
}

/// `src/cart.ts(12,5): error`
fn in_brackets(text: &str) -> Option<FilePlace> {
    let end = text.find("): ")?;
    let (before, numbers) = text[..end].rsplit_once('(')?;
    let path = before.rsplit(' ').next()?;
    let is_place = numbers.contains(',') && !numbers.contains(' ');
    is_place.then(|| place(path, numbers))?
}

/// `src/cart.rs:12:5` or `cart_test.go:12:`
fn with_colons(word: &str) -> Option<FilePlace> {
    let is_line =
        |(colon, _): &(usize, &str)| word[colon + 1..].starts_with(|c: char| c.is_ascii_digit());
    let (colon, _) = word.match_indices(':').find(is_line)?;
    place(&word[..colon], &word[colon + 1..])
}

fn place(path: &str, line: &str) -> Option<FilePlace> {
    let digits = line.split(|c: char| !c.is_ascii_digit()).next()?;
    let line = digits.parse().ok().filter(|line| *line > 0)?;
    let path = in_repository(path).filter(|path| is_source(path))?;
    Some(FilePlace {
        path,
        line: Some(line),
    })
}

/// The path from the root of the repository, if the file belongs to it.
pub(super) fn in_repository(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("./").unwrap_or(&path);
    let path = without_workspace(path).unwrap_or(path);
    let is_foreign = path.trim().is_empty()
        || path.starts_with('/')
        || path.contains(':')
        || path
            .split('/')
            .any(|part| matches!(part, ".." | "node_modules"));
    (!is_foreign).then(|| path.to_string())
}

/// Runners put a repository in `/home/runner/work/shop/shop/` or
/// `D:/a/shop/shop/`, twice under its name.
fn without_workspace(path: &str) -> Option<&str> {
    let (_, rest) = path
        .split_once("/work/")
        .or_else(|| path.split_once(":/a/"))?;
    let (first, rest) = rest.split_once('/')?;
    let (second, rest) = rest.split_once('/')?;
    (first == second).then_some(rest)
}

/// Whether the text is the path of a file with code, not the name of a server.
pub(super) fn is_source(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    name == "Dockerfile" || ending.is_some_and(|ending| SOURCES.contains(&ending))
}
