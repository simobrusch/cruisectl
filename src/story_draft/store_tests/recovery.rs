//! What a save leaves behind when it crashes.

use std::fs::File;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::disk::{Rename, Write, crash, half, save_and_crash, with_disk, write_all};
use super::*;

/// The files that can't be read, by name.
fn damaged(store: &DraftStore) -> Vec<String> {
    let found = store.all().expect("lists").unreadable;
    let name = |file: UnreadableDraft| file.path.file_name()?.to_str().map(str::to_string);
    found.into_iter().filter_map(name).collect()
}

#[test]
fn a_first_save_that_crashed_at_its_end_is_not_lost() {
    let home = Home::new();
    let store = home.store("work");
    let typed = draft("typed");
    save_and_crash(&store, &typed, write_all);

    let [found] = all(&store).try_into().expect("one draft");

    assert_eq!((found.id, found.mark), (typed.id, typed.mark));
    assert_eq!(found.text, "typed");
    assert_eq!(files(&store).len(), 1);
    save(&store, &with_text(&found, "typed on"));
}

/// It was never sent: the crash was before the request.
#[test]
fn a_later_save_that_crashed_at_its_end_becomes_a_new_draft() {
    let home = Home::new();
    let store = home.store("work");
    let old = save(&store, &draft("old"));
    save_and_crash(&store, &with_text(&old, "new"), write_all);
    assert_eq!(texts(&store), ["new", "old"]);
    save_and_crash(&store, &sent(&with_text(&old, "to send")), write_all);

    let drafts = all(&store);

    assert_eq!(texts(&store), ["new", "old", "to send"]);
    let find = |text: &str| drafts.iter().find(|draft| draft.text == text).expect(text);
    assert_eq!(find("old"), &old);
    for text in ["new", "to send"] {
        let copy = find(text);
        assert!(copy.id != old.id && copy.mark != old.mark);
        assert_eq!((&copy.stage, copy.marks()), (&DraftStage::Writing, vec![]));
    }
    assert_eq!(files(&store).len(), 3);
}

#[test]
fn a_crashed_save_of_the_same_text_adds_nothing() {
    let home = Home::new();
    let store = home.store("work");
    let old = save(&store, &draft("old"));

    for save in [old.clone(), sent(&old)] {
        save_and_crash(&store, &save, write_all);
        assert_eq!(all(&store), std::slice::from_ref(&old));
        assert_eq!(files(&store).len(), 1);
    }
}

/// Then the mark may lead to a story.
#[test]
fn the_rest_of_a_sent_draft_stays_sent() {
    let home = Home::new();
    let store = home.store("work");
    let old = save(&store, &sent(&draft("old")));
    save_and_crash(&store, &with_text(&old, "new"), write_all);
    let one = save(&store, &draft("one"));
    save_and_crash(&store, &sent(&with_text(&one, "two")), write_all);
    // Nobody knows what this file said.
    fs::write(file(&store, &one), "damaged").expect("write");

    let found = store.all().expect("lists").drafts;

    for (text, mark) in [("new", old.mark), ("two", one.mark)] {
        let copy = found.iter().find(|draft| draft.text == text).expect(text);
        assert_eq!((&copy.stage, copy.mark), (&DraftStage::Sent, mark));
        assert_eq!(copy.marks(), [mark]);
    }
}

#[test]
fn half_a_draft_is_kept_and_named() {
    let home = Home::new();
    let store = home.store("work");
    let old = save(&store, &draft("old"));
    let name = format!("{}.unfinished.json", old.id);

    save_and_crash(&store, &with_text(&old, "new"), half);
    // Only looking for drafts finds it, and so does the next save.
    assert_eq!(damaged(&store), std::slice::from_ref(&name));
    let kept = fs::read(store.folder.join(&name)).expect("read");
    assert!(!kept.is_empty());

    // A second one doesn't take its place.
    save_and_crash(&store, &with_text(&old, "newer"), half);
    save(&store, &draft("other"));
    assert_eq!(damaged(&store).len(), 2);
    assert_eq!(fs::read(store.folder.join(&name)).expect("read"), kept);
    let found = store.all().expect("lists");
    assert!(found.drafts.contains(&old));
    assert!(found.unreadable[0].reason.starts_with("It is damaged"));
}

/// The recovery itself can crash too, at each of its steps.
#[test]
fn a_recovery_that_crashed_adds_nothing_when_it_runs_again() {
    let after: Rename = |from, to| {
        fs::rename(from, to)?;
        panic!("crashes on purpose")
    };
    let cases: [(Write, Rename); 3] = [(half, crash), (write_all, crash), (write_all, after)];
    for (write, rename) in cases {
        let home = Home::new();
        let store = home.store("work");
        let old = save(&store, &draft("old"));
        save_and_crash(&store, &with_text(&old, "new"), write_all);
        let disk = Disk {
            write,
            rename,
            ..store.disk
        };
        let crashing = with_disk(&store, disk);
        for _ in 0..2 {
            let crashed = catch_unwind(AssertUnwindSafe(|| crashing.all()));
            assert!(crashed.is_err() || files(&store).len() == 2);
        }

        assert_eq!(texts(&store), ["new", "old"]);
        assert_eq!(files(&store).len(), 2);
    }
}

/// A panic ends the save but not always the program, which then tries again.
#[test]
fn a_save_that_is_tried_again_makes_no_second_draft() {
    let home = Home::new();
    let store = home.store("work");
    let typed = draft("typed");
    save_and_crash(&store, &typed, write_all);
    let first = save(&store, &typed);
    assert_eq!(all(&store), std::slice::from_ref(&first));

    let new = with_text(&first, "new");
    save_and_crash(&store, &new, write_all);
    save_and_crash(&store, &sent(&new), write_all);
    let saved = store.save(&sent(&new)).expect("saves");
    assert!(saved.may_be_sent());
    let second = new.after(&saved);
    assert_eq!(all(&store), std::slice::from_ref(&second));

    // The copies that a save makes are no other case.
    let ours = with_text(&first, "ours");
    save_and_crash(&store, &ours, write_all);
    let copy = ours.after(&store.save(&ours).expect("saves"));
    let to_send = sent(&with_text(&first, "to send"));
    save_and_crash(&store, &to_send, write_all);
    store.save(&to_send).expect_err("is stopped");
    assert_eq!(texts(&store), ["new", "ours", "to send"]);
    assert!(all(&store).contains(&copy));
}

/// The second try has a real crash right after the renaming.
#[test]
fn a_crash_during_the_second_try_leaves_one_draft_too() {
    let after: Rename = |from, to| {
        fs::rename(from, to)?;
        panic!("crashes on purpose")
    };
    for tries in [1, 2, 3] {
        let home = Home::new();
        let store = home.store("work");
        let old = save(&store, &draft("old"));
        let theirs = save(&store, &with_text(&old, "theirs"));
        let disk = Disk {
            write: write_all,
            rename: after,
            ..store.disk
        };
        let crashing = with_disk(&store, disk);
        for new in [with_text(&theirs, "new"), with_text(&old, "ours")] {
            for _ in 0..tries {
                save_and_crash(&store, &new, write_all);
            }
            let crashed = catch_unwind(AssertUnwindSafe(|| crashing.save(&new)));
            assert!(crashed.is_err());
        }

        assert_eq!(texts(&store), ["new", "ours"], "{tries}");
    }
}

/// The program tried a save a few times and then it crashed too.
#[test]
fn what_several_tries_left_becomes_one_draft() {
    let home = Home::new();
    let store = home.store("work");
    let first = save(&store, &draft("a"));
    let new = with_text(&first, "a b");
    for save in [&new, &new, &sent(&new)] {
        save_and_crash(&store, save, write_all);
    }

    assert_eq!(texts(&store), ["a", "a b"]);
}

/// Its mark is all that leads to a story.
#[test]
fn the_rest_of_another_sent_draft_with_the_same_text_stays() {
    let home = Home::new();
    let store = home.store("work");
    let start = save(&store, &sent(&draft("a")));
    save_and_crash(&store, &with_text(&start, "b"), write_all);

    save(&store, &draft("b"));

    let found = all(&store);
    assert_eq!(texts(&store), ["a", "b", "b"]);
    assert_eq!(
        found
            .iter()
            .filter(|draft| draft.mark == start.mark)
            .count(),
        2
    );
}

/// The rest could not be deleted last time, and the user went on with the copy.
#[test]
fn a_copy_that_is_there_already_is_not_written_again() {
    let home = Home::new();
    let store = home.store("work");
    let old = save(&store, &draft("old"));
    save_and_crash(&store, &with_text(&old, "new"), write_all);
    let mut names = files(&store).into_iter();
    let name = names.find(|name| name.starts_with('.')).expect("the rest");
    let rest = store.folder.join(name);
    let bytes = fs::read(&rest).expect("read");
    let found = all(&store);
    let copy = found.iter().find(|draft| draft.text == "new").expect("new");
    save(&store, &with_text(copy, "newer"));
    fs::write(&rest, bytes).expect("write");

    assert_eq!(texts(&store), ["newer", "old"]);
    assert_eq!(files(&store).len(), 2);
}

#[test]
fn an_unreadable_draft_is_discarded_only_when_asked_to() {
    let home = Home::new();
    let store = home.store("work");
    let old = save(&store, &draft("old"));
    save_and_crash(&store, &with_text(&old, "new"), half);
    let [rest] = store
        .all()
        .expect("lists")
        .unreadable
        .try_into()
        .expect("one");

    store.discard_unreadable(&rest).expect("discards");
    store.discard_unreadable(&rest).expect("is gone already");

    assert_eq!(all(&store), std::slice::from_ref(&old));
    assert_eq!(files(&store).len(), 1);
    // Another cruisectl may have repaired it, and other files aren't ours.
    let outside = home.0.path().join("other.json");
    fs::write(&outside, "mine").expect("write");
    let notes = store.folder.join("notes.txt");
    fs::write(&notes, "mine").expect("write");
    for path in [file(&store, &old), outside, notes] {
        let kept = UnreadableDraft {
            path: path.clone(),
            reason: String::new(),
        };
        let error = store.discard_unreadable(&kept).expect_err("is kept");
        assert!(matches!(error, DraftError::Changed { .. }), "{error}");
        assert!(path.exists());
    }
}

#[test]
fn an_empty_leftover_is_removed() {
    let home = Home::new();
    let store = home.store("work");
    save_and_crash(&store, &draft("a"), |_, _| Ok(()));

    assert!(all(&store).is_empty());

    assert_eq!(files(&store), [""; 0]);
}

/// The other window may be in the middle of a save.
#[test]
fn the_file_of_a_running_save_is_left_alone() {
    let home = Home::new();
    let store = home.store("work");
    save_and_crash(&store, &draft("a"), half);
    let before = files(&store);
    let lock = File::open(store.folder.join(".lock")).expect("the lock");
    lock.lock().expect("locks");

    assert!(all(&store).is_empty());

    assert_eq!(files(&store), before);
}

#[test]
fn a_removed_draft_leaves_nothing_behind() {
    let home = Home::new();
    let store = home.store("work");
    let old = save(&store, &draft("old"));
    let other = save(&store, &draft("other"));
    save_and_crash(&store, &with_text(&old, "new"), half);
    assert_eq!(damaged(&store).len(), 1);
    save_and_crash(&store, &with_text(&old, "newer"), half);

    remove(&store, &old);

    assert_eq!(all(&store), [other]);
    assert_eq!(files(&store).len(), 1);
}

/// The other window crashed while it saved a text that is nowhere else.
#[test]
fn a_removed_draft_leaves_the_text_of_a_crashed_window() {
    let home = Home::new();
    let store = home.store("work");
    let old = save(&store, &draft("old"));
    save_and_crash(&store, &with_text(&old, "new"), write_all);

    remove(&store, &old);

    assert_eq!(texts(&store), ["new"]);
}

/// Its text would be shown in the wrong profile.
#[test]
fn a_leftover_of_another_profile_is_no_draft() {
    let home = Home::new();
    let (work, client) = (home.store("work"), home.store("client"));
    save_and_crash(&work, &draft("a secret"), write_all);
    fs::create_dir_all(&client.folder).expect("create");
    for name in files(&work) {
        fs::copy(work.folder.join(&name), client.folder.join(&name)).expect("copy");
    }

    assert_eq!(unreadable(&client).1, "It belongs to another profile.");
}
