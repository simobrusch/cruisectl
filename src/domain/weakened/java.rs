//! What weakens checks in Java.

use super::WeakKind;
use super::collector::Collector;
use super::comments::{Marker, Reach, Rules, lines, marks_in};
use super::java_annotation::Annotation;
use super::names::{is_folder_of_tests, parts};
use super::reading::{
    ALL_RULES, About, Effect, Language, Mark, Place, Reading, Start, extension, file_name, folders,
};
use super::scan::{Lost, Scan, Tongue};

pub(super) struct Java;

/// How many parts can stand between `class` and its code.
const MAX_HEAD: usize = 200;

const LINT_OFF: [Marker; 5] = [
    lint("CHECKSTYLE:OFF", Reach::Rest),
    lint("CHECKSTYLE.OFF", Reach::Rest),
    lint("CHECKSTYLE:ON", Reach::End),
    lint("CHECKSTYLE.ON", Reach::End),
    lint("CHECKSTYLE.SUPPRESS", Reach::Line),
];

const fn lint(start: &'static str, reach: Reach) -> Marker {
    Marker {
        start,
        kind: WeakKind::LintOff,
        tool: "checkstyle",
        reach,
        rules: Rules::Marked,
    }
}

impl Language for Java {
    fn tongue(&self) -> Tongue {
        Tongue::Java
    }

    fn reads(&self, path: &str) -> bool {
        extension(path) == "java"
    }

    /// The names are those that Maven looks for.
    fn place(&self, path: &str) -> Place {
        let folders: Vec<&str> = folders(path).collect();
        // From the last folder to the first: `src/main`.
        if folders.windows(2).any(|pair| pair == ["main", "src"]) {
            return Place::Elsewhere;
        }
        let in_tests = folders.iter().any(|part| is_folder_of_tests(part));
        let parts = parts(file_name(path).trim_end_matches(".java"));
        let is_named = parts
            .first()
            .is_some_and(|part| matches!(*part, "Test" | "IT"))
            || matches!(parts[..], [.., "Test" | "Tests" | "IT"])
            || matches!(parts[..], [.., "Test" | "IT", "Case"]);
        match (is_named, in_tests) {
            (true, true) => Place::TestName,
            (true, false) | (false, true) => Place::TestFolder,
            (false, false) => Place::Elsewhere,
        }
    }

    fn read(&self, scan: &Scan, path: &str) -> Result<Reading, Lost> {
        if let Some(lost) = scan.unbalanced {
            return Err(lost);
        }
        let mut found = Collector::new(scan, is_assertion);
        comments(&mut found, scan);
        let is_place = self.place(path) != Place::Elsewhere;
        let is_old = is_place && (0..scan.tokens.len()).any(|i| scan.code(i) == "TestCase");
        let skips = code(&mut found, scan, is_old);
        if is_place || !found.reading.tests.is_empty() {
            for mark in skips {
                found.mark(mark);
            }
            for i in 0..scan.tokens.len() {
                assumption(&mut found, scan, i);
            }
        }
        found.finish()
    }
}

fn comments(found: &mut Collector, scan: &Scan) {
    for comment in &scan.comments {
        for (line, piece) in lines(scan.source, comment) {
            marks_in(found, piece, &LINT_OFF, comment, line);
            for (word, tool) in [("NOSONAR", "sonar"), ("NOPMD", "pmd")] {
                if piece.contains(word) {
                    let mark = Mark::new(WeakKind::LintOff, tool, line, piece);
                    let place = About::Code(scan.place_of(comment));
                    let start = Start::Line(scan.start_beside(comment));
                    found.mark(mark.about(place).at(comment.next).starting(start));
                }
            }
        }
    }
}

/// Words before a name that decide whether `JUnit` runs it.
#[derive(Clone, Copy, Default)]
struct Modifiers {
    is_private: bool,
    is_static: bool,
    is_abstract: bool,
}

impl Modifiers {
    fn with(self, word: &str) -> Self {
        Self {
            is_private: self.is_private || word == "private",
            is_static: self.is_static || word == "static",
            is_abstract: self.is_abstract || word == "abstract",
        }
    }
}

struct Item {
    start: usize,
    /// The bracket behind a method's name, or the word `class`.
    at: usize,
    is_type: bool,
    is_method: bool,
    modifiers: Modifiers,
}

/// A class whose code goes up to a token.
struct Class {
    end: usize,
    /// Whether `JUnit` looks into it. It leaves out inner classes without
    /// `@Nested`.
    is_run: bool,
}

struct Walk<'a, 'b> {
    found: &'b mut Collector<'a>,
    scan: &'a Scan<'a>,
    /// Whether this is `JUnit` 3, where the name makes a test.
    is_old: bool,
    classes: Vec<Class>,
    skips: Vec<Mark>,
}

/// Walks through the code and gives the annotations to what they stand before.
/// The marks for tests come back, for they only count in some files.
fn code<'a>(found: &mut Collector<'a>, scan: &'a Scan<'a>, is_old: bool) -> Vec<Mark> {
    let mut walk = Walk {
        found,
        scan,
        is_old,
        classes: Vec::new(),
        skips: Vec::new(),
    };
    let mut waiting: Vec<Annotation> = Vec::new();
    // The first token behind the annotations.
    let mut start = None;
    let mut modifiers = Modifiers::default();
    let mut i = 0;
    while i < scan.tokens.len() {
        if let Some(annotation) = Annotation::at(scan, i) {
            i = annotation.span.1;
            waiting.push(annotation);
            continue;
        }
        let word = scan.code(i);
        let is_type = matches!(word, "class" | "interface" | "enum" | "record")
            && scan.is_word(i + 1)
            && scan.before(i) != ".";
        let is_method = word == "(" && i > 0 && scan.is_word(i - 1);
        if !waiting.is_empty() && start.is_none() {
            start = Some(i);
        }
        modifiers = modifiers.with(word);
        if is_type || is_method || matches!(word, "{" | "}" | ";" | "=") {
            let item = Item {
                start: start.unwrap_or(i),
                at: i,
                is_type,
                is_method,
                modifiers,
            };
            walk.item(&item, &waiting);
            waiting.clear();
            start = None;
            modifiers = Modifiers::default();
        }
        i += 1;
    }
    walk.skips
}

impl Walk<'_, '_> {
    fn item(&mut self, item: &Item, annotations: &[Annotation]) {
        let scan = self.scan;
        if !annotations.is_empty() {
            let place = About::Code(scan.place_at(item.start));
            for annotation in annotations {
                for mark in annotation.lints(scan) {
                    let mark = mark.starting(Start::Item(item.start));
                    self.found.mark(mark.about(place.clone()));
                }
            }
        }
        if item.is_type {
            self.class(item, annotations);
        } else if item.is_method {
            self.method(item, annotations);
        }
    }

    fn class(&mut self, item: &Item, annotations: &[Annotation]) {
        let scan = self.scan;
        while self.classes.pop_if(|class| class.end <= item.at).is_some() {}
        let open = (item.at..scan.tokens.len())
            .take(MAX_HEAD)
            .find(|&i| scan.code(i) == "{");
        let Some((from, end)) = open.map(|open| scan.inside(open)) else {
            return;
        };
        let around = self.classes.last();
        let is_nested = annotations.iter().any(|it| it.name == "Nested");
        // An enum or a record in a class needs no `static`.
        let is_inner = around.is_some()
            && scan.code(item.at) == "class"
            && !item.modifiers.is_static
            && !is_nested;
        let is_run = !is_inner && around.is_none_or(|class| class.is_run);
        self.classes.push(Class { end, is_run });
        let about = About::Code(format!("class {}", scan.code(item.at + 1)).into());
        let mut marks: Vec<Mark> = annotations.iter().filter_map(|it| it.skip(scan)).collect();
        if item.modifiers.is_abstract {
            let text = scan.slice(item.start.min(item.at), item.at + 2);
            let mark = Mark::new(WeakKind::TestSkipped, "abstract", scan.line(item.at), text);
            marks.push(mark.with_effect(Effect::WeakensOldTests));
        }
        let range = Some((from, end));
        self.found.group(scan.code(item.at + 1), range);
        let marks = marks.into_iter();
        self.skips
            .extend(marks.map(|mark| mark.about(about.clone()).at(item.at).with_range(range)));
    }

    fn method(&mut self, item: &Item, annotations: &[Annotation]) {
        let scan = self.scan;
        let name = scan.code(item.at - 1);
        let is_marked = annotations.iter().any(Annotation::is_test);
        let is_named =
            self.is_old && name.starts_with("test") && scan.before(item.at - 1) == "void";
        if !is_marked && !is_named {
            return;
        }
        while self.classes.pop_if(|class| class.end <= item.at).is_some() {}
        let is_run = self.classes.last().is_none_or(|class| class.is_run);
        if item.modifiers.is_private || item.modifiers.is_static || !is_run {
            return;
        }
        let open = behind_throws(scan, scan.skip(item.at));
        let body = open.map(|open| scan.inside(open));
        let end = body.map_or(item.at, |(_, end)| end);
        self.found
            .test(name, scan.line(item.at), (item.at - 1, end), body);
        if annotations.iter().any(|it| it.name == "TestFactory") {
            self.found.reading.made.push((item.at - 1, end));
        }
        let about = About::Test(name.into());
        let marks = annotations.iter().filter_map(|it| it.skip(scan));
        self.skips
            .extend(marks.map(|mark| mark.about(about.clone()).at(item.at - 1)));
    }
}

/// The brace after `throws A, B`.
pub(super) fn behind_throws(scan: &Scan, from: usize) -> Option<usize> {
    let mut i = from;
    while scan.is_word(i) || matches!(scan.code(i), "," | ".") {
        i += 1;
    }
    (scan.code(i) == "{").then_some(i)
}

/// `assumeTrue(x)`, `Assumptions.abort()`, `throw new TestAbortedException()`
fn assumption(found: &mut Collector, scan: &Scan, i: usize) {
    if scan.code(i + 1) != "(" {
        return;
    }
    let word = scan.code(i);
    let (from, to) = scan.inside(i + 1);
    let owner = i.checked_sub(2).map_or("", |i| scan.code(i));
    // `abort()` through a static import, but not `connection.abort()`.
    let is_own = match scan.before(i) {
        "." => owner == "Assumptions",
        before => matches!(before, ";" | "{" | "}" | ")" | "else" | ">"),
    };
    let aborts = word == "abort" && is_own
        || matches!(
            word,
            "TestAbortedException" | "AssumptionViolatedException" | "SkipException"
        ) && scan.before(i) == "new";
    let rule = if word.starts_with("assume") || word == "assumingThat" {
        scan.plain(from, to)
    } else if aborts {
        scan.condition_around(i).unwrap_or_else(|| ALL_RULES.into())
    } else {
        return;
    };
    let text = scan.slice(i, to + 1);
    let mark = Mark::new(WeakKind::TestSkipped, "assume", scan.line(i), text);
    found.mark_inside(i, mark.with_rule(&rule));
}

pub(super) fn is_assertion(scan: &Scan, i: usize) -> bool {
    let word = scan.code(i);
    scan.code(i + 1) == "("
        && (word.starts_with("assert")
            || matches!(word, "verify" | "fail" | "expectThrows")
            || word == "then" && is_bdd(scan, i))
}

/// `then(a).isEqualTo(b)` and `BDDAssertions.then(a)`, but not the one behind
/// any other dot, which goes on with some work.
fn is_bdd(scan: &Scan, i: usize) -> bool {
    scan.before(i) != "." || i > 1 && scan.code(i - 2).starts_with("BDD")
}
