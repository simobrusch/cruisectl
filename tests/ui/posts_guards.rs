//! What a window does so that no text gets lost and nobody is misled.

use crossterm::event::KeyCode;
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
    // Nothing says yet that it is a draft.
    let says = "This is still on its way to Jira. See :unsent.";
    assert!(ui.bottom().contains(says), "{}", ui.bottom());
}

#[test]
fn the_last_words_are_saved_when_the_program_ends() {
    let mut ui = form();
    ui.keys("Half a tho");
    assert_eq!(typed(&ui.app.on_end()).input.text, "Half a tho");
}

#[test]
fn the_form_never_says_everybody_if_nobody_knows() {
    let mut page = page(PostKind::Reply("31".into()));
    page.form.knows_readers = false;
    let ui = form_with(page);
    assert!(ui.shows("Who sees it: not known"), "{}", ui.text());
    assert!(!ui.shows("everybody"), "{}", ui.text());
}

#[test]
fn after_a_no_the_form_has_the_readers_of_the_question() {
    let mut page = page(PostKind::Reply("31".into()));
    page.form.audience = Some(developers());
    let mut ui = form_with(page);
    ui.keys("Thanks");
    for (audience, line) in [
        (None, "Who sees it: everybody who sees the story"),
        (Some(developers()), "Who sees it: only the role"),
    ] {
        let (ask, _) = asked(&ui.ctrl('s'));
        let question = PostAnswer::Ask {
            id: ID,
            question: "Send?".into(),
            agree: AGREE,
            audience,
        };
        answer(&mut ui, ask, question);
        ui.keys("n");
        assert!(ui.shows(line), "{}", ui.text());
    }
}

#[test]
fn unsent_ones_are_not_denied_if_nobody_knows() {
    let mut data = snapshot();
    data.is_cut = true;
    let mut ui = Ui::showing(data);
    ui.command(":unsent");
    assert!(ui.bottom().contains("too much data"), "{}", ui.bottom());

    let mut ui = Ui::fresh();
    ui.command(":unsent");
    assert!(ui.bottom().contains("not known yet"), "{}", ui.bottom());
}

#[test]
fn a_no_keeps_the_words_that_were_not_saved() {
    let mut ui = form();
    ui.keys("It works.");
    ui.ctrl('x');
    let effects = ui.keys("y");
    let requests: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Send(ToEngine::Post { request, .. }) => Some((**request).clone()),
            _ => None,
        })
        .collect();
    let [PostRequest::Keep(kept), PostRequest::Drop { seen, .. }] = &requests[..] else {
        panic!("saved, then thrown away: {requests:?}")
    };
    assert_eq!(kept.input.text, "It works.");
    assert!(seen.contains(&kept.typing.now), "the engine knows it");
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
    let (_, request) = dropped(&ui.keys("y"));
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

/// With the words of the engine.
#[test]
fn a_note_about_earlier_words_leaves_room_for_others() {
    let mut page = page(PostKind::Comment);
    page.form.notes = [
        "PAY-142 has your earlier words, but check who sees them. See :unsent.",
        "Too long for Jira.",
        "Nobody can be mentioned now: Jira didn't say who there is.",
    ]
    .map(String::from)
    .into();
    let mut ui = form_with(page);
    ui.size = (80, 24);
    for text in ["See :unsent.", "Too long", "Nobody can be mentioned"] {
        assert!(ui.shows(text), "{}", ui.text());
    }
}

fn careful() -> PostAnswer {
    careful_about("Others see it now.")
}

fn careful_about(text: &str) -> PostAnswer {
    PostAnswer::Careful(Box::new(PostNotice {
        id: ID,
        key: StoryKey("PAY-142".into()),
        comment: Some("10001".into()),
        text: text.into(),
    }))
}

/// A sent comment, and the number of the question.
fn sent() -> (Ui, u64) {
    let mut ui = form();
    ui.keys("It works.");
    let (ask, _) = asked(&ui.ctrl('s'));
    (ui, ask)
}

fn has_read(effects: &[Effect]) -> bool {
    let is_it = |effect: &Effect| match effect {
        Effect::Send(ToEngine::Post { request, .. }) => **request == PostRequest::Shown { id: ID },
        _ => false,
    };
    effects.iter().any(is_it)
}

#[test]
fn a_careful_answer_closes_the_form_and_stays_until_it_was_read() {
    let mut ui = form();
    ui.app = ui.app.with_site(Some("shop.example".into()));
    ui.keys("It works.");
    let (ask, _) = asked(&ui.ctrl('s'));
    answer(&mut ui, ask, careful());
    assert!(!ui.shows("Who sees it"), "the form is closed");
    assert!(ui.shows("Others see it now."), "{}", ui.text());
    let reads = |effect: &Effect| matches!(effect, Effect::Send(ToEngine::Details { .. }));
    let effects = tick(&mut ui, 1);
    assert!(effects.iter().any(reads));
    assert!(!has_read(&effects), "nobody has said that they read it");

    let page = "https://shop.example/browse/PAY-142?focusedCommentId=10001";
    let effects = ui.keys("y");
    assert!(has_read(&effects));
    assert_eq!(effects.last(), Some(&Effect::Browse(page.into())));
    assert!(!has_read(&tick(&mut ui, 2)), "once is enough");
}

#[test]
fn a_no_has_read_it_too() {
    let mut ui = Ui::showing(unsent(PostStage::Arrived));
    let says = "check who sees it. See :unsent";
    assert!(ui.bottom().contains(says), "{}", ui.bottom());
    ui.command(":unsent");
    assert!(ui.shows("Not sent yet, or to check"), "{}", ui.text());
    assert!(ui.shows("Comment on PAY-142 (check who sees it)"));
    let (ask, request) = asked(&ui.keys("1"));
    assert_eq!(request, PostRequest::Open { id: ID });
    answer(&mut ui, ask, careful());
    assert!(ui.shows("Others see it now."), "{}", ui.text());
    ui.app.on_disconnect();
    ui.app.on_message(same_version());
    assert!(!has_read(&tick(&mut ui, 1)), "the engine keeps it");

    ui.command(":unsent");
    let (ask, _) = asked(&ui.keys("1"));
    answer(&mut ui, ask, careful());
    assert!(has_read(&ui.keys("n")));
}

/// The user was still about to press it for something else.
#[test]
fn a_key_that_was_meant_for_the_form_reads_no_warning() {
    for key in [ESC, KeyCode::Char('n'), KeyCode::Char('y')] {
        let (mut ui, ask) = sent();
        answer(&mut ui, ask, careful());
        assert_eq!(ui.key_after(1, key), [], "{key}");
        assert_eq!(ui.key_after(399, key), [], "{key}");
        assert!(ui.shows("Others see it now."), "{key}");
        assert!(has_read(&ui.key_after(400, key)), "{key}");
    }
}

#[test]
fn words_for_another_comment_read_no_warning() {
    let (mut ui, ask) = sent();
    ui.key(ESC);
    let (next, _) = asked(&ui.keys("c"));
    let mut other = page(PostKind::Comment);
    other.id = AGREE;
    answer(&mut ui, next, PostAnswer::Page(Box::new(other)));
    ui.keys("Now it ca");

    answer(&mut ui, ask, careful());

    assert!(!has_read(&ui.key_after(1, KeyCode::Char('n'))));
    assert!(ui.shows("Others see it now."), "{}", ui.text());
}

#[test]
fn a_long_warning_has_to_be_read_to_its_end() {
    let long = format!("{}\nThe end of it.", "Others see it now.\n".repeat(30));
    for key in [ESC, KeyCode::Char('n')] {
        let (mut ui, ask) = sent();
        ui.size = (80, 24);
        answer(&mut ui, ask, careful_about(&long));
        assert!(!ui.shows("The end of it."), "{}", ui.text());
        assert!(!ui.shows("n No"), "{}", ui.text());
        assert_eq!(ui.key(key), [], "{key}");
        for _ in 0..40 {
            ui.keys("j");
        }
        assert!(ui.shows("The end of it."), "{}", ui.text());
        assert!(has_read(&ui.key(key)), "{key}");
    }

    let (mut ui, ask) = sent();
    ui.size = (80, 24);
    answer(&mut ui, ask, careful_about(&long));
    for _ in 0..40 {
        ui.keys("j");
    }
    assert!(has_read(&ui.click("n No")));
}

#[test]
fn an_open_warning_goes_with_its_account_and_stays_in_the_engine() {
    let (mut ui, ask) = sent();
    answer(&mut ui, ask, careful());
    assert!(ui.shows("Others see it now."), "{}", ui.text());
    receive(&mut ui, of_another_account());
    assert!(!ui.shows("Others see it now."), "{}", ui.text());
    assert!(!has_read(&ui.keys("n")));
}

/// It is about the comment of somebody else's login, and the engine keeps it.
#[test]
fn a_warning_of_another_account_stays_there() {
    for is_closed in [false, true] {
        let (mut ui, ask) = sent();
        if is_closed {
            ui.key(ESC);
        }
        receive(&mut ui, of_another_account());
        answer(&mut ui, ask, careful());
        assert!(!ui.shows("Others see it now."), "{}", ui.text());
        let says = "Check who sees your comment: see :unsent in its own account.";
        assert!(ui.bottom().contains(says), "{}", ui.bottom());
        let effects = ui.keys("n");
        assert!(!has_read(&effects), "{effects:?}");
    }
}

#[test]
fn a_loss_in_another_account_is_not_asked_about() {
    let mut ui = form();
    ui.keys("It works.");
    ui.ctrl('x');
    let (ask, request) = dropped(&ui.keys("y"));
    receive(&mut ui, of_another_account());
    let lossy = PostAnswer::WouldLose {
        question: "This text goes with it:\n│ In the editor\nThrow it away?".into(),
        yes: Box::new(request),
    };
    answer(&mut ui, ask, lossy);
    assert!(!ui.shows("In the editor"), "{}", ui.text());
    let says = "Not thrown away: see :unsent in its own account.";
    assert!(ui.bottom().contains(says), "{}", ui.bottom());
}

fn of_another_account() -> Snapshot {
    Snapshot {
        account: Some(JiraAccount {
            site: "other.example".into(),
            email: "alex@example.com".into(),
            board: 1,
        }),
        ..snapshot()
    }
}

#[test]
fn one_to_check_is_told_although_the_number_is_the_same() {
    for before in [
        PostStage::Unknown("Jira is closed.".into()),
        PostStage::Missing,
    ] {
        let mut ui = Ui::showing(unsent(before.clone()));
        receive(&mut ui, unsent(before));
        receive(&mut ui, unsent(PostStage::Arrived));
        let says = "Jira has your comment, but check who sees it. See :unsent.";
        assert!(ui.bottom().contains(says), "{}", ui.bottom());
    }
}

#[test]
fn one_to_check_does_not_hide_a_refused_one() {
    let mut ui = Ui::showing(unsent(PostStage::Arrived));
    let mut data = unsent(PostStage::Arrived);
    let refused = UnsentPost {
        id: AGREE,
        stage: PostStage::Refused("Too long.".into()),
        ..data.posts[0].clone()
    };
    data.posts.push(refused);

    receive(&mut ui, data.clone());

    let says = "Not in Jira yet: 1. In Jira, but check who sees it: 1. See :unsent.";
    assert!(ui.bottom().contains(says), "{}", ui.bottom());
    ui.keys("j");
    receive(&mut ui, data.clone());
    assert!(!ui.bottom().contains(":unsent"), "once: {}", ui.bottom());

    // One was read, and another one came at the same time.
    data.posts[0].id = VERSION;
    receive(&mut ui, data);
    assert!(ui.bottom().contains(says), "{}", ui.bottom());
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
            ui.size = (240, 45);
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
    let (ask, _) = dropped(&ui.keys("y"));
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

    receive(&mut ui, unsent(PostStage::Writing));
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
        is_on_disk: true,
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
