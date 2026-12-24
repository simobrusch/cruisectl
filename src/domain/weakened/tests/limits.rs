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
    let wanted = || WantedTexts::new(vec![CI.into(), "justfile".into(), "src/a.rs".into()], "");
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
    let mut wanted = WantedTexts::new(vec![CI.into()], "");
    wanted.read(CI, &Text::TooLarge("a1".into()));
    let used = wanted.done().expect("all texts");
    let controls = weakened_from(&[other()], &used).controls;
    assert!(controls.is_some());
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
