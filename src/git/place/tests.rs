use std::time::Duration;

use super::super::hunks::lines;
use super::*;

/// The four versions of a place, with words for lines.
fn lacks_in(
    [base, main, ours, now]: [&str; 4],
    file: &InFile,
    elsewhere: &mut Elsewhere,
) -> (String, String) {
    let texts = [base, main, ours, now].map(|text| text.replace(' ', "\n").replace('_', " "));
    let [base, main, ours, now] = [0, 1, 2, 3].map(|at| lines(texts[at].as_bytes()));
    let place = Place {
        base: &base,
        main: &main,
        ours: &ours,
        now: &now,
    };
    let until = Instant::now() + Duration::from_secs(60);
    let lacks = place.lacks(file, elsewhere, until).expect("in time");
    let text = |lines: Lines<'_>| {
        let text = String::from_utf8(lines.join(&b' ')).expect("text");
        text.replace('\n', " ")
    };
    (text(lacks.added), text(lacks.removed))
}

fn lacks(versions: [&str; 4]) -> (String, String) {
    lacks_in(versions, &InFile::default(), &mut Elsewhere::default())
}

fn both(added: &str, removed: &str) -> (String, String) {
    (added.to_string(), removed.to_string())
}

/// Each has the old lines, those of main, ours, and those of the solution.
#[test]
fn a_solution_with_all_of_main_lacks_nothing() {
    for versions in [
        ["", "m1 m2", "o1", "o1 m1 m2"],
        ["", "m1 m2", "o1", "m2 o1 m1"],
        ["a", "m1", "o1", "m1"],
        ["a", "m1", "o1", "o1 m1"],
        // Main has deleted b, and we have added c.
        ["a b", "a", "a b c", "a c"],
        ["a b", "", "a b c", "c"],
        // A new last bracket is no loss as long as the words are there.
        ["", "m1 } }", "o1 }", "o1 m1 }"],
        // Both have changed the same line.
        ["f(a)", "f(a,m)", "f(o)", "f(o,m)"],
        ["f(a,b)", "f(a)", "f(a,b,c)", "f(a,c)"],
        ["v0", "v2", "o2", "o,v2"],
        ["a.b(c).d(e)", "c.d(e)", "a.b(c).d(o.p(e))", "c.d(o.p(e))"],
        // Each has taken out something else.
        ["f(a,b,c)", "f(a,b)", "f(a,c)", "f(a)"],
        ["use:.a(b)", "use:..a(b)", "use:.a(b,o)", "use:..a(b,o)"],
    ] {
        assert_eq!(lacks(versions), both("", ""), "{versions:?}");
    }
}

#[test]
fn what_is_missing_is_named() {
    for (versions, added, removed) in [
        (["", "m1 m2", "o1", "o1 m1"], "m2", ""),
        (["", "m1 }", "o1 }", "o1 }"], "m1", ""),
        (["", "m1", "o1", ""], "m1", ""),
        (["", "m1 m1", "o1", "o1 m1"], "m1 m1", ""),
        (["a", "m1", "o1", "new"], "m1", ""),
        (["f(a)", "f(a,m)", "f(o)", "f(new)"], "f(a,m)", ""),
        // The word is there, but only once.
        (["", "f(m) g(m)", "o1", "h(m)"], "f(m) g(m)", ""),
        // What main has taken out of the line is still in it.
        (["f(a,b)", "f(a)", "f(a,b,c)", "f(a,b,d)"], "f(a)", ""),
        (["f(a,b,c)", "f(a,b)", "f(a,c)", "f(c)"], "f(a,b)", ""),
        // Its new word is there, but in a line of ours.
        (
            ["v3/a v3/b", "v4/a v4/b", "v3/a v3/b v3/o", "v4/b v4/o"],
            "v4/a",
            "",
        ),
        // One line isn't the solution of two.
        (["", "f(a,b) f(b,a)", "o", "f(a,b,o)"], "f(b,a)", ""),
        // Without a word of its own, nobody can tell.
        (["f(a,b)", "f(b,a)", "f(a,b,c)", "f(a,b,d)"], "f(b,a)", ""),
        (["a<b", "a<=b&&m", "a<c", "a<b&&m"], "a<=b&&m", ""),
        (["if:a", "if:!a", "if:a,b", "if:!b"], "if:!a", ""),
        (["a b", "a", "a b c", "a b c"], "", "b"),
        (["a b", "m1", "a b c", "m1 b"], "", "b"),
        // All of it was deleted by main.
        (["a", "", "o1", "o1"], "", "a"),
        (["a", "", "o1", "new"], "", "a"),
        // Only a sign.
        (["", "}", "o1", "o1"], "}", ""),
    ] {
        let expected = both(added, removed);
        assert_eq!(lacks(versions), expected, "{versions:?}");
    }
}

#[test]
fn the_order_of_main_counts() {
    assert_eq!(lacks(["a b c", "c a b", "a b1 c", "a b c"]).0, "c");
    assert_eq!(
        lacks(["a b c", "c a b", "a b1 c", "c a b b1"]),
        both("", "")
    );
    // Nothing else tells that something was moved.
    assert_eq!(lacks(["a b", "b a", "a b1", "a b1"]).0, "b a");
}

/// `_` stands for a space here.
#[test]
fn space_only_counts_if_main_has_changed_nothing_else() {
    assert_eq!(lacks(["", "_m1", "o1", "o1 __m1"]), both("", ""));
    assert_eq!(lacks(["a b", "_a b", "a o1", "a o1 b"]).0, " a");
    // Another depth than both had, since both have put it into a block.
    assert_eq!(lacks(["a b", "_a b", "a o1", "__a o1 b"]), both("", ""));
}

fn counts(text: &str) -> Counts {
    Counts::of(&lines(text.replace(' ', "\n").as_bytes()))
}

#[test]
fn a_line_can_be_in_another_place_of_the_file() {
    let file = |ours: &str, main: &str, now: &str| InFile {
        path: "a".into(),
        ours: counts(ours),
        main: counts(main),
        now: counts(now),
    };
    let versions = ["", "m1", "o1", "o1"];
    let mut none = Elsewhere::default();
    let moved = file("o1", "m1", "o1 x m1");
    assert_eq!(lacks_in(versions, &moved, &mut none), both("", ""));
    // It was there before.
    let old = file("m1 o1", "m1", "m1 o1");
    assert_eq!(lacks_in(versions, &old, &mut none), both("m1", ""));
}

#[test]
fn a_line_of_another_file_counts_once() {
    let versions = ["", "m(1,2) m3", "o1", "o1"];
    let file = InFile {
        path: "a".into(),
        ..InFile::default()
    };
    let (path, nothing) = (Path::new("b"), Counts::default());
    let mut elsewhere = Elsewhere::default();
    elsewhere.note(
        path,
        &counts("m(1,2) m(1,2) m3 m3"),
        &[&nothing, &counts("m(1,2) m3")],
    );
    assert_eq!(lacks_in(versions, &file, &mut elsewhere), both("", ""));
    let all = both("m(1,2) m3", "");
    assert_eq!(lacks_in(versions, &file, &mut elsewhere), all);
    // Not what was added in this file itself.
    elsewhere.note(&file.path, &counts("m(1,2) m3"), &[&nothing]);
    assert_eq!(lacks_in(versions, &file, &mut elsewhere), all);
    // This could be any line.
    elsewhere.note(path, &counts("m3"), &[&nothing]);
    assert_eq!(lacks_in(versions, &file, &mut elsewhere), all);

    // We had moved the line, and it was deleted there.
    let deleted = ["a b", "a", "", ""];
    let mut elsewhere = Elsewhere::default();
    elsewhere.note(path, &nothing, &[&counts("b")]);
    assert_eq!(lacks_in(deleted, &file, &mut elsewhere), both("", ""));
}
