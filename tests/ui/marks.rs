//! What the board and a story say about whether the story can be started.

use cruisectl::domain::*;

use super::detail_support::*;
use super::lists::{cursor_row, go_to, open};
use super::support::*;

pub const QUESTION: &str = "Who gets the message?";

pub fn mark(readiness: Readiness, by: ReadyBy, holds: Holds) -> StoryMark {
    let questions = match &readiness {
        Readiness::Unclear(_) => vec![QUESTION.into(), "Until when?".into()],
        _ => Vec::new(),
    };
    StoryMark {
        answer: ReadyAnswer {
            readiness,
            questions,
        },
        by,
        at: now(),
        holds,
    }
}

/// As the engine shows it: only an answer that holds counts.
pub fn with_mark(mut data: Snapshot, number: u32, mark: StoryMark) -> Snapshot {
    let key = StoryKey(format!("PAY-{number}"));
    let mut stories = data.stories.iter_mut();
    let story = stories.find(|story| story.key == key).expect("a story");
    story.readiness = match mark.holds {
        Holds::Yes => mark.answer.readiness.clone(),
        Holds::Changed | Holds::Unsure => Readiness::Unknown,
    };
    story.mark = Some(Box::new(mark));
    data
}

pub fn unclear() -> Readiness {
    Readiness::Unclear("Nobody says who is told.".into())
}

pub fn codex() -> ReadyBy {
    ReadyBy::Agent("Codex".into())
}

#[test]
fn the_backlog_never_calls_a_changed_story_ready() {
    for holds in [Holds::Changed, Holds::Unsure] {
        let mark = mark(Readiness::Ready, codex(), holds);
        let mut ui = open(":backlog", with_mark(snapshot(), 155, mark));

        go_to(&mut ui, "PAY-155");

        let row = cursor_row(&ui);
        assert!(row.contains("check again"), "{row}");
        assert!(!row.contains("ready"), "{row}");
    }
}

#[test]
fn the_overview_says_who_found_it_out() {
    for (by, text) in [
        (ReadyBy::Me, "✓ Ready (you said so)"),
        (codex(), "✓ Ready (says Codex)"),
        (ReadyBy::Rules, "✓ Ready (by the rules of cruisectl)"),
    ] {
        let data = with_mark(snapshot(), 155, mark(Readiness::Ready, by, Holds::Yes));
        assert_eq!(value(&tab(data, story(155), "1"), "Readiness"), text);
    }
}

#[test]
fn the_overview_says_that_an_answer_may_be_old() {
    for (holds, text) in [
        (Holds::Changed, "? Changed since the last check."),
        (Holds::Unsure, "? It isn't clear whether the last check"),
    ] {
        let data = with_mark(snapshot(), 155, mark(Readiness::Ready, codex(), holds));
        let ui = tab(data, story(155), "1");
        assert!(value(&ui, "Readiness").starts_with(text), "{}", ui.text());
        assert!(!ui.shows("Ready"), "{}", ui.text());
    }
}

#[test]
fn the_story_tab_shows_the_open_questions() {
    let data = with_mark(snapshot(), 157, mark(unclear(), codex(), Holds::Yes));

    let ui = tab(data, story(157), "2");

    for text in [
        "! Unclear  says Codex",
        "Nobody says who is told.",
        "Open questions",
        "1  Who gets the message?",
        "2  Until when?",
    ] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
}

#[test]
fn old_questions_stay_but_say_that_they_are_old() {
    let data = with_mark(snapshot(), 157, mark(unclear(), codex(), Holds::Changed));

    let ui = tab(data, story(157), "2");

    for text in [
        "? Changed since the last check.",
        "Before: unclear  says Codex",
        QUESTION,
    ] {
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
    assert!(!ui.shows("! Unclear"), "{}", ui.text());
}

#[test]
fn a_mark_that_holds_again_is_shown_at_once() {
    let old = with_mark(snapshot(), 157, mark(unclear(), codex(), Holds::Changed));
    let mut ui = tab(old, story(157), "2");
    assert!(ui.shows("Before: unclear"));

    let new = with_mark(snapshot(), 157, mark(unclear(), codex(), Holds::Yes));
    show(&mut ui, new);

    assert!(ui.shows("! Unclear"), "{}", ui.text());
    assert!(!ui.shows("Before: unclear"), "{}", ui.text());
}

#[test]
fn nothing_in_an_answer_controls_the_terminal() {
    let bad = "\u{1b}[31mred";
    let mut bad_mark = mark(
        Readiness::Unclear(bad.into()),
        ReadyBy::Agent(bad.into()),
        Holds::Yes,
    );
    bad_mark.answer.questions = vec![bad.into()];
    let data = with_mark(snapshot(), 157, bad_mark);

    for number in ["1", "2"] {
        let ui = tab(data.clone(), story(157), number);
        assert!(!ui.text().contains('\u{1b}'));
    }
}
