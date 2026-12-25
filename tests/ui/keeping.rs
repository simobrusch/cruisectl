//! A closed form says that its text is kept once that is true, and a new window
//! hears of what is left, however slow the disk is.

use cruisectl::domain::*;
use cruisectl::protocol::ToUi;
use jiff::SignedDuration;

use super::edit_story::{KEY, account, edit_page, form_of, with_edit};
use super::support::*;
use super::{new_story_support as stories, posts_support as posts};

const DISK: &str = "The disk is full.";
const SAVING: &str = "Saving...";
const UNKNOWN: &str = "It's unclear whether your last words were saved.";

/// Each kind of form with a text, just closed: the number of its save, and what it
/// says at the end.
fn closed() -> Vec<(Ui, u64, &'static str)> {
    let mut post = posts::form();
    post.keys("Half a tho");
    let (post_ask, _) = posts::asked(&post.key(ESC));

    let mut story = stories::form();
    story.keys("Pay by card");
    let (story_ask, _) = stories::asked(&story.key(ESC));

    let mut edit = form_of(edit_page(&[], false));
    edit.keys("!");
    let (edit_ask, _) = stories::asked(&edit.key(ESC));

    vec![
        (post, post_ask, "Kept as a draft."),
        (story, story_ask, "Kept as a draft."),
        (edit, edit_ask, "Kept, but PAY-142 isn't changed"),
    ]
}

/// The draft of one of these forms as the engine shows it once it is saved.
fn draft(kept: &str, is_story: bool) -> Snapshot {
    if kept.contains(KEY) {
        let mut data = with_edit(EditStage::Writing);
        data.account = Some(account());
        data
    } else if is_story {
        stories::unsaved(&[(7, None, UnsavedStage::Writing)])
    } else {
        posts::unsent(PostStage::Writing)
    }
}

/// The engine's answer to a save. Nobody else asked with this number.
fn answer(ui: &mut Ui, ask: u64, failed: Option<&str>, moved: Option<&str>) {
    let moved = moved.map(String::from);
    let (post, story) = match failed {
        Some(why) => (
            PostAnswer::NotSent {
                id: posts::ID,
                why: why.into(),
            },
            StoryAnswer::NotSent {
                id: stories::ID,
                why: why.into(),
            },
        ),
        None => (
            PostAnswer::Kept {
                id: posts::ID,
                moved: moved.clone(),
            },
            StoryAnswer::Kept {
                id: stories::ID,
                remarks: Vec::new(),
                moved,
            },
        ),
    };
    posts::answer(ui, ask, post);
    stories::answer(ui, ask, story);
}

#[test]
fn a_closed_form_says_kept_once_it_is_saved() {
    for (at, (mut ui, ask, kept)) in closed().into_iter().enumerate() {
        assert!(ui.bottom().contains(SAVING), "{}", ui.bottom());
        assert!(!ui.shows("Kept"), "{}", ui.text());
        posts::receive(&mut ui, draft(kept, at == 1));
        answer(&mut ui, ask, None, None);
        assert!(ui.bottom().contains(kept), "{}", ui.bottom());
    }
}

/// The text went to the engine by itself, but the disk has not answered yet.
#[test]
fn a_form_closed_during_a_save_waits_for_it() {
    let mut post = posts::form();
    post.keys("Half a tho");
    let (post_ask, _) = posts::asked(&posts::tick(&mut post, 1));
    let mut story = stories::form();
    story.keys("Pay by card");
    let (story_ask, _) = stories::asked(&stories::tick(&mut story, 1));

    for (mut ui, ask, is_story) in [(post, post_ask, false), (story, story_ask, true)] {
        assert_eq!(ui.key(ESC), []);
        assert!(!ui.shows("Kept"), "{}", ui.text());
        posts::receive(&mut ui, draft("", is_story));
        answer(&mut ui, ask, None, None);
        assert!(ui.bottom().contains("Kept as a draft."), "{}", ui.bottom());
    }
}

#[test]
fn a_form_that_is_saved_says_kept_at_once() {
    let mut post = posts::form();
    post.keys("Half a tho");
    let (post_ask, _) = posts::asked(&posts::tick(&mut post, 1));
    let mut story = stories::form();
    story.keys("Pay by card");
    let (story_ask, _) = stories::asked(&stories::tick(&mut story, 1));

    // The engine shows a draft before it answers.
    for (mut ui, ask, is_story) in [(post, post_ask, false), (story, story_ask, true)] {
        posts::receive(&mut ui, draft("", is_story));
        answer(&mut ui, ask, None, None);
        assert_eq!(ui.key(ESC), []);
        assert!(ui.bottom().contains("Kept as a draft."), "{}", ui.bottom());
    }
}

#[test]
fn a_save_that_failed_is_never_called_kept() {
    for (mut ui, ask, _) in closed() {
        answer(&mut ui, ask, Some(DISK), None);
        assert!(ui.bottom().contains(DISK), "{}", ui.bottom());
        assert!(ui.bottom().contains("Not saved"), "{}", ui.bottom());
        ui.key(ESC);
        assert!(!ui.shows("Kept") && !ui.shows(SAVING), "{}", ui.text());
    }
}

#[test]
fn a_text_that_became_a_draft_of_its_own_says_so() {
    for (mut ui, ask, _) in closed() {
        answer(&mut ui, ask, None, Some("It is on its own now."));
        assert!(ui.bottom().contains("It is on its own"), "{}", ui.bottom());
        ui.key(ESC);
        assert!(!ui.shows("Kept") && !ui.shows(SAVING), "{}", ui.text());
    }
}

#[test]
fn an_engine_that_ends_during_the_last_save_leaves_a_doubt() {
    for (mut ui, ask, _) in closed() {
        ui.app.on_disconnect();
        assert!(ui.bottom().contains(UNKNOWN), "{}", ui.bottom());
        ui.key(ESC);
        answer(&mut ui, ask, None, None);
        assert!(!ui.shows("Kept"), "{}", ui.text());
    }

    // It has said that this one is saved.
    for (mut ui, ask, _) in closed() {
        answer(&mut ui, ask, None, None);
        ui.app.on_disconnect();
        assert!(!ui.shows(UNKNOWN), "{}", ui.text());
    }
}

/// `:unsent` and the board show only what belongs to the account of now.
#[test]
fn a_text_kept_for_another_account_says_so() {
    for (mut ui, ask, _) in closed() {
        let mut data = snapshot();
        data.account = Some(JiraAccount {
            site: "other.example".into(),
            email: "me@other.example".into(),
            board: 9,
        });
        posts::receive(&mut ui, data);
        // The change of the account is news too, and it goes first.
        ui.key(ESC);
        answer(&mut ui, ask, None, None);
        let kept = "Kept as a draft, in its own account.";
        assert!(ui.bottom().contains(kept), "{}", ui.bottom());
    }
}

const LEFT: &str = "1 comment or log entry isn't in Jira yet";

/// A window that starts now, and the draft of a comment that was begun this many
/// seconds later.
fn window(later: i64) -> (Ui, Snapshot) {
    let mut ui = Ui::fresh();
    ui.app.on_message(same_version());
    ui.app.on_tick(now());
    posts::receive(&mut ui, snapshot());
    assert!(!ui.shows(LEFT), "{}", ui.text());
    let mut data = posts::unsent(PostStage::Writing);
    data.posts[0].since = now() + SignedDuration::from_secs(later);
    (ui, data)
}

/// The window before this one was closed while the disk still wrote.
#[test]
fn a_draft_from_before_is_told_although_it_comes_late() {
    let (mut ui, data) = window(-5);
    posts::receive(&mut ui, data.clone());
    assert!(ui.bottom().contains(LEFT), "{}", ui.bottom());

    ui.key(ESC);
    posts::receive(&mut ui, data);
    assert!(!ui.shows(LEFT), "only once: {}", ui.text());
}

#[test]
fn a_draft_that_is_being_written_is_not_told() {
    let (mut ui, data) = window(5);
    posts::receive(&mut ui, data);
    assert!(!ui.shows(LEFT), "{}", ui.text());
}

/// It was told as a draft from before, and Jira refuses it later.
#[test]
fn a_draft_from_before_is_told_again_when_it_fails() {
    let (mut ui, data) = window(-5);
    posts::receive(&mut ui, data.clone());
    ui.key(ESC);
    for stage in [PostStage::Sending, PostStage::Refused("No.".into())] {
        assert!(!ui.shows(LEFT), "{}", ui.text());
        let mut next = data.clone();
        next.posts[0].stage = stage;
        ui.app.on_message(ToUi::Snapshot(Box::new(next)));
    }
    assert!(ui.bottom().contains(LEFT), "{}", ui.bottom());
}
