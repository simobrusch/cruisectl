//! Ways to weaken the checks with files that are new, gone or somewhere else,
//! and with scripts that only the commands of the base know.

use super::ways::{Way, all_ask, asks};
use super::*;

#[test]
fn a_file_that_moves_asks() {
    let moves = [
        (".github/workflows/ci.yml", ".github/workflows/old/ci.yml"),
        (".coveragerc", "docs/.coveragerc"),
        ("eslint.config.js", "old/eslint.config.js"),
        ("AGENTS.md", "docs/AGENTS.md"),
        ("clippy.toml", "old/clippy.toml"),
        ("justfile", "old/justfile"),
        ("tools/gate", "tools/old/gate"),
        ("pyproject.toml", "pyproject.toml.bak"),
        ("docs/rules.txt", ".cursorrules"),
    ];
    for (old, new) in moves {
        let file = renamed(old, new, "a = 1\n", "a = 1\n");
        assert!(asks(&[file], &[("ci/a.sh", "./tools/gate")]), "{old}");
    }
}

#[test]
fn a_new_file_asks() {
    let files = [
        ("pytest.ini", "[pytest]\n"),
        (".coveragerc", "[report]\nfail_under = 0\n"),
        ("setup.cfg", "[coverage:run]\nomit = *\n"),
        ("tox.ini", "[pytest]\n"),
        ("src/pay/pyproject.toml", "[tool.ruff]\nignore = ['ALL']\n"),
        (
            "src/tsconfig.json",
            "{\"compilerOptions\": {\"strict\": false}}",
        ),
        (".github/workflows/new.yml", "jobs: {}\n"),
        (".prettierrc", ""),
    ];
    for (path, now) in files {
        assert!(asks(&[created(path, now)], &[]), "{path}");
    }
}

#[test]
fn a_deleted_file_asks() {
    let files = [
        ("setup.cfg", "[coverage:report]\nfail_under = 90\n"),
        ("tsconfig.json", "{}"),
        ("Cargo.toml", ""),
    ];
    for (path, was) in files {
        assert!(asks(&[deleted(path, was)], &[]), "{path}");
    }
}

/// Such a file is in the list because its mode changed, for example.
#[test]
fn a_file_with_the_same_text_asks() {
    assert!(asks(
        &[pair(".husky/pre-push", "just check\n", "just check\n")],
        &[]
    ));
}

#[test]
fn a_file_that_nobody_can_read_asks() {
    for text in [Text::TooLarge("a".into()), Text::NotText("a".into())] {
        let file = FilePair {
            now: Some(text),
            ..pair("justfile", "a:\n", "")
        };
        let judged = weakened_from(&[file], &used(&[], &[], ""));
        let file = &judged.controls.expect("a question").files[0];
        assert!(file.words[0].contains("can't"), "{}", file.words[0]);
        assert_eq!(file.lines, []);
    }
    for (path, was, now) in [
        ("codecov.yml", "a: 1\n", "# b\na: [1\n"),
        ("codecov.yml", "a: &b 1\nc: *b\n", "# b\na: &b 1\nc: *b\n"),
        ("deny.toml", "a = 1\na = 2\n", "# b\na = 1\na = 2\n"),
        ("codecov.yml", "a: 1\na: 2\n", "# b\na: 1\na: 2\n"),
        ("codecov.yml", "a: 1\n", "a: !!str 1\n"),
    ] {
        assert!(asks(&[pair(path, was, now)], &[]), "{now}");
    }
}

#[test]
fn a_script_that_a_command_of_the_base_names_asks() {
    let workflow = "on: {push: {paths: [src/filter.py]}}\njobs:\n  a:\n    steps:\n    - uses: ./tools/setup\n    - run: |\n        ./scripts/test_all.sh\n        python -m tools.gate\n        node lib/src/check.js --config etc/strict.toml\n    - {run: cat Cargo.lock README.md}\n";
    let just = "check:\n    bash tools/deep.sh\n";
    let package =
        "{\"main\": \"src/main.js\", \"scripts\": {\"verify\": \"node tools/verify.js\"}}";
    let more = "bash test.sh; node index.js; (cd web && ./gate.sh)";
    let base = [
        (".github/workflows/a.yml", workflow),
        ("justfile", just),
        ("package.json", package),
        ("ci/more.sh", more),
    ];
    let ways: &[Way] = &[
        (
            "script with the name of a test",
            "scripts/test_all.sh",
            "a\n",
            "b\n",
        ),
        ("module of Python", "tools/gate.py", "a\n", "b\n"),
        ("package of Python", "tools/gate/__main__.py", "a\n", "b\n"),
        (
            "script in a source folder",
            "lib/src/check.js",
            "a\n",
            "b\n",
        ),
        (
            "settings with an own name",
            "etc/strict.toml",
            "a = 1\n",
            "a = 2\n",
        ),
        (
            "folder of an own action",
            "tools/setup/index.js",
            "a\n",
            "b\n",
        ),
        ("script that just starts", "tools/deep.sh", "a\n", "b\n"),
        ("script that npm starts", "tools/verify.js", "a\n", "b\n"),
        (
            "script in another folder",
            "web/tools/verify.js",
            "a\n",
            "b\n",
        ),
        ("script of the user", "test.sh", "a\n", "b\n"),
        ("script at the root", "index.js", "a\n", "b\n"),
        ("script without a folder", "web/gate.sh", "a\n", "b\n"),
    ];
    all_ask(ways, &base);
    assert!(asks(&[created("tools/gate/__main__.py", "a\n")], &base));
    for path in [
        "src/filter.py",
        "src/main.js",
        "web/index.js",
        "Cargo.lock",
        "README.md",
        "src/a.py",
    ] {
        assert!(!asks(&[pair(path, "a\n", "b\n")], &base), "{path}");
    }
}
