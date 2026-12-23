//! What happens to a draft that is a story now, or that nobody wants.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::disk::{crash, save_and_crash, with_disk, write_all};
use super::*;

fn created(store: &DraftStore, draft: &Draft, mark: Uuid) -> Removal {
    store.created(draft, mark).expect("removes")
}

/// The drafts that stay: from this window and from another one.
fn both(removal: Removal) -> (Option<Draft>, Option<Draft>) {
    match removal {
        Removal::Kept { kept, other } => (kept.map(|kept| *kept), other.map(|other| *other)),
        Removal::Gone => panic!("is gone"),
    }
}

/// The one draft that stays.
fn kept(removal: Removal) -> Draft {
    let (kept, other) = both(removal);
    assert!(kept.is_none() || other.is_none());
    kept.or(other).expect("one of them")
}

#[test]
fn a_draft_that_became_a_story_is_gone() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    // Another window changed only the stage.
    let missing = save(&store, &refused(&start));
    save(&store, &at(DraftStage::Writing, &missing));

    assert_eq!(created(&store, &start, start.mark), Removal::Gone);

    assert!(all(&store).is_empty());
    assert_eq!(created(&store, &start, start.mark), Removal::Gone);
}

/// Else what was typed after sending would be lost.
#[test]
fn text_that_is_not_in_the_story_stays_as_a_new_draft() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    let more = save(&store, &with_text(&start, "a b"));

    for window in [&start, &more] {
        let left = kept(created(&store, window, start.mark));

        assert_eq!((&*left.text, &left.stage), ("a b", &DraftStage::Writing));
        assert!(left.mark != start.mark && left.marks().is_empty());
        assert_eq!(all(&store), std::slice::from_ref(&left));
        assert!(save(&store, &left).can_be_sent());
    }
}

/// A save of the text that was sent ended itself, and then the answer came.
#[test]
fn what_is_left_of_a_save_does_not_bring_the_story_back() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    let more = save(&store, &with_text(&start, "a b"));
    let back = with_text(&more, "a");
    save_and_crash(&store, &back, write_all);

    assert_eq!(created(&store, &back, start.mark), Removal::Gone);

    assert_eq!(files(&store), [""; 0]);
}

/// The answer of Jira comes while the user types on.
#[test]
fn unsaved_text_is_kept_when_the_draft_became_a_story() {
    let home = Home::new();
    let store = home.store("work");
    for saved in ["a", "a b"] {
        let start = save(&store, &sent(&draft("a")));
        let last = save(&store, &with_text(&start, saved));

        let removal = created(&store, &with_text(&last, "a b c"), start.mark);

        let (kept, other) = both(removal);
        let kept = kept.expect("is kept");
        assert_eq!(
            (&*kept.text, &kept.stage, other),
            ("a b c", &DraftStage::Writing, None)
        );
        assert!(kept.mark != start.mark && kept.marks().is_empty());
        assert_eq!(
            all(&store),
            std::slice::from_ref(&kept),
            "one draft is enough"
        );
        // What came during the call.
        let later = save(&store, &kept.with_typed(&with_text(&last, "a b c d")));
        assert_eq!((later.id, &*later.text), (kept.id, "a b c d"));
        remove(&store, &later);
    }
}

/// A panic ended only the first call, not the program.
#[test]
fn a_story_that_is_reported_again_leaves_one_draft() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    let more = with_text(&start, "a b");
    let rename = crash;
    let disk = Disk {
        rename,
        ..store.disk
    };
    let crashing = with_disk(&store, disk);
    let crashed = catch_unwind(AssertUnwindSafe(|| crashing.created(&more, start.mark)));
    assert!(crashed.is_err());

    let left = kept(created(&store, &more, start.mark));

    assert_eq!(all(&store), [left]);
}

#[test]
fn unsaved_text_is_kept_beside_that_of_another_window() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    save(&store, &with_text(&start, "theirs"));

    let (ours, theirs) = both(created(&store, &with_text(&start, "ours"), start.mark));

    let (ours, theirs) = (ours.expect("ours"), theirs.expect("theirs"));
    assert_eq!((&*ours.text, &*theirs.text), ("ours", "theirs"));
    for draft in [&ours, &theirs] {
        assert_eq!(draft.stage, DraftStage::Writing);
        assert!(draft.marks().is_empty() && draft.mark != start.mark);
    }
    assert!(ours.id != theirs.id && ours.mark != theirs.mark);
    // Another window may have found the story first.
    let gone = save(&store, &sent(&draft("b")));
    remove(&store, &gone);
    let more = kept(created(&store, &with_text(&gone, "b more"), gone.mark));
    assert_eq!(all(&store), [more, ours, theirs]);
}

#[test]
fn unsaved_text_that_is_the_story_is_not_kept() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    let more = save(&store, &with_text(&start, "a b"));

    assert_eq!(
        created(&store, &with_text(&more, "a"), start.mark),
        Removal::Gone
    );
    assert_eq!(
        created(&store, &with_text(&more, "a"), start.mark),
        Removal::Gone
    );
}

#[test]
fn text_is_kept_when_the_file_of_the_story_is_damaged() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    let more = save(&store, &with_text(&start, "a b"));
    fs::write(file(&store, &start), "damaged").expect("write");

    let error = store.created(&more, start.mark).expect_err("is stopped");
    store.created(&start, start.mark).expect_err("is stopped");

    assert!(matches!(
        error,
        DraftError::Changed {
            other: None,
            kept: Some(_)
        }
    ));
    let texts: Vec<_> = store
        .all()
        .expect("lists")
        .drafts
        .into_iter()
        .map(|draft| draft.text)
        .collect();
    assert_eq!(texts, ["a b"]);
}

#[test]
fn text_that_was_typed_and_taken_back_is_in_the_story() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    let more = save(&store, &with_text(&start, "a b"));
    let back = save(&store, &with_text(&more, "a"));

    assert_eq!(created(&store, &back, start.mark), Removal::Gone);
}

/// The second try may be on its way.
#[test]
fn the_story_of_an_earlier_try_does_not_end_the_search_for_a_later_one() {
    let home = Home::new();
    let store = home.store("work");
    let first = save(&store, &sent(&draft("a")));
    let no = save(&store, &refused(&first));
    let writing = save(&store, &at(DraftStage::Writing, &with_text(&no, "b")));
    let second = save(&store, &sent(&writing));

    let left = kept(created(&store, &second, first.mark));

    assert_eq!((&left.stage, left.mark), (&DraftStage::Sent, second.mark));
    assert_eq!(left.marks(), [second.mark]);
    assert_eq!(created(&store, &left, second.mark), Removal::Gone);
}

#[test]
fn a_version_from_another_window_is_not_removed() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    let theirs = save(&store, &with_text(&start, "theirs"));

    assert_eq!(kept(store.remove(&start).expect("runs")), theirs);
    // Nor is it the story of a mark that it never had.
    assert_eq!(kept(created(&store, &start, start.mark)), theirs);
    assert_eq!(all(&store), [theirs]);
}

#[test]
fn a_draft_is_removed_although_its_stage_changed_elsewhere() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &draft("start"));
    save(&store, &sent(&start));

    // What was typed here since is not what the other window has.
    remove(&store, &with_text(&start, "typed on"));

    assert!(all(&store).is_empty());
}
