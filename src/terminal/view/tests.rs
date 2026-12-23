use super::*;
use crate::terminal::rows::Run;

fn row(text: &str) -> Row {
    Row {
        runs: vec![Run {
            text: text.to_owned(),
            width: u16::try_from(text.len()).expect("short"),
            ..Run::default()
        }],
        wraps: false,
    }
}

fn view(rows: &[&str]) -> View {
    let size = Size {
        columns: 10,
        rows: u16::try_from(rows.len()).expect("few"),
    };
    View {
        rows: rows.iter().map(|text| row(text)).collect(),
        ..View::blank(size)
    }
}

fn assert_applies(old: &View, new: &View) -> Changes {
    let changes = new.changes_since(old);
    let mut view = old.clone();
    changes.clone().apply(&mut view);
    assert_eq!(&view, new);
    changes
}

#[test]
fn nothing_changed_is_empty() {
    let view = view(&["a", "b"]);

    assert!(view.changes_since(&view).is_empty());
}

#[test]
fn only_changed_rows_are_sent() {
    let changes = assert_applies(&view(&["a", "b", "c"]), &view(&["a", "x", "c"]));

    assert_eq!(changes.rows, [(1, row("x"))]);
    assert_eq!((changes.size, changes.title), (None, None));
}

#[test]
fn a_view_can_grow_and_shrink() {
    assert_applies(&view(&["a"]), &view(&["a", "b", "c"]));
    assert_applies(&view(&["a", "b", "c"]), &view(&["b"]));
    let blank = View::blank(view(&["a", "b"]).size);
    let changes = assert_applies(&view(&["a"]), &blank);
    assert_eq!(changes.rows, [(0, Row::default())]);
}

#[test]
fn all_else_that_changes_is_sent() {
    let old = view(&["a"]);
    let new = View {
        title: "new".into(),
        cursor: Cursor {
            column: 3,
            shape: CursorShape::Bar,
            ..Cursor::default()
        },
        modes: Modes {
            paste_marks: true,
            ..Modes::default()
        },
        ..old.clone()
    };

    assert_applies(&old, &new);
    assert_applies(&new, &old);
}

#[test]
fn changes_for_another_view_do_no_harm() {
    let changes = view(&["a", "b", "c"]).changes_since(&view(&["x", "y", "z"]));
    let mut other = view(&["q"]);

    changes.apply(&mut other);

    assert_eq!(other.rows, [row("a")]);
}
