//! Clicking in the detail view and in the help.

use cruisectl::domain::*;
use cruisectl::ui::app::Effect;

use super::clicks::SIZES;
use super::detail_support::*;
use super::reading::{plain, *};
use super::support::*;

const PAGE: &str = "https://shop.example/browse/PAY-1";

#[test]
fn the_tabs_can_be_clicked() {
    for size in SIZES {
        for (tab, key) in [("4 Changes", "4"), ("6 Checks", "6"), ("1 Overview", "1")] {
            let start = || {
                let mut ui = detail(snapshot(), story(142));
                ui.size = size;
                ui.keys("2");
                ui
            };
            let (mut clicked, mut pressed) = (start(), start());
            clicked.click(tab);
            pressed.keys(key);
            assert_eq!(clicked.text(), pressed.text(), "{tab}");
        }
    }
}

/// The tab was of the story that is gone.
#[test]
fn a_tab_of_an_old_frame_does_nothing() {
    let mut ui = detail(snapshot(), story(142));
    let place = ui.place_of("4 Changes");
    show(
        &mut ui,
        with(|s| s.stories.retain(|x| x.key.0 != "PAY-142")),
    );

    ui.blind_mouse(LEFT, place, 1000);

    assert_eq!(ui.bottom(), " PAY-142 isn't there any more.");
}

#[test]
fn a_click_switches_between_pull_requests() {
    let mut ui = detail(two_prs(), story(142));
    ui.keys("4");
    assert!(ui.shows("1 of 2, h/l to switch"), "{}", ui.text());
    let (x, y) = ui.place_of("h/l to switch");
    ui.mouse(LEFT, (x + 2, y));
    assert!(ui.shows("2 of 2"), "{}", ui.text());
    let (x, y) = ui.place_of("h/l to switch");
    ui.mouse(LEFT, (x, y));
    assert!(ui.shows("1 of 2"), "{}", ui.text());
}

#[test]
fn a_click_puts_the_cursor_on_a_row_of_the_text() {
    for size in SIZES {
        let mut ui = reading(whole(142));
        ui.size = size;
        ui.keys("G");
        let before = ui.lines();
        ui.mouse(LEFT, (12, 10));
        assert_eq!(ui.place_of("▌").1, 10, "{}", ui.text());
        let text = |line: &str| line.replace('▌', " ").trim_end().to_string();
        assert_eq!(text(&ui.lines()[10]), text(&before[10]), "nothing scrolled");
    }
}

/// The text changed, and another row is there now.
#[test]
fn a_row_that_is_gone_is_not_selected() {
    let of = |first: &str| StoryDetails {
        description: vec![paragraph(first), paragraph("Second.")],
        ..whole(142)
    };
    let mut ui = reading(of("First."));
    ui.app.on_tick(at(20));
    let (_, y) = ui.place_of("Second.");
    ui.keys("gg");
    let before = ui.place_of("▌");
    let longer = StoryDetails {
        description: vec![paragraph("First."), paragraph("New."), paragraph("Second.")],
        ..whole(142)
    };
    answer(&mut ui, 2, 142, Ok(longer));

    ui.blind_mouse(LEFT, (5, y), 1000);

    assert_eq!(ui.place_of("▌"), before, "{}", ui.text());
}

fn link(text: &str, address: &str) -> Span {
    Span {
        link: Some(address.into()),
        ..plain(text)
    }
}

fn with_links() -> Ui {
    let details = StoryDetails {
        description: vec![
            Block::Paragraph(vec![
                plain("日本 See "),
                link("the plan", PAGE),
                plain(" and "),
                link("the other one", "https://shop.example/browse/PAY-2"),
            ]),
            Block::Paragraph(vec![link("Elsewhere", "https://evil.example/x")]),
        ],
        links: vec![Linked {
            relation: "blocks".into(),
            key: StoryKey("PAY-151".into()),
            title: "Add rate limit".into(),
            status: "In Progress".into(),
        }],
        ..whole(142)
    };
    let mut ui = reading(details);
    ui.app = ui.app.with_site(Some("shop.example".into()));
    ui.size = (160, 45);
    ui
}

#[test]
fn a_link_opens_with_a_double_click_as_with_enter() {
    let mut ui = with_links();
    assert_eq!(ui.click("the plan"), [], "the first click only selects");
    let (_, y) = ui.place_of("the plan");
    assert_eq!(ui.place_of("▌").1, y);

    let page = |n| {
        [Effect::Browse(format!(
            "https://shop.example/browse/PAY-{n}"
        ))]
    };
    assert_eq!(ui.double_click("the plan"), page(1));
    assert_eq!(ui.double_click("the other one"), page(2));
    // The address behind it belongs to it.
    assert_eq!(
        ui.double_click("(https://shop.example/browse/PAY-2"),
        page(2)
    );
    assert_eq!(ui.double_click("日本 See"), [], "several, so it asks which");
    assert!(ui.shows("Which link?"), "{}", ui.text());
    assert_eq!(ui.click("the other one ("), page(2));

    // Only pages of the site of Jira are ever opened.
    assert_eq!(ui.double_click("Elsewhere"), []);
    let text = " This link isn't on shop.example, so it wasn't opened.";
    assert_eq!(ui.bottom(), text);
    assert_eq!(ui.key(ENTER), []);
    assert_eq!(ui.bottom(), text, "Enter does the same");
}

#[test]
fn a_linked_story_opens() {
    for keyed in [false, true] {
        let mut ui = with_links();
        if keyed {
            ui.click("PAY-151");
            assert!(hints(&ui).contains("Enter Open"), "{}", hints(&ui));
            ui.key(ENTER);
        } else {
            ui.double_click("PAY-151");
        }
        assert!(body(&ui)[0].starts_with(" PAY-151"), "{}", ui.text());
    }
}

#[test]
fn a_linked_story_that_is_not_here_opens_in_the_browser() {
    let mut ui = with_links();
    show(
        &mut ui,
        with(|s| s.stories.retain(|x| x.key.0 != "PAY-151")),
    );
    let page = "https://shop.example/browse/PAY-151".to_string();
    assert_eq!(ui.double_click("PAY-151"), [Effect::Browse(page)]);
}

#[test]
fn a_link_over_several_rows_and_in_a_table_can_be_clicked() {
    let long = "a link with a text that is far too long for a single row of this small window";
    let details = StoryDetails {
        description: vec![
            Block::Paragraph(vec![link(long, PAGE)]),
            Block::Table(vec![vec![
                vec![plain("日本")],
                vec![plain("see "), link("table link", PAGE)],
            ]]),
        ],
        ..whole(142)
    };
    let mut ui = reading(details);
    ui.app = ui.app.with_site(Some("shop.example".into()));
    for text in ["a link with", "small window", "table link"] {
        assert_eq!(
            ui.double_click(text),
            [Effect::Browse(PAGE.into())],
            "{text}"
        );
    }
    assert_eq!(ui.click("see "), []);
}

#[test]
fn a_command_in_the_help_can_be_clicked() {
    let mut ui = Ui::demo();
    ui.size = (160, 45);
    ui.keys("?");
    ui.click(":backlog");
    assert!(ui.shows("Sprint 42  active"), "{}", ui.text());
    ui.keys("?");
    assert_eq!(ui.click(":q, :quit"), [Effect::Quit]);
}

/// Its keys do there what they always do in the help.
#[test]
fn a_key_in_the_help_does_what_the_key_does() {
    // The first keys come below all the commands.
    let size = (80, 32);
    let mut ui = Ui::demo();
    ui.size = size;
    ui.keys("?");
    ui.click("j, Down");
    let mut keyed = Ui::demo();
    keyed.size = size;
    keyed.keys("?j");
    assert_eq!(ui.text(), keyed.text());
}

/// It would end the work of every other window too, so a click only writes it.
#[test]
fn a_click_alone_never_stops_the_engine() {
    let mut ui = Ui::demo();
    ui.size = (160, 45);
    ui.keys("?");
    assert_eq!(ui.click(":shutdown"), []);
    assert!(ui.bottom().starts_with(" :shutdown"), "{}", ui.bottom());
}

/// The story is read every 20 seconds, mostly with the same text.
#[test]
fn only_a_new_text_parts_two_clicks_on_a_link() {
    let of = |text: &str| StoryDetails {
        description: vec![
            Block::Paragraph(vec![Span {
                link: Some(PAGE.into()),
                ..plain("The plan")
            }]),
            paragraph(text),
        ],
        ..whole(142)
    };
    let opened = |next: Result<StoryDetails, &str>| {
        let mut ui = reading(of("Old."));
        ui.app = ui.app.with_site(Some("shop.example".into()));
        ui.app.on_tick(at(20));
        let place = ui.place_of("The plan");
        ui.blind_mouse(LEFT, place, 30_000);
        answer(&mut ui, 2, 142, next);
        ui.buffer();
        ui.blind_mouse(LEFT, place, 30_100).len()
    };
    assert_eq!(opened(Ok(of("Old."))), 1, "the same text");
    assert_eq!(opened(Ok(of("New."))), 0, "another text");
    assert_eq!(opened(Err("Jira is away.")), 0, "a new line above it");
}
