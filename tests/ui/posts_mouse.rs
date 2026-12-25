//! The same with the mouse.

use cruisectl::domain::*;

use super::posts_support::*;
use super::support::*;

#[test]
fn a_comment_can_be_written_and_sent_with_the_mouse() {
    let mut ui = form();
    ui.keys("Ask @");
    ui.click("Jonas Weber");
    let input = typed(&ui.click("Ctrl+s")).input;
    assert_eq!(input.text, "Ask @Jonas Weber ");
    assert_eq!(input.people.len(), 1);
}

#[test]
fn a_click_puts_the_cursor_into_the_text() {
    let mut page = page(PostKind::Comment);
    page.input.text = "One\nTwo three".into();
    let mut ui = form_with(page);
    ui.click("three");
    ui.keys("and ");
    assert_eq!(typed(&ui.ctrl('s')).input.text, "One\nTwo and three");
}

#[test]
fn a_click_goes_to_the_row_of_a_time() {
    let mut page = page(PostKind::Time);
    page.input.started = "2026-03-10 13:00".into();
    let mut ui = form_with(page);
    ui.click("Started");
    ui.key(BACKSPACE);
    ui.keys("5");
    ui.click("Time spent");
    ui.keys("2h");
    let input = typed(&ui.ctrl('s')).input;
    assert_eq!((&*input.spent, &*input.started), ("2h", "2026-03-10 13:05"));
}

#[test]
fn the_buttons_close_and_throw_away() {
    let mut ui = form();
    ui.keys("Hm");
    ui.click("Ctrl+x");
    assert!(ui.shows("Throw this text away?"));
    ui.keys("n");
    let (ask, _) = asked(&ui.click("Esc"));
    kept(&mut ui, ask);
    assert!(ui.bottom().contains("Kept as a draft"), "{}", ui.bottom());
}

#[test]
fn a_right_click_on_a_comment_offers_to_answer_it() {
    let mut ui = story_with(talk());
    ui.right_click("Does it work offline?");
    ui.click("Answer (C)");
    assert!(ui.shows("Asking Jira"));
}

#[test]
fn a_double_click_opens_an_unsent_one() {
    let mut ui = story_with(talk());
    receive(&mut ui, unsent(PostStage::Writing));
    let (_, request) = asked(&ui.double_click("It works offline."));
    assert_eq!(request, PostRequest::Open { id: ID });
}

#[test]
fn a_pasted_text_goes_into_the_form() {
    let mut ui = form();
    ui.buffer();
    ui.app.on_paste("One\r\nTwo");
    assert_eq!(typed(&ui.ctrl('s')).input.text, "One\nTwo");
}
