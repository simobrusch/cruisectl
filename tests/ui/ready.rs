//! `:ready`: an AI or the user says whether a story can be started, and its open questions
//! go to Jira only as the user has seen them.

use crossterm::event::MouseEventKind::ScrollDown;
use cruisectl::domain::*;
use cruisectl::ui::app::Effect;

use super::detail_support::{story, tab};
use super::lists::go_to;
use super::marks::{QUESTION, codex, mark, unclear, with_mark};
use super::new_story_support as new_story;
use super::posts_support as posts;
use super::support::*;

const QUESTIONS: &str = "1. Who gets the message?\n2. Until when?";

fn on_backlog(data: Snapshot, key: &str) -> Ui {
    let mut ui = Ui::showing(data);
    ui.command(":backlog");
    go_to(&mut ui, key);
    ui
}

fn with_questions(holds: Holds) -> Snapshot {
    with_mark(snapshot(), 142, mark(unclear(), codex(), holds))
}

/// The one request about a story, with its number.
fn asked(effects: &[Effect]) -> (u64, StoryRequest) {
    new_story::asked(effects)
}

fn key(name: &str) -> StoryKey {
    StoryKey(name.into())
}

#[test]
fn it_checks_the_story_under_the_cursor_and_can_be_stopped() {
    let mut ui = on_backlog(snapshot(), "PAY-155");

    let (_, request) = asked(&ui.command(":ready"));

    let StoryRequest::Ai(AiRequest::Check { id, story, agreed }) = request else {
        panic!("a check, not {request:?}");
    };
    assert_eq!((story, agreed), (key("PAY-155"), None));
    assert!(ui.shows("Checking a story"), "{}", ui.text());
    let (_, request) = asked(&ui.command(":ready"));
    assert_eq!(request, StoryRequest::Ai(AiRequest::Stop { id }));
}

#[test]
fn it_checks_the_open_story() {
    let mut ui = tab(snapshot(), story(157), "2");

    let (_, request) = asked(&ui.command(":ready"));

    let is_it = |request: &StoryRequest| match request {
        StoryRequest::Ai(AiRequest::Check { story, .. }) => *story == key("PAY-157"),
        _ => false,
    };
    assert!(is_it(&request), "{request:?}");
}

#[test]
fn nothing_goes_to_an_ai_before_a_yes() {
    let mut ui = on_backlog(snapshot(), "PAY-155");
    let (ask, _) = asked(&ui.command(":ready"));
    let target = AiTarget {
        program: "claude".into(),
        provider: None,
        services: Vec::new(),
    };
    let question = StoryAnswer::NeedsAiConsent {
        question: "May Claude Code check stories?".into(),
        target: Box::new(target.clone()),
        unsaved: Vec::new(),
    };
    new_story::answer(&mut ui, ask, question.clone());
    assert!(ui.shows("May Claude Code check stories?"));

    let (_, request) = asked(&ui.keys("y"));

    let StoryRequest::Ai(AiRequest::Check { story, agreed, .. }) = request else {
        panic!("a check, not {request:?}");
    };
    assert_eq!((story, agreed), (key("PAY-155"), Some(target)));

    let mut ui = on_backlog(snapshot(), "PAY-155");
    let (ask, _) = asked(&ui.command(":ready"));
    new_story::answer(&mut ui, ask, question);
    assert_eq!(ui.keys("n"), []);
    assert!(ui.shows("Nothing was sent."), "{}", ui.text());
}

#[test]
fn the_users_word_is_a_command() {
    let mut ui = on_backlog(snapshot(), "PAY-155");
    for (command, is_ready) in [(":ready yes", true), (":ready no", false)] {
        let (_, request) = asked(&ui.command(command));
        let key = key("PAY-155");
        assert_eq!(request, StoryRequest::SayReady { key, is_ready });
    }
}

#[test]
fn everything_works_with_the_mouse() {
    let mut ui = on_backlog(with_questions(Holds::Yes), "PAY-155");
    ui.size = (100, 45);

    ui.right_click("PAY-155");
    let (_, request) = asked(&ui.click("Check if it's ready"));
    let StoryRequest::Ai(AiRequest::Check { id, .. }) = request else {
        panic!("a check, not {request:?}");
    };
    ui.right_click("PAY-155");
    let (_, request) = asked(&ui.click("Stop checking it"));
    assert_eq!(request, StoryRequest::Ai(AiRequest::Stop { id }));
    ui.right_click("PAY-155");
    let (_, request) = asked(&ui.click("Call it ready"));
    assert!(matches!(
        request,
        StoryRequest::SayReady { is_ready: true, .. }
    ));

    go_to(&mut ui, "PAY-142");
    ui.right_click("PAY-142");
    let (_, request) = posts::asked(&ui.click("Ask its open questions in Jira"));
    assert!(matches!(request, PostRequest::Start { .. }));

    let mine = mark(Readiness::Ready, ReadyBy::Me, Holds::Yes);
    let mut ui = on_backlog(with_mark(snapshot(), 155, mine), "PAY-155");
    ui.size = (100, 45);
    ui.right_click("PAY-155");
    assert!(!ui.shows("Call it ready"), "{}", ui.text());
    let (_, request) = asked(&ui.click("Don't call it ready any more"));
    assert!(matches!(
        request,
        StoryRequest::SayReady {
            is_ready: false,
            ..
        }
    ));
}

#[test]
fn a_small_window_has_them_further_down_in_the_menu() {
    let mut ui = on_backlog(snapshot(), "PAY-155");
    ui.size = (80, 24);
    ui.right_click("PAY-155");
    let place = ui.place_of("Type a command");

    for _ in 0..20 {
        ui.mouse(ScrollDown, place);
    }

    let (_, request) = asked(&ui.click("Call it ready"));
    assert!(matches!(request, StoryRequest::SayReady { .. }));
}

#[test]
fn a_selection_is_not_checked_by_halves() {
    let mut ui = on_backlog(snapshot(), "PAY-155");
    ui.keys("vjv");

    assert_eq!(ui.command(":ready"), []);

    assert!(ui.shows("Only one story at a time"), "{}", ui.text());
    ui.size = (100, 45);
    ui.right_click("PAY-155");
    assert!(ui.shows("Type a command ("), "{}", ui.text());
    assert!(!ui.shows("Check if it's ready"), "{}", ui.text());
}

#[test]
fn a_lost_engine_is_said() {
    let mut ui = on_backlog(snapshot(), "PAY-155");
    ui.command(":ready");

    ui.app.on_disconnect();

    let text = "The engine stopped while a story was checked.";
    assert!(ui.shows(text), "{}", ui.text());
    assert!(!ui.shows("Checking a story"));
}

/// The form for the questions about PAY-142, which had this draft before.
fn form(draft: &str) -> Ui {
    let mut ui = tab(with_questions(Holds::Yes), story(142), "2");
    ui.size = (100, 50);
    let (ask, request) = posts::asked(&ui.command(":ready ask"));
    let start = PostRequest::Start {
        key: key("PAY-142"),
        kind: PostKind::Comment,
    };
    assert_eq!(request, start);
    let mut page = posts::page(PostKind::Comment);
    page.input.text = draft.into();
    page.is_kept = !draft.is_empty();
    posts::answer(&mut ui, ask, PostAnswer::Page(Box::new(page)));
    ui
}

fn confirmation(ui: &mut Ui) {
    let (ask, _) = posts::asked(&ui.ctrl('s'));
    let question = PostAnswer::Ask {
        id: posts::ID,
        question: "Send this comment to PAY-142?".into(),
        agree: posts::AGREE,
        audience: None,
    };
    posts::answer(ui, ask, question);
    ui.text();
}

#[test]
fn the_questions_begin_a_comment_that_the_user_can_change() {
    let mut ui = form("");
    assert!(ui.shows("1. Who gets the message?"), "{}", ui.text());

    ui.keys(" Please help.");

    let typed = posts::typed(&ui.ctrl('s')).input.text;
    assert_eq!(typed, format!("{QUESTIONS} Please help."));
}

#[test]
fn the_questions_are_a_draft_when_the_form_closes() {
    let mut ui = form("");

    let typed = posts::typed(&ui.key(ESC)).input.text;

    assert_eq!(typed, QUESTIONS);
}

#[test]
fn the_users_own_draft_stays() {
    let mut ui = form("My words.");
    let typed = posts::typed(&ui.ctrl('s')).input.text;
    assert_eq!(typed, format!("My words.\n\n{QUESTIONS}"));

    let before = format!("My words.\n\n{QUESTIONS}\nMore.");
    let mut ui = form(&before);
    let typed = posts::typed(&ui.ctrl('s')).input.text;
    assert_eq!(typed, before, "not twice");
}

#[test]
fn the_whole_text_is_shown_before_it_goes_to_jira() {
    let mut ui = form("");
    ui.keys(" Please help.");

    confirmation(&mut ui);

    for text in [
        "Send this comment to PAY-142?",
        "This is the whole text:",
        "│ 1. Who gets the message?",
        "│ 2. Until when? Please help.",
    ] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
    let (_, request) = posts::asked(&ui.keys("y"));
    let PostRequest::Send { post, agreed } = request else {
        panic!("it is sent, not {request:?}");
    };
    assert_eq!(agreed, Some(posts::AGREE));
    assert_eq!(post.input.text, format!("{QUESTIONS} Please help."));
}

#[test]
fn a_yes_waits_for_the_end_of_a_long_text() {
    let mut ui = form(&"A line of the draft.\n".repeat(80));
    confirmation(&mut ui);

    assert_eq!(ui.keys("y"), [], "{}", ui.text());

    ui.keys(&"j".repeat(60));
    assert!(ui.shows("│ 2. Until when?"), "{}", ui.text());
    assert!(!ui.keys("y").is_empty());
}

/// Its questions can be from a check that the mark doesn't tell about any more.
#[test]
fn an_older_draft_is_shown_as_a_whole_too() {
    let mut ui = tab(snapshot(), story(142), "2");
    ui.size = (100, 50);
    let (ask, _) = posts::asked(&ui.keys("c"));
    let mut page = posts::page(PostKind::Comment);
    page.input.text = format!("Hello\n- {QUESTION}");
    page.is_kept = true;
    posts::answer(&mut ui, ask, PostAnswer::Page(Box::new(page)));

    confirmation(&mut ui);

    assert!(ui.shows("This is the whole text:"), "{}", ui.text());
}

#[test]
fn a_comment_of_the_user_is_sent_as_before() {
    let mut ui = tab(with_questions(Holds::Yes), story(142), "2");
    let (ask, _) = posts::asked(&ui.keys("c"));
    let page = posts::page(PostKind::Comment);
    posts::answer(&mut ui, ask, PostAnswer::Page(Box::new(page)));
    ui.keys("Fine.");

    confirmation(&mut ui);

    assert!(!ui.shows("This is the whole text:"), "{}", ui.text());
}

#[test]
fn old_questions_and_no_questions_open_no_form() {
    let mut old = tab(with_questions(Holds::Changed), story(142), "2");
    old.size = (100, 45);
    old.right_click("Acceptance criteria");
    assert!(old.shows("Check if it's ready"), "{}", old.text());
    assert!(!old.shows("Ask its open questions"), "{}", old.text());
    old.key(ESC);
    assert_eq!(old.command(":ready ask"), []);
    assert!(old.shows("may have changed"), "{}", old.text());

    let mut none = tab(snapshot(), story(142), "2");
    assert_eq!(none.command(":ready ask"), []);
    assert!(none.shows("Nobody knows of open"), "{}", none.text());
}

#[test]
fn a_question_brings_no_control_characters_into_the_comment() {
    let odd = ReadyAnswer {
        questions: vec!["Who\u{1b}[2J pays?".into()],
        ..unclear().into()
    };
    let mut data = with_questions(Holds::Yes);
    let marked = data.stories.iter_mut().find_map(|one| one.mark.as_mut());
    let mark = marked.expect("a mark");
    mark.answer = odd;
    let mut ui = tab(data, story(142), "2");
    let (ask, _) = posts::asked(&ui.command(":ready ask"));
    let page = posts::page(PostKind::Comment);
    posts::answer(&mut ui, ask, PostAnswer::Page(Box::new(page)));

    let text = posts::typed(&ui.ctrl('s')).input.text;

    assert!(!text.contains('\u{1b}'), "{text:?}");
}
