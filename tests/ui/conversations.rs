//! What was said about a pull request, and what the user does about it.

use crossterm::event::KeyCode;
use cruisectl::domain::*;
use cruisectl::protocol::{ActionOutcome, DraftRequest, ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use jiff::{SignedDuration, Timestamp};

use super::detail_support::*;
use super::support::*;

const REVIEW: &str = "5";

/// The Review tab of #85, where people talk.
fn people() -> Ui {
    people_with(|_| {})
}

fn people_with(change: impl Fn(&mut Vec<Thread>)) -> Ui {
    tab_with(snapshot(), pr(85), REVIEW, threads(change))
}

/// The one of #90, where an AI has a remark about a line.
fn ai_with(change: impl Fn(&mut Vec<Thread>)) -> Ui {
    tab_with(snapshot(), pr(90), REVIEW, threads(change))
}

/// The thread of Jonas about a line of #85.
fn jonas(all: &mut [Thread]) -> &mut Thread {
    said_in(all, "old name")
}

fn said_in<'a>(all: &'a mut [Thread], text: &str) -> &'a mut Thread {
    let has = |thread: &&mut Thread| thread.remarks[0].text.contains(text);
    all.iter_mut().find(has).expect("a thread")
}

/// Puts the cursor on the row with this text.
fn go_to(ui: &mut Ui, text: &str) {
    ui.click(text);
    assert!(cursor(ui).contains(text), "{}", ui.text());
}

fn sent(effects: &[Effect]) -> &Deed {
    match effects {
        [
            Effect::Send(ToEngine::Do {
                errand, consent, ..
            }),
        ] => {
            assert_eq!(*consent, Consent::None);
            &errand.deed
        }
        other => panic!("{other:?}"),
    }
}

/// What the text of the engine would be if everything went well.
fn done(ui: &mut Ui, id: u64) {
    let done = ActionOutcome::Done("Done.".into());
    ui.app.on_message(outcome(id, done));
}

fn looks_again(ui: &mut Ui) -> Option<Subject> {
    ui.looks_for(now()).map(|(_, at)| at)
}

fn position(ui: &Ui, text: &str) -> usize {
    let lines = ui.lines();
    let found = lines.iter().position(|line| line.contains(text));
    found.unwrap_or_else(|| panic!("no {text} in\n{}", ui.text()))
}

#[test]
fn what_waits_comes_first_and_what_is_resolved_last() {
    let ui = people_with(|all| {
        let mut resolved = jonas(all).clone();
        resolved.id = ThreadId("other".into());
        resolved.is_resolved = true;
        resolved.remarks[0].id = RemarkId("other".into());
        resolved.remarks[0].text = "Long done".into();
        resolved.remarks[0].open = false;
        resolved.remarks[0].answer = Some(Answered::Resolved);
        all.insert(0, resolved);
    });
    let places = [
        "Open  2",
        "Finance imports the old name",
        "A shorter test name",
        "Answered  2",
        "Does the API use the new name",
        "Resolved  1",
        "Long done",
    ];
    let places = places.map(|text| position(&ui, text));
    assert!(places.is_sorted(), "{places:?}\n{}", ui.text());
}

#[test]
fn a_conversation_shows_its_code_and_all_that_was_said() {
    let ui = people_with(|all| {
        let thread = jonas(all);
        let mut answer = thread.remarks[0].clone();
        answer.id = RemarkId("answer".into());
        answer.author = person("Alex");
        answer.text = "Good point.".into();
        answer.open = false;
        thread.remarks.push(answer);
    });
    let places = [
        "src/export.rs:52",
        "\"customer_ref\",",
        "Finance imports",
        "Good point.",
    ];
    let places = places.map(|text| position(&ui, text));
    assert!(places.is_sorted(), "{places:?}\n{}", ui.text());
}

#[test]
fn a_person_an_ai_and_the_user_are_told_apart() {
    let ui = people_with(|all| {
        let thread = jonas(all);
        let mut ai = thread.remarks[0].clone();
        ai.id = RemarkId("ai".into());
        ai.author = person("Reviewer");
        ai.from_ai = true;
        ai.text = "From a machine.".into();
        thread.remarks.push(ai);
        let mut mine = thread.remarks[0].clone();
        mine.id = RemarkId("mine".into());
        mine.author = snapshot().github_me.expect("a login");
        mine.text = "From me.".into();
        thread.remarks.push(mine);
    });
    assert!(ui.shows("Reviewer (AI)"), "{}", ui.text());
    assert!(ui.shows("(you)"), "{}", ui.text());
    assert!(!ui.shows("Jonas (AI)"), "{}", ui.text());
}

#[test]
fn an_outdated_thread_shows_its_old_lines() {
    let ui = people_with(|all| {
        let thread = said_in(all, "shorter test name");
        thread.lines = vec![
            Row {
                kind: RowKind::Same,
                old: Some(3),
                new: Some(11),
                text: "#[test]".into(),
            },
            Row {
                kind: RowKind::Added,
                old: None,
                new: Some(12),
                text: "fn the_name_of_long_ago() {".into(),
            },
        ];
    });
    let head = position(&ui, "tests/export.rs:12");
    assert!(ui.lines()[head].contains("outdated"), "{}", ui.text());
    let line = position(&ui, "fn the_name_of_long_ago() {");
    assert!(line > head, "{}", ui.text());
    assert!(ui.lines()[line].contains("12 + fn"), "{}", ui.text());
}

#[test]
fn a_suggestion_is_shown_as_a_change() {
    let ui = people();
    assert!(ui.shows("-         \"customer_ref\","), "{}", ui.text());
    assert!(ui.shows("+         \"customer\","), "{}", ui.text());
    assert!(ui.shows("Suggested change"), "{}", ui.text());
    assert!(!ui.shows("```"), "{}", ui.text());

    // Whoever doesn't know the old lines must not make them up.
    let ui = people_with(|all| jonas(all).about = None);
    assert!(!ui.shows("-         \"customer_ref\","), "{}", ui.text());
    assert!(ui.shows("+         \"customer\","), "{}", ui.text());

    let ui = people_with(|all| {
        jonas(all).remarks[0].text = "```suggestion\n```".into();
    });
    assert!(ui.shows("-         \"customer_ref\","), "{}", ui.text());
}

#[test]
fn enter_opens_and_folds_a_conversation() {
    let mut ui = people();
    go_to(&mut ui, "Does the API use the new name");
    assert!(hints(&ui).contains("Enter Unfold"), "{}", ui.text());
    ui.key(ENTER);
    assert!(hints(&ui).contains("Enter Fold"), "{}", ui.text());
    assert!(cursor(&ui).contains("Lena"), "{}", ui.text());

    go_to(&mut ui, "Finance imports the old name");
    ui.key(ENTER);
    assert!(cursor(&ui).contains("src/export.rs:52"), "{}", ui.text());
    assert!(!ui.shows("Suggested change"), "{}", ui.text());
    ui.double_click("src/export.rs:52");
    assert!(ui.shows("Suggested change"), "{}", ui.text());
}

#[test]
fn a_search_sees_what_was_folded() {
    let mut ui = people_with(|all| {
        said_in(all, "Does the API").remarks[0].text = "First line\n\nHidden treasure".into();
    });
    assert!(!ui.shows("Hidden treasure"), "{}", ui.text());
    ui.keys("/treasure");
    assert!(cursor(&ui).contains("Hidden treasure"), "{}", ui.text());
}

#[test]
fn an_answer_goes_into_the_conversation() {
    let mut ui = people();
    go_to(&mut ui, "Finance imports the old name");
    assert!(hints(&ui).contains("c Answer"), "{}", ui.text());
    assert_eq!(ui.keys("c"), []);
    assert!(
        ui.shows("Answer Jonas in src/export.rs:52"),
        "{}",
        ui.text()
    );
    ui.keys("Yes");
    ui.key(ENTER);
    ui.app.on_paste("until March");
    let expected = Deed::Reply {
        pr: pr_id(85),
        thread: ThreadId("PRRT_8530".into()),
        body: "Yes\nuntil March".into(),
    };
    assert_eq!(*sent(&ui.ctrl('s')), expected);
}

/// GitHub has threads only for lines of the change.
#[test]
fn an_answer_to_a_general_comment_goes_below_the_pull_request() {
    for text in ["Reviewers", "Does the API use the new name"] {
        let mut ui = people();
        go_to(&mut ui, text);
        assert!(hints(&ui).contains("c Comment"), "{}", ui.text());
        ui.keys("c");
        assert!(ui.shows("Comment on #85"), "{}", ui.text());
        ui.keys("Thanks");
        let expected = Deed::Comment {
            pr: pr_id(85),
            body: "Thanks".into(),
        };
        assert_eq!(*sent(&ui.ctrl('s')), expected);
    }
}

#[test]
fn an_empty_or_too_long_text_is_not_sent() {
    let mut ui = people();
    ui.keys("c");
    ui.keys("  ");
    assert_eq!(ui.ctrl('s'), []);
    assert!(ui.shows("Write something first."), "{}", ui.text());
    ui.app.on_paste(&"ä".repeat(65_535));
    assert_eq!(ui.ctrl('s'), []);
    assert!(ui.shows("GitHub takes at most 65,536"), "{}", ui.text());
    ui.key(KeyCode::Backspace);
    assert!(matches!(sent(&ui.ctrl('s')), Deed::Comment { .. }));
}

#[test]
fn a_begun_review_is_named_before_anybody_types() {
    let mut ui = tab_with(snapshot(), pr(85), REVIEW, |content| {
        if let Content::Talk(talk) = content {
            talk.has_pending_review = true;
        }
    });
    go_to(&mut ui, "Finance imports the old name");
    assert_eq!(ui.keys("c"), []);
    let text = "You began a review on GitHub. Send or delete it there first. Press o.";
    assert_eq!(ui.bottom().trim(), text);
    assert!(!ui.shows("Answer Jonas"), "{}", ui.text());
    // They can have sent it since the last look.
    assert_eq!(looks_again(&mut ui), Some(Subject::Talk(pr_id(85))));
    let effects = ui.click("Press o.");
    assert!(matches!(effects[..], [Effect::Browse(_)]), "{effects:?}");

    // Below the pull request, GitHub takes a text.
    go_to(&mut ui, "Reviewers");
    ui.keys("c");
    assert!(ui.shows("Comment on #85"), "{}", ui.text());
}

#[test]
fn a_conversation_is_resolved_and_opened_again() {
    let mut seen = vec![SeenRemark {
        id: RemarkId("PRRC_8530".into()),
        edited: None,
    }];
    let resolve = |resolved, seen| Deed::Resolve {
        pr: pr_id(85),
        thread: ThreadId("PRRT_8530".into()),
        resolved,
        seen,
    };
    let mut ui = people();
    go_to(&mut ui, "Finance imports the old name");
    assert!(hints(&ui).contains("a Resolve"), "{}", ui.text());
    assert_eq!(*sent(&ui.keys("a")), resolve(true, seen.clone()));

    let mut ui = people_with(|all| {
        let thread = jonas(all);
        thread.is_resolved = true;
        thread.can.reopen = true;
        thread.remarks[0].edited = Some(Timestamp::UNIX_EPOCH);
    });
    seen[0].edited = Some(Timestamp::UNIX_EPOCH);
    go_to(&mut ui, "src/export.rs:52");
    assert!(hints(&ui).contains("a Reopen"), "{}", ui.text());
    assert_eq!(*sent(&ui.keys("a")), resolve(false, seen));
}

#[test]
fn what_github_does_not_allow_is_not_offered() {
    let mut ui = people_with(|all| {
        let thread = jonas(all);
        thread.is_resolved = true;
        thread.can = ThreadRights {
            reply: false,
            resolve: false,
            reopen: false,
        };
    });
    go_to(&mut ui, "src/export.rs:52");
    let keys = hints(&ui);
    assert!(
        !keys.contains("Reopen") && !keys.contains("Answer"),
        "{keys}"
    );
    assert_eq!(ui.keys("a"), []);
    let text = "GitHub doesn't let you open this again.";
    assert_eq!(ui.bottom().trim(), text);
    assert_eq!(ui.keys("c"), []);
    assert_eq!(ui.bottom().trim(), "GitHub doesn't let you answer here.");
}

#[test]
fn what_a_colleague_said_is_marked_as_seen_and_back() {
    let answer = |answer| Deed::Answer {
        pr: pr_id(85),
        remark: RemarkId("PRRC_8510".into()),
        answer,
        edited: None,
    };
    let waits = |all: &mut Vec<Thread>| said_in(all, "Does the API").remarks[0].open = true;
    let mut ui = people_with(waits);
    go_to(&mut ui, "Does the API use the new name");
    assert!(hints(&ui).contains("a Seen"), "{}", ui.text());
    assert_eq!(*sent(&ui.keys("a")), answer(Answered::Seen));

    let mut ui = people_with(|all| {
        said_in(all, "Does the API").remarks[0].answer = Some(Answered::Seen);
    });
    go_to(&mut ui, "Does the API use the new name");
    ui.key(ENTER);
    assert!(ui.shows("Seen. Only this computer knows."), "{}", ui.text());
    assert!(hints(&ui).contains("a Take back"), "{}", ui.text());
    let expected = Deed::ForgetAnswer {
        pr: pr_id(85),
        remark: RemarkId("PRRC_8510".into()),
    };
    assert_eq!(*sent(&ui.keys("a")), expected);

    // The author has answered it below.
    let mut ui = people();
    go_to(&mut ui, "Does the API use the new name");
    assert_eq!(ui.keys("a"), []);
    assert_eq!(ui.bottom().trim(), "Nobody waits for an answer here.");
}

#[test]
fn only_the_overview_of_an_ai_is_done_once_it_is_seen() {
    let mut ui = ai_with(|_| {});
    go_to(&mut ui, "This reads dates in the time zone");
    assert!(hints(&ui).contains("a Seen"), "{}", ui.text());
    let effects = ui.keys("a");
    assert!(
        matches!(sent(&effects), Deed::Answer { answer, .. } if *answer == Answered::Seen),
        "{effects:?}"
    );

    let mut ui = ai_with(|all| all[0].remarks[0].kind = RemarkKind::ChangesRequested);
    go_to(&mut ui, "This reads dates in the time zone");
    assert!(!hints(&ui).contains("a Seen"), "{}", ui.text());
    assert_eq!(ui.keys("a"), []);
    assert!(ui.bottom().contains("Reject it with x"), "{}", ui.text());

    let mut ui = ai_with(|all| said_in(all, "to_zoned").can.resolve = false);
    go_to(&mut ui, "`to_zoned` fails");
    assert_eq!(ui.keys("a"), []);
    assert!(ui.bottom().contains("Reject it with x"), "{}", ui.text());
}

#[test]
fn a_rejected_remark_needs_a_reason() {
    let mut ui = ai_with(|_| {});
    go_to(&mut ui, "`to_zoned` fails");
    assert!(hints(&ui).contains("x Reject"), "{}", ui.text());
    ui.keys("x");
    assert!(ui.shows("stays on this computer"), "{}", ui.text());
    ui.keys(" ");
    assert_eq!(ui.ctrl('s'), []);
    assert!(ui.shows("Say why first."), "{}", ui.text());
    ui.keys("Such a time never comes");
    let expected = Deed::Answer {
        pr: pr_id(90),
        remark: RemarkId("PRRC_9020".into()),
        answer: Answered::Rejected("Such a time never comes".into()),
        edited: None,
    };
    assert_eq!(*sent(&ui.ctrl('s')), expected);
}

fn rejected(thread: &mut Thread) {
    let why = "The clocks don't matter here.";
    thread.remarks[0].answer = Some(Answered::Rejected(why.into()));
    thread.remarks[0].open = false;
}

#[test]
fn a_reason_can_be_changed_or_taken_back() {
    let reject = || ai_with(|all| rejected(said_in(all, "to_zoned")));
    let mut ui = reject();
    go_to(&mut ui, "src/date.rs:22");
    ui.key(ENTER);
    let text = "Rejected: The clocks don't matter here.";
    assert!(ui.shows(text), "{}", ui.text());

    ui.keys("x");
    ui.keys(" At all.");
    let effects = ui.ctrl('s');
    let Deed::Answer { answer, .. } = sent(&effects) else {
        panic!("{effects:?}");
    };
    let expected = "The clocks don't matter here. At all.";
    assert_eq!(*answer, Answered::Rejected(expected.into()));

    let mut ui = reject();
    go_to(&mut ui, "src/date.rs:22");
    ui.keys("x");
    let expected = Deed::ForgetAnswer {
        pr: pr_id(90),
        remark: RemarkId("PRRC_9020".into()),
    };
    assert_eq!(*sent(&ui.click("Take it back")), expected);
}

#[test]
fn only_an_ai_can_be_rejected() {
    let mut ui = people();
    go_to(&mut ui, "Finance imports the old name");
    assert!(!hints(&ui).contains("x Reject"), "{}", ui.text());
    assert_eq!(ui.keys("x"), []);
    let text = "A person wrote this. Answer it with c.";
    assert_eq!(ui.bottom().trim(), text);
}

#[test]
fn a_new_ai_remark_opens_the_thread_again() {
    let ui = ai_with(|all| rejected(said_in(all, "to_zoned")));
    assert!(
        position(&ui, "Answered  1") < position(&ui, "src/date.rs:22"),
        "{}",
        ui.text()
    );

    let mut ui = ai_with(|all| {
        let thread = said_in(all, "to_zoned");
        rejected(thread);
        let mut again = thread.remarks[0].clone();
        again.id = RemarkId("PRRC_again".into());
        (again.answer, again.open) = (None, true);
        again.text = "They do matter.".into();
        thread.remarks.push(again);
    });
    assert!(!ui.shows("Answered"), "{}", ui.text());
    assert!(ui.shows("They do matter."), "{}", ui.text());
    // The key is about the one that waits, wherever in the conversation the cursor is.
    go_to(&mut ui, "src/date.rs:22");
    ui.keys("xNo");
    let effects = ui.ctrl('s');
    let Deed::Answer { remark, .. } = sent(&effects) else {
        panic!("{effects:?}");
    };
    assert_eq!(remark.0, "PRRC_again");
}

#[test]
fn without_a_comment_under_the_cursor_nothing_happens() {
    let mut ui = people();
    go_to(&mut ui, "Reviewers");
    for key in ["a", "x"] {
        assert_eq!(ui.keys(key), []);
        assert_eq!(ui.bottom().trim(), "Go to a comment first.", "{key}");
    }
}

/// Otherwise the user would answer something that is settled already.
#[test]
fn github_is_asked_again_as_soon_as_something_was_done() {
    let mut ui = people();
    assert_eq!(looks_again(&mut ui), None);
    go_to(&mut ui, "Finance imports the old name");
    ui.keys("a");
    assert_eq!(looks_again(&mut ui), None);
    done(&mut ui, 1);
    assert_eq!(looks_again(&mut ui), Some(Subject::Talk(pr_id(85))));
}

/// What GitHub says 20 seconds later.
fn later(ui: &mut Ui, change: impl Fn(&mut Vec<Thread>)) {
    let later = now() + SignedDuration::from_secs(21);
    let (ask, at) = ui.looks_for(later).expect("a question");
    let github = cruisectl::demo::ports(now()).github;
    let mut content = wait(github.look(&at)).expect("an answer");
    threads(change)(&mut content);
    let answer = Ok(Box::new(content));
    ui.app.on_message(ToUi::Look { ask, at, answer });
}

/// The next key would be about something else otherwise.
#[test]
fn the_cursor_stays_on_a_conversation_that_moves() {
    let mut ui = people();
    go_to(&mut ui, "Finance imports the old name");
    later(&mut ui, |all| {
        let thread = jonas(all);
        thread.is_resolved = true;
        thread.remarks[0].open = false;
        thread.remarks[0].answer = Some(Answered::Resolved);
    });

    assert!(cursor(&ui).contains("▸ src/export.rs:52"), "{}", ui.text());
}

#[test]
fn a_click_is_never_about_another_conversation() {
    let goes = |all: &mut Vec<Thread>| all.retain(|thread| thread.id.0 != "PRRT_8530");
    let mut ui = people();
    ui.right_click("Finance imports the old name");
    later(&mut ui, goes);
    assert_eq!(ui.click("Resolve (a)"), []);

    let mut ui = people();
    go_to(&mut ui, "Finance imports the old name");
    let place = ui.place_of("a Resolve");
    later(&mut ui, goes);
    assert_eq!(ui.blind_mouse(LEFT, place, 100_000), []);
}

#[test]
fn a_text_that_was_kept_is_back_in_its_own_conversation() {
    let kept = Deed::Reply {
        pr: pr_id(85),
        thread: ThreadId("PRRT_8530".into()),
        body: "Until March".into(),
    };
    let data = with(|s| {
        s.texts.push(KeptText {
            notes: Vec::new(),
            id: uuid::Uuid::nil(),
            me: s.github_me.as_ref().map(|me| me.id.clone()),
            deed: kept.clone(),
            at: now(),
        });
    });
    let mut ui = tab_with(data.clone(), pr(85), REVIEW, |_| {});
    go_to(&mut ui, "Finance imports the old name");
    ui.keys("c");
    assert_eq!(*sent(&ui.ctrl('s')), kept);

    let mut ui = tab_with(data, pr(85), REVIEW, |_| {});
    go_to(&mut ui, "A shorter test name");
    ui.keys("c");
    assert!(!ui.shows("Until March"), "{}", ui.text());
}

/// Also a reason, which GitHub never gets.
#[test]
fn nobody_loses_a_text_with_a_wrong_key() {
    let mut ui = ai_with(|_| {});
    go_to(&mut ui, "`to_zoned` fails");
    ui.keys("x");
    assert_eq!(ui.key(KeyCode::Esc), []);
    assert!(!ui.shows("Say why"), "{}", ui.text());

    ui.keys("xOn purpose");
    ui.key(KeyCode::Esc);
    let effects = ui.keys("n");
    assert!(
        matches!(
            &effects[..],
            [Effect::Send(ToEngine::Draft { request: DraftRequest::KeepText { deed, .. }, .. })]
                if matches!(&**deed, Deed::Answer { .. })
        ),
        "{effects:?}\n{}",
        ui.text()
    );
}

#[test]
fn the_text_can_be_written_with_the_mouse_and_in_an_editor() {
    let mut ui = people();
    go_to(&mut ui, "Finance imports the old name");
    ui.click("c Answer");
    ui.keys("One two");
    ui.click("two");
    ui.keys("and ");
    let effects = ui.click("Ctrl+e Editor");
    assert_eq!(effects, [Effect::EditText("One and two".into())]);
    let effects = ui.click("Ctrl+s Send");
    let Deed::Reply { body, .. } = sent(&effects) else {
        panic!("{effects:?}");
    };
    assert_eq!(body, "One and two");
}

#[test]
fn a_right_click_offers_what_can_be_done() {
    let mut ui = people();
    ui.right_click("Finance imports the old name");
    for text in ["Answer (c)", "Resolve (a)"] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
}

/// The key for a comment of the story is the same one.
#[test]
fn other_tabs_still_comment_on_the_story() {
    let mut ui = tab_with(snapshot(), story(139), "2", |_| {});
    ui.keys("c");
    assert!(!ui.shows("Comment on #85"), "{}", ui.text());
}

/// GitHub can send fewer lines than the place says.
#[test]
fn missing_lines_are_not_taken_for_none() {
    let ui = people_with(|all| jonas(all).lines.clear());
    let text = "GitHub didn't send the lines that this is about.";
    assert!(ui.shows(text), "{}", ui.text());
}

/// GitHub still calls it resolved, and only the later remark waits.
#[test]
fn what_an_ai_writes_in_a_resolved_conversation_waits() {
    let again = |all: &mut Vec<Thread>, answer: Option<Answered>| {
        let thread = said_in(all, "to_zoned");
        let mut again = thread.remarks[0].clone();
        again.id = RemarkId("PRRC_again".into());
        again.text = "They do matter.".into();
        (again.open, again.answer) = (answer.is_none(), answer);
        thread.remarks[0].answer = Some(Answered::Resolved);
        thread.remarks[0].open = false;
        thread.remarks.push(again);
        thread.is_resolved = true;
        thread.can.reopen = true;
    };
    let mut ui = ai_with(|all| again(all, None));
    assert!(ui.shows("resolved before"), "{}", ui.text());
    assert!(!ui.shows("Resolved  1"), "{}", ui.text());
    // Opening it again and resolving it once more is the other way out.
    go_to(&mut ui, "src/date.rs:22");
    assert!(hints(&ui).contains("a Reopen"), "{}", ui.text());
    ui.keys("xNo");
    let effects = ui.ctrl('s');
    let Deed::Answer { remark, .. } = sent(&effects) else {
        panic!("{effects:?}");
    };
    assert_eq!(*remark, RemarkId("PRRC_again".into()));

    // The reason can still be changed, but nothing about what GitHub has settled.
    let mut ui = ai_with(|all| again(all, Some(Answered::Rejected("No".into()))));
    assert!(ui.shows("Resolved  1"), "{}", ui.text());
    go_to(&mut ui, "src/date.rs:22");
    ui.key(ENTER);
    go_to(&mut ui, "They do matter.");
    assert!(hints(&ui).contains("x Reject"), "{}", ui.text());
    go_to(&mut ui, "`to_zoned` fails");
    assert_eq!(ui.keys("x"), []);
    assert_eq!(ui.bottom().trim(), "This is resolved already.");
}

/// So that nobody settles a text that they haven't read.
#[test]
fn an_answer_names_the_text_that_the_user_saw() {
    let edited = |all: &mut Vec<Thread>| {
        for thread in all {
            thread.remarks[0].edited = Some(now());
        }
    };
    for (text, keys) in [("`to_zoned` fails", "xNo"), ("This reads dates", "a")] {
        let mut ui = ai_with(edited);
        go_to(&mut ui, text);
        let mut effects = ui.keys(keys);
        if keys != "a" {
            effects = ui.ctrl('s');
        }
        let Deed::Answer { edited, .. } = sent(&effects) else {
            panic!("{effects:?}");
        };
        assert_eq!(*edited, Some(now()), "{text}");
    }
}

#[test]
fn comments_that_github_refuses_are_not_taken_for_none() {
    let lacking = |is_refused, change: fn(&mut Vec<Thread>)| {
        tab_with(snapshot(), pr(85), REVIEW, move |content| {
            if let Content::Talk(talk) = content {
                (talk.is_cut, talk.is_refused) = (true, is_refused);
                change(&mut talk.threads);
            }
        })
    };
    let refused = "GitHub didn't give all comments. Look at them in the browser.";
    let cut = "There are more comments than cruisectl reads.";
    let none_open = |threads: &mut Vec<Thread>| {
        for remark in threads.iter_mut().flat_map(|thread| &mut thread.remarks) {
            remark.open = false;
        }
    };
    for (is_refused, text, other) in [(true, refused, cut), (false, cut, refused)] {
        for change in [Vec::clear as fn(&mut Vec<Thread>), none_open] {
            let ui = lacking(is_refused, change);
            assert!(ui.shows(text) && !ui.shows(other), "{}", ui.text());
            assert!(!ui.shows("No comments."), "{}", ui.text());
            assert!(!ui.shows("No open comments."), "{}", ui.text());
        }
    }
}

/// The last ones of these lines, as the reader of GitHub keeps them.
fn about_lines(all: &mut [Thread], count: u32, text: &str) {
    let row = |line: u32| Row {
        kind: RowKind::Added,
        old: None,
        new: Some(line),
        text: format!("line {line}"),
    };
    let thread = jonas(all);
    thread.about = Some((1, count));
    let first = count.saturating_sub(29).max(1);
    thread.lines = (first..=count).map(row).collect();
    thread.remarks[0].text = text.into();
}

#[test]
fn a_comment_about_many_lines_says_which_are_left_out() {
    let mut ui = people_with(|all| about_lines(all, 25, "```suggestion\nshort\n```"));
    ui.size = (80, 80);
    assert!(ui.shows("+ line 1"), "{}", ui.text());
    assert!(!ui.shows("shown"), "{}", ui.text());
    assert!(ui.shows("- line 25"), "the suggestion: {}", ui.text());

    for (count, left_out) in [
        (31, "The first line isn't shown."),
        (35, "The first 5 lines aren't shown."),
    ] {
        let mut ui = people_with(|all| about_lines(all, count, "```suggestion\nshort\n```"));
        ui.size = (80, 80);
        assert!(ui.shows(left_out), "{}", ui.text());
        let shown = format!("line {}", count - 29);
        assert!(ui.shows(&shown), "{}", ui.text());
        let replaces = format!("Suggested change. Replaces lines 1 to {count}.");
        assert!(ui.shows(&replaces), "{}", ui.text());
        assert!(ui.shows("+ short"), "{}", ui.text());
    }

    let mut ui = people_with(|all| about_lines(all, 35, "```suggestion\n```"));
    ui.size = (80, 80);
    let removes = "Suggested change. Removes lines 1 to 35.";
    assert!(ui.shows(removes), "{}", ui.text());
}

#[test]
fn a_text_that_goes_on_never_looks_like_code() {
    let goes_on = "This goes on. Read the rest in the browser.";
    let ui = people_with(|all| {
        let remark = &mut jonas(all).remarks[0];
        remark.text = "Fix:\n```suggestion\nlet a = 1;\nlet b = 2;".into();
        remark.is_cut = true;
    });
    assert!(ui.shows(goes_on), "{}", ui.text());
    assert!(
        position(&ui, "+ let b = 2;") < position(&ui, goes_on),
        "{}",
        ui.text()
    );

    // The reader of GitHub marks a long line.
    let mut ui = people_with(|all| {
        let line = "x".repeat(Row::MOST) + " [cut]";
        jonas(all).remarks[0].text = format!("```suggestion\n{line}\n```");
    });
    // The whole line has to fit, or the edge of the window cuts it anyway.
    ui.size = (200, 80);
    ui.keys("G");
    let text = ui.text();
    assert!(!text.contains("[cut]"), "{text}");
    assert!(ui.shows(goes_on), "{text}");

    let ui = people();
    assert!(!ui.shows(goes_on), "{}", ui.text());
}

/// Nobody knows whether it wants anything.
#[test]
fn a_comment_of_an_ai_is_not_said_to_ask_for_a_change() {
    let mut ui = ai_with(|all| {
        let thread = said_in(all, "to_zoned");
        thread.kind = ThreadKind::Conversation;
        (thread.place, thread.can.resolve) = (None, false);
        thread.lines.clear();
        thread.remarks[0].text = "Coverage is 85%.".into();
    });
    go_to(&mut ui, "Coverage is 85%.");
    assert_eq!(ui.keys("a"), []);
    let text = "An AI wrote this. Reject it with x and say why, or it stays open.";
    assert_eq!(ui.bottom().trim(), text);
}

/// It never goes there.
#[test]
fn a_reason_that_was_kept_is_not_said_to_be_missing_on_github() {
    let deed = Deed::Answer {
        pr: pr_id(90),
        remark: RemarkId("PRRC_9020".into()),
        answer: Answered::Rejected("Half a rea".into()),
        edited: None,
    };
    let data = with(|s| {
        s.texts.push(KeptText {
            notes: Vec::new(),
            id: uuid::Uuid::nil(),
            me: s.github_me.as_ref().map(|me| me.id.clone()),
            deed: deed.clone(),
            at: now(),
        });
    });
    let mut ui = tab_with(data, pr(90), REVIEW, |_| {});
    go_to(&mut ui, "`to_zoned` fails");
    ui.keys("x");
    assert!(ui.shows("Half a rea"), "{}", ui.text());
    assert!(ui.shows("Your last text is back."), "{}", ui.text());
    assert!(!ui.shows("may not be on GitHub"), "{}", ui.text());
}
