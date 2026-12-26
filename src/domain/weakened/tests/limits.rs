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
        (1200, 1200, (500, 500)),
        (1200, 10, (990, 10)),
        (10, 1200, (10, 990)),
        (3000, 501, (500, 500)),
        (600, 400, (600, 400)),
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
    // It is about many places.
    assert_eq!((last.line, last.is_whole()), (None, false));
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

/// The user judges each of them by its text. All of it is saved with each step, so it ends
/// somewhere, and then the finding says so.
#[test]
fn texts_are_whole_as_long_as_there_is_room() {
    let body = |size: usize| format!("    let a = {:?};\n    assert!(b(a));\n", "x".repeat(size));
    let test = |size| format!("#[test]\nfn pays() {{\n{}}}\n", body(size));
    let files = |count, size| -> Vec<FilePair> {
        let path = |number| format!("tests/t{number}.rs");
        (0..count)
            .map(|at| deleted(&path(at), &test(size)))
            .collect()
    };
    let judged = |files: &[FilePair]| weakened_from(files, &used(&[], &[], "")).weakened;
    let [weak] = &judged(&files(1, 9_000))[..] else {
        panic!("one finding");
    };
    assert_eq!(weak.was, test(9_000).trim());
    assert!(weak.is_whole());
    let [weak] = &judged(&files(1, 11_000))[..] else {
        panic!("one finding");
    };
    assert!(weak.was.ends_with('…') && weak.was.len() > 9_000);
    assert!(!weak.is_whole());

    let many = judged(&files(30, 9_000));
    let whole = many.iter().filter(|weak| weak.is_whole()).count();
    assert_eq!((many.len(), whole), (30, 22));
    let size: usize = many.iter().map(|weak| weak.was.len()).sum();
    assert!(size < 210_000, "{size}");
}

/// What is cut early must not pass for all of the change.
#[test]
fn a_cut_marker_ends_with_a_sign() {
    let was = "#[test]\nfn pays() { assert_eq!(pay(), 1); }\n";
    let now = |size: usize| {
        let names: String = (0..size / 10).map(|at| format!("a{at:08},")).collect();
        format!("#[test]\n#[cfg(any({names}last))]\nfn pays() {{ assert_eq!(pay(), 1); }}\n")
    };
    let short = found("src/a.rs", was, &now(3_000));
    assert!(short[0].now.contains("last"), "{}", short[0].now);
    assert!(short[0].is_whole());
    let long = found("src/a.rs", was, &now(12_000));
    assert!(!long[0].now.contains("last"));
    assert!(!long[0].is_whole(), "{}", long[0].now.len());
}

/// Spaces can push the end of an assertion out of sight, or the next one.
#[test]
fn nothing_hides_behind_many_spaces() {
    let test = |code: &str| format!("#[test]\nfn pays() {{\n    {code}\n}}\n");
    let was = test("assert_eq!(pay(), 1);");
    for size in [10, 9_000, 11_000, 49_990, 60_000, 200_000] {
        let spaces = " ".repeat(size);
        let now = test(&format!("assert!(pay() == 1 {spaces}|| true);"));
        let weak = &found("src/a.rs", &was, &now)[0];
        assert_eq!(weak.is_whole(), weak.now.contains("|| true"), "{size}");
        assert_eq!(weak.is_whole(), size < 10_000);

        let two = test(&format!("assert!(pay() == 1 {spaces}); assert!(b()); c();"));
        let weak = &found("src/a.rs", &two, &test("c();"))[0];
        assert_eq!(weak.is_whole(), weak.was.contains("b()"), "{size}");

        // The whole test is shown here.
        let weak = &found("src/a.rs", &two, "fn c() {}\n")[0];
        assert_eq!(weak.is_whole(), weak.was.contains("b()"), "{size}");
    }
    // The first one fills all the room, and nothing is left for the second.
    let full = format!("assert!({}b());", "a() &&".repeat(8_400));
    let weak = &found(
        "src/a.rs",
        &test(&format!("{full} assert!(c());")),
        &test("d();"),
    )[0];
    assert!(!weak.is_whole());
}

/// A sign for each line end would hide what is there.
#[test]
fn line_ends_of_windows_are_no_part_of_a_text() {
    let was = "#[test]\r\nfn pays() {\r\n    assert_eq!(pay(), 1);\r\n}\r\nfn pay() {}\r\n";
    let gone = found("src/a.rs", was, "fn pay() {}\r\n");
    assert!(gone[0].was.contains("fn pays() {\n    assert_eq!"));
    assert!(!gone[0].was.contains('\r'), "{:?}", gone[0].was);
}

/// The name alone doesn't tell what it has checked. Without its head, the rest would look
/// like something that was taken away.
#[test]
fn a_test_that_is_empty_now_shows_what_it_was() {
    let was = "#[test]\nfn pays() {\n    assert_eq!(pay(), 1);\n}\n";
    let now = "#[test]\nfn pays() {\n    let _ = 1;\n}\n";
    let after = "\npub fn pay() -> u32 { 1 }\n";
    let empty = found(
        "src/a.rs",
        &format!("{was}{after}"),
        &format!("{now}{after}"),
    );
    assert_eq!(empty[0].was, was.trim());
    assert_eq!(empty[0].now, now.trim());
}

/// An accepted change would be asked about again.
#[test]
fn a_change_keeps_its_id() {
    let was = "#[test]\nfn pays() {\n    assert_eq!(pay(), 1);\n}\n";
    let why = "why ".repeat(400);
    let nothing = "    let _ = 1;\n".repeat(200);
    let checks = |count: usize| -> String {
        let checks = (0..count).map(|at| format!("    assert_eq!(pay({at}), 1);\n"));
        format!("#[test]\nfn pays() {{\n{}}}\n", checks.collect::<String>())
    };
    let long = "1 + ".repeat(600);
    let cases = [
        (was.to_owned(), String::new()),
        (
            was.to_owned(),
            format!("#[test]\nfn pays() {{\n{nothing}}}\n"),
        ),
        (
            was.to_owned(),
            was.replace("fn", &format!("#[ignore = \"{why}\"]\nfn")),
        ),
        (
            was.to_owned(),
            was.replace("assert_eq!(pay(), 1)", "assert!(pay() > 0)"),
        ),
        (checks(30), checks(2)),
        (
            was.replace("pay()", &format!("pay({long}1)")),
            was.replace("assert_eq!(pay(), 1)", "b()"),
        ),
        (
            format!("#![deny({})]\n{was}", "a,".repeat(700)),
            was.to_owned(),
        ),
    ];
    let ids: Vec<String> = cases
        .iter()
        .flat_map(|(was, now)| found("src/a.rs", was, now))
        .map(|weak| weak.id.0)
        .collect();
    let gone = weakened(&[FilePair {
        now: None,
        ..pair(
            "src/a.rs",
            &format!("{was}{}", was.replace("pays", "fails")),
            "",
        )
    }]);
    let ids: Vec<String> = ids
        .into_iter()
        .chain(gone.weakened.into_iter().map(|weak| weak.id.0))
        .collect();
    // One of each case. The last but one has a finding for each of many rules.
    let known = [
        "6488bd39f3bc1aa53151b23ac735c1df804e7b154eaef172e6f4813dd030854e",
        "e1134bd3f632b5d71435d8013aaf7f5fc2ab66d7804c1f66c3eaf7fbf7a17d37",
        "805f3b5d10323892794e9e9b0a139dfee1d59403484c9e54e3869aec7919e6d8",
        "bf31b8364bc597cb220e83e2cd9d93d49e7267b6e512c79c266acbc02da80741",
        "ef39679eb6f72d8c450750797caa9dc0d87db31ecaecb468c08b799356cfa96e",
        "459400999d51ad8a8624960c384c17c5adb11556586ba8b2c8c86dea91bcf47f",
        "983c814247a456c05d5f4b84a6b96bd7d31c8400acfb380658603c7cab804b22",
        "0373301225226a5d1fa075d4706bb9a8439898734b71718fbb71226788cb70d6",
    ];
    assert_eq!([&ids[..7], &ids[ids.len() - 1..]].concat(), known);
}
