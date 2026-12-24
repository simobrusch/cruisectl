//! Several cruisectl windows with the same profile.

use std::fs::File;
use std::thread;

use super::*;

#[test]
fn drafts_of_two_windows_stay_apart() {
    let home = Home::new();
    let (one, two) = (home.store("work"), home.store("work"));
    save(&one, &draft("a"));
    save(&two, &draft("b"));

    assert_eq!(texts(&one), ["a", "b"]);
}

#[test]
fn a_draft_changed_in_another_window_is_not_overwritten() {
    let home = Home::new();
    let (one, two) = (home.store("work"), home.store("work"));
    let start = save(&one, &draft("start"));
    let theirs = save(&two, &with_text(&start, "theirs"));

    let ours = with_text(&start, "ours");
    let saved = one.save(&ours).expect("saves");
    let ours = ours.after(&saved);

    assert_eq!(saved.copied, Some(CopyReason::Changed(DraftStage::Writing)));
    assert_eq!(texts(&one), ["ours", "theirs"]);
    // Two stories now, so they must not be found by the same mark.
    assert!(ours.id != theirs.id && ours.mark != theirs.mark);
    assert_eq!(theirs.mark, start.mark);
    // From here on it is a draft like any other.
    save(&one, &with_text(&ours, "ours, later"));
    assert_eq!(texts(&one), ["ours, later", "theirs"]);
}

/// It may have become a story, whose mark must stay its own.
#[test]
fn a_draft_removed_in_another_window_is_saved_as_a_new_one() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    remove(&store, &start);

    let saved = store.save(&with_text(&start, "typed on")).expect("saves");

    assert_eq!(saved.copied, Some(CopyReason::Removed));
    assert!(saved.mark != start.mark);
    assert_eq!(texts(&store), ["typed on"]);
}

/// The user of this window must hear that the other one is sent.
#[test]
fn a_copy_of_a_draft_sent_elsewhere_says_so() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    let sent = Draft {
        stage: DraftStage::Sent,
        ..start.clone()
    };
    save(&store, &sent);

    let saved = store.save(&with_text(&start, "ours")).expect("saves");

    assert_eq!(saved.copied, Some(CopyReason::Changed(DraftStage::Sent)));
}

#[test]
fn the_same_text_makes_no_copy() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    let sent = Draft {
        stage: DraftStage::Sent,
        ..start.clone()
    };
    let sent = save(&store, &sent);

    // Without a copy it must become clear here too that it is sent.
    let after = save(&store, &start);

    assert_eq!((after.id, after.mark), (sent.id, sent.mark));
    assert_eq!(after.stage, DraftStage::Sent);
    assert_eq!(all(&store), [after]);
}

/// The other window knows more: it searched for the story of this one.
#[test]
fn the_same_text_takes_over_what_another_window_found_out() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    let no = save(&store, &refused(&start));
    // For the same try, a refusal is news and a search is not over.
    let after = save(&store, &start);
    assert_eq!((&after.stage, after.mark), (&no.stage, start.mark));
    let writing = save(&store, &at(DraftStage::Writing, &after));

    let after = save(&store, &start);

    assert_eq!((&after.stage, after.mark), (&writing.stage, writing.mark));
    assert_eq!(after.marks(), [start.mark]);
    assert_eq!(all(&store), [after]);
}

/// Such as from a backup.
#[test]
fn an_old_file_that_came_back_does_not_make_a_sent_draft_unsent() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("a"));
    let old = fs::read(file(&store, &start)).expect("read");
    let first = save(&store, &sent(&start));
    fs::write(file(&store, &first), old).expect("write");

    let after = save(&store, &first);

    assert_eq!((&after.stage, after.mark), (&DraftStage::Sent, first.mark));
    assert_eq!(
        (after.marks(), after.sent_at()),
        (first.marks(), first.sent_at())
    );
}

#[test]
fn a_refusal_counts_although_another_window_saved_meanwhile() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    save(&store, &start);

    let after = save(&store, &refused(&start));

    assert_eq!(after.stage, refused(&start).stage);
}

/// Such as an automatic save of a window in the background. A copy could be sent
/// as a second story.
#[test]
fn a_window_without_new_text_makes_no_copy() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    let theirs = save(&store, &with_text(&start, "theirs"));

    let error = store.save(&start).expect_err("is stopped");

    assert!(
        matches!(error, DraftError::Changed { other: Some(other), kept: None } if *other == theirs)
    );
    remove(&store, &theirs);
    let error = store.save(&start).expect_err("is stopped");
    assert!(matches!(
        error,
        DraftError::Changed {
            other: None,
            kept: None
        }
    ));
    assert_eq!(files(&store), [""; 0]);
}

/// The draft that holds what was typed here, and the message.
fn kept(result: Result<Saved, DraftError>) -> (Draft, String) {
    let error = result.expect_err("is stopped");
    let message = error.to_string();
    match error {
        DraftError::Changed { kept, .. } => (*kept.expect("is kept"), message),
        error => panic!("{error}"),
    }
}

/// The user typed on and sent before that was saved.
#[test]
fn unsaved_text_is_kept_when_sending_is_stopped() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &refused(&save(&store, &sent(&draft("start")))));
    let theirs = save(&store, &with_text(&start, "theirs"));

    let (ours, message) = kept(store.save(&sent(&with_text(&start, "ours"))));

    assert!(
        message.contains("changed") && message.contains("not sent"),
        "{message}"
    );
    assert_eq!((&*ours.text, &ours.stage), ("ours", &DraftStage::Writing));
    assert!(ours.id != start.id && ours.mark != start.mark && ours.marks().is_empty());
    assert_eq!(all(&store), [ours.clone(), theirs.clone()]);
    remove(&store, &theirs);
    let (more, message) = kept(store.save(&sent(&with_text(&start, "more"))));
    assert!(message.contains("removed"), "{message}");
    assert_eq!(all(&store), [more, ours.clone()]);
    // From here on it is a draft like any other, also with what came later.
    let typed = with_text(&start, "ours, later");
    let later = save(&store, &ours.with_typed(&typed));
    assert_eq!((later.id, &*later.text), (ours.id, "ours, later"));
    assert!(store.save(&sent(&later)).expect("saves").may_be_sent());
}

/// It is the only copy that can still be read.
#[test]
fn text_is_kept_when_the_draft_to_send_is_damaged() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    fs::write(file(&store, &start), "damaged").expect("write");

    let (ours, _) = kept(store.save(&sent(&start)));

    assert_eq!(store.all().expect("lists").drafts, [ours]);
}

#[test]
fn the_same_unsaved_text_as_elsewhere_is_not_kept_twice() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    let theirs = save(&store, &with_text(&start, "both"));

    let result = store.save(&sent(&with_text(&start, "both")));

    assert!(matches!(
        result,
        Err(DraftError::Changed {
            other: Some(_),
            kept: None
        })
    ));
    assert_eq!(all(&store), [theirs]);
}

#[test]
fn a_sent_draft_never_becomes_unsent() {
    let home = Home::new();
    let store = home.store("work");
    let sent = Draft {
        stage: DraftStage::Sent,
        ..draft("a")
    };
    let sent = save(&store, &sent);

    // The text is saved, but not what the caller says about the stage.
    let mistaken = Draft {
        stage: DraftStage::Writing,
        ..with_text(&sent, "b")
    };
    let after = save(&store, &mistaken);

    assert_eq!((&after.stage, after.mark), (&DraftStage::Sent, sent.mark));
    assert_eq!(all(&store), std::slice::from_ref(&after));
    // Jira said that it doesn't have it, so it can be written again.
    let refused = Draft {
        stage: DraftStage::Refused("No such field.".into()),
        ..after
    };
    let refused = save(&store, &refused);
    let stage = DraftStage::Writing;
    let writing = save(&store, &Draft { stage, ..refused });
    assert_eq!(writing.stage, DraftStage::Writing);
}

#[test]
fn many_writers_lose_nothing() {
    const WRITERS: usize = 8;
    let home = Home::new();
    let start = save(&home.store("work"), &draft("start"));

    thread::scope(|scope| {
        for writer in 0..WRITERS {
            let (store, mut mine) = (home.store("work"), start.clone());
            scope.spawn(move || {
                for step in 0..10 {
                    mine = with_text(&mine, &format!("{writer}, {step}"));
                    let saved = store.save(&mine).expect("saves");
                    mine = mine.after(&saved);
                    store.all().expect("lists");
                }
            });
        }
    });

    let expected: Vec<_> = (0..WRITERS).map(|writer| format!("{writer}, 9")).collect();
    assert_eq!(texts(&home.store("work")), expected);
}

/// Those who wait must see that the others go on.
#[test]
fn every_turn_can_be_told_from_the_one_before() {
    let home = Home::new();
    let store = home.store("work");
    let turn = || {
        let lock = store.lock().expect("a turn");
        drop(lock);
        store.last_turn().expect("a time")
    };

    let turns = [turn(), turn(), turn()];

    assert!(turns.windows(2).all(|two| two[0] != two[1]), "{turns:?}");
}

/// Such as git or a shell: until it runs, a new program has all files of cruisectl
/// open.
#[test]
fn a_program_that_starts_during_a_save_keeps_nobody_waiting() {
    let home = Home::new();
    let store = home.store("work");
    let lock = store.lock().expect("a turn");
    let elsewhere = lock.try_clone().expect("the same file");

    drop(lock);

    assert!(store.try_lock().expect("a lock file").is_some());
    drop(elsewhere);
}

/// Such as one that was stopped in the middle of a save.
#[test]
fn a_window_that_hangs_does_not_block_the_others_forever() {
    let home = Home::new();
    let store = DraftStore {
        patience: Duration::from_millis(100),
        ..home.store("work")
    };
    let saved = save(&store, &draft("a"));
    let lock = File::open(store.folder.join(".lock")).expect("the lock");
    lock.lock().expect("locks");

    let error = store.save(&with_text(&saved, "b")).expect_err("gives up");

    assert!(error.to_string().contains("another cruisectl"), "{error}");
    assert_eq!(texts(&store), ["a"]);
}
