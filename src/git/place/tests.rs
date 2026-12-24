use std::time::Duration;

use super::super::hunks::{Hunk, lines};
use super::*;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

/// The four versions of a place, with words for lines. `_` stands for a space.
fn lacks(versions: [&str; 4]) -> (String, String) {
    let texts = versions.map(|text| text.replace(' ', "\n").replace('_', " "));
    let [base, main, ours, now] = [0, 1, 2, 3].map(|at| lines(texts[at].as_bytes()));
    let place = Place {
        base,
        main,
        ours,
        now,
    };
    let lacks = place.lacks(soon()).expect("in time");
    let text = |lines: Lines<'_>| {
        let text = String::from_utf8(lines.join(&b'\n')).expect("text");
        text.replace(' ', "_").replace('\n', " ")
    };
    (text(lacks.added), text(lacks.removed))
}

fn both(added: &str, removed: &str) -> (String, String) {
    (added.to_string(), removed.to_string())
}

/// Each has the old lines, those of main, ours, and those of the solution.
#[test]
fn a_solution_with_all_of_main_lacks_nothing() {
    for versions in [
        ["", "m1 m2", "o1", "o1 m1 m2"],
        ["", "m1 m2", "o1", "m1 o1 m2"],
        ["", "m1", "o1", "o1 m1_"],
        ["a", "m1", "o1", "m1"],
        ["a", "m1", "o1", "o1 m1"],
        // Main has deleted b, and we have added c.
        ["a b", "a", "a b c", "a c"],
        ["a b", "", "a b c", "c"],
        // A bracket is no loss as long as the other lines are there.
        ["", "m1 } }", "o1 }", "o1 m1 }"],
        // Both have changed the same line.
        ["f(a)", "f(a,m)", "f(o)", "f(o,m)"],
        ["f(a,b)", "f(a)", "f(a,b,c)", "f(a,c)"],
        ["x f(a) y", "x f(a,m) y", "o f(a,o) y", "o f(a,o,m) y"],
        // Both have made the same change there.
        ["x y", "x2 y m", "x2 y o", "x2 y o m"],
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
        (["", "m1 m1", "o1", "o1 m1"], "m1", ""),
        (["a", "m1", "o1", "new"], "m1", ""),
        (["f(a)", "f(a,m)", "f(o)", "f(new)"], "f(a,m)", ""),
        (["", "f(m) g(m)", "o1", "h(m)"], "f(m) g(m)", ""),
        (["f(a,b)", "f(a)", "f(a,b,c)", "f(a,b,d)"], "f(a)", ""),
        // One line isn't the solution of two, and no solution without our change.
        (
            ["f(a)", "f(a,m) f(a,m)", "f(a,o)", "f(a,o,m)"],
            "f(a,m)",
            "",
        ),
        (["", "f(a,b)", "o", "f(a,b,o)"], "f(a,b)", ""),
        // Both have added the line, so it has to be there twice.
        (["", "b l", "a l", "a l b"], "l", ""),
        (["", "b l", "a l", "b a l"], "l", ""),
        // Main's lines are still there in full.
        (["a b", "a", "a b c", "a b c"], "", "b"),
        (["a b", "m1", "a b c", "m1 b"], "", "b"),
        // We have changed what main has deleted.
        (["a", "", "o1", "o1"], "", "o1"),
        (["a", "", "o1", "new"], "", "new"),
        (["", "}", "o1", "o1"], "}", ""),
        (["", "m1 ---", "o1", "o1 m1"], "---", ""),
    ] {
        let expected = both(added, removed);
        assert_eq!(lacks(versions), expected, "{versions:?}");
    }
}

#[test]
fn the_order_of_main_counts() {
    assert_eq!(lacks(["", "m1 m2", "o1", "m2 o1 m1"]).1, "");
    assert_ne!(lacks(["", "m1 m2", "o1", "m2 o1 m1"]).0, "");
    assert_eq!(lacks(["a b c", "c a b", "a b1 c", "a b c"]).0, "c");
    let good = ["a b c", "c a b", "a b1 c", "c a b b1"];
    assert_eq!(lacks(good), both("", ""));
    assert_ne!(lacks(["a b", "b a", "a b1", "a b1"]).0, "");
    // The order is ours.
    let ours = ["a b c d", "a b c m", "b c a d", "b c a m"];
    assert_eq!(lacks(ours), both("", ""));
}

#[test]
fn the_space_at_the_start_counts() {
    assert_eq!(lacks(["", "_m1", "o1", "o1 __m1"]), both("_m1", ""));
    assert_eq!(lacks(["a b", "_a b", "a o1", "a o1 b"]), both("_a", "a"));
}

#[test]
fn conflicts_with_nothing_between_them_share_a_place() {
    let conflict = |main| {
        Part::Conflict(Hunk {
            main: lines(main),
            ..Hunk::default()
        })
    };
    let clean = |text| Part::Clean(lines(text));
    let parts = [
        clean(b"1\n2"),
        conflict(b"m"),
        clean(b"mid"),
        conflict(b"m"),
        clean(b"3"),
        conflict(b"n"),
    ];
    let now = lines(b"0\n1\n2\na\nm\nnew\n3");

    let found = places(&parts, &now, soon()).expect("in time");

    let found: Vec<_> = found
        .iter()
        .map(|(at, x)| (*at, x.main.len(), x.now.len()))
        .collect();
    assert_eq!(found, [(4, 3, 3), (8, 1, 0)]);
    assert!(places(&parts, &now, Instant::now()).is_none());
}

#[test]
fn a_big_place_is_compared_in_time() {
    let text = |name: &str| {
        (0..20_000)
            .map(|at| format!("{name}({at}, x{at});\n"))
            .collect()
    };
    let texts: [String; 3] = ["main", "ours", "other"].map(text);
    let [main, ours, other] = [0, 1, 2].map(|at| lines(texts[at].as_bytes()));
    let place = Place {
        base: Vec::new(),
        main,
        ours,
        now: other,
    };
    assert_eq!(place.lacks(soon()).expect("in time").added.len(), 20_000);
    assert_eq!(place.lacks(Instant::now()), None);
}
