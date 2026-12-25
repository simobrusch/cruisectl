//! Notes on lines of code, and the review that takes them to GitHub.

use crossterm::event::KeyCode;
use cruisectl::domain::*;
use cruisectl::protocol::{ActionOutcome, DraftRequest, ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use jiff::SignedDuration;

use super::detail_support::*;
use super::support::*;

/// Of Lena, who waits for a review of Alex.
const HERS: u32 = 91;
const PATH: &str = "src/auth/token.rs";

fn head() -> Sha {
    let mut s = snapshot();
    pr_in(&mut s, HERS).head.clone()
}

/// Her changes, with the cursor on the first added line.
fn changes(s: Snapshot) -> Ui {
    let mut ui = tab(s, pr(HERS), "4");
    ui.size = (100, 40);
    ui.keys("]c");
    ui
}

fn lines() -> Vec<Row> {
    let content = wait(
        cruisectl::demo::ports(now())
            .github
            .look(&Subject::Changes(pr_id(HERS))),
    );
    let Ok(Content::Changes(changes)) = content else {
        panic!("no changes");
    };
    let ChangeBody::Rows(hunks) = &changes.files[0].body else {
        panic!("no lines");
    };
    hunks[0].lines.clone()
}

/// The rows of the first change.
fn first_change() -> Vec<Row> {
    let is_changed = |row: &Row| matches!(row.kind, RowKind::Added | RowKind::Removed);
    let rows = lines().into_iter().skip_while(|row| !is_changed(row));
    rows.take_while(is_changed).collect()
}

fn note(body: &str) -> LineRemark {
    let rows = first_change();
    LineRemark::about(PATH, &[&rows[0]], body).expect("a line")
}

fn draft(lines: Vec<LineRemark>) -> ReviewDraft {
    ReviewDraft {
        pr: pr_id(HERS),
        head: head(),
        verdict: None,
        body: String::new(),
        lines,
        lost: Vec::new(),
        at: now(),
    }
}

/// What the form asks the engine about the notes.
fn asks(effects: &[Effect]) -> (u64, DraftRequest) {
    let mut asked = effects.iter().filter_map(|effect| match effect {
        Effect::Send(ToEngine::Draft { ask, request }) => Some((*ask, request.clone())),
        _ => None,
    });
    let found = asked.next();
    found.unwrap_or_else(|| panic!("no question about notes: {effects:?}"))
}

/// Answers it. Returns what the app does next.
fn answers(ui: &mut Ui, ask: u64, draft: Option<ReviewDraft>) -> Vec<Effect> {
    let answer = Ok(draft.map(Box::new));
    ui.app.on_message(ToUi::Draft { ask, answer });
    ui.buffer();
    ui.app.on_tick(now())
}

/// The form after this key, with these notes on the computer.
fn form(ui: &mut Ui, key: &str, notes: Option<ReviewDraft>) -> Vec<Effect> {
    let effects = ui.keys(key);
    let (ask, request) = asks(&effects);
    assert_eq!(request, DraftRequest::Read(pr_id(HERS)));
    answers(ui, ask, notes)
}

fn kept(effects: &[Effect]) -> (u64, ReviewDraft) {
    match asks(effects) {
        (ask, DraftRequest::Keep(draft)) => (ask, *draft),
        other => panic!("{other:?}"),
    }
}

fn sent(effects: &[Effect]) -> Deed {
    let deed = effects.iter().find_map(|effect| match effect {
        Effect::Send(ToEngine::Do {
            errand,
            consent: Consent::None,
            ..
        }) => Some(errand.deed.clone()),
        _ => None,
    });
    deed.unwrap_or_else(|| panic!("no deed: {effects:?}"))
}

fn review(verdict: ReviewKind, body: &str, lines: Vec<LineRemark>) -> Deed {
    Deed::Review {
        pr: pr_id(HERS),
        head: head(),
        verdict,
        body: body.into(),
        lines,
    }
}

#[track_caller]
fn shows(ui: &Ui, texts: &[&str]) {
    for text in texts {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
}

/// The form with notes about an older commit. It has to read the changes to know where
/// they belong, and GitHub has these.
fn form_with_old(ui: &mut Ui, key: &str, notes: ReviewDraft, change: impl Fn(&mut Changes)) {
    let effects = form(ui, key, Some(notes));
    let mut looks = effects.into_iter().filter_map(|effect| match effect {
        Effect::Send(ToEngine::Look { ask, at }) => Some((ask, at)),
        _ => None,
    });
    let asked = looks.next().expect("a question about the changes");
    has_changes(ui, asked, change);
}

fn has_changes(ui: &mut Ui, (ask, at): (u64, Subject), change: impl Fn(&mut Changes)) {
    assert_eq!(at, Subject::Changes(pr_id(HERS)));
    let content = wait(cruisectl::demo::ports(now()).github.look(&at));
    let Ok(Content::Changes(mut changes)) = content else {
        panic!("no changes");
    };
    change(&mut changes);
    let answer = Ok(Box::new(Content::Changes(changes)));
    ui.app.on_message(ToUi::Look { ask, at, answer });
    ui.buffer();
}

#[test]
fn a_note_on_a_line_stays_on_this_computer() {
    let mut ui = changes(snapshot());
    form(&mut ui, "c", None);
    insta::assert_snapshot!(ui.text());
    ui.keys("Why?");
    let (ask, saved) = kept(&ui.ctrl('s'));
    assert_eq!(
        saved,
        ReviewDraft {
            at: saved.at,
            ..draft(vec![note("Why?")])
        }
    );

    let next = answers(&mut ui, ask, Some(saved));
    let is_deed = |effect: &Effect| matches!(effect, Effect::Send(ToEngine::Do { .. }));
    assert!(!next.iter().any(is_deed), "{next:?}");
    assert!(!ui.shows("Note on"), "{}", ui.text());
    assert!(!ui.shows("Throw your text away?"), "{}", ui.text());
}

#[test]
fn a_note_can_be_about_several_lines() {
    let mut ui = changes(snapshot());
    let rows = first_change();
    ui.keys("V");
    for _ in 1..rows.len() {
        ui.keys("j");
    }
    form(&mut ui, "c", None);
    ui.keys("All of it");
    let (ask, saved) = kept(&ui.ctrl('s'));
    let rows: Vec<&Row> = rows.iter().collect();
    let expected = LineRemark::about(PATH, &rows, "All of it").expect("lines");
    assert_eq!(saved.lines, [expected]);
    // The selection has done its work.
    answers(&mut ui, ask, Some(saved));
    ui.key(ESC);
    assert!(
        !ui.shows("Token refresh") || !ui.shows(PATH),
        "{}",
        ui.text()
    );
}

#[test]
fn a_second_note_goes_beside_the_first() {
    let other = LineRemark {
        line: 900,
        ..note("Other")
    };
    let mut ui = changes(snapshot());
    form(&mut ui, "c", Some(draft(vec![other.clone()])));
    ui.keys("New");
    let (_, saved) = kept(&ui.ctrl('s'));
    assert_eq!(saved.lines, [other, note("New")]);
}

#[test]
fn a_note_can_be_changed_and_deleted() {
    let mut ui = changes(snapshot());
    form(&mut ui, "c", Some(draft(vec![note("Old")])));
    shows(&ui, &["Old", "Ctrl+x Delete"]);
    ui.keys("er");
    let (_, saved) = kept(&ui.ctrl('s'));
    assert_eq!(saved.lines, [note("Older")]);

    let mut ui = changes(snapshot());
    form(&mut ui, "c", Some(draft(vec![note("Old")])));
    let (_, request) = asks(&ui.ctrl('x'));
    assert_eq!(request, DraftRequest::Drop(pr_id(HERS)));
}

#[test]
fn a_note_that_is_not_saved_stays_open() {
    let mut ui = changes(snapshot());
    form(&mut ui, "c", None);
    ui.keys("Why?");
    let (ask, _) = kept(&ui.ctrl('s'));
    let answer = Err("The disk is full.".into());
    ui.app.on_message(ToUi::Draft { ask, answer });
    ui.buffer();
    ui.app.on_tick(now());
    shows(&ui, &["Note on", "Why?", "The disk is full."]);
}

#[test]
fn a_note_needs_a_line_of_code() {
    let mut ui = tab(snapshot(), pr(HERS), "4");
    assert_eq!(ui.keys("c"), []);
    shows(&ui, &["Go to a line of code first."]);
}

#[test]
fn a_note_is_about_one_part_of_a_file() {
    let mut ui = tab(snapshot(), pr(85), "4");
    ui.keys("]cVG");
    assert_eq!(ui.keys("c"), []);
    shows(&ui, &["Select lines of one part of a file."]);
}

#[test]
fn notes_stand_below_their_lines() {
    let lost = LineRemark {
        path: "src/gone.rs".into(),
        ..note("This one is lost.")
    };
    let mine = ReviewDraft {
        lost: vec![lost],
        ..draft(vec![note("Why not the old one?\nIt worked.")])
    };
    let mut ui = changes(with(|s| s.reviews.push(mine)));
    insta::assert_snapshot!(ui.text());
    // A copy has the code only.
    ui.keys("Vjj");
    let effects = ui.keys("y");
    let [Effect::Copy(text)] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert_eq!(*text, first_change()[0].code().0);
}

/// The notes don't go out one by one, which would be a mail each.
#[test]
fn one_review_for_all_notes() {
    let notes = vec![
        note("Why?"),
        LineRemark {
            line: 900,
            ..note("And here?")
        },
    ];
    for (key, verdict) in [
        ("a", ReviewKind::Approve),
        ("x", ReviewKind::RequestChanges),
    ] {
        let mut ui = changes(snapshot());
        form(&mut ui, key, Some(draft(notes.clone())));
        shows(&ui, &["2 notes on lines:", "Why?", "And here?"]);
        ui.keys("Two questions");
        let expected = review(verdict, "Two questions", notes.clone());
        assert_eq!(sent(&ui.ctrl('s')), expected);
    }
}

#[test]
fn an_approval_needs_no_text_and_the_others_do() {
    let mut ui = changes(snapshot());
    form(&mut ui, "a", None);
    insta::assert_snapshot!(ui.text());
    assert_eq!(
        sent(&ui.ctrl('s')),
        review(ReviewKind::Approve, "", Vec::new())
    );

    let mut ui = changes(snapshot());
    form(&mut ui, "x", None);
    assert_eq!(ui.ctrl('s'), []);
    shows(&ui, &["GitHub wants a text for this."]);
    ui.click("Comment");
    assert_eq!(ui.ctrl('s'), []);
}

#[test]
fn nothing_is_sent_before_the_notes_are_here() {
    let mut ui = changes(snapshot());
    let (_, request) = asks(&ui.keys("a"));
    assert_eq!(request, DraftRequest::Read(pr_id(HERS)));
    assert_eq!(ui.ctrl('s'), []);
    shows(&ui, &["Wait until your notes are here."]);
}

/// They were written about an older commit, and the code is still there, further down.
#[test]
fn notes_move_with_their_lines_before_they_go_out() {
    let old = ReviewDraft {
        head: Sha("0ld".into()),
        lines: vec![LineRemark {
            line: 900,
            ..note("Why?")
        }],
        ..draft(Vec::new())
    };
    let mut ui = changes(snapshot());
    form_with_old(&mut ui, "a", old, |_| {});
    shows(&ui, &["1 note on lines:"]);
    // The engine has to know first what goes out.
    let (ask, moved) = kept(&ui.ctrl('s'));
    assert_eq!(
        (moved.head.clone(), &moved.lines[..]),
        (head(), &[note("Why?")][..])
    );
    let effects = answers(&mut ui, ask, Some(moved));
    let expected = review(ReviewKind::Approve, "", vec![note("Why?")]);
    assert_eq!(sent(&effects), expected);
}

#[test]
fn a_note_without_a_line_goes_into_the_text() {
    let old = ReviewDraft {
        head: Sha("0ld".into()),
        lines: vec![LineRemark {
            code: "gone();".into(),
            ..note("Why?")
        }],
        ..draft(Vec::new())
    };
    let mut ui = changes(snapshot());
    form_with_old(&mut ui, "x", old, |_| {});
    shows(&ui, &["1 note without a line in these changes:"]);
    assert_eq!(ui.ctrl('s'), []);
    shows(&ui, &["Some notes have no line any more."]);

    ui.ctrl('t');
    let (ask, moved) = kept(&ui.ctrl('s'));
    assert_eq!((moved.lines.len(), moved.lost.len()), (0, 0));
    let effects = answers(&mut ui, ask, Some(moved));
    let text = format!("{PATH}:{}: Why?", note("").line);
    assert_eq!(
        sent(&effects),
        review(ReviewKind::RequestChanges, &text, Vec::new())
    );
}

#[test]
fn a_review_is_never_about_commits_that_nobody_saw() {
    let old = ReviewDraft {
        head: Sha("0ld".into()),
        ..draft(vec![note("Why?")])
    };
    let mut ui = changes(snapshot());
    form_with_old(&mut ui, "a", old, |changes| {
        changes.head = Sha("feedfeed".into());
    });
    shows(&ui, &["New commits came since you looked."]);
    assert_eq!(ui.ctrl('s'), []);

    // They can also come while the form is open.
    let old = ReviewDraft {
        head: Sha("0ld".into()),
        ..draft(vec![note("Why?")])
    };
    let mut ui = changes(snapshot());
    form_with_old(&mut ui, "a", old, |_| {});
    let asked = ui.looks_for(now() + SignedDuration::from_mins(1));
    has_changes(&mut ui, asked.expect("another look"), |changes| {
        changes.head = Sha("feedfeed".into());
    });
    shows(&ui, &["New commits came since you looked."]);
    assert_eq!(ui.ctrl('s'), []);

    // The list can know them before the changes are read again.
    let mut ui = changes(snapshot());
    show(
        &mut ui,
        with(|s| pr_in(s, HERS).head = Sha("feedfeed".into())),
    );
    form(&mut ui, "a", None);
    let Deed::Review { head: about, .. } = sent(&ui.ctrl('s')) else {
        panic!("no review");
    };
    assert_eq!(about, head());
}

#[test]
fn on_your_own_code_you_can_only_comment() {
    let mut ui = tab(snapshot(), pr(83), "4");
    let effects = ui.keys("a");
    let (ask, _) = asks(&effects);
    answers(&mut ui, ask, None);
    shows(&ui, &["This is yours"]);
    assert!(!ui.shows("Request changes"), "{}", ui.text());
    ui.keys("For later");
    let Deed::Review { verdict, .. } = sent(&ui.ctrl('s')) else {
        panic!("no review");
    };
    assert_eq!(verdict, ReviewKind::Comment);
}

/// After a failed request the form is there again, with all of it.
#[test]
fn a_review_that_was_not_sent_is_not_lost() {
    let mut ui = changes(snapshot());
    form(&mut ui, "x", None);
    ui.keys("Please test it");
    let effects = ui.ctrl('s');
    let Some(Effect::Send(ToEngine::Do { id, .. })) = effects.first() else {
        panic!("{effects:?}");
    };
    let failed = ActionOutcome::Failed("GitHub can't be reached.".into());
    ui.app.on_message(outcome(*id, failed));
    shows(&ui, &["Please test it"]);
    ui.key(ESC);
    shows(&ui, &["Throw your text away?"]);
}

/// Where the page says that a deployment waits, the same keys are about that.
#[test]
fn on_the_checks_no_key_is_about_the_code() {
    for number in [83, HERS] {
        for key in ["a", "x"] {
            let mut ui = tab(snapshot(), pr(number), "6");
            let effects = ui.keys(key);
            let is_draft = |effect: &Effect| matches!(effect, Effect::Send(ToEngine::Draft { .. }));
            assert!(!effects.iter().any(is_draft), "{effects:?}");
            assert!(!ui.shows("Verdict >"), "{}", ui.text());
        }
    }
}

#[test]
fn the_list_of_a_right_click_has_all_of_it() {
    let mut ui = changes(snapshot());
    ui.right_click(PATH);
    ui.key(ESC);
    ui.keys("]c");
    let line = first_change()[0].code().0.trim().to_string();
    ui.right_click(&line);
    shows(
        &ui,
        &[
            "Write a note on these lines (c)",
            "Approve the code (a)",
            "Request changes (x)",
            "Send to the team (p)",
            "Merge (:merge)",
        ],
    );
    let effects = ui.click("Approve the code");
    assert_eq!(asks(&effects).1, DraftRequest::Read(pr_id(HERS)));
    shows(&ui, &["Verdict >"]);
    ui.key(KeyCode::Esc);
}
