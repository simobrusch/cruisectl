//! What a run cost, and what is known before the next one.

use super::*;
use crate::agent::PriceBefore;

#[test]
fn a_price_of_a_whole_conversation_is_not_that_of_the_step() {
    let (_, end) = read(&going_on(), BUILD.as_bytes(), Some(0));

    assert_eq!(end.conversation_micro_dollars, Some(153_400));
    assert_eq!(end.spent.micro_dollars, None);
    assert!(!end.spent.is_price_complete);
    assert_eq!(end.spent.tokens, Some(2440));
}

/// The run with this version in its start.
fn by_version(version: &Value) -> String {
    let changed = BUILD.replace("\"2.1.356\"", &version.to_string());
    assert_ne!(changed, BUILD);
    changed
}

#[test]
fn the_price_of_a_run_is_found_out() {
    let (_, end) = read(&going_on(), BUILD.as_bytes(), Some(0));

    let spent = end.spent_since(PriceBefore::Known(100_000));
    assert_eq!(spent.micro_dollars, Some(53_400));
    assert!(spent.is_price_complete);
}

#[test]
fn an_old_version_has_no_price_of_the_conversation() {
    for version in [
        json!("2.1.276"),
        json!("2.0.999"),
        json!("1.9.300"),
        json!("2.1"),
        json!("99999999999999999999.1.1"),
        json!("new"),
        json!(3),
        json!(null),
    ] {
        let output = by_version(&version);
        let (_, end) = read(&going_on(), output.as_bytes(), Some(0));
        assert_eq!(end.conversation_micro_dollars, None, "{version}");
        assert_eq!(end.price_before_next(), PriceBefore::Unknown, "{version}");

        // A new conversation has nothing else in its total.
        let (_, end) = read(&job(), output.as_bytes(), Some(0));
        let spent = end.spent_since(PriceBefore::New);
        assert_eq!(spent.micro_dollars, Some(153_400), "{version}");
        assert_eq!(end.price_before_next(), PriceBefore::Unknown, "{version}");
    }
    for version in ["2.1.277", "2.1.1000", "2.2.0", "3.0.0"] {
        let (_, end) = read(&going_on(), by_version(&json!(version)).as_bytes(), Some(0));
        assert_eq!(end.conversation_micro_dollars, Some(153_400), "{version}");
    }
}

#[test]
fn a_total_is_only_saved_at_a_normal_end() {
    let next = |output: &str, code| {
        let (_, end) = read(&job(), output.as_bytes(), code);
        end.price_before_next()
    };
    let saved = PriceBefore::Known(153_400);
    assert_eq!(next(BUILD, Some(0)), saved);
    let max_turns = include_str!("lines/max_turns.jsonl");
    assert_eq!(next(max_turns, Some(1)), saved);

    // It got a signal, or failed after its result.
    for code in [None, Some(1), Some(143)] {
        assert_eq!(next(BUILD, code), PriceBefore::Unknown, "{code:?}");
    }
    assert_eq!(next(max_turns, Some(143)), PriceBefore::Unknown);
    let crash = result(&json!({"subtype": "error_during_execution", "is_error": true}));
    assert_eq!(next(&crash, Some(1)), PriceBefore::Unknown);
}

#[test]
fn work_after_the_result_has_no_known_price() {
    let more = json!({"type": "user", "message": {"content": []}});
    for rest in [more.to_string(), "{".into()] {
        let end = end(&format!("{BUILD}{rest}\n"), 0);

        assert_eq!(end.conversation_micro_dollars, None);
        assert_eq!(end.spent.micro_dollars, None);
        assert!(!end.spent.is_price_complete);
    }
}
