//! What is too large or too much to look at asks, and says why.

use super::*;

const CI: &str = ".github/workflows/ci.yml";

/// The reason for a changed file that nothing names, if it asks.
fn reason(files: &[FilePair], base: &[(&str, &str)]) -> Option<String> {
    let controls = weakened_from(files, &used(files, base, "")).controls?;
    controls.files[0].words.first().cloned()
}

fn other() -> FilePair {
    pair("src/b.py", "a\n", "b\n")
}

/// The text of a workflow with this many bytes at least, which runs a script.
fn workflow(bytes: usize) -> String {
    format!("{}run: tools/check.sh\n", "# a\n".repeat(bytes / 4))
}

#[test]
fn a_large_text_of_the_base_still_names_files() {
    let files = [pair("tools/check.sh", "a\n", "b\n")];
    let text = workflow(280_000);
    assert!(
        weakened_from(&files, &used(&files, &[(CI, &text)], ""))
            .controls
            .is_some()
    );
    assert_eq!(reason(&[other()], &[(CI, &text)]), None);
}

#[test]
fn a_text_of_the_base_that_is_too_large_is_never_silent() {
    let text = workflow(1 << 20);
    let words = reason(&[other()], &[(CI, &text)]).expect("a question");
    assert!(words.contains("too large to read"), "{words}");
    // Settings hold no commands.
    assert_eq!(reason(&[other()], &[(".github/a.svg", &text)]), None);
}

#[test]
fn a_text_that_nobody_gave_is_an_error() {
    let wanted = || {
        WantedTexts::new(
            vec![CI.into(), "justfile".into(), "src/a.rs".into()],
            &[],
            "",
        )
    };
    let mut some = wanted();
    assert_eq!(some.wanted(), [CI, "justfile"]);
    some.read(CI, &Text::Whole(String::new()));
    some.read("src/a.rs", &Text::Whole(String::new()));
    assert_eq!(some.done().err(), Some(NotRead(1)));
    let mut all = wanted();
    all.read(CI, &Text::NotText("a1".into()));
    all.read("justfile", &Text::Whole(String::new()));
    assert!(all.done().is_ok());
}

#[test]
fn a_base_text_that_git_found_too_large_asks() {
    let mut wanted = WantedTexts::new(vec![CI.into()], &[], "");
    wanted.read(CI, &Text::TooLarge("a1".into()));
    let used = wanted.done().expect("all texts");
    let controls = weakened_from(&[other()], &used).controls;
    assert!(controls.is_some());
}

/// Such as a script with an old character set. Nobody can tell which files it names.
#[test]
fn a_file_of_the_checks_that_is_no_text_makes_every_change_ask() {
    let reason = |path: &str, command: &str| {
        let mut wanted = WantedTexts::new(vec![path.into()], &[], command);
        assert_eq!(wanted.wanted(), [path]);
        wanted.read(path, &Text::NotText("a1".into()));
        let used = wanted.done().expect("all texts");
        let controls = weakened_from(&[other()], &used).controls?;
        controls.files[0].words.first().cloned()
    };
    for (path, command) in [(CI, ""), ("ci/check.sh", ""), ("bin/check", "bin/check")] {
        let words = reason(path, command).unwrap_or_else(|| panic!("{path} is silent"));
        assert!(words.contains("is no text"), "{path}: {words}");
    }
    // It holds no commands.
    assert_eq!(reason(".github/logo.png", ""), None);
}

/// Files times patterns would take minutes.
#[test]
fn too_many_changed_files_ask() {
    let many: String = (0..1_990).map(|i| format!("a/b{i}-*\n")).collect();
    let files: Vec<_> = (0..20_000)
        .map(|i| pair(&format!("src/a/b{i}.py"), "a\n", "b\n"))
        .collect();
    let base = [("ci/a.sh", many.as_str())];
    let words = reason(&files, &base).expect("a question");
    assert!(words.contains("Too many files changed"), "{words}");
    assert_eq!(reason(&files[..500], &base), None);
}

/// All ends of a path are kept, so deep ones need much memory.
#[test]
fn a_base_with_too_many_names_asks() {
    let deep = "a/".repeat(28);
    let texts: Vec<_> = (0..12)
        .map(|file| {
            let line = |i| format!("{deep}{file}-{i}.sh\n");
            let text: String = (0..5_000).map(line).collect();
            (format!("ci/{file}.sh"), text)
        })
        .collect();
    let base: Vec<_> = texts
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let words = reason(&[other()], &base).expect("a question");
    assert!(words.contains("too many files"), "{words}");
    assert_eq!(reason(&[other()], &base[..1]), None);
}

fn replaced(old: usize, new: usize) -> ControlFile {
    let lines = |start, count| -> String { (0..count).map(|i| format!("{start}{i}\n")).collect() };
    let files = [pair("ci/a.sh", &lines("a", old), &lines("b", new))];
    let used = used(&files, &[], "");
    weakened_from(&files, &used)
        .controls
        .expect("a question")
        .files
        .remove(0)
}

#[test]
fn both_sides_are_shown_if_there_is_too_much() {
    for (old, new, shown) in [
        (120, 120, (50, 50)),
        (120, 10, (90, 10)),
        (10, 120, (10, 90)),
        (300, 51, (50, 50)),
        (60, 40, (60, 40)),
    ] {
        let file = replaced(old, new);
        let is_new = file.lines.iter().filter(|line| line.is_new).count();
        assert_eq!((file.lines.len() - is_new, is_new), shown, "{old}, {new}");
        let hidden = (file.hidden_old, file.hidden_new);
        assert_eq!(hidden, (old - shown.0, new - shown.1), "{old}, {new}");
    }
}

/// Nobody can judge thousands, and each one is saved with its text.
#[test]
fn findings_in_too_many_files_are_one_at_the_end() {
    let file = |number| deleted(&format!("tests/t{number}.rs"), PAYS);
    let files: Vec<_> = (0..700).map(file).collect();
    let judged = |files: &[FilePair]| weakened_from(files, &used(&[], &[], "")).weakened;
    let found = judged(&files);
    assert_eq!(found.len(), 501);
    let last = &found[500];
    let words =
        "There are 200 more findings, about tests that are gone. Look at all changed files.";
    assert_eq!(last.words, words);
    // Another change among them is another question.
    let mut others = files.clone();
    others[699] = file(700);
    assert_ne!(judged(&others)[500].id, last.id);
    assert_eq!(judged(&files[..500]).len(), 500);
}

#[test]
fn all_that_asks_is_in_the_changes() {
    let files = [
        deleted("tests/a.rs", PAYS),
        pair("justfile", "a:\n b\n", "a:\n c\n"),
    ];
    let judged = weakened_from(&files, &used(&files, &[], ""));
    let ids = [
        judged.weakened[0].id.clone(),
        judged.controls.clone().expect("a question").id,
    ];
    let changes = judged.changes();
    let found: Vec<_> = changes.iter().map(|change| change.id().clone()).collect();
    assert_eq!(found, ids);
}

/// They can name any other file, so nobody can say which ones matter.
#[test]
fn settings_that_nobody_can_read_make_every_change_ask() {
    let asks = |path: &str, text: &Text| {
        let mut wanted = WantedTexts::new(vec![path.into()], &[], "");
        assert_eq!(wanted.wanted(), [path]);
        wanted.read(path, text);
        let used = wanted.done().expect("all texts");
        weakened_from(&[other()], &used).controls.is_some()
    };
    for text in [Text::NotText("a1".into()), Text::TooLarge("a1".into())] {
        for path in ["jest.config.js", "pytest.ini", "build.gradle", "AGENTS.md"] {
            assert!(asks(path, &text), "{path}");
        }
        for path in [
            ".github/logo.PNG",
            "gradle/wrapper/gradle-wrapper.jar",
            ".yarn/releases/yarn-4.5.0.cjs",
            ".pnp.cjs",
        ] {
            assert!(!asks(path, &text), "{path}");
        }
    }
}

#[test]
fn the_rest_counts_every_finding_and_names_every_kind() {
    let tests = |count: usize| -> String {
        let test = |n| format!("#[test]\nfn t{n}() {{ assert!(pay({n})); }}\n");
        (0..count).map(test).collect()
    };
    let gone = |number| pair(&format!("tests/f{number}.rs"), &tests(1_000), "fn a() {}\n");
    let mut files: Vec<_> = (0..8).map(gone).collect();
    files.push(pair(
        "src/a.rs",
        "fn a() {}\n",
        "#[allow(dead_code)]\nfn a() {}\n",
    ));
    let found = weakened_from(&files, &used(&[], &[], "")).weakened;
    assert_eq!(found.len(), 501);
    // Among the 500 are 96 of the fifth file, and all of the four before it: 100 of each and
    // one for its rest.
    let words = "There are 3905 more findings, about tests that are gone, lint rules. \
        Look at all changed files.";
    assert_eq!(found[500].words, words);
}

/// All of them are saved with the work and sent to the window.
#[test]
fn of_very_many_files_the_rest_is_counted() {
    let data = |number: usize| created(&format!(".a/{number}.txt"), "x\n");
    let mut files: Vec<_> = (0..1_000).map(data).collect();
    files.push(pair(".github/workflows/z.yml", "on: push\n", "on: pull\n"));
    files.push(pair("clippy.toml", "a = 1\n", "a = 2\n"));
    let question = |files: &[FilePair]| {
        let used = used(files, &[], "");
        weakened_from(files, &used).controls.expect("a question")
    };
    let controls = question(&files);
    assert_eq!((controls.files.len(), controls.more), (200, 802));
    // What holds commands can do the most harm.
    assert_eq!(controls.files[0].path, ".github/workflows/z.yml");
    // Also one that isn't shown belongs to the question.
    files[999] = created(".a/999.txt", "y\n");
    assert_ne!(question(&files).id, controls.id);
}
