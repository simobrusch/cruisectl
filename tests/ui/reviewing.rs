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

fn file() -> FileChange {
    let content = wait(
        cruisectl::demo::ports(now())
            .github
            .look(&Subject::Changes(pr_id(HERS))),
    );
    let Ok(Content::Changes(mut changes)) = content else {
        panic!("no changes");
    };
    changes.files.remove(0)
}

/// The rows of the first change.
fn first_change() -> Vec<Row> {
    let is_changed = |row: &Row| matches!(row.kind, RowKind::Added | RowKind::Removed);
    let ChangeBody::Rows(hunks) = file().body else {
        panic!("no lines");
    };
    let rows = hunks[0].lines.iter().cloned();
    let rows = rows.skip_while(|row| !is_changed(row));
    rows.take_while(is_changed).collect()
}

/// As the form makes it.
fn note(body: &str) -> LineRemark {
    let rows = first_change();
    let note = LineRemark::about(PATH, &[&rows[0]], body).expect("a line");
    note.within(&file())
}

/// As the engine keeps it.
fn known(id: u128, body: &str) -> LineRemark {
    LineRemark {
        id: uuid::Uuid::from_u128(id),
        ..note(body)
    }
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

/// The note that is changed, and what stands there instead.
fn saved(effects: &[Effect]) -> (u64, Option<LineRemark>, Option<LineRemark>) {
    match asks(effects) {
        (
            ask,
            DraftRequest::Note {
                pr,
                head: at,
                was,
                now,
            },
        ) => {
            assert_eq!((pr, at), (pr_id(HERS), head()));
            (ask, was.map(|note| *note), now.map(|note| *note))
        }
        other => panic!("{other:?}"),
    }
}

/// The notes as the engine has them, and where they are now.
fn moved(effects: &[Effect]) -> (u64, ReviewDraft, ReviewDraft) {
    match asks(effects) {
        (ask, DraftRequest::Move { was, now }) => (ask, *was, *now),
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
    let (ask, was, now) = saved(&ui.ctrl('s'));
    assert_eq!((was, now), (None, Some(note("Why?"))));

    let next = answers(&mut ui, ask, Some(draft(vec![known(1, "Why?")])));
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
    let (ask, _, now) = saved(&ui.ctrl('s'));
    let rows: Vec<&Row> = rows.iter().collect();
    let expected = LineRemark::about(PATH, &rows, "All of it").expect("lines");
    let expected = expected.within(&file());
    assert_eq!(now.as_ref(), Some(&expected));
    // The selection has done its work.
    answers(&mut ui, ask, Some(draft(vec![expected])));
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
    form(&mut ui, "c", Some(draft(vec![other])));
    ui.keys("New");
    let (_, was, now) = saved(&ui.ctrl('s'));
    assert_eq!((was, now), (None, Some(note("New"))));
}

#[test]
fn a_note_can_be_changed_and_deleted() {
    let mut ui = changes(snapshot());
    form(&mut ui, "c", Some(draft(vec![known(1, "Old")])));
    shows(&ui, &["Old", "Ctrl+x Delete"]);
    ui.keys("er");
    let (_, was, now) = saved(&ui.ctrl('s'));
    assert_eq!((was, now), (Some(known(1, "Old")), Some(note("Older"))));

    let mut ui = changes(snapshot());
    form(&mut ui, "c", Some(draft(vec![known(1, "Old")])));
    let (_, was, now) = saved(&ui.ctrl('x'));
    assert_eq!((was, now), (Some(known(1, "Old")), None));
}

#[test]
fn a_note_that_is_not_saved_stays_open() {
    let mut ui = changes(snapshot());
    form(&mut ui, "c", None);
    ui.keys("Why?");
    let (ask, ..) = saved(&ui.ctrl('s'));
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
fn old_notes() -> ReviewDraft {
    ReviewDraft {
        head: Sha("0ld".into()),
        lines: vec![LineRemark {
            line: 900,
            ..known(1, "Why?")
        }],
        ..draft(Vec::new())
    }
}

/// Where the first of them is now.
fn new_place() -> LineRemark {
    LineRemark {
        written_at: Some(900),
        ..known(1, "Why?")
    }
}

#[test]
fn notes_move_with_their_lines_before_they_go_out() {
    let mut ui = changes(snapshot());
    form_with_old(&mut ui, "a", old_notes(), |_| {});
    let line = note("").line;
    shows(
        &ui,
        &[
            "1 note on lines, 1 moved since:",
            &format!("{PATH}:{line} (was 900) Why?"),
        ],
    );
    // The engine has to know first what goes out.
    let (ask, was, now) = moved(&ui.ctrl('s'));
    assert_eq!(was, old_notes());
    assert_eq!((&now.head, &now.lines[..]), (&head(), &[new_place()][..]));
    let effects = answers(&mut ui, ask, Some(now));
    let expected = review(ReviewKind::Approve, "", vec![new_place()]);
    assert_eq!(sent(&effects), expected);
}

/// Another window was faster.
#[test]
fn notes_that_nobody_has_seen_here_never_go_out() {
    let mut ui = changes(snapshot());
    form_with_old(&mut ui, "a", old_notes(), |_| {});
    let (ask, ..) = moved(&ui.ctrl('s'));

    let theirs = draft(vec![new_place(), known(2, "Another")]);
    let effects = answers(&mut ui, ask, Some(theirs));

    let is_deed = |effect: &Effect| matches!(effect, Effect::Send(ToEngine::Do { .. }));
    assert!(!effects.iter().any(is_deed), "{effects:?}");
    shows(&ui, &["Your notes have changed meanwhile.", "Another"]);
    let expected = vec![new_place(), known(2, "Another")];
    let expected = review(ReviewKind::Approve, "", expected);
    assert_eq!(sent(&ui.ctrl('s')), expected);
}

#[test]
fn the_other_notes_move_before_a_new_one_is_saved() {
    let mut ui = changes(snapshot());
    form_with_old(&mut ui, "c", old_notes(), |_| {});
    shows(&ui, &["Why?"]);
    ui.keys("!");
    let (ask, was, now) = moved(&ui.ctrl('s'));
    assert_eq!((was, &now.lines[..]), (old_notes(), &[new_place()][..]));

    let effects = answers(&mut ui, ask, Some(now));

    let (_, was, now) = saved(&effects);
    assert_eq!((was, now), (Some(new_place()), Some(note("Why?!"))));
}

fn without_a_line() -> ReviewDraft {
    ReviewDraft {
        lost: vec![known(1, "Why?")],
        ..draft(Vec::new())
    }
}

/// The words of a note in a text.
fn in_words(body: &str) -> String {
    format!("{PATH}:{}: {body}", note("").line)
}

/// The engine takes it out of the notes once the text is on disk, and not before.
#[test]
fn a_note_without_a_line_goes_into_the_text() {
    let old = ReviewDraft {
        lines: vec![LineRemark {
            code: "gone();".into(),
            ..known(1, "Why?")
        }],
        ..old_notes()
    };
    let mut ui = changes(snapshot());
    form_with_old(&mut ui, "x", old, |_| {});
    shows(&ui, &["1 note without a line in these changes:"]);
    assert_eq!(ui.ctrl('s'), []);
    shows(&ui, &["Some notes have no line any more."]);
    ui.ctrl('t');
    let (ask, _, now) = moved(&ui.ctrl('s'));
    assert_eq!(now.lost.len(), 1);
    let effects = answers(&mut ui, ask, Some(now));
    let expected = review(ReviewKind::RequestChanges, &in_words("Why?"), Vec::new());
    assert_eq!(sent(&effects), expected);

    let mut ui = changes(snapshot());
    form(&mut ui, "x", Some(without_a_line()));
    ui.ctrl('t');
    assert!(!ui.shows("without a line"), "{}", ui.text());
    let effects = ui.ctrl('s');
    let Some(Effect::Send(ToEngine::Do { errand, .. })) = effects.first() else {
        panic!("{effects:?}");
    };
    assert_eq!(errand.deed, expected);
    let text = errand.text.as_ref().expect("a text");
    assert_eq!(text.notes, without_a_line().lost);
}

#[test]
fn a_note_in_a_text_for_later_is_kept_with_that() {
    let mut ui = changes(snapshot());
    form(&mut ui, "x", Some(without_a_line()));
    ui.ctrl('t');
    ui.key(ESC);
    let (_, request) = asks(&ui.keys("n"));
    let DraftRequest::KeepText { text, deed, .. } = request else {
        panic!("{request:?}");
    };
    assert_eq!(text.notes, without_a_line().lost);
    let expected = review(ReviewKind::RequestChanges, &in_words("Why?"), Vec::new());
    assert_eq!(*deed, expected);
}

/// A note that the user kept for later, about this commit.
fn kept_note(about: &Sha, note: &LineRemark) -> Snapshot {
    with(|s| {
        s.texts.push(KeptText {
            id: uuid::Uuid::from_u128(1),
            me: s.github_me.as_ref().map(|me| me.id.clone()),
            deed: Deed::Review {
                pr: pr_id(HERS),
                head: about.clone(),
                verdict: ReviewKind::Comment,
                body: String::new(),
                lines: vec![note.clone()],
            },
            notes: Vec::new(),
            at: now(),
        });
    })
}

#[test]
fn a_kept_note_can_still_be_reached_after_new_commits() {
    const HINT: &str = "You wrote this about an older commit.";
    let mut ui = changes(kept_note(&head(), &note("A long note")));
    form(&mut ui, "c", None);
    shows(&ui, &["A long note"]);
    assert!(!ui.shows(HINT), "{}", ui.text());

    // The code is further down by now.
    let older = LineRemark {
        line: 900,
        ..note("A long note")
    };
    let mut ui = changes(kept_note(&Sha("0ld".into()), &older));
    form(&mut ui, "c", None);
    shows(&ui, &["A long note", HINT]);

    // It isn't there any more, so only the review can still have it.
    let gone = LineRemark {
        code: "gone();".into(),
        ..note("A long note")
    };
    let mut ui = changes(kept_note(&Sha("0ld".into()), &gone));
    form(&mut ui, "c", None);
    assert!(!ui.shows("A long note"), "{}", ui.text());
    ui.key(ESC);
    form(&mut ui, "x", None);
    shows(&ui, &[&in_words("A long note")]);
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
