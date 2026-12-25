//! Reading whole stories: when they are asked for, and what counts.

use cruisectl::demo;
use cruisectl::domain::*;
use cruisectl::protocol::{PROTOCOL, ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use jiff::{SignedDuration, Timestamp};

use super::detail_support::*;
use super::support::*;

const OFFLINE: &str = "You're offline.";

pub fn key(number: u32) -> StoryKey {
    StoryKey(format!("PAY-{number}"))
}

/// The whole story as the demo has it.
pub fn whole(number: u32) -> StoryDetails {
    let ports = demo::ports(now());
    wait(ports.jira.details(&key(number), None)).expect("the demo knows it")
}

pub fn paragraph(text: &str) -> Block {
    Block::Paragraph(vec![plain(text)])
}

pub fn plain(text: &str) -> Span {
    Span {
        text: text.into(),
        ..Span::default()
    }
}

/// The question as the engine gets it.
fn asks(ask: u64, number: u32) -> [Effect; 1] {
    asks_again(ask, number, None)
}

/// The question of somebody who has this many comments.
pub fn asks_again(ask: u64, number: u32, known_comments: Option<u64>) -> [Effect; 1] {
    [Effect::Send(ToEngine::Details {
        ask,
        key: key(number),
        known_comments,
    })]
}

pub fn answer(ui: &mut Ui, ask: u64, number: u32, answer: Result<StoryDetails, &str>) {
    ui.app.on_message(ToUi::Details {
        ask,
        key: key(number),
        answer: answer.map(Box::new).map_err(Unread::for_now),
    });
}

pub fn at(seconds: i64) -> Timestamp {
    now() + SignedDuration::from_secs(seconds)
}

/// What a tick does besides telling what is on the screen, which `on_screen` tests.
pub fn tick(ui: &mut Ui, now: Timestamp) -> Vec<Effect> {
    let mut effects = ui.app.on_tick(now);
    effects.retain(|effect| !matches!(effect, Effect::Send(ToEngine::OnScreen(_))));
    effects
}

/// The Story tab with a question on its way.
pub fn loading(number: u32) -> Ui {
    let mut ui = detail(snapshot(), story(number));
    ui.keys("2");
    assert_eq!(tick(&mut ui, now()), asks(1, number));
    ui
}

/// The Story tab with this text.
pub fn reading(details: StoryDetails) -> Ui {
    let mut ui = loading(142);
    answer(&mut ui, 1, 142, Ok(details));
    ui
}

fn saying(text: &str) -> StoryDetails {
    StoryDetails {
        description: vec![paragraph(text)],
        ..whole(155)
    }
}

#[test]
fn a_story_is_asked_for_when_it_opens_and_every_20_seconds() {
    let count = Some(whole(142).comment_total);
    let mut ui = list(snapshot(), &[story(142)]);
    assert_eq!(tick(&mut ui, at(0)), [], "nothing is open");

    ui.key(ENTER);
    assert_eq!(tick(&mut ui, at(1)), asks(1, 142));
    assert_eq!(tick(&mut ui, at(2)), [], "one question at a time");
    assert_eq!(tick(&mut ui, at(60)), [], "it still waits");
    answer(&mut ui, 1, 142, Ok(whole(142)));
    assert_eq!(tick(&mut ui, at(61)), asks_again(2, 142, count));
    answer(&mut ui, 2, 142, Err(OFFLINE));
    assert_eq!(tick(&mut ui, at(80)), []);
    assert_eq!(tick(&mut ui, at(81)), asks_again(3, 142, count));
    answer(&mut ui, 3, 142, Ok(whole(142)));
    // The clock of the computer was set back.
    assert_eq!(tick(&mut ui, at(-900)), asks(4, 142));

    ui.key(ESC);
    assert_eq!(tick(&mut ui, at(500)), [], "nobody reads it any more");
    ui.key(ENTER);
    assert_eq!(tick(&mut ui, at(501)), asks(5, 142));
}

#[test]
fn a_pull_request_shows_the_whole_story_it_belongs_to() {
    let mut ui = detail(snapshot(), pr(88));
    assert_eq!(tick(&mut ui, now()), asks(1, 142));

    let mut ui = detail(snapshot(), ItemRef::Run(2));
    let looks = Subject::Failure {
        repo: "shop/billing-api".into(),
        run: 2,
        attempt: 1,
    };
    let looks = Effect::Send(ToEngine::Look { ask: 1, at: looks });
    assert_eq!(tick(&mut ui, now()), [looks], "a run without a story");
}

#[test]
fn an_answer_for_another_story_is_ignored() {
    let mut ui = loading(142);

    answer(&mut ui, 1, 155, Ok(saying("Of another story.")));

    assert!(!ui.shows("Of another story."), "{}", ui.text());
    assert!(ui.shows("Loading the whole story..."), "{}", ui.text());
    answer(&mut ui, 1, 142, Ok(saying("The right one.")));
    assert!(ui.shows("The right one."), "{}", ui.text());
}

#[test]
fn an_older_answer_that_comes_late_is_ignored() {
    let mut ui = loading(142);
    ui.keys("1");
    ui.key(ESC);
    ui.key(ENTER);
    ui.keys("2");
    assert_eq!(tick(&mut ui, at(1)), asks(2, 142));

    answer(&mut ui, 1, 142, Ok(saying("An old text.")));
    assert!(!ui.shows("An old text."), "{}", ui.text());
    answer(&mut ui, 2, 142, Ok(saying("The new text.")));
    answer(&mut ui, 1, 142, Ok(saying("An old text.")));
    answer(&mut ui, 1, 142, Err("An old problem."));

    assert!(ui.shows("The new text."), "{}", ui.text());
    assert!(!ui.shows("An old problem."), "{}", ui.text());
}

#[test]
fn an_answer_after_the_story_was_closed_changes_nothing() {
    let mut ui = loading(142);
    ui.key(ESC);
    let before = ui.text();

    answer(&mut ui, 1, 142, Ok(whole(142)));

    assert_eq!(ui.text(), before);
}

#[test]
fn the_old_text_stays_while_a_new_one_loads_and_after_a_failure() {
    let mut ui = loading(142);
    assert!(ui.shows("As a payment operator"), "the short text");
    answer(&mut ui, 1, 142, Err(OFFLINE));
    let only_short = "! Only the short text is here. You're offline.";
    assert!(ui.shows(only_short), "{}", ui.text());
    assert!(ui.shows("As a payment operator"), "{}", ui.text());

    ui.app.on_tick(at(20));
    answer(&mut ui, 2, 142, Ok(saying("The whole text.")));
    assert!(!ui.shows("offline"), "{}", ui.text());
    ui.app.on_tick(at(40));
    assert!(ui.shows("The whole text.") && ui.shows("Updating..."));
    answer(&mut ui, 3, 142, Err(OFFLINE));

    assert!(ui.shows("The whole text."), "{}", ui.text());
    assert!(!ui.shows("Updating..."), "{}", ui.text());
    let old = "! This text is from just now. You're offline.";
    assert!(ui.shows(old), "{}", ui.text());
}

#[test]
fn a_lost_engine_ends_the_question_and_a_new_one_gets_it_again() {
    let mut ui = loading(142);
    ui.app.on_disconnect();
    assert_eq!(tick(&mut ui, at(1)), []);
    assert!(!ui.shows("Loading the whole"), "{}", ui.text());

    ui.app.on_message(same_version());

    assert_eq!(tick(&mut ui, at(2)), asks(2, 142));

    ui.app.on_message(welcome(PROTOCOL + 1, "0.0.9", 0));
    assert_eq!(tick(&mut ui, at(90)), [], "it does not know the question");
}

#[test]
fn the_place_in_the_text_stays_when_it_loads_again() {
    let mut ui = reading(whole(142));
    ui.keys("/on the status page");
    ui.key(ENTER);
    let line = cursor(&ui);
    ui.app.on_tick(at(20));
    answer(&mut ui, 2, 142, Ok(whole(142)));
    show(&mut ui, snapshot());

    assert_eq!(cursor(&ui), line);
}

fn commented(count: i64, words: usize) -> StoryDetails {
    let comment = |number: i64| RichComment {
        id: number.to_string(),
        author: person("Jonas"),
        at: ago(count - number + 1),
        text: vec![paragraph(&format!(
            "Comment {number}. {}",
            "word ".repeat(words)
        ))],
        audience: None,
    };
    StoryDetails {
        comments: (1..=count).map(comment).collect(),
        ..whole(142)
    }
}

#[test]
fn comments_that_are_left_out_are_mentioned() {
    let thread = |older| {
        told(StoryDetails {
            older_comments: older,
            ..commented(2, 1)
        })
    };
    let hint = "only in the browser.";

    let text = thread(203);
    assert!(text.contains("Comments  the newest 2 of 205"), "{text}");
    let note = text.find("The 203 older ones are only in the browser.");
    assert!(note.is_some() && note < text.find("Comment 1."), "{text}");
    let text = thread(1);
    assert!(text.contains("The oldest one is only in the browser."));
    assert!(!thread(0).contains(hint));
}

/// Making the rows anew for every key takes minutes here.
#[test]
fn thousands_of_comments_and_very_long_texts_stay_fast() {
    let mut ui = reading(commented(5_000, 40));
    ui.keys("G");
    assert!(ui.shows("Comment 5000."), "{}", ui.text());
    for _ in 0..40 {
        ui.keys("kj");
        ui.ctrl('u');
    }
    ui.keys("/comment 4321.");
    ui.key(ENTER);
    assert!(cursor(&ui).contains("Comment 4321."), "{}", ui.text());

    let started = std::time::Instant::now();
    let mut listed = reading(with_criteria(20_000));
    listed.keys("Ggg");
    assert!(listed.shows("Entry 1."), "{}", listed.text());
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(10), "{took:?}");

    let mut ui = reading(saying(&"abc ".repeat(1 << 18)));
    ui.keys("Gggjjjj");
    let mut ui2 = reading(saying(&"x".repeat(1 << 18)));
    ui2.keys("Gggjjjj");
    assert!(ui.shows("abc abc") && ui2.shows("xxxxxx"));
}

/// A list in the description whose entries are the criteria.
fn with_criteria(count: usize) -> StoryDetails {
    let entries = (1..=count).map(|number| format!("Entry {number}."));
    let item = |text: &String| Block::Item {
        depth: 0,
        marker: "•".into(),
        spans: vec![plain(text)],
    };
    let criteria: Vec<String> = entries.collect();
    StoryDetails {
        description: criteria.iter().map(item).collect(),
        criteria,
        ..whole(142)
    }
}

/// The text of the Story tab in a high window.
pub fn told(details: StoryDetails) -> String {
    let mut ui = reading(details);
    ui.size = (80, 400);
    ui.text()
}

#[test]
fn control_characters_never_reach_the_terminal() {
    let evil = "\u{1b}]0;x\u{7}[31mred\u{202e}\u{85}\nnext\r\t";
    let mut details = whole(142);
    let spans = || vec![plain(evil)];
    let inner = || vec![paragraph(evil), Block::Unknown(evil.into())];
    details.description = vec![
        paragraph(evil),
        Block::Heading(1, spans()),
        Block::Item {
            depth: 0,
            marker: evil.into(),
            spans: spans(),
        },
        Block::Code {
            language: Some(evil.into()),
            text: evil.into(),
        },
        Block::Quote(inner()),
        Block::Table(vec![vec![spans(), spans()]]),
        Block::Expand {
            title: evil.into(),
            blocks: inner(),
        },
        Block::Panel {
            kind: evil.into(),
            blocks: inner(),
        },
        Block::Label(evil.into()),
        Block::Paragraph(vec![Span {
            link: Some(evil.into()),
            ..plain(evil)
        }]),
    ];
    details.criteria = vec![evil.into()];
    let linked = Linked {
        relation: evil.into(),
        key: StoryKey(evil.into()),
        title: evil.into(),
        status: evil.into(),
    };
    details.subtasks = vec![linked.clone()];
    details.links = vec![linked];
    details.attachments[0].name = evil.into();
    details.comments = vec![RichComment {
        id: evil.into(),
        author: person(evil),
        at: now(),
        text: inner(),
        audience: None,
    }];

    let text = told(details);

    assert!(text.matches("[31mred").count() >= 20, "{text}");
    let bad = |c: char| (c.is_control() && c != '\n') || c == '\u{202e}';
    assert!(!text.contains(bad), "{text:?}");
    let mut ui = loading(142);
    answer(&mut ui, 1, 142, Err(evil));
    assert!(ui.shows("[31mred") && !ui.text().contains(bad));
}

#[test]
fn a_strange_block_hides_nothing_behind_it() {
    let nested = (0..60).fold(vec![paragraph("At the bottom.")], |blocks, _| {
        vec![Block::Quote(blocks)]
    });
    let wide = vec![vec![plain("cell")]; 300];
    let strange = [
        Block::Paragraph(Vec::new()),
        paragraph(""),
        paragraph("\u{200b}"),
        Block::Heading(0, Vec::new()),
        Block::Heading(200, vec![plain("Deep heading")]),
        Block::Item {
            depth: 255,
            marker: "9".repeat(500),
            spans: Vec::new(),
        },
        Block::Code {
            language: None,
            text: String::new(),
        },
        Block::Quote(Vec::new()),
        Block::Table(Vec::new()),
        Block::Table(vec![Vec::new(), Vec::new()]),
        Block::Table(vec![wide]),
        Block::Expand {
            title: String::new(),
            blocks: Vec::new(),
        },
        Block::Panel {
            kind: String::new(),
            blocks: nested,
        },
        Block::Label(String::new()),
    ];
    for (number, block) in strange.into_iter().enumerate() {
        let name = format!("{number}: {block:?}");
        let mut details = whole(142);
        details.description = vec![block, paragraph("The rest.")];

        let mut ui = reading(details);
        ui.keys("/The rest.");
        ui.key(ENTER);

        assert!(cursor(&ui).contains("The rest."), "{name}\n{}", ui.text());
    }
}

#[test]
fn every_size_has_room_for_the_text() {
    let mut ui = reading(whole(142));
    for width in (80..=170).step_by(7) {
        for height in [24, 31, 45] {
            ui.size = (width, height);
            ui.keys("Gkkgg");
            assert!(ui.shows("Description"), "{}", ui.text());
        }
    }
}
