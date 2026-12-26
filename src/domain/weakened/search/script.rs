//! Whether a test of JavaScript surely runs.

use std::collections::HashSet;

use super::super::aliases::Aliases;
use super::super::call::{Base, Call, SKIPS, is_empty};
use super::super::given_skip::given_skip;
use super::super::leaves::leaves_early;
use super::super::scan::{Scan, without_quotes};
use super::super::statements::statements;
use super::early::Early;
use super::functions::{Callee, Function, function};
use super::place::{Around, around};
use super::runs::{MAX_DEPTH, MAX_SKIPS, Range, Runs, TOO_DEEP, TOO_MANY, condition, on_level};
use super::script_names::redefined;

/// How many skips outside of tests are looked at.
const MAX_LOOSE: usize = 64;

/// Functions of other libraries that make tests.
const TESTS: [&str; 7] = [
    "test",
    "it",
    "specify",
    "scenario",
    "Scenario",
    "example",
    "testAsync",
];
/// Functions that take a name and a function, and are no tests.
const NO_TESTS: [&str; 22] = [
    "describe",
    "suite",
    "context",
    "xdescribe",
    "fdescribe",
    "xcontext",
    "fcontext",
    "group",
    "step",
    "beforeEach",
    "afterEach",
    "beforeAll",
    "afterAll",
    "before",
    "after",
    "mock",
    "doMock",
    "require",
    "import",
    "on",
    "once",
    "addEventListener",
];
/// Functions that call the one they are given for each value.
const LOOPS: [&str; 2] = ["forEach", "map"];
/// Functions of Angular that give back the test they are given.
const WRAPPERS: [&str; 2] = ["fakeAsync", "waitForAsync"];
/// Options that keep no test from running.
const OPTIONS: [&str; 13] = [
    "timeout",
    "retry",
    "repeats",
    "concurrent",
    "concurrency",
    "sequential",
    "signal",
    "plan",
    "only",
    "tag",
    "tags",
    "annotation",
    "meta",
];

/// Usual names for what a test is given by its runner.
const USUAL: [&str; 5] = ["this", "t", "ctx", "context", "testInfo"];

const ELSEWHERE: Runs = Runs::Unknown("its code or its options are somewhere else");
const IN_FUNCTION: Runs = Runs::Unknown("it is in a function that something else has to call");
const IN_OTHER: Runs = Runs::Unknown("it is in code that isn't known here");
const LATER: Runs = Runs::Unknown("the function around it may end too late, or never run");
const IN_TEST: Runs = Runs::Unknown("it is inside of another test");
const OTHER_CALL: Runs = Runs::Unknown("a function that isn't known here may make a test of it");
const OTHER_NAME: Runs = Runs::Unknown("the file gives the function that makes it another meaning");
const NO_CODE: Runs = Runs::Unknown("it has no code");
const GENERATOR: Runs = Runs::Unknown("its function is a generator, so it may not run");
const NO_VALUE: Runs = Runs::Unknown("its table may be empty");
const IN_LOOP: Runs = Runs::Unknown("a loop skips it");
const ENDS: Runs = Runs::Unknown("the file may end before it");
const ALONE: Runs = Runs::Unknown("another test of the file runs alone");
const GIVEN_AWAY: Runs = Runs::Unknown("its skip is given to something else");
const SKIPS_MANY: Runs = Runs::Unknown("the file has too many skips");

pub(super) struct Script<'a> {
    scan: &'a Scan<'a>,
    aliases: Aliases<'a>,
    early: Early<'a>,
    redefined: HashSet<&'a str>,
    /// Calls such as `test.skip()`, for all that is around them.
    loose: Vec<Loose>,
    /// Where the file may end while it is read: `process.exit()`.
    end: usize,
    /// Whether some test runs alone, with `only`.
    has_only: bool,
}

/// A function that is given to a test.
struct Given {
    part: Range,
    function: Function,
}

struct Loose {
    /// The tests in this code are skipped.
    scope: Range,
    runs: Runs,
}

impl<'a> Script<'a> {
    pub(super) fn new(scan: &'a Scan<'a>) -> Self {
        let aliases = Aliases::of(scan);
        let mut script = Self {
            redefined: redefined(scan, &aliases),
            scan,
            aliases,
            early: Early::new(scan),
            loose: Vec::new(),
            end: end(scan),
            has_only: false,
        };
        script.loose = script.loose();
        let is_only = |i: usize| scan.code(i) == "only" && scan.before(i) == ".";
        let mut words = (2..scan.tokens.len()).filter(|i| is_only(*i));
        script.has_only = words.any(|i| script.call(i - 2).is_some());
        script
    }

    /// Whether this text is the name of a group, or of something that is known.
    pub(super) fn is_title(&self, name: usize) -> bool {
        let open = self.scan.outer(name);
        let callee = open.and_then(|open| Callee::of(self.scan, open));
        callee.is_some_and(|callee| {
            let last = callee.last();
            NO_TESTS.contains(&last)
                || TESTS.contains(&last)
                || self.call(callee.start).is_some_and(|call| call.is_known())
        })
    }

    fn call(&self, at: usize) -> Option<Call<'a>> {
        Call::at(self.scan, at, &self.aliases)
    }

    fn parts(&self, open: usize) -> Vec<Range> {
        let (from, to) = self.scan.inside(open);
        self.scan.parts(from, to)
    }

    /// The texts and names that a call takes for the name of something.
    pub(super) fn names(&self) -> Vec<(String, usize)> {
        let scan = self.scan;
        let name = |i: usize| {
            let open = scan.outer(i)?;
            let is_title = scan.is_text(i)
                && scan.code(open) == "("
                && open + 1 == i
                && matches!(scan.code(i + 1), "," | ")");
            let is_option = scan.is_text(i)
                && scan.code(open) == "{"
                && matches!(without_quotes(scan.text(i - 2)), "name" | "title")
                && scan.before(open) == "(";
            // `test(function pays() { ... })`
            let is_function =
                scan.is_word(i) && scan.before(i) == "function" && !scan.is_text(open + 1);
            if is_title || is_option {
                Some((super::said(scan, i), i))
            } else {
                is_function.then(|| (scan.code(i).to_string(), i))
            }
        };
        (0..scan.tokens.len()).filter_map(name).collect()
    }

    /// Whether the call with this name makes a test, and whether that runs. The token
    /// is where it starts.
    pub(super) fn judge(&self, name: usize) -> Option<(usize, Runs)> {
        let scan = self.scan;
        let mut open = scan.outer(name)?;
        let is_title = scan.is_text(name) && scan.code(open) == "(";
        if scan.code(open) == "{" {
            open = scan.outer(open)?;
        }
        let callee = Callee::of(scan, open)?;
        let start = callee.start;
        let parts = self.parts(open);
        let is_of_tests = TESTS.contains(&callee.last());
        if !is_title {
            return is_of_tests.then_some((start, OTHER_CALL));
        }
        let call = self.call(start).filter(|call| call.args == Some(open));
        let call = call.filter(|call| call.base != Base::Running);
        if NO_TESTS.contains(&callee.last()) || call.as_ref().is_some_and(Call::is_group) {
            return None;
        }
        if let Some(call) = call.filter(Call::is_known) {
            let place = self.place(start);
            let own = || {
                self.meaning(start)
                    .and(self.own(&call, &parts))
                    .and(self.read(&call, start))
            };
            let runs = || place.and(own()).and(self.skipped_around(start));
            return (place != Runs::Never).then(|| (start, runs()));
        }
        let has_code = parts
            .iter()
            .skip(1)
            .any(|part| function(scan, *part).is_some());
        let may_be = parts.len() > 1 && (has_code || is_of_tests || !self.is_in_test(start));
        may_be.then_some((start, OTHER_CALL))
    }

    /// Whether the runner gets to a test, and takes it along.
    fn read(&self, call: &Call, start: usize) -> Runs {
        let is_only = |call: &Call| call.words.iter().any(|(word, _)| *word == "only");
        if start > self.end {
            ENDS
        } else if self.has_only
            && !is_only(call)
            && !self.groups(start).iter().any(|(_, it)| is_only(it))
        {
            ALONE
        } else {
            Runs::Always
        }
    }

    /// The calls of the groups around a test, and where they start.
    fn groups(&self, start: usize) -> Vec<(usize, Call<'a>)> {
        let scan = self.scan;
        let around = std::iter::successors(scan.outer(start), |&i| scan.outer(i));
        let opens = around
            .take(MAX_DEPTH)
            .filter(|open| scan.code(*open) == "(");
        let groups = opens.filter_map(|open| {
            let at = Callee::of(scan, open)?.start;
            let call = self.call(at)?;
            (call.args == Some(open) && call.is_group()).then_some((at, call))
        });
        groups.collect()
    }

    /// Whether the function of this name is the one of a library.
    fn meaning(&self, start: usize) -> Runs {
        if self.redefined.contains(self.scan.code(start)) {
            OTHER_NAME
        } else {
            Runs::Always
        }
    }

    fn is_in_test(&self, start: usize) -> bool {
        let scan = self.scan;
        let around = std::iter::successors(scan.outer(start), |&i| scan.outer(i));
        let mut around = around.take(MAX_DEPTH);
        around.any(|open| {
            let callee = (scan.code(open) == "(").then(|| Callee::of(scan, open));
            let call = callee.flatten().and_then(|callee| self.call(callee.start));
            call.is_some_and(|call| call.args == Some(open) && !call.is_group())
        })
    }

    /// Whether the code around a call runs.
    fn place(&self, start: usize) -> Runs {
        let scan = self.scan;
        let mut runs = Runs::Always;
        let mut at = start;
        for _ in 0..MAX_DEPTH {
            let (reached, around) = around(scan, at, Runs::Always);
            runs = runs.and(reached.registered());
            let (open, code) = match around {
                Around::Nothing => return runs,
                Around::Given { open, code } => (open, code),
                Around::Called { .. } => return runs.and(IN_FUNCTION),
                Around::Block(_) => return runs.and(self.other(at)),
            };
            let Some(callee) = Callee::of(scan, open) else {
                return runs.and(IN_FUNCTION);
            };
            let early = statements(scan, code.0, code.1);
            if leaves_early(scan, &early).is_some_and(|early| early.to <= at) {
                return Runs::Never;
            }
            runs = runs.and(self.early.before(code, at, &|_| false));
            let call = self.call(callee.start);
            let call = call.filter(|call| call.args == Some(open) && call.base != Base::Running);
            let is_context = callee.words == ["context"] && scan.is_text(open + 1);
            // Nobody waits for the rest of `async () => { ... }`, or asks `function* () { ... }`
            // for values.
            let is_later = |(from, _): &Range| {
                let start = [0, 1].map(|next| scan.code(*from + next));
                start[0] == "async" || start == ["function", "*"]
            };
            if self.parts(open).iter().any(is_later) {
                runs = runs.and(LATER);
            }
            runs = runs.and(match call {
                Some(call) if call.is_group() => Runs::Always,
                Some(_) => return runs.and(IN_TEST),
                None if is_context => Runs::Always,
                None if LOOPS.contains(&callee.last()) => Runs::Always,
                None => return runs.and(IN_FUNCTION),
            });
            at = callee.start;
        }
        TOO_DEEP
    }

    /// What it means that some code is in braces that aren't known.
    fn other(&self, at: usize) -> Runs {
        let scan = self.scan;
        let open = scan.outer(at);
        if open.is_some_and(|open| scan.before(open) == ")") {
            IN_FUNCTION
        } else {
            IN_OTHER
        }
    }

    /// Whether the groups around a test, or something beside it, skip it.
    fn skipped_around(&self, start: usize) -> Runs {
        let groups = self.groups(start).into_iter().map(|(at, call)| {
            let parts = call.args.map(|open| self.parts(open)).unwrap_or_default();
            self.meaning(at).and(self.own(&call, &parts))
        });
        let is_around = |it: &&Loose| (it.scope.0..it.scope.1).contains(&start);
        let loose = self.loose.iter().filter(is_around).map(|it| it.runs);
        let many = if self.loose.len() < MAX_LOOSE {
            Runs::Always
        } else {
            SKIPS_MANY
        };
        Runs::all(groups.chain(loose)).and(many)
    }

    /// What the call of a test or a group says about itself: `it.skip`, a table, its
    /// options and its code.
    fn own(&self, call: &Call, parts: &[Range]) -> Runs {
        let scan = self.scan;
        let mut runs = match call.base {
            Base::SkippedTest | Base::SkippedGroup => return Runs::Never,
            _ => Runs::Always,
        };
        let is_choice = !call.words.iter().any(|(word, _)| takes_condition(word));
        for (word, _) in call.words.iter().filter(|(word, _)| SKIPS.contains(word)) {
            let asked = call.condition.map(|asked| condition(scan, asked));
            runs = runs.and(match (*word, asked) {
                // `const maybe = old ? it : it.skip`
                (_, Some(_)) if is_choice => Runs::Sometimes,
                ("skipIf", Some(asked)) => asked.not(),
                ("runIf" | "if", Some(asked)) => asked,
                _ => Runs::Never,
            });
        }
        if let Some(table) = call.table {
            runs = runs.and(self.table(table));
        }
        let mut has_code = false;
        let mut given = Vec::new();
        for &part in parts.iter().skip(1) {
            if let Some(code) = self.code(part) {
                has_code = true;
                given.push(code);
            } else {
                runs = runs.and(self.option(part));
            }
        }
        if call.is_group() {
            return runs;
        }
        if !has_code {
            return runs.and(if parts.len() > 1 { ELSEWHERE } else { NO_CODE });
        }
        let has_table = call
            .words
            .iter()
            .any(|(word, _)| matches!(*word, "each" | "for"));
        given
            .iter()
            .fold(runs, |runs, it| runs.and(self.skips(it, has_table)))
    }

    /// The function that a test is given.
    fn code(&self, part: Range) -> Option<Given> {
        let scan = self.scan;
        let (from, to) = part;
        let is_wrapped = WRAPPERS.contains(&scan.code(from)) && scan.skip(from + 1) == to;
        let part = if is_wrapped {
            scan.inside(from + 1)
        } else {
            part
        };
        function(scan, part).map(|function| Given { part, function })
    }

    fn table(&self, table: Range) -> Runs {
        let scan = self.scan;
        if is_empty(scan, table) {
            return Runs::Never;
        }
        // `const none = []`
        let (from, to) = table;
        let is_empty_one = |i: usize| {
            scan.code(i) == scan.code(from)
                && scan.code(i + 1) == "="
                && scan.partner(i + 2) == Some(i + 3)
        };
        let is_name = from + 1 == to && scan.is_word(from);
        if is_name && (0..scan.tokens.len()).any(is_empty_one) {
            NO_VALUE
        } else {
            Runs::Always
        }
    }

    /// `{ skip: true }`, or how long the test may take.
    fn option(&self, (from, to): Range) -> Runs {
        let scan = self.scan;
        if from + 1 == to && scan.is_word(from) {
            let is_constant = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
            let is_time = scan.code(from).chars().all(is_constant);
            return if is_time { Runs::Always } else { ELSEWHERE };
        }
        if scan.code(from) != "{" || scan.skip(from) != to {
            return ELSEWHERE;
        }
        let (from, to) = scan.inside(from);
        let option = |(from, to): Range| {
            let name = without_quotes(scan.text(from));
            let value = match scan.code(from + 1) {
                _ if from + 1 == to => (from, to),
                ":" => (from + 2, to),
                _ => return ELSEWHERE,
            };
            match name {
                "skip" | "todo" | "fails" => condition(scan, value).not(),
                _ if OPTIONS.contains(&name) => Runs::Always,
                _ => ELSEWHERE,
            }
        };
        Runs::all(scan.parts(from, to).into_iter().map(option))
    }

    /// Whether a test goes on to its end: it could skip itself or return too early.
    fn skips(&self, Given { part, function }: &Given, has_table: bool) -> Runs {
        let scan = self.scan;
        let (from, to) = function.code;
        if leaves_early(scan, &statements(scan, from, to)).is_some() {
            return Runs::Never;
        }
        let given = scan.parts(function.given.0, function.given.1);
        let given: HashSet<&str> = given.iter().map(|(from, _)| scan.code(*from)).collect();
        let is_new = |i: usize| matches!(scan.before(i), "const" | "let" | "var");
        let own: HashSet<&str> = (from..to)
            .filter(|i| is_new(*i))
            .map(|i| scan.code(i))
            .collect();
        let skip = given_skip(scan, &[*part]);
        // `function* () { ... }` only runs once somebody asks it for values.
        let head = part.0 + usize::from(scan.code(part.0) == "async");
        if scan.code(head) == "function" && scan.code(head + 1) == "*" {
            return GENERATOR;
        }
        let mut runs = if scan.before(from) == "{" {
            self.early.whole((from, to), &|_| false)
        } else {
            self.early.value((from, to), &|_| false)
        };
        let is_tester = |i: usize| {
            let owner = scan.code(i);
            given.contains(&owner) || USUAL.contains(&owner)
        };
        let mut count = 0;
        for i in from..to {
            let word = scan.code(i);
            if self.takes_skip(i, &is_tester) {
                return runs.and(GIVEN_AWAY);
            }
            let is_alone = scan.before(i) != ".";
            let start = if is_alone {
                let is_skip = skip == Some(word) || word == "pending";
                if !is_skip || scan.code(i + 1) != "(" || scan.before(i) == "function" {
                    continue;
                }
                i
            } else {
                if !matches!(word, "skip" | "todo" | "fixme" | "fail" | "failing") {
                    continue;
                }
                // `t.skip()` or `t?.skip()`
                let at = i.saturating_sub(2);
                let at = at.saturating_sub(usize::from(scan.code(at) == "?"));
                let owner = scan.code(at);
                let is_first = scan.before(at) != ".";
                let is_usual = USUAL.contains(&owner);
                let is_tester = is_tester(at);
                let is_own = is_first && !own.contains(owner);
                let of_library = self.call(at);
                let of_library = of_library.is_some_and(|it| it.base == Base::Test);
                if !is_own || !of_library && (!is_tester || word.starts_with("fail")) {
                    continue;
                }
                if is_tester && !is_usual && has_table {
                    return runs.and(Runs::Unknown("a value of its table has a skip"));
                }
                at
            };
            if scan.code(i + 1) != "(" {
                return runs.and(GIVEN_AWAY);
            }
            count += 1;
            if count > MAX_SKIPS {
                return runs.and(TOO_MANY);
            }
            runs = runs.and(self.skip((start, i + 1), function.code));
        }
        runs
    }

    /// Whether the skip of a test gets another name: `t['skip']`, `const { skip } = t`.
    fn takes_skip(&self, i: usize, is_tester: &impl Fn(usize) -> bool) -> bool {
        let scan = self.scan;
        if scan.is_text(i) {
            let is_key = scan.before(i) == "[" && scan.code(i + 1) == "]";
            return is_key
                && is_tester(i - 2)
                && matches!(without_quotes(scan.text(i)), "skip" | "todo" | "fixme");
        }
        if scan.code(i) != "skip" || !matches!(scan.before(i), "{" | ",") {
            return false;
        }
        let end = scan.outer(i).and_then(|open| scan.partner(open));
        end.is_some_and(|end| scan.code(end + 1) == "=" && is_tester(end + 2))
    }

    /// What a call such as `t.skip(old)` leaves of the test with this code.
    fn skip(&self, (start, open): (usize, usize), code: Range) -> Runs {
        let scan = self.scan;
        let parts = self.parts(open);
        let is_named = parts.len() > 1 && scan.is_text(parts[0].0);
        let is_number =
            |(from, _): &Range| scan.code(*from).starts_with(|c: char| c.is_ascii_digit());
        if is_named || parts.first().is_some_and(is_number) {
            // Another test, or `query.skip(10)`.
            return Runs::Always;
        }
        let asked = match parts.first() {
            Some(part) if function(scan, *part).is_some() => Runs::Sometimes,
            // Only a reason.
            Some((from, to)) if !(from + 1 == *to && scan.is_text(*from)) => {
                condition(scan, (*from, *to))
            }
            _ => Runs::Always,
        };
        let (reached, around) = around(scan, start, IN_LOOP);
        let reached = match around {
            Around::Given { code: inner, .. } if inner == code => reached,
            Around::Given { open, .. } => {
                let callee = Callee::of(scan, open);
                let is_other = callee.is_some_and(|callee| {
                    let call = self.call(callee.start);
                    call.is_some_and(|call| call.args == Some(open) && call.is_known())
                        || TESTS.contains(&callee.last())
                });
                if is_other {
                    return Runs::Always;
                }
                IN_FUNCTION
            }
            Around::Block(open) if code == scan.inside(open) || start == code.0 => reached,
            _ => IN_OTHER,
        };
        asked.and(reached).not()
    }

    /// `test.skip()` and `test.skip(old, 'later')` outside of tests.
    fn loose(&self) -> Vec<Loose> {
        let scan = self.scan;
        let loose = |i: usize| {
            let call = self.call(i).filter(|call| call.base == Base::Test)?;
            let open = call.args.filter(|_| !call.is_group())?;
            let is_skip = call.words.iter().any(|(word, _)| SKIPS.contains(word));
            let parts = self.parts(open);
            let is_named = parts.first().is_some_and(|(from, _)| scan.is_text(*from));
            if !is_skip || is_named || self.is_in_test(i) {
                return None;
            }
            let (reached, around) = around(scan, i, IN_LOOP);
            let scope = match around {
                Around::Nothing => (0, scan.tokens.len()),
                Around::Given { open, code } => {
                    let callee = Callee::of(scan, open)?;
                    let call = self.call(callee.start);
                    let is_group = call.is_some_and(|call| call.is_group());
                    (is_group || callee.words == ["context"]).then_some(code)?
                }
                _ => return None,
            };
            let asked = match parts.first() {
                Some(part) if function(scan, *part).is_some() => Runs::Sometimes,
                Some(part) => condition(scan, *part),
                None => Runs::Always,
            };
            let runs = asked.and(reached).not();
            Some(Loose { scope, runs })
        };
        let all = (0..scan.tokens.len()).filter_map(loose);
        all.take(MAX_LOOSE).collect()
    }

    /// The titles that only a run shows in full.
    pub(super) fn made(&self) -> Vec<Range> {
        let scan = self.scan;
        let made = |open: usize| {
            if scan.code(open) != "(" {
                return None;
            }
            let (from, to) = scan.inside(open);
            // Only the first two are needed, and there can be many.
            let end = on_level(scan, (from, to)).find(|&i| scan.code(i) == ",")?;
            let callee = Callee::of(scan, open)?;
            let is_plain = from + 1 == end && scan.is_text(from);
            let has_table = callee
                .words
                .iter()
                .any(|word| matches!(*word, "each" | "for"));
            if NO_TESTS.contains(&callee.last()) || is_plain && !has_table {
                return None;
            }
            let call = self.call(callee.start);
            let call = call.filter(|it| it.args == Some(open) && it.base != Base::Running);
            // `test.skip(old, 'later')`
            let skips = |call: &Call| call.words.iter().any(|(word, _)| SKIPS.contains(word));
            let is_reason = scan.is_text(end + 1) && end + 2 == to;
            let is_test = match call {
                Some(call) if call.is_group() || is_reason && skips(&call) => return None,
                Some(call) => call.is_known(),
                None => TESTS.contains(&callee.last()),
            };
            let gets_code = || {
                let parts = self.parts(open);
                parts
                    .iter()
                    .skip(1)
                    .any(|part| function(scan, *part).is_some())
            };
            (is_test || scan.is_text(from) && gets_code()).then_some((from, end))
        };
        (0..scan.tokens.len()).filter_map(made).collect()
    }
}

/// The first line of the file itself that may keep a runner from reading the rest.
fn end(scan: &Scan) -> usize {
    let is_end = |i: &usize| {
        let word = scan.code(*i);
        let is_exit = word == "process" && scan.code(i + 2) == "exit";
        let before = scan.before(*i);
        let is_first = scan.is_first(*i) && !matches!(before, ")" | "else" | ">");
        (is_exit || matches!(word, "return" | "throw"))
            && scan.outer(*i).is_none()
            && (is_first || matches!(before, "" | ";" | "}"))
    };
    let all = scan.tokens.len();
    (0..all).find(is_end).unwrap_or(all)
}

fn takes_condition(word: &str) -> bool {
    matches!(word, "skipIf" | "runIf" | "if")
}
