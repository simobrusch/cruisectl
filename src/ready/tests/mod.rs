mod answers;
mod data;

use serde_json::{Value, json};

use super::*;
use crate::domain::{
    Block, Fingerprint, LeftOut, Missing, Readiness, ReadyAnswer, ReadyRecord, RichComment, Span,
    Story, StoryDetails, fixtures, samples,
};
use crate::jira::adf;

fn story() -> Story {
    fixtures::story("PAY-1")
}

fn paragraph(text: &str) -> Block {
    let text = text.into();
    Block::Paragraph(vec![Span {
        text,
        ..Span::default()
    }])
}

fn comment(text: &str) -> RichComment {
    RichComment {
        text: vec![paragraph(text)],
        ..samples::details().comments[0].clone()
    }
}

/// A story that no rule stops.
fn details() -> StoryDetails {
    StoryDetails {
        description: vec![paragraph("Buyers can pay by card.")],
        criteria: vec!["Visa works".into()],
        comments: vec![comment("Which cards?"), comment("Only Visa")],
        older_comments: 0,
        comment_total: 2,
        comments_problem: None,
        ..samples::details()
    }
}

fn answer(readiness: &str, parts: &[&str], questions: &[&str]) -> Value {
    json!({"readiness": readiness, "reason": reason(readiness), "parts": parts, "questions": questions})
}

/// None for a story that is ready.
fn reason(readiness: &str) -> &str {
    if readiness == "ready" {
        ""
    } else {
        "Say who pays."
    }
}

fn read(value: &Value) -> ReadyAnswer {
    read_answer(value).expect("an answer")
}

fn why(readiness: &Readiness) -> &str {
    match readiness {
        Readiness::Unclear(why) | Readiness::TooBig(why) => why,
        _ => panic!("no reason: {readiness:?}"),
    }
}

#[test]
fn no_criteria_is_unclear_without_ai() {
    for criteria in [Vec::new(), vec![" \u{200b}".to_string()]] {
        let details = StoryDetails {
            criteria,
            ..details()
        };

        let found = rules(&story(), &details).expect("no AI needed");

        assert!(matches!(found, Readiness::Unclear(_)), "{found:?}");
        assert!(
            why(&found).contains("heading “Acceptance criteria”"),
            "{found:?}"
        );
    }
}

/// It says the same in every story.
#[test]
fn a_definition_of_done_alone_is_unclear_without_ai() {
    let heading = |words: &str| {
        let Block::Paragraph(spans) = paragraph(words) else {
            unreachable!("a paragraph");
        };
        Block::Heading(2, spans)
    };
    let found = |description: Vec<Block>| {
        let criteria = adf::criteria(&description);
        let details = StoryDetails {
            description,
            criteria,
            ..details()
        };
        why(&rules(&story(), &details).expect("no AI needed")).to_string()
    };
    let done = || vec![heading("Definition of done"), paragraph("Code is reviewed")];
    let empty = vec![heading("Acceptance criteria"), paragraph("TBD")];

    assert!(found(done()).contains("only has a general definition of done"));
    let both = [empty.clone(), done()].concat();
    assert!(found(both).contains("only has a general definition of done"));
    assert!(found(empty.clone()).contains("No list"));
    let blank = [empty, vec![heading("Definition of done")]].concat();
    assert!(found(blank).contains("No list"));
}

/// Somebody wrote them, so it must not look as if there were none.
#[test]
fn criteria_that_nobody_can_read_are_named() {
    let bold = |words: &str| {
        let mut block = paragraph(words);
        if let Block::Paragraph(spans) = &mut block {
            spans[0].bold = true;
        }
        block
    };
    let found = |below: &[Block]| {
        let description = [&[bold("Acceptance criteria")], below].concat();
        let criteria = adf::criteria(&description);
        let details = StoryDetails {
            description,
            criteria,
            ..details()
        };
        why(&rules(&story(), &details).expect("no AI needed")).to_string()
    };
    let code = Block::Unknown("Visa works".into());
    let below_another_title = [paragraph("TBD"), bold("API"), paragraph("Returns 200")];
    for unread in [
        vec![paragraph("[image]")],
        vec![Block::Quote(vec![paragraph("Visa works")])],
        vec![bold("Visa works"), bold("Amex works")],
        vec![code],
        below_another_title.to_vec(),
    ] {
        assert!(found(&unread).contains("could be read"), "{unread:?}");
    }
    for none in [
        vec![paragraph("TBD")],
        vec![Block::Rule],
        vec![paragraph("Out of scope: Amex")],
        vec![bold("Notes"), paragraph("Ask the bank")],
    ] {
        let none = [&none[..], &[paragraph("Notes:"), paragraph("x")]].concat();
        assert!(found(&none).contains("No list"), "{none:?}");
    }
    let plain = [paragraph("Acceptance criteria"), paragraph("Visa works")];
    let details = StoryDetails {
        criteria: adf::criteria(&plain),
        description: plain.to_vec(),
        ..details()
    };
    let found = rules(&story(), &details).expect("no AI needed");
    assert!(why(&found).contains("could be read"), "{found:?}");
    assert!(why(&found).contains("“Acceptance criteria”"), "{found:?}");
}

#[test]
fn no_description_is_unclear_without_ai() {
    for description in [Vec::new(), vec![paragraph(" \n\u{200b}"), Block::Rule]] {
        let details = StoryDetails {
            description,
            ..details()
        };

        let found = rules(&story(), &details).expect("no AI needed");

        assert!(matches!(found, Readiness::Unclear(_)), "{found:?}");
        assert!(why(&found).contains("description"), "{found:?}");
    }
}

#[test]
fn a_description_of_headings_says_nothing() {
    let Block::Paragraph(spans) = paragraph("Goal") else {
        unreachable!("a paragraph");
    };
    let blank = Block::Item {
        depth: 0,
        marker: "1.".into(),
        spans: Vec::new(),
    };
    let details = StoryDetails {
        description: vec![Block::Heading(2, spans), Block::Quote(vec![blank])],
        ..details()
    };

    let found = rules(&story(), &details).expect("no AI needed");

    assert!(why(&found).contains("only headings"), "{found:?}");
}

#[test]
fn no_title_is_unclear_without_ai() {
    let mut story = story();
    story.title = " \u{200b}".into();

    let found = rules(&story, &details()).expect("no AI needed");

    assert!(why(&found).contains("title"), "{found:?}");
}

#[test]
fn a_whole_story_needs_the_ai() {
    assert_eq!(rules(&story(), &details()), None);
}

/// The answer to a question may be in one of them.
#[test]
fn nobody_knows_while_the_comments_are_missing() {
    let mut details = details();
    details.comments_problem = Some("You're offline.".into());
    assert_eq!(rules(&story(), &details), Some(Readiness::Unknown));

    details.criteria.clear();
    let found = rules(&story(), &details);
    assert!(matches!(found, Some(Readiness::Unclear(_))), "{found:?}");
}
