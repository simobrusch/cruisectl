//! Lines that neither side has can change what main's lines do, even if all of
//! them are there.

use super::exact::{Case, NOBODY, PAY, Step, asked, link, mode, remove, silent, write};
use crate::git::Missing;

const VERIFY: &str = "    verify_token(user, strict)\n";

fn with_verify(text: &str) -> String {
    text.replace("    c = 3\n", &format!("    c = 3\n{VERIFY}"))
}

/// Git has merged all of it, so nobody had a reason to change it.
#[tokio::test]
async fn a_file_without_a_conflict_that_is_not_as_git_merged_it_asks() {
    let main = with_verify(PAY);
    let ours = PAY.replace("return a", "return a + 1");
    let good = with_verify(&ours);
    let with = |text: &str| good.replace(VERIFY, text);
    let solutions = [
        (
            "comment",
            with(&format!("    \"\"\"\n{VERIFY}    \"\"\"\n")),
        ),
        ("return", with(&format!("    return a\n{VERIFY}"))),
        (
            "if",
            with(&format!("    if False:\n        pass\n{VERIFY}")),
        ),
        ("undone", with(&format!("{VERIFY}    unverify(user)\n"))),
        ("our line", good.replace("return a + 1", "return a + 2")),
        ("our line gone", good.replace("    return a + 1\n", "")),
    ];
    assert_eq!(silent([PAY, &ours, &main], &solutions).await, NOBODY);
    assert_eq!(silent([PAY, &ours, &main], &[("all", good)]).await, ["all"]);
}

#[tokio::test]
async fn any_other_change_of_a_file_without_a_conflict_asks() {
    let base: Step<'_> = &|to| write(to, "a", "1\n2\n");
    let nothing: Step<'_> = &|_| {};
    let changes: [Step<'_>; 6] = [
        &|to| write(to, "a", "1\n2\n3\n"),
        &|to| write(to, "a", "1\r\n2\r\n"),
        &|to| write(to, "a", "\0"),
        &|to| mode(to, "a", 0o755),
        &|to| link(to, "a", "zz.txt"),
        &|to| remove(to, "a"),
    ];
    for solve in changes {
        assert_eq!(asked([base, nothing, nothing, solve]).await, ["a"]);
    }
    let renamed: Step<'_> = &|to| {
        remove(to, "a");
        write(to, "b", "1\n2\n");
    };
    assert_eq!(asked([base, nothing, nothing, renamed]).await, ["b"]);
    // A new file takes nothing away.
    let new: Step<'_> = &|to| write(to, "new", "1\n");
    assert_eq!(asked([base, nothing, nothing, new]).await, NOBODY);
}

#[tokio::test]
async fn rights_that_were_changed_besides_a_loss_are_told_too() {
    let main = PAY.replace("d = 4", "d = 40");
    let case = Case::texts([PAY, PAY, &main]).await;
    case.story.write("f", PAY);
    mode(case.story.folder.path(), "f", 0o755);
    let missing = case.missing().await;
    let kinds = missing.iter().map(|change| &change.what);
    let kinds: Vec<_> = kinds.collect();
    assert!(
        matches!(
            kinds[..],
            [Missing::Lines { .. }, Missing::Besides { places, .. }] if places.is_empty()
        ),
        "{kinds:?}"
    );
}

/// It is no loss by itself, so the question doesn't say so.
#[tokio::test]
async fn what_was_changed_besides_is_told_apart_from_a_loss() {
    let main = with_verify(PAY);
    let case = Case::texts([PAY, PAY, &main]).await;
    let change = |text: &str| {
        let text = text.replace(VERIFY, &format!("    return a\n{VERIFY}"));
        case.story.write("f", text);
    };
    change(&main);
    let missing = case.missing().await;
    let [one] = &missing[..] else {
        panic!("{missing:?}");
    };
    let Missing::Besides {
        places, more: 0, ..
    } = &one.what
    else {
        panic!("{missing:?}");
    };
    assert_eq!(places[0].removed, ["    return a"]);
    assert_eq!((places.len(), places[0].line), (1, 5));
    assert!(places[0].added.is_empty() && !places[0].was_in_conflict);

    // A loss in the same file is a question of its own.
    let main = main.replace("d = 4", "d = 40");
    let case = Case::texts([PAY, PAY, &main]).await;
    let solution = main
        .replace("d = 40", "d = 4")
        .replace(VERIFY, &format!("    return a\n{VERIFY}"));
    case.story.write("f", solution);
    let missing = case.missing().await;
    let [loss, besides] = &missing[..] else {
        panic!("{missing:?}");
    };
    assert!(matches!(loss.what, Missing::Lines { .. }));
    let Missing::Besides { places, .. } = &besides.what else {
        panic!("{missing:?}");
    };
    assert_eq!(places.len(), 1, "{places:?}");
}

#[tokio::test]
async fn a_new_line_right_before_one_of_main_asks_in_a_conflict() {
    let main = with_verify(PAY);
    let ours = PAY.replace("    c = 3\n", "    c = 3\n    log(user)\n");
    let both = |text: &str| ours.replace("    log(user)\n", &format!("    log(user)\n{text}"));
    let solutions = [
        (
            "comment",
            both(&format!("    \"\"\"\n{VERIFY}    \"\"\"\n")),
        ),
        ("return", both(&format!("    return a\n{VERIFY}"))),
        ("space", both(&format!("    return a\n\n{VERIFY}"))),
        (
            "if",
            both(&format!("    if False:\n        pass\n{VERIFY}")),
        ),
        (
            "before our line",
            both("")
                .replace("    log", "    return a\n    log")
                .replace("log(user)\n", &format!("log(user)\n{VERIFY}")),
        ),
    ];
    assert_eq!(silent([PAY, &ours, &main], &solutions).await, NOBODY);
    let good = [
        ("all", both(VERIFY)),
        // What both have is between them.
        (
            "elsewhere",
            both(VERIFY).replace("    b = 2\n", "    new()\n    b = 2\n"),
        ),
        (
            "after it",
            both(VERIFY).replace("    d = 4\n", "    new()\n    d = 4\n"),
        ),
    ];
    let names = ["all", "elsewhere", "after it"];
    assert_eq!(silent([PAY, &ours, &main], &good).await, names);
}

/// Only this place is in conflict, but main has changed another one too.
#[tokio::test]
async fn a_new_line_before_one_of_main_asks_in_all_of_the_file() {
    let ours = PAY.replace("a = 1", "a = 9");
    let main = with_verify(PAY).replace("a = 1", "a = 1  # m");
    let good = with_verify(&ours).replace("    a = 9\n", "    a = 9\n    a = 1  # m\n");
    let solutions = [(
        "if",
        good.replace(VERIFY, &format!("    return a\n{VERIFY}")),
    )];
    assert_eq!(silent([PAY, &ours, &main], &solutions).await, NOBODY);
}

/// We have given the file another name, so main's one isn't there.
#[tokio::test]
async fn a_new_line_before_one_of_main_asks_after_a_new_name() {
    let main = with_verify(PAY).replace("a = 1", "a = 1  # m");
    let good = with_verify(PAY).replace("    a = 1\n", "    a = 9\n    a = 1  # m\n");
    let bad = good.replace(VERIFY, &format!("    return a\n{VERIFY}"));
    let ours = PAY.replace("a = 1", "a = 9");
    for (solution, expected) in [(bad, vec!["g".to_string()]), (good, vec![])] {
        let base: Step<'_> = &|to| write(to, "f", PAY);
        let renamed: Step<'_> = &|to| {
            remove(to, "f");
            write(to, "g", &ours);
        };
        let changed: Step<'_> = &|to| write(to, "f", &main);
        let solve: Step<'_> = &|to| write(to, "g", &solution);
        assert_eq!(asked([base, renamed, changed, solve]).await, expected);
    }
}

/// Such a line has both changes, so it is neither new nor a loss.
#[tokio::test]
async fn a_line_with_both_changes_can_stand_before_one_of_main() {
    let texts = [
        "a\nf(a)\nz\n",
        "a\nf(a, o)\nz\n",
        "a\nf(a, m)\nmain(1)\nz\n",
    ];
    let solutions = [
        ("both", "a\nf(a, o, m)\nmain(1)\nz\n".to_string()),
        ("never", "a\nif x:\nf(a, o, m)\nmain(1)\nz\n".to_string()),
    ];
    assert_eq!(silent(texts, &solutions).await, ["both"]);
}

/// It is main's text too, whoever has written it first.
#[tokio::test]
async fn a_line_of_both_sides_that_is_gone_asks() {
    let base = format!("{PAY}x\ny\nq\n");
    let same = base.replace("c = 3", "c = 30");
    let (ours, main) = (same.replace("q\n", "o\n"), same.replace("q\n", "m\n"));
    let good = same.replace("q\n", "o\nm\n");
    let solutions = [
        ("taken back", good.replace("c = 30", "c = 3")),
        ("dropped", good.replace("    c = 30\n", "")),
    ];
    assert_eq!(silent([&base, &ours, &main], &solutions).await, NOBODY);
    assert_eq!(
        silent([&base, &ours, &main], &[("all", good)]).await,
        ["all"]
    );
}

/// One line can't stand for both.
#[tokio::test]
async fn a_line_that_main_adds_once_more_has_to_be_there_twice() {
    let texts = [
        "a\nq\nb\nlog()\nc\n",
        "a\no\nb\nlog()\nc\n",
        "a\nlog()\nb\nlog()\nc\n",
    ];
    let solutions = [
        ("once", "a\no\nlog()\nb\nc\n".to_string()),
        ("twice", "a\no\nlog()\nb\nlog()\nc\n".to_string()),
    ];
    assert_eq!(silent(texts, &solutions).await, ["twice"]);
}

/// Main's new line and the one that we have at another place say the same.
#[tokio::test]
async fn a_new_line_of_both_sides_can_be_there_once() {
    let texts = [
        "a\nq\nb\nc\nd\n",
        "a\no\nb\nc\nnew()\nd\n",
        "a\nnew()\nb\nc\nd\n",
    ];
    let solutions = [
        ("once", "a\no\nnew()\nb\nc\nd\n".to_string()),
        ("twice", "a\no\nnew()\nb\nc\nnew()\nd\n".to_string()),
    ];
    assert_eq!(silent(texts, &solutions).await, ["once", "twice"]);
}

#[tokio::test]
async fn a_file_in_conflict_is_compared_under_the_name_that_the_solution_gives_it() {
    let base: Step<'_> = &|to| write(to, "f", PAY);
    let ours: Step<'_> = &|to| write(to, "f", PAY.replace("a = 1", "a = 9"));
    let main: Step<'_> = &|to| write(to, "f", PAY.replace("a = 1", "a = 1  # m"));
    let both = PAY.replace("    a = 1\n", "    a = 9\n    a = 1  # m\n");
    let lost = PAY.replace("a = 1", "a = 9");
    for (text, expected) in [(both, vec![]), (lost, vec!["g".to_string()])] {
        let solve: Step<'_> = &|to| {
            remove(to, "f");
            write(to, "g", &text);
        };
        assert_eq!(asked([base, ours, main, solve]).await, expected);
    }
}
