//! The examples in the documentation of Rust, which are tests too.

use std::rc::Rc;

use super::collector::text_number;
use super::names::declared;
use super::reading::Excerpt;
use super::scan::{Comment, Scan, Tongue};

/// How many attributes can stand between a text and its item.
const MAX_ATTRIBUTES: usize = 16;

/// What is done with an example, from nothing to the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Level {
    /// It is only a text, or in another language.
    Nothing,
    /// It is built, and has to fail there.
    FailsToBuild,
    Builds,
    /// It runs, and has to panic.
    Panics,
    Runs,
}

#[derive(Debug)]
pub(super) struct Example {
    pub level: Level,
    pub line: u32,
    /// The line that starts it.
    pub text: Rc<str>,
    /// The item that it is for. Nothing for the module around it.
    pub place: Option<Excerpt>,
    /// Equal code has an equal number. Without an end there is none.
    pub code: Option<u64>,
    /// Whether there is nothing in it but comments.
    pub is_empty: bool,
}

impl Example {
    /// The name of the item, or the line if it has none.
    pub(super) fn name(&self) -> &str {
        self.place
            .as_ref()
            .map_or("", |place| declared(&place.words).unwrap_or(&place.words))
    }
}

/// The signs around an example: which one, and how many.
type Fence = (char, usize);

pub(super) fn examples(scan: &Scan) -> Vec<Example> {
    let mut found: Vec<Example> = Vec::new();
    let mut open: Option<Fence> = None;
    let mut code = String::new();
    let mut last = None;
    for comment in scan.comments.iter().filter(|it| is_doc(scan, it)) {
        // The next piece of code ends a text.
        if last != Some(comment.next) {
            open = None;
        }
        last = Some(comment.next);
        for (line, text) in lines(scan.source, comment) {
            match (open, fence(text.trim())) {
                (None, Some((fence, info))) => {
                    open = Some(fence);
                    code.clear();
                    found.push(Example {
                        level: level(info),
                        line,
                        text: text.trim().into(),
                        place: place(scan, comment),
                        code: None,
                        is_empty: false,
                    });
                }
                (Some((sign, count)), Some((end, ""))) if end.0 == sign && end.1 >= count => {
                    open = None;
                    if let Some(example) = found.last_mut().filter(|_| is_empty(&code)) {
                        example.is_empty = true;
                        example.level = Level::Nothing;
                        code.clear();
                    }
                }
                (Some(_), _) => {
                    code.push_str(text);
                    code.push('\n');
                }
                (None, None) => {}
            }
            if open.is_none()
                && let Some(example) = found.last_mut().filter(|_| !code.is_empty())
            {
                example.code = Some(text_number(code.trim()));
                code.clear();
            }
        }
    }
    found
}

/// The lines of a comment without the signs that make it one, each with its
/// number.
fn lines<'a>(source: &'a str, comment: &Comment) -> impl Iterator<Item = (u32, &'a str)> {
    let text = &source[comment.start..comment.end];
    let is_block = text.starts_with("/*");
    let text = text.strip_suffix("*/").filter(|_| is_block);
    let text = text.unwrap_or(&source[comment.start..comment.end]);
    let without_signs = move |(at, line): (usize, &'a str)| match (at, is_block) {
        // `///`, `//!`, `/**`, `/*!`
        (0, _) => line.get(3..).unwrap_or(""),
        (_, true) => {
            let line = line.trim_start();
            line.strip_prefix('*').unwrap_or(line)
        }
        _ => line,
    };
    let texts = text.split('\n').enumerate().map(without_signs);
    (comment.line..).zip(texts)
}

/// Whether an example has only comments. A line with `#` is hidden, but runs.
fn is_empty(code: &str) -> bool {
    let shown = |line: &str| {
        let line = line.trim();
        let hidden = line.strip_prefix('#');
        let hidden = hidden.filter(|rest| rest.is_empty() || rest.starts_with(' '));
        hidden.unwrap_or(line).to_string() + "\n"
    };
    let code: String = code.lines().map(shown).collect();
    Scan::new(&code, Tongue::Rust).is_ok_and(|scan| scan.tokens.is_empty())
}

/// Four slashes make a plain comment.
fn is_doc(scan: &Scan, comment: &Comment) -> bool {
    let text = &scan.source[comment.start..comment.end];
    let starts = |signs: &[&str]| signs.iter().any(|start| text.starts_with(start));
    starts(&["///", "//!", "/**", "/*!"]) && !starts(&["////", "/***"])
}

/// Three or more signs, and what follows them.
fn fence(text: &str) -> Option<(Fence, &str)> {
    let sign = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = text.trim_start_matches(sign);
    let count = text.len() - info.len();
    let is_fence = count >= 3 && !(sign == '`' && info.contains('`'));
    is_fence.then_some(((sign, count), info.trim()))
}

/// The words behind the signs, as rustdoc reads them. With a word that it
/// doesn't know, the example is another language, unless `rust` or a word such
/// as `no_run` came first.
fn level(info: &str) -> Level {
    let (mut is_rust, mut is_other) = (false, false);
    let mut level = Level::Runs;
    for word in info.split([',', ' ', '\t']).filter(|word| !word.is_empty()) {
        let most = match word {
            "rust" => {
                is_rust = true;
                continue;
            }
            "ignore" => Level::Nothing,
            "compile_fail" => Level::FailsToBuild,
            "no_run" => Level::Builds,
            "should_panic" => Level::Panics,
            "test_harness" | "standalone_crate" | "custom" => Level::Runs,
            word if word.starts_with("ignore-") => Level::Nothing,
            word if word.starts_with("edition") => continue,
            _ => {
                is_other = true;
                continue;
            }
        };
        is_rust |= !is_other;
        level = level.min(most);
    }
    if is_other && !is_rust {
        Level::Nothing
    } else {
        level
    }
}

/// What a text is for: the item behind it, without its attributes.
fn place(scan: &Scan, comment: &Comment) -> Option<Excerpt> {
    let text = &scan.source[comment.start..comment.end];
    if text.starts_with("//!") || text.starts_with("/*!") {
        return None;
    }
    let mut at = comment.next;
    for _ in 0..MAX_ATTRIBUTES {
        if scan.code(at) != "#" || scan.code(at + 1) != "[" {
            break;
        }
        at = scan.skip(at + 1);
    }
    Some(scan.place_at(at))
}
