//! Places where only a parser knows what is a text and what is code. Whatever follows
//! them could be read wrong, and a `return` could be lost in it.
//!
//! In Rust, Go and Java, a text can't be mistaken. In JavaScript, a slash can divide or
//! start a pattern, and the words of a page can stand between tags. In Python, a text can
//! have code with other texts in it.

use super::super::scan::{BYTES, Comment, Scan, Tongue};
use super::runs::{Range, back};

/// How many tokens can stand between two tags.
const MAX_BETWEEN: usize = 200;
/// Words that can stand before a pattern and before nothing that is divided.
const BEFORE_PATTERN: [&str; 11] = [
    "case",
    "delete",
    "do",
    "else",
    "in",
    "instanceof",
    "new",
    "return",
    "throw",
    "typeof",
    "void",
];
/// What a text between two tags must not have in it, or it could be code.
const LIKE_CODE: [&str; 8] = ["{", "}", "<", ">", "return", "break", "continue", "exit"];

/// The unclear places of a file.
#[derive(Default)]
pub(super) struct Unclear {
    /// From here on, all of the file could be another one.
    from: Option<usize>,
    /// The mistake ends with the line, in the order of the file.
    lines: Vec<usize>,
}

impl Unclear {
    pub(super) fn of(scan: &Scan) -> Self {
        let mut unclear = Self::default();
        match scan.tongue() {
            Tongue::Script => unclear.script(scan),
            Tongue::Python => {
                let mut texts = (0..scan.tokens.len()).filter(|&i| scan.is_text(i));
                unclear.from = texts.find(|&i| touches_another(scan, i));
            }
            Tongue::Rust | Tongue::Go | Tongue::Java => {}
        }
        unclear
    }

    /// Whether some code could be read wrong.
    pub(super) fn is_in(&self, (from, to): Range) -> bool {
        let next = self.lines.partition_point(|at| *at < from);
        self.from.is_some_and(|at| at < to) || self.lines.get(next).is_some_and(|at| *at <= to)
    }

    fn script(&mut self, scan: &Scan) {
        let all = scan.tokens.len();
        let is_tag =
            |i: &usize| scan.code(*i) == "/" && (scan.before(*i) == "<" || scan.code(i + 1) == ">");
        let is_page = (0..all).any(|i| is_tag(&i));
        self.from = (0..all).find(|&i| is_doubtful_slash(scan, i));
        let is_line = |i: &usize| {
            let i = *i;
            match scan.code(i) {
                "'" | "\"" | "`" => true,
                "<" => scan.code(i + 1) == "/" && !is_in_brackets(scan, i),
                // At the start of a line, `-->` starts a comment.
                "-" => scan.is_first(i) && [1, 2].map(|next| scan.code(i + next)) == ["-", ">"],
                _ => is_page && scan.is_text(i) && is_like_code(scan.text(i)),
            }
        };
        let is_code = |comment: &&Comment| {
            let text = &scan.source[comment.start..comment.end];
            scan.count(1 + text.len() / BYTES);
            text.starts_with("<!--") || is_page && (text.contains("</") || text.contains("/>"))
        };
        let comments = scan.comments.iter().filter(is_code);
        self.lines = comments.map(|comment| comment.next).collect();
        self.lines.extend((0..all).filter(is_line));
        self.lines.sort_unstable();
    }
}

fn is_like_code(text: &str) -> bool {
    LIKE_CODE.iter().any(|part| text.contains(part))
}

/// `a++ / b; return; c / d` has no pattern, and `} /'/.test(a)` has one.
fn is_doubtful_slash(scan: &Scan, i: usize) -> bool {
    let before = scan.before(i);
    let is_pattern = scan.is_text(i) && scan.text(i).starts_with('/');
    if is_pattern {
        let is_member = i > 1 && scan.code(i - 2) == ".";
        let is_word = BEFORE_PATTERN.contains(&before) && !is_member;
        // `a! / b` of TypeScript, and the arrow of `a => /b/`
        let is_not = before == "!" && !ends_value(scan, i - 1);
        let is_arrow = before == ">" && i > 1 && scan.code(i - 2) == "=";
        let is_start = matches!(
            before,
            "(" | "," | "=" | ":" | "[" | "&" | "|" | "?" | "{" | ";"
        );
        return !(is_word || is_not || is_arrow || is_start || i == 0);
    }
    let is_tag = before == "<" || scan.code(i + 1) == ">";
    scan.code(i) == "/" && !is_tag && !ends_value(scan, i)
}

/// Whether a value ends before a token.
fn ends_value(scan: &Scan, i: usize) -> bool {
    let is_value =
        |i: usize| scan.is_word(i) || scan.is_text(i) || matches!(scan.code(i), ")" | "]");
    i.checked_sub(1).is_some_and(is_value)
}

/// Whether both tags stand in the same round or square bracket, as in `render(<p>Pay</p>)`.
/// Then no statement of the test can be between them.
fn is_in_brackets(scan: &Scan, end: usize) -> bool {
    let is_wrapped = scan
        .outer(end)
        .is_some_and(|open| matches!(scan.code(open), "(" | "["));
    let name = scan.code(end + 2);
    let mut before = std::iter::successors(back(scan, end), |&i| back(scan, i)).take(MAX_BETWEEN);
    is_wrapped && before.any(|i| scan.code(i) == "<" && scan.code(i + 1) == name)
}

/// `f"{cards["visa"]}"` is one text, but looks like two with a word between them.
fn touches_another(scan: &Scan, i: usize) -> bool {
    let is_prefix = |word: &str| {
        let is_known = |c: char| matches!(c.to_ascii_lowercase(), 'b' | 'f' | 'r' | 't' | 'u');
        word.len() <= 2 && word.chars().all(is_known)
    };
    let end = |i: usize| scan.tokens.get(i).map(|token| token.end);
    let start = |i: usize| scan.tokens.get(i).map(|token| token.start);
    let before = i.checked_sub(1).filter(|&before| end(before) == start(i));
    let after = (end(i) == start(i + 1)).then_some(i + 1);
    before.is_some_and(|i| scan.is_text(i) || scan.is_word(i) && !is_prefix(scan.code(i)))
        || after.is_some_and(|i| scan.is_text(i) || scan.is_word(i))
}
