use super::*;
use crate::domain::ChangeKind;
use crate::domain::samples::{at, pr_id};

const PATH: &str = "src/pay.rs";

/// Each line as in a diff, from this number on both sides.
fn rows(from: u32, lines: &[&str]) -> Vec<Row> {
    let (mut old, mut new) = (from, from);
    let next = |number: &mut u32| {
        *number += 1;
        Some(*number - 1)
    };
    let rows = lines.iter().map(|line| {
        let (sign, text) = line.split_at(1);
        let (kind, old, new) = match sign {
            "+" => (RowKind::Added, None, next(&mut new)),
            "-" => (RowKind::Removed, next(&mut old), None),
            _ => (RowKind::Same, next(&mut old), next(&mut new)),
        };
        Row {
            kind,
            old,
            new,
            text: text.into(),
        }
    });
    rows.collect()
}

fn file(path: &str, hunks: &[Vec<Row>]) -> FileChange {
    let hunk = |lines: &Vec<Row>| Hunk {
        header: "@@".into(),
        lines: lines.clone(),
    };
    FileChange {
        path: path.into(),
        old_path: None,
        kind: ChangeKind::Modified,
        added: 1,
        removed: 1,
        body: ChangeBody::Rows(hunks.iter().map(hunk).collect()),
    }
}

fn changes(head: &str, files: Vec<FileChange>) -> Changes {
    Changes {
        head: Sha(head.into()),
        files,
        is_cut: false,
    }
}

fn note(rows: &[Row]) -> LineRemark {
    let rows: Vec<&Row> = rows.iter().collect();
    LineRemark::about(PATH, &rows, "Why?").expect("lines")
}

fn draft(note: LineRemark) -> ReviewDraft {
    ReviewDraft {
        pr: pr_id(),
        head: Sha("a1".into()),
        verdict: None,
        body: String::new(),
        lines: vec![note],
        lost: Vec::new(),
        at: at(1),
    }
}

/// The side, the first line if there are several, and the last one.
fn place(note: &LineRemark) -> (Side, Option<u32>, u32) {
    (note.side, note.from, note.line)
}

#[test]
fn a_note_is_about_one_side_of_the_change() {
    let all = rows(10, &[" a", "-b", "-c", "+d", "+e", " f"]);
    for (range, expected, code) in [
        (0..1, (Side::New, None, 10), "a"),
        (1..2, (Side::Old, None, 11), "b"),
        (1..3, (Side::Old, Some(11), 12), "b\nc"),
        // What only went is meant, not what stands around it.
        (0..3, (Side::Old, Some(11), 12), "b\nc"),
        (3..5, (Side::New, Some(11), 12), "d\ne"),
        // Of a line that changed, the new one is meant.
        (1..5, (Side::New, Some(11), 12), "d\ne"),
        (0..6, (Side::New, Some(10), 13), "a\nd\ne\nf"),
    ] {
        let note = note(&all[range.clone()]);
        assert_eq!((place(&note), &*note.code), (expected, code), "{range:?}");
    }
    assert_eq!(LineRemark::about(PATH, &[], "Why?"), None);
}

#[test]
fn a_note_goes_along_with_its_lines() {
    let new = note(&rows(10, &["+let a = 1;", "+let b = 2;"]));
    let old = note(&rows(10, &["-let a = 1;"]));
    let later = rows(
        20,
        &[" fn pay() {", "-let a = 1;", "+let a = 1;", "+let b = 2;"],
    );
    let later = changes("b2", vec![file(PATH, &[rows(1, &["+use x;"]), later])]);

    let moved = draft(new).moved_to(&later);
    assert_eq!(moved.head, Sha("b2".into()));
    assert_eq!(place(&moved.lines[0]), (Side::New, Some(21), 22));
    assert_eq!(moved.lines[0].body, "Why?");
    assert_eq!(moved.lost, []);

    let moved = draft(old).moved_to(&later);
    assert_eq!(place(&moved.lines[0]), (Side::Old, None, 21));
}

#[test]
fn a_note_follows_its_file_to_another_name() {
    let line = rows(10, &["+let a = 1;"]);
    let renamed = FileChange {
        old_path: Some(PATH.into()),
        ..file("src/cash.rs", std::slice::from_ref(&line))
    };

    let moved = draft(note(&line)).moved_to(&changes("b2", vec![renamed]));

    assert_eq!(moved.lines[0].path, "src/cash.rs");
}

/// It must not stand at lines that the user didn't mean.
#[test]
fn a_note_without_a_certain_place_is_lost_but_kept() {
    let line = rows(10, &["+return None;"]);
    let note = note(&line);
    let too_large = FileChange {
        body: ChangeBody::TooLarge,
        ..file(PATH, &[])
    };
    for later in [
        vec![],
        vec![file("src/other.rs", std::slice::from_ref(&line))],
        vec![file(PATH, &[rows(10, &["+return Some(1);"])])],
        // It only went, or didn't.
        vec![file(PATH, &[rows(10, &["-return None;"])])],
        vec![file(PATH, &[line.clone(), rows(30, &["+return None;"])])],
        vec![too_large],
    ] {
        let moved = draft(note.clone()).moved_to(&changes("b2", later));
        assert_eq!(
            (&moved.lines[..], &moved.lost[..]),
            (&[][..], &[note.clone()][..])
        );
        // It stays lost when more commits come.
        let again = moved.moved_to(&changes(
            "c3",
            vec![file(PATH, std::slice::from_ref(&line))],
        ));
        assert_eq!((again.lines.len(), again.lost.len()), (0, 1));
    }

    let unknown = LineRemark {
        code: String::new(),
        ..note
    };
    let blank = changes("b2", vec![file(PATH, &[rows(10, &["+"])])]);
    assert_eq!(draft(unknown).moved_to(&blank).lost.len(), 1);
}

#[test]
fn nothing_moves_at_the_same_commit() {
    let before = draft(note(&rows(10, &["+let a = 1;"])));

    let after = before.clone().moved_to(&changes("a1", Vec::new()));

    assert_eq!(after, before);
}
