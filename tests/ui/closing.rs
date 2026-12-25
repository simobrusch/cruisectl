//! What a closed form may say about its text. The engine shows a draft before it
//! answers a save, so its snapshot says whether the disk has the text.

use cruisectl::domain::*;
use cruisectl::ui::app::Effect;

use super::edit_story::{KEY, account, edit_page, form_of, with_edit};
use super::support::*;
use super::{new_story_support as stories, posts_support as posts};

const DISK: &str = "The disk is full.";
const SAVING: &str = "Saving...";
const GONE: &str = "This isn't here any more. Jira has it, or it was thrown away.";
const TEXT: &str = "Half a thought";

/// A comment from before that was opened again, over this snapshot.
fn comment_over(data: Snapshot) -> Ui {
    let mut page = posts::page(PostKind::Comment);
    page.is_kept = true;
    page.input.text = TEXT.into();
    let mut ui = posts::form_with(page);
    posts::receive(&mut ui, data);
    ui
}

fn comment(stage: PostStage, is_on_disk: bool) -> Snapshot {
    let mut data = posts::unsent(stage);
    data.posts[0].is_on_disk = is_on_disk;
    data
}

fn story(stage: UnsavedStage, is_on_disk: bool) -> Snapshot {
    let mut data = stories::unsaved(&[(7, None, stage)]);
    data.unsaved[0].is_on_disk = is_on_disk;
    data
}

/// The same with a new story.
fn story_over(data: Snapshot) -> Ui {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    posts::receive(&mut ui, story(UnsavedStage::Writing, true));
    ui.keys("G");
    let (ask, _) = stories::asked(&ui.key(ENTER));
    let mut page = stories::page();
    page.input.title = TEXT.into();
    stories::answer(&mut ui, ask, StoryAnswer::Page(Box::new(page)));
    posts::receive(&mut ui, data);
    ui
}

fn not_saved(ui: &mut Ui, ask: u64) {
    let (id, why) = (posts::ID, DISK.to_string());
    posts::answer(ui, ask, PostAnswer::NotSent { id, why });
    let (id, why) = (stories::ID, DISK.to_string());
    stories::answer(ui, ask, StoryAnswer::NotSent { id, why });
}

/// Drafts that only the engine's memory has, opened again and closed without a
/// change: the number of the save, and what the user can do if it fails.
fn closed_again() -> Vec<(Ui, u64, &'static str)> {
    let mut post = comment_over(comment(PostStage::Writing, false));
    let effects = post.key(ESC);
    assert_eq!(posts::typed(&effects).input.text, TEXT);
    let (post_ask, _) = posts::asked(&effects);

    let mut new = story_over(story(UnsavedStage::Writing, false));
    let effects = new.key(ESC);
    assert_eq!(stories::typed(&effects).title, TEXT);
    let (story_ask, _) = stories::asked(&effects);

    // The snapshot doesn't say it of a change, so the engine is always asked.
    let page = edit_page(&[], true);
    let input = page.input.clone();
    let mut edit = form_of(page);
    let effects = edit.key(ESC);
    assert_eq!(stories::typed(&effects), input);
    let (edit_ask, _) = stories::asked(&effects);

    vec![
        (post, post_ask, "Open it in :unsent"),
        (new, story_ask, "Open it in :backlog"),
        (edit, edit_ask, "Edit PAY-142"),
    ]
}

#[test]
fn a_draft_that_no_disk_has_is_saved_again() {
    for (mut ui, ask, _) in closed_again() {
        assert!(ui.bottom().contains(SAVING), "{}", ui.bottom());
        not_saved(&mut ui, ask);
        assert!(ui.bottom().contains("Not saved"), "{}", ui.bottom());
        ui.key(ESC);
        assert!(!ui.shows("Kept") && !ui.shows(SAVING), "{}", ui.text());
    }
    for (mut ui, ask, _) in closed_again() {
        posts::kept(&mut ui, ask);
        stories::kept(&mut ui, ask);
        assert!(ui.bottom().contains("Kept"), "{}", ui.bottom());
    }
}

/// The form is closed, so it would read as if the text were gone.
#[test]
fn a_failed_save_says_where_the_text_still_is() {
    for (mut ui, ask, next) in closed_again() {
        let mut data = comment(PostStage::Writing, false);
        data.unsaved = story(UnsavedStage::Writing, false).unsaved;
        data.edits = with_edit(EditStage::Writing).edits;
        if next.contains(KEY) {
            // Those of another account are elsewhere.
            data.account = Some(account());
        }
        posts::receive(&mut ui, data);
        ui.size = (80, 24);
        not_saved(&mut ui, ask);
        let told = format!("Not saved. {next} to try again: {DISK}");
        assert!(ui.bottom().contains(&told), "{}", ui.bottom());
    }
}

#[test]
fn a_draft_on_disk_is_called_kept_at_once() {
    let post = comment_over(comment(PostStage::Writing, true));
    let new = story_over(story(UnsavedStage::Writing, true));
    for mut ui in [post, new] {
        assert_eq!(ui.key(ESC), []);
        assert!(ui.bottom().contains("Kept as a draft."), "{}", ui.bottom());
    }
}

/// Saving it again would bring back what was thrown away.
#[test]
fn a_draft_that_another_window_ended_is_not_called_kept() {
    let key = StoryKey("PAY-170".into());
    let ended = vec![
        comment_over(snapshot()),
        comment_over(comment(PostStage::Arrived, true)),
        story_over(snapshot()),
        story_over(story(UnsavedStage::Created(key), true)),
    ];
    for mut ui in ended {
        assert_eq!(ui.key(ESC), []);
        assert!(ui.bottom().contains(GONE), "{}", ui.bottom());
    }
}

#[test]
fn a_draft_that_another_window_sends_is_on_its_way() {
    let post = comment_over(comment(PostStage::Sending, true));
    let new = story_over(story(UnsavedStage::Saving, true));
    for mut ui in [post, new] {
        assert_eq!(ui.key(ESC), []);
        assert!(ui.bottom().contains("on its way to Jira"), "{}", ui.text());
    }
}

/// Then a draft that isn't in it can still be there.
#[test]
fn a_snapshot_that_lacks_something_leaves_it_to_the_engine() {
    let cut = || Snapshot {
        is_cut: true,
        ..snapshot()
    };
    let other = || Snapshot {
        account: Some(account()),
        ..snapshot()
    };
    for data in [cut(), other()] {
        let mut ui = comment_over(data.clone());
        let (ask, request) = posts::asked(&ui.key(ESC));
        assert!(matches!(request, PostRequest::Keep(_)), "{request:?}");
        not_saved(&mut ui, ask);
        let told = format!("Not saved: {DISK}");
        assert!(ui.bottom().contains(&told), "{}", ui.bottom());

        let mut ui = story_over(data);
        let (_, request) = stories::asked(&ui.key(ESC));
        assert!(matches!(request, StoryRequest::Keep { .. }), "{request:?}");
    }
}

/// Jira may have all of it since, and then the engine has nothing to save.
#[test]
fn a_story_that_was_created_meanwhile_is_not_called_kept() {
    let mut ui = story_over(story(UnsavedStage::Writing, true));
    ui.keys("!");
    let (ask, _) = stories::asked(&ui.key(ESC));
    let created = UnsavedStage::Created(StoryKey("PAY-170".into()));
    posts::receive(&mut ui, story(created, true));
    stories::kept(&mut ui, ask);
    assert!(ui.bottom().contains(GONE), "{}", ui.bottom());
}

/// The user threw a comment away, and the engine asks whether that is meant.
fn question_over(data: Snapshot) -> Ui {
    let mut ui = comment_over(data);
    ui.ctrl('x');
    let (ask, _) = posts::dropped(&ui.keys("y"));
    let request = PostRequest::Drop {
        id: posts::ID,
        seen: vec![posts::VERSION],
        confirmed: true,
        texts: Vec::new(),
    };
    let question = "This text goes with it:\nThrow it away?".into();
    let yes = Box::new(request);
    posts::answer(&mut ui, ask, PostAnswer::WouldLose { question, yes });
    ui
}

#[test]
fn a_no_to_throwing_away_says_only_what_is_true() {
    let told = [
        (comment(PostStage::Writing, true), "Kept as a draft."),
        (
            comment(PostStage::Writing, false),
            "Not saved. Open it in :unsent to try again.",
        ),
        (comment(PostStage::Sending, true), "on its way to Jira"),
        (snapshot(), GONE),
    ];
    for (data, text) in told {
        let mut ui = question_over(data);
        assert_eq!(ui.keys("n"), Vec::<Effect>::new());
        assert!(ui.bottom().contains(text), "{}", ui.bottom());
    }
}

/// Two forms that were closed right after each other, with the numbers of their
/// saves.
fn two_closed() -> (Ui, u64, u64) {
    let mut ui = posts::form();
    ui.keys("First");
    let (first, _) = posts::asked(&ui.key(ESC));
    let (page, _) = posts::asked(&ui.keys("T"));
    let time = posts::page(PostKind::Time);
    posts::answer(&mut ui, page, PostAnswer::Page(Box::new(time)));
    ui.keys("1h");
    let (second, _) = posts::asked(&ui.key(ESC));
    (ui, first, second)
}

#[test]
fn nothing_is_called_kept_while_another_form_is_saved() {
    let (mut ui, first, second) = two_closed();
    posts::kept(&mut ui, first);
    assert!(ui.bottom().contains(SAVING), "{}", ui.bottom());
    posts::kept(&mut ui, second);
    assert!(ui.bottom().contains("Kept as a draft."), "{}", ui.bottom());

    let (mut ui, first, second) = two_closed();
    not_saved(&mut ui, first);
    assert!(ui.bottom().contains("Not saved"), "{}", ui.bottom());
    ui.key(ESC);
    // It was behind the failure.
    assert!(ui.bottom().contains(SAVING), "{}", ui.bottom());
    not_saved(&mut ui, second);
    assert!(ui.bottom().contains("Not saved"), "{}", ui.bottom());
    ui.key(ESC);
    assert!(!ui.shows(SAVING), "{}", ui.text());
}

#[test]
fn a_comment_and_a_story_wait_for_each_other() {
    for is_story_first in [true, false] {
        let mut ui = posts::form();
        ui.keys("First");
        let (post, _) = posts::asked(&ui.key(ESC));
        let (page, _) = stories::asked(&ui.keys("e"));
        let edit = edit_page(&[], false);
        stories::answer(&mut ui, page, StoryAnswer::Page(Box::new(edit)));
        ui.keys("!");
        let (story, _) = stories::asked(&ui.key(ESC));
        if is_story_first {
            stories::kept(&mut ui, story);
        } else {
            posts::kept(&mut ui, post);
        }
        assert!(ui.bottom().contains(SAVING), "{}", ui.bottom());
        if is_story_first {
            posts::kept(&mut ui, post);
        } else {
            stories::kept(&mut ui, story);
        }
        assert!(ui.bottom().contains("Kept"), "{}", ui.bottom());
    }
}

/// It is told only once.
#[test]
fn the_end_of_a_save_leaves_other_news_alone() {
    let left = "1 comment or log entry isn't in Jira yet";
    let ends: [fn(&mut Ui, u64); 3] = [posts::kept, not_saved, |ui, _| ui.app.on_disconnect()];
    for end in ends {
        let mut ui = posts::form();
        ui.keys("Half");
        let (ask, _) = posts::asked(&ui.key(ESC));
        let mut data = comment(PostStage::Missing, true);
        data.posts[0].id = uuid::Uuid::from_u128(99);
        posts::receive(&mut ui, data);
        end(&mut ui, ask);
        if !ui.bottom().contains(left) {
            // A failure goes first.
            ui.key(ESC);
        }
        assert!(ui.bottom().contains(left), "{}", ui.bottom());
    }
}
