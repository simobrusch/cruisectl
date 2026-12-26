//! Calls of the functions that make tests in JavaScript.

use super::WeakKind;
use super::aliases::Aliases;
use super::collector::Collector;
use super::given_skip::{given_skip, skips};
use super::leaves::leaves_early;
use super::reading::{ALL_RULES, About, Mark, name_of};
use super::scan::{Lost, MAX_PLAIN, Scan, without_quotes};
use super::statements::{Fixed, fixed, statements};

/// How many options of a test are read.
pub(super) const MAX_OPTIONS: usize = 50;

/// How many tokens the types of a call can have.
const MAX_TYPES: usize = 64;

/// What a test function is called with, such as `it.skip.each([1])('pays', ...)`.
pub(super) struct Call<'a> {
    at: usize,
    pub base: Base,
    /// The words behind the dots, each with its token.
    pub words: Vec<(&'a str, usize)>,
    /// The condition of `skipIf` or `runIf`.
    pub condition: Option<(usize, usize)>,
    pub args: Option<usize>,
    /// What `each` is given.
    pub table: Option<(usize, usize)>,
    /// Whether a word is worked out only when the test runs.
    is_computed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Base {
    Test,
    Group,
    /// `xit`: like `it.skip`.
    SkippedTest,
    SkippedGroup,
    OnlyTest,
    OnlyGroup,
    /// What a running test is given, to skip itself.
    Running,
}

impl Base {
    pub(super) fn of(word: &str) -> Option<Self> {
        Some(match word {
            "it" | "test" | "specify" => Self::Test,
            "describe" | "suite" => Self::Group,
            "xit" | "xtest" | "xspecify" => Self::SkippedTest,
            "xdescribe" | "xcontext" => Self::SkippedGroup,
            "fit" => Self::OnlyTest,
            "fdescribe" | "fcontext" => Self::OnlyGroup,
            "this" | "t" | "ctx" | "context" => Self::Running,
            _ => return None,
        })
    }
}

pub(super) const SKIPS: [&str; 9] = [
    "skip", "todo", "fixme", "skipIf", "runIf", "fails", "failing", "fail", "if",
];
/// Words that take a table or a condition before the arguments of the test.
const TAKE_ARGS_FIRST: [&str; 5] = ["each", "for", "skipIf", "runIf", "if"];
const HARMLESS: [&str; 9] = [
    "each",
    "for",
    "concurrent",
    "sequential",
    "serial",
    "parallel",
    "slow",
    "only",
    "describe",
];

impl<'a> Call<'a> {
    pub(super) fn at(scan: &Scan<'a>, at: usize, aliases: &Aliases<'a>) -> Option<Self> {
        if scan.before(at) == "." || aliases.is_defined_at(at) {
            return None;
        }
        let alias = aliases.get(scan.code(at));
        let base = alias.map_or_else(|| Base::of(scan.code(at)), |alias| Some(alias.base))?;
        let mut call = Self {
            at,
            base,
            words: alias.map_or_else(Vec::new, |alias| alias.words.clone()),
            condition: alias.and_then(|alias| alias.condition),
            args: None,
            table: None,
            is_computed: false,
        };
        call.follow(scan);
        (call.base != Base::Running || call.skips_itself(scan)).then_some(call)
    }

    /// `t.skip()`, but not `query.skip(10)`.
    fn skips_itself(&self, scan: &Scan) -> bool {
        let first = self.args.map_or("", |open| scan.code(open + 1));
        self.words.first().is_some_and(|(word, _)| *word == "skip")
            && self.args.is_some()
            && !first.starts_with(|c: char| c.is_ascii_digit())
    }

    /// A call that only a file with tests has: `it("...", ...)`. Many things
    /// are called `test`, so that is not enough.
    pub(super) fn shows_tests(&self, scan: &Scan) -> bool {
        let is_clear = !matches!(self.base, Base::Running) && scan.code(self.at) != "test";
        let Some(open) = self.args.filter(|_| is_clear) else {
            return false;
        };
        self.is_known() && scan.is_text(open + 1) && scan.code(open + 2) == ","
    }

    fn follow(&mut self, scan: &Scan<'a>) {
        let mut i = self.at + 1;
        // How many words already have their arguments.
        let mut served = self.words.len();
        loop {
            if let Some(end) = behind_types(scan, i) {
                i = end;
            }
            let last = self.words.last().map_or("", |(word, _)| word);
            match scan.code(i) {
                "?" if scan.code(i + 1) == "." => i += 1,
                "." if scan.is_word(i + 1) => {
                    self.words.push((scan.code(i + 1), i + 1));
                    i += 2;
                }
                "[" if scan.is_text(i + 1) && scan.code(i + 2) == "]" => {
                    let quotes = ['\'', '"', '`'];
                    self.words
                        .push((scan.text(i + 1).trim_matches(quotes), i + 1));
                    i += 3;
                }
                "[" => {
                    self.is_computed = scan.code(scan.skip(i)) == "(";
                    return;
                }
                "(" if TAKE_ARGS_FIRST.contains(&last) && served < self.words.len() => {
                    served = self.words.len();
                    if last.ends_with("If") || last == "if" {
                        self.condition = Some(scan.inside(i));
                    } else {
                        self.table = Some(scan.inside(i));
                    }
                    i = scan.skip(i);
                }
                "(" => {
                    self.args = Some(i);
                    return;
                }
                _ if scan.text(i).starts_with('`') && last == "each" => {
                    served = self.words.len();
                    i = behind_template(scan, i);
                }
                _ => return,
            }
        }
    }

    pub(super) fn judge(&self, found: &mut Collector, scan: &Scan) -> Result<(), Lost> {
        if self.is_computed {
            return Err(Lost {
                line: scan.line(self.at),
                why: "a test is chosen by a name that is worked out only when it runs",
            });
        }
        let parts = self.args.map_or_else(Vec::new, |open| {
            let (from, to) = scan.inside(open);
            scan.parts(from, to)
        });
        let is_named = parts.first().is_some_and(|(from, _)| scan.is_text(*from));
        self.modifiers(found, scan, &parts, is_named);
        if self.makes_names(scan, &parts) {
            let end = parts.last().map_or(self.at, |last| last.1);
            found.reading.made.push((self.at, end));
        }
        let Some((name, rest)) = parts.split_first() else {
            return Ok(());
        };
        if self.is_group() {
            let title = without_quotes(scan.slice(name.0, name.1));
            found.group(title, body(scan, rest));
            if let Some((from, to)) = body(scan, rest)
                && found.may_read(to - from)
                && let Some(early) = leaves_early(scan, &statements(scan, from, to))
            {
                found.dead(early.to, to);
            }
        } else if self.is_test(scan, &parts, is_named) {
            let end = parts.last().map_or(name.1, |last| last.1);
            let name = without_quotes(scan.slice(name.0, name.1));
            let code = body(scan, rest);
            found.test(name, scan.line(self.at), (self.at, end), code);
            if let Some(skip) = given_skip(scan, rest)
                && let Some(code) = code
                && found.may_read(code.1 - code.0)
            {
                skips(found, scan, code, skip);
            }
        }
        Ok(())
    }

    pub(super) fn is_group(&self) -> bool {
        matches!(
            self.base,
            Base::Group | Base::SkippedGroup | Base::OnlyGroup
        ) || self.words.iter().any(|(word, _)| *word == "describe")
    }

    /// Whether only a run shows the name of the test: it is no plain text, or a
    /// table fills it.
    fn makes_names(&self, scan: &Scan, parts: &[(usize, usize)]) -> bool {
        let is_known = |(word, _): &(&str, usize)| HARMLESS.contains(word) || SKIPS.contains(word);
        let is_plain = |(from, to): &(usize, usize)| from + 1 == *to && scan.is_text(*from);
        let has_table = self.words.iter().any(|it| matches!(it.0, "each" | "for"));
        !self.is_group()
            && self.base != Base::Running
            && self.words.iter().all(is_known)
            && parts.len() > 1
            && (has_table || !is_plain(&parts[0]))
    }

    /// Whether all its words are known here.
    pub(super) fn is_known(&self) -> bool {
        let is_known = |(word, _): &(&str, usize)| HARMLESS.contains(word) || SKIPS.contains(word);
        self.words.iter().all(is_known)
    }

    fn is_test(&self, scan: &Scan, parts: &[(usize, usize)], is_named: bool) -> bool {
        let is_skipped = self.words.iter().any(|(word, _)| SKIPS.contains(word));
        !self.is_group()
            && self.base != Base::Running
            && self.is_known()
            && if is_skipped {
                is_named
            } else {
                parts.len() > 1 && (is_named || scan.code(self.at) != "test")
            }
    }

    /// Finds out whether it skips itself or the others.
    fn modifiers(
        &self,
        found: &mut Collector,
        scan: &Scan,
        parts: &[(usize, usize)],
        is_named: bool,
    ) {
        let name = parts
            .first()
            .filter(|_| is_named)
            .map(|(from, to)| name_of(without_quotes(scan.slice(*from, *to))));
        let about = match name {
            Some(name) if self.is_group() => About::Code(format!("describe {name}").into()),
            Some(name) => About::Test(name),
            None => About::File,
        };
        let is_loose = about == About::File;
        let end = self.args.map_or(self.at + 1, |open| open + 2);
        let text = scan.slice(self.at, end);
        let mark =
            |kind, tool| Mark::new(kind, tool, scan.line(self.at), text).about(about.clone());
        let mut marks = Vec::new();
        match self.base {
            Base::SkippedTest | Base::SkippedGroup if is_named => {
                marks.push(mark(WeakKind::TestSkipped, "skip"));
            }
            Base::OnlyTest | Base::OnlyGroup if is_named && parts.len() > 1 => {
                marks.push(mark(WeakKind::OnlySomeTests, "only"));
            }
            _ => {}
        }
        for (word, _) in &self.words {
            if *word == "only" {
                marks.push(mark(WeakKind::OnlySomeTests, "only"));
            } else if SKIPS.contains(word) {
                // Conditions can lie in each other, and each is read.
                let read = self.condition.or(parts.first().copied());
                let read = read.map_or(0, |(from, to)| to.saturating_sub(from));
                if !is_named && !found.may_read(read.min(MAX_PLAIN)) {
                    return;
                }
                let rule = self.rule(scan, parts, is_named);
                let tool = if word.starts_with("fail") {
                    "fails"
                } else {
                    "skip"
                };
                marks.push(mark(WeakKind::TestSkipped, tool).with_rule(&rule));
                break;
            }
        }
        for option in parts.iter().skip(1) {
            marks.extend(
                options(scan, *option)
                    .into_iter()
                    .map(|it| it.about(about.clone())),
            );
        }
        if self.table.is_some_and(|table| is_empty(scan, table)) {
            marks.push(mark(WeakKind::TestSkipped, "cases"));
        }
        let range = self
            .args
            .filter(|_| self.is_group())
            .map(|open| scan.inside(open));
        for mark in marks {
            let mark = mark.at(self.at).with_range(range);
            if is_loose {
                found.mark_inside(self.at, mark);
            } else {
                found.mark(mark);
            }
        }
    }

    /// When it is skipped: the condition, or what is around `test.skip()`.
    fn rule(&self, scan: &Scan, parts: &[(usize, usize)], is_named: bool) -> String {
        if let Some((from, to)) = self.condition {
            return scan.plain(from, to);
        }
        match parts.first() {
            Some((from, to)) if !is_named => scan.plain(*from, *to),
            _ => scan
                .condition_around(self.at)
                .filter(|_| !is_named)
                .unwrap_or_else(|| ALL_RULES.into()),
        }
    }
}

/// The bracket behind the types of a call: `each<Card>(...)`.
fn behind_types(scan: &Scan, start: usize) -> Option<usize> {
    if scan.code(start) != "<" {
        return None;
    }
    let mut depth = 0;
    for i in start..start + MAX_TYPES {
        match scan.code(i) {
            "<" => depth += 1,
            // `(card: Card) => void`
            ">" if scan.before(i) != "=" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(i + 1).filter(|&end| scan.code(end) == "(");
        }
    }
    None
}

/// A template is one text, or several with code between them.
fn behind_template(scan: &Scan, from: usize) -> usize {
    let mut i = from + 1;
    while scan.code(i) == "{" && scan.is_text(scan.skip(i)) {
        i = scan.skip(i) + 1;
    }
    i
}

/// The code of the function among the arguments, or else all of them.
fn body(scan: &Scan, args: &[(usize, usize)]) -> Option<(usize, usize)> {
    let whole = (args.first()?.0, args.last()?.1);
    let of_function = |(from, to): &(usize, usize)| {
        let on_level = std::iter::successors(Some(*from), |&i| Some(scan.skip(i)));
        let start = usize::from(scan.code(*from) == "async");
        let is_function = scan.code(from + start) == "function";
        let mut rest = on_level.take_while(|i| i < to);
        rest.find_map(|i| match scan.code(i) {
            "{" if is_function && i > *from => Some(scan.inside(i)),
            "=" if scan.code(i + 1) == ">" => Some(match scan.code(i + 2) {
                "{" => scan.inside(i + 2),
                _ => (i + 2, *to),
            }),
            _ => None,
        })
    };
    Some(args.iter().find_map(of_function).unwrap_or(whole))
}

/// `{ skip: true }`
fn options(scan: &Scan, (from, to): (usize, usize)) -> Vec<Mark> {
    if scan.code(from) != "{" || scan.skip(from) != to {
        return Vec::new();
    }
    let (from, to) = scan.inside(from);
    let quotes = ['\'', '"', '`'];
    let option = |(from, to): (usize, usize)| {
        let (kind, tool) = match scan.text(from).trim_matches(quotes) {
            "skip" | "todo" => (WeakKind::TestSkipped, "skip"),
            "fails" => (WeakKind::TestSkipped, "fails"),
            "only" => (WeakKind::OnlySomeTests, "only"),
            _ => return None,
        };
        let value = if from + 1 == to {
            (from, to)
        } else if scan.code(from + 1) == ":" {
            (from + 2, to)
        } else {
            return None;
        };
        let rule = match fixed(scan, value.0, value.1) {
            Some(Fixed::False) => return None,
            Some(_) => ALL_RULES.into(),
            None => scan.plain(value.0, value.1),
        };
        let mark = Mark::new(kind, tool, scan.line(from), scan.slice(from, to));
        Some(mark.with_rule(&rule))
    };
    let options = scan.parts(from, to).into_iter();
    options.take(MAX_OPTIONS).filter_map(option).collect()
}

/// `[]`
pub(super) fn is_empty(scan: &Scan, (from, to): (usize, usize)) -> bool {
    from + 2 == to && scan.partner(from) == Some(from + 1)
}
