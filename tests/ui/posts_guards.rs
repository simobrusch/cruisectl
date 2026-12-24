//! What a window does so that no text gets lost and nobody is misled.

use cruisectl::domain::*;
use cruisectl::paths::{Folders, Paths, Profile};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::story_draft::{EditedPost, EditorFiles};
use cruisectl::ui::app::Effect;
use cruisectl::ui::editor::Edited;

use super::posts_support::*;
use super::split_support::{LARGE, Split, with_shells};
use super::support::*;

const EVIL: &str = "\u{1b}[31mred\u{202e}";

fn is_clean(ui: &Ui) -> bool {
    let bad = |c: char| (c.is_control() && c != '\n') || c == '\u{202e}';
    ui.shows("[31mred") && !ui.text().contains(bad)
}

#[test]
fn leaving_while_it_is_sent_throws_nothing_away() {
    let mut ui = form();
    ui.keys("It works.");
    ui.ctrl('s');
    assert_eq!(ui.key(ESC), []);
    assert!(ui.bottom().contains("Kept as a draft"), "{}", ui.bottom());
}

#[test]
fn the_last_words_are_saved_when_the_program_ends() {
    let mut ui = form();
    ui.keys("Half a tho");
    assert_eq!(typed(&ui.app.on_end()).input.text, "Half a tho");
}

#[test]
fn a_text_from_the_editor_is_not_free_before_it_is_saved() {
    let dir = tempfile::tempdir().expect("a folder");
    let folder = |name: &str| dir.path().join(name);
    let folders = Folders {
        config: folder("config"),
        data: folder("data"),
        runtime: None,
        temp: folder("temp"),
    };
    let paths = Paths::in_folders(&folders, 501, &Profile::demo());
    let files = EditorFiles::of_posts(&paths);
    let left = || files.left_of::<EditedPost>().texts.len();
    let mut ui = form();
    ui.keys("Draft");
    let effects = ui.ctrl('e');
    let about = effects.iter().find_map(|effect| match effect {
        Effect::EditPost(about) => Some(about),
        _ => None,
    });
    let (keeping, _) = asked(&effects);
    let file = files.lend(&**about.as_ref().expect("the editor"), "New");
    ui.app.on_edited(Edited {
        text: Some("New".into()),
        file: Some(file.expect("a file")),
        why: None,
    });
    assert_eq!(left(), 0, "the window still has it");

    let kept = || PostAnswer::Kept {
        id: ID,
        moved: None,
    };
    answer(&mut ui, keeping, kept());
    let (ask, _) = asked(&tick(&mut ui, 1));
    assert_eq!(left(), 0, "it isn't saved yet");
    answer(&mut ui, ask, kept());
    assert_eq!(left(), 1, "the engine may take it away");
}

#[test]
fn control_characters_of_others_never_reach_the_terminal() {
    let mut details = talk();
    details.comments[0].audience = Some(Audience {
        name: EVIL.into(),
        ..developers()
    });
    let ui = story_with(details);
    assert!(is_clean(&ui), "{:?}", ui.text());

    let mut ui = story_with(talk());
    let mut data = unsent(PostStage::Refused(EVIL.into()));
    data.posts[0].start = EVIL.into();
    receive(&mut ui, data);
    assert!(is_clean(&ui), "{:?}", ui.text());
    assert_eq!(ui.text().matches("[31mred").count(), 2);

    let mut page = page(PostKind::Comment);
    page.form.people[0].name = EVIL.into();
    let mut ui = form_with(page);
    ui.keys("@");
    assert!(is_clean(&ui), "{:?}", ui.text());
}

#[test]
fn throwing_away_what_jira_may_have_says_so() {
    let mut page = page(PostKind::Comment);
    page.may_be_there = true;
    page.is_kept = true;
    page.input.text = "Done".into();
    let mut ui = form_with(page);
    ui.ctrl('x');
    assert!(ui.shows("Jira may have this already"), "{}", ui.text());
    let (_, request) = asked(&ui.keys("y"));
    let PostRequest::Drop { confirmed, .. } = request else {
        panic!("{request:?}")
    };
    assert!(confirmed);
}

#[test]
fn one_that_nobody_can_look_for_says_why() {
    let stage = || PostStage::Unknown("Jira is closed.".into());
    let mut ui = story_with(talk());
    receive(&mut ui, unsent(stage()));
    assert!(ui.shows("unclear whether Jira has it"), "{}", ui.text());
    assert!(ui.shows("Jira is closed."), "{}", ui.text());

    let ui = Ui::showing(unsent(stage()));
    assert!(ui.bottom().contains(":unsent"), "{}", ui.bottom());
}

#[test]
fn a_careful_answer_closes_the_form_and_is_an_error() {
    let mut ui = form();
    ui.keys("It works.");
    let (ask, _) = asked(&ui.ctrl('s'));
    let text = "Others see it now.".to_string();
    answer(&mut ui, ask, PostAnswer::Careful(text));
    assert!(!ui.shows("Who sees it"));
    assert!(
        ui.bottom().contains("Others see it now."),
        "{}",
        ui.bottom()
    );
    let reads = |effect: &Effect| matches!(effect, Effect::Send(ToEngine::Details { .. }));
    assert!(tick(&mut ui, 1).iter().any(reads));
    // Other news don't hide it.
    receive(&mut ui, unsent(PostStage::Missing));
    assert!(
        ui.bottom().contains("Others see it now."),
        "{}",
        ui.bottom()
    );
}

#[test]
fn every_list_offers_a_comment_and_time_for_its_story() {
    for (screen, title) in [
        (":work", "Retry failed webhooks"),
        (":board", "Retry failed webhooks"),
        (":backlog", "Retry failed webhooks"),
    ] {
        for (entry, expected) in [
            ("Comment (c)", PostKind::Comment),
            ("Log time (T)", PostKind::Time),
        ] {
            let mut ui = Ui::demo();
            ui.size = (200, 45);
            ui.command(screen);
            ui.right_click(title);
            let (_, request) = asked(&ui.click(entry));
            let PostRequest::Start { key, kind } = request else {
                panic!("{request:?}")
            };
            assert_eq!((&*key.0, kind), ("PAY-142", expected), "{screen}");
            ui.key(ESC);
            assert!(ui.shows("c Comment   T Log time"), "{screen}");
        }
    }
}

#[test]
fn a_list_offers_no_comment_without_a_story() {
    let mut ui = Ui::demo();
    ui.size = (200, 45);
    ui.command(":log");
    assert!(!ui.shows("c Comment"), "{}", ui.text());
}

#[test]
fn a_narrow_window_still_shows_how_to_comment() {
    let mut ui = story_with(talk());
    ui.size = (80, 24);
    let header = ui.lines()[2].clone();
    for hint in ["Esc Back", "o Browser", "c Comment", "? All keys"] {
        assert!(header.contains(hint), "{hint} in {header}");
    }
}

#[test]
fn a_loss_is_named_before_a_text_goes() {
    let mut ui = form();
    ui.keys("It works.");
    ui.ctrl('x');
    let (ask, _) = asked(&ui.keys("y"));
    let request = PostRequest::Drop {
        id: ID,
        seen: vec![VERSION],
        confirmed: true,
        texts: vec![KnownText {
            file: AGREE,
            version: 7,
        }],
    };
    let lossy = || PostAnswer::WouldLose {
        question: "This text goes with it:\n│ In the editor\nThrow it away?".into(),
        yes: Box::new(request.clone()),
    };
    answer(&mut ui, ask, lossy());
    assert!(ui.shows("│ In the editor"), "{}", ui.text());
    let (ask, sent) = asked(&ui.keys("y"));
    assert_eq!(sent, request);

    answer(&mut ui, ask, lossy());
    assert_eq!(ui.keys("n"), []);
    assert!(ui.bottom().contains("Kept as a draft"), "{}", ui.bottom());
}

/// It isn't on the board any more, but Jira still has it.
#[test]
fn a_story_that_only_has_a_change_can_be_commented() {
    let mut data = snapshot();
    data.edits = vec![UnsavedEdit {
        story: IssueId("99".into()),
        key: StoryKey("OPS-5".into()),
        title: "Moved away".into(),
        stage: EditStage::Writing,
    }];
    let mut ui = Ui::showing(data);
    ui.size = (160, 45);
    ui.command(":backlog");
    ui.keys("/OPS-5");
    ui.key(ENTER);
    let (_, request) = asked(&ui.keys("c"));
    let PostRequest::Start { key, .. } = request else {
        panic!("{request:?}")
    };
    assert_eq!(key.0, "OPS-5");
}

#[test]
fn a_story_in_another_pane_is_read_again_too() {
    let mut split = Split::new(LARGE);
    split.open("alpha");
    split.window("v");
    split.keys("/PAY-151");
    split.key(ENTER);
    split.keys("gs");
    split.tick();
    let (ask, key) = read(&mut split).pop().expect("the story");
    let answer_of = |ask| ToUi::Details {
        ask,
        key: key.clone(),
        answer: Ok(Box::new(StoryDetails {
            key: key.clone(),
            ..talk()
        })),
    };
    split.ui.app.on_message(answer_of(ask));
    split.window("l");
    let mut data = with_shells(6);
    data.posts = unsent(PostStage::Missing).posts;
    data.posts[0].key = key.clone();
    receive(&mut split.ui, data);
    split.ui.command(":unsent");
    let (ask, _) = asked(&split.ui.keys("1"));
    let mut page = page(PostKind::Comment);
    page.key = key.clone();
    page.input.text = "Done".into();
    answer(&mut split.ui, ask, PostAnswer::Page(Box::new(page)));
    let (ask, _) = asked(&split.ui.ctrl('s'));
    assert_eq!(read(&mut split), []);
    answer(&mut split.ui, ask, PostAnswer::Done("Sent.".into()));
    split.tick();
    let again: Vec<_> = read(&mut split).into_iter().map(|(_, key)| key).collect();
    assert_eq!(again, [key]);
}

/// Which stories the app asked for since the last look.
fn read(split: &mut Split) -> Vec<(u64, StoryKey)> {
    let told = split.told().into_iter();
    told.filter_map(|message| match message {
        ToEngine::Details { ask, key, .. } => Some((ask, key)),
        _ => None,
    })
    .collect()
}
