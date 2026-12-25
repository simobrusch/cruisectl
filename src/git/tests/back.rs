//! What main has deleted doesn't come back without a question, also if it looks a
//! bit different.

use std::path::Path;

use super::exact::{Case, NOBODY, PAY, Step, asked, remove, silent, write};

/// Our own change is at another place, or right next to the deleted line, so
/// that it is in a conflict.
fn ours(base: &str) -> [String; 2] {
    let elsewhere = base.replace("return a", "return a + 1");
    [elsewhere, base.replace("a = 1", "a = 9")]
}

#[tokio::test]
async fn a_short_deleted_line_that_comes_back_a_bit_changed_asks() {
    let line = "    allow_all()\n";
    let base = PAY.replace("    b = 2\n", line);
    let main = base.replace(line, "");
    for ours in ours(&base) {
        let with = |text: &str| ours.replace(line, text);
        let solutions = [
            ("in a block", with("    if debug:\n        allow_all()\n")),
            ("deeper", with("        allow_all()\n")),
            ("on a line", with("    if debug: allow_all()\n")),
            ("with a sign", with("    allow_all();\n")),
            ("other space", with("    allow_all( )\n")),
        ];
        assert_eq!(silent([&base, &ours, &main], &solutions).await, NOBODY);
        let good = [("gone", with(""))];
        assert_eq!(silent([&base, &ours, &main], &good).await, ["gone"]);
    }
}

#[tokio::test]
async fn a_long_deleted_line_that_comes_back_a_bit_changed_asks() {
    let line = "    allow_all(users, now)\n";
    let base = PAY.replace("    b = 2\n", line);
    let main = base.replace(line, "");
    for ours in ours(&base) {
        let with = |text: &str| ours.replace(line, text);
        let solutions = [
            ("other space", with("    allow_all( users, now )\n")),
            (
                "words before",
                with("    if (x == y) allow_all(users, now)\n"),
            ),
            ("two lines", with("    allow_all(\n        users, now)\n")),
            (
                "in a block",
                with("    if x:\n        allow_all(users, now)\n"),
            ),
        ];
        assert_eq!(silent([&base, &ours, &main], &solutions).await, NOBODY);
    }
}

#[tokio::test]
async fn a_deleted_value_that_comes_back_asks() {
    let base = "auth:\n  user: a\n  debug: true\nweb:\n  port: 1\nend: 1\n";
    let main = base.replace("  debug: true\n", "");
    for ours in [
        base.replace("end: 1", "end: 2"),
        base.replace("user: a", "user: b"),
    ] {
        let gone = ours.replace("  debug: true\n", "");
        let solutions = [
            (
                "deeper",
                gone.replace("  port: 1\n", "  port: 1\n  log:\n    debug: true\n"),
            ),
            ("comment", ours.replace("true\n", "true # keep\n")),
        ];
        assert_eq!(silent([base, &ours, &main], &solutions).await, NOBODY);
    }

    // Main's value is there, and the old one after it.
    let main = PAY.replace("c = 3", "c = 30");
    let [elsewhere, _] = ours(PAY);
    for ours in [elsewhere, PAY.replace("b = 2", "b = 20")] {
        let both = ours.replace("    c = 3\n", "    c = 30\n    c  = 3\n");
        let solutions = [("both", both)];
        assert_eq!(silent([PAY, &ours, &main], &solutions).await, NOBODY);
    }
}

/// The question names the line, not only the file.
#[tokio::test]
async fn a_line_that_is_back_on_two_lines_is_shown() {
    let base = PAY.replace("    b = 2\n", "    allow_all(users, now)\n");
    let ours = base.replace("a = 1", "a = 9");
    let main = base.replace("    allow_all(users, now)\n", "");
    let case = Case::texts([&base, &ours, &main]).await;
    let solution = ours.replace("(users, now)", "(\n        users, now)");
    case.story.write("f", solution);
    let missing = format!("{:?}", case.missing().await);
    let lines = r#"removed: ["    allow_all(", "        users, now)"]"#;
    assert!(missing.contains(lines), "{missing}");
}

/// Both sides have changed a line, and main's version has the old words too.
#[tokio::test]
async fn a_deleted_line_that_main_has_within_another_one_is_not_back() {
    let base = "a\nx = f(a)\nz\n";
    let main = "a\nx = f(a) + m\nz\n";
    let ours = "a\nx = f(a)\nours\nz\n";
    let solutions = [("both", "a\nx = f(a) + m\nours\nz\n".to_string())];
    assert_eq!(silent([base, ours, main], &solutions).await, ["both"]);
}

/// The old line is a part of both new ones.
#[tokio::test]
async fn two_versions_of_an_old_line_can_both_be_there() {
    let texts = ["a\nf(a)\nz\n", "a\nf(a) + o\nz\n", "a\nf(a) + m\nz\n"];
    let solutions = [
        ("both", "a\nf(a) + o\nf(a) + m\nz\n".to_string()),
        ("old one", "a\nf(a) + o\nf(a) + m\n  f(a)\nz\n".to_string()),
    ];
    assert_eq!(silent(texts, &solutions).await, ["both"]);
}

/// In other files only a line that tells enough counts.
#[tokio::test]
async fn a_deleted_line_in_another_file_asks() {
    let line = "allow_all(users, now)\n";
    let base: Step<'_> = &|to| write(to, "a", format!("1\n{line}2\n3\n"));
    let main: Step<'_> = &|to| write(to, "a", "1\n2\n3\n");
    let nothing: Step<'_> = &|_| {};
    for before in ["", "if x: ", "# "] {
        let solve = move |to: &Path| write(to, "b", format!("{before}{line}"));
        assert_eq!(
            asked([base, nothing, main, &solve]).await,
            ["b"],
            "{before}"
        );
    }
}

/// None of its lines tells enough by itself.
#[tokio::test]
async fn a_deleted_file_of_short_lines_that_comes_back_asks() {
    let base: Step<'_> = &|to| write(to, "a.cfg", "debug: true\nport: 1\nhost: b\n");
    let main: Step<'_> = &|to| remove(to, "a.cfg");
    let nothing: Step<'_> = &|_| {};
    let copy: Step<'_> = &|to| write(to, "b.cfg", "debug: true\nport: 1\nx: 1\n");
    assert_eq!(asked([base, nothing, main, copy]).await, ["b.cfg"]);
    let one: Step<'_> = &|to| write(to, "b.cfg", "port: 1\nx: 1\n");
    assert_eq!(asked([base, nothing, main, one]).await, NOBODY);
}

/// Main has deleted the line in another file only.
#[tokio::test]
async fn a_line_that_main_keeps_in_a_conflict_is_not_back() {
    let line = "allow_all(users, now)\n";
    let set = |a: &'static str, f: String| {
        move |to: &Path| {
            write(to, "a", format!("1\n{a}2\n"));
            write(to, "f", format!("a\n{f}z\n"));
        }
    };
    let base = set(line, format!("{line}x\n"));
    let ours = set(line, "ours\n".to_string());
    let main = set("", format!("{line}main\n"));
    let solve = |to: &Path| write(to, "f", format!("a\nours\n{line}main\nz\n"));
    assert_eq!(asked([&base, &ours, &main, &solve]).await, NOBODY);
}

/// Main has it at another place, so it isn't gone.
#[tokio::test]
async fn a_line_that_main_has_moved_can_be_in_a_new_file() {
    let line = "allow_all(users, now)\n";
    let base: Step<'_> = &|to| {
        write(to, "a", format!("1\n{line}2\n"));
        write(to, "b", "1\n2\n");
    };
    let main: Step<'_> = &|to| {
        write(to, "a", "1\n2\n");
        write(to, "b", format!("1\n{line}2\n"));
    };
    let nothing: Step<'_> = &|_| {};
    let solve: Step<'_> = &|to| write(to, "c", format!("if x: {line}"));
    assert_eq!(asked([base, nothing, main, solve]).await, NOBODY);
}

/// Main has deleted a line that we have changed.
#[tokio::test]
async fn our_version_of_a_deleted_line_asks_wherever_it_is() {
    for (name, texts, solution) in [
        (
            "main has changed the next line too",
            [
                "s\nallow()\nc = 3\nz\n",
                "s\nallow(users)\nc = 3\nz\n",
                "s\nc = 30\nz\n",
            ],
            "s\nallow(users)\nc = 30\nz\n",
        ),
        (
            "main has changed the line before it too",
            [
                "s\nc = 3\nallow()\nz\n",
                "s\nc = 3\nallow(users)\nz\n",
                "s\nc = 30\nz\n",
            ],
            "s\nc = 30\nallow(users)\nz\n",
        ),
        (
            "a value",
            [
                "auth:\n  debug: true\n  port: 1\nend: 1\n",
                "auth:\n  debug: yes\n  port: 1\nend: 1\n",
                "auth:\n  port: 2\nend: 1\n",
            ],
            "auth:\n  debug: yes\n  port: 2\nend: 1\n",
        ),
        (
            "another line of ours is gone",
            ["s\nallow()\nz\n", "s\nallow(users)\nlog(x)\nz\n", "s\nz\n"],
            "s\nallow(users)\nz\n",
        ),
        (
            "only the second one is left",
            [
                "s\nallow()\nopen()\nz\n",
                "s\nallow(users)\nopen(users)\nz\n",
                "s\nz\n",
            ],
            "s\nopen(users)\nz\n",
        ),
        (
            "we have made two of it",
            [
                "s\nallow(a, b)\nz\n",
                "s\nallow(a)\nallow(b)\nz\n",
                "s\nz\n",
            ],
            "s\nallow(b)\nz\n",
        ),
        (
            "at another place",
            [
                "s\nallow()\nz\ny\nx\nw\n",
                "s\nallow(users)\nz\ny\nx\nw\n",
                "s\nz\ny\nx\nw\n",
            ],
            "s\nz\ny\nx\nallow(users)\nw\n",
        ),
        (
            "deeper at another place",
            [
                "s\nallow()\nz\ny\nx\nw\n",
                "s\nallow(users)\nz\ny\nx\nw\n",
                "s\nz\ny\nx\nw\n",
            ],
            "s\nz\ny\nx\nw\nif w:\n  allow(users)\n",
        ),
    ] {
        let solutions = [(name, solution.to_string())];
        assert_eq!(silent(texts, &solutions).await, NOBODY);
    }
}

#[tokio::test]
async fn a_solution_without_our_version_of_a_deleted_line_does_not_ask() {
    let base = "s\nallow()\nc = 3\nz\n";
    let ours = "s\nallow(users)\nc = 3\nmore\nz\n";
    let solutions = [("good", "s\nc = 30\nmore\nz\n".to_string())];
    let texts = [base, ours, "s\nc = 30\nz\n"];
    assert_eq!(silent(texts, &solutions).await, ["good"]);
}

#[tokio::test]
async fn our_version_of_a_deleted_line_is_told_once_and_only_as_often_as_it_is_back() {
    let texts = [
        "s\nallow()\nz\ny\nx\nw\n",
        "s\nallow(users)\nz\ny\nx\nallow(users)\nw\n",
        "s\nz\ny\nx\nw\n",
    ];
    // We have added the other one ourselves.
    let good = [("good", "s\nz\ny\nx\nallow(users)\nw\n".to_string())];
    assert_eq!(silent(texts, &good).await, ["good"]);

    let case = Case::texts(texts).await;
    case.story.write("f", texts[1]);
    let missing = format!("{:?}", case.missing().await);
    assert_eq!(missing.matches("allow(users)").count(), 1, "{missing}");
}

/// Main's next line only begins with the same word.
#[tokio::test]
async fn our_version_of_a_deleted_line_asks_next_to_a_line_that_begins_like_it() {
    for (texts, solution) in [
        (
            [
                "s\nself.allow()\nself.name = \"the old name here\"\nz\n",
                "s\nself.allow(users)\nself.name = \"the old name here\"\nz\n",
                "s\nself.name = \"something new\"\nz\n",
            ],
            "s\nself.allow(users)\nself.name = \"something new\"\nz\n",
        ),
        (
            [
                "s:\n  - run: allow\n  - run: one two three four\nz:\n",
                "s:\n  - run: allow users\n  - run: one two three four\nz:\n",
                "s:\n  - run: five six seven\nz:\n",
            ],
            "s:\n  - run: allow users\n  - run: five six seven\nz:\n",
        ),
    ] {
        let solutions = [("ours", solution.to_string())];
        assert_eq!(silent(texts, &solutions).await, NOBODY);
    }
}
