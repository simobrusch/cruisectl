//! What an AI said, and what we make of it.

use super::*;

#[test]
fn a_clear_answer_is_ready() {
    for parts in [&[][..], &["Pay by card"]] {
        let found = read(&answer("ready", parts, &[]));

        assert_eq!(found, Readiness::Ready.into());
    }
}

#[test]
fn a_ready_answer_with_questions_is_unclear() {
    let found = read(&answer("ready", &[], &["Which cards?"]));

    assert!(matches!(found.readiness, Readiness::Unclear(_)));
    assert!(why(&found.readiness).contains("questions"));
    assert_eq!(found.questions, ["Which cards?"]);
}

#[test]
fn a_ready_answer_with_several_parts_is_too_big() {
    let found = read(&answer("ready", &["Cards", "Invoices"], &[]));

    let Readiness::TooBig(why) = found.readiness else {
        panic!("{found:?}");
    };
    assert!(why.contains("called it ready"), "{why}");
    assert!(why.ends_with("Parts: Cards; Invoices"), "{why}");
}

/// Such as "ready, if legal agrees".
#[test]
fn a_ready_answer_with_a_remark_is_unclear() {
    let mut value = answer("ready", &[], &[]);
    value["reason"] = json!("If legal agrees.");

    let found = read(&value).readiness;

    assert!(matches!(found, Readiness::Unclear(_)), "{found:?}");
    assert!(why(&found).contains("If legal agrees."), "{found:?}");
}

#[test]
fn any_visible_sign_can_be_a_question() {
    for sign in ["?", "🤔", "→"] {
        let found = read(&answer("ready", &[], &[sign]));
        assert!(matches!(found.readiness, Readiness::Unclear(_)), "{sign}");
        assert_eq!(found.questions, [sign]);
        let mut value = answer("ready", &[], &[]);
        value["reason"] = json!(sign);
        assert!(matches!(read(&value).readiness, Readiness::Unclear(_)));
    }
}

#[test]
fn a_question_that_nobody_can_see_is_none() {
    let signs = ["\u{2800}", "\u{200d}\u{fe0f}", " \n", "\u{3164}"];

    assert_eq!(read(&answer("ready", &[], &signs)), Readiness::Ready.into());
}

#[test]
fn a_story_that_is_too_big_names_its_parts() {
    let found = read(&answer("too big", &["Cards", "Invoices"], &[]));

    let expected = "Say who pays. Parts: Cards; Invoices";
    assert_eq!(found, Readiness::TooBig(expected.into()).into());
}

#[test]
fn an_unclear_answer_needs_a_reason_or_a_question() {
    let without_reason = |word: &str, questions: &[&str]| {
        let mut value = answer(word, &[], questions);
        value["reason"] = json!(" \u{200b}\n");
        value
    };
    assert_eq!(
        why(&read(&answer("unclear", &[], &["Who?"])).readiness),
        "Say who pays."
    );
    let asked = read(&without_reason("unclear", &["Who?"]));
    assert!(why(&asked.readiness).contains("questions"));
    assert_eq!(read_answer(&without_reason("unclear", &[])), Err(BadAnswer));
    assert!(!why(&read(&without_reason("too big", &[])).readiness).is_empty());
}

#[test]
fn an_unusable_answer_is_unknown() {
    let mut without_questions = answer("ready", &[], &[]);
    without_questions
        .as_object_mut()
        .expect("an object")
        .remove("questions");
    let mut with_more = answer("ready", &[], &[]);
    with_more["note"] = json!("not really");
    let mut with_a_number = answer("ready", &[], &[]);
    with_a_number["questions"] = json!([1]);
    let unusable = [
        json!(null),
        json!("ready"),
        json!(["ready", "", [], []]),
        json!({}),
        without_questions,
        with_more,
        with_a_number,
    ];
    for value in unusable {
        let read = read_answer(&value);

        assert_eq!(read, Err(BadAnswer), "{value}");
        assert_eq!(read.unwrap_or_default().readiness, Readiness::Unknown);
    }
    for word in ["Ready", "ready!", "yes", "", "not ready"] {
        let found = read(&answer(word, &[], &["Who?"]));
        assert_eq!(found.readiness, Readiness::Unknown, "{word}");
    }
}

#[test]
fn an_answer_is_cut_to_a_sensible_length() {
    let long = "ä".repeat(5000);
    let questions = ["\u{1b}[31mWho?\nWhen?", " ", &long, "3", "4", "5", "6"];
    let parts = [long.as_str(); 20];
    let mut value = answer("too big", &parts, &questions);
    value["reason"] = json!(long);

    let found = read(&value);

    assert_eq!(found.questions.len(), 5);
    assert_eq!(found.questions[0], "[31mWho? When?");
    assert!(found.questions[1].ends_with('…'));
    assert!(
        found
            .questions
            .iter()
            .all(|text| text.chars().count() <= 300)
    );
    assert!(why(&found.readiness).chars().count() < 1200);
}

/// What the AI is asked for has to be what we can read.
#[test]
fn every_answer_of_the_shape_can_be_read() {
    let schema = ready_job(&story(), &details(), None).shape.schema();

    let reason = &schema["properties"]["reason"]["description"];
    assert_eq!(reason, "Why it isn't ready. Empty for `ready`.");
    assert_eq!(
        schema["required"],
        json!(["readiness", "reason", "parts", "questions"])
    );
    let words = &schema["properties"]["readiness"]["enum"];
    assert_eq!(words, &json!(["ready", "unclear", "too big"]));
    for word in words.as_array().expect("words") {
        let found = read(&answer(word.as_str().expect("a word"), &[], &[]));
        assert_ne!(found.readiness, Readiness::Unknown, "{word}");
    }
}
