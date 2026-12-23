//! `Esc` after opening linked stories: one step back at a time.

use cruisectl::domain::*;
use cruisectl::protocol::ToEngine;
use cruisectl::ui::app::Effect;

use super::clicks::without;
use super::detail_support::{body, open_tab, show};
use super::lists::{cursor_row, open};
use super::reading::{answer, at, key, paragraph, whole};
use super::support::*;

/// The number of the question for this story, if the tick brings one.
pub fn asked(ui: &mut Ui, seconds: i64) -> Option<(u64, StoryKey)> {
    let effects = ui.app.on_tick(at(seconds));
    effects.into_iter().find_map(|effect| match effect {
        Effect::Send(ToEngine::Details { ask, key, .. }) => Some((ask, key)),
        _ => None,
    })
}

fn details(number: u32, links: &[u32]) -> StoryDetails {
    let link = |number: &u32| Linked {
        relation: "blocks".into(),
        key: key(*number),
        title: "Linked".into(),
        status: "To Do".into(),
    };
    StoryDetails {
        description: (1..=30)
            .map(|line| paragraph(&format!("Line {line} of {number}.")))
            .collect(),
        links: links.iter().map(link).collect(),
        ..whole(142)
    }
}

/// The Story tab of the open story gets a text with these links.
fn read(ui: &mut Ui, number: u32, links: &[u32]) {
    ui.keys("2");
    let (ask, asked) = asked(ui, 0).expect("a question");
    assert_eq!(asked, key(number));
    answer(ui, ask, number, Ok(details(number, links)));
}

/// Follows the last link to this story in the text.
fn try_link(ui: &mut Ui, number: u32) {
    ui.keys("G");
    let row = |ui: &Ui| ui.lines().iter().position(|line| line.contains('▌'));
    while row(ui).is_some_and(|y| !ui.lines()[y].contains(&format!("PAY-{number}"))) {
        ui.keys("k");
    }
    ui.key(ENTER);
}

pub fn follow(ui: &mut Ui, number: u32) {
    try_link(ui, number);
    assert!(is_open(ui, number), "{}", ui.text());
}

fn is_open(ui: &Ui, number: u32) -> bool {
    body(ui)[0].starts_with(&format!(" PAY-{number} "))
}

fn is_list(ui: &Ui) -> bool {
    ui.shows("Sprint 42  active")
}

/// The backlog with PAY-142 on top of it, whose text has a link to PAY-151,
/// and that one a link to PAY-133.
fn first(data: Snapshot) -> Ui {
    let mut ui = open(":backlog", data);
    ui.size = (80, 45);
    ui.double_click("PAY-142");
    read(&mut ui, 142, &[151]);
    ui
}

fn third(data: Snapshot) -> Ui {
    let mut ui = first(data);
    follow(&mut ui, 151);
    read(&mut ui, 151, &[133, 142]);
    follow(&mut ui, 133);
    ui
}

#[test]
fn esc_goes_back_story_by_story_to_the_same_place() {
    let mut ui = first(snapshot());
    ui.size = (80, 24);
    ui.keys("/PAY-151");
    ui.key(ENTER);
    let before = ui.text();
    assert!(ui.shows("Search: PAY-151"), "{before}");
    ui.key(ENTER);
    assert!(is_open(&ui, 151), "{}", ui.text());
    assert!(!ui.shows("Search:"), "{}", ui.text());
    read(&mut ui, 151, &[133]);
    ui.keys("jjj");
    follow(&mut ui, 133);

    ui.key(ESC);
    assert!(is_open(&ui, 151), "{}", ui.text());
    assert!(open_tab(&ui).contains("Story"), "{}", ui.text());
    assert!(
        ui.lines()
            .iter()
            .any(|x| x.contains('▌') && x.contains("PAY-133"))
    );
    ui.key(ESC);
    assert_eq!(ui.text(), before);
    // The search was there before, so it ends first.
    ui.key(ESC);
    assert!(is_open(&ui, 142) && !ui.shows("Search:"), "{}", ui.text());
    ui.key(ESC);
    assert!(is_list(&ui), "{}", ui.text());
    assert!(cursor_row(&ui).contains("PAY-142"));
}

/// Two stories that name each other make no endless way.
#[test]
fn a_story_on_the_way_is_gone_back_to() {
    let mut ui = first(snapshot());
    follow(&mut ui, 151);
    read(&mut ui, 151, &[142]);
    follow(&mut ui, 142);
    assert!(
        ui.lines()
            .iter()
            .any(|x| x.contains('▌') && x.contains("PAY-151"))
    );
    ui.key(ESC);
    assert!(is_list(&ui), "{}", ui.text());
}

#[test]
fn the_way_has_at_most_20_steps() {
    let mut ui = open(":backlog", long());
    ui.size = (80, 60);
    ui.double_click("PAY-901");
    for number in 901..925 {
        read(&mut ui, number, &[number + 1]);
        follow(&mut ui, number + 1);
    }
    for number in (905..925).rev() {
        ui.key(ESC);
        assert!(is_open(&ui, number), "{number}\n{}", ui.text());
    }
    ui.key(ESC);
    assert!(is_list(&ui), "{}", ui.text());
}

#[test]
fn stories_that_are_gone_are_skipped() {
    let mut ui = third(snapshot());
    show(&mut ui, without("PAY-151"));
    ui.key(ESC);
    assert!(is_open(&ui, 142), "{}", ui.text());

    let mut ui = first(snapshot());
    follow(&mut ui, 151);
    show(&mut ui, without("PAY-142"));
    ui.key(ESC);
    assert!(is_list(&ui), "{}", ui.text());
}

#[test]
fn the_way_ends_where_the_view_ends() {
    type Leave<'a> = (&'a str, &'a dyn Fn(&mut Ui));
    let leave: [Leave<'_>; 3] = [
        ("another screen", &|ui| {
            ui.command(":board");
            ui.command(":backlog");
        }),
        ("the story is gone", &|ui| {
            show(ui, without("PAY-133"));
            assert!(is_list(ui), "{}", ui.text());
            show(ui, snapshot());
        }),
        ("another account", &|ui| {
            let mut data = snapshot();
            data.account = Some(JiraAccount {
                site: "two.example".into(),
                email: "alex@shop.example".into(),
                board: 7,
            });
            show(ui, data);
            assert!(is_list(ui), "{}", ui.text());
        }),
    ];
    for (name, leave) in leave {
        let mut data = snapshot();
        data.account = Some(JiraAccount {
            site: "one.example".into(),
            email: "alex@shop.example".into(),
            board: 7,
        });
        let mut ui = third(data);
        leave(&mut ui);
        ui.double_click("PAY-139");
        assert!(is_open(&ui, 139), "{name}\n{}", ui.text());
        ui.key(ESC);
        assert!(is_list(&ui), "{name}\n{}", ui.text());
    }
}

#[test]
fn a_search_or_a_question_ends_before_the_story() {
    let mut ui = third(snapshot());
    ui.keys("/line");
    ui.key(ESC);
    assert!(is_open(&ui, 133), "{}", ui.text());
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 45);
    ui.keys("b");
    ui.double_click("PAY-142");
    read(&mut ui, 142, &[151]);
    follow(&mut ui, 151);
    ui.app.on_message(asks(1));
    ui.key(ESC);
    assert!(is_open(&ui, 151) && !ui.shows("Question 1?"));
    ui.key(ESC);
    assert!(is_open(&ui, 142), "{}", ui.text());
}

/// Its answer came while another story was open.
#[test]
fn a_story_with_an_open_question_is_asked_for_again() {
    let mut ui = first(snapshot());
    let (late, _) = asked(&mut ui, 20).expect("a newer text");
    follow(&mut ui, 151);
    assert_eq!(asked(&mut ui, 21).expect("a question").1, key(151));
    answer(&mut ui, late, 142, Ok(details(142, &[151])));
    ui.key(ESC);
    let (ask, asked) = asked(&mut ui, 22).expect("again, without a wait");
    assert_eq!(asked, key(142));
    let new = StoryDetails {
        description: vec![paragraph("The newest text.")],
        ..whole(142)
    };
    answer(&mut ui, ask, 142, Ok(new));
    assert!(ui.shows("The newest text."), "{}", ui.text());
}

#[test]
fn a_new_engine_is_asked_for_the_stories_on_the_way() {
    let mut ui = first(snapshot());
    asked(&mut ui, 20).expect("a newer text");
    follow(&mut ui, 151);
    ui.app.on_disconnect();
    ui.app.on_message(same_version());
    ui.key(ESC);
    assert!(is_open(&ui, 142), "{}", ui.text());
    assert_eq!(asked(&mut ui, 21).expect("a question").1, key(142));
}

#[test]
fn a_double_click_on_back_is_one_step() {
    let mut ui = third(snapshot());
    ui.double_click("Esc Back");
    assert!(is_open(&ui, 151), "{}", ui.text());
    ui.click("Esc Back");
    assert!(is_open(&ui, 142), "{}", ui.text());

    // The list has a filter, which the second click must not clear.
    let mut ui = open(":backlog", snapshot());
    ui.command("/PAY-1");
    ui.double_click("PAY-142");
    ui.double_click("Esc Back");
    assert!(ui.shows("Filter: PAY-1"), "{}", ui.text());
}

#[test]
fn a_link_to_the_open_story_is_no_step() {
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 45);
    ui.double_click("PAY-142");
    read(&mut ui, 142, &[142]);
    follow(&mut ui, 142);
    ui.key(ESC);
    assert!(is_list(&ui), "{}", ui.text());
}

/// It must not go back past the story either.
#[test]
fn a_link_to_a_story_that_is_gone_does_not_go_back() {
    let mut ui = first(snapshot());
    follow(&mut ui, 151);
    read(&mut ui, 151, &[142]);
    show(&mut ui, without("PAY-142"));
    try_link(&mut ui, 142);
    assert!(is_open(&ui, 151), "{}", ui.text());
}
