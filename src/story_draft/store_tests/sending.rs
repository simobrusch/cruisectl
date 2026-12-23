//! A story must reach Jira once, whatever the windows do.

use super::*;

/// The version of the other window that stopped a change.
fn stopped_by(result: Result<Saved, DraftError>) -> Option<Draft> {
    match result {
        Err(DraftError::Changed { other, kept: None }) => other.map(|other| *other),
        other => panic!("{other:?}"),
    }
}

#[test]
fn two_windows_that_send_a_draft_send_it_once() {
    let home = Home::new();
    let (one, two) = (home.store("work"), home.store("work"));
    let start = save(&one, &draft("start"));
    let first = save(&one, &sent(&start));

    let other = stopped_by(two.save(&sent(&start)));

    assert_eq!(other.as_ref(), Some(&first));
    assert_eq!(all(&one), [first]);
}

#[test]
fn an_old_state_is_not_sent_after_an_edit_elsewhere() {
    let home = Home::new();
    let (one, two) = (home.store("work"), home.store("work"));
    let start = save(&one, &draft("start"));
    let edited = save(&one, &with_text(&start, "edited"));

    let other = stopped_by(two.save(&sent(&start)));

    assert_eq!(other.as_ref(), Some(&edited));
    assert_eq!(all(&one), [edited]);
}

/// It may be a story already.
#[test]
fn a_draft_removed_elsewhere_is_not_sent() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    remove(&store, &start);

    assert_eq!(stopped_by(store.save(&sent(&start))), None);
    assert!(all(&store).is_empty());
}

#[test]
fn only_the_first_save_as_sent_allows_to_send() {
    let home = Home::new();
    let store = home.store("work");
    let writing = draft("a");
    let saved = store.save(&writing).expect("saves");
    assert!(!saved.may_be_sent());

    let sending = sent(&writing.after(&saved));
    let saved = store.save(&sending).expect("saves");
    assert!(saved.may_be_sent());

    let again = store.save(&sending.after(&saved)).expect("saves");
    assert!(!again.may_be_sent());
}

/// The caller may apply the save to the draft from before it.
#[test]
fn a_draft_saved_as_sent_is_sent_in_memory_too() {
    let home = Home::new();
    let store = home.store("work");
    let writing = draft("a");
    let saved = store.save(&sent(&writing)).expect("saves");

    let after = with_text(&writing, "ab").after(&saved);

    assert_eq!((&after.stage, &*after.text), (&DraftStage::Sent, "ab"));
    assert!(!after.can_be_sent());
    assert!(!at(DraftStage::Writing, &after).can_be_sent());
    // The refusal has to be saved first.
    assert!(!refused(&after).can_be_sent());
    assert!(save(&store, &refused(&after)).can_be_sent());
}

/// The mark is all that leads to a story that Jira may have.
#[test]
fn a_copy_keeps_the_mark_only_while_the_result_is_unknown() {
    let home = Home::new();
    let (one, two) = (home.store("work"), home.store("work"));
    let start = save(&one, &sent(&draft("start")));
    save(&two, &with_text(&start, "theirs"));

    for (stage, text) in [(DraftStage::Sent, "ours"), (DraftStage::Writing, "mine")] {
        let ours = at(stage, &with_text(&start, text));
        let after = ours.after(&one.save(&ours).expect("saves"));
        assert!(after.id != start.id && after.mark == start.mark);
        assert_eq!(after.stage, DraftStage::Sent);
        assert!(all(&one).contains(&after));
    }
    let ours = refused(&with_text(&start, "ours"));
    let after = ours.after(&one.save(&ours).expect("saves"));
    assert!(after.id != start.id && after.mark != start.mark);
    assert_eq!(after.stage, ours.stage);
}

/// Else two copies of a refused story could be sent with the same mark.
#[test]
fn every_try_has_its_own_mark_and_all_of_them_are_kept() {
    let home = Home::new();
    let store = home.store("work");
    let writing = save(&store, &draft("a"));
    assert_eq!((writing.marks(), writing.sent_at()), (vec![], None));
    let first = save(&store, &sent(&writing));
    assert_eq!(
        (first.mark, first.marks()),
        (writing.mark, vec![first.mark])
    );
    let no = save(&store, &refused(&first));
    assert_eq!((no.mark, no.marks()), (first.mark, vec![first.mark]));

    let edited = save(&store, &at(DraftStage::Writing, &no));
    let again = save(&store, &sent(&edited));

    assert!(edited.mark != first.mark);
    assert_eq!(edited.marks(), [first.mark]);
    assert_eq!(again.marks(), [first.mark, edited.mark]);
    let no = save(&store, &refused(&again));
    let third = save(&store, &sent(&no));
    assert_eq!(third.marks(), [first.mark, edited.mark, third.mark]);
    assert_eq!(all(&store), [third]);
}

fn time(text: &str) -> Timestamp {
    format!("2030-01-01T{text}Z").parse().expect("a time")
}

/// Jira finds a new story only after a while.
#[test]
fn finding_nothing_counts_only_two_minutes_after_the_last_try() {
    let home = Home::new();
    let mut store = home.store("work");
    store.disk.now = || time("12:00:00");
    let writing = save(&store, &draft("a"));
    assert!(!writing.may_be_missing(time("13:00:00")), "never sent");
    let first = save(&store, &sent(&writing));
    assert_eq!(first.sent_at(), Some(time("12:00:00")));
    assert!(!first.may_be_missing(time("12:01:59")));
    assert!(
        !first.may_be_missing(time("11:00:00")),
        "the clock went back"
    );
    assert!(first.may_be_missing(time("12:02:00")));

    // A caller that is too early is not believed.
    store.disk.now = || time("12:01:59");
    let early = save(&store, &at(DraftStage::Missing, &first));
    assert_eq!((&early.stage, early.mark), (&DraftStage::Sent, first.mark));
    assert_eq!(early.sent_at(), first.sent_at(), "a save is no try");

    store.disk.now = || time("12:02:00");
    let missing = save(&store, &at(DraftStage::Missing, &early));
    assert_eq!(missing.stage, DraftStage::Missing);
    assert!(missing.can_be_sent());
    let again = save(&store, &sent(&missing));
    assert_eq!(again.marks(), [first.mark, again.mark]);
    assert!(!again.may_be_missing(time("12:03:59")));
}

/// Else the draft could not be sent again for years.
#[test]
fn a_try_from_the_future_counts_from_the_next_look() {
    for by_save in [true, false] {
        let home = Home::new();
        let mut store = home.store("work");
        store.disk.now = || "2040-01-01T00:00:00Z".parse().expect("a time");
        let ahead = save(&store, &sent(&draft("a")));
        save(&store, &draft("b"));
        store.disk.now = || time("12:00:00");

        let after = if by_save {
            save(&store, &at(DraftStage::Missing, &ahead))
        } else {
            let found = all(&store);
            assert_eq!(found[0].text, "b", "the order stays");
            // This is no change that another window must know of.
            assert_eq!(found[1].last, ahead.last);
            found[1].clone()
        };

        assert_eq!((&after.stage, after.mark), (&DraftStage::Sent, ahead.mark));
        assert_eq!(after.sent_at(), Some(time("12:00:00")));
        assert!(!after.may_be_missing(time("12:01:59")));
        store.disk.now = || time("12:02:00");
        assert!(all(&store).contains(&after), "it is on disk");
        let missing = save(&store, &at(DraftStage::Missing, &after));
        assert_eq!(missing.stage, DraftStage::Missing);
    }
}

/// Typed text may be missing in the story.
#[test]
fn a_draft_with_a_serious_problem_is_only_sent_once_confirmed() {
    let home = Home::new();
    let store = home.store("work");
    let writing = save(&store, &draft("a\n<!-- b\nc"));

    let error = store.save(&sent(&writing)).expect_err("is stopped");

    let expected = "Line 2: Nothing closes the hint";
    assert!(error.to_string().contains(expected), "{error}");
    assert_eq!(all(&store), std::slice::from_ref(&writing));
    let saved = store.save(&sent(&writing.confirmed())).expect("saves");
    assert!(saved.may_be_sent());
}
