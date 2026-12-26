//! Whether a test of Java surely runs.

use super::super::java::behind_throws;
use super::super::java_annotation::Annotation;
use super::super::leaves::leaves_early;
use super::super::scan::Scan;
use super::super::statements::statements;
use super::early::Early;
use super::functions::Callee;
use super::place::{Around, around};
use super::runs::{MAX_DEPTH, MAX_SKIPS, Range, Runs, TOO_DEEP, TOO_MANY, back, condition};

/// How many parts can stand before a name or a brace.
const MAX_HEAD: usize = 200;

/// Annotations that say something about a test, and keep it one.
const OF_TESTS: [&str; 24] = [
    "Test",
    "ParameterizedTest",
    "RepeatedTest",
    "Property",
    "DisplayName",
    "Timeout",
    "Order",
    "Tag",
    "Tags",
    "Category",
    "Override",
    "Deprecated",
    "SuppressWarnings",
    "SuppressFBWarnings",
    "Transactional",
    "Rollback",
    "DirtiesContext",
    "Sql",
    "WithMockUser",
    "ExtendWith",
    "ResourceLock",
    "Execution",
    "SafeVarargs",
    "Nested",
];
/// What `@Test` can be given without a change of what makes the test pass.
const ARGS: [&str; 12] = [
    "alwaysRun",
    "dataProvider",
    "dataProviderClass",
    "dependsOnGroups",
    "dependsOnMethods",
    "description",
    "enabled",
    "groups",
    "priority",
    "testName",
    "timeOut",
    "timeout",
];
/// The same for classes.
const OF_CLASSES: [&str; 23] = [
    "RunWith",
    "TestInstance",
    "TestMethodOrder",
    "DisplayNameGeneration",
    "ActiveProfiles",
    "ContextConfiguration",
    "SpringJUnitConfig",
    "TestPropertySource",
    "Import",
    "AutoConfigureMockMvc",
    "MockitoSettings",
    "Testcontainers",
    "SpringBootTest",
    "WebMvcTest",
    "WebFluxTest",
    "DataJpaTest",
    "DataJdbcTest",
    "DataMongoTest",
    "DataRedisTest",
    "JdbcTest",
    "JsonTest",
    "RestClientTest",
    "QuarkusTest",
];
/// What `@RunWith` can name.
const RUNNERS: [&str; 11] = [
    "AndroidJUnit4",
    "BlockJUnit4ClassRunner",
    "JUnit4",
    "JUnitParamsRunner",
    "JUnitPlatform",
    "MockitoJUnitRunner",
    "Parameterized",
    "PowerMockRunner",
    "RobolectricTestRunner",
    "SpringJUnit4ClassRunner",
    "SpringRunner",
];
/// Annotations of methods that are no tests.
const NO_TESTS: [&str; 20] = [
    "Override",
    "Deprecated",
    "SuppressWarnings",
    "SafeVarargs",
    "BeforeEach",
    "AfterEach",
    "BeforeAll",
    "AfterAll",
    "Before",
    "After",
    "BeforeClass",
    "AfterClass",
    "BeforeMethod",
    "AfterMethod",
    "Bean",
    "DataProvider",
    "DynamicPropertySource",
    "Nullable",
    "NotNull",
    "Provides",
];
/// Conditions that a run works out: `@EnabledOnOs(LINUX)`.
const CONDITIONS: [&str; 8] = [
    "DisabledIf",
    "DisabledOn",
    "DisabledFor",
    "DisabledIn",
    "EnabledIf",
    "EnabledOn",
    "EnabledFor",
    "EnabledIn",
];

const OTHER_ANNOTATION: Runs = Runs::Unknown("it has an annotation that isn't known here");
const OTHER_CLASS: Runs = Runs::Unknown("it is in a class that runners may leave out");
const NO_VOID: Runs = Runs::Unknown("it gives something back, so a runner may leave it out");
const NOT_PUBLIC: Runs = Runs::Unknown("it isn't public, so a runner may leave it out");
const MAKES_TESTS: Runs = Runs::Unknown("it makes tests that only a run shows");
const BY_CLASS: Runs = Runs::Unknown("an annotation of its class may make it a test");
const OTHER_NAME: Runs = Runs::Unknown("an annotation gives this name to a test");
const IN_LOOP: Runs = Runs::Unknown("a loop skips it");
const IN_FUNCTION: Runs = Runs::Unknown("a function in it has a skip");
const IN_OTHER: Runs = Runs::Unknown("it is in code that isn't known here");

pub(super) struct Java<'a> {
    scan: &'a Scan<'a>,
    early: Early<'a>,
    /// Whether the file is for `TestNG`, which only takes public methods.
    is_testng: bool,
}

/// What stands before a method or a class.
struct Head<'a> {
    annotations: Vec<Annotation<'a>>,
    /// The words behind the annotations.
    words: Vec<&'a str>,
}

impl<'a> Java<'a> {
    pub(super) fn new(scan: &'a Scan<'a>) -> Self {
        Self {
            scan,
            early: Early::new(scan),
            is_testng: (0..scan.tokens.len()).any(|i| scan.code(i) == "testng"),
        }
    }

    /// Methods by their names, and texts that may give a test another one.
    pub(super) fn names(&self) -> Vec<(String, usize)> {
        let scan = self.scan;
        let name = |i: usize| {
            if scan.is_text(i) {
                return Some((super::said(scan, i), i));
            }
            let is_method = scan.is_word(i) && scan.code(i + 1) == "(" && scan.before(i) != ".";
            (is_method && self.is_declared(i)).then(|| (scan.code(i).to_string(), i))
        };
        (0..scan.tokens.len()).filter_map(name).collect()
    }

    /// Whether a method starts here, and no call.
    fn is_declared(&self, name: usize) -> bool {
        let scan = self.scan;
        let before = name.checked_sub(1);
        let is_type = before.is_some_and(|i| {
            let is_word = scan.is_word(i) && !matches!(scan.code(i), "new" | "return" | "else");
            is_word || matches!(scan.code(i), ">" | "]")
        });
        let end = scan.skip(name + 1);
        is_type && (behind_throws(scan, end).is_some() || scan.code(end) == ";")
    }

    pub(super) fn judge(&self, name: usize) -> Option<(usize, Runs)> {
        let scan = self.scan;
        if scan.is_text(name) {
            return self.is_title(name).then_some((name, OTHER_NAME));
        }
        let head = self.head(name);
        let has = |word: &str| head.words.contains(&word);
        let classes = self.classes(name)?;
        let is_marked = head.annotations.iter().any(Annotation::is_test);
        let is_old = scan.code(name).starts_with("test") && has("void") && classes.is_old;
        let is_unknown = |it: &Annotation| !NO_TESTS.contains(&it.name);
        if has("private") || has("static") {
            return None;
        }
        if !is_marked && !is_old {
            let why = if head.annotations.iter().any(is_unknown) {
                OTHER_ANNOTATION
            } else if classes.is_marked && has("public") {
                BY_CLASS
            } else {
                return None;
            };
            return Some((name + 1, why));
        }
        let own = head.annotations.iter().map(|it| self.annotation(it, false));
        let kind = if has("void") { Runs::Always } else { NO_VOID };
        let code = behind_throws(scan, scan.skip(name + 1)).map(|open| scan.inside(open));
        let code = code.map_or(OTHER_CLASS, |code| self.skips(code));
        let place = if self.is_testng && !has("public") {
            NOT_PUBLIC
        } else {
            Runs::Always
        };
        let runs = Runs::all(own).and(kind).and(place);
        let runs = runs.and(classes.runs).and(code);
        Some((name + 1, runs))
    }

    /// What stands before the name of a method or before `class`.
    fn head(&self, name: usize) -> Head<'a> {
        let scan = self.scan;
        let mut from = name;
        for _ in 0..MAX_HEAD {
            // `@ValueSource(ints = {1})` has its braces in other brackets.
            match back(scan, from) {
                Some(before) if !matches!(scan.code(before), ";" | "{" | "}") => from = before,
                _ => break,
            }
        }
        let mut head = Head {
            annotations: Vec::new(),
            words: Vec::new(),
        };
        while from < name {
            if let Some(annotation) = Annotation::at(scan, from) {
                from = annotation.span.1.max(from + 1);
                head.annotations.push(annotation);
            } else {
                head.words.push(scan.code(from));
                from += 1;
            }
        }
        head
    }

    fn annotation(&self, it: &Annotation, is_class: bool) -> Runs {
        let scan = self.scan;
        let is_known = OF_TESTS.contains(&it.name)
            || it.name.ends_with("Source")
            || is_class && OF_CLASSES.contains(&it.name)
            || is_class && it.name.starts_with("Enable");
        match it.name {
            "Disabled" | "Ignore" => Runs::Never,
            "TestFactory" | "TestTemplate" => MAKES_TESTS,
            name if name.ends_with("Source") && it.is_empty(scan) => Runs::Never,
            name if CONDITIONS.iter().any(|start| name.starts_with(start)) => Runs::Sometimes,
            "Test" => {
                let (from, to) = it.args.unwrap_or_default();
                let parts = scan.parts(from, to);
                let is_known = |(from, _): &Range| ARGS.contains(&scan.code(*from));
                if self.early.sure().is_other("Test") || !parts.iter().all(is_known) {
                    return OTHER_ANNOTATION;
                }
                let mut args = parts.into_iter();
                let enabled = args.find(|(from, _)| scan.code(*from) == "enabled");
                enabled.map_or(Runs::Always, |(from, to)| {
                    match condition(scan, (from + 2, to)) {
                        Runs::Sometimes => OTHER_ANNOTATION,
                        value => value,
                    }
                })
            }
            // `@RunWith(Enclosed.class)` only runs the classes in this one.
            "RunWith" if !RUNNERS.contains(&scan.code(it.args.unwrap_or_default().0)) => {
                OTHER_ANNOTATION
            }
            _ if is_known => Runs::Always,
            _ => OTHER_ANNOTATION,
        }
    }

    /// The classes around a method. In a class that lies in a method, there are no
    /// tests.
    fn classes(&self, name: usize) -> Option<Classes> {
        let scan = self.scan;
        let mut all = Classes {
            runs: Runs::Always,
            is_old: false,
            is_marked: false,
        };
        let mut at = name;
        for depth in 0..MAX_DEPTH {
            let Some(open) = scan.outer(at) else {
                return Some(all);
            };
            let Some(word) = self.kind(open) else {
                if depth > 0 && self.is_method(open) {
                    return None;
                }
                all.runs = all.runs.and(OTHER_CLASS);
                at = open;
                continue;
            };
            let head = self.head(word);
            let has = |word: &str| head.words.contains(&word);
            let is_nested = head.annotations.iter().any(|it| it.name == "Nested");
            let is_inner = scan.outer(word).is_some();
            let is_class = scan.code(word) == "class";
            if is_inner && is_class && !is_nested && !has("static") {
                return None;
            }
            let is_hidden = has("abstract") || has("private");
            let is_plain = is_class && !is_hidden && (!is_inner || is_nested && !has("static"));
            let own = head.annotations.iter().map(|it| self.annotation(it, true));
            all.runs = all.runs.and(Runs::all(own));
            if !is_plain {
                all.runs = all.runs.and(OTHER_CLASS);
            }
            if depth == 0 {
                all.is_old = (word..open).any(|i| scan.code(i).ends_with("TestCase"));
                all.is_marked = head.annotations.iter().any(|it| it.name == "Test");
            }
            at = word;
        }
        all.runs = TOO_DEEP;
        Some(all)
    }

    /// The word `class` or a similar one, if this brace starts its code.
    fn kind(&self, open: usize) -> Option<usize> {
        let scan = self.scan;
        let mut i = open;
        for _ in 0..MAX_HEAD {
            i = back(scan, i)?;
            match scan.code(i) {
                "class" | "interface" | "enum" | "record" if scan.before(i) != "." => {
                    return Some(i);
                }
                ";" | "{" | "}" | "=" => return None,
                _ => {}
            }
        }
        None
    }

    /// Whether this brace starts the code of a method.
    fn is_method(&self, open: usize) -> bool {
        let scan = self.scan;
        let mut i = open;
        while i > 0 && (scan.is_word(i - 1) || matches!(scan.before(i), "," | ".")) {
            i -= 1;
        }
        let close = i.checked_sub(1).filter(|&i| scan.code(i) == ")");
        let name = close.and_then(|close| scan.partner(close)?.checked_sub(1));
        name.is_some_and(|name| self.is_declared(name))
    }

    /// Whether a text gives a method another name: `@DisplayName("takes visa")`, or
    /// `dynamicTest("takes visa", ...)`.
    fn is_title(&self, text: usize) -> bool {
        let scan = self.scan;
        let Some(open) = scan.outer(text).filter(|open| scan.code(*open) == "(") else {
            return false;
        };
        let word = scan.before(open);
        if matches!(word, "dynamicTest" | "dynamicContainer") {
            return open + 1 == text;
        }
        let is_name = match word {
            "DisplayName" => open + 1 == text,
            "ParameterizedTest" | "RepeatedTest" => scan.before(text - 1) == "name",
            "Test" => matches!(scan.before(text - 1), "testName" | "description"),
            _ => false,
        };
        // What follows the annotations: a class has a name of its own.
        let mut i = scan.skip(open);
        for _ in 0..MAX_HEAD {
            match scan.code(i) {
                "class" | "interface" | "record" | "enum" => return false,
                "@" => i = behind_annotation(scan, i).max(i + 1),
                "(" | "{" | "" => break,
                _ => i += 1,
            }
        }
        is_name
    }

    /// Whether a test goes on to its end: an assumption could stop it.
    fn skips(&self, (from, to): Range) -> Runs {
        let scan = self.scan;
        if leaves_early(scan, &statements(scan, from, to)).is_some() {
            return Runs::Never;
        }
        let mut runs = self.early.whole((from, to), &|_| false);
        let mut count = 0;
        for i in (from..to).filter(|&i| scan.is_word(i) && scan.code(i + 1) == "(") {
            let word = scan.code(i);
            let owner = i.checked_sub(2).map_or("", |i| scan.code(i));
            let is_alone = scan.before(i) != ".";
            let is_own = is_alone || matches!(owner, "Assumptions" | "Assume");
            let is_exception = matches!(
                word,
                "TestAbortedException" | "AssumptionViolatedException" | "SkipException"
            );
            let (args_from, args_to) = scan.inside(i + 1);
            let first = || scan.parts(args_from, args_to).first().copied();
            let asked = || first().map_or(Runs::Sometimes, |asked| condition(scan, asked));
            let skips = match word {
                "assumeTrue" if is_own => asked().not(),
                "assumeFalse" if is_own => asked(),
                _ if (word.starts_with("assume") || word == "assumingThat") && is_own => {
                    Runs::Sometimes
                }
                "abort" if is_own => Runs::Always,
                _ if is_exception && scan.before(i) == "new" => Runs::Always,
                _ => continue,
            };
            count += 1;
            if count > MAX_SKIPS {
                return runs.and(TOO_MANY);
            }
            let start = match Callee::of(scan, i + 1) {
                _ if is_exception => i - 1 - usize::from(scan.before(i - 1) == "throw"),
                Some(callee) => callee.start,
                None => i,
            };
            let (reached, around) = around(scan, start, IN_LOOP);
            let reached = match around {
                Around::Block(open) if scan.inside(open) == (from, to) => reached,
                Around::Given { .. } => IN_FUNCTION,
                _ => IN_OTHER,
            };
            runs = runs.and(skips.and(reached).not());
        }
        runs
    }

    /// The names that only a run shows.
    pub(super) fn made(&self) -> Vec<Range> {
        let scan = self.scan;
        let made = |i: usize| {
            let is_dynamic = matches!(scan.code(i), "dynamicTest" | "dynamicContainer");
            if is_dynamic && scan.code(i + 1) == "(" {
                let (from, to) = scan.inside(i + 1);
                let title = scan.parts(from, to).first().copied()?;
                let is_plain = title.0 + 1 == title.1 && scan.is_text(title.0);
                return (!is_plain).then_some(title);
            }
            // `@ParameterizedTest(name = "takes {0}")`
            let is_text = scan.is_text(i) && scan.text(i).contains('{') && self.is_title(i);
            // `return stream(cards, Card::name, ...)`
            let is_factory = scan.code(i) == "TestFactory" && scan.before(i) == "@";
            (is_text || is_factory).then_some((i, i + 1))
        };
        (0..scan.tokens.len()).filter_map(made).collect()
    }
}

struct Classes {
    runs: Runs,
    /// Whether this is `JUnit` 3, where the name makes a test.
    is_old: bool,
    /// Whether the class itself has `@Test`, as in `TestNG`.
    is_marked: bool,
}

/// The end of the annotation that starts here.
fn behind_annotation(scan: &Scan, i: usize) -> usize {
    Annotation::at(scan, i).map_or(i, |annotation| annotation.span.1)
}
