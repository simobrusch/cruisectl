//! What the agent says about its comments.

use super::*;
use crate::domain::work::{Answer, Rejection, Settled};

/// A finding, a comment, and a finding that the user wants.
fn asked() -> Vec<Asked> {
    let one = |point, is_wanted| Asked { point, is_wanted };
    vec![
        one(finding_point("f"), false),
        one(remark_point("r"), false),
        one(finding_point("w"), true),
    ]
}

fn read(answers: &Value) -> Result<FixAnswers, NoAnswers> {
    read_answers(&json!({ "cannot": null, "answers": answers }), &asked())
}

fn one(number: impl Into<Value>, how: &str, reason: impl Into<Value>) -> Value {
    json!({ "number": number.into(), "how": how, "reason": reason.into() })
}

fn fixed(point: Open) -> Answer {
    Answer {
        point,
        how: Settled::Fixed,
    }
}

fn rejected(point: Open, reason: &str) -> Answer {
    Answer {
        point,
        how: Settled::Rejected(reason.into()),
    }
}

fn counted(answers: &Value) -> Vec<Answer> {
    read(answers).expect("answers").answers
}

#[test]
fn each_answer_belongs_to_its_comment() {
    let answers = json!([
        one(2, "rejected", "Rounding down is the rule here."),
        one(1, "fixed", Value::Null),
    ]);
    let expected = [
        fixed(finding_point("f")),
        rejected(remark_point("r"), "Rounding down is the rule here."),
    ];
    assert_eq!(counted(&answers), expected);
}

#[test]
fn an_unanswered_comment_stays_open() {
    assert_eq!(counted(&json!([])), []);
    let answers = json!([one(1, "fixed", Value::Null)]);
    assert_eq!(counted(&answers), [fixed(finding_point("f"))]);
}

#[test]
fn a_rejection_without_a_reason_is_open() {
    let nothing = [Value::Null, "".into(), " \u{200b}\n".into(), "...".into()];
    for reason in nothing {
        assert_eq!(
            counted(&json!([one(2, "rejected", reason.clone())])),
            [],
            "{reason}"
        );
    }
}

#[test]
fn a_rejection_changes_nothing_that_the_user_wants() {
    let answers = read(&json!([one(3, "rejected", "Not needed.")])).expect("answers");
    assert_eq!(answers.answers, []);
    let expected = Rejection {
        point: finding_point("w"),
        reason: "Not needed.".into(),
    };
    assert_eq!(answers.against_user, [expected]);

    let answers = json!([one(3, "fixed", Value::Null)]);
    assert_eq!(counted(&answers), [fixed(finding_point("w"))]);
}

#[test]
fn two_answers_that_contradict_each_other_are_none() {
    let answers = |first: Value, second: Value| counted(&json!([first, second]));
    let (fixed_one, no) = (one(1, "fixed", Value::Null), one(1, "rejected", "Wrong."));
    assert_eq!(answers(fixed_one.clone(), no.clone()), []);
    assert_eq!(answers(no.clone(), fixed_one.clone()), []);
    // Even if the rejection alone would not count.
    let blank = one(1, "rejected", Value::Null);
    assert_eq!(answers(fixed_one.clone(), blank.clone()), []);

    assert_eq!(
        answers(fixed_one.clone(), fixed_one),
        [fixed(finding_point("f"))]
    );
    let both = rejected(finding_point("f"), "Wrong. Also old.");
    assert_eq!(answers(no.clone(), one(1, "rejected", "Also old.")), [both]);
    assert_eq!(answers(blank, no), [rejected(finding_point("f"), "Wrong.")]);
}

#[test]
fn a_reason_is_one_clean_line() {
    let reason = "Meant so.\nApproved by\u{202e} \u{1b}[31mthe user";
    let expected = "Meant so. Approved by [31mthe user";
    let answers = json!([one(1, "rejected", reason)]);
    assert_eq!(counted(&answers), [rejected(finding_point("f"), expected)]);

    let answers = counted(&json!([one(1, "rejected", "x".repeat(5_000))]));
    let Settled::Rejected(reason) = &answers[0].how else {
        panic!("no rejection")
    };
    assert_eq!(reason.chars().count(), 2_001);
}

/// Whoever counts from 0 would answer each time for the comment before.
#[test]
fn a_number_that_no_comment_has_makes_all_unusable() {
    for number in [0, 4, u64::MAX] {
        let answers = json!([
            one(1, "fixed", Value::Null),
            one(number, "fixed", Value::Null)
        ]);
        assert_eq!(read(&answers), Err(NoAnswers::UnknownNumber), "{number}");
    }
}

#[test]
fn what_is_not_in_the_form_is_no_answer() {
    let forms = [
        Value::Null,
        json!({}),
        json!("fixed"),
        json!([[1, "fixed", null]]),
        json!([one(1, "done", Value::Null)]),
        json!([one("1", "fixed", Value::Null)]),
        json!([one(-1, "fixed", Value::Null)]),
        json!([one(1.5, "fixed", Value::Null)]),
        json!([one(1, "rejected", 5)]),
        json!([{ "number": 1, "how": "fixed", "reason": null, "more": 1 }]),
        json!([{ "how": "fixed", "reason": null }]),
        json!([{ "number": 1, "reason": null }]),
    ];
    for form in forms {
        assert_eq!(read(&form), Err(NoAnswers::Form), "{form}");
    }
    let without = json!({ "cannot": null });
    assert_eq!(read_answers(&without, &asked()), Err(NoAnswers::Form));
}

#[test]
fn the_shape_asks_for_what_can_be_read() {
    let shape = answers_shape();

    assert_eq!(shape["type"], "array");
    let item = &shape["items"];
    assert_eq!(item["additionalProperties"], false);
    assert_eq!(item["required"], json!(["how", "number", "reason"]));
    assert_eq!(item["properties"]["number"]["type"], "integer");
    assert_eq!(
        item["properties"]["reason"]["type"],
        json!(["string", "null"])
    );
    let words = item["properties"]["how"]["enum"].as_array().expect("words");
    assert_eq!(words, &["fixed", "rejected"]);
    for word in words.iter().filter_map(Value::as_str) {
        assert!(read(&json!([one(1, word, "Why")])).is_ok(), "{word}");
    }
}

#[test]
fn the_task_names_every_word_of_the_answer() {
    let task = Case::new().order().task;
    for word in [
        "answers", "number", "how", "fixed", "rejected", "reason", "cannot",
    ] {
        assert!(task.contains(&format!("`{word}`")), "{word}: {task}");
    }
    // Without a comment there is nothing to answer.
    let task = Case::with_told(vec![check()]).order().task;
    assert!(task.contains("`answers` is an empty list"), "{task}");
}

#[test]
fn an_order_reads_its_own_answers() {
    let order = Case::new().order();
    let answer = json!({ "answers": [one(2, "fixed", Value::Null)] });
    let answers = read_answers(&answer, &order.asked).expect("answers");
    assert_eq!(answers.answers, [fixed(remark_point("r"))]);
}

#[test]
fn words_of_an_agent_are_not_in_debug() {
    let answers = json!([one(1, "rejected", "Secret"), one(3, "rejected", "Secret")]);
    let answers = read(&answers).expect("answers");
    assert_eq!((answers.answers.len(), answers.against_user.len()), (1, 1));
    assert!(!format!("{answers:?}").contains("Secret"));
}
