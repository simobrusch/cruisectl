//! What a closed form may say about its text. The engine shows a draft before it
//! answers a save, so its snapshot says whether the disk has the text.

use cruisectl::domain::*;
use cruisectl::protocol::ToEngine;
use cruisectl::ui::app::Effect;

use super::edit_story::{KEY, account, edit_page, form_of, with_edit};
use super::support::*;
use super::{new_story_support as stories, posts_support as posts};
use crossterm::event::KeyCode;

const DISK: &str = "The disk is full.";
const SAVING: &str = "Saving...";
const GONE: &str = "This isn't here any more. Jira has it, or it was thrown away.";
const NO_CHANGE: &str = "PAY-142 has no unsaved change any more.";
/// It may be one of another window, while the words of this one stay.
const SENT: &str = "A change of PAY-142 is on its way to Jira. Edit it again to see what is left.";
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

fn change(stage: EditStage, is_on_disk: bool) -> Snapshot {
    let mut data = with_edit(stage);
    data.edits[0].is_on_disk = is_on_disk;
    data.account = Some(account());
    data
}

/// The same with a change of a story.
fn change_over(data: Snapshot) -> Ui {
    let mut ui = form_of(edit_page(&[], true));
    posts::receive(&mut ui, data);
    ui
}

/// Without a change of the story.
fn no_change() -> Snapshot {
    Snapshot {
        account: Some(account()),
        ..snapshot()
    }
}

/// The number of the only question about a text.
fn number(effects: &[Effect]) -> u64 {
    match effects {
        [Effect::Send(ToEngine::Post { ask, .. } | ToEngine::NewStory { ask, .. })] => *ask,
        other => panic!("one question, not {other:?}"),
    }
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

    let input = edit_page(&[], true).input;
    let mut edit = change_over(change(EditStage::Writing, false));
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
        data.edits = change(EditStage::Writing, false).edits;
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
    // Another window may have typed more since. Then this one has old words.
    let told = [
        (EditStage::Writing, "Kept, but PAY-142 isn't changed"),
        (EditStage::Unclear, "It's unclear whether PAY-142"),
        (EditStage::Replaced, "to see what was replaced"),
    ];
    for (stage, text) in told {
        let mut ui = change_over(change(stage, true));
        assert_eq!(ui.key(ESC), []);
        assert!(ui.bottom().contains(text), "{}", ui.bottom());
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
    let mut ui = change_over(no_change());
    assert_eq!(ui.key(ESC), []);
    assert!(ui.bottom().contains(NO_CHANGE), "{}", ui.bottom());
}

#[test]
fn a_draft_that_another_window_sends_is_on_its_way() {
    let post = comment_over(comment(PostStage::Sending, true));
    let new = story_over(story(UnsavedStage::Saving, true));
    let edit = change_over(change(EditStage::Saving, true));
    let forms = vec![
        (post, "This is still on its way to Jira."),
        (new, "This story is on its way to Jira."),
        (edit, SENT),
    ];
    for (mut ui, text) in forms {
        assert_eq!(ui.key(ESC), []);
        assert!(ui.bottom().contains(text), "{}", ui.text());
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

/// Another window can have sent the same text since.
#[test]
fn a_saved_text_is_called_kept_only_if_it_is_still_a_draft() {
    let created = UnsavedStage::Created(StoryKey("PAY-170".into()));
    let told = [
        (story(created, true), GONE),
        // The board shows it already.
        (snapshot(), GONE),
        (story(UnsavedStage::Saving, true), "on its way to Jira"),
        (story(UnsavedStage::Writing, true), "Kept as a draft."),
    ];
    for (data, text) in told {
        let mut ui = story_over(story(UnsavedStage::Writing, true));
        ui.keys("!");
        let (ask, _) = stories::asked(&ui.key(ESC));
        posts::receive(&mut ui, data);
        stories::kept(&mut ui, ask);
        assert!(ui.bottom().contains(text), "{}", ui.bottom());
    }
    let told = [
        (
            comment(PostStage::Arrived, true),
            "Jira has your comment, but check who",
        ),
        (comment(PostStage::Sending, true), "on its way to Jira"),
        (comment(PostStage::Writing, true), "Kept as a draft."),
    ];
    for (data, text) in told {
        let mut ui = comment_over(comment(PostStage::Writing, true));
        ui.keys("!");
        let (ask, _) = posts::asked(&ui.key(ESC));
        posts::receive(&mut ui, data);
        posts::kept(&mut ui, ask);
        assert!(ui.bottom().contains(text), "{}", ui.bottom());
        ui.key(ESC);
        assert!(!ui.shows("Kept"), "{}", ui.text());
    }
    let told = [
        (change(EditStage::Saving, true), SENT),
        (change(EditStage::Writing, true), "Kept, but PAY-142"),
    ];
    for (data, text) in told {
        let mut ui = change_over(change(EditStage::Writing, true));
        ui.keys("!");
        let (ask, _) = stories::asked(&ui.key(ESC));
        posts::receive(&mut ui, data);
        stories::kept(&mut ui, ask);
        assert!(ui.bottom().contains(text), "{}", ui.bottom());
    }
}

/// The user typed something and took it back, so nothing waits for Jira. That
/// can be a change from before too.
#[test]
fn a_story_left_as_it_is_has_no_unsaved_change() {
    for (is_from_before, is_answered_first) in
        [(false, true), (false, false), (true, true), (true, false)]
    {
        let mut ui = form_of(edit_page(&[], is_from_before));
        ui.keys("!");
        ui.key(KeyCode::Backspace);
        let save = |ui: &mut Ui, effects: &[Effect]| {
            let (ask, _) = stories::asked(effects);
            posts::receive(ui, no_change());
            stories::kept(ui, ask);
        };
        if is_answered_first {
            let effects = stories::tick(&mut ui, 0);
            save(&mut ui, &effects);
            assert_eq!(ui.key(ESC), []);
        } else {
            let effects = ui.key(ESC);
            save(&mut ui, &effects);
        }
        assert!(ui.bottom().contains(NO_CHANGE), "{}", ui.bottom());
    }
}

/// The later save has all words of the older one.
#[test]
fn a_failed_save_is_no_news_while_a_later_one_is_on_its_way() {
    type Saved = fn(&mut Ui, u64);
    let forms = || -> Vec<(Ui, Snapshot, Saved)> {
        let post = |is_on_disk| comment(PostStage::Writing, is_on_disk);
        let new = |is_on_disk| story(UnsavedStage::Writing, is_on_disk);
        let edit = |is_on_disk| change(EditStage::Writing, is_on_disk);
        vec![
            (comment_over(post(true)), post(false), posts::kept),
            (story_over(new(true)), new(false), stories::kept),
            (change_over(edit(true)), edit(false), stories::kept),
        ]
    };
    for is_saved in [true, false] {
        for (mut ui, in_memory, saved) in forms() {
            ui.keys("a");
            let older = number(&stories::tick(&mut ui, 10));
            ui.keys("b");
            let later = number(&ui.key(ESC));
            posts::receive(&mut ui, in_memory);
            not_saved(&mut ui, older);
            assert!(ui.bottom().contains(SAVING), "{}", ui.bottom());
            if is_saved {
                saved(&mut ui, later);
                assert!(ui.bottom().contains("Kept"), "{}", ui.bottom());
                continue;
            }
            not_saved(&mut ui, later);
            let text = ui.bottom();
            assert!(text.contains("to try again"), "{text}");
            assert!(!text.contains("more)"), "{text}");
        }
    }
}

/// The user went on with the text before its save failed.
#[test]
fn a_form_opened_again_takes_over_the_failed_save_of_the_closed_one() {
    let mut post = comment_over(comment(PostStage::Writing, true));
    post.keys("!");
    let closed = number(&post.key(ESC));
    comment_again(&mut post);
    post.keys("?");
    posts::asked(&posts::tick(&mut post, 10));

    let mut new = story_over(story(UnsavedStage::Writing, true));
    new.keys("!");
    let new_closed = number(&new.key(ESC));
    story_again(&mut new);
    new.keys("?");
    stories::asked(&stories::tick(&mut new, 10));

    for (mut ui, closed) in [(post, closed), (new, new_closed)] {
        not_saved(&mut ui, closed);
        assert!(!ui.shows(DISK), "{}", ui.text());
    }
}

fn comment_again(ui: &mut Ui) {
    ui.command(":unsent");
    let (ask, _) = posts::asked(&ui.keys("1"));
    let page = PostAnswer::Page(Box::new(posts::page(PostKind::Comment)));
    posts::answer(ui, ask, page);
}

fn story_again(ui: &mut Ui) {
    let (ask, _) = stories::asked(&ui.key(ENTER));
    let page = StoryAnswer::Page(Box::new(stories::page()));
    stories::answer(ui, ask, page);
}

/// Another window had typed more, so the engine made a draft of its own out of
/// the words. The later save is about the first one.
#[test]
fn a_failed_copy_is_news_although_the_first_draft_is_saved_again() {
    let copy = uuid::Uuid::from_u128(1234);
    let forms = vec![
        comment_over(comment(PostStage::Writing, true)),
        story_over(story(UnsavedStage::Writing, true)),
        change_over(change(EditStage::Writing, true)),
    ];
    for (at, mut ui) in forms.into_iter().enumerate() {
        ui.keys("a");
        let older = number(&stories::tick(&mut ui, 10));
        ui.keys("b");
        number(&ui.key(ESC));
        let why = DISK.to_string();
        if at == 0 {
            posts::answer(&mut ui, older, PostAnswer::NotSent { id: copy, why });
        } else {
            stories::answer(&mut ui, older, StoryAnswer::NotSent { id: copy, why });
        }
        let told = format!("Not saved: {DISK}");
        assert!(ui.bottom().contains(&told), "{}", ui.bottom());
    }
}

/// Jira's answer isn't about the words, so the user has to know it.
#[test]
fn a_refusal_is_news_although_the_draft_is_saved_again() {
    let mut ui = story_over(story(UnsavedStage::Writing, true));
    ui.click("Priority");
    ui.double_click("High");
    let sent = number(&ui.ctrl('s'));
    ui.key(ESC);
    story_again(&mut ui);
    ui.keys("!");
    stories::asked(&stories::tick(&mut ui, 10));
    not_saved(&mut ui, sent);
    assert!(ui.shows(&format!("Not created: {DISK}")), "{}", ui.text());

    let mut ui = comment_over(comment(PostStage::Writing, true));
    let sent = number(&ui.ctrl('s'));
    ui.key(ESC);
    comment_again(&mut ui);
    ui.keys("!");
    posts::asked(&posts::tick(&mut ui, 10));
    not_saved(&mut ui, sent);
    assert!(ui.shows(&format!("Not sent: {DISK}")), "{}", ui.text());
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
    let mut time = posts::page(PostKind::Time);
    time.id = uuid::Uuid::from_u128(98);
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
        posts::receive(&mut ui, with_edit(EditStage::Writing));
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
