//! What happens to a comment when something goes wrong: the text is never lost,
//! and it is never sent twice by itself.

use cruisectl::domain::*;
use cruisectl::ui::app::Effect;
use cruisectl::ui::editor::Edited;

use super::posts_support::*;
use super::support::*;

fn edited(text: &str) -> Edited {
    Edited {
        text: Some(text.into()),
        ..Edited::default()
    }
}

#[test]
fn what_is_typed_is_saved_by_itself() {
    let mut ui = form();
    ui.keys("It");
    let first = tick(&mut ui, 1);
    let (ask, request) = asked(&first);
    assert!(matches!(request, PostRequest::Keep(_)));
    assert_eq!(typed(&first).input.text, "It");
    ui.keys(" works");
    let is_ours = |effect: &Effect| format!("{effect:?}").contains("Keep");
    assert!(!tick(&mut ui, 2).iter().any(is_ours), "one after the other");

    let kept = PostAnswer::Kept {
        id: ID,
        moved: None,
    };
    answer(&mut ui, ask, kept);
    let second = typed(&tick(&mut ui, 3));
    assert_eq!(second.input.text, "It works");
    assert_eq!(second.typing.seen, [typed(&first).typing.now]);
    assert!(!tick(&mut ui, 4).iter().any(is_ours), "nothing is new");
}

#[test]
fn a_refused_comment_stays_in_the_form() {
    let mut ui = form();
    ui.keys("It works.");
    let (ask, _) = asked(&ui.ctrl('s'));
    let why = "Jira doesn't let you comment here.".to_string();
    answer(&mut ui, ask, PostAnswer::NotSent { id: ID, why });
    assert!(ui.shows("Jira doesn't let you comment here."));
    assert!(ui.shows("It works."));
    let again = typed(&ui.ctrl('s'));
    assert_eq!(again.input.text, "It works.");
}

#[test]
fn a_question_is_answered_before_anything_is_sent() {
    let question = "Your comment was changed in Jira.\nThere: Old\nHere: New\nReplace it?";
    let ask_user = || PostAnswer::Ask {
        id: ID,
        question: question.into(),
        agree: AGREE,
        audience: None,
    };
    let mut ui = form();
    ui.keys("New");
    let (ask, _) = asked(&ui.ctrl('s'));
    answer(&mut ui, ask, ask_user());
    assert!(ui.shows("There: Old") && ui.shows("Here: New"));
    assert_eq!(ui.keys("n"), []);
    assert!(ui.shows("Who sees it"), "the text is still open");

    let (ask, _) = asked(&ui.ctrl('s'));
    answer(&mut ui, ask, ask_user());
    let (_, request) = asked(&ui.keys("y"));
    let PostRequest::Send { agreed, .. } = request else {
        panic!("it is sent");
    };
    assert_eq!(agreed, Some(AGREE));
}

#[test]
fn a_closed_form_keeps_its_text() {
    let mut ui = form();
    ui.keys("Half a tho");
    let effects = ui.key(ESC);
    assert_eq!(typed(&effects).input.text, "Half a tho");
    kept(&mut ui, asked(&effects).0);
    assert!(ui.bottom().contains("Kept as a draft"), "{}", ui.bottom());

    let mut empty = form();
    let (_, request) = asked(&empty.key(ESC));
    assert!(matches!(request, PostRequest::Drop { id: ID, .. }));
}

#[test]
fn looking_at_a_draft_from_before_does_not_throw_it_away() {
    let mut page = page(PostKind::Comment);
    page.is_kept = true;
    page.input.text = "From yesterday".into();
    let mut ui = form_with(page);
    receive(&mut ui, unsent(PostStage::Writing));
    assert_eq!(ui.key(ESC), []);
    assert!(ui.bottom().contains("Kept as a draft"), "{}", ui.bottom());
}

#[test]
fn throwing_a_text_away_asks_first() {
    let mut ui = form();
    ui.keys("No");
    assert_eq!(ui.ctrl('x'), []);
    assert!(ui.shows("Throw this text away?"));
    let (_, request) = dropped(&ui.keys("y"));
    assert!(matches!(request, PostRequest::Drop { id: ID, .. }));
    assert!(!ui.shows("Who sees it"));
}

#[test]
fn a_lost_engine_leaves_the_text_in_the_form() {
    let mut ui = form();
    ui.keys("It works.");
    ui.ctrl('s');
    ui.app.on_disconnect();
    assert!(ui.shows("It works."));
    assert_eq!(ui.key(ESC), []);
    assert!(ui.shows("the last words aren't saved"));

    ui.app.on_message(same_version());
    assert_eq!(typed(&tick(&mut ui, 5)).input.text, "It works.");
}

#[test]
fn the_text_can_be_written_in_the_users_editor() {
    let mut ui = form();
    ui.keys("Draft");
    let effects = ui.ctrl('e');
    let lent = effects.iter().find_map(|effect| match effect {
        Effect::EditPost(about) => Some(about),
        _ => None,
    });
    let lent = lent.expect("the editor starts");
    assert_eq!((lent.draft, &*lent.input.text), (ID, "Draft"));
    assert_eq!(typed(&effects).input.text, "Draft", "it is saved before");

    ui.app.on_edited(edited("From the editor\n"));
    assert!(ui.shows("From the editor"));
    assert_eq!(typed(&ui.ctrl('s')).input.text, "From the editor\n");
}

#[test]
fn a_broken_editor_asks_about_what_it_saved() {
    let mut ui = form();
    ui.keys("Draft");
    ui.ctrl('e');
    ui.app.on_edited(Edited {
        why: Some("The editor ended with an error.".into()),
        ..edited("Half")
    });
    assert!(ui.shows("ended with an error") && ui.shows("Half"));
    ui.keys("n");
    assert!(ui.shows("Draft"));
}

#[test]
fn a_text_that_a_closed_window_left_is_offered() {
    let mut page = page(PostKind::Comment);
    let file = uuid::Uuid::from_u128(9);
    page.found = Some(FoundText {
        file,
        field: None,
        text: "From before".into(),
    });
    let mut ui = form_with(page);
    assert!(ui.shows("From before"));
    ui.keys("y");
    let sent = typed(&ui.ctrl('s'));
    assert_eq!(sent.input.text, "From before");
    assert_eq!(sent.typing.edited, [KnownText::of(file, "From before")]);
}

#[test]
fn unsent_ones_are_announced_and_opened_again() {
    let mut ui = Ui::showing(unsent(PostStage::Missing));
    assert!(ui.bottom().contains(":unsent"), "{}", ui.bottom());
    ui.command(":unsent");
    let entry = "Comment on PAY-142 (probably not sent): It works";
    assert!(ui.shows(entry), "{}", ui.text());
    let (ask, request) = asked(&ui.keys("1"));
    assert_eq!(request, PostRequest::Open { id: ID });
    let mut page = page(PostKind::Comment);
    page.input.text = "It works offline.".into();
    answer(&mut ui, ask, PostAnswer::Page(Box::new(page)));
    assert!(ui.shows("It works offline."));

    let mut none = Ui::demo();
    none.command(":unsent");
    assert!(none.bottom().contains("Jira has all"), "{}", none.bottom());
}

#[test]
fn unsent_ones_stand_under_the_comments() {
    let mut ui = story_with(talk());
    receive(
        &mut ui,
        unsent(PostStage::Refused("It is too long.".into())),
    );
    assert!(ui.shows("Not sent yet") && ui.shows("Jira refused it"));
    assert!(ui.shows("It is too long."), "{}", ui.text());
    at(&mut ui, "It works offline.");
    let (_, request) = asked(&ui.key(ENTER));
    assert_eq!(request, PostRequest::Open { id: ID });
}

#[test]
fn one_on_its_way_cannot_be_opened() {
    let mut ui = story_with(talk());
    receive(&mut ui, unsent(PostStage::Sending));
    at(&mut ui, "It works offline.");
    assert_eq!(ui.key(ENTER), []);
    assert!(ui.bottom().contains("on its way"), "{}", ui.bottom());
}
